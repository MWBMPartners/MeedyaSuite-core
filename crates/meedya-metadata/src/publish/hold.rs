// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.
//
// Replace an existing file with a new one that passed its checks, and hold the
// old one (SAFE-FILE-WRITING B5, G2, G3, G6, K1 to K8, L4).
//
// Order, always: the original first gets a name in the hold folder, only then
// does the new file take the final name.
//
// - Same drive, hard links available (K3, K4): a hard link in the hold folder,
//   then the new file is swapped over the final name in one step, so the name
//   is never absent. A file with several names has all of them replaced, or
//   none; the hold name counts as one of its names and is never relinked.
// - Same drive, no hard links (L4, K5): the original is renamed into the hold
//   folder and the new file is published without overwriting. The steps are
//   recorded first. If the name is taken in between, everything is kept and
//   reported.
// - The hold folder is on another drive (K6): the original is copied to a
//   temporary name there, flushed, compared byte for byte and given its hold
//   name without overwriting; only then is the file replaced.
// - A shortcut at the final name (G2) is held by renaming it, never through a
//   link that follows it; the shortcut itself is replaced, its target untouched.
//
// The holding period starts only when the replacement has completed (K7): that
// is when the `Held` record is written. Until then the record is a `Hold` one,
// which never expires.

use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};
use thiserror::Error;

use super::one::{publish_one, same_bytes, PublishError};
use super::set::Verdict;
use super::settings::{HoldPlace, PublishSettings, PublishWarning};
use super::write_journal::{new_id, FileIdentity, HeldRecord, HoldMethod, HoldRecord, WriteRecord};
use crate::fault::{self, Step};
use crate::fsx::{self, LinkKind, NoReplace};
use crate::leftovers::{folder_of, Kind, Scratch};
use crate::safe_save::{folder_identity, publish_copy, stamp, SaveError, Target};
use crate::save_settings::SaveSettings;

/// Why a file was not replaced. Unless said otherwise the original and the new
/// file are both exactly where they were.
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum HoldError {
    /// Only a file that passed at least the default check replaces another
    /// (rules B5, C2).
    #[error("the new file has not passed its check, so it does not replace anything")]
    NotChecked,
    /// The overwrite setting is off.
    #[error("replacing existing files is not allowed")]
    OverwriteOff,
    /// The app named no place to hold a replaced file, so nothing is replaced.
    #[error("no place to hold {} was given", path.display())]
    NoHoldPlace { path: PathBuf },
    /// A cloud-only file is neither opened nor replaced (rule G3), or its
    /// content could not be fully downloaded.
    #[error("{} is held only by an online service", path.display())]
    CloudOnly { path: PathBuf },
    #[error("cannot replace {}: {why}", path.display())]
    Refused { path: PathBuf, why: String },
    #[error("not enough space for {}: {needed} bytes needed, {available} free", path.display())]
    NotEnoughSpace {
        path: PathBuf,
        needed: u64,
        available: u64,
    },
    /// A copy made on the way did not match its source.
    #[error("the copy of {} did not match its source", path.display())]
    CopyDiffers { path: PathBuf },
    /// The final name was taken after the original had been moved into the
    /// hold folder. EVERYTHING is kept: the file now at the name, the held
    /// original and the new file under its temporary name (rule K5).
    #[error("{} was taken meanwhile; the original is kept at {}", final_name.display(), held_at.display())]
    NameTakenMeanwhile {
        final_name: PathBuf,
        held_at: PathBuf,
    },
    /// The new file could not be published and the original could not be put
    /// back; it is kept in the hold folder, and the record of the hold stays
    /// for the start-up recovery.
    #[error("{} is held at {} and could not be put back: {why}", final_name.display(), held_at.display())]
    LeftHeld {
        final_name: PathBuf,
        held_at: PathBuf,
        why: String,
    },
    #[error("stopped before replacing {}", path.display())]
    Cancelled { path: PathBuf },
    #[error(transparent)]
    Save(#[from] SaveError),
    #[error(transparent)]
    Publish(#[from] PublishError),
    #[error("could not {step} for {}: {source}", path.display())]
    Io {
        path: PathBuf,
        step: &'static str,
        #[source]
        source: io::Error,
    },
}

fn io_error(path: &Path, step: &'static str, source: io::Error) -> HoldError {
    HoldError::Io {
        path: path.into(),
        step,
        source,
    }
}

/// A replaced original that is being kept.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct HeldFile {
    /// The id of its `Held` record.
    pub record_id: String,
    pub hold_name: PathBuf,
    pub original_name: PathBuf,
    pub method: HoldMethod,
    /// Seconds since 1 January 1970: when the holding period started.
    pub completed_at: i64,
    /// The original had more than one name, all of which were replaced. Only
    /// the name in `original_name` is known here, so a caller that wants to
    /// undo the replacement cannot put every name back.
    pub original_had_several_names: bool,
}

/// What `replace_and_hold` did.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Replaced {
    pub final_name: PathBuf,
    /// `None`: nothing stood at the name, so the file was only published.
    pub held: Option<HeldFile>,
}

pub(crate) fn now_seconds() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
}

/// A content fingerprint of a whole file.
pub(crate) fn fingerprint(path: &Path) -> io::Result<String> {
    let mut file = File::open(path)?;
    let mut hash = Sha256::new();
    let mut buffer = vec![0u8; 1 << 20];
    loop {
        let n = file.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        hash.update(&buffer[..n]);
    }
    Ok(hash.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// Replace the file at `final_name` with `new_file` and hold the original.
///
/// `new_file` is consumed on success (it is removed once its copy stands at the
/// final name). Needs `settings.overwrite` and a `verdict` of `Passed`.
pub fn replace_and_hold(
    new_file: &Path,
    final_name: &Path,
    verdict: &Verdict,
    save: &SaveSettings<'_>,
    settings: &PublishSettings<'_>,
) -> Result<Replaced, HoldError> {
    if !matches!(verdict, Verdict::Passed) {
        return Err(HoldError::NotChecked);
    }
    if !settings.overwrite {
        return Err(HoldError::OverwriteOff);
    }
    if settings.is_cancelled() {
        return Err(HoldError::Cancelled {
            path: final_name.into(),
        });
    }
    // What has begun is finished.
    let mut inner = settings.clone();
    inner.cancel = None;
    let settings = &inner;

    let kind =
        fsx::link_kind(final_name).map_err(|e| io_error(final_name, "look at the name", e))?;
    match kind {
        LinkKind::Missing => {
            let done = publish_one(new_file, final_name, settings)?;
            if done.copied_across_drives {
                // Consumed on success, as documented above.
                let _ = std::fs::remove_file(new_file);
            }
            Ok(Replaced {
                final_name: final_name.into(),
                held: None,
            })
        }
        LinkKind::WindowsJunction | LinkKind::OtherReparse => Err(HoldError::Refused {
            path: final_name.into(),
            why: "a junction is never replaced or written through".into(),
        }),
        LinkKind::Symlink | LinkKind::MacAlias => {
            let place = place_for(final_name, settings)?;
            replace_shortcut(new_file, final_name, kind, &place, settings)
        }
        _ => {
            let place = place_for(final_name, settings)?;
            replace_file(new_file, final_name, &place, save, settings)
        }
    }
}

/// The prepared hold folder for a final name.
struct Place {
    folder: PathBuf,
    other_drive: bool,
    volume: u64,
}

fn place_for(final_name: &Path, settings: &PublishSettings<'_>) -> Result<Place, HoldError> {
    let folder = folder_of(final_name);
    let given: Option<HoldPlace> = settings.hold_place.and_then(|f| f(folder));
    let Some(given) = given else {
        return Err(HoldError::NoHoldPlace {
            path: final_name.into(),
        });
    };
    let mut hold = given.folder.clone();
    if given.inside_synced_library
        && !hold
            .file_name()
            .is_some_and(|n| n.to_string_lossy().ends_with(".nosync"))
    {
        let mut name = hold.file_name().unwrap_or_default().to_owned();
        name.push(".nosync");
        hold.set_file_name(name);
    }
    std::fs::create_dir_all(&hold).map_err(|e| io_error(&hold, "make the hold folder", e))?;
    let (volume, _) =
        folder_identity(&hold).map_err(|e| io_error(&hold, "read the hold folder", e))?;
    if given.inside_synced_library {
        settings.warn(
            volume,
            PublishWarning::HoldInsideSyncedLibrary {
                folder: hold.clone(),
            },
        );
    }
    let other_drive = fault::other_drive()
        || folder_identity(folder)
            .ok()
            .is_some_and(|(v, _)| v != volume);
    Ok(Place {
        folder: hold,
        other_drive,
        volume,
    })
}

fn hold_path(place: &Place, id: &str, original: &Path) -> PathBuf {
    let name = original.file_name().unwrap_or_default().to_string_lossy();
    place.folder.join(format!("{id}-{name}"))
}

fn store(
    settings: &PublishSettings<'_>,
    record: &WriteRecord,
    path: &Path,
) -> Result<(), HoldError> {
    if let Some(journal) = settings.journal {
        journal
            .save(record)
            .map_err(|e| io_error(path, "record the hold", e))?;
    }
    Ok(())
}

fn forget(settings: &PublishSettings<'_>, id: &str) {
    if let Some(journal) = settings.journal {
        let _ = journal.remove(id);
    }
}

fn need_journal(settings: &PublishSettings<'_>, path: &Path) -> Result<(), HoldError> {
    if settings.journal.is_none() {
        return Err(HoldError::Refused {
            path: path.into(),
            why: "holding by renaming needs a record store, so that a crash can be repaired".into(),
        });
    }
    Ok(())
}

// ============================================================
// An ordinary file
// ============================================================

fn replace_file(
    new_file: &Path,
    final_name: &Path,
    place: &Place,
    save: &SaveSettings<'_>,
    settings: &PublishSettings<'_>,
) -> Result<Replaced, HoldError> {
    // G3: content that is not on the disk is neither moved, linked nor copied.
    if fsx::is_cloud_only(final_name).unwrap_or(false) {
        if !settings.open_cloud_only {
            return Err(HoldError::CloudOnly {
                path: final_name.into(),
            });
        }
        // Read it all, then confirm it is on the disk now.
        File::open(final_name)
            .and_then(|mut f| io::copy(&mut f, &mut io::sink()))
            .map_err(|e| io_error(final_name, "download the file", e))?;
        if fsx::is_cloud_only(final_name).unwrap_or(true) {
            return Err(HoldError::CloudOnly {
                path: final_name.into(),
            });
        }
    }
    let mut target = Target::open(final_name, save)?;
    let original = target.path().to_owned();
    let original_identity = target.stamp().identity;
    let id = new_id();
    let hold = hold_path(place, &id, &original);
    let several_names = target.links() > 1;

    // K3 and K5: how the original is held.
    let method = if place.other_drive {
        HoldMethod::Copy
    } else if fault::hard_links_unsupported() {
        HoldMethod::Rename
    } else {
        HoldMethod::Link
    };
    let record = |method| {
        WriteRecord::Hold(HoldRecord {
            id: id.clone(),
            original: original.clone(),
            hold_name: hold.clone(),
            method,
            new_temp: new_file.into(),
            final_name: final_name.into(),
        })
    };

    let mut method = method;
    if method == HoldMethod::Link {
        store(settings, &record(HoldMethod::Link), final_name)?;
        match fsx::link_no_replace(&original, &hold) {
            Ok(NoReplace::Done) => {}
            Ok(_) => {
                // This drive holds no hard links (L4).
                method = HoldMethod::Rename;
                forget(settings, &id);
            }
            Err(e) => {
                forget(settings, &id);
                return Err(io_error(&hold, "give the original a hold name", e));
            }
        }
    }
    match method {
        HoldMethod::Link => {
            target.count_hold_name(hold.clone());
            let _ = fault::at(Step::HoldMade);
            let swapped = swap_in(new_file, &target, save);
            if let Err(e) = swapped {
                // The original is still at its names: the extra name goes.
                // But a swap that stopped part-way keeps its own record, and
                // finishing it later may complete the swap: then the hold is
                // the only whole copy of the original, so it stays, and so
                // does its record.
                let still = !swap_left_state(&e)
                    && stamp(&original).is_ok_and(|(s, _)| s.identity == original_identity);
                if still {
                    let _ = std::fs::remove_file(&hold);
                    forget(settings, &id);
                }
                return Err(e);
            }
        }
        HoldMethod::Copy => {
            // The intention first: a crash during the copy leaves a recorded
            // hold, which start-up recovery undoes (the original is untouched).
            store(settings, &record(HoldMethod::Copy), final_name)?;
            if let Err(e) = copy_to_hold(&original, &hold, place, settings) {
                forget(settings, &id);
                return Err(e);
            }
            let _ = fault::at(Step::HoldMade);
            if let Err(e) = swap_in(new_file, &target, save) {
                // Not when a part-way swap is recorded: finishing it later
                // would leave this copy as the only one of the original.
                if !swap_left_state(&e) {
                    let _ = std::fs::remove_file(&hold);
                    forget(settings, &id);
                }
                return Err(e);
            }
        }
        HoldMethod::Rename => {
            if !settings.drive_limits.hold_by_rename {
                return Err(HoldError::Refused {
                    path: final_name.into(),
                    why: "the drive holds no hard links and holding by renaming is switched off"
                        .into(),
                });
            }
            if target.links() > 1 {
                return Err(HoldError::Refused {
                    path: final_name.into(),
                    why: "a file with several names cannot be held by renaming it".into(),
                });
            }
            need_journal(settings, final_name)?;
            store(settings, &record(HoldMethod::Rename), final_name)?;
            settings.warn(
                place.volume,
                PublishWarning::HeldByRename {
                    folder: folder_of(final_name).into(),
                },
            );
            // G6, as late as possible.
            target.check_not_changed()?;
            std::fs::rename(&original, &hold)
                .map_err(|e| io_error(&hold, "move the original into the hold folder", e))?;
            let _ = fault::at(Step::HoldRenamed);
            drop(target);
            publish_after_rename(new_file, final_name, &hold, &id, settings)?;
        }
    }
    complete(
        new_file,
        final_name,
        &original,
        &hold,
        method,
        &id,
        place,
        settings,
        several_names,
    )
}

/// K5: the original is in the hold folder; publish the new file without
/// overwriting. A name taken meanwhile keeps everything.
fn publish_after_rename(
    new_file: &Path,
    final_name: &Path,
    hold: &Path,
    id: &str,
    settings: &PublishSettings<'_>,
) -> Result<(), HoldError> {
    match publish_one(new_file, final_name, settings) {
        Ok(done) => {
            // Consumed, as `replace_and_hold` promises: a copy made from
            // another drive leaves its source for the caller to remove.
            if done.copied_across_drives {
                let _ = std::fs::remove_file(new_file);
            }
            Ok(())
        }
        Err(PublishError::NameTaken { .. }) => Err(HoldError::NameTakenMeanwhile {
            final_name: final_name.into(),
            held_at: hold.into(),
        }),
        Err(e) => {
            // Put the original back, without overwriting.
            match fsx::rename_no_replace(hold, final_name) {
                Ok(NoReplace::Done) => {
                    forget(settings, id);
                    Err(HoldError::Publish(e))
                }
                other => Err(HoldError::LeftHeld {
                    final_name: final_name.into(),
                    held_at: hold.into(),
                    why: format!("{e}; putting the original back: {other:?}"),
                }),
            }
        }
    }
}

/// Whether a failed swap left a record of its own (a save under several names
/// that stopped part-way). Such a swap may still be completed at the next
/// start, so the held original must stay. `UnfinishedSave` and
/// `OtherUnfinishedSave` do NOT count: they are raised before any name is
/// changed, so the swap never began.
pub(crate) fn swap_left_state(error: &HoldError) -> bool {
    fn save_left_state(error: &SaveError) -> bool {
        match error {
            SaveError::Incomplete { .. }
            | SaveError::CanStillBeFinished { .. }
            | SaveError::RecordMismatch { .. } => true,
            SaveError::CopyNotDeleted { source, .. } => save_left_state(source),
            _ => false,
        }
    }
    matches!(error, HoldError::Save(e) if save_left_state(e))
}

/// Copy the new file beside the final name and swap it in over every name of
/// the original (rule A). The new file is removed once its copy is in place.
fn swap_in(new_file: &Path, target: &Target, save: &SaveSettings<'_>) -> Result<(), HoldError> {
    let path = target.given();
    let real = target.path();
    let folder = folder_of(real);
    let name = real.file_name().unwrap_or_default();
    // Declared first, so that it is released only after the temporary is gone.
    let mut new_lock = None;
    let mut temp = Scratch::new(folder, Kind::Copy, name)
        .map_err(|e| io_error(path, "reserve a temporary name", e))?;
    copy_file_exclusive(new_file, temp.path())
        .map_err(|e| io_error(path, "copy the new file beside the original", e))?;
    if !same_bytes(new_file, temp.path())
        .map_err(|e| io_error(path, "compare the copy with the new file", e))?
    {
        return Err(HoldError::CopyDiffers { path: path.into() });
    }
    publish_copy(target, save, &mut temp, Vec::new(), &mut new_lock)?;
    let _ = std::fs::remove_file(new_file);
    Ok(())
}

/// Copy `from` to the new name `to`, which must not exist, and flush it. If
/// the copy fails after `to` was created, `to` is removed again, so a
/// truncated copy never stays under a name someone may take for the file.
pub(super) fn copy_file_exclusive(from: &Path, to: &Path) -> io::Result<()> {
    copy_exclusive(from, to, &|| Ok(()))
}

/// [`copy_file_exclusive`] with a step run once the data is written (where a
/// test can make the copy fail).
pub(super) fn copy_exclusive(
    from: &Path,
    to: &Path,
    after_written: &dyn Fn() -> io::Result<()>,
) -> io::Result<()> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    // Not created by us if this fails: nothing to remove.
    let mut out = options.open(to)?;
    let copied = (|| {
        let mut input = File::open(from)?;
        io::copy(&mut input, &mut out)?;
        after_written()?;
        out.flush()?;
        let permissions = input.metadata()?.permissions();
        out.set_permissions(permissions)?;
        out.sync_all()
    })();
    if copied.is_err() {
        drop(out);
        let _ = std::fs::remove_file(to);
    }
    copied
}

/// K6: copy the original into the hold folder under a temporary name, compare,
/// and give it its hold name without overwriting.
fn copy_to_hold(
    original: &Path,
    hold: &Path,
    place: &Place,
    settings: &PublishSettings<'_>,
) -> Result<(), HoldError> {
    let length = std::fs::metadata(original)
        .map_err(|e| io_error(original, "read the original", e))?
        .len();
    let needed = length.saturating_add(settings.space_margin);
    if let Ok(available) = fsx::available_space(&place.folder) {
        if available < needed {
            return Err(HoldError::NotEnoughSpace {
                path: hold.into(),
                needed,
                available,
            });
        }
    }
    let mut scratch = Scratch::new(
        &place.folder,
        Kind::Hold,
        original.file_name().unwrap_or_default(),
    )
    .map_err(|e| io_error(&place.folder, "reserve a temporary name", e))?;
    copy_file_exclusive(original, scratch.path())
        .map_err(|e| io_error(hold, "copy the original to the hold folder", e))?;
    fault::at(Step::CrossCopied).map_err(|e| io_error(hold, "copy the original", e))?;
    if !same_bytes(original, scratch.path()).map_err(|e| io_error(hold, "compare the copy", e))? {
        return Err(HoldError::CopyDiffers { path: hold.into() });
    }
    // The hold name carries a fresh id, so nothing is there; a drive that
    // cannot rename without overwriting may rename plainly.
    match fsx::rename_no_replace(scratch.path(), hold) {
        Ok(NoReplace::Done) => {}
        Ok(_) => std::fs::rename(scratch.path(), hold)
            .map_err(|e| io_error(hold, "give the copy its hold name", e))?,
        Err(e) => return Err(io_error(hold, "give the copy its hold name", e)),
    }
    scratch.keep();
    Ok(())
}

// ============================================================
// A shortcut
// ============================================================

fn replace_shortcut(
    new_file: &Path,
    final_name: &Path,
    kind: LinkKind,
    place: &Place,
    settings: &PublishSettings<'_>,
) -> Result<Replaced, HoldError> {
    need_journal(settings, final_name)?;
    let id = new_id();
    let hold = hold_path(place, &id, final_name);
    let before = fsx::identity_at(final_name).ok();
    let record = WriteRecord::Hold(HoldRecord {
        id: id.clone(),
        original: final_name.into(),
        hold_name: hold.clone(),
        method: if place.other_drive {
            HoldMethod::Copy
        } else {
            HoldMethod::Rename
        },
        new_temp: new_file.into(),
        final_name: final_name.into(),
    });
    let method = if place.other_drive {
        HoldMethod::Copy
    } else {
        HoldMethod::Rename
    };
    if place.other_drive {
        // The shortcut itself is copied, never its target.
        #[cfg(unix)]
        {
            if kind != LinkKind::Symlink {
                return Err(HoldError::Refused {
                    path: final_name.into(),
                    why: "an alias cannot be held on another drive yet".into(),
                });
            }
            let to = std::fs::read_link(final_name)
                .map_err(|e| io_error(final_name, "read the shortcut", e))?;
            store(settings, &record, final_name)?;
            std::os::unix::fs::symlink(&to, &hold)
                .map_err(|e| io_error(&hold, "copy the shortcut", e))?;
            if std::fs::read_link(&hold).ok().as_deref() != Some(to.as_path()) {
                let _ = std::fs::remove_file(&hold);
                forget(settings, &id);
                return Err(HoldError::CopyDiffers { path: hold });
            }
            if fsx::identity_at(final_name).ok() != before {
                let _ = std::fs::remove_file(&hold);
                forget(settings, &id);
                return Err(HoldError::Refused {
                    path: final_name.into(),
                    why: "the shortcut changed meanwhile".into(),
                });
            }
            std::fs::remove_file(final_name)
                .map_err(|e| io_error(final_name, "remove the shortcut", e))?;
        }
        #[cfg(not(unix))]
        {
            let _ = kind;
            return Err(HoldError::Refused {
                path: final_name.into(),
                why: "a shortcut cannot be held on another drive here".into(),
            });
        }
    } else {
        store(settings, &record, final_name)?;
        if fsx::identity_at(final_name).ok() != before {
            forget(settings, &id);
            return Err(HoldError::Refused {
                path: final_name.into(),
                why: "the shortcut changed meanwhile".into(),
            });
        }
        std::fs::rename(final_name, &hold)
            .map_err(|e| io_error(&hold, "move the shortcut into the hold folder", e))?;
    }
    let _ = fault::at(Step::HoldRenamed);
    publish_after_rename(new_file, final_name, &hold, &id, settings)?;
    complete(
        new_file, final_name, final_name, &hold, method, &id, place, settings, false,
    )
}

// ============================================================
// Completing
// ============================================================

/// The replacement is done: record it, which starts the holding period (K7).
#[allow(clippy::too_many_arguments)]
fn complete(
    _new_file: &Path,
    final_name: &Path,
    original: &Path,
    hold: &Path,
    method: HoldMethod,
    id: &str,
    place: &Place,
    settings: &PublishSettings<'_>,
    several_names: bool,
) -> Result<Replaced, HoldError> {
    let _ = fault::at(Step::Replaced);
    let identity = fsx::identity_at(final_name)
        .map_err(|e| io_error(final_name, "read the new file's identity", e))?;
    let fingerprint =
        fingerprint(final_name).map_err(|e| io_error(final_name, "fingerprint the new file", e))?;
    let held_id = new_id();
    let completed_at = now_seconds();
    let held = HeldRecord {
        id: held_id.clone(),
        hold_name: hold.into(),
        original_name: original.into(),
        completed_at,
        new_identity: FileIdentity::from(identity),
        new_fingerprint: fingerprint,
        drive: place.volume,
    };
    // The record of the completed replacement first, then the unfinished one.
    store(settings, &WriteRecord::Held(held), final_name)?;
    forget(settings, id);
    Ok(Replaced {
        final_name: final_name.into(),
        held: Some(HeldFile {
            record_id: held_id,
            hold_name: hold.into(),
            original_name: original.into(),
            method,
            completed_at,
            original_had_several_names: several_names,
        }),
    })
}
