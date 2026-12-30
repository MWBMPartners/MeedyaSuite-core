// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.

//! Matroska and WebM track facts **into** the layout model (issue #161,
//! slice 6, issue #168). Feature `matroska`; works on the result of
//! [`crate::matroska::read_tracks`]. Calculation only.
//!
//! **Never a layout.** The format states no picture-in-picture, grid, group
//! of camera angles or link, so `compositions`, `alternate_groups`,
//! `companion_groups`, `links` and every `time_map` stay empty: two video
//! tracks may be camera angles, a 3D pair or a small picture, and the file
//! does not say which. 3D in separate tracks (`TrackCombinePlanes`) and
//! tracks "joined" in parts (`TrackJoinBlocks`) are reported **beside** the
//! document ([`MkvTranslation::stereo`], [`MkvTranslation::joined`]) because
//! the model has no word for them (adding one would raise the schema
//! version). **An app must not offer `stereo` planes as camera angles.**
//!
//! **`default: true` is common.** `FlagDefault` has the RFC default 1, so a
//! track that does not store it says `default: true`, marked `Translated`
//! with the evidence `FlagDefault (default)`. It means "may be picked
//! automatically", not "the one to pick".
//!
//! A track without a usable `TrackUID` (missing, 0 or used twice) is kept as
//! `entry-<N>`. `LanguageBCP47` always wins over `Language`; there is no
//! falling back. Withdrawn elements are reported and never translated.
//! Decision D-056.

use crate::id::{AssetId, TrackId};
use crate::labels::{read_language, CompanionKind, CompanionTrack, Stated, TrackLabels};
use crate::matroska::{DocType, MkvLayout, MkvText, MkvTrackFacts};
use crate::model::{Asset, VideoPresentation, VideoTrack};
use crate::native::{NativeTrackId, Provenance, RawField};
use crate::validate::{ModelError, MAX_LANGUAGE_BYTES, MAX_TITLE_BYTES};
use meedya_lang::{from_legacy_three_letter, Role};
use std::collections::HashMap;

/// Most notes kept; more are cut and counted in one [`MkvNote::NotesCut`].
pub const MAX_MKV_NOTES: usize = 1024;

/// Why a file could not be translated.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum MkvTranslateError {
    /// The document made was invalid (not expected).
    #[error("the document made is invalid ({} fault(s))", .0.len())]
    InvalidResult(Vec<ModelError>),
}

impl MkvTranslateError {
    /// A stable code.
    pub fn code(&self) -> &'static str {
        match self {
            Self::InvalidResult(_) => "invalid_result",
        }
    }
}

/// What a plane of a 3D track is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum PlaneKind {
    /// Left eye (0).
    LeftEye,
    /// Right eye (1).
    RightEye,
    /// Background (2).
    Background,
    /// Any other number.
    Unknown(u64),
    /// The file states no type.
    NotStated,
}

/// One plane of a track made from several tracks.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct PlaneLink {
    /// What the plane is.
    pub plane: PlaneKind,
    /// The `TrackPlaneUID` stored.
    pub uid: Option<u64>,
    /// The track it names, if one could be found.
    pub track: Option<TrackId>,
}

impl PlaneLink {
    /// A plane link.
    pub fn new(plane: PlaneKind, uid: Option<u64>, track: Option<TrackId>) -> Self {
        Self { plane, uid, track }
    }
}

/// How a track holds 3D.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum StereoKind {
    /// Both eyes in one track; `mode` is the stored `StereoMode`.
    Packed {
        /// The stored number.
        mode: u64,
    },
    /// One track per eye (`TrackCombinePlanes`), in stored order.
    Planes(Vec<PlaneLink>),
}

/// A track that says something about 3D.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct StereoTrack {
    /// The track (for planes: the one holding the list).
    pub track: TrackId,
    /// What it says.
    pub kind: StereoKind,
}

impl StereoTrack {
    /// A track that says something about 3D.
    pub fn new(track: TrackId, kind: StereoKind) -> Self {
        Self { track, kind }
    }
}

/// One part of a joined track.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct JoinedPart {
    /// The `TrackJoinUID` stored.
    pub uid: u64,
    /// The track it names, if one could be found.
    pub track: Option<TrackId>,
}

impl JoinedPart {
    /// One part.
    pub fn new(uid: u64, track: Option<TrackId>) -> Self {
        Self { uid, track }
    }
}

/// A track made of the same track in several parts (`TrackJoinBlocks`):
/// not alternatives, not a fallback, not shown together.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct JoinedTrack {
    /// The track holding the list.
    pub track: TrackId,
    /// The parts, in stored order.
    pub parts: Vec<JoinedPart>,
}

impl JoinedTrack {
    /// A joined track.
    pub fn new(track: TrackId, parts: Vec<JoinedPart>) -> Self {
        Self { track, parts }
    }
}

/// Why a track operation reference found no track.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum OperationFault {
    /// The number is missing or 0.
    NoUid,
    /// The track names itself.
    ItselfReferenced,
    /// No track has that `TrackUID`.
    MissingTrack,
    /// More than one track has that `TrackUID`.
    AmbiguousTrack,
    /// A plane must be a video track and is not.
    NotVideo,
}

impl OperationFault {
    /// A stable code.
    pub fn code(&self) -> &'static str {
        match self {
            Self::NoUid => "no_uid",
            Self::ItselfReferenced => "itself_referenced",
            Self::MissingTrack => "missing_track",
            Self::AmbiguousTrack => "ambiguous_track",
            Self::NotVideo => "not_video",
        }
    }
}

/// Something found while translating. Reported, never corrected.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum MkvNote {
    /// No usable `TrackUID` (missing, 0 or used twice): the track is kept as `entry-N`.
    TrackUidUnusable {
        /// The place in the file.
        entry: usize,
        /// The stored number.
        uid: Option<u64>,
    },
    /// `TrackNumber` missing, 0 or used twice (evidence only).
    TrackNumberUnusable {
        /// The place in the file.
        entry: usize,
        /// The stored number.
        number: Option<u64>,
    },
    /// A `TrackType` that is not video (1), audio (2) or subtitle (17): kept as "other".
    TrackTypeNotMapped {
        /// The place in the file.
        entry: usize,
        /// The stored number.
        value: Option<u64>,
    },
    /// A language element that could not be read.
    LanguageUnreadable {
        /// The place in the file.
        entry: usize,
        /// Which element.
        element: &'static str,
        /// The length of its text.
        bytes: usize,
    },
    /// A language the reader (LANG-002) gives nothing for.
    LanguageNotRecognised {
        /// The place in the file.
        entry: usize,
        /// Which element.
        element: &'static str,
        /// The text.
        value: String,
    },
    /// Both language elements are recognised and name different languages.
    LanguageFieldsDisagree {
        /// The place in the file.
        entry: usize,
    },
    /// A flag above 1: counted as not stated.
    FlagOutOfRange {
        /// The place in the file.
        entry: usize,
        /// Which element.
        element: &'static str,
        /// The stored number.
        value: u64,
    },
    /// `FlagForced` is 1 on a track that is not a subtitle: no role.
    FlagNotForThisTrack {
        /// The place in the file.
        entry: usize,
        /// Which element.
        element: &'static str,
    },
    /// A `Name` that could not be read.
    NameUnreadable {
        /// The place in the file.
        entry: usize,
        /// The length of its text.
        bytes: usize,
    },
    /// A `Name` over the title limit: no title, the name is kept as a raw field.
    NameTooLong {
        /// The place in the file.
        entry: usize,
        /// The length of its text.
        bytes: usize,
    },
    /// A `StereoMode` in a `matroska` file below version 3, where the numbers meant something else.
    StereoModeOldMeaning {
        /// The place in the file.
        entry: usize,
        /// The stored number.
        value: u64,
    },
    /// A number this reader has no word for.
    UnknownValue {
        /// The place in the file.
        entry: usize,
        /// Which element.
        element: &'static str,
        /// The stored number.
        value: u64,
    },
    /// Something a WebM file may not use.
    NotInWebm {
        /// The place in the file.
        entry: usize,
        /// Which element.
        element: &'static str,
    },
    /// A withdrawn element, never used.
    Withdrawn {
        /// The place in the file.
        entry: usize,
        /// Which element.
        element: &'static str,
    },
    /// A track operation reference that found no track.
    OperationNotLinked {
        /// The track holding the list.
        entry: usize,
        /// The number stored.
        uid: Option<u64>,
        /// Why.
        reason: OperationFault,
    },
    /// More than [`MAX_MKV_NOTES`] notes: the rest are cut.
    NotesCut {
        /// How many were left out.
        left_out: usize,
    },
}

impl MkvNote {
    /// A stable code.
    pub fn code(&self) -> &'static str {
        match self {
            Self::TrackUidUnusable { .. } => "track_uid_unusable",
            Self::TrackNumberUnusable { .. } => "track_number_unusable",
            Self::TrackTypeNotMapped { .. } => "track_type_not_mapped",
            Self::LanguageUnreadable { .. } => "language_unreadable",
            Self::LanguageNotRecognised { .. } => "language_not_recognised",
            Self::LanguageFieldsDisagree { .. } => "language_fields_disagree",
            Self::FlagOutOfRange { .. } => "flag_out_of_range",
            Self::FlagNotForThisTrack { .. } => "flag_not_for_this_track",
            Self::NameUnreadable { .. } => "name_unreadable",
            Self::NameTooLong { .. } => "name_too_long",
            Self::StereoModeOldMeaning { .. } => "stereo_mode_old_meaning",
            Self::UnknownValue { .. } => "unknown_value",
            Self::NotInWebm { .. } => "not_in_webm",
            Self::Withdrawn { .. } => "withdrawn",
            Self::OperationNotLinked { .. } => "operation_not_linked",
            Self::NotesCut { .. } => "notes_cut",
        }
    }
}

/// The document and what could not go into it.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct MkvTranslation {
    /// The layout document: tracks, companion tracks, labels. No
    /// composition, group or link is ever made.
    pub presentation: VideoPresentation,
    /// Tracks that say something about 3D, in file order.
    pub stereo: Vec<StereoTrack>,
    /// Tracks made of joined parts, in file order.
    pub joined: Vec<JoinedTrack>,
    /// Tracks with `FlagEnabled` stored as 0 (kept in the document).
    pub disabled: Vec<TrackId>,
    /// What was found, in order, at most [`MAX_MKV_NOTES`] and one `NotesCut`.
    pub notes: Vec<MkvNote>,
}

const KIND_VIDEO: u64 = 1;
const KIND_AUDIO: u64 = 2;
const KIND_SUBTITLE: u64 = 17;

fn id_for(prefix: &str, n: u64) -> Result<TrackId, MkvTranslateError> {
    // Digits and a short word: always a valid identifier.
    TrackId::new(format!("{prefix}-{n}")).map_err(|_| MkvTranslateError::InvalidResult(Vec::new()))
}

/// One flag as the file stores it.
#[derive(Clone, Copy)]
struct Flag {
    name: &'static str,
    /// `Some` when stored.
    stored: Option<u64>,
}

impl Flag {
    /// The stored value when it is 0 or 1.
    fn ok(&self) -> Option<u64> {
        self.stored.filter(|v| *v <= 1)
    }
}

fn text_of(t: &Option<MkvText>) -> Option<&str> {
    match t {
        Some(MkvText::Text(s)) => Some(s.as_str()),
        _ => None,
    }
}

fn language_label(entry: usize, t: &MkvTrackFacts, notes: &mut Vec<MkvNote>) -> Stated<String> {
    let mut evidence: Vec<RawField> = Vec::new();
    if let Some(s) = text_of(&t.language_bcp47) {
        evidence.push(RawField::new("LanguageBCP47", s));
    }
    if let Some(s) = text_of(&t.language) {
        evidence.push(RawField::new("Language", s));
    }
    let (element, used): (&'static str, Option<&MkvText>) = if t.language_bcp47.is_some() {
        ("LanguageBCP47", t.language_bcp47.as_ref())
    } else if t.language.is_some() {
        ("Language", t.language.as_ref())
    } else {
        ("Language", None)
    };
    let unreadable = |bytes: usize, notes: &mut Vec<MkvNote>, evidence: Vec<RawField>| {
        notes.push(MkvNote::LanguageUnreadable {
            entry,
            element,
            bytes,
        });
        let mut s = Stated::new("und".to_string(), Provenance::Translated);
        s.evidence = evidence;
        s
    };
    match used {
        None => {
            let mut s = read_language("Language", "eng");
            s.evidence = vec![RawField::new("Language (default)", "eng")];
            s
        }
        Some(MkvText::Unreadable { bytes }) => unreadable(*bytes, notes, evidence),
        Some(MkvText::Text(raw)) => {
            if raw.len() > MAX_LANGUAGE_BYTES {
                return unreadable(raw.len(), notes, evidence);
            }
            let tag = from_legacy_three_letter(raw);
            if tag
                .as_ref()
                .is_some_and(|t| t.tag.len() > MAX_LANGUAGE_BYTES)
            {
                return unreadable(raw.len(), notes, evidence);
            }
            if tag.is_none() {
                notes.push(MkvNote::LanguageNotRecognised {
                    entry,
                    element,
                    value: raw.clone(),
                });
            }
            let mut s = read_language(element, raw);
            s.evidence = evidence;
            // Both stored, both recognised, different primary languages.
            if element == "LanguageBCP47" {
                if let (Some(a), Some(l)) = (tag, text_of(&t.language)) {
                    if let Some(b) = from_legacy_three_letter(l) {
                        if a.tag != "und" && b.tag != "und" && a.is_ordinary() && b.is_ordinary() {
                            if let (Some(x), Some(y)) = (&a.language, &b.language) {
                                if x != y {
                                    notes.push(MkvNote::LanguageFieldsDisagree { entry });
                                }
                            }
                        }
                    }
                }
            }
            s
        }
    }
}

fn raw_fields(t: &MkvTrackFacts, native: bool, long_name: Option<&str>) -> Vec<RawField> {
    let mut raw: Vec<RawField> = Vec::new();
    let mut num = |name: &str, v: Option<u64>| {
        if let Some(v) = v {
            raw.push(RawField::new(name, v.to_string()));
        }
    };
    let st = |o: &crate::matroska::OrDefault| o.stored.then_some(o.value);
    if !native {
        num("TrackUID", t.track_uid);
    }
    num("TrackNumber", t.track_number);
    num("TrackType", t.track_type);
    if let Some(MkvText::Text(s)) = &t.codec_id {
        raw.push(RawField::new("CodecID", s.as_str()));
    }
    let mut num = |name: &str, v: Option<u64>| {
        if let Some(v) = v {
            raw.push(RawField::new(name, v.to_string()));
        }
    };
    num("FlagEnabled", st(&t.enabled));
    num("FlagDefault", st(&t.default));
    num("FlagForced", st(&t.forced));
    num("FlagHearingImpaired", t.hearing_impaired);
    num("FlagVisualImpaired", t.visual_impaired);
    num("FlagTextDescriptions", t.text_descriptions);
    num("FlagOriginal", t.original);
    num("FlagCommentary", t.commentary);
    if let Some(n) = long_name {
        raw.push(RawField::new("Name", n));
    }
    if let Some(v) = &t.video {
        let mut num = |name: &str, x: Option<u64>| {
            if let Some(x) = x {
                raw.push(RawField::new(name, x.to_string()));
            }
        };
        num("PixelWidth", v.pixel_width);
        num("PixelHeight", v.pixel_height);
        num("PixelCropTop", st(&v.crop_top));
        num("PixelCropBottom", st(&v.crop_bottom));
        num("PixelCropLeft", st(&v.crop_left));
        num("PixelCropRight", st(&v.crop_right));
        num("DisplayWidth", v.display_width);
        num("DisplayHeight", v.display_height);
        num("DisplayUnit", st(&v.display_unit));
        num("FlagInterlaced", st(&v.interlaced));
        num("FieldOrder", st(&v.field_order));
        num("StereoMode", st(&v.stereo_mode));
        num("AlphaMode", st(&v.alpha_mode));
        if v.has_projection {
            raw.push(RawField::new("Projection", "present"));
        }
    }
    if let Some(op) = &t.operation {
        if let Some(planes) = op.combine_planes.as_ref().filter(|p| !p.is_empty()) {
            let text = planes
                .iter()
                .map(|p| {
                    let q = |v: Option<u64>| v.map_or("?".to_string(), |v| v.to_string());
                    format!("{}:{}", q(p.plane_type), q(p.uid))
                })
                .collect::<Vec<_>>()
                .join(" ");
            raw.push(RawField::new("TrackCombinePlanes", text));
        }
        if let Some(joins) = op.join_blocks.as_ref().filter(|j| !j.is_empty()) {
            let text = joins
                .iter()
                .map(u64::to_string)
                .collect::<Vec<_>>()
                .join(" ");
            raw.push(RawField::new("TrackJoinBlocks", text));
        }
    }
    raw
}

/// What step 5 works out for one track.
struct Labels {
    labels: TrackLabels,
    disabled: bool,
}

fn make_labels(entry: usize, t: &MkvTrackFacts, kind: u64, notes: &mut Vec<MkvNote>) -> Labels {
    let mut labels = TrackLabels::new();
    // Language (step 4).
    labels.language = Some(language_label(entry, t, notes));
    // Flags, in raw order.
    let flags = [
        Flag {
            name: "FlagEnabled",
            stored: t.enabled.stored.then_some(t.enabled.value),
        },
        Flag {
            name: "FlagDefault",
            stored: t.default.stored.then_some(t.default.value),
        },
        Flag {
            name: "FlagForced",
            stored: t.forced.stored.then_some(t.forced.value),
        },
        Flag {
            name: "FlagHearingImpaired",
            stored: t.hearing_impaired,
        },
        Flag {
            name: "FlagVisualImpaired",
            stored: t.visual_impaired,
        },
        Flag {
            name: "FlagTextDescriptions",
            stored: t.text_descriptions,
        },
        Flag {
            name: "FlagOriginal",
            stored: t.original,
        },
        Flag {
            name: "FlagCommentary",
            stored: t.commentary,
        },
    ];
    for f in &flags {
        if let Some(v) = f.stored.filter(|v| *v > 1) {
            notes.push(MkvNote::FlagOutOfRange {
                entry,
                element: f.name,
                value: v,
            });
        }
    }
    let [enabled, default, forced, hi, vi, td, orig, comm] = flags;
    if let Some(v) = orig.ok() {
        labels.original = Some(Stated::new(v == 1, Provenance::Native));
    }
    let has_default = matches!(kind, KIND_VIDEO | KIND_AUDIO | KIND_SUBTITLE);
    if has_default {
        match (default.stored, default.ok()) {
            (_, Some(v)) => labels.default = Some(Stated::new(v == 1, Provenance::Native)),
            (None, _) => {
                let mut s = Stated::new(true, Provenance::Translated);
                s.evidence.push(RawField::new("FlagDefault (default)", "1"));
                labels.default = Some(s);
            }
            _ => {}
        }
    }
    // Title.
    match &t.name {
        Some(MkvText::Text(s)) if s.is_empty() => {}
        Some(MkvText::Text(s)) if s.len() > MAX_TITLE_BYTES => {
            notes.push(MkvNote::NameTooLong {
                entry,
                bytes: s.len(),
            });
        }
        Some(MkvText::Text(s)) => labels.title = Some(Stated::new(s.clone(), Provenance::Native)),
        Some(MkvText::Unreadable { bytes }) => notes.push(MkvNote::NameUnreadable {
            entry,
            bytes: *bytes,
        }),
        None => {}
    }
    // Roles (TRACK-010).
    let is_subtitle = kind == KIND_SUBTITLE;
    if forced.ok() == Some(1) && !is_subtitle {
        notes.push(MkvNote::FlagNotForThisTrack {
            entry,
            element: "FlagForced",
        });
    }
    let mut roles: Vec<Role> = Vec::new();
    if vi.ok() == Some(1) {
        roles.push(Role::AudioDescription);
    }
    if comm.ok() == Some(1) {
        roles.push(Role::Commentary);
    }
    if hi.ok() == Some(1) {
        roles.push(Role::Sdh);
    }
    if is_subtitle && forced.ok() == Some(1) {
        roles.push(Role::Forced);
    }
    if td.ok() == Some(1) {
        roles.push(Role::Other);
    }
    let all_zero = [hi, vi, td, comm].iter().all(|f| f.ok() == Some(0));
    if !roles.is_empty() || all_zero {
        let mut s = Stated::new(roles, Provenance::Translated);
        let used = [
            (is_subtitle, forced),
            (true, hi),
            (true, vi),
            (true, td),
            (true, comm),
        ];
        for (on, f) in used {
            if let (true, Some(v)) = (on, f.ok()) {
                s.evidence.push(RawField::new(f.name, v.to_string()));
            }
        }
        labels.roles = Some(s);
    }
    Labels {
        labels,
        disabled: enabled.ok() == Some(0),
    }
}

fn plane_kind(t: Option<u64>) -> PlaneKind {
    match t {
        Some(0) => PlaneKind::LeftEye,
        Some(1) => PlaneKind::RightEye,
        Some(2) => PlaneKind::Background,
        Some(v) => PlaneKind::Unknown(v),
        None => PlaneKind::NotStated,
    }
}

/// Translates the track facts of one file into a document, plus what the
/// model has no word for. See the module notes: no composition, group or
/// link is ever made.
///
/// # Errors
///
/// [`MkvTranslateError::InvalidResult`] if the document made is invalid
/// (not expected).
pub fn translate_matroska(
    asset: AssetId,
    layout: &MkvLayout,
) -> Result<MkvTranslation, MkvTranslateError> {
    let tracks = &layout.tracks;
    let mut uid_count: HashMap<u64, usize> = HashMap::new();
    let mut number_count: HashMap<u64, usize> = HashMap::new();
    for t in tracks {
        if let Some(u) = t.track_uid {
            *uid_count.entry(u).or_insert(0) += 1;
        }
        if let Some(n) = t.track_number {
            *number_count.entry(n).or_insert(0) += 1;
        }
    }
    let mut doc = VideoPresentation::new();
    doc.assets.push(Asset::new(asset.clone()));
    let mut notes: Vec<MkvNote> = Vec::new();
    let mut stereo: Vec<StereoTrack> = Vec::new();
    let mut disabled: Vec<TrackId> = Vec::new();
    let mut ids: Vec<TrackId> = Vec::with_capacity(tracks.len());
    let mut by_uid: HashMap<u64, usize> = HashMap::new();
    let webm = layout.doc_type == DocType::WebM;
    for (idx, t) in tracks.iter().enumerate() {
        let entry = t.entry;
        // 1. Identity.
        let usable = t
            .track_uid
            .filter(|u| *u != 0 && uid_count.get(u) == Some(&1));
        let (id, native) = match usable {
            Some(u) => {
                by_uid.insert(u, idx);
                (
                    id_for("track", u)?,
                    Some(NativeTrackId::Matroska { track_uid: u }),
                )
            }
            None => {
                notes.push(MkvNote::TrackUidUnusable {
                    entry,
                    uid: t.track_uid,
                });
                (id_for("entry", entry as u64)?, None)
            }
        };
        ids.push(id.clone());
        let number_ok = t
            .track_number
            .is_some_and(|n| n != 0 && number_count.get(&n) == Some(&1));
        if !number_ok {
            notes.push(MkvNote::TrackNumberUnusable {
                entry,
                number: t.track_number,
            });
        }
        // 2. Kind.
        let kind_no = t.track_type.unwrap_or(0);
        let kind = match t.track_type {
            Some(KIND_VIDEO) => None,
            Some(KIND_AUDIO) => Some(CompanionKind::Audio),
            Some(KIND_SUBTITLE) => Some(CompanionKind::Subtitle),
            other => {
                notes.push(MkvNote::TrackTypeNotMapped {
                    entry,
                    value: other,
                });
                Some(CompanionKind::Other)
            }
        };
        // 3. Raw fields.
        let long_name = match &t.name {
            Some(MkvText::Text(s)) if s.len() > MAX_TITLE_BYTES => Some(s.as_str()),
            _ => None,
        };
        let raw = raw_fields(t, native.is_some(), long_name);
        // 4 and 5. Labels.
        let made = make_labels(entry, t, kind_no, &mut notes);
        if made.disabled {
            disabled.push(id.clone());
        }
        // 6. 3D in one track, and the withdrawn elements.
        if let Some(v) = t.video.as_ref().filter(|_| kind.is_none()) {
            if v.stereo_mode.stored && v.stereo_mode.value != 0 {
                let mode = v.stereo_mode.value;
                if layout.doc_type == DocType::Matroska && layout.doc_type_version < 3 {
                    notes.push(MkvNote::StereoModeOldMeaning { entry, value: mode });
                } else {
                    stereo.push(StereoTrack {
                        track: id.clone(),
                        kind: StereoKind::Packed { mode },
                    });
                }
                if mode > 14 {
                    notes.push(MkvNote::UnknownValue {
                        entry,
                        element: "StereoMode",
                        value: mode,
                    });
                }
            }
        }
        if webm {
            if let Some(v) = t.video.as_ref().filter(|_| kind.is_none()) {
                if v.stereo_mode.stored && !matches!(v.stereo_mode.value, 0..=3 | 11) {
                    notes.push(MkvNote::NotInWebm {
                        entry,
                        element: "StereoMode",
                    });
                }
            }
            if t.operation.is_some() {
                notes.push(MkvNote::NotInWebm {
                    entry,
                    element: "TrackOperation",
                });
            }
        }
        for d in &t.deprecated {
            notes.push(MkvNote::Withdrawn {
                entry,
                element: d.name,
            });
        }
        // Into the document.
        match kind {
            None => {
                let mut vt = VideoTrack::new(id, asset.clone());
                vt.native_id = native;
                vt.raw = raw;
                vt.labels = Some(made.labels);
                doc.tracks.push(vt);
            }
            Some(k) => {
                let mut ct = CompanionTrack::new(id, asset.clone(), k);
                ct.native_id = native;
                ct.raw = raw;
                ct.labels = Some(made.labels);
                doc.companion_tracks.push(ct);
            }
        }
    }
    // 7. TrackOperation.
    let mut joined: Vec<JoinedTrack> = Vec::new();
    for (idx, t) in tracks.iter().enumerate() {
        let Some(op) = &t.operation else { continue };
        let entry = t.entry;
        let resolve = |uid: Option<u64>, need_video: bool| -> Result<TrackId, OperationFault> {
            let u = match uid {
                None | Some(0) => return Err(OperationFault::NoUid),
                Some(u) => u,
            };
            if t.track_uid == Some(u) {
                return Err(OperationFault::ItselfReferenced);
            }
            match uid_count.get(&u).copied().unwrap_or(0) {
                0 => return Err(OperationFault::MissingTrack),
                1 => {}
                _ => return Err(OperationFault::AmbiguousTrack),
            }
            let Some(&target) = by_uid.get(&u) else {
                return Err(OperationFault::MissingTrack);
            };
            if need_video && tracks[target].track_type != Some(KIND_VIDEO) {
                return Err(OperationFault::NotVideo);
            }
            Ok(ids[target].clone())
        };
        if let Some(planes) = op.combine_planes.as_ref().filter(|p| !p.is_empty()) {
            let mut links = Vec::with_capacity(planes.len());
            for p in planes {
                let kind = plane_kind(p.plane_type);
                if let PlaneKind::Unknown(v) = kind {
                    notes.push(MkvNote::UnknownValue {
                        entry,
                        element: "TrackPlaneType",
                        value: v,
                    });
                }
                let track = match resolve(p.uid, true) {
                    Ok(id) => Some(id),
                    Err(reason) => {
                        notes.push(MkvNote::OperationNotLinked {
                            entry,
                            uid: p.uid,
                            reason,
                        });
                        None
                    }
                };
                links.push(PlaneLink {
                    plane: kind,
                    uid: p.uid,
                    track,
                });
            }
            stereo.push(StereoTrack {
                track: ids[idx].clone(),
                kind: StereoKind::Planes(links),
            });
        }
        if let Some(parts) = op.join_blocks.as_ref().filter(|p| !p.is_empty()) {
            let mut out = Vec::with_capacity(parts.len());
            for &uid in parts {
                let track = match resolve(Some(uid), false) {
                    Ok(id) => Some(id),
                    Err(reason) => {
                        notes.push(MkvNote::OperationNotLinked {
                            entry,
                            uid: Some(uid),
                            reason,
                        });
                        None
                    }
                };
                out.push(JoinedPart { uid, track });
            }
            joined.push(JoinedTrack {
                track: ids[idx].clone(),
                parts: out,
            });
        }
    }
    let v = doc.validate();
    if !v.errors.is_empty() {
        return Err(MkvTranslateError::InvalidResult(v.errors));
    }
    if notes.len() > MAX_MKV_NOTES {
        let left_out = notes.len() - MAX_MKV_NOTES;
        notes.truncate(MAX_MKV_NOTES);
        notes.push(MkvNote::NotesCut { left_out });
    }
    Ok(MkvTranslation {
        presentation: doc,
        stereo,
        joined,
        disabled,
        notes,
    })
}
