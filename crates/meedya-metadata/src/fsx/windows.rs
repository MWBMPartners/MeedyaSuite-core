// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.
//
// Windows. Not run by this crate's tests on a Windows machine yet: it is
// compile-checked only (see docs/decisions).

use std::fs::{File, OpenOptions};
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};

use windows_sys::Win32::Storage::FileSystem::{
    FileAttributeTagInfo, GetDiskFreeSpaceExW, GetDriveTypeW, GetFileInformationByHandleEx,
    MoveFileExW, FILE_ATTRIBUTE_OFFLINE, FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS,
    FILE_ATTRIBUTE_RECALL_ON_OPEN, FILE_ATTRIBUTE_REPARSE_POINT, FILE_ATTRIBUTE_TAG_INFO,
    FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
};

use windows_sys::Win32::Foundation::CloseHandle;
use windows_sys::Win32::System::Threading::{
    GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
};

use super::{LinkKind, NoReplace, TrashKind};

const DRIVE_REMOVABLE: u32 = 2;
const DRIVE_FIXED: u32 = 3;
const DRIVE_REMOTE: u32 = 4;
const DRIVE_CDROM: u32 = 5;
const DRIVE_RAMDISK: u32 = 6;
const IO_REPARSE_TAG_SYMLINK: u32 = 0xA000_000C;
const IO_REPARSE_TAG_MOUNT_POINT: u32 = 0xA000_0003;
/// Cloud placeholders (OneDrive and the like) and the compression marker are
/// ordinary files to us; whether their content is here is `is_cloud_only`.
const IO_REPARSE_TAG_CLOUD: u32 = 0x9000_001A;
const IO_REPARSE_TAG_WOF: u32 = 0x8000_0017;

fn wide(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain(Some(0)).collect()
}

pub(super) fn rename_no_replace(from: &Path, to: &Path) -> io::Result<NoReplace> {
    let (from, to) = (wide(from), wide(to));
    // SAFETY: both are NUL-ended UTF-16 strings that live for the call. Flag 0
    // is "do not replace an existing file", so an existing name is the error
    // ERROR_ALREADY_EXISTS (`AlreadyExists`).
    let moved = unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), 0) };
    if moved == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(NoReplace::Done)
}

/// FAT and exFAT answer "incorrect function" or "not supported".
pub(super) fn links_not_supported(e: &io::Error) -> bool {
    e.kind() == io::ErrorKind::Unsupported || matches!(e.raw_os_error(), Some(1 | 50))
}

/// Opened so that no one else can open it: Windows' own lock.
pub(super) fn exclusive_options(options: &mut OpenOptions) {
    options.share_mode(0);
}

pub(super) fn lock(_: &File) -> io::Result<bool> {
    // The sharing mode given when it was created is the lock.
    Ok(true)
}

pub(super) fn identity(file: &File) -> io::Result<(u64, u64)> {
    let i = winapi_util::file::information(file)?;
    Ok((i.volume_serial_number(), i.file_index()))
}

/// The reparse tag of what stands at `path`, without following it.
fn reparse_tag(path: &Path) -> io::Result<u32> {
    let file = OpenOptions::new()
        .access_mode(0)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS)
        .open(path)?;
    // SAFETY: plain numbers, for which all zeros is a value.
    let mut info: FILE_ATTRIBUTE_TAG_INFO = unsafe { std::mem::zeroed() };
    // SAFETY: the handle is open for the call, and the buffer is a
    // `FILE_ATTRIBUTE_TAG_INFO` of the size given.
    let answered = unsafe {
        GetFileInformationByHandleEx(
            file.as_raw_handle() as _,
            FileAttributeTagInfo,
            std::ptr::addr_of_mut!(info).cast(),
            std::mem::size_of::<FILE_ATTRIBUTE_TAG_INFO>() as u32,
        )
    };
    if answered == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(info.ReparseTag)
}

/// Opened for its attributes only, which a sharing mode of "none" on another
/// handle does not refuse, and without following a reparse point.
pub(super) fn identity_at(path: &Path) -> io::Result<(u64, u64)> {
    let file = OpenOptions::new()
        .access_mode(0)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS)
        .open(path)?;
    identity(&file)
}

pub(super) fn link_kind(path: &Path) -> io::Result<LinkKind> {
    let metadata = match path.symlink_metadata() {
        Ok(m) => m,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(LinkKind::Missing),
        Err(e) => return Err(e),
    };
    if metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0 {
        return Ok(LinkKind::Plain);
    }
    let tag = reparse_tag(path)?;
    Ok(match tag {
        IO_REPARSE_TAG_SYMLINK => LinkKind::Symlink,
        IO_REPARSE_TAG_MOUNT_POINT => LinkKind::WindowsJunction,
        IO_REPARSE_TAG_WOF => LinkKind::Plain,
        // The cloud tags differ in one hex digit (0x9000_X01A).
        t if t & 0xFFFF_0FFF == IO_REPARSE_TAG_CLOUD => LinkKind::Plain,
        _ => LinkKind::OtherReparse,
    })
}

pub(super) fn resolve_mac_alias(_: &Path) -> io::Result<Option<std::path::PathBuf>> {
    Ok(None)
}

pub(super) fn is_cloud_only(path: &Path) -> io::Result<bool> {
    let attributes = path.symlink_metadata()?.file_attributes();
    let cloud = FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS
        | FILE_ATTRIBUTE_RECALL_ON_OPEN
        | FILE_ATTRIBUTE_OFFLINE;
    Ok(attributes & cloud != 0)
}

pub(super) fn available_space(folder: &Path) -> io::Result<u64> {
    let name = wide(folder);
    let mut available: u64 = 0;
    // SAFETY: `name` is NUL-ended and `available` is a u64 that lives for the
    // call; the two other results are not wanted (null).
    let answered = unsafe {
        GetDiskFreeSpaceExW(
            name.as_ptr(),
            &mut available,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    if answered == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(available)
}

/// The root of the drive that holds `path` (`C:\` or `\\server\share\`).
fn drive_root(path: &Path) -> Option<PathBuf> {
    use std::path::{Component, Prefix};
    let full = std::fs::canonicalize(path).ok()?;
    let root: PathBuf = match full.components().next()? {
        Component::Prefix(prefix) => match prefix.kind() {
            Prefix::VerbatimDisk(d) | Prefix::Disk(d) => format!("{}:\\", d as char).into(),
            Prefix::VerbatimUNC(server, share) | Prefix::UNC(server, share) => {
                let mut r = std::ffi::OsString::from("\\\\");
                r.push(server);
                r.push("\\");
                r.push(share);
                r.push("\\");
                r.into()
            }
            _ => return None,
        },
        _ => return None,
    };
    Some(root)
}

pub(super) fn trash_kind(path: &Path) -> TrashKind {
    let Some(root) = drive_root(path) else {
        return TrashKind::Unknown;
    };
    let name = wide(&root);
    // SAFETY: `name` is a NUL-ended UTF-16 string that lives for the call.
    match unsafe { GetDriveTypeW(name.as_ptr()) } {
        DRIVE_FIXED => TrashKind::Available,
        DRIVE_REMOTE | DRIVE_CDROM | DRIVE_RAMDISK => TrashKind::None,
        // A removable drive has a Recycle Bin only if it holds one.
        DRIVE_REMOVABLE if root.join("$Recycle.Bin").is_dir() => TrashKind::Available,
        DRIVE_REMOVABLE => TrashKind::None,
        _ => TrashKind::Unknown,
    }
}

pub(super) fn is_network(path: &Path) -> Option<bool> {
    let root = drive_root(path)?;
    let name = wide(&root);
    // SAFETY: as for `trash_kind`.
    let kind = unsafe { GetDriveTypeW(name.as_ptr()) };
    match kind {
        0 | 1 => None,
        k => Some(k == DRIVE_REMOTE),
    }
}

pub(super) fn process_alive(pid: u32) -> Option<bool> {
    const STILL_ACTIVE: u32 = 259;
    // ERROR_INVALID_PARAMETER: no process has that number.
    const NO_SUCH_PROCESS: i32 = 87;
    // SAFETY: the handle is used only for this call and closed after it.
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle.is_null() {
            return match io::Error::last_os_error().raw_os_error() {
                Some(NO_SUCH_PROCESS) => Some(false),
                // Access denied: it exists.
                Some(5) => Some(true),
                _ => None,
            };
        }
        let mut code = 0u32;
        let known = GetExitCodeProcess(handle, &mut code) != 0;
        CloseHandle(handle);
        known.then_some(code == STILL_ACTIVE)
    }
}
