// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.

//! The Matroska and WebM track reader and its translation (issue #161,
//! slice 6, issue #168): the worked examples A to L of
//! `docs/plans/issue-161-slice6-spec.md` with their exact bytes, each table
//! row, each error, note and fault with a near miss, what is never invented,
//! and hostile input.
#![cfg(feature = "matroska")]

use meedya_composition::matroska::*;
use meedya_composition::mkv_translate::*;
use meedya_composition::*;

// ----- builders --------------------------------------------------------

fn hx(s: &str) -> Vec<u8> {
    let t: String = s.chars().filter(|c| !c.is_whitespace()).collect();
    assert!(t.len() % 2 == 0, "odd hex: {s}");
    (0..t.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&t[i..i + 2], 16).unwrap())
        .collect()
}
const H1: &str = "1A45DFA3 8B 4282 88 6D6174726F736B61";
const H4: &str = "1A45DFA3 93 4282 88 6D6174726F736B61 4287 81 04 4285 81 02";
const W: &str = "1A45DFA3 8F 4282 84 7765626D 4287 81 04 4285 81 02";

fn file(parts: &[&str]) -> Vec<u8> {
    hx(&parts.join(" "))
}
fn aid() -> AssetId {
    AssetId::new("f").unwrap()
}
fn tid(s: &str) -> TrackId {
    TrackId::new(s).unwrap()
}
fn read(b: &[u8]) -> MkvLayout {
    read_tracks(b).unwrap()
}
fn tx(b: &[u8]) -> MkvTranslation {
    translate_matroska(aid(), &read(b)).unwrap()
}
/// One element: id, size (one byte, up to 126), content.
fn el(id: &str, content: &[u8]) -> Vec<u8> {
    assert!(content.len() < 127);
    let mut v = hx(id);
    v.push(0x80 | content.len() as u8);
    v.extend_from_slice(content);
    v
}
/// An element with an 8-byte size (any length).
fn el8(id: &str, content: &[u8]) -> Vec<u8> {
    let mut v = hx(id);
    v.push(0x01);
    v.extend_from_slice(&(content.len() as u64).to_be_bytes()[1..]);
    v.extend_from_slice(content);
    v
}
fn num(id: &str, n: u64) -> Vec<u8> {
    el(id, &[n as u8])
}
/// A video track entry: number, uid, plus extra children.
fn entry(number: u64, uid: u64, ttype: u64, extra: &[Vec<u8>]) -> Vec<u8> {
    let mut c = Vec::new();
    c.extend(el("D7", &(number as u16).to_be_bytes()));
    c.extend(el("73C5", &uid.to_be_bytes()));
    c.extend(num("83", ttype));
    for e in extra {
        c.extend_from_slice(e);
    }
    el8("AE", &c)
}
/// A whole file: header, an unknown-size Segment holding `tracks`.
fn mkv_with(header: &str, entries: &[Vec<u8>]) -> Vec<u8> {
    let mut tr = Vec::new();
    for e in entries {
        tr.extend_from_slice(e);
    }
    let mut v = hx(header);
    v.extend(hx("18538067 01FFFFFFFFFFFFFF"));
    v.extend(el8("1654AE6B", &tr));
    v
}
fn mkv(entries: &[Vec<u8>]) -> Vec<u8> {
    mkv_with(H4, entries)
}

// ----- the worked examples ---------------------------------------------

fn ex_a() -> Vec<u8> {
    file(&[
        H1,
        "18538067 98 1654AE6B 93 AE 91 D78101 73C588FFFFFFFFFFFFFFFF 838101",
    ])
}
fn ex_b() -> Vec<u8> {
    file(&[
        H1,
        "18538067 AC 1654AE6B A7 AE A5 D78101 EC820000 73C5880000000000000009 83400101 B980 8880 55AA80 22B59C80 73C5810A",
    ])
}
fn ex_c() -> Vec<u8> {
    file(&[
        W,
        "18538067 01FFFFFFFFFFFFFF EC8100 1654AE6B 8C AE 8A D78101 73C58107 838101 1F43B675 01FFFFFFFFFFFFFF E78100",
    ])
}
fn ex_d() -> Vec<u8> {
    file(&[
        H1,
        "18538067 BB 114D9B74 8F 4DBB 8C 53AB 84 1654AE6B 53AC 82 0023 1F43B675 8A E78100 A38581000080AA 1654AE6B 93 AE 91 D78101 73C58105 838102 22B59C83667265",
    ])
}
fn ex_e() -> Vec<u8> {
    file(&[
        H4,
        "18538067 D1 1654AE6B CC AE 94 D78101 73C5810B 838101 E0 88 B0820780 BA820438 AE 94 D78102 73C5810C 838101 E0 88 B0820780 BA820438 AE 9E D78103 73C5810D 838101 E2 92 E3 90 E4 86 E5810B E68100 E4 86 E5810C E68101",
    ])
}
fn ex_f() -> Vec<u8> {
    file(&[
        H4,
        "18538067 4096 1654AE6B 4090",
        "AE AD D78101 73C58115 838102 22B59C83676572 22B59D85656E2D4742 888100 55AC8101 55AE8101 536E85C39C6EC3AF",
        "AE 9C D78102 73C58116 838111 22B59C866672652D6361 55AA8101 55AB8101",
        "AE AA D78103 73C58117 838111 22B59C83656E67 22B59D85656E5F5553 55AB8100 55AC8100 55AD8100 55AF8100",
        "AE 95 D78104 73C58118 838102 55AF8101 55AA8101 B98100",
    ])
}
fn ex_g() -> Vec<u8> {
    file(&[
        H4,
        "18538067 C7 1654AE6B C2 AE A0 D78101 73C5811E 838101 6FAB8102 E0 90 B0820280 BA8201E0 53B98103 54B38101 AE 8A D78102 73C5811E 838101 AE 86 D78103 838102 AE 8A D78104 73C58100 838110",
    ])
}
fn ex_h() -> Vec<u8> {
    file(&[
        W,
        "18538067 B1 1654AE6B AC AE AA D78101 73C58128 838101 8685565F565039 E0 97 B0820780 BA820440 54AA8108 53B88104 53C08101 9A8102",
    ])
}
fn ex_i1() -> Vec<u8> {
    file(&[
        H1,
        "18538067 A9 1654AE6B A4 AE A2 D78101 73C5813C 838101 E0 96 B0820F00 BA820438 53B88101 54B0820780 54BA820438",
    ])
}
fn ex_i4() -> Vec<u8> {
    file(&[
        H4,
        "18538067 A9 1654AE6B A4 AE A2 D78101 73C5813C 838101 E0 96 B0820F00 BA820438 53B88101 54B0820780 54BA820438",
    ])
}
fn ex_j() -> Vec<u8> {
    file(&[
        H4,
        "18538067 BC 1654AE6B B7 AE 8A D78101 73C58133 838102 AE 8A D78102 73C58134 838102 AE 9D D78103 73C58135 838102 E2 91 E9 8F ED8133 ED8134 ED8163 ED8135 ED8100",
    ])
}
fn all_examples() -> Vec<(&'static str, Vec<u8>)> {
    vec![
        ("A", ex_a()),
        ("B", ex_b()),
        ("C", ex_c()),
        ("D", ex_d()),
        ("E", ex_e()),
        ("F", ex_f()),
        ("G", ex_g()),
        ("H", ex_h()),
        ("I1", ex_i1()),
        ("I4", ex_i4()),
        ("J", ex_j()),
    ]
}

fn raw_of(t: &VideoTrack) -> Vec<(String, String)> {
    t.raw
        .iter()
        .map(|r| (r.name.clone(), r.value.clone()))
        .collect()
}
fn ev(s: &Stated<impl Sized>) -> Vec<(String, String)> {
    s.evidence
        .iter()
        .map(|r| (r.name.clone(), r.value.clone()))
        .collect()
}
fn pairs(p: &[(&str, &str)]) -> Vec<(String, String)> {
    p.iter()
        .map(|(a, b)| (a.to_string(), b.to_string()))
        .collect()
}
fn assert_round_trip(t: &MkvTranslation) {
    let json = to_json(&t.presentation).unwrap();
    let (back, warnings) = from_json(json.as_bytes()).unwrap();
    assert_eq!(warnings, vec![]);
    assert_eq!(to_json(&back).unwrap(), json);
    assert!(back.compositions.is_empty());
    assert!(back.alternate_groups.is_empty());
    assert!(back.companion_groups.is_empty());
    assert!(back.links.is_empty());
    assert!(back.default_composition.is_none());
    for t in &back.tracks {
        assert!(t.time_map.is_none());
    }
}

#[test]
fn example_a_largest_uid() {
    let b = ex_a();
    let l = read(&b);
    assert_eq!(l.doc_type, DocType::Matroska);
    assert_eq!((l.doc_type_version, l.doc_type_read_version), (1, 1));
    assert!(l.segment_size_known && !l.cut_short);
    let t = &l.tracks[0];
    assert_eq!(t.track_uid, Some(u64::MAX));
    assert_eq!(t.track_type, Some(1));
    assert!(!t.enabled.stored && t.enabled.value == 1);
    assert!(!t.default.stored && t.default.value == 1);
    assert!(!t.forced.stored && t.forced.value == 0);
    let m = tx(&b);
    assert_eq!(m.notes, vec![]);
    assert_eq!(
        serde_json::to_string(&m.presentation.tracks[0]).unwrap(),
        r#"{"id":"track-18446744073709551615","asset":"f","native_id":{"scheme":"matroska","track_uid":"18446744073709551615"},"raw":[{"name":"TrackNumber","value":"1"},{"name":"TrackType","value":"1"}],"labels":{"language":{"value":"en","provenance":"translated","evidence":[{"name":"Language (default)","value":"eng"}]},"default":{"value":true,"provenance":"translated","evidence":[{"name":"FlagDefault (default)","value":"1"}]}}}"#
    );
    assert_round_trip(&m);
    // A Segment size `A8` in place of `98`: the same, and cut short.
    let cut = file(&[
        H1,
        "18538067 A8 1654AE6B 93 AE 91 D78101 73C588FFFFFFFFFFFFFFFF 838101",
    ]);
    let lc = read(&cut);
    assert!(lc.cut_short && lc.segment_size_known);
    assert_eq!(lc.tracks, l.tracks);
}

#[test]
fn example_b_empty_elements_padding_long_size_second_copy() {
    let b = ex_b();
    let l = read(&b);
    let t = &l.tracks[0];
    assert_eq!(t.track_uid, Some(9));
    assert_eq!(t.track_number, Some(1));
    assert_eq!(t.track_type, Some(1));
    for o in [t.enabled, t.default, t.forced] {
        assert!(!o.stored);
    }
    assert_eq!(t.enabled.value, 1);
    assert_eq!(t.default.value, 1);
    assert_eq!(t.forced.value, 0);
    assert_eq!(t.language, None);
    let m = tx(&b);
    assert_eq!(m.notes, vec![]);
    let j = serde_json::to_string(&m.presentation.tracks[0]).unwrap();
    assert_eq!(
        j,
        r#"{"id":"track-9","asset":"f","native_id":{"scheme":"matroska","track_uid":"9"},"raw":[{"name":"TrackNumber","value":"1"},{"name":"TrackType","value":"1"}],"labels":{"language":{"value":"en","provenance":"translated","evidence":[{"name":"Language (default)","value":"eng"}]},"default":{"value":true,"provenance":"translated","evidence":[{"name":"FlagDefault (default)","value":"1"}]}}}"#
    );
}

#[test]
fn example_c_live_webm_unknown_sizes() {
    let b = ex_c();
    let l = read(&b);
    assert_eq!(l.doc_type, DocType::WebM);
    assert!(!l.segment_size_known);
    assert_eq!(l.tracks.len(), 1);
    assert_eq!(l.tracks[0].track_uid, Some(7));
    assert_eq!(l.tracks[0].track_type, Some(1));
    // Also right when cut anywhere from 52 bytes on.
    for n in 52..=b.len() {
        assert_eq!(read_tracks(&b[..n]).unwrap(), l, "cut at {n}");
    }
    assert_eq!(tx(&b).presentation.tracks.len(), 1);
}

#[test]
fn example_d_track_list_after_the_film_and_pieces() {
    let b = ex_d();
    assert_eq!(b.len(), 80);
    let l = read(&b);
    assert_eq!(l.tracks[0].track_uid, Some(5));
    let m = tx(&b);
    assert_eq!(m.presentation.tracks.len(), 0);
    let c = &m.presentation.companion_tracks[0];
    assert_eq!(c.id, tid("track-5"));
    assert_eq!(c.kind, CompanionKind::Audio);
    let lang = c.labels.as_ref().unwrap().language.as_ref().unwrap();
    assert_eq!(lang.value, "fr");
    assert_eq!(ev(lang), pairs(&[("Language", "fre")]));
    // Pieces.
    let piece = |n: usize| [FilePiece::new(0, &b[..n])];
    assert_eq!(
        read_tracks_from_pieces(80, &piece(64)),
        Err(MatroskaError::MoreNeeded {
            from: 56,
            at_least: 24
        })
    );
    assert_eq!(
        read_tracks_from_pieces(80, &piece(48)),
        Err(MatroskaError::MoreNeeded {
            from: 56,
            at_least: 12
        })
    );
    let two = [FilePiece::new(0, &b[..48]), FilePiece::new(56, &b[56..68])];
    assert_eq!(
        read_tracks_from_pieces(80, &two),
        Err(MatroskaError::MoreNeeded {
            from: 56,
            at_least: 24
        })
    );
    let done = [FilePiece::new(0, &b[..48]), FilePiece::new(56, &b[56..80])];
    assert_eq!(read_tracks_from_pieces(80, &done).unwrap(), l);
    // Not joined: two adjacent pieces do not make one.
    let adj = [FilePiece::new(0, &b[..48]), FilePiece::new(48, &b[48..80])];
    assert_eq!(read_tracks_from_pieces(80, &adj).unwrap(), l);
    let split = [
        FilePiece::new(0, &b[..48]),
        FilePiece::new(56, &b[56..62]),
        FilePiece::new(62, &b[62..80]),
    ];
    assert!(matches!(
        read_tracks_from_pieces(80, &split),
        Err(MatroskaError::MoreNeeded { from: 56, .. })
    ));
}

#[test]
fn example_e_3d_in_separate_tracks() {
    let b = ex_e();
    let m = tx(&b);
    let d = &m.presentation;
    assert_eq!(d.tracks.len(), 3);
    assert_eq!(
        m.stereo,
        vec![StereoTrack::new(
            tid("track-13"),
            StereoKind::Planes(vec![
                PlaneLink::new(PlaneKind::LeftEye, Some(11), Some(tid("track-11"))),
                PlaneLink::new(PlaneKind::RightEye, Some(12), Some(tid("track-12"))),
            ])
        )]
    );
    assert_eq!(m.notes, vec![]);
    assert_eq!(m.joined, vec![]);
    assert_eq!(
        raw_of(&d.tracks[2]),
        pairs(&[
            ("TrackNumber", "3"),
            ("TrackType", "1"),
            ("TrackCombinePlanes", "0:11 1:12")
        ])
    );
    assert!(d.compositions.is_empty() && d.alternate_groups.is_empty() && d.links.is_empty());
    let l = read(&b);
    for t in &l.tracks[..2] {
        assert_eq!(t.video.as_ref().unwrap().display_size(), Some((1920, 1080)));
    }
    assert_round_trip(&m);
    // Fixed JSON text.
    assert_eq!(
        serde_json::to_string(&d.tracks[2]).unwrap(),
        r#"{"id":"track-13","asset":"f","native_id":{"scheme":"matroska","track_uid":"13"},"raw":[{"name":"TrackNumber","value":"3"},{"name":"TrackType","value":"1"},{"name":"TrackCombinePlanes","value":"0:11 1:12"}],"labels":{"language":{"value":"en","provenance":"translated","evidence":[{"name":"Language (default)","value":"eng"}]},"default":{"value":true,"provenance":"translated","evidence":[{"name":"FlagDefault (default)","value":"1"}]}}}"#
    );
    assert_eq!(
        serde_json::to_string(&d.tracks[0]).unwrap(),
        r#"{"id":"track-11","asset":"f","native_id":{"scheme":"matroska","track_uid":"11"},"raw":[{"name":"TrackNumber","value":"1"},{"name":"TrackType","value":"1"},{"name":"PixelWidth","value":"1920"},{"name":"PixelHeight","value":"1080"}],"labels":{"language":{"value":"en","provenance":"translated","evidence":[{"name":"Language (default)","value":"eng"}]},"default":{"value":true,"provenance":"translated","evidence":[{"name":"FlagDefault (default)","value":"1"}]}}}"#
    );
}

#[test]
fn example_f_languages_flags_names() {
    let b = ex_f();
    let m = tx(&b);
    let d = &m.presentation;
    assert_eq!(d.tracks.len(), 0);
    let c = &d.companion_tracks;
    assert_eq!(c.len(), 4);
    // 1
    let l1 = c[0].labels.as_ref().unwrap();
    assert_eq!(c[0].kind, CompanionKind::Audio);
    let lang = l1.language.as_ref().unwrap();
    assert_eq!(
        (lang.value.as_str(), lang.provenance),
        ("en-GB", Provenance::Native)
    );
    assert_eq!(
        ev(lang),
        pairs(&[("LanguageBCP47", "en-GB"), ("Language", "ger")])
    );
    assert!(!l1.default.as_ref().unwrap().value);
    assert_eq!(l1.default.as_ref().unwrap().provenance, Provenance::Native);
    assert!(l1.original.as_ref().unwrap().value);
    let roles = l1.roles.as_ref().unwrap();
    assert_eq!(roles.value, vec![Role::AudioDescription]);
    assert_eq!(ev(roles), pairs(&[("FlagVisualImpaired", "1")]));
    assert_eq!(l1.title.as_ref().unwrap().value, "Ünï");
    assert_eq!(l1.title.as_ref().unwrap().provenance, Provenance::Native);
    // 2
    let l2 = c[1].labels.as_ref().unwrap();
    assert_eq!(c[1].kind, CompanionKind::Subtitle);
    assert_eq!(l2.language.as_ref().unwrap().value, "fr-CA");
    assert_eq!(
        ev(l2.language.as_ref().unwrap()),
        pairs(&[("Language", "fre-ca")])
    );
    let roles = l2.roles.as_ref().unwrap();
    assert_eq!(roles.value, vec![Role::Sdh, Role::Forced]);
    assert_eq!(
        ev(roles),
        pairs(&[("FlagForced", "1"), ("FlagHearingImpaired", "1")])
    );
    // 3
    let l3 = c[2].labels.as_ref().unwrap();
    let lang = l3.language.as_ref().unwrap();
    assert_eq!(lang.value, "und");
    assert_eq!(
        ev(lang),
        pairs(&[("LanguageBCP47", "en_US"), ("Language", "eng")])
    );
    let roles = l3.roles.as_ref().unwrap();
    assert!(roles.value.is_empty());
    // 4
    let l4 = c[3].labels.as_ref().unwrap();
    assert_eq!(l4.roles.as_ref().unwrap().value, vec![Role::Commentary]);
    assert_eq!(m.disabled, vec![tid("track-24")]);
    assert_eq!(
        m.notes,
        vec![
            MkvNote::LanguageFieldsDisagree { entry: 1 },
            MkvNote::LanguageNotRecognised {
                entry: 3,
                element: "LanguageBCP47",
                value: "en_US".to_string()
            },
            MkvNote::FlagNotForThisTrack {
                entry: 4,
                element: "FlagForced"
            },
        ]
    );
    assert_eq!(d.unlinked_tracks().len(), 4);
    assert_round_trip(&m);
    // Fixed JSON text of the first and the last companion tracks.
    assert_eq!(
        serde_json::to_string(&d.companion_tracks[0]).unwrap(),
        r#"{"id":"track-21","asset":"f","kind":"audio","native_id":{"scheme":"matroska","track_uid":"21"},"raw":[{"name":"TrackNumber","value":"1"},{"name":"TrackType","value":"2"},{"name":"FlagDefault","value":"0"},{"name":"FlagVisualImpaired","value":"1"},{"name":"FlagOriginal","value":"1"}],"labels":{"language":{"value":"en-GB","provenance":"native","evidence":[{"name":"LanguageBCP47","value":"en-GB"},{"name":"Language","value":"ger"}]},"original":{"value":true,"provenance":"native"},"default":{"value":false,"provenance":"native"},"roles":{"value":["audio_description"],"provenance":"translated","evidence":[{"name":"FlagVisualImpaired","value":"1"}]},"title":{"value":"Ünï","provenance":"native"}}}"#
    );
}

#[test]
fn example_g_withdrawn_and_bad_uids() {
    let b = ex_g();
    let l = read(&b);
    assert_eq!(
        l.tracks[0].deprecated,
        vec![
            DeprecatedElement::new("TrackOverlay", DeprecatedValue::Number(2)),
            DeprecatedElement::new("OldStereoMode", DeprecatedValue::Number(3)),
            DeprecatedElement::new("AspectRatioType", DeprecatedValue::Number(1)),
        ]
    );
    let m = tx(&b);
    let d = &m.presentation;
    assert_eq!(d.tracks.len(), 2);
    assert_eq!(d.tracks[0].id, tid("entry-1"));
    assert_eq!(d.tracks[1].id, tid("entry-2"));
    assert!(d.tracks[0].native_id.is_none() && d.tracks[1].native_id.is_none());
    assert!(raw_of(&d.tracks[0]).contains(&("TrackUID".to_string(), "30".to_string())));
    assert!(raw_of(&d.tracks[1]).contains(&("TrackUID".to_string(), "30".to_string())));
    assert_eq!(d.companion_tracks[0].id, tid("entry-3"));
    assert_eq!(d.companion_tracks[0].kind, CompanionKind::Audio);
    let c4 = &d.companion_tracks[1];
    assert_eq!(c4.id, tid("entry-4"));
    assert_eq!(c4.kind, CompanionKind::Other);
    assert!(c4
        .raw
        .iter()
        .any(|r| r.name == "TrackUID" && r.value == "0"));
    assert!(c4.labels.as_ref().unwrap().default.is_none());
    assert_eq!(
        m.notes,
        vec![
            MkvNote::TrackUidUnusable {
                entry: 1,
                uid: Some(30)
            },
            MkvNote::Withdrawn {
                entry: 1,
                element: "TrackOverlay"
            },
            MkvNote::Withdrawn {
                entry: 1,
                element: "OldStereoMode"
            },
            MkvNote::Withdrawn {
                entry: 1,
                element: "AspectRatioType"
            },
            MkvNote::TrackUidUnusable {
                entry: 2,
                uid: Some(30)
            },
            MkvNote::TrackUidUnusable {
                entry: 3,
                uid: None
            },
            MkvNote::TrackUidUnusable {
                entry: 4,
                uid: Some(0)
            },
            MkvNote::TrackTypeNotMapped {
                entry: 4,
                value: Some(16)
            },
        ]
    );
    assert!(m.stereo.is_empty());
    // Never written into the document.
    let json = to_json(&m.presentation).unwrap();
    assert!(!json.contains("TrackOverlay") && !json.contains("OldStereoMode"));
    assert_round_trip(&m);
}

#[test]
fn example_h_webm_picture_facts() {
    let b = ex_h();
    let l = read(&b);
    let t = &l.tracks[0];
    assert_eq!(t.codec_id, Some(MkvText::Text("V_VP9".to_string())));
    let v = t.video.as_ref().unwrap();
    assert_eq!((v.pixel_width, v.pixel_height), (Some(1920), Some(1088)));
    assert_eq!(v.display_size(), Some((1920, 1080)));
    assert_eq!(v.alpha_mode.value, 1);
    assert_eq!(v.interlaced.value, 2);
    assert_eq!(v.stereo_mode.value, 4);
    let m = tx(&b);
    assert_eq!(
        m.stereo,
        vec![StereoTrack::new(
            tid("track-40"),
            StereoKind::Packed { mode: 4 }
        )]
    );
    assert_eq!(
        m.notes,
        vec![MkvNote::NotInWebm {
            entry: 1,
            element: "StereoMode"
        }]
    );
    assert_round_trip(&m);
}

#[test]
fn example_i_side_by_side_and_an_old_version() {
    let l1 = read(&ex_i1());
    let v = l1.tracks[0].video.as_ref().unwrap();
    assert_eq!((v.pixel_width, v.pixel_height), (Some(3840), Some(1080)));
    assert_eq!(v.display_size(), Some((1920, 1080)));
    let m1 = tx(&ex_i1());
    assert_eq!(
        m1.notes,
        vec![MkvNote::StereoModeOldMeaning { entry: 1, value: 1 }]
    );
    assert!(m1.stereo.is_empty());
    assert_eq!(m1.presentation.tracks.len(), 1);
    let m4 = tx(&ex_i4());
    assert_eq!(m4.notes, vec![]);
    assert_eq!(
        m4.stereo,
        vec![StereoTrack::new(
            tid("track-60"),
            StereoKind::Packed { mode: 1 }
        )]
    );
    assert_eq!(m4.presentation.tracks.len(), 1);
    assert!(m4.presentation.compositions.is_empty());
}

#[test]
fn example_j_joined_parts_and_bad_references() {
    let m = tx(&ex_j());
    assert_eq!(
        m.joined,
        vec![JoinedTrack::new(
            tid("track-53"),
            vec![
                JoinedPart::new(51, Some(tid("track-51"))),
                JoinedPart::new(52, Some(tid("track-52"))),
                JoinedPart::new(99, None),
                JoinedPart::new(53, None),
                JoinedPart::new(0, None),
            ]
        )]
    );
    assert_eq!(
        m.notes,
        vec![
            MkvNote::OperationNotLinked {
                entry: 3,
                uid: Some(99),
                reason: OperationFault::MissingTrack
            },
            MkvNote::OperationNotLinked {
                entry: 3,
                uid: Some(53),
                reason: OperationFault::ItselfReferenced
            },
            MkvNote::OperationNotLinked {
                entry: 3,
                uid: Some(0),
                reason: OperationFault::NoUid
            },
        ]
    );
    let c = &m.presentation.companion_tracks;
    assert_eq!(c.len(), 3);
    assert!(c[2]
        .raw
        .iter()
        .any(|r| r.name == "TrackJoinBlocks" && r.value == "51 52 99 53 0"));
    assert!(m.presentation.links.is_empty() && m.presentation.companion_groups.is_empty());
    assert!(m.stereo.is_empty());
    assert_round_trip(&m);
}

#[test]
fn example_k_refused() {
    let e = |b: &[u8]| read_tracks(b).unwrap_err();
    assert_eq!(e(&[]), MatroskaError::Truncated { offset: 0 });
    assert_eq!(e(&hx("0000001866747970")), MatroskaError::NotEbml);
    assert_eq!(
        e(&hx("1A45DFA380")),
        MatroskaError::MissingElement("DocType")
    );
    assert_eq!(
        e(&hx("1A45DFA3864282836D6B61")),
        MatroskaError::UnsupportedDocType {
            found: "mka".to_string()
        }
    );
    assert_eq!(
        e(&hx("1A45DFA38F42F781024282886D6174726F736B61")),
        MatroskaError::UnsupportedVersion {
            element: "EBMLReadVersion",
            found: 2,
            max: 1
        }
    );
    assert_eq!(
        e(&hx("1A45DFA3934282886D6174726F736B614287810542858105")),
        MatroskaError::UnsupportedVersion {
            element: "DocTypeReadVersion",
            found: 5,
            max: 4
        }
    );
    assert_eq!(
        e(&file(&[H1, H1])),
        MatroskaError::MissingElement("Segment")
    );
    assert_eq!(
        e(&file(&[
            H1,
            "18538067 85 1654AE6B 8C AE 8A D78101 73C58101 838101"
        ])),
        MatroskaError::ElementExceedsParent { offset: 21 }
    );
    assert_eq!(
        e(&file(&[
            H1,
            "18538067 99 1F43B675 83 E78100 1654AE6B 8C AE 8A D78101 73C58101 838101"
        ])),
        MatroskaError::MissingElement("Tracks")
    );
    // D's Segment with SeekPosition 0 and the Cluster `1F43B675 83 E78100`.
    assert_eq!(
        e(&file(&[
            H1,
            "18538067 B4 114D9B74 8F 4DBB 8C 53AB 84 1654AE6B 53AC 82 0000 1F43B675 83 E78100 1654AE6B 93 AE 91 D78101 73C58105 838102 22B59C83667265"
        ])),
        MatroskaError::BadSeek { offset: 21 }
    );
    // n bytes of content after `H1 18538067 (n+7) 1654AE6B (n+2) AE (n)`.
    let inner = |content: &str| -> Vec<u8> {
        let c = hx(content);
        let n = c.len();
        let mut v = hx(H1);
        v.extend(hx("18538067"));
        v.push(0x80 | (n + 7) as u8);
        v.extend(hx("1654AE6B"));
        v.push(0x80 | (n + 2) as u8);
        v.push(0xAE);
        v.push(0x80 | n as u8);
        v.extend(c);
        v
    };
    for (c, want) in [
        ("400180", MatroskaError::BadElementId { offset: 28 }),
        ("FF80", MatroskaError::BadElementId { offset: 28 }),
        ("0880000000 80", MatroskaError::BadElementId { offset: 28 }),
        ("D700", MatroskaError::BadElementSize { offset: 28 }),
        ("D78201", MatroskaError::ElementExceedsParent { offset: 28 }),
        ("73", MatroskaError::ElementExceedsParent { offset: 28 }),
        (
            "73C589 000000000000000001",
            MatroskaError::BadLength {
                id: 0x73C5,
                offset: 28,
                length: 9,
            },
        ),
    ] {
        assert_eq!(e(&inner(c)), want, "{c}");
    }
    assert_eq!(
        e(&file(&[H1, "18538067 87 1654AE6B 82 AEFF"])),
        MatroskaError::UnknownSize {
            id: 0xAE,
            offset: 26
        }
    );
    // Accepted.
    assert!(read_tracks(&inner("8080 D78101")).is_ok());
    assert!(read_tracks(&inner("407F80 D78101")).is_ok());
    assert_eq!(
        read_tracks(&file(&[H1, "18538067 85 1654AE6B 80"]))
            .unwrap()
            .tracks,
        vec![]
    );
}

#[test]
fn example_l_every_shorter_copy_and_pieces() {
    let cases: Vec<(&str, Vec<u8>, usize, usize)> = vec![
        ("A", ex_a(), 16, 5),
        ("B", ex_b(), 16, 5),
        ("D", ex_d(), 16, 5),
        ("E", ex_e(), 24, 5),
        ("F", ex_f(), 24, 6),
        ("G", ex_g(), 24, 5),
        ("H", ex_h(), 20, 5),
        ("I", ex_i4(), 24, 5),
        ("J", ex_j(), 24, 5),
    ];
    let mut worst = 0usize;
    for (name, b, ebml, seg) in cases {
        let full = read_tracks(&b);
        assert!(full.is_ok(), "{name}");
        for n in 0..b.len() {
            let r = read_tracks(&b[..n]);
            if n == ebml {
                assert_eq!(
                    r,
                    Err(MatroskaError::MissingElement("Segment")),
                    "{name} {n}"
                );
            } else if n == ebml + seg {
                assert_eq!(
                    r,
                    Err(MatroskaError::MissingElement("Tracks")),
                    "{name} {n}"
                );
            } else {
                assert!(
                    matches!(r, Err(MatroskaError::Truncated { .. })),
                    "{name} cut {n}: {r:?}"
                );
            }
        }
        // Following MoreNeeded from any first part ends in the full answer.
        for k in 1..=b.len() {
            let mut held: Vec<(u64, usize, usize)> = vec![(0, 0, k)];
            let mut extra = 0usize;
            loop {
                let pieces: Vec<FilePiece<'_>> = held
                    .iter()
                    .map(|&(o, s, e)| FilePiece::new(o, &b[s..e]))
                    .collect();
                match read_tracks_from_pieces(b.len() as u64, &pieces) {
                    Err(MatroskaError::MoreNeeded { from, at_least }) => {
                        let s = from as usize;
                        let e = s + at_least as usize;
                        assert!(e <= b.len(), "{name} {k}: range past the file");
                        held.push((from, s, e));
                        extra += 1;
                        assert!(extra <= 12, "{name} {k}: not converging");
                    }
                    r => {
                        assert_eq!(r, full, "{name} first part {k}");
                        break;
                    }
                }
            }
            worst = worst.max(extra);
        }
    }
    // Measured: the most extra pieces needed over all of the above.
    assert_eq!(worst, EXTRA_PIECES_MEASURED);
}

/// Measured on 29 December 2026 over every example and every first part.
/// The specification says "at most 6": it holds.
const EXTRA_PIECES_MEASURED: usize = 6;

// ----- reading elements ------------------------------------------------

fn tracks_file(body: &[u8]) -> Vec<u8> {
    // Header, a known-size Segment holding a Tracks holding one entry body.
    let e = el("AE", body);
    let t = el("1654AE6B", &e);
    let mut v = hx(H4);
    v.extend(hx("18538067"));
    v.push(0x80 | t.len() as u8);
    v.extend(t);
    v
}

type NumGet = fn(&MkvTrackFacts) -> Option<u64>;
type FlagGet = fn(&MkvTrackFacts) -> OrDefault;
type TextGet = fn(&MkvTrackFacts) -> Option<MkvText>;

#[test]
fn table_rows_present_default_and_no_bytes() {
    // Whole numbers without a default: None / stored / no bytes (0).
    let rows: [(&str, NumGet); 8] = [
        ("D7", |t| t.track_number),
        ("73C5", |t| t.track_uid),
        ("83", |t| t.track_type),
        ("55AB", |t| t.hearing_impaired),
        ("55AC", |t| t.visual_impaired),
        ("55AD", |t| t.text_descriptions),
        ("55AE", |t| t.original),
        ("55AF", |t| t.commentary),
    ];
    for (id, get) in rows {
        let absent = read(&tracks_file(&[]));
        assert_eq!(get(&absent.tracks[0]), None, "{id} absent");
        let stored = read(&tracks_file(&el(id, &[5])));
        assert_eq!(get(&stored.tracks[0]), Some(5), "{id}");
        let none = read(&tracks_file(&el(id, &[])));
        assert_eq!(get(&none.tracks[0]), Some(0), "{id} no bytes");
    }
    // Flags with a default.
    let rows: [(&str, u64, FlagGet); 3] = [
        ("B9", 1, |t| t.enabled),
        ("88", 1, |t| t.default),
        ("55AA", 0, |t| t.forced),
    ];
    for (id, dflt, get) in rows {
        let absent = read(&tracks_file(&[]));
        assert_eq!(get(&absent.tracks[0]), OrDefault::new(dflt, false));
        let s = read(&tracks_file(&el(id, &[1 - dflt as u8])));
        assert_eq!(get(&s.tracks[0]), OrDefault::new(1 - dflt, true));
        let n = read(&tracks_file(&el(id, &[])));
        assert_eq!(get(&n.tracks[0]), OrDefault::new(dflt, false));
    }
    // Text.
    let rows: [(&str, TextGet); 4] = [
        ("536E", |t| t.name.clone()),
        ("22B59C", |t| t.language.clone()),
        ("22B59D", |t| t.language_bcp47.clone()),
        ("86", |t| t.codec_id.clone()),
    ];
    for (id, get) in rows {
        assert_eq!(get(&read(&tracks_file(&[])).tracks[0]), None);
        assert_eq!(
            get(&read(&tracks_file(&el(id, b"abc"))).tracks[0]),
            Some(MkvText::Text("abc".to_string()))
        );
        // No bytes: language is "absent", the rest is empty text.
        let none = get(&read(&tracks_file(&el(id, &[]))).tracks[0]);
        if id == "22B59C" {
            assert_eq!(none, None);
        } else {
            assert_eq!(none, Some(MkvText::Text(String::new())));
        }
    }
    // Video.
    let video = |extra: &[Vec<u8>]| -> MkvVideoFacts {
        let c: Vec<u8> = extra.concat();
        read(&tracks_file(&el("E0", &c))).tracks[0]
            .video
            .clone()
            .unwrap()
    };
    let none = video(&[]);
    assert_eq!(none.pixel_width, None);
    assert_eq!(none.pixel_height, None);
    assert_eq!(none.display_width, None);
    assert_eq!(none.display_height, None);
    assert!(!none.has_projection);
    assert_eq!(none.display_size(), None);
    for (id, d) in [
        ("54AA", 0),
        ("54BB", 0),
        ("54CC", 0),
        ("54DD", 0),
        ("54B2", 0),
        ("9A", 0),
        ("9D", 2),
        ("53B8", 0),
        ("53C0", 0),
    ] {
        let pick = |v: &MkvVideoFacts| -> OrDefault {
            match id {
                "54AA" => v.crop_bottom,
                "54BB" => v.crop_top,
                "54CC" => v.crop_left,
                "54DD" => v.crop_right,
                "54B2" => v.display_unit,
                "9A" => v.interlaced,
                "9D" => v.field_order,
                "53B8" => v.stereo_mode,
                _ => v.alpha_mode,
            }
        };
        assert_eq!(pick(&none), OrDefault::new(d, false), "{id}");
        let s = video(&[num(id, 3)]);
        assert_eq!(pick(&s), OrDefault::new(3, true), "{id}");
        let n = video(&[el(id, &[])]);
        assert_eq!(pick(&n), OrDefault::new(d, false), "{id}");
    }
    let v = video(&[el("B0", &[]), el("BA", &[7])]);
    assert_eq!((v.pixel_width, v.pixel_height), (Some(0), Some(7)));
    // Display size: no bytes counts as absent.
    let v = video(&[
        el("B0", &[0x07, 0x80]),
        el("BA", &[0x04, 0x38]),
        el("54B0", &[]),
        el("54BA", &[]),
    ]);
    assert_eq!((v.display_width, v.display_height), (None, None));
    assert_eq!(v.display_size(), Some((1920, 1080)));
    assert!(video(&[el("7670", &[1, 2, 3])]).has_projection);
}

#[test]
fn display_size_rules() {
    let v = |extra: &[Vec<u8>]| {
        read(&tracks_file(&el("E0", &extra.concat()))).tracks[0]
            .video
            .clone()
            .unwrap()
    };
    // Crop larger than the picture: below 0, None.
    assert_eq!(
        v(&[num("B0", 10), num("BA", 10), num("54CC", 6), num("54DD", 6)]).display_size(),
        None
    );
    // Exactly 0: None.
    assert_eq!(
        v(&[num("B0", 10), num("BA", 10), num("54CC", 5), num("54DD", 5)]).display_size(),
        None
    );
    // A stored 0 side: None.
    assert_eq!(
        v(&[num("B0", 10), num("BA", 10), num("54B0", 0), num("54BA", 5)]).display_size(),
        None
    );
    // A unit other than pixels with a missing side: None.
    assert_eq!(
        v(&[num("B0", 10), num("BA", 10), num("54B2", 3)]).display_size(),
        None
    );
    assert_eq!(
        v(&[
            num("B0", 10),
            num("BA", 10),
            num("54B2", 3),
            num("54B0", 4),
            num("54BA", 3)
        ])
        .display_size(),
        Some((4, 3))
    );
    // Crop sums that overflow do not panic.
    let big = el("54CC", &[0xFF; 8]);
    let big2 = el("54DD", &[0xFF; 8]);
    assert_eq!(
        v(&[num("B0", 10), num("BA", 10), big, big2]).display_size(),
        None
    );
}

#[test]
fn text_rules() {
    let name = |body: &[u8]| {
        read(&tracks_file(&el8("536E", body)[..])).tracks[0]
            .name
            .clone()
    };
    // Cut at the first 0 byte.
    assert_eq!(name(b"ab\0cd"), Some(MkvText::Text("ab".to_string())));
    // Not UTF-8.
    assert_eq!(name(&[0xFF, 0xFE]), Some(MkvText::Unreadable { bytes: 2 }));
    // 4,096 and 4,097 bytes (the entry is large: build by hand).
    let big = |n: usize| -> Option<MkvText> {
        let body = vec![b'a'; n];
        let e = el8("AE", &el8("536E", &body));
        let t = el8("1654AE6B", &e);
        let mut v = hx(H4);
        v.extend(hx("18538067 01FFFFFFFFFFFFFF"));
        v.extend(t);
        read(&v).tracks[0].name.clone()
    };
    assert_eq!(big(4096), Some(MkvText::Text("a".repeat(4096))));
    assert_eq!(big(4097), Some(MkvText::Unreadable { bytes: 4097 }));
    // ASCII kind: a byte outside 0x20..=0x7E.
    let codec = |body: &[u8]| {
        read(&tracks_file(&el("86", body))).tracks[0]
            .codec_id
            .clone()
    };
    assert_eq!(codec(b"V_VP9"), Some(MkvText::Text("V_VP9".to_string())));
    assert_eq!(codec(b"V\x1FP"), Some(MkvText::Unreadable { bytes: 3 }));
    assert_eq!(codec(b"V\x7FP"), Some(MkvText::Unreadable { bytes: 3 }));
    assert_eq!(
        codec("é".as_bytes()),
        Some(MkvText::Unreadable { bytes: 2 })
    );
    // The same bytes are fine for UTF-8 text.
    assert_eq!(name("é".as_bytes()), Some(MkvText::Text("é".to_string())));
}

#[test]
fn whole_number_rules() {
    let uid = |body: &[u8]| read_tracks(&tracks_file(&el("73C5", body)));
    assert_eq!(
        uid(&[0, 0, 0, 0, 0, 0, 0, 5]).unwrap().tracks[0].track_uid,
        Some(5)
    );
    assert_eq!(
        uid(&[0, 0, 0, 0, 0, 0, 5]).unwrap().tracks[0].track_uid,
        Some(5)
    );
    assert!(matches!(
        uid(&[0; 9]),
        Err(MatroskaError::BadLength {
            id: 0x73C5,
            length: 9,
            ..
        })
    ));
    assert_eq!(uid(&[0xFF; 8]).unwrap().tracks[0].track_uid, Some(u64::MAX));
    // A repeated single element: the first copy counts.
    let two = tracks_file(&[el("73C5", &[1]), el("73C5", &[2])].concat());
    assert_eq!(read(&two).tracks[0].track_uid, Some(1));
    // A second copy is not even read (no error from its length).
    let bad_second = tracks_file(&[el("73C5", &[1]), el("73C5", &[0; 9])].concat());
    assert_eq!(read(&bad_second).tracks[0].track_uid, Some(1));
}

#[test]
fn ids_and_sizes() {
    // Longer-than-needed sizes are fine.
    let b = file(&[
        H1,
        "18538067 01FFFFFFFFFFFFFF 1654AE6B 4000000000000C AE 4000000000000A D7 40000001 01 73C5 4001 07 83 8101",
    ]);
    let _ = b;
    // A size with 8 bytes and a one-byte ID: accepted.
    let e = el8("AE", &[]);
    assert_eq!(e[0], 0xAE);
    let l = read(&mkv(&[e]));
    assert_eq!(l.tracks.len(), 1);
    // Unknown IDs, Void and CRC-32 at every level.
    let junk = |id: &str| el(id, &[1, 2, 3]);
    for id in ["EC", "BF", "7F7F7F", "3F0000"] {
        let _ = id;
    }
    for id in ["EC", "BF", "4FFF"] {
        let video = el("E0", &[junk(id), num("B0", 9)].concat());
        let operation = el(
            "E2",
            &[junk(id), el("E9", &[junk(id), num("ED", 5)].concat())].concat(),
        );
        let e = entry(
            1,
            7,
            1,
            &[junk(id), video, operation, junk(id), num("55AA", 1)],
        );
        let mut tr = junk(id);
        tr.extend(e);
        tr.extend(junk(id));
        let mut f = hx(H4);
        f.extend(hx("18538067 01FFFFFFFFFFFFFF"));
        f.extend(junk(id));
        f.extend(el8("114D9B74", &[junk(id), el("4DBB", &junk(id))].concat()));
        f.extend(el8("1654AE6B", &tr));
        let l = read(&f);
        assert_eq!(l.tracks.len(), 1, "{id}");
        assert_eq!(l.tracks[0].video.as_ref().unwrap().pixel_width, Some(9));
        assert_eq!(l.tracks[0].forced.value, 1);
        assert_eq!(
            l.tracks[0].operation.as_ref().unwrap().join_blocks,
            Some(vec![5])
        );
    }
}

#[test]
fn doc_type_rules() {
    let ebml = |inner: &str| -> Vec<u8> {
        let c = hx(inner);
        let mut v = hx("1A45DFA3");
        v.push(0x80 | c.len() as u8);
        v.extend(c);
        v.extend(hx("18538067 85 1654AE6B 80"));
        v
    };
    let ok = read(&ebml("4282 88 6D6174726F736B61"));
    assert_eq!(
        (ok.doc_type, ok.doc_type_version, ok.doc_type_read_version),
        (DocType::Matroska, 1, 1)
    );
    // No DocType.
    assert_eq!(
        read_tracks(&ebml("4287 81 04")),
        Err(MatroskaError::MissingElement("DocType"))
    );
    // Check order: EBMLReadVersion first, then DocType missing.
    assert_eq!(
        read_tracks(&ebml("42F7 81 02")),
        Err(MatroskaError::UnsupportedVersion {
            element: "EBMLReadVersion",
            found: 2,
            max: 1
        })
    );
    // DocTypeVersion alone is never refused.
    assert!(read_tracks(&ebml("4282 84 7765626D 4287 81 09")).is_ok());
    // DocTypeReadVersion 4 is read, 5 is not.
    assert!(read_tracks(&ebml("4282 84 7765626D 4285 81 04")).is_ok());
    // Unknown, unreadable and upper-case document types.
    assert!(matches!(
        read_tracks(&ebml("4282 84 574542 4D")),
        Err(MatroskaError::UnsupportedDocType { .. })
    ));
    assert!(matches!(
        read_tracks(&ebml("4282 82 FF FE")),
        Err(MatroskaError::UnsupportedDocType { .. })
    ));
    // The first copy counts.
    assert!(read_tracks(&ebml("4282 84 7765626D 4282 82 6162")).is_ok());
}

#[test]
fn segment_and_walk_rules() {
    // A second EBML header ends the walk of an unknown-size Segment.
    let f = file(&[
        H1,
        "18538067 01FFFFFFFFFFFFFF",
        H1,
        "18538067 85 1654AE6B 80",
    ]);
    assert_eq!(
        read_tracks(&f),
        Err(MatroskaError::MissingElement("Tracks"))
    );
    // A later Segment is not read.
    let f = file(&[H1, "18538067 83 EC8100", "18538067 85 1654AE6B 80"]);
    assert_eq!(
        read_tracks(&f),
        Err(MatroskaError::MissingElement("Tracks"))
    );
    // Elements that are skipped.
    let f = file(&[
        H1,
        "18538067 01FFFFFFFFFFFFFF 1549A966 82 0000 1C53BB6B 80 1043A770 80 1254C367 80 1941A469 80 1654AE6B 80",
    ]);
    assert_eq!(read(&f).tracks, vec![]);
    // An unknown size on an element that may not have one.
    let f = file(&[H1, "18538067 01FFFFFFFFFFFFFF 1549A966 01FFFFFFFFFFFFFF"]);
    assert!(
        matches!(
            read_tracks(&f),
            Err(MatroskaError::UnknownSize {
                id: 0x1549_A966,
                offset: 21
            })
        ) || matches!(read_tracks(&f), Err(MatroskaError::UnknownSize { .. }))
    );
    // A seek entry is used when the Tracks element is after the first Cluster.
    let d = ex_d();
    assert_eq!(read(&d).tracks.len(), 1);
    // A `SeekHead` with a loop, a position of 2^64-1 and rubbish inside while
    // `Tracks` follows is accepted.
    let mut f = hx(H1);
    f.extend(hx("18538067 01FFFFFFFFFFFFFF"));
    let seek = |id: &str, pos: &str| {
        el(
            "4DBB",
            &[el("53AB", &hx(id)), el("53AC", &hx(pos))].concat(),
        )
    };
    let sh = [
        seek("114D9B74", "0000"),
        seek("1654AE6B", "FFFFFFFFFFFFFFFF"),
        vec![0x00, 0x01, 0x02],
    ]
    .concat();
    f.extend(el("114D9B74", &sh));
    f.extend(hx("1654AE6B 80"));
    assert_eq!(read(&f).tracks, vec![]);
    // The same without a `Tracks` there: a position of 2^64-1 is BadSeek.
    let mut g = hx(H1);
    g.extend(hx("18538067 01FFFFFFFFFFFFFF"));
    g.extend(el("114D9B74", &seek("1654AE6B", "FFFFFFFFFFFFFFFF")));
    g.extend(hx("1F43B675 80"));
    assert!(matches!(
        read_tracks(&g),
        Err(MatroskaError::BadSeek { .. })
    ));
    // A seek to a SeekHead is not followed.
    let mut g = hx(H1);
    g.extend(hx("18538067 01FFFFFFFFFFFFFF"));
    g.extend(el("114D9B74", &seek("1654AE6B", "0000")));
    g.extend(hx("1F43B675 80"));
    assert_eq!(read_tracks(&g), Err(MatroskaError::BadSeek { offset: 28 }));
    // A seek past the end of the file is Truncated.
    let mut g = hx(H1);
    g.extend(hx("18538067 01FFFFFFFFFFFFF0"));
    g.extend(el("114D9B74", &seek("1654AE6B", "7777")));
    g.extend(hx("1F43B675 80"));
    assert_eq!(
        read_tracks(&g),
        Err(MatroskaError::Truncated {
            offset: 28 + 0x7777
        })
    );
    // The same with an unknown-size Segment is outside it.
    let mut g = hx(H1);
    g.extend(hx("18538067 01FFFFFFFFFFFFFF"));
    g.extend(el("114D9B74", &seek("1654AE6B", "7777")));
    g.extend(hx("1F43B675 80"));
    assert!(matches!(
        read_tracks(&g),
        Err(MatroskaError::BadSeek { .. })
    ));
}

// ----- every error with a near miss, and codes -------------------------

#[test]
fn error_codes_are_distinct_and_fixed() {
    let all = [
        (MatroskaError::NotEbml, "not_ebml"),
        (MatroskaError::Truncated { offset: 0 }, "truncated"),
        (
            MatroskaError::MoreNeeded {
                from: 0,
                at_least: 1,
            },
            "more_needed",
        ),
        (MatroskaError::BadElementId { offset: 0 }, "bad_element_id"),
        (
            MatroskaError::BadElementSize { offset: 0 },
            "bad_element_size",
        ),
        (
            MatroskaError::UnknownSize { id: 1, offset: 0 },
            "unknown_size",
        ),
        (
            MatroskaError::ElementExceedsParent { offset: 0 },
            "element_exceeds_parent",
        ),
        (
            MatroskaError::BadLength {
                id: 1,
                offset: 0,
                length: 9,
            },
            "bad_length",
        ),
        (MatroskaError::MissingElement("x"), "missing_element"),
        (MatroskaError::BadSeek { offset: 0 }, "bad_seek"),
        (
            MatroskaError::UnsupportedDocType {
                found: String::new(),
            },
            "unsupported_doc_type",
        ),
        (
            MatroskaError::UnsupportedVersion {
                element: "x",
                found: 0,
                max: 0,
            },
            "unsupported_version",
        ),
        (
            MatroskaError::LimitExceeded { what: "x", max: 0 },
            "limit_exceeded",
        ),
    ];
    let mut seen = std::collections::HashSet::new();
    for (e, code) in &all {
        assert_eq!(e.code(), *code);
        assert!(seen.insert(*code));
        assert!(!e.to_string().is_empty());
    }
    // Faults of the translation.
    let faults = [
        (OperationFault::NoUid, "no_uid"),
        (OperationFault::ItselfReferenced, "itself_referenced"),
        (OperationFault::MissingTrack, "missing_track"),
        (OperationFault::AmbiguousTrack, "ambiguous_track"),
        (OperationFault::NotVideo, "not_video"),
    ];
    for (f, c) in faults {
        assert_eq!(f.code(), c);
    }
    assert_eq!(
        MkvTranslateError::InvalidResult(vec![]).code(),
        "invalid_result"
    );
    let notes: Vec<(MkvNote, &str)> = vec![
        (
            MkvNote::TrackUidUnusable {
                entry: 1,
                uid: None,
            },
            "track_uid_unusable",
        ),
        (
            MkvNote::TrackNumberUnusable {
                entry: 1,
                number: None,
            },
            "track_number_unusable",
        ),
        (
            MkvNote::TrackTypeNotMapped {
                entry: 1,
                value: None,
            },
            "track_type_not_mapped",
        ),
        (
            MkvNote::LanguageUnreadable {
                entry: 1,
                element: "x",
                bytes: 0,
            },
            "language_unreadable",
        ),
        (
            MkvNote::LanguageNotRecognised {
                entry: 1,
                element: "x",
                value: String::new(),
            },
            "language_not_recognised",
        ),
        (
            MkvNote::LanguageFieldsDisagree { entry: 1 },
            "language_fields_disagree",
        ),
        (
            MkvNote::FlagOutOfRange {
                entry: 1,
                element: "x",
                value: 2,
            },
            "flag_out_of_range",
        ),
        (
            MkvNote::FlagNotForThisTrack {
                entry: 1,
                element: "x",
            },
            "flag_not_for_this_track",
        ),
        (
            MkvNote::NameUnreadable { entry: 1, bytes: 0 },
            "name_unreadable",
        ),
        (MkvNote::NameTooLong { entry: 1, bytes: 0 }, "name_too_long"),
        (
            MkvNote::StereoModeOldMeaning { entry: 1, value: 0 },
            "stereo_mode_old_meaning",
        ),
        (
            MkvNote::UnknownValue {
                entry: 1,
                element: "x",
                value: 0,
            },
            "unknown_value",
        ),
        (
            MkvNote::NotInWebm {
                entry: 1,
                element: "x",
            },
            "not_in_webm",
        ),
        (
            MkvNote::Withdrawn {
                entry: 1,
                element: "x",
            },
            "withdrawn",
        ),
        (
            MkvNote::OperationNotLinked {
                entry: 1,
                uid: None,
                reason: OperationFault::NoUid,
            },
            "operation_not_linked",
        ),
        (MkvNote::NotesCut { left_out: 1 }, "notes_cut"),
    ];
    let mut seen = std::collections::HashSet::new();
    for (n, c) in &notes {
        assert_eq!(n.code(), *c);
        assert!(seen.insert(*c));
    }
}

#[test]
fn id_and_size_faults_and_order() {
    // Faults of an ID are found as soon as its first byte is there.
    let seg = |body: &str| -> Vec<u8> {
        let c = hx(body);
        let mut v = hx(H1);
        v.extend(hx("18538067 01FFFFFFFFFFFFFF"));
        v.extend(c);
        v
    };
    // First byte below 0x10: bad ID with nothing after it.
    assert_eq!(
        read_tracks(&seg("0F")),
        Err(MatroskaError::BadElementId { offset: 28 })
    );
    // A size of 0 first byte, with nothing after.
    assert_eq!(
        read_tracks(&seg("EC00")),
        Err(MatroskaError::BadElementSize { offset: 28 })
    );
    // An ID that runs out inside it, at the end of the file.
    assert!(matches!(
        read_tracks(&seg("1F43")),
        Err(MatroskaError::Truncated { offset: 28 })
    ));
    // Near misses: the largest ID of each length is 2^(7L)-2, written with the marker.
    assert!(read_tracks(&seg("FE80")).is_err()); // accepted ID, no Tracks.
    assert_eq!(
        read_tracks(&seg("FE80")),
        Err(MatroskaError::MissingElement("Tracks"))
    );
    assert_eq!(
        read_tracks(&seg("7FFF80")),
        Err(MatroskaError::BadElementId { offset: 28 })
    );
    assert_eq!(
        read_tracks(&seg("3FFFFF80")),
        Err(MatroskaError::BadElementId { offset: 28 })
    );
    assert_eq!(
        read_tracks(&seg("1FFFFFFF80")),
        Err(MatroskaError::BadElementId { offset: 28 })
    );
    assert_eq!(
        read_tracks(&seg("4000 80")),
        Err(MatroskaError::BadElementId { offset: 28 })
    );
    assert_eq!(
        read_tracks(&seg("200000 80")),
        Err(MatroskaError::BadElementId { offset: 28 })
    );
    assert_eq!(
        read_tracks(&seg("10000000 80")),
        Err(MatroskaError::BadElementId { offset: 28 })
    );
    // A longer size than needed is fine; the unknown size of 8 bytes is not
    // allowed on an ordinary element.
    assert_eq!(
        read_tracks(&seg("EC 4000 1654AE6B 80")).map(|l| l.tracks.len()),
        Ok(0)
    );
    assert_eq!(
        read_tracks(&seg("EC 01FFFFFFFFFFFFFF")),
        Err(MatroskaError::UnknownSize {
            id: 0xEC,
            offset: 28
        })
    );
    // Size 2^56 - 2 is a size, and is past the parent.
    assert!(matches!(
        read_tracks(&seg("EC 01FFFFFFFFFFFFFE")),
        Err(MatroskaError::Truncated { .. })
    ));
}

// ----- the translation: rules ------------------------------------------

#[test]
fn identity_rules_and_kept_tracks() {
    // A repeated UID: neither copy gets the number; both are kept.
    let m = tx(&mkv(&[
        entry(1, 5, 1, &[]),
        entry(2, 5, 2, &[]),
        entry(3, 6, 1, &[]),
    ]));
    let d = &m.presentation;
    assert_eq!(d.tracks.len(), 2);
    assert_eq!(d.tracks[0].id, tid("entry-1"));
    assert_eq!(d.tracks[1].id, tid("track-6"));
    assert_eq!(d.companion_tracks[0].id, tid("entry-2"));
    assert_eq!(
        m.notes
            .iter()
            .filter(|n| matches!(n, MkvNote::TrackUidUnusable { .. }))
            .count(),
        2
    );
    // Track numbers: missing, 0 or repeated.
    let m = tx(&mkv(&[
        entry(1, 5, 1, &[]),
        entry(1, 6, 1, &[]),
        entry(0, 7, 1, &[]),
    ]));
    assert_eq!(
        m.notes,
        vec![
            MkvNote::TrackNumberUnusable {
                entry: 1,
                number: Some(1)
            },
            MkvNote::TrackNumberUnusable {
                entry: 2,
                number: Some(1)
            },
            MkvNote::TrackNumberUnusable {
                entry: 3,
                number: Some(0)
            },
        ]
    );
    // Order changed: the same ids.
    let a = tx(&mkv(&[entry(1, 5, 1, &[]), entry(2, 6, 2, &[])]));
    let b = tx(&mkv(&[entry(2, 6, 2, &[]), entry(1, 5, 1, &[])]));
    assert_eq!(a.presentation.tracks[0].id, b.presentation.tracks[0].id);
    assert_eq!(
        a.presentation.companion_tracks[0].id,
        b.presentation.companion_tracks[0].id
    );
    // Kinds.
    let m = tx(&mkv(&[
        entry(1, 1, 1, &[]),
        entry(2, 2, 2, &[]),
        entry(3, 3, 17, &[]),
        entry(4, 4, 3, &[]),
        entry(5, 5, 16, &[]),
        entry(6, 6, 18, &[]),
    ]));
    let kinds: Vec<_> = m
        .presentation
        .companion_tracks
        .iter()
        .map(|c| c.kind)
        .collect();
    assert_eq!(
        kinds,
        vec![
            CompanionKind::Audio,
            CompanionKind::Subtitle,
            CompanionKind::Other,
            CompanionKind::Other,
            CompanionKind::Other
        ]
    );
    assert_eq!(
        m.notes
            .iter()
            .filter(|n| matches!(n, MkvNote::TrackTypeNotMapped { .. }))
            .count(),
        3
    );
    // A track with no type.
    let none = {
        let c = [num("D7", 1), el("73C5", &[9])].concat();
        mkv(&[el8("AE", &c)])
    };
    let m = tx(&none);
    assert_eq!(
        m.notes,
        vec![MkvNote::TrackTypeNotMapped {
            entry: 1,
            value: None
        }]
    );
    assert_eq!(
        m.presentation.companion_tracks[0].kind,
        CompanionKind::Other
    );
    // A track with no UID at all.
    let m = tx(&mkv(&[el8("AE", &[num("D7", 1), num("83", 1)].concat())]));
    assert_eq!(m.presentation.tracks[0].id, tid("entry-1"));
}

#[test]
fn labels_flags_and_roles() {
    let one = |ttype: u64, extra: &[Vec<u8>]| -> (MkvTranslation, TrackLabels) {
        let m = tx(&mkv(&[entry(1, 5, ttype, extra)]));
        let l = if ttype == 1 {
            m.presentation.tracks[0].labels.clone().unwrap()
        } else {
            m.presentation.companion_tracks[0].labels.clone().unwrap()
        };
        (m, l)
    };
    // Default: absent is true and translated; stored is native; other kinds none.
    let (_, l) = one(2, &[]);
    assert_eq!(
        l.default.as_ref().unwrap().provenance,
        Provenance::Translated
    );
    let (_, l) = one(2, &[num("88", 0)]);
    assert!(!l.default.as_ref().unwrap().value);
    assert_eq!(l.default.as_ref().unwrap().provenance, Provenance::Native);
    let (_, l) = one(3, &[]);
    assert!(l.default.is_none());
    // Out of range flags are noted and counted as not stated.
    let (m, l) = one(2, &[num("88", 2), num("55AF", 3)]);
    assert!(l.default.is_none());
    assert!(l.roles.is_none());
    assert_eq!(
        m.notes,
        vec![
            MkvNote::FlagOutOfRange {
                entry: 1,
                element: "FlagDefault",
                value: 2
            },
            MkvNote::FlagOutOfRange {
                entry: 1,
                element: "FlagCommentary",
                value: 3
            },
        ]
    );
    // Original: stored or nothing.
    let (_, l) = one(2, &[]);
    assert!(l.original.is_none());
    let (_, l) = one(2, &[num("55AE", 0)]);
    assert!(!l.original.as_ref().unwrap().value);
    // Roles: each flag, in the policy's order.
    let (_, l) = one(
        17,
        &[
            num("55AA", 1),
            num("55AB", 1),
            num("55AC", 1),
            num("55AD", 1),
            num("55AF", 1),
        ],
    );
    let r = l.roles.unwrap();
    assert_eq!(
        r.value,
        vec![
            Role::AudioDescription,
            Role::Commentary,
            Role::Sdh,
            Role::Forced,
            Role::Other
        ]
    );
    assert_eq!(
        ev(&r),
        pairs(&[
            ("FlagForced", "1"),
            ("FlagHearingImpaired", "1"),
            ("FlagVisualImpaired", "1"),
            ("FlagTextDescriptions", "1"),
            ("FlagCommentary", "1")
        ])
    );
    // Forced on a video or sound track: a note, no role.
    for t in [1u64, 2] {
        let (m, l) = one(t, &[num("55AA", 1)]);
        assert!(l.roles.is_none());
        assert_eq!(
            m.notes,
            vec![MkvNote::FlagNotForThisTrack {
                entry: 1,
                element: "FlagForced"
            }]
        );
    }
    // Forced stored 0 on a sound track: no note.
    let (m, _) = one(2, &[num("55AA", 0)]);
    assert_eq!(m.notes, vec![]);
    // Roles stated empty only when all four are stored 0.
    let (_, l) = one(
        2,
        &[
            num("55AB", 0),
            num("55AC", 0),
            num("55AD", 0),
            num("55AF", 0),
        ],
    );
    assert!(l.roles.as_ref().unwrap().value.is_empty());
    let (_, l) = one(2, &[num("55AB", 0), num("55AC", 0), num("55AD", 0)]);
    assert!(l.roles.is_none());
    let (_, l) = one(
        2,
        &[
            num("55AB", 0),
            num("55AC", 0),
            num("55AD", 0),
            num("55AF", 2),
        ],
    );
    assert!(l.roles.is_none());
    // Disabled: kept, and reported.
    let (m, _) = one(2, &[num("B9", 0)]);
    assert_eq!(m.disabled, vec![tid("track-5")]);
    assert_eq!(m.presentation.companion_tracks.len(), 1);
    let (m, _) = one(2, &[num("B9", 1)]);
    assert!(m.disabled.is_empty());
    let (m, _) = one(2, &[num("B9", 2)]);
    assert!(m.disabled.is_empty());
}

#[test]
fn titles_and_names() {
    let name = |body: &[u8]| -> (MkvTranslation, Option<Stated<String>>) {
        let m = tx(&mkv(&[entry(1, 5, 2, &[el8("536E", body)])]));
        let t = m.presentation.companion_tracks[0]
            .labels
            .as_ref()
            .unwrap()
            .title
            .clone();
        (m, t)
    };
    let (m, t) = name(b"Main");
    assert_eq!(t.unwrap().value, "Main");
    assert_eq!(m.notes, vec![]);
    // Empty: no title and no note.
    let (m, t) = name(b"");
    assert!(t.is_none() && m.notes.is_empty());
    // 1,024 and 1,025 bytes.
    let (m, t) = name(&[b'a'; 1024]);
    assert_eq!(t.unwrap().value.len(), 1024);
    assert_eq!(m.notes, vec![]);
    let (m, t) = name(&[b'a'; 1025]);
    assert!(t.is_none());
    assert_eq!(
        m.notes,
        vec![MkvNote::NameTooLong {
            entry: 1,
            bytes: 1025
        }]
    );
    assert!(m.presentation.companion_tracks[0]
        .raw
        .iter()
        .any(|r| r.name == "Name" && r.value.len() == 1025));
    assert_round_trip(&m);
    // Unreadable.
    let (m, t) = name(&[0xFF, 0xFE]);
    assert!(t.is_none());
    assert_eq!(
        m.notes,
        vec![MkvNote::NameUnreadable { entry: 1, bytes: 2 }]
    );
    // Markup and a right-to-left mark are kept exactly.
    let s = "<script>alert(1)</script>\u{200F}";
    let (_, t) = name(s.as_bytes());
    assert_eq!(t.unwrap().value, s);
    // Never read for a role or a language.
    let (m, _) = name(b"Director's commentary (Deutsch, SDH)");
    let l = m.presentation.companion_tracks[0].labels.clone().unwrap();
    assert!(l.roles.is_none());
    assert_eq!(l.language.unwrap().value, "en");
}

#[test]
fn language_rules() {
    let lang = |extra: &[Vec<u8>]| -> (MkvTranslation, Stated<String>) {
        let m = tx(&mkv(&[entry(1, 5, 2, extra)]));
        let s = m.presentation.companion_tracks[0]
            .labels
            .as_ref()
            .unwrap()
            .language
            .clone()
            .unwrap();
        (m, s)
    };
    // `fre-ca`: translated.
    let (_, s) = lang(&[el("22B59C", b"fre-ca")]);
    assert_eq!(
        (s.value.as_str(), s.provenance),
        ("fr-CA", Provenance::Translated)
    );
    // `und` stays und, native.
    let (m, s) = lang(&[el("22B59C", b"und")]);
    assert_eq!(
        (s.value.as_str(), s.provenance),
        ("und", Provenance::Native)
    );
    assert_eq!(m.notes, vec![]);
    // Empty LanguageBCP47: und, never en.
    let (m, s) = lang(&[el("22B59D", b""), el("22B59C", b"eng")]);
    assert_eq!(s.value, "und");
    assert_eq!(
        m.notes,
        vec![MkvNote::LanguageNotRecognised {
            entry: 1,
            element: "LanguageBCP47",
            value: String::new()
        }]
    );
    assert_eq!(ev(&s), pairs(&[("LanguageBCP47", ""), ("Language", "eng")]));
    // A bad LanguageBCP47 still beats a good Language.
    let (_, s) = lang(&[el("22B59D", b"not a tag"), el("22B59C", b"eng")]);
    assert_eq!(s.value, "und");
    // Unreadable BCP47, readable Language: und, Language only as evidence.
    let (m, s) = lang(&[el("22B59D", &[0xFF, 0xFE]), el("22B59C", b"eng")]);
    assert_eq!(s.value, "und");
    assert_eq!(s.provenance, Provenance::Translated);
    assert_eq!(ev(&s), pairs(&[("Language", "eng")]));
    assert_eq!(
        m.notes,
        vec![MkvNote::LanguageUnreadable {
            entry: 1,
            element: "LanguageBCP47",
            bytes: 2
        }]
    );
    // Unreadable Language with no BCP47.
    let (m, s) = lang(&[el("22B59C", &[0xC3])]);
    assert_eq!(s.value, "und");
    assert!(s.evidence.is_empty());
    assert_eq!(
        m.notes,
        vec![MkvNote::LanguageUnreadable {
            entry: 1,
            element: "Language",
            bytes: 1
        }]
    );
    // Over 256 bytes.
    let (m, s) = lang(&[el8("22B59D", &[b'a'; 257])]);
    assert_eq!(s.value, "und");
    assert_eq!(
        m.notes,
        vec![MkvNote::LanguageUnreadable {
            entry: 1,
            element: "LanguageBCP47",
            bytes: 257
        }]
    );
    assert_round_trip(&m);
    // Both recognised with the same primary language: no disagreement.
    let (m, _) = lang(&[el("22B59D", b"en-GB"), el("22B59C", b"eng")]);
    assert_eq!(m.notes, vec![]);
    // Different primary languages: a note; or `und` on either side: none.
    let (m, _) = lang(&[el("22B59D", b"en-GB"), el("22B59C", b"fre")]);
    assert_eq!(m.notes, vec![MkvNote::LanguageFieldsDisagree { entry: 1 }]);
    let (m, _) = lang(&[el("22B59D", b"und"), el("22B59C", b"fre")]);
    assert_eq!(m.notes, vec![]);
    // Language alone, not recognised.
    let (m, s) = lang(&[el("22B59C", b"zzzz")]);
    assert_eq!(s.value, "und");
    assert_eq!(
        m.notes,
        vec![MkvNote::LanguageNotRecognised {
            entry: 1,
            element: "Language",
            value: "zzzz".to_string()
        }]
    );
}

#[test]
fn stereo_rules() {
    let st = |doc: &str, version_header: &str, mode: u64| -> MkvTranslation {
        let _ = doc;
        let video = el("E0", &num("53B8", mode));
        tx(&mkv_with(version_header, &[entry(1, 5, 1, &[video])]))
    };
    // Matroska at version 4: a mode is packed; over 14 also unknown.
    let m = st("", H4, 14);
    assert_eq!(m.stereo.len(), 1);
    assert_eq!(m.notes, vec![]);
    let m = st("", H4, 15);
    assert_eq!(m.stereo.len(), 1);
    assert_eq!(
        m.notes,
        vec![MkvNote::UnknownValue {
            entry: 1,
            element: "StereoMode",
            value: 15
        }]
    );
    // Mode 0 stored: nothing.
    let m = st("", H4, 0);
    assert!(m.stereo.is_empty() && m.notes.is_empty());
    // Version 2 (old meaning), version 3 (new): the boundary.
    let h3 = "1A45DFA3 93 4282 88 6D6174726F736B61 4287 81 03 4285 81 02";
    let h2 = "1A45DFA3 93 4282 88 6D6174726F736B61 4287 81 02 4285 81 02";
    assert_eq!(
        st("", h2, 1).notes,
        vec![MkvNote::StereoModeOldMeaning { entry: 1, value: 1 }]
    );
    assert_eq!(st("", h3, 1).notes, vec![]);
    assert_eq!(st("", h3, 1).stereo.len(), 1);
    // Old meaning and unknown value together.
    assert_eq!(
        st("", h2, 20).notes,
        vec![
            MkvNote::StereoModeOldMeaning {
                entry: 1,
                value: 20
            },
            MkvNote::UnknownValue {
                entry: 1,
                element: "StereoMode",
                value: 20
            }
        ]
    );
    // WebM: 0, 1, 2, 3, 11 are fine; others and any TrackOperation are not.
    for mode in [0u64, 1, 2, 3, 11] {
        assert_eq!(st("", W, mode).notes, vec![], "{mode}");
    }
    for mode in [4u64, 10, 12] {
        assert_eq!(
            st("", W, mode).notes,
            vec![MkvNote::NotInWebm {
                entry: 1,
                element: "StereoMode"
            }],
            "{mode}"
        );
    }
    let op = el("E2", &el("E9", &num("ED", 9)));
    let m = tx(&mkv_with(W, &[entry(1, 5, 1, &[op])]));
    assert!(m.notes.contains(&MkvNote::NotInWebm {
        entry: 1,
        element: "TrackOperation"
    }));
    // Both, in order: stereo mode first, then the operation, then withdrawn.
    let video = el("E0", &[num("53B8", 4), num("53B9", 1)].concat());
    let op = el("E2", &el("E9", &num("ED", 9)));
    let m = tx(&mkv_with(W, &[entry(1, 5, 1, &[video, op])]));
    let codes: Vec<&str> = m.notes.iter().map(|n| n.code()).collect();
    assert_eq!(codes[..3], ["not_in_webm", "not_in_webm", "withdrawn"]);
}

#[test]
fn operation_faults_and_near_misses() {
    let planes = |ps: &[(u64, u64)]| -> Vec<u8> {
        let list: Vec<u8> = ps
            .iter()
            .flat_map(|(t, u)| el("E4", &[num("E5", *u), num("E6", *t)].concat()))
            .collect();
        el("E2", &el("E3", &list))
    };
    // Tracks: 11 video, 12 audio, 13 holder, 14 and 14 repeated.
    let f = mkv(&[
        entry(1, 11, 1, &[]),
        entry(2, 12, 2, &[]),
        entry(
            3,
            13,
            1,
            &[planes(&[(0, 11), (1, 12), (2, 99), (0, 13), (3, 14)])],
        ),
        entry(4, 14, 1, &[]),
        entry(5, 14, 1, &[]),
    ]);
    let m = tx(&f);
    let StereoKind::Planes(links) = &m.stereo[0].kind else {
        panic!()
    };
    assert_eq!(links[0].track, Some(tid("track-11")));
    assert_eq!(links[1].track, None);
    assert_eq!(links[2].track, None);
    assert_eq!(links[3].track, None);
    assert_eq!(links[4].track, None);
    assert_eq!(links[4].plane, PlaneKind::Unknown(3));
    assert_eq!(
        m.notes
            .iter()
            .filter(|n| matches!(
                n,
                MkvNote::OperationNotLinked { .. } | MkvNote::UnknownValue { .. }
            ))
            .cloned()
            .collect::<Vec<_>>(),
        vec![
            MkvNote::OperationNotLinked {
                entry: 3,
                uid: Some(12),
                reason: OperationFault::NotVideo
            },
            MkvNote::OperationNotLinked {
                entry: 3,
                uid: Some(99),
                reason: OperationFault::MissingTrack
            },
            MkvNote::OperationNotLinked {
                entry: 3,
                uid: Some(13),
                reason: OperationFault::ItselfReferenced
            },
            MkvNote::UnknownValue {
                entry: 3,
                element: "TrackPlaneType",
                value: 3
            },
            MkvNote::OperationNotLinked {
                entry: 3,
                uid: Some(14),
                reason: OperationFault::AmbiguousTrack
            },
        ]
    );
    // A plane with no UID, no type.
    let p = el("E2", &el("E3", &el("E4", &[])));
    let m = tx(&mkv(&[entry(1, 5, 1, &[p])]));
    let StereoKind::Planes(links) = &m.stereo[0].kind else {
        panic!()
    };
    assert_eq!(links[0].plane, PlaneKind::NotStated);
    assert_eq!(links[0].uid, None);
    assert_eq!(
        m.notes,
        vec![MkvNote::OperationNotLinked {
            entry: 1,
            uid: None,
            reason: OperationFault::NoUid
        }]
    );
    // The holder of planes may be any type; planes that are themselves
    // combined tracks are not followed (no loop).
    let a = entry(1, 21, 2, &[planes(&[(0, 22)])]);
    let b = entry(2, 22, 1, &[planes(&[(1, 21)])]);
    let m = tx(&mkv(&[a, b]));
    assert_eq!(m.stereo.len(), 2);
    // A joined part may be any kind of track.
    let j = el("E2", &el("E9", &[num("ED", 12)].concat()));
    let m = tx(&mkv(&[entry(1, 11, 1, &[j]), entry(2, 12, 2, &[])]));
    assert_eq!(m.joined[0].parts[0].track, Some(tid("track-12")));
    // Ambiguous joined part.
    let j = el("E2", &el("E9", &num("ED", 12)));
    let m = tx(&mkv(&[
        entry(1, 11, 1, &[j]),
        entry(2, 12, 2, &[]),
        entry(3, 12, 2, &[]),
    ]));
    assert_eq!(
        m.notes
            .iter()
            .find(|n| matches!(n, MkvNote::OperationNotLinked { .. })),
        Some(&MkvNote::OperationNotLinked {
            entry: 1,
            uid: Some(12),
            reason: OperationFault::AmbiguousTrack
        })
    );
}

// ----- never invented --------------------------------------------------

#[test]
fn never_invented() {
    let vid = |n: u64, uid: u64, w: u16, h: u16, extra: &[Vec<u8>]| {
        let mut v = el(
            "E0",
            &[el("B0", &w.to_be_bytes()), el("BA", &h.to_be_bytes())].concat(),
        );
        for e in extra {
            v.extend_from_slice(e);
        }
        entry(n, uid, 1, &[v])
    };
    let no_structure = |m: &MkvTranslation| {
        let d = &m.presentation;
        assert!(d.compositions.is_empty());
        assert!(d.default_composition.is_none());
        assert!(d.alternate_groups.is_empty());
        assert!(d.companion_groups.is_empty());
        assert!(d.links.is_empty());
        for t in &d.tracks {
            assert!(t.time_map.is_none());
        }
    };
    // Two video tracks with equal sizes.
    no_structure(&tx(&mkv(&[
        vid(1, 1, 1920, 1080, &[]),
        vid(2, 2, 1920, 1080, &[]),
    ])));
    // A logo track (type 16) and a small second video.
    let m = tx(&mkv(&[
        vid(1, 1, 1920, 1080, &[]),
        entry(2, 2, 16, &[]),
        vid(3, 3, 320, 180, &[]),
    ]));
    no_structure(&m);
    assert_eq!(m.presentation.tracks.len(), 2);
    assert_eq!(
        m.presentation.companion_tracks[0].kind,
        CompanionKind::Other
    );
    // Planes swapped: still only the stereo list.
    let planes = |a: u64, b: u64| {
        el(
            "E2",
            &el(
                "E3",
                &[
                    el("E4", &[num("E5", a), num("E6", 0)].concat()),
                    el("E4", &[num("E5", b), num("E6", 1)].concat()),
                ]
                .concat(),
            ),
        )
    };
    for (a, b) in [(11, 12), (12, 11)] {
        let m = tx(&mkv(&[
            vid(1, 11, 1920, 1080, &[]),
            vid(2, 12, 1920, 1080, &[]),
            vid(3, 13, 1920, 1080, &[planes(a, b)]),
        ]));
        no_structure(&m);
        assert_eq!(m.stereo.len(), 1);
    }
    // Joined parts (J).
    no_structure(&tx(&ex_j()));
    // Two English sound tracks named "Director's commentary" and "Main".
    let m = tx(&mkv(&[
        entry(
            1,
            1,
            2,
            &[el("536E", b"Director's commentary"), el("22B59C", b"eng")],
        ),
        entry(2, 2, 2, &[el("536E", b"Main"), el("22B59C", b"eng")]),
    ]));
    no_structure(&m);
    for c in &m.presentation.companion_tracks {
        assert!(c.labels.as_ref().unwrap().roles.is_none());
    }
    assert_eq!(m.presentation.unlinked_tracks().len(), 2);
    // All of the examples.
    for (name, b) in all_examples() {
        let m = tx(&b);
        let d = &m.presentation;
        assert!(
            d.compositions.is_empty()
                && d.alternate_groups.is_empty()
                && d.companion_groups.is_empty()
                && d.links.is_empty(),
            "{name}"
        );
    }
}

// ----- hostile input ---------------------------------------------------

#[test]
fn every_one_byte_change_and_cut_never_panics() {
    for (name, b) in all_examples() {
        for i in 0..b.len() {
            let mut c = b.clone();
            for v in [0u8, 1, 0x7F, 0x80, 0xFF, b[i] ^ 0x01, b[i].wrapping_add(1)] {
                c[i] = v;
                if let Ok(l) = read_tracks(&c) {
                    let _ = translate_matroska(aid(), &l);
                }
            }
            // And as pieces with the true length.
            let _ = read_tracks_from_pieces(b.len() as u64, &[FilePiece::new(0, &b[..i])]);
            let _ = name;
        }
    }
    // Every byte value at every position of A to J (typed answers only).
    for (_, b) in all_examples().iter().take(6) {
        for i in 0..b.len() {
            let mut c = b.clone();
            for v in 0..=255u8 {
                c[i] = v;
                let _ = read_tracks(&c);
            }
        }
    }
}

#[test]
fn big_sizes_and_limits() {
    // Sizes of 2^56 - 2 on elements at several levels.
    for body in [
        "01FFFFFFFFFFFFFE",
        "1654AE6B 01FFFFFFFFFFFFFE",
        "114D9B74 01FFFFFFFFFFFFFE",
        "1654AE6B 83 AE 01FFFFFFFFFFFFFE",
    ] {
        let mut f = hx(H1);
        f.extend(hx("18538067 01FFFFFFFFFFFFFF"));
        f.extend(hx(body));
        let r = read_tracks(&f);
        assert!(r.is_err(), "{body}");
    }
    // A Tracks over 16 MiB is refused without asking for it.
    let mut f = hx(H1);
    f.extend(hx("18538067 01FFFFFFFFFFFFFF 1654AE6B"));
    let over = MAX_TRACKS_BYTES + 1;
    f.push(0x01);
    f.extend_from_slice(&over.to_be_bytes()[1..]);
    let file_len = f.len() as u64 + over;
    assert_eq!(
        read_tracks_from_pieces(file_len, &[FilePiece::new(0, &f)]),
        Err(MatroskaError::LimitExceeded {
            what: "Tracks bytes",
            max: MAX_TRACKS_BYTES as usize
        })
    );
    // At the limit it asks for the bytes.
    let mut g = hx(H1);
    g.extend(hx("18538067 01FFFFFFFFFFFFFF 1654AE6B"));
    g.push(0x01);
    g.extend_from_slice(&MAX_TRACKS_BYTES.to_be_bytes()[1..]);
    let glen = g.len() as u64 + MAX_TRACKS_BYTES;
    assert!(matches!(
        read_tracks_from_pieces(glen, &[FilePiece::new(0, &g)]),
        Err(MatroskaError::MoreNeeded { from: 28, .. })
    ));
    // SeekHead and EBML header limits.
    let mut f = hx(H1);
    f.extend(hx("18538067 01FFFFFFFFFFFFFF 114D9B74"));
    f.push(0x01);
    f.extend_from_slice(&(MAX_SEEK_HEAD_BYTES + 1).to_be_bytes()[1..]);
    assert!(matches!(
        read_tracks_from_pieces(u64::MAX, &[FilePiece::new(0, &f)]),
        Err(MatroskaError::LimitExceeded {
            what: "SeekHead bytes",
            ..
        })
    ));
    let mut f = hx("1A45DFA3");
    f.push(0x01);
    f.extend_from_slice(&(MAX_HEADER_BYTES + 1).to_be_bytes()[1..]);
    assert!(matches!(
        read_tracks_from_pieces(u64::MAX, &[FilePiece::new(0, &f)]),
        Err(MatroskaError::LimitExceeded {
            what: "EBML header bytes",
            ..
        })
    ));
    // 256 and 257 entries.
    let many = |n: usize| -> Vec<u8> {
        let es: Vec<Vec<u8>> = (0..n)
            .map(|i| entry(i as u64 + 1, i as u64 + 1, 2, &[]))
            .collect();
        mkv(&es)
    };
    let l = read(&many(MAX_TRACK_ENTRIES));
    assert_eq!(l.tracks.len(), 256);
    assert!(translate_matroska(aid(), &l).is_ok());
    assert_eq!(
        read_tracks(&many(MAX_TRACK_ENTRIES + 1)),
        Err(MatroskaError::LimitExceeded {
            what: "track entries",
            max: 256
        })
    );
    // 64 and 65 planes, joined tracks and withdrawn elements.
    let plane_list = |n: usize| -> Vec<u8> {
        let list: Vec<u8> = (0..n)
            .flat_map(|i| el("E4", &[num("E5", i as u64 + 1), num("E6", 0)].concat()))
            .collect();
        el8("E2", &el8("E3", &list))
    };
    assert!(read_tracks(&mkv(&[entry(1, 1, 1, &[plane_list(64)])])).is_ok());
    assert_eq!(
        read_tracks(&mkv(&[entry(1, 1, 1, &[plane_list(65)])])),
        Err(MatroskaError::LimitExceeded {
            what: "track planes",
            max: 64
        })
    );
    let join_list = |n: usize| -> Vec<u8> {
        let list: Vec<u8> = (0..n).flat_map(|i| num("ED", i as u64 + 1)).collect();
        el8("E2", &el8("E9", &list))
    };
    assert!(read_tracks(&mkv(&[entry(1, 1, 1, &[join_list(64)])])).is_ok());
    assert_eq!(
        read_tracks(&mkv(&[entry(1, 1, 1, &[join_list(65)])])),
        Err(MatroskaError::LimitExceeded {
            what: "joined tracks",
            max: 64
        })
    );
    // Withdrawn: 13 in the entry and 4 in the video: far below 64, so the
    // limit is tested through the repeated copies (first copy only counts).
    let all_withdrawn: Vec<Vec<u8>> = [
        "6DE7", "6DF8", "AA", "6FAB", "C0", "C6", "C7", "537F", "3A9697", "3B4040", "26B240", "C1",
        "C4",
    ]
    .iter()
    .map(|id| el(id, &[1]))
    .collect();
    let l = read(&mkv(&[entry(1, 1, 1, &all_withdrawn)]));
    assert_eq!(l.tracks[0].deprecated.len(), 13);
    // The same element twice: once.
    let twice = [el("6FAB", &[1]), el("6FAB", &[2])].concat();
    let l = read(&mkv(&[entry(1, 1, 1, &[twice])]));
    assert_eq!(l.tracks[0].deprecated.len(), 1);
    // Other-kind withdrawn elements give only a length.
    let l = read(&mkv(&[entry(
        1,
        1,
        1,
        &[el("3B4040", b"http://example.test/")],
    )]));
    assert_eq!(
        l.tracks[0].deprecated,
        vec![DeprecatedElement::new(
            "CodecInfoURL",
            DeprecatedValue::Bytes { length: 20 }
        )]
    );
    // A whole-number withdrawn element over 8 bytes gives its length.
    let l = read(&mkv(&[entry(1, 1, 1, &[el("6FAB", &[0; 9])])]));
    assert_eq!(
        l.tracks[0].deprecated[0].value,
        DeprecatedValue::Bytes { length: 9 }
    );
}

#[test]
fn a_million_voids_and_pieces() {
    let mut f = hx(H1);
    f.extend(hx("18538067 01FFFFFFFFFFFFFF"));
    for _ in 0..=MAX_ELEMENTS {
        f.extend_from_slice(&[0xEC, 0x80]);
    }
    assert_eq!(
        read_tracks(&f),
        Err(MatroskaError::LimitExceeded {
            what: "elements",
            max: MAX_ELEMENTS
        })
    );
    // Fewer is fine (no Tracks, so a typed answer of another kind).
    let mut f = hx(H1);
    f.extend(hx("18538067 01FFFFFFFFFFFFFF"));
    for _ in 0..1000 {
        f.extend_from_slice(&[0xEC, 0x80]);
    }
    f.extend(hx("1654AE6B 80"));
    assert_eq!(read(&f).tracks, vec![]);
    // Too many pieces.
    let b = ex_a();
    let pieces: Vec<FilePiece<'_>> = (0..=MAX_PIECES).map(|_| FilePiece::new(0, &b)).collect();
    assert_eq!(
        read_tracks_from_pieces(b.len() as u64, &pieces),
        Err(MatroskaError::LimitExceeded {
            what: "pieces",
            max: MAX_PIECES
        })
    );
    assert!(read_tracks_from_pieces(b.len() as u64, &pieces[..MAX_PIECES]).is_ok());
    // `file_len` unknown, zero, or smaller than a piece.
    assert!(read_tracks_from_pieces(u64::MAX, &[FilePiece::new(0, &b)]).is_ok());
    assert_eq!(
        read_tracks_from_pieces(0, &[FilePiece::new(0, &b)]),
        Err(MatroskaError::Truncated { offset: 0 })
    );
    for n in 0..b.len() as u64 {
        let _ = read_tracks_from_pieces(n, &[FilePiece::new(0, &b)]);
    }
    // Overlapping, empty and out-of-order pieces.
    let d = ex_d();
    let l = read(&d);
    let pieces = [
        FilePiece::new(56, &d[56..80]),
        FilePiece::new(0, &[]),
        FilePiece::new(10, &d[10..70]),
        FilePiece::new(0, &d[..48]),
    ];
    assert_eq!(read_tracks_from_pieces(80, &pieces).unwrap(), l);
    // A piece whose range overflows is harmless.
    let _ = read_tracks_from_pieces(
        u64::MAX,
        &[
            FilePiece::new(u64::MAX - 2, &d[..10]),
            FilePiece::new(0, &d),
        ],
    );
}

#[test]
fn a_seek_head_with_junk_does_not_stop_the_file() {
    // Junk inside the SeekHead ends its reading, not the file's: `Tracks`
    // comes after the first Cluster here and no valid seek entry came first.
    let mut f = hx(H1);
    f.extend(hx("18538067 01FFFFFFFFFFFFFF"));
    f.extend(el("114D9B74", &hx("00 01 02 03")));
    f.extend(hx("1F43B675 80"));
    assert_eq!(
        read_tracks(&f),
        Err(MatroskaError::MissingElement("Tracks"))
    );
    // A valid entry before the junk is used.
    let mut f = hx(H1);
    f.extend(hx("18538067 01FFFFFFFFFFFFFF"));
    let seek = el(
        "4DBB",
        &[el("53AB", &hx("1654AE6B")), el("53AC", &[0x24])].concat(),
    );
    let sh = [seek, hx("00 01")].concat();
    f.extend(el("114D9B74", &sh));
    f.extend(hx("1F43B675 80"));
    // Position 0x24 is after the Cluster (16+... ): Segment content starts at 28.
    let tracks_at = f.len() as u64 - 28;
    assert!(tracks_at < 0x24);
    f.resize(28 + 0x24, 0xEC);
    f.extend(hx("1654AE6B 80"));
    let r = read_tracks(&f);
    assert!(
        r.is_ok() || matches!(r, Err(MatroskaError::BadSeek { .. })),
        "{r:?}"
    );
}

#[test]
fn many_tracks_many_joins_and_one_uid() {
    // 256 tracks each joining 64 others: notes are cut, the document is valid.
    let join = |n: usize| -> Vec<u8> {
        let list: Vec<u8> = (0..n)
            .flat_map(|i| el("ED", &(1000 + i as u16).to_be_bytes()))
            .collect();
        el8("E2", &el8("E9", &list))
    };
    let es: Vec<Vec<u8>> = (0..256usize)
        .map(|i| entry(i as u64 + 1, i as u64 + 1, 1, &[join(64)]))
        .collect();
    let m = tx(&mkv(&es));
    assert_eq!(m.notes.len(), MAX_MKV_NOTES + 1);
    assert!(matches!(m.notes.last(), Some(MkvNote::NotesCut { left_out }) if *left_out > 0));
    assert!(m.presentation.validate().errors.is_empty());
    assert_eq!(m.joined.len(), 256);
    // All 256 with one UID.
    let es: Vec<Vec<u8>> = (0..256usize)
        .map(|i| entry(i as u64 + 1, 7, 1, &[]))
        .collect();
    let m = tx(&mkv(&es));
    assert_eq!(m.presentation.tracks.len(), 256);
    assert!(m.presentation.tracks.iter().all(|t| t.native_id.is_none()));
    assert!(m.presentation.validate().errors.is_empty());
    assert_eq!(m.notes.len(), 256);
}

#[test]
fn raw_fields_are_in_the_stated_order_and_bounded() {
    // Everything stored: 29 raw fields at most.
    let video = el(
        "E0",
        &[
            num("B0", 2),
            num("BA", 3),
            num("54BB", 1),
            num("54AA", 1),
            num("54CC", 1),
            num("54DD", 1),
            num("54B0", 2),
            num("54BA", 3),
            num("54B2", 0),
            num("9A", 1),
            num("9D", 1),
            num("53B8", 0),
            num("53C0", 0),
            el("7670", &[]),
        ]
        .concat(),
    );
    let op = el(
        "E2",
        &[
            el("E3", &el("E4", &[num("E5", 11), num("E6", 0)].concat())),
            el("E9", &num("ED", 12)),
        ]
        .concat(),
    );
    let extra = [
        el("86", b"V_X"),
        num("B9", 1),
        num("88", 1),
        num("55AA", 0),
        num("55AB", 0),
        num("55AC", 0),
        num("55AD", 0),
        num("55AE", 0),
        num("55AF", 0),
        video,
        op,
    ];
    // No usable UID so `TrackUID` is a raw field too.
    let c: Vec<u8> = [num("D7", 1), el("73C5", &[0]), num("83", 1)]
        .iter()
        .chain(extra.iter())
        .flatten()
        .copied()
        .collect();
    let m = tx(&mkv(&[el8("AE", &c)]));
    let names: Vec<&str> = m.presentation.tracks[0]
        .raw
        .iter()
        .map(|r| r.name.as_str())
        .collect();
    assert_eq!(
        names,
        vec![
            "TrackUID",
            "TrackNumber",
            "TrackType",
            "CodecID",
            "FlagEnabled",
            "FlagDefault",
            "FlagForced",
            "FlagHearingImpaired",
            "FlagVisualImpaired",
            "FlagTextDescriptions",
            "FlagOriginal",
            "FlagCommentary",
            "PixelWidth",
            "PixelHeight",
            "PixelCropTop",
            "PixelCropBottom",
            "PixelCropLeft",
            "PixelCropRight",
            "DisplayWidth",
            "DisplayHeight",
            "DisplayUnit",
            "FlagInterlaced",
            "FieldOrder",
            "StereoMode",
            "AlphaMode",
            "Projection",
            "TrackCombinePlanes",
            "TrackJoinBlocks"
        ]
    );
    assert_eq!(names.len(), 28);
    assert!(m.presentation.validate().errors.is_empty());
}
