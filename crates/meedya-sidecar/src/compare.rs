// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.

//! What the media file says, compared with what its layout record says
//! (feature `presentation`; issue #170, plan step 12; decision D-065).
//!
//! **PROVISIONAL**, like the record itself.
//!
//! [`compare_with_file`] lists every difference with both values and builds
//! the **effective** layout. The unit of choice is one property group of one
//! composition, track or alternates group ([`PropertyGroup`]); the four
//! labels (language, "original", roles, title) are each chosen on their own
//! (decision D-072):
//!
//! - where the file states a thing itself, the file's value is used;
//! - otherwise the record's fills the gap.
//!
//! A value the file only has because the container's rules fill it in (a
//! Matroska element that is absent) and a language of `und` do not count as
//! stated. A record value kept only for reference (archival or unknown) never
//! masks the file's.
//!
//! **One exception** (the draft multiview standard's M18 and O6): in a hybrid
//! file, where only a flattened picture is on and the record says it stands in
//! for a composition of switched-off tracks, the record's "either this one or
//! those" is not a disagreement ([`Comparison::either_or`]).
//!
//! Nothing here changes the file, the record or the sidecar. Asking for the
//! record to be preferred changes only the effective layout.

use std::collections::{BTreeSet, HashMap, HashSet};

use meedya_composition::mkv_translate::{translate_matroska, MkvNote};
use meedya_composition::mp4_links::{translate_layout_with_links, LinkNote};
use meedya_composition::mp4_timing::TimeNotTranslated;
use meedya_composition::{
    from_json, to_json, AlternateGroup, Asset, AssetId, Composition, CompositionId, GroupId, Link,
    LinkKind, LinkTarget, NativeTrackId, RawField, Stated, TrackId, TrackLabels, VideoPresentation,
    ViewSource,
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
    /// One of a track's language, "original" mark, roles and title; the
    /// values name which.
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

/// Something about the file's own values that could not be read as a value.
/// It is told so that a record's value filling the gap is not silent.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct FileNote {
    /// A fixed short name: the reader's own code.
    pub code: &'static str,
    /// The track, by the record's identifier where it has one.
    pub track: Option<TrackId>,
    /// The file's own text or number, where there is one.
    pub value: Option<String>,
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
    notes: Vec<FileNote>,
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

    /// What of the file's own values could not be read, such as a language
    /// that is not a language or a timing the model cannot hold.
    pub fn notes(&self) -> &[FileNote] {
        &self.notes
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
    // The record is the caller's to change, so it is judged here as reading
    // judges a stored one: version, size and structure.
    to_json(&record.document)
        .and_then(|text| from_json(text.as_bytes()))
        .map_err(|e| NotApplied::Document(e.to_string()))?;
    check_file(record, file)?;

    let first = attempt(record, &record.document, file)?;
    let Some(target) = first.either_or.clone() else {
        return Ok(first);
    };
    let holds = |side: &Effective| {
        let doc = &side.document;
        doc.compositions.iter().any(|c| c.id == target)
            && doc.links.iter().any(|l| stands_for(l, &target))
    };
    if holds(&first.file_first) && holds(&first.record_first) {
        return Ok(first);
    }
    // The alternative cannot be used with what the file states: it is left
    // out, and the file's own picture is compared as any other.
    let mut without = record.document.clone();
    without.compositions.retain(|c| c.id != target);
    let from: Vec<TrackId> = (without.links.iter())
        .filter(|l| stands_for(l, &target))
        .map(|l| l.from.clone())
        .collect();
    without.links.retain(|l| !stands_for(l, &target));
    if without.default_composition.as_ref() == Some(&target) {
        without.default_composition = None;
    }
    let mut out = attempt(record, &without, file)?;
    out.either_or = None;
    for side in [&mut out.file_first, &mut out.record_first] {
        side.left_out.push(LeftOut::Composition(target.clone()));
        side.left_out
            .extend(from.iter().cloned().map(LeftOut::Link));
    }
    Ok(out)
}

fn stands_for(l: &Link, composition: &CompositionId) -> bool {
    l.kind == LinkKind::FallbackFor
        && matches!(&l.to, LinkTarget::Composition(c) if c == composition)
}

/// One comparison of `recorded`, the record's document or part of it.
fn attempt(
    record: &Record,
    recorded: &VideoPresentation,
    file: &FileFacts<'_>,
) -> Result<Comparison, NotApplied> {
    let mut stated = file_document(file)?;
    let tracks = rename(&mut stated.document, record, recorded)?;
    let renamed = |t: &TrackId| tracks.get(t).unwrap_or(t).clone();
    stated.unsupported = stated
        .unsupported
        .iter()
        .map(|(t, why)| (renamed(t), *why))
        .collect();
    for note in &mut stated.notes {
        note.track = note.track.as_ref().map(renamed);
    }
    let either_or = either_or(recorded, &stated.document);
    let mut differences = Vec::new();
    let file_first = build(
        recorded,
        &stated,
        either_or.as_ref(),
        false,
        &mut differences,
    );
    let record_first = build(recorded, &stated, either_or.as_ref(), true, &mut Vec::new());
    Ok(Comparison {
        differences,
        either_or,
        notes: stated.notes,
        file_first,
        record_first,
    })
}

/// What the file itself states.
struct Stating {
    document: VideoPresentation,
    /// Video tracks whose timing the file states in a way the model cannot.
    unsupported: Vec<(TrackId, &'static str)>,
    notes: Vec<FileNote>,
}

fn file_document(file: &FileFacts<'_>) -> Result<Stating, NotApplied> {
    let unreadable = |e: String| NotApplied::FileUnreadable(e);
    let asset = AssetId::new("file").map_err(|e| unreadable(e.to_string()))?;
    let mut notes = Vec::new();
    let mut unsupported = Vec::new();
    let note = |code, track: String, value: Option<String>| FileNote {
        code,
        track: TrackId::new(track).ok(),
        value,
    };
    let document = match file {
        FileFacts::Mp4(layout) => {
            let t = translate_layout_with_links(asset, layout)
                .map_err(|e| unreadable(e.to_string()))?;
            for timing in &t.timed.timings {
                let Err(why) = &timing.timing else { continue };
                // No clock at all says nothing about the timing.
                if !matches!(why, TimeNotTranslated::NoMediaTimescale) {
                    unsupported.push((timing.track.clone(), why.code()));
                    notes.push(note(why.code(), timing.track.to_string(), None));
                }
            }
            for n in &t.notes {
                let (id, value) = match n {
                    LinkNote::ExtendedLanguageUnreadable { track_id, .. }
                    | LinkNote::LanguageFieldsDisagree { track_id } => (track_id, None),
                    LinkNote::LanguageNotRecognised {
                        track_id, value, ..
                    } => (track_id, Some(value.clone())),
                    LinkNote::MacLanguageCode { track_id, code }
                    | LinkNote::BadPackedLanguage { track_id, code } => {
                        (track_id, Some(format!("0x{code:04X}")))
                    }
                    _ => continue,
                };
                notes.push(note(n.code(), format!("track-{id}"), value));
            }
            t.timed.translation.presentation
        }
        FileFacts::Matroska(layout) => {
            let t = translate_matroska(asset, layout).map_err(|e| unreadable(e.to_string()))?;
            for n in &t.notes {
                let (entry, value) = match n {
                    MkvNote::LanguageUnreadable { entry, .. }
                    | MkvNote::LanguageFieldsDisagree { entry } => (*entry, None),
                    MkvNote::LanguageNotRecognised { entry, value, .. } => {
                        (*entry, Some(value.clone()))
                    }
                    _ => continue,
                };
                // As the translation names it.
                let uid = (layout.tracks.iter())
                    .find(|x| x.entry == entry)
                    .and_then(|x| x.track_uid)
                    .map(|uid| format!("track-{uid}"))
                    .filter(|id| tracks_of(&t.presentation).any(|(t, ..)| t.as_str() == id));
                notes.push(note(
                    n.code(),
                    uid.unwrap_or_else(|| format!("entry-{entry}")),
                    value,
                ));
            }
            t.presentation
        }
    };
    Ok(Stating {
        document,
        unsupported,
        notes,
    })
}

// --------------------------------------------------------------- identifiers

/// `id`, or `id` with `-file` added until the record does not use it. An
/// identifier that would grow past its limit is an error, never a taken one.
fn free<T: Clone + Ord>(
    id: &T,
    used: &BTreeSet<T>,
    longer: impl Fn(&T) -> Option<T>,
) -> Result<T, NotApplied> {
    let mut id = id.clone();
    while used.contains(&id) {
        id = longer(&id).ok_or_else(|| {
            NotApplied::Document("no identifier is left for what only the file holds".into())
        })?;
    }
    Ok(id)
}

fn members(g: &AlternateGroup) -> BTreeSet<&TrackId> {
    g.members.iter().collect()
}

/// Gives the file's document the record's identifiers: a track by its native
/// identifier, a group by its members, and the one composition a file states
/// by the record's composition it answers to.
fn rename(
    stated: &mut VideoPresentation,
    record: &Record,
    recorded_doc: &VideoPresentation,
) -> Result<HashMap<TrackId, TrackId>, NotApplied> {
    let by_native: HashMap<&NativeTrackId, &TrackId> =
        record.mapping.iter().map(|m| (&m.id, &m.track)).collect();
    let used: BTreeSet<TrackId> = tracks_of(recorded_doc).map(|(t, ..)| t.clone()).collect();
    let longer = |t: &TrackId| TrackId::new(format!("{t}-file")).ok();
    let tracks: HashMap<TrackId, TrackId> = tracks_of(stated)
        .map(|(t, _, id)| {
            let new = match id.and_then(|id| by_native.get(id)) {
                Some(recorded) => (*recorded).clone(),
                None => free(t, &used, longer)?,
            };
            Ok((t.clone(), new))
        })
        .collect::<Result<_, NotApplied>>()?;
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
    let used: BTreeSet<GroupId> = (recorded_doc.alternate_groups.iter())
        .chain(&recorded_doc.companion_groups)
        .map(|g| g.id.clone())
        .collect();
    for (stated, recorded) in [
        (&mut stated.alternate_groups, &recorded_doc.alternate_groups),
        (&mut stated.companion_groups, &recorded_doc.companion_groups),
    ] {
        for g in stated {
            g.members.iter_mut().for_each(track);
            g.default.iter_mut().for_each(track);
            let same = recorded.iter().find(|r| members(r) == members(g));
            let new = match same {
                Some(r) => r.id.clone(),
                None => free(&g.id, &used, |g| GroupId::new(format!("{g}-file")).ok())?,
            };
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
        if let Some(as_recorded) = counterpart(recorded_doc, &c.id) {
            if stated.default_composition.as_ref() == Some(&c.id) {
                stated.default_composition = Some(as_recorded.id.clone());
            }
            c.id = as_recorded.id.clone();
        } else {
            // Not to be taken for a composition only kept for reference.
            let used: BTreeSet<CompositionId> = (recorded_doc.compositions.iter())
                .map(|c| c.id.clone())
                .collect();
            let new = free(&c.id, &used, |c| {
                CompositionId::new(format!("{c}-file")).ok()
            })?;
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
    Ok(tracks)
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

/// The video tracks the file has switched on: those of its layout, else, when
/// it states none (Matroska), those not switched off.
fn on_in(stated: &VideoPresentation) -> Vec<&TrackId> {
    if let Some(c) = stated.compositions.first() {
        return shown_by(stated, c);
    }
    (stated.tracks.iter())
        .filter(|t| {
            let enabled = t.mp4_header.as_ref().map(|h| h.is_enabled());
            file_on(enabled, &t.raw, t.labels.as_ref()) != Some(false)
        })
        .map(|t| &t.id)
        .collect()
}

/// The record's composition that a flattened picture, alone on in the file,
/// stands in for.
fn either_or(record: &VideoPresentation, stated: &VideoPresentation) -> Option<CompositionId> {
    let [flat] = on_in(stated)[..] else {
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

/// The language stated; `und` states none.
fn language_said(l: &TrackLabels) -> Option<Tree> {
    said(&l.language)?;
    let tag = l.language_tag()?.tag;
    (tag != "und").then_some(Tree::Text(tag))
}

fn roles_said(l: &TrackLabels) -> Option<Tree> {
    let mut roles: Vec<String> = said(&l.roles)?.iter().map(tree).map(text_of).collect();
    roles.sort();
    roles.dedup();
    Some(Tree::List(roles.into_iter().map(Tree::Text).collect()))
}

/// One label from one side: the file's where it states it, else the record's.
#[allow(clippy::too_many_arguments)]
fn choose<V: Clone>(
    name: &str,
    track: &TrackId,
    (file, in_file): (Option<&Stated<V>>, Option<Tree>),
    (record, in_record): (Option<&Stated<V>>, Option<Tree>),
    prefer_record: bool,
    differences: &mut Vec<Difference>,
) -> Option<Stated<V>> {
    if let (Some(a), Some(b)) = (&in_file, &in_record) {
        if a != b {
            differences.push(Difference {
                group: PropertyGroup::Labels,
                subject: Subject::Track(track.clone()),
                file: Tree::Object(vec![(name.to_owned(), a.clone())]),
                record: Tree::Object(vec![(name.to_owned(), b.clone())]),
            });
        }
    }
    if from_file(in_file.is_some(), in_record.is_some(), prefer_record) {
        file.cloned()
    } else if in_record.is_some() {
        record.cloned()
    } else {
        // Neither states it. A value only kept for reference masks nothing.
        record
            .filter(|r| r.provenance.is_actionable())
            .or(file)
            .or(record)
            .cloned()
    }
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

/// The labels of one effective track, each chosen on its own, with the
/// default flag.
#[allow(clippy::too_many_arguments)]
fn labels_of(
    track: &TrackId,
    stated: Option<&TrackLabels>,
    enabled: Option<bool>,
    raw: &[RawField],
    recorded: Option<&TrackLabels>,
    exempt: bool,
    prefer_record: bool,
    differences: &mut Vec<Difference>,
) -> Option<TrackLabels> {
    let mut out = recorded.or(stated).cloned();
    if let Some(out) = &mut out {
        macro_rules! label {
            ($field:ident, $name:literal, $value:expr) => {
                out.$field = choose(
                    $name,
                    track,
                    (
                        stated.and_then(|l| l.$field.as_ref()),
                        stated.and_then($value),
                    ),
                    (
                        recorded.and_then(|l| l.$field.as_ref()),
                        recorded.and_then($value),
                    ),
                    prefer_record,
                    differences,
                );
            };
        }
        label!(language, "language", language_said);
        label!(original, "original", |l| said(&l.original).map(tree));
        label!(roles, "roles", roles_said);
        label!(title, "title", |l| said(&l.title).map(tree));
    }

    let off = file_on(enabled, raw, None) == Some(false);
    let file_default = stated.and_then(|l| said(&l.default)).copied();
    let stated_on = file_on(enabled, raw, stated);
    let record_on = recorded.and_then(|l| said(&l.default)).copied();
    // A record repeating the file's own default flag does not differ from it,
    // even where the file also switches the track off.
    let repeats = record_on.is_some() && record_on == file_default;
    if let (false, false, Some(a), Some(b)) = (exempt, repeats, stated_on, record_on) {
        if a != b {
            differences.push(Difference {
                group: PropertyGroup::OnOff,
                subject: Subject::Track(track.clone()),
                file: tree(&a),
                record: tree(&b),
            });
        }
    }
    let file_wins = !exempt
        && (from_file(stated_on.is_some(), record_on.is_some(), prefer_record) || (off && repeats));
    let of = |l: Option<&TrackLabels>| l.and_then(|l| l.default.clone());
    let default = if file_wins {
        of(stated)
    } else if record_on.is_some() {
        of(recorded)
    } else {
        of(recorded)
            .filter(|d| d.provenance.is_actionable())
            .or_else(|| of(stated))
            .or_else(|| of(recorded))
    };
    // A track the file switches off is not a default, whatever it holds.
    let default = match (file_wins, stated_on) {
        (true, Some(on)) if off || default.as_ref().map(|d| d.value) != Some(on) => Some(
            Stated::new(on && !off, meedya_composition::Provenance::Translated),
        ),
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
        // A group only kept for reference never takes the place of the file's.
        if !r.provenance.is_actionable() {
            if !stated.iter().any(|s| overlap(s, r)) {
                out.push(r.clone());
            }
            continue;
        }
        let same = stated.iter().find(|s| members(s) == members(r));
        if let Some(s) = same {
            let mut g = r.clone();
            if let (Some(a), Some(b)) = (&s.default, &r.default) {
                if a != b {
                    differ(PropertyGroup::OnOff, &r.id, tree(a), tree(b));
                }
            }
            if from_file(s.default.is_some(), r.default.is_some(), prefer_record) {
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
        let file: Vec<_> = against.iter().map(|g| &g.members).collect();
        differ(PropertyGroup::Groups, &r.id, tree(&file), tree(&r.members));
        if prefer_record {
            out.push(r.clone());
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
    if let Some(target) = either_or {
        let default = hybrid_default(
            record,
            target,
            &mut out,
            prefer_record,
            differences,
            left_out,
        );
        return (out, default);
    }
    let Some(file) = stated.compositions.first() else {
        return (out, recorded_default);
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
            // A view keeps its name with the picture it shows.
            for v in &mut used.views {
                let same = held.views.iter().find(|h| h.source == v.source);
                v.id = same.and_then(|h| h.id.clone());
            }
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

/// The default of a hybrid: the alternative, unless the record names a
/// composition that is only the flattened picture. A composition showing that
/// picture together with what it stands in for is left out: never both.
fn hybrid_default(
    record: &VideoPresentation,
    target: &CompositionId,
    compositions: &mut Vec<Composition>,
    prefer_record: bool,
    differences: &mut Vec<Difference>,
    left_out: &mut Vec<LeftOut>,
) -> Option<CompositionId> {
    let flat = record
        .links
        .iter()
        .find(|l| l.provenance.is_actionable() && stands_for(l, target))
        .map(|l| l.from.clone());
    let replaced: Vec<TrackId> = (record.compositions.iter())
        .filter(|c| c.id == *target)
        .flat_map(|c| shown_by(record, c))
        .cloned()
        .collect();
    compositions.retain(|c| {
        let shown = shown_by(record, c);
        let both = c.id != *target
            && c.provenance.is_actionable()
            && flat.as_ref().is_some_and(|f| shown.contains(&f))
            && shown.iter().any(|t| replaced.contains(t));
        if both {
            left_out.push(LeftOut::Composition(c.id.clone()));
        }
        !both
    });
    let Some(recorded) = record.default_composition.as_ref() else {
        return Some(target.clone());
    };
    if recorded == target {
        return Some(target.clone());
    }
    let only_flat = record.compositions.iter().any(|c| {
        c.id == *recorded
            && shown_by(record, c)
                .iter()
                .all(|t| Some(*t) == flat.as_ref())
    });
    if only_flat {
        return Some(recorded.clone());
    }
    differences.push(Difference {
        group: PropertyGroup::OnOff,
        subject: Subject::Presentation,
        file: tree(&flat),
        record: tree(recorded),
    });
    let kept = compositions.iter().any(|c| c.id == *recorded);
    Some(if prefer_record && kept {
        recorded.clone()
    } else {
        target.clone()
    })
}

/// One effective layout. Both sides give the same list of differences.
fn build(
    recorded: &VideoPresentation,
    file: &Stating,
    either_or: Option<&CompositionId>,
    prefer_record: bool,
    differences: &mut Vec<Difference>,
) -> Effective {
    let stated = &file.document;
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
        // The file's evidence is what the file says now.
        t.mp4_header = s.mp4_header.clone();
        t.raw = s.raw.clone();
        let record_states = (t.time_map.as_ref()).is_some_and(|m| m.provenance.is_actionable());
        let cannot = file.unsupported.iter().find(|(id, _)| *id == t.id);
        if let Some((_, why)) = cannot {
            if record_states {
                differences.push(Difference {
                    group: PropertyGroup::Timing,
                    subject: Subject::Track(t.id.clone()),
                    file: Tree::Text((*why).to_owned()),
                    record: tree(&t.time_map.as_ref().map(|m| &m.segments)),
                });
            }
            if !(prefer_record && record_states) {
                t.time_map = None;
            }
        } else {
            if let (Some(a), Some(b)) = (&s.time_map, &t.time_map) {
                if a.segments != b.segments && record_states {
                    differences.push(Difference {
                        group: PropertyGroup::Timing,
                        subject: Subject::Track(t.id.clone()),
                        file: tree(&a.segments),
                        record: tree(&b.segments),
                    });
                }
            }
            if from_file(s.time_map.is_some(), record_states, prefer_record) {
                // The same timing keeps the detail of a record that is an
                // instruction.
                let same = record_states
                    && t.time_map.as_ref().map(|m| &m.segments)
                        == s.time_map.as_ref().map(|m| &m.segments);
                if !same {
                    t.time_map = s.time_map.clone();
                }
            }
        }
        t.labels = labels_of(
            &t.id,
            s.labels.as_ref(),
            s.mp4_header.as_ref().map(|h| h.is_enabled()),
            &s.raw,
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
        t.mp4_header = s.mp4_header.clone();
        t.raw = s.raw.clone();
        t.labels = labels_of(
            &t.id,
            s.labels.as_ref(),
            s.mp4_header.as_ref().map(|h| h.is_enabled()),
            &s.raw,
            t.labels.as_ref(),
            false,
            prefer_record,
            differences,
        );
    }

    // Tracks the record does not describe come as the file states them.
    let described: HashSet<TrackId> = tracks_of(recorded).map(|(t, ..)| t.clone()).collect();
    let asset = doc.assets.first().map(|a| a.id.clone());
    let off = |enabled: Option<bool>, raw: &[RawField], labels: &mut Option<TrackLabels>| {
        if file_on(enabled, raw, None) == Some(false) {
            labels.get_or_insert_with(TrackLabels::new).default = Some(Stated::new(
                false,
                meedya_composition::Provenance::Translated,
            ));
        }
    };
    let others: Vec<_> = (stated.tracks.iter())
        .filter(|t| !described.contains(&t.id))
        .cloned()
        .map(|mut t| {
            let enabled = t.mp4_header.as_ref().map(|h| h.is_enabled());
            off(enabled, &t.raw, &mut t.labels);
            t
        })
        .collect();
    let companions: Vec<_> = (stated.companion_tracks.iter())
        .filter(|t| !described.contains(&t.id))
        .cloned()
        .map(|mut t| {
            let enabled = t.mp4_header.as_ref().map(|h| h.is_enabled());
            off(enabled, &t.raw, &mut t.labels);
            t
        })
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

    // Tracks the file shows together are not alternatives, so a record's group
    // that says so cannot stand beside the file's layout.
    let mut alternatives = recorded.alternate_groups.clone();
    if let (Some(c), None) = (stated.compositions.first(), either_or) {
        alternatives.retain(|g| {
            let shown: Vec<&TrackId> = (c.views.iter())
                .filter_map(|v| match &v.source {
                    ViewSource::Track(t) if g.members.contains(t) => Some(t),
                    _ => None,
                })
                .collect();
            let together = shown.len() > 1 && g.provenance.is_actionable();
            if together {
                differences.push(Difference {
                    group: PropertyGroup::Groups,
                    subject: Subject::Group(g.id.clone()),
                    file: tree(&shown),
                    record: tree(&g.members),
                });
            }
            !together || prefer_record
        });
    }
    doc.alternate_groups = groups_of(
        &stated.alternate_groups,
        &alternatives,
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
    // The side being used goes in first, so that it wins where two links
    // cannot both stand (such as fallbacks in opposite directions).
    let preferred = if prefer_record {
        &recorded.links
    } else {
        &stated.links
    };
    let refused = place(&mut doc, compositions, links, preferred, &mut left_out);
    for l in refused {
        let file: Vec<_> = (stated.links.iter())
            .filter(|s| s.kind == l.kind && matches!(s.to, LinkTarget::Track(_)))
            .collect();
        if matches!(l.to, LinkTarget::Track(_)) && !file.is_empty() && !stated.links.contains(&l) {
            let shown = |l: &Link| json!({"from": l.from, "kind": l.kind, "to": l.to});
            differences.push(Difference {
                group: PropertyGroup::Links,
                subject: Subject::Track(l.from.clone()),
                file: tree(&file.iter().map(|l| shown(l)).collect::<Vec<_>>()),
                record: tree(&[shown(&l)]),
            });
        }
    }
    doc.default_composition = default.filter(|d| doc.compositions.iter().any(|c| c.id == *d));
    Effective {
        document: doc,
        left_out,
    }
}

/// Adds the compositions and links, leaving out any that no longer fits what
/// was chosen for the tracks and groups. Links equal to a `preferred` one are
/// tried first. The links left out are returned.
fn place(
    doc: &mut VideoPresentation,
    compositions: Vec<Composition>,
    links: Vec<Link>,
    preferred: &[Link],
    left_out: &mut Vec<LeftOut>,
) -> Vec<Link> {
    doc.default_composition = None;
    doc.compositions = compositions;
    doc.links = links;
    if doc.validate().errors.is_empty() {
        return Vec::new();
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
    let wins = |l: &Link| {
        preferred
            .iter()
            .any(|p| p.kind == l.kind && p.from == l.from && p.to == l.to)
    };
    let mut order: Vec<usize> = (0..links.len()).collect();
    order.sort_by_key(|&i| !wins(&links[i]));
    let mut kept = vec![false; links.len()];
    for i in order {
        doc.links.push(links[i].clone());
        if doc.validate().errors.is_empty() {
            kept[i] = true;
        } else {
            doc.links.pop();
        }
    }
    let mut refused = Vec::new();
    doc.links.clear();
    for (l, kept) in links.into_iter().zip(kept) {
        if kept {
            doc.links.push(l);
        } else {
            left_out.push(LeftOut::Link(l.from.clone()));
            refused.push(l);
        }
    }
    refused
}
