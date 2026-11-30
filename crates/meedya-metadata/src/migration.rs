// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.
//
// Old tag names → new tag names.
//
// THE RULE, binding for every MeedyaSuite app (see docs/tags.md):
//
//   When an app writes to a file anyway, each old name present in that file
//   is moved to its new name. Files the app is not writing are never touched.
//
//   1. The new name is absent: write it with the old value.
//   2. Confirm the new name holds the value, then remove the old name.
//   3. Never remove the old name if any new name holds a different value.
//   4. A value known to be wrong (a list of IDs stored as a date) is removed
//      and not carried over.
//   5. One old name, several new names: all of them must hold the value
//      before the old name goes.
//   6. Several old names, one new name: it is written only if the old values
//      agree. Old names that disagree with what is there are kept.
//   7. An ambiguous old name (written for two different things, so its value
//      could mean either) is never copied. It is removed only when every new
//      name it could have meant already holds exactly its value.
//   8. All values of a list are carried; two lists match only if identical.
//   9. A value that cannot be read as text (or as a date, for a date tag) is
//      left where it is.
//
// [`plan_writes`] and [`plan_removals`] are pure. [`write_migrating`] is the
// writer hook: save with it instead of `Tag::write_to_path`.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::LazyLock;

use mp4ameta::{Data, Fourcc, FreeformIdent, Tag};

use crate::json_path::normalise_utc_datetime;
use crate::names::{ALBUM_ARTIST_ATOM, STANDARD_NAMESPACE};
use crate::tag_registry::{AtomTarget, KnownWrong, ReadAlias, TagRegistry, TagValueType};

const ALBUM_ARTIST_FOURCC: Fourcc = Fourcc(*b"aART");

// ============================================================
// Types
// ============================================================

/// A tag in an MP4 file.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum TagKey {
    /// A freeform atom. Case matters.
    Freeform { namespace: String, name: String },
    /// The standard album artist atom, `aART`.
    AlbumArtist,
}

impl TagKey {
    /// A freeform atom key.
    pub fn freeform(namespace: impl Into<String>, name: impl Into<String>) -> Self {
        Self::Freeform {
            namespace: namespace.into(),
            name: name.into(),
        }
    }

    fn from_names(namespace: &str, name: &str) -> Self {
        if namespace == STANDARD_NAMESPACE && name == ALBUM_ARTIST_ATOM {
            Self::AlbumArtist
        } else {
            Self::freeform(namespace, name)
        }
    }
}

impl std::fmt::Display for TagKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Freeform { namespace, name } => write!(f, "{namespace}:{name}"),
            Self::AlbumArtist => f.write_str(ALBUM_ARTIST_ATOM),
        }
    }
}

/// What a tag holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TagValues {
    /// One or more text values, in file order.
    Text(Vec<String>),
    /// Something that is not (only) text. Never copied, replaced or removed.
    Other,
}

/// The tags present in a file. A tag that is absent has no entry.
pub type TagSnapshot = BTreeMap<TagKey, TagValues>;

/// Why an old name was left in the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeptReason {
    /// A new name holds a different value.
    NewHoldsDifferentValue,
    /// A new name is still absent and could not safely be written.
    NewNameMissing,
    /// The old name could have meant either of two things and not every
    /// candidate holds its value.
    Ambiguous,
    /// The old value cannot be read (not text, or not a date).
    Unreadable,
    /// Listed as known to be wrong, but this value is not of that shape.
    NotRecognisedAsWrong,
}

/// What a migration did, or would do.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MigrationReport {
    /// New names written, with the values.
    pub written: Vec<(TagKey, Vec<String>)>,
    /// Old names removed.
    pub removed: Vec<TagKey>,
    /// Old names left in place, and why.
    pub kept: Vec<(TagKey, KeptReason)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Transform {
    None,
    UtcDateTime,
}

impl Transform {
    /// The values as they are carried and compared; `None` if unreadable.
    fn apply(self, values: &[String]) -> Option<Vec<String>> {
        match self {
            Self::None => Some(values.to_vec()),
            Self::UtcDateTime => values.iter().map(|v| normalise_utc_datetime(v)).collect(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Rule {
    /// Move to every one of `targets`.
    Move {
        targets: Vec<TagKey>,
        transform: Transform,
    },
    /// Never copied; removed once every candidate holds the value.
    Ambiguous { candidates: Vec<TagKey> },
    /// Removed when the value has the known wrong shape.
    DropKnownWrong(KnownWrong),
}

/// The migration rules, one per old name.
#[derive(Debug, Clone, Default)]
pub struct MigrationRules {
    rules: BTreeMap<TagKey, Rule>,
}

static BUNDLED_RULES: LazyLock<MigrationRules> =
    LazyLock::new(|| MigrationRules::from_registry(TagRegistry::bundled()));

impl MigrationRules {
    /// The rules of the master tag list.
    pub fn bundled() -> &'static MigrationRules {
        &BUNDLED_RULES
    }

    /// Build the rules from every `read_aliases` in a registry. An old name
    /// listed by more than one entry is ambiguous.
    pub fn from_registry(registry: &TagRegistry) -> Self {
        let json = registry
            .album_tags
            .iter()
            .chain(&registry.track_tags)
            .map(|d| {
                let transform = if d.value_type == TagValueType::UtcDateTime {
                    Transform::UtcDateTime
                } else {
                    Transform::None
                };
                (transform, &d.read_aliases)
            });
        let local = registry
            .local_tags
            .iter()
            .map(|d| (Transform::None, &d.read_aliases));

        let mut grouped: BTreeMap<TagKey, Vec<(Transform, &ReadAlias)>> = BTreeMap::new();
        for (transform, aliases) in json.chain(local) {
            for alias in aliases {
                grouped
                    .entry(TagKey::from_names(&alias.namespace, &alias.name))
                    .or_default()
                    .push((transform, alias));
            }
        }

        let key = |t: &AtomTarget| TagKey::from_names(&t.namespace, &t.name);
        let rules = grouped
            .into_iter()
            .map(|(old, uses)| {
                let rule = match uses.as_slice() {
                    [(transform, alias)] => match alias.known_wrong {
                        Some(wrong) => Rule::DropKnownWrong(wrong),
                        None => Rule::Move {
                            targets: alias.to.iter().map(key).collect(),
                            transform: *transform,
                        },
                    },
                    _ => {
                        let mut candidates: Vec<TagKey> = uses
                            .iter()
                            .flat_map(|(_, a)| a.to.iter().map(key))
                            .collect();
                        candidates.sort();
                        candidates.dedup();
                        Rule::Ambiguous { candidates }
                    }
                };
                (old, rule)
            })
            .collect();
        Self { rules }
    }

    /// Every tag the rules read: old names and the names they move to.
    pub fn keys(&self) -> Vec<TagKey> {
        let mut keys: Vec<TagKey> = Vec::new();
        for (old, rule) in &self.rules {
            keys.push(old.clone());
            match rule {
                Rule::Move { targets, .. } => keys.extend(targets.iter().cloned()),
                Rule::Ambiguous { candidates } => keys.extend(candidates.iter().cloned()),
                Rule::DropKnownWrong(_) => {}
            }
        }
        keys.sort();
        keys.dedup();
        keys
    }
}

// ============================================================
// Pure planning
// ============================================================

/// The new names to write: each one that is absent and for which every old
/// name present agrees on the value. Never overwrites.
pub fn plan_writes(rules: &MigrationRules, snapshot: &TagSnapshot) -> Vec<(TagKey, Vec<String>)> {
    // target -> Some(agreed value), or None once two old names disagree.
    let mut proposals: BTreeMap<&TagKey, Option<Vec<String>>> = BTreeMap::new();

    for (old, rule) in &rules.rules {
        let Rule::Move { targets, transform } = rule else {
            continue;
        };
        let Some(TagValues::Text(values)) = snapshot.get(old) else {
            continue;
        };
        let Some(carried) = transform.apply(values) else {
            continue;
        };
        if carried.is_empty() {
            continue;
        }
        for target in targets {
            if snapshot.contains_key(target) {
                continue;
            }
            proposals
                .entry(target)
                .and_modify(|p| {
                    if p.as_ref() != Some(&carried) {
                        *p = None;
                    }
                })
                .or_insert_with(|| Some(carried.clone()));
        }
    }

    proposals
        .into_iter()
        .filter_map(|(key, value)| value.map(|v| (key.clone(), v)))
        .collect()
}

/// The old names that may be removed from a file holding `snapshot`, and the
/// ones that must stay. Run it on what is really there after writing: that is
/// the confirmation step.
pub fn plan_removals(
    rules: &MigrationRules,
    snapshot: &TagSnapshot,
) -> (Vec<TagKey>, Vec<(TagKey, KeptReason)>) {
    let mut remove = Vec::new();
    let mut keep = Vec::new();

    for (old, rule) in &rules.rules {
        let values = match snapshot.get(old) {
            None => continue,
            Some(TagValues::Other) => {
                keep.push((old.clone(), KeptReason::Unreadable));
                continue;
            }
            Some(TagValues::Text(values)) => values,
        };
        let verdict = match rule {
            Rule::DropKnownWrong(KnownWrong::JsonList) => {
                if !values.is_empty() && values.iter().all(|v| is_json_list(v)) {
                    Ok(())
                } else {
                    Err(KeptReason::NotRecognisedAsWrong)
                }
            }
            Rule::Move { targets, transform } => match transform.apply(values) {
                None => Err(KeptReason::Unreadable),
                Some(carried) => all_hold(snapshot, targets, *transform, &carried),
            },
            Rule::Ambiguous { candidates } => {
                all_hold(snapshot, candidates, Transform::None, values)
                    .map_err(|_| KeptReason::Ambiguous)
            }
        };
        match verdict {
            Ok(()) => remove.push(old.clone()),
            Err(reason) => keep.push((old.clone(), reason)),
        }
    }

    (remove, keep)
}

/// A dry run: what migrating a file holding `snapshot` would do.
pub fn plan_migration(rules: &MigrationRules, snapshot: &TagSnapshot) -> MigrationReport {
    let written = plan_writes(rules, snapshot);
    let mut after = snapshot.clone();
    for (key, values) in &written {
        after.insert(key.clone(), TagValues::Text(values.clone()));
    }
    let (removed, kept) = plan_removals(rules, &after);
    MigrationReport {
        written,
        removed,
        kept,
    }
}

fn all_hold(
    snapshot: &TagSnapshot,
    targets: &[TagKey],
    transform: Transform,
    wanted: &[String],
) -> Result<(), KeptReason> {
    // A different value anywhere is reported ahead of a missing name.
    let mut missing = targets.is_empty();
    for target in targets {
        match snapshot.get(target) {
            None => missing = true,
            Some(TagValues::Text(values)) if transform.apply(values).as_deref() == Some(wanted) => {
            }
            Some(_) => return Err(KeptReason::NewHoldsDifferentValue),
        }
    }
    if missing {
        Err(KeptReason::NewNameMissing)
    } else {
        Ok(())
    }
}

fn is_json_list(value: &str) -> bool {
    serde_json::from_str::<serde_json::Value>(value).is_ok_and(|v| v.is_array())
}

// ============================================================
// The writer hook (mp4ameta)
// ============================================================

/// Read the tags the rules care about.
fn snapshot_of(rules: &MigrationRules, tag: &Tag) -> TagSnapshot {
    rules
        .keys()
        .into_iter()
        .filter_map(|key| {
            let (total, text): (usize, Vec<String>) = match &key {
                TagKey::Freeform { namespace, name } => {
                    let ident = FreeformIdent::new_borrowed(namespace, name);
                    (
                        tag.data_of(&ident).count(),
                        tag.strings_of(&ident).map(str::to_owned).collect(),
                    )
                }
                TagKey::AlbumArtist => (
                    tag.data_of(&ALBUM_ARTIST_FOURCC).count(),
                    tag.strings_of(&ALBUM_ARTIST_FOURCC)
                        .map(str::to_owned)
                        .collect(),
                ),
            };
            if total == 0 {
                None
            } else if total == text.len() {
                Some((key, TagValues::Text(text)))
            } else {
                Some((key, TagValues::Other))
            }
        })
        .collect()
}

fn apply_writes(tag: &mut Tag, writes: &[(TagKey, Vec<String>)]) {
    for (key, values) in writes {
        let data = values.iter().cloned().map(Data::Utf8);
        match key {
            TagKey::Freeform { namespace, name } => {
                tag.set_all_data(FreeformIdent::new_borrowed(namespace, name), data)
            }
            TagKey::AlbumArtist => tag.set_all_data(ALBUM_ARTIST_FOURCC, data),
        }
    }
}

fn apply_removals(tag: &mut Tag, removals: &[TagKey]) {
    for key in removals {
        match key {
            TagKey::Freeform { namespace, name } => {
                tag.remove_data_of(&FreeformIdent::new_borrowed(namespace, name));
            }
            TagKey::AlbumArtist => tag.remove_data_of(&ALBUM_ARTIST_FOURCC),
        }
    }
}

/// Move old names to new ones in an open tag, without saving.
///
/// Prefer [`write_migrating`], which confirms against the saved file before
/// removing anything. Use this only when the caller must do the single save
/// itself; call it after writing the new tags and just before saving.
pub fn migrate_old_names(tag: &mut Tag) -> MigrationReport {
    let rules = MigrationRules::bundled();
    let written = plan_writes(rules, &snapshot_of(rules, tag));
    apply_writes(tag, &written);
    let (removed, kept) = plan_removals(rules, &snapshot_of(rules, tag));
    apply_removals(tag, &removed);
    MigrationReport {
        written,
        removed,
        kept,
    }
}

/// The writer hook: save `tag` to `path`, moving old names as it goes.
///
/// 1. Writes the new names that are missing and saves (with the caller's own
///    changes).
/// 2. Reads the file again and works out, from what is really there, which
///    old names are now safe to remove.
/// 3. Removes those and saves again. A file with nothing to remove is saved
///    only once.
///
/// If step 2 or 3 fails the error says so; the file then still has its old
/// names, so nothing is lost. The caller must hold any per-file write lock.
pub fn write_migrating(tag: &mut Tag, path: &Path) -> Result<MigrationReport, String> {
    let rules = MigrationRules::bundled();
    let written = plan_writes(rules, &snapshot_of(rules, tag));
    apply_writes(tag, &written);
    tag.write_to_path(path)
        .map_err(|e| format!("Failed to write M4A metadata to {}: {e}", path.display()))?;

    let mut saved = Tag::read_from_path(path).map_err(|e| {
        format!(
            "Tags saved, but {} could not be read back, so old tag names were kept: {e}",
            path.display()
        )
    })?;
    let (removed, kept) = plan_removals(rules, &snapshot_of(rules, &saved));
    if !removed.is_empty() {
        apply_removals(&mut saved, &removed);
        saved.write_to_path(path).map_err(|e| {
            format!(
                "Tags saved, but old tag names could not be removed from {}: {e}",
                path.display()
            )
        })?;
        // Keep the caller's copy in step with the file.
        apply_removals(tag, &removed);
    }

    Ok(MigrationReport {
        written,
        removed,
        kept,
    })
}

/// Apply the rule to a file the app has **just written** by another route
/// (for example a `lofty`-based save). Do not call it on files the app is not
/// otherwise writing. A file with nothing to move is not rewritten.
pub fn migrate_old_names_in_file(path: &Path) -> Result<MigrationReport, String> {
    let rules = MigrationRules::bundled();
    let mut tag = Tag::read_from_path(path)
        .map_err(|e| format!("Failed to read M4A metadata from {}: {e}", path.display()))?;
    let plan = plan_migration(rules, &snapshot_of(rules, &tag));
    if plan.written.is_empty() && plan.removed.is_empty() {
        return Ok(plan);
    }
    write_migrating(&mut tag, path)
}
