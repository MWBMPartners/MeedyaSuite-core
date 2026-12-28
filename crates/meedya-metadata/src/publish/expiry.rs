// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.
//
// The end of a hold (SAFE-FILE-WRITING K7, K8, N3): expiry, the Trash, "delete
// now" and "put back".
//
// - The period starts when the replacement completed (the `Held` record). A
//   hold with no `Held` record never expires; it is reported.
// - Where the drive has a Trash, an expired file is moved there. If that fails
//   it is kept, the move is retried at the next call and the failure reported.
// - Where the drive positively has no Trash, an expired file is permanently
//   deleted ONLY after the app confirms, against the record, that the new file
//   is still there (same identity, same fingerprint) and passes at least the
//   default check. A check that could not run or ran lower is not a pass.
// - Where it is not known whether there is a Trash, the file is kept and the
//   move retried, as for a failed move.
// - The person's own "delete now" is allowed (N3).

use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use super::hold::fingerprint;
use super::numbering::{first_free_number, numbered};
use super::one::{publish_one, PublishError};
use super::settings::PublishSettings;
use super::write_journal::{HeldRecord, WriteJournal, WriteRecord};
use crate::fsx::{self, TrashKind};

/// The app's answer to "is the new file still there and good?".
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Confirmed {
    /// The new file is at its name and passes at least the default check.
    Yes,
    /// It is not, or its check could not run or ran lower than the default.
    No { why: String },
}

/// Whether the new file is still the one recorded: the same file (identity) with
/// the same content (fingerprint). The app adds its check on top of this.
pub fn new_file_unchanged(record: &HeldRecord) -> bool {
    fsx::identity_at(&record.original_name)
        .is_ok_and(|id| id == (record.new_identity.volume, record.new_identity.file))
        && fingerprint(&record.original_name).is_ok_and(|f| f == record.new_fingerprint)
}

/// How the app moves a file to the Trash.
pub type TrashMoveFn<'a> = dyn Fn(&Path) -> io::Result<()> + 'a;

/// How the library asks about the Trash and uses it. The defaults ask the
/// system; an app or a test may replace either.
#[derive(Default)]
#[non_exhaustive]
pub struct ExpirySettings<'a> {
    pub trash_kind: Option<&'a dyn Fn(&Path) -> TrashKind>,
    pub move_to_trash: Option<&'a TrashMoveFn<'a>>,
}

impl ExpirySettings<'_> {
    fn kind(&self, path: &Path) -> TrashKind {
        self.trash_kind
            .map_or_else(|| fsx::trash_kind(path), |f| f(path))
    }

    fn trash(&self, path: &Path) -> io::Result<()> {
        match self.move_to_trash {
            Some(f) => f(path),
            None => system_trash(path),
        }
    }
}

/// Move a file to the system's Trash. On macOS the system's own file manager
/// call is used, not Finder through a script: it asks nothing of the person
/// and needs no permission to control another program.
fn system_trash(path: &Path) -> io::Result<()> {
    #[cfg_attr(not(target_os = "macos"), allow(unused_mut))]
    let mut context = trash::TrashContext::default();
    #[cfg(target_os = "macos")]
    {
        use trash::macos::{DeleteMethod, TrashContextExtMacos};
        context.set_delete_method(DeleteMethod::NsFileManager);
    }
    context.delete(path).map_err(io::Error::other)
}

/// Why a due file was kept.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum KeepWhy {
    /// Moving it to the Trash failed; it will be tried again.
    TrashFailed(String),
    /// It is not known whether the drive has a Trash; treated as a failed move.
    TrashUnknown,
    /// No Trash, and the new file could not be confirmed (K7): the person is
    /// warned.
    NewFileNotConfirmed(String),
    /// No Trash, and the new file is no longer the one that was recorded (it
    /// was edited, replaced or removed since): the held original may be the
    /// only good copy. It is NOT deleted and NOT tried again silently on every
    /// call as if nothing were wrong: it is reported here each time until the
    /// person decides, with [`delete_held_now`] or [`put_back`] (decision 048).
    NewFileChanged,
    /// What stands at the held name could not be looked at (a permission or a
    /// drive fault, not "not found"). Nothing is removed and the record stays.
    Unreadable(String),
}

impl KeepWhy {
    /// Whether only the person can settle this hold: waiting does not help.
    pub fn needs_person(&self) -> bool {
        matches!(self, Self::NewFileNotConfirmed(_) | Self::NewFileChanged)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Kept {
    pub record_id: String,
    pub hold_name: PathBuf,
    pub why: KeepWhy,
}

/// A hold whose replacement never completed.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct IncompleteHold {
    pub record_id: String,
    pub hold_name: PathBuf,
    pub original: PathBuf,
}

/// What `expire_holds` did.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
#[non_exhaustive]
pub struct ExpiryReport {
    pub trashed: Vec<PathBuf>,
    pub deleted: Vec<PathBuf>,
    /// The held file was already gone; its record was removed.
    pub gone: Vec<PathBuf>,
    pub kept: Vec<Kept>,
    pub incomplete: Vec<IncompleteHold>,
    /// Holds still within their period.
    pub not_due: usize,
}

/// Deal with every hold whose period has ended. `now` is seconds since 1
/// January 1970. A period of zero is allowed.
pub fn expire_holds(
    journal: &dyn WriteJournal,
    now: i64,
    period: Duration,
    confirm: &dyn Fn(&HeldRecord) -> Confirmed,
    settings: &ExpirySettings<'_>,
) -> io::Result<ExpiryReport> {
    let mut report = ExpiryReport::default();
    let period = i64::try_from(period.as_secs()).unwrap_or(i64::MAX);
    for record in journal.records()? {
        match record {
            WriteRecord::Hold(hold) => report.incomplete.push(IncompleteHold {
                record_id: hold.id,
                hold_name: hold.hold_name,
                original: hold.original,
            }),
            WriteRecord::Held(held) => {
                if now < held.completed_at.saturating_add(period) {
                    report.not_due += 1;
                    continue;
                }
                expire_one(journal, &held, confirm, settings, &mut report);
            }
            _ => {}
        }
    }
    Ok(report)
}

fn expire_one(
    journal: &dyn WriteJournal,
    held: &HeldRecord,
    confirm: &dyn Fn(&HeldRecord) -> Confirmed,
    settings: &ExpirySettings<'_>,
    report: &mut ExpiryReport,
) {
    let name = held.hold_name.as_path();
    let keep = |why: KeepWhy| Kept {
        record_id: held.id.clone(),
        hold_name: name.into(),
        why,
    };
    match name.symlink_metadata() {
        Ok(_) => {}
        // Only a definite "not found" means it is gone.
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            let _ = journal.remove(&held.id);
            report.gone.push(name.into());
            return;
        }
        Err(e) => {
            report.kept.push(keep(KeepWhy::Unreadable(e.to_string())));
            return;
        }
    }
    match settings.kind(name) {
        TrashKind::Available => match settings.trash(name) {
            Ok(()) => {
                let _ = journal.remove(&held.id);
                report.trashed.push(name.into());
            }
            Err(e) => report.kept.push(keep(KeepWhy::TrashFailed(e.to_string()))),
        },
        TrashKind::None => match confirm(held) {
            Confirmed::Yes if new_file_unchanged(held) => match std::fs::remove_file(name) {
                Ok(()) => {
                    let _ = journal.remove(&held.id);
                    report.deleted.push(name.into());
                }
                Err(e) => report.kept.push(keep(KeepWhy::TrashFailed(e.to_string()))),
            },
            Confirmed::Yes => report.kept.push(keep(KeepWhy::NewFileChanged)),
            Confirmed::No { why } => report.kept.push(keep(KeepWhy::NewFileNotConfirmed(why))),
        },
        _ => report.kept.push(keep(KeepWhy::TrashUnknown)),
    }
}

/// The person's request to delete a held file now (N3). `Ok(false)`: no such
/// completed hold.
pub fn delete_held_now(id: &str, journal: &dyn WriteJournal) -> io::Result<bool> {
    let Some(held) = find_held(id, journal)? else {
        return Ok(false);
    };
    match std::fs::remove_file(&held.hold_name) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    journal.remove(id)?;
    Ok(true)
}

fn find_held(id: &str, journal: &dyn WriteJournal) -> io::Result<Option<HeldRecord>> {
    Ok(journal.records()?.into_iter().find_map(|r| match r {
        WriteRecord::Held(h) if h.id == id => Some(h),
        _ => None,
    }))
}

/// Why a held file could not be put back.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum PutBackError {
    #[error("there is no completed hold with that id")]
    NoSuchHold,
    #[error(transparent)]
    Publish(#[from] PublishError),
    #[error("{0}")]
    Io(#[from] io::Error),
}

/// Give a held file back to the library without overwriting anything: at its
/// old name if that is free, else at the next free number. Returns the name it
/// has now. The new file that replaced it is left as it is.
pub fn put_back(
    id: &str,
    journal: &dyn WriteJournal,
    settings: &PublishSettings<'_>,
) -> Result<PathBuf, PutBackError> {
    let held = find_held(id, journal)?.ok_or(PutBackError::NoSuchHold)?;
    let original = held.original_name.as_path();
    let folder = original.parent().unwrap_or(Path::new("."));
    let name = original.file_name().unwrap_or_default();
    let target = if original.symlink_metadata().is_err() {
        original.to_path_buf()
    } else {
        let n = first_free_number(folder, name, &[], 2)?;
        folder.join(numbered(name, n))
    };
    let shortcut = held
        .hold_name
        .symlink_metadata()
        .is_ok_and(|m| m.file_type().is_symlink());
    if shortcut {
        #[cfg(unix)]
        {
            let to = std::fs::read_link(&held.hold_name)?;
            // Never overwrites: an existing name is an error.
            std::os::unix::fs::symlink(to, &target)?;
            std::fs::remove_file(&held.hold_name)?;
        }
        #[cfg(not(unix))]
        return Err(io::Error::from(io::ErrorKind::Unsupported).into());
    } else {
        let done = publish_one(&held.hold_name, &target, settings)?;
        if done.copied_across_drives {
            // Copied, checked identical: the held copy has served.
            std::fs::remove_file(&held.hold_name)?;
        }
    }
    journal.remove(id)?;
    Ok(target)
}
