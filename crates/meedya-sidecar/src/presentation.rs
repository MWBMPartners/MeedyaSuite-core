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
//! Comparing a record with a file that states its own layout is a later step.

use std::collections::{BTreeSet, HashSet};

use meedya_composition::isobmff::Mp4Layout;
use meedya_composition::matroska::{MkvLayout, MkvTrackFacts};
use meedya_composition::output_plan::{Disposition, ItemRef, OutputPlan};
use meedya_composition::{
    from_json, rebind, to_json, DocumentError, LinkTarget, Mp4TrackHeader, NativeTrackId,
    NewTrackId, RebindError, TrackId, TrackKind, VideoPresentation, ViewSource,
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
/// The newest minor version this code writes.
pub const RECORD_MINOR: i64 = 0;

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
    /// The minor version read, or [`RECORD_MINOR`].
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
}

impl NotApplied {
    /// A fixed short name for each kind.
    pub fn code(&self) -> &'static str {
        match self {
            Self::VersionUnknown => "presentation-version-unknown",
            Self::Malformed(_) => "presentation-malformed",
            Self::Document(_) => "presentation-document-refused",
            Self::TrackMissing { .. } => "presentation-track-missing",
            Self::TrackRepeated { .. } => "presentation-track-repeated",
            Self::TrackKindDiffers { .. } => "presentation-track-kind",
            Self::MappingDisagrees { .. } => "presentation-mapping-disagrees",
            Self::OutOfDate(_) => "presentation-out-of-date",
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
    }
}

fn observe(file: &FileFacts<'_>) -> Vec<Observed> {
    match file {
        FileFacts::Mp4(layout) => {
            let video = layout
                .video_tracks
                .iter()
                .map(|t| mp4_track(t.track_id, TrackKind::Video, &t.header));
            let other = layout.other_tracks.iter().map(|t| {
                // As `mp4_links` sorts them.
                let kind = match t.handler.map(|h| h.0) {
                    Some(h) if h == *b"soun" => TrackKind::Audio,
                    Some(h) if h == *b"sbtl" || h == *b"subt" || h == *b"clcp" => {
                        TrackKind::Subtitle
                    }
                    _ => TrackKind::Other,
                };
                mp4_track(t.track_id, kind, &t.header)
            });
            video.chain(other).collect()
        }
        FileFacts::Matroska(layout) => layout
            .tracks
            .iter()
            .filter_map(|t| t.track_uid.map(|uid| mkv_track(t, uid)))
            .collect(),
    }
}

fn movie_matrix(file: &FileFacts<'_>) -> Tree {
    match file {
        FileFacts::Mp4(layout) => matrix(&layout.movie.matrix),
        FileFacts::Matroska(_) => Tree::Null,
    }
}

/// The document's tracks: identifier, kind, native identifier.
fn tracks_of(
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
    Tree::Object(vec![
        ("movie_matrix".into(), movie_matrix(file)),
        ("tracks".into(), Tree::List(tracks)),
    ])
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
    /// kind. The document's `mp4_header` values are replaced by the file's
    /// (none for Matroska). `status` is empty and there is no `original`.
    pub fn new(mut document: VideoPresentation, file: &FileFacts<'_>) -> Result<Self, RecordError> {
        // Refuse a faulty document before looking at its tracks.
        to_json(&document)?;
        let observed = observe(file);
        let mut mapping = Vec::new();
        let mut found = Vec::new();
        let mut headers = Vec::new();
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
            headers.push(one.header.clone());
            found.push((track, one));
        }
        let against = written_against(file, &found);
        drop(found);
        let mut headers = headers.into_iter();
        for t in &mut document.tracks {
            t.mp4_header = headers.next().flatten();
        }
        for t in &mut document.companion_tracks {
            t.mp4_header = headers.next().flatten();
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
            ("minor".to_owned(), Tree::Int(self.minor)),
            ("draft".to_owned(), Tree::Bool(true)),
            ("document".to_owned(), document_tree(&self.document)?),
            ("mapping".to_owned(), Tree::List(mapping)),
            ("written_against".to_owned(), self.written_against.clone()),
            ("status".to_owned(), Tree::List(self.status.clone())),
        ];
        if let Some(original) = &self.original {
            members.push(("original".into(), original.clone()));
        }
        members.push(("essential".into(), Tree::List(Vec::new())));
        Ok(Tree::Object(members))
    }
}

fn serde_tree<T: serde::Serialize>(value: &T) -> Result<Tree, RecordError> {
    let text = serde_json::to_string(value)
        .map_err(|_| RecordError::Unstorable(Reason::SchemaViolation))?;
    scan(text.as_bytes(), &ScanLimits::default())
        .map_err(|_| RecordError::Unstorable(Reason::SchemaViolation))
}

fn section<'a>(manifest: &'a Manifest, at: &SameFile) -> Option<&'a Tree> {
    manifest
        .entries()
        .find(|e| e.id() == Some(at.id().as_str()))?
        .tree()
        .get("extensions")?
        .get(PRESENTATION_KEY)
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
/// not know. One of a newer version or minor version, or with an unknown
/// essential member, is never replaced ([`RecordError::NewerRecord`]).
pub fn embed_record(
    manifest: &mut Manifest,
    at: &SameFile,
    record: &Record,
    stamp: &Stamp,
) -> Result<(), RecordError> {
    let mut value = record.to_tree()?;
    if let Some(held) = section(manifest, at) {
        match understood(held) {
            Some(minor) if minor <= RECORD_MINOR => {}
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

/// The differences between what was recorded and what the file holds now.
fn compare(recorded: &Tree, now: &Tree) -> Vec<Changed> {
    let mut out = Vec::new();
    let differ =
        |out: &mut Vec<Changed>, track: Option<&TrackId>, field: &str, a, b: Option<&Tree>| {
            if a != b {
                out.push(Changed {
                    track: track.cloned(),
                    field: field.to_owned(),
                    recorded: Option::<&Tree>::cloned(a),
                    found: b.cloned(),
                });
            }
        };
    differ(
        &mut out,
        None,
        "movie_matrix",
        recorded.get("movie_matrix"),
        now.get("movie_matrix"),
    );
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
            differ(
                &mut out,
                Some(&track),
                field,
                held.and_then(|h| h.get(field)),
                found.get(field),
            );
        }
    }
    out
}

/// The record of the matched entry, if it may be used with the file as just
/// read. `Ok(None)`: the entry has none. The match itself is the first check
/// (only [`Manifest::match_entry`] gives a [`SameFile`]); the others follow in
/// order and the first failure is returned. Nothing is changed.
pub fn read_record(
    manifest: &Manifest,
    at: &SameFile,
    file: &FileFacts<'_>,
) -> Result<Option<Reading>, NotApplied> {
    let Some(held) = section(manifest, at) else {
        return Ok(None);
    };
    let minor = understood(held).ok_or(NotApplied::VersionUnknown)?;
    let record = parse_record(held, minor)?;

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

    // The file's own values are still those written against.
    let changed = compare(&record.written_against, &written_against(file, &found));
    if !changed.is_empty() {
        return Err(NotApplied::OutOfDate(changed));
    }

    let mut notes = Vec::new();
    if minor > RECORD_MINOR {
        notes.push(Note::NewerMinor(minor));
    }
    let unknown_members = matches!(held, Tree::Object(m)
        if m.iter().any(|(n, _)| !MEMBERS.contains(&n.as_str())));
    if unknown_members || has_unknown_fields(&record.document) {
        notes.push(Note::UnknownFieldsIgnored);
    }
    for (m, (_, one)) in record.mapping.iter().zip(&found) {
        if let (Some(recorded), Some(now)) = (m.stream_index_seen, one.stream_index) {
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
fn remove_tracks(doc: &mut VideoPresentation, gone: &BTreeSet<&TrackId>) {
    if gone.is_empty() {
        return;
    }
    doc.tracks.retain(|t| !gone.contains(&t.id));
    doc.companion_tracks.retain(|t| !gone.contains(&t.id));
    let mut lost_groups = BTreeSet::new();
    for groups in [&mut doc.alternate_groups, &mut doc.companion_groups] {
        for g in groups.iter_mut() {
            g.members.retain(|m| !gone.contains(m));
            if g.default.as_ref().is_some_and(|d| gone.contains(d)) {
                g.default = None;
            }
            if g.members.is_empty() {
                lost_groups.insert(g.id.clone());
            }
        }
        groups.retain(|g| !g.members.is_empty());
    }
    for c in &mut doc.compositions {
        c.views.retain(|v| match &v.source {
            ViewSource::Track(t) => !gone.contains(t),
            ViewSource::AlternateGroup(g) => !lost_groups.contains(g),
            _ => true,
        });
    }
    doc.compositions.retain(|c| !c.views.is_empty());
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

/// Where each planned thing lives in the output.
fn status(plan: &OutputPlan, gone: &BTreeSet<&TrackId>) -> Result<Vec<Tree>, RecordError> {
    let mut out = Vec::new();
    for p in &plan.items {
        let named = match &p.item {
            ItemRef::Track(_)
            | ItemRef::TimeMap(_)
            | ItemRef::AlternateGroup(_)
            | ItemRef::CompanionGroup(_)
            | ItemRef::Composition(_) => true,
            // These are named by position, which holds only if nothing went.
            ItemRef::Schedule { .. } | ItemRef::Link(_) => gone.is_empty(),
            _ => false,
        };
        if !named {
            continue;
        }
        let state = match p.disposition {
            Disposition::CopyNative => "native",
            Disposition::CopyTranslated => "translated",
            Disposition::KeptAsRecord => "sidecar_only",
            Disposition::Dropped(_) | Disposition::NeedsReencode => "archival_only",
            _ => "unsupported",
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
/// depends on them; they stay in `original`, which comes from the source's
/// record when it has one, else is made from the source document. Every other
/// track takes its new identifier by [`rebind`] and must be in the output.
pub fn derive_record(job: &Job<'_>) -> Result<Record, RecordError> {
    let mut document = match job.timeline {
        Timeline::Unchanged => job.source.clone(),
        Timeline::Changed { corrected } => corrected.ok_or(RecordError::TimelineChanged)?.clone(),
    };
    let gone = dropped(job.plan);
    remove_tracks(&mut document, &gone);
    let document = rebind(&document, job.new_ids)?;
    let mut record = Record::new(document, &job.output)?;
    record.status = status(job.plan, &gone)?;
    record.original = match job.source_record.and_then(|r| r.original.clone()) {
        Some(original) => Some(original),
        None => Some(Tree::Object(vec![
            ("container".into(), serde_tree(&job.plan.source)?),
            ("document".into(), document_tree(job.source)?),
        ])),
    };
    Ok(record)
}
