// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.

//! Position **to and from** the layout model, for MP4 and MOV (issue #161,
//! slice 3, issue #165). Feature `isobmff`.
//!
//! Calculation only: no files, no writing of MP4 bytes, no timing, sound or
//! subtitles. Whole numbers only (`i128`), no floating point, no rounding on
//! reading: a value that cannot be held exactly is refused. **Nothing here
//! says "picture-in-picture"**: a small rectangle on top of a larger one does
//! not prove anyone meant that, and a phone video is only turned.
//!
//! **Reading** ([`place_track`], [`translate_layout`]). The nine matrix
//! numbers are `[a b u; c d v; x y w]`, stored `a b u c d v x y w`; a point is
//! a row on the left (`[x y 1] × M`); all are 16.16 except `u v w`, 2.30. The
//! track's picture is stretched to `(0,0)` to `(width,height)` first (our
//! reading, not quoted text), then the track matrix, then the movie matrix.
//! Only a flat placement with upright or quarter-turn geometry is accepted.
//!
//! **Writing** ([`plan_headers`]). Works out what to put in each track header
//! (with an identity movie matrix); writes nothing. The way back is nearest
//! (halves toward plus infinity) and every difference is reported by reading
//! the plan back with [`place_track`].
//!
//! NOT RUN: the ISO 14496-12 text (paid); no player was tested.
//!
//! **A picture is shown** when its track has flags `0x1` and `0x2`. When no
//! track in the file, of any kind, has `0x2` or `0x4` (as in an Apple
//! `avconvert` `.mp4`/`.m4v`), flag `0x1` alone is enough (decision D-071).

use crate::id::{AssetId, CompositionId, GroupId, TrackId};
use crate::isobmff::Mp4Layout;
use crate::model::{
    AlternateGroup, Canvas, Composition, Fit, Rect, Rotation, VideoPresentation, VideoTrack, View,
    ViewSource,
};
use crate::native::{Mp4TrackHeader, NativeTrackId, Provenance};
use crate::rational::Rational;
use crate::validate::{ModelError, MAX_CANVAS_SIDE, MAX_RECT_NUMBER, MAX_VIEWS_PER_COMPOSITION};
use std::collections::BTreeMap;

const UNIT: i128 = 65_536;
const W_ONE: i32 = 0x4000_0000;
const SIDE_LIMIT: i128 = (MAX_RECT_NUMBER as i128) << 48;
const CANVAS_LIMIT: i128 = (MAX_CANVAS_SIDE as i128) << 48;

/// Which matrix is meant.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum MatrixKind {
    /// The track header's matrix.
    Track,
    /// The movie header's matrix.
    Movie,
}

/// A place, turn and mirroring worked out from a matrix.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct Placement {
    /// The final place, in canvas pixels (before any canvas origin is taken off).
    pub rect: Rect,
    /// The clockwise turn.
    pub rotation: Rotation,
    /// Flipped left to right before turning.
    pub mirrored: bool,
}

impl Placement {
    /// A placement.
    pub fn new(rect: Rect, rotation: Rotation, mirrored: bool) -> Self {
        Self {
            rect,
            rotation,
            mirrored,
        }
    }
}

/// Why a track's matrix was not turned into a place.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum NotTranslated {
    /// `u` or `v` is not 0: not a flat placement.
    #[error("the {matrix:?} matrix is a perspective matrix (u or v is not 0)")]
    Perspective {
        /// Which matrix.
        matrix: MatrixKind,
    },
    /// `w` is not exactly `0x4000_0000` (1.0 in 2.30). An all-zero matrix
    /// lands here too.
    #[error("the {matrix:?} matrix has a scale term (w) that is not exactly one")]
    ScaleTermNotOne {
        /// Which matrix.
        matrix: MatrixKind,
    },
    /// The picture would have no width or no height.
    #[error("the picture would have no width or no height")]
    ZeroSize,
    /// A shear or a free angle: not upright and not a quarter turn.
    #[error("the matrix is not upright and not a quarter turn")]
    NotRightAngle,
    /// A number cannot be held exactly (a bottom number above 2^32).
    #[error("a position or size cannot be held exactly")]
    NotExact,
    /// A number is beyond the model's own limit.
    #[error("a position or size is beyond the model's limit")]
    OutOfRange,
}

impl NotTranslated {
    /// A stable code.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Perspective { .. } => "perspective",
            Self::ScaleTermNotOne { .. } => "scale_term_not_one",
            Self::ZeroSize => "zero_size",
            Self::NotRightAngle => "not_right_angle",
            Self::NotExact => "not_exact",
            Self::OutOfRange => "out_of_range",
        }
    }
}

/// A placement in units of 2^-48 pixel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Raw {
    left: i128,
    top: i128,
    width: i128,
    height: i128,
    rotation: Rotation,
    mirrored: bool,
}

fn check_flat(m: &[i32; 9], kind: MatrixKind) -> Result<(), NotTranslated> {
    if m[2] != 0 || m[5] != 0 {
        return Err(NotTranslated::Perspective { matrix: kind });
    }
    if m[8] != W_ONE {
        return Err(NotTranslated::ScaleTermNotOne { matrix: kind });
    }
    Ok(())
}

fn raw_place(header: &Mp4TrackHeader, movie: &[i32; 9]) -> Result<Raw, NotTranslated> {
    let t = header.matrix.map(i128::from);
    let m = movie.map(i128::from);
    check_flat(&header.matrix, MatrixKind::Track)?;
    check_flat(movie, MatrixKind::Movie)?;
    // Track first, then movie (row convention: M = t x m), units of 2^-32.
    let a = t[0] * m[0] + t[1] * m[3];
    let b = t[0] * m[1] + t[1] * m[4];
    let c = t[3] * m[0] + t[4] * m[3];
    let d = t[3] * m[1] + t[4] * m[4];
    let x = t[6] * m[0] + t[7] * m[3] + m[6] * UNIT;
    let y = t[6] * m[1] + t[7] * m[4] + m[7] * UNIT;
    let w = i128::from(header.width);
    let h = i128::from(header.height);
    let (rotation, mirrored);
    if w == 0 || h == 0 {
        return Err(NotTranslated::ZeroSize);
    } else if b == 0 && c == 0 {
        if a == 0 || d == 0 {
            return Err(NotTranslated::ZeroSize);
        }
        (rotation, mirrored) = match (a > 0, d > 0) {
            (true, true) => (Rotation::Rotate0, false),
            (false, false) => (Rotation::Rotate180, false),
            (false, true) => (Rotation::Rotate0, true),
            (true, false) => (Rotation::Rotate180, true),
        };
    } else if a == 0 && d == 0 {
        if b == 0 || c == 0 {
            return Err(NotTranslated::ZeroSize);
        }
        (rotation, mirrored) = match (b > 0, c > 0) {
            (true, false) => (Rotation::Rotate90, false),
            (false, true) => (Rotation::Rotate270, false),
            (false, false) => (Rotation::Rotate90, true),
            (true, true) => (Rotation::Rotate270, true),
        };
    } else {
        return Err(NotTranslated::NotRightAngle);
    }
    let dx = a * w + c * h;
    let dy = b * w + d * h;
    let left = x * UNIT + dx.min(0);
    let top = y * UNIT + dy.min(0);
    let width = dx.abs();
    let height = dy.abs();
    let all = [left, top, width, height];
    if all.iter().any(|n| n % UNIT != 0) {
        return Err(NotTranslated::NotExact);
    }
    if all.iter().any(|n| n.abs() > SIDE_LIMIT) {
        return Err(NotTranslated::OutOfRange);
    }
    Ok(Raw {
        left,
        top,
        width,
        height,
        rotation,
        mirrored,
    })
}

/// A whole number of 2^-48 pixel, a multiple of 65,536, as a fraction.
fn rat48(n: i128) -> Option<Rational> {
    let top = i64::try_from(n / UNIT).ok()?;
    Rational::new(top, 1 << 32).ok()
}

impl Raw {
    fn placement(&self) -> Result<Placement, NotTranslated> {
        let r = |n| rat48(n).ok_or(NotTranslated::OutOfRange);
        Ok(Placement {
            rect: Rect::new(r(self.left)?, r(self.top)?, r(self.width)?, r(self.height)?),
            rotation: self.rotation,
            mirrored: self.mirrored,
        })
    }
}

/// Works out the final place, turn and mirroring of one track from its own
/// header matrix and the movie matrix. Never panics, never rounds.
///
/// # Errors
///
/// A [`NotTranslated`] naming the reason.
pub fn place_track(
    header: &Mp4TrackHeader,
    movie_matrix: &[i32; 9],
) -> Result<Placement, NotTranslated> {
    raw_place(header, movie_matrix)?.placement()
}

/// One track's result, before any canvas origin is taken off.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct TrackPlacement {
    /// The track in the document.
    pub track: TrackId,
    /// Flags `0x1` and `0x2` are both set; flag `0x1` alone is enough when
    /// no track in the file has `0x2` or `0x4`.
    pub shown: bool,
    /// Its place, or why it has none.
    pub placement: Result<Placement, NotTranslated>,
}

/// Why no composition was made.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum NoComposition {
    /// No video track is shown.
    #[error("no video track is shown")]
    NoShownTrack,
    /// Shown tracks that could not be placed (each reason is in `tracks`).
    #[error("{} shown track(s) could not be placed", .tracks.len())]
    TrackNotTranslated {
        /// The tracks, in file order.
        tracks: Vec<TrackId>,
    },
    /// Several shown members of a group are placed differently.
    #[error("the members of group {group} are placed differently and several are shown")]
    GroupPlacementsDiffer {
        /// The group.
        group: GroupId,
    },
    /// More views than the model allows.
    #[error("{found} views is more than the model allows")]
    TooManyViews {
        /// How many.
        found: usize,
    },
    /// The bounding box is wider or taller than the model allows.
    #[error("the canvas would be larger than the model allows")]
    CanvasTooLarge,
}

impl NoComposition {
    /// A stable code.
    pub fn code(&self) -> &'static str {
        match self {
            Self::NoShownTrack => "no_shown_track",
            Self::TrackNotTranslated { .. } => "track_not_translated",
            Self::GroupPlacementsDiffer { .. } => "group_placements_differ",
            Self::TooManyViews { .. } => "too_many_views",
            Self::CanvasTooLarge => "canvas_too_large",
        }
    }
}

/// Something odd that did not stop a composition being made.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum TranslateWarning {
    /// The members of a group are placed differently; the one shown member
    /// is shown as a track instead of as the group.
    GroupPlacementsDiffer {
        /// The group.
        group: GroupId,
    },
    /// Several views have the same layer number. Their order is a
    /// convention, not a fact.
    LayerTie {
        /// The layer number.
        layer: i16,
        /// The views, back to front.
        views: Vec<ViewSource>,
        /// Any two of them share an area above 0 (touching edges do not count).
        overlapping: bool,
    },
}

impl TranslateWarning {
    /// A stable code.
    pub fn code(&self) -> &'static str {
        match self {
            Self::GroupPlacementsDiffer { .. } => "group_placements_differ",
            Self::LayerTie { .. } => "layer_tie",
        }
    }
}

/// The result of reading one file. Exactly one of `origin` and
/// `no_composition` is `Some`.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct Mp4Translation {
    /// A self-contained document for this file: its asset, its video tracks,
    /// its alternates groups and, when possible, one composition.
    pub presentation: VideoPresentation,
    /// Every video track's own result, in file order (shown or not).
    pub tracks: Vec<TrackPlacement>,
    /// What was taken off every view's left and top so the canvas starts at
    /// 0, 0 (the bounding box's top left corner before it was moved).
    pub origin: Option<(Rational, Rational)>,
    /// Why there is no composition.
    pub no_composition: Option<NoComposition>,
    /// Warnings: groups first, then layer ties back to front.
    pub warnings: Vec<TranslateWarning>,
}

/// Why a file could not be translated at all.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum TranslateError {
    /// A video track has the number 0.
    #[error("a video track has the number 0")]
    InvalidTrackId,
    /// Two video tracks share a number.
    #[error("two video tracks have the number {track_id}")]
    DuplicateVideoTrackId {
        /// The number.
        track_id: u32,
    },
    /// The document made was invalid (not expected).
    #[error("the document made is invalid ({} fault(s))", .0.len())]
    InvalidResult(Vec<ModelError>),
}

impl TranslateError {
    /// A stable code.
    pub fn code(&self) -> &'static str {
        match self {
            Self::InvalidTrackId => "invalid_track_id",
            Self::DuplicateVideoTrackId { .. } => "duplicate_video_track_id",
            Self::InvalidResult(_) => "invalid_result",
        }
    }
}

struct Item<'a> {
    id: TrackId,
    track_id: u32,
    header: &'a Mp4TrackHeader,
    shown: bool,
    raw: Result<Raw, NotTranslated>,
}

struct Unit {
    source: ViewSource,
    order_id: u32,
    layer: i16,
    raw: Raw,
}

fn overlaps(a: &Raw, b: &Raw) -> bool {
    a.left < b.left + b.width
        && b.left < a.left + a.width
        && a.top < b.top + b.height
        && b.top < a.top + a.height
}

/// Translates the video tracks of one file into a self-contained document.
/// See the module notes for the rules; nothing partial is ever presented as
/// the whole layout.
///
/// # Errors
///
/// A [`TranslateError`] for a track number of 0, a repeated video track
/// number, or (not expected) an invalid result.
pub fn translate_layout(
    asset: AssetId,
    layout: &Mp4Layout,
) -> Result<Mp4Translation, TranslateError> {
    let mut seen = std::collections::HashSet::new();
    for t in &layout.video_tracks {
        if t.track_id == 0 {
            return Err(TranslateError::InvalidTrackId);
        }
        if !seen.insert(t.track_id) {
            return Err(TranslateError::DuplicateVideoTrackId {
                track_id: t.track_id,
            });
        }
    }
    let movie = layout.movie.matrix;
    let marks = layout.marks_tracks();
    let mut items = Vec::with_capacity(layout.video_tracks.len());
    for t in &layout.video_tracks {
        let id = TrackId::new(format!("track-{}", t.track_id))
            .map_err(|_| TranslateError::InvalidTrackId)?;
        items.push(Item {
            id,
            track_id: t.track_id,
            header: &t.header,
            shown: t.header.is_enabled() && (!marks || t.header.is_in_movie()),
            raw: raw_place(&t.header, &movie),
        });
    }

    let mut doc = VideoPresentation::new();
    doc.assets.push(crate::model::Asset::new(asset.clone()));
    for it in &items {
        let mut vt = VideoTrack::new(it.id.clone(), asset.clone());
        vt.native_id = Some(NativeTrackId::Mp4 {
            track_id: it.track_id,
        });
        vt.mp4_header = Some(it.header.clone());
        doc.tracks.push(vt);
    }

    // Alternates groups: same nonzero number, two or more video tracks.
    let mut by_number: BTreeMap<i16, Vec<usize>> = BTreeMap::new();
    for (i, it) in items.iter().enumerate() {
        if it.header.alternate_group != 0 {
            by_number
                .entry(it.header.alternate_group)
                .or_default()
                .push(i);
        }
    }
    let mut groups: Vec<(i16, Vec<usize>, GroupId)> = Vec::new();
    let mut grouped = vec![false; items.len()];
    for (number, mut members) in by_number {
        if members.len() < 2 {
            continue;
        }
        members.sort_by_key(|&i| items[i].track_id);
        for &i in &members {
            grouped[i] = true;
        }
        let gid =
            GroupId::new(format!("alt-{number}")).map_err(|_| TranslateError::InvalidTrackId)?;
        let mut g = AlternateGroup::new(
            gid.clone(),
            Provenance::Native,
            members.iter().map(|&i| items[i].id.clone()).collect(),
        );
        let shown: Vec<usize> = members
            .iter()
            .copied()
            .filter(|&i| items[i].shown)
            .collect();
        if shown.len() == 1 {
            g.default = Some(items[shown[0]].id.clone());
        }
        doc.alternate_groups.push(g);
        groups.push((number, members, gid));
    }

    // Views.
    let mut units: Vec<Unit> = Vec::new();
    let mut warnings: Vec<TranslateWarning> = Vec::new();
    let mut differ_many: Option<GroupId> = None;
    for (i, it) in items.iter().enumerate() {
        if !grouped[i] && it.shown {
            if let Ok(raw) = it.raw {
                units.push(Unit {
                    source: ViewSource::Track(it.id.clone()),
                    order_id: it.track_id,
                    layer: it.header.layer,
                    raw,
                });
            }
        }
    }
    for (_, members, gid) in &groups {
        let shown: Vec<usize> = members
            .iter()
            .copied()
            .filter(|&i| items[i].shown)
            .collect();
        if shown.is_empty() {
            continue;
        }
        let first = &items[members[0]];
        let agree = match &first.raw {
            Ok(r0) => members.iter().all(|&i| {
                items[i].raw.as_ref().ok() == Some(r0)
                    && items[i].header.layer == first.header.layer
            }),
            Err(_) => false,
        };
        if agree {
            if let Ok(raw) = first.raw {
                units.push(Unit {
                    source: ViewSource::AlternateGroup(gid.clone()),
                    order_id: first.track_id,
                    layer: first.header.layer,
                    raw,
                });
            }
        } else if shown.len() == 1 {
            let it = &items[shown[0]];
            warnings.push(TranslateWarning::GroupPlacementsDiffer { group: gid.clone() });
            if let Ok(raw) = it.raw {
                units.push(Unit {
                    source: ViewSource::Track(it.id.clone()),
                    order_id: it.track_id,
                    layer: it.header.layer,
                    raw,
                });
            }
        } else if differ_many.is_none() {
            differ_many = Some(gid.clone());
        }
    }

    // All or nothing.
    let failed: Vec<TrackId> = items
        .iter()
        .filter(|it| it.shown && it.raw.is_err())
        .map(|it| it.id.clone())
        .collect();
    let any_shown = items.iter().any(|it| it.shown);
    let mut no_composition: Option<NoComposition> = None;
    let mut origin = None;
    let mut composition: Option<Composition> = None;
    if !any_shown {
        no_composition = Some(NoComposition::NoShownTrack);
    } else if !failed.is_empty() {
        no_composition = Some(NoComposition::TrackNotTranslated { tracks: failed });
    } else if let Some(group) = differ_many {
        no_composition = Some(NoComposition::GroupPlacementsDiffer { group });
    } else if units.len() > MAX_VIEWS_PER_COMPOSITION {
        no_composition = Some(NoComposition::TooManyViews { found: units.len() });
    } else {
        // Back to front: layer falling, then track number rising.
        units.sort_by(|a, b| b.layer.cmp(&a.layer).then(a.order_id.cmp(&b.order_id)));
        let min_left = units.iter().map(|u| u.raw.left).min().unwrap_or(0);
        let min_top = units.iter().map(|u| u.raw.top).min().unwrap_or(0);
        let max_right = units
            .iter()
            .map(|u| u.raw.left + u.raw.width)
            .max()
            .unwrap_or(0);
        let max_bottom = units
            .iter()
            .map(|u| u.raw.top + u.raw.height)
            .max()
            .unwrap_or(0);
        let (cw, ch) = (max_right - min_left, max_bottom - min_top);
        if cw > CANVAS_LIMIT || ch > CANVAS_LIMIT {
            no_composition = Some(NoComposition::CanvasTooLarge);
        } else {
            let built = (|| {
                let mut views = Vec::with_capacity(units.len());
                for u in &units {
                    let rect = Rect::new(
                        rat48(u.raw.left - min_left)?,
                        rat48(u.raw.top - min_top)?,
                        rat48(u.raw.width)?,
                        rat48(u.raw.height)?,
                    );
                    let mut v = View::new(u.source.clone(), rect);
                    v.fit = Fit::Stretch;
                    v.rotation = u.raw.rotation;
                    v.mirrored = u.raw.mirrored;
                    views.push(v);
                }
                let canvas = Canvas::new(rat48(cw)?, rat48(ch)?);
                let org = (rat48(min_left)?, rat48(min_top)?);
                Some((views, canvas, org))
            })();
            match built {
                None => no_composition = Some(NoComposition::CanvasTooLarge),
                Some((views, canvas, org)) => {
                    // Layer ties, back to front.
                    let mut i = 0;
                    while i < units.len() {
                        let mut j = i + 1;
                        while j < units.len() && units[j].layer == units[i].layer {
                            j += 1;
                        }
                        if j - i >= 2 {
                            let run = &units[i..j];
                            let overlapping = run.iter().enumerate().any(|(k, a)| {
                                run[k + 1..].iter().any(|b| overlaps(&a.raw, &b.raw))
                            });
                            warnings.push(TranslateWarning::LayerTie {
                                layer: units[i].layer,
                                views: run.iter().map(|u| u.source.clone()).collect(),
                                overlapping,
                            });
                        }
                        i = j;
                    }
                    origin = Some(org);
                    composition = Some(Composition::new(
                        CompositionId::new("file-layout")
                            .map_err(|_| TranslateError::InvalidTrackId)?,
                        Provenance::Translated,
                        canvas,
                        views,
                    ));
                }
            }
        }
    }
    if let Some(c) = composition {
        doc.default_composition = Some(c.id.clone());
        doc.compositions.push(c);
    }
    let v = doc.validate();
    if !v.errors.is_empty() {
        return Err(TranslateError::InvalidResult(v.errors));
    }
    let tracks = items
        .iter()
        .map(|it| TrackPlacement {
            track: it.id.clone(),
            shown: it.shown,
            placement: it.raw.clone().and_then(|r| r.placement()),
        })
        .collect();
    Ok(Mp4Translation {
        presentation: doc,
        tracks,
        origin,
        no_composition,
        warnings,
    })
}

// ------------------------------------------------------------ the way back

/// The values for one track header (identity movie matrix).
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct PlannedHeader {
    /// The track.
    pub track: TrackId,
    /// The nine matrix numbers, stored order.
    pub matrix: [i32; 9],
    /// Stored width, 16.16.
    pub width: u32,
    /// Stored height, 16.16.
    pub height: u32,
    /// The layer number (the front view is 0).
    pub layer: i16,
}

/// Where reading the plan back would not give what the document asked for.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum Difference {
    /// The rectangle read back differs from the view's.
    Placement {
        /// The track.
        track: TrackId,
        /// What the view asks for.
        wanted: Rect,
        /// What reading the header back gives.
        stored: Rect,
    },
    /// MP4 can only stretch: the view asks for another fit and the picture's
    /// shape (turned) differs from the rectangle's, or its shape is unknown.
    Fit {
        /// The view's index.
        view: usize,
        /// The track.
        track: TrackId,
        /// The fit asked for.
        fit: Fit,
    },
    /// MP4 cannot keep empty space around the views, or a view hanging over
    /// the canvas edge: the bounding box read back is not the canvas.
    Canvas {
        /// The canvas asked for.
        wanted: Canvas,
        /// The bounding box read back.
        stored: Rect,
    },
}

impl Difference {
    /// A stable code.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Placement { .. } => "placement",
            Self::Fit { .. } => "fit",
            Self::Canvas { .. } => "canvas",
        }
    }
}

/// What to write, and what would not come back the same.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct HeaderPlan {
    /// One per track shown, by view then member order.
    pub headers: Vec<PlannedHeader>,
    /// Differences; `Canvas` last. Empty means reading the plan back gives
    /// the same canvas, order, rectangles, rotation and mirroring.
    pub differences: Vec<Difference>,
}

/// Why no plan could be made.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum PlanError {
    /// The document is invalid.
    #[error("the document is invalid ({} fault(s))", .0.len())]
    InvalidDocument(Vec<ModelError>),
    /// No such composition.
    #[error("there is no composition {0}")]
    UnknownComposition(CompositionId),
    /// The composition is a record, not an instruction.
    #[error("composition {0} is a record, not an instruction")]
    NotActionable(CompositionId),
    /// A number does not fit a track header.
    #[error("view {view}, track {track}: the values do not fit a track header")]
    DoesNotFit {
        /// The view's index.
        view: usize,
        /// The track.
        track: TrackId,
    },
}

impl PlanError {
    /// A stable code.
    pub fn code(&self) -> &'static str {
        match self {
            Self::InvalidDocument(_) => "invalid_document",
            Self::UnknownComposition(_) => "unknown_composition",
            Self::NotActionable(_) => "not_actionable",
            Self::DoesNotFit { .. } => "does_not_fit",
        }
    }
}

/// Nearest whole number, halves toward plus infinity. `d` must be above 0.
fn round_div(n: i128, d: i128) -> i128 {
    (2 * n + d).div_euclid(2 * d)
}

/// A fraction in units of 2^-32 (its bottom number always divides 2^32 for
/// values made by [`place_track`]).
pub(crate) fn fixed32(r: &Rational) -> i128 {
    i128::from(r.numerator()) * ((1i128 << 32) / i128::from(r.denominator()))
}

fn from_fixed32(n: i128) -> Option<Rational> {
    Rational::new(i64::try_from(n).ok()?, 1 << 32).ok()
}

/// One length for all members of a group, in units of 2^-32 pixel. `steps`
/// are what each member's length is a whole number of. The length nearest to
/// `target` that all of them can hold, unless it is further from it than one
/// step of the coarsest member (then `None`).
fn common_extent(target: Rational, steps: &[i128]) -> Option<i128> {
    let gcd = crate::rational::gcd;
    let mut all = 1i128;
    for &step in steps {
        let shared = gcd(all.unsigned_abs(), step.unsigned_abs()) as i128;
        all = (all / shared.max(1)).checked_mul(step)?;
    }
    let (num, den) = (
        i128::from(target.numerator()) << 32,
        i128::from(target.denominator()),
    );
    // `round_div` doubles both numbers; refuse a step too large for that, so
    // each member keeps its own rounding instead.
    let step_of_all = den.checked_mul(all)?;
    step_of_all
        .checked_mul(2)?
        .checked_add(num.checked_mul(2)?)?;
    let extent = round_div(num, step_of_all).checked_mul(all)?;
    let off = extent.checked_mul(den)?.checked_sub(num)?.checked_abs()?;
    let coarsest = steps.iter().copied().max()?;
    (extent > 0 && off <= coarsest.checked_mul(den)?).then_some(extent)
}

/// Works out the track header values for a composition, with an identity
/// movie matrix. Writes nothing. It plans **position only**: it never reads
/// or plans a view's `shown` list or a track's `time_map`.
///
/// The members of a group view must lie in exactly the same place. When
/// their stored sizes would round differently, a length all of them can hold
/// is taken instead, never further from the view's than one scale step of the
/// largest member. Where there is none (unrelated sizes such as 854 and 1920
/// wide) each keeps its own rounding, and the save refuses the layout.
///
/// # Errors
///
/// A [`PlanError`] for an invalid document, an unknown or non-actionable
/// composition, or values that do not fit a header.
pub fn plan_headers(
    doc: &VideoPresentation,
    composition: &CompositionId,
) -> Result<HeaderPlan, PlanError> {
    let v = doc.validate();
    if !v.errors.is_empty() {
        return Err(PlanError::InvalidDocument(v.errors));
    }
    let comp = doc
        .compositions
        .iter()
        .find(|c| &c.id == composition)
        .ok_or_else(|| PlanError::UnknownComposition(composition.clone()))?;
    if !comp.provenance.is_actionable() {
        return Err(PlanError::NotActionable(composition.clone()));
    }
    let n = comp.views.len();
    let mut headers = Vec::new();
    let mut differences = Vec::new();
    let mut read_back: Vec<(i128, i128, i128, i128)> = Vec::new();
    for (i, view) in comp.views.iter().enumerate() {
        let members: Vec<&TrackId> = match &view.source {
            ViewSource::Track(t) => vec![t],
            ViewSource::AlternateGroup(g) => doc
                .alternate_groups
                .iter()
                .find(|x| &x.id == g)
                .map(|x| x.members.iter().collect())
                .unwrap_or_default(),
        };
        let layer = i16::try_from(n - 1 - i).unwrap_or(i16::MAX);
        let stored_header = |tid: &TrackId| {
            doc.tracks
                .iter()
                .find(|t| &t.id == tid)
                .and_then(|t| t.mp4_header.as_ref())
                .filter(|h| h.width > 0 && h.height > 0)
        };
        let swap = view.rotation.swaps_sides();
        let (tw, th) = if swap {
            (view.rect.height, view.rect.width)
        } else {
            (view.rect.width, view.rect.height)
        };
        // The length each member would get alone; when they differ, one that
        // all of them can hold, if there is one close enough.
        let shared = |target: Rational, side: fn(&Mp4TrackHeader) -> u32| {
            let steps: Vec<i128> = members
                .iter()
                .map(|t| stored_header(t).map_or(UNIT, |h| i128::from(side(h))))
                .collect();
            let (num, den) = (
                i128::from(target.numerator()) << 32,
                i128::from(target.denominator()),
            );
            let alone: Vec<i128> = steps.iter().map(|&s| round_div(num, den * s) * s).collect();
            if alone.windows(2).all(|p| p[0] == p[1]) {
                None
            } else {
                common_extent(target, &steps)
            }
        };
        let shared_w = shared(tw, |h| h.width);
        let shared_h = shared(th, |h| h.height);
        for &tid in &members {
            let fail = || PlanError::DoesNotFit {
                view: i,
                track: tid.clone(),
            };
            let stored = stored_header(tid);
            let rc = &view.rect;
            let (w, h, sw, sh) = match stored {
                Some(hd) => {
                    let (w, h) = (i128::from(hd.width), i128::from(hd.height));
                    let sw = round_div(
                        i128::from(tw.numerator()) << 32,
                        i128::from(tw.denominator()) * w,
                    );
                    let sh = round_div(
                        i128::from(th.numerator()) << 32,
                        i128::from(th.denominator()) * h,
                    );
                    (w, h, sw, sh)
                }
                None => {
                    let w = round_div(
                        i128::from(tw.numerator()) * UNIT,
                        i128::from(tw.denominator()),
                    );
                    let h = round_div(
                        i128::from(th.numerator()) * UNIT,
                        i128::from(th.denominator()),
                    );
                    (w, h, UNIT, UNIT)
                }
            };
            let fit_to = |shared: Option<i128>, size: i128, scale: i128| match shared {
                None => (size, scale),
                Some(e) if stored.is_some() => (size, e / size),
                Some(e) => (e / UNIT, scale),
            };
            let (w, sw) = fit_to(shared_w, w, sw);
            let (h, sh) = fit_to(shared_h, h, sh);
            if !(1..=i128::from(i32::MAX)).contains(&sw)
                || !(1..=i128::from(i32::MAX)).contains(&sh)
                || !(1..=i128::from(u32::MAX)).contains(&w)
                || !(1..=i128::from(u32::MAX)).contains(&h)
            {
                return Err(fail());
            }
            let (mut a, mut b, mut c, mut d) = (0i128, 0i128, 0i128, 0i128);
            match (view.rotation, view.mirrored) {
                (Rotation::Rotate0, false) => (a, d) = (sw, sh),
                (Rotation::Rotate180, false) => (a, d) = (-sw, -sh),
                (Rotation::Rotate0, true) => (a, d) = (-sw, sh),
                (Rotation::Rotate180, true) => (a, d) = (sw, -sh),
                (Rotation::Rotate90, false) => (b, c) = (sw, -sh),
                (Rotation::Rotate270, false) => (b, c) = (-sw, sh),
                (Rotation::Rotate90, true) => (b, c) = (-sw, -sh),
                (Rotation::Rotate270, true) => (b, c) = (sw, sh),
            }
            let shift = |edge: Rational, extent: i128| {
                let n = i128::from(edge.numerator()) * (1i128 << 32)
                    + (-extent).max(0) * i128::from(edge.denominator());
                round_div(n, i128::from(edge.denominator()) * UNIT)
            };
            let x = shift(rc.x, a * w + c * h);
            let y = shift(rc.y, b * w + d * h);
            let (Ok(x), Ok(y)) = (i32::try_from(x), i32::try_from(y)) else {
                return Err(fail());
            };
            let m = [a as i32, b as i32, 0, c as i32, d as i32, 0, x, y, W_ONE];
            let (w, h) = (w as u32, h as u32);
            let hdr = Mp4TrackHeader::new(3, layer, 0, m, w, h);
            let back = place_track(&hdr, &Mp4TrackHeader::IDENTITY_MATRIX).map_err(|_| fail())?;
            if back.rect != view.rect {
                differences.push(Difference::Placement {
                    track: tid.clone(),
                    wanted: view.rect,
                    stored: back.rect,
                });
            }
            if view.fit != Fit::Stretch {
                let same_shape = stored.is_some() && {
                    let (sw_, sh_) = if swap { (h, w) } else { (w, h) };
                    let l = i128::from(sw_)
                        .checked_mul(i128::from(rc.height.numerator()))
                        .and_then(|v| v.checked_mul(i128::from(rc.width.denominator())));
                    let r = i128::from(sh_)
                        .checked_mul(i128::from(rc.width.numerator()))
                        .and_then(|v| v.checked_mul(i128::from(rc.height.denominator())));
                    matches!((l, r), (Some(l), Some(r)) if l == r)
                };
                if !same_shape {
                    differences.push(Difference::Fit {
                        view: i,
                        track: tid.clone(),
                        fit: view.fit,
                    });
                }
            }
            read_back.push((
                fixed32(&back.rect.x),
                fixed32(&back.rect.y),
                fixed32(&back.rect.x) + fixed32(&back.rect.width),
                fixed32(&back.rect.y) + fixed32(&back.rect.height),
            ));
            headers.push(PlannedHeader {
                track: tid.clone(),
                matrix: m,
                width: w,
                height: h,
                layer,
            });
        }
    }
    if let (Some(l), Some(t), Some(r), Some(b)) = (
        read_back.iter().map(|e| e.0).min(),
        read_back.iter().map(|e| e.1).min(),
        read_back.iter().map(|e| e.2).max(),
        read_back.iter().map(|e| e.3).max(),
    ) {
        let bbox = (|| {
            Some(Rect::new(
                from_fixed32(l)?,
                from_fixed32(t)?,
                from_fixed32(r - l)?,
                from_fixed32(b - t)?,
            ))
        })();
        if let Some(stored) = bbox {
            let exact = stored.x == Rational::from_integer(0)
                && stored.y == Rational::from_integer(0)
                && stored.width == comp.canvas.width
                && stored.height == comp.canvas.height;
            if !exact {
                differences.push(Difference::Canvas {
                    wanted: comp.canvas,
                    stored,
                });
            }
        }
    }
    Ok(HeaderPlan {
        headers,
        differences,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::isobmff::{MovieHeader, VideoTrackFacts};

    const W0: u32 = 0x4000_0000;
    const IDENT: [i32; 9] = Mp4TrackHeader::IDENTITY_MATRIX;
    const SIZE_W: u32 = 1920 << 16;
    const SIZE_H: u32 = 1080 << 16;

    fn mx(a: u32, b: u32, c: u32, d: u32, x: u32, y: u32) -> [i32; 9] {
        [
            a as i32, b as i32, 0, c as i32, d as i32, 0, x as i32, y as i32, W0 as i32,
        ]
    }
    fn r(n: i64) -> Rational {
        Rational::from_integer(n)
    }
    fn rc(x: i64, y: i64, w: i64, h: i64) -> Rect {
        Rect::new(r(x), r(y), r(w), r(h))
    }
    fn tid(n: u32) -> TrackId {
        TrackId::new(format!("track-{n}")).unwrap()
    }
    fn aid() -> AssetId {
        AssetId::new("file").unwrap()
    }
    // Section 7 matrices.
    fn m1() -> [i32; 9] {
        IDENT
    }
    fn m2() -> [i32; 9] {
        mx(0x8000, 0, 0, 0x8000, 0x03C0_0000, 0x021C_0000)
    }
    fn m4() -> [i32; 9] {
        mx(0, 0x10000, 0xFFFF_0000, 0, 0x0438_0000, 0)
    }
    fn m5() -> [i32; 9] {
        mx(0, 0x10000, 0xFFFF_0000, 0, 0, 0)
    }
    fn m12() -> [i32; 9] {
        mx(0x10000, 0, 0x4000, 0x10000, 0, 0)
    }
    fn m16() -> [i32; 9] {
        mx(0x8000, 0, 0, 0x8000, 0x0064_0000, 0x0032_0000)
    }

    fn tk(id: u32, flags: u32, layer: i16, alt: i16, m: [i32; 9]) -> VideoTrackFacts {
        tk_sized(id, flags, layer, alt, m, SIZE_W, SIZE_H)
    }
    fn tk_sized(
        id: u32,
        flags: u32,
        layer: i16,
        alt: i16,
        m: [i32; 9],
        w: u32,
        h: u32,
    ) -> VideoTrackFacts {
        VideoTrackFacts {
            track_id: id,
            tkhd_version: 0,
            header: Mp4TrackHeader::new(flags, layer, alt, m, w, h),
            width: Rational::new(i64::from(w), 65_536).unwrap(),
            height: Rational::new(i64::from(h), 65_536).unwrap(),
            media_timescale: None,
            mdhd_version: None,
            media_duration: None,
            language: None,
            extended_language: None,
            edit_list: None,
            references: Vec::new(),
            picture_times: None,
        }
    }
    fn lay_m(tracks: Vec<VideoTrackFacts>, movie: [i32; 9]) -> Mp4Layout {
        Mp4Layout {
            brand: None,
            movie: MovieHeader {
                version: 0,
                timescale: 1000,
                matrix: movie,
            },
            track_count: tracks.len(),
            video_tracks: tracks,
            other_tracks: Vec::new(),
            unreadable_other_tracks: 0,
            duplicate_track_ids: Vec::new(),
            fragmented: false,
        }
    }
    fn lay(tracks: Vec<VideoTrackFacts>) -> Mp4Layout {
        lay_m(tracks, IDENT)
    }
    fn go(l: &Mp4Layout) -> Mp4Translation {
        translate_layout(aid(), l).unwrap()
    }
    fn comp_of(t: &Mp4Translation) -> &Composition {
        &t.presentation.compositions[0]
    }
    fn view_rects(t: &Mp4Translation) -> Vec<(ViewSource, Rect)> {
        comp_of(t)
            .views
            .iter()
            .map(|v| (v.source.clone(), v.rect))
            .collect()
    }
    fn ex_a(l1: i16, l2: i16) -> Mp4Layout {
        lay(vec![tk(1, 7, l1, 0, m1()), tk(2, 7, l2, 0, m2())])
    }

    #[test]
    fn a_common_length_too_large_to_round_is_none() {
        // The product fits an i128, but twice it does not.
        let steps = [3_300_000_001, 3_300_000_003, 3_300_000_005, 3_300_000_007];
        assert!(steps.iter().product::<i128>().checked_mul(2).is_none());
        assert_eq!(common_extent(r(640), &steps), None);
    }

    #[test]
    fn a_inset() {
        let t = go(&ex_a(0, -1));
        let c = comp_of(&t);
        assert_eq!(c.canvas, Canvas::new(r(1920), r(1080)));
        assert_eq!(
            view_rects(&t),
            vec![
                (ViewSource::Track(tid(1)), rc(0, 0, 1920, 1080)),
                (ViewSource::Track(tid(2)), rc(960, 540, 960, 540)),
            ]
        );
        assert_eq!(t.origin, Some((r(0), r(0))));
        assert!(t.warnings.is_empty());
        assert_eq!(c.provenance, Provenance::Translated);
        assert!(c.views.iter().all(|v| v.fit == Fit::Stretch));
        assert_eq!(t.presentation.default_composition, Some(c.id.clone()));
        assert_eq!(c.id.as_str(), "file-layout");
        assert!(t.no_composition.is_none());
        assert_eq!(t.tracks.len(), 2);
        assert!(t.tracks[0].shown);
        let n = &t.presentation.tracks[0];
        assert_eq!(n.native_id, Some(NativeTrackId::Mp4 { track_id: 1 }));
        assert_eq!(n.mp4_header.as_ref().unwrap().matrix, m1());
    }

    #[test]
    fn b_side_by_side() {
        let half = |x: u32| mx(0x10000, 0, 0, 0x10000, x, 0);
        let l = lay(vec![
            tk_sized(1, 7, 0, 0, half(0), 0x03C0_0000, 0x0438_0000),
            tk_sized(2, 7, 0, 0, half(0x03C0_0000), 0x03C0_0000, 0x0438_0000),
        ]);
        let t = go(&l);
        assert_eq!(comp_of(&t).canvas, Canvas::new(r(1920), r(1080)));
        assert_eq!(
            view_rects(&t),
            vec![
                (ViewSource::Track(tid(1)), rc(0, 0, 960, 1080)),
                (ViewSource::Track(tid(2)), rc(960, 0, 960, 1080)),
            ]
        );
        assert_eq!(
            t.warnings,
            vec![TranslateWarning::LayerTie {
                layer: 0,
                views: vec![ViewSource::Track(tid(1)), ViewSource::Track(tid(2))],
                overlapping: false
            }]
        );
    }

    #[test]
    fn c_grid() {
        let q = |x: u32, y: u32| mx(0x8000, 0, 0, 0x8000, x, y);
        let l = lay(vec![
            tk(1, 7, 0, 0, q(0, 0)),
            tk(2, 7, 0, 0, q(0x03C0_0000, 0)),
            tk(3, 7, 0, 0, q(0, 0x021C_0000)),
            tk(4, 7, 0, 0, q(0x03C0_0000, 0x021C_0000)),
        ]);
        let t = go(&l);
        assert_eq!(comp_of(&t).canvas, Canvas::new(r(1920), r(1080)));
        let want = [(0, 0), (960, 0), (0, 540), (960, 540)];
        for (i, (x, y)) in want.iter().enumerate() {
            assert_eq!(comp_of(&t).views[i].rect, rc(*x, *y, 960, 540));
        }
        assert_eq!(t.warnings.len(), 1);
        match &t.warnings[0] {
            TranslateWarning::LayerTie {
                views, overlapping, ..
            } => {
                assert_eq!(views.len(), 4);
                assert!(!overlapping);
            }
            w => panic!("{w:?}"),
        }
    }

    #[test]
    fn d_phone_video_and_no_shift_stored() {
        let t = go(&lay(vec![tk(1, 7, 0, 0, m4())]));
        assert_eq!(comp_of(&t).canvas, Canvas::new(r(1080), r(1920)));
        assert_eq!(comp_of(&t).views.len(), 1);
        let v = &comp_of(&t).views[0];
        assert_eq!(v.rect, rc(0, 0, 1080, 1920));
        assert_eq!(v.rotation, Rotation::Rotate90);
        assert!(!v.mirrored);
        assert_eq!(t.origin, Some((r(0), r(0))));
        assert!(t.warnings.is_empty());
        let t5 = go(&lay(vec![tk(1, 7, 0, 0, m5())]));
        assert_eq!(comp_of(&t5).views, comp_of(&t).views);
        assert_eq!(comp_of(&t5).canvas, comp_of(&t).canvas);
        assert_eq!(t5.origin, Some((r(-1080), r(0))));
    }

    fn ex_e() -> Mp4Layout {
        lay_m(vec![tk(1, 7, 0, 0, m1()), tk(2, 7, -1, 0, m2())], m16())
    }

    #[test]
    fn e_movie_matrix() {
        let t = go(&ex_e());
        // In movie space the tracks are 100,50,960,540 and 580,320,480,270.
        assert_eq!(
            t.tracks[0].placement.as_ref().unwrap().rect,
            rc(100, 50, 960, 540)
        );
        assert_eq!(
            t.tracks[1].placement.as_ref().unwrap().rect,
            rc(580, 320, 480, 270)
        );
        assert_eq!(comp_of(&t).canvas, Canvas::new(r(960), r(540)));
        assert_eq!(
            view_rects(&t),
            vec![
                (ViewSource::Track(tid(1)), rc(0, 0, 960, 540)),
                (ViewSource::Track(tid(2)), rc(480, 270, 480, 270)),
            ]
        );
        assert_eq!(t.origin, Some((r(100), r(50))));
    }

    #[test]
    fn f_tie_that_matters() {
        let t = go(&ex_a(0, 0));
        assert_eq!(
            view_rects(&t),
            vec![
                (ViewSource::Track(tid(1)), rc(0, 0, 1920, 1080)),
                (ViewSource::Track(tid(2)), rc(960, 540, 960, 540)),
            ]
        );
        assert_eq!(
            t.warnings,
            vec![TranslateWarning::LayerTie {
                layer: 0,
                views: vec![ViewSource::Track(tid(1)), ViewSource::Track(tid(2))],
                overlapping: true
            }]
        );
    }

    fn three(flags: [u32; 3], third: [i32; 9]) -> Mp4Layout {
        lay(vec![
            tk(1, flags[0], 0, 1, m1()),
            tk(2, flags[1], 0, 1, m1()),
            tk(3, flags[2], 0, 1, third),
        ])
    }

    #[test]
    fn g_three_angles() {
        let t = go(&three([7, 6, 6], m1()));
        assert_eq!(t.presentation.alternate_groups.len(), 1);
        let g = &t.presentation.alternate_groups[0];
        assert_eq!(g.id.as_str(), "alt-1");
        assert_eq!(g.provenance, Provenance::Native);
        assert_eq!(g.default, Some(tid(1)));
        assert_eq!(g.members, vec![tid(1), tid(2), tid(3)]);
        assert_eq!(comp_of(&t).views.len(), 1);
        assert_eq!(
            comp_of(&t).views[0].source,
            ViewSource::AlternateGroup(g.id.clone())
        );
        assert!(t.warnings.is_empty());

        let t = go(&three([7, 7, 7], m1()));
        assert_eq!(t.presentation.alternate_groups[0].default, None);
        assert_eq!(comp_of(&t).views.len(), 1);
        assert!(t.warnings.is_empty());

        let t = go(&three([7, 6, 6], m2()));
        assert_eq!(comp_of(&t).views.len(), 1);
        assert_eq!(comp_of(&t).views[0].source, ViewSource::Track(tid(1)));
        assert_eq!(
            t.warnings,
            vec![TranslateWarning::GroupPlacementsDiffer {
                group: GroupId::new("alt-1").unwrap()
            }]
        );

        let t = go(&three([7, 7, 7], m2()));
        assert!(t.presentation.compositions.is_empty());
        assert!(t.origin.is_none());
        assert_eq!(
            t.no_composition,
            Some(NoComposition::GroupPlacementsDiffer {
                group: GroupId::new("alt-1").unwrap()
            })
        );
        assert!(t.presentation.default_composition.is_none());
        assert_eq!(t.presentation.alternate_groups.len(), 1);
    }

    #[test]
    fn h_one_bad_track() {
        let l = lay(vec![tk(1, 7, 0, 0, m1()), tk(2, 7, -1, 0, m12())]);
        let t = go(&l);
        assert!(t.presentation.compositions.is_empty());
        assert_eq!(
            t.no_composition,
            Some(NoComposition::TrackNotTranslated {
                tracks: vec![tid(2)]
            })
        );
        assert!(t.tracks[0].placement.is_ok());
        assert_eq!(t.tracks[1].placement, Err(NotTranslated::NotRightAngle));
        assert_eq!(t.presentation.tracks.len(), 2);
    }

    #[test]
    fn i_way_back_from_a_file() {
        for m in [m4(), m5()] {
            let t = go(&lay(vec![tk(1, 7, 0, 0, m)]));
            let id = comp_of(&t).id.clone();
            let p = plan_headers(&t.presentation, &id).unwrap();
            assert_eq!(p.headers[0].matrix, m4());
            assert_eq!((p.headers[0].width, p.headers[0].height), (SIZE_W, SIZE_H));
            assert!(p.differences.is_empty(), "{:?}", p.differences);
        }
        let t = go(&ex_e());
        let id = comp_of(&t).id.clone();
        let p = plan_headers(&t.presentation, &id).unwrap();
        assert_eq!(p.headers[0].track, tid(1));
        assert_eq!(p.headers[0].matrix, mx(0x8000, 0, 0, 0x8000, 0, 0));
        assert_eq!(p.headers[0].layer, 1);
        assert_eq!(p.headers[1].track, tid(2));
        assert_eq!(
            p.headers[1].matrix,
            mx(0x4000, 0, 0, 0x4000, 0x01E0_0000, 0x010E_0000)
        );
        assert_eq!(p.headers[1].layer, 0);
        assert!(p.differences.is_empty(), "{:?}", p.differences);
    }

    /// Members of different sizes are given one length, so that the group is
    /// read back as one view; sizes with no common length close enough are not.
    #[test]
    fn a_group_of_different_sizes_is_planned_into_one_place() {
        let back = |widths: [u32; 2]| {
            let file = lay(widths
                .iter()
                .enumerate()
                .map(|(i, w)| tk_sized(i as u32 + 1, 7, 0, 1, m1(), w << 16, 90 << 16))
                .collect());
            let mut doc = go(&file).presentation;
            let group = doc.alternate_groups[0].id.clone();
            let mut view = View::new(ViewSource::AlternateGroup(group), rc(0, 0, 102, 90));
            view.fit = Fit::Stretch;
            let comp = Composition::new(
                CompositionId::new("c").unwrap(),
                Provenance::Meedya,
                Canvas::new(r(102), r(90)),
                vec![view],
            );
            let id = comp.id.clone();
            doc.compositions.push(comp);
            let plan = plan_headers(&doc, &id).unwrap();
            plan.headers
                .iter()
                .map(|h| {
                    let hdr = Mp4TrackHeader::new(3, h.layer, 1, h.matrix, h.width, h.height);
                    place_track(&hdr, &IDENT).unwrap().rect
                })
                .collect::<Vec<_>>()
        };
        let pair = back([320, 160]);
        assert_eq!(pair[0], pair[1]);
        let off = fixed32(&pair[0].width) - (102i128 << 32);
        assert!(off.abs() <= 320 << 16, "{off}");
        // 854 and 1920 only share steps of 12.5 pixels: each keeps its own.
        let pair = back([854, 1920]);
        assert_ne!(pair[0], pair[1]);
    }

    #[test]
    fn flags_decide_what_is_shown() {
        for (flags, shown) in [
            (1u32, false),
            (2, false),
            (0, false),
            (3, true),
            (0xB, true),
        ] {
            // A second, switched-off track marks the file, so both flags count.
            let t = go(&lay(vec![tk(1, flags, 0, 0, m1()), tk(2, 2, 0, 0, m1())]));
            assert_eq!(t.tracks[0].shown, shown, "flags {flags:#x}");
            if !shown {
                assert_eq!(t.no_composition, Some(NoComposition::NoShownTrack));
            }
        }
        assert_eq!(
            go(&lay(vec![tk(1, 0xB, 0, 0, m1())])).presentation,
            go(&lay(vec![tk(1, 3, 0, 0, m1())]))
                .presentation
                .tap_header_flags(0xB)
        );
        // A file that marks no track: `0x1` alone shows a picture.
        let t = go(&lay(vec![tk(1, 1, 0, 0, m1()), tk(2, 0, 0, 0, m1())]));
        assert!(t.tracks[0].shown && !t.tracks[1].shown);
        assert_eq!(comp_of(&t).views.len(), 1);
        // A track that could not be read might carry a mark.
        let mut l = lay(vec![tk(1, 1, 0, 0, m1())]);
        l.unreadable_other_tracks = 1;
        assert!(!go(&l).tracks[0].shown);
        let none = go(&lay(vec![]));
        assert_eq!(none.no_composition, Some(NoComposition::NoShownTrack));
        assert!(none.tracks.is_empty());
        assert!(none.warnings.is_empty());
    }

    // Helper so the 0xB / 0x3 comparison only differs by the stored flags.
    trait TapFlags {
        fn tap_header_flags(self, flags: u32) -> Self;
    }
    impl TapFlags for VideoPresentation {
        fn tap_header_flags(mut self, flags: u32) -> Self {
            for t in &mut self.tracks {
                t.mp4_header.as_mut().unwrap().flags = flags;
            }
            self
        }
    }

    #[test]
    fn order_does_not_depend_on_file_order_and_layers_extremes() {
        let a = lay(vec![
            tk(1, 7, i16::MAX, 0, m1()),
            tk(2, 7, i16::MIN, 0, m2()),
            tk(3, 7, 0, 0, m2()),
        ]);
        let mut b = a.clone();
        b.video_tracks.reverse();
        let (ta, tb) = (go(&a), go(&b));
        assert_eq!(view_rects(&ta), view_rects(&tb));
        let order: Vec<ViewSource> = view_rects(&ta).into_iter().map(|v| v.0).collect();
        assert_eq!(
            order,
            vec![
                ViewSource::Track(tid(1)),
                ViewSource::Track(tid(3)),
                ViewSource::Track(tid(2))
            ]
        );
    }

    #[test]
    fn negative_group_number_and_lone_member() {
        let t = go(&lay(vec![
            tk(1, 7, 0, -1, m1()),
            tk(2, 6, 0, -1, m1()),
            tk(3, 7, 0, 5, m2()),
        ]));
        let ids: Vec<&str> = t
            .presentation
            .alternate_groups
            .iter()
            .map(|g| g.id.as_str())
            .collect();
        assert_eq!(ids, vec!["alt--1"]);
        // Track 3 is alone with number 5: no group, its own view.
        assert_eq!(comp_of(&t).views.len(), 2);
    }

    #[test]
    fn group_members_that_differ_in_one_thing() {
        // Only the layer differs.
        let t = go(&lay(vec![tk(1, 7, 0, 1, m1()), tk(2, 6, 1, 1, m1())]));
        assert_eq!(comp_of(&t).views[0].source, ViewSource::Track(tid(1)));
        assert_eq!(t.warnings.len(), 1);
        // Only the rotation differs.
        let t = go(&lay(vec![
            tk(1, 7, 0, 1, m1()),
            tk(2, 6, 0, 1, mx(0, 0x10000, 0xFFFF_0000, 0, 0x0780_0000, 0)),
        ]));
        assert_eq!(t.warnings.len(), 1);
        // One member did not translate: the group differs, one shown.
        let t = go(&lay(vec![tk(1, 7, 0, 1, m1()), tk(2, 6, 0, 1, m12())]));
        assert_eq!(comp_of(&t).views[0].source, ViewSource::Track(tid(1)));
        assert_eq!(t.warnings.len(), 1);
        // The shown member itself did not translate.
        let t = go(&lay(vec![tk(1, 6, 0, 1, m1()), tk(2, 7, 0, 1, m12())]));
        assert_eq!(
            t.no_composition,
            Some(NoComposition::TrackNotTranslated {
                tracks: vec![tid(2)]
            })
        );
        // Group with no shown member makes no view and no error.
        let t = go(&lay(vec![
            tk(1, 6, 0, 1, m1()),
            tk(2, 6, 0, 1, m1()),
            tk(3, 7, 0, 0, m1()),
        ]));
        assert_eq!(comp_of(&t).views.len(), 1);
    }

    fn small(id: u32, x: u32) -> VideoTrackFacts {
        tk_sized(
            id,
            7,
            0,
            0,
            mx(0x10000, 0, 0, 0x10000, x, 0),
            16 << 16,
            16 << 16,
        )
    }

    #[test]
    fn view_count_limit() {
        let mk = |n: u32| lay((1..=n).map(|i| small(i, (i - 1) * (16 << 16))).collect());
        let t = go(&mk(64));
        assert_eq!(comp_of(&t).views.len(), 64);
        let t = go(&mk(65));
        assert_eq!(
            t.no_composition,
            Some(NoComposition::TooManyViews { found: 65 })
        );
        assert_eq!(t.presentation.tracks.len(), 65);
    }

    #[test]
    fn canvas_side_limit() {
        let wide = |w_px: u32| {
            lay(vec![tk_sized(
                1,
                7,
                0,
                0,
                mx(16 << 16, 0, 0, 0x10000, 0, 0),
                w_px << 16,
                SIZE_H,
            )])
        };
        let t = go(&wide(4096));
        assert_eq!(comp_of(&t).canvas.width, r(65_536));
        let t = go(&wide(4097));
        assert_eq!(t.no_composition, Some(NoComposition::CanvasTooLarge));
        assert!(t.tracks[0].placement.is_ok());
    }

    #[test]
    fn track_numbers() {
        assert_eq!(
            translate_layout(aid(), &lay(vec![tk(0, 7, 0, 0, m1())])),
            Err(TranslateError::InvalidTrackId)
        );
        assert_eq!(
            translate_layout(
                aid(),
                &lay(vec![tk(4, 7, 0, 0, m1()), tk(4, 7, 0, 0, m1())])
            ),
            Err(TranslateError::DuplicateVideoTrackId { track_id: 4 })
        );
        // A repeat between video and sound is only reported by the reader.
        let mut l = lay(vec![tk(4, 7, 0, 0, m1())]);
        l.duplicate_track_ids.push(4);
        l.track_count = 2;
        assert!(translate_layout(aid(), &l).is_ok());
    }

    #[test]
    fn codes_are_distinct_and_fixed() {
        use MatrixKind::*;
        let nt = [
            NotTranslated::Perspective { matrix: Track },
            NotTranslated::ScaleTermNotOne { matrix: Movie },
            NotTranslated::ZeroSize,
            NotTranslated::NotRightAngle,
            NotTranslated::NotExact,
            NotTranslated::OutOfRange,
        ]
        .map(|e| e.code());
        assert_eq!(
            nt,
            [
                "perspective",
                "scale_term_not_one",
                "zero_size",
                "not_right_angle",
                "not_exact",
                "out_of_range"
            ]
        );
        let g = GroupId::new("g").unwrap();
        let nc = [
            NoComposition::NoShownTrack,
            NoComposition::TrackNotTranslated { tracks: vec![] },
            NoComposition::GroupPlacementsDiffer { group: g.clone() },
            NoComposition::TooManyViews { found: 1 },
            NoComposition::CanvasTooLarge,
        ]
        .map(|e| e.code());
        assert_eq!(
            nc,
            [
                "no_shown_track",
                "track_not_translated",
                "group_placements_differ",
                "too_many_views",
                "canvas_too_large"
            ]
        );
        assert_eq!(
            [
                TranslateWarning::GroupPlacementsDiffer { group: g },
                TranslateWarning::LayerTie {
                    layer: 0,
                    views: vec![],
                    overlapping: false
                }
            ]
            .map(|e| e.code()),
            ["group_placements_differ", "layer_tie"]
        );
        assert_eq!(
            [
                TranslateError::InvalidTrackId,
                TranslateError::DuplicateVideoTrackId { track_id: 1 },
                TranslateError::InvalidResult(vec![])
            ]
            .map(|e| e.code()),
            [
                "invalid_track_id",
                "duplicate_video_track_id",
                "invalid_result"
            ]
        );
        let c = CompositionId::new("c").unwrap();
        assert_eq!(
            [
                PlanError::InvalidDocument(vec![]),
                PlanError::UnknownComposition(c.clone()),
                PlanError::NotActionable(c),
                PlanError::DoesNotFit {
                    view: 0,
                    track: tid(1)
                }
            ]
            .map(|e| e.code()),
            [
                "invalid_document",
                "unknown_composition",
                "not_actionable",
                "does_not_fit"
            ]
        );
        let z = rc(0, 0, 1, 1);
        assert_eq!(
            [
                Difference::Placement {
                    track: tid(1),
                    wanted: z,
                    stored: z
                },
                Difference::Fit {
                    view: 0,
                    track: tid(1),
                    fit: Fit::Cover
                },
                Difference::Canvas {
                    wanted: Canvas::new(r(1), r(1)),
                    stored: z
                }
            ]
            .map(|e| e.code()),
            ["placement", "fit", "canvas"]
        );
    }
}
