// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.
//
// The old-name migration rule: the pure planner, then real MP4 files.

mod common;

use common::{values, TestFile, IT, MM};
use meedya_metadata::migration::{
    migrate_old_names, migrate_old_names_in_file, plan_migration, plan_removals, plan_writes,
    write_migrating, KeptReason, MigrationReport, MigrationRules, TagKey, TagSnapshot, TagValues,
};
use meedya_metadata::{codec_tags, writer, TagRegistry};
use mp4ameta::{Data, Fourcc, FreeformIdent};

fn it(name: &str) -> TagKey {
    TagKey::freeform(IT, name)
}
fn mm(name: &str) -> TagKey {
    TagKey::freeform(MM, name)
}
fn text(values: &[&str]) -> TagValues {
    TagValues::Text(values.iter().map(|s| s.to_string()).collect())
}
fn snap(entries: &[(TagKey, &[&str])]) -> TagSnapshot {
    entries.iter().map(|(k, v)| (k.clone(), text(v))).collect()
}
fn plan(entries: &[(TagKey, &[&str])]) -> MigrationReport {
    plan_migration(MigrationRules::bundled(), &snap(entries))
}
fn strings(values: &[&str]) -> Vec<String> {
    values.iter().map(|s| s.to_string()).collect()
}

// ------------------------------------------------------------
// Pure planner
// ------------------------------------------------------------

#[test]
fn absent_new_name_is_written_then_old_removed() {
    let r = plan(&[(mm("RecordLabel"), &["Warp"])]);
    assert_eq!(r.written, [(mm("AppleRecordLabel"), strings(&["Warp"]))]);
    assert_eq!(r.removed, [mm("RecordLabel")]);
    assert!(r.kept.is_empty());
}

#[test]
fn removal_waits_for_the_new_value_to_be_really_there() {
    // Confirmation: before the write, nothing may be removed.
    let before = snap(&[(mm("RecordLabel"), &["Warp"])]);
    let (removed, kept) = plan_removals(MigrationRules::bundled(), &before);
    assert!(removed.is_empty());
    assert_eq!(kept, [(mm("RecordLabel"), KeptReason::NewNameMissing)]);
}

#[test]
fn same_value_already_there_just_removes_the_old() {
    let r = plan(&[(it("Label"), &["Warp"]), (it("LABEL"), &["Warp"])]);
    assert!(r.written.is_empty());
    assert_eq!(r.removed, [it("Label")]);
}

#[test]
fn a_different_new_value_keeps_the_old_name() {
    let r = plan(&[(it("Label"), &["Warp"]), (it("LABEL"), &["Ninja Tune"])]);
    assert!(r.written.is_empty(), "never overwrites");
    assert!(r.removed.is_empty());
    assert_eq!(r.kept, [(it("Label"), KeptReason::NewHoldsDifferentValue)]);
}

#[test]
fn comparison_is_exact_including_case() {
    let r = plan(&[
        (mm("Composer"), &["A. Person"]),
        (mm("AppleComposerName"), &["a. person"]),
    ]);
    assert!(r.removed.is_empty());
}

#[test]
fn one_old_name_to_two_new_names() {
    let r = plan(&[(it("CatalogID"), &["42"])]);
    assert_eq!(
        r.written,
        [
            (it("StoreID/AppleMusic"), strings(&["42"])),
            (it("iTunesCatalogID"), strings(&["42"])),
        ]
    );
    assert_eq!(r.removed, [it("CatalogID")]);

    // One of the two disagrees: the other is filled, the old name stays.
    let r = plan(&[(it("TrackCount"), &["12"]), (it("TOTALTRACKS"), &["13"])]);
    assert_eq!(r.written, [(it("AlbumTrackCount"), strings(&["12"]))]);
    assert!(r.removed.is_empty());
    assert_eq!(
        r.kept,
        [(it("TrackCount"), KeptReason::NewHoldsDifferentValue)]
    );
}

#[test]
fn several_old_names_to_one_new_name_when_they_agree() {
    let r = plan(&[
        (it("ArtistName"), &["A & B"]),
        (mm("AlbumArtistName"), &["A & B"]),
        (it("AlbumArtistSort"), &["A & B"]),
    ]);
    assert_eq!(
        r.written,
        [
            (mm("AppleAlbumArtistName"), strings(&["A & B"])),
            (TagKey::AlbumArtist, strings(&["A & B"])),
        ]
    );
    assert_eq!(r.removed.len(), 3);
}

#[test]
fn several_old_names_that_disagree_write_nothing() {
    let r = plan(&[(it("ArtistName"), &["A"]), (mm("AlbumArtistName"), &["B"])]);
    assert!(r.written.is_empty());
    assert!(r.removed.is_empty());
    assert_eq!(r.kept.len(), 2);
}

#[test]
fn several_old_names_with_the_new_one_present_remove_only_the_matches() {
    let r = plan(&[
        (it("ArtistName"), &["A & B"]),
        (mm("AlbumArtistName"), &["A"]),
        (mm("AppleAlbumArtistName"), &["A & B"]),
        (TagKey::AlbumArtist, &["A & B"]),
    ]);
    assert_eq!(r.removed, [it("ArtistName")]);
    assert_eq!(
        r.kept,
        [(mm("AlbumArtistName"), KeptReason::NewHoldsDifferentValue)]
    );
}

#[test]
fn a_shorter_standard_album_artist_is_not_replaced() {
    // The download engine writes only the first artist to aART.
    let r = plan(&[
        (it("AlbumArtistSort"), &["A & B"]),
        (TagKey::AlbumArtist, &["A"]),
    ]);
    assert_eq!(
        r.written,
        [(mm("AppleAlbumArtistName"), strings(&["A & B"]))]
    );
    assert!(r.removed.is_empty());
}

#[test]
fn ambiguous_old_names_are_never_copied() {
    for old in [
        it("ArtistID"),
        mm("AppleArtistID"),
        it("IsAppleDigitalMaster"),
        mm("IsAppleDigitalMaster"),
    ] {
        let r = plan(&[(old.clone(), &["true"])]);
        assert!(r.written.is_empty(), "{old}");
        assert!(r.removed.is_empty(), "{old}");
        assert_eq!(r.kept, [(old, KeptReason::Ambiguous)]);
    }
}

#[test]
fn ambiguous_old_name_goes_only_when_every_candidate_holds_it() {
    let old = it("ArtistID");
    let one = plan(&[(old.clone(), &["7"]), (it("AlbumArtistID"), &["7"])]);
    assert!(one.removed.is_empty(), "the other meaning is not recorded");

    let differ = plan(&[
        (old.clone(), &["7"]),
        (it("AlbumArtistID"), &["7"]),
        (it("iTunesArtistID"), &["8"]),
    ]);
    assert!(differ.removed.is_empty());

    let both = plan(&[
        (old.clone(), &["7"]),
        (it("AlbumArtistID"), &["7"]),
        (it("iTunesArtistID"), &["7"]),
    ]);
    assert_eq!(both.removed, [old]);
}

#[test]
fn a_list_of_ids_stored_as_a_date_is_dropped_and_not_carried() {
    for wrong in [r#"["123","456"]"#, r#"["123"]"#, "[]"] {
        let r = plan(&[(mm("AppleLastModified"), &[wrong])]);
        assert!(r.written.is_empty(), "{wrong}");
        assert_eq!(r.removed, [mm("AppleLastModified")]);
    }
    // Anything else under that name is not what we know to be wrong.
    for other in ["2024-03-01", "[not json", "123", ""] {
        let r = plan(&[(mm("AppleLastModified"), &[other])]);
        assert!(r.written.is_empty() && r.removed.is_empty(), "{other:?}");
        assert_eq!(r.kept[0].1, KeptReason::NotRecognisedAsWrong);
    }
}

#[test]
fn old_dates_move_in_utc() {
    let r = plan(&[(mm("AppleLastModifiedDate"), &["2024-03-01T10:00:00+01:00"])]);
    assert_eq!(
        r.written,
        [(mm("LastModified"), strings(&["2024-03-01T09:00:00Z"]))]
    );
    assert_eq!(r.removed, [mm("AppleLastModifiedDate")]);

    // The same moment written differently is the same value.
    let r = plan(&[
        (mm("AppleLastModifiedDate"), &["2024-03-01"]),
        (mm("LastModified"), &["2024-03-01T00:00:00Z"]),
    ]);
    assert_eq!(r.removed, [mm("AppleLastModifiedDate")]);

    // A newer date already there: keep both.
    let r = plan(&[
        (mm("AppleLastModifiedDate"), &["2024-03-01"]),
        (mm("LastModified"), &["2025-01-01T00:00:00Z"]),
    ]);
    assert!(r.removed.is_empty());

    let r = plan(&[(mm("AppleLastModifiedDate"), &["last week"])]);
    assert!(r.written.is_empty() && r.removed.is_empty());
    assert_eq!(r.kept[0].1, KeptReason::Unreadable);
}

#[test]
fn lists_keep_all_values_and_must_match_exactly() {
    let r = plan(&[(mm("RecordLabel"), &["A", "B", "A"])]);
    assert_eq!(
        r.written,
        [(mm("AppleRecordLabel"), strings(&["A", "B", "A"]))]
    );

    for partial in [&["A"][..], &["B", "A"][..], &["A", "B", "C"][..]] {
        let r = plan(&[
            (mm("RecordLabel"), &["A", "B"]),
            (mm("AppleRecordLabel"), partial),
        ]);
        assert!(r.removed.is_empty(), "{partial:?}");
    }
}

#[test]
fn non_text_data_is_left_alone() {
    let mut s = TagSnapshot::new();
    s.insert(mm("RecordLabel"), TagValues::Other);
    s.insert(mm("Composer"), text(&["x"]));
    s.insert(mm("AppleComposerName"), TagValues::Other);
    let r = plan_migration(MigrationRules::bundled(), &s);
    assert!(r.written.is_empty() && r.removed.is_empty());
    assert_eq!(r.kept.len(), 2);
}

#[test]
fn upper_case_replaygain_moves_to_lower_case() {
    let r = plan(&[(it("REPLAYGAIN_TRACK_GAIN"), &["-4.00 dB"])]);
    assert_eq!(
        r.written,
        [(it("replaygain_track_gain"), strings(&["-4.00 dB"]))]
    );
    assert_eq!(r.removed, [it("REPLAYGAIN_TRACK_GAIN")]);
}

#[test]
fn live_and_unknown_names_are_never_removed() {
    let s = snap(&[
        (it("Genre"), &["Pop"]),
        (it("ReleaseDate"), &["2024-01-01"]),
        (it("Barcode"), &["1"]),
        (it("SomeoneElses"), &["x"]),
        (mm("AppleMusicUrl"), &["https://x"]),
    ]);
    assert_eq!(
        plan_migration(MigrationRules::bundled(), &s),
        MigrationReport::default()
    );
}

#[test]
fn planning_twice_changes_nothing_more() {
    let mut s = snap(&[
        (mm("RecordLabel"), &["Warp"]),
        (it("CatalogID"), &["42"]),
        (mm("AppleLastModified"), &["[]"]),
    ]);
    let rules = MigrationRules::bundled();
    for (k, v) in plan_writes(rules, &s) {
        s.insert(k, TagValues::Text(v));
    }
    for k in plan_removals(rules, &s).0 {
        s.remove(&k);
    }
    assert_eq!(plan_migration(rules, &s), MigrationReport::default());
}

#[test]
fn rules_from_a_list_without_aliases_are_empty() {
    let r = TagRegistry::from_toml(
        "[track.x]\njson_path = \"x\"\nvalue_type = \"string\"\natoms = []\n",
    )
    .unwrap();
    assert!(MigrationRules::from_registry(&r).keys().is_empty());
}

#[test]
fn an_alias_needs_a_target_or_a_reason_to_drop() {
    let base = "[track.x]\njson_path = \"x\"\nvalue_type = \"string\"\natoms = []\n";
    for alias in [
        r#"read_aliases = [{ namespace = "meedya", name = "Old" }]"#,
        r#"read_aliases = [{ namespace = "meedya", name = "Old", known_wrong = "other" }]"#,
        r#"read_aliases = [{ namespace = "meedya", name = "Old", known_wrong = "json_list", to = [{ namespace = "meedya", name = "N" }] }]"#,
    ] {
        assert!(TagRegistry::from_toml(&format!("{base}{alias}\n")).is_err());
    }
}

// ------------------------------------------------------------
// Real MP4 files
// ------------------------------------------------------------

#[test]
fn file_old_names_move_and_other_tags_survive() {
    let f = TestFile::new(&[
        (IT, "Label", "Warp"),
        (MM, "RecordLabel", "Warp"),
        (MM, "AppleLastModified", r#"["1"]"#),
        (IT, "SomeoneElses", "keep me"),
        (MM, "AppleMusicFormerAlbumIds", "1"),
        (MM, "AppleMusicFormerAlbumIds", "2"),
        (MM, "AudioTraits", "lossless"),
        (MM, "AudioTraits", "atmos"),
    ]);
    let mut tag = f.tag();
    tag.set_title("Song");
    tag.write_to_path(&f.path).unwrap();

    let report = migrate_old_names_in_file(&f.path).unwrap();
    assert_eq!(report.removed.len(), 4);

    assert_eq!(f.values(IT, "LABEL"), ["Warp"]);
    assert!(f.values(IT, "Label").is_empty());
    assert_eq!(f.values(MM, "AppleRecordLabel"), ["Warp"]);
    assert!(f.values(MM, "RecordLabel").is_empty());
    assert!(f.values(MM, "AppleLastModified").is_empty());
    assert!(f.values(MM, "LastModified").is_empty(), "not carried over");
    assert_eq!(f.values(MM, "AppleAudioTraits"), ["lossless", "atmos"]);
    assert_eq!(f.values(MM, "AppleMusicFormerAlbumIds"), ["1", "2"]);
    assert_eq!(f.values(IT, "SomeoneElses"), ["keep me"]);
    assert_eq!(f.tag().title(), Some("Song"));
}

#[test]
fn file_with_nothing_to_move_is_not_rewritten() {
    for tags in [
        &[(IT, "LABEL", "Warp")][..],
        // an old name that must be kept
        &[(IT, "Label", "A"), (IT, "LABEL", "B")][..],
    ] {
        let f = TestFile::new(tags);
        let before = f.bytes();
        let modified = std::fs::metadata(&f.path).unwrap().modified().unwrap();
        let r = migrate_old_names_in_file(&f.path).unwrap();
        assert!(r.written.is_empty() && r.removed.is_empty());
        assert_eq!(f.bytes(), before);
        assert_eq!(
            std::fs::metadata(&f.path).unwrap().modified().unwrap(),
            modified
        );
    }
}

#[test]
fn writer_hook_saves_the_apps_tags_and_migrates() {
    let f = TestFile::new(&[(MM, "Composer", "A"), (MM, "Genres", "Old, Genres")]);
    let mut tag = f.tag();
    // The app writes new values: composer the same, genres changed.
    tag.set_data(
        FreeformIdent::new_static(MM, "AppleComposerName"),
        Data::Utf8("A".into()),
    );
    tag.set_data(
        FreeformIdent::new_static(MM, "AppleGenres"),
        Data::Utf8("New".into()),
    );
    let r = write_migrating(&mut tag, &f.path).unwrap();
    assert_eq!(r.removed, [mm("Composer")]);
    assert!(f.values(MM, "Composer").is_empty());
    assert_eq!(f.values(MM, "AppleGenres"), ["New"]);
    assert_eq!(f.values(MM, "Genres"), ["Old, Genres"], "differs: kept");
    assert!(values(&tag, MM, "Composer").is_empty(), "caller's copy too");
}

#[test]
fn in_memory_hook_does_not_save() {
    let f = TestFile::new(&[(MM, "RecordLabel", "Warp")]);
    let before = f.bytes();
    let mut tag = f.tag();
    let r = migrate_old_names(&mut tag);
    assert_eq!(r.removed, [mm("RecordLabel")]);
    assert_eq!(values(&tag, MM, "AppleRecordLabel"), ["Warp"]);
    assert_eq!(f.bytes(), before);
}

#[test]
fn album_artist_old_name_fills_the_standard_atom() {
    let f = TestFile::new(&[(IT, "AlbumArtistSort", "A & B")]);
    migrate_old_names_in_file(&f.path).unwrap();
    let tag = f.tag();
    assert_eq!(tag.album_artist(), Some("A & B"));
    assert_eq!(tag.strings_of(&Fourcc(*b"aART")).count(), 1);
    assert_eq!(f.values(MM, "AppleAlbumArtistName"), ["A & B"]);
    assert!(f.values(IT, "AlbumArtistSort").is_empty());
}

#[test]
fn non_text_old_data_survives_in_the_file() {
    let f = TestFile::new(&[]);
    let mut tag = f.tag();
    tag.set_data(
        FreeformIdent::new_static(MM, "RecordLabel"),
        Data::Reserved(vec![0, 1, 2]),
    );
    tag.write_to_path(&f.path).unwrap();
    let r = migrate_old_names_in_file(&f.path).unwrap();
    assert!(r.removed.is_empty());
    assert_eq!(
        f.tag()
            .data_of(&FreeformIdent::new_static(MM, "RecordLabel"))
            .count(),
        1
    );
}

#[test]
fn library_tag_writers_apply_the_rule_to_the_files_they_write_only() {
    let written = TestFile::new(&[(MM, "RecordLabel", "Warp")]);
    let untouched = TestFile::new(&[(MM, "RecordLabel", "Warp")]);
    let before = untouched.bytes();

    codec_tags::apply_codec_metadata_tags(
        written.path.to_str().unwrap(),
        &codec_tags::CodecKind::Lossless,
    )
    .unwrap();
    assert!(written.values(MM, "RecordLabel").is_empty());
    assert_eq!(written.values(MM, "AppleRecordLabel"), ["Warp"]);
    assert_eq!(written.values(IT, "isLossless"), ["Y"]);
    assert_eq!(untouched.bytes(), before);

    let again = TestFile::new(&[(MM, "Composer", "A")]);
    writer::tag_single_file(&again.path, &|_| {}).unwrap();
    assert_eq!(again.values(MM, "AppleComposerName"), ["A"]);
}

/// A file as a MeedyaDL release wrote it, re-tagged with the new list.
#[test]
fn a_released_meedyadl_file_ends_up_on_the_new_names() {
    let f = TestFile::new(&[
        (IT, "Label", "Warp"),
        (MM, "RecordLabel", "Warp"),
        (IT, "Copyright", "(c) W"),
        (MM, "Copyright", "(c) W"),
        (IT, "ReleaseDate", "2024-03-01"),
        (MM, "AlbumReleaseDate", "2024-03-01"),
        (MM, "TrackReleaseDate", "2024-03-01"),
        (IT, "ArtistID", "7"),
        (MM, "AppleArtistID", "7"),
        (IT, "ArtistName", "A"),
        (IT, "Genre", "Pop, Music"),
        (MM, "AlbumGenre", "Pop"),
        (IT, "CatalogID", "42"),
        (MM, "AppleSongID", "42"),
        (IT, "IsAppleDigitalMaster", "true"),
        (MM, "IsAppleDigitalMaster", "true"),
        (MM, "AppleLastModified", r#"["1"]"#),
    ]);
    let album = serde_json::json!({"id": "1", "attributes": {
        "recordLabel": "Warp", "copyright": "(c) W", "releaseDate": "2024-03-01",
        "artistName": "A", "genreNames": ["Pop", "Music"], "isMasteredForItunes": true},
        "relationships": {"artists": {"data": [{"id": "7"}]}}});
    let track = serde_json::json!({"id": "42", "attributes": {
        "releaseDate": "2024-03-01", "genreNames": ["Pop", "Music"],
        "isAppleDigitalMaster": true},
        "relationships": {"artists": {"data": [{"id": "7"}]}}});
    let mut tag = f.tag();
    writer::write_tags_from_registry(
        &mut tag,
        &meedya_metadata::registry::TAG_REGISTRY,
        &album,
        Some(&track),
    );
    let r = write_migrating(&mut tag, &f.path).unwrap();
    assert_eq!(r.kept, [], "everything old was accounted for");
    for (ns, name) in [
        (IT, "Label"),
        (MM, "RecordLabel"),
        (IT, "Copyright"),
        (MM, "Copyright"),
        (MM, "AlbumReleaseDate"),
        (MM, "TrackReleaseDate"),
        (IT, "ArtistID"),
        (MM, "AppleArtistID"),
        (IT, "ArtistName"),
        (MM, "AlbumGenre"),
        (IT, "CatalogID"),
        (MM, "AppleSongID"),
        (IT, "IsAppleDigitalMaster"),
        (MM, "IsAppleDigitalMaster"),
        (MM, "AppleLastModified"),
    ] {
        assert!(f.values(ns, name).is_empty(), "{ns}:{name} still there");
    }
    assert_eq!(f.values(MM, "AppleMusicSongId"), ["42"]);
    assert_eq!(f.values(IT, "iTunesCatalogID"), ["42"]);
}
