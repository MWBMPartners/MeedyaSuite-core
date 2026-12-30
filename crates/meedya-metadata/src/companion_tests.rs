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

#[derive(Default)]
struct Links(RefCell<Vec<crate::LinkRecord>>);

impl crate::LinkJournal for Links {
    fn save(&self, record: &crate::LinkRecord) -> io::Result<()> {
        let mut records = self.0.borrow_mut();
        records.retain(|r| r.id() != record.id());
        records.push(record.clone());
        Ok(())
    }
    fn remove(&self, id: &str) -> io::Result<()> {
        self.0.borrow_mut().retain(|r| r.id() != id);
        Ok(())
    }
    fn records(&self) -> io::Result<Vec<crate::LinkRecord>> {
        Ok(self.0.borrow().clone())
    }
}

/// Write a hard-linked companion with `hook` acting as the other program.
fn write_linked(
    hook: impl FnMut(Step) -> io::Result<()> + 'static,
    f: &Folder,
    store: &Links,
) -> Option<Result<(), CompanionError>> {
    let settings = SaveSettings {
        link_folders: vec![f.dir.path().to_path_buf()],
        journal: Some(store),
        ..Default::default()
    };
    let expected = f.expected();
    fault::with(hook, || {
        write_companion(
            &f.file,
            &expected,
            &settings,
            &PublishSettings::default(),
            &mut put_new,
        )
    })
}

fn linked() -> (Folder, PathBuf) {
    let f = Folder::new();
    let other = f.file.with_file_name("other");
    std::fs::hard_link(&f.file, &other).unwrap();
    (f, other)
}

#[test]
fn an_unseen_change_to_a_hard_linked_file_is_kept() {
    // `Renamed(0)`: after one name already holds the new file.
    for step in [
        Step::Found,
        Step::Recorded,
        Step::Rename(0),
        Step::Renamed(0),
    ] {
        let (f, other) = linked();
        let store = Links::default();
        let file = f.file.clone();
        let second = other.clone();
        let mut done = false;
        let result = write_linked(
            move |at| {
                if at == step && !done {
                    done = true;
                    // Whichever name still holds the old file.
                    let old = [&file, &second]
                        .into_iter()
                        .find(|p| std::fs::read(p).is_ok_and(|b| b == OLD))
                        .unwrap();
                    change_unseen(old);
                }
                Ok(())
            },
            &f,
            &store,
        )
        .unwrap();
        assert_eq!(result.unwrap_err().code(), "changed", "{step:?}");
        assert_eq!(f.bytes(), br#"{"odd":true}"#, "{step:?}");
        assert_eq!(std::fs::read(&other).unwrap(), br#"{"odd":true}"#);
        assert_eq!(f.entries(), 2, "{step:?}");
    }
}

/// The drive cannot swap in one step: the content is compared again before
/// the old file is moved aside, and again before the new one takes the name.
#[test]
fn an_unseen_change_during_a_two_step_swap_is_kept() {
    for step in [Step::Swap(0), Step::Aside(0)] {
        let (f, other) = linked();
        let store = Links::default();
        let file = f.file.clone();
        let second = other.clone();
        let reached = std::rc::Rc::new(RefCell::new(Vec::new()));
        let log = reached.clone();
        let result = write_linked(
            move |at| {
                log.borrow_mut().push(at);
                if at == step {
                    // At `Aside` the first name is away; the second still
                    // leads to the old file.
                    change_unseen(if file.exists() { &file } else { &second });
                }
                match at {
                    Step::Swap(0) => Err(io::ErrorKind::Unsupported.into()),
                    _ => Ok(()),
                }
            },
            &f,
            &store,
        )
        .unwrap();
        assert_eq!(result.unwrap_err().code(), "changed", "{step:?}");
        // Seen before the old file is moved aside, or else before the new one
        // takes its name.
        let reached = reached.borrow();
        assert_eq!(
            reached.contains(&Step::Aside(0)),
            step == Step::Aside(0),
            "{step:?}"
        );
        assert!(!reached.contains(&Step::Renamed(0)), "{step:?}");
        assert_eq!(f.bytes(), br#"{"odd":true}"#, "{step:?}");
        assert_eq!(std::fs::read(&other).unwrap(), br#"{"odd":true}"#);
    }
}

/// The record keeps what the content must be, so finishing an interrupted
/// save does not replace an edit made meanwhile either.
#[test]
fn finishing_an_interrupted_save_keeps_an_unseen_change() {
    let (f, other) = linked();
    let store = Links::default();
    assert!(write_linked(
        |at| {
            if at == Step::Rename(0) {
                fault::crash();
            }
            Ok(())
        },
        &f,
        &store,
    )
    .is_none());
    change_unseen(&f.file);
    let record = crate::LinkJournal::records(&store).unwrap().remove(0);
    let settings = SaveSettings {
        journal: Some(&store),
        ..Default::default()
    };
    assert!(crate::finish_interrupted_save(&record, &settings).is_err());
    assert_eq!(f.bytes(), br#"{"odd":true}"#);
    assert_eq!(std::fs::read(&other).unwrap(), br#"{"odd":true}"#);
    crate::force_finish_interrupted_save(&record, &settings).unwrap();
    assert_eq!(f.bytes(), br#"{"odd":true}"#);
    assert_eq!(std::fs::read(&other).unwrap(), br#"{"odd":true}"#);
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
    for step in [Step::Named, Step::Reserved, Step::Rename(0)] {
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
