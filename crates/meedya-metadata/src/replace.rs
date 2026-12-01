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

use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::Path;
use std::time::SystemTime;

use serde::{Deserialize, Serialize};

use crate::fault::{self, Step};
use crate::leftovers::{folder_of, Kind, Scratch};
use crate::safe_save::{io_error, keep_details, publish_copy, stamp, SaveError, Target};
use crate::save_settings::{with_retries, PendingRetry, SaveFailure, SaveSettings};

const CHUNK: usize = 1024 * 1024;

/// What tells one state of a file from another. Note it when the file is
/// checked; an app may store it to repair the file in a later run.
///
/// A change that leaves the length, the modification time and the identity all
/// as they were is not seen, nor is a change to attributes alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileFacts {
    pub len: u64,
    /// `None` when the drive gives none.
    pub modified: Option<SystemTime>,
    /// Volume and file number; `(0, 0)` when the drive gives none.
    pub identity: (u64, u64),
}

/// The facts of the file at `path`, symbolic links followed.
pub fn file_facts(path: &Path) -> io::Result<FileFacts> {
    let (stamp, _) = stamp(path)?;
    Ok(FileFacts {
        len: stamp.len,
        modified: stamp.modified(),
        identity: stamp.identity,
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
/// leaves the file as it was. [`SaveError::ChangedSinceChecked`] is final. A
/// failure to try again later is returned as for any save; give its
/// [`PendingRetry`] back as `previous`, with the same `expected`.
///
/// If a run was stopped after the swap, the file no longer matches `expected`
/// and this reports it as changed: a caller resuming a repair should first
/// compare the file with the new copy.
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
    let target = Target::open(path, settings)?;
    let found = target.stamp();
    let now = FileFacts {
        len: found.len,
        modified: found.modified(),
        identity: found.identity,
    };
    // With neither a time nor an identity, a length is not enough to go on.
    let blind = now.modified.is_none() && now.identity == (0, 0);
    if now != *expected || blind {
        return Err(SaveError::ChangedSinceChecked { path: path.into() });
    }

    let reading = |e| io_error(path, "read the new copy", e);
    let (source, _) = stamp(new_file).map_err(reading)?;
    if !std::fs::metadata(new_file).map_err(reading)?.is_file() {
        return Err(target.refusal("the new copy is not a file"));
    }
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

    let mut lost = other_details(target.path(), temp.path());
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

/// The details `keep_details` leaves to the copying of a file, which here
/// copies the new file's content alone. Returns what could not be carried
/// over.
#[cfg(target_os = "macos")]
fn other_details(original: &Path, copy: &Path) -> Vec<String> {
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
    lost.push("any access list, the creation date and file flags such as Hidden".into());
    lost
}

#[cfg(windows)]
fn other_details(_: &Path, _: &Path) -> Vec<String> {
    vec![
        "any access list, extra data streams, the creation date and attributes such as Hidden"
            .into(),
    ]
}

/// On Linux `keep_details` carries the extended attributes over.
#[cfg(not(any(target_os = "macos", windows)))]
fn other_details(_: &Path, _: &Path) -> Vec<String> {
    Vec::new()
}

#[cfg(test)]
#[path = "replace_tests.rs"]
mod tests;
