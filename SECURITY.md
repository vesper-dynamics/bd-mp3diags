# Security

`bd-mp3diags` is a local, offline-only tool. It makes no network connections and collects no telemetry.

- All crates forbid unsafe Rust (`#![forbid(unsafe_code)]`).
- Binary parsing treats every input MP3 file as untrusted bytes with bounds-checked arithmetic.
- File cleaning writes to a temporary file in the same directory and performs an atomic replacement; pass `--backup` (enabled by default in the GUI) to retain `.bak` originals.
