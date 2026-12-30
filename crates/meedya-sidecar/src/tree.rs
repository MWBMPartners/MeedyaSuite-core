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

impl Tree {
    /// The member `name`, when this is an object that has it. It looks
    /// through the members one by one.
    pub fn get(&self, name: &str) -> Option<&Tree> {
        match self {
            Tree::Object(members) => members.iter().find(|(n, _)| n == name).map(|(_, v)| v),
            _ => None,
        }
    }
}
