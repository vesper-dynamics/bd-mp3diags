//! Integration tests for `bd-mp3-core` binary parsing, lossless cleaning, and batch scaling.

use bd_mp3_core::batch::{ScanEvent, clean_paths_parallel, spawn_directory_scan};
use bd_mp3_core::cleaner::{CleanOptions, apply_clean, clean_bytes, plan_clean};
use bd_mp3_core::model::{IssueFlags, IssueKind, SegmentKind};
use bd_mp3_core::mpeg::{ChannelMode, FrameHeader, MpegVersion, encode_layer3_header};
use bd_mp3_core::scanner::{scan_bytes, scan_file};
use tempfile::tempdir;

/// Build one valid MPEG1 Layer III frame at 44.1 kHz with the given bitrate.
fn make_frame(bitrate_kbps: u32, fill: u8) -> Vec<u8> {
    let hdr = encode_layer3_header(
        MpegVersion::V1,
        44_100,
        ChannelMode::JointStereo,
        bitrate_kbps,
    )
    .expect("valid header");
    let parsed = FrameHeader::parse(&hdr).expect("parse header");
    let mut buf = vec![fill; parsed.frame_len];
    buf[0..4].copy_from_slice(&hdr);
    buf
}

/// Build a valid ID3v2.3 tag with the given payload size.
fn make_id3v2(payload_len: usize) -> Vec<u8> {
    let mut tag = Vec::with_capacity(10 + payload_len);
    tag.extend_from_slice(b"ID3");
    tag.push(3); // v2.3
    tag.push(0); // rev 0
    tag.push(0); // flags
    tag.push(((payload_len >> 21) & 0x7F) as u8);
    tag.push(((payload_len >> 14) & 0x7F) as u8);
    tag.push(((payload_len >> 7) & 0x7F) as u8);
    tag.push((payload_len & 0x7F) as u8);
    tag.resize(10 + payload_len, 0); // valid ID3 padding, not opaque malformed frames
    tag
}

#[test]
fn clean_cbr_mp3_has_zero_issues() {
    let mut data = make_id3v2(32);
    for _ in 0..8 {
        data.extend_from_slice(&make_frame(128, 0x55));
    }
    let report = scan_bytes(&data);
    assert!(report.is_clean(), "diagnostics: {:?}", report.diagnostics);
    assert_eq!(report.audio.frame_count, 8);
    assert!(!report.audio.is_vbr);
    assert_eq!(report.audio.sample_rate_hz, 44_100);
}

#[test]
fn detects_and_strips_null_unknown_and_truncated_streams() {
    let mut data = make_id3v2(16);
    // Null stream before audio
    data.extend_from_slice(&[0x00; 256]);
    // Unknown junk stream
    data.extend_from_slice(b"JUNK_DOWNLOADER_ARTIFACT_12345");
    // Valid audio frames
    for _ in 0..6 {
        data.extend_from_slice(&make_frame(192, 0x33));
    }
    // Truncated trailing frame (first 40 bytes of a 192kbps frame)
    let trunc = make_frame(192, 0x44);
    data.extend_from_slice(&trunc[..40]);

    let report = scan_bytes(&data);
    assert!(report.flags.contains(IssueFlags::NULL_STREAM));
    assert!(report.flags.contains(IssueFlags::UNKNOWN_STREAM));
    assert!(report.flags.contains(IssueFlags::TRUNCATED_FRAME));
    assert_eq!(report.audio.frame_count, 6);

    let opts = CleanOptions::default();
    let plan = plan_clean(&report, &opts);
    assert!(plan.will_modify);
    assert_eq!(plan.dropped_segments, 3);

    let cleaned = clean_bytes(&data, &report, &opts).expect("should clean");
    let after = scan_bytes(&cleaned);
    assert!(after.is_clean(), "remaining: {:?}", after.diagnostics);
    assert_eq!(after.audio.frame_count, 6);
}

#[test]
fn detects_missing_vbr_header_and_synthesizes_valid_xing() {
    let mut data = Vec::new();
    for kbps in [128, 192, 256, 160, 128, 320] {
        data.extend_from_slice(&make_frame(kbps, 0x22));
    }

    let report = scan_bytes(&data);
    assert!(report.audio.is_vbr);
    assert!(report.flags.contains(IssueFlags::VBR_ISSUE));
    assert!(
        report
            .diagnostics
            .iter()
            .any(|d| d.kind == IssueKind::MissingVbrHeader)
    );

    let cleaned = clean_bytes(&data, &report, &CleanOptions::default()).expect("should add Xing");
    let after = scan_bytes(&cleaned);
    assert!(after.is_clean(), "remaining: {:?}", after.diagnostics);
    assert_eq!(after.audio.frame_count, 6);
    assert!(after.segments.iter().any(|s| matches!(
        s.kind,
        SegmentKind::XingHeader {
            is_info: false,
            frames: Some(6),
            ..
        }
    )));
}

#[test]
fn detects_duplicate_id3v2_and_removes_second_copy() {
    let mut data = make_id3v2(20);
    data.extend_from_slice(&make_id3v2(20));
    for _ in 0..4 {
        data.extend_from_slice(&make_frame(128, 0x11));
    }
    let report = scan_bytes(&data);
    assert!(report.flags.contains(IssueFlags::TAG_ISSUE));

    let cleaned = clean_bytes(&data, &report, &CleanOptions::default()).expect("should strip dup");
    let after = scan_bytes(&cleaned);
    assert!(after.is_clean());
    assert_eq!(after.audio.frame_count, 4);
}

#[test]
fn apply_clean_writes_atomically_and_preserves_backup() {
    let dir = tempdir().expect("tempdir");
    let file = dir.path().join("dirty.mp3");

    let mut data = vec![0x00; 512];
    for _ in 0..5 {
        data.extend_from_slice(&make_frame(128, 0x77));
    }
    std::fs::write(&file, &data).expect("write dirty");

    let res = apply_clean(&file, &CleanOptions::default()).expect("apply_clean");
    assert!(res.modified);
    assert!(res.after_report.is_clean());
    assert_eq!(res.original_size - res.new_size, 512);
    let bak = res.backup_path.expect("backup created");
    assert!(bak.exists());
    assert_eq!(std::fs::read(&bak).unwrap().len(), data.len());
    assert!(scan_file(&file).unwrap().is_clean());
}

#[test]
fn parallel_batch_scans_and_cleans_hundreds_of_files() {
    let dir = tempdir().expect("tempdir");
    let clean_mp3 = {
        let mut v = Vec::new();
        for _ in 0..4 {
            v.extend_from_slice(&make_frame(128, 0x12));
        }
        v
    };
    let dirty_mp3 = {
        let mut v = vec![0x00; 128];
        for _ in 0..4 {
            v.extend_from_slice(&make_frame(128, 0x12));
        }
        v
    };

    for i in 0..200usize {
        let sub = dir.path().join(format!("album_{}", i % 10));
        std::fs::create_dir_all(&sub).unwrap();
        let bytes = if i % 2 == 0 { &dirty_mp3 } else { &clean_mp3 };
        std::fs::write(sub.join(format!("track_{i:04}.mp3")), bytes).unwrap();
    }

    let handle = spawn_directory_scan(dir.path().to_path_buf());
    let mut rows = Vec::new();
    let mut discovered = 0usize;
    while let Ok(ev) = handle.rx.recv() {
        match ev {
            ScanEvent::Discovered { total } => discovered = total,
            ScanEvent::Batch { rows: batch, .. } => rows.extend(batch),
            ScanEvent::Finished { .. } => break,
        }
    }

    assert_eq!(discovered, 200);
    assert_eq!(rows.len(), 200);
    let dirty_paths: Vec<_> = rows
        .iter()
        .filter(|r| !r.flags.is_clean())
        .map(|r| r.path.clone())
        .collect();
    assert_eq!(dirty_paths.len(), 100);

    let summary = clean_paths_parallel(
        dirty_paths,
        CleanOptions {
            keep_backup: false,
            ..CleanOptions::default()
        },
    );
    assert_eq!(summary.modified, 100);
    assert_eq!(summary.failed, 0);
    assert_eq!(summary.bytes_saved, 100 * 128);
}
