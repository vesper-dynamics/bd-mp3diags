# Handoff & Verification Record

**Status:** `0.5.0-dev` · Verified on Linux (`Rust 1.100.1`, edition `2024`).

## Verification run

Executed `./scripts/check` (offline with `CARGO_NET_OFFLINE=true`):

- `cargo fmt --all --check` — pass
- `cargo clippy --workspace --locked --all-targets -- -D warnings` — pass (zero warnings, `#![forbid(unsafe_code)]`, `#![deny(missing_docs)]`)
- `cargo test --workspace --locked` — pass (8/8 tests: CBR clean verification, null/unknown/truncated detection & stripping, VBR `Xing` header synthesis, duplicate ID3v2 removal, atomic write + `.bak` backup, 200-file parallel scan & clean, GUI state filtering/sorting/formatting)
- `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --locked --no-deps` — pass
- `cargo run --locked -p bd-mp3diags-cli -- --help` — pass
- `cargo run --locked -p bd-mp3diags -- --help` — pass

## Known gaps / next steps

- Interactive Wayland/X11 window visual verification should be run on a live desktop session with `(cd bd-mp3diags && cargo run --locked -p bd-mp3diags -- /path/to/music)`.
- Native OS folder picker dialog (XDG Desktop Portal) is planned; for now, pass a folder on the command line or click the path input bar in the toolbar.
