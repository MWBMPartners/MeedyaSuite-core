// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.

//! # meedya-sidecar (PROVISIONAL)
//!
//! The `.meedyameta` file that sits beside a media file (issue #140;
//! decision D-059).
//!
//! **The format is a draft and unreviewed** (MeedyaSuite-specs #15 and #17).
//! Anything here may change. The crate follows MeedyaMuxer's
//! `docs/specs/meedyameta.md` at commit
//! `243079a55a5323b32f7029f661e66cca9b8bf259`, written from the text only: no
//! code is copied from that project.
//!
//! **What exists so far:** the strict JSON scanner ([`scan`]), reading a
//! [`Manifest`] with its version rules and structural checks, and checking one
//! asset at a time ([`Manifest::read_asset`]), identifying a media file
//! ([`MediaIdentity`]) and choosing its entry ([`Manifest::match_entry`]),
//! changing that entry and writing the result to any writer
//! ([`Manifest::write_to`]). Without the feature `files` nothing here touches
//! the disk: the caller opens the files. With it, `files` loads, saves and
//! checks a sidecar through `meedya_metadata::companion`.
//!
//! A sidecar is untrusted input. The scanner is our own, not
//! `serde_json::Value`, because the specification needs duplicate member names
//! refused, member order kept and `1.0` refused rather than read as a number.

pub mod asset;
mod check;
#[cfg(feature = "presentation")]
pub mod compare;
pub mod edit;
#[cfg(feature = "extended-tags")]
pub mod extended_tags;
#[cfg(feature = "files")]
pub mod files;
pub mod identity;
pub mod manifest;
pub mod matching;
mod picture;
#[cfg(feature = "presentation")]
pub mod presentation;
pub mod reason;
pub mod scan;
pub mod tree;
pub mod write;

pub use asset::{Asset, AssetError, ReadLimits};
pub use edit::{asset_key, EditError, ExtensionKey, NewAsset, NewEntry};
pub use identity::{fingerprint_ht4m, sidecar_name_for, Fingerprint, MediaIdentity, HT4M};
pub use manifest::{EntryRef, FileFault, Generator, Manifest, ReadState, Stamp, Timestamp};
pub use matching::{Difference, EntryId, Match, MatchReport, SameFile};
pub use reason::Reason;
pub use scan::{scan, ScanError, ScanLimits};
pub use tree::{Span, Tree};
pub use write::{WriteError, WriteLimits};
