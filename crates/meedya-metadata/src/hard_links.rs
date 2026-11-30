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

use serde::{Deserialize, Serialize};

use crate::fault::{self, Step};
use crate::leftovers::{folder_of, is_ours, is_temporary, stored_name, Kind, Scratch};
use crate::safe_save::{folder_identity, io_error, stamp, SaveError, Stamp, Target};
use crate::save_settings::SaveSettings;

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
}

impl LinkRecord {
    pub fn id(&self) -> &str {
        &self.id
    }

    /// The path the save was asked for.
    pub fn target(&self) -> &Path {
        &self.target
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
    fn is_well_formed(&self) -> bool {
        is_temporary(&self.copy, Kind::Copy)
            && !self.names.is_empty()
            && self.names.iter().all(|n| {
                let beside =
                    |p: &Path| is_temporary(p, Kind::Link) && folder_of(p) == folder_of(&n.path);
                beside(&n.new) && beside(&n.old) && n.new != n.old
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
            } else if kind.is_file() && is_the_file(&entry, &wanted) {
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
    let old = target.stamp();
    let (new, _) = stamp(copy.path()).map_err(|e| io_error(path, "read the temporary copy", e))?;
    target.check_not_changed()?;

    let links = target.links();
    let found = match find_names(target, links, settings)? {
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
    let Some(journal) = settings.journal else {
        return Err(SaveError::NoRecordStore {
            path: path.into(),
            names: links,
        });
    };

    // Reserve every temporary name before anything is recorded.
    let reserve = |name: &Path| -> io::Result<Scratch> {
        let own = name.file_name().unwrap_or_default();
        Scratch::new(folder_of(name), Kind::Link, own)
    };
    let mut held: Vec<(Scratch, Scratch)> = Vec::new();
    for name in &found {
        let pair = reserve(name).and_then(|new| Ok((new, reserve(name)?)));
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
                new: new.path().into(),
                old: old.path().into(),
            })
            .collect(),
    };
    journal
        .save(&record)
        .map_err(|e| io_error(path, "store the record of the save", e))?;
    fault::at(Step::Recorded).map_err(|e| io_error(path, "store the record of the save", e))?;

    let mut scratches: Vec<&mut Scratch> =
        held.iter_mut().flat_map(|(new, old)| [new, old]).collect();
    scratches.push(copy);
    // From here the temporaries stay unless this decides otherwise.
    for scratch in &mut scratches {
        scratch.keep();
    }
    let outcome = swap(&record);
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

/// Replace every name still holding the old file. On a failure, put the old
/// file back on every name that holds the new one.
fn swap(record: &LinkRecord) -> Result<(), SaveError> {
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
        // Names of the old file that are our own.
        let spare = record
            .names
            .iter()
            .filter(|n| holds(&n.old, &record.old))
            .count();
        for (done, &i) in remaining.iter().enumerate() {
            let name = &record.names[i];
            let left = (remaining.len() - done + spare) as u64;
            fault::at(Step::Rename(i)).map_err(|e| io_error(path, "swap the new file in", e))?;
            // Just before the rename: still the old file, unchanged, with no
            // name we do not know of.
            match stamp(&name.path) {
                Ok((now, links)) if now == record.old && links == left => {}
                Ok(_) => return Err(SaveError::Changed { path: path.into() }),
                Err(e) => return Err(io_error(path, "check a name of the file", e)),
            }
            std::fs::rename(&name.new, &name.path)
                .map_err(|e| io_error(path, "swap the new file in", e))?;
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
    match restore(record) {
        Ok(()) => Err(error),
        Err(repair) => {
            let (updated, not_updated) = record
                .names
                .iter()
                .map(|n| n.path.clone())
                .partition(|p| holds(p, &record.new));
            Err(SaveError::Incomplete {
                path: path.into(),
                reason: error.to_string(),
                repair,
                updated,
                not_updated,
            })
        }
    }
}

/// Link every name that holds the new file back to the old one.
fn restore(record: &LinkRecord) -> Result<(), String> {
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
        std::fs::rename(&name.old, &name.path).map_err(|e| e.to_string())?;
        flush_folder(folder_of(&name.path));
    }
    Ok(())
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

/// Finish one interrupted hard-link save from its record.
///
/// Every name must hold either the unchanged old file or the new one, and the
/// old file must have no name the record does not know. Otherwise nothing is
/// changed and [`SaveError::RecordMismatch`] says why; the record stays.
pub fn finish_interrupted_save(
    record: &LinkRecord,
    settings: &SaveSettings<'_>,
) -> Result<Finished, SaveError> {
    let path = record.target.as_path();
    let mismatch = |reason: String| SaveError::RecordMismatch {
        path: path.into(),
        reason,
    };
    let Some(journal) = settings.journal else {
        return Err(mismatch("there is no record store".into()));
    };
    if !record.is_well_formed() {
        return Err(mismatch("the record is not one this library wrote".into()));
    }

    // Nobody else may be working on it.
    let mut held: Vec<Scratch> = Vec::new();
    for temporary in record.temporaries() {
        match Scratch::adopt(temporary) {
            Ok(Some(scratch)) => held.push(scratch),
            Ok(None) => {
                return Err(SaveError::Busy { path: path.into() });
            }
            Err(e) => return Err(io_error(path, "take over the unfinished save", e)),
        }
    }

    let mut waiting = Vec::new();
    for name in &record.names {
        match stamp(&name.path) {
            Ok((now, links)) if now == record.old => waiting.push((name, links)),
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

    let result = if waiting.is_empty() {
        Finished::AlreadyComplete
    } else {
        let spare = record
            .names
            .iter()
            .filter(|n| holds(&n.old, &record.old))
            .count();
        if waiting[0].1 != (waiting.len() + spare) as u64 {
            return Err(mismatch(
                "the old file has gained or lost a name since the save began".into(),
            ));
        }
        let new_exists = std::iter::once(&record.copy)
            .chain(record.names.iter().flat_map(|n| [&n.path, &n.new]))
            .find(|p| stamp(p).is_ok_and(|(s, _)| s == record.new))
            .cloned();
        match new_exists {
            None => Finished::NothingChanged,
            Some(source) => {
                if !holds(&record.copy, &record.new) {
                    if record.copy.symlink_metadata().is_ok() {
                        return Err(mismatch("the temporary copy was replaced".into()));
                    }
                    std::fs::hard_link(&source, &record.copy)
                        .map_err(|e| SaveError::links(path, &source, e))?;
                }
                let outcome = swap(record);
                let mut all: Vec<&mut Scratch> = held.iter_mut().collect();
                return settle(journal, record, &mut all, outcome).map(|()| Finished::Completed);
            }
        }
    };
    let mut all: Vec<&mut Scratch> = held.iter_mut().collect();
    settle(journal, record, &mut all, Ok(()))?;
    Ok(result)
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
