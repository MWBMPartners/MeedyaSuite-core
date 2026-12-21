// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.
//
// A tag edit through a macOS alias changes the file the alias points to and
// leaves the alias as it is (SFW-G-03). The alias is a real one, made with the
// system's own call. These tests run on macOS only (NOT RUN elsewhere).
#![cfg(target_os = "macos")]

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use meedya_metadata::{
    edit_tags_with, read_tags, write_tags, CommonTag, LinkJournal, LinkRecord, SaveSettings,
};
use objc2_foundation::{NSString, NSURLBookmarkCreationOptions, NSURL};

fn testdata(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("testdata/m4a")
        .join(name)
}

fn url(path: &Path) -> impl std::ops::Deref<Target = NSURL> {
    NSURL::fileURLWithPath(&NSString::from_str(path.to_str().unwrap()))
}

/// Make a real alias file at `alias` that points to `target`.
fn make_alias(target: &Path, alias: &Path) {
    let data = url(target)
        .bookmarkDataWithOptions_includingResourceValuesForKeys_relativeToURL_error(
            NSURLBookmarkCreationOptions::SuitableForBookmarkFile,
            None,
            None,
        )
        .expect("bookmark data");
    NSURL::writeBookmarkData_toURL_options_error(&data, &url(alias), 0)
        .expect("write the alias file");
}

struct Memory(Mutex<Vec<LinkRecord>>);

impl LinkJournal for Memory {
    fn save(&self, record: &LinkRecord) -> io::Result<()> {
        let mut all = self.0.lock().unwrap();
        all.retain(|r| r.id() != record.id());
        all.push(record.clone());
        Ok(())
    }
    fn remove(&self, id: &str) -> io::Result<()> {
        self.0.lock().unwrap().retain(|r| r.id() != id);
        Ok(())
    }
    fn records(&self) -> io::Result<Vec<LinkRecord>> {
        Ok(self.0.lock().unwrap().clone())
    }
}

#[test]
fn a_save_through_an_alias_changes_the_target_and_keeps_the_alias() {
    let dir = tempfile::tempdir().unwrap();
    let real_dir = dir.path().join("real");
    std::fs::create_dir(&real_dir).unwrap();
    let real = real_dir.join("song.m4a");
    std::fs::copy(testdata("plain-tone.m4a"), &real).unwrap();
    let alias = dir.path().join("alias.m4a");
    make_alias(&real, &alias);
    let alias_before = std::fs::read(&alias).unwrap();
    assert!(!std::fs::symlink_metadata(&alias)
        .unwrap()
        .file_type()
        .is_symlink());

    write_tags(&alias, &[(CommonTag::Title, "Through the alias".into())]).unwrap();

    assert!(!std::fs::symlink_metadata(&alias)
        .unwrap()
        .file_type()
        .is_symlink());
    assert_eq!(std::fs::read(&alias).unwrap(), alias_before);
    assert_eq!(
        read_tags(&real).unwrap()[&CommonTag::Title],
        ["Through the alias"]
    );
    let names: Vec<_> = std::fs::read_dir(&real_dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names, ["song.m4a"]);
}

#[test]
fn the_other_names_of_the_target_change_with_it() {
    let dir = tempfile::tempdir().unwrap();
    let real_dir = dir.path().join("real");
    std::fs::create_dir(&real_dir).unwrap();
    let real = real_dir.join("song.m4a");
    std::fs::copy(testdata("plain-tone.m4a"), &real).unwrap();
    let other = real_dir.join("same-file.m4a");
    std::fs::hard_link(&real, &other).unwrap();
    let alias = dir.path().join("alias.m4a");
    make_alias(&real, &alias);

    let journal = Memory(Mutex::new(Vec::new()));
    let settings = SaveSettings {
        link_folders: vec![real_dir.clone()],
        journal: Some(&journal),
        ..SaveSettings::default()
    };
    edit_tags_with(&alias, &settings, None, |t| t.set_title("All names"))
        .unwrap_or_else(|e| panic!("{e:?}"));

    for name in [&real, &other] {
        assert_eq!(read_tags(name).unwrap()[&CommonTag::Title], ["All names"]);
    }
    assert_eq!(
        std::fs::metadata(&real).unwrap().len(),
        std::fs::metadata(&other).unwrap().len()
    );
    assert!(!std::fs::symlink_metadata(&alias)
        .unwrap()
        .file_type()
        .is_symlink());
}

#[test]
fn an_alias_whose_file_is_gone_is_refused_and_left_alone() {
    let dir = tempfile::tempdir().unwrap();
    let real = dir.path().join("song.m4a");
    std::fs::copy(testdata("plain-tone.m4a"), &real).unwrap();
    let alias = dir.path().join("alias.m4a");
    make_alias(&real, &alias);
    std::fs::remove_file(&real).unwrap();
    let before = std::fs::read(&alias).unwrap();

    let result = write_tags(&alias, &[(CommonTag::Title, "x".into())]);
    // Refused in the same way an unreadable file is: nothing is written.
    assert!(result.is_err(), "{result:?}");
    assert_eq!(std::fs::read(&alias).unwrap(), before);
}
