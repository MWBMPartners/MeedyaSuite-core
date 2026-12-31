// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.

//! Changing a manifest in memory (draft specification sections 6.4, 13 and
//! 17.3).
//!
//! Only the entry of the media file in hand is touched, and editing one needs
//! a [`SameFile`], which only a real match gives. Every change is made on a
//! copy and checked; when it fails, the manifest is as it was.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};

use crate::asset::{
    check_bytes, hex, is_opaque, is_picture_type, references, sniff_picture, Class, ReadLimits,
};
use crate::check;
use crate::identity::{Fingerprint, MediaIdentity};
use crate::manifest::{index_assets, member, text_of, Manifest, ReadState, Stamp};
use crate::matching::{is_same_file, nfc, EntryId, SameFile};
use crate::reason::Reason;
use crate::tree::Tree;
use crate::write::WriteLimits;

type Members = Vec<(String, Tree)>;

// The words version 1.0 defines (sections 7, 9 and 10). A record with another
// word is one this code does not understand, so it is never dropped.
const SCOPE_KINDS: &[&str] = &["file", "track", "edition", "chapter", "attachment"];
const PICTURE_ROLES: &[&str] = &[
    "cover-front",
    "cover-back",
    "cover-other",
    "cover-animated",
    "chapter",
    "logo",
    "fanart",
    "thumbnail-sheet",
];
const ATTACHMENT_ROLES: &[&str] = &["booklet", "font", "lyrics", "nfo", "cue-sheet", "other"];

pub(crate) const MAX_ENTRIES: usize = 64;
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
const LOSS: &[&str] = &["kind", "detail", "asset", "chapter"];
/// Parts of `media` an app may leave out without meaning to remove them.
const MEASURED: &[&str] = &["sha256", "segmentUid", "contentDigest", "streams"];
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
    /// Another entry now claims this media file too.
    #[error("more than one entry is for this media file")]
    Conflict,
    /// Several entries share the matched entry's ID.
    #[error("more than one entry has this ID")]
    AmbiguousEntry,
    /// Another entry already describes this media file.
    #[error("another entry already describes this media file")]
    AlreadyDescribed,
    /// A 65th entry would be needed.
    #[error("the file already holds 64 entries")]
    TooManyEntries,
    /// Supplied bytes that nothing in the entry names.
    #[error("nothing in the entry names the supplied asset {0}")]
    UnnamedAsset(String),
    /// The bytes are already held as something never interpreted.
    #[error("asset {0} is already held as an opaque item and is left as it is")]
    AssetTypeConflict(String),
    /// A language being written is not a canonical BCP 47 tag (LANG-001).
    #[error("{0} is not a canonical language tag")]
    NotCanonicalLanguage(String),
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

/// Refuses to newly write a `sha256-ht4m` value that is not 64 lower-case hex
/// digits. One already in the entry is existing data.
fn sound_prints(media: &MediaIdentity, old: Option<&MediaIdentity>) -> Result<(), EditError> {
    let held = |p: &Fingerprint| {
        old.is_some_and(|o| o.fingerprint == *p || o.content_digest.as_ref() == Some(p))
    };
    let mut prints = std::iter::once(&media.fingerprint).chain(&media.content_digest);
    if prints.all(|p| p.is_well_formed() || held(p)) {
        Ok(())
    } else {
        Err(EditError::Invalid(Reason::SchemaViolation))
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

/// A value as text that does not depend on the order of object members.
fn canon(value: &Tree) -> String {
    match value {
        Tree::Object(members) => {
            let mut parts: Vec<String> = members
                .iter()
                .map(|(n, v)| format!("{n:?}:{}", canon(v)))
                .collect();
            parts.sort();
            format!("{{{}}}", parts.join(","))
        }
        Tree::List(items) => {
            let parts: Vec<String> = items.iter().map(canon).collect();
            format!("[{}]", parts.join(","))
        }
        other => format!("{other:?}"),
    }
}

fn canon_of(value: Option<&Tree>) -> String {
    value.map(canon).unwrap_or_default()
}

/// A chapter reference (section 8.3): its UID, else edition, path and start.
fn chapter_key(reference: Option<&Tree>) -> String {
    let part = |name| canon_of(reference.and_then(|r| r.get(name)));
    // A null or malformed UID is no UID: the path form is what identifies.
    match reference.and_then(|r| r.get("uid")) {
        Some(uid) if check::uid(uid).is_ok() => format!("u{}", canon(uid)),
        _ => format!("p{}/{}/{}", part("edition"), part("path"), part("start")),
    }
}

fn scope_key(scope: Option<&Tree>) -> String {
    SCOPE
        .iter()
        .map(|&n| {
            let value = scope.and_then(|s| s.get(n));
            let text = match value {
                Some(_) if n == "chapter" => chapter_key(value),
                _ => canon_of(value),
            };
            format!("{text};")
        })
        .collect()
}

/// What identifies a record across a rewrite (section 13.3). `at` is its place
/// in the list.
fn record_key(list: &str, record: &Tree, at: usize) -> String {
    let part = |name: &str| canon_of(record.get(name));
    match list {
        "tags" => format!(
            "{}|{}|{}",
            scope_key(record.get("scope")),
            part("name"),
            part("standard")
        ),
        "editions" => match record.get("uid") {
            Some(Tree::Text(uid)) => format!("u{uid}"),
            _ => format!("i{at}"),
        },
        "pictures" => format!(
            "{}|{}|{}|{}",
            part("role"),
            part("variant"),
            record
                .get("chapter")
                .map(|c| chapter_key(Some(c)))
                .unwrap_or_default(),
            part("asset")
        ),
        "losses" => format!(
            "{}|{}|{}",
            part("kind"),
            part("asset"),
            record
                .get("chapter")
                .map(|c| chapter_key(Some(c)))
                .unwrap_or_default()
        ),
        _ => format!("{}|{}", part("role"), part("asset")),
    }
}

/// The members of a record that 1.0 defines, chapters aside: two records with
/// the same view are the same record.
fn known_view(record: &Tree, known: &[&str]) -> String {
    known
        .iter()
        .filter(|&&n| n != "chapters")
        .map(|&n| match (n, record.get(n)) {
            ("scope", scope) => scope_key(scope),
            (_, value) => format!("{};", canon_of(value)),
        })
        .collect()
}

/// Whether 1.0 does not define the record's role or scope kind, so that the
/// app cannot have meant to delete it.
fn not_understood(list: &str, record: &Tree) -> bool {
    let (word, words) = match list {
        "tags" => (record.get("scope").and_then(|s| s.get("kind")), SCOPE_KINDS),
        "pictures" => (record.get("role"), PICTURE_ROLES),
        "attachments" => (record.get("role"), ATTACHMENT_ROLES),
        _ => return false,
    };
    text_of(word).is_some_and(|w| !words.contains(&w))
}

/// Every old chapter that has a UID, wherever it is: by UID, then by edition.
type ByUid<'a> = HashMap<&'a str, BTreeMap<usize, VecDeque<&'a Members>>>;

fn index_chapters<'a>(list: Option<&'a Tree>, edition: usize, out: &mut ByUid<'a>) {
    let Some(Tree::List(chapters)) = list else {
        return;
    };
    for chapter in chapters {
        if let Tree::Object(members) = chapter {
            if let Some(uid) = text_of(member(members, "uid")) {
                out.entry(uid)
                    .or_default()
                    .entry(edition)
                    .or_default()
                    .push_back(members);
            }
            index_chapters(member(members, "children"), edition, out);
        }
    }
}

/// The old chapter with this UID, preferably from the same edition.
fn take_chapter<'a>(
    by_uid: &mut ByUid<'a>,
    uid: &str,
    edition: Option<usize>,
) -> Option<&'a Members> {
    let editions = by_uid.get_mut(uid)?;
    let at = edition
        .filter(|e| editions.contains_key(e))
        .or_else(|| editions.keys().next().copied())?;
    let queue = editions.get_mut(&at)?;
    let found = queue.pop_front();
    if queue.is_empty() {
        editions.remove(&at);
    }
    found
}

/// The new chapters, each with the unknown members of the old one: by UID
/// across the whole entry, else by its place under the matched parent.
fn carry_chapters(
    siblings: Option<&Tree>,
    new: Tree,
    edition: Option<usize>,
    by_uid: &mut ByUid<'_>,
) -> Tree {
    let Tree::List(new) = new else {
        return new;
    };
    let siblings = match siblings {
        Some(Tree::List(l)) => l.as_slice(),
        _ => &[],
    };
    let chapters = new.into_iter().enumerate().map(|(at, chapter)| {
        let Tree::Object(mut now) = chapter else {
            return chapter;
        };
        let was = match text_of(member(&now, "uid")) {
            Some(uid) => take_chapter(by_uid, uid, edition),
            None => match siblings.get(at) {
                Some(Tree::Object(w)) if text_of(member(w, "uid")).is_none() => Some(w),
                _ => None,
            },
        };
        if let Some(v) = take(&mut now, "children") {
            let below = was.and_then(|w| member(w, "children"));
            put(
                &mut now,
                "children",
                carry_chapters(below, v, edition, by_uid),
            );
        }
        match was {
            Some(was) => Tree::Object(carry(was, now, CHAPTER)),
            None => Tree::Object(now),
        }
    });
    Tree::List(chapters.collect())
}

/// The new records of `list`, each with the unknown members of the old record
/// of the same key; records identical as a whole are paired first, then those
/// identical in what 1.0 defines. Old records that no new record replaced are
/// kept when `keep` says so.
fn carry_list(
    list: &str,
    old: Option<&Tree>,
    new: Vec<Tree>,
    keep: &dyn Fn(&Tree) -> bool,
) -> Vec<Tree> {
    let old = match old {
        Some(Tree::List(l)) => l.as_slice(),
        _ => &[],
    };
    let known = match list {
        "tags" => TAG,
        "editions" => EDITION,
        "pictures" => PICTURE,
        "losses" => LOSS,
        _ => ATTACHMENT,
    };
    // By key, and by key with content, each old record used once, in order.
    let mut by_key = HashMap::<String, VecDeque<usize>>::new();
    let mut exact = HashMap::<String, VecDeque<usize>>::new();
    let mut identical = HashMap::<(String, String), VecDeque<usize>>::new();
    let mut by_uid = ByUid::new();
    for (at, record) in old.iter().enumerate() {
        let key = record_key(list, record, at);
        exact.entry(canon(record)).or_default().push_back(at);
        identical
            .entry((key.clone(), known_view(record, known)))
            .or_default()
            .push_back(at);
        by_key.entry(key).or_default().push_back(at);
        if list == "editions" {
            index_chapters(record.get("chapters"), at, &mut by_uid);
        }
    }
    let keys: Vec<String> = new
        .iter()
        .enumerate()
        .map(|(at, record)| record_key(list, record, at))
        .collect();
    let mut used = vec![false; old.len()];
    let mut claim = |queue: Option<&mut VecDeque<usize>>| {
        let queue = queue?;
        while let Some(at) = queue.pop_front() {
            if !std::mem::replace(&mut used[at], true) {
                return Some(at);
            }
        }
        None
    };
    let mut found: Vec<Option<usize>> = new
        .iter()
        .map(|record| claim(exact.get_mut(&canon(record))))
        .collect();
    for ((slot, record), key) in found.iter_mut().zip(&new).zip(&keys) {
        if slot.is_none() {
            *slot = claim(identical.get_mut(&(key.clone(), known_view(record, known))));
        }
    }
    for (slot, key) in found.iter_mut().zip(&keys) {
        if slot.is_none() {
            *slot = claim(by_key.get_mut(key));
        }
    }
    let mut records: Vec<Tree> = new
        .into_iter()
        .zip(found)
        .map(|(record, found)| {
            let Tree::Object(mut now) = record else {
                return record;
            };
            let was = match found.map(|at| &old[at]) {
                Some(Tree::Object(w)) => Some(w),
                _ => None,
            };
            if list == "editions" {
                if let Some(v) = take(&mut now, "chapters") {
                    let siblings = was.and_then(|w| member(w, "chapters"));
                    put(
                        &mut now,
                        "chapters",
                        carry_chapters(siblings, v, found, &mut by_uid),
                    );
                }
            }
            let Some(was) = was else {
                return Tree::Object(now);
            };
            // Only tags have a scope to merge; elsewhere the name is unknown.
            if list == "tags" {
                if let (Some(Tree::Object(was_scope)), Some(Tree::Object(scope))) =
                    (member(was, "scope"), member(&now, "scope"))
                {
                    let scope = carry(was_scope, scope.clone(), SCOPE);
                    put(&mut now, "scope", Tree::Object(scope));
                }
            }
            Tree::Object(carry(was, now, known))
        })
        .collect();
    records.extend(
        old.iter()
            .zip(used)
            .filter(|(record, used)| !used && keep(record))
            .map(|(record, _)| record.clone()),
    );
    records
}

fn items(value: Option<&Tree>) -> &[Tree] {
    match value {
        Some(Tree::List(l)) => l,
        _ => &[],
    }
}

/// The assets that those tags, pictures and attachments of an entry name
/// which `counts` selects.
fn assets_named(entry: &[(String, Tree)], counts: impl Fn(&str, &Tree) -> bool) -> HashSet<String> {
    let mut out = HashSet::new();
    for list in ["tags", "pictures", "attachments"] {
        let records: Vec<Tree> = items(member(entry, list))
            .iter()
            .filter(|r| counts(list, r))
            .cloned()
            .collect();
        let only = Tree::Object(vec![(list.to_owned(), Tree::List(records))]);
        references(&only, &mut |key| {
            out.insert(key.to_owned());
        });
    }
    out
}

/// Every language an entry states for a tag value, an edition or a chapter.
fn languages(entry: &Tree) -> Vec<&str> {
    fn named<'a>(holder: &'a Tree, out: &mut Vec<&'a str>) {
        for name in items(holder.get("names")) {
            out.extend(text_of(name.get("language")));
        }
        for below in ["chapters", "children"] {
            items(holder.get(below)).iter().for_each(|c| named(c, out));
        }
    }
    let mut out = Vec::new();
    for tag in items(entry.get("tags")) {
        for value in items(tag.get("values")) {
            out.extend(text_of(value.get("language")));
        }
    }
    items(entry.get("editions"))
        .iter()
        .for_each(|e| named(e, &mut out));
    out
}

/// Refuses a language that is not a canonical tag, or is an old three-letter
/// code with a canonical replacement (LANG-002), unless the entry already
/// held it: existing data is kept as it is.
fn canonical_languages(new: &Tree, old: Option<&Tree>) -> Result<(), EditError> {
    let held: HashSet<&str> = old.map(languages).unwrap_or_default().into_iter().collect();
    for language in languages(new) {
        let canonical = meedya_lang::tag::canonicalise(language);
        let old_code = || {
            meedya_lang::tag::from_legacy_three_letter(language).is_some_and(|t| t.tag != language)
        };
        if !held.contains(language)
            && (canonical.is_malformed() || canonical.tag != language || old_code())
        {
            return Err(EditError::NotCanonicalLanguage(language.to_owned()));
        }
    }
    Ok(())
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
        let i = match (found.next(), found.next()) {
            (Some((i, e)), None) if e.media().is_some_and(|m| at.recorded(&m)) => i,
            (Some(_), Some(_)) => return Err(EditError::AmbiguousEntry),
            _ => return Err(EditError::NoSuchEntry),
        };
        // Another writer may have added an entry since the match.
        let claiming = self
            .entries()
            .filter(|e| e.media().is_some_and(|m| is_same_file(&m, &at.file)))
            .count();
        if claiming > 1 {
            return Err(EditError::Conflict);
        }
        Ok(i)
    }

    /// The extension `key` of the matched entry, for reading. The entry is
    /// found by the same checks as before an edit, so a match that is no
    /// longer good is an error and never "there is none".
    #[cfg(any(feature = "extended-tags", feature = "presentation"))]
    pub(crate) fn matched_extension(
        &self,
        at: &SameFile,
        key: &str,
    ) -> Result<Option<&Tree>, EditError> {
        if let ReadState::ReadOnly(reason) = self.state {
            return Err(EditError::ReadOnly(reason));
        }
        let i = self.position(at)?;
        let entry = self.entries().nth(i).ok_or(EditError::NoSuchEntry)?;
        Ok(entry.tree().get("extensions").and_then(|e| e.get(key)))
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
        next.refused_pictures = Default::default();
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
        old: Option<&Tree>,
        new: &[NewAsset],
        limits: &WriteLimits,
    ) -> Result<(), EditError> {
        let mut named = HashSet::new();
        strings(entry, &mut |s| {
            named.insert(s);
        });
        for asset in new {
            let key = asset_key(&asset.bytes);
            let (class, size) =
                check_bytes(&asset.media_type, &asset.bytes, &ReadLimits::default())
                    .map_err(EditError::ItemRefused)?;
            let (bytes, limit) = (asset.bytes.len() as u64, limits.item(class));
            if bytes > limit {
                return Err(EditError::OverSetting { key, bytes, limit });
            }
            if !named.contains(key.as_str()) {
                return Err(EditError::UnnamedAsset(key));
            }
            self.store(key, asset, size)?;
        }
        let mut missing = None;
        references(entry, &mut |key| {
            if !self.asset_index.contains_key(key) && missing.is_none() {
                missing = Some(key.to_owned());
            }
        });
        if let Some(key) = missing {
            return Err(EditError::MissingAsset(key));
        }
        self.check_pictures(entry, old, new)
    }

    /// Checks what each picture record that is new or changed points at. One
    /// handed back as the entry held it is existing data and is left alone.
    fn check_pictures(
        &self,
        entry: &Tree,
        old: Option<&Tree>,
        new: &[NewAsset],
    ) -> Result<(), EditError> {
        let old = items(old.and_then(|o| o.get("pictures")));
        let unchanged: HashSet<String> = old.iter().map(|p| known_view(p, PICTURE)).collect();
        let shown: HashSet<&str> = old.iter().flat_map(picture_assets).collect();
        // What the supplied bytes really are, whatever they are claimed to be.
        let supplied: HashMap<String, &str> = new
            .iter()
            .filter_map(|a| Some((asset_key(&a.bytes), sniff_picture(&a.bytes)?)))
            .collect();
        for picture in items(entry.get("pictures")) {
            if unchanged.contains(&known_view(picture, PICTURE)) {
                continue;
            }
            for key in picture_assets(picture) {
                let held = self.asset_members(key).and_then(|m| member(m, "type"));
                let held = text_of(held).unwrap_or_default();
                let real = supplied.get(key).copied();
                // Bytes never interpreted become a picture only when they are
                // here to be looked at and are one.
                if is_opaque(held) && real.is_none() && !shown.contains(key) {
                    return Err(EditError::AssetTypeConflict(key.to_owned()));
                }
                // GIF and TIFF only as copied from a file (section 11.1).
                let kind = if is_opaque(held) {
                    real.unwrap_or(held)
                } else {
                    held
                };
                if !carried_or_kept(picture) && matches!(kind, "image/gif" | "image/tiff") {
                    return Err(EditError::ItemRefused(Reason::TypeNotAllowed));
                }
            }
        }
        Ok(())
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
        let held = text_of(member(&members, "type"));
        let holds =
            held.is_some_and(|t| check_bytes(t, &asset.bytes, &ReadLimits::default()).is_ok());
        // Held as opaque (MeedyaMuxer attaches images so): the same bytes may
        // still be added as the picture they are, and keep the held type.
        if holds
            && held.is_some_and(is_opaque)
            && !is_opaque(&asset.media_type)
            && !is_picture_type(&asset.media_type)
        {
            return Err(EditError::AssetTypeConflict(key));
        }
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
        // The reserved external form is kept (section 11.5).
        candidates.retain(|key| {
            self.asset_members(key)
                .is_none_or(|m| member(m, "external").is_none())
        });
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
            sound_prints(&entry.media, None)?;
            let mut random = [0; 16];
            getrandom::fill(&mut random).map_err(|_| EditError::NoRandom)?;
            let id = hex(&random);
            let tree = Tree::Object(entry.members(&id)?);
            canonical_languages(&tree, None)?;
            m.store_assets(&tree, None, &entry.assets, &limits)?;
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
            let supplied_entry = Tree::Object(new.clone());
            let old = m.entry_list()?[i].clone();
            let Tree::Object(old_members) = &old else {
                return Err(EditError::NoSuchEntry);
            };
            canonical_languages(&supplied_entry, Some(&old))?;
            let was_media = old.get("media").and_then(MediaIdentity::from_tree);
            sound_prints(&entry.media, was_media.as_ref())?;
            if let (Some(Tree::Object(was)), Some(Tree::Object(now))) =
                (member(old_members, "media"), take(&mut new, "media"))
            {
                // What an app did not measure again stays, for the same file.
                let same = was_media
                    .as_ref()
                    .is_some_and(|was| is_same_file(was, &entry.media));
                let known: Vec<&str> = MEDIA
                    .iter()
                    .copied()
                    .filter(|n| !same || !MEASURED.contains(n))
                    .collect();
                put(&mut new, "media", Tree::Object(carry(was, now, &known)));
            }
            for list in ["tags", "editions", "pictures", "attachments"] {
                let given = match take(&mut new, list) {
                    Some(Tree::List(l)) => l,
                    _ => Vec::new(),
                };
                let records = carry_list(list, member(old_members, list), given, &|r| {
                    not_understood(list, r)
                });
                if !records.is_empty() {
                    put(&mut new, list, Tree::List(records));
                }
            }
            // A loss record may be all that keeps its bytes. One not supplied
            // again stays when a carried record of an unknown role names the
            // same asset, or when no tag, picture or attachment named it.
            let named = assets_named(old_members, |_, _| true);
            let unknown = assets_named(&new, not_understood);
            let given = match take(&mut new, "losses") {
                Some(Tree::List(l)) => l,
                _ => Vec::new(),
            };
            let losses = carry_list("losses", member(old_members, "losses"), given, &|r| {
                text_of(r.get("asset")).is_some_and(|k| unknown.contains(k) || !named.contains(k))
            });
            if !losses.is_empty() {
                put(&mut new, "losses", Tree::List(losses));
            }
            let extensions = take(&mut new, "extensions");
            new.retain(|(n, _)| n != "extensions");
            if let Some(e) = merge_extensions(member(old_members, "extensions"), extensions)? {
                new.push(("extensions".into(), e));
            }
            let tree = Tree::Object(carry(old_members, new, ENTRY));
            m.store_assets(&supplied_entry, Some(&old), &entry.assets, &limits)?;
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
            // The same file under another name: record it (section 6.3).
            if nfc(&at.file.file_name) != nfc(&at.media.file_name) {
                if let Some(Tree::Object(mut media)) = member(&entry, "media").cloned() {
                    put(
                        &mut media,
                        "fileName",
                        Tree::Text(at.file.file_name.clone()),
                    );
                    put(&mut entry, "media", Tree::Object(media));
                }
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
            sound_prints(
                &now,
                entry
                    .iter()
                    .find(|(n, _)| n == "media")
                    .and_then(|(_, t)| MediaIdentity::from_tree(t))
                    .as_ref(),
            )?;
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

/// The assets a picture record names.
fn picture_assets(picture: &Tree) -> impl Iterator<Item = &str> {
    ["asset", "still"]
        .into_iter()
        .filter_map(|n| text_of(picture.get(n)))
}

/// Whether a picture record says its bytes were copied from a file.
pub(crate) fn carried_or_kept(picture: &Tree) -> bool {
    matches!(text_of(picture.get("origin")), Some("carried" | "kept"))
}

impl Manifest {
    /// The assets that some picture names other than as carried or kept. A GIF
    /// or TIFF among these is not handed out by key alone (section 11.1);
    /// [`Manifest::read_picture`] judges the one picture asked about.
    pub(crate) fn pictures_not_copied(&self) -> &HashSet<String> {
        self.refused_pictures.get_or_init(|| {
            self.entries()
                .flat_map(|e| items(e.tree.get("pictures")))
                .filter(|p| !carried_or_kept(p))
                .flat_map(picture_assets)
                .map(str::to_owned)
                .collect()
        })
    }
}
