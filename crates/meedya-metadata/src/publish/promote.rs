// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.
//
// Promoting a numbered set (SAFE-FILE-WRITING C2, B5). A new file that could
// not be fully checked took a numbered name beside the original (`01 Song
// (2).m4a`). Once it has been checked and passed, and overwriting is on, it
// replaces the original (which is held) and its side files follow. With
// overwriting off, or a check that is still not a pass, nothing is touched.

use std::path::PathBuf;

use crate::fsx::{self, NoReplace};

use super::hold::{copy_exclusive, replace_and_hold, HeldFile, HoldError};
use super::one::{publish_one, same_bytes, PublishError};
use super::set::{NewFile, Verdict};
use super::settings::PublishSettings;
use super::write_journal::HoldMethod;

/// One numbered file and the name it should have.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct Promotion {
    pub numbered: PathBuf,
    pub original: PathBuf,
}

impl Promotion {
    pub fn new(numbered: impl Into<PathBuf>, original: impl Into<PathBuf>) -> Self {
        Self {
            numbered: numbered.into(),
            original: original.into(),
        }
    }
}

/// Why a file was left numbered.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum LeftWhy {
    OverwriteOff,
    NotPassed,
    /// The media file was not promoted, so its side files stay with it.
    MediaNotPromoted,
    Refused(String),
    /// Another file of the set could not be promoted, so this one was put
    /// back under its numbered name (or never promoted): a set is never left
    /// split across two names. The text says which file failed and why.
    SetRolledBack(String),
    /// Another file of the set could not be promoted AND this one could not be
    /// put back. It stays promoted; the set is split and a person must look.
    /// The text says why it could not be put back.
    SetSplit(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Promoted {
    pub from: PathBuf,
    pub to: PathBuf,
    pub held: Option<HeldFile>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
#[non_exhaustive]
pub struct PromoteReport {
    pub promoted: Vec<Promoted>,
    pub left: Vec<(PathBuf, LeftWhy)>,
}

/// Promote a numbered set. `files[0]` is the media file when `has_media` is
/// true; if it cannot be promoted the side files are left too, so a set is
/// never split across two names.
pub fn promote_numbered(
    files: &[Promotion],
    has_media: bool,
    verdict: &Verdict,
    settings: &PublishSettings<'_>,
) -> PromoteReport {
    let mut report = PromoteReport::default();
    let blocked = if !settings.overwrite {
        Some(LeftWhy::OverwriteOff)
    } else if !matches!(verdict, Verdict::Passed) {
        Some(LeftWhy::NotPassed)
    } else {
        None
    };
    if let Some(why) = blocked {
        report
            .left
            .extend(files.iter().map(|f| (f.numbered.clone(), why.clone())));
        return report;
    }
    let default_save = crate::save_settings::SaveSettings::default();
    let save = settings.save.unwrap_or(&default_save);
    let mut failed: Option<String> = None;
    for (index, file) in files.iter().enumerate() {
        if failed.is_some() {
            report.left.push((
                file.numbered.clone(),
                LeftWhy::SetRolledBack(failed.clone().unwrap_or_default()),
            ));
            continue;
        }
        if has_media && index > 0 && report.promoted.is_empty() {
            report
                .left
                .push((file.numbered.clone(), LeftWhy::MediaNotPromoted));
            continue;
        }
        match promote_one(file, save, settings) {
            Ok(held) => report.promoted.push(Promoted {
                from: file.numbered.clone(),
                to: file.original.clone(),
                held,
            }),
            Err(e) => {
                report
                    .left
                    .push((file.numbered.clone(), LeftWhy::Refused(e.clone())));
                if has_media && !report.promoted.is_empty() {
                    failed = Some(format!("{}: {e}", file.numbered.display()));
                }
            }
        }
    }
    if let Some(why) = failed {
        roll_back(&mut report, &why, settings);
    }
    report
}

/// Undo every promotion of a set that could not be completed, last first, so
/// that no set is left split across two names. What cannot be undone is
/// reported as such, and stays in `promoted` only if it really still stands
/// at its name.
fn roll_back(report: &mut PromoteReport, why: &str, settings: &PublishSettings<'_>) {
    let mut stuck = Vec::new();
    while let Some(done) = report.promoted.pop() {
        match undo(&done, settings) {
            Ok(note) => {
                let text = match note {
                    Some(note) => format!("{why}; {note}"),
                    None => why.into(),
                };
                report
                    .left
                    .push((done.from.clone(), LeftWhy::SetRolledBack(text)));
            }
            Err(failure) => {
                report.left.push((
                    done.from.clone(),
                    LeftWhy::SetSplit(format!("it could not be put back: {}", failure.text)),
                ));
                if failure.still_promoted {
                    stuck.push(done);
                }
            }
        }
    }
    stuck.reverse();
    report.promoted = stuck;
}

/// Why a promotion could not be undone, and where that leaves the files.
#[derive(Debug)]
pub(super) struct UndoFailed {
    pub(super) text: String,
    /// The new file stands at its real name again, as before the attempt.
    /// `false`: it is still under its numbered name and the real name is empty
    /// (the text says where the original is kept).
    pub(super) still_promoted: bool,
}

impl UndoFailed {
    fn unchanged(text: String) -> Self {
        Self {
            text,
            still_promoted: true,
        }
    }
}

/// Put one promoted file back under its numbered name and its held original
/// back at its name, never overwriting. `Ok(Some(note))`: everything is back,
/// but something harmless could not be tidied (the note says what). `Err`:
/// see [`UndoFailed`].
pub(super) fn undo(
    done: &Promoted,
    settings: &PublishSettings<'_>,
) -> Result<Option<String>, UndoFailed> {
    let step = |from: &std::path::Path, to: &std::path::Path| match fsx::rename_no_replace(from, to)
    {
        Ok(NoReplace::Done) => Ok(()),
        Ok(_) => Err(format!(
            "this drive cannot rename {} without overwriting",
            from.display()
        )),
        Err(e) => Err(format!("{}: {e}", from.display())),
    };
    match &done.held {
        None => step(&done.to, &done.from)
            .map(|()| None)
            .map_err(UndoFailed::unchanged),
        Some(held) => {
            // Only one of the original's names is known, and a replacement
            // changed all of them: putting back one would leave the others
            // with the new content. Nothing is changed; a person must look.
            if held.original_had_several_names {
                return Err(UndoFailed::unchanged(format!(
                    "the original had several names, which were all replaced; it is \
                     kept at {}",
                    held.hold_name.display()
                )));
            }
            step(&done.to, &done.from).map_err(UndoFailed::unchanged)?;
            if let Err(e) = put_original_back(held, &done.to, &step) {
                // The new file goes back to its place so that nothing is lost.
                return Err(match step(&done.from, &done.to) {
                    Ok(()) => UndoFailed::unchanged(e),
                    Err(back) => UndoFailed {
                        text: format!(
                            "{e}; the new file could not go back to {} either ({back}); it \
                             is at {} and the original is kept at {}",
                            done.to.display(),
                            done.from.display(),
                            held.hold_name.display()
                        ),
                        still_promoted: false,
                    },
                });
            }
            if let Some(journal) = settings.journal {
                // The files are back; only the note about the hold stays.
                if let Err(e) = journal.remove(&held.record_id) {
                    return Ok(Some(format!(
                        "the record of the hold could not be removed ({e}); it is \
                         cleared at the next start"
                    )));
                }
            }
            Ok(None)
        }
    }
}

/// Move the held original back to `to`. A hold on another drive cannot be
/// renamed across, so it is copied back (compared, never overwriting, and a
/// copy that fails part-way is removed) and the held copy removed once the
/// original stands again.
pub(super) fn put_original_back(
    held: &HeldFile,
    to: &std::path::Path,
    step: &dyn Fn(&std::path::Path, &std::path::Path) -> Result<(), String>,
) -> Result<(), String> {
    match step(&held.hold_name, to) {
        Ok(()) => Ok(()),
        Err(e) if held.method == HoldMethod::Copy => {
            copy_back(&held.hold_name, to).map_err(|c| format!("{e}; copying it back: {c}"))
        }
        Err(e) => Err(e),
    }
}

fn copy_back(from: &std::path::Path, to: &std::path::Path) -> Result<(), String> {
    copy_exclusive(from, to, &|| {
        crate::fault::at(crate::fault::Step::CopiedBack)
    })
    .map_err(|e| e.to_string())?;
    match same_bytes(from, to) {
        Ok(true) => {
            // The original stands again; a held copy that cannot be removed
            // is only a spare, so this is not a failure.
            let _ = std::fs::remove_file(from);
            Ok(())
        }
        other => {
            let _ = std::fs::remove_file(to);
            Err(format!("the copy did not match ({other:?})"))
        }
    }
}

fn promote_one(
    file: &Promotion,
    save: &crate::save_settings::SaveSettings<'_>,
    settings: &PublishSettings<'_>,
) -> Result<Option<HeldFile>, String> {
    if file.original.symlink_metadata().is_err() {
        // The original is gone: the numbered file simply takes its name.
        return publish_one(&file.numbered, &file.original, settings)
            .map(|_| None)
            .map_err(|e: PublishError| e.to_string());
    }
    let new = NewFile::new(&file.numbered, &file.original, Verdict::Passed);
    replace_and_hold(&new.temp, &new.final_name, &new.verdict, save, settings)
        .map(|r| r.held)
        .map_err(|e: HoldError| e.to_string())
}
