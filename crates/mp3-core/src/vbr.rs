//! `Xing`, `Info`, and `VBRI` VBR metadata header parsing and lossless synthesis.

use crate::mpeg::{ChannelMode, FrameHeader, MpegLayer, MpegVersion, encode_layer3_header};

/// Parsed VBR metadata header found inside the first MPEG frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VbrHeader {
    /// `Xing` (VBR) or `Info` (CBR) header.
    Xing {
        /// `true` for `"Info"`, `false` for `"Xing"`.
        is_info: bool,
        /// Declared audio frame count, if the frames flag is set.
        frames: Option<u32>,
        /// Declared audio byte count, if the bytes flag is set.
        bytes: Option<u32>,
        /// Whether a 100-byte seek TOC is present.
        has_toc: bool,
    },
    /// Fraunhofer `VBRI` header.
    Vbri {
        /// Declared audio frame count.
        frames: u32,
        /// Declared audio byte count.
        bytes: u32,
    },
}

/// Inspect one complete MPEG frame for a `Xing`, `Info`, or `VBRI` metadata header.
#[must_use]
pub fn parse_vbr_header(frame: &[u8], header: &FrameHeader) -> Option<VbrHeader> {
    let xing_pos = header.xing_offset();
    if let Some(tag) = frame.get(xing_pos..xing_pos + 4)
        && (tag == b"Xing" || tag == b"Info")
    {
        let is_info = tag == b"Info";
        let flags_bytes: [u8; 4] = frame.get(xing_pos + 4..xing_pos + 8)?.try_into().ok()?;
        let flags = u32::from_be_bytes(flags_bytes);
        let mut cursor = xing_pos + 8;

        let frames = if (flags & 0x01) != 0 {
            let b: [u8; 4] = frame.get(cursor..cursor + 4)?.try_into().ok()?;
            cursor += 4;
            Some(u32::from_be_bytes(b))
        } else {
            None
        };

        let bytes = if (flags & 0x02) != 0 {
            let b: [u8; 4] = frame.get(cursor..cursor + 4)?.try_into().ok()?;
            cursor += 4;
            Some(u32::from_be_bytes(b))
        } else {
            None
        };

        let has_toc = (flags & 0x04) != 0 && frame.get(cursor..cursor + 100).is_some();

        return Some(VbrHeader::Xing {
            is_info,
            frames,
            bytes,
            has_toc,
        });
    }

    // VBRI always sits at byte offset 36 (4-byte header + 32 bytes).
    if frame.get(36..40) == Some(b"VBRI") {
        let bytes_raw: [u8; 4] = frame.get(46..50)?.try_into().ok()?;
        let frames_raw: [u8; 4] = frame.get(50..54)?.try_into().ok()?;
        return Some(VbrHeader::Vbri {
            frames: u32::from_be_bytes(frames_raw),
            bytes: u32::from_be_bytes(bytes_raw),
        });
    }

    None
}

/// Build a valid silent MPEG Layer III frame containing a `Xing` VBR header with accurate
/// frame count, byte count, and 100-entry seek TOC.
#[must_use]
pub fn build_xing_frame(
    version: MpegVersion,
    sample_rate_hz: u32,
    channel_mode: ChannelMode,
    audio_frames: u32,
    audio_bytes: u64,
    frame_offsets: &[u64],
) -> Option<Vec<u8>> {
    // Choose a bitrate large enough to hold the side info + Xing header + 100-byte TOC (~160 bytes).
    let candidate_bitrates: &[u32] = match version {
        MpegVersion::V1 => &[128, 160, 192, 256, 320],
        MpegVersion::V2 | MpegVersion::V2_5 => &[64, 80, 96, 128, 160],
    };

    let mut chosen = None;
    for &kbps in candidate_bitrates {
        let Some(hdr_bytes) = encode_layer3_header(version, sample_rate_hz, channel_mode, kbps)
        else {
            continue;
        };
        let Some(parsed) = FrameHeader::parse(&hdr_bytes) else {
            continue;
        };
        if parsed.layer == MpegLayer::Layer3 && parsed.frame_len >= parsed.xing_offset() + 120 {
            chosen = Some((hdr_bytes, parsed));
            break;
        }
    }

    let (hdr_bytes, parsed) = chosen?;
    let mut buf = vec![0u8; parsed.frame_len];
    buf[0..4].copy_from_slice(&hdr_bytes);

    let xing_pos = parsed.xing_offset();
    buf[xing_pos..xing_pos + 4].copy_from_slice(b"Xing");

    // Flags: 0x01 (frames) | 0x02 (bytes) | 0x04 (TOC)
    let flags: u32 = 0x07;
    buf[xing_pos + 4..xing_pos + 8].copy_from_slice(&flags.to_be_bytes());

    let total_bytes =
        (audio_bytes.saturating_add(parsed.frame_len as u64)).min(u32::MAX as u64) as u32;
    buf[xing_pos + 8..xing_pos + 12].copy_from_slice(&audio_frames.to_be_bytes());
    buf[xing_pos + 12..xing_pos + 16].copy_from_slice(&total_bytes.to_be_bytes());

    // Build 100-entry linear-in-time seek table.
    let toc_start = xing_pos + 16;
    if !frame_offsets.is_empty() && audio_bytes > 0 {
        let base = frame_offsets[0];
        let span = audio_bytes.max(1);
        for i in 0..100usize {
            let idx = (i * frame_offsets.len()) / 100;
            let rel = frame_offsets[idx].saturating_sub(base);
            let scaled = ((rel.saturating_mul(256)) / span).min(255) as u8;
            buf[toc_start + i] = scaled;
        }
    }

    Some(buf)
}
