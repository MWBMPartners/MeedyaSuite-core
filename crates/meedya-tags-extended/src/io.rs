// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.
//
// File I/O wrapper around `lofty`.
//
// `TagFile` is the read/edit/save handle used by the rest of the crate.
// Lofty's design preserves frames it doesn't recognise across read+save
// cycles, which gives us pass-through of foreign DJ blobs (Serato GEOBs,
// Rekordbox PRIVs, etc.) for free — provided the caller doesn't strip
// tags between read and write.

use std::path::{Path, PathBuf};

use lofty::config::WriteOptions;
use lofty::file::TaggedFile;
use lofty::prelude::*;
use lofty::tag::{Tag, TagType};
use meedya_metadata::{PendingRetry, SaveFailure, SaveSettings};

/// Read/edit/save handle for a single audio (or video) file.
///
/// On `open`, lofty parses every tag the file contains. On `save`, every
/// tag is written back — including frames lofty doesn't model (Serato
/// Markers2, Rekordbox PRIV, etc.) which round-trip as opaque bytes.
pub struct TagFile {
    path: PathBuf,
    inner: TaggedFile,
}

impl TagFile {
    pub fn open(path: &Path) -> Result<Self, String> {
        let inner = lofty::read_from_path(path)
            .map_err(|e| format!("Failed to read tags from {}: {}", path.display(), e))?;
        Ok(Self {
            path: path.to_path_buf(),
            inner,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Save back to the original path. Preserves foreign frames.
    ///
    /// The change is made on a copy, the copy is read back and its audio
    /// compared with the original's, and only then does it replace the file
    /// (SAFE-FILE-WRITING rule A). A file that cannot be saved safely, for
    /// example a FLAC with no room for the tags, is refused and left as it
    /// was. Use [`TagFile::save_with`] to pass the app's settings.
    pub fn save(&mut self) -> Result<(), String> {
        self.save_to(&self.path.clone())
    }

    /// Save to a different path, which must already exist.
    pub fn save_to(&mut self, dest: &Path) -> Result<(), String> {
        self.save_to_with(dest, &SaveSettings::default(), None)
    }

    /// [`TagFile::save`] with the app's folders, record store and retry limits.
    /// A failure says what happened and whether trying again later is worth it.
    pub fn save_with(
        &mut self,
        settings: &SaveSettings<'_>,
        previous: Option<&PendingRetry>,
    ) -> Result<(), String> {
        self.save_to_with(&self.path.clone(), settings, previous)
    }

    fn save_to_with(
        &mut self,
        dest: &Path,
        settings: &SaveSettings<'_>,
        previous: Option<&PendingRetry>,
    ) -> Result<(), String> {
        let inner = &self.inner;
        meedya_metadata::save_with_change(
            dest,
            settings,
            previous,
            &mut |copy| {
                inner
                    .save_to_path(copy, WriteOptions::default())
                    .map_err(|e| e.to_string())
            },
            Some(&|copy| {
                // By content: the copy's own name says nothing of its type.
                lofty::probe::Probe::open(copy)
                    .and_then(|probe| probe.guess_file_type()?.read())
                    .map(|_| ())
                    .map_err(|e| format!("the saved file cannot be read: {e}"))
            }),
        )
        .map_err(|failure| {
            format!(
                "Failed to save tags to {}: {}",
                dest.display(),
                explain(failure)
            )
        })
    }

    /// Read access to the file's primary tag (e.g., ID3v2 for MP3, ilst for MP4).
    /// Returns `None` if the file has no tag of any kind.
    pub fn primary_tag(&self) -> Option<&Tag> {
        self.inner.primary_tag()
    }

    /// Mutable access to the primary tag, creating one if absent.
    ///
    /// Lofty requires the caller to know the tag type up-front; we use the
    /// file's `primary_tag_type()` so this is correct per format.
    pub fn primary_tag_mut(&mut self) -> &mut Tag {
        if self.inner.primary_tag_mut().is_none() {
            let tag_type = self.inner.primary_tag_type();
            self.inner.insert_tag(Tag::new(tag_type));
        }
        self.inner
            .primary_tag_mut()
            .expect("primary tag was just inserted")
    }

    /// Read access to a specific tag type (when one file holds multiple,
    /// e.g., an MP3 with both ID3v2 and APE).
    pub fn tag(&self, tag_type: TagType) -> Option<&Tag> {
        self.inner.tag(tag_type)
    }

    pub fn tag_mut(&mut self, tag_type: TagType) -> Option<&mut Tag> {
        self.inner.tag_mut(tag_type)
    }

    /// Underlying `TaggedFile` for low-level format-specific reads
    /// (used by future Serato/Rekordbox/Traktor parsers).
    pub fn inner(&self) -> &TaggedFile {
        &self.inner
    }

    pub fn inner_mut(&mut self) -> &mut TaggedFile {
        &mut self.inner
    }
}

/// What a failed save says, in words.
fn explain(failure: SaveFailure) -> String {
    match failure {
        SaveFailure::RetryLater { error, .. } | SaveFailure::Final { error, .. } => {
            error.to_string()
        }
        SaveFailure::Cancelled { .. } => "the save was cancelled".into(),
        // A failure kind added later is still shown, never hidden.
        other => format!("{other:?}"),
    }
}
