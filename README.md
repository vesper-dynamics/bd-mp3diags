# bd-mp3diags

A fast, pure-Rust MP3 structural scanner and lossless cleaner for large music collections, with a native GPUI spreadsheet interface and a headless CLI.

**Status:** `0.5.0-dev` · Linux (Wayland & X11) · Pure Rust · `#![forbid(unsafe_code)]` · `#![deny(missing_docs)]`

Inspired by [MP3 Diags](https://github.com/mciobanu/mp3diags), `bd-mp3diags` intentionally leaves out tag editing and file renaming to focus entirely on what other tools skip: inspecting the binary stream structure of MP3 files and safely removing corruption without re-encoding.

## What it detects and fixes

- **Null streams (`NullStream`):** Runs of zero bytes before, between, or after valid streams.
- **Unknown / junk streams (`UnknownStream`):** Stray non-MP3 bytes, downloader artifacts, or corrupt garbage between valid blocks.
- **Truncated frames (`TruncatedFrame`):** Incomplete trailing MPEG audio frames that cause glitches or player warnings.
- **Missing or broken VBR headers (`Xing` / `Info` / `VBRI`):** Detects VBR files without a VBR header or with mismatched frame/byte counts, and rebuilds an accurate `Xing` header losslessly.
- **Duplicate or corrupt tag containers:** Flags duplicate ID3v2 headers and truncated or malformed ID3v2, APEv2, or Lyrics3 blocks.

## Built for large collections

- **Bounded parallel scanning:** Uses a fixed-size worker pool sized to CPU cores and streams files without holding raw audio bytes in memory.
- **Virtualized GPUI spreadsheet:** Renders only visible rows via `gpui::uniform_list`, keeping scrolling and filtering smooth even across tens of thousands of files.
- **Safe atomic writes:** Repairs write to a temporary file in the same directory and atomically replace the original (with optional `.bak` backups and dry-run plans).

## Workspace layout

| Crate | Path | Responsibility |
|---|---|---|
| `bd-mp3-core` | [crates/mp3-core](crates/mp3-core/src/lib.rs) | Binary MP3 segment parser, diagnostics, lossless cleaner, and parallel batch engine. |
| `bd-mp3diags-cli` | [crates/mp3-cli](crates/mp3-cli/src/main.rs) | Headless CLI (`scan`, `inspect`, `clean`) with plain text and JSON output. |
| `bd-mp3diags` | [crates/mp3-gui](crates/mp3-gui/src/main.rs) | Native GPUI spreadsheet desktop app built on `bd-gui` and `bd-theme`. |

See [docs/architecture.md](docs/architecture.md) for module boundaries and data flow.

## Try it

Use Rust `1.100.1` on Linux with sibling Baby Dragon checkouts (`../bd-gui`, `../bd-theme`).

```sh
# Launch the GPUI spreadsheet app (optionally pass a music directory)
cargo run --locked -p bd-mp3diags -- /path/to/music

# Scan a collection from the terminal (issues only)
cargo run --locked -p bd-mp3diags-cli -- scan /path/to/music --issues-only

# Inspect every binary segment of a single MP3 file
cargo run --locked -p bd-mp3diags-cli -- inspect track.mp3

# Preview or apply lossless cleanup (with .bak backups)
cargo run --locked -p bd-mp3diags-cli -- clean /path/to/music --dry-run
cargo run --locked -p bd-mp3diags-cli -- clean /path/to/music --backup
```

Run `./scripts/check` to execute formatting, Clippy, tests, rustdoc, and CLI/GUI smoke checks.
