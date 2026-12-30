// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.
//
// Companion files through the public names. The tests that need another
// program acting part-way are in `src/companion_tests.rs`.

// As in the library itself: failures are rare, so their size does not matter.
#![allow(clippy::result_large_err)]

use std::ffi::OsStr;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use meedya_metadata::companion::{
    check_writable, read_companion, write_companion, CompanionError, Expected,
};
use meedya_metadata::publish::PublishSettings;
use meedya_metadata::SaveSettings;

const MAX: u64 = 1 << 20;

fn writable(folder: &Path, name: &OsStr, needed: u64) -> Result<(), CompanionError> {
    check_writable(folder, name, needed, &PublishSettings::default())
}

struct Folder {
    dir: tempfile::TempDir,
    file: PathBuf,
}

impl Folder {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let file = std::fs::canonicalize(dir.path())
            .unwrap()
            .join("Concert.meedyameta");
        Self { dir, file }
    }

    fn holding(content: &[u8]) -> Self {
        let f = Self::new();
        std::fs::write(&f.file, content).unwrap();
        f
    }

    fn path(&self, name: &str) -> PathBuf {
        self.file.with_file_name(name)
    }

    fn entries(&self) -> usize {
        std::fs::read_dir(self.dir.path()).unwrap().count()
    }
}

fn write(path: &Path, expected: &Expected, content: &[u8]) -> Result<(), CompanionError> {
    write_companion(
        path,
        expected,
        &SaveSettings::default(),
        &PublishSettings::default(),
        &mut |out| out.write_all(content).map_err(|e| e.to_string()),
    )
}

fn expected(path: &Path) -> Expected {
    read_companion(path, MAX).unwrap().unwrap().expected()
}

#[test]
fn a_file_is_made_read_and_replaced() {
    let f = Folder::new();
    assert!(read_companion(&f.file, MAX).unwrap().is_none());
    write(&f.file, &Expected::Absent, b"first").unwrap();

    let mut old = read_companion(&f.file, MAX).unwrap().unwrap();
    assert_eq!(old.size(), 5);
    let mut text = String::new();
    old.read_to_string(&mut text).unwrap();
    assert_eq!(text, "first");

    // The writing step may copy from the old file while it is replaced.
    write_companion(
        &f.file,
        &old.expected(),
        &SaveSettings::default(),
        &PublishSettings::default(),
        &mut |out| {
            old.seek(SeekFrom::Start(0)).map_err(|e| e.to_string())?;
            std::io::copy(&mut old, out).map_err(|e| e.to_string())?;
            out.write_all(b" second").map_err(|e| e.to_string())
        },
    )
    .unwrap();
    assert_eq!(std::fs::read(&f.file).unwrap(), b"first second");
    assert_eq!(f.entries(), 1);
}

#[test]
fn anything_unexpected_at_the_name_is_left_alone() {
    let f = Folder::holding(b"theirs");
    let error = write(&f.file, &Expected::Absent, b"ours").unwrap_err();
    assert_eq!(error.code(), "changed");

    // Another content of the same length, and a longer and a shorter one.
    let mine = expected(&f.file);
    for other in [&b"THEIRS"[..], b"theirs and more", b"th"] {
        std::fs::write(&f.file, other).unwrap();
        let error = write(&f.file, &mine, b"ours").unwrap_err();
        assert_eq!(error.code(), "changed");
        assert_eq!(std::fs::read(&f.file).unwrap(), other);
    }

    std::fs::remove_file(&f.file).unwrap();
    assert_eq!(
        write(&f.file, &mine, b"ours").unwrap_err().code(),
        "changed"
    );
    assert_eq!(f.entries(), 0);
}

#[test]
fn a_failed_or_panicking_writing_step_changes_nothing() {
    for existing in [true, false] {
        let f = if existing {
            Folder::holding(b"old")
        } else {
            Folder::new()
        };
        let want = if existing {
            expected(&f.file)
        } else {
            Expected::Absent
        };
        let error = write_companion(
            &f.file,
            &want,
            &SaveSettings::default(),
            &PublishSettings::default(),
            &mut |out| {
                out.write_all(b"half").unwrap();
                Err("could not finish".into())
            },
        )
        .unwrap_err();
        assert!(
            matches!(&error, CompanionError::Write { reason, .. } if reason == "could not finish"),
            "{error}"
        );
        let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            write_companion(
                &f.file,
                &want,
                &SaveSettings::default(),
                &PublishSettings::default(),
                &mut |_| panic!("stop"),
            )
        }));
        assert!(panicked.is_err());
        if existing {
            assert_eq!(std::fs::read(&f.file).unwrap(), b"old");
        }
        assert_eq!(f.entries(), usize::from(existing));
    }
}

#[test]
fn a_folder_and_a_file_that_is_too_large_are_refused() {
    let f = Folder::new();
    std::fs::create_dir(&f.file).unwrap();
    assert_eq!(
        read_companion(&f.file, MAX).unwrap_err().code(),
        "not-regular-file"
    );
    assert_eq!(
        write(&f.file, &Expected::Absent, b"x").unwrap_err().code(),
        "not-regular-file"
    );

    let f = Folder::holding(b"12345");
    assert!(read_companion(&f.file, 5).unwrap().is_some());
    assert!(matches!(
        read_companion(&f.file, 4),
        Err(CompanionError::TooLarge {
            size: 5,
            max: 4,
            ..
        })
    ));
}

#[cfg(unix)]
#[test]
fn a_link_is_never_followed() {
    let f = Folder::new();
    let other = f.path("other");
    std::fs::write(&other, b"theirs").unwrap();
    let theirs = expected(&other);
    std::os::unix::fs::symlink(&other, &f.file).unwrap();
    let broken = f.path("Broken.meedyameta");
    std::os::unix::fs::symlink("nothing-there", &broken).unwrap();
    for link in [&f.file, &broken] {
        assert_eq!(
            read_companion(link, MAX).unwrap_err().code(),
            "not-regular-file"
        );
        for want in [Expected::Absent, theirs] {
            assert_eq!(
                write(link, &want, b"ours").unwrap_err().code(),
                "not-regular-file"
            );
        }
    }
    assert_eq!(std::fs::read(&other).unwrap(), b"theirs");
    assert!(!f.path("nothing-there").exists());
    assert_eq!(f.entries(), 3);
}

/// A pipe must be refused without waiting for someone to write to it.
#[cfg(unix)]
#[test]
fn a_pipe_is_refused_without_waiting() {
    let f = Folder::new();
    match std::process::Command::new("mkfifo").arg(&f.file).status() {
        Ok(status) if status.success() => {}
        other => {
            eprintln!("skipped: mkfifo could not make a pipe ({other:?})");
            return;
        }
    }
    assert_eq!(
        read_companion(&f.file, MAX).unwrap_err().code(),
        "not-regular-file"
    );
    assert_eq!(
        write(&f.file, &Expected::Absent, b"x").unwrap_err().code(),
        "not-regular-file"
    );
    assert_eq!(f.entries(), 1);
}

/// A junction needs no special right; a file link may.
#[cfg(windows)]
#[test]
fn a_reparse_point_is_refused() {
    let f = Folder::new();
    let folder = f.path("real");
    std::fs::create_dir(&folder).unwrap();
    let made = std::process::Command::new("cmd")
        .args(["/c", "mklink", "/J"])
        .arg(&f.file)
        .arg(&folder)
        .status();
    if !made.is_ok_and(|s| s.success()) {
        eprintln!("skipped: no junction could be made");
        return;
    }
    assert_eq!(
        read_companion(&f.file, MAX).unwrap_err().code(),
        "not-regular-file"
    );
    assert_eq!(
        write(&f.file, &Expected::Absent, b"x").unwrap_err().code(),
        "not-regular-file"
    );

    let other = f.path("other");
    std::fs::write(&other, b"theirs").unwrap();
    let link = f.path("Link.meedyameta");
    if let Err(e) = std::os::windows::fs::symlink_file(&other, &link) {
        eprintln!("skipped: no file link could be made ({e})");
        return;
    }
    assert_eq!(
        read_companion(&link, MAX).unwrap_err().code(),
        "not-regular-file"
    );
    assert_eq!(
        write(&link, &Expected::Absent, b"x").unwrap_err().code(),
        "not-regular-file"
    );
    assert_eq!(std::fs::read(&other).unwrap(), b"theirs");
}

#[cfg(unix)]
#[test]
fn permissions_are_kept_and_a_read_only_file_is_left() {
    use std::os::unix::fs::PermissionsExt;
    let set = |path: &Path, mode| {
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
    };
    let f = Folder::holding(b"old");
    set(&f.file, 0o640);
    write(&f.file, &expected(&f.file), b"new").unwrap();
    let mode = std::fs::metadata(&f.file).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o640);

    set(&f.file, 0o440);
    let error = write(&f.file, &expected(&f.file), b"newer").unwrap_err();
    assert_eq!(error.code(), "read-only");
    assert_eq!(std::fs::read(&f.file).unwrap(), b"new");
    assert_eq!(f.entries(), 1);
}

/// A file with more than one name is read, but never written: the other name
/// would be left holding the old content (decision D-070).
#[cfg(any(unix, windows))]
#[test]
fn a_file_with_another_name_is_read_but_never_written() {
    let f = Folder::holding(b"old");
    std::fs::hard_link(&f.file, f.path("other")).unwrap();
    let want = expected(&f.file);
    let error = write(&f.file, &want, b"new").unwrap_err();
    assert_eq!(error.code(), "hard-linked", "{error}");
    let checked = check_writable(
        f.dir.path(),
        f.file.file_name().unwrap(),
        1,
        &PublishSettings::default(),
    )
    .unwrap_err();
    assert_eq!(checked.code(), "hard-linked", "{checked}");
    assert_eq!(std::fs::read(&f.file).unwrap(), b"old");
    assert_eq!(std::fs::read(f.path("other")).unwrap(), b"old");
    assert_eq!(f.entries(), 2);
}

/// Two writers, each adding its own lines and reading again when told the
/// file changed: no line is lost.
#[test]
fn two_writers_at_once_lose_neither_edit() {
    const EACH: usize = 20;
    let f = Folder::new();
    // Far more than two writers need, so that a fault that never passes ends
    // the test instead of hanging it.
    const TRIES: usize = 10_000;
    let add = |line: String| {
        for _ in 0..TRIES {
            let (mut content, want) = match read_companion(&f.file, MAX) {
                Ok(Some(mut old)) => {
                    let mut content = String::new();
                    old.read_to_string(&mut content).unwrap();
                    (content, old.expected())
                }
                Ok(None) => (String::new(), Expected::Absent),
                Err(e) => panic!("{e}"),
            };
            content.push_str(&line);
            match write(&f.file, &want, content.as_bytes()) {
                Ok(()) => return,
                Err(CompanionError::Changed { .. }) => {}
                // Windows refuses a rename onto a file another handle holds in
                // a way it does not share.
                Err(e) if cfg!(windows) => eprintln!("trying again: {e}"),
                Err(e) => panic!("{e}"),
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        panic!("{line:?} was not written in {TRIES} tries");
    };
    std::thread::scope(|scope| {
        for writer in ["a", "b"] {
            scope.spawn(move || {
                for number in 0..EACH {
                    add(format!("{writer}{number}\n"));
                }
            });
        }
    });
    let content = std::fs::read_to_string(&f.file).unwrap();
    for writer in ["a", "b"] {
        for number in 0..EACH {
            let line = format!("{writer}{number}");
            assert_eq!(content.lines().filter(|l| *l == line).count(), 1, "{line}");
        }
    }
    assert_eq!(content.lines().count(), 2 * EACH);
    assert_eq!(f.entries(), 1);
}

/// A bare file name: its folder is "".
#[test]
fn check_writable_takes_the_folder_of_a_bare_name() {
    let folder = Path::new("a.meedyameta").parent().unwrap();
    assert_eq!(folder, Path::new(""));
    writable(folder, OsStr::new("a.meedyameta"), 1).unwrap();
}

#[test]
fn check_writable_leaves_nothing_behind() {
    let f = Folder::new();
    let folder = f.file.parent().unwrap().to_path_buf();
    let name = OsStr::new("Concert.meedyameta");
    writable(&folder, name, 100).unwrap();
    assert_eq!(f.entries(), 0);
    std::fs::write(&f.file, b"kept").unwrap();
    writable(&folder, name, 100).unwrap();
    assert_eq!(std::fs::read(&f.file).unwrap(), b"kept");
    assert_eq!(f.entries(), 1);

    assert_eq!(
        writable(&folder, name, u64::MAX).unwrap_err().code(),
        "not-enough-space"
    );
    for bad in ["", "..", "a/b"] {
        assert_eq!(
            writable(&folder, OsStr::new(bad), 1).unwrap_err().code(),
            "invalid-path",
            "{bad:?}"
        );
    }
    assert!(writable(&folder.join("missing"), name, 1).is_err());
    assert_eq!(
        writable(&f.file, name, 1).unwrap_err().code(),
        "not-regular-file"
    );
    assert_eq!(f.entries(), 1);
}

#[cfg(unix)]
#[test]
fn check_writable_refuses_links_and_read_only() {
    use std::os::unix::fs::PermissionsExt;
    let f = Folder::new();
    let folder = f.file.parent().unwrap().to_path_buf();
    let name = OsStr::new("Concert.meedyameta");
    std::os::unix::fs::symlink("elsewhere", &f.file).unwrap();
    assert_eq!(
        writable(&folder, name, 1).unwrap_err().code(),
        "not-regular-file"
    );
    std::fs::remove_file(&f.file).unwrap();

    let real = f.path("real");
    std::fs::create_dir(&real).unwrap();
    let link = f.path("link");
    std::os::unix::fs::symlink(&real, &link).unwrap();
    // A linked folder is followed, by the check as by the write (D-069).
    writable(&link, name, 1).unwrap();
    write(&link.join(name), &Expected::Absent, b"new").unwrap();
    assert_eq!(std::fs::read(real.join(name)).unwrap(), b"new");
    std::fs::remove_file(real.join(name)).unwrap();

    std::fs::set_permissions(&real, std::fs::Permissions::from_mode(0o555)).unwrap();
    let error = writable(&real, name, 1).unwrap_err();
    std::fs::set_permissions(&real, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(error.code(), "read-only");
}
