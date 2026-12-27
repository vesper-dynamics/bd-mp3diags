//! Single-pass binary MP3 segment scanner and diagnostic generator.

use crate::diagnostics::build_diagnostics;
use crate::model::{
    AudioSummary, Diagnostic, FileReport, IssueKind, Segment, SegmentKind, Severity,
};
use crate::mpeg::{FrameHeader, is_valid_sync_start};
use crate::tags::{TagMatch, parse_tag_at, trailing_tags};
use crate::vbr::{VbrHeader, looks_like_vbr_header, parse_vbr_header};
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
    let file_size = data.len();
    let trailer = trailing_tags(data);
    let len = trailer.first().map_or(file_size, |(offset, _)| *offset);
    let data = &data[..len];

    let mut first_audio_header: Option<FrameHeader> = None;
    let mut total_audio_frames: u32 = 0;
    let mut total_audio_bytes: u64 = 0;
    let mut duration_ns: u64 = 0;
    let mut extra = Vec::new();
    let mut min_bitrate: Option<u32> = None;
    let mut max_bitrate: Option<u32> = None;
    let mut seen_vbr_header: Option<(u64, u64, VbrHeader)> = None;
    let mut audio_runs: u32 = 0;

    while pos < len {
        // 1. Check for known tag containers (ID3v2, APEv2, Lyrics3, trailing ID3v1).
        if let Some(tag) = parse_tag_at(data, pos) {
            let (kind, tag_len) = match tag {
                TagMatch::Id3v2 {
                    major,
                    revision,
                    len,
                } => (SegmentKind::Id3v2 { major, revision }, len),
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
            let anchor = first_hdr;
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
                duration_ns = duration_ns.saturating_add(
                    u64::from(hdr.samples_per_frame) * 1_000_000_000
                        / u64::from(hdr.sample_rate_hz),
                );
                let baseline = first_audio_header.unwrap_or(hdr);
                if !baseline.compatible_with(&hdr) {
                    note_once(
                        &mut extra,
                        IssueKind::MixedAudioFormat,
                        pos,
                        hdr.frame_len,
                        "MPEG version, layer or sample rate changes; automatic repair would be unsafe",
                    );
                }
                if baseline.channel_mode != hdr.channel_mode {
                    note_once(
                        &mut extra,
                        IssueKind::ChannelModeChanged,
                        pos,
                        hdr.frame_len,
                        "MPEG channel mode changes within the audio",
                    );
                }
                if baseline.has_crc != hdr.has_crc {
                    note_once(
                        &mut extra,
                        IssueKind::CrcProtectionChanged,
                        pos,
                        hdr.frame_len,
                        "MPEG CRC protection changes within the audio",
                    );
                }
                if looks_like_vbr_header(&data[pos..pos + hdr.frame_len], &hdr) {
                    note_once(
                        &mut extra,
                        IssueKind::MisplacedVbrHeader,
                        pos,
                        hdr.frame_len,
                        "Additional, misplaced or malformed VBR metadata frame; inspect before repairing",
                    );
                }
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
        flag_ambiguous(data, pos, &mut extra);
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
            flag_ambiguous(data, pos, &mut extra);
            pos += 1;
        }
        push_coalesced(
            &mut segments,
            start as u64,
            (pos - start) as u64,
            SegmentKind::UnknownStream,
        );
    }

    for (offset, tag) in trailer {
        let (kind, len) = match tag {
            TagMatch::Id3v1 { len } => (SegmentKind::Id3v1, len),
            TagMatch::ApeV2 { len } => (SegmentKind::ApeV2, len),
            _ => unreachable!("only footer tags are discovered backwards"),
        };
        segments.push(Segment {
            offset: offset as u64,
            len: len as u64,
            kind,
        });
    }

    let mixed = extra.iter().any(|d| d.kind == IssueKind::MixedAudioFormat);
    let is_vbr = match (min_bitrate, max_bitrate) {
        (Some(lo), Some(hi)) => lo != hi,
        _ => false,
    };

    let sample_rate_hz = if mixed {
        0
    } else {
        first_audio_header.map_or(0, |h| h.sample_rate_hz)
    };
    let duration_ms = duration_ns / 1_000_000;
    let avg_bitrate_kbps = total_audio_bytes
        .saturating_mul(8)
        .checked_div(duration_ms)
        .unwrap_or(0) as u32;
    let format_label = if mixed {
        "Mixed MPEG".to_string()
    } else {
        first_audio_header.map_or_else(String::new, |h| h.format_label())
    };

    let audio = AudioSummary {
        frame_count: total_audio_frames,
        audio_bytes: total_audio_bytes,
        duration_ms,
        avg_bitrate_kbps,
        sample_rate_hz,
        is_vbr,
        format_label,
    };

    let (mut diagnostics, mut flags, junk_bytes) = build_diagnostics(
        &segments,
        data,
        &audio,
        seen_vbr_header.as_ref(),
        audio_runs,
    );

    for diagnostic in extra {
        flags.insert(diagnostic.kind);
        diagnostics.push(diagnostic);
    }
    let mut report = FileReport {
        path,
        file_size: file_size as u64,
        segments,
        diagnostics,
        flags,
        audio,
        junk_bytes,
    };
    if report.requires_manual_review() {
        for diag in &mut report.diagnostics {
            diag.fixable = false;
        }
        report.junk_bytes = 0;
    }
    report
}

fn note_once(
    extra: &mut Vec<Diagnostic>,
    kind: IssueKind,
    offset: usize,
    len: usize,
    message: &str,
) {
    if !extra.iter().any(|d| d.kind == kind) {
        extra.push(Diagnostic {
            kind,
            severity: Severity::Warning,
            offset: offset as u64,
            len: len as u64,
            message: message.to_string(),
            fixable: false,
        });
    }
}

fn flag_ambiguous(data: &[u8], pos: usize, extra: &mut Vec<Diagnostic>) {
    let rem = &data[pos..];
    if rem.starts_with(b"APETAGEX")
        || rem.starts_with(b"LYRICSBEGIN")
        || (rem.starts_with(&[0xff])
            && rem.get(1).is_some_and(|b| b & 0xe0 == 0xe0)
            && (FrameHeader::parse(rem).is_some() || rem.get(2).is_some_and(|b| b >> 4 == 0)))
    {
        note_once(
            extra,
            IssueKind::AmbiguousData,
            pos,
            rem.len().min(4),
            "Unconfirmed MPEG sync or unsupported metadata; preserve for manual review",
        );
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
