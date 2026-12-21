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
#[cfg(unix)]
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
