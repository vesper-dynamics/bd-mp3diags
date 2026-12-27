//! Container framing for ID3v2, ID3v1, APEv2, and Lyrics3 blocks.
//!
//! `bd-mp3diags` deliberately avoids tag editing and treats valid tag containers
//! as opaque preserved blocks while flagging corrupt or duplicate containers.

/// Result of attempting to parse a tag container at a byte offset.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TagMatch {
    /// Valid ID3v2 tag container.
    Id3v2 {
        /// Major version (2, 3, or 4).
        major: u8,
        /// Revision byte.
        revision: u8,
        /// Total byte length including header (and optional footer).
        len: usize,
    },
    /// Truncated or invalid ID3v2 container.
    CorruptId3v2 {
        /// Bytes consumed by the malformed ID3v2 header/body.
        len: usize,
    },
    /// Valid APEv2 container.
    ApeV2 {
        /// Total byte length.
        len: usize,
    },
    /// Valid Lyrics3 container.
    Lyrics3 {
        /// Total byte length.
        len: usize,
    },
    /// Valid 128-byte ID3v1 / ID3v1.1 container.
    Id3v1 {
        /// Always 128 bytes.
        len: usize,
    },
}

/// Fast check for whether `offset` begins a recognized metadata tag container.
#[must_use]
pub fn starts_known_tag(data: &[u8], offset: usize) -> bool {
    parse_tag_at(data, offset).is_some()
}

/// Attempt to parse a tag container starting at `offset`.
#[must_use]
pub fn parse_tag_at(data: &[u8], offset: usize) -> Option<TagMatch> {
    let rem = data.get(offset..)?;

    if rem.starts_with(b"ID3") {
        return Some(parse_id3v2(rem));
    }

    if rem.starts_with(b"APETAGEX")
        && let Some(len) = parse_apev2_len(rem)
    {
        return Some(TagMatch::ApeV2 { len });
    }

    if rem.starts_with(b"LYRICSBEGIN")
        && let Some(len) = parse_lyrics3_len(rem)
    {
        return Some(TagMatch::Lyrics3 { len });
    }

    // ID3v1 is valid at EOF (128 bytes) or immediately before another trailing tag.
    if rem.len() >= 128
        && rem.starts_with(b"TAG")
        && (rem.len() == 128
            || rem.get(128..).is_some_and(|after| {
                after.starts_with(b"TAG")
                    || after.starts_with(b"ID3")
                    || after.starts_with(b"APETAGEX")
                    || crate::mpeg::FrameHeader::parse(after).is_some()
            }))
    {
        return Some(TagMatch::Id3v1 { len: 128 });
    }

    None
}

fn parse_id3v2(rem: &[u8]) -> TagMatch {
    if rem.len() < 10 {
        return TagMatch::CorruptId3v2 { len: rem.len() };
    }
    let major = rem[3];
    let revision = rem[4];
    let flags = rem[5];

    let valid_flags = match major {
        2 => flags & 0x3f == 0,
        3 => flags & 0x1f == 0,
        4 => flags & 0x0f == 0,
        _ => false,
    };
    if !valid_flags || revision == 0xFF {
        return TagMatch::CorruptId3v2 {
            len: 10.min(rem.len()),
        };
    }

    let size_bytes = &rem[6..10];
    if size_bytes.iter().any(|&b| b >= 0x80) {
        return TagMatch::CorruptId3v2 { len: 10 };
    }

    let body_size = ((size_bytes[0] as usize) << 21)
        | ((size_bytes[1] as usize) << 14)
        | ((size_bytes[2] as usize) << 7)
        | (size_bytes[3] as usize);

    let footer_len = if major == 4 && (flags & 0x10) != 0 {
        10
    } else {
        0
    };

    let total = 10usize.saturating_add(body_size).saturating_add(footer_len);
    if total > rem.len() {
        return TagMatch::CorruptId3v2 { len: 10 };
    }
    if footer_len != 0
        && (rem.get(total - 10..total - 7) != Some(b"3DI") || rem[total - 7..total] != rem[3..10])
    {
        return TagMatch::CorruptId3v2 { len: 10 };
    }

    TagMatch::Id3v2 {
        major,
        revision,
        len: total,
    }
}

fn parse_apev2_len(rem: &[u8]) -> Option<usize> {
    if rem.len() < 32 {
        return None;
    }
    let version = u32::from_le_bytes(rem[8..12].try_into().ok()?);
    if version != 1000 && version != 2000 {
        return None;
    }
    let size = u32::from_le_bytes(rem[12..16].try_into().ok()?) as usize;
    let flags = u32::from_le_bytes(rem[20..24].try_into().ok()?);
    let is_header = (flags & (1 << 29)) != 0;
    let total = if is_header {
        // `size` includes footer + items, excludes the 32-byte header.
        32usize.checked_add(size)?
    } else {
        // Standalone footer (32 bytes) — cannot start a forward tag block cleanly.
        return None;
    };
    if size < 32 || total > rem.len() {
        return None;
    }
    let footer = &rem[total - 32..total];
    (footer.starts_with(b"APETAGEX")
        && footer[8..20] == rem[8..20]
        && u32::from_le_bytes(footer[20..24].try_into().ok()?) & (1 << 29) == 0)
        .then_some(total)
}

fn parse_lyrics3_len(rem: &[u8]) -> Option<usize> {
    // Scan forward up to 64 KiB for LYRICS200 or LYRICSEND.
    let limit = rem.len().min(65_536);
    let slice = &rem[..limit];
    if let Some(pos) = find_subslice(slice, b"LYRICS200") {
        let digits = slice.get(pos.checked_sub(6)?..pos)?;
        if digits.iter().all(u8::is_ascii_digit) {
            let declared = std::str::from_utf8(digits).ok()?.parse::<usize>().ok()?;
            if declared == pos - 6 {
                return Some(pos + 9);
            }
        }
        return None;
    }
    if let Some(pos) = find_subslice(slice, b"LYRICSEND") {
        return Some(pos + 9);
    }
    None
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

/// Recognize standard footer-only APE tags and stacked trailing ID3v1 tags
/// from the end, before reading MPEG frames. Returned ranges are sorted.
pub(crate) fn trailing_tags(data: &[u8]) -> Vec<(usize, TagMatch)> {
    let mut end = data.len();
    let mut tags = Vec::new();
    loop {
        if end >= 128 && data[end - 128..end - 125] == *b"TAG" {
            end -= 128;
            tags.push((end, TagMatch::Id3v1 { len: 128 }));
            continue;
        }
        if end >= 32 && data[end - 32..end - 24] == *b"APETAGEX" {
            let footer = &data[end - 32..end];
            let version = u32::from_le_bytes(footer[8..12].try_into().unwrap());
            let size = u32::from_le_bytes(footer[12..16].try_into().unwrap()) as usize;
            let flags = u32::from_le_bytes(footer[20..24].try_into().unwrap());
            if !matches!(version, 1000 | 2000) || size < 32 || size > end || flags & (1 << 29) != 0
            {
                break;
            }
            let mut start = end - size;
            if flags & (1 << 31) != 0 {
                let Some(header_start) = start.checked_sub(32) else {
                    break;
                };
                if parse_apev2_len(&data[header_start..end]) != Some(end - header_start) {
                    break;
                }
                start = header_start;
            }
            tags.push((start, TagMatch::ApeV2 { len: end - start }));
            end = start;
            continue;
        }
        break;
    }
    tags.reverse();
    tags
}
