// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.

//! Changing a manifest in memory (draft specification sections 6.4, 13 and
//! 17.3).
//!
//! Only the entry of the media file in hand is touched, and editing one needs
//! a [`SameFile`], which only a real match gives. Every change is made on a
//! copy and checked; when it fails, the manifest is as it was.

use std::collections::HashSet;

use crate::asset::{check_bytes, hex, references, Class, ReadLimits};
use crate::check;
use crate::identity::MediaIdentity;
use crate::manifest::{index_assets, member, text_of, Manifest, ReadState, Stamp};
use crate::matching::{is_same_file, EntryId, SameFile};
use crate::reason::Reason;
use crate::tree::Tree;
use crate::write::WriteLimits;

type Members = Vec<(String, Tree)>;

const MAX_ENTRIES: usize = 64;
/// Nesting an app's own value may have; the file's limit is checked again when
/// written.
const MAX_DEPTH: usize = 64;

const ENTRY: &[&str] = &[
    "entryId",
    "media",
    "generator",
    "written",
    "tags",
    "editions",
    "pictures",
    "attachments",
    "losses",
    "omitted",
    "extensions",
];
const MEDIA: &[&str] = &[
    "fileName",
    "container",
    "sizeBytes",
    "durationNs",
    "fingerprint",
    "sha256",
    "segmentUid",
    "contentDigest",
    "streams",
];
const TAG: &[&str] = &["scope", "name", "standard", "values", "source", "inMedia"];
const SCOPE: &[&str] = &[
    "kind",
    "streamIndex",
    "trackUid",
    "editionUid",
    "chapter",
    "asset",
];
const EDITION: &[&str] = &[
    "uid", "default", "hidden", "ordered", "names", "chapters", "raw", "extra", "inMedia",
];
const CHAPTER: &[&str] = &[
    "uid",
    "start",
    "end",
    "hidden",
    "enabled",
    "skipType",
    "names",
    "segmentUid",
    "segmentEditionUid",
    "extra",
    "children",
];
const PICTURE: &[&str] = &[
    "role",
    "asset",
    "variant",
    "still",
    "chapter",
    "id3Type",
    "grid",
    "origin",
    "description",
    "inMedia",
];
const ATTACHMENT: &[&str] = &[
    "role",
    "asset",
    "name",
    "kind",
    "origin",
    "description",
    "inMedia",
];

/// Why a change was not made.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum EditError {
    /// The manifest is for display only.
    #[error("the .meedyameta file is read-only: {0}")]
    ReadOnly(Reason),
    /// The matched entry is no longer as it was; match again.
    #[error("the matched entry is not there as it was")]
    NoSuchEntry,
    /// Several entries share the matched entry's ID.
    #[error("more than one entry has this ID")]
    AmbiguousEntry,
    /// Another entry already describes this media file.
    #[error("another entry already describes this media file")]
    AlreadyDescribed,
    /// A 65th entry would be needed.
    #[error("the file already holds 64 entries")]
    TooManyEntries,
    /// A record names an asset that is neither held nor supplied.
    #[error("no asset {0} is held or supplied")]
    MissingAsset(String),
    /// The asset is held in the reserved external form, which is not changed.
    #[error("asset {0} is held outside the file and is left alone")]
    AssetHeldExternally(String),
    /// A reader would refuse this item.
    #[error("the item cannot be stored: {0}")]
    ItemRefused(Reason),
    /// Larger than the writing settings allow; list it in `omitted`.
    #[error("asset {key} is {bytes} bytes, more than the setting of {limit}")]
    OverSetting {
        /// Which.
        key: String,
        /// Its size.
        bytes: u64,
        /// The setting.
        limit: u64,
    },
    /// What was supplied would make a file a reader refuses.
    #[error("the change would make an invalid file: {0}")]
    Invalid(Reason),
    /// The entry holds a newer version of this extension, which is kept.
    #[error("a newer version of the extension {0} is kept")]
    NewerExtension(String),
    /// Not a reverse-domain key.
    #[error("not an extension key")]
    BadExtensionKey,
    /// No random entry ID could be made.
    #[error("no random entry ID could be made")]
    NoRandom,
}

/// A reverse-domain extension key, such as `com.meedyasuite.dl`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtensionKey(String);

impl ExtensionKey {
    /// Checks the form.
    pub fn new(key: impl Into<String>) -> Result<Self, EditError> {
        let key = key.into();
        if check::is_extension_key(&key) {
            Ok(Self(key))
        } else {
            Err(EditError::BadExtensionKey)
        }
    }

    /// The text.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// The key under which bytes are stored: `sha256:` and their digest.
pub fn asset_key(bytes: &[u8]) -> String {
    use sha2::Digest;
    format!("sha256:{}", hex(&sha2::Sha256::digest(bytes)))
}

/// Bytes to store with an entry. Records name them by [`asset_key`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewAsset {
    /// The media type, which the first bytes must agree with.
    pub media_type: String,
    /// The bytes.
    pub bytes: Vec<u8>,
}

/// A whole entry, as the app knows the media file. An entry is always a full
/// copy (section 17.1): this library cannot gather one itself. `omitted` and
/// `losses` must be given, if only as empty lists.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewEntry {
    /// The media file.
    pub media: MediaIdentity,
    /// Who is writing, and when.
    pub stamp: Stamp,
    /// Tag records.
    pub tags: Vec<Tree>,
    /// Chapter sets.
    pub editions: Vec<Tree>,
    /// Picture records.
    pub pictures: Vec<Tree>,
    /// Attachment records.
    pub attachments: Vec<Tree>,
    /// What the media file itself does not hold.
    pub losses: Vec<Tree>,
    /// What could not be kept.
    pub omitted: Vec<Tree>,
    /// This app's own data.
    pub extensions: Vec<(ExtensionKey, Tree)>,
    /// Bytes the records name and the file may not hold yet.
    pub assets: Vec<NewAsset>,
}

impl NewEntry {
    /// An entry with no records yet.
    pub fn new(media: MediaIdentity, stamp: Stamp, losses: Vec<Tree>, omitted: Vec<Tree>) -> Self {
        Self {
            media,
            stamp,
            losses,
            omitted,
            tags: Vec::new(),
            editions: Vec::new(),
            pictures: Vec::new(),
            attachments: Vec::new(),
            extensions: Vec::new(),
            assets: Vec::new(),
        }
    }

    /// The entry as written, under `id`.
    fn members(&self, id: &str) -> Result<Members, EditError> {
        let mut m: Members = vec![
            ("entryId".into(), Tree::Text(id.to_owned())),
            ("media".into(), self.media.to_tree()),
        ];
        m.extend(self.stamp.members());
        for (name, list) in [
            ("tags", &self.tags),
            ("editions", &self.editions),
            ("pictures", &self.pictures),
            ("attachments", &self.attachments),
            ("losses", &self.losses),
            ("omitted", &self.omitted),
        ] {
            if !list.is_empty() {
                m.push((name.into(), Tree::List(list.clone())));
            }
        }
        if !self.extensions.is_empty() {
            let extensions = self
                .extensions
                .iter()
                .map(|(k, v)| (k.0.clone(), v.clone()))
                .collect();
            m.push(("extensions".into(), Tree::Object(extensions)));
        }
        m.iter().try_for_each(|(_, v)| supplied(v, 3))?;
        Ok(m)
    }
}

/// Refuses in an app's value what the tree must never hold.
fn supplied(value: &Tree, depth: usize) -> Result<(), EditError> {
    let bad = |r| Err(EditError::Invalid(r));
    if depth > MAX_DEPTH {
        return bad(Reason::TooDeep);
    }
    match value {
        // A place in some file, which means nothing here.
        Tree::Data(_) => bad(Reason::SchemaViolation),
        Tree::Int(n) if n.unsigned_abs() > (1 << 53) - 1 => bad(Reason::IntegerTooLarge),
        Tree::List(items) => items.iter().try_for_each(|v| supplied(v, depth + 1)),
        Tree::Object(members) => {
            let mut names = HashSet::new();
            members.iter().try_for_each(|(n, v)| {
                if !names.insert(n) {
                    return bad(Reason::DuplicateKey);
                }
                supplied(v, depth + 1)
            })
        }
        _ => Ok(()),
    }
}

/// `new`, with the members of `old` it does not own: the order of `old` is
/// kept, a `known` member absent from `new` is gone, and unknown ones stay.
fn carry(old: &[(String, Tree)], new: Members, known: &[&str]) -> Members {
    let mut new: Vec<Option<(String, Tree)>> = new.into_iter().map(Some).collect();
    let mut out = Members::new();
    for (name, value) in old {
        let replaced = new
            .iter_mut()
            .find(|m| m.as_ref().is_some_and(|(n, _)| n == name))
            .and_then(Option::take);
        match replaced {
            Some(member) => out.push(member),
            None if !known.contains(&name.as_str()) => out.push((name.clone(), value.clone())),
            None => {}
        }
    }
    out.extend(new.into_iter().flatten());
    out
}

fn take(members: &mut Members, name: &str) -> Option<Tree> {
    let at = members.iter().position(|(n, _)| n == name)?;
    Some(std::mem::replace(&mut members[at].1, Tree::Null))
}

fn put(members: &mut Members, name: &str, value: Tree) {
    match members.iter_mut().find(|(n, _)| n == name) {
        Some(slot) => slot.1 = value,
        None => members.push((name.to_owned(), value)),
    }
}

/// What identifies a record across a rewrite (section 13.3). `at` is its place
/// in the list.
fn record_key(list: &str, record: &Tree, at: usize) -> String {
    let part = |name: &str| format!("{:?}", record.get(name));
    match list {
        "tags" => {
            let scope = SCOPE
                .iter()
                .map(|n| format!("{:?}", record.get("scope").and_then(|s| s.get(n))))
                .collect::<String>();
            format!("{scope}{}{}", part("name"), part("standard"))
        }
        "editions" | "chapters" | "children" => match record.get("uid") {
            Some(Tree::Text(uid)) => format!("u{uid}"),
            _ => format!("i{at}"),
        },
        "pictures" => format!(
            "{}{}{}{}",
            part("role"),
            part("variant"),
            part("chapter"),
            part("asset")
        ),
        _ => format!("{}{}", part("role"), part("asset")),
    }
}

/// The new records of `list`, each with the unknown members of the old record
/// of the same key. Chapters are followed down.
fn carry_list(list: &str, old: Option<&Tree>, new: Tree) -> Tree {
    let (Some(Tree::List(old)), Tree::List(new)) = (old, &new) else {
        return new;
    };
    let known = match list {
        "tags" => TAG,
        "editions" => EDITION,
        "pictures" => PICTURE,
        "attachments" => ATTACHMENT,
        "chapters" | "children" => CHAPTER,
        _ => return Tree::List(new.clone()),
    };
    // By key, each old record used once, in order.
    let mut by_key = std::collections::HashMap::<String, std::collections::VecDeque<&Tree>>::new();
    for (at, record) in old.iter().enumerate() {
        by_key
            .entry(record_key(list, record, at))
            .or_default()
            .push_back(record);
    }
    let records = new.iter().enumerate().map(|(at, record)| {
        let found = by_key
            .get_mut(&record_key(list, record, at))
            .and_then(std::collections::VecDeque::pop_front);
        let (Some(Tree::Object(was)), Tree::Object(now)) = (found, record) else {
            return record.clone();
        };
        let mut now = now.clone();
        for below in ["chapters", "children"] {
            if let Some(v) = take(&mut now, below) {
                put(&mut now, below, carry_list(below, member(was, below), v));
            }
        }
        if let (Some(was_scope), Some(Tree::Object(scope))) =
            (member(was, "scope"), take(&mut now, "scope"))
        {
            let scope = match was_scope {
                Tree::Object(w) => carry(w, scope, SCOPE),
                _ => scope,
            };
            put(&mut now, "scope", Tree::Object(scope));
        }
        Tree::Object(carry(was, now, known))
    });
    Tree::List(records.collect())
}

/// Refuses to replace an extension by an older version of itself: a section a
/// writer cannot read is kept.
fn not_older(key: &str, old: Option<&Tree>, new: &Tree) -> Result<(), EditError> {
    let version = |v: &Tree| match v.get("version") {
        Some(Tree::Int(n)) => *n,
        _ => 0,
    };
    match old {
        Some(old) if version(old) > version(new) => Err(EditError::NewerExtension(key.to_owned())),
        _ => Ok(()),
    }
}

/// The entry's extensions with `new` in place; all others are kept.
fn merge_extensions(old: Option<&Tree>, new: Option<Tree>) -> Result<Option<Tree>, EditError> {
    let Some(Tree::Object(old)) = old else {
        return Ok(new);
    };
    let mut out = old.clone();
    if let Some(Tree::Object(new)) = new {
        for (key, value) in new {
            not_older(&key, member(&out, &key), &value)?;
            put(&mut out, &key, value);
        }
    }
    Ok(Some(Tree::Object(out)))
}

/// Every string of a value, member names included.
fn strings<'a>(value: &'a Tree, found: &mut dyn FnMut(&'a str)) {
    match value {
        Tree::Text(s) => found(s),
        Tree::List(items) => items.iter().for_each(|v| strings(v, found)),
        Tree::Object(members) => members.iter().for_each(|(n, v)| {
            found(n);
            strings(v, found);
        }),
        _ => {}
    }
}

impl Manifest {
    fn entry_list(&mut self) -> Result<&mut Vec<Tree>, EditError> {
        match self.root.iter_mut().find(|(n, _)| n == "entries") {
            Some((_, Tree::List(l))) => Ok(l),
            _ => Err(EditError::Invalid(Reason::SchemaViolation)),
        }
    }

    /// Where the matched entry is now.
    fn position(&self, at: &SameFile) -> Result<usize, EditError> {
        let mut found = self
            .entries()
            .enumerate()
            .filter(|(_, e)| e.id() == Some(at.id.0.as_str()));
        match (found.next(), found.next()) {
            (Some((i, e)), None) if e.media().as_ref() == Some(&at.media) => Ok(i),
            (Some(_), Some(_)) => Err(EditError::AmbiguousEntry),
            _ => Err(EditError::NoSuchEntry),
        }
    }

    /// Refuses when an entry other than the one at `except` is for `media`.
    fn only_description(
        &self,
        media: &MediaIdentity,
        except: Option<usize>,
    ) -> Result<(), EditError> {
        let other = self
            .entries()
            .enumerate()
            .any(|(i, e)| Some(i) != except && e.media().is_some_and(|m| is_same_file(&m, media)));
        if other {
            Err(EditError::AlreadyDescribed)
        } else {
            Ok(())
        }
    }

    /// Makes a change on a copy, checks it, and only then keeps it.
    fn change<T>(
        &mut self,
        make: impl FnOnce(&mut Manifest) -> Result<T, EditError>,
    ) -> Result<T, EditError> {
        if let ReadState::ReadOnly(reason) = self.state {
            return Err(EditError::ReadOnly(reason));
        }
        let mut next = self.clone();
        let out = make(&mut next)?;
        // The digest no longer matches the text (section 17.3).
        next.root.retain(|(n, _)| n != "integrity");
        check::manifest(&next.root).map_err(EditError::Invalid)?;
        *self = next;
        Ok(out)
    }

    /// Records who last wrote the file.
    fn stamp_file(&mut self, stamp: &Stamp) {
        for (name, value) in stamp.members() {
            put(&mut self.root, &name, value);
        }
    }

    /// Adds or renews the entry's assets and checks that every record's asset
    /// is then there.
    fn store_assets(
        &mut self,
        entry: &Tree,
        new: &[NewAsset],
        limits: &WriteLimits,
    ) -> Result<(), EditError> {
        for asset in new {
            let key = asset_key(&asset.bytes);
            let (class, size) =
                check_bytes(&asset.media_type, &asset.bytes, &ReadLimits::default())
                    .map_err(EditError::ItemRefused)?;
            let (bytes, limit) = (asset.bytes.len() as u64, limits.item(class));
            if bytes > limit {
                return Err(EditError::OverSetting { key, bytes, limit });
            }
            self.store(key, asset, size)?;
        }
        let mut missing = None;
        references(entry, &mut |key| {
            if !self.asset_index.contains_key(key) && missing.is_none() {
                missing = Some(key.to_owned());
            }
        });
        missing.map_or(Ok(()), |key| Err(EditError::MissingAsset(key)))
    }

    /// Puts one checked asset into the pool.
    fn store(
        &mut self,
        key: String,
        asset: &NewAsset,
        size: Option<(u64, u64)>,
    ) -> Result<(), EditError> {
        use base64::Engine;
        if asset.bytes.is_empty() {
            return Err(EditError::ItemRefused(Reason::SizeMismatch));
        }
        let data = Tree::Text(base64::engine::general_purpose::STANDARD.encode(&asset.bytes));
        let mut members = self
            .asset_members(&key)
            .map(<[_]>::to_vec)
            .unwrap_or_default();
        if member(&members, "external").is_some() {
            return Err(EditError::AssetHeldExternally(key));
        }
        // The claimed type of a held copy stays when the bytes bear it out.
        let holds = text_of(member(&members, "type"))
            .is_some_and(|t| check_bytes(t, &asset.bytes, &ReadLimits::default()).is_ok());
        if !holds {
            put(&mut members, "type", Tree::Text(asset.media_type.clone()));
        }
        let int = |n: u64| Tree::Int(i64::try_from(n).unwrap_or(i64::MAX));
        put(&mut members, "bytes", int(asset.bytes.len() as u64));
        if let Some((w, h)) = size.filter(|&(w, h)| w > 0 && h > 0) {
            put(&mut members, "width", int(w));
            put(&mut members, "height", int(h));
        }
        put(&mut members, "encoding", Tree::Text("base64".into()));
        // `data` goes last (section 17.6).
        members.retain(|(n, _)| n != "data");
        members.push(("data".into(), data));

        let pool = match self.root.iter().position(|(n, _)| n == "assets") {
            Some(at) => at,
            None => {
                self.root.push(("assets".into(), Tree::Object(Vec::new())));
                self.root.len() - 1
            }
        };
        let Tree::Object(assets) = &mut self.root[pool].1 else {
            return Err(EditError::Invalid(Reason::SchemaViolation));
        };
        match self.asset_index.get(&key) {
            Some(&at) => assets[at].1 = Tree::Object(members),
            None => {
                self.asset_index.insert(key.clone(), assets.len());
                assets.push((key, Tree::Object(members)));
            }
        }
        Ok(())
    }

    /// Removes those assets `before` named that nothing outside the pool now
    /// names (section 13.4). Both values and member names count.
    fn drop_orphans(&mut self, before: &Tree) {
        let mut candidates = HashSet::new();
        strings(before, &mut |s| {
            if self.asset_index.contains_key(s) {
                candidates.insert(s.to_owned());
            }
        });
        for (name, value) in &self.root {
            candidates.remove(name.as_str());
            if name != "assets" {
                strings(value, &mut |s| {
                    candidates.remove(s);
                });
            }
        }
        if candidates.is_empty() {
            return;
        }
        if let Some((_, Tree::Object(assets))) = self.root.iter_mut().find(|(n, _)| n == "assets") {
            assets.retain(|(key, _)| !candidates.contains(key));
            if assets.is_empty() {
                self.root.retain(|(n, _)| n != "assets");
            }
        }
        self.asset_index = index_assets(&self.root);
    }

    /// Adds an entry for a media file that has none.
    pub fn add_entry(&mut self, entry: NewEntry) -> Result<EntryId, EditError> {
        let limits = self.write_limits;
        self.change(|m| {
            if m.entries().count() >= MAX_ENTRIES {
                return Err(EditError::TooManyEntries);
            }
            m.only_description(&entry.media, None)?;
            let mut random = [0; 16];
            getrandom::fill(&mut random).map_err(|_| EditError::NoRandom)?;
            let id = hex(&random);
            let tree = Tree::Object(entry.members(&id)?);
            m.store_assets(&tree, &entry.assets, &limits)?;
            m.entry_list()?.push(tree);
            m.stamp_file(&entry.stamp);
            Ok(EntryId(id))
        })
    }

    /// Rebuilds the matched entry. Unknown members are carried across by the
    /// keys of section 13.3, other apps' extensions are kept, and an asset
    /// goes only when nothing names it any more.
    pub fn replace_entry(&mut self, at: &SameFile, entry: NewEntry) -> Result<(), EditError> {
        let limits = self.write_limits;
        self.change(|m| {
            let i = m.position(at)?;
            m.only_description(&entry.media, Some(i))?;
            let mut new = entry.members(&at.id.0)?;
            let old = m.entry_list()?[i].clone();
            let Tree::Object(old_members) = &old else {
                return Err(EditError::NoSuchEntry);
            };
            if let (Some(Tree::Object(was)), Some(Tree::Object(now))) =
                (member(old_members, "media"), take(&mut new, "media"))
            {
                put(&mut new, "media", Tree::Object(carry(was, now, MEDIA)));
            }
            for list in ["tags", "editions", "pictures", "attachments"] {
                if let Some(v) = take(&mut new, list) {
                    put(
                        &mut new,
                        list,
                        carry_list(list, member(old_members, list), v),
                    );
                }
            }
            let extensions = take(&mut new, "extensions");
            new.retain(|(n, _)| n != "extensions");
            if let Some(e) = merge_extensions(member(old_members, "extensions"), extensions)? {
                new.push(("extensions".into(), e));
            }
            let tree = Tree::Object(carry(old_members, new, ENTRY));
            m.store_assets(&tree, &entry.assets, &limits)?;
            m.entry_list()?[i] = tree;
            m.stamp_file(&entry.stamp);
            m.drop_orphans(&old);
            Ok(())
        })
    }

    /// Sets one extension of the matched entry, which the caller must own or
    /// be allowed to share. Nothing else of the entry's records changes.
    pub fn set_entry_extension(
        &mut self,
        at: &SameFile,
        key: &ExtensionKey,
        value: Tree,
        stamp: &Stamp,
    ) -> Result<(), EditError> {
        self.change(|m| {
            let i = m.position(at)?;
            supplied(&value, 5)?;
            let old = m.entry_list()?[i].clone();
            let Tree::Object(mut entry) = old.clone() else {
                return Err(EditError::NoSuchEntry);
            };
            let new = Tree::Object(vec![(key.0.clone(), value)]);
            if let Some(e) = merge_extensions(member(&entry, "extensions"), Some(new))? {
                put(&mut entry, "extensions", e);
            }
            for (name, v) in stamp.members() {
                put(&mut entry, &name, v);
            }
            m.entry_list()?[i] = Tree::Object(entry);
            m.stamp_file(stamp);
            m.drop_orphans(&old);
            Ok(())
        })
    }

    /// Gives the matched entry the identity the media file has now, after the
    /// app changed the file itself and proved its sound and picture unchanged.
    /// A whole-file digest not given in `now` is dropped; the stream list,
    /// segment ID and content digest stay when `now` has none.
    pub fn rebase_entry(
        &mut self,
        was: &SameFile,
        now: MediaIdentity,
        stamp: &Stamp,
    ) -> Result<(), EditError> {
        self.change(|m| {
            let i = m.position(was)?;
            m.only_description(&now, Some(i))?;
            let Tree::Object(mut entry) = m.entry_list()?[i].clone() else {
                return Err(EditError::NoSuchEntry);
            };
            let Tree::Object(new) = now.to_tree() else {
                return Err(EditError::NoSuchEntry);
            };
            supplied(&Tree::Object(new.clone()), 4)?;
            if let Some(Tree::Object(old)) = member(&entry, "media") {
                let kept = ["streams", "segmentUid", "contentDigest"];
                let known: Vec<&str> = MEDIA
                    .iter()
                    .copied()
                    .filter(|n| !kept.contains(n))
                    .collect();
                let media = carry(old, new, &known);
                put(&mut entry, "media", Tree::Object(media));
            }
            for (name, v) in stamp.members() {
                put(&mut entry, &name, v);
            }
            m.entry_list()?[i] = Tree::Object(entry);
            m.stamp_file(stamp);
            Ok(())
        })
    }
}

impl WriteLimits {
    fn item(&self, class: Class) -> u64 {
        match class {
            Class::Still => self.still(),
            Class::Animated => self.animated(),
            Class::Pdf => self.pdf(),
            Class::Other => self.other(),
        }
    }
}
