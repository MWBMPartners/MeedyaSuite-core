// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.
//
// Safe saving. NO FILE IS EVER EDITED IN PLACE.
//
// 1. Note the original's length, modification time, identity and link count.
// 2. Copy it to a temporary file beside it.
// 3. Change the copy.
// 4. Read the copy back and confirm the result against the original.
// 5. Flush it to disk, check that nobody else has changed the original, and
//    swap the copy in with one rename.
//
// A failure, a panic or a crash at any point before the rename leaves the
// original exactly as it was. The copy is removed on every failure the
// process survives; a killed process can leave one behind, which
// `remove_leftover_save_files` removes.
//
// A file with more than one name (hard links) gets step 5 under every name:
// see `hard_links`.

use std::fs::{File, Metadata, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::access_rules;
use crate::companion;
use crate::fault::{self, Step};
use crate::fsx;
use crate::hard_links::{cannot_replace, flush_folder, replace_all, replace_in_two_steps};
use crate::leftovers::{folder_of, stored_name, unfinished_beside, Kind, Scratch};
use crate::lock::{self, FileLock};
use crate::save_settings::{classify_io, FailureClass, SaveSettings, SaveWarning};

/// Why a file was not saved. Except for [`SaveError::Incomplete`] and
/// [`SaveError::RecordMismatch`], every name of the file is as this library
/// found it.
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum SaveError {
    #[error(
        "not enough disk space to save {path} safely (a full temporary copy is \
         needed beside it); the file was left unchanged"
    )]
    NotEnoughSpace { path: PathBuf },
    #[error("{path} cannot be written to; it was left unchanged")]
    ReadOnly { path: PathBuf },
    #[error("could not {step} while saving {path}; the file was left unchanged: {source}")]
    Io {
        path: PathBuf,
        step: &'static str,
        source: io::Error,
    },
    #[error("could not write the tags of {path}; the file was left unchanged: {reason}")]
    Write { path: PathBuf, reason: String },
    #[error("{path} was not saved and was left unchanged: {reason}")]
    NotConfirmed { path: PathBuf, reason: String },
    #[error(
        "another program changed {path} while it was being saved; its change was left \
         in place and nothing of ours was saved"
    )]
    Changed { path: PathBuf },
    #[error(
        "{path} has {expected} names (hard links) but only {} were found, so nothing \
         was changed: {why}",
        found.len()
    )]
    NamesNotAllFound {
        path: PathBuf,
        expected: u64,
        found: Vec<PathBuf>,
        why: String,
    },
    #[error(
        "saving {path} ({names} name(s)) needs a record that survives a crash and the \
         app gave no store for one; nothing was changed"
    )]
    NoRecordStore { path: PathBuf, names: u64 },
    /// Only when the app switched two-step saving off.
    #[error(
        "the drive holding {path} cannot swap a file in one step and two-step saving \
         is switched off; the file was left unchanged"
    )]
    NoOneStep { path: PathBuf },
    #[error(
        "no hard link could be made beside {name}, so no name of {path} was changed: \
         {source}"
    )]
    Links {
        path: PathBuf,
        name: PathBuf,
        source: io::Error,
    },
    /// A hard-link save stopped part-way. Every name opens a whole file; the
    /// record is kept for [`crate::finish_interrupted_save`].
    #[error(
        "saving {path} stopped part-way ({reason}) and could not be undone ({repair}): \
         {} name(s) hold the new file and {} the old one",
        updated.len(),
        not_updated.len()
    )]
    Incomplete {
        path: PathBuf,
        reason: String,
        repair: String,
        updated: Vec<PathBuf>,
        not_updated: Vec<PathBuf>,
    },
    #[error(
        "the unfinished save of {path} no longer matches its record, so nothing was \
         changed: {reason}"
    )]
    RecordMismatch { path: PathBuf, reason: String },
    #[error("another save of {path} is in progress; nothing was changed")]
    Busy { path: PathBuf },
    /// Finish the recorded save first ([`crate::finish_interrupted_saves`]).
    #[error(
        "an earlier save of {path} under its several names is unfinished, so it was \
         not saved again"
    )]
    UnfinishedSave { path: PathBuf },
    /// Only for a file with several names: without a lock another save could
    /// split them.
    #[error(
        "{path} has {names} names (hard links) and its drive cannot lock files \
         ({reason}), so it was left unchanged"
    )]
    CannotLock {
        path: PathBuf,
        names: u64,
        reason: String,
    },
    /// A save of this file, perhaps by another app with its own record
    /// store, has not finished. The app that started it can finish it.
    #[error(
        "{path} was not saved: an unfinished save involves its name {name}, whose \
         temporary file {temporary} is beside it. Start the app that began that save \
         so it can finish, then try again; nothing was changed"
    )]
    OtherUnfinishedSave {
        path: PathBuf,
        name: PathBuf,
        temporary: PathBuf,
    },
    /// Only from [`crate::discard_interrupted_save`].
    #[error(
        "the unfinished save of {path} still matches its record, so it was not \
         given up: finishing it keeps the file's names together"
    )]
    CanStillBeFinished { path: PathBuf },
    /// Only from [`crate::replace_with_checked`].
    #[error(
        "{path} has changed since it was checked, or its drive cannot show that it \
         has not, so it was left as it is"
    )]
    ChangedSinceChecked { path: PathBuf },
    #[error("saving {path} was cancelled; it was left unchanged")]
    Cancelled { path: PathBuf },
    /// Rule G3: its content is held only by an online service, so it was
    /// neither opened nor replaced (a setting can allow it).
    #[error(
        "{path} is held only by an online service (it is not stored on this \
         computer), so it was not opened or changed"
    )]
    CloudOnly { path: PathBuf },
    /// Rule L5: the drive can neither count a file's names nor lock files.
    #[error(
        "{path} was left unchanged: its drive can neither say how many names the \
         file has nor lock files ({reason}), so a save could not be made safe"
    )]
    CannotCountOrLock { path: PathBuf, reason: String },
    /// Rule L5 with a stricter setting switched on.
    #[error("{path} was left unchanged because the setting {setting} is on: {why}")]
    StricterSetting {
        path: PathBuf,
        setting: &'static str,
        why: String,
    },
    /// The save failed and the temporary copy it made could not be deleted
    /// either: the copy is still at `copy` and is safe to delete.
    #[error("{source}; the temporary copy {copy} could not be deleted and was left there")]
    CopyNotDeleted {
        copy: PathBuf,
        #[source]
        source: Box<SaveError>,
    },
    /// A macOS alias whose file cannot be found (or that points round in a
    /// circle). An alias whose file is there is followed, not refused.
    #[error(
        "{path} is a macOS alias and the file it points to could not be found; \
         it was left unchanged"
    )]
    IsAlias { path: PathBuf },
}

impl SaveError {
    /// The file could not even be read.
    pub(crate) fn unreadable(path: &Path, error: StepError) -> Self {
        match error {
            StepError::Io(e) => io_error(path, "read the file", e),
            StepError::Other(reason) | StepError::Refused(reason) => Self::Write {
                path: path.into(),
                reason,
            },
        }
    }

    pub(crate) fn links(path: &Path, name: &Path, source: io::Error) -> Self {
        if is_out_of_space(&source) {
            Self::NotEnoughSpace { path: path.into() }
        } else {
            Self::Links {
                path: path.into(),
                name: name.into(),
                source,
            }
        }
    }

    /// Whether and when it is worth trying again.
    pub fn class(&self) -> FailureClass {
        match self {
            Self::CopyNotDeleted { source, .. } => source.class(),
            Self::NotEnoughSpace { .. } => FailureClass::NoSpace,
            Self::ReadOnly { .. }
            | Self::Write { .. }
            | Self::NotConfirmed { .. }
            | Self::NoRecordStore { .. }
            | Self::NoOneStep { .. }
            | Self::CannotLock { .. }
            | Self::CloudOnly { .. }
            | Self::CannotCountOrLock { .. }
            | Self::StricterSetting { .. }
            | Self::IsAlias { .. }
            | Self::CanStillBeFinished { .. }
            | Self::ChangedSinceChecked { .. }
            | Self::RecordMismatch { .. } => FailureClass::Permanent,
            Self::Changed { .. } | Self::Busy { .. } => FailureClass::Temporary,
            Self::Io { source, .. } | Self::Links { source, .. } => classify_io(source),
            Self::NamesNotAllFound { .. } => FailureClass::NamesNotFound,
            Self::Incomplete { .. }
            | Self::UnfinishedSave { .. }
            | Self::OtherUnfinishedSave { .. } => FailureClass::Unfinished,
            Self::Cancelled { .. } => FailureClass::Cancelled,
        }
    }
}

/// What went wrong while changing or checking a file.
#[derive(Debug)]
pub(crate) enum StepError {
    Io(io::Error),
    /// Writing failed.
    Other(String),
    /// A check said no.
    Refused(String),
}

impl From<mp4ameta::Error> for StepError {
    fn from(error: mp4ameta::Error) -> Self {
        let text = error.to_string();
        match error.kind {
            mp4ameta::ErrorKind::Io(io) => Self::Io(io),
            _ => Self::Other(text),
        }
    }
}

impl From<io::Error> for StepError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

/// Run `mp4ameta` on a file. Some damaged files make it panic instead of
/// returning an error; the panic becomes an error here. (A program built with
/// `panic = "abort"` still stops.)
pub(crate) fn guarded<T>(
    work: impl FnOnce() -> Result<T, mp4ameta::Error>,
) -> Result<T, StepError> {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(work)) {
        Ok(result) => Ok(result?),
        Err(_) => Err(StepError::Other(
            "the file is damaged in a way the tag library cannot handle".into(),
        )),
    }
}

fn is_out_of_space(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded
    )
}

pub(crate) fn io_error(path: &Path, step: &'static str, source: io::Error) -> SaveError {
    if is_out_of_space(&source) {
        SaveError::NotEnoughSpace { path: path.into() }
    } else {
        SaveError::Io {
            path: path.into(),
            step,
            source,
        }
    }
}

/// What tells one state of a file from another.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Stamp {
    pub(crate) len: u64,
    modified: Option<SystemTime>,
    /// Volume and file number: inode, or the Windows file index.
    pub(crate) identity: (u64, u64),
}

impl Stamp {
    pub(crate) fn modified(&self) -> Option<SystemTime> {
        self.modified
    }
}

/// The content a file is expected to hold, for a save that must not replace
/// anything else (companion files only). A time and a length do not show
/// every change: some drives keep coarse times or none that cannot be put
/// back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Content {
    pub(crate) size: u64,
    pub(crate) sha256: [u8; 32],
}

/// Whether the name itself (never what a link there leads to) is an ordinary
/// file.
fn is_plain_file(path: &Path) -> io::Result<bool> {
    let metadata = std::fs::symlink_metadata(path)?;
    Ok(metadata.is_file() && fsx::link_kind(path)? == fsx::LinkKind::Plain)
}

/// When the file's content or details last changed (Unix `ctime`, Windows
/// `ChangeTime`), links followed. On Unix a program cannot set it back; on
/// Windows one can, with a low-level call made for that. `None`: the drive
/// gives none.
#[cfg(unix)]
pub(crate) fn change_time(path: &Path) -> io::Result<Option<SystemTime>> {
    use std::os::unix::fs::MetadataExt;
    if fault::coarse_times() {
        return Ok(None);
    }
    let m = std::fs::metadata(path)?;
    let since = match (u64::try_from(m.ctime()), u32::try_from(m.ctime_nsec())) {
        (Ok(0), Ok(0)) => None,
        (Ok(seconds), Ok(nanos)) => Some(std::time::Duration::new(seconds, nanos)),
        _ => None,
    };
    Ok(since.and_then(|d| SystemTime::UNIX_EPOCH.checked_add(d)))
}

#[cfg(windows)]
pub(crate) fn change_time(path: &Path) -> io::Result<Option<SystemTime>> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        FileBasicInfo, GetFileInformationByHandleEx, FILE_BASIC_INFO,
    };
    /// 100 ns steps from 1601 to 1970.
    const TO_1970: u64 = 116_444_736_000_000_000;
    if fault::coarse_times() {
        return Ok(None);
    }
    let file = std::fs::File::open(path)?;
    // SAFETY: the structure is plain numbers, for which all zeros is a value.
    let mut info: FILE_BASIC_INFO = unsafe { std::mem::zeroed() };
    // SAFETY: the handle is open for as long as the call, and the buffer is a
    // `FILE_BASIC_INFO` of the size given, which this class fills.
    let answered = unsafe {
        GetFileInformationByHandleEx(
            file.as_raw_handle() as _,
            FileBasicInfo,
            std::ptr::addr_of_mut!(info).cast(),
            std::mem::size_of::<FILE_BASIC_INFO>() as u32,
        )
    };
    // A drive that cannot say answers with a failure or a zero.
    if answered == 0 {
        return Ok(None);
    }
    let since = u64::try_from(info.ChangeTime)
        .ok()
        .and_then(|ticks| ticks.checked_sub(TO_1970))
        .map(|ticks| {
            std::time::Duration::new(ticks / 10_000_000, (ticks % 10_000_000) as u32 * 100)
        });
    Ok(since.and_then(|d| SystemTime::UNIX_EPOCH.checked_add(d)))
}

#[cfg(not(any(unix, windows)))]
pub(crate) fn change_time(_: &Path) -> io::Result<Option<SystemTime>> {
    Ok(None)
}

/// The volume and file number of a folder, links followed.
#[cfg(unix)]
pub(crate) fn folder_identity(path: &Path) -> io::Result<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    let m = std::fs::metadata(path)?;
    Ok((m.dev(), m.ino()))
}

/// The volume and file number of a folder, links followed.
#[cfg(windows)]
pub(crate) fn folder_identity(path: &Path) -> io::Result<(u64, u64)> {
    let handle = winapi_util::Handle::from_path_any(path)?;
    let i = winapi_util::file::information(&handle)?;
    Ok((i.volume_serial_number(), i.file_index()))
}

/// Folders cannot be told apart here, so no further names are searched for.
#[cfg(not(any(unix, windows)))]
pub(crate) fn folder_identity(_: &Path) -> io::Result<(u64, u64)> {
    Err(io::Error::from(io::ErrorKind::Unsupported))
}

/// The stamp of a file, and how many hard links it has.
#[cfg(unix)]
pub(crate) fn stamp(path: &Path) -> io::Result<(Stamp, u64)> {
    use std::os::unix::fs::MetadataExt;
    let m = std::fs::metadata(path)?;
    let stamp = Stamp {
        len: m.len(),
        modified: m.modified().ok(),
        identity: match fault::links_unknown() {
            // As where a drive can give neither (see the Windows form).
            true => (0, 0),
            false => (m.dev(), m.ino()),
        },
    };
    // 0 (some network and virtual drives) means the drive cannot say.
    let links = if fault::links_unknown() { 0 } else { m.nlink() };
    Ok((stamp, links))
}

/// The stamp of a file, and how many hard links it has.
#[cfg(windows)]
pub(crate) fn stamp(path: &Path) -> io::Result<(Stamp, u64)> {
    let file = std::fs::File::open(path)?;
    let m = file.metadata()?;
    // Some network drives cannot say; the length and time still count.
    // (This crate's tests can ask to be treated as such a drive.)
    let (mut identity, links) = match winapi_util::file::information(&file) {
        Ok(i) => (
            (i.volume_serial_number(), i.file_index()),
            i.number_of_links(),
        ),
        Err(_) => ((0, 0), 0),
    };
    let links = if fault::links_unknown() {
        identity = (0, 0);
        0
    } else {
        u64::from(links)
    };
    let stamp = Stamp {
        len: m.len(),
        modified: m.modified().ok(),
        identity,
    };
    Ok((stamp, links))
}

/// The stamp of a file, and how many hard links it has.
#[cfg(not(any(unix, windows)))]
pub(crate) fn stamp(path: &Path) -> io::Result<(Stamp, u64)> {
    let m = std::fs::metadata(path)?;
    let stamp = Stamp {
        len: m.len(),
        modified: m.modified().ok(),
        identity: (0, 0),
    };
    Ok((stamp, 0))
}

/// The file `path` stands for: links followed. Some file systems cannot
/// "canonicalise" a path, so links are then followed one at a time.
fn resolve(
    path: &Path,
    canonicalize: impl FnOnce(&Path) -> io::Result<PathBuf>,
) -> io::Result<PathBuf> {
    if let Ok(real) = canonicalize(path) {
        return Ok(real);
    }
    let mut current = path.to_path_buf();
    for _ in 0..40 {
        if !std::fs::symlink_metadata(&current)?
            .file_type()
            .is_symlink()
        {
            return Ok(current);
        }
        let next = std::fs::read_link(&current)?;
        current = match current.parent() {
            Some(folder) if next.is_relative() => folder.join(next),
            _ => next,
        };
    }
    Err(io::Error::other("too many symbolic links"))
}

/// The file a path stands for once any macOS aliases on the way are followed
/// (an alias may point to another alias, up to a limit). An alias whose file
/// cannot be found is `IsAlias`: nothing is changed.
pub(crate) fn follow_alias(mut real: PathBuf, given: &Path) -> Result<PathBuf, SaveError> {
    for _ in 0..16 {
        match fsx::resolve_mac_alias(&real) {
            Ok(None) => return Ok(real),
            Ok(Some(target)) => {
                let next = std::fs::canonicalize(&target)
                    .map_err(|_| SaveError::IsAlias { path: given.into() })?;
                // An alias that stands for itself goes round at once.
                if next == real {
                    return Err(SaveError::IsAlias { path: given.into() });
                }
                real = next;
            }
            Err(_) => return Err(SaveError::IsAlias { path: given.into() }),
        }
    }
    Err(SaveError::IsAlias { path: given.into() })
}

/// Whether the system lets the file be opened for writing. Nothing is
/// written. `given` is the caller's path, for messages.
pub(crate) fn may_write(real: &Path, given: &Path) -> Result<(), SaveError> {
    match OpenOptions::new().write(true).open(real) {
        Ok(_) => Ok(()),
        Err(e) => Err(match e.kind() {
            io::ErrorKind::PermissionDenied | io::ErrorKind::ReadOnlyFilesystem => {
                SaveError::ReadOnly { path: given.into() }
            }
            // For example, in use by another program, or just swapped.
            _ => io_error(given, "open the file", e),
        }),
    }
}

/// A file about to be saved, as it was when work on it began, locked against
/// every other save until dropped.
#[derive(Debug)]
pub(crate) struct Target {
    /// The path the caller gave, for messages.
    given: PathBuf,
    real: PathBuf,
    stamp: Stamp,
    /// 0: the drive cannot say.
    links: u64,
    /// Set for a replacement: the change time must stay as it is too.
    changed: Option<Option<SystemTime>>,
    /// A further name made to hold the original while it is replaced
    /// (`publish::hold`). It is not one of the names to replace and is never
    /// linked again, but it counts in the file's link count (rules A7, A8).
    hold: Option<PathBuf>,
    /// The name itself is the file: a link there is never followed, and
    /// nothing that is opened there can wait ([`Target::open_named`]).
    named: bool,
    /// Set to have the content compared before the file is replaced.
    content: Option<Content>,
    _lock: FileLock,
}

impl Target {
    /// Take this **before** reading the file's content: it locks the file, so
    /// no other save runs meanwhile, and notes it, so that a change made by
    /// anything else at any later point is noticed.
    pub(crate) fn open(path: &Path, settings: &SaveSettings<'_>) -> Result<Self, SaveError> {
        Self::open_as(path, settings, false)
    }

    /// As [`open`](Self::open), for a file that must be the name given: a
    /// link or alias at the name is not followed (folders above it are), and
    /// anything but an ordinary file there is `Changed`.
    pub(crate) fn open_named(path: &Path, settings: &SaveSettings<'_>) -> Result<Self, SaveError> {
        Self::open_as(path, settings, true)
    }

    fn open_as(path: &Path, settings: &SaveSettings<'_>, named: bool) -> Result<Self, SaveError> {
        let changed = || SaveError::Changed { path: path.into() };
        let details = |real: &Path| {
            let metadata = match named {
                true => std::fs::symlink_metadata(real),
                false => std::fs::metadata(real),
            }
            .map_err(|e| io_error(path, "read the file details", e))?;
            if named && !is_plain_file(real).map_err(|e| io_error(path, "find the file", e))? {
                return Err(SaveError::Changed { path: path.into() });
            }
            Ok(metadata)
        };
        // The path may be given a new file while we wait for the lock.
        for _ in 0..100 {
            let real = match (named, path.file_name()) {
                (true, Some(name)) => resolve(folder_of(path), |p| std::fs::canonicalize(p))
                    .map(|folder| folder.join(name)),
                _ => resolve(path, |p| std::fs::canonicalize(p)),
            }
            .map_err(|e| io_error(path, "find the file", e))?;
            let metadata = details(&real)?;
            // A rename would silently replace a file we may not write to, so
            // ask the system the same question a write would.
            if metadata.permissions().readonly() {
                return Err(SaveError::ReadOnly { path: path.into() });
            }
            // A macOS alias is followed to the file it stands for (SFW-G-03),
            // the way a symbolic link is: the target is changed and the alias
            // stays as it is. Done before anything opens a file, because
            // opening may fetch it from the online service (rule G3).
            let real = match named {
                true => real,
                false => follow_alias(real, path)?,
            };
            let metadata = details(&real)?;
            if metadata.permissions().readonly() {
                return Err(SaveError::ReadOnly { path: path.into() });
            }
            if !settings.open_cloud_only && fsx::is_cloud_only(&real).unwrap_or(false) {
                return Err(SaveError::CloudOnly { path: path.into() });
            }
            let may_write = |real: &Path| match named {
                true => may_write_named(real, path),
                false => may_write(real, path),
            };
            // On Windows this waits until the file is ours (below).
            #[cfg(not(windows))]
            may_write(&real)?;
            // Under the name as its folder stores it: a rename must not change
            // its capitals or Unicode form.
            let name = stored_name(&real).map_err(|e| io_error(path, "find the file", e))?;
            let real = folder_of(&real).join(name);
            let (seen, _) = stamp(&real).map_err(|e| io_error(path, "read the file details", e))?;
            let Some(lock) = lock::acquire(&real, seen.identity, settings, path)? else {
                continue;
            };
            let (stamp, links) =
                stamp(&real).map_err(|e| io_error(path, "read the file details", e))?;
            if stamp.identity != seen.identity {
                continue;
            }
            if named
                && !is_name_of(&real, stamp.identity)
                    .map_err(|e| io_error(path, "read the file details", e))?
            {
                return Err(changed());
            }
            // Windows refuses this while another save is copying the file
            // (the system's copy does not share it for writing), so it is
            // asked under the lock, where no save of ours can be doing that.
            #[cfg(windows)]
            may_write(&real)?;
            // Read the records only now that the file is ours.
            if let Some(journal) = settings.journal {
                let records = journal
                    .records()
                    .map_err(|e| io_error(path, "read the records of earlier saves", e))?;
                if records.iter().any(|r| r.involves(stamp.identity)) {
                    return Err(SaveError::UnfinishedSave { path: path.into() });
                }
            }
            // And whatever any other store holds: the names say it.
            let beside = unfinished_beside(
                folder_of(&real),
                real.file_name().unwrap_or_default(),
                false,
                None,
            )
            .map_err(|e| io_error(path, "look for unfinished saves", e))?;
            if let Some(temporary) = beside {
                return Err(SaveError::OtherUnfinishedSave {
                    path: path.into(),
                    name: real,
                    temporary,
                });
            }
            if settings.refuse_unknown_link_count && links == 0 {
                return Err(SaveError::StricterSetting {
                    path: path.into(),
                    setting: "refuse_unknown_link_count",
                    why: "its drive cannot say how many names the file has".into(),
                });
            }
            if let (true, Some(reason)) = (settings.refuse_without_locks, lock.unsupported()) {
                return Err(SaveError::StricterSetting {
                    path: path.into(),
                    setting: "refuse_without_locks",
                    why: format!("its drive cannot lock files ({reason})"),
                });
            }
            if let Some(reason) = lock.unsupported() {
                if links == 0 {
                    return Err(SaveError::CannotCountOrLock {
                        path: path.into(),
                        reason: reason.into(),
                    });
                }
                if links > 1 {
                    return Err(SaveError::CannotLock {
                        path: path.into(),
                        names: links,
                        reason: reason.into(),
                    });
                }
                settings.warn(
                    stamp.identity.0,
                    SaveWarning::NotLocked {
                        path: path.into(),
                        reason: reason.into(),
                    },
                );
            }
            return Ok(Self {
                given: path.into(),
                real,
                stamp,
                links,
                changed: None,
                hold: None,
                named,
                content: None,
                _lock: lock,
            });
        }
        Err(SaveError::Changed { path: path.into() })
    }

    /// Where to read the file from.
    pub(crate) fn path(&self) -> &Path {
        &self.real
    }

    /// The path the caller gave.
    pub(crate) fn given(&self) -> &Path {
        &self.given
    }

    /// The file as it was when work began.
    pub(crate) fn stamp(&self) -> Stamp {
        self.stamp
    }

    /// The name made to hold the original, if any.
    pub(crate) fn hold_name(&self) -> Option<&Path> {
        self.hold.as_deref()
    }

    /// Note that `hold` is now a further name of the file: it counts in the
    /// link count and is never one of the names replaced.
    pub(crate) fn count_hold_name(&mut self, hold: PathBuf) {
        // The search lists folders by their real paths.
        self.hold = Some(std::fs::canonicalize(&hold).unwrap_or(hold));
    }

    /// How many names the file had when work began.
    pub(crate) fn links(&self) -> u64 {
        self.links
    }

    pub(crate) fn error(&self, error: StepError) -> SaveError {
        SaveError::unreadable(&self.given, error)
    }

    pub(crate) fn refusal(&self, reason: &str) -> SaveError {
        SaveError::NotConfirmed {
            path: self.given.clone(),
            reason: reason.into(),
        }
    }

    /// From now on, also count a change of the file's change time, which an
    /// edit that puts the length and modification time back cannot hide.
    pub(crate) fn watch_change_time(&mut self, seen: Option<SystemTime>) {
        self.changed = Some(seen);
    }

    /// From now on, also compare the file's content before it is replaced.
    pub(crate) fn expect_content(&mut self, content: Content) {
        self.content = Some(content);
    }

    /// For a named target: the name must still be the file that was opened.
    /// Called before anything opens or copies it.
    fn check_name(&self) -> Result<(), SaveError> {
        if !self.named {
            return Ok(());
        }
        match is_name_of(&self.real, self.stamp.identity) {
            Ok(true) => Ok(()),
            Ok(false) => Err(SaveError::Changed {
                path: self.given.clone(),
            }),
            Err(e) => Err(io_error(&self.given, "look at the file again", e)),
        }
    }

    /// The link count the file should have now: a drive that cannot count
    /// (0) still cannot.
    fn live_links(&self) -> u64 {
        if self.links == 0 || self.hold.is_none() {
            self.links
        } else {
            self.links + 1
        }
    }

    pub(crate) fn check_not_changed(&self) -> Result<(), SaveError> {
        let same_change_time = || {
            self.changed
                .is_none_or(|seen| change_time(&self.real).is_ok_and(|now| now == seen))
        };
        // The content first: reading it takes as long as the file is big, and
        // whatever happens meanwhile must be seen by the checks after it.
        if let Some(content) = self.content {
            let same = companion::holds_content(&self.real, content)
                .map_err(|e| io_error(&self.given, "read the file again", e))?;
            if !same {
                return Err(SaveError::Changed {
                    path: self.given.clone(),
                });
            }
            fault::at(Step::Hashed)
                .map_err(|e| io_error(&self.given, "look at the file again", e))?;
        }
        // Name, identity, length, times and link count last: only the rename
        // follows.
        self.check_name()?;
        match stamp(&self.real) {
            Ok(now) if now == (self.stamp, self.live_links()) && same_change_time() => Ok(()),
            Ok(_) => Err(SaveError::Changed {
                path: self.given.clone(),
            }),
            Err(e) => Err(io_error(&self.given, "look at the file again", e)),
        }
    }
}

/// Whether the name itself is an ordinary file with this identity. (0, 0):
/// the drive does not tell files apart.
fn is_name_of(path: &Path, identity: (u64, u64)) -> io::Result<bool> {
    Ok(is_plain_file(path)? && (identity == (0, 0) || fsx::identity_at(path)? == identity))
}

/// [`may_write`] for a name that must not be followed or waited for.
pub(crate) fn may_write_named(real: &Path, given: &Path) -> Result<(), SaveError> {
    let changed = || SaveError::Changed { path: given.into() };
    let failed = |e: io::Error| match e.kind() {
        io::ErrorKind::PermissionDenied | io::ErrorKind::ReadOnlyFilesystem => {
            SaveError::ReadOnly { path: given.into() }
        }
        _ => io_error(given, "open the file", e),
    };
    match companion::open_named(real, true) {
        // A pipe can be opened for both, so ask what was opened.
        Ok(file) => match file.metadata() {
            Ok(m) if m.is_file() => Ok(()),
            Ok(_) => Err(changed()),
            Err(e) => Err(failed(e)),
        },
        Err(open) => Err(match is_plain_file(real) {
            // A link or a pipe put there since the last look, or nothing.
            Ok(false) => changed(),
            Err(e) if e.kind() == io::ErrorKind::NotFound => changed(),
            _ => failed(open),
        }),
    }
}

/// Room left over when estimating a copy (names, a folder entry, a tag that
/// grows).
const SPACE_MARGIN: u64 = 1 << 20;

/// Save a change to a file.
///
/// `change` edits the temporary copy it is given; `confirm` checks that same
/// copy afterwards. The original is never written to: the copy takes its
/// place, under every name it has, or the copy is removed.
///
/// A symbolic link is followed, so the file it points to is saved and the
/// link stays. Permissions are kept, and owner, group and (on Linux and
/// macOS) extended attributes as far as the system allows. The modification
/// time becomes now, because the file did change.
pub(crate) fn save(
    target: &Target,
    settings: &SaveSettings<'_>,
    change: impl FnOnce(&Path) -> Result<(), StepError>,
    confirm: impl FnOnce(&Path) -> Result<(), StepError>,
) -> Result<(), SaveError> {
    crate::leftovers::forget_not_deleted();
    let result = save_with_copy(target, settings, copy_file, change, confirm);
    name_copies_not_deleted(result)
}

/// A failed save whose temporary copy could not be deleted says where that
/// copy is, so that nobody has to look for it.
fn name_copies_not_deleted(result: Result<(), SaveError>) -> Result<(), SaveError> {
    let left = crate::leftovers::take_not_deleted();
    match (result, left.first()) {
        (Err(source), Some(first)) => Err(SaveError::CopyNotDeleted {
            copy: first.clone(),
            source: Box::new(source),
        }),
        (result, _) => result,
    }
}

fn save_with_copy(
    target: &Target,
    settings: &SaveSettings<'_>,
    copy: impl FnOnce(&Path, &Path) -> io::Result<()>,
    change: impl FnOnce(&Path) -> Result<(), StepError>,
    confirm: impl FnOnce(&Path) -> Result<(), StepError>,
) -> Result<(), SaveError> {
    let path = target.given.as_path();
    let folder = folder_of(&target.real);
    let metadata =
        std::fs::metadata(&target.real).map_err(|e| io_error(path, "read the file details", e))?;
    let name = target.real.file_name().unwrap_or_default();
    let step = |at: Step, doing: &'static str| fault::at(at).map_err(|e| io_error(path, doing, e));

    // Rule G5: the copy needs about the file's size again. Where the drive
    // cannot say what is free, the save goes ahead and a full drive fails it
    // cleanly later.
    if let Ok(free) = fsx::available_space(folder) {
        if free < metadata.len().saturating_add(SPACE_MARGIN) {
            return Err(SaveError::NotEnoughSpace { path: path.into() });
        }
    }

    // The lock on the new file. Declared first, so that it is released only
    // after the temporary names are gone.
    let mut _new = None;
    // Removed when dropped, so on every early return and on a panic.
    let mut temp = Scratch::new(folder, Kind::Copy, name)
        .map_err(|e| io_error(path, "create a temporary copy", e))?;
    step(Step::Reserved, "create a temporary copy")?;

    // Who else may read the file besides its permission bits (access control
    // lists, `access_rules`): a save that could not keep the copy as private
    // as the original is refused before anything is copied.
    target.check_name()?;
    let original = match target.named {
        true => companion::open_named(&target.real, false),
        false => File::open(&target.real),
    }
    .map_err(|e| io_error(path, "open the file", e))?;
    let original_identity = target.stamp.identity;
    let still_the_original =
        || stamp(&target.real).is_ok_and(|(now, _)| now.identity == original_identity);
    access_rules::check_before_copying(&original, &target.real, &still_the_original, folder)
        .map_err(|reason| target.refusal(&reason))?;

    // A companion file is copied from the handle already open and checked, so
    // that nothing put at its name meanwhile is followed or waited for.
    if target.named {
        target.check_name()?;
        step(Step::Copying, "copy the file")?;
        copy_open_file(&original, &target.real, temp.path())
    } else {
        copy(&target.real, temp.path())
    }
    .map_err(|e| io_error(path, "copy the file", e))?;
    step(Step::Copied, "copy the file")?;

    // Just after the copy exists, before a byte is changed in it: whatever
    // access rules it got from its folder come off, so that its permission
    // bits alone decide who may read it until the original's own are put on.
    let copy_handle = OpenOptions::new()
        .read(true)
        .write(true)
        .open(temp.path())
        .map_err(|e| io_error(path, "open the temporary copy", e))?;
    let copy_identity = stamp(temp.path())
        .map_err(|e| io_error(path, "read the temporary copy", e))?
        .0
        .identity;
    let still_the_copy = || stamp(temp.path()).is_ok_and(|(now, _)| now.identity == copy_identity);
    access_rules::make_private(
        &copy_handle,
        temp.path(),
        &still_the_copy,
        &target.real,
        &still_the_original,
    )
    .map_err(|reason| target.refusal(&reason))?;
    drop(copy_handle);

    change(temp.path()).map_err(|e| match e {
        StepError::Io(e) => io_error(path, "write the temporary copy", e),
        StepError::Other(reason) => SaveError::Write {
            path: path.into(),
            reason,
        },
        StepError::Refused(reason) => SaveError::NotConfirmed {
            path: path.into(),
            reason,
        },
    })?;
    step(Step::Changed, "write the temporary copy")?;

    confirm(temp.path()).map_err(|e| match e {
        StepError::Io(e) => io_error(path, "check the temporary copy", e),
        StepError::Other(reason) | StepError::Refused(reason) => SaveError::NotConfirmed {
            path: path.into(),
            reason,
        },
    })?;

    // Opened first: the details given next may not allow opening it later.
    let handle = OpenOptions::new()
        .read(true)
        .write(true)
        .open(temp.path())
        .map_err(|e| io_error(path, "open the temporary copy", e))?;
    // A detail that cannot be carried over does not stop the save: it is
    // reported once the file is saved.
    let mut lost = keep_details(&target.real, &metadata, temp.path());
    // The original's own access list goes on the copy (or the save is refused
    // if it could not be carried over): the saved file is as private as the
    // original was.
    access_rules::carry_over(&original, &target.real, &still_the_original, &handle)
        .map_err(|reason| target.refusal(&reason))?;
    // Let go of the original now: on Windows a file held open cannot be
    // renamed over or replaced, and the next steps do exactly that.
    drop(original);
    if settings.keep_modification_time {
        let kept = fault::at(Step::Details)
            .and_then(|()| metadata.modified())
            .and_then(|at| handle.set_modified(at));
        if let Err(e) = kept {
            lost.push(format!("the modification date ({e})"));
        }
    }
    // Last, so that the owner, attributes and permissions are on disk too.
    handle
        .sync_all()
        .map_err(|e| io_error(path, "flush the temporary copy to disk", e))?;
    drop(handle);
    step(Step::Verified, "flush the temporary copy to disk")?;

    publish_copy(target, settings, &mut temp, lost, &mut _new)
}

/// Put the finished, flushed and confirmed copy in the file's place, under
/// every name it has: the last steps of every save.
///
/// `new_lock` receives the lock on the new file. The caller declares it before
/// the temporary, so that it is released only after the temporary names are
/// gone.
pub(crate) fn publish_copy(
    target: &Target,
    settings: &SaveSettings<'_>,
    temp: &mut Scratch,
    lost: Vec<String>,
    new_lock: &mut Option<FileLock>,
) -> Result<(), SaveError> {
    let path = target.given.as_path();
    let folder = folder_of(&target.real);
    let step = |at: Step, doing: &'static str| fault::at(at).map_err(|e| io_error(path, doing, e));

    // The new file is locked too, before any name can lead to it.
    let (new, _) = stamp(temp.path()).map_err(|e| io_error(path, "read the temporary copy", e))?;
    let Some(locked) = lock::acquire(temp.path(), new.identity, settings, path)? else {
        return Err(SaveError::Changed { path: path.into() });
    };
    *new_lock = Some(locked);

    let report = |lost: Vec<String>| {
        for detail in lost {
            settings.report(SaveWarning::DetailNotKept {
                path: path.into(),
                detail,
            });
        }
    };
    if target.links > 1 {
        replace_all(target, temp, settings)?;
        report(lost);
        return Ok(());
    }
    if settings.is_cancelled() {
        return Err(SaveError::Cancelled { path: path.into() });
    }
    step(Step::Rename(0), "swap the new file in")?;
    // As late as possible: only the rename follows.
    target.check_not_changed()?;
    let swapped =
        fault::at(Step::Swap(0)).and_then(|()| std::fs::rename(temp.path(), &target.real));
    match swapped {
        Ok(()) => flush_folder(folder),
        // The drive cannot replace a file in one step.
        Err(e) if cannot_replace(&e) && temp.path().exists() && target.real.exists() => {
            // A companion file is never saved in two (decision D-070).
            if target.named {
                return Err(SaveError::NoOneStep { path: path.into() });
            }
            replace_in_two_steps(target, temp, settings)?;
        }
        Err(e) => return Err(io_error(path, "swap the new file in", e)),
    }
    let _ = fault::at(Step::Renamed(0));
    report(lost);
    if target.links == 0 {
        settings.warn(
            target.stamp.identity.0,
            SaveWarning::LinkCountUnknown { path: path.into() },
        );
    }
    Ok(())
}

fn copy_file(from: &Path, to: &Path) -> io::Result<()> {
    // The name does not exist yet, so on macOS this is a clone, which keeps
    // the creation time, extended attributes and access lists and takes no
    // extra space until written.
    std::fs::copy(from, to).map(|_| ())
}

/// Copy the file open as `from` to the new name `to`. On macOS a clone, as
/// [`copy_file`] makes, where the drive can. The other details are put on by
/// [`keep_details`] and `access_rules`.
#[cfg(any(target_os = "linux", target_os = "android", target_os = "macos"))]
fn copy_open_file(from: &File, _name: &Path, to: &Path) -> io::Result<()> {
    #[cfg(target_os = "macos")]
    {
        use rustix::io::Errno;
        match rustix::fs::fclonefileat(from, rustix::fs::CWD, to, rustix::fs::CloneFlags::empty()) {
            Ok(()) => return Ok(()),
            // This drive cannot clone.
            Err(Errno::NOTSUP | Errno::XDEV | Errno::INVAL) => {}
            Err(e) => return Err(e.into()),
        }
    }
    copy_open_bytes(from, to)
}

/// The content, and on macOS the extended attributes (on Linux
/// [`keep_details`] carries those), into a new file only its owner may read.
#[cfg(any(target_os = "linux", target_os = "android", target_os = "macos"))]
fn copy_open_bytes(mut from: &File, to: &Path) -> io::Result<()> {
    use std::io::Seek;
    use std::os::unix::fs::OpenOptionsExt;
    let mut copy = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(to)?;
    from.rewind()?;
    io::copy(&mut from, &mut copy)?;
    #[cfg(target_os = "macos")]
    {
        use xattr::FileExt;
        match from.list_xattr() {
            Ok(names) => {
                for name in names {
                    let Some(value) = from.get_xattr(&name)? else {
                        continue;
                    };
                    match copy.set_xattr(&name, &value) {
                        Ok(()) => {}
                        // Ones only the system may set.
                        Err(e) if e.kind() == io::ErrorKind::PermissionDenied => {}
                        Err(e) => return Err(e),
                    }
                }
            }
            Err(e) if e.kind() == io::ErrorKind::Unsupported => {}
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

/// The system's copy, which keeps extra data streams, opens by name. So hold
/// the file meanwhile in a way that stops its name being renamed, removed or
/// given to anything else.
#[cfg(windows)]
fn copy_open_file(from: &File, name: &Path, to: &Path) -> io::Result<()> {
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ, FILE_SHARE_WRITE,
    };
    let held = OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(name)?;
    if fsx::identity_of(&held)? != fsx::identity_of(from)? {
        return Err(io::Error::other("another file was given the name"));
    }
    std::fs::copy(name, to).map(|_| ())
}

/// `companion::open_named` refuses here, so this is not reached.
#[cfg(not(any(
    target_os = "linux",
    target_os = "android",
    target_os = "macos",
    windows
)))]
fn copy_open_file(_: &File, _: &Path, _: &Path) -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}

/// Put the original's creation date on the copy (macOS and Windows).
#[cfg(any(target_os = "macos", windows))]
fn keep_creation_date(metadata: &Metadata, copy: &Path) -> io::Result<()> {
    #[cfg(target_os = "macos")]
    use std::os::macos::fs::FileTimesExt;
    #[cfg(windows)]
    use std::os::windows::fs::FileTimesExt;
    let created = metadata.created()?;
    let file = OpenOptions::new().write(true).open(copy)?;
    file.set_times(std::fs::FileTimes::new().set_created(created))
}

/// Give the copy the original's extended attributes (Linux), owner, group and
/// permissions. Returns what could not be carried over.
pub(crate) fn keep_details(original: &Path, metadata: &Metadata, copy: &Path) -> Vec<String> {
    let mut lost = Vec::new();
    #[cfg(target_os = "linux")]
    match xattr::list(original) {
        Ok(names) => {
            for name in names {
                let kept = xattr::get(original, &name)
                    .and_then(|v| v.map_or(Ok(()), |v| xattr::set(copy, &name, &v)));
                if let Err(e) = kept {
                    lost.push(format!("the extended attribute {name:?} ({e})"));
                }
            }
        }
        // A file system without them has none to lose.
        Err(e) if e.kind() == io::ErrorKind::Unsupported => {}
        Err(e) => lost.push(format!("the extended attributes ({e})")),
    }
    #[cfg(not(target_os = "linux"))]
    let _ = original;

    #[cfg(unix)]
    {
        use std::os::unix::fs::{chown, MetadataExt};
        // Changing the owner needs privilege; the group often does not.
        if chown(copy, Some(metadata.uid()), Some(metadata.gid())).is_err() {
            let _ = chown(copy, None, Some(metadata.gid()));
        }
        if let Ok(now) = std::fs::metadata(copy) {
            if now.uid() != metadata.uid() {
                lost.push("the owner".into());
            }
            if now.gid() != metadata.gid() {
                lost.push("the group".into());
            }
        }
    }

    // The creation date (rule A14). macOS and Windows keep one; the copy's is
    // its own, so the original's is put on it. Linux has none to set.
    #[cfg(any(target_os = "macos", windows))]
    if let Err(e) = keep_creation_date(metadata, copy) {
        lost.push(format!("the creation date ({e})"));
    }

    // Windows extra data streams ("file:stream") come with the copy itself:
    // `std::fs::copy` is `CopyFileExW`, which copies every stream. Nothing here
    // needs to (and no `unsafe` code does) copy them again.

    // Last: changing the owner can clear permission bits.
    let permissions = fault::at(Step::Details)
        .and_then(|()| std::fs::set_permissions(copy, metadata.permissions()));
    if let Err(e) = permissions {
        lost.push(format!("the permissions ({e})"));
    }
    lost
}

#[cfg(test)]
mod tests {
    use super::*;

    const ORIGINAL: &[u8] = b"the original content";

    /// Where a drive cannot clone, the copy made from the open file holds the
    /// same content and (on macOS) extended attributes, and is private.
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    #[test]
    fn a_copy_from_an_open_file_keeps_content_and_attributes() {
        use std::os::unix::fs::PermissionsExt;
        let f = Folder::new();
        #[cfg(target_os = "macos")]
        xattr::set(&f.file, "com.example.tag", b"kept").unwrap();
        let open = File::open(&f.file).unwrap();
        let to = f.file.with_file_name("copy");
        copy_open_bytes(&open, &to).unwrap();
        assert_eq!(std::fs::read(&to).unwrap(), ORIGINAL);
        let mode = std::fs::metadata(&to).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        #[cfg(target_os = "macos")]
        assert_eq!(
            xattr::get(&to, "com.example.tag").unwrap().as_deref(),
            Some(&b"kept"[..])
        );
    }

    struct Folder {
        dir: tempfile::TempDir,
        file: PathBuf,
        _no_starts: crate::fault::NoProgramStarts,
    }

    impl Folder {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let file = dir.path().join("track.m4a");
            std::fs::write(&file, ORIGINAL).unwrap();
            Self {
                dir,
                file,
                _no_starts: crate::fault::no_program_starts(),
            }
        }

        fn target(&self) -> Target {
            Target::open(&self.file, &SaveSettings::default()).unwrap()
        }

        fn entries(&self) -> usize {
            std::fs::read_dir(self.dir.path()).unwrap().count()
        }

        /// The original is intact and nothing else is in the folder.
        fn assert_untouched(&self) {
            assert_eq!(std::fs::read(&self.file).unwrap(), ORIGINAL);
            assert_eq!(self.entries(), 1);
        }
    }

    fn scribble(temp: &Path) -> Result<(), StepError> {
        std::fs::write(temp, b"half writ")?;
        Ok(())
    }

    fn save(
        target: &Target,
        change: impl FnOnce(&Path) -> Result<(), StepError>,
        confirm: impl FnOnce(&Path) -> Result<(), StepError>,
    ) -> Result<(), SaveError> {
        super::save(target, &SaveSettings::default(), change, confirm)
    }

    fn approve(_: &Path) -> Result<(), StepError> {
        Ok(())
    }

    /// A private file (0600, no list of its own) in a folder whose access
    /// list passes "everyone may read" on to every new file. Either the save
    /// succeeds and the saved file has no list of its own, or (macOS, where
    /// the read-back showed the copy had the entry) it is refused with the
    /// file as it was. Either way it stays 0600 and is never exposed.
    #[cfg(unix)]
    #[test]
    fn a_folder_that_passes_access_rules_on_never_exposes_the_file() {
        use std::os::unix::fs::PermissionsExt;
        let f = Folder::new();
        std::fs::set_permissions(&f.file, std::fs::Permissions::from_mode(0o600)).unwrap();
        if let Err(why) = crate::access_rules::add_entry(
            f.dir.path(),
            "everyone allow read,file_inherit",
            "d:o::r",
        ) {
            eprintln!("skipped: {why}");
            return;
        }
        let result = save(&f.target(), scribble, approve);
        let mode = std::fs::metadata(&f.file).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        match result {
            Ok(()) => {}
            Err(error) => {
                // Only where the read-back of the copy showed it exposed.
                assert!(std::env::consts::OS == "macos", "{error}");
                assert!(
                    error.to_string().contains("more than the file's own"),
                    "{error}"
                );
                assert_eq!(std::fs::read(&f.file).unwrap(), ORIGINAL);
            }
        }
        assert_eq!(
            crate::access_rules::entries_on(&f.file),
            0,
            "{}",
            crate::access_rules::rules_of(&f.file)
        );
        assert_eq!(f.entries(), 1);
    }

    /// A file with an access list of its own: either saved with the same list,
    /// or (macOS, where the read-back of the copy shows the list did not come
    /// across) refused with the file unchanged. Never saved with the list lost.
    #[cfg(unix)]
    #[test]
    fn a_file_with_its_own_access_list_is_saved_and_keeps_it() {
        let f = Folder::new();
        if let Err(why) =
            crate::access_rules::add_entry(&f.file, "everyone allow read", "u:nobody:r")
        {
            eprintln!("skipped: {why}");
            return;
        }
        let before = crate::access_rules::rules_of(&f.file);
        match save(&f.target(), scribble, approve) {
            Ok(()) => {
                assert_eq!(std::fs::read(&f.file).unwrap(), b"half writ");
                assert_eq!(crate::access_rules::rules_of(&f.file), before);
            }
            Err(error) => {
                assert!(std::env::consts::OS == "macos", "{error}");
                assert!(error.to_string().contains("carry them over"), "{error}");
                assert_eq!(std::fs::read(&f.file).unwrap(), ORIGINAL);
                assert_eq!(crate::access_rules::rules_of(&f.file), before);
            }
        }
    }

    #[test]
    fn success_swaps_the_new_content_in() {
        let f = Folder::new();
        save(&f.target(), scribble, approve).unwrap();
        assert_eq!(std::fs::read(&f.file).unwrap(), b"half writ");
        assert_eq!(f.entries(), 1);
    }

    #[test]
    fn the_original_is_whole_at_every_moment_before_the_swap() {
        let f = Folder::new();
        save(
            &f.target(),
            |temp| {
                assert_eq!(std::fs::read(temp)?, ORIGINAL);
                scribble(temp)?;
                assert_eq!(std::fs::read(&f.file)?, ORIGINAL);
                Ok(())
            },
            |_| {
                assert_eq!(std::fs::read(&f.file)?, ORIGINAL);
                Ok(())
            },
        )
        .unwrap();
    }

    #[test]
    fn a_failed_write_leaves_the_original() {
        let f = Folder::new();
        let error = save(
            &f.target(),
            |temp| {
                scribble(temp)?;
                Err(StepError::Other("interrupted".into()))
            },
            approve,
        )
        .unwrap_err();
        assert!(matches!(error, SaveError::Write { .. }));
        f.assert_untouched();
    }

    #[test]
    fn a_panic_during_the_write_leaves_the_original() {
        let f = Folder::new();
        let target = f.target();
        let result = std::panic::catch_unwind(|| {
            save(
                &target,
                |temp| {
                    scribble(temp)?;
                    panic!("crash");
                },
                approve,
            )
        });
        assert!(result.is_err());
        f.assert_untouched();
    }

    #[test]
    fn a_failed_read_back_leaves_the_original() {
        let f = Folder::new();
        let error = save(&f.target(), scribble, |_| {
            Err(StepError::Refused("wrong tags".into()))
        })
        .unwrap_err();
        assert!(matches!(error, SaveError::NotConfirmed { .. }));
        assert!(error.to_string().contains("left unchanged"));
        f.assert_untouched();
    }

    #[test]
    fn a_full_disk_is_named_and_leaves_the_original() {
        let full = || io::Error::from(io::ErrorKind::StorageFull);
        let f = Folder::new();
        let copying = save_with_copy(
            &f.target(),
            &SaveSettings::default(),
            |_, to| {
                std::fs::write(to, b"the ori")?;
                Err(full())
            },
            scribble,
            approve,
        )
        .unwrap_err();
        let writing = save(&f.target(), |_| Err(StepError::Io(full())), approve).unwrap_err();
        for error in [copying, writing] {
            assert!(matches!(error, SaveError::NotEnoughSpace { .. }), "{error}");
            assert!(error.to_string().contains("not enough disk space"));
        }
        f.assert_untouched();
    }

    #[cfg(unix)]
    #[test]
    fn the_operating_systems_full_disk_code_is_recognised() {
        // 28 is ENOSPC on Linux and macOS.
        assert!(is_out_of_space(&io::Error::from_raw_os_error(28)));
    }

    /// Run a save during which `interfere` plays another program.
    fn interrupted_by(interfere: impl FnOnce(&Folder)) -> (Folder, SaveError) {
        let f = Folder::new();
        let target = f.target();
        let error = save(
            &target,
            |temp| {
                interfere(&f);
                scribble(temp)
            },
            approve,
        )
        .unwrap_err();
        (f, error)
    }

    #[test]
    fn another_programs_change_is_never_overwritten() {
        // A new length.
        let (f, error) = interrupted_by(|f| {
            std::fs::write(&f.file, b"another program's change").unwrap();
        });
        assert!(matches!(error, SaveError::Changed { .. }), "{error}");
        assert_eq!(std::fs::read(&f.file).unwrap(), b"another program's change");
        assert_eq!(f.entries(), 1);

        // The same length, a new modification time.
        let (f, _) = interrupted_by(|f| {
            let file = OpenOptions::new().write(true).open(&f.file).unwrap();
            file.set_modified(SystemTime::UNIX_EPOCH).unwrap();
        });
        assert_eq!(std::fs::read(&f.file).unwrap(), ORIGINAL);
        assert_eq!(f.entries(), 1);

        // Another file under the same name, with the same length and time.
        let (f, _) = interrupted_by(|f| {
            let modified = std::fs::metadata(&f.file).unwrap().modified().unwrap();
            let other = f.dir.path().join("other");
            std::fs::write(&other, b"THE ORIGINAL CONTENT").unwrap();
            let file = OpenOptions::new().write(true).open(&other).unwrap();
            file.set_modified(modified).unwrap();
            drop(file);
            std::fs::rename(&other, &f.file).unwrap();
        });
        if cfg!(any(unix, windows)) {
            assert_eq!(std::fs::read(&f.file).unwrap(), b"THE ORIGINAL CONTENT");
        }
    }

    #[test]
    fn a_change_between_reading_and_saving_is_noticed() {
        let f = Folder::new();
        let target = f.target();
        std::fs::write(&f.file, b"changed after we read it").unwrap();
        assert!(save(&target, scribble, approve).is_err());
        assert_eq!(std::fs::read(&f.file).unwrap(), b"changed after we read it");
    }

    #[cfg(unix)]
    #[test]
    fn links_are_followed_when_a_path_cannot_be_canonicalised() {
        let f = Folder::new();
        let first = f.dir.path().join("first");
        let second = f.dir.path().join("second");
        std::os::unix::fs::symlink("track.m4a", &second).unwrap();
        std::os::unix::fs::symlink(&second, &first).unwrap();
        let broken = |_: &Path| Err(io::Error::other("not supported here"));
        assert_eq!(resolve(&first, broken).unwrap(), f.file);
        assert_eq!(resolve(&f.file, broken).unwrap(), f.file);
        assert!(resolve(&f.dir.path().join("missing"), broken).is_err());
        std::os::unix::fs::symlink("loop", f.dir.path().join("loop")).unwrap();
        assert!(resolve(&f.dir.path().join("loop"), broken).is_err());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn extended_attributes_are_kept() {
        let f = Folder::new();
        // Some file systems have no user attributes.
        if xattr::set(&f.file, "user.meedya.test", b"kept").is_err() {
            return;
        }
        save(&f.target(), scribble, approve).unwrap();
        assert_eq!(
            xattr::get(&f.file, "user.meedya.test").unwrap().as_deref(),
            Some(&b"kept"[..])
        );
    }

    #[cfg(any(unix, windows))]
    #[test]
    fn a_name_added_during_a_save_stops_it() {
        let (f, error) = interrupted_by(|f| {
            std::fs::hard_link(&f.file, f.dir.path().join("other")).unwrap();
        });
        assert!(matches!(error, SaveError::Changed { .. }), "{error}");
        assert_eq!(std::fs::read(&f.file).unwrap(), ORIGINAL);
        assert_eq!(f.entries(), 2);
    }

    /// A file with another name is not touched without the app's folders, and
    /// a rejected change says so.
    #[cfg(any(unix, windows))]
    #[test]
    fn a_hard_linked_file_is_never_written_to() {
        let f = Folder::new();
        let other = f.dir.path().join("other");
        std::fs::hard_link(&f.file, &other).unwrap();
        let rejected = save(
            &f.target(),
            |_| Err(StepError::Other("damaged".into())),
            approve,
        )
        .unwrap_err();
        assert!(
            rejected.to_string().contains("left unchanged"),
            "{rejected}"
        );
        // The default settings name no folders to find the other name in.
        let refused = save(&f.target(), scribble, approve).unwrap_err();
        assert!(
            matches!(refused, SaveError::NamesNotAllFound { expected: 2, .. }),
            "{refused}"
        );
        assert_eq!(std::fs::read(&other).unwrap(), ORIGINAL);
        assert_eq!(f.entries(), 2);
    }
}
