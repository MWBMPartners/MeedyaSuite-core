// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.

//! The rules of output planning (issue #161, slice 7; spec section 6).
//!
//! Private. Every function takes the capability table as an argument, so a
//! unit test can try the rules with a table that holds a layout record.
//! Deterministic (no clock, no hash order in any output), bounded (the
//! model's own limits bound the items) and never recursive.

use crate::capability::{
    codec_support, lookup, Cell, CodecSupport, Container, Feature, Holds, Target,
    CAPABILITY_VERSION,
};
use crate::id::{CompositionId, GroupId, TrackId};
use crate::json::SCHEMA_VERSION;
use crate::labels::{CompanionKind, CompanionTrack, TrackLabels};
use crate::links::{Link, LinkKind, LinkTarget};
use crate::model::{Composition, VideoPresentation, VideoTrack, ViewSource};
use crate::mp4_translate::{plan_headers, Difference, PlanError};
use crate::native::Provenance;
use crate::output_plan::{
    file_off_companion, file_off_video, kept_route, record_document, record_holds, record_unfit,
    source_entries, stated_labels, turned, unknown_places, untouched, validate_with, AllowedBy,
    Blocker, Disposition, FlattenRequest, HybridFallback, ItemRef, Kind, LabelField, LayoutAction,
    Loss, LossCode, NewTrack, OutputMode, OutputOptions, OutputPlan, OutputPlanError, Owner,
    PlanWarning, PlannedItem, RecordPlace, MAX_FRAME_RATE, MAX_JOINED, MAX_PLAN_TEXT_BYTES,
    MAX_THREE_D, MAX_UNREADABLE, PLAN_SCHEMA_VERSION,
};
use crate::rational::Rational;
use crate::source_facts::{Hdr, NotReadKind, SourceFacts, ThreeDKind, TrackFacts, MAX_NOT_READ};
use crate::validate::MAX_CANVAS_SIDE;
use meedya_lang::{from_legacy_three_letter, Role};
use std::collections::{BTreeSet, HashMap, HashSet};

// ------------------------------------------------------------ small helpers

#[derive(Debug, Clone)]
struct Spec {
    code: LossCode,
    request: bool,
    detail: Vec<String>,
    /// The layout record keeps it (set by the record pass only).
    kept: bool,
}

#[derive(Debug, Clone)]
struct Dec {
    disp: Disposition,
    losses: Vec<Spec>,
}

impl Dec {
    fn cn() -> Self {
        Self {
            disp: Disposition::CopyNative,
            losses: Vec::new(),
        }
    }
    fn ct() -> Self {
        Self {
            disp: Disposition::CopyTranslated,
            losses: Vec::new(),
        }
    }
    fn reencode() -> Self {
        Self {
            disp: Disposition::NeedsReencode,
            losses: Vec::new(),
        }
    }
    fn dropped(code: LossCode, request: bool) -> Self {
        Self::dropped_with(code, request, Vec::new())
    }
    fn dropped_with(code: LossCode, request: bool, detail: Vec<String>) -> Self {
        Self {
            disp: Disposition::Dropped(code),
            losses: vec![Spec {
                code,
                request,
                detail,
                kept: false,
            }],
        }
    }
    fn not_supported(code: LossCode) -> Self {
        Self {
            disp: Disposition::NotSupported,
            losses: vec![Spec {
                code,
                request: false,
                detail: Vec::new(),
                kept: false,
            }],
        }
    }
    fn lose(mut self, code: LossCode, request: bool, detail: Vec<String>) -> Self {
        self.losses.push(Spec {
            code,
            request,
            detail,
            kept: false,
        });
        self
    }
    fn carried(&self) -> bool {
        matches!(
            self.disp,
            Disposition::CopyNative | Disposition::CopyTranslated
        )
    }
}

fn between_families(src: &Container, tgt: &Container) -> bool {
    (src.is_iso() && tgt.is_matroska_family()) || (src.is_matroska_family() && tgt.is_iso())
}

fn gcd(a: u128, b: u128) -> u128 {
    let (mut a, mut b) = (a, b);
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}

fn gcd_i(a: i128, b: i128) -> i128 {
    gcd(a.unsigned_abs(), b.unsigned_abs()) as i128
}

type Frac = (i128, i128);

fn frac(r: &Rational) -> Frac {
    (i128::from(r.numerator()), i128::from(r.denominator()))
}

fn norm((n, d): Frac) -> Frac {
    let g = gcd_i(n, d).max(1);
    (n / g, d / g)
}

/// Checked arithmetic: `None` means "does not fit", treated by callers as
/// "not exact" or "lost", never a panic.
fn fadd(a: Frac, b: Frac) -> Option<Frac> {
    let n = a.0.checked_mul(b.1)?.checked_add(b.0.checked_mul(a.1)?)?;
    let d = a.1.checked_mul(b.1)?;
    Some(norm((n, d)))
}

fn fneg(a: Frac) -> Option<Frac> {
    Some((a.0.checked_neg()?, a.1))
}

fn fsub(a: Frac, b: Frac) -> Option<Frac> {
    fadd(a, fneg(b)?)
}

fn fcmp(a: Frac, b: Frac) -> Option<std::cmp::Ordering> {
    Some(a.0.checked_mul(b.1)?.cmp(&b.0.checked_mul(a.1)?))
}

fn feq(a: Frac, b: Frac) -> bool {
    fcmp(a, b) == Some(std::cmp::Ordering::Equal)
}

/// True when `a` is a whole number of `1 / ticks` seconds.
fn whole_ticks(a: Frac, ticks: u128) -> bool {
    match i128::try_from(ticks).ok().and_then(|t| a.0.checked_mul(t)) {
        Some(n) => a.1 != 0 && n % a.1 == 0,
        None => false,
    }
}

fn limit_i() -> i64 {
    crate::validate::MAX_TIME_SECONDS
}

fn names(ts: &[TrackId]) -> Vec<String> {
    ts.iter().map(|t| t.to_string()).collect()
}

fn zero() -> Rational {
    Rational::from_integer(0)
}

fn core_eq_video(a: &VideoTrack, b: &VideoTrack) -> bool {
    a.id == b.id
        && a.asset == b.asset
        && a.native_id == b.native_id
        && a.mp4_header == b.mp4_header
        && a.raw == b.raw
        && a.unknown_fields() == b.unknown_fields()
}

fn core_eq_companion(a: &CompanionTrack, b: &CompanionTrack) -> bool {
    a.id == b.id
        && a.asset == b.asset
        && a.kind == b.kind
        && a.native_id == b.native_id
        && a.mp4_header == b.mp4_header
        && a.raw == b.raw
        && a.unknown_fields() == b.unknown_fields()
}

fn is_flatten(m: &OutputMode) -> bool {
    matches!(m, OutputMode::Flatten(_))
}

// ----------------------------------------------------------- input checking

fn check_request(r: &FlattenRequest) -> Result<(), OutputPlanError> {
    if let Some(c) = &r.canvas {
        let ok = |v: &Rational| v.is_positive() && v.at_most(MAX_CANVAS_SIDE);
        if !ok(&c.width) || !ok(&c.height) {
            return Err(OutputPlanError::InvalidRequest {
                what: "a canvas side is not above 0 or is over the limit",
            });
        }
    }
    if let Some(f) = &r.frame_rate {
        if !f.is_positive() || !f.at_most(MAX_FRAME_RATE) {
            return Err(OutputPlanError::InvalidRequest {
                what: "the frame rate is not above 0 or is over 1,000",
            });
        }
    }
    if r.colour
        .as_ref()
        .is_some_and(|c| c.len() > MAX_PLAN_TEXT_BYTES)
    {
        return Err(OutputPlanError::InvalidRequest {
            what: "the colour text is over 256 bytes",
        });
    }
    Ok(())
}

fn check_inputs(
    doc: &VideoPresentation,
    facts: &SourceFacts,
    options: &OutputOptions,
) -> Result<(), OutputPlanError> {
    if doc.schema_version != SCHEMA_VERSION {
        return Err(OutputPlanError::UnsupportedSchema {
            found: doc.schema_version,
        });
    }
    let v = doc.validate();
    if !v.errors.is_empty() {
        return Err(OutputPlanError::InvalidDocument(v.errors));
    }
    if let Some(r) = &facts.as_read {
        let v = r.validate();
        if !v.errors.is_empty() {
            return Err(OutputPlanError::InvalidDocument(v.errors));
        }
    }
    if doc.assets.len() > 1 {
        return Err(OutputPlanError::SeveralAssets {
            found: doc.assets.len(),
        });
    }
    // The facts.
    let mut known: HashSet<&TrackId> = HashSet::new();
    for t in &doc.tracks {
        known.insert(&t.id);
    }
    for t in &doc.companion_tracks {
        known.insert(&t.id);
    }
    if let Some(r) = &facts.as_read {
        for t in &r.tracks {
            known.insert(&t.id);
        }
        for t in &r.companion_tracks {
            known.insert(&t.id);
        }
    }
    let bad = |what| Err(OutputPlanError::InvalidFacts { what });
    if facts.unreadable.len() > MAX_UNREADABLE {
        return bad("more than 512 unreadable tracks");
    }
    if facts.three_d.len() > MAX_THREE_D {
        return bad("more than 256 three_d entries");
    }
    if facts.joined.len() > MAX_JOINED {
        return bad("more than 256 joined entries");
    }
    if facts
        .unreadable
        .iter()
        .any(|u| u.len() > MAX_PLAN_TEXT_BYTES)
    {
        return bad("an unreadable text is over 256 bytes");
    }
    let mut seen: HashSet<&TrackId> = HashSet::new();
    for t in &facts.tracks {
        if !known.contains(&t.track) {
            return bad("a track of the facts is not in the document");
        }
        if !seen.insert(&t.track) {
            return bad("a track of the facts is repeated");
        }
        let limit = Rational::from_integer(crate::validate::MAX_TIME_SECONDS);
        let beyond = |r: &Rational| *r > limit || *r < Rational::from_integer(-limit_i());
        if t.media_end
            .as_ref()
            .is_some_and(|r| beyond(r) || *r <= zero())
            || t.first_picture.as_ref().is_some_and(beyond)
            || t.last_picture.as_ref().is_some_and(beyond)
        {
            return bad("a media end or picture time is beyond the limit or not above 0");
        }
        if let (Some(a), Some(b)) = (&t.first_picture, &t.last_picture) {
            if a > b {
                return bad("the first picture is after the last");
            }
        }
        if t.media_timescale == Some(0) {
            return bad("a media timescale of 0");
        }
    }
    if facts.movie_timescale == Some(0) {
        return bad("a movie timescale of 0");
    }
    if facts.not_read.len() > MAX_NOT_READ {
        return bad("more than 2,048 not_read entries");
    }
    for n in &facts.not_read {
        if n.detail.len() > MAX_PLAN_TEXT_BYTES {
            return bad("a not_read text is over 256 bytes");
        }
        if n.track.as_ref().is_some_and(|t| !known.contains(t))
            || n.to.as_ref().is_some_and(|t| !known.contains(t))
        {
            return bad("a not_read track is not in the document");
        }
    }
    for t in &facts.three_d {
        if !known.contains(&t.track) {
            return bad("a three_d track is not in the document");
        }
        if let ThreeDKind::Planes { tracks, .. } = &t.kind {
            if tracks.len() > MAX_THREE_D || tracks.iter().any(|x| !known.contains(x)) {
                return bad("a plane track is unknown or there are too many");
            }
        }
    }
    for j in &facts.joined {
        if !known.contains(&j.track) {
            return bad("a joined track is not in the document");
        }
        if j.parts.len() > MAX_JOINED || j.parts.iter().any(|x| !known.contains(x)) {
            return bad("a joined part is unknown or there are too many");
        }
    }
    // The request.
    if let crate::output_plan::LossPolicy::Allow(set) = &options.loss_policy {
        if let Some(code) = set.iter().find(|c| !c.can_be_allowed()) {
            return Err(OutputPlanError::CannotBeAllowed { code: *code });
        }
    }
    for t in &options.leave_out {
        if !known.contains(t) {
            return Err(OutputPlanError::UnknownTrack { track: t.clone() });
        }
    }
    if let Some(c) = &options.composition {
        match doc.compositions.iter().find(|x| &x.id == c) {
            None => return Err(OutputPlanError::UnknownComposition),
            Some(x) if !x.provenance.is_actionable() => return Err(OutputPlanError::NotActionable),
            Some(_) => {}
        }
    }
    let video = |t: &TrackId| doc.tracks.iter().any(|x| &x.id == t);
    let picture = |t: &TrackId, what: &'static str| -> Result<(), OutputPlanError> {
        if !known.contains(t) || (!video(t) && !doc.companion_tracks.iter().any(|x| &x.id == t)) {
            return Err(OutputPlanError::UnknownTrack { track: t.clone() });
        }
        if !video(t) || options.leave_out.contains(t) {
            return Err(OutputPlanError::InvalidRequest { what });
        }
        Ok(())
    };
    if let Some(m) = &options.main_video {
        picture(m, "main_video is left out or is not a picture track")?;
    }
    for (g, t) in &options.group_choice {
        let Some(group) = doc.alternate_groups.iter().find(|x| &x.id == g) else {
            return Err(OutputPlanError::InvalidRequest {
                what: "group_choice names a group that is not a picture group",
            });
        };
        if !group.members.contains(t) || options.leave_out.contains(t) {
            return Err(OutputPlanError::InvalidRequest {
                what: "group_choice names a track that is not a member or is left out",
            });
        }
    }
    match &options.mode {
        OutputMode::Flatten(r) | OutputMode::Hybrid(HybridFallback::Render(r)) => check_request(r)?,
        OutputMode::Hybrid(HybridFallback::Existing(t)) => {
            picture(t, "the fallback is left out or is not a picture track")?
        }
        _ => {}
    }
    Ok(())
}

// --------------------------------------------------------------- the planner

struct Planner<'a> {
    doc: &'a VideoPresentation,
    facts: &'a SourceFacts,
    target: &'a Target,
    opts: &'a OutputOptions,
    table: &'a [Cell],
    src: &'a Container,
    tgt: &'a Container,
    kept: bool,
    chosen: Option<&'a Composition>,
    dec: HashMap<ItemRef, Dec>,
    new_tracks_loss: Vec<Spec>,
    // Worked out along the way.
    not_automatic: Vec<TrackId>,
    movie_timescale: Option<u32>,
    new_tracks: Vec<NewTrack>,
    layout: LayoutAction,
    blockers_extra: Vec<Blocker>,
    codec_unchecked: Vec<TrackId>,
    step_unchecked: Vec<TrackId>,
    choices: Vec<PlanWarning>,
    group_missing: HashSet<GroupId>,
    made_automatic: Vec<TrackId>,
}

pub(crate) fn plan(
    doc: &VideoPresentation,
    facts: &SourceFacts,
    target: &Target,
    options: &OutputOptions,
    table: &[Cell],
) -> Result<OutputPlan, OutputPlanError> {
    check_inputs(doc, facts, options)?;
    if matches!(target.container, Container::Other(_)) {
        return Ok(unsupported(doc, facts, target, options));
    }
    // The chosen composition.
    let actionable: Vec<&Composition> = doc
        .compositions
        .iter()
        .filter(|c| c.provenance.is_actionable())
        .collect();
    let needs = !matches!(options.mode, OutputMode::AlternatesOnly);
    let chosen: Option<&Composition> = if !needs {
        None
    } else if let Some(id) = &options.composition {
        doc.compositions.iter().find(|c| &c.id == id)
    } else if let Some(c) = doc
        .default_composition
        .as_ref()
        .and_then(|d| actionable.iter().find(|c| &c.id == d))
    {
        Some(*c)
    } else if actionable.len() == 1 {
        Some(actionable[0])
    } else if actionable.is_empty() {
        None
    } else {
        return Err(OutputPlanError::CompositionNotChosen {
            found: actionable.len(),
        });
    };
    let needs_comp = matches!(options.mode, OutputMode::Flatten(_) | OutputMode::Hybrid(_));
    if needs_comp && chosen.is_none() {
        return Err(OutputPlanError::NoComposition);
    }
    if let (OutputMode::Hybrid(HybridFallback::Existing(t)), Some(c)) = (&options.mode, chosen) {
        let stated = doc.links.iter().any(|l| {
            l.provenance.is_actionable()
                && l.kind == LinkKind::FallbackFor
                && &l.from == t
                && l.to == LinkTarget::Composition(c.id.clone())
        });
        if !stated {
            return Err(OutputPlanError::FallbackNotStated { track: t.clone() });
        }
    }
    let mut p = Planner {
        doc,
        facts,
        target,
        opts: options,
        table,
        src: &facts.container,
        tgt: &target.container,
        kept: kept_route(&facts.container, &target.container),
        chosen,
        dec: HashMap::new(),
        new_tracks_loss: Vec::new(),
        not_automatic: Vec::new(),
        movie_timescale: None,
        new_tracks: Vec::new(),
        layout: LayoutAction::None,
        blockers_extra: Vec::new(),
        codec_unchecked: Vec::new(),
        step_unchecked: Vec::new(),
        choices: Vec::new(),
        group_missing: HashSet::new(),
        made_automatic: Vec::new(),
    };
    p.run()
}

/// Rule 1: an unknown target. Every item `NotSupported`; stop.
fn unsupported(
    doc: &VideoPresentation,
    facts: &SourceFacts,
    target: &Target,
    options: &OutputOptions,
) -> OutputPlan {
    let mut items = Vec::new();
    let mut losses = Vec::new();
    for (item, _) in source_entries(doc, facts) {
        items.push(PlannedItem {
            item: item.clone(),
            disposition: Disposition::NotSupported,
        });
        losses.push(make_loss(
            item,
            &Spec {
                code: LossCode::TargetNotSupported,
                request: false,
                detail: Vec::new(),
                kept: false,
            },
            options,
        ));
    }
    let mut blockers = Vec::new();
    if !losses.is_empty() {
        blockers.push(Blocker::LossesNotAllowed {
            codes: vec![LossCode::TargetNotSupported],
        });
    }
    OutputPlan {
        schema_version: PLAN_SCHEMA_VERSION,
        capability_version: CAPABILITY_VERSION,
        source: facts.container.clone(),
        target: target.clone(),
        mode: options.mode.clone(),
        allowed_losses: allowed_list(options),
        items,
        layout: LayoutAction::None,
        not_automatic: Vec::new(),
        movie_timescale: None,
        new_tracks: Vec::new(),
        losses,
        warnings: facts
            .not_examined
            .iter()
            .map(|w| PlanWarning::NotExamined { what: *w })
            .collect(),
        blockers,
    }
}

fn allowed_list(options: &OutputOptions) -> Vec<LossCode> {
    match &options.loss_policy {
        crate::output_plan::LossPolicy::Refuse => Vec::new(),
        crate::output_plan::LossPolicy::Allow(s) => s.iter().copied().collect(),
    }
}

fn make_loss(item: ItemRef, s: &Spec, options: &OutputOptions) -> Loss {
    let allowed_by = if s.request {
        Some(AllowedBy::Request)
    } else if s.code.can_be_allowed() && options.loss_policy.allows(s.code) {
        Some(AllowedBy::Policy)
    } else {
        None
    };
    Loss {
        item,
        code: s.code,
        severity: s.code.severity(),
        allowed_by,
        detail: s.detail.clone(),
        waiting_for: s.code.waiting_for().map(str::to_string),
        kept_in_record: s.kept,
    }
}

impl<'a> Planner<'a> {
    // ------------------------------------------------------------ lookups

    fn read(&self) -> Option<&'a VideoPresentation> {
        self.facts.as_read.as_deref()
    }

    fn flatten(&self) -> bool {
        is_flatten(&self.opts.mode)
    }

    fn left(&self, t: &TrackId) -> bool {
        self.opts.leave_out.contains(t)
    }

    fn is_video(&self, t: &TrackId) -> bool {
        self.doc.tracks.iter().any(|x| &x.id == t)
    }

    fn companion(&self, t: &TrackId) -> Option<&'a CompanionTrack> {
        self.doc.companion_tracks.iter().find(|x| &x.id == t)
    }

    fn facts_of(&self, t: &TrackId) -> Option<&'a TrackFacts> {
        self.facts.tracks.iter().find(|x| &x.track == t)
    }

    fn unchanged_ok(&self) -> bool {
        self.kept
    }

    fn cell(&self, f: Feature) -> Option<&'a Cell> {
        lookup(self.table, f, self.tgt)
    }

    fn dec_of(&self, i: &ItemRef) -> Option<&Dec> {
        self.dec.get(i)
    }

    fn shown_by(&self, c: &Composition, t: &TrackId) -> bool {
        c.views.iter().any(|v| match &v.source {
            ViewSource::Track(x) => x == t,
            ViewSource::AlternateGroup(g) => self
                .doc
                .alternate_groups
                .iter()
                .find(|x| &x.id == g)
                .is_some_and(|g| g.members.contains(t)),
        })
    }

    fn is_plain(&self, c: &Composition) -> bool {
        c.views.len() == 1 && {
            let v = &c.views[0];
            matches!(v.source, ViewSource::Track(_))
                && v.rect.x == zero()
                && v.rect.y == zero()
                && v.rect.width == c.canvas.width
                && v.rect.height == c.canvas.height
                && v.rotation.is_none()
                && !v.mirrored
                && v.shown.is_none()
        }
    }

    fn layout_carried(&self) -> bool {
        !self.flatten()
            && self.chosen.is_some_and(|c| {
                self.dec_of(&ItemRef::Composition(c.id.clone()))
                    .is_some_and(Dec::carried)
            })
    }

    // -------------------------------------------------------------- the run

    fn run(&mut self) -> Result<OutputPlan, OutputPlanError> {
        let entries = source_entries(self.doc, self.facts);
        let (shown, not_chosen) = self.shown_tracks();
        self.decide_tracks(&shown);
        self.decide_groups();
        self.decide_compositions(&shown);
        let drawn = self.flatten()
            || matches!(
                self.opts.mode,
                OutputMode::Hybrid(HybridFallback::Render(_))
            );
        if drawn
            && self.chosen.is_some_and(|c| {
                self.dec
                    .get(&ItemRef::Composition(c.id.clone()))
                    .is_some_and(|d| d.disp == Disposition::Dropped(LossCode::NamesMissingTrack))
            })
        {
            return Err(OutputPlanError::InvalidRequest {
                what: "a track the drawn picture needs is left out",
            });
        }
        self.decide_not_automatic(&shown);
        self.decide_layout();
        self.decide_turns();
        self.decide_not_read(&shown);
        self.decide_time_maps(&shown);
        self.decide_labels(&shown);
        self.decide_links();
        self.decide_facts_items();
        self.decide_unknown_fields(&entries);
        self.decide_hybrid_and_flatten_tracks(&shown, &not_chosen);
        self.record_pass(&entries);
        self.assemble(entries, &shown, &not_chosen)
    }

    // ----------------------------------------------- flatten: what is drawn

    /// The pictures a flatten (or a rendered fallback) would draw, in view
    /// order, and the groups with no member chosen.
    fn shown_tracks(&self) -> (Vec<TrackId>, Vec<GroupId>) {
        let mut shown: Vec<TrackId> = Vec::new();
        let mut not_chosen: Vec<GroupId> = Vec::new();
        let wanted = self.flatten()
            || matches!(
                self.opts.mode,
                OutputMode::Hybrid(HybridFallback::Render(_))
            );
        let Some(c) = self.chosen.filter(|_| wanted) else {
            return (shown, not_chosen);
        };
        for v in &c.views {
            match &v.source {
                ViewSource::Track(t) => {
                    if !self.left(t) && !shown.contains(t) {
                        shown.push(t.clone());
                    }
                }
                ViewSource::AlternateGroup(g) => {
                    let group = self.doc.alternate_groups.iter().find(|x| &x.id == g);
                    let pick = self
                        .opts
                        .group_choice
                        .get(g)
                        .or_else(|| group.and_then(|x| x.default.as_ref()))
                        .filter(|t| !self.left(t));
                    match pick {
                        Some(t) => {
                            if !shown.contains(t) {
                                shown.push(t.clone());
                            }
                        }
                        None => {
                            let left_over: Vec<&TrackId> = group
                                .map(|x| x.members.iter().filter(|m| !self.left(m)).collect())
                                .unwrap_or_default();
                            if self.flatten() && left_over.len() == 1 {
                                if !shown.contains(left_over[0]) {
                                    shown.push(left_over[0].clone());
                                }
                            } else if !not_chosen.contains(g) {
                                not_chosen.push(g.clone());
                            }
                        }
                    }
                }
            }
        }
        (shown, not_chosen)
    }

    // -------------------------------------------------------- rule 2: tracks

    fn field_losses(&self, t: &VideoTrack) -> Vec<String> {
        let raw = |name: &str| {
            t.raw
                .iter()
                .find(|r| r.name == name)
                .map(|r| r.value.as_str())
        };
        let not_zero = |name: &str| raw(name).is_some_and(|v| v != "0");
        let mut out = Vec::new();
        if self.src.is_matroska_family() && self.tgt.is_iso() {
            for n in [
                "PixelCropTop",
                "PixelCropBottom",
                "PixelCropLeft",
                "PixelCropRight",
            ] {
                if not_zero(n) {
                    out.push(n.to_string());
                }
            }
            for (n, px) in [
                ("DisplayWidth", "PixelWidth"),
                ("DisplayHeight", "PixelHeight"),
            ] {
                if let Some(d) = raw(n) {
                    if raw(px) != Some(d) {
                        out.push(n.to_string());
                    }
                }
            }
            if not_zero("DisplayUnit") {
                out.push("DisplayUnit".to_string());
            }
            if raw("FlagInterlaced") == Some("1") {
                out.push("FlagInterlaced".to_string());
            }
            if not_zero("AlphaMode") {
                out.push("AlphaMode".to_string());
            }
            if raw("Projection").is_some() {
                out.push("Projection".to_string());
            }
        } else if *self.src == Container::Matroska && *self.tgt == Container::WebM {
            if not_zero("DisplayUnit") {
                out.push("DisplayUnit".to_string());
            }
            if raw("Projection").is_some() {
                out.push("Projection".to_string());
            }
        }
        out
    }

    /// The codec rule: `Some(decision)` when the track cannot be carried.
    fn codec_check(&mut self, id: &TrackId, kind: Option<CompanionKind>) -> Option<Dec> {
        if self.src == self.tgt {
            return None;
        }
        if kind == Some(CompanionKind::Other) {
            return if self.kept {
                None
            } else {
                Some(Dec::not_supported(LossCode::TrackNotHeld))
            };
        }
        let codec = self.facts_of(id).and_then(|f| f.codec.clone());
        match codec {
            Some(c) => match codec_support(&c, self.tgt) {
                CodecSupport::NotHeld(_) => Some(Dec::not_supported(LossCode::TrackNotHeld)),
                CodecSupport::NotChecked(_) => {
                    self.codec_unchecked.push(id.clone());
                    None
                }
                CodecSupport::Held(_) => None,
                #[allow(unreachable_patterns)]
                _ => None,
            },
            None => {
                if *self.tgt == Container::WebM {
                    Some(Dec::not_supported(LossCode::CodecNotKnown))
                } else {
                    self.codec_unchecked.push(id.clone());
                    None
                }
            }
        }
    }

    fn decide_tracks(&mut self, shown: &[TrackId]) {
        let doc = self.doc;
        for t in &doc.tracks {
            let d = self.decide_one_track(&t.id, Some(t), None, shown);
            self.dec.insert(ItemRef::Track(t.id.clone()), d);
        }
        for t in &doc.companion_tracks {
            let d = self.decide_one_track(&t.id, None, Some(t), shown);
            self.dec.insert(ItemRef::Track(t.id.clone()), d);
        }
        // Tracks the reader had and the document lost; tracks it could not read.
        if let Some(r) = self.read() {
            let mut ids: Vec<&TrackId> = r.tracks.iter().map(|t| &t.id).collect();
            ids.extend(r.companion_tracks.iter().map(|t| &t.id));
            for id in ids {
                let item = ItemRef::RemovedTrack(id.clone());
                if self.dec.contains_key(&item) {
                    continue;
                }
                let d = if self.left(id) {
                    Dec::dropped(LossCode::TrackLeftOut, true)
                } else {
                    Dec::dropped(LossCode::TrackRemoved, false)
                };
                // Only tracks the document no longer has appear as items.
                let in_doc = self.is_video(id) || self.companion(id).is_some();
                if !in_doc {
                    self.dec.insert(item, d);
                }
            }
        }
        for i in 0..self.facts.unreadable.len() {
            self.dec.insert(
                ItemRef::Unreadable(i),
                Dec::dropped(LossCode::TrackUnreadable, false),
            );
        }
    }

    fn decide_one_track(
        &mut self,
        id: &TrackId,
        video: Option<&VideoTrack>,
        comp: Option<&CompanionTrack>,
        shown: &[TrackId],
    ) -> Dec {
        if self.left(id) {
            return Dec::dropped(LossCode::TrackLeftOut, true);
        }
        if video.is_some() && self.flatten() {
            if !shown.contains(id) {
                return Dec::dropped(LossCode::VideoNotInFlatten, false);
            }
            let mut d = Dec::reencode().lose(LossCode::OriginalReplaced, true, Vec::new());
            match self.facts_of(id).and_then(|f| f.hdr) {
                Some(Hdr::Static) => d = d.lose(LossCode::HdrLost, false, Vec::new()),
                Some(Hdr::Dynamic) => d = d.lose(LossCode::DynamicHdrLost, false, Vec::new()),
                _ => {}
            }
            if self.facts_of(id).and_then(|f| f.eyes_in_stream) == Some(true) {
                d = d.lose(LossCode::StereoLost, false, Vec::new());
            }
            return d;
        }
        if let Some(refused) = self.codec_check(id, comp.map(|c| c.kind)) {
            return refused;
        }
        let unchanged = self.unchanged_ok()
            && self.read().is_some_and(|r| {
                if let Some(v) = video {
                    r.tracks.iter().any(|x| core_eq_video(x, v))
                } else if let Some(c) = comp {
                    r.companion_tracks.iter().any(|x| core_eq_companion(x, c))
                } else {
                    false
                }
            });
        if unchanged {
            return Dec::cn();
        }
        let mut d = Dec::ct();
        if let Some(v) = video {
            let lost = self.field_losses(v);
            if !lost.is_empty() {
                d = d.lose(LossCode::TrackFieldLost, false, lost);
            }
        }
        d
    }

    // ------------------------------------------------------- rule 3: groups

    fn decide_groups(&mut self) {
        let doc = self.doc;
        for (video, groups) in [
            (true, &doc.alternate_groups),
            (false, &doc.companion_groups),
        ] {
            for g in groups {
                let d = self.decide_group(g, video);
                if video && !d.carried() {
                    if let Disposition::Dropped(LossCode::NamesMissingTrack) = d.disp {
                        self.group_missing.insert(g.id.clone());
                    }
                }
                let item = if video {
                    ItemRef::AlternateGroup(g.id.clone())
                } else {
                    ItemRef::CompanionGroup(g.id.clone())
                };
                self.dec.insert(item, d);
            }
        }
    }

    fn decide_group(&self, g: &crate::model::AlternateGroup, video: bool) -> Dec {
        let gone: Vec<TrackId> = g.members.iter().filter(|m| self.left(m)).cloned().collect();
        if video && self.flatten() {
            return Dec::dropped(LossCode::LayoutFlattened, true);
        }
        if !gone.is_empty() && g.members.len() - gone.len() <= 1 {
            return Dec::dropped_with(LossCode::NamesMissingTrack, true, names(&gone));
        }
        let unchanged = gone.is_empty()
            && self.unchanged_ok()
            && self.read().is_some_and(|r| {
                let list = if video {
                    &r.alternate_groups
                } else {
                    &r.companion_groups
                };
                list.iter().any(|x| x == g)
            });
        if unchanged {
            return Dec::cn();
        }
        if !g.provenance.is_actionable() {
            return Dec::dropped(LossCode::RecordLost, false);
        }
        if self.tgt.is_matroska_family() {
            return Dec::dropped(
                if video {
                    LossCode::AlternatesLost
                } else {
                    LossCode::CompanionGroupLost
                },
                false,
            );
        }
        let mut d = Dec::ct();
        if !gone.is_empty() {
            d = d.lose(LossCode::GroupMemberLeftOut, true, names(&gone));
        }
        d
    }

    // ------------------------------------------------- rule 4: compositions

    fn composition_unchanged(&self, c: &Composition) -> bool {
        if !self.unchanged_ok() {
            return false;
        }
        let Some(r) = self.read() else { return false };
        if !r.compositions.iter().any(|x| x.same_apart_from_view_ids(c)) {
            return false;
        }
        for v in &c.views {
            let members: Vec<&TrackId> = match &v.source {
                ViewSource::Track(t) => vec![t],
                ViewSource::AlternateGroup(g) => {
                    let same = self
                        .doc
                        .alternate_groups
                        .iter()
                        .find(|x| &x.id == g)
                        .zip(r.alternate_groups.iter().find(|x| &x.id == g))
                        .is_some_and(|(a, b)| a == b);
                    if !same {
                        return false;
                    }
                    self.doc
                        .alternate_groups
                        .iter()
                        .find(|x| &x.id == g)
                        .map(|x| x.members.iter().collect())
                        .unwrap_or_default()
                }
            };
            for t in members {
                let a = self.doc.tracks.iter().find(|x| &x.id == t);
                let b = r.tracks.iter().find(|x| &x.id == t);
                match (a, b) {
                    (Some(a), Some(b)) if a.mp4_header == b.mp4_header => {}
                    _ => return false,
                }
            }
        }
        true
    }

    /// The tracks a composition shows that are turned or mirrored, in view
    /// order.
    fn turned_in(&self, c: &Composition) -> Vec<String> {
        let mut out: Vec<TrackId> = Vec::new();
        for v in &c.views {
            let members: Vec<&TrackId> = match &v.source {
                ViewSource::Track(t) => vec![t],
                ViewSource::AlternateGroup(g) => self
                    .doc
                    .alternate_groups
                    .iter()
                    .find(|x| &x.id == g)
                    .map(|x| x.members.iter().collect())
                    .unwrap_or_default(),
            };
            for t in members {
                if !out.contains(t) && turned(self.doc, self.read(), t) {
                    out.push(t.clone());
                }
            }
        }
        names(&out)
    }

    /// A turned picture is never lost without a name: when the layout that
    /// would carry the turn is not carried, the track says so.
    fn decide_turns(&mut self) {
        if !self.src.is_iso() {
            return;
        }
        let doc = self.doc;
        for t in &doc.tracks {
            let item = ItemRef::Track(t.id.clone());
            if !self.dec.get(&item).is_some_and(Dec::carried) {
                continue;
            }
            if !turned(doc, self.read(), &t.id) {
                continue;
            }
            let shown_by_chosen = self.chosen.is_some_and(|c| self.shown_by(c, &t.id));
            let ok = match &self.layout {
                LayoutAction::KeepFileValues => true,
                LayoutAction::Write(c) => {
                    self.tgt.is_iso()
                        || doc
                            .compositions
                            .iter()
                            .find(|x| &x.id == c)
                            .is_some_and(|x| self.shown_by(x, &t.id))
                }
                LayoutAction::None => {
                    shown_by_chosen
                        && self
                            .chosen
                            .and_then(|c| self.dec.get(&ItemRef::Composition(c.id.clone())))
                            .is_some_and(|d| match d.disp {
                                Disposition::Dropped(code) => !code.is_request_only(),
                                _ => false,
                            })
                }
            };
            if ok {
                continue;
            }
            if let Some(d) = self.dec.get_mut(&item) {
                d.disp = Disposition::CopyTranslated;
                match d
                    .losses
                    .iter_mut()
                    .find(|l| l.code == LossCode::TrackFieldLost)
                {
                    Some(l) => l.detail.push("matrix".to_string()),
                    None => d.losses.push(Spec {
                        code: LossCode::TrackFieldLost,
                        request: false,
                        detail: vec!["matrix".to_string()],
                        kept: false,
                    }),
                }
            }
        }
    }

    fn decide_compositions(&mut self, _shown: &[TrackId]) {
        let doc = self.doc;
        for c in &doc.compositions {
            let d = self.decide_composition(c);
            for (i, v) in c.views.iter().enumerate() {
                if v.shown.is_none() {
                    continue;
                }
                let item = ItemRef::Schedule {
                    composition: c.id.clone(),
                    view: i,
                };
                let sd = self.decide_schedule(c, i, &d);
                self.dec.insert(item, sd);
            }
            self.dec.insert(ItemRef::Composition(c.id.clone()), d);
        }
    }

    fn decide_schedule(&self, c: &Composition, view: usize, comp: &Dec) -> Dec {
        match comp.disp {
            Disposition::NeedsReencode => Dec::reencode(),
            Disposition::Dropped(code) => {
                let request = comp.losses.iter().any(|l| l.code == code && l.request);
                Dec::dropped(code, request)
            }
            Disposition::CopyNative
                if self.read().is_some_and(|r| {
                    r.compositions
                        .iter()
                        .find(|x| x.id == c.id)
                        .and_then(|x| x.views.get(view))
                        .zip(c.views.get(view))
                        .is_some_and(|(a, b)| a.same_apart_from_id(b))
                }) =>
            {
                Dec::cn()
            }
            _ => Dec::dropped(LossCode::ScheduleLost, false),
        }
    }

    fn decide_composition(&self, c: &Composition) -> Dec {
        if matches!(self.opts.mode, OutputMode::AlternatesOnly) {
            return Dec::dropped(LossCode::CompositionLeftOut, true);
        }
        let is_chosen = self.chosen.is_some_and(|x| x.id == c.id);
        if !is_chosen {
            return if c.provenance.is_actionable() {
                Dec::dropped(LossCode::ExtraCompositionLost, false)
            } else {
                Dec::dropped(LossCode::RecordLost, false)
            };
        }
        // A part of a layout is never presented as the whole.
        let mut missing: Vec<TrackId> = Vec::new();
        for v in &c.views {
            match &v.source {
                ViewSource::Track(t) if self.left(t) => missing.push(t.clone()),
                ViewSource::AlternateGroup(g) => {
                    if let Some(x) = self.doc.alternate_groups.iter().find(|x| &x.id == g) {
                        if self.group_missing.contains(g) || x.members.iter().all(|m| self.left(m))
                        {
                            missing.extend(x.members.iter().filter(|m| self.left(m)).cloned());
                        }
                    }
                }
                _ => {}
            }
        }
        if !missing.is_empty() {
            return Dec::dropped_with(LossCode::NamesMissingTrack, true, names(&missing));
        }
        if self.flatten() {
            return Dec::reencode().lose(LossCode::LayoutFlattened, true, Vec::new());
        }
        if self.composition_unchanged(c) {
            return Dec::cn();
        }
        let plain = self.is_plain(c);
        if self.tgt.is_matroska_family() && !plain {
            return Dec::dropped_with(LossCode::CompositionLost, false, self.turned_in(c));
        }
        let plan = plan_headers(self.doc, &c.id);
        let not_left = |t: &TrackId| !self.left(t);
        match plan {
            Err(PlanError::DoesNotFit { track, .. }) => Dec::dropped_with(
                LossCode::PlacementNotStorable,
                false,
                vec![track.to_string()],
            ),
            Err(_) => Dec::dropped(LossCode::PlacementNotStorable, false),
            Ok(h) => {
                let mut d = Dec::ct();
                let mut placement: Vec<TrackId> = Vec::new();
                let mut fit: Vec<TrackId> = Vec::new();
                let mut canvas = false;
                for x in &h.differences {
                    match x {
                        Difference::Placement { track, .. } if not_left(track) => {
                            placement.push(track.clone())
                        }
                        Difference::Fit { track, .. } if not_left(track) => fit.push(track.clone()),
                        Difference::Canvas { .. } => canvas = true,
                        _ => {}
                    }
                }
                if self.tgt.is_matroska_family() {
                    // The display size is whole pixels.
                    placement.clear();
                    canvas = false;
                    if c.canvas.width.denominator() != 1 || c.canvas.height.denominator() != 1 {
                        if let Some(ViewSource::Track(t)) = c.views.first().map(|v| &v.source) {
                            placement.push(t.clone());
                        }
                    }
                }
                if !placement.is_empty() {
                    d = d.lose(LossCode::PlacementRounded, false, names(&placement));
                }
                if !fit.is_empty() {
                    d = d.lose(LossCode::FitChanged, false, names(&fit));
                }
                if canvas {
                    d = d.lose(LossCode::CanvasChanged, false, Vec::new());
                }
                d
            }
        }
    }

    /// The pictures of the document are those the file had, none is left out,
    /// and the route and mode keep the file's own values: the video part of
    /// the "keep the file's values" test.
    fn pictures_as_read(&self) -> bool {
        let doc = self.doc;
        self.kept
            && !matches!(
                self.opts.mode,
                OutputMode::Flatten(_) | OutputMode::AlternatesOnly
            )
            && self.read().is_some_and(|r| {
                doc.tracks.len() == r.tracks.len()
                    && doc
                        .tracks
                        .iter()
                        .zip(&r.tracks)
                        .all(|(a, b)| core_eq_video(a, b))
                    && doc.alternate_groups == r.alternate_groups
                    && doc.compositions.len() == r.compositions.len()
                    && doc
                        .compositions
                        .iter()
                        .zip(&r.compositions)
                        .all(|(a, b)| a.same_apart_from_view_ids(b))
                    && !doc.tracks.iter().any(|t| self.left(&t.id))
            })
    }

    /// The composition chosen is the one the file's own reader made default
    /// (or neither has one).
    fn same_default_composition(&self) -> bool {
        let Some(r) = self.read() else { return false };
        let read_default = r.default_composition.clone().or_else(|| {
            if r.compositions.len() == 1 {
                Some(r.compositions[0].id.clone())
            } else {
                None
            }
        });
        self.chosen.map(|c| c.id.clone()) == read_default
    }

    /// Every carried track's on/off value is the file's own.
    fn on_off_as_read(&self) -> bool {
        let Some(r) = self.read() else { return false };
        for t in self.doc.tracks.iter().filter(|t| !self.left(&t.id)) {
            let was = r.tracks.iter().find(|x| x.id == t.id).map(file_off_video);
            if was != Some(self.not_automatic.contains(&t.id)) {
                return false;
            }
        }
        for t in self
            .doc
            .companion_tracks
            .iter()
            .filter(|t| !self.left(&t.id))
        {
            let was = r
                .companion_tracks
                .iter()
                .find(|x| x.id == t.id)
                .map(file_off_companion);
            if was != Some(self.not_automatic.contains(&t.id)) {
                return false;
            }
        }
        true
    }

    fn decide_layout(&mut self) {
        let keep =
            self.pictures_as_read() && self.on_off_as_read() && self.same_default_composition();
        self.layout = if keep {
            LayoutAction::KeepFileValues
        } else if let (true, Some(c)) = (self.layout_carried(), self.chosen) {
            LayoutAction::Write(c.id.clone())
        } else {
            LayoutAction::None
        };
    }

    // ------------------------------------------- rule 9: not chosen by itself

    fn marked_off_video(&self, t: &VideoTrack) -> bool {
        file_off_video(t)
    }

    fn marked_off_companion(&self, t: &CompanionTrack) -> bool {
        file_off_companion(t)
    }

    fn untouched_kind(&self, kind: Kind) -> bool {
        untouched(
            self.doc,
            self.read(),
            self.kept,
            self.flatten(),
            &|t| self.left(t),
            kind,
        )
    }

    fn decide_not_automatic(&mut self, shown: &[TrackId]) {
        let doc = self.doc;
        let mut out: Vec<TrackId> = Vec::new();
        let mut made: Vec<TrackId> = Vec::new();
        let fallback = match &self.opts.mode {
            OutputMode::Hybrid(HybridFallback::Existing(t)) => Some(t.clone()),
            _ => None,
        };
        let render = matches!(
            self.opts.mode,
            OutputMode::Hybrid(HybridFallback::Render(_))
        );
        let hybrid = fallback.is_some() || render;
        let carried = self.layout_carried();
        // A group's default that was left out is ignored.
        let opts = self.opts;
        let nondefault_in = |groups: &[crate::model::AlternateGroup], t: &TrackId| {
            groups.iter().any(|g| {
                g.provenance.is_actionable()
                    && g.members.contains(t)
                    && g.default
                        .as_ref()
                        .is_some_and(|d| d != t && !opts.leave_out.contains(d))
            })
        };
        // A track an actionable group states as its default: the old header
        // mark on it is not a reason to switch it off.
        let is_default_in = |groups: &[crate::model::AlternateGroup], t: &TrackId| {
            groups
                .iter()
                .any(|g| g.provenance.is_actionable() && g.default.as_ref() == Some(t))
        };
        // Video.
        let mut candidates: Vec<TrackId> = Vec::new();
        if !self.flatten() {
            let unchanged_layout =
                !hybrid && self.pictures_as_read() && (carried || self.opts.main_video.is_none());
            for v in doc.tracks.iter().filter(|v| !self.left(&v.id)) {
                let id = &v.id;
                candidates.push(id.clone());
                let na = if unchanged_layout {
                    self.marked_off_video(v)
                } else if hybrid && !carried {
                    // The fallback is the automatic one; every other picture is not.
                    fallback.as_ref() != Some(id)
                } else if hybrid && fallback.as_ref() == Some(id) {
                    true
                } else if carried {
                    let c = self.chosen;
                    // A track a view names directly is never "not the default".
                    let direct = c.is_some_and(|c| {
                        c.views
                            .iter()
                            .any(|v| matches!(&v.source, ViewSource::Track(x) if x == id))
                    });
                    !c.is_some_and(|c| self.shown_by(c, id))
                        || (nondefault_in(&doc.alternate_groups, id) && !direct)
                } else if let Some(m) = &self.opts.main_video {
                    m != id
                } else {
                    nondefault_in(&doc.alternate_groups, id)
                        || (self.marked_off_video(v) && !is_default_in(&doc.alternate_groups, id))
                };
                if na {
                    out.push(id.clone());
                }
            }
        }
        // Never every picture switched off.
        let render_automatic = render && !carried && !shown.is_empty();
        if !candidates.is_empty()
            && candidates.iter().all(|c| out.contains(c))
            && !self.untouched_kind(Kind::Picture)
            && !self.flatten()
            && !render_automatic
        {
            let pick: Option<TrackId> = if candidates.len() == 1 {
                Some(candidates[0].clone())
            } else {
                let groups: Vec<&crate::model::AlternateGroup> = doc
                    .alternate_groups
                    .iter()
                    .filter(|g| g.provenance.is_actionable())
                    .collect();
                let one = groups
                    .iter()
                    .find(|g| candidates.iter().all(|c| g.members.contains(c)));
                match one {
                    Some(g) => g
                        .default
                        .as_ref()
                        .filter(|d| candidates.contains(d))
                        .cloned()
                        .or_else(|| g.members.iter().find(|m| candidates.contains(m)).cloned()),
                    None => None,
                }
            };
            match pick {
                Some(t) => {
                    out.retain(|x| x != &t);
                    made.push(t);
                }
                None => self.blockers_extra.push(Blocker::RelationNotStated {
                    tracks: candidates.clone(),
                }),
            }
        }
        // Sound, subtitles, others.
        let from_matroska = self.src.is_matroska_family() && self.tgt.is_iso();
        for kind in [
            CompanionKind::Audio,
            CompanionKind::Subtitle,
            CompanionKind::Other,
        ] {
            let tracks: Vec<&CompanionTrack> = doc
                .companion_tracks
                .iter()
                .filter(|t| t.kind == kind && !self.left(&t.id))
                .collect();
            let in_group = |t: &TrackId| {
                doc.companion_groups
                    .iter()
                    .any(|g| g.provenance.is_actionable() && g.members.contains(t))
            };
            let mut special: HashSet<&TrackId> = HashSet::new();
            let mut others_of_kind: Vec<TrackId> = Vec::new();
            if from_matroska && kind != CompanionKind::Other {
                let cands: Vec<&&CompanionTrack> =
                    tracks.iter().filter(|t| !in_group(&t.id)).collect();
                let kept: Option<&TrackId> = cands
                    .iter()
                    .find(|t| stored_default_true(t.labels.as_ref()))
                    .map(|t| &t.id)
                    .or_else(|| {
                        if kind == CompanionKind::Audio {
                            cands
                                .iter()
                                .find(|t| !self.marked_off_companion(t))
                                .or_else(|| cands.first())
                                .map(|t| &t.id)
                        } else {
                            None
                        }
                    });
                let others: Vec<TrackId> = cands
                    .iter()
                    .filter(|t| Some(&t.id) != kept)
                    .map(|t| t.id.clone())
                    .collect();
                if let Some(k) = kept {
                    if cands
                        .iter()
                        .find(|t| &t.id == k)
                        .is_some_and(|t| self.marked_off_companion(t))
                    {
                        made.push(k.clone());
                    }
                }
                for t in &cands {
                    special.insert(&t.id);
                }
                others_of_kind = others.clone();
                if !others.is_empty() {
                    self.choices.push(PlanWarning::AutomaticChoiceMade {
                        kind,
                        kept: kept.cloned(),
                        others: others.clone(),
                    });
                }
            }
            let mut kind_out: Vec<TrackId> = Vec::new();
            for t in &tracks {
                let special_na = others_of_kind.contains(&t.id);
                let non_default = nondefault_in(&doc.companion_groups, &t.id);
                let ordinary = !special.contains(&t.id)
                    && (non_default
                        || (self.marked_off_companion(t)
                            && !is_default_in(&doc.companion_groups, &t.id)));
                if special_na || ordinary {
                    kind_out.push(t.id.clone());
                }
            }
            // Never every sound switched off (also when flattening).
            if kind == CompanionKind::Audio
                && !tracks.is_empty()
                && tracks.iter().all(|t| kind_out.contains(&t.id))
                && !self.untouched_kind(Kind::Companion(kind))
            {
                let off_raw = |t: &CompanionTrack| {
                    t.raw
                        .iter()
                        .any(|r| r.name == "FlagEnabled" && r.value == "0")
                };
                let mut order: Vec<&CompanionTrack> = Vec::new();
                for g in doc
                    .companion_groups
                    .iter()
                    .filter(|g| g.provenance.is_actionable())
                {
                    if let Some(d) = g.default.as_ref().filter(|d| !self.left(d)) {
                        if let Some(t) = tracks.iter().find(|t| &t.id == d) {
                            order.push(t);
                        }
                    }
                }
                order.extend(tracks.iter().copied());
                let pick = order
                    .iter()
                    .find(|t| !off_raw(t))
                    .or_else(|| order.first())
                    .map(|t| t.id.clone());
                if let Some(p) = pick {
                    kind_out.retain(|x| x != &p);
                    made.push(p);
                }
            }
            out.extend(kind_out);
        }
        // When the file itself had nothing of a kind playing by itself, the
        // one the plan (or the request's `main_video`) switches on is still
        // a track the plan made automatic: say so.
        if let Some(r) = self.read() {
            let pics_all_off = !r.tracks.is_empty() && r.tracks.iter().all(file_off_video);
            if pics_all_off {
                for v in doc.tracks.iter().filter(|v| !self.left(&v.id)) {
                    if !out.contains(&v.id)
                        && !made.contains(&v.id)
                        && file_off_video(v)
                        && !self.flatten()
                    {
                        made.push(v.id.clone());
                    }
                }
            }
            let sounds: Vec<&CompanionTrack> = r
                .companion_tracks
                .iter()
                .filter(|t| t.kind == CompanionKind::Audio)
                .collect();
            if !sounds.is_empty() && sounds.iter().all(|t| file_off_companion(t)) {
                for t in doc
                    .companion_tracks
                    .iter()
                    .filter(|t| t.kind == CompanionKind::Audio && !self.left(&t.id))
                {
                    if !out.contains(&t.id) && !made.contains(&t.id) && file_off_companion(t) {
                        made.push(t.id.clone());
                    }
                }
            }
        }
        // Pictures first in the list of tracks made automatic.
        let mut pictures: Vec<TrackId> = Vec::new();
        let mut others: Vec<TrackId> = Vec::new();
        for t in made {
            if self.is_video(&t) {
                pictures.push(t);
            } else {
                others.push(t);
            }
        }
        pictures.append(&mut others);
        self.made_automatic = pictures;
        self.not_automatic = out;
    }

    // ------------------------------------- what the reader could not read

    fn in_document(&self, t: &TrackId) -> bool {
        self.is_video(t) || self.companion(t).is_some()
    }

    fn decide_not_read(&mut self, shown: &[TrackId]) {
        let facts = self.facts;
        for (i, n) in facts.not_read.iter().enumerate() {
            let item = ItemRef::NotRead(i);
            if !crate::output_plan::not_read_is_item(self.doc, facts, n) {
                continue;
            }
            let own = match n.what {
                NotReadKind::Timing => LossCode::TimeMapLost,
                NotReadKind::TrailingGap => LossCode::TimeNotExact,
                NotReadKind::DeadReference => LossCode::RecordLost,
                NotReadKind::Reference | NotReadKind::Links | NotReadKind::Notes => {
                    LossCode::LinkLost
                }
                NotReadKind::SharedNumber => LossCode::CompanionGroupLost,
                NotReadKind::Language => LossCode::LanguageLost,
                NotReadKind::Title => LossCode::TitleLost,
                NotReadKind::StereoMark => LossCode::StereoMarkLost,
            };
            let detail = vec![n.detail.clone()];
            let picture = |t: &Option<TrackId>| t.as_ref().is_some_and(|t| self.is_video(t));
            let d = if n.track.as_ref().is_some_and(|t| self.left(t)) {
                Dec::dropped_with(LossCode::TrackLeftOut, true, detail)
            } else if n.to.as_ref().is_some_and(|t| self.left(t)) {
                Dec::dropped_with(LossCode::NamesMissingTrack, true, detail)
            } else if self.flatten() && picture(&n.track) && {
                let t = n.track.as_ref().unwrap();
                !shown.contains(t)
            } {
                Dec::dropped_with(LossCode::VideoNotInFlatten, false, detail)
            } else if self.flatten() && picture(&n.track) && n.what == NotReadKind::Language {
                Dec::dropped_with(LossCode::OriginalReplaced, true, detail)
            } else if self.flatten() && (picture(&n.track) || picture(&n.to)) {
                Dec::dropped_with(own, false, detail)
            } else if self.kept && n.to.as_ref().is_none_or(|t| self.in_document(t)) {
                Dec::cn()
            } else {
                Dec::dropped_with(own, false, detail)
            };
            self.dec.insert(item, d);
        }
    }

    // ---------------------------------------------------- rule 5: time maps

    /// Matroska family: a map is held only as one segment starting at 0 or
    /// later. The front is lost when the first picture is before the source
    /// start (a hidden picture would appear); the back when the last picture
    /// would be cut. What cannot be checked is `trim_not_checked`.
    fn matroska_map(&self, id: &TrackId, map: &crate::time::TimeMap) -> Dec {
        let lost = || Dec::dropped(LossCode::TimeMapLost, false);
        if map.segments.len() != 1 {
            return lost();
        }
        let sg = &map.segments[0];
        if sg.start < zero() {
            return lost();
        }
        let f = self.facts_of(id);
        let first = f.and_then(|f| f.first_picture);
        let last = f.and_then(|f| f.last_picture);
        let media_end = f.and_then(|f| f.media_end);
        let src = frac(&sg.source_start);
        // Front.
        let mut unchecked = false;
        match first {
            Some(fp) => {
                if fcmp(frac(&fp), src) != Some(std::cmp::Ordering::Greater) && !feq(frac(&fp), src)
                {
                    return lost();
                }
            }
            None => {
                if sg.source_start < zero() {
                    return lost();
                }
                if sg.source_start != zero() {
                    unchecked = true;
                }
            }
        }
        // Back.
        if let Some(end) = &sg.end {
            let played_to = fsub(frac(end), frac(&sg.start)).and_then(|l| fadd(src, l));
            let at_or_past = |x: Frac, strict: bool| match played_to.and_then(|p| fcmp(p, x)) {
                Some(std::cmp::Ordering::Greater) => true,
                Some(std::cmp::Ordering::Equal) => !strict,
                _ => false,
            };
            let fine = media_end.is_some_and(|m| at_or_past(frac(&m), false))
                || last.is_some_and(|l| at_or_past(frac(&l), true));
            if !fine {
                if last.is_some() || media_end.is_some() {
                    return lost();
                }
                unchecked = true;
            }
        }
        let mut d = Dec::ct();
        let (n, dd) = frac(&sg.start);
        if (n * 1_000_000_000) % dd != 0 {
            d = d.lose(LossCode::TimeNotExact, false, vec![id.to_string()]);
        }
        if unchecked {
            d = d.lose(LossCode::TrimNotChecked, false, vec![id.to_string()]);
        }
        d
    }

    fn decide_time_maps(&mut self, shown: &[TrackId]) {
        let doc = self.doc;
        // First pass: decide each map; ISO edit lists are collected so the
        // movie timescale can be worked out for all of them together.
        struct Edit {
            item: ItemRef,
            dens: Vec<u128>,
            times: Vec<Frac>,
            inexact: bool,
        }
        let mut edits: Vec<Edit> = Vec::new();
        // Kept (copied as they are) maps that are not whole: their bottom
        // numbers count in the movie timescale already in the file.
        let mut kept_dens: Vec<u128> = Vec::new();
        let mut kept_items: Vec<ItemRef> = Vec::new();
        for t in &doc.tracks {
            let Some(map) = &t.time_map else { continue };
            let item = ItemRef::TimeMap(t.id.clone());
            let facts = self.facts_of(&t.id);
            let (media_end, media_ts) = (
                facts.and_then(|f| f.media_end),
                facts.and_then(|f| f.media_timescale),
            );
            if self.left(&t.id) {
                self.dec
                    .insert(item, Dec::dropped(LossCode::TrackLeftOut, true));
                continue;
            }
            if self.flatten() {
                let d = if shown.contains(&t.id) {
                    Dec::reencode()
                } else {
                    Dec::dropped(LossCode::VideoNotInFlatten, false)
                };
                self.dec.insert(item, d);
                continue;
            }
            let segs = &map.segments;
            let whole = crate::output_plan::map_is_whole(map, media_end.as_ref());
            let unchanged = self.unchanged_ok()
                && self.read().is_some_and(|r| {
                    r.tracks
                        .iter()
                        .find(|x| x.id == t.id)
                        .is_some_and(|x| x.time_map.as_ref() == Some(map))
                });
            if unchanged {
                if self.tgt.is_iso() && !whole {
                    for s in segs {
                        kept_dens.push(u128::from(s.start.denominator()));
                        match &s.end {
                            Some(e) => kept_dens.push(u128::from(e.denominator())),
                            None => {
                                let e = media_end.and_then(|m| {
                                    fsub(fadd(frac(&s.start), frac(&m))?, frac(&s.source_start))
                                });
                                if let Some(e) = e {
                                    kept_dens.push(e.1.unsigned_abs());
                                }
                            }
                        }
                    }
                    kept_items.push(item.clone());
                }
                self.dec.insert(item, Dec::cn());
                continue;
            }
            if !map.provenance.is_actionable() {
                self.dec
                    .insert(item, Dec::dropped(LossCode::RecordLost, false));
                continue;
            }
            if self.tgt.is_matroska_family() {
                let d = self.matroska_map(&t.id, map);
                self.dec.insert(item, d);
                continue;
            }
            // ISO.
            if whole {
                self.dec.insert(item, Dec::ct());
                continue;
            }
            let neg = segs
                .iter()
                .any(|s| s.start < zero() || s.source_start < zero());
            let open_bad = segs.iter().any(|s| {
                s.end.is_none()
                    && match media_end {
                        None => true,
                        Some(m) => m <= s.source_start,
                    }
            });
            let mut dens: Vec<u128> = Vec::new();
            let mut times: Vec<Frac> = Vec::new();
            let mut inexact = false;
            let mut unchecked = false;
            let mut overflow = false;
            if !neg && !open_bad {
                for s in segs {
                    dens.push(u128::from(s.start.denominator()));
                    times.push(frac(&s.start));
                    match &s.end {
                        Some(e) => {
                            dens.push(u128::from(e.denominator()));
                            times.push(frac(e));
                        }
                        None => {
                            let m = media_end.map(|m| frac(&m)).unwrap_or((0, 1));
                            match fadd(frac(&s.start), m)
                                .and_then(|x| fsub(x, frac(&s.source_start)))
                            {
                                Some(e) => {
                                    dens.push(e.1.unsigned_abs());
                                    times.push(e);
                                }
                                None => overflow = true,
                            }
                        }
                    }
                    match media_ts {
                        Some(ts) => {
                            let (n, d) = frac(&s.source_start);
                            if n.checked_mul(i128::from(ts)).is_none_or(|x| x % d != 0) {
                                inexact = true;
                            }
                        }
                        None => {
                            if s.source_start != zero() {
                                unchecked = true;
                            }
                        }
                    }
                }
            }
            if neg || open_bad || overflow {
                self.dec
                    .insert(item, Dec::dropped(LossCode::TimeMapLost, false));
                continue;
            }
            if unchecked && !self.step_unchecked.contains(&t.id) {
                self.step_unchecked.push(t.id.clone());
            }
            edits.push(Edit {
                item: item.clone(),
                dens,
                times,
                inexact,
            });
            self.dec.insert(item, Dec::ct());
        }
        if edits.is_empty() {
            self.movie_timescale = None;
            return;
        }
        // The movie timescale (spec: one timescale for everything in the
        // file). A kept file's own timescale and kept edit lists still count
        // in the old one.
        let limit = u128::from(u32::MAX);
        let mut not_exact: Vec<ItemRef> = Vec::new();
        let mark = |v: &mut Vec<ItemRef>, i: &ItemRef| {
            if !v.contains(i) {
                v.push(i.clone());
            }
        };
        for e in &edits {
            if e.inexact {
                mark(&mut not_exact, &e.item);
            }
        }
        {
            // Base B.
            let mut base: u128 = 1;
            let mut base_overflow = false;
            let mut base_kept = false;
            if self.kept {
                if let Some(ts) = self.facts.movie_timescale {
                    base = u128::from(ts);
                    base_kept = true;
                } else if !kept_dens.is_empty() {
                    base_kept = true;
                    for d in &kept_dens {
                        let d = (*d).max(1);
                        base = base / gcd(base, d) * d;
                        if base > limit {
                            base_overflow = true;
                            break;
                        }
                    }
                }
                if self.facts.movie_timescale.is_none() {
                    // What was not examined may still count in the old step.
                    let mut list: Vec<TrackId> = Vec::new();
                    let unread = |id: &TrackId| {
                        self.facts.not_read.iter().enumerate().any(|(i, n)| {
                            n.what == NotReadKind::Timing
                                && n.track.as_ref() == Some(id)
                                && self
                                    .dec
                                    .get(&ItemRef::NotRead(i))
                                    .is_some_and(|d| d.disp == Disposition::CopyNative)
                        })
                    };
                    for t in &doc.tracks {
                        if unread(&t.id) {
                            list.push(t.id.clone());
                        }
                    }
                    for t in &doc.companion_tracks {
                        if self
                            .dec
                            .get(&ItemRef::Track(t.id.clone()))
                            .is_some_and(Dec::carried)
                        {
                            list.push(t.id.clone());
                        }
                    }
                    for id in list {
                        if !self.step_unchecked.contains(&id) {
                            self.step_unchecked.push(id);
                        }
                    }
                }
            }
            if base_overflow {
                self.movie_timescale = None;
                for e in &edits {
                    mark(&mut not_exact, &e.item);
                }
                for i in &kept_items {
                    if let Some(d) = self.dec.get_mut(i) {
                        d.disp = Disposition::CopyTranslated;
                    }
                    mark(&mut not_exact, i);
                }
            } else {
                let mut l = base;
                let mut fits = true;
                'all: for e in &edits {
                    for d in &e.dens {
                        let d = (*d).max(1);
                        l = l / gcd(l, d) * d;
                        if l > limit {
                            fits = false;
                            break 'all;
                        }
                    }
                }
                if fits {
                    self.movie_timescale = u32::try_from(l).ok();
                } else if base_kept {
                    self.movie_timescale = u32::try_from(base).ok();
                    for e in &edits {
                        if e.times.iter().any(|t| !whole_ticks(*t, base)) {
                            mark(&mut not_exact, &e.item);
                        }
                    }
                } else {
                    self.movie_timescale = None;
                    for e in &edits {
                        mark(&mut not_exact, &e.item);
                    }
                }
            }
        }
        for item in not_exact {
            let track = match &item {
                ItemRef::TimeMap(t) => t.to_string(),
                _ => String::new(),
            };
            if let Some(d) = self.dec.get_mut(&item) {
                d.losses.push(Spec {
                    code: LossCode::TimeNotExact,
                    request: false,
                    detail: vec![track],
                    kept: false,
                });
            }
        }
    }

    // -------------------------------------------------------- rule 6: labels

    fn decide_labels(&mut self, shown: &[TrackId]) {
        let doc = self.doc;
        for t in &doc.tracks {
            if let Some(l) = &t.labels {
                self.decide_label_set(&t.id, true, None, l, shown);
            }
        }
        for t in &doc.companion_tracks {
            if let Some(l) = &t.labels {
                self.decide_label_set(&t.id, false, Some(t), l, shown);
            }
        }
    }

    fn forced_link_names(&self, t: &TrackId) -> bool {
        self.doc.links.iter().any(|l| {
            l.provenance.is_actionable()
                && l.kind == LinkKind::ForcedSubtitles
                && l.to == LinkTarget::Track(t.clone())
                && !self.left(&l.from)
        })
    }

    fn decide_label_set(
        &mut self,
        id: &TrackId,
        video: bool,
        comp: Option<&CompanionTrack>,
        labels: &TrackLabels,
        shown: &[TrackId],
    ) {
        for field in stated_labels(labels) {
            let item = ItemRef::Label {
                track: id.clone(),
                field,
            };
            let d = self.decide_label(id, video, comp, labels, field, shown);
            self.dec.insert(item, d);
        }
    }

    fn decide_label(
        &self,
        id: &TrackId,
        video: bool,
        comp: Option<&CompanionTrack>,
        labels: &TrackLabels,
        field: LabelField,
        shown: &[TrackId],
    ) -> Dec {
        if self.left(id) {
            return Dec::dropped(LossCode::TrackLeftOut, true);
        }
        if video && self.flatten() {
            return if shown.contains(id) {
                Dec::dropped(LossCode::OriginalReplaced, true)
            } else {
                Dec::dropped(LossCode::VideoNotInFlatten, false)
            };
        }
        let provenance = match field {
            LabelField::Language => labels.language.as_ref().map(|s| s.provenance),
            LabelField::Original => labels.original.as_ref().map(|s| s.provenance),
            LabelField::Default => labels.default.as_ref().map(|s| s.provenance),
            LabelField::Roles => labels.roles.as_ref().map(|s| s.provenance),
            LabelField::Title => labels.title.as_ref().map(|s| s.provenance),
        };
        let unchanged = self.unchanged_ok()
            && self.read().is_some_and(|r| {
                let rl = r
                    .tracks
                    .iter()
                    .find(|x| &x.id == id)
                    .and_then(|x| x.labels.as_ref())
                    .or_else(|| {
                        r.companion_tracks
                            .iter()
                            .find(|x| &x.id == id)
                            .and_then(|x| x.labels.as_ref())
                    });
                rl.is_some_and(|rl| match field {
                    LabelField::Language => rl.language == labels.language,
                    LabelField::Original => rl.original == labels.original,
                    LabelField::Default => {
                        rl.default == labels.default && {
                            // The track must also be on or off as the file had it.
                            let was_off = r
                                .tracks
                                .iter()
                                .find(|x| &x.id == id)
                                .map(file_off_video)
                                .or_else(|| {
                                    r.companion_tracks
                                        .iter()
                                        .find(|x| &x.id == id)
                                        .map(file_off_companion)
                                });
                            was_off == Some(self.not_automatic.contains(id))
                        }
                    }
                    LabelField::Roles => rl.roles == labels.roles,
                    LabelField::Title => rl.title == labels.title,
                })
            });
        if unchanged {
            return Dec::cn();
        }
        if provenance.is_some_and(|p| !p.is_actionable()) {
            return Dec::dropped(LossCode::RecordLost, false);
        }
        let webm = *self.tgt == Container::WebM;
        let iso = self.tgt.is_iso();
        match field {
            LabelField::Language => {
                let value = labels
                    .language
                    .as_ref()
                    .map(|s| s.value.as_str())
                    .unwrap_or("");
                if from_legacy_three_letter(value).is_none() {
                    Dec::dropped(LossCode::LanguageLost, false)
                } else if webm && value.contains('-') {
                    Dec::ct().lose(LossCode::LanguageShortened, false, vec![value.to_string()])
                } else {
                    Dec::ct()
                }
            }
            LabelField::Title => {
                if iso {
                    Dec::dropped(LossCode::TitleLost, false)
                } else {
                    Dec::ct()
                }
            }
            LabelField::Original => {
                if *self.tgt == Container::Matroska {
                    Dec::ct()
                } else {
                    Dec::dropped(LossCode::OriginalFlagLost, false)
                }
            }
            LabelField::Default => {
                let stated = labels.default.as_ref().map(|s| s.value).unwrap_or(false);
                let automatic = !self.not_automatic.contains(id);
                if stated != automatic {
                    if !stated && self.made_automatic.contains(id) {
                        // Nothing else of its kind would play by itself; the
                        // warning says so.
                        Dec::ct()
                    } else {
                        Dec::dropped(LossCode::DefaultFlagLost, false)
                    }
                } else {
                    Dec::ct()
                }
            }
            LabelField::Roles => {
                let roles: Vec<Role> = labels
                    .roles
                    .as_ref()
                    .map(|s| s.value.clone())
                    .unwrap_or_default();
                if roles.is_empty() {
                    return if *self.tgt == Container::Matroska {
                        Dec::ct()
                    } else {
                        Dec::dropped(LossCode::RolesLost, false)
                    };
                }
                let subtitle = comp.is_some_and(|c| c.kind == CompanionKind::Subtitle);
                let clcp = comp
                    .is_some_and(|c| c.raw.iter().any(|r| r.name == "hdlr" && r.value == "clcp"));
                let held = |r: &Role| match (self.tgt, r) {
                    (
                        Container::Matroska,
                        Role::AudioDescription | Role::Commentary | Role::Sdh,
                    ) => true,
                    (Container::Matroska | Container::WebM, Role::Forced) => subtitle,
                    (Container::Mp4 | Container::Mov, Role::Sdh) => clcp,
                    (Container::Mp4 | Container::Mov, Role::Forced) => self.forced_link_names(id),
                    _ => false,
                };
                let lost: Vec<String> = roles
                    .iter()
                    .filter(|r| !held(r))
                    .map(|r| r.as_str().to_string())
                    .collect();
                if lost.is_empty() {
                    Dec::ct()
                } else if lost.len() == roles.len() {
                    Dec::dropped_with(LossCode::RolesLost, false, lost)
                } else {
                    Dec::ct().lose(LossCode::RolesLost, false, lost)
                }
            }
        }
    }

    // --------------------------------------------------------- rule 7: links

    fn is_picture_ref(&self, l: &Link) -> bool {
        self.is_video(&l.from)
            || match &l.to {
                LinkTarget::Track(t) => self.is_video(t),
                _ => true,
            }
    }

    fn iso_holds_link(&self, l: &Link) -> bool {
        let audio = |t: &TrackId| {
            self.companion(t)
                .is_some_and(|c| c.kind == CompanionKind::Audio)
        };
        let to_track = matches!(l.to, LinkTarget::Track(_));
        match l.kind {
            LinkKind::FallbackFor => {
                audio(&l.from) && matches!(&l.to, LinkTarget::Track(t) if audio(t))
            }
            LinkKind::DefaultSubtitles | LinkKind::ForcedSubtitles => to_track,
            LinkKind::SubtitlesFor => {
                to_track
                    && self.companion(&l.from).is_some_and(|c| {
                        c.raw.iter().any(|r| r.name == "hdlr" && r.value == "clcp")
                    })
            }
            _ => false,
        }
    }

    fn lost_code(&self, l: &Link) -> LossCode {
        match l.kind {
            LinkKind::DefaultSubtitles | LinkKind::ForcedSubtitles => LossCode::SubtitleChoiceLost,
            LinkKind::FallbackFor
                if matches!(l.to, LinkTarget::Composition(_) | LinkTarget::View { .. }) =>
            {
                LossCode::FallbackLinkLost
            }
            _ => LossCode::LinkLost,
        }
    }

    fn target_dropped(&self, l: &Link) -> bool {
        let group_carried = |g: &GroupId| {
            [
                ItemRef::AlternateGroup(g.clone()),
                ItemRef::CompanionGroup(g.clone()),
            ]
            .iter()
            .filter_map(|i| self.dec_of(i))
            .any(Dec::carried)
        };
        let comp_carried = |c: &CompositionId| {
            self.dec_of(&ItemRef::Composition(c.clone()))
                .is_some_and(Dec::carried)
        };
        match &l.to {
            LinkTarget::Track(t) => !(self.in_document(t) && !self.left(t)),
            LinkTarget::AlternateGroup(g) => !group_carried(g),
            LinkTarget::Composition(c) => !comp_carried(c),
            LinkTarget::View {
                composition,
                source,
            } => {
                !comp_carried(composition)
                    || matches!(source, ViewSource::AlternateGroup(g) if !group_carried(g))
            }
        }
    }

    fn decide_links(&mut self) {
        let doc = self.doc;
        for (i, l) in doc.links.iter().enumerate() {
            let left_to = match &l.to {
                LinkTarget::Track(t) => self.left(t),
                LinkTarget::View {
                    source: ViewSource::Track(t),
                    ..
                } => self.left(t),
                _ => false,
            };
            let d = if self.left(&l.from) || left_to {
                Dec::dropped(LossCode::NamesMissingTrack, true)
            } else if self.flatten() && self.is_picture_ref(l) {
                Dec::dropped(LossCode::LinkLost, false)
            } else if self.unchanged_ok()
                && self.read().is_some_and(|r| r.links.contains(l))
                && !self.target_dropped(l)
            {
                Dec::cn()
            } else if !l.provenance.is_actionable() {
                Dec::dropped(LossCode::RecordLost, false)
            } else if self.target_dropped(l) {
                Dec::dropped(self.lost_code(l), false)
            } else if self.tgt.is_iso() && self.iso_holds_link(l) {
                Dec::ct()
            } else {
                Dec::dropped(self.lost_code(l), false)
            };
            self.dec.insert(ItemRef::Link(i), d);
        }
    }

    // ------------------------------------------------- rule 8: 3D and joined

    fn decide_facts_items(&mut self) {
        let facts = self.facts;
        let tgt = self.tgt;
        for (i, t) in facts.three_d.iter().enumerate() {
            let planes = matches!(t.kind, ThreeDKind::Planes { .. });
            let lost_code = if planes {
                LossCode::StereoPairLost
            } else {
                LossCode::StereoMarkLost
            };
            let mut involved: Vec<&TrackId> = vec![&t.track];
            if let ThreeDKind::Planes { tracks, .. } = &t.kind {
                involved.extend(tracks.iter());
            }
            let all_in_doc = involved.iter().all(|x| self.in_document(x));
            let d = if involved.iter().any(|x| self.left(x)) {
                Dec::dropped(LossCode::NamesMissingTrack, true)
            } else if !all_in_doc {
                Dec::dropped(lost_code, false)
            } else if self.flatten() {
                Dec::dropped(LossCode::StereoLost, false)
            } else if self.kept {
                Dec::cn()
            } else {
                let holds = match (&t.kind, tgt) {
                    (_, Container::Matroska) => true,
                    (ThreeDKind::Packed { mode }, Container::WebM) => {
                        matches!(mode, 0..=3 | 11)
                    }
                    _ => false,
                };
                if holds {
                    Dec::ct()
                } else {
                    Dec::dropped(lost_code, false)
                }
            };
            self.dec.insert(ItemRef::ThreeD(i), d);
        }
        for (i, j) in facts.joined.iter().enumerate() {
            let all_in_doc =
                self.in_document(&j.track) && j.parts.iter().all(|x| self.in_document(x));
            let d = if self.left(&j.track) || j.parts.iter().any(|x| self.left(x)) {
                Dec::dropped(LossCode::NamesMissingTrack, true)
            } else if !all_in_doc || self.flatten() {
                Dec::dropped(LossCode::JoinedPartsLost, false)
            } else if self.kept {
                Dec::cn()
            } else if *tgt == Container::Matroska {
                Dec::ct()
            } else {
                Dec::dropped(LossCode::JoinedPartsLost, false)
            };
            self.dec.insert(ItemRef::Joined(i), d);
        }
    }

    // ----------------------------------------------------- unknown fields

    fn decide_unknown_fields(&mut self, entries: &[(ItemRef, Owner)]) {
        let read_places = self.read().map(unknown_places);
        for (item, owner) in entries {
            let ItemRef::UnknownFields(place) = item else {
                continue;
            };
            let inherited = match owner {
                Owner::Item(o) => self.dec.get(o).and_then(|d| match d.disp {
                    Disposition::Dropped(c)
                        if c.is_request_only() || c == LossCode::VideoNotInFlatten =>
                    {
                        Some(Dec::dropped(c, c.is_request_only()))
                    }
                    Disposition::NeedsReencode => {
                        Some(Dec::dropped(LossCode::OriginalReplaced, true))
                    }
                    _ => None,
                }),
                Owner::None => None,
            };
            let owner_gone = match owner {
                Owner::Item(o) => self.dec.get(o).is_some_and(|d| !d.carried()),
                Owner::None => false,
            };
            let d = match inherited {
                Some(d) => d,
                None if owner_gone => Dec::dropped(LossCode::UnknownFieldLost, false),
                None => {
                    let mine = unknown_places(self.doc)
                        .into_iter()
                        .find(|(p, _, _)| p == place)
                        .map(|(_, _, m)| m.clone());
                    let same = self.unchanged_ok()
                        && read_places.as_ref().is_some_and(|rp| {
                            rp.iter()
                                .any(|(p, _, m)| p == place && Some((*m).clone()) == mine)
                        });
                    if same {
                        Dec::cn()
                    } else {
                        Dec::dropped(LossCode::UnknownFieldLost, false)
                    }
                }
            };
            self.dec.insert(item.clone(), d);
        }
    }

    // ----------------------------------------- flatten and hybrid new tracks

    fn decide_hybrid_and_flatten_tracks(&mut self, shown: &[TrackId], not_chosen: &[GroupId]) {
        for g in not_chosen {
            self.blockers_extra
                .push(Blocker::MemberNotChosen { group: g.clone() });
        }
        let Some(c) = self.chosen else { return };
        match &self.opts.mode {
            OutputMode::Flatten(req) if !shown.is_empty() => {
                self.new_tracks.push(NewTrack {
                    composition: c.id.clone(),
                    shows: shown.to_vec(),
                    request: req.clone(),
                    automatic: true,
                    stands_in: false,
                });
            }
            OutputMode::Hybrid(HybridFallback::Render(req)) if !shown.is_empty() => {
                self.new_tracks.push(NewTrack {
                    composition: c.id.clone(),
                    shows: shown.to_vec(),
                    request: req.clone(),
                    automatic: !self.layout_carried(),
                    stands_in: true,
                });
                self.new_tracks_loss.push(Spec {
                    code: LossCode::FallbackLinkLost,
                    request: false,
                    detail: Vec::new(),
                    kept: false,
                });
            }
            _ => {}
        }
    }

    // ------------------------------------------------------ rule 10: record

    /// What the container cannot hold and the record can (issue #170;
    /// decision D-067). The loss stays listed and keeps needing approval.
    fn record_pass(&mut self, entries: &[(ItemRef, Owner)]) {
        if !matches!(
            self.opts.mode,
            OutputMode::TracksWithRecord | OutputMode::Hybrid(_)
        ) {
            return;
        }
        let waits = |c: LossCode| c.waiting_for() == Some("#170");
        let needed = self
            .dec
            .values()
            .any(|d| d.losses.iter().any(|l| waits(l.code)))
            || self.new_tracks_loss.iter().any(|l| waits(l.code));
        if !needed {
            return;
        }
        // What a record of this output would hold.
        let items: Vec<PlannedItem> = entries
            .iter()
            .filter_map(|(item, _)| {
                self.dec.get(item).map(|d| PlannedItem {
                    item: item.clone(),
                    disposition: d.disp,
                })
            })
            .collect();
        let kept = record_document(self.doc, &items);
        let held: Vec<&ItemRef> = entries
            .iter()
            .map(|(item, _)| item)
            .filter(|item| {
                self.dec
                    .get(*item)
                    .is_some_and(|d| d.losses.iter().any(|l| waits(l.code)))
                    && record_holds(self.doc, &kept, item)
            })
            .collect();
        // The new fallback picture's link to what it stands in for.
        let fallback = self
            .new_tracks
            .iter()
            .any(|n| n.stands_in && kept.compositions.iter().any(|c| c.id == n.composition));
        if held.is_empty() && !(fallback && self.new_tracks_loss.iter().any(|l| waits(l.code))) {
            return;
        }
        // Only now is it known that a record would hold something.
        let holds = self
            .cell(Feature::LayoutRecord)
            .is_some_and(|c| matches!(c.holds, Holds::Native | Holds::Subset));
        if !holds || self.opts.record == RecordPlace::NotOffered {
            self.blockers_extra.push(Blocker::RecordMissing);
            return;
        }
        let problem = match self.opts.record {
            RecordPlace::Unavailable(problem) => Some(problem),
            _ => record_unfit(self.doc, &kept, &self.new_tracks),
        };
        if let Some(problem) = problem {
            self.blockers_extra
                .push(Blocker::RecordUnavailable { problem });
            return;
        }
        for item in held {
            let Some(d) = self.dec.get_mut(item) else {
                continue;
            };
            match d.disp {
                Disposition::Dropped(c) if waits(c) => d.disp = Disposition::KeptAsRecord,
                // Dropped for another reason: the record changes nothing.
                Disposition::Dropped(_) | Disposition::NotSupported => continue,
                _ => {}
            }
            for l in d.losses.iter_mut().filter(|l| waits(l.code)) {
                l.kept = true;
            }
        }
        if fallback {
            for l in self.new_tracks_loss.iter_mut().filter(|l| waits(l.code)) {
                l.kept = true;
            }
        }
    }

    // ------------------------------------------------------------- assemble

    fn item_feature(&self, item: &ItemRef) -> Option<Feature> {
        Some(match item {
            ItemRef::TimeMap(_) => Feature::TimeMap,
            ItemRef::Label { field, .. } => match field {
                LabelField::Language => Feature::Language,
                LabelField::Original => Feature::OriginalFlag,
                LabelField::Default => Feature::AutomaticChoice,
                LabelField::Roles => Feature::Roles,
                LabelField::Title => Feature::Title,
            },
            ItemRef::AlternateGroup(_) => Feature::VideoAlternates,
            ItemRef::CompanionGroup(_) => Feature::CompanionAlternates,
            ItemRef::Composition(c) => {
                let plain = self
                    .doc
                    .compositions
                    .iter()
                    .find(|x| &x.id == c)
                    .is_some_and(|x| self.is_plain(x));
                if plain {
                    Feature::PlainPicture
                } else {
                    Feature::Layout
                }
            }
            ItemRef::Schedule { .. } => Feature::ViewSchedule,
            ItemRef::Link(i) => {
                let l = self.doc.links.get(*i)?;
                match l.kind {
                    LinkKind::FallbackFor if self.iso_holds_link(l) => Feature::SoundFallback,
                    LinkKind::DefaultSubtitles | LinkKind::ForcedSubtitles => {
                        Feature::SubtitleChoice
                    }
                    LinkKind::SubtitlesFor if self.iso_holds_link(l) => Feature::Captions,
                    _ => Feature::OtherLinks,
                }
            }
            ItemRef::ThreeD(i) => match self.facts.three_d.get(*i)?.kind {
                ThreeDKind::Packed { .. } => Feature::Packed3d,
                ThreeDKind::Planes { .. } => Feature::Planes3d,
            },
            ItemRef::Joined(_) => Feature::JoinedParts,
            _ => return None,
        })
    }

    fn assemble(
        &mut self,
        entries: Vec<(ItemRef, Owner)>,
        shown: &[TrackId],
        not_chosen: &[GroupId],
    ) -> Result<OutputPlan, OutputPlanError> {
        let mut items = Vec::with_capacity(entries.len());
        let mut losses = Vec::new();
        let mut unverified: BTreeSet<Feature> = BTreeSet::new();
        let mut missing: Vec<crate::output_plan::PlanFault> = Vec::new();
        for (item, _) in &entries {
            let Some(d) = self.dec.get(item) else {
                missing.push(crate::output_plan::PlanFault::MissingItem(item.clone()));
                continue;
            };
            items.push(PlannedItem {
                item: item.clone(),
                disposition: d.disp,
            });
            for s in &d.losses {
                losses.push(make_loss(item.clone(), s, self.opts));
            }
            if d.disp == Disposition::CopyTranslated {
                if let Some(f) = self.item_feature(item) {
                    if let Some(cell) = self.cell(f) {
                        if matches!(cell.evidence, crate::capability::Evidence::Unverified(_)) {
                            unverified.insert(f);
                        }
                    }
                }
            }
        }
        if !missing.is_empty() {
            return Err(OutputPlanError::InvalidResult(missing));
        }
        for (i, s) in self.new_tracks_loss.iter().enumerate() {
            let _ = i;
            losses.push(make_loss(ItemRef::NewTrack(0), s, self.opts));
        }
        // Rule 9: several pictures that would play together on top of each other.
        let mut blockers: Vec<Blocker> = Vec::new();
        let mut unallowed: Vec<LossCode> = losses
            .iter()
            .filter(|l| l.allowed_by.is_none())
            .map(|l| l.code)
            .collect();
        unallowed.sort();
        unallowed.dedup();
        if !unallowed.is_empty() {
            blockers.push(Blocker::LossesNotAllowed { codes: unallowed });
        }
        if self.tgt.is_iso()
            && self.layout == LayoutAction::None
            && !matches!(
                self.opts.mode,
                OutputMode::Flatten(_) | OutputMode::Hybrid(_)
            )
        {
            let auto: Vec<TrackId> = self
                .doc
                .tracks
                .iter()
                .filter(|t| !self.left(&t.id) && !self.not_automatic.contains(&t.id))
                .map(|t| t.id.clone())
                .collect();
            let one_group = self.doc.alternate_groups.iter().any(|g| {
                auto.iter().all(|t| g.members.contains(t))
                    && self
                        .dec_of(&ItemRef::AlternateGroup(g.id.clone()))
                        .is_some_and(Dec::carried)
            });
            if auto.len() >= 2 && !one_group {
                blockers.push(Blocker::RelationNotStated { tracks: auto });
            }
        }
        blockers.append(&mut self.blockers_extra);
        let warnings = self.warnings(&unverified, shown);
        let _ = not_chosen;
        let plan = OutputPlan {
            schema_version: PLAN_SCHEMA_VERSION,
            capability_version: CAPABILITY_VERSION,
            source: self.src.clone(),
            target: self.target.clone(),
            mode: self.opts.mode.clone(),
            allowed_losses: allowed_list(self.opts),
            items,
            layout: self.layout.clone(),
            not_automatic: self.not_automatic.clone(),
            movie_timescale: self.movie_timescale,
            new_tracks: self.new_tracks.clone(),
            losses,
            warnings,
            blockers,
        };
        let faults = validate_with(self.table, self.doc, self.facts, &plan);
        if faults.is_empty() {
            Ok(plan)
        } else {
            Err(OutputPlanError::InvalidResult(faults))
        }
    }

    fn warnings(&self, unverified: &BTreeSet<Feature>, shown: &[TrackId]) -> Vec<PlanWarning> {
        let mut w = Vec::new();
        let group_carried = self.doc.alternate_groups.iter().any(|g| {
            self.dec_of(&ItemRef::AlternateGroup(g.id.clone()))
                .is_some_and(Dec::carried)
        });
        let not_plain = self.layout_carried() && self.chosen.is_some_and(|c| !self.is_plain(c));
        if not_plain || group_carried || matches!(self.opts.mode, OutputMode::Hybrid(_)) {
            w.push(PlanWarning::PlayersNotMeasured);
        }
        if !unverified.is_empty() {
            w.push(PlanWarning::FormatTextNotChecked {
                features: unverified.iter().copied().collect(),
            });
        }
        if self.target.profile.is_some() {
            w.push(PlanWarning::ProfileNotChecked);
        }
        if !self.codec_unchecked.is_empty() {
            let mut t = self.codec_unchecked.clone();
            t.dedup();
            w.push(PlanWarning::CodecNotChecked { tracks: t });
        }
        if between_families(self.src, self.tgt) {
            let tracks: Vec<TrackId> = self
                .doc
                .tracks
                .iter()
                .filter(|t| {
                    self.dec_of(&ItemRef::Track(t.id.clone()))
                        .is_some_and(|d| d.disp == Disposition::CopyTranslated)
                })
                .filter(|t| {
                    self.facts_of(&t.id).is_some_and(|f| {
                        f.hdr == Some(Hdr::Dynamic) || f.eyes_in_stream == Some(true)
                    })
                })
                .map(|t| t.id.clone())
                .collect();
            if !tracks.is_empty() {
                w.push(PlanWarning::StreamExtrasNotChecked { tracks });
            }
        }
        if self.src != self.tgt && !(self.src.is_iso() && self.tgt.is_iso()) {
            let tracks: Vec<TrackId> = self
                .doc
                .tracks
                .iter()
                .map(|t| &t.id)
                .chain(self.doc.companion_tracks.iter().map(|t| &t.id))
                .filter(|id| {
                    self.dec_of(&ItemRef::Track((*id).clone()))
                        .is_some_and(Dec::carried)
                        && self
                            .facts_of(id)
                            .is_some_and(|f| f.codec == Some(crate::capability::Codec::WebVtt))
                })
                .cloned()
                .collect();
            if !tracks.is_empty() {
                w.push(PlanWarning::SamplesNotBitForBit { tracks });
            }
        }
        if self.flatten() {
            let tracks: Vec<TrackId> = shown
                .iter()
                .filter(|t| {
                    self.facts_of(t)
                        .is_none_or(|f| f.hdr.is_none() || f.eyes_in_stream.is_none())
                })
                .cloned()
                .collect();
            if !tracks.is_empty() {
                w.push(PlanWarning::PictureFactsUnknown { tracks });
            }
        }
        if !self.step_unchecked.is_empty() {
            w.push(PlanWarning::TimeStepNotChecked {
                tracks: self.step_unchecked.clone(),
            });
        }
        if between_families(self.src, self.tgt) {
            w.push(PlanWarning::NativeIdsChange);
        }
        w.extend(self.choices.iter().cloned());
        if !self.made_automatic.is_empty() {
            w.push(PlanWarning::MadeAutomatic {
                tracks: self.made_automatic.clone(),
            });
        }
        if !self.new_tracks.is_empty() {
            w.push(PlanWarning::EncodeNeeded);
        }
        if let (OutputMode::Flatten(r) | OutputMode::Hybrid(HybridFallback::Render(r)), Some(c)) =
            (&self.opts.mode, self.chosen)
        {
            if let Some(asked) = &r.canvas {
                if ratio(&asked.width, &asked.height) != ratio(&c.canvas.width, &c.canvas.height) {
                    w.push(PlanWarning::CanvasShapeDiffers);
                }
            }
        }
        if matches!(self.opts.mode, OutputMode::Hybrid(_)) && self.layout_carried() {
            w.push(PlanWarning::FallbackNotAutomatic);
        }
        for n in &self.facts.not_examined {
            w.push(PlanWarning::NotExamined { what: *n });
        }
        w
    }
}

/// `width / height` in lowest terms (no wide product).
fn ratio(w: &Rational, h: &Rational) -> (i128, i128) {
    let (a, b) = (frac(w), frac(h));
    // (a.0 / a.1) / (b.0 / b.1) = (a.0 * b.1) / (a.1 * b.0); each product is
    // below 2^96.
    norm((a.0 * b.1, a.1 * b.0))
}

/// A `default` that the file stored (not the format's filler).
fn stored_default_true(l: Option<&TrackLabels>) -> bool {
    l.and_then(|l| l.default.as_ref()).is_some_and(|d| {
        d.value
            && d.provenance != Provenance::Archival
            && !d.evidence.iter().any(|e| e.name == "FlagDefault (default)")
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capability::{capabilities, Container, Target};
    use crate::output_plan::{validate_with, OutputOptions};
    use crate::source_facts::{SourceFacts, TrackFacts};
    use crate::*;

    fn two_pictures() -> (VideoPresentation, SourceFacts) {
        let mut doc = VideoPresentation::new();
        let a = AssetId::new("f").unwrap();
        doc.assets.push(Asset::new(a.clone()));
        let mut facts = SourceFacts::new(Container::Mp4);
        let mut views = vec![];
        for (i, (x, w)) in [(0, 1920), (100, 480)].into_iter().enumerate() {
            let id = TrackId::new(format!("v{i}")).unwrap();
            doc.tracks.push(VideoTrack::new(id.clone(), a.clone()));
            facts.tracks.push(TrackFacts::new(id.clone()));
            let r = |n: i64| Rational::new(n, 1).unwrap();
            views.push(View::new(
                ViewSource::Track(id),
                Rect::new(r(x), r(0), r(w), r(w / 2)),
            ));
        }
        doc.compositions.push(Composition::new(
            CompositionId::new("c").unwrap(),
            Provenance::Meedya,
            Canvas::new(
                Rational::new(1920, 1).unwrap(),
                Rational::new(1080, 1).unwrap(),
            ),
            views,
        ));
        (doc, facts)
    }

    #[test]
    fn a_table_that_holds_a_layout_record_keeps_it_and_one_that_does_not_refuses() {
        let (doc, facts) = two_pictures();
        let mut o = OutputOptions::new();
        o.mode = OutputMode::TracksWithRecord;
        o.loss_policy = crate::output_plan::LossPolicy::allow_minor();
        let target = Target::new(Container::Matroska);

        // The standard table holds one, but none is offered.
        let p = plan(&doc, &facts, &target, &o, capabilities()).unwrap();
        assert!(p.blockers.contains(&Blocker::RecordMissing));
        assert!(!p.can_proceed());
        assert!(validate_with(capabilities(), &doc, &facts, &p).is_empty());

        // Offered: kept, and still a loss.
        o.record = RecordPlace::Ready;
        let kept = plan(&doc, &facts, &target, &o, capabilities()).unwrap();
        assert!(!kept.blockers.contains(&Blocker::RecordMissing));
        assert!(kept
            .items
            .iter()
            .any(|i| i.disposition == Disposition::KeptAsRecord));
        assert!(kept.losses.iter().any(|l| l.kept_in_record));
        assert!(validate_with(capabilities(), &doc, &facts, &kept).is_empty());

        // A table that holds none, offered or not.
        let mut table = capabilities().to_vec();
        for c in table.iter_mut() {
            if c.feature == Feature::LayoutRecord {
                c.holds = Holds::No;
            }
        }
        let p = plan(&doc, &facts, &target, &o, &table).unwrap();
        assert!(p.blockers.contains(&Blocker::RecordMissing));
        assert!(validate_with(&table, &doc, &facts, &p).is_empty());
        // The plan that keeps something is not valid against that table.
        assert!(!validate_with(&table, &doc, &facts, &kept).is_empty());
    }
}
