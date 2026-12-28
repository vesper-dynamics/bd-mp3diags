//! Synthetic regression fixtures; no music library access.
use bd_mp3_core::mpeg::{ChannelMode, FrameHeader, MpegVersion, encode_layer3_header};
use bd_mp3_core::vbr::build_xing_frame;
use bd_mp3_core::{
    CleanOptions, IssueKind, SegmentKind, apply_clean, clean_bytes, plan_clean, scan_bytes,
};

fn frame(rate: u32, bitrate: u32, mode: ChannelMode, fill: u8) -> Vec<u8> {
    let header = encode_layer3_header(MpegVersion::V1, rate, mode, bitrate).unwrap();
    let mut result = vec![fill; FrameHeader::parse(&header).unwrap().frame_len];
    result[..4].copy_from_slice(&header);
    result
}

fn audio() -> Vec<u8> {
    frame(44100, 128, ChannelMode::JointStereo, 0x55).repeat(4)
}

fn tags_with_ape() -> Vec<u8> {
    let mut item = Vec::new();
    item.extend_from_slice(&3u32.to_le_bytes());
    item.extend_from_slice(&0u32.to_le_bytes());
    item.extend_from_slice(b"Artist\0abc");
    let mut footer = vec![0; 32];
    footer[..8].copy_from_slice(b"APETAGEX");
    footer[8..12].copy_from_slice(&2000u32.to_le_bytes());
    footer[12..16].copy_from_slice(&((item.len() + 32) as u32).to_le_bytes());
    footer[16..20].copy_from_slice(&1u32.to_le_bytes());
    item.extend(footer);
    let mut id3 = vec![0; 128];
    id3[..3].copy_from_slice(b"TAG");
    item.extend(id3);
    item
}

fn id3(title: u8) -> Vec<u8> {
    let mut tag = b"ID3\x03\x00\x00\x00\x00\x00\x0cTIT2\x00\x00\x00\x02\x00\x00\x00".to_vec();
    tag.push(title);
    tag
}

fn has(report: &bd_mp3_core::FileReport, kind: IssueKind) -> bool {
    report.diagnostics.iter().any(|d| d.kind == kind)
}

#[test]
fn mixed_format_preserves_all_frames_and_blocks_cleanup() {
    let mut data = audio();
    data.extend(frame(48000, 128, ChannelMode::Mono, 0x77).repeat(3));
    let report = scan_bytes(&data);
    assert_eq!(report.audio.frame_count, 7);
    assert_eq!(report.audio.audio_bytes, data.len() as u64);
    assert!(has(&report, IssueKind::MixedAudioFormat));
    assert!(has(&report, IssueKind::ChannelModeChanged));
    assert!(report.requires_manual_review());
    assert!(!plan_clean(&report, &CleanOptions::default()).will_modify);
    assert!(clean_bytes(&data, &report, &CleanOptions::default()).is_none());
}

#[test]
fn preserves_footer_only_ape_and_id3v1_when_repairing_truncated_frame() {
    let original_audio = audio();
    let tags = tags_with_ape();
    let mut data = original_audio.clone();
    data.extend(&frame(44100, 128, ChannelMode::JointStereo, 0x77)[..40]);
    data.extend(&tags);
    let report = scan_bytes(&data);
    assert_eq!(report.audio.frame_count, 4);
    assert!(has(&report, IssueKind::TruncatedFrame));
    assert!(report.segments.iter().any(|s| s.kind == SegmentKind::ApeV2));
    assert!(report.segments.iter().any(|s| s.kind == SegmentKind::Id3v1));
    let cleaned = clean_bytes(&data, &report, &CleanOptions::default()).unwrap();
    assert_eq!(cleaned, [original_audio, tags].concat());
    assert!(scan_bytes(&cleaned).is_clean());
}

#[test]
fn bad_id3_length_recovers_frames_without_guessing_at_repair() {
    let mut data = b"ID3\x03\x00\x00\x7f\x7f\x7f\x7f".to_vec();
    data.extend(audio());
    let report = scan_bytes(&data);
    assert_eq!(report.audio.frame_count, 4);
    assert!(has(&report, IssueKind::CorruptId3v2));
    assert!(report.requires_manual_review());
    assert!(clean_bytes(&data, &report, &CleanOptions::default()).is_none());
}

#[test]
fn validates_id3_frame_lengths_and_keeps_different_tags() {
    let mut data = [id3(b'A'), id3(b'B'), audio()].concat();
    let report = scan_bytes(&data);
    assert!(has(&report, IssueKind::DuplicateId3v2));
    assert!(!plan_clean(&report, &CleanOptions::default()).will_modify);
    // Invalid payload length in the first text frame, with intact tag boundaries.
    data[17] = 0xff;
    let report = scan_bytes(&data);
    assert!(has(&report, IssueKind::Id3FrameIssue));
    assert_eq!(report.audio.frame_count, 4);
    assert!(report.requires_manual_review());
}

#[test]
fn vbr_byte_counts_detected_and_simple_header_repaired_without_touching_audio() {
    let original = audio();
    let mut header = build_xing_frame(
        MpegVersion::V1,
        44100,
        ChannelMode::JointStereo,
        4,
        original.len() as u64,
        &[0, 417, 834, 1251],
    )
    .unwrap();
    let start = FrameHeader::parse(&header).unwrap().xing_offset();
    header[start + 12..start + 16].copy_from_slice(&123u32.to_be_bytes());
    let mut data = [header.clone(), original.clone()].concat();
    let report = scan_bytes(&data);
    assert!(has(&report, IssueKind::MismatchedVbrHeader));
    let repaired = clean_bytes(&data, &report, &CleanOptions::default()).unwrap();
    assert_eq!(&repaired[header.len()..], original);
    assert!(scan_bytes(&repaired).is_clean());
    // Encoder-specific extension: never discard or rewrite it speculatively.
    data[start + 116..start + 120].copy_from_slice(b"LAME");
    let report = scan_bytes(&data);
    assert!(has(&report, IssueKind::MismatchedVbrHeader));
    assert!(!plan_clean(&report, &CleanOptions::default()).will_modify);
}

#[test]
fn later_vbr_metadata_and_unconfirmed_frame_are_not_junk() {
    let mut data = audio();
    let header = build_xing_frame(
        MpegVersion::V1,
        44100,
        ChannelMode::JointStereo,
        4,
        data.len() as u64,
        &[0, 417, 834, 1251],
    )
    .unwrap();
    data.extend(header);
    data.extend(audio());
    let report = scan_bytes(&data);
    assert!(has(&report, IssueKind::MisplacedVbrHeader));
    assert!(report.requires_manual_review());
    let mut unknown = vec![0xff, 0xfb, 0x00, 0x00];
    unknown.extend(audio());
    let report = scan_bytes(&unknown);
    assert!(has(&report, IssueKind::AmbiguousData));
    assert!(report.requires_manual_review());
}

#[test]
fn corrected_layer_one_padding_and_mpeg_two_layer_two_size() {
    // MPEG1 Layer I 128 kbps at 44.1 kHz, padded by exactly 4 bytes.
    let padded = FrameHeader::parse(&[0xff, 0xff, 0x42, 0]).unwrap();
    assert_eq!(padded.frame_len, (12 * 128000 / 44100) * 4 + 4);
    // MPEG2 Layer II, 64 kbps at 22.05 kHz, 144 coefficient.
    let l2 = FrameHeader::parse(&[0xff, 0xf5, 0x80, 0]).unwrap();
    assert_eq!(l2.frame_len, 144 * 64000 / 22050);
}

#[test]
fn stale_report_and_existing_backup_do_not_write() {
    let mut data = vec![0; 64];
    data.extend(audio());
    let report = scan_bytes(&data);
    let mut changed = data.clone();
    changed[0] = 1;
    assert!(clean_bytes(&changed, &report, &CleanOptions::default()).is_none());
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("fixture.mp3");
    let backup = dir.path().join("fixture.mp3.bak");
    std::fs::write(&path, &data).unwrap();
    std::fs::write(&backup, b"existing backup").unwrap();
    assert!(apply_clean(&path, &CleanOptions::default()).is_err());
    assert_eq!(std::fs::read(&path).unwrap(), data);
    assert_eq!(std::fs::read(&backup).unwrap(), b"existing backup");
}

#[test]
fn explicit_strip_tags_removes_cover_and_other_metadata_but_not_playback_header() {
    // Broken APIC with MIME but no picture bytes, inside a bounded ID3v2 envelope.
    let payload = b"\x00image/jpeg\x00\x03\x00";
    let mut tag = b"ID3\x03\x00\x00\x00\x00\x00\x00APIC".to_vec();
    tag[9] = (10 + payload.len()) as u8;
    tag.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    tag.extend_from_slice(&[0, 0]);
    tag.extend_from_slice(payload);
    let raw_audio = audio();
    let header = build_xing_frame(
        MpegVersion::V1,
        44100,
        ChannelMode::JointStereo,
        4,
        raw_audio.len() as u64,
        &[0, 417, 834, 1251],
    )
    .unwrap();
    let input = [tag, header.clone(), raw_audio.clone(), tags_with_ape()].concat();
    let report = scan_bytes(&input);
    assert!(has(&report, IssueKind::Id3FrameIssue));
    assert!(!plan_clean(&report, &CleanOptions::default()).will_modify);
    let plan = plan_clean(&report, &CleanOptions::strip_tags_only());
    assert_eq!(plan.dropped_segments, 3);
    assert!(!plan.will_rebuild_xing);
    let result = clean_bytes(&input, &report, &CleanOptions::strip_tags_only()).unwrap();
    assert_eq!(result, [header, raw_audio].concat());
    assert!(scan_bytes(&result).is_clean());
}

#[cfg(unix)]
#[test]
fn linked_source_is_never_replaced_or_backed_up() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("fixture.mp3");
    let linked = dir.path().join("hardlinked.mp3");
    let symlink = dir.path().join("symlink.mp3");
    let original = b"synthetic linked contents";
    std::fs::write(&source, original).unwrap();
    std::fs::hard_link(&source, &linked).unwrap();
    std::os::unix::fs::symlink(&source, &symlink).unwrap();
    for path in [&source, &linked, &symlink] {
        assert!(apply_clean(path, &CleanOptions::default()).is_err());
        assert_eq!(std::fs::read(path).unwrap(), original);
        let mut backup_path = path.as_os_str().to_os_string();
        backup_path.push(".bak");
        assert!(!std::path::Path::new(&backup_path).exists());
    }
}
