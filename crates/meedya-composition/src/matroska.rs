// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.

//! A **read-only** reader of the track facts in a Matroska or WebM file
//! (issue #161, slice 6, issue #168). Feature `matroska`.
//!
//! Input is bytes only. The reader finds the `Tracks` element **without
//! reading the film**: it walks the children of the `Segment` by size and
//! stops at the first `Cluster` (RFC 9559 section 6.1 puts `Tracks` before
//! it, or in a `SeekHead` before it). No `Cluster` is ever entered or counted.
//! A caller may pass the whole file ([`read_tracks`]) or only pieces of it
//! ([`read_tracks_from_pieces`]); if more is needed the answer is
//! [`MatroskaError::MoreNeeded`] and nothing is kept between calls.
//!
//! Every number is kept **as stored**; only structure is refused. Where an
//! element has a default in the RFC, [`OrDefault`] says whether the file
//! stored it. A withdrawn (deprecated) element is reported in
//! [`MkvTrackFacts::deprecated`] and never used. The format states **no**
//! picture-in-picture, grid, group of camera angles or link, and none is
//! claimed here.
//!
//! The `CRC-32` checksum element is skipped and **not checked** (RFC 9559
//! section 26 allows that). Element numbers were compared with the RFC 9559
//! registry; no player was tested.
//!
//! Hostile input never panics: every read is bounds-checked, sizes are added
//! with `checked_add`, nesting is fixed by the element table (no recursion),
//! and every count and size has a limit (the public constants).

use std::cmp::min;

/// Most elements looked at in one call, at all levels (`SeekHead` included).
pub const MAX_ELEMENTS: usize = 1_000_000;
/// Largest EBML header content, in bytes.
pub const MAX_HEADER_BYTES: u64 = 65_536;
/// Largest `SeekHead` content, in bytes.
pub const MAX_SEEK_HEAD_BYTES: u64 = 1024 * 1024;
/// Largest `Tracks` content, in bytes (codec set-up data lives there).
pub const MAX_TRACKS_BYTES: u64 = 16 * 1024 * 1024;
/// Most `TrackEntry` elements read.
pub const MAX_TRACK_ENTRIES: usize = 256;
/// Most `TrackPlane` elements read from one track.
pub const MAX_PLANES: usize = 64;
/// Most `TrackJoinUID` elements read from one track.
pub const MAX_JOINED_TRACKS: usize = 64;
/// Most withdrawn elements recorded for one track.
pub const MAX_DEPRECATED: usize = 64;
/// Longest text kept; longer text is [`MkvText::Unreadable`].
pub const MAX_TEXT_BYTES: usize = 4096;
/// Most pieces passed to [`read_tracks_from_pieces`].
pub const MAX_PIECES: usize = 64;

const ID_EBML: u32 = 0x1A45_DFA3;
const ID_SEGMENT: u32 = 0x1853_8067;
const ID_SEEK_HEAD: u32 = 0x114D_9B74;
const ID_TRACKS: u32 = 0x1654_AE6B;
const ID_CLUSTER: u32 = 0x1F43_B675;
const MAGIC: [u8; 4] = [0x1A, 0x45, 0xDF, 0xA3];

/// The document type of the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum DocType {
    /// `matroska`.
    Matroska,
    /// `webm`.
    WebM,
}

/// A number from the file, with whether the file stored it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct OrDefault {
    /// The stored number, or the RFC default.
    pub value: u64,
    /// False: absent or no bytes, so `value` is the RFC default.
    pub stored: bool,
}

impl OrDefault {
    /// A number and whether the file stored it.
    pub fn new(value: u64, stored: bool) -> Self {
        Self { value, stored }
    }
}

/// Text from the file.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum MkvText {
    /// Readable text (cut at the first 0 byte).
    Text(String),
    /// Not UTF-8 (or not ASCII, for the ASCII kind), or over
    /// [`MAX_TEXT_BYTES`]; `bytes` is the length of the text.
    Unreadable {
        /// The length of the text (up to the first 0 byte).
        bytes: usize,
    },
}

/// What the file says about its tracks, in file order.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct MkvLayout {
    /// `matroska` or `webm`.
    pub doc_type: DocType,
    /// `DocTypeVersion` (default 1).
    pub doc_type_version: u64,
    /// `DocTypeReadVersion` (default 1).
    pub doc_type_read_version: u64,
    /// False when the `Segment` has the unknown size (live streams).
    pub segment_size_known: bool,
    /// True when the `Segment`'s stated end is past the file's length.
    pub cut_short: bool,
    /// The tracks, in file order.
    pub tracks: Vec<MkvTrackFacts>,
}

/// One `TrackEntry`. Numbers are kept as stored; `None` is "not in the file".
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct MkvTrackFacts {
    /// The place in the file, counting from 1.
    pub entry: usize,
    /// `TrackNumber`.
    pub track_number: Option<u64>,
    /// `TrackUID`.
    pub track_uid: Option<u64>,
    /// `TrackType`.
    pub track_type: Option<u64>,
    /// `FlagEnabled` (default 1).
    pub enabled: OrDefault,
    /// `FlagDefault` (default 1).
    pub default: OrDefault,
    /// `FlagForced` (default 0).
    pub forced: OrDefault,
    /// `FlagHearingImpaired`.
    pub hearing_impaired: Option<u64>,
    /// `FlagVisualImpaired`.
    pub visual_impaired: Option<u64>,
    /// `FlagTextDescriptions`.
    pub text_descriptions: Option<u64>,
    /// `FlagOriginal`.
    pub original: Option<u64>,
    /// `FlagCommentary`.
    pub commentary: Option<u64>,
    /// `Name`.
    pub name: Option<MkvText>,
    /// `Language`. `None`: absent or no bytes, so `eng`.
    pub language: Option<MkvText>,
    /// `LanguageBCP47`.
    pub language_bcp47: Option<MkvText>,
    /// `CodecID`.
    pub codec_id: Option<MkvText>,
    /// The `Video` element.
    pub video: Option<MkvVideoFacts>,
    /// The `TrackOperation` element.
    pub operation: Option<TrackOperation>,
    /// Withdrawn elements found, in file order.
    pub deprecated: Vec<DeprecatedElement>,
}

/// The `Video` element of a track.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct MkvVideoFacts {
    /// `PixelWidth`.
    pub pixel_width: Option<u64>,
    /// `PixelHeight`.
    pub pixel_height: Option<u64>,
    /// `PixelCropTop` (default 0).
    pub crop_top: OrDefault,
    /// `PixelCropBottom` (default 0).
    pub crop_bottom: OrDefault,
    /// `PixelCropLeft` (default 0).
    pub crop_left: OrDefault,
    /// `PixelCropRight` (default 0).
    pub crop_right: OrDefault,
    /// `DisplayWidth` (no bytes counts as absent).
    pub display_width: Option<u64>,
    /// `DisplayHeight` (no bytes counts as absent).
    pub display_height: Option<u64>,
    /// `DisplayUnit` (default 0, pixels).
    pub display_unit: OrDefault,
    /// `FlagInterlaced` (default 0).
    pub interlaced: OrDefault,
    /// `FieldOrder` (default 2).
    pub field_order: OrDefault,
    /// `StereoMode` (default 0).
    pub stereo_mode: OrDefault,
    /// `AlphaMode` (default 0).
    pub alpha_mode: OrDefault,
    /// A `Projection` element was there (not read further).
    pub has_projection: bool,
}

impl MkvVideoFacts {
    /// The display size, in `display_unit`. Each side is the stored value,
    /// else, when the unit is 0, the pixels minus the two crops. `None` if
    /// either side is missing, 0, or below 0. A calculation only: the crop
    /// itself belongs to other work.
    pub fn display_size(&self) -> Option<(u64, u64)> {
        let side = |stored: Option<u64>, pixels: Option<u64>, a: u64, b: u64| -> Option<u64> {
            let v = match stored {
                Some(v) => v,
                None if self.display_unit.value == 0 => pixels?.checked_sub(a.checked_add(b)?)?,
                None => return None,
            };
            (v != 0).then_some(v)
        };
        let w = side(
            self.display_width,
            self.pixel_width,
            self.crop_left.value,
            self.crop_right.value,
        )?;
        let h = side(
            self.display_height,
            self.pixel_height,
            self.crop_top.value,
            self.crop_bottom.value,
        )?;
        Some((w, h))
    }
}

/// The `TrackOperation` element: how this track is made from others.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct TrackOperation {
    /// `TrackCombinePlanes`: the planes, in stored order.
    pub combine_planes: Option<Vec<TrackPlane>>,
    /// `TrackJoinBlocks`: the `TrackJoinUID` numbers, in stored order.
    pub join_blocks: Option<Vec<u64>>,
}

/// One `TrackPlane`.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct TrackPlane {
    /// `TrackPlaneUID`.
    pub uid: Option<u64>,
    /// `TrackPlaneType` (0 left eye, 1 right eye, 2 background).
    pub plane_type: Option<u64>,
}

/// A withdrawn element found in a track.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct DeprecatedElement {
    /// The RFC's name for it.
    pub name: &'static str,
    /// What it held.
    pub value: DeprecatedValue,
}

impl DeprecatedElement {
    /// A withdrawn element.
    pub fn new(name: &'static str, value: DeprecatedValue) -> Self {
        Self { name, value }
    }
}

/// What a withdrawn element held.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum DeprecatedValue {
    /// A whole number of up to 8 bytes.
    Number(u64),
    /// Anything else: only the length, so a stored web address is never
    /// handed on.
    Bytes {
        /// The length in bytes.
        length: usize,
    },
}

/// Why a file could not be read.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum MatroskaError {
    /// Does not start with an EBML header.
    #[error("not an EBML file")]
    NotEbml,
    /// The file ends inside an element.
    #[error("the file ends inside the element at {offset}")]
    Truncated {
        /// The element's first byte.
        offset: u64,
    },
    /// Read `at_least` bytes from `from` and call again with them added.
    #[error("more bytes are needed: {at_least} from {from}")]
    MoreNeeded {
        /// The first byte wanted.
        from: u64,
        /// How many bytes at least.
        at_least: u64,
    },
    /// An element number that is not allowed.
    #[error("bad element number at {offset}")]
    BadElementId {
        /// The element's first byte.
        offset: u64,
    },
    /// An element size that is not allowed.
    #[error("bad element size at {offset}")]
    BadElementSize {
        /// The element's first byte.
        offset: u64,
    },
    /// An unknown size on an element that may not have one.
    #[error("unknown size on element {id:#X} at {offset}")]
    UnknownSize {
        /// The element number.
        id: u32,
        /// The element's first byte.
        offset: u64,
    },
    /// An element reaches past the end of the element holding it.
    #[error("the element at {offset} reaches past its parent")]
    ElementExceedsParent {
        /// The element's first byte.
        offset: u64,
    },
    /// A whole number longer than 8 bytes.
    #[error("element {id:#X} at {offset} is a number of {length} bytes")]
    BadLength {
        /// The element number.
        id: u32,
        /// The element's first byte.
        offset: u64,
        /// The length stored.
        length: u64,
    },
    /// A needed element is not there.
    #[error("the file has no {0}")]
    MissingElement(&'static str),
    /// A `SeekHead` entry for `Tracks` that points at nothing usable.
    #[error("the seek entry for the tracks points at {offset}, which is not a track list")]
    BadSeek {
        /// Where it points.
        offset: u64,
    },
    /// A document type other than `matroska` and `webm`.
    #[error("document type {found:?} is not supported")]
    UnsupportedDocType {
        /// What was found.
        found: String,
    },
    /// A version this reader does not read.
    #[error("{element} {found} is over {max}")]
    UnsupportedVersion {
        /// Which element.
        element: &'static str,
        /// The value found.
        found: u64,
        /// The highest read.
        max: u64,
    },
    /// A limit was passed.
    #[error("too many {what} (at most {max})")]
    LimitExceeded {
        /// What was counted.
        what: &'static str,
        /// The limit.
        max: usize,
    },
}

impl MatroskaError {
    /// A stable code for this kind of fault.
    pub fn code(&self) -> &'static str {
        match self {
            Self::NotEbml => "not_ebml",
            Self::Truncated { .. } => "truncated",
            Self::MoreNeeded { .. } => "more_needed",
            Self::BadElementId { .. } => "bad_element_id",
            Self::BadElementSize { .. } => "bad_element_size",
            Self::UnknownSize { .. } => "unknown_size",
            Self::ElementExceedsParent { .. } => "element_exceeds_parent",
            Self::BadLength { .. } => "bad_length",
            Self::MissingElement(_) => "missing_element",
            Self::BadSeek { .. } => "bad_seek",
            Self::UnsupportedDocType { .. } => "unsupported_doc_type",
            Self::UnsupportedVersion { .. } => "unsupported_version",
            Self::LimitExceeded { .. } => "limit_exceeded",
        }
    }
}

type Res<T> = Result<T, MatroskaError>;

/// A part of the file the caller has read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FilePiece<'a> {
    /// The file position of the first byte.
    pub offset: u64,
    /// The bytes.
    pub bytes: &'a [u8],
}

impl<'a> FilePiece<'a> {
    /// A piece.
    pub fn new(offset: u64, bytes: &'a [u8]) -> Self {
        Self { offset, bytes }
    }
}

/// Reads the track facts of a whole file held in memory.
///
/// # Errors
///
/// A typed [`MatroskaError`]; never [`MatroskaError::MoreNeeded`].
pub fn read_tracks(file: &[u8]) -> Result<MkvLayout, MatroskaError> {
    let piece = [FilePiece::new(0, file)];
    read_tracks_from_pieces(file.len() as u64, &piece)
}

/// Reads the track facts from parts of a file. `file_len` is the file's
/// length (`u64::MAX`: not known, a live stream). A range wanted lies inside
/// **one** piece; adjacent pieces are not joined.
///
/// # Errors
///
/// A typed [`MatroskaError`]; [`MatroskaError::MoreNeeded`] says which range
/// to read and add as another piece.
pub fn read_tracks_from_pieces(
    file_len: u64,
    pieces: &[FilePiece<'_>],
) -> Result<MkvLayout, MatroskaError> {
    if pieces.len() > MAX_PIECES {
        return Err(MatroskaError::LimitExceeded {
            what: "pieces",
            max: MAX_PIECES,
        });
    }
    let src = Src { file_len, pieces };
    let mut ctr = 0usize;
    // The magic bytes.
    if file_len == 0 {
        return Err(MatroskaError::Truncated { offset: 0 });
    }
    let want = min(12, file_len) as usize;
    let Some(win) = src.window(0, want) else {
        return Err(MatroskaError::MoreNeeded {
            from: 0,
            at_least: want as u64,
        });
    };
    let n = min(win.len(), 4);
    if win[..n] != MAGIC[..n] {
        return Err(MatroskaError::NotEbml);
    }
    if win.len() < min(4, want) {
        return Err(MatroskaError::MoreNeeded {
            from: 0,
            at_least: want as u64,
        });
    }
    if win.len() < 4 {
        return Err(MatroskaError::Truncated { offset: 0 });
    }
    // The EBML header.
    let h = src.decode(&mut ctr, 0, u64::MAX)?;
    let end = src.check(&h, u64::MAX)?;
    let body = src.content(&h, end)?;
    let (doc_type, doc_type_version, doc_type_read_version) =
        parse_ebml(&mut ctr, file_len, h.content_start(), body)?;
    // Skip to the Segment.
    let mut pos = end;
    let seg = loop {
        if pos >= file_len {
            return Err(MatroskaError::MissingElement("Segment"));
        }
        let h = src.decode(&mut ctr, pos, u64::MAX)?;
        if h.id == ID_EBML {
            return Err(MatroskaError::MissingElement("Segment"));
        }
        if h.id == ID_SEGMENT {
            break h;
        }
        if h.size.is_none() {
            return Err(MatroskaError::UnknownSize {
                id: h.id,
                offset: h.offset,
            });
        }
        pos = src.check(&h, u64::MAX)?;
    };
    let seg_start = seg.content_start();
    let segment_size_known = seg.size.is_some();
    let seg_end = match seg.size {
        Some(s) => seg_start.saturating_add(s),
        None => file_len,
    };
    let cut_short = segment_size_known && file_len != u64::MAX && seg_end > file_len;
    let tracks = find_tracks(&src, &mut ctr, seg_start, seg_end, segment_size_known)?;
    Ok(MkvLayout {
        doc_type,
        doc_type_version,
        doc_type_read_version,
        segment_size_known,
        cut_short,
        tracks,
    })
}

// ----- element headers -------------------------------------------------

#[derive(Debug, Clone, Copy)]
struct Header {
    id: u32,
    offset: u64,
    hdr_len: u64,
    /// `None`: the unknown size.
    size: Option<u64>,
}

impl Header {
    fn content_start(&self) -> u64 {
        self.offset.saturating_add(self.hdr_len)
    }
}

enum Parsed {
    Ok {
        id: u32,
        hdr_len: usize,
        size: Option<u64>,
    },
    NeedMore,
    BadId,
    BadSize,
}

fn parse_header(win: &[u8]) -> Parsed {
    let Some(&b0) = win.first() else {
        return Parsed::NeedMore;
    };
    if b0 < 0x10 {
        return Parsed::BadId;
    }
    let l = b0.leading_zeros() as usize + 1;
    if win.len() < l {
        return Parsed::NeedMore;
    }
    let id = win[..l].iter().fold(0u32, |a, b| (a << 8) | u32::from(*b));
    let d = u64::from(id) & ((1u64 << (7 * l)) - 1);
    let lower = (1u64 << (7 * (l - 1))) - 1;
    let upper = (1u64 << (7 * l)) - 1;
    if d < lower || d >= upper {
        return Parsed::BadId;
    }
    let Some(&s0) = win.get(l) else {
        return Parsed::NeedMore;
    };
    if s0 == 0 {
        return Parsed::BadSize;
    }
    let ls = s0.leading_zeros() as usize + 1;
    if win.len() < l + ls {
        return Parsed::NeedMore;
    }
    let mut v = u64::from(s0) & (0xFFu64 >> ls);
    for b in &win[l + 1..l + ls] {
        v = (v << 8) | u64::from(*b);
    }
    let all_ones = (1u64 << (7 * ls)) - 1;
    Parsed::Ok {
        id,
        hdr_len: l + ls,
        size: (v != all_ones).then_some(v),
    }
}

fn size_limit(id: u32) -> Option<(u64, &'static str)> {
    match id {
        ID_EBML => Some((MAX_HEADER_BYTES, "EBML header bytes")),
        ID_SEEK_HEAD => Some((MAX_SEEK_HEAD_BYTES, "SeekHead bytes")),
        ID_TRACKS => Some((MAX_TRACKS_BYTES, "Tracks bytes")),
        _ => None,
    }
}

struct Src<'p, 'a> {
    file_len: u64,
    pieces: &'p [FilePiece<'a>],
}

impl<'p, 'a> Src<'p, 'a> {
    fn piece_end(&self, p: &FilePiece<'_>) -> u64 {
        p.offset
            .saturating_add(p.bytes.len() as u64)
            .min(self.file_len)
    }

    /// Up to `want` bytes from `pos`, from the piece holding `pos` that
    /// reaches furthest.
    fn window(&self, pos: u64, want: usize) -> Option<&'a [u8]> {
        let mut best: Option<(&FilePiece<'a>, u64)> = None;
        for p in self.pieces {
            let end = self.piece_end(p);
            if p.offset <= pos && pos < end && best.is_none_or(|(_, e)| end > e) {
                best = Some((p, end));
            }
        }
        let (p, end) = best?;
        let s = (pos - p.offset) as usize;
        let e = (min(pos.saturating_add(want as u64), end) - p.offset) as usize;
        Some(&p.bytes[s..e])
    }

    /// The bytes from `start` to `end`, if one piece holds them all.
    fn span(&self, start: u64, end: u64) -> Option<&'a [u8]> {
        self.pieces
            .iter()
            .find(|p| p.offset <= start && end <= self.piece_end(p))
            .map(|p| &p.bytes[(start - p.offset) as usize..(end - p.offset) as usize])
    }

    /// Reads an element's number and size. `pos` must be below
    /// `min(parent_end, file_len)`.
    fn decode(&self, ctr: &mut usize, pos: u64, parent_end: u64) -> Res<Header> {
        *ctr += 1;
        if *ctr > MAX_ELEMENTS {
            return Err(MatroskaError::LimitExceeded {
                what: "elements",
                max: MAX_ELEMENTS,
            });
        }
        let avail_end = parent_end.min(self.file_len);
        let want = avail_end.saturating_sub(pos).clamp(1, 12);
        let Some(win) = self.window(pos, want as usize) else {
            return Err(MatroskaError::MoreNeeded {
                from: pos,
                at_least: want,
            });
        };
        match parse_header(win) {
            Parsed::Ok { id, hdr_len, size } => {
                if size.is_none() && id != ID_SEGMENT && id != ID_CLUSTER {
                    return Err(MatroskaError::UnknownSize { id, offset: pos });
                }
                Ok(Header {
                    id,
                    offset: pos,
                    hdr_len: hdr_len as u64,
                    size,
                })
            }
            Parsed::BadId => Err(MatroskaError::BadElementId { offset: pos }),
            Parsed::BadSize => Err(MatroskaError::BadElementSize { offset: pos }),
            Parsed::NeedMore => {
                if (win.len() as u64) < want {
                    Err(MatroskaError::MoreNeeded {
                        from: pos,
                        at_least: want,
                    })
                } else if parent_end <= self.file_len {
                    Err(MatroskaError::ElementExceedsParent { offset: pos })
                } else {
                    Err(MatroskaError::Truncated { offset: pos })
                }
            }
        }
    }

    /// Checks a known-size element against its parent, the limits and the
    /// file's end, and gives its end.
    fn check(&self, h: &Header, parent_end: u64) -> Res<u64> {
        let size = h.size.ok_or(MatroskaError::UnknownSize {
            id: h.id,
            offset: h.offset,
        })?;
        let exceeds = MatroskaError::ElementExceedsParent { offset: h.offset };
        let end = h.content_start().checked_add(size).ok_or(exceeds.clone())?;
        if end > parent_end {
            return Err(exceeds);
        }
        if let Some((max, what)) = size_limit(h.id) {
            if size > max {
                return Err(MatroskaError::LimitExceeded {
                    what,
                    max: max as usize,
                });
            }
        }
        if end > self.file_len {
            return Err(MatroskaError::Truncated { offset: h.offset });
        }
        Ok(end)
    }

    /// The content of a checked element, whole, or `MoreNeeded`.
    fn content(&self, h: &Header, end: u64) -> Res<&'a [u8]> {
        self.span(h.content_start(), end)
            .ok_or(MatroskaError::MoreNeeded {
                from: h.offset,
                at_least: end - h.offset,
            })
    }
}

/// Visits the children of a master whose whole content is `body`, which
/// starts at file position `base`.
fn children<'a>(
    ctr: &mut usize,
    file_len: u64,
    base: u64,
    body: &'a [u8],
    mut f: impl FnMut(&mut usize, &Header, &'a [u8]) -> Res<()>,
) -> Res<()> {
    let one = [FilePiece::new(base, body)];
    let sub = Src {
        file_len,
        pieces: &one,
    };
    let end = base + body.len() as u64;
    let mut pos = base;
    while pos < end {
        let h = sub.decode(ctr, pos, end)?;
        let e = sub.check(&h, end)?;
        let content = sub.content(&h, e)?;
        f(ctr, &h, content)?;
        pos = e;
    }
    Ok(())
}

// ----- values ----------------------------------------------------------

fn uint(h: &Header, body: &[u8]) -> Res<u64> {
    if body.len() > 8 {
        return Err(MatroskaError::BadLength {
            id: h.id,
            offset: h.offset,
            length: body.len() as u64,
        });
    }
    Ok(body.iter().fold(0u64, |a, b| (a << 8) | u64::from(*b)))
}

/// A whole number that has an RFC default.
fn or_default(h: &Header, body: &[u8], default: u64) -> Res<OrDefault> {
    if body.is_empty() {
        return Ok(OrDefault {
            value: default,
            stored: false,
        });
    }
    Ok(OrDefault {
        value: uint(h, body)?,
        stored: true,
    })
}

fn text(body: &[u8], ascii: bool) -> MkvText {
    let cut = body.iter().position(|b| *b == 0).unwrap_or(body.len());
    let t = &body[..cut];
    if t.len() > MAX_TEXT_BYTES || (ascii && t.iter().any(|b| !(0x20..=0x7E).contains(b))) {
        return MkvText::Unreadable { bytes: t.len() };
    }
    match std::str::from_utf8(t) {
        Ok(s) => MkvText::Text(s.to_string()),
        Err(_) => MkvText::Unreadable { bytes: t.len() },
    }
}

// ----- the EBML header -------------------------------------------------

fn parse_ebml(ctr: &mut usize, file_len: u64, base: u64, body: &[u8]) -> Res<(DocType, u64, u64)> {
    let mut read_version: Option<u64> = None;
    let mut doc_type: Option<&[u8]> = None;
    let mut dt_version: Option<u64> = None;
    let mut dt_read: Option<u64> = None;
    children(ctr, file_len, base, body, |_, h, b| {
        match h.id {
            0x42F7 if read_version.is_none() => read_version = Some(or_default(h, b, 1)?.value),
            0x4282 if doc_type.is_none() => doc_type = Some(b),
            0x4287 if dt_version.is_none() => dt_version = Some(or_default(h, b, 1)?.value),
            0x4285 if dt_read.is_none() => dt_read = Some(or_default(h, b, 1)?.value),
            _ => {}
        }
        Ok(())
    })?;
    let read_version = read_version.unwrap_or(1);
    if read_version > 1 {
        return Err(MatroskaError::UnsupportedVersion {
            element: "EBMLReadVersion",
            found: read_version,
            max: 1,
        });
    }
    let Some(raw) = doc_type else {
        return Err(MatroskaError::MissingElement("DocType"));
    };
    let doc = match text(raw, true) {
        MkvText::Text(s) if s == "matroska" => DocType::Matroska,
        MkvText::Text(s) if s == "webm" => DocType::WebM,
        MkvText::Text(s) => return Err(MatroskaError::UnsupportedDocType { found: s }),
        MkvText::Unreadable { .. } => {
            let cut = raw.iter().position(|b| *b == 0).unwrap_or(raw.len());
            let found = raw[..cut]
                .iter()
                .take(64)
                .map(|b| {
                    if (0x20..=0x7E).contains(b) {
                        char::from(*b)
                    } else {
                        '?'
                    }
                })
                .collect();
            return Err(MatroskaError::UnsupportedDocType { found });
        }
    };
    let dt_read = dt_read.unwrap_or(1);
    if dt_read > 4 {
        return Err(MatroskaError::UnsupportedVersion {
            element: "DocTypeReadVersion",
            found: dt_read,
            max: 4,
        });
    }
    Ok((doc, dt_version.unwrap_or(1), dt_read))
}

// ----- finding the track list -----------------------------------------

fn find_tracks(
    src: &Src<'_, '_>,
    ctr: &mut usize,
    seg_start: u64,
    seg_end: u64,
    seg_size_known: bool,
) -> Res<Vec<MkvTrackFacts>> {
    let file_len = src.file_len;
    let mut pos = seg_start;
    let mut seek: Option<u64> = None;
    let mut need: Option<(u64, u64)> = None;
    // An unknown-size Segment has no stated end to be exceeded.
    let parent_end = if seg_size_known { seg_end } else { u64::MAX };
    loop {
        let limit_end = seg_end.min(file_len);
        if pos >= limit_end {
            break;
        }
        let h = match src.decode(ctr, pos, parent_end) {
            Ok(h) => h,
            Err(MatroskaError::MoreNeeded { from, at_least }) => {
                need = Some((from, at_least));
                break;
            }
            Err(e) => return Err(e),
        };
        match h.id {
            ID_CLUSTER => break,
            ID_EBML | ID_SEGMENT if !seg_size_known => break,
            ID_TRACKS => {
                let end = src.check(&h, parent_end)?;
                let body = src.content(&h, end)?;
                return parse_tracks(ctr, file_len, h.content_start(), body);
            }
            ID_SEEK_HEAD => {
                let end = src.check(&h, parent_end)?;
                if seek.is_none() {
                    match src.content(&h, end) {
                        Ok(body) => seek = parse_seek_head(ctr, file_len, h.content_start(), body)?,
                        Err(MatroskaError::MoreNeeded { from, at_least }) => {
                            need = Some((from, at_least));
                            break;
                        }
                        Err(e) => return Err(e),
                    }
                }
                pos = end;
            }
            _ => pos = src.check(&h, parent_end)?,
        }
    }
    if let Some(rel) = seek {
        let target = seg_start.saturating_add(rel);
        if target >= seg_end {
            return Err(MatroskaError::BadSeek { offset: target });
        }
        if target >= file_len {
            return Err(MatroskaError::Truncated { offset: target });
        }
        let bad = MatroskaError::BadSeek { offset: target };
        let h = match src.decode(ctr, target, parent_end) {
            Err(
                MatroskaError::BadElementId { .. }
                | MatroskaError::BadElementSize { .. }
                | MatroskaError::UnknownSize { .. }
                | MatroskaError::ElementExceedsParent { .. },
            ) => return Err(bad),
            other => other?,
        };
        if h.id != ID_TRACKS {
            return Err(bad);
        }
        let end = match src.check(&h, parent_end) {
            Err(MatroskaError::ElementExceedsParent { .. }) => return Err(bad),
            other => other?,
        };
        let body = src.content(&h, end)?;
        return parse_tracks(ctr, file_len, h.content_start(), body);
    }
    match need {
        Some((from, at_least)) => Err(MatroskaError::MoreNeeded { from, at_least }),
        None => Err(MatroskaError::MissingElement("Tracks")),
    }
}

/// The first `Seek` entry for `Tracks`. Any fault inside the `SeekHead` ends
/// its reading (not the file's), except a limit.
fn parse_seek_head(ctr: &mut usize, file_len: u64, base: u64, body: &[u8]) -> Res<Option<u64>> {
    let mut found: Option<u64> = None;
    let r = children(ctr, file_len, base, body, |ctr, h, b| {
        if h.id != 0x4DBB {
            return Ok(());
        }
        let mut id: Option<&[u8]> = None;
        let mut position: Option<u64> = None;
        children(ctr, file_len, h.content_start(), b, |_, h2, b2| {
            match h2.id {
                0x53AB if id.is_none() => id = Some(b2),
                0x53AC if position.is_none() => position = Some(uint(h2, b2)?),
                _ => {}
            }
            Ok(())
        })?;
        if let (Some([0x16, 0x54, 0xAE, 0x6B]), Some(p)) = (id, position) {
            found = Some(p);
            // Stop reading: the first entry for Tracks counts.
            return Err(MatroskaError::MissingElement("done"));
        }
        Ok(())
    });
    match r {
        Ok(()) | Err(MatroskaError::MissingElement("done")) => Ok(found),
        Err(e @ MatroskaError::LimitExceeded { .. }) => Err(e),
        Err(_) => Ok(found),
    }
}

// ----- the track list --------------------------------------------------

fn parse_tracks(ctr: &mut usize, file_len: u64, base: u64, body: &[u8]) -> Res<Vec<MkvTrackFacts>> {
    let mut out: Vec<MkvTrackFacts> = Vec::new();
    children(ctr, file_len, base, body, |ctr, h, b| {
        if h.id != 0xAE {
            return Ok(());
        }
        if out.len() >= MAX_TRACK_ENTRIES {
            return Err(MatroskaError::LimitExceeded {
                what: "track entries",
                max: MAX_TRACK_ENTRIES,
            });
        }
        let entry = out.len() + 1;
        out.push(parse_entry(ctr, file_len, entry, h.content_start(), b)?);
        Ok(())
    })?;
    Ok(out)
}

fn push_deprecated(
    list: &mut Vec<DeprecatedElement>,
    name: &'static str,
    value: DeprecatedValue,
) -> Res<()> {
    if list.len() >= MAX_DEPRECATED {
        return Err(MatroskaError::LimitExceeded {
            what: "withdrawn elements",
            max: MAX_DEPRECATED,
        });
    }
    list.push(DeprecatedElement { name, value });
    Ok(())
}

/// The withdrawn elements of `TrackEntry` and `Video`: (number, name, is a
/// whole number).
const WITHDRAWN_ENTRY: [(u32, &str, bool); 13] = [
    (0x6DE7, "MinCache", true),
    (0x6DF8, "MaxCache", true),
    (0xAA, "CodecDecodeAll", true),
    (0x6FAB, "TrackOverlay", true),
    (0xC0, "TrickTrackUID", true),
    (0xC6, "TrickTrackFlag", true),
    (0xC7, "TrickMasterTrackUID", true),
    (0x537F, "TrackOffset", false),
    (0x3A_9697, "CodecSettings", false),
    (0x3B_4040, "CodecInfoURL", false),
    (0x26_B240, "CodecDownloadURL", false),
    (0xC1, "TrickTrackSegmentUID", false),
    (0xC4, "TrickMasterTrackSegmentUID", false),
];
const WITHDRAWN_VIDEO: [(u32, &str, bool); 4] = [
    (0x53B9, "OldStereoMode", true),
    (0x54B3, "AspectRatioType", true),
    (0x2F_B523, "GammaValue", false),
    (0x23_83E3, "FrameRate", false),
];

fn withdrawn(
    table: &[(u32, &'static str, bool)],
    seen: &mut Vec<u32>,
    list: &mut Vec<DeprecatedElement>,
    h: &Header,
    b: &[u8],
) -> Res<bool> {
    let Some(&(_, name, number)) = table.iter().find(|(id, _, _)| *id == h.id) else {
        return Ok(false);
    };
    if seen.contains(&h.id) {
        return Ok(true);
    }
    seen.push(h.id);
    let value = if number && b.len() <= 8 {
        DeprecatedValue::Number(uint(h, b)?)
    } else {
        DeprecatedValue::Bytes { length: b.len() }
    };
    push_deprecated(list, name, value)?;
    Ok(true)
}

fn parse_entry(
    ctr: &mut usize,
    file_len: u64,
    entry: usize,
    base: u64,
    body: &[u8],
) -> Res<MkvTrackFacts> {
    let mut number = None;
    let mut uid = None;
    let mut ttype = None;
    let mut enabled = None;
    let mut default = None;
    let mut forced = None;
    let (mut hi, mut vi, mut td, mut orig, mut comm) = (None, None, None, None, None);
    let mut name = None;
    let mut language = None;
    let mut bcp = None;
    let mut codec = None;
    let mut video: Option<MkvVideoFacts> = None;
    let mut operation: Option<TrackOperation> = None;
    let mut deprecated: Vec<DeprecatedElement> = Vec::new();
    let mut seen: Vec<u32> = Vec::new();
    children(ctr, file_len, base, body, |ctr, h, b| {
        match h.id {
            0xD7 if number.is_none() => number = Some(uint(h, b)?),
            0x73C5 if uid.is_none() => uid = Some(uint(h, b)?),
            0x83 if ttype.is_none() => ttype = Some(uint(h, b)?),
            0xB9 if enabled.is_none() => enabled = Some(or_default(h, b, 1)?),
            0x88 if default.is_none() => default = Some(or_default(h, b, 1)?),
            0x55AA if forced.is_none() => forced = Some(or_default(h, b, 0)?),
            0x55AB if hi.is_none() => hi = Some(uint(h, b)?),
            0x55AC if vi.is_none() => vi = Some(uint(h, b)?),
            0x55AD if td.is_none() => td = Some(uint(h, b)?),
            0x55AE if orig.is_none() => orig = Some(uint(h, b)?),
            0x55AF if comm.is_none() => comm = Some(uint(h, b)?),
            0x536E if name.is_none() => name = Some(text(b, false)),
            0x22B59C if language.is_none() => {
                language = Some(if b.is_empty() {
                    None
                } else {
                    Some(text(b, true))
                })
            }
            0x22B59D if bcp.is_none() => bcp = Some(text(b, true)),
            0x86 if codec.is_none() => codec = Some(text(b, true)),
            0xE0 if video.is_none() => {
                video = Some(parse_video(
                    ctr,
                    file_len,
                    h.content_start(),
                    b,
                    &mut deprecated,
                )?)
            }
            0xE2 if operation.is_none() => {
                operation = Some(parse_operation(ctr, file_len, h.content_start(), b)?)
            }
            _ => {
                withdrawn(&WITHDRAWN_ENTRY, &mut seen, &mut deprecated, h, b)?;
            }
        }
        Ok(())
    })?;
    let dflt = |v: Option<OrDefault>, d: u64| {
        v.unwrap_or(OrDefault {
            value: d,
            stored: false,
        })
    };
    Ok(MkvTrackFacts {
        entry,
        track_number: number,
        track_uid: uid,
        track_type: ttype,
        enabled: dflt(enabled, 1),
        default: dflt(default, 1),
        forced: dflt(forced, 0),
        hearing_impaired: hi,
        visual_impaired: vi,
        text_descriptions: td,
        original: orig,
        commentary: comm,
        name,
        language: language.flatten(),
        language_bcp47: bcp,
        codec_id: codec,
        video,
        operation,
        deprecated,
    })
}

fn parse_video(
    ctr: &mut usize,
    file_len: u64,
    base: u64,
    body: &[u8],
    deprecated: &mut Vec<DeprecatedElement>,
) -> Res<MkvVideoFacts> {
    let mut pw = None;
    let mut ph = None;
    let (mut ct, mut cb, mut cl, mut cr) = (None, None, None, None);
    let (mut dw, mut dh) = (None, None);
    let mut unit = None;
    let (mut inter, mut field, mut stereo, mut alpha) = (None, None, None, None);
    let mut projection = false;
    let mut seen: Vec<u32> = Vec::new();
    children(ctr, file_len, base, body, |_, h, b| {
        match h.id {
            0xB0 if pw.is_none() => pw = Some(uint(h, b)?),
            0xBA if ph.is_none() => ph = Some(uint(h, b)?),
            0x54BB if ct.is_none() => ct = Some(or_default(h, b, 0)?),
            0x54AA if cb.is_none() => cb = Some(or_default(h, b, 0)?),
            0x54CC if cl.is_none() => cl = Some(or_default(h, b, 0)?),
            0x54DD if cr.is_none() => cr = Some(or_default(h, b, 0)?),
            0x54B0 if dw.is_none() => {
                dw = Some(if b.is_empty() {
                    None
                } else {
                    Some(uint(h, b)?)
                })
            }
            0x54BA if dh.is_none() => {
                dh = Some(if b.is_empty() {
                    None
                } else {
                    Some(uint(h, b)?)
                })
            }
            0x54B2 if unit.is_none() => unit = Some(or_default(h, b, 0)?),
            0x9A if inter.is_none() => inter = Some(or_default(h, b, 0)?),
            0x9D if field.is_none() => field = Some(or_default(h, b, 2)?),
            0x53B8 if stereo.is_none() => stereo = Some(or_default(h, b, 0)?),
            0x53C0 if alpha.is_none() => alpha = Some(or_default(h, b, 0)?),
            0x7670 => projection = true,
            _ => {
                withdrawn(&WITHDRAWN_VIDEO, &mut seen, deprecated, h, b)?;
            }
        }
        Ok(())
    })?;
    let dflt = |v: Option<OrDefault>, d: u64| {
        v.unwrap_or(OrDefault {
            value: d,
            stored: false,
        })
    };
    Ok(MkvVideoFacts {
        pixel_width: pw,
        pixel_height: ph,
        crop_top: dflt(ct, 0),
        crop_bottom: dflt(cb, 0),
        crop_left: dflt(cl, 0),
        crop_right: dflt(cr, 0),
        display_width: dw.flatten(),
        display_height: dh.flatten(),
        display_unit: dflt(unit, 0),
        interlaced: dflt(inter, 0),
        field_order: dflt(field, 2),
        stereo_mode: dflt(stereo, 0),
        alpha_mode: dflt(alpha, 0),
        has_projection: projection,
    })
}

fn parse_operation(ctr: &mut usize, file_len: u64, base: u64, body: &[u8]) -> Res<TrackOperation> {
    let mut planes: Option<Vec<TrackPlane>> = None;
    let mut joins: Option<Vec<u64>> = None;
    children(ctr, file_len, base, body, |ctr, h, b| {
        match h.id {
            0xE3 if planes.is_none() => {
                let mut list: Vec<TrackPlane> = Vec::new();
                children(ctr, file_len, h.content_start(), b, |ctr, h2, b2| {
                    if h2.id != 0xE4 {
                        return Ok(());
                    }
                    if list.len() >= MAX_PLANES {
                        return Err(MatroskaError::LimitExceeded {
                            what: "track planes",
                            max: MAX_PLANES,
                        });
                    }
                    let (mut uid, mut kind) = (None, None);
                    children(ctr, file_len, h2.content_start(), b2, |_, h3, b3| {
                        match h3.id {
                            0xE5 if uid.is_none() => uid = Some(uint(h3, b3)?),
                            0xE6 if kind.is_none() => kind = Some(uint(h3, b3)?),
                            _ => {}
                        }
                        Ok(())
                    })?;
                    list.push(TrackPlane {
                        uid,
                        plane_type: kind,
                    });
                    Ok(())
                })?;
                planes = Some(list);
            }
            0xE9 if joins.is_none() => {
                let mut list: Vec<u64> = Vec::new();
                children(ctr, file_len, h.content_start(), b, |_, h2, b2| {
                    if h2.id != 0xED {
                        return Ok(());
                    }
                    if list.len() >= MAX_JOINED_TRACKS {
                        return Err(MatroskaError::LimitExceeded {
                            what: "joined tracks",
                            max: MAX_JOINED_TRACKS,
                        });
                    }
                    list.push(uint(h2, b2)?);
                    Ok(())
                })?;
                joins = Some(list);
            }
            _ => {}
        }
        Ok(())
    })?;
    Ok(TrackOperation {
        combine_planes: planes,
        join_blocks: joins,
    })
}
