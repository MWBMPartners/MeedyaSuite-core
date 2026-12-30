// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.

//! A sidecar on disk (feature `files`; issue #140, plan step 7; decision
//! D-060): [`load`], [`save`] and [`preflight`].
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

// Failures are rare, so the size of what they carry does not matter.
#![allow(clippy::result_large_err)]

use std::path::Path;

pub use meedya_metadata::companion::CompanionFile;
use meedya_metadata::companion::{
    check_writable, read_companion, write_companion, CompanionError, Expected,
};
pub use meedya_metadata::publish::PublishSettings;
pub use meedya_metadata::SaveSettings;

use crate::asset::ReadLimits;
use crate::edit::EditError;
use crate::manifest::{FileFault, Manifest, ReadState, Stamp};
use crate::reason::Reason;
use crate::write::{WriteError, WriteLimits};

/// How many times [`save`] starts again after the file changed under it.
pub const RETRIES: u32 = 3;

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
        }
    }

    /// The specification's reason, where there is one.
    pub fn reason(&self) -> Option<Reason> {
        match self {
            Self::Refused(reason) | Self::ReadOnly(reason) => Some(*reason),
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
pub fn load(path: &Path, limits: &ReadLimits) -> Result<Option<Loaded>, FilesError> {
    let max = limits.scan().max_file_bytes();
    let Some(mut file) = read_companion(path, max).map_err(|e| disk(path, e))? else {
        return Ok(None);
    };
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

/// Makes one change to the sidecar at `path` and writes it, making the file if
/// there is none (`stamp` then says who made it).
///
/// `edit` is given the manifest as it is on disk now. If the file changes
/// before the new one takes its place, it is read again and `edit` is **called
/// again** on the new content, at most [`RETRIES`] more times; so `edit` must
/// match its entry afresh each time and make only the caller's own change.
/// An error from it stops the save with nothing written.
///
/// A read-only manifest is never given to `edit` and never written.
pub fn save<R>(
    path: &Path,
    stamp: &Stamp,
    settings: &FileSettings<'_>,
    mut edit: impl FnMut(&mut Manifest) -> Result<R, EditError>,
) -> Result<R, FilesError> {
    for _ in 0..=RETRIES {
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
        manifest.set_write_limits(settings.write);
        let result = edit(&mut manifest)?;

        // `write_to` does not compare the old content; the companion route
        // does, against what was read, before the swap.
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
                manifest.write_to(out, old.as_mut()).map_err(|error| {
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
    let Some(name) = path.file_name() else {
        return Err(FilesError::Disk(CompanionError::InvalidPath {
            path: path.into(),
        }));
    };
    let folder = path.parent().unwrap_or(Path::new(""));
    check_writable(folder, name, needed_bytes, &settings.new_files).map_err(|e| disk(path, e))?;
    Ok(found)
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
    }
}
