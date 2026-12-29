// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.

//! Tests for `place_track` and `plan_headers` (slice 3), with the worked
//! numbers of `docs/plans/issue-161-slice3-spec.md`, sections 7 and 8.
#![cfg(feature = "isobmff")]

use meedya_composition::mp4_translate::*;
use meedya_composition::*;

const W0: u32 = 0x4000_0000;
const IDENT: [i32; 9] = Mp4TrackHeader::IDENTITY_MATRIX;
const SW: u32 = 1920 << 16;
const SH: u32 = 1080 << 16;

type ReadRow = (u32, [i32; 9], [i32; 9], Rect, Rotation, bool);
type BackRow = (u32, Rect, Rotation, bool, [i32; 9]);

fn mx(a: u32, b: u32, c: u32, d: u32, x: u32, y: u32) -> [i32; 9] {
    [
        a as i32, b as i32, 0, c as i32, d as i32, 0, x as i32, y as i32, W0 as i32,
    ]
}
fn r(n: i64) -> Rational {
    Rational::from_integer(n)
}
fn rc(x: i64, y: i64, w: i64, h: i64) -> Rect {
    Rect::new(r(x), r(y), r(w), r(h))
}
fn hdr(m: [i32; 9]) -> Mp4TrackHeader {
    Mp4TrackHeader::new(3, 0, 0, m, SW, SH)
}
fn ok(m: [i32; 9], movie: [i32; 9]) -> Placement {
    place_track(&hdr(m), &movie).unwrap()
}
fn tid(s: &str) -> TrackId {
    TrackId::new(s).unwrap()
}
fn cid(s: &str) -> CompositionId {
    CompositionId::new(s).unwrap()
}

// ---------------------------------------------------------------- section 7

#[test]
fn section_7_rows_that_translate() {
    let m16 = mx(0x8000, 0, 0, 0x8000, 0x0064_0000, 0x0032_0000);
    let m17 = mx(0x8000, 0, 0, 0x8000, 0x000A_0000, 0x0014_0000);
    let m4 = mx(0, 0x10000, 0xFFFF_0000, 0, 0x0438_0000, 0);
    #[rustfmt::skip]
    let rows: Vec<ReadRow> = vec![
        (1, IDENT, IDENT, rc(0, 0, 1920, 1080), Rotation::Rotate0, false),
        (2, mx(0x8000, 0, 0, 0x8000, 0x03C0_0000, 0x021C_0000), IDENT, rc(960, 540, 960, 540), Rotation::Rotate0, false),
        (3, mx(0x4000, 0, 0, 0x4000, 0x0578_0000, 0x030C_0000), IDENT, rc(1400, 780, 480, 270), Rotation::Rotate0, false),
        (4, m4, IDENT, rc(0, 0, 1080, 1920), Rotation::Rotate90, false),
        (5, mx(0, 0x10000, 0xFFFF_0000, 0, 0, 0), IDENT, rc(-1080, 0, 1080, 1920), Rotation::Rotate90, false),
        (6, mx(0, 0xFFFF_0000, 0x10000, 0, 0, 0x0780_0000), IDENT, rc(0, 0, 1080, 1920), Rotation::Rotate270, false),
        (7, mx(0xFFFF_0000, 0, 0, 0xFFFF_0000, 0x0780_0000, 0x0438_0000), IDENT, rc(0, 0, 1920, 1080), Rotation::Rotate180, false),
        (8, mx(0xFFFF_0000, 0, 0, 0x10000, 0x0780_0000, 0), IDENT, rc(0, 0, 1920, 1080), Rotation::Rotate0, true),
        (9, mx(0x10000, 0, 0, 0xFFFF_0000, 0, 0x0438_0000), IDENT, rc(0, 0, 1920, 1080), Rotation::Rotate180, true),
        (10, mx(0, 0x10000, 0x10000, 0, 0, 0), IDENT, rc(0, 0, 1080, 1920), Rotation::Rotate270, true),
        (11, mx(0, 0xFFFF_0000, 0xFFFF_0000, 0, 0x0438_0000, 0x0780_0000), IDENT, rc(0, 0, 1080, 1920), Rotation::Rotate90, true),
        (16, mx(0x8000, 0, 0, 0x8000, 0x03C0_0000, 0x021C_0000), m16, rc(580, 320, 480, 270), Rotation::Rotate0, false),
        (17, m4, m17, rc(10, 20, 540, 960), Rotation::Rotate90, false),
        (18, mx(0x10000, 0, 0, 0x10000, 0x0064_0000, 0), m4, rc(0, 100, 1080, 1920), Rotation::Rotate90, false),
    ];
    for (n, m, movie, rect, rot, mir) in rows {
        let p = ok(m, movie);
        assert_eq!(p.rect, rect, "row {n}");
        assert_eq!((p.rotation, p.mirrored), (rot, mir), "row {n}");
    }
}

#[test]
fn section_7_refusals() {
    let m = |a| hdr(a);
    let e = |h: &Mp4TrackHeader| place_track(h, &IDENT).unwrap_err();
    assert_eq!(
        e(&m(mx(0x10000, 0, 0x4000, 0x10000, 0, 0))),
        NotTranslated::NotRightAngle
    );
    assert_eq!(
        e(&m(mx(0xB505, 0xB505, 0xFFFF_4AFB, 0xB505, 0, 0))),
        NotTranslated::NotRightAngle
    );
    let mut u = IDENT;
    u[2] = 1;
    assert_eq!(
        e(&m(u)),
        NotTranslated::Perspective {
            matrix: MatrixKind::Track
        }
    );
    let mut w = IDENT;
    w[8] = 0x10000;
    assert_eq!(
        e(&m(w)),
        NotTranslated::ScaleTermNotOne {
            matrix: MatrixKind::Track
        }
    );
    // 19: too fine, in track and movie, width 1.
    let fine = mx(1, 0, 0, 0x10000, 0, 0);
    let h19 = Mp4TrackHeader::new(3, 0, 0, fine, 1, SH);
    assert_eq!(
        place_track(&h19, &fine).unwrap_err(),
        NotTranslated::NotExact
    );
    // 20: far too wide.
    assert_eq!(
        e(&m(mx(0x7FFF_0000, 0, 0, 0x10000, 0, 0))),
        NotTranslated::OutOfRange
    );
}

#[test]
fn reasons_for_the_movie_matrix_and_zero_cases() {
    let h = hdr(IDENT);
    let mut u = IDENT;
    u[5] = -1;
    assert_eq!(
        place_track(&h, &u).unwrap_err(),
        NotTranslated::Perspective {
            matrix: MatrixKind::Movie
        }
    );
    let mut w = IDENT;
    w[8] = 0;
    assert_eq!(
        place_track(&h, &w).unwrap_err(),
        NotTranslated::ScaleTermNotOne {
            matrix: MatrixKind::Movie
        }
    );
    // An all-zero matrix is a missing scale term, not "identity".
    assert_eq!(
        place_track(&hdr([0; 9]), &IDENT).unwrap_err(),
        NotTranslated::ScaleTermNotOne {
            matrix: MatrixKind::Track
        }
    );
    assert_eq!(
        place_track(&h, &[0; 9]).unwrap_err(),
        NotTranslated::ScaleTermNotOne {
            matrix: MatrixKind::Movie
        }
    );
    // Track is checked before movie.
    assert_eq!(
        place_track(&hdr([0; 9]), &[0; 9]).unwrap_err(),
        NotTranslated::ScaleTermNotOne {
            matrix: MatrixKind::Track
        }
    );
    // Zero size: width, height, a = 0, d = 0, b = c = 0 with a quarter turn.
    for (w, hh) in [(0, SH), (SW, 0)] {
        let x = Mp4TrackHeader::new(3, 0, 0, IDENT, w, hh);
        assert_eq!(place_track(&x, &IDENT), Err(NotTranslated::ZeroSize));
    }
    for m in [
        mx(0, 0, 0, 0x10000, 0, 0),
        mx(0x10000, 0, 0, 0, 0, 0),
        mx(0, 0x10000, 0, 0, 0, 0),
        mx(0, 0, 0x10000, 0, 0, 0),
        mx(0, 0, 0, 0, 0, 0),
    ] {
        assert_eq!(
            place_track(&hdr(m), &IDENT),
            Err(NotTranslated::ZeroSize),
            "{m:?}"
        );
    }
    // Near miss: one tiny value off a right angle is not a right angle.
    assert_eq!(
        place_track(&hdr(mx(0x10000, 1, 0, 0x10000, 0, 0)), &IDENT),
        Err(NotTranslated::NotRightAngle)
    );
    // Movie matrix that turns, with a track that stretches.
    assert!(place_track(&hdr(IDENT), &mx(0, 0x10000, 0xFFFF_0000, 0, 0, 0)).is_ok());
}

#[test]
fn extremes_never_panic() {
    let set = [i32::MIN, -1, 0, 1, i32::MAX];
    let mset = [i32::MIN, 0, i32::MAX];
    let sizes = [0u32, 1, SW, u32::MAX];
    let mut movies = vec![IDENT];
    for &a in &mset {
        for &b in &mset {
            for &c in &mset {
                for &d in &mset {
                    movies.push([a, b, 0, c, d, 0, i32::MIN, i32::MAX, W0 as i32]);
                }
            }
        }
    }
    let mut oks = 0u32;
    for &a in &set {
        for &b in &set {
            for &c in &set {
                for &d in &set {
                    for &(x, y) in &[(i32::MIN, i32::MAX), (i32::MAX, i32::MIN), (0, 0)] {
                        let m = [a, b, 0, c, d, 0, x, y, W0 as i32];
                        for &s in &sizes {
                            let h = Mp4TrackHeader::new(3, 0, 0, m, s, u32::MAX);
                            for mv in &movies {
                                if let Ok(p) = place_track(&h, mv) {
                                    oks += 1;
                                    assert!(p.rect.width.is_positive());
                                    assert!(p.rect.height.is_positive());
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    assert!(oks > 0);
    // All-minimum and all-maximum matrices (u v w forced valid).
    for v in [i32::MIN, i32::MAX] {
        let m = [v, v, 0, v, v, 0, v, v, W0 as i32];
        for mv in [m, IDENT] {
            let _ = place_track(&Mp4TrackHeader::new(3, 0, 0, m, u32::MAX, u32::MAX), &mv);
        }
    }
}

// ----------------------------------------------------- the way back (plans)

fn doc_with(
    canvas: (i64, i64),
    view: View,
    stored: Option<(u32, u32)>,
) -> (VideoPresentation, CompositionId) {
    let mut d = VideoPresentation::new();
    let a = AssetId::new("a").unwrap();
    d.assets.push(Asset::new(a.clone()));
    let mut t = VideoTrack::new(tid("t1"), a);
    t.mp4_header = stored.map(|(w, h)| Mp4TrackHeader::new(3, 0, 0, IDENT, w, h));
    d.tracks.push(t);
    d.compositions.push(Composition::new(
        cid("c"),
        Provenance::Meedya,
        Canvas::new(r(canvas.0), r(canvas.1)),
        vec![view],
    ));
    (d, cid("c"))
}
fn view(rect: Rect, rot: Rotation, mir: bool, fit: Fit) -> View {
    let mut v = View::new(ViewSource::Track(tid("t1")), rect);
    v.rotation = rot;
    v.mirrored = mir;
    v.fit = fit;
    v
}
fn plan(d: &VideoPresentation, c: &CompositionId) -> HeaderPlan {
    plan_headers(d, c).unwrap()
}

#[test]
fn rows_come_back_bit_for_bit() {
    let m4 = mx(0, 0x10000, 0xFFFF_0000, 0, 0x0438_0000, 0);
    #[rustfmt::skip]
    let rows: Vec<BackRow> = vec![
        (1, rc(0, 0, 1920, 1080), Rotation::Rotate0, false, IDENT),
        (2, rc(960, 540, 960, 540), Rotation::Rotate0, false, mx(0x8000, 0, 0, 0x8000, 0x03C0_0000, 0x021C_0000)),
        (3, rc(1400, 780, 480, 270), Rotation::Rotate0, false, mx(0x4000, 0, 0, 0x4000, 0x0578_0000, 0x030C_0000)),
        (4, rc(0, 0, 1080, 1920), Rotation::Rotate90, false, m4),
        (6, rc(0, 0, 1080, 1920), Rotation::Rotate270, false, mx(0, 0xFFFF_0000, 0x10000, 0, 0, 0x0780_0000)),
        (7, rc(0, 0, 1920, 1080), Rotation::Rotate180, false, mx(0xFFFF_0000, 0, 0, 0xFFFF_0000, 0x0780_0000, 0x0438_0000)),
        (8, rc(0, 0, 1920, 1080), Rotation::Rotate0, true, mx(0xFFFF_0000, 0, 0, 0x10000, 0x0780_0000, 0)),
        (9, rc(0, 0, 1920, 1080), Rotation::Rotate180, true, mx(0x10000, 0, 0, 0xFFFF_0000, 0, 0x0438_0000)),
        (10, rc(0, 0, 1080, 1920), Rotation::Rotate270, true, mx(0, 0x10000, 0x10000, 0, 0, 0)),
        (11, rc(0, 0, 1080, 1920), Rotation::Rotate90, true, mx(0, 0xFFFF_0000, 0xFFFF_0000, 0, 0x0438_0000, 0x0780_0000)),
    ];
    for (n, rect, rot, mir, want) in rows {
        // Canvas = the rectangle only when it starts at 0, 0; the others
        // (rows 2 and 3) are checked for the matrix alone.
        let canvas = (rect_edge(&rect, true), rect_edge(&rect, false));
        let (d, c) = doc_with(canvas, view(rect, rot, mir, Fit::Stretch), Some((SW, SH)));
        let p = plan(&d, &c);
        assert_eq!(p.headers[0].matrix, want, "row {n}");
        assert_eq!((p.headers[0].width, p.headers[0].height), (SW, SH));
        assert_eq!(p.headers[0].layer, 0);
        if n != 2 && n != 3 {
            assert!(p.differences.is_empty(), "row {n}: {:?}", p.differences);
        }
        // And reading the header back gives the rectangle again.
        let back = place_track(
            &Mp4TrackHeader::new(3, 0, 0, p.headers[0].matrix, SW, SH),
            &IDENT,
        )
        .unwrap();
        assert_eq!(back.rect, rect, "row {n}");
        assert_eq!((back.rotation, back.mirrored), (rot, mir), "row {n}");
    }
}

fn rect_edge(r_: &Rect, width: bool) -> i64 {
    let (x, w) = if width {
        (r_.x, r_.width)
    } else {
        (r_.y, r_.height)
    };
    x.numerator() / x.denominator() as i64 + w.numerator() / w.denominator() as i64
}

#[test]
fn j_thirds() {
    let (d, c) = doc_with(
        (640, 360),
        view(rc(0, 0, 640, 360), Rotation::Rotate0, false, Fit::Stretch),
        Some((SW, SH)),
    );
    let p = plan(&d, &c);
    assert_eq!(p.headers[0].matrix, mx(0x5555, 0, 0, 0x5555, 0, 0));
    let stored = Rect::new(
        r(0),
        r(0),
        Rational::new(327_675, 512).unwrap(),
        Rational::new(2_949_075, 8192).unwrap(),
    );
    assert_eq!(
        p.differences,
        vec![
            Difference::Placement {
                track: tid("t1"),
                wanted: rc(0, 0, 640, 360),
                stored
            },
            Difference::Canvas {
                wanted: Canvas::new(r(640), r(360)),
                stored
            }
        ]
    );
    // No stored header: its own size, identity, exact.
    let (d, c) = doc_with(
        (640, 360),
        view(rc(0, 0, 640, 360), Rotation::Rotate0, false, Fit::Stretch),
        None,
    );
    let p = plan(&d, &c);
    assert_eq!(p.headers[0].matrix, IDENT);
    assert_eq!(
        (p.headers[0].width, p.headers[0].height),
        (0x0280_0000, 0x0168_0000)
    );
    assert!(p.differences.is_empty());
}

#[test]
fn k_mirrored_third_keeps_its_left_edge() {
    let (d, c) = doc_with(
        (1920, 1080),
        view(rc(1280, 0, 640, 360), Rotation::Rotate0, true, Fit::Stretch),
        Some((SW, SH)),
    );
    let p = plan(&d, &c);
    assert_eq!(
        p.headers[0].matrix,
        mx(0xFFFF_AAAB, 0, 0, 0x5555, 0x077F_FD80, 0)
    );
    let back = place_track(
        &Mp4TrackHeader::new(3, 0, 0, p.headers[0].matrix, SW, SH),
        &IDENT,
    )
    .unwrap();
    assert_eq!(back.rect.x, r(1280));
    assert!(back.mirrored);
}

#[test]
fn l_empty_edges() {
    let (d, c) = doc_with(
        (1920, 1080),
        view(
            rc(240, 0, 1440, 1080),
            Rotation::Rotate0,
            false,
            Fit::Stretch,
        ),
        Some((SW, SH)),
    );
    let p = plan(&d, &c);
    assert_eq!(
        p.differences,
        vec![Difference::Canvas {
            wanted: Canvas::new(r(1920), r(1080)),
            stored: rc(240, 0, 1440, 1080)
        }]
    );
}

#[test]
fn fit_differences() {
    let contain = |rect, rot| view(rect, rot, false, Fit::Contain);
    // Same shape: no difference.
    let (d, c) = doc_with(
        (960, 540),
        contain(rc(0, 0, 960, 540), Rotation::Rotate0),
        Some((SW, SH)),
    );
    assert!(plan(&d, &c).differences.is_empty());
    // Same shape after a quarter turn.
    let (d, c) = doc_with(
        (540, 960),
        contain(rc(0, 0, 540, 960), Rotation::Rotate90),
        Some((SW, SH)),
    );
    assert!(plan(&d, &c).differences.is_empty());
    // Different shape: reported.
    let (d, c) = doc_with(
        (1080, 1080),
        contain(rc(0, 0, 1080, 1080), Rotation::Rotate0),
        Some((SW, SH)),
    );
    assert_eq!(
        plan(&d, &c).differences,
        vec![Difference::Fit {
            view: 0,
            track: tid("t1"),
            fit: Fit::Contain
        }]
    );
    // Quarter turn but the rectangle was not turned: different shape.
    let (d, c) = doc_with(
        (960, 540),
        contain(rc(0, 0, 960, 540), Rotation::Rotate90),
        Some((SW, SH)),
    );
    assert!(plan(&d, &c).differences.iter().any(|x| x.code() == "fit"));
    // No stored size: reported whatever the shape.
    let (d, c) = doc_with(
        (960, 540),
        view(rc(0, 0, 960, 540), Rotation::Rotate0, false, Fit::Cover),
        None,
    );
    assert_eq!(plan(&d, &c).differences.len(), 1);
    // Stretch is never a difference.
    let (d, c) = doc_with(
        (1080, 1080),
        view(rc(0, 0, 1080, 1080), Rotation::Rotate0, false, Fit::Stretch),
        Some((SW, SH)),
    );
    assert!(plan(&d, &c).differences.is_empty());
}

#[test]
fn plan_errors_and_near_misses() {
    let good = || {
        doc_with(
            (1920, 1080),
            view(rc(0, 0, 1920, 1080), Rotation::Rotate0, false, Fit::Stretch),
            Some((SW, SH)),
        )
    };
    let (mut d, c) = good();
    assert!(plan_headers(&d, &c).is_ok());
    // Unknown composition.
    assert_eq!(
        plan_headers(&d, &cid("nope")),
        Err(PlanError::UnknownComposition(cid("nope")))
    );
    // Not actionable.
    d.compositions[0].provenance = Provenance::Archival;
    assert_eq!(
        plan_headers(&d, &c),
        Err(PlanError::NotActionable(c.clone()))
    );
    d.compositions[0].provenance = Provenance::Unknown;
    assert!(matches!(
        plan_headers(&d, &c),
        Err(PlanError::NotActionable(_))
    ));
    // Invalid document.
    let (mut d, c) = good();
    d.tracks.clear();
    assert!(matches!(
        plan_headers(&d, &c),
        Err(PlanError::InvalidDocument(_))
    ));

    let fail = |rect: Rect, stored: Option<(u32, u32)>| {
        let (d, c) = doc_with(
            (1, 1),
            view(rect, Rotation::Rotate0, false, Fit::Stretch),
            stored,
        );
        plan_headers(&d, &c)
    };
    let dnf = Err(PlanError::DoesNotFit {
        view: 0,
        track: tid("t1"),
    });
    // Scale 0: a view far smaller than half a step of a big picture.
    let tiny = Rect::new(r(0), r(0), Rational::new(1, 1 << 32).unwrap(), r(1));
    assert_eq!(fail(tiny, Some((u32::MAX, SH))), dnf);
    // Near miss: a normal small view is fine.
    assert!(fail(rc(0, 0, 1, 1), Some((SW, SH))).is_ok());
    // Scale above i32::MAX (a 1,000,000 px view of a 1/65536 px picture).
    assert_eq!(fail(rc(0, 0, 1_000_000, 1), Some((1, SH))), dnf);
    // Shift outside i32: x of 40,000 px is 40000 * 65536 > i32::MAX.
    assert_eq!(fail(rc(40_000, 0, 10, 10), Some((SW, SH))), dnf);
    assert!(fail(rc(32_767, 0, 10, 10), Some((SW, SH))).is_ok());
    // Size 0: no stored size and a side that rounds to zero.
    assert_eq!(fail(tiny, None), dnf);
    // Size above u32::MAX: no stored size and a 65,536 px side.
    assert_eq!(fail(rc(0, 0, 65_536, 10), None), dnf);
    assert!(fail(rc(0, 0, 65_535, 10), None).is_ok());
}

#[test]
fn group_view_gives_every_member_one_place_and_layer() {
    let mut d = VideoPresentation::new();
    let a = AssetId::new("a").unwrap();
    d.assets.push(Asset::new(a.clone()));
    for (n, (w, h)) in [("t1", (SW, SH)), ("t2", (960 << 16, 540 << 16))] {
        let mut t = VideoTrack::new(tid(n), a.clone());
        t.mp4_header = Some(Mp4TrackHeader::new(3, 0, 1, IDENT, w, h));
        d.tracks.push(t);
    }
    d.alternate_groups.push(AlternateGroup::new(
        GroupId::new("g").unwrap(),
        Provenance::Native,
        vec![tid("t1"), tid("t2")],
    ));
    let mut v1 = View::new(
        ViewSource::AlternateGroup(GroupId::new("g").unwrap()),
        rc(0, 0, 960, 540),
    );
    v1.fit = Fit::Stretch;
    let mut other = VideoTrack::new(tid("t3"), a);
    other.mp4_header = Some(Mp4TrackHeader::new(3, 0, 0, IDENT, SW, SH));
    d.tracks.push(other);
    let mut v0 = View::new(ViewSource::Track(tid("t3")), rc(0, 0, 1920, 1080));
    v0.fit = Fit::Stretch;
    d.compositions.push(Composition::new(
        cid("c"),
        Provenance::Meedya,
        Canvas::new(r(1920), r(1080)),
        vec![v0, v1],
    ));
    let p = plan(&d, &cid("c"));
    let tracks: Vec<(String, i16)> = p
        .headers
        .iter()
        .map(|h| (h.track.to_string(), h.layer))
        .collect();
    assert_eq!(
        tracks,
        vec![("t3".into(), 1), ("t1".into(), 0), ("t2".into(), 0)]
    );
    // Same place, each its own size: t1 scales to half, t2 is already 960.
    assert_eq!(p.headers[1].matrix, mx(0x8000, 0, 0, 0x8000, 0, 0));
    assert_eq!(p.headers[2].matrix, IDENT);
    assert!(p.differences.is_empty(), "{:?}", p.differences);
}

#[test]
fn plan_many_inputs_never_panic() {
    // Extreme rectangles, stored sizes and turns: typed result every time.
    let nums = [
        Rational::new(1, 1 << 32).unwrap(),
        Rational::from_integer(1),
        Rational::from_integer(1_000_000),
        Rational::from_integer(-1_000_000),
        Rational::new(999_999_999, 1_000).unwrap(),
    ];
    let rots = [
        Rotation::Rotate0,
        Rotation::Rotate90,
        Rotation::Rotate180,
        Rotation::Rotate270,
    ];
    for &x in &nums {
        for &w in &nums {
            for &rot in &rots {
                for &stored in &[None, Some((1u32, 1u32)), Some((u32::MAX, u32::MAX))] {
                    let (d, c) = doc_with(
                        (1, 1),
                        view(Rect::new(x, x, w, w), rot, true, Fit::Cover),
                        stored,
                    );
                    let _ = plan_headers(&d, &c);
                }
            }
        }
    }
}

// ----------------------------------------------------- from real bytes (D)

fn bx(kind: &[u8; 4], content: &[u8]) -> Vec<u8> {
    let mut v = ((content.len() + 8) as u32).to_be_bytes().to_vec();
    v.extend_from_slice(kind);
    v.extend_from_slice(content);
    v
}

#[test]
fn d_from_real_bytes() {
    use meedya_composition::isobmff::read_layout;
    let mat = |m: &[i32; 9]| -> Vec<u8> { m.iter().flat_map(|n| n.to_be_bytes()).collect() };
    let mut mvhd = vec![0u8; 4 + 8];
    mvhd.extend_from_slice(&1000u32.to_be_bytes());
    mvhd.extend(vec![0u8; 4 + 16]);
    mvhd.extend(mat(&IDENT));
    mvhd.extend(vec![0u8; 28]);
    let mut tkhd = vec![0u8, 0, 0, 3];
    tkhd.extend(vec![0u8; 8]);
    tkhd.extend_from_slice(&1u32.to_be_bytes());
    tkhd.extend(vec![0u8; 4 + 4 + 8 + 4 + 4]);
    tkhd.extend(mat(&mx(0, 0x10000, 0xFFFF_0000, 0, 0x0438_0000, 0)));
    tkhd.extend_from_slice(&SW.to_be_bytes());
    tkhd.extend_from_slice(&SH.to_be_bytes());
    let mut mdhd = vec![0u8; 12];
    mdhd.extend_from_slice(&600u32.to_be_bytes());
    mdhd.extend(vec![0u8; 8]);
    let mut hdlr = vec![0u8; 8];
    hdlr.extend_from_slice(b"vide");
    hdlr.extend(vec![0u8; 13]);
    let mdia = bx(b"mdia", &[bx(b"mdhd", &mdhd), bx(b"hdlr", &hdlr)].concat());
    let trak = bx(b"trak", &[bx(b"tkhd", &tkhd), mdia].concat());
    let moov = bx(b"moov", &[bx(b"mvhd", &mvhd), trak].concat());
    let file = [moov, bx(b"mdat", &[0])].concat();
    let layout = read_layout(&file).unwrap();
    let t = translate_layout(AssetId::new("file").unwrap(), &layout).unwrap();
    let comp = &t.presentation.compositions[0];
    assert_eq!(comp.canvas, Canvas::new(r(1080), r(1920)));
    assert_eq!(comp.views.len(), 1);
    assert_eq!(comp.views[0].rect, rc(0, 0, 1080, 1920));
    assert_eq!(comp.views[0].rotation, Rotation::Rotate90);
    assert!(t.warnings.is_empty());
}
