//! Lossless structural MP3 cleaner with dry-run planning and atomic file replacement.

use crate::model::{FileReport, IssueKind, SegmentKind};
use crate::mpeg::FrameHeader;
use crate::scanner::{scan_bytes, scan_file};
use crate::vbr::build_xing_frame;
use serde::{Deserialize, Serialize};
use std::io::{self, Write};
use std::path::Path;
use tempfile::NamedTempFile;

/// Controls which lossless repairs the cleaner performs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct CleanOptions {
    /// Remove null byte runs (`NullStream`).
    pub strip_null_streams: bool,
    /// Remove unrecognized junk bytes (`UnknownStream`).
    pub strip_unknown_streams: bool,
    /// Remove truncated trailing MPEG frames (`TruncatedFrame`).
    pub strip_truncated_frames: bool,
    /// Remove corrupt or duplicate ID3v2 tag containers.
    pub strip_bad_tags: bool,
    /// Rebuild missing or mismatched `Xing` VBR headers losslessly.
    pub rebuild_vbr_header: bool,
    /// Write a `.bak` copy next to the original file before atomic replacement.
    pub keep_backup: bool,
}

impl Default for CleanOptions {
    fn default() -> Self {
        Self {
            strip_null_streams: true,
            strip_unknown_streams: true,
            strip_truncated_frames: true,
            strip_bad_tags: true,
            rebuild_vbr_header: true,
            keep_backup: true,
        }
    }
}

/// Dry-run summary of what [`apply_clean`] would change on a single file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CleanPlan {
    /// Whether any change will be written.
    pub will_modify: bool,
    /// Number of segments that will be dropped.
    pub dropped_segments: usize,
    /// Total bytes removed by dropping corrupt/junk segments.
    pub bytes_removed: u64,
    /// Whether a fresh `Xing` VBR header frame will be synthesized.
    pub will_rebuild_xing: bool,
    /// Human-readable list of planned actions.
    pub actions: Vec<String>,
}

/// Outcome of running [`apply_clean`] on an MP3 file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CleanResult {
    /// Original file size in bytes.
    pub original_size: u64,
    /// New file size in bytes.
    pub new_size: u64,
    /// Whether the file was modified on disk.
    pub modified: bool,
    /// Path to backup file if `keep_backup` was enabled and the file was modified.
    pub backup_path: Option<std::path::PathBuf>,
    /// Post-clean verification scan report.
    pub after_report: FileReport,
}

/// Compute a dry-run [`CleanPlan`] from an existing [`FileReport`].
#[must_use]
pub fn plan_clean(report: &FileReport, opts: &CleanOptions) -> CleanPlan {
    if report.audio.frame_count == 0 {
        return CleanPlan {
            will_modify: false,
            dropped_segments: 0,
            bytes_removed: 0,
            will_rebuild_xing: false,
            actions: vec!["Skipped: file has no valid MPEG audio frames".to_string()],
        };
    }

    let mut dropped_segments = 0usize;
    let mut bytes_removed = 0u64;
    let mut actions = Vec::new();
    let mut seen_first_id3v2 = false;

    for seg in &report.segments {
        let drop_reason = match seg.kind {
            SegmentKind::NullStream if opts.strip_null_streams => Some("Strip null stream"),
            SegmentKind::UnknownStream if opts.strip_unknown_streams => {
                Some("Strip unknown/junk stream")
            }
            SegmentKind::TruncatedFrame if opts.strip_truncated_frames => {
                Some("Strip truncated MPEG frame")
            }
            SegmentKind::CorruptId3v2 if opts.strip_bad_tags => Some("Remove corrupt ID3v2 tag"),
            SegmentKind::Id3v2 { .. } => {
                if seen_first_id3v2 && opts.strip_bad_tags {
                    Some("Remove duplicate ID3v2 tag")
                } else {
                    seen_first_id3v2 = true;
                    None
                }
            }
            _ => None,
        };

        if let Some(reason) = drop_reason {
            dropped_segments += 1;
            bytes_removed = bytes_removed.saturating_add(seg.len);
            actions.push(format!("{reason} ({} bytes @ 0x{:X})", seg.len, seg.offset));
        }
    }

    let needs_xing = opts.rebuild_vbr_header
        && report.diagnostics.iter().any(|d| {
            matches!(
                d.kind,
                IssueKind::MissingVbrHeader | IssueKind::MismatchedVbrHeader
            )
        });

    if needs_xing {
        actions.push(format!(
            "Rebuild Xing VBR header ({} frames)",
            report.audio.frame_count
        ));
    }

    CleanPlan {
        will_modify: dropped_segments > 0 || needs_xing,
        dropped_segments,
        bytes_removed,
        will_rebuild_xing: needs_xing,
        actions,
    }
}

/// Losslessly clean MP3 bytes in memory according to `opts`.
///
/// Returns `Ok(None)` if no changes are needed, or `Ok(Some(cleaned_bytes))` if modified.
#[must_use]
pub fn clean_bytes(data: &[u8], report: &FileReport, opts: &CleanOptions) -> Option<Vec<u8>> {
    let plan = plan_clean(report, opts);
    if !plan.will_modify {
        return None;
    }

    let mut out = Vec::with_capacity(data.len());
    let mut seen_first_id3v2 = false;
    let mut inserted_xing = false;

    // Pre-build replacement Xing header if requested.
    let xing_frame = if plan.will_rebuild_xing {
        synthesize_xing_from_data(data, report)
    } else {
        None
    };

    for seg in &report.segments {
        let start = seg.offset as usize;
        let end = seg.end() as usize;
        let Some(slice) = data.get(start..end) else {
            continue;
        };

        match seg.kind {
            SegmentKind::NullStream if opts.strip_null_streams => continue,
            SegmentKind::UnknownStream if opts.strip_unknown_streams => continue,
            SegmentKind::TruncatedFrame if opts.strip_truncated_frames => continue,
            SegmentKind::CorruptId3v2 if opts.strip_bad_tags => continue,
            SegmentKind::Id3v2 { .. } => {
                if seen_first_id3v2 && opts.strip_bad_tags {
                    continue;
                }
                seen_first_id3v2 = true;
                out.extend_from_slice(slice);
            }
            SegmentKind::XingHeader { .. } | SegmentKind::VbriHeader { .. }
                if xing_frame.is_some() =>
            {
                // Replaced by the synthesized Xing header immediately before the first audio run.
                continue;
            }
            SegmentKind::MpegAudio { .. } => {
                if !inserted_xing && let Some(ref xing) = xing_frame {
                    out.extend_from_slice(xing);
                    inserted_xing = true;
                }
                out.extend_from_slice(slice);
            }
            _ => {
                out.extend_from_slice(slice);
            }
        }
    }

    if out == data { None } else { Some(out) }
}

/// Apply lossless cleanup to an MP3 file on disk using atomic temp-file replacement.
pub fn apply_clean(path: &Path, opts: &CleanOptions) -> io::Result<CleanResult> {
    let original = std::fs::read(path)?;
    let original_size = original.len() as u64;
    let report = scan_file(path)?;

    let Some(cleaned) = clean_bytes(&original, &report, opts) else {
        return Ok(CleanResult {
            original_size,
            new_size: original_size,
            modified: false,
            backup_path: None,
            after_report: report,
        });
    };

    // Sanity check: never replace a file with output that lost all audio frames.
    let verified = scan_bytes(&cleaned);
    if verified.audio.frame_count == 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Refusing to overwrite file: cleaned output contains no audio frames",
        ));
    }

    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let backup_path = if opts.keep_backup {
        let mut bak = path.as_os_str().to_os_string();
        bak.push(".bak");
        let bak_path = std::path::PathBuf::from(bak);
        if !bak_path.exists() {
            std::fs::copy(path, &bak_path)?;
        }
        Some(bak_path)
    } else {
        None
    };

    let mut tmp = NamedTempFile::new_in(parent)?;
    tmp.write_all(&cleaned)?;
    tmp.as_file().sync_all()?;
    tmp.persist(path).map_err(|e| e.error)?;

    let after_report = scan_file(path)?;
    Ok(CleanResult {
        original_size,
        new_size: cleaned.len() as u64,
        modified: true,
        backup_path,
        after_report,
    })
}

fn synthesize_xing_from_data(data: &[u8], report: &FileReport) -> Option<Vec<u8>> {
    let mut first_hdr: Option<FrameHeader> = None;
    let mut offsets: Vec<u64> = Vec::with_capacity(report.audio.frame_count as usize);
    let mut rel_offset: u64 = 0;

    for seg in &report.segments {
        if !matches!(seg.kind, SegmentKind::MpegAudio { .. }) {
            continue;
        }
        let mut pos = seg.offset as usize;
        let end = seg.end() as usize;
        while pos + 4 <= end {
            let Some(hdr) = FrameHeader::parse(&data[pos..pos + 4]) else {
                break;
            };
            if pos + hdr.frame_len > end {
                break;
            }
            if first_hdr.is_none() {
                first_hdr = Some(hdr);
            }
            offsets.push(rel_offset);
            rel_offset = rel_offset.saturating_add(hdr.frame_len as u64);
            pos += hdr.frame_len;
        }
    }

    let hdr = first_hdr?;
    build_xing_frame(
        hdr.version,
        hdr.sample_rate_hz,
        hdr.channel_mode,
        offsets.len() as u32,
        rel_offset,
        &offsets,
    )
}
