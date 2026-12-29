# Changelog

## 0.5.0-dev

- Fix a GPUI startup panic on client-decorated Wayland windows by using the shared close-button hover style once. Verified with a native window capture on an isolated nested compositor.

- Refuse Unix hardlinked repair targets and recheck identity, metadata and contents before replacement.

- Initial Baby Dragon workspace release (`bd-mp3-core`, `bd-mp3diags-cli`, `bd-mp3diags`).
- Pure-Rust binary MP3 scanner, lossless cleaner, parallel batch engine, CLI, and virtualized GPUI spreadsheet application.

- Expand MPEG continuity, VBR count and ID3/APE/trailer diagnostics, including malformed picture envelopes.
- Make repair previews read-only and require explicit Apply in CLI and desktop; freeze the target scope and preserve the default backup.
- Verify recognized audio and retained metadata byte-for-byte; preserve encoder extensions, distinct tags and uncertain streams.
- Add separate explicit tag stripping (including embedded cover art) while preserving MPEG frames and VBR playback metadata.
