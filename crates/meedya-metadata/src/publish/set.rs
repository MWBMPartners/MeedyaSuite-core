// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.
//
// Publish a song and its side files together (SAFE-FILE-WRITING B3, B4, B6,
// B7, C1, C2, G2 and the clash rules).
//
// The media file is published first and its side files after it. If every
// intended name is free they are published under those names. If any of them
// is taken (by a different file, a shortcut, a junction, or by anything at all
// when the new file was not fully checked), the WHOLE set takes the first
// number that is free for all of its names (`01 Song (2).m4a`,
// `01 Song (2).ttml`), so the names always match. Nothing is overwritten. A
// name that is taken between the check and the publish moves the set on to the
// next number: whatever was already published is given back its temporary name
// first (a rename that never overwrites), then the set is tried again.
//
// Replacing an existing file under the overwrite setting is `replace_and_hold`
// (see `hold`).

use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};

use super::numbering::{first_free_number, numbered, numbered_side, side_suffix};
use super::one::{publish_one, PublishError, PublishMethod};
use super::settings::PublishSettings;
use crate::fsx::{self, LinkKind, NoReplace};
use crate::leftovers::folder_of;

/// The result of a file's check, as the app reports it.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Verdict {
    /// Passed at least the default check.
    Passed,
    /// The check could not run, or a lowered check ran (rule C2). The file is
    /// published under its real name when that is free, and never replaces
    /// anything.
    NotFullyChecked { reason: String },
    /// The check ran and failed. The file is not published.
    Failed { reason: String },
}

/// One finished file, still under its temporary name.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct NewFile {
    pub temp: PathBuf,
    pub final_name: PathBuf,
    pub verdict: Verdict,
}

impl NewFile {
    pub fn new(temp: impl Into<PathBuf>, final_name: impl Into<PathBuf>, verdict: Verdict) -> Self {
        Self {
            temp: temp.into(),
            final_name: final_name.into(),
            verdict,
        }
    }
}

/// A media file and its side files (lyrics, subtitles, pictures, ...). Every
/// side file's name starts with the media file's name part followed by a dot,
/// and stands in the media file's folder.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct FileSet {
    /// The media file's intended name. With no `media`, the media file is
    /// already in the library under this name and only side files are added
    /// (B7, SFW-B-13).
    pub media_name: PathBuf,
    pub media: Option<NewFile>,
    pub sides: Vec<NewFile>,
}

impl FileSet {
    pub fn with_media(media: NewFile) -> Self {
        Self {
            media_name: media.final_name.clone(),
            media: Some(media),
            sides: Vec::new(),
        }
    }

    /// Only side files, for a media file that is already in place.
    pub fn sides_only(media_name: impl Into<PathBuf>) -> Self {
        Self {
            media_name: media_name.into(),
            media: None,
            sides: Vec::new(),
        }
    }

    pub fn side(mut self, side: NewFile) -> Self {
        self.sides.push(side);
        self
    }
}

/// Why the set could not take its intended names.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum NumberedWhy {
    /// A different file stands at the name.
    NameTaken { name: PathBuf },
    /// The new file was not fully checked, so it never replaces (rule C2), and
    /// the name is taken.
    NotFullyChecked { name: PathBuf },
    /// A symbolic link or alias stands at the name (rule G2).
    Shortcut { name: PathBuf },
    /// A Windows junction stands at the name: never replaced or written
    /// through, whatever the overwrite setting (rule G2).
    Junction { name: PathBuf },
    /// The name was free when looked at and taken before it was published.
    TakenMeanwhile { name: PathBuf },
}

/// A file of the set that was published.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct PublishedFile {
    pub temp: PathBuf,
    /// The name it really has: the app uses this for its records.
    pub final_name: PathBuf,
    pub method: PublishMethod,
    pub verdict: Verdict,
    /// Copied from another drive; the source is left for the app to remove.
    pub copied_across_drives: bool,
}

/// Why a file of the set was left unpublished (its temporary file is kept).
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum SkipReason {
    /// Its own check failed (rule C1).
    Failed { reason: String },
    /// The media file failed, so nothing of the set is published (B6).
    MediaFailed,
    /// Publishing it was refused or failed; nothing was changed.
    NotPublished { why: String },
    /// It was to replace a file, whose original is kept at `held_at` (the name
    /// was taken meanwhile, or the original could not be put back).
    OriginalHeld {
        name: PathBuf,
        held_at: PathBuf,
        why: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Skipped {
    pub temp: PathBuf,
    pub why: SkipReason,
}

/// What `publish_set` did.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
#[non_exhaustive]
pub struct PublishedSet {
    pub published: Vec<PublishedFile>,
    /// The number the set took, if it took one.
    pub number: Option<u32>,
    /// Why, for the app to record and report.
    pub why: Vec<NumberedWhy>,
    pub skipped: Vec<Skipped>,
    /// Originals replaced under the overwrite setting, now held.
    pub held: Vec<super::hold::HeldFile>,
}

/// The most times a set is tried again because a name was taken meanwhile.
const MOST_RACES: usize = 50;

fn refused(path: &Path, why: &str) -> PublishError {
    PublishError::Refused {
        path: path.into(),
        why: why.into(),
    }
}

/// Publish a set, never overwriting. See the module notes.
pub fn publish_set(
    set: &FileSet,
    settings: &PublishSettings<'_>,
) -> Result<PublishedSet, PublishError> {
    let folder = folder_of(&set.media_name);
    let media_file_name = set
        .media_name
        .file_name()
        .ok_or_else(|| refused(&set.media_name, "the path names no file"))?
        .to_owned();
    if let Some(media) = &set.media {
        if media.final_name != set.media_name {
            return Err(refused(
                &media.final_name,
                "the media file's name differs from the set's media name",
            ));
        }
    }
    // Every side file must belong to the media file and stand beside it.
    let mut suffixes: Vec<OsString> = Vec::new();
    for side in &set.sides {
        let suffix = side
            .final_name
            .file_name()
            .and_then(|n| side_suffix(&media_file_name, n))
            .filter(|_| folder_of(&side.final_name) == folder)
            .ok_or_else(|| {
                refused(
                    &side.final_name,
                    "a side file must stand beside its media file and be named after it",
                )
            })?;
        suffixes.push(suffix);
    }
    if settings.is_cancelled() {
        return Err(PublishError::Cancelled {
            path: set.media_name.clone(),
        });
    }

    let mut result = PublishedSet::default();
    let media_failed = set
        .media
        .as_ref()
        .is_some_and(|m| matches!(m.verdict, Verdict::Failed { .. }));
    let mut items: Vec<(&NewFile, Option<&OsString>)> = Vec::new();
    if let Some(media) = &set.media {
        match &media.verdict {
            Verdict::Failed { reason } => result.skipped.push(Skipped {
                temp: media.temp.clone(),
                why: SkipReason::Failed {
                    reason: reason.clone(),
                },
            }),
            _ => items.push((media, None)),
        }
    }
    for (side, suffix) in set.sides.iter().zip(&suffixes) {
        match &side.verdict {
            _ if media_failed => result.skipped.push(Skipped {
                temp: side.temp.clone(),
                why: SkipReason::MediaFailed,
            }),
            Verdict::Failed { reason } => result.skipped.push(Skipped {
                temp: side.temp.clone(),
                why: SkipReason::Failed {
                    reason: reason.clone(),
                },
            }),
            _ => items.push((side, Some(suffix))),
        }
    }
    if items.is_empty() {
        return Ok(result);
    }

    // A set that has begun is finished.
    let mut inner = settings.clone();
    inner.cancel = None;

    // Overwriting allowed and every taken name replaceable: replace, hold.
    if settings.overwrite {
        let taken: Vec<&NewFile> = items
            .iter()
            .map(|(f, _)| *f)
            .filter(|f| taken_reason(f).is_some())
            .collect();
        if !taken.is_empty() && taken.iter().all(|f| replaceable(f, settings)) {
            return replace_set(&items, result, &inner, folder, set.media.is_some());
        }
    }

    let mut number: Option<u32> = None;
    let mut why: Vec<NumberedWhy> = Vec::new();
    let mut raced_at: Option<PathBuf> = None;
    for _ in 0..=MOST_RACES {
        if let Some(name) = raced_at.take() {
            why.push(NumberedWhy::TakenMeanwhile { name });
        }
        if number.is_none() {
            let taken: Vec<NumberedWhy> = items
                .iter()
                .filter_map(|(file, _)| taken_reason(file))
                .collect();
            if !taken.is_empty() {
                why.extend(taken);
                number = Some(next_number(folder, &media_file_name, &suffixes, 2)?);
            }
        }
        let mut done: Vec<PublishedFile> = Vec::new();
        let mut skipped: Vec<Skipped> = Vec::new();
        let mut raced = None;
        for (index, (file, suffix)) in items.iter().enumerate() {
            let target = match (number, suffix) {
                (None, _) => file.final_name.clone(),
                (Some(n), None) => folder.join(numbered(&media_file_name, n)),
                (Some(n), Some(s)) => folder.join(numbered_side(&media_file_name, s, n)),
            };
            match publish_one(&file.temp, &target, &inner) {
                Ok(one) => done.push(PublishedFile {
                    temp: file.temp.clone(),
                    final_name: one.final_name,
                    method: one.method,
                    verdict: file.verdict.clone(),
                    copied_across_drives: one.copied_across_drives,
                }),
                Err(PublishError::NameTaken { .. }) => {
                    raced = Some(target);
                    break;
                }
                // The media file could not be published: nothing of the set is.
                Err(e) if index == 0 && set.media.is_some() => return Err(e),
                // A side file could not be published; the others still are.
                Err(e) => skipped.push(Skipped {
                    temp: file.temp.clone(),
                    why: SkipReason::NotPublished { why: e.to_string() },
                }),
            }
        }
        match raced {
            None => {
                result.published = done;
                result.skipped.extend(skipped);
                result.number = number;
                result.why = why;
                return Ok(result);
            }
            Some(name) => {
                give_back(&done)?;
                number = Some(next_number(
                    folder,
                    &media_file_name,
                    &suffixes,
                    number.map_or(2, |n| n + 1),
                )?);
                raced_at = Some(name);
            }
        }
    }
    Err(refused(
        &set.media_name,
        "the names kept being taken while the set was published",
    ))
}

/// Whether a taken name may be replaced: the new file passed (C2), and what
/// stands there is a file or a replaceable shortcut, not a cloud-only file
/// unless that is allowed (G3), and not a junction (G2).
fn replaceable(file: &NewFile, settings: &PublishSettings<'_>) -> bool {
    if !matches!(file.verdict, Verdict::Passed) {
        return false;
    }
    match fsx::link_kind(&file.final_name) {
        Ok(LinkKind::Plain) => {
            settings.open_cloud_only || !fsx::is_cloud_only(&file.final_name).unwrap_or(true)
        }
        Ok(kind) => kind.is_replaceable_shortcut(),
        Err(_) => false,
    }
}

/// Replace what stands at taken names (holding it) and publish the rest.
fn replace_set(
    items: &[(&NewFile, Option<&OsString>)],
    mut result: PublishedSet,
    settings: &PublishSettings<'_>,
    _folder: &Path,
    has_media: bool,
) -> Result<PublishedSet, PublishError> {
    let default_save = crate::save_settings::SaveSettings::default();
    let save = settings.save.unwrap_or(&default_save);
    for (index, (file, _)) in items.iter().enumerate() {
        let outcome = if taken_reason(file).is_some() {
            super::hold::replace_and_hold(
                &file.temp,
                &file.final_name,
                &file.verdict,
                save,
                settings,
            )
            .map(|r| (r.held, PublishMethod::Replaced, false))
            .map_err(|e| match e {
                super::hold::HoldError::Publish(p) => p,
                // The place the original is kept must not be lost in text.
                super::hold::HoldError::NameTakenMeanwhile {
                    final_name,
                    held_at,
                } => PublishError::OriginalHeld {
                    why: "the name was taken meanwhile".into(),
                    path: final_name,
                    held_at,
                },
                super::hold::HoldError::LeftHeld {
                    final_name,
                    held_at,
                    why,
                } => PublishError::OriginalHeld {
                    path: final_name,
                    held_at,
                    why,
                },
                other => refused(&file.final_name, &other.to_string()),
            })
        } else {
            publish_one(&file.temp, &file.final_name, settings)
                .map(|one| (None, one.method, one.copied_across_drives))
        };
        match outcome {
            Ok((held, method, copied)) => {
                result.held.extend(held);
                result.published.push(PublishedFile {
                    temp: file.temp.clone(),
                    final_name: file.final_name.clone(),
                    method,
                    verdict: file.verdict.clone(),
                    copied_across_drives: copied,
                });
            }
            Err(e) if index == 0 && has_media => return Err(e),
            Err(PublishError::OriginalHeld {
                held_at, why, path, ..
            }) => result.skipped.push(Skipped {
                temp: file.temp.clone(),
                why: SkipReason::OriginalHeld {
                    name: path,
                    held_at,
                    why,
                },
            }),
            Err(e) => result.skipped.push(Skipped {
                temp: file.temp.clone(),
                why: SkipReason::NotPublished { why: e.to_string() },
            }),
        }
    }
    Ok(result)
}

fn next_number(
    folder: &Path,
    media: &std::ffi::OsStr,
    suffixes: &[OsString],
    start: u32,
) -> Result<u32, PublishError> {
    first_free_number(folder, media, suffixes, start).map_err(|e| PublishError::Io {
        path: folder.into(),
        step: "choose a free number",
        source: e,
    })
}

/// Why `file`'s intended name cannot be used, if it cannot (rule G2 and the
/// clash rules). Nothing is overwritten in any case.
fn taken_reason(file: &NewFile) -> Option<NumberedWhy> {
    let name = file.final_name.clone();
    match fsx::link_kind(&file.final_name) {
        Ok(LinkKind::Missing) => None,
        Ok(LinkKind::Symlink | LinkKind::MacAlias) => Some(NumberedWhy::Shortcut { name }),
        Ok(LinkKind::WindowsJunction | LinkKind::OtherReparse) => {
            Some(NumberedWhy::Junction { name })
        }
        Ok(_) | Err(_) => Some(if matches!(file.verdict, Verdict::NotFullyChecked { .. }) {
            NumberedWhy::NotFullyChecked { name }
        } else {
            NumberedWhy::NameTaken { name }
        }),
    }
}

/// Give files published in a failed attempt their temporary names back, last
/// first. A rename that never overwrites; where the drive cannot, a plain
/// rename of a name that was ours a moment ago.
fn give_back(done: &[PublishedFile]) -> Result<(), PublishError> {
    for file in done.iter().rev() {
        let undone = if file.copied_across_drives {
            // The source is still there; the copy is ours and identical.
            match super::one::same_bytes(&file.temp, &file.final_name) {
                Ok(true) => std::fs::remove_file(&file.final_name),
                Ok(false) => Err(io::Error::other("the published copy changed")),
                Err(e) => Err(e),
            }
        } else {
            match fsx::rename_no_replace(&file.final_name, &file.temp) {
                Ok(NoReplace::Done) => Ok(()),
                Ok(_) => std::fs::rename(&file.final_name, &file.temp),
                Err(e) => Err(e),
            }
        };
        undone.map_err(|e| PublishError::Io {
            path: file.final_name.clone(),
            step: "undo a publish that raced with another program",
            source: e,
        })?;
    }
    Ok(())
}

/// What `discard_duplicate` decided.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum DuplicateOutcome {
    /// The new file's temporary was removed.
    Discarded,
    /// Both are kept; the existing file is missing, failed its check or could
    /// not be fully checked (never lose the only good copy).
    KeptBoth { why: String },
}

/// Discard a new file that the app has judged a true duplicate of `existing`
/// (what "the same song" means stays the app's, core issue 126), but only once
/// the existing file is present and passed at least the default check. The
/// side files of a discarded duplicate are not touched: the app keeps and
/// reports them (core issue 127).
pub fn discard_duplicate(
    new: &NewFile,
    existing: &Path,
    existing_verdict: &Verdict,
) -> io::Result<DuplicateOutcome> {
    let present = std::fs::metadata(existing).is_ok_and(|m| m.is_file());
    if !present {
        return Ok(DuplicateOutcome::KeptBoth {
            why: "the existing file is not there".into(),
        });
    }
    if !matches!(existing_verdict, Verdict::Passed) {
        return Ok(DuplicateOutcome::KeptBoth {
            why: "the existing file has not passed its check".into(),
        });
    }
    std::fs::remove_file(&new.temp)?;
    Ok(DuplicateOutcome::Discarded)
}
