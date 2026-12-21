// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.
//
// Regression tests from the second review of PR #123: what a save does to the
// file beyond its tags.

mod common;

use common::{write_apple_music, TestFile, IT, MM};
use meedya_metadata::writer::{tag_single_file, write_last_modified, write_local_tags};
use meedya_metadata::PlatformItem;
use meedya_metadata::{
    codec_tags, edit_tags, set_common_tag, write_migrating, write_tags, CommonTag, SaveError,
};
use mp4ameta::{Img, ReadConfig, Tag};

const PNG: &[u8] = &[0x89, b'P', b'N', b'G', 1, 2, 3];

fn with_artwork() -> TestFile {
    let f = TestFile::new(&[(MM, "RecordLabel", "Warp")]);
    let mut tag = f.tag();
    tag.set_artwork(Img::png(PNG.to_vec()));
    tag.write_to_path(&f.path).unwrap();
    f
}

#[test]
fn a_tag_read_without_artwork_cannot_erase_it() {
    let f = with_artwork();
    let before = f.bytes();
    let config = ReadConfig {
        read_image_data: false,
        ..ReadConfig::DEFAULT
    };
    let mut tag = Tag::read_with_path(&f.path, &config).unwrap();
    tag.set_title("x");
    let error = write_migrating(&mut tag, &f.path).unwrap_err();
    assert!(error.to_string().contains("artwork"), "{error}");
    assert_eq!(f.bytes(), before);
}

#[test]
fn a_tag_read_without_any_tags_cannot_erase_them() {
    let f = with_artwork();
    let before = f.bytes();
    let config = ReadConfig {
        read_meta_items: false,
        ..ReadConfig::DEFAULT
    };
    let mut tag = Tag::read_with_path(&f.path, &config).unwrap();
    assert!(write_migrating(&mut tag, &f.path).is_err());
    assert_eq!(f.bytes(), before);
}

#[test]
fn artwork_can_still_be_replaced_or_removed_on_purpose() {
    let f = with_artwork();
    tag_single_file(&f.path, &|t: &mut Tag| t.set_artwork(Img::jpeg(vec![9; 4]))).unwrap();
    assert_eq!(f.tag().artwork().unwrap().data, [9; 4]);
    tag_single_file(&f.path, &|t: &mut Tag| t.remove_artworks()).unwrap();
    assert!(f.tag().artwork().is_none());
}

#[cfg(unix)]
mod unix {
    use super::*;
    use meedya_metadata::write_tags_with;
    use std::os::unix::fs::{MetadataExt, PermissionsExt};

    #[test]
    fn every_hard_link_gets_the_new_file() {
        let f = TestFile::new(&[(MM, "RecordLabel", "Warp"), (IT, "Label", "Warp")]);
        let folder = f.path.parent().unwrap();
        let other = folder.join("other.m4a");
        std::fs::hard_link(&f.path, &other).unwrap();
        let inode = std::fs::metadata(&f.path).unwrap().ino();

        let tags = [(CommonTag::Comment, "x".into())];
        // Without the app's folders nothing is changed.
        let before = f.bytes();
        assert!(write_tags(&f.path, &tags).is_err());
        assert_eq!(f.bytes(), before);
        assert_eq!(std::fs::read_dir(folder).unwrap().count(), 2);

        let journal = common::Journal::default();
        let settings = common::linked_settings(&f.path, &journal);
        write_tags_with(&f.path, &tags, &settings, None).unwrap();

        let after = std::fs::metadata(&other).unwrap();
        assert_eq!(after.nlink(), 2);
        assert_eq!(after.ino(), std::fs::metadata(&f.path).unwrap().ino());
        // A new file under both names, not the old one edited.
        assert_ne!(after.ino(), inode);
        let tag = Tag::read_from_path(&other).unwrap();
        assert_eq!(tag.comment(), Some("x"));
        assert_eq!(common::values(&tag, IT, "LABEL"), ["Warp"]);
        assert!(common::values(&tag, IT, "Label").is_empty());
        assert_eq!(std::fs::read_dir(folder).unwrap().count(), 2);
    }

    #[test]
    fn a_file_the_owner_cannot_write_is_refused() {
        // Not "read-only" by the permission bits as a whole: the group may write.
        let f = TestFile::new(&[]);
        std::fs::set_permissions(&f.path, std::fs::Permissions::from_mode(0o464)).unwrap();
        if std::fs::OpenOptions::new()
            .write(true)
            .open(&f.path)
            .is_ok()
        {
            return; // running as root: the system lets us write
        }
        let before = f.bytes();
        assert!(write_tags(&f.path, &[(CommonTag::Comment, "x".into())]).is_err());
        assert_eq!(f.bytes(), before);
    }
}

#[cfg(target_os = "macos")]
#[test]
fn mac_extended_attributes_and_creation_time_survive() {
    use std::process::Command;
    let f = TestFile::new(&[]);
    let xattr = |args: &[&str]| {
        let out = Command::new("/usr/bin/xattr")
            .args(args)
            .arg(&f.path)
            .output()
            .unwrap();
        assert!(out.status.success());
        String::from_utf8_lossy(&out.stdout).into_owned()
    };
    xattr(&["-w", "com.example.note", "hello"]);
    let created = std::fs::metadata(&f.path).unwrap().created().unwrap();
    std::thread::sleep(std::time::Duration::from_millis(20));
    write_tags(&f.path, &[(CommonTag::Comment, "x".into())]).unwrap();
    assert_eq!(xattr(&["-p", "com.example.note"]).trim(), "hello");
    assert_eq!(
        std::fs::metadata(&f.path).unwrap().created().unwrap(),
        created
    );
}

/// The silent test file has audio chunk offsets that must follow the audio.
#[test]
fn growing_and_shrinking_tags_saves_every_time() {
    let f = TestFile::new(&[]);
    for size in [200_000, 3, 100_000] {
        tag_single_file(&f.path, &|t: &mut Tag| t.set_lyrics("x".repeat(size))).unwrap();
        assert_eq!(f.tag().lyrics().map(str::len), Some(size));
    }
}

#[test]
fn every_kind_of_change_fits_in_one_save() {
    let f = with_artwork();
    let album = serde_json::json!({"attributes": {"upc": "0123", "recordLabel": "Warp"}});
    let report = edit_tags(&f.path, |tag| {
        write_apple_music(tag, &album, None);
        let found = serde_json::json!({"id": "1", "type": "albums"});
        write_local_tags(tag, &PlatformItem::apple_music_album(&found).unwrap());
        codec_tags::write_lossless_tags(tag);
        write_last_modified(tag, Some("2024-03-01"));
        set_common_tag(tag, CommonTag::ReplayGainTrackGain, "-4.00 dB").unwrap();
        tag.set_title("Song");
    })
    .unwrap();
    assert_eq!(report.removed.len(), 1);
    for (ns, name, value) in [
        (IT, "BARCODE", "0123"),
        (MM, "AppleMusicRecordLabel", "Warp"),
        (IT, "isLossless", "Y"),
        (MM, "LastModified", "2024-03-01T00:00:00Z"),
        (IT, "replaygain_track_gain", "-4.00 dB"),
    ] {
        assert_eq!(f.values(ns, name), [value], "{name}");
    }
    assert_eq!(f.tag().title(), Some("Song"));
    assert_eq!(f.tag().artwork().unwrap().data, PNG);
}

#[test]
fn a_change_made_while_editing_is_not_overwritten() {
    let f = TestFile::new(&[]);
    let error = edit_tags(&f.path, |tag| {
        tag.set_title("mine");
        // Another program saves the file meanwhile.
        let mut other = Tag::read_from_path(&f.path).unwrap();
        other.set_title("theirs, and longer");
        other.write_to_path(&f.path).unwrap();
    })
    .unwrap_err();
    assert!(matches!(error, SaveError::Changed { .. }), "{error}");
    assert_eq!(f.tag().title(), Some("theirs, and longer"));
    assert_eq!(
        std::fs::read_dir(f.path.parent().unwrap()).unwrap().count(),
        1
    );
}

/// A common tag of every kind survives the check on files that are not MP4.
#[test]
fn flac_and_mp3_writes_are_confirmed_for_every_tag() {
    use CommonTag::*;
    let all = [
        Isrc,
        Upc,
        MusicBrainzRecordingId,
        MusicBrainzReleaseId,
        AcoustId,
        AcoustIdFingerprint,
        Title,
        Artist,
        AlbumArtist,
        Album,
        Genre,
        Year,
        TrackNumber,
        DiscNumber,
        TotalTracks,
        TotalDiscs,
        Composer,
        Comment,
        Label,
        Copyright,
        ReleaseDate,
        Compilation,
        Lyrics,
        Description,
        Encoder,
        ReplayGainTrackGain,
        ReplayGainTrackPeak,
        ReplayGainAlbumGain,
        ReplayGainAlbumPeak,
        ReplayGainReferenceLoudness,
        CatalogNumber,
        Barcode,
        OriginalDate,
    ];
    for (ext, bytes) in [
        ("flac", include_bytes!("fixtures/silence.flac").as_slice()),
        ("mp3", include_bytes!("fixtures/silence.mp3").as_slice()),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(format!("t.{ext}"));
        std::fs::write(&path, bytes).unwrap();
        // A sensible value for each kind of field, twice over, so that both
        // a new value and an unchanged one are confirmed.
        let value = |tag, n: u32| match tag {
            Year => format!("202{n}"),
            ReleaseDate | OriginalDate => format!("202{n}-05-04"),
            TrackNumber | DiscNumber => format!("{n}"),
            TotalTracks | TotalDiscs => format!("1{n}"),
            Compilation => "1".into(),
            _ => format!("value {n}"),
        };
        for n in [3, 4, 4] {
            for tag in all {
                write_tags(&path, &[(tag, value(tag, n))])
                    .unwrap_or_else(|e| panic!("{ext} {tag:?} {n}: {e}"));
            }
            let together: Vec<_> = all.iter().map(|t| (*t, value(*t, n))).collect();
            write_tags(&path, &together).unwrap_or_else(|e| panic!("{ext} together: {e}"));
        }
        // An ID3 genre given as a number reads back as its name.
        write_tags(&path, &[(Genre, "7".into())]).unwrap();
    }
}

#[test]
fn a_save_that_would_leave_an_unreadable_file_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("t.mp3");
    std::fs::write(&path, include_bytes!("fixtures/silence.mp3")).unwrap();
    write_tags(&path, &[(CommonTag::ReleaseDate, "2024".into())]).unwrap();
    let before = std::fs::read(&path).unwrap();
    // lofty writes a one-digit year that it then cannot read.
    assert!(write_tags(&path, &[(CommonTag::Year, "7".into())]).is_err());
    assert_eq!(std::fs::read(&path).unwrap(), before);
}
