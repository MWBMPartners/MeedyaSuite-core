// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.
//
// Safe saving.
//
// 1. Note the original's length, modification time and identity.
// 2. Copy it to a temporary file beside it.
// 3. Change the copy.
// 4. Read the copy back and confirm the result.
// 5. Flush it to disk, check that nobody else has changed the original, and
//    swap the copy in with one rename.
//
// A failure, a panic or a crash at any point before the rename leaves the
// original exactly as it was. The copy is removed on every failure the
// process survives; a killed process can leave a `.meedya-save-*.tmp` file
// behind, which is safe to delete.
//
// The one exception: a file with more than one hard link is changed in place,
// so that its other names keep seeing it. That has no crash protection.

use std::fs::{Metadata, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use thiserror::Error;

/// Why a file was not saved. Except for [`SaveError::InPlace`], the file was
/// not replaced or changed by this library.
#[derive(Debug, Error)]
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
    #[error("{path} was not saved and was not replaced: {reason}")]
    NotConfirmed { path: PathBuf, reason: String },
    /// Only for a file with more than one hard link.
    #[error(
        "saving {path} in place (it has more than one hard link) failed, and the \
         file may be partly changed or damaged: {reason}"
    )]
    InPlace { path: PathBuf, reason: String },
}

impl SaveError {
    /// The file could not even be read.
    pub(crate) fn unreadable(path: &Path, error: StepError) -> Self {
        Self::Write {
            path: path.into(),
            reason: error.reason(),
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

impl StepError {
    fn reason(self) -> String {
        match self {
            Self::Io(e) if is_out_of_space(&e) => "not enough disk space".into(),
            Self::Io(e) => e.to_string(),
            Self::Other(reason) | Self::Refused(reason) => reason,
        }
    }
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

fn io_error(path: &Path, step: &'static str, source: io::Error) -> SaveError {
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
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Stamp {
    len: u64,
    modified: Option<SystemTime>,
    /// Volume and file number: inode, or the Windows file index.
    identity: (u64, u64),
}

/// The stamp of a file, and how many hard links it has.
#[cfg(unix)]
fn stamp(path: &Path) -> io::Result<(Stamp, u64)> {
    use std::os::unix::fs::MetadataExt;
    let m = std::fs::metadata(path)?;
    let stamp = Stamp {
        len: m.len(),
        modified: m.modified().ok(),
        identity: (m.dev(), m.ino()),
    };
    Ok((stamp, m.nlink()))
}

/// The stamp of a file, and how many hard links it has.
#[cfg(windows)]
fn stamp(path: &Path) -> io::Result<(Stamp, u64)> {
    let file = std::fs::File::open(path)?;
    let m = file.metadata()?;
    // Some network drives cannot say; the length and time still count.
    let (identity, links) = match winapi_util::file::information(&file) {
        Ok(i) => (
            (i.volume_serial_number(), i.file_index()),
            i.number_of_links(),
        ),
        Err(_) => ((0, 0), 1),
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
fn stamp(path: &Path) -> io::Result<(Stamp, u64)> {
    let m = std::fs::metadata(path)?;
    let stamp = Stamp {
        len: m.len(),
        modified: m.modified().ok(),
        identity: (0, 0),
    };
    Ok((stamp, 1))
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

/// A file about to be saved, as it was when work on it began.
#[derive(Debug)]
pub(crate) struct Target {
    /// The path the caller gave, for messages.
    given: PathBuf,
    real: PathBuf,
    stamp: Stamp,
    links: u64,
}

impl Target {
    /// Take this **before** reading the file's content, so that a change made
    /// by another program at any later point is noticed.
    pub(crate) fn open(path: &Path) -> Result<Self, SaveError> {
        let real = resolve(path, |p| std::fs::canonicalize(p))
            .map_err(|e| io_error(path, "find the file", e))?;
        let metadata =
            std::fs::metadata(&real).map_err(|e| io_error(path, "read the file details", e))?;
        // A rename would silently replace a file we may not write to, so ask
        // the system the same question an in-place save would.
        if metadata.permissions().readonly() || OpenOptions::new().write(true).open(&real).is_err()
        {
            return Err(SaveError::ReadOnly { path: path.into() });
        }
        let (stamp, links) =
            stamp(&real).map_err(|e| io_error(path, "read the file details", e))?;
        Ok(Self {
            given: path.into(),
            real,
            stamp,
            links,
        })
    }

    /// Where to read the file from.
    pub(crate) fn path(&self) -> &Path {
        &self.real
    }

    /// Whether the save will be made in place (more than one hard link).
    pub(crate) fn in_place(&self) -> bool {
        self.links > 1
    }

    pub(crate) fn error(&self, error: StepError) -> SaveError {
        SaveError::unreadable(&self.given, error)
    }

    /// A check said no before anything was written.
    pub(crate) fn refused(&self, error: StepError) -> SaveError {
        self.refusal(&error.reason())
    }

    pub(crate) fn refusal(&self, reason: &str) -> SaveError {
        SaveError::NotConfirmed {
            path: self.given.clone(),
            reason: reason.into(),
        }
    }

    fn check_not_changed(&self) -> Result<(), SaveError> {
        match stamp(&self.real) {
            Ok((now, _)) if now == self.stamp => Ok(()),
            _ => Err(SaveError::NotConfirmed {
                path: self.given.clone(),
                reason: "another program changed the file while it was being saved; \
                         its change was left in place"
                    .into(),
            }),
        }
    }
}

/// Save a change to a file.
///
/// `change` edits the file it is given (the temporary copy, or the original
/// when [`Target::in_place`]); `confirm` checks that same file afterwards.
///
/// In place, there is nothing to throw away: **the caller must make every
/// check it can before calling this**, because any failure of `change` or
/// `confirm` is reported as [`SaveError::InPlace`].
///
/// A symbolic link is followed, so the file it points to is saved and the
/// link stays. Permissions are kept, and owner, group and (on Linux and
/// macOS) extended attributes as far as the system allows. The modification
/// time becomes now, because the file did change.
pub(crate) fn save(
    target: &Target,
    change: impl FnOnce(&Path) -> Result<(), StepError>,
    confirm: impl FnOnce(&Path) -> Result<(), StepError>,
) -> Result<(), SaveError> {
    if target.in_place() {
        return save_in_place(target, change, confirm);
    }
    save_through_copy(target, copy_file, change, confirm)
}

fn save_in_place(
    target: &Target,
    change: impl FnOnce(&Path) -> Result<(), StepError>,
    confirm: impl FnOnce(&Path) -> Result<(), StepError>,
) -> Result<(), SaveError> {
    target.check_not_changed()?;
    let failed = |e: StepError| SaveError::InPlace {
        path: target.given.clone(),
        reason: e.reason(),
    };
    // Whatever fails from here on, the file may have been written to.
    change(&target.real).map_err(failed)?;
    confirm(&target.real).map_err(failed)?;
    flush(&target.real).map_err(|e| failed(e.into()))
}

fn save_through_copy(
    target: &Target,
    copy: impl FnOnce(&Path, &Path) -> io::Result<()>,
    change: impl FnOnce(&Path) -> Result<(), StepError>,
    confirm: impl FnOnce(&Path) -> Result<(), StepError>,
) -> Result<(), SaveError> {
    let path = target.given.as_path();
    let folder = match target.real.parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        _ => Path::new("."),
    };
    let metadata =
        std::fs::metadata(&target.real).map_err(|e| io_error(path, "read the file details", e))?;

    // Removed when dropped, so on every early return and on a panic.
    let temp = tempfile::Builder::new()
        .prefix(".meedya-save-")
        .suffix(".tmp")
        .tempfile_in(folder)
        .map_err(|e| io_error(path, "create a temporary copy", e))?
        .into_temp_path();

    copy(&target.real, &temp).map_err(|e| io_error(path, "copy the file", e))?;

    change(&temp).map_err(|e| match e {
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

    confirm(&temp).map_err(|e| SaveError::NotConfirmed {
        path: path.into(),
        reason: e.reason(),
    })?;

    // Opened first: the details given next may not allow opening it later.
    let handle = OpenOptions::new()
        .read(true)
        .write(true)
        .open(&temp)
        .map_err(|e| io_error(path, "open the temporary copy", e))?;
    keep_details(&target.real, &metadata, &temp)
        .map_err(|e| io_error(path, "keep the permissions", e))?;
    // Last, so that the owner, attributes and permissions are on disk too.
    handle
        .sync_all()
        .map_err(|e| io_error(path, "flush the temporary copy to disk", e))?;
    drop(handle);

    // As late as possible: only the rename follows.
    target.check_not_changed()?;
    temp.persist(&target.real)
        .map_err(|e| io_error(path, "swap the new file in", e.error))?;

    // Make the rename itself durable where the system allows it. The file is
    // already saved, so a failure here is not reported as a failed save.
    #[cfg(unix)]
    if let Err(e) = std::fs::File::open(folder).and_then(|f| f.sync_all()) {
        log::debug!("Could not flush folder {}: {e}", folder.display());
    }
    Ok(())
}

fn copy_file(from: &Path, to: &Path) -> io::Result<()> {
    // On macOS a copy to a name that does not exist yet is a clone, which
    // keeps the creation time, extended attributes and access lists and takes
    // no extra space until written.
    #[cfg(target_os = "macos")]
    std::fs::remove_file(to)?;
    std::fs::copy(from, to).map(|_| ())
}

fn flush(path: &Path) -> io::Result<()> {
    OpenOptions::new()
        .read(true)
        .write(true)
        .open(path)?
        .sync_all()
}

/// Give the copy the original's extended attributes (Linux), owner, group and
/// permissions. Only a failure to set the permissions is an error: the rest
/// is often not allowed to an ordinary user.
fn keep_details(original: &Path, metadata: &Metadata, copy: &Path) -> io::Result<()> {
    #[cfg(target_os = "linux")]
    match xattr::list(original) {
        Ok(names) => {
            for name in names {
                let kept = xattr::get(original, &name)
                    .and_then(|v| v.map_or(Ok(()), |v| xattr::set(copy, &name, &v)));
                if let Err(e) = kept {
                    log::debug!("Extended attribute {name:?} not kept: {e}");
                }
            }
        }
        Err(e) => log::debug!("Extended attributes not read: {e}"),
    }
    #[cfg(not(target_os = "linux"))]
    let _ = original;

    #[cfg(unix)]
    {
        use std::os::unix::fs::{chown, MetadataExt};
        // Changing the owner needs privilege; the group often does not.
        if chown(copy, Some(metadata.uid()), Some(metadata.gid())).is_err() {
            if let Err(e) = chown(copy, None, Some(metadata.gid())) {
                log::debug!("Owner and group not kept: {e}");
            }
        }
    }

    // Last: changing the owner can clear permission bits.
    std::fs::set_permissions(copy, metadata.permissions())
}

#[cfg(test)]
mod tests {
    use super::*;

    const ORIGINAL: &[u8] = b"the original content";

    struct Folder {
        dir: tempfile::TempDir,
        file: PathBuf,
    }

    impl Folder {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let file = dir.path().join("track.m4a");
            std::fs::write(&file, ORIGINAL).unwrap();
            Self { dir, file }
        }

        fn target(&self) -> Target {
            Target::open(&self.file).unwrap()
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

    fn approve(_: &Path) -> Result<(), StepError> {
        Ok(())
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
        assert!(error.to_string().contains("not replaced"));
        f.assert_untouched();
    }

    #[test]
    fn a_full_disk_is_named_and_leaves_the_original() {
        let full = || io::Error::from(io::ErrorKind::StorageFull);
        let f = Folder::new();
        let copying = save_through_copy(
            &f.target(),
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
        assert!(matches!(error, SaveError::NotConfirmed { .. }), "{error}");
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

    #[cfg(any(unix, windows))]
    #[test]
    fn a_hard_linked_file_is_saved_in_place_and_says_when_that_fails() {
        let f = Folder::new();
        let other = f.dir.path().join("other");
        std::fs::hard_link(&f.file, &other).unwrap();
        assert!(f.target().in_place());

        let failed = save(
            &f.target(),
            |file| {
                scribble(file)?;
                Err(StepError::Io(io::ErrorKind::StorageFull.into()))
            },
            approve,
        )
        .unwrap_err();
        assert!(matches!(failed, SaveError::InPlace { .. }), "{failed}");
        assert!(failed.to_string().contains("not enough disk space"));

        save(&f.target(), scribble, approve).unwrap();
        assert_eq!(std::fs::read(&other).unwrap(), b"half writ");
        assert_eq!(f.entries(), 2);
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
    fn a_failed_check_after_writing_in_place_is_never_reported_as_untouched() {
        let f = Folder::new();
        std::fs::hard_link(&f.file, f.dir.path().join("other")).unwrap();
        let error = save(
            &f.target(),
            |file| {
                scribble(file)?;
                Err(StepError::Refused("read back differently".into()))
            },
            approve,
        )
        .unwrap_err();
        assert!(matches!(error, SaveError::InPlace { .. }), "{error}");
    }
}
