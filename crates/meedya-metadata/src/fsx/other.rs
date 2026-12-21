// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.
//
// Systems with no support here: every question gets the honest "cannot".

use std::fs::{File, OpenOptions};
use std::io;
use std::path::Path;

use super::{LinkKind, NoReplace, TrashKind};

pub(super) fn rename_no_replace(_: &Path, _: &Path) -> io::Result<NoReplace> {
    Ok(NoReplace::Unsupported)
}

pub(super) fn links_not_supported(e: &io::Error) -> bool {
    e.kind() == io::ErrorKind::Unsupported
}

pub(super) fn exclusive_options(_: &mut OpenOptions) {}

pub(super) fn try_lock_file(file: &File) -> io::Result<bool> {
    use std::fs::TryLockError;
    match file.try_lock() {
        Ok(()) => Ok(true),
        Err(TryLockError::WouldBlock) => Ok(false),
        Err(TryLockError::Error(e)) => Err(e),
    }
}

pub(super) fn lock(_: &File) -> io::Result<bool> {
    Ok(true)
}

pub(super) fn identity(_: &File) -> io::Result<(u64, u64)> {
    Err(io::ErrorKind::Unsupported.into())
}

pub(super) fn identity_at(_: &Path) -> io::Result<(u64, u64)> {
    Err(io::ErrorKind::Unsupported.into())
}

pub(super) fn link_kind(path: &Path) -> io::Result<LinkKind> {
    match path.symlink_metadata() {
        Ok(m) if m.file_type().is_symlink() => Ok(LinkKind::Symlink),
        Ok(_) => Ok(LinkKind::Plain),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(LinkKind::Missing),
        Err(e) => Err(e),
    }
}

pub(super) fn resolve_mac_alias(_: &Path) -> io::Result<Option<std::path::PathBuf>> {
    Ok(None)
}

pub(super) fn is_cloud_only(_: &Path) -> io::Result<bool> {
    Ok(false)
}

pub(super) fn available_space(_: &Path) -> io::Result<u64> {
    Err(io::ErrorKind::Unsupported.into())
}

pub(super) fn trash_kind(_: &Path) -> TrashKind {
    TrashKind::Unknown
}

pub(super) fn is_network(_: &Path) -> Option<bool> {
    None
}

pub(super) fn process_alive(_: u32) -> Option<bool> {
    None
}
