//! Styled GPUI hover tooltips explaining MP3 structural issues and lossless repairs.

use bd_gui::{Role, color};
use bd_gui::{
    prelude::*,
    ui::{AnyView, App, Context, FontWeight, Render, Window, div, px},
};
use bd_mp3_core::{IssueKind, SegmentKind};

/// Static tooltip copy describing an issue category or segment type.
#[derive(Debug, Clone, Copy)]
pub struct TipCopy {
    /// Short title shown in bold at the top of the tooltip.
    pub title: &'static str,
    /// Plain-English explanation of what the problem is and why it happens.
    pub body: &'static str,
    /// What the lossless cleaner does (or why it is preserved).
    pub action: &'static str,
}

/// Styled GPUI tooltip view.
pub struct TipView(pub TipCopy);

impl Render for TipView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .max_w(px(340.))
            .p_3()
            .rounded_md()
            .bg(color(Role::Raised))
            .border_1()
            .border_color(color(Role::Border))
            .shadow_md()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .text_size(px(12.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(color(Role::Accent))
                    .child(self.0.title),
            )
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(color(Role::Body))
                    .child(self.0.body),
            )
            .child(
                div()
                    .text_size(px(11.5))
                    .text_color(color(Role::Muted))
                    .child(self.0.action),
            )
    }
}

/// Build an [`AnyView`] tooltip from a [`TipCopy`] for use with `.tooltip(...)`.
pub fn tip_view(copy: TipCopy, cx: &mut App) -> AnyView {
    cx.new(|_| TipView(copy)).into()
}

/// Tooltip for the `NULL` column (null byte streams).
pub const TIP_NULL: TipCopy = TipCopy {
    title: "Null Stream (0x00 padding)",
    body: "Runs of zero bytes sitting outside valid MPEG audio frames or tags, often left behind by buggy encoders, taggers, or incomplete downloads.",
    action: "Lossless fix: safely stripped without re-encoding audio.",
};

/// Tooltip for the `JUNK` column (unknown streams).
pub const TIP_JUNK: TipCopy = TipCopy {
    title: "Unknown / Junk Stream",
    body: "Unrecognized non-MP3 bytes before, between, or after valid audio frames (stray headers, downloader artifacts, or corrupt data).",
    action: "Lossless fix: safely stripped without touching valid audio frames.",
};

/// Tooltip for the `VBR` column (missing or mismatched Xing/VBRI headers).
pub const TIP_VBR: TipCopy = TipCopy {
    title: "VBR Header Issue (Xing / VBRI)",
    body: "Variable-bitrate MP3 is missing its Xing/VBRI header or reports the wrong frame count, causing inaccurate track duration and broken seeking in players.",
    action: "Repairs simple Xing/Info headers; preserves encoder-specific metadata for manual review.",
};

/// Tooltip for the `TRUNC` column (truncated MPEG audio frames).
pub const TIP_TRUNC: TipCopy = TipCopy {
    title: "Truncated MPEG Frame",
    body: "An incomplete audio frame cut off at the end of the file or before a trailing tag, which can cause audible clicks or player decoder errors.",
    action: "Lossless fix: removes the incomplete trailing frame.",
};

/// Tooltip for the `TAGS` column (duplicate or corrupt tag containers).
pub const TIP_TAGS: TipCopy = TipCopy {
    title: "Duplicate or Corrupt Tag Container",
    body: "Multiple stacked ID3v2 headers or a malformed/truncated ID3v2 container that can confuse players and taggers.",
    action: "Removes identical ID3v2 duplicates only; corrupt or differing metadata requires review.",
};

/// Tooltip for structural MPEG audio issues.
pub const TIP_AUDIO: TipCopy = TipCopy {
    title: "MPEG Audio Structure",
    body: "Split streams, format or channel changes, uncertain audio boundaries, or missing audio.",
    action: "Inspect diagnostics; uncertain or mixed streams are not automatically cleaned.",
};

/// Plain-English tooltip copy for a specific [`IssueKind`].
#[must_use]
pub const fn tip_for_issue(kind: IssueKind) -> TipCopy {
    match kind {
        IssueKind::NullStream => TIP_NULL,
        IssueKind::UnknownStream => TIP_JUNK,
        IssueKind::TruncatedFrame => TIP_TRUNC,
        IssueKind::MissingVbrHeader | IssueKind::MismatchedVbrHeader => TIP_VBR,
        IssueKind::DuplicateId3v2 | IssueKind::CorruptId3v2 | IssueKind::Id3FrameIssue => TIP_TAGS,
        IssueKind::BrokenAudioStream => TipCopy {
            title: "Split Audio Stream",
            body: "MPEG audio frames are split into multiple disjoint runs separated by junk or null bytes.",
            action: "Lossless fix: stripping the intervening junk rejoins the audio stream.",
        },
        IssueKind::MixedAudioFormat
        | IssueKind::ChannelModeChanged
        | IssueKind::CrcProtectionChanged => TipCopy {
            title: "MPEG Format Variation",
            body: "MPEG frame version, layer, sample rate, channel mode or CRC protection differs within the audio.",
            action: "Manual review recommended; no audio is re-encoded.",
        },
        IssueKind::MisplacedVbrHeader => TipCopy {
            title: "Misplaced VBR Header",
            body: "A later or additional Xing/Info/VBRI frame may indicate joined streams.",
            action: "Automatic repair blocked to preserve the original file.",
        },
        IssueKind::AmbiguousData => TipCopy {
            title: "Unconfirmed Audio or Metadata",
            body: "Bytes resemble audio or metadata but cannot be safely classified.",
            action: "Automatic repair blocked to avoid deleting recoverable data.",
        },
        IssueKind::DuplicateMetadata | IssueKind::MisplacedMetadata => TipCopy {
            title: "Metadata Layout",
            body: "A tag is repeated or appears in an unexpected location.",
            action: "Preserved for manual review.",
        },
        IssueKind::NoAudioFrames => TipCopy {
            title: "No Valid Audio Frames",
            body: "No valid MPEG audio frames were found in this file—it may be completely corrupt or not an MP3.",
            action: "Manual review required: the cleaner will never overwrite a file with no audio.",
        },
    }
}

/// Plain-English tooltip copy for a binary [`SegmentKind`] pill in the inspector.
#[must_use]
pub const fn tip_for_segment(kind: &SegmentKind) -> TipCopy {
    match kind {
        SegmentKind::Id3v2 { .. } => TipCopy {
            title: "ID3v2 Tag Container",
            body: "Valid metadata header (title, artist, album, cover art) at the start of the file.",
            action: "Preserved untouched unless duplicated.",
        },
        SegmentKind::CorruptId3v2 => TIP_TAGS,
        SegmentKind::XingHeader { .. } | SegmentKind::VbriHeader { .. } => TipCopy {
            title: "VBR / Info Metadata Frame",
            body: "Silent first MPEG frame storing frame count, byte length, and seek table for accurate duration and scrubbing.",
            action: "Preserved if accurate; rebuilt losslessly if mismatched.",
        },
        SegmentKind::MpegAudio { .. } => TipCopy {
            title: "MPEG Audio Stream",
            body: "Contiguous run of valid MPEG audio frames.",
            action: "Always preserved bit-for-bit without re-encoding.",
        },
        SegmentKind::TruncatedFrame => TIP_TRUNC,
        SegmentKind::ApeV2 => TipCopy {
            title: "APEv2 Tag",
            body: "Valid APEv2 metadata block (commonly used for ReplayGain or extra tags).",
            action: "Preserved untouched.",
        },
        SegmentKind::Lyrics3 => TipCopy {
            title: "Lyrics3 Tag",
            body: "Valid legacy Lyrics3 metadata block.",
            action: "Preserved untouched.",
        },
        SegmentKind::Id3v1 => TipCopy {
            title: "ID3v1 Footer Tag",
            body: "Valid 128-byte ID3v1/1.1 metadata block at the end of the file.",
            action: "Preserved untouched.",
        },
        SegmentKind::NullStream => TIP_NULL,
        SegmentKind::UnknownStream => TIP_JUNK,
    }
}
