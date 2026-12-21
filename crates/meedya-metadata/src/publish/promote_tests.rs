// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.
//
// Tests of promoting a numbered set: SFW-C-07 (a later pass replaces the
// original, which is held, and the side files follow) and C-08 (overwrite off
// or no pass: nothing changes).

use std::path::Path;

use super::promote::*;
use super::set::Verdict;
use super::settings::{HoldPlace, PublishSettings};

struct Set {
    dir: tempfile::TempDir,
}

fn set_up() -> Set {
    let dir = tempfile::tempdir().unwrap();
    let lib = dir.path().join("lib");
    std::fs::create_dir_all(&lib).unwrap();
    std::fs::create_dir_all(dir.path().join("hold")).unwrap();
    for (n, b) in [
        ("01 Song.m4a", "old audio"),
        ("01 Song.ttml", "old words"),
        ("01 Song (2).m4a", "new audio"),
        ("01 Song (2).ttml", "new words"),
    ] {
        std::fs::write(lib.join(n), b).unwrap();
    }
    Set { dir }
}

fn pairs(lib: &Path) -> Vec<Promotion> {
    vec![
        Promotion::new(lib.join("01 Song (2).m4a"), lib.join("01 Song.m4a")),
        Promotion::new(lib.join("01 Song (2).ttml"), lib.join("01 Song.ttml")),
    ]
}

fn read(p: &Path) -> String {
    std::fs::read_to_string(p).unwrap()
}

#[test]
fn c07_a_passing_numbered_set_replaces_the_originals_which_are_held() {
    let s = set_up();
    let lib = s.dir.path().join("lib");
    let hold = s.dir.path().join("hold");
    let place = move |_: &Path| Some(HoldPlace::new(&hold));
    let settings = PublishSettings {
        overwrite: true,
        hold_place: Some(&place),
        ..Default::default()
    };
    let r = promote_numbered(&pairs(&lib), true, &Verdict::Passed, &settings);
    assert_eq!(r.promoted.len(), 2, "{r:?}");
    assert!(r.left.is_empty());
    assert_eq!(read(&lib.join("01 Song.m4a")), "new audio");
    assert_eq!(read(&lib.join("01 Song.ttml")), "new words");
    assert!(!lib.join("01 Song (2).m4a").exists());
    assert!(!lib.join("01 Song (2).ttml").exists());
    assert_eq!(
        std::fs::read_dir(s.dir.path().join("hold"))
            .unwrap()
            .count(),
        2
    );
}

#[test]
fn c07_where_the_original_is_gone_the_numbered_file_takes_its_name() {
    let s = set_up();
    let lib = s.dir.path().join("lib");
    std::fs::remove_file(lib.join("01 Song.ttml")).unwrap();
    let hold = s.dir.path().join("hold");
    let place = move |_: &Path| Some(HoldPlace::new(&hold));
    let settings = PublishSettings {
        overwrite: true,
        hold_place: Some(&place),
        ..Default::default()
    };
    let r = promote_numbered(&pairs(&lib), true, &Verdict::Passed, &settings);
    assert_eq!(r.promoted.len(), 2, "{r:?}");
    assert!(r.promoted[1].held.is_none());
    assert_eq!(read(&lib.join("01 Song.ttml")), "new words");
}

#[test]
fn c08_overwrite_off_or_no_pass_changes_nothing() {
    let s = set_up();
    let lib = s.dir.path().join("lib");
    let hold = s.dir.path().join("hold");
    let place = move |_: &Path| Some(HoldPlace::new(&hold));
    let off = PublishSettings {
        hold_place: Some(&place),
        ..Default::default()
    };
    let on = PublishSettings {
        overwrite: true,
        hold_place: Some(&place),
        ..Default::default()
    };
    let r = promote_numbered(&pairs(&lib), true, &Verdict::Passed, &off);
    assert!(r.promoted.is_empty());
    assert!(r.left.iter().all(|(_, w)| *w == LeftWhy::OverwriteOff));
    for v in [
        Verdict::NotFullyChecked { reason: "x".into() },
        Verdict::Failed { reason: "x".into() },
    ] {
        let r = promote_numbered(&pairs(&lib), true, &v, &on);
        assert!(r.promoted.is_empty());
        assert!(r.left.iter().all(|(_, w)| *w == LeftWhy::NotPassed));
    }
    assert_eq!(read(&lib.join("01 Song.m4a")), "old audio");
    assert_eq!(read(&lib.join("01 Song (2).m4a")), "new audio");
    assert_eq!(read(&lib.join("01 Song (2).ttml")), "new words");
}

#[test]
fn a_media_file_that_cannot_be_promoted_keeps_its_side_files_numbered() {
    let s = set_up();
    let lib = s.dir.path().join("lib");
    // No hold place: replacing the existing media file is refused.
    let settings = PublishSettings {
        overwrite: true,
        ..Default::default()
    };
    let r = promote_numbered(&pairs(&lib), true, &Verdict::Passed, &settings);
    assert!(r.promoted.is_empty());
    assert!(matches!(r.left[0].1, LeftWhy::Refused(_)));
    assert_eq!(r.left[1].1, LeftWhy::MediaNotPromoted);
    assert_eq!(read(&lib.join("01 Song.ttml")), "old words");
}

/// A set is never left split: when a side file cannot be promoted after the
/// media file was, the media file goes back under its numbered name and the
/// original at its own.
#[test]
fn a_side_file_that_fails_after_the_media_file_rolls_the_set_back() {
    let s = set_up();
    let lib = s.dir.path().join("lib");
    let hold = s.dir.path().join("hold");
    // The side file's numbered copy has vanished: it cannot be promoted.
    std::fs::remove_file(lib.join("01 Song (2).ttml")).unwrap();
    let place = move |_: &Path| Some(HoldPlace::new(&hold));
    let journal = super::write_journal::MemoryJournal::default();
    let settings = PublishSettings {
        overwrite: true,
        hold_place: Some(&place),
        journal: Some(&journal),
        ..Default::default()
    };
    let r = promote_numbered(&pairs(&lib), true, &Verdict::Passed, &settings);
    assert!(r.promoted.is_empty(), "{r:?}");
    assert!(r
        .left
        .iter()
        .any(|(_, why)| matches!(why, LeftWhy::SetRolledBack(_))));
    assert_eq!(read(&lib.join("01 Song.m4a")), "old audio");
    assert_eq!(read(&lib.join("01 Song (2).m4a")), "new audio");
    assert_eq!(read(&lib.join("01 Song.ttml")), "old words");
    // The hold of the media file is gone with its record.
    assert_eq!(
        std::fs::read_dir(s.dir.path().join("hold"))
            .unwrap()
            .count(),
        0
    );
}

// ---- undoing a promotion ----

use super::hold::HeldFile;
use super::write_journal::{HoldMethod, MemoryJournal, WriteJournal, WriteRecord};

fn held(hold_name: &Path, original: &Path, method: HoldMethod, several: bool) -> HeldFile {
    let mut h = HeldFile {
        record_id: "held-1".into(),
        hold_name: hold_name.into(),
        original_name: original.into(),
        method,
        completed_at: 0,
        original_had_several_names: several,
    };
    h.record_id = "held-1".into();
    h
}

/// A promotion as `promote_numbered` leaves it: the new file at the real name,
/// the original held.
fn promoted(s: &Set, method: HoldMethod, several: bool) -> Promoted {
    let lib = s.dir.path().join("lib");
    let hold = s.dir.path().join("hold").join("id-01 Song.m4a");
    std::fs::write(&hold, "old audio").unwrap();
    // The real name holds the new content; the numbered name is free.
    std::fs::rename(lib.join("01 Song (2).m4a"), lib.join("01 Song.m4a")).unwrap();
    Promoted {
        from: lib.join("01 Song (2).m4a"),
        to: lib.join("01 Song.m4a"),
        held: Some(held(&hold, &lib.join("01 Song.m4a"), method, several)),
    }
}

#[test]
fn undoing_a_hold_on_another_drive_copies_the_original_back() {
    let s = set_up();
    let lib = s.dir.path().join("lib");
    let done = promoted(&s, HoldMethod::Copy, false);
    // The numbered name takes the new file back, as `undo` does first.
    std::fs::rename(&done.to, &done.from).unwrap();
    // The drive cannot rename across: the original is copied back.
    let step = |_: &Path, _: &Path| Err("cross-device".to_string());
    let held = done.held.as_ref().unwrap();
    put_original_back(held, &done.to, &step).unwrap();
    assert_eq!(read(&lib.join("01 Song.m4a")), "old audio");
    assert!(!held.hold_name.exists(), "the held copy was left behind");
}

#[test]
fn a_copy_back_that_fails_part_way_leaves_no_truncated_file_at_the_name() {
    let s = set_up();
    let lib = s.dir.path().join("lib");
    let done = promoted(&s, HoldMethod::Copy, false);
    // The numbered name takes the new file back, as `undo` does first.
    std::fs::rename(&done.to, &done.from).unwrap();
    let step = |_: &Path, _: &Path| Err("cross-device".to_string());
    let held = done.held.as_ref().unwrap();
    let failed = crate::fault::with(
        |step| match step {
            crate::fault::Step::CopiedBack => Err(std::io::Error::other("disk full")),
            _ => Ok(()),
        },
        || put_original_back(held, &done.to, &step),
    )
    .unwrap();
    assert!(failed.is_err());
    assert!(!lib.join("01 Song.m4a").exists(), "a truncated copy stayed");
    assert_eq!(std::fs::read(&held.hold_name).unwrap(), b"old audio");
}

/// The held original cannot be put back (it has vanished): the new file goes
/// back to its real name, and the report says it is still promoted.
#[test]
fn an_undo_that_cannot_put_the_original_back_restores_the_promotion_and_says_so() {
    let s = set_up();
    let lib = s.dir.path().join("lib");
    let done = promoted(&s, HoldMethod::Link, false);
    std::fs::remove_file(&done.held.as_ref().unwrap().hold_name).unwrap();
    let failed = undo(&done, &PublishSettings::default()).unwrap_err();
    assert!(failed.still_promoted, "{}", failed.text);
    assert_eq!(read(&lib.join("01 Song.m4a")), "new audio");
    assert!(!lib.join("01 Song (2).m4a").exists());
}

#[test]
fn an_original_with_several_names_is_not_half_undone() {
    let s = set_up();
    let lib = s.dir.path().join("lib");
    let done = promoted(&s, HoldMethod::Link, true);
    let failed = undo(&done, &PublishSettings::default()).unwrap_err();
    assert!(failed.still_promoted);
    assert!(
        failed
            .text
            .contains(&done.held.as_ref().unwrap().hold_name.display().to_string()),
        "{}",
        failed.text
    );
    // Nothing moved.
    assert_eq!(read(&lib.join("01 Song.m4a")), "new audio");
    assert_eq!(read(&done.held.unwrap().hold_name), "old audio");
}

/// A store whose removal always fails.
struct CannotRemove(MemoryJournal);

impl WriteJournal for CannotRemove {
    fn save(&self, record: &WriteRecord) -> std::io::Result<()> {
        self.0.save(record)
    }
    fn remove(&self, _: &str) -> std::io::Result<()> {
        Err(std::io::Error::other("the store refused"))
    }
    fn records(&self) -> std::io::Result<Vec<WriteRecord>> {
        self.0.records()
    }
}

#[test]
fn a_record_that_cannot_be_removed_is_a_note_not_a_split_set() {
    let s = set_up();
    let lib = s.dir.path().join("lib");
    let done = promoted(&s, HoldMethod::Link, false);
    let journal = CannotRemove(MemoryJournal::default());
    let settings = PublishSettings {
        journal: Some(&journal),
        ..Default::default()
    };
    let note = undo(&done, &settings).unwrap().expect("a note");
    assert!(note.contains("record of the hold"), "{note}");
    // Everything is back.
    assert_eq!(read(&lib.join("01 Song.m4a")), "old audio");
    assert_eq!(read(&lib.join("01 Song (2).m4a")), "new audio");
}
