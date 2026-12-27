//! Pure-Rust binary MP3 structural scanner, lossless cleaner, and parallel batch engine.
//!
//! This crate inspects the raw byte structure of MP3 files—MPEG audio frames,
//! `Xing`/`Info`/`VBRI` headers, `ID3v2`/`ID3v1`/`APEv2`/`Lyrics3` containers,
//! null padding streams, unknown junk bytes, and truncated frames—and repairs
//! structural issues losslessly without re-encoding audio.

pub mod batch;
pub mod cleaner;
mod diagnostics;
mod id3_frames;
pub mod model;
pub mod mpeg;
pub mod scanner;
pub mod tags;
pub mod vbr;

pub use batch::{
    BatchCleanSummary, ScanEvent, ScanHandle, clean_paths_parallel, collect_mp3_paths,
    spawn_directory_scan,
};
pub use cleaner::{CleanOptions, CleanPlan, CleanResult, apply_clean, clean_bytes, plan_clean};
pub use model::{
    AudioSummary, Diagnostic, FileReport, FileRow, IssueFlags, IssueKind, Segment, SegmentKind,
    Severity,
};
pub use scanner::{scan_bytes, scan_file};
