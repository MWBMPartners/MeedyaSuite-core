// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.

//! Choosing the entry for a media file (draft specification sections 6.3 and
//! 6.5). Names are compared after Unicode normalisation form C.

use unicode_normalization::UnicodeNormalization;

use crate::identity::MediaIdentity;
use crate::manifest::{text_of, EntryRef, Manifest, ReadState};
use crate::reason::Reason;
use crate::tree::Tree;

/// Durations from different probes may differ by this much.
const DURATION_SLACK_NS: u64 = 1_000_000;

/// An entry's `entryId`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct EntryId(pub(crate) String);

impl EntryId {
    /// The text.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Proof that an entry is "same file" for a media file. Only
/// [`Manifest::match_entry`] makes one, and editing an entry needs one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SameFile {
    pub(crate) id: EntryId,
    /// The entry's identity as it was when matched.
    pub(crate) media: MediaIdentity,
    /// The media file that was asked about.
    pub(crate) file: MediaIdentity,
}

impl SameFile {
    /// Which entry.
    pub fn id(&self) -> &EntryId {
        &self.id
    }

    /// The identity written in the entry, which may name the file differently.
    pub fn media(&self) -> &MediaIdentity {
        &self.media
    }

    /// Whether `now` is what the matched entry said, the file name aside when
    /// an edit has since written the file's present one.
    pub(crate) fn recorded(&self, now: &MediaIdentity) -> bool {
        if now.file_name == self.file.file_name {
            let mut now = now.clone();
            now.file_name.clone_from(&self.media.file_name);
            now == self.media
        } else {
            *now == self.media
        }
    }
}

/// Which entry, if any, is for a media file.
// One is made per file looked at, so its size does not matter.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Match {
    /// Exactly one entry is for this file.
    SameFile(SameFile),
    /// The same content in another wrapper: to be offered to the person, and
    /// applied unasked only when the app made the file from that source in the
    /// same job.
    SameContent(EntryId),
    /// Same name and container, other bytes: shown, never applied, never
    /// deleted.
    Stale(EntryId),
    /// No entry describes this file.
    None,
    /// Several entries claim this file: none is used and nothing is written.
    Conflict(Vec<EntryId>),
}

/// A match and what should be shown with it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MatchReport {
    /// The result.
    pub result: Match,
    /// `name-differs`, `entries-conflict`.
    pub notes: Vec<Reason>,
}

/// What differs between the used entry and another one.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Difference {
    /// A file-level tag both have, by its name in capitals.
    Tag(String),
    /// The default edition's chapter start times or first names.
    Chapters,
    /// The front covers.
    FrontCover,
}

pub(crate) fn nfc(s: &str) -> String {
    s.nfc().collect()
}

/// Rule 1 of section 6.3. The name is not part of it.
pub(crate) fn is_same_file(entry: &MediaIdentity, file: &MediaIdentity) -> bool {
    entry.container == file.container
        && entry.size_bytes == file.size_bytes
        && entry.fingerprint == file.fingerprint
        && entry.fingerprint.is_well_formed()
        && match (entry.duration_ns, file.duration_ns) {
            (Some(a), Some(b)) => a.abs_diff(b) <= DURATION_SLACK_NS,
            (a, b) => a == b,
        }
        && match (&entry.sha256, &file.sha256) {
            (Some(a), Some(b)) => a == b,
            _ => true,
        }
}

impl EntryRef<'_> {
    /// The entry's media identity.
    pub fn media(&self) -> Option<MediaIdentity> {
        MediaIdentity::from_tree(self.tree.get("media")?)
    }
}

impl Manifest {
    /// Sorts the entries for the media file `file` (section 6.3). A read-only
    /// manifest matches nothing: nothing of it may be applied.
    pub fn match_entry(&self, file: &MediaIdentity) -> MatchReport {
        let mut same = Vec::new();
        let (mut content, mut stale) = (None, None);
        if self.state() == ReadState::Usable {
            let name = nfc(&file.file_name);
            for entry in self.entries() {
                let (Some(id), Some(media)) = (entry.id(), entry.media()) else {
                    continue;
                };
                let id = EntryId(id.to_owned());
                if is_same_file(&media, file) {
                    let file = file.clone();
                    same.push(SameFile { id, media, file });
                } else if media
                    .content_digest
                    .as_ref()
                    .is_some_and(|d| d.is_well_formed())
                    && media.content_digest == file.content_digest
                {
                    content.get_or_insert(id);
                } else if media.container == file.container && nfc(&media.file_name) == name {
                    stale.get_or_insert(id);
                }
            }
        }
        let mut notes = Vec::new();
        let result = if same.len() > 1 {
            notes.push(Reason::EntriesConflict);
            Match::Conflict(same.into_iter().map(|s| s.id).collect())
        } else if let Some(found) = same.pop() {
            if nfc(&found.media.file_name) != nfc(&file.file_name) {
                notes.push(Reason::NameDiffers);
            }
            Match::SameFile(found)
        } else if let Some(id) = content {
            Match::SameContent(id)
        } else {
            stale.map_or(Match::None, Match::Stale)
        };
        MatchReport { result, notes }
    }

    /// How the used entry differs from the entries for the other media files
    /// `present` in the folder (section 6.5). Anything here means the note
    /// `entries-differ`. Information only; nothing is changed.
    pub fn differences_from(&self, used: &SameFile, present: &[&str]) -> Vec<Difference> {
        let present: Vec<String> = present.iter().map(|n| nfc(n)).collect();
        let Some(mine) = self.entries().find(|e| {
            e.id() == Some(used.id.as_str()) && e.media().is_some_and(|m| used.recorded(&m))
        }) else {
            return Vec::new();
        };
        let own = nfc(&used.file.file_name);
        let mut out: Vec<Difference> = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for other in self.entries() {
            let Some(name) = other.file_name().map(nfc) else {
                continue;
            };
            if other.tree == mine.tree || name == own || !present.contains(&name) {
                continue;
            }
            for difference in compare(mine.tree, other.tree) {
                if seen.insert(difference.clone()) {
                    out.push(difference);
                }
            }
        }
        out
    }
}

fn items(value: Option<&Tree>) -> &[Tree] {
    match value {
        Some(Tree::List(l)) => l,
        _ => &[],
    }
}

/// The file-level tags of an entry: name in capitals, and the values' texts or
/// asset keys.
fn file_tags(entry: &Tree) -> std::collections::BTreeMap<String, Vec<&str>> {
    let mut out = std::collections::BTreeMap::<String, Vec<&str>>::new();
    for tag in items(entry.get("tags")) {
        if text_of(tag.get("scope").and_then(|s| s.get("kind"))) != Some("file") {
            continue;
        }
        if let Some(name) = text_of(tag.get("name")) {
            out.entry(name.to_uppercase()).or_default().extend(
                items(tag.get("values"))
                    .iter()
                    .filter_map(|v| text_of(v.get("text").or_else(|| v.get("asset")))),
            );
        }
    }
    out
}

/// Start and first name of each chapter of the default edition (the first
/// marked default, else the first), nested ones included.
fn chapters(entry: &Tree) -> Vec<(usize, Option<&Tree>, Option<&str>)> {
    fn walk<'a>(
        list: &'a [Tree],
        depth: usize,
        out: &mut Vec<(usize, Option<&'a Tree>, Option<&'a str>)>,
    ) {
        for c in list {
            let name = items(c.get("names")).first().and_then(|n| n.get("name"));
            out.push((depth, c.get("start"), text_of(name)));
            walk(items(c.get("children")), depth + 1, out);
        }
    }
    let editions = items(entry.get("editions"));
    let default = editions
        .iter()
        .find(|e| e.get("default") == Some(&Tree::Bool(true)))
        .or_else(|| editions.first());
    let mut out = Vec::new();
    if let Some(edition) = default {
        walk(items(edition.get("chapters")), 0, &mut out);
    }
    out
}

fn front_covers(entry: &Tree) -> std::collections::BTreeSet<&str> {
    items(entry.get("pictures"))
        .iter()
        .filter(|p| text_of(p.get("role")) == Some("cover-front"))
        .filter_map(|p| text_of(p.get("asset")))
        .collect()
}

fn compare(a: &Tree, b: &Tree) -> Vec<Difference> {
    let other = file_tags(b);
    let mut out: Vec<Difference> = file_tags(a)
        .into_iter()
        .filter(|(name, values)| other.get(name).is_some_and(|v| v != values))
        .map(|(name, _)| Difference::Tag(name))
        .collect();
    if chapters(a) != chapters(b) {
        out.push(Difference::Chapters);
    }
    if front_covers(a) != front_covers(b) {
        out.push(Difference::FrontCover);
    }
    out
}
