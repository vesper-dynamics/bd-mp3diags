//! Single-pass binary MP3 segment scanner and diagnostic generator.

use crate::model::{
    AudioSummary, Diagnostic, FileReport, IssueFlags, IssueKind, Segment, SegmentKind, Severity,
};
use crate::mpeg::{FrameHeader, is_valid_sync_start};
use crate::tags::{TagMatch, parse_tag_at};
use crate::vbr::{VbrHeader, parse_vbr_header};
use std::io;
use std::path::{Path, PathBuf};

/// Scan an MP3 file on disk and return its full structural [`FileReport`].
pub fn scan_file(path: &Path) -> io::Result<FileReport> {
    let data = std::fs::read(path)?;
    Ok(scan_bytes_with_path(&data, path.to_path_buf()))
}

/// Scan raw MP3 bytes in memory and return a [`FileReport`].
#[must_use]
pub fn scan_bytes(data: &[u8]) -> FileReport {
    scan_bytes_with_path(data, PathBuf::new())
}

fn scan_bytes_with_path(data: &[u8], path: PathBuf) -> FileReport {
    let mut segments: Vec<Segment> = Vec::new();
    let mut pos = 0usize;
    let len = data.len();

    let mut first_audio_header: Option<FrameHeader> = None;
    let mut total_audio_frames: u32 = 0;
    let mut total_audio_bytes: u64 = 0;
    let mut total_samples: u64 = 0;
    let mut min_bitrate: Option<u32> = None;
    let mut max_bitrate: Option<u32> = None;
    let mut seen_vbr_header: Option<(u64, u64, VbrHeader)> = None;
    let mut id3v2_count: u32 = 0;
    let mut audio_runs: u32 = 0;

    while pos < len {
        // 1. Check for known tag containers (ID3v2, APEv2, Lyrics3, trailing ID3v1).
        if let Some(tag) = parse_tag_at(data, pos) {
            let (kind, tag_len) = match tag {
                TagMatch::Id3v2 {
                    major,
                    revision,
                    len,
                } => {
                    id3v2_count += 1;
                    (SegmentKind::Id3v2 { major, revision }, len)
                }
                TagMatch::CorruptId3v2 { len } => (SegmentKind::CorruptId3v2, len),
                TagMatch::ApeV2 { len } => (SegmentKind::ApeV2, len),
                TagMatch::Lyrics3 { len } => (SegmentKind::Lyrics3, len),
                TagMatch::Id3v1 { len } => (SegmentKind::Id3v1, len),
            };
            segments.push(Segment {
                offset: pos as u64,
                len: tag_len as u64,
                kind,
            });
            pos += tag_len;
            continue;
        }

        // 2. Check for a valid MPEG audio sync chain (require 2+ consecutive frames when possible).
        if let Some(first_hdr) = is_valid_sync_start(data, pos, 2) {
            let frame_slice = &data[pos..pos + first_hdr.frame_len];
            // Check if the very first MPEG frame is a Xing/Info/VBRI header frame.
            if total_audio_frames == 0
                && seen_vbr_header.is_none()
                && let Some(vbr) = parse_vbr_header(frame_slice, &first_hdr)
            {
                let kind = match &vbr {
                    VbrHeader::Xing {
                        is_info,
                        frames,
                        bytes,
                        ..
                    } => SegmentKind::XingHeader {
                        is_info: *is_info,
                        frames: *frames,
                        bytes: *bytes,
                    },
                    VbrHeader::Vbri { frames, bytes } => SegmentKind::VbriHeader {
                        frames: *frames,
                        bytes: *bytes,
                    },
                };
                if first_audio_header.is_none() {
                    first_audio_header = Some(first_hdr);
                }
                seen_vbr_header = Some((pos as u64, first_hdr.frame_len as u64, vbr));
                segments.push(Segment {
                    offset: pos as u64,
                    len: first_hdr.frame_len as u64,
                    kind,
                });
                pos += first_hdr.frame_len;
                continue;
            }

            // Consume a contiguous run of compatible MPEG audio frames.
            let run_start = pos;
            let mut run_frames: u32 = 0;
            let anchor = first_audio_header.unwrap_or(first_hdr);
            if first_audio_header.is_none() {
                first_audio_header = Some(first_hdr);
            }

            while pos + 4 <= len {
                if parse_tag_at(data, pos).is_some() {
                    break;
                }
                let Some(hdr) = FrameHeader::parse(&data[pos..pos + 4]) else {
                    break;
                };
                if !anchor.compatible_with(&hdr) {
                    break;
                }
                if pos + hdr.frame_len > len {
                    // Emit accumulated valid frames first, then record truncated trailing frame.
                    break;
                }
                total_audio_frames = total_audio_frames.saturating_add(1);
                total_audio_bytes = total_audio_bytes.saturating_add(hdr.frame_len as u64);
                total_samples = total_samples.saturating_add(u64::from(hdr.samples_per_frame));
                min_bitrate =
                    Some(min_bitrate.map_or(hdr.bitrate_kbps, |m| m.min(hdr.bitrate_kbps)));
                max_bitrate =
                    Some(max_bitrate.map_or(hdr.bitrate_kbps, |m| m.max(hdr.bitrate_kbps)));
                run_frames += 1;
                pos += hdr.frame_len;
            }

            if run_frames > 0 {
                audio_runs += 1;
                segments.push(Segment {
                    offset: run_start as u64,
                    len: (pos - run_start) as u64,
                    kind: SegmentKind::MpegAudio {
                        frame_count: run_frames,
                    },
                });

                // Check if the frame immediately following the audio run is truncated at EOF.
                if pos + 4 <= len
                    && parse_tag_at(data, pos).is_none()
                    && let Some(trunc_hdr) = FrameHeader::parse(&data[pos..pos + 4])
                    && anchor.compatible_with(&trunc_hdr)
                    && pos + trunc_hdr.frame_len > len
                {
                    let rem_len = len - pos;
                    segments.push(Segment {
                        offset: pos as u64,
                        len: rem_len as u64,
                        kind: SegmentKind::TruncatedFrame,
                    });
                    pos = len;
                }
                continue;
            }
        }

        // 3. Check for a null stream (run of 0x00 bytes).
        if data[pos] == 0x00 {
            let start = pos;
            while pos < len && data[pos] == 0x00 {
                pos += 1;
            }
            push_coalesced(
                &mut segments,
                start as u64,
                (pos - start) as u64,
                SegmentKind::NullStream,
            );
            continue;
        }

        // 4. Otherwise consume unknown/junk bytes until the next null byte, tag, or valid sync.
        let start = pos;
        pos += 1;
        while pos < len {
            if data[pos] == 0x00 {
                break;
            }
            if parse_tag_at(data, pos).is_some() {
                break;
            }
            if data[pos] == 0xFF && is_valid_sync_start(data, pos, 2).is_some() {
                break;
            }
            pos += 1;
        }
        push_coalesced(
            &mut segments,
            start as u64,
            (pos - start) as u64,
            SegmentKind::UnknownStream,
        );
    }

    let is_vbr = match (min_bitrate, max_bitrate) {
        (Some(lo), Some(hi)) => lo != hi,
        _ => false,
    };

    let sample_rate_hz = first_audio_header.map_or(0, |h| h.sample_rate_hz);
    let duration_ms = total_samples
        .saturating_mul(1000)
        .checked_div(u64::from(sample_rate_hz))
        .unwrap_or(0);
    let avg_bitrate_kbps = total_audio_bytes
        .saturating_mul(8)
        .checked_div(duration_ms)
        .unwrap_or(0) as u32;
    let format_label = first_audio_header.map_or_else(String::new, |h| h.format_label());

    let audio = AudioSummary {
        frame_count: total_audio_frames,
        audio_bytes: total_audio_bytes,
        duration_ms,
        avg_bitrate_kbps,
        sample_rate_hz,
        is_vbr,
        format_label,
    };

    let (diagnostics, flags, junk_bytes) = build_diagnostics(
        &segments,
        &audio,
        seen_vbr_header.as_ref(),
        id3v2_count,
        audio_runs,
    );

    FileReport {
        path,
        file_size: len as u64,
        segments,
        diagnostics,
        flags,
        audio,
        junk_bytes,
    }
}

fn push_coalesced(segments: &mut Vec<Segment>, offset: u64, len: u64, kind: SegmentKind) {
    if let Some(last) = segments.last_mut()
        && last.kind == kind
        && last.end() == offset
    {
        last.len = last.len.saturating_add(len);
        return;
    }
    segments.push(Segment { offset, len, kind });
}

fn build_diagnostics(
    segments: &[Segment],
    audio: &AudioSummary,
    vbr_header: Option<&(u64, u64, VbrHeader)>,
    id3v2_count: u32,
    audio_runs: u32,
) -> (Vec<Diagnostic>, IssueFlags, u64) {
    let mut diagnostics = Vec::new();
    let mut flags = IssueFlags::empty();
    let mut junk_bytes: u64 = 0;

    let mut seen_first_id3v2 = false;

    for seg in segments {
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
                    fixable: true,
                });
            }
            SegmentKind::Id3v2 { .. } => {
                if seen_first_id3v2 {
                    junk_bytes = junk_bytes.saturating_add(seg.len);
                    flags.insert(IssueKind::DuplicateId3v2);
                    diagnostics.push(Diagnostic {
                        kind: IssueKind::DuplicateId3v2,
                        severity: Severity::Warning,
                        offset: seg.offset,
                        len: seg.len,
                        message: format!(
                            "Duplicate ID3v2 tag ({} bytes) at offset 0x{:X}",
                            seg.len, seg.offset
                        ),
                        fixable: true,
                    });
                } else {
                    seen_first_id3v2 = true;
                }
            }
            _ => {}
        }
    }

    let _ = id3v2_count;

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
                fixable: true,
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
                fixable: true,
            });
        } else if let Some((vbr_off, vbr_len, hdr)) = vbr_header {
            let reported_frames = match hdr {
                VbrHeader::Xing { frames, .. } => *frames,
                VbrHeader::Vbri { frames, .. } => Some(*frames),
            };
            if let Some(rep) = reported_frames
                && rep != audio.frame_count
            {
                flags.insert(IssueKind::MismatchedVbrHeader);
                diagnostics.push(Diagnostic {
                    kind: IssueKind::MismatchedVbrHeader,
                    severity: Severity::Warning,
                    offset: *vbr_off,
                    len: *vbr_len,
                    message: format!(
                        "VBR header reports {rep} frames, but stream contains {} frames",
                        audio.frame_count
                    ),
                    fixable: true,
                });
            }
        }
    }

    (diagnostics, flags, junk_bytes)
}
