// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.
//
// Real processes saving the same file at the same moment.

mod common;

use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use common::{values, TestFile};
use meedya_metadata::{edit_tags_with, LinkJournal, LinkRecord, SaveSettings};
use mp4ameta::{Data, FreeformIdent, Tag};

const ROOT: &str = "MEEDYA_TEST_ROOT";
const WRITER: &str = "MEEDYA_TEST_WRITER";
const OWN_STORE: &str = "MEEDYA_TEST_OWN_STORE";
const GROUP: &str = "MeedyaTest";
const WRITERS: usize = 4;
const SAVES: usize = 6;

/// A record store every process shares: one file per record.
struct FolderJournal(PathBuf);

impl LinkJournal for FolderJournal {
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
                match std::fs::read(&path) {
                    Ok(bytes) => records.push(serde_json::from_slice(&bytes)?),
                    // Removed by its owner meanwhile.
                    Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                    Err(e) => return Err(e),
                }
            }
        }
        Ok(records)
    }
}

fn names(root: &Path, count: usize) -> Vec<PathBuf> {
    ["a.m4a", "b/c.m4a", "d/e.m4a"][..count]
        .iter()
        .map(|n| root.join("library").join(n))
        .collect()
}

/// The part each process plays. Does nothing in an ordinary test run.
#[test]
fn writer_process() {
    let (Ok(root), Ok(writer)) = (std::env::var(ROOT), std::env::var(WRITER)) else {
        return;
    };
    let root = PathBuf::from(root);
    let writer: usize = writer.parse().unwrap();
    let count = if root.join("library/d").exists() {
        3
    } else {
        1
    };
    let names = names(&root, count);
    let journal = match std::env::var(OWN_STORE) {
        Ok(_) => {
            let own = root.join("journal").join(writer.to_string());
            std::fs::create_dir_all(&own).unwrap();
            FolderJournal(own)
        }
        Err(_) => FolderJournal(root.join("journal")),
    };
    let settings = SaveSettings {
        link_folders: vec![root.join("library")],
        journal: Some(&journal),
        ..Default::default()
    };
    for save in 0..SAVES {
        let name = &names[(writer + save) % names.len()];
        let mark = format!("{writer}-{save}");
        let result = edit_tags_with(name, &settings, None, |tag: &mut Tag| {
            tag.set_data(
                FreeformIdent::new_borrowed(GROUP, &mark),
                Data::Utf8("saved".into()),
            );
        });
        match result {
            Ok(_) => println!("SAVED {mark}"),
            Err(e) => println!("FAILED {mark}: {e}"),
        }
    }
}

fn race(count: usize, own_stores: bool) {
    let dir = tempfile::tempdir().unwrap();
    let root = std::fs::canonicalize(dir.path()).unwrap();
    for folder in ["library", "journal"] {
        std::fs::create_dir(root.join(folder)).unwrap();
    }
    let names = names(&root, count);
    for name in &names {
        std::fs::create_dir_all(name.parent().unwrap()).unwrap();
    }
    std::fs::write(&names[0], TestFile::new(&[]).bytes()).unwrap();
    for name in &names[1..] {
        std::fs::hard_link(&names[0], name).unwrap();
    }

    let children: Vec<_> = (0..WRITERS)
        .map(|writer| {
            Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "writer_process",
                    "--nocapture",
                    "--test-threads=1",
                ])
                .env(ROOT, &root)
                .env(WRITER, writer.to_string())
                .envs(own_stores.then_some((OWN_STORE, "1")))
                .stdout(Stdio::piped())
                .spawn()
                .unwrap()
        })
        .collect();
    let mut output = String::new();
    for child in children {
        let done = child.wait_with_output().unwrap();
        assert!(done.status.success());
        output.push_str(&String::from_utf8_lossy(&done.stdout));
    }
    assert!(!output.contains("FAILED"), "{output}");
    assert_eq!(output.matches("SAVED").count(), WRITERS * SAVES, "{output}");

    // Every save that said it succeeded is there, under every name.
    for name in &names {
        let tag = Tag::read_from_path(name).unwrap();
        for writer in 0..WRITERS {
            for save in 0..SAVES {
                let mark = format!("{writer}-{save}");
                assert_eq!(values(&tag, GROUP, &mark), ["saved"], "{mark}: {name:?}");
            }
        }
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        for name in &names {
            let m = std::fs::metadata(name).unwrap();
            assert_eq!(m.nlink(), count as u64);
            assert_eq!(m.ino(), std::fs::metadata(&names[0]).unwrap().ino());
        }
    }
    // No record is left in any store.
    for entry in std::fs::read_dir(root.join("journal")).unwrap() {
        let entry = entry.unwrap().path();
        assert!(own_stores && entry.is_dir(), "{entry:?}");
        assert_eq!(std::fs::read_dir(entry).unwrap().count(), 0);
    }
    for name in &names {
        for entry in std::fs::read_dir(name.parent().unwrap()).unwrap() {
            let file = entry.unwrap().file_name();
            assert!(!file.to_string_lossy().starts_with(".meedya-"), "{file:?}");
        }
    }
}

#[test]
fn processes_saving_one_file_lose_nothing() {
    for _ in 0..3 {
        race(1, false);
    }
}

#[test]
fn processes_saving_a_file_through_its_names_never_split_it() {
    for _ in 0..3 {
        race(3, false);
    }
}

/// Apps with a record store each: the locks alone keep them apart, and none is
/// taken for an unfinished save of another.
#[test]
fn processes_with_their_own_stores_never_split_or_refuse() {
    for _ in 0..3 {
        race(3, true);
    }
}
