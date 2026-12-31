// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.

//! The value the scanner returns: a small JSON tree that keeps member order.
//!
//! It differs from `serde_json::Value` in the ways the specification needs:
//! object members stay in the order written, and there is no fraction type.
//! The strings holding asset bytes are not kept at all; [`Tree::Data`] records
//! where they are in the file.

/// Where a run of bytes is, counted from where reading started.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    /// First byte.
    pub start: u64,
    /// How many bytes.
    pub len: u64,
    /// 0 when every byte is ASCII, else a check value of the others and their
    /// places, so that they can be copied unchanged and a change still seen.
    pub non_ascii: u64,
}

/// One JSON value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Tree {
    /// `null`.
    Null,
    /// `true` or `false`.
    Bool(bool),
    /// A whole number. The scanner only returns numbers within
    /// ±(2^53 - 1); a written `-0` is 0.
    Int(i64),
    /// A string, exactly as written (escapes decoded, never normalised).
    Text(String),
    /// An array.
    List(Vec<Tree>),
    /// An object: its members in the order written.
    Object(Vec<(String, Tree)>),
    /// The `data` string of an asset, not held in memory. The span covers the
    /// text between the quotes, as written in the file.
    Data(Span),
}

/// Adds the non-ASCII byte `byte`, `at` bytes into a string, to a check value
/// (FNV-1a, never 0 once a byte is in).
pub(crate) fn mix_non_ascii(check: u64, at: u64, byte: u8) -> u64 {
    let from = if check == 0 {
        0xcbf2_9ce4_8422_2325
    } else {
        check
    };
    let mixed = (from ^ (at << 8 | u64::from(byte))).wrapping_mul(0x0100_0000_01b3);
    mixed.max(1)
}

impl Tree {
    /// The same value for `serde_json` (member order is not kept). `None` for
    /// asset data.
    #[cfg(any(feature = "extended-tags", feature = "presentation"))]
    pub(crate) fn to_plain(&self) -> Option<serde_json::Value> {
        use serde_json::Value;
        Some(match self {
            Tree::Null => Value::Null,
            Tree::Bool(b) => Value::Bool(*b),
            Tree::Int(n) => Value::from(*n),
            Tree::Text(s) => Value::String(s.clone()),
            Tree::List(items) => {
                Value::Array(items.iter().map(Tree::to_plain).collect::<Option<_>>()?)
            }
            Tree::Object(members) => Value::Object(
                members
                    .iter()
                    .map(|(n, v)| Some((n.clone(), v.to_plain()?)))
                    .collect::<Option<_>>()?,
            ),
            Tree::Data(_) => return None,
        })
    }

    /// The member `name`, when this is an object that has it. It looks
    /// through the members one by one.
    pub fn get(&self, name: &str) -> Option<&Tree> {
        match self {
            Tree::Object(members) => members.iter().find(|(n, _)| n == name).map(|(_, v)| v),
            _ => None,
        }
    }
}
