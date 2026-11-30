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
use lofty::tag::{Accessor, ItemKey, ItemValue, Tag, TagItem};
use mp4ameta::{Data, Fourcc, FreeformIdent};

use crate::common_tags::CommonTag;
use crate::error::MetadataError;
use crate::migration::write_migrating;
use crate::names::ITUNES_NAMESPACE;
use crate::safe_save::{replace_file, StepError};
use crate::tag_registry::{TagRegistry, TagScope};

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
/// MP4 files are written with `mp4ameta`, never re-saved through `lofty`, so
/// no other value is lost, merged or re-typed; an empty value is skipped, and
/// old tag names are handled by [`write_migrating`]. Every format is saved to
/// a temporary copy that replaces the file only once it reads back.
pub fn write_tags(path: &Path, tags: &[(CommonTag, String)]) -> Result<(), MetadataError> {
    if !path.exists() {
        return Err(MetadataError::FileNotFound(path.display().to_string()));
    }

    if is_mp4(path)? {
        let mut tag = read_mp4(path)?;
        for (common_tag, value) in tags {
            write_common_tag_to_mp4(&mut tag, *common_tag, value);
        }
        write_migrating(&mut tag, path)?;
        return Ok(());
    }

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

    for (common_tag, value) in tags {
        write_common_tag_to_lofty(tag, *common_tag, value);
    }

    save_lofty_safely(path, &tagged_file)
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

/// Write tags driven by a TagRegistry and a JSON source document.
///
/// Iterates tag definitions in the given scope, extracts values from
/// the JSON source using each definition's paths, and writes the converted
/// values to the file's freeform atoms. Entries with `auto_write = false`
/// are skipped.
///
/// The freeform names are meant for MP4 files, which are written with
/// `mp4ameta` as [`write_tags`] describes; only there does an entry's
/// `writes_standard` set the album artist. No naming has been agreed for
/// other formats: they get what they got before.
///
/// Returns the number of entries that had a value.
pub fn write_registry_tags(
    path: &Path,
    registry: &TagRegistry,
    json_source: &serde_json::Value,
    scope: TagScope,
) -> Result<usize, MetadataError> {
    if !path.exists() {
        return Err(MetadataError::FileNotFound(path.display().to_string()));
    }

    let defs = match scope {
        TagScope::Album => &registry.album_tags,
        TagScope::Track => &registry.track_tags,
    };
    let values: Vec<_> = defs
        .iter()
        .filter(|d| d.auto_write)
        .filter_map(|d| d.value_from(json_source).map(|v| (d, v)))
        .collect();
    let count = values.len();

    if is_mp4(path)? {
        let mut tag = read_mp4(path)?;
        for (def, value) in values {
            for atom in &def.atoms {
                tag.set_data(
                    FreeformIdent::new_borrowed(&atom.namespace, &atom.name),
                    Data::Utf8(value.clone()),
                );
            }
            if def.writes_standard.is_some() {
                tag.set_album_artist(value);
            }
        }
        write_migrating(&mut tag, path)?;
        return Ok(count);
    }

    let mut tagged_file = Probe::open(path)?.read()?;

    let tag_type = tagged_file
        .primary_tag()
        .map(Tag::tag_type)
        .unwrap_or_else(|| tagged_file.primary_tag_type());

    if tagged_file.tag(tag_type).is_none() {
        tagged_file.insert_tag(Tag::new(tag_type));
    }

    let tag = tagged_file.tag_mut(tag_type).unwrap();

    for (def, value) in values {
        for atom in &def.atoms {
            // Write as a custom/freeform item with the full namespace
            let key = ItemKey::Unknown(format!("{}:{}", atom.namespace, atom.name));
            tag.insert(TagItem::new(key, ItemValue::Text(value.clone())));
        }
    }

    save_lofty_safely(path, &tagged_file)?;
    Ok(count)
}

// ============================================================
// Internal helpers
// ============================================================

/// Whether the file's content (not its name) says it is MP4.
fn is_mp4(path: &Path) -> Result<bool, MetadataError> {
    Ok(Probe::open(path)?.guess_file_type()?.file_type() == Some(FileType::Mp4))
}

fn read_mp4(path: &Path) -> Result<mp4ameta::Tag, MetadataError> {
    mp4ameta::Tag::read_from_path(path)
        .map_err(|e| MetadataError::ReadError(format!("{}: {e}", path.display())))
}

/// Save a non-MP4 file through a temporary copy.
fn save_lofty_safely(path: &Path, file: &lofty::file::TaggedFile) -> Result<(), MetadataError> {
    replace_file(
        path,
        |temp| {
            file.save_to_path(temp, WriteOptions::default())
                .map_err(|e| StepError::Other(e.to_string()))
        },
        |_, temp| {
            Probe::open(temp)
                .and_then(|probe| probe.guess_file_type()?.read())
                .map(|_| ())
                .map_err(|e| StepError::Other(e.to_string()))
        },
    )?;
    Ok(())
}

/// Write a single CommonTag value to an MP4 tag, under the same atoms `lofty`
/// used for each. An empty value, or one the atom cannot hold, is skipped.
fn write_common_tag_to_mp4(tag: &mut mp4ameta::Tag, common_tag: CommonTag, value: &str) {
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
    use lofty::tag::TagType;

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
}
