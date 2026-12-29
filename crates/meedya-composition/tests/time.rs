// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.

//! Slice 4 (issue #166): the time map, the exact mapping both ways, extents,
//! gaps, visible ranges, validation and JSON. Every worked example of
//! `docs/plans/issue-161-slice4-spec.md` sections 6 and 7 that does not need
//! an MP4 file is checked here with its exact numbers (the MP4 rows are in
//! `src/mp4_timing.rs`).

use meedya_composition::*;

fn q(s: &str) -> Rational {
    s.parse().unwrap()
}
fn r(n: i64) -> Rational {
    Rational::from_integer(n)
}
fn rng(a: &str, b: Option<&str>) -> TimeRange {
    TimeRange::new(q(a), b.map(q))
}
fn seg(a: &str, b: Option<&str>, s: &str) -> TimeSegment {
    TimeSegment::new(q(a), b.map(q), q(s))
}
fn map(segs: Vec<TimeSegment>) -> TimeMap {
    TimeMap::new(Provenance::Translated, segs)
}
fn tid(s: &str) -> TrackId {
    TrackId::new(s).unwrap()
}
fn aid(s: &str) -> AssetId {
    AssetId::new(s).unwrap()
}
fn gid(s: &str) -> GroupId {
    GroupId::new(s).unwrap()
}
fn cid(s: &str) -> CompositionId {
    CompositionId::new(s).unwrap()
}

// Section 6 maps.
fn m3() -> TimeMap {
    map(vec![seg("1/2", Some("21/2"), "0")])
}
fn m4() -> TimeMap {
    map(vec![seg("0", Some("1001/100"), "1001/15000")])
}
fn m5() -> TimeMap {
    map(vec![seg("0", Some("2"), "0"), seg("3", Some("6"), "2")])
}
fn m6() -> TimeMap {
    map(vec![seg("0", Some("2"), "0"), seg("2", Some("12"), "0")])
}
fn m19() -> TimeMap {
    map(vec![seg(
        "1/4294967291",
        Some("11/4294967291"),
        "1/4294967279",
    )])
}

#[test]
fn a_both_ways_over_the_gap_map() {
    let m = m5();
    let at = |t: &str| m.source_at(q(t)).unwrap();
    assert_eq!(at("0"), Some(q("0")));
    assert_eq!(at("3/2"), Some(q("3/2")));
    assert_eq!(at("2"), None);
    assert_eq!(at("5/2"), None);
    assert_eq!(at("3"), Some(q("2")));
    assert_eq!(at("9/2"), Some(q("7/2")));
    assert_eq!(at("6"), None);
    assert_eq!(at("-1"), None);
    let back = |s: &str| m.composition_at(q(s)).unwrap();
    assert_eq!(back("1"), vec![q("1")]);
    assert_eq!(back("2"), vec![q("3")]);
    assert_eq!(back("4"), vec![q("5")]);
    assert_eq!(back("5"), Vec::<Rational>::new());
    assert_eq!(
        m.gaps(rng("-1", Some("8"))),
        vec![
            rng("-1", Some("0")),
            rng("2", Some("3")),
            rng("6", Some("8"))
        ]
    );
    assert_eq!(
        m.gaps(rng("0", None)),
        vec![rng("2", Some("3")), rng("6", None)]
    );
    assert_eq!(m.covered(), vec![rng("0", Some("2")), rng("3", Some("6"))]);
    assert_eq!(m.extent(), Some(rng("0", Some("6"))));
}

#[test]
fn b_media_used_twice() {
    let m = m6();
    let back = |s: &str| m.composition_at(q(s)).unwrap();
    assert_eq!(back("0"), vec![q("0"), q("2")]);
    assert_eq!(back("1"), vec![q("1"), q("3")]);
    assert_eq!(back("2"), vec![q("4")]);
    assert_eq!(back("5"), vec![q("7")]);
    assert_eq!(back("10"), Vec::<Rational>::new());
    assert_eq!(m.source_at(q("2")).unwrap(), Some(q("0")));
    assert_eq!(m.covered(), vec![rng("0", Some("12"))]);
}

#[test]
fn c_pre_roll_is_never_shown() {
    let m = m4();
    assert_eq!(m.source_at(q("0")).unwrap(), Some(q("1001/15000")));
    assert_eq!(m.composition_at(q("0")).unwrap(), Vec::<Rational>::new());
    assert_eq!(
        m.composition_at(q("1001/10000")).unwrap(),
        vec![q("1001/30000")]
    );
    assert_eq!(m.start_offset().unwrap(), Some(q("-1001/15000")));
}

#[test]
fn row_3_offset_and_gap() {
    let m = m3();
    assert_eq!(m.start_offset().unwrap(), Some(q("1/2")));
    assert_eq!(m.gaps(rng("0", Some("21/2"))), vec![rng("0", Some("1/2"))]);
}

#[test]
fn d_three_tracks_three_clocks() {
    let p = map(vec![seg("0", Some("10"), "0")]);
    let qm = map(vec![seg("1/4", Some("10"), "1/60")]);
    let rm = map(vec![seg("1/2", Some("19/2"), "1/100")]);
    assert_eq!(p.start_offset().unwrap(), Some(r(0)));
    assert_eq!(qm.start_offset().unwrap(), Some(q("7/30")));
    assert_eq!(rm.start_offset().unwrap(), Some(q("49/100")));
    let ext: Vec<TimeRange> = [&p, &qm, &rm].iter().map(|m| m.extent().unwrap()).collect();
    assert_eq!(union_extent(&ext), Some(rng("0", Some("10"))));
    assert_eq!(common_extent(&ext), Some(rng("1/2", Some("19/2"))));
    let at = |m: &TimeMap, t: &str| m.source_at(q(t)).unwrap();
    assert_eq!(at(&p, "1"), Some(q("1")));
    assert_eq!(at(&qm, "1"), Some(q("23/30")));
    assert_eq!(at(&rm, "1"), Some(q("51/100")));
    assert_eq!(at(&p, "39/4"), Some(q("39/4")));
    assert_eq!(at(&qm, "39/4"), Some(q("571/60")));
    assert_eq!(at(&rm, "39/4"), None);
}

#[test]
fn e_negative_start_built_by_hand() {
    let m = map(vec![seg("-1/2", Some("19/2"), "-1/30")]);
    assert_eq!(m.start_offset().unwrap(), Some(q("-7/15")));
    assert_eq!(m.source_at(q("0")).unwrap(), Some(q("7/15")));
    assert_eq!(m.composition_at(q("0")).unwrap(), vec![q("-7/15")]);
    assert_eq!(
        m.gaps(rng("-1", Some("10"))),
        vec![rng("-1", Some("-1/2")), rng("19/2", Some("10"))]
    );
}

#[test]
fn f_different_frame_rates_nothing_rounds_to_a_frame() {
    let a = map(vec![seg("0", Some("1001/100"), "0")]);
    let b = map(vec![seg("0", Some("10"), "0")]);
    let t = q("1001/1000"); // frame 24 of 24000/1001 fps
    assert_eq!(t, Rational::new(24 * 1001, 24000).unwrap());
    assert_eq!(a.source_at(t).unwrap(), Some(t));
    assert_eq!(b.source_at(t).unwrap(), Some(t));
    // 25.025 frames into the second track
    assert_eq!(Rational::new(1001 * 25, 1000).unwrap(), q("1001/40"));
    assert_eq!(
        common_extent(&[a.extent().unwrap(), b.extent().unwrap()]),
        Some(rng("0", Some("10")))
    );
}

#[test]
fn g_not_exact() {
    let m = m19();
    assert_eq!(
        m.source_at(q("1/4294967291")).unwrap(),
        Some(q("1/4294967279"))
    );
    assert_eq!(m.source_at(q("2/4294967291")), Err(TimeError::NotExact));
    assert_eq!(
        m.composition_at(q("1/4294967279")).unwrap(),
        vec![q("1/4294967291")]
    );
    assert_eq!(
        m.composition_at(q("2/4294967279")),
        Err(TimeError::NotExact)
    );
    assert_eq!(m.start_offset(), Err(TimeError::NotExact));
}

#[test]
fn h_a_view_that_comes_and_goes() {
    let shown = [rng("1", Some("4")), rng("8", Some("12"))];
    assert_eq!(
        visible_ranges(&m5(), Some(&shown)),
        vec![rng("1", Some("2")), rng("3", Some("4"))]
    );
    assert_eq!(
        visible_ranges(&m6(), Some(&shown)),
        vec![rng("1", Some("4")), rng("8", Some("12"))]
    );
    assert_eq!(visible_ranges(&m6(), None), vec![rng("0", Some("12"))]);
    // touching results are joined; open ends work
    let touching = [rng("1", Some("4")), rng("4", Some("6"))];
    assert_eq!(
        visible_ranges(&m6(), Some(&touching)),
        vec![rng("1", Some("6"))]
    );
    let open = map(vec![seg("0", None, "0")]);
    assert_eq!(
        visible_ranges(&open, Some(&[rng("5", None)])),
        vec![rng("5", None)]
    );
    assert_eq!(
        visible_ranges(&open, Some(&[rng("5", Some("6"))])),
        vec![rng("5", Some("6"))]
    );
    assert!(visible_ranges(&m5(), Some(&[rng("2", Some("3"))])).is_empty());
}

#[test]
fn view_is_shown_at() {
    let rc = Rect::new(r(0), r(0), r(10), r(10));
    let mut v = View::new(ViewSource::Track(tid("v1")), rc);
    assert!(v.is_shown_at(r(1_000_000)));
    v.shown = Some(vec![rng("1", Some("4")), rng("8", None)]);
    assert!(!v.is_shown_at(q("1/2")));
    assert!(v.is_shown_at(r(1)));
    assert!(v.is_shown_at(q("7/2")));
    assert!(!v.is_shown_at(r(4)));
    assert!(v.is_shown_at(r(8)));
    assert!(v.is_shown_at(r(9999)));
}

#[test]
fn json_fixed_text_and_round_trip() {
    let mut d = VideoPresentation::new();
    d.assets.push(Asset::new(aid("a")));
    let mut t = VideoTrack::new(tid("v1"), aid("a"));
    t.time_map = Some(m3());
    d.tracks.push(t);
    let text = to_json(&d).unwrap();
    assert!(text.contains(
        r#""time_map":{"provenance":"translated","segments":[{"start":"1/2","end":"21/2","source_start":"0"}]}"#
    ));
    assert!(text.starts_with(r#"{"schema_version":1,"#));
    let (back, w) = from_json(text.as_bytes()).unwrap();
    assert_eq!(back, d);
    assert!(w.is_empty());

    // An open end is left out.
    let open = map(vec![seg("0", None, "0")]);
    let j = serde_json::to_string(&open).unwrap();
    assert_eq!(
        j,
        r#"{"provenance":"translated","segments":[{"start":"0","source_start":"0"}]}"#
    );
    assert_eq!(serde_json::from_str::<TimeMap>(&j).unwrap(), open);

    // shown
    let rc = Rect::new(r(0), r(0), r(10), r(10));
    let mut v = View::new(ViewSource::Track(tid("v1")), rc);
    v.shown = Some(vec![rng("1", Some("4")), rng("8", Some("12"))]);
    let j = serde_json::to_string(&v).unwrap();
    assert!(j.contains(r#""shown":[{"start":"1","end":"4"},{"start":"8","end":"12"}]"#));
    assert_eq!(serde_json::from_str::<View>(&j).unwrap(), v);
    // absent fields stay absent
    let plain = serde_json::to_string(&View::new(ViewSource::Track(tid("v1")), rc)).unwrap();
    assert!(!plain.contains("shown"));
    assert!(!to_json(&VideoPresentation::new())
        .unwrap()
        .contains("time_map"));
}

#[test]
fn unknown_time_map_field_survives_and_version_stays_1() {
    let json = r#"{"schema_version":1,"assets":[{"id":"a"}],"tracks":[{"id":"v1","asset":"a","time_map":{"provenance":"native","segments":[{"start":"0","source_start":"0"}],"future":7}}]}"#;
    let (doc, _) = from_json(json.as_bytes()).unwrap();
    let m = doc.tracks[0].time_map.as_ref().unwrap();
    assert_eq!(
        m.unknown_fields().get("future"),
        Some(&serde_json::json!(7))
    );
    assert!(to_json(&doc).unwrap().contains(r#""future":7"#));
    assert_eq!(SCHEMA_VERSION, 1);
    assert_eq!(doc.schema_version, 1);
}

// ---- extents, gaps, edges --------------------------------------------------

#[test]
fn union_and_common_extents() {
    assert_eq!(union_extent(&[]), None);
    assert_eq!(common_extent(&[]), None);
    let one = rng("1", Some("2"));
    assert_eq!(union_extent(&[one]), Some(one));
    assert_eq!(common_extent(&[one]), Some(one));
    // no overlap, and touching only: nothing in common
    assert_eq!(common_extent(&[one, rng("3", Some("4"))]), None);
    assert_eq!(common_extent(&[one, rng("2", Some("4"))]), None);
    assert_eq!(
        union_extent(&[one, rng("3", Some("4"))]),
        Some(rng("1", Some("4")))
    );
    // one open: union open, common ends at the known end
    let open = rng("0", None);
    assert_eq!(union_extent(&[open, one]), Some(rng("0", None)));
    assert_eq!(common_extent(&[open, one]), Some(rng("1", Some("2"))));
    // all open
    assert_eq!(common_extent(&[open, rng("5", None)]), Some(rng("5", None)));
    assert_eq!(union_extent(&[open, rng("5", None)]), Some(rng("0", None)));
    // a known end at or before the latest start
    assert_eq!(common_extent(&[rng("0", Some("1")), rng("1", None)]), None);
}

#[test]
fn gaps_of_odd_ranges() {
    let m = m5();
    assert!(m.gaps(rng("5", Some("5"))).is_empty());
    assert!(m.gaps(rng("5", Some("4"))).is_empty());
    assert_eq!(m.gaps(rng("0", Some("2"))), Vec::<TimeRange>::new());
    assert_eq!(m.gaps(rng("1", Some("5/2"))), vec![rng("2", Some("5/2"))]);
    let empty = map(vec![]);
    assert_eq!(empty.gaps(rng("0", Some("1"))), vec![rng("0", Some("1"))]);
    assert_eq!(empty.extent(), None);
    assert_eq!(empty.start_offset().unwrap(), None);
    assert!(empty.covered().is_empty());
    assert_eq!(empty.source_at(r(0)).unwrap(), None);
    // an open last segment covers everything after its start
    let open = map(vec![seg("2", None, "0")]);
    assert_eq!(open.gaps(rng("0", None)), vec![rng("0", Some("2"))]);
    assert_eq!(open.source_at(r(99_999_999)).unwrap(), Some(q("99999997")));
}

#[test]
fn edges_of_segments() {
    let m = m5();
    // t equal to a start and to an end
    assert_eq!(m.source_at(r(3)).unwrap(), Some(r(2)));
    assert_eq!(m.source_at(r(6)).unwrap(), None);
    assert_eq!(m.source_at(r(2)).unwrap(), None);
    // touching segments are joined
    let t = map(vec![seg("0", Some("2"), "0"), seg("2", Some("4"), "7")]);
    assert_eq!(t.covered(), vec![rng("0", Some("4"))]);
    assert_eq!(t.source_at(r(2)).unwrap(), Some(r(7)));
    assert_eq!(t.source_at(q("3/2")).unwrap(), Some(q("3/2")));
    // an open segment joins what follows into an open range
    let o = map(vec![seg("0", None, "0"), seg("5", Some("6"), "0")]);
    assert_eq!(o.covered(), vec![rng("0", None)]);
}

#[test]
fn argument_limits_are_exact() {
    let m = map(vec![seg("0", None, "0")]);
    assert!(m.source_at(r(100_000_000)).is_ok());
    assert!(m.source_at(r(-100_000_000)).is_ok());
    assert_eq!(m.source_at(r(100_000_001)), Err(TimeError::OutOfRange));
    assert_eq!(m.source_at(r(-100_000_001)), Err(TimeError::OutOfRange));
    assert_eq!(m.source_at(q("200000001/2")), Err(TimeError::OutOfRange));
    assert!(m.composition_at(r(100_000_000)).is_ok());
    assert_eq!(m.composition_at(r(100_000_001)), Err(TimeError::OutOfRange));
    assert_eq!(
        m.composition_at(r(-100_000_001)),
        Err(TimeError::OutOfRange)
    );
    assert_eq!(TimeError::OutOfRange.code(), "out_of_range");
    assert_eq!(TimeError::NotExact.code(), "not_exact");
}

#[test]
fn the_wide_comparison_decides_before_reducing() {
    // The segment ends at 2/p; the media second is 1/q, so the working-out
    // time is 1/p + 1/q over a bottom number of about 2^64.
    let p = "4294967291";
    let m = map(vec![TimeSegment::new(
        q(&format!("1/{p}")),
        Some(q(&format!("2/{p}"))),
        r(0),
    )]);
    // 1/q is a hair above 1/p (by less than 2^-32 of anything): outside, so
    // the answer is "never", NOT an error, although it could not be held.
    assert_eq!(
        m.composition_at(q("1/4294967279")).unwrap(),
        Vec::<Rational>::new()
    );
    // 1/4294967295 is a hair below 1/p: inside, and cannot be held exactly.
    assert_eq!(
        m.composition_at(q("1/4294967295")),
        Err(TimeError::NotExact)
    );
    // a whole-number part that differs decides at once
    let far = map(vec![seg("0", Some("1/3"), "0")]);
    assert_eq!(far.composition_at(r(5)).unwrap(), Vec::<Rational>::new());
    assert_eq!(far.composition_at(r(0)).unwrap(), vec![r(0)]);
    // negative times
    let neg = map(vec![seg("-3", Some("-1/3"), "0")]);
    assert_eq!(neg.composition_at(r(0)).unwrap(), vec![r(-3)]);
    assert_eq!(
        neg.composition_at(q("8/3")).unwrap(),
        Vec::<Rational>::new()
    );
    assert_eq!(neg.composition_at(q("5/2")).unwrap(), vec![q("-1/2")]);
}

#[test]
fn there_and_back_for_every_example_map() {
    let maps = [m3(), m4(), m5(), m6()];
    let times = [
        "0", "1/3", "1/2", "1", "3/2", "2", "7/3", "5/2", "3", "4", "9/2", "5", "11", "-1",
    ];
    for m in &maps {
        for t in times {
            let t = q(t);
            if let Some(s) = m.source_at(t).unwrap() {
                let back = m.composition_at(s).unwrap();
                assert!(back.contains(&t), "{t} not in {back:?} for source {s}");
                for c in back {
                    assert_eq!(m.source_at(c).unwrap(), Some(s));
                }
            }
        }
    }
}

// ---- hand-built extremes: typed result, never a panic ---------------------

#[test]
fn hand_built_maps_never_panic() {
    let ext = [
        Rational::from_integer(i64::MIN),
        Rational::from_integer(i64::MAX),
        Rational::new(i64::MAX, 1 << 32).unwrap(),
        Rational::new(i64::MIN, 1 << 32).unwrap(),
        Rational::new(1, (1 << 32) - 1).unwrap(),
        r(0),
        r(100_000_000),
        r(-100_000_000),
    ];
    let mut segs = Vec::new();
    for a in ext {
        for b in ext {
            segs.push(TimeSegment::new(a, Some(b), b));
            segs.push(TimeSegment::new(b, None, a));
        }
    }
    let maps = [
        map(vec![]),
        map(segs.clone()),
        map(segs.iter().rev().copied().collect()),
        map(vec![segs[3], segs[3], segs[5]]),
    ];
    let args = [
        r(0),
        r(100_000_000),
        r(-100_000_000),
        q("99999999/3"),
        r(i64::MAX),
        r(i64::MIN),
    ];
    for m in &maps {
        for a in args {
            let _ = m.source_at(a);
            let _ = m.composition_at(a);
        }
        let _ = m.extent();
        let _ = m.start_offset();
        let _ = m.covered();
        for w in ext {
            for e in ext {
                let _ = m.gaps(TimeRange::new(w, Some(e)));
                let _ = m.gaps(TimeRange::new(w, None));
            }
        }
        let shown: Vec<TimeRange> = ext.iter().map(|x| TimeRange::new(*x, None)).collect();
        let _ = visible_ranges(m, Some(&shown));
        let _ = visible_ranges(m, None);
    }
    let all: Vec<TimeRange> = ext.iter().map(|x| TimeRange::new(*x, Some(*x))).collect();
    let _ = union_extent(&all);
    let _ = common_extent(&all);
}

// ---- validation ------------------------------------------------------------

fn base(n: usize) -> VideoPresentation {
    let mut d = VideoPresentation::new();
    d.assets.push(Asset::new(aid("a")));
    for i in 1..=n {
        d.tracks
            .push(VideoTrack::new(tid(&format!("v{i}")), aid("a")));
    }
    d
}
fn rc() -> Rect {
    Rect::new(r(0), r(0), r(100), r(100))
}
fn comp(views: Vec<View>) -> Composition {
    Composition::new(
        cid("c"),
        Provenance::Meedya,
        Canvas::new(r(100), r(100)),
        views,
    )
}
fn vt(t: &str) -> View {
    View::new(ViewSource::Track(tid(t)), rc())
}
fn codes(d: &VideoPresentation) -> Vec<&'static str> {
    let v = d.validate();
    v.errors
        .iter()
        .map(|e| e.code())
        .chain(v.warnings.iter().map(|w| w.code()))
        .collect()
}
fn with_map(segs: Vec<TimeSegment>) -> Vec<&'static str> {
    let mut d = base(1);
    d.tracks[0].time_map = Some(map(segs));
    codes(&d)
}

#[test]
fn time_map_errors_and_near_misses() {
    assert_eq!(with_map(vec![]), vec!["empty_time_map"]);
    assert!(with_map(vec![seg("0", Some("1"), "0")]).is_empty());
    // end <= start
    assert_eq!(
        with_map(vec![seg("1", Some("1"), "0")]),
        vec!["invalid_time_segment"]
    );
    assert_eq!(
        with_map(vec![seg("2", Some("1"), "0")]),
        vec!["invalid_time_segment"]
    );
    // touching fine, overlap not
    assert!(with_map(vec![seg("0", Some("1"), "0"), seg("1", Some("2"), "0")]).is_empty());
    assert_eq!(
        with_map(vec![seg("0", Some("2"), "0"), seg("3/2", Some("3"), "0")]),
        vec!["invalid_time_segment"]
    );
    // the segment right after an open one is flagged (once); the next is
    // judged against the one before it, so it is fine here
    assert_eq!(
        with_map(vec![
            seg("0", None, "0"),
            seg("5", Some("6"), "0"),
            seg("7", Some("8"), "0")
        ]),
        vec!["invalid_time_segment"]
    );
    // limits of the numbers, on each of the three fields
    assert!(with_map(vec![seg("-100000000", Some("100000000"), "100000000")]).is_empty());
    assert_eq!(
        with_map(vec![seg("-100000001", Some("0"), "0")]),
        vec!["invalid_time_segment"]
    );
    assert_eq!(
        with_map(vec![seg("0", Some("100000001"), "0")]),
        vec!["invalid_time_segment"]
    );
    assert_eq!(
        with_map(vec![seg("0", Some("1"), "-100000001")]),
        vec!["invalid_time_segment"]
    );
}

#[test]
fn segment_and_range_limits() {
    let many = |n: usize| -> Vec<TimeSegment> {
        (0..n as i64)
            .map(|i| TimeSegment::new(r(i), Some(r(i + 1)), r(0)))
            .collect()
    };
    assert!(with_map(many(4096)).is_empty());
    assert_eq!(with_map(many(4097)), vec!["limit_exceeded"]);
    let ranges = |n: usize| -> Vec<TimeRange> {
        (0..n as i64)
            .map(|i| TimeRange::new(r(i), Some(r(i + 1))))
            .collect()
    };
    let doc = |n: usize| {
        let mut d = base(1);
        let mut v = vt("v1");
        v.shown = Some(ranges(n));
        d.compositions.push(comp(vec![v]));
        d
    };
    assert!(codes(&doc(1024)).is_empty());
    assert_eq!(codes(&doc(1025)), vec!["limit_exceeded"]);
}

fn with_shown(shown: Option<Vec<TimeRange>>) -> Vec<&'static str> {
    let mut d = base(1);
    let mut v = vt("v1");
    v.shown = shown;
    d.compositions.push(comp(vec![v]));
    codes(&d)
}

#[test]
fn shown_errors_and_near_misses() {
    assert!(with_shown(None).is_empty());
    assert_eq!(with_shown(Some(vec![])), vec!["empty_shown"]);
    assert!(with_shown(Some(vec![rng("0", Some("1")), rng("1", None)])).is_empty());
    assert_eq!(
        with_shown(Some(vec![rng("1", Some("1"))])),
        vec!["invalid_shown_range"]
    );
    assert_eq!(
        with_shown(Some(vec![rng("0", Some("2")), rng("1", Some("3"))])),
        vec!["invalid_shown_range"]
    );
    assert_eq!(
        with_shown(Some(vec![rng("0", None), rng("5", Some("6"))])),
        vec!["invalid_shown_range"]
    );
    assert_eq!(
        with_shown(Some(vec![rng("0", Some("100000001"))])),
        vec!["invalid_shown_range"]
    );
    assert!(with_shown(Some(vec![rng("-100000000", Some("100000000"))])).is_empty());
}

#[test]
fn timing_warnings() {
    let tm = |p: Provenance| Some(TimeMap::new(p, vec![seg("0", Some("1"), "0")]));
    // a document with no time maps triggers neither warning
    let mut d = base(2);
    d.compositions.push(comp(vec![vt("v1"), {
        let mut v = vt("v2");
        v.rect = Rect::new(r(50), r(50), r(10), r(10));
        v
    }]));
    assert!(codes(&d).is_empty());
    // some have timing, some do not
    d.tracks[0].time_map = tm(Provenance::Translated);
    assert_eq!(codes(&d), vec!["timing_incomplete"]);
    // all have it, same asset: nothing
    d.tracks[1].time_map = tm(Provenance::Translated);
    assert!(codes(&d).is_empty());
    // two assets: separate timelines
    d.assets.push(Asset::new(aid("b")));
    d.tracks[1].asset = aid("b");
    assert_eq!(codes(&d), vec!["separate_timelines"]);
    // an Archival time map does not trigger it
    d.tracks[1].time_map = tm(Provenance::Archival);
    assert!(codes(&d).is_empty());
    // Native does
    d.tracks[1].time_map = tm(Provenance::Native);
    assert_eq!(codes(&d), vec!["separate_timelines"]);
    // both warnings, in order
    d.tracks[0].time_map = None;
    d.tracks.push(VideoTrack::new(tid("v3"), aid("a")));
    d.tracks[2].time_map = tm(Provenance::Native);
    d.compositions[0].views[0] = vt("v3");
    d.compositions[0].views[1].source = ViewSource::Track(tid("v2"));
    d.compositions[0].views.push({
        let mut v = vt("v1");
        v.rect = Rect::new(r(10), r(10), r(5), r(5));
        v
    });
    assert_eq!(codes(&d), vec!["timing_incomplete", "separate_timelines"]);
}

#[test]
fn a_group_counts_every_member() {
    let tm = || {
        Some(TimeMap::new(
            Provenance::Translated,
            vec![seg("0", Some("1"), "0")],
        ))
    };
    let mut d = base(2);
    d.alternate_groups.push(AlternateGroup::new(
        gid("g"),
        Provenance::Meedya,
        vec![tid("v1"), tid("v2")],
    ));
    d.compositions.push(comp(vec![View::new(
        ViewSource::AlternateGroup(gid("g")),
        rc(),
    )]));
    assert!(codes(&d).is_empty());
    d.tracks[0].time_map = tm();
    // only one member of the group has timing
    assert_eq!(codes(&d), vec!["timing_incomplete"]);
    d.tracks[1].time_map = tm();
    assert!(codes(&d).is_empty());
}

#[test]
fn error_and_warning_codes_are_distinct() {
    let errs = [
        ModelError::EmptyTimeMap { track: tid("v1") }.code(),
        ModelError::InvalidTimeSegment {
            track: tid("v1"),
            segment: 0,
        }
        .code(),
        ModelError::EmptyShown {
            composition: cid("c"),
            view: 0,
        }
        .code(),
        ModelError::InvalidShownRange {
            composition: cid("c"),
            view: 0,
            range: 0,
        }
        .code(),
    ];
    assert_eq!(
        errs,
        [
            "empty_time_map",
            "invalid_time_segment",
            "empty_shown",
            "invalid_shown_range"
        ]
    );
    assert_eq!(
        ModelWarning::TimingIncomplete {
            composition: cid("c")
        }
        .code(),
        "timing_incomplete"
    );
    assert_eq!(
        ModelWarning::SeparateTimelines {
            composition: cid("c")
        }
        .code(),
        "separate_timelines"
    );
    assert_eq!(MAX_TIME_SECONDS, 100_000_000);
    assert_eq!(MAX_TIME_SEGMENTS_PER_TRACK, 4096);
    assert_eq!(MAX_SHOWN_RANGES_PER_VIEW, 1024);
}
