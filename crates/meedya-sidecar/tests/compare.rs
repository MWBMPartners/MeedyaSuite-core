// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.

//! What the file says against what its layout record says (decisions D-065,
//! D-072).
//! The media files are made byte by byte here.

#![cfg(feature = "presentation")]

use meedya_composition::isobmff::{read_layout, Mp4Layout};
use meedya_composition::matroska::{read_tracks, MkvLayout};
use meedya_composition::mkv_translate::translate_matroska;
use meedya_composition::mp4_links::translate_layout_with_links;
use meedya_composition::*;
use meedya_sidecar::compare::*;
use meedya_sidecar::presentation::*;
use meedya_sidecar::Tree;

// ------------------------------------------------------------ media bytes

const IDENT: [i32; 9] = [0x0001_0000, 0, 0, 0, 0x0001_0000, 0, 0, 0, 0x4000_0000];

#[derive(Clone, Copy)]
struct T {
    id: u32,
    handler: &'static [u8; 4],
    flags: u8,
    layer: i16,
    group: i16,
    language: &'static str,
    fallback: Option<u32>,
    /// One edit at this speed.
    speed: Option<i16>,
}

fn video(id: u32) -> T {
    T {
        id,
        handler: b"vide",
        flags: 3,
        layer: id as i16,
        group: 0,
        language: "und",
        fallback: None,
        speed: None,
    }
}

fn sound(id: u32) -> T {
    T {
        handler: b"soun",
        ..video(id)
    }
}

fn bx(kind: &[u8; 4], content: &[u8]) -> Vec<u8> {
    let mut v = ((content.len() + 8) as u32).to_be_bytes().to_vec();
    v.extend_from_slice(kind);
    v.extend_from_slice(content);
    v
}

fn mat() -> Vec<u8> {
    IDENT.iter().flat_map(|n| n.to_be_bytes()).collect()
}

fn trak(t: &T) -> Vec<u8> {
    trak_naming(t, &t.fallback.into_iter().collect::<Vec<_>>())
}

fn trak_naming(t: &T, fallbacks: &[u32]) -> Vec<u8> {
    let mut h = vec![0, 0, 0, t.flags];
    h.extend([0; 8]);
    h.extend(t.id.to_be_bytes());
    h.extend([0; 16]);
    h.extend(t.layer.to_be_bytes());
    h.extend(t.group.to_be_bytes());
    h.extend([0; 4]);
    h.extend(mat());
    h.extend((640u32 << 16).to_be_bytes());
    h.extend((360u32 << 16).to_be_bytes());
    let mut mdhd = vec![0; 12];
    mdhd.extend(1000u32.to_be_bytes());
    mdhd.extend(10_000u32.to_be_bytes());
    let code = t
        .language
        .bytes()
        .fold(0u16, |n, c| (n << 5) | u16::from(c - 0x60));
    mdhd.extend(code.to_be_bytes());
    mdhd.extend([0; 2]);
    let mut hdlr = vec![0; 8];
    hdlr.extend_from_slice(t.handler);
    hdlr.extend([0; 13]);
    let mdia = bx(b"mdia", &[bx(b"mdhd", &mdhd), bx(b"hdlr", &hdlr)].concat());
    let mut parts = vec![bx(b"tkhd", &h)];
    if !fallbacks.is_empty() {
        let ids: Vec<u8> = fallbacks.iter().flat_map(|i| i.to_be_bytes()).collect();
        parts.push(bx(b"tref", &bx(b"fall", &ids)));
    }
    if let Some(rate) = t.speed {
        let mut elst = vec![0, 0, 0, 0, 0, 0, 0, 1];
        elst.extend(10_000u32.to_be_bytes());
        elst.extend(0u32.to_be_bytes());
        elst.extend(rate.to_be_bytes());
        elst.extend([0; 2]);
        parts.push(bx(b"edts", &bx(b"elst", &elst)));
    }
    parts.push(mdia);
    bx(b"trak", &parts.concat())
}

fn mp4(tracks: &[T]) -> Mp4Layout {
    mp4_of(tracks.iter().map(trak))
}

fn mp4_of(traks: impl Iterator<Item = Vec<u8>>) -> Mp4Layout {
    let mut mvhd = vec![0; 12];
    mvhd.extend(1000u32.to_be_bytes());
    mvhd.extend(10_000u32.to_be_bytes());
    mvhd.extend([0; 16]);
    mvhd.extend(mat());
    mvhd.extend([0; 28]);
    let mut moov = bx(b"mvhd", &mvhd);
    for t in traks {
        moov.extend(t);
    }
    let mut ftyp = b"isom\0\0\x02\0".to_vec();
    ftyp.extend_from_slice(b"isommp41");
    let file = [bx(b"ftyp", &ftyp), bx(b"moov", &moov), bx(b"mdat", &[1; 4])].concat();
    read_layout(&file).unwrap()
}

fn el(id: &[u8], content: &[u8]) -> Vec<u8> {
    let mut v = id.to_vec();
    v.push(0x01);
    v.extend_from_slice(&(content.len() as u64).to_be_bytes()[1..]);
    v.extend_from_slice(content);
    v
}

/// One Matroska sound track of TrackUID 7, with these further elements.
fn mkv(more: &[Vec<u8>]) -> MkvLayout {
    let mut entry = vec![
        el(&[0xD7], &[1]),
        el(&[0x73, 0xC5], &[7]),
        el(&[0x83], &[2]),
    ];
    entry.extend_from_slice(more);
    let entries = el(&[0xAE], &entry.concat());
    let mut file = el(&[0x1A, 0x45, 0xDF, 0xA3], &el(&[0x42, 0x82], b"matroska"));
    file.extend([
        0x18, 0x53, 0x80, 0x67, 0x01, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF,
    ]);
    file.extend(el(&[0x16, 0x54, 0xAE, 0x6B], &entries));
    read_tracks(&file).unwrap()
}

// --------------------------------------------------------------- helpers

fn said_by(layout: &Mp4Layout) -> VideoPresentation {
    translate_layout_with_links(AssetId::new("f").unwrap(), layout)
        .unwrap()
        .timed
        .translation
        .presentation
}

fn tid(s: &str) -> TrackId {
    TrackId::new(s).unwrap()
}
fn cid(s: &str) -> CompositionId {
    CompositionId::new(s).unwrap()
}
fn gid(s: &str) -> GroupId {
    GroupId::new(s).unwrap()
}

fn stated<V>(value: V) -> Option<Stated<V>> {
    Some(Stated::new(value, Provenance::Meedya))
}

/// The record of `doc` for `layout`, compared with that file. Also checks what
/// every comparison must hold.
fn compare(layout: &Mp4Layout, doc: VideoPresentation) -> Comparison {
    let file = FileFacts::Mp4(layout);
    let record = Record::new(doc, &file).unwrap();
    let before = record.clone();
    let out = compare_with_file(&record, &file).unwrap();
    assert_eq!(out, compare_with_file(&record, &file).unwrap());
    assert_eq!(record, before);
    for prefer in [false, true] {
        let errors = out.effective(prefer).validate().errors;
        assert!(errors.is_empty(), "{errors:?}");
    }
    out
}

fn groups_and_subjects(c: &Comparison) -> Vec<(PropertyGroup, Subject)> {
    c.differences()
        .iter()
        .map(|d| (d.group, d.subject.clone()))
        .collect()
}

fn companion<'a>(doc: &'a VideoPresentation, id: &str) -> &'a CompanionTrack {
    doc.companion_tracks
        .iter()
        .find(|t| t.id == tid(id))
        .unwrap()
}

fn companion_mut<'a>(doc: &'a mut VideoPresentation, id: &str) -> &'a mut CompanionTrack {
    doc.companion_tracks
        .iter_mut()
        .find(|t| t.id == tid(id))
        .unwrap()
}

// ----------------------------------------------------------------- tests

#[test]
fn a_record_that_agrees_has_no_differences() {
    let layout = mp4(&[video(1), video(2), sound(3)]);
    let doc = said_by(&layout);
    let out = compare(&layout, doc.clone());
    assert!(out.differences().is_empty(), "{:?}", out.differences());
    assert_eq!(out.either_or(), None);
    assert_eq!(out.effective(false), out.effective(true));
    assert_eq!(out.effective(false).compositions, doc.compositions);
}

#[test]
fn placement_is_the_files_unless_the_record_is_preferred() {
    let layout = mp4(&[video(1), video(2)]);
    let mut doc = said_by(&layout);
    doc.compositions[0].views[0].rect.width = Rational::from_integer(320);
    let out = compare(&layout, doc.clone());
    let file_layout = said_by(&layout).compositions[0].clone();
    assert_eq!(
        groups_and_subjects(&out),
        [(
            PropertyGroup::Placement,
            Subject::Composition(cid("file-layout"))
        )]
    );
    let difference = &out.differences()[0];
    assert_ne!(difference.file, difference.record);
    assert!(difference.file != Tree::Null && difference.record != Tree::Null);
    assert_eq!(out.effective(false).compositions, [file_layout]);
    assert_eq!(out.effective(true).compositions, doc.compositions);
}

#[test]
fn a_composition_the_record_names_otherwise_is_still_the_files_layout() {
    let layout = mp4(&[video(1), video(2)]);
    let mut doc = said_by(&layout);
    doc.compositions[0].id = cid("pip");
    doc.compositions[0].views.reverse();
    doc.default_composition = Some(cid("pip"));
    let out = compare(&layout, doc);
    let used = out.effective(false);
    assert_eq!(used.compositions.len(), 1);
    assert_eq!(used.compositions[0].id, cid("pip"));
    assert_eq!(used.default_composition, Some(cid("pip")));
    assert_eq!(out.differences().len(), 1);
}

#[test]
fn a_schedule_fills_a_gap_and_is_left_out_with_other_pictures() {
    let layout = mp4(&[video(1), video(2)]);
    let mut doc = said_by(&layout);
    let range = TimeRange::new(Rational::from_integer(0), Some(Rational::from_integer(5)));
    doc.compositions[0].views[0].shown = Some(vec![range]);

    // Same place: no difference, the record's schedule stands.
    let out = compare(&layout, doc.clone());
    assert!(out.differences().is_empty(), "{:?}", out.differences());
    assert_eq!(out.effective(false).compositions, doc.compositions);

    // Another place: the file's place, the record's schedule on the same view.
    let mut moved = doc.clone();
    moved.compositions[0].views[0].rect.width = Rational::from_integer(320);
    let out = compare(&layout, moved.clone());
    let view = &out.effective(false).compositions[0].views[0];
    assert_eq!(view.rect, said_by(&layout).compositions[0].views[0].rect);
    assert_eq!(view.shown, moved.compositions[0].views[0].shown);
    assert!(out.left_out(false).is_empty());

    // Other pictures: the schedule cannot go with them, and that is said.
    moved.compositions[0].views.pop();
    let out = compare(&layout, moved);
    assert_eq!(out.left_out(false), [LeftOut::Schedule(cid("file-layout"))]);
    assert!(out.effective(false).compositions[0]
        .views
        .iter()
        .all(|v| v.shown.is_none()));
}

#[test]
fn on_and_off_is_the_files() {
    let off = T {
        flags: 2,
        ..sound(3)
    };
    let layout = mp4(&[video(1), off]);
    let mut doc = said_by(&layout);
    let mut labels = TrackLabels::new();
    labels.default = stated(true);
    companion_mut(&mut doc, "track-3").labels = Some(labels);
    let out = compare(&layout, doc);
    assert_eq!(
        groups_and_subjects(&out),
        [(PropertyGroup::OnOff, Subject::Track(tid("track-3")))]
    );
    let default = |prefer| {
        let labels = companion(out.effective(prefer), "track-3").labels.clone();
        labels.and_then(|l| l.default).map(|d| d.value)
    };
    assert_eq!(default(false), Some(false));
    assert_eq!(default(true), Some(true));
}

#[test]
fn a_groups_default_is_the_files() {
    let one = T {
        group: 1,
        ..sound(2)
    };
    let two = T {
        group: 1,
        flags: 2,
        ..sound(3)
    };
    let layout = mp4(&[video(1), one, two]);
    let mut doc = said_by(&layout);
    doc.companion_groups[0].id = gid("mine");
    doc.companion_groups[0].default = Some(tid("track-3"));
    let out = compare(&layout, doc);
    assert_eq!(
        groups_and_subjects(&out),
        [(PropertyGroup::OnOff, Subject::Group(gid("mine")))]
    );
    let used = out.effective(false);
    assert_eq!(used.companion_groups[0].default, Some(tid("track-2")));
    assert_eq!(
        out.effective(true).companion_groups[0].default,
        Some(tid("track-3"))
    );
}

#[test]
fn groups_are_taken_whole_and_no_track_is_in_two() {
    let grouped = |id| T {
        group: 1,
        ..sound(id)
    };
    let layout = mp4(&[video(1), grouped(2), grouped(3), sound(4)]);
    let mut doc = said_by(&layout);
    doc.companion_groups[0] = AlternateGroup::new(
        gid("mine"),
        Provenance::Meedya,
        vec![tid("track-3"), tid("track-4")],
    );
    let out = compare(&layout, doc);
    assert_eq!(
        groups_and_subjects(&out),
        [(PropertyGroup::Groups, Subject::Group(gid("mine")))]
    );
    let members = |prefer| {
        let groups = &out.effective(prefer).companion_groups;
        assert_eq!(groups.len(), 1);
        groups[0].members.clone()
    };
    assert_eq!(members(false), [tid("track-2"), tid("track-3")]);
    assert_eq!(members(true), [tid("track-3"), tid("track-4")]);
}

#[test]
fn a_composition_using_a_replaced_group_is_left_out_and_said() {
    let grouped = |id| T {
        group: 1,
        layer: 2,
        ..video(id)
    };
    let layout = mp4(&[video(1), grouped(2), grouped(3)]);
    let mut doc = said_by(&layout);
    doc.alternate_groups[0] = AlternateGroup::new(
        gid("mine"),
        Provenance::Meedya,
        vec![tid("track-1"), tid("track-3")],
    );
    let mut other = doc.compositions[0].clone();
    other.id = cid("other");
    other.views.truncate(1);
    other.views[0].source = ViewSource::AlternateGroup(gid("mine"));
    // The first composition must not use the replaced group either way.
    doc.compositions[0].views.truncate(1);
    doc.compositions[0].views[0].source = ViewSource::Track(tid("track-2"));
    doc.compositions.push(other);
    let out = compare(&layout, doc);
    assert!(out
        .left_out(false)
        .contains(&LeftOut::Composition(cid("other"))));
    assert!(out
        .effective(false)
        .compositions
        .iter()
        .all(|c| c.id != cid("other")));
    assert!(out
        .effective(true)
        .compositions
        .iter()
        .any(|c| c.id == cid("other")));
}

#[test]
fn links_are_taken_by_the_track_they_start_at() {
    let stand_in = T {
        fallback: Some(3),
        ..sound(2)
    };
    let layout = mp4(&[video(1), stand_in, sound(3), sound(4)]);
    let mut doc = said_by(&layout);
    // The file says track 3 stands in for track 2.
    assert_eq!(doc.links.len(), 1);
    let from = doc.links[0].from.clone();
    let of_record = Link::new(
        from.clone(),
        LinkTarget::Track(tid("track-4")),
        LinkKind::CommentaryOn,
        Provenance::Meedya,
    );
    let gap = Link::new(
        tid("track-4"),
        LinkTarget::Track(tid("track-1")),
        LinkKind::SoundFor,
        Provenance::Meedya,
    );
    let in_file = doc.links[0].clone();
    doc.links = vec![of_record.clone(), gap.clone()];
    let out = compare(&layout, doc);
    assert_eq!(
        groups_and_subjects(&out),
        [(PropertyGroup::Links, Subject::Track(from))]
    );
    let used = &out.effective(false).links;
    assert_eq!(used.len(), 2);
    assert!(used.contains(&gap) && used.iter().any(|l| l.to == in_file.to));
    assert!(!used.contains(&of_record));
    assert_eq!(out.effective(true).links, [of_record, gap]);
}

fn titled(language: &str, title: &str) -> TrackLabels {
    let mut labels = TrackLabels::new();
    labels.language = stated(language.to_owned());
    labels.title = stated(title.to_owned());
    labels
}

fn labels(doc: &VideoPresentation, id: &str) -> TrackLabels {
    companion(doc, id).labels.clone().unwrap()
}

#[test]
fn each_label_the_file_states_wins_and_the_record_fills_the_rest() {
    let english = T {
        language: "eng",
        ..sound(2)
    };
    let layout = mp4(&[video(1), english]);
    let mut doc = said_by(&layout);
    let mut recorded = titled("fr", "Commentaire");
    recorded.roles = stated(vec![Role::AudioDescription]);
    companion_mut(&mut doc, "track-2").labels = Some(recorded.clone());
    let out = compare(&layout, doc.clone());
    assert_eq!(
        groups_and_subjects(&out),
        [(PropertyGroup::Labels, Subject::Track(tid("track-2")))]
    );
    let used = labels(out.effective(false), "track-2");
    assert_eq!(used.language.unwrap().value, "en");
    assert_eq!(used.title, recorded.title);
    assert_eq!(used.roles, recorded.roles);
    assert_eq!(labels(out.effective(true), "track-2"), recorded);

    // The same language: nothing differs, and the role is not hidden.
    companion_mut(&mut doc, "track-2")
        .labels
        .as_mut()
        .unwrap()
        .language = stated("en".to_owned());
    let out = compare(&layout, doc);
    assert!(out.differences().is_empty(), "{:?}", out.differences());
    let audio = out.effective(false).labelled_tracks(CompanionKind::Audio);
    assert_eq!(audio[0].roles, [Role::AudioDescription]);
}

#[test]
fn an_unknown_or_filled_in_language_never_beats_a_stated_one() {
    // MP4 `und`.
    let layout = mp4(&[video(1), sound(2)]);
    let mut doc = said_by(&layout);
    let recorded = titled("fr", "Commentaire");
    companion_mut(&mut doc, "track-2").labels = Some(recorded.clone());
    let out = compare(&layout, doc);
    assert!(out.differences().is_empty(), "{:?}", out.differences());
    assert_eq!(labels(out.effective(false), "track-2"), recorded);

    // A Matroska name, and no Language element.
    let layout = mkv(&[el(&[0x53, 0x6E], b"Stereo")]);
    let mut doc = mkv_said(&layout);
    let held = doc.companion_tracks[0].labels.as_mut().unwrap();
    held.language = stated("fr".to_owned());
    let out = mkv_compare(&layout, doc);
    assert!(out.differences().is_empty(), "{:?}", out.differences());
    let used = labels(out.effective(false), "track-7");
    assert_eq!(used.language.unwrap().value, "fr");
    assert_eq!(used.title.unwrap().value, "Stereo");

    // A record's `und` never beats the file's stated language.
    let layout = mp4(&[
        video(1),
        T {
            language: "eng",
            ..sound(2)
        },
    ]);
    let mut doc = said_by(&layout);
    companion_mut(&mut doc, "track-2").labels = Some(titled("und", "x"));
    let out = compare(&layout, doc);
    for prefer in [false, true] {
        let used = labels(out.effective(prefer), "track-2");
        assert_eq!(used.language.unwrap().value, "en");
    }
}

#[test]
fn an_unreadable_language_is_told() {
    let layout = mkv(&[el(&[0x22, 0xB5, 0x9D], b"en_US!")]);
    let mut doc = mkv_said(&layout);
    let held = doc.companion_tracks[0].labels.as_mut().unwrap();
    held.language = stated("fr".to_owned());
    let out = mkv_compare(&layout, doc);
    let [note] = out.notes() else {
        panic!("{:?}", out.notes())
    };
    assert_eq!(note.code, "language_not_recognised");
    assert_eq!(note.track, Some(tid("track-7")));
    assert_eq!(note.value.as_deref(), Some("en_US!"));
}

#[test]
fn timing_is_the_files() {
    let layout = mp4(&[video(1), video(2)]);
    let mut doc = said_by(&layout);
    let file_map = doc.tracks[0].time_map.clone().expect("the file times it");
    let mut other = file_map.clone();
    other.segments[0].source_start = Rational::from_integer(1);
    doc.tracks[0].time_map = Some(other.clone());
    // A track the record does not time takes the file's: not a difference.
    doc.tracks[1].time_map = None;
    let out = compare(&layout, doc);
    assert_eq!(
        groups_and_subjects(&out),
        [(PropertyGroup::Timing, Subject::Track(tid("track-1")))]
    );
    assert_eq!(
        out.effective(false).tracks[0].time_map,
        Some(file_map.clone())
    );
    assert_eq!(out.effective(true).tracks[0].time_map, Some(other));
    assert!(out.effective(true).tracks[1].time_map.is_some());
}

/// A flattened picture (track 1) on; tracks 2 and 3 off; the record says the
/// picture stands in for their composition.
fn hybrid(second_flags: u8) -> (Mp4Layout, VideoPresentation) {
    let layout = mp4(&[
        video(1),
        T {
            flags: second_flags,
            ..video(2)
        },
        T {
            flags: 2,
            ..video(3)
        },
    ]);
    let mut doc = said_by(&layout);
    let whole = doc.compositions[0].views[0].rect;
    let pip = Composition::new(
        cid("pip"),
        Provenance::Meedya,
        doc.compositions[0].canvas,
        vec![
            View::new(ViewSource::Track(tid("track-2")), whole),
            View::new(ViewSource::Track(tid("track-3")), whole),
        ],
    );
    doc.compositions = vec![pip];
    doc.default_composition = Some(cid("pip"));
    doc.links.push(Link::new(
        tid("track-1"),
        LinkTarget::Composition(cid("pip")),
        LinkKind::FallbackFor,
        Provenance::Meedya,
    ));
    let mut labels = TrackLabels::new();
    labels.default = stated(true);
    doc.tracks[2].labels = Some(labels);
    (layout, doc)
}

#[test]
fn a_hybrids_either_or_is_not_a_disagreement() {
    let (layout, doc) = hybrid(2);
    let out = compare(&layout, doc.clone());
    assert!(out.differences().is_empty(), "{:?}", out.differences());
    assert_eq!(out.either_or(), Some(&cid("pip")));
    let used = out.effective(false);
    assert_eq!(used.compositions, doc.compositions);
    assert_eq!(used.default_composition, Some(cid("pip")));
    assert_eq!(used.links, doc.links);
    assert_eq!(
        used.tracks[2].labels.as_ref().unwrap().default,
        stated(true)
    );
}

#[test]
fn a_hybrid_with_an_original_also_on_is_a_disagreement() {
    let (layout, doc) = hybrid(3);
    let out = compare(&layout, doc);
    assert_eq!(out.either_or(), None);
    assert!(groups_and_subjects(&out)
        .iter()
        .any(|(g, _)| *g == PropertyGroup::Placement));
}

#[test]
fn a_track_the_record_does_not_describe_cannot_take_one_of_its_names() {
    let layout = mp4(&[video(1), video(2), video(3)]);
    let two = mp4(&[video(1), video(2)]);
    let mut doc = said_by(&two);
    // The record calls the file's second track "track-3".
    doc.tracks[1].id = tid("track-3");
    doc.compositions[0].views.iter_mut().for_each(|v| {
        if v.source == ViewSource::Track(tid("track-2")) {
            v.source = ViewSource::Track(tid("track-3"));
        }
    });
    let out = compare(&layout, doc);
    let ids: Vec<_> = out.effective(false).tracks.iter().map(|t| &t.id).collect();
    assert_eq!(
        ids,
        [&tid("track-1"), &tid("track-3"), &tid("track-3-file")]
    );
    assert_eq!(out.effective(false).compositions[0].views.len(), 3);
}

#[test]
fn a_composition_kept_for_reference_is_not_compared_or_replaced() {
    let layout = mp4(&[video(1), video(2)]);
    let mut doc = said_by(&layout);
    doc.compositions[0].provenance = Provenance::Archival;
    doc.compositions[0].views.pop();
    doc.default_composition = None;
    let out = compare(&layout, doc.clone());
    assert!(out.differences().is_empty(), "{:?}", out.differences());
    // It is in neither view, and its name is not given to another layout.
    for prefer in [false, true] {
        let used = out.effective(prefer);
        assert_eq!(used.compositions.len(), 1);
        assert_eq!(used.compositions[0].id, cid("file-layout-file"));
        assert_eq!(used.default_composition, Some(cid("file-layout-file")));
        assert!(out.left_out(prefer).is_empty());
    }
}

#[test]
fn a_record_that_does_not_fit_the_file_is_not_combined_with_it() {
    let layout = mp4(&[video(1), video(2)]);
    let record = Record::new(said_by(&layout), &FileFacts::Mp4(&layout)).unwrap();
    let changed = mp4(&[
        video(1),
        T {
            layer: -1,
            ..video(2)
        },
    ]);
    let why = compare_with_file(&record, &FileFacts::Mp4(&changed)).unwrap_err();
    assert_eq!(why.code(), "presentation-out-of-date");
    let fewer = mp4(&[video(1)]);
    let why = compare_with_file(&record, &FileFacts::Mp4(&fewer)).unwrap_err();
    assert_eq!(why.code(), "presentation-track-missing");
}

#[test]
fn a_matroska_value_filled_in_by_the_format_is_not_the_files_statement() {
    let layout = mkv(&[]);
    let file = FileFacts::Matroska(&layout);
    let mut doc = translate_matroska(AssetId::new("f").unwrap(), &layout)
        .unwrap()
        .presentation;
    let mut labels = TrackLabels::new();
    labels.language = stated("fr".to_owned());
    labels.default = stated(false);
    doc.companion_tracks[0].labels = Some(labels.clone());
    let record = Record::new(doc.clone(), &file).unwrap();
    let out = compare_with_file(&record, &file).unwrap();
    assert!(out.differences().is_empty(), "{:?}", out.differences());
    assert_eq!(
        out.effective(false).companion_tracks[0].labels,
        Some(labels)
    );

    // The same two values written in the file are its statement.
    let layout = mkv(&[el(&[0x22, 0xB5, 0x9C], b"eng"), el(&[0x88], &[1])]);
    let file = FileFacts::Matroska(&layout);
    let record = Record::new(doc, &file).unwrap();
    let out = compare_with_file(&record, &file).unwrap();
    let groups: Vec<_> = out.differences().iter().map(|d| d.group).collect();
    assert_eq!(groups, [PropertyGroup::Labels, PropertyGroup::OnOff]);
    let used = out.effective(false).companion_tracks[0].labels.clone();
    let used = used.unwrap();
    assert_eq!(used.language.unwrap().value, "en");
    assert!(used.default.unwrap().value);
}

#[test]
fn matroska_states_no_layout_so_the_records_is_used() {
    let layout = mkv(&[]);
    let file = FileFacts::Matroska(&layout);
    let mut doc = translate_matroska(AssetId::new("f").unwrap(), &layout)
        .unwrap()
        .presentation;
    doc.companion_groups.push(AlternateGroup::new(
        gid("mine"),
        Provenance::Meedya,
        vec![tid("track-7")],
    ));
    let record = Record::new(doc.clone(), &file).unwrap();
    let out = compare_with_file(&record, &file).unwrap();
    assert!(out.differences().is_empty());
    assert_eq!(out.effective(false).companion_groups, doc.companion_groups);
}

fn mkv_said(layout: &MkvLayout) -> VideoPresentation {
    translate_matroska(AssetId::new("f").unwrap(), layout)
        .unwrap()
        .presentation
}

fn mkv_compare(layout: &MkvLayout, doc: VideoPresentation) -> Comparison {
    let file = FileFacts::Matroska(layout);
    let record = Record::new(doc, &file).unwrap();
    let out = compare_with_file(&record, &file).unwrap();
    for prefer in [false, true] {
        let errors = out.effective(prefer).validate().errors;
        assert!(errors.is_empty(), "{errors:?}");
    }
    out
}

/// Tracks `(TrackUID, TrackType, further elements)`.
fn mkv_many(tracks: &[(u8, u8, Vec<u8>)]) -> MkvLayout {
    let entries: Vec<u8> = (tracks.iter().enumerate())
        .flat_map(|(i, (uid, kind, more))| {
            let mut e = [
                el(&[0xD7], &[i as u8 + 1]),
                el(&[0x73, 0xC5], &[*uid]),
                el(&[0x83], &[*kind]),
            ]
            .concat();
            e.extend_from_slice(more);
            el(&[0xAE], &e)
        })
        .collect();
    let mut file = el(&[0x1A, 0x45, 0xDF, 0xA3], &el(&[0x42, 0x82], b"matroska"));
    file.extend([
        0x18, 0x53, 0x80, 0x67, 0x01, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF,
    ]);
    file.extend(el(&[0x16, 0x54, 0xAE, 0x6B], &entries));
    read_tracks(&file).unwrap()
}

#[test]
fn a_matroska_hybrid_is_known_by_its_tracks_on_and_off() {
    // FlagEnabled, then FlagDefault.
    for off in [el(&[0xB9], &[0]), el(&[0x88], &[0])] {
        let layout = mkv_many(&[(1, 1, vec![]), (2, 1, off.clone()), (3, 1, off)]);
        let mut doc = mkv_said(&layout);
        let (_, hybrid) = hybrid(2);
        doc.compositions = hybrid.compositions.clone();
        doc.default_composition = hybrid.default_composition.clone();
        doc.links = hybrid.links.clone();
        for t in &mut doc.tracks[1..] {
            t.labels.as_mut().unwrap().default = stated(true);
        }
        let out = mkv_compare(&layout, doc.clone());
        assert_eq!(out.either_or(), Some(&cid("pip")));
        assert!(out.differences().is_empty(), "{:?}", out.differences());
        assert_eq!(out.effective(false).links, doc.links);
    }
}

/// The hybrid with a further composition, made the record's default, showing
/// the given tracks.
fn hybrid_with_default(tracks: &[&str]) -> Comparison {
    let (layout, mut doc) = hybrid(2);
    let mut other = doc.compositions[0].clone();
    other.id = cid("other");
    let rect = other.views[0].rect;
    other.views = tracks
        .iter()
        .map(|t| View::new(ViewSource::Track(tid(t)), rect))
        .collect();
    doc.compositions.push(other);
    doc.default_composition = Some(cid("other"));
    compare(&layout, doc)
}

#[test]
fn the_hybrid_exception_covers_only_the_fallback_it_states() {
    // Showing the flattened picture with an original: never both.
    let out = hybrid_with_default(&["track-1", "track-2"]);
    assert_eq!(out.either_or(), Some(&cid("pip")));
    for prefer in [false, true] {
        let used = out.effective(prefer);
        assert_eq!(used.default_composition, Some(cid("pip")));
        assert!(used.compositions.iter().all(|c| c.id != cid("other")));
        assert!(out
            .left_out(prefer)
            .contains(&LeftOut::Composition(cid("other"))));
    }
    assert_eq!(
        groups_and_subjects(&out),
        [(PropertyGroup::OnOff, Subject::Presentation)]
    );

    // Another composition as the default is a difference of its own.
    let out = hybrid_with_default(&["track-2"]);
    assert_eq!(
        groups_and_subjects(&out),
        [(PropertyGroup::OnOff, Subject::Presentation)]
    );
    assert_eq!(out.effective(false).default_composition, Some(cid("pip")));
    assert_eq!(out.effective(true).default_composition, Some(cid("other")));

    // The flattened picture alone agrees with the file.
    let out = hybrid_with_default(&["track-1"]);
    assert!(out.differences().is_empty(), "{:?}", out.differences());
    assert_eq!(out.effective(false).default_composition, Some(cid("other")));
}

#[test]
fn an_alternative_the_file_rules_out_is_not_offered() {
    let grouped = |id| T {
        group: 1,
        flags: 2,
        ..video(id)
    };
    let layout = mp4(&[video(1), grouped(2), grouped(3)]);
    let (_, hybrid) = hybrid(2);
    let mut doc = said_by(&layout);
    doc.alternate_groups.clear();
    doc.compositions = hybrid.compositions.clone();
    doc.default_composition = hybrid.default_composition.clone();
    doc.links = hybrid.links.clone();
    let out = compare(&layout, doc);
    assert_eq!(out.either_or(), None);
    for prefer in [false, true] {
        assert!(out
            .left_out(prefer)
            .contains(&LeftOut::Composition(cid("pip"))));
    }
    // The file's own picture stays.
    let used = out.effective(false);
    assert_eq!(used.compositions, said_by(&layout).compositions);
    assert_eq!(used.default_composition, Some(cid("file-layout")));
}

#[test]
fn the_files_fallback_wins_one_stated_the_other_way() {
    let stand_in = T {
        fallback: Some(3),
        ..sound(2)
    };
    let layout = mp4(&[video(1), stand_in, sound(3)]);
    let mut doc = said_by(&layout);
    let in_file = doc.links[0].clone();
    let LinkTarget::Track(to) = in_file.to.clone() else {
        panic!("{in_file:?}")
    };
    let reversed = Link::new(
        to.clone(),
        LinkTarget::Track(in_file.from.clone()),
        LinkKind::FallbackFor,
        Provenance::Meedya,
    );
    doc.links = vec![reversed.clone()];
    let out = compare(&layout, doc);
    assert_eq!(
        groups_and_subjects(&out),
        [(PropertyGroup::Links, Subject::Track(to))]
    );
    let used = &out.effective(false).links;
    assert_eq!(used.len(), 1);
    assert_eq!((&used[0].from, &used[0].to), (&in_file.from, &in_file.to));
    assert_eq!(out.effective(true).links, [reversed]);
}

#[test]
fn a_records_group_does_not_undo_the_files_layout() {
    let layout = mp4(&[video(1), video(2)]);
    let mut doc = said_by(&layout);
    doc.compositions.clear();
    doc.default_composition = None;
    doc.alternate_groups = vec![AlternateGroup::new(
        gid("mine"),
        Provenance::Meedya,
        vec![tid("track-1"), tid("track-2")],
    )];
    let out = compare(&layout, doc);
    assert_eq!(
        groups_and_subjects(&out),
        [(PropertyGroup::Groups, Subject::Group(gid("mine")))]
    );
    let used = out.effective(false);
    assert_eq!(used.compositions, said_by(&layout).compositions);
    assert!(used.alternate_groups.is_empty());
    assert_eq!(out.effective(true).alternate_groups.len(), 1);
}

#[test]
fn a_timing_the_model_cannot_hold_is_not_replaced_by_the_records() {
    let plain = mp4(&[video(1)]);
    let fast = mp4(&[T {
        speed: Some(2),
        ..video(1)
    }]);
    let mut doc = said_by(&fast);
    doc.tracks[0].time_map = said_by(&plain).tracks[0].time_map.clone();
    let out = compare(&fast, doc);
    assert_eq!(
        groups_and_subjects(&out),
        [(PropertyGroup::Timing, Subject::Track(tid("track-1")))]
    );
    assert_eq!(out.effective(false).tracks[0].time_map, None);
    assert!(out.effective(true).tracks[0].time_map.is_some());
    assert_eq!(out.notes()[0].code, "rate_not_one");
}

#[test]
fn a_record_that_is_not_a_valid_document_is_refused() {
    let layout = mp4(&[video(1)]);
    let file = FileFacts::Mp4(&layout);
    let mut record = Record::new(said_by(&layout), &file).unwrap();
    record.document.schema_version = 99;
    let why = compare_with_file(&record, &file).unwrap_err();
    assert_eq!(why.code(), "presentation-document-refused");
    record.document.schema_version = 1;
    record.document.default_composition = Some(cid("none"));
    let why = compare_with_file(&record, &file).unwrap_err();
    assert_eq!(why.code(), "presentation-document-refused");
}

#[test]
fn what_a_record_keeps_for_reference_never_masks_the_file() {
    let grouped = |id| T {
        group: 1,
        flags: if id == 2 { 3 } else { 2 },
        ..sound(id)
    };
    let layout = mp4(&[video(1), grouped(2), grouped(3)]);
    let mut doc = said_by(&layout);
    let in_file = doc.companion_groups.clone();
    doc.companion_groups[0].provenance = Provenance::Archival;
    doc.companion_groups[0].default = None;
    let map = doc.tracks[0].time_map.as_mut().unwrap();
    map.provenance = Provenance::Archival;
    let out = compare(&layout, doc);
    for prefer in [false, true] {
        let used = out.effective(prefer);
        assert_eq!(used.companion_groups, in_file);
        let map = used.tracks[0].time_map.as_ref().unwrap();
        assert_eq!(map.provenance, Provenance::Translated);
    }
}

#[test]
fn a_view_keeps_its_name_in_the_files_place() {
    let layout = mp4(&[video(1), video(2)]);
    let mut doc = said_by(&layout);
    let name = ViewId::new("main").unwrap();
    doc.compositions[0].views[0].id = Some(name.clone());
    doc.compositions[0].views[0].rect.width = Rational::from_integer(320);
    let out = compare(&layout, doc);
    let used = &out.effective(false).compositions[0].views[0];
    assert_eq!(used.id, Some(name));
}

#[test]
fn a_tracks_evidence_is_the_files() {
    let layout = mp4(&[video(1), sound(2)]);
    let file = FileFacts::Mp4(&layout);
    let mut record = Record::new(said_by(&layout), &file).unwrap();
    let held = record.document.companion_tracks[0].mp4_header.clone();
    record.document.companion_tracks[0]
        .mp4_header
        .as_mut()
        .unwrap()
        .flags = 0;
    record.document.companion_tracks[0].raw.clear();
    let out = compare_with_file(&record, &file).unwrap();
    for prefer in [false, true] {
        let used = companion(out.effective(prefer), "track-2");
        assert_eq!(used.mp4_header, held);
        assert!(!used.raw.is_empty());
    }
}

#[test]
fn a_switched_off_track_that_repeats_its_own_flag_is_no_difference() {
    // FlagEnabled 0 with FlagDefault 1.
    let layout = mkv(&[el(&[0xB9], &[0]), el(&[0x88], &[1])]);
    let out = mkv_compare(&layout, mkv_said(&layout));
    assert!(out.differences().is_empty(), "{:?}", out.differences());
    for prefer in [false, true] {
        let audio = out.effective(prefer).labelled_tracks(CompanionKind::Audio);
        assert!(!audio[0].default);
    }
}

#[test]
fn a_switched_off_track_the_record_does_not_describe_is_not_a_default() {
    let layout = mkv_many(&[(1, 2, vec![]), (2, 2, el(&[0xB9], &[0]))]);
    let mut doc = mkv_said(&layout);
    doc.companion_tracks.pop();
    let out = mkv_compare(&layout, doc);
    let audio = out.effective(false).labelled_tracks(CompanionKind::Audio);
    assert_eq!(audio.len(), 2);
    assert!(!audio[1].default);
}

#[test]
fn an_identifier_is_never_taken_twice_when_none_is_left() {
    // The record uses "track-3" and every longer name made from it.
    let mut names = vec!["track-3".to_owned()];
    while names.last().unwrap().len() + "-file".len() <= 128 {
        names.push(format!("{}-file", names.last().unwrap()));
    }
    let described: Vec<T> = (0..names.len()).map(|i| sound(101 + i as u32)).collect();
    let mut doc = said_by(&mp4(&described));
    for (t, name) in doc.companion_tracks.iter_mut().zip(&names) {
        t.id = tid(name);
    }
    let mut tracks = described;
    tracks.push(sound(3));
    let layout = mp4(&tracks);
    let file = FileFacts::Mp4(&layout);
    let record = Record::new(doc, &file).unwrap();
    let why = compare_with_file(&record, &file).unwrap_err();
    assert_eq!(why.code(), "presentation-document-refused");
}

/// Compares, and checks that both views hold only the file's own layout and no
/// word is said about what is kept for reference.
fn silent(layout: &Mp4Layout, doc: VideoPresentation) {
    let out = compare(layout, doc);
    assert!(out.differences().is_empty(), "{:?}", out.differences());
    let file = said_by(layout);
    for prefer in [false, true] {
        let used = out.effective(prefer);
        assert!(out.left_out(prefer).is_empty());
        assert_eq!(used.compositions, file.compositions);
        assert_eq!(used.default_composition, file.default_composition);
        assert_eq!(used.links, file.links);
        assert_eq!(used.alternate_groups, file.alternate_groups);
    }
}

#[test]
fn a_group_or_link_kept_for_reference_is_in_neither_view() {
    let layout = mp4(&[video(1), video(2)]);
    for provenance in [Provenance::Archival, Provenance::Unknown] {
        let mut doc = said_by(&layout);
        doc.alternate_groups = vec![AlternateGroup::new(
            gid("old"),
            provenance,
            vec![tid("track-1"), tid("track-2")],
        )];
        doc.compositions.clear();
        doc.default_composition = None;
        silent(&layout, doc);
    }

    let stand_in = T {
        fallback: Some(3),
        ..sound(2)
    };
    let layout = mp4(&[video(1), stand_in, sound(3)]);
    let mut doc = said_by(&layout);
    doc.links[0].provenance = Provenance::Archival;
    silent(&layout, doc.clone());
    let LinkTarget::Track(to) = doc.links[0].to.clone() else {
        panic!("{:?}", doc.links)
    };
    let from = std::mem::replace(&mut doc.links[0].from, to);
    doc.links[0].to = LinkTarget::Track(from);
    silent(&layout, doc);
}

#[test]
fn a_time_map_kept_for_reference_fills_nothing() {
    let layout = mkv_many(&[(1, 1, vec![])]);
    let mut doc = mkv_said(&layout);
    let mut map = said_by(&mp4(&[video(1)])).tracks[0]
        .time_map
        .clone()
        .unwrap();
    map.provenance = Provenance::Archival;
    doc.tracks[0].time_map = Some(map);
    let out = mkv_compare(&layout, doc);
    for prefer in [false, true] {
        assert_eq!(out.effective(prefer).tracks[0].time_map, None);
    }
}

#[test]
fn what_is_in_use_but_rests_on_what_is_not_is_left_out_and_said() {
    // A composition showing a group kept only for reference.
    let layout = mp4(&[video(1), video(2)]);
    let mut doc = said_by(&layout);
    doc.alternate_groups = vec![AlternateGroup::new(
        gid("old"),
        Provenance::Archival,
        vec![tid("track-1"), tid("track-2")],
    )];
    doc.compositions[0].views.truncate(1);
    doc.compositions[0].views[0].source = ViewSource::AlternateGroup(gid("old"));
    let out = compare(&layout, doc);
    assert!(out.differences().is_empty(), "{:?}", out.differences());
    for prefer in [false, true] {
        assert_eq!(
            out.left_out(prefer),
            [LeftOut::Composition(cid("file-layout"))]
        );
        let used = out.effective(prefer);
        assert_eq!(used.compositions[0].id, cid("file-layout-file"));
    }

    // A link to a composition kept only for reference.
    let layout = mp4(&[video(1), video(2), sound(3)]);
    let mut doc = said_by(&layout);
    doc.compositions[0].provenance = Provenance::Archival;
    doc.default_composition = None;
    doc.links.push(Link::new(
        tid("track-3"),
        LinkTarget::Composition(cid("file-layout")),
        LinkKind::SoundFor,
        Provenance::Meedya,
    ));
    let out = compare(&layout, doc);
    for prefer in [false, true] {
        assert_eq!(out.left_out(prefer), [LeftOut::Link(tid("track-3"))]);
        assert!(out.effective(prefer).links.is_empty());
    }
}

#[test]
fn a_hybrid_default_kept_for_reference_is_no_difference() {
    let (layout, mut doc) = hybrid(2);
    let mut old = doc.compositions[0].clone();
    old.id = cid("old");
    old.provenance = Provenance::Archival;
    old.views.truncate(1);
    old.views[0].source = ViewSource::Track(tid("track-1"));
    doc.compositions.push(old);
    doc.default_composition = Some(cid("old"));
    let out = compare(&layout, doc);
    assert!(out.differences().is_empty(), "{:?}", out.differences());
    assert_eq!(out.either_or(), Some(&cid("pip")));
    assert_eq!(out.effective(true).default_composition, Some(cid("pip")));
}

#[test]
fn an_mp4_picture_the_reader_does_not_show_makes_no_hybrid() {
    let only = |id, flags| T { flags, ..video(id) };
    let layout = mp4(&[only(1, 1), only(2, 2), only(3, 2)]);
    let (_, hybrid) = hybrid(2);
    let mut doc = said_by(&layout);
    doc.compositions = hybrid.compositions.clone();
    doc.default_composition = hybrid.default_composition.clone();
    doc.links = hybrid.links.clone();
    assert_eq!(compare(&layout, doc).either_or(), None);
}

#[test]
fn a_hybrid_with_two_alternatives_is_no_exception() {
    let off = |id| T {
        flags: 2,
        ..video(id)
    };
    let layout = mp4(&[video(1), off(2), off(3), off(4), off(5)]);
    let (_, hybrid) = hybrid(2);
    let mut doc = said_by(&layout);
    let mut second = hybrid.compositions[0].clone();
    second.id = cid("pip2");
    second.views[0].source = ViewSource::Track(tid("track-4"));
    second.views[1].source = ViewSource::Track(tid("track-5"));
    doc.compositions = vec![hybrid.compositions[0].clone(), second];
    doc.default_composition = Some(cid("pip"));
    doc.links = hybrid.links.clone();
    let mut other = doc.links[0].clone();
    other.to = LinkTarget::Composition(cid("pip2"));
    doc.links.push(other);
    let out = compare(&layout, doc);
    assert_eq!(out.either_or(), None);
    assert!(!out.differences().is_empty());
}

#[test]
fn the_hybrid_default_is_judged_by_the_picture_that_is_shown() {
    let off = |id| T {
        flags: 2,
        ..video(id)
    };
    let layout = mp4(&[video(1), off(2), off(3), off(4)]);
    let (_, hybrid) = hybrid(2);
    let mut doc = said_by(&layout);
    let mut both = hybrid.compositions[0].clone();
    both.id = cid("both");
    both.views[1].source = ViewSource::Track(tid("track-1"));
    doc.compositions = vec![hybrid.compositions[0].clone(), both];
    doc.default_composition = Some(cid("both"));
    // Another track, switched off, also stands in, and is listed first.
    let mut first = hybrid.links[0].clone();
    first.from = tid("track-4");
    doc.links = vec![first, hybrid.links[0].clone()];
    let out = compare(&layout, doc);
    assert_eq!(out.either_or(), Some(&cid("pip")));
    for prefer in [false, true] {
        assert_eq!(out.effective(prefer).default_composition, Some(cid("pip")));
        assert!(out
            .left_out(prefer)
            .contains(&LeftOut::Composition(cid("both"))));
    }
}

#[test]
fn links_to_a_rejected_alternative_never_move_to_the_files_layout() {
    let grouped = |id| T {
        group: 1,
        flags: 2,
        ..video(id)
    };
    let layout = mp4(&[video(1), grouped(2), grouped(3), sound(4), sound(5)]);
    let (_, hybrid) = hybrid(2);
    let mut doc = said_by(&layout);
    doc.alternate_groups.clear();
    // The alternative has the name the file's own layout would take.
    doc.compositions = hybrid.compositions.clone();
    doc.compositions[0].id = cid("file-layout");
    doc.default_composition = Some(cid("file-layout"));
    doc.links = hybrid.links.clone();
    doc.links[0].to = LinkTarget::Composition(cid("file-layout"));
    for (from, to) in [
        ("track-4", LinkTarget::Composition(cid("file-layout"))),
        (
            "track-5",
            LinkTarget::View {
                composition: cid("file-layout"),
                source: ViewSource::Track(tid("track-2")),
            },
        ),
    ] {
        doc.links.push(Link::new(
            tid(from),
            to,
            LinkKind::SoundFor,
            Provenance::Meedya,
        ));
    }
    let out = compare(&layout, doc);
    assert_eq!(out.either_or(), None);
    for prefer in [false, true] {
        let used = out.effective(prefer);
        assert_eq!(used.compositions[0].id, cid("file-layout-file"));
        assert!(used.links.is_empty(), "{:?}", used.links);
        for t in ["track-1", "track-4", "track-5"] {
            assert!(out.left_out(prefer).contains(&LeftOut::Link(tid(t))));
        }
    }
}

#[test]
fn a_matroska_picture_alone_enabled_is_shown_whatever_its_default_flag() {
    let off = el(&[0xB9], &[0]);
    let layout = mkv_many(&[(1, 1, el(&[0x88], &[0])), (2, 1, off.clone()), (3, 1, off)]);
    let mut doc = mkv_said(&layout);
    let (_, hybrid) = hybrid(2);
    doc.compositions = hybrid.compositions.clone();
    doc.default_composition = hybrid.default_composition.clone();
    doc.links = hybrid.links.clone();
    let out = mkv_compare(&layout, doc);
    assert_eq!(out.either_or(), Some(&cid("pip")));
}

#[test]
fn a_matroska_role_flag_of_0_keeps_that_role_and_no_other_out() {
    for (flag, role) in [
        (0xAA, Role::Forced),
        (0xAB, Role::Sdh),
        (0xAC, Role::AudioDescription),
        (0xAD, Role::Other),
        (0xAF, Role::Commentary),
    ] {
        let keep = if role == Role::Commentary {
            Role::Sdh
        } else {
            Role::Commentary
        };
        // A subtitle track.
        let layout = mkv_many(&[(1, 0x11, el(&[0x55, flag], &[0]))]);
        for claimed in [vec![role], vec![role, keep]] {
            let mut doc = mkv_said(&layout);
            let held = doc.companion_tracks[0].labels.as_mut().unwrap();
            held.roles = stated(claimed.clone());
            let out = mkv_compare(&layout, doc);
            assert_eq!(
                groups_and_subjects(&out),
                [(PropertyGroup::Labels, Subject::Track(tid("track-1")))],
                "{role:?}"
            );
            let roles = |prefer| {
                let l = labels(out.effective(prefer), "track-1");
                l.roles.map(|r| r.value).unwrap_or_default()
            };
            assert_eq!(roles(false), claimed[1..], "{role:?}");
            assert_eq!(roles(true), claimed, "{role:?}");
        }
    }
}

#[test]
fn a_rejected_link_names_only_the_links_in_its_way() {
    // 32 sound tracks each naming 32 others: 1,024 links. The record holds
    // every one the other way round.
    let traks = std::iter::once(trak(&video(1))).chain((2..=65).map(|i| {
        let named: Vec<u32> = if i <= 33 {
            (34..=65).collect()
        } else {
            Vec::new()
        };
        trak_naming(&sound(i), &named)
    }));
    let layout = mp4_of(traks);
    let mut doc = said_by(&layout);
    assert_eq!(doc.links.len(), 1024);
    let in_file = doc.links.clone();
    for l in &mut doc.links {
        let LinkTarget::Track(to) = l.to.clone() else {
            panic!("{l:?}")
        };
        let from = std::mem::replace(&mut l.from, to);
        *l = Link::new(
            l.from.clone(),
            LinkTarget::Track(from),
            LinkKind::FallbackFor,
            Provenance::Meedya,
        );
    }
    let file = FileFacts::Mp4(&layout);
    let record = Record::new(doc, &file).unwrap();
    let out = compare_with_file(&record, &file).unwrap();
    assert_eq!(out.differences().len(), 1024);
    for d in out.differences() {
        let Tree::List(named) = &d.file else {
            panic!("{d:?}")
        };
        assert_eq!(named.len(), 1);
    }
    let used = &out.effective(false).links;
    assert_eq!(used.len(), in_file.len());
    assert!(in_file.iter().all(|l| used.contains(l)));
}

#[test]
fn a_rejected_link_names_the_whole_chain_that_would_loop() {
    let naming = |id, to| T {
        fallback: Some(to),
        ..sound(id)
    };
    let layout = mp4(&[video(1), naming(2, 3), naming(3, 4), sound(4)]);
    let mut doc = said_by(&layout);
    // The file: 3 stands in for 2, 4 for 3. The record: 2 for 4.
    doc.links = vec![Link::new(
        tid("track-2"),
        LinkTarget::Track(tid("track-4")),
        LinkKind::FallbackFor,
        Provenance::Meedya,
    )];
    let out = compare(&layout, doc);
    let [d] = out.differences() else {
        panic!("{:?}", out.differences())
    };
    let Tree::List(named) = &d.file else {
        panic!("{d:?}")
    };
    assert_eq!(named.len(), 2);
}

#[test]
fn a_name_or_flag_that_could_not_be_read_is_told() {
    for (element, code, value) in [
        (el(&[0x53, 0x6E], &[0xFF, 0xFE]), "name_unreadable", None),
        (el(&[0x53, 0x6E], &[b'a'; 2000]), "name_too_long", None),
        (
            el(&[0x55, 0xAA], &[2]),
            "flag_out_of_range",
            Some("FlagForced=2"),
        ),
    ] {
        let layout = mkv(&[element]);
        let out = mkv_compare(&layout, mkv_said(&layout));
        let [note] = out.notes() else {
            panic!("{code}: {:?}", out.notes())
        };
        assert_eq!(note.code, code);
        assert_eq!(note.track, Some(tid("track-7")));
        assert_eq!(note.value.as_deref(), value);
    }
}
