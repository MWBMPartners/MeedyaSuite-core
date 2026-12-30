// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.
//
// Tests of `companion` that need the fault hooks (`fault`): other programs
// acting part-way, a full disk, a failed flush and a killed process. The
// others are in `tests/companion.rs`.

use super::*;
use crate::publish::{WriteJournal, WriteRecord};

const OLD: &[u8] = br#"{"old":true}"#;
const NEW: &[u8] = br#"{"new":true,"longer":"than the old one"}"#;

struct Folder {
    dir: tempfile::TempDir,
    file: PathBuf,
    _no_starts: crate::fault::NoProgramStarts,
}

impl Folder {
    /// With the old file in place.
    fn new() -> Self {
        let f = Self::empty();
        std::fs::write(&f.file, OLD).unwrap();
        f
    }

    fn empty() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let file = std::fs::canonicalize(dir.path())
            .unwrap()
            .join("Concert.meedyameta");
        Self {
            dir,
            file,
            _no_starts: crate::fault::no_program_starts(),
        }
    }

    fn entries(&self) -> usize {
        std::fs::read_dir(self.dir.path()).unwrap().count()
    }

    fn bytes(&self) -> Vec<u8> {
        std::fs::read(&self.file).unwrap()
    }

    fn expected(&self) -> Expected {
        read_companion(&self.file, 1 << 20)
            .unwrap()
            .unwrap()
            .expected()
    }
}

fn put_new(out: &mut dyn Write) -> Result<(), String> {
    out.write_all(NEW).map_err(|e| e.to_string())
}

fn write(path: &Path, expected: &Expected) -> Result<(), CompanionError> {
    write_companion(
        path,
        expected,
        &SaveSettings::default(),
        &PublishSettings::default(),
        &mut put_new,
    )
}

/// Run a write during which `act` plays another program at `step`.
fn during(
    f: &Folder,
    expected: Expected,
    step: Step,
    act: impl Fn(&Path) + 'static,
) -> Result<(), CompanionError> {
    let file = f.file.clone();
    fault::with(
        move |at| {
            if at == step {
                act(&file);
            }
            Ok(())
        },
        || write(&f.file, &expected),
    )
    .expect("no crash")
}

#[test]
fn a_change_between_reading_and_the_swap_is_never_overwritten() {
    for step in [Step::Reserved, Step::Changed, Step::Rename(0)] {
        let f = Folder::new();
        let expected = f.expected();
        let error = during(&f, expected, step, |file| {
            std::fs::write(file, b"another program's").unwrap();
        })
        .unwrap_err();
        assert_eq!(error.code(), "changed", "{step:?}: {error}");
        assert_eq!(f.bytes(), b"another program's");
        assert_eq!(f.entries(), 1);
    }
}

/// The same length with the modification time put back.
#[cfg(unix)]
#[test]
fn a_change_that_hides_its_time_is_seen() {
    let f = Folder::new();
    let expected = f.expected();
    let error = during(&f, expected, Step::Rename(0), |file| {
        let modified = std::fs::metadata(file).unwrap().modified().unwrap();
        // Long enough for the change time to move on a coarse clock.
        std::thread::sleep(std::time::Duration::from_millis(20));
        std::fs::write(file, br#"{"odd":true}"#).unwrap();
        let handle = OpenOptions::new().write(true).open(file).unwrap();
        handle.set_modified(modified).unwrap();
    })
    .unwrap_err();
    assert_eq!(error.code(), "changed", "{error}");
    assert_eq!(f.bytes(), br#"{"odd":true}"#);
}

#[cfg(unix)]
#[test]
fn a_link_swapped_in_after_the_check_is_not_followed() {
    for step in [Step::Reserved, Step::Rename(0)] {
        let f = Folder::new();
        let expected = f.expected();
        let other = f.file.with_file_name("other");
        std::fs::write(&other, OLD).unwrap();
        let to = other.clone();
        let error = during(&f, expected, step, move |file| {
            std::fs::remove_file(file).unwrap();
            std::os::unix::fs::symlink(&to, file).unwrap();
        })
        .unwrap_err();
        assert_eq!(error.code(), "changed", "{error}");
        assert_eq!(std::fs::read(&other).unwrap(), OLD);
        assert_eq!(std::fs::read_link(&f.file).unwrap(), other);
        assert_eq!(f.entries(), 2);
    }
}

/// The file moved aside and a link to it left at its name: same file, same
/// content, so only the change time tells.
#[cfg(unix)]
#[test]
fn a_link_to_the_same_file_put_at_the_name_stops_the_write() {
    let f = Folder::new();
    let expected = f.expected();
    let moved = f.file.with_file_name("moved");
    let to = moved.clone();
    let error = during(&f, expected, Step::Rename(0), move |file| {
        std::thread::sleep(std::time::Duration::from_millis(20));
        std::fs::rename(file, &to).unwrap();
        std::os::unix::fs::symlink(&to, file).unwrap();
    })
    .unwrap_err();
    assert_eq!(error.code(), "changed", "{error}");
    assert_eq!(std::fs::read(&moved).unwrap(), OLD);
    assert!(f.file.symlink_metadata().unwrap().is_symlink());
}

#[test]
fn a_file_that_appears_before_a_new_one_is_published_is_kept() {
    let f = Folder::empty();
    let error = during(&f, Expected::Absent, Step::Publish, |file| {
        std::fs::write(file, b"somebody else's").unwrap();
    })
    .unwrap_err();
    assert_eq!(error.code(), "changed", "{error}");
    assert_eq!(f.bytes(), b"somebody else's");
    assert_eq!(f.entries(), 1);
}

#[cfg(unix)]
#[test]
fn a_link_that_appears_before_a_new_file_is_published_is_not_followed() {
    let f = Folder::empty();
    let other = f.file.with_file_name("other");
    let to = other.clone();
    let error = during(&f, Expected::Absent, Step::Publish, move |file| {
        std::os::unix::fs::symlink(&to, file).unwrap();
    })
    .unwrap_err();
    assert_eq!(error.code(), "changed", "{error}");
    assert!(!other.exists());
    assert!(f.file.symlink_metadata().unwrap().is_symlink());
    assert_eq!(f.entries(), 1);
}

#[test]
fn a_full_disk_or_failed_flush_changes_nothing() {
    for existing in [true, false] {
        let steps: &[Step] = if existing {
            &[Step::Reserved, Step::Copied, Step::Changed, Step::Verified]
        } else {
            &[Step::Reserved, Step::Changed, Step::Verified]
        };
        for &step in steps {
            for kind in [io::ErrorKind::StorageFull, io::ErrorKind::Other] {
                let f = if existing {
                    Folder::new()
                } else {
                    Folder::empty()
                };
                let expected = if existing {
                    f.expected()
                } else {
                    Expected::Absent
                };
                let error = fault::with(
                    move |at| match at == step {
                        true => Err(kind.into()),
                        false => Ok(()),
                    },
                    || write(&f.file, &expected),
                )
                .unwrap()
                .unwrap_err();
                if kind == io::ErrorKind::StorageFull {
                    assert_eq!(error.code(), "not-enough-space", "{step:?}: {error}");
                }
                if existing {
                    assert_eq!(f.bytes(), OLD, "{step:?}");
                }
                assert_eq!(f.entries(), usize::from(existing), "{step:?}");
            }
        }
    }
}

#[test]
fn a_write_that_fails_counts_even_if_the_caller_ignores_it() {
    let f = Folder::new();
    // Opened for reading only, so every write to it fails.
    let mut file = File::open(&f.file).unwrap();
    let outcome = fill(&mut file, &mut |out| {
        let _ = out.write_all(NEW);
        Ok(())
    });
    assert!(matches!(outcome, Err(Fill::Io(_))));
}

/// Killed at each stage: the name holds the old file or the new one, whole,
/// what is left carries our names, and the next write works.
#[test]
fn killed_at_each_stage_leaves_a_whole_file() {
    let replacing = [
        Step::Reserved,
        Step::Copied,
        Step::Changed,
        Step::Verified,
        Step::Rename(0),
        Step::Swap(0),
        Step::Renamed(0),
    ];
    let creating = [
        Step::Reserved,
        Step::Changed,
        Step::Verified,
        Step::FileFlushed,
        Step::Publish,
        Step::Published,
    ];
    for (existing, steps) in [(true, &replacing[..]), (false, &creating[..])] {
        for &step in steps {
            let f = if existing {
                Folder::new()
            } else {
                Folder::empty()
            };
            let expected = if existing {
                f.expected()
            } else {
                Expected::Absent
            };
            let killed = fault::with(
                move |at| {
                    if at == step {
                        fault::crash();
                    }
                    Ok(())
                },
                || write(&f.file, &expected),
            );
            assert!(killed.is_none(), "{step:?} was not reached");
            let after = std::fs::read(&f.file).ok();
            match after.as_deref() {
                Some(bytes) => assert!(bytes == NEW || (existing && bytes == OLD), "{step:?}"),
                None => assert!(!existing, "{step:?}: the file is gone"),
            }
            for entry in std::fs::read_dir(f.dir.path()).unwrap() {
                let name = entry.unwrap().file_name();
                assert!(
                    name == "Concert.meedyameta" || crate::leftovers::is_ours(&name),
                    "{step:?}: {name:?}"
                );
            }
            // The next write is not blocked by what is left.
            let expected = match after {
                Some(_) => f.expected(),
                None => Expected::Absent,
            };
            write(&f.file, &expected).unwrap_or_else(|e| panic!("{step:?}: {e}"));
            assert_eq!(f.bytes(), NEW);
            // Clean-up sees the leftovers and never harms the file.
            let left = f.entries() - 1;
            let report = crate::remove_leftover_save_files(
                &[f.dir.path().to_path_buf()],
                std::time::Duration::ZERO,
                None,
            );
            if left > 0 {
                assert!(
                    !report.removed.is_empty() || !report.kept.is_empty(),
                    "{step:?}: clean-up did not see what was left"
                );
            }
            assert_eq!(f.bytes(), NEW);
        }
    }
}

/// The list of codes is part of the public surface.
#[test]
fn the_codes_are_fixed() {
    let path = || PathBuf::from("x");
    let io = || io::Error::from(io::ErrorKind::Other);
    let errors = [
        CompanionError::NotRegularFile {
            path: path(),
            found: "a link",
        },
        CompanionError::TooLarge {
            path: path(),
            size: 2,
            max: 1,
        },
        CompanionError::CloudOnly { path: path() },
        CompanionError::Cancelled { path: path() },
        CompanionError::Changed { path: path() },
        CompanionError::HardLinked {
            path: path(),
            names: 2,
        },
        CompanionError::NoOneStep { path: path() },
        CompanionError::Write {
            path: path(),
            reason: String::new(),
        },
        CompanionError::NotEnoughSpace { path: path() },
        CompanionError::ReadOnly { path: path() },
        CompanionError::InvalidPath { path: path() },
        CompanionError::Io {
            path: path(),
            step: "read",
            source: io(),
        },
        CompanionError::Save(SaveError::Busy { path: path() }),
        CompanionError::Publish(PublishError::NameTaken { path: path() }),
    ];
    assert_eq!(
        errors.map(|e| e.code()),
        [
            "not-regular-file",
            "too-large",
            "cloud-only",
            "cancelled",
            "changed",
            "hard-linked",
            "no-one-step",
            "write-failed",
            "not-enough-space",
            "read-only",
            "invalid-path",
            "io",
            "save-refused",
            "publish-refused",
        ]
    );
}

/// Another program's change of the same length, with the modification time put
/// back.
fn change_unseen(file: &Path) {
    let modified = std::fs::metadata(file).unwrap().modified().unwrap();
    std::fs::write(file, br#"{"odd":true}"#).unwrap();
    let handle = OpenOptions::new().write(true).open(file).unwrap();
    handle.set_modified(modified).unwrap();
}

/// A drive with no change time: only the content shows the edit.
#[test]
fn an_unseen_change_is_found_by_its_content() {
    for step in [Step::Reserved, Step::Changed, Step::Rename(0)] {
        let f = Folder::new();
        let expected = f.expected();
        fault::play_coarse_times(true);
        let result = during(&f, expected, step, change_unseen);
        fault::play_coarse_times(false);
        assert_eq!(result.unwrap_err().code(), "changed", "{step:?}");
        assert_eq!(f.bytes(), br#"{"odd":true}"#, "{step:?}");
        assert_eq!(f.entries(), 1);
    }
}

/// A drive that cannot swap a file in one step: a companion file is not saved
/// in two, even with a record store and two-step saving allowed.
#[test]
fn a_drive_without_a_one_step_swap_is_refused() {
    let f = Folder::new();
    let result = during_failing(&f, Step::Swap(0), io::ErrorKind::Unsupported);
    assert_eq!(result.unwrap_err().code(), "no-one-step");
    assert_eq!(f.bytes(), OLD);
    assert_eq!(f.entries(), 1);
}

fn during_failing(f: &Folder, step: Step, kind: io::ErrorKind) -> Result<(), CompanionError> {
    let expected = f.expected();
    fault::with(
        move |at| match at == step {
            true => Err(kind.into()),
            false => Ok(()),
        },
        || write(&f.file, &expected),
    )
    .unwrap()
}

/// A further name made while the file is being saved stops the save.
#[test]
fn a_further_name_made_during_the_write_is_refused() {
    for coarse in [false, true] {
        for step in [Step::Named, Step::Reserved, Step::Changed, Step::Rename(0)] {
            let f = Folder::new();
            let expected = f.expected();
            let other = f.file.with_file_name("other");
            let to = other.clone();
            fault::play_coarse_times(coarse);
            let result = during(&f, expected, step, move |file| {
                std::fs::hard_link(file, &to).unwrap()
            });
            fault::play_coarse_times(false);
            assert_eq!(result.unwrap_err().code(), "hard-linked", "{step:?}");
            assert_eq!(f.bytes(), OLD, "{step:?}");
            assert_eq!(std::fs::read(&other).unwrap(), OLD, "{step:?}");
            assert_eq!(f.entries(), 2, "{step:?}");
        }
    }
}

/// Changed after its content was compared, before the rename: the checks that
/// follow the comparison see it.
#[test]
fn a_change_after_the_content_is_compared_is_seen() {
    fn replaced(file: &Path) {
        let other = file.with_file_name("new");
        std::fs::write(&other, br#"{"odd":true}"#).unwrap();
        std::fs::rename(other, file).unwrap();
    }
    fn edited(file: &Path) {
        std::fs::write(file, br#"{"odd":true,"and":"longer"}"#).unwrap();
    }
    for act in [replaced as fn(&Path), edited] {
        let f = Folder::new();
        let expected = f.expected();
        let result = during(&f, expected, Step::Hashed, act);
        assert_eq!(result.unwrap_err().code(), "changed");
        assert_ne!(f.bytes(), NEW);
        assert_ne!(f.bytes(), OLD);
        assert_eq!(f.entries(), 1);
    }
}

/// A failure that is something other than "the file is gone" is reported as
/// it is, even when the file has gone too.
#[test]
fn another_failure_is_not_reported_as_a_change() {
    let f = Folder::new();
    let expected = f.expected();
    let file = f.file.clone();
    let result = fault::with(
        move |at| match at {
            Step::Reserved => {
                std::fs::remove_file(&file).unwrap();
                Err(io::ErrorKind::StorageFull.into())
            }
            _ => Ok(()),
        },
        || write(&f.file, &expected),
    )
    .unwrap();
    assert_eq!(result.unwrap_err().code(), "not-enough-space");
    assert_eq!(f.entries(), 0);
}

/// The check before a write does not follow a link or wait for a pipe put at
/// the name after it has looked.
#[cfg(unix)]
#[test]
fn check_writable_does_not_follow_or_wait_for_what_appears() {
    use std::os::unix::fs::PermissionsExt;
    for pipe in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.meedyameta");
        std::fs::write(&file, OLD).unwrap();
        // Following the link would report this file's "read only" instead.
        let other = dir.path().join("other");
        std::fs::write(&other, OLD).unwrap();
        std::fs::set_permissions(&other, std::fs::Permissions::from_mode(0o400)).unwrap();
        let made = dir.path().join("made");
        match pipe {
            true => {
                let status = fault::starting_program(|| {
                    std::process::Command::new("mkfifo").arg(&made).status()
                });
                assert!(status.unwrap().success());
            }
            false => std::os::unix::fs::symlink(&other, &made).unwrap(),
        }
        let folder = dir.path().to_path_buf();
        let (send, receive) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let at_name = folder.join("a.meedyameta");
            let result = fault::with(
                move |at| {
                    if at == Step::Named {
                        std::fs::rename(&made, &at_name).unwrap();
                    }
                    Ok(())
                },
                || {
                    let name = OsStr::new("a.meedyameta");
                    check_writable(&folder, name, 1, &PublishSettings::default())
                },
            );
            let _ = send.send(result.unwrap().map_err(|e| e.code()));
        });
        let result = receive
            .recv_timeout(std::time::Duration::from_secs(60))
            .unwrap_or_else(|e| panic!("pipe {pipe}: {e}"));
        assert_eq!(result, Err("changed"), "pipe {pipe}");
    }
}

/// The record of a new file's publish says where it goes in full, whatever
/// path the caller gave.
#[test]
fn a_relative_path_is_recorded_in_full() {
    // In the crate's own folder, where tests run, so that it can be named
    // from there. (Not the build folder: it may be somewhere else.)
    let dir = tempfile::tempdir_in(".").unwrap();
    let file = Path::new(dir.path().file_name().unwrap()).join("Concert.meedyameta");
    assert!(file.is_relative());
    let store = Writes::default();
    let new_files = PublishSettings {
        journal: Some(&store),
        ..Default::default()
    };
    let seen = std::rc::Rc::new(RefCell::new(Vec::new()));
    let log = seen.clone();
    let records = &store;
    let result = fault::with(
        move |at| match at {
            Step::Publish => Err(io::ErrorKind::Other.into()),
            _ => Ok(()),
        },
        || {
            write_companion(
                &file,
                &Expected::Absent,
                &SaveSettings::default(),
                &PublishSettings {
                    journal: Some(&Noting(records, log)),
                    ..new_files.clone()
                },
                &mut put_new,
            )
        },
    )
    .unwrap();
    assert!(result.is_err());
    let seen = seen.borrow();
    assert!(!seen.is_empty());
    for path in seen.iter() {
        assert!(path.is_absolute(), "{path:?}");
        assert_eq!(path.file_name().unwrap(), "Concert.meedyameta");
    }
}

/// Notes where each record says the file goes.
struct Noting<'a>(&'a Writes, std::rc::Rc<RefCell<Vec<PathBuf>>>);

impl WriteJournal for Noting<'_> {
    fn save(&self, record: &WriteRecord) -> io::Result<()> {
        if let WriteRecord::Publish(publish) = record {
            self.1.borrow_mut().push(publish.final_name.clone());
        }
        WriteJournal::save(self.0, record)
    }
    fn remove(&self, id: &str) -> io::Result<()> {
        WriteJournal::remove(self.0, id)
    }
    fn records(&self) -> io::Result<Vec<WriteRecord>> {
        WriteJournal::records(self.0)
    }
}

/// Either cancel flag, set while the content is being written, stops a new
/// file from being published.
#[test]
fn a_cancel_during_the_writing_stops_a_new_file() {
    use std::sync::atomic::{AtomicBool, Ordering};
    for save_flag in [true, false] {
        let f = Folder::empty();
        let flags = [AtomicBool::new(false), AtomicBool::new(false)];
        let settings = SaveSettings {
            cancel: Some(&flags[0]),
            ..Default::default()
        };
        let new_files = PublishSettings {
            cancel: Some(&flags[1]),
            ..Default::default()
        };
        let error = write_companion(
            &f.file,
            &Expected::Absent,
            &settings,
            &new_files,
            &mut |out| {
                flags[usize::from(!save_flag)].store(true, Ordering::Relaxed);
                put_new(out)
            },
        )
        .unwrap_err();
        assert_eq!(error.code(), "cancelled", "save flag {save_flag}");
        assert_eq!(f.entries(), 0, "save flag {save_flag}");
    }
}

/// A link put at the name before the file is opened is not followed: here to
/// a file that may not be written, which following would report.
#[cfg(unix)]
#[test]
fn a_link_put_there_before_the_open_is_not_followed() {
    use std::os::unix::fs::PermissionsExt;
    let f = Folder::new();
    let expected = f.expected();
    let other = f.file.with_file_name("other");
    std::fs::write(&other, OLD).unwrap();
    std::fs::set_permissions(&other, std::fs::Permissions::from_mode(0o400)).unwrap();
    let to = other.clone();
    let error = during(&f, expected, Step::Named, move |file| {
        std::fs::remove_file(file).unwrap();
        std::os::unix::fs::symlink(&to, file).unwrap();
    })
    .unwrap_err();
    assert_eq!(error.code(), "changed", "{error}");
    assert_eq!(std::fs::read(&other).unwrap(), OLD);
}

/// A pipe put at the name is never waited for. Run on another thread, so that
/// a wait shows as a failure and not a hang.
#[cfg(unix)]
#[test]
fn a_pipe_put_at_the_name_is_not_waited_for() {
    for step in [Step::Named, Step::Reserved, Step::Copying, Step::Rename(0)] {
        // Made beforehand: starting a program waits for the tests that hold
        // starts off, which must not count against the write's time.
        let pipes = tempfile::tempdir().unwrap();
        let pipe = pipes.path().join("pipe");
        let made =
            fault::starting_program(|| std::process::Command::new("mkfifo").arg(&pipe).status());
        assert!(made.unwrap().success());
        let (send, receive) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let dir = tempfile::tempdir().unwrap();
            let file = dir.path().join("a.meedyameta");
            std::fs::write(&file, OLD).unwrap();
            let expected = read_companion(&file, 1000).unwrap().unwrap().expected();
            let at_name = file.clone();
            let result = fault::with(
                move |at| {
                    if at == step {
                        std::fs::rename(&pipe, &at_name).unwrap();
                    }
                    Ok(())
                },
                || write(&file, &expected),
            );
            let _ = send.send(result.unwrap().map_err(|e| e.code()));
        });
        let result = receive
            .recv_timeout(std::time::Duration::from_secs(60))
            .unwrap_or_else(|e| panic!("{step:?}: {e}"));
        assert_eq!(result, Err("changed"), "{step:?}");
    }
}

#[test]
fn a_file_removed_during_the_write_is_reported_as_changed() {
    for step in [
        Step::Named,
        Step::Reserved,
        Step::Copied,
        Step::Changed,
        Step::Verified,
        Step::Rename(0),
        Step::Swap(0),
    ] {
        let f = Folder::new();
        let expected = f.expected();
        let result = during(&f, expected, step, |file| {
            std::fs::remove_file(file).unwrap()
        });
        // Removed with only the rename left: the rename makes it again.
        if step == Step::Swap(0) {
            continue;
        }
        assert_eq!(result.unwrap_err().code(), "changed", "{step:?}");
        assert_eq!(f.entries(), 0, "{step:?}");
    }
}

/// A store for records of new-file publishing.
#[derive(Default)]
struct Writes(RefCell<Vec<WriteRecord>>);

impl WriteJournal for Writes {
    fn save(&self, record: &WriteRecord) -> io::Result<()> {
        WriteJournal::remove(self, record.id())?;
        self.0.borrow_mut().push(record.clone());
        Ok(())
    }
    fn remove(&self, id: &str) -> io::Result<()> {
        self.0.borrow_mut().retain(|r| r.id() != id);
        Ok(())
    }
    fn records(&self) -> io::Result<Vec<WriteRecord>> {
        Ok(self.0.borrow().clone())
    }
}

/// As exFAT and FAT32 on macOS: no rename that refuses to overwrite, and no
/// hard links.
#[test]
fn a_drive_without_one_step_naming_needs_a_record_store() {
    let f = Folder::empty();
    let folder = f.file.parent().unwrap().to_path_buf();
    let name = OsStr::new("Concert.meedyameta");
    fault::refuse_no_replace(true);
    fault::refuse_hard_links(true);
    let without = PublishSettings::default();
    let checked = check_writable(&folder, name, 10, &without).unwrap_err();
    assert_eq!(checked.code(), "publish-refused");
    assert!(checked.to_string().contains("record store"), "{checked}");
    assert_eq!(f.entries(), 0);
    assert_eq!(
        write(&f.file, &Expected::Absent).unwrap_err().code(),
        "publish-refused"
    );
    assert_eq!(f.entries(), 0);

    let store = Writes::default();
    let with = PublishSettings {
        journal: Some(&store),
        ..Default::default()
    };
    check_writable(&folder, name, 10, &with).unwrap();
    assert_eq!(f.entries(), 0);
    write_companion(
        &f.file,
        &Expected::Absent,
        &SaveSettings::default(),
        &with,
        &mut put_new,
    )
    .unwrap();
    assert_eq!(f.bytes(), NEW);
    assert_eq!(f.entries(), 1);
    assert!(store.0.borrow().is_empty());

    // Switched off, it is refused by both again.
    std::fs::remove_file(&f.file).unwrap();
    let mut off = with.clone();
    off.drive_limits.placeholder_publish = false;
    assert_eq!(
        check_writable(&folder, name, 10, &off).unwrap_err().code(),
        "publish-refused"
    );
    fault::refuse_no_replace(false);
    fault::refuse_hard_links(false);
}

/// A Windows reparse point that is not a link: the reading, the check and the
/// write agree.
#[test]
fn a_reparse_point_is_refused_by_the_check_and_the_write_too() {
    let f = Folder::new();
    let expected = f.expected();
    let folder = f.file.parent().unwrap().to_path_buf();
    let name = OsStr::new("Concert.meedyameta");
    fault::play_reparse_point(true);
    let results = [
        read_companion(&f.file, 1000).map(|_| ()),
        check_writable(&folder, name, 1, &PublishSettings::default()),
        write(&f.file, &expected),
    ];
    fault::play_reparse_point(false);
    for result in results {
        assert_eq!(result.unwrap_err().code(), "not-regular-file");
    }
}

#[test]
fn a_full_disk_a_read_only_folder_and_a_cancel_have_their_own_codes() {
    for existing in [true, false] {
        for (kind, code) in [
            (io::ErrorKind::PermissionDenied, "read-only"),
            (io::ErrorKind::ReadOnlyFilesystem, "read-only"),
            (io::ErrorKind::StorageFull, "not-enough-space"),
        ] {
            let steps: &[Step] = if existing {
                &[Step::Reserved]
            } else {
                &[Step::Reserved, Step::Publish]
            };
            for &step in steps {
                let f = if existing {
                    Folder::new()
                } else {
                    Folder::empty()
                };
                let expected = if existing {
                    f.expected()
                } else {
                    Expected::Absent
                };
                let result = fault::with(
                    move |at| match at == step {
                        true => Err(kind.into()),
                        false => Ok(()),
                    },
                    || write(&f.file, &expected),
                );
                assert_eq!(result.unwrap().unwrap_err().code(), code, "{step:?}");
            }
        }
        let f = if existing {
            Folder::new()
        } else {
            Folder::empty()
        };
        let expected = if existing {
            f.expected()
        } else {
            Expected::Absent
        };
        let stop = std::sync::atomic::AtomicBool::new(true);
        let settings = SaveSettings {
            cancel: Some(&stop),
            ..Default::default()
        };
        let error = write_companion(
            &f.file,
            &expected,
            &settings,
            &PublishSettings::default(),
            &mut put_new,
        )
        .unwrap_err();
        assert_eq!(error.code(), "cancelled", "{error}");
    }
}
