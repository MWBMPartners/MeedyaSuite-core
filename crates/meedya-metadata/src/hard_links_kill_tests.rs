// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.
//
// Two apps with two record stores: one is really killed at each step of a
// save of a hard-linked file, then the other saves, cleans up and saves again
// before the first comes back. The names must never end up on two files.

use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use mp4ameta::Tag;

use super::{discard_interrupted_save, finish_interrupted_saves, LinkJournal, LinkRecord};
use crate::fault::{self, Step};
use crate::leftovers::{is_ours, remove_leftover_save_files};
use crate::media_check::MediaMap;
use crate::migration::edit_tags_with;
use crate::safe_save::{stamp, SaveError};
use crate::save_settings::SaveSettings;

const SILENCE: &[u8] = include_bytes!("../tests/fixtures/silence.m4a");
const ROOT: &str = "MEEDYA_KILL_ROOT";
const STEP: &str = "MEEDYA_KILL_STEP";
const MODE: &str = "MEEDYA_KILL_MODE";
/// Set: the first app is finishing its save, not making it.
const RECOVER: &str = "MEEDYA_KILL_RECOVER";

/// An app's own record store: a folder of files.
struct Store(PathBuf);

impl LinkJournal for Store {
    fn save(&self, record: &LinkRecord) -> io::Result<()> {
        let part = self.0.join(format!("{}.part", record.id()));
        std::fs::write(&part, serde_json::to_vec(record)?)?;
        std::fs::rename(part, self.0.join(format!("{}.json", record.id())))
    }
    fn remove(&self, id: &str) -> io::Result<()> {
        match std::fs::remove_file(self.0.join(format!("{id}.json"))) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }
    fn records(&self) -> io::Result<Vec<LinkRecord>> {
        let mut records = Vec::new();
        for entry in std::fs::read_dir(&self.0)? {
            let path = entry?.path();
            if path.extension().is_some_and(|e| e == "json") {
                records.push(serde_json::from_slice(&std::fs::read(path)?)?);
            }
        }
        Ok(records)
    }
}

fn names(root: &Path, count: usize) -> Vec<PathBuf> {
    ["a/x", "a/b/y", "c/z"][..count]
        .iter()
        .map(|n| root.join("library").join(unique(root, &format!("{n}.m4a"))))
        .collect()
}

/// `name` made unique to the folder `root`.
///
/// The processes these tests start can give their temporaries the same random
/// part. This process then takes one test's temporary for another's, which it
/// is holding, when both are for files of the same name (the names held are
/// kept by name alone). So no two tests share a file name.
fn unique(root: &Path, name: &str) -> String {
    let folder = root.file_name().unwrap().to_string_lossy();
    format!("{}-{folder}.m4a", name.strip_suffix(".m4a").unwrap())
}

fn settings<'a>(root: &Path, store: &'a Store) -> SaveSettings<'a> {
    let mut settings = SaveSettings {
        link_folders: vec![root.join("library")],
        journal: Some(store),
        ..Default::default()
    };
    settings.retries.immediate = 0;
    settings
}

/// What the first app's drive does, in one run of these tests.
#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Plain,
    /// The last rename fails, so the save is undone.
    Undo,
    /// No one-step swap.
    TwoStep,
    TwoStepUndo,
}

impl Mode {
    const ALL: [Mode; 4] = [Self::Plain, Self::Undo, Self::TwoStep, Self::TwoStepUndo];

    fn fail(self, step: Step, last: usize) -> io::Result<()> {
        let two = matches!(self, Self::TwoStep | Self::TwoStepUndo);
        match step {
            Step::Swap(_) if two => Err(io::ErrorKind::Unsupported.into()),
            Step::Rename(i) if self == Self::Undo && i == last => {
                Err(io::ErrorKind::TimedOut.into())
            }
            Step::Aside(i) if self == Self::TwoStepUndo && i == last => {
                Err(io::ErrorKind::TimedOut.into())
            }
            _ => Ok(()),
        }
    }
}

/// The first app: saves, and at the chosen step waits to be killed.
#[test]
fn killed_app() {
    let Ok(root) = std::env::var(ROOT) else {
        return;
    };
    let root = PathBuf::from(root);
    let wanted: usize = std::env::var(STEP).unwrap().parse().unwrap();
    let mode = Mode::ALL[std::env::var(MODE).unwrap().parse::<usize>().unwrap()];
    let count = if root.join("library/c").exists() {
        3
    } else {
        2
    };
    let names = names(&root, count);
    let store = Store(root.join("store-a"));
    let ready = root.join("ready");
    let mut seen = 0;
    let recover = std::env::var_os(RECOVER).is_some();
    fault::with(
        move |step| {
            if seen == wanted {
                // Renamed into place, so that it is never read half written.
                let part = ready.with_extension("part");
                std::fs::write(&part, format!("{step:?}")).unwrap();
                std::fs::rename(&part, &ready).unwrap();
                std::thread::sleep(Duration::from_secs(120));
            }
            seen += 1;
            mode.fail(step, count - 1)
        },
        || {
            let settings = settings(&root, &store);
            if recover {
                let _ = finish_interrupted_saves(&settings);
            } else {
                let _ = edit_tags_with(&names[0], &settings, None, |t| t.set_comment("A"));
            }
        },
    );
}

/// Run the first app and kill it at step `step`. `None`: it has fewer steps.
fn kill_at(root: &Path, step: usize, mode: usize, recover: bool) -> Option<String> {
    let ready = root.join("ready");
    let mut command = Command::new(std::env::current_exe().unwrap());
    command
        .args([
            "--exact",
            "hard_links::kill_tests::killed_app",
            "--test-threads=1",
        ])
        .env(ROOT, root)
        .env(STEP, step.to_string())
        .env(MODE, mode.to_string())
        .envs(recover.then_some((RECOVER, "1")))
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    // Not while a test that depends on file locks is running.
    let mut child = fault::starting_program(|| command.spawn()).unwrap();
    let started = Instant::now();
    loop {
        if ready.exists() {
            let at = std::fs::read_to_string(&ready).unwrap();
            // A real kill: nothing in the process runs again.
            child.kill().unwrap();
            child.wait().unwrap();
            std::fs::remove_file(&ready).unwrap();
            return Some(at);
        }
        if let Some(status) = child.try_wait().unwrap() {
            assert!(status.success());
            return None;
        }
        assert!(started.elapsed() < Duration::from_secs(60), "no answer");
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// A name's file identity and who saved it, if it exists.
type Seen = Option<((u64, u64), Option<String>)>;

/// Every name that exists opens a whole file.
fn look(names: &[PathBuf]) -> Vec<Seen> {
    let original = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(original.path(), SILENCE).unwrap();
    let media = MediaMap::read(original.path()).unwrap();
    names
        .iter()
        .map(|n| {
            let (state, _) = stamp(n).ok()?;
            media.check_unchanged(&MediaMap::read(n).unwrap()).unwrap();
            let comment = Tag::read_from_path(n).unwrap().comment().map(str::to_owned);
            Some((state.identity, comment))
        })
        .collect()
}

fn temporaries(root: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for folder in ["library/a", "library/a/b", "library/c"] {
        let Ok(listing) = std::fs::read_dir(root.join(folder)) else {
            continue;
        };
        for entry in listing {
            let entry = entry.unwrap();
            if is_ours(&entry.file_name()) {
                found.push(entry.path());
            }
        }
    }
    found
}

/// One file under every name.
fn assert_one_file(names: &[PathBuf], context: &str) {
    let seen = look(names);
    assert!(
        seen.iter().all(Option::is_some) && seen.windows(2).all(|w| w[0] == w[1]),
        "{context}: the names are not one file: {seen:?}"
    );
}

/// One test for each kind of drive behaviour, so they run side by side.
fn never_split(mode: usize) {
    let mut finished = 0;
    for count in [3, 2] {
        // Which name the second app asks for first.
        for first in 0..count {
            let mut step = 0;
            loop {
                let dir = tempfile::tempdir().unwrap();
                let root = std::fs::canonicalize(dir.path()).unwrap();
                for folder in ["library/a/b", "store-a", "store-b"] {
                    std::fs::create_dir_all(root.join(folder)).unwrap();
                }
                if count == 3 {
                    std::fs::create_dir_all(root.join("library/c")).unwrap();
                }
                let names = names(&root, count);
                std::fs::write(&names[0], SILENCE).unwrap();
                for name in &names[1..] {
                    std::fs::hard_link(&names[0], name).unwrap();
                }
                let Some(at) = kill_at(&root, step, mode, false) else {
                    break;
                };
                // Released before the next program is started.
                let _no_starts = fault::no_program_starts();
                let context = format!("{count} names, mode {mode}, {at}, name {first}");
                let folders = [root.join("library")];
                let store_b = Store(root.join("store-b"));
                let b = settings(&root, &store_b);
                // The second app: every name, cleaning up in between.
                for round in 0..2 {
                    for i in 0..count {
                        let name = &names[(first + i) % count];
                        let before = look(&names);
                        let result = edit_tags_with(name, &b, None, |t| t.set_comment("B"));
                        if let Err(failure) = result {
                            assert_eq!(look(&names), before, "{context}: {failure}");
                            if round == 0 {
                                assert!(
                                    !matches!(failure.error(), Some(SaveError::Incomplete { .. })),
                                    "{context}: {failure}"
                                );
                            }
                        }
                    }
                    remove_leftover_save_files(&folders, Duration::ZERO, Some(&store_b));
                }
                // The first app comes back.
                let store_a = Store(root.join("store-a"));
                let a = settings(&root, &store_a);
                for (record, result) in finish_interrupted_saves(&a).unwrap() {
                    if let Err(e) = result {
                        // Only if the second app replaced a save that had
                        // not yet changed any name.
                        assert!(
                            matches!(e, SaveError::RecordMismatch { .. }),
                            "{context}: {e}"
                        );
                        discard_interrupted_save(&record, &a).unwrap();
                    } else {
                        finished += 1;
                    }
                }
                remove_leftover_save_files(&folders, Duration::ZERO, Some(&store_a));
                assert_one_file(&names, &context);
                // And the file can be saved again, by either.
                edit_tags_with(&names[first], &b, None, |t| t.set_comment("after"))
                    .unwrap_or_else(|e| panic!("{context}: {e}; {:?}", temporaries(&root)));
                assert_one_file(&names, &context);
                assert!(temporaries(&root).is_empty(), "{context}");
                step += 1;
            }
            assert!(step > 8, "{count} {mode}: {step}");
        }
    }
    // The first app's save really was left unfinished, and finished by it.
    assert!(finished > 5, "{finished}");
}

#[test]
fn a_killed_save_is_never_split_by_another_store() {
    never_split(0);
}

#[test]
fn a_save_killed_while_being_undone_is_never_split_by_another_store() {
    never_split(1);
}

#[test]
fn a_killed_two_step_save_is_never_split_by_another_store() {
    never_split(2);
}

#[test]
fn a_two_step_save_killed_while_being_undone_is_never_split_by_another_store() {
    never_split(3);
}

/// The first app is killed while finishing, too; the other app then saves and
/// cleans up before the first comes back again.
#[test]
fn a_recovery_that_is_killed_is_never_split_by_another_store() {
    let mut kills = 0;
    // First killed just after storing the record, and part-way through.
    for (first_kill, mode) in [
        ("Recorded", 0),
        ("Rename(1)", 0),
        ("Recorded", 1),
        ("Recorded", 3),
    ] {
        let mut step = 0;
        loop {
            let dir = tempfile::tempdir().unwrap();
            let root = std::fs::canonicalize(dir.path()).unwrap();
            for folder in ["library/a/b", "library/c", "store-a", "store-b"] {
                std::fs::create_dir_all(root.join(folder)).unwrap();
            }
            let names = names(&root, 3);
            std::fs::write(&names[0], SILENCE).unwrap();
            for name in &names[1..] {
                std::fs::hard_link(&names[0], name).unwrap();
            }
            let reached = (0..).find_map(|n| {
                let at = kill_at(&root, n, mode, false).expect("the step exists");
                (at == first_kill).then_some(()).or_else(|| {
                    // Not there yet: start again from a clean file.
                    reset(&root, &names);
                    None
                })
            });
            assert!(reached.is_some());
            let Some(at) = kill_at(&root, step, mode, true) else {
                break;
            };
            let _no_starts = fault::no_program_starts();
            kills += 1;
            let context = format!("{first_kill}, mode {mode}, finishing killed at {at}");
            let folders = [root.join("library")];
            let store_b = Store(root.join("store-b"));
            let b = settings(&root, &store_b);
            for _ in 0..2 {
                remove_leftover_save_files(&folders, Duration::ZERO, Some(&store_b));
                for name in &names {
                    let before = look(&names);
                    if let Err(failure) = edit_tags_with(name, &b, None, |t| t.set_comment("B")) {
                        assert_eq!(look(&names), before, "{context}: {failure}");
                    }
                }
            }
            let store_a = Store(root.join("store-a"));
            let a = settings(&root, &store_a);
            for (record, result) in finish_interrupted_saves(&a).unwrap() {
                if result.is_err() {
                    discard_interrupted_save(&record, &a)
                        .unwrap_or_else(|e| panic!("{context}: {e}"));
                }
            }
            remove_leftover_save_files(&folders, Duration::ZERO, Some(&store_a));
            assert_one_file(&names, &context);
            step += 1;
        }
    }
    assert!(kills > 15, "{kills}");
}

/// Put the library back to one fresh file under every name.
fn reset(root: &Path, names: &[PathBuf]) {
    for temporary in temporaries(root) {
        std::fs::remove_file(temporary).unwrap();
    }
    for record in std::fs::read_dir(root.join("store-a")).unwrap() {
        std::fs::remove_file(record.unwrap().path()).unwrap();
    }
    for name in names {
        let _ = std::fs::remove_file(name);
    }
    std::fs::write(&names[0], SILENCE).unwrap();
    for name in &names[1..] {
        std::fs::hard_link(&names[0], name).unwrap();
    }
}
