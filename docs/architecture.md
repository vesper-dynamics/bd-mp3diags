# Architecture

`bd-mp3diags` separates binary MP3 analysis from user interfaces so the CLI, the GPUI desktop app, and future tools share one authoritative engine.

## Crate boundaries

```text
bd-mp3diags (GPUI app) ──▶ bd-gui ──▶ bd-theme
        │
        ▼
   bd-mp3-core  ◀── bd-mp3diags-cli (CLI)
```

`bd-mp3-core` has zero UI dependencies and zero unsafe code.

## Inside `crates/mp3-core`

Each file owns one narrow concern:

- `src/model.rs` — Immutable report types (`Segment`, `SegmentKind`, `IssueKind`, `Severity`, `Diagnostic`, `AudioSummary`, `FileReport`, `FileRow`).
- `src/mpeg.rs` — 4-byte MPEG 1/2/2.5 Layer I/II/III frame header decoding, bitrate/sample-rate tables, frame byte lengths, and multi-frame sync verification.
- `src/vbr.rs` — `Xing` / `Info` / LAME and `VBRI` header detection, validation, and lossless `Xing` header frame synthesis.
- `src/tags.rs` — Container framing for ID3v2 (2.2/2.3/2.4), ID3v1/1.1, APEv2, and Lyrics3 so the scanner treats valid tags as opaque preserved blocks and flags corrupt or duplicate containers.
- `src/scanner.rs` — Single-pass segment scanner that classifies every byte range of an MP3 file into typed `Segment`s and emits `Diagnostic`s.
- `src/cleaner.rs` — Pure `CleanPlan` builder and atomic file writer (`apply_clean`) that streams kept byte ranges, drops junk/null/truncated segments, and optionally inserts a rebuilt `Xing` frame.
- `src/batch.rs` — Recursive `.mp3` directory walker and bounded worker pool (`std::thread::available_parallelism()`) with streaming progress and cancellation.

## Scaling to large collections (50,000+ files)

1. **Compact row representation:** Batch scans store lightweight `FileRow` summaries (path, size, audio stats, issue bitflags) rather than keeping every file's full `Vec<Segment>` in memory. Full segment inspection is loaded on demand when a user clicks a row.
2. **Bounded concurrency:** The worker pool caps concurrent open files to CPU parallelism so scanning huge libraries never exhausts file descriptors or RAM.
3. **Virtualized rendering:** `crates/mp3-gui/src/grid.rs` uses `gpui::uniform_list` so GPUI only lays out and paints the rows visible in the viewport.

## Inside `crates/mp3-gui`

- `src/state.rs` — Pure state machine (rows, filter mode, search query, sort column/direction, selection, background job progress).
- `src/grid.rs` — Spreadsheet header and virtualized row renderer with per-category issue markers (`Null`, `Junk`, `VBR`, `Trunc`, `Tags`).
- `src/inspector.rs` — Selected-file segment map, plain-English diagnostic list, and dry-run/clean controls.
- `src/app.rs` — GPUI root entity wiring toolbar, background scan/clean polling, keyboard navigation, and theme switching.
