// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.

//! Document-level tests: worked examples, every error and warning (one
//! triggering document and one near miss each), same-slot rules, native
//! identifiers, ordering of reports, unknown fields, versions, hostile JSON.

use meedya_composition::*;

fn r(n: i64) -> Rational {
    Rational::from_integer(n)
}
fn tid(s: &str) -> TrackId {
    TrackId::new(s).unwrap()
}
fn gid(s: &str) -> GroupId {
    GroupId::new(s).unwrap()
}
fn aid(s: &str) -> AssetId {
    AssetId::new(s).unwrap()
}
fn cid(s: &str) -> CompositionId {
    CompositionId::new(s).unwrap()
}
fn rect(x: i64, y: i64, w: i64, h: i64) -> Rect {
    Rect::new(r(x), r(y), r(w), r(h))
}
fn canvas() -> Canvas {
    Canvas::new(r(1920), r(1080))
}
fn view_t(t: &str, rc: Rect) -> View {
    View::new(ViewSource::Track(tid(t)), rc)
}
fn view_g(g: &str, rc: Rect) -> View {
    View::new(ViewSource::AlternateGroup(gid(g)), rc)
}
fn full() -> Rect {
    rect(0, 0, 1920, 1080)
}

/// One asset "a" with tracks v1..=vN.
fn base(n: usize) -> VideoPresentation {
    let mut d = VideoPresentation::new();
    d.assets.push(Asset::new(aid("a")));
    for i in 1..=n {
        d.tracks
            .push(VideoTrack::new(tid(&format!("v{i}")), aid("a")));
    }
    d
}
fn comp(id: &str, views: Vec<View>) -> Composition {
    Composition::new(cid(id), Provenance::Meedya, canvas(), views)
}
fn codes(d: &VideoPresentation) -> Vec<&'static str> {
    let v = d.validate();
    v.errors
        .iter()
        .map(|e| e.code())
        .chain(v.warnings.iter().map(|w| w.code()))
        .collect()
}

// ---- 5. Worked examples ----------------------------------------------------

fn pip() -> VideoPresentation {
    let mut d = base(2);
    d.compositions.push(comp(
        "pip",
        vec![
            view_t("v1", full()),
            view_t("v2", rect(1440, 760, 400, 225)),
        ],
    ));
    d.default_composition = Some(cid("pip"));
    d
}

#[test]
fn picture_in_picture_matches_fixed_json() {
    let text = to_json(&pip()).unwrap();
    let expected = concat!(
        r#"{"schema_version":1,"assets":[{"id":"a"}],"#,
        r#""tracks":[{"id":"v1","asset":"a"},{"id":"v2","asset":"a"}],"#,
        r#""alternate_groups":[],"#,
        r#""compositions":[{"id":"pip","provenance":"meedya","canvas":{"width":"1920","height":"1080"},"#,
        r#""views":[{"source":{"track":"v1"},"rect":{"x":"0","y":"0","width":"1920","height":"1080"},"fit":"contain"},"#,
        r#"{"source":{"track":"v2"},"rect":{"x":"1440","y":"760","width":"400","height":"225"},"fit":"contain"}]}],"#,
        r#""default_composition":"pip"}"#
    );
    assert_eq!(text, expected);
    let (back, warnings) = from_json(text.as_bytes()).unwrap();
    assert_eq!(back, pip());
    assert!(warnings.is_empty());
}

#[test]
fn side_by_side_grid_angles_and_group_in_pip_all_validate() {
    let mut sbs = base(2);
    sbs.compositions.push(comp(
        "sbs",
        vec![
            view_t("v1", rect(0, 0, 960, 1080)),
            view_t("v2", rect(960, 0, 960, 1080)),
        ],
    ));
    assert!(sbs.validate().is_ok());

    let mut grid = base(4);
    let cells = [(0, 0), (960, 0), (0, 540), (960, 540)];
    let views = cells
        .iter()
        .enumerate()
        .map(|(i, (x, y))| view_t(&format!("v{}", i + 1), rect(*x, *y, 960, 540)))
        .collect();
    grid.compositions.push(comp("grid", views));
    assert!(grid.validate().is_ok());

    let mut angles = base(3);
    angles.alternate_groups.push(AlternateGroup::new(
        gid("g"),
        Provenance::Native,
        vec![tid("v1"), tid("v2"), tid("v3")],
    ));
    assert!(angles.validate().is_ok());

    let mut pg = base(3);
    pg.alternate_groups.push(AlternateGroup::new(
        gid("g"),
        Provenance::Meedya,
        vec![tid("v1"), tid("v2")],
    ));
    pg.compositions.push(comp(
        "pip",
        vec![view_g("g", full()), view_t("v3", rect(100, 100, 400, 225))],
    ));
    let text = to_json(&pg).unwrap();
    let (back, _) = from_json(text.as_bytes()).unwrap();
    assert_eq!(back, pg);
}

// ---- 6. Every error and warning, with a near miss ---------------------------

#[test]
fn limit_exceeded_and_near_miss() {
    let mut d = base(0);
    for i in 0..=MAX_ASSETS {
        d.assets.push(Asset::new(aid(&format!("x{i}"))));
    }
    assert_eq!(codes(&d), ["limit_exceeded"]);
    let mut ok = base(0);
    for i in 1..MAX_ASSETS {
        ok.assets.push(Asset::new(aid(&format!("x{i}"))));
    }
    assert!(ok.validate().is_ok());

    let mut t = base(1);
    t.tracks[0].raw = (0..=MAX_RAW_FIELDS_PER_TRACK)
        .map(|i| RawField::new(format!("n{i}"), "v"))
        .collect();
    assert_eq!(codes(&t), ["limit_exceeded"]);
    t.tracks[0].raw = vec![RawField::new("n", "x".repeat(MAX_RAW_TEXT_BYTES))];
    assert!(t.validate().is_ok());
    t.tracks[0].raw = vec![RawField::new("n", "x".repeat(MAX_RAW_TEXT_BYTES + 1))];
    assert_eq!(codes(&t), ["limit_exceeded"]);
}

#[test]
fn duplicate_ids_per_kind() {
    let mut d = base(1);
    d.assets.push(Asset::new(aid("a")));
    d.tracks.push(VideoTrack::new(tid("v1"), aid("a")));
    d.alternate_groups.push(AlternateGroup::new(
        gid("g"),
        Provenance::Meedya,
        vec![tid("v1")],
    ));
    d.alternate_groups.push(AlternateGroup::new(
        gid("g"),
        Provenance::Meedya,
        vec![tid("v1")],
    ));
    d.compositions.push(comp("c", vec![view_t("v1", full())]));
    d.compositions.push(comp("c", vec![view_t("v1", full())]));
    let c = codes(&d);
    assert_eq!(c.iter().filter(|x| **x == "duplicate_id").count(), 4);
    // Near miss: the same text in different kinds is fine.
    let mut ok = base(1);
    ok.alternate_groups.push(AlternateGroup::new(
        gid("a"),
        Provenance::Meedya,
        vec![tid("v1")],
    ));
    assert!(ok.validate().is_ok());
}

#[test]
fn native_ids_invalid_and_flags() {
    let mut d = base(1);
    d.tracks[0].native_id = Some(NativeTrackId::Mp4 { track_id: 0 });
    assert_eq!(codes(&d), ["invalid_native_id"]);
    d.tracks[0].native_id = Some(NativeTrackId::Mp4 { track_id: 1 });
    assert!(d.validate().is_ok());

    d.tracks[0].mp4_header = Some(Mp4TrackHeader::new(
        0x0100_0000,
        0,
        0,
        Mp4TrackHeader::IDENTITY_MATRIX,
        0,
        0,
    ));
    assert_eq!(codes(&d), ["invalid_mp4_flags"]);
    d.tracks[0].mp4_header = Some(Mp4TrackHeader::new(
        0x00FF_FFFF,
        0,
        0,
        Mp4TrackHeader::IDENTITY_MATRIX,
        0,
        0,
    ));
    assert!(d.validate().is_ok());
}

#[test]
fn unknown_references() {
    let mut d = base(1);
    d.tracks.push(VideoTrack::new(tid("v2"), aid("missing")));
    d.alternate_groups.push(AlternateGroup::new(
        gid("g"),
        Provenance::Meedya,
        vec![tid("nope")],
    ));
    d.compositions.push(comp(
        "c",
        vec![view_t("nope", full()), view_g("nogroup", full())],
    ));
    d.default_composition = Some(cid("none"));
    let c = codes(&d);
    assert_eq!(c.iter().filter(|x| **x == "unknown_reference").count(), 5);
    let mut ok = base(1);
    ok.compositions.push(comp("c", vec![view_t("v1", full())]));
    ok.default_composition = Some(cid("c"));
    assert!(ok.validate().is_ok());
}

#[test]
fn group_faults() {
    let mut d = base(2);
    d.alternate_groups.push(AlternateGroup::new(
        gid("empty"),
        Provenance::Meedya,
        vec![],
    ));
    d.alternate_groups.push(AlternateGroup::new(
        gid("rep"),
        Provenance::Meedya,
        vec![tid("v1"), tid("v1")],
    ));
    d.alternate_groups.push(AlternateGroup::new(
        gid("other"),
        Provenance::Meedya,
        vec![tid("v1")],
    ));
    let mut dn = AlternateGroup::new(gid("dn"), Provenance::Meedya, vec![tid("v2")]);
    dn.default = Some(tid("v1"));
    d.alternate_groups.push(dn);
    assert_eq!(
        codes(&d),
        [
            "empty_group",
            "repeated_group_member",
            "track_in_several_groups",
            "default_not_in_group"
        ]
    );

    let mut ok = base(2);
    let mut g = AlternateGroup::new(gid("g"), Provenance::Meedya, vec![tid("v1"), tid("v2")]);
    g.default = Some(tid("v2"));
    ok.alternate_groups.push(g);
    assert!(ok.validate().is_ok());
}

#[test]
fn composition_faults_and_near_misses() {
    let mut d = base(1);
    d.compositions.push(comp("empty", vec![]));
    assert_eq!(codes(&d), ["empty_composition"]);

    let mut d = base(1);
    let mut c = comp("c", vec![view_t("v1", full())]);
    c.canvas = Canvas::new(r(0), r(1080));
    d.compositions.push(c);
    assert_eq!(codes(&d), ["invalid_canvas"]);
    let mut d = base(1);
    let mut c = comp("c", vec![view_t("v1", full())]);
    c.canvas = Canvas::new(r(65_536), r(1));
    d.compositions.push(c);
    assert!(d.validate().is_ok());
    let mut d = base(1);
    let mut c = comp("c", vec![view_t("v1", full())]);
    c.canvas = Canvas::new(r(65_537), r(1));
    d.compositions.push(c);
    assert_eq!(codes(&d), ["invalid_canvas"]);

    for bad in [
        rect(0, 0, 0, 10),
        rect(0, 0, 10, -1),
        rect(1_000_001, 0, 10, 10),
        rect(-1_000_001, 0, 10, 10),
    ] {
        let mut d = base(1);
        d.compositions.push(comp("c", vec![view_t("v1", bad)]));
        assert!(codes(&d).contains(&"invalid_rect"), "{bad:?}");
    }
    let mut d = base(1);
    d.compositions.push(comp(
        "c",
        vec![view_t("v1", rect(-1_000_000, 1_000_000, 1_000_000, 1))],
    ));
    assert!(!codes(&d).contains(&"invalid_rect"));
}

#[test]
fn native_group_disagrees_and_near_miss() {
    let hdr = |g| {
        Some(Mp4TrackHeader::new(
            3,
            0,
            g,
            Mp4TrackHeader::IDENTITY_MATRIX,
            0,
            0,
        ))
    };
    let build = |a: i16, b: i16, second_asset: &str| {
        let mut d = base(2);
        d.assets.push(Asset::new(aid("b")));
        d.tracks[0].mp4_header = hdr(a);
        d.tracks[1].mp4_header = hdr(b);
        d.tracks[1].asset = aid(second_asset);
        d.alternate_groups.push(AlternateGroup::new(
            gid("g"),
            Provenance::Native,
            vec![tid("v1"), tid("v2")],
        ));
        d
    };
    assert!(codes(&build(1, 1, "a")).is_empty());
    assert_eq!(codes(&build(1, 2, "a")), ["native_group_disagrees"]);
    assert_eq!(codes(&build(0, 0, "a")), ["native_group_disagrees"]);
    assert_eq!(codes(&build(1, 1, "b")), ["native_group_disagrees"]);
    // Not native: never checked. No headers: nothing to compare.
    let mut d = build(1, 2, "a");
    d.alternate_groups[0] =
        AlternateGroup::new(gid("g"), Provenance::Meedya, vec![tid("v1"), tid("v2")]);
    assert!(codes(&d).is_empty());
    let mut d = base(2);
    d.alternate_groups.push(AlternateGroup::new(
        gid("g"),
        Provenance::Native,
        vec![tid("v1"), tid("v2")],
    ));
    assert!(codes(&d).is_empty());
}

#[test]
fn view_outside_canvas_is_warned_only_when_wholly_outside() {
    let check = |rc: Rect| {
        let mut d = base(1);
        d.compositions.push(comp("c", vec![view_t("v1", rc)]));
        codes(&d)
    };
    assert!(check(rect(1800, 1000, 400, 400)).is_empty()); // partly outside
    assert!(check(rect(-100, -100, 101, 101)).is_empty()); // one pixel in
    assert_eq!(check(rect(-100, 0, 100, 100)), ["view_outside_canvas"]); // touching left edge
    assert_eq!(check(rect(1920, 0, 10, 10)), ["view_outside_canvas"]);
    assert_eq!(check(rect(0, -50, 10, 50)), ["view_outside_canvas"]);
    assert_eq!(check(rect(0, 1080, 10, 10)), ["view_outside_canvas"]);
    // A fractional edge just inside.
    let inside = Rect::new(Rational::new(-1, 2).unwrap(), r(0), r(1), r(1));
    assert!(check(inside).is_empty());
}

#[test]
fn default_not_actionable_and_near_miss() {
    for (p, warn) in [
        (Provenance::Archival, true),
        (Provenance::Unknown, true),
        (Provenance::Native, false),
        (Provenance::Translated, false),
        (Provenance::Meedya, false),
    ] {
        let mut d = base(1);
        let mut c = comp("c", vec![view_t("v1", full())]);
        c.provenance = p;
        d.compositions.push(c);
        d.default_composition = Some(cid("c"));
        assert_eq!(
            codes(&d),
            if warn {
                vec!["default_not_actionable"]
            } else {
                vec![]
            }
        );
    }
}

// ---- 7. Same slot -------------------------------------------------------------

#[test]
fn same_slot_rules() {
    // Two alternates of one group together.
    let mut d = base(2);
    d.alternate_groups.push(AlternateGroup::new(
        gid("g"),
        Provenance::Meedya,
        vec![tid("v1"), tid("v2")],
    ));
    d.compositions.push(comp(
        "c",
        vec![view_t("v1", full()), view_t("v2", rect(0, 0, 10, 10))],
    ));
    assert_eq!(codes(&d), ["same_slot_shown_twice"]);
    // A group with its own member.
    d.compositions[0] = comp(
        "c",
        vec![view_g("g", full()), view_t("v2", rect(0, 0, 10, 10))],
    );
    assert_eq!(codes(&d), ["same_slot_shown_twice"]);
    // The same track twice.
    let mut d2 = base(1);
    d2.compositions.push(comp(
        "c",
        vec![view_t("v1", full()), view_t("v1", rect(0, 0, 10, 10))],
    ));
    let v = d2.validate();
    assert_eq!(
        v.errors,
        vec![ModelError::SameSlotShownTwice {
            composition: cid("c"),
            first_view: 0,
            second_view: 1
        }]
    );
    // Two different groups are allowed.
    let mut d3 = base(4);
    d3.alternate_groups.push(AlternateGroup::new(
        gid("g1"),
        Provenance::Meedya,
        vec![tid("v1"), tid("v2")],
    ));
    d3.alternate_groups.push(AlternateGroup::new(
        gid("g2"),
        Provenance::Meedya,
        vec![tid("v3"), tid("v4")],
    ));
    d3.compositions.push(comp(
        "c",
        vec![view_g("g1", full()), view_g("g2", rect(0, 0, 10, 10))],
    ));
    assert!(d3.validate().is_ok());
}

// ---- 8. Native ids per asset -------------------------------------------------------

#[test]
fn native_id_unique_per_asset_only() {
    let mut d = base(0);
    d.assets.push(Asset::new(aid("b")));
    for (t, a) in [("v1", "a"), ("v2", "b")] {
        let mut tr = VideoTrack::new(tid(t), aid(a));
        tr.native_id = Some(NativeTrackId::Mp4 { track_id: 1 });
        d.tracks.push(tr);
    }
    assert!(d.validate().is_ok());
    let mut tr = VideoTrack::new(tid("v3"), aid("a"));
    tr.native_id = Some(NativeTrackId::Mp4 { track_id: 1 });
    d.tracks.push(tr);
    assert_eq!(
        d.validate().errors,
        vec![ModelError::DuplicateNativeId {
            asset: aid("a"),
            first: tid("v1"),
            second: tid("v3")
        }]
    );
    // Same number, different scheme: not a clash.
    d.tracks[2].native_id = Some(NativeTrackId::Matroska { track_uid: 1 });
    assert!(d.validate().is_ok());
}

// ---- 9. Everything reported, in order; limits alone --------------------------------

#[test]
fn several_faults_are_all_reported_in_document_order() {
    let mut d = base(1);
    d.assets.push(Asset::new(aid("a"))); // duplicate id
    d.tracks[0].native_id = Some(NativeTrackId::Mp4 { track_id: 0 }); // invalid native
    d.alternate_groups
        .push(AlternateGroup::new(gid("g"), Provenance::Meedya, vec![])); // empty group
    d.compositions.push(comp("c", vec![])); // empty composition
    d.default_composition = Some(cid("zzz")); // unknown ref
    assert_eq!(
        codes(&d),
        [
            "duplicate_id",
            "invalid_native_id",
            "empty_group",
            "empty_composition",
            "unknown_reference"
        ]
    );
}

#[test]
fn over_limit_documents_return_only_limit_errors() {
    let mut d = base(0);
    for i in 0..=MAX_TRACKS {
        d.tracks
            .push(VideoTrack::new(tid(&format!("v{i}")), aid("missing")));
    }
    d.alternate_groups
        .push(AlternateGroup::new(gid("g"), Provenance::Meedya, vec![]));
    let v = d.validate();
    assert!(!v.errors.is_empty());
    assert!(v
        .errors
        .iter()
        .all(|e| matches!(e, ModelError::LimitExceeded { .. })));
    assert!(v.warnings.is_empty());
}

// ---- 10. Unknown fields and versions ------------------------------------------------------

#[test]
fn unknown_fields_survive_at_all_six_levels() {
    let json = r#"{"schema_version":1,"future_doc":1,
      "assets":[{"id":"a","future_asset":{"k":[1,2]}}],
      "tracks":[{"id":"v1","asset":"a","future_track":"t"},{"id":"v2","asset":"a"}],
      "alternate_groups":[{"id":"g","provenance":"native","members":["v1","v2"],"future_group":true}],
      "compositions":[{"id":"c","provenance":"meedya","canvas":{"width":"1920","height":"1080"},
        "views":[{"source":{"alternate_group":"g"},"rect":{"x":"0","y":"0","width":"1920","height":"1080"},"future_view":null}],
        "future_comp":"c"}]}"#;
    let (doc, _) = from_json(json.as_bytes()).unwrap();
    assert!(doc.unknown_fields().contains_key("future_doc"));
    assert!(doc.assets[0].unknown_fields().contains_key("future_asset"));
    assert!(doc.tracks[0].unknown_fields().contains_key("future_track"));
    assert!(doc.alternate_groups[0]
        .unknown_fields()
        .contains_key("future_group"));
    assert!(doc.compositions[0]
        .unknown_fields()
        .contains_key("future_comp"));
    assert!(doc.compositions[0].views[0]
        .unknown_fields()
        .contains_key("future_view"));
    let out = to_json(&doc).unwrap();
    let again: serde_json::Value = serde_json::from_str(&out).unwrap();
    let orig: serde_json::Value = serde_json::from_str(json).unwrap();
    assert_eq!(again["future_doc"], orig["future_doc"]);
    assert_eq!(
        again["assets"][0]["future_asset"],
        orig["assets"][0]["future_asset"]
    );
    assert_eq!(
        again["tracks"][0]["future_track"],
        orig["tracks"][0]["future_track"]
    );
    assert_eq!(
        again["alternate_groups"][0]["future_group"],
        orig["alternate_groups"][0]["future_group"]
    );
    assert_eq!(
        again["compositions"][0]["future_comp"],
        orig["compositions"][0]["future_comp"]
    );
    assert_eq!(
        again["compositions"][0]["views"][0]["future_view"],
        orig["compositions"][0]["views"][0]["future_view"]
    );
}

#[test]
fn other_versions_are_refused_even_when_the_rest_has_another_shape() {
    for v in ["0", "2", "99"] {
        let json = format!(r#"{{"schema_version":{v},"assets":"not a list","tracks":42}}"#);
        match from_json(json.as_bytes()) {
            Err(DocumentError::UnsupportedVersion { found, supported }) => {
                assert_eq!(found.to_string(), v);
                assert_eq!(supported, SCHEMA_VERSION);
            }
            other => panic!("{other:?}"),
        }
        assert!(matches!(
            from_json_unchecked(json.as_bytes()),
            Err(DocumentError::UnsupportedVersion { .. })
        ));
    }
    assert!(matches!(from_json(b"{}"), Err(DocumentError::Json(_))));
    let mut d = base(0);
    d.schema_version = 2;
    assert!(matches!(
        to_json(&d),
        Err(DocumentError::UnsupportedVersion { .. })
    ));
}

#[test]
fn unchecked_reads_a_broken_document_that_checked_refuses() {
    let json = r#"{"schema_version":1,"compositions":[{"id":"c","provenance":"meedya","canvas":{"width":"0","height":"1"},"views":[]}]}"#;
    assert!(matches!(from_json(json.as_bytes()), Err(DocumentError::Invalid(e)) if e.len() == 2));
    assert!(from_json_unchecked(json.as_bytes()).is_ok());
    let mut bad = base(0);
    bad.compositions.push(comp("c", vec![]));
    assert!(matches!(to_json(&bad), Err(DocumentError::Invalid(_))));
}

// ---- 11. Hostile JSON ----------------------------------------------------------------------------

#[test]
fn oversized_cut_short_and_deeply_nested_json_are_errors() {
    let big = vec![b' '; MAX_DOCUMENT_BYTES + 1];
    assert!(matches!(
        from_json(&big),
        Err(DocumentError::TooLarge { .. })
    ));
    assert!(matches!(
        from_json_unchecked(&big),
        Err(DocumentError::TooLarge { .. })
    ));

    let text = to_json(&pip()).unwrap();
    for cut in [0, 1, text.len() / 2, text.len() - 1] {
        assert!(from_json(&text.as_bytes()[..cut]).is_err());
    }
    let deep = format!(
        r#"{{"schema_version":1,"x":{}{}}}"#,
        "[".repeat(100_000),
        "]".repeat(100_000)
    );
    assert!(matches!(
        from_json(deep.as_bytes()),
        Err(DocumentError::Json(_))
    ));
    assert!(from_json(b"\xff\xfe").is_err());
    assert!(from_json(b"[]").is_err());
}

#[test]
fn oversized_output_is_refused() {
    let mut d = base(1);
    // 64 raw fields of 4096 bytes each is ~260 KiB, so push the extra through
    // many tracks: 256 tracks x 64 x 4096 would be 64 MiB.
    for t in &mut d.tracks {
        t.raw = (0..64)
            .map(|i| RawField::new(format!("n{i}"), "x".repeat(MAX_RAW_TEXT_BYTES)))
            .collect();
    }
    for i in 2..=8 {
        let mut t = VideoTrack::new(tid(&format!("v{i}")), aid("a"));
        t.raw = (0..64)
            .map(|i| RawField::new(format!("n{i}"), "x".repeat(MAX_RAW_TEXT_BYTES)))
            .collect();
        d.tracks.push(t);
    }
    assert!(d.validate().is_ok());
    assert!(matches!(to_json(&d), Err(DocumentError::TooLarge { .. })));
}

// ---- 12 (see validate.rs: hash maps only, no nested searches) ------------------------------------

#[test]
fn largest_allowed_document_validates() {
    let mut d = VideoPresentation::new();
    for i in 0..MAX_ASSETS {
        d.assets.push(Asset::new(aid(&format!("a{i}"))));
    }
    for i in 0..MAX_TRACKS {
        let mut t = VideoTrack::new(tid(&format!("t{i}")), aid(&format!("a{}", i % MAX_ASSETS)));
        t.native_id = Some(NativeTrackId::Mp4 {
            track_id: (i + 1) as u32,
        });
        d.tracks.push(t);
    }
    for i in 0..MAX_ALTERNATE_GROUPS.min(MAX_TRACKS / 2) {
        d.alternate_groups.push(AlternateGroup::new(
            gid(&format!("g{i}")),
            Provenance::Meedya,
            vec![tid(&format!("t{}", 2 * i)), tid(&format!("t{}", 2 * i + 1))],
        ));
    }
    for c in 0..MAX_COMPOSITIONS {
        let views = (0..MAX_VIEWS_PER_COMPOSITION)
            .map(|v| view_t(&format!("t{}", 2 * v), rect(0, 0, 10, 10)))
            .collect();
        d.compositions.push(comp(&format!("c{c}"), views));
    }
    let v = d.validate();
    assert!(v.is_ok(), "{:?}", v.errors);
}

// ---- Slice 3: rotation and mirroring on a view --------------------------

#[test]
fn rotation_and_mirroring_defaults_are_not_written() {
    let v = view_t("v1", full());
    assert_eq!(v.rotation, Rotation::Rotate0);
    assert!(!v.mirrored);
    let text = serde_json::to_string(&v).unwrap();
    assert!(
        !text.contains("rotation") && !text.contains("mirrored"),
        "{text}"
    );
    // (The fixed-text test above is unchanged and still passes.)
}

#[test]
fn rotation_and_mirroring_round_trip_and_keep_version_one() {
    let mut d = base(1);
    let mut v = view_t("v1", rect(0, 0, 1080, 1920));
    v.rotation = Rotation::Rotate90;
    v.mirrored = true;
    d.compositions.push(comp("c", vec![v]));
    let text = to_json(&d).unwrap();
    assert!(
        text.contains(r#""fit":"contain","rotation":"rotate90","mirrored":true"#),
        "{text}"
    );
    assert!(text.starts_with(r#"{"schema_version":1,"#));
    let (back, _) = from_json(text.as_bytes()).unwrap();
    assert_eq!(back, d);
    for (word, rot) in [
        ("rotate0", Rotation::Rotate0),
        ("rotate180", Rotation::Rotate180),
        ("rotate270", Rotation::Rotate270),
    ] {
        let t = text.replace("rotate90", word);
        let (b, _) = from_json(t.as_bytes()).unwrap();
        assert_eq!(b.compositions[0].views[0].rotation, rot);
    }
    // The spelling of a default is accepted when read.
    let t = text.replace(
        r#""rotation":"rotate90","mirrored":true"#,
        r#""rotation":"rotate0","mirrored":false"#,
    );
    let (b, _) = from_json(t.as_bytes()).unwrap();
    assert_eq!(b.compositions[0].views[0].rotation, Rotation::Rotate0);
    assert!(!b.compositions[0].views[0].mirrored);
}

#[test]
fn an_unknown_rotation_word_is_refused() {
    let mut d = base(1);
    let mut v = view_t("v1", full());
    v.rotation = Rotation::Rotate90;
    d.compositions.push(comp("c", vec![v]));
    let text = to_json(&d).unwrap().replace("rotate90", "rotate45");
    assert!(matches!(
        from_json(text.as_bytes()),
        Err(DocumentError::Json(_))
    ));
    let text = to_json(&d).unwrap().replace("rotate90", "Rotate90");
    assert!(matches!(
        from_json(text.as_bytes()),
        Err(DocumentError::Json(_))
    ));
    // A rotated view is still checked like any other (same slot twice).
    let mut d = base(1);
    let mut a = view_t("v1", full());
    a.rotation = Rotation::Rotate180;
    let mut b = view_t("v1", full());
    b.mirrored = true;
    d.compositions.push(comp("c", vec![a, b]));
    assert_eq!(codes(&d), vec!["same_slot_shown_twice"]);
}

// ---- 16. Matroska identifiers as text; view identifiers ------------------------

#[test]
fn a_track_uid_has_one_spelling_and_is_at_least_one() {
    let read = |uid: &str| {
        serde_json::from_str::<NativeTrackId>(&format!(
            r#"{{"scheme":"matroska","track_uid":"{uid}"}}"#
        ))
    };
    for bad in ["0", "007", "00", "01", "18446744073709551616", ""] {
        assert!(read(bad).is_err(), "{bad:?} was accepted");
    }
    for (good, n) in [("1", 1), ("10", 10), ("18446744073709551615", u64::MAX)] {
        assert_eq!(
            read(good).unwrap(),
            NativeTrackId::Matroska { track_uid: n }
        );
    }
    // The whole document is refused, checked or not.
    let doc = |uid: &str| {
        format!(
            r#"{{"schema_version":1,"assets":[{{"id":"a"}}],"tracks":[{{"id":"v1","asset":"a","native_id":{{"scheme":"matroska","track_uid":"{uid}"}}}}]}}"#
        )
    };
    assert!(from_json_unchecked(doc("007").as_bytes()).is_err());
    assert!(from_json(doc("7").as_bytes()).is_ok());
}

fn view_named(track: &str, id: &str) -> View {
    let mut v = view_t(track, full());
    v.id = Some(ViewId::new(id).unwrap());
    v
}

#[test]
fn view_ids_are_unique_within_one_composition_only() {
    let mut d = base(2);
    d.compositions.push(comp(
        "c",
        vec![view_named("v1", "x"), view_named("v2", "x")],
    ));
    assert_eq!(
        d.validate().errors,
        vec![ModelError::DuplicateViewId {
            composition: cid("c"),
            id: ViewId::new("x").unwrap(),
            first_view: 0,
            second_view: 1
        }]
    );
    assert_eq!(codes(&d), ["duplicate_view_id"]);

    let mut ok = base(2);
    ok.compositions.push(comp(
        "c",
        vec![view_named("v1", "x"), view_named("v2", "y")],
    ));
    ok.compositions.push(comp("d", vec![view_named("v1", "x")]));
    assert!(ok.validate().is_ok());
    let text = to_json(&ok).unwrap();
    assert!(text.contains(r#""views":[{"id":"x","source":"#));
    assert_eq!(from_json(text.as_bytes()).unwrap().0, ok);
}

#[test]
fn a_bad_view_id_is_refused() {
    let json = |id: &str| {
        format!(
            r#"{{"schema_version":1,"assets":[{{"id":"a"}}],"tracks":[{{"id":"v1","asset":"a"}}],"compositions":[{{"id":"c","provenance":"meedya","canvas":{{"width":"1","height":"1"}},"views":[{{"id":{id},"source":{{"track":"v1"}},"rect":{{"x":"0","y":"0","width":"1","height":"1"}}}}]}}]}}"#
        )
    };
    assert!(from_json(json(r#""main""#).as_bytes()).is_ok());
    for bad in [r#""""#, r#""a b""#, "5", "null"] {
        assert!(
            from_json(json(bad).as_bytes()).is_err(),
            "{bad} was accepted"
        );
    }
}
