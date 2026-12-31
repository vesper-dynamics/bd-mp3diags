# bd-mp3diags · handoff

Updated 2026-12-31.

## True now

- Finds structural MP3 problems and repairs them without re-encoding.
- Scans never write. Repair applies only to the previewed files, keeps a backup
  and refuses linked files. Stripping tags is a separate choice.

## Broken or untested

- No lock against another program editing the file at the last moment.
- Large real libraries are unmeasured. Missing C++ features are in [parity](docs/parity.md).

## Next

- Pick the next gap from the parity list by real need.
