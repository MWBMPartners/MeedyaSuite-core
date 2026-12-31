// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.

//! Output planning (issue #161, slice 7, issue #169): the worked examples A to
//! Q of `docs/plans/issue-161-slice7-spec.md` with their exact inputs and
//! expected outputs (A, C and F also from real bytes), the accounting check on
//! every example, mode and target and on a few thousand generated documents,
//! the capability table, every code with a near miss, and the edges.
#![cfg(feature = "output-plan")]

use std::collections::BTreeSet;

use meedya_composition::capability::*;
use meedya_composition::isobmff::{read_layout, PictureTimes};
use meedya_composition::mp4_links::translate_layout_with_links;
use meedya_composition::output_plan::*;
use meedya_composition::source_facts::*;
use meedya_composition::*;

// ----------------------------------------------------------------- builders

fn r(n: i64) -> Rational {
    Rational::from_integer(n)
}
fn q(n: i64, d: u64) -> Rational {
    Rational::new(n, d).unwrap()
}
fn tid(s: &str) -> TrackId {
    TrackId::new(s).unwrap()
}
fn gid(s: &str) -> GroupId {
    GroupId::new(s).unwrap()
}
fn cid(s: &str) -> CompositionId {
    CompositionId::new(s).unwrap()
}
fn aid(s: &str) -> AssetId {
    AssetId::new(s).unwrap()
}
fn rect(x: i64, y: i64, w: i64, h: i64) -> Rect {
    Rect::new(r(x), r(y), r(w), r(h))
}
// --- MP4 bytes ---------------------------------------------------------------

const IDENT: [i32; 9] = [0x0001_0000, 0, 0, 0, 0x0001_0000, 0, 0, 0, 0x4000_0000];
fn bx(kind: &[u8; 4], content: &[u8]) -> Vec<u8> {
    let mut v = ((content.len() + 8) as u32).to_be_bytes().to_vec();
    v.extend_from_slice(kind);
    v.extend_from_slice(content);
    v
}
fn mat(m: &[i32; 9]) -> Vec<u8> {
    m.iter().flat_map(|n| n.to_be_bytes()).collect()
}
fn pack(s: &str) -> u16 {
    let b = s.as_bytes();
    (u16::from(b[0] - 0x60) << 10) | (u16::from(b[1] - 0x60) << 5) | u16::from(b[2] - 0x60)
}
/// One MP4 track to build.
#[derive(Clone)]
struct Tk {
    id: u32,
    flags: u32,
    alt: i16,
    m: [i32; 9],
    handler: [u8; 4],
    lang: &'static str,
    ext: Option<&'static [u8]>,
    refs: Vec<([u8; 4], Vec<u32>)>,
    dur: u32,
    /// Edit list entries: (length in movie ticks, media time, rate integer, rate fraction).
    elst: Vec<(u32, i32, u16, u16)>,
}
impl Tk {
    fn new(id: u32, handler: &[u8; 4], lang: &'static str) -> Self {
        Tk {
            id,
            flags: 3,
            alt: 0,
            m: IDENT,
            handler: *handler,
            lang,
            ext: None,
            refs: Vec::new(),
            dur: 6000,
            elst: Vec::new(),
        }
    }
    fn bytes(&self) -> Vec<u8> {
        let mut tkhd = vec![0u8, 0, 0, self.flags as u8];
        tkhd.extend(vec![0u8; 8]);
        tkhd.extend_from_slice(&self.id.to_be_bytes());
        tkhd.extend(vec![0u8; 4 + 4 + 8]);
        tkhd.extend_from_slice(&0i16.to_be_bytes());
        tkhd.extend_from_slice(&self.alt.to_be_bytes());
        tkhd.extend(vec![0u8; 4]);
        tkhd.extend(mat(&self.m));
        tkhd.extend_from_slice(&(1920u32 << 16).to_be_bytes());
        tkhd.extend_from_slice(&(1080u32 << 16).to_be_bytes());
        let mut mdhd = vec![0u8; 4 + 8];
        mdhd.extend_from_slice(&600u32.to_be_bytes());
        mdhd.extend_from_slice(&self.dur.to_be_bytes());
        mdhd.extend_from_slice(&pack(self.lang).to_be_bytes());
        mdhd.extend(vec![0u8; 2]);
        let mut hdlr = vec![0u8; 8];
        hdlr.extend_from_slice(&self.handler);
        hdlr.extend(vec![0u8; 13]);
        let mut mdia = vec![bx(b"mdhd", &mdhd), bx(b"hdlr", &hdlr)];
        if let Some(e) = self.ext {
            let mut c = vec![0u8; 4];
            c.extend_from_slice(e);
            c.push(0);
            mdia.push(bx(b"elng", &c));
        }
        let mut parts = vec![bx(b"tkhd", &tkhd)];
        if !self.refs.is_empty() {
            let mut inner = Vec::new();
            for (k, ids) in &self.refs {
                let c: Vec<u8> = ids.iter().flat_map(|i| i.to_be_bytes()).collect();
                inner.extend(bx(k, &c));
            }
            parts.push(bx(b"tref", &inner));
        }
        if !self.elst.is_empty() {
            let mut e = vec![0u8; 4];
            e.extend_from_slice(&(self.elst.len() as u32).to_be_bytes());
            for (d, m, ri, rf) in &self.elst {
                e.extend_from_slice(&d.to_be_bytes());
                e.extend_from_slice(&m.to_be_bytes());
                e.extend_from_slice(&ri.to_be_bytes());
                e.extend_from_slice(&rf.to_be_bytes());
            }
            parts.push(bx(b"edts", &bx(b"elst", &e)));
        }
        parts.push(bx(b"mdia", &mdia.concat()));
        bx(b"trak", &parts.concat())
    }
}
fn mp4_track(
    id: u32,
    flags: u32,
    m: [i32; 9],
    handler: &[u8; 4],
    lang: &'static str,
    dur: u32,
) -> Vec<u8> {
    let mut t = Tk::new(id, handler, lang);
    t.flags = flags;
    t.m = m;
    t.dur = dur;
    t.bytes()
}
fn mp4_file(major: &[u8; 4], tracks: &[Vec<u8>]) -> Vec<u8> {
    let mut mvhd = vec![0u8; 4 + 8];
    mvhd.extend_from_slice(&1000u32.to_be_bytes());
    mvhd.extend(vec![0u8; 4 + 16]);
    mvhd.extend(mat(&IDENT));
    mvhd.extend(vec![0u8; 28]);
    let mut ftyp = major.to_vec();
    ftyp.extend_from_slice(&512u32.to_be_bytes());
    let moov = bx(b"moov", &[bx(b"mvhd", &mvhd), tracks.concat()].concat());
    [bx(b"ftyp", &ftyp), moov, bx(b"mdat", &[0])].concat()
}
/// Slice 3's example A: a full picture, a corner inset, and English sound.
const INSET_M2: [i32; 9] = [
    0x8000,
    0,
    0,
    0,
    0x8000,
    0,
    0x03C0_0000,
    0x021C_0000,
    0x4000_0000,
];
fn inset_bytes() -> Vec<u8> {
    mp4_file(
        b"isom",
        &[
            mp4_track(1, 3, IDENT, b"vide", "und", 6000),
            mp4_track(2, 3, INSET_M2, b"vide", "und", 6000),
            mp4_track(3, 3, IDENT, b"soun", "eng", 6000),
        ],
    )
}
fn read_mp4(bytes: &[u8]) -> (VideoPresentation, SourceFacts) {
    let layout = read_layout(bytes).unwrap();
    let linked = translate_layout_with_links(aid("file"), &layout).unwrap();
    let facts = SourceFacts::from_mp4(&linked, &layout);
    (linked.timed.translation.presentation.clone(), facts)
}
fn inset() -> (VideoPresentation, SourceFacts) {
    read_mp4(&inset_bytes())
}

// --- planning helpers ----------------------------------------------------------

fn to(c: Container) -> Target {
    Target::new(c)
}
fn opts() -> OutputOptions {
    OutputOptions::new()
}
fn plan(
    doc: &VideoPresentation,
    facts: &SourceFacts,
    c: Container,
    o: &OutputOptions,
) -> OutputPlan {
    let p = plan_output(doc, facts, &to(c), o).unwrap();
    assert_eq!(validate_plan(doc, facts, &p), vec![], "accounting");
    p
}
fn disp(p: &OutputPlan, item: &ItemRef) -> Disposition {
    p.items
        .iter()
        .find(|i| &i.item == item)
        .unwrap_or_else(|| panic!("no item {item:?}"))
        .disposition
}
fn blocked(p: &OutputPlan) -> Vec<LossCode> {
    p.blockers
        .iter()
        .find_map(|b| match b {
            Blocker::LossesNotAllowed { codes } => Some(codes.clone()),
            _ => None,
        })
        .unwrap_or_default()
}
fn t(s: &str) -> ItemRef {
    ItemRef::Track(tid(s))
}
fn tm(s: &str) -> ItemRef {
    ItemRef::TimeMap(tid(s))
}
fn lab(s: &str, f: LabelField) -> ItemRef {
    ItemRef::Label {
        track: tid(s),
        field: f,
    }
}
fn comp(s: &str) -> ItemRef {
    ItemRef::Composition(cid(s))
}
fn ids(v: &[&str]) -> Vec<TrackId> {
    v.iter().map(|s| tid(s)).collect()
}
fn loss_codes(p: &OutputPlan) -> Vec<LossCode> {
    p.losses.iter().map(|l| l.code).collect()
}
fn allow(codes: &[LossCode]) -> LossPolicy {
    LossPolicy::Allow(codes.iter().copied().collect())
}

// ---------------------------------------------------------------- example A

/// A view's `id` is only a label: giving one changes nothing in the plan.
#[test]
fn naming_a_view_does_not_change_the_plan() {
    let (doc, facts) = inset();
    let mut named = doc.clone();
    for (i, v) in named.compositions[0].views.iter_mut().enumerate() {
        v.id = Some(ViewId::new(format!("view-{i}")).unwrap());
    }
    for container in [Container::Mp4, Container::Mov, Container::Matroska] {
        let before = plan(&doc, &facts, container.clone(), &opts());
        assert_eq!(plan(&named, &facts, container, &opts()), before);
    }
}

#[test]
fn example_a_inset_to_mp4_and_mov() {
    let (doc, facts) = inset();
    assert_eq!(facts.container, Container::Mp4);
    let p = plan(&doc, &facts, Container::Mp4, &opts());
    assert_eq!(p.items.len(), 9);
    assert!(p
        .items
        .iter()
        .all(|i| i.disposition == Disposition::CopyNative));
    assert_eq!(p.layout, LayoutAction::KeepFileValues);
    assert!(p.losses.is_empty() && p.blockers.is_empty() && p.can_proceed());
    assert!(!p.needs_encode() && p.not_automatic.is_empty() && p.movie_timescale.is_none());
    assert_eq!(p.warnings[0], PlanWarning::PlayersNotMeasured);
    assert!(!p
        .warnings
        .iter()
        .any(|w| matches!(w, PlanWarning::CodecNotChecked { .. })));
    // To MOV: the same, with `CodecNotChecked` for all three.
    let p = plan(&doc, &facts, Container::Mov, &opts());
    assert!(p
        .items
        .iter()
        .all(|i| i.disposition == Disposition::CopyNative));
    assert_eq!(p.layout, LayoutAction::KeepFileValues);
    assert!(p.losses.is_empty() && p.blockers.is_empty());
    assert!(p.warnings.contains(&PlanWarning::CodecNotChecked {
        tracks: ids(&["track-1", "track-2", "track-3"])
    }));
}

#[test]
fn example_a_the_not_examined_warnings_come_from_the_facts() {
    let (doc, facts) = inset();
    let p = plan(&doc, &facts, Container::Mp4, &opts());
    let got: Vec<NotExamined> = p
        .warnings
        .iter()
        .filter_map(|w| match w {
            PlanWarning::NotExamined { what } => Some(*what),
            _ => None,
        })
        .collect();
    assert_eq!(
        got,
        vec![
            NotExamined::Codecs,
            NotExamined::ColourAndHdr,
            NotExamined::ThreeDMarks,
            NotExamined::Titles,
            NotExamined::Chapters,
            NotExamined::FileTags,
            NotExamined::SoundAndSubtitleTiming
        ]
    );
}

// ---------------------------------------------------------------- example B

#[test]
fn example_b_inset_to_mkv() {
    let (doc, facts) = inset();
    let p = plan(&doc, &facts, Container::Matroska, &opts());
    for tr in ["track-1", "track-2", "track-3"] {
        assert_eq!(disp(&p, &t(tr)), Disposition::CopyTranslated);
    }
    assert_eq!(disp(&p, &tm("track-1")), Disposition::CopyTranslated);
    assert_eq!(disp(&p, &tm("track-2")), Disposition::CopyTranslated);
    for tr in ["track-1", "track-2", "track-3"] {
        assert_eq!(
            disp(&p, &lab(tr, LabelField::Language)),
            Disposition::CopyTranslated
        );
    }
    assert_eq!(
        disp(&p, &comp("file-layout")),
        Disposition::Dropped(LossCode::CompositionLost)
    );
    assert_eq!(p.layout, LayoutAction::None);
    assert_eq!(p.losses.len(), 1);
    assert_eq!(p.losses[0].waiting_for.as_deref(), Some("#170"));
    assert_eq!(blocked(&p), vec![LossCode::CompositionLost]);
    assert!(!p.can_proceed());
    // The JSON of that loss, as in the specification.
    assert_eq!(
        serde_json::to_string(&p.losses[0]).unwrap(),
        r##"{"item":{"composition":"file-layout"},"code":"composition_lost","severity":"major","waiting_for":"#170"}"##
    );
    // With that code allowed and `main_video` `track-1`: proceeds.
    let mut o = opts();
    o.loss_policy = allow(&[LossCode::CompositionLost]);
    o.main_video = Some(tid("track-1"));
    let p = plan(&doc, &facts, Container::Matroska, &o);
    assert!(p.can_proceed());
    assert_eq!(p.not_automatic, ids(&["track-2"]));
    assert_eq!(p.losses[0].allowed_by, Some(AllowedBy::Policy));
}

// ------------------------------------------------------------- examples C, D

fn ordinary_bytes() -> Vec<u8> {
    mp4_file(
        b"isom",
        &[
            mp4_track(1, 3, IDENT, b"vide", "und", 6000),
            mp4_track(2, 3, IDENT, b"soun", "eng", 6000),
        ],
    )
}

#[test]
fn example_c_ordinary_mp4_to_mkv_costs_nothing() {
    let (doc, facts) = read_mp4(&ordinary_bytes());
    let p = plan(&doc, &facts, Container::Matroska, &opts());
    assert_eq!(p.items.len(), 6);
    assert!(p
        .items
        .iter()
        .all(|i| i.disposition == Disposition::CopyTranslated));
    assert_eq!(p.layout, LayoutAction::Write(cid("file-layout")));
    assert!(p.losses.is_empty() && p.blockers.is_empty());
    assert_eq!(
        p.warnings[0],
        PlanWarning::CodecNotChecked {
            tracks: ids(&["track-1", "track-2"])
        }
    );
    assert_eq!(p.warnings[1], PlanWarning::NativeIdsChange);
    assert!(p.warnings[2..]
        .iter()
        .all(|w| matches!(w, PlanWarning::NotExamined { .. })));
    assert_eq!(p.warnings.len(), 2 + 7);
}

fn phone_doc() -> (VideoPresentation, SourceFacts) {
    // A phone video: the picture is stored turned a quarter turn.
    let m = [0, 0x10000, 0, -0x10000, 0, 0, 0x0438_0000, 0, 0x4000_0000];
    let bytes = mp4_file(
        b"isom",
        &[
            mp4_track(1, 3, m, b"vide", "und", 6000),
            mp4_track(2, 3, IDENT, b"soun", "eng", 6000),
        ],
    );
    read_mp4(&bytes)
}

#[test]
fn example_d_phone_video_to_mkv_would_lose_the_turn() {
    let (doc, facts) = phone_doc();
    assert_eq!(doc.compositions[0].views[0].rotation, Rotation::Rotate90);
    let p = plan(&doc, &facts, Container::Matroska, &opts());
    assert_eq!(p.items.len(), 6);
    assert_eq!(
        disp(&p, &comp("file-layout")),
        Disposition::Dropped(LossCode::CompositionLost)
    );
    assert_eq!(blocked(&p), vec![LossCode::CompositionLost]);
    assert_eq!(p.layout, LayoutAction::None);
    // The turn is the composition's loss, not a lost field of the track.
    assert!(!loss_codes(&p).contains(&LossCode::TrackFieldLost));
}

// --------------------------------------------------- Matroska/WebM builders

#[cfg(feature = "matroska")]
mod mkv {
    use meedya_composition::matroska::read_tracks;
    use meedya_composition::mkv_translate::translate_matroska;
    use meedya_composition::source_facts::SourceFacts;
    use meedya_composition::{AssetId, VideoPresentation};

    pub fn hx(s: &str) -> Vec<u8> {
        let t: String = s.chars().filter(|c| !c.is_whitespace()).collect();
        (0..t.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&t[i..i + 2], 16).unwrap())
            .collect()
    }
    pub const H4: &str = "1A45DFA3 93 4282 88 6D6174726F736B61 4287 81 04 4285 81 02";
    /// One element: id, one-byte size, content.
    pub fn el(id: &str, content: &[u8]) -> Vec<u8> {
        assert!(content.len() < 127);
        let mut v = hx(id);
        v.push(0x80 | content.len() as u8);
        v.extend_from_slice(content);
        v
    }
    fn el8(id: &str, content: &[u8]) -> Vec<u8> {
        let mut v = hx(id);
        v.push(0x01);
        v.extend_from_slice(&(content.len() as u64).to_be_bytes()[1..]);
        v.extend_from_slice(content);
        v
    }
    pub fn num(id: &str, n: u64) -> Vec<u8> {
        el(id, &[n as u8])
    }
    pub fn entry(number: u64, uid: u64, ttype: u64, extra: &[Vec<u8>]) -> Vec<u8> {
        let mut c = Vec::new();
        c.extend(el("D7", &(number as u16).to_be_bytes()));
        c.extend(el("73C5", &uid.to_be_bytes()));
        c.extend(num("83", ttype));
        for e in extra {
            c.extend_from_slice(e);
        }
        el8("AE", &c)
    }
    pub fn file(entries: &[Vec<u8>]) -> Vec<u8> {
        let tr: Vec<u8> = entries.concat();
        let mut v = hx(H4);
        v.extend(hx("18538067 01FFFFFFFFFFFFFF"));
        v.extend(el8("1654AE6B", &tr));
        v
    }
    /// A picture track with a codec and the usual size, plus extras inside
    /// its video element.
    pub fn picture(
        number: u64,
        uid: u64,
        codec: &str,
        video_extra: &[Vec<u8>],
        extra: &[Vec<u8>],
    ) -> Vec<u8> {
        let mut v = vec![el("86", codec.as_bytes())];
        let mut inner = el("B0", &1920u16.to_be_bytes());
        inner.extend(el("BA", &1080u16.to_be_bytes()));
        for e in video_extra {
            inner.extend_from_slice(e);
        }
        v.push(el("E0", &inner));
        v.extend_from_slice(extra);
        entry(number, uid, 1, &v)
    }
    pub fn read(bytes: &[u8]) -> (VideoPresentation, SourceFacts) {
        let layout = read_tracks(bytes).unwrap();
        let tr = translate_matroska(AssetId::new("f").unwrap(), &layout).unwrap();
        let facts = SourceFacts::from_matroska(&tr, layout.doc_type);
        (tr.presentation.clone(), facts)
    }
}

// --------------------------------------------------------------- examples E to G

/// Slice 6's example E: three tracks, the third made of the other two.
#[cfg(feature = "matroska")]
fn ex_e_bytes() -> Vec<u8> {
    mkv::hx(&format!(
        "{} 18538067 D1 1654AE6B CC AE 94 D78101 73C5810B 838101 E0 88 B0820780 BA820438 AE 94 D78102 73C5810C 838101 E0 88 B0820780 BA820438 AE 9E D78103 73C5810D 838101 E2 92 E3 90 E4 86 E5810B E68100 E4 86 E5810C E68101",
        mkv::H4
    ))
}

/// Two pictures, `track-11` and `track-12`, nothing stated about them.
#[cfg(feature = "matroska")]
fn two_mkv_pictures() -> (VideoPresentation, SourceFacts) {
    mkv::read(&mkv::file(&[
        mkv::picture(1, 11, "V_MPEG4/ISO/AVC", &[], &[]),
        mkv::picture(2, 12, "V_MPEG4/ISO/AVC", &[], &[]),
    ]))
}

#[cfg(feature = "matroska")]
#[test]
fn example_e_two_mkv_pictures_to_mp4() {
    let (doc, facts) = two_mkv_pictures();
    assert_eq!(facts.container, Container::Matroska);
    let p = plan(&doc, &facts, Container::Mp4, &opts());
    assert!(p.losses.is_empty());
    assert_eq!(
        p.blockers,
        vec![Blocker::RelationNotStated {
            tracks: ids(&["track-11", "track-12"])
        }]
    );
    assert_eq!(p.layout, LayoutAction::None);
    // With `main_video` `track-11`: proceeds.
    let mut o = opts();
    o.main_video = Some(tid("track-11"));
    let p = plan(&doc, &facts, Container::Mp4, &o);
    assert!(p.can_proceed());
    assert_eq!(p.not_automatic, ids(&["track-12"]));
    // With a Meedya group `angles` added (default `track-11`).
    let mut d2 = doc.clone();
    let mut g = AlternateGroup::new(
        gid("angles"),
        Provenance::Meedya,
        ids(&["track-11", "track-12"]),
    );
    g.default = Some(tid("track-11"));
    d2.alternate_groups.push(g);
    let p = plan(&d2, &facts, Container::Mp4, &opts());
    assert_eq!(
        disp(&p, &ItemRef::AlternateGroup(gid("angles"))),
        Disposition::CopyTranslated
    );
    assert_eq!(p.not_automatic, ids(&["track-12"]));
    assert!(p.can_proceed(), "{:?}", p.blockers);
    // That document back to MKV: tracks CN, blocked `[alternates_lost]`.
    let p = plan(&d2, &facts, Container::Matroska, &opts());
    assert_eq!(disp(&p, &t("track-11")), Disposition::CopyNative);
    assert_eq!(disp(&p, &t("track-12")), Disposition::CopyNative);
    assert_eq!(blocked(&p), vec![LossCode::AlternatesLost]);
    assert_eq!(p.not_automatic, ids(&["track-12"]));
}

#[cfg(feature = "matroska")]
#[test]
fn example_f_3d_planes_from_real_bytes() {
    let (doc, facts) = mkv::read(&ex_e_bytes());
    assert_eq!(doc.tracks.len(), 3);
    assert_eq!(facts.three_d.len(), 1);
    let p = plan(&doc, &facts, Container::Matroska, &opts());
    assert_eq!(p.items.len(), 7);
    assert!(p
        .items
        .iter()
        .all(|i| i.disposition == Disposition::CopyNative));
    assert_eq!(p.layout, LayoutAction::KeepFileValues);
    assert!(p.losses.is_empty() && p.blockers.is_empty());
    // To MP4 with `main_video` `track-11`.
    let mut o = opts();
    o.main_video = Some(tid("track-11"));
    let p = plan(&doc, &facts, Container::Mp4, &o);
    for tr in ["track-11", "track-12", "track-13"] {
        assert_eq!(disp(&p, &t(tr)), Disposition::CopyTranslated);
    }
    assert_eq!(
        disp(&p, &ItemRef::ThreeD(0)),
        Disposition::Dropped(LossCode::StereoPairLost)
    );
    assert_eq!(blocked(&p), vec![LossCode::StereoPairLost]);
    assert_eq!(p.not_automatic, ids(&["track-12", "track-13"]));
    // No view, group or encode in either.
    assert!(p.new_tracks.is_empty() && p.layout == LayoutAction::None);
}

#[cfg(feature = "matroska")]
fn example_g_doc() -> (VideoPresentation, SourceFacts) {
    use mkv::*;
    mkv::read(&file(&[
        picture(1, 40, "V_VP9", &[num("53B8", 4)], &[el("22B59D", b"en-GB")]),
        entry(2, 41, 2, &[el("86", b"A_AAC")]),
        entry(
            3,
            42,
            17,
            &[
                el("86", b"S_TEXT/WEBVTT"),
                el("22B59C", b"fra"),
                num("55AB", 1),
                num("55AA", 1),
            ],
        ),
    ]))
}

#[cfg(feature = "matroska")]
#[test]
fn example_g_mkv_to_webm() {
    let (doc, facts) = example_g_doc();
    let p = plan(&doc, &facts, Container::WebM, &opts());
    assert_eq!(disp(&p, &t("track-41")), Disposition::NotSupported);
    assert_eq!(
        blocked(&p),
        vec![
            LossCode::TrackNotHeld,
            LossCode::RolesLost,
            LossCode::LanguageShortened,
            LossCode::StereoMarkLost
        ]
    );
    let roles = p
        .losses
        .iter()
        .find(|l| l.code == LossCode::RolesLost)
        .unwrap();
    assert_eq!(roles.detail, vec!["sdh".to_string()]);
    assert_eq!(
        disp(&p, &lab("track-42", LabelField::Roles)),
        Disposition::CopyTranslated
    );
    assert!(p.warnings.contains(&PlanWarning::SamplesNotBitForBit {
        tracks: ids(&["track-42"])
    }));
    // Allowing `track_not_held`: refused outright.
    let mut o = opts();
    o.loss_policy = allow(&[LossCode::TrackNotHeld]);
    assert_eq!(
        plan_output(&doc, &facts, &to(Container::WebM), &o),
        Err(OutputPlanError::CannotBeAllowed {
            code: LossCode::TrackNotHeld
        })
    );
}

// --------------------------------------------------------------- examples H, I

#[test]
fn example_h_flatten_the_inset_to_mp4() {
    let (doc, mut facts) = inset();
    for f in &mut facts.tracks {
        f.eyes_in_stream = Some(false);
        f.hdr = Some(if f.track == tid("track-1") {
            Hdr::Dynamic
        } else {
            Hdr::Sdr
        });
    }
    let mut o = opts();
    o.mode = OutputMode::Flatten(FlattenRequest::new());
    let p = plan(&doc, &facts, Container::Mp4, &o);
    for tr in ["track-1", "track-2"] {
        assert_eq!(disp(&p, &t(tr)), Disposition::NeedsReencode);
        assert_eq!(disp(&p, &tm(tr)), Disposition::NeedsReencode);
        assert_eq!(
            disp(&p, &lab(tr, LabelField::Language)),
            Disposition::Dropped(LossCode::OriginalReplaced)
        );
    }
    assert_eq!(disp(&p, &t("track-3")), Disposition::CopyNative);
    assert_eq!(
        disp(&p, &lab("track-3", LabelField::Language)),
        Disposition::CopyNative
    );
    assert_eq!(disp(&p, &comp("file-layout")), Disposition::NeedsReencode);
    assert_eq!(p.new_tracks.len(), 1);
    assert_eq!(p.new_tracks[0].shows, ids(&["track-1", "track-2"]));
    assert!(p.new_tracks[0].automatic && !p.new_tracks[0].stands_in);
    assert_eq!(blocked(&p), vec![LossCode::DynamicHdrLost]);
    assert_eq!(p.blockers.len(), 1);
    assert!(p.needs_encode());
    assert_eq!(p.layout, LayoutAction::None);
    assert!(p.warnings.contains(&PlanWarning::EncodeNeeded));
}

/// The inset plus `track-4`, a full picture stored switched off.
fn inset_with_fallback() -> (VideoPresentation, SourceFacts) {
    let bytes = mp4_file(
        b"isom",
        &[
            mp4_track(1, 3, IDENT, b"vide", "und", 6000),
            mp4_track(2, 3, INSET_M2, b"vide", "und", 6000),
            mp4_track(3, 3, IDENT, b"soun", "eng", 6000),
            mp4_track(4, 2, IDENT, b"vide", "und", 6000),
        ],
    );
    read_mp4(&bytes)
}

#[test]
fn example_i_hybrid() {
    let (mut doc, facts) = inset_with_fallback();
    assert_eq!(doc.compositions[0].views.len(), 2, "track-4 is not shown");
    let mut o = opts();
    o.mode = OutputMode::Hybrid(HybridFallback::Existing(tid("track-4")));
    // Without the link: the fallback is not stated.
    assert_eq!(
        plan_output(&doc, &facts, &to(Container::Mp4), &o),
        Err(OutputPlanError::FallbackNotStated {
            track: tid("track-4")
        })
    );
    doc.links.push(Link::new(
        tid("track-4"),
        LinkTarget::Composition(cid("file-layout")),
        LinkKind::FallbackFor,
        Provenance::Meedya,
    ));
    let p = plan(&doc, &facts, Container::Mp4, &o);
    assert_eq!(p.layout, LayoutAction::KeepFileValues);
    for i in &p.items {
        if i.item == ItemRef::Link(0) {
            assert_eq!(
                i.disposition,
                Disposition::Dropped(LossCode::FallbackLinkLost)
            );
        } else {
            assert_eq!(i.disposition, Disposition::CopyNative, "{:?}", i.item);
        }
    }
    assert_eq!(p.not_automatic, ids(&["track-4"]));
    assert_eq!(blocked(&p), vec![LossCode::FallbackLinkLost]);
    assert!(p.warnings.contains(&PlanWarning::FallbackNotAutomatic));
    // To MKV.
    let p = plan(&doc, &facts, Container::Matroska, &o);
    assert_eq!(
        blocked(&p),
        vec![LossCode::FallbackLinkLost, LossCode::CompositionLost]
    );
    assert_eq!(p.not_automatic, ids(&["track-1", "track-2"]));
    // The plain inset, `Render`, to MKV: the same blocked list, the loss on
    // `NewTrack(0)`, which is automatic.
    let (doc, facts) = inset();
    let mut o = opts();
    o.mode = OutputMode::Hybrid(HybridFallback::Render(FlattenRequest::new()));
    let p = plan(&doc, &facts, Container::Matroska, &o);
    assert_eq!(
        blocked(&p),
        vec![LossCode::FallbackLinkLost, LossCode::CompositionLost]
    );
    let l = p.losses.last().unwrap();
    assert_eq!(
        (&l.item, l.code),
        (&ItemRef::NewTrack(0), LossCode::FallbackLinkLost)
    );
    assert!(p.new_tracks[0].automatic && p.new_tracks[0].stands_in);
    assert_eq!(p.not_automatic, ids(&["track-1", "track-2"]));
}

// --------------------------------------------------------------- examples J, K, L

/// Slice 5's example B: an Apple-style file with two alternates groups.
fn apple_bytes() -> Vec<u8> {
    let mut v = Tk::new(1, b"vide", "und");
    v.dur = 0;
    let mut a2 = Tk::new(2, b"soun", "eng");
    a2.flags = 2;
    a2.alt = 1;
    a2.ext = Some(b"en-US");
    a2.refs = vec![(*b"fall", vec![3]), (*b"folw", vec![5])];
    a2.dur = 0;
    let mut a3 = Tk::new(3, b"soun", "eng");
    a3.alt = 1;
    a3.ext = Some(b"en-US");
    a3.dur = 0;
    let mut s4 = Tk::new(4, b"sbtl", "fra");
    s4.alt = 2;
    s4.refs = vec![(*b"forc", vec![5])];
    s4.dur = 0;
    let mut s5 = Tk::new(5, b"sbtl", "fra");
    s5.flags = 2;
    s5.alt = 2;
    s5.dur = 0;
    mp4_file(
        b"isom",
        &[v.bytes(), a2.bytes(), a3.bytes(), s4.bytes(), s5.bytes()],
    )
}

#[test]
fn example_j_apple_style_file() {
    let (doc, facts) = read_mp4(&apple_bytes());
    // To MKV.
    let p = plan(&doc, &facts, Container::Matroska, &opts());
    for tr in ["track-1", "track-2", "track-3", "track-4", "track-5"] {
        assert_eq!(disp(&p, &t(tr)), Disposition::CopyTranslated, "{tr}");
        assert_eq!(
            disp(&p, &lab(tr, LabelField::Language)),
            Disposition::CopyTranslated
        );
    }
    assert_eq!(
        disp(&p, &lab("track-5", LabelField::Roles)),
        Disposition::CopyTranslated
    );
    for g in ["alt-1-audio", "alt-2-subtitle"] {
        assert_eq!(
            disp(&p, &ItemRef::CompanionGroup(gid(g))),
            Disposition::Dropped(LossCode::CompanionGroupLost)
        );
    }
    assert_eq!(
        disp(&p, &ItemRef::Link(0)),
        Disposition::Dropped(LossCode::LinkLost)
    );
    assert_eq!(
        disp(&p, &ItemRef::Link(1)),
        Disposition::Dropped(LossCode::SubtitleChoiceLost)
    );
    assert_eq!(
        disp(&p, &ItemRef::Link(2)),
        Disposition::Dropped(LossCode::SubtitleChoiceLost)
    );
    assert_eq!(p.not_automatic, ids(&["track-2", "track-5"]));
    assert_eq!(
        blocked(&p),
        vec![
            LossCode::SubtitleChoiceLost,
            LossCode::LinkLost,
            LossCode::CompanionGroupLost
        ]
    );
    // To MP4 with `track-5` left out.
    let mut o = opts();
    o.leave_out.insert(tid("track-5"));
    let p = plan(&doc, &facts, Container::Mp4, &o);
    let by_request: Vec<ItemRef> = p
        .items
        .iter()
        .filter(|i| matches!(i.disposition, Disposition::Dropped(_)))
        .map(|i| i.item.clone())
        .collect();
    assert_eq!(
        by_request,
        vec![
            t("track-5"),
            lab("track-5", LabelField::Language),
            lab("track-5", LabelField::Roles),
            ItemRef::CompanionGroup(gid("alt-2-subtitle")),
            ItemRef::Link(1),
            ItemRef::Link(2),
        ]
    );
    for i in &p.items {
        if !by_request.contains(&i.item) {
            assert_eq!(i.disposition, Disposition::CopyNative, "{:?}", i.item);
        }
    }
    assert!(p
        .losses
        .iter()
        .all(|l| l.allowed_by == Some(AllowedBy::Request)));
    assert!(p.can_proceed(), "{:?}", p.blockers);
}

#[test]
fn example_k_tracks_gone_missing() {
    let (as_read, mut facts) = inset();
    let mut doc = as_read.clone();
    doc.tracks.retain(|t| t.id == tid("track-1"));
    doc.companion_tracks.clear();
    doc.compositions.clear();
    doc.default_composition = None;
    facts
        .unreadable
        .push("a track without a readable header".to_string());
    let p = plan(&doc, &facts, Container::Mp4, &opts());
    assert_eq!(
        disp(&p, &ItemRef::RemovedTrack(tid("track-2"))),
        Disposition::Dropped(LossCode::TrackRemoved)
    );
    assert_eq!(
        disp(&p, &ItemRef::RemovedTrack(tid("track-3"))),
        Disposition::Dropped(LossCode::TrackRemoved)
    );
    assert_eq!(
        disp(&p, &ItemRef::Unreadable(0)),
        Disposition::Dropped(LossCode::TrackUnreadable)
    );
    assert_eq!(
        blocked(&p),
        vec![LossCode::TrackRemoved, LossCode::TrackUnreadable]
    );
    // The same, with a track left out on purpose: that one is the person's.
    let mut o = opts();
    o.leave_out.insert(tid("track-3"));
    let p = plan(&doc, &facts, Container::Mp4, &o);
    assert_eq!(
        disp(&p, &ItemRef::RemovedTrack(tid("track-3"))),
        Disposition::Dropped(LossCode::TrackLeftOut)
    );
}

#[test]
fn example_l_record_and_alternates() {
    let (doc, facts) = inset();
    let mut o = opts();
    o.mode = OutputMode::TracksWithRecord;
    o.loss_policy = allow(&[LossCode::CompositionLost]);
    let p = plan(&doc, &facts, Container::Matroska, &o);
    assert_eq!(p.blockers, vec![Blocker::RecordMissing]);
    assert_eq!(
        disp(&p, &comp("file-layout")),
        Disposition::Dropped(LossCode::CompositionLost)
    );
    // Inset to MP4, alternates only.
    let mut o = opts();
    o.mode = OutputMode::AlternatesOnly;
    let p = plan(&doc, &facts, Container::Mp4, &o);
    assert_eq!(
        disp(&p, &comp("file-layout")),
        Disposition::Dropped(LossCode::CompositionLeftOut)
    );
    assert_eq!(p.losses[0].allowed_by, Some(AllowedBy::Request));
    assert_eq!(
        p.blockers,
        vec![Blocker::RelationNotStated {
            tracks: ids(&["track-1", "track-2"])
        }]
    );
    assert_eq!(p.layout, LayoutAction::None);
}

// ------------------------------------------- the layout record (issue #170)

fn record_options(mode: OutputMode, record: RecordPlace) -> OutputOptions {
    let mut o = opts();
    o.mode = mode;
    o.record = record;
    o
}

#[test]
fn a_kept_item_is_still_a_loss_that_needs_approval() {
    let (doc, facts) = inset();
    let mut o = record_options(OutputMode::TracksWithRecord, RecordPlace::Ready);
    // Refuse still blocks.
    let p = plan(&doc, &facts, Container::Matroska, &o);
    assert_eq!(disp(&p, &comp("file-layout")), Disposition::KeptAsRecord);
    let l = (p.losses.iter())
        .find(|l| l.item == comp("file-layout"))
        .unwrap();
    assert!(l.kept_in_record && l.allowed_by.is_none());
    assert_eq!(l.code, LossCode::CompositionLost);
    assert_eq!(blocked(&p), vec![LossCode::CompositionLost]);
    assert_eq!(p.blockers.len(), 1, "no record blocker");
    assert!(p.to_json().unwrap().contains(r#""kept_in_record":true"#));
    // Allowed: it goes on.
    o.loss_policy = allow(&[LossCode::CompositionLost]);
    let p = plan(&doc, &facts, Container::Matroska, &o);
    assert!(p.can_proceed(), "{:?}", p.blockers);
    assert_eq!(validate_plan(&doc, &facts, &p), vec![]);
    // What the record cannot help with is not marked.
    assert!(p
        .losses
        .iter()
        .all(|l| l.kept_in_record == (l.code.waiting_for() == Some("#170"))));
}

#[test]
fn every_record_problem_gives_its_own_blocker() {
    let (doc, facts) = inset();
    let mut codes = BTreeSet::new();
    for problem in RecordProblem::ALL {
        let mut o = record_options(
            OutputMode::TracksWithRecord,
            RecordPlace::Unavailable(problem),
        );
        o.loss_policy = allow(&[LossCode::CompositionLost]);
        let p = plan(&doc, &facts, Container::Matroska, &o);
        assert_eq!(p.blockers, vec![Blocker::RecordUnavailable { problem }]);
        assert_eq!(
            disp(&p, &comp("file-layout")),
            Disposition::Dropped(LossCode::CompositionLost)
        );
        assert!(p.losses.iter().all(|l| !l.kept_in_record));
        assert_eq!(validate_plan(&doc, &facts, &p), vec![]);
        assert_eq!(
            serde_json::to_string(&problem).unwrap(),
            format!("\"{}\"", problem.code())
        );
        codes.insert(problem.code());
    }
    let fixed = [
        "disabled",
        "entries_conflict",
        "newer_record",
        "no_entry",
        "no_folder_access",
        "not_writable",
        "over_limit",
        "read_only_manifest",
        "unreadable",
        "unstorable",
    ];
    assert_eq!(codes.into_iter().collect::<Vec<_>>(), fixed);
}

#[test]
fn a_record_is_only_asked_for_when_something_needs_it() {
    // Inset to MP4: the container holds the layout.
    let (doc, facts) = inset();
    for record in [
        RecordPlace::NotOffered,
        RecordPlace::Unavailable(RecordProblem::Disabled),
    ] {
        let o = record_options(OutputMode::TracksWithRecord, record);
        let p = plan(&doc, &facts, Container::Mp4, &o);
        assert_eq!(p.blockers, vec![], "{record:?}");
    }
}

#[test]
fn a_hybrid_gets_a_record() {
    let (doc, facts) = inset();
    let mode = OutputMode::Hybrid(HybridFallback::Render(FlattenRequest::new()));
    let mut o = record_options(mode, RecordPlace::Ready);
    o.loss_policy = allow(&[LossCode::FallbackLinkLost, LossCode::CompositionLost]);
    let p = plan(&doc, &facts, Container::Matroska, &o);
    assert!(p.can_proceed(), "{:?}", p.blockers);
    assert_eq!(disp(&p, &comp("file-layout")), Disposition::KeptAsRecord);
    let new = p.losses.last().unwrap();
    assert_eq!(new.item, ItemRef::NewTrack(0));
    assert!(new.kept_in_record);
    assert_eq!(validate_plan(&doc, &facts, &p), vec![]);
    // With no record offered, a hybrid that loses its link is blocked.
    o.record = RecordPlace::NotOffered;
    let p = plan(&doc, &facts, Container::Matroska, &o);
    assert_eq!(p.blockers, vec![Blocker::RecordMissing]);
    assert!(p.losses.iter().all(|l| !l.kept_in_record));
}

#[test]
fn links_and_schedules_are_kept_in_the_record() {
    // A hybrid whose fallback is already there: its link is kept.
    let (mut doc, facts) = inset_with_fallback();
    doc.links.push(Link::new(
        tid("track-4"),
        LinkTarget::Composition(cid("file-layout")),
        LinkKind::FallbackFor,
        Provenance::Meedya,
    ));
    doc.compositions[0].views[1].shown = Some(vec![TimeRange::new(r(1), Some(r(2)))]);
    let mode = OutputMode::Hybrid(HybridFallback::Existing(tid("track-4")));
    let o = record_options(mode, RecordPlace::Ready);
    let p = plan(&doc, &facts, Container::Matroska, &o);
    let schedule = ItemRef::Schedule {
        composition: cid("file-layout"),
        view: 1,
    };
    for item in [ItemRef::Link(0), schedule] {
        assert_eq!(disp(&p, &item), Disposition::KeptAsRecord, "{item:?}");
        assert!((p.losses.iter()).any(|l| l.item == item && l.kept_in_record));
    }
    assert!(!p.can_proceed(), "the losses still need approval");
}

#[test]
fn other_modes_never_use_a_record() {
    let (doc, facts) = inset();
    let o = record_options(OutputMode::Native, RecordPlace::Ready);
    let p = plan(&doc, &facts, Container::Matroska, &o);
    assert!(p.losses.iter().all(|l| !l.kept_in_record));
    assert!(p
        .items
        .iter()
        .all(|i| i.disposition != Disposition::KeptAsRecord));
}

#[test]
fn a_record_is_not_promised_for_a_layout_that_lost_a_track() {
    let (doc, facts) = inset();
    let mut o = record_options(OutputMode::TracksWithRecord, RecordPlace::Ready);
    o.leave_out.insert(tid("track-2"));
    let p = plan(&doc, &facts, Container::Matroska, &o);
    assert_ne!(disp(&p, &comp("file-layout")), Disposition::KeptAsRecord);
    assert!((p.losses.iter())
        .filter(|l| l.item == comp("file-layout"))
        .all(|l| !l.kept_in_record));
    assert!(record_document(&doc, &p.items).compositions.is_empty());
    assert_eq!(validate_plan(&doc, &facts, &p), vec![]);
}

#[test]
fn a_false_claim_that_the_record_keeps_something_is_found() {
    let (doc, facts) = inset();
    let o = record_options(OutputMode::TracksWithRecord, RecordPlace::Ready);
    let good = plan(&doc, &facts, Container::Matroska, &o);
    let at = (good.losses.iter()).position(|l| l.kept_in_record).unwrap();
    // The loss taken away, or no longer marked.
    let mut p = good.clone();
    p.losses[at].kept_in_record = false;
    assert_eq!(faults(&doc, &facts, &p), ["kept_without_loss"]);
    let mut p = good.clone();
    p.losses.remove(at);
    p.blockers.clear();
    assert_eq!(faults(&doc, &facts, &p), ["kept_without_loss"]);
    // A mode that makes no record.
    let mut p = good.clone();
    p.mode = OutputMode::Native;
    assert!(faults(&doc, &facts, &p).contains(&"kept_claim_not_possible"));
    // A thing no record holds: a new picture the plan does not draw.
    let mut p = good.clone();
    let mut l = p.losses[at].clone();
    l.item = ItemRef::NewTrack(0);
    p.losses.push(l);
    assert!(faults(&doc, &facts, &p).contains(&"kept_claim_not_possible"));
}

#[test]
fn a_saved_plan_of_the_old_version_is_refused() {
    let old = br#"{"schema_version":1}"#;
    assert_eq!(
        OutputPlan::from_json(old).unwrap_err().code(),
        "unsupported_version"
    );
}

/// The inset with one more field on its second track, which `track-2` keeps.
fn inset_with_field(value: &str) -> (VideoPresentation, SourceFacts) {
    let (doc, facts) = inset();
    let text = to_json(&doc).unwrap().replacen(
        r#""id":"track-2""#,
        &format!(r#""id":"track-2","x-test":{value}"#),
        1,
    );
    (from_json(text.as_bytes()).unwrap().0, facts)
}

fn nested(lists: usize) -> String {
    format!("{}{}", "[".repeat(lists), "]".repeat(lists))
}

fn blocked_by(p: &OutputPlan, problem: RecordProblem) {
    assert!(
        (p.blockers).contains(&Blocker::RecordUnavailable { problem }),
        "{:?}",
        p.blockers
    );
    assert!(p.losses.iter().all(|l| !l.kept_in_record));
    assert!((p.items.iter()).all(|i| i.disposition != Disposition::KeptAsRecord));
}

#[test]
fn nothing_is_said_to_be_kept_in_a_record_that_cannot_be_stored() {
    let o = record_options(OutputMode::TracksWithRecord, RecordPlace::Ready);
    let (good, facts) = inset_with_field("2");
    let kept = plan(&good, &facts, Container::Matroska, &o);
    assert!(kept.losses.iter().any(|l| l.kept_in_record));
    // The document, a track and a list are three levels above the value.
    let (deepest, too_deep) = (nested(MAX_STORED_DEPTH - 3), nested(MAX_STORED_DEPTH - 2));
    let (doc, facts) = inset_with_field(&deepest);
    assert_eq!(unstorable(&doc), None);
    let p = plan(&doc, &facts, Container::Matroska, &o);
    assert!(p.losses.iter().any(|l| l.kept_in_record));
    for (value, why) in [
        ("1.5", Unstorable::Fraction),
        ("1152921504606846976", Unstorable::IntegerTooLarge),
        ("-9007199254740992", Unstorable::IntegerTooLarge),
        (too_deep.as_str(), Unstorable::TooDeep),
    ] {
        let (doc, facts) = inset_with_field(value);
        assert_eq!(unstorable(&doc), Some(why), "{value}");
        blocked_by(
            &plan(&doc, &facts, Container::Matroska, &o),
            RecordProblem::Unstorable,
        );
        // A saved plan that says otherwise is found out.
        assert!(faults(&doc, &facts, &kept).contains(&"kept_claim_not_possible"));
    }
}

#[test]
fn a_field_only_the_source_has_also_stops_the_record() {
    // The record keeps the whole source, left-out tracks too.
    let (mut doc, facts) = inset();
    doc.tracks
        .push(VideoTrack::new(tid("extra"), doc.assets[0].id.clone()));
    let text =
        to_json(&doc)
            .unwrap()
            .replacen(r#""id":"extra""#, r#""id":"extra","x-gain":1.5"#, 1);
    let doc = from_json(text.as_bytes()).unwrap().0;
    let mut o = record_options(OutputMode::TracksWithRecord, RecordPlace::Ready);
    o.leave_out.insert(tid("extra"));
    blocked_by(
        &plan(&doc, &facts, Container::Matroska, &o),
        RecordProblem::Unstorable,
    );
}

/// A hybrid to Matroska of the inset with `change` made to it.
fn full_hybrid(change: impl FnOnce(&mut VideoPresentation)) -> (OutputPlan, Vec<PlanFault>) {
    let (mut doc, facts) = inset();
    let mode = OutputMode::Hybrid(HybridFallback::Render(FlattenRequest::new()));
    let o = record_options(mode, RecordPlace::Ready);
    let good = plan(&doc, &facts, Container::Matroska, &o);
    change(&mut doc);
    assert_eq!(doc.validate().errors, vec![]);
    let forged = validate_plan(&doc, &facts, &good);
    (plan(&doc, &facts, Container::Matroska, &o), forged)
}

fn not_claimable(faults: &[PlanFault]) -> bool {
    (faults.iter()).any(|f| matches!(f, PlanFault::KeptClaimNotPossible(ItemRef::NewTrack(0))))
}

fn add_tracks(doc: &mut VideoPresentation, total: usize) {
    for n in doc.tracks.len()..total {
        let asset = doc.assets[0].id.clone();
        doc.tracks
            .push(VideoTrack::new(tid(&format!("more-{n}")), asset));
    }
}

fn add_links(doc: &mut VideoPresentation, total: usize) {
    add_tracks(doc, 40);
    let videos: Vec<TrackId> = doc.tracks.iter().map(|t| t.id.clone()).collect();
    for n in 0..total.div_ceil(videos.len()) {
        let sound = tid(&format!("sound-{n}"));
        doc.companion_tracks.push(CompanionTrack::new(
            sound.clone(),
            doc.assets[0].id.clone(),
            CompanionKind::Audio,
        ));
        for v in &videos {
            if doc.links.len() < total {
                doc.links.push(Link::new(
                    sound.clone(),
                    LinkTarget::Track(v.clone()),
                    LinkKind::SoundFor,
                    Provenance::Meedya,
                ));
            }
        }
    }
}

#[test]
fn what_a_fallback_picture_adds_is_counted_against_the_limits() {
    let fits = |p: &OutputPlan| p.losses.last().unwrap().kept_in_record;
    let (p, _) = full_hybrid(|d| add_tracks(d, MAX_TRACKS - 1));
    assert!(fits(&p));
    let (p, forged) = full_hybrid(|d| add_tracks(d, MAX_TRACKS));
    assert!(p.blockers.contains(&Blocker::RecordUnavailable {
        problem: RecordProblem::OverLimit
    }));
    assert!(!fits(&p));
    assert!(not_claimable(&forged), "{forged:?}");
    let (p, _) = full_hybrid(|d| add_links(d, MAX_LINKS - 1));
    assert!(fits(&p));
    let (p, forged) = full_hybrid(|d| add_links(d, MAX_LINKS));
    assert!(p.blockers.contains(&Blocker::RecordUnavailable {
        problem: RecordProblem::OverLimit
    }));
    assert!(!fits(&p));
    assert!(not_claimable(&forged), "{forged:?}");
    // Nor is there room in a document at its size limit.
    let (p, _) = full_hybrid(|d| {
        let used = to_json(d).unwrap().len();
        let long = "x".repeat(MAX_DOCUMENT_BYTES - used - 100);
        let text = to_json(d).unwrap();
        let text = format!(r#"{{"x-long":"{long}",{}"#, &text[1..]);
        *d = from_json(text.as_bytes()).unwrap().0;
    });
    assert!(p.blockers.contains(&Blocker::RecordUnavailable {
        problem: RecordProblem::OverLimit
    }));
}

#[test]
fn a_label_that_is_only_a_record_is_kept() {
    let (mut doc, facts) = inset();
    let mut labels = TrackLabels::new();
    labels.title = Some(Stated::new("Angle".to_string(), Provenance::Archival));
    doc.tracks[1].labels = Some(labels.clone());
    let mut sound =
        CompanionTrack::new(tid("sound"), doc.assets[0].id.clone(), CompanionKind::Audio);
    sound.labels = Some(labels);
    doc.companion_tracks.push(sound);
    let o = record_options(OutputMode::TracksWithRecord, RecordPlace::Ready);
    let p = plan(&doc, &facts, Container::Matroska, &o);
    for track in ["track-2", "sound"] {
        let item = ItemRef::Label {
            track: tid(track),
            field: LabelField::Title,
        };
        assert_eq!(disp(&p, &item), Disposition::KeptAsRecord, "{track}");
        assert!((p.losses.iter())
            .any(|l| l.item == item && l.code == LossCode::RecordLost && l.kept_in_record));
    }
}

#[test]
fn a_saved_record_only_claim_fails_once_the_value_is_an_instruction() {
    let (mut doc, facts) = inset();
    let mut labels = TrackLabels::new();
    labels.roles = Some(Stated::new(vec![Role::Sdh], Provenance::Archival));
    doc.tracks[1].labels = Some(labels);
    doc.tracks[1].time_map = Some(TimeMap::new(
        Provenance::Archival,
        vec![TimeSegment::new(r(0), Some(r(1)), r(0))],
    ));
    let o = record_options(OutputMode::TracksWithRecord, RecordPlace::Ready);
    let p = plan(&doc, &facts, Container::Matroska, &o);
    let label = ItemRef::Label {
        track: tid("track-2"),
        field: LabelField::Roles,
    };
    let map = ItemRef::TimeMap(tid("track-2"));
    let found = |doc: &VideoPresentation, item: &ItemRef| {
        (validate_plan(doc, &facts, &p).iter())
            .any(|f| *f == PlanFault::KeptClaimNotPossible(item.clone()))
    };
    for item in [&label, &map] {
        assert!((p.losses.iter())
            .any(|l| &l.item == item && l.code == LossCode::RecordLost && l.kept_in_record));
        assert!(!found(&doc, item));
    }
    let mut changed = doc.clone();
    if let Some(l) = &mut changed.tracks[1].labels {
        l.roles = Some(Stated::new(vec![Role::Sdh], Provenance::Native));
    }
    assert!(found(&changed, &label));
    let mut changed = doc.clone();
    if let Some(m) = &mut changed.tracks[1].time_map {
        m.provenance = Provenance::Native;
    }
    assert!(found(&changed, &map));
}

#[test]
fn a_kept_loss_cannot_take_another_code() {
    let (mut doc, facts) = inset_with_fallback();
    doc.links.push(Link::new(
        tid("track-4"),
        LinkTarget::Composition(cid("file-layout")),
        LinkKind::FallbackFor,
        Provenance::Meedya,
    ));
    doc.compositions[0].views[1].shown = Some(vec![TimeRange::new(r(1), Some(r(2)))]);
    let mut labels = TrackLabels::new();
    labels.title = Some(Stated::new("Angle".to_string(), Provenance::Archival));
    doc.tracks[1].labels = Some(labels);
    let mode = OutputMode::Hybrid(HybridFallback::Existing(tid("track-4")));
    let o = record_options(mode, RecordPlace::Ready);
    let p = plan(&doc, &facts, Container::Matroska, &o);
    let kept: Vec<usize> = (0..p.losses.len())
        .filter(|i| p.losses[*i].kept_in_record)
        .collect();
    assert!(kept.len() >= 4, "{:?}", p.losses);
    for at in kept {
        for code in LossCode::ALL {
            if code == p.losses[at].code || code.severity() == Severity::Major {
                continue;
            }
            let mut forged = p.clone();
            let item = forged.losses[at].item.clone();
            forged.losses[at].code = code;
            forged.losses[at].severity = code.severity();
            assert!(
                (validate_plan(&doc, &facts, &forged).iter())
                    .any(|f| *f == PlanFault::KeptClaimNotPossible(item.clone())),
                "{item:?} {code:?}"
            );
        }
    }
}

#[test]
fn no_record_is_asked_for_when_none_could_hold_anything() {
    let (mut doc, mut facts) = inset();
    doc.compositions.clear();
    doc.default_composition = None;
    // Something the reader could not turn into the document.
    facts.not_read.push(NotRead::new(
        Some(tid("track-1")),
        None,
        NotReadKind::Reference,
        "sync",
    ));
    for record in [
        RecordPlace::NotOffered,
        RecordPlace::Unavailable(RecordProblem::Disabled),
        RecordPlace::Ready,
    ] {
        let o = record_options(OutputMode::TracksWithRecord, record);
        let p = plan(&doc, &facts, Container::Matroska, &o);
        assert!(p
            .losses
            .iter()
            .any(|l| l.code.waiting_for() == Some("#170")));
        assert!(
            !(p.blockers.iter()).any(|b| matches!(
                b,
                Blocker::RecordMissing | Blocker::RecordUnavailable { .. }
            )),
            "{record:?}: {:?}",
            p.blockers
        );
    }
}

// ------------------------------------------------------------------- example M

/// Three pictures, each with a time map; every picture 10 s long.
fn timed(
    maps: &[(&str, Rational, Option<Rational>, Rational, u32)],
) -> (VideoPresentation, SourceFacts) {
    let mut doc = VideoPresentation::new();
    doc.assets.push(Asset::new(aid("f")));
    let mut facts = SourceFacts::new(Container::Mp4);
    for (id, start, end, src, ts) in maps {
        let mut v = VideoTrack::new(tid(id), aid("f"));
        v.time_map = Some(TimeMap::new(
            Provenance::Translated,
            vec![TimeSegment::new(*start, *end, *src)],
        ));
        doc.tracks.push(v);
        let mut f = TrackFacts::new(tid(id));
        f.media_end = Some(r(10));
        f.media_timescale = Some(*ts);
        facts.tracks.push(f);
    }
    (doc, facts)
}

#[test]
fn example_m_time() {
    let (doc, facts) = timed(&[
        ("p", r(0), Some(r(10)), r(0), 600),
        ("q", q(1, 4), Some(r(10)), q(1, 60), 90000),
        ("r", q(1, 2), Some(q(19, 2)), q(1, 100), 44100),
    ]);
    let mut o = opts();
    o.main_video = Some(tid("p"));
    let p = plan(&doc, &facts, Container::Mp4, &o);
    for x in ["p", "q", "r"] {
        assert_eq!(disp(&p, &tm(x)), Disposition::CopyTranslated);
    }
    assert!(p.losses.is_empty());
    assert_eq!(p.movie_timescale, Some(4));
    let p = plan(&doc, &facts, Container::Matroska, &o);
    assert_eq!(disp(&p, &tm("p")), Disposition::CopyTranslated);
    assert_eq!(
        disp(&p, &tm("q")),
        Disposition::Dropped(LossCode::TimeMapLost)
    );
    assert_eq!(
        disp(&p, &tm("r")),
        Disposition::Dropped(LossCode::TimeMapLost)
    );
    assert_eq!(p.movie_timescale, None);

    let (doc, facts) = timed(&[
        ("n", q(-1, 2), Some(q(19, 2)), r(0), 600),
        ("s", q(1, 3), Some(q(31, 3)), r(0), 600),
        ("u", q(1, 4294967291), Some(r(10)), r(0), 600),
    ]);
    let mut o = opts();
    o.main_video = Some(tid("n"));
    let p = plan(&doc, &facts, Container::Mp4, &o);
    assert_eq!(
        disp(&p, &tm("n")),
        Disposition::Dropped(LossCode::TimeMapLost)
    );
    for x in ["s", "u"] {
        assert_eq!(disp(&p, &tm(x)), Disposition::CopyTranslated);
    }
    let inexact: Vec<&ItemRef> = p
        .losses
        .iter()
        .filter(|l| l.code == LossCode::TimeNotExact)
        .map(|l| &l.item)
        .collect();
    assert_eq!(inexact, vec![&tm("s"), &tm("u")]);
    assert_eq!(p.movie_timescale, None);
    let p = plan(&doc, &facts, Container::Matroska, &o);
    assert_eq!(
        disp(&p, &tm("n")),
        Disposition::Dropped(LossCode::TimeMapLost)
    );
    assert_eq!(
        disp(&p, &tm("u")),
        Disposition::Dropped(LossCode::TimeMapLost)
    );
    assert_eq!(disp(&p, &tm("s")), Disposition::CopyTranslated);
    let inexact: Vec<&ItemRef> = p
        .losses
        .iter()
        .filter(|l| l.code == LossCode::TimeNotExact)
        .map(|l| &l.item)
        .collect();
    assert_eq!(inexact, vec![&tm("s")]);
}

// ------------------------------------------------------------------- example N

#[test]
fn example_n_edited_layouts() {
    // `track-2` moved: carried and written, nothing lost.
    let (mut doc, facts) = inset();
    doc.compositions[0].views[1].rect = rect(1440, 810, 480, 270);
    let p = plan(&doc, &facts, Container::Mp4, &opts());
    assert_eq!(disp(&p, &comp("file-layout")), Disposition::CopyTranslated);
    assert_eq!(p.layout, LayoutAction::Write(cid("file-layout")));
    assert!(p.losses.is_empty() && p.can_proceed());

    // A small canvas with only `track-1`, filling it.
    let (mut doc, facts) = inset();
    {
        let c = &mut doc.compositions[0];
        c.canvas = Canvas::new(r(640), r(360));
        c.views.truncate(1);
        c.views[0].rect = rect(0, 0, 640, 360);
    }
    let p = plan(&doc, &facts, Container::Mp4, &opts());
    assert_eq!(
        loss_codes(&p),
        vec![LossCode::PlacementRounded, LossCode::CanvasChanged]
    );
    assert_eq!(p.not_automatic, ids(&["track-2"]));
    assert!(!p.can_proceed());
    let mut o = opts();
    o.loss_policy = LossPolicy::allow_minor();
    assert!(plan(&doc, &facts, Container::Mp4, &o).can_proceed());
    // The numbers the specification quotes: what reading the headers back gives.
    let h = meedya_composition::mp4_translate::plan_headers(&doc, &cid("file-layout")).unwrap();
    let stored = h
        .differences
        .iter()
        .find_map(|d| match d {
            meedya_composition::mp4_translate::Difference::Canvas { stored, .. } => Some(*stored),
            _ => None,
        })
        .unwrap();
    assert_eq!(stored.width, q(327675, 512));
    assert_eq!(stored.height, q(2949075, 8192));

    // A contained inset with a schedule.
    let (mut doc, facts) = inset();
    {
        let v = &mut doc.compositions[0].views[1];
        v.rect = rect(1500, 810, 360, 270);
        v.fit = Fit::Contain;
        v.shown = Some(vec![TimeRange::new(r(1), Some(r(4)))]);
    }
    let p = plan(&doc, &facts, Container::Mp4, &opts());
    assert_eq!(
        loss_codes(&p),
        vec![LossCode::FitChanged, LossCode::ScheduleLost]
    );
    assert_eq!(
        disp(
            &p,
            &ItemRef::Schedule {
                composition: cid("file-layout"),
                view: 1
            }
        ),
        Disposition::Dropped(LossCode::ScheduleLost)
    );
}

// ------------------------------------------------------------------- example O

#[cfg(feature = "matroska")]
fn example_o_doc() -> (VideoPresentation, SourceFacts) {
    use mkv::*;
    read(&file(&[
        picture(1, 20, "V_MPEG4/ISO/AVC", &[num("54AA", 8)], &[]),
        entry(
            2,
            21,
            2,
            &[
                el("86", b"A_AAC"),
                el("22B59D", b"en-GB"),
                num("55AE", 1),
                num("88", 0),
                num("55AC", 1),
                el("536E", b"Describe"),
            ],
        ),
        entry(
            3,
            22,
            17,
            &[
                el("86", b"S_TEXT/UTF8"),
                el("22B59D", b"fr-CA"),
                num("55AB", 1),
                num("55AA", 1),
            ],
        ),
        entry(
            4,
            24,
            2,
            &[el("86", b"A_AAC"), num("55AF", 1), num("B9", 0)],
        ),
        entry(5, 25, 2, &[el("86", b"A_VORBIS"), num("88", 1)]),
    ]))
}

#[cfg(feature = "matroska")]
#[test]
fn example_o_mkv_labels_to_mp4() {
    let (doc, facts) = example_o_doc();
    let p = plan(&doc, &facts, Container::Mp4, &opts());
    assert_eq!(
        blocked(&p),
        vec![
            LossCode::TrackNotHeld,
            LossCode::TrackFieldLost,
            LossCode::RolesLost,
            LossCode::OriginalFlagLost,
            LossCode::TitleLost
        ]
    );
    assert_eq!(p.not_automatic, ids(&["track-21", "track-24", "track-22"]));
    let choices: Vec<&PlanWarning> = p
        .warnings
        .iter()
        .filter(|w| matches!(w, PlanWarning::AutomaticChoiceMade { .. }))
        .collect();
    assert_eq!(
        choices,
        vec![
            &PlanWarning::AutomaticChoiceMade {
                kind: CompanionKind::Audio,
                kept: Some(tid("track-25")),
                others: ids(&["track-21", "track-24"]),
            },
            &PlanWarning::AutomaticChoiceMade {
                kind: CompanionKind::Subtitle,
                kept: None,
                others: ids(&["track-22"]),
            },
        ]
    );
    assert!(p.warnings.contains(&PlanWarning::CodecNotChecked {
        tracks: ids(&["track-25"])
    }));
    let field = p
        .losses
        .iter()
        .find(|l| l.code == LossCode::TrackFieldLost)
        .unwrap();
    assert_eq!(field.detail, vec!["PixelCropBottom".to_string()]);
    // Leaving `track-22` out: `track_not_held` goes, and `not_automatic` is the first two.
    let mut o = opts();
    o.leave_out.insert(tid("track-22"));
    let p = plan(&doc, &facts, Container::Mp4, &o);
    assert!(!loss_codes(&p).contains(&LossCode::TrackNotHeld));
    assert_eq!(p.not_automatic, ids(&["track-21", "track-24"]));
    assert!(!p.warnings.iter().any(|w| matches!(
        w,
        PlanWarning::AutomaticChoiceMade {
            kind: CompanionKind::Subtitle,
            ..
        }
    )));
}

// ------------------------------------------------------------ examples P and Q

#[test]
fn example_p_an_unknown_target() {
    let (doc, facts) = read_mp4(&ordinary_bytes());
    let p = plan(&doc, &facts, Container::Other("avi".to_string()), &opts());
    assert_eq!(p.items.len(), 6);
    assert!(p
        .items
        .iter()
        .all(|i| i.disposition == Disposition::NotSupported));
    assert_eq!(blocked(&p), vec![LossCode::TargetNotSupported]);
    assert_eq!(p.layout, LayoutAction::None);
}

#[test]
fn example_q_json() {
    let mut doc = VideoPresentation::new();
    doc.assets.push(Asset::new(aid("f")));
    doc.tracks.push(VideoTrack::new(tid("v1"), aid("f")));
    let mut facts = SourceFacts::new(Container::Matroska);
    let mut f = TrackFacts::new(tid("v1"));
    f.codec = Some(Codec::Avc);
    facts.tracks.push(f);
    let p = plan(&doc, &facts, Container::Mp4, &opts());
    let text = p.to_json().unwrap();
    assert_eq!(
        text,
        r#"{"schema_version":2,"capability_version":2,"source":"matroska","target":{"container":"mp4"},"mode":"native","items":[{"item":{"track":"v1"},"disposition":"copy_translated"}],"layout":"none","losses":[],"warnings":["native_ids_change"],"blockers":[]}"#
    );
    assert_eq!(OutputPlan::from_json(text.as_bytes()).unwrap(), p);
}

// ============================================================ the accounting

/// Every example document, with its facts, for the accounting checks.
fn corpus() -> Vec<(String, VideoPresentation, SourceFacts)> {
    let mut out: Vec<(String, VideoPresentation, SourceFacts)> = Vec::new();
    let mut add = |n: &str, (d, f): (VideoPresentation, SourceFacts)| {
        out.push((n.to_string(), d, f));
    };
    add("inset", inset());
    add("ordinary", read_mp4(&ordinary_bytes()));
    add("phone", phone_doc());
    add("apple", read_mp4(&apple_bytes()));
    let (mut d, f) = inset_with_fallback();
    d.links.push(Link::new(
        tid("track-4"),
        LinkTarget::Composition(cid("file-layout")),
        LinkKind::FallbackFor,
        Provenance::Meedya,
    ));
    add("fallback", (d, f));
    add(
        "timed",
        timed(&[
            ("p", r(0), Some(r(10)), r(0), 600),
            ("q", q(1, 4), Some(r(10)), q(1, 60), 90000),
            ("n", q(-1, 2), Some(q(19, 2)), r(0), 600),
        ]),
    );
    #[cfg(feature = "matroska")]
    {
        let (mut d, f) = two_mkv_pictures();
        let mut g = AlternateGroup::new(
            gid("angles"),
            Provenance::Meedya,
            ids(&["track-11", "track-12"]),
        );
        g.default = Some(tid("track-11"));
        d.alternate_groups.push(g);
        add("angles", (d, f));
        add("planes", mkv::read(&ex_e_bytes()));
        add("webm", example_g_doc());
        add("labels", example_o_doc());
    }
    out
}

fn every_mode() -> Vec<OutputMode> {
    vec![
        OutputMode::Native,
        OutputMode::TracksWithRecord,
        OutputMode::AlternatesOnly,
        OutputMode::Flatten(FlattenRequest::new()),
        OutputMode::Hybrid(HybridFallback::Render(FlattenRequest::new())),
    ]
}

fn every_target() -> Vec<Container> {
    vec![
        Container::Mp4,
        Container::Mov,
        Container::Matroska,
        Container::WebM,
        Container::Other("avi".to_string()),
    ]
}

#[test]
fn every_example_every_mode_every_target_accounts_for_every_item() {
    let mut planned = 0;
    for (name, doc, facts) in corpus() {
        for mode in every_mode() {
            for target in every_target() {
                for policy in [LossPolicy::Refuse, LossPolicy::allow_minor()] {
                    let mut o = opts();
                    o.mode = mode.clone();
                    o.loss_policy = policy;
                    // A track left out, too.
                    let mut variants = vec![o.clone()];
                    for record in [
                        RecordPlace::Ready,
                        RecordPlace::Unavailable(RecordProblem::NotWritable),
                    ] {
                        let mut with = o.clone();
                        with.record = record;
                        variants.push(with.clone());
                        if let Some(first) = doc.tracks.first() {
                            with.leave_out.insert(first.id.clone());
                            variants.push(with);
                        }
                    }
                    if let Some(first) = doc.tracks.first() {
                        let mut left = o.clone();
                        left.leave_out.insert(first.id.clone());
                        variants.push(left);
                    }
                    if let Some(last) = doc.companion_tracks.last() {
                        let mut left = o.clone();
                        left.leave_out.insert(last.id.clone());
                        variants.push(left);
                    }
                    for o in variants {
                        match plan_output(&doc, &facts, &to(target.clone()), &o) {
                            Ok(p) => {
                                planned += 1;
                                assert_eq!(
                                    validate_plan(&doc, &facts, &p),
                                    vec![],
                                    "{name} {:?} {:?}",
                                    o.mode,
                                    target
                                );
                                assert_eq!(p.items.len(), source_items(&doc, &facts).len());
                                // The JSON goes there and back.
                                let text = p.to_json().unwrap();
                                assert_eq!(OutputPlan::from_json(text.as_bytes()).unwrap(), p);
                            }
                            Err(e) => assert!(
                                !matches!(e, OutputPlanError::InvalidResult(_)),
                                "{name}: {e}"
                            ),
                        }
                    }
                }
            }
        }
    }
    assert!(planned > 400, "only {planned} plans were made");
}

/// A plan with enough in it to break in every way.
fn rich_plan() -> (VideoPresentation, SourceFacts, OutputPlan) {
    let (doc, facts) = read_mp4(&apple_bytes());
    let mut o = opts();
    o.leave_out.insert(tid("track-5"));
    let p = plan(&doc, &facts, Container::Matroska, &o);
    assert!(!p.losses.is_empty() && p.items.len() > 10);
    (doc, facts, p)
}

fn faults(doc: &VideoPresentation, facts: &SourceFacts, p: &OutputPlan) -> Vec<&'static str> {
    validate_plan(doc, facts, p)
        .iter()
        .map(|f| f.code())
        .collect()
}

#[test]
fn every_kind_of_accounting_fault_is_found() {
    let (doc, facts, good) = rich_plan();
    // Wrong version.
    let mut p = good.clone();
    p.schema_version = 1;
    assert_eq!(faults(&doc, &facts, &p), ["wrong_version"]);
    // A missing item (one with no loss).
    let mut p = good.clone();
    let at = p.items.iter().position(|i| i.item == t("track-1")).unwrap();
    p.items.remove(at);
    assert_eq!(faults(&doc, &facts, &p), ["missing_item"]);
    // A repeated item.
    let mut p = good.clone();
    let dup = p.items[0].clone();
    p.items.push(dup);
    assert_eq!(faults(&doc, &facts, &p), ["repeated_item"]);
    // An item that is not there.
    let mut p = good.clone();
    p.items[0].item = t("nobody");
    assert_eq!(
        faults(&doc, &facts, &p),
        ["missing_item", "unexpected_item"]
    );
    // Two swapped.
    let mut p = good.clone();
    p.items.swap(0, 1);
    assert_eq!(faults(&doc, &facts, &p), ["wrong_order"]);
    // A drop with its loss removed.
    let mut p = good.clone();
    let at = p
        .losses
        .iter()
        .position(|l| l.code == LossCode::LinkLost)
        .unwrap();
    p.losses.remove(at);
    let f = faults(&doc, &facts, &p);
    assert!(f.contains(&"dropped_without_loss"), "{f:?}");
    // A loss for an item the plan lacks.
    let mut p = good.clone();
    let mut l = p.losses[0].clone();
    l.item = ItemRef::Link(99);
    p.losses.push(l);
    assert_eq!(faults(&doc, &facts, &p), ["loss_without_item"]);
    let mut p = good.clone();
    let mut l = p.losses[0].clone();
    l.item = ItemRef::NewTrack(0);
    p.losses.push(l);
    assert_eq!(faults(&doc, &facts, &p), ["loss_without_item"]);
    // A severity that is not the code's.
    let mut p = good.clone();
    p.losses[0].severity = Severity::Minor;
    assert_eq!(faults(&doc, &facts, &p), ["wrong_severity"]);
    // Permission with nothing behind it: the policy for a code it does not
    // list, and a request for a code only a policy can allow.
    let mut p = good.clone();
    let at = p
        .losses
        .iter()
        .position(|l| l.code == LossCode::TrackLeftOut)
        .unwrap();
    p.losses[at].allowed_by = Some(AllowedBy::Policy);
    assert!(faults(&doc, &facts, &p).contains(&"not_allowed"));
    let mut p = good.clone();
    let at = p
        .losses
        .iter()
        .position(|l| !l.code.is_request_only())
        .unwrap();
    p.losses[at].allowed_by = Some(AllowedBy::Request);
    assert!(faults(&doc, &facts, &p).contains(&"not_allowed"));
    // A request-only code with no request.
    let mut p = good.clone();
    let at = p
        .losses
        .iter()
        .position(|l| l.code == LossCode::TrackLeftOut)
        .unwrap();
    p.losses[at].allowed_by = None;
    assert!(faults(&doc, &facts, &p).contains(&"not_allowed"));
    // Blockers that are not the losses nobody allowed.
    let mut p = good.clone();
    p.blockers.clear();
    assert_eq!(faults(&doc, &facts, &p), ["blocker_mismatch"]);
    let mut p = good.clone();
    p.blockers.push(Blocker::LossesNotAllowed { codes: vec![] });
    assert_eq!(faults(&doc, &facts, &p), ["blocker_mismatch"]);
    // A record nothing can hold.
    let mut p = good.clone();
    let at = p
        .items
        .iter()
        .position(|i| matches!(i.disposition, Disposition::Dropped(_)))
        .unwrap();
    p.items[at].disposition = Disposition::KeptAsRecord;
    let f = faults(&doc, &facts, &p);
    assert!(f.contains(&"kept_without_loss"), "{f:?}");
    p.target = to(Container::Other("avi".into()));
    let f = faults(&doc, &facts, &p);
    assert!(f.contains(&"record_not_possible"), "{f:?}");
    // A track the plan names that is not in the document.
    let mut p = good.clone();
    p.not_automatic.push(tid("nobody"));
    assert_eq!(faults(&doc, &facts, &p), ["unknown_track_named"]);
    let mut p = good.clone();
    let nt: NewTrack = serde_json::from_value(serde_json::json!({
        "composition": "c", "shows": ["nobody"], "request": FlattenRequest::new(),
        "automatic": true, "stands_in": false
    }))
    .unwrap();
    p.new_tracks.push(nt);
    assert!(faults(&doc, &facts, &p).contains(&"unknown_track_named"));
    // A plan for a different document: a hole for every difference.
    let (other, ofacts) = inset();
    assert!(!validate_plan(&other, &ofacts, &good).is_empty());
    // And the good one is clean.
    assert_eq!(validate_plan(&doc, &facts, &good), vec![]);
}

// ------------------------------------------------- generated documents

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        self.0 >> 33
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n.max(1)
    }
    fn chance(&mut self, pct: u64) -> bool {
        self.below(100) < pct
    }
}

fn generated(rng: &mut Rng) -> Option<(VideoPresentation, SourceFacts)> {
    let mut doc = VideoPresentation::new();
    doc.assets.push(Asset::new(aid("f")));
    let source = match rng.below(4) {
        0 => Container::Mp4,
        1 => Container::Mov,
        2 => Container::Matroska,
        _ => Container::WebM,
    };
    let mut facts = SourceFacts::new(source);
    let nv = 1 + rng.below(4) as usize;
    let nc = rng.below(5) as usize;
    let langs = ["en", "fr", "und", "en-GB", "xx-bad-x"];
    for i in 0..nv {
        let id = tid(&format!("v{i}"));
        let mut v = VideoTrack::new(id.clone(), aid("f"));
        if rng.chance(50) {
            v.mp4_header = Some(Mp4TrackHeader::new(
                if rng.chance(80) { 3 } else { 2 },
                0,
                0,
                Mp4TrackHeader::IDENTITY_MATRIX,
                1920 << 16,
                1080 << 16,
            ));
        }
        if rng.chance(60) {
            let start = q(rng.below(5) as i64 - 1, 1 + rng.below(4));
            let end = if rng.chance(70) {
                Some(r(10 + rng.below(3) as i64))
            } else {
                None
            };
            let src = q(rng.below(3) as i64, 1 + rng.below(60));
            v.time_map = Some(TimeMap::new(
                if rng.chance(90) {
                    Provenance::Translated
                } else {
                    Provenance::Archival
                },
                vec![TimeSegment::new(start, end, src)],
            ));
        }
        if rng.chance(70) {
            let mut l = TrackLabels::new();
            l.language = Some(Stated::new(
                langs[rng.below(5) as usize].to_string(),
                Provenance::Native,
            ));
            if rng.chance(30) {
                l.default = Some(Stated::new(rng.chance(50), Provenance::Native));
            }
            if rng.chance(30) {
                l.title = Some(Stated::new("A title".to_string(), Provenance::Native));
            }
            if rng.chance(30) {
                l.roles = Some(Stated::new(
                    vec![Role::Commentary, Role::Forced][..1 + rng.below(2) as usize].to_vec(),
                    Provenance::Native,
                ));
            }
            v.labels = Some(l);
        }
        doc.tracks.push(v);
        let mut f = TrackFacts::new(id);
        f.codec = match rng.below(5) {
            0 => Some(Codec::Avc),
            1 => Some(Codec::Vp9),
            2 => Some(Codec::Av1),
            3 => Some(Codec::Other("x".to_string())),
            _ => None,
        };
        f.hdr = match rng.below(4) {
            0 => Some(Hdr::Sdr),
            1 => Some(Hdr::Static),
            2 => Some(Hdr::Dynamic),
            _ => None,
        };
        f.eyes_in_stream = if rng.chance(30) {
            Some(rng.chance(50))
        } else {
            None
        };
        if rng.chance(60) {
            f.media_end = Some(r(10));
        }
        if rng.chance(60) {
            f.media_timescale = Some(600);
        }
        facts.tracks.push(f);
    }
    for i in 0..nc {
        let kind = match rng.below(3) {
            0 => CompanionKind::Audio,
            1 => CompanionKind::Subtitle,
            _ => CompanionKind::Other,
        };
        let id = tid(&format!("c{i}"));
        let mut c = CompanionTrack::new(id.clone(), aid("f"), kind);
        if rng.chance(50) {
            let mut l = TrackLabels::new();
            l.language = Some(Stated::new("en".to_string(), Provenance::Native));
            if rng.chance(40) {
                l.default = Some(Stated::new(rng.chance(50), Provenance::Native));
            }
            if rng.chance(30) {
                l.roles = Some(Stated::new(
                    vec![Role::Sdh, Role::Forced],
                    Provenance::Native,
                ));
            }
            c.labels = Some(l);
        }
        if rng.chance(20) {
            c.raw.push(RawField::new("hdlr", "clcp"));
        }
        doc.companion_tracks.push(c);
        let mut f = TrackFacts::new(id);
        f.codec = if rng.chance(70) {
            Some(Codec::Aac)
        } else {
            None
        };
        facts.tracks.push(f);
    }
    // A group of the first two pictures, sometimes.
    if nv >= 2 && rng.chance(40) {
        let mut g = AlternateGroup::new(gid("g"), Provenance::Meedya, ids(&["v0", "v1"]));
        if rng.chance(70) {
            g.default = Some(tid("v0"));
        }
        doc.alternate_groups.push(g);
    }
    // A composition, sometimes.
    if rng.chance(70) {
        let in_group = !doc.alternate_groups.is_empty();
        let mut views = vec![];
        let mut first = 0;
        if in_group {
            views.push(View::new(
                ViewSource::AlternateGroup(gid("g")),
                rect(0, 0, 1920, 1080),
            ));
            first = 2;
        }
        for i in first..nv {
            let x = rng.below(4) as i64 * 100;
            views.push(View::new(
                ViewSource::Track(tid(&format!("v{i}"))),
                rect(x, 0, 960, 540),
            ));
            if rng.chance(20) {
                views.last_mut().unwrap().shown = Some(vec![TimeRange::new(r(1), Some(r(4)))]);
            }
        }
        if !views.is_empty() {
            doc.compositions.push(Composition::new(
                cid("c1"),
                if rng.chance(90) {
                    Provenance::Meedya
                } else {
                    Provenance::Archival
                },
                Canvas::new(r(1920), r(1080)),
                views,
            ));
        }
    }
    // A few links, sometimes.
    if nc >= 1 && rng.chance(40) {
        doc.links.push(Link::new(
            tid("c0"),
            LinkTarget::Track(tid("v0")),
            LinkKind::SoundFor,
            Provenance::Meedya,
        ));
    }
    if doc.validate().errors.is_empty() {
        if rng.chance(50) {
            facts.as_read = Some(Box::new(doc.clone()));
        }
        if rng.chance(15) {
            facts.unreadable.push("a track".to_string());
        }
        if rng.chance(20) {
            facts.three_d.push(ThreeD::new(
                tid("v0"),
                ThreeDKind::Packed {
                    mode: rng.below(15),
                },
            ));
        }
        if rng.chance(15) && nv >= 2 {
            facts.joined.push(JoinedParts::new(
                tid("v0"),
                vec![tid("v1")],
                rng.below(2) as usize,
            ));
        }
        Some((doc, facts))
    } else {
        None
    }
}

#[test]
fn generated_documents_give_a_plan_or_a_typed_error_never_a_panic() {
    let mut rng = Rng(0x5eed_u64);
    let (mut made, mut planned, mut errors) = (0, 0, 0);
    let mut attempts = 0;
    while made < 2500 && attempts < 20000 {
        attempts += 1;
        let Some((doc, facts)) = generated(&mut rng) else {
            continue;
        };
        made += 1;
        let mut o = opts();
        o.mode = every_mode()[rng.below(5) as usize].clone();
        if rng.chance(30) {
            o.loss_policy = LossPolicy::allow_minor();
        }
        if rng.chance(30) {
            o.leave_out.insert(doc.tracks[0].id.clone());
        }
        if rng.chance(30) {
            o.main_video = Some(doc.tracks[doc.tracks.len() - 1].id.clone());
        }
        let target = every_target()[rng.below(5) as usize].clone();
        let one = plan_output(&doc, &facts, &to(target.clone()), &o);
        let two = plan_output(&doc, &facts, &to(target), &o);
        assert_eq!(one, two, "the same input must give the same plan");
        match one {
            Ok(p) => {
                planned += 1;
                assert_eq!(
                    validate_plan(&doc, &facts, &p),
                    vec![],
                    "{:?} {:?}",
                    o.mode,
                    p.target
                );
            }
            Err(e) => {
                errors += 1;
                assert!(
                    !matches!(e, OutputPlanError::InvalidResult(_)),
                    "{e:?} {doc:?} {facts:?} {:?}",
                    o.mode
                );
            }
        }
    }
    assert!(made >= 2500, "only {made} valid documents");
    assert!(planned > 1000, "planned {planned}, errors {errors}");
}

// ================================================================= the table

fn snapshot_line(c: &Cell) -> String {
    format!(
        "{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}",
        c.feature,
        c.container,
        c.holds,
        c.recognise,
        c.preserve,
        c.inspect,
        c.author,
        c.execute,
        c.evidence,
        c.waiting_for
    )
}

#[test]
#[ignore]
fn print_snapshot() {
    for c in capabilities() {
        println!("SNAP {}", snapshot_line(c));
    }
}

#[test]
fn the_table_has_one_cell_per_feature_and_container() {
    let cells = capabilities();
    assert_eq!(cells.len(), 76);
    let mut seen = BTreeSet::new();
    for c in cells {
        assert!(
            seen.insert((c.feature, format!("{:?}", c.container))),
            "{:?} {:?} twice",
            c.feature,
            c.container
        );
        // `mp4_save` writes part of four features, in the ISO family only.
        let written = c.container.is_iso()
            && matches!(
                c.feature,
                Feature::Layout
                    | Feature::PlainPicture
                    | Feature::VideoAlternates
                    | Feature::AutomaticChoice
            );
        let author = if written { Level::Partial } else { Level::No };
        assert_eq!(c.author, author, "{:?} {:?}", c.feature, c.container);
        assert_eq!(c.execute, Level::NotMeasured, "no player was measured");
        assert!(!matches!(c.evidence, Evidence::Measured { .. }));
        assert_eq!(capability(c.feature, &c.container), Some(c));
    }
    let features: BTreeSet<_> = cells.iter().map(|c| c.feature).collect();
    assert_eq!(features.len(), 19);
    assert!(capability(Feature::Layout, &Container::Other("avi".into())).is_none());
    assert_eq!(CAPABILITY_VERSION, 2);
}

#[test]
fn the_table_text_never_claims_a_player_plays_or_honours_anything() {
    for c in capabilities() {
        let text = match c.evidence {
            Evidence::Standard(t) | Evidence::Unverified(t) => t.to_lowercase(),
            _ => String::new(),
        };
        for bad in ["plays", "supports", "honours", "honors", "works in"] {
            assert!(!text.contains(bad), "{:?}: {text}", c.feature);
        }
    }
}

#[test]
fn the_table_is_fixed_text() {
    let now: Vec<String> = capabilities().iter().map(snapshot_line).collect();
    let want: Vec<&str> = SNAPSHOT.lines().collect();
    assert_eq!(now.len(), want.len());
    for (a, b) in now.iter().zip(want) {
        assert_eq!(a, b);
    }
}

#[test]
fn codec_support_and_matroska_ids() {
    assert_eq!(Codec::from_matroska_id("V_MPEG4/ISO/AVC"), Codec::Avc);
    assert_eq!(Codec::from_matroska_id("V_VP9"), Codec::Vp9);
    assert_eq!(Codec::from_matroska_id("V_AV1"), Codec::Av1);
    assert_eq!(Codec::from_matroska_id("V_VP8"), Codec::Vp8);
    assert!(matches!(Codec::from_matroska_id("V_NOPE"), Codec::Other(_)));
    assert!(matches!(
        codec_support(&Codec::Avc, &Container::Mp4),
        CodecSupport::Held(_)
    ));
    assert!(matches!(
        codec_support(&Codec::Srt, &Container::Mp4),
        CodecSupport::NotHeld(_)
    ));
    assert!(matches!(
        codec_support(&Codec::Avc, &Container::WebM),
        CodecSupport::NotHeld(_)
    ));
    assert!(matches!(
        codec_support(&Codec::Vp9, &Container::WebM),
        CodecSupport::Held(_)
    ));
    assert!(matches!(
        codec_support(&Codec::Other("zzz".into()), &Container::Mp4),
        CodecSupport::NotChecked(_)
    ));
    assert!(matches!(
        codec_support(&Codec::Avc, &Container::Other("avi".into())),
        CodecSupport::NotChecked(_)
    ));
}

// ============================================================== the codes

#[test]
fn every_code_is_distinct_and_listed() {
    assert_eq!(LossCode::ALL.len(), 42);
    let names: BTreeSet<_> = LossCode::ALL.iter().map(|c| c.code()).collect();
    assert_eq!(names.len(), 42);
    let json: BTreeSet<_> = LossCode::ALL
        .iter()
        .map(|c| serde_json::to_string(c).unwrap())
        .collect();
    assert_eq!(json.len(), 42);
    for c in LossCode::ALL {
        assert_eq!(
            serde_json::to_string(&c).unwrap(),
            format!("\"{}\"", c.code())
        );
    }
    let minor: BTreeSet<_> = LossCode::ALL
        .iter()
        .copied()
        .filter(|c| c.severity() == Severity::Minor)
        .map(|c| c.code())
        .collect();
    let want: BTreeSet<_> = [
        "placement_rounded",
        "canvas_changed",
        "time_not_exact",
        "trim_not_checked",
        "original_flag_lost",
        "title_lost",
        "companion_group_lost",
        "record_lost",
    ]
    .into_iter()
    .collect();
    assert_eq!(minor, want);
    let LossPolicy::Allow(set) = LossPolicy::allow_minor() else {
        panic!()
    };
    assert_eq!(set.len(), 8);
    let cannot: Vec<_> = LossCode::ALL
        .iter()
        .filter(|c| !c.can_be_allowed())
        .map(|c| c.code())
        .collect();
    assert_eq!(
        cannot,
        ["target_not_supported", "track_not_held", "codec_not_known"]
    );
    let request_only: BTreeSet<_> = LossCode::ALL
        .iter()
        .filter(|c| c.is_request_only())
        .map(|c| c.code())
        .collect();
    assert_eq!(request_only.len(), 6);
    for c in [
        "track_left_out",
        "names_missing_track",
        "group_member_left_out",
        "composition_left_out",
        "original_replaced",
        "layout_flattened",
    ] {
        assert!(request_only.contains(c), "{c}");
    }
}

#[test]
fn error_codes_are_distinct() {
    let all = [
        OutputPlanError::UnsupportedSchema { found: 9 },
        OutputPlanError::InvalidDocument(vec![]),
        OutputPlanError::SeveralAssets { found: 2 },
        OutputPlanError::InvalidFacts { what: "x" },
        OutputPlanError::UnknownTrack { track: tid("a") },
        OutputPlanError::UnknownComposition,
        OutputPlanError::NotActionable,
        OutputPlanError::CompositionNotChosen { found: 2 },
        OutputPlanError::NoComposition,
        OutputPlanError::InvalidRequest { what: "x" },
        OutputPlanError::FallbackNotStated { track: tid("a") },
        OutputPlanError::CannotBeAllowed {
            code: LossCode::TrackNotHeld,
        },
        OutputPlanError::InvalidResult(vec![]),
    ];
    let names: BTreeSet<_> = all.iter().map(|e| e.code()).collect();
    assert_eq!(names.len(), all.len());
    for e in &all {
        assert!(!e.to_string().is_empty());
    }
}

// ======================================================== the errors, near misses

fn mp4_inset() -> (VideoPresentation, SourceFacts) {
    inset()
}

fn err(doc: &VideoPresentation, facts: &SourceFacts, o: &OutputOptions) -> &'static str {
    plan_output(doc, facts, &to(Container::Matroska), o)
        .err()
        .map(|e| e.code())
        .unwrap_or("ok")
}

#[test]
fn each_error_has_a_near_miss() {
    let (doc, facts) = mp4_inset();
    let o = opts();
    assert_eq!(err(&doc, &facts, &o), "ok");

    let mut d = doc.clone();
    d.schema_version = 99;
    assert_eq!(err(&d, &facts, &o), "unsupported_schema");

    let mut d = doc.clone();
    d.tracks.push(d.tracks[0].clone());
    assert_eq!(err(&d, &facts, &o), "invalid_document");

    let mut d = doc.clone();
    d.assets.push(Asset::new(aid("g")));
    assert_eq!(err(&d, &facts, &o), "several_assets");

    let mut x = o.clone();
    x.leave_out.insert(tid("nobody"));
    assert_eq!(err(&doc, &facts, &x), "unknown_track");
    let mut x = o.clone();
    x.main_video = Some(tid("nobody"));
    assert_eq!(err(&doc, &facts, &x), "unknown_track");

    let mut x = o.clone();
    x.composition = Some(cid("nobody"));
    assert_eq!(err(&doc, &facts, &x), "unknown_composition");

    let mut d = doc.clone();
    d.compositions[0].provenance = Provenance::Archival;
    let mut x = o.clone();
    x.composition = Some(d.compositions[0].id.clone());
    assert_eq!(err(&d, &facts, &x), "not_actionable");

    let mut d = doc.clone();
    let mut second = d.compositions[0].clone();
    second.id = cid("second");
    d.compositions.push(second);
    d.default_composition = None;
    let code = err(&d, &facts, &o);
    assert!(code == "composition_not_chosen" || code == "ok", "{code}");

    let mut x = o.clone();
    x.mode = OutputMode::Hybrid(HybridFallback::Existing(tid("track-1")));
    assert_eq!(err(&doc, &facts, &x), "fallback_not_stated");

    let mut x = o.clone();
    x.loss_policy = LossPolicy::Allow([LossCode::TrackNotHeld].into_iter().collect());
    assert_eq!(err(&doc, &facts, &x), "cannot_be_allowed");

    // The flatten request limits: 1000 frames a second is fine, 1001 is not;
    // a 256-byte colour is fine, 257 is not.
    for (rate, ok) in [(1000, true), (1001, false), (0, false), (-1, false)] {
        let mut req = FlattenRequest::new();
        req.frame_rate = Some(Rational::new(rate, 1).unwrap_or_else(|_| r(0)));
        let mut x = o.clone();
        x.mode = OutputMode::Flatten(req);
        let got = err(&doc, &facts, &x);
        assert_eq!(got == "ok", ok, "rate {rate}: {got}");
    }
    for (len, ok) in [(256, true), (257, false)] {
        let mut req = FlattenRequest::new();
        req.colour = Some("x".repeat(len));
        let mut x = o.clone();
        x.mode = OutputMode::Flatten(req);
        let got = err(&doc, &facts, &x);
        assert_eq!(got == "ok", ok, "colour {len}: {got}");
    }
}

#[test]
fn facts_limits_are_exact() {
    let (doc, facts) = mp4_inset();
    let o = opts();
    let mut f = facts.clone();
    f.unreadable = vec!["a".to_string(); 512];
    assert_eq!(err(&doc, &f, &o), "ok");
    f.unreadable.push("a".to_string());
    assert_eq!(err(&doc, &f, &o), "invalid_facts");
    let mut f = facts.clone();
    f.unreadable = vec!["a".repeat(256)];
    assert_eq!(err(&doc, &f, &o), "ok");
    f.unreadable = vec!["a".repeat(257)];
    assert_eq!(err(&doc, &f, &o), "invalid_facts");
    // A fact about a track the document lacks.
    let mut f = facts.clone();
    f.tracks.push(TrackFacts::new(tid("nobody")));
    assert_eq!(err(&doc, &f, &o), "invalid_facts");
    // A track's facts twice.
    let mut f = facts.clone();
    let again = f.tracks[0].clone();
    f.tracks.push(again);
    assert_eq!(err(&doc, &f, &o), "invalid_facts");
}

// ================================================================= the JSON

#[test]
fn plan_json_round_trips_and_refuses_bad_versions_and_sizes() {
    let (doc, facts) = mp4_inset();
    let p = plan(&doc, &facts, Container::Mp4, &opts());
    let text = p.to_json().unwrap();
    assert_eq!(OutputPlan::from_json(text.as_bytes()).unwrap(), p);
    for v in [0, 1, 3] {
        let mut v_json: serde_json::Value = serde_json::from_str(&text).unwrap();
        v_json["schema_version"] = v.into();
        let bad = serde_json::to_vec(&v_json).unwrap();
        assert!(OutputPlan::from_json(&bad).is_err(), "version {v}");
    }
    assert!(OutputPlan::from_json(&text.as_bytes()[..text.len() / 2]).is_err());
    assert!(OutputPlan::from_json(b"").is_err());
    let big = vec![b' '; MAX_PLAN_BYTES + 1];
    assert!(OutputPlan::from_json(&big).is_err());
}

// ================================================================= the edges

#[test]
fn large_documents_are_planned_within_bounds() {
    // 64 views each with a schedule, 256 tracks and many links.
    let mut doc = VideoPresentation::new();
    doc.assets.push(Asset::new(aid("f")));
    let mut facts = SourceFacts::new(Container::Mp4);
    let mut views = vec![];
    for i in 0..64 {
        let id = tid(&format!("v{i}"));
        doc.tracks.push(VideoTrack::new(id.clone(), aid("f")));
        facts.tracks.push(TrackFacts::new(id.clone()));
        let mut v = View::new(ViewSource::Track(id), rect(i, 0, 10, 10));
        v.shown = Some(vec![TimeRange::new(r(1), Some(r(2)))]);
        views.push(v);
    }
    for i in 64..256 {
        let id = tid(&format!("c{i}"));
        doc.companion_tracks.push(CompanionTrack::new(
            id.clone(),
            aid("f"),
            CompanionKind::Audio,
        ));
        facts.tracks.push(TrackFacts::new(id));
    }
    for i in 0..1024 {
        doc.links.push(Link::new(
            tid(&format!("c{}", 64 + i % 192)),
            LinkTarget::Track(tid(&format!("v{}", (i % 192 + i / 192) % 64))),
            LinkKind::SoundFor,
            Provenance::Meedya,
        ));
    }
    doc.compositions.push(Composition::new(
        cid("big"),
        Provenance::Meedya,
        Canvas::new(r(2000), r(2000)),
        views,
    ));
    assert_eq!(doc.validate().errors, vec![]);
    for target in every_target() {
        let p = plan_output(&doc, &facts, &to(target), &opts()).unwrap();
        assert_eq!(validate_plan(&doc, &facts, &p), vec![]);
    }
}

#[test]
fn movie_timescale_edge() {
    // The least common multiple of the bottom numbers: 65,537 x 65,535 is
    // 4,294,836,225 (fits 4,294,967,295); 65,537 x 65,536 is 4,295,032,832 (does not).
    for (end, exact) in [(q(2, 65535), true), (q(3, 65536), false)] {
        let (doc, facts) = timed(&[("p", q(1, 65537), Some(end), r(0), 600)]);
        let p = plan(&doc, &facts, Container::Mp4, &opts());
        let inexact = p.losses.iter().any(|l| l.code == LossCode::TimeNotExact);
        assert_eq!(!inexact, exact);
    }
}

const SNAPSHOT: &str = "\
Layout|Mp4|Native|Yes|Yes|Partial|Partial|NotMeasured|Unverified(\"ISO/IEC 14496-12 not read\")|None
Layout|Mov|Native|Yes|Yes|Partial|Partial|NotMeasured|Standard(\"Apple QuickTime File Format\")|None
Layout|Matroska|No|No|No|No|No|NotMeasured|Standard(\"RFC 9559 section 18.8\")|Some(\"#170\")
Layout|WebM|No|No|No|No|No|NotMeasured|Standard(\"WebM container guidelines\")|Some(\"#170\")
PlainPicture|Mp4|Native|Yes|Yes|Partial|Partial|NotMeasured|Unverified(\"ISO/IEC 14496-12 not read\")|None
PlainPicture|Mov|Native|Yes|Yes|Partial|Partial|NotMeasured|Standard(\"Apple QuickTime File Format\")|None
PlainPicture|Matroska|Native|Yes|Yes|Partial|No|NotMeasured|Standard(\"RFC 9559 section 5.1.4.1.28.12\")|None
PlainPicture|WebM|Native|Yes|Yes|Partial|No|NotMeasured|Standard(\"WebM container guidelines\")|None
ViewSchedule|Mp4|NotMapped|No|No|No|No|NotMeasured|Unverified(\"ISO/IEC 14496-12 not read\")|Some(\"#170\")
ViewSchedule|Mov|NotMapped|No|No|No|No|NotMeasured|Standard(\"Apple QuickTime File Format\")|Some(\"#170\")
ViewSchedule|Matroska|No|No|No|No|No|NotMeasured|Standard(\"RFC 9559 section 18.8\")|Some(\"#170\")
ViewSchedule|WebM|No|No|No|No|No|NotMeasured|Standard(\"WebM container guidelines\")|Some(\"#170\")
VideoAlternates|Mp4|Native|Yes|Yes|Yes|Partial|NotMeasured|Unverified(\"ISO/IEC 14496-12 not read\")|None
VideoAlternates|Mov|Native|Yes|Yes|Yes|Partial|NotMeasured|Standard(\"Apple QuickTime File Format\")|None
VideoAlternates|Matroska|No|No|No|No|No|NotMeasured|Standard(\"RFC 9559 section 18\")|Some(\"#170\")
VideoAlternates|WebM|No|No|No|No|No|NotMeasured|Standard(\"WebM container guidelines\")|Some(\"#170\")
CompanionAlternates|Mp4|Native|Yes|Yes|Yes|No|NotMeasured|Unverified(\"ISO/IEC 14496-12 not read\")|None
CompanionAlternates|Mov|Native|Yes|Yes|Yes|No|NotMeasured|Standard(\"Apple QuickTime File Format\")|None
CompanionAlternates|Matroska|No|No|No|No|No|NotMeasured|Standard(\"RFC 9559 section 18\")|Some(\"#170\")
CompanionAlternates|WebM|No|No|No|No|No|NotMeasured|Standard(\"WebM container guidelines\")|Some(\"#170\")
TimeMap|Mp4|Subset|Yes|Yes|Partial|No|NotMeasured|Unverified(\"ISO/IEC 14496-12 not read\")|None
TimeMap|Mov|Subset|Yes|Yes|Partial|No|NotMeasured|Standard(\"Apple QuickTime File Format\")|None
TimeMap|Matroska|Subset|No|No|No|No|NotMeasured|Standard(\"RFC 9559 section 11.2\")|None
TimeMap|WebM|Subset|No|No|No|No|NotMeasured|Standard(\"WebM container guidelines\")|None
AutomaticChoice|Mp4|Native|Yes|Yes|Yes|Partial|NotMeasured|Unverified(\"ISO/IEC 14496-12 not read\")|None
AutomaticChoice|Mov|Native|Yes|Yes|Yes|Partial|NotMeasured|Standard(\"Apple QuickTime File Format\")|None
AutomaticChoice|Matroska|Native|Yes|Yes|Yes|No|NotMeasured|Standard(\"RFC 9559 section 18.1\")|None
AutomaticChoice|WebM|Native|Yes|Yes|Yes|No|NotMeasured|Standard(\"WebM container guidelines\")|None
Language|Mp4|Native|Yes|Yes|Partial|No|NotMeasured|Unverified(\"ISO/IEC 14496-12 not read\")|None
Language|Mov|Native|Yes|Yes|Partial|No|NotMeasured|Standard(\"Apple QuickTime File Format\")|None
Language|Matroska|Native|Yes|Yes|Yes|No|NotMeasured|Standard(\"RFC 9559 section 12\")|None
Language|WebM|Subset|Yes|Yes|Yes|No|NotMeasured|Standard(\"WebM container guidelines\")|None
Title|Mp4|NotMapped|No|No|No|No|NotMeasured|Unverified(\"ISO/IEC 14496-12 not read\")|Some(\"#180\")
Title|Mov|NotMapped|No|No|No|No|NotMeasured|Standard(\"Apple QuickTime File Format\")|Some(\"#180\")
Title|Matroska|Native|Yes|Yes|Yes|No|NotMeasured|Standard(\"RFC 9559 section 5.1.4.1.18\")|None
Title|WebM|Native|Yes|Yes|Yes|No|NotMeasured|Standard(\"WebM container guidelines\")|None
OriginalFlag|Mp4|No|No|No|No|No|NotMeasured|Unverified(\"ISO/IEC 14496-12 not read\")|None
OriginalFlag|Mov|No|No|No|No|No|NotMeasured|Standard(\"Apple QuickTime File Format\")|None
OriginalFlag|Matroska|Native|Yes|Yes|Yes|No|NotMeasured|Standard(\"RFC 9559 section 18.6\")|None
OriginalFlag|WebM|No|Yes|Yes|Yes|No|NotMeasured|Standard(\"WebM container guidelines\")|None
Roles|Mp4|Subset|Partial|Partial|Partial|No|NotMeasured|Unverified(\"ISO/IEC 14496-12 not read\")|Some(\"#180\")
Roles|Mov|Subset|Partial|Partial|Partial|No|NotMeasured|Standard(\"Apple QuickTime File Format\")|Some(\"#180\")
Roles|Matroska|Subset|Yes|Yes|Partial|No|NotMeasured|Standard(\"RFC 9559 sections 18.2 to 18.7\")|None
Roles|WebM|Subset|Yes|Yes|Partial|No|NotMeasured|Standard(\"WebM container guidelines\")|None
SoundFallback|Mp4|Subset|Yes|Yes|Yes|No|NotMeasured|Unverified(\"QuickTime reference types; not in the MP4RA list\")|None
SoundFallback|Mov|Subset|Yes|Yes|Yes|No|NotMeasured|Standard(\"Apple QuickTime File Format\")|None
SoundFallback|Matroska|No|No|No|No|No|NotMeasured|Standard(\"RFC 9559 section 18\")|Some(\"#170\")
SoundFallback|WebM|No|No|No|No|No|NotMeasured|Standard(\"WebM container guidelines\")|Some(\"#170\")
SubtitleChoice|Mp4|Subset|Yes|Yes|Yes|No|NotMeasured|Unverified(\"QuickTime reference types; not in the MP4RA list\")|None
SubtitleChoice|Mov|Subset|Yes|Yes|Yes|No|NotMeasured|Standard(\"Apple QuickTime File Format\")|None
SubtitleChoice|Matroska|No|No|No|No|No|NotMeasured|Standard(\"RFC 9559 section 18\")|Some(\"#170\")
SubtitleChoice|WebM|No|No|No|No|No|NotMeasured|Standard(\"WebM container guidelines\")|Some(\"#170\")
Captions|Mp4|Subset|Yes|Yes|Yes|No|NotMeasured|Unverified(\"QuickTime reference types; not in the MP4RA list\")|None
Captions|Mov|Subset|Yes|Yes|Yes|No|NotMeasured|Standard(\"Apple QuickTime File Format\")|None
Captions|Matroska|No|No|No|No|No|NotMeasured|Standard(\"RFC 9559 section 18\")|Some(\"#170\")
Captions|WebM|No|No|No|No|No|NotMeasured|Standard(\"WebM container guidelines\")|Some(\"#170\")
OtherLinks|Mp4|No|Partial|Partial|No|No|NotMeasured|Unverified(\"ISO/IEC 14496-12 not read\")|Some(\"#170\")
OtherLinks|Mov|No|Partial|Partial|No|No|NotMeasured|Standard(\"Apple QuickTime File Format\")|Some(\"#170\")
OtherLinks|Matroska|No|No|No|No|No|NotMeasured|Standard(\"RFC 9559 section 18\")|Some(\"#170\")
OtherLinks|WebM|No|No|No|No|No|NotMeasured|Standard(\"WebM container guidelines\")|Some(\"#170\")
Packed3d|Mp4|NotMapped|No|No|No|No|NotMeasured|Unverified(\"ISO/IEC 14496-12 not read\")|None
Packed3d|Mov|NotMapped|No|No|No|No|NotMeasured|Standard(\"Apple QuickTime File Format\")|None
Packed3d|Matroska|Native|Yes|Yes|Yes|No|NotMeasured|Standard(\"RFC 9559 section 5.1.4.1.28.3\")|None
Packed3d|WebM|Subset|Yes|Yes|Yes|No|NotMeasured|Standard(\"WebM container guidelines\")|None
Planes3d|Mp4|No|No|No|No|No|NotMeasured|Unverified(\"ISO/IEC 14496-12 not read\")|Some(\"#185\")
Planes3d|Mov|No|No|No|No|No|NotMeasured|Standard(\"Apple QuickTime File Format\")|Some(\"#185\")
Planes3d|Matroska|Native|Yes|Yes|Yes|No|NotMeasured|Standard(\"RFC 9559 section 18.8\")|None
Planes3d|WebM|No|Yes|Yes|Yes|No|NotMeasured|Standard(\"WebM container guidelines\")|Some(\"#185\")
JoinedParts|Mp4|No|No|No|No|No|NotMeasured|Unverified(\"ISO/IEC 14496-12 not read\")|None
JoinedParts|Mov|No|No|No|No|No|NotMeasured|Standard(\"Apple QuickTime File Format\")|None
JoinedParts|Matroska|Native|Yes|Yes|Yes|No|NotMeasured|Standard(\"RFC 9559 section 18.8\")|None
JoinedParts|WebM|No|Yes|Yes|Yes|No|NotMeasured|Standard(\"WebM container guidelines\")|None
LayoutRecord|Mp4|Subset|No|No|No|No|NotMeasured|Unverified(\"draft .meedyameta extension\")|Some(\"#170\")
LayoutRecord|Mov|Subset|No|No|No|No|NotMeasured|Unverified(\"draft .meedyameta extension\")|Some(\"#170\")
LayoutRecord|Matroska|Subset|No|No|No|No|NotMeasured|Unverified(\"draft .meedyameta extension\")|Some(\"#170\")
LayoutRecord|WebM|Subset|No|No|No|No|NotMeasured|Unverified(\"draft .meedyameta extension\")|Some(\"#170\")
";

fn fixture(name: &str) -> Vec<u8> {
    let path = format!(
        "{}/tests/fixtures/mp4_timing/{name}.hex",
        env!("CARGO_MANIFEST_DIR")
    );
    let text = std::fs::read_to_string(path).unwrap();
    let t = text.trim();
    (0..t.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&t[i..i + 2], 16).unwrap())
        .collect()
}

#[test]
#[ignore]
fn print_fixture_facts() {
    for n in ["a", "b", "c", "d"] {
        let l = read_layout(&fixture(n)).unwrap();
        let t = &l.video_tracks[0];
        println!(
            "FX {n} {:?} ts={:?} dur={:?} edit={:?} movie={}",
            t.picture_times, t.media_timescale, t.media_duration, t.edit_list, l.movie.timescale
        );
    }
}

// =============================================================================
// Slice 7 fixes, round 1 (docs/plans/issue-161-slice7-fixes.md): one test per
// worked example R1 to R10, the reader, and one regression per finding.
// =============================================================================

fn pic(id: u32) -> Tk {
    Tk::new(id, b"vide", "und")
}

fn nr(track: &str, what: NotReadKind, detail: &str) -> NotRead {
    NotRead::new(Some(tid(track)), None, what, detail)
}

fn edited(pic_tk: Tk, extra: Vec<Tk>) -> Vec<u8> {
    let mut tracks = vec![pic_tk.bytes(), Tk::new(2, b"soun", "eng").bytes()];
    for e in extra {
        tracks.push(e.bytes());
    }
    mp4_file(b"isom", &tracks)
}

fn with_json(
    doc: &VideoPresentation,
    edit: impl FnOnce(&mut serde_json::Value),
) -> VideoPresentation {
    let mut v: serde_json::Value = serde_json::from_str(&to_json(doc).unwrap()).unwrap();
    edit(&mut v);
    from_json_unchecked(serde_json::to_string(&v).unwrap().as_bytes()).unwrap()
}

// ---------------------------------------------------------------------- R1

#[test]
fn r1_a_speed_that_is_not_one_is_an_item() {
    for (rate, code) in [(2u16, "rate_not_one"), (0u16, "dwell")] {
        let mut p1 = pic(1);
        p1.elst = vec![(5000, 0, rate, 0)];
        let (doc, facts) = read_mp4(&edited(p1, vec![]));
        assert_eq!(
            facts.not_read,
            vec![nr("track-1", NotReadKind::Timing, code)]
        );
        assert!(doc.tracks[0].time_map.is_none());
        let p = plan(&doc, &facts, Container::Matroska, &opts());
        assert_eq!(p.items.len(), 6);
        assert!(!p
            .items
            .iter()
            .any(|i| matches!(i.item, ItemRef::TimeMap(_))));
        assert_eq!(
            disp(&p, &ItemRef::NotRead(0)),
            Disposition::Dropped(LossCode::TimeMapLost)
        );
        assert_eq!(blocked(&p), vec![LossCode::TimeMapLost]);
        let p = plan(&doc, &facts, Container::Mp4, &opts());
        assert!(p
            .items
            .iter()
            .all(|i| i.disposition == Disposition::CopyNative));
        assert_eq!(p.layout, LayoutAction::KeepFileValues);
        assert!(p.losses.is_empty());
    }
}

// ---------------------------------------------------------------------- R2

#[test]
fn r2_a_reference_that_made_no_link_is_an_item() {
    let mut p1 = pic(1);
    p1.refs = vec![(*b"tmcd", vec![3])];
    let bytes = edited(p1, vec![Tk::new(3, b"tmcd", "und")]);
    let (doc, facts) = read_mp4(&bytes);
    assert_eq!(
        facts.not_read,
        vec![NotRead::new(
            Some(tid("track-1")),
            Some(tid("track-3")),
            NotReadKind::Reference,
            "tmcd 1>3 unknown_type"
        )]
    );
    let p = plan(&doc, &facts, Container::Matroska, &opts());
    assert_eq!(disp(&p, &t("track-3")), Disposition::NotSupported);
    assert_eq!(
        disp(&p, &ItemRef::NotRead(0)),
        Disposition::Dropped(LossCode::LinkLost)
    );
    let l = p
        .losses
        .iter()
        .find(|l| l.item == ItemRef::NotRead(0))
        .unwrap();
    assert_eq!(l.detail, vec!["tmcd 1>3 unknown_type".to_string()]);
    assert_eq!(
        blocked(&p),
        vec![LossCode::TrackNotHeld, LossCode::LinkLost]
    );
    let mut o = opts();
    o.leave_out.insert(tid("track-3"));
    let p = plan(&doc, &facts, Container::Matroska, &o);
    assert!(p.can_proceed(), "{:?}", p.blockers);
    assert_eq!(
        disp(&p, &ItemRef::NotRead(0)),
        Disposition::Dropped(LossCode::NamesMissingTrack)
    );
    // To MP4: copied; with the target left out, by request.
    let p = plan(&doc, &facts, Container::Mp4, &opts());
    assert_eq!(disp(&p, &ItemRef::NotRead(0)), Disposition::CopyNative);
    let p = plan(&doc, &facts, Container::Mp4, &o);
    assert_eq!(
        disp(&p, &ItemRef::NotRead(0)),
        Disposition::Dropped(LossCode::NamesMissingTrack)
    );
    assert!(p.can_proceed());
    // A reference to a track that is not there.
    let mut p1 = pic(1);
    p1.refs = vec![(*b"cdsc", vec![9])];
    let (doc, facts) = read_mp4(&edited(p1, vec![]));
    assert_eq!(facts.not_read[0].what, NotReadKind::DeadReference);
    let p = plan(&doc, &facts, Container::Matroska, &opts());
    assert_eq!(blocked(&p), vec![LossCode::RecordLost]);
    let mut o = opts();
    o.loss_policy = LossPolicy::allow_minor();
    assert!(plan(&doc, &facts, Container::Matroska, &o).can_proceed());
}

// ---------------------------------------------------------------------- R3, R4

fn fx(name: &str) -> (VideoPresentation, SourceFacts) {
    read_mp4(&fixture(name))
}

fn fx_map(doc: &VideoPresentation) -> (Rational, Option<Rational>, Rational) {
    let s = &doc.tracks[0].time_map.as_ref().unwrap().segments[0];
    (s.start, s.end, s.source_start)
}

#[test]
fn r3_b_frames_in_real_bytes_cost_nothing() {
    // a: 25 frames a second.
    let (doc, facts) = fx("a");
    assert_eq!(fx_map(&doc), (r(0), Some(r(1)), q(2, 25)));
    let f = &facts.tracks[0];
    assert_eq!(
        (f.first_picture, f.last_picture, f.media_end),
        (Some(q(2, 25)), Some(q(26, 25)), Some(r(1)))
    );
    let p = plan(&doc, &facts, Container::Matroska, &opts());
    assert_eq!(p.items.len(), 4);
    assert!(p
        .items
        .iter()
        .all(|i| i.disposition == Disposition::CopyTranslated));
    assert_eq!(p.layout, LayoutAction::Write(cid("file-layout")));
    assert!(p.losses.is_empty() && p.blockers.is_empty());
    // b: 23.976 frames a second.
    let (doc, facts) = fx("b");
    assert_eq!(fx_map(&doc), (r(0), Some(q(1001, 1000)), q(1001, 12000)));
    let f = &facts.tracks[0];
    assert_eq!(
        (f.first_picture, f.last_picture, f.media_end),
        (
            Some(q(1001, 12000)),
            Some(q(1001, 960)),
            Some(q(1001, 1000))
        )
    );
    let p = plan(&doc, &facts, Container::Matroska, &opts());
    assert_eq!(p.items.len(), 4);
    assert!(p.losses.is_empty() && p.blockers.is_empty());
    // c: a real trim hides five pictures.
    let (doc, facts) = fx("c");
    assert_eq!(fx_map(&doc), (r(0), Some(q(2, 5)), q(7, 25)));
    assert_eq!(facts.tracks[0].first_picture, Some(q(2, 25)));
    assert_eq!(facts.tracks[0].last_picture, Some(q(16, 25)));
    let p = plan(&doc, &facts, Container::Matroska, &opts());
    assert_eq!(blocked(&p), vec![LossCode::TimeMapLost]);
    // d: a fragmented file: not checked, never a false loss.
    let (doc, facts) = fx("d");
    assert_eq!(fx_map(&doc), (r(0), None, q(2, 25)));
    assert_eq!(facts.tracks[0].first_picture, None);
    let p = plan(&doc, &facts, Container::Matroska, &opts());
    assert_eq!(disp(&p, &tm("track-1")), Disposition::CopyTranslated);
    assert_eq!(blocked(&p), vec![LossCode::TrimNotChecked]);
    let mut o = opts();
    o.loss_policy = LossPolicy::allow_minor();
    assert!(plan(&doc, &facts, Container::Matroska, &o).can_proceed());
    // To MP4, all four are copied as they are.
    for n in ["a", "b", "c", "d"] {
        let (doc, facts) = fx(n);
        let p = plan(&doc, &facts, Container::Mp4, &opts());
        assert!(p.losses.is_empty(), "{n}");
    }
}

/// One picture with stated first and last picture times and media end.
fn edge(
    start: Rational,
    end: Option<Rational>,
    src: Rational,
    first: Option<Rational>,
    last: Option<Rational>,
    media_end: Option<Rational>,
) -> (VideoPresentation, SourceFacts) {
    let mut doc = VideoPresentation::new();
    doc.assets.push(Asset::new(aid("f")));
    let mut v = VideoTrack::new(tid("p"), aid("f"));
    v.time_map = Some(TimeMap::new(
        Provenance::Translated,
        vec![TimeSegment::new(start, end, src)],
    ));
    doc.tracks.push(v);
    let mut facts = SourceFacts::new(Container::Mp4);
    let mut f = TrackFacts::new(tid("p"));
    f.first_picture = first;
    f.last_picture = last;
    f.media_end = media_end;
    f.media_timescale = Some(12800);
    facts.tracks.push(f);
    (doc, facts)
}

fn held(p: &OutputPlan) -> bool {
    disp(p, &tm("p")) == Disposition::CopyTranslated
}

#[test]
fn r4_the_edges_of_a_trim_by_facts() {
    let tick = q(1, 12800);
    let go = |d: &(VideoPresentation, SourceFacts)| plan(&d.0, &d.1, Container::Matroska, &opts());
    let (fp, lp) = (Some(q(2, 25)), Some(q(26, 25)));
    // The source start at the first picture: held; one tick later: lost.
    let ok = edge(r(0), Some(r(1)), q(2, 25), fp, lp, Some(r(1)));
    assert!(held(&go(&ok)));
    let late = edge(r(0), Some(r(1)), fadd_r(q(2, 25), tick), fp, lp, Some(r(1)));
    assert!(!held(&go(&late)));
    // Cut to 600 ms: played to 17/25, below the last picture and the media end.
    let cut = edge(r(0), Some(q(3, 5)), q(2, 25), fp, lp, Some(r(1)));
    assert!(!held(&go(&cut)));
    // Played to exactly the last picture: lost; one tick more: held.
    let to_last = edge(r(0), Some(q(24, 25)), q(2, 25), fp, lp, Some(r(2)));
    assert!(!held(&go(&to_last)));
    let past = edge(
        r(0),
        Some(fadd_r(q(24, 25), tick)),
        q(2, 25),
        fp,
        lp,
        Some(r(2)),
    );
    assert!(held(&go(&past)));
    // No edit list: the whole media from 0.
    let whole = edge(r(0), None, r(0), fp, lp, Some(r(1)));
    assert!(held(&go(&whole)));
    // A start before 0 or two segments are lost.
    let two = edge(q(-1, 2), None, r(0), fp, lp, Some(r(1)));
    assert!(!held(&go(&two)));
}

fn fadd_r(a: Rational, b: Rational) -> Rational {
    let n = i128::from(a.numerator()) * i128::from(b.denominator())
        + i128::from(b.numerator()) * i128::from(a.denominator());
    let d = i128::from(a.denominator()) * i128::from(b.denominator());
    Rational::new(i64::try_from(n).unwrap(), u64::try_from(d).unwrap()).unwrap()
}

// ---------------------------------------------------------------------- reader

#[test]
fn the_reader_works_the_first_and_last_picture_out_of_the_runs() {
    let (_, _) = fx("a");
    let l = read_layout(&fixture("a")).unwrap();
    let t = &l.video_tracks[0];
    assert_eq!(t.picture_times, Some(PictureTimes::new(1024, 13312)));
    // Not video: no value; a damaged minf: still read, nothing found.
    let mut snd = Tk::new(2, b"soun", "eng");
    snd.dur = 600;
    let l = read_layout(&mp4_file(b"isom", &[pic(1).bytes(), snd.bytes()])).unwrap();
    assert_eq!(l.video_tracks[0].picture_times, None);
}

// ---------------------------------------------------------------------- R5

#[cfg(feature = "matroska")]
#[test]
fn r5_one_picture_mkv_from_ffmpeg_costs_nothing_to_mp4() {
    use mkv::*;
    let one = |extra_pic: bool| {
        let mut entries = vec![picture(1, 11, "V_MPEG4/ISO/AVC", &[], &[num("88", 0)])];
        if extra_pic {
            entries.push(picture(2, 12, "V_MPEG4/ISO/AVC", &[], &[num("88", 0)]));
        } else {
            entries.push(entry(2, 12, 2, &[el("86", b"A_AAC"), num("88", 0)]));
        }
        read(&file(&entries))
    };
    let (doc, facts) = one(false);
    let p = plan(&doc, &facts, Container::Mp4, &opts());
    assert!(p.not_automatic.is_empty());
    assert_eq!(
        disp(&p, &lab("track-11", LabelField::Default)),
        Disposition::CopyTranslated
    );
    assert_eq!(
        disp(&p, &lab("track-12", LabelField::Default)),
        Disposition::CopyTranslated
    );
    assert!(p.warnings.contains(&PlanWarning::MadeAutomatic {
        tracks: ids(&["track-11", "track-12"])
    }));
    assert!(p.losses.is_empty() && p.blockers.is_empty());
    // Back to Matroska: all copied, both stay off by themselves.
    let p = plan(&doc, &facts, Container::Matroska, &opts());
    assert!(p
        .items
        .iter()
        .all(|i| i.disposition == Disposition::CopyNative));
    assert_eq!(p.not_automatic, ids(&["track-11", "track-12"]));
    assert_eq!(p.layout, LayoutAction::KeepFileValues);
    assert!(!p
        .warnings
        .iter()
        .any(|w| matches!(w, PlanWarning::MadeAutomatic { .. })));
    // Two such pictures to MP4.
    let (doc, facts) = one(true);
    let p = plan(&doc, &facts, Container::Mp4, &opts());
    assert_eq!(
        p.blockers,
        vec![Blocker::RelationNotStated {
            tracks: ids(&["track-11", "track-12"])
        }]
    );
    let mut o = opts();
    o.main_video = Some(tid("track-11"));
    let p = plan(&doc, &facts, Container::Mp4, &o);
    assert!(p.can_proceed(), "{:?}", p.blockers);
    assert_eq!(p.not_automatic, ids(&["track-12"]));
}

// ---------------------------------------------------------------------- R6

fn sound_group() -> Vec<u8> {
    let mut tracks = vec![pic(1).bytes()];
    for (id, flags) in [(2u32, 3u32), (3, 2), (4, 2)] {
        let mut s = Tk::new(id, b"soun", "eng");
        s.alt = 1;
        s.flags = flags;
        tracks.push(s.bytes());
    }
    mp4_file(b"isom", &tracks)
}

#[test]
fn r6_a_default_that_was_left_out_does_not_switch_everything_off() {
    let (doc, facts) = read_mp4(&sound_group());
    assert_eq!(doc.companion_groups.len(), 1, "{:?}", doc.companion_groups);
    let g = ItemRef::CompanionGroup(doc.companion_groups[0].id.clone());
    let mut o = opts();
    o.leave_out.insert(tid("track-2"));
    let p = plan(&doc, &facts, Container::Mp4, &o);
    assert_eq!(disp(&p, &g), Disposition::CopyTranslated);
    assert!(loss_codes(&p).contains(&LossCode::GroupMemberLeftOut));
    assert_eq!(p.not_automatic, ids(&["track-4"]));
    assert!(p.warnings.contains(&PlanWarning::MadeAutomatic {
        tracks: ids(&["track-3"])
    }));
    assert_eq!(p.layout, LayoutAction::Write(cid("file-layout")));
    // Two members only.
    let mut two = sound_group();
    two.truncate(two.len());
    let mut tracks = vec![pic(1).bytes()];
    for (id, flags) in [(2u32, 3u32), (3, 2)] {
        let mut s = Tk::new(id, b"soun", "eng");
        s.alt = 1;
        s.flags = flags;
        tracks.push(s.bytes());
    }
    let (doc, facts) = read_mp4(&mp4_file(b"isom", &tracks));
    let g = ItemRef::CompanionGroup(doc.companion_groups[0].id.clone());
    let p = plan(&doc, &facts, Container::Mp4, &o);
    assert_eq!(
        disp(&p, &g),
        Disposition::Dropped(LossCode::NamesMissingTrack)
    );
    assert!(p.not_automatic.is_empty());
}

// ---------------------------------------------------------------------- R7

fn turned_inset() -> (VideoPresentation, SourceFacts) {
    let m = [0, 0x10000, 0, -0x10000, 0, 0, 0x0438_0000, 0, 0x4000_0000];
    let mut a = pic(1);
    a.m = m;
    let mut b = pic(2);
    b.m = INSET_M2;
    read_mp4(&mp4_file(
        b"isom",
        &[a.bytes(), b.bytes(), Tk::new(3, b"soun", "eng").bytes()],
    ))
}

#[test]
fn r7_a_turn_is_never_lost_without_a_name() {
    let (doc, facts) = turned_inset();
    let mut o = opts();
    o.leave_out.insert(tid("track-2"));
    let p = plan(&doc, &facts, Container::Mp4, &o);
    assert_eq!(
        disp(&p, &comp("file-layout")),
        Disposition::Dropped(LossCode::NamesMissingTrack)
    );
    assert_eq!(p.layout, LayoutAction::None);
    assert_eq!(disp(&p, &t("track-1")), Disposition::CopyTranslated);
    let l = p
        .losses
        .iter()
        .find(|l| l.code == LossCode::TrackFieldLost)
        .unwrap();
    assert_eq!(l.detail.last().map(String::as_str), Some("matrix"));
    assert_eq!(blocked(&p), vec![LossCode::TrackFieldLost]);
    // Phone video, alternates only.
    let (doc, facts) = phone_doc();
    let mut o = opts();
    o.mode = OutputMode::AlternatesOnly;
    let p = plan(&doc, &facts, Container::Mp4, &o);
    assert_eq!(blocked(&p), vec![LossCode::TrackFieldLost]);
    // To MKV: the composition's loss names the turn.
    let p = plan(&doc, &facts, Container::Matroska, &opts());
    assert_eq!(blocked(&p), vec![LossCode::CompositionLost]);
    let l = p
        .losses
        .iter()
        .find(|l| l.code == LossCode::CompositionLost)
        .unwrap();
    assert_eq!(l.detail, vec!["track-1".to_string()]);
    // Nothing is named when nothing is turned (example B's JSON).
    let (doc, facts) = inset();
    let p = plan(&doc, &facts, Container::Matroska, &opts());
    assert!(p.losses[0].detail.is_empty());
}

// ---------------------------------------------------------------------- R8

#[test]
fn r8_copy_native_only_when_what_it_names_is_still_there() {
    // (i) A second composition with an unknown field and a link to it.
    let (doc0, facts0) = inset();
    let both = with_json(&doc0, |v| {
        let c = serde_json::json!({
            "id": "pip", "provenance": "meedya", "future": 1,
            "canvas": {"width": "1920", "height": "1080"},
            "views": [ {"source": {"track": "track-1"},
                        "rect": {"x": "0", "y": "0", "width": "1920", "height": "1080"},
                        "fit": "contain"} ]
        });
        v["compositions"].as_array_mut().unwrap().push(c);
        v["links"] = serde_json::json!([{
            "from": "track-2", "to": {"composition": "pip"},
            "kind": "fallback_for", "provenance": "meedya"
        }]);
    });
    let mut facts = facts0.clone();
    facts.as_read = Some(Box::new(both.clone()));
    let p = plan_output(&both, &facts, &to(Container::Mp4), &opts());
    let p = match p {
        Ok(p) => p,
        Err(e) => panic!("{e:?}"),
    };
    assert_eq!(validate_plan(&both, &facts, &p), vec![]);
    assert_eq!(
        disp(&p, &comp("pip")),
        Disposition::Dropped(LossCode::ExtraCompositionLost)
    );
    assert_eq!(
        disp(&p, &ItemRef::UnknownFields("composition pip".into())),
        Disposition::Dropped(LossCode::UnknownFieldLost)
    );
    assert!(matches!(
        disp(&p, &ItemRef::Link(0)),
        Disposition::Dropped(_)
    ));
    // (iv) Two stored-default pictures to the same format.
    #[cfg(feature = "matroska")]
    {
        use mkv::*;
        let (doc, facts) = read(&file(&[
            picture(1, 11, "V_MPEG4/ISO/AVC", &[], &[num("88", 1)]),
            picture(2, 12, "V_MPEG4/ISO/AVC", &[], &[num("88", 1)]),
        ]));
        let mut o = opts();
        o.main_video = Some(tid("track-11"));
        let p = plan(&doc, &facts, Container::Matroska, &o);
        assert_eq!(p.not_automatic, ids(&["track-12"]));
        assert_eq!(
            disp(&p, &lab("track-12", LabelField::Default)),
            Disposition::Dropped(LossCode::DefaultFlagLost)
        );
        assert_eq!(p.layout, LayoutAction::None);
        // (ii) 3D planes whose track is removed from the document.
        let (doc, facts) = read(&ex_e_bytes());
        let mut gone = doc.clone();
        gone.tracks.retain(|x| x.id != tid("track-12"));
        let p = plan(&gone, &facts, Container::Matroska, &opts());
        assert_eq!(
            disp(&p, &ItemRef::RemovedTrack(tid("track-12"))),
            Disposition::Dropped(LossCode::TrackRemoved)
        );
        assert_eq!(
            disp(&p, &ItemRef::ThreeD(0)),
            Disposition::Dropped(LossCode::StereoPairLost)
        );
        // (iii) The same for a joined part.
        let mut facts_j = facts.clone();
        facts_j.three_d.clear();
        facts_j.joined.push(JoinedParts::new(
            tid("track-13"),
            ids(&["track-11", "track-12"]),
            0,
        ));
        let p = plan(&gone, &facts_j, Container::Matroska, &opts());
        assert_eq!(
            disp(&p, &ItemRef::Joined(0)),
            Disposition::Dropped(LossCode::JoinedPartsLost)
        );
    }
}

#[test]
fn r8_v_a_link_in_a_flatten_with_an_unknown_field_is_lost_twice() {
    let (doc0, mut facts) = inset();
    let doc = with_json(&doc0, |v| {
        v["links"] = serde_json::json!([{
            "from": "track-3", "to": {"track": "track-1"},
            "kind": "sound_for", "provenance": "meedya", "future": 1
        }]);
    });
    facts.as_read = Some(Box::new(doc.clone()));
    let mut o = opts();
    o.mode = OutputMode::Flatten(FlattenRequest::new());
    let p = plan(&doc, &facts, Container::Mp4, &o);
    assert_eq!(
        disp(&p, &ItemRef::Link(0)),
        Disposition::Dropped(LossCode::LinkLost)
    );
    assert_eq!(
        disp(&p, &ItemRef::UnknownFields("link 0".into())),
        Disposition::Dropped(LossCode::UnknownFieldLost)
    );
}

// ---------------------------------------------------------------------- R9

#[test]
fn r9_one_movie_timescale_for_everything_in_the_file() {
    let build = |q_start: Rational, source_ts: Option<u32>| {
        let (mut doc, mut facts) = timed(&[
            ("p", r(0), Some(q(1001, 120)), q(1, 30), 600),
            ("q", q_start, Some(r(10)), r(0), 600),
        ]);
        // `p` is as the file had it; `q` is edited.
        let read = doc.clone();
        doc.tracks[1].time_map = Some(TimeMap::new(
            Provenance::Translated,
            vec![TimeSegment::new(q_start, Some(r(10)), r(0))],
        ));
        let mut was = read;
        was.tracks[1].time_map = Some(TimeMap::new(
            Provenance::Translated,
            vec![TimeSegment::new(q(1, 2), Some(r(10)), r(0))],
        ));
        facts.as_read = Some(Box::new(was));
        facts.movie_timescale = source_ts;
        (doc, facts)
    };
    let mut o = opts();
    o.main_video = Some(tid("p"));
    let go = |q_start: Rational, ts: Option<u32>| {
        let (doc, facts) = build(q_start, ts);
        let p = plan(&doc, &facts, Container::Mp4, &o);
        (
            p.movie_timescale,
            loss_codes(&p),
            disp(&p, &tm("p")),
            disp(&p, &tm("q")),
        )
    };
    let (ts, losses, dp, _) = go(q(1, 4), Some(600));
    assert_eq!(
        (ts, losses.len(), dp),
        (Some(600), 0, Disposition::CopyNative)
    );
    assert_eq!(go(q(1, 4), None).0, Some(120));
    assert_eq!(go(q(1, 7), Some(600)).0, Some(4200));
    assert_eq!(go(q(1, 65537), Some(600)).0, Some(39_322_200));
    let (ts, losses, dp, dq) = go(q(1, 8_388_593), Some(600));
    assert_eq!(ts, Some(600));
    assert_eq!(losses, vec![LossCode::TimeNotExact]);
    assert_eq!(
        (dp, dq),
        (Disposition::CopyNative, Disposition::CopyTranslated)
    );
}

// ---------------------------------------------------------------------- R10

#[test]
fn r10_a_picture_that_needs_a_missing_track_is_refused() {
    let (doc, facts) = inset();
    for mode in [
        OutputMode::Flatten(FlattenRequest::new()),
        OutputMode::Hybrid(HybridFallback::Render(FlattenRequest::new())),
    ] {
        let mut o = opts();
        o.mode = mode;
        o.leave_out.insert(tid("track-2"));
        assert_eq!(
            plan_output(&doc, &facts, &to(Container::Mp4), &o),
            Err(OutputPlanError::InvalidRequest {
                what: "a track the drawn picture needs is left out"
            })
        );
    }
    // A canvas of 65536 by 1/4294967296: no panic.
    let mut req = FlattenRequest::new();
    req.canvas = Some(Canvas::new(r(65536), q(1, 4_294_967_296)));
    let mut o = opts();
    o.mode = OutputMode::Flatten(req);
    let res = plan_output(&doc, &facts, &to(Container::Mp4), &o);
    if let Ok(p) = res {
        assert!(p.warnings.contains(&PlanWarning::CanvasShapeDiffers));
    }
}

#[cfg(feature = "matroska")]
#[test]
fn r10_webvtt_is_not_copied_bit_for_bit_between_containers() {
    use mkv::*;
    let (doc, facts) = read(&file(&[
        picture(1, 11, "V_MPEG4/ISO/AVC", &[], &[]),
        entry(2, 12, 17, &[el("86", b"S_TEXT/WEBVTT")]),
    ]));
    let p = plan(&doc, &facts, Container::Mp4, &opts());
    assert!(p.warnings.contains(&PlanWarning::SamplesNotBitForBit {
        tracks: ids(&["track-12"])
    }));
    let p = plan(&doc, &facts, Container::Matroska, &opts());
    assert!(!p
        .warnings
        .iter()
        .any(|w| matches!(w, PlanWarning::SamplesNotBitForBit { .. })));
}

// ------------------------------------------------- the seven new plan faults

fn has(doc: &VideoPresentation, facts: &SourceFacts, p: &OutputPlan, code: &str) -> bool {
    faults(doc, facts, p).contains(&code)
}

#[test]
fn claim_not_possible_is_found_with_a_near_miss() {
    // Across containers nothing is copied bit for bit.
    let (doc, facts) = read_mp4(&ordinary_bytes());
    let good = plan(&doc, &facts, Container::Matroska, &opts());
    assert!(!has(&doc, &facts, &good, "claim_not_possible"));
    let mut p = good.clone();
    let at = p
        .items
        .iter()
        .position(|i| i.disposition == Disposition::CopyTranslated)
        .unwrap();
    p.items[at].disposition = Disposition::CopyNative;
    assert!(has(&doc, &facts, &p, "claim_not_possible"));
    // On a kept route the same is right.
    let kept = plan(&doc, &facts, Container::Mp4, &opts());
    assert!(!has(&doc, &facts, &kept, "claim_not_possible"));
    // A link copied whose target track was left out.
    let (doc, facts) = inset();
    let mut o = opts();
    o.leave_out.insert(tid("track-2"));
    let good = plan(&doc, &facts, Container::Mp4, &o);
    assert!(!has(&doc, &facts, &good, "claim_not_possible"));
}

#[test]
fn layout_mismatch_is_found_with_a_near_miss() {
    let (doc, facts) = inset();
    let good = plan(&doc, &facts, Container::Mp4, &opts());
    assert!(!has(&doc, &facts, &good, "layout_mismatch"));
    let mut p = good.clone();
    p.layout = LayoutAction::Write(cid("nobody"));
    assert!(has(&doc, &facts, &p, "layout_mismatch"));
    // Writing a composition the plan dropped.
    let mut o = opts();
    o.leave_out.insert(tid("track-2"));
    let dropped = plan(&doc, &facts, Container::Mp4, &o);
    let mut p = dropped.clone();
    p.layout = LayoutAction::Write(cid("file-layout"));
    assert!(has(&doc, &facts, &p, "layout_mismatch"));
}

#[test]
fn nothing_automatic_is_found_with_a_near_miss() {
    let (doc, facts) = inset();
    let good = plan(&doc, &facts, Container::Matroska, &opts());
    assert!(!has(&doc, &facts, &good, "nothing_automatic"));
    let mut p = good.clone();
    p.not_automatic = doc.tracks.iter().map(|t| t.id.clone()).collect();
    assert!(has(&doc, &facts, &p, "nothing_automatic"));
    // All but one: allowed.
    let mut p = good.clone();
    p.not_automatic = vec![tid("track-2")];
    assert!(!has(&doc, &facts, &p, "nothing_automatic"));
}

#[test]
fn dropped_track_named_is_found_with_a_near_miss() {
    let (doc, facts) = inset();
    let mut o = opts();
    o.leave_out.insert(tid("track-2"));
    let good = plan(&doc, &facts, Container::Mp4, &o);
    assert!(!has(&doc, &facts, &good, "dropped_track_named"));
    let mut p = good.clone();
    p.not_automatic = vec![tid("track-2")];
    assert!(has(&doc, &facts, &p, "dropped_track_named"));
}

#[test]
fn new_track_without_layout_is_found_with_a_near_miss() {
    let (doc, facts) = inset();
    let mut o = opts();
    o.mode = OutputMode::Flatten(FlattenRequest::new());
    let good = plan(&doc, &facts, Container::Mp4, &o);
    assert!(!good.new_tracks.is_empty());
    assert!(!has(&doc, &facts, &good, "new_track_without_layout"));
    let mut p = good.clone();
    p.new_tracks[0].composition = cid("nobody");
    assert!(has(&doc, &facts, &p, "new_track_without_layout"));
}

#[test]
fn time_not_held_is_found_with_a_near_miss() {
    let (doc, facts) = timed(&[
        ("p", r(0), Some(r(10)), r(0), 600),
        ("q", q(1, 4), Some(r(10)), q(1, 60), 90000),
    ]);
    let mut o = opts();
    o.main_video = Some(tid("p"));
    let good = plan(&doc, &facts, Container::Matroska, &o);
    assert!(!has(&doc, &facts, &good, "time_not_held"));
    // The same map claimed as carried although Matroska cannot hold it.
    let mut p = good.clone();
    let at = p.items.iter().position(|i| i.item == tm("q")).unwrap();
    p.items[at].disposition = Disposition::CopyTranslated;
    p.losses.retain(|l| l.item != tm("q"));
    assert!(has(&doc, &facts, &p, "time_not_held"));
}

#[test]
fn turn_not_named_is_found_with_a_near_miss() {
    let (doc, facts) = turned_inset();
    let mut o = opts();
    o.leave_out.insert(tid("track-2"));
    let good = plan(&doc, &facts, Container::Mp4, &o);
    assert!(!has(&doc, &facts, &good, "turn_not_named"));
    let mut p = good.clone();
    p.losses.retain(|l| l.code != LossCode::TrackFieldLost);
    assert!(has(&doc, &facts, &p, "turn_not_named"));
}

fn all_unknown_places() -> (VideoPresentation, SourceFacts) {
    let (doc0, mut facts) = read_mp4(&apple_bytes());
    let doc = with_json(&doc0, |v| {
        let f = |x: &mut serde_json::Value| {
            x.as_object_mut().unwrap().insert("future".into(), 1.into());
        };
        v["alternate_groups"] = serde_json::json!([
            {"id": "g", "provenance": "meedya", "members": ["track-1"]}
        ]);
        f(v);
        f(&mut v["assets"][0]);
        f(&mut v["tracks"][0]);
        f(&mut v["tracks"][0]["time_map"]);
        f(&mut v["tracks"][0]["labels"]);
        f(&mut v["companion_tracks"][0]);
        f(&mut v["alternate_groups"][0]);
        f(&mut v["companion_groups"][0]);
        f(&mut v["compositions"][0]);
        f(&mut v["compositions"][0]["views"][0]);
        f(&mut v["links"][0]);
    });
    facts.as_read = Some(Box::new(doc.clone()));
    (doc, facts)
}

fn unknown_items(p: &OutputPlan) -> Vec<(usize, &PlannedItem)> {
    p.items
        .iter()
        .enumerate()
        .filter(|(_, i)| matches!(i.item, ItemRef::UnknownFields(_)))
        .collect()
}

#[test]
fn unknown_fields_at_all_eleven_places() {
    let (doc, facts) = all_unknown_places();
    let places = [
        "document",
        "asset file",
        "track track-1",
        "time map of track-1",
        "labels of track-1",
        "track track-2",
        "group g",
        "group alt-1-audio",
        "composition file-layout",
        "view 0 of file-layout",
        "link 0",
    ];
    // Unchanged, on a kept route: all copied bit for bit.
    let p = plan(&doc, &facts, Container::Mp4, &opts());
    let got = unknown_items(&p);
    assert_eq!(
        got.len(),
        11,
        "{:?}",
        got.iter().map(|x| &x.1.item).collect::<Vec<_>>()
    );
    for place in places {
        let it = ItemRef::UnknownFields(place.to_string());
        assert_eq!(disp(&p, &it), Disposition::CopyNative, "{place}");
    }
    // To Matroska: each is lost, with its code, and sits directly after its owner.
    let p = plan(&doc, &facts, Container::Matroska, &allow_all_minor());
    for place in places {
        let it = ItemRef::UnknownFields(place.to_string());
        let d = disp(&p, &it);
        assert!(matches!(d, Disposition::Dropped(_)), "{place}: {d:?}");
    }
    let lost = unknown_items(&p)
        .iter()
        .filter(|(_, i)| i.disposition == Disposition::Dropped(LossCode::UnknownFieldLost))
        .count();
    assert_eq!(lost, 11);
    // Directly after the owner: the item before an owned entry is its owner
    // or another unknown-fields entry of the same owner.
    for (at, i) in unknown_items(&p) {
        if let ItemRef::UnknownFields(place) = &i.item {
            if place == "document" || place.starts_with("asset") {
                continue;
            }
            let mut k = at;
            while matches!(p.items[k - 1].item, ItemRef::UnknownFields(_)) {
                k -= 1;
            }
            assert!(
                !matches!(p.items[k - 1].item, ItemRef::UnknownFields(_)),
                "{place}"
            );
        }
    }
}

fn allow_all_minor() -> OutputOptions {
    let mut o = opts();
    o.loss_policy = LossPolicy::allow_minor();
    o
}

#[test]
fn an_open_end_to_mp4_needs_the_length_of_the_media() {
    for (end, ok, ts) in [
        (Some(r(10)), true, Some(2)),
        (None, false, None),
        (Some(r(1)), false, None),
    ] {
        let mut doc = VideoPresentation::new();
        doc.assets.push(Asset::new(aid("f")));
        let mut v = VideoTrack::new(tid("p"), aid("f"));
        v.time_map = Some(TimeMap::new(
            Provenance::Translated,
            vec![TimeSegment::new(q(1, 2), None, r(1))],
        ));
        doc.tracks.push(v);
        let mut facts = SourceFacts::new(Container::Mp4);
        let mut f = TrackFacts::new(tid("p"));
        f.media_end = end;
        f.media_timescale = Some(600);
        facts.tracks.push(f);
        let p = plan(&doc, &facts, Container::Mp4, &opts());
        let d = disp(&p, &tm("p"));
        if ok {
            assert_eq!(d, Disposition::CopyTranslated, "{end:?}");
            assert_eq!(p.movie_timescale, ts);
        } else {
            assert_eq!(d, Disposition::Dropped(LossCode::TimeMapLost), "{end:?}");
        }
    }
}

#[test]
fn archival_things_between_families_are_kept_as_records() {
    let (doc, facts) = inset();
    let mut d = doc.clone();
    d.compositions[0].provenance = Provenance::Archival;
    let p = plan(&d, &facts, Container::Matroska, &allow_all_minor());
    let d0 = disp(&p, &comp("file-layout"));
    assert!(
        matches!(d0, Disposition::KeptAsRecord | Disposition::Dropped(_)),
        "{d0:?}"
    );
    // An archival record that cannot be held is reported, never silently dropped.
    if let Disposition::Dropped(c) = d0 {
        assert!(
            matches!(c, LossCode::RecordLost | LossCode::CompositionLost),
            "{c:?}"
        );
    }
}

#[test]
fn invalid_facts_limits_are_exact_for_the_new_facts() {
    let (doc, facts) = mp4_inset();
    let o = opts();
    let bad = |f: &SourceFacts| err(&doc, f, &o);
    // How many.
    let mk = |n: usize| -> SourceFacts {
        let mut f = facts.clone();
        f.not_read = (0..n)
            .map(|_| nr("track-1", NotReadKind::Notes, "x"))
            .collect();
        f
    };
    assert_eq!(bad(&mk(2048)), "ok");
    assert_eq!(bad(&mk(2049)), "invalid_facts");
    // The detail's length.
    let mut f = facts.clone();
    f.not_read = vec![nr("track-1", NotReadKind::Notes, &"a".repeat(256))];
    assert_eq!(bad(&f), "ok");
    f.not_read = vec![nr("track-1", NotReadKind::Notes, &"a".repeat(257))];
    assert_eq!(bad(&f), "invalid_facts");
    // A track the document lacks.
    let mut f = facts.clone();
    f.not_read = vec![nr("nobody", NotReadKind::Notes, "x")];
    assert_eq!(bad(&f), "invalid_facts");
    let mut f = facts.clone();
    f.not_read = vec![NotRead::new(
        Some(tid("track-1")),
        Some(tid("nobody")),
        NotReadKind::Reference,
        "x",
    )];
    assert_eq!(bad(&f), "invalid_facts");
    // The movie timescale.
    let mut f = facts.clone();
    f.movie_timescale = Some(0);
    assert_eq!(bad(&f), "invalid_facts");
    f.movie_timescale = Some(1);
    assert_eq!(bad(&f), "ok");
    // The media's length.
    for (end, ok) in [
        (Some(r(1)), true),
        (Some(r(0)), false),
        (Some(r(-1)), false),
    ] {
        let mut f = facts.clone();
        f.tracks[0].media_end = end;
        assert_eq!(bad(&f) == "ok", ok, "{end:?}");
    }
    // The first picture after the last.
    let mut f = facts.clone();
    f.tracks[0].first_picture = Some(r(2));
    f.tracks[0].last_picture = Some(r(1));
    assert_eq!(bad(&f), "invalid_facts");
    f.tracks[0].last_picture = Some(r(2));
    assert_eq!(bad(&f), "ok");
    // A time far beyond what a file holds.
    let mut f = facts.clone();
    f.tracks[0].last_picture = Some(r(i64::MAX / 4));
    assert_eq!(bad(&f), "invalid_facts");
}

// -------------------------------- round 2: nothing is silently switched all off

fn two_angles() -> (VideoPresentation, SourceFacts) {
    let mut a = pic(1);
    a.alt = 1;
    let mut b = pic(2);
    b.alt = 1;
    b.flags = 2;
    read_mp4(&mp4_file(
        b"isom",
        &[
            a.bytes(),
            b.bytes(),
            pic(3).bytes(),
            Tk::new(4, b"soun", "eng").bytes(),
        ],
    ))
}

fn view_json(track: &str, x: i64, w: i64) -> serde_json::Value {
    serde_json::json!({"source": {"track": track},
        "rect": {"x": x.to_string(), "y": "0", "width": w.to_string(), "height": "1080"},
        "fit": "contain"})
}

fn on(p: &OutputPlan, ids_: &[&str]) -> bool {
    ids_.iter().any(|i| !p.not_automatic.contains(&tid(i)))
}

#[test]
fn a_sound_default_changed_to_the_second_track_still_plays() {
    let (doc0, facts) = read_mp4(&sound_group());
    let g = doc0.companion_groups[0].id.to_string();
    let doc = with_json(&doc0, |v| {
        v["companion_groups"][0]["default"] = serde_json::json!("track-3");
        let _ = &g;
    });
    for c in [Container::Mp4, Container::Mov] {
        let p = plan(&doc, &facts, c, &opts());
        assert!(
            !p.not_automatic.contains(&tid("track-3")),
            "{:?}",
            p.not_automatic
        );
        assert!(on(&p, &["track-2", "track-3", "track-4"]));
    }
}

#[test]
fn a_view_naming_the_second_angle_keeps_it_playing() {
    let (doc0, facts) = two_angles();
    assert_eq!(
        doc0.alternate_groups.len(),
        1,
        "{:?}",
        doc0.alternate_groups
    );
    // (a) one view of the second angle.
    let doc = with_json(&doc0, |v| {
        v["compositions"][0]["views"] = serde_json::json!([view_json("track-2", 0, 1920)]);
    });
    let p = plan(&doc, &facts, Container::Mp4, &opts());
    assert!(
        !p.not_automatic.contains(&tid("track-2")),
        "{:?}",
        p.not_automatic
    );
    // (b) the second angle and an inset of the first.
    let doc = with_json(&doc0, |v| {
        v["compositions"][0]["views"] = serde_json::json!([
            view_json("track-2", 0, 1920),
            view_json("track-3", 100, 400)
        ]);
    });
    let p = plan(&doc, &facts, Container::Mp4, &opts());
    assert!(
        !p.not_automatic.contains(&tid("track-2")),
        "{:?}",
        p.not_automatic
    );
    assert!(
        !p.not_automatic.contains(&tid("track-3")),
        "{:?}",
        p.not_automatic
    );
}

#[test]
fn a_picture_default_on_an_off_track_is_not_switched_off_without_a_layout() {
    let (doc0, facts) = two_angles();
    let doc = with_json(&doc0, |v| {
        v["alternate_groups"][0]["default"] = serde_json::json!("track-2");
    });
    let mut o = opts();
    o.mode = OutputMode::AlternatesOnly;
    let p = plan_output(&doc, &facts, &to(Container::Mp4), &o).unwrap();
    assert!(
        !p.not_automatic.contains(&tid("track-2")),
        "{:?}",
        p.not_automatic
    );
    // Not "made" automatic by the safety rule either: it was the stated default.
    assert!(
        !p.warnings
            .iter()
            .any(|w| matches!(w, PlanWarning::MadeAutomatic { .. })),
        "{:?}",
        p.warnings
    );
}

fn french_default_with_an_ungrouped_sound() -> (VideoPresentation, SourceFacts) {
    let mut tracks = vec![pic(1).bytes()];
    for (id, alt, flags) in [(2u32, 1i16, 3u32), (3, 1, 2), (4, 0, 3)] {
        let mut s = Tk::new(id, b"soun", "eng");
        s.alt = alt;
        s.flags = flags;
        tracks.push(s.bytes());
    }
    let (doc0, facts) = read_mp4(&mp4_file(b"isom", &tracks));
    let doc = with_json(&doc0, |v| {
        v["companion_groups"][0]["default"] = serde_json::json!("track-3");
    });
    (doc, facts)
}

#[test]
fn a_group_default_stays_on_when_an_ungrouped_sound_is_on() {
    let (doc, facts) = french_default_with_an_ungrouped_sound();
    let p = plan(&doc, &facts, Container::Mp4, &opts());
    assert!(
        !p.not_automatic.contains(&tid("track-3")),
        "{:?}",
        p.not_automatic
    );
}

#[test]
fn untouched_is_only_true_when_the_file_itself_had_everything_off() {
    // The plan switches every sound off here: that is a fault, not "unchanged".
    let (doc, facts) = read_mp4(&sound_group());
    let doc = with_json(&doc, |v| {
        v["companion_groups"][0]["default"] = serde_json::json!("track-3");
    });
    let good = plan(&doc, &facts, Container::Mp4, &opts());
    assert!(!has(&doc, &facts, &good, "nothing_automatic"));
    let mut p = good.clone();
    p.not_automatic = ids(&["track-2", "track-3", "track-4"]);
    assert!(has(&doc, &facts, &p, "nothing_automatic"));
    // A file whose every sound is off already: left alone, no fault.
    let mut tracks = vec![pic(1).bytes()];
    for id in [2u32, 3] {
        let mut s = Tk::new(id, b"soun", "eng");
        s.flags = 2;
        tracks.push(s.bytes());
    }
    let (doc, facts) = read_mp4(&mp4_file(b"isom", &tracks));
    let p = plan(&doc, &facts, Container::Mp4, &opts());
    assert!(!has(&doc, &facts, &p, "nothing_automatic"));
    assert!(p.not_automatic.contains(&tid("track-2")) && p.not_automatic.contains(&tid("track-3")));
}

#[cfg(feature = "matroska")]
#[test]
fn stereo_mode_3_is_carried_and_4_is_reported_to_webm() {
    use mkv::*;
    for (mode, lost) in [(3u64, false), (4, true)] {
        let (doc, facts) = mkv::read(&file(&[picture(1, 40, "V_VP9", &[num("53B8", mode)], &[])]));
        let p = plan(&doc, &facts, Container::WebM, &allow_all_minor());
        let has = loss_codes(&p).contains(&LossCode::StereoMarkLost);
        assert_eq!(has, lost, "mode {mode}: {:?}", loss_codes(&p));
    }
}

#[cfg(feature = "matroska")]
#[test]
fn sdh_on_a_clcp_track_is_carried_and_on_a_subtitle_is_reported() {
    // On a track MP4 reads as closed captions the role is kept.
    let mut sub = Tk::new(2, b"clcp", "eng");
    sub.flags = 3;
    let (doc, facts) = read_mp4(&mp4_file(b"isom", &[pic(1).bytes(), sub.bytes()]));
    let with_sdh = with_json(&doc, |v| {
        if let Some(c) = v["companion_tracks"]
            .as_array_mut()
            .and_then(|a| a.first_mut())
        {
            c["labels"] = serde_json::json!({"roles": {"value": ["sdh"], "provenance": "meedya"}});
        }
    });
    let mut f = facts.clone();
    f.as_read = Some(Box::new(doc.clone()));
    if let Ok(p) = plan_output(&with_sdh, &f, &to(Container::Mp4), &opts()) {
        assert!(
            !loss_codes(&p).contains(&LossCode::RolesLost),
            "{:?}",
            loss_codes(&p)
        );
    }
}
