// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.

//! Checking a document. Everything wrong is reported, in document order;
//! hash maps are used throughout, never nested searches.

use crate::id::{AssetId, CompositionId, GroupId, TrackId, ViewId};
use crate::labels::{CompanionKind, CompanionTrack, Stated, TrackLabels};
use crate::links::{LinkKind, LinkTarget};
use crate::model::{Composition, VideoPresentation, ViewSource};
use crate::native::{NativeTrackId, Provenance, RawField};
use crate::rational::Rational;
use meedya_lang::Role;
use std::cmp::Ordering;
use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};

/// Most assets in a document.
pub const MAX_ASSETS: usize = 64;
/// Most tracks.
pub const MAX_TRACKS: usize = 256;
/// Most alternates groups.
pub const MAX_ALTERNATE_GROUPS: usize = 256;
/// Most compositions.
pub const MAX_COMPOSITIONS: usize = 64;
/// Most views in one composition.
pub const MAX_VIEWS_PER_COMPOSITION: usize = 64;
/// Most raw fields on one track.
pub const MAX_RAW_FIELDS_PER_TRACK: usize = 64;
/// Longest raw field name or value, in bytes.
pub const MAX_RAW_TEXT_BYTES: usize = 4096;
/// Largest canvas side, in pixels.
pub const MAX_CANVAS_SIDE: i64 = 65_536;
/// Largest size of any rectangle number (either sign).
pub const MAX_RECT_NUMBER: i64 = 1_000_000;

/// Largest size of any time number, in seconds (either sign); over three years.
pub const MAX_TIME_SECONDS: i64 = 100_000_000;
/// Most time segments on one track (equal to the most edit list entries the
/// MP4 reader accepts).
pub const MAX_TIME_SEGMENTS_PER_TRACK: usize = 4096;
/// Most shown ranges on one view.
pub const MAX_SHOWN_RANGES_PER_VIEW: usize = 1024;

/// Most companion (sound, subtitle, other) tracks.
pub const MAX_COMPANION_TRACKS: usize = 256;
/// Most companion groups.
pub const MAX_COMPANION_GROUPS: usize = 256;
/// Most links.
pub const MAX_LINKS: usize = 1024;
/// Most evidence fields on one fact or one link.
pub const MAX_EVIDENCE_FIELDS: usize = 16;
/// Most roles on one track.
pub const MAX_ROLES_PER_TRACK: usize = 16;
/// Longest title, in bytes.
pub const MAX_TITLE_BYTES: usize = 1024;
/// Longest language text, in bytes.
pub const MAX_LANGUAGE_BYTES: usize = 256;

/// A fault that makes the document unusable.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum ModelError {
    /// A count or size above its limit.
    #[error("{what}: found {found}, at most {max} allowed")]
    LimitExceeded {
        /// What was counted.
        what: &'static str,
        /// How many were found.
        found: usize,
        /// The limit.
        max: usize,
    },
    /// Two items of one kind share an identifier.
    #[error("the {kind} identifier {id:?} is used twice")]
    DuplicateId {
        /// Which kind of item.
        kind: &'static str,
        /// The identifier.
        id: String,
    },
    /// Two tracks of one asset have the same container-native identifier.
    #[error("tracks {first} and {second} of asset {asset} have the same native identifier")]
    DuplicateNativeId {
        /// The asset.
        asset: AssetId,
        /// First track.
        first: TrackId,
        /// Second track.
        second: TrackId,
    },
    /// A native identifier breaks its scheme's rules.
    #[error("track {track} has an invalid native identifier")]
    InvalidNativeId {
        /// The track.
        track: TrackId,
    },
    /// MP4 flags use more than 24 bits.
    #[error("track {track} has MP4 flags above 24 bits")]
    InvalidMp4Flags {
        /// The track.
        track: TrackId,
    },
    /// An identifier names nothing.
    #[error("{from} refers to a {kind} {id:?} that does not exist")]
    UnknownReference {
        /// Where the reference is.
        from: String,
        /// What kind of thing it should name.
        kind: &'static str,
        /// The identifier.
        id: String,
    },
    /// A group with no members.
    #[error("alternates group {group} has no members")]
    EmptyGroup {
        /// The group.
        group: GroupId,
    },
    /// A track listed twice in one group.
    #[error("track {track} is listed twice in group {group}")]
    RepeatedGroupMember {
        /// The group.
        group: GroupId,
        /// The track.
        track: TrackId,
    },
    /// A track in two groups.
    #[error("track {track} is in groups {first} and {second}")]
    TrackInSeveralGroups {
        /// The track.
        track: TrackId,
        /// First group.
        first: GroupId,
        /// Second group.
        second: GroupId,
    },
    /// A group's default is not one of its members.
    #[error("the default {track} of group {group} is not a member")]
    DefaultNotInGroup {
        /// The group.
        group: GroupId,
        /// The default track.
        track: TrackId,
    },
    /// A composition with no views.
    #[error("composition {composition} has no views")]
    EmptyComposition {
        /// The composition.
        composition: CompositionId,
    },
    /// One slot (a group, or a track outside any group) shown twice.
    #[error("composition {composition}: views {first_view} and {second_view} show the same slot")]
    SameSlotShownTwice {
        /// The composition.
        composition: CompositionId,
        /// Index of the earlier view.
        first_view: usize,
        /// Index of the later view.
        second_view: usize,
    },
    /// Two views of one composition share a view identifier. (The same
    /// identifier in two compositions is fine.)
    #[error("composition {composition}: views {first_view} and {second_view} both have the identifier {id}")]
    DuplicateViewId {
        /// The composition.
        composition: CompositionId,
        /// The identifier.
        id: ViewId,
        /// Index of the earlier view.
        first_view: usize,
        /// Index of the later view.
        second_view: usize,
    },
    /// Canvas sides must be above 0 and at most 65,536.
    #[error("composition {composition} has an invalid canvas")]
    InvalidCanvas {
        /// The composition.
        composition: CompositionId,
    },
    /// Rectangle sides must be above 0 and every number within ±1,000,000.
    #[error("composition {composition}, view {view}: invalid rectangle")]
    InvalidRect {
        /// The composition.
        composition: CompositionId,
        /// Index of the view.
        view: usize,
    },
    /// A time map with no segments.
    #[error("track {track} has a time map with no segments")]
    EmptyTimeMap {
        /// The track.
        track: TrackId,
    },
    /// A time segment that is out of range, empty, backwards, overlaps the
    /// one before or follows an open one. Once per segment.
    #[error("track {track}: invalid time segment {segment}")]
    InvalidTimeSegment {
        /// The track.
        track: TrackId,
        /// Index of the segment.
        segment: usize,
    },
    /// A view's `shown` list that is present but empty.
    #[error("composition {composition}, view {view}: the shown list is empty")]
    EmptyShown {
        /// The composition.
        composition: CompositionId,
        /// Index of the view.
        view: usize,
    },
    /// A shown range with the same faults as an invalid time segment.
    #[error("composition {composition}, view {view}: invalid shown range {range}")]
    InvalidShownRange {
        /// The composition.
        composition: CompositionId,
        /// Index of the view.
        view: usize,
        /// Index of the range.
        range: usize,
    },
    /// A role listed twice on one track. Once per track.
    #[error("track {track} lists a role twice")]
    RepeatedRole {
        /// The track.
        track: TrackId,
    },
    /// A link whose `to` is its own `from`, a group holding it, or a view
    /// showing either. (A composition that shows it is fine.)
    #[error("link {link} points at itself")]
    LinkToItself {
        /// Index of the link.
        link: usize,
    },
    /// A link whose ends are not allowed for its kind.
    #[error("link {link}: these ends are not allowed for this kind of link")]
    InvalidLinkEnds {
        /// Index of the link.
        link: usize,
    },
    /// The same `from`, `to` and `kind` twice, whatever the provenance.
    #[error("links {first} and {second} are the same link")]
    DuplicateLink {
        /// Index of the earlier link.
        first: usize,
        /// Index of the later link.
        second: usize,
    },
    /// A second `default_subtitles` or `forced_subtitles` from one track.
    #[error("links {first} and {second} give one track two targets of one kind")]
    SeveralLinkTargets {
        /// Index of the earlier link.
        first: usize,
        /// Index of the later link.
        second: usize,
    },
    /// A fallback that the composition shows as well.
    #[error("link {link}: the fallback is also shown in composition {composition}")]
    FallbackShownToo {
        /// Index of the link.
        link: usize,
        /// The first composition found.
        composition: CompositionId,
    },
    /// A link on a loop of links of one kind (`fallback_for`, `forced_subtitles`).
    #[error("link {link} is on a loop")]
    LinkCycle {
        /// Index of the link.
        link: usize,
    },
}

impl ModelError {
    /// A stable code for this kind of fault.
    pub fn code(&self) -> &'static str {
        match self {
            Self::LimitExceeded { .. } => "limit_exceeded",
            Self::DuplicateId { .. } => "duplicate_id",
            Self::DuplicateNativeId { .. } => "duplicate_native_id",
            Self::InvalidNativeId { .. } => "invalid_native_id",
            Self::InvalidMp4Flags { .. } => "invalid_mp4_flags",
            Self::UnknownReference { .. } => "unknown_reference",
            Self::EmptyGroup { .. } => "empty_group",
            Self::RepeatedGroupMember { .. } => "repeated_group_member",
            Self::TrackInSeveralGroups { .. } => "track_in_several_groups",
            Self::DefaultNotInGroup { .. } => "default_not_in_group",
            Self::EmptyComposition { .. } => "empty_composition",
            Self::SameSlotShownTwice { .. } => "same_slot_shown_twice",
            Self::DuplicateViewId { .. } => "duplicate_view_id",
            Self::InvalidCanvas { .. } => "invalid_canvas",
            Self::InvalidRect { .. } => "invalid_rect",
            Self::EmptyTimeMap { .. } => "empty_time_map",
            Self::InvalidTimeSegment { .. } => "invalid_time_segment",
            Self::EmptyShown { .. } => "empty_shown",
            Self::InvalidShownRange { .. } => "invalid_shown_range",
            Self::RepeatedRole { .. } => "repeated_role",
            Self::LinkToItself { .. } => "link_to_itself",
            Self::InvalidLinkEnds { .. } => "invalid_link_ends",
            Self::DuplicateLink { .. } => "duplicate_link",
            Self::SeveralLinkTargets { .. } => "several_link_targets",
            Self::FallbackShownToo { .. } => "fallback_shown_too",
            Self::LinkCycle { .. } => "link_cycle",
        }
    }
}

/// Something odd that does not make the document unusable.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum ModelWarning {
    /// A `Native` group whose members' MP4 headers disagree with it: they
    /// differ in asset or alternates number, or the number is 0. Never corrected.
    #[error("native group {group}: the members' MP4 headers do not agree with it")]
    NativeGroupDisagrees {
        /// The group.
        group: GroupId,
    },
    /// A view wholly outside the canvas (partly outside is fine).
    #[error("composition {composition}, view {view}: wholly outside the canvas")]
    ViewOutsideCanvas {
        /// The composition.
        composition: CompositionId,
        /// Index of the view.
        view: usize,
    },
    /// The default composition is an `Archival` or `Unknown` record.
    #[error("the default composition {composition} is a record, not an instruction")]
    DefaultNotActionable {
        /// The composition.
        composition: CompositionId,
    },
    /// Of all the tracks a composition's views can show (every member of a
    /// group), some have a time map and some do not.
    #[error("composition {composition}: only some of its tracks have timing")]
    TimingIncomplete {
        /// The composition.
        composition: CompositionId,
    },
    /// The `Native` or `Translated` time maps of a composition's tracks come
    /// from two or more assets: nothing proves the files share a zero.
    #[error("composition {composition}: its tracks' timing comes from separate files")]
    SeparateTimelines {
        /// The composition.
        composition: CompositionId,
    },
    /// The language text is nothing the language reader (LANG-002) knows.
    /// Kept exactly as written.
    #[error("track {track}: the language {value:?} is not recognised")]
    LanguageNotRecognised {
        /// The track.
        track: TrackId,
        /// The text as stored.
        value: String,
    },
    /// The language text is read as a different (canonical) tag.
    #[error("track {track}: the language {value:?} is better written {canonical:?}")]
    LanguageNotCanonical {
        /// The track.
        track: TrackId,
        /// The text as stored.
        value: String,
        /// The canonical tag.
        canonical: String,
    },
    /// The language text is a tag with notes (for example an unregistered region).
    #[error("track {track}: the language {value:?} is doubtful")]
    LanguageDoubt {
        /// The track.
        track: TrackId,
        /// The text as stored.
        value: String,
    },
    /// A companion group whose members are of more than one kind.
    #[error("companion group {group} holds more than one kind of track")]
    MixedCompanionGroup {
        /// The group.
        group: GroupId,
    },
    /// A companion group's default is stated `false`, or another member is
    /// stated `true`.
    #[error("companion group {group}: its default disagrees with the members' own flags")]
    DefaultDisagrees {
        /// The group.
        group: GroupId,
    },
    /// Roles are stated, but without the role the link implies.
    #[error("link {link}: the track's roles do not include the role this link implies")]
    RoleDisagreesWithLink {
        /// Index of the link.
        link: usize,
    },
}

impl ModelWarning {
    /// A stable code for this kind of warning.
    pub fn code(&self) -> &'static str {
        match self {
            Self::NativeGroupDisagrees { .. } => "native_group_disagrees",
            Self::ViewOutsideCanvas { .. } => "view_outside_canvas",
            Self::DefaultNotActionable { .. } => "default_not_actionable",
            Self::TimingIncomplete { .. } => "timing_incomplete",
            Self::SeparateTimelines { .. } => "separate_timelines",
            Self::LanguageNotRecognised { .. } => "language_not_recognised",
            Self::LanguageNotCanonical { .. } => "language_not_canonical",
            Self::LanguageDoubt { .. } => "language_doubt",
            Self::MixedCompanionGroup { .. } => "mixed_companion_group",
            Self::DefaultDisagrees { .. } => "default_disagrees",
            Self::RoleDisagreesWithLink { .. } => "role_disagrees_with_link",
        }
    }
}

/// Everything found by [`VideoPresentation::validate`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct Validation {
    /// Faults, in document order.
    pub errors: Vec<ModelError>,
    /// Warnings, in document order.
    pub warnings: Vec<ModelWarning>,
}

impl Validation {
    /// True when there are no errors (warnings are allowed).
    pub fn is_ok(&self) -> bool {
        self.errors.is_empty()
    }
}

#[derive(Hash, PartialEq, Eq)]
enum Slot<'a> {
    Group(&'a str),
    Track(&'a str),
}

fn limit(errors: &mut Vec<ModelError>, what: &'static str, found: usize, max: usize) {
    if found > max {
        errors.push(ModelError::LimitExceeded { what, found, max });
    }
}

fn check_limits(doc: &VideoPresentation) -> Vec<ModelError> {
    let mut e = Vec::new();
    limit(&mut e, "assets", doc.assets.len(), MAX_ASSETS);
    limit(&mut e, "tracks", doc.tracks.len(), MAX_TRACKS);
    limit(
        &mut e,
        "alternate groups",
        doc.alternate_groups.len(),
        MAX_ALTERNATE_GROUPS,
    );
    limit(
        &mut e,
        "compositions",
        doc.compositions.len(),
        MAX_COMPOSITIONS,
    );
    for c in &doc.compositions {
        limit(
            &mut e,
            "views in a composition",
            c.views.len(),
            MAX_VIEWS_PER_COMPOSITION,
        );
        for v in &c.views {
            if let Some(s) = &v.shown {
                limit(
                    &mut e,
                    "shown ranges on a view",
                    s.len(),
                    MAX_SHOWN_RANGES_PER_VIEW,
                );
            }
        }
    }
    for t in &doc.tracks {
        if let Some(m) = &t.time_map {
            limit(
                &mut e,
                "time segments on a track",
                m.segments.len(),
                MAX_TIME_SEGMENTS_PER_TRACK,
            );
        }
        limit(
            &mut e,
            "raw fields on a track",
            t.raw.len(),
            MAX_RAW_FIELDS_PER_TRACK,
        );
        for f in &t.raw {
            limit(
                &mut e,
                "raw field name bytes",
                f.name.len(),
                MAX_RAW_TEXT_BYTES,
            );
            limit(
                &mut e,
                "raw field value bytes",
                f.value.len(),
                MAX_RAW_TEXT_BYTES,
            );
        }
        if let Some(l) = &t.labels {
            limit_labels(&mut e, l);
        }
    }
    limit(
        &mut e,
        "companion tracks",
        doc.companion_tracks.len(),
        MAX_COMPANION_TRACKS,
    );
    limit(
        &mut e,
        "companion groups",
        doc.companion_groups.len(),
        MAX_COMPANION_GROUPS,
    );
    limit(&mut e, "links", doc.links.len(), MAX_LINKS);
    for t in &doc.companion_tracks {
        limit(
            &mut e,
            "raw fields on a track",
            t.raw.len(),
            MAX_RAW_FIELDS_PER_TRACK,
        );
        limit_fields(&mut e, &t.raw);
        if let Some(l) = &t.labels {
            limit_labels(&mut e, l);
        }
    }
    for l in &doc.links {
        limit_evidence(&mut e, &l.evidence);
    }
    e
}

fn limit_fields(e: &mut Vec<ModelError>, fields: &[RawField]) {
    for f in fields {
        limit(e, "raw field name bytes", f.name.len(), MAX_RAW_TEXT_BYTES);
        limit(
            e,
            "raw field value bytes",
            f.value.len(),
            MAX_RAW_TEXT_BYTES,
        );
    }
}

fn limit_evidence(e: &mut Vec<ModelError>, evidence: &[RawField]) {
    limit(e, "evidence fields", evidence.len(), MAX_EVIDENCE_FIELDS);
    limit_fields(e, evidence);
}

fn limit_labels(e: &mut Vec<ModelError>, l: &TrackLabels) {
    if let Some(s) = &l.language {
        limit(e, "language bytes", s.value.len(), MAX_LANGUAGE_BYTES);
        limit_evidence(e, &s.evidence);
    }
    if let Some(s) = &l.original {
        limit_evidence(e, &s.evidence);
    }
    if let Some(s) = &l.default {
        limit_evidence(e, &s.evidence);
    }
    if let Some(s) = &l.roles {
        limit(e, "roles on a track", s.value.len(), MAX_ROLES_PER_TRACK);
        limit_evidence(e, &s.evidence);
    }
    if let Some(s) = &l.title {
        limit(e, "title bytes", s.value.len(), MAX_TITLE_BYTES);
        limit_evidence(e, &s.evidence);
    }
}

/// Checks one track's labels: a repeated role (error) and the language
/// (warnings). Text is never repaired.
fn check_labels(
    track: &TrackId,
    labels: &Option<TrackLabels>,
    errors: &mut Vec<ModelError>,
    warnings: &mut Vec<ModelWarning>,
) {
    let Some(l) = labels else { return };
    if let Some(r) = &l.roles {
        let mut seen: HashSet<Role> = HashSet::new();
        if r.value.iter().any(|x| !seen.insert(*x)) {
            errors.push(ModelError::RepeatedRole {
                track: track.clone(),
            });
        }
    }
    if let Some(Stated { value, .. }) = &l.language {
        match meedya_lang::from_legacy_three_letter(value) {
            None => warnings.push(ModelWarning::LanguageNotRecognised {
                track: track.clone(),
                value: value.clone(),
            }),
            Some(t) if t.tag != *value => warnings.push(ModelWarning::LanguageNotCanonical {
                track: track.clone(),
                value: value.clone(),
                canonical: t.tag,
            }),
            Some(t) if !t.notes.is_empty() => warnings.push(ModelWarning::LanguageDoubt {
                track: track.clone(),
                value: value.clone(),
            }),
            Some(_) => {}
        }
    }
}

fn canvas_ok(c: &Composition) -> bool {
    let ok = |r: &crate::rational::Rational| r.is_positive() && r.at_most(MAX_CANVAS_SIDE);
    ok(&c.canvas.width) && ok(&c.canvas.height)
}

fn rect_ok(r: &crate::model::Rect) -> bool {
    r.width.is_positive()
        && r.height.is_positive()
        && [r.x, r.y, r.width, r.height]
            .iter()
            .all(|n| n.abs_at_most(MAX_RECT_NUMBER))
}

impl VideoPresentation {
    /// Checks the whole document and reports every fault and warning, in
    /// document order. If a count limit is exceeded, only those faults are
    /// returned.
    pub fn validate(&self) -> Validation {
        let mut out = Validation {
            errors: check_limits(self),
            warnings: Vec::new(),
        };
        if !out.errors.is_empty() {
            return out;
        }
        let (errors, warnings) = (&mut out.errors, &mut out.warnings);

        // Assets.
        let mut assets: HashSet<&str> = HashSet::new();
        for a in &self.assets {
            if !assets.insert(a.id.as_str()) {
                errors.push(ModelError::DuplicateId {
                    kind: "asset",
                    id: a.id.to_string(),
                });
            }
        }

        // Tracks.
        let mut tracks: HashMap<&str, &crate::model::VideoTrack> = HashMap::new();
        let mut natives: HashMap<(&str, &NativeTrackId), &TrackId> = HashMap::new();
        for t in &self.tracks {
            if let Entry::Vacant(v) = tracks.entry(t.id.as_str()) {
                v.insert(t);
            } else {
                errors.push(ModelError::DuplicateId {
                    kind: "track",
                    id: t.id.to_string(),
                });
            }
            if !assets.contains(t.asset.as_str()) {
                errors.push(ModelError::UnknownReference {
                    from: format!("track {}", t.id),
                    kind: "asset",
                    id: t.asset.to_string(),
                });
            }
            if let Some(n) = &t.native_id {
                if !n.is_valid() {
                    errors.push(ModelError::InvalidNativeId {
                        track: t.id.clone(),
                    });
                } else {
                    match natives.entry((t.asset.as_str(), n)) {
                        Entry::Occupied(o) => errors.push(ModelError::DuplicateNativeId {
                            asset: t.asset.clone(),
                            first: (*o.get()).clone(),
                            second: t.id.clone(),
                        }),
                        Entry::Vacant(v) => {
                            v.insert(&t.id);
                        }
                    }
                }
            }
            if let Some(h) = &t.mp4_header {
                if h.flags > 0x00FF_FFFF {
                    errors.push(ModelError::InvalidMp4Flags {
                        track: t.id.clone(),
                    });
                }
            }
            if let Some(m) = &t.time_map {
                if m.segments.is_empty() {
                    errors.push(ModelError::EmptyTimeMap {
                        track: t.id.clone(),
                    });
                }
                let spans = m
                    .segments
                    .iter()
                    .map(|s| (s.start, s.end, Some(s.source_start)));
                for segment in bad_spans(spans) {
                    errors.push(ModelError::InvalidTimeSegment {
                        track: t.id.clone(),
                        segment,
                    });
                }
            }
            check_labels(&t.id, &t.labels, errors, warnings);
        }

        // Alternates groups.
        let mut groups: HashSet<&str> = HashSet::new();
        let mut track_group: HashMap<&str, &GroupId> = HashMap::new();
        for g in &self.alternate_groups {
            if !groups.insert(g.id.as_str()) {
                errors.push(ModelError::DuplicateId {
                    kind: "alternate group",
                    id: g.id.to_string(),
                });
            }
            if g.members.is_empty() {
                errors.push(ModelError::EmptyGroup {
                    group: g.id.clone(),
                });
            }
            let mut seen: HashSet<&str> = HashSet::new();
            for m in &g.members {
                if !tracks.contains_key(m.as_str()) {
                    errors.push(ModelError::UnknownReference {
                        from: format!("group {}", g.id),
                        kind: "track",
                        id: m.to_string(),
                    });
                } else if !seen.insert(m.as_str()) {
                    errors.push(ModelError::RepeatedGroupMember {
                        group: g.id.clone(),
                        track: m.clone(),
                    });
                } else {
                    match track_group.entry(m.as_str()) {
                        Entry::Occupied(o) => errors.push(ModelError::TrackInSeveralGroups {
                            track: m.clone(),
                            first: (*o.get()).clone(),
                            second: g.id.clone(),
                        }),
                        Entry::Vacant(v) => {
                            v.insert(&g.id);
                        }
                    }
                }
            }
            if let Some(d) = &g.default {
                if !tracks.contains_key(d.as_str()) {
                    errors.push(ModelError::UnknownReference {
                        from: format!("group {} default", g.id),
                        kind: "track",
                        id: d.to_string(),
                    });
                } else if !g.members.contains(d) {
                    errors.push(ModelError::DefaultNotInGroup {
                        group: g.id.clone(),
                        track: d.clone(),
                    });
                }
            }
            if g.provenance == crate::native::Provenance::Native
                && native_group_disagrees(g, &tracks)
            {
                warnings.push(ModelWarning::NativeGroupDisagrees {
                    group: g.id.clone(),
                });
            }
        }

        // Compositions.
        let mut comps: HashMap<&str, &Composition> = HashMap::new();
        for c in &self.compositions {
            if let Entry::Vacant(v) = comps.entry(c.id.as_str()) {
                v.insert(c);
            } else {
                errors.push(ModelError::DuplicateId {
                    kind: "composition",
                    id: c.id.to_string(),
                });
            }
            let canvas_valid = canvas_ok(c);
            if !canvas_valid {
                errors.push(ModelError::InvalidCanvas {
                    composition: c.id.clone(),
                });
            }
            if c.views.is_empty() {
                errors.push(ModelError::EmptyComposition {
                    composition: c.id.clone(),
                });
            }
            let mut slots: HashMap<Slot<'_>, usize> = HashMap::new();
            let mut view_ids: HashMap<&str, usize> = HashMap::new();
            for (i, v) in c.views.iter().enumerate() {
                if let Some(id) = &v.id {
                    match view_ids.entry(id.as_str()) {
                        Entry::Occupied(o) => errors.push(ModelError::DuplicateViewId {
                            composition: c.id.clone(),
                            id: id.clone(),
                            first_view: *o.get(),
                            second_view: i,
                        }),
                        Entry::Vacant(e) => {
                            e.insert(i);
                        }
                    }
                }
                let slot = match &v.source {
                    ViewSource::Track(t) => {
                        if tracks.contains_key(t.as_str()) {
                            Some(match track_group.get(t.as_str()) {
                                Some(g) => Slot::Group(g.as_str()),
                                None => Slot::Track(t.as_str()),
                            })
                        } else {
                            errors.push(ModelError::UnknownReference {
                                from: format!("composition {} view {}", c.id, i),
                                kind: "track",
                                id: t.to_string(),
                            });
                            None
                        }
                    }
                    ViewSource::AlternateGroup(g) => {
                        if groups.contains(g.as_str()) {
                            Some(Slot::Group(g.as_str()))
                        } else {
                            errors.push(ModelError::UnknownReference {
                                from: format!("composition {} view {}", c.id, i),
                                kind: "alternate group",
                                id: g.to_string(),
                            });
                            None
                        }
                    }
                };
                if let Some(slot) = slot {
                    match slots.entry(slot) {
                        Entry::Occupied(o) => errors.push(ModelError::SameSlotShownTwice {
                            composition: c.id.clone(),
                            first_view: *o.get(),
                            second_view: i,
                        }),
                        Entry::Vacant(v) => {
                            v.insert(i);
                        }
                    }
                }
                let rect_valid = rect_ok(&v.rect);
                if !rect_valid {
                    errors.push(ModelError::InvalidRect {
                        composition: c.id.clone(),
                        view: i,
                    });
                } else if canvas_valid && wholly_outside(c, &v.rect) {
                    warnings.push(ModelWarning::ViewOutsideCanvas {
                        composition: c.id.clone(),
                        view: i,
                    });
                }
                if let Some(shown) = &v.shown {
                    if shown.is_empty() {
                        errors.push(ModelError::EmptyShown {
                            composition: c.id.clone(),
                            view: i,
                        });
                    }
                    for range in bad_spans(shown.iter().map(|r| (r.start, r.end, None))) {
                        errors.push(ModelError::InvalidShownRange {
                            composition: c.id.clone(),
                            view: i,
                            range,
                        });
                    }
                }
            }
            timing_warnings(c, &tracks, &self.alternate_groups, warnings);
        }

        // Default composition.
        if let Some(d) = &self.default_composition {
            match comps.get(d.as_str()) {
                None => errors.push(ModelError::UnknownReference {
                    from: "default_composition".to_string(),
                    kind: "composition",
                    id: d.to_string(),
                }),
                Some(c) if !c.provenance.is_actionable() => {
                    warnings.push(ModelWarning::DefaultNotActionable {
                        composition: c.id.clone(),
                    });
                }
                Some(_) => {}
            }
        }

        let mut ctx = Ctx {
            doc: self,
            assets: &assets,
            tracks: &tracks,
            groups: &groups,
            track_group: &track_group,
            comps: &comps,
            natives,
        };
        check_companions(&mut ctx, errors, warnings);
        out
    }
}

/// Indices of the spans that break the time rules: a number beyond
/// ±`MAX_TIME_SECONDS`; `end <= start`; a start before the previous span's end;
/// or an open previous span. Touching is fine.
fn bad_spans(
    spans: impl Iterator<Item = (Rational, Option<Rational>, Option<Rational>)>,
) -> Vec<usize> {
    let ok = |r: &Rational| r.abs_at_most(MAX_TIME_SECONDS);
    let mut bad = Vec::new();
    let mut prev: Option<Option<Rational>> = None;
    for (i, (start, end, source)) in spans.enumerate() {
        let mut fault = !ok(&start) || end.as_ref().is_some_and(|e| !ok(e) || *e <= start);
        fault |= source.as_ref().is_some_and(|s| !ok(s));
        match prev {
            Some(None) => fault = true,
            Some(Some(p)) if start < p => fault = true,
            _ => {}
        }
        if fault {
            bad.push(i);
        }
        prev = Some(end);
    }
    bad
}

/// The two timing warnings for one composition, in order.
fn timing_warnings(
    c: &Composition,
    tracks: &HashMap<&str, &crate::model::VideoTrack>,
    groups: &[crate::model::AlternateGroup],
    warnings: &mut Vec<ModelWarning>,
) {
    let mut seen: HashSet<&str> = HashSet::new();
    let mut shown: Vec<&crate::model::VideoTrack> = Vec::new();
    let mut add = |id: &crate::id::TrackId| {
        if let Some(t) = tracks.get(id.as_str()) {
            if seen.insert(t.id.as_str()) {
                shown.push(t);
            }
        }
    };
    for v in &c.views {
        match &v.source {
            ViewSource::Track(t) => add(t),
            ViewSource::AlternateGroup(g) => {
                if let Some(group) = groups.iter().find(|x| x.id == *g) {
                    group.members.iter().for_each(&mut add);
                }
            }
        }
    }
    let with = shown.iter().filter(|t| t.time_map.is_some()).count();
    if with > 0 && with < shown.len() {
        warnings.push(ModelWarning::TimingIncomplete {
            composition: c.id.clone(),
        });
    }
    let assets: HashSet<&str> = shown
        .iter()
        .filter(|t| {
            t.time_map.as_ref().is_some_and(|m| {
                matches!(m.provenance, Provenance::Native | Provenance::Translated)
            })
        })
        .map(|t| t.asset.as_str())
        .collect();
    if assets.len() >= 2 {
        warnings.push(ModelWarning::SeparateTimelines {
            composition: c.id.clone(),
        });
    }
}

fn native_group_disagrees(
    g: &crate::model::AlternateGroup,
    tracks: &HashMap<&str, &crate::model::VideoTrack>,
) -> bool {
    let mut first: Option<(&str, i16)> = None;
    for m in &g.members {
        let Some(t) = tracks.get(m.as_str()) else {
            continue;
        };
        let Some(h) = &t.mp4_header else { continue };
        if h.alternate_group == 0 {
            return true;
        }
        match first {
            None => first = Some((t.asset.as_str(), h.alternate_group)),
            Some((asset, num)) => {
                if asset != t.asset.as_str() || num != h.alternate_group {
                    return true;
                }
            }
        }
    }
    false
}

fn wholly_outside(c: &Composition, r: &crate::model::Rect) -> bool {
    use crate::rational::Rational;
    let zero = Rational::from_integer(0);
    // Right edge at or before 0, left edge at or past the canvas width; same
    // for the vertical axis. `None` (cannot be worked out) means no warning.
    let left_of = r.x.cmp_sum(&r.width, &zero).map(|o| o != Ordering::Greater);
    let right_of = Some(r.x >= c.canvas.width);
    let above =
        r.y.cmp_sum(&r.height, &zero)
            .map(|o| o != Ordering::Greater);
    let below = Some(r.y >= c.canvas.height);
    [left_of, right_of, above, below]
        .into_iter()
        .any(|b| b == Some(true))
}

// ------------------------------------------------- companions and links

/// What the first part of `validate` found, for the companion checks.
struct Ctx<'a> {
    doc: &'a VideoPresentation,
    assets: &'a HashSet<&'a str>,
    tracks: &'a HashMap<&'a str, &'a crate::model::VideoTrack>,
    /// Video alternates group identifiers.
    groups: &'a HashSet<&'a str>,
    /// Video track to its video group.
    track_group: &'a HashMap<&'a str, &'a GroupId>,
    comps: &'a HashMap<&'a str, &'a Composition>,
    natives: HashMap<(&'a str, &'a NativeTrackId), &'a TrackId>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum TKind {
    Video,
    Audio,
    Subtitle,
    Other,
}

/// What a link's `to` turned out to name.
enum ToRef {
    Track(TKind),
    Group,
    View,
    Composition,
}

fn check_companions(
    ctx: &mut Ctx<'_>,
    errors: &mut Vec<ModelError>,
    warnings: &mut Vec<ModelWarning>,
) {
    let doc = ctx.doc;
    // Companion tracks.
    let mut companions: HashMap<&str, &CompanionTrack> = HashMap::new();
    for t in &doc.companion_tracks {
        if ctx.tracks.contains_key(t.id.as_str()) || companions.contains_key(t.id.as_str()) {
            errors.push(ModelError::DuplicateId {
                kind: "track",
                id: t.id.to_string(),
            });
        } else {
            companions.insert(t.id.as_str(), t);
        }
        if !ctx.assets.contains(t.asset.as_str()) {
            errors.push(ModelError::UnknownReference {
                from: format!("track {}", t.id),
                kind: "asset",
                id: t.asset.to_string(),
            });
        }
        if let Some(n) = &t.native_id {
            if !n.is_valid() {
                errors.push(ModelError::InvalidNativeId {
                    track: t.id.clone(),
                });
            } else {
                match ctx.natives.entry((t.asset.as_str(), n)) {
                    Entry::Occupied(o) => errors.push(ModelError::DuplicateNativeId {
                        asset: t.asset.clone(),
                        first: (*o.get()).clone(),
                        second: t.id.clone(),
                    }),
                    Entry::Vacant(v) => {
                        v.insert(&t.id);
                    }
                }
            }
        }
        if let Some(h) = &t.mp4_header {
            if h.flags > 0x00FF_FFFF {
                errors.push(ModelError::InvalidMp4Flags {
                    track: t.id.clone(),
                });
            }
        }
        check_labels(&t.id, &t.labels, errors, warnings);
    }

    // Companion groups.
    let mut group_ids: HashSet<&str> = ctx.groups.clone();
    let mut member_group: HashMap<&str, &GroupId> = HashMap::new();
    for g in &doc.companion_groups {
        if !group_ids.insert(g.id.as_str()) {
            errors.push(ModelError::DuplicateId {
                kind: "alternate group",
                id: g.id.to_string(),
            });
        }
        if g.members.is_empty() {
            errors.push(ModelError::EmptyGroup {
                group: g.id.clone(),
            });
        }
        let mut seen: HashSet<&str> = HashSet::new();
        for m in &g.members {
            if !companions.contains_key(m.as_str()) {
                errors.push(ModelError::UnknownReference {
                    from: format!("group {}", g.id),
                    kind: "companion track",
                    id: m.to_string(),
                });
            } else if !seen.insert(m.as_str()) {
                errors.push(ModelError::RepeatedGroupMember {
                    group: g.id.clone(),
                    track: m.clone(),
                });
            } else {
                match member_group.entry(m.as_str()) {
                    Entry::Occupied(o) => errors.push(ModelError::TrackInSeveralGroups {
                        track: m.clone(),
                        first: (*o.get()).clone(),
                        second: g.id.clone(),
                    }),
                    Entry::Vacant(v) => {
                        v.insert(&g.id);
                    }
                }
            }
        }
        if let Some(d) = &g.default {
            if !companions.contains_key(d.as_str()) {
                errors.push(ModelError::UnknownReference {
                    from: format!("group {} default", g.id),
                    kind: "companion track",
                    id: d.to_string(),
                });
            } else if !g.members.contains(d) {
                errors.push(ModelError::DefaultNotInGroup {
                    group: g.id.clone(),
                    track: d.clone(),
                });
            }
        }
        if g.provenance == Provenance::Native && companion_group_disagrees(g, &companions) {
            warnings.push(ModelWarning::NativeGroupDisagrees {
                group: g.id.clone(),
            });
        }
        let mut kinds: Vec<CompanionKind> = Vec::new();
        for m in &g.members {
            if let Some(t) = companions.get(m.as_str()) {
                if !kinds.contains(&t.kind) {
                    kinds.push(t.kind);
                }
            }
        }
        if kinds.len() > 1 {
            warnings.push(ModelWarning::MixedCompanionGroup {
                group: g.id.clone(),
            });
        }
        if let Some(d) = &g.default {
            let flag = |id: &TrackId| {
                companions
                    .get(id.as_str())
                    .and_then(|t| t.labels.as_ref())
                    .and_then(|l| l.default.as_ref())
                    .map(|s| s.value)
            };
            let default_false = flag(d) == Some(false);
            let other_true = g.members.iter().any(|m| m != d && flag(m) == Some(true));
            if default_false || other_true {
                warnings.push(ModelWarning::DefaultDisagrees {
                    group: g.id.clone(),
                });
            }
        }
    }

    check_links(ctx, &companions, errors, warnings);
}

fn companion_group_disagrees(
    g: &crate::model::AlternateGroup,
    companions: &HashMap<&str, &CompanionTrack>,
) -> bool {
    let mut first: Option<(&str, i16)> = None;
    for m in &g.members {
        let Some(t) = companions.get(m.as_str()) else {
            continue;
        };
        let Some(h) = &t.mp4_header else { continue };
        if h.alternate_group == 0 {
            return true;
        }
        match first {
            None => first = Some((t.asset.as_str(), h.alternate_group)),
            Some((asset, num)) => {
                if asset != t.asset.as_str() || num != h.alternate_group {
                    return true;
                }
            }
        }
    }
    false
}

/// Does the view's source show this video track (itself, or through its group)?
fn shows(ctx: &Ctx<'_>, source: &ViewSource, track: &str) -> bool {
    match source {
        ViewSource::Track(t) => t.as_str() == track,
        ViewSource::AlternateGroup(g) => ctx
            .track_group
            .get(track)
            .is_some_and(|tg| tg.as_str() == g.as_str()),
    }
}

fn source_id(s: &ViewSource) -> String {
    match s {
        ViewSource::Track(t) => t.to_string(),
        ViewSource::AlternateGroup(g) => g.to_string(),
    }
}

fn is_picture(t: &ToRef) -> bool {
    matches!(
        t,
        ToRef::Track(TKind::Video) | ToRef::Group | ToRef::View | ToRef::Composition
    )
}

fn ends_allowed(kind: LinkKind, from: TKind, to: &ToRef) -> bool {
    let picture = is_picture(to);
    let audio = matches!(to, ToRef::Track(TKind::Audio));
    let subtitle = matches!(to, ToRef::Track(TKind::Subtitle));
    match kind {
        LinkKind::SoundFor | LinkKind::AudioDescriptionOf => from == TKind::Audio && picture,
        LinkKind::SubtitlesFor => from == TKind::Subtitle && (picture || audio),
        LinkKind::CommentaryOn => {
            matches!(from, TKind::Audio | TKind::Subtitle | TKind::Video) && (picture || audio)
        }
        LinkKind::SignLanguageFor => from == TKind::Video && (picture || audio),
        LinkKind::DefaultSubtitles => from == TKind::Audio && subtitle,
        LinkKind::ForcedSubtitles => from == TKind::Subtitle && subtitle,
        LinkKind::FallbackFor => match to {
            ToRef::Track(k) => {
                matches!(from, TKind::Audio | TKind::Subtitle | TKind::Video) && *k == from
            }
            ToRef::Composition => from == TKind::Video,
            _ => false,
        },
    }
}

fn check_links(
    ctx: &Ctx<'_>,
    companions: &HashMap<&str, &CompanionTrack>,
    errors: &mut Vec<ModelError>,
    warnings: &mut Vec<ModelWarning>,
) {
    let doc = ctx.doc;
    if doc.links.is_empty() {
        return;
    }
    let mut kinds: HashMap<&str, TKind> = HashMap::new();
    let mut labels: HashMap<&str, &TrackLabels> = HashMap::new();
    for (id, t) in ctx.tracks {
        kinds.insert(id, TKind::Video);
        if let Some(l) = &t.labels {
            labels.insert(id, l);
        }
    }
    for (id, t) in companions {
        kinds.entry(id).or_insert(match t.kind {
            CompanionKind::Audio => TKind::Audio,
            CompanionKind::Subtitle => TKind::Subtitle,
            CompanionKind::Other => TKind::Other,
        });
        if let Some(l) = &t.labels {
            labels.entry(id).or_insert(l);
        }
    }
    let group_members: HashMap<&str, &Vec<TrackId>> = doc
        .alternate_groups
        .iter()
        .map(|g| (g.id.as_str(), &g.members))
        .collect();

    let mut ok = vec![false; doc.links.len()];
    let mut seen_same: HashMap<(&str, &LinkTarget, LinkKind), usize> = HashMap::new();
    let mut seen_target: HashMap<(&str, LinkKind), usize> = HashMap::new();
    for (i, l) in doc.links.iter().enumerate() {
        // Unknown ends: both are reported.
        let from_kind = kinds.get(l.from.as_str()).copied();
        let mut bad = false;
        if from_kind.is_none() {
            errors.push(ModelError::UnknownReference {
                from: format!("link {i} from"),
                kind: "track",
                id: l.from.to_string(),
            });
            bad = true;
        }
        let unknown_to = |errors: &mut Vec<ModelError>, kind: &'static str, id: String| {
            errors.push(ModelError::UnknownReference {
                from: format!("link {i} to"),
                kind,
                id,
            });
        };
        let to_ref: Option<ToRef> = match &l.to {
            LinkTarget::Track(t) => match kinds.get(t.as_str()) {
                Some(k) => Some(ToRef::Track(*k)),
                None => {
                    unknown_to(errors, "track", t.to_string());
                    None
                }
            },
            LinkTarget::AlternateGroup(g) => {
                if ctx.groups.contains(g.as_str()) {
                    Some(ToRef::Group)
                } else {
                    unknown_to(errors, "alternate group", g.to_string());
                    None
                }
            }
            LinkTarget::Composition(c) => {
                if ctx.comps.contains_key(c.as_str()) {
                    Some(ToRef::Composition)
                } else {
                    unknown_to(errors, "composition", c.to_string());
                    None
                }
            }
            LinkTarget::View {
                composition,
                source,
            } => match ctx.comps.get(composition.as_str()) {
                None => {
                    unknown_to(errors, "composition", composition.to_string());
                    None
                }
                Some(c) => {
                    if c.views.iter().any(|v| v.source == *source) {
                        Some(ToRef::View)
                    } else {
                        unknown_to(errors, "view", source_id(source));
                        None
                    }
                }
            },
        };
        let (Some(from_kind), Some(to_ref), false) = (from_kind, to_ref, bad) else {
            continue;
        };

        // Itself.
        let from = l.from.as_str();
        let holds_from = |g: &str| {
            group_members
                .get(g)
                .is_some_and(|m| m.iter().any(|x| x.as_str() == from))
        };
        let itself = match &l.to {
            LinkTarget::Track(t) => t.as_str() == from,
            LinkTarget::AlternateGroup(g) => holds_from(g.as_str()),
            LinkTarget::View { source, .. } => match source {
                ViewSource::Track(t) => t.as_str() == from,
                ViewSource::AlternateGroup(g) => holds_from(g.as_str()),
            },
            LinkTarget::Composition(_) => false,
        };
        if itself {
            errors.push(ModelError::LinkToItself { link: i });
            continue;
        }
        // Ends.
        if !ends_allowed(l.kind, from_kind, &to_ref) {
            errors.push(ModelError::InvalidLinkEnds { link: i });
            continue;
        }
        // Duplicate.
        match seen_same.entry((from, &l.to, l.kind)) {
            Entry::Occupied(o) => {
                errors.push(ModelError::DuplicateLink {
                    first: *o.get(),
                    second: i,
                });
                continue;
            }
            Entry::Vacant(v) => {
                v.insert(i);
            }
        }
        // Several targets.
        if matches!(
            l.kind,
            LinkKind::DefaultSubtitles | LinkKind::ForcedSubtitles
        ) {
            match seen_target.entry((from, l.kind)) {
                Entry::Occupied(o) => {
                    errors.push(ModelError::SeveralLinkTargets {
                        first: *o.get(),
                        second: i,
                    });
                    continue;
                }
                Entry::Vacant(v) => {
                    v.insert(i);
                }
            }
        }
        // Shown too.
        if l.kind == LinkKind::FallbackFor {
            let found = match &l.to {
                LinkTarget::Composition(c) => ctx.comps.get(c.as_str()).and_then(|comp| {
                    comp.views
                        .iter()
                        .any(|v| shows(ctx, &v.source, from))
                        .then(|| comp.id.clone())
                }),
                LinkTarget::Track(t) if kinds.get(t.as_str()) == Some(&TKind::Video) => doc
                    .compositions
                    .iter()
                    .find(|comp| {
                        comp.views.iter().enumerate().any(|(a, va)| {
                            shows(ctx, &va.source, from)
                                && comp
                                    .views
                                    .iter()
                                    .enumerate()
                                    .any(|(b, vb)| a != b && shows(ctx, &vb.source, t.as_str()))
                        })
                    })
                    .map(|comp| comp.id.clone()),
                _ => None,
            };
            if let Some(composition) = found {
                errors.push(ModelError::FallbackShownToo {
                    link: i,
                    composition,
                });
                continue;
            }
        }
        ok[i] = true;
    }

    // Loops: one walk per link, with its own list, never recursion.
    let mut cyclic = vec![false; doc.links.len()];
    for kind in [LinkKind::FallbackFor, LinkKind::ForcedSubtitles] {
        let mut edges: HashMap<&str, Vec<&str>> = HashMap::new();
        for (i, l) in doc.links.iter().enumerate() {
            if ok[i] && l.kind == kind {
                if let LinkTarget::Track(t) = &l.to {
                    edges.entry(l.from.as_str()).or_default().push(t.as_str());
                }
            }
        }
        for (i, l) in doc.links.iter().enumerate() {
            if !(ok[i] && l.kind == kind) {
                continue;
            }
            let LinkTarget::Track(t) = &l.to else {
                continue;
            };
            let mut visited: HashSet<&str> = HashSet::new();
            let mut stack: Vec<&str> = vec![t.as_str()];
            while let Some(n) = stack.pop() {
                if n == l.from.as_str() {
                    cyclic[i] = true;
                    break;
                }
                if visited.insert(n) {
                    if let Some(next) = edges.get(n) {
                        stack.extend(next.iter().copied());
                    }
                }
            }
        }
    }
    for (i, c) in cyclic.iter().enumerate() {
        if *c {
            errors.push(ModelError::LinkCycle { link: i });
            ok[i] = false;
        }
    }

    // Role warnings, in link order.
    for (i, l) in doc.links.iter().enumerate() {
        if !ok[i] {
            continue;
        }
        let (track, role) = match (l.kind, &l.to) {
            (LinkKind::CommentaryOn, _) => (l.from.as_str(), Role::Commentary),
            (LinkKind::AudioDescriptionOf, _) => (l.from.as_str(), Role::AudioDescription),
            (LinkKind::ForcedSubtitles, LinkTarget::Track(t)) => (t.as_str(), Role::Forced),
            _ => continue,
        };
        if let Some(Stated { value, .. }) = labels.get(track).and_then(|l| l.roles.as_ref()) {
            if !value.contains(&role) {
                warnings.push(ModelWarning::RoleDisagreesWithLink { link: i });
            }
        }
    }
}
