// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.
//
// Promoting a numbered set (SAFE-FILE-WRITING C2, B5). A new file that could
// not be fully checked took a numbered name beside the original (`01 Song
// (2).m4a`). Once it has been checked and passed, and overwriting is on, it
// replaces the original (which is held) and its side files follow. With
// overwriting off, or a check that is still not a pass, nothing is touched.

use std::path::PathBuf;

use super::hold::{replace_and_hold, HeldFile, HoldError};
use super::one::{publish_one, PublishError};
use super::set::{NewFile, Verdict};
use super::settings::PublishSettings;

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
    for (index, file) in files.iter().enumerate() {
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
            Err(e) => report
                .left
                .push((file.numbered.clone(), LeftWhy::Refused(e))),
        }
    }
    report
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
