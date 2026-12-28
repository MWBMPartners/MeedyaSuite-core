// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.
//
// A real process is killed at each step of publishing (SFW-B-02, L-07, L-11),
// then a second app looks at what is left: the final name must never hold a
// partial file, the finished file must never be lost, and the second app must
// be able to publish to the same name afterwards.
//
// The first app runs as a second copy of this test program, which stops at the
// chosen step and waits to be killed (the technique of `hard_links_kill_tests`).

use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use super::one::*;
use super::settings::*;
use super::write_journal::{WriteJournal, WriteRecord};
use crate::fault;

pub(super) const CONTENT: &[u8] = b"a finished song, checked and complete";
const ROOT: &str = "MEEDYA_PUBLISH_KILL_ROOT";
const STEP: &str = "MEEDYA_PUBLISH_KILL_STEP";
const MODE: &str = "MEEDYA_PUBLISH_KILL_MODE";

/// An app's own record store: a folder of files.
pub(super) struct Store(pub(super) PathBuf);

impl WriteJournal for Store {
    fn save(&self, record: &WriteRecord) -> io::Result<()> {
        let part = self.0.join(format!("{}.part", record.id()));
        std::fs::write(&part, serde_json::to_vec(record)?)?;
        // Opened for writing: on Windows flushing a read-only handle is refused.
        std::fs::OpenOptions::new()
            .write(true)
            .open(&part)?
            .sync_all()?;
        std::fs::rename(part, self.0.join(format!("{}.json", record.id())))
    }
    fn remove(&self, id: &str) -> io::Result<()> {
        match std::fs::remove_file(self.0.join(format!("{id}.json"))) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }
    fn records(&self) -> io::Result<Vec<WriteRecord>> {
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

/// What the first app's drive does.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Mode {
    /// Renames without overwriting.
    Rename,
    /// Cannot rename without overwriting; links.
    Link,
    /// The source is on another drive.
    Cross,
    /// Can neither rename nor link without overwriting (rule L3).
    Reservation,
}

impl Mode {
    pub(super) const ALL: [Mode; 4] = [Self::Rename, Self::Link, Self::Cross, Self::Reservation];

    pub(super) fn start(self) {
        match self {
            Self::Rename => {}
            Self::Link => fault::refuse_no_replace(true),
            Self::Cross => fault::play_other_drive(true),
            Self::Reservation => {
                fault::refuse_no_replace(true);
                fault::refuse_hard_links(true);
            }
        }
    }
}

pub(super) fn paths(root: &Path) -> (PathBuf, PathBuf, PathBuf) {
    (
        root.join("library"),
        root.join("library/01 Song.m4a"),
        root.join("staging/01 Song.m4a"),
    )
}

pub(super) fn set_up(root: &Path) {
    let (library, _, staged) = paths(root);
    std::fs::create_dir_all(&library).unwrap();
    std::fs::create_dir_all(staged.parent().unwrap()).unwrap();
    std::fs::create_dir_all(root.join("store")).unwrap();
    std::fs::write(&staged, CONTENT).unwrap();
}

/// A library folder, a staging folder with a song and its lyrics, and a store.
pub(super) fn set_up_dirs(root: &Path) {
    set_up(root);
    std::fs::write(root.join("staging/a.m4a"), CONTENT).unwrap();
    std::fs::write(root.join("staging/a.ttml"), b"new lyrics").unwrap();
}

/// The first app: publishes, and at the chosen step waits to be killed.
#[test]
fn killed_publish() {
    let Ok(root) = std::env::var(ROOT) else {
        return;
    };
    let root = PathBuf::from(root);
    let wanted: usize = std::env::var(STEP).unwrap().parse().unwrap();
    let mode = Mode::ALL[std::env::var(MODE).unwrap().parse::<usize>().unwrap()];
    let (_, final_name, staged) = paths(&root);
    let store = Store(root.join("store"));
    let ready = root.join("ready");
    let mut seen = 0;
    mode.start();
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
            Ok(())
        },
        || {
            let settings = PublishSettings {
                journal: Some(&store),
                ..Default::default()
            };
            let _ = publish_one(&staged, &final_name, &settings);
        },
    );
}

/// Run the first app and kill it at step `step`. `None`: it has fewer steps.
pub(super) fn kill_at(root: &Path, step: usize, mode: usize) -> Option<String> {
    kill_test("publish::kill_tests::killed_publish", root, step, mode)
}

/// The same, for the first-app test named `test`.
pub(super) fn kill_test(test: &str, root: &Path, step: usize, mode: usize) -> Option<String> {
    let ready = root.join("ready");
    let mut command = Command::new(std::env::current_exe().unwrap());
    command
        .args(["--exact", test, "--test-threads=1"])
        .env(ROOT, root)
        .env(STEP, step.to_string())
        .env(MODE, mode.to_string())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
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

/// Every file anywhere under `root` that holds the finished song's bytes, and
/// the names that stand at the final name.
pub(super) fn survivors(root: &Path) -> Vec<PathBuf> {
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(&path, out);
            } else if std::fs::read(&path).is_ok_and(|b| b == CONTENT) {
                out.push(path);
            }
        }
    }
    let mut out = Vec::new();
    walk(root, &mut out);
    out
}

#[test]
fn a_killed_publish_never_leaves_a_partial_file_or_loses_the_song() {
    for (index, mode) in Mode::ALL.iter().enumerate() {
        for step in 0.. {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path();
            set_up(root);
            let (library, final_name, staged) = paths(root);
            let Some(at) = kill_at(root, step, index) else {
                // The publish had no step this high: it ran to its end.
                assert_eq!(std::fs::read(&final_name).unwrap(), CONTENT);
                break;
            };
            let label = format!("{mode:?} killed at step {step} ({at})");
            if *mode == Mode::Reservation {
                // An empty placeholder may stand at the name until recovery.
                let store = Store(root.join("store"));
                let found = super::reserve::recover_reservations(&store).unwrap();
                for outcome in &found {
                    if let super::reserve::Recovery::PlaceholderNeedsPerson { final_name, .. } =
                        outcome
                    {
                        // Only the intention was recorded (SFW-L-11): reported,
                        // never removed by itself, removed on request.
                        assert!(final_name.exists(), "{label}");
                        assert!(
                            super::reserve::remove_placeholder_on_request(final_name, &store)
                                .unwrap(),
                            "{label}"
                        );
                    }
                }
            }
            // The final name never holds a partial file.
            match std::fs::read(&final_name) {
                Ok(bytes) => assert_eq!(bytes, CONTENT, "{label}: partial file"),
                Err(e) => assert_eq!(e.kind(), io::ErrorKind::NotFound, "{label}"),
            }
            // The song is never lost.
            assert!(!survivors(root).is_empty(), "{label}: the song is gone");
            // A second app can publish to the same name afterwards.
            let again = root.join("staging/second.m4a");
            std::fs::write(&again, CONTENT).unwrap();
            let store = Store(root.join("store2"));
            std::fs::create_dir_all(root.join("store2")).unwrap();
            let settings = PublishSettings {
                journal: Some(&store),
                ..Default::default()
            };
            let published_before = final_name.exists();
            let out = publish_one(&again, &final_name, &settings);
            if published_before {
                // The first app had already published: the second must refuse.
                assert!(
                    matches!(out, Err(PublishError::NameTaken { .. })),
                    "{label}: overwrote a published file"
                );
            } else {
                out.unwrap_or_else(|e| panic!("{label}: the name stayed unusable: {e}"));
            }
            assert_eq!(std::fs::read(&final_name).unwrap(), CONTENT, "{label}");
            let _ = (library, staged);
        }
    }
}
