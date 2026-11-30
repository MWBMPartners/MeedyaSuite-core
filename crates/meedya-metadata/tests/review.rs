// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.
//
// Regression tests from the independent review of PR #123: what really ends
// up in a file after each kind of save.

mod common;

use common::{TestFile, IT, MM};
use meedya_metadata::registry::TAG_REGISTRY;
use meedya_metadata::writer::{tag_single_file, write_tags_from_registry};
use meedya_metadata::{
    migrate_old_names_in_file, write_registry_tags, write_tags, CommonTag, TagRegistry, TagScope,
};
use mp4ameta::{Data, DataIdent, FreeformIdent, Tag};
use serde_json::json;

fn atoms(f: &TestFile) -> Vec<(DataIdent, Data)> {
    f.tag()
        .data()
        .map(|(i, d)| (i.clone(), d.clone()))
        .collect()
}

fn unrelated_save(f: &TestFile) {
    tag_single_file(&f.path, &|_t: &mut Tag| {}).unwrap();
}

fn comment(f: &TestFile) {
    write_tags(&f.path, &[(CommonTag::Comment, "hi".into())]).unwrap();
}

#[test]
fn a_lofty_api_write_keeps_case_pairs_apart() {
    let f = TestFile::new(&[
        (IT, "Barcode", "999"),
        (IT, "BARCODE", "0123"),
        (IT, "Label", "Old Label"),
        (IT, "LABEL", "New Label"),
    ]);
    comment(&f);
    assert_eq!(f.values(IT, "Barcode"), ["999"]);
    assert_eq!(f.values(IT, "BARCODE"), ["0123"]);
    assert_eq!(f.values(IT, "Label"), ["Old Label"]);
    assert_eq!(f.values(IT, "LABEL"), ["New Label"]);
    assert_eq!(f.tag().comment(), Some("hi"));
}

#[test]
fn a_lofty_api_write_changes_no_other_atom() {
    let f = TestFile::new(&[]);
    let mut tag = f.tag();
    for v in ["1", "2", "3"] {
        tag.add_data(
            FreeformIdent::new_borrowed(MM, "AppleMusicFormerSongIds"),
            Data::Utf8(v.into()),
        );
    }
    tag.add_data(
        FreeformIdent::new_borrowed(IT, "Binary"),
        Data::Reserved(vec![1, 2, 3]),
    );
    tag.add_data(
        FreeformIdent::new_borrowed(MM, "U16"),
        Data::Utf16("x".into()),
    );
    tag.add_artist("First");
    tag.add_artist("Second");
    tag.set_album_artist("AA");
    tag.set_bpm(120);
    tag.set_track(2, 9);
    tag.add_artwork(mp4ameta::Img::png(vec![1; 8]));
    tag.add_artwork(mp4ameta::Img::jpeg(vec![2; 8]));
    tag.write_to_path(&f.path).unwrap();
    let before = atoms(&f);

    comment(&f);

    let mut after = atoms(&f);
    after.retain(|(i, _)| *i != DataIdent::Fourcc(mp4ameta::Fourcc(*b"\xa9cmt")));
    assert_eq!(after, before);
}

#[test]
fn a_lofty_api_write_does_not_drop_a_differing_old_value() {
    let f = TestFile::new(&[
        (IT, "REPLAYGAIN_TRACK_GAIN", "-3.00 dB"),
        (IT, "Label", "Old Label"),
    ]);
    write_tags(
        &f.path,
        &[
            (CommonTag::ReplayGainTrackGain, "-7.00 dB".into()),
            (CommonTag::Label, "New Label".into()),
        ],
    )
    .unwrap();
    assert_eq!(f.values(IT, "REPLAYGAIN_TRACK_GAIN"), ["-3.00 dB"]);
    assert_eq!(f.values(IT, "replaygain_track_gain"), ["-7.00 dB"]);
    assert_eq!(f.values(IT, "Label"), ["Old Label"]);
    assert_eq!(f.values(IT, "LABEL"), ["New Label"]);
}

#[test]
fn repeated_runs_make_no_duplicate_values() {
    let f = TestFile::new(&[(IT, "LABEL", "Warp")]);
    let album = json!({"attributes": {"recordLabel": "Warp", "upc": "0123"}});
    for _ in 0..3 {
        write_registry_tags(&f.path, TagRegistry::bundled(), &album, TagScope::Album).unwrap();
        comment(&f);
        tag_single_file(&f.path, &|t: &mut Tag| {
            write_tags_from_registry(t, &TAG_REGISTRY, &album, None)
        })
        .unwrap();
    }
    for name in ["LABEL", "UPC", "BARCODE"] {
        assert_eq!(f.values(IT, name).len(), 1, "{name}");
    }
    let mut seen = std::collections::HashSet::new();
    for (ident, _) in atoms(&f) {
        assert!(seen.insert(format!("{ident}")), "{ident} twice");
    }
}

#[test]
fn other_programs_names_are_left_alone_without_proof() {
    let f = TestFile::new(&[
        (IT, "Label", "L"),
        (IT, "Copyright", "c"),
        (IT, "IsCompilation", "true"),
        (IT, "IsSingle", "true"),
        (IT, "IsComplete", "true"),
        (IT, "TrackCount", "3"),
        (IT, "ArtistName", "Some Artist"),
        (IT, "AlbumArtistSort", "Artist, Some"),
        (IT, "CatalogID", "42"),
        (IT, "ArtistID", "5"),
        (IT, "IsAppleDigitalMaster", "true"),
        (IT, "Barcode", "0123"),
        (IT, "REPLAYGAIN_TRACK_GAIN", "-3.00 dB"),
        (IT, "REPLAYGAIN_ALBUM_PEAK", "0.5"),
        (IT, "EditorialNotes", "LONG"),
    ]);
    let before = f.bytes();
    let report = migrate_old_names_in_file(&f.path).unwrap();
    assert!(report.written.is_empty() && report.removed.is_empty());
    assert_eq!(f.bytes(), before);
    assert_eq!(f.tag().album_artist(), None);
}

#[test]
fn the_apps_own_new_value_is_not_proof() {
    // Another program's Barcode; this save adds AppleUPC for the first time.
    let f = TestFile::new(&[(IT, "Barcode", "0123")]);
    let album = json!({"attributes": {"upc": "0123"}});
    tag_single_file(&f.path, &|t: &mut Tag| {
        write_tags_from_registry(t, &TAG_REGISTRY, &album, None)
    })
    .unwrap();
    assert_eq!(f.values(IT, "Barcode"), ["0123"]);
}

#[test]
fn barcode_moves_when_our_namespace_proves_it() {
    let f = TestFile::new(&[
        (IT, "UPC", "0123"),
        (IT, "Barcode", "0123"),
        (MM, "AppleUPC", "0123"),
    ]);
    unrelated_save(&f);
    assert!(f.values(IT, "Barcode").is_empty());
    assert_eq!(f.values(IT, "BARCODE"), ["0123"]);
    assert_eq!(f.values(IT, "UPC"), ["0123"]);
}

#[test]
fn the_long_editorial_note_stays_where_it_is() {
    let f = TestFile::new(&[
        (IT, "EditorialNotes", "LONG standard note"),
        (MM, "EditorialNotes", "LONG standard note"),
    ]);
    unrelated_save(&f);
    let short = json!({"attributes": {"editorialNotes": {"short": "short"}}});
    tag_single_file(&f.path, &|t: &mut Tag| {
        write_tags_from_registry(t, &TAG_REGISTRY, &short, None)
    })
    .unwrap();
    assert_eq!(f.values(IT, "EditorialNotes"), ["LONG standard note"]);
    assert_eq!(f.values(MM, "EditorialNotes"), ["LONG standard note"]);
    assert_eq!(f.values(IT, "AlbumEditorialNote"), ["short"]);
    assert_eq!(f.values(MM, "AppleEditorialNote"), ["short"]);
}

#[test]
fn migration_never_creates_the_standard_album_artist() {
    let f = TestFile::new(&[
        (IT, "ArtistName", "A"),
        (IT, "AlbumArtistSort", "A"),
        (MM, "AlbumArtistName", "A"),
    ]);
    unrelated_save(&f);
    assert_eq!(f.tag().album_artist(), None);
    assert_eq!(f.values(MM, "AppleAlbumArtistName"), ["A"]);
    assert!(f.values(IT, "ArtistName").is_empty());
    assert_eq!(f.values(IT, "AlbumArtistSort"), ["A"], "no proof exists");
}

#[test]
fn a_different_retired_song_id_joins_the_former_ids() {
    let f = TestFile::new(&[
        (MM, "AppleSongID", "1"),
        (MM, "AppleMusicSongId", "2"),
        (MM, "AppleMusicFormerSongIds", "0"),
    ]);
    unrelated_save(&f);
    unrelated_save(&f);
    assert!(f.values(MM, "AppleSongID").is_empty());
    assert_eq!(f.values(MM, "AppleMusicSongId"), ["2"]);
    assert_eq!(f.values(MM, "AppleMusicFormerSongIds"), ["0", "1"]);

    // Already listed: not repeated. The current ID is never listed as former.
    let f = TestFile::new(&[
        (MM, "AppleSongID", "1"),
        (MM, "AppleSongID", "2"),
        (MM, "AppleMusicSongId", "2"),
        (MM, "AppleMusicFormerSongIds", "1"),
    ]);
    unrelated_save(&f);
    assert!(f.values(MM, "AppleSongID").is_empty());
    assert_eq!(f.values(MM, "AppleMusicFormerSongIds"), ["1"]);
}

#[test]
fn empty_values_never_create_atoms() {
    let f = TestFile::new(&[(MM, "RecordLabel", "")]);
    let album = json!({"attributes": {"upc": "", "recordLabel": "", "artistName": "",
        "genreNames": [""], "copyright": ""}});
    tag_single_file(&f.path, &|t: &mut Tag| {
        write_tags_from_registry(t, &TAG_REGISTRY, &album, None)
    })
    .unwrap();
    write_registry_tags(&f.path, TagRegistry::bundled(), &album, TagScope::Album).unwrap();
    write_tags(
        &f.path,
        &[
            (CommonTag::Comment, String::new()),
            (CommonTag::Label, String::new()),
        ],
    )
    .unwrap();
    // Only the empty atom that was there before, which is kept.
    let all = atoms(&f);
    assert_eq!(all.len(), 1, "{all:?}");
    assert_eq!(f.values(MM, "RecordLabel"), [""]);
}

#[test]
fn multi_value_and_mixed_type_old_values() {
    let f = TestFile::new(&[(MM, "Genres", "Pop"), (MM, "Genres", "Rock")]);
    let mut tag = f.tag();
    tag.add_data(
        FreeformIdent::new_borrowed(MM, "Copyright"),
        Data::Utf8("c".into()),
    );
    tag.add_data(
        FreeformIdent::new_borrowed(MM, "Copyright"),
        Data::Reserved(vec![1, 2, 3]),
    );
    tag.write_to_path(&f.path).unwrap();
    unrelated_save(&f);
    assert_eq!(f.values(MM, "AppleGenres"), ["Pop", "Rock"]);
    assert!(f.values(MM, "AppleCopyright").is_empty());
    assert_eq!(
        f.tag()
            .data_of(&FreeformIdent::new_borrowed(MM, "Copyright"))
            .count(),
        2
    );
}

#[test]
fn values_differing_only_in_letter_case_are_different() {
    let f = TestFile::new(&[
        (MM, "RecordLabel", "warp"),
        (MM, "AppleRecordLabel", "Warp"),
    ]);
    unrelated_save(&f);
    assert_eq!(f.values(MM, "RecordLabel"), ["warp"]);
    assert_eq!(f.values(MM, "AppleRecordLabel"), ["Warp"]);
}

#[test]
fn flac_and_mp3_keep_their_album_artist() {
    for (ext, bytes) in [
        ("flac", include_bytes!("fixtures/silence.flac").as_slice()),
        ("mp3", include_bytes!("fixtures/silence.mp3").as_slice()),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(format!("t.{ext}"));
        std::fs::write(&path, bytes).unwrap();
        write_tags(&path, &[(CommonTag::AlbumArtist, "Mine".into())]).unwrap();
        let album = json!({"attributes": {"artistName": "Other", "upc": "0123"}});
        write_registry_tags(&path, TagRegistry::bundled(), &album, TagScope::Album).unwrap();
        let read = meedya_metadata::read_tags(&path).unwrap();
        assert_eq!(read[&CommonTag::AlbumArtist], ["Mine"], "{ext}");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1, "{ext}");
    }
}

#[test]
fn every_common_tag_writes_to_mp4_and_free_text_names_are_listed() {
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
    let listed: std::collections::HashSet<&str> = TagRegistry::bundled()
        .all_atoms()
        .iter()
        .filter(|a| !a.is_alias)
        .map(|a| a.name)
        .collect();
    for tag in all {
        let f = TestFile::new(&[]);
        write_tags(&f.path, &[(tag, "1".into())]).unwrap();
        let written = atoms(&f);
        assert_eq!(written.len(), 1, "{tag:?}: {written:?}");
        if let DataIdent::Freeform { name, .. } = &written[0].0 {
            assert!(listed.contains(name.as_ref()), "{tag:?}: {name}");
        }
    }
}

#[test]
fn a_year_write_keeps_the_rest_of_the_date() {
    let f = TestFile::new(&[]);
    write_tags(&f.path, &[(CommonTag::ReleaseDate, "2020-05-04".into())]).unwrap();
    write_tags(&f.path, &[(CommonTag::Year, "2024".into())]).unwrap();
    assert_eq!(f.tag().year(), Some("2024-05-04"));
}

#[cfg(unix)]
#[test]
fn saving_keeps_permissions_follows_links_and_respects_read_only() {
    use std::os::unix::fs::PermissionsExt;
    let f = TestFile::new(&[(MM, "RecordLabel", "Warp")]);
    let dir = f.path.parent().unwrap().to_path_buf();
    let mode = |p: &std::path::Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
    let set =
        |m: u32| std::fs::set_permissions(&f.path, std::fs::Permissions::from_mode(m)).unwrap();

    set(0o640);
    let link = dir.join("link.m4a");
    std::os::unix::fs::symlink(&f.path, &link).unwrap();
    migrate_old_names_in_file(&link).unwrap();
    assert_eq!(mode(&f.path), 0o640);
    assert!(std::fs::symlink_metadata(&link)
        .unwrap()
        .file_type()
        .is_symlink());
    assert_eq!(f.values(MM, "AppleRecordLabel"), ["Warp"]);

    set(0o444);
    let before = f.bytes();
    let error = tag_single_file(&f.path, &|t: &mut Tag| t.set_title("x")).unwrap_err();
    assert!(error.contains("cannot be written to"), "{error}");
    assert_eq!(f.bytes(), before);
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2, "no copy left");
}

#[test]
fn chapters_survive_a_save() {
    let f = TestFile::new(&[(MM, "RecordLabel", "Warp")]);
    let mut tag = f.tag();
    tag.chapter_list_mut()
        .push(mp4ameta::Chapter::new(std::time::Duration::ZERO, "one"));
    tag.write_to_path(&f.path).unwrap();
    comment(&f);
    unrelated_save(&f);
    let titles: Vec<String> = f
        .tag()
        .chapter_list()
        .iter()
        .map(|c| c.title.clone())
        .collect();
    assert_eq!(titles, ["one"]);
    assert_eq!(f.values(MM, "AppleRecordLabel"), ["Warp"]);
}
