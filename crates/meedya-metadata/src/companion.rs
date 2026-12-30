// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.
//
//! A companion file: a small file that lives beside a media file and says
//! more about it (the `.meedyameta` sidecar of issue #140).
//!
//! Reading and writing one goes through here so that there is no second safe
//! write (decisions D-015 and D-018):
//!
//! - A link at the name is never followed: a symbolic link, a macOS alias, a
//!   Windows reparse point, a folder or a pipe there is refused. A linked
//!   *folder* on the way is followed, as the safe save does (decision D-069).
//! - A file that no longer holds what the caller read is refused
//!   ([`CompanionError::Changed`]): its length and SHA-256 are compared again
//!   before the swap, and then its name, identity, length, times and link
//!   count, just before the rename. Nothing is retried here: the caller reads
//!   again, repeats its own change and tries again.
//! - Replacing an existing file is the ordinary safe save (`safe_save`): the
//!   same lock, temporary copy, checks and swap. It is copied from the handle
//!   already opened without following.
//! - A file with more than one name (hard links) is read, but never written
//!   ([`CompanionError::HardLinked`]), and neither is one on a drive that
//!   cannot swap a file in one step ([`CompanionError::NoOneStep`]): a
//!   companion file never uses the two-step or several-name save (decision
//!   D-070).
//! - Making a new file is `publish::publish_one`, which never overwrites. A
//!   drive that can neither rename nor link without overwriting (exFAT and
//!   FAT32 on macOS) needs the record store in [`PublishSettings::journal`],
//!   and the app must run `publish::recover_all` at start-up.
//!
//! Writing the media and writing its companion are two separate steps, never
//! one atomic step.
//!
//! Limits:
//! - A change by a program that does not take this library's lock is
//!   overwritten, and the write returns `Ok`, if it comes after the last look
//!   at the name and details and before the rename; or if it comes while the
//!   content is being compared, keeps the file, its length and its times, and
//!   the drive keeps no change time (or, on Windows, the program puts that
//!   back). A further name made in that last gap goes unnoticed too, and keeps
//!   the old content. Writers that use this library take the same lock and are
//!   kept apart.
//! - A temporary left by a killed process carries the usual name, so clean-up
//!   finds it. Because clean-up can only prove audio files whole, it keeps
//!   (and reports) such a temporary while the companion file exists. It does
//!   not stop later writes.
//! - On Windows every reparse point is refused, including the placeholders of
//!   online drives such as OneDrive.
//!
//! Consumers: `meedya-sidecar` (planned).

use std::cell::{Cell, RefCell};
use std::ffi::OsStr;
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};
use thiserror::Error;

use crate::fault::{self, Step};
use crate::fsx::{self, LinkKind, NoReplace};
use crate::leftovers::{folder_of, Kind, Scratch};
use crate::publish::{publish_one, PublishError, PublishSettings};
use crate::safe_save::{self, change_time, io_error, Content, SaveError, StepError, Target};
use crate::save_settings::SaveSettings;

/// Room left over in the estimate of free space.
const SPACE_MARGIN: u64 = 1 << 20;

/// Why a companion file was not read or written. In every case of a write the
/// file that was at the name is as it was, except as [`SaveError`] says for
/// its own `Incomplete` and `RecordMismatch`.
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum CompanionError {
    #[error("{} is {found}, not an ordinary file, so it was left alone", path.display())]
    NotRegularFile { path: PathBuf, found: &'static str },
    #[error("{} is {size} bytes, more than the {max} allowed", path.display())]
    TooLarge { path: PathBuf, size: u64, max: u64 },
    #[error(
        "{} is held only by an online service, so it was not opened or changed",
        path.display()
    )]
    CloudOnly { path: PathBuf },
    /// The file is not what the caller expected: it was changed, made or
    /// removed by someone else. Read it again before writing.
    #[error("{} changed since it was read; it was left as it is", path.display())]
    Changed { path: PathBuf },
    /// The file has more than one name (hard links). Writing it would leave
    /// the other names holding the old content, so it is not written.
    #[error(
        "{} has {names} names (hard links), so it was left as it is; \
         remove the other names, or make a separate copy, and try again",
        path.display()
    )]
    HardLinked { path: PathBuf, names: u64 },
    /// The drive cannot swap a file in one step.
    #[error(
        "the drive holding {} cannot replace a file in one step, so it was left as it is",
        path.display()
    )]
    NoOneStep { path: PathBuf },
    /// The app asked to stop.
    #[error("writing {} was cancelled; nothing was changed", path.display())]
    Cancelled { path: PathBuf },
    /// The caller's own writing step failed, or what it wrote did not read
    /// back as written.
    #[error("could not write {}; nothing was changed: {reason}", path.display())]
    Write { path: PathBuf, reason: String },
    #[error("not enough disk space to write {} safely; nothing was changed", path.display())]
    NotEnoughSpace { path: PathBuf },
    #[error("{} cannot be written to; nothing was changed", path.display())]
    ReadOnly { path: PathBuf },
    #[error("{} does not name a file", path.display())]
    InvalidPath { path: PathBuf },
    #[error("could not {step} for {}: {source}", path.display())]
    Io {
        path: PathBuf,
        step: &'static str,
        #[source]
        source: io::Error,
    },
    /// The safe save refused to replace the file.
    #[error(transparent)]
    Save(SaveError),
    /// The new file could not be given its name.
    #[error(transparent)]
    Publish(PublishError),
}

impl CompanionError {
    /// A fixed short name for each kind.
    pub fn code(&self) -> &'static str {
        match self {
            Self::NotRegularFile { .. } => "not-regular-file",
            Self::TooLarge { .. } => "too-large",
            Self::CloudOnly { .. } => "cloud-only",
            Self::Changed { .. } => "changed",
            Self::HardLinked { .. } => "hard-linked",
            Self::NoOneStep { .. } => "no-one-step",
            Self::Cancelled { .. } => "cancelled",
            Self::Write { .. } => "write-failed",
            Self::NotEnoughSpace { .. } => "not-enough-space",
            Self::ReadOnly { .. } => "read-only",
            Self::InvalidPath { .. } => "invalid-path",
            Self::Io { .. } => "io",
            Self::Save(_) => "save-refused",
            Self::Publish(_) => "publish-refused",
        }
    }
}

impl From<SaveError> for CompanionError {
    fn from(error: SaveError) -> Self {
        match error {
            SaveError::Changed { path } => Self::Changed { path },
            SaveError::NoOneStep { path } => Self::NoOneStep { path },
            SaveError::NotEnoughSpace { path } => Self::NotEnoughSpace { path },
            SaveError::ReadOnly { path } => Self::ReadOnly { path },
            SaveError::CloudOnly { path } => Self::CloudOnly { path },
            SaveError::Cancelled { path } => Self::Cancelled { path },
            SaveError::Io { path, source, .. } if is_read_only(&source) => Self::ReadOnly { path },
            other => Self::Save(other),
        }
    }
}

fn is_read_only(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::PermissionDenied | io::ErrorKind::ReadOnlyFilesystem
    )
}

impl From<PublishError> for CompanionError {
    fn from(error: PublishError) -> Self {
        match error {
            PublishError::NameTaken { path } => Self::Changed { path },
            PublishError::NotEnoughSpace { path, .. } => Self::NotEnoughSpace { path },
            PublishError::Cancelled { path } => Self::Cancelled { path },
            PublishError::Io { path, source, .. } if is_read_only(&source) => {
                Self::ReadOnly { path }
            }
            PublishError::Io { path, source, .. }
                if matches!(
                    source.kind(),
                    io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded
                ) =>
            {
                Self::NotEnoughSpace { path }
            }
            other => Self::Publish(other),
        }
    }
}

/// What must be at the name for [`write_companion`] to write.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Expected {
    /// Nothing at all.
    Absent,
    /// An ordinary file with exactly this content.
    Exactly { size: u64, sha256: [u8; 32] },
}

/// A companion file opened for reading: the file that was at the name, even if
/// the name is given to another file later. Reading gives at most
/// [`size`](Self::size) bytes.
#[derive(Debug)]
pub struct CompanionFile {
    file: File,
    size: u64,
    sha256: [u8; 32],
    position: u64,
}

impl CompanionFile {
    pub fn size(&self) -> u64 {
        self.size
    }

    /// The SHA-256 of the content as it was when the file was opened.
    pub fn sha256(&self) -> [u8; 32] {
        self.sha256
    }

    /// What to give [`write_companion`] to replace exactly this content.
    pub fn expected(&self) -> Expected {
        Expected::Exactly {
            size: self.size,
            sha256: self.sha256,
        }
    }
}

impl Read for CompanionFile {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let left = self.size.saturating_sub(self.position);
        let most = usize::try_from(left).map_or(buffer.len(), |l| l.min(buffer.len()));
        let read = self.file.read(&mut buffer[..most])?;
        self.position += read as u64;
        Ok(read)
    }
}

impl Seek for CompanionFile {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        // The end is the end noted when the file was opened.
        let to = match to {
            SeekFrom::Start(at) => Some(at),
            SeekFrom::End(by) => self.size.checked_add_signed(by),
            SeekFrom::Current(by) => self.position.checked_add_signed(by),
        }
        .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
        self.position = self.file.seek(SeekFrom::Start(to))?;
        Ok(self.position)
    }
}

/// Read the companion file at `path`. `Ok(None)`: nothing is there.
///
/// Anything but an ordinary file is refused, and so is a file over `max`
/// bytes.
pub fn read_companion(path: &Path, max: u64) -> Result<Option<CompanionFile>, CompanionError> {
    let io = |step, source| CompanionError::Io {
        path: path.into(),
        step,
        source,
    };
    let not_regular = |found| CompanionError::NotRegularFile {
        path: path.into(),
        found,
    };
    match fsx::link_kind(path).map_err(|e| io("look at the file", e))? {
        LinkKind::Missing => return Ok(None),
        LinkKind::Plain => {}
        _ => return Err(not_regular("a link")),
    }
    if fsx::is_cloud_only(path).unwrap_or(false) {
        return Err(CompanionError::CloudOnly { path: path.into() });
    }
    let mut file = match open_named(path, false) {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        // A link or a socket put there since we looked cannot be opened.
        Err(e) => {
            return Err(match path.symlink_metadata() {
                Ok(m) if !m.is_file() => not_regular("a link or special file"),
                _ => io("open the file", e),
            })
        }
    };
    // Of the open handle, so that nothing can be swapped in after the check.
    let metadata = file
        .metadata()
        .map_err(|e| io("read the file details", e))?;
    if is_reparse_point(&metadata) {
        return Err(not_regular("a link"));
    }
    if !metadata.is_file() {
        return Err(not_regular("a folder or special file"));
    }
    if metadata.len() > max {
        return Err(CompanionError::TooLarge {
            path: path.into(),
            size: metadata.len(),
            max,
        });
    }
    let (size, sha256) =
        digest((&mut file).take(max.saturating_add(1))).map_err(|e| io("read the file", e))?;
    // It grew while being read.
    if size > max {
        return Err(CompanionError::TooLarge {
            path: path.into(),
            size,
            max,
        });
    }
    file.rewind().map_err(|e| io("read the file", e))?;
    Ok(Some(CompanionFile {
        file,
        size,
        sha256,
        position: 0,
    }))
}

/// Write the companion file at `path`, only if what is there is `expected`.
///
/// `write` produces the whole new content. It is called at most once, on a
/// temporary file, and may still be reading the old [`CompanionFile`]. An
/// error it returns, or any failure to write, leaves the name as it was.
///
/// Anything else than `expected` at the name is [`CompanionError::Changed`]
/// (a link, folder or special file is `NotRegularFile`). One attempt is made.
///
/// `settings` govern replacing an existing file, `new_files` making one:
/// give its `journal` so that a new file can be made on a drive that needs
/// the name reserved first (see the module's description).
pub fn write_companion(
    path: &Path,
    expected: &Expected,
    settings: &SaveSettings<'_>,
    new_files: &PublishSettings<'_>,
    write: &mut dyn FnMut(&mut dyn Write) -> Result<(), String>,
) -> Result<(), CompanionError> {
    if path.file_name().is_none() {
        return Err(CompanionError::InvalidPath { path: path.into() });
    }
    let kind = fsx::link_kind(path).map_err(|source| CompanionError::Io {
        path: path.into(),
        step: "look at the file",
        source,
    })?;
    match kind {
        LinkKind::Plain | LinkKind::Missing => {}
        _ => {
            return Err(CompanionError::NotRegularFile {
                path: path.into(),
                found: "a link",
            })
        }
    }
    if kind == LinkKind::Plain {
        match path.symlink_metadata() {
            Ok(m) if is_reparse_point(&m) => {
                return Err(CompanionError::NotRegularFile {
                    path: path.into(),
                    found: "a link",
                })
            }
            Ok(m) if m.is_file() => {}
            _ => {
                return Err(CompanionError::NotRegularFile {
                    path: path.into(),
                    found: "a folder or special file",
                })
            }
        }
    }
    match (expected, kind) {
        (Expected::Absent, LinkKind::Missing) => create(path, settings, new_files, write),
        (Expected::Exactly { size, sha256 }, LinkKind::Plain) => {
            replace(path, *size, *sha256, settings, write)
        }
        _ => Err(CompanionError::Changed { path: path.into() }),
    }
}

/// Replace an existing file with the ordinary safe save.
fn replace(
    path: &Path,
    size: u64,
    sha256: [u8; 32],
    settings: &SaveSettings<'_>,
    write: &mut dyn FnMut(&mut dyn Write) -> Result<(), String>,
) -> Result<(), CompanionError> {
    let changed = || CompanionError::Changed { path: path.into() };
    let hard_linked = |names| CompanionError::HardLinked {
        path: path.into(),
        names,
    };
    let gone = || matches!(path.symlink_metadata(), Err(e) if e.kind() == io::ErrorKind::NotFound);
    // Of what stands at the name itself, never of what a link leads to.
    let named = match fsx::identity_at(path) {
        Ok(identity) => identity,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Err(changed()),
        Err(source) => {
            return Err(CompanionError::Io {
                path: path.into(),
                step: "read the file details",
                source,
            })
        }
    };
    fault::at(Step::Named).map_err(|e| io_error(path, "look at the file", e))?;
    let mut target = match Target::open_named(path, settings) {
        Ok(target) => target,
        Err(e) if is_not_found(&e) && gone() => return Err(changed()),
        Err(e) => return Err(e.into()),
    };
    // Another file may have been given the name since we looked.
    if target.stamp().identity != named {
        return Err(changed());
    }
    if target.links() > 1 {
        return Err(hard_linked(target.links()));
    }
    // Noted before the content is compared, so that any change after this is
    // seen by the save's last check, even one that puts the time back.
    let seen =
        change_time(target.path()).map_err(|e| io_error(path, "read the file details", e))?;
    target.watch_change_time(seen);
    // Compared again before the rename: not every drive keeps a change time.
    target.expect_content(Content { size, sha256 });
    match read_companion(target.path(), size) {
        Ok(Some(now)) if now.size == size && now.sha256 == sha256 => {}
        Ok(_) | Err(CompanionError::TooLarge { .. }) => return Err(changed()),
        Err(e) => return Err(e),
    }

    let written = Cell::new(None);
    let failed = RefCell::new(None);
    let saved = safe_save::save(
        &target,
        settings,
        |temp| {
            let mut file = OpenOptions::new().write(true).truncate(true).open(temp)?;
            match fill(&mut file, write) {
                Ok(done) => {
                    written.set(Some(done));
                    Ok(())
                }
                Err(Fill::Io(e)) => Err(StepError::Io(e)),
                Err(Fill::Caller(reason)) => {
                    failed.replace(Some(reason.clone()));
                    Err(StepError::Other(reason))
                }
            }
        },
        |temp| match digest(File::open(temp)?) {
            Ok(back) if Some(back) == written.get() => Ok(()),
            Ok(_) => Err(StepError::Refused(
                "what was written did not read back the same".into(),
            )),
            Err(e) => Err(StepError::Io(e)),
        },
    );
    saved.map_err(|error| match (failed.take(), error) {
        (Some(reason), SaveError::Write { .. }) => CompanionError::Write {
            path: path.into(),
            reason,
        },
        // The file was removed meanwhile and that is what was noticed. Any
        // other failure is reported as it is, with all it says (a temporary
        // copy that could not be deleted, say).
        (_, error) if is_not_found(&error) && gone() => changed(),
        // Given a further name meanwhile.
        (_, SaveError::Changed { .. }) if names(path) > 1 => hard_linked(names(path)),
        // Refused because the name was given to something else meanwhile.
        (_, SaveError::NotConfirmed { .. })
            if !fsx::identity_at(path).is_ok_and(|now| now == named) =>
        {
            changed()
        }
        (_, error) => error.into(),
    })
}

/// Whether the failure is that something was not there.
fn is_not_found(error: &SaveError) -> bool {
    matches!(error, SaveError::Io { source, .. } if source.kind() == io::ErrorKind::NotFound)
}

/// How many names the ordinary file at this name has. 0: it cannot be told,
/// or the name is not an ordinary file.
fn names(path: &Path) -> u64 {
    match fsx::link_kind(path) {
        Ok(LinkKind::Plain) => safe_save::stamp(path).map_or(0, |(_, links)| links),
        _ => 0,
    }
}

/// Make a new file, never over anything.
fn create(
    path: &Path,
    settings: &SaveSettings<'_>,
    new_files: &PublishSettings<'_>,
    write: &mut dyn FnMut(&mut dyn Write) -> Result<(), String>,
) -> Result<(), CompanionError> {
    let failed = |step| move |e| CompanionError::from(io_error(path, step, e));
    let at = |point: Step, step| fault::at(point).map_err(failed(step));
    if settings.is_cancelled() || new_files.is_cancelled() {
        return Err(CompanionError::Cancelled { path: path.into() });
    }
    let name = path.file_name().unwrap_or_default();
    // Removed when dropped, so on every early return and on a panic.
    let temp = Scratch::new(folder_of(path), Kind::Copy, name)
        .map_err(failed("create a temporary file"))?;
    at(Step::Reserved, "create a temporary file")?;
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(temp.path())
        .map_err(failed("create a temporary file"))?;
    let written = match fill(&mut file, write) {
        Ok(done) => done,
        Err(Fill::Io(e)) => return Err(failed("write the temporary file")(e)),
        Err(Fill::Caller(reason)) => {
            return Err(CompanionError::Write {
                path: path.into(),
                reason,
            })
        }
    };
    at(Step::Changed, "write the temporary file")?;
    file.sync_all()
        .map_err(failed("flush the temporary file to disk"))?;
    drop(file);
    let back = File::open(temp.path())
        .and_then(digest)
        .map_err(failed("check the temporary file"))?;
    if back != written {
        return Err(CompanionError::Write {
            path: path.into(),
            reason: "what was written did not read back the same".into(),
        });
    }
    at(Step::Verified, "check the temporary file")?;
    // Either flag, set at any time up to here.
    if settings.is_cancelled() || new_files.is_cancelled() {
        return Err(CompanionError::Cancelled { path: path.into() });
    }
    // The record of a publish must still mean the same place in another
    // process, started somewhere else. The final name is not followed.
    let destination = std::path::absolute(folder_of(path))
        .map_err(failed("find the folder"))?
        .join(name);
    let mut publish = new_files.clone();
    publish.cancel = new_files.cancel.or(settings.cancel);
    publish_one(temp.path(), &destination, &publish)?;
    Ok(())
}

enum Fill {
    Io(io::Error),
    /// The caller's step said no.
    Caller(String),
}

/// Hand `write` the file, noting what goes into it. A failed write counts even
/// if `write` ignores it.
fn fill(
    file: &mut File,
    write: &mut dyn FnMut(&mut dyn Write) -> Result<(), String>,
) -> Result<(u64, [u8; 32]), Fill> {
    let mut recorder = Recorder {
        file,
        hash: Sha256::new(),
        length: 0,
        error: None,
    };
    let outcome = write(&mut recorder);
    if let Some(error) = recorder.error {
        return Err(Fill::Io(error));
    }
    outcome.map_err(Fill::Caller)?;
    Ok((recorder.length, recorder.hash.finalize().into()))
}

struct Recorder<'a> {
    file: &'a mut File,
    hash: Sha256,
    length: u64,
    /// The first failure, kept as the system gave it.
    error: Option<io::Error>,
}

impl Recorder<'_> {
    fn note(&mut self, error: io::Error) -> io::Error {
        if error.kind() == io::ErrorKind::Interrupted {
            return error;
        }
        let copy = io::Error::new(error.kind(), error.to_string());
        self.error.get_or_insert(error);
        copy
    }
}

impl Write for Recorder<'_> {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        match self.file.write(buffer) {
            Ok(n) => {
                self.hash.update(&buffer[..n]);
                self.length += n as u64;
                Ok(n)
            }
            Err(e) => Err(self.note(e)),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.flush().map_err(|e| self.note(e))
    }
}

/// The length and SHA-256 of everything `from` gives.
fn digest(mut from: impl Read) -> io::Result<(u64, [u8; 32])> {
    let mut hash = Sha256::new();
    let mut buffer = vec![0u8; 1 << 16];
    let mut length = 0;
    loop {
        match from.read(&mut buffer) {
            Ok(0) => return Ok((length, hash.finalize().into())),
            Ok(n) => {
                hash.update(&buffer[..n]);
                length += n as u64;
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
}

/// Whether a companion file of `needed_bytes` could be written as `name` in
/// `folder`, so that a person can be warned before other work is done. It
/// creates one temporary file and removes it. Where nothing is at the name, it
/// also tries on that temporary file what the drive can do, and refuses
/// ([`CompanionError::Publish`]) a drive on which `new_files` could not make
/// the file. Give the same settings as to [`write_companion`].
///
/// A linked folder is followed, as `write_companion` follows it.
///
/// **The answer can be out of date as soon as it is given.** Only
/// [`write_companion`] decides.
pub fn check_writable(
    folder: &Path,
    name: &OsStr,
    needed_bytes: u64,
    new_files: &PublishSettings<'_>,
) -> Result<(), CompanionError> {
    // The folder of a bare file name is "".
    let folder = match folder.as_os_str().is_empty() {
        true => folder_of(folder),
        false => folder,
    };
    let path = folder.join(name);
    if Path::new(name).file_name() != Some(name) {
        return Err(CompanionError::InvalidPath { path });
    }
    let io = |at: &Path, step, source| CompanionError::Io {
        path: at.into(),
        step,
        source,
    };
    let metadata = folder
        .metadata()
        .map_err(|e| io(folder, "look at the folder", e))?;
    if !metadata.is_dir() {
        return Err(CompanionError::NotRegularFile {
            path: folder.into(),
            found: "not a folder",
        });
    }
    // On Windows a folder's "read only" mark does not stop anything.
    if cfg!(unix) && metadata.permissions().readonly() {
        return Err(CompanionError::ReadOnly {
            path: folder.into(),
        });
    }
    let mut existing = 0;
    let mut new = false;
    match fsx::link_kind(&path).map_err(|e| io(&path, "look at the file", e))? {
        LinkKind::Missing => new = true,
        LinkKind::Plain => {
            let file = path
                .symlink_metadata()
                .map_err(|e| io(&path, "look at the file", e))?;
            if is_reparse_point(&file) {
                return Err(CompanionError::NotRegularFile {
                    path,
                    found: "a link",
                });
            }
            if !file.is_file() {
                return Err(CompanionError::NotRegularFile {
                    path,
                    found: "a folder or special file",
                });
            }
            if fsx::is_cloud_only(&path).unwrap_or(false) {
                return Err(CompanionError::CloudOnly { path });
            }
            if file.permissions().readonly() {
                return Err(CompanionError::ReadOnly { path });
            }
            let held = names(&path);
            if held > 1 {
                return Err(CompanionError::HardLinked { path, names: held });
            }
            fault::at(Step::Named).map_err(|e| io(&path, "look at the file", e))?;
            safe_save::may_write_named(&path, &path)?;
            existing = file.len();
        }
        _ => {
            return Err(CompanionError::NotRegularFile {
                path,
                found: "a link",
            })
        }
    }
    let needed = needed_bytes.max(existing).saturating_add(SPACE_MARGIN);
    if fsx::available_space(folder).is_ok_and(|free| free < needed) {
        return Err(CompanionError::NotEnoughSpace { path });
    }
    let scratch = |e: io::Error| match e.kind() {
        io::ErrorKind::PermissionDenied | io::ErrorKind::ReadOnlyFilesystem => {
            CompanionError::ReadOnly {
                path: folder.into(),
            }
        }
        _ => io(folder, "create a temporary file", e),
    };
    let temp = Scratch::new(folder, Kind::Copy, name).map_err(scratch)?;
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(temp.path())
        .map_err(scratch)?;
    if new {
        can_name_new_file(folder, name, temp.path(), &path, new_files)?;
    }
    Ok(())
}

/// Try, on the temporary file `made`, the ways `publish_one` has of giving a
/// new file its name without overwriting.
fn can_name_new_file(
    folder: &Path,
    name: &OsStr,
    made: &Path,
    path: &Path,
    new_files: &PublishSettings<'_>,
) -> Result<(), CompanionError> {
    let io = |source| CompanionError::Io {
        path: folder.into(),
        step: "see what the drive can do",
        source,
    };
    // Removed when dropped, with whatever it was given.
    let second = Scratch::new(folder, Kind::Copy, name).map_err(io)?;
    if fsx::rename_no_replace(made, second.path()).map_err(io)? == NoReplace::Done
        || fsx::link_no_replace(made, second.path()).map_err(io)? == NoReplace::Done
    {
        return Ok(());
    }
    let why = if !new_files.drive_limits.placeholder_publish {
        "this drive can neither rename nor link without overwriting, and reserving the name is switched off"
    } else if new_files.journal.is_none() {
        "this drive can neither rename nor link without overwriting, so a new file needs a record store"
    } else {
        return Ok(());
    };
    Err(CompanionError::Publish(PublishError::Refused {
        path: path.into(),
        why: why.into(),
    }))
}

/// Whether the ordinary file at the name holds this content. Anything else
/// there (nothing at all is an error) is `false`.
pub(crate) fn holds_content(path: &Path, content: Content) -> io::Result<bool> {
    if !path.symlink_metadata()?.is_file() {
        return Ok(false);
    }
    let file = open_named(path, false)?;
    if !file.metadata()?.is_file() {
        return Ok(false);
    }
    let found = digest(file.take(content.size.saturating_add(1)))?;
    Ok(found == (content.size, content.sha256))
}

/// Open for reading (and writing, with `write`; nothing is created or
/// truncated) without following a link at the name, and without waiting for
/// the other end of a pipe.
#[cfg(any(target_os = "linux", target_os = "android", target_os = "macos"))]
pub(crate) fn open_named(path: &Path, write: bool) -> io::Result<File> {
    use rustix::fs::OFlags;
    use std::os::unix::fs::OpenOptionsExt;
    let flags = OFlags::NOFOLLOW | OFlags::NONBLOCK;
    OpenOptions::new()
        .read(true)
        .write(write)
        .custom_flags(flags.bits() as i32)
        .open(path)
}

#[cfg(windows)]
pub(crate) fn open_named(path: &Path, write: bool) -> io::Result<File> {
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
    };
    // The second flag lets a folder be opened, so that it is named as one.
    OpenOptions::new()
        .read(true)
        .write(write)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS)
        .open(path)
}

/// No way to promise a link is not followed: refuse.
#[cfg(not(any(
    target_os = "linux",
    target_os = "android",
    target_os = "macos",
    windows
)))]
pub(crate) fn open_named(_: &Path, _: bool) -> io::Result<File> {
    Err(io::ErrorKind::Unsupported.into())
}

#[cfg(windows)]
fn is_reparse_point(metadata: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
    fault::reparse_point() || metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
}

/// Only Windows has them; this crate's own tests can play one.
#[cfg(not(windows))]
fn is_reparse_point(_: &std::fs::Metadata) -> bool {
    fault::reparse_point()
}

#[cfg(test)]
#[path = "companion_tests.rs"]
mod tests;
