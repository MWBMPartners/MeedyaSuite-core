// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.

//! What a picture's header says, so that an oversized one is refused before
//! anything decodes it. No pixel is ever decoded here.
//!
//! The limits are MeedyaMuxer's D-129 "safety limits", which its D-377 kept
//! when it raised the other picture sizes: at most 16,384 pixels a side and
//! 268,435,456 (16,384 squared) in all; 150 million for WebP and JPEG XL; 64
//! million for a PNG with a palette or interlacing. The draft specification
//! names D-129 for them.
//!
//! A header this code cannot measure gives no size. It is not refused for
//! that, so whoever decodes a picture must still bound it.

const MAX_SIDE: u64 = 16_384;
const MAX_PIXELS: u64 = 16_384 * 16_384;
const MAX_PIXELS_DECODED_WHOLE: u64 = 150_000_000;
const MAX_PIXELS_PALETTE: u64 = 64_000_000;

/// The size and whether it moves.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Picture {
    pub size: Option<(u64, u64)>,
    pub animated: bool,
    max_pixels: u64,
}

impl Picture {
    pub fn too_large(&self) -> bool {
        self.size.is_some_and(|(w, h)| {
            w > MAX_SIDE || h > MAX_SIDE || w.saturating_mul(h) > self.max_pixels
        })
    }
}

fn be(b: &[u8], at: usize, len: usize) -> Option<u64> {
    let part = b.get(at..at.checked_add(len)?)?;
    Some(part.iter().fold(0, |n, &x| n << 8 | u64::from(x)))
}

fn le(b: &[u8], at: usize, len: usize) -> Option<u64> {
    let part = b.get(at..at.checked_add(len)?)?;
    Some(part.iter().rev().fold(0, |n, &x| n << 8 | u64::from(x)))
}

/// The larger of two sizes, side by side.
fn widest(a: Option<(u64, u64)>, b: (u64, u64)) -> Option<(u64, u64)> {
    Some(a.map_or(b, |a| (a.0.max(b.0), a.1.max(b.1))))
}

/// Looks at the header of `bytes`, whose real type is `mime`.
pub(crate) fn inspect(mime: &str, bytes: &[u8]) -> Picture {
    let mut out = Picture {
        max_pixels: MAX_PIXELS,
        ..Picture::default()
    };
    match mime {
        "image/png" => png(bytes, &mut out),
        "image/jpeg" => out.size = jpeg(bytes),
        "image/gif" => gif(bytes, &mut out),
        "image/webp" => webp(bytes, &mut out),
        "image/tiff" => out.size = tiff(bytes),
        "image/avif" | "image/heic" => {
            out.size = ispe(bytes, 0);
            out.animated = boxes(bytes)
                .find(|(kind, _)| kind == b"ftyp")
                .is_some_and(|(_, body)| body.chunks(4).any(|c| c == b"avis"));
        }
        "image/jxl" => {
            out.max_pixels = MAX_PIXELS_DECODED_WHOLE;
            out.size = jxl(bytes);
        }
        _ => {}
    }
    out
}

fn png(b: &[u8], out: &mut Picture) {
    if b.get(12..16) != Some(b"IHDR") {
        return;
    }
    out.size = be(b, 16, 4).zip(be(b, 20, 4));
    // Colour type 3 is a palette; byte 28 says whether it is interlaced.
    if b.get(25) == Some(&3) || b.get(28) == Some(&1) {
        out.max_pixels = MAX_PIXELS_PALETTE;
    }
    let mut at = 8;
    while let (Some(len), Some(kind)) = (be(b, at, 4), chunk_kind(b, at)) {
        match kind {
            b"IDAT" => break,
            b"acTL" => out.animated = be(b, at + 8, 4).is_some_and(|frames| frames > 1),
            _ => {}
        }
        let Some(next) = after(at, len, 12) else {
            break;
        };
        at = next;
    }
}

/// The four bytes naming the PNG chunk that starts at `at`.
fn chunk_kind(b: &[u8], at: usize) -> Option<&[u8]> {
    b.get(at.checked_add(4)?..at.checked_add(8)?)
}

/// The place after a chunk of `len` bytes and `extra` of framing that starts at
/// `at`, or `None` when no place in memory is that far (32-bit targets).
fn after(at: usize, len: u64, extra: usize) -> Option<usize> {
    at.checked_add(usize::try_from(len).ok()?)?
        .checked_add(extra)
}

fn jpeg(b: &[u8]) -> Option<(u64, u64)> {
    let mut at = 2;
    loop {
        while b.get(at) == Some(&0xFF) && b.get(at + 1) == Some(&0xFF) {
            at += 1;
        }
        if b.get(at) != Some(&0xFF) {
            return None;
        }
        let marker = *b.get(at + 1)?;
        match marker {
            0x01 | 0xD0..=0xD8 => at += 2,
            0xD9 | 0xDA => return None,
            0xC0..=0xCF if !matches!(marker, 0xC4 | 0xC8 | 0xCC) => {
                return be(b, at + 7, 2).zip(be(b, at + 5, 2));
            }
            _ => at = after(at, be(b, at + 2, 2)?, 2)?,
        }
    }
}

/// Skips GIF sub-blocks, returning the place after the closing zero.
fn sub_blocks(b: &[u8], mut at: usize) -> Option<usize> {
    loop {
        let len = *b.get(at)? as usize;
        at = after(at, len as u64, 1)?;
        if len == 0 {
            return Some(at);
        }
    }
}

fn gif(b: &[u8], out: &mut Picture) {
    out.size = le(b, 6, 2).zip(le(b, 8, 2));
    let table = |packed: u8| {
        if packed & 0x80 == 0 {
            0
        } else {
            3 << ((packed & 7) + 1)
        }
    };
    let Some(&packed) = b.get(10) else { return };
    let mut at = 13 + table(packed);
    let mut frames = 0u32;
    while let Some(&block) = b.get(at) {
        let next = match block {
            0x21 => sub_blocks(b, at + 2),
            0x2C => {
                frames += 1;
                // A frame may claim more than the screen does.
                if let Some(size) = le(b, at + 5, 2).zip(le(b, at + 7, 2)) {
                    out.size = widest(out.size, size);
                }
                b.get(at + 9)
                    .and_then(|&p| sub_blocks(b, at + 10 + table(p) + 1))
            }
            _ => None,
        };
        match next {
            Some(n) => at = n,
            None => break,
        }
    }
    out.animated = frames > 1;
}

fn webp(b: &[u8], out: &mut Picture) {
    out.max_pixels = MAX_PIXELS_DECODED_WHOLE;
    match b.get(12..16) {
        Some(b"VP8X") => {
            out.animated = b.get(20).is_some_and(|f| f & 0x02 != 0);
            out.size = le(b, 24, 3).zip(le(b, 27, 3)).map(|(w, h)| (w + 1, h + 1));
        }
        Some(b"VP8 ") if b.get(23..26) == Some(&[0x9D, 0x01, 0x2A]) => {
            out.size = le(b, 26, 2)
                .zip(le(b, 28, 2))
                .map(|(w, h)| (w & 0x3FFF, h & 0x3FFF));
        }
        Some(b"VP8L") if b.get(20) == Some(&0x2F) => {
            out.size = le(b, 21, 4).map(|n| ((n & 0x3FFF) + 1, ((n >> 14) & 0x3FFF) + 1));
        }
        _ => {}
    }
}

fn tiff(b: &[u8]) -> Option<(u64, u64)> {
    let number = if b.starts_with(b"MM") { be } else { le };
    let ifd = usize::try_from(number(b, 4, 4)?).ok()?;
    let (mut width, mut height) = (None, None);
    for i in 0..number(b, ifd, 2)? as usize {
        let at = ifd.checked_add(i.checked_mul(12)?.checked_add(2)?)?;
        let value = match number(b, at + 2, 2)? {
            3 => number(b, at + 8, 2),
            4 => number(b, at + 8, 4),
            _ => None,
        };
        match number(b, at, 2)? {
            256 => width = value,
            257 => height = value,
            _ => {}
        }
    }
    width.zip(height)
}

/// The ISO base media boxes of `b`, as (type, body).
fn boxes(b: &[u8]) -> impl Iterator<Item = ([u8; 4], &[u8])> {
    let mut at = 0usize;
    std::iter::from_fn(move || {
        let mut size = be(b, at, 4)?;
        let kind: [u8; 4] = b.get(at + 4..at + 8)?.try_into().ok()?;
        let mut header = 8;
        if size == 1 {
            size = be(b, at + 8, 8)?;
            header = 16;
        } else if size == 0 {
            size = b.len().checked_sub(at)? as u64;
        }
        if size < header {
            return None;
        }
        // A box that claims more than there is ends at the end.
        let end = (at as u64).saturating_add(size).min(b.len() as u64) as usize;
        let body = b.get(at.checked_add(header as usize)?..end)?;
        at = end;
        Some((kind, body))
    })
}

/// The largest `ispe` property under `meta/iprp/ipco`.
fn ispe(b: &[u8], level: usize) -> Option<(u64, u64)> {
    let path: [&[u8; 4]; 3] = [b"meta", b"iprp", b"ipco"];
    let mut found = None;
    for (kind, body) in boxes(b) {
        if level < path.len() {
            if &kind == path[level] {
                // `meta` has four bytes of version and flags first.
                let inner = if level == 0 {
                    body.get(4..).unwrap_or_default()
                } else {
                    body
                };
                if let Some(size) = ispe(inner, level + 1) {
                    found = widest(found, size);
                }
            }
        } else if &kind == b"ispe" {
            if let Some(size) = be(body, 4, 4).zip(be(body, 8, 4)) {
                found = widest(found, size);
            }
        }
    }
    found
}

/// The size at the start of a JPEG XL codestream, bare or in its container.
fn jxl(b: &[u8]) -> Option<(u64, u64)> {
    let stream = if b.starts_with(&[0xFF, 0x0A]) {
        b
    } else {
        boxes(b).find_map(|(kind, body)| match &kind {
            b"jxlc" => Some(body),
            b"jxlp" => body.get(4..),
            _ => None,
        })?
    };
    if !stream.starts_with(&[0xFF, 0x0A]) {
        return None;
    }
    let mut next = 16;
    let mut bits = |n: u32| -> Option<u64> {
        let mut value = 0;
        for i in 0..n {
            let byte = *stream.get(next / 8)?;
            value |= u64::from(byte >> (next % 8) & 1) << i;
            next += 1;
        }
        Some(value)
    };
    let small = bits(1)? == 1;
    let side = |bits: &mut dyn FnMut(u32) -> Option<u64>| {
        if small {
            Some((bits(5)? + 1) * 8)
        } else {
            let width = [9, 13, 18, 30][bits(2)? as usize];
            Some(bits(width)? + 1)
        }
    };
    let height = side(&mut bits)?;
    let width = match bits(3)? {
        0 => side(&mut bits)?,
        ratio => {
            let (w, h) =
                [(1, 1), (12, 10), (4, 3), (3, 2), (16, 9), (5, 4), (2, 1)][ratio as usize - 1];
            height * w / h
        }
    };
    Some((width, height))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png_header(w: u32, h: u32, colour: u8, interlace: u8) -> Vec<u8> {
        let mut b = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
        b.extend(w.to_be_bytes());
        b.extend(h.to_be_bytes());
        b.extend([8, colour, 0, 0, interlace, 0, 0, 0, 0]);
        b
    }

    #[test]
    fn a_chunk_at_the_end_of_memory_has_no_name() {
        assert_eq!(chunk_kind(b"", usize::MAX - 5), None);
    }

    #[test]
    fn a_chunk_that_ends_past_memory_stops_the_walk() {
        assert_eq!(after(8, 4, 12), Some(24));
        assert_eq!(after(usize::MAX - 11, 0, 12), None);
        assert_eq!(after(8, u64::MAX, 12), None);
        let mut png = png_header(1, 1, 6, 0);
        png.extend([0xFF; 8]);
        assert!(!inspect("image/png", &png).too_large());
    }

    #[test]
    fn png_limits_at_their_edges() {
        let large = |w, h, c, i| inspect("image/png", &png_header(w, h, c, i)).too_large();
        assert!(!large(16_384, 16_384, 6, 0));
        assert!(large(16_385, 1, 6, 0));
        assert!(large(1, 16_385, 6, 0));
        assert!(!large(8_000, 8_000, 3, 0));
        assert!(large(8_001, 8_000, 3, 0));
        assert!(large(8_001, 8_000, 6, 1));
    }

    #[test]
    fn sizes_are_read_from_each_header() {
        let mut gif = b"GIF89a".to_vec();
        gif.extend([0x10, 0, 0x0C, 0, 0, 0, 0]);
        assert_eq!(inspect("image/gif", &gif).size, Some((16, 12)));

        let mut webp = b"RIFF\0\0\0\0WEBPVP8X\x0a\0\0\0\x02\0\0\0".to_vec();
        webp.extend([15, 0, 0, 11, 0, 0]);
        let found = inspect("image/webp", &webp);
        assert_eq!((found.size, found.animated), (Some((16, 12)), true));

        let tiff = b"II*\0\x08\0\0\0\x02\0\x00\x01\x03\0\x01\0\0\0\x10\0\0\0\x01\x01\x04\0\x01\0\0\0\x0c\0\0\0";
        assert_eq!(inspect("image/tiff", tiff).size, Some((16, 12)));

        fn in_box(kind: &[u8], body: &[u8]) -> Vec<u8> {
            let mut b = (body.len() as u32 + 8).to_be_bytes().to_vec();
            b.extend(kind);
            b.extend(body);
            b
        }
        let ispe = in_box(b"ispe", &[0, 0, 0, 0, 0, 0, 0, 16, 0, 0, 0, 12]);
        let iprp = in_box(b"iprp", &in_box(b"ipco", &ispe));
        let meta = in_box(b"meta", &[&[0; 4][..], &iprp].concat());
        let avif = [in_box(b"ftyp", b"avis\0\0\0\0"), meta].concat();
        let found = inspect("image/avif", &avif);
        assert_eq!((found.size, found.animated), (Some((16, 12)), true));

        // Bare codestream: small, height 8, ratio 1:1.
        assert_eq!(
            inspect("image/jxl", &[0xFF, 0x0A, 0x41, 0]).size,
            Some((8, 8))
        );
    }

    #[test]
    fn damaged_headers_give_no_size_and_never_panic() {
        let kinds = [
            "image/png",
            "image/jpeg",
            "image/gif",
            "image/webp",
            "image/tiff",
            "image/avif",
            "image/jxl",
        ];
        let mut state: u64 = 0x9E37_79B9_7F4A_7C15;
        for round in 0..4000 {
            let mut bytes: Vec<u8> = match round % 4 {
                0 => vec![0xFF, 0xD8],
                1 => b"\x89PNG\r\n\x1a\n".to_vec(),
                2 => b"II*\0".to_vec(),
                _ => Vec::new(),
            };
            for _ in 0..round % 97 {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                bytes.push(state as u8);
            }
            for kind in kinds {
                inspect(kind, &bytes).too_large();
            }
        }
    }
}
