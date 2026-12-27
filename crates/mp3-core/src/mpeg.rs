//! MPEG 1/2/2.5 Layer I/II/III 4-byte frame header decoding and sync validation.

/// MPEG audio version encoded in bits 20..19 of the 4-byte frame header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MpegVersion {
    /// MPEG Version 2.5 (unofficial extension).
    V2_5,
    /// MPEG Version 2 (ISO/IEC 13818-3).
    V2,
    /// MPEG Version 1 (ISO/IEC 11172-3).
    V1,
}

/// MPEG audio layer encoded in bits 18..17 of the 4-byte frame header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MpegLayer {
    /// Layer I.
    Layer1,
    /// Layer II.
    Layer2,
    /// Layer III (standard MP3).
    Layer3,
}

/// Channel mode encoded in bits 7..6 of the 4-byte frame header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChannelMode {
    /// Stereo.
    Stereo,
    /// Joint stereo.
    JointStereo,
    /// Dual channel.
    DualChannel,
    /// Single channel (mono).
    Mono,
}

/// Decoded 4-byte MPEG audio frame header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameHeader {
    /// MPEG version.
    pub version: MpegVersion,
    /// MPEG layer.
    pub layer: MpegLayer,
    /// Whether CRC protection is present (bit 16 == 0).
    pub has_crc: bool,
    /// Bitrate in kbps.
    pub bitrate_kbps: u32,
    /// Sample rate in Hz.
    pub sample_rate_hz: u32,
    /// Padding bit.
    pub padding: bool,
    /// Channel mode.
    pub channel_mode: ChannelMode,
    /// Exact encoded frame size in bytes (including the 4-byte header).
    pub frame_len: usize,
    /// Number of PCM samples decoded by this frame.
    pub samples_per_frame: u32,
}

impl FrameHeader {
    /// Parse a 4-byte MPEG frame header. Returns `None` if invalid or reserved.
    #[must_use]
    pub fn parse(bytes: &[u8]) -> Option<Self> {
        if bytes.len() < 4 {
            return None;
        }
        let b0 = bytes[0];
        let b1 = bytes[1];
        let b2 = bytes[2];
        let b3 = bytes[3];

        // 11-bit frame sync word: 11111111 111xxxxx
        if b0 != 0xFF || (b1 & 0xE0) != 0xE0 {
            return None;
        }

        let version = match (b1 >> 3) & 0x03 {
            0b00 => MpegVersion::V2_5,
            0b10 => MpegVersion::V2,
            0b11 => MpegVersion::V1,
            _ => return None,
        };

        let layer = match (b1 >> 1) & 0x03 {
            0b01 => MpegLayer::Layer3,
            0b10 => MpegLayer::Layer2,
            0b11 => MpegLayer::Layer1,
            _ => return None,
        };

        let has_crc = (b1 & 0x01) == 0;
        let bitrate_idx = ((b2 >> 4) & 0x0F) as usize;
        let sample_idx = ((b2 >> 2) & 0x03) as usize;
        let padding = ((b2 >> 1) & 0x01) != 0;

        let bitrate_kbps = lookup_bitrate(version, layer, bitrate_idx)?;
        let sample_rate_hz = lookup_sample_rate(version, sample_idx)?;

        let channel_mode = match (b3 >> 6) & 0x03 {
            0b00 => ChannelMode::Stereo,
            0b01 => ChannelMode::JointStereo,
            0b10 => ChannelMode::DualChannel,
            _ => ChannelMode::Mono,
        };

        let samples_per_frame = match (version, layer) {
            (_, MpegLayer::Layer1) => 384,
            (_, MpegLayer::Layer2) => 1152,
            (MpegVersion::V1, MpegLayer::Layer3) => 1152,
            (MpegVersion::V2 | MpegVersion::V2_5, MpegLayer::Layer3) => 576,
        };

        let pad_bytes: u32 = if padding {
            if layer == MpegLayer::Layer1 { 4 } else { 1 }
        } else {
            0
        };

        let frame_len = match layer {
            MpegLayer::Layer1 => ((12 * (bitrate_kbps * 1000)) / sample_rate_hz) * 4 + pad_bytes,
            MpegLayer::Layer2 | MpegLayer::Layer3 => {
                let coeff = if layer == MpegLayer::Layer2 || version == MpegVersion::V1 {
                    144
                } else {
                    72
                };
                ((coeff * (bitrate_kbps * 1000)) / sample_rate_hz) + pad_bytes
            }
        } as usize;

        if frame_len < 4 {
            return None;
        }

        Some(Self {
            version,
            layer,
            has_crc,
            bitrate_kbps,
            sample_rate_hz,
            padding,
            channel_mode,
            frame_len,
            samples_per_frame,
        })
    }

    /// True if two headers belong to the same compatible audio stream (same version, layer, sample rate).
    #[must_use]
    pub const fn compatible_with(&self, other: &Self) -> bool {
        self.version as u8 == other.version as u8
            && self.layer as u8 == other.layer as u8
            && self.sample_rate_hz == other.sample_rate_hz
    }

    /// Byte offset inside the frame where a `Xing`/`Info` tag would appear.
    #[must_use]
    pub const fn xing_offset(&self) -> usize {
        let side_info = match (self.version, self.channel_mode) {
            (MpegVersion::V1, ChannelMode::Mono) => 17,
            (MpegVersion::V1, _) => 32,
            (_, ChannelMode::Mono) => 9,
            (_, _) => 17,
        };
        let crc = if self.has_crc { 2 } else { 0 };
        4 + crc + side_info
    }

    /// Short display string such as `"MPEG1 L3"`.
    #[must_use]
    pub fn format_label(&self) -> String {
        let ver = match self.version {
            MpegVersion::V1 => "MPEG1",
            MpegVersion::V2 => "MPEG2",
            MpegVersion::V2_5 => "MPEG2.5",
        };
        let lay = match self.layer {
            MpegLayer::Layer1 => "L1",
            MpegLayer::Layer2 => "L2",
            MpegLayer::Layer3 => "L3",
        };
        format!("{ver} {lay}")
    }
}

/// Verify that `offset` starts a genuine MPEG sync chain (not a stray `0xFF Ex` in junk).
///
/// Requires at least `min_frames` consecutive compatible frames when enough bytes remain,
/// or a single complete frame if it reaches EOF or a known trailing tag.
#[must_use]
pub fn is_valid_sync_start(data: &[u8], offset: usize, min_frames: usize) -> Option<FrameHeader> {
    let first = FrameHeader::parse(data.get(offset..offset + 4)?)?;
    if offset + first.frame_len > data.len() {
        return None;
    }

    let mut pos = offset + first.frame_len;
    let mut matched = 1usize;

    while matched < min_frames {
        if pos == data.len() {
            return Some(first);
        }
        // If we immediately hit a recognized trailing tag after valid frame(s), accept.
        if crate::tags::starts_known_tag(data, pos) {
            return Some(first);
        }
        let next = data.get(pos..pos + 4).and_then(FrameHeader::parse)?;
        if !first.compatible_with(&next) {
            // A valid stream can change format at a frame boundary. Require
            // a complete next frame plus independent sync evidence.
            let next_end = pos.checked_add(next.frame_len)?;
            if next_end == data.len()
                || (next_end < data.len()
                    && (crate::tags::starts_known_tag(data, next_end)
                        || data
                            .get(next_end..next_end + 4)
                            .and_then(FrameHeader::parse)
                            .is_some_and(|following| {
                                next.compatible_with(&following)
                                    && next_end + following.frame_len <= data.len()
                            })))
            {
                return Some(first);
            }
            return None;
        }
        if pos + next.frame_len > data.len() {
            return Some(first);
        }
        pos += next.frame_len;
        matched += 1;
    }

    Some(first)
}

fn lookup_bitrate(version: MpegVersion, layer: MpegLayer, idx: usize) -> Option<u32> {
    // Index 0 is "free" (unsupported in standard MP3), 15 is invalid.
    if idx == 0 || idx >= 15 {
        return None;
    }
    const V1_L1: [u32; 15] = [
        0, 32, 64, 96, 128, 160, 192, 224, 256, 288, 320, 352, 384, 416, 448,
    ];
    const V1_L2: [u32; 15] = [
        0, 32, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 384,
    ];
    const V1_L3: [u32; 15] = [
        0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320,
    ];
    const V2_L1: [u32; 15] = [
        0, 32, 48, 56, 64, 80, 96, 112, 128, 144, 160, 176, 192, 224, 256,
    ];
    const V2_L23: [u32; 15] = [0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160];

    let table = match (version, layer) {
        (MpegVersion::V1, MpegLayer::Layer1) => &V1_L1,
        (MpegVersion::V1, MpegLayer::Layer2) => &V1_L2,
        (MpegVersion::V1, MpegLayer::Layer3) => &V1_L3,
        (_, MpegLayer::Layer1) => &V2_L1,
        (_, MpegLayer::Layer2 | MpegLayer::Layer3) => &V2_L23,
    };
    Some(table[idx])
}

fn lookup_sample_rate(version: MpegVersion, idx: usize) -> Option<u32> {
    if idx >= 3 {
        return None;
    }
    const V1: [u32; 3] = [44_100, 48_000, 32_000];
    const V2: [u32; 3] = [22_050, 24_000, 16_000];
    const V2_5: [u32; 3] = [11_025, 12_000, 8_000];
    let table = match version {
        MpegVersion::V1 => &V1,
        MpegVersion::V2 => &V2,
        MpegVersion::V2_5 => &V2_5,
    };
    Some(table[idx])
}

/// Encode a valid 4-byte MPEG Layer III frame header for a synthetic `Xing` header frame.
#[must_use]
pub fn encode_layer3_header(
    version: MpegVersion,
    sample_rate_hz: u32,
    channel_mode: ChannelMode,
    bitrate_kbps: u32,
) -> Option<[u8; 4]> {
    let ver_bits: u8 = match version {
        MpegVersion::V2_5 => 0b00,
        MpegVersion::V2 => 0b10,
        MpegVersion::V1 => 0b11,
    };
    let sample_idx: u8 = match (version, sample_rate_hz) {
        (MpegVersion::V1, 44_100) | (MpegVersion::V2, 22_050) | (MpegVersion::V2_5, 11_025) => 0,
        (MpegVersion::V1, 48_000) | (MpegVersion::V2, 24_000) | (MpegVersion::V2_5, 12_000) => 1,
        (MpegVersion::V1, 32_000) | (MpegVersion::V2, 16_000) | (MpegVersion::V2_5, 8_000) => 2,
        _ => return None,
    };
    let bitrate_idx = (1..15usize)
        .find(|&i| lookup_bitrate(version, MpegLayer::Layer3, i) == Some(bitrate_kbps))?
        as u8;
    let mode_bits: u8 = match channel_mode {
        ChannelMode::Stereo => 0b00,
        ChannelMode::JointStereo => 0b01,
        ChannelMode::DualChannel => 0b10,
        ChannelMode::Mono => 0b11,
    };

    // b0 = 0xFF
    // b1 = 111 (sync) | ver (2) | 01 (Layer III) | 1 (no CRC)
    let b1 = 0xE0 | (ver_bits << 3) | (0b01 << 1) | 0x01;
    let b2 = (bitrate_idx << 4) | (sample_idx << 2);
    let b3 = mode_bits << 6;
    Some([0xFF, b1, b2, b3])
}
