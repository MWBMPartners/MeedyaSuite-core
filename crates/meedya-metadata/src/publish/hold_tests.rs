// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.
//
// Tests of replacing and holding: SFW-K-01, K-02, K-03, K-09, K-10, K-12,
// L-05, B-13 (overwriting on), G-02 (allowed) and a real killed process at
// every step. Cloud-only files (K-17, G-04, G-10) and Windows are NOT RUN.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use super::hold::*;
use super::kill_tests::{kill_test, Mode, Store};
use super::set::*;
use super::settings::{HoldPlace, PublishSettings, PublishWarning};
use super::write_journal::{MemoryJournal, WriteJournal, WriteRecord};
use crate::fault::{self, Step};
use crate::hard_links::{LinkJournal, LinkRecord};
use crate::save_settings::SaveSettings;

/// The app's record store for saves of files with several names.
#[derive(Default)]
struct LinkStore(RefCell<std::collections::BTreeMap<String, String>>);

impl LinkJournal for LinkStore {
    fn save(&self, record: &LinkRecord) -> std::io::Result<()> {
        let text = serde_json::to_string(record)?;
        self.0.borrow_mut().insert(record.id().into(), text);
        Ok(())
    }
    fn remove(&self, id: &str) -> std::io::Result<()> {
        self.0.borrow_mut().remove(id);
        Ok(())
    }
    fn records(&self) -> std::io::Result<Vec<LinkRecord>> {
        self.0
            .borrow()
            .values()
            .map(|t| Ok(serde_json::from_str(t)?))
            .collect()
    }
}

/// A record store for saves of files with several names that survives a kill.
pub(super) struct FileLinkStore(pub(super) PathBuf);

impl LinkJournal for FileLinkStore {
    fn save(&self, record: &LinkRecord) -> std::io::Result<()> {
        let part = self.0.join(format!("{}.part", record.id()));
        std::fs::write(&part, serde_json::to_vec(record)?)?;
        // Opened for writing: on Windows flushing a read-only handle is refused.
        std::fs::OpenOptions::new()
            .write(true)
            .open(&part)?
            .sync_all()?;
        std::fs::rename(part, self.0.join(format!("{}.json", record.id())))
    }
    fn remove(&self, id: &str) -> std::io::Result<()> {
        match std::fs::remove_file(self.0.join(format!("{id}.json"))) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }
    fn records(&self) -> std::io::Result<Vec<LinkRecord>> {
        let mut all = Vec::new();
        for e in std::fs::read_dir(&self.0)? {
            let p = e?.path();
            if p.extension().is_some_and(|x| x == "json") {
                all.push(serde_json::from_slice(&std::fs::read(p)?)?);
            }
        }
        Ok(all)
    }
}

pub(super) const OLD: &[u8] = b"the old song";
pub(super) const NEW: &[u8] = b"the new song";

struct Fixture {
    dir: tempfile::TempDir,
    library: PathBuf,
    hold: PathBuf,
    staging: PathBuf,
    final_name: PathBuf,
    new_file: PathBuf,
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let (library, hold, staging) = (root.join("lib"), root.join("hold"), root.join("staging"));
    for d in [&library, &hold, &staging] {
        std::fs::create_dir_all(d).unwrap();
    }
    let final_name = library.join("01 Song.m4a");
    let new_file = staging.join("new.m4a");
    std::fs::write(&final_name, OLD).unwrap();
    std::fs::write(&new_file, NEW).unwrap();
    Fixture {
        dir,
        library,
        hold,
        staging,
        final_name,
        new_file,
    }
}

fn hold_at(hold: &Path) -> impl Fn(&Path) -> Option<HoldPlace> + '_ {
    move |_| Some(HoldPlace::new(hold))
}

fn held_files(f: &Fixture) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(&f.hold)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    v.sort();
    v
}

fn records(journal: &MemoryJournal) -> (usize, usize) {
    let all = journal.records().unwrap();
    let holds = all
        .iter()
        .filter(|r| matches!(r, WriteRecord::Hold(_)))
        .count();
    let helds = all
        .iter()
        .filter(|r| matches!(r, WriteRecord::Held(_)))
        .count();
    (holds, helds)
}

fn replace(f: &Fixture, journal: &MemoryJournal) -> Result<Replaced, HoldError> {
    let place = hold_at(&f.hold);
    let settings = PublishSettings {
        journal: Some(journal),
        overwrite: true,
        hold_place: Some(&place),
        ..Default::default()
    };
    replace_and_hold(
        &f.new_file,
        &f.final_name,
        &Verdict::Passed,
        &SaveSettings::default(),
        &settings,
    )
}

/// SFW-K-01: the original is in the hold folder before the swap, and the final
/// name is never absent.
#[test]
fn the_original_is_held_before_the_swap_and_the_name_is_never_absent() {
    let f = fixture();
    let journal = MemoryJournal::default();
    let seen = Rc::new(RefCell::new(Vec::new()));
    let (hook_seen, name, hold) = (seen.clone(), f.final_name.clone(), f.hold.clone());
    let done = fault::with(
        move |step| {
            let held = std::fs::read_dir(&hold).unwrap().count();
            hook_seen
                .borrow_mut()
                .push((step, std::fs::read(&name).ok(), held));
            Ok(())
        },
        || replace(&f, &journal),
    )
    .unwrap()
    .unwrap();
    for (step, content, held) in seen.borrow().iter() {
        assert!(content.is_some(), "{step:?}: the name was absent");
        if matches!(step, Step::Rename(_) | Step::Swap(_) | Step::HoldMade) {
            assert_eq!(*held, 1, "{step:?}: not held before the swap");
            assert_eq!(content.as_deref(), Some(OLD), "{step:?}");
        }
    }
    assert_eq!(std::fs::read(&f.final_name).unwrap(), NEW);
    assert!(!f.new_file.exists(), "the new file is consumed");
    let held = done.held.unwrap();
    assert_eq!(std::fs::read(&held.hold_name).unwrap(), OLD);
    assert_eq!(held.method, super::write_journal::HoldMethod::Link);
    // The period starts at completion: a Held record, no unfinished Hold.
    assert_eq!(records(&journal), (0, 1));
}

#[test]
fn nothing_is_replaced_without_overwrite_a_passed_check_or_a_place_to_hold() {
    let f = fixture();
    let place = hold_at(&f.hold);
    let save = SaveSettings::default();
    let ok = PublishSettings {
        overwrite: true,
        hold_place: Some(&place),
        ..Default::default()
    };
    let off = PublishSettings {
        hold_place: Some(&place),
        ..Default::default()
    };
    let none = PublishSettings {
        overwrite: true,
        ..Default::default()
    };
    let go = |v: &Verdict, s: &PublishSettings<'_>| {
        replace_and_hold(&f.new_file, &f.final_name, v, &save, s)
    };
    assert!(matches!(
        go(&Verdict::Passed, &off),
        Err(HoldError::OverwriteOff)
    ));
    assert!(matches!(
        go(&Verdict::NotFullyChecked { reason: "x".into() }, &ok),
        Err(HoldError::NotChecked)
    ));
    assert!(matches!(
        go(&Verdict::Failed { reason: "x".into() }, &ok),
        Err(HoldError::NotChecked)
    ));
    assert!(matches!(
        go(&Verdict::Passed, &none),
        Err(HoldError::NoHoldPlace { .. })
    ));
    assert_eq!(std::fs::read(&f.final_name).unwrap(), OLD);
    assert!(f.new_file.exists());
    assert!(held_files(&f).is_empty());
}

/// SFW-K-09: a file with several names is replaced under all of them; the hold
/// name is never relinked.
#[test]
fn a_file_with_several_names_is_replaced_under_every_name_and_held_once() {
    let f = fixture();
    let other = f.library.join("Other name.m4a");
    std::fs::hard_link(&f.final_name, &other).unwrap();
    let journal = MemoryJournal::default();
    let place = hold_at(&f.hold);
    let settings = PublishSettings {
        journal: Some(&journal),
        overwrite: true,
        hold_place: Some(&place),
        ..Default::default()
    };
    let save = SaveSettings {
        link_folders: vec![f.library.clone(), f.hold.clone()],
        journal: None,
        ..Default::default()
    };
    // Several names need the app's record store for saves.
    let links = LinkStore::default();
    let save = SaveSettings {
        journal: Some(&links),
        ..save
    };
    let done = replace_and_hold(
        &f.new_file,
        &f.final_name,
        &Verdict::Passed,
        &save,
        &settings,
    )
    .unwrap();
    assert_eq!(std::fs::read(&f.final_name).unwrap(), NEW);
    assert_eq!(std::fs::read(&other).unwrap(), NEW);
    let held = done.held.unwrap();
    assert_eq!(std::fs::read(&held.hold_name).unwrap(), OLD);
    assert_eq!(held_files(&f).len(), 1);
}

/// SFW-K-02 / L-05: no hard links, so the original is held by renaming; the
/// steps are recorded and a warning is given.
#[test]
fn without_hard_links_the_original_is_held_by_renaming() {
    let f = fixture();
    let journal = MemoryJournal::default();
    let warned = Rc::new(Cell::new(false));
    let w = warned.clone();
    let tell = move |warning: &PublishWarning| {
        if matches!(warning, PublishWarning::HeldByRename { .. }) {
            w.set(true);
        }
    };
    let place = hold_at(&f.hold);
    let settings = PublishSettings {
        journal: Some(&journal),
        overwrite: true,
        hold_place: Some(&place),
        on_warning: Some(&tell),
        ..Default::default()
    };
    fault::refuse_hard_links(true);
    let done = replace_and_hold(
        &f.new_file,
        &f.final_name,
        &Verdict::Passed,
        &SaveSettings::default(),
        &settings,
    );
    // Switched off: refused, nothing replaced.
    let off = PublishSettings {
        drive_limits: super::settings::DriveLimits {
            hold_by_rename: false,
            ..Default::default()
        },
        ..settings.clone()
    };
    let f2 = fixture();
    let place2 = hold_at(&f2.hold);
    let off = PublishSettings {
        hold_place: Some(&place2),
        ..off
    };
    let refused = replace_and_hold(
        &f2.new_file,
        &f2.final_name,
        &Verdict::Passed,
        &SaveSettings::default(),
        &off,
    );
    fault::refuse_hard_links(false);
    let done = done.unwrap();
    assert!(warned.get());
    assert_eq!(std::fs::read(&f.final_name).unwrap(), NEW);
    assert_eq!(std::fs::read(&done.held.unwrap().hold_name).unwrap(), OLD);
    assert_eq!(records(&journal), (0, 1));
    assert!(matches!(refused, Err(HoldError::Refused { .. })));
    assert_eq!(std::fs::read(&f2.final_name).unwrap(), OLD);
    assert!(f2.new_file.exists());
}

/// SFW-K-10: the final name is taken between the two steps: everything is
/// kept, the unfinished hold stays recorded.
#[test]
fn a_name_taken_between_the_steps_keeps_everything() {
    let f = fixture();
    let journal = MemoryJournal::default();
    let name = f.final_name.clone();
    fault::refuse_hard_links(true);
    let out = fault::with(
        move |step| {
            if step == Step::HoldRenamed {
                std::fs::write(&name, "an intruder").unwrap();
            }
            Ok(())
        },
        || replace(&f, &journal),
    )
    .unwrap();
    fault::refuse_hard_links(false);
    let Err(HoldError::NameTakenMeanwhile { held_at, .. }) = out else {
        panic!("expected the name to be reported taken: {out:?}");
    };
    assert_eq!(std::fs::read(&f.final_name).unwrap(), b"an intruder");
    assert_eq!(std::fs::read(held_at).unwrap(), OLD);
    assert_eq!(std::fs::read(&f.new_file).unwrap(), NEW);
    // Never completed, so never expires: a Hold record, no Held record.
    assert_eq!(records(&journal), (1, 0));
}

/// SFW-K-03: the only hold folder is on another drive.
#[test]
fn a_hold_on_another_drive_is_a_confirmed_copy_made_before_the_replacement() {
    let f = fixture();
    let journal = MemoryJournal::default();
    fault::play_other_drive(true);
    let order = Rc::new(RefCell::new(Vec::new()));
    let (o, name) = (order.clone(), f.final_name.clone());
    let out = fault::with(
        move |step| {
            o.borrow_mut().push((step, std::fs::read(&name).unwrap()));
            Ok(())
        },
        || replace(&f, &journal),
    )
    .unwrap();
    fault::play_other_drive(false);
    let done = out.unwrap();
    assert_eq!(
        done.held.as_ref().unwrap().method,
        super::write_journal::HoldMethod::Copy
    );
    assert_eq!(std::fs::read(&done.held.unwrap().hold_name).unwrap(), OLD);
    assert_eq!(std::fs::read(&f.final_name).unwrap(), NEW);
    // The copy was made while the original was still in place.
    assert_eq!(
        order
            .borrow()
            .iter()
            .find(|(s, _)| *s == Step::CrossCopied)
            .unwrap()
            .1,
        OLD
    );
}

#[test]
fn a_copy_that_fails_or_differs_or_has_no_room_replaces_nothing() {
    for case in ["error", "differs", "space"] {
        let f = fixture();
        let journal = MemoryJournal::default();
        let hold = f.hold.clone();
        fault::play_other_drive(true);
        let out = fault::with(
            move |step| {
                if step == Step::CrossCopied {
                    match case {
                        "error" => return Err(std::io::ErrorKind::TimedOut.into()),
                        "differs" => {
                            for e in std::fs::read_dir(&hold).unwrap() {
                                let p = e.unwrap().path();
                                let mut data = std::fs::read(&p).unwrap();
                                data.push(b'!');
                                std::fs::write(&p, data).unwrap();
                            }
                        }
                        _ => {}
                    }
                }
                Ok(())
            },
            || {
                let place = hold_at(&f.hold);
                let settings = PublishSettings {
                    journal: Some(&journal),
                    overwrite: true,
                    hold_place: Some(&place),
                    space_margin: if case == "space" {
                        u64::MAX / 2
                    } else {
                        1 << 20
                    },
                    ..Default::default()
                };
                replace_and_hold(
                    &f.new_file,
                    &f.final_name,
                    &Verdict::Passed,
                    &SaveSettings::default(),
                    &settings,
                )
            },
        )
        .unwrap();
        fault::play_other_drive(false);
        assert!(out.is_err(), "{case}");
        assert_eq!(std::fs::read(&f.final_name).unwrap(), OLD, "{case}");
        assert_eq!(std::fs::read(&f.new_file).unwrap(), NEW, "{case}");
        assert!(held_files(&f).is_empty(), "{case}: a bad copy was left");
        assert_eq!(records(&journal), (0, 0), "{case}");
    }
}

/// SFW-K-12 and G-02: a shortcut is replaced and held as the shortcut itself;
/// what it pointed to is untouched.
#[cfg(unix)]
#[test]
fn a_shortcut_is_held_as_itself_and_its_target_is_untouched() {
    let f = fixture();
    let target = f.dir.path().join("elsewhere.m4a");
    std::fs::write(&target, "the target").unwrap();
    std::fs::remove_file(&f.final_name).unwrap();
    std::os::unix::fs::symlink(&target, &f.final_name).unwrap();
    for other_drive in [false, true] {
        let journal = MemoryJournal::default();
        fault::play_other_drive(other_drive);
        let done = replace(&f, &journal);
        fault::play_other_drive(false);
        let done = done.unwrap();
        let held = done.held.unwrap().hold_name;
        assert!(held.symlink_metadata().unwrap().is_symlink());
        assert_eq!(std::fs::read_link(&held).unwrap(), target);
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "the target");
        assert!(!f.final_name.symlink_metadata().unwrap().is_symlink());
        assert_eq!(std::fs::read(&f.final_name).unwrap(), NEW);
        // Back to a shortcut for the second round.
        std::fs::remove_file(&f.final_name).unwrap();
        std::os::unix::fs::symlink(&target, &f.final_name).unwrap();
        std::fs::write(&f.new_file, NEW).unwrap();
    }
}

/// SFW-G-03: an alias that a new file replaces is held by renaming it (it is
/// kept whole, still an alias); what it pointed to is untouched.
#[cfg(target_os = "macos")]
#[test]
fn an_alias_is_held_by_renaming_and_its_target_is_untouched() {
    use crate::fsx;
    use objc2_foundation::{NSString, NSURLBookmarkCreationOptions, NSURL};
    let f = fixture();
    let target = f.dir.path().join("elsewhere.m4a");
    std::fs::write(&target, "the target").unwrap();
    std::fs::remove_file(&f.final_name).unwrap();
    let url = |p: &Path| NSURL::fileURLWithPath(&NSString::from_str(p.to_str().unwrap()));
    let data = url(&target)
        .bookmarkDataWithOptions_includingResourceValuesForKeys_relativeToURL_error(
            NSURLBookmarkCreationOptions::SuitableForBookmarkFile,
            None,
            None,
        )
        .unwrap();
    NSURL::writeBookmarkData_toURL_options_error(&data, &url(&f.final_name), 0).unwrap();
    assert!(matches!(
        fsx::link_kind(&f.final_name),
        Ok(fsx::LinkKind::MacAlias)
    ));
    let alias_bytes = std::fs::read(&f.final_name).unwrap();
    let journal = MemoryJournal::default();
    let done = replace(&f, &journal).unwrap();
    let held = done.held.unwrap().hold_name;
    assert!(matches!(fsx::link_kind(&held), Ok(fsx::LinkKind::MacAlias)));
    assert_eq!(std::fs::read(&held).unwrap(), alias_bytes);
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "the target");
    assert_eq!(std::fs::read(&f.final_name).unwrap(), NEW);
}

/// K2: inside a synced library the hold folder is marked not to sync, with a
/// warning.
#[test]
fn a_hold_inside_a_synced_library_is_marked_not_to_sync_and_warned() {
    let f = fixture();
    let inside = f.library.join("Held files");
    let warned = Rc::new(Cell::new(false));
    let w = warned.clone();
    let tell = move |warning: &PublishWarning| {
        if matches!(warning, PublishWarning::HoldInsideSyncedLibrary { .. }) {
            w.set(true);
        }
    };
    let place = |_: &Path| {
        Some(HoldPlace {
            folder: inside.clone(),
            inside_synced_library: true,
        })
    };
    let settings = PublishSettings {
        overwrite: true,
        hold_place: Some(&place),
        on_warning: Some(&tell),
        ..Default::default()
    };
    let done = replace_and_hold(
        &f.new_file,
        &f.final_name,
        &Verdict::Passed,
        &SaveSettings::default(),
        &settings,
    )
    .unwrap();
    let held = done.held.unwrap().hold_name;
    assert!(held
        .parent()
        .unwrap()
        .to_string_lossy()
        .ends_with("Held files.nosync"));
    assert!(warned.get());
}

/// SFW-B-13 and G-02 (allowed): a set replaces what stands at its names.
#[test]
fn a_set_replaces_and_holds_under_overwrite_and_numbers_without_it() {
    let f = fixture();
    let lyrics = f.library.join("01 Song.ttml");
    std::fs::write(&lyrics, "old lyrics").unwrap();
    let new_lyrics = f.staging.join("new.ttml");
    std::fs::write(&new_lyrics, "new lyrics").unwrap();
    let set = FileSet::with_media(NewFile::new(&f.new_file, &f.final_name, Verdict::Passed))
        .side(NewFile::new(&new_lyrics, &lyrics, Verdict::Passed));
    let journal = MemoryJournal::default();
    let place = hold_at(&f.hold);
    let on = PublishSettings {
        journal: Some(&journal),
        overwrite: true,
        hold_place: Some(&place),
        ..Default::default()
    };
    let out = publish_set(&set, &on).unwrap();
    assert_eq!(out.number, None);
    assert_eq!(out.held.len(), 2);
    assert_eq!(std::fs::read(&f.final_name).unwrap(), NEW);
    assert_eq!(std::fs::read_to_string(&lyrics).unwrap(), "new lyrics");
    assert_eq!(held_files(&f).len(), 2);
}

// ---- A real process killed at every step of a replacement ----

const ROOT: &str = "MEEDYA_PUBLISH_KILL_ROOT";
const STEP: &str = "MEEDYA_PUBLISH_KILL_STEP";
const MODE: &str = "MEEDYA_PUBLISH_KILL_MODE";

/// The two killed-process tests share one environment variable.
pub(super) static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

pub(super) const MULTI: &str = "MEEDYA_PUBLISH_KILL_MULTI";

pub(super) fn kill_set_up(root: &Path) {
    for d in ["lib", "hold", "staging", "store", "links"] {
        std::fs::create_dir_all(root.join(d)).unwrap();
    }
    std::fs::write(root.join("lib/01 Song.m4a"), OLD).unwrap();
    std::fs::write(root.join("staging/new.m4a"), NEW).unwrap();
}

/// The first app: replaces, and at the chosen step waits to be killed.
#[test]
fn killed_replace() {
    let Ok(root) = std::env::var(ROOT) else {
        return;
    };
    let root = PathBuf::from(root);
    let wanted: usize = std::env::var(STEP).unwrap().parse().unwrap();
    let mode = Mode::ALL[std::env::var(MODE).unwrap().parse::<usize>().unwrap()];
    let store = Store(root.join("store"));
    let ready = root.join("ready");
    let mut seen = 0;
    mode.start();
    fault::with(
        move |step| {
            if seen == wanted {
                let part = ready.with_extension("part");
                std::fs::write(&part, format!("{step:?}")).unwrap();
                std::fs::rename(&part, &ready).unwrap();
                std::thread::sleep(std::time::Duration::from_secs(120));
            }
            seen += 1;
            Ok(())
        },
        || {
            let hold = root.join("hold");
            let place = move |_: &Path| Some(HoldPlace::new(&hold));
            let settings = PublishSettings {
                journal: Some(&store),
                overwrite: true,
                hold_place: Some(&place),
                ..Default::default()
            };
            let links = FileLinkStore(root.join("links"));
            let save = if std::env::var(MULTI).is_ok() {
                SaveSettings {
                    link_folders: vec![root.join("lib"), root.join("hold")],
                    journal: Some(&links),
                    ..Default::default()
                }
            } else {
                SaveSettings::default()
            };
            let _ = replace_and_hold(
                &root.join("staging/new.m4a"),
                &root.join("lib/01 Song.m4a"),
                &Verdict::Passed,
                &save,
                &settings,
            );
        },
    );
}

pub(super) fn somewhere(root: &Path, content: &[u8]) -> bool {
    fn walk(dir: &Path, content: &[u8]) -> bool {
        std::fs::read_dir(dir).unwrap().any(|e| {
            let p = e.unwrap().path();
            if p.is_dir() {
                walk(&p, content)
            } else {
                std::fs::read(&p).is_ok_and(|b| b == content)
            }
        })
    }
    walk(root, content)
}

#[test]
fn a_killed_replacement_never_loses_either_file_or_leaves_a_partial_one() {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    for (index, mode) in Mode::ALL.iter().enumerate() {
        if *mode == Mode::Reservation {
            continue;
        }
        for step in 0.. {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path();
            kill_set_up(root);
            let Some(at) = kill_test("publish::hold_tests::killed_replace", root, step, index)
            else {
                break;
            };
            let label = format!("{mode:?} killed at step {step} ({at})");
            let name = root.join("lib/01 Song.m4a");
            match std::fs::read(&name) {
                Ok(b) => assert!(b == OLD || b == NEW, "{label}: a partial file"),
                Err(e) => {
                    assert_eq!(e.kind(), std::io::ErrorKind::NotFound, "{label}");
                    // Absent only while a record says why (rule K5).
                    let store = Store(root.join("store"));
                    assert!(
                        store
                            .records()
                            .unwrap()
                            .iter()
                            .any(|r| matches!(r, WriteRecord::Hold(_))),
                        "{label}: the name is absent and nothing is recorded"
                    );
                }
            }
            assert!(somewhere(root, OLD), "{label}: the old file is gone");
            assert!(somewhere(root, NEW), "{label}: the new file is gone");
        }
    }
}

/// SFW-K-09: a file with several names, killed at each step, then run again.
/// All names change or none, the hold name is never relinked, nothing is lost.
#[test]
fn a_killed_replacement_of_a_file_with_several_names_is_finished_or_undone_whole() {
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
            crate::hard_links::finish_interrupted_saves(&save).unwrap();
            let a = std::fs::read(root.join("lib/01 Song.m4a")).unwrap();
            let b = std::fs::read(&other).unwrap();
            assert_eq!(a, b, "{label}: the names disagree");
            assert!(a == OLD || a == NEW, "{label}");
            assert!(somewhere(root, OLD), "{label}: the old file is gone");
            assert!(somewhere(root, NEW), "{label}: the new file is gone");
        }
    }
}

/// A swap under several names that stops part-way keeps its own record, and
/// finishing it later completes the swap. The held original must then still be
/// there, with its record: it is the only whole copy of the old file.
#[cfg(unix)]
#[test]
fn a_swap_left_part_way_keeps_the_held_original_and_its_record() {
    use super::recover::recover_all;
    for other_drive in [false, true] {
        let f = fixture();
        // Sorts BEFORE the final name, so the swapped-in name is the last one
        // touched and the final name still holds the old content when the
        // swap stops: the link half of the fix is what keeps the hold.
        let other = f.library.join("00 Other.m4a");
        std::fs::hard_link(&f.final_name, &other).unwrap();
        let journal = MemoryJournal::default();
        let links = LinkStore::default();
        let place = hold_at(&f.hold);
        let settings = PublishSettings {
            journal: Some(&journal),
            overwrite: true,
            hold_place: Some(&place),
            ..Default::default()
        };
        let save = SaveSettings {
            link_folders: vec![f.library.clone(), f.hold.clone()],
            journal: Some(&links),
            ..Default::default()
        };
        fault::play_other_drive(other_drive);
        let failed = fault::with(
            |step| match step {
                Step::Rename(1) | Step::Restore(0) => Err(std::io::ErrorKind::TimedOut.into()),
                _ => Ok(()),
            },
            || {
                replace_and_hold(
                    &f.new_file,
                    &f.final_name,
                    &Verdict::Passed,
                    &save,
                    &settings,
                )
            },
        )
        .unwrap();
        fault::play_other_drive(false);
        assert!(
            matches!(
                failed,
                Err(HoldError::Save(
                    crate::safe_save::SaveError::Incomplete { .. }
                ))
            ),
            "other_drive={other_drive}: {failed:?}"
        );
        // The held original and the record of the hold are both kept.
        assert_eq!(held_files(&f).len(), 1, "other_drive={other_drive}");
        assert_eq!(
            records(&journal).0,
            1,
            "other_drive={other_drive}: the hold's record was forgotten"
        );
        // Start-up recovery finishes the save, and does not undo the hold.
        let report = recover_all(&save, &journal, &settings).unwrap();
        assert!(
            report.saves.iter().all(|(_, r)| r.is_ok()),
            "{:?}",
            report.saves
        );
        assert_eq!(std::fs::read(&f.final_name).unwrap(), NEW);
        let kept: Vec<_> = held_files(&f)
            .into_iter()
            .filter(|p| !p.to_string_lossy().ends_with(".lock"))
            .collect();
        assert!(
            kept.iter()
                .any(|p| std::fs::read(p).ok().as_deref() == Some(OLD)),
            "other_drive={other_drive}: the old file is gone: {kept:?}"
        );
    }
}

#[test]
fn only_a_swap_that_began_counts_as_left_part_way() {
    use crate::safe_save::SaveError;
    let p = || PathBuf::from("x");
    // Raised before any name is changed: the swap never began.
    assert!(!swap_left_state(&HoldError::Save(
        SaveError::UnfinishedSave { path: p() }
    )));
    assert!(!swap_left_state(&HoldError::Save(
        SaveError::OtherUnfinishedSave {
            path: p(),
            name: p(),
            temporary: p()
        }
    )));
    // Raised after names may have changed.
    assert!(swap_left_state(&HoldError::Save(SaveError::Incomplete {
        path: p(),
        reason: String::new(),
        repair: String::new(),
        updated: vec![],
        not_updated: vec![],
    })));
    assert!(swap_left_state(&HoldError::Save(
        SaveError::RecordMismatch {
            path: p(),
            reason: String::new()
        }
    )));
    assert!(swap_left_state(&HoldError::Save(
        SaveError::CopyNotDeleted {
            copy: p(),
            source: Box::new(SaveError::CanStillBeFinished { path: p() }),
        }
    )));
    assert!(!swap_left_state(&HoldError::Save(
        SaveError::CopyNotDeleted {
            copy: p(),
            source: Box::new(SaveError::UnfinishedSave { path: p() }),
        }
    )));
}

/// Recovery that cannot finish a part-way save keeps the hold and its record:
/// the held original may be the only whole copy of the file.
#[test]
fn recovery_keeps_a_hold_whose_save_could_not_be_finished() {
    use super::recover::{recover_all, HoldRecovery};
    let f = fixture();
    let other = f.library.join("00 Other.m4a");
    std::fs::hard_link(&f.final_name, &other).unwrap();
    let journal = MemoryJournal::default();
    let links = LinkStore::default();
    let place = hold_at(&f.hold);
    let settings = PublishSettings {
        journal: Some(&journal),
        overwrite: true,
        hold_place: Some(&place),
        ..Default::default()
    };
    let save = SaveSettings {
        link_folders: vec![f.library.clone(), f.hold.clone()],
        journal: Some(&links),
        ..Default::default()
    };
    let failed = fault::with(
        |step| match step {
            Step::Rename(1) | Step::Restore(0) => Err(std::io::ErrorKind::TimedOut.into()),
            _ => Ok(()),
        },
        || {
            replace_and_hold(
                &f.new_file,
                &f.final_name,
                &Verdict::Passed,
                &save,
                &settings,
            )
        },
    )
    .unwrap();
    assert!(failed.is_err());
    assert_eq!(records(&journal).0, 1);
    // Recovery's own attempt to finish the save fails too.
    let report = fault::with(
        |step| match step {
            Step::Rename(_) | Step::Restore(_) => Err(std::io::ErrorKind::TimedOut.into()),
            _ => Ok(()),
        },
        || recover_all(&save, &journal, &settings),
    )
    .unwrap()
    .unwrap();
    assert!(
        report.saves.iter().any(|(_, r)| r.is_err()),
        "{:?}",
        report.saves
    );
    assert!(
        report
            .holds
            .iter()
            .any(|h| matches!(h, HoldRecovery::KeptEverything { .. })),
        "{:?}",
        report.holds
    );
    // Nothing was undone: the hold and its record are still there.
    assert_eq!(records(&journal).0, 1);
    assert!(held_files(&f)
        .iter()
        .any(|p| std::fs::read(p).ok().as_deref() == Some(OLD)));
}

/// Nothing stands at the name and the new file comes from another drive: it is
/// copied, checked and published, and the source is consumed (B6).
#[test]
fn a_new_file_from_another_drive_is_consumed_when_nothing_stood_at_the_name() {
    let f = fixture();
    std::fs::remove_file(&f.final_name).unwrap();
    let journal = MemoryJournal::default();
    fault::play_other_drive(true);
    let out = replace(&f, &journal);
    fault::play_other_drive(false);
    let done = out.unwrap();
    assert!(done.held.is_none());
    assert_eq!(std::fs::read(&f.final_name).unwrap(), NEW);
    assert!(!f.new_file.exists(), "the copied-from file was left behind");
}
