// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.
//
// Publish one finished file (SAFE-FILE-WRITING B1, B2, B4, B8, G1, G2, G4, G5).
//
// The file is finished and checked under a temporary name. Publishing gives it
// its final name in one step, never overwriting, and never writing through a
// shortcut that stands at the final name:
//
// 1. If the temporary is on another drive, copy it beside the final name under
//    a temporary name of ours, flush it, and compare it byte for byte with the
//    source (B8: identical bytes give the same check result). The source is
//    left for the caller to remove.
// 2. Flush the file (G4), record the intention (if there is a record store).
// 3. Rename it without overwriting. A drive that cannot: give it a further
//    name by hard link, then remove the temporary name. A drive that cannot do
//    that either: reserve the final name with a placeholder (`reserve`).
// 4. Flush the folder (G4), remove the record.
//
// A name that is taken, a broken shortcut included, is `NameTaken`: nothing is
// overwritten and the caller applies the clash rules (`set`).

use std::fs::{File, OpenOptions};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use thiserror::Error;

use super::reserve;
use super::settings::{PublishSettings, PublishWarning};
use super::write_journal::{new_id, FileIdentity, PublishRecord, WriteRecord};
use crate::fault::{self, Step};
use crate::fsx::{self, NoReplace};
use crate::leftovers::{folder_of, Kind, Scratch};
use crate::safe_save::folder_identity;

/// Why a file was not published. In every case the finished file is still
/// there under its temporary name (or, after a cross-drive copy, the source is),
/// and no file that stood at the final name was changed.
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum PublishError {
    /// Something stands at the final name (a shortcut included).
    #[error("{} is already taken", path.display())]
    NameTaken { path: PathBuf },
    /// There is not room for the copy a different drive needs.
    #[error("not enough space for {}: {needed} bytes needed, {available} free", path.display())]
    NotEnoughSpace {
        path: PathBuf,
        needed: u64,
        available: u64,
    },
    /// The copy made on the destination drive is not identical to the source.
    #[error("the copy of {} did not match its source", path.display())]
    CopyDiffers { path: PathBuf },
    /// This drive cannot be published to safely, or the method is switched off.
    #[error("cannot publish {}: {why}", path.display())]
    Refused { path: PathBuf, why: String },
    /// The app asked to stop.
    #[error("stopped before publishing {}", path.display())]
    Cancelled { path: PathBuf },
    /// An existing file was being replaced and its original is kept in the
    /// hold folder (the name was taken meanwhile, or it could not be put
    /// back). Nothing was lost; the original is at `held_at`.
    #[error("{}: {why} (the original is kept at {})", path.display(), held_at.display())]
    OriginalHeld {
        path: PathBuf,
        held_at: PathBuf,
        why: String,
    },
    #[error("could not {step} for {}: {source}", path.display())]
    Io {
        path: PathBuf,
        step: &'static str,
        #[source]
        source: io::Error,
    },
}

/// How the final name was given.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum PublishMethod {
    /// Renamed without overwriting, in one step.
    Rename,
    /// The drive cannot do that: a hard link was made, then the temporary name
    /// removed.
    Link,
    /// The name was reserved with a placeholder and the file renamed over it
    /// (rule L3).
    Reservation,
    /// An existing file was replaced and held (`replace_and_hold`).
    Replaced,
}

/// A file that has its final name.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct PublishedOne {
    pub final_name: PathBuf,
    pub method: PublishMethod,
    /// The file was copied from another drive; the source is still where it
    /// was, for the caller to remove once it no longer needs it (B6).
    pub copied_across_drives: bool,
}

pub(crate) fn io_error(path: &Path, step: &'static str, source: io::Error) -> PublishError {
    PublishError::Io {
        path: path.into(),
        step,
        source,
    }
}

/// Publish the finished file `temp` under `final_name`, without overwriting.
pub fn publish_one(
    temp: &Path,
    final_name: &Path,
    settings: &PublishSettings<'_>,
) -> Result<PublishedOne, PublishError> {
    let name = final_name
        .file_name()
        .ok_or_else(|| PublishError::Refused {
            path: final_name.into(),
            why: "the path names no file".into(),
        })?;
    let folder = folder_of(final_name);
    // A record store means records may be waiting: recovery comes first
    // (rule A13). Only an assertion, so that callers keep working.
    #[cfg(not(test))]
    debug_assert!(
        !super::recover::recovery_missing_now(settings.journal.is_some()),
        "call publish::recover_all once at start-up, before publishing"
    );
    if settings.is_cancelled() {
        return Err(PublishError::Cancelled {
            path: final_name.into(),
        });
    }
    // A shortcut or anything else at the name counts as taken (G2). The
    // no-overwrite rename is what really protects it; this is the early answer.
    if final_name.symlink_metadata().is_ok() {
        return Err(PublishError::NameTaken {
            path: final_name.into(),
        });
    }
    let source = File::open(temp).map_err(|e| io_error(temp, "open the finished file", e))?;
    let source_identity = fsx::identity_of(&source)
        .map_err(|e| io_error(temp, "read the finished file's identity", e))?;
    let length = source
        .metadata()
        .map_err(|e| io_error(temp, "read the finished file's size", e))?
        .len();
    drop(source);

    // Another drive: copy it beside the final name first (B8).
    let same_drive = !fault::other_drive()
        && folder_identity(folder)
            .ok()
            .is_none_or(|(volume, _)| volume == source_identity.0);
    let mut copy: Option<Scratch> = None;
    if !same_drive {
        copy = Some(copy_across(
            temp, name, folder, length, final_name, settings,
        )?);
    }
    let finished: &Path = copy.as_ref().map_or(temp, Scratch::path);

    // G4: the file first.
    OpenOptions::new()
        .write(true)
        .open(finished)
        .and_then(|f| f.sync_all())
        .map_err(|e| io_error(finished, "flush the finished file", e))?;
    fault::at(Step::FileFlushed).map_err(|e| io_error(finished, "flush the finished file", e))?;
    let identity = {
        let file =
            File::open(finished).map_err(|e| io_error(finished, "open the finished file", e))?;
        FileIdentity::from(
            fsx::identity_of(&file)
                .map_err(|e| io_error(finished, "read the finished file's identity", e))?,
        )
    };

    let record = WriteRecord::Publish(PublishRecord {
        id: new_id(),
        temp: finished.into(),
        final_name: final_name.into(),
        identity,
    });
    if let Some(journal) = settings.journal {
        journal
            .save(&record)
            .map_err(|e| io_error(final_name, "record the publish", e))?;
    }
    let result = give_name(
        finished,
        identity,
        final_name,
        folder,
        record.id(),
        settings,
    );
    match &result {
        // A crash leaves the record: the name is ours if its identity matches.
        Ok(_) | Err(PublishError::NameTaken { .. } | PublishError::Refused { .. }) => {
            if let Some(journal) = settings.journal {
                let _ = journal.remove(record.id());
            }
        }
        // An error that left nothing changed (the destination folder is
        // missing, say): the finished file is still under its temporary name
        // and nothing stands at the final name. A record kept for that would
        // fail the recovery at every start, so it goes.
        Err(PublishError::Io { .. }) if nothing_changed(finished, identity, final_name) => {
            if let Some(journal) = settings.journal {
                let _ = journal.remove(record.id());
            }
        }
        // Anything unclear keeps the record for the recovery step.
        Err(_) => {}
    }
    let method = result?;
    // The copy is now the final file; nothing of it is to be removed.
    if let Some(copy) = copy.as_mut() {
        copy.keep();
    }
    Ok(PublishedOne {
        final_name: final_name.into(),
        method,
        copied_across_drives: !same_drive,
    })
}

/// Whether the finished file is still where and what it was, and nothing at
/// all stands at the final name: so a failed publish changed nothing.
fn nothing_changed(finished: &Path, identity: FileIdentity, final_name: &Path) -> bool {
    let nothing_at_name = matches!(
        final_name.symlink_metadata(),
        Err(ref e) if e.kind() == io::ErrorKind::NotFound
    );
    nothing_at_name && fsx::identity_at(finished).is_ok_and(|id| FileIdentity::from(id) == identity)
}

/// The steps from a flushed file to a published one.
pub(super) fn give_name(
    finished: &Path,
    identity: FileIdentity,
    final_name: &Path,
    folder: &Path,
    id: &str,
    settings: &PublishSettings<'_>,
) -> Result<PublishMethod, PublishError> {
    fault::at(Step::Publish).map_err(|e| io_error(final_name, "publish the file", e))?;
    let volume = identity.volume;
    let taken = || PublishError::NameTaken {
        path: final_name.into(),
    };
    let method = match fsx::rename_no_replace(finished, final_name) {
        Ok(NoReplace::Done) => PublishMethod::Rename,
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => return Err(taken()),
        Err(e) => return Err(io_error(final_name, "publish the file", e)),
        Ok(_) => {
            // This drive cannot rename without overwriting. A further name by
            // hard link also never overwrites; the temporary name goes after.
            match fsx::link_no_replace(finished, final_name) {
                Ok(NoReplace::Done) => {
                    settings.warn(
                        volume,
                        PublishWarning::PublishedByLink {
                            folder: folder.into(),
                        },
                    );
                    // The file already has its final name; a temporary name
                    // that stays is only a second name for the same file.
                    if let Err(e) = std::fs::remove_file(finished) {
                        log::warn!("could not remove {}: {e}", finished.display());
                    }
                    PublishMethod::Link
                }
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => return Err(taken()),
                Err(e) => return Err(io_error(final_name, "publish the file", e)),
                // Neither works: reserve the name first (rule L3).
                Ok(_) => {
                    reserve::publish_by_reservation(
                        finished, identity, final_name, folder, id, volume, settings,
                    )?;
                    PublishMethod::Reservation
                }
            }
        }
    };
    // The file has its name; a failure from here on is not a failed publish.
    let _ = fault::at(Step::Published);
    fsx::flush_folder(folder);
    let _ = fault::at(Step::FolderFlushed);
    Ok(method)
}

/// Copy `temp` beside its final name, flush, and prove the copy identical.
fn copy_across(
    temp: &Path,
    name: &std::ffi::OsStr,
    folder: &Path,
    length: u64,
    final_name: &Path,
    settings: &PublishSettings<'_>,
) -> Result<Scratch, PublishError> {
    // B2: the room first, with a margin.
    let needed = length.saturating_add(settings.space_margin);
    if let Ok(available) = fsx::available_space(folder) {
        if available < needed {
            return Err(PublishError::NotEnoughSpace {
                path: final_name.into(),
                needed,
                available,
            });
        }
    }
    let scratch = Scratch::new(folder, Kind::New, name)
        .map_err(|e| io_error(folder, "reserve a temporary name", e))?;
    // The name is reserved, not created: `copy` makes it, and a name that
    // appeared meanwhile is refused rather than overwritten.
    let made = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(scratch.path())
        .and_then(|mut to| {
            let mut from = File::open(temp)?;
            io::copy(&mut from, &mut to)?;
            to.sync_all()
        });
    made.map_err(|e| io_error(scratch.path(), "copy the file to the destination drive", e))?;
    fault::at(Step::CrossCopied)
        .map_err(|e| io_error(scratch.path(), "copy the file to the destination drive", e))?;
    if !same_bytes(temp, scratch.path())
        .map_err(|e| io_error(scratch.path(), "compare the copy with its source", e))?
    {
        return Err(PublishError::CopyDiffers {
            path: final_name.into(),
        });
    }
    Ok(scratch)
}

/// Whether two files hold the same bytes.
pub(super) fn same_bytes(a: &Path, b: &Path) -> io::Result<bool> {
    let (mut a, mut b) = (File::open(a)?, File::open(b)?);
    if a.metadata()?.len() != b.metadata()?.len() {
        return Ok(false);
    }
    let (mut left, mut right) = (vec![0u8; 1 << 20], vec![0u8; 1 << 20]);
    loop {
        let n = read_full(&mut a, &mut left)?;
        let m = read_full(&mut b, &mut right)?;
        if n != m || left[..n] != right[..m] {
            return Ok(false);
        }
        if n == 0 {
            return Ok(true);
        }
    }
}

fn read_full(file: &mut File, buffer: &mut [u8]) -> io::Result<usize> {
    let mut filled = 0;
    while filled < buffer.len() {
        match file.read(&mut buffer[filled..])? {
            0 => break,
            n => filled += n,
        }
    }
    Ok(filled)
}
