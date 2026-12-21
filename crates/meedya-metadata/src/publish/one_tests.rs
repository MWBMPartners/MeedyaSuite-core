// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.
//
// Tests of publishing one file: SFW-B-01, B-02, B-03, B-08, G-05, G-06 and the
// record store. Real killed processes are in `publish_kill_tests`.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use super::one::*;
use super::settings::*;
use super::write_journal::{MemoryJournal, WriteJournal, WriteRecord};
use crate::fault::{self, Step};

const CONTENT: &[u8] = b"a finished song, checked and complete";

struct Fixture {
    dir: tempfile::TempDir,
    temp: PathBuf,
    final_name: PathBuf,
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let temp = dir.path().join(".staged-01 Song.m4a");
    let final_name = dir.path().join("01 Song.m4a");
    std::fs::write(&temp, CONTENT).unwrap();
    Fixture {
        dir,
        temp,
        final_name,
    }
}

/// The first name matches what a reader would see: absent or complete.
fn whole_or_absent(path: &std::path::Path) {
    match std::fs::read(path) {
        Ok(bytes) => assert_eq!(bytes, CONTENT, "{} holds a partial file", path.display()),
        Err(e) => assert_eq!(e.kind(), std::io::ErrorKind::NotFound),
    }
}

fn leftovers(f: &Fixture) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(f.dir.path())
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

/// SFW-B-01: the final name appears only once the file is complete.
#[test]
fn the_final_name_appears_only_when_the_file_is_complete() {
    let f = fixture();
    let seen = Rc::new(RefCell::new(Vec::new()));
    let (hook_seen, name) = (seen.clone(), f.final_name.clone());
    let done = fault::with(
        move |step| {
            hook_seen.borrow_mut().push((step, name.exists()));
            Ok(())
        },
        || publish_one(&f.temp, &f.final_name, &PublishSettings::default()),
    )
    .unwrap()
    .unwrap();
    assert_eq!(done.method, PublishMethod::Rename);
    assert!(!done.copied_across_drives);
    assert_eq!(std::fs::read(&f.final_name).unwrap(), CONTENT);
    assert!(!f.temp.exists());
    assert_eq!(leftovers(&f), ["01 Song.m4a"]);
    // The name was absent at every step before the rename.
    let seen = seen.borrow();
    for (step, exists) in seen.iter() {
        match step {
            Step::FileFlushed | Step::Publish => assert!(!exists, "{step:?}"),
            Step::Published | Step::FolderFlushed => assert!(exists, "{step:?}"),
            _ => {}
        }
    }
}

/// SFW-G-05: the file is flushed before publishing, the folder after.
#[test]
fn the_file_is_flushed_before_publishing_and_the_folder_after() {
    let f = fixture();
    let order = Rc::new(RefCell::new(Vec::new()));
    let hook_order = order.clone();
    fault::with(
        move |step| {
            hook_order.borrow_mut().push(step);
            Ok(())
        },
        || publish_one(&f.temp, &f.final_name, &PublishSettings::default()).unwrap(),
    )
    .unwrap();
    assert_eq!(
        *order.borrow(),
        [
            Step::FileFlushed,
            Step::Publish,
            Step::Published,
            Step::FolderFlushed
        ]
    );
}

/// SFW-B-02: stopped at each step, by an error or a crash, the final name never
/// holds a partial file and the finished file is still there.
#[test]
fn a_failure_or_crash_at_each_step_leaves_no_partial_file() {
    for crash in [false, true] {
        for stop in [Step::FileFlushed, Step::Publish, Step::Published] {
            let f = fixture();
            let temp_before = f.temp.clone();
            let outcome = fault::with(
                move |step| {
                    if step == stop {
                        if crash {
                            fault::crash();
                        }
                        return Err(std::io::ErrorKind::TimedOut.into());
                    }
                    Ok(())
                },
                || publish_one(&f.temp, &f.final_name, &PublishSettings::default()),
            );
            whole_or_absent(&f.final_name);
            // Either the file has its name, or it is still where it was.
            assert!(
                f.final_name.exists() || temp_before.exists(),
                "{stop:?} (crash {crash}) lost the file"
            );
            if let Some(Err(e)) = outcome {
                if stop != Step::Published {
                    assert!(matches!(e, PublishError::Io { .. }), "{e}");
                }
            }
        }
    }
}

/// SFW-B-03: a file already stands at the name, including one that appears
/// just before publishing: it is untouched and the new file is kept.
#[test]
fn a_taken_name_is_never_overwritten() {
    // Already there.
    let f = fixture();
    std::fs::write(&f.final_name, b"somebody's song").unwrap();
    let e = publish_one(&f.temp, &f.final_name, &PublishSettings::default()).unwrap_err();
    assert!(matches!(e, PublishError::NameTaken { .. }));
    assert_eq!(std::fs::read(&f.final_name).unwrap(), b"somebody's song");
    assert_eq!(std::fs::read(&f.temp).unwrap(), CONTENT);

    // Appears between the early check and the rename.
    let f = fixture();
    let name = f.final_name.clone();
    let out = fault::with(
        move |step| {
            if step == Step::Publish {
                std::fs::write(&name, b"just arrived").unwrap();
            }
            Ok(())
        },
        || publish_one(&f.temp, &f.final_name, &PublishSettings::default()),
    )
    .unwrap();
    assert!(matches!(out, Err(PublishError::NameTaken { .. })));
    assert_eq!(std::fs::read(&f.final_name).unwrap(), b"just arrived");
    assert_eq!(std::fs::read(&f.temp).unwrap(), CONTENT);
}

/// SFW-G-02 (the part about new files): nothing is written through a shortcut.
#[cfg(unix)]
#[test]
fn a_shortcut_at_the_name_counts_as_taken_and_is_never_written_through() {
    let f = fixture();
    let target = f.dir.path().join("elsewhere.m4a");
    std::fs::write(&target, b"the target").unwrap();
    std::os::unix::fs::symlink(&target, &f.final_name).unwrap();
    let e = publish_one(&f.temp, &f.final_name, &PublishSettings::default()).unwrap_err();
    assert!(matches!(e, PublishError::NameTaken { .. }));
    assert_eq!(std::fs::read(&target).unwrap(), b"the target");
    assert!(f
        .final_name
        .symlink_metadata()
        .unwrap()
        .file_type()
        .is_symlink());
    assert!(f.temp.exists());

    // A broken shortcut too, even when it appears at the last moment.
    let f = fixture();
    let (name, gone) = (f.final_name.clone(), f.dir.path().join("gone"));
    let out = fault::with(
        move |step| {
            if step == Step::Publish {
                std::os::unix::fs::symlink(&gone, &name).unwrap();
            }
            Ok(())
        },
        || publish_one(&f.temp, &f.final_name, &PublishSettings::default()),
    )
    .unwrap();
    assert!(matches!(out, Err(PublishError::NameTaken { .. })));
    assert!(!f.dir.path().join("gone").exists());
    assert!(f.temp.exists());
}

/// A drive that cannot rename without overwriting uses a hard link instead,
/// with one warning, and still never overwrites.
#[test]
fn a_drive_that_cannot_rename_without_overwriting_publishes_by_link() {
    let f = fixture();
    fault::refuse_no_replace(true);
    let told = RefCell::new(Vec::new());
    let tell = |w: &PublishWarning| told.borrow_mut().push(w.clone());
    let settings = PublishSettings {
        on_warning: Some(&tell),
        ..Default::default()
    };
    let done = publish_one(&f.temp, &f.final_name, &settings);
    // A taken name is still refused by the link.
    std::fs::write(f.dir.path().join("two.tmp"), CONTENT).unwrap();
    std::fs::write(f.dir.path().join("02 Song.m4a"), b"theirs").unwrap();
    let taken = publish_one(
        &f.dir.path().join("two.tmp"),
        &f.dir.path().join("02 Song.m4a"),
        &settings,
    );
    fault::refuse_no_replace(false);
    let done = done.unwrap();
    assert_eq!(done.method, PublishMethod::Link);
    assert_eq!(std::fs::read(&f.final_name).unwrap(), CONTENT);
    assert!(!f.temp.exists());
    assert_eq!(told.borrow().len(), 1);
    assert!(matches!(taken, Err(PublishError::NameTaken { .. })));
    assert_eq!(
        std::fs::read(f.dir.path().join("02 Song.m4a")).unwrap(),
        b"theirs"
    );
}

/// SFW-B-08: a source on another drive is copied beside the final name,
/// proved identical, then published; the source stays for the caller.
#[test]
fn a_file_from_another_drive_is_copied_checked_and_published() {
    let f = fixture();
    fault::play_other_drive(true);
    let done = publish_one(&f.temp, &f.final_name, &PublishSettings::default());
    fault::play_other_drive(false);
    let done = done.unwrap();
    assert!(done.copied_across_drives);
    assert_eq!(std::fs::read(&f.final_name).unwrap(), CONTENT);
    // The source is still there; no temporary of ours is.
    assert_eq!(std::fs::read(&f.temp).unwrap(), CONTENT);
    assert!(leftovers(&f)
        .iter()
        .all(|n| n == "01 Song.m4a" || n == ".staged-01 Song.m4a"));
}

#[test]
fn a_copy_that_differs_from_its_source_is_never_published() {
    let f = fixture();
    let temp = f.temp.clone();
    fault::play_other_drive(true);
    let out = fault::with(
        move |step| {
            if step == Step::CrossCopied {
                // The source changes after it was copied: the copy no longer
                // matches it.
                std::fs::write(&temp, b"changed after the copy").unwrap();
            }
            Ok(())
        },
        || publish_one(&f.temp, &f.final_name, &PublishSettings::default()),
    );
    fault::play_other_drive(false);
    assert!(matches!(
        out.unwrap(),
        Err(PublishError::CopyDiffers { .. })
    ));
    assert!(!f.final_name.exists());
    assert!(f.temp.exists());
    // Our temporary copy is cleaned up.
    assert_eq!(leftovers(&f), [".staged-01 Song.m4a"]);
}

/// A crash after the copy leaves the source and the copy, and no final name.
#[test]
fn a_crash_after_the_cross_drive_copy_loses_nothing() {
    let f = fixture();
    fault::play_other_drive(true);
    let out = fault::with(
        |step| {
            if step == Step::CrossCopied {
                fault::crash();
            }
            Ok(())
        },
        || publish_one(&f.temp, &f.final_name, &PublishSettings::default()),
    );
    fault::play_other_drive(false);
    assert!(out.is_none());
    assert!(!f.final_name.exists());
    assert_eq!(std::fs::read(&f.temp).unwrap(), CONTENT);
}

/// SFW-G-06: not enough room for the copy: nothing is made.
#[test]
fn a_full_drive_stops_a_copy_before_it_starts() {
    let f = fixture();
    fault::play_other_drive(true);
    let settings = PublishSettings {
        space_margin: u64::MAX / 2,
        ..Default::default()
    };
    let out = publish_one(&f.temp, &f.final_name, &settings);
    fault::play_other_drive(false);
    assert!(
        matches!(out, Err(PublishError::NotEnoughSpace { .. })),
        "{out:?}"
    );
    assert_eq!(leftovers(&f), [".staged-01 Song.m4a"]);
}

#[test]
fn a_stop_request_publishes_nothing() {
    let f = fixture();
    let stop = std::sync::atomic::AtomicBool::new(true);
    let settings = PublishSettings {
        cancel: Some(&stop),
        ..Default::default()
    };
    let out = publish_one(&f.temp, &f.final_name, &settings);
    assert!(matches!(out, Err(PublishError::Cancelled { .. })));
    assert!(f.temp.exists() && !f.final_name.exists());
}

/// A record is stored before the rename and gone afterwards; after a crash it
/// is still there and names the finished file.
#[test]
fn a_record_is_kept_until_the_publish_is_finished() {
    let f = fixture();
    let journal = Rc::new(MemoryJournal::default());
    let settings = PublishSettings {
        journal: Some(&*journal),
        ..Default::default()
    };
    let during = journal.clone();
    let count = Rc::new(RefCell::new(0));
    let hook_count = count.clone();
    fault::with(
        move |step| {
            if step == Step::Publish {
                *hook_count.borrow_mut() = during.records().unwrap().len();
            }
            Ok(())
        },
        || publish_one(&f.temp, &f.final_name, &settings).unwrap(),
    )
    .unwrap();
    assert_eq!(*count.borrow(), 1);
    assert!(journal.records().unwrap().is_empty());

    // A crash leaves it.
    let f = fixture();
    let journal = MemoryJournal::default();
    let settings = PublishSettings {
        journal: Some(&journal),
        ..Default::default()
    };
    let out = fault::with(
        |step| {
            if step == Step::Published {
                fault::crash();
            }
            Ok(())
        },
        || publish_one(&f.temp, &f.final_name, &settings),
    );
    assert!(out.is_none());
    let records = journal.records().unwrap();
    assert_eq!(records.len(), 1);
    let WriteRecord::Publish(record) = &records[0] else {
        panic!("not a publish record");
    };
    assert_eq!(record.final_name, f.final_name);
    // The name now holds the very file the record describes.
    let file = std::fs::File::open(&f.final_name).unwrap();
    assert_eq!(
        crate::fsx::identity_of(&file).unwrap(),
        (record.identity.volume, record.identity.file)
    );
}

/// A taken name leaves no record behind.
#[test]
fn a_refused_publish_leaves_no_record() {
    let f = fixture();
    std::fs::write(&f.final_name, b"theirs").unwrap();
    let journal = MemoryJournal::default();
    let settings = PublishSettings {
        journal: Some(&journal),
        ..Default::default()
    };
    assert!(publish_one(&f.temp, &f.final_name, &settings).is_err());
    assert!(journal.records().unwrap().is_empty());
}

/// A record store that cannot store stops the publish before anything changes.
#[test]
fn a_record_store_that_fails_stops_the_publish() {
    let f = fixture();
    let journal = super::write_journal::FailingJournal::after(0);
    let settings = PublishSettings {
        journal: Some(&journal),
        ..Default::default()
    };
    assert!(matches!(
        publish_one(&f.temp, &f.final_name, &settings),
        Err(PublishError::Io { .. })
    ));
    assert!(f.temp.exists() && !f.final_name.exists());
}

/// A publish that fails with nothing changed (the destination folder is
/// missing) leaves no record that would fail recovery at every start.
#[test]
fn a_failed_publish_that_changed_nothing_leaves_no_record() {
    let f = fixture();
    let journal = MemoryJournal::default();
    let settings = PublishSettings {
        journal: Some(&journal),
        ..Default::default()
    };
    let missing = f.dir.path().join("no such folder").join("01 Song.m4a");
    let out = publish_one(&f.temp, &missing, &settings);
    assert!(matches!(out, Err(PublishError::Io { .. })), "{out:?}");
    assert!(journal.records().unwrap().is_empty());
    assert_eq!(std::fs::read(&f.temp).unwrap(), CONTENT);
}
