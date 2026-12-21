// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.
//
// What an app supplies for writing new files, and what it is told.
//
// Plain values with safe defaults; nothing here is global. Build it from the
// default so that a setting added later does not break the app:
// `PublishSettings { journal: Some(&store), ..Default::default() }`.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{LazyLock, Mutex};

use super::write_journal::WriteJournal;
use crate::fault;

/// Which of the methods for drives with limits may be used (rule L3). A person
/// may switch a method off; the default is on, with a warning.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct DriveLimits {
    /// Reserve the final name with an empty placeholder where the drive cannot
    /// publish without overwriting in one step (L3). Off: publishing to such a
    /// drive is refused and the new file kept.
    pub placeholder_publish: bool,
}

impl Default for DriveLimits {
    fn default() -> Self {
        Self {
            placeholder_publish: true,
        }
    }
}

/// The app's part in writing new files.
#[derive(Clone)]
#[non_exhaustive]
pub struct PublishSettings<'a> {
    /// Where records of multi-step writes are kept. Without one, a publish in
    /// one step still works; a publish by reservation (L3) is refused, because
    /// a crash must be recoverable.
    pub journal: Option<&'a dyn WriteJournal>,
    pub drive_limits: DriveLimits,
    /// Bytes to keep free beyond a file's size when a copy has to be made.
    pub space_margin: u64,
    /// Set to stop before the next file. A file that has begun is finished.
    pub cancel: Option<&'a AtomicBool>,
    /// Told about a drive that limits what publishing can promise (once per
    /// drive and kind for as long as the app runs). Warnings are also logged.
    pub on_warning: Option<&'a dyn Fn(&PublishWarning)>,
}

impl Default for PublishSettings<'_> {
    fn default() -> Self {
        Self {
            journal: None,
            drive_limits: DriveLimits::default(),
            space_margin: 1 << 20,
            cancel: None,
            on_warning: None,
        }
    }
}

/// A drive's limit that the person should know about.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum PublishWarning {
    /// The drive cannot rename without overwriting; a hard link was used.
    PublishedByLink { folder: PathBuf },
    /// The drive cannot publish without overwriting in one step: the name was
    /// reserved with a placeholder (rule L3). A program that ignores the lock
    /// could still change the placeholder just before the rename.
    PublishedByReservation { folder: PathBuf },
}

impl PublishSettings<'_> {
    pub(crate) fn is_cancelled(&self) -> bool {
        self.cancel.is_some_and(|c| c.load(Ordering::Relaxed))
    }

    /// Tell the app about a limit, once per drive and kind.
    pub(crate) fn warn(&self, volume: u64, warning: PublishWarning) {
        static TOLD: LazyLock<Mutex<HashSet<(String, u64, String)>>> =
            LazyLock::new(|| Mutex::new(HashSet::new()));
        let kind = match &warning {
            PublishWarning::PublishedByLink { .. } => "link",
            PublishWarning::PublishedByReservation { .. } => "reservation",
        };
        let first = TOLD.lock().unwrap_or_else(|e| e.into_inner()).insert((
            kind.to_owned(),
            volume,
            fault::drive_tag(),
        ));
        if first {
            log::warn!("{warning:?}");
            if let Some(tell) = self.on_warning {
                tell(&warning);
            }
        }
    }
}
