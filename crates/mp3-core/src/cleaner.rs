//! Lossless structural MP3 cleaner with dry-run planning and atomic file replacement.

use crate::model::{FileReport, IssueKind, Segment, SegmentKind};
use crate::mpeg::FrameHeader;
use crate::scanner::scan_bytes;
use crate::vbr::{build_xing_frame, repair_xing};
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
    /// Remove byte-identical duplicate ID3v2 containers; preserve uncertain metadata.
    pub strip_bad_tags: bool,
    /// Explicitly strip all recognized file-level metadata containers, including internally malformed ID3v2.
    #[serde(default)]
    pub strip_all_tags: bool,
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
            strip_all_tags: false,
            rebuild_vbr_header: true,
            keep_backup: true,
        }
    }
}

impl CleanOptions {
    /// Explicit tag-only removal; no audio, junk, or VBR header repairs.
    #[must_use]
    pub const fn strip_tags_only() -> Self {
        Self {
            strip_null_streams: false,
            strip_unknown_streams: false,
            strip_truncated_frames: false,
            strip_bad_tags: false,
            strip_all_tags: true,
            rebuild_vbr_header: false,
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
    /// Whether a simple Xing/Info header will be repaired or synthesized.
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
    // Explicit tag stripping may remove invalid internal ID3 frames when
    // the outer tag boundary is sound. Ambiguous boundaries still block writes.
    let manual = report.requires_manual_review()
        && (!opts.strip_all_tags
            || report.diagnostics.iter().any(|d| {
                matches!(
                    d.kind,
                    IssueKind::NoAudioFrames
                        | IssueKind::MixedAudioFormat
                        | IssueKind::MisplacedVbrHeader
                        | IssueKind::AmbiguousData
                        | IssueKind::CorruptId3v2
                )
            }));
    if manual || report.audio.frame_count == 0 {
        return CleanPlan {
            will_modify: false,
            dropped_segments: 0,
            bytes_removed: 0,
            will_rebuild_xing: false,
            actions: vec!["Skipped: audio or metadata requires manual review".to_string()],
        };
    }

    let mut dropped_segments = 0usize;
    let mut bytes_removed = 0u64;
    let mut actions = Vec::new();
    for seg in &report.segments {
        let drop_reason = drop_reason(seg, report, opts);
        if let Some(reason) = drop_reason {
            dropped_segments += 1;
            bytes_removed = bytes_removed.saturating_add(seg.len);
            actions.push(format!(
                "{reason}: {} ({} bytes @ 0x{:X})",
                seg.label(),
                seg.len,
                seg.offset
            ));
        }
    }

    // A seek table for concatenated frame bytes is only valid if all
    // intervening non-audio bytes will actually be removed.
    let contiguous = report
        .segments
        .iter()
        .position(|s| matches!(s.kind, SegmentKind::MpegAudio { .. }))
        .zip(
            report
                .segments
                .iter()
                .rposition(|s| matches!(s.kind, SegmentKind::MpegAudio { .. })),
        )
        .is_some_and(|(start, end)| {
            report.segments[start..=end].iter().all(|seg| {
                matches!(seg.kind, SegmentKind::MpegAudio { .. })
                    || drop_reason(seg, report, opts).is_some()
            })
        });
    let needs_xing = contiguous
        && opts.rebuild_vbr_header
        && report.diagnostics.iter().any(|d| {
            d.fixable
                && matches!(
                    d.kind,
                    IssueKind::MissingVbrHeader | IssueKind::MismatchedVbrHeader
                )
        });

    if needs_xing {
        actions.push(format!(
            "Correct or insert Xing/Info VBR header ({} frames)",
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

fn drop_reason(seg: &Segment, report: &FileReport, opts: &CleanOptions) -> Option<&'static str> {
    if opts.strip_all_tags && is_metadata(seg) {
        return Some("Strip metadata container");
    }
    match seg.kind {
        SegmentKind::NullStream if opts.strip_null_streams => Some("Strip null stream"),
        SegmentKind::UnknownStream if opts.strip_unknown_streams => {
            Some("Strip unknown/junk stream")
        }
        SegmentKind::TruncatedFrame if opts.strip_truncated_frames => {
            Some("Strip truncated MPEG frame")
        }
        SegmentKind::Id3v2 { .. }
            if opts.strip_bad_tags
                && report.diagnostics.iter().any(|d| {
                    d.kind == IssueKind::DuplicateId3v2 && d.offset == seg.offset && d.fixable
                }) =>
        {
            Some("Remove identical ID3v2 duplicate")
        }
        _ => None,
    }
}

/// Losslessly clean bytes only if the report still describes these bytes.
/// Returns `None` if no safe change is needed or verification fails.
#[must_use]
pub fn clean_bytes(data: &[u8], report: &FileReport, opts: &CleanOptions) -> Option<Vec<u8>> {
    let mut fresh = scan_bytes(data);
    fresh.path = report.path.clone();
    if &fresh != report {
        return None;
    }
    clean_verified(data, &fresh, opts).ok().flatten()
}

fn clean_verified(
    data: &[u8],
    report: &FileReport,
    opts: &CleanOptions,
) -> io::Result<Option<Vec<u8>>> {
    let plan = plan_clean(report, opts);
    if !plan.will_modify {
        return Ok(None);
    }

    let xing = if plan.will_rebuild_xing {
        Some(synthesize_xing_from_data(data, report).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "Cannot safely construct VBR header",
            )
        })?)
    } else {
        None
    };
    let mut out = Vec::with_capacity(data.len());
    let mut inserted = false;
    for seg in &report.segments {
        let slice = data
            .get(seg.offset as usize..seg.end() as usize)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "Invalid segment range"))?;
        if drop_reason(seg, report, opts).is_some() {
            continue;
        }
        if let Some(header) = &xing {
            if matches!(seg.kind, SegmentKind::XingHeader { .. }) {
                out.extend_from_slice(header);
                inserted = true;
                continue;
            }
            if !inserted && matches!(seg.kind, SegmentKind::MpegAudio { .. }) {
                out.extend_from_slice(header);
                inserted = true;
            }
        }
        out.extend_from_slice(slice);
    }
    if out == data {
        return Ok(None);
    }
    let verified = scan_bytes(&out);
    if verified.audio.frame_count != report.audio.frame_count
        || !audio_bytes(data, report).eq(audio_bytes(&out, &verified))
        || verified.requires_manual_review()
        || (!plan.will_rebuild_xing
            && !vbr_segments(data, report).eq(vbr_segments(&out, &verified)))
        || !report
            .segments
            .iter()
            .filter(|seg| is_metadata(seg) && drop_reason(seg, report, opts).is_none())
            .map(|seg| &data[seg.offset as usize..seg.end() as usize])
            .eq(verified
                .segments
                .iter()
                .filter(|seg| is_metadata(seg))
                .map(|seg| &out[seg.offset as usize..seg.end() as usize]))
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Refusing repair: verification could not preserve recognized audio or retained metadata bytes",
        ));
    }
    Ok(Some(out))
}

fn is_metadata(segment: &Segment) -> bool {
    matches!(
        segment.kind,
        SegmentKind::Id3v2 { .. } | SegmentKind::Id3v1 | SegmentKind::ApeV2 | SegmentKind::Lyrics3
    )
}

fn vbr_segments<'a>(data: &'a [u8], report: &'a FileReport) -> impl Iterator<Item = &'a [u8]> {
    report
        .segments
        .iter()
        .filter(|s| {
            matches!(
                s.kind,
                SegmentKind::XingHeader { .. } | SegmentKind::VbriHeader { .. }
            )
        })
        .map(|s| &data[s.offset as usize..s.end() as usize])
}

fn audio_bytes<'a>(data: &'a [u8], report: &'a FileReport) -> impl Iterator<Item = u8> + 'a {
    report
        .segments
        .iter()
        .filter(|seg| matches!(seg.kind, SegmentKind::MpegAudio { .. }))
        .flat_map(|seg| {
            data[seg.offset as usize..seg.end() as usize]
                .iter()
                .copied()
        })
}

fn same_source(before: &std::fs::Metadata, after: &std::fs::Metadata) -> bool {
    if !after.is_file()
        || before.len() != after.len()
        || before.modified().ok() != after.modified().ok()
    {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        before.dev() == after.dev()
            && before.ino() == after.ino()
            && before.ctime() == after.ctime()
            && before.ctime_nsec() == after.ctime_nsec()
            && before.mode() == after.mode()
            && before.nlink() == 1
            && after.nlink() == 1
    }
    #[cfg(not(unix))]
    {
        before.permissions().readonly() == after.permissions().readonly()
    }
}

fn verify_source(path: &Path, metadata: &std::fs::Metadata, original: &[u8]) -> io::Result<()> {
    if !same_source(metadata, &std::fs::symlink_metadata(path)?)
        || std::fs::read(path)? != original
        || !same_source(metadata, &std::fs::symlink_metadata(path)?)
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Source identity, metadata or contents changed during cleanup; no replacement written",
        ));
    }
    Ok(())
}

/// Apply a verified lossless cleanup using same-directory atomic replacement.
/// Refuses symlinks, Unix hardlinks, changed source identity or bytes, and backup name collisions.
/// Rechecks catch ordinary external edits, not hostile concurrent path substitutions.
pub fn apply_clean(path: &Path, opts: &CleanOptions) -> io::Result<CleanResult> {
    let metadata = std::fs::symlink_metadata(path)?;
    if !metadata.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Expected a regular file, not a symlink",
        ));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if metadata.nlink() != 1 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Refusing to replace a hardlinked file",
            ));
        }
    }
    let original = std::fs::read(path)?;
    verify_source(path, &metadata, &original)?;
    let original_size = original.len() as u64;
    let mut report = scan_bytes(&original);
    report.path = path.to_path_buf();
    let Some(cleaned) = clean_verified(&original, &report, opts)? else {
        return Ok(CleanResult {
            original_size,
            new_size: original_size,
            modified: false,
            backup_path: None,
            after_report: report,
        });
    };
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let mut tmp = NamedTempFile::new_in(parent)?;
    tmp.write_all(&cleaned)?;
    tmp.as_file().set_permissions(metadata.permissions())?;
    tmp.as_file().sync_all()?;
    verify_source(path, &metadata, &original)?;
    let backup_path = if opts.keep_backup {
        let mut bak = path.as_os_str().to_os_string();
        bak.push(".bak");
        let bak_path = std::path::PathBuf::from(bak);
        let mut backup = NamedTempFile::new_in(parent)?;
        backup.as_file().set_permissions(metadata.permissions())?;
        backup.write_all(&original)?;
        backup.as_file().sync_all()?;
        let _ = backup.persist_noclobber(&bak_path).map_err(|e| e.error)?;
        Some(bak_path)
    } else {
        None
    };
    verify_source(path, &metadata, &original)?;
    tmp.persist(path).map_err(|e| e.error)?;
    let mut after_report = scan_bytes(&cleaned);
    after_report.path = path.to_path_buf();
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

    if let Some(existing) = report
        .segments
        .iter()
        .find(|seg| matches!(seg.kind, SegmentKind::XingHeader { .. }))
    {
        return repair_xing(
            &data[existing.offset as usize..existing.end() as usize],
            offsets.len() as u32,
            rel_offset,
            &offsets,
        );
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
