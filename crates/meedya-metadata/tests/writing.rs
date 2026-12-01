// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.
//
// What the two writers put in a real MP4 file.

mod common;

use common::{write_apple_music, write_apple_music_album, TestFile, IT, MM};
use meedya_metadata::writer::write_last_modified;
use meedya_metadata::{
    read_tags, write_acoustid_tags, write_replaygain_tags, write_tags, CommonTag, TagRegistry,
};
use serde_json::{json, Value};

/// Album JSON holding both a list of earlier IDs and the real date (#115).
fn album() -> Value {
    json!({
        "id": "100",
        "meta": {"formerIds": ["1", "2"]},
        "attributes": {
            "lastModifiedDate": "2026-11-17T05:12:35.5+01:00",
            "artistName": "A & B",
            "upc": "0123",
            "recordLabel": "Warp"
        }
    })
}

fn track() -> Value {
    json!({"id": "200", "meta": {"formerIds": ["9"]}, "attributes": {"isrc": "GB1"}})
}

fn tagged(album: &Value, track: Option<&Value>) -> mp4ameta::Tag {
    let mut tag = TestFile::new(&[]).tag();
    write_apple_music(&mut tag, album, track);
    tag
}

#[test]
fn last_modified_reads_the_date_and_never_the_former_ids() {
    let (def, _) = TagRegistry::bundled()
        .find_tag("last_modified_date")
        .unwrap();
    assert_eq!(def.json_path, "attributes.lastModifiedDate");
    assert!(!def.auto_write);
    assert_eq!(
        def.value_from(&album()).as_deref(),
        Some("2026-11-17T04:12:35Z")
    );
    let mut tag = TestFile::new(&[]).tag();
    let date = album()["attributes"]["lastModifiedDate"]
        .as_str()
        .map(str::to_owned);
    assert!(write_last_modified(&mut tag, date.as_deref()));
    for (ns, name) in [(MM, "LastModified"), (IT, "AlbumLastModified")] {
        assert_eq!(common::values(&tag, ns, name), ["2026-11-17T04:12:35Z"]);
    }
    assert!(common::values(&tag, MM, "AppleLastModifiedDate").is_empty());
    assert!(common::values(&tag, MM, "AppleLastModified").is_empty());

    // Nothing readable: nothing written, an existing date left alone.
    for bad in [None, Some(""), Some(r#"["1","2"]"#)] {
        assert!(!write_last_modified(&mut tag, bad));
    }
    assert_eq!(
        common::values(&tag, MM, "LastModified"),
        ["2026-11-17T04:12:35Z"]
    );
}

#[test]
fn the_automatic_pass_never_writes_app_written_tags_or_old_names() {
    let album = album();
    let track = track();
    let tag = tagged(&album, Some(&track));
    for name in [
        "LastModified",
        "AppleMusicAlbumId",
        "AppleMusicFormerAlbumIds",
        "AppleMusicSongId",
        "AppleMusicFormerSongIds",
    ] {
        assert!(common::values(&tag, MM, name).is_empty(), "{name}");
    }
    assert!(common::values(&tag, IT, "AlbumLastModified").is_empty());
    for atom in TagRegistry::bundled().all_atoms() {
        if atom.is_alias {
            assert!(
                common::values(&tag, atom.namespace, atom.name).is_empty(),
                "old name {}:{} was written",
                atom.namespace,
                atom.name
            );
        }
    }
}

#[test]
fn player_names_are_written() {
    let tag = tagged(&album(), None);
    for name in ["UPC", "BARCODE"] {
        assert_eq!(common::values(&tag, IT, name), ["0123"], "{name}");
    }
    assert!(common::values(&tag, IT, "Barcode").is_empty());
    assert_eq!(tag.album_artist(), Some("A & B"));
    assert_eq!(
        common::values(&tag, MM, "AppleMusicAlbumArtistName"),
        ["A & B"]
    );
    assert!(common::values(&tag, IT, "AlbumArtistSort").is_empty());
}

#[test]
fn animated_cover_paths_take_both_keys_and_both_shapes() {
    for (id, first, second, name) in [
        (
            "artwork_square_url",
            "motionSquareVideo1x1",
            "motionDetailSquare",
            "MotionArtURL",
        ),
        (
            "artwork_tall_url",
            "motionTallVideo3x4",
            "motionDetailTall",
            "MotionArtPortraitURL",
        ),
    ] {
        let url = "https://example.com/a.m3u8";
        for key in [first, second] {
            for video in [json!(url), json!({ "url": url })] {
                let a = json!({"attributes": {"editorialVideo": {(key): {"video": video}}}});
                let tag = tagged(&a, None);
                assert_eq!(common::values(&tag, IT, name), [url], "{id} {key}");
                let ours = format!("AppleMusic{name}");
                assert_eq!(common::values(&tag, MM, &ours), [url], "{id} {key}");
            }
        }
        let name = &format!("AppleMusic{name}");
        // The first key wins; an unusable first key falls through.
        let a = json!({"attributes": {"editorialVideo": {
            (first): {"video": "https://first"}, (second): {"video": "https://second"}}}});
        assert_eq!(
            common::values(&tagged(&a, None), MM, name),
            ["https://first"]
        );
        let a = json!({"attributes": {"editorialVideo": {
            (first): {"video": {"other": 1}}, (second): {"video": "https://second"}}}});
        assert_eq!(
            common::values(&tagged(&a, None), MM, name),
            ["https://second"]
        );
        // An object is never written as JSON text.
        let a = json!({"attributes": {"editorialVideo": {(first): {"video": {"other": 1}}}}});
        assert!(common::values(&tagged(&a, None), MM, name).is_empty());
    }
}

#[test]
fn lofty_registry_writer_writes_master_names_and_skips_app_entries() {
    let f = TestFile::new(&[]);
    write_apple_music_album(&f.path, &album());
    assert_eq!(f.values(IT, "LABEL"), ["Warp"]);
    assert_eq!(f.values(MM, "AppleMusicRecordLabel"), ["Warp"]);
    assert_eq!(f.values(IT, "BARCODE"), ["0123"]);
    assert_eq!(f.tag().album_artist(), Some("A & B"));
    assert!(f.values(MM, "LastModified").is_empty());
    assert!(f.values(MM, "AppleMusicAlbumId").is_empty());
}

#[test]
fn lofty_writers_apply_the_migration_rule() {
    let f = TestFile::new(&[(MM, "AudioTraits", "lossless")]);
    write_tags(&f.path, &[(CommonTag::Title, "T".into())]).unwrap();
    assert!(f.values(MM, "AudioTraits").is_empty());
    assert_eq!(f.values(MM, "AppleMusicAudioTraits"), ["lossless"]);
}

#[test]
fn replaygain_is_written_lower_case_and_read_back() {
    let f = TestFile::new(&[(IT, "REPLAYGAIN_TRACK_GAIN", "-4.00 dB")]);
    let result = meedya_fingerprint::ReplayGainResult {
        integrated_loudness: -14.0,
        true_peak: 0.9,
        gain_db: -4.0,
        reference_level: -18.0,
    };
    write_replaygain_tags(&f.path, &result, None).unwrap();
    assert_eq!(f.values(IT, "replaygain_track_gain"), ["-4.00 dB"]);
    assert_eq!(f.values(IT, "replaygain_track_peak"), ["0.900000"]);
    assert_eq!(
        f.values(IT, "replaygain_reference_loudness"),
        ["-18.0 LUFS"]
    );
    // The upper-case name is only recognised: never moved or removed.
    assert_eq!(f.values(IT, "REPLAYGAIN_TRACK_GAIN"), ["-4.00 dB"]);

    let read = read_tags(&f.path).unwrap();
    // lofty reads both spellings as the same field.
    assert_eq!(read[&CommonTag::ReplayGainTrackGain], ["-4.00 dB"; 2]);
    assert_eq!(
        read[&CommonTag::ReplayGainReferenceLoudness],
        ["-18.0 LUFS"]
    );
}

#[test]
fn acoustid_tags_reach_the_file() {
    let f = TestFile::new(&[]);
    let result = meedya_fingerprint::AcoustIdResult {
        acoustid: "abc".into(),
        score: 1.0,
        recording_ids: vec![],
        fingerprint: "AQAA".into(),
        duration_secs: 1,
    };
    write_acoustid_tags(&f.path, &result).unwrap();
    assert_eq!(f.values(IT, "Acoustid Id"), ["abc"]);
    write_tags(&f.path, &[(CommonTag::AcoustIdFingerprint, "AQAA".into())]).unwrap();
    assert_eq!(f.values(IT, "Acoustid Fingerprint"), ["AQAA"]);
    let read = read_tags(&f.path).unwrap();
    assert_eq!(read[&CommonTag::AcoustId], ["abc"]);
}

/// A save of any other format must show the audio is unchanged.
#[test]
fn every_other_format_is_saved_with_its_audio_verified() {
    for (ext, bytes) in [
        ("flac", include_bytes!("fixtures/tone.flac").as_slice()),
        ("mp3", include_bytes!("fixtures/tone.mp3")),
        ("aac", include_bytes!("fixtures/tone.aac")),
        ("wv", include_bytes!("fixtures/tone.wv")),
        ("wav", include_bytes!("fixtures/tone.wav")),
        ("aiff", include_bytes!("fixtures/tone.aiff")),
        ("ogg", include_bytes!("fixtures/tone.ogg")),
        ("opus", include_bytes!("fixtures/tone.opus")),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(format!("t.{ext}"));
        std::fs::write(&path, bytes).unwrap();
        // A first write creates the tag; a second grows it.
        for title in ["T".to_string(), "T".repeat(70_000)] {
            write_tags(
                &path,
                &[
                    (CommonTag::Title, title.clone()),
                    (CommonTag::Artist, "A".into()),
                    (CommonTag::AcoustId, "id".into()),
                ],
            )
            .unwrap_or_else(|e| panic!("{ext}: {e}"));
            let read = read_tags(&path).unwrap();
            assert_eq!(read[&CommonTag::Title], [title], "{ext}");
        }
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1, "{ext}");
    }
}

/// A file whose audio cannot be read for checking is refused and left alone.
#[test]
fn a_format_that_cannot_be_verified_is_refused_with_the_reason() {
    let mut bytes = include_bytes!("fixtures/tone.wav").to_vec();
    // The audio chunk claims more than the file holds.
    bytes.truncate(bytes.len() / 2);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("t.wav");
    std::fs::write(&path, &bytes).unwrap();
    let error = write_tags(&path, &[(CommonTag::Title, "T".into())]).unwrap_err();
    assert_eq!(std::fs::read(&path).unwrap(), bytes, "{error}");
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
}

/// `lofty` 0.22.4 damages a FLAC file that has no padding and no seek table
/// (it writes padding over the first byte of audio). The checked save sees it.
#[test]
fn a_save_that_would_damage_a_flac_without_padding_is_refused() {
    let original: &[u8] = include_bytes!("fixtures/tone-nopad.flac");
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("t.flac");
    std::fs::write(&path, original).unwrap();
    let error = write_tags(&path, &[(CommonTag::Title, "T".into())]).unwrap_err();
    assert!(error.to_string().contains("audio data"), "{error}");
    assert_eq!(std::fs::read(&path).unwrap(), original);
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
}
