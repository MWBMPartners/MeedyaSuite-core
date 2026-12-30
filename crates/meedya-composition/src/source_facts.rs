// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.

//! Facts about the file a layout document came from (issue #161, slice 7).
//!
//! The planner needs a few things the model does not hold: codecs, colour
//! range, 3D marks, where each track's media ends, and which tracks the
//! reader could not put in the document. A reader fills what it knows;
//! **`None`, or no [`TrackFacts`] for a track, means "not known"**, and the
//! plan says so. An app with a fuller reader may fill in the gaps.
//!
//! [`SourceFacts::from_mp4`] and (with feature `matroska`)
//! [`SourceFacts::from_matroska`] build the facts from what the slice 2 to 6
//! readers produced.

use crate::capability::{Codec, Container};
use crate::id::TrackId;
use crate::isobmff::{Mp4Layout, VideoTrackFacts};
use crate::model::VideoPresentation;
use crate::mp4_links::LinkedTranslation;
use crate::rational::Rational;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Colour range of a picture track.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Hdr {
    /// Standard dynamic range.
    Sdr,
    /// HDR with one set of values for the whole film.
    Static,
    /// HDR with values that change scene by scene.
    Dynamic,
}

/// Facts about one track. Every field is optional: `None` is "not known".
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct TrackFacts {
    /// The track (a video or companion track of the document).
    pub track: TrackId,
    /// Its codec.
    pub codec: Option<Codec>,
    /// Its colour range.
    pub hdr: Option<Hdr>,
    /// MV-HEVC: both eyes in this one track.
    pub eyes_in_stream: Option<bool>,
    /// Where its media ends, in seconds of media time.
    pub media_end: Option<Rational>,
    /// The ticks per second of its media.
    pub media_timescale: Option<u32>,
    /// When its first picture starts, in seconds of media time (the start of
    /// that picture, not of the media). `None`: not known.
    pub first_picture: Option<Rational>,
    /// When its last picture starts, in seconds of media time. `None`: not
    /// known. Set with `first_picture` or not at all.
    pub last_picture: Option<Rational>,
}

impl TrackFacts {
    /// Facts for a track, none of them known.
    pub fn new(track: TrackId) -> Self {
        Self {
            track,
            codec: None,
            hdr: None,
            eyes_in_stream: None,
            media_end: None,
            media_timescale: None,
            first_picture: None,
            last_picture: None,
        }
    }
}

/// How a track holds 3D.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum ThreeDKind {
    /// Both eyes in one picture; `mode` is the stored `StereoMode`.
    Packed {
        /// The stored number.
        mode: u64,
    },
    /// One track per eye or plane.
    Planes {
        /// The tracks found, in stored order.
        tracks: Vec<TrackId>,
        /// How many named a track that could not be found.
        missing: usize,
    },
}

/// A track that says something about 3D.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct ThreeD {
    /// The track holding the mark (for planes: the one holding the list).
    pub track: TrackId,
    /// What it says.
    pub kind: ThreeDKind,
}

impl ThreeD {
    /// A 3D mark.
    pub fn new(track: TrackId, kind: ThreeDKind) -> Self {
        Self { track, kind }
    }
}

/// A track made of the same track in several parts.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct JoinedParts {
    /// The track holding the list.
    pub track: TrackId,
    /// The parts found, in stored order.
    pub parts: Vec<TrackId>,
    /// How many named a track that could not be found.
    pub missing: usize,
}

impl JoinedParts {
    /// A joined track.
    pub fn new(track: TrackId, parts: Vec<TrackId>, missing: usize) -> Self {
        Self {
            track,
            parts,
            missing,
        }
    }
}

/// A part of the file the reader did not examine. The plan repeats each as a
/// warning, so "nothing was found" is never read as "nothing is there".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum NotExamined {
    /// Codecs.
    Codecs,
    /// Colour and HDR.
    ColourAndHdr,
    /// 3D marks.
    ThreeDMarks,
    /// Track titles.
    Titles,
    /// Chapters.
    Chapters,
    /// File-level tags.
    FileTags,
    /// Attachments.
    Attachments,
    /// Timing of the pictures.
    VideoTiming,
    /// Timing of the sound and subtitle tracks.
    SoundAndSubtitleTiming,
}

/// What a reader found and could **not** turn into the document. Each is an
/// item of the plan, so "the reader understood nothing here" is never read as
/// "nothing is here".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum NotReadKind {
    /// A track's timing could not be translated.
    Timing,
    /// An edit list ends in a gap that was not kept.
    TrailingGap,
    /// A track reference that made no link.
    Reference,
    /// A track reference to a track that is not there.
    DeadReference,
    /// An alternate-group number shared by tracks of different kinds.
    SharedNumber,
    /// A language that could not be read.
    Language,
    /// A name that could not be read.
    Title,
    /// A 3D mark in its old meaning.
    StereoMark,
    /// Links cut short.
    Links,
    /// Notes cut short.
    Notes,
}

impl NotReadKind {
    /// A stable code.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Timing => "timing",
            Self::TrailingGap => "trailing_gap",
            Self::Reference => "reference",
            Self::DeadReference => "dead_reference",
            Self::SharedNumber => "shared_number",
            Self::Language => "language",
            Self::Title => "title",
            Self::StereoMark => "stereo_mark",
            Self::Links => "links",
            Self::Notes => "notes",
        }
    }
}

/// One thing the reader could not turn into the document.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct NotRead {
    /// The track it is about, when one.
    pub track: Option<TrackId>,
    /// The track it points to, when one is known.
    pub to: Option<TrackId>,
    /// What kind.
    pub what: NotReadKind,
    /// Short text, at most 256 bytes.
    pub detail: String,
}

impl NotRead {
    /// An entry.
    pub fn new(
        track: Option<TrackId>,
        to: Option<TrackId>,
        what: NotReadKind,
        detail: impl Into<String>,
    ) -> Self {
        Self {
            track,
            to,
            what,
            detail: detail.into(),
        }
    }
}

/// What is known about the file a document was read from.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct SourceFacts {
    /// The container it came from.
    pub container: Container,
    /// The document exactly as the reader made it. With it, an item that is
    /// unchanged can be copied as it is; without it, nothing is known to be
    /// unchanged.
    pub as_read: Option<Box<VideoPresentation>>,
    /// Facts about tracks.
    pub tracks: Vec<TrackFacts>,
    /// 3D marks.
    pub three_d: Vec<ThreeD>,
    /// Joined tracks.
    pub joined: Vec<JoinedParts>,
    /// Tracks the reader could not put in the document, each as short text.
    pub unreadable: Vec<String>,
    /// What the reader did not examine.
    pub not_examined: Vec<NotExamined>,
    /// What the reader found and could not turn into the document.
    pub not_read: Vec<NotRead>,
    /// The movie's timescale (`mvhd`), when known.
    pub movie_timescale: Option<u32>,
}

impl SourceFacts {
    /// Facts for a container, nothing known.
    pub fn new(container: Container) -> Self {
        Self {
            container,
            as_read: None,
            tracks: Vec::new(),
            three_d: Vec::new(),
            joined: Vec::new(),
            unreadable: Vec::new(),
            not_examined: Vec::new(),
            not_read: Vec::new(),
            movie_timescale: None,
        }
    }

    /// Facts from an MP4 or MOV file read by slices 2 to 5.
    ///
    /// The container is `Mov` when the brand is `qt  ` or there is none, else
    /// `Mp4`. The media end is the media duration over the media timescale,
    /// where the duration is known (not 0, not all ones, not a fragmented
    /// file). The codecs, colour, 3D marks and titles are **not examined**.
    pub fn from_mp4(read: &LinkedTranslation, layout: &Mp4Layout) -> Self {
        let container = match &layout.brand {
            Some(b) if !b.is_quicktime() => Container::Mp4,
            _ => Container::Mov,
        };
        let doc = &read.timed.translation.presentation;
        let mut tracks = Vec::new();
        let mut seen: HashMap<u32, usize> = HashMap::new();
        for t in &layout.video_tracks {
            *seen.entry(t.track_id).or_default() += 1;
        }
        for t in &layout.video_tracks {
            if seen.get(&t.track_id) != Some(&1) {
                continue;
            }
            let Ok(id) = TrackId::new(format!("track-{}", t.track_id)) else {
                continue;
            };
            if !doc.tracks.iter().any(|d| d.id == id) {
                continue;
            }
            let mut f = TrackFacts::new(id);
            f.media_timescale = t.media_timescale.filter(|s| *s != 0);
            f.media_end = media_end(t, layout.fragmented);
            if !layout.fragmented {
                if let (Some(pt), Some(ts)) = (t.picture_times, f.media_timescale) {
                    let at = |n: i64| Rational::new(n, u64::from(ts)).ok().filter(in_range);
                    if let (Some(a), Some(b)) = (at(pt.first), at(pt.last)) {
                        f.first_picture = Some(a);
                        f.last_picture = Some(b);
                    }
                }
            }
            tracks.push(f);
        }
        // Tracks the reader could not put in the document.
        let mut uses: HashMap<u32, usize> = HashMap::new();
        for t in &layout.video_tracks {
            *uses.entry(t.track_id).or_default() += 1;
        }
        for o in &layout.other_tracks {
            *uses.entry(o.track_id).or_default() += 1;
        }
        let mut unreadable = Vec::new();
        for _ in 0..layout.unreadable_other_tracks {
            unreadable.push("a track without a readable header".to_string());
        }
        for o in &layout.other_tracks {
            if o.track_id == 0 || uses.get(&o.track_id).copied().unwrap_or(0) > 1 {
                unreadable.push(format!("track {}: number 0 or used twice", o.track_id));
            }
        }
        let not_read = mp4_not_read(read, doc);
        Self {
            container,
            as_read: Some(Box::new(doc.clone())),
            tracks,
            three_d: Vec::new(),
            joined: Vec::new(),
            not_read,
            movie_timescale: Some(layout.movie.timescale).filter(|s| *s != 0),
            unreadable,
            not_examined: vec![
                NotExamined::Codecs,
                NotExamined::ColourAndHdr,
                NotExamined::ThreeDMarks,
                NotExamined::Titles,
                NotExamined::Chapters,
                NotExamined::FileTags,
                NotExamined::SoundAndSubtitleTiming,
            ],
        }
    }

    /// Facts from a Matroska or WebM file read by slice 6. The codec comes
    /// from the stored `CodecID`; 3D marks and joined parts come from the
    /// translation (a link with no track counts in `missing`).
    #[cfg(feature = "matroska")]
    pub fn from_matroska(
        read: &crate::mkv_translate::MkvTranslation,
        doc_type: crate::matroska::DocType,
    ) -> Self {
        use crate::mkv_translate::StereoKind;
        let container = match doc_type {
            crate::matroska::DocType::WebM => Container::WebM,
            crate::matroska::DocType::Matroska => Container::Matroska,
        };
        let doc = &read.presentation;
        let codec_of = |raw: &[crate::native::RawField]| {
            raw.iter()
                .find(|r| r.name == "CodecID")
                .map(|r| Codec::from_matroska_id(&r.value))
        };
        let mut tracks = Vec::new();
        for t in &doc.tracks {
            let mut f = TrackFacts::new(t.id.clone());
            f.codec = codec_of(&t.raw);
            tracks.push(f);
        }
        for t in &doc.companion_tracks {
            let mut f = TrackFacts::new(t.id.clone());
            f.codec = codec_of(&t.raw);
            tracks.push(f);
        }
        let three_d = read
            .stereo
            .iter()
            .map(|s| ThreeD {
                track: s.track.clone(),
                kind: match &s.kind {
                    StereoKind::Packed { mode } => ThreeDKind::Packed { mode: *mode },
                    StereoKind::Planes(p) => ThreeDKind::Planes {
                        tracks: p.iter().filter_map(|l| l.track.clone()).collect(),
                        missing: p.iter().filter(|l| l.track.is_none()).count(),
                    },
                },
            })
            .collect();
        let joined = read
            .joined
            .iter()
            .map(|j| JoinedParts {
                track: j.track.clone(),
                parts: j.parts.iter().filter_map(|p| p.track.clone()).collect(),
                missing: j.parts.iter().filter(|p| p.track.is_none()).count(),
            })
            .collect();
        let not_read = mkv_not_read(read);
        Self {
            container,
            as_read: Some(Box::new(doc.clone())),
            tracks,
            three_d,
            joined,
            not_read,
            movie_timescale: None,
            unreadable: Vec::new(),
            not_examined: vec![
                NotExamined::ColourAndHdr,
                NotExamined::Chapters,
                NotExamined::FileTags,
                NotExamined::Attachments,
                NotExamined::VideoTiming,
                NotExamined::SoundAndSubtitleTiming,
            ],
        }
    }
}

const MAX_DETAIL: usize = 256;

fn in_range(r: &Rational) -> bool {
    let limit = Rational::from_integer(crate::validate::MAX_TIME_SECONDS);
    *r >= Rational::from_integer(-crate::validate::MAX_TIME_SECONDS) && *r <= limit
}

/// Cuts text to `max` bytes on a character.
fn cut(text: &str, max: usize) -> String {
    let mut end = text.len().min(max);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text[..end].to_string()
}

fn track_of(n: u32) -> Option<TrackId> {
    TrackId::new(format!("track-{n}")).ok()
}

/// What slices 4 and 5 found and could not put in the document, in order:
/// the timings in file order, then the notes.
fn mp4_not_read(read: &LinkedTranslation, doc: &VideoPresentation) -> Vec<NotRead> {
    use crate::mp4_links::{LinkNote, NotLinked};
    use crate::mp4_timing::TimingWarning;
    let mut out = Vec::new();
    for t in &read.timed.timings {
        match &t.timing {
            Err(e) => out.push(NotRead::new(
                Some(t.track.clone()),
                None,
                NotReadKind::Timing,
                e.code(),
            )),
            Ok(m) => {
                if m.warnings
                    .iter()
                    .any(|w| matches!(w, TimingWarning::TrailingEmptyEdit))
                {
                    out.push(NotRead::new(
                        Some(t.track.clone()),
                        None,
                        NotReadKind::TrailingGap,
                        "trailing_empty_edit",
                    ));
                }
            }
        }
    }
    let known = |id: &TrackId| {
        doc.tracks.iter().any(|t| &t.id == id) || doc.companion_tracks.iter().any(|t| &t.id == id)
    };
    for n in &read.notes {
        match n {
            LinkNote::ReferenceNotLinked {
                track_id,
                kind,
                to,
                reason,
            } => {
                let dead = matches!(
                    reason,
                    NotLinked::MissingTrack | NotLinked::ItselfReferenced
                );
                let target = track_of(*to).filter(known);
                let detail = format!(
                    "{} {}>{} {}",
                    String::from_utf8_lossy(&kind.0),
                    track_id,
                    to,
                    reason.code()
                );
                out.push(NotRead::new(
                    track_of(*track_id),
                    if dead { None } else { target },
                    if dead {
                        NotReadKind::DeadReference
                    } else {
                        NotReadKind::Reference
                    },
                    cut(&detail, MAX_DETAIL),
                ));
            }
            LinkNote::MixedAlternateNumber { number } => out.push(NotRead::new(
                None,
                None,
                NotReadKind::SharedNumber,
                number.to_string(),
            )),
            LinkNote::ExtendedLanguageUnreadable { track_id, bytes } => out.push(NotRead::new(
                track_of(*track_id),
                None,
                NotReadKind::Language,
                format!("{} {bytes}", n.code()),
            )),
            LinkNote::LanguageNotRecognised {
                track_id, value, ..
            } => out.push(NotRead::new(
                track_of(*track_id),
                None,
                NotReadKind::Language,
                cut(&format!("{} {}", n.code(), cut(value, 200)), MAX_DETAIL),
            )),
            LinkNote::BadPackedLanguage { track_id, code } => out.push(NotRead::new(
                track_of(*track_id),
                None,
                NotReadKind::Language,
                format!("{} {code}", n.code()),
            )),
            LinkNote::MacLanguageCode { track_id, code } if *code != 0 => out.push(NotRead::new(
                track_of(*track_id),
                None,
                NotReadKind::Language,
                format!("{} {code}", n.code()),
            )),
            LinkNote::TooManyLinks { found } => out.push(NotRead::new(
                None,
                None,
                NotReadKind::Links,
                found.to_string(),
            )),
            LinkNote::NotesCut { left_out } => out.push(NotRead::new(
                None,
                None,
                NotReadKind::Notes,
                left_out.to_string(),
            )),
            _ => {}
        }
    }
    out.truncate(MAX_NOT_READ);
    out
}

/// What the Matroska reader could not turn into the document. The other
/// notes are kept as raw fields, or are already in `missing` or `unreadable`.
#[cfg(feature = "matroska")]
fn mkv_not_read(read: &crate::mkv_translate::MkvTranslation) -> Vec<NotRead> {
    use crate::mkv_translate::MkvNote;
    let mut out = Vec::new();
    for n in &read.notes {
        let (what, entry, text) = match n {
            MkvNote::LanguageUnreadable { entry, bytes, .. } => {
                (NotReadKind::Language, Some(*entry), format!("{bytes}"))
            }
            MkvNote::LanguageNotRecognised { entry, value, .. } => {
                (NotReadKind::Language, Some(*entry), cut(value, 200))
            }
            MkvNote::NameUnreadable { entry, bytes } | MkvNote::NameTooLong { entry, bytes } => {
                (NotReadKind::Title, Some(*entry), format!("{bytes}"))
            }
            MkvNote::StereoModeOldMeaning { entry, value } => {
                (NotReadKind::StereoMark, Some(*entry), format!("{value}"))
            }
            MkvNote::NotesCut { left_out } => (NotReadKind::Notes, None, format!("{left_out}")),
            _ => continue,
        };
        let detail = match entry {
            Some(e) => format!("entry {e} {text}"),
            None => text,
        };
        out.push(NotRead::new(None, None, what, cut(&detail, MAX_DETAIL)));
    }
    out.truncate(MAX_NOT_READ);
    out
}

/// The most entries kept in `not_read`.
pub const MAX_NOT_READ: usize = 2048;

/// The media duration over the media timescale, by slice 4's rule for a
/// known duration: not 0, not all ones for the `mdhd` version, and not a
/// fragmented file.
fn media_end(t: &VideoTrackFacts, fragmented: bool) -> Option<Rational> {
    let d = t.media_duration?;
    let all_ones = match t.mdhd_version {
        Some(0) => u64::from(u32::MAX),
        _ => u64::MAX,
    };
    if d == 0 || d == all_ones || fragmented {
        return None;
    }
    let s = t.media_timescale.filter(|s| *s != 0)?;
    Rational::new(i64::try_from(d).ok()?, u64::from(s))
        .ok()
        .filter(in_range)
}
