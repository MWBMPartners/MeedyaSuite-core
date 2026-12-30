// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.

//! The document: assets, tracks, alternates groups and compositions.
//!
//! Public structs are `#[non_exhaustive]` and built with `new`, then
//! adjusted through their public fields. Ten of them (document, asset,
//! track, group, composition, view, time map, companion track, track labels,
//! link) keep fields this version does not know
//! (see `unknown_fields`), so a newer file survives a read and write.

use crate::id::{AssetId, CompositionId, GroupId, TrackId, ViewId};
use crate::json::SCHEMA_VERSION;
use crate::labels::{CompanionTrack, TrackLabels};
use crate::links::Link;
use crate::native::{Mp4TrackHeader, NativeTrackId, Provenance, RawField};
use crate::rational::Rational;
use crate::time::{TimeMap, TimeRange};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

type Extra = BTreeMap<String, Value>;

/// One media file that holds video tracks.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Asset {
    /// Identifier.
    pub id: AssetId,
    #[serde(flatten)]
    extra: Extra,
}

impl Asset {
    /// A new asset.
    pub fn new(id: AssetId) -> Self {
        Self {
            id,
            extra: Extra::new(),
        }
    }
    /// Fields this version does not know.
    pub fn unknown_fields(&self) -> &BTreeMap<String, Value> {
        &self.extra
    }
}

/// One video track. An ordinary MV-HEVC or side-by-side 3D stream is **one**
/// track; its two eyes are never two views.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct VideoTrack {
    /// Identifier.
    pub id: TrackId,
    /// The asset it lives in.
    pub asset: AssetId,
    /// How the container names it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub native_id: Option<NativeTrackId>,
    /// The MP4/MOV header exactly as stored (evidence only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mp4_header: Option<Mp4TrackHeader>,
    /// Values from other containers, as text.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub raw: Vec<RawField>,
    /// When each part of the media plays on the shared clock. `None` means
    /// timing is **not stated**, not "starts at 0". Not written when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time_map: Option<TimeMap>,
    /// Language, roles, title and the rest, when the file states them. `None`
    /// means not stated. Not written when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub labels: Option<TrackLabels>,
    #[serde(flatten)]
    extra: Extra,
}

impl VideoTrack {
    /// A new track with no container facts.
    pub fn new(id: TrackId, asset: AssetId) -> Self {
        Self {
            id,
            asset,
            native_id: None,
            mp4_header: None,
            raw: Vec::new(),
            time_map: None,
            labels: None,
            extra: Extra::new(),
        }
    }
    /// Fields this version does not know.
    pub fn unknown_fields(&self) -> &BTreeMap<String, Value> {
        &self.extra
    }
}

/// Tracks of which one is shown at a time (camera angles).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct AlternateGroup {
    /// Identifier.
    pub id: GroupId,
    /// Where this grouping came from.
    pub provenance: Provenance,
    /// The tracks, in order.
    pub members: Vec<TrackId>,
    /// The one shown by default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<TrackId>,
    #[serde(flatten)]
    extra: Extra,
}

impl AlternateGroup {
    /// A new group with no default.
    pub fn new(id: GroupId, provenance: Provenance, members: Vec<TrackId>) -> Self {
        Self {
            id,
            provenance,
            members,
            default: None,
            extra: Extra::new(),
        }
    }
    /// Fields this version does not know.
    pub fn unknown_fields(&self) -> &BTreeMap<String, Value> {
        &self.extra
    }
}

/// The area views are placed on. Origin top left, x right, y down, square
/// pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Canvas {
    /// Width in pixels.
    pub width: Rational,
    /// Height in pixels.
    pub height: Rational,
}

impl Canvas {
    /// A canvas of the given size.
    pub fn new(width: Rational, height: Rational) -> Self {
        Self { width, height }
    }
}

/// A place on the canvas, in canvas pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Rect {
    /// Left edge.
    pub x: Rational,
    /// Top edge.
    pub y: Rational,
    /// Width.
    pub width: Rational,
    /// Height.
    pub height: Rational,
}

impl Rect {
    /// A rectangle.
    pub fn new(x: Rational, y: Rational, width: Rational, height: Rational) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }
}

/// How a picture fills its rectangle.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum Fit {
    /// Whole picture visible, shape kept (bars if needed).
    #[default]
    Contain,
    /// Rectangle filled, shape kept (edges cut).
    Cover,
    /// Rectangle filled, shape changed.
    Stretch,
}

/// A clockwise right-angle turn of a picture before it is fitted into its
/// rectangle. No other angle exists in this model.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum Rotation {
    /// Not turned.
    #[default]
    Rotate0,
    /// Turned a quarter, clockwise.
    Rotate90,
    /// Turned a half.
    Rotate180,
    /// Turned three quarters clockwise (a quarter anticlockwise).
    Rotate270,
}

impl Rotation {
    /// True for [`Rotation::Rotate0`] (the value that is not written to JSON).
    pub fn is_none(&self) -> bool {
        matches!(self, Self::Rotate0)
    }
    /// True for a quarter or three-quarter turn (width and height swap).
    pub fn swaps_sides(&self) -> bool {
        matches!(self, Self::Rotate90 | Self::Rotate270)
    }
}

/// What a view shows.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum ViewSource {
    /// One track.
    Track(TrackId),
    /// Whichever member of the group is chosen.
    AlternateGroup(GroupId),
}

/// One picture placed on the canvas.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct View {
    /// An optional name for this view, unique within its composition. A
    /// label only. Not written when absent, so documents without it are
    /// unchanged.
    #[serde(
        default,
        deserialize_with = "stated_view_id",
        skip_serializing_if = "Option::is_none"
    )]
    pub id: Option<ViewId>,
    /// What it shows.
    pub source: ViewSource,
    /// Where it goes.
    pub rect: Rect,
    /// How it fills the rectangle.
    #[serde(default)]
    pub fit: Fit,
    /// The picture is first flipped left to right (if `mirrored`), then
    /// turned clockwise by this much, then fitted into `rect`. `rect` is the
    /// **final** place on the canvas, after turning; `fit` works on the
    /// turned picture's shape. Not written when `Rotate0`.
    #[serde(default, skip_serializing_if = "Rotation::is_none")]
    pub rotation: Rotation,
    /// Flipped left to right before turning. Not written when false.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub mirrored: bool,
    /// The author's schedule: when this view is shown, on the composition
    /// clock (half open ranges, in order, not overlapping). `None` means
    /// "whenever its source has a picture"; an **empty** list is an error,
    /// so clearing it can never turn into "always". A view is visible where
    /// both this and the source's `time_map` say so. Not written when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shown: Option<Vec<TimeRange>>,
    #[serde(flatten)]
    extra: Extra,
}

/// An `id` that is written must be one: `null` would otherwise read as none
/// and be left out when the document is written again.
fn stated_view_id<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<ViewId>, D::Error> {
    ViewId::deserialize(d).map(Some)
}

impl View {
    /// Equal in everything but the [`id`](Self::id), which is only a label.
    #[cfg(feature = "output-plan")]
    pub(crate) fn same_apart_from_id(&self, other: &Self) -> bool {
        let unlabelled = |v: &Self| Self {
            id: None,
            ..v.clone()
        };
        unlabelled(self) == unlabelled(other)
    }

    /// A view with the default fit (`Contain`), not turned, not mirrored.
    pub fn new(source: ViewSource, rect: Rect) -> Self {
        Self {
            id: None,
            source,
            rect,
            fit: Fit::Contain,
            rotation: Rotation::Rotate0,
            mirrored: false,
            shown: None,
            extra: Extra::new(),
        }
    }
    /// Fields this version does not know.
    pub fn unknown_fields(&self) -> &BTreeMap<String, Value> {
        &self.extra
    }
}

/// Views shown together on one canvas.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Composition {
    /// Identifier.
    pub id: CompositionId,
    /// Where this composition came from.
    pub provenance: Provenance,
    /// The canvas.
    pub canvas: Canvas,
    /// The views, **back to front**: the first is furthest back.
    pub views: Vec<View>,
    #[serde(flatten)]
    extra: Extra,
}

impl Composition {
    /// Equal in everything but the labels its views carry.
    #[cfg(feature = "output-plan")]
    pub(crate) fn same_apart_from_view_ids(&self, other: &Self) -> bool {
        let unlabelled = |c: &Self| {
            let mut c = c.clone();
            for v in &mut c.views {
                v.id = None;
            }
            c
        };
        unlabelled(self) == unlabelled(other)
    }

    /// A new composition.
    pub fn new(
        id: CompositionId,
        provenance: Provenance,
        canvas: Canvas,
        views: Vec<View>,
    ) -> Self {
        Self {
            id,
            provenance,
            canvas,
            views,
            extra: Extra::new(),
        }
    }
    /// Fields this version does not know.
    pub fn unknown_fields(&self) -> &BTreeMap<String, Value> {
        &self.extra
    }
}

/// The whole document.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct VideoPresentation {
    /// Always [`SCHEMA_VERSION`] when written by this version.
    pub schema_version: u32,
    /// Media files.
    #[serde(default)]
    pub assets: Vec<Asset>,
    /// Video tracks.
    #[serde(default)]
    pub tracks: Vec<VideoTrack>,
    /// Alternates groups.
    #[serde(default)]
    pub alternate_groups: Vec<AlternateGroup>,
    /// Compositions.
    #[serde(default)]
    pub compositions: Vec<Composition>,
    /// The composition to show first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_composition: Option<CompositionId>,
    /// Sound, subtitle and other tracks. A separate list so a reader that
    /// does not know it never mistakes one for a picture.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub companion_tracks: Vec<CompanionTrack>,
    /// Groups of companion tracks: play at most one of these.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub companion_groups: Vec<AlternateGroup>,
    /// Which track is the sound, subtitles and so on for which picture, and
    /// which track stands in for another. Stated, never worked out.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub links: Vec<Link>,
    #[serde(flatten)]
    extra: Extra,
}

impl VideoPresentation {
    /// An empty document at the current schema version.
    pub fn new() -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            assets: Vec::new(),
            tracks: Vec::new(),
            alternate_groups: Vec::new(),
            compositions: Vec::new(),
            default_composition: None,
            companion_tracks: Vec::new(),
            companion_groups: Vec::new(),
            links: Vec::new(),
            extra: Extra::new(),
        }
    }
    /// Fields this version does not know.
    pub fn unknown_fields(&self) -> &BTreeMap<String, Value> {
        &self.extra
    }
}

impl Default for VideoPresentation {
    fn default() -> Self {
        Self::new()
    }
}
