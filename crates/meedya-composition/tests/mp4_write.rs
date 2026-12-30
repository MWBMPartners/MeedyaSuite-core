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
            // The first picture also has a layer to tidy, and the movie
            // matrix moves everything, so every positioned field is met.
            f.tracks[0].layer = 7;
            f.mvhd_version = version;
            f.mvhd_large = large;
            f.movie = mx(0x10000, 100, 0);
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
            let movie_at = if version == 0 { 44 } else { 56 };
            let mvhd = box_start(&b.file, b"mvhd", 0);
            for c in &out {
                let want = match c.field {
                    HeaderField::MovieMatrix => mvhd + movie_at + extra,
                    field => {
                        let n = if c.track == Some(tid(1)) { 0 } else { 1 };
                        let start = box_start(&b.file, b"tkhd", n);
                        start
                            + extra
                            + match field {
                                HeaderField::Flags => flags,
                                HeaderField::Layer => layer,
                                HeaderField::Matrix => matrix,
                                other => panic!("unexpected {other:?}"),
                            }
                    }
                };
                assert_eq!(c.file_offset, want, "{version} {large} {:?}", c.field);
            }
            let fields: Vec<_> = out.iter().map(|c| c.field).collect();
            for f in [
                HeaderField::MovieMatrix,
                HeaderField::Layer,
                HeaderField::Matrix,
            ] {
                assert!(fields.contains(&f), "{version} {large} {f:?}");
            }
            let after = apply(&b.file, &out, false);
            assert_eq!(header(&after, 2).matrix, mx(0x8000, 0, 0));
            assert_eq!(header(&after, 1).matrix, IDENT);
            assert_eq!(read_layout(&after).unwrap().movie.matrix, IDENT);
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
                    .find(|c| c.field == field && c.track == Some(tid(2)))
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
    // The plan check catches it first (the writer has its own check behind).
    assert_eq!(run(&b, &doc, &p), Err(Mp4WriteError::PlanInvalid));
}

#[test]
fn no_layout_resets_every_picture_and_the_movie_matrix() {
    let mut second = Tk::inset(2);
    second.flags = 2;
    let mut first = Tk::inset(1);
    first.layer = 3;
    let mut f = File::new(vec![first, second, Tk::sound(3)]);
    f.movie = mx(0x10000, 5, 5);
    let (b, p, out) = edit(&f, |d| {
        d.compositions.clear();
        d.default_composition = None;
    });
    assert_eq!(p.layout, LayoutAction::None);
    let after = apply(&b.file, &out.unwrap(), false);
    for n in [1, 2] {
        let h = header(&after, n);
        assert_eq!((h.matrix, h.layer), (IDENT, 0), "track {n}");
        assert_eq!((h.width, h.height), (W, H));
    }
    assert_eq!(header(&after, 1).flags, 3);
    assert_eq!(header(&after, 2).flags, 2);
    assert_eq!(header(&after, 3), header(&b.file, 3));
    assert_eq!(read_layout(&after).unwrap().movie.matrix, IDENT);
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
        HeaderField::MovieMatrix,
    ];
    assert_eq!(
        fields.map(|f| f.code()),
        [
            "flags",
            "layer",
            "alternate_group",
            "matrix",
            "width",
            "height",
            "movie_matrix"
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
        if rng.next(2) == 1 {
            f.movie = mx(0x10000, rng.next(50) as i32, rng.next(50) as i32);
        }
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
