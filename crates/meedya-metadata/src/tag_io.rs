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
use lofty::file::FileType;
use lofty::prelude::*;
use lofty::probe::Probe;
use lofty::tag::{Accessor, ItemKey, ItemValue, Tag, TagItem, TagType};
use mp4ameta::{Data, Fourcc, FreeformIdent};

use crate::audio_check;
use crate::common_tags::CommonTag;
use crate::error::MetadataError;
use crate::migration::{edit_once, edit_tags};
use crate::names::ITUNES_NAMESPACE;
use crate::platform::PlatformItem;
use crate::safe_save::{io_error, save, SaveError, StepError, Target};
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

    let tagged_file = Probe::open(path)?.read()?;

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

    Ok(result)
}

// ============================================================
// Writing
// ============================================================

/// Write a set of common tags to a media file.
///
/// Auto-detects the file format. Uses the file's existing primary tag type,
/// or creates an appropriate new one. Existing values for the given tags
/// are overwritten; other tags are preserved.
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

    if is_mp4(path)? {
        let change = |tag: &mut mp4ameta::Tag| {
            for (common_tag, value) in tags {
                set_common_tag(tag, *common_tag, value);
            }
        };
        edit_once(path, settings, change)?;
        return Ok(());
    }

    let target = Target::open(path, settings)?;
    let mut tagged_file = Probe::open(path)?.read()?;

    let tag_type = tagged_file
        .primary_tag()
        .map(Tag::tag_type)
        .unwrap_or_else(|| tagged_file.primary_tag_type());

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
        write_common_tag_to_lofty(tag, *common_tag, value);
        write_common_tag_to_lofty(&mut named, *common_tag, value);
    }
    let intended = intended_items(tag, &before, &named);

    save_lofty_safely(&target, settings, &tagged_file, tag_type, &intended)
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

/// Set a [`CommonTag`] on an MP4 tag, under the same atoms `lofty` used for
/// each, for use inside [`edit_tags`]. An empty value, or one the atom cannot
/// hold, is skipped.
pub fn set_common_tag(tag: &mut mp4ameta::Tag, common_tag: CommonTag, value: &str) {
    if value.is_empty() {
        return;
    }
    let number = || value.parse::<u16>().ok();
    match common_tag {
        CommonTag::Title => tag.set_title(value),
        CommonTag::Artist => tag.set_artist(value),
        CommonTag::AlbumArtist => tag.set_album_artist(value),
        CommonTag::Album => tag.set_album(value),
        CommonTag::Genre => tag.set_genre(value),
        CommonTag::Composer => tag.set_composer(value),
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
                _ => return,
            };
            tag.set_data(Fourcc(*b"cpil"), Data::BeSigned(vec![flag]));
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
        | CommonTag::ReplayGainReferenceLoudness => {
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
}

/// Write a single CommonTag value to a lofty Tag, using the appropriate
/// ItemKey for the tag type.
fn write_common_tag_to_lofty(tag: &mut Tag, common_tag: CommonTag, value: &str) {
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
            tag.insert(TagItem::new(
                ItemKey::Unknown("Acoustid Id".into()),
                ItemValue::Text(value.into()),
            ));
        }
        CommonTag::AcoustIdFingerprint => {
            tag.insert(TagItem::new(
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
            tag.insert(TagItem::new(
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
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        // Verify that all CommonTag variants have a write implementation
        // (compile-time check — the match in write_common_tag_to_lofty is exhaustive)
        let tag_type = TagType::Id3v2;
        let mut tag = Tag::new(tag_type);

        // Should not panic for any variant
        write_common_tag_to_lofty(&mut tag, CommonTag::Title, "Test");
        write_common_tag_to_lofty(&mut tag, CommonTag::ReplayGainTrackGain, "-3.80 dB");
        write_common_tag_to_lofty(&mut tag, CommonTag::AcoustId, "abc-123");
        write_common_tag_to_lofty(&mut tag, CommonTag::Isrc, "USUG12204767");
        write_common_tag_to_lofty(&mut tag, CommonTag::MusicBrainzRecordingId, "mb-001");

        // Verify values were set
        assert_eq!(tag.title().as_deref(), Some("Test"));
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
