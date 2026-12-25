# Roadmap

## Completed in `0.5.0-dev`

- Pure-Rust binary MP3 segment scanner (`NullStream`, `UnknownStream`, `TruncatedFrame`, `Xing`/`Info`/`VBRI`, `Id3v2`, `Id3v1`, `ApeV2`, `Lyrics3`).
- Lossless atomic cleaner with dry-run planning, optional `.bak` backups, and `Xing` VBR header synthesis.
- Parallel collection scanner designed for large libraries.
- Headless CLI (`bd-mp3diags-cli`) with plain text and JSON output.
- Native GPUI spreadsheet app (`bd-mp3diags`) built on `bd-gui` and `bd-theme`.

## Planned next

- Native folder picker dialog integration (XDG Desktop Portal) alongside path entry.
- Persistent scan cache (mtime + size) so re-opening a 50,000-file library is instantaneous.
- LAME CRC verification and ReplayGain tag inspection.
- Export diagnostic reports to CSV/JSON from the GUI.
