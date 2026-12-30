// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.

//! Tests for the MP4/MOV byte calculation (issue #171), on hand-made bytes.
//! Nothing here touches a disk, a media file or a player.
#![cfg(feature = "mp4-write")]

use std::collections::{BTreeMap, BTreeSet};

use meedya_composition::capability::{Container, Target};
use meedya_composition::isobmff::read_layout;
use meedya_composition::mp4_links::translate_layout_with_links;
use meedya_composition::mp4_write::*;
use meedya_composition::output_plan::*;
use meedya_composition::source_facts::SourceFacts;
use meedya_composition::*;

// ----------------------------------------------------------------- builders

const IDENT: [i32; 9] = Mp4TrackHeader::IDENTITY_MATRIX;
const W: u32 = 1920 << 16;
const H: u32 = 1080 << 16;

fn bx(kind: &[u8; 4], content: &[u8], large: bool) -> Vec<u8> {
    let mut v = if large {
        let mut v = 1u32.to_be_bytes().to_vec();
        v.extend_from_slice(kind);
        v.extend_from_slice(&((content.len() + 16) as u64).to_be_bytes());
        v
    } else {
        let mut v = ((content.len() + 8) as u32).to_be_bytes().to_vec();
        v.extend_from_slice(kind);
        v
    };
    v.extend_from_slice(content);
    v
}
fn mat(m: &[i32; 9]) -> Vec<u8> {
    m.iter().flat_map(|n| n.to_be_bytes()).collect()
}
/// Scale `s` (16.16) with a move in whole pixels.
fn mx(s: i32, x: i32, y: i32) -> [i32; 9] {
    [s, 0, 0, 0, s, 0, x << 16, y << 16, 0x4000_0000]
}
fn inset_m() -> [i32; 9] {
    mx(0x8000, 960, 540)
}

#[derive(Clone)]
struct Tk {
    id: u32,
    version: u8,
    large: bool,
    flags: u32,
    layer: i16,
    group: i16,
    m: [i32; 9],
    w: u32,
    h: u32,
    handler: [u8; 4],
    /// Bytes added after the last field (a wrong length).
    extra: usize,
}

impl Tk {
    fn video(id: u32) -> Self {
        Tk {
            id,
            version: 0,
            large: false,
            flags: 3,
            layer: 0,
            group: 0,
            m: IDENT,
            w: W,
            h: H,
            handler: *b"vide",
            extra: 0,
        }
    }
    fn sound(id: u32) -> Self {
        Tk {
            w: 0,
            h: 0,
            handler: *b"soun",
            ..Tk::video(id)
        }
    }
    fn inset(id: u32) -> Self {
        Tk {
            m: inset_m(),
            layer: -1,
            ..Tk::video(id)
        }
    }
    fn tkhd(&self) -> Vec<u8> {
        let wide = self.version == 1;
        let mut c = vec![self.version];
        c.extend_from_slice(&self.flags.to_be_bytes()[1..]);
        c.extend(vec![0x11u8; if wide { 16 } else { 8 }]); // times
        c.extend_from_slice(&self.id.to_be_bytes());
        c.extend(vec![0u8; 4]);
        c.extend(vec![0x22u8; if wide { 8 } else { 4 }]); // duration
        c.extend(vec![0u8; 8]);
        c.extend_from_slice(&self.layer.to_be_bytes());
        c.extend_from_slice(&self.group.to_be_bytes());
        c.extend_from_slice(&[1, 0, 0, 0]); // volume, reserved
        c.extend(mat(&self.m));
        c.extend_from_slice(&self.w.to_be_bytes());
        c.extend_from_slice(&self.h.to_be_bytes());
        c.extend(vec![0u8; self.extra]);
        bx(b"tkhd", &c, self.large)
    }
    fn trak(&self) -> Vec<u8> {
        let mut mdhd = vec![0u8; 12];
        mdhd.extend_from_slice(&600u32.to_be_bytes());
        mdhd.extend_from_slice(&6000u32.to_be_bytes());
        mdhd.extend_from_slice(&[0x55, 0xC4, 0, 0]); // und
        let mut hdlr = vec![0u8; 8];
        hdlr.extend_from_slice(&self.handler);
        hdlr.extend(vec![0u8; 13]);
        let mdia = [bx(b"mdhd", &mdhd, false), bx(b"hdlr", &hdlr, false)].concat();
        bx(
            b"trak",
            &[self.tkhd(), bx(b"mdia", &mdia, false)].concat(),
            false,
        )
    }
}

#[derive(Clone)]
struct File {
    brand: [u8; 4],
    mvhd_version: u8,
    mvhd_large: bool,
    movie: [i32; 9],
    tracks: Vec<Tk>,
    moov_last: bool,
}

struct Built {
    ftyp: Vec<u8>,
    moov: Vec<u8>,
    moov_offset: u64,
    file: Vec<u8>,
}

impl File {
    fn new(tracks: Vec<Tk>) -> Self {
        File {
            brand: *b"isom",
            mvhd_version: 0,
            mvhd_large: false,
            movie: IDENT,
            tracks,
            moov_last: false,
        }
    }
    fn mvhd(&self) -> Vec<u8> {
        let wide = self.mvhd_version == 1;
        let mut c = vec![self.mvhd_version, 0, 0, 0];
        c.extend(vec![0u8; if wide { 16 } else { 8 }]);
        c.extend_from_slice(&1000u32.to_be_bytes());
        c.extend(vec![0u8; if wide { 8 } else { 4 }]);
        c.extend(vec![0u8; 16]);
        c.extend(mat(&self.movie));
        c.extend(vec![0u8; 28]);
        bx(b"mvhd", &c, self.mvhd_large)
    }
    fn build(&self) -> Built {
        let mut ftyp = self.brand.to_vec();
        ftyp.extend_from_slice(&512u32.to_be_bytes());
        let ftyp = bx(b"ftyp", &ftyp, false);
        let mut inner = self.mvhd();
        for t in &self.tracks {
            inner.extend(t.trak());
        }
        let moov = bx(b"moov", &inner, false);
        let mdat = bx(b"mdat", &[9u8; 32], false);
        let (file, moov_offset) = if self.moov_last {
            let at = ftyp.len() + mdat.len();
            ([ftyp.clone(), mdat, moov.clone()].concat(), at)
        } else {
            ([ftyp.clone(), moov.clone(), mdat].concat(), ftyp.len())
        };
        Built {
            ftyp,
            moov,
            moov_offset: moov_offset as u64,
            file,
        }
    }
}

/// A full picture, a corner inset and sound.
fn inset_file() -> File {
    File::new(vec![Tk::video(1), Tk::inset(2), Tk::sound(3)])
}

fn tid(n: u32) -> TrackId {
    TrackId::new(format!("track-{n}")).unwrap()
}
fn r(n: i64) -> Rational {
    Rational::from_integer(n)
}
fn rect(x: i64, y: i64, w: i64, h: i64) -> Rect {
    Rect::new(r(x), r(y), r(w), r(h))
}

fn read(b: &Built) -> (VideoPresentation, SourceFacts) {
    let layout = read_layout(&b.file).unwrap();
    let linked = translate_layout_with_links(AssetId::new("file").unwrap(), &layout).unwrap();
    let facts = SourceFacts::from_mp4(&linked, &layout);
    (linked.timed.translation.presentation.clone(), facts)
}

/// Every loss that may be allowed is allowed.
fn options() -> OutputOptions {
    let mut o = OutputOptions::default();
    o.loss_policy = LossPolicy::Allow(
        LossCode::ALL
            .into_iter()
            .filter(|c| c.can_be_allowed() && !c.is_request_only())
            .collect::<BTreeSet<_>>(),
    );
    o
}

fn plan(doc: &VideoPresentation, facts: &SourceFacts) -> OutputPlan {
    let p = plan_output(
        doc,
        facts,
        &Target::new(facts.container.clone()),
        &options(),
    )
    .unwrap();
    assert!(p.can_proceed(), "{:?}", p.blockers);
    p
}

fn run(
    b: &Built,
    doc: &VideoPresentation,
    plan: &OutputPlan,
) -> Result<Vec<ByteChange>, Mp4WriteError> {
    plan_mp4_changes(&b.ftyp, &b.moov, b.moov_offset, doc, plan)
}

/// Reads, edits, plans and calculates.
fn edit(
    f: &File,
    change: impl FnOnce(&mut VideoPresentation),
) -> (Built, OutputPlan, Result<Vec<ByteChange>, Mp4WriteError>) {
    let b = f.build();
    let (mut doc, facts) = read(&b);
    change(&mut doc);
    let p = plan(&doc, &facts);
    let out = run(&b, &doc, &p);
    (b, p, out)
}

fn apply(file: &[u8], changes: &[ByteChange], back: bool) -> Vec<u8> {
    let mut out = file.to_vec();
    let mut end = 0u64;
    for c in changes {
        assert_eq!(c.old_bytes.len(), c.new_bytes.len());
        assert_ne!(c.old_bytes, c.new_bytes);
        assert!(c.file_offset >= end, "overlapping or unsorted");
        end = c.file_offset + c.old_bytes.len() as u64;
        let at = c.file_offset as usize..end as usize;
        let (from, to) = if back {
            (&c.new_bytes, &c.old_bytes)
        } else {
            (&c.old_bytes, &c.new_bytes)
        };
        assert_eq!(&out[at.clone()], from.as_slice());
        out[at].copy_from_slice(to);
    }
    out
}

/// Moves the inset to the top left corner.
fn move_inset(d: &mut VideoPresentation) {
    let view = d.compositions[0]
        .views
        .iter_mut()
        .find(|v| v.source == ViewSource::Track(tid(2)))
        .unwrap();
    view.rect = rect(0, 0, 960, 540);
}

fn header(file: &[u8], id: u32) -> Mp4TrackHeader {
    let l = read_layout(file).unwrap();
    l.video_tracks
        .iter()
        .map(|t| (t.track_id, t.header.clone()))
        .chain(
            l.other_tracks
                .iter()
                .map(|t| (t.track_id, t.header.clone())),
        )
        .find(|(n, _)| *n == id)
        .unwrap()
        .1
}

/// Where the nth box of a kind starts in the file.
fn box_start(file: &[u8], kind: &[u8; 4], nth: usize) -> u64 {
    let at = file
        .windows(4)
        .enumerate()
        .filter(|(_, w)| w == kind)
        .nth(nth)
        .unwrap()
        .0;
    // The type follows the 4 size bytes in both header sizes.
    (at - 4) as u64
}

// ---------------------------------------------------------------- positions

#[test]
fn exact_positions_in_both_versions_and_both_header_sizes() {
    for version in [0u8, 1] {
        for large in [false, true] {
            let mut f = inset_file();
            for t in &mut f.tracks {
                t.version = version;
                t.large = large;
            }
            // The first picture also has a layer to tidy.
            f.tracks[0].layer = 7;
            f.mvhd_version = version;
            f.mvhd_large = large;
            // A missing size makes width and height change too.
            f.tracks[1].group = 0;
            let (b, p, out) = edit(&f, move_inset);
            assert!(matches!(p.layout, LayoutAction::Write(_)));
            let out = out.unwrap();
            let extra = if large { 8 } else { 0 };
            let (flags, layer, matrix) = if version == 0 {
                (9, 40, 48)
            } else {
                (9, 52, 60)
            };
            for c in &out {
                let n = if c.track == tid(1) { 0 } else { 1 };
                let want = box_start(&b.file, b"tkhd", n)
                    + extra
                    + match c.field {
                        HeaderField::Flags => flags,
                        HeaderField::Layer => layer,
                        HeaderField::Matrix => matrix,
                        other => panic!("unexpected {other:?}"),
                    };
                assert_eq!(c.file_offset, want, "{version} {large} {:?}", c.field);
            }
            let fields: Vec<_> = out.iter().map(|c| c.field).collect();
            for f in [HeaderField::Layer, HeaderField::Matrix] {
                assert!(fields.contains(&f), "{version} {large} {f:?}");
            }
            let after = apply(&b.file, &out, false);
            assert_eq!(header(&after, 2).matrix, mx(0x8000, 0, 0));
            assert_eq!(header(&after, 1).matrix, IDENT);
        }
    }
}

#[test]
fn group_width_and_height_positions() {
    for version in [0u8, 1] {
        for large in [false, true] {
            let mut f = inset_file();
            for t in &mut f.tracks {
                t.version = version;
                t.large = large;
            }
            f.tracks[1].w = 0;
            f.tracks[1].h = 0;
            let b = f.build();
            let (mut doc, facts) = read(&b);
            // The reader makes no layout for a picture without a size.
            assert!(doc.compositions.is_empty());
            let mut comp = Composition::new(
                CompositionId::new("made").unwrap(),
                Provenance::Meedya,
                Canvas::new(r(1920), r(1080)),
                Vec::new(),
            );
            for (n, at) in [(1, rect(0, 0, 1920, 1080)), (2, rect(0, 0, 640, 360))] {
                let mut v = View::new(ViewSource::Track(tid(n)), at);
                v.fit = Fit::Stretch;
                comp.views.push(v);
            }
            doc.compositions.push(comp);
            doc.default_composition = Some(CompositionId::new("made").unwrap());
            let out = run(&b, &doc, &plan(&doc, &facts)).unwrap();
            let extra = if large { 8 } else { 0 };
            let (width, height) = if version == 0 { (84, 88) } else { (96, 100) };
            let start = box_start(&b.file, b"tkhd", 1) + extra;
            let at = |field| {
                out.iter()
                    .find(|c| c.field == field && c.track == tid(2))
                    .unwrap()
                    .file_offset
            };
            assert_eq!(at(HeaderField::Width), start + width);
            assert_eq!(at(HeaderField::Height), start + height);
            let after = apply(&b.file, &out, false);
            assert_eq!(header(&after, 2).width, 640 << 16);
            assert_eq!(header(&after, 2).height, 360 << 16);
        }
    }
}

#[test]
fn a_new_group_is_written_at_its_position() {
    for version in [0u8, 1] {
        for large in [false, true] {
            let mut f = File::new(vec![Tk::video(1), Tk::video(2)]);
            f.tracks[1].flags = 2;
            for t in &mut f.tracks {
                t.version = version;
                t.large = large;
            }
            let (b, _, out) = edit(&f, add_group);
            let out = out.unwrap();
            let group_at = if version == 0 { 42 } else { 54 } + if large { 8 } else { 0 };
            let groups: Vec<_> = out
                .iter()
                .filter(|c| c.field == HeaderField::AlternateGroup)
                .collect();
            assert_eq!(groups.len(), 2);
            for (n, c) in groups.iter().enumerate() {
                assert_eq!(c.file_offset, box_start(&b.file, b"tkhd", n) + group_at);
                assert_eq!(c.new_bytes, 1i16.to_be_bytes());
            }
        }
    }
}

fn add_group(d: &mut VideoPresentation) {
    d.alternate_groups.push(AlternateGroup::new(
        GroupId::new("angles").unwrap(),
        Provenance::Meedya,
        vec![tid(1), tid(2)],
    ));
    d.compositions.clear();
    d.default_composition = None;
}

// ----------------------------------------------------------- layout actions

#[test]
fn keeping_the_files_values_writes_nothing() {
    let mut f = inset_file();
    f.movie = mx(0x10000, 100, 0);
    let (_, p, out) = edit(&f, |_| {});
    assert_eq!(p.layout, LayoutAction::KeepFileValues);
    assert_eq!(out.unwrap(), Vec::new());
}

#[test]
fn keeping_the_files_values_refuses_a_plan_that_asks_for_a_change() {
    let mut f = inset_file();
    f.tracks.push(Tk::sound(4));
    let b = f.build();
    let (doc, facts) = read(&b);
    let mut p = plan(&doc, &facts);
    assert_eq!(p.layout, LayoutAction::KeepFileValues);
    p.not_automatic.push(tid(4));
    // The plan check catches this one first.
    assert_eq!(run(&b, &doc, &p), Err(Mp4WriteError::PlanInvalid));

    // Only the writer's own check catches a document changed after the plan.
    p.not_automatic.pop();
    let mut moved = doc.clone();
    move_inset(&mut moved);
    assert_eq!(
        run(&b, &moved, &p),
        Err(Mp4WriteError::PlanContradictsDocument)
    );
}

fn clear_layout(d: &mut VideoPresentation) {
    d.compositions.clear();
    d.default_composition = None;
}

#[test]
fn no_layout_resets_layers_and_keeps_identity_matrices() {
    let mut second = Tk::video(2);
    second.flags = 2;
    second.layer = -1;
    let mut first = Tk::video(1);
    first.layer = 3;
    let f = File::new(vec![first, second, Tk::sound(3)]);
    let (b, p, out) = edit(&f, clear_layout);
    assert_eq!(p.layout, LayoutAction::None);
    let after = apply(&b.file, &out.unwrap(), false);
    for n in [1, 2] {
        assert_eq!(header(&after, n).layer, 0, "track {n}");
    }
    assert_eq!(header(&after, 1).flags, 3);
    assert_eq!(header(&after, 2).flags, 2);
    assert_eq!(header(&after, 3), header(&b.file, 3));
}

#[test]
fn no_layout_never_moves_a_picture_without_an_allowed_loss() {
    let mut f = inset_file();
    f.tracks[1].flags = 2;
    let b = f.build();
    let (mut doc, facts) = read(&b);
    clear_layout(&mut doc);
    let p = plan(&doc, &facts);
    assert_eq!(p.layout, LayoutAction::None);
    assert_eq!(code(run(&b, &doc, &p)), "difference_not_accepted");

    // With a loss on that track that names the matrix (the planner gives one
    // for a turned picture), it is reset.
    let turned = {
        let mut f = File::new(vec![Tk::video(1), Tk::video(2)]);
        f.tracks[1].flags = 2;
        f.tracks[1].m = [0, 0x10000, 0, -0x10000, 0, 0, 1080 << 16, 0, 0x4000_0000];
        f.build()
    };
    let (mut doc, facts) = read(&turned);
    clear_layout(&mut doc);
    let p = plan(&doc, &facts);
    let after = apply(&turned.file, &run(&turned, &doc, &p).unwrap(), false);
    assert_eq!(header(&after, 2).matrix, IDENT);
    let mut q = p.clone();
    q.losses.retain(|l| !l.detail.iter().any(|d| d == "matrix"));
    assert_ne!(q.losses.len(), p.losses.len());
    assert!(matches!(
        code(run(&turned, &doc, &q)),
        "difference_not_accepted" | "plan_invalid"
    ));
}

#[test]
fn a_sound_change_leaves_every_picture_byte_alone() {
    // A turned picture nobody can describe as a layout, a moved movie
    // matrix, and stored values a rewrite would tidy.
    for movie in [IDENT, mx(0x20000, 0, 0), mx(0x10000, 100, 0)] {
        for angled in [false, true] {
            let mut first = Tk::sound(3);
            first.group = 1;
            let mut second = Tk::sound(4);
            second.group = 1;
            second.flags = 2;
            let mut picture = Tk::video(1);
            picture.layer = 7;
            if angled {
                picture.m = [46341, 46341, 0, -46341, 46341, 0, 0, 0, 0x4000_0000];
            }
            let mut f = File::new(vec![picture, first, second]);
            f.movie = movie;
            let (b, _, out) = edit(&f, |d| {
                d.companion_groups[0].default = Some(tid(4));
            });
            let out = out.unwrap();
            assert_eq!(out.len(), 2, "{movie:?} {angled}");
            assert!(out
                .iter()
                .all(|c| c.field == HeaderField::Flags && c.track != tid(1)));
            let after = apply(&b.file, &out, false);
            assert_eq!(header(&after, 1), header(&b.file, 1));
        }
    }
}

#[test]
fn a_movie_matrix_stops_any_picture_being_written() {
    for movie in [mx(0x20000, 0, 0), mx(0x10000, 100, 0)] {
        let mut f = inset_file();
        f.movie = movie;
        assert_eq!(edit(&f, move_inset).2, Err(Mp4WriteError::MovieMatrixSet));
        let mut one = f.clone();
        one.tracks[1].flags = 2;
        assert_eq!(
            edit(&one, clear_layout).2,
            Err(Mp4WriteError::MovieMatrixSet)
        );
    }
    // Changed after the file was read.
    let (_, doc, p) = ready();
    let mut newer = inset_file();
    newer.movie = mx(0x20000, 0, 0);
    assert_eq!(code(run(&newer.build(), &doc, &p)), "movie_matrix_set");
}

#[test]
fn an_unchanged_layout_is_never_moved_to_the_canvas_corner() {
    // Two angles at the same place, 100 pixels in from the left.
    let mut one = Tk::video(1);
    one.group = 1;
    one.m = mx(0x10000, 100, 0);
    let mut two = one.clone();
    two.id = 2;
    two.flags = 2;
    let f = File::new(vec![one, two]);
    let (_, p, out) = edit(&f, |d| {
        d.alternate_groups[0].default = Some(tid(2));
    });
    assert!(matches!(p.layout, LayoutAction::Write(_)));
    assert_eq!(out, Err(Mp4WriteError::DifferenceNotAccepted));
}

#[test]
fn a_view_left_with_nothing_switched_on_is_refused() {
    // The inset marked "not chosen by itself" while the layout still shows it.
    let (_, _, out) = edit(&inset_file(), |d| {
        d.tracks[1]
            .labels
            .get_or_insert_with(TrackLabels::new)
            .default = Some(Stated::new(false, Provenance::Meedya));
    });
    assert_eq!(out, Err(Mp4WriteError::PlanContradictsDocument));

    // A plan made before the layout was changed to show a switched-off one.
    let mut f = inset_file();
    f.tracks[1].flags = 2;
    let b = f.build();
    let (mut doc, facts) = read(&b);
    let mut p = plan(&doc, &facts);
    p.layout = LayoutAction::Write(doc.compositions[0].id.clone());
    p.not_automatic = vec![tid(2)];
    let mut v = View::new(ViewSource::Track(tid(2)), rect(0, 0, 960, 540));
    v.fit = Fit::Stretch;
    doc.compositions[0].views.push(v);
    assert!(matches!(
        code(run(&b, &doc, &p)),
        "plan_contradicts_document" | "plan_invalid"
    ));
}

#[test]
fn a_group_view_needs_its_group_stored() {
    let f = File::new(vec![Tk::video(1), Tk::video(2)]);
    let with = |provenance: Provenance| {
        edit(&f, move |d| {
            d.alternate_groups.push(AlternateGroup::new(
                GroupId::new("angles").unwrap(),
                provenance,
                vec![tid(1), tid(2)],
            ));
            d.compositions[0].views.truncate(1);
            d.compositions[0].views[0].source =
                ViewSource::AlternateGroup(GroupId::new("angles").unwrap());
        })
        .2
    };
    let after = with(Provenance::Meedya).unwrap();
    assert_eq!(
        after
            .iter()
            .filter(|c| c.field == HeaderField::AlternateGroup)
            .count(),
        2
    );
    assert_eq!(
        with(Provenance::Unknown),
        Err(Mp4WriteError::PlanContradictsDocument)
    );
}

#[test]
fn no_layout_with_a_copied_layout_is_refused() {
    let (b, doc, mut p) = ready();
    p.layout = LayoutAction::None;
    let p = OutputPlan::from_json(p.to_json().unwrap().as_bytes()).unwrap();
    assert_eq!(code(run(&b, &doc, &p)), "plan_contradicts_document");
}

#[test]
fn a_new_sound_group_is_refused() {
    let f = File::new(vec![Tk::video(1), Tk::inset(2), Tk::sound(3), {
        let mut s = Tk::sound(4);
        s.flags = 2;
        s
    }]);
    let (_, _, out) = edit(&f, |d| {
        move_inset(d);
        let mut g = AlternateGroup::new(
            GroupId::new("sounds").unwrap(),
            Provenance::Meedya,
            vec![tid(3), tid(4)],
        );
        g.default = Some(tid(3));
        d.companion_groups.push(g);
    });
    assert_eq!(out.unwrap_err().code(), "needs_remux");
}

#[test]
fn a_chosen_sound_outside_the_movie_is_refused() {
    for flags in [0u32, 4] {
        let mut first = Tk::sound(3);
        first.group = 1;
        let mut second = Tk::sound(4);
        second.group = 1;
        second.flags = flags;
        let f = File::new(vec![Tk::video(1), first, second]);
        let (_, p, out) = edit(&f, |d| {
            d.companion_groups[0].default = Some(tid(4));
        });
        assert!(!p.not_automatic.contains(&tid(4)));
        assert_eq!(out.unwrap_err().code(), "needs_remux", "{flags}");
    }
}

/// Apple's `avconvert` writes no `.mp4`/`.m4v` track with flag `0x2` or
/// `0x4`: tracks are only on (flags 1) or off (flags 0).
fn unmarked(mut tracks: Vec<Tk>) -> File {
    for t in &mut tracks {
        t.flags &= 1;
    }
    File::new(tracks)
}

#[test]
fn a_file_with_no_movie_marks_is_read_as_showing_what_is_switched_on() {
    let mut off = Tk::video(4);
    off.flags = 0;
    let f = unmarked(vec![Tk::video(1), Tk::inset(2), Tk::sound(3), off]);
    let (doc, _) = read(&f.build());
    let shown: Vec<_> = doc.compositions[0]
        .views
        .iter()
        .map(|v| v.source.clone())
        .collect();
    assert_eq!(
        shown,
        vec![ViewSource::Track(tid(1)), ViewSource::Track(tid(2))]
    );
}

#[test]
fn one_marked_track_of_any_kind_keeps_the_two_flag_rule() {
    // 0x2 or 0x4, on a sound track: pictures with only 0x1 are not shown.
    for mark in [0x2, 0x4] {
        let mut f = unmarked(vec![Tk::video(1), Tk::inset(2), Tk::sound(3)]);
        f.tracks[2].flags |= mark;
        let (doc, _) = read(&f.build());
        assert!(doc.compositions.is_empty(), "mark {mark:#x}");
    }
}

#[test]
fn a_layout_written_to_a_file_with_no_movie_marks_is_read_back() {
    let f = unmarked(vec![Tk::video(1), Tk::inset(2), Tk::sound(3)]);
    let (b, p, out) = edit(&f, move_inset);
    assert!(matches!(p.layout, LayoutAction::Write(_)), "{:?}", p.layout);
    let file = apply(&b.file, &out.unwrap(), false);
    for n in [1, 2, 3] {
        assert_eq!(header(&file, n).flags, 1, "track {n}");
    }
    let after = Built {
        moov: file[b.moov_offset as usize..][..b.moov.len()].to_vec(),
        file,
        ..b
    };
    let (doc, facts) = read(&after);
    let inset = doc.compositions[0]
        .views
        .iter()
        .find(|v| v.source == ViewSource::Track(tid(2)))
        .unwrap();
    assert_eq!(inset.rect, rect(0, 0, 960, 540));
    // Planned again unchanged, the written file needs no further change.
    let again = plan(&doc, &facts);
    assert_eq!(run(&after, &doc, &again).unwrap(), Vec::new());
}

#[test]
fn a_file_with_no_movie_marks_can_have_another_sound_chosen() {
    let mut first = Tk::sound(3);
    first.group = 1;
    let mut second = Tk::sound(4);
    second.group = 1;
    second.flags = 0;
    let f = unmarked(vec![Tk::video(1), first, second]);
    let (b, _, out) = edit(&f, |d| {
        d.companion_groups[0].default = Some(tid(4));
    });
    let after = apply(&b.file, &out.unwrap(), false);
    assert_eq!(header(&after, 3).flags, 0);
    assert_eq!(header(&after, 4).flags, 1);
    assert_eq!(header(&after, 1), header(&b.file, 1));
}

#[test]
fn a_file_with_no_movie_marks_can_have_its_pictures_edited() {
    // A layout made for two pictures: neither gains a mark.
    let f = unmarked(vec![Tk::video(1), Tk::inset(2), Tk::sound(3)]);
    let b = f.build();
    let (mut doc, facts) = read(&b);
    let mut comp = Composition::new(
        CompositionId::new("made").unwrap(),
        Provenance::Meedya,
        Canvas::new(r(1920), r(1080)),
        Vec::new(),
    );
    for (n, at) in [(1, rect(0, 0, 1920, 1080)), (2, rect(0, 0, 960, 540))] {
        let mut v = View::new(ViewSource::Track(tid(n)), at);
        v.fit = Fit::Stretch;
        comp.views.push(v);
    }
    doc.default_composition = Some(comp.id.clone());
    doc.compositions = vec![comp];
    let out = run(&b, &doc, &plan(&doc, &facts)).unwrap();
    assert!(out.iter().any(|c| c.field == HeaderField::Matrix));
    let after = apply(&b.file, &out, false);
    for n in [1, 2, 3] {
        assert_eq!(header(&after, n).flags, 1, "track {n}");
    }

    // Another picture chosen: switched on without a mark.
    let mut second = Tk::video(2);
    second.flags = 0;
    let b = unmarked(vec![Tk::video(1), second]).build();
    let (doc, facts) = read(&b);
    let mut o = options();
    o.mode = OutputMode::AlternatesOnly;
    o.main_video = Some(tid(2));
    let p = plan_output(&doc, &facts, &Target::new(facts.container.clone()), &o).unwrap();
    assert!(p.can_proceed(), "{:?}", p.blockers);
    let after = apply(&b.file, &run(&b, &doc, &p).unwrap(), false);
    assert_eq!(header(&after, 2).flags, 1);
    assert_eq!(header(&after, 1).flags, 0);
}

#[test]
fn a_chosen_picture_is_put_in_the_movie() {
    let mut second = Tk::video(2);
    second.flags = 4;
    let b = File::new(vec![Tk::video(1), second]).build();
    let (doc, facts) = read(&b);
    let mut o = options();
    o.mode = OutputMode::AlternatesOnly;
    o.main_video = Some(tid(2));
    let p = plan_output(&doc, &facts, &Target::new(facts.container.clone()), &o).unwrap();
    assert!(p.can_proceed(), "{:?}", p.blockers);
    let after = apply(&b.file, &run(&b, &doc, &p).unwrap(), false);
    assert_eq!(header(&after, 2).flags, 7);
    assert_eq!(header(&after, 1).flags & 1, 0);
}

#[test]
fn a_long_file_type_box_is_refused_before_it_is_copied() {
    let (b, doc, p) = ready();
    let brands = |n: usize| {
        let mut c = b"isom   ".to_vec();
        c.extend(b"isom".repeat(n));
        bx(b"ftyp", &c, true)
    };
    let call = |ftyp: Vec<u8>| plan_mp4_changes(&ftyp, &b.moov, b.moov_offset, &doc, &p);
    assert!(call(brands(1024)).is_ok());
    assert_eq!(code(call(brands(1025))), "file_type_box_too_large");
}

#[test]
fn a_fragmented_movie_changes_only_header_fields() {
    let mut b = inset_file().build();
    let mut inner = b.moov[8..].to_vec();
    inner.extend(bx(b"mvex", &bx(b"trex", &[0u8; 24], false), false));
    let moov = bx(b"moov", &inner, false);
    b.file = [b.ftyp.clone(), moov.clone(), bx(b"moof", &[0u8; 16], false)].concat();
    b.moov = moov;
    assert!(read_layout(&b.file).unwrap().fragmented);
    let (mut doc, facts) = read(&b);
    move_inset(&mut doc);
    let out = run(&b, &doc, &plan(&doc, &facts)).unwrap();
    let after = apply(&b.file, &out, false);
    assert_eq!(header(&after, 2).matrix, mx(0x8000, 0, 0));
    assert_eq!(apply(&after, &out, true), b.file);
}

#[test]
fn quarter_turns_are_written_and_read_back() {
    for turn in [Rotation::Rotate90, Rotation::Rotate270] {
        let (b, _, out) = edit(&inset_file(), |d| {
            let v = &mut d.compositions[0].views[1];
            assert_eq!(v.source, ViewSource::Track(tid(2)));
            v.rect = rect(0, 0, 540, 960);
            v.rotation = turn;
        });
        let after = apply(&b.file, &out.unwrap(), false);
        let m = header(&after, 2).matrix;
        let s = if turn == Rotation::Rotate90 { 1 } else { -1 };
        assert_eq!((m[0], m[1], m[3], m[4]), (0, s * 0x8000, -s * 0x8000, 0));
        let again = read(&Built {
            file: after,
            ftyp: b.ftyp.clone(),
            moov: b.moov.clone(),
            moov_offset: b.moov_offset,
        })
        .0;
        let v = &again.compositions[0].views[1];
        assert_eq!((v.rect, v.rotation), (rect(0, 0, 540, 960), turn));
    }
}

#[test]
fn a_picture_not_shown_is_only_switched_off_and_sound_only_loses_bit_one() {
    let mut third = Tk::inset(3);
    third.layer = 9;
    third.flags = 0x0004_0407; // unknown high bits, 0x4, enabled, in movie
    let mut sound = Tk::sound(4);
    sound.flags = 0x0001_0007;
    let f = File::new(vec![
        Tk::video(1),
        Tk::inset(2),
        third.clone(),
        sound.clone(),
    ]);
    let (b, p, out) = edit(&f, |d| {
        move_inset(d);
        d.compositions[0]
            .views
            .retain(|v| v.source != ViewSource::Track(tid(3)));
    });
    assert!(matches!(p.layout, LayoutAction::Write(_)));
    let after = apply(&b.file, &out.unwrap(), false);
    let h = header(&after, 3);
    assert_eq!(h.flags, third.flags & !0x1);
    let was = header(&b.file, 3);
    assert_eq!(
        (h.matrix, h.layer, h.width, h.height, h.alternate_group),
        (
            was.matrix,
            was.layer,
            was.width,
            was.height,
            was.alternate_group
        )
    );
    assert_eq!(header(&after, 4), header(&b.file, 4));
    assert_eq!(header(&after, 2).flags, 3);
}

#[test]
fn flag_bits_four_and_high_are_never_changed() {
    let mut f = inset_file();
    f.tracks[1].flags = 0x00AB_0006; // switched off, 0x4, unknown bits
    let (b, _, out) = edit(&f, |d| {
        let mut v = View::new(ViewSource::Track(tid(2)), rect(0, 0, 960, 540));
        v.fit = Fit::Stretch;
        // The reader made a layout without the switched-off picture.
        d.compositions[0].views.push(v);
    });
    let after = apply(&b.file, &out.unwrap(), false);
    let flags = header(&after, 2).flags;
    assert_eq!(flags & !0x1, 0x00AB_0006, "only bit 0x1 may differ");
}

#[test]
fn flag_eight_is_refused_outside_quicktime() {
    let mut f = inset_file();
    f.tracks[1].flags = 0xB;
    let (_, _, out) = edit(&f, move_inset);
    assert_eq!(out, Err(Mp4WriteError::SizeMayNotBePixels));

    f.brand = *b"qt  ";
    let (b, _, out) = edit(&f, move_inset);
    let after = apply(&b.file, &out.unwrap(), false);
    assert_eq!(header(&after, 2).flags, 0xB);

    // A picture whose matrix and size stay is not in the way.
    let mut other = inset_file();
    other.tracks[0].flags = 0xB;
    assert!(edit(&other, move_inset).2.is_ok());

    // On a sound track, or with nothing to write, it does not matter.
    let mut f = inset_file();
    f.tracks[2].flags = 0xB;
    assert!(edit(&f, move_inset).2.is_ok());
    let mut f = inset_file();
    f.tracks[1].flags = 0xB;
    assert_eq!(edit(&f, |_| {}).2.unwrap(), Vec::new());
}

// ------------------------------------------------------------------- groups

#[test]
fn a_new_group_avoids_a_number_a_sound_track_uses() {
    let mut a = Tk::sound(3);
    a.group = 1;
    let mut second = Tk::video(2);
    second.flags = 2;
    let f = File::new(vec![Tk::video(1), second, a]);
    let (b, _, out) = edit(&f, add_group);
    let after = apply(&b.file, &out.unwrap(), false);
    assert_eq!(header(&after, 1).alternate_group, 2);
    assert_eq!(header(&after, 2).alternate_group, 2);
    assert_eq!(header(&after, 3).alternate_group, 1);
}

#[test]
fn the_ends_of_the_sixteen_bit_range() {
    let mut a = Tk::video(1);
    a.group = i16::MAX;
    a.layer = i16::MAX;
    let mut c = Tk::inset(2);
    c.group = i16::MIN;
    c.layer = i16::MIN;
    let f = File::new(vec![a, c]);
    let (b, _, out) = edit(&f, move_inset);
    let after = apply(&b.file, &out.unwrap(), false);
    // Unchanged numbers are kept; layers are the planned ones.
    assert_eq!(header(&after, 1).alternate_group, i16::MAX);
    assert_eq!(header(&after, 2).alternate_group, i16::MIN);
    let layers = [header(&after, 1).layer, header(&after, 2).layer];
    assert_eq!(layers.iter().max(), Some(&1));
    assert_eq!(layers.iter().min(), Some(&0));
}

#[test]
fn leaving_a_group_sets_zero_so_views_shown_together_share_nothing() {
    let mut a = Tk::video(1);
    a.group = 4;
    let mut c = Tk::video(2);
    c.group = 4;
    let f = File::new(vec![a, c]);
    let (b, _, out) = edit(&f, |d| {
        d.alternate_groups.clear();
        d.compositions.clear();
        let mut comp = Composition::new(
            CompositionId::new("side").unwrap(),
            Provenance::Meedya,
            Canvas::new(r(1920), r(540)),
            Vec::new(),
        );
        for (n, x) in [(1, 0), (2, 960)] {
            let mut v = View::new(ViewSource::Track(tid(n)), rect(x, 0, 960, 540));
            v.fit = Fit::Stretch;
            comp.views.push(v);
        }
        d.default_composition = Some(comp.id.clone());
        d.compositions.push(comp);
    });
    let after = apply(&b.file, &out.unwrap(), false);
    assert_eq!(header(&after, 1).alternate_group, 0);
    assert_eq!(header(&after, 2).alternate_group, 0);
}

// ----------------------------------------------------------------- refusals

/// A file, its document and a plan that writes something.
fn ready() -> (Built, VideoPresentation, OutputPlan) {
    let b = inset_file().build();
    let (mut doc, facts) = read(&b);
    move_inset(&mut doc);
    let p = plan(&doc, &facts);
    // The near miss of every refusal below: untouched, this is accepted.
    assert!(!run(&b, &doc, &p).unwrap().is_empty());
    (b, doc, p)
}

fn code(r: Result<Vec<ByteChange>, Mp4WriteError>) -> &'static str {
    r.expect_err("expected a refusal").code()
}

#[test]
fn a_bad_plan_is_refused() {
    let (b, doc, p) = ready();

    let mut q = p.clone();
    q.blockers.push(Blocker::RecordMissing);
    assert_eq!(code(run(&b, &doc, &q)), "plan_blocked");

    let mut q = p.clone();
    q.capability_version += 1;
    assert_eq!(code(run(&b, &doc, &q)), "plan_invalid");

    let mut q = p.clone();
    q.items.pop();
    assert!(matches!(
        code(run(&b, &doc, &q)),
        "plan_invalid" | "needs_remux" | "plan_contradicts_document"
    ));

    let mut q = p.clone();
    q.target = Target::new(Container::Mov);
    assert_eq!(code(run(&b, &doc, &q)), "wrong_container");

    let mut q = p.clone();
    q.movie_timescale = Some(999);
    assert_eq!(code(run(&b, &doc, &q)), "needs_remux");
    q.movie_timescale = Some(1000);
    assert!(run(&b, &doc, &q).is_ok());
}

#[test]
fn a_bad_movie_is_refused() {
    let (b, doc, p) = ready();
    let call = |ftyp: &[u8], moov: &[u8]| code(plan_mp4_changes(ftyp, moov, 0, &doc, &p));

    assert_eq!(call(&[], &b.moov), "no_file_type_box");
    assert_eq!(
        call(&[b.ftyp.clone(), b.ftyp.clone()].concat(), &b.moov),
        "no_file_type_box"
    );
    assert_eq!(call(&b.ftyp, &[]), "no_movie_box");
    assert_eq!(call(&b.ftyp, &b.ftyp), "no_movie_box");
    assert_eq!(
        call(&b.ftyp, &[b.moov.clone(), b.moov.clone()].concat()),
        "movie_box_repeated"
    );
    assert_eq!(
        call(&b.ftyp, &vec![0u8; MAX_MOVIE_BOX_BYTES + 1]),
        "movie_box_too_large"
    );
    assert_eq!(
        call(&b.ftyp, &b.moov[..b.moov.len() - 1]),
        "unreadable_file"
    );

    let mut inner = b.moov[8..].to_vec();
    inner.extend(bx(b"cmov", &[0; 4], false));
    assert_eq!(
        call(&b.ftyp, &bx(b"moov", &inner, false)),
        "compressed_movie_header"
    );

    let mut inner = b.moov[8..].to_vec();
    inner.extend(inset_file().mvhd());
    assert_eq!(
        call(&b.ftyp, &bx(b"moov", &inner, false)),
        "bad_movie_header"
    );
}

#[test]
fn a_bad_track_header_is_refused() {
    let (_, doc, p) = ready();
    let call = |f: File| {
        let b = f.build();
        code(run(&b, &doc, &p))
    };
    let mut f = inset_file();
    f.tracks[1].extra = 4;
    assert_eq!(call(f), "bad_track_header");

    let mut f = inset_file();
    f.tracks[1].version = 2;
    assert_eq!(call(f), "bad_track_header");

    for n in [0, 1] {
        let mut f = inset_file();
        f.tracks[1].id = n;
        assert_eq!(call(f), "bad_track_number", "id {n}");
    }

    // No `tkhd` at all, and two of them.
    let b = inset_file().build();
    for count in [0usize, 2] {
        let t = Tk::video(4);
        let trak = bx(b"trak", &t.tkhd().repeat(count), false);
        let mut inner = b.moov[8..].to_vec();
        inner.extend(trak);
        let moov = bx(b"moov", &inner, false);
        assert_eq!(
            code(plan_mp4_changes(&b.ftyp, &moov, 32, &doc, &p)),
            "bad_track_header"
        );
    }
}

#[test]
fn another_or_changed_file_is_refused() {
    let (_, doc, p) = ready();
    let call = |f: File| {
        let b = f.build();
        code(run(&b, &doc, &p))
    };
    let mut f = inset_file();
    f.tracks[1].layer = -2;
    assert_eq!(call(f), "file_changed_since_read");
    let mut f = inset_file();
    f.tracks[2].group = 3;
    assert_eq!(call(f), "file_changed_since_read");
    let mut f = inset_file();
    f.tracks.push(Tk::sound(4));
    assert_eq!(call(f), "tracks_differ");
    let mut f = inset_file();
    f.tracks[2].id = 9;
    assert_eq!(call(f), "tracks_differ");
}

#[test]
fn anything_needing_a_new_size_is_refused() {
    let (b, doc, p) = ready();

    let mut d = doc.clone();
    d.tracks[0].time_map = None;
    assert_eq!(code(run(&b, &d, &p)), "needs_remux");

    // The "chosen by itself" mark alone is a flag, not a new size.
    let mut d = doc.clone();
    d.companion_tracks[0]
        .labels
        .get_or_insert_with(TrackLabels::new)
        .default = Some(Stated::new(true, Provenance::Meedya));
    let remade = plan(&d, &read(&b).1);
    assert!(run(&b, &d, &remade).is_ok());

    let mut d = doc.clone();
    let mut labels = TrackLabels::new();
    labels.language = Some(read_language("language", "fra"));
    d.companion_tracks[0].labels = Some(labels);
    assert_eq!(code(run(&b, &d, &p)), "needs_remux");

    let mut d = doc.clone();
    d.links.push(Link::new(
        tid(3),
        LinkTarget::Track(tid(1)),
        LinkKind::SoundFor,
        Provenance::Meedya,
    ));
    assert_eq!(code(run(&b, &d, &p)), "needs_remux");

    // A track taken out of the document is a new file too.
    let mut d = doc.clone();
    d.companion_tracks.clear();
    assert_eq!(code(run(&b, &d, &p)), "tracks_differ");
}

#[test]
fn a_difference_needs_an_allowed_loss() {
    let b = inset_file().build();
    let (mut doc, facts) = read(&b);
    // Empty space beside the views, which MP4 cannot keep.
    doc.compositions[0].canvas = Canvas::new(r(2000), r(1080));
    let p = plan(&doc, &facts);
    assert!(p.losses.iter().any(|l| l.code == LossCode::CanvasChanged));
    assert!(run(&b, &doc, &p).is_ok());
    let mut q = p.clone();
    q.losses.retain(|l| l.code != LossCode::CanvasChanged);
    assert_eq!(code(run(&b, &doc, &q)), "difference_not_accepted");
}

#[test]
fn choosing_the_other_sound_track_changes_only_bit_one() {
    let mut first = Tk::sound(3);
    first.group = 1;
    let mut second = Tk::sound(4);
    second.group = 1;
    second.flags = 2;
    let f = File::new(vec![Tk::video(1), Tk::inset(2), first, second]);
    let (b, p, out) = edit(&f, |d| {
        d.companion_groups[0].default = Some(tid(4));
    });
    assert_eq!(p.not_automatic, vec![tid(3)]);
    let after = apply(&b.file, &out.unwrap(), false);
    for (n, flags) in [(3, 2), (4, 3)] {
        let mut want = header(&b.file, n);
        want.flags = flags;
        assert_eq!(header(&after, n), want);
    }
}

#[test]
fn codes_are_fixed() {
    use Mp4WriteError as E;
    let all = [
        E::PlanBlocked,
        E::PlanInvalid,
        E::WrongContainer,
        E::NoFileTypeBox,
        E::NoMovieBox,
        E::MovieBoxRepeated,
        E::MovieBoxTooLarge,
        E::CompressedMovieHeader,
        E::UnreadableFile,
        E::BadMovieHeader,
        E::MovieMatrixSet,
        E::FileTypeBoxTooLarge,
        E::BadTrackHeader,
        E::BadTrackNumber,
        E::TracksDiffer,
        E::FileChangedSinceRead,
        E::NeedsRemux { what: "x" },
        E::PlanContradictsDocument,
        E::LayoutNotStorable,
        E::DifferenceNotAccepted,
        E::SizeMayNotBePixels,
        E::ShownTogetherShareGroup,
        E::NoFreeGroupNumber,
    ];
    assert_eq!(
        all.map(|e| e.code()),
        [
            "plan_blocked",
            "plan_invalid",
            "wrong_container",
            "no_file_type_box",
            "no_movie_box",
            "movie_box_repeated",
            "movie_box_too_large",
            "compressed_movie_header",
            "unreadable_file",
            "bad_movie_header",
            "movie_matrix_set",
            "file_type_box_too_large",
            "bad_track_header",
            "bad_track_number",
            "tracks_differ",
            "file_changed_since_read",
            "needs_remux",
            "plan_contradicts_document",
            "layout_not_storable",
            "difference_not_accepted",
            "size_may_not_be_pixels",
            "shown_together_share_group",
            "no_free_group_number",
        ]
    );
    let fields = [
        HeaderField::Flags,
        HeaderField::Layer,
        HeaderField::AlternateGroup,
        HeaderField::Matrix,
        HeaderField::Width,
        HeaderField::Height,
    ];
    assert_eq!(
        fields.map(|f| f.code()),
        [
            "flags",
            "layer",
            "alternate_group",
            "matrix",
            "width",
            "height"
        ]
    );
}

// ----------------------------------------------------------------- property

/// A small fixed-seed generator (no dependency).
struct Rng(u64);
impl Rng {
    fn next(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % n
    }
}

type Seen = (ViewSource, Rect, Rotation, bool);

fn seen(c: &Composition) -> Vec<Seen> {
    c.views
        .iter()
        .map(|v| (v.source.clone(), v.rect, v.rotation, v.mirrored))
        .collect()
}

#[test]
fn apply_read_translate_gives_the_planned_layout() {
    let mut rng = Rng(0x5EED_1234_5678_9ABC);
    let mut written = 0;
    for round in 0..300 {
        let count = 2 + rng.next(3) as u32;
        let mut tracks: Vec<Tk> = (1..=count).map(Tk::video).collect();
        for t in &mut tracks {
            t.layer = rng.next(7) as i16 - 3;
            t.version = rng.next(2) as u8;
            t.large = rng.next(2) == 1;
        }
        tracks.push(Tk::sound(count + 1));
        let mut f = File::new(tracks);
        f.moov_last = rng.next(2) == 1;
        f.mvhd_version = rng.next(2) as u8;
        let mut wanted = Vec::new();
        for n in 1..=count {
            // The first view fills the canvas, so MP4 can keep the canvas.
            let (w, h) = if n == 1 {
                (1920, 1080)
            } else {
                [(960, 540), (480, 270)][rng.next(2) as usize]
            };
            let (x, y) = if n == 1 {
                (0, 0)
            } else {
                (
                    rng.next((1920 - w) as u64 + 1) as i64,
                    rng.next((1080 - h) as u64 + 1) as i64,
                )
            };
            let mut v = View::new(ViewSource::Track(tid(n)), rect(x, y, w, h));
            v.fit = Fit::Stretch;
            if rng.next(3) == 0 {
                v.rotation = Rotation::Rotate180;
            }
            v.mirrored = rng.next(4) == 0;
            wanted.push(v);
        }
        let b = f.build();
        let (mut doc, facts) = read(&b);
        let mut comp = Composition::new(
            CompositionId::new("file-layout").unwrap(),
            Provenance::Meedya,
            Canvas::new(r(1920), r(1080)),
            Vec::new(),
        );
        comp.views = wanted;
        doc.compositions = vec![comp.clone()];
        doc.default_composition = Some(comp.id.clone());
        let p = plan(&doc, &facts);
        let out = run(&b, &doc, &p).unwrap_or_else(|e| panic!("round {round}: {e}"));
        let after = apply(&b.file, &out, false);
        assert_eq!(apply(&after, &out, true), b.file, "round {round}");
        assert_eq!(after.len(), b.file.len());
        // Every byte outside the changes is the same.
        let mut masked = BTreeMap::new();
        for c in &out {
            for i in 0..c.new_bytes.len() as u64 {
                masked.insert((c.file_offset + i) as usize, ());
            }
        }
        for (i, (a, z)) in b.file.iter().zip(&after).enumerate() {
            assert!(a == z || masked.contains_key(&i), "byte {i}");
        }
        if p.layout != LayoutAction::KeepFileValues {
            written += 1;
            let layout = read_layout(&after).unwrap();
            let back = translate_layout_with_links(AssetId::new("file").unwrap(), &layout).unwrap();
            let back = &back.timed.translation.presentation.compositions[0];
            assert_eq!(back.canvas, comp.canvas, "round {round}");
            assert_eq!(seen(back), seen(&comp), "round {round}");
        }
    }
    assert!(written > 250, "{written}");
}
