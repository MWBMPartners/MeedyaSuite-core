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
        Self {
            container,
            as_read: Some(Box::new(doc.clone())),
            tracks,
            three_d: Vec::new(),
            joined: Vec::new(),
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
        Self {
            container,
            as_read: Some(Box::new(doc.clone())),
            tracks,
            three_d,
            joined,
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
    Rational::new(i64::try_from(d).ok()?, u64::from(s)).ok()
}
