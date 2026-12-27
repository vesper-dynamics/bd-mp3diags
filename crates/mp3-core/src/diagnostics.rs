//! Structural diagnostics derived from recognized segment boundaries.
use crate::model::{
    AudioSummary, Diagnostic, IssueFlags, IssueKind, Segment, SegmentKind, Severity,
};
use crate::vbr::VbrHeader;

pub(crate) fn build_diagnostics(
    segments: &[Segment],
    data: &[u8],
    audio: &AudioSummary,
    vbr_header: Option<&(u64, u64, VbrHeader)>,
    audio_runs: u32,
) -> (Vec<Diagnostic>, IssueFlags, u64) {
    let mut diagnostics = Vec::new();
    let mut flags = IssueFlags::empty();
    let mut junk_bytes: u64 = 0;

    let mut first_id3v2: Option<&[u8]> = None;
    let mut seen_audio = false;
    let mut trailer_counts = [0u32; 3];
    for seg in segments {
        let footer = match seg.kind {
            SegmentKind::Id3v1 => Some(0),
            SegmentKind::ApeV2 => Some(1),
            SegmentKind::Lyrics3 => Some(2),
            _ => None,
        };
        if let Some(index) = footer {
            if index == 0
                && segments.iter().any(|s| {
                    s.offset > seg.offset && matches!(s.kind, SegmentKind::MpegAudio { .. })
                })
            {
                flags.insert(IssueKind::MisplacedMetadata);
                diagnostics.push(Diagnostic {
                    kind: IssueKind::MisplacedMetadata,
                    severity: Severity::Warning,
                    offset: seg.offset,
                    len: seg.len,
                    message: "ID3v1 metadata precedes MPEG audio; preserve for manual review"
                        .into(),
                    fixable: false,
                });
            }
            trailer_counts[index] += 1;
            if trailer_counts[index] > 1 {
                flags.insert(IssueKind::DuplicateMetadata);
                diagnostics.push(Diagnostic {
                    kind: IssueKind::DuplicateMetadata,
                    severity: Severity::Warning,
                    offset: seg.offset,
                    len: seg.len,
                    message: format!("Additional {} container; preserve metadata", seg.label()),
                    fixable: false,
                });
            }
        }
        if matches!(seg.kind, SegmentKind::Id3v2 { .. }) && seen_audio {
            flags.insert(IssueKind::MisplacedMetadata);
            diagnostics.push(Diagnostic {
                kind: IssueKind::MisplacedMetadata,
                severity: Severity::Warning,
                offset: seg.offset,
                len: seg.len,
                message: "ID3v2 metadata follows MPEG audio; manual review".into(),
                fixable: false,
            });
        }
        if matches!(seg.kind, SegmentKind::MpegAudio { .. }) {
            seen_audio = true;
        }
        match seg.kind {
            SegmentKind::NullStream => {
                junk_bytes = junk_bytes.saturating_add(seg.len);
                flags.insert(IssueKind::NullStream);
                diagnostics.push(Diagnostic {
                    kind: IssueKind::NullStream,
                    severity: Severity::Error,
                    offset: seg.offset,
                    len: seg.len,
                    message: format!(
                        "Null byte stream ({} bytes) at offset 0x{:X}",
                        seg.len, seg.offset
                    ),
                    fixable: true,
                });
            }
            SegmentKind::UnknownStream => {
                junk_bytes = junk_bytes.saturating_add(seg.len);
                flags.insert(IssueKind::UnknownStream);
                diagnostics.push(Diagnostic {
                    kind: IssueKind::UnknownStream,
                    severity: Severity::Error,
                    offset: seg.offset,
                    len: seg.len,
                    message: format!(
                        "Unknown/junk stream ({} bytes) at offset 0x{:X}",
                        seg.len, seg.offset
                    ),
                    fixable: true,
                });
            }
            SegmentKind::TruncatedFrame => {
                junk_bytes = junk_bytes.saturating_add(seg.len);
                flags.insert(IssueKind::TruncatedFrame);
                diagnostics.push(Diagnostic {
                    kind: IssueKind::TruncatedFrame,
                    severity: Severity::Error,
                    offset: seg.offset,
                    len: seg.len,
                    message: format!(
                        "Truncated MPEG frame ({} bytes) at offset 0x{:X}",
                        seg.len, seg.offset
                    ),
                    fixable: true,
                });
            }
            SegmentKind::CorruptId3v2 => {
                junk_bytes = junk_bytes.saturating_add(seg.len);
                flags.insert(IssueKind::CorruptId3v2);
                diagnostics.push(Diagnostic {
                    kind: IssueKind::CorruptId3v2,
                    severity: Severity::Error,
                    offset: seg.offset,
                    len: seg.len,
                    message: format!(
                        "Corrupt or truncated ID3v2 tag ({} bytes) at offset 0x{:X}",
                        seg.len, seg.offset
                    ),
                    fixable: false,
                });
            }
            SegmentKind::Id3v2 { major, .. } => {
                let bytes = &data[seg.offset as usize..seg.end() as usize];
                if let Some(diagnostic) = crate::id3_frames::inspect(bytes, seg.offset, major) {
                    flags.insert(diagnostic.kind);
                    diagnostics.push(diagnostic);
                }
                if let Some(first) = first_id3v2 {
                    let identical = first == bytes;
                    if identical {
                        junk_bytes = junk_bytes.saturating_add(seg.len);
                    }
                    flags.insert(IssueKind::DuplicateId3v2);
                    diagnostics.push(Diagnostic {
                        kind: IssueKind::DuplicateId3v2,
                        severity: Severity::Warning,
                        offset: seg.offset,
                        len: seg.len,
                        message: format!(
                            "Additional ID3v2 tag ({} bytes) at offset 0x{:X}; {}",
                            seg.len,
                            seg.offset,
                            if identical {
                                "identical duplicate"
                            } else {
                                "different metadata, preserve for manual review"
                            }
                        ),
                        fixable: identical,
                    });
                } else {
                    first_id3v2 = Some(bytes);
                }
            }
            _ => {}
        }
    }

    if audio.frame_count == 0 {
        flags.insert(IssueKind::NoAudioFrames);
        diagnostics.push(Diagnostic {
            kind: IssueKind::NoAudioFrames,
            severity: Severity::Error,
            offset: 0,
            len: 0,
            message: "No valid MPEG audio frames found in file".to_string(),
            fixable: false,
        });
    } else {
        if audio_runs > 1 {
            flags.insert(IssueKind::BrokenAudioStream);
            diagnostics.push(Diagnostic {
                kind: IssueKind::BrokenAudioStream,
                severity: Severity::Warning,
                offset: 0,
                len: 0,
                message: format!("Audio stream is split into {audio_runs} disjoint runs"),
                fixable: joinable_audio(segments),
            });
        }

        if audio.is_vbr && vbr_header.is_none() {
            flags.insert(IssueKind::MissingVbrHeader);
            diagnostics.push(Diagnostic {
                kind: IssueKind::MissingVbrHeader,
                severity: Severity::Warning,
                offset: 0,
                len: 0,
                message: "VBR audio stream is missing a Xing/VBRI header (seeking/duration may be inaccurate)".to_string(),
                fixable: audio.format_label.ends_with("L3") && joinable_audio(segments),
            });
        } else if let Some((vbr_off, vbr_len, hdr)) = vbr_header {
            let (reported_frames, reported_bytes) = match hdr {
                VbrHeader::Xing { frames, bytes, .. } => (*frames, *bytes),
                VbrHeader::Vbri { frames, bytes } => (Some(*frames), Some(*bytes)),
            };
            let frame_mismatch = reported_frames.is_some_and(|rep| {
                rep != audio.frame_count && rep != audio.frame_count.saturating_add(1)
            });
            let byte_mismatch = reported_bytes.is_some_and(|rep| {
                u64::from(rep) != audio.audio_bytes
                    && u64::from(rep) != audio.audio_bytes.saturating_add(*vbr_len)
            });
            if frame_mismatch || byte_mismatch {
                flags.insert(IssueKind::MismatchedVbrHeader);
                diagnostics.push(Diagnostic {
                    kind: IssueKind::MismatchedVbrHeader, severity: Severity::Warning,
                    offset: *vbr_off, len: *vbr_len,
                    message: format!("VBR header reports {reported_frames:?} frames / {reported_bytes:?} bytes; audio contains {} frames / {} bytes (metadata frame excluded)", audio.frame_count, audio.audio_bytes),
                    fixable: joinable_audio(segments) && matches!(hdr, VbrHeader::Xing { .. })
                        && data.get(*vbr_off as usize..(*vbr_off + *vbr_len) as usize)
                            .is_some_and(crate::vbr::can_repair_xing),
                });
            }
        }
    }

    (diagnostics, flags, junk_bytes)
}

fn joinable_audio(segments: &[Segment]) -> bool {
    let audio = |seg: &Segment| matches!(seg.kind, SegmentKind::MpegAudio { .. });
    let Some(first) = segments.iter().position(audio) else {
        return false;
    };
    let last = segments.iter().rposition(audio).unwrap_or(first);
    segments[first..=last].iter().all(|seg| {
        matches!(
            seg.kind,
            SegmentKind::MpegAudio { .. }
                | SegmentKind::NullStream
                | SegmentKind::UnknownStream
                | SegmentKind::TruncatedFrame
        )
    })
}
