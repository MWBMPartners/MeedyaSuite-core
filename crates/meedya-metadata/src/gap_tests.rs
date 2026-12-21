// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.
//
// The remaining gaps of saving an existing file (SAFE-FILE-WRITING G3, G5,
// L5, A14): cloud-only files, room for the copy, drives that can neither count
// names nor lock, settings that only make things stricter, a durable memory of
// warnings and the creation date.

use std::cell::RefCell;
use std::path::{Path, PathBuf};

use crate::fault;
use crate::safe_save::{save, SaveError, StepError, Target};
use crate::save_settings::{SaveSettings, SaveWarning, WarnedStore};

const ORIGINAL: &[u8] = b"the original content";

struct Folder {
    dir: tempfile::TempDir,
    file: PathBuf,
    _no_starts: fault::NoProgramStarts,
}

impl Folder {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("track.m4a");
        std::fs::write(&file, ORIGINAL).unwrap();
        Self {
            dir,
            file,
            _no_starts: fault::no_program_starts(),
        }
    }

    fn untouched(&self) {
        assert_eq!(std::fs::read(&self.file).unwrap(), ORIGINAL);
        assert_eq!(std::fs::read_dir(self.dir.path()).unwrap().count(), 1);
    }

    fn try_save(&self, settings: &SaveSettings<'_>) -> Result<(), SaveError> {
        let target = Target::open(&self.file, settings)?;
        save(
            &target,
            settings,
            |temp: &Path| std::fs::write(temp, b"changed content").map_err(StepError::from),
            |_| Ok(()),
        )
    }
}

fn whole() -> Vec<u8> {
    b"changed content".to_vec()
}

#[test]
fn g04_a_cloud_only_file_is_neither_opened_nor_replaced() {
    let f = Folder::new();
    fault::play_cloud_only(true);
    let result = f.try_save(&SaveSettings::default());
    fault::play_cloud_only(false);
    assert!(
        matches!(result, Err(SaveError::CloudOnly { .. })),
        "{result:?}"
    );
    f.untouched();
    // Reported as a refusal that will not pass by itself.
    assert_eq!(result.unwrap_err().class(), crate::FailureClass::Permanent);
}

#[test]
fn g10_with_the_setting_on_a_cloud_only_file_is_saved_by_the_same_rules() {
    let f = Folder::new();
    fault::play_cloud_only(true);
    let settings = SaveSettings {
        open_cloud_only: true,
        ..Default::default()
    };
    let result = f.try_save(&settings);
    fault::play_cloud_only(false);
    result.unwrap();
    assert_eq!(std::fs::read(&f.file).unwrap(), whole());
    // Every other rule still applies: a read-only file is still refused.
    let g = Folder::new();
    let mut permissions = std::fs::metadata(&g.file).unwrap().permissions();
    permissions.set_readonly(true);
    std::fs::set_permissions(&g.file, permissions).unwrap();
    fault::play_cloud_only(true);
    let result = g.try_save(&settings);
    fault::play_cloud_only(false);
    assert!(
        matches!(result, Err(SaveError::ReadOnly { .. })),
        "{result:?}"
    );
}

#[test]
fn g06_too_little_room_for_the_copy_stops_work_before_it_starts() {
    let f = Folder::new();
    fault::play_free_space(Some(10));
    let result = f.try_save(&SaveSettings::default());
    fault::play_free_space(None);
    let error = result.unwrap_err();
    assert!(matches!(error, SaveError::NotEnoughSpace { .. }), "{error}");
    // The work waits for a later run.
    assert_eq!(error.class(), crate::FailureClass::NoSpace);
    f.untouched();
}

#[test]
fn g06_enough_room_saves() {
    let f = Folder::new();
    fault::play_free_space(Some(u64::MAX));
    let result = f.try_save(&SaveSettings::default());
    fault::play_free_space(None);
    result.unwrap();
}

#[test]
fn l12_a_drive_that_can_neither_count_names_nor_lock_leaves_the_file_unchanged() {
    let f = Folder::new();
    fault::hide_link_counts(true);
    fault::refuse_locks(true);
    let result = f.try_save(&SaveSettings::default());
    fault::hide_link_counts(false);
    fault::refuse_locks(false);
    let error = result.unwrap_err();
    assert!(
        matches!(error, SaveError::CannotCountOrLock { .. }),
        "{error}"
    );
    assert_eq!(error.class(), crate::FailureClass::Permanent);
    f.untouched();
}

#[test]
fn l12_either_one_alone_still_saves_with_a_warning() {
    for (hide, no_locks) in [(true, false), (false, true)] {
        let f = Folder::new();
        fault::hide_link_counts(hide);
        fault::refuse_locks(no_locks);
        let told = RefCell::new(Vec::new());
        let tell = |w: &SaveWarning| told.borrow_mut().push(w.clone());
        let settings = SaveSettings {
            on_warning: Some(&tell),
            ..Default::default()
        };
        let target = Target::open(&f.file, &settings);
        let result = target.and_then(|t| {
            save(
                &t,
                &settings,
                |p: &Path| std::fs::write(p, b"changed content").map_err(StepError::from),
                |_| Ok(()),
            )
        });
        fault::hide_link_counts(false);
        fault::refuse_locks(false);
        result.unwrap();
        assert_eq!(std::fs::read(&f.file).unwrap(), whole());
        assert!(!told.borrow().is_empty());
    }
}

#[test]
fn l13_the_stricter_settings_are_off_by_default_and_are_honoured_when_on() {
    let defaults = SaveSettings::default();
    assert!(!defaults.refuse_unknown_link_count && !defaults.refuse_without_locks);
    // Unknown name count, locks work.
    let f = Folder::new();
    fault::hide_link_counts(true);
    let result = f.try_save(&SaveSettings {
        refuse_unknown_link_count: true,
        ..Default::default()
    });
    fault::hide_link_counts(false);
    assert!(
        matches!(
            result,
            Err(SaveError::StricterSetting {
                setting: "refuse_unknown_link_count",
                ..
            })
        ),
        "{result:?}"
    );
    f.untouched();
    // No locks, one name.
    let g = Folder::new();
    fault::refuse_locks(true);
    let result = g.try_save(&SaveSettings {
        refuse_without_locks: true,
        ..Default::default()
    });
    fault::refuse_locks(false);
    assert!(
        matches!(
            result,
            Err(SaveError::StricterSetting {
                setting: "refuse_without_locks",
                ..
            })
        ),
        "{result:?}"
    );
    g.untouched();
    // With the settings on but a drive that does both, nothing changes.
    let h = Folder::new();
    h.try_save(&SaveSettings {
        refuse_unknown_link_count: true,
        refuse_without_locks: true,
        ..Default::default()
    })
    .unwrap();
}

struct Remember {
    told: RefCell<Vec<String>>,
    already: bool,
}

impl WarnedStore for Remember {
    fn was_warned(&self, _: &str) -> bool {
        self.already
    }
    fn mark_warned(&self, key: &str) {
        self.told.borrow_mut().push(key.into());
    }
}

#[test]
fn a_warning_is_remembered_and_not_told_again_in_a_later_run() {
    for already in [false, true] {
        let f = Folder::new();
        let store = Remember {
            told: RefCell::default(),
            already,
        };
        let told = RefCell::new(0);
        let tell = |_: &SaveWarning| *told.borrow_mut() += 1;
        let settings = SaveSettings {
            on_warning: Some(&tell),
            warned: Some(&store),
            ..Default::default()
        };
        fault::refuse_locks(true);
        let result = f.try_save(&settings);
        fault::refuse_locks(false);
        result.unwrap();
        if already {
            assert_eq!(*told.borrow(), 0, "told again after a restart");
            assert!(store.told.borrow().is_empty());
        } else {
            assert_eq!(*told.borrow(), 1);
            assert!(store.told.borrow()[0].starts_with("not-locked@"));
        }
    }
}

#[cfg(target_os = "macos")]
#[test]
fn a14_the_creation_date_is_kept() {
    use std::os::macos::fs::FileTimesExt;
    let f = Folder::new();
    let past = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000);
    let handle = std::fs::OpenOptions::new()
        .write(true)
        .open(&f.file)
        .unwrap();
    handle
        .set_times(std::fs::FileTimes::new().set_created(past))
        .unwrap();
    drop(handle);
    assert_eq!(std::fs::metadata(&f.file).unwrap().created().unwrap(), past);
    f.try_save(&SaveSettings::default()).unwrap();
    assert_eq!(std::fs::metadata(&f.file).unwrap().created().unwrap(), past);
}

#[cfg(target_os = "macos")]
#[test]
fn g03_a_flagged_file_that_is_no_real_alias_is_left_alone() {
    let f = Folder::new();
    let mut info = [0u8; 32];
    info[8] = 0x80;
    xattr::set(&f.file, "com.apple.FinderInfo", &info).unwrap();
    let result = f.try_save(&SaveSettings::default());
    assert!(
        matches!(result, Err(SaveError::IsAlias { .. })),
        "{result:?}"
    );
    assert_eq!(std::fs::read(&f.file).unwrap(), ORIGINAL);
}

/// SFW-K-05: changing tags never puts anything in a hold folder, even where
/// holding is available (a hold folder exists beside the file).
#[test]
fn k05_a_tag_edit_puts_nothing_in_the_hold_folder() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("track.m4a");
    std::fs::copy(
        concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/silence.m4a"),
        &file,
    )
    .unwrap();
    let hold = dir.path().join("hold");
    std::fs::create_dir(&hold).unwrap();
    let _no_starts = fault::no_program_starts();
    crate::edit_tags_with(&file, &SaveSettings::default(), None, |t| {
        t.set_title("A new title")
    })
    .unwrap();
    assert_eq!(std::fs::read_dir(&hold).unwrap().count(), 0);
    // Only the file and the hold folder are there: no temporary, no backup.
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 2);
    assert_eq!(
        mp4ameta::Tag::read_from_path(&file).unwrap().title(),
        Some("A new title")
    );
}

/// A failed save whose temporary copy cannot be deleted names that copy in
/// the error and does not panic. (Not run as the super-user, who can delete
/// anything.)
#[cfg(unix)]
#[test]
fn a_copy_a_failed_save_cannot_delete_is_named_in_the_error() {
    use std::os::unix::fs::PermissionsExt;
    let f = Folder::new();
    let settings = SaveSettings::default();
    let target = Target::open(&f.file, &settings).unwrap();
    let folder = f.dir.path().to_path_buf();
    let result = save(
        &target,
        &settings,
        |temp: &Path| {
            // The folder becomes read-only, so the copy cannot be deleted.
            std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o555)).unwrap();
            std::fs::write(temp, b"changed content").map_err(StepError::from)?;
            Err(StepError::Other("simulated failure".into()))
        },
        |_| Ok(()),
    );
    std::fs::set_permissions(f.dir.path(), std::fs::Permissions::from_mode(0o755)).unwrap();
    let leftovers: Vec<_> = std::fs::read_dir(f.dir.path())
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p != &f.file && p.extension().is_some_and(|e| e != "lock"))
        .collect();
    let Err(SaveError::CopyNotDeleted { copy, source }) = result else {
        // Only the super-user can delete in a read-only folder.
        assert!(rustix::process::geteuid().is_root(), "{result:?}");
        assert!(leftovers.is_empty(), "{result:?}");
        return;
    };
    assert!(matches!(*source, SaveError::Write { .. }), "{source:?}");
    assert!(copy.exists(), "the named copy is not there");
    assert!(SaveError::CopyNotDeleted {
        copy: copy.clone(),
        source
    }
    .to_string()
    .contains(&copy.display().to_string()));
    assert_eq!(std::fs::read(&f.file).unwrap(), ORIGINAL);
}
