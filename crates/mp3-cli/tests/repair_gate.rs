//! Exercise the actual command line without modifying any user collection.
use bd_mp3_core::mpeg::{ChannelMode, FrameHeader, MpegVersion, encode_layer3_header};
use std::process::Command;

#[test]
fn repair_requires_explicit_apply() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("test.mp3");
    let h = encode_layer3_header(MpegVersion::V1, 44100, ChannelMode::JointStereo, 128).unwrap();
    let mut frame = vec![0x55; FrameHeader::parse(&h).unwrap().frame_len];
    frame[..4].copy_from_slice(&h);
    let audio = frame.repeat(4);
    let mut dirty = vec![0; 64];
    dirty.extend(&audio);
    std::fs::write(&path, &dirty).unwrap();
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_bd-mp3diags-cli"))
            .arg("clean")
            .arg(&path)
            .args(args)
            .output()
            .unwrap()
    };
    let preview = run(&[]);
    assert!(preview.status.success());
    assert!(String::from_utf8_lossy(&preview.stdout).contains("Dry run"));
    assert_eq!(std::fs::read(&path).unwrap(), dirty);
    assert!(!path.with_extension("mp3.bak").exists());
    assert!(!run(&["--dry-run", "--apply"]).status.success());
    assert_eq!(std::fs::read(&path).unwrap(), dirty);
    assert!(run(&["--apply"]).status.success());
    assert_eq!(std::fs::read(&path).unwrap(), audio);
    assert_eq!(
        std::fs::read(path.with_extension("mp3.bak")).unwrap(),
        dirty
    );
}

#[test]
fn strip_tags_is_separate_and_explicit() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("tagged.mp3");
    let h = encode_layer3_header(MpegVersion::V1, 44100, ChannelMode::JointStereo, 128).unwrap();
    let mut frame = vec![0x55; FrameHeader::parse(&h).unwrap().frame_len];
    frame[..4].copy_from_slice(&h);
    let audio = frame.repeat(4);
    let tagged = [b"ID3\x03\x00\x00\x00\x00\x00\x00".to_vec(), audio.clone()].concat();
    std::fs::write(&path, &tagged).unwrap();
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_bd-mp3diags-cli"))
            .arg("strip-tags")
            .arg(&path)
            .args(args)
            .output()
            .unwrap()
    };
    assert!(run(&[]).status.success());
    assert_eq!(std::fs::read(&path).unwrap(), tagged);
    assert!(run(&["--apply"]).status.success());
    assert_eq!(std::fs::read(&path).unwrap(), audio);
    assert_eq!(
        std::fs::read(path.with_extension("mp3.bak")).unwrap(),
        tagged
    );
}
