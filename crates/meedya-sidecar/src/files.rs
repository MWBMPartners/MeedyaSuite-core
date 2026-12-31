// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.

//! A sidecar on disk (feature `files`; issue #140, plan step 7; decision
//! D-060): [`load`], [`save`] and [`preflight`]; with feature `presentation`,
//! `record_place`, which tells the output planner whether a layout record can
//! be kept (decision D-067).
//!
//! Every byte goes through `meedya_metadata::companion`, the one safe write
//! (D-015 and D-018), so a link at the name is never followed, a file with
//! several names is never written (D-070), and a file that no longer holds
//! what was read is never overwritten.
//!
//! Making a **new** file on a drive that can neither rename nor link without
//! overwriting (exFAT and FAT32 on macOS) needs the record store in
//! [`PublishSettings::journal`], and the app must then run
//! `meedya_metadata::publish::recover_all` at start-up.
//!
//! Writing the media and writing its sidecar are two separate steps, never one
//! atomic step.
//!
//! An empty file at the name is taken to be a name still being reserved for a
//! new file: it is waited for, for about two seconds, then reported
//! (`empty-file`) and never overwritten.

// Failures are rare, so the size of what they carry does not matter.
#![allow(clippy::result_large_err)]

use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::thread::sleep;
use std::time::Duration;

#[cfg(feature = "presentation")]
use meedya_composition::output_plan::{RecordPlace, RecordProblem};
pub use meedya_metadata::companion::CompanionFile;
use meedya_metadata::companion::{
    check_writable, read_companion, write_companion, CompanionError, Expected,
};
pub use meedya_metadata::publish::PublishSettings;
pub use meedya_metadata::SaveSettings;
use sha2::{Digest, Sha256};

use crate::asset::ReadLimits;
use crate::edit::EditError;
#[cfg(feature = "presentation")]
use crate::edit::MAX_ENTRIES;
#[cfg(feature = "presentation")]
use crate::identity::MediaIdentity;
use crate::manifest::{FileFault, Manifest, ReadState, Stamp};
#[cfg(feature = "presentation")]
use crate::matching::Match;
use crate::reason::Reason;
use crate::write::{WriteError, WriteLimits};

/// How many times [`save`] starts again after the file changed under it.
pub const RETRIES: u32 = 3;

/// How often, and how long apart, an empty file is looked at again.
const EMPTY_LOOKS: u32 = 40;
const EMPTY_PAUSE: Duration = Duration::from_millis(50);
/// How long before a file that is not JSON is read once more, in case another
/// program was part way through rewriting it.
const REREAD_PAUSE: Duration = Duration::from_millis(100);

/// What an app supplies. The default suits a drive that can rename or link
/// without overwriting; see the module's description for the others.
#[derive(Clone, Default)]
pub struct FileSettings<'a> {
    /// Limits when reading.
    pub read: ReadLimits,
    /// Limits when adding items and writing.
    pub write: WriteLimits,
    /// How an existing file is replaced.
    pub save: SaveSettings<'a>,
    /// How a new file is given its name.
    pub new_files: PublishSettings<'a>,
}

/// Why a sidecar was not loaded, saved or passed the check. The sidecar is
/// then as it was, except as `SaveError` says for its own `Incomplete`.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum FilesError {
    /// The file broke a rule, or is not an ordinary file
    /// ([`Reason::NotRegularFile`]).
    #[error("the .meedyameta file was refused: {0}. Nothing was changed.")]
    Refused(Reason),
    /// A newer program wrote it: it is for display only and never written.
    #[error("the .meedyameta file is read-only: {0}. Nothing was changed.")]
    ReadOnly(Reason),
    /// The caller's change could not be made.
    #[error("{0}. Nothing was changed.")]
    Edit(#[from] EditError),
    /// The result could not be produced.
    #[error("{0}. Nothing was changed.")]
    Write(WriteError),
    /// The disk refused.
    #[error(transparent)]
    Disk(CompanionError),
    /// Other programs kept changing it.
    #[error(
        "the .meedyameta file changed {attempts} times while it was being saved; \
         it was left as the other program wrote it"
    )]
    KeptChanging {
        /// How many tries were made.
        attempts: u32,
    },
    /// The file stayed empty: a new file's name may still be reserved, or an
    /// interrupted write left it.
    #[error("the .meedyameta file is empty and was left as it is")]
    Empty,
    /// The path does not end `.meedyameta`.
    #[error("the path does not end .meedyameta. Nothing was changed.")]
    NotSidecarName,
    /// The edit put another manifest in place of the one it was given, which
    /// would drop what is on disk.
    #[error(
        "the change replaced the whole .meedyameta content instead of editing it. \
         Nothing was changed."
    )]
    Replaced,
}

impl FilesError {
    /// A fixed short name: the specification's reason code where there is one,
    /// else the disk's own code.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Refused(reason) | Self::ReadOnly(reason) => reason.code(),
            Self::Edit(_) => "edit-refused",
            Self::Write(_) => "not-produced",
            Self::Disk(error) => error.code(),
            Self::KeptChanging { .. } => "kept-changing",
            Self::Empty => "empty-file",
            Self::NotSidecarName => "not-sidecar-name",
            Self::Replaced => "manifest-replaced",
        }
    }

    /// The specification's reason, where there is one.
    pub fn reason(&self) -> Option<Reason> {
        match self {
            Self::Refused(reason)
            | Self::ReadOnly(reason)
            | Self::Edit(
                EditError::Invalid(reason)
                | EditError::ItemRefused(reason)
                | EditError::ReadOnly(reason),
            )
            | Self::Write(WriteError::Refused(reason) | WriteError::ReadOnly(reason)) => {
                Some(*reason)
            }
            _ => None,
        }
    }
}

/// The disk's refusal, with the two that are the specification's own.
fn disk(path: &Path, error: CompanionError) -> FilesError {
    match error {
        CompanionError::NotRegularFile { path: at, .. } if at == path => {
            FilesError::Refused(Reason::NotRegularFile)
        }
        CompanionError::TooLarge { .. } => FilesError::Refused(Reason::TooLarge),
        other => FilesError::Disk(other),
    }
}

/// A sidecar read from disk.
#[derive(Debug)]
pub struct Loaded {
    /// The manifest, in either [`ReadState`].
    pub manifest: Manifest,
    /// The file it was read from, held open: give it to
    /// [`Manifest::read_asset`].
    pub file: CompanionFile,
}

/// Reads the sidecar at `path`. `Ok(None)`: nothing is there.
///
/// An empty file is waited for, and one that is not JSON is read once more
/// after a short pause, in case it was being written.
pub fn load(path: &Path, limits: &ReadLimits) -> Result<Option<Loaded>, FilesError> {
    load_waiting(path, limits, &mut sleep)
}

/// [`load`], with the waiting supplied: a test acts while "waiting" instead of
/// racing another thread against the clock.
fn load_waiting(
    path: &Path,
    limits: &ReadLimits,
    wait: &mut dyn FnMut(Duration),
) -> Result<Option<Loaded>, FilesError> {
    let named = path.file_name().is_some_and(|name| {
        let name = name.to_string_lossy().to_ascii_lowercase();
        name.ends_with(".meedyameta")
    });
    if !named {
        return Err(FilesError::NotSidecarName);
    }
    let mut empty = 0;
    let mut again = true;
    loop {
        match load_once(path, limits) {
            Err(FilesError::Empty) if empty < EMPTY_LOOKS => {
                empty += 1;
                wait(EMPTY_PAUSE);
            }
            Err(FilesError::Refused(Reason::BadJson)) if again => {
                again = false;
                wait(REREAD_PAUSE);
            }
            other => return other,
        }
    }
}

fn load_once(path: &Path, limits: &ReadLimits) -> Result<Option<Loaded>, FilesError> {
    let max = limits.scan().max_file_bytes();
    let Some(mut file) = read_companion(path, max).map_err(|e| disk(path, e))? else {
        return Ok(None);
    };
    if file.size() == 0 {
        return Err(FilesError::Empty);
    }
    let manifest = Manifest::read(&mut file, limits).map_err(|fault| match fault {
        FileFault::Refused(reason) => FilesError::Refused(reason),
        FileFault::Io(source) => FilesError::Disk(CompanionError::Io {
            path: path.into(),
            step: "read the file",
            source,
        }),
    })?;
    Ok(Some(Loaded { manifest, file }))
}

/// The old file as the source of copied assets, hashing what it hands out, so
/// that the bytes copied are proved to be the bytes that were read and
/// compared. It reads forwards only, which is the order assets are written in.
struct Source {
    file: CompanionFile,
    position: u64,
    hashed: u64,
    hash: Sha256,
}

impl Source {
    fn new(file: CompanionFile) -> Self {
        Self {
            file,
            position: 0,
            hashed: 0,
            hash: Sha256::new(),
        }
    }

    /// Hashes what lies between what is hashed and `to`.
    fn hash_to(&mut self, to: u64) -> io::Result<()> {
        self.file.seek(SeekFrom::Start(self.hashed))?;
        let gap = to.saturating_sub(self.hashed);
        self.hashed += io::copy(&mut (&mut self.file).take(gap), &mut self.hash)?;
        Ok(())
    }

    /// Whether the whole file, as handed out, is what was first read. A file
    /// nothing was copied from is not read again.
    fn unchanged(mut self) -> io::Result<bool> {
        if self.hashed == 0 {
            return Ok(true);
        }
        self.hash_to(self.file.size())?;
        let sha256: [u8; 32] = self.hash.finalize().into();
        Ok(self.hashed == self.file.size() && sha256 == self.file.sha256())
    }
}

impl Read for Source {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if self.position < self.hashed {
            return Err(io::Error::other("the old file's assets are out of order"));
        }
        self.hash_to(self.position)?;
        if self.hashed < self.position {
            return Ok(0);
        }
        let read = self.file.read(buffer)?;
        self.hash.update(&buffer[..read]);
        self.position += read as u64;
        self.hashed = self.position;
        Ok(read)
    }
}

impl Seek for Source {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        self.position = self.file.seek(to)?;
        Ok(self.position)
    }
}

/// Writes the new content. The old file is taken out of `old` and closed
/// before this returns: Windows will not replace a file that is held open.
fn produce(
    manifest: &Manifest,
    old: &mut Option<CompanionFile>,
    out: &mut dyn Write,
) -> Result<(), WriteError> {
    let Some(file) = old.take() else {
        return manifest.write_to(out, None::<Source>);
    };
    let mut source = Source::new(file);
    manifest.write_to(out, Some(&mut source))?;
    if !source.unchanged()? {
        return Err(WriteError::SourceChanged);
    }
    Ok(())
}

/// A folder that is not there is the same refusal from [`save`] and
/// [`preflight`].
fn folder_there(path: &Path) -> Result<(), FilesError> {
    let folder = match path.parent() {
        Some(folder) if !folder.as_os_str().is_empty() => folder,
        _ => Path::new("."),
    };
    match folder.metadata() {
        Ok(_) => Ok(()),
        Err(source) => Err(FilesError::Disk(CompanionError::Io {
            path: folder.into(),
            step: "look at the folder",
            source,
        })),
    }
}

/// A short wait of uneven length, so that two savers do not stay in step.
fn pause(attempt: u32) {
    let mut random = [0];
    // With no random bytes the wait is merely even.
    let _ = getrandom::fill(&mut random);
    sleep(Duration::from_millis(
        u64::from(attempt) * 5 + u64::from(random[0] % 32),
    ));
}

/// Makes one change to the sidecar at `path` and writes it, making the file if
/// there is none. The new manifest then carries `stamp`, but an edit that adds
/// an entry replaces the file's stamp with that entry's, as
/// [`Manifest::add_entry`] does for any file: the entry's stamp decides what is
/// saved.
///
/// `edit` is given the manifest as it is on disk now. If the file changes
/// before the new one takes its place, it is read again and `edit` is **called
/// again** on the new content, at most [`RETRIES`] more times; so `edit` must
/// match its entry afresh each time and make only the caller's own change.
/// An error from it stops the save with nothing written. It must change the
/// manifest it is given; putting another in its place is refused
/// ([`FilesError::Replaced`]). No file larger than the read limit is written.
///
/// A read-only manifest is never given to `edit` and never written.
pub fn save<R>(
    path: &Path,
    stamp: &Stamp,
    settings: &FileSettings<'_>,
    mut edit: impl FnMut(&mut Manifest) -> Result<R, EditError>,
) -> Result<R, FilesError> {
    let read_max = settings.read.scan().max_file_bytes();
    for attempt in 0..=RETRIES {
        if attempt > 0 {
            pause(attempt);
        }
        let (mut manifest, mut old) = match load(path, &settings.read)? {
            Some(loaded) => (loaded.manifest, Some(loaded.file)),
            None => (
                Manifest::new(stamp.generator.clone(), stamp.written.clone()),
                None,
            ),
        };
        if let ReadState::ReadOnly(reason) = manifest.state() {
            return Err(FilesError::ReadOnly(reason));
        }
        folder_there(path)?;
        manifest.set_write_limits(settings.write);
        let origin = manifest.origin;
        let result = edit(&mut manifest)?;
        if manifest.origin != origin {
            return Err(FilesError::Replaced);
        }
        manifest.set_write_limits(manifest.write_limits().at_most(read_max));

        // The companion route compares the file at the name with what was read,
        // before the swap; `produce` proves the same of the bytes copied.
        let expected = old
            .as_ref()
            .map_or(Expected::Absent, CompanionFile::expected);
        let mut failed = None;
        let written = write_companion(
            path,
            &expected,
            &settings.save,
            &settings.new_files,
            &mut |out| {
                produce(&manifest, &mut old, out).map_err(|error| {
                    let text = error.to_string();
                    failed = Some(error);
                    text
                })
            },
        );
        match written {
            Ok(()) => return Ok(result),
            Err(CompanionError::Changed { .. }) => {}
            Err(error) => {
                return Err(match (failed, error) {
                    // The old file was changed under us: the same as above.
                    (Some(WriteError::SourceChanged), CompanionError::Write { .. }) => continue,
                    (Some(cause), CompanionError::Write { .. }) => FilesError::Write(cause),
                    (_, error) => disk(path, error),
                });
            }
        }
    }
    Err(FilesError::KeptChanging {
        attempts: RETRIES + 1,
    })
}

/// What [`preflight`] found at the name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Preflight {
    /// Nothing: a save would make the file.
    New,
    /// A usable sidecar: a save would replace it.
    Update,
}

/// Whether a sidecar of `needed_bytes` could be saved at `path`, so that a
/// person can be warned before other work is done. It refuses a damaged,
/// newer, linked or protected sidecar, a folder that cannot be written to and
/// too little space. It creates temporary files and removes them again.
///
/// **The answer can be out of date as soon as it is given.** Only [`save`]
/// decides.
pub fn preflight(
    path: &Path,
    needed_bytes: u64,
    settings: &FileSettings<'_>,
) -> Result<Preflight, FilesError> {
    let found = match load(path, &settings.read)? {
        Some(loaded) => match loaded.manifest.state() {
            ReadState::ReadOnly(reason) => return Err(FilesError::ReadOnly(reason)),
            ReadState::Usable => Preflight::Update,
        },
        None => Preflight::New,
    };
    let limit = settings
        .write
        .at_most(settings.read.scan().max_file_bytes())
        .file();
    if needed_bytes > limit {
        return Err(FilesError::Write(WriteError::TooLarge {
            bytes: needed_bytes,
            limit,
        }));
    }
    folder_there(path)?;
    let Some(name) = path.file_name() else {
        return Err(FilesError::Disk(CompanionError::InvalidPath {
            path: path.into(),
        }));
    };
    let folder = path.parent().unwrap_or(Path::new(""));
    check_writable(folder, name, needed_bytes, &settings.new_files).map_err(|e| disk(path, e))?;
    Ok(found)
}

/// Which entry a layout record would join (decision D-061: Core never makes an
/// entry that holds only a layout).
#[cfg(feature = "presentation")]
#[derive(Debug, Clone, Copy)]
pub enum RecordEntry<'a> {
    /// The entry that is "same file" for this media file, which must exist.
    Matched(&'a MediaIdentity),
    /// The app will add a complete entry for the output with the record (for
    /// an output that does not exist yet).
    SuppliedByApp,
}

/// Whether a layout record could be kept in the sidecar at `path`, for
/// [`OutputOptions::record`](meedya_composition::output_plan::OutputOptions).
/// `added_bytes` is the caller's estimate of what the record, and a new entry
/// if any, will add. Never [`RecordProblem::Disabled`]: that is the app's own
/// setting. Creates temporary files and removes them again.
///
/// **The answer can be out of date as soon as it is given.** Only [`save`]
/// decides.
#[cfg(feature = "presentation")]
pub fn record_place(
    path: &Path,
    entry: RecordEntry<'_>,
    added_bytes: u64,
    settings: &FileSettings<'_>,
) -> RecordPlace {
    match record_check(path, entry, added_bytes, settings) {
        Ok(()) => RecordPlace::Ready,
        Err(problem) => RecordPlace::Unavailable(problem),
    }
}

#[cfg(feature = "presentation")]
fn record_check(
    path: &Path,
    entry: RecordEntry<'_>,
    added_bytes: u64,
    settings: &FileSettings<'_>,
) -> Result<(), RecordProblem> {
    let loaded = load(path, &settings.read).map_err(|e| record_problem(&e))?;
    let mut size = 0;
    if let Some(loaded) = &loaded {
        if matches!(loaded.manifest.state(), ReadState::ReadOnly(_)) {
            return Err(RecordProblem::ReadOnlyManifest);
        }
        size = loaded.file.size();
    }
    // A new entry needs a free place.
    if matches!(entry, RecordEntry::SuppliedByApp)
        && (loaded.as_ref()).is_some_and(|l| l.manifest.entries().count() >= MAX_ENTRIES)
    {
        return Err(RecordProblem::OverLimit);
    }
    if let RecordEntry::Matched(media) = entry {
        let manifest = &loaded.as_ref().ok_or(RecordProblem::NoEntry)?.manifest;
        let at = match manifest.match_entry(media).result {
            Match::SameFile(at) => at,
            Match::Conflict(_) => return Err(RecordProblem::EntriesConflict),
            _ => return Err(RecordProblem::NoEntry),
        };
        let held = manifest
            .matched_extension(&at, crate::presentation::PRESENTATION_KEY)
            .map_err(|_| RecordProblem::EntriesConflict)?;
        if held.is_some_and(|h| !crate::presentation::replaceable(h)) {
            return Err(RecordProblem::NewerRecord);
        }
    }
    // Closed before the check of the folder.
    drop(loaded);
    preflight(path, size.saturating_add(added_bytes), settings)
        .map(|_| ())
        .map_err(|e| record_problem(&e))
}

#[cfg(feature = "presentation")]
fn record_problem(error: &FilesError) -> RecordProblem {
    match error {
        FilesError::ReadOnly(_) => RecordProblem::ReadOnlyManifest,
        FilesError::Refused(Reason::TooLarge) | FilesError::Write(WriteError::TooLarge { .. }) => {
            RecordProblem::OverLimit
        }
        FilesError::Refused(_) | FilesError::Empty => RecordProblem::Unreadable,
        // The folder is missing, is not a folder or may not be looked into.
        FilesError::Disk(CompanionError::NotRegularFile { .. }) => RecordProblem::NoFolderAccess,
        FilesError::Disk(CompanionError::Io { source, .. })
            if matches!(
                source.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::PermissionDenied
            ) =>
        {
            RecordProblem::NoFolderAccess
        }
        _ => RecordProblem::NotWritable,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_codes_of_its_own_are_fixed() {
        assert_eq!(
            FilesError::Edit(EditError::NoSuchEntry).code(),
            "edit-refused"
        );
        assert_eq!(
            FilesError::Write(WriteError::NoSource).code(),
            "not-produced"
        );
        assert_eq!(
            FilesError::KeptChanging { attempts: 4 }.code(),
            "kept-changing"
        );
        assert_eq!(
            FilesError::Refused(Reason::NotRegularFile).code(),
            "not-regular-file"
        );
        assert_eq!(FilesError::Empty.code(), "empty-file");
        assert_eq!(FilesError::NotSidecarName.code(), "not-sidecar-name");
        assert_eq!(FilesError::Replaced.code(), "manifest-replaced");
    }

    #[test]
    fn reasons_inside_edit_and_write_errors_are_passed_on() {
        let path = Some(Reason::PathInName);
        for error in [
            FilesError::Edit(EditError::Invalid(Reason::PathInName)),
            FilesError::Edit(EditError::ItemRefused(Reason::PathInName)),
            FilesError::Edit(EditError::ReadOnly(Reason::PathInName)),
            FilesError::Write(WriteError::Refused(Reason::PathInName)),
            FilesError::Write(WriteError::ReadOnly(Reason::PathInName)),
        ] {
            assert_eq!(error.reason(), path);
        }
        assert_eq!(FilesError::Write(WriteError::NoSource).reason(), None);
    }

    #[test]
    fn a_file_part_way_through_being_rewritten_is_read_again() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.meedyameta");
        let whole: &[u8] =
            include_bytes!("../../../tests/vectors/meedyameta/valid/v02-full-mkv.meedyameta");
        std::fs::write(&path, &whole[..whole.len() / 2]).unwrap();
        let mut waits = Vec::new();
        let loaded = load_waiting(&path, &ReadLimits::default(), &mut |pause| {
            // The other program finishes while we wait.
            waits.push(pause);
            std::fs::write(&path, whole).unwrap();
        });
        assert!(loaded.unwrap().is_some());
        assert_eq!(waits, [REREAD_PAUSE]);
    }

    #[test]
    fn the_old_file_is_closed_once_the_new_one_is_written() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.meedyameta");
        std::fs::write(
            &path,
            include_bytes!("../../../tests/vectors/meedyameta/valid/v02-full-mkv.meedyameta"),
        )
        .unwrap();
        let loaded = load(&path, &ReadLimits::default()).unwrap().unwrap();
        let mut old = Some(loaded.file);
        produce(&loaded.manifest, &mut old, &mut Vec::new()).unwrap();
        assert!(old.is_none());
    }
}
