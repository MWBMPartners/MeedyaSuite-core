// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.

//! # meedya-composition
//!
//! A model of **several video tracks in one file**: tracks of which one is
//! shown at a time (camera angles, called *alternates*), and tracks shown
//! together, each in its own place on a *canvas* (picture-in-picture, side by
//! side, a grid, called a *composition*).
//!
//! **PROVISIONAL.** The shared specification this follows (MeedyaSuite-specs
//! #17) has not been reviewed. Names, fields and the JSON layout may change;
//! a change of meaning raises [`SCHEMA_VERSION`]. See
//! `docs/plans/issue-161-multiview-plan.md` (issue #161, slice 1).
//!
//! **Unrelated to `meedya_lang::presentation`**, which orders *language menus*
//! and knows nothing about video, position or layers.
//!
//! This crate reads and writes **bytes only**: no files, no media, no
//! rotation, opacity, cropping or timing. Nothing here creates a composition
//! from a file; a raw MP4 track header is kept as evidence
//! ([`Mp4TrackHeader`]) and never interpreted beyond two flag bits.
//!
//! Consumers: the MeedyaSuite apps (later slices add readers and writers).
//!
//! ## Rules
//!
//! 1. Order is list order: the first view is furthest back.
//! 2. Canvas: origin top left, x right, y down, square pixels, exact
//!    fractions ([`Rational`]), never floating point.
//! 3. A track is in at most one alternates group; two views of one "slot"
//!    (a group, or a track outside any group) in one composition are an error.
//! 4. Raw header values are evidence, never corrected.
//! 5. `Archival` and `Unknown` values are records, not instructions.
//! 6. A new optional field keeps the schema version; a new enum word or a
//!    changed meaning raises it.
//! 7. An ordinary MV-HEVC or side-by-side 3D stream is one track.

mod id;
#[cfg(feature = "isobmff")]
pub mod isobmff;
mod json;
mod model;
mod native;
mod rational;
mod validate;

pub use id::{AssetId, CompositionId, GroupId, IdError, TrackId};
pub use json::{
    from_json, from_json_unchecked, to_json, DocumentError, MAX_DOCUMENT_BYTES, SCHEMA_VERSION,
};
pub use model::{
    AlternateGroup, Asset, Canvas, Composition, Fit, Rect, VideoPresentation, VideoTrack, View,
    ViewSource,
};
pub use native::{Mp4TrackHeader, NativeTrackId, Provenance, RawField};
pub use rational::{Rational, RationalError};
pub use validate::{
    ModelError, ModelWarning, Validation, MAX_ALTERNATE_GROUPS, MAX_ASSETS, MAX_CANVAS_SIDE,
    MAX_COMPOSITIONS, MAX_RAW_FIELDS_PER_TRACK, MAX_RAW_TEXT_BYTES, MAX_RECT_NUMBER, MAX_TRACKS,
    MAX_VIEWS_PER_COMPOSITION,
};
