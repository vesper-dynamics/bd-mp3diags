# Working on bd-mp3diags

`bd-mp3diags` is a Baby Dragon Rust workspace for scanning and losslessly cleaning large MP3 collections.

## Start with one behavior

1. Check `git status --short --branch` and recent commits. Read [README.md](README.md), [HANDOFF.md](HANDOFF.md), and [docs/architecture.md](docs/architecture.md).
2. Keep every source file small and single-purpose. Do not let any module grow into a monolith; split by domain responsibility.
3. Keep all binary parsing, diagnostics, lossless cleaning, and parallel batch scanning inside `crates/mp3-core` with zero GUI dependencies.
4. Keep `crates/mp3-gui/src/state.rs` pure and headless so sorting, filtering, selection, and clean-plan state transitions are unit-testable without a display server.
5. Scan and preview must never write. Repair and metadata stripping require explicit Apply to the previewed target set; CLI requires `--apply`. Never mutate an MP3 file in place. Verify recognized audio and all retained metadata, then use same-directory atomic replacement with default-on `.bak` preservation. Never overwrite an existing backup.
6. Run `./scripts/check` before committing. Never weaken a test, lint, or `#![forbid(unsafe_code)]` / `#![deny(missing_docs)]` gate.
