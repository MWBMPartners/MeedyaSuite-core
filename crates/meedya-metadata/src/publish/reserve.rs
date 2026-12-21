// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.
//
// Reserving a name (SAFE-FILE-WRITING rule L3).
//
// A drive that can neither rename nor link without overwriting cannot be told
// "only if the name is free". So the name is reserved first, in this order:
//
// 1. the file is built under a temporary name and checked (the caller);
// 2. the intention to reserve the final name is recorded, durably;
// 3. the name is created exclusively, as an empty placeholder (it fails if
//    anything stands there, a shortcut included);
// 4. the placeholder is locked as far as the system allows (Windows: a sharing
//    mode that lets nobody else open it; elsewhere the lock is advisory);
// 5. the placeholder's identity is recorded, durably;
// 6. immediately before the rename it is checked once more: still ours (the
//    same file), still empty, still not a shortcut;
// 7. the finished file is renamed over it (Windows: the lock is released first).
//
// If the name is taken, or the placeholder changed, nothing is overwritten and
// the clash rules apply. A crash may leave an empty placeholder at the final
// name. The next run removes it only if it is recorded, still empty and still
// ours. Where only the intention was recorded, ownership cannot be shown: the
// file is never removed automatically, the name counts as taken, and the person
// is told where it is and may ask for it to be removed, which is done only if
// it is still empty.
//
// What remains open: between the last check (6) and the rename (7) a program
// that ignores the lock could write into or replace the placeholder, and that
// change would be overwritten. On Windows the window is wider, because the lock
// is released first.

use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};

use super::one::{io_error, PublishError};
use super::settings::{PublishSettings, PublishWarning};
use super::write_journal::{FileIdentity, ReserveRecord, WriteJournal, WriteRecord};
use crate::fault::{self, Step};
use crate::fsx;

/// Publish `finished` as `final_name` by reserving the name first.
///
/// `id` is the id of the record stored for this publish; the intention
/// replaces that record.
pub(crate) fn publish_by_reservation(
    finished: &Path,
    finished_identity: FileIdentity,
    final_name: &Path,
    folder: &Path,
    id: &str,
    volume: u64,
    settings: &PublishSettings<'_>,
) -> Result<(), PublishError> {
    let refuse = |why: &str| PublishError::Refused {
        path: final_name.into(),
        why: why.into(),
    };
    if !settings.drive_limits.placeholder_publish {
        return Err(refuse(
            "this drive can neither rename nor link without overwriting, and reserving the name is switched off",
        ));
    }
    let Some(journal) = settings.journal else {
        return Err(refuse(
            "reserving a name needs a record store, so that a crash can be recovered",
        ));
    };
    let taken = || PublishError::NameTaken {
        path: final_name.into(),
    };
    let step =
        |at: Step, doing: &'static str| fault::at(at).map_err(|e| io_error(final_name, doing, e));
    let mut record = ReserveRecord {
        id: id.into(),
        temp: finished.into(),
        final_name: final_name.into(),
        finished: finished_identity,
        placeholder: None,
    };

    // 2. The intention, before anything stands at the name.
    journal
        .save(&WriteRecord::Reserve(record.clone()))
        .map_err(|e| io_error(final_name, "record the intention to reserve the name", e))?;
    step(Step::Intended, "reserve the name")?;

    // 3. Exclusive creation.
    let placeholder = match fsx::create_exclusive(final_name) {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
            // Nothing of ours stands there.
            let _ = journal.remove(id);
            return Err(taken());
        }
        Err(e) if e.kind() == io::ErrorKind::Unsupported => {
            let _ = journal.remove(id);
            return Err(refuse(
                "this drive cannot create a file exclusively, so a name cannot be reserved",
            ));
        }
        Err(e) => return Err(io_error(final_name, "create the placeholder", e)),
    };
    step(Step::PlaceholderMade, "reserve the name")?;

    // 4. The lock, as far as the system allows. Another program holding a lock
    // on a file we have just created means it is not what we made.
    match fsx::lock_placeholder(&placeholder) {
        Ok(true) => {}
        Ok(false) => {
            // Someone else holds a lock on what we just made: it is not what
            // we made, or they share it. Our own empty placeholder, if it is
            // still ours, does not stay behind blocking the name.
            let ours = fsx::identity_of(&placeholder).map(FileIdentity::from);
            drop(placeholder);
            if let Ok(ours) = ours {
                remove_if_ours(final_name, ours);
            }
            let _ = journal.remove(id);
            return Err(taken());
        }
        // A drive that cannot lock: the placeholder still works, unlocked.
        Err(e) => log::debug!("could not lock {}: {e}", final_name.display()),
    }
    step(Step::PlaceholderLocked, "reserve the name")?;

    // 5. Whose it is.
    let ours = fsx::identity_of(&placeholder)
        .map(FileIdentity::from)
        .map_err(|e| io_error(final_name, "read the placeholder's identity", e))?;
    record.placeholder = Some(ours);
    if let Err(e) = journal.save(&WriteRecord::Reserve(record.clone())) {
        // Without a record of whose it is, a crash would leave it for good.
        remove_if_ours(final_name, ours);
        return Err(io_error(final_name, "record the placeholder", e));
    }
    step(Step::PlaceholderRecorded, "reserve the name")?;

    // 6. The last check, as late as possible.
    if !still_ours_and_empty(final_name, ours) {
        // Changed by someone: nothing of ours stands there any more.
        let _ = journal.remove(id);
        return Err(taken());
    }
    step(Step::PlaceholderChecked, "reserve the name")?;

    // 7. The rename. Windows: the lock goes first, the handle with it.
    #[cfg(windows)]
    drop(placeholder);
    let renamed = std::fs::rename(finished, final_name);
    #[cfg(not(windows))]
    drop(placeholder);
    if let Err(e) = renamed {
        remove_if_ours(final_name, ours);
        let _ = journal.remove(id);
        return Err(io_error(
            final_name,
            "rename the file over its placeholder",
            e,
        ));
    }
    settings.warn(
        volume,
        PublishWarning::PublishedByReservation {
            folder: folder.into(),
        },
    );
    Ok(())
}

/// Whether `path` is still the empty file we made.
fn still_ours_and_empty(path: &Path, ours: FileIdentity) -> bool {
    let Ok(metadata) = path.symlink_metadata() else {
        return false;
    };
    metadata.is_file()
        && metadata.len() == 0
        && fsx::identity_at(path).is_ok_and(|id| FileIdentity::from(id) == ours)
}

/// Remove the placeholder, only if it is still ours and empty.
fn remove_if_ours(path: &Path, ours: FileIdentity) {
    if still_ours_and_empty(path, ours) {
        let _ = std::fs::remove_file(path);
    }
}

/// What start-up recovery found of a reservation.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Recovery {
    /// The finished file has its final name: the publish had completed.
    Published { final_name: PathBuf },
    /// An empty placeholder of ours, recorded, was removed. The finished file
    /// is still at `finished`, unpublished.
    PlaceholderRemoved {
        final_name: PathBuf,
        finished: PathBuf,
    },
    /// An empty file stands at the final name, and only the intention to
    /// reserve it was recorded: it cannot be shown to be ours, so it is not
    /// removed, the name counts as taken, and the person is told where it is.
    /// [`remove_placeholder_on_request`] removes it if the person asks.
    PlaceholderNeedsPerson {
        final_name: PathBuf,
        finished: PathBuf,
    },
    /// Our placeholder was written to, or something else now stands at the
    /// name. It is left exactly as it is.
    NameTakenByOthers {
        final_name: PathBuf,
        finished: PathBuf,
    },
    /// The crash came before anything stood at the name: nothing to clean up.
    NothingToClean { final_name: PathBuf },
    /// What stands at the name could not be looked at (a permission or a drive
    /// fault, not "not found"). The record stays, and nothing is removed.
    Unreadable { final_name: PathBuf, why: String },
}

/// Finish or undo every reservation a crash interrupted, never overwriting and
/// never removing what cannot be shown to be ours and empty. Run it before any
/// new publish (rule A13).
pub fn recover_reservations(journal: &dyn WriteJournal) -> io::Result<Vec<Recovery>> {
    recover_reservations_with(journal, &|path| {
        fsx::identity_at(path).ok().map(FileIdentity::from)
    })
}

/// [`recover_reservations`] with the way a file's identity is read given, so
/// that a drive that gives no file numbers can be tested.
pub(super) fn recover_reservations_with(
    journal: &dyn WriteJournal,
    identity_at: &dyn Fn(&Path) -> Option<FileIdentity>,
) -> io::Result<Vec<Recovery>> {
    let mut report = Vec::new();
    for record in journal.records()? {
        let WriteRecord::Reserve(record) = record else {
            continue;
        };
        let final_name = record.final_name.clone();
        let finished = record.temp.clone();
        let found = final_name.symlink_metadata();
        let at_name = identity_at(&final_name);
        // A drive that gives no file numbers (FAT, exFAT, some network drives)
        // answers (0, 0) or the same number for everything: identity alone then
        // proves nothing.
        let trusted = |id: FileIdentity| id.file != 0;
        let outcome = match (&found, record.placeholder) {
            (Err(e), _) if e.kind() == io::ErrorKind::NotFound => {
                Recovery::NothingToClean { final_name }
            }
            (Err(e), _) => {
                // Only a definite "not found" means nothing is there.
                report.push(Recovery::Unreadable {
                    final_name,
                    why: e.to_string(),
                });
                continue;
            }
            // The rename happened.
            (Ok(_), _) if trusted(record.finished) && at_name == Some(record.finished) => {
                Recovery::Published { final_name }
            }
            // Ours by identity; or, where the drive gives no usable identity,
            // an empty file at the name with our placeholder recorded (the
            // record is written only after we made and locked it).
            (Ok(m), Some(ours))
                if m.is_file()
                    && ((trusted(ours) && at_name == Some(ours))
                        || (!trusted(ours) && m.len() == 0)) =>
            {
                if m.len() == 0 {
                    if let Err(e) = std::fs::remove_file(&final_name) {
                        // Left as it is; the record stays for the next start.
                        report.push(Recovery::Unreadable {
                            final_name,
                            why: format!("could not remove the placeholder: {e}"),
                        });
                        continue;
                    }
                    Recovery::PlaceholderRemoved {
                        final_name,
                        finished,
                    }
                } else {
                    Recovery::NameTakenByOthers {
                        final_name,
                        finished,
                    }
                }
            }
            // Only the intention: whose it is cannot be shown.
            (Ok(m), None) if m.is_file() && m.len() == 0 => {
                // The record stays until the person asks, or the name changes.
                report.push(Recovery::PlaceholderNeedsPerson {
                    final_name,
                    finished,
                });
                continue;
            }
            (Ok(_), _) => Recovery::NameTakenByOthers {
                final_name,
                finished,
            },
        };
        match journal.remove(&record.id) {
            Ok(()) => report.push(outcome),
            Err(e) => report.push(Recovery::Unreadable {
                final_name: record.final_name.clone(),
                why: format!("could not remove its record: {e}"),
            }),
        }
    }
    Ok(report)
}

/// Remove an empty file the person has asked to be removed: the placeholder
/// that [`Recovery::PlaceholderNeedsPerson`] reported. Only a plain file that is
/// still empty is removed. Returns whether it was.
pub fn remove_placeholder_on_request(
    final_name: &Path,
    journal: &dyn WriteJournal,
) -> io::Result<bool> {
    let removable = final_name
        .symlink_metadata()
        .is_ok_and(|m| m.is_file() && m.len() == 0);
    if removable {
        // Another process could write to it between the look and the removal;
        // that cannot be closed here (the same window as rule L3).
        File::open(final_name)?;
        std::fs::remove_file(final_name)?;
    }
    for record in journal.records()? {
        if matches!(&record, WriteRecord::Reserve(r) if r.final_name == final_name) {
            journal.remove(record.id())?;
        }
    }
    Ok(removable)
}
