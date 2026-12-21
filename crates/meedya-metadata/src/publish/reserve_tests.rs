// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.
//
// Tests of reserving a name (SFW-L-04, L-06, L-07, L-08, L-11). The real killed
// processes are in `kill_tests` (Mode::Reservation).

use std::path::PathBuf;

use super::one::*;
use super::reserve::*;
use super::settings::*;
use super::write_journal::{MemoryJournal, WriteJournal, WriteRecord};
use crate::fault::{self, Step};

const CONTENT: &[u8] = b"a finished song, checked and complete";

fn fixture() -> (tempfile::TempDir, PathBuf, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let temp = dir.path().join(".staged-01 Song.m4a");
    let name = dir.path().join("01 Song.m4a");
    std::fs::write(&temp, CONTENT).unwrap();
    (dir, temp, name)
}

/// A drive that can neither rename nor link without overwriting.
fn on_such_a_drive<T>(run: impl FnOnce() -> T) -> T {
    fault::refuse_no_replace(true);
    fault::refuse_hard_links(true);
    let out = run();
    fault::refuse_no_replace(false);
    fault::refuse_hard_links(false);
    out
}

/// SFW-L-04: allowed, with a warning; refused when switched off.
#[test]
fn a_name_is_reserved_when_the_drive_allows_it_and_it_is_said() {
    let (_dir, temp, name) = fixture();
    let journal = MemoryJournal::default();
    let warned = std::cell::RefCell::new(Vec::new());
    let warn = |w: &PublishWarning| warned.borrow_mut().push(format!("{w:?}"));
    let settings = PublishSettings {
        journal: Some(&journal),
        on_warning: Some(&warn),
        ..Default::default()
    };
    let done = on_such_a_drive(|| publish_one(&temp, &name, &settings)).unwrap();
    assert_eq!(done.method, PublishMethod::Reservation);
    assert_eq!(std::fs::read(&name).unwrap(), CONTENT);
    assert!(!temp.exists());
    assert!(journal.records().unwrap().is_empty());
    assert_eq!(warned.borrow().len(), 1);
}

#[test]
fn reserving_is_refused_when_switched_off_and_the_file_is_kept() {
    let (_dir, temp, name) = fixture();
    let journal = MemoryJournal::default();
    let limits = DriveLimits {
        placeholder_publish: false,
        ..Default::default()
    };
    let settings = PublishSettings {
        journal: Some(&journal),
        drive_limits: limits,
        ..Default::default()
    };
    let out = on_such_a_drive(|| publish_one(&temp, &name, &settings));
    assert!(matches!(out, Err(PublishError::Refused { .. })));
    assert_eq!(std::fs::read(&temp).unwrap(), CONTENT);
    assert!(!name.exists());
}

/// SFW-L-08: refused without exclusive creation, and without a record store.
#[test]
fn reserving_is_refused_without_exclusive_creation_or_a_record_store() {
    let (_dir, temp, name) = fixture();
    let journal = MemoryJournal::default();
    let settings = PublishSettings {
        journal: Some(&journal),
        ..Default::default()
    };
    fault::refuse_exclusive_create(true);
    let out = on_such_a_drive(|| publish_one(&temp, &name, &settings));
    fault::refuse_exclusive_create(false);
    assert!(matches!(out, Err(PublishError::Refused { .. })));
    assert!(!name.exists());
    assert!(journal.records().unwrap().is_empty());

    let out = on_such_a_drive(|| publish_one(&temp, &name, &PublishSettings::default()));
    assert!(matches!(out, Err(PublishError::Refused { .. })));
    assert_eq!(std::fs::read(&temp).unwrap(), CONTENT);
}

/// SFW-L-06: a name taken before, or a placeholder changed before the rename,
/// is never overwritten.
#[test]
fn a_taken_name_is_not_overwritten_by_a_reservation() {
    let (_dir, temp, name) = fixture();
    std::fs::write(&name, b"someone else's").unwrap();
    let journal = MemoryJournal::default();
    let settings = PublishSettings {
        journal: Some(&journal),
        ..Default::default()
    };
    let out = on_such_a_drive(|| publish_one(&temp, &name, &settings));
    assert!(matches!(out, Err(PublishError::NameTaken { .. })));
    assert_eq!(std::fs::read(&name).unwrap(), b"someone else's");
    assert_eq!(std::fs::read(&temp).unwrap(), CONTENT);
    assert!(journal.records().unwrap().is_empty());
}

#[cfg(not(windows))]
#[test]
fn a_placeholder_written_to_before_the_rename_is_not_overwritten() {
    let (_dir, temp, name) = fixture();
    let journal = MemoryJournal::default();
    let settings = PublishSettings {
        journal: Some(&journal),
        ..Default::default()
    };
    let target = name.clone();
    let out = on_such_a_drive(|| {
        fault::with(
            move |step| {
                if step == Step::PlaceholderRecorded {
                    std::fs::write(&target, b"written by another program").unwrap();
                }
                Ok(())
            },
            || publish_one(&temp, &name, &settings),
        )
        .unwrap()
    });
    assert!(matches!(out, Err(PublishError::NameTaken { .. })));
    assert_eq!(std::fs::read(&name).unwrap(), b"written by another program");
    assert_eq!(std::fs::read(&temp).unwrap(), CONTENT);
}

#[cfg(not(windows))]
#[test]
fn a_placeholder_replaced_before_the_rename_is_not_overwritten() {
    let (_dir, temp, name) = fixture();
    let journal = MemoryJournal::default();
    let settings = PublishSettings {
        journal: Some(&journal),
        ..Default::default()
    };
    let target = name.clone();
    let out = on_such_a_drive(|| {
        fault::with(
            move |step| {
                if step == Step::PlaceholderRecorded {
                    // Replaced by a different, empty file.
                    let other = target.with_extension("other");
                    std::fs::write(&other, b"").unwrap();
                    std::fs::rename(&other, &target).unwrap();
                }
                Ok(())
            },
            || publish_one(&temp, &name, &settings),
        )
        .unwrap()
    });
    assert!(matches!(out, Err(PublishError::NameTaken { .. })));
    assert!(name.exists());
    assert_eq!(std::fs::read(&temp).unwrap(), CONTENT);
}

/// Windows holds the placeholder open so that nothing else can open it, write
/// to it or rename another file over it: the two interferences above are
/// refused by the system, and the publish goes through.
#[cfg(windows)]
#[test]
fn nobody_can_write_to_or_replace_a_placeholder_on_windows() {
    let (_dir, temp, name) = fixture();
    let journal = MemoryJournal::default();
    let settings = PublishSettings {
        journal: Some(&journal),
        ..Default::default()
    };
    let target = name.clone();
    let out = on_such_a_drive(|| {
        fault::with(
            move |step| {
                if step == Step::PlaceholderRecorded {
                    assert!(std::fs::write(&target, b"written by another program").is_err());
                    let other = target.with_extension("other");
                    std::fs::write(&other, b"").unwrap();
                    assert!(std::fs::rename(&other, &target).is_err());
                    std::fs::remove_file(&other).unwrap();
                }
                Ok(())
            },
            || publish_one(&temp, &name, &settings),
        )
        .unwrap()
    });
    out.unwrap();
    assert_eq!(std::fs::read(&name).unwrap(), CONTENT);
}

fn stopped_at(step: Step) -> (tempfile::TempDir, PathBuf, PathBuf, MemoryJournal) {
    let (dir, temp, name) = fixture();
    let journal = MemoryJournal::default();
    let settings = PublishSettings {
        journal: Some(&journal),
        ..Default::default()
    };
    let out = on_such_a_drive(|| {
        fault::with(
            move |s| {
                if s == step {
                    Err(std::io::Error::other("stopped"))
                } else {
                    Ok(())
                }
            },
            || publish_one(&temp, &name, &settings),
        )
        .unwrap()
    });
    assert!(out.is_err());
    (dir, temp, name, journal)
}

/// SFW-L-07: a recorded, empty placeholder of ours is removed by recovery.
#[test]
fn recovery_removes_a_recorded_empty_placeholder() {
    let (_dir, temp, name, journal) = stopped_at(Step::PlaceholderRecorded);
    assert_eq!(std::fs::metadata(&name).unwrap().len(), 0);
    let found = recover_reservations(&journal).unwrap();
    assert!(matches!(found[..], [Recovery::PlaceholderRemoved { .. }]));
    assert!(!name.exists());
    assert_eq!(std::fs::read(&temp).unwrap(), CONTENT);
    assert!(journal.records().unwrap().is_empty());
}

#[test]
fn recovery_leaves_a_placeholder_someone_wrote_to() {
    let (_dir, _temp, name, journal) = stopped_at(Step::PlaceholderRecorded);
    std::fs::write(&name, b"not ours any more").unwrap();
    let found = recover_reservations(&journal).unwrap();
    assert!(matches!(found[..], [Recovery::NameTakenByOthers { .. }]));
    assert_eq!(std::fs::read(&name).unwrap(), b"not ours any more");
}

/// SFW-L-11: only the intention was recorded: never removed by itself.
#[test]
fn an_unrecorded_placeholder_is_reported_and_removed_only_on_request() {
    let (_dir, temp, name, journal) = stopped_at(Step::PlaceholderMade);
    assert!(name.exists());
    let found = recover_reservations(&journal).unwrap();
    assert!(matches!(
        found[..],
        [Recovery::PlaceholderNeedsPerson { .. }]
    ));
    assert!(name.exists(), "removed without being asked");
    // The record stays, so the next run reports it again.
    assert_eq!(journal.records().unwrap().len(), 1);
    assert!(remove_placeholder_on_request(&name, &journal).unwrap());
    assert!(!name.exists());
    assert!(journal.records().unwrap().is_empty());
    assert_eq!(std::fs::read(&temp).unwrap(), CONTENT);
}

#[test]
fn a_file_with_content_is_never_removed_on_request() {
    let (_dir, _temp, name, journal) = stopped_at(Step::PlaceholderMade);
    std::fs::write(&name, b"content").unwrap();
    assert!(!remove_placeholder_on_request(&name, &journal).unwrap());
    assert_eq!(std::fs::read(&name).unwrap(), b"content");
}

#[test]
fn a_crash_before_anything_stands_there_needs_no_cleaning() {
    // A real crash leaves the intention recorded and nothing at the name (a
    // publish that merely failed there removes its own record).
    let (_dir, temp, name) = fixture();
    let journal = MemoryJournal::default();
    journal
        .save(&WriteRecord::Reserve(super::write_journal::ReserveRecord {
            id: "r1".into(),
            temp: temp.clone(),
            final_name: name.clone(),
            finished: super::write_journal::FileIdentity { volume: 1, file: 2 },
            placeholder: None,
        }))
        .unwrap();
    assert!(!name.exists());
    let found = recover_reservations(&journal).unwrap();
    assert!(
        matches!(found[..], [Recovery::NothingToClean { .. }]),
        "{found:?}"
    );
    assert!(journal.records().unwrap().is_empty());
}

#[test]
fn recovery_recognises_a_finished_publish() {
    let (_dir, temp, name, journal) = stopped_at(Step::PlaceholderChecked);
    // The crash came after the check: now the rename happens by hand.
    std::fs::rename(&temp, &name).unwrap();
    let found = recover_reservations(&journal).unwrap();
    assert!(matches!(found[..], [Recovery::Published { .. }]));
    assert_eq!(std::fs::read(&name).unwrap(), CONTENT);
}

// ---- A drive that gives no file numbers (FAT, exFAT, some network drives) ----

fn reserve_record(
    dir: &std::path::Path,
    finished: (u64, u64),
    placeholder: Option<(u64, u64)>,
) -> (MemoryJournal, PathBuf, PathBuf) {
    let temp = dir.join(".staged.m4a");
    let name = dir.join("01 Song.m4a");
    std::fs::write(&temp, CONTENT).unwrap();
    let journal = MemoryJournal::default();
    let mut record = super::write_journal::ReserveRecord {
        id: "r1".into(),
        temp: temp.clone(),
        final_name: name.clone(),
        finished: finished.into(),
        placeholder: placeholder.map(Into::into),
    };
    record.id = "r1".into();
    journal.save(&WriteRecord::Reserve(record)).unwrap();
    (journal, temp, name)
}

/// What such a drive answers for every file.
fn no_numbers(_: &std::path::Path) -> Option<super::write_journal::FileIdentity> {
    Some((7, 0).into())
}

#[test]
fn without_file_numbers_an_empty_recorded_placeholder_is_removed() {
    let dir = tempfile::tempdir().unwrap();
    let (journal, temp, name) = reserve_record(dir.path(), (7, 0), Some((7, 0)));
    std::fs::write(&name, b"").unwrap();
    let found = recover_reservations_with(&journal, &no_numbers).unwrap();
    assert!(
        matches!(found[..], [Recovery::PlaceholderRemoved { .. }]),
        "{found:?}"
    );
    assert!(!name.exists());
    assert_eq!(std::fs::read(&temp).unwrap(), CONTENT);
    assert!(journal.records().unwrap().is_empty());
}

#[test]
fn without_file_numbers_a_file_with_content_is_never_taken_for_ours_or_for_the_finished_one() {
    let dir = tempfile::tempdir().unwrap();
    let (journal, _temp, name) = reserve_record(dir.path(), (7, 0), Some((7, 0)));
    // Identical "numbers" prove nothing: this is somebody else's file.
    std::fs::write(&name, b"somebody else's song").unwrap();
    let found = recover_reservations_with(&journal, &no_numbers).unwrap();
    assert!(
        matches!(found[..], [Recovery::NameTakenByOthers { .. }]),
        "{found:?}"
    );
    assert_eq!(std::fs::read(&name).unwrap(), b"somebody else's song");
}

#[test]
fn without_file_numbers_an_unrecorded_empty_file_still_needs_a_person() {
    let dir = tempfile::tempdir().unwrap();
    let (journal, _temp, name) = reserve_record(dir.path(), (7, 0), None);
    std::fs::write(&name, b"").unwrap();
    let found = recover_reservations_with(&journal, &no_numbers).unwrap();
    assert!(
        matches!(found[..], [Recovery::PlaceholderNeedsPerson { .. }]),
        "{found:?}"
    );
    assert!(name.exists());
    assert_eq!(journal.records().unwrap().len(), 1);
}

#[test]
fn with_file_numbers_an_empty_file_that_is_not_ours_is_left_alone() {
    let dir = tempfile::tempdir().unwrap();
    let (journal, _temp, name) = reserve_record(dir.path(), (7, 5), Some((7, 6)));
    std::fs::write(&name, b"").unwrap();
    // The name now holds file 9, not our placeholder 6 and not the finished 5.
    let found = recover_reservations_with(&journal, &|_| Some((7, 9).into())).unwrap();
    assert!(
        matches!(found[..], [Recovery::NameTakenByOthers { .. }]),
        "{found:?}"
    );
    assert!(name.exists());
}
