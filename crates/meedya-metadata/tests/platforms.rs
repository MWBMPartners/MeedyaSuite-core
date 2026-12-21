// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.
//
// Platform names, and the rule that a platform's tags are written only for an
// item that platform returned (D-011 to D-013).

mod common;

use common::{values, TestFile, IT, MM};
use meedya_metadata::registry::TAG_REGISTRY;
use meedya_metadata::writer::{
    fill_standard_atom, write_local_tags, write_tags_from_registry, write_tags_from_registry_with,
    StandardAtoms,
};
use meedya_metadata::{edit_tags, service_link_name, write_registry_tags};
use meedya_metadata::{Platform, PlatformItem, TagRegistry, TagScope};
use mp4ameta::{Data, Fourcc, Tag};
use serde_json::{json, Value};

fn album() -> Value {
    json!({
        "id": "1440833098", "type": "albums",
        "meta": { "formerIds": ["11", "12"] },
        "attributes": {
            "recordLabel": "Warp", "copyright": "C 2020", "genreNames": ["Electronic", "Music"],
            "isCompilation": false, "releaseDate": "2020-01-02"
        }
    })
}

fn track() -> Value {
    json!({
        "id": "1440833100", "type": "songs",
        "attributes": { "composerName": "A. Composer", "releaseDate": "2020-01-03" },
        "relationships": { "artists": { "data": [{ "id": "42" }] } }
    })
}

fn itunes() -> Value {
    json!({
        "wrapperType": "track", "kind": "song",
        "trackId": 1440833100u64, "collectionId": 1440833098u64, "artistId": 42,
        "country": "GBR", "discCount": 2,
        "trackViewUrl": "https://music.apple.com/gb/album/x/1440833098?i=1440833100"
    })
}

fn integer(tag: &Tag, atom: &[u8; 4]) -> Option<u64> {
    match tag.data_of(&Fourcc(*atom)).next()? {
        Data::BeSigned(bytes) => Some(bytes.iter().fold(0, |v, b| (v << 8) | u64::from(*b))),
        other => panic!("not an integer: {other:?}"),
    }
}

fn names_starting(tag: &Tag, prefix: &str) -> Vec<String> {
    tag.data()
        .filter_map(|(ident, _)| match ident {
            mp4ameta::DataIdent::Freeform { mean, name }
                if mean == MM && name.starts_with(prefix) =>
            {
                Some(name.to_string())
            }
            _ => None,
        })
        .collect()
}

#[test]
fn the_vocabulary_is_the_one_in_tags_toml() {
    let listed: Vec<(String, String)> = TagRegistry::bundled()
        .platforms
        .iter()
        .map(|(k, p)| (k.clone(), p.clone()))
        .collect();
    let mut coded: Vec<(String, String)> = Platform::ALL
        .iter()
        .map(|p| (p.key().to_string(), p.prefix().to_string()))
        .collect();
    coded.sort();
    assert_eq!(listed, coded);
}

#[test]
fn only_a_platforms_own_answer_makes_an_item() {
    for bad in [
        Value::Null,
        json!({}),
        json!({ "id": "" }),
        json!({ "id": 5 }),
        itunes(),
    ] {
        assert!(PlatformItem::apple_music_album(&bad).is_none(), "{bad}");
        assert!(
            PlatformItem::apple_music_track(&album(), &bad).is_none(),
            "{bad}"
        );
        assert!(
            PlatformItem::apple_music_track(&bad, &track()).is_none(),
            "{bad}"
        );
    }
    // The wrong kind of thing.
    assert!(PlatformItem::apple_music_album(&track()).is_none());
    assert!(PlatformItem::apple_music_track(&album(), &album()).is_none());
    for bad in [
        Value::Null,
        json!({ "resultCount": 0, "results": [] }),
        json!({ "wrapperType": "collection", "collectionId": 5 }),
        json!({ "wrapperType": "track" }),
        json!({ "wrapperType": "track", "trackId": 0 }),
        track(),
    ] {
        assert!(PlatformItem::itunes_store_track(&bad).is_none(), "{bad}");
    }
    assert_eq!(
        PlatformItem::apple_music_album(&album())
            .unwrap()
            .platform(),
        Platform::AppleMusic
    );
    assert_eq!(
        PlatformItem::itunes_store_track(&itunes())
            .unwrap()
            .platform(),
        Platform::ITunesStore
    );
}

#[test]
fn an_itunes_answer_writes_only_itunes_tags() {
    let found = itunes();
    let item = PlatformItem::itunes_store_track(&found).unwrap();
    let f = TestFile::new(&[]);
    edit_tags(&f.path, |tag| {
        write_tags_from_registry(tag, &TAG_REGISTRY, &item);
    })
    .unwrap();
    let tag = f.tag();
    for (name, value) in [
        ("iTunesSongId", "1440833100"),
        ("iTunesAlbumId", "1440833098"),
        ("iTunesArtistId", "42"),
        ("iTunesCountry", "GBR"),
        ("iTunesDiscCount", "2"),
    ] {
        assert_eq!(values(&tag, MM, name), [value], "{name}");
    }
    assert_eq!(values(&tag, MM, "iTunesTrackUrl").len(), 1);
    // The names we invented in Apple's group stay there too.
    assert_eq!(values(&tag, IT, "Country"), ["GBR"]);
    assert_eq!(values(&tag, IT, "DiscCount"), ["2"]);
    assert_eq!(values(&tag, IT, "iTunesTrackURL").len(), 1);
    // The standard atoms.
    assert_eq!(integer(&tag, b"cnID"), Some(1440833100));
    assert_eq!(integer(&tag, b"plID"), Some(1440833098));
    assert_eq!(integer(&tag, b"atID"), Some(42));
    assert_eq!(tag.total_discs(), Some(2));
    assert!(names_starting(&tag, "AppleMusic").is_empty());
}

#[test]
fn an_apple_music_answer_writes_only_apple_music_and_neutral_tags() {
    let (a, t) = (album(), track());
    let item = PlatformItem::apple_music_track(&a, &t).unwrap();
    let f = TestFile::new(&[]);
    edit_tags(&f.path, |tag| {
        write_tags_from_registry(tag, &TAG_REGISTRY, &item);
    })
    .unwrap();
    let tag = f.tag();
    assert_eq!(values(&tag, MM, "AppleMusicRecordLabel"), ["Warp"]);
    assert_eq!(values(&tag, MM, "AppleMusicComposerName"), ["A. Composer"]);
    assert!(names_starting(&tag, "iTunes").is_empty());
    // Standard atoms with the same meaning.
    assert_eq!(tag.copyright(), Some("C 2020"));
    assert_eq!(tag.composer(), Some("A. Composer"));
    assert_eq!(tag.year(), Some("2020-01-03"));
    assert_eq!(tag.genre(), Some("Electronic"));
    assert_eq!(integer(&tag, b"atID"), Some(42));
    assert_eq!(integer(&tag, b"cpil"), Some(0));
    // The IDs are the app's to write.
    assert!(values(&tag, MM, "AppleMusicSongId").is_empty());
}

#[test]
fn both_platforms_confirming_an_item_write_both_sets() {
    let (a, t, found) = (album(), track(), itunes());
    let apple = PlatformItem::apple_music_track(&a, &t).unwrap();
    let store = PlatformItem::itunes_store_track(&found).unwrap();
    let f = TestFile::new(&[]);
    edit_tags(&f.path, |tag| {
        write_tags_from_registry(tag, &TAG_REGISTRY, &apple);
        write_tags_from_registry(tag, &TAG_REGISTRY, &store);
        for entry in apple.app_written_tags(&TAG_REGISTRY) {
            if entry.entry_id == "apple_music_song_id" {
                for atom in entry.atoms {
                    tag.set_data(
                        mp4ameta::FreeformIdent::new_borrowed(atom.namespace, &atom.name),
                        Data::Utf8(entry.values[0].clone()),
                    );
                }
                for standard in entry.fills_standard {
                    fill_standard_atom(tag, standard, &entry.values[0]);
                }
            }
        }
    })
    .unwrap();
    assert_eq!(f.values(MM, "AppleMusicSongId"), ["1440833100"]);
    assert_eq!(f.values(MM, "iTunesSongId"), ["1440833100"]);
    assert_eq!(integer(&f.tag(), b"cnID"), Some(1440833100));
}

#[test]
fn app_written_values_come_only_from_the_items_own_platform() {
    let (a, t, found) = (album(), track(), itunes());
    let apple = PlatformItem::apple_music_track(&a, &t).unwrap();
    let got: Vec<(String, Vec<String>)> = apple
        .app_written_tags(&TAG_REGISTRY)
        .into_iter()
        .map(|e| (e.entry_id.to_string(), e.values))
        .collect();
    let of = |id: &str| got.iter().find(|(i, _)| i == id).map(|(_, v)| v.clone());
    assert_eq!(of("apple_music_album_id").unwrap(), ["1440833098"]);
    // Several values stay separate.
    assert_eq!(of("apple_music_former_album_ids").unwrap(), ["11", "12"]);
    assert_eq!(of("apple_music_song_id").unwrap(), ["1440833100"]);
    assert!(of("apple_music_former_song_ids").is_none());
    let store = PlatformItem::itunes_store_track(&found).unwrap();
    assert!(store.app_written_tags(&TAG_REGISTRY).is_empty());
    // An album item has nothing about a song.
    let only_album = PlatformItem::apple_music_album(&a).unwrap();
    assert!(only_album
        .app_written_tags(&TAG_REGISTRY)
        .iter()
        .all(|e| e.entry_id != "apple_music_song_id"));
}

#[test]
fn a_standard_atom_already_there_is_never_replaced() {
    let f = TestFile::new(&[]);
    edit_tags(&f.path, |tag| {
        tag.set_copyright("kept");
        tag.set_data(
            Fourcc(*b"cnID"),
            Data::BeSigned(7u32.to_be_bytes().to_vec()),
        );
        assert!(!fill_standard_atom(tag, "cprt", "new"));
        assert!(!fill_standard_atom(tag, "cnID", "8"));
        // Values the atom cannot hold, and atoms never filled.
        assert!(!fill_standard_atom(tag, "atID", "not a number"));
        assert!(!fill_standard_atom(tag, "atID", "99999999999"));
        assert!(!fill_standard_atom(tag, "rtng", "1"));
        assert!(!fill_standard_atom(tag, "©wrt", ""));
        assert!(fill_standard_atom(tag, "plID", "99999999999"));
    })
    .unwrap();
    let tag = f.tag();
    assert_eq!(tag.copyright(), Some("kept"));
    assert_eq!(integer(&tag, b"cnID"), Some(7));
    assert_eq!(integer(&tag, b"atID"), None);
    assert_eq!(integer(&tag, b"plID"), Some(99999999999));
}

#[test]
fn the_path_writer_takes_an_item_too() {
    let found = itunes();
    let item = PlatformItem::itunes_store_track(&found).unwrap();
    let f = TestFile::new(&[]);
    let bundled = TagRegistry::bundled();
    assert_eq!(
        write_registry_tags(&f.path, bundled, &item, TagScope::Album).unwrap(),
        0
    );
    assert_eq!(
        write_registry_tags(&f.path, bundled, &item, TagScope::Track).unwrap(),
        6
    );
    assert_eq!(f.values(MM, "iTunesSongId"), ["1440833100"]);
}

/// song.link's keys, the name MeedyaDL releases wrote and the name now.
const SONG_LINKS: [(&str, &str, &str); 21] = [
    ("appleMusic", "AppleMusicUrl", "SongLinkAppleMusicUrl"),
    ("itunes", "ItunesUrl", "SongLinkiTunesUrl"),
    ("spotify", "SpotifyUrl", "SongLinkSpotifyUrl"),
    ("youtube", "YoutubeUrl", "SongLinkYouTubeUrl"),
    ("youtubeMusic", "YoutubeMusicUrl", "SongLinkYouTubeMusicUrl"),
    ("amazonMusic", "AmazonMusicUrl", "SongLinkAmazonMusicUrl"),
    ("amazonStore", "AmazonStoreUrl", "SongLinkAmazonStoreUrl"),
    ("anghami", "AnghamiUrl", "SongLinkAnghamiUrl"),
    ("audiomack", "AudiomackUrl", "SongLinkAudiomackUrl"),
    ("audius", "AudiusUrl", "SongLinkAudiusUrl"),
    ("bandcamp", "BandcampUrl", "SongLinkBandcampUrl"),
    ("boomplay", "BoomplayUrl", "SongLinkBoomplayUrl"),
    ("deezer", "DeezerUrl", "SongLinkDeezerUrl"),
    ("google", "GoogleUrl", "SongLinkGoogleUrl"),
    ("googleStore", "GoogleStoreUrl", "SongLinkGoogleStoreUrl"),
    ("napster", "NapsterUrl", "SongLinkNapsterUrl"),
    ("pandora", "PandoraUrl", "SongLinkPandoraUrl"),
    ("soundcloud", "SoundcloudUrl", "SongLinkSoundcloudUrl"),
    ("spinrilla", "SpinrillaUrl", "SongLinkSpinrillaUrl"),
    ("tidal", "TidalUrl", "SongLinkTidalUrl"),
    ("yandex", "YandexUrl", "SongLinkYandexUrl"),
];

#[test]
fn song_links_say_they_come_from_song_link() {
    for (key, _, name) in SONG_LINKS {
        assert_eq!(service_link_name(key).as_deref(), Some(name), "{key}");
    }
    assert_eq!(
        service_link_name("newService").as_deref(),
        Some("SongLinkNewServiceUrl")
    );
    for bad in ["", "a b", "\u{e9}", "x/y"] {
        assert_eq!(service_link_name(bad), None, "{bad}");
    }
}

#[test]
fn the_names_released_apps_wrote_from_song_link_move() {
    let entries: Vec<(&str, &str, &str)> = SONG_LINKS.iter().map(|l| (MM, l.1, l.1)).collect();
    let f = TestFile::new(&entries);
    let report = edit_tags(&f.path, |_| {}).unwrap();
    assert!(report.kept.is_empty(), "{:?}", report.kept);
    for (_, old, new) in SONG_LINKS {
        assert!(f.values(MM, old).is_empty(), "{old}");
        assert_eq!(f.values(MM, new), [old], "{new}");
    }
}

/// The old track address and song.link's old address differ only in capitals.
#[test]
fn the_two_old_apple_music_addresses_go_to_their_own_names() {
    let f = TestFile::new(&[
        (MM, "AppleMusicURL", "track"),
        (MM, "AppleMusicUrl", "link"),
    ]);
    edit_tags(&f.path, |_| {}).unwrap();
    assert_eq!(f.values(MM, "AppleMusicTrackUrl"), ["track"]);
    assert_eq!(f.values(MM, "SongLinkAppleMusicUrl"), ["link"]);
}

#[test]
fn an_apple_music_object_must_say_its_type() {
    let untyped = json!({ "id": "1" });
    let youtube = json!({ "kind": "youtube#video", "id": "dQw4w9WgXcQ" });
    let spotify = json!({ "type": "track", "id": "4uLU6hMCjMI75M1A2tKUQC" });
    for bad in [&untyped, &youtube, &spotify] {
        assert!(PlatformItem::apple_music_album(bad).is_none(), "{bad}");
        assert!(
            PlatformItem::apple_music_track(&album(), bad).is_none(),
            "{bad}"
        );
    }
}

#[test]
fn local_tags_name_the_confirmed_platform_and_call_only_songs_music() {
    let (a, mut t) = (album(), track());
    let song = {
        let item = PlatformItem::apple_music_track(&a, &t).unwrap();
        let mut tag = TestFile::new(&[]).tag();
        write_local_tags(&mut tag, &item);
        tag
    };
    assert_eq!(values(&song, MM, "SourceStore"), ["Apple Music"]);
    assert_eq!(values(&song, IT, "iTunesMediaType"), ["Music"]);

    t["type"] = "music-videos".into();
    let found = itunes();
    let mut video = found.clone();
    video["kind"] = "music-video".into();
    for (item, store) in [
        (
            PlatformItem::apple_music_track(&a, &t).unwrap(),
            "Apple Music",
        ),
        (PlatformItem::apple_music_album(&a).unwrap(), "Apple Music"),
    ] {
        let mut tag = TestFile::new(&[]).tag();
        write_local_tags(&mut tag, &item);
        assert_eq!(values(&tag, IT, "SourceStore"), [store]);
        assert!(values(&tag, IT, "iTunesMediaType").is_empty(), "{store}");
    }
    // An iTunes Store answer does not show where the file came from: what is
    // there stays.
    for result in [&found, &video] {
        let item = PlatformItem::itunes_store_track(result).unwrap();
        let mut tag = song.clone();
        write_local_tags(&mut tag, &item);
        assert_eq!(values(&tag, IT, "SourceStore"), ["Apple Music"]);
        let mut tag = TestFile::new(&[]).tag();
        write_local_tags(&mut tag, &item);
        assert!(values(&tag, MM, "SourceStore").is_empty());
    }
}

#[test]
fn a_replaced_itunes_id_joins_the_former_ids() {
    let write = |f: &TestFile, song: u64, album: u64| {
        let mut found = itunes();
        found["trackId"] = song.into();
        found["collectionId"] = album.into();
        let item = PlatformItem::itunes_store_track(&found).unwrap();
        edit_tags(&f.path, |tag| {
            write_tags_from_registry(tag, &TAG_REGISTRY, &item);
        })
        .unwrap();
    };
    let f = TestFile::new(&[]);
    write(&f, 1, 10);
    assert!(f.values(MM, "iTunesFormerSongIds").is_empty());
    write(&f, 1, 10);
    assert!(f.values(MM, "iTunesFormerSongIds").is_empty());
    write(&f, 2, 11);
    write(&f, 3, 11);
    // Back to an earlier one: it stays listed, the one replaced joins it.
    write(&f, 1, 11);
    assert_eq!(f.values(MM, "iTunesSongId"), ["1"]);
    assert_eq!(f.values(MM, "iTunesFormerSongIds"), ["1", "2", "3"]);
    assert_eq!(f.values(MM, "iTunesAlbumId"), ["11"]);
    assert_eq!(f.values(MM, "iTunesFormerAlbumIds"), ["10"]);
}

#[test]
fn standard_atoms_already_set_are_kept_unless_the_app_replaces_them() {
    let (a, t) = (album(), track());
    let mut album_with_artist = a.clone();
    album_with_artist["attributes"]["artistName"] = "Theirs".into();
    let item = PlatformItem::apple_music_track(&album_with_artist, &t).unwrap();
    for replace in [false, true] {
        let f = TestFile::new(&[]);
        edit_tags(&f.path, |tag| {
            tag.set_album_artist("Mine");
            tag.set_copyright("Mine");
            tag.set_genre("Mine");
            tag.set_data(
                Fourcc(*b"atID"),
                Data::BeSigned(7u32.to_be_bytes().to_vec()),
            );
            if replace {
                write_tags_from_registry_with(tag, &TAG_REGISTRY, &item, StandardAtoms::Replace);
            } else {
                write_tags_from_registry(tag, &TAG_REGISTRY, &item);
            }
        })
        .unwrap();
        let tag = f.tag();
        let expect = |theirs: &'static str| if replace { theirs } else { "Mine" };
        assert_eq!(tag.album_artist(), Some(expect("Theirs")));
        assert_eq!(tag.copyright(), Some(expect("C 2020")));
        assert_eq!(tag.genres().collect::<Vec<_>>(), [expect("Electronic")]);
        assert_eq!(integer(&tag, b"atID"), Some(if replace { 42 } else { 7 }));
    }
}

#[test]
fn every_renamed_apple_name_moves_to_its_apple_music_name() {
    let old = [
        ("AppleAlbumContentRating", "AppleMusicAlbumContentRating"),
        ("AppleAlbumArtistName", "AppleMusicAlbumArtistName"),
        ("AppleAlbumGenre", "AppleMusicAlbumGenre"),
        ("AppleUPC", "AppleMusicUPC"),
        ("AppleRecordLabel", "AppleMusicRecordLabel"),
        ("AppleCopyright", "AppleMusicCopyright"),
        ("AppleAlbumReleaseDate", "AppleMusicAlbumReleaseDate"),
        ("AppleIsCompilation", "AppleMusicIsCompilation"),
        ("AppleIsSingle", "AppleMusicIsSingle"),
        ("AppleIsComplete", "AppleMusicIsComplete"),
        ("AppleMasteredForItunes", "AppleMusicMasteredForItunes"),
        ("AppleTrackCount", "AppleMusicTrackCount"),
        ("AppleEditorialNote", "AppleMusicEditorialNote"),
        ("MotionArtURL", "AppleMusicMotionArtURL"),
        ("MotionArtPortraitURL", "AppleMusicMotionArtPortraitURL"),
        ("AppleAudioTraits", "AppleMusicAudioTraits"),
        ("AppleDigitalMaster", "AppleMusicDigitalMaster"),
        ("AppleComposerName", "AppleMusicComposerName"),
        ("AppleContentRating", "AppleMusicContentRating"),
        ("AppleDurationMs", "AppleMusicDurationMs"),
        ("AppleGenres", "AppleMusicGenres"),
        ("AppleHasLyrics", "AppleMusicHasLyrics"),
        ("ApplePlayParamsId", "AppleMusicPlayParamsId"),
        ("ApplePreviewUrl", "AppleMusicPreviewUrl"),
        ("AppleReleaseDate", "AppleMusicReleaseDate"),
        ("AppleTrackUrl", "AppleMusicTrackUrl"),
    ];
    let entries: Vec<(&str, &str, &str)> = old.iter().map(|(o, _)| (MM, *o, "v")).collect();
    let f = TestFile::new(&entries);
    let report = edit_tags(&f.path, |_| {}).unwrap();
    assert!(report.kept.is_empty(), "{:?}", report.kept);
    for (was, is) in old {
        assert!(f.values(MM, was).is_empty(), "{was}");
        assert_eq!(f.values(MM, is), ["v"], "{is}");
    }
}

/// The proof asked of Apple's group is the same as before the rename.
#[test]
fn a_renamed_partner_still_proves_an_itunes_name_in_the_same_save() {
    let f = TestFile::new(&[(IT, "Barcode", "1"), (MM, "AppleUPC", "1")]);
    edit_tags(&f.path, |_| {}).unwrap();
    assert_eq!(f.values(IT, "BARCODE"), ["1"]);
    assert!(f.values(IT, "Barcode").is_empty());
    assert_eq!(f.values(MM, "AppleMusicUPC"), ["1"]);

    // The new name alone proves nothing.
    let f = TestFile::new(&[(IT, "Barcode", "1"), (MM, "AppleMusicUPC", "1")]);
    edit_tags(&f.path, |_| {}).unwrap();
    assert_eq!(f.values(IT, "Barcode"), ["1"]);
    assert!(f.values(IT, "BARCODE").is_empty());
}
