// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.

//! What a track is *called*: its language, roles, title and default flag,
//! and the sound, subtitle and other tracks that sit beside the pictures
//! (issue #161, slice 5).
//!
//! **Not stated is not "none".** A track with no `labels`, or labels with no
//! `language` or `roles`, simply does not say; an app must not read that as
//! "no roles". `roles` with an **empty** list *is* a statement: the main
//! programme or full subtitles (TRACK-010 of the language policy). A `und`
//! language is a statement that the language is not known.
//!
//! Languages are always read through `meedya_lang::from_legacy_three_letter`
//! (LANG-002). In a document, text is kept exactly as written; nothing is
//! ever repaired, only warned about. A title is shown to people and is never
//! read for a role or a language, never treated as markup.

use crate::id::{AssetId, TrackId};
use crate::model::VideoPresentation;
use crate::native::{Mp4TrackHeader, NativeTrackId, Provenance, RawField};
use meedya_lang::{
    canonicalise, from_legacy_three_letter, LanguageItem, LanguageTag, PresentationItem,
    PresentationKind, Role, RoleItem, SelectableTrack, TrackItem, TrackType,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashSet};

type Extra = BTreeMap<String, Value>;

/// A fact, where it came from, and the file's own words for it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Stated<T> {
    /// The fact.
    pub value: T,
    /// Where it came from.
    pub provenance: Provenance,
    /// The file's own fields this was read from, as text. Not written when empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub evidence: Vec<RawField>,
}

impl<T> Stated<T> {
    /// A fact with no evidence.
    pub fn new(value: T, provenance: Provenance) -> Self {
        Self {
            value,
            provenance,
            evidence: Vec::new(),
        }
    }
}

/// What a track says about itself. Every field is "not stated" when `None`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct TrackLabels {
    /// BCP 47 text, exactly as stored (see the module notes).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<Stated<String>>,
    /// Made in this language (TRACK-020).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub original: Option<Stated<bool>>,
    /// The container's own per-track "default" flag.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<Stated<bool>>,
    /// Roles. An empty list is stated: main programme or full subtitles.
    /// Forced is `Role::Forced` only; there is no second flag.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub roles: Option<Stated<Vec<Role>>>,
    /// A title, for people. Never read for a role or a language.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<Stated<String>>,
    #[serde(flatten)]
    extra: Extra,
}

impl TrackLabels {
    /// Labels that state nothing.
    pub fn new() -> Self {
        Self {
            language: None,
            original: None,
            default: None,
            roles: None,
            title: None,
            extra: Extra::new(),
        }
    }
    /// Fields this version does not know.
    pub fn unknown_fields(&self) -> &BTreeMap<String, Value> {
        &self.extra
    }
    /// The reader's tag for the stated language (LANG-002). If the reader
    /// gives nothing: the malformed tag, kept as written; or, for well-formed
    /// text the reader does not know (`xyz`), `und`. `None` when no language
    /// is stated. Never repairs the stored text.
    pub fn language_tag(&self) -> Option<LanguageTag> {
        self.language.as_ref().map(|l| tag_of(&l.value))
    }
}

impl Default for TrackLabels {
    fn default() -> Self {
        Self::new()
    }
}

pub(crate) fn tag_of(text: &str) -> LanguageTag {
    match from_legacy_three_letter(text) {
        Some(t) => t,
        None => {
            let c = canonicalise(text);
            if c.is_malformed() {
                c
            } else {
                canonicalise("und")
            }
        }
    }
}

/// Reads a language field from a file for a reader: `value` is the
/// recognised tag, else `und`; `evidence` is `[field = raw]`; `Native` if the
/// value is the raw text, else `Translated`.
pub fn read_language(field: &str, raw: &str) -> Stated<String> {
    let value = from_legacy_three_letter(raw)
        .map(|t| t.tag)
        .unwrap_or_else(|| "und".to_string());
    let provenance = if value == raw {
        Provenance::Native
    } else {
        Provenance::Translated
    };
    let mut s = Stated::new(value, provenance);
    s.evidence.push(RawField::new(field, raw));
    s
}

/// What kind of track a companion track is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum CompanionKind {
    /// Sound.
    Audio,
    /// Subtitles or captions.
    Subtitle,
    /// Anything else (chapters, timecode and so on).
    Other,
}

/// A sound, subtitle or other track. Kept in its own list (not among the
/// video tracks) so an older reader that does not know it keeps it untouched
/// instead of mistaking it for a picture.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct CompanionTrack {
    /// Identifier, unique across video and companion tracks.
    pub id: TrackId,
    /// The asset it lives in.
    pub asset: AssetId,
    /// What kind of track.
    pub kind: CompanionKind,
    /// How the container names it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub native_id: Option<NativeTrackId>,
    /// The MP4/MOV header exactly as stored (evidence only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mp4_header: Option<Mp4TrackHeader>,
    /// Values from other containers, as text.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub raw: Vec<RawField>,
    /// Language, roles and the rest.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub labels: Option<TrackLabels>,
    #[serde(flatten)]
    extra: Extra,
}

impl CompanionTrack {
    /// A new companion track with no container facts.
    pub fn new(id: TrackId, asset: AssetId, kind: CompanionKind) -> Self {
        Self {
            id,
            asset,
            kind,
            native_id: None,
            mp4_header: None,
            raw: Vec::new(),
            labels: None,
            extra: Extra::new(),
        }
    }
    /// Fields this version does not know.
    pub fn unknown_fields(&self) -> &BTreeMap<String, Value> {
        &self.extra
    }
}

/// One companion track as the `meedya-lang` menu and choice functions see it.
/// Built by [`VideoPresentation::labelled_tracks`].
///
/// With `roles_stated` false the file does not say what the track is: a
/// commentary could be chosen as the main sound, so an app should show the
/// track as unlabelled and not as the main programme.
#[derive(Debug, Clone, PartialEq)]
pub struct LabelledTrack {
    /// The track identifier.
    pub id: String,
    /// Its kind.
    pub kind: CompanionKind,
    /// Its language (`und` when not stated or not actionable).
    pub language: LanguageTag,
    /// Its roles (empty when not stated or not actionable).
    pub roles: Vec<Role>,
    /// True when the roles (even an empty list) were stated and actionable.
    pub roles_stated: bool,
    /// Stated, actionable "original language".
    pub original: bool,
    /// A stated, actionable `true`, or the default of an actionable group.
    pub default: bool,
}

impl LanguageItem for LabelledTrack {
    fn language(&self) -> &LanguageTag {
        &self.language
    }
    fn is_original(&self) -> bool {
        self.original
    }
}
impl RoleItem for LabelledTrack {
    fn roles(&self) -> &[Role] {
        &self.roles
    }
}
impl TrackItem for LabelledTrack {
    fn track_type(&self) -> TrackType {
        match self.kind {
            CompanionKind::Audio => TrackType::Audio,
            CompanionKind::Subtitle => TrackType::Subtitle,
            CompanionKind::Other => TrackType::Other,
        }
    }
}
impl PresentationItem for LabelledTrack {
    fn kind(&self) -> Option<PresentationKind> {
        match self.kind {
            CompanionKind::Audio => Some(PresentationKind::Audio),
            CompanionKind::Subtitle => Some(PresentationKind::Subtitle),
            CompanionKind::Other => None,
        }
    }
}
impl SelectableTrack for LabelledTrack {
    type Id = String;
    fn id(&self) -> String {
        self.id.clone()
    }
    fn is_default(&self) -> bool {
        self.default
    }
}

fn actionable<T>(s: &Option<Stated<T>>) -> Option<&Stated<T>> {
    s.as_ref().filter(|s| s.provenance.is_actionable())
}

impl VideoPresentation {
    /// The companion tracks of one kind, in document order (nothing is
    /// sorted: `meedya_lang::sort_tracks` gives stored order,
    /// `sort_for_presentation` gives menu order, and they stay apart).
    /// Labels that are not stated or not actionable give `und`, no roles
    /// (`roles_stated` false) and `false`. On an unchecked, faulty document
    /// the answer may be meaningless but never panics or loops.
    pub fn labelled_tracks(&self, kind: CompanionKind) -> Vec<LabelledTrack> {
        let group_defaults: HashSet<&str> = self
            .companion_groups
            .iter()
            .filter(|g| g.provenance.is_actionable())
            .filter_map(|g| g.default.as_ref().map(|d| d.as_str()))
            .collect();
        self.companion_tracks
            .iter()
            .filter(|t| t.kind == kind)
            .map(|t| {
                let labels = t.labels.as_ref();
                let language = labels
                    .and_then(|l| actionable(&l.language))
                    .map(|l| tag_of(&l.value))
                    .unwrap_or_else(|| canonicalise("und"));
                let roles = labels.and_then(|l| actionable(&l.roles));
                let flag = |s: &Option<Stated<bool>>| actionable(s).is_some_and(|s| s.value);
                LabelledTrack {
                    id: t.id.to_string(),
                    kind: t.kind,
                    language,
                    roles: roles.map(|r| r.value.clone()).unwrap_or_default(),
                    roles_stated: roles.is_some(),
                    original: labels.is_some_and(|l| flag(&l.original)),
                    default: labels.is_some_and(|l| flag(&l.default))
                        || group_defaults.contains(t.id.as_str()),
                }
            })
            .collect()
    }
}
