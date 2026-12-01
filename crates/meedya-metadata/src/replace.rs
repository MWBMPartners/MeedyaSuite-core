// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.
//
// Putting a new, checked copy in the place of a damaged file.
//
// An app that finds a file it wrote to be damaged gets a new copy elsewhere,
// checks it, and asks for it to take the damaged file's place. The damaged
// file is **not** kept (decision D-033), so this happens only while the file
// is still as it was when it was checked.
//
// It is a save like any other (`safe_save`): the same lock, the same refusals,
// every name of a hard-linked file or none, and no file edited in place. Only
// the content differs: it comes from the new copy, not from a changed copy of
// the original.
//
// This module does not check media. The caller vouches for the new copy.
//
// Consumers: MeedyaDL (repairing a download that failed its check).

use std::fs::{File, Metadata, OpenOptions};
use std::io::{self, Read, Write};
use std::path::Path;
use std::time::SystemTime;

use serde::{Deserialize, Serialize};

use crate::fault::{self, Step};
use crate::leftovers::{folder_of, Kind, Scratch};
use crate::safe_save::{
    change_time, io_error, keep_details, publish_copy, stamp, SaveError, Target,
};
use crate::save_settings::{with_retries, PendingRetry, SaveFailure, SaveSettings};

const CHUNK: usize = 1024 * 1024;

/// What tells one state of a file from another. Note it when the file is
/// checked; an app may store it to repair the file in a later run.
///
/// The change time moves with any change to the file, so an edit that restores
/// the length and the modification time is seen. So is a rename, a new tag, a
/// changed permission or attribute, or a further name, including one the app
/// itself makes (on Windows, setting a permission or attribute to what it
/// already is changes nothing). On Unix a program cannot set the change time
/// back. On Windows one can, with a low-level call made for that; an edit of the
/// same length that then puts every time back is not seen.
///
/// Take the facts only after the app's own last change (its renames, retagging
/// and hard links all count), and never in answer to
/// [`SaveError::ChangedSinceChecked`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileFacts {
    pub len: u64,
    /// `None` when the drive gives none.
    pub modified: Option<SystemTime>,
    /// Volume and file number; `(0, 0)` when the drive gives none.
    pub identity: (u64, u64),
    /// The change time (Unix `ctime`, Windows `ChangeTime`). `None` when the
    /// drive gives none: the file then cannot be shown to be unchanged, and is
    /// never replaced.
    pub changed: Option<SystemTime>,
}

/// The facts of the file at `path`, symbolic links followed.
pub fn file_facts(path: &Path) -> io::Result<FileFacts> {
    let (stamp, _) = stamp(path)?;
    Ok(FileFacts {
        len: stamp.len,
        modified: stamp.modified(),
        identity: stamp.identity,
        changed: change_time(path)?,
    })
}

/// Put `new_file`, which the caller has checked, in the place of the file at
/// `path`, only if that file still matches `expected`.
///
/// `new_file` is copied beside the file, the copy is flushed and compared with
/// it byte for byte, given the old file's permissions and other details as far
/// as the system allows, and swapped in as any save is: in one step, or under
/// every name of a hard-linked file or none (which needs
/// [`SaveSettings::journal`] and the folders holding the names). `new_file` is
/// only read, and stays where it is.
///
/// **The old content is not kept.** Call this only for a file that is not a
/// good copy.
///
/// Except where the error says otherwise ([`SaveError::Incomplete`]), a failure
/// leaves the file's content as it was. [`SaveError::ChangedSinceChecked`] is
/// final. A failure to try again later is returned as for any save; give its
/// [`PendingRetry`] back as `previous`, with the same `expected`.
///
/// A failed try that had already renamed the file or one of its names, and put
/// it back, has moved its change time: the next try, an immediate one too,
/// reports `ChangedSinceChecked`.
///
/// **After `ChangedSinceChecked`, do not take new facts.** Treat the file as
/// changed and leave it as it is. The caller cannot tell a change made by this
/// function's own undone try from one made by another program or person, and
/// checking the file again does not help, since a damaged file fails its check
/// either way: repairing it with new facts could lose somebody's edit.
///
/// `ChangedSinceChecked` covers both "the file changed" and "the drive cannot
/// show whether it changed". For the second, [`file_facts`] gives `changed` as
/// `None` (or neither a modification time nor an identity), so the caller can
/// word its message to suit.
///
/// The only exception: if a run was stopped after the swap, the file no longer
/// matches `expected` and this reports it as changed. A caller resuming a
/// repair should first compare the file with the new copy; if they match byte
/// for byte, the repair is already done.
pub fn replace_with_checked(
    path: &Path,
    new_file: &Path,
    expected: &FileFacts,
    settings: &SaveSettings<'_>,
    previous: Option<&PendingRetry>,
) -> Result<(), SaveFailure> {
    with_retries(path, settings, previous, || {
        replace_once(path, new_file, expected, settings)
    })
}

fn replace_once(
    path: &Path,
    new_file: &Path,
    expected: &FileFacts,
    settings: &SaveSettings<'_>,
) -> Result<(), SaveError> {
    // Locks the file and refuses one with an unfinished save.
    let mut target = Target::open(path, settings)?;
    let found = target.stamp();
    let now = FileFacts {
        len: found.len,
        modified: found.modified(),
        identity: found.identity,
        changed: change_time(target.path())
            .map_err(|e| io_error(path, "read the file details", e))?,
    };
    // Without a change time, or with neither a modification time nor an
    // identity, "unchanged" cannot be shown, so the file counts as changed.
    let blind = now.changed.is_none() || (now.modified.is_none() && now.identity == (0, 0));
    if now != *expected || blind {
        return Err(SaveError::ChangedSinceChecked { path: path.into() });
    }
    // Looked at again just before the swap.
    target.watch_change_time(now.changed);

    let reading = |e| io_error(path, "read the new copy", e);
    // Asked first: Windows cannot open a folder as a file.
    if !std::fs::metadata(new_file).map_err(reading)?.is_file() {
        return Err(target.refusal("the new copy is not a file"));
    }
    let (source, _) = stamp(new_file).map_err(reading)?;
    let same_file = if source.identity == (0, 0) {
        std::fs::canonicalize(new_file).map_err(reading)? == target.path()
    } else {
        source.identity == found.identity
    };
    if same_file {
        return Err(target.refusal("the new copy is the file itself"));
    }

    let metadata =
        std::fs::metadata(target.path()).map_err(|e| io_error(path, "read the file details", e))?;
    let name = target.path().file_name().unwrap_or_default();
    let step = |at: Step, doing: &'static str| fault::at(at).map_err(|e| io_error(path, doing, e));

    // The lock on the new file. Declared first, so that it is released only
    // after the temporary names are gone.
    let mut new_lock = None;
    // Removed when dropped, so on every early return and on a panic.
    let mut temp = Scratch::new(folder_of(target.path()), Kind::Copy, name)
        .map_err(|e| io_error(path, "create a temporary copy", e))?;
    step(Step::Reserved, "create a temporary copy")?;

    // Opened for writing here and kept: the details given later may not allow
    // it to be opened again.
    let mut copy = create(temp.path()).map_err(|e| io_error(path, "create a temporary copy", e))?;
    let cancelled = || SaveError::Cancelled { path: path.into() };
    let mut from = File::open(new_file).map_err(reading)?;
    if !copy_content(&mut from, &mut copy, settings)
        .map_err(|e| io_error(path, "copy the new file", e))?
    {
        return Err(cancelled());
    }
    step(Step::Copied, "copy the new file")?;
    copy.sync_all()
        .map_err(|e| io_error(path, "flush the temporary copy to disk", e))?;

    let same = same_content(new_file, temp.path(), settings)
        .map_err(|e| io_error(path, "compare the copy with the new file", e))?;
    match same {
        None => return Err(cancelled()),
        Some(false) => {
            return Err(target.refusal("the copy made beside it does not match the new copy"))
        }
        Some(true) => {}
    }
    step(Step::Changed, "compare the copy with the new file")?;

    let mut lost = other_details(target.path(), &metadata, temp.path());
    lost.extend(keep_details(target.path(), &metadata, temp.path()));
    if settings.keep_modification_time {
        let kept = fault::at(Step::Details)
            .and_then(|()| metadata.modified())
            .and_then(|at: SystemTime| copy.set_modified(at));
        if let Err(e) = kept {
            lost.push(format!("the modification date ({e})"));
        }
    }
    // Last, so that the owner, attributes and permissions are on disk too.
    copy.sync_all()
        .map_err(|e| io_error(path, "flush the temporary copy to disk", e))?;
    drop(copy);
    step(Step::Verified, "flush the temporary copy to disk")?;

    publish_copy(&target, settings, &mut temp, lost, &mut new_lock)
}

fn create(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        // Nobody else until it has the old file's permissions.
        options.mode(0o600);
    }
    options.open(path)
}

/// Fill `buffer`, or as much of it as is left.
fn fill(from: &mut impl Read, buffer: &mut [u8]) -> io::Result<usize> {
    let mut held = 0;
    while held < buffer.len() {
        match from.read(&mut buffer[held..]) {
            Ok(0) => break,
            Ok(read) => held += read,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(held)
}

/// Copy the content alone. `false`: the app asked to stop.
fn copy_content(from: &mut File, to: &mut File, settings: &SaveSettings<'_>) -> io::Result<bool> {
    let mut buffer = vec![0; CHUNK];
    loop {
        if settings.is_cancelled() {
            return Ok(false);
        }
        let read = fill(from, &mut buffer)?;
        if read == 0 {
            return Ok(true);
        }
        to.write_all(&buffer[..read])?;
    }
}

/// Whether two files hold the same bytes. `None`: the app asked to stop.
fn same_content(a: &Path, b: &Path, settings: &SaveSettings<'_>) -> io::Result<Option<bool>> {
    let (mut a, mut b) = (File::open(a)?, File::open(b)?);
    let (mut one, mut two) = (vec![0; CHUNK], vec![0; CHUNK]);
    loop {
        if settings.is_cancelled() {
            return Ok(None);
        }
        let (read_one, read_two) = (fill(&mut a, &mut one)?, fill(&mut b, &mut two)?);
        if one[..read_one] != two[..read_two] {
            return Ok(Some(false));
        }
        if read_one == 0 {
            return Ok(Some(true));
        }
    }
}

/// The details of the old file that `keep_details` leaves to the copying of a
/// file, which here copies the new file's content alone. Carries over what it
/// can; returns what the old file had and the copy does not.
#[cfg(target_os = "macos")]
fn other_details(original: &Path, metadata: &Metadata, copy: &Path) -> Vec<String> {
    use std::os::macos::fs::MetadataExt;
    /// Set by the file system for its own use, not by a person.
    const COMPRESSED_OR_TRACKED: u32 = 0x20 | 0x40;
    let mut lost = Vec::new();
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
        Err(e) if e.kind() == io::ErrorKind::Unsupported => {}
        Err(e) => lost.push(format!("the extended attributes ({e})")),
    }
    match has_access_list(original) {
        Some(false) => {}
        Some(true) => lost.push("the access list".into()),
        None => lost.push("any access list (it could not be looked for)".into()),
    }
    let flags = metadata.st_flags() & !COMPRESSED_OR_TRACKED;
    if flags != 0 {
        lost.push(format!("the file flags (such as Hidden: {flags:#x})"));
    }
    lost.extend(creation_date_lost(metadata, copy));
    lost
}

/// `None`: it cannot be told.
#[cfg(target_os = "macos")]
fn has_access_list(path: &Path) -> Option<bool> {
    use std::ffi::{c_char, c_int, c_uint, c_void, CString};
    use std::os::unix::ffi::OsStrExt;
    const ACL_TYPE_EXTENDED: c_uint = 0x100;
    extern "C" {
        fn acl_get_file(path: *const c_char, kind: c_uint) -> *mut c_void;
        fn acl_free(list: *mut c_void) -> c_int;
    }
    let name = CString::new(path.as_os_str().as_bytes()).ok()?;
    // SAFETY: `name` is a NUL-ended string that outlives the call.
    let list = unsafe { acl_get_file(name.as_ptr(), ACL_TYPE_EXTENDED) };
    if list.is_null() {
        // "No such entry": the file has no list.
        let none = io::Error::last_os_error().kind() == io::ErrorKind::NotFound;
        return none.then_some(false);
    }
    // SAFETY: `list` came from `acl_get_file` and is freed once.
    unsafe { acl_free(list) };
    Some(true)
}

#[cfg(windows)]
fn other_details(original: &Path, metadata: &Metadata, copy: &Path) -> Vec<String> {
    use std::os::windows::fs::MetadataExt;
    /// Hidden, system, and "do not index".
    const ATTRIBUTES: u32 = 0x2 | 0x4 | 0x2000;
    // Whether the old file had its own access list is not looked into, so this
    // is said every time.
    let mut lost = vec!["any access list set on the file itself".to_string()];
    let kept = std::fs::metadata(copy).map_or(0, |m| m.file_attributes());
    let attributes = metadata.file_attributes() & ATTRIBUTES & !kept;
    if attributes != 0 {
        lost.push(format!(
            "the file attributes (such as Hidden: {attributes:#x})"
        ));
    }
    match has_extra_streams(original) {
        Some(false) => {}
        Some(true) => lost.push("the extra data streams".into()),
        None => lost.push("any extra data streams (they could not be looked for)".into()),
    }
    lost.extend(creation_date_lost(metadata, copy));
    lost
}

/// Whether a file holds data beside its content. `None`: it cannot be told.
#[cfg(windows)]
fn has_extra_streams(path: &Path) -> Option<bool> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::{GetLastError, ERROR_HANDLE_EOF, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Storage::FileSystem::{
        FindClose, FindFirstStreamW, FindNextStreamW, FindStreamInfoStandard,
        WIN32_FIND_STREAM_DATA,
    };
    let name: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    // SAFETY: the structure is numbers and an array of numbers.
    let mut found: WIN32_FIND_STREAM_DATA = unsafe { std::mem::zeroed() };
    let buffer = std::ptr::addr_of_mut!(found).cast();
    // SAFETY: `name` ends in a zero and `buffer` is the structure this level
    // of information fills; both outlive the calls.
    let search = unsafe { FindFirstStreamW(name.as_ptr(), FindStreamInfoStandard, buffer, 0) };
    if search == INVALID_HANDLE_VALUE {
        // SAFETY: reads the calling thread's last error.
        let error = unsafe { GetLastError() };
        // "End of file": no streams at all.
        return (error == ERROR_HANDLE_EOF).then_some(false);
    }
    // The first is the content; any second one is extra.
    // SAFETY: `search` is open, and is closed once, below.
    let second = unsafe { FindNextStreamW(search, buffer) } != 0;
    // SAFETY: reads the calling thread's last error.
    let ended = !second && unsafe { GetLastError() } == ERROR_HANDLE_EOF;
    // SAFETY: as above.
    unsafe { FindClose(search) };
    (second || ended).then_some(second)
}

/// The creation date is not carried over; say so when the old file had one
/// that the copy does not share.
#[cfg(any(target_os = "macos", windows))]
fn creation_date_lost(metadata: &Metadata, copy: &Path) -> Option<String> {
    let old = metadata.created().ok()?;
    let new = std::fs::metadata(copy).and_then(|m| m.created());
    (new.ok() != Some(old)).then(|| "the creation date".into())
}

/// On Linux `keep_details` carries the extended attributes (access lists among
/// them) over.
#[cfg(not(any(target_os = "macos", windows)))]
fn other_details(_: &Path, _: &Metadata, _: &Path) -> Vec<String> {
    Vec::new()
}

#[cfg(test)]
#[path = "replace_tests.rs"]
mod tests;
