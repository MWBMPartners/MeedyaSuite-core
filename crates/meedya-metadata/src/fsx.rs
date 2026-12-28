// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.
//
// Drive basics for writing new files (SAFE-FILE-WRITING: B4, G2, G3, G4, G5,
// L3, K7).
//
// Everything here answers one small question about a file, a folder or a
// drive, and says honestly "cannot" where the system or drive cannot. Nothing
// here overwrites a file unless its name says so, and nothing keeps state: the
// app's settings are passed in by the callers in `publish`.
//
// `std::fs::rename` is never used to publish a new file, because it replaces
// an existing file on every system. [`rename_no_replace`] is the one way:
//
// | System  | Call                                              |
// |---------|---------------------------------------------------|
// | Linux   | `renameat2` with `RENAME_NOREPLACE` (kernel 3.15) |
// | macOS   | `renamex_np` with `RENAME_EXCL`                   |
// | Windows | `MoveFileExW` without `MOVEFILE_REPLACE_EXISTING` |
//
// A drive that refuses the flag (NFS, some FUSE, exFAT or SMB on macOS) answers
// [`NoReplace::Unsupported`], and the caller goes on to a hard link, then to
// the reservation of rule L3.

use std::fs::{File, OpenOptions};
use std::io;
use std::path::Path;

use crate::fault;

#[cfg(any(target_os = "linux", target_os = "android", target_os = "macos"))]
mod unix;
#[cfg(any(target_os = "linux", target_os = "android", target_os = "macos"))]
use unix as imp;

#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows as imp;

#[cfg(not(any(
    target_os = "linux",
    target_os = "android",
    target_os = "macos",
    windows
)))]
mod other;
#[cfg(not(any(
    target_os = "linux",
    target_os = "android",
    target_os = "macos",
    windows
)))]
use other as imp;

/// The answer of a "do this without overwriting" call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum NoReplace {
    /// Done. Nothing was overwritten.
    Done,
    /// This drive or system cannot do it in one step. Nothing was changed.
    Unsupported,
}

/// What stands at a path, as far as shortcuts go (rule G2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum LinkKind {
    /// An ordinary file or folder.
    Plain,
    /// A symbolic link.
    Symlink,
    /// A macOS alias: an ordinary-looking file that Finder follows.
    MacAlias,
    /// A Windows junction (a link to a folder).
    WindowsJunction,
    /// Any other Windows reparse point that is not a cloud or compression
    /// marker: not to be written through.
    OtherReparse,
    /// Nothing is there.
    Missing,
}

impl LinkKind {
    /// A shortcut that a new file replaces itself (G2) when overwriting is
    /// allowed: a symbolic link or an alias.
    pub fn is_replaceable_shortcut(self) -> bool {
        matches!(self, Self::Symlink | Self::MacAlias)
    }

    /// Anything that is not an ordinary file or folder or nothing.
    pub fn is_shortcut(self) -> bool {
        !matches!(self, Self::Plain | Self::Missing)
    }
}

/// Whether a drive has a Trash (rule K7).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum TrashKind {
    /// The system positively has one for this drive.
    Available,
    /// The system positively has none (a network drive, a plain USB stick).
    None,
    /// Not known. Callers treat this as "moving to the Trash failed": the file
    /// is kept, the move retried and the person told.
    Unknown,
}

/// Rename `from` to `to` in one step, never replacing `to`.
///
/// An existing `to` is the error `AlreadyExists`, and both files are left as
/// they were. `from` and `to` must be on one drive.
pub fn rename_no_replace(from: &Path, to: &Path) -> io::Result<NoReplace> {
    if fault::no_replace_unsupported() {
        return Ok(NoReplace::Unsupported);
    }
    imp::rename_no_replace(from, to)
}

/// Give `from` a further name `to`, never replacing `to` (a hard link).
///
/// `Unsupported`: the drive holds no hard links.
pub fn link_no_replace(from: &Path, to: &Path) -> io::Result<NoReplace> {
    if fault::hard_links_unsupported() {
        return Ok(NoReplace::Unsupported);
    }
    match std::fs::hard_link(from, to) {
        Ok(()) => Ok(NoReplace::Done),
        Err(e) if imp::links_not_supported(&e) => Ok(NoReplace::Unsupported),
        Err(e) => Err(e),
    }
}

/// Create an empty file at `path`, failing with `AlreadyExists` if anything is
/// there, a broken shortcut included (rule G1, and the placeholder of L3).
///
/// On Windows the file is opened so that nothing else may open it, which is
/// that system's lock; [`lock_placeholder`] has nothing more to do there.
/// `Unsupported`: the drive cannot create a file exclusively.
pub fn create_exclusive(path: &Path) -> io::Result<File> {
    if fault::exclusive_create_unsupported() {
        return Err(io::ErrorKind::Unsupported.into());
    }
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    imp::exclusive_options(&mut options);
    options.open(path)
}

/// Lock a placeholder as far as the system allows. `Ok(false)`: someone else
/// holds it. On Linux and macOS the lock is advisory: other programs may
/// ignore it.
pub fn lock_placeholder(file: &File) -> io::Result<bool> {
    if fault::locks_unsupported() {
        return Ok(true);
    }
    imp::lock(file)
}

/// Take an exclusive lock on a file that other handles may still READ. `Ok(false)`:
/// someone else holds it. An error: the drive cannot lock.
///
/// On Linux and macOS this is the whole-file advisory lock. On Windows a lock
/// is mandatory: a lock over the file's content would stop every other handle,
/// including this process's own, from reading the owner note in a lock file. So
/// there the lock covers one byte far beyond the end of the content, which
/// still keeps two lockers apart and leaves the content readable.
pub fn try_lock_file(file: &File) -> io::Result<bool> {
    imp::try_lock_file(file)
}

/// Release the lock taken by [`try_lock_file`] before the file is closed. On
/// Windows the system releases a lock at an undefined time after the handle is
/// closed, so it is released explicitly; elsewhere closing does it at once.
/// Releasing a lock that is not held is not an error.
pub fn unlock_file(file: &File) -> io::Result<()> {
    imp::unlock_file(file)
}

/// The volume and file number of an open file.
pub fn identity_of(file: &File) -> io::Result<(u64, u64)> {
    imp::identity(file)
}

/// The volume and file number of what stands at `path`, without following a
/// shortcut there.
pub fn identity_at(path: &Path) -> io::Result<(u64, u64)> {
    imp::identity_at(path)
}

/// What stands at `path`, without following it.
pub fn link_kind(path: &Path) -> io::Result<LinkKind> {
    imp::link_kind(path)
}

/// The file a macOS alias stands for, found with the system's own call.
/// `Ok(None)`: `path` is not an alias (always so on other systems). An alias
/// whose target is gone is an error.
pub fn resolve_mac_alias(path: &Path) -> io::Result<Option<std::path::PathBuf>> {
    imp::resolve_mac_alias(path)
}

/// Whether the file is listed here but its content is held only by an online
/// service (rule G3). The file is not opened. Linux has no such files.
pub fn is_cloud_only(path: &Path) -> io::Result<bool> {
    if fault::cloud_only() {
        return Ok(true);
    }
    imp::is_cloud_only(path)
}

/// Bytes a new file may use in `folder`: what is free to this program.
pub fn available_space(folder: &Path) -> io::Result<u64> {
    if let Some(bytes) = fault::free_space() {
        return Ok(bytes);
    }
    imp::available_space(folder)
}

/// Whether the drive that holds `path` has a Trash (rule K7).
pub fn trash_kind(path: &Path) -> TrashKind {
    imp::trash_kind(path)
}

/// Whether `path` is on a network drive. `None`: not known.
pub fn is_network(path: &Path) -> Option<bool> {
    imp::is_network(path)
}

/// Whether the process with this number is running on this machine. `None`:
/// the system cannot say. A number can be reused by a later process, so a
/// `true` answer never shows that the same process is still running; only
/// `false` is certain.
pub fn process_alive(pid: u32) -> Option<bool> {
    imp::process_alive(pid)
}

/// Flush a folder so that a rename in it is durable (rule G4), where the
/// system allows it. The rename has happened, so a failure is only logged.
pub fn flush_folder(folder: &Path) {
    crate::hard_links::flush_folder(folder);
}

#[cfg(test)]
mod tests;
