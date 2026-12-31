# Working on bd-mp3diags

Scan and losslessly clean large MP3 collections.

Follow the [shared rules](../baby-dragon/AGENTS.md). [HANDOFF.md](HANDOFF.md) says what is true now.

**Start in** [docs/architecture.md](docs/architecture.md).

**Rules here**

- Parsing, diagnostics, cleaning and batch scans stay in `crates/mp3-core` with no GUI dependencies.
- Keep `crates/mp3-gui/src/state.rs` pure and headless.
- Scan and preview never write. Repair needs explicit Apply to the previewed files; the CLI needs `--apply`.
- Never mutate an MP3 in place. Verify audio and retained metadata, then replace atomically with a
  default-on `.bak`. Never overwrite an existing backup.
- Never weaken `#![forbid(unsafe_code)]` or `#![deny(missing_docs)]`.
