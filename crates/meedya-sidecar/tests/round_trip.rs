// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.

//! The whole journey of a layout (issues #140, #170, #171): a two-video MP4
//! with an inset → `mkvmerge` → MKV and its sidecar → `ffmpeg` → MP4, the
//! layout written natively from the record. The media is made here from test
//! patterns. Without `ffmpeg` or `mkvmerge` the journey test is skipped with
//! a printed reason. No player is tested.
#![cfg(feature = "round-trip-tests")]

use std::fs;
use std::io::{self, Cursor};
use std::path::Path;
use std::process::Command;

use meedya_composition::capability::{Container, Target};
use meedya_composition::isobmff::{read_layout, Mp4Layout};
use meedya_composition::matroska::{read_tracks, MkvLayout};
use meedya_composition::mkv_translate::translate_matroska;
use meedya_composition::mp4_links::translate_layout_with_links;
use meedya_composition::mp4_save::{save_mp4_layout, Mp4SaveOutcome};
use meedya_composition::output_plan::*;
use meedya_composition::source_facts::SourceFacts;
use meedya_composition::*;
use meedya_metadata::SaveSettings;
use meedya_sidecar::compare::compare_with_file;
use meedya_sidecar::files::{load, record_place, save, FileSettings, RecordEntry};
use meedya_sidecar::presentation::*;
use meedya_sidecar::{
    fingerprint_ht4m, sidecar_name_for, Fingerprint, Generator, Manifest, Match, MediaIdentity,
    NewEntry, Reason, Stamp, Timestamp,
};

fn stamp() -> Stamp {
    Stamp {
        generator: Generator {
            app: "round-trip".into(),
            version: None,
            build: None,
        },
        written: Timestamp::parse("2026-12-31T00:00:00Z").unwrap(),
    }
}

/// Runs a tool; `None` when it is not installed.
fn tool(name: &str, args: &[&str]) -> Option<String> {
    let out = match Command::new(name).args(args).output() {
        Ok(out) => out,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            eprintln!("SKIPPED: {name} is not installed");
            return None;
        }
        Err(e) => panic!("{name}: {e}"),
    };
    assert!(
        out.status.success(),
        "{name}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    Some(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// One hash for each stream, over its packets as copied (nothing is decoded),
/// with its codec setup data. Packet side data is left out: it repeats the
/// picture's matrix.
fn stream_hashes(path: &Path) -> Vec<String> {
    let p = path.to_str().unwrap();
    let args = [
        "-v",
        "error",
        "-i",
        p,
        "-map",
        "0",
        "-c",
        "copy",
        "-f",
        "streamhash",
        "-hash",
        "sha256",
        "-",
    ];
    tool("ffmpeg", &args)
        .unwrap()
        .lines()
        .filter(|l| l.starts_with("#extradata") || !l.starts_with('#'))
        .map(|l| l.split(", S=").next().unwrap().to_owned())
        .collect()
}

/// The file's identity, with the duration left unknown.
fn identity(path: &Path, container: &str) -> MediaIdentity {
    let bytes = fs::read(path).unwrap();
    let size = bytes.len() as u64;
    let print = fingerprint_ht4m(&mut Cursor::new(&bytes), size).unwrap();
    let name = path.file_name().unwrap().to_str().unwrap();
    MediaIdentity::new(name, container, size, None, Fingerprint::ht4m(print))
}

fn mp4_layout(path: &Path) -> Mp4Layout {
    read_layout(&fs::read(path).unwrap()).unwrap()
}

fn mkv_layout(path: &Path) -> MkvLayout {
    read_tracks(&fs::read(path).unwrap()).unwrap()
}

fn read_mp4(path: &Path) -> (VideoPresentation, SourceFacts) {
    let layout = mp4_layout(path);
    let linked = translate_layout_with_links(AssetId::new("file").unwrap(), &layout).unwrap();
    let facts = SourceFacts::from_mp4(&linked, &layout);
    (linked.timed.translation.presentation.clone(), facts)
}

fn plan(
    doc: &VideoPresentation,
    facts: &SourceFacts,
    to: Container,
    record: RecordPlace,
) -> OutputPlan {
    let mut options = OutputOptions::new();
    options.mode = OutputMode::TracksWithRecord;
    options.record = record;
    let allowed = LossCode::ALL
        .into_iter()
        .filter(|c| c.can_be_allowed() && !c.is_request_only());
    options.loss_policy = LossPolicy::Allow(allowed.collect());
    let plan = plan_output(doc, facts, &Target::new(to), &options).unwrap();
    assert!(plan.can_proceed(), "{:?}", plan.blockers);
    plan
}

/// The second picture in the top right corner.
fn add_inset(doc: &mut VideoPresentation) {
    let r = Rational::from_integer;
    let second = doc.tracks[1].id.clone();
    let mut view = View::new(
        ViewSource::Track(second),
        Rect::new(r(200), r(0), r(120), r(90)),
    );
    view.fit = Fit::Stretch;
    doc.compositions[0].views.push(view);
}

/// The new identifiers of the source's tracks, taken in order: video first,
/// then the rest, as `mkvmerge` and `ffmpeg` keep them here. Only the program
/// that muxed knows this.
fn new_ids(doc: &VideoPresentation, ids: &[NativeTrackId]) -> Vec<NewTrackId> {
    let video = doc.tracks.iter().map(|t| (&t.id, TrackKind::Video));
    let other = doc.companion_tracks.iter().map(|t| {
        let kind = match t.kind {
            CompanionKind::Audio => TrackKind::Audio,
            CompanionKind::Subtitle => TrackKind::Subtitle,
            _ => TrackKind::Other,
        };
        (&t.id, kind)
    });
    let all: Vec<_> = video.chain(other).collect();
    assert_eq!(all.len(), ids.len());
    all.into_iter()
        .zip(ids)
        .map(|((t, kind), id)| NewTrackId::new(t.clone(), kind, id.clone()))
        .collect()
}

/// Adds an entry for `media` holding `record`. The entry is otherwise empty:
/// an app would fill it with everything it knows (D-061).
fn keep(sidecar: &Path, media: &MediaIdentity, record: &Record) {
    save(sidecar, &stamp(), &FileSettings::default(), |m| {
        m.add_entry(NewEntry::new(media.clone(), stamp(), vec![], vec![]))?;
        let Match::SameFile(at) = m.match_entry(media).result else {
            panic!("the entry just added does not match");
        };
        embed_record(m, &at, record, &stamp()).unwrap();
        Ok(())
    })
    .unwrap();
}

fn manifest(sidecar: &Path) -> Manifest {
    load(sidecar, &Default::default())
        .unwrap()
        .unwrap()
        .manifest
}

fn kept(sidecar: &Path, media: &MediaIdentity, file: &FileFacts<'_>) -> Record {
    let m = manifest(sidecar);
    let Match::SameFile(at) = m.match_entry(media).result else {
        panic!("{:?}", m.match_entry(media).result);
    };
    read_record(&m, &at, file).unwrap().unwrap().record
}

#[test]
fn an_inset_goes_to_matroska_and_back_and_the_schedule_stays_in_the_record() {
    for name in ["ffmpeg", "mkvmerge"] {
        let flag = if name == "ffmpeg" { "-version" } else { "-V" };
        if tool(name, &[flag]).is_none() {
            return;
        }
    }
    let dir = tempfile::tempdir().unwrap();
    let first = dir.path().join("Clip.mp4");
    let matroska = dir.path().join("Clip.mkv");
    fs::create_dir(dir.path().join("back")).unwrap();
    let back = dir.path().join("back/Clip.mp4");
    let path = |p: &Path| p.to_str().unwrap().to_owned();

    // Two video tracks and sound, then the inset written natively.
    tool(
        "ffmpeg",
        &[
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "testsrc=s=320x240:r=25:d=1",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=s=160x120:r=25:d=1",
            "-f",
            "lavfi",
            "-i",
            "sine=d=1",
            "-map",
            "0",
            "-map",
            "1",
            "-map",
            "2",
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
            "-c:a",
            "aac",
            &path(&first),
        ],
    )
    .unwrap();
    let (mut doc, facts) = read_mp4(&first);
    add_inset(&mut doc);
    let native = plan(
        &doc,
        &facts,
        facts.container.clone(),
        RecordPlace::NotOffered,
    );
    let saved = save_mp4_layout(&first, &doc, &native, &SaveSettings::default(), None).unwrap();
    assert!(matches!(saved, Mp4SaveOutcome::Saved { .. }));

    // The author's schedule, which MP4 has no field for.
    let (mut doc, facts) = read_mp4(&first);
    let start = Rational::new(1, 5).unwrap();
    let end = Rational::new(4, 5).unwrap();
    let shown = vec![TimeRange::new(start, Some(end))];
    doc.compositions[0].views[1].shown = Some(shown.clone());

    // To Matroska: the layout can only be kept in the record.
    let sidecar = dir
        .path()
        .join(sidecar_name_for("Clip.mkv".as_ref()).unwrap());
    assert_eq!(
        sidecar,
        dir.path()
            .join(sidecar_name_for("Clip.mp4".as_ref()).unwrap())
    );
    let place = record_place(
        &sidecar,
        RecordEntry::SuppliedByApp,
        64 * 1024,
        &FileSettings::default(),
    );
    assert_eq!(place, RecordPlace::Ready);
    let to_mkv = plan(&doc, &facts, Container::Matroska, place);
    assert!(to_mkv.losses.iter().any(|l| l.kept_in_record));
    tool("mkvmerge", &["-q", "-o", &path(&matroska), &path(&first)]).unwrap();

    let first_layout = mp4_layout(&first);
    let in_first = Record::new(doc.clone(), &FileFacts::Mp4(&first_layout)).unwrap();
    keep(&sidecar, &identity(&first, "mp4"), &in_first);
    let mkv = mkv_layout(&matroska);
    let uids: Vec<_> = mkv
        .tracks
        .iter()
        .map(|t| NativeTrackId::Matroska {
            track_uid: t.track_uid.unwrap(),
        })
        .collect();
    let in_mkv = derive_record(&Job {
        source: &doc,
        source_record: Some(&in_first),
        output: FileFacts::Matroska(&mkv),
        plan: &to_mkv,
        new_ids: &new_ids(&doc, &uids),
        fallback: None,
        timeline: Timeline::Unchanged,
    })
    .unwrap();
    keep(&sidecar, &identity(&matroska, "matroska"), &in_mkv);
    // Two files, one sidecar, one entry each.
    assert_eq!(manifest(&sidecar).entries().count(), 2);

    // Back to MP4, from the Matroska file and its sidecar alone.
    let record = kept(
        &sidecar,
        &identity(&matroska, "matroska"),
        &FileFacts::Matroska(&mkv),
    );
    let effective = compare_with_file(&record, &FileFacts::Matroska(&mkv)).unwrap();
    let wanted = effective.effective(false).clone();
    assert_eq!(wanted.compositions.len(), 1);
    assert_eq!(wanted.compositions[0].views[1].shown, Some(shown.clone()));
    tool(
        "ffmpeg",
        &[
            "-v",
            "error",
            "-i",
            &path(&matroska),
            "-map",
            "0",
            "-c",
            "copy",
            &path(&back),
        ],
    )
    .unwrap();
    let translated = translate_matroska(AssetId::new("file").unwrap(), &mkv).unwrap();
    let mkv_facts = SourceFacts::from_matroska(&translated, mkv.doc_type);
    let to_mp4 = plan(&wanted, &mkv_facts, Container::Mp4, RecordPlace::Ready);

    // The writer works on the new file's own document (its headers); the
    // layout put on it is the record's.
    let (mut target, back_facts) = read_mp4(&back);
    target.compositions = wanted.compositions.clone();
    target.default_composition = wanted.default_composition.clone();
    for c in &mut target.compositions {
        for v in &mut c.views {
            v.shown = None;
        }
    }
    let write = plan(
        &target,
        &back_facts,
        back_facts.container.clone(),
        RecordPlace::NotOffered,
    );
    save_mp4_layout(&back, &target, &write, &SaveSettings::default(), None).unwrap();

    // Sound and pictures are the same packets all the way.
    let hashes = stream_hashes(&first);
    // Three streams and their setup data.
    assert_eq!(hashes.len(), 6, "{hashes:?}");
    assert_eq!(stream_hashes(&matroska), hashes);
    assert_eq!(stream_hashes(&back), hashes);

    // The native layout values of the pictures equal the first file's, but
    // for one: `ffmpeg` gives the second picture an alternates number of its
    // own, and the writer keeps a number the file already holds. No other
    // track has it, so it groups nothing (measured; noted on issue #203).
    let back_layout = mp4_layout(&back);
    let mut headers: Vec<_> = back_layout
        .video_tracks
        .iter()
        .map(|t| t.header.clone())
        .collect();
    let lone = headers[1].alternate_group;
    let all = (back_layout.video_tracks.iter().map(|t| &t.header))
        .chain(back_layout.other_tracks.iter().map(|t| &t.header));
    assert!(lone == 0 || all.filter(|h| h.alternate_group == lone).count() == 1);
    headers[1].alternate_group = first_layout.video_tracks[1].header.alternate_group;
    let first_headers: Vec<_> = first_layout
        .video_tracks
        .iter()
        .map(|t| t.header.clone())
        .collect();
    assert_eq!(headers, first_headers);

    // The schedule is still in the output's record.
    let ids: Vec<_> = (1..=3u32)
        .map(|track_id| NativeTrackId::Mp4 { track_id })
        .collect();
    let in_back = derive_record(&Job {
        source: &wanted,
        source_record: Some(&record),
        output: FileFacts::Mp4(&back_layout),
        plan: &to_mp4,
        new_ids: &new_ids(&wanted, &ids),
        fallback: None,
        timeline: Timeline::Unchanged,
    })
    .unwrap();
    let back_sidecar = dir.path().join("back/Clip.meedyameta");
    keep(&back_sidecar, &identity(&back, "mp4"), &in_back);
    let last = kept(
        &back_sidecar,
        &identity(&back, "mp4"),
        &FileFacts::Mp4(&back_layout),
    );
    assert_eq!(last.document.compositions[0].views[1].shown, Some(shown));
    assert_eq!(last.original, in_mkv.original);
}

#[test]
fn renamed_media_still_matches_and_damaged_media_does_not() {
    let dir = tempfile::tempdir().unwrap();
    let media = dir.path().join("Clip.mp4");
    let bytes: Vec<u8> = (0..4096u32).map(|n| (n % 251) as u8).collect();
    fs::write(&media, &bytes).unwrap();
    let sidecar = dir.path().join("Clip.meedyameta");
    let made = identity(&media, "mp4");
    save(&sidecar, &stamp(), &FileSettings::default(), |m| {
        m.add_entry(NewEntry::new(made.clone(), stamp(), vec![], vec![]))
            .map(drop)
    })
    .unwrap();
    let held = fs::read(&sidecar).unwrap();
    let m = manifest(&sidecar);

    let renamed = dir.path().join("Renamed.mp4");
    fs::rename(&media, &renamed).unwrap();
    let report = m.match_entry(&identity(&renamed, "mp4"));
    assert!(matches!(report.result, Match::SameFile(_)));
    assert!(
        report.notes.contains(&Reason::NameDiffers),
        "{:?}",
        report.notes
    );

    // One byte changed, then cut short: neither is the same file.
    let mut damaged = bytes.clone();
    damaged[100] ^= 0xFF;
    for content in [&damaged[..], &bytes[..1000]] {
        fs::write(&media, content).unwrap();
        let result = m.match_entry(&identity(&media, "mp4")).result;
        assert!(matches!(result, Match::Stale(_)), "{result:?}");
    }
    assert_eq!(fs::read(&sidecar).unwrap(), held);
}
