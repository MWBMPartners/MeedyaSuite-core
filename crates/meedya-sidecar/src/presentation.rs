// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.

//! The layout record: what a sidecar entry says about several video tracks
//! (feature `presentation`; issue #170, plan step 11; decisions D-063 and
//! D-064).
//!
//! **PROVISIONAL.** The shared specification is not reviewed
//! (MeedyaSuite-specs #15 and #17). The extension's name and every member may
//! change. Every record written here says `"draft": true`.
//!
//! The record is the entry extension [`PRESENTATION_KEY`]:
//!
//! - `document`: the whole [`VideoPresentation`] for **this** media file.
//! - `mapping`: which of the file's tracks each document track is.
//! - `written_against`: the file's own layout values when the record was
//!   written, so that a change made by another program is seen.
//! - `status`: where each thing lives now. Descriptive only.
//! - `original`: the first source's document, kept for reference. Never used
//!   to write or play anything.
//! - `essential`: members a reader must understand.
//!
//! Reading ([`read_record`]) never changes anything. A record that cannot be
//! applied stays in the file; the app plays the media normally and says why.
//! Comparing a record with what the file itself states is
//! [`crate::compare`].

use std::collections::{BTreeSet, HashMap, HashSet};

use meedya_composition::isobmff::{Mp4Layout, VideoTrackFacts};
use meedya_composition::matroska::{MkvLayout, MkvTrackFacts};
use meedya_composition::mkv_translate::translate_matroska;
use meedya_composition::output_plan::{Disposition, ItemRef, LossCode, OutputPlan};
use meedya_composition::{
    from_json, rebind, to_json, AssetId, DocumentError, LinkTarget, Mp4TrackHeader, NativeTrackId,
    NewTrackId, RawField, RebindError, TrackId, TrackKind, VideoPresentation, ViewSource,
};

use crate::edit::{EditError, ExtensionKey};
use crate::manifest::{Manifest, Stamp};
use crate::matching::SameFile;
use crate::reason::Reason;
use crate::scan::{scan, ScanError, ScanLimits};
use crate::tree::Tree;

/// The extension that holds the record.
pub const PRESENTATION_KEY: &str = "com.meedyasuite.presentation";
/// The section version this code writes and understands.
pub const RECORD_VERSION: i64 = 1;
/// The minor version this code writes, and the newest it fully understands.
pub const RECORD_MINOR: i64 = 0;

/// Every value of a track this version writes in `written_against`.
const TRACK_FIELDS: &[&str] = &[
    "track",
    // MP4 and MOV.
    "layer",
    "flags",
    "alternate_group",
    "matrix",
    "width",
    "height",
    "media_timescale",
    "mdhd_version",
    "media_duration",
    "edit_list",
    // Matroska.
    "enabled",
    "default",
    "forced",
    "pixel_width",
    "pixel_height",
    "crop_top",
    "crop_bottom",
    "crop_left",
    "crop_right",
    "display_width",
    "display_height",
    "display_unit",
    "stereo_mode",
];

/// The members version 1.0 defines.
const MEMBERS: &[&str] = &[
    "version",
    "minor",
    "draft",
    "document",
    "mapping",
    "written_against",
    "status",
    "original",
    "essential",
];

/// The media file's own facts, as just read from it.
#[derive(Debug, Clone, Copy)]
#[non_exhaustive]
pub enum FileFacts<'a> {
    /// MP4 or MOV (`meedya_composition::isobmff::read_layout`).
    Mp4(&'a Mp4Layout),
    /// Matroska or WebM (`meedya_composition::matroska::read_tracks`).
    Matroska(&'a MkvLayout),
}

/// Which of the file's tracks a document track is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mapping {
    /// The document's track.
    pub track: TrackId,
    /// The file's name for it.
    pub id: NativeTrackId,
    /// Its place among the file's tracks when written, counting from 0, where
    /// the reader gives one. Evidence only: it never selects a track.
    pub stream_index_seen: Option<u64>,
}

/// A record.
#[derive(Debug, Clone, PartialEq)]
pub struct Record {
    /// The minor version read, or [`RECORD_MINOR`]. What is written is
    /// always [`RECORD_MINOR`].
    pub minor: i64,
    /// The layout of this media file.
    pub document: VideoPresentation,
    /// Its tracks in the file.
    pub mapping: Vec<Mapping>,
    /// The file's layout values when written.
    pub written_against: Tree,
    /// Where each thing lives. Descriptive only.
    pub status: Vec<Tree>,
    /// The first source's container and document, exactly as kept.
    pub original: Option<Tree>,
}

/// Why a record was not made or stored. Nothing was changed.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum RecordError {
    /// The document is not valid or too large.
    #[error("the layout document was refused: {0}")]
    Document(#[from] DocumentError),
    /// The document holds something the sidecar format cannot, such as a
    /// fraction, a very large number or very deep nesting.
    #[error("the layout cannot be stored in a .meedyameta file: {0}")]
    Unstorable(Reason),
    /// A track of the document is not in the file exactly once with the right
    /// kind.
    #[error("track {track} of the layout is not in the file: {why}")]
    Track {
        /// Which.
        track: TrackId,
        /// What is wrong.
        why: &'static str,
    },
    /// The job changed time and no corrected document was given.
    #[error("the job changed the timing, and no corrected layout was given")]
    TimelineChanged,
    /// The new track identifiers were refused.
    #[error("the new track identifiers were refused: {0}")]
    Rebind(#[from] RebindError),
    /// The entry holds a record this code cannot replace without losing part
    /// of it.
    #[error("the entry holds a newer or unknown layout record, which is kept")]
    NewerRecord,
    /// The entry could not be changed.
    #[error(transparent)]
    Edit(#[from] EditError),
}

impl RecordError {
    /// A fixed short name for each kind.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Document(_) => "document-refused",
            Self::Unstorable(_) => "unstorable",
            Self::Track { .. } => "track-not-in-file",
            Self::TimelineChanged => "timeline-changed",
            Self::Rebind(_) => "rebind-refused",
            Self::NewerRecord => "newer-record",
            Self::Edit(_) => "edit-refused",
        }
    }
}

/// One value that differs from what the record was written against.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Changed {
    /// The track; `None` for the movie itself.
    pub track: Option<TrackId>,
    /// Which value.
    pub field: String,
    /// What the record holds.
    pub recorded: Option<Tree>,
    /// What the file holds now.
    pub found: Option<Tree>,
}

/// Why a record was not applied. It stays in the file.
#[derive(Debug, Clone, thiserror::Error)]
#[non_exhaustive]
pub enum NotApplied {
    /// Its version, or a member it says is essential, is not understood.
    #[error("the layout record is of a version that is not understood")]
    VersionUnknown,
    /// The match is no longer good (the entry is gone or changed, another
    /// entry has its ID or claims the file), or the file is read-only.
    #[error(transparent)]
    Entry(#[from] EditError),
    /// Two tracks of the record are given one track of the file.
    #[error("track {track} of the layout record shares a file track with another")]
    TrackShared {
        /// The second of them.
        track: TrackId,
    },
    /// Its members are not as version 1 writes them.
    #[error("the layout record is not understood: {0}")]
    Malformed(&'static str),
    /// Its document was refused.
    #[error("the layout record's document was refused: {0}")]
    Document(String),
    /// A mapped track is not in the file.
    #[error("track {track} of the layout record is not in the file")]
    TrackMissing {
        /// Which.
        track: TrackId,
    },
    /// A mapped identifier is on more than one track of the file.
    #[error("the file has two tracks with the identifier of {track}")]
    TrackRepeated {
        /// Which.
        track: TrackId,
    },
    /// The file's track is of another sort.
    #[error("track {track} of the layout record is of another kind in the file")]
    TrackKindDiffers {
        /// Which.
        track: TrackId,
    },
    /// `mapping` and `document` do not say the same.
    #[error("the layout record disagrees with itself about track {track}")]
    MappingDisagrees {
        /// Which.
        track: TrackId,
    },
    /// The file's layout was changed since the record was written.
    #[error("the file's layout was changed after the record was written")]
    OutOfDate(Vec<Changed>),
    /// The file's own layout could not be read for a comparison
    /// ([`crate::compare`]).
    #[error("the file's own layout could not be read: {0}")]
    FileUnreadable(String),
}

impl NotApplied {
    /// A fixed short name for each kind.
    pub fn code(&self) -> &'static str {
        match self {
            Self::VersionUnknown => "presentation-version-unknown",
            Self::Entry(_) => "presentation-entry",
            Self::TrackShared { .. } => "presentation-track-shared",
            Self::Malformed(_) => "presentation-malformed",
            Self::Document(_) => "presentation-document-refused",
            Self::TrackMissing { .. } => "presentation-track-missing",
            Self::TrackRepeated { .. } => "presentation-track-repeated",
            Self::TrackKindDiffers { .. } => "presentation-track-kind",
            Self::MappingDisagrees { .. } => "presentation-mapping-disagrees",
            Self::OutOfDate(_) => "presentation-out-of-date",
            Self::FileUnreadable(_) => "presentation-file-unreadable",
        }
    }
}

/// Something worth telling about a record that was applied.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Note {
    /// A newer minor version wrote it; the parts understood are used.
    NewerMinor(i64),
    /// Members of the record or fields of its document that are not known.
    /// They are kept and have no effect here, though another app's effect may
    /// depend on them.
    UnknownFieldsIgnored,
    /// The file has this many tracks the record does not describe.
    TracksNotDescribed(usize),
    /// A track is at another place among the file's tracks than it was.
    StreamIndexDiffers {
        /// Which.
        track: TrackId,
        /// Then.
        recorded: u64,
        /// Now.
        found: u64,
    },
}

impl Note {
    /// A fixed short name for each kind.
    pub fn code(&self) -> &'static str {
        match self {
            Self::NewerMinor(_) => "presentation-newer-minor",
            Self::UnknownFieldsIgnored => "unknown-fields-ignored",
            Self::TracksNotDescribed(_) => "tracks-not-described",
            Self::StreamIndexDiffers { .. } => "stream-index-differs",
        }
    }
}

/// A record that may be used with the file.
#[derive(Debug, Clone, PartialEq)]
pub struct Reading {
    /// The record.
    pub record: Record,
    /// What to tell.
    pub notes: Vec<Note>,
}

// ------------------------------------------------------------- file facts

/// One track of the file.
struct Observed {
    id: NativeTrackId,
    kind: TrackKind,
    stream_index: Option<u64>,
    header: Option<Mp4TrackHeader>,
    values: Vec<(String, Tree)>,
    /// The evidence the file's own reader keeps for this track; `None` when
    /// it could not be read.
    raw: Option<Vec<RawField>>,
}

fn int(n: impl TryInto<i64>) -> Tree {
    // Past the format's integers is refused when stored.
    Tree::Int(n.try_into().unwrap_or(i64::MAX))
}

fn matrix(m: &[i32; 9]) -> Tree {
    Tree::List(m.iter().map(|n| int(*n)).collect())
}

fn mp4_track(id: u32, kind: TrackKind, header: &Mp4TrackHeader) -> Observed {
    Observed {
        id: NativeTrackId::Mp4 { track_id: id },
        kind,
        stream_index: None,
        header: Some(header.clone()),
        raw: Some(Vec::new()),
        values: vec![
            ("layer".into(), int(header.layer)),
            ("flags".into(), int(header.flags)),
            ("alternate_group".into(), int(header.alternate_group)),
            ("matrix".into(), matrix(&header.matrix)),
            ("width".into(), int(header.width)),
            ("height".into(), int(header.height)),
        ],
    }
}

/// The values `mp4_timing::track_time_map` works from, apart from the movie's
/// own. Large numbers are written as text so that they stay exact.
fn mp4_timing_values(t: &VideoTrackFacts) -> [(String, Tree); 4] {
    fn text<T: ToString>(n: Option<T>) -> Tree {
        n.map_or(Tree::Null, |n| Tree::Text(n.to_string()))
    }
    let edit_list = t.edit_list.as_ref().map_or(Tree::Null, |list| {
        let entries = list
            .entries
            .iter()
            .map(|e| {
                Tree::List(vec![
                    Tree::Text(e.segment_duration.to_string()),
                    Tree::Text(e.media_time.to_string()),
                    int(e.rate_integer),
                    int(e.rate_fraction),
                ])
            })
            .collect();
        Tree::Object(vec![
            ("version".into(), int(list.version)),
            ("entries".into(), Tree::List(entries)),
        ])
    });
    [
        ("media_timescale".into(), text(t.media_timescale)),
        ("mdhd_version".into(), text(t.mdhd_version)),
        ("media_duration".into(), text(t.media_duration)),
        ("edit_list".into(), edit_list),
    ]
}

fn mkv_track(t: &MkvTrackFacts, uid: u64) -> Observed {
    let kind = match t.track_type {
        Some(1) => TrackKind::Video,
        Some(2) => TrackKind::Audio,
        Some(17) => TrackKind::Subtitle,
        _ => TrackKind::Other,
    };
    let mut values: Vec<(String, Tree)> = vec![
        ("enabled".into(), int(t.enabled.value)),
        ("default".into(), int(t.default.value)),
        ("forced".into(), int(t.forced.value)),
    ];
    if let Some(v) = &t.video {
        let mut put = |name: &str, value: Option<u64>| {
            if let Some(n) = value {
                values.push((name.into(), int(n)));
            }
        };
        put("pixel_width", v.pixel_width);
        put("pixel_height", v.pixel_height);
        put("crop_top", Some(v.crop_top.value));
        put("crop_bottom", Some(v.crop_bottom.value));
        put("crop_left", Some(v.crop_left.value));
        put("crop_right", Some(v.crop_right.value));
        put("display_width", v.display_width);
        put("display_height", v.display_height);
        put("display_unit", Some(v.display_unit.value));
        put("stereo_mode", Some(v.stereo_mode.value));
    }
    Observed {
        id: NativeTrackId::Matroska { track_uid: uid },
        kind,
        stream_index: Some((t.entry as u64).saturating_sub(1)),
        header: None,
        values,
        raw: None,
    }
}

/// Each Matroska track's raw evidence, as a fresh reading of the file gives
/// it. `None` when the file could not be translated.
fn matroska_evidence(layout: &MkvLayout) -> Option<HashMap<NativeTrackId, Vec<RawField>>> {
    let asset = AssetId::new("file").ok()?;
    let doc = translate_matroska(asset, layout).ok()?.presentation;
    let video = doc.tracks.into_iter().map(|t| (t.native_id, t.raw));
    let other = doc
        .companion_tracks
        .into_iter()
        .map(|t| (t.native_id, t.raw));
    let all = video.chain(other);
    Some(all.filter_map(|(id, raw)| Some((id?, raw))).collect())
}

/// The raw evidence of one MP4 or MOV track that is not video: its handler,
/// spelled as `mp4_links` spells it. Taken track by track, so that a fault
/// elsewhere in the file loses nothing.
fn handler_evidence(handler: Option<[u8; 4]>) -> Vec<RawField> {
    let text = |h: [u8; 4]| {
        if h.iter().all(|b| (0x20..0x7F).contains(b)) {
            h.iter().map(|b| char::from(*b)).collect()
        } else {
            format!("0x{:08X}", u32::from_be_bytes(h))
        }
    };
    handler
        .map(|h| RawField::new("hdlr", text(h)))
        .into_iter()
        .collect()
}

fn observe(file: &FileFacts<'_>) -> Vec<Observed> {
    let mut observed: Vec<Observed> = match file {
        FileFacts::Mp4(layout) => {
            let video = layout.video_tracks.iter().map(|t| {
                let mut o = mp4_track(t.track_id, TrackKind::Video, &t.header);
                o.values.extend(mp4_timing_values(t));
                o
            });
            let other = layout.other_tracks.iter().map(|t| {
                // As `mp4_links` sorts them.
                let kind = match t.handler.map(|h| h.0) {
                    Some(h) if h == *b"soun" => TrackKind::Audio,
                    Some(h) if h == *b"sbtl" || h == *b"subt" || h == *b"clcp" => {
                        TrackKind::Subtitle
                    }
                    _ => TrackKind::Other,
                };
                let mut o = mp4_track(t.track_id, kind, &t.header);
                o.raw = Some(handler_evidence(t.handler.map(|h| h.0)));
                o
            });
            video.chain(other).collect()
        }
        FileFacts::Matroska(layout) => layout
            .tracks
            .iter()
            .filter_map(|t| t.track_uid.map(|uid| mkv_track(t, uid)))
            .collect(),
    };
    if let FileFacts::Matroska(layout) = file {
        if let Some(evidence) = matroska_evidence(layout) {
            for o in &mut observed {
                o.raw = evidence.get(&o.id).cloned();
            }
        }
    }
    observed
}

/// How many tracks the file has, named or not.
fn track_count(file: &FileFacts<'_>) -> usize {
    match file {
        FileFacts::Mp4(l) => {
            l.video_tracks.len() + l.other_tracks.len() + l.unreadable_other_tracks
        }
        FileFacts::Matroska(l) => l.tracks.len(),
    }
}

/// The values of the movie itself, by name.
const MOVIE_FIELDS: [&str; 3] = ["movie_matrix", "movie_timescale", "fragmented"];

fn movie_values(file: &FileFacts<'_>) -> [Tree; 3] {
    match file {
        FileFacts::Mp4(layout) => [
            matrix(&layout.movie.matrix),
            int(layout.movie.timescale),
            Tree::Bool(layout.fragmented),
        ],
        FileFacts::Matroska(_) => [Tree::Null, Tree::Null, Tree::Null],
    }
}

/// The document's tracks: identifier, kind, native identifier.
pub(crate) fn tracks_of(
    doc: &VideoPresentation,
) -> impl Iterator<Item = (&TrackId, TrackKind, Option<&NativeTrackId>)> {
    let video = doc
        .tracks
        .iter()
        .map(|t| (&t.id, TrackKind::Video, t.native_id.as_ref()));
    let other = doc
        .companion_tracks
        .iter()
        .map(|t| (&t.id, TrackKind::from(t.kind), t.native_id.as_ref()));
    video.chain(other)
}

enum Found<'a> {
    One(&'a Observed),
    Missing,
    Repeated,
    OtherKind,
}

fn find<'a>(observed: &'a [Observed], id: &NativeTrackId, kind: TrackKind) -> Found<'a> {
    let mut same = observed.iter().filter(|o| o.id == *id);
    match (same.next(), same.next()) {
        (None, _) => Found::Missing,
        (Some(_), Some(_)) => Found::Repeated,
        (Some(one), None) if one.kind != kind => Found::OtherKind,
        (Some(one), None) => Found::One(one),
    }
}

fn written_against(file: &FileFacts<'_>, found: &[(&TrackId, &Observed)]) -> Tree {
    let tracks = found
        .iter()
        .map(|(track, o)| {
            let mut members = vec![("track".to_owned(), Tree::Text(track.to_string()))];
            members.extend(o.values.iter().cloned());
            Tree::Object(members)
        })
        .collect();
    let mut members: Vec<(String, Tree)> = MOVIE_FIELDS
        .iter()
        .map(|n| (*n).to_owned())
        .zip(movie_values(file))
        .collect();
    members.push(("tracks".into(), Tree::List(tracks)));
    Tree::Object(members)
}

// -------------------------------------------------------------- documents

/// The document as the sidecar's own scanner reads it, which refuses what
/// the format cannot hold.
fn document_tree(doc: &VideoPresentation) -> Result<Tree, RecordError> {
    let text = to_json(doc)?;
    scan(text.as_bytes(), &ScanLimits::default()).map_err(|e| match e {
        ScanError::Refused { reason, .. } => RecordError::Unstorable(reason),
        // Reading from memory does not fail.
        ScanError::Io(_) => RecordError::Unstorable(Reason::BadJson),
    })
}

fn has_unknown_fields(doc: &VideoPresentation) -> bool {
    !doc.unknown_fields().is_empty()
        || doc.assets.iter().any(|a| !a.unknown_fields().is_empty())
        || doc.tracks.iter().any(|t| {
            !t.unknown_fields().is_empty()
                || t.time_map
                    .as_ref()
                    .is_some_and(|m| !m.unknown_fields().is_empty())
                || t.labels
                    .as_ref()
                    .is_some_and(|l| !l.unknown_fields().is_empty())
        })
        || (doc.alternate_groups.iter())
            .chain(&doc.companion_groups)
            .any(|g| !g.unknown_fields().is_empty())
        || doc.compositions.iter().any(|c| {
            !c.unknown_fields().is_empty() || c.views.iter().any(|v| !v.unknown_fields().is_empty())
        })
        || doc.companion_tracks.iter().any(|t| {
            !t.unknown_fields().is_empty()
                || t.labels
                    .as_ref()
                    .is_some_and(|l| !l.unknown_fields().is_empty())
        })
        || doc.links.iter().any(|l| !l.unknown_fields().is_empty())
}

// ----------------------------------------------------------------- making

impl Record {
    /// A record of `document` for the file as just read. Every track of the
    /// document must name, by `native_id`, one track of the file of the same
    /// kind, and no two tracks may name the same one. The document's
    /// `mp4_header` and `raw` values, which are evidence about a particular
    /// file, are replaced by this file's (no header for Matroska). `status` is
    /// empty and there is no `original`.
    pub fn new(mut document: VideoPresentation, file: &FileFacts<'_>) -> Result<Self, RecordError> {
        // Refuse a faulty document before looking at its tracks.
        to_json(&document)?;
        let observed = observe(file);
        let mut mapping = Vec::new();
        let mut found = Vec::new();
        let mut evidence = Vec::new();
        if let Some(track) = shared_track(tracks_of(&document).map(|(t, _, id)| (t, id))) {
            return Err(shared_error(track));
        }
        for (track, kind, id) in tracks_of(&document) {
            let fault = |why| RecordError::Track {
                track: track.clone(),
                why,
            };
            let id = id.ok_or_else(|| fault("it has no native identifier"))?;
            let one = match find(&observed, id, kind) {
                Found::One(one) => one,
                Found::Missing => return Err(fault("no track has its identifier")),
                Found::Repeated => return Err(fault("two tracks have its identifier")),
                Found::OtherKind => return Err(fault("the file's track is of another kind")),
            };
            mapping.push(Mapping {
                track: track.clone(),
                id: id.clone(),
                stream_index_seen: one.stream_index,
            });
            let raw = one
                .raw
                .clone()
                .ok_or_else(|| fault("its details could not be read from the file"))?;
            evidence.push((one.header.clone(), raw));
            found.push((track, one));
        }
        let against = written_against(file, &found);
        drop(found);
        // In the order of `tracks_of`: video tracks, then the others.
        let mut evidence = evidence.into_iter();
        for t in &mut document.tracks {
            (t.mp4_header, t.raw) = evidence.next().unwrap_or_default();
        }
        for t in &mut document.companion_tracks {
            (t.mp4_header, t.raw) = evidence.next().unwrap_or_default();
        }
        Ok(Self {
            minor: RECORD_MINOR,
            document,
            mapping,
            written_against: against,
            status: Vec::new(),
            original: None,
        })
    }

    /// The section as stored.
    fn to_tree(&self) -> Result<Tree, RecordError> {
        let ids = self.mapping.iter().map(|m| (&m.track, Some(&m.id)));
        if let Some(track) = shared_track(ids) {
            return Err(shared_error(track));
        }
        let mapping = self
            .mapping
            .iter()
            .map(|m| {
                let mut members = vec![
                    ("track".to_owned(), Tree::Text(m.track.to_string())),
                    ("id".to_owned(), serde_tree(&m.id)?),
                ];
                if let Some(i) = m.stream_index_seen {
                    members.push(("stream_index_seen".into(), int(i)));
                }
                Ok(Tree::Object(members))
            })
            .collect::<Result<_, RecordError>>()?;
        let mut members = vec![
            ("version".to_owned(), Tree::Int(RECORD_VERSION)),
            ("minor".to_owned(), Tree::Int(RECORD_MINOR)),
            ("draft".to_owned(), Tree::Bool(true)),
            ("document".to_owned(), document_tree(&self.document)?),
            ("mapping".to_owned(), Tree::List(mapping)),
            (
                "written_against".to_owned(),
                version_1_values(&self.written_against),
            ),
            ("status".to_owned(), Tree::List(self.status.clone())),
        ];
        if let Some(original) = &self.original {
            members.push(("original".into(), original.clone()));
        }
        members.push(("essential".into(), Tree::List(Vec::new())));
        Ok(Tree::Object(members))
    }
}

/// The members of `tree` that are named in `names`, in their order.
fn only(tree: &Tree, names: &[&str]) -> Tree {
    match tree {
        Tree::Object(members) => Tree::Object(
            members
                .iter()
                .filter(|(n, _)| names.contains(&n.as_str()))
                .cloned()
                .collect(),
        ),
        other => other.clone(),
    }
}

/// `written_against` with only the values [`RECORD_MINOR`] defines. A record
/// written as that version must not carry a newer one's, which its own reader
/// would take for a change to the file.
fn version_1_values(written_against: &Tree) -> Tree {
    let top = [&MOVIE_FIELDS[..], &["tracks"]].concat();
    let mut out = only(written_against, &top);
    let Tree::Object(members) = &mut out else {
        return out;
    };
    for (_, value) in members.iter_mut().filter(|(n, _)| n == "tracks") {
        let Tree::List(tracks) = value else {
            continue;
        };
        for track in tracks {
            *track = only(track, TRACK_FIELDS);
            let Tree::Object(values) = track else {
                continue;
            };
            for (_, list) in values.iter_mut().filter(|(n, _)| n == "edit_list") {
                *list = only(list, &["version", "entries"]);
            }
        }
    }
    out
}

pub(crate) fn serde_tree<T: serde::Serialize>(value: &T) -> Result<Tree, RecordError> {
    let text = serde_json::to_string(value)
        .map_err(|_| RecordError::Unstorable(Reason::SchemaViolation))?;
    scan(text.as_bytes(), &ScanLimits::default())
        .map_err(|_| RecordError::Unstorable(Reason::SchemaViolation))
}

/// The first track given the same file track as one before it. Native
/// identifiers are unique across the whole record, whatever its assets: they
/// all name tracks of one file.
fn shared_track<'a>(
    tracks: impl Iterator<Item = (&'a TrackId, Option<&'a NativeTrackId>)>,
) -> Option<&'a TrackId> {
    let mut seen = HashSet::new();
    let mut tracks = tracks;
    tracks
        .find(|(_, id)| id.is_some_and(|id| !seen.insert(id)))
        .map(|(track, _)| track)
}

fn shared_error(track: &TrackId) -> RecordError {
    RecordError::Track {
        track: track.clone(),
        why: "another track of the layout has its identifier",
    }
}

/// The document of a held section, if this code can read all of it.
fn held_document(held: &Tree) -> Option<VideoPresentation> {
    let plain = held.get("document")?.to_plain()?;
    let bytes = serde_json::to_vec(&plain).ok()?;
    from_json(&bytes).ok().map(|(document, _)| document)
}

/// Whether version, minor and the essential list are all understood by this
/// code, and the minor version.
fn understood(held: &Tree) -> Option<i64> {
    if held.get("version") != Some(&Tree::Int(RECORD_VERSION)) {
        return None;
    }
    let minor = match held.get("minor") {
        Some(Tree::Int(n)) if *n >= 0 => *n,
        None => 0,
        _ => return None,
    };
    let known = match held.get("essential") {
        None => true,
        Some(Tree::List(names)) => names
            .iter()
            .all(|n| matches!(n, Tree::Text(n) if MEMBERS.contains(&n.as_str()))),
        _ => false,
    };
    known.then_some(minor)
}

/// Puts `record` into the matched entry.
///
/// A record already there keeps its `original` and the members this code does
/// not know. One of a newer version or minor version, with an unknown
/// essential member, or with a document this code cannot read (such as a newer
/// document schema) is never replaced ([`RecordError::NewerRecord`]). A match
/// that is no longer good is refused.
pub fn embed_record(
    manifest: &mut Manifest,
    at: &SameFile,
    record: &Record,
    stamp: &Stamp,
) -> Result<(), RecordError> {
    let mut value = record.to_tree()?;
    if let Some(held) = manifest.matched_extension(at, PRESENTATION_KEY)? {
        match understood(held) {
            Some(minor) if minor <= RECORD_MINOR && held_document(held).is_some() => {}
            _ => return Err(RecordError::NewerRecord),
        }
        if let (Tree::Object(old), Tree::Object(new)) = (held, &mut value) {
            for (name, kept) in old {
                if name == "original" {
                    new.retain(|(n, _)| n != "original");
                    new.push((name.clone(), kept.clone()));
                } else if !MEMBERS.contains(&name.as_str()) {
                    new.push((name.clone(), kept.clone()));
                }
            }
        }
    }
    let key = ExtensionKey::new(PRESENTATION_KEY)?;
    manifest.set_entry_extension(at, &key, value, stamp)?;
    Ok(())
}

// ---------------------------------------------------------------- reading

fn parse_record(held: &Tree, minor: i64) -> Result<Record, NotApplied> {
    let list = |name: &'static str| match held.get(name) {
        Some(Tree::List(items)) => Ok(items.as_slice()),
        _ => Err(NotApplied::Malformed(name)),
    };
    let refused = |text: String| NotApplied::Document(text);
    let document = held
        .get("document")
        .ok_or(NotApplied::Malformed("document"))?;
    let bytes = document
        .to_plain()
        .and_then(|v| serde_json::to_vec(&v).ok())
        .ok_or(NotApplied::Malformed("document"))?;
    let (document, _) = from_json(&bytes).map_err(|e| refused(e.to_string()))?;
    let mapping = list("mapping")?
        .iter()
        .map(|m| {
            let bad = || NotApplied::Malformed("mapping");
            let track = match m.get("track") {
                Some(Tree::Text(t)) => TrackId::new(t.clone()).map_err(|_| bad())?,
                _ => return Err(bad()),
            };
            let id = m.get("id").and_then(Tree::to_plain).ok_or_else(bad)?;
            let id = serde_json::from_value(id).map_err(|_| bad())?;
            let stream_index_seen = match m.get("stream_index_seen") {
                Some(Tree::Int(n)) => u64::try_from(*n).ok(),
                _ => None,
            };
            Ok(Mapping {
                track,
                id,
                stream_index_seen,
            })
        })
        .collect::<Result<_, _>>()?;
    Ok(Record {
        minor,
        document,
        mapping,
        written_against: held
            .get("written_against")
            .cloned()
            .ok_or(NotApplied::Malformed("written_against"))?,
        status: list("status").map(<[Tree]>::to_vec).unwrap_or_default(),
        original: held.get("original").cloned(),
    })
}

/// Whether two values say the same: the members of an object in any order,
/// the items of a list in theirs.
fn same(a: &Tree, b: &Tree) -> bool {
    match (a, b) {
        (Tree::Object(x), Tree::Object(_)) => {
            let Tree::Object(y) = b else { return false };
            x.len() == y.len() && x.iter().all(|(n, v)| b.get(n).is_some_and(|w| same(v, w)))
        }
        (Tree::List(x), Tree::List(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(v, w)| same(v, w))
        }
        _ => a == b,
    }
}

/// The differences between what was recorded and what the file holds now, and
/// whether recorded values were passed over. That happens only for a `newer`
/// minor version, whose added values this code cannot check.
fn compare(recorded: &Tree, now: &Tree, newer: bool) -> (Vec<Changed>, bool) {
    let mut out = Vec::new();
    let mut passed_over = false;
    let differ =
        |out: &mut Vec<Changed>, track: Option<&TrackId>, field: &str, a, b: Option<&Tree>| {
            let equal = match (a, b) {
                (Some(a), Some(b)) => same(a, b),
                (a, b) => a.is_none() && b.is_none(),
            };
            if !equal {
                out.push(Changed {
                    track: track.cloned(),
                    field: field.to_owned(),
                    recorded: Option::<&Tree>::cloned(a),
                    found: b.cloned(),
                });
            }
        };
    for field in MOVIE_FIELDS {
        differ(&mut out, None, field, recorded.get(field), now.get(field));
    }
    let tracks = |t: &Tree| match t.get("tracks") {
        Some(Tree::List(l)) => l.clone(),
        _ => Vec::new(),
    };
    let recorded = tracks(recorded);
    for found in tracks(now) {
        let Some(Tree::Text(name)) = found.get("track") else {
            continue;
        };
        let Ok(track) = TrackId::new(name.clone()) else {
            continue;
        };
        let held = recorded
            .iter()
            .find(|r| r.get("track") == found.get("track"));
        let mut names = BTreeSet::new();
        for t in held.into_iter().chain([&found]) {
            if let Tree::Object(members) = t {
                names.extend(members.iter().map(|(n, _)| n.as_str()));
            }
        }
        for field in names {
            if newer && !TRACK_FIELDS.contains(&field) {
                passed_over = true;
                continue;
            }
            differ(
                &mut out,
                Some(&track),
                field,
                held.and_then(|h| h.get(field)),
                found.get(field),
            );
        }
    }
    (out, passed_over)
}

/// What [`check_file`] found.
pub(crate) struct FileCheck {
    /// For each mapping, in order, the track's place among the file's tracks.
    pub(crate) found: Vec<Option<u64>>,
    /// Values of a newer minor version were not compared.
    passed_over: bool,
}

/// Whether `record` still fits the file as just read: every mapped track is
/// there once with the right kind, the mapping agrees with the document, and
/// the file's values are those written against.
pub(crate) fn check_file(record: &Record, file: &FileFacts<'_>) -> Result<FileCheck, NotApplied> {
    // Every mapped identifier exists once in the file, with the right kind.
    let observed = observe(file);
    let kinds: Vec<_> = tracks_of(&record.document).collect();
    let mut found = Vec::new();
    for m in &record.mapping {
        let track = || m.track.clone();
        let Some(&(id, kind, _)) = kinds.iter().find(|(id, ..)| **id == m.track) else {
            return Err(NotApplied::MappingDisagrees { track: track() });
        };
        match find(&observed, &m.id, kind) {
            Found::One(one) => found.push((id, one)),
            Found::Missing => return Err(NotApplied::TrackMissing { track: track() }),
            Found::Repeated => return Err(NotApplied::TrackRepeated { track: track() }),
            Found::OtherKind => return Err(NotApplied::TrackKindDiffers { track: track() }),
        }
    }

    // The mapping and the document say the same.
    let mut mapped = HashSet::new();
    for m in &record.mapping {
        if !mapped.insert(&m.track) {
            return Err(NotApplied::MappingDisagrees {
                track: m.track.clone(),
            });
        }
    }
    for (track, _, id) in &kinds {
        let agrees = record
            .mapping
            .iter()
            .any(|m| m.track == **track && Some(&m.id) == *id);
        if !agrees {
            return Err(NotApplied::MappingDisagrees {
                track: (*track).clone(),
            });
        }
    }

    let ids = record.mapping.iter().map(|m| (&m.track, Some(&m.id)));
    if let Some(track) = shared_track(ids) {
        return Err(NotApplied::TrackShared {
            track: track.clone(),
        });
    }

    // The file's own values are still those written against.
    let now = written_against(file, &found);
    let newer = record.minor > RECORD_MINOR;
    let (changed, passed_over) = compare(&record.written_against, &now, newer);
    if !changed.is_empty() {
        return Err(NotApplied::OutOfDate(changed));
    }
    Ok(FileCheck {
        found: found.iter().map(|(_, one)| one.stream_index).collect(),
        passed_over,
    })
}

/// The record of the matched entry, if it may be used with the file as just
/// read. `Ok(None)`: the entry has none. The match itself is the first check
/// (only [`Manifest::match_entry`] gives a [`SameFile`]); the others follow in
/// order and the first failure is returned. A match that is no longer good for
/// this manifest is an error ([`NotApplied::Entry`]). Nothing is changed.
pub fn read_record(
    manifest: &Manifest,
    at: &SameFile,
    file: &FileFacts<'_>,
) -> Result<Option<Reading>, NotApplied> {
    let Some(held) = manifest.matched_extension(at, PRESENTATION_KEY)? else {
        return Ok(None);
    };
    let minor = understood(held).ok_or(NotApplied::VersionUnknown)?;
    let record = parse_record(held, minor)?;

    let FileCheck { found, passed_over } = check_file(&record, file)?;

    let mut notes = Vec::new();
    if minor > RECORD_MINOR {
        notes.push(Note::NewerMinor(minor));
    }
    let unknown_members = matches!(held, Tree::Object(m)
        if m.iter().any(|(n, _)| !MEMBERS.contains(&n.as_str())));
    if unknown_members || passed_over || has_unknown_fields(&record.document) {
        notes.push(Note::UnknownFieldsIgnored);
    }
    let left = track_count(file).saturating_sub(found.len());
    if left > 0 {
        notes.push(Note::TracksNotDescribed(left));
    }
    for (m, stream_index) in record.mapping.iter().zip(&found) {
        if let (Some(recorded), Some(now)) = (m.stream_index_seen, *stream_index) {
            if recorded != now {
                notes.push(Note::StreamIndexDiffers {
                    track: m.track.clone(),
                    recorded,
                    found: now,
                });
            }
        }
    }
    Ok(Some(Reading { record, notes }))
}

// ------------------------------------------------------- after a media job

/// Whether a job changed time (trim, join, speed).
#[derive(Debug, Clone, Copy)]
pub enum Timeline<'a> {
    /// It did not.
    Unchanged,
    /// It did. `corrected` is the source document with its times put right by
    /// the caller; without it no record is made. Nothing is guessed.
    Changed {
        /// The corrected document.
        corrected: Option<&'a VideoPresentation>,
    },
}

/// A finished job, for [`derive_record`].
#[derive(Debug, Clone, Copy)]
pub struct Job<'a> {
    /// The source's layout document.
    pub source: &'a VideoPresentation,
    /// The source's record, if it had one.
    pub source_record: Option<&'a Record>,
    /// The finished output file, **as read back**.
    pub output: FileFacts<'a>,
    /// The plan the job followed.
    pub plan: &'a OutputPlan,
    /// Each carried track's identifier in the output (only the program that
    /// wrote it knows this).
    pub new_ids: &'a [NewTrackId],
    /// Whether time changed.
    pub timeline: Timeline<'a>,
}

/// The tracks the plan does not carry as themselves.
fn dropped(plan: &OutputPlan) -> BTreeSet<&TrackId> {
    plan.items
        .iter()
        .filter_map(|p| match (&p.item, p.disposition) {
            (
                ItemRef::Track(t),
                Disposition::Dropped(_) | Disposition::NotSupported | Disposition::NeedsReencode,
            ) => Some(t),
            _ => None,
        })
        .collect()
}

/// Takes `gone` out of the document, with everything that depends on them.
/// Part of a layout is never left to pass for the whole: a composition goes
/// when any of its views does or when the plan did not carry it whole, and so
/// does a group the planner drops.
fn remove_tracks(doc: &mut VideoPresentation, plan: &OutputPlan, gone: &BTreeSet<&TrackId>) {
    let mut dropped_groups = BTreeSet::new();
    let mut dropped_companions = BTreeSet::new();
    let mut not_whole = BTreeSet::new();
    for p in &plan.items {
        let Disposition::Dropped(code) = p.disposition else {
            continue;
        };
        let group_goes = matches!(
            code,
            LossCode::NamesMissingTrack | LossCode::LayoutFlattened
        );
        match &p.item {
            ItemRef::AlternateGroup(g) if group_goes => {
                dropped_groups.insert(g);
            }
            ItemRef::CompanionGroup(g) if group_goes => {
                dropped_companions.insert(g);
            }
            ItemRef::Composition(c)
                if matches!(
                    code,
                    LossCode::NamesMissingTrack | LossCode::CompositionLeftOut
                ) =>
            {
                not_whole.insert(c);
            }
            _ => {}
        }
    }
    doc.tracks.retain(|t| !gone.contains(&t.id));
    doc.companion_tracks.retain(|t| !gone.contains(&t.id));
    let mut lost_groups = BTreeSet::new();
    for (groups, dropped) in [
        (&mut doc.alternate_groups, &dropped_groups),
        (&mut doc.companion_groups, &dropped_companions),
    ] {
        groups.retain_mut(|g| {
            let had = g.members.len();
            g.members.retain(|m| !gone.contains(m));
            if g.default.as_ref().is_some_and(|d| gone.contains(d)) {
                g.default = None;
            }
            // As the planner: one member left of more is no choice.
            let goes = dropped.contains(&g.id)
                || g.members.is_empty()
                || (g.members.len() < had && g.members.len() <= 1);
            if goes {
                lost_groups.insert(g.id.clone());
            }
            !goes
        });
    }
    doc.compositions.retain(|c| {
        !not_whole.contains(&c.id)
            && c.views.iter().all(|v| match &v.source {
                ViewSource::Track(t) => !gone.contains(t),
                ViewSource::AlternateGroup(g) => !lost_groups.contains(g),
                _ => true,
            })
    });
    let compositions = &doc.compositions;
    if (doc.default_composition.as_ref()).is_some_and(|d| !compositions.iter().any(|c| c.id == *d))
    {
        doc.default_composition = None;
    }
    doc.links.retain(|l| {
        !gone.contains(&l.from)
            && match &l.to {
                LinkTarget::Track(t) => !gone.contains(t),
                LinkTarget::AlternateGroup(g) => !lost_groups.contains(g),
                LinkTarget::Composition(c) => compositions.iter().any(|x| x.id == *c),
                LinkTarget::View {
                    composition,
                    source,
                } => compositions
                    .iter()
                    .any(|x| x.id == *composition && x.views.iter().any(|v| v.source == *source)),
                _ => true,
            }
    });
}

/// Where each planned thing lives in the output: what `document` still holds
/// and the file does not is in the sidecar only; what it no longer holds is in
/// `original` only.
fn status(
    plan: &OutputPlan,
    document: &VideoPresentation,
    links_kept: bool,
) -> Result<Vec<Tree>, RecordError> {
    let track = |t: &TrackId| tracks_of(document).any(|(id, ..)| id == t);
    let composition = |c| document.compositions.iter().find(|x| &x.id == c);
    let mut out = Vec::new();
    for p in &plan.items {
        let held = match &p.item {
            ItemRef::Track(t) => track(t),
            ItemRef::TimeMap(t) => document
                .tracks
                .iter()
                .any(|x| &x.id == t && x.time_map.is_some()),
            ItemRef::AlternateGroup(g) => document.alternate_groups.iter().any(|x| &x.id == g),
            ItemRef::CompanionGroup(g) => document.companion_groups.iter().any(|x| &x.id == g),
            ItemRef::Composition(c) => composition(c).is_some(),
            ItemRef::Schedule {
                composition: c,
                view,
            } => composition(c)
                .and_then(|c| c.views.get(*view))
                .is_some_and(|v| v.shown.is_some()),
            // Named by position, which holds only if no link went.
            ItemRef::Link(_) if links_kept => true,
            _ => continue,
        };
        let state = match p.disposition {
            Disposition::CopyNative if held => "native",
            Disposition::CopyTranslated if held => "translated",
            _ if held => "sidecar_only",
            Disposition::NotSupported => "unsupported",
            _ => "archival_only",
        };
        out.push(Tree::Object(vec![
            ("item".into(), serde_tree(&p.item)?),
            ("state".into(), Tree::Text(state.into())),
        ]));
    }
    Ok(out)
}

/// The record of a job's output.
///
/// Tracks the plan does not carry leave the document, with everything that
/// depends on them, and so does any composition or group that would be left
/// showing only part of itself; they stay in `original`, which comes from the source's
/// record when it has one, else is made from the source document. Every other
/// track takes its new identifier by [`rebind`] and must be in the output.
pub fn derive_record(job: &Job<'_>) -> Result<Record, RecordError> {
    let mut document = match job.timeline {
        Timeline::Unchanged => job.source.clone(),
        Timeline::Changed { corrected } => corrected.ok_or(RecordError::TimelineChanged)?.clone(),
    };
    let links = document.links.len();
    let gone = dropped(job.plan);
    remove_tracks(&mut document, job.plan, &gone);
    let links_kept = document.links.len() == links;
    let document = rebind(&document, job.new_ids)?;
    let mut record = Record::new(document, &job.output)?;
    record.status = status(job.plan, &record.document, links_kept)?;
    record.original = match job.source_record.and_then(|r| r.original.clone()) {
        Some(original) => Some(original),
        None => Some(Tree::Object(vec![
            ("container".into(), serde_tree(&job.plan.source)?),
            ("document".into(), document_tree(job.source)?),
        ])),
    };
    Ok(record)
}
