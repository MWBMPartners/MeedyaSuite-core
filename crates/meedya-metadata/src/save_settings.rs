// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.
//
// What an app supplies for saving, and what happens after a failure.

use std::collections::HashSet;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{LazyLock, Mutex};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::fault;
use crate::hard_links::LinkJournal;
use crate::safe_save::SaveError;

/// The app's part in saving. The default has no folders and no record store, so
/// a file with more than one name is not changed.
///
/// Build it from the default, so that a setting added later does not break the
/// app: `SaveSettings { link_folders, ..Default::default() }`.
#[derive(Clone)]
pub struct SaveSettings<'a> {
    /// Where the other names of a hard-linked file may be: the app's output
    /// folder and any folders the user lists. Subfolders are searched.
    pub link_folders: Vec<PathBuf>,
    /// Working and temporary folders not to search.
    pub skip_folders: Vec<PathBuf>,
    /// The most folder entries one search reads.
    pub max_search_entries: usize,
    /// How many folders deep one search goes.
    pub max_search_depth: usize,
    /// Set to stop a search. A save that has begun replacing names finishes.
    pub cancel: Option<&'a AtomicBool>,
    /// Where records of hard-link saves are kept.
    pub journal: Option<&'a dyn LinkJournal>,
    pub retries: RetrySettings,
    /// Keep the file's modification date. Off: it becomes now.
    pub keep_modification_time: bool,
    /// On a drive that cannot swap a file in one step, save in two steps that
    /// never lose a good copy (needs `journal`). Off: such a save is refused.
    /// Where one step works it is always used.
    pub two_step_publish: bool,
    /// The longest wait for another save of the same file to end.
    pub lock_wait: Duration,
    /// Told about a drive that limits what saving can promise (once per drive
    /// and kind for as long as the app runs) and about each file detail that
    /// could not be kept. Warnings are also logged.
    pub on_warning: Option<&'a dyn Fn(&SaveWarning)>,
    /// Leave a file unchanged when its drive cannot say how many names it has
    /// (rule L5). Off by default; it can only make saving stricter. Where the
    /// drive can neither count names nor lock files the file is always left
    /// unchanged, whatever this says.
    pub refuse_unknown_link_count: bool,
    /// Leave a file unchanged when its drive cannot lock files (rule L5).
    /// Off by default; it can only make saving stricter.
    pub refuse_without_locks: bool,
    /// Allow a cloud-only file (one listed here but held only by an online
    /// service) to be opened and replaced (rule G3). Off by default. Turning
    /// it on changes only that rule.
    pub open_cloud_only: bool,
    /// Where "this drive was already warned about" is kept between runs, so
    /// that a limit is told once for as long as it is not changed, not once
    /// per run. Without it, once per run.
    pub warned: Option<&'a dyn WarnedStore>,
}

/// A durable memory of which drive limits the user has already been told about
/// (see [`SaveSettings::warned`]). The key names the kind of limit and the
/// drive. A store that cannot be read or written must say "not warned" and
/// ignore the write: the user is then told again, never left uninformed.
pub trait WarnedStore {
    fn was_warned(&self, key: &str) -> bool;
    fn mark_warned(&self, key: &str);
}

impl Default for SaveSettings<'_> {
    fn default() -> Self {
        Self {
            link_folders: Vec::new(),
            skip_folders: Vec::new(),
            max_search_entries: 500_000,
            max_search_depth: 32,
            cancel: None,
            journal: None,
            retries: RetrySettings::default(),
            keep_modification_time: false,
            two_step_publish: true,
            lock_wait: Duration::from_secs(30),
            on_warning: None,
            refuse_unknown_link_count: false,
            refuse_without_locks: false,
            open_cloud_only: false,
            warned: None,
        }
    }
}

impl SaveSettings<'_> {
    pub(crate) fn is_cancelled(&self) -> bool {
        self.cancel.is_some_and(|c| c.load(Ordering::Relaxed))
    }

    /// Report a drive's limit, once per drive (`volume`, or the start of the
    /// path when the drive gives no number).
    pub(crate) fn warn(&self, volume: u64, warning: SaveWarning) {
        type Told = HashSet<(std::mem::Discriminant<SaveWarning>, String)>;
        static TOLD: LazyLock<Mutex<Told>> = LazyLock::new(Mutex::default);
        let drive = if volume != 0 {
            volume.to_string()
        } else {
            let start: PathBuf = warning.path().components().take(3).collect();
            start.display().to_string()
        };
        // Tests run side by side on one drive; each counts for itself.
        let drive = drive + &fault::drive_tag();
        let kind = match &warning {
            SaveWarning::LinkCountUnknown { .. } => "link-count-unknown",
            SaveWarning::TwoStepPublish { .. } => "two-step-publish",
            SaveWarning::NotLocked { .. } => "not-locked",
            SaveWarning::DetailNotKept { .. } => "detail-not-kept",
        };
        let key = format!("{kind}@{drive}");
        let new = TOLD
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert((std::mem::discriminant(&warning), drive));
        let told_before = self.warned.is_some_and(|w| w.was_warned(&key));
        if new && !told_before {
            self.report(warning);
            if let Some(w) = self.warned {
                w.mark_warned(&key);
            }
        }
    }

    /// Report something about one file.
    pub(crate) fn report(&self, warning: SaveWarning) {
        log::warn!("{warning}");
        if let Some(tell) = self.on_warning {
            tell(&warning);
        }
    }
}

/// Something the app should tell the user although the save went ahead: a
/// limit of the drive, or a file detail that was not kept.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum SaveWarning {
    #[error(
        "the drive holding {path} cannot say how many names a file has: if it has \
         other names (hard links), they keep the old content"
    )]
    LinkCountUnknown { path: PathBuf },
    #[error(
        "the drive holding {path} cannot swap a file in one step: it is saved in \
         two steps, and a crash between them is repaired at the next start"
    )]
    TwoStepPublish { path: PathBuf },
    /// Reported for every file it happens to.
    #[error("{path} was saved, but this detail could not be carried over: {detail}")]
    DetailNotKept { path: PathBuf, detail: String },
    #[error(
        "the drive holding {path} cannot lock files ({reason}): another program \
         saving the same file at the same moment may not be noticed"
    )]
    NotLocked { path: PathBuf, reason: String },
}

impl SaveWarning {
    pub fn path(&self) -> &Path {
        match self {
            Self::LinkCountUnknown { path }
            | Self::TwoStepPublish { path }
            | Self::NotLocked { path, .. }
            | Self::DetailNotKept { path, .. } => path,
        }
    }
}

/// How often a failed save is tried again.
///
/// `later_runs` counts runs after the one that first failed: with 3, a file is
/// tried in that run and in up to three later ones.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct RetrySettings {
    /// Further tries at once, for a temporary failure.
    pub immediate: u32,
    /// Later runs of the app in which a remembered file is tried again.
    pub later_runs: u32,
}

impl Default for RetrySettings {
    fn default() -> Self {
        Self {
            immediate: 2,
            later_runs: 3,
        }
    }
}

/// What kind of failure a [`SaveError`] is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum FailureClass {
    /// In use, a sharing violation, a drive or network that dropped, or
    /// another program changing the file. Tried again at once, then later.
    Temporary,
    /// Damaged, an unsupported layout, read-only, no permission, or a drive
    /// that cannot do what is needed. Reported once, never retried.
    Permanent,
    /// Not tried again at once; remembered for a later run.
    NoSpace,
    /// Not every name of a hard-linked file was found. Not tried again in
    /// this run; remembered for a later run.
    NamesNotFound,
    /// A hard-link save stopped part-way. Finish it from its record.
    Unfinished,
    /// The app asked to stop.
    Cancelled,
}

/// Sort a system error. Anything not known to pass by itself is permanent.
pub(crate) fn classify_io(error: &io::Error) -> FailureClass {
    use io::ErrorKind as K;
    match error.kind() {
        K::StorageFull | K::QuotaExceeded => return FailureClass::NoSpace,
        K::PermissionDenied | K::ReadOnlyFilesystem | K::Unsupported => {
            return FailureClass::Permanent
        }
        // A file or drive that went away during a save.
        K::NotFound
        | K::ResourceBusy
        | K::ExecutableFileBusy
        | K::TimedOut
        | K::Interrupted
        | K::WouldBlock
        | K::NotConnected
        | K::ConnectionReset
        | K::ConnectionAborted
        | K::BrokenPipe
        | K::NetworkDown
        | K::NetworkUnreachable
        | K::HostUnreachable
        | K::StaleNetworkFileHandle => return FailureClass::Temporary,
        _ => {}
    }
    // Codes without a kind of their own.
    #[cfg(unix)]
    // Input/output error, no such device or address, no such device.
    let passing: &[i32] = &[5, 6, 19];
    #[cfg(windows)]
    // Not ready, sharing violation, lock violation, bad network path,
    // unexpected network error, network name gone, semaphore timeout,
    // network location unreachable, device not connected.
    let passing: &[i32] = &[21, 32, 33, 53, 59, 64, 121, 1231, 1167];
    #[cfg(not(any(unix, windows)))]
    let passing: &[i32] = &[];
    match error.raw_os_error() {
        Some(code) if passing.contains(&code) => FailureClass::Temporary,
        _ => FailureClass::Permanent,
    }
}

/// A file to try again in a later run. The app stores it, and supplies it with
/// the same change when it tries again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingRetry {
    pub path: PathBuf,
    /// Later runs still allowed, including the next one.
    pub runs_left: u32,
    pub class: FailureClass,
    pub last_error: String,
}

/// A save that did not happen. Except where the error says otherwise
/// ([`SaveError::Incomplete`]), the file is as it was.
#[derive(Debug)]
#[non_exhaustive]
pub enum SaveFailure {
    /// Store `pending` and try again in a later run. If there was an earlier
    /// record for this file, this one replaces it.
    RetryLater {
        pending: PendingRetry,
        error: SaveError,
        attempts: u32,
    },
    /// The last word: show it to the user as a warning, and drop any pending
    /// record for this file.
    Final {
        path: PathBuf,
        error: SaveError,
        attempts: u32,
    },
    /// Stopped by the app. An earlier pending record is unchanged.
    Cancelled { pending: Option<PendingRetry> },
}

impl SaveFailure {
    pub fn error(&self) -> Option<&SaveError> {
        match self {
            Self::RetryLater { error, .. } | Self::Final { error, .. } => Some(error),
            Self::Cancelled { .. } => None,
        }
    }
}

impl std::fmt::Display for SaveFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::RetryLater { pending, error, .. } => write!(
                f,
                "{error}. It will be tried again ({} more run(s))",
                pending.runs_left
            ),
            Self::Final { error, .. } => write!(f, "{error}. It will not be tried again"),
            Self::Cancelled { .. } => f.write_str("saving was cancelled"),
        }
    }
}

impl std::error::Error for SaveFailure {}

/// What to do after a run's last attempt at `path` failed with `error`.
/// `previous` is the pending record this run was working from, if any.
pub fn after_failure(
    previous: Option<&PendingRetry>,
    path: &Path,
    error: SaveError,
    attempts: u32,
    settings: &RetrySettings,
) -> SaveFailure {
    let class = error.class();
    let runs_left = match previous {
        Some(previous) => previous.runs_left.saturating_sub(1),
        None => settings.later_runs,
    };
    match class {
        FailureClass::Cancelled => SaveFailure::Cancelled {
            pending: previous.cloned(),
        },
        FailureClass::Permanent => SaveFailure::Final {
            path: path.into(),
            error,
            attempts,
        },
        _ if runs_left == 0 => SaveFailure::Final {
            path: path.into(),
            error,
            attempts,
        },
        _ => SaveFailure::RetryLater {
            pending: PendingRetry {
                path: path.into(),
                runs_left,
                class,
                last_error: error.to_string(),
            },
            error,
            attempts,
        },
    }
}

/// Run one save, retrying temporary failures, and decide what comes next.
pub(crate) fn with_retries<T>(
    path: &Path,
    settings: &SaveSettings<'_>,
    previous: Option<&PendingRetry>,
    mut attempt: impl FnMut() -> Result<T, SaveError>,
) -> Result<T, SaveFailure> {
    let mut attempts = 0;
    loop {
        if settings.is_cancelled() {
            return Err(SaveFailure::Cancelled {
                pending: previous.cloned(),
            });
        }
        attempts += 1;
        match attempt() {
            Ok(done) => return Ok(done),
            Err(error)
                if error.class() == FailureClass::Temporary
                    && attempts <= settings.retries.immediate => {}
            Err(error) => {
                return Err(after_failure(
                    previous,
                    path,
                    error,
                    attempts,
                    &settings.retries,
                ))
            }
        }
    }
}
