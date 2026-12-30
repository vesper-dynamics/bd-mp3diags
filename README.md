<img src="assets/icons/hicolor/256x256/apps/org.babydragon.mp3diags.png" alt="Baby Dragon MP3 Diags icon" width="96" height="96">

# bd-mp3diags

**Inspect the stream. Preview the repair. Preserve the audio.**

A Rust MP3 structural scanner and lossless cleaner with a native GPUI collection view and headless CLI, part of the [Baby Dragon suite](https://github.com/vesper-dynamics/baby-dragon).

`0.5.0-dev` · Linux (Wayland & X11) · Rust / GPUI · [MIT](LICENSE)

[Diagnostics](#what-it-detects-and-can-repair) · [Safety](#explicit-writes-only) · [Build and run](#build-and-run) · [CLI examples](#cli-examples) · [Development](#development)

![MP3 Diags showing synthetic clean and damaged files in its scan grid](assets/screenshots/main.png)

*A native GPUI window running through an isolated XWayland display, showing the scan grid and selected-file stream inspector. All tracks shown are generated silent test files, with two intentionally corrupted copies.*

Inspired by [Marian Ciobanu's MP3 Diags](https://github.com/mciobanu/mp3diags), this is an independent Rust implementation, not a port of the GPL C++ code. It leaves out tag editing, online metadata retrieval and file renaming to focus on binary MP3 stream diagnostics and safe structural repairs without re-encoding. The separate [modern C++/Qt 6 fork](https://github.com/vesper-dynamics/mp3diags) remains available.

## What it detects and can repair

- **Null streams (`NullStream`):** Runs of zero bytes before, between, or after valid streams.
- **Unknown / junk streams (`UnknownStream`):** Stray non-MP3 bytes, downloader artifacts, or corrupt garbage between valid blocks.
- **Truncated frames (`TruncatedFrame`):** Incomplete trailing MPEG audio frames that cause glitches or player warnings.
- **MPEG continuity:** Detects mixed versions, layers or sample rates, channel/CRC protection changes, split runs, and unconfirmed sync. Mixed or ambiguous audio is not automatically repaired.
- **VBR metadata (`Xing` / `Info` / `VBRI`):** Checks frame and byte counts, detects later or malformed headers, and inserts or corrects simple Xing/Info frames. Encoder-specific extensions and VBRI tables are not rewritten.
- **Metadata:** Recognizes leading and trailing ID3, footer-only APEv2, and Lyrics3; flags duplicate or misplaced containers, malformed uncompressed ID3 frame lengths, text encoding bytes and picture envelopes. Normal cleanup removes only byte-identical ID3v2 duplicates.

## Explicit writes only

Scan and inspect are read-only. The desktop offers **Preview Repair**, **Preview Visible** (in the hamburger menu; only filtered fixable rows), and **Preview Strip Tags** for the selected file. A separate **Apply** action writes the previewed paths. CLI `clean` and `strip-tags` also preview by default; only `--apply` writes.

Strip Tags is an independent operation: remove recognized ID3v2 (including embedded cover art), ID3v1, APEv2 and Lyrics3 containers without cleaning junk or changing MPEG audio or VBR playback headers. It can strip a bounded ID3v2 tag with malformed internal frames; ambiguous outer boundaries require manual review.

Before replacing a file, the cleaner verifies every recognized audio byte and retained metadata block, checks the original source bytes again, and uses same-directory atomic replacement. Backups are enabled by default and controlled in the hamburger menu; existing backup names are never overwritten. Symlinks and uncertain layouts are refused. Keep an independent backup of important collections and begin with a disposable copy. No audio decoding or reconstruction is performed.

## Built for large collections

- **Bounded parallel scanning:** Uses bounded workers (up to 16 for scans); each worker reads one file into memory and retains only compact row summaries.
- **Virtualized GPUI spreadsheet:** Renders only visible rows via `gpui::uniform_list`, keeping scrolling and filtering smooth even across tens of thousands of files.
- **Safe atomic writes:** Repairs write to a temporary file in the same directory and atomically replace the original (with default-on `.bak` backups and explicit preview/apply).

## Build and run

Requires Linux, the pinned Rust toolchain (`1.100.1`) and GPUI Linux development libraries. Baby Dragon libraries use sibling checkouts.

On Arch Linux, common build prerequisites are `base-devel`, `rustup`, `clang`, `cmake`, `pkgconf`, `python`, `wayland`, `libxcb`, `libxkbcommon`, `libxkbcommon-x11`, `fontconfig`, `freetype2`, `mesa`, `libglvnd`, and `vulkan-icd-loader`, with a working Vulkan driver and installed fonts.

From a shared workspace directory, clone these repositories next to each other (skip any you already have):

```sh
for repo in bd-theme bd-search bd-ui bd-editor bd-gui bd-mp3diags; do
    git clone "https://github.com/vesper-dynamics/${repo}.git"
done
cd bd-mp3diags
cargo run --locked -p bd-mp3diags -- /path/to/music
```

The GUI shows a virtualized grid of scan results, stream diagnostics for the selected file, and a separate preview/apply repair workflow. Scanning never changes the collection.

For an optional desktop shortcut, build the binary and explicitly install the supplied [desktop entry](assets/org.babydragon.mp3diags.desktop) and user icons:

```sh
cargo build --release --locked -p bd-mp3diags
./scripts/install-desktop
```

This creates or updates a user-space binary symlink in `~/.local/bin` and installs the entry and hicolor icons under your user data directory. Ensure that bin directory is on your PATH.

### CLI examples

```sh
# Scan a collection (issues only; read-only)
cargo run --locked -p bd-mp3diags-cli -- scan /path/to/music --issues-only

# Inspect every binary segment of a single MP3 file (read-only)
cargo run --locked -p bd-mp3diags-cli -- inspect track.mp3

# Preview repairs; explicitly apply only to a disposable file copy
cargo run --locked -p bd-mp3diags-cli -- clean disposable-copy.mp3
cargo run --locked -p bd-mp3diags-cli -- clean disposable-copy.mp3 --apply

# Preview tag removal; explicitly apply only to a disposable file copy
cargo run --locked -p bd-mp3diags-cli -- strip-tags disposable-copy.mp3
cargo run --locked -p bd-mp3diags-cli -- strip-tags disposable-copy.mp3 --apply
```

Backups are enabled by default; existing backup names are never overwritten. See the CLI's `--help` for additional switches, including JSON output from scan and inspect.

## Appearance

MP3 Diags follows the shared Baby Dragon appearance setting. Choose any of the twelve palettes in Control Center; the shared setting repaints running updated GUI applications. No shared theme settings file is created on startup. Older running binaries must be restarted once to opt in to live synchronization.

## Development

| Crate | Responsibility |
| --- | --- |
| [bd-mp3-core](crates/mp3-core/) | Binary MP3 segment parser, diagnostics, lossless cleaner and parallel batch engine. |
| [bd-mp3diags-cli](crates/mp3-cli/) | Headless scan, inspect, clean and strip-tags commands with explicit write gates. |
| [bd-mp3diags](crates/mp3-gui/) | Native GPUI spreadsheet app, built on [bd-gui](https://github.com/vesper-dynamics/bd-gui) and [bd-theme](https://github.com/vesper-dynamics/bd-theme). |

```sh
./scripts/check
```

Runs formatting, strict Clippy, tests, rustdoc and CLI/GUI help smoke checks. `./scripts/visual-smoke` also exercises the native menu and inspector, then previews repairs against private silent fixtures without writing to them. The workspace forbids unsafe code and requires public API documentation.

- [Architecture](docs/architecture.md) and [C++ comparison](docs/parity.md): module boundaries, coverage and remaining gaps.
- [Verification and handoff](HANDOFF.md), [roadmap](ROADMAP.md) and [contributing](CONTRIBUTING.md).
- [License](LICENSE): MIT.
