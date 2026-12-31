// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.
//
// The sidecar on disk (issue #140, plan step 7).

#![cfg(feature = "files")]
#![allow(clippy::result_large_err)]

mod common;

use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use common::*;
use meedya_sidecar::files::{load, preflight, save, FileSettings, FilesError, Preflight, RETRIES};
use meedya_sidecar::{
    EditError, Fingerprint, Generator, Manifest, MediaIdentity, NewEntry, ReadLimits, Reason,
    Stamp, Timestamp,
};

fn stamp() -> Stamp {
    Stamp {
        generator: Generator {
            app: "test".into(),
            version: None,
            build: None,
        },
        written: Timestamp::parse("2030-01-02T03:04:05Z").unwrap(),
    }
}

/// Adds an entry for a media file of its own, told apart by `n`.
fn add(m: &mut Manifest, n: u8) -> Result<(), EditError> {
    let media = MediaIdentity::new(
        format!("Clip{n}.mkv"),
        "matroska",
        u64::from(n) + 1,
        Some(0),
        Fingerprint::ht4m([n; 32]),
    );
    m.add_entry(NewEntry::new(media, stamp(), Vec::new(), Vec::new()))
        .map(|_| ())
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

    fn holding(content: &str) -> Self {
        let f = Self::new();
        std::fs::write(&f.file, content).unwrap();
        f
    }

    fn names(&self) -> usize {
        std::fs::read_dir(self.dir.path()).unwrap().count()
    }

    fn text(&self) -> String {
        std::fs::read_to_string(&self.file).unwrap()
    }
}

fn entries(path: &Path) -> Vec<String> {
    let loaded = load(path, &ReadLimits::default()).unwrap().unwrap();
    let mut names: Vec<String> = loaded
        .manifest
        .entries()
        .filter_map(|e| e.file_name().map(str::to_owned))
        .collect();
    names.sort();
    names
}

fn one() -> String {
    manifest(&[entry(1, MEDIA, "")], "")
}

fn newer() -> String {
    one().replace(r#""schemaVersion":"1.0""#, r#""schemaVersion":"2.0""#)
}

/// A save that must not get as far as writing.
fn refused_save(path: &Path) -> FilesError {
    save(path, &stamp(), &FileSettings::default(), |m| add(m, 9)).unwrap_err()
}

#[test]
fn a_file_is_made_then_changed_and_nothing_else_is_left() {
    let f = Folder::new();
    assert!(load(&f.file, &ReadLimits::default()).unwrap().is_none());
    for n in [1, 2] {
        save(&f.file, &stamp(), &FileSettings::default(), |m| add(m, n)).unwrap();
    }
    assert_eq!(entries(&f.file), ["Clip1.mkv", "Clip2.mkv"]);
    assert_eq!(f.names(), 1);
}

#[test]
fn assets_of_the_old_file_are_carried_over() {
    let more = format!(
        r#","pictures":[{{"role":"cover-front","asset":"{}"}}]"#,
        key(PNG)
    );
    let text = manifest(
        &[entry(1, MEDIA, &more)],
        &format!(r#","assets":{{{}}}"#, asset("image/png", PNG)),
    );
    let f = Folder::holding(&text);
    save(&f.file, &stamp(), &FileSettings::default(), |m| add(m, 2)).unwrap();
    let mut loaded = load(&f.file, &ReadLimits::default()).unwrap().unwrap();
    let found = loaded.manifest.read_asset(&key(PNG), &mut loaded.file);
    assert_eq!(found.unwrap().bytes, PNG);
}

#[test]
fn a_change_made_between_the_read_and_the_swap_is_kept() {
    let f = Folder::holding(&one());
    let mut calls = 0;
    save(&f.file, &stamp(), &FileSettings::default(), |m| {
        calls += 1;
        if calls == 1 {
            save(&f.file, &stamp(), &FileSettings::default(), |m| add(m, 2)).unwrap();
        }
        add(m, 3)
    })
    .unwrap();
    assert_eq!(calls, 2);
    assert_eq!(entries(&f.file), ["Clip.mkv", "Clip2.mkv", "Clip3.mkv"]);
    assert_eq!(f.names(), 1);
}

#[test]
fn a_file_that_keeps_changing_is_given_up_and_left() {
    let f = Folder::holding(&one());
    let mut calls = 0;
    let error = save(&f.file, &stamp(), &FileSettings::default(), |m| {
        calls += 1;
        // Another program: valid, different, the same length every time.
        std::fs::write(
            &f.file,
            one().replace("Clip.mkv", &format!("Cli{calls}.mkv")),
        )
        .unwrap();
        add(m, 3)
    })
    .unwrap_err();
    assert_eq!(calls, RETRIES + 1);
    assert!(matches!(error, FilesError::KeptChanging { attempts: 4 }));
    assert_eq!(entries(&f.file), ["Cli4.mkv"]);
    assert_eq!(f.names(), 1);
}

#[test]
fn a_file_replaced_by_a_newer_one_is_not_written() {
    let f = Folder::holding(&one());
    let mut calls = 0;
    let error = save(&f.file, &stamp(), &FileSettings::default(), |m| {
        calls += 1;
        std::fs::write(&f.file, newer()).unwrap();
        add(m, 3)
    })
    .unwrap_err();
    assert_eq!(calls, 1);
    assert!(matches!(error, FilesError::ReadOnly(Reason::NewerMajor)));
    assert_eq!(f.text(), newer());
    assert_eq!(f.names(), 1);
}

#[test]
fn a_newer_or_damaged_file_is_never_written() {
    for (text, code) in [
        (newer(), "newer-major"),
        (
            one().replace(r#""entries""#, r#""mustUnderstand":["x"],"entries""#),
            "must-understand",
        ),
        ("{".to_owned(), "bad-json"),
    ] {
        let f = Folder::holding(&text);
        assert_eq!(refused_save(&f.file).code(), code);
        let settings = FileSettings::default();
        assert_eq!(preflight(&f.file, 100, &settings).unwrap_err().code(), code);
        assert_eq!(f.text(), text);
        assert_eq!(f.names(), 1);
    }
}

#[test]
fn a_refused_change_writes_nothing() {
    let f = Folder::holding(&one());
    let error = save(&f.file, &stamp(), &FileSettings::default(), |_| {
        Err::<(), _>(EditError::NoSuchEntry)
    })
    .unwrap_err();
    assert!(matches!(error, FilesError::Edit(EditError::NoSuchEntry)));
    assert_eq!(f.text(), one());
    // A new file with no entry cannot be produced.
    let empty = Folder::new();
    let error = save(&empty.file, &stamp(), &FileSettings::default(), |_| Ok(())).unwrap_err();
    assert_eq!(error.code(), "not-produced");
    assert_eq!(empty.names(), 0);
}

#[test]
fn a_protected_file_is_not_written() {
    let f = Folder::holding(&one());
    let mut permissions = std::fs::metadata(&f.file).unwrap().permissions();
    permissions.set_readonly(true);
    std::fs::set_permissions(&f.file, permissions).unwrap();
    assert_eq!(refused_save(&f.file).code(), "read-only");
    let settings = FileSettings::default();
    assert_eq!(
        preflight(&f.file, 100, &settings).unwrap_err().code(),
        "read-only"
    );
    assert_eq!(f.text(), one());
    assert_eq!(f.names(), 1);
}

#[cfg(unix)]
#[test]
fn a_protected_folder_is_refused() {
    use std::os::unix::fs::PermissionsExt;
    let f = Folder::new();
    let set = |mode| {
        std::fs::set_permissions(f.dir.path(), std::fs::Permissions::from_mode(mode)).unwrap()
    };
    set(0o500);
    // An administrator may write anyway.
    if std::fs::write(f.dir.path().join("probe"), b"").is_ok() {
        set(0o700);
        println!("NOT RUN: this user can write to a protected folder");
        return;
    }
    let settings = FileSettings::default();
    let checked = preflight(&f.file, 100, &settings).map_err(|e| e.code());
    let saved = refused_save(&f.file).code();
    set(0o700);
    assert_eq!(checked, Err("read-only"));
    assert_eq!(saved, "read-only");
    assert_eq!(f.names(), 0);
}

#[cfg(unix)]
#[test]
fn what_is_not_an_ordinary_file_is_named_so_and_left() {
    let target = Folder::holding(&one());
    let link = Folder::new();
    std::os::unix::fs::symlink(&target.file, &link.file).unwrap();
    let folder = Folder::new();
    std::fs::create_dir(&folder.file).unwrap();
    let pipe = Folder::new();
    let made = Command::new("mkfifo").arg(&pipe.file).status();
    assert!(made.unwrap().success());
    for f in [&link, &folder, &pipe] {
        let limits = ReadLimits::default();
        let settings = FileSettings::default();
        for error in [
            load(&f.file, &limits).unwrap_err(),
            preflight(&f.file, 100, &settings).unwrap_err(),
            refused_save(&f.file),
        ] {
            assert_eq!(error.reason(), Some(Reason::NotRegularFile));
        }
        assert_eq!(f.names(), 1);
    }
    assert_eq!(target.text(), one());
}

#[test]
fn a_file_with_two_names_is_read_but_not_written() {
    let f = Folder::holding(&one());
    std::fs::hard_link(&f.file, f.dir.path().join("Other.meedyameta")).unwrap();
    assert!(load(&f.file, &ReadLimits::default()).unwrap().is_some());
    assert_eq!(refused_save(&f.file).code(), "hard-linked");
    assert_eq!(f.text(), one());
}

#[test]
fn the_check_beforehand_leaves_nothing_behind() {
    let settings = FileSettings::default();
    let empty = Folder::new();
    assert_eq!(
        preflight(&empty.file, 100, &settings).unwrap(),
        Preflight::New
    );
    assert_eq!(empty.names(), 0);
    let held = Folder::holding(&one());
    assert_eq!(
        preflight(&held.file, 100, &settings).unwrap(),
        Preflight::Update
    );
    assert_eq!(held.names(), 1);
    assert_eq!(held.text(), one());
    assert_eq!(
        preflight(&held.file, u64::MAX, &settings)
            .unwrap_err()
            .code(),
        "not-produced"
    );
    // The same text in memory, so that the comparison above means something.
    assert!(Manifest::read(Cursor::new(one().into_bytes()), &ReadLimits::default()).is_ok());
}

const PATH: &str = "MEEDYA_SIDECAR_TEST_PATH";
const WHO: &str = "MEEDYA_SIDECAR_TEST_WHO";

/// What each of the two processes does; nothing in an ordinary run. Both read
/// the same file before either writes.
#[test]
fn one_of_two_writers() {
    let (Ok(path), Ok(who)) = (std::env::var(PATH), std::env::var(WHO)) else {
        return;
    };
    let path = PathBuf::from(path);
    let who: u8 = who.parse().unwrap();
    let ready = |n: u8| path.with_file_name(format!("ready{n}"));
    let mut first = true;
    save(&path, &stamp(), &FileSettings::default(), |m| {
        if std::mem::take(&mut first) {
            std::fs::write(ready(who), b"").unwrap();
            let start = Instant::now();
            while !(ready(2).exists() && ready(3).exists()) {
                assert!(start.elapsed() < Duration::from_secs(60), "no partner");
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        add(m, who)
    })
    .unwrap();
}

#[test]
fn two_processes_each_keep_their_own_entry() {
    for start in [None, Some(one())] {
        let f = start.as_deref().map_or_else(Folder::new, Folder::holding);
        let children: Vec<_> = ["2", "3"]
            .iter()
            .map(|who| {
                Command::new(std::env::current_exe().unwrap())
                    .args(["--exact", "one_of_two_writers"])
                    .env(PATH, &f.file)
                    .env(WHO, who)
                    .stdout(std::process::Stdio::null())
                    .spawn()
                    .unwrap()
            })
            .collect();
        for mut child in children {
            assert!(child.wait().unwrap().success());
        }
        let mut expected = vec!["Clip2.mkv", "Clip3.mkv"];
        if start.is_some() {
            expected.insert(0, "Clip.mkv");
        }
        assert_eq!(entries(&f.file), expected);
        // The sidecar and the two signals.
        assert_eq!(f.names(), 3);
    }
}

/// A file holding one entry with a picture.
fn with_picture() -> String {
    let more = format!(
        r#","pictures":[{{"role":"cover-front","asset":"{}"}}]"#,
        key(PNG)
    );
    manifest(
        &[entry(1, MEDIA, &more)],
        &format!(r#","assets":{{{}}}"#, asset("image/png", PNG)),
    )
}

#[test]
fn bytes_are_never_copied_from_a_file_that_has_been_put_aside_and_changed() {
    let f = Folder::holding(&with_picture());
    let aside = f.dir.path().join("aside");
    let mut calls = 0;
    save(&f.file, &stamp(), &FileSettings::default(), |m| {
        calls += 1;
        if calls == 1 {
            // Another program: the name gets an identical copy, and the file
            // that was read is then changed, keeping its length.
            std::fs::rename(&f.file, &aside).unwrap();
            std::fs::copy(&aside, &f.file).unwrap();
            let text = std::fs::read_to_string(&aside).unwrap();
            let data = text.find(r#""data":""#).unwrap() + 8;
            let mut bytes = text.into_bytes();
            bytes[data] = if bytes[data] == b'A' { b'B' } else { b'A' };
            std::fs::write(&aside, bytes).unwrap();
        }
        add(m, 2)
    })
    .unwrap();
    assert_eq!(calls, 2);
    let mut loaded = load(&f.file, &ReadLimits::default()).unwrap().unwrap();
    let found = loaded.manifest.read_asset(&key(PNG), &mut loaded.file);
    assert_eq!(found.unwrap().bytes, PNG);
}

#[test]
fn an_empty_file_is_waited_for() {
    let f = Folder::holding("");
    let path = f.file.clone();
    let writer = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(300));
        let whole = path.with_file_name("whole");
        std::fs::write(&whole, one()).unwrap();
        std::fs::rename(whole, path).unwrap();
    });
    save(&f.file, &stamp(), &FileSettings::default(), |m| add(m, 2)).unwrap();
    writer.join().unwrap();
    assert_eq!(entries(&f.file), ["Clip.mkv", "Clip2.mkv"]);
}

#[test]
fn a_file_that_stays_empty_is_named_so_and_never_written() {
    let f = Folder::holding("");
    let settings = FileSettings::default();
    for error in [
        load(&f.file, &ReadLimits::default()).unwrap_err(),
        preflight(&f.file, 100, &settings).unwrap_err(),
        refused_save(&f.file),
    ] {
        assert_eq!(error.code(), "empty-file");
    }
    assert_eq!(f.text(), "");
    assert_eq!(f.names(), 1);
}

#[test]
fn an_edit_that_puts_another_manifest_in_place_is_refused() {
    let f = Folder::holding(&one());
    let earlier = load(&f.file, &ReadLimits::default())
        .unwrap()
        .unwrap()
        .manifest;
    for mut other in [
        Some(earlier),
        Some(Manifest::new(stamp().generator, stamp().written)),
    ] {
        let error = save(&f.file, &stamp(), &FileSettings::default(), |m| {
            *m = other.take().unwrap();
            add(m, 2)
        })
        .unwrap_err();
        assert!(matches!(error, FilesError::Replaced), "{error}");
        assert_eq!(f.text(), one());
    }
    assert_eq!(f.names(), 1);
}

#[test]
fn nothing_larger_than_the_read_limit_is_written_or_passed() {
    let f = Folder::holding(&one());
    let max = one().len() as u64 + 10;
    let settings = FileSettings {
        read: ReadLimits::default().with_max_file_bytes(max),
        ..FileSettings::default()
    };
    let error = save(&f.file, &stamp(), &settings, |m| add(m, 2)).unwrap_err();
    assert_eq!(error.code(), "not-produced", "{error}");
    let error = preflight(&f.file, max + 1, &settings).unwrap_err();
    assert_eq!(error.code(), "not-produced", "{error}");
    assert!(preflight(&f.file, max, &settings).is_ok());
    assert_eq!(f.text(), one());
    assert_eq!(f.names(), 1);
}

#[test]
fn a_missing_folder_is_refused_the_same_way_by_both() {
    let f = Folder::new();
    let path = f.file.with_file_name("gone").join("a.meedyameta");
    let checked = preflight(&path, 100, &FileSettings::default()).unwrap_err();
    assert_eq!(checked.code(), "io");
    assert_eq!(refused_save(&path).code(), "io");
    assert_eq!(f.names(), 0);
}

#[test]
fn a_path_that_does_not_end_meedyameta_is_refused() {
    let f = Folder::new();
    let path = f.file.with_file_name("Concert.mkv");
    std::fs::write(&path, "media").unwrap();
    let settings = FileSettings::default();
    for error in [
        load(&path, &ReadLimits::default()).unwrap_err(),
        preflight(&path, 100, &settings).unwrap_err(),
        refused_save(&path),
    ] {
        assert_eq!(error.code(), "not-sidecar-name");
    }
    assert_eq!(std::fs::read(&path).unwrap(), b"media");
}

#[cfg(unix)]
#[test]
fn a_file_in_a_protected_folder_is_refused_the_same_way_by_both() {
    use std::os::unix::fs::PermissionsExt;
    let f = Folder::holding(&one());
    let set = |mode| {
        std::fs::set_permissions(f.dir.path(), std::fs::Permissions::from_mode(mode)).unwrap()
    };
    set(0o500);
    if std::fs::write(f.dir.path().join("probe"), b"").is_ok() {
        set(0o700);
        println!("NOT RUN: this user can write to a protected folder");
        return;
    }
    let checked = preflight(&f.file, 100, &FileSettings::default()).map_err(|e| e.code());
    let saved = refused_save(&f.file).code();
    set(0o700);
    assert_eq!(checked, Err("read-only"));
    assert_eq!(saved, "read-only");
    assert_eq!(f.text(), one());
}

// ------------------------------------- a place for a layout record (D-067)

#[cfg(feature = "presentation")]
mod record_places {
    use super::*;
    use meedya_composition::output_plan::{RecordPlace, RecordProblem};
    use meedya_sidecar::files::{record_place, RecordEntry};

    fn media() -> MediaIdentity {
        let print = Fingerprint {
            algorithm: "sha256-ht4m".into(),
            value: "a".repeat(64),
        };
        MediaIdentity::new("Clip.mkv", "matroska", 1, Some(0), print)
    }

    fn place(path: &Path, entry: RecordEntry<'_>) -> RecordPlace {
        record_place(path, entry, 100, &FileSettings::default())
    }

    fn matched(path: &Path) -> RecordPlace {
        place(path, RecordEntry::Matched(&media()))
    }

    fn no(problem: RecordProblem) -> RecordPlace {
        RecordPlace::Unavailable(problem)
    }

    #[test]
    fn a_matched_entry_or_one_the_app_will_supply_is_ready() {
        let f = Folder::holding(&manifest(&[entry(1, MEDIA, "")], ""));
        let before = f.text();
        assert_eq!(matched(&f.file), RecordPlace::Ready);
        assert_eq!(
            place(&f.file, RecordEntry::SuppliedByApp),
            RecordPlace::Ready
        );
        assert_eq!((f.text(), f.names()), (before, 1), "nothing is changed");
        let new = Folder::new();
        assert_eq!(
            place(&new.file, RecordEntry::SuppliedByApp),
            RecordPlace::Ready
        );
        assert_eq!(new.names(), 0);
    }

    #[test]
    fn what_stands_in_the_way_is_named() {
        let empty = Folder::new();
        assert_eq!(matched(&empty.file), no(RecordProblem::NoEntry));
        let other_media = MEDIA.replace("\"sizeBytes\":1", "\"sizeBytes\":2");
        let other = Folder::holding(&manifest(&[entry(1, &other_media, "")], ""));
        assert_eq!(matched(&other.file), no(RecordProblem::NoEntry));
        let two = Folder::holding(&manifest(&[entry(1, MEDIA, ""), entry(2, MEDIA, "")], ""));
        assert_eq!(matched(&two.file), no(RecordProblem::EntriesConflict));
        let damaged = Folder::holding("{not json");
        assert_eq!(matched(&damaged.file), no(RecordProblem::Unreadable));
        let newer = Folder::holding(&manifest(&[entry(1, MEDIA, "")], "").replacen(
            r#""schemaVersion":"1.0""#,
            r#""schemaVersion":"2.0""#,
            1,
        ));
        assert!(newer.text().contains("2.0"), "{}", newer.text());
        assert_eq!(matched(&newer.file), no(RecordProblem::ReadOnlyManifest));
        let held = r#","extensions":{"com.meedyasuite.presentation":{"version":2}}"#;
        let record = Folder::holding(&manifest(&[entry(1, MEDIA, held)], ""));
        assert_eq!(matched(&record.file), no(RecordProblem::NewerRecord));
        let gone = Folder::new();
        let missing = gone.file.parent().unwrap().join("no/Concert.meedyameta");
        assert_eq!(
            place(&missing, RecordEntry::SuppliedByApp),
            no(RecordProblem::NoFolderAccess)
        );
        assert_eq!(
            record_place(
                &other.file,
                RecordEntry::SuppliedByApp,
                u64::MAX,
                &FileSettings::default()
            ),
            no(RecordProblem::OverLimit)
        );
    }

    #[test]
    fn a_new_entry_needs_a_free_place() {
        let entries: Vec<String> = (1..=64).map(|n| entry(n, MEDIA, "")).collect();
        let full = Folder::holding(&manifest(&entries, ""));
        assert_eq!(
            place(&full.file, RecordEntry::SuppliedByApp),
            no(RecordProblem::OverLimit)
        );
        let room = Folder::holding(&manifest(&entries[1..], ""));
        assert_eq!(
            place(&room.file, RecordEntry::SuppliedByApp),
            RecordPlace::Ready
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_folder_that_cannot_be_written_to_is_named() {
        use std::os::unix::fs::PermissionsExt;
        let f = Folder::new();
        let folder = f.file.parent().unwrap().to_path_buf();
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o500)).unwrap();
        let found = place(&f.file, RecordEntry::SuppliedByApp);
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(found, no(RecordProblem::NotWritable));
    }
}
