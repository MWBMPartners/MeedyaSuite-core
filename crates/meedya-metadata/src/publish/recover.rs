// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.
//
// One start-up recovery (SAFE-FILE-WRITING A12, A13, K5, L2, L3).
//
// Run `recover_all` once when the app starts, before any new saving, any
// publishing and any clean-up. It finishes or undoes whatever a crash left
// half done, in the order the standard needs, and never overwrites:
//
// 1. unfinished saves of existing files (`finish_interrupted_saves`), because
//    a hold of a file with several names rests on them;
// 2. reservations of names (rule L3): an empty placeholder of ours is removed;
//    one that cannot be shown to be ours is reported and left;
// 3. unfinished publishes (rule B4): the finished file is given its name, or
//    everything is kept if the name was taken meanwhile;
// 4. unfinished holds (rules K3 to K6): the replacement is completed (and the
//    holding period starts then, rule K7), or undone. A hold whose
//    replacement cannot be shown to be complete stays recorded and never
//    expires.
//
// A record this library cannot read is left exactly as it is and counted.
// Where the files do not show what happened, everything is kept and reported.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use super::hold::{fingerprint, now_seconds, HeldFile};
use super::one::{give_name, same_bytes, PublishError};
use super::reserve::{recover_reservations, Recovery};
use super::settings::PublishSettings;
use super::write_journal::{
    new_id, FileIdentity, HeldRecord, HoldMethod, HoldRecord, PublishRecord, WriteJournal,
    WriteRecord,
};
use crate::fsx::{self, NoReplace};
use crate::hard_links::{finish_interrupted_saves, Finished, LinkRecord};
use crate::leftovers::folder_of;
use crate::safe_save::{folder_identity, stamp, SaveError};
use crate::save_settings::SaveSettings;

static RECOVERED: AtomicBool = AtomicBool::new(false);

/// Whether `recover_all` has run in this process (even if it left a record it
/// could not settle: that is in its report).
pub fn has_recovered() -> bool {
    RECOVERED.load(Ordering::Relaxed)
}

/// Whether publishing now would break the rule that recovery comes first
/// (rule A13): a record store is in use and recovery has not been called.
/// Takes the flag so that a test can use its own.
pub(super) fn recovery_missing(has_record_store: bool, recovered: &AtomicBool) -> bool {
    has_record_store && !recovered.load(Ordering::Relaxed)
}

#[cfg(not(test))]
pub(super) fn recovery_missing_now(has_record_store: bool) -> bool {
    recovery_missing(has_record_store, &RECOVERED)
}

/// What recovery found of an unfinished publish.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum PublishRecovery {
    /// The finished file already had its final name; a second name left by a
    /// drive that links was removed.
    Published { final_name: PathBuf },
    /// The publish was finished now.
    Finished { final_name: PathBuf },
    /// The name was taken meanwhile. Nothing was overwritten: the other file
    /// and the finished file (still under `temp`) are both kept.
    NameTaken { final_name: PathBuf, temp: PathBuf },
    /// Neither the finished file nor the name is there: nothing to do.
    NothingLeft { final_name: PathBuf },
    /// The finished file is no longer the one recorded: left as it is.
    TempChanged { temp: PathBuf },
    /// The publish could not be finished now. The record stays.
    Failed { final_name: PathBuf, why: String },
}

/// What recovery found of an unfinished replacement (a hold).
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum HoldRecovery {
    /// The replacement had not happened: the original is where it was, and
    /// the extra copy or name made for holding it was removed (or the original
    /// was renamed back).
    Undone { final_name: PathBuf },
    /// The replacement is complete. It is recorded now, which starts the
    /// holding period.
    Completed { final_name: PathBuf, held: HeldFile },
    /// What the files show is not clear, or the name was taken meanwhile.
    /// Everything is kept; the hold stays recorded, never expires and is
    /// reported until a person looks at it.
    KeptEverything {
        final_name: PathBuf,
        hold_name: PathBuf,
        why: String,
    },
}

/// Everything `recover_all` did.
#[derive(Debug, Default)]
#[non_exhaustive]
pub struct RecoveryReport {
    pub saves: Vec<(LinkRecord, Result<Finished, SaveError>)>,
    pub reservations: Vec<Recovery>,
    pub publishes: Vec<PublishRecovery>,
    pub holds: Vec<HoldRecovery>,
    /// Records of a kind or version this library does not know. Left as they
    /// are; clean-up keeps the temporaries of new files while any exists.
    pub unknown_records: usize,
    /// Records whose recovery failed with an I/O error (the id and what went
    /// wrong). Each stays recorded and is tried again at the next start;
    /// recovery went on with the others. Recovery still counts as having
    /// run ([`has_recovered`]): the report says what is left.
    pub errors: Vec<RecoveryProblem>,
}

/// One record whose recovery could not be carried out.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct RecoveryProblem {
    pub record_id: String,
    pub why: String,
}

impl RecoveryReport {
    /// Whether anything was found that a person should be told about.
    pub fn needs_attention(&self) -> bool {
        self.unknown_records > 0
            || !self.errors.is_empty()
            || self.saves.iter().any(|(_, r)| r.is_err())
            || self.reservations.iter().any(|r| {
                !matches!(
                    r,
                    Recovery::Published { .. } | Recovery::NothingToClean { .. }
                )
            })
            || self.publishes.iter().any(|p| {
                !matches!(
                    p,
                    PublishRecovery::Published { .. }
                        | PublishRecovery::Finished { .. }
                        | PublishRecovery::NothingLeft { .. }
                )
            })
            || self
                .holds
                .iter()
                .any(|h| matches!(h, HoldRecovery::KeptEverything { .. }))
    }
}

/// Finish or undo everything a crash interrupted. Call it once at start-up,
/// before any save, publish or clean-up (rule A13).
///
/// `save.journal` is the store of saves of files with several names;
/// `journal` is the store of new-file writes. Either store that cannot be
/// read stops recovery with an error and changes nothing further.
pub fn recover_all(
    save: &SaveSettings<'_>,
    journal: &dyn WriteJournal,
    settings: &PublishSettings<'_>,
) -> io::Result<RecoveryReport> {
    let mut report = RecoveryReport {
        saves: finish_interrupted_saves(save)?,
        ..RecoveryReport::default()
    };
    report.reservations = recover_reservations(journal)?;
    // A save that could not be finished still decides what the original is:
    // a hold that rests on it must not be undone or removed meanwhile.
    let pending: Vec<&LinkRecord> = report
        .saves
        .iter()
        .filter(|(_, r)| r.is_err())
        .map(|(rec, _)| rec)
        .collect();
    let blocked = |r: &HoldRecord| {
        pending.iter().any(|rec| {
            rec.hold() == Some(r.hold_name.as_path())
                || rec.target() == r.final_name
                || rec.names().any(|n| n == r.final_name || n == r.original)
        })
    };
    let blocked_holds: Vec<String> = journal
        .records()?
        .iter()
        .filter_map(|r| match r {
            WriteRecord::Hold(h) if blocked(h) => Some(h.id.clone()),
            _ => None,
        })
        .collect();
    let mut records = journal.records()?;
    // Publishes before holds: finishing a hold by renaming publishes.
    records.sort_by_key(|r| matches!(r, WriteRecord::Hold(_)));
    for record in records {
        match record {
            WriteRecord::Publish(r) => match recover_publish(&r, journal, settings) {
                Ok(found) => report.publishes.push(found),
                Err(e) => report.errors.push(problem(&r.id, &e)),
            },
            WriteRecord::Hold(r) if blocked_holds.contains(&r.id) => {
                report.holds.push(kept(
                    &r,
                    "an unfinished save of the file is still recorded, so the held original stays",
                ));
            }
            WriteRecord::Hold(r) => match recover_hold(&r, journal, settings) {
                Ok(found) => report.holds.push(found),
                Err(e) => report.errors.push(problem(&r.id, &e)),
            },
            WriteRecord::Reserve(_) | WriteRecord::Held(_) => {}
            _ => report.unknown_records += 1,
        }
    }
    // Recovery has run: every record it could read was looked at. A record it
    // could not settle stays in the report and is tried again at the next
    // start; it must not make every later publish look as if recovery had
    // never been called.
    RECOVERED.store(true, Ordering::Relaxed);
    Ok(report)
}

fn problem(id: &str, error: &io::Error) -> RecoveryProblem {
    RecoveryProblem {
        record_id: id.into(),
        why: error.to_string(),
    }
}

fn identity(path: &Path) -> Option<FileIdentity> {
    fsx::identity_at(path).ok().map(FileIdentity::from)
}

fn recover_publish(
    record: &PublishRecord,
    journal: &dyn WriteJournal,
    settings: &PublishSettings<'_>,
) -> io::Result<PublishRecovery> {
    let (temp, final_name) = (&record.temp, &record.final_name);
    let (at_final, at_temp) = (identity(final_name), identity(temp));
    let outcome = match (at_final, at_temp) {
        (Some(found), second) if found == record.identity => {
            // A drive that links leaves the temporary name as a second name
            // of the same file: it goes, the content stays at its final name.
            if second == Some(record.identity) && temp != final_name {
                std::fs::remove_file(temp)?;
            }
            PublishRecovery::Published {
                final_name: final_name.clone(),
            }
        }
        (Some(_), _) => PublishRecovery::NameTaken {
            final_name: final_name.clone(),
            temp: temp.clone(),
        },
        (None, Some(found)) if found == record.identity => {
            let folder = folder_of(final_name);
            match give_name(
                temp,
                record.identity,
                final_name,
                folder,
                &record.id,
                settings,
            ) {
                Ok(_) => PublishRecovery::Finished {
                    final_name: final_name.clone(),
                },
                Err(PublishError::NameTaken { .. }) => PublishRecovery::NameTaken {
                    final_name: final_name.clone(),
                    temp: temp.clone(),
                },
                Err(e) => {
                    return Ok(PublishRecovery::Failed {
                        final_name: final_name.clone(),
                        why: e.to_string(),
                    })
                }
            }
        }
        (None, Some(_)) => PublishRecovery::TempChanged { temp: temp.clone() },
        (None, None) => PublishRecovery::NothingLeft {
            final_name: final_name.clone(),
        },
    };
    journal.remove(&record.id)?;
    Ok(outcome)
}

fn kept(record: &HoldRecord, why: &str) -> HoldRecovery {
    HoldRecovery::KeptEverything {
        final_name: record.final_name.clone(),
        hold_name: record.hold_name.clone(),
        why: why.into(),
    }
}

fn recover_hold(
    record: &HoldRecord,
    journal: &dyn WriteJournal,
    settings: &PublishSettings<'_>,
) -> io::Result<HoldRecovery> {
    let found = match record.method {
        HoldMethod::Link => recover_link_hold(record)?,
        HoldMethod::Rename => recover_rename_hold(record, settings)?,
        HoldMethod::Copy => recover_copy_hold(record)?,
    };
    match found {
        Step::Undone => {
            journal.remove(&record.id)?;
            Ok(HoldRecovery::Undone {
                final_name: record.final_name.clone(),
            })
        }
        Step::Completed => {
            let held = write_held(record, journal)?;
            journal.remove(&record.id)?;
            Ok(HoldRecovery::Completed {
                final_name: record.final_name.clone(),
                held,
            })
        }
        Step::Keep(why) => Ok(kept(record, &why)),
    }
}

enum Step {
    Undone,
    Completed,
    Keep(String),
}

/// Remove a name made for holding, only if it is one more name of the file at
/// `final_name` (so no content is lost) and still there.
fn remove_extra_name(hold: &Path, final_name: &Path) -> io::Result<bool> {
    let (Ok((h, names)), Ok((f, _))) = (stamp(hold), stamp(final_name)) else {
        return Ok(false);
    };
    if h.identity == f.identity && h.identity != (0, 0) && names >= 2 {
        std::fs::remove_file(hold)?;
        return Ok(true);
    }
    Ok(false)
}

/// Remove the new file's staging name if the final name already holds the same
/// bytes.
fn remove_new_temp_if_published(new_temp: &Path, final_name: &Path) {
    if new_temp != final_name
        && new_temp.exists()
        && same_bytes(new_temp, final_name).unwrap_or(false)
    {
        let _ = std::fs::remove_file(new_temp);
    }
}

fn recover_link_hold(record: &HoldRecord) -> io::Result<Step> {
    let (hold, final_name) = (&record.hold_name, &record.final_name);
    let hold_here = hold.symlink_metadata().is_ok();
    let final_here = final_name.symlink_metadata().is_ok();
    Ok(match (hold_here, final_here) {
        // Nothing was made yet, or it was made and undone.
        (false, true) if record.new_temp.exists() => Step::Undone,
        (false, _) => Step::Keep("the held name is missing".into()),
        (true, false) => Step::Keep("the final name is missing".into()),
        (true, true) => {
            let (h, f) = (identity(hold), identity(final_name));
            if h.is_some() && h == f {
                // Still the same file: the swap did not happen.
                if remove_extra_name(hold, final_name)? {
                    Step::Undone
                } else {
                    Step::Keep("the original and its hold name could not be told apart".into())
                }
            } else {
                // The final name holds a different file: the swap happened.
                remove_new_temp_if_published(&record.new_temp, final_name);
                Step::Completed
            }
        }
    })
}

/// A crash during the copy of the original leaves a half-made temporary in the
/// hold folder, which may be on a drive no clean-up looks at: remove it now
/// that the hold is being undone.
fn remove_partial_copy(record: &HoldRecord) {
    if let (Some(folder), Some(name)) = (record.hold_name.parent(), record.original.file_name()) {
        let _ = crate::leftovers::remove_partial_hold_copies(folder, name);
    }
}

fn recover_copy_hold(record: &HoldRecord) -> io::Result<Step> {
    let (hold, final_name) = (&record.hold_name, &record.final_name);
    if hold.symlink_metadata().is_err() {
        // The hold is recorded before its copy is made: a crash during the
        // copy leaves a record and no hold. The swap comes only after the
        // copy is complete, so with the original and the new file both still
        // there, nothing was changed.
        if final_name.symlink_metadata().is_ok() && record.new_temp.exists() {
            remove_partial_copy(record);
            return Ok(Step::Undone);
        }
        return Ok(Step::Keep("the held copy is missing".into()));
    }
    if final_name.symlink_metadata().is_err() {
        return Ok(Step::Keep("the final name is missing".into()));
    }
    if same_bytes(hold, final_name).unwrap_or(false) {
        // The original is still in place: the copy was only a spare.
        std::fs::remove_file(hold)?;
        remove_partial_copy(record);
        return Ok(Step::Undone);
    }
    if !record.new_temp.exists() || same_bytes(&record.new_temp, final_name).unwrap_or(false) {
        remove_new_temp_if_published(&record.new_temp, final_name);
        return Ok(Step::Completed);
    }
    Ok(Step::Keep(
        "the file at the final name is neither the original nor the new file".into(),
    ))
}

fn recover_rename_hold(record: &HoldRecord, settings: &PublishSettings<'_>) -> io::Result<Step> {
    let (hold, final_name, new_temp) = (&record.hold_name, &record.final_name, &record.new_temp);
    let hold_here = hold.symlink_metadata().is_ok();
    let final_here = final_name.symlink_metadata().is_ok();
    Ok(match (hold_here, final_here) {
        // The original never moved.
        (false, true) => Step::Undone,
        (false, false) => Step::Keep("neither the original nor the final name is there".into()),
        (true, false) => {
            // The original is held; give the new file its name, never over
            // anything. If that cannot be done, put the original back.
            if !new_temp.exists() {
                return Ok(match fsx::rename_no_replace(hold, final_name) {
                    Ok(NoReplace::Done) => Step::Undone,
                    _ => Step::Keep(
                        "the new file is gone and the original could not be put back".into(),
                    ),
                });
            }
            match super::publish_one(new_temp, final_name, &quiet(settings)) {
                Ok(done) => {
                    if done.copied_across_drives {
                        let _ = std::fs::remove_file(new_temp);
                    }
                    Step::Completed
                }
                Err(PublishError::NameTaken { .. }) => {
                    Step::Keep("the name was taken meanwhile".into())
                }
                Err(_) => match fsx::rename_no_replace(hold, final_name) {
                    Ok(NoReplace::Done) => Step::Undone,
                    _ => Step::Keep("the new file could not be published".into()),
                },
            }
        }
        (true, true) => {
            if !new_temp.exists() {
                Step::Completed
            } else if identity(new_temp) == identity(final_name) {
                // Published by a link; the staging name was not yet removed.
                let _ = std::fs::remove_file(new_temp);
                Step::Completed
            } else if same_bytes(new_temp, final_name).unwrap_or(false) {
                // Published by a copy from another drive: the staging file is
                // the same content under another identity. It is not "taken".
                remove_new_temp_if_published(new_temp, final_name);
                Step::Completed
            } else {
                Step::Keep("the name was taken meanwhile".into())
            }
        }
    })
}

/// The settings without a stop flag: what has begun is finished.
fn quiet<'a>(settings: &PublishSettings<'a>) -> PublishSettings<'a> {
    let mut inner = settings.clone();
    inner.cancel = None;
    inner
}

/// Record the completed replacement, which starts the holding period.
fn write_held(record: &HoldRecord, journal: &dyn WriteJournal) -> io::Result<HeldFile> {
    let final_name = &record.final_name;
    let new_identity = identity(final_name)
        .ok_or_else(|| io::Error::other("the new file's identity cannot be read"))?;
    let drive = record
        .hold_name
        .parent()
        .and_then(|folder| folder_identity(folder).ok())
        .map_or(0, |(volume, _)| volume);
    let id = new_id();
    let completed_at = now_seconds();
    journal.save(&WriteRecord::Held(HeldRecord {
        id: id.clone(),
        hold_name: record.hold_name.clone(),
        original_name: record.original.clone(),
        completed_at,
        new_identity,
        new_fingerprint: fingerprint(final_name)?,
        drive,
    }))?;
    Ok(HeldFile {
        record_id: id,
        hold_name: record.hold_name.clone(),
        original_name: record.original.clone(),
        method: record.method,
        completed_at,
        // The record does not say; assume so, which only makes a later undo
        // refuse rather than put back a single name.
        original_had_several_names: true,
    })
}
