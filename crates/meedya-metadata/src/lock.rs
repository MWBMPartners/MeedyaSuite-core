// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.
//
// One exclusive lock per file, whatever name it is reached by and whichever
// process asks, held from the start of a save to its last rename.
//
// - Unix: an advisory lock (`flock`) on the file itself, so it follows the
//   file's identity. The old file and the new copy are both locked.
// - Elsewhere (Windows, whose locks would stop the file being read): a lock
//   on an empty file named after the identity, in the user's temporary folder.
//   It therefore holds between one user's processes only.
//
// Threads of one process are always kept apart, even on a drive that cannot
// lock. On such a drive a file with one name is saved with a warning; a file
// with several names is left unchanged.

use std::collections::HashSet;
use std::fs::{File, OpenOptions, TryLockError};
use std::io;
use std::path::Path;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

use crate::fault;
use crate::safe_save::{io_error, SaveError};
use crate::save_settings::SaveSettings;

/// Volume and file number; for a drive that gives none, a hash of the path.
type Key = (u64, u64);

static HELD: LazyLock<Mutex<HashSet<Key>>> = LazyLock::new(Mutex::default);

fn held() -> std::sync::MutexGuard<'static, HashSet<Key>> {
    HELD.lock().unwrap_or_else(|e| e.into_inner())
}

/// A held lock. Released when dropped, or when the process ends.
#[derive(Debug)]
pub(crate) struct FileLock {
    key: Key,
    file: Option<File>,
    cannot: Option<String>,
}

impl FileLock {
    /// Why the drive could not lock the file, if it could not: then only
    /// this process's threads are kept apart.
    pub(crate) fn unsupported(&self) -> Option<&str> {
        self.cannot.as_deref()
    }
}

impl Drop for FileLock {
    fn drop(&mut self) {
        // The file lock first, then this process's own entry.
        self.file = None;
        held().remove(&self.key);
    }
}

fn key_of(identity: (u64, u64), path: &Path) -> Key {
    if identity != (0, 0) {
        return identity;
    }
    let lowered = path.to_string_lossy().to_lowercase();
    let hash = lowered.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    });
    (0, hash)
}

enum Attempt {
    Locked(File),
    /// Someone else holds it.
    Busy,
    /// `path` no longer names the file asked for.
    Moved,
    /// The drive cannot lock.
    Cannot(io::Error),
}

#[cfg(unix)]
fn open_to_lock(path: &Path, identity: (u64, u64), _: Key) -> io::Result<Option<File>> {
    use std::os::unix::fs::MetadataExt;
    // Opened for writing because some network drives lock only such handles;
    // nothing is written.
    let file = match OpenOptions::new().read(true).write(true).open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    let m = file.metadata()?;
    // (0, 0): the drive does not tell files apart.
    Ok((identity == (0, 0) || (m.dev(), m.ino()) == identity).then_some(file))
}

#[cfg(not(unix))]
fn open_to_lock(_: &Path, _: (u64, u64), key: Key) -> io::Result<Option<File>> {
    let folder = std::env::temp_dir().join("meedya-save-locks");
    std::fs::create_dir_all(&folder)?;
    OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(folder.join(format!("{:x}-{:x}.lock", key.0, key.1)))
        .map(Some)
}

fn attempt(path: &Path, identity: (u64, u64), key: Key) -> io::Result<Attempt> {
    let Some(file) = open_to_lock(path, identity, key)? else {
        return Ok(Attempt::Moved);
    };
    if fault::locks_unsupported() {
        return Ok(Attempt::Cannot(io::ErrorKind::Unsupported.into()));
    }
    Ok(match file.try_lock() {
        Ok(()) => Attempt::Locked(file),
        Err(TryLockError::WouldBlock) => Attempt::Busy,
        Err(TryLockError::Error(e)) => Attempt::Cannot(e),
    })
}

/// Lock the file with this identity, found at `path`, waiting up to
/// `settings.lock_wait`. `Ok(None)`: `path` is no longer that file.
pub(crate) fn acquire(
    path: &Path,
    identity: (u64, u64),
    settings: &SaveSettings<'_>,
    given: &Path,
) -> Result<Option<FileLock>, SaveError> {
    let key = key_of(identity, path);
    let started = Instant::now();
    let mut pause = Duration::from_millis(2);
    loop {
        if settings.is_cancelled() {
            return Err(SaveError::Cancelled { path: given.into() });
        }
        if held().insert(key) {
            let lock = |file, cannot| FileLock { key, file, cannot };
            match attempt(path, identity, key) {
                Ok(Attempt::Locked(file)) => return Ok(Some(lock(Some(file), None))),
                Ok(Attempt::Busy) => {}
                Ok(Attempt::Moved) => {
                    held().remove(&key);
                    return Ok(None);
                }
                // The caller decides whether that is enough.
                Ok(Attempt::Cannot(e)) => return Ok(Some(lock(None, Some(e.to_string())))),
                Err(e) => {
                    held().remove(&key);
                    return Err(io_error(given, "lock the file", e));
                }
            }
            held().remove(&key);
        }
        if started.elapsed() >= settings.lock_wait {
            return Err(SaveError::Busy { path: given.into() });
        }
        std::thread::sleep(pause);
        pause = (pause * 2).min(Duration::from_millis(50));
    }
}
