// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.

//! Checking a document. Everything wrong is reported, in document order;
//! hash maps are used throughout, never nested searches.

use crate::id::{AssetId, CompositionId, GroupId, TrackId};
use crate::model::{Composition, VideoPresentation, ViewSource};
use crate::native::NativeTrackId;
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
            Self::InvalidCanvas { .. } => "invalid_canvas",
            Self::InvalidRect { .. } => "invalid_rect",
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
}

impl ModelWarning {
    /// A stable code for this kind of warning.
    pub fn code(&self) -> &'static str {
        match self {
            Self::NativeGroupDisagrees { .. } => "native_group_disagrees",
            Self::ViewOutsideCanvas { .. } => "view_outside_canvas",
            Self::DefaultNotActionable { .. } => "default_not_actionable",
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
    }
    for t in &doc.tracks {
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
    }
    e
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
            for (i, v) in c.views.iter().enumerate() {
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
            }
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
        out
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
