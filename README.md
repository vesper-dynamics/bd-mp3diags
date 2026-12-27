# bd-mp3diags

A fast, pure-Rust MP3 structural scanner and lossless cleaner for large music collections, with a native GPUI spreadsheet interface and a headless CLI.

**Status:** `0.5.0-dev` · Linux (Wayland & X11) · Pure Rust · `#![forbid(unsafe_code)]` · `#![deny(missing_docs)]`

Inspired by [MP3 Diags](https://github.com/mciobanu/mp3diags), `bd-mp3diags` intentionally leaves out tag editing and file renaming to focus entirely on what other tools skip: inspecting the binary stream structure of MP3 files and safely removing corruption without re-encoding.

## What it detects and can repair

- **Null streams (`NullStream`):** Runs of zero bytes before, between, or after valid streams.
- **Unknown / junk streams (`UnknownStream`):** Stray non-MP3 bytes, downloader artifacts, or corrupt garbage between valid blocks.
- **Truncated frames (`TruncatedFrame`):** Incomplete trailing MPEG audio frames that cause glitches or player warnings.
- **MPEG continuity:** Detects mixed versions, layers or sample rates, channel/CRC protection changes, split runs, and unconfirmed sync. Mixed or ambiguous audio is not automatically repaired.
- **VBR metadata (`Xing` / `Info` / `VBRI`):** Checks frame and byte counts, detects later or malformed headers, and inserts or corrects simple Xing/Info frames. Encoder-specific extensions and VBRI tables are not rewritten.
- **Metadata:** Recognizes leading and trailing ID3, footer-only APEv2, and Lyrics3; flags duplicate or misplaced containers, malformed uncompressed ID3 frame lengths, text encoding bytes and picture envelopes. Normal cleanup removes only byte-identical ID3v2 duplicates.

## Explicit writes only

Scan and inspect are read-only. The desktop offers **Preview Repair**, **Preview Visible** (only the filtered fixable rows), and **Preview Strip Tags** for the selected file. A separate **Apply** action writes the previewed paths. CLI `clean` and `strip-tags` also preview by default; only `--apply` writes.

Strip Tags is an independent operation: remove recognized ID3v2 (including embedded cover art), ID3v1, APEv2 and Lyrics3 containers without cleaning junk or changing MPEG audio or VBR playback headers. It can strip a bounded ID3v2 tag with malformed internal frames; ambiguous outer boundaries require manual review.

Before replacing a file, the cleaner verifies every recognized audio byte and retained metadata block, checks the original source bytes again, and uses same-directory atomic replacement. Backups are enabled by default; existing backup names are never overwritten. Symlinks and uncertain layouts are refused. Keep an independent backup of important collections and begin with a disposable copy. No audio decoding or reconstruction is performed.

## Built for large collections

- **Bounded parallel scanning:** Uses bounded workers (up to 16 for scans); each worker reads one file into memory and retains only compact row summaries.
- **Virtualized GPUI spreadsheet:** Renders only visible rows via `gpui::uniform_list`, keeping scrolling and filtering smooth even across tens of thousands of files.
- **Safe atomic writes:** Repairs write to a temporary file in the same directory and atomically replace the original (with default-on `.bak` backups and explicit preview/apply).

## Workspace layout

| Crate | Path | Responsibility |
|---|---|---|
| `bd-mp3-core` | [crates/mp3-core](crates/mp3-core/src/lib.rs) | Binary MP3 segment parser, diagnostics, lossless cleaner, and parallel batch engine. |
| `bd-mp3diags-cli` | [crates/mp3-cli](crates/mp3-cli/src/main.rs) | Headless CLI (`scan`, `inspect`, `clean`) with plain text and JSON output. |
| `bd-mp3diags` | [crates/mp3-gui](crates/mp3-gui/src/main.rs) | Native GPUI spreadsheet desktop app built on `bd-gui` and `bd-theme`. |

See [docs/architecture.md](docs/architecture.md) for module boundaries and [the C++ comparison](docs/parity.md) for coverage and remaining gaps.

## Try it

Use Rust `1.100.1` on Linux with sibling Baby Dragon checkouts (`../bd-gui`, `../bd-theme`).

```sh
# Launch the GPUI spreadsheet app (optionally pass a music directory)
cargo run --locked -p bd-mp3diags -- /path/to/music

# Scan a collection from the terminal (issues only)
cargo run --locked -p bd-mp3diags-cli -- scan /path/to/music --issues-only

# Inspect every binary segment of a single MP3 file
cargo run --locked -p bd-mp3diags-cli -- inspect track.mp3

# Preview, then explicitly repair a selected file (backup on by default)
cargo run --locked -p bd-mp3diags-cli -- clean track.mp3
cargo run --locked -p bd-mp3diags-cli -- clean track.mp3 --apply

# Preview, then explicitly strip tags including embedded cover images
cargo run --locked -p bd-mp3diags-cli -- strip-tags track.mp3
cargo run --locked -p bd-mp3diags-cli -- strip-tags track.mp3 --apply
```

Run `./scripts/check` to execute formatting, Clippy, tests, rustdoc, and CLI/GUI smoke checks.

Click the theme name in the title bar to cycle through all twelve shared Baby Dragon desktop themes.

The theme switcher follows the shared Baby Dragon appearance setting. A
deliberate theme selection updates `~/.config/baby-dragon/settings.json`
(or XDG_CONFIG_HOME) and repaints other running updated GUI applications.
No settings file is created on startup. Older running binaries must be restarted
once to opt in to live synchronization.
