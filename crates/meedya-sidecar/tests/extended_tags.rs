// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.

//! Carrying the old `.meedya.json` into an entry.

#![cfg(feature = "extended-tags")]

mod common;

use common::*;
use meedya_sidecar::extended_tags::{
    carry_extended_tags, read_extended_tags, Carried, ExtendedTagsError, EXTENDED_TAGS_KEY,
};
use meedya_sidecar::{
    Fingerprint, Generator, Manifest, Match, MediaIdentity, SameFile, Stamp, Timestamp, Tree,
};
use meedya_tags_extended::{
    read_sidecar, sidecar_path_for, BeatGrid, BeatGridMarker, EnergyValue, ExtendedTags,
    MeedyaSidecar, OldFile, OldSidecar, Source,
};

fn stamp() -> Stamp {
    Stamp {
        generator: Generator {
            app: "writer".into(),
            version: None,
            build: None,
        },
        written: Timestamp::parse("2030-01-02T03:04:05Z").unwrap(),
    }
}

/// A manifest with one entry, which has another app's extension, and the
/// match of its media file.
fn matched() -> (Manifest, SameFile) {
    let more = r#","extensions":{"com.example.other":{"keep":1}}"#;
    let m = read(&manifest(&[entry(1, MEDIA, more)], "")).unwrap();
    let print = Fingerprint {
        algorithm: "sha256-ht4m".into(),
        value: "a".repeat(64),
    };
    let file = MediaIdentity::new("Clip.mkv", "matroska", 1, Some(0), print);
    let at = match m.match_entry(&file).result {
        Match::SameFile(at) => at,
        other => panic!("{other:?}"),
    };
    (m, at)
}

fn old(tags: ExtendedTags, digest: u8) -> OldFile {
    OldFile {
        sidecar: MeedyaSidecar {
            version: 1,
            generated_by: "t".into(),
            generated_at: "2026-01-01T00:00:00Z".parse().unwrap(),
            extended_tags: tags,
        },
        file_name: "Clip.mkv.meedya.json".into(),
        sha256: [digest; 32],
    }
}

fn written(m: &Manifest) -> String {
    let mut out = Vec::new();
    m.write_to(&mut out, None::<std::io::Cursor<Vec<u8>>>)
        .unwrap();
    String::from_utf8(out).unwrap()
}

/// Every fraction field, at `bpm` and `energy`.
fn tags(bpm: f64, energy: EnergyValue) -> ExtendedTags {
    ExtendedTags {
        bpm: Some(bpm),
        energy: Some(energy),
        beat_grid: Some(BeatGrid {
            markers: vec![BeatGridMarker {
                position_ms: 5,
                bpm,
            }],
            source: Source::Serato,
        }),
        comment: Some("Δοκιμή 🎵".into()),
        ..ExtendedTags::default()
    }
}

#[test]
fn fractions_come_back_exactly_from_the_old_file_and_the_sidecar() {
    let cases = [
        (128.5, EnergyValue::Serato(0.1)),
        (0.1, EnergyValue::Spotify(f32::MAX)),
        (f64::MAX, EnergyValue::Unknown(f32::MIN_POSITIVE)),
        (f64::MIN_POSITIVE, EnergyValue::Unknown(f32::MIN)),
        (f64::from_bits(1), EnergyValue::Serato(f32::from_bits(1))),
        (-0.0, EnergyValue::Mik(7)),
        (1.000_000_000_000_000_2, EnergyValue::Normalised(3)),
    ];
    for (bpm, energy) in cases {
        let given = tags(bpm, energy);
        // Through a real old file first.
        let tmp = tempfile::tempdir().unwrap();
        let media = tmp.path().join("Clip.mkv");
        let text = serde_json::to_string(&old(given.clone(), 1).sidecar).unwrap();
        std::fs::write(sidecar_path_for(&media), &text).unwrap();
        let Some(OldSidecar::Old(found)) = read_sidecar(&media) else {
            panic!("not read");
        };
        assert_eq!(found.sidecar.extended_tags, given);

        let (mut m, at) = matched();
        carry_extended_tags(&mut m, &at, &found, &stamp()).unwrap();
        let reread = read(&written(&m)).unwrap();
        let back = read_extended_tags(&reread, &at).unwrap().unwrap();
        assert_eq!(back, given);
        assert_eq!(back.bpm.unwrap().to_bits(), bpm.to_bits());
        assert_eq!(
            std::fs::read_to_string(sidecar_path_for(&media)).unwrap(),
            text,
            "the old file is left as it was"
        );
    }
}

#[test]
fn the_section_names_the_old_file_and_keeps_other_apps_data() {
    let (mut m, at) = matched();
    let given = old(tags(128.5, EnergyValue::Serato(7.5)), 0xab);
    assert_eq!(
        carry_extended_tags(&mut m, &at, &given, &stamp()).unwrap(),
        Carried::Added
    );
    let entry = m.entries().next().unwrap();
    let extensions = entry.tree().get("extensions").unwrap();
    assert!(extensions.get("com.example.other").is_some());
    let section = extensions.get(EXTENDED_TAGS_KEY).unwrap();
    assert_eq!(section.get("version"), Some(&Tree::Int(1)));
    assert_eq!(section.get("draft"), Some(&Tree::Bool(true)));
    let from = section.get("carriedFrom").unwrap();
    assert_eq!(
        from.get("fileName"),
        Some(&Tree::Text("Clip.mkv.meedya.json".into()))
    );
    assert_eq!(from.get("sha256"), Some(&Tree::Text("ab".repeat(32))));
    let held = section.get("tags").unwrap();
    assert_eq!(held.get("bpm"), Some(&Tree::Text("128.5".into())));
    assert_eq!(
        held.get("energy").unwrap().get("Serato"),
        Some(&Tree::Text("7.5".into()))
    );
}

#[test]
fn carrying_twice_changes_nothing_and_other_tags_are_not_replaced() {
    let (mut m, at) = matched();
    let first = old(tags(128.5, EnergyValue::Mik(7)), 1);
    carry_extended_tags(&mut m, &at, &first, &stamp()).unwrap();
    let before = written(&m);
    let mut later = stamp();
    later.written = Timestamp::parse("2031-01-01T00:00:00Z").unwrap();
    assert_eq!(
        carry_extended_tags(&mut m, &at, &first, &later).unwrap(),
        Carried::Already
    );
    assert_eq!(written(&m), before);
    let error = carry_extended_tags(&mut m, &at, &old(ExtendedTags::default(), 2), &later);
    assert!(matches!(error, Err(ExtendedTagsError::AlreadyHoldsOther)));
    assert_eq!(written(&m), before);
}

#[test]
fn a_number_that_is_not_finite_is_refused_and_named() {
    let grid = |bpm| ExtendedTags {
        beat_grid: tags(bpm, EnergyValue::Mik(1)).beat_grid,
        ..ExtendedTags::default()
    };
    let bpm = |bpm| ExtendedTags {
        bpm: Some(bpm),
        ..ExtendedTags::default()
    };
    let energy = |energy| ExtendedTags {
        energy: Some(energy),
        ..ExtendedTags::default()
    };
    for (given, field) in [
        (bpm(f64::NAN), "bpm"),
        (bpm(f64::INFINITY), "bpm"),
        (grid(f64::NEG_INFINITY), "beat_grid.markers[0].bpm"),
        (energy(EnergyValue::Serato(f32::NAN)), "energy.Serato"),
        (
            energy(EnergyValue::Spotify(f32::INFINITY)),
            "energy.Spotify",
        ),
        (energy(EnergyValue::Unknown(f32::NAN)), "energy.Unknown"),
    ] {
        let (mut m, at) = matched();
        let before = written(&m);
        match carry_extended_tags(&mut m, &at, &old(given, 1), &stamp()) {
            Err(ExtendedTagsError::NotFinite { field: named }) => assert_eq!(named, field),
            other => panic!("{field}: {other:?}"),
        }
        assert_eq!(written(&m), before);
    }
}

#[test]
fn the_codes_are_fixed() {
    let codes = [
        ExtendedTagsError::NotFinite { field: "x".into() }.code(),
        ExtendedTagsError::Fraction.code(),
        ExtendedTagsError::AlreadyHoldsOther.code(),
        ExtendedTagsError::Newer.code(),
        ExtendedTagsError::Malformed("x".into()).code(),
        ExtendedTagsError::Edit(meedya_sidecar::EditError::NoSuchEntry).code(),
    ];
    assert_eq!(
        codes,
        [
            "not-finite",
            "fraction",
            "already-holds-other",
            "newer-version",
            "malformed",
            "edit-refused"
        ]
    );
}

#[test]
fn another_entrys_tags_are_never_read_or_counted() {
    let (mut first, at) = matched();
    let given = old(tags(128.5, EnergyValue::Mik(7)), 1);
    carry_extended_tags(&mut first, &at, &given, &stamp()).unwrap();
    let v: serde_json::Value = serde_json::from_str(&written(&first)).unwrap();
    let held = v["entries"][0]["extensions"][EXTENDED_TAGS_KEY].to_string();
    let more = format!(r#","extensions":{{"{EXTENDED_TAGS_KEY}":{held}}}"#);
    // A second entry with the same ID, for other media, with no tags.
    let other = MEDIA
        .replace("Clip.mkv", "Other.mkv")
        .replace(r#""sizeBytes":1"#, r#""sizeBytes":2"#)
        .replace(&"a".repeat(64), &"b".repeat(64));
    let mut m = read(&manifest(
        &[entry(1, MEDIA, &more), entry(1, &other, "")],
        "",
    ))
    .unwrap();
    let print = Fingerprint {
        algorithm: "sha256-ht4m".into(),
        value: "b".repeat(64),
    };
    let file = MediaIdentity::new("Other.mkv", "matroska", 2, Some(0), print);
    let Match::SameFile(second) = m.match_entry(&file).result else {
        panic!("no match");
    };
    let error = read_extended_tags(&m, &second).unwrap_err();
    assert_eq!(error.code(), "edit-refused");
    let error = carry_extended_tags(&mut m, &second, &given, &stamp()).unwrap_err();
    assert_eq!(error.code(), "edit-refused");
}

#[test]
fn a_whole_bpm_is_read_and_a_number_that_is_not_finite_is_refused() {
    let read_tags = |name: &str, value: serde_json::Value| {
        let mut held = serde_json::to_value(ExtendedTags::default()).unwrap();
        held[name] = value;
        let more =
            format!(r#","extensions":{{"{EXTENDED_TAGS_KEY}":{{"version":1,"tags":{held}}}}}"#);
        let m = read(&manifest(&[entry(1, MEDIA, &more)], "")).unwrap();
        let at = matched().1;
        read_extended_tags(&m, &at).map(Option::unwrap)
    };
    let tags = read_tags("bpm", serde_json::json!(128)).unwrap();
    assert_eq!(tags.bpm, Some(128.0));
    for (name, value) in [
        ("bpm", serde_json::json!("NaN")),
        ("bpm", serde_json::json!("inf")),
        ("bpm", serde_json::json!("1e999")),
        ("energy", serde_json::json!({"Serato": "-inf"})),
    ] {
        let error = read_tags(name, value.clone()).unwrap_err();
        assert_eq!(error.code(), "not-finite", "{value}");
    }
}
