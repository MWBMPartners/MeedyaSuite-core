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
//   9. A value that is empty, not text, or (for a date tag) not a date is
//      left where it is. No empty tag is ever created.
//  10. `com.apple.iTunes` is shared with other programs. An old name there is
//      acted on only when the file, as it was before this save, shows a
//      MeedyaSuite app wrote it: a named `MeedyaMeta` tag holding the same
//      value. Without that proof it is left alone.
//  11. Some old names are only recognised: never moved, never removed.
//  12. A retired song ID that differs from the current one is added to the
//      former song IDs, then removed.
//  13. A migration never creates a standard atom.
//
// [`plan_writes`] and [`plan_removals`] are pure. [`edit_tags`] is the writer
// hook: make all of a file's tag changes in one call to it.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::LazyLock;

use mp4ameta::{Data, DataIdent, FreeformIdent, Tag, WriteConfig};

use crate::json_path::normalise_utc_datetime;
use crate::media_check::MediaMap;
use crate::safe_save::{guarded, save, SaveError, StepError, Target};
use crate::save_settings::{with_retries, PendingRetry, SaveFailure, SaveSettings};
use crate::tag_registry::{AtomTarget, KnownWrong, ReadAlias, TagRegistry, TagValueType};

// ============================================================
// Types
// ============================================================

/// A freeform atom in an MP4 file. Case matters.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct TagKey {
    pub namespace: String,
    pub name: String,
}

impl TagKey {
    pub fn new(namespace: impl Into<String>, name: impl Into<String>) -> Self {
        Self {
            namespace: namespace.into(),
            name: name.into(),
        }
    }
}

impl std::fmt::Display for TagKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}:{}", self.namespace, self.name)
    }
}

/// What a tag holds.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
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
#[non_exhaustive]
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
    /// The old value is empty.
    Empty,
    /// Listed as known to be wrong, but this value is not of that shape.
    NotRecognisedAsWrong,
    /// Nothing shows that a MeedyaSuite app wrote this name.
    NoProof,
    /// This name is only recognised; it is never moved or removed.
    NeverMoved,
}

/// One new name to write.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlannedWrite {
    pub key: TagKey,
    pub values: Vec<String>,
    /// `true`: add the values after those already there. `false`: the name is
    /// absent and is created.
    pub append: bool,
}

/// What a migration did, or would do.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MigrationReport {
    /// What was written under new names.
    pub written: Vec<PlannedWrite>,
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
enum Action {
    /// Move to every one of `targets`.
    Move {
        targets: Vec<TagKey>,
        transform: Transform,
    },
    /// A retired ID: becomes `current` if that is absent, otherwise joins
    /// `former` unless it equals the current one.
    RetireId { current: TagKey, former: TagKey },
    /// Never copied; removed once every candidate holds the value.
    Ambiguous { candidates: Vec<TagKey> },
    /// Removed when the value has the known wrong shape.
    DropKnownWrong(KnownWrong),
    /// Recognised only.
    Never,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Rule {
    action: Action,
    /// If not empty, one of these must hold the old value in the file as it
    /// was before the save.
    proof: Vec<TagKey>,
}

/// The migration rules, one per old name.
#[derive(Debug, Clone, Default)]
pub struct MigrationRules {
    rules: BTreeMap<TagKey, Rule>,
}

static BUNDLED_RULES: LazyLock<MigrationRules> =
    LazyLock::new(|| MigrationRules::from_registry(TagRegistry::bundled()));

fn key_of(atom: &AtomTarget) -> TagKey {
    TagKey::new(&atom.namespace, &atom.name)
}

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
                    .entry(TagKey::new(&alias.namespace, &alias.name))
                    .or_default()
                    .push((transform, alias));
            }
        }

        let rules = grouped
            .into_iter()
            .map(|(old, uses)| {
                let mut proof: Vec<TagKey> = uses
                    .iter()
                    .flat_map(|(_, a)| a.proof.iter().map(key_of))
                    .collect();
                proof.sort();
                proof.dedup();
                let action = if uses.iter().any(|(_, a)| a.never_move) {
                    Action::Never
                } else {
                    match uses.as_slice() {
                        [(transform, alias)] => match (alias.known_wrong, &alias.former_ids) {
                            (Some(wrong), _) => Action::DropKnownWrong(wrong),
                            (None, Some(former)) => Action::RetireId {
                                current: key_of(&alias.to[0]),
                                former: key_of(former),
                            },
                            (None, None) => Action::Move {
                                targets: alias.to.iter().map(key_of).collect(),
                                transform: *transform,
                            },
                        },
                        _ => {
                            let mut candidates: Vec<TagKey> = uses
                                .iter()
                                .flat_map(|(_, a)| a.to.iter().map(key_of))
                                .collect();
                            candidates.sort();
                            candidates.dedup();
                            Action::Ambiguous { candidates }
                        }
                    }
                };
                (old, Rule { action, proof })
            })
            .collect();
        Self { rules }
    }

    /// Every tag the rules read: old names, new names and proof names.
    pub fn keys(&self) -> Vec<TagKey> {
        let mut keys: Vec<TagKey> = Vec::new();
        for (old, rule) in &self.rules {
            keys.push(old.clone());
            keys.extend(rule.proof.iter().cloned());
            match &rule.action {
                Action::Move { targets, .. } => keys.extend(targets.iter().cloned()),
                Action::RetireId { current, former } => {
                    keys.extend([current.clone(), former.clone()]);
                }
                Action::Ambiguous { candidates } => keys.extend(candidates.iter().cloned()),
                Action::DropKnownWrong(_) | Action::Never => {}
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

/// Whether the file as found shows a MeedyaSuite app wrote this old name.
fn proven(rule: &Rule, before: &TagSnapshot, values: &[String]) -> bool {
    rule.proof.is_empty()
        || rule
            .proof
            .iter()
            .any(|witness| matches!(before.get(witness), Some(TagValues::Text(v)) if v == values))
}

fn any_empty(values: &[String]) -> bool {
    values.is_empty() || values.iter().any(String::is_empty)
}

/// What to write under new names.
///
/// `before` is the file as found, used only for proof. `current` is what is
/// about to be saved (`before` plus the app's own changes; pass the same twice
/// if there are none). A new name is created only when absent and every old
/// name proposing it agrees. Nothing is overwritten; the one list that grows
/// is the former song IDs.
pub fn plan_writes(
    rules: &MigrationRules,
    before: &TagSnapshot,
    current: &TagSnapshot,
) -> Vec<PlannedWrite> {
    // target -> Some(agreed value), or None once two old names disagree.
    let mut proposals: BTreeMap<&TagKey, Option<Vec<String>>> = BTreeMap::new();
    let mut appends = Vec::new();

    for (old, rule) in &rules.rules {
        let Some(TagValues::Text(values)) = current.get(old) else {
            continue;
        };
        if !proven(rule, before, values) {
            continue;
        }
        let (targets, carried): (Vec<&TagKey>, _) = match &rule.action {
            Action::Move { targets, transform } => {
                (targets.iter().collect(), transform.apply(values))
            }
            Action::RetireId {
                current: id,
                former,
            } => {
                if !current.contains_key(id) {
                    // Which of several would be the current one is unknown.
                    if values.len() != 1 {
                        continue;
                    }
                    (vec![id], Some(values.clone()))
                } else {
                    appends.extend(former_ids_to_add(current, id, former, values));
                    continue;
                }
            }
            _ => continue,
        };
        let Some(carried) = carried.filter(|c| !any_empty(c)) else {
            continue;
        };
        for target in targets {
            if current.contains_key(target) {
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
        .filter_map(|(key, value)| {
            value.map(|values| PlannedWrite {
                key: key.clone(),
                values,
                append: false,
            })
        })
        .chain(appends)
        .collect()
}

/// The retired IDs that are neither the current ID nor already listed.
fn former_ids_to_add(
    snapshot: &TagSnapshot,
    current: &TagKey,
    former: &TagKey,
    retired: &[String],
) -> Option<PlannedWrite> {
    let Some(TagValues::Text(now)) = snapshot.get(current) else {
        return None;
    };
    let listed: &[String] = match snapshot.get(former) {
        None => &[],
        Some(TagValues::Text(listed)) => listed,
        Some(TagValues::Other) => return None,
    };
    if any_empty(now) || any_empty(retired) {
        return None;
    }
    let mut values: Vec<String> = Vec::new();
    for id in retired {
        if !now.contains(id) && !listed.contains(id) && !values.contains(id) {
            values.push(id.clone());
        }
    }
    (!values.is_empty()).then(|| PlannedWrite {
        key: former.clone(),
        values,
        append: true,
    })
}

/// The old names that may be removed from a file about to hold `current`, and
/// the ones that must stay. `before` is as for [`plan_writes`]. Run it on what
/// was really read back after writing: that is the confirmation step.
pub fn plan_removals(
    rules: &MigrationRules,
    before: &TagSnapshot,
    current: &TagSnapshot,
) -> (Vec<TagKey>, Vec<(TagKey, KeptReason)>) {
    let mut remove = Vec::new();
    let mut keep = Vec::new();

    for (old, rule) in &rules.rules {
        let values = match current.get(old) {
            None => continue,
            Some(_) if rule.action == Action::Never => {
                keep.push((old.clone(), KeptReason::NeverMoved));
                continue;
            }
            Some(TagValues::Other) => {
                keep.push((old.clone(), KeptReason::Unreadable));
                continue;
            }
            Some(TagValues::Text(values)) => values,
        };
        let verdict = if !proven(rule, before, values) {
            Err(KeptReason::NoProof)
        } else {
            match &rule.action {
                Action::Never => Err(KeptReason::NeverMoved),
                Action::DropKnownWrong(KnownWrong::JsonList) => {
                    if !values.is_empty() && values.iter().all(|v| is_json_list(v)) {
                        Ok(())
                    } else {
                        Err(KeptReason::NotRecognisedAsWrong)
                    }
                }
                _ if any_empty(values) => Err(KeptReason::Empty),
                Action::Move { targets, transform } => match transform.apply(values) {
                    None => Err(KeptReason::Unreadable),
                    Some(carried) => all_hold(current, targets, *transform, &carried),
                },
                Action::RetireId {
                    current: id,
                    former,
                } => retired(current, id, former, values),
                Action::Ambiguous { candidates } => {
                    all_hold(current, candidates, Transform::None, values)
                        .map_err(|_| KeptReason::Ambiguous)
                }
            }
        };
        match verdict {
            Ok(()) => remove.push(old.clone()),
            Err(reason) => keep.push((old.clone(), reason)),
        }
    }

    (remove, keep)
}

/// A dry run: what saving `current` over a file holding `before` would do.
pub fn plan_migration(
    rules: &MigrationRules,
    before: &TagSnapshot,
    current: &TagSnapshot,
) -> MigrationReport {
    let written = plan_writes(rules, before, current);
    let mut after = current.clone();
    for write in &written {
        match after.get_mut(&write.key) {
            Some(TagValues::Text(values)) if write.append => {
                values.extend(write.values.iter().cloned());
            }
            _ => {
                after.insert(write.key.clone(), TagValues::Text(write.values.clone()));
            }
        }
    }
    let (removed, kept) = plan_removals(rules, before, &after);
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

/// Every retired ID is recorded, as the current one or a former one.
fn retired(
    snapshot: &TagSnapshot,
    current: &TagKey,
    former: &TagKey,
    values: &[String],
) -> Result<(), KeptReason> {
    let Some(TagValues::Text(now)) = snapshot.get(current) else {
        return Err(KeptReason::NewNameMissing);
    };
    let listed: &[String] = match snapshot.get(former) {
        Some(TagValues::Text(listed)) => listed,
        _ => &[],
    };
    if values.iter().all(|v| now.contains(v) || listed.contains(v)) {
        Ok(())
    } else {
        Err(KeptReason::NewHoldsDifferentValue)
    }
}

fn is_json_list(value: &str) -> bool {
    serde_json::from_str::<serde_json::Value>(value).is_ok_and(|v| v.is_array())
}

// ============================================================
// The writer hook (mp4ameta)
// ============================================================

/// Tags only: chapters already in the file are not rewritten.
const TAGS_ONLY: WriteConfig = {
    let mut config = WriteConfig::NONE;
    config.write_meta_items = true;
    config
};

/// Read the tags the rules care about.
fn snapshot_of(rules: &MigrationRules, tag: &Tag) -> TagSnapshot {
    rules
        .keys()
        .into_iter()
        .filter_map(|key| {
            let ident = FreeformIdent::new_borrowed(&key.namespace, &key.name);
            let total = tag.data_of(&ident).count();
            let text: Vec<String> = tag.strings_of(&ident).map(str::to_owned).collect();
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

fn apply_writes(tag: &mut Tag, writes: &[PlannedWrite]) {
    for write in writes {
        let ident = FreeformIdent::new_borrowed(&write.key.namespace, &write.key.name);
        let data = write.values.iter().cloned().map(Data::Utf8);
        if write.append {
            // Leaves the values already there exactly as they are.
            tag.add_all_data(ident, data);
        } else {
            tag.set_all_data(ident, data);
        }
    }
}

fn apply_removals(tag: &mut Tag, removals: &[TagKey]) {
    for key in removals {
        tag.remove_data_of(&FreeformIdent::new_borrowed(&key.namespace, &key.name));
    }
}

fn contents(tag: &Tag) -> Vec<(&DataIdent, &Data)> {
    tag.data().collect()
}

/// Write `tag` into the file and check it reads back exactly.
fn write_and_read_back(tag: &Tag, file: &Path) -> Result<Tag, StepError> {
    guarded(|| tag.write_with_path(file, &TAGS_ONLY))?;
    let saved = guarded(|| Tag::read_from_path(file))?;
    if contents(&saved) != contents(tag) {
        return Err(StepError::Refused(
            "the tags read back differ from what was written".into(),
        ));
    }
    Ok(saved)
}

fn empty_images(tag: &Tag) -> usize {
    tag.data()
        .filter(|(_, d)| d.is_image() && d.is_empty())
        .count()
}

/// Refuse a tag that would erase what the caller never read.
fn check_nothing_unread(found: &Tag, next: &Tag) -> Result<(), &'static str> {
    // `ReadConfig::read_image_data = false` leaves every picture empty.
    if empty_images(next) > empty_images(found) {
        return Err(
            "its artwork would be erased: the tag to be saved holds pictures with no data. \
             Read the file with its artwork before changing it",
        );
    }
    // `ReadConfig::read_meta_items = false` leaves no tags at all.
    if next.data().next().is_none() && found.data().next().is_some() {
        return Err("every tag and picture would be erased: the tag to be saved holds none");
    }
    Ok(())
}

fn read_found(target: &Target) -> Result<Tag, SaveError> {
    guarded(|| Tag::read_from_path(target.path())).map_err(|e| target.error(e))
}

/// Save `next` in place of the file `found` was read from, in one save.
fn commit(
    target: &Target,
    settings: &SaveSettings<'_>,
    found: &Tag,
    next: &mut Tag,
) -> Result<MigrationReport, SaveError> {
    check_nothing_unread(found, next).map_err(|reason| target.refusal(reason))?;
    let rules = MigrationRules::bundled();
    let before = snapshot_of(rules, found);
    let media = MediaMap::read(target.path()).map_err(|e| target.error(e))?;

    let mut new = next.clone();
    let written = plan_writes(rules, &before, &snapshot_of(rules, &new));
    apply_writes(&mut new, &written);

    let mut removed = Vec::new();
    let mut kept = Vec::new();
    save(
        target,
        settings,
        |file| {
            let saved = write_and_read_back(&new, file)?;
            // Decided from what was read back, not from what we meant to write.
            (removed, kept) = plan_removals(rules, &before, &snapshot_of(rules, &saved));
            if !removed.is_empty() {
                apply_removals(&mut new, &removed);
                write_and_read_back(&new, file)?;
            }
            Ok(())
        },
        |file| media.check_unchanged(&MediaMap::read(file)?),
    )?;

    *next = new;
    Ok(MigrationReport {
        written,
        removed,
        kept,
    })
}

pub(crate) fn edit_once(
    path: &Path,
    settings: &SaveSettings<'_>,
    edit: impl FnOnce(&mut Tag),
) -> Result<MigrationReport, SaveError> {
    let target = Target::open(path, settings)?;
    let found = read_found(&target)?;
    let mut tag = found.clone();
    edit(&mut tag);
    commit(&target, settings, &found, &mut tag)
}

/// Make any number of tag changes to a file in **one save**. This is the
/// writer hook every app should use, through [`edit_tags_with`].
///
/// The file is read (artwork included), `edit` changes the tag as much as it
/// likes (the registry writer, local tags, codec tags, ReplayGain, the
/// last-modified date and so on), old tag names are handled, and the result
/// is saved once. Do slow work such as network requests and analysis before
/// calling this.
///
/// **The file is never edited in place.** The changes and then the old-name
/// removals go into a temporary copy beside it, which is read back; the media
/// data and every chunk offset are checked; then the copy takes the file's
/// place. If another program changed the file meanwhile, the save is refused.
/// See [`SaveError`] for what each failure leaves behind.
///
/// This form has no settings: it tries once, and a file with more than one
/// name (hard links) is refused.
///
/// Permissions are kept; the modification time becomes now. Only tags are
/// saved, not chapter changes. The caller must hold any per-file write lock.
///
/// It cannot remove **every** tag: a result with no tags and no pictures at
/// all is refused, because that is also what a tag read without its tags looks
/// like.
pub fn edit_tags(path: &Path, edit: impl FnOnce(&mut Tag)) -> Result<MigrationReport, SaveError> {
    edit_once(path, &SaveSettings::default(), edit)
}

/// [`edit_tags`] with the app's folders, record store and retry limits.
///
/// A file with several names is replaced under all of them, or under none
/// (see [`crate::finish_interrupted_save`]). A temporary failure is tried
/// again at once, `edit` being applied to a fresh read each time.
/// `previous` is the pending record the app holds for this file, if this is a
/// later run's try.
pub fn edit_tags_with(
    path: &Path,
    settings: &SaveSettings<'_>,
    previous: Option<&PendingRetry>,
    mut edit: impl FnMut(&mut Tag),
) -> Result<MigrationReport, SaveFailure> {
    with_retries(path, settings, previous, || {
        edit_once(path, settings, &mut edit)
    })
}

/// [`edit_tags`] for a tag the caller read and changed itself.
///
/// A change another program makes **between the caller's read and this call**
/// cannot be noticed, and `tag` replaces it; prefer [`edit_tags`]. A `tag`
/// read without its artwork, or without any tags, is refused. On success
/// `tag` is updated to match the file.
pub fn write_migrating(tag: &mut Tag, path: &Path) -> Result<MigrationReport, SaveError> {
    let settings = SaveSettings::default();
    let target = Target::open(path, &settings)?;
    let found = read_found(&target)?;
    commit(&target, &settings, &found, tag)
}

/// Apply the rule to a file the app has **just written** by another route. Do
/// not call it on files the app is not otherwise writing. A file with nothing
/// to move is not rewritten.
pub fn migrate_old_names_in_file(path: &Path) -> Result<MigrationReport, SaveError> {
    let rules = MigrationRules::bundled();
    // No `Target` yet: a file with nothing to move need not be writable.
    let found =
        guarded(|| Tag::read_from_path(path)).map_err(|e| SaveError::unreadable(path, e))?;
    let snapshot = snapshot_of(rules, &found);
    let plan = plan_migration(rules, &snapshot, &snapshot);
    if plan.written.is_empty() && plan.removed.is_empty() {
        return Ok(plan);
    }
    edit_tags(path, |_| {})
}
