// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.
//
// What an app supplies for writing new files, and what it is told.
//
// Plain values with safe defaults; nothing here is global. Build it from the
// default so that a setting added later does not break the app:
// `PublishSettings { journal: Some(&store), ..Default::default() }`.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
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
    /// Hold a replaced original by renaming it where the drive holds no hard
    /// links (L4, K5). Off: replacing a file on such a drive is refused.
    pub hold_by_rename: bool,
}

impl Default for DriveLimits {
    fn default() -> Self {
        Self {
            placeholder_publish: true,
            hold_by_rename: true,
        }
    }
}

/// Where replaced originals are kept for a drive (rule K2).
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct HoldPlace {
    /// The hold folder: on the same drive as the files where possible, and
    /// outside any synced folder.
    pub folder: PathBuf,
    /// The folder is inside a synced library because nothing better exists on
    /// that drive. Its name then gets `.nosync` added if it has not got it, and
    /// the person is warned that only iCloud honours that mark.
    pub inside_synced_library: bool,
}

impl HoldPlace {
    pub fn new(folder: impl Into<PathBuf>) -> Self {
        Self {
            folder: folder.into(),
            inside_synced_library: false,
        }
    }
}

/// How the app says where to hold a replaced original for a folder.
pub type HoldPlaceFn<'a> = dyn Fn(&Path) -> Option<HoldPlace> + 'a;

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
    /// Replace an existing file with a new one that passed its checks, holding
    /// the old one (rule B5). Off by default: nothing is replaced.
    pub overwrite: bool,
    /// Where to hold a replaced original for the folder a file is in. Without
    /// it nothing is replaced, because it could not be held.
    pub hold_place: Option<&'a HoldPlaceFn<'a>>,
    /// Allow cloud-only files to be opened and replaced (rule G3). Off by
    /// default; the content is then downloaded fully and confirmed first.
    pub open_cloud_only: bool,
    /// How an existing file is saved when it has other names and the like
    /// (folders to search for them, retries). Defaults are used without it.
    pub save: Option<&'a crate::save_settings::SaveSettings<'a>>,
}

impl Default for PublishSettings<'_> {
    fn default() -> Self {
        Self {
            journal: None,
            drive_limits: DriveLimits::default(),
            space_margin: 1 << 20,
            cancel: None,
            on_warning: None,
            overwrite: false,
            hold_place: None,
            open_cloud_only: false,
            save: None,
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
    /// The drive holds no hard links: a replaced original was held by renaming
    /// it, so the final name was absent for a moment (rule L4, K5).
    HeldByRename { folder: PathBuf },
    /// Replaced files are held inside a synced library, in a folder marked not
    /// to sync. Only iCloud honours that mark: other services may upload the
    /// held files (rule K2).
    HoldInsideSyncedLibrary { folder: PathBuf },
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
            PublishWarning::HeldByRename { .. } => "hold-rename",
            PublishWarning::HoldInsideSyncedLibrary { .. } => "hold-synced",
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
