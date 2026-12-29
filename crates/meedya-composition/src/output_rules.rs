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
    source_entries, stated_labels, unknown_places, validate_with, AllowedBy, Blocker, Disposition,
    FlattenRequest, HybridFallback, ItemRef, LabelField, LayoutAction, Loss, LossCode, NewTrack,
    OutputMode, OutputOptions, OutputPlan, OutputPlanError, Owner, PlanWarning, PlannedItem,
    MAX_FRAME_RATE, MAX_JOINED, MAX_PLAN_TEXT_BYTES, MAX_THREE_D, MAX_UNREADABLE,
    PLAN_SCHEMA_VERSION,
};
use crate::rational::Rational;
use crate::source_facts::{Hdr, SourceFacts, ThreeDKind, TrackFacts};
use crate::validate::MAX_CANVAS_SIDE;
use meedya_lang::{from_legacy_three_letter, Role};
use std::collections::{BTreeSet, HashMap, HashSet};

// ------------------------------------------------------------ small helpers

#[derive(Debug, Clone)]
struct Spec {
    code: LossCode,
    request: bool,
    detail: Vec<String>,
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
            }],
        }
    }
    fn lose(mut self, code: LossCode, request: bool, detail: Vec<String>) -> Self {
        self.losses.push(Spec {
            code,
            request,
            detail,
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

/// Both ISO; or the same container; or WebM to Matroska.
fn kept_route(src: &Container, tgt: &Container) -> bool {
    (src.is_iso() && tgt.is_iso())
        || src == tgt
        || (*src == Container::WebM && *tgt == Container::Matroska)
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

fn fadd(a: Frac, b: Frac) -> Frac {
    norm((a.0 * b.1 + b.0 * a.1, a.1 * b.1))
}

fn fneg(a: Frac) -> Frac {
    (-a.0, a.1)
}

fn feq(a: Frac, b: Frac) -> bool {
    a.0 * b.1 == b.0 * a.1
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
        self.decide_layout();
        self.decide_not_automatic(&shown);
        self.decide_time_maps(&shown);
        self.decide_labels(&shown);
        self.decide_links();
        self.decide_facts_items();
        self.decide_unknown_fields(&entries);
        self.decide_hybrid_and_flatten_tracks(&shown, &not_chosen);
        self.record_pass();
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
                            if !not_chosen.contains(g) {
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
        } else if self.src.is_iso() && self.tgt.is_matroska_family() {
            if let Some(h) = &t.mp4_header {
                let m = &h.matrix;
                let upright = m[1] == 0 && m[3] == 0 && m[0] > 0 && m[4] > 0;
                let shown = self.chosen.is_some_and(|c| self.shown_by(c, &t.id));
                if !upright && !shown {
                    out.push("matrix".to_string());
                }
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
        if !r.compositions.iter().any(|x| x == c) {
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
                        .is_some_and(|x| x.views.get(view) == c.views.get(view))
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
                ViewSource::AlternateGroup(g) if self.group_missing.contains(g) => {
                    if let Some(x) = self.doc.alternate_groups.iter().find(|x| &x.id == g) {
                        missing.extend(x.members.iter().filter(|m| self.left(m)).cloned());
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
            return Dec::dropped(LossCode::CompositionLost, false);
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

    fn decide_layout(&mut self) {
        let doc = self.doc;
        let keep = self.kept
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
                    && doc.compositions == r.compositions
                    && !doc.tracks.iter().any(|t| self.left(&t.id))
            });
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
        t.mp4_header.as_ref().is_some_and(|h| !h.is_enabled())
            || t.raw
                .iter()
                .any(|r| r.name == "FlagEnabled" && r.value == "0")
            || stated_default(t.labels.as_ref()) == Some(false)
    }

    fn marked_off_companion(&self, t: &CompanionTrack) -> bool {
        t.mp4_header.as_ref().is_some_and(|h| !h.is_enabled())
            || t.raw
                .iter()
                .any(|r| r.name == "FlagEnabled" && r.value == "0")
            || stated_default(t.labels.as_ref()) == Some(false)
    }

    fn decide_not_automatic(&mut self, _shown: &[TrackId]) {
        let doc = self.doc;
        let mut out: Vec<TrackId> = Vec::new();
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
        // Video.
        if !self.flatten() {
            let nondefault_member = |t: &TrackId| {
                doc.alternate_groups.iter().any(|g| {
                    g.provenance.is_actionable()
                        && g.members.contains(t)
                        && g.default.as_ref().is_some_and(|d| d != t)
                })
            };
            for v in doc.tracks.iter().filter(|v| !self.left(&v.id)) {
                let id = &v.id;
                let na = if hybrid && !carried {
                    // The fallback is the automatic one; every other picture is not.
                    fallback.as_ref() != Some(id)
                } else if hybrid && fallback.as_ref() == Some(id) {
                    true
                } else if carried {
                    let c = self.chosen;
                    !c.is_some_and(|c| self.shown_by(c, id)) || nondefault_member(id)
                } else if let Some(m) = &self.opts.main_video {
                    m != id
                } else {
                    nondefault_member(id) || self.marked_off_video(v)
                };
                if na {
                    out.push(id.clone());
                }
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
            for t in &tracks {
                let special_na = others_of_kind.contains(&t.id);
                let non_default = doc.companion_groups.iter().any(|g| {
                    g.provenance.is_actionable()
                        && g.members.contains(&t.id)
                        && g.default.as_ref().is_some_and(|d| d != &t.id)
                });
                let ordinary =
                    !special.contains(&t.id) && (non_default || self.marked_off_companion(t));
                if special_na || ordinary {
                    out.push(t.id.clone());
                }
            }
        }
        self.not_automatic = out;
    }

    // ---------------------------------------------------- rule 5: time maps

    fn decide_time_maps(&mut self, shown: &[TrackId]) {
        let doc = self.doc;
        // First pass: decide each map; ISO edit lists are collected so the
        // movie timescale can be worked out for all of them together.
        struct Edit {
            item: ItemRef,
            dens: Vec<u128>,
            inexact: bool,
        }
        let mut edits: Vec<Edit> = Vec::new();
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
            let unchanged = self.unchanged_ok()
                && self.read().is_some_and(|r| {
                    r.tracks
                        .iter()
                        .find(|x| x.id == t.id)
                        .is_some_and(|x| x.time_map.as_ref() == Some(map))
                });
            if unchanged {
                self.dec.insert(item, Dec::cn());
                continue;
            }
            if !map.provenance.is_actionable() {
                self.dec
                    .insert(item, Dec::dropped(LossCode::RecordLost, false));
                continue;
            }
            let segs = &map.segments;
            if self.tgt.is_matroska_family() {
                let held = segs.len() == 1 && {
                    let s = &segs[0];
                    s.source_start == zero()
                        && s.start >= zero()
                        && match (&s.end, media_end) {
                            (None, _) => true,
                            (Some(e), Some(m)) => feq(frac(e), fadd(frac(&s.start), frac(&m))),
                            _ => false,
                        }
                };
                let d = if !held {
                    Dec::dropped(LossCode::TimeMapLost, false)
                } else {
                    let (n, dd) = frac(&segs[0].start);
                    if (n * 1_000_000_000) % dd != 0 {
                        Dec::ct().lose(LossCode::TimeNotExact, false, vec![t.id.to_string()])
                    } else {
                        Dec::ct()
                    }
                };
                self.dec.insert(item, d);
                continue;
            }
            // ISO.
            let whole = segs.len() == 1 && {
                let s = &segs[0];
                s.start == zero()
                    && s.source_start == zero()
                    && match (&s.end, media_end) {
                        (None, _) => true,
                        (Some(e), Some(m)) => e == &m,
                        _ => false,
                    }
            };
            if whole {
                self.dec.insert(item, Dec::ct());
                continue;
            }
            let lost = segs
                .iter()
                .any(|s| s.start < zero() || s.source_start < zero())
                || segs.iter().any(|s| {
                    s.end.is_none()
                        && match media_end {
                            None => true,
                            Some(m) => m <= s.source_start,
                        }
                });
            if lost {
                self.dec
                    .insert(item, Dec::dropped(LossCode::TimeMapLost, false));
                continue;
            }
            let mut dens: Vec<u128> = Vec::new();
            let mut inexact = false;
            let mut unchecked = false;
            for s in segs {
                dens.push(s.start.denominator() as u128);
                match &s.end {
                    Some(e) => dens.push(e.denominator() as u128),
                    None => {
                        let m = media_end.map(|m| frac(&m)).unwrap_or((0, 1));
                        let e = fadd(fadd(frac(&s.start), m), fneg(frac(&s.source_start)));
                        dens.push(e.1.unsigned_abs());
                    }
                }
                match media_ts {
                    Some(ts) => {
                        let (n, d) = frac(&s.source_start);
                        if (n * i128::from(ts)) % d != 0 {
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
            if unchecked && !self.step_unchecked.contains(&t.id) {
                self.step_unchecked.push(t.id.clone());
            }
            edits.push(Edit {
                item: item.clone(),
                dens,
                inexact,
            });
            self.dec.insert(item, Dec::ct());
        }
        // The movie timescale: the least common multiple of all the bottom
        // numbers, or none when it passes 4,294,967,295.
        let limit = u128::from(u32::MAX);
        let mut lcm: u128 = 1;
        let mut overflow = false;
        'all: for e in &edits {
            for d in &e.dens {
                let d = (*d).max(1);
                lcm = lcm / gcd(lcm, d) * d;
                if lcm > limit {
                    overflow = true;
                    break 'all;
                }
            }
        }
        for e in &edits {
            if overflow || e.inexact {
                let track = match &e.item {
                    ItemRef::TimeMap(t) => t.to_string(),
                    _ => String::new(),
                };
                if let Some(d) = self.dec.get_mut(&e.item) {
                    d.losses.push(Spec {
                        code: LossCode::TimeNotExact,
                        request: false,
                        detail: vec![track],
                    });
                }
            }
        }
        self.movie_timescale = if edits.is_empty() || overflow {
            None
        } else {
            u32::try_from(lcm).ok()
        };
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
                    LabelField::Default => rl.default == labels.default,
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
                    Dec::dropped(LossCode::DefaultFlagLost, false)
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
            LinkTarget::Track(_) => false,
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
            } else if self.unchanged_ok() && self.read().is_some_and(|r| r.links.contains(l)) {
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
            let holder_in_doc = self.is_video(&t.track) || self.companion(&t.track).is_some();
            let d = if !holder_in_doc {
                Dec::dropped(lost_code, false)
            } else if involved.iter().any(|x| self.left(x)) {
                Dec::dropped(LossCode::NamesMissingTrack, true)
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
            let holder_in_doc = self.is_video(&j.track) || self.companion(&j.track).is_some();
            let d = if !holder_in_doc {
                Dec::dropped(LossCode::JoinedPartsLost, false)
            } else if self.left(&j.track) || j.parts.iter().any(|x| self.left(x)) {
                Dec::dropped(LossCode::NamesMissingTrack, true)
            } else if self.flatten() {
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
            let d = match inherited {
                Some(d) => d,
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
                });
            }
            _ => {}
        }
    }

    // ------------------------------------------------------ rule 10: record

    fn record_pass(&mut self) {
        if !matches!(self.opts.mode, OutputMode::TracksWithRecord) {
            return;
        }
        let holds = self
            .cell(Feature::LayoutRecord)
            .is_some_and(|c| matches!(c.holds, Holds::Native | Holds::Subset));
        let waits = |c: LossCode| c.waiting_for() == Some("#170");
        if holds {
            for d in self.dec.values_mut() {
                if let Disposition::Dropped(c) = d.disp {
                    if waits(c) && !c.is_request_only() {
                        d.disp = Disposition::KeptAsRecord;
                        d.losses.retain(|l| !waits(l.code));
                    }
                } else {
                    d.losses.retain(|l| !waits(l.code));
                }
            }
            self.new_tracks_loss.retain(|l| !waits(l.code));
        } else {
            let any = self
                .dec
                .values()
                .any(|d| d.losses.iter().any(|l| waits(l.code)))
                || self.new_tracks_loss.iter().any(|l| waits(l.code));
            if any {
                self.blockers_extra.push(Blocker::RecordMissing);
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
        if !self.new_tracks.is_empty() {
            w.push(PlanWarning::EncodeNeeded);
        }
        if let (OutputMode::Flatten(r) | OutputMode::Hybrid(HybridFallback::Render(r)), Some(c)) =
            (&self.opts.mode, self.chosen)
        {
            if let Some(asked) = &r.canvas {
                let (a, b) = (frac(&asked.width), frac(&asked.height));
                let (x, y) = (frac(&c.canvas.width), frac(&c.canvas.height));
                if a.0 * b.1 * x.1 * y.0 != x.0 * y.1 * a.1 * b.0 {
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

fn stated_default(l: Option<&TrackLabels>) -> Option<bool> {
    l.and_then(|l| l.default.as_ref())
        .filter(|d| d.provenance.is_actionable())
        .map(|d| d.value)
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
    fn a_table_that_holds_a_layout_record_keeps_it_and_the_standard_table_refuses() {
        let (doc, facts) = two_pictures();
        let mut o = OutputOptions::new();
        o.mode = OutputMode::TracksWithRecord;
        o.loss_policy = crate::output_plan::LossPolicy::allow_minor();
        let target = Target::new(Container::Matroska);

        // The standard table: no record is held.
        let p = plan(&doc, &facts, &target, &o, capabilities()).unwrap();
        assert!(p.blockers.contains(&Blocker::RecordMissing));
        assert!(!p.can_proceed());
        assert!(validate_with(capabilities(), &doc, &facts, &p).is_empty());

        // A table that holds one.
        let mut table = capabilities().to_vec();
        for c in table.iter_mut() {
            if c.feature == Feature::LayoutRecord && c.container == Container::Matroska {
                c.holds = Holds::Native;
            }
        }
        let p = plan(&doc, &facts, &target, &o, &table).unwrap();
        assert!(!p.blockers.contains(&Blocker::RecordMissing));
        assert!(p
            .items
            .iter()
            .any(|i| i.disposition == Disposition::KeptAsRecord));
        assert!(p
            .losses
            .iter()
            .all(|l| l.code.waiting_for() != Some("#170")));
        assert!(validate_with(&table, &doc, &facts, &p).is_empty());
        // The same plan is not valid against the standard table.
        assert!(!validate_with(capabilities(), &doc, &facts, &p).is_empty());
    }
}
