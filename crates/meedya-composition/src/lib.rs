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
//! opacity or cropping. Timing is exact seconds (see the `time` types):
//! where each track's media plays on a shared clock ([`TimeMap`]) and when a
//! view is shown ([`TimeRange`]), at normal speed only; no decoding, no frame
//! or packet times, no sound *data*, no change of speed. A view may be turned a right angle and
//! mirrored ([`Rotation`], `View::mirrored`); no other angle exists. A raw MP4
//! track header is kept as evidence ([`Mp4TrackHeader`]); the model itself
//! never interprets it beyond two flag bits. With feature `isobmff`, module
//! `mp4_translate` works out a layout from a header's matrix (and the way
//! back), by exact whole-number arithmetic; it never claims
//! "picture-in-picture", because a position does not prove it.
//!
//! Sound, subtitle and other tracks sit beside the pictures as *companion
//! tracks* ([`CompanionTrack`]), with stated labels (language, roles, title,
//! default: [`TrackLabels`]) and stated [`Link`]s that say which of them goes
//! with which picture or stands in for which track. A link is never worked
//! out from order, numbers, names, titles or matching languages; a missing
//! label or link means "not stated", which is not "none". Languages go
//! through `meedya_lang` (re-exported: [`LanguageTag`], [`Role`], [`TagKind`],
//! [`TagNote`]); `meedya-composition` depends on it, and it on no crate of
//! ours (slice 5, issue #167; decision D-055).
//!
//! With feature `output-plan` (slice 7, issue #169; decision D-057), three
//! modules plan an output **without touching a file**: `capability` (what each
//! container can hold, as data, with where each entry comes from; nothing is
//! authored and no player was measured), `source_facts` (what the source file
//! said, for MP4/MOV and Matroska/WebM) and `output_plan` (`plan_output`:
//! every item of the document and facts is kept, translated, kept as a record
//! or dropped with a stated loss; a plan with a loss nobody allowed is
//! *blocked*, and the blocked plan is the report; `validate_plan` checks the
//! accounting). Decision D-058 (fixes after an independent review): the
//! reader works the first and last picture start out of `stts`/`ctts`, facts the
//! reader could not carry into the document are `not_read` items, and
//! `validate_plan` refuses seven more kinds of plan that cannot be true.
//!
//! With feature `mp4-write` (issue #171; decision D-066), `mp4_write` works out
//! which fixed-size header bytes of an MP4/MOV file must change to store a
//! plan. It is calculation only. With feature `mp4-save`, `mp4_save` stores
//! the result through the shared safe save (`meedya-metadata`): before the
//! changed copy replaces the file, it is compared with the same copy as it was
//! before the change (the same outside the planned bytes), and the layout this
//! crate reads back from it is compared with the one asked for.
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
//! 8. Links and labels are stated, never inferred; the sound, subtitle and
//!    other tracks are in their own list, not among the video tracks.

#[cfg(feature = "output-plan")]
pub mod capability;
mod id;
#[cfg(feature = "isobmff")]
pub mod isobmff;
mod json;
mod labels;
mod links;
#[cfg(feature = "matroska")]
pub mod matroska;
#[cfg(feature = "matroska")]
pub mod mkv_translate;
mod model;
#[cfg(feature = "isobmff")]
pub mod mp4_links;
#[cfg(feature = "mp4-save")]
pub mod mp4_save;
#[cfg(feature = "isobmff")]
pub mod mp4_timing;
#[cfg(feature = "isobmff")]
pub mod mp4_translate;
#[cfg(feature = "mp4-write")]
pub mod mp4_write;
mod native;
#[cfg(feature = "output-plan")]
pub mod output_plan;
#[cfg(feature = "output-plan")]
mod output_rules;
mod rational;
mod rebind;
#[cfg(feature = "output-plan")]
pub mod source_facts;
mod time;
mod validate;

pub use id::{AssetId, CompositionId, GroupId, IdError, TrackId, ViewId};
pub use json::{
    from_json, from_json_unchecked, to_json, unstorable, DocumentError, Unstorable,
    MAX_DOCUMENT_BYTES, MAX_STORED_DEPTH, SCHEMA_VERSION,
};
pub use labels::{
    read_language, CompanionKind, CompanionTrack, LabelledTrack, Stated, TrackLabels,
};
pub use links::{Link, LinkKind, LinkScope, LinkTarget, ViewLink};
pub use meedya_lang::{LanguageTag, Role, TagKind, TagNote};
pub use model::{
    AlternateGroup, Asset, Canvas, Composition, Fit, Rect, Rotation, VideoPresentation, VideoTrack,
    View, ViewSource,
};
pub use native::{Mp4TrackHeader, NativeTrackId, Provenance, RawField};
pub use rational::{Rational, RationalError};
pub use rebind::{rebind, NewTrackId, RebindError, TrackKind};
pub use time::{
    common_extent, union_extent, visible_ranges, TimeError, TimeMap, TimeRange, TimeSegment,
};
pub use validate::{
    ModelError, ModelWarning, Validation, MAX_ALTERNATE_GROUPS, MAX_ASSETS, MAX_CANVAS_SIDE,
    MAX_COMPANION_GROUPS, MAX_COMPANION_TRACKS, MAX_COMPOSITIONS, MAX_EVIDENCE_FIELDS,
    MAX_LANGUAGE_BYTES, MAX_LINKS, MAX_RAW_FIELDS_PER_TRACK, MAX_RAW_TEXT_BYTES, MAX_RECT_NUMBER,
    MAX_ROLES_PER_TRACK, MAX_SHOWN_RANGES_PER_VIEW, MAX_TIME_SECONDS, MAX_TIME_SEGMENTS_PER_TRACK,
    MAX_TITLE_BYTES, MAX_TRACKS, MAX_VIEWS_PER_COMPOSITION,
};
