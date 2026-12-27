# Scope compared with MP3 Diags (C++ / Qt)

The Rust app is an independent implementation, not a port. This is a capability comparison against the streamlined C++ fork's exposed diagnostic categories, not an assertion of identical parser behavior or full parity.

| Area | Rust coverage | Still open |
| --- | --- | --- |
| MPEG stream structure | Frame length and sync; null/junk/truncated ranges; split runs; version/layer/rate and channel/CRC protection changes | CRC checksum and bit-reservoir validation, decoder-level errors, free-format audio, configurable quality thresholds |
| VBR headers | Xing/Info/VBRI recognition; misplaced/malformed headers; count and byte mismatch; simple Xing repair/insertion | Encoder extension/LAME checksum and gapless verification; VBRI seek-table repair; exact compatibility with every encoder |
| Metadata | ID3v2 envelopes and basic internal frame/encoding/picture envelope checks; ID3v1; footer-only and header/footer APEv2; Lyrics3; duplicate/misplaced containers | Full tag content, encoding/unsync decoding, image validation and display, ReplayGain interpretation, APE item and Lyrics3 field validation |
| Repair | Explicit preview/apply; same-directory atomic replacement; byte preservation, backup protection; separate all-tag stripping of recognized bounded containers | Rescuing ambiguous/corrupt outer tag boundaries; advanced transformations; specialized tag-frame repair |
| Collection | Parallel scanning, virtualized list, column flags, filter/sort, selected-file diagnostics; CLI JSON | Persistent scan cache, configurable individual diagnostic filters, GUI export, physical desktop validation |

The original author's GPL C++ implementation is not copied into this MIT project. No tag editor, renamer or online music metadata retrieval is planned. Strip Tags is intentionally independent of audio repair; no source file is written during scan or preview.
