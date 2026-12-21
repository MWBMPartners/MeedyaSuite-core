// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.
//
// Tests of the drive basics (SFW-G-01, SFW-G-02, SFW-G-04, SFW-G-06 and the
// no-overwrite publishing that SFW-B-03 relies on). Tests marked "Windows" run
// only there and have not been run by this crate's authors (NOT RUN).

use std::io::Write;

use super::*;

fn folder() -> tempfile::TempDir {
    tempfile::tempdir().unwrap()
}

#[test]
fn renaming_onto_an_existing_name_overwrites_nothing() {
    let dir = folder();
    let (from, to) = (dir.path().join("from.tmp"), dir.path().join("final.m4a"));
    std::fs::write(&from, b"new content").unwrap();
    std::fs::write(&to, b"somebody's song").unwrap();
    match rename_no_replace(&from, &to) {
        // A drive that cannot do it says so; nothing was changed either way.
        Ok(NoReplace::Unsupported) => {}
        Err(e) => assert_eq!(e.kind(), io::ErrorKind::AlreadyExists),
        Ok(NoReplace::Done) => panic!("an existing file was replaced"),
    }
    assert_eq!(std::fs::read(&from).unwrap(), b"new content");
    assert_eq!(std::fs::read(&to).unwrap(), b"somebody's song");
}

#[test]
fn renaming_to_a_free_name_moves_the_file() {
    let dir = folder();
    let (from, to) = (dir.path().join("from.tmp"), dir.path().join("final.m4a"));
    std::fs::write(&from, b"x").unwrap();
    // The test drive supports it (macOS APFS, Linux ext4/tmpfs).
    assert_eq!(rename_no_replace(&from, &to).unwrap(), NoReplace::Done);
    assert!(!from.exists());
    assert_eq!(std::fs::read(&to).unwrap(), b"x");
}

#[test]
fn renaming_a_missing_file_is_an_error() {
    let dir = folder();
    let e = rename_no_replace(&dir.path().join("a"), &dir.path().join("b")).unwrap_err();
    assert_eq!(e.kind(), io::ErrorKind::NotFound);
}

#[test]
fn a_drive_that_cannot_rename_without_replacing_says_so_and_changes_nothing() {
    let dir = folder();
    let (from, to) = (dir.path().join("from.tmp"), dir.path().join("final.m4a"));
    std::fs::write(&from, b"x").unwrap();
    fault::refuse_no_replace(true);
    let answer = rename_no_replace(&from, &to);
    fault::refuse_no_replace(false);
    assert_eq!(answer.unwrap(), NoReplace::Unsupported);
    assert!(from.exists() && !to.exists());
}

#[test]
fn linking_never_replaces_a_name() {
    let dir = folder();
    let (from, to) = (dir.path().join("a"), dir.path().join("b"));
    std::fs::write(&from, b"one").unwrap();
    std::fs::write(&to, b"two").unwrap();
    let e = link_no_replace(&from, &to).unwrap_err();
    assert_eq!(e.kind(), io::ErrorKind::AlreadyExists);
    assert_eq!(std::fs::read(&to).unwrap(), b"two");
    std::fs::remove_file(&to).unwrap();
    assert_eq!(link_no_replace(&from, &to).unwrap(), NoReplace::Done);
    assert_eq!(std::fs::read(&to).unwrap(), b"one");
}

#[test]
fn a_drive_without_hard_links_says_so() {
    let dir = folder();
    let (from, to) = (dir.path().join("a"), dir.path().join("b"));
    std::fs::write(&from, b"one").unwrap();
    fault::refuse_hard_links(true);
    let answer = link_no_replace(&from, &to);
    fault::refuse_hard_links(false);
    assert_eq!(answer.unwrap(), NoReplace::Unsupported);
    assert!(!to.exists());
}

#[test]
fn an_exclusive_file_is_created_only_once() {
    let dir = folder();
    let path = dir.path().join("01 Song.m4a");
    let mut first = create_exclusive(&path).unwrap();
    first.write_all(b"").unwrap();
    let e = create_exclusive(&path).unwrap_err();
    assert_eq!(e.kind(), io::ErrorKind::AlreadyExists);
    assert_eq!(std::fs::metadata(&path).unwrap().len(), 0);
}

#[cfg(unix)]
#[test]
fn an_exclusive_file_never_goes_through_a_shortcut() {
    let dir = folder();
    let target = dir.path().join("elsewhere");
    let path = dir.path().join("01 Song.m4a");
    // A shortcut whose target does not exist: the name is still taken.
    std::os::unix::fs::symlink(&target, &path).unwrap();
    let e = create_exclusive(&path).unwrap_err();
    assert_eq!(e.kind(), io::ErrorKind::AlreadyExists);
    assert!(!target.exists());
}

#[test]
fn a_drive_that_cannot_create_exclusively_says_so() {
    let dir = folder();
    let path = dir.path().join("x");
    fault::refuse_exclusive_create(true);
    let e = create_exclusive(&path).unwrap_err();
    fault::refuse_exclusive_create(false);
    assert_eq!(e.kind(), io::ErrorKind::Unsupported);
    assert!(!path.exists());
}

#[cfg(unix)]
#[test]
fn a_locked_placeholder_cannot_be_locked_again() {
    let dir = folder();
    let path = dir.path().join("x");
    let file = create_exclusive(&path).unwrap();
    assert!(lock_placeholder(&file).unwrap());
    let other = File::open(&path).unwrap();
    assert!(!lock_placeholder(&other).unwrap());
}

#[test]
fn the_identity_of_an_open_file_matches_its_name() {
    let dir = folder();
    let path = dir.path().join("x");
    let file = create_exclusive(&path).unwrap();
    // Windows: the placeholder is opened so that nothing else can open it for
    // its content, which is that system's lock (a lookup of its attributes
    // still works). Elsewhere a second handle opens it freely.
    #[cfg(windows)]
    {
        assert!(File::open(&path).is_err(), "the placeholder was not locked");
        assert_eq!(identity_of(&file).unwrap(), identity_at(&path).unwrap());
    }
    #[cfg(not(windows))]
    {
        let again = File::open(&path).unwrap();
        assert_eq!(identity_of(&file).unwrap(), identity_of(&again).unwrap());
    }
}

#[test]
fn link_kind_tells_files_folders_and_missing_names_apart() {
    let dir = folder();
    let file = dir.path().join("file");
    std::fs::write(&file, b"x").unwrap();
    assert_eq!(link_kind(&file).unwrap(), LinkKind::Plain);
    assert_eq!(link_kind(dir.path()).unwrap(), LinkKind::Plain);
    assert_eq!(
        link_kind(&dir.path().join("none")).unwrap(),
        LinkKind::Missing
    );
}

#[cfg(unix)]
#[test]
fn link_kind_sees_a_symbolic_link_even_when_it_is_broken() {
    let dir = folder();
    let file = dir.path().join("file");
    let good = dir.path().join("good");
    let broken = dir.path().join("broken");
    std::fs::write(&file, b"x").unwrap();
    std::os::unix::fs::symlink(&file, &good).unwrap();
    std::os::unix::fs::symlink(dir.path().join("gone"), &broken).unwrap();
    for link in [good, broken] {
        let kind = link_kind(&link).unwrap();
        assert_eq!(kind, LinkKind::Symlink);
        assert!(kind.is_replaceable_shortcut() && kind.is_shortcut());
    }
    // The target is untouched.
    assert_eq!(std::fs::read(&file).unwrap(), b"x");
}

#[cfg(target_os = "macos")]
#[test]
fn link_kind_sees_a_mac_alias_by_its_finder_flag() {
    let dir = folder();
    let alias = dir.path().join("alias");
    let plain = dir.path().join("plain");
    std::fs::write(&alias, b"bookmark data").unwrap();
    std::fs::write(&plain, b"x").unwrap();
    let mut info = [0u8; 32];
    // Finder flags at offset 8; kIsAlias is 0x8000.
    info[8] = 0x80;
    xattr::set(&alias, "com.apple.FinderInfo", &info).unwrap();
    // Some other Finder flag, not an alias.
    let mut other = [0u8; 32];
    other[9] = 0x20;
    xattr::set(&plain, "com.apple.FinderInfo", &other).unwrap();
    assert_eq!(link_kind(&alias).unwrap(), LinkKind::MacAlias);
    assert_eq!(link_kind(&plain).unwrap(), LinkKind::Plain);
}

#[test]
fn an_ordinary_file_is_not_cloud_only() {
    let dir = folder();
    let file = dir.path().join("file");
    std::fs::write(&file, b"x").unwrap();
    assert!(!is_cloud_only(&file).unwrap());
    assert!(is_cloud_only(&dir.path().join("none")).is_err());
}

#[test]
fn free_space_is_reported() {
    let dir = folder();
    assert!(available_space(dir.path()).unwrap() > 0);
    assert!(available_space(&dir.path().join("none")).is_err());
}

#[cfg(unix)]
#[test]
fn the_home_drive_has_a_trash() {
    let Some(home) = std::env::var_os("HOME") else {
        return;
    };
    let home = std::path::PathBuf::from(home);
    if home.is_dir() {
        assert_eq!(trash_kind(&home), TrashKind::Available);
    }
}

#[test]
fn an_unreadable_place_has_an_unknown_trash() {
    let dir = folder();
    assert_eq!(trash_kind(&dir.path().join("none")), TrashKind::Unknown);
}

#[test]
fn a_local_temporary_folder_is_not_a_network_drive() {
    let dir = folder();
    assert_ne!(is_network(dir.path()), Some(true));
}

#[cfg(windows)]
mod windows_only {
    //! NOT RUN: written for Windows, never executed by this crate's authors.
    use super::*;

    #[test]
    fn a_junction_is_seen_and_not_followed() {
        let dir = folder();
        let target = dir.path().join("target");
        let junction = dir.path().join("junction");
        std::fs::create_dir(&target).unwrap();
        let made = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(&junction)
            .arg(&target)
            .output()
            .unwrap();
        assert!(made.status.success());
        assert_eq!(link_kind(&junction).unwrap(), LinkKind::WindowsJunction);
        assert!(!link_kind(&junction).unwrap().is_replaceable_shortcut());
    }

    #[test]
    fn a_placeholder_cannot_be_opened_by_anyone_else() {
        let dir = folder();
        let path = dir.path().join("x");
        let _held = create_exclusive(&path).unwrap();
        assert!(File::open(&path).is_err());
    }

    #[test]
    fn renaming_without_replacing_keeps_the_existing_file() {
        let dir = folder();
        let (from, to) = (dir.path().join("from.tmp"), dir.path().join("final.m4a"));
        std::fs::write(&from, b"new").unwrap();
        std::fs::write(&to, b"old").unwrap();
        let e = rename_no_replace(&from, &to).unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(std::fs::read(&to).unwrap(), b"old");
    }
}

#[test]
fn a_running_process_is_alive_and_an_ended_one_is_not() {
    assert_eq!(process_alive(std::process::id()), Some(true));
    let mut child = fault::starting_program(|| {
        std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--list"])
            .stdout(std::process::Stdio::null())
            .spawn()
    })
    .unwrap();
    let pid = child.id();
    child.wait().unwrap();
    assert_eq!(process_alive(pid), Some(false));
}

/// The lock on a file keeps a second locker out but leaves the content
/// readable through another handle (on Windows a plain whole-file lock would
/// not: the owner note in a lock file could not be read).
#[test]
fn a_lock_keeps_lockers_apart_but_leaves_the_content_readable() {
    use std::io::{Read, Write};
    let dir = folder();
    let path = dir.path().join("x.lock");
    let mut first = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&path)
        .unwrap();
    assert!(try_lock_file(&first).unwrap());
    first.write_all(b"owner note").unwrap();
    let mut second = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(&path)
        .unwrap();
    assert!(!try_lock_file(&second).unwrap(), "locked twice");
    let mut text = String::new();
    second.read_to_string(&mut text).unwrap();
    assert_eq!(text, "owner note");
    // Released explicitly, the lock can be taken again at once, and
    // releasing a lock that is not held is not an error.
    unlock_file(&first).unwrap();
    assert!(try_lock_file(&second).unwrap(), "not released");
    unlock_file(&second).unwrap();
    unlock_file(&second).unwrap();
}
