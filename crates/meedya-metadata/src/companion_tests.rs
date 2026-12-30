// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.
//
// Tests of `companion` that need the fault hooks (`fault`): other programs
// acting part-way, a full disk, a failed flush and a killed process. The
// others are in `tests/companion.rs`.

use super::*;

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
    write_companion(path, expected, &SaveSettings::default(), &mut put_new)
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
