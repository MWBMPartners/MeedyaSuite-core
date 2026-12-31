// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.

//! What the media file says, compared with what its layout record says
//! (feature `presentation`; issue #170, plan step 12; decision D-065).
//!
//! **PROVISIONAL**, like the record itself.
//!
//! [`compare_with_file`] lists every difference with both values and builds
//! the **effective** layout. The unit of choice is one property group of one
//! composition, track or alternates group ([`PropertyGroup`]):
//!
//! - where the file states the group itself, the file's values are used;
//! - otherwise the record's are;
//! - never part of each.
//!
//! A value the file only has because the container's rules fill it in (a
//! Matroska element that is absent), and a language of `und` with no other
//! label, do not count as the file stating anything.
//!
//! **One exception** (the draft multiview standard's M18 and O6): in a hybrid
//! file, where only a flattened picture is on and the record says it stands in
//! for a composition of switched-off tracks, the record's "either this one or
//! those" is not a disagreement ([`Comparison::either_or`]).
//!
//! Nothing here changes the file, the record or the sidecar. Asking for the
//! record to be preferred changes only the effective layout.

use std::collections::{BTreeSet, HashMap, HashSet};

use meedya_composition::mkv_translate::translate_matroska;
use meedya_composition::mp4_links::translate_layout_with_links;
use meedya_composition::{
    AlternateGroup, Asset, AssetId, Composition, CompositionId, GroupId, Link, LinkKind,
    LinkTarget, NativeTrackId, Stated, TrackId, TrackLabels, VideoPresentation, ViewSource,
};
use serde::Serialize;
use serde_json::json;

use crate::presentation::{check_file, serde_tree, tracks_of, FileFacts, NotApplied, Record};
use crate::tree::Tree;

/// A group of properties that is taken from one side as a whole.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum PropertyGroup {
    /// A composition's canvas, views, their places and their order.
    Placement,
    /// Whether a track is on or chosen by default, a group's default, and
    /// which composition is shown first.
    OnOff,
    /// Which tracks are alternatives of one another.
    Groups,
    /// The links that start at one track.
    Links,
    /// A track's language, "original" mark, roles and title.
    Labels,
    /// A track's time map.
    Timing,
    /// When each view of a composition is shown. No file read here states one.
    Schedules,
}

/// What a difference is about.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Subject {
    /// The whole layout.
    Presentation,
    /// A composition.
    Composition(CompositionId),
    /// A track.
    Track(TrackId),
    /// An alternates group.
    Group(GroupId),
}

/// One thing the file and the record both state, and state differently.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Difference {
    /// The property group.
    pub group: PropertyGroup,
    /// What it is about. Identifiers are the record's where it has one.
    pub subject: Subject,
    /// What the file states.
    pub file: Tree,
    /// What the record states.
    pub record: Tree,
}

/// Something of the record that has no place in an effective layout, because
/// it depends on something the other side's values replaced.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum LeftOut {
    /// A composition.
    Composition(CompositionId),
    /// A link that starts at this track.
    Link(TrackId),
    /// The schedule of this composition: its views are not the file's.
    Schedule(CompositionId),
}

#[derive(Debug, Clone, PartialEq)]
struct Effective {
    document: VideoPresentation,
    left_out: Vec<LeftOut>,
}

/// The result of [`compare_with_file`]. The same input always gives the same
/// result.
#[derive(Debug, Clone, PartialEq)]
pub struct Comparison {
    differences: Vec<Difference>,
    either_or: Option<CompositionId>,
    file_first: Effective,
    record_first: Effective,
}

impl Comparison {
    /// Every difference, whichever side is then used.
    pub fn differences(&self) -> &[Difference] {
        &self.differences
    }

    /// The layout to use. `prefer_record` (normally `false`) takes the
    /// record's values where both state a group. It changes only this view,
    /// never the file.
    pub fn effective(&self, prefer_record: bool) -> &VideoPresentation {
        &self.side(prefer_record).document
    }

    /// What of either side the effective layout could not hold.
    pub fn left_out(&self, prefer_record: bool) -> &[LeftOut] {
        &self.side(prefer_record).left_out
    }

    /// In a hybrid file, the composition that may be shown **instead of** the
    /// flattened picture the file has switched on. Never show both.
    pub fn either_or(&self) -> Option<&CompositionId> {
        self.either_or.as_ref()
    }

    fn side(&self, prefer_record: bool) -> &Effective {
        if prefer_record {
            &self.record_first
        } else {
            &self.file_first
        }
    }
}

/// Compares `record` with the media file as just read, and builds the
/// effective layout.
///
/// The record must fit the file, by the same checks as
/// [`read_record`](crate::presentation::read_record): a record written against
/// other values is out of date and is never combined with the file
/// ([`NotApplied::OutOfDate`] carries both values). Nothing is changed.
pub fn compare_with_file(record: &Record, file: &FileFacts<'_>) -> Result<Comparison, NotApplied> {
    check_file(record, file)?;
    let mut stated = file_document(file)?;
    rename(&mut stated, record);
    let either_or = either_or(&record.document, &stated);
    let mut differences = Vec::new();
    let file_first = build(record, &stated, either_or.as_ref(), false, &mut differences);
    let record_first = build(record, &stated, either_or.as_ref(), true, &mut Vec::new());
    Ok(Comparison {
        differences,
        either_or,
        file_first,
        record_first,
    })
}

/// What the file itself states, as a document.
fn file_document(file: &FileFacts<'_>) -> Result<VideoPresentation, NotApplied> {
    let unreadable = |e: String| NotApplied::FileUnreadable(e);
    let asset = AssetId::new("file").map_err(|e| unreadable(e.to_string()))?;
    match file {
        FileFacts::Mp4(layout) => translate_layout_with_links(asset, layout)
            .map(|t| t.timed.translation.presentation)
            .map_err(|e| unreadable(e.to_string())),
        FileFacts::Matroska(layout) => translate_matroska(asset, layout)
            .map(|t| t.presentation)
            .map_err(|e| unreadable(e.to_string())),
    }
}

// --------------------------------------------------------------- identifiers

/// `id`, or `id` with `-file` added until the record does not use it.
fn free<T: Clone + Ord>(id: &T, used: &BTreeSet<T>, longer: impl Fn(&T) -> Option<T>) -> T {
    let mut id = id.clone();
    while used.contains(&id) {
        match longer(&id) {
            Some(next) => id = next,
            None => break,
        }
    }
    id
}

fn members(g: &AlternateGroup) -> BTreeSet<&TrackId> {
    g.members.iter().collect()
}

/// Gives the file's document the record's identifiers: a track by its native
/// identifier, a group by its members, and the one composition a file states
/// by the record's composition it answers to.
fn rename(stated: &mut VideoPresentation, record: &Record) {
    let by_native: HashMap<&NativeTrackId, &TrackId> =
        record.mapping.iter().map(|m| (&m.id, &m.track)).collect();
    let used: BTreeSet<TrackId> = tracks_of(&record.document)
        .map(|(t, ..)| t.clone())
        .collect();
    let longer = |t: &TrackId| TrackId::new(format!("{t}-file")).ok();
    let tracks: HashMap<TrackId, TrackId> = tracks_of(stated)
        .map(|(t, _, id)| {
            let new = id
                .and_then(|id| by_native.get(id).map(|t| (*t).clone()))
                .unwrap_or_else(|| free(t, &used, longer));
            (t.clone(), new)
        })
        .collect();
    let track = |t: &mut TrackId| {
        if let Some(new) = tracks.get(t) {
            *t = new.clone();
        }
    };

    for t in &mut stated.tracks {
        track(&mut t.id);
    }
    for t in &mut stated.companion_tracks {
        track(&mut t.id);
    }
    let mut groups: HashMap<GroupId, GroupId> = HashMap::new();
    let used: BTreeSet<GroupId> = (record.document.alternate_groups.iter())
        .chain(&record.document.companion_groups)
        .map(|g| g.id.clone())
        .collect();
    for (stated, recorded) in [
        (
            &mut stated.alternate_groups,
            &record.document.alternate_groups,
        ),
        (
            &mut stated.companion_groups,
            &record.document.companion_groups,
        ),
    ] {
        for g in stated {
            g.members.iter_mut().for_each(track);
            g.default.iter_mut().for_each(track);
            let same = recorded.iter().find(|r| members(r) == members(g));
            let new = same.map_or_else(
                || free(&g.id, &used, |g| GroupId::new(format!("{g}-file")).ok()),
                |r| r.id.clone(),
            );
            groups.insert(g.id.clone(), new.clone());
            g.id = new;
        }
    }
    let source = |s: &mut ViewSource| match s {
        ViewSource::Track(t) => track(t),
        ViewSource::AlternateGroup(g) => {
            if let Some(new) = groups.get(g) {
                *g = new.clone();
            }
        }
        _ => {}
    };
    for c in &mut stated.compositions {
        c.views.iter_mut().for_each(|v| source(&mut v.source));
        if let Some(as_recorded) = counterpart(&record.document, &c.id) {
            if stated.default_composition.as_ref() == Some(&c.id) {
                stated.default_composition = Some(as_recorded.id.clone());
            }
            c.id = as_recorded.id.clone();
        } else {
            // Not to be taken for a composition only kept for reference.
            let used: BTreeSet<CompositionId> = (record.document.compositions.iter())
                .map(|c| c.id.clone())
                .collect();
            let new = free(&c.id, &used, |c| {
                CompositionId::new(format!("{c}-file")).ok()
            });
            if stated.default_composition.as_ref() == Some(&c.id) {
                stated.default_composition = Some(new.clone());
            }
            c.id = new;
        }
    }
    for l in &mut stated.links {
        track(&mut l.from);
        match &mut l.to {
            LinkTarget::Track(t) => track(t),
            LinkTarget::AlternateGroup(g) => {
                if let Some(new) = groups.get(g) {
                    *g = new.clone();
                }
            }
            _ => {}
        }
    }
}

/// The record's composition that the file's one layout answers to: the same
/// identifier, else the default, else the first. Never a composition that is
/// only kept for reference.
fn counterpart<'a>(doc: &'a VideoPresentation, file: &CompositionId) -> Option<&'a Composition> {
    let usable = || {
        doc.compositions
            .iter()
            .filter(|c| c.provenance.is_actionable())
    };
    usable()
        .find(|c| c.id == *file)
        .or_else(|| usable().find(|c| doc.default_composition.as_ref() == Some(&c.id)))
        .or_else(|| usable().next())
}

// -------------------------------------------------------------------- hybrid

/// The tracks a composition can show.
fn shown_by<'a>(doc: &'a VideoPresentation, c: &'a Composition) -> Vec<&'a TrackId> {
    c.views
        .iter()
        .flat_map(|v| match &v.source {
            ViewSource::Track(t) => vec![t],
            ViewSource::AlternateGroup(g) => (doc.alternate_groups.iter())
                .filter(|x| x.id == *g)
                .flat_map(|x| &x.members)
                .collect(),
            _ => Vec::new(),
        })
        .collect()
}

/// The record's composition that a flattened picture, alone on in the file,
/// stands in for.
fn either_or(record: &VideoPresentation, stated: &VideoPresentation) -> Option<CompositionId> {
    let [only] = stated.compositions.as_slice() else {
        return None;
    };
    let [view] = only.views.as_slice() else {
        return None;
    };
    let ViewSource::Track(flat) = &view.source else {
        return None;
    };
    let in_file: HashSet<&TrackId> = stated.tracks.iter().map(|t| &t.id).collect();
    (record.links.iter())
        .filter(|l| l.provenance.is_actionable() && l.kind == LinkKind::FallbackFor)
        .filter(|l| l.from == *flat)
        .find_map(|l| {
            let LinkTarget::Composition(id) = &l.to else {
                return None;
            };
            let c = record.compositions.iter().find(|c| c.id == *id)?;
            let tracks = shown_by(record, c);
            let off = !tracks.is_empty()
                && c.provenance.is_actionable()
                && tracks.iter().all(|t| *t != flat && in_file.contains(t));
            off.then(|| id.clone())
        })
}

// ------------------------------------------------------------------ choosing

/// Which side a group is taken from: `true` for the file.
fn from_file(file_states: bool, record_states: bool, prefer_record: bool) -> bool {
    file_states && !(record_states && prefer_record)
}

fn tree<T: Serialize>(value: &T) -> Tree {
    // Identifiers, fractions and texts of a valid document.
    serde_tree(value).unwrap_or(Tree::Null)
}

/// The value, when it is an instruction and was really stated: not a record
/// kept for reference, and not filled in by the container's rules.
fn said<T>(s: &Option<Stated<T>>) -> Option<&T> {
    s.as_ref()
        .filter(|s| s.provenance.is_actionable())
        .filter(|s| !s.evidence.iter().any(|e| e.name.ends_with("(default)")))
        .map(|s| &s.value)
}

/// The label group, apart from the default flag; `None` when nothing is
/// stated.
fn label_values(labels: Option<&TrackLabels>) -> Option<Tree> {
    let l = labels?;
    let original = said(&l.original);
    let roles = said(&l.roles).map(|r| {
        let mut r: Vec<String> = r.iter().map(tree).map(text_of).collect();
        r.sort();
        r.dedup();
        r
    });
    let title = said(&l.title);
    let language = said(&l.language)
        .and_then(|_| l.language_tag())
        .map(|t| t.tag);
    let unknown_only = language.as_deref().is_none_or(|t| t == "und")
        && original.is_none()
        && roles.is_none()
        && title.is_none();
    (!unknown_only).then(|| {
        tree(&json!({
            "language": language,
            "original": original,
            "roles": roles,
            "title": title,
        }))
    })
}

fn text_of(t: Tree) -> String {
    match t {
        Tree::Text(t) => t,
        _ => String::new(),
    }
}

/// What a track of the file says about being on or chosen: `false` for a
/// track switched off, else a stated default.
fn file_on(
    enabled: Option<bool>,
    raw: &[meedya_composition::RawField],
    labels: Option<&TrackLabels>,
) -> Option<bool> {
    let off = enabled == Some(false)
        || raw
            .iter()
            .any(|r| r.name == "FlagEnabled" && r.value == "0");
    if off {
        return Some(false);
    }
    labels.and_then(|l| said(&l.default)).copied()
}

/// The labels of one effective track: the label group from one side, the
/// default flag from one side.
#[allow(clippy::too_many_arguments)]
fn labels_of(
    track: &TrackId,
    stated: Option<&TrackLabels>,
    stated_on: Option<bool>,
    recorded: Option<&TrackLabels>,
    exempt: bool,
    prefer_record: bool,
    differences: &mut Vec<Difference>,
) -> Option<TrackLabels> {
    let mut differ = |group, file: Tree, record: Tree| {
        differences.push(Difference {
            group,
            subject: Subject::Track(track.clone()),
            file,
            record,
        });
    };
    let (in_file, in_record) = (label_values(stated), label_values(recorded));
    if let (Some(a), Some(b)) = (&in_file, &in_record) {
        if a != b {
            differ(PropertyGroup::Labels, a.clone(), b.clone());
        }
    }
    let group = if from_file(in_file.is_some(), in_record.is_some(), prefer_record) {
        stated
    } else {
        recorded.or(stated)
    };
    let record_on = recorded.and_then(|l| said(&l.default)).copied();
    let file_wins = !exempt && from_file(stated_on.is_some(), record_on.is_some(), prefer_record);
    if let (false, Some(a), Some(b)) = (exempt, stated_on, record_on) {
        if a != b {
            differ(PropertyGroup::OnOff, tree(&a), tree(&b));
        }
    }

    let mut out = group.cloned();
    let of = |l: Option<&TrackLabels>| l.and_then(|l| l.default.clone());
    let default = if file_wins {
        of(stated)
    } else {
        of(recorded).or_else(|| of(stated))
    };
    // A track the file switches off is not a default, whatever it holds.
    let default = match (file_wins, stated_on) {
        (true, Some(on)) if default.as_ref().map(|d| d.value) != Some(on) => {
            Some(Stated::new(on, meedya_composition::Provenance::Translated))
        }
        _ => default,
    };
    if default.is_some() || out.is_some() {
        out.get_or_insert_with(TrackLabels::new).default = default;
    }
    out
}

/// One list of alternates groups.
fn groups_of(
    stated: &[AlternateGroup],
    recorded: &[AlternateGroup],
    prefer_record: bool,
    differences: &mut Vec<Difference>,
) -> Vec<AlternateGroup> {
    let overlap = |a: &AlternateGroup, b: &AlternateGroup| !members(a).is_disjoint(&members(b));
    let usable: Vec<&AlternateGroup> = recorded
        .iter()
        .filter(|g| g.provenance.is_actionable())
        .collect();
    let mut differ = |group, subject: &GroupId, file: Tree, record: Tree| {
        differences.push(Difference {
            group,
            subject: Subject::Group(subject.clone()),
            file,
            record,
        });
    };
    let mut out = Vec::new();
    for r in recorded {
        let same = stated.iter().find(|s| members(s) == members(r));
        if let Some(s) = same {
            let mut g = r.clone();
            if r.provenance.is_actionable() {
                if let (Some(a), Some(b)) = (&s.default, &r.default) {
                    if a != b {
                        differ(PropertyGroup::OnOff, &r.id, tree(a), tree(b));
                    }
                }
            }
            if r.provenance.is_actionable()
                && from_file(s.default.is_some(), r.default.is_some(), prefer_record)
            {
                g.default = s.default.clone();
            }
            out.push(g);
            continue;
        }
        let against: Vec<&AlternateGroup> = stated.iter().filter(|s| overlap(s, r)).collect();
        if against.is_empty() {
            out.push(r.clone());
            continue;
        }
        if r.provenance.is_actionable() {
            let file: Vec<_> = against.iter().map(|g| &g.members).collect();
            differ(PropertyGroup::Groups, &r.id, tree(&file), tree(&r.members));
            if prefer_record {
                out.push(r.clone());
            }
        }
    }
    for s in stated {
        let held = out.iter().any(|g| overlap(g, s));
        // With the record preferred, its group takes the place of the file's.
        let replaced = prefer_record && usable.iter().any(|r| overlap(r, s));
        if !held && !replaced {
            out.push(s.clone());
        }
    }
    out
}

fn link_key(l: &Link) -> (Tree, Tree) {
    (tree(&l.kind), tree(&l.to))
}

fn links_of(
    stated: &[Link],
    recorded: &[Link],
    either_or: Option<&CompositionId>,
    prefer_record: bool,
    differences: &mut Vec<Difference>,
) -> Vec<Link> {
    fn from<'a>(links: &'a [Link], t: &TrackId) -> Vec<&'a Link> {
        links
            .iter()
            .filter(|l| l.from == *t && l.provenance.is_actionable())
            .collect()
    }
    // The record's "either this one or those" link is kept whatever the file
    // states.
    let kept = |l: &Link| {
        l.kind == LinkKind::FallbackFor
            && matches!(&l.to, LinkTarget::Composition(c) if Some(c) == either_or)
    };
    let mut starts: Vec<&TrackId> = Vec::new();
    for l in recorded.iter().chain(stated) {
        if !starts.contains(&&l.from) {
            starts.push(&l.from);
        }
    }
    let mut out = Vec::new();
    for t in starts {
        let in_file = from(stated, t);
        let mut in_record = from(recorded, t);
        in_record.retain(|l| !kept(l));
        let keys = |links: &[&Link]| {
            let mut keys: Vec<String> =
                links.iter().map(|l| format!("{:?}", link_key(l))).collect();
            keys.sort();
            keys.dedup();
            keys
        };
        let shown = |links: &[&Link]| {
            tree(
                &links
                    .iter()
                    .map(|l| json!({"kind": l.kind, "to": l.to}))
                    .collect::<Vec<_>>(),
            )
        };
        if !in_file.is_empty() && !in_record.is_empty() && keys(&in_file) != keys(&in_record) {
            differences.push(Difference {
                group: PropertyGroup::Links,
                subject: Subject::Track(t.clone()),
                file: shown(&in_file),
                record: shown(&in_record),
            });
        }
        let file_wins = from_file(!in_file.is_empty(), !in_record.is_empty(), prefer_record);
        // Where both say the same, the record's links keep their detail.
        if file_wins && keys(&in_file) != keys(&in_record) {
            out.extend(in_file.into_iter().cloned());
            // Links only kept for reference stay with them.
            let stays = |l: &&Link| l.from == *t && (kept(l) || !l.provenance.is_actionable());
            out.extend(recorded.iter().filter(stays).cloned());
        } else {
            out.extend(recorded.iter().filter(|l| l.from == *t).cloned());
        }
    }
    out
}

fn placement(c: &Composition) -> Tree {
    let views: Vec<_> = c
        .views
        .iter()
        .map(|v| {
            json!({
                "source": v.source,
                "rect": v.rect,
                "fit": v.fit,
                "rotation": v.rotation,
                "mirrored": v.mirrored,
            })
        })
        .collect();
    tree(&json!({"canvas": c.canvas, "views": views}))
}

/// The record's compositions, with the one the file states put right.
fn compositions_of(
    record: &VideoPresentation,
    stated: &VideoPresentation,
    either_or: Option<&CompositionId>,
    prefer_record: bool,
    differences: &mut Vec<Difference>,
    left_out: &mut Vec<LeftOut>,
) -> (Vec<Composition>, Option<CompositionId>) {
    let mut out = record.compositions.clone();
    let recorded_default = record.default_composition.clone();
    let file = stated.compositions.first();
    let (Some(file), None) = (file, either_or) else {
        let default = recorded_default.or_else(|| either_or.cloned());
        return (out, default);
    };
    let Some(at) = out.iter().position(|c| c.id == file.id) else {
        // The record says nothing about a layout: the file's is used.
        out.push(file.clone());
        let id = recorded_default
            .filter(|d| {
                let usable = |c: &Composition| c.id == *d && c.provenance.is_actionable();
                record.compositions.iter().any(usable)
            })
            .unwrap_or_else(|| file.id.clone());
        return (out, Some(id));
    };
    let held = out[at].clone();
    let (in_file, in_record) = (placement(file), placement(&held));
    if in_file != in_record {
        differences.push(Difference {
            group: PropertyGroup::Placement,
            subject: Subject::Composition(held.id.clone()),
            file: in_file,
            record: in_record,
        });
        if !prefer_record {
            let mut used = file.clone();
            // A schedule is a group the file does not state; it can only go
            // with the same pictures.
            if held.views.iter().any(|v| v.shown.is_some()) {
                let sources = |c: &Composition| {
                    let mut s: Vec<String> =
                        c.views.iter().map(|v| format!("{:?}", v.source)).collect();
                    s.sort();
                    s
                };
                if sources(&held) == sources(file) {
                    for v in &mut used.views {
                        let same = held.views.iter().find(|h| h.source == v.source);
                        v.shown = same.and_then(|h| h.shown.clone());
                    }
                } else {
                    left_out.push(LeftOut::Schedule(held.id.clone()));
                }
            }
            out[at] = used;
        }
    }
    if let Some(recorded) = &recorded_default {
        if *recorded != held.id {
            differences.push(Difference {
                group: PropertyGroup::OnOff,
                subject: Subject::Presentation,
                file: tree(&held.id),
                record: tree(recorded),
            });
        }
    }
    let default = if from_file(true, recorded_default.is_some(), prefer_record) {
        Some(held.id)
    } else {
        recorded_default
    };
    (out, default)
}

/// One effective layout. Both sides give the same list of differences.
fn build(
    record: &Record,
    stated: &VideoPresentation,
    either_or: Option<&CompositionId>,
    prefer_record: bool,
    differences: &mut Vec<Difference>,
) -> Effective {
    let recorded = &record.document;
    let mut doc = recorded.clone();
    let mut left_out = Vec::new();
    // The tracks that are switched off only so that the flattened one shows.
    let exempt: HashSet<&TrackId> = recorded
        .compositions
        .iter()
        .filter(|c| Some(&c.id) == either_or)
        .flat_map(|c| shown_by(recorded, c))
        .collect();

    for t in &mut doc.tracks {
        let Some(s) = stated.tracks.iter().find(|s| s.id == t.id) else {
            continue;
        };
        if let (Some(a), Some(b)) = (&s.time_map, &t.time_map) {
            if a.segments != b.segments && b.provenance.is_actionable() {
                differences.push(Difference {
                    group: PropertyGroup::Timing,
                    subject: Subject::Track(t.id.clone()),
                    file: tree(&a.segments),
                    record: tree(&b.segments),
                });
            }
        }
        let record_states = (t.time_map.as_ref()).is_some_and(|m| m.provenance.is_actionable());
        if from_file(s.time_map.is_some(), record_states, prefer_record) {
            // The same timing keeps the record's detail.
            if t.time_map.as_ref().map(|m| &m.segments) != s.time_map.as_ref().map(|m| &m.segments)
            {
                t.time_map = s.time_map.clone();
            }
        }
        let enabled = s.mp4_header.as_ref().map(|h| h.is_enabled());
        let on = file_on(enabled, &s.raw, s.labels.as_ref());
        t.labels = labels_of(
            &t.id,
            s.labels.as_ref(),
            on,
            t.labels.as_ref(),
            exempt.contains(&t.id),
            prefer_record,
            differences,
        );
    }
    for t in &mut doc.companion_tracks {
        let Some(s) = stated.companion_tracks.iter().find(|s| s.id == t.id) else {
            continue;
        };
        let enabled = s.mp4_header.as_ref().map(|h| h.is_enabled());
        let on = file_on(enabled, &s.raw, s.labels.as_ref());
        t.labels = labels_of(
            &t.id,
            s.labels.as_ref(),
            on,
            t.labels.as_ref(),
            false,
            prefer_record,
            differences,
        );
    }

    // Tracks the record does not describe come as the file states them.
    let described: HashSet<TrackId> = tracks_of(recorded).map(|(t, ..)| t.clone()).collect();
    let asset = doc.assets.first().map(|a| a.id.clone());
    let others: Vec<_> = (stated.tracks.iter())
        .filter(|t| !described.contains(&t.id))
        .cloned()
        .collect();
    let companions: Vec<_> = (stated.companion_tracks.iter())
        .filter(|t| !described.contains(&t.id))
        .cloned()
        .collect();
    if !others.is_empty() || !companions.is_empty() {
        let asset = asset.or_else(|| {
            let new = stated.assets.first()?.id.clone();
            doc.assets.push(Asset::new(new.clone()));
            Some(new)
        });
        if let Some(asset) = asset {
            doc.tracks.extend(others.into_iter().map(|mut t| {
                t.asset = asset.clone();
                t
            }));
            doc.companion_tracks
                .extend(companions.into_iter().map(|mut t| {
                    t.asset = asset.clone();
                    t
                }));
        }
    }

    doc.alternate_groups = groups_of(
        &stated.alternate_groups,
        &recorded.alternate_groups,
        prefer_record,
        differences,
    );
    doc.companion_groups = groups_of(
        &stated.companion_groups,
        &recorded.companion_groups,
        prefer_record,
        differences,
    );
    let links = links_of(
        &stated.links,
        &recorded.links,
        either_or,
        prefer_record,
        differences,
    );
    let (compositions, default) = compositions_of(
        recorded,
        stated,
        either_or,
        prefer_record,
        differences,
        &mut left_out,
    );
    place(&mut doc, compositions, links, &mut left_out);
    doc.default_composition = default.filter(|d| doc.compositions.iter().any(|c| c.id == *d));
    Effective {
        document: doc,
        left_out,
    }
}

/// Adds the compositions and links, leaving out any that no longer fits what
/// was chosen for the tracks and groups.
fn place(
    doc: &mut VideoPresentation,
    compositions: Vec<Composition>,
    links: Vec<Link>,
    left_out: &mut Vec<LeftOut>,
) {
    doc.default_composition = None;
    doc.compositions = compositions;
    doc.links = links;
    if doc.validate().errors.is_empty() {
        return;
    }
    let compositions = std::mem::take(&mut doc.compositions);
    let links = std::mem::take(&mut doc.links);
    for c in compositions {
        let id = c.id.clone();
        doc.compositions.push(c);
        if !doc.validate().errors.is_empty() {
            doc.compositions.pop();
            left_out.push(LeftOut::Composition(id));
        }
    }
    for l in links {
        let from = l.from.clone();
        doc.links.push(l);
        if !doc.validate().errors.is_empty() {
            doc.links.pop();
            left_out.push(LeftOut::Link(from));
        }
    }
}
