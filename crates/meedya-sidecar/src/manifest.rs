// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.

//! A manifest in memory: reading it, its state and its entries.
//!
//! The whole parsed tree is kept, unknown members and their order included, so
//! that writing back loses nothing (draft specification section 13). Asset
//! bytes are not held; only where they are in the file.

use std::collections::{HashMap, HashSet};
use std::io::{self, Read, Seek, SeekFrom};
#[cfg(feature = "files")]
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::OnceLock;

use crate::asset::ReadLimits;
use crate::check;
use crate::reason::Reason;
use crate::scan::{scan, ScanError};
use crate::tree::Tree;

/// The schema version this code writes for a new file.
pub(crate) const SCHEMA_VERSION: &str = "1.0";

/// The app that last wrote a file or an entry. Never a path, user, computer or
/// account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Generator {
    /// The app's name, 1 to 128 characters.
    pub app: String,
    /// Its version.
    pub version: Option<String>,
    /// Its build number.
    pub build: Option<u64>,
}

/// A time of day in UTC, `2026-12-07T15:00:00Z`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Timestamp(String);

impl Timestamp {
    /// `None` unless `text` has exactly that form.
    pub fn parse(text: &str) -> Option<Self> {
        check::is_timestamp(text).then(|| Self(text.to_owned()))
    }

    /// The text.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Who is writing, and when.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stamp {
    /// The app.
    pub generator: Generator,
    /// The time.
    pub written: Timestamp,
}

impl Stamp {
    pub(crate) fn members(&self) -> [(String, Tree); 2] {
        let mut generator = vec![("app".into(), Tree::Text(self.generator.app.clone()))];
        if let Some(v) = &self.generator.version {
            generator.push(("version".into(), Tree::Text(v.clone())));
        }
        if let Some(b) = self.generator.build {
            // A build past the format's integers is refused when written.
            generator.push((
                "build".into(),
                Tree::Int(i64::try_from(b).unwrap_or(i64::MAX)),
            ));
        }
        [
            ("generator".into(), Tree::Object(generator)),
            ("written".into(), Tree::Text(self.written.0.clone())),
        ]
    }
}

/// Whether a manifest may be changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadState {
    /// Read and usable; a writer may update it.
    Usable,
    /// For display only: never written, replaced or deleted. Only the
    /// generator and the file names may be used.
    ReadOnly(Reason),
}

/// Why nothing from a file can be used.
#[derive(Debug, thiserror::Error)]
pub enum FileFault {
    /// The file broke a rule. Nothing was changed.
    #[error("the .meedyameta file was refused: {0}. Nothing was changed.")]
    Refused(Reason),
    /// It could not be read. Nothing was changed.
    #[error("the .meedyameta file could not be read: {0}. Nothing was changed.")]
    Io(#[from] io::Error),
}

impl FileFault {
    /// The reason code, when the content was at fault.
    pub fn reason(&self) -> Option<Reason> {
        match self {
            FileFault::Refused(r) => Some(*r),
            FileFault::Io(_) => None,
        }
    }
}

/// A `.meedyameta` file in memory.
#[derive(Debug, Clone)]
pub struct Manifest {
    pub(crate) root: Vec<(String, Tree)>,
    pub(crate) state: ReadState,
    /// Length of the file read, 0 for a new manifest.
    pub(crate) source_len: u64,
    /// Where each asset is in the `assets` object.
    pub(crate) asset_index: HashMap<String, usize>,
    pub(crate) limits: ReadLimits,
    /// Worked out when a GIF or TIFF is first asked for.
    pub(crate) refused_pictures: OnceLock<HashSet<String>>,
    pub(crate) write_limits: crate::write::WriteLimits,
    /// Tells one reading (or making) from another; a clone keeps it. `files`
    /// uses it to see that an edit did not put another manifest in place.
    #[cfg(feature = "files")]
    pub(crate) origin: u64,
}

#[cfg(feature = "files")]
fn next_origin() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// One entry of a manifest.
#[derive(Debug, Clone, Copy)]
pub struct EntryRef<'a> {
    pub(crate) tree: &'a Tree,
}

impl<'a> EntryRef<'a> {
    /// `entryId`.
    pub fn id(&self) -> Option<&'a str> {
        text_of(self.tree.get("entryId"))
    }

    /// `media.fileName`.
    pub fn file_name(&self) -> Option<&'a str> {
        text_of(self.tree.get("media").and_then(|m| m.get("fileName")))
    }

    /// The whole entry, unknown members included.
    pub fn tree(&self) -> &'a Tree {
        self.tree
    }
}

pub(crate) fn text_of(value: Option<&Tree>) -> Option<&str> {
    match value {
        Some(Tree::Text(s)) => Some(s),
        _ => None,
    }
}

/// The value of member `name`.
pub(crate) fn member<'a>(members: &'a [(String, Tree)], name: &str) -> Option<&'a Tree> {
    members.iter().find(|(n, _)| n == name).map(|(_, v)| v)
}

pub(crate) fn index_assets(root: &[(String, Tree)]) -> HashMap<String, usize> {
    match member(root, "assets") {
        Some(Tree::Object(assets)) => assets
            .iter()
            .enumerate()
            .map(|(i, (key, _))| (key.clone(), i))
            .collect(),
        _ => HashMap::new(),
    }
}

/// `format`, then `schemaVersion`, then `mustUnderstand` (sections 5.1 to 5.3).
fn state_of(root: &[(String, Tree)]) -> Result<ReadState, Reason> {
    if text_of(member(root, "format")) != Some("meedyameta") {
        return Err(Reason::NotMeedyameta);
    }
    let version = text_of(member(root, "schemaVersion")).ok_or(Reason::SchemaViolation)?;
    let number = |p: &str, zero: bool| {
        (1..=4).contains(&p.len())
            && p.bytes().all(|b| b.is_ascii_digit())
            && (!p.starts_with('0') || (zero && p.len() == 1))
    };
    let major = match version.split_once('.') {
        Some((major, minor)) if number(major, false) && number(minor, true) => major,
        _ => return Err(Reason::SchemaViolation),
    };
    if major != "1" {
        return Ok(ReadState::ReadOnly(Reason::NewerMajor));
    }
    match member(root, "mustUnderstand") {
        None => Ok(ReadState::Usable),
        Some(Tree::List(names)) if names.len() <= 64 => {
            for name in names {
                check::text(name, 1, 256)?;
            }
            // Version 1.0 defines no names, so every one is unknown.
            Ok(if names.is_empty() {
                ReadState::Usable
            } else {
                ReadState::ReadOnly(Reason::MustUnderstand)
            })
        }
        Some(_) => Err(Reason::SchemaViolation),
    }
}

impl Manifest {
    /// Reads a manifest from a file or anything like one, from its start. A
    /// file over the limit is refused from its length, before any byte of it
    /// is read.
    pub fn read<R: Read + Seek>(mut r: R, limits: &ReadLimits) -> Result<Manifest, FileFault> {
        let len = r.seek(SeekFrom::End(0))?;
        if len > limits.scan().max_file_bytes() {
            return Err(FileFault::Refused(Reason::TooLarge));
        }
        r.seek(SeekFrom::Start(0))?;
        let tree = scan(r, limits.scan()).map_err(|e| match e {
            ScanError::Refused { reason, .. } => FileFault::Refused(reason),
            ScanError::Io(e) => FileFault::Io(e),
        })?;
        let Tree::Object(root) = tree else {
            return Err(FileFault::Refused(Reason::NotMeedyameta));
        };
        let state = state_of(&root).map_err(FileFault::Refused)?;
        if state == ReadState::Usable {
            check::manifest(&root).map_err(FileFault::Refused)?;
        }
        Ok(Manifest {
            asset_index: index_assets(&root),
            root,
            state,
            source_len: len,
            limits: *limits,
            refused_pictures: OnceLock::new(),
            write_limits: Default::default(),
            #[cfg(feature = "files")]
            origin: next_origin(),
        })
    }

    /// An empty manifest. It can be written only once it has an entry.
    pub fn new(generator: Generator, written: Timestamp) -> Manifest {
        let mut root = vec![
            ("format".into(), Tree::Text("meedyameta".into())),
            ("schemaVersion".into(), Tree::Text(SCHEMA_VERSION.into())),
        ];
        root.extend(Stamp { generator, written }.members());
        root.push(("entries".into(), Tree::List(Vec::new())));
        Manifest {
            root,
            state: ReadState::Usable,
            asset_index: HashMap::new(),
            source_len: 0,
            limits: ReadLimits::default(),
            refused_pictures: OnceLock::new(),
            write_limits: Default::default(),
            #[cfg(feature = "files")]
            origin: next_origin(),
        }
    }

    /// Whether it may be changed.
    pub fn state(&self) -> ReadState {
        self.state
    }

    /// `schemaVersion` as written.
    pub fn schema_version(&self) -> &str {
        text_of(member(&self.root, "schemaVersion")).unwrap_or_default()
    }

    /// The app that last wrote the file, as far as it says so. Usable in
    /// either state.
    pub fn generator(&self) -> Option<Generator> {
        let g = member(&self.root, "generator")?;
        Some(Generator {
            app: text_of(g.get("app"))?.to_owned(),
            version: text_of(g.get("version")).map(str::to_owned),
            build: match g.get("build") {
                Some(Tree::Int(b)) => u64::try_from(*b).ok(),
                _ => None,
            },
        })
    }

    /// The entries, in the order written. In a read-only manifest only
    /// [`EntryRef::file_name`] is meant to be used.
    pub fn entries(&self) -> impl Iterator<Item = EntryRef<'_>> {
        let list = match member(&self.root, "entries") {
            Some(Tree::List(items)) => items.as_slice(),
            _ => &[],
        };
        list.iter().map(|tree| EntryRef { tree })
    }
}
