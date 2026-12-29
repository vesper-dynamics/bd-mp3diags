# Handoff & Verification Record

## 2026-12-28 · Audit tightening

Cleanup now rejects Unix hardlinked sources before creating any backup or replacement, and revalidates source identity (Unix device/inode/ctime), mode and contents before committing. Synthetic linked-target tests confirm the original and links stay unchanged and no backup is created. The checks reduce ordinary path replacement races, not hostile concurrency.

**Status:** `0.5.0-dev` · Linux · Rust 1.100.1

## 2026-12-26 · Structural diagnostics and explicit repair

The Rust independent implementation now recognizes mixed MPEG formats, channel/CRC protection changes, misplaced/malformed VBR metadata, byte-count mismatches, footer-only APEv2, duplicate/misplaced metadata and malformed ID3v2 frame/picture envelopes. Corrected MPEG Layer I padding and MPEG2 Layer II frame length. Ordinary repair preserves nonidentical metadata, encoder extensions and ambiguous streams. Explicit tag stripping removes recognized tag containers (including cover art) only, preserving MPEG audio and playback metadata.

Scan/inspect are read-only. CLI `clean` and `strip-tags` are read-only previews without `--apply`; desktop previews freeze exact selected or filtered paths before Apply. Changing filters, selection or backup settings cancels the preview. Defaults preserve backups and reject a backup collision. The cleaner compares recognized audio, retained metadata and unmodified playback header bytes before atomic replacement, then checks source bytes again. It cannot provide exclusive locking against concurrent editors between the last check and rename.

## GUI foundation integration

The GUI uses reusable bd-gui native text fields for path and search, a named window, and keyboard-accessible explicit Apply. Path edits invalidate repair previews and only a scan action changes the scanned root. Full check passes (20 tests); no physical GUI test of the migrated controls yet.

## Verification

`CARGO_NET_OFFLINE=true ./scripts/check` passed formatting, strict Clippy, 20 tests, rustdoc and both executable help checks. Tests exercise mixed streams, trailer preservation, malformed tags, VBR counts/encoder preservation, exact byte preservation, backup collisions, explicit CLI and GUI state gates, and a synthetic 200-file collection.

Additional disposable encoder smoke checks: FFmpeg/libmp3lame generated CBR silence, VBR white noise and VBR with a synthetic one-pixel PNG cover. CBR and VBR reported clean; preview kept the source unchanged, explicit repair reproduced the original CBR file byte-for-byte, and explicit tag stripping left the encoded audio and Xing header byte-identical. FFmpeg decoded the results without errors. No user music was read or modified.

## Remaining

No physical Wayland/X11 GUI test in this pass. No fresh large-library measurements. See [parity.md](docs/parity.md) for remaining C++ feature coverage and limitations.

## Content-first application design

A single 42px header holds the folder, scan, filter and shared window controls
when width permits, with a scrollable compact-width fallback. The hamburger
menu owns visible-file repair previews and backup preference. Appearance
follows shared settings rather than a permanent theme switch; the inspector
appears only when a file is selected and can be closed. Preview continues to
freeze exact paths and require separate Apply. Strict checks and actual private
Wayland input/capture passed, including menu open/dismiss, file selection,
inspector close and batch review with five silent synthetic MP3 hashes unchanged. Physical picker,
narrow-window and keyboard traversal remain unverified.

Wide header threshold includes font scale; the compact row takes over earlier
so scan controls cannot overlap the window actions. The actual private 1240px
window capture checks glyph pixels at all four trailing menu/window positions.
