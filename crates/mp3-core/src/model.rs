//! Immutable data types for MP3 segments, diagnostics, and compact collection rows.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Classification of a contiguous byte range inside an MP3 file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum SegmentKind {
    /// Valid ID3v2 tag container (`v2.2`, `v2.3`, or `v2.4`).
    Id3v2 {
        /// Major version (2, 3, or 4).
        major: u8,
        /// Revision byte.
        revision: u8,
    },
    /// Malformed or truncated ID3v2 tag container.
    CorruptId3v2,
    /// `Xing` or `Info` VBR/LAME metadata frame.
    XingHeader {
        /// Whether the tag was `Info` (CBR) rather than `Xing` (VBR).
        is_info: bool,
        /// Reported audio frame count, if present.
        frames: Option<u32>,
        /// Reported audio byte count, if present.
        bytes: Option<u32>,
    },
    /// Fraunhofer `VBRI` VBR metadata frame.
    VbriHeader {
        /// Reported audio frame count.
        frames: u32,
        /// Reported audio byte count.
        bytes: u32,
    },
    /// One or more consecutive valid MPEG audio frames.
    MpegAudio {
        /// Number of valid MPEG audio frames in this run.
        frame_count: u32,
    },
    /// Incomplete MPEG frame whose declared length extends past the next boundary or EOF.
    TruncatedFrame,
    /// Valid APEv2 tag container.
    ApeV2,
    /// Valid Lyrics3 v1/v2 container.
    Lyrics3,
    /// Valid 128-byte ID3v1 / ID3v1.1 footer tag.
    Id3v1,
    /// Run of zero bytes (`0x00`) outside valid audio frames and tags.
    NullStream,
    /// Unrecognized non-zero bytes outside valid audio frames and tags.
    UnknownStream,
}

/// One contiguous byte segment in an MP3 file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Segment {
    /// Byte offset from the start of the file.
    pub offset: u64,
    /// Length in bytes.
    pub len: u64,
    /// What this byte range represents.
    pub kind: SegmentKind,
}

impl Segment {
    /// Exclusive end byte offset of this segment.
    #[must_use]
    pub const fn end(&self) -> u64 {
        self.offset.saturating_add(self.len)
    }

    /// Short human-readable label for tables and segment maps.
    #[must_use]
    pub fn label(&self) -> &'static str {
        match self.kind {
            SegmentKind::Id3v2 { .. } => "ID3v2",
            SegmentKind::CorruptId3v2 => "Corrupt ID3v2",
            SegmentKind::XingHeader { is_info: false, .. } => "Xing VBR",
            SegmentKind::XingHeader { is_info: true, .. } => "Info Header",
            SegmentKind::VbriHeader { .. } => "VBRI",
            SegmentKind::MpegAudio { .. } => "MPEG Audio",
            SegmentKind::TruncatedFrame => "Truncated Frame",
            SegmentKind::ApeV2 => "APEv2",
            SegmentKind::Lyrics3 => "Lyrics3",
            SegmentKind::Id3v1 => "ID3v1",
            SegmentKind::NullStream => "Null Stream",
            SegmentKind::UnknownStream => "Unknown Stream",
        }
    }
}

/// Diagnostic severity level.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Severity {
    /// Informational note or minor cleanliness issue.
    Warning,
    /// Structural corruption that should be repaired.
    Error,
}

/// Specific structural issue detected in an MP3 file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum IssueKind {
    /// Null padding bytes (`0x00`) found outside valid frames/tags.
    NullStream,
    /// Unrecognized garbage bytes found outside valid frames/tags.
    UnknownStream,
    /// Incomplete MPEG audio frame truncated at EOF or before a trailing tag.
    TruncatedFrame,
    /// Variable-bitrate stream lacks a `Xing` or `VBRI` header.
    MissingVbrHeader,
    /// `Xing` or `VBRI` header frame/byte counts do not match actual audio frames.
    MismatchedVbrHeader,
    /// Invalid internal ID3v2 frame envelope or text encoding.
    Id3FrameIssue,
    /// More than one ID3v2 tag container found in the file.
    DuplicateId3v2,
    /// Corrupted or truncated ID3v2 tag container.
    CorruptId3v2,
    /// Multiple disjoint MPEG audio runs separated by non-audio data.
    BrokenAudioStream,
    /// MPEG version, layer, or sample rate changes between valid runs.
    MixedAudioFormat,
    /// MPEG channel mode changes within the audio.
    ChannelModeChanged,
    /// CRC protection changes between MPEG frames.
    CrcProtectionChanged,
    /// More than one VBR metadata frame or a VBR header after audio.
    MisplacedVbrHeader,
    /// Data resembles an unsupported or unconfirmed audio frame or metadata tag.
    AmbiguousData,
    /// ID3v1, APEv2, or Lyrics3 appears more than once.
    DuplicateMetadata,
    /// ID3v2 appears after audio, or a footer-style tag precedes audio.
    MisplacedMetadata,
    /// File contains no valid MPEG audio frames at all.
    NoAudioFrames,
}

/// Compact bitmask of issue categories for fast spreadsheet rendering and filtering.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct IssueFlags(u16);

impl IssueFlags {
    /// File has one or more null byte runs.
    pub const NULL_STREAM: u16 = 1 << 0;
    /// File has unrecognized junk/garbage bytes.
    pub const UNKNOWN_STREAM: u16 = 1 << 1;
    /// File has a truncated MPEG audio frame.
    pub const TRUNCATED_FRAME: u16 = 1 << 2;
    /// File is missing a VBR header or has mismatched VBR counts.
    pub const VBR_ISSUE: u16 = 1 << 3;
    /// File has duplicate or corrupt tag containers.
    pub const TAG_ISSUE: u16 = 1 << 4;
    /// File has broken/split audio runs or no audio at all.
    pub const AUDIO_ISSUE: u16 = 1 << 5;

    /// Empty flags (clean file).
    #[must_use]
    pub const fn empty() -> Self {
        Self(0)
    }

    /// Record a specific [`IssueKind`] in this bitmask.
    pub fn insert(&mut self, kind: IssueKind) {
        self.0 |= match kind {
            IssueKind::NullStream => Self::NULL_STREAM,
            IssueKind::UnknownStream => Self::UNKNOWN_STREAM,
            IssueKind::TruncatedFrame => Self::TRUNCATED_FRAME,
            IssueKind::MissingVbrHeader
            | IssueKind::MismatchedVbrHeader
            | IssueKind::MisplacedVbrHeader => Self::VBR_ISSUE,
            IssueKind::Id3FrameIssue
            | IssueKind::DuplicateId3v2
            | IssueKind::CorruptId3v2
            | IssueKind::DuplicateMetadata
            | IssueKind::MisplacedMetadata => Self::TAG_ISSUE,
            IssueKind::BrokenAudioStream
            | IssueKind::NoAudioFrames
            | IssueKind::MixedAudioFormat
            | IssueKind::ChannelModeChanged
            | IssueKind::CrcProtectionChanged
            | IssueKind::AmbiguousData => Self::AUDIO_ISSUE,
        };
    }

    /// Returns `true` if the given flag bit is set.
    #[must_use]
    pub const fn contains(self, bit: u16) -> bool {
        (self.0 & bit) != 0
    }

    /// Returns `true` if no issues are flagged.
    #[must_use]
    pub const fn is_clean(self) -> bool {
        self.0 == 0
    }

    /// Number of distinct issue categories flagged.
    #[must_use]
    pub const fn category_count(self) -> u32 {
        self.0.count_ones()
    }
}

/// One structured diagnostic finding at a specific byte range.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Diagnostic {
    /// Issue classification.
    pub kind: IssueKind,
    /// Warning vs error severity.
    pub severity: Severity,
    /// Byte offset where the issue begins.
    pub offset: u64,
    /// Byte length affected by the issue.
    pub len: u64,
    /// Plain-English explanation for the user.
    pub message: String,
    /// Whether the lossless cleaner can automatically repair this issue.
    pub fixable: bool,
}

/// Summary of decoded MPEG audio properties for a file.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AudioSummary {
    /// Total valid audio frames (excluding Xing/VBRI header frames).
    pub frame_count: u32,
    /// Total audio payload bytes (excluding Xing/VBRI header frames).
    pub audio_bytes: u64,
    /// Duration in whole milliseconds.
    pub duration_ms: u64,
    /// Average bitrate in kbps.
    pub avg_bitrate_kbps: u32,
    /// Sample rate in Hz (e.g., 44100 or 48000).
    pub sample_rate_hz: u32,
    /// True if frame bitrates vary across the stream.
    pub is_vbr: bool,
    /// Short MPEG format label (e.g., `"MPEG1 L3"`).
    pub format_label: String,
}

/// Full structural scan report for a single MP3 file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileReport {
    /// File path (empty when scanned from in-memory bytes).
    pub path: PathBuf,
    /// Total file size in bytes.
    pub file_size: u64,
    /// Contiguous segments covering `0..file_size`.
    pub segments: Vec<Segment>,
    /// All detected structural issues.
    pub diagnostics: Vec<Diagnostic>,
    /// Bitmask summarizing which issue categories are present.
    pub flags: IssueFlags,
    /// Decoded MPEG audio summary.
    pub audio: AudioSummary,
    /// Total bytes of removable junk/null/truncated/corrupt data.
    pub junk_bytes: u64,
}

impl FileReport {
    /// Returns `true` if no diagnostics were emitted.
    #[must_use]
    pub fn is_clean(&self) -> bool {
        self.diagnostics.is_empty()
    }

    /// Returns `true` if at least one diagnostic can be auto-fixed losslessly.
    #[must_use]
    pub fn has_fixable_issues(&self) -> bool {
        !self.requires_manual_review() && self.diagnostics.iter().any(|d| d.fixable)
    }

    /// True when ambiguous structure makes automatic cleanup unsafe.
    #[must_use]
    pub fn requires_manual_review(&self) -> bool {
        self.diagnostics.iter().any(|d| {
            matches!(
                d.kind,
                IssueKind::NoAudioFrames
                    | IssueKind::MixedAudioFormat
                    | IssueKind::MisplacedVbrHeader
                    | IssueKind::AmbiguousData
                    | IssueKind::CorruptId3v2
                    | IssueKind::Id3FrameIssue
            )
        })
    }

    /// Highest severity present, or `None` if clean.
    #[must_use]
    pub fn max_severity(&self) -> Option<Severity> {
        self.diagnostics.iter().map(|d| d.severity).max()
    }

    /// Convert into a lightweight [`FileRow`] suitable for holding 100,000+ rows in RAM.
    #[must_use]
    pub fn to_row(&self, display_name: String, folder: String) -> FileRow {
        FileRow {
            path: self.path.clone(),
            file_name: display_name,
            folder,
            file_size: self.file_size,
            flags: self.flags,
            issue_count: self.diagnostics.len().min(u16::MAX as usize) as u16,
            fixable_count: if self.requires_manual_review() {
                0
            } else {
                self.diagnostics
                    .iter()
                    .filter(|d| d.fixable)
                    .count()
                    .min(u16::MAX as usize) as u16
            },
            max_severity: self.max_severity(),
            junk_bytes: self.junk_bytes,
            avg_bitrate_kbps: self.audio.avg_bitrate_kbps,
            is_vbr: self.audio.is_vbr,
            duration_ms: self.audio.duration_ms,
            error_text: None,
            cleaned: false,
        }
    }
}

/// Compact per-file summary stored in the spreadsheet grid for large collections.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileRow {
    /// Full path on disk.
    pub path: PathBuf,
    /// File name only (for fast display and search).
    pub file_name: String,
    /// Relative parent directory under the scanned root.
    pub folder: String,
    /// File size in bytes.
    pub file_size: u64,
    /// Issue category bitmask.
    pub flags: IssueFlags,
    /// Total diagnostic count.
    pub issue_count: u16,
    /// Number of auto-fixable diagnostics.
    pub fixable_count: u16,
    /// Highest severity level, if any.
    pub max_severity: Option<Severity>,
    /// Removable bytes (null + unknown + truncated + corrupt).
    pub junk_bytes: u64,
    /// Average audio bitrate in kbps.
    pub avg_bitrate_kbps: u32,
    /// Whether the stream is variable bitrate.
    pub is_vbr: bool,
    /// Duration in milliseconds.
    pub duration_ms: u64,
    /// I/O error if the file could not be read.
    pub error_text: Option<String>,
    /// Marked `true` after a successful clean in the current session.
    pub cleaned: bool,
}
