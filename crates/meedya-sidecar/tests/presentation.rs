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
use meedya_composition::mp4_links::translate_layout_with_links;
use meedya_composition::mp4_translate::translate_layout;
use meedya_composition::output_plan::*;
use meedya_composition::source_facts::SourceFacts;
use meedya_composition::*;
use meedya_sidecar::compare::compare_with_file;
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
            fallback: None,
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
        fallback: None,
        timeline: Timeline::Unchanged,
    })
    .unwrap();
    assert_eq!(record.document.tracks.len(), 1);
    // A layout that lost a view is not offered as a layout.
    assert!(record.document.compositions.is_empty());
    assert!(record.document.default_composition.is_none());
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
        fallback: None,
        timeline,
    };
    let error = derive_record(&job(Timeline::Changed { corrected: None })).unwrap_err();
    assert_eq!(error.code(), "timeline-changed");
    let corrected = Some(&first);
    assert!(derive_record(&job(Timeline::Changed { corrected })).is_ok());
}

/// The first entry's extension `key`, as text.
fn held_text(m: &Manifest, key: &str) -> String {
    let v: serde_json::Value = serde_json::from_str(&written(m)).unwrap();
    v["entries"][0]["extensions"][key].to_string()
}

/// Entry 1 as `MEDIA` with `more`, and one with the same ID for other media.
fn two_with_one_id(more: &str) -> (Manifest, MediaIdentity) {
    let other = MEDIA
        .replace("Clip.mkv", "Other.mkv")
        .replace(r#""sizeBytes":1"#, r#""sizeBytes":2"#)
        .replace(&"a".repeat(64), &"b".repeat(64));
    let m = read(&manifest(
        &[entry(1, MEDIA, more), entry(1, &other, "")],
        "",
    ))
    .unwrap();
    let print = Fingerprint {
        algorithm: "sha256-ht4m".into(),
        value: "b".repeat(64),
    };
    let id = MediaIdentity::new("Other.mkv", "matroska", 2, Some(0), print);
    (m, id)
}

#[test]
fn another_entrys_record_is_never_read_or_replaced() {
    let file = mkv(&[(11, 1), (22, 1)]);
    let facts = FileFacts::Matroska(&file);
    let (first, at) = with_record(&facts, matroska_doc());
    let record = Record::new(matroska_doc(), &facts).unwrap();
    // Two entries with one ID: the second has no record of its own.
    let held = held_text(&first, PRESENTATION_KEY);
    let more = format!(r#","extensions":{{"{PRESENTATION_KEY}":{held}}}"#);
    let (mut m, other) = two_with_one_id(&more);
    let second = matched(&m, &other);
    refused(&m, &second, &facts, "presentation-entry");
    let error = embed_record(&mut m, &second, &record, &stamp()).unwrap_err();
    assert_eq!(error.code(), "edit-refused");
    // A match kept while the entry changed, and one whose entry went.
    for (from, to) in [
        (&"a".repeat(64), "c".repeat(64)),
        (&entry_id(&first), "0".repeat(32)),
    ] {
        let m = read(&written(&first).replace(from, &to)).unwrap();
        refused(&m, &at, &facts, "presentation-entry");
    }
    // A file that became read-only.
    let text = written(&first).replace(r#""schemaVersion": "1.0""#, r#""schemaVersion": "2.0""#);
    let m = read(&text).unwrap();
    let error = read_record(&m, &at, &facts).unwrap_err();
    assert_eq!(error.code(), "presentation-entry");
}

fn entry_id(m: &Manifest) -> String {
    m.entries().next().unwrap().id().unwrap().to_owned()
}

#[test]
fn a_document_of_a_newer_schema_is_not_replaced() {
    let file = layout(&[(1, 0), (2, 1)]);
    let facts = FileFacts::Mp4(&file);
    let (m, _) = with_record(&facts, source());
    let (mut m, at) = altered(&m, r#""schema_version": 1"#, r#""schema_version": 9"#);
    let before = written(&m);
    let record = Record::new(source(), &facts).unwrap();
    let error = embed_record(&mut m, &at, &record, &stamp()).unwrap_err();
    assert_eq!(error.code(), "newer-record");
    assert_eq!(written(&m), before);
}

#[test]
fn two_assets_cannot_share_a_track_of_the_file() {
    let file = layout(&[(1, 0), (2, 0)]);
    let facts = FileFacts::Mp4(&file);
    let mut doc = translate_layout(AssetId::new("f").unwrap(), &file)
        .unwrap()
        .presentation;
    doc.assets.push(Asset::new(AssetId::new("g").unwrap()));
    doc.tracks[1].asset = AssetId::new("g").unwrap();
    let (m, at) = with_record(&facts, doc.clone());
    // On reading: both `document` and `mapping` give track 2 the number 1.
    let text = written(&m).replace(r#""track_id": 2"#, r#""track_id": 1"#);
    let bad = read(&text).unwrap();
    refused(&bad, &at, &facts, "presentation-track-shared");
    // On making, and on storing a record built by hand.
    let mut record = Record::new(doc.clone(), &facts).unwrap();
    doc.tracks[1].native_id = Some(NativeTrackId::Mp4 { track_id: 1 });
    let error = Record::new(doc, &facts).unwrap_err();
    assert_eq!(error.code(), "track-not-in-file");
    record.mapping[1].id = record.mapping[0].id.clone();
    let (mut m, at) = blank();
    let error = embed_record(&mut m, &at, &record, &stamp()).unwrap_err();
    assert_eq!(error.code(), "track-not-in-file");
}

/// `mp4` with one video track that has an edit list starting at `media_time`,
/// in a movie of `timescale` ticks a second.
fn timed(timescale: u32, media_time: u32) -> Mp4Layout {
    let mut elst = vec![0, 0, 0, 0];
    elst.extend(1u32.to_be_bytes());
    elst.extend(1000u32.to_be_bytes());
    elst.extend(media_time.to_be_bytes());
    elst.extend(0x0001_0000u32.to_be_bytes());
    let plain = trak(1, 0, b"vide");
    let edts = bx(b"edts", &bx(b"elst", &elst));
    let track = bx(b"trak", &[&plain[8..], &edts].concat());
    let mut mvhd = vec![0; 12];
    mvhd.extend(timescale.to_be_bytes());
    mvhd.extend([0; 20]);
    mvhd.extend(mat());
    mvhd.extend([0; 28]);
    let moov = [bx(b"mvhd", &mvhd), track].concat();
    let file = [bx(b"ftyp", b"isom\0\0\x02\0"), bx(b"moov", &moov)].concat();
    read_layout(&file).unwrap()
}

#[test]
fn a_change_of_timing_is_out_of_date() {
    let file = timed(1000, 0);
    let doc = translate_layout(AssetId::new("f").unwrap(), &file)
        .unwrap()
        .presentation;
    let (m, at) = with_record(&FileFacts::Mp4(&file), doc);
    assert!(read_record(&m, &at, &FileFacts::Mp4(&file)).is_ok());
    for (changed, field) in [
        (timed(1000, 100), "edit_list"),
        (timed(600, 0), "movie_timescale"),
    ] {
        match read_record(&m, &at, &FileFacts::Mp4(&changed)) {
            Err(NotApplied::OutOfDate(found)) => assert_eq!(found[0].field, field),
            other => panic!("{field}: {other:?}"),
        }
    }
}

#[test]
fn evidence_is_the_output_files_not_the_sources() {
    let file = layout(&[(1, 0), (2, 1)]);
    let mut doc = source();
    doc.tracks[0].raw = vec![RawField::new("FlagEnabled", "0")];
    let record = Record::new(doc, &FileFacts::Mp4(&file)).unwrap();
    assert!(record.document.tracks[0].raw.is_empty());
    let out = mkv(&[(11, 1), (22, 1)]);
    let mut doc = matroska_doc();
    doc.tracks[0].raw = vec![RawField::new("FlagEnabled", "0")];
    let record = Record::new(doc, &FileFacts::Matroska(&out)).unwrap();
    let raw = &record.document.tracks[0].raw;
    assert!(raw.iter().any(|r| r.name == "TrackNumber"), "{raw:?}");
    assert!(raw.iter().all(|r| r.name != "FlagEnabled"), "{raw:?}");
}

#[test]
fn a_newer_minor_may_record_more_and_is_written_as_ours() {
    let file = layout(&[(1, 0), (2, 1)]);
    let facts = FileFacts::Mp4(&file);
    let (m, _) = with_record(&facts, source());
    let text = written(&m)
        .replace(r#""minor": 0"#, r#""minor": 1"#)
        .replace(r#""layer": 1"#, r#""layer": 1, "volume": 256"#);
    let m = read(&text).unwrap();
    let at = matched(&m, &identity());
    let got = read_record(&m, &at, &facts).unwrap().unwrap();
    assert_eq!(got.notes, [Note::NewerMinor(1), Note::UnknownFieldsIgnored]);
    let (mut other, at) = blank();
    embed_record(&mut other, &at, &got.record, &stamp()).unwrap();
    assert_eq!(section(&other).get("minor"), Some(&Tree::Int(0)));
    // What was written as this version reads back against the same file.
    let back = read_record(&other, &at, &facts).unwrap().unwrap();
    assert!(back.notes.is_empty(), "{:?}", back.notes);
}

#[test]
fn a_track_the_record_does_not_describe_is_reported() {
    let file = mkv(&[(11, 1), (22, 1)]);
    let (m, at) = with_record(&FileFacts::Matroska(&file), matroska_doc());
    let more = mkv(&[(11, 1), (22, 1), (33, 2)]);
    let got = read_record(&m, &at, &FileFacts::Matroska(&more))
        .unwrap()
        .unwrap();
    assert_eq!(got.notes, [Note::TracksNotDescribed(1)]);
}

/// Two pictures, one inset on the other, and nothing else.
fn inset() -> VideoPresentation {
    let mut doc = source();
    let n = |n| Rational::new(n, 1).unwrap();
    let rect = |x, y, w, h| Rect::new(n(x), n(y), n(w), n(h));
    doc.compositions = vec![Composition::new(
        CompositionId::new("pip").unwrap(),
        Provenance::Meedya,
        Canvas::new(n(1920), n(1080)),
        vec![
            View::new(ViewSource::Track(tid("track-1")), rect(0, 0, 1920, 1080)),
            View::new(ViewSource::Track(tid("track-2")), rect(1440, 810, 480, 270)),
        ],
    )];
    doc.default_composition = Some(CompositionId::new("pip").unwrap());
    doc.alternate_groups.clear();
    doc
}

fn states(record: &Record, kind: &str) -> Vec<String> {
    let of_kind = record.status.iter().filter(|s| {
        let item = s.get("item").unwrap();
        matches!(item, Tree::Object(m) if m.iter().any(|(n, _)| n == kind))
    });
    of_kind
        .map(|s| match s.get("state") {
            Some(Tree::Text(t)) => t.clone(),
            other => panic!("{other:?}"),
        })
        .collect()
}

/// `doc` to Matroska with the tracks in `out` left out.
fn to_matroska(doc: &VideoPresentation, out: &[&str]) -> Record {
    let all = [("track-1", 11), ("track-2", 22)];
    let kept: Vec<_> = all.iter().filter(|(t, _)| !out.contains(t)).collect();
    let file = mkv(&kept.iter().map(|(_, u)| (*u, 1)).collect::<Vec<_>>());
    let ids: Vec<_> = kept
        .iter()
        .map(|(t, u)| NewTrackId::new(tid(t), TrackKind::Video, uid(*u)))
        .collect();
    derive_record(&Job {
        source: doc,
        source_record: None,
        output: FileFacts::Matroska(&file),
        plan: &plan(doc, Container::Mp4, Container::Matroska, out),
        new_ids: &ids,
        fallback: None,
        timeline: Timeline::Unchanged,
    })
    .unwrap()
}

#[test]
fn a_layout_kept_only_here_is_sidecar_only() {
    let record = to_matroska(&inset(), &[]);
    assert_eq!(record.document.compositions.len(), 1);
    assert_eq!(states(&record, "composition"), ["sidecar_only"]);
}

#[test]
fn a_layout_or_group_that_lost_a_track_is_removed() {
    let record = to_matroska(&inset(), &["track-1"]);
    assert!(record.document.compositions.is_empty());
    assert!(record.document.default_composition.is_none());
    assert_eq!(states(&record, "composition"), ["archival_only"]);
    let mut doc = inset();
    doc.compositions.clear();
    doc.default_composition = None;
    doc.alternate_groups.push(AlternateGroup::new(
        GroupId::new("g").unwrap(),
        Provenance::Meedya,
        vec![tid("track-1"), tid("track-2")],
    ));
    let record = to_matroska(&doc, &["track-1"]);
    assert!(record.document.alternate_groups.is_empty());
    assert_eq!(states(&record, "alternate_group"), ["archival_only"]);
}

#[test]
fn a_layout_the_plan_did_not_make_goes_by_its_own_views() {
    // A corrected document may hold what the plan never saw.
    let mut planned = inset();
    planned.compositions.clear();
    planned.default_composition = None;
    let mut corrected = inset();
    corrected.alternate_groups.push(AlternateGroup::new(
        GroupId::new("g").unwrap(),
        Provenance::Meedya,
        vec![tid("track-1"), tid("track-2")],
    ));
    let out = mkv(&[(22, 1)]);
    let ids = [NewTrackId::new(tid("track-2"), TrackKind::Video, uid(22))];
    let record = derive_record(&Job {
        source: &planned,
        source_record: None,
        output: FileFacts::Matroska(&out),
        plan: &plan(&planned, Container::Mp4, Container::Matroska, &["track-1"]),
        new_ids: &ids,
        fallback: None,
        timeline: Timeline::Changed {
            corrected: Some(&corrected),
        },
    })
    .unwrap();
    assert!(record.document.compositions.is_empty());
    assert!(record.document.default_composition.is_none());
    assert!(record.document.alternate_groups.is_empty());
}

#[test]
fn a_layout_the_plan_leaves_out_is_removed_though_every_track_stays() {
    let doc = inset();
    let mut options = OutputOptions::new();
    options.mode = OutputMode::AlternatesOnly;
    let allowed = LossCode::ALL.into_iter().filter(|c| c.can_be_allowed());
    options.loss_policy = LossPolicy::Allow(allowed.collect());
    let plan = plan_output(
        &doc,
        &SourceFacts::new(Container::Mp4),
        &Target::new(Container::Matroska),
        &options,
    )
    .unwrap();
    let out = mkv(&[(11, 1), (22, 1)]);
    let record = derive_record(&Job {
        source: &doc,
        source_record: None,
        output: FileFacts::Matroska(&out),
        plan: &plan,
        new_ids: &new_ids([uid(11), uid(22)]),
        fallback: None,
        timeline: Timeline::Unchanged,
    })
    .unwrap();
    assert_eq!(record.document.tracks.len(), 2);
    assert!(record.document.compositions.is_empty());
    assert!(record.document.default_composition.is_none());
    assert_eq!(states(&record, "composition"), ["archival_only"]);
}

/// The member `name` of an object, to change it.
fn member_mut<'a>(tree: &'a mut Tree, name: &str) -> &'a mut Tree {
    match tree {
        Tree::Object(m) => &mut m.iter_mut().find(|(n, _)| n == name).unwrap().1,
        other => panic!("{other:?}"),
    }
}

#[test]
fn the_order_of_an_edit_lists_members_is_not_a_change() {
    let file = timed(1000, 0);
    let facts = FileFacts::Mp4(&file);
    let doc = translate_layout(AssetId::new("f").unwrap(), &file)
        .unwrap()
        .presentation;
    let mut record = Record::new(doc, &facts).unwrap();
    let Tree::List(tracks) = member_mut(&mut record.written_against, "tracks") else {
        panic!("no tracks");
    };
    let Tree::Object(list) = member_mut(&mut tracks[0], "edit_list") else {
        panic!("no edit list");
    };
    list.reverse();
    assert_eq!(list[0].0, "entries");
    let (mut m, at) = blank();
    embed_record(&mut m, &at, &record, &stamp()).unwrap();
    assert!(read_record(&m, &at, &facts).unwrap().is_some());
}

#[test]
fn a_fault_elsewhere_in_the_file_loses_no_evidence() {
    let read = |tracks: &[(u32, &[u8; 4])]| {
        let mut mvhd = vec![0; 12];
        mvhd.extend(1000u32.to_be_bytes());
        mvhd.extend([0; 20]);
        mvhd.extend(mat());
        mvhd.extend([0; 28]);
        let mut moov = bx(b"mvhd", &mvhd);
        for (id, handler) in tracks {
            moov.extend(trak(*id, 0, handler));
        }
        let file = [bx(b"ftyp", b"isom\0\0\x02\0"), bx(b"moov", &moov)].concat();
        read_layout(&file).unwrap()
    };
    let clean = read(&[(1, b"vide"), (2, b"clcp")]);
    let doc = translate_layout_with_links(AssetId::new("f").unwrap(), &clean)
        .unwrap()
        .timed
        .translation
        .presentation;
    let evidence = doc.companion_tracks[0].raw.clone();
    assert_eq!(evidence, [RawField::new("hdlr", "clcp")]);
    // Two other video tracks with one number: the whole file no longer
    // translates.
    let faulty = read(&[(1, b"vide"), (2, b"clcp"), (3, b"vide"), (3, b"vide")]);
    let record = Record::new(doc, &FileFacts::Mp4(&faulty)).unwrap();
    assert_eq!(record.document.companion_tracks[0].raw, evidence);
}

// -------------------------------- the fallback of a hybrid (decision D-067)

/// A Matroska file of video tracks `(TrackUID, FlagDefault)`.
fn mkv_default(tracks: &[(u64, u8)]) -> MkvLayout {
    let entries: Vec<u8> = tracks
        .iter()
        .enumerate()
        .flat_map(|(i, &(uid, default))| {
            let video = el(
                &[0xE0],
                &[el(&[0xB0], &[2, 128]), el(&[0xBA], &[1, 104])].concat(),
            );
            el(
                &[0xAE],
                &[
                    el(&[0xD7], &[i as u8 + 1]),
                    el(&[0x73, 0xC5], &uid.to_be_bytes()),
                    el(&[0x83], &[1]),
                    el(&[0x88], &[default]),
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

/// `inset()` to Matroska as a hybrid with a drawn fallback, record offered.
fn hybrid_plan(doc: &VideoPresentation) -> OutputPlan {
    let mut options = OutputOptions::new();
    options.mode = OutputMode::Hybrid(HybridFallback::Render(FlattenRequest::new()));
    options.record = RecordPlace::Ready;
    let allowed = LossCode::ALL.into_iter().filter(|c| c.can_be_allowed());
    options.loss_policy = LossPolicy::Allow(allowed.collect());
    let plan = plan_output(
        doc,
        &SourceFacts::new(Container::Mp4),
        &Target::new(Container::Matroska),
        &options,
    )
    .unwrap();
    assert!(plan.can_proceed(), "{:?}", plan.blockers);
    assert!(plan
        .losses
        .iter()
        .any(|l| l.item == ItemRef::NewTrack(0) && l.kept_in_record));
    plan
}

fn hybrid_record(
    doc: &VideoPresentation,
    plan: &OutputPlan,
    output: &MkvLayout,
    fallback: Option<&NativeTrackId>,
) -> Result<Record, RecordError> {
    derive_record(&Job {
        source: doc,
        source_record: None,
        output: FileFacts::Matroska(output),
        plan,
        new_ids: &new_ids([uid(11), uid(22)]),
        fallback,
        timeline: Timeline::Unchanged,
    })
}

#[test]
fn a_hybrids_drawn_picture_and_its_link_are_in_the_record() {
    let doc = inset();
    let plan = hybrid_plan(&doc);
    let output = mkv_default(&[(11, 0), (22, 0), (33, 1)]);
    let record = hybrid_record(&doc, &plan, &output, Some(&uid(33))).unwrap();
    assert_eq!(record.document.tracks.len(), 3);
    let drawn = record.document.tracks[2].clone();
    assert_eq!(drawn.id, tid("fallback"));
    assert_eq!(drawn.native_id, Some(uid(33)));
    assert_eq!(record.mapping[2].id, uid(33));
    let link = record.document.links.last().unwrap();
    assert_eq!(
        (&link.from, &link.to, link.kind),
        (
            &tid("fallback"),
            &LinkTarget::Composition(CompositionId::new("pip").unwrap()),
            LinkKind::FallbackFor
        )
    );
    assert_eq!(states(&record, "new_track"), ["sidecar_only"]);
    // Stored, read back, and read with the file as "either this or those".
    let (mut m, at) = blank();
    embed_record(&mut m, &at, &record, &stamp()).unwrap();
    let file = FileFacts::Matroska(&output);
    let read = read_record(&m, &at, &file).unwrap().unwrap();
    assert!(!read
        .notes
        .iter()
        .any(|n| matches!(n, Note::TracksNotDescribed(_))));
    let compared = compare_with_file(&read.record, &file).unwrap();
    assert_eq!(
        compared.either_or(),
        Some(&CompositionId::new("pip").unwrap())
    );
}

#[test]
fn a_name_already_used_is_not_given_to_the_drawn_picture() {
    let mut doc = inset();
    doc.tracks[1].id = tid("fallback");
    if let ViewSource::Track(t) = &mut doc.compositions[0].views[1].source {
        *t = tid("fallback");
    }
    let plan = hybrid_plan(&doc);
    let output = mkv_default(&[(11, 0), (22, 0), (33, 1)]);
    let ids = [
        NewTrackId::new(tid("track-1"), TrackKind::Video, uid(11)),
        NewTrackId::new(tid("fallback"), TrackKind::Video, uid(22)),
    ];
    let record = derive_record(&Job {
        source: &doc,
        source_record: None,
        output: FileFacts::Matroska(&output),
        plan: &plan,
        new_ids: &ids,
        fallback: Some(&uid(33)),
        timeline: Timeline::Unchanged,
    })
    .unwrap();
    assert_eq!(record.document.tracks[2].id, tid("fallback-2"));
}

#[test]
fn a_hybrid_record_needs_the_drawn_pictures_identifier_and_only_then() {
    let doc = inset();
    let plan = hybrid_plan(&doc);
    let output = mkv_default(&[(11, 0), (22, 0), (33, 1)]);
    let code = |r: Result<Record, RecordError>| r.unwrap_err().code();
    assert_eq!(
        code(hybrid_record(&doc, &plan, &output, None)),
        "fallback-not-recorded"
    );
    // Not a track of the output.
    assert_eq!(
        code(hybrid_record(&doc, &plan, &output, Some(&uid(44)))),
        "track-not-in-file"
    );
    // Another track's identifier.
    assert_eq!(
        code(hybrid_record(&doc, &plan, &output, Some(&uid(22)))),
        "document-refused"
    );
    // A plan that draws nothing takes none.
    let plain = self::plan(&doc, Container::Mp4, Container::Matroska, &[]);
    assert_eq!(
        code(hybrid_record(&doc, &plain, &output, Some(&uid(33)))),
        "fallback-not-recorded"
    );
}

#[test]
fn a_composition_the_record_loses_gets_no_link_but_keeps_the_drawn_picture() {
    let doc = inset();
    let plan = hybrid_plan(&doc);
    // A corrected document without the layout.
    let mut corrected = doc.clone();
    corrected.compositions.clear();
    corrected.default_composition = None;
    let output = mkv_default(&[(11, 0), (22, 0), (33, 1)]);
    let record = derive_record(&Job {
        source: &doc,
        source_record: None,
        output: FileFacts::Matroska(&output),
        plan: &plan,
        new_ids: &new_ids([uid(11), uid(22)]),
        fallback: Some(&uid(33)),
        timeline: Timeline::Changed {
            corrected: Some(&corrected),
        },
    })
    .unwrap();
    assert_eq!(record.document.tracks.len(), 3);
    assert!(record.document.links.is_empty());
}

#[test]
fn the_planner_and_the_writer_agree_on_what_a_record_can_hold() {
    let file = layout(&[(1, 0), (2, 1)]);
    let facts = FileFacts::Mp4(&file);
    // The value of the extra field is one level below the document.
    for (lists, storable) in [(MAX_STORED_DEPTH - 1, true), (MAX_STORED_DEPTH, false)] {
        let doc = with_field(&format!("{}{}", "[".repeat(lists), "]".repeat(lists)));
        assert_eq!(unstorable(&doc).is_none(), storable);
        let mut options = OutputOptions::new();
        options.mode = OutputMode::TracksWithRecord;
        options.record = RecordPlace::Ready;
        let target = Target::new(Container::Matroska);
        let plan = plan_output(&doc, &SourceFacts::new(Container::Mp4), &target, &options);
        let output = mkv(&[(11, 1), (22, 1)]);
        let ids = new_ids([uid(11), uid(22)]);
        let derived = derive_record(&Job {
            source: &doc,
            source_record: None,
            output: FileFacts::Matroska(&output),
            plan: &plan.unwrap(),
            new_ids: &ids,
            fallback: None,
            timeline: Timeline::Unchanged,
        });
        // As stored, the source sits deepest.
        let (mut m, at) = blank();
        match derived {
            Ok(record) => {
                assert!(storable);
                embed_record(&mut m, &at, &record, &stamp()).unwrap();
                read(&written(&m)).unwrap();
            }
            Err(error) => {
                assert!(!storable, "{error}");
                assert_eq!(error.code(), "unstorable");
            }
        }
    }
    // A record whose layout is at the limit embeds, as it is read back.
    let deep = MAX_STORED_DEPTH - 1;
    let doc = with_field(&format!("{}{}", "[".repeat(deep), "]".repeat(deep)));
    let (mut m, at) = blank();
    let record = Record::new(doc, &facts).unwrap();
    embed_record(&mut m, &at, &record, &stamp()).unwrap();
}
