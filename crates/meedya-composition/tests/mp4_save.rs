// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.

//! Saving a layout into real MP4 and MOV files made here by `ffmpeg` from
//! test patterns (issue #171). Each tool that is not installed is skipped with
//! a printed reason. No player is tested.
#![cfg(feature = "mp4-save")]

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};

use meedya_composition::capability::Target;
use meedya_composition::isobmff::read_layout;
use meedya_composition::mp4_links::translate_layout_with_links;
use meedya_composition::mp4_save::*;
use meedya_composition::mp4_write::{ByteChange, Mp4WriteError};
use meedya_composition::output_plan::*;
use meedya_composition::source_facts::SourceFacts;
use meedya_composition::*;
use meedya_metadata::{LinkJournal, LinkRecord, SaveError, SaveSettings};

// ------------------------------------------------------------------ helpers

fn run(tool: &str, args: &[&str], file: &Path) -> Option<String> {
    let out = match Command::new(tool).args(args).arg(file).output() {
        Ok(out) => out,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            eprintln!("SKIPPED: {tool} is not installed");
            return None;
        }
        Err(e) => panic!("{tool}: {e}"),
    };
    assert!(
        out.status.success(),
        "{tool}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    Some(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Two video tracks (320x240 and 160x120) and sound. `None`: skipped.
fn make(path: &Path, codec: &str, extra: &[&str]) -> Option<()> {
    let out = Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "testsrc=s=320x240:r=25:d=1",
        ])
        .args(["-f", "lavfi", "-i", "testsrc2=s=160x120:r=25:d=1"])
        .args(["-f", "lavfi", "-i", "sine=d=1"])
        .args(["-map", "0", "-map", "1", "-map", "2", "-c:v", codec])
        .args(["-pix_fmt", "yuv420p", "-c:a", "aac"])
        .args(extra)
        .arg(path)
        .output();
    match out {
        Ok(out) if out.status.success() => Some(()),
        Ok(out) => {
            eprintln!(
                "SKIPPED: ffmpeg could not make a {codec} file: {}",
                String::from_utf8_lossy(&out.stderr)
            );
            // An encoder may be absent; the plain one never is.
            assert_ne!(codec, "mpeg4", "ffmpeg cannot make the plain test file");
            None
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            eprintln!("SKIPPED: ffmpeg is not installed");
            None
        }
        Err(e) => panic!("ffmpeg: {e}"),
    }
}

/// Every packet of every stream: its times and the hash of its bytes. Side
/// data is left out on purpose: it repeats the matrix. `None`: skipped.
fn packets(path: &Path) -> Option<String> {
    packets_with("ffprobe", path)
}

fn packets_with(tool: &str, path: &Path) -> Option<String> {
    run(
        tool,
        &[
            "-v",
            "error",
            "-show_packets",
            "-show_data_hash",
            "sha256",
            "-show_entries",
            "packet=stream_index,pts,dts,duration,size,data_hash",
            "-of",
            "compact",
        ],
        path,
    )
    .map(|all| {
        all.lines()
            .filter_map(|l| l.split("|side_data").next())
            .filter(|l| l.starts_with("packet"))
            .map(|l| format!("{l}\n"))
            .collect()
    })
}

#[test]
fn without_ffprobe_the_packet_comparison_is_skipped() {
    assert_eq!(packets_with("no-such-ffprobe", Path::new("x")), None);
}

fn id(n: u32) -> TrackId {
    TrackId::new(format!("track-{n}")).unwrap()
}

fn read(path: &Path) -> (VideoPresentation, SourceFacts) {
    let layout = read_layout(&std::fs::read(path).unwrap()).unwrap();
    let linked = translate_layout_with_links(AssetId::new("file").unwrap(), &layout).unwrap();
    let facts = SourceFacts::from_mp4(&linked, &layout);
    (linked.timed.translation.presentation.clone(), facts)
}

fn plan(doc: &VideoPresentation, facts: &SourceFacts) -> OutputPlan {
    let mut options = OutputOptions::default();
    options.loss_policy = LossPolicy::Allow(
        LossCode::ALL
            .into_iter()
            .filter(|c| c.can_be_allowed() && !c.is_request_only())
            .collect::<BTreeSet<_>>(),
    );
    let target = Target::new(facts.container.clone());
    let p = plan_output(doc, facts, &target, &options).unwrap();
    assert!(p.can_proceed(), "{:?}", p.blockers);
    p
}

/// The second picture, turned a quarter, in the top right corner.
fn add_inset(doc: &mut VideoPresentation) {
    let r = Rational::from_integer;
    let mut view = View::new(
        ViewSource::Track(id(2)),
        Rect::new(r(200), r(0), r(120), r(160)),
    );
    view.rotation = Rotation::Rotate90;
    view.fit = Fit::Stretch;
    doc.compositions[0].views.push(view);
}

/// Reads the file, adds the inset and plans.
fn planned(path: &Path) -> (VideoPresentation, OutputPlan) {
    let (mut doc, facts) = read(path);
    add_inset(&mut doc);
    let p = plan(&doc, &facts);
    (doc, p)
}

fn save(
    path: &Path,
    doc: &VideoPresentation,
    plan: &OutputPlan,
) -> Result<Mp4SaveOutcome, Mp4SaveError> {
    save_mp4_layout(path, doc, plan, &SaveSettings::default(), None)
}

fn changes_of(outcome: Mp4SaveOutcome) -> Vec<ByteChange> {
    match outcome {
        Mp4SaveOutcome::Saved { changes } => changes,
        other => panic!("{other:?}"),
    }
}

/// The new file is the old one with exactly the listed bytes replaced.
fn assert_only_these_changed(old: &[u8], new: &[u8], changes: &[ByteChange]) {
    assert!(!changes.is_empty());
    let mut expected = old.to_vec();
    for c in changes {
        let at = c.file_offset as usize..c.file_offset as usize + c.old_bytes.len();
        assert_eq!(&expected[at.clone()], c.old_bytes.as_slice());
        expected[at].copy_from_slice(&c.new_bytes);
    }
    assert!(expected == new, "other bytes differ");
}

fn files_in(dir: &Path) -> Vec<PathBuf> {
    let mut all: Vec<PathBuf> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    all.sort();
    all
}

/// What other programs read from the saved file. FFmpeg ignores layer and
/// alternate group, so those are asked of the others.
fn independent_readers_agree(path: &Path) {
    if let Some(out) = run(
        "ffprobe",
        &[
            "-v",
            "error",
            "-select_streams",
            "v:1",
            "-show_entries",
            "stream_disposition=default:stream_side_data=rotation",
            "-of",
            "compact",
        ],
        path,
    ) {
        assert!(out.contains("disposition:default=1"), "{out}");
        // ffprobe states the turn anticlockwise.
        assert!(out.contains("rotation=-90"), "{out}");
    }
    if let Some(out) = run("MP4Box", &["-std", "-diso"], path) {
        let headers: Vec<&str> = out
            .split("<TrackHeaderBox ")
            .skip(1)
            .map(|h| h.split("</TrackHeaderBox>").next().unwrap())
            .collect();
        assert_eq!(headers.len(), 3);
        assert!(headers[1].contains("Flags=\"3\""), "{}", headers[1]);
        // Turned a quarter clockwise, moved to the right edge of the inset.
        for part in [
            "m11=\"0x00000000\"",
            "m12=\"0x00010000\"",
            "m21=\"0xffff0000\"",
            "m31=\"0x01400000\"",
        ] {
            assert!(headers[1].contains(part), "{part}: {}", headers[1]);
        }
        // In front of the first picture: a smaller layer number (none is 0).
        let layer = |h: &str| -> i32 {
            h.split(" Layer=\"")
                .nth(1)
                .map_or(0, |s| s.split('"').next().unwrap().parse().unwrap())
        };
        assert!(layer(headers[1]) < layer(headers[0]), "{out}");
        assert!(!headers[0].contains("AlternateGroupID"), "{}", headers[0]);
        assert!(!headers[1].contains("AlternateGroupID"), "{}", headers[1]);
    }
    if let Some(out) = run("exiftool", &["-a", "-G1", "-s", "-n"], path) {
        let value = |group: &str, name: &str| {
            out.lines()
                .find(|l| l.starts_with(&format!("[{group}]")) && l.contains(name))
                .and_then(|l| l.split(": ").nth(1))
                .map(str::to_owned)
                .unwrap_or_else(|| panic!("no {group} {name}: {out}"))
        };
        assert_eq!(value("Track2", "MatrixStructure"), "0 1 0 -1 0 0 320 0 1");
        let layer = |g| value(g, "TrackLayer").parse::<i32>().unwrap();
        assert!(layer("Track2") < layer("Track1"));
    }
    if let Some(out) = run("mediainfo", &["--Inform=Video;%ID%=%Rotation%;"], path) {
        assert!(out.contains("2=90"), "{out}");
    }
}

// -------------------------------------------------------------------- saving

#[test]
fn saving_changes_only_the_planned_bytes_and_other_readers_agree() {
    let cases: [(&str, &str, &[&str]); 5] = [
        ("moov-last.mp4", "mpeg4", &[]),
        ("moov-first.mp4", "libx264", &["-movflags", "+faststart"]),
        ("moov-last.mov", "libx264", &[]),
        ("moov-first.mov", "libx264", &["-movflags", "+faststart"]),
        ("hevc.mp4", "libx265", &["-tag:v", "hvc1"]),
    ];
    for (name, codec, extra) in cases {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(name);
        if make(&path, codec, extra).is_none() {
            continue;
        }
        let old = std::fs::read(&path).unwrap();
        let before = packets(&path);
        let (doc, p) = planned(&path);
        let changes = changes_of(save(&path, &doc, &p).unwrap());
        let new = std::fs::read(&path).unwrap();
        assert_only_these_changed(&old, &new, &changes);
        assert_eq!(packets(&path), before, "{name}");
        assert!(before.as_ref().is_none_or(|b| !b.is_empty()), "{name}");
        assert_eq!(files_in(dir.path()), vec![path.clone()], "{name}");
        // Our own reader: both pictures, the inset turned and in front.
        let (after, facts) = read(&path);
        let views = &after.compositions[0].views;
        assert_eq!(views.len(), 2, "{name}");
        assert_eq!(views[1].source, ViewSource::Track(id(2)));
        assert_eq!(views[1].rotation, Rotation::Rotate90);
        assert_eq!(views[1].rect, doc.compositions[0].views[1].rect);
        independent_readers_agree(&path);
        // Saving what is there now changes nothing and replaces nothing.
        let again = plan(&after, &facts);
        let outcome = save(&path, &after, &again).unwrap();
        assert_eq!(outcome, Mp4SaveOutcome::Unchanged, "{name}");
        assert_eq!(std::fs::read(&path).unwrap(), new);
        assert_eq!(files_in(dir.path()), vec![path.clone()], "{name}");
    }
}

#[test]
fn a_fragmented_file_is_saved_correctly_or_refused() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("fragmented.mp4");
    let extra = ["-movflags", "frag_keyframe+empty_moov"];
    if make(&path, "mpeg4", &extra).is_none() {
        return;
    }
    let old = std::fs::read(&path).unwrap();
    assert!(read_layout(&old).unwrap().fragmented);
    let before = packets(&path);
    let (doc, p) = planned(&path);
    match save(&path, &doc, &p) {
        Ok(outcome) => {
            eprintln!("fragmented: saved");
            let new = std::fs::read(&path).unwrap();
            assert_only_these_changed(&old, &new, &changes_of(outcome));
            assert_eq!(packets(&path), before);
        }
        Err(e) => {
            eprintln!("fragmented: refused: {e}");
            assert_eq!(std::fs::read(&path).unwrap(), old);
        }
    }
}

// ------------------------------------------------------------------ refusals

/// Makes the plain file and a plan for it, runs `break_it`, and requires the
/// save to fail with the file exactly as `break_it` left it.
fn refused(break_it: impl FnOnce(&Path, Vec<u8>) -> Vec<u8>) -> Option<Mp4SaveError> {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.mp4");
    make(&path, "mpeg4", &[])?;
    let (doc, p) = planned(&path);
    let bytes = break_it(&path, std::fs::read(&path).unwrap());
    std::fs::write(&path, &bytes).unwrap();
    let error = save(&path, &doc, &p).unwrap_err();
    assert!(std::fs::read(&path).unwrap() == bytes, "the file changed");
    assert_eq!(files_in(dir.path()), vec![path]);
    Some(error)
}

fn why(error: Mp4SaveError) -> Mp4WriteError {
    match error {
        Mp4SaveError::Refused(e) => e,
        other => panic!("{other}"),
    }
}

fn find(bytes: &[u8], kind: &[u8; 4]) -> usize {
    bytes.windows(4).position(|w| w == kind).unwrap() - 4
}

#[test]
fn a_file_changed_since_it_was_read_is_refused() {
    let layer = |_: &Path, mut b: Vec<u8>| {
        let tkhd = find(&b, b"tkhd");
        b[tkhd + 41] = 5;
        b
    };
    if let Some(e) = refused(layer) {
        assert_eq!(why(e), Mp4WriteError::FileChangedSinceRead);
    }
}

#[test]
fn a_second_movie_box_is_refused() {
    let twice = |_: &Path, mut b: Vec<u8>| {
        let at = find(&b, b"moov");
        let len = u32::from_be_bytes(b[at..at + 4].try_into().unwrap()) as usize;
        let moov = b[at..at + len].to_vec();
        b.extend(moov);
        b
    };
    if let Some(e) = refused(twice) {
        assert_eq!(why(e), Mp4WriteError::MovieBoxRepeated);
    }
}

#[test]
fn a_file_without_a_file_type_box_is_refused_by_name() {
    // What an old MOV looks like: the movie box with no `ftyp` before it.
    let strip = |_: &Path, b: Vec<u8>| {
        let len = u32::from_be_bytes(b[0..4].try_into().unwrap()) as usize;
        b[len..].to_vec()
    };
    if let Some(e) = refused(strip) {
        assert_eq!(why(e), Mp4WriteError::NoFileTypeBox);
    }
}

#[test]
fn a_read_only_file_is_not_saved() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.mp4");
    if make(&path, "mpeg4", &[]).is_none() {
        return;
    }
    let (doc, p) = planned(&path);
    let old = std::fs::read(&path).unwrap();
    let mut permissions = std::fs::metadata(&path).unwrap().permissions();
    permissions.set_readonly(true);
    std::fs::set_permissions(&path, permissions.clone()).unwrap();
    let e = save(&path, &doc, &p).unwrap_err();
    assert!(
        matches!(&e, Mp4SaveError::NotSaved(f) if matches!(f.error(), Some(SaveError::ReadOnly { .. }))),
        "{e}"
    );
    assert_eq!(std::fs::read(&path).unwrap(), old);
    #[allow(clippy::permissions_set_readonly_false)]
    permissions.set_readonly(false);
    std::fs::set_permissions(&path, permissions).unwrap();
}

#[test]
fn a_blocked_plan_is_refused_without_opening_anything() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.mp4");
    if make(&path, "mpeg4", &[]).is_none() {
        return;
    }
    let (mut doc, facts) = read(&path);
    add_inset(&mut doc);
    let target = Target::new(facts.container.clone());
    let mut blocked = plan_output(&doc, &facts, &target, &OutputOptions::default()).unwrap();
    blocked.blockers.push(Blocker::RecordMissing);
    let e = save(&dir.path().join("not-there.mp4"), &doc, &blocked).unwrap_err();
    assert_eq!(why(e), Mp4WriteError::PlanBlocked);
}

// ------------------------------------------------------ cancel and hard links

#[derive(Default)]
struct Journal<'a> {
    records: RefCell<Vec<LinkRecord>>,
    /// Set as soon as the save asks for earlier records.
    cancel: Option<&'a AtomicBool>,
}

impl LinkJournal for Journal<'_> {
    fn save(&self, record: &LinkRecord) -> io::Result<()> {
        let mut records = self.records.borrow_mut();
        records.retain(|r| r.id() != record.id());
        records.push(record.clone());
        Ok(())
    }
    fn remove(&self, id: &str) -> io::Result<()> {
        self.records.borrow_mut().retain(|r| r.id() != id);
        Ok(())
    }
    fn records(&self) -> io::Result<Vec<LinkRecord>> {
        if let Some(cancel) = self.cancel {
            cancel.store(true, Ordering::Relaxed);
        }
        Ok(self.records.borrow().clone())
    }
}

#[test]
fn a_cancelled_save_leaves_the_original() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.mp4");
    if make(&path, "mpeg4", &[]).is_none() {
        return;
    }
    let (doc, p) = planned(&path);
    let old = std::fs::read(&path).unwrap();
    let cancel = AtomicBool::new(false);
    // Cancelled after the save has begun: the copy is made, changed and
    // checked, and then not swapped in.
    let journal = Journal {
        cancel: Some(&cancel),
        ..Journal::default()
    };
    for during in [true, false] {
        cancel.store(!during, Ordering::Relaxed);
        let settings = SaveSettings {
            cancel: Some(&cancel),
            journal: during.then_some(&journal as &dyn LinkJournal),
            ..Default::default()
        };
        let e = save_mp4_layout(&path, &doc, &p, &settings, None).unwrap_err();
        assert_eq!(e.code(), "not_saved", "{e}");
        assert_eq!(std::fs::read(&path).unwrap(), old);
        assert_eq!(files_in(dir.path()), vec![path.clone()]);
    }
}

#[test]
fn a_hard_linked_file_follows_the_save_settings() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.mp4");
    if make(&path, "mpeg4", &[]).is_none() {
        return;
    }
    let other = dir.path().join("b.mp4");
    std::fs::hard_link(&path, &other).unwrap();
    let (doc, p) = planned(&path);
    let old = std::fs::read(&path).unwrap();

    // No folders and no record store: nothing changes.
    let e = save(&path, &doc, &p).unwrap_err();
    assert_eq!(e.code(), "not_saved", "{e}");
    for name in [&path, &other] {
        assert_eq!(std::fs::read(name).unwrap(), old);
    }

    let journal = Journal::default();
    let settings = SaveSettings {
        link_folders: vec![dir.path().to_path_buf()],
        journal: Some(&journal),
        ..Default::default()
    };
    let changes = changes_of(save_mp4_layout(&path, &doc, &p, &settings, None).unwrap());
    for name in [&path, &other] {
        assert_only_these_changed(&old, &std::fs::read(name).unwrap(), &changes);
    }
    assert!(journal.records.borrow().is_empty());
    assert_eq!(files_in(dir.path()), vec![path, other]);
}

#[test]
fn the_codes_are_fixed() {
    assert_eq!(Mp4SaveOutcome::Unchanged.code(), "unchanged");
    let e = Mp4SaveError::from(Mp4WriteError::PlanBlocked);
    assert_eq!(e.code(), "refused");
}

// ------------------------------------------------------------------- groups

/// Where the `n`th `tkhd` box starts (from 0).
fn track_header(bytes: &[u8], n: usize) -> usize {
    bytes
        .windows(4)
        .enumerate()
        .filter(|(_, w)| w == b"tkhd")
        .nth(n)
        .unwrap()
        .0
        - 4
}

/// A main picture and two others in one alternates group, the second of them
/// on only when `both`. Then the group is put at 640x360 in the top right
/// corner. `None`: skipped.
fn group_inset(
    path: &Path,
    sizes: [&str; 2],
    both: bool,
) -> Option<(VideoPresentation, OutputPlan)> {
    let out = Command::new("ffmpeg")
        .args(["-v", "error"])
        .args(["-f", "lavfi", "-i", "testsrc=s=1280x720:r=5:d=0.4"])
        .args(["-f", "lavfi", "-i"])
        .arg(format!("testsrc2=s={}:r=5:d=0.4", sizes[0]))
        .args(["-f", "lavfi", "-i"])
        .arg(format!("testsrc2=s={}:r=5:d=0.4", sizes[1]))
        .args(["-map", "0", "-map", "1", "-map", "2", "-c:v", "mpeg4"])
        .arg(path)
        .output();
    match out {
        Ok(out) if out.status.success() => {}
        Ok(out) => panic!("ffmpeg: {}", String::from_utf8_lossy(&out.stderr)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            eprintln!("SKIPPED: ffmpeg is not installed");
            return None;
        }
        Err(e) => panic!("ffmpeg: {e}"),
    }
    // ffmpeg puts no video in a group: put the last two in group 1.
    let mut bytes = std::fs::read(path).unwrap();
    for (n, flags) in [(0, 3), (1, 3), (2, if both { 3 } else { 2 })] {
        let at = track_header(&bytes, n);
        bytes[at + 11] = flags;
        bytes[at + 43] = u8::from(n > 0);
    }
    std::fs::write(path, &bytes).unwrap();

    let (mut doc, facts) = read(path);
    let group = doc.alternate_groups[0].id.clone();
    let r = Rational::from_integer;
    let view = |source, x, y, w, h| {
        let mut v = View::new(source, Rect::new(r(x), r(y), r(w), r(h)));
        v.fit = Fit::Stretch;
        v
    };
    let views = vec![
        view(ViewSource::Track(id(1)), 0, 0, 1280, 720),
        view(ViewSource::AlternateGroup(group), 640, 0, 640, 360),
    ];
    // With both on and placed differently, the file gives no layout.
    assert_eq!(doc.compositions.is_empty(), both);
    if both {
        let c = Composition::new(
            CompositionId::new("inset").unwrap(),
            Provenance::Meedya,
            Canvas::new(r(1280), r(720)),
            views,
        );
        doc.default_composition = Some(c.id.clone());
        doc.compositions.push(c);
    } else {
        doc.compositions[0].views = views;
    }
    let p = plan(&doc, &facts);
    Some((doc, p))
}

#[test]
fn a_group_of_two_sizes_is_saved_and_read_back() {
    for both in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.mp4");
        // Scaled alone, 1920 and 3840 wide do not round to the same 640.
        let Some((doc, p)) = group_inset(&path, ["1920x1080", "3840x2160"], both) else {
            return;
        };
        changes_of(save(&path, &doc, &p).unwrap());
        let (after, _) = read(&path);
        let views = &after.compositions[0].views;
        assert_eq!(views.len(), 2, "both on: {both}");
        assert_eq!(
            views[1].source,
            ViewSource::AlternateGroup(after.alternate_groups[0].id.clone())
        );
        assert_eq!(after.alternate_groups[0].members, vec![id(2), id(3)]);
        // Within one scale step of the larger picture of what was asked.
        let near = |got: Rational, want: i64| {
            let off = got.numerator() as f64 / got.denominator() as f64 - want as f64;
            assert!(off.abs() <= 3840.0 / 65536.0, "{got} for {want}");
        };
        near(views[1].rect.width, 640);
        near(views[1].rect.height, 360);
    }
}

#[test]
fn a_group_that_cannot_be_placed_alike_is_not_saved() {
    for both in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.mp4");
        // 854 and 1920 wide can only share steps of 12.5 pixels.
        let Some((doc, p)) = group_inset(&path, ["854x480", "1920x1080"], both) else {
            return;
        };
        let old = std::fs::read(&path).unwrap();
        let e = save(&path, &doc, &p).unwrap_err();
        assert!(
            matches!(&e, Mp4SaveError::NotSaved(f)
                if matches!(f.error(), Some(SaveError::NotConfirmed { .. }))),
            "both on: {both}: {e}"
        );
        assert!(std::fs::read(&path).unwrap() == old);
        assert_eq!(files_in(dir.path()), vec![path]);
    }
}

// ------------------------------------------------------------------ aliases

/// The reason given is about the file the alias points to, not about the
/// alias file itself (which has no file type box).
#[cfg(target_os = "macos")]
#[test]
fn a_refusal_through_a_mac_alias_is_about_the_target() {
    use objc2_foundation::{NSString, NSURLBookmarkCreationOptions, NSURL};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.mp4");
    if make(&path, "mpeg4", &[]).is_none() {
        return;
    }
    let (doc, p) = planned(&path);
    // A chunk position far past the end: the media cannot be verified.
    let mut bytes = std::fs::read(&path).unwrap();
    let stco = find(&bytes, b"stco");
    bytes[stco + 16..stco + 20].copy_from_slice(&u32::MAX.to_be_bytes());
    std::fs::write(&path, &bytes).unwrap();

    let url = |p: &Path| NSURL::fileURLWithPath(&NSString::from_str(p.to_str().unwrap()));
    let alias = dir.path().join("alias.mp4");
    let data = url(&path)
        .bookmarkDataWithOptions_includingResourceValuesForKeys_relativeToURL_error(
            NSURLBookmarkCreationOptions::SuitableForBookmarkFile,
            None,
            None,
        )
        .expect("bookmark data");
    NSURL::writeBookmarkData_toURL_options_error(&data, &url(&alias), 0).expect("alias");

    let e = save(&alias, &doc, &p).unwrap_err();
    assert!(
        matches!(&e, Mp4SaveError::NotSaved(f) if f.to_string().contains("cannot be verified")),
        "{e}"
    );
    assert!(std::fs::read(&path).unwrap() == bytes);
}
