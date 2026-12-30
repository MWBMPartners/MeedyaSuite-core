// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.

//! Assets: the binary items of a manifest, checked one at a time and only when
//! asked for (draft specification sections 11 and 15.1).
//!
//! A bad asset makes that item unavailable and nothing else. The reader
//! enforces the fixed ceilings, never a person's writing settings; an app may
//! only lower them.

use std::io::{self, Read, Seek, SeekFrom};

use base64::Engine;
use sha2::{Digest, Sha256};

use crate::edit::carried_or_kept;
use crate::manifest::{member, text_of, Manifest};
use crate::picture;
use crate::reason::Reason;
use crate::scan::ScanLimits;
use crate::tree::{Span, Tree};

/// Ceiling of one still picture (decoded).
pub const STILL_CEILING: u64 = 50_000_000;
/// Ceiling of one piece of animated art.
pub const ANIMATED_CEILING: u64 = 256 << 20;
/// Ceiling of one PDF.
pub const PDF_CEILING: u64 = 256 << 20;
/// Ceiling of any other item.
pub const OTHER_CEILING: u64 = 128 << 20;

/// How much is read at a time. A multiple of 4, so base64 splits cleanly.
const CHUNK: usize = 64 * 1024;

/// What a reader accepts. The default is the specification's ceilings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReadLimits {
    scan: ScanLimits,
    still: u64,
    animated: u64,
    pdf: u64,
    other: u64,
}

impl Default for ReadLimits {
    fn default() -> Self {
        Self {
            scan: ScanLimits::default(),
            still: STILL_CEILING,
            animated: ANIMATED_CEILING,
            pdf: PDF_CEILING,
            other: OTHER_CEILING,
        }
    }
}

impl ReadLimits {
    /// Lowers the whole-file limit; a larger value gives the ceiling.
    pub fn with_max_file_bytes(mut self, bytes: u64) -> Self {
        self.scan = self.scan.with_max_file_bytes(bytes);
        self
    }

    /// Lowers the still-picture limit.
    pub fn with_max_still_bytes(mut self, bytes: u64) -> Self {
        self.still = bytes.min(STILL_CEILING);
        self
    }

    /// Lowers the animated-art limit.
    pub fn with_max_animated_bytes(mut self, bytes: u64) -> Self {
        self.animated = bytes.min(ANIMATED_CEILING);
        self
    }

    /// Lowers the PDF limit.
    pub fn with_max_pdf_bytes(mut self, bytes: u64) -> Self {
        self.pdf = bytes.min(PDF_CEILING);
        self
    }

    /// Lowers the limit of every other item.
    pub fn with_max_other_bytes(mut self, bytes: u64) -> Self {
        self.other = bytes.min(OTHER_CEILING);
        self
    }

    /// The limits of the file itself.
    pub fn scan(&self) -> &ScanLimits {
        &self.scan
    }

    fn class(&self, class: Class) -> u64 {
        match class {
            Class::Still => self.still,
            Class::Animated => self.animated,
            Class::Pdf => self.pdf,
            Class::Other => self.other,
        }
    }

    fn largest(&self) -> u64 {
        self.still.max(self.animated).max(self.pdf).max(self.other)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Class {
    Still,
    Animated,
    Pdf,
    Other,
}

/// Why an asset could not be handed out.
#[derive(Debug, thiserror::Error)]
pub enum AssetError {
    /// The item broke a rule; the rest of the file is still used.
    #[error("this item is unavailable: {0}")]
    Refused(Reason),
    /// The file could not be read.
    #[error("the item could not be read: {0}")]
    Io(#[from] io::Error),
}

impl AssetError {
    /// The reason code, when the item was at fault.
    pub fn reason(&self) -> Option<Reason> {
        match self {
            AssetError::Refused(r) => Some(*r),
            AssetError::Io(_) => None,
        }
    }
}

/// One checked item.
#[derive(Debug, Clone)]
pub struct Asset {
    /// Its type, confirmed from its first bytes.
    pub media_type: String,
    /// The decoded bytes, matching the digest in its key.
    pub bytes: Vec<u8>,
    /// Width and height from the picture header, when it could be measured.
    /// `None` for anything else: bound a picture yourself before decoding it.
    pub size: Option<(u64, u64)>,
}

fn refused<T>(reason: Reason) -> Result<T, AssetError> {
    Err(AssetError::Refused(reason))
}

/// The types of section 11.1. SVG is listed there, but only as cleaned, and
/// no cleaner exists here.
const ALLOWED: &[&str] = &[
    "image/jpeg",
    "image/png",
    "image/webp",
    "image/avif",
    "image/heic",
    "image/jxl",
    "image/gif",
    "image/tiff",
    "video/mp4",
    "video/quicktime",
    "application/pdf",
    "font/ttf",
    "font/otf",
    "font/woff2",
    "text/plain",
    "application/octet-stream",
];

const SVG: &str = "image/svg+xml";

/// Whether `head`, the start of the item, is what `claimed` says.
/// `text/plain` and `application/octet-stream` are not told by first bytes.
fn matches_type(claimed: &str, head: &[u8]) -> bool {
    let brands: Vec<&[u8]> = if head.get(4..8) == Some(b"ftyp") {
        let size = head[..4].iter().fold(0, |n, &b| n << 8 | usize::from(b));
        // Major brand, then the compatible ones after the minor version.
        let end = size.min(head.len()).max(12).min(head.len());
        head.get(8..end)
            .map(|b| {
                b.chunks_exact(4)
                    .enumerate()
                    .filter(|(i, _)| *i != 1)
                    .map(|(_, c)| c)
                    .collect()
            })
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    let avif = brands.iter().any(|b| matches!(*b, b"avif" | b"avis"));
    let is_heic = |b: &&[u8]| {
        matches!(
            *b,
            b"heic" | b"heix" | b"heim" | b"heis" | b"hevc" | b"hevx"
        )
    };
    let major = brands.first().copied();
    match claimed {
        "image/jpeg" => head.starts_with(&[0xFF, 0xD8, 0xFF]),
        "image/png" => head.starts_with(b"\x89PNG\r\n\x1a\n"),
        "image/webp" => head.starts_with(b"RIFF") && head.get(8..12) == Some(b"WEBP"),
        "image/avif" => avif,
        "image/heic" => brands.iter().any(is_heic),
        "image/jxl" => {
            head.starts_with(&[0xFF, 0x0A]) || head.starts_with(b"\0\0\0\x0cJXL \r\n\x87\n")
        }
        "image/gif" => head.starts_with(b"GIF87a") || head.starts_with(b"GIF89a"),
        "image/tiff" => head.starts_with(b"II*\0") || head.starts_with(b"MM\0*"),
        "video/quicktime" => major == Some(b"qt  "),
        "video/mp4" => major.is_some_and(|m| m != b"qt  ") && !brands.iter().any(is_heic) && !avif,
        "application/pdf" => head.starts_with(b"%PDF-"),
        "font/ttf" => head.starts_with(&[0, 1, 0, 0]) || head.starts_with(b"true"),
        "font/otf" => head.starts_with(b"OTTO"),
        "font/woff2" => head.starts_with(b"wOF2"),
        "text/plain" | "application/octet-stream" => true,
        _ => false,
    }
}

/// Types never interpreted, so first bytes say nothing about them.
pub(crate) fn is_opaque(mime: &str) -> bool {
    matches!(mime, "application/octet-stream" | "text/plain")
}

/// The types a picture record can show.
pub(crate) fn is_picture_type(mime: &str) -> bool {
    ALLOWED.contains(&mime) && (mime.starts_with("image/") || mime.starts_with("video/"))
}

/// The picture type the first bytes of `bytes` show, if any.
pub(crate) fn sniff_picture(bytes: &[u8]) -> Option<&'static str> {
    let head = &bytes[..bytes.len().min(4096)];
    ALLOWED
        .iter()
        .copied()
        .find(|t| is_picture_type(t) && matches_type(t, head))
}

/// The class of a type before its header is read.
fn class_of(mime: &str, animated: bool) -> Class {
    match mime {
        "video/mp4" | "video/quicktime" => Class::Animated,
        "application/pdf" => Class::Pdf,
        m if m.starts_with("image/") && animated => Class::Animated,
        m if m.starts_with("image/") => Class::Still,
        _ => Class::Other,
    }
}

/// Where an asset's base64 text is.
enum Text<'a> {
    /// In the file read.
    File(Span),
    /// Added in memory.
    Held(&'a str),
}

/// Calls `each` with the text a chunk at a time.
fn chunks<S: Read + Seek>(
    text: &Text<'_>,
    source: &mut S,
    mut each: impl FnMut(&[u8], bool) -> Result<(), AssetError>,
) -> Result<(), AssetError> {
    match text {
        Text::Held(s) => {
            let count = s.len().div_ceil(CHUNK);
            s.as_bytes()
                .chunks(CHUNK)
                .enumerate()
                .try_for_each(|(i, c)| each(c, i + 1 == count))
        }
        Text::File(span) => {
            source.seek(SeekFrom::Start(span.start))?;
            let mut left = span.len;
            let mut buffer = vec![0; CHUNK];
            while left > 0 {
                let want = left.min(CHUNK as u64) as usize;
                source.read_exact(&mut buffer[..want])?;
                left -= want as u64;
                each(&buffer[..want], left == 0)?;
            }
            Ok(())
        }
    }
}

fn decode(chunk: &[u8]) -> Result<Vec<u8>, AssetError> {
    base64::engine::general_purpose::STANDARD
        .decode(chunk)
        .map_err(|_| AssetError::Refused(Reason::BadBase64))
}

/// Checks bytes that are held whole: true type, class ceiling, picture header.
/// Used for items being added, so that nothing is written which would not read.
pub(crate) fn check_bytes(
    mime: &str,
    bytes: &[u8],
    limits: &ReadLimits,
) -> Result<(Class, Option<(u64, u64)>), Reason> {
    if mime == SVG {
        return Err(Reason::SvgNotSupported);
    }
    if !ALLOWED.contains(&mime) {
        return Err(Reason::TypeNotAllowed);
    }
    if !matches_type(mime, &bytes[..bytes.len().min(4096)])
        || (mime == "text/plain" && std::str::from_utf8(bytes).is_err())
    {
        return Err(Reason::TypeMismatch);
    }
    let found = picture::inspect(mime, bytes);
    let class = class_of(mime, found.animated);
    if bytes.len() as u64 > limits.class(class) {
        return Err(Reason::ItemTooLarge);
    }
    if found.too_large() {
        return Err(Reason::PictureTooLarge);
    }
    Ok((class, found.size))
}

impl Manifest {
    /// The members of the asset `key`, when the file holds it. Looked up in a
    /// map, not by walking the pool.
    pub(crate) fn asset_members(&self, key: &str) -> Option<&[(String, Tree)]> {
        let at = *self.asset_index.get(key)?;
        match member(&self.root, "assets") {
            Some(Tree::Object(assets)) => match assets.get(at) {
                Some((_, Tree::Object(members))) => Some(members),
                _ => None,
            },
            _ => None,
        }
    }

    /// The keys of the pool, in the order written.
    pub fn asset_keys(&self) -> impl Iterator<Item = &str> {
        let assets = match member(&self.root, "assets") {
            Some(Tree::Object(a)) => a.as_slice(),
            _ => &[],
        };
        assets.iter().map(|(key, _)| key.as_str())
    }

    /// The asset `key`, checked. `source` is the file this manifest was read
    /// from; its bytes are read only here. Peak memory is the one item.
    ///
    /// Refused for a read-only manifest, of which nothing may be used.
    ///
    /// A GIF or TIFF that any picture names other than as `carried` or `kept`
    /// is refused here; ask for it through [`Manifest::read_picture`].
    pub fn read_asset<S: Read + Seek>(
        &self,
        key: &str,
        source: &mut S,
    ) -> Result<Asset, AssetError> {
        self.load(key, source, None)
    }

    /// The picture a picture record shows (its `still` one when `still`),
    /// checked as [`Manifest::read_asset`] does, but with the GIF and TIFF rule
    /// judged for this record alone. An item held as opaque bytes is given the
    /// picture type its first bytes show, and refused when they show none.
    pub fn read_picture<S: Read + Seek>(
        &self,
        picture: &Tree,
        still: bool,
        source: &mut S,
    ) -> Result<Asset, AssetError> {
        let name = if still { "still" } else { "asset" };
        let Some(key) = text_of(picture.get(name)) else {
            return refused(Reason::MissingAsset);
        };
        self.load(key, source, Some(carried_or_kept(picture)))
    }

    /// `copied` is `None` for a read by key, else whether the picture asking
    /// says its bytes came from a file.
    fn load<S: Read + Seek>(
        &self,
        key: &str,
        source: &mut S,
        copied: Option<bool>,
    ) -> Result<Asset, AssetError> {
        if let crate::ReadState::ReadOnly(reason) = self.state {
            return refused(reason);
        }
        let Some(members) = self.asset_members(key) else {
            return refused(Reason::MissingAsset);
        };
        if member(members, "external").is_some() {
            return refused(Reason::ExternalNotSupported);
        }
        let mut mime = text_of(member(members, "type")).unwrap_or_default();
        if mime == SVG {
            return refused(Reason::SvgNotSupported);
        }
        let gif_or_tiff = |t: &str| matches!(t, "image/gif" | "image/tiff");
        if !ALLOWED.contains(&mime)
            || (copied.is_none() && gif_or_tiff(mime) && self.pictures_not_copied().contains(key))
        {
            return refused(Reason::TypeNotAllowed);
        }
        let text = match member(members, "data") {
            Some(Tree::Data(span)) => Text::File(*span),
            Some(Tree::Text(s)) => Text::Held(s),
            _ => return refused(Reason::MissingAsset),
        };
        let length = match &text {
            Text::File(span) => span.len,
            Text::Held(s) => s.len() as u64,
        };
        let bytes = match member(members, "bytes") {
            Some(Tree::Int(n)) => u64::try_from(*n).unwrap_or(0),
            _ => 0,
        };

        // Only the base64 alphabet, with `=` only at the very end: checked
        // before the lengths, so that an escape is called what it is.
        let mut padding = 0u64;
        chunks(&text, source, |chunk, _| {
            for &b in chunk {
                match b {
                    b'=' => padding += 1,
                    b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'+' | b'/' if padding == 0 => {}
                    _ => return refused(Reason::BadBase64),
                }
            }
            Ok(())
        })?;
        if padding > 2 {
            return refused(Reason::BadBase64);
        }
        // Both the length and the padding must give `bytes`, before anything
        // is decoded or set aside for it.
        if length != bytes.div_ceil(3).saturating_mul(4) || length / 4 * 3 - padding != bytes {
            return refused(Reason::SizeMismatch);
        }

        // The real type and the class, from the first chunk.
        let mut head = Vec::new();
        match &text {
            Text::Held(s) => head.extend_from_slice(&s.as_bytes()[..s.len().min(CHUNK)]),
            Text::File(span) => {
                source.seek(SeekFrom::Start(span.start))?;
                source
                    .by_ref()
                    .take(span.len.min(CHUNK as u64))
                    .read_to_end(&mut head)?;
            }
        }
        head.truncate(5_464);
        let head = decode(&head)?;
        if copied.is_some() && is_opaque(mime) {
            let Some(real) = sniff_picture(&head) else {
                return refused(Reason::TypeMismatch);
            };
            mime = real;
        }
        if copied == Some(false) && gif_or_tiff(mime) {
            return refused(Reason::TypeNotAllowed);
        }
        if !matches_type(mime, &head) {
            return refused(Reason::TypeMismatch);
        }
        // Whether a picture moves is known only from the whole header; video
        // and everything else is settled now.
        let picture_type = mime.starts_with("image/");
        let early = if picture_type && mime == "image/jpeg" {
            self.limits.class(Class::Still)
        } else if picture_type {
            self.limits.still.max(self.limits.animated)
        } else {
            self.limits.class(class_of(mime, false))
        };
        if bytes > early.min(self.limits.largest()) {
            return refused(Reason::ItemTooLarge);
        }

        let mut out = Vec::with_capacity(bytes as usize);
        let mut hash = Sha256::new();
        chunks(&text, source, |chunk, _| {
            let decoded = decode(chunk)?;
            hash.update(&decoded);
            out.extend_from_slice(&decoded);
            Ok(())
        })?;
        if format!("sha256:{}", hex(&hash.finalize())) != key {
            return refused(Reason::DigestMismatch);
        }
        let (_, size) = check_bytes(mime, &out, &self.limits).map_err(AssetError::Refused)?;
        Ok(Asset {
            media_type: mime.to_owned(),
            bytes: out,
            size,
        })
    }

    /// Every asset key that the known parts of the entries refer to, each
    /// once, in the order met.
    pub fn referenced_assets(&self) -> Vec<&str> {
        let mut seen = std::collections::HashSet::new();
        let mut out = Vec::new();
        for entry in self.entries() {
            references(entry.tree, &mut |key| {
                if seen.insert(key) {
                    out.push(key);
                }
            });
        }
        out
    }
}

/// Calls `found` with each asset key named by the known members of an entry.
pub(crate) fn references<'a>(entry: &'a Tree, found: &mut dyn FnMut(&'a str)) {
    fn items(v: Option<&Tree>) -> &[Tree] {
        match v {
            Some(Tree::List(l)) => l,
            _ => &[],
        }
    }
    let mut add = |v: Option<&'a Tree>| {
        if let Some(Tree::Text(s)) = v {
            found(s);
        }
    };
    for tag in items(entry.get("tags")) {
        add(tag.get("scope").and_then(|s| s.get("asset")));
        for value in items(tag.get("values")) {
            add(value.get("asset"));
        }
    }
    for picture in items(entry.get("pictures")) {
        add(picture.get("asset"));
        add(picture.get("still"));
    }
    for name in ["attachments", "losses"] {
        for item in items(entry.get(name)) {
            add(item.get("asset"));
        }
    }
}

/// Lower-case hex.
pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ftyp(brands: &[&[u8; 4]]) -> Vec<u8> {
        let mut b = (16 + 4 * (brands.len() as u32 - 1)).to_be_bytes().to_vec();
        b.extend(b"ftyp");
        b.extend(brands[0]);
        b.extend([0; 4]);
        for brand in &brands[1..] {
            b.extend(*brand);
        }
        b
    }

    #[test]
    fn box_brands_tell_video_from_pictures() {
        let is = |t: &str, b: &[&[u8; 4]]| matches_type(t, &ftyp(b));
        assert!(is("video/mp4", &[b"isom", b"mp42"]));
        assert!(is("video/quicktime", &[b"qt  "]));
        assert!(!is("video/mp4", &[b"qt  "]));
        assert!(is("image/avif", &[b"mif1", b"avif"]));
        assert!(!is("video/mp4", &[b"mif1", b"avif"]));
        assert!(is("image/heic", &[b"heic"]));
        assert!(!is("video/mp4", &[b"heic"]));
        assert!(!is("video/mp4", &[b"mif1", b"heic"]));
        assert!(is("image/heic", &[b"mif1", b"heic"]));
        assert!(!is("image/avif", &[b"isom"]));
    }
}
