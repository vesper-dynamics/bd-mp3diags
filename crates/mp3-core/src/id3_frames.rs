//! Read-only validation of uncompressed ID3v2 frame envelopes.
//! Frame payloads remain opaque except the text encoding discriminator.

use crate::model::{Diagnostic, IssueKind, Severity};

pub(crate) fn inspect(tag: &[u8], base: u64, major: u8) -> Option<Diagnostic> {
    let flags = tag[5];
    // Unsynchronisation and tag-level compression require a decoded view.
    if flags & 0x80 != 0 || (major == 2 && flags & 0x40 != 0) {
        return None;
    }
    let footer = usize::from(major == 4 && flags & 0x10 != 0) * 10;
    let body = &tag[10..tag.len() - footer];
    let issue = |offset: usize, len: usize, reason: &str| Diagnostic {
        kind: IssueKind::Id3FrameIssue,
        severity: Severity::Warning,
        offset: base + 10 + offset as u64,
        len: len as u64,
        message: format!("ID3v2.{major} frame structure: {reason}"),
        fixable: false,
    };
    let mut pos = 0;
    if major >= 3 && flags & 0x40 != 0 {
        let size = body.get(..4).and_then(|bytes| {
            if major == 4 {
                syncsafe(bytes)
            } else {
                Some(u32::from_be_bytes(bytes.try_into().ok()?) as usize + 4)
            }
        });
        match size {
            Some(size) if size >= 6 && size <= body.len() => pos = size,
            _ => return Some(issue(0, body.len(), "invalid extended header size")),
        }
    }
    let header_size = if major == 2 { 6 } else { 10 };
    let id_size = if major == 2 { 3 } else { 4 };
    while pos < body.len() {
        let rest = &body[pos..];
        if rest[0] == 0 {
            return rest
                .iter()
                .any(|b| *b != 0)
                .then(|| issue(pos, rest.len(), "nonzero bytes after padding begins"));
        }
        if rest.len() < header_size {
            return Some(issue(pos, rest.len(), "truncated frame header"));
        }
        let id = &rest[..id_size];
        if !id
            .iter()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
        {
            return Some(issue(pos, header_size, "invalid frame identifier"));
        }
        let size = match major {
            2 => Some(
                (usize::from(rest[3]) << 16) | (usize::from(rest[4]) << 8) | usize::from(rest[5]),
            ),
            3 => Some(u32::from_be_bytes(rest[4..8].try_into().unwrap()) as usize),
            _ => syncsafe(&rest[4..8]),
        };
        let Some(size) = size.filter(|size| *size <= rest.len() - header_size) else {
            return Some(issue(
                pos,
                rest.len(),
                "frame length exceeds tag or uses invalid size encoding",
            ));
        };
        // A text frame in an ordinary untransformed payload starts with an encoding byte.
        let transformed = major >= 3 && rest[9] != 0;
        if id[0] == b'T' && !transformed {
            let max_encoding = if major == 4 { 3 } else { 1 };
            if size == 0 || rest[header_size] > max_encoding {
                return Some(issue(
                    pos,
                    header_size + size,
                    "missing or unsupported text encoding byte",
                ));
            }
        }
        if matches!(id, b"APIC" | b"PIC")
            && !transformed
            && !valid_picture(&rest[header_size..header_size + size], major)
        {
            return Some(issue(
                pos,
                header_size + size,
                "malformed embedded picture header or empty image payload",
            ));
        }
        pos += header_size + size;
    }
    None
}

fn syncsafe(bytes: &[u8]) -> Option<usize> {
    bytes.iter().try_fold(0usize, |value, b| {
        (*b < 128).then_some((value << 7) | usize::from(*b))
    })
}

// Validate only the envelope, never decode or alter the image payload.
fn valid_picture(payload: &[u8], major: u8) -> bool {
    let Some(&encoding) = payload.first() else {
        return false;
    };
    if encoding > if major == 4 { 3 } else { 1 } {
        return false;
    }
    let mut pos = if major == 2 {
        4 // encoding and three-byte picture format
    } else {
        let Some(end) = payload
            .get(1..)
            .and_then(|rest| rest.iter().position(|b| *b == 0))
        else {
            return false;
        };
        if end == 0 {
            return false;
        } // empty MIME type
        end + 2
    };
    // picture type, then a NUL-terminated description.
    if payload.get(pos).is_none() {
        return false;
    }
    pos += 1;
    let Some(description) = payload.get(pos..) else {
        return false;
    };
    let end = if matches!(encoding, 1 | 2) {
        description
            .as_chunks::<2>()
            .0
            .iter()
            .position(|pair| *pair == [0, 0])
            .map(|n| n * 2 + 2)
    } else {
        description.iter().position(|b| *b == 0).map(|n| n + 1)
    };
    end.is_some_and(|end| end < description.len())
}
