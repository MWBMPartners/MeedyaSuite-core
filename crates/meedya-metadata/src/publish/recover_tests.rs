// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.
//
// Tests of the one start-up recovery (SFW-A-11 extended, K-02, L-07, R-03):
// each state a crash can leave, and real processes killed at every step of
// publishing and replacing, then recovered.

use std::path::{Path, PathBuf};

use super::hold_tests::{kill_set_up, somewhere, FileLinkStore, MULTI, NEW, OLD, SERIAL};
use super::kill_tests::{kill_at, kill_test, paths, set_up, Mode, Store, CONTENT};
use super::recover::*;
use super::settings::PublishSettings;
use super::write_journal::{
    new_id, FileIdentity, HoldMethod, HoldRecord, MemoryJournal, PublishRecord, WriteJournal,
    WriteRecord,
};
use crate::fsx;
use crate::save_settings::SaveSettings;

fn identity(path: &Path) -> FileIdentity {
    FileIdentity::from(fsx::identity_at(path).unwrap())
}

fn recover(journal: &dyn WriteJournal) -> RecoveryReport {
    recover_all(
        &SaveSettings::default(),
        journal,
        &PublishSettings {
            journal: Some(journal),
            ..Default::default()
        },
    )
    .unwrap()
}

struct Dirs {
    _dir: tempfile::TempDir,
    lib: PathBuf,
    hold: PathBuf,
    staging: PathBuf,
}

fn dirs() -> Dirs {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_owned();
    let d = Dirs {
        lib: root.join("lib"),
        hold: root.join("hold"),
        staging: root.join("staging"),
        _dir: dir,
    };
    for p in [&d.lib, &d.hold, &d.staging] {
        std::fs::create_dir_all(p).unwrap();
    }
    d
}

fn publish_record(temp: &Path, final_name: &Path) -> WriteRecord {
    WriteRecord::Publish(PublishRecord {
        id: new_id(),
        temp: temp.into(),
        final_name: final_name.into(),
        identity: identity(temp),
    })
}

/// A placeholder that only the intention was recorded for is reported, never
/// removed by itself (SFW-L-11); the person asks, and it goes.
fn remove_reported_placeholders(report: &RecoveryReport, store: &Store, label: &str) {
    for r in &report.reservations {
        if let super::reserve::Recovery::PlaceholderNeedsPerson { final_name, .. } = r {
            assert!(report.needs_attention(), "{label}");
            assert!(
                super::reserve::remove_placeholder_on_request(final_name, store).unwrap(),
                "{label}"
            );
        }
    }
}

// ---- publishes

#[test]
fn an_unfinished_publish_is_finished_without_overwriting() {
    let d = dirs();
    let (temp, name) = (d.staging.join("a.m4a"), d.lib.join("01 Song.m4a"));
    std::fs::write(&temp, CONTENT).unwrap();
    let journal = MemoryJournal::default();
    journal.save(&publish_record(&temp, &name)).unwrap();
    let report = recover(&journal);
    assert_eq!(
        report.publishes,
        [PublishRecovery::Finished {
            final_name: name.clone()
        }]
    );
    assert_eq!(std::fs::read(&name).unwrap(), CONTENT);
    assert!(!temp.exists());
    assert!(journal.records().unwrap().is_empty());
    assert!(has_recovered());
    assert!(!report.needs_attention());
}

#[test]
fn a_publish_that_had_happened_is_only_recognised() {
    let d = dirs();
    let (temp, name) = (d.staging.join("a.m4a"), d.lib.join("01 Song.m4a"));
    std::fs::write(&temp, CONTENT).unwrap();
    let journal = MemoryJournal::default();
    journal.save(&publish_record(&temp, &name)).unwrap();
    std::fs::rename(&temp, &name).unwrap();
    assert_eq!(
        recover(&journal).publishes,
        [PublishRecovery::Published {
            final_name: name.clone()
        }]
    );
    assert_eq!(std::fs::read(&name).unwrap(), CONTENT);
}

#[test]
fn a_second_name_left_by_a_drive_that_links_is_removed() {
    let d = dirs();
    let (temp, name) = (d.staging.join("a.m4a"), d.lib.join("01 Song.m4a"));
    std::fs::write(&temp, CONTENT).unwrap();
    let journal = MemoryJournal::default();
    journal.save(&publish_record(&temp, &name)).unwrap();
    std::fs::hard_link(&temp, &name).unwrap();
    recover(&journal);
    assert!(!temp.exists());
    assert_eq!(std::fs::read(&name).unwrap(), CONTENT);
}

#[test]
fn a_name_taken_meanwhile_keeps_both_files() {
    let d = dirs();
    let (temp, name) = (d.staging.join("a.m4a"), d.lib.join("01 Song.m4a"));
    std::fs::write(&temp, CONTENT).unwrap();
    let journal = MemoryJournal::default();
    journal.save(&publish_record(&temp, &name)).unwrap();
    std::fs::write(&name, b"somebody else's song").unwrap();
    let report = recover(&journal);
    assert!(matches!(
        report.publishes[..],
        [PublishRecovery::NameTaken { .. }]
    ));
    assert!(report.needs_attention());
    assert_eq!(std::fs::read(&name).unwrap(), b"somebody else's song");
    assert_eq!(std::fs::read(&temp).unwrap(), CONTENT);
}

#[test]
fn a_publish_with_nothing_left_and_a_changed_temporary_are_reported() {
    let d = dirs();
    let (temp, name) = (d.staging.join("a.m4a"), d.lib.join("01 Song.m4a"));
    std::fs::write(&temp, CONTENT).unwrap();
    let journal = MemoryJournal::default();
    journal.save(&publish_record(&temp, &name)).unwrap();
    std::fs::remove_file(&temp).unwrap();
    assert!(matches!(
        recover(&journal).publishes[..],
        [PublishRecovery::NothingLeft { .. }]
    ));
    // The temporary is a different file now.
    std::fs::write(&temp, CONTENT).unwrap();
    journal
        .save(&WriteRecord::Publish(PublishRecord {
            id: new_id(),
            temp: temp.clone(),
            final_name: name.clone(),
            identity: FileIdentity { volume: 0, file: 1 },
        }))
        .unwrap();
    assert!(matches!(
        recover(&journal).publishes[..],
        [PublishRecovery::TempChanged { .. }]
    ));
    assert!(temp.exists() && !name.exists());
}

#[test]
fn a_record_of_an_unknown_kind_is_left_exactly_as_it_is() {
    let journal = MemoryJournal::default();
    journal.save_raw("f", r#"{"version":99,"kind":"teleport","id":"f"}"#);
    let report = recover(&journal);
    assert_eq!(report.unknown_records, 1);
    assert!(report.needs_attention());
    assert_eq!(journal.records().unwrap().len(), 1);
}

// ---- holds

fn hold_record(d: &Dirs, method: HoldMethod, new_temp: &Path) -> (HoldRecord, PathBuf) {
    let name = d.lib.join("01 Song.m4a");
    let hold = d.hold.join("id-01 Song.m4a");
    (
        HoldRecord {
            id: new_id(),
            original: name.clone(),
            hold_name: hold,
            method,
            new_temp: new_temp.into(),
            final_name: name.clone(),
        },
        name,
    )
}

#[test]
fn a_link_hold_that_never_swapped_is_undone_and_the_original_stays() {
    let d = dirs();
    let new_temp = d.staging.join("new.m4a");
    std::fs::write(&new_temp, NEW).unwrap();
    let (record, name) = hold_record(&d, HoldMethod::Link, &new_temp);
    std::fs::write(&name, OLD).unwrap();
    std::fs::hard_link(&name, &record.hold_name).unwrap();
    let journal = MemoryJournal::default();
    journal.save(&WriteRecord::Hold(record.clone())).unwrap();
    let report = recover(&journal);
    assert!(matches!(report.holds[..], [HoldRecovery::Undone { .. }]));
    assert_eq!(std::fs::read(&name).unwrap(), OLD);
    assert!(!record.hold_name.exists());
    assert_eq!(std::fs::read(&new_temp).unwrap(), NEW);
    assert!(journal.records().unwrap().is_empty());
}

#[test]
fn a_link_hold_that_swapped_is_completed_and_the_period_starts_now() {
    let d = dirs();
    let new_temp = d.staging.join("new.m4a");
    std::fs::write(&new_temp, NEW).unwrap();
    let (record, name) = hold_record(&d, HoldMethod::Link, &new_temp);
    std::fs::write(&record.hold_name, OLD).unwrap();
    std::fs::write(&name, NEW).unwrap();
    let journal = MemoryJournal::default();
    journal.save(&WriteRecord::Hold(record.clone())).unwrap();
    let before = super::hold::now_seconds();
    let report = recover(&journal);
    let [HoldRecovery::Completed { held, .. }] = &report.holds[..] else {
        panic!("{report:?}");
    };
    assert!(held.completed_at >= before);
    assert_eq!(std::fs::read(&record.hold_name).unwrap(), OLD);
    assert_eq!(std::fs::read(&name).unwrap(), NEW);
    assert!(!new_temp.exists(), "the staging copy is the same bytes");
    let all = journal.records().unwrap();
    assert!(matches!(all[..], [WriteRecord::Held(_)]), "{all:?}");
}

#[test]
fn a_rename_hold_is_finished_when_the_name_is_free() {
    let d = dirs();
    let new_temp = d.staging.join("new.m4a");
    std::fs::write(&new_temp, NEW).unwrap();
    let (record, name) = hold_record(&d, HoldMethod::Rename, &new_temp);
    std::fs::write(&record.hold_name, OLD).unwrap();
    let journal = MemoryJournal::default();
    journal.save(&WriteRecord::Hold(record.clone())).unwrap();
    let report = recover(&journal);
    assert!(matches!(report.holds[..], [HoldRecovery::Completed { .. }]));
    assert_eq!(std::fs::read(&name).unwrap(), NEW);
    assert_eq!(std::fs::read(&record.hold_name).unwrap(), OLD);
}

#[test]
fn a_rename_hold_whose_name_was_taken_keeps_everything_and_stays_recorded() {
    let d = dirs();
    let new_temp = d.staging.join("new.m4a");
    std::fs::write(&new_temp, NEW).unwrap();
    let (record, name) = hold_record(&d, HoldMethod::Rename, &new_temp);
    std::fs::write(&record.hold_name, OLD).unwrap();
    std::fs::write(&name, b"someone's file").unwrap();
    let journal = MemoryJournal::default();
    journal.save(&WriteRecord::Hold(record.clone())).unwrap();
    let report = recover(&journal);
    assert!(matches!(
        report.holds[..],
        [HoldRecovery::KeptEverything { .. }]
    ));
    assert!(report.needs_attention());
    assert_eq!(std::fs::read(&name).unwrap(), b"someone's file");
    assert_eq!(std::fs::read(&record.hold_name).unwrap(), OLD);
    assert_eq!(std::fs::read(&new_temp).unwrap(), NEW);
    // Still recorded, and never expires (K7): the same answer next time.
    assert_eq!(journal.records().unwrap().len(), 1);
    assert!(matches!(
        recover(&journal).holds[..],
        [HoldRecovery::KeptEverything { .. }]
    ));
}

#[test]
fn a_rename_hold_that_cannot_publish_puts_the_original_back() {
    let d = dirs();
    let (record, name) = hold_record(&d, HoldMethod::Rename, &d.staging.join("gone.m4a"));
    std::fs::write(&record.hold_name, OLD).unwrap();
    let journal = MemoryJournal::default();
    journal.save(&WriteRecord::Hold(record.clone())).unwrap();
    assert!(matches!(
        recover(&journal).holds[..],
        [HoldRecovery::Undone { .. }]
    ));
    assert_eq!(std::fs::read(&name).unwrap(), OLD);
    assert!(!record.hold_name.exists());
}

#[test]
fn a_copy_hold_is_undone_while_the_original_is_in_place_and_completed_after() {
    let d = dirs();
    let new_temp = d.staging.join("new.m4a");
    std::fs::write(&new_temp, NEW).unwrap();
    let (record, name) = hold_record(&d, HoldMethod::Copy, &new_temp);
    std::fs::write(&name, OLD).unwrap();
    std::fs::write(&record.hold_name, OLD).unwrap();
    let journal = MemoryJournal::default();
    journal.save(&WriteRecord::Hold(record.clone())).unwrap();
    assert!(matches!(
        recover(&journal).holds[..],
        [HoldRecovery::Undone { .. }]
    ));
    assert_eq!(std::fs::read(&name).unwrap(), OLD);
    assert!(!record.hold_name.exists());

    // Swapped: the final name has the new file.
    std::fs::write(&record.hold_name, OLD).unwrap();
    std::fs::write(&name, NEW).unwrap();
    journal.save(&WriteRecord::Hold(record.clone())).unwrap();
    assert!(matches!(
        recover(&journal).holds[..],
        [HoldRecovery::Completed { .. }]
    ));
    assert_eq!(std::fs::read(&record.hold_name).unwrap(), OLD);
}

#[test]
fn something_else_at_the_name_of_a_copy_hold_keeps_everything() {
    let d = dirs();
    let new_temp = d.staging.join("new.m4a");
    std::fs::write(&new_temp, NEW).unwrap();
    let (record, name) = hold_record(&d, HoldMethod::Copy, &new_temp);
    std::fs::write(&record.hold_name, OLD).unwrap();
    std::fs::write(&name, b"a third file").unwrap();
    let journal = MemoryJournal::default();
    journal.save(&WriteRecord::Hold(record)).unwrap();
    assert!(matches!(
        recover(&journal).holds[..],
        [HoldRecovery::KeptEverything { .. }]
    ));
    assert_eq!(std::fs::read(&name).unwrap(), b"a third file");
}

// ---- real processes killed, then recovered

#[test]
fn a_killed_publish_is_finished_or_undone_by_recovery_and_never_loses_the_song() {
    for (index, mode) in Mode::ALL.iter().enumerate() {
        for step in 0.. {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path();
            set_up(root);
            let (_, final_name, _) = paths(root);
            let Some(at) = kill_at(root, step, index) else {
                break;
            };
            let label = format!("{mode:?} killed at step {step} ({at})");
            let store = Store(root.join("store"));
            let report = recover_all(
                &SaveSettings::default(),
                &store,
                &PublishSettings {
                    journal: Some(&store),
                    ..Default::default()
                },
            )
            .unwrap_or_else(|e| panic!("{label}: {e}"));
            remove_reported_placeholders(&report, &store, &label);
            match std::fs::read(&final_name) {
                Ok(b) => assert_eq!(b, CONTENT, "{label}: partial file"),
                Err(e) => assert_eq!(e.kind(), std::io::ErrorKind::NotFound, "{label}"),
            }
            assert!(somewhere(root, CONTENT), "{label}: the song is gone");
            // Whatever recovery could finish, it finished: a recorded publish
            // that is not in the reported problems has its name.
            if !report.needs_attention() && !report.publishes.is_empty() {
                assert_eq!(std::fs::read(&final_name).unwrap(), CONTENT, "{label}");
            }
            // Nothing is half done afterwards: a second run finds nothing new.
            let again = recover_all(
                &SaveSettings::default(),
                &store,
                &PublishSettings {
                    journal: Some(&store),
                    ..Default::default()
                },
            )
            .unwrap();
            assert!(
                again
                    .publishes
                    .iter()
                    .all(|p| !matches!(p, PublishRecovery::Finished { .. })),
                "{label}: {again:?}"
            );
        }
    }
}

#[test]
fn a_killed_replacement_is_completed_or_undone_by_recovery() {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    for (index, mode) in Mode::ALL.iter().enumerate() {
        for step in 0.. {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path();
            kill_set_up(root);
            let Some(at) = kill_test("publish::hold_tests::killed_replace", root, step, index)
            else {
                break;
            };
            let label = format!("{mode:?} killed at step {step} ({at})");
            let store = Store(root.join("store"));
            let report = recover_all(
                &SaveSettings::default(),
                &store,
                &PublishSettings {
                    journal: Some(&store),
                    ..Default::default()
                },
            )
            .unwrap_or_else(|e| panic!("{label}: {e}"));
            remove_reported_placeholders(&report, &store, &label);
            let name = root.join("lib/01 Song.m4a");
            assert!(somewhere(root, OLD), "{label}: the old file is gone");
            assert!(somewhere(root, NEW), "{label}: the new file is gone");
            match std::fs::read(&name) {
                Ok(b) => assert!(b == OLD || b == NEW, "{label}: partial"),
                Err(_) => assert!(report.needs_attention(), "{label}: absent, not reported"),
            }
            // A completed hold is recorded as complete, with its original kept.
            for h in &report.holds {
                if let HoldRecovery::Completed { held, .. } = h {
                    assert_eq!(std::fs::read(&held.hold_name).unwrap(), OLD, "{label}");
                    assert_eq!(std::fs::read(&name).unwrap(), NEW, "{label}");
                }
            }
            // An unresolved hold is still recorded: it never expires.
            if report
                .holds
                .iter()
                .any(|h| matches!(h, HoldRecovery::KeptEverything { .. }))
            {
                assert!(
                    store
                        .records()
                        .unwrap()
                        .iter()
                        .any(|r| matches!(r, WriteRecord::Hold(_))),
                    "{label}"
                );
            }
        }
    }
}

/// A file with several names, killed at each step: recovery (saves first, then
/// the hold) leaves every name whole and the same.
#[test]
fn recovery_of_a_file_with_several_names_runs_saves_first() {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    for index in [0usize, 2] {
        for step in 0.. {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path();
            kill_set_up(root);
            let other = root.join("lib/Other name.m4a");
            std::fs::hard_link(root.join("lib/01 Song.m4a"), &other).unwrap();
            std::env::set_var(MULTI, "1");
            let at = kill_test("publish::hold_tests::killed_replace", root, step, index);
            std::env::remove_var(MULTI);
            let Some(at) = at else { break };
            let label = format!("mode {index} killed at step {step} ({at})");
            let links = FileLinkStore(root.join("links"));
            let save = SaveSettings {
                link_folders: vec![root.join("lib"), root.join("hold")],
                journal: Some(&links),
                ..Default::default()
            };
            let store = Store(root.join("store"));
            recover_all(
                &save,
                &store,
                &PublishSettings {
                    journal: Some(&store),
                    ..Default::default()
                },
            )
            .unwrap_or_else(|e| panic!("{label}: {e}"));
            let a = std::fs::read(root.join("lib/01 Song.m4a")).unwrap();
            let b = std::fs::read(&other).unwrap();
            assert_eq!(a, b, "{label}: the names disagree");
            assert!(a == OLD || a == NEW, "{label}");
            assert!(somewhere(root, OLD), "{label}: the old file is gone");
            assert!(somewhere(root, NEW), "{label}: the new file is gone");
        }
    }
}

/// R-03: records are still there after a restart (a second run of recovery
/// that finds a kept hold again).
#[test]
fn records_survive_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store(dir.path().to_owned());
    store
        .save(&WriteRecord::Hold(HoldRecord {
            id: "h1".into(),
            original: dir.path().join("a"),
            hold_name: dir.path().join("h"),
            method: HoldMethod::Link,
            new_temp: dir.path().join("n"),
            final_name: dir.path().join("a"),
        }))
        .unwrap();
    for _ in 0..2 {
        let report = recover_all(
            &SaveSettings::default(),
            &store,
            &PublishSettings::default(),
        )
        .unwrap();
        assert!(matches!(
            report.holds[..],
            [HoldRecovery::KeptEverything { .. }]
        ));
        assert_eq!(store.records().unwrap().len(), 1);
    }
}

/// A store whose removal of one record fails.
struct FailsOnRemove<'a>(&'a MemoryJournal, String);

impl WriteJournal for FailsOnRemove<'_> {
    fn save(&self, record: &WriteRecord) -> std::io::Result<()> {
        self.0.save(record)
    }
    fn remove(&self, id: &str) -> std::io::Result<()> {
        if id == self.1 {
            return Err(std::io::Error::other("the store refused"));
        }
        self.0.remove(id)
    }
    fn records(&self) -> std::io::Result<Vec<WriteRecord>> {
        self.0.records()
    }
}

/// Recovery does not stop at the first record it cannot deal with: it goes
/// on and lists the failure.
#[test]
fn a_record_that_fails_does_not_stop_the_others() {
    let d = dirs();
    let memory = MemoryJournal::default();
    let mut ids = Vec::new();
    for n in ["a", "b"] {
        let temp = d.staging.join(format!("{n}.m4a"));
        std::fs::write(&temp, n).unwrap();
        let record = publish_record(&temp, &d.lib.join(format!("{n}.m4a")));
        ids.push(record.id().to_owned());
        memory.save(&record).unwrap();
    }
    let store = FailsOnRemove(&memory, ids[0].clone());
    let report = recover_all(
        &SaveSettings::default(),
        &store,
        &PublishSettings::default(),
    )
    .unwrap();
    assert_eq!(report.errors.len(), 1, "{report:?}");
    assert_eq!(report.errors[0].record_id, ids[0]);
    // The other record was dealt with: its file has its name.
    assert!(d.lib.join("b.m4a").exists());
    assert!(report.needs_attention());
}

/// Publishing wants recovery to have been CALLED, not to have left nothing
/// behind: one record that stays must not make every later publish look as if
/// recovery had never run. Tested on a flag of its own.
#[test]
fn publishing_needs_recovery_to_have_been_called_not_to_have_found_nothing() {
    use std::sync::atomic::{AtomicBool, Ordering};
    let flag = AtomicBool::new(false);
    // No record store: nothing to recover first.
    assert!(!recovery_missing(false, &flag));
    // A record store and no recovery yet: missing.
    assert!(recovery_missing(true, &flag));
    flag.store(true, Ordering::Relaxed);
    assert!(!recovery_missing(true, &flag));
}

/// A recovery that left an error behind still counts as having been called.
#[test]
fn a_recovery_that_left_an_error_still_counts_as_called() {
    let d = dirs();
    let memory = MemoryJournal::default();
    let temp = d.staging.join("a.m4a");
    std::fs::write(&temp, "a").unwrap();
    let record = publish_record(&temp, &d.lib.join("a.m4a"));
    let id = record.id().to_owned();
    memory.save(&record).unwrap();
    let store = FailsOnRemove(&memory, id);
    let report = recover_all(
        &SaveSettings::default(),
        &store,
        &PublishSettings::default(),
    )
    .unwrap();
    assert_eq!(report.errors.len(), 1, "{report:?}");
    assert!(has_recovered());
}

// ---- a new file that was copied from another drive ----

/// A rename hold whose new file must be copied across drives: recovery
/// publishes it and removes the source it copied from.
#[test]
fn a_rename_hold_finished_by_a_copy_from_another_drive_removes_the_source() {
    let d = dirs();
    let new_temp = d.staging.join("new.m4a");
    std::fs::write(&new_temp, NEW).unwrap();
    let (record, name) = hold_record(&d, HoldMethod::Rename, &new_temp);
    std::fs::write(&record.hold_name, OLD).unwrap();
    let journal = MemoryJournal::default();
    journal.save(&WriteRecord::Hold(record.clone())).unwrap();
    crate::fault::play_other_drive(true);
    let report = recover(&journal);
    crate::fault::play_other_drive(false);
    assert!(
        matches!(report.holds[..], [HoldRecovery::Completed { .. }]),
        "{report:?}"
    );
    assert_eq!(std::fs::read(&name).unwrap(), NEW);
    assert_eq!(std::fs::read(&record.hold_name).unwrap(), OLD);
    assert!(!new_temp.exists(), "the source of the copy was left behind");
}

/// The copy had been published before the crash but its source was not yet
/// removed (same bytes, another identity): recovery removes the source and
/// completes; with different bytes it keeps everything.
#[test]
fn a_published_copy_whose_source_was_left_is_completed_and_the_source_removed() {
    for method in [HoldMethod::Rename, HoldMethod::Copy] {
        let d = dirs();
        let new_temp = d.staging.join("new.m4a");
        std::fs::write(&new_temp, NEW).unwrap();
        let (record, name) = hold_record(&d, method, &new_temp);
        std::fs::write(&record.hold_name, OLD).unwrap();
        std::fs::write(&name, NEW).unwrap();
        let journal = MemoryJournal::default();
        journal.save(&WriteRecord::Hold(record.clone())).unwrap();
        let report = recover(&journal);
        assert!(
            matches!(report.holds[..], [HoldRecovery::Completed { .. }]),
            "{method:?}: {report:?}"
        );
        assert!(!new_temp.exists(), "{method:?}: the source was left behind");
        assert_eq!(std::fs::read(&name).unwrap(), NEW);
        assert_eq!(std::fs::read(&record.hold_name).unwrap(), OLD);
    }
}

fn left_in(folder: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(folder)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    v.sort();
    v
}

/// A crash during the copy of the original to another drive leaves a half-made
/// copy in the hold folder. Undoing the hold removes it, so it does not wait
/// for a clean-up of a folder that may never be looked at; a copy that a live
/// save is still making is left alone.
#[test]
fn a_hold_copy_that_crashed_half_way_leaves_nothing_in_the_hold_folder() {
    use crate::leftovers::{Kind, Scratch};
    let d = dirs();
    let new_temp = d.staging.join("new.m4a");
    std::fs::write(&new_temp, NEW).unwrap();
    let (record, name) = hold_record(&d, HoldMethod::Copy, &new_temp);
    std::fs::write(&name, OLD).unwrap();
    // The half-made copy, whose maker is gone (its lock released).
    let mut half = Scratch::new(&d.hold, Kind::Hold, name.file_name().unwrap()).unwrap();
    std::fs::write(half.path(), &OLD[..3]).unwrap();
    half.keep();
    drop(half);
    assert_eq!(left_in(&d.hold).len(), 1);
    // Someone else's half-made copy of another file: not touched.
    let mut other =
        Scratch::new(&d.hold, Kind::Hold, std::ffi::OsStr::new("02 Other.m4a")).unwrap();
    std::fs::write(other.path(), b"x").unwrap();
    other.keep();
    drop(other);
    let journal = MemoryJournal::default();
    journal.save(&WriteRecord::Hold(record.clone())).unwrap();
    let report = recover(&journal);
    assert!(
        matches!(report.holds[..], [HoldRecovery::Undone { .. }]),
        "{report:?}"
    );
    assert_eq!(std::fs::read(&name).unwrap(), OLD);
    let left = left_in(&d.hold);
    assert_eq!(left.len(), 1, "{left:?}");
    assert!(left[0].starts_with(".meedya-hold-"));
    assert_ne!(
        std::fs::read(d.hold.join(&left[0])).unwrap(),
        OLD[..3].to_vec(),
        "the wrong copy was removed"
    );
}

#[test]
fn a_hold_copy_still_being_made_by_a_live_save_is_not_removed() {
    use crate::leftovers::{Kind, Scratch};
    let d = dirs();
    let new_temp = d.staging.join("new.m4a");
    std::fs::write(&new_temp, NEW).unwrap();
    let (record, name) = hold_record(&d, HoldMethod::Copy, &new_temp);
    std::fs::write(&name, OLD).unwrap();
    let live = Scratch::new(&d.hold, Kind::Hold, name.file_name().unwrap()).unwrap();
    std::fs::write(live.path(), &OLD[..3]).unwrap();
    let journal = MemoryJournal::default();
    journal.save(&WriteRecord::Hold(record)).unwrap();
    let _ = recover(&journal);
    assert!(live.path().exists(), "a copy in use was removed");
}
