// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.

//! "Same track, new number": giving a document the container identifiers of a
//! new file, for example after a remux (issue #170, plan step 1).
//!
//! Only [`VideoTrack::native_id`](crate::VideoTrack) and
//! [`CompanionTrack::native_id`](crate::CompanionTrack) change. Document
//! identifiers ([`TrackId`]) are labels and stay, even one such as `track-3`
//! whose number no longer matches the file. Container facts kept as evidence
//! (`mp4_header`, `raw`) are not rewritten: they describe the file they were
//! read from.
//!
//! The list is checked against the document only. The caller states what it
//! **read from the new file** for each track; nothing is matched by position,
//! name or size.

use crate::id::{AssetId, TrackId};
use crate::labels::CompanionKind;
use crate::model::VideoPresentation;
use crate::native::NativeTrackId;
use crate::validate::ModelError;
use std::collections::HashMap;

/// What sort of track one is: a video track, or a companion track's kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum TrackKind {
    /// Pictures.
    Video,
    /// Sound.
    Audio,
    /// Subtitles or captions.
    Subtitle,
    /// Anything else.
    Other,
}

impl TrackKind {
    /// A stable code for this kind.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Video => "video",
            Self::Audio => "audio",
            Self::Subtitle => "subtitle",
            Self::Other => "other",
        }
    }
}

impl From<CompanionKind> for TrackKind {
    fn from(kind: CompanionKind) -> Self {
        match kind {
            CompanionKind::Audio => Self::Audio,
            CompanionKind::Subtitle => Self::Subtitle,
            CompanionKind::Other => Self::Other,
        }
    }
}

/// One track of the document as it was found in the new file.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct NewTrackId {
    /// The document's track.
    pub track: TrackId,
    /// What sort of track the new file says it is.
    pub kind: TrackKind,
    /// How the new file names it.
    pub native_id: NativeTrackId,
}

impl NewTrackId {
    /// An entry.
    pub fn new(track: TrackId, kind: TrackKind, native_id: NativeTrackId) -> Self {
        Self {
            track,
            kind,
            native_id,
        }
    }
}

/// Why nothing was rebound.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum RebindError {
    /// The document itself has faults.
    #[error("the document has {} fault(s); first: {}", .0.len(), .0.first().map(|e| e.to_string()).unwrap_or_default())]
    InvalidDocument(Vec<ModelError>),
    /// A track of the document is not in the list.
    #[error("no new identifier was given for track {track}")]
    Missing {
        /// The track.
        track: TrackId,
    },
    /// The list names a track the document does not have.
    #[error("the document has no track {track}")]
    Extra {
        /// The track.
        track: TrackId,
    },
    /// The list names one track twice.
    #[error("track {track} is listed twice")]
    RepeatedTrack {
        /// The track.
        track: TrackId,
    },
    /// The new file's track is of another sort.
    #[error("track {track} is {} in the document but {} in the new file", .expected.code(), .found.code())]
    WrongKind {
        /// The track.
        track: TrackId,
        /// What the document says.
        expected: TrackKind,
        /// What the list says.
        found: TrackKind,
    },
    /// An identifier that breaks its scheme's rules.
    #[error("the new identifier for track {track} is not valid")]
    InvalidNativeId {
        /// The track.
        track: TrackId,
    },
    /// Two tracks of one asset would be named in two containers' ways, MP4 and
    /// Matroska; one file is one or the other.
    #[error("tracks {first} and {second} of one asset would mix MP4 and Matroska identifiers")]
    MixedSchemes {
        /// The track listed first.
        first: TrackId,
        /// The track listed second.
        second: TrackId,
    },
    /// Two tracks of one asset would get the same identifier.
    #[error("tracks {first} and {second} would have the same native identifier")]
    RepeatedNativeId {
        /// The track listed first.
        first: TrackId,
        /// The track listed second.
        second: TrackId,
    },
}

impl RebindError {
    /// A stable code for this kind of refusal.
    pub fn code(&self) -> &'static str {
        match self {
            Self::InvalidDocument(_) => "invalid_document",
            Self::Missing { .. } => "missing",
            Self::Extra { .. } => "extra",
            Self::RepeatedTrack { .. } => "repeated_track",
            Self::WrongKind { .. } => "wrong_kind",
            Self::InvalidNativeId { .. } => "invalid_native_id",
            Self::RepeatedNativeId { .. } => "repeated_native_id",
            Self::MixedSchemes { .. } => "mixed_schemes",
        }
    }
}

/// A copy of `doc` with every track's `native_id` replaced by the one in
/// `new_ids`. **All or nothing:** every video and companion track must be
/// listed exactly once, with the right [`TrackKind`], a valid identifier, no
/// identifier used twice within one asset, and no mix of MP4 and Matroska
/// identifiers within one asset. A track that the new file no
/// longer has must be removed from the document by the caller first.
///
/// The list is applied as a whole, so two tracks may swap identifiers. The
/// first fault in list order is reported; a missing track (in document order)
/// only when the list itself is sound.
///
/// **Known gap:** automatic track selection
/// ([`labelled_tracks`](VideoPresentation::labelled_tracks)) still breaks a
/// tie by the document's track identifier, not by the new native one, so
/// swapped identifiers do not swap which of two equal tracks is chosen.
pub fn rebind(
    doc: &VideoPresentation,
    new_ids: &[NewTrackId],
) -> Result<VideoPresentation, RebindError> {
    let faults = doc.validate().errors;
    if !faults.is_empty() {
        return Err(RebindError::InvalidDocument(faults));
    }
    // A valid document has one identifier space over both lists.
    let tracks: HashMap<&TrackId, (&AssetId, TrackKind)> = doc
        .tracks
        .iter()
        .map(|t| (&t.id, (&t.asset, TrackKind::Video)))
        .chain(
            doc.companion_tracks
                .iter()
                .map(|t| (&t.id, (&t.asset, TrackKind::from(t.kind)))),
        )
        .collect();

    let mut given: HashMap<&TrackId, &NativeTrackId> = HashMap::new();
    let mut used: HashMap<(&AssetId, &NativeTrackId), &TrackId> = HashMap::new();
    // Per asset, the first MP4 or Matroska identifier given.
    let mut schemes: HashMap<&AssetId, (bool, &TrackId)> = HashMap::new();
    for n in new_ids {
        let track = || n.track.clone();
        let Some(&(asset, kind)) = tracks.get(&n.track) else {
            return Err(RebindError::Extra { track: track() });
        };
        if given.insert(&n.track, &n.native_id).is_some() {
            return Err(RebindError::RepeatedTrack { track: track() });
        }
        if n.kind != kind {
            return Err(RebindError::WrongKind {
                track: track(),
                expected: kind,
                found: n.kind,
            });
        }
        if !n.native_id.is_valid() {
            return Err(RebindError::InvalidNativeId { track: track() });
        }
        let is_mp4 = match n.native_id {
            NativeTrackId::Mp4 { .. } => Some(true),
            NativeTrackId::Matroska { .. } => Some(false),
            _ => None,
        };
        if let Some(is_mp4) = is_mp4 {
            let &mut (first_mp4, first) = schemes.entry(asset).or_insert((is_mp4, &n.track));
            if first_mp4 != is_mp4 {
                return Err(RebindError::MixedSchemes {
                    first: first.clone(),
                    second: track(),
                });
            }
        }
        if let Some(first) = used.insert((asset, &n.native_id), &n.track) {
            return Err(RebindError::RepeatedNativeId {
                first: first.clone(),
                second: track(),
            });
        }
    }

    if let Some(missing) = doc
        .tracks
        .iter()
        .map(|t| &t.id)
        .chain(doc.companion_tracks.iter().map(|t| &t.id))
        .find(|id| !given.contains_key(id))
    {
        return Err(RebindError::Missing {
            track: missing.clone(),
        });
    }

    let mut out = doc.clone();
    for t in &mut out.tracks {
        t.native_id = given.get(&t.id).map(|n| (*n).clone());
    }
    for t in &mut out.companion_tracks {
        t.native_id = given.get(&t.id).map(|n| (*n).clone());
    }
    Ok(out)
}
