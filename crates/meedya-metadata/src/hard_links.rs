// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.
//
// Saving a file that has more than one name (hard links).
//
// No file is ever edited in place. The verified new copy takes the place of
// the old file under every one of its names, or under none:
//
// 1. Every name is found, by file identity, in the folders the app supplies.
//    Unless the number found equals the file's link count, nothing changes.
// 2. A record is put in the app's store.
// 3. A further name for the new file is made beside every name. If one cannot
//    be made, they are removed and nothing changes.
// 4. Each is renamed over its name, after checking that the name still holds
//    the old file and the old file has not changed.
//
// A rename replaces a name in one step, so every name opens a good file, old
// or new, at every moment. If a rename fails, the names already replaced are
// put back by linking them to the old file again, which a name not yet
// replaced still holds. If that fails too, the record stays and
// [`finish_interrupted_save`] completes the job later.

use std::collections::HashSet;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::companion;
use crate::fault::{self, Step};
use crate::leftovers::{
    folder_of, is_ours, is_temporary, stored_name, unfinished_beside, Kind, Scratch,
};
use crate::lock::{self, FileLock};
use crate::safe_save::{folder_identity, io_error, stamp, Content, SaveError, Stamp, Target};
use crate::save_settings::{SaveSettings, SaveWarning};

/// Where an app keeps the records of hard-link saves in progress.
///
/// `save` must be durable when it returns, and replaces a record with the same
/// id. The app chooses where and how (the records implement `serde`).
pub trait LinkJournal {
    fn save(&self, record: &LinkRecord) -> io::Result<()>;
    fn remove(&self, id: &str) -> io::Result<()>;
    fn records(&self) -> io::Result<Vec<LinkRecord>>;
}

/// One name of the file, and the temporary names reserved beside it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Name {
    path: PathBuf,
    /// A further name for the new file, renamed over `path`.
    new: PathBuf,
    /// A further name for the old file, used to put it back.
    old: PathBuf,
}

/// What is needed to finish a hard-link save that was interrupted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkRecord {
    id: String,
    target: PathBuf,
    old: Stamp,
    new: Stamp,
    copy: PathBuf,
    names: Vec<Name>,
    /// A name of the old file kept in a hold folder (`publish::hold`): not one
    /// of the names replaced, never linked again, but counted in the old
    /// file's link count while it still holds the old file (rules A7, A8).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    hold: Option<PathBuf>,
    /// The content every name must still hold when it is replaced (set for
    /// companion files only). Checked when the save is finished later, too.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    content: Option<Content>,
}

impl LinkRecord {
    /// 1 while the hold name still holds the old file, else 0.
    fn hold_links(&self) -> u64 {
        self.hold
            .as_deref()
            .map_or(0, |h| u64::from(holds(h, &self.old)))
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    /// The path the save was asked for.
    pub fn target(&self) -> &Path {
        &self.target
    }

    /// The hold name of the old file, if a replacement (`publish::hold`) made one.
    pub(crate) fn hold(&self) -> Option<&Path> {
        self.hold.as_deref()
    }

    /// Every name of the file.
    pub fn names(&self) -> impl Iterator<Item = &Path> {
        self.names.iter().map(|n| n.path.as_path())
    }

    /// Whether the save concerns the file with this identity.
    pub(crate) fn involves(&self, identity: (u64, u64)) -> bool {
        self.old.identity == identity || self.new.identity == identity
    }

    pub(crate) fn temporaries(&self) -> impl Iterator<Item = &Path> {
        std::iter::once(self.copy.as_path()).chain(
            self.names
                .iter()
                .flat_map(|n| [n.new.as_path(), n.old.as_path()]),
        )
    }

    /// Only our own temporary names, each beside its file, may be acted on.
    /// With one name, the new file's temporary may be the copy itself.
    fn is_well_formed(&self) -> bool {
        is_temporary(&self.copy, Kind::Copy)
            && !self.names.is_empty()
            && self.names.iter().all(|n| {
                let beside =
                    |p: &Path| is_temporary(p, Kind::Link) && folder_of(p) == folder_of(&n.path);
                let itself = self.names.len() == 1
                    && n.new == self.copy
                    && folder_of(&n.new) == folder_of(&n.path);
                (beside(&n.new) || itself) && beside(&n.old) && n.new != n.old
            })
    }
}

/// What finishing an interrupted save found and did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Finished {
    /// The remaining names were replaced.
    Completed,
    /// Every name already held the new file.
    AlreadyComplete,
    /// No name had been replaced and the new copy is gone: nothing to do.
    NothingChanged,
}

// ============================================================
// Finding the names
// ============================================================

enum Search {
    All(Vec<PathBuf>),
    Missing { found: Vec<PathBuf>, why: String },
}

/// Every name of the file in the app's folders. Subfolders are searched;
/// links to folders are not followed; a folder is read once however it is
/// reached.
fn find_names(
    target: &Target,
    links: u64,
    copy: &Path,
    settings: &SaveSettings<'_>,
) -> Result<Search, SaveError> {
    let wanted = target.stamp();
    let mut found: Vec<PathBuf> = Vec::new();
    let mut why: Vec<String> = Vec::new();
    let mut seen: HashSet<(u64, u64)> = HashSet::new();
    let skipped: HashSet<(u64, u64)> = settings
        .skip_folders
        .iter()
        .filter_map(|f| folder_identity(f).ok())
        .collect();
    let mut queue: Vec<(PathBuf, usize)> = Vec::new();
    for folder in &settings.link_folders {
        match std::fs::canonicalize(folder) {
            Ok(real) => queue.push((real, 0)),
            Err(e) => why.push(format!("{} could not be read: {e}", folder.display())),
        }
    }

    let mut entries = 0usize;
    'search: while let Some((folder, depth)) = queue.pop() {
        if (found.len() as u64) >= links {
            break;
        }
        let identity = match folder_identity(&folder) {
            Ok(identity) => identity,
            Err(e) => {
                why.push(format!("{} could not be read: {e}", folder.display()));
                continue;
            }
        };
        // A hard link cannot be on another volume.
        if identity.0 != wanted.identity.0 || skipped.contains(&identity) || !seen.insert(identity)
        {
            continue;
        }
        let listing = match std::fs::read_dir(&folder) {
            Ok(listing) => listing,
            Err(e) => {
                why.push(format!("{} could not be read: {e}", folder.display()));
                seen.remove(&identity);
                continue;
            }
        };
        for entry in listing {
            if settings.is_cancelled() {
                return Err(SaveError::Cancelled {
                    path: target.given().into(),
                });
            }
            entries += 1;
            if entries > settings.max_search_entries {
                why.push("the search limit was reached".into());
                break 'search;
            }
            let Ok(entry) = entry else {
                why.push(format!("{} was not read fully", folder.display()));
                continue;
            };
            // Of the entry itself: a link is neither a file nor a folder here.
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir() {
                if depth < settings.max_search_depth {
                    queue.push((entry.path(), depth + 1));
                } else {
                    why.push("some folders are nested too deeply to search".into());
                }
            } else if kind.is_file()
                && is_the_file(&entry, &wanted)
                && target.hold_name() != Some(entry.path().as_path())
            {
                if is_ours(&entry.file_name()) {
                    why.push(
                        "an unfinished save left a further name; finish it or clean up first"
                            .into(),
                    );
                } else {
                    found.push(entry.path());
                }
            }
        }
    }

    // The path asked for is itself a name, wherever it is.
    let own = target.path();
    let own_folder = folder_identity(folder_of(own))
        .map_err(|e| io_error(target.given(), "read the folder", e))?;
    // A folder that was read lists the name itself, however it was spelled.
    if (found.len() as u64) < links && !seen.contains(&own_folder) {
        let name = stored_name(own).map_err(|e| io_error(target.given(), "find the file", e))?;
        found.push(folder_of(own).join(name));
    }
    found.sort();

    // A temporary of ours beside any name, found or asked for, means a save
    // that has not finished, whoever's store records it: replacing the names
    // we can see would leave the others on a different file. (A copy left by a
    // save that ended before recording anything does not count.)
    for name in found.iter().map(PathBuf::as_path).chain([own]) {
        let file = stored_name(name).map_err(|e| io_error(target.given(), "find a name", e))?;
        let beside = unfinished_beside(folder_of(name), &file, true, Some(copy))
            .map_err(|e| io_error(target.given(), "look for unfinished saves", e))?;
        if let Some(temporary) = beside {
            return Err(SaveError::OtherUnfinishedSave {
                path: target.given().into(),
                name: name.into(),
                temporary,
            });
        }
    }

    if found.len() as u64 == links {
        Ok(Search::All(found))
    } else {
        why.dedup();
        if why.is_empty() {
            why.push("the other names are not in the folders searched".into());
        }
        Ok(Search::Missing {
            found,
            why: why.join("; "),
        })
    }
}

/// Whether a folder entry is a name of the file.
fn is_the_file(entry: &std::fs::DirEntry, wanted: &Stamp) -> bool {
    // The listing already gives the file number here; elsewhere the file must
    // be opened (a listing's size can be out of date for a further name).
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirEntryExt;
        if entry.ino() != wanted.identity.1 {
            return false;
        }
    }
    stamp(&entry.path()).is_ok_and(|(s, _)| s.identity == wanted.identity)
}

// ============================================================
// Replacing the names
// ============================================================

/// Put the verified `copy` in place of the file under every name it has.
pub(crate) fn replace_all(
    target: &Target,
    copy: &mut Scratch,
    settings: &SaveSettings<'_>,
) -> Result<(), SaveError> {
    let path = target.given();
    target.check_not_changed()?;
    let links = target.links();
    let found = match find_names(target, links, copy.path(), settings)? {
        Search::All(found) => found,
        Search::Missing { found, why } => {
            return Err(SaveError::NamesNotAllFound {
                path: path.into(),
                expected: links,
                found,
                why,
            })
        }
    };
    fault::at(Step::Found).map_err(|e| io_error(path, "find the other names", e))?;
    recorded_save(target, copy, found, false, settings)
}

/// Publish the verified `copy` over a file with one name, on a drive that
/// cannot do it in one step.
pub(crate) fn replace_in_two_steps(
    target: &Target,
    copy: &mut Scratch,
    settings: &SaveSettings<'_>,
) -> Result<(), SaveError> {
    if !settings.two_step_publish {
        return Err(SaveError::NoOneStep {
            path: target.given().into(),
        });
    }
    target.check_not_changed()?;
    recorded_save(target, copy, vec![target.path().into()], true, settings)
}

/// Record the save, then replace every name. With `copy_itself`, the copy is
/// what is renamed over the one name; otherwise a further name of it is made
/// beside each.
fn recorded_save(
    target: &Target,
    copy: &mut Scratch,
    found: Vec<PathBuf>,
    copy_itself: bool,
    settings: &SaveSettings<'_>,
) -> Result<(), SaveError> {
    let path = target.given();
    let old = target.stamp();
    let (new, _) = stamp(copy.path()).map_err(|e| io_error(path, "read the temporary copy", e))?;
    // A record tells the old file from the new one by identity.
    if old.identity == (0, 0) || new.identity == (0, 0) || old.identity == new.identity {
        return Err(target.refusal(
            "its drive cannot swap a file in one step and cannot tell files apart, \
             so a save in two steps could not be repaired after a crash",
        ));
    }
    let Some(journal) = settings.journal else {
        return Err(SaveError::NoRecordStore {
            path: path.into(),
            names: found.len() as u64,
        });
    };

    // Reserve every temporary name before anything is recorded.
    let reserve = |name: &Path| -> io::Result<Scratch> {
        let own = name.file_name().unwrap_or_default();
        Scratch::new(folder_of(name), Kind::Link, own)
    };
    let mut held: Vec<(Option<Scratch>, Scratch)> = Vec::new();
    for name in &found {
        let pair = match copy_itself {
            true => reserve(name).map(|old| (None, old)),
            false => reserve(name).and_then(|new| Ok((Some(new), reserve(name)?))),
        };
        held.push(pair.map_err(|e| SaveError::links(path, name, e))?);
    }
    let record = LinkRecord {
        id: copy
            .path()
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned(),
        target: path.into(),
        old,
        new,
        copy: copy.path().into(),
        names: found
            .into_iter()
            .zip(&held)
            .map(|(path, (new, old))| Name {
                path,
                new: new.as_ref().map_or(copy.path(), Scratch::path).into(),
                old: old.path().into(),
            })
            .collect(),
        hold: target.hold_name().map(Into::into),
        content: target.expected_content(),
    };
    journal
        .save(&record)
        .map_err(|e| io_error(path, "store the record of the save", e))?;
    fault::at(Step::Recorded).map_err(|e| io_error(path, "store the record of the save", e))?;

    // Before any name changes: mark every reserved name, so that every app can
    // see this save is unfinished.
    let note = format!("unfinished save {} of {}\n", record.id, path.display());
    for scratch in held
        .iter_mut()
        .flat_map(|(new, old)| new.iter_mut().chain(std::iter::once(old)))
    {
        if let Err(e) = scratch.mark(&note) {
            // Nothing has changed: give the save up.
            let _ = journal.remove(&record.id);
            return Err(io_error(path, "mark the save as under way", e));
        }
    }

    let mut scratches: Vec<&mut Scratch> = held
        .iter_mut()
        .flat_map(|(new, old)| new.iter_mut().chain(std::iter::once(old)))
        .collect();
    scratches.push(copy);
    // From here the temporaries stay unless this decides otherwise.
    for scratch in &mut scratches {
        scratch.keep();
    }
    let outcome = swap(&record, settings);
    settle(journal, &record, &mut scratches, outcome)
}

/// Remove the temporaries and the record, unless the save is left unfinished.
fn settle(
    journal: &dyn LinkJournal,
    record: &LinkRecord,
    scratches: &mut [&mut Scratch],
    outcome: Result<(), SaveError>,
) -> Result<(), SaveError> {
    if matches!(outcome, Err(SaveError::Incomplete { .. })) {
        return outcome;
    }
    // Never remove a temporary while a name it could restore is missing.
    if let Some(name) = record.names.iter().find(|n| is_missing_but_kept(n)) {
        let reason = match &outcome {
            Ok(()) => "a name is missing".to_string(),
            Err(e) => e.to_string(),
        };
        let repair = format!("{} is missing", name.path.display());
        return Err(incomplete(record, reason, repair));
    }
    for scratch in scratches.iter_mut() {
        scratch.discard();
        let _ = std::fs::remove_file(scratch.path());
    }
    // Removing the record last: a crash before this leaves nothing to do.
    let _ = fault::at(Step::Tidied);
    if let Err(e) = journal.remove(&record.id) {
        log::warn!("The record of a finished save was not removed: {e}");
    }
    outcome
}

fn holds(path: &Path, file: &Stamp) -> bool {
    stamp(path).is_ok_and(|(s, _)| s.identity == file.identity)
}

fn is_gone(path: &Path) -> bool {
    matches!(path.symlink_metadata(), Err(e) if e.kind() == io::ErrorKind::NotFound)
}

/// A name that is missing while its old file waits beside it: moved aside and
/// not yet put back or replaced. (A name another program deleted before we
/// touched it has nothing waiting.)
fn is_missing_but_kept(name: &Name) -> bool {
    is_gone(&name.path) && !is_gone(&name.old)
}

fn incomplete(record: &LinkRecord, reason: String, repair: String) -> SaveError {
    let (updated, not_updated) = record
        .names
        .iter()
        .map(|n| n.path.clone())
        .partition(|p| holds(p, &record.new));
    SaveError::Incomplete {
        path: record.target.clone(),
        reason,
        repair,
        updated,
        not_updated,
    }
}

/// Whether a rename over an existing file failed because the drive cannot do
/// that at all.
pub(crate) fn cannot_replace(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::Unsupported | io::ErrorKind::AlreadyExists
    )
}

enum PublishError {
    Io(io::Error),
    NoOneStep,
    /// The file to be replaced no longer holds the expected content.
    Changed,
}

impl From<io::Error> for PublishError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

/// Whether the file at `path` may still be replaced, as far as its content
/// goes.
fn still_holds(content: Option<Content>, path: &Path) -> io::Result<bool> {
    content.map_or(Ok(true), |c| companion::holds_content(path, c))
}

/// Put `from` in place of `to`: in one rename where the drive can; otherwise,
/// if allowed, by moving `to` to `aside` first. A good file is at `to` or at
/// `aside` at every moment.
fn publish(
    index: usize,
    from: &Path,
    to: &Path,
    aside: &Path,
    content: Option<Content>,
    settings: &SaveSettings<'_>,
) -> Result<(), PublishError> {
    let one_step = fault::at(Step::Swap(index)).and_then(|()| std::fs::rename(from, to));
    let Err(error) = one_step else {
        return Ok(());
    };
    if !cannot_replace(&error) || is_gone(from) || is_gone(to) {
        return Err(error.into());
    }
    if !settings.two_step_publish {
        return Err(PublishError::NoOneStep);
    }
    let volume = stamp(from).map_or(0, |(s, _)| s.identity.0);
    settings.warn(volume, SaveWarning::TwoStepPublish { path: to.into() });
    if !is_gone(aside) {
        // Already a further name of the same file, which `to` then holds.
        match (stamp(aside), stamp(to)) {
            (Ok((a, _)), Ok((t, _))) if a.identity == t.identity => std::fs::remove_file(aside)?,
            _ => return Err(error.into()),
        }
    }
    if !still_holds(content, to)? {
        return Err(PublishError::Changed);
    }
    std::fs::rename(to, aside)?;
    flush_folder(folder_of(to));
    let second = || -> Result<(), PublishError> {
        fault::at(Step::Aside(index))?;
        // Changed by way of an open handle, or the name given to a new file.
        if !still_holds(content, aside)? || (content.is_some() && !is_gone(to)) {
            return Err(PublishError::Changed);
        }
        std::fs::rename(from, to)?;
        Ok(())
    };
    if let Err(second) = second() {
        // Put the name straight back; if this fails the record repairs it.
        if is_gone(to) {
            fault::at(Step::Restore(index))?;
            std::fs::rename(aside, to)?;
        }
        return Err(second);
    }
    Ok(())
}

/// Replace every name still holding the old file. On a failure, put the old
/// file back on every name that holds the new one.
fn swap(record: &LinkRecord, settings: &SaveSettings<'_>) -> Result<(), SaveError> {
    let path = record.target.as_path();
    let remaining: Vec<usize> = (0..record.names.len())
        .filter(|&i| !holds(&record.names[i].path, &record.new))
        .collect();

    let attempt = || -> Result<(), SaveError> {
        // Every further name first, so that a refusal changes nothing.
        for &i in &remaining {
            let name = &record.names[i];
            if holds(&name.new, &record.new) {
                continue;
            }
            fault::at(Step::Link(i))
                .and_then(|()| std::fs::hard_link(&record.copy, &name.new))
                .map_err(|e| SaveError::links(path, &name.path, e))?;
            if !holds(&name.new, &record.new) {
                return Err(SaveError::links(
                    path,
                    &name.path,
                    io::Error::new(
                        io::ErrorKind::Unsupported,
                        "this drive did not make a real hard link",
                    ),
                ));
            }
        }
        for (done, &i) in remaining.iter().enumerate() {
            let name = &record.names[i];
            // Names of the old file that are our own.
            let spare = record
                .names
                .iter()
                .filter(|n| holds(&n.old, &record.old))
                .count();
            let left = (remaining.len() - done + spare) as u64;
            fault::at(Step::Rename(i)).map_err(|e| io_error(path, "swap the new file in", e))?;
            // Just before the rename: still the old file, unchanged, with no
            // name we do not know of (where the drive can count them).
            match stamp(&name.path) {
                Ok((now, links))
                    if now == record.old && (links == 0 || links == left + record.hold_links()) => {
                }
                Ok(_) => return Err(SaveError::Changed { path: path.into() }),
                Err(e) => return Err(io_error(path, "check a name of the file", e)),
            }
            // A length and a time do not show every change.
            if !still_holds(record.content, &name.path)
                .map_err(|e| io_error(path, "read a name of the file", e))?
            {
                return Err(SaveError::Changed { path: path.into() });
            }
            publish(
                i,
                &name.new,
                &name.path,
                &name.old,
                record.content,
                settings,
            )
            .map_err(|e| match e {
                PublishError::Changed => SaveError::Changed { path: path.into() },
                PublishError::Io(e) => io_error(path, "swap the new file in", e),
                PublishError::NoOneStep => SaveError::NoOneStep { path: path.into() },
            })?;
            flush_folder(folder_of(&name.path));
            fault::at(Step::Renamed(i)).map_err(|e| io_error(path, "swap the new file in", e))?;
        }
        fault::at(Step::Swapped).map_err(|e| io_error(path, "finish the save", e))
    };

    let Err(error) = attempt() else {
        return Ok(());
    };
    // Every name replaced: the save happened.
    if record.names.iter().all(|n| holds(&n.path, &record.new)) {
        return Ok(());
    }
    match restore(record, settings) {
        Ok(()) => Err(error),
        Err(repair) => Err(incomplete(record, error.to_string(), repair)),
    }
}

/// Put back every name that was moved aside and not replaced.
fn restore_missing(record: &LinkRecord) -> Result<(), String> {
    for (i, name) in record.names.iter().enumerate() {
        if is_gone(&name.path) && holds(&name.old, &record.old) {
            fault::at(Step::Restore(i)).map_err(|e| e.to_string())?;
            std::fs::rename(&name.old, &name.path).map_err(|e| e.to_string())?;
            flush_folder(folder_of(&name.path));
        }
    }
    Ok(())
}

/// Put the old file back on every name that holds the new one.
fn restore(record: &LinkRecord, settings: &SaveSettings<'_>) -> Result<(), String> {
    restore_missing(record)?;
    for (i, name) in record.names.iter().enumerate() {
        if !holds(&name.path, &record.new) {
            continue;
        }
        fault::at(Step::Restore(i)).map_err(|e| e.to_string())?;
        if !holds(&name.old, &record.old) {
            let source = record
                .names
                .iter()
                .flat_map(|n| [&n.path, &n.old])
                .find(|p| holds(p, &record.old))
                .ok_or("no name holds the old file any more")?;
            std::fs::hard_link(source, &name.old).map_err(|e| e.to_string())?;
        }
        // Just before the rename: still our new file.
        if !holds(&name.path, &record.new) {
            continue;
        }
        publish(i, &name.old, &name.path, &name.new, None, settings).map_err(|e| match e {
            PublishError::Io(e) => e.to_string(),
            PublishError::Changed => "the file changed".into(),
            PublishError::NoOneStep => "the drive cannot swap a file in one step".into(),
        })?;
        flush_folder(folder_of(&name.path));
    }
    match record.names.iter().find(|n| is_missing_but_kept(n)) {
        Some(name) => Err(format!("{} is missing", name.path.display())),
        None => Ok(()),
    }
}

pub(crate) fn flush_folder(folder: &Path) {
    // Makes a rename durable where the system allows it. The rename has
    // happened, so a failure here is not a failed save.
    #[cfg(unix)]
    if let Err(e) = std::fs::File::open(folder).and_then(|f| f.sync_all()) {
        log::debug!("Could not flush folder {}: {e}", folder.display());
    }
    #[cfg(not(unix))]
    let _ = folder;
}

// ============================================================
// Finishing later
// ============================================================

/// Sole use of an unfinished save: both files locked and the temporaries held.
struct Claimed<'a> {
    journal: &'a dyn LinkJournal,
    held: Vec<Scratch>,
    _locks: Vec<FileLock>,
}

/// Lock the old and the new file, check the record is still stored and take
/// its temporaries. `None`: someone else has finished it.
fn claim<'a>(
    record: &LinkRecord,
    settings: &SaveSettings<'a>,
) -> Result<Option<Claimed<'a>>, SaveError> {
    let path = record.target.as_path();
    let mismatch = |reason: &str| SaveError::RecordMismatch {
        path: path.into(),
        reason: reason.into(),
    };
    let Some(journal) = settings.journal else {
        return Err(mismatch("there is no record store"));
    };
    if !record.is_well_formed() {
        return Err(mismatch("the record is not one this library wrote"));
    }
    // The old file first, then the new one, as a save takes them.
    let mut locks: Vec<FileLock> = Vec::new();
    for identity in [record.old.identity, record.new.identity] {
        let holder = record
            .names()
            .chain(record.temporaries())
            .find(|p| stamp(p).is_ok_and(|(s, _)| s.identity == identity));
        if let Some(holder) = holder {
            match lock::acquire(holder, identity, settings, path)? {
                Some(lock) => {
                    // As for a save: several names are never changed unlocked.
                    if let Some(reason) = lock.unsupported() {
                        if record.names.len() > 1 {
                            return Err(SaveError::CannotLock {
                                path: path.into(),
                                names: record.names.len() as u64,
                                reason: reason.into(),
                            });
                        }
                    }
                    locks.push(lock);
                }
                None => return Err(SaveError::Changed { path: path.into() }),
            }
        }
    }
    // Read again now that nobody else can be working on it.
    let stored = journal
        .records()
        .map_err(|e| io_error(path, "read the records of earlier saves", e))?;
    if !stored.iter().any(|r| r.id == record.id) {
        return Ok(None);
    }
    let mut held: Vec<Scratch> = Vec::new();
    for temporary in record.temporaries() {
        if held.iter().any(|s| s.path() == temporary) {
            continue;
        }
        // Waited for, as the file locks are: a lock can linger for a moment,
        // for example in a program this one has just started.
        let started = Instant::now();
        loop {
            match Scratch::adopt(temporary) {
                Ok(Some(scratch)) => {
                    held.push(scratch);
                    break;
                }
                Ok(None) if started.elapsed() < settings.lock_wait => {
                    std::thread::sleep(Duration::from_millis(5));
                }
                Ok(None) => return Err(SaveError::Busy { path: path.into() }),
                Err(e) => return Err(io_error(path, "take over the unfinished save", e)),
            }
        }
    }
    // A save being worked on is marked, even if its marks were lost, so that no
    // other app takes the file if this process dies part-way.
    let note = format!("unfinished save {} of {}\n", record.id, path.display());
    for scratch in &mut held {
        if is_temporary(scratch.path(), Kind::Link) {
            scratch
                .mark(&note)
                .map_err(|e| io_error(path, "mark the save as under way", e))?;
        }
    }
    Ok(Some(Claimed {
        journal,
        held,
        _locks: locks,
    }))
}

/// A name that still holds the unchanged new file, to link from.
fn good_new_copy(record: &LinkRecord) -> Option<PathBuf> {
    record
        .temporaries()
        .chain(record.names())
        .find(|p| stamp(p).is_ok_and(|(s, _)| s == record.new))
        .map(Path::to_owned)
}

/// Make sure the temporary copy that further names are linked from is there.
fn ensure_copy(record: &LinkRecord, source: &Path) -> Result<(), String> {
    if holds(&record.copy, &record.new) {
        return Ok(());
    }
    if !is_gone(&record.copy) {
        return Err("the temporary copy was replaced".into());
    }
    std::fs::hard_link(source, &record.copy).map_err(|e| e.to_string())
}

/// How many names still hold the unchanged old file. An error if any name is
/// missing or holds something else, or the old file has a name the record does
/// not know: the save then no longer matches its record.
fn names_waiting(record: &LinkRecord) -> Result<usize, SaveError> {
    let path = record.target.as_path();
    let mismatch = |reason: String| SaveError::RecordMismatch {
        path: path.into(),
        reason,
    };
    let mut waiting = Vec::new();
    for name in &record.names {
        match stamp(&name.path) {
            Ok((now, links)) if now == record.old => waiting.push(links),
            Ok((now, _)) if now == record.new => {}
            Ok(_) => {
                return Err(mismatch(format!(
                    "{} holds a different or changed file",
                    name.path.display()
                )))
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                return Err(mismatch(format!("{} is missing", name.path.display())))
            }
            Err(e) => return Err(io_error(path, "check a name of the file", e)),
        }
    }
    if let Some(&links) = waiting.first() {
        let spare = record
            .names
            .iter()
            .filter(|n| holds(&n.old, &record.old))
            .count();
        if links != 0 && links != (waiting.len() + spare) as u64 + record.hold_links() {
            return Err(mismatch(
                "the old file has gained or lost a name since the save began".into(),
            ));
        }
    }
    Ok(waiting.len())
}

/// Finish one interrupted save from its record.
///
/// A name that was moved aside is put back first. Then every name must hold
/// either the unchanged old file or the new one, and the old file must have no
/// name the record does not know. Otherwise nothing more is changed and
/// [`SaveError::RecordMismatch`] says why; the record stays, for
/// [`force_finish_interrupted_save`] or [`discard_interrupted_save`].
pub fn finish_interrupted_save(
    record: &LinkRecord,
    settings: &SaveSettings<'_>,
) -> Result<Finished, SaveError> {
    let path = record.target.as_path();
    let mismatch = |reason: String| SaveError::RecordMismatch {
        path: path.into(),
        reason,
    };
    let Some(mut claimed) = claim(record, settings)? else {
        return Ok(Finished::AlreadyComplete);
    };
    restore_missing(record).map_err(|e| mismatch(format!("a name could not be put back: {e}")))?;

    let waiting = names_waiting(record)?;
    let mut result = Finished::AlreadyComplete;
    let mut outcome = Ok(());
    if waiting > 0 {
        match good_new_copy(record) {
            None => result = Finished::NothingChanged,
            Some(source) => {
                ensure_copy(record, &source).map_err(mismatch)?;
                result = Finished::Completed;
                outcome = swap(record, settings);
            }
        }
    }
    let mut all: Vec<&mut Scratch> = claimed.held.iter_mut().collect();
    settle(claimed.journal, record, &mut all, outcome).map(|()| result)
}

/// What closing an unfinished save left.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct Closed {
    /// Names holding the new file.
    pub updated: Vec<PathBuf>,
    /// Names holding anything else, or nothing.
    pub not_updated: Vec<PathBuf>,
    /// Temporary files kept because they may be the only good copy of
    /// something. Clean-up keeps them while that is so.
    pub kept: Vec<PathBuf>,
}

/// Remove the temporaries that lose nothing, and the record.
fn close(record: &LinkRecord, mut claimed: Claimed<'_>) -> Result<Closed, SaveError> {
    let path = record.target.as_path();
    // Put back any name still moved aside; if that fails, keep everything.
    restore_missing(record).map_err(|reason| SaveError::RecordMismatch {
        path: path.into(),
        reason,
    })?;
    let old_intact = record
        .names
        .iter()
        .all(|n| stamp(&n.path).is_ok_and(|(s, _)| s == record.old));
    let mut done = Closed::default();
    for scratch in &mut claimed.held {
        let Ok((content, _)) = stamp(scratch.path()) else {
            scratch.discard();
            continue;
        };
        // Held by a real name too, or our unused copy of an intact original.
        let lossless = record.names.iter().any(|n| holds(&n.path, &content))
            || (content.identity == record.new.identity && old_intact);
        if lossless {
            scratch.discard();
            let _ = std::fs::remove_file(scratch.path());
        } else {
            // Out of the way of later saves, but never removed here.
            let kept = scratch
                .set_aside()
                .map_err(|e| io_error(path, "set a kept file aside", e))?;
            done.kept.push(kept);
        }
    }
    (done.updated, done.not_updated) = record
        .names
        .iter()
        .map(|n| n.path.clone())
        .partition(|p| holds(p, &record.new));
    claimed
        .journal
        .remove(&record.id)
        .map_err(|e| io_error(path, "remove the record", e))?;
    Ok(done)
}

/// Give up an unfinished save, typically one that no longer matches its
/// record. No name is changed, except that one moved aside is put back.
/// Temporaries that may be the only good copy of something are kept and listed.
pub fn discard_interrupted_save(
    record: &LinkRecord,
    settings: &SaveSettings<'_>,
) -> Result<Closed, SaveError> {
    let Some(claimed) = claim(record, settings)? else {
        return Ok(Closed::default());
    };
    let path = record.target.as_path();
    restore_missing(record).map_err(|reason| SaveError::RecordMismatch {
        path: path.into(),
        reason,
    })?;
    // Giving up a save with some names replaced would leave the file under two
    // contents for good. While it can still be finished, it must be.
    let part_way =
        names_waiting(record).is_ok_and(|waiting| waiting > 0 && waiting < record.names.len());
    if part_way && good_new_copy(record).is_some() {
        return Err(SaveError::CanStillBeFinished { path: path.into() });
    }
    close(record, claimed)
}

/// Finish what can still be finished of a save that no longer matches its
/// record, then close it. Only names still holding the **unchanged** old file
/// get the new one; a name another program changed, replaced or removed is
/// left as it is.
pub fn force_finish_interrupted_save(
    record: &LinkRecord,
    settings: &SaveSettings<'_>,
) -> Result<Closed, SaveError> {
    let Some(claimed) = claim(record, settings)? else {
        return Ok(Closed::default());
    };
    let path = record.target.as_path();
    restore_missing(record).map_err(|reason| SaveError::RecordMismatch {
        path: path.into(),
        reason,
    })?;
    if let Some(source) = good_new_copy(record) {
        for (i, name) in record.names.iter().enumerate() {
            // Changed by its stamp or, where one is noted, its content.
            if !stamp(&name.path).is_ok_and(|(s, _)| s == record.old)
                || !still_holds(record.content, &name.path).unwrap_or(false)
            {
                continue;
            }
            if !holds(&name.new, &record.new) {
                ensure_copy(record, &source)
                    .and_then(|()| {
                        std::fs::hard_link(&record.copy, &name.new).map_err(|e| e.to_string())
                    })
                    .map_err(|reason| SaveError::RecordMismatch {
                        path: path.into(),
                        reason,
                    })?;
            }
            publish(
                i,
                &name.new,
                &name.path,
                &name.old,
                record.content,
                settings,
            )
            .map_err(|e| match e {
                PublishError::Changed => SaveError::Changed { path: path.into() },
                PublishError::Io(e) => io_error(path, "swap the new file in", e),
                PublishError::NoOneStep => SaveError::NoOneStep { path: path.into() },
            })?;
            flush_folder(folder_of(&name.path));
        }
    }
    close(record, claimed)
}

/// [`finish_interrupted_save`] for every record in the store. Call it at
/// start-up, before saving anything and before cleaning up.
pub fn finish_interrupted_saves(
    settings: &SaveSettings<'_>,
) -> io::Result<Vec<(LinkRecord, Result<Finished, SaveError>)>> {
    let Some(journal) = settings.journal else {
        return Ok(Vec::new());
    };
    Ok(journal
        .records()?
        .into_iter()
        .map(|record| {
            let result = finish_interrupted_save(&record, settings);
            (record, result)
        })
        .collect())
}

#[cfg(test)]
#[path = "hard_links_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "hard_links_kill_tests.rs"]
mod kill_tests;
