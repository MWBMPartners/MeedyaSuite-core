// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.
//
// The old-name migration rule: the pure planner, then real MP4 files.

mod common;

use common::{values, TestFile, IT, MM};
use meedya_metadata::migration::{
    migrate_old_names_in_file, plan_migration, plan_removals, plan_writes, write_migrating,
    KeptReason, MigrationReport, MigrationRules, PlannedWrite, TagKey, TagSnapshot, TagValues,
};
use meedya_metadata::{codec_tags, writer, TagRegistry};
use mp4ameta::{Data, FreeformIdent};

fn it(name: &str) -> TagKey {
    TagKey::new(IT, name)
}
fn mm(name: &str) -> TagKey {
    TagKey::new(MM, name)
}
fn text(values: &[&str]) -> TagValues {
    TagValues::Text(values.iter().map(|s| s.to_string()).collect())
}
fn snap(entries: &[(TagKey, &[&str])]) -> TagSnapshot {
    entries.iter().map(|(k, v)| (k.clone(), text(v))).collect()
}
/// A dry run on a file saved with no changes of the app's own.
fn plan(entries: &[(TagKey, &[&str])]) -> MigrationReport {
    let s = snap(entries);
    plan_migration(MigrationRules::bundled(), &s, &s)
}
fn created(key: TagKey, values: &[&str]) -> PlannedWrite {
    PlannedWrite {
        key,
        values: values.iter().map(|s| s.to_string()).collect(),
        append: false,
    }
}

// ------------------------------------------------------------
// Pure planner
// ------------------------------------------------------------

#[test]
fn absent_new_name_is_written_then_old_removed() {
    let r = plan(&[(mm("RecordLabel"), &["Warp"])]);
    assert_eq!(r.written, [created(mm("AppleMusicRecordLabel"), &["Warp"])]);
    assert_eq!(r.removed, [mm("RecordLabel")]);
    assert!(r.kept.is_empty());
}

#[test]
fn removal_waits_for_the_new_value_to_be_really_there() {
    // Confirmation: before the write, nothing may be removed.
    let before = snap(&[(mm("RecordLabel"), &["Warp"])]);
    let (removed, kept) = plan_removals(MigrationRules::bundled(), &before, &before);
    assert!(removed.is_empty());
    assert_eq!(kept, [(mm("RecordLabel"), KeptReason::NewNameMissing)]);
}

#[test]
fn same_value_already_there_just_removes_the_old() {
    let r = plan(&[
        (it("Label"), &["Warp"]),
        (it("LABEL"), &["Warp"]),
        (mm("RecordLabel"), &["Warp"]),
        (mm("AppleMusicRecordLabel"), &["Warp"]),
    ]);
    assert!(r.written.is_empty());
    assert_eq!(r.removed, [mm("RecordLabel"), it("Label")]);
}

#[test]
fn a_different_new_value_keeps_the_old_name() {
    let r = plan(&[
        (it("Label"), &["Warp"]),
        (mm("RecordLabel"), &["Warp"]),
        (it("LABEL"), &["Ninja Tune"]),
    ]);
    assert_eq!(r.written, [created(mm("AppleMusicRecordLabel"), &["Warp"])]);
    assert_eq!(r.removed, [mm("RecordLabel")]);
    assert_eq!(r.kept, [(it("Label"), KeptReason::NewHoldsDifferentValue)]);
}

#[test]
fn an_itunes_name_needs_the_same_value_in_our_namespace() {
    for witness in [None, Some("Other"), Some("warp")] {
        let mut entries: Vec<(TagKey, Vec<&str>)> = vec![(it("Label"), vec!["Warp"])];
        entries.extend(witness.map(|w| (mm("RecordLabel"), vec![w])));
        let entries: Vec<(TagKey, &[&str])> = entries
            .iter()
            .map(|(k, v)| (k.clone(), v.as_slice()))
            .collect();
        let r = plan(&entries);
        assert!(!r.removed.contains(&it("Label")), "{witness:?}");
        assert!(!r.written.iter().any(|w| w.key == it("LABEL")));
        assert!(r.kept.contains(&(it("Label"), KeptReason::NoProof)));
    }
}

#[test]
fn proof_comes_from_the_file_as_found_not_from_this_save() {
    let rules = MigrationRules::bundled();
    let found = snap(&[(it("Barcode"), &["1"])]);
    let saving = snap(&[(it("Barcode"), &["1"]), (mm("AppleMusicUPC"), &["1"])]);
    let r = plan_migration(rules, &found, &saving);
    assert!(r.written.is_empty() && r.removed.is_empty());
}

#[test]
fn recognised_only_names_never_move() {
    let names = [
        it("AlbumArtistSort"),
        it("EditorialNotes"),
        mm("EditorialNotes"),
        it("REPLAYGAIN_TRACK_GAIN"),
        it("REPLAYGAIN_REFERENCE_LOUDNESS"),
    ];
    for old in names {
        let r = plan(&[(old.clone(), &["x"]), (mm("AlbumArtistName"), &["x"])]);
        assert!(!r.removed.contains(&old));
        assert!(r.kept.contains(&(old, KeptReason::NeverMoved)));
        assert!(!r.written.iter().any(|w| w.key.name.contains("Editorial")));
    }
}

#[test]
fn comparison_is_exact_including_case() {
    let r = plan(&[
        (mm("Composer"), &["A. Person"]),
        (mm("AppleMusicComposerName"), &["a. person"]),
    ]);
    assert!(r.removed.is_empty());
}

#[test]
fn one_old_name_to_two_new_names() {
    let r = plan(&[(mm("MotionArtworkSquareURL"), &["u"])]);
    assert_eq!(
        r.written,
        [
            created(mm("AppleMusicMotionArtURL"), &["u"]),
            created(it("MotionArtURL"), &["u"]),
        ]
    );
    assert_eq!(r.removed, [mm("MotionArtworkSquareURL")]);

    // One of the two disagrees: the other is filled, the old name stays.
    let r = plan(&[
        (it("TrackCount"), &["12"]),
        (mm("TrackCount"), &["12"]),
        (it("TOTALTRACKS"), &["13"]),
    ]);
    assert!(r.written.contains(&created(it("AlbumTrackCount"), &["12"])));
    assert_eq!(r.removed, [mm("TrackCount")]);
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
    ]);
    assert_eq!(
        r.written,
        [created(mm("AppleMusicAlbumArtistName"), &["A & B"])]
    );
    assert_eq!(r.removed, [mm("AlbumArtistName"), it("ArtistName")]);
}

#[test]
fn several_old_names_that_disagree_write_nothing() {
    let r = plan(&[
        (mm("AppleSongID"), &["1"]),
        (mm("RecordLabel"), &["A"]),
        (it("Label"), &["A"]),
        (it("ArtistName"), &["B"]),
        (mm("AlbumArtistName"), &["C"]),
    ]);
    // The unproven ArtistName proposes nothing, so AlbumArtistName moves.
    assert!(r
        .written
        .contains(&created(mm("AppleMusicAlbumArtistName"), &["C"])));
    assert!(r.kept.contains(&(it("ArtistName"), KeptReason::NoProof)));

    let rules = TagRegistry::from_toml(
        r#"
[track.x]
json_path = "x"
value_type = "string"
atoms = [{ namespace = "meedya", name = "New" }]
read_aliases = [
    { namespace = "meedya", name = "A", to = [{ namespace = "meedya", name = "New" }] },
    { namespace = "meedya", name = "B", to = [{ namespace = "meedya", name = "New" }] },
]
"#,
    )
    .unwrap();
    let s = snap(&[(mm("A"), &["1"]), (mm("B"), &["2"])]);
    let r = plan_migration(&MigrationRules::from_registry(&rules), &s, &s);
    assert!(r.written.is_empty() && r.removed.is_empty());
    assert_eq!(r.kept.len(), 2);
}

#[test]
fn several_old_names_with_the_new_one_present_remove_only_the_matches() {
    let r = plan(&[
        (it("ArtistName"), &["A"]),
        (mm("AlbumArtistName"), &["A"]),
        (mm("AppleMusicAlbumArtistName"), &["A & B"]),
    ]);
    assert!(r.written.is_empty() && r.removed.is_empty());
    assert_eq!(r.kept.len(), 2);
}

#[test]
fn a_retired_song_id_is_kept_as_a_former_id_when_it_differs() {
    let r = plan(&[(mm("AppleSongID"), &["1"])]);
    assert_eq!(r.written, [created(mm("AppleMusicSongId"), &["1"])]);
    assert_eq!(r.removed, [mm("AppleSongID")]);

    let r = plan(&[
        (mm("AppleSongID"), &["1"]),
        (mm("AppleMusicSongId"), &["2"]),
    ]);
    assert_eq!(
        r.written,
        [PlannedWrite {
            append: true,
            ..created(mm("AppleMusicFormerSongIds"), &["1"])
        }]
    );
    assert_eq!(r.removed, [mm("AppleSongID")]);

    // Several retired IDs and no current one: which is current is unknown.
    let r = plan(&[(mm("AppleSongID"), &["1", "2"])]);
    assert!(r.written.is_empty() && r.removed.is_empty());

    // A former list that cannot be read: nothing is touched.
    let mut s = snap(&[
        (mm("AppleSongID"), &["1"]),
        (mm("AppleMusicSongId"), &["2"]),
    ]);
    s.insert(mm("AppleMusicFormerSongIds"), TagValues::Other);
    let r = plan_migration(MigrationRules::bundled(), &s, &s);
    assert!(r.written.is_empty() && r.removed.is_empty());
}

#[test]
fn empty_values_are_never_written_or_removed() {
    for entries in [
        &[(mm("RecordLabel"), &[""][..])][..],
        &[(mm("AudioTraits"), &["a", ""][..])][..],
        &[
            (mm("AppleSongID"), &[""][..]),
            (mm("AppleMusicSongId"), &["2"][..]),
        ][..],
    ] {
        let r = plan(entries);
        assert!(r.written.is_empty() && r.removed.is_empty(), "{r:?}");
    }
}

#[test]
fn ambiguous_old_names_are_never_copied() {
    for old in [mm("AppleArtistID"), mm("IsAppleDigitalMaster")] {
        let r = plan(&[(old.clone(), &["true"])]);
        assert!(r.written.is_empty(), "{old}");
        assert!(r.removed.is_empty(), "{old}");
        assert_eq!(r.kept, [(old, KeptReason::Ambiguous)]);
    }
}

#[test]
fn ambiguous_old_name_goes_only_when_every_candidate_holds_it() {
    let old = it("ArtistID");
    let ours = mm("AppleArtistID");
    let one = plan(&[
        (old.clone(), &["7"]),
        (ours.clone(), &["7"]),
        (it("AlbumArtistID"), &["7"]),
    ]);
    assert!(one.removed.is_empty(), "the other meaning is not recorded");

    let differ = plan(&[
        (old.clone(), &["7"]),
        (ours.clone(), &["7"]),
        (it("AlbumArtistID"), &["7"]),
        (it("iTunesArtistID"), &["8"]),
    ]);
    assert!(differ.removed.is_empty());

    let both = [
        (old.clone(), &["7"][..]),
        (it("AlbumArtistID"), &["7"][..]),
        (it("iTunesArtistID"), &["7"][..]),
    ];
    let unproven = plan(&both);
    assert!(unproven.removed.is_empty());
    let mut proven = both.to_vec();
    proven.push((ours, &["7"]));
    assert_eq!(plan(&proven).removed, [old]);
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
        [created(mm("LastModified"), &["2024-03-01T09:00:00Z"])]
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
        [created(mm("AppleMusicRecordLabel"), &["A", "B", "A"])]
    );

    for partial in [&["A"][..], &["B", "A"][..], &["A", "B", "C"][..]] {
        let r = plan(&[
            (mm("RecordLabel"), &["A", "B"]),
            (mm("AppleMusicRecordLabel"), partial),
        ]);
        assert!(r.removed.is_empty(), "{partial:?}");
    }
}

#[test]
fn non_text_data_is_left_alone() {
    let mut s = TagSnapshot::new();
    s.insert(mm("RecordLabel"), TagValues::Other);
    s.insert(mm("Composer"), text(&["x"]));
    s.insert(mm("AppleMusicComposerName"), TagValues::Other);
    let r = plan_migration(MigrationRules::bundled(), &s, &s);
    assert!(r.written.is_empty() && r.removed.is_empty());
    assert_eq!(r.kept.len(), 2);
}

#[test]
fn live_and_unknown_names_are_never_removed() {
    let s = snap(&[
        (it("Genre"), &["Pop"]),
        (it("ReleaseDate"), &["2024-01-01"]),
        (it("BARCODE"), &["1"]),
        (it("SomeoneElses"), &["x"]),
        (mm("SongLinkAppleMusicUrl"), &["https://x"]),
    ]);
    assert_eq!(
        plan_migration(MigrationRules::bundled(), &s, &s),
        MigrationReport::default()
    );
}

#[test]
fn planning_twice_changes_nothing_more() {
    let mut s = snap(&[
        (mm("RecordLabel"), &["Warp"]),
        (mm("AppleSongID"), &["42"]),
        (mm("AppleMusicSongId"), &["43"]),
        (mm("AppleLastModified"), &["[]"]),
    ]);
    let rules = MigrationRules::bundled();
    let found = s.clone();
    for w in plan_writes(rules, &found, &s) {
        s.insert(w.key, TagValues::Text(w.values));
    }
    for k in plan_removals(rules, &found, &s).0 {
        s.remove(&k);
    }
    assert_eq!(plan_migration(rules, &s, &s), MigrationReport::default());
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
        r#"read_aliases = [{ namespace = "meedya", name = "Old", never_move = true, to = [{ namespace = "meedya", name = "N" }] }]"#,
        r#"read_aliases = [{ namespace = "itunes", name = "Old", to = [{ namespace = "itunes", name = "N" }] }]"#,
        r#"read_aliases = [{ namespace = "meedya", name = "Old", to = [{ namespace = "standard", name = "aART" }] }]"#,
        r#"read_aliases = [{ namespace = "itunes", name = "Old", to = [{ namespace = "itunes", name = "N" }], proof = [{ namespace = "itunes", name = "P" }] }]"#,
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
    assert_eq!(f.values(MM, "AppleMusicRecordLabel"), ["Warp"]);
    assert!(f.values(MM, "RecordLabel").is_empty());
    assert!(f.values(MM, "AppleLastModified").is_empty());
    assert!(f.values(MM, "LastModified").is_empty(), "not carried over");
    assert_eq!(f.values(MM, "AppleMusicAudioTraits"), ["lossless", "atmos"]);
    assert_eq!(f.values(MM, "AppleMusicFormerAlbumIds"), ["1", "2"]);
    assert_eq!(f.values(IT, "SomeoneElses"), ["keep me"]);
    assert_eq!(f.tag().title(), Some("Song"));
}

#[test]
fn file_with_nothing_to_move_is_not_rewritten() {
    for tags in [
        &[(IT, "LABEL", "Warp")][..],
        // old names that must be kept
        &[(IT, "Label", "A"), (IT, "LABEL", "B")][..],
        &[(MM, "RecordLabel", "A"), (MM, "AppleMusicRecordLabel", "B")][..],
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
        FreeformIdent::new_static(MM, "AppleMusicComposerName"),
        Data::Utf8("A".into()),
    );
    tag.set_data(
        FreeformIdent::new_static(MM, "AppleMusicGenres"),
        Data::Utf8("New".into()),
    );
    let r = write_migrating(&mut tag, &f.path).unwrap();
    assert_eq!(r.removed, [mm("Composer")]);
    assert!(f.values(MM, "Composer").is_empty());
    assert_eq!(f.values(MM, "AppleMusicGenres"), ["New"]);
    assert_eq!(f.values(MM, "Genres"), ["Old, Genres"], "differs: kept");
    assert!(values(&tag, MM, "Composer").is_empty(), "caller's copy too");
}

#[test]
fn a_failed_save_changes_nothing_and_leaves_no_copy() {
    // Not an MP4 file at all.
    let f = TestFile::new(&[]);
    std::fs::write(&f.path, b"not audio").unwrap();
    let mut tag = TestFile::new(&[(MM, "RecordLabel", "Warp")]).tag();
    let error = write_migrating(&mut tag, &f.path).unwrap_err();
    assert!(error.to_string().contains("left unchanged"));
    assert_eq!(f.bytes(), b"not audio");
    let folder = f.path.parent().unwrap();
    assert_eq!(std::fs::read_dir(folder).unwrap().count(), 1);
    assert_eq!(
        values(&tag, MM, "RecordLabel"),
        ["Warp"],
        "caller's tag unchanged"
    );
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
    assert_eq!(written.values(MM, "AppleMusicRecordLabel"), ["Warp"]);
    assert_eq!(written.values(IT, "isLossless"), ["Y"]);
    assert_eq!(untouched.bytes(), before);

    let again = TestFile::new(&[(MM, "Composer", "A")]);
    writer::tag_single_file(&again.path, &|_| {}).unwrap();
    assert_eq!(again.values(MM, "AppleMusicComposerName"), ["A"]);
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
        (MM, "AlbumArtistName", "A"),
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
    common::write_apple_music(&mut tag, &album, Some(&track));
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
        (MM, "AlbumArtistName"),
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
