// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.

//! The layout record: storing it, reading it and carrying it across a job.
//! The media files are made byte by byte here.

#![cfg(feature = "presentation")]

mod common;

use std::io::Cursor;

use common::*;
use meedya_composition::capability::{Container, Target};
use meedya_composition::isobmff::{read_layout, Mp4Layout};
use meedya_composition::matroska::{read_tracks, MkvLayout};
use meedya_composition::mp4_translate::translate_layout;
use meedya_composition::output_plan::*;
use meedya_composition::source_facts::SourceFacts;
use meedya_composition::*;
use meedya_sidecar::presentation::*;
use meedya_sidecar::{
    fingerprint_ht4m, Fingerprint, Generator, Manifest, Match, MediaIdentity, SameFile, Stamp,
    Timestamp, Tree,
};

// ------------------------------------------------------------ media bytes

const IDENT: [i32; 9] = [0x0001_0000, 0, 0, 0, 0x0001_0000, 0, 0, 0, 0x4000_0000];

fn bx(kind: &[u8; 4], content: &[u8]) -> Vec<u8> {
    let mut v = ((content.len() + 8) as u32).to_be_bytes().to_vec();
    v.extend_from_slice(kind);
    v.extend_from_slice(content);
    v
}

fn mat() -> Vec<u8> {
    IDENT.iter().flat_map(|n| n.to_be_bytes()).collect()
}

fn trak(id: u32, layer: i16, handler: &[u8; 4]) -> Vec<u8> {
    let mut t = vec![0, 0, 0, 3];
    t.extend([0; 8]);
    t.extend(id.to_be_bytes());
    t.extend([0; 16]);
    t.extend(layer.to_be_bytes());
    t.extend([0; 6]);
    t.extend(mat());
    t.extend((640u32 << 16).to_be_bytes());
    t.extend((360u32 << 16).to_be_bytes());
    let mut h = vec![0; 8];
    h.extend_from_slice(handler);
    h.extend([0; 13]);
    let mdia = bx(b"mdia", &bx(b"hdlr", &h));
    bx(b"trak", &[bx(b"tkhd", &t), mdia].concat())
}

/// An MP4 with video tracks `(track_ID, layer)`; `padding` bytes lie before
/// and after the movie index.
fn mp4(tracks: &[(u32, i16)], padding: usize) -> Vec<u8> {
    let mut mvhd = vec![0; 12];
    mvhd.extend(1000u32.to_be_bytes());
    mvhd.extend([0; 20]);
    mvhd.extend(mat());
    mvhd.extend([0; 28]);
    let mut moov = bx(b"mvhd", &mvhd);
    for &(id, layer) in tracks {
        moov.extend(trak(id, layer, b"vide"));
    }
    let mut ftyp = b"isom\0\0\x02\0".to_vec();
    ftyp.extend_from_slice(b"isommp41");
    [
        bx(b"ftyp", &ftyp),
        bx(b"free", &vec![0; padding]),
        bx(b"moov", &moov),
        bx(b"mdat", &vec![1; padding + 4]),
    ]
    .concat()
}

fn layout(tracks: &[(u32, i16)]) -> Mp4Layout {
    read_layout(&mp4(tracks, 0)).unwrap()
}

fn el(id: &[u8], content: &[u8]) -> Vec<u8> {
    let mut v = id.to_vec();
    v.push(0x01);
    v.extend_from_slice(&(content.len() as u64).to_be_bytes()[1..]);
    v.extend_from_slice(content);
    v
}

/// A Matroska file with tracks `(TrackUID, TrackType)`.
fn mkv(tracks: &[(u64, u8)]) -> MkvLayout {
    let entries: Vec<u8> = tracks
        .iter()
        .enumerate()
        .flat_map(|(i, &(uid, kind))| {
            let video = el(
                &[0xE0],
                &[el(&[0xB0], &[2, 128]), el(&[0xBA], &[1, 104])].concat(),
            );
            el(
                &[0xAE],
                &[
                    el(&[0xD7], &[i as u8 + 1]),
                    el(&[0x73, 0xC5], &uid.to_be_bytes()),
                    el(&[0x83], &[kind]),
                    video,
                ]
                .concat(),
            )
        })
        .collect();
    let mut file = el(&[0x1A, 0x45, 0xDF, 0xA3], &el(&[0x42, 0x82], b"matroska"));
    file.extend([
        0x18, 0x53, 0x80, 0x67, 0x01, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF,
    ]);
    file.extend(el(&[0x16, 0x54, 0xAE, 0x6B], &entries));
    read_tracks(&file).unwrap()
}

// --------------------------------------------------------------- helpers

fn source() -> VideoPresentation {
    let layout = layout(&[(1, 0), (2, 1)]);
    translate_layout(AssetId::new("f").unwrap(), &layout)
        .unwrap()
        .presentation
}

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

fn identity() -> MediaIdentity {
    let print = Fingerprint {
        algorithm: "sha256-ht4m".into(),
        value: "a".repeat(64),
    };
    MediaIdentity::new("Clip.mkv", "matroska", 1, Some(0), print)
}

fn matched(m: &Manifest, file: &MediaIdentity) -> SameFile {
    match m.match_entry(file).result {
        Match::SameFile(at) => at,
        other => panic!("{other:?}"),
    }
}

/// A manifest with one entry holding another app's extension.
fn blank() -> (Manifest, SameFile) {
    let more = r#","extensions":{"com.example.other":{"keep":1}}"#;
    let m = read(&manifest(&[entry(1, MEDIA, more)], "")).unwrap();
    let at = matched(&m, &identity());
    (m, at)
}

fn written(m: &Manifest) -> String {
    let mut out = Vec::new();
    m.write_to(&mut out, None::<Cursor<Vec<u8>>>).unwrap();
    String::from_utf8(out).unwrap()
}

/// A manifest whose record, made for `file`, was then changed as text.
fn with_record(file: &FileFacts<'_>, doc: VideoPresentation) -> (Manifest, SameFile) {
    let (mut m, at) = blank();
    embed_record(&mut m, &at, &Record::new(doc, file).unwrap(), &stamp()).unwrap();
    (m, at)
}

fn section(m: &Manifest) -> Tree {
    let entry = m.entries().next().unwrap();
    let held = entry.tree().get("extensions").unwrap();
    held.get(PRESENTATION_KEY).unwrap().clone()
}

/// The manifest with one text in it replaced, read again.
fn altered(m: &Manifest, from: &str, to: &str) -> (Manifest, SameFile) {
    let text = written(m);
    assert!(text.contains(from), "{from} is not in {text}");
    let m = read(&text.replacen(from, to, 1)).unwrap();
    let at = matched(&m, &identity());
    (m, at)
}

/// Reading fails with `code`, and the record stays as it was.
fn refused(m: &Manifest, at: &SameFile, file: &FileFacts<'_>, code: &str) {
    let before = written(m);
    match read_record(m, at, file) {
        Err(why) => assert_eq!(why.code(), code, "{why}"),
        Ok(r) => panic!("{code} expected, got {r:?}"),
    }
    assert_eq!(written(m), before);
}

// ----------------------------------------------------------------- tests

#[test]
fn a_record_is_stored_and_read_and_other_apps_data_stays() {
    let file = layout(&[(1, 0), (2, 1)]);
    let facts = FileFacts::Mp4(&file);
    let (m, at) = with_record(&facts, source());
    let text = written(&m);
    assert!(text.contains("com.example.other"));
    assert_eq!(section(&m).get("draft"), Some(&Tree::Bool(true)));
    let back = read(&text).unwrap();
    let read = read_record(&back, &at, &facts).unwrap().unwrap();
    assert_eq!(read.record.document, source());
    assert_eq!(read.record.mapping.len(), 2);
    assert!(read.notes.is_empty(), "{:?}", read.notes);
    let (empty, at) = blank();
    assert!(read_record(&empty, &at, &facts).unwrap().is_none());
}

#[test]
fn each_reading_check_fails_on_its_own_and_keeps_the_record() {
    let file = layout(&[(1, 0), (2, 1)]);
    let facts = FileFacts::Mp4(&file);
    let (m, at) = with_record(&facts, source());

    // 2: the version and the essential members.
    for (from, to) in [
        (r#""version": 1"#, r#""version": 2"#),
        (r#""essential": []"#, r#""essential": ["sparkle"]"#),
    ] {
        let (m, at) = altered(&m, from, to);
        refused(&m, &at, &facts, "presentation-version-unknown");
    }
    // 3: the document.
    let (bad, bad_at) = altered(&m, r#""schema_version": 1"#, r#""schema_version": 9"#);
    refused(&bad, &bad_at, &facts, "presentation-document-refused");
    // 4: the tracks of the file.
    let gone = layout(&[(1, 0), (3, 1)]);
    refused(
        &m,
        &at,
        &FileFacts::Mp4(&gone),
        "presentation-track-missing",
    );
    let twice = layout(&[(1, 0), (2, 1), (2, 1)]);
    refused(
        &m,
        &at,
        &FileFacts::Mp4(&twice),
        "presentation-track-repeated",
    );
    // 5: the mapping and the document.
    // Only in `mapping`, which follows the document: it names track 2's
    // identifier for track 1.
    let text = written(&m);
    let (document, mapping) = text.split_once(r#""mapping""#).unwrap();
    let mapping = mapping.replacen(r#""track_id": 1"#, r#""track_id": 2"#, 1);
    let bad = read(&format!(r#"{document}"mapping"{mapping}"#)).unwrap();
    let bad_at = matched(&bad, &identity());
    refused(&bad, &bad_at, &facts, "presentation-mapping-disagrees");
    // 6: the file's values.
    let moved = layout(&[(1, 0), (2, 5)]);
    match read_record(&m, &at, &FileFacts::Mp4(&moved)) {
        Err(NotApplied::OutOfDate(changed)) => {
            assert_eq!(changed.len(), 1);
            assert_eq!(changed[0].field, "layer");
            assert_eq!(changed[0].recorded, Some(Tree::Int(1)));
            assert_eq!(changed[0].found, Some(Tree::Int(5)));
        }
        other => panic!("{other:?}"),
    }
    refused(&m, &at, &FileFacts::Mp4(&moved), "presentation-out-of-date");
}

#[test]
fn a_newer_minor_is_used_and_kept_and_never_replaced() {
    let file = layout(&[(1, 0), (2, 1)]);
    let facts = FileFacts::Mp4(&file);
    let (m, _) = with_record(&facts, source());
    let (mut m, at) = altered(&m, r#""minor": 0"#, r#""minor": 3, "later": true"#);
    let read = read_record(&m, &at, &facts).unwrap().unwrap();
    assert_eq!(
        read.notes,
        [Note::NewerMinor(3), Note::UnknownFieldsIgnored]
    );
    let before = written(&m);
    let record = Record::new(source(), &facts).unwrap();
    let error = embed_record(&mut m, &at, &record, &stamp()).unwrap_err();
    assert!(matches!(error, RecordError::NewerRecord));
    assert_eq!(written(&m), before);
    for (from, to) in [
        (r#""version": 1"#, r#""version": 2"#),
        (r#""essential": []"#, r#""essential": ["sparkle"]"#),
    ] {
        let (first, _) = with_record(&facts, source());
        let (mut other, at) = altered(&first, from, to);
        let before = written(&other);
        let error = embed_record(&mut other, &at, &record, &stamp()).unwrap_err();
        assert!(matches!(error, RecordError::NewerRecord));
        assert_eq!(written(&other), before);
    }
}

#[test]
fn replacing_keeps_unknown_members_and_the_first_original() {
    let file = layout(&[(1, 0), (2, 1)]);
    let facts = FileFacts::Mp4(&file);
    let (mut m, at) = blank();
    let mut record = Record::new(source(), &facts).unwrap();
    record.original = Some(Tree::Text("first".into()));
    embed_record(&mut m, &at, &record, &stamp()).unwrap();
    let (mut m, at) = altered(&m, r#""minor": 0"#, r#""minor": 0, "extra": 7"#);
    record.original = Some(Tree::Text("second".into()));
    embed_record(&mut m, &at, &record, &stamp()).unwrap();
    let held = section(&m);
    assert_eq!(held.get("extra"), Some(&Tree::Int(7)));
    assert_eq!(held.get("original"), Some(&Tree::Text("first".into())));
}

/// The source document with one more field at the top.
fn with_field(value: &str) -> VideoPresentation {
    let text = to_json(&source()).unwrap();
    let text = format!(r#"{{"x-test":{value},{}"#, &text[1..]);
    from_json(text.as_bytes()).unwrap().0
}

#[test]
fn what_the_format_cannot_hold_is_refused_at_embedding() {
    let file = layout(&[(1, 0), (2, 1)]);
    let facts = FileFacts::Mp4(&file);
    let deep = format!("{}{}", "[".repeat(65), "]".repeat(65));
    for value in ["1.5", "1152921504606846976", &deep] {
        let (mut m, at) = blank();
        let before = written(&m);
        let record = Record::new(with_field(value), &facts).unwrap();
        let error = embed_record(&mut m, &at, &record, &stamp()).unwrap_err();
        assert!(
            matches!(error, RecordError::Unstorable(_) | RecordError::Edit(_)),
            "{value}: {error}"
        );
        assert_eq!(written(&m), before);
    }
    // A field that can be held is kept, and said to be ignored.
    let (m, at) = with_record(&facts, with_field("2"));
    let read = read_record(&m, &at, &facts).unwrap().unwrap();
    assert_eq!(read.notes, [Note::UnknownFieldsIgnored]);
}

/// A record for a Matroska file with two video tracks, UIDs 11 and 22.
fn matroska_doc() -> VideoPresentation {
    let ids = [
        NewTrackId::new(tid("track-1"), TrackKind::Video, uid(11)),
        NewTrackId::new(tid("track-2"), TrackKind::Video, uid(22)),
    ];
    rebind(&source(), &ids).unwrap()
}

fn tid(s: &str) -> TrackId {
    TrackId::new(s).unwrap()
}

fn uid(track_uid: u64) -> NativeTrackId {
    NativeTrackId::Matroska { track_uid }
}

#[test]
fn a_uid_on_a_track_of_another_kind_fails_and_a_moved_track_is_only_noted() {
    let file = mkv(&[(11, 1), (22, 1)]);
    let (m, at) = with_record(&FileFacts::Matroska(&file), matroska_doc());
    let audio = mkv(&[(11, 1), (22, 2)]);
    refused(
        &m,
        &at,
        &FileFacts::Matroska(&audio),
        "presentation-track-kind",
    );
    let moved = mkv(&[(22, 1), (11, 1)]);
    let read = read_record(&m, &at, &FileFacts::Matroska(&moved))
        .unwrap()
        .unwrap();
    assert_eq!(read.notes.len(), 2);
    assert!(read
        .notes
        .iter()
        .all(|n| n.code() == "stream-index-differs"));
    assert!(read.record.document.tracks[0].mp4_header.is_none());
}

/// The fingerprint covers only the ends of a large file: a layout changed in
/// its middle leaves the file matching, and the record says so itself.
#[test]
fn a_layout_changed_under_an_unchanged_fingerprint_is_out_of_date() {
    let padding = 5 * 1024 * 1024;
    let identify = |bytes: &[u8]| {
        let size = bytes.len() as u64;
        let print = fingerprint_ht4m(&mut Cursor::new(bytes), size).unwrap();
        MediaIdentity::new("Clip.mp4", "mp4", size, Some(0), Fingerprint::ht4m(print))
    };
    let before = mp4(&[(1, 0), (2, 1)], padding);
    let after = mp4(&[(1, 0), (2, 9)], padding);
    let media = MEDIA
        .replace("Clip.mkv", "Clip.mp4")
        .replace("matroska", "mp4")
        .replace(
            r#""sizeBytes":1"#,
            &format!(r#""sizeBytes":{}"#, before.len()),
        )
        .replace(&"a".repeat(64), &identify(&before).fingerprint.value);
    let mut m = read(&manifest(&[entry(1, &media, "")], "")).unwrap();
    let at = matched(&m, &identify(&before));
    let layout = read_layout(&before).unwrap();
    let record = Record::new(source(), &FileFacts::Mp4(&layout)).unwrap();
    embed_record(&mut m, &at, &record, &stamp()).unwrap();

    let at = matched(&m, &identify(&after));
    let layout = read_layout(&after).unwrap();
    refused(
        &m,
        &at,
        &FileFacts::Mp4(&layout),
        "presentation-out-of-date",
    );
}

fn plan(doc: &VideoPresentation, from: Container, to: Container, out: &[&str]) -> OutputPlan {
    let mut options = OutputOptions::new();
    let allowed = LossCode::ALL.into_iter().filter(|c| c.can_be_allowed());
    options.loss_policy = LossPolicy::Allow(allowed.collect());
    options.leave_out = out.iter().map(|t| tid(t)).collect();
    plan_output(doc, &SourceFacts::new(from), &Target::new(to), &options).unwrap()
}

fn new_ids(ids: [NativeTrackId; 2]) -> Vec<NewTrackId> {
    ["track-1", "track-2"]
        .into_iter()
        .zip(ids)
        .map(|(t, id)| NewTrackId::new(tid(t), TrackKind::Video, id))
        .collect()
}

fn mp4_ids(a: u32, b: u32) -> [NativeTrackId; 2] {
    [a, b].map(|track_id| NativeTrackId::Mp4 { track_id })
}

#[test]
fn the_original_is_unchanged_over_three_conversions() {
    let first = source();
    let matroska = mkv(&[(11, 1), (22, 1)]);
    let back = layout(&[(5, 0), (6, 1)]);
    let again = mkv(&[(31, 1), (32, 1)]);

    let convert = |doc: &VideoPresentation,
                   record: Option<&Record>,
                   from,
                   to,
                   output,
                   ids: [NativeTrackId; 2]| {
        derive_record(&Job {
            source: doc,
            source_record: record,
            output,
            plan: &plan(doc, from, to, &[]),
            new_ids: &new_ids(ids),
            timeline: Timeline::Unchanged,
        })
        .unwrap()
    };
    let one = convert(
        &first,
        None,
        Container::Mp4,
        Container::Matroska,
        FileFacts::Matroska(&matroska),
        [uid(11), uid(22)],
    );
    let two = convert(
        &one.document,
        Some(&one),
        Container::Matroska,
        Container::Mp4,
        FileFacts::Mp4(&back),
        mp4_ids(5, 6),
    );
    let three = convert(
        &two.document,
        Some(&two),
        Container::Mp4,
        Container::Matroska,
        FileFacts::Matroska(&again),
        [uid(31), uid(32)],
    );
    assert!(one.original.is_some());
    assert_eq!(one.original, two.original);
    assert_eq!(one.original, three.original);
    assert_eq!(three.mapping[0].id, uid(31));
    assert!(!three.status.is_empty());
    // Stored and read back with the file it describes.
    let (mut m, at) = blank();
    embed_record(&mut m, &at, &three, &stamp()).unwrap();
    let read = read_record(&m, &at, &FileFacts::Matroska(&again))
        .unwrap()
        .unwrap();
    assert_eq!(read.record.original, one.original);
}

#[test]
fn a_dropped_track_leaves_the_document_and_stays_in_the_original() {
    let first = source();
    let output = mkv(&[(11, 1)]);
    let record = derive_record(&Job {
        source: &first,
        source_record: None,
        output: FileFacts::Matroska(&output),
        plan: &plan(&first, Container::Mp4, Container::Matroska, &["track-2"]),
        new_ids: &new_ids([uid(11), uid(22)])[..1],
        timeline: Timeline::Unchanged,
    })
    .unwrap();
    assert_eq!(record.document.tracks.len(), 1);
    assert!(record
        .document
        .compositions
        .iter()
        .all(|c| c.views.len() == 1));
    let original = record.original.unwrap();
    let held = original.get("document").unwrap().get("tracks").unwrap();
    assert!(matches!(held, Tree::List(l) if l.len() == 2));
}

#[test]
fn a_job_that_changed_time_needs_a_corrected_document() {
    let first = source();
    let output = mkv(&[(11, 1), (22, 1)]);
    let plan = plan(&first, Container::Mp4, Container::Matroska, &[]);
    let ids = new_ids([uid(11), uid(22)]);
    let job = |timeline| Job {
        source: &first,
        source_record: None,
        output: FileFacts::Matroska(&output),
        plan: &plan,
        new_ids: &ids,
        timeline,
    };
    let error = derive_record(&job(Timeline::Changed { corrected: None })).unwrap_err();
    assert_eq!(error.code(), "timeline-changed");
    let corrected = Some(&first);
    assert!(derive_record(&job(Timeline::Changed { corrected })).is_ok());
}
