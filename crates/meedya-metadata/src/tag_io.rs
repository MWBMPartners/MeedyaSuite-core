// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License.
//
// File I/O tag reading and writing via lofty.
// =============================================
//
// Provides unified tag read/write for all supported audio formats:
// MP4/M4A, FLAC, OGG/Opus, MP3 (ID3v2), WavPack, APE, WAV, AIFF.
//
// File format is auto-detected from the file probe — consumers never
// specify which format to use. The CommonTag enum drives field name
// mapping to the correct tag type for the detected format.
//
// Includes convenience functions for writing ReplayGain and AcoustID
// results from meedya-fingerprint, closing the analysis→write loop.

use std::collections::HashMap;
use std::path::Path;

use lofty::config::WriteOptions;
use lofty::file::{FileType, TaggedFile};
use lofty::prelude::*;
use lofty::probe::Probe;
use lofty::tag::{Accessor, ItemKey, ItemValue, Tag, TagItem, TagType};
use mp4ameta::{Data, Fourcc, FreeformIdent};

use crate::audio_check;
use crate::common_tags::CommonTag;
use crate::error::MetadataError;
use crate::id3v2_language_frames::{read_tlan_frames, TlanFrames};
use crate::migration::{edit_once, edit_tags};
use crate::names::ITUNES_NAMESPACE;
use crate::platform::PlatformItem;
use crate::safe_save::{follow_alias, io_error, save, SaveError, StepError, Target};
use crate::save_settings::{with_retries, PendingRetry, SaveFailure, SaveSettings};
use crate::tag_registry::{TagRegistry, TagScope};
use crate::writer::{write_entry, Entry, StandardAtoms};

/// A map of common tags to their values (supports multi-value fields).
pub type TagMap = HashMap<CommonTag, Vec<String>>;

// ============================================================
// Reading
// ============================================================

/// Read all recognised tags from a media file.
///
/// Auto-detects the file format and reads whichever tag type is present
/// (ID3v2, Vorbis Comment, MP4 ilst, APE, etc.). Returns a `TagMap`
/// mapping `CommonTag` variants to their string values.
pub fn read_tags(path: &Path) -> Result<TagMap, MetadataError> {
    if !path.exists() {
        return Err(MetadataError::FileNotFound(path.display().to_string()));
    }

    let mut tagged_file = Probe::open(path)?.read()?;

    // Several `TLAN` frames: every language they list (see
    // `recover_languages_after_reading`). Reading never fails over them.
    if let Err(e) = recover_languages_after_reading(&mut tagged_file, path) {
        log::warn!(
            "{}: reporting the last TLAN frame's languages only: {e}",
            path.display()
        );
    }

    let mut result = TagMap::new();

    // Try primary tag first, fall back to any available tag
    let tag = tagged_file
        .primary_tag()
        .or_else(|| tagged_file.first_tag());

    let Some(tag) = tag else {
        return Ok(result);
    };

    // Extract standard accessor fields
    if let Some(v) = tag.title() {
        result
            .entry(CommonTag::Title)
            .or_default()
            .push(v.to_string());
    }
    if let Some(v) = tag.artist() {
        result
            .entry(CommonTag::Artist)
            .or_default()
            .push(v.to_string());
    }
    if let Some(v) = tag.album() {
        result
            .entry(CommonTag::Album)
            .or_default()
            .push(v.to_string());
    }
    if let Some(v) = tag.genre() {
        result
            .entry(CommonTag::Genre)
            .or_default()
            .push(v.to_string());
    }
    if let Some(v) = tag.comment() {
        result
            .entry(CommonTag::Comment)
            .or_default()
            .push(v.to_string());
    }
    if let Some(v) = tag.year() {
        result
            .entry(CommonTag::Year)
            .or_default()
            .push(v.to_string());
    }
    if let Some(v) = tag.track() {
        result
            .entry(CommonTag::TrackNumber)
            .or_default()
            .push(v.to_string());
    }
    if let Some(v) = tag.disk() {
        result
            .entry(CommonTag::DiscNumber)
            .or_default()
            .push(v.to_string());
    }

    // Extract by ItemKey for fields not covered by accessors
    let key_mappings: &[(ItemKey, CommonTag)] = &[
        (ItemKey::AlbumArtist, CommonTag::AlbumArtist),
        (ItemKey::Composer, CommonTag::Composer),
        (ItemKey::CopyrightMessage, CommonTag::Copyright),
        (ItemKey::Label, CommonTag::Label),
        (ItemKey::Isrc, CommonTag::Isrc),
        (ItemKey::Barcode, CommonTag::Upc),
        (ItemKey::EncoderSoftware, CommonTag::Encoder),
        (ItemKey::TrackTotal, CommonTag::TotalTracks),
        (ItemKey::DiscTotal, CommonTag::TotalDiscs),
        (ItemKey::Lyrics, CommonTag::Lyrics),
        (
            ItemKey::MusicBrainzRecordingId,
            CommonTag::MusicBrainzRecordingId,
        ),
        (
            ItemKey::MusicBrainzReleaseId,
            CommonTag::MusicBrainzReleaseId,
        ),
        (
            ItemKey::MusicBrainzReleaseGroupId,
            CommonTag::MusicBrainzReleaseGroupId,
        ),
        (ItemKey::MusicBrainzWorkId, CommonTag::MusicBrainzWorkId),
        (ItemKey::TrackSubtitle, CommonTag::Subtitle),
        (ItemKey::Language, CommonTag::Language),
        // NOTE (#65): lofty's ID3v2 key map lists "TEXT" => Writer BEFORE
        // "TEXT" => Lyricist (lofty 0.22.4, verified), so an MP3 TEXT frame
        // may surface via ItemKey::Writer instead of ItemKey::Lyricist and
        // be missed by this pairing — a known upstream quirk, accepted.
        // Deliberately NOT mapping Writer -> Lyricist here: Vorbis WRITER
        // is a distinct field and mapping it in would mis-read that tag.
        (ItemKey::Lyricist, CommonTag::Lyricist),
        (ItemKey::Conductor, CommonTag::Conductor),
        (ItemKey::Remixer, CommonTag::Remixer),
        (ItemKey::Arranger, CommonTag::Arranger),
        (ItemKey::Producer, CommonTag::Producer),
        (ItemKey::Engineer, CommonTag::Engineer),
        (ItemKey::MixEngineer, CommonTag::Mixer),
    ];

    for (key, common_tag) in key_mappings {
        for item in tag.get_items(key) {
            if let ItemValue::Text(text) = item.value() {
                result.entry(*common_tag).or_default().push(text.clone());
            }
        }
    }

    // ReplayGain: lofty gives the four gain/peak fields their own keys.
    let rg_keys: &[(ItemKey, CommonTag)] = &[
        (ItemKey::ReplayGainTrackGain, CommonTag::ReplayGainTrackGain),
        (ItemKey::ReplayGainTrackPeak, CommonTag::ReplayGainTrackPeak),
        (ItemKey::ReplayGainAlbumGain, CommonTag::ReplayGainAlbumGain),
        (ItemKey::ReplayGainAlbumPeak, CommonTag::ReplayGainAlbumPeak),
    ];
    for (key, common_tag) in rg_keys {
        for item in tag.get_items(key) {
            if let ItemValue::Text(text) = item.value() {
                result.entry(*common_tag).or_default().push(text.clone());
            }
        }
    }

    // Free-text fields, whose key depends on the tag type.
    for common_tag in [
        CommonTag::ReplayGainReferenceLoudness,
        CommonTag::AcoustId,
        CommonTag::AcoustIdFingerprint,
        CommonTag::Iswc,
    ] {
        let mp4 = format!("----:{ITUNES_NAMESPACE}:{}", common_tag.itunes_atom_name());
        let names = [
            mp4.as_str(),
            common_tag.vorbis_comment_name(),
            common_tag.id3v2_frame().trim_start_matches("TXXX:"),
        ];
        for (i, name) in names.iter().enumerate() {
            if names[..i].contains(name) {
                continue;
            }
            for item in tag.get_items(&ItemKey::Unknown(name.to_string())) {
                if let ItemValue::Text(text) = item.value() {
                    result.entry(common_tag).or_default().push(text.clone());
                }
            }
        }
    }

    // An MP4 file holds these as freeform atoms, and a language atom can hold
    // several values (one `data` atom each), of which lofty's format-neutral
    // view keeps only the first: read them straight from the MP4 tag, so every
    // value comes back.
    if tagged_file.file_type() == FileType::Mp4 {
        if let Ok(mp4) = mp4ameta::Tag::read_from_path(path) {
            // Files written before D-046 may hold the value in a plain
            // freeform atom spelled COMPOSER or GENRE. Pick it up, whatever
            // the capitals, but only where the standard atom gave nothing.
            for common_tag in [CommonTag::Composer, CommonTag::Genre] {
                if result.contains_key(&common_tag) {
                    continue;
                }
                let listed = common_tag.itunes_atom_name();
                let values: Vec<String> = mp4
                    .strings()
                    .filter(|(ident, _)| {
                        matches!(ident, mp4ameta::DataIdent::Freeform { mean, name }
                            if mean.as_ref() == ITUNES_NAMESPACE
                                && name.eq_ignore_ascii_case(listed))
                    })
                    .map(|(_, v)| v.to_owned())
                    .collect();
                if !values.is_empty() {
                    result.insert(common_tag, values);
                }
            }
            for common_tag in MP4_FREEFORM_FIELDS {
                result.remove(common_tag);
                let ident =
                    FreeformIdent::new_static(ITUNES_NAMESPACE, common_tag.itunes_atom_name());
                let values: Vec<String> = mp4.strings_of(&ident).map(str::to_owned).collect();
                if !values.is_empty() {
                    result.insert(*common_tag, values);
                }
            }
        }
    }

    Ok(result)
}

/// The fields an MP4 file keeps as `com.apple.iTunes` freeform atoms that
/// `lofty`'s format-neutral view does not read whole (a language atom may hold
/// several values) or has no atom for.
const MP4_FREEFORM_FIELDS: &[CommonTag] = &[
    CommonTag::Language,
    CommonTag::Subtitle,
    CommonTag::Iswc,
    CommonTag::MusicBrainzReleaseGroupId,
    CommonTag::MusicBrainzWorkId,
    CommonTag::Lyricist,
    CommonTag::Conductor,
    CommonTag::Remixer,
    CommonTag::Arranger,
    CommonTag::Producer,
    CommonTag::Engineer,
    CommonTag::Mixer,
];

// ============================================================
// Writing
// ============================================================

/// Write a set of common tags to a media file.
///
/// Auto-detects the file format. Uses the file's existing primary tag type,
/// or creates an appropriate new one. Existing values for the given tags
/// are overwritten; other tags are preserved.
///
/// `CommonTag::Language` is not a plain pass-through (policy MWBM-MEDIA-LANG,
/// TRACK-070). Three rules apply to it:
///
/// - **Several `Language` entries in one call are all written**, in order,
///   as does one entry `"eng\0fra"`. ID3v2 gets each language's ISO 639-2
///   terminology code (`und` where there is none) in one frame; MP4 gets one
///   `data` item per language in one atom; other formats get each canonical
///   BCP 47 tag.
/// - **An unchanged value is left alone**: when the call's languages are
///   exactly what the tag being written already holds, the field is not
///   touched. A value `read_tags` found in ANOTHER tag of the file (a WAV
///   with only a RIFF INFO list, an MP3 with only an APE tag) and the caller
///   carried back is skipped if this crate does not recognise it.
/// - **A changed value this crate does not recognise refuses the WHOLE
///   call** with [`MetadataError::UnrecognisedLanguage`], before anything is
///   saved, so no other tag in the call is written either.
///
/// All the given tags go into one save. MP4 files are written with `mp4ameta`, never re-saved through `lofty`, so
/// no other value is lost, merged or re-typed; an empty value is skipped, and
/// old tag names are handled by [`edit_tags`]. Every format is saved to
/// a temporary copy that replaces the file only once it reads back.
pub fn write_tags(path: &Path, tags: &[(CommonTag, String)]) -> Result<(), MetadataError> {
    write_tags_once(path, &SaveSettings::default(), tags)
}

/// [`write_tags`] with the app's folders, record store and retry limits, as
/// [`crate::edit_tags_with`]. A file that is missing or cannot be read as
/// media is a final failure.
pub fn write_tags_with(
    path: &Path,
    tags: &[(CommonTag, String)],
    settings: &SaveSettings<'_>,
    previous: Option<&PendingRetry>,
) -> Result<(), SaveFailure> {
    with_retries(path, settings, previous, || {
        write_tags_once(path, settings, tags).map_err(|e| match e {
            MetadataError::Save(error) => error,
            MetadataError::IoError(e) => io_error(path, "read the file", e),
            MetadataError::FileNotFound(_) => {
                let missing = std::io::ErrorKind::NotFound.into();
                io_error(path, "find the file", missing)
            }
            MetadataError::LoftyError(e) => match e.kind() {
                lofty::error::ErrorKind::Io(io) => {
                    let io = std::io::Error::new(io.kind(), io.to_string());
                    io_error(path, "read the file", io)
                }
                _ => SaveError::Write {
                    path: path.into(),
                    reason: e.to_string(),
                },
            },
            other => SaveError::Write {
                path: path.into(),
                reason: other.to_string(),
            },
        })
    })
}

fn write_tags_once(
    path: &Path,
    settings: &SaveSettings<'_>,
    tags: &[(CommonTag, String)],
) -> Result<(), MetadataError> {
    if !path.exists() {
        return Err(MetadataError::FileNotFound(path.display().to_string()));
    }
    // A macOS alias is followed to its file (SFW-G-03).
    let followed = follow_alias(path.to_path_buf(), path)?;
    let path = followed.as_path();

    // Every `Language` entry in the call, in order: they are written
    // together, once (see the language rules in `write_tags`).
    let language_entries: Vec<&str> = tags
        .iter()
        .filter(|(common_tag, _)| *common_tag == CommonTag::Language)
        .map(|(_, value)| value.as_str())
        .collect();

    if is_mp4(path)? {
        // Nothing is changed in the file if a language is refused.
        let replacement = if language_entries.is_empty() {
            None
        } else {
            let current = mp4_languages(path)?;
            decide_languages(&language_entries, TagType::Mp4Ilst, &current, &current)?
        };
        let change = |tag: &mut mp4ameta::Tag| {
            for (common_tag, value) in tags {
                if *common_tag != CommonTag::Language {
                    // Only a language can be refused, and those are handled
                    // above, before anything is changed.
                    let _ = set_common_tag(tag, *common_tag, value);
                }
            }
            if let Some(values) = &replacement {
                set_mp4_languages(tag, values);
            }
        };
        edit_once(path, settings, change)?;
        return Ok(());
    }

    let target = Target::open(path, settings)?;
    let mut tagged_file = Probe::open(path)?.read()?;
    // Before anything reads the languages: a file with several `TLAN` frames
    // gets every language back (or the write is refused, the file untouched).
    recover_languages_after_reading(&mut tagged_file, path)?;
    let as_read = read_source(&tagged_file)
        .map(languages_in)
        .unwrap_or_default();

    let tag_type = tagged_file
        .primary_tag()
        .map(Tag::tag_type)
        .unwrap_or_else(|| tagged_file.primary_tag_type());

    // The languages of the tag the write goes INTO: none when the file does
    // not have that tag yet, whatever another tag holds.
    let current = tagged_file
        .tag(tag_type)
        .map(languages_in)
        .unwrap_or_default();

    // Nothing is changed in the file if a language is refused.
    let replacement = if language_entries.is_empty() {
        None
    } else {
        decide_languages(&language_entries, tag_type, &current, &as_read)?
    };

    // Ensure the tag exists before borrowing mutably
    if tagged_file.tag(tag_type).is_none() {
        tagged_file.insert_tag(Tag::new(tag_type));
    }

    let tag = tagged_file.tag_mut(tag_type).unwrap();

    let before: Vec<TagItem> = tag.items().cloned().collect();
    // The same writes on an empty tag show which fields are being written,
    // including any whose value does not change.
    let mut named = Tag::new(tag_type);
    for (common_tag, value) in tags {
        if *common_tag != CommonTag::Language {
            write_common_tag_to_lofty(tag, *common_tag, value)?;
            write_common_tag_to_lofty(&mut named, *common_tag, value)?;
        }
    }
    if let Some(values) = &replacement {
        put_languages(tag, values.clone());
    }
    let mut intended = intended_items(tag, &before, &named);
    // The language is confirmed from the values, not the items: an ID3v2 tag
    // is saved with one frame holding every language, and read back as one
    // item per language.
    intended.retain(|item| *item.key() != ItemKey::Language);
    if let Some(values) = &replacement {
        if tag_type == TagType::Ape {
            intended.push(TagItem::new(
                ItemKey::Language,
                ItemValue::Text(values.join("\0")),
            ));
        } else {
            for value in values {
                intended.push(TagItem::new(
                    ItemKey::Language,
                    ItemValue::Text(value.clone()),
                ));
            }
        }
    }

    gather_languages_before_saving(&mut tagged_file);
    save_lofty_safely(&target, settings, &tagged_file, tag_type, &intended)
}

/// A check of the changed copy: `Ok`, or why it must not replace the file.
pub type Confirm = dyn Fn(&Path) -> Result<(), String>;

/// Why a change or a check of [`save_with_typed_change`] failed.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum ChangeError {
    /// Reading or writing failed. Kept as it is, so that the save can tell a
    /// failure worth trying again (a drive that dropped, a full disk) from one
    /// that is not (D-016).
    #[error("reading or writing failed: {0}")]
    Io(#[source] std::io::Error),
    /// The change could not be made, or the check said no.
    #[error("{0}")]
    Failed(String),
}

impl From<std::io::Error> for ChangeError {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error)
    }
}

/// A [`Confirm`] that keeps the kind of an input or output error.
pub type TypedConfirm = dyn Fn(&Path) -> Result<(), ChangeError>;

/// Save a change to any file the tag library can write, through the one safe
/// route: the change is made on a copy, the copy is checked, and only then does
/// it replace the file (SAFE-FILE-WRITING rule A). For callers that use a tag
/// library of their own.
///
/// `change` writes the new tags into the copy it is given; `confirm` checks
/// the copy (it may be `None`). The audio of the copy must be the same as the
/// original's, whatever else `confirm` says, and a panic inside either closure
/// (some damaged files make tag libraries panic) refuses the save with the
/// file untouched. The file is read-checked before anything is copied: a file
/// whose audio cannot be verified is not saved.
///
/// Every error from a closure is taken as permanent. Use
/// [`save_with_typed_change`] to have input and output errors tried again.
pub fn save_with_change(
    path: &Path,
    settings: &SaveSettings<'_>,
    previous: Option<&PendingRetry>,
    change: &mut dyn FnMut(&Path) -> Result<(), String>,
    confirm: Option<&Confirm>,
) -> Result<(), SaveFailure> {
    let checked = |output: &Path| match confirm {
        Some(confirm) => confirm(output).map_err(ChangeError::Failed),
        None => Ok(()),
    };
    typed_save(
        path,
        settings,
        previous,
        &mut |output| change(output).map_err(ChangeError::Failed),
        &checked,
        &mut |_| {},
    )
}

/// [`save_with_change`] for closures that report input and output errors as
/// such ([`ChangeError::Io`]): they are classified, tried again and remembered
/// like the save's own (D-016).
///
/// `unverifiable` is called when the file is refused because its media data
/// cannot be verified, before anything is copied. It is given the file the
/// save works on (links and macOS aliases followed, D-047), while the save
/// still holds it, so that the caller can say what is wrong with that file.
/// It must only read. A panic in it is ignored: the file is still refused for
/// the same reason.
///
/// # Errors
///
/// A [`SaveFailure`], as [`save_with_change`].
pub fn save_with_typed_change(
    path: &Path,
    settings: &SaveSettings<'_>,
    previous: Option<&PendingRetry>,
    change: &mut dyn FnMut(&Path) -> Result<(), ChangeError>,
    confirm: Option<&TypedConfirm>,
    unverifiable: &mut dyn FnMut(&Path),
) -> Result<(), SaveFailure> {
    let checked = |output: &Path| match confirm {
        Some(confirm) => confirm(output),
        None => Ok(()),
    };
    typed_save(path, settings, previous, change, &checked, unverifiable)
}

/// Runs a caller's closure; a panic in it becomes a failure.
fn guarded_closure(work: impl FnOnce() -> Result<(), ChangeError>) -> Result<(), ChangeError> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(work)).unwrap_or_else(|_| {
        Err(ChangeError::Failed(
            "the file is damaged in a way the tag library cannot handle".into(),
        ))
    })
}

fn typed_save(
    path: &Path,
    settings: &SaveSettings<'_>,
    previous: Option<&PendingRetry>,
    change: &mut dyn FnMut(&Path) -> Result<(), ChangeError>,
    confirm: &dyn Fn(&Path) -> Result<(), ChangeError>,
    unverifiable: &mut dyn FnMut(&Path),
) -> Result<(), SaveFailure> {
    with_retries(path, settings, previous, || {
        let target = Target::open(path, settings)?;
        let before = audio_check::read(target.path()).map_err(|reason| {
            // A panic here must not replace the refusal below.
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                unverifiable(target.path())
            }));
            target.refusal(&format!(
                "its audio data cannot be verified, so it was not saved: {reason}"
            ))
        })?;
        save(
            &target,
            settings,
            |output| {
                guarded_closure(|| change(output)).map_err(|e| match e {
                    ChangeError::Io(e) => StepError::Io(e),
                    ChangeError::Failed(reason) => StepError::Other(reason),
                })
            },
            |output| {
                guarded_closure(|| confirm(output)).map_err(|e| match e {
                    ChangeError::Io(e) => StepError::Io(e),
                    ChangeError::Failed(reason) => StepError::Refused(reason),
                })?;
                let after = audio_check::read(output).map_err(|reason| {
                    StepError::Refused(format!("the audio data cannot be verified: {reason}"))
                })?;
                match before.same(&after) {
                    true => Ok(()),
                    false => Err(StepError::Refused("the audio data changed".into())),
                }
            },
        )
    })
}

/// Save a tag file the caller has edited (read with this crate's `lofty`)
/// through the safe route (see [`save_with_change`]). The tags of every type
/// in the file are written; the copy is read back before it replaces the file.
pub fn save_tagged_file(
    path: &Path,
    tagged: &lofty::file::TaggedFile,
    settings: &SaveSettings<'_>,
    previous: Option<&PendingRetry>,
) -> Result<(), SaveFailure> {
    save_with_change(
        path,
        settings,
        previous,
        &mut |output| {
            tagged
                .save_to_path(output, WriteOptions::default())
                .map_err(|e| e.to_string())
        },
        Some(&|output| {
            Probe::open(output)
                .and_then(|probe| probe.guess_file_type()?.read())
                .map(|_| ())
                .map_err(|e| format!("the saved file cannot be read: {e}"))
        }),
    )
}

/// Write ReplayGain analysis results to a media file.
///
/// Writes track-level gain and peak. Optionally writes album-level values
/// and reference loudness if `album_result` is provided.
pub fn write_replaygain_tags(
    path: &Path,
    result: &meedya_fingerprint::ReplayGainResult,
    album_result: Option<&meedya_fingerprint::AlbumGainResult>,
) -> Result<(), MetadataError> {
    let mut tags = vec![
        (CommonTag::ReplayGainTrackGain, result.gain_string()),
        (CommonTag::ReplayGainTrackPeak, result.peak_string()),
        (
            CommonTag::ReplayGainReferenceLoudness,
            format!("{:.1} LUFS", result.reference_level),
        ),
    ];

    if let Some(album) = album_result {
        tags.push((CommonTag::ReplayGainAlbumGain, album.gain_string()));
        tags.push((CommonTag::ReplayGainAlbumPeak, album.peak_string()));
    }

    write_tags(path, &tags)
}

/// Write AcoustID fingerprint results to a media file.
///
/// Writes the AcoustID UUID and optionally the first MusicBrainz recording ID.
pub fn write_acoustid_tags(
    path: &Path,
    result: &meedya_fingerprint::AcoustIdResult,
) -> Result<(), MetadataError> {
    let mut tags = vec![(CommonTag::AcoustId, result.acoustid.clone())];

    if let Some(mb_id) = result.recording_ids.first() {
        tags.push((CommonTag::MusicBrainzRecordingId, mb_id.clone()));
    }

    write_tags(path, &tags)
}

/// Write one platform's tags, driven by a TagRegistry, to a file.
///
/// `item` is what the platform returned (see [`PlatformItem`]). Iterates its
/// tag definitions in the given scope (an iTunes Store item has only track
/// scope), extracts values using each definition's paths, and writes the
/// converted values to the file's freeform atoms. Entries with
/// `auto_write = false` are skipped.
///
/// The freeform names are meant for MP4 files, which are written with
/// `mp4ameta` as [`write_tags`] describes; only there are an entry's standard
/// atoms and former-ID list written. No naming has been agreed for other
/// formats: they get what they got before.
///
/// A standard atom already set is kept; [`write_registry_tags_with`] can
/// replace it.
///
/// Returns the number of entries that had a value.
pub fn write_registry_tags(
    path: &Path,
    registry: &TagRegistry,
    item: &PlatformItem<'_>,
    scope: TagScope,
) -> Result<usize, MetadataError> {
    write_registry_tags_with(path, registry, item, scope, StandardAtoms::Keep)
}

/// [`write_registry_tags`], saying what happens to standard atoms already set.
pub fn write_registry_tags_with(
    path: &Path,
    registry: &TagRegistry,
    item: &PlatformItem<'_>,
    scope: TagScope,
    standard: StandardAtoms,
) -> Result<usize, MetadataError> {
    if !path.exists() {
        return Err(MetadataError::FileNotFound(path.display().to_string()));
    }
    let followed = follow_alias(path.to_path_buf(), path)?;
    let path = followed.as_path();

    let defs = item.definitions(
        scope,
        &registry.album_tags,
        &registry.track_tags,
        &registry.itunes_tags,
    );
    let values: Vec<_> = match (defs, item.json(scope)) {
        (Some(defs), Some(json)) => defs
            .iter()
            .filter(|d| d.auto_write)
            .filter_map(|d| d.value_from(json).map(|v| (d, v)))
            .collect(),
        _ => Vec::new(),
    };
    let count = values.len();
    if count == 0 {
        return Ok(0);
    }

    if is_mp4(path)? {
        edit_tags(path, |tag| {
            for (def, value) in values {
                let atoms: Vec<(&str, &str)> = def
                    .atoms
                    .iter()
                    .map(|a| (a.namespace.as_str(), a.name.as_str()))
                    .collect();
                let entry = Entry {
                    atoms: &atoms,
                    former_list: def
                        .former_list
                        .as_ref()
                        .map(|a| (a.namespace.as_str(), a.name.as_str())),
                    standard: def.fills_standard.iter().chain(&def.writes_standard),
                };
                write_entry(tag, entry, value, standard);
            }
        })?;
        return Ok(count);
    }

    let settings = SaveSettings::default();
    let target = Target::open(path, &settings)?;
    let mut tagged_file = Probe::open(path)?.read()?;
    recover_languages_after_reading(&mut tagged_file, path)?;

    let tag_type = tagged_file
        .primary_tag()
        .map(Tag::tag_type)
        .unwrap_or_else(|| tagged_file.primary_tag_type());

    if tagged_file.tag(tag_type).is_none() {
        tagged_file.insert_tag(Tag::new(tag_type));
    }

    let tag = tagged_file.tag_mut(tag_type).unwrap();

    let before: Vec<TagItem> = tag.items().cloned().collect();
    let mut named = Tag::new(tag_type);
    for (def, value) in values {
        for atom in &def.atoms {
            // Write as a custom/freeform item with the full namespace
            let key = ItemKey::Unknown(format!("{}:{}", atom.namespace, atom.name));
            let item = TagItem::new(key, ItemValue::Text(value.clone()));
            tag.insert(item.clone());
            named.insert(item);
        }
    }
    let intended = intended_items(tag, &before, &named);

    gather_languages_before_saving(&mut tagged_file);
    save_lofty_safely(&target, &settings, &tagged_file, tag_type, &intended)?;
    Ok(count)
}

// ============================================================
// Internal helpers
// ============================================================

/// Whether the file's content (not its name) says it is MP4.
fn is_mp4(path: &Path) -> Result<bool, MetadataError> {
    Ok(Probe::open(path)?.guess_file_type()?.file_type() == Some(FileType::Mp4))
}

/// What a save must have put in the file: the items of the tag as changed
/// that are new, or belong to a field being written. A field the format
/// refuses is not in the tag, so it is not expected (it was never saved).
fn intended_items(changed: &Tag, before: &[TagItem], named: &Tag) -> Vec<TagItem> {
    changed
        .items()
        .filter(|item| !before.contains(item) || named.items().any(|n| n.key() == item.key()))
        .cloned()
        .collect()
}

/// Save a non-MP4 file and check that what was meant to be written is there.
fn save_lofty_safely(
    target: &Target,
    settings: &SaveSettings<'_>,
    file: &lofty::file::TaggedFile,
    tag_type: TagType,
    intended: &[TagItem],
) -> Result<(), MetadataError> {
    // The audio must be shown unchanged afterwards, so it must be readable now.
    let before = audio_check::read(target.path()).map_err(|reason| {
        target.refusal(&format!(
            "its audio data cannot be verified, so it was not saved: {reason}"
        ))
    })?;
    save(
        target,
        settings,
        |output| {
            file.save_to_path(output, WriteOptions::default())
                .map_err(|e| StepError::Other(e.to_string()))
        },
        |output| {
            confirm_written(output, tag_type, intended)?;
            let after = audio_check::read(output).map_err(|reason| {
                StepError::Refused(format!("the audio data cannot be verified: {reason}"))
            })?;
            match before.same(&after) {
                true => Ok(()),
                false => Err(StepError::Refused("the audio data changed".into())),
            }
        },
    )?;
    Ok(())
}

fn confirm_written(path: &Path, tag_type: TagType, intended: &[TagItem]) -> Result<(), StepError> {
    let saved = Probe::open(path)
        .and_then(|probe| probe.guess_file_type()?.read())
        .map_err(|e| StepError::Refused(format!("the saved file cannot be read: {e}")))?;
    let tag = saved.tag(tag_type);
    // Two `ItemKey`s can name one field: ID3 writes the encoder as TSSE and
    // reads it back under another key.
    let field = |key: &ItemKey| key.map_key(tag_type, true).map(str::to_owned);
    for item in intended {
        let present = tag.is_some_and(|tag| {
            tag.items().any(|found| {
                let same_field = found.key() == item.key()
                    || field(item.key()).is_some_and(|f| field(found.key()) == Some(f));
                (same_field && same_value(item, found)) || in_ape_disc(tag_type, item, found)
            })
        });
        if !present {
            return Err(StepError::Refused(format!(
                "{:?} is not in the saved file as written",
                item.key()
            )));
        }
    }
    Ok(())
}

/// `lofty` writes the disc number and total of an APE tag (WavPack) as one
/// `Disk` item, `number/total`, which it does not read back as either field.
fn in_ape_disc(tag_type: TagType, written: &TagItem, found: &TagItem) -> bool {
    let ItemValue::Text(pair) = found.value() else {
        return false;
    };
    let half = match written.key() {
        ItemKey::DiscNumber => 0,
        ItemKey::DiscTotal => 1,
        _ => return false,
    };
    tag_type == TagType::Ape
        && *found.key() == ItemKey::Unknown("Disk".into())
        && written.value().text() == pair.split('/').nth(half)
}

/// Whether a value read back is the one written. A format may hold a number
/// as a number, and ID3 reads a genre written as a number back as its name.
fn same_value(written: &TagItem, found: &TagItem) -> bool {
    if written.value() == found.value() {
        return true;
    }
    let (ItemValue::Text(a), ItemValue::Text(b)) = (written.value(), found.value()) else {
        return false;
    };
    let genre_code = *written.key() == ItemKey::Genre
        && !a.is_empty()
        && a.chars().all(|c| c.is_ascii_digit())
        && !b.is_empty();
    genre_code || matches!((a.parse::<u64>(), b.parse::<u64>()), (Ok(x), Ok(y)) if x == y)
}

/// Remove a plain freeform atom for `common_tag` that is spelled differently
/// from the listed name only in capitals (older builds wrote `COMPOSER` and
/// `GENRE`; the list says `Composer` and `Genre`, D-046). Called only when a
/// new value is being saved, so the value is moved to the listed spelling and
/// is never lost; the listed spelling itself is left alone.
fn drop_old_spelling(tag: &mut mp4ameta::Tag, common_tag: CommonTag) {
    let listed = common_tag.itunes_atom_name();
    let old: Vec<mp4ameta::DataIdent> = tag
        .strings()
        .filter_map(|(ident, _)| match ident {
            mp4ameta::DataIdent::Freeform { mean, name }
                if mean.as_ref() == ITUNES_NAMESPACE
                    && name.as_ref() != listed
                    && name.eq_ignore_ascii_case(listed) =>
            {
                Some(ident.clone())
            }
            _ => None,
        })
        .collect();
    for ident in old {
        let _ = tag.take_data_of(&ident).count();
    }
}

/// Set a [`CommonTag`] on an MP4 tag, under the same atoms `lofty` used for
/// each, for use inside [`edit_tags`]. An empty value, or one the atom cannot
/// hold, is skipped. A `Language` value that is not a recognised language is
/// refused with [`MetadataError::UnrecognisedLanguage`] and nothing is changed
/// (policy MWBM-MEDIA-LANG: a language is never guessed). Nothing else is
/// refused.
pub fn set_common_tag(
    tag: &mut mp4ameta::Tag,
    common_tag: CommonTag,
    value: &str,
) -> Result<(), MetadataError> {
    if value.is_empty() {
        return Ok(());
    }
    let number = || value.parse::<u16>().ok();
    match common_tag {
        CommonTag::Title => tag.set_title(value),
        CommonTag::Artist => tag.set_artist(value),
        CommonTag::AlbumArtist => tag.set_album_artist(value),
        CommonTag::Album => tag.set_album(value),
        CommonTag::Genre => {
            drop_old_spelling(tag, common_tag);
            tag.set_genre(value)
        }
        CommonTag::Composer => {
            drop_old_spelling(tag, common_tag);
            tag.set_composer(value)
        }
        CommonTag::Comment => tag.set_comment(value),
        CommonTag::Copyright => tag.set_copyright(value),
        CommonTag::Encoder => tag.set_encoder(value),
        CommonTag::Lyrics => tag.set_lyrics(value),
        CommonTag::Description => tag.set_description(value),
        CommonTag::ReleaseDate => tag.set_year(value),
        CommonTag::Year => {
            if value.parse::<u32>().is_ok() {
                // Keep the month and day of a full date.
                let rest = tag.year().and_then(|y| y.get(4..)).unwrap_or_default();
                let year = format!("{value}{rest}");
                tag.set_year(year);
            }
        }
        CommonTag::TrackNumber => {
            if let Some(n) = number() {
                tag.set_track_number(n);
            }
        }
        CommonTag::TotalTracks => {
            if let Some(n) = number() {
                tag.set_total_tracks(n);
            }
        }
        CommonTag::DiscNumber => {
            if let Some(n) = number() {
                tag.set_disc_number(n);
            }
        }
        CommonTag::TotalDiscs => {
            if let Some(n) = number() {
                tag.set_total_discs(n);
            }
        }
        CommonTag::Compilation => {
            let flag = match value.to_ascii_lowercase().as_str() {
                "1" | "true" | "yes" => 1,
                "0" | "false" | "no" => 0,
                _ => return Ok(()),
            };
            tag.set_data(Fourcc(*b"cpil"), Data::BeSigned(vec![flag]));
        }
        // `write_tags` writes a language itself, after the language rules
        // have read it (every value in one atom); given alone here, it is
        // one value.
        CommonTag::Language => {
            let values = language_values_to_write(&[value], TagType::Mp4Ilst)?;
            set_mp4_languages(tag, &values);
        }
        // The rest are freeform atoms. A UPC goes in BARCODE.
        CommonTag::Upc
        | CommonTag::Barcode
        | CommonTag::Isrc
        | CommonTag::Label
        | CommonTag::CatalogNumber
        | CommonTag::OriginalDate
        | CommonTag::MusicBrainzRecordingId
        | CommonTag::MusicBrainzReleaseId
        | CommonTag::AcoustId
        | CommonTag::AcoustIdFingerprint
        | CommonTag::ReplayGainTrackGain
        | CommonTag::ReplayGainTrackPeak
        | CommonTag::ReplayGainAlbumGain
        | CommonTag::ReplayGainAlbumPeak
        | CommonTag::ReplayGainReferenceLoudness
        | CommonTag::MusicBrainzReleaseGroupId
        | CommonTag::MusicBrainzWorkId
        | CommonTag::Iswc
        | CommonTag::Subtitle
        | CommonTag::Lyricist
        | CommonTag::Conductor
        | CommonTag::Remixer
        | CommonTag::Arranger
        | CommonTag::Producer
        | CommonTag::Engineer
        | CommonTag::Mixer => {
            let name = match common_tag {
                CommonTag::Upc => CommonTag::Barcode.itunes_atom_name(),
                other => other.itunes_atom_name(),
            };
            tag.set_data(
                FreeformIdent::new_static(ITUNES_NAMESPACE, name),
                Data::Utf8(value.to_owned()),
            );
        }
    }
    Ok(())
}

/// Write a single CommonTag value to a lofty Tag, using the appropriate
/// ItemKey for the tag type.
fn write_common_tag_to_lofty(
    tag: &mut Tag,
    common_tag: CommonTag,
    value: &str,
) -> Result<(), MetadataError> {
    match common_tag {
        // Standard accessor fields
        CommonTag::Title => tag.set_title(value.to_string()),
        CommonTag::Artist => tag.set_artist(value.to_string()),
        CommonTag::Album => tag.set_album(value.to_string()),
        CommonTag::Genre => tag.set_genre(value.to_string()),
        CommonTag::Comment => tag.set_comment(value.to_string()),
        CommonTag::Year => {
            if let Ok(y) = value.parse::<u32>() {
                tag.set_year(y);
            }
        }
        CommonTag::TrackNumber => {
            if let Ok(n) = value.parse::<u32>() {
                tag.set_track(n);
            }
        }
        CommonTag::DiscNumber => {
            if let Ok(n) = value.parse::<u32>() {
                tag.set_disk(n);
            }
        }

        // ItemKey-based fields
        CommonTag::AlbumArtist => {
            tag.insert(TagItem::new(
                ItemKey::AlbumArtist,
                ItemValue::Text(value.into()),
            ));
        }
        CommonTag::Composer => {
            tag.insert(TagItem::new(
                ItemKey::Composer,
                ItemValue::Text(value.into()),
            ));
        }
        CommonTag::Copyright => {
            tag.insert(TagItem::new(
                ItemKey::CopyrightMessage,
                ItemValue::Text(value.into()),
            ));
        }
        CommonTag::Label => {
            tag.insert(TagItem::new(ItemKey::Label, ItemValue::Text(value.into())));
        }
        CommonTag::Isrc => {
            tag.insert(TagItem::new(ItemKey::Isrc, ItemValue::Text(value.into())));
        }
        CommonTag::Upc => {
            tag.insert(TagItem::new(
                ItemKey::Barcode,
                ItemValue::Text(value.into()),
            ));
        }
        CommonTag::Encoder => {
            tag.insert(TagItem::new(
                ItemKey::EncoderSoftware,
                ItemValue::Text(value.into()),
            ));
        }
        CommonTag::TotalTracks => {
            tag.insert(TagItem::new(
                ItemKey::TrackTotal,
                ItemValue::Text(value.into()),
            ));
        }
        CommonTag::TotalDiscs => {
            tag.insert(TagItem::new(
                ItemKey::DiscTotal,
                ItemValue::Text(value.into()),
            ));
        }
        CommonTag::Lyrics => {
            tag.insert(TagItem::new(ItemKey::Lyrics, ItemValue::Text(value.into())));
        }
        CommonTag::ReleaseDate => {
            tag.insert(TagItem::new(
                ItemKey::RecordingDate,
                ItemValue::Text(value.into()),
            ));
        }
        CommonTag::Compilation => {
            tag.insert(TagItem::new(
                ItemKey::FlagCompilation,
                ItemValue::Text(value.into()),
            ));
        }
        CommonTag::Description => {
            tag.insert(TagItem::new(
                ItemKey::Description,
                ItemValue::Text(value.into()),
            ));
        }
        CommonTag::MusicBrainzRecordingId => {
            tag.insert(TagItem::new(
                ItemKey::MusicBrainzRecordingId,
                ItemValue::Text(value.into()),
            ));
        }
        CommonTag::MusicBrainzReleaseId => {
            tag.insert(TagItem::new(
                ItemKey::MusicBrainzReleaseId,
                ItemValue::Text(value.into()),
            ));
        }

        // Custom/freeform fields — use Unknown key with standard field names
        CommonTag::AcoustId => {
            tag.insert_unchecked(TagItem::new(
                ItemKey::Unknown("Acoustid Id".into()),
                ItemValue::Text(value.into()),
            ));
        }
        CommonTag::AcoustIdFingerprint => {
            tag.insert_unchecked(TagItem::new(
                ItemKey::Unknown("Acoustid Fingerprint".into()),
                ItemValue::Text(value.into()),
            ));
        }
        CommonTag::ReplayGainTrackGain => {
            tag.insert(TagItem::new(
                ItemKey::ReplayGainTrackGain,
                ItemValue::Text(value.into()),
            ));
        }
        CommonTag::ReplayGainTrackPeak => {
            tag.insert(TagItem::new(
                ItemKey::ReplayGainTrackPeak,
                ItemValue::Text(value.into()),
            ));
        }
        CommonTag::ReplayGainAlbumGain => {
            tag.insert(TagItem::new(
                ItemKey::ReplayGainAlbumGain,
                ItemValue::Text(value.into()),
            ));
        }
        CommonTag::ReplayGainAlbumPeak => {
            tag.insert(TagItem::new(
                ItemKey::ReplayGainAlbumPeak,
                ItemValue::Text(value.into()),
            ));
        }
        CommonTag::ReplayGainReferenceLoudness => {
            tag.insert_unchecked(TagItem::new(
                ItemKey::Unknown("REPLAYGAIN_REFERENCE_LOUDNESS".into()),
                ItemValue::Text(value.into()),
            ));
        }
        CommonTag::CatalogNumber => {
            tag.insert(TagItem::new(
                ItemKey::CatalogNumber,
                ItemValue::Text(value.into()),
            ));
        }
        CommonTag::Barcode => {
            tag.insert(TagItem::new(
                ItemKey::Barcode,
                ItemValue::Text(value.into()),
            ));
        }
        CommonTag::OriginalDate => {
            tag.insert(TagItem::new(
                ItemKey::OriginalReleaseDate,
                ItemValue::Text(value.into()),
            ));
        }

        // --- Work / release-group identifiers (#65) ---
        CommonTag::MusicBrainzReleaseGroupId => {
            tag.insert(TagItem::new(
                ItemKey::MusicBrainzReleaseGroupId,
                ItemValue::Text(value.into()),
            ));
        }
        CommonTag::MusicBrainzWorkId => {
            tag.insert(TagItem::new(
                ItemKey::MusicBrainzWorkId,
                ItemValue::Text(value.into()),
            ));
        }
        CommonTag::Iswc => {
            // lofty has no dedicated ISWC ItemKey (verified lofty 0.22.4), so
            // this is a freeform Unknown key. It MUST use insert_unchecked:
            // Tag::insert() runs re_map(allow_unknown=false) which rejects
            // EVERY ItemKey::Unknown, silently dropping the value before it
            // even enters the Tag (lofty's own doc: insert_unchecked "is only
            // necessary if dealing with ItemKey::Unknown"). Serialises as
            // TXXX:ISWC (ID3v2) / ISWC (Vorbis). #65.
            tag.insert_unchecked(TagItem::new(
                ItemKey::Unknown("ISWC".into()),
                ItemValue::Text(value.into()),
            ));
        }

        // --- Core info (#65) ---
        CommonTag::Subtitle => {
            tag.insert(TagItem::new(
                ItemKey::TrackSubtitle,
                ItemValue::Text(value.into()),
            ));
        }
        CommonTag::Language => write_language(tag, value)?,

        // --- Contributor roles beyond Composer (#65) ---
        CommonTag::Lyricist => {
            tag.insert(TagItem::new(
                ItemKey::Lyricist,
                ItemValue::Text(value.into()),
            ));
        }
        CommonTag::Conductor => {
            tag.insert(TagItem::new(
                ItemKey::Conductor,
                ItemValue::Text(value.into()),
            ));
        }
        CommonTag::Remixer => {
            tag.insert(TagItem::new(
                ItemKey::Remixer,
                ItemValue::Text(value.into()),
            ));
        }
        CommonTag::Arranger => {
            // Role keys (Arranger/Producer/Engineer/Mixer) MUST use
            // insert_unchecked: lofty's ID3V2_MAP has no direct entry for them,
            // so Tag::insert() re_map fails and drops the item before it enters
            // the Tag. insert_unchecked pushes ItemKey::Arranger in; on ID3v2
            // save, `impl From<Tag> for Id3v2Tag` -> merge_tag's TIPL block
            // take_strings(ItemKey::Arranger) synthesises TIPL:arranger
            // (verified lofty 0.22.4 id3/v2/tag.rs). Vorbis writes ARRANGER.
            // MP4 ilst has NO arranger mapping, so M4A still drops it. #65
            // round-trip test: contributor_roles_id3v2_roundtrip.
            tag.insert_unchecked(TagItem::new(
                ItemKey::Arranger,
                ItemValue::Text(value.into()),
            ));
        }
        CommonTag::Producer => {
            // insert_unchecked — TIPL role, see the Arranger arm (#65).
            tag.insert_unchecked(TagItem::new(
                ItemKey::Producer,
                ItemValue::Text(value.into()),
            ));
        }
        CommonTag::Engineer => {
            // insert_unchecked — TIPL role, see the Arranger arm (#65).
            tag.insert_unchecked(TagItem::new(
                ItemKey::Engineer,
                ItemValue::Text(value.into()),
            ));
        }
        CommonTag::Mixer => {
            // insert_unchecked — TIPL role, see the Arranger arm (#65).
            tag.insert_unchecked(TagItem::new(
                ItemKey::MixEngineer,
                ItemValue::Text(value.into()),
            ));
        }
    }
    Ok(())
}

// ------------------------------------------------------------
// Keeping a file's languages whole through a caller's own save
// ------------------------------------------------------------
//
// A caller that reads and saves a lofty `TaggedFile` itself (as
// `meedya-lyrics`' `embed_synced` does), instead of going through
// `write_tags`, takes the same two steps every save in this module takes,
// at the same two moments:
//
//   let mut tagged_file = lofty::read_from_path(path)?;
//   tag_io::recover_languages_after_reading(&mut tagged_file, path)?; // 1
//   // … the caller's own changes, languages included …
//   tag_io::gather_languages_before_saving(&mut tagged_file);        // 2
//   tagged_file.save_to_path(path, WriteOptions::default())?;
//
// They are two steps, not one, on purpose. Until Codex's review of
// revisions 5–7 a single public helper, `keep_languages_whole_before_saving`,
// did both just before the save — and step 1 reads the languages from the
// DISK, so it put the file's old languages back over whatever the caller
// had just done: a language replaced with `deu` came back as `eng` and
// `fra`, and a language deleted on purpose came back too. Step 1 belongs
// straight after reading, before any change; step 2 never reads the disk.
// (The combined helper was on an unreleased branch; no consuming app used
// it, so it was removed rather than kept alongside.)

/// **Step 1 of 2: call straight after reading `tagged_file` from `path`,
/// before changing anything in it.** When the file holds its languages in
/// several ID3v2 language frames — one `TLAN` frame per language, as this
/// crate wrote files before revision 6 and `meedya-tags-extended`'s
/// `TagFile::save` still does (#100), or older frames lofty also reads as
/// `TLAN` — lofty has read only the last of them. This reads the frames
/// straight from the file's bytes and puts every language they list, in file
/// order, into `tagged_file`'s ID3v2 tag, one item per language: exactly
/// what lofty would have read had they been in one frame. It does nothing
/// when the file has no ID3v2 tag, or at most one language frame.
///
/// **Why "straight after reading":** it puts back what the FILE holds,
/// replacing whatever languages `tagged_file` holds at the time. Called
/// after the caller has changed the languages, it would undo that change —
/// a language replaced with another, or deleted on purpose, would come
/// back. Called first, the caller's changes are made to the whole list and
/// are kept. Then, just before saving, call
/// [`gather_languages_before_saving`] (step 2), which does not read the
/// file.
///
/// Fails, without changing `tagged_file`, when the file seems to hold
/// several language frames that cannot be read (a compressed or encrypted
/// frame, an unknown text encoding, an unsynchronised tag…), language
/// frames in a file with more than one ID3v2 tag (an MP3 file's tags one
/// after another, or several ID3 chunks of a WAV or AIFF file: lofty reads
/// and rewrites only one of them, so a language in another is never seen,
/// changed or merged), or an old
/// `TLA` frame inside an ID3v2.4 tag (a language to other programs, which
/// lofty's save would turn into an ordinary text frame): saving would lose
/// languages, so do not save. The error ([`MetadataError::WriteError`])
/// says why, in plain words. It also fails when the file cannot be read
/// ([`MetadataError::IoError`]). `read_tags` and every write in this module
/// take this step themselves.
pub fn recover_languages_after_reading(
    tagged_file: &mut TaggedFile,
    path: &Path,
) -> Result<(), MetadataError> {
    if tagged_file.tag(TagType::Id3v2).is_none() {
        return Ok(());
    }
    if let TlanFrames::Several(values) = read_tlan_frames(path, tagged_file.file_type())? {
        if let Some(tag) = tagged_file.tag_mut(TagType::Id3v2) {
            tag.remove_key(&ItemKey::Language);
            for value in values {
                tag.push(TagItem::new(ItemKey::Language, ItemValue::Text(value)));
            }
        }
    }
    Ok(())
}

/// **Step 2 of 2: call just before saving `tagged_file`** (step 1,
/// [`recover_languages_after_reading`], comes straight after reading it).
/// Gathers every language item in `tagged_file`'s ID3v2 tag (and APE tag)
/// into ONE item, the values separated by null characters, so that saving
/// writes one `TLAN` frame (one APE `Language` item) holding every
/// language, instead of one frame per language. It works only on what
/// `tagged_file` holds — it never reads the file — so whatever the caller
/// changed, languages included, is what is saved.
///
/// Why it is needed: lofty reads one `TLAN` frame holding `por\0deu\0zho`
/// (ID3v2.4's own way of listing several values) as three separate
/// language items, but saving a file turns each item into its own frame
/// (lofty 0.22.4, `id3/v2/tag.rs`, `tag_frames`). A reader keeps only the
/// LAST of several `TLAN` frames, so any save — a title change, a
/// ReplayGain write, synchronised lyrics — silently cut three languages
/// down to the last one (found by the stand-in review of revision 5 on
/// MP3, WAV and AIFF). APE has the same one-item-per-key rule (lofty's
/// `ApeTag::insert` replaces an existing item), so an APE tag is gathered
/// the same way.
///
/// It does nothing when a tag holds one language item or none, or when
/// any of its language items is not text (there is nothing it could join
/// those with, so they are left exactly as they are). What it CANNOT do:
/// see the languages of a file that already holds several `TLAN` frames.
/// lofty reads only the last of those frames, so this function sees one
/// language, and a save would then delete the others from the file. (This
/// comment used to call those languages "already lost"; they were not —
/// they were still in the file, where mutagen read them all — until the
/// save. [`recover_languages_after_reading`], step 1, reads them from the
/// file straight after reading it; found by the stand-in review of
/// revision 6.) Nor does
/// it reach `meedya-tags-extended`'s `TagFile::save`: that crate is built
/// on an older lofty (0.21), whose `TaggedFile` is a different type this
/// function cannot take, so a file saved through it still has several
/// languages split into several frames (#100; measured on a real MP3).
/// Every save in `tag_io`, and `embed_synced`, reads such a file's frames
/// back whole.
pub fn gather_languages_before_saving(tagged_file: &mut TaggedFile) {
    for tag_type in [TagType::Id3v2, TagType::Ape] {
        let Some(tag) = tagged_file.tag_mut(tag_type) else {
            continue;
        };
        let items: Vec<&TagItem> = tag.get_items(&ItemKey::Language).collect();
        if items.len() < 2 {
            continue;
        }
        let Some(values) = items
            .iter()
            .map(|item| item.value().text())
            .collect::<Option<Vec<&str>>>()
        else {
            continue;
        };
        let joined = values.join("\0");
        tag.remove_key(&ItemKey::Language);
        tag.insert(TagItem::new(ItemKey::Language, ItemValue::Text(joined)));
    }
}

/// The tag `read_tags` reads from: the file's main tag, or failing that
/// any tag it has.
fn read_source(tagged_file: &TaggedFile) -> Option<&Tag> {
    tagged_file
        .primary_tag()
        .or_else(|| tagged_file.first_tag())
}

/// Every language value `tag` holds, in order, as `read_tags` returns them.
fn languages_in(tag: &Tag) -> Vec<String> {
    tag.get_strings(&ItemKey::Language)
        .map(str::to_string)
        .collect()
}

/// Every language the MP4 file at `path` holds, in order: every text `data`
/// item of its `----:com.apple.iTunes:LANGUAGE` atom.
fn mp4_languages(path: &Path) -> Result<Vec<String>, MetadataError> {
    let tag = mp4ameta::Tag::read_from_path(path)
        .map_err(|e| MetadataError::WriteError(format!("{}: {e}", path.display())))?;
    let ident = FreeformIdent::new_static(ITUNES_NAMESPACE, CommonTag::Language.itunes_atom_name());
    Ok(tag.strings_of(&ident).map(str::to_owned).collect())
}

/// Replace the file's languages with `values`: ONE `LANGUAGE` atom holding one
/// `data` item per value, in order (the form iTunes, mutagen and mp4ameta
/// write, and the one ffprobe reads its first value from).
fn set_mp4_languages(tag: &mut mp4ameta::Tag, values: &[String]) {
    let ident = FreeformIdent::new_static(ITUNES_NAMESPACE, CommonTag::Language.itunes_atom_name());
    tag.remove_data_of(&ident);
    for value in values {
        tag.add_data(ident, Data::Utf8(value.clone()));
    }
}

/// Applies the three language rules of [`write_tags`] to the languages a call
/// asks for: `Ok(None)` leaves the field untouched (the value is unchanged, or
/// is one the caller only carried back from another tag); `Ok(Some(values))`
/// is what to store, already in the form this tag type stores; an error
/// refuses the whole call. `current` is what the tag being written holds,
/// `as_read` what `read_tags` returns for the file.
fn decide_languages(
    entries: &[&str],
    tag_type: TagType,
    current: &[String],
    as_read: &[String],
) -> Result<Option<Vec<String>>, MetadataError> {
    let given = entries.join("\0");
    if given == current.join("\0") {
        return Ok(None);
    }
    match language_values_to_write(entries, tag_type) {
        Ok(values) => Ok(Some(values)),
        Err(MetadataError::UnrecognisedLanguage { .. }) if given == as_read.join("\0") => Ok(None),
        Err(refusal) => Err(refusal),
    }
}

/// Writes a `CommonTag::Language` value (policy MWBM-MEDIA-LANG,
/// TRACK-070) into an in-memory `tag`, or refuses it. `write_tags` does
/// not come through here — it reads every `Language` entry of a call
/// together and stores them through `edit_and_save` (which is also what
/// makes the MP4 form below real) — but the conversion and the refusal
/// are the same ones, from `language_values_to_write` and
/// `put_languages`.
///
/// **Reading the caller's value.** It goes through the LANG-002 reader
/// that handles several values (`meedya_lang::from_legacy_three_letter_all`),
/// because a language field may hold more than one language, separated by
/// a null character (`"eng\0fra"` — ID3v2.4's own way of listing several
/// values). Every value is kept, in the order given; the first is the
/// primary language. (Until Codex's review r7 this used the single-value
/// reader, which returns the first value only, so `"eng\0fra"` was written
/// as `eng` alone and French was silently lost.)
///
/// **What is written, per value.**
/// - ID3v2 has no full-tag language field at all — TRACK-070's table shows
///   a dash — only the three-letter `TLAN` frame, so each value becomes its
///   ISO 639-2 **terminology** code (`pt-BR` → `por`), or `und` where the
///   language has none (`yue`, a private-use or grandfathered tag). The
///   codes go into ONE item, separated by null characters: one `TLAN` frame
///   holding `por\0deu`, which is ID3v2.4's own multi-value form (lofty
///   writes ID3v2.4 by default, so the nulls are kept). One item per value
///   does NOT work on a file: lofty makes one frame per item when it saves
///   a file, and a reader keeps only the LAST `TLAN` frame — see
///   [`gather_languages_before_saving`], which is what keeps this one item
///   whole through every later save too (a file read back holds one item
///   PER LANGUAGE again).
/// - Every other format has a free-text field that takes the canonical
///   BCP 47 tag (`eng` → `en`, `EN-gb` → `en-GB`).
///   - Vorbis comments hold several values as several `LANGUAGE` fields,
///     so one item is pushed per value (measured on real FLAC and Opus
///     files: every value reads back, in order).
///   - MP4 holds several values as ONE `----:com.apple.iTunes:LANGUAGE`
///     atom with one `data` atom per value — the form iTunes, mutagen and
///     mp4ameta write, and the one ffprobe reads its first value from. A
///     format-neutral `Tag` cannot express that (lofty turns each item into
///     an atom of its own), so in memory one item is pushed per value, and
///     `edit_and_save` writes the file's atom itself, through lofty's `Ilst`.
///     (Revision 5 saved the items as they were: one atom per language, and
///     ffprobe then showed the LAST language as the file's language.)
///   - APE is like ID3v2: an APE tag holds each key once (lofty's
///     `ApeTag::insert` replaces an existing item), and APEv2's own way of
///     listing several values is one item with the values separated by
///     null characters — which is what is written.
///
/// **Refusing.** A value the reader does not recognise — `zzz`, a language
/// *name* (`English`), a locale name (`en_GB`), or an empty value — is
/// refused with [`MetadataError::UnrecognisedLanguage`], and one such value
/// among several refuses the whole value: nothing is changed in `tag`.
/// Writing `und` in its place would quietly lose what the caller said, and
/// writing the text would put something that is not a language into a
/// language field (LANG-002: an unrecognised value's structured value is
/// `und`, with the original text kept alongside — a file's language field
/// has nowhere to keep the original, so the caller has to decide; COMPAT-040:
/// report doubt, never resolve it by guessing). Until Codex's review r7 an
/// unrecognised value was written as-is to free-text fields and as `und` to
/// ID3v2. Special values are recognised and written normally: `und`
/// (not known), `mul`, `zxx`, `mis`, the local-use range `qaa`–`qtz`,
/// private-use tags (`x-…`) and grandfathered tags. (`write_tags` refuses
/// only a CHANGED value: one identical to what the tag being written
/// already holds is left alone before it ever gets here, and one that
/// `read_tags` found in another tag of the file is skipped instead of
/// refused — see its doc comment.)
fn write_language(tag: &mut Tag, value: &str) -> Result<(), MetadataError> {
    let values = language_values_to_write(&[value], tag.tag_type())?;
    put_languages(tag, values);
    Ok(())
}

/// Stores `values` — already converted by `language_values_to_write` — as
/// `tag`'s languages, replacing any it had: one null-separated item on
/// ID3v2 and APE, one item per value everywhere else. See
/// [`write_language`] for why.
fn put_languages(tag: &mut Tag, values: Vec<String>) {
    tag.remove_key(&ItemKey::Language);
    if matches!(tag.tag_type(), TagType::Id3v2 | TagType::Ape) {
        tag.insert(TagItem::new(
            ItemKey::Language,
            ItemValue::Text(values.join("\0")),
        ));
    } else {
        for write_value in values {
            // `push`, not `insert`: `insert` replaces every earlier item
            // with the same key, which would keep only the last value.
            tag.push(TagItem::new(
                ItemKey::Language,
                ItemValue::Text(write_value),
            ));
        }
    }
}

/// The text to store for every language in `entries` — each entry one
/// value as a caller gave it, which may itself list several languages
/// separated by null characters — in order, for a tag of type `tag_type`;
/// or the refusal, naming the first value that is not recognised. Each
/// entry is read on its own, so the languages from `["eng\0fra", "deu"]`
/// are exactly those of `"eng\0fra\0deu"`. See [`write_language`] for the
/// rules.
fn language_values_to_write(
    entries: &[&str],
    tag_type: TagType,
) -> Result<Vec<String>, MetadataError> {
    let mut values = Vec::new();
    for (entry_index, entry) in entries.iter().enumerate() {
        let read = meedya_lang::from_legacy_three_letter_all(entry);
        let count = read.len();
        for (index, parsed) in read.into_iter().enumerate() {
            let Some(lang_tag) = parsed else {
                let mut problem = describe_unrecognised_language(entry, index, count);
                if entries.len() > 1 {
                    // Several `Language` entries in one call: say which.
                    problem = format!(
                        "in language entry {} of the {} given together, {problem}",
                        entry_index + 1,
                        entries.len()
                    );
                }
                return Err(MetadataError::UnrecognisedLanguage {
                    value: (*entry).to_string(),
                    problem,
                });
            };
            values.push(if tag_type == TagType::Id3v2 {
                meedya_lang::iso639_2_code(&lang_tag, meedya_lang::Iso639Form::Terminology)
            } else {
                lang_tag.tag
            });
        }
    }
    Ok(values)
}

/// Says, in plain words, which part of `value` was not recognised, for the
/// refusal message. `index` and `count` come from
/// `from_legacy_three_letter_all`; the value is split here exactly as that
/// reader splits it (trailing null characters, then LANG-001's four
/// whitespace characters, come off the whole value; it is split at each
/// null character; each part is trimmed of the same whitespace), so the
/// part named is the part the reader refused.
fn describe_unrecognised_language(value: &str, index: usize, count: usize) -> String {
    let lang_whitespace = |c: char| matches!(c, ' ' | '\t' | '\n' | '\r');
    let part = value
        .trim_end_matches('\0')
        .trim_matches(lang_whitespace)
        .split('\0')
        .map(|p| p.trim_matches(lang_whitespace))
        .nth(index)
        .unwrap_or("");
    // Which value: the whole value when there is only one, otherwise its
    // position ("value 2 of 3") so a caller with a long list can find it.
    let subject = match (count > 1, part.is_empty()) {
        (false, true) => "it".to_string(),
        (false, false) => format!("{part:?}"),
        (true, true) => format!("value {} of {count}", index + 1),
        (true, false) => format!("value {} of {count}, {part:?},", index + 1),
    };
    let mut problem = if part.is_empty() {
        format!("{subject} is empty, and an empty value is not a language")
    } else {
        format!("{subject} is not a language tag this library recognises")
    };
    if part.contains('_') {
        // A hint only — the value is still refused, never converted: the
        // caller may have meant something else entirely.
        problem.push_str(
            " (it looks like an operating-system locale name; in a language tag the parts are \
             joined with hyphens, as in `en-GB`)",
        );
    }
    if count > 1 {
        problem.push_str(&format!(", so none of the {count} values was written"));
    }
    problem
}

#[cfg(test)]
mod tests {
    /// A language that is not recognised refuses the call and changes
    /// nothing; a recognised one is written.
    #[test]
    fn set_common_tag_refuses_an_unrecognised_language() {
        let mut tag = mp4ameta::Tag::default();
        let out = set_common_tag(&mut tag, CommonTag::Language, "English");
        assert!(matches!(
            out,
            Err(MetadataError::UnrecognisedLanguage { .. })
        ));
        assert_eq!(tag.data().count(), 0, "something was written");
        set_common_tag(&mut tag, CommonTag::Language, "eng").unwrap();
        assert_eq!(tag.data().count(), 1);
    }

    use super::*;
    // `TagType` used to be imported here only, kept out of the
    // module-level import so a non-test build didn't warn about it being
    // unused — now that the `Language` write (`write_language`)
    // reads `tag.tag_type()` in real (non-test) code too, the
    // module-level `use` above already brings it in via `use super::*;`,
    // so a second import here would be a redundant/unused-import warning.

    // ------------------------------------------------------------------
    // #79 — untagged-container fixtures
    //
    // insert_tag() silently no-ops for a container that doesn't support the
    // given tag type, and the pre-fix code hardcoded TagType::Id3v2 as the
    // fallback for a file with no primary_tag() (i.e. any freshly downloaded,
    // untagged file). On an untagged .m4a — the standard MeedyaDL download
    // product — that meant: no primary tag -> fallback Id3v2 -> insert_tag
    // no-ops because MP4 doesn't support Id3v2 -> tag_mut(Id3v2) is still
    // None -> `.unwrap()` panics. These tests build minimal, genuinely
    // untagged containers (no VORBIS_COMMENT / ilst block at all) byte-by-
    // byte rather than shipping binary fixtures in git, so the panic
    // reproduces honestly instead of being masked by an already-tagged file.
    // ------------------------------------------------------------------

    /// Minimal, valid, UNTAGGED MP4/M4A container: `ftyp` + `moov > trak >
    /// mdia > (mdhd, hdlr="soun")`. No `udta`/`meta`/`ilst` (untagged) and no
    /// sample tables (so lofty reports zero-valued properties) — just enough
    /// for lofty's MP4 reader to recognise one audio track, which is all
    /// `TaggedFileExt::primary_tag_type()` (Mp4 -> Mp4Ilst) and the writer
    /// need. Verified against lofty 0.22.4's mp4::read/moov/properties
    /// parsing (find_audio_trak requires an "soun" hdlr + mdhd; minf/stbl are
    /// optional).
    fn minimal_untagged_m4a() -> Vec<u8> {
        include_bytes!("../tests/fixtures/silence.m4a").to_vec()
    }

    /// Minimal, valid, UNTAGGED FLAC stream: `"fLaC"` marker + a zeroed
    /// STREAMINFO block + a trailing (last-block) PADDING block. No
    /// VORBIS_COMMENT block, so lofty reports no primary tag and
    /// `primary_tag_type()` falls back to FLAC's native VorbisComments —
    /// exactly the fallback path under test.
    ///
    /// The trailing PADDING block isn't optional set-dressing: a FLAC file
    /// whose *only* metadata block is STREAMINFO (last=true, nothing after
    /// it) trips a real lofty write-path bug — flac/write.rs patches the
    /// previous last-block's header at an absolute file offset into a byte
    /// buffer that only holds the post-STREAMINFO tail, panicking with an
    /// out-of-bounds index (lofty's own code notes this padding logic is
    /// incomplete: `TODO ... lofty-rs/issues/445`). Ending on a PADDING
    /// block (as real encoders normally do, reserving room for tags) makes
    /// `end_padding_exists` true and skips that code path entirely — this
    /// fixture exercises meedya-metadata's #79 fallback fix, not an
    /// unrelated upstream corner case.
    fn minimal_untagged_flac() -> Vec<u8> {
        include_bytes!("../tests/fixtures/silence.flac").to_vec()
    }

    /// A minimal, valid, **untagged** Ogg Opus stream: an OpusHead
    /// identification page followed by an OpusTags comment page carrying a
    /// vendor string and zero user comments.
    ///
    /// "Untagged" for Opus means exactly this — the spec *requires* an
    /// OpusTags packet, so a stream with no comment header at all is
    /// malformed rather than untagged. Zero user comments is the real-world
    /// untagged state, and it is the state that exercises the #79 fix:
    /// `primary_tag()` finds nothing to prefer, so the fallback path runs.
    fn minimal_untagged_opus() -> Vec<u8> {
        include_bytes!("../tests/fixtures/tone.opus").to_vec()
    }

    /// Ogg was one of the container families named in #79 as panicking.
    ///
    /// Note this shares the *code path* with the FLAC test above — both
    /// resolve to `TagType::VorbisComments` via `primary_tag_type()` — so
    /// what this adds is container-level coverage: it proves the fix works
    /// against Ogg page framing, not just FLAC's metadata-block layout.
    #[test]
    fn write_tags_on_untagged_opus_does_not_panic_and_round_trips() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("untagged.opus");
        std::fs::write(&path, minimal_untagged_opus()).expect("write fixture");

        write_tags(
            &path,
            &[
                (CommonTag::Title, "Fixture Title".into()),
                (CommonTag::Artist, "Fixture Artist".into()),
            ],
        )
        .expect("write_tags on untagged opus");

        let read_back = read_tags(&path).expect("read_tags on written opus");
        assert_eq!(
            read_back.get(&CommonTag::Title).map(Vec::as_slice),
            Some(["Fixture Title".to_string()].as_slice())
        );
        assert_eq!(
            read_back.get(&CommonTag::Artist).map(Vec::as_slice),
            Some(["Fixture Artist".to_string()].as_slice())
        );
    }

    #[test]
    fn write_tags_on_untagged_m4a_does_not_panic_and_round_trips() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("untagged.m4a");
        std::fs::write(&path, minimal_untagged_m4a()).expect("write fixture");

        // Pre-fix, this panicked inside write_tags (see the module comment).
        write_tags(
            &path,
            &[
                (CommonTag::Title, "Fixture Title".into()),
                (CommonTag::Artist, "Fixture Artist".into()),
            ],
        )
        .expect("write_tags on untagged m4a");

        let read_back = read_tags(&path).expect("read_tags on written m4a");
        assert_eq!(
            read_back.get(&CommonTag::Title).map(Vec::as_slice),
            Some(["Fixture Title".to_string()].as_slice())
        );
        assert_eq!(
            read_back.get(&CommonTag::Artist).map(Vec::as_slice),
            Some(["Fixture Artist".to_string()].as_slice())
        );
    }

    #[test]
    fn old_composer_and_genre_atoms_read_back_and_save_keeps_the_values() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("old.m4a");
        std::fs::write(&path, minimal_untagged_m4a()).expect("write fixture");
        // A file as older builds could have left it: plain COMPOSER / GENRE atoms.
        let mut mp4 = mp4ameta::Tag::read_from_path(&path).expect("read");
        for (n, v) in [("COMPOSER", "Old Composer"), ("GENRE", "Old Genre")] {
            mp4.set_data(
                FreeformIdent::new_static(ITUNES_NAMESPACE, n),
                Data::Utf8(v.to_owned()),
            );
        }
        mp4.write_to_path(&path).expect("write old atoms");

        let read = read_tags(&path).expect("read_tags");
        assert_eq!(read[&CommonTag::Composer], vec!["Old Composer".to_string()]);
        assert_eq!(read[&CommonTag::Genre], vec!["Old Genre".to_string()]);

        // Saving another value moves it to the listed spelling; the old atom goes.
        write_tags(&path, &[(CommonTag::Composer, "New Composer".into())]).expect("save");
        let read = read_tags(&path).expect("read again");
        assert_eq!(read[&CommonTag::Composer], vec!["New Composer".to_string()]);
        // The untouched Genre value is still there.
        assert_eq!(read[&CommonTag::Genre], vec!["Old Genre".to_string()]);
        let mp4 = mp4ameta::Tag::read_from_path(&path).expect("reread");
        let plain = FreeformIdent::new_static(ITUNES_NAMESPACE, "COMPOSER");
        assert_eq!(mp4.strings_of(&plain).count(), 0);
    }

    #[test]
    fn write_tags_on_untagged_flac_does_not_panic_and_round_trips() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("untagged.flac");
        std::fs::write(&path, minimal_untagged_flac()).expect("write fixture");

        write_tags(
            &path,
            &[
                (CommonTag::Title, "Fixture Title".into()),
                (CommonTag::Album, "Fixture Album".into()),
            ],
        )
        .expect("write_tags on untagged flac");

        let read_back = read_tags(&path).expect("read_tags on written flac");
        assert_eq!(
            read_back.get(&CommonTag::Title).map(Vec::as_slice),
            Some(["Fixture Title".to_string()].as_slice())
        );
        assert_eq!(
            read_back.get(&CommonTag::Album).map(Vec::as_slice),
            Some(["Fixture Album".to_string()].as_slice())
        );
    }

    #[test]
    fn read_nonexistent_file_returns_error() {
        let result = read_tags(Path::new("/nonexistent/file.mp3"));
        assert!(result.is_err());
        assert!(matches!(
            result.unwrap_err(),
            MetadataError::FileNotFound(_)
        ));
    }

    #[test]
    fn write_nonexistent_file_returns_error() {
        let result = write_tags(
            Path::new("/nonexistent/file.mp3"),
            &[(CommonTag::Title, "Test".into())],
        );
        assert!(result.is_err());
        assert!(matches!(
            result.unwrap_err(),
            MetadataError::FileNotFound(_)
        ));
    }

    #[test]
    fn replaygain_tag_values() {
        // Verify the convenience function produces correct tag tuples
        let rg = meedya_fingerprint::ReplayGainResult {
            integrated_loudness: -14.2,
            true_peak: 0.933,
            gain_db: -3.80,
            reference_level: -18.0,
        };
        // Check formatting matches ReplayGain spec
        assert_eq!(rg.gain_string(), "-3.80 dB");
        assert_eq!(rg.peak_string(), "0.933000");
    }

    #[test]
    fn acoustid_tag_values() {
        let result = meedya_fingerprint::AcoustIdResult {
            acoustid: "abc-def-123".into(),
            score: 0.95,
            recording_ids: vec!["mb-rec-001".into(), "mb-rec-002".into()],
            fingerprint: "AQAA".into(),
            duration_secs: 240,
        };
        // First MB recording ID should be used
        assert_eq!(result.recording_ids.first().unwrap(), "mb-rec-001");
    }

    #[test]
    fn write_common_tag_mapping() {
        // Verify that all CommonTag variants have a write implementation.
        // Derived from the tree via strum::EnumIter (#65) rather than a
        // hand-typed subset — a new variant added to the enum is exercised
        // here automatically, with no test edit required.
        use strum::IntoEnumIterator;

        let tag_type = TagType::Id3v2;
        let mut tag = Tag::new(tag_type);

        // Should not panic, and should be accepted, for any variant. "1"
        // parses fine for the numeric arms (Year/TrackNumber/DiscNumber).
        // `Language` is the one arm that can refuse (policy MWBM-MEDIA-LANG,
        // Codex review r7): "1" is not a language, so that arm is given a
        // real one here, and "1" is proved to be refused just below.
        for variant in CommonTag::iter() {
            let value = if variant == CommonTag::Language {
                "en"
            } else {
                "1"
            };
            write_common_tag_to_lofty(&mut tag, variant, value)
                .unwrap_or_else(|e| panic!("{variant:?} refused {value:?}: {e}"));
        }
        assert!(matches!(
            write_common_tag_to_lofty(&mut tag, CommonTag::Language, "1"),
            Err(MetadataError::UnrecognisedLanguage { .. })
        ));

        // Keep the original title assertion by writing Title last.
        write_common_tag_to_lofty(&mut tag, CommonTag::Title, "Test").expect("title");
        assert_eq!(tag.title().as_deref(), Some("Test"));
    }

    // ------------------------------------------------------------------
    // Behavioural save/reload round-trip (#65)
    //
    // ELI5: prove the new tags actually survive being written and read back —
    // not just that the write code runs without panicking.
    //
    // Why: `write_common_tag_mapping` above only checks no arm panics; it never
    // asserts a value PERSISTS. lofty's `Tag::insert()` SILENTLY DROPS (a)
    // every `ItemKey::Unknown` (its `re_map` runs with allow_unknown=false) and
    // (b) role keys with no `ID3V2_MAP` entry — Arranger/Producer/Engineer/
    // MixEngineer, which lofty instead synthesises into the ID3v2 `TIPL` frame
    // at save time inside `impl From<Tag> for Id3v2Tag`. So a write arm using
    // `insert()` for one of those keys would compile, run, pass the panic-only
    // test, and lose the data at the first save. These tests exercise the REAL
    // conversion (`Tag -> Id3v2Tag -> Tag` merge/split, and the Vorbis
    // equivalent) so reverting any of the 8 `insert_unchecked` arms in
    // `write_common_tag_to_lofty` back to `insert()` turns the matching
    // assertion RED — the mechanism the correctness review asked for.
    //
    // Refs: lofty 0.22.4 src/tag/mod.rs::{insert,insert_unchecked},
    // src/id3/v2/util/mappings.rs (TIPL_MAPPINGS), src/id3/v2/tag.rs
    // (TIPL merge ~line 1481 / split ~line 1077). #65.
    // ------------------------------------------------------------------

    /// Write one `CommonTag`, round-trip it through a full ID3v2 save (`merge`)
    /// then reload (`split`), and return the value recovered under
    /// `recover_key` (`None` if lofty dropped it). No audio fixture needed —
    /// the conversion is pure in-memory.
    fn id3v2_roundtrip(variant: CommonTag, value: &str, recover_key: &ItemKey) -> Option<String> {
        use lofty::id3::v2::Id3v2Tag;
        let mut tag = Tag::new(TagType::Id3v2);
        write_common_tag_to_lofty(&mut tag, variant, value).expect("value accepted");
        // `Id3v2Tag::from` runs the save-side merge (TIPL synthesis etc.);
        // `Tag::from` runs the reload-side split back into ItemKeys.
        let id3 = Id3v2Tag::from(tag);
        let back = Tag::from(id3);
        back.get_string(recover_key).map(str::to_string)
    }

    /// Vorbis equivalent of `id3v2_roundtrip`. All new role keys DO have a
    /// direct `VORBIS_MAP` entry, so `insert()` would work here — but the
    /// Unknown-key tags (ISWC) still require `insert_unchecked` on Vorbis too.
    fn vorbis_roundtrip(variant: CommonTag, value: &str, recover_key: &ItemKey) -> Option<String> {
        use lofty::ogg::VorbisComments;
        let mut tag = Tag::new(TagType::VorbisComments);
        write_common_tag_to_lofty(&mut tag, variant, value).expect("value accepted");
        let vc = VorbisComments::from(tag);
        let back = Tag::from(vc);
        back.get_string(recover_key).map(str::to_string)
    }

    #[test]
    fn contributor_roles_survive_id3v2_save_reload() {
        // Arranger/Producer/Engineer/Mixer have NO direct ID3v2 frame; lofty
        // synthesises them into TIPL only if the ItemKey is present in the Tag,
        // which requires `insert_unchecked` (insert() drops them first).
        assert_eq!(
            id3v2_roundtrip(CommonTag::Arranger, "Ada Arr", &ItemKey::Arranger).as_deref(),
            Some("Ada Arr"),
            "Arranger dropped — write arm must use insert_unchecked (TIPL)"
        );
        assert_eq!(
            id3v2_roundtrip(CommonTag::Producer, "Pat Prod", &ItemKey::Producer).as_deref(),
            Some("Pat Prod"),
            "Producer dropped — write arm must use insert_unchecked (TIPL)"
        );
        assert_eq!(
            id3v2_roundtrip(CommonTag::Engineer, "Eve Eng", &ItemKey::Engineer).as_deref(),
            Some("Eve Eng"),
            "Engineer dropped — write arm must use insert_unchecked (TIPL)"
        );
        assert_eq!(
            id3v2_roundtrip(CommonTag::Mixer, "Max Mix", &ItemKey::MixEngineer).as_deref(),
            Some("Max Mix"),
            "Mixer dropped — write arm must use insert_unchecked (TIPL)"
        );
    }

    #[test]
    fn iswc_survives_id3v2_save_reload() {
        // ISWC is a freeform Unknown("ISWC") key; insert() rejects all Unknown
        // keys, so only insert_unchecked lands it (serialises as TXXX:ISWC).
        assert_eq!(
            id3v2_roundtrip(
                CommonTag::Iswc,
                "T-345246800-1",
                &ItemKey::Unknown("ISWC".into())
            )
            .as_deref(),
            Some("T-345246800-1"),
            "ISWC dropped — write arm must use insert_unchecked (TXXX)"
        );
    }

    #[test]
    fn acoustid_survives_id3v2_save_reload() {
        // AcoustID is a freeform Unknown("Acoustid Id") key; insert() rejects
        // all Unknown keys, so only insert_unchecked lands it (serialises as
        // TXXX:Acoustid Id). This also proves the exact literal key used on
        // write matches read_tags' freeform-mapping table, so a written
        // AcoustID is recoverable rather than silently one-way lost (#65).
        assert_eq!(
            id3v2_roundtrip(
                CommonTag::AcoustId,
                "eb31d1c3-950e-468b-9e36-e46fa75b1291",
                &ItemKey::Unknown("Acoustid Id".into())
            )
            .as_deref(),
            Some("eb31d1c3-950e-468b-9e36-e46fa75b1291"),
            "AcoustID dropped — write arm must use insert_unchecked (TXXX)"
        );
    }

    #[test]
    fn mapped_roles_survive_id3v2_save_reload() {
        // Control group: Lyricist/Conductor/Remixer DO have direct ID3v2 frames
        // (TEXT/TPE3/TPE4) and legitimately use insert(). Asserting they too
        // round-trip proves the harness recovers real data (not green-because-
        // the-conversion-eats-everything).
        assert_eq!(
            id3v2_roundtrip(CommonTag::Lyricist, "Lee Lyr", &ItemKey::Lyricist).as_deref(),
            Some("Lee Lyr")
        );
        assert_eq!(
            id3v2_roundtrip(CommonTag::Conductor, "Cy Con", &ItemKey::Conductor).as_deref(),
            Some("Cy Con")
        );
        assert_eq!(
            id3v2_roundtrip(CommonTag::Remixer, "Rex Rem", &ItemKey::Remixer).as_deref(),
            Some("Rex Rem")
        );
    }

    #[test]
    fn iswc_and_roles_survive_vorbis_save_reload() {
        assert_eq!(
            vorbis_roundtrip(
                CommonTag::Iswc,
                "T-345246800-1",
                &ItemKey::Unknown("ISWC".into())
            )
            .as_deref(),
            Some("T-345246800-1"),
            "ISWC dropped on Vorbis — write arm must use insert_unchecked"
        );
        // Roles have VORBIS_MAP entries, but insert_unchecked must still work.
        assert_eq!(
            vorbis_roundtrip(CommonTag::Arranger, "Ada", &ItemKey::Arranger).as_deref(),
            Some("Ada")
        );
        assert_eq!(
            vorbis_roundtrip(CommonTag::Producer, "Pat", &ItemKey::Producer).as_deref(),
            Some("Pat")
        );
        assert_eq!(
            vorbis_roundtrip(CommonTag::Engineer, "Eve", &ItemKey::Engineer).as_deref(),
            Some("Eve")
        );
        assert_eq!(
            vorbis_roundtrip(CommonTag::Mixer, "Max", &ItemKey::MixEngineer).as_deref(),
            Some("Max")
        );
    }

    // ------------------------------------------------------------------
    // CommonTag::Language (policy MWBM-MEDIA-LANG, TRACK-070)
    //
    // ID3v2 has no full-tag language field at all (TRACK-070's table
    // shows a dash for it) — only the three-letter `TLAN` frame, which
    // `id3v2_roundtrip` exercises via `ItemKey::Language`. FLAC's
    // container tag type is Vorbis Comments, whose `LANGUAGE` field is
    // free text and takes the canonical BCP 47 tag — `vorbis_roundtrip`
    // stands in for "write to a FLAC file" without needing a real FLAC
    // fixture, the same way the roundtrip helpers above stand in for a
    // real MP3 file. For a SINGLE value that stand-in is faithful; for
    // several values it is not (lofty joins several items into one frame
    // in memory but not when saving a file — see `write_language`), which
    // is why the several-value tests further down also use real files.
    // ------------------------------------------------------------------

    #[test]
    fn language_pt_br_writes_iso639_2_terminology_code_on_id3v2() {
        // `por` is Portuguese's ISO 639-2 terminology code (there is no
        // separate bibliographic form for Portuguese, but TRACK-070 always
        // asks for the terminology form on ID3v2 regardless).
        assert_eq!(
            id3v2_roundtrip(CommonTag::Language, "pt-BR", &ItemKey::Language).as_deref(),
            Some("por")
        );
    }

    #[test]
    fn language_pt_br_writes_canonical_tag_on_flac_vorbis() {
        // Already canonical, so it round-trips unchanged — region and
        // script would be lost if this were forced through the
        // three-letter form instead (TRACK-070's reason the full-tag
        // field must always be written where one exists).
        assert_eq!(
            vorbis_roundtrip(CommonTag::Language, "pt-BR", &ItemKey::Language).as_deref(),
            Some("pt-BR")
        );
    }

    #[test]
    fn language_old_three_letter_code_is_canonicalised_on_flac_vorbis() {
        // `eng` is what MusicBrainz Picard and others write into Vorbis
        // `LANGUAGE` (LANG-002's own example); this format gets the
        // canonical two-letter form back, not the three-letter input
        // echoed unchanged.
        assert_eq!(
            vorbis_roundtrip(CommonTag::Language, "eng", &ItemKey::Language).as_deref(),
            Some("en")
        );
    }

    // ------------------------------------------------------------------
    // Refusing an unrecognised language (policy MWBM-MEDIA-LANG, LANG-002
    // and COMPAT-040; Codex review r7)
    //
    // Until review r7, `zzz` was written unchanged into free-text fields
    // (Vorbis, MP4, APE) and as `und` into ID3v2. Both are wrong: the
    // first stores something that is not a language in a language field,
    // the second silently loses what the caller said. The value is now
    // refused, with a message that says what was wrong and what to give
    // instead, on every format alike.
    // ------------------------------------------------------------------

    /// Every tag type `write_tags` can end up writing a language into.
    const LANGUAGE_TAG_TYPES: [TagType; 4] = [
        TagType::Id3v2,
        TagType::VorbisComments,
        TagType::Mp4Ilst,
        TagType::Ape,
    ];

    /// The refusal `write_common_tag_to_lofty` gives for `value` on a fresh
    /// tag of `tag_type`, as its message; panics if the value was accepted.
    fn language_refusal(tag_type: TagType, value: &str) -> String {
        let mut tag = Tag::new(tag_type);
        match write_common_tag_to_lofty(&mut tag, CommonTag::Language, value) {
            Err(e @ MetadataError::UnrecognisedLanguage { .. }) => {
                assert!(
                    tag.get_strings(&ItemKey::Language).next().is_none(),
                    "{tag_type:?}: a refused value must not leave anything in the tag"
                );
                e.to_string()
            }
            Err(other) => panic!("{tag_type:?}: {value:?} gave the wrong error: {other}"),
            Ok(()) => panic!("{tag_type:?}: {value:?} was accepted, but must be refused"),
        }
    }

    #[test]
    fn language_unrecognised_value_is_refused_on_every_format() {
        // `zzz`: not an ISO 639-2 code, not a registered subtag, not in
        // the local-use range. `English`: a language NAME. `en_GB`: an
        // operating-system locale name, never converted. `""` and `" "`:
        // nothing at all.
        for tag_type in LANGUAGE_TAG_TYPES {
            for value in ["zzz", "English", "en_GB", "", " "] {
                let message = language_refusal(tag_type, value);
                // The message says plainly what to give instead.
                for example in ["`en`", "`pt-BR`", "`und`"] {
                    assert!(
                        message.contains(example),
                        "{tag_type:?}/{value:?}: message lacks {example}: {message}"
                    );
                }
                assert!(message.contains("Nothing was written"), "{message}");
            }
        }
    }

    #[test]
    fn language_refusal_names_the_value_and_hints_at_a_locale_name() {
        let message = language_refusal(TagType::VorbisComments, "English");
        assert!(
            message.contains("\"English\" is not a language tag"),
            "{message}"
        );

        // A locale name gets a hint, but is still refused, never converted.
        let message = language_refusal(TagType::Id3v2, "en_GB");
        assert!(message.contains("\"en_GB\""), "{message}");
        assert!(message.contains("`en-GB`"), "{message}");

        let message = language_refusal(TagType::Mp4Ilst, "");
        assert!(message.contains("is empty"), "{message}");
    }

    #[test]
    fn language_refusal_keeps_the_language_already_in_the_tag() {
        // The tag already says French; a refused write must not disturb
        // it — the refusal happens before anything is removed.
        for tag_type in LANGUAGE_TAG_TYPES {
            let mut tag = Tag::new(tag_type);
            write_common_tag_to_lofty(&mut tag, CommonTag::Language, "fr").expect("fr");
            let before: Vec<String> = tag
                .get_strings(&ItemKey::Language)
                .map(str::to_string)
                .collect();
            assert!(write_common_tag_to_lofty(&mut tag, CommonTag::Language, "zzz").is_err());
            let after: Vec<String> = tag
                .get_strings(&ItemKey::Language)
                .map(str::to_string)
                .collect();
            assert_eq!(before, after, "{tag_type:?}");
        }
    }

    #[test]
    fn language_special_values_are_recognised_and_written() {
        // `und` (not known), `mul` (several), `zxx` (no language), `mis`
        // (no code of its own), local use `qaa`, a private-use tag and a
        // grandfathered one are all real values, and are written normally:
        // on ID3v2 as their ISO 639-2 code (`und` for the last two, which
        // have none — TRACK-070), elsewhere as the canonical tag itself.
        let cases = [
            ("und", "und", "und"),
            ("mul", "mul", "mul"),
            ("zxx", "zxx", "zxx"),
            ("mis", "mis", "mis"),
            ("qaa", "qaa", "qaa"),
            ("x-private", "und", "x-private"),
            ("i-default", "und", "i-default"),
            // ID3's own "not known" marker is read as `und` (LANG-002).
            ("XXX", "und", "und"),
        ];
        for (input, id3v2, vorbis) in cases {
            assert_eq!(
                id3v2_roundtrip(CommonTag::Language, input, &ItemKey::Language).as_deref(),
                Some(id3v2),
                "ID3v2 {input:?}"
            );
            assert_eq!(
                vorbis_roundtrip(CommonTag::Language, input, &ItemKey::Language).as_deref(),
                Some(vorbis),
                "Vorbis {input:?}"
            );
        }
    }

    // ------------------------------------------------------------------
    // Several languages in one value (LANG-002; Codex review r7)
    //
    // A language field may hold several languages, separated by a null
    // character (ID3v2.4's multi-value form, and what `read_tags` hands
    // back). Until review r7 only the first was written.
    // ------------------------------------------------------------------

    /// Every language value recovered after an in-memory ID3v2 save
    /// (`merge`) and reload (`split`), plus the raw `TLAN` frame text.
    fn id3v2_languages(value: &str) -> (Vec<String>, Option<String>) {
        use lofty::id3::v2::{FrameId, Id3v2Tag};
        use std::borrow::Cow;
        let mut tag = Tag::new(TagType::Id3v2);
        write_common_tag_to_lofty(&mut tag, CommonTag::Language, value).expect("accepted");
        let id3 = Id3v2Tag::from(tag);
        let frame_text = id3
            .get_text(&FrameId::Valid(Cow::Borrowed("TLAN")))
            .map(str::to_string);
        let back = Tag::from(id3);
        let values = back
            .get_strings(&ItemKey::Language)
            .map(str::to_string)
            .collect();
        (values, frame_text)
    }

    /// Every language value recovered after an in-memory Vorbis round trip.
    fn vorbis_languages(value: &str) -> Vec<String> {
        use lofty::ogg::VorbisComments;
        let mut tag = Tag::new(TagType::VorbisComments);
        write_common_tag_to_lofty(&mut tag, CommonTag::Language, value).expect("accepted");
        let vc = VorbisComments::from(tag);
        assert_eq!(
            vc.get_all("LANGUAGE").count(),
            value.split('\0').count(),
            "one LANGUAGE field per value"
        );
        Tag::from(vc)
            .get_strings(&ItemKey::Language)
            .map(str::to_string)
            .collect()
    }

    #[test]
    fn language_two_values_are_both_written_on_id3v2() {
        // Codex's exact input: French used to be dropped. (This in-memory
        // conversion is not enough on its own — see the real-MP3 test
        // below and `write_language` for why.)
        let (values, frame) = id3v2_languages("eng\0fra");
        assert_eq!(values, ["eng", "fra"]);
        // One TLAN frame, the values separated by a null character.
        assert_eq!(frame.as_deref(), Some("eng\0fra"));
    }

    #[test]
    fn language_three_values_are_all_written_on_id3v2() {
        // Each value becomes its own terminology code; `yue` has no
        // ISO 639-2 code, so it is `und` in its place — never dropped,
        // which would move the values after it up one place.
        let (values, frame) = id3v2_languages("pt-BR\0ger\0yue");
        assert_eq!(values, ["por", "deu", "und"]);
        assert_eq!(frame.as_deref(), Some("por\0deu\0und"));
    }

    #[test]
    fn language_two_and_three_values_are_all_written_on_vorbis() {
        assert_eq!(vorbis_languages("eng\0fr-CA"), ["en", "fr-CA"]);
        assert_eq!(
            vorbis_languages("eng\0ger\0zh-Hant"),
            ["en", "de", "zh-Hant"]
        );
    }

    #[test]
    fn language_several_values_are_one_null_separated_item_on_ape() {
        // An APE tag holds each key once; APEv2 lists several values in
        // one item, separated by null characters.
        use lofty::ape::ApeTag;
        let mut tag = Tag::new(TagType::Ape);
        write_common_tag_to_lofty(&mut tag, CommonTag::Language, "eng\0ger\0zh-Hant")
            .expect("accepted");
        let ape = ApeTag::from(tag);
        let item = ape.get("Language").expect("a Language item");
        assert_eq!(item.value().text(), Some("en\0de\0zh-Hant"));
    }

    #[test]
    fn language_one_unrecognised_value_among_several_refuses_them_all() {
        for tag_type in LANGUAGE_TAG_TYPES {
            let message = language_refusal(tag_type, "eng\0zzz\0fra");
            assert!(message.contains("value 2 of 3, \"zzz\","), "{message}");
            assert!(
                message.contains("none of the 3 values was written"),
                "{message}"
            );
            // Two values, the unrecognised one first.
            let message = language_refusal(tag_type, "English\0fra");
            assert!(message.contains("value 1 of 2, \"English\","), "{message}");
            // An empty value between two nulls is unrecognised too.
            let message = language_refusal(tag_type, "eng\0\0fra");
            assert!(message.contains("value 2 of 3 is empty"), "{message}");
        }
    }

    // ------------------------------------------------------------------
    // The same, through real files (write_tags -> save -> read_tags)
    //
    // The in-memory round trips above prove what lofty's conversion does;
    // these prove what actually lands in, and comes back out of, a file of
    // each kind — including the MP3 the review named.
    // ------------------------------------------------------------------

    /// A minimal untagged MP3: three silent MPEG-1 Layer III frames
    /// (128 kbit/s, 44.1 kHz, stereo — frame header `FF FB 90 00`), each
    /// 417 bytes (144 × 128000 ÷ 44100, no padding) of which all but the
    /// four header bytes are zero.
    fn minimal_untagged_mp3() -> Vec<u8> {
        const FRAME_LEN: usize = 417;
        let mut out = Vec::with_capacity(3 * FRAME_LEN);
        for _ in 0..3 {
            let mut frame = vec![0u8; FRAME_LEN];
            frame[..4].copy_from_slice(&[0xFF, 0xFB, 0x90, 0x00]);
            out.extend_from_slice(&frame);
        }
        out
    }

    /// A minimal untagged WavPack file: one 32-byte block header (`wvpk`,
    /// stream version 0x410, first and last block, 44.1 kHz) and no audio.
    /// WavPack's tag is APEv2, so this is how an APE write is tested on a
    /// real file.
    fn minimal_untagged_wavpack() -> Vec<u8> {
        const FLAG_INITIAL_AND_FINAL_BLOCK: u32 = 0x800 | 0x1000;
        const SAMPLE_RATE_44100: u32 = 9 << 23;
        let mut block = Vec::with_capacity(32);
        block.extend_from_slice(b"wvpk");
        block.extend_from_slice(&24u32.to_le_bytes()); // size after these 8 bytes
        block.extend_from_slice(&0x0410u16.to_le_bytes()); // stream version
        block.extend_from_slice(&[0, 0]); // track number, sub-index
        block.extend_from_slice(&0u32.to_le_bytes()); // total samples
        block.extend_from_slice(&0u32.to_le_bytes()); // block index
        block.extend_from_slice(&0u32.to_le_bytes()); // samples in this block
        block.extend_from_slice(&(FLAG_INITIAL_AND_FINAL_BLOCK | SAMPLE_RATE_44100).to_le_bytes());
        block.extend_from_slice(&0u32.to_le_bytes()); // checksum
        block
    }

    /// Writes `languages` (with a title) to a fresh file built by `fixture`,
    /// then reads the file back and returns every language value found.
    fn file_languages(name: &str, fixture: Vec<u8>, languages: &str) -> Vec<String> {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join(name);
        std::fs::write(&path, fixture).expect("write fixture");
        write_tags(
            &path,
            &[
                (CommonTag::Title, "Fixture Title".into()),
                (CommonTag::Language, languages.into()),
            ],
        )
        .unwrap_or_else(|e| panic!("{name}: write_tags: {e}"));
        let read_back = read_tags(&path).unwrap_or_else(|e| panic!("{name}: read_tags: {e}"));
        assert_eq!(
            read_back.get(&CommonTag::Title).map(Vec::as_slice),
            Some(["Fixture Title".to_string()].as_slice()),
            "{name}: the title must have been written too"
        );
        read_back
            .get(&CommonTag::Language)
            .cloned()
            .unwrap_or_default()
    }

    #[test]
    fn language_values_survive_a_real_mp3() {
        assert_eq!(
            file_languages("a.mp3", minimal_untagged_mp3(), "eng\0fra"),
            ["eng", "fra"]
        );
        assert_eq!(
            file_languages("b.mp3", minimal_untagged_mp3(), "pt-BR\0ger\0yue"),
            ["por", "deu", "und"]
        );
    }

    #[test]
    fn language_values_survive_a_real_flac_and_opus() {
        assert_eq!(
            file_languages("a.flac", minimal_untagged_flac(), "eng\0fr-CA"),
            ["en", "fr-CA"]
        );
        assert_eq!(
            file_languages("b.opus", minimal_untagged_opus(), "eng\0ger\0zh-Hant"),
            ["en", "de", "zh-Hant"]
        );
    }

    #[test]
    fn language_values_survive_a_real_m4a() {
        assert_eq!(
            file_languages("a.m4a", minimal_untagged_m4a(), "eng\0fr-CA"),
            ["en", "fr-CA"]
        );
        assert_eq!(
            file_languages("b.m4a", minimal_untagged_m4a(), "eng\0ger\0zh-Hant"),
            ["en", "de", "zh-Hant"]
        );
    }

    #[test]
    fn language_values_survive_a_real_wavpack_ape_tag() {
        // `read_tags` returns the APE item as it is stored — one value
        // with null characters between the languages — which is the input
        // shape `from_legacy_three_letter_all` reads.
        assert_eq!(
            file_languages("a.wv", minimal_untagged_wavpack(), "eng\0fr-CA"),
            ["en\0fr-CA"]
        );
        assert_eq!(
            file_languages("b.wv", minimal_untagged_wavpack(), "eng\0ger\0zh-Hant"),
            ["en\0de\0zh-Hant"]
        );
    }

    #[test]
    fn a_refused_language_leaves_a_real_file_byte_for_byte_unchanged() {
        let fixtures: [(&str, Vec<u8>); 5] = [
            ("c.mp3", minimal_untagged_mp3()),
            ("c.flac", minimal_untagged_flac()),
            ("c.opus", minimal_untagged_opus()),
            ("c.m4a", minimal_untagged_m4a()),
            ("c.wv", minimal_untagged_wavpack()),
        ];
        for (name, fixture) in fixtures {
            let dir = tempfile::tempdir().expect("tempdir");
            let path = dir.path().join(name);
            std::fs::write(&path, &fixture).expect("write fixture");
            // A good title first, then a language list with one bad value:
            // the whole call is refused and neither is written.
            let result = write_tags(
                &path,
                &[
                    (CommonTag::Title, "Must Not Be Written".into()),
                    (CommonTag::Language, "eng\0zzz".into()),
                ],
            );
            assert!(
                matches!(result, Err(MetadataError::UnrecognisedLanguage { .. })),
                "{name}: {result:?}"
            );
            assert_eq!(
                std::fs::read(&path).expect("read"),
                fixture,
                "{name} was changed"
            );
        }
    }

    // ------------------------------------------------------------------
    // Languages survive every later write (stand-in review of revision 5)
    //
    // Writing several languages worked, but the NEXT write of any kind —
    // a title change, ReplayGain, a registry tag — cut them down: on
    // ID3v2 (MP3, WAV, AIFF) lofty re-saved one `TLAN` frame per language
    // and a reader keeps only the last; on MP4 the languages sat in one
    // atom each (ffprobe showed the LAST as the file's language), and an
    // atom holding several `data` atoms — the usual form — was read as its
    // first value only and lost the rest on the next save. Reproduced on
    // the reviewer's real files before the fix; these tests hold it.
    // ------------------------------------------------------------------

    /// A minimal untagged WAV: `RIFF`/`WAVE`, a 16-bit mono 8 kHz PCM
    /// `fmt ` chunk and a `data` chunk of eight silent samples. lofty
    /// writes a WAV file's ID3v2 tag into an `id3 ` chunk, and ID3v2 is
    /// the tag type it prefers for WAV, so this is how an ID3v2 write to
    /// a WAV file is tested.
    fn minimal_untagged_wav() -> Vec<u8> {
        let mut fmt = Vec::new();
        fmt.extend_from_slice(&1u16.to_le_bytes()); // PCM
        fmt.extend_from_slice(&1u16.to_le_bytes()); // one channel
        fmt.extend_from_slice(&8_000u32.to_le_bytes()); // sample rate
        fmt.extend_from_slice(&16_000u32.to_le_bytes()); // bytes per second
        fmt.extend_from_slice(&2u16.to_le_bytes()); // bytes per sample frame
        fmt.extend_from_slice(&16u16.to_le_bytes()); // bits per sample
        let mut body = Vec::new();
        body.extend_from_slice(b"WAVE");
        body.extend_from_slice(b"fmt ");
        body.extend_from_slice(&u32::try_from(fmt.len()).expect("fits").to_le_bytes());
        body.extend_from_slice(&fmt);
        body.extend_from_slice(b"data");
        body.extend_from_slice(&16u32.to_le_bytes());
        body.extend_from_slice(&[0u8; 16]);
        let mut out = Vec::new();
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&u32::try_from(body.len()).expect("fits").to_le_bytes());
        out.extend_from_slice(&body);
        out
    }

    /// A minimal untagged AIFF: `FORM`/`AIFF`, a `COMM` chunk (one
    /// channel, eight 16-bit sample frames, 8 kHz as an 80-bit extended
    /// number: exponent 16383 + 12, mantissa 8000 << 51) and an `SSND`
    /// chunk. Like WAV, lofty's preferred tag for AIFF is ID3v2 (written
    /// into an `ID3 ` chunk).
    fn minimal_untagged_aiff() -> Vec<u8> {
        let mut comm = Vec::new();
        comm.extend_from_slice(&1u16.to_be_bytes()); // channels
        comm.extend_from_slice(&8u32.to_be_bytes()); // sample frames
        comm.extend_from_slice(&16u16.to_be_bytes()); // bits per sample
        comm.extend_from_slice(&[0x40, 0x0B, 0xFA, 0, 0, 0, 0, 0, 0, 0]); // 8000.0
        let mut ssnd = Vec::new();
        ssnd.extend_from_slice(&0u32.to_be_bytes()); // offset
        ssnd.extend_from_slice(&0u32.to_be_bytes()); // block size
        ssnd.extend_from_slice(&[0u8; 16]);
        let mut body = Vec::new();
        body.extend_from_slice(b"AIFF");
        body.extend_from_slice(b"COMM");
        body.extend_from_slice(&u32::try_from(comm.len()).expect("fits").to_be_bytes());
        body.extend_from_slice(&comm);
        body.extend_from_slice(b"SSND");
        body.extend_from_slice(&u32::try_from(ssnd.len()).expect("fits").to_be_bytes());
        body.extend_from_slice(&ssnd);
        let mut out = Vec::new();
        out.extend_from_slice(b"FORM");
        out.extend_from_slice(&u32::try_from(body.len()).expect("fits").to_be_bytes());
        out.extend_from_slice(&body);
        out
    }

    /// How many times `needle` occurs in `haystack` — a byte check of the
    /// saved file, independent of lofty's reading of it.
    fn occurrences(haystack: &[u8], needle: &[u8]) -> usize {
        haystack
            .windows(needle.len())
            .filter(|window| *window == needle)
            .count()
    }

    /// One write made to a file by path, for the table below.
    type FileWrite = fn(&Path);

    /// Nothing is left in `dir` but `name`: no temporary copy stays behind,
    /// whether the save went ahead or was refused.
    fn assert_only_the_file_is_there(dir: &Path, name: &str) {
        let names: Vec<String> = std::fs::read_dir(dir)
            .expect("list")
            .map(|entry| {
                entry
                    .expect("entry")
                    .file_name()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        assert_eq!(names, [name.to_string()]);
    }

    /// A function building an untagged file's bytes.
    type Fixture = fn() -> Vec<u8>;

    /// The three kinds of write the review named, each unrelated to the
    /// language: a title-only `write_tags`, `write_replaygain_tags`, and a
    /// registry write (the registry path saves the file separately from
    /// `write_tags`).
    fn unrelated_writes() -> [(&'static str, FileWrite); 3] {
        fn title(path: &Path) {
            write_tags(path, &[(CommonTag::Title, "Changed Title".into())]).expect("title write");
        }
        fn replaygain(path: &Path) {
            let result = meedya_fingerprint::ReplayGainResult {
                integrated_loudness: -14.2,
                true_peak: 0.933,
                gain_db: -3.8,
                reference_level: -18.0,
            };
            write_replaygain_tags(path, &result, None).expect("ReplayGain write");
        }
        fn registry(path: &Path) {
            let item_json = serde_json::json!({
                "wrapperType": "track",
                "trackId": 123,
                "kind": "song",
                "trackName": "Hello",
                "collectionName": "Album",
                "artistName": "Artist",
            });
            let item = PlatformItem::itunes_store_track(&item_json).expect("an iTunes item");
            let written = write_registry_tags(path, TagRegistry::bundled(), &item, TagScope::Track)
                .expect("registry write");
            assert!(written > 0, "the registry wrote nothing");
        }
        [
            ("title-only write_tags", title),
            ("write_replaygain_tags", replaygain),
            ("write_registry_tags", registry),
        ]
    }

    const THREE_LANGUAGES: &str = "pt-BR\0ger\0zh-Hant";

    #[test]
    fn three_languages_survive_every_later_write_on_mp3_wav_and_aiff() {
        let fixtures: [(&str, Fixture); 3] = [
            ("mp3", minimal_untagged_mp3),
            ("wav", minimal_untagged_wav),
            ("aiff", minimal_untagged_aiff),
        ];
        for (extension, fixture) in fixtures {
            for (write_name, unrelated_write) in unrelated_writes() {
                let dir = tempfile::tempdir().expect("tempdir");
                let path = dir.path().join(format!("f.{extension}"));
                std::fs::write(&path, fixture()).expect("write fixture");
                write_tags(&path, &[(CommonTag::Language, THREE_LANGUAGES.into())])
                    .expect("three languages");
                unrelated_write(&path);

                let read_back = read_tags(&path).expect("read_tags");
                assert_eq!(
                    read_back.get(&CommonTag::Language).map(Vec::as_slice),
                    Some(["por", "deu", "zho"].map(String::from).as_slice()),
                    "{extension} after {write_name}: every language, in order"
                );
                let bytes = std::fs::read(&path).expect("read file");
                assert_eq!(
                    occurrences(&bytes, b"TLAN"),
                    1,
                    "{extension} after {write_name}: exactly one TLAN frame in the saved file"
                );
            }
        }
    }

    #[test]
    fn gather_languages_before_saving_joins_the_items_lofty_splits_on_reading() {
        // What lofty hands back for a file whose one TLAN frame lists
        // three languages: three items. The helper makes them one again.
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("f.mp3");
        std::fs::write(&path, minimal_untagged_mp3()).expect("write fixture");
        write_tags(&path, &[(CommonTag::Language, THREE_LANGUAGES.into())]).expect("write");
        let mut tagged_file = Probe::open(&path).expect("open").read().expect("read");
        let items = |tagged_file: &TaggedFile| -> Vec<String> {
            tagged_file
                .tag(TagType::Id3v2)
                .expect("an ID3v2 tag")
                .get_strings(&ItemKey::Language)
                .map(str::to_string)
                .collect()
        };
        assert_eq!(items(&tagged_file), ["por", "deu", "zho"]);
        gather_languages_before_saving(&mut tagged_file);
        assert_eq!(items(&tagged_file), ["por\0deu\0zho"]);
        // A second run changes nothing.
        gather_languages_before_saving(&mut tagged_file);
        assert_eq!(items(&tagged_file), ["por\0deu\0zho"]);
    }

    /// The language atoms of a saved MP4 file, read through lofty's own
    /// MP4 type: one inner list per `----:com.apple.iTunes:LANGUAGE` atom,
    /// holding that atom's text values in order.
    fn mp4_language_atoms(path: &Path) -> Vec<Vec<String>> {
        // mp4ameta hands back every text value of the `LANGUAGE` atom(s) in
        // order; how many atoms hold them is checked by counting the name in
        // the file's bytes where a test cares.
        let values = mp4_languages(path).expect("an MP4 file");
        if values.is_empty() {
            Vec::new()
        } else {
            vec![values]
        }
    }

    #[test]
    fn mp4_languages_are_one_atom_holding_one_data_atom_each() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("f.m4a");
        std::fs::write(&path, minimal_untagged_m4a()).expect("write fixture");
        write_tags(&path, &[(CommonTag::Language, THREE_LANGUAGES.into())]).expect("write");
        // One atom, three values, the primary language first — the form
        // iTunes and mutagen write, and the one ffprobe takes its first
        // value from (revision 5 wrote three atoms, and ffprobe showed the
        // LAST language).
        assert_eq!(
            mp4_language_atoms(&path),
            [vec!["pt-BR".to_string(), "de".into(), "zh-Hant".into()]]
        );
        assert_eq!(
            occurrences(&std::fs::read(&path).expect("read"), b"LANGUAGE"),
            1
        );
        assert_eq!(
            read_tags(&path).expect("read").get(&CommonTag::Language),
            Some(&vec!["pt-BR".to_string(), "de".into(), "zh-Hant".into()])
        );
    }

    #[test]
    fn mp4_languages_survive_every_later_write() {
        let writes = unrelated_writes();
        for (write_name, unrelated_write) in writes {
            let dir = tempfile::tempdir().expect("tempdir");
            let path = dir.path().join("f.m4a");
            std::fs::write(&path, minimal_untagged_m4a()).expect("write fixture");
            write_tags(&path, &[(CommonTag::Language, THREE_LANGUAGES.into())]).expect("write");
            unrelated_write(&path);
            assert_eq!(
                mp4_language_atoms(&path),
                [vec!["pt-BR".to_string(), "de".into(), "zh-Hant".into()]],
                "after {write_name}"
            );
        }
    }

    #[test]
    fn mp4_language_atom_written_by_another_tool_is_read_whole_and_kept() {
        // The usual form, as another tool writes it: ONE atom, several
        // `data` atoms. Built with lofty's own `Ilst` (bypassing this
        // crate), the same shape mutagen and mp4ameta produce. Before the
        // fix `read_tags` saw only `en`, and the title write below
        // deleted `fr` and `de` from the file.
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("f.m4a");
        std::fs::write(&path, minimal_untagged_m4a()).expect("write fixture");
        let ident = FreeformIdent::new_static(ITUNES_NAMESPACE, "LANGUAGE");
        let mut tag = mp4ameta::Tag::default();
        for value in ["en", "fr", "de"] {
            tag.add_data(ident, Data::Utf8(value.to_owned()));
        }
        tag.write_to_path(&path).expect("save");

        let three = vec!["en".to_string(), "fr".into(), "de".into()];
        assert_eq!(
            read_tags(&path).expect("read").get(&CommonTag::Language),
            Some(&three)
        );
        write_tags(&path, &[(CommonTag::Title, "Changed Title".into())]).expect("title");
        assert_eq!(mp4_language_atoms(&path), std::slice::from_ref(&three));
        assert_eq!(
            read_tags(&path).expect("read").get(&CommonTag::Language),
            Some(&three)
        );
    }

    #[test]
    fn mp4_file_with_one_language_atom_per_value_is_read_whole_and_kept_on_save() {
        // The form revision 5 wrote: a format-neutral `Tag` with one
        // language item per value, saved as it was — one atom per value.
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("f.m4a");
        std::fs::write(&path, minimal_untagged_m4a()).expect("write fixture");
        let mut tag = Tag::new(TagType::Mp4Ilst);
        for value in ["en", "fr", "de"] {
            tag.push(TagItem::new(
                ItemKey::Language,
                ItemValue::Text(value.into()),
            ));
        }
        tag.save_to_path(&path, WriteOptions::default())
            .expect("save");
        assert_eq!(
            occurrences(&std::fs::read(&path).expect("read"), b"LANGUAGE"),
            3,
            "the old form: three atoms"
        );

        let three = vec!["en".to_string(), "fr".into(), "de".into()];
        assert_eq!(
            read_tags(&path).expect("read").get(&CommonTag::Language),
            Some(&three)
        );
        // A save that is not about the language leaves its atoms exactly as
        // they were (the saving route changes only what is asked for), so
        // every value is still there, in the same order. (Before the route
        // was changed they were gathered into one atom.)
        write_tags(&path, &[(CommonTag::Title, "Changed Title".into())]).expect("title");
        assert_eq!(mp4_language_atoms(&path), std::slice::from_ref(&three));
        assert_eq!(
            read_tags(&path).expect("read").get(&CommonTag::Language),
            Some(&three)
        );
    }

    // ------------------------------------------------------------------
    // A file that ALREADY holds one TLAN frame per language (stand-in
    // review of revision 6). This crate wrote files that way before
    // revision 6, and `meedya-tags-extended`'s `TagFile::save` still does
    // (#100). lofty reads only the last such frame, and the next save here
    // deleted the others — reproduced on the reviewer's real MP3, WAV and
    // AIFF files (split with `TagFile::save` itself) before the fix.
    // ------------------------------------------------------------------

    /// Writes three languages to a fresh file, then splits them into three
    /// `TLAN` frames the way `TagFile::save` does: lofty reads the one
    /// frame as three items and saves one frame per item. (Done here with
    /// lofty 0.22 directly, which splits exactly as `TagFile::save`'s lofty
    /// 0.21 does, because this crate cannot depend on
    /// `meedya-tags-extended` without changing the workspace lock file;
    /// the real `TagFile::save` was used on the reviewer's files.)
    fn file_with_three_tlan_frames(
        dir: &Path,
        extension: &str,
        fixture: Fixture,
    ) -> std::path::PathBuf {
        file_with_split_tlan_frames(dir, extension, fixture, THREE_LANGUAGES)
    }

    /// The same, for any `languages` (null-separated): one `TLAN` frame per
    /// language.
    fn file_with_split_tlan_frames(
        dir: &Path,
        extension: &str,
        fixture: Fixture,
        languages: &str,
    ) -> std::path::PathBuf {
        let path = dir.join(format!("split.{extension}"));
        std::fs::write(&path, fixture()).expect("write fixture");
        write_tags(&path, &[(CommonTag::Language, languages.into())]).expect("write");
        let tagged_file = Probe::open(&path).expect("open").read().expect("read");
        tagged_file
            .save_to_path(&path, WriteOptions::default())
            .expect("split save");
        let bytes = std::fs::read(&path).expect("read");
        assert_eq!(
            occurrences(&bytes, b"TLAN"),
            languages.split('\0').count(),
            "{extension}: one frame per language"
        );
        path
    }

    #[test]
    fn languages_split_into_several_tlan_frames_survive_every_later_write() {
        let fixtures: [(&str, Fixture); 3] = [
            ("mp3", minimal_untagged_mp3),
            ("wav", minimal_untagged_wav),
            ("aiff", minimal_untagged_aiff),
        ];
        let three = ["por", "deu", "zho"].map(String::from);
        for (extension, fixture) in fixtures {
            for (write_name, unrelated_write) in unrelated_writes() {
                let dir = tempfile::tempdir().expect("tempdir");
                let path = file_with_three_tlan_frames(dir.path(), extension, fixture);
                // lofty alone sees only the last frame…
                assert_eq!(languages_of(&path, TagType::Id3v2), ["zho"], "{extension}");
                // …`read_tags` returns every frame's language, in order.
                assert_eq!(
                    read_tags(&path).expect("read")[&CommonTag::Language],
                    three,
                    "{extension}: read_tags"
                );

                unrelated_write(&path);

                assert_eq!(
                    read_tags(&path).expect("read")[&CommonTag::Language],
                    three,
                    "{extension} after {write_name}: every language, in order"
                );
                assert_eq!(
                    occurrences(&std::fs::read(&path).expect("read"), b"TLAN"),
                    1,
                    "{extension} after {write_name}: merged into one frame"
                );
            }
        }
    }

    #[test]
    fn split_languages_carried_back_unchanged_are_kept_whole() {
        // Read, change the title, write the languages back as read: they
        // are unchanged (all three, as `read_tags` returns them), and the
        // save merges them into one frame.
        let dir = tempfile::tempdir().expect("tempdir");
        let path = file_with_three_tlan_frames(dir.path(), "mp3", minimal_untagged_mp3);
        change_title_and_write_back(&path).expect("write");
        let after = read_tags(&path).expect("read");
        assert_eq!(after[&CommonTag::Title], ["New Title"]);
        assert_eq!(after[&CommonTag::Language], ["por", "deu", "zho"]);
        assert_eq!(
            occurrences(&std::fs::read(&path).expect("read"), b"TLAN"),
            1
        );
    }

    // ------------------------------------------------------------------
    // The two public steps for a caller saving its own lofty `TaggedFile`
    // (Codex's review of revisions 5–7): recovering the file's languages
    // straight after reading, and gathering them just before saving. One
    // combined helper, called before saving, used to read the languages
    // from the disk again and put them back over the caller's own change.
    // ------------------------------------------------------------------

    /// What a caller does: read the file (an MP3 holding `eng` and `fra` in
    /// one `TLAN` frame each), recover its languages straight away, make
    /// `change`, gather the languages, save. Returns the saved file's path.
    fn read_change_and_save(dir: &Path, change: impl FnOnce(&mut Tag)) -> std::path::PathBuf {
        let path = file_with_split_tlan_frames(dir, "mp3", minimal_untagged_mp3, "eng\0fra");
        let mut tagged_file = Probe::open(&path).expect("open").read().expect("read");
        recover_languages_after_reading(&mut tagged_file, &path).expect("readable");
        assert_eq!(
            tagged_file
                .tag(TagType::Id3v2)
                .expect("an ID3v2 tag")
                .get_strings(&ItemKey::Language)
                .collect::<Vec<_>>(),
            ["eng", "fra"],
            "both languages recovered before the change"
        );
        change(tagged_file.tag_mut(TagType::Id3v2).expect("an ID3v2 tag"));
        gather_languages_before_saving(&mut tagged_file);
        tagged_file
            .save_to_path(&path, WriteOptions::default())
            .expect("save");
        path
    }

    #[test]
    fn a_language_replaced_by_the_caller_is_saved_as_replaced() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = read_change_and_save(dir.path(), |tag| {
            tag.remove_key(&ItemKey::Language);
            tag.insert_text(ItemKey::Language, "deu".into());
        });
        assert_eq!(
            read_tags(&path).expect("read")[&CommonTag::Language],
            ["deu"]
        );
        assert_eq!(
            occurrences(&std::fs::read(&path).expect("read"), b"TLAN"),
            1
        );
    }

    #[test]
    fn a_language_deleted_by_the_caller_stays_deleted() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = read_change_and_save(dir.path(), |tag| {
            tag.remove_key(&ItemKey::Language);
        });
        assert_eq!(
            read_tags(&path).expect("read").get(&CommonTag::Language),
            None
        );
        assert_eq!(
            occurrences(&std::fs::read(&path).expect("read"), b"TLAN"),
            0
        );
    }

    #[test]
    fn languages_the_caller_did_not_touch_are_all_kept() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = read_change_and_save(dir.path(), |tag| {
            tag.set_title("Changed Title".into());
        });
        let after = read_tags(&path).expect("read");
        assert_eq!(after[&CommonTag::Title], ["Changed Title"]);
        assert_eq!(after[&CommonTag::Language], ["eng", "fra"]);
        assert_eq!(
            occurrences(&std::fs::read(&path).expect("read"), b"TLAN"),
            1
        );
    }

    #[test]
    fn write_tags_recovers_split_languages_before_the_edit_not_after() {
        // Pins the order inside `edit_and_save`: step 1 (recovering the
        // file's languages) must come straight after reading, before the
        // edit. Moved after the edit, it puts `eng` and `fra` back over the
        // `deu` asked for — and before this test (the stand-in review of
        // revision 8, M10) nothing noticed. Each of the three formats.
        let fixtures: [(&str, Fixture); 3] = [
            ("mp3", minimal_untagged_mp3),
            ("wav", minimal_untagged_wav),
            ("aiff", minimal_untagged_aiff),
        ];
        for (extension, fixture) in fixtures {
            let dir = tempfile::tempdir().expect("tempdir");
            let path = file_with_split_tlan_frames(dir.path(), extension, fixture, "eng\0fra");
            write_tags(&path, &[(CommonTag::Language, "deu".into())]).expect("write");
            assert_eq!(
                read_tags(&path).expect("read")[&CommonTag::Language],
                ["deu"],
                "{extension}: the language asked for, and only it"
            );
            assert_eq!(
                occurrences(&std::fs::read(&path).expect("read"), b"TLAN"),
                1,
                "{extension}"
            );
        }
    }

    #[test]
    fn gathering_never_reads_the_file() {
        // Step 2 on a file whose frames are split, WITHOUT step 1: it
        // gathers only what lofty read (the last frame), and never goes
        // back to the disk — so it cannot undo a change either. (Leaving
        // out step 1 is how languages get lost; that is why the doc
        // comments put it straight after reading.)
        let dir = tempfile::tempdir().expect("tempdir");
        let path = file_with_split_tlan_frames(dir.path(), "mp3", minimal_untagged_mp3, "eng\0fra");
        let mut tagged_file = Probe::open(&path).expect("open").read().expect("read");
        gather_languages_before_saving(&mut tagged_file);
        assert_eq!(
            tagged_file
                .tag(TagType::Id3v2)
                .expect("an ID3v2 tag")
                .get_strings(&ItemKey::Language)
                .collect::<Vec<_>>(),
            ["fra"]
        );
    }

    #[test]
    fn empty_language_frames_are_passed_over_as_lofty_passes_over_them() {
        // Codex's review of revision 11, finding 2: a language frame with
        // nothing in it is passed over when the frames are merged, because
        // lofty passes over it. Checked on a real MP3 whose ID3v2.3 tag
        // holds `eng`, an empty `TLAN`, `fra` and another empty one: lofty
        // alone reads `fra`; reading gives both, and a title-only write
        // keeps both, in one frame.
        let frame = |text: &[u8]| {
            let mut out = b"TLAN".to_vec();
            let size = if text.is_empty() { 0 } else { text.len() + 1 };
            out.extend_from_slice(&u32::try_from(size).expect("fits").to_be_bytes());
            out.extend_from_slice(&[0, 0]);
            if !text.is_empty() {
                out.push(0); // Latin-1
                out.extend_from_slice(text);
            }
            out
        };
        let mut body: Vec<u8> = [&b"eng"[..], b"", b"fra", b""]
            .iter()
            .flat_map(|text| frame(text))
            .collect();
        body.extend_from_slice(&[0u8; 16]);
        let mut bytes = b"ID3".to_vec();
        bytes.extend_from_slice(&[3, 0, 0, 0, 0, 0, u8::try_from(body.len()).expect("fits")]);
        bytes.extend(body);
        bytes.extend(minimal_untagged_mp3());
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("empty-frames.mp3");
        std::fs::write(&path, bytes).expect("write fixture");
        assert_eq!(languages_of(&path, TagType::Id3v2), ["fra"], "lofty alone");
        assert_eq!(
            read_tags(&path).expect("read")[&CommonTag::Language],
            ["eng", "fra"]
        );
        write_tags(&path, &[(CommonTag::Title, "Changed Title".into())]).expect("title write");
        let after = read_tags(&path).expect("read");
        assert_eq!(after[&CommonTag::Title], ["Changed Title"]);
        assert_eq!(after[&CommonTag::Language], ["eng", "fra"]);
        assert_eq!(
            occurrences(&std::fs::read(&path).expect("read"), b"TLAN"),
            1
        );
    }

    /// An MP3 whose ID3v2 tag (version `major`, 3 or 4) holds one Latin-1
    /// language frame per value in `values`, each named `TLA` followed by a
    /// zero byte — ID3v2.2's name in a four-byte frame header, which lofty
    /// reads as `TLAN` in an ID3v2.3 tag but not in an ID3v2.4 one. (Every
    /// size here is below 128, where the plain and synchsafe forms agree.)
    fn mp3_with_tla_frames(dir: &Path, major: u8, values: &[&[u8]]) -> std::path::PathBuf {
        let frame = |text: &[u8]| {
            let mut out = b"TLA\0".to_vec();
            out.extend_from_slice(&u32::try_from(text.len() + 1).expect("fits").to_be_bytes());
            out.extend_from_slice(&[0, 0, 0]);
            out.extend_from_slice(text);
            out
        };
        let mut body: Vec<u8> = values.iter().flat_map(|value| frame(value)).collect();
        body.extend_from_slice(&[0u8; 16]);
        let mut bytes = b"ID3".to_vec();
        bytes.extend_from_slice(&[major, 0, 0]);
        bytes.extend_from_slice(&[0, 0, 0, u8::try_from(body.len()).expect("fits")]);
        bytes.extend(body);
        bytes.extend(minimal_untagged_mp3());
        let path = dir.join("tla.mp3");
        std::fs::write(&path, bytes).expect("write fixture");
        path
    }

    #[test]
    fn two_v2_3_tla_frames_survive_an_unrelated_write() {
        // Codex's review of revisions 5–7: only frames named `TLAN` were
        // looked for, so this file — two `TLA\0` frames, `eng` and `fra`,
        // in an ID3v2.3 tag — was let through, and a title-only write kept
        // `fra` alone (reproduced before the fix).
        let dir = tempfile::tempdir().expect("tempdir");
        let path = mp3_with_tla_frames(dir.path(), 3, &[b"eng", b"fra"]);
        assert_eq!(
            languages_of(&path, TagType::Id3v2),
            ["fra"],
            "lofty alone sees the last frame only"
        );
        assert_eq!(
            read_tags(&path).expect("read")[&CommonTag::Language],
            ["eng", "fra"]
        );

        write_tags(&path, &[(CommonTag::Title, "Changed Title".into())]).expect("title write");

        let after = read_tags(&path).expect("read");
        assert_eq!(after[&CommonTag::Title], ["Changed Title"]);
        assert_eq!(after[&CommonTag::Language], ["eng", "fra"]);
        // Saved as one frame of the current name, holding both.
        let bytes = std::fs::read(&path).expect("read");
        assert_eq!(occurrences(&bytes, b"TLAN"), 1);
        assert_eq!(occurrences(&bytes, b"TLA\0"), 0);
    }

    #[test]
    fn a_v2_4_tla_frame_refuses_the_write_and_leaves_the_file_as_it_was() {
        // In an ID3v2.4 tag lofty does not read a `TLA\0` frame as a
        // language, but mutagen does, and lofty's save would turn it into
        // an ordinary text frame (`TXXX:TLA`) — measured on a real file
        // before this was refused. Refused, even as the only such frame.
        let dir = tempfile::tempdir().expect("tempdir");
        let path = mp3_with_tla_frames(dir.path(), 4, &[b"eng"]);
        let before = std::fs::read(&path).expect("read");
        let message = match write_tags(&path, &[(CommonTag::Title, "T".into())]) {
            Err(MetadataError::WriteError(message)) => message,
            other => panic!("expected a refusal, got {other:?}"),
        };
        assert!(message.contains("inside an ID3v2.4 tag"), "{message}");
        assert!(message.contains("Nothing was written"), "{message}");
        assert_eq!(std::fs::read(&path).expect("read"), before);
    }

    /// One small ID3v2.4 tag holding a Latin-1 `TLAN` frame per value
    /// (every size here is below 128, where plain and synchsafe agree).
    fn id3v2_4_tag_of_languages(values: &[&[u8]]) -> Vec<u8> {
        let mut body = Vec::new();
        for value in values {
            body.extend_from_slice(b"TLAN");
            body.extend_from_slice(&[0, 0, 0, u8::try_from(value.len() + 1).expect("fits")]);
            body.extend_from_slice(&[0, 0, 0]);
            body.extend_from_slice(value);
        }
        let mut tag = b"ID3\x04\x00\x00".to_vec();
        tag.extend_from_slice(&[0, 0, 0, u8::try_from(body.len()).expect("fits")]);
        tag.extend(body);
        tag
    }

    /// A copy of the real test file `name` from `testdata/id3/`
    /// (`make_id3_fixtures.py` there makes them), in `dir`.
    fn real_id3_file(dir: &Path, name: &str) -> std::path::PathBuf {
        let source = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("testdata/id3")
            .join(name);
        let path = dir.join(name);
        std::fs::copy(&source, &path).expect("copy the test file");
        path
    }

    #[test]
    fn a_language_frame_in_just_one_of_two_id3_tags_or_chunks_refuses_the_write() {
        // The stand-in review of revision 9's three files (M2), on real
        // audio: a language frame only in the SECOND of two tags (a write of
        // `deu` used to report success while the file kept `eng`); the
        // languages split over two frames in the second tag (a title-only
        // write used to leave mutagen reading `fra` alone); and a WAV file
        // whose language is only in its second ID3 chunk. Each refused, the
        // file byte for byte as it was - a language write and a title-only
        // write alike.
        for name in [
            "two-tags-lang-in-second.mp3",
            "two-tags-split-in-second.mp3",
            "two-chunks-lang-in-second.wav",
        ] {
            for tags in [
                vec![(CommonTag::Language, "deu".to_string())],
                vec![(CommonTag::Title, "T".to_string())],
            ] {
                let dir = tempfile::tempdir().expect("tempdir");
                let path = real_id3_file(dir.path(), name);
                let before = std::fs::read(&path).expect("read");
                let message = match write_tags(&path, &tags) {
                    Err(MetadataError::WriteError(message)) => message,
                    other => panic!("{name} {tags:?}: expected a refusal, got {other:?}"),
                };
                assert!(message.contains("has 2 separate ID3v2 tags"), "{message}");
                assert!(message.contains("in 1 of them"), "{message}");
                assert!(message.contains("Nothing was written"), "{message}");
                assert_eq!(std::fs::read(&path).expect("read"), before, "{name}");
                assert_only_the_file_is_there(dir.path(), name);
            }
        }
    }

    #[test]
    fn one_id3_tag_with_a_v1_tail_an_ape_tag_or_padding_is_still_written() {
        // Still ONE ID3v2 tag: an ID3v1 tail or an APE tag at the end of the
        // file, and padding inside the tag, are not a second tag.
        for (name, languages) in [
            ("one-tag-split-v1.mp3", &["eng", "fra"][..]),
            ("one-tag-split-ape.mp3", &["eng", "fra"][..]),
            ("one-tag-padded.mp3", &["eng"][..]),
        ] {
            let dir = tempfile::tempdir().expect("tempdir");
            let path = real_id3_file(dir.path(), name);
            write_tags(&path, &[(CommonTag::Title, "T".into())])
                .unwrap_or_else(|e| panic!("{name}: {e}"));
            let read = read_tags(&path).expect("read");
            assert_eq!(read[&CommonTag::Title], ["T"], "{name}");
            assert_eq!(read[&CommonTag::Language], languages, "{name}");
        }
    }

    #[test]
    fn language_frames_in_two_id3_tags_or_chunks_refuse_every_write() {
        // The stand-in review of revision 8: a WAV file with an `id3 `
        // chunk (`eng`) and an `ID3 ` chunk (`fra`) — mutagen read `eng`,
        // then `fra, eng` after one title write, and the two chunks kept
        // swapping — and an MP3 file with two tags one after the other.
        // lofty rewrites only one of them, so the merge left languages in
        // two places. Now refused, the file untouched, whatever the write.
        let mut wav = minimal_untagged_wav();
        for (name, value) in [(b"id3 ", b"eng"), (b"ID3 ", b"fra")] {
            let tag = id3v2_4_tag_of_languages(&[value]);
            wav.extend_from_slice(name);
            wav.extend_from_slice(&u32::try_from(tag.len()).expect("fits").to_le_bytes());
            wav.extend(tag);
        }
        let riff_size = u32::try_from(wav.len() - 8).expect("fits");
        wav[4..8].copy_from_slice(&riff_size.to_le_bytes());
        let mut mp3 = id3v2_4_tag_of_languages(&[b"eng"]);
        mp3.extend(id3v2_4_tag_of_languages(&[b"fra"]));
        mp3.extend(minimal_untagged_mp3());

        for (name, bytes) in [("two-chunks.wav", wav), ("two-tags.mp3", mp3)] {
            let writes: [(&str, Vec<(CommonTag, String)>); 2] = [
                ("title", vec![(CommonTag::Title, "T".into())]),
                ("language", vec![(CommonTag::Language, "deu".into())]),
            ];
            for (write, tags) in writes {
                let dir = tempfile::tempdir().expect("tempdir");
                let path = dir.path().join(name);
                std::fs::write(&path, &bytes).expect("write fixture");
                let message = match write_tags(&path, &tags) {
                    Err(MetadataError::WriteError(message)) => message,
                    other => panic!("{name}, {write}: expected a refusal, got {other:?}"),
                };
                assert!(message.contains("has 2 separate ID3v2 tags"), "{message}");
                assert!(message.contains("Nothing was written"), "{message}");
                assert_eq!(
                    std::fs::read(&path).expect("read"),
                    bytes,
                    "{name}, {write}"
                );
            }
        }
    }

    #[test]
    fn several_tlan_frames_that_cannot_be_read_refuse_the_write() {
        // An MP3 whose ID3v2.4 tag is marked "unsynchronised" (an old
        // encoding lofty undoes but `id3v2_language_frames` does not) and
        // holds two TLAN frames: lofty reads only `fra`, so saving would
        // delete `eng`. The write is refused and the file left untouched.
        let frame = |text: &[u8]| {
            let mut out = b"TLAN".to_vec();
            out.extend_from_slice(&[0, 0, 0, u8::try_from(text.len() + 1).expect("fits")]);
            out.extend_from_slice(&[0, 0, 3]);
            out.extend_from_slice(text);
            out
        };
        let body = [frame(b"eng"), frame(b"fra"), vec![0u8; 8]].concat();
        let mut bytes = b"ID3\x04\x00\x80".to_vec();
        bytes.extend_from_slice(&[0, 0, 0, u8::try_from(body.len()).expect("fits")]);
        bytes.extend(body);
        bytes.extend(minimal_untagged_mp3());

        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("unsync.mp3");
        std::fs::write(&path, &bytes).expect("write fixture");
        assert_eq!(
            languages_of(&path, TagType::Id3v2),
            ["fra"],
            "lofty sees one"
        );

        let result = write_tags(&path, &[(CommonTag::Title, "T".into())]);
        let message = match result {
            Err(MetadataError::WriteError(message)) => message,
            other => panic!("expected a refusal, got {other:?}"),
        };
        assert!(message.contains("unsynchronised"), "{message}");
        assert!(message.contains("Nothing was written"), "{message}");
        assert_eq!(std::fs::read(&path).expect("read"), bytes);
        // Reading still works: it reports what lofty reads.
        assert_eq!(
            read_tags(&path).expect("read")[&CommonTag::Language],
            ["fra"]
        );
    }

    // ------------------------------------------------------------------
    // Several `Language` entries in one call (stand-in review of
    // revision 5): each used to replace the one before, keeping the last.
    // ------------------------------------------------------------------

    #[test]
    fn several_language_entries_in_one_call_are_all_written_in_order() {
        let entries = [
            (CommonTag::Language, "pt-BR".to_string()),
            (CommonTag::Title, "Fixture Title".to_string()),
            (CommonTag::Language, "ger\0fr-CA".to_string()),
            (CommonTag::Language, "zh-Hant".to_string()),
        ];
        let fixtures: [(&str, Vec<u8>, &[&str]); 5] = [
            (
                "a.mp3",
                minimal_untagged_mp3(),
                &["por", "deu", "fra", "zho"],
            ),
            (
                "b.flac",
                minimal_untagged_flac(),
                &["pt-BR", "de", "fr-CA", "zh-Hant"],
            ),
            (
                "c.opus",
                minimal_untagged_opus(),
                &["pt-BR", "de", "fr-CA", "zh-Hant"],
            ),
            (
                "d.m4a",
                minimal_untagged_m4a(),
                &["pt-BR", "de", "fr-CA", "zh-Hant"],
            ),
            (
                "e.wv",
                minimal_untagged_wavpack(),
                &["pt-BR\0de\0fr-CA\0zh-Hant"],
            ),
        ];
        for (name, fixture, expected) in fixtures {
            let dir = tempfile::tempdir().expect("tempdir");
            let path = dir.path().join(name);
            std::fs::write(&path, fixture).expect("write fixture");
            write_tags(&path, &entries).unwrap_or_else(|e| panic!("{name}: {e}"));
            let read_back = read_tags(&path).expect("read");
            assert_eq!(
                read_back.get(&CommonTag::Language).map(Vec::as_slice),
                Some(
                    expected
                        .iter()
                        .map(|s| s.to_string())
                        .collect::<Vec<_>>()
                        .as_slice()
                ),
                "{name}"
            );
            assert_eq!(
                read_back.get(&CommonTag::Title),
                Some(&vec!["Fixture Title".to_string()]),
                "{name}"
            );
        }
    }

    #[test]
    fn one_unrecognised_entry_among_several_refuses_the_whole_call() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("f.flac");
        let fixture = minimal_untagged_flac();
        std::fs::write(&path, &fixture).expect("write fixture");
        let result = write_tags(
            &path,
            &[
                (CommonTag::Language, "eng".into()),
                (CommonTag::Title, "Must Not Be Written".into()),
                (CommonTag::Language, "fra\0zzz".into()),
            ],
        );
        let message = match result {
            Err(e @ MetadataError::UnrecognisedLanguage { .. }) => e.to_string(),
            other => panic!("expected a refusal, got {other:?}"),
        };
        assert!(
            message.contains("in language entry 2 of the 2 given together, value 2 of 2, \"zzz\","),
            "{message}"
        );
        assert_eq!(std::fs::read(&path).expect("read"), fixture);
    }

    // ------------------------------------------------------------------
    // An unchanged value is left alone (stand-in review of revision 5;
    // the rule MeedyaManager adopted, COMPAT-030): reading a file,
    // changing its title and writing every field back must not be refused
    // because another tool wrote a language this crate would not.
    // ------------------------------------------------------------------

    /// A FLAC file whose `LANGUAGE` another tool set to `English` (a
    /// language NAME, which this crate refuses when given as a new value),
    /// written with lofty directly so nothing here checks it.
    fn flac_with_language_english(dir: &Path) -> std::path::PathBuf {
        let path = dir.join("english.flac");
        std::fs::write(&path, minimal_untagged_flac()).expect("write fixture");
        let mut tag = Tag::new(TagType::VorbisComments);
        tag.set_title("Old Title".into());
        tag.push(TagItem::new(
            ItemKey::Language,
            ItemValue::Text("English".into()),
        ));
        tag.save_to_path(&path, WriteOptions::default())
            .expect("save");
        path
    }

    #[test]
    fn an_unchanged_unrecognised_language_does_not_block_the_write() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = flac_with_language_english(dir.path());
        let read_back = read_tags(&path).expect("read");
        let language = read_back[&CommonTag::Language].join("\0");
        assert_eq!(language, "English");

        // Read, change the title, write every field back.
        write_tags(
            &path,
            &[
                (CommonTag::Title, "New Title".into()),
                (CommonTag::Language, language),
            ],
        )
        .expect("an unchanged language must not refuse the write");
        let after = read_tags(&path).expect("read");
        assert_eq!(after[&CommonTag::Title], ["New Title"]);
        // Left exactly as it was — not refused, not converted.
        assert_eq!(after[&CommonTag::Language], ["English"]);
    }

    #[test]
    fn a_changed_unrecognised_language_is_still_refused() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = flac_with_language_english(dir.path());
        let before = std::fs::read(&path).expect("read");
        let result = write_tags(
            &path,
            &[
                (CommonTag::Title, "New Title".into()),
                (CommonTag::Language, "Englisch".into()),
            ],
        );
        assert!(
            matches!(result, Err(MetadataError::UnrecognisedLanguage { .. })),
            "{result:?}"
        );
        assert_eq!(std::fs::read(&path).expect("read"), before);
    }

    #[test]
    fn an_unchanged_value_is_compared_as_read_tags_joins_it() {
        // MP3: another tool's one TLAN frame listing two languages comes
        // back from `read_tags` as two entries; joined with a null
        // character they are the unchanged value, which is left alone —
        // still ONE frame, both languages.
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("f.mp3");
        std::fs::write(&path, minimal_untagged_mp3()).expect("write fixture");
        let mut tag = Tag::new(TagType::Id3v2);
        tag.insert(TagItem::new(
            ItemKey::Language,
            ItemValue::Text("eng\0fra".into()),
        ));
        tag.save_to_path(&path, WriteOptions::default())
            .expect("save");

        let joined = read_tags(&path).expect("read")[&CommonTag::Language].join("\0");
        assert_eq!(joined, "eng\0fra");
        write_tags(
            &path,
            &[
                (CommonTag::Title, "New Title".into()),
                (CommonTag::Language, joined),
            ],
        )
        .expect("unchanged");
        assert_eq!(
            read_tags(&path).expect("read")[&CommonTag::Language],
            ["eng", "fra"]
        );
        assert_eq!(
            occurrences(&std::fs::read(&path).expect("read"), b"TLAN"),
            1
        );

        // The comparison is of the text, not of what it means: FLAC
        // holding `eng` (another tool's old three-letter code) keeps it
        // when `eng` is written back, but `en` — the same language, in
        // canonical form — is a change, and is written.
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("e.flac");
        std::fs::write(&path, minimal_untagged_flac()).expect("write fixture");
        let mut tag = Tag::new(TagType::VorbisComments);
        tag.push(TagItem::new(
            ItemKey::Language,
            ItemValue::Text("eng".into()),
        ));
        tag.save_to_path(&path, WriteOptions::default())
            .expect("save");
        write_tags(&path, &[(CommonTag::Language, "eng".into())]).expect("unchanged");
        assert_eq!(
            read_tags(&path).expect("read")[&CommonTag::Language],
            ["eng"]
        );
        write_tags(&path, &[(CommonTag::Language, "en".into())]).expect("changed");
        assert_eq!(
            read_tags(&path).expect("read")[&CommonTag::Language],
            ["en"]
        );

        // An empty value for a file holding no language is unchanged too.
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("g.flac");
        std::fs::write(&path, minimal_untagged_flac()).expect("write fixture");
        write_tags(
            &path,
            &[
                (CommonTag::Title, "T".into()),
                (CommonTag::Language, String::new()),
            ],
        )
        .expect("an empty value for a file with no language is unchanged");
        assert_eq!(
            read_tags(&path).expect("read").get(&CommonTag::Language),
            None
        );
    }

    // ------------------------------------------------------------------
    // A language `read_tags` found in ANOTHER tag (stand-in review of
    // revision 6). A WAV file holding only a RIFF INFO list, or an MP3
    // holding only an APE tag, has no main (ID3v2) tag; `read_tags` reports
    // the other tag's language, but a write goes into a new ID3v2 tag.
    // Writing the same language back used to count as "unchanged", so the
    // new tag got none and `read_tags` then reported none. Reproduced on the
    // reviewer's real files (`ffmpeg -metadata language=eng` for the WAV)
    // before the fix.
    // ------------------------------------------------------------------

    /// A WAV file whose only tag is a RIFF INFO list naming `language`
    /// (the `ILNG` field ffmpeg writes for `-metadata language=…`).
    fn riff_info_only_wav(dir: &Path, language: &str) -> std::path::PathBuf {
        let path = dir.join("riff.wav");
        std::fs::write(&path, minimal_untagged_wav()).expect("write fixture");
        let mut tag = Tag::new(TagType::RiffInfo);
        tag.set_title("Orig".into());
        tag.insert(TagItem::new(
            ItemKey::Language,
            ItemValue::Text(language.into()),
        ));
        tag.save_to_path(&path, WriteOptions::default())
            .expect("save");
        path
    }

    /// An MP3 file whose only tag is an APE tag naming `language`.
    fn ape_only_mp3(dir: &Path, language: &str) -> std::path::PathBuf {
        let path = dir.join("ape.mp3");
        std::fs::write(&path, minimal_untagged_mp3()).expect("write fixture");
        let mut tag = Tag::new(TagType::Ape);
        tag.set_title("Orig".into());
        tag.insert(TagItem::new(
            ItemKey::Language,
            ItemValue::Text(language.into()),
        ));
        tag.save_to_path(&path, WriteOptions::default())
            .expect("save");
        path
    }

    /// The language values of the file's tag of type `tag_type`, read
    /// with lofty directly.
    fn languages_of(path: &Path, tag_type: TagType) -> Vec<String> {
        let tagged_file = Probe::open(path).expect("open").read().expect("read");
        tagged_file
            .tag(tag_type)
            .map(languages_in)
            .unwrap_or_default()
    }

    /// Read, change the title, write every field back — the round trip a
    /// tag editor makes.
    fn change_title_and_write_back(path: &Path) -> Result<(), MetadataError> {
        let read_back = read_tags(path).expect("read");
        let language = read_back
            .get(&CommonTag::Language)
            .expect("a language to carry back")
            .join("\0");
        write_tags(
            path,
            &[
                (CommonTag::Title, "New Title".into()),
                (CommonTag::Language, language),
            ],
        )
    }

    #[test]
    fn a_language_read_from_another_tag_is_written_into_the_main_tag() {
        type Build = fn(&Path, &str) -> std::path::PathBuf;
        let files: [(&str, Build, TagType); 2] = [
            ("RIFF-INFO-only WAV", riff_info_only_wav, TagType::RiffInfo),
            ("APE-only MP3", ape_only_mp3, TagType::Ape),
        ];
        for (name, build, other_tag) in files {
            let dir = tempfile::tempdir().expect("tempdir");
            let path = build(dir.path(), "eng");
            assert_eq!(
                read_tags(&path).expect("read")[&CommonTag::Language],
                ["eng"],
                "{name}: read from the only tag there is"
            );

            change_title_and_write_back(&path).unwrap_or_else(|e| panic!("{name}: {e}"));

            let after = read_tags(&path).expect("read");
            assert_eq!(after[&CommonTag::Title], ["New Title"], "{name}");
            assert_eq!(
                after.get(&CommonTag::Language).map(Vec::as_slice),
                Some(["eng".to_string()].as_slice()),
                "{name}: the language must still be reported"
            );
            // Written into the new ID3v2 tag, as one TLAN frame…
            assert_eq!(languages_of(&path, TagType::Id3v2), ["eng"], "{name}");
            assert_eq!(
                occurrences(&std::fs::read(&path).expect("read"), b"TLAN"),
                1,
                "{name}"
            );
            // …and the other tag keeps its own.
            assert_eq!(languages_of(&path, other_tag), ["eng"], "{name}");
        }
    }

    #[test]
    fn an_unrecognised_language_read_from_another_tag_is_skipped_not_refused() {
        // `English` (a language name) in the RIFF INFO list: carrying it
        // back is not the caller choosing it, so the write goes ahead; it
        // cannot be written into the ID3v2 tag, so it is not.
        let dir = tempfile::tempdir().expect("tempdir");
        let path = riff_info_only_wav(dir.path(), "English");
        change_title_and_write_back(&path).expect("not refused");
        assert_eq!(
            read_tags(&path).expect("read")[&CommonTag::Title],
            ["New Title"]
        );
        assert!(languages_of(&path, TagType::Id3v2).is_empty());
        assert_eq!(
            occurrences(&std::fs::read(&path).expect("read"), b"TLAN"),
            0
        );
        assert_eq!(languages_of(&path, TagType::RiffInfo), ["English"]);

        // A CHANGED unrecognised value is still refused, file untouched.
        let dir = tempfile::tempdir().expect("tempdir");
        let path = riff_info_only_wav(dir.path(), "English");
        let before = std::fs::read(&path).expect("read");
        let result = write_tags(
            &path,
            &[
                (CommonTag::Title, "New Title".into()),
                (CommonTag::Language, "Englisch".into()),
            ],
        );
        assert!(
            matches!(result, Err(MetadataError::UnrecognisedLanguage { .. })),
            "{result:?}"
        );
        assert_eq!(std::fs::read(&path).expect("read"), before);
    }

    #[test]
    fn a_saved_file_missing_what_was_meant_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("t.flac");
        std::fs::write(&path, include_bytes!("../tests/fixtures/silence.flac")).unwrap();
        write_tags(&path, &[(CommonTag::Title, "There".into())]).unwrap();

        let item = |title: &str| {
            [TagItem::new(
                ItemKey::TrackTitle,
                ItemValue::Text(title.into()),
            )]
        };
        let vorbis = TagType::VorbisComments;
        assert!(confirm_written(&path, vorbis, &item("There")).is_ok());
        assert!(confirm_written(&path, vorbis, &item("Missing")).is_err());
        // Meant for a tag type the file does not have.
        assert!(confirm_written(&path, TagType::Id3v2, &item("There")).is_err());
    }
}
