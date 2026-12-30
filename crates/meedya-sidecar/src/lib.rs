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
//! **What exists so far:** only the lowest layer, the strict JSON scanner
//! ([`scan`]), the ordered value it returns ([`Tree`]) and the specification's
//! reason codes ([`Reason`]). Nothing here yet knows what a manifest, an
//! entry or an asset is, checks a `format` or a version, or touches the disk.
//!
//! A sidecar is untrusted input. The scanner is our own, not
//! `serde_json::Value`, because the specification needs duplicate member names
//! refused, member order kept and `1.0` refused rather than read as a number.

pub mod reason;
pub mod scan;
pub mod tree;

pub use reason::Reason;
pub use scan::{scan, ScanError, ScanLimits};
pub use tree::{Span, Tree};
