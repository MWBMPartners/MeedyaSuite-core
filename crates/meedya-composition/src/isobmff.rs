// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.

//! A **read-only** reader of the layout facts in an MP4 or MOV file (ISO base
//! media file format), for issue #161, slice 2. Feature `isobmff`.
//!
//! Input is bytes (`&[u8]`) only: no files. For each **video** track
//! (handler `vide`) it reports the track header (`tkhd`), the edit list
//! (`elst`) with the media timescale (`mdhd`), and the track references
//! (`tref`); for the movie it reports the brand (`ftyp`) and the movie header
//! (`mvhd`) with its matrix. Every number is kept **exactly as stored**; the
//! reader never "tidies" a value and never decides picture-in-picture from a
//! matrix (that is slice 3, and even there a rotated phone video is not
//! picture-in-picture).
//!
//! **Flag `0x8` of `tkhd`** (QuickTime: "in poster"; ISO 14496-12: said from
//! memory to mean "size is an aspect ratio") is **not interpreted**. The ISO
//! text is paid and was not available, so this is NOT CONFIRMED (issue #164).
//! The raw flags are returned untouched.
//!
//! **Hostile input.** The reader never panics: every read is bounds-checked,
//! box sizes of 0 (to the end) and 1 (64-bit size) are handled, a size beyond
//! the buffer is refused, and the number of boxes, tracks and list entries is
//! limited (the public constants below). Only the boxes that matter are
//! entered (`moov`, `trak`, `mdia`, `edts`, `tref`), each only from its proper
//! parent (`mvex` is only noticed, not entered); every other box is skipped by its size, so work grows in line with
//! the input. Where something is unusual but harmless (a duplicate track
//! number) it is **reported**, not refused.
//!
//! **Whole input needed.** Because a box that claims more bytes than the
//! buffer holds is refused, the buffer must hold the whole box structure,
//! including the media data box. A file cut short is refused with a typed
//! error.
//!
//! For each video track the first and the last picture's start are worked out
//! from the `stts` and `ctts` runs ([`PictureTimes`]); this never refuses a file
//! and does not read any sample.
//!
//! Where only the first copy is meaningful (`ftyp`, `moov`, and within a
//! track `tkhd`, `mdhd`, `hdlr`, `elst`), a second copy is ignored.

use crate::native::Mp4TrackHeader;
use crate::rational::{Rational, RationalError};
use std::fmt;

/// Deepest box nesting entered. The real structure (`moov/trak/mdia`) is
/// three deep; this is a defensive ceiling.
pub const MAX_NESTING_DEPTH: usize = 8;
/// Most boxes (of any kind, at any level) looked at in one input.
pub const MAX_BOXES: usize = 1_000_000;
/// Most `trak` boxes of any kind read in one movie.
pub const MAX_TRACKS: usize = 256;
/// Most entries read from one edit list.
pub const MAX_EDIT_ENTRIES: usize = 4096;
/// Most reference types (children of `tref`) read per track.
pub const MAX_REFERENCE_TYPES: usize = 64;
/// Most track numbers read from one reference type.
pub const MAX_REFERENCED_IDS: usize = 4096;
/// Most compatible brands read from `ftyp`.
pub const MAX_COMPATIBLE_BRANDS: usize = 1024;

/// A four-character box or brand code, kept as the four bytes stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct FourCc(pub [u8; 4]);

impl fmt::Display for FourCc {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for b in self.0 {
            let c = if (0x20..0x7F).contains(&b) {
                char::from(b)
            } else {
                '?'
            };
            write!(f, "{c}")?;
        }
        Ok(())
    }
}

/// Why a file was refused. Each has a stable [`IsobmffError::code`].
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum IsobmffError {
    /// The input ends inside a box header or a box's own fields.
    #[error("the input is cut short at byte {offset}")]
    Truncated {
        /// Byte position where more was needed.
        offset: u64,
    },
    /// A box claims a size smaller than its own header.
    #[error("the box at byte {offset} claims a size ({size}) smaller than its header")]
    BadBoxSize {
        /// Byte position of the box.
        offset: u64,
        /// The claimed size.
        size: u64,
    },
    /// A box claims more bytes than the input holds.
    #[error("the box at byte {offset} claims {size} bytes but the input holds fewer")]
    BoxExceedsInput {
        /// Byte position of the box.
        offset: u64,
        /// The claimed size.
        size: u64,
    },
    /// Boxes nested deeper than [`MAX_NESTING_DEPTH`].
    #[error("boxes are nested deeper than {max}")]
    TooDeep {
        /// The ceiling.
        max: usize,
    },
    /// A count limit was passed.
    #[error("too many {what} (the limit is {max})")]
    LimitExceeded {
        /// What was counted.
        what: &'static str,
        /// The limit.
        max: usize,
    },
    /// A box that is needed was not found.
    #[error("no `{0}` box was found")]
    MissingBox(&'static str),
    /// A box version this reader does not know (it reads 0 and 1).
    #[error("the `{kind}` box has unsupported version {version}")]
    UnsupportedVersion {
        /// The box.
        kind: FourCc,
        /// The version found.
        version: u8,
    },
    /// A box is too short for its own fields, or its parts do not fit.
    #[error("the `{kind}` box is malformed")]
    Malformed {
        /// The box.
        kind: FourCc,
    },
}

impl IsobmffError {
    /// A stable code for this kind of fault.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Truncated { .. } => "truncated",
            Self::BadBoxSize { .. } => "bad_box_size",
            Self::BoxExceedsInput { .. } => "box_exceeds_input",
            Self::TooDeep { .. } => "too_deep",
            Self::LimitExceeded { .. } => "limit_exceeded",
            Self::MissingBox(_) => "missing_box",
            Self::UnsupportedVersion { .. } => "unsupported_version",
            Self::Malformed { .. } => "malformed",
        }
    }
}

/// The file type box (`ftyp`).
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Brand {
    /// Major brand (`qt  ` for QuickTime MOV; `isom`, `mp42` and so on for MP4).
    pub major: FourCc,
    /// Minor version, as stored.
    pub minor_version: u32,
    /// Compatible brands, in order.
    pub compatible: Vec<FourCc>,
}

impl Brand {
    /// True when the major brand is `qt  ` (QuickTime MOV).
    pub fn is_quicktime(&self) -> bool {
        self.major.0 == *b"qt  "
    }
}

/// The movie header (`mvhd`).
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct MovieHeader {
    /// Box version (0 or 1).
    pub version: u8,
    /// Ticks per second for the movie's own times.
    pub timescale: u32,
    /// The nine matrix numbers exactly as stored.
    pub matrix: [i32; 9],
}

/// One edit-list entry (`elst`), exactly as stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct EditEntry {
    /// Length of the segment, in movie-timescale ticks.
    pub segment_duration: u64,
    /// Start in the media, in media-timescale ticks; `-1` is an empty edit.
    pub media_time: i64,
    /// Whole part of the playback rate, as stored.
    pub rate_integer: i16,
    /// Fraction part of the playback rate, as stored.
    pub rate_fraction: i16,
}

/// The edit list of a track.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct EditList {
    /// Box version (0 or 1).
    pub version: u8,
    /// The entries, in order.
    pub entries: Vec<EditEntry>,
}

/// One kind of reference from a track to others (a child of `tref`).
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct TrackReference {
    /// The reference type (for example `cdsc`, `chap`).
    pub kind: FourCc,
    /// The `track_ID`s referred to, in order.
    pub track_ids: Vec<u32>,
}

/// The extended language of a track (`elng`, an ISO 14496-12 box holding
/// BCP 47 text; the Apple QuickTime File Format says it overrides the `mdhd`
/// language and that an invalid one counts as absent).
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum ExtendedLanguage {
    /// The text: the bytes after the 4 version and flag bytes, up to the first
    /// 0 byte or the end.
    Text(String),
    /// A box under 4 bytes, text over 256 bytes, or text that is not UTF-8.
    Unreadable {
        /// The size of the box's content, in bytes.
        bytes: usize,
    },
}

/// What was found for one video track.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct VideoTrackFacts {
    /// `track_ID` as stored.
    pub track_id: u32,
    /// `tkhd` version (0 or 1).
    pub tkhd_version: u8,
    /// The `tkhd` fields kept in the model, raw: 24 flag bits, `layer`,
    /// `alternate_group`, matrix and the 16.16 width and height.
    pub header: Mp4TrackHeader,
    /// Width as an exact fraction (the raw 16.16 number over 65,536).
    pub width: Rational,
    /// Height as an exact fraction (the raw 16.16 number over 65,536).
    pub height: Rational,
    /// `mdhd` timescale, when an `mdhd` was found.
    pub media_timescale: Option<u32>,
    /// `mdhd` version (0 or 1), when an `mdhd` was found.
    pub mdhd_version: Option<u8>,
    /// The media duration exactly as stored in `mdhd` (in media-timescale
    /// ticks), including a value of 0 or all ones, which are **not**
    /// interpreted here. `None` when there is no `mdhd` or the box ends
    /// before this field.
    pub media_duration: Option<u64>,
    /// The `mdhd` language exactly as stored (15 bits: three letters packed;
    /// below `0x400` a Macintosh code; `0x7FFF` unspecified; not interpreted
    /// here). `None` when there is no `mdhd` or the box ends before it.
    pub language: Option<u16>,
    /// The first `elng` directly inside `mdia`, when there is one.
    pub extended_language: Option<ExtendedLanguage>,
    /// The edit list, when there is one.
    pub edit_list: Option<EditList>,
    /// The track references, in order (empty when there is no `tref`).
    pub references: Vec<TrackReference>,
    /// When the first and the last picture start, from `stts` and `ctts`;
    /// `None` when not known (no table, an unknown version, a cut or
    /// disagreeing table, or a damaged box on the way to it).
    pub picture_times: Option<PictureTimes>,
}

/// When the first and the last picture of a track **start**, in showing
/// order, in media-timescale ticks (slice 7 fixes, issue #169). Worked out
/// from the sample tables' runs only: nothing is decoded and no list of
/// times is kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct PictureTimes {
    /// When the first picture shown starts.
    pub first: i64,
    /// When the last picture shown starts.
    pub last: i64,
}

impl PictureTimes {
    /// Builds a value (the type is `#[non_exhaustive]`).
    pub fn new(first: i64, last: i64) -> Self {
        Self { first, last }
    }
}

/// What was found for one readable track that is not video (sound,
/// subtitles, captions, text, timecode and so on).
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct OtherTrackFacts {
    /// `track_ID` as stored (may be 0 or repeated; reported, not corrected).
    pub track_id: u32,
    /// The handler (`hdlr`), when there is one.
    pub handler: Option<FourCc>,
    /// The `tkhd` fields kept in the model, raw.
    pub header: Mp4TrackHeader,
    /// The `mdhd` language exactly as stored.
    pub language: Option<u16>,
    /// The first `elng` directly inside `mdia`.
    pub extended_language: Option<ExtendedLanguage>,
    /// The track references, in order.
    pub references: Vec<TrackReference>,
}

/// What was found in the whole file.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Mp4Layout {
    /// The brand, when there is an `ftyp` (very old MOV files have none).
    pub brand: Option<Brand>,
    /// The movie header.
    pub movie: MovieHeader,
    /// The video tracks, in file order.
    pub video_tracks: Vec<VideoTrackFacts>,
    /// Every readable track that is not video, in file order.
    pub other_tracks: Vec<OtherTrackFacts>,
    /// Non-video tracks whose `tkhd` is missing or bad: counted, never refused.
    pub unreadable_other_tracks: usize,
    /// Track numbers found more than once among **all** tracks (video or
    /// not), each listed once, in the order the repeat was met. Reported,
    /// never corrected.
    pub duplicate_track_ids: Vec<u32>,
    /// Number of `trak` boxes of any kind.
    pub track_count: usize,
    /// True when an `mvex` box sits directly in `moov` (a fragmented file;
    /// the box is not entered). From memory of ISO 14496-12, NOT CONFIRMED.
    pub fragmented: bool,
}

impl Mp4Layout {
    /// Whether this file marks any track as in the movie (flag `0x2`) or
    /// preview (`0x4`). One that marks none (an Apple `avconvert`
    /// `.mp4`/`.m4v`) is read and written by flag `0x1` alone (decision
    /// D-071). A track whose header could not be read might carry a mark,
    /// so such a file counts as marking.
    pub(crate) fn marks_tracks(&self) -> bool {
        self.unreadable_other_tracks > 0
            || (self.video_tracks.iter().map(|t| t.header.flags))
                .chain(self.other_tracks.iter().map(|t| t.header.flags))
                .any(|flags| flags & 0x6 != 0)
    }
}

impl From<RationalError> for IsobmffError {
    fn from(_: RationalError) -> Self {
        // Cannot happen: the bottom number is the constant 65,536.
        Self::Malformed {
            kind: FourCc(*b"tkhd"),
        }
    }
}

/// Reads the layout facts from the bytes of an MP4 or MOV file.
///
/// # Errors
///
/// An [`IsobmffError`] when the structure is cut short, claims impossible
/// sizes, passes a limit, lacks `moov` or `mvhd`, or has a video track whose
/// `tkhd` is missing, of an unknown version or too short.
pub fn read_layout(data: &[u8]) -> Result<Mp4Layout, IsobmffError> {
    let mut walker = Walker {
        boxes_left: MAX_BOXES,
        tracks: 0,
    };
    let mut brand = None;
    let mut moov: Option<(MovieHeader, Vec<TrackRaw<'_>>, bool)> = None;
    let mut pos = 0usize;
    while let Some(b) = walker.next_box(data, &mut pos, 0)? {
        match &b.kind.0 {
            b"ftyp" if brand.is_none() => brand = Some(parse_ftyp(b.content)?),
            b"moov" if moov.is_none() => {
                moov = Some(walker.parse_moov(b.content, b.content_at, 1)?)
            }
            _ => {}
        }
    }
    let (movie, raw_tracks, fragmented) = moov.ok_or(IsobmffError::MissingBox("moov"))?;
    let track_count = raw_tracks.len();

    let mut seen = std::collections::HashSet::new();
    let mut duplicate_track_ids = Vec::new();
    let mut video_tracks = Vec::new();
    let mut other_tracks = Vec::new();
    let mut unreadable_other_tracks = 0usize;
    for raw in &raw_tracks {
        let tkhd = raw.tkhd.map(parse_tkhd);
        if let Some(Ok(t)) = &tkhd {
            if !seen.insert(t.track_id) && !duplicate_track_ids.contains(&t.track_id) {
                duplicate_track_ids.push(t.track_id);
            }
        }
        if !raw.is_video {
            match tkhd {
                Some(Ok(t)) => other_tracks.push(OtherTrackFacts {
                    track_id: t.track_id,
                    handler: raw.handler,
                    header: t.header,
                    language: raw
                        .mdhd
                        .and_then(|m| parse_mdhd(m).ok())
                        .and_then(|m| m.language),
                    extended_language: raw.elng.map(parse_elng),
                    references: raw.references.clone(),
                }),
                _ => unreadable_other_tracks += 1,
            }
            continue;
        }
        let t = tkhd.ok_or(IsobmffError::MissingBox("tkhd"))??;
        let mdhd = raw.mdhd.map(parse_mdhd).transpose()?;
        let edit_list = raw.elst.map(parse_elst).transpose()?;
        video_tracks.push(VideoTrackFacts {
            track_id: t.track_id,
            tkhd_version: t.version,
            width: Rational::new(i64::from(t.header.width), 65_536)?,
            height: Rational::new(i64::from(t.header.height), 65_536)?,
            header: t.header,
            media_timescale: mdhd.map(|m| m.timescale),
            mdhd_version: mdhd.map(|m| m.version),
            media_duration: mdhd.and_then(|m| m.duration),
            language: mdhd.and_then(|m| m.language),
            extended_language: raw.elng.map(parse_elng),
            edit_list,
            references: raw.references.clone(),
            picture_times: picture_times(raw.stts, raw.ctts),
        });
    }
    Ok(Mp4Layout {
        brand,
        movie,
        video_tracks,
        other_tracks,
        unreadable_other_tracks,
        duplicate_track_ids,
        track_count,
        fragmented,
    })
}

// ---------------------------------------------------------------- walking

struct RawBox<'a> {
    kind: FourCc,
    content: &'a [u8],
    /// Absolute byte position of `content`.
    content_at: u64,
}

/// What is gathered from one `trak` before it is interpreted.
struct TrackRaw<'a> {
    is_video: bool,
    handler: Option<FourCc>,
    tkhd: Option<&'a [u8]>,
    mdhd: Option<&'a [u8]>,
    elng: Option<&'a [u8]>,
    elst: Option<&'a [u8]>,
    stts: Option<&'a [u8]>,
    ctts: Option<&'a [u8]>,
    references: Vec<TrackReference>,
}

struct Walker {
    boxes_left: usize,
    tracks: usize,
}

fn check_depth(depth: usize) -> Result<(), IsobmffError> {
    if depth > MAX_NESTING_DEPTH {
        Err(IsobmffError::TooDeep {
            max: MAX_NESTING_DEPTH,
        })
    } else {
        Ok(())
    }
}

impl Walker {
    /// The next box in `data` from `*pos`, or `None` at the end. `base` is
    /// the absolute position of `data[0]` (for error messages only).
    fn next_box<'a>(
        &mut self,
        data: &'a [u8],
        pos: &mut usize,
        base: u64,
    ) -> Result<Option<RawBox<'a>>, IsobmffError> {
        let at = base.saturating_add(u64::try_from(*pos).unwrap_or(u64::MAX));
        let rest = data.get(*pos..).unwrap_or(&[]);
        if rest.is_empty() {
            return Ok(None);
        }
        let truncated = IsobmffError::Truncated { offset: at };
        let mut c = Cursor::new(rest);
        let size32 = c.u32().ok_or(truncated.clone())?;
        let kind = FourCc(c.take4().ok_or(truncated.clone())?);
        let (size, header): (u64, usize) = match size32 {
            0 => (u64::try_from(rest.len()).unwrap_or(u64::MAX), 8),
            1 => (c.u64().ok_or(truncated)?, 16),
            n => (u64::from(n), 8),
        };
        if size < u64::try_from(header).unwrap_or(u64::MAX) {
            return Err(IsobmffError::BadBoxSize { offset: at, size });
        }
        let size_usize = usize::try_from(size)
            .ok()
            .filter(|s| *s <= rest.len())
            .ok_or(IsobmffError::BoxExceedsInput { offset: at, size })?;
        let content = rest
            .get(header..size_usize)
            .ok_or(IsobmffError::Truncated { offset: at })?;
        self.boxes_left = self
            .boxes_left
            .checked_sub(1)
            .ok_or(IsobmffError::LimitExceeded {
                what: "boxes",
                max: MAX_BOXES,
            })?;
        *pos = pos.saturating_add(size_usize);
        Ok(Some(RawBox {
            kind,
            content,
            content_at: at.saturating_add(u64::try_from(header).unwrap_or(0)),
        }))
    }

    fn parse_moov<'a>(
        &mut self,
        data: &'a [u8],
        base: u64,
        depth: usize,
    ) -> Result<(MovieHeader, Vec<TrackRaw<'a>>, bool), IsobmffError> {
        check_depth(depth)?;
        let mut mvhd = None;
        let mut fragmented = false;
        let mut tracks = Vec::new();
        let mut pos = 0usize;
        while let Some(b) = self.next_box(data, &mut pos, base)? {
            match &b.kind.0 {
                b"mvhd" if mvhd.is_none() => mvhd = Some(parse_mvhd(b.content)?),
                b"mvex" => fragmented = true,
                b"trak" => {
                    self.tracks += 1;
                    if self.tracks > MAX_TRACKS {
                        return Err(IsobmffError::LimitExceeded {
                            what: "tracks",
                            max: MAX_TRACKS,
                        });
                    }
                    tracks.push(self.parse_trak(b.content, b.content_at, depth + 1)?);
                }
                _ => {}
            }
        }
        Ok((
            mvhd.ok_or(IsobmffError::MissingBox("mvhd"))?,
            tracks,
            fragmented,
        ))
    }

    fn parse_trak<'a>(
        &mut self,
        data: &'a [u8],
        base: u64,
        depth: usize,
    ) -> Result<TrackRaw<'a>, IsobmffError> {
        check_depth(depth)?;
        let mut t = TrackRaw {
            is_video: false,
            handler: None,
            tkhd: None,
            mdhd: None,
            elng: None,
            elst: None,
            stts: None,
            ctts: None,
            references: Vec::new(),
        };
        let mut seen_hdlr = false;
        let mut seen_minf = false;
        let mut pos = 0usize;
        while let Some(b) = self.next_box(data, &mut pos, base)? {
            match &b.kind.0 {
                b"tkhd" if t.tkhd.is_none() => t.tkhd = Some(b.content),
                b"mdia" => {
                    check_depth(depth + 1)?;
                    let mut mpos = 0usize;
                    while let Some(m) = self.next_box(b.content, &mut mpos, b.content_at)? {
                        match &m.kind.0 {
                            b"mdhd" if t.mdhd.is_none() => t.mdhd = Some(m.content),
                            b"hdlr" if !seen_hdlr => {
                                seen_hdlr = true;
                                let h = parse_hdlr(m.content)?;
                                t.is_video = h.0 == *b"vide";
                                t.handler = Some(h);
                            }
                            b"elng" if t.elng.is_none() => t.elng = Some(m.content),
                            b"minf" if !seen_minf => {
                                seen_minf = true;
                                let (stts, ctts) =
                                    sample_tables(m.content, m.content_at, depth + 2);
                                t.stts = stts;
                                t.ctts = ctts;
                            }
                            _ => {}
                        }
                    }
                }
                b"edts" => {
                    check_depth(depth + 1)?;
                    let mut epos = 0usize;
                    while let Some(e) = self.next_box(b.content, &mut epos, b.content_at)? {
                        if &e.kind.0 == b"elst" && t.elst.is_none() {
                            t.elst = Some(e.content);
                        }
                    }
                }
                b"tref" if t.references.is_empty() => {
                    check_depth(depth + 1)?;
                    let mut rpos = 0usize;
                    while let Some(r) = self.next_box(b.content, &mut rpos, b.content_at)? {
                        if t.references.len() >= MAX_REFERENCE_TYPES {
                            return Err(IsobmffError::LimitExceeded {
                                what: "reference types",
                                max: MAX_REFERENCE_TYPES,
                            });
                        }
                        t.references.push(parse_reference(r.kind, r.content)?);
                    }
                }
                _ => {}
            }
        }
        Ok(t)
    }
}

/// The first `stts` and the first `ctts` inside `minf` > `stbl`. **Never
/// refuses a file**: a fault on the way (a bad size, too deep, too many
/// boxes) stops the walk and gives what was found so far, or nothing.
fn sample_tables(minf: &[u8], base: u64, depth: usize) -> (Option<&[u8]>, Option<&[u8]>) {
    if check_depth(depth + 1).is_err() {
        return (None, None);
    }
    let mut w = Walker {
        boxes_left: 4096,
        tracks: 0,
    };
    let mut pos = 0usize;
    while let Ok(Some(b)) = w.next_box(minf, &mut pos, base) {
        if &b.kind.0 == b"stbl" {
            let (mut stts, mut ctts) = (None, None);
            let mut spos = 0usize;
            loop {
                match w.next_box(b.content, &mut spos, b.content_at) {
                    Ok(Some(t)) => match &t.kind.0 {
                        b"stts" if stts.is_none() => stts = Some(t.content),
                        b"ctts" if ctts.is_none() => ctts = Some(t.content),
                        _ => {}
                    },
                    Ok(None) => break,
                    // A damaged box: the tables cannot be trusted as a pair.
                    Err(_) => return (None, None),
                }
            }
            return (stts, ctts);
        }
    }
    (None, None)
}

/// Runs of (count, value) from a `stts` or `ctts` body; `None` when the
/// version is not one this reads or the box is shorter than its entries.
fn sample_runs(body: &[u8], signed: bool, versions: u8) -> Option<Vec<(u32, i64)>> {
    let mut c = Cursor::new(body);
    let word = c.u32()?;
    let version = u8::try_from(word >> 24).ok()?;
    if version > versions {
        return None;
    }
    let n = usize::try_from(c.u32()?).ok()?;
    if c.remaining() / 8 < n {
        return None;
    }
    let mut out = Vec::with_capacity(n.min(65_536));
    for _ in 0..n {
        let count = c.u32()?;
        let v = if signed {
            i64::from(c.i32()?)
        } else {
            i64::from(c.u32()?)
        };
        out.push((count, v));
    }
    Some(out)
}

/// Works out when the first and the last picture start. The work is bounded
/// by the number of entries, never by the number of samples.
fn picture_times(stts: Option<&[u8]>, ctts: Option<&[u8]>) -> Option<PictureTimes> {
    let times = sample_runs(stts?, false, 0)?;
    let offsets = match ctts {
        Some(b) => sample_runs(b, true, 1)?,
        None => Vec::new(),
    };
    let total_t: u128 = times.iter().map(|(c, _)| u128::from(*c)).sum();
    if total_t == 0 {
        return None;
    }
    if ctts.is_some() {
        let total_o: u128 = offsets.iter().map(|(c, _)| u128::from(*c)).sum();
        if total_o != total_t {
            return None;
        }
    }
    let (mut first, mut last): (Option<i128>, Option<i128>) = (None, None);
    let mut dts: i128 = 0;
    let (mut ti, mut oi) = (0usize, 0usize);
    let mut t_left = times.first().map(|x| i128::from(x.0)).unwrap_or(0);
    let mut o_left = offsets.first().map(|x| i128::from(x.0)).unwrap_or(0);
    loop {
        while ti < times.len() && t_left == 0 {
            ti += 1;
            t_left = times.get(ti).map(|x| i128::from(x.0)).unwrap_or(0);
        }
        if ti >= times.len() {
            break;
        }
        let delta = i128::from(times[ti].1);
        let (n, offset) = if ctts.is_some() {
            while oi < offsets.len() && o_left == 0 {
                oi += 1;
                o_left = offsets.get(oi).map(|x| i128::from(x.0)).unwrap_or(0);
            }
            if oi >= offsets.len() {
                return None;
            }
            (t_left.min(o_left), i128::from(offsets[oi].1))
        } else {
            (t_left, 0)
        };
        let start = dts + offset;
        let end = start + (n - 1) * delta;
        // Times rise inside a stretch, so only its ends matter; across
        // stretches keep the least and the greatest.
        let (lo, hi) = if start <= end {
            (start, end)
        } else {
            (end, start)
        };
        first = Some(first.map_or(lo, |f| f.min(lo)));
        last = Some(last.map_or(hi, |l| l.max(hi)));
        dts += n * delta;
        t_left -= n;
        if ctts.is_some() {
            o_left -= n;
        }
    }
    Some(PictureTimes {
        first: i64::try_from(first?).ok()?,
        last: i64::try_from(last?).ok()?,
    })
}

// ----------------------------------------------------------- field readers

/// Bounds-checked big-endian reader; every read returns `None` past the end.
struct Cursor<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Cursor<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let end = self.pos.checked_add(n)?;
        let s = self.data.get(self.pos..end)?;
        self.pos = end;
        Some(s)
    }
    fn take4(&mut self) -> Option<[u8; 4]> {
        self.take(4)?.try_into().ok()
    }
    fn skip(&mut self, n: usize) -> Option<()> {
        self.take(n).map(|_| ())
    }
    fn i16(&mut self) -> Option<i16> {
        Some(i16::from_be_bytes(self.take(2)?.try_into().ok()?))
    }
    fn u32(&mut self) -> Option<u32> {
        Some(u32::from_be_bytes(self.take4()?))
    }
    fn i32(&mut self) -> Option<i32> {
        Some(i32::from_be_bytes(self.take4()?))
    }
    fn u64(&mut self) -> Option<u64> {
        Some(u64::from_be_bytes(self.take(8)?.try_into().ok()?))
    }
    fn i64(&mut self) -> Option<i64> {
        Some(i64::from_be_bytes(self.take(8)?.try_into().ok()?))
    }
    fn remaining(&self) -> usize {
        self.data.len().saturating_sub(self.pos)
    }
    fn matrix(&mut self) -> Option<[i32; 9]> {
        let mut m = [0i32; 9];
        for slot in &mut m {
            *slot = self.i32()?;
        }
        Some(m)
    }
}

fn malformed(kind: &[u8; 4]) -> IsobmffError {
    IsobmffError::Malformed {
        kind: FourCc(*kind),
    }
}

/// Reads the version byte and 24 flag bits of a full box; refuses versions
/// above 1.
fn full_box(c: &mut Cursor<'_>, kind: &[u8; 4]) -> Result<(u8, u32), IsobmffError> {
    let word = c.u32().ok_or_else(|| malformed(kind))?;
    let version = u8::try_from(word >> 24).unwrap_or(u8::MAX);
    if version > 1 {
        return Err(IsobmffError::UnsupportedVersion {
            kind: FourCc(*kind),
            version,
        });
    }
    Ok((version, word & 0x00FF_FFFF))
}

fn parse_ftyp(content: &[u8]) -> Result<Brand, IsobmffError> {
    let bad = || malformed(b"ftyp");
    let mut c = Cursor::new(content);
    let major = FourCc(c.take4().ok_or_else(bad)?);
    let minor_version = c.u32().ok_or_else(bad)?;
    let mut compatible = Vec::new();
    while c.remaining() >= 4 {
        if compatible.len() >= MAX_COMPATIBLE_BRANDS {
            return Err(IsobmffError::LimitExceeded {
                what: "compatible brands",
                max: MAX_COMPATIBLE_BRANDS,
            });
        }
        compatible.push(FourCc(c.take4().ok_or_else(bad)?));
    }
    Ok(Brand {
        major,
        minor_version,
        compatible,
    })
}

fn parse_mvhd(content: &[u8]) -> Result<MovieHeader, IsobmffError> {
    let bad = || malformed(b"mvhd");
    let mut c = Cursor::new(content);
    let (version, _flags) = full_box(&mut c, b"mvhd")?;
    // creation, modification, then timescale, then duration
    c.skip(if version == 1 { 16 } else { 8 }).ok_or_else(bad)?;
    let timescale = c.u32().ok_or_else(bad)?;
    c.skip(if version == 1 { 8 } else { 4 }).ok_or_else(bad)?;
    // rate (4), volume (2), reserved (10)
    c.skip(16).ok_or_else(bad)?;
    let matrix = c.matrix().ok_or_else(bad)?;
    Ok(MovieHeader {
        version,
        timescale,
        matrix,
    })
}

struct Tkhd {
    version: u8,
    track_id: u32,
    header: Mp4TrackHeader,
}

fn parse_tkhd(content: &[u8]) -> Result<Tkhd, IsobmffError> {
    let bad = || malformed(b"tkhd");
    let mut c = Cursor::new(content);
    let (version, flags) = full_box(&mut c, b"tkhd")?;
    c.skip(if version == 1 { 16 } else { 8 }).ok_or_else(bad)?;
    let track_id = c.u32().ok_or_else(bad)?;
    c.skip(4).ok_or_else(bad)?; // reserved
    c.skip(if version == 1 { 8 } else { 4 }).ok_or_else(bad)?; // duration
    c.skip(8).ok_or_else(bad)?; // reserved
    let layer = c.i16().ok_or_else(bad)?;
    let alternate_group = c.i16().ok_or_else(bad)?;
    c.skip(4).ok_or_else(bad)?; // volume, reserved
    let matrix = c.matrix().ok_or_else(bad)?;
    let width = c.u32().ok_or_else(bad)?;
    let height = c.u32().ok_or_else(bad)?;
    Ok(Tkhd {
        version,
        track_id,
        header: Mp4TrackHeader::new(flags, layer, alternate_group, matrix, width, height),
    })
}

#[derive(Clone, Copy)]
struct Mdhd {
    version: u8,
    timescale: u32,
    duration: Option<u64>,
    language: Option<u16>,
}

fn parse_mdhd(content: &[u8]) -> Result<Mdhd, IsobmffError> {
    let bad = || malformed(b"mdhd");
    let mut c = Cursor::new(content);
    let (version, _flags) = full_box(&mut c, b"mdhd")?;
    c.skip(if version == 1 { 16 } else { 8 }).ok_or_else(bad)?;
    let timescale = c.u32().ok_or_else(bad)?;
    // A box that ends here is still accepted (as before slice 4); the
    // duration is then simply not known.
    let duration = if version == 1 {
        c.u64()
    } else {
        c.u32().map(u64::from)
    };
    // The language follows the duration; a box that ends first has none.
    let language = duration
        .and_then(|_| c.take(2))
        .map(|b| u16::from_be_bytes([b[0], b[1]]));
    Ok(Mdhd {
        version,
        timescale,
        duration,
        language,
    })
}

/// Reads an `elng` box (see [`ExtendedLanguage`]); never fails.
fn parse_elng(content: &[u8]) -> ExtendedLanguage {
    let unreadable = ExtendedLanguage::Unreadable {
        bytes: content.len(),
    };
    let Some(rest) = content.get(4..) else {
        return unreadable;
    };
    let text = rest.split(|b| *b == 0).next().unwrap_or(&[]);
    if text.len() > 256 {
        return unreadable;
    }
    match std::str::from_utf8(text) {
        Ok(t) => ExtendedLanguage::Text(t.to_string()),
        Err(_) => unreadable,
    }
}

fn parse_hdlr(content: &[u8]) -> Result<FourCc, IsobmffError> {
    let bad = || malformed(b"hdlr");
    let mut c = Cursor::new(content);
    // hdlr has no versions to refuse: read version/flags and pre_defined raw.
    c.skip(8).ok_or_else(bad)?;
    Ok(FourCc(c.take4().ok_or_else(bad)?))
}

fn parse_elst(content: &[u8]) -> Result<EditList, IsobmffError> {
    let bad = || malformed(b"elst");
    let mut c = Cursor::new(content);
    let (version, _flags) = full_box(&mut c, b"elst")?;
    let count = usize::try_from(c.u32().ok_or_else(bad)?).map_err(|_| bad())?;
    if count > MAX_EDIT_ENTRIES {
        return Err(IsobmffError::LimitExceeded {
            what: "edit list entries",
            max: MAX_EDIT_ENTRIES,
        });
    }
    let entry_len = if version == 1 { 20 } else { 12 };
    if count.checked_mul(entry_len).ok_or_else(bad)? > c.remaining() {
        return Err(bad());
    }
    let mut entries = Vec::with_capacity(count);
    for _ in 0..count {
        let (segment_duration, media_time) = if version == 1 {
            (c.u64().ok_or_else(bad)?, c.i64().ok_or_else(bad)?)
        } else {
            (
                u64::from(c.u32().ok_or_else(bad)?),
                i64::from(c.i32().ok_or_else(bad)?),
            )
        };
        entries.push(EditEntry {
            segment_duration,
            media_time,
            rate_integer: c.i16().ok_or_else(bad)?,
            rate_fraction: c.i16().ok_or_else(bad)?,
        });
    }
    Ok(EditList { version, entries })
}

fn parse_reference(kind: FourCc, content: &[u8]) -> Result<TrackReference, IsobmffError> {
    if content.len() % 4 != 0 {
        return Err(IsobmffError::Malformed { kind });
    }
    if content.len() / 4 > MAX_REFERENCED_IDS {
        return Err(IsobmffError::LimitExceeded {
            what: "referenced track numbers",
            max: MAX_REFERENCED_IDS,
        });
    }
    let mut c = Cursor::new(content);
    let mut track_ids = Vec::new();
    while c.remaining() > 0 {
        track_ids.push(c.u32().ok_or(IsobmffError::Malformed { kind })?);
    }
    Ok(TrackReference { kind, track_ids })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn depth_ceiling_is_enforced() {
        assert!(check_depth(MAX_NESTING_DEPTH).is_ok());
        assert_eq!(
            check_depth(MAX_NESTING_DEPTH + 1),
            Err(IsobmffError::TooDeep {
                max: MAX_NESTING_DEPTH
            })
        );
    }

    #[test]
    fn cursor_never_reads_past_the_end() {
        let mut c = Cursor::new(&[1, 2, 3]);
        assert_eq!(c.i16(), Some(0x0102));
        assert_eq!(c.i16(), None);
        assert_eq!(c.skip(1), Some(()));
        assert_eq!(c.skip(1), None);
        assert_eq!(c.take(usize::MAX), None);
    }

    #[test]
    fn fourcc_display_hides_odd_bytes() {
        assert_eq!(FourCc(*b"qt  ").to_string(), "qt  ");
        assert_eq!(FourCc([0, b'a', 0xFF, b'b']).to_string(), "?a?b");
    }
}

#[cfg(test)]
mod picture_time_tests {
    use super::*;

    fn table(version: u8, pairs: &[(u32, i64)], signed: bool) -> Vec<u8> {
        let mut v = vec![version, 0, 0, 0];
        v.extend_from_slice(&(pairs.len() as u32).to_be_bytes());
        for (c, x) in pairs {
            v.extend_from_slice(&c.to_be_bytes());
            if signed {
                v.extend_from_slice(&(*x as i32).to_be_bytes());
            } else {
                v.extend_from_slice(&(*x as u32).to_be_bytes());
            }
        }
        v
    }
    fn stts(pairs: &[(u32, i64)]) -> Vec<u8> {
        table(0, pairs, false)
    }
    fn ctts(version: u8, pairs: &[(u32, i64)]) -> Vec<u8> {
        table(version, pairs, true)
    }
    fn times(s: &[u8], c: Option<&[u8]>) -> Option<(i64, i64)> {
        picture_times(Some(s), c).map(|t| (t.first, t.last))
    }

    #[test]
    fn without_ctts_the_first_is_zero_and_the_last_the_last_sample() {
        assert_eq!(times(&stts(&[(10, 512)]), None), Some((0, 9 * 512)));
        assert_eq!(times(&stts(&[(2, 100), (3, 50)]), None), Some((0, 300)));
    }

    #[test]
    fn a_negative_offset_in_version_1_and_a_later_smallest_time() {
        // Version 1 with a negative first offset.
        let c = ctts(1, &[(1, -512), (3, 1024)]);
        assert_eq!(
            times(&stts(&[(4, 512)]), Some(&c)),
            Some((-512, 1536 + 1024))
        );
        // The smallest time is not in the first sample (B-frames).
        let c = ctts(0, &[(1, 1024), (1, 2048), (1, 0), (1, 1536)]);
        assert_eq!(times(&stts(&[(4, 512)]), Some(&c)), Some((1024, 3072)));
    }

    #[test]
    fn runs_that_split_differently_give_the_same_answer() {
        let one = times(&stts(&[(6, 100)]), Some(&ctts(0, &[(6, 40)])));
        let two = times(
            &stts(&[(2, 100), (4, 100)]),
            Some(&ctts(0, &[(3, 40), (3, 40)])),
        );
        assert_eq!(one, two);
        assert_eq!(one, Some((40, 540)));
    }

    #[test]
    fn a_huge_count_is_worked_out_at_once() {
        let t = times(&stts(&[(u32::MAX, 1)]), None);
        assert_eq!(t, Some((0, i64::from(u32::MAX) - 1)));
    }

    #[test]
    fn tables_that_cannot_be_trusted_give_nothing() {
        // Totals that differ.
        assert_eq!(times(&stts(&[(4, 10)]), Some(&ctts(0, &[(3, 0)]))), None);
        // An unknown version.
        let mut bad = stts(&[(1, 10)]);
        bad[0] = 1;
        assert_eq!(times(&bad, None), None);
        assert_eq!(times(&stts(&[(1, 10)]), Some(&ctts(2, &[(1, 0)]))), None);
        // No samples.
        assert_eq!(times(&stts(&[]), None), None);
        assert_eq!(times(&stts(&[(0, 10)]), None), None);
        // A cut table.
        let mut cut = stts(&[(1, 10), (1, 10)]);
        cut.truncate(cut.len() - 4);
        assert_eq!(times(&cut, None), None);
        // No stts at all.
        assert_eq!(picture_times(None, None), None);
    }

    #[test]
    fn a_damaged_minf_never_refuses_the_file() {
        // A minf whose first box claims more than it has: nothing found.
        let mut minf = vec![0, 0, 0, 200];
        minf.extend_from_slice(b"stbl");
        minf.extend_from_slice(&[0; 8]);
        assert_eq!(sample_tables(&minf, 0, 3), (None, None));
        assert_eq!(sample_tables(&[], 0, 3), (None, None));
        assert_eq!(sample_tables(&[1, 2, 3], 0, 3), (None, None));
        // A damaged box after `stts` and before `ctts`: nothing, never a pair
        // with `ctts` missing.
        let mut stbl = Vec::new();
        let body = stts(&[(1, 10)]);
        stbl.extend_from_slice(&(8 + body.len() as u32).to_be_bytes());
        stbl.extend_from_slice(b"stts");
        stbl.extend_from_slice(&body);
        stbl.extend_from_slice(&[0, 0, 0, 200]);
        stbl.extend_from_slice(b"junk");
        let mut minf = Vec::new();
        minf.extend_from_slice(&(8 + stbl.len() as u32).to_be_bytes());
        minf.extend_from_slice(b"stbl");
        minf.extend_from_slice(&stbl);
        assert_eq!(sample_tables(&minf, 0, 3), (None, None));
    }
}
