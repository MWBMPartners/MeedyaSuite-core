// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.
//
// Linux, Android and macOS. Only safe code: the system calls go through
// `rustix`, and macOS alias and cloud flags through std and `xattr`.

use std::fs::{File, OpenOptions, TryLockError};
use std::io;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use rustix::fs::{renameat_with, RenameFlags, CWD};
use rustix::io::Errno;

use super::{LinkKind, NoReplace, TrashKind};

pub(super) fn rename_no_replace(from: &Path, to: &Path) -> io::Result<NoReplace> {
    match renameat_with(CWD, from, CWD, to, RenameFlags::NOREPLACE) {
        Ok(()) => Ok(NoReplace::Done),
        // The drive does not know the flag (NFS, some FUSE, exFAT or SMB on
        // macOS), or the system is too old for it.
        Err(Errno::INVAL | Errno::NOSYS | Errno::NOTSUP) => Ok(NoReplace::Unsupported),
        Err(e) => Err(e.into()),
    }
}

/// A drive without hard links answers "not supported" (macOS exFAT, SMB), or
/// "not permitted" (Linux FAT).
pub(super) fn links_not_supported(e: &io::Error) -> bool {
    e.kind() == io::ErrorKind::Unsupported
        || matches!(
            e.raw_os_error().map(Errno::from_raw_os_error),
            Some(Errno::NOTSUP | Errno::PERM | Errno::MLINK)
        )
}

pub(super) fn exclusive_options(_: &mut OpenOptions) {}

pub(super) fn try_lock_file(file: &File) -> io::Result<bool> {
    lock(file)
}

pub(super) fn unlock_file(file: &File) -> io::Result<()> {
    file.unlock()
}

pub(super) fn lock(file: &File) -> io::Result<bool> {
    match file.try_lock() {
        Ok(()) => Ok(true),
        Err(TryLockError::WouldBlock) => Ok(false),
        Err(TryLockError::Error(e)) => Err(e),
    }
}

pub(super) fn identity(file: &File) -> io::Result<(u64, u64)> {
    let m = file.metadata()?;
    Ok((m.dev(), m.ino()))
}

pub(super) fn identity_at(path: &Path) -> io::Result<(u64, u64)> {
    let m = path.symlink_metadata()?;
    Ok((m.dev(), m.ino()))
}

pub(super) fn link_kind(path: &Path) -> io::Result<LinkKind> {
    let metadata = match path.symlink_metadata() {
        Ok(m) => m,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(LinkKind::Missing),
        Err(e) => return Err(e),
    };
    if metadata.file_type().is_symlink() {
        return Ok(LinkKind::Symlink);
    }
    if metadata.is_file() && is_mac_alias(path) {
        return Ok(LinkKind::MacAlias);
    }
    Ok(LinkKind::Plain)
}

/// Finder's alias flag: bit `kIsAlias` (0x8000) of the Finder flags, the two
/// bytes at offset 8 of the 32-byte `com.apple.FinderInfo` attribute.
#[cfg(target_os = "macos")]
fn is_mac_alias(path: &Path) -> bool {
    const IS_ALIAS: u16 = 0x8000;
    match xattr::get(path, "com.apple.FinderInfo") {
        Ok(Some(info)) if info.len() >= 10 => {
            u16::from_be_bytes([info[8], info[9]]) & IS_ALIAS != 0
        }
        _ => false,
    }
}

#[cfg(not(target_os = "macos"))]
fn is_mac_alias(_: &Path) -> bool {
    false
}

/// Follow the alias at `path` to the file it stands for, with the system's own
/// call (never mounting a drive or asking the person anything). `Ok(None)`: it
/// is not an alias. An alias whose target is gone is an error.
#[cfg(target_os = "macos")]
pub(super) fn resolve_mac_alias(path: &Path) -> io::Result<Option<PathBuf>> {
    if !matches!(link_kind(path)?, LinkKind::MacAlias) {
        return Ok(None);
    }
    // Everything the system call makes is released when the pool ends, even on
    // a thread (a worker, a test) that has no run loop to do it.
    objc2::rc::autoreleasepool(|_| resolve_in_pool(path)).map(Some)
}

#[cfg(target_os = "macos")]
fn resolve_in_pool(path: &Path) -> io::Result<PathBuf> {
    use objc2_foundation::{NSString, NSURLBookmarkResolutionOptions, NSURL};
    let text = path
        .to_str()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "the path is not text"))?;
    let alias = NSURL::fileURLWithPath(&NSString::from_str(text));
    let target = NSURL::URLByResolvingAliasFileAtURL_options_error(
        &alias,
        NSURLBookmarkResolutionOptions::WithoutUI | NSURLBookmarkResolutionOptions::WithoutMounting,
    )
    .map_err(|e| {
        io::Error::new(
            io::ErrorKind::NotFound,
            format!(
                "the alias's target could not be found: {}",
                e.localizedDescription()
            ),
        )
    })?;
    let resolved = target
        .path()
        .map(|p| PathBuf::from(p.to_string()))
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "the alias has no target"))?;
    Ok(resolved)
}

#[cfg(not(target_os = "macos"))]
pub(super) fn resolve_mac_alias(_: &Path) -> io::Result<Option<PathBuf>> {
    Ok(None)
}

/// macOS marks a file whose content is not on the disk with `SF_DATALESS`.
#[cfg(target_os = "macos")]
pub(super) fn is_cloud_only(path: &Path) -> io::Result<bool> {
    use std::os::macos::fs::MetadataExt as _;
    const SF_DATALESS: u32 = 0x4000_0000;
    Ok(path.symlink_metadata()?.st_flags() & SF_DATALESS != 0)
}

#[cfg(not(target_os = "macos"))]
pub(super) fn is_cloud_only(path: &Path) -> io::Result<bool> {
    // Linux has no such files; a missing file still is an error.
    path.symlink_metadata().map(|_| false)
}

pub(super) fn available_space(folder: &Path) -> io::Result<u64> {
    let v = rustix::fs::statvfs(folder)?;
    Ok(v.f_bavail.saturating_mul(v.f_frsize))
}

/// The folder in which the person's own Trash is, and its drive.
fn home_device() -> Option<u64> {
    let home = std::env::var_os("HOME")?;
    std::fs::metadata(PathBuf::from(home)).ok().map(|m| m.dev())
}

#[cfg(target_os = "macos")]
pub(super) fn trash_kind(path: &Path) -> TrashKind {
    let Ok(metadata) = std::fs::metadata(path) else {
        return TrashKind::Unknown;
    };
    if home_device() == Some(metadata.dev()) {
        return TrashKind::Available;
    }
    // Another volume: its own `.Trashes` exists on local volumes; a network
    // volume has none.
    match is_network(path) {
        Some(true) => TrashKind::None,
        Some(false) => TrashKind::Available,
        None => TrashKind::Unknown,
    }
}

/// freedesktop.org Trash rules: the home drive uses the person's own folder;
/// another drive needs a `.Trash/<uid>` or `.Trash-<uid>` at its top, or room
/// to create one.
#[cfg(not(target_os = "macos"))]
pub(super) fn trash_kind(path: &Path) -> TrashKind {
    use std::os::unix::fs::PermissionsExt;
    let Ok(metadata) = std::fs::metadata(path) else {
        return TrashKind::Unknown;
    };
    let device = metadata.dev();
    match home_device() {
        Some(home) if home == device => return TrashKind::Available,
        Some(_) => {}
        None => return TrashKind::Unknown,
    }
    // The top of the drive: the highest folder still on it.
    let Ok(start) = std::fs::canonicalize(path) else {
        return TrashKind::Unknown;
    };
    let mut top = start.as_path();
    for parent in start.ancestors().skip(1) {
        match std::fs::metadata(parent) {
            Ok(m) if m.dev() == device => top = parent,
            _ => break,
        }
    }
    let uid = rustix::process::getuid().as_raw();
    let own = top.join(format!(".Trash-{uid}"));
    let shared = top.join(".Trash");
    let usable = |p: &Path| {
        std::fs::metadata(p)
            .map(|m| m.is_dir() && m.permissions().mode() & 0o200 != 0)
            .unwrap_or(false)
    };
    if usable(&own) || (shared.join(uid.to_string()).is_dir() && usable(&shared)) {
        return TrashKind::Available;
    }
    // None yet: one can be made only where the top folder can be written to.
    match rustix::fs::access(top, rustix::fs::Access::WRITE_OK) {
        Ok(()) => TrashKind::Available,
        Err(Errno::ACCESS | Errno::ROFS | Errno::PERM) => TrashKind::None,
        Err(_) => TrashKind::Unknown,
    }
}

#[cfg(target_os = "macos")]
pub(super) fn is_network(path: &Path) -> Option<bool> {
    // MNT_LOCAL: the volume is on a disk of this machine.
    const MNT_LOCAL: u32 = 0x0000_1000;
    let stats = rustix::fs::statfs(path).ok()?;
    Some(stats.f_flags & MNT_LOCAL == 0)
}

#[cfg(not(target_os = "macos"))]
pub(super) fn is_network(path: &Path) -> Option<bool> {
    use rustix::fs::statfs;
    // Magic numbers of the network file systems (`statfs(2)`).
    const NETWORK: [u32; 6] = [
        0x6969,      // NFS
        0xFF53_4D42, // CIFS
        0x517B,      // SMB
        0x0BD0_0BD0, // Lustre
        0x7461_636F, // OCFS2
        0x6165_676C, // PVFS2
    ];
    let stats = statfs(path).ok()?;
    Some(NETWORK.contains(&(stats.f_type as u32)))
}

pub(super) fn process_alive(pid: u32) -> Option<bool> {
    let pid = rustix::process::Pid::from_raw(i32::try_from(pid).ok()?)?;
    match rustix::process::test_kill_process(pid) {
        Ok(()) => Some(true),
        Err(Errno::SRCH) => Some(false),
        // The process exists but belongs to someone else.
        Err(Errno::PERM) => Some(true),
        Err(_) => None,
    }
}
