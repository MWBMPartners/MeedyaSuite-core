// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.

//! Carrying the old `.meedya.json` into a sidecar entry (feature
//! `extended-tags`; issue #140, plan step 9; decision D-062).
//!
//! **Provisional:** the extension's name and shape are not agreed.
//!
//! The tags go into the entry extension [`EXTENDED_TAGS_KEY`] of an entry that
//! already describes the media file. The sidecar format has no fractions, so
//! each one is written as the shortest text that reads back to the same
//! number. The old file is never changed or deleted.

use meedya_tags_extended::{EnergyValue, ExtendedTags, OldFile};
use serde_json::Value;

use crate::asset::hex;
use crate::edit::{EditError, ExtensionKey};
use crate::manifest::{Manifest, Stamp};
use crate::matching::SameFile;
use crate::tree::Tree;

/// The extension that holds the carried tags.
pub const EXTENDED_TAGS_KEY: &str = "com.meedyasuite.extended-tags";

/// The version of that section.
const VERSION: i64 = 1;

/// Why nothing was carried or read. The manifest is as it was.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum ExtendedTagsError {
    /// A number that is not finite.
    #[error("{field} is not a finite number, so it cannot be kept")]
    NotFinite {
        /// Which.
        field: String,
    },
    /// A fraction in a field this code does not know to be one.
    #[error("a number that is not whole cannot be kept")]
    Fraction,
    /// The entry already holds tags from somewhere else.
    #[error("the entry already holds other extended tags, which are kept")]
    AlreadyHoldsOther,
    /// The section is of a newer version.
    #[error("the extended tags are of a newer version and were not read")]
    Newer,
    /// The section is not as this code writes it.
    #[error("the extended tags are not understood: {0}")]
    Malformed(String),
    /// The entry could not be changed.
    #[error(transparent)]
    Edit(#[from] EditError),
}

impl ExtendedTagsError {
    /// A fixed short name for each kind.
    pub fn code(&self) -> &'static str {
        match self {
            Self::NotFinite { .. } => "not-finite",
            Self::Fraction => "fraction",
            Self::AlreadyHoldsOther => "already-holds-other",
            Self::Newer => "newer-version",
            Self::Malformed(_) => "malformed",
            Self::Edit(_) => "edit-refused",
        }
    }
}

/// What [`carry_extended_tags`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Carried {
    /// The entry was changed; the manifest needs saving.
    Added,
    /// This old file was carried before; nothing was changed.
    Already,
}

/// Puts the tags of `old` into the matched entry.
///
/// Running it again for the same old file changes nothing, even if the carried
/// tags were edited since. An entry holding tags from any other source is left
/// as it is ([`ExtendedTagsError::AlreadyHoldsOther`]).
pub fn carry_extended_tags(
    manifest: &mut Manifest,
    at: &SameFile,
    old: &OldFile,
    stamp: &Stamp,
) -> Result<Carried, ExtendedTagsError> {
    let digest = hex(&old.sha256);
    if let Some(held) = manifest.matched_extension(at, EXTENDED_TAGS_KEY)? {
        return match held.get("carriedFrom").and_then(|c| c.get("sha256")) {
            Some(Tree::Text(held)) if *held == digest => Ok(Carried::Already),
            _ => Err(ExtendedTagsError::AlreadyHoldsOther),
        };
    }
    let text = |s: &str| Tree::Text(s.to_owned());
    let value = Tree::Object(vec![
        ("version".into(), Tree::Int(VERSION)),
        ("draft".into(), Tree::Bool(true)),
        (
            "carriedFrom".into(),
            Tree::Object(vec![
                ("fileName".into(), text(&old.file_name)),
                ("sha256".into(), text(&digest)),
            ]),
        ),
        ("tags".into(), to_tree(&old.sidecar.extended_tags)?),
    ]);
    let key = ExtensionKey::new(EXTENDED_TAGS_KEY)?;
    manifest.set_entry_extension(at, &key, value, stamp)?;
    Ok(Carried::Added)
}

/// The carried tags of the matched entry. `Ok(None)`: it has none.
pub fn read_extended_tags(
    manifest: &Manifest,
    at: &SameFile,
) -> Result<Option<ExtendedTags>, ExtendedTagsError> {
    let Some(held) = manifest.matched_extension(at, EXTENDED_TAGS_KEY)? else {
        return Ok(None);
    };
    match held.get("version") {
        Some(Tree::Int(VERSION)) => {}
        Some(Tree::Int(n)) if *n > VERSION => return Err(ExtendedTagsError::Newer),
        _ => return Err(malformed("no version")),
    }
    let tags = held.get("tags").ok_or_else(|| malformed("no tags"))?;
    from_tree(tags).map(Some)
}

fn malformed(why: impl Into<String>) -> ExtendedTagsError {
    ExtendedTagsError::Malformed(why.into())
}

/// Puts `value` where a fraction belongs.
fn set(tags: &mut Value, pointer: &str, value: Value) -> Result<(), ExtendedTagsError> {
    match tags.pointer_mut(pointer) {
        Some(slot) => {
            *slot = value;
            Ok(())
        }
        None => Err(malformed(format!("nothing at {pointer}"))),
    }
}

/// The name of an energy value that is a fraction, and the number.
fn energy_fraction(energy: Option<EnergyValue>) -> Option<(&'static str, f32)> {
    match energy? {
        EnergyValue::Serato(f) => Some(("Serato", f)),
        EnergyValue::Spotify(f) => Some(("Spotify", f)),
        EnergyValue::Unknown(f) => Some(("Unknown", f)),
        EnergyValue::Mik(_)
        | EnergyValue::Rekordbox(_)
        | EnergyValue::Beatport(_)
        | EnergyValue::Normalised(_) => None,
    }
}

fn to_tree(tags: &ExtendedTags) -> Result<Tree, ExtendedTagsError> {
    let finite = |finite: bool, field: String| {
        if finite {
            Ok(())
        } else {
            Err(ExtendedTagsError::NotFinite { field })
        }
    };
    let mut value = serde_json::to_value(tags).map_err(|e| malformed(e.to_string()))?;
    if let Some(bpm) = tags.bpm {
        finite(bpm.is_finite(), "bpm".into())?;
        set(&mut value, "/bpm", Value::String(bpm.to_string()))?;
    }
    let markers = tags.beat_grid.iter().flat_map(|g| &g.markers);
    for (i, marker) in markers.enumerate() {
        let field = format!("beat_grid.markers[{i}].bpm");
        finite(marker.bpm.is_finite(), field)?;
        let at = format!("/beat_grid/markers/{i}/bpm");
        set(&mut value, &at, Value::String(marker.bpm.to_string()))?;
    }
    if let Some((name, number)) = energy_fraction(tags.energy) {
        finite(number.is_finite(), format!("energy.{name}"))?;
        let at = format!("/energy/{name}");
        set(&mut value, &at, Value::String(number.to_string()))?;
    }
    convert(value)
}

fn convert(value: Value) -> Result<Tree, ExtendedTagsError> {
    Ok(match value {
        Value::Null => Tree::Null,
        Value::Bool(b) => Tree::Bool(b),
        // Too large for the format is refused when the entry is changed.
        Value::Number(n) => match (n.as_i64(), n.is_u64()) {
            (Some(i), _) => Tree::Int(i),
            (None, true) => Tree::Int(i64::MAX),
            (None, false) => return Err(ExtendedTagsError::Fraction),
        },
        Value::String(s) => Tree::Text(s),
        Value::Array(items) => {
            Tree::List(items.into_iter().map(convert).collect::<Result<_, _>>()?)
        }
        Value::Object(members) => Tree::Object(
            members
                .into_iter()
                .map(|(n, v)| Ok((n, convert(v)?)))
                .collect::<Result<_, ExtendedTagsError>>()?,
        ),
    })
}

/// Takes the number at `pointer` out, written as text or as a number, leaving
/// 0, and returns it. NaN and the infinities are refused.
fn number<T: std::str::FromStr + Copy + Into<f64>>(
    value: &mut Value,
    pointer: &str,
) -> Result<Option<T>, ExtendedTagsError> {
    let text = match value.pointer(pointer) {
        None | Some(Value::Null) => return Ok(None),
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        // Anything else is refused when the tags are read.
        Some(_) => return Ok(None),
    };
    let number: T = text
        .parse()
        .map_err(|_| malformed(format!("{pointer} is not a number")))?;
    if !number.into().is_finite() {
        let field = pointer.to_owned();
        return Err(ExtendedTagsError::NotFinite { field });
    }
    set(value, pointer, Value::from(0))?;
    Ok(Some(number))
}

fn from_tree(tree: &Tree) -> Result<ExtendedTags, ExtendedTagsError> {
    let mut value = tree.to_plain().ok_or_else(|| malformed("asset data"))?;
    let bpm: Option<f64> = number(&mut value, "/bpm")?;
    let count = value
        .pointer("/beat_grid/markers")
        .and_then(Value::as_array)
        .map_or(0, Vec::len);
    let mut beats = Vec::with_capacity(count);
    for i in 0..count {
        let at = format!("/beat_grid/markers/{i}/bpm");
        let beat: Option<f64> = number(&mut value, &at)?;
        beats.push(beat.ok_or_else(|| malformed(format!("{at} is missing")))?);
    }
    let serato: Option<f32> = number(&mut value, "/energy/Serato")?;
    let spotify: Option<f32> = number(&mut value, "/energy/Spotify")?;
    let unknown: Option<f32> = number(&mut value, "/energy/Unknown")?;
    let mut tags: ExtendedTags =
        serde_json::from_value(value).map_err(|e| malformed(e.to_string()))?;
    tags.bpm = bpm;
    if let Some(grid) = &mut tags.beat_grid {
        for (marker, bpm) in grid.markers.iter_mut().zip(beats) {
            marker.bpm = bpm;
        }
    }
    if let Some(f) = serato {
        tags.energy = Some(EnergyValue::Serato(f));
    }
    if let Some(f) = spotify {
        tags.energy = Some(EnergyValue::Spotify(f));
    }
    if let Some(f) = unknown {
        tags.energy = Some(EnergyValue::Unknown(f));
    }
    Ok(tags)
}
