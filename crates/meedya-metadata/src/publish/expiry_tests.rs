// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.
//
// Tests of the end of a hold: SFW-K-04 (period starts at completion, zero
// allowed), K-08 (Trash; a failed move keeps the file and retries), K-11 (no
// Trash: delete only after the new file is confirmed), K-13 (delete now),
// K-15 (put back). The real Trash is never touched: moves are injected.

use std::cell::RefCell;
use std::path::PathBuf;
use std::time::Duration;

use super::expiry::*;
use super::hold::fingerprint;
use super::settings::PublishSettings;
use super::write_journal::{
    new_id, FileIdentity, HeldRecord, HoldRecord, MemoryJournal, WriteJournal, WriteRecord,
};
use crate::fsx::{self, TrashKind};

struct Case {
    _dir: tempfile::TempDir,
    journal: MemoryJournal,
    id: String,
    hold: PathBuf,
    new: PathBuf,
}

fn case(completed_at: i64) -> Case {
    let dir = tempfile::tempdir().unwrap();
    let new = dir.path().join("01 Song.m4a");
    std::fs::write(&new, b"new bytes").unwrap();
    let hold = dir.path().join("held-01 Song.m4a");
    std::fs::write(&hold, b"old bytes").unwrap();
    let id = new_id();
    let (v, f) = fsx::identity_at(&new).unwrap();
    let journal = MemoryJournal::default();
    journal
        .save(&WriteRecord::Held(HeldRecord {
            id: id.clone(),
            hold_name: hold.clone(),
            original_name: new.clone(),
            completed_at,
            new_identity: FileIdentity { volume: v, file: f },
            new_fingerprint: fingerprint(&new).unwrap(),
            drive: v,
        }))
        .unwrap();
    Case {
        _dir: dir,
        journal,
        id,
        hold,
        new,
    }
}

const DAY: u64 = 86_400;
fn yes(_: &HeldRecord) -> Confirmed {
    Confirmed::Yes
}
fn has_record(c: &Case) -> bool {
    !c.journal.records().unwrap().is_empty()
}

#[test]
fn k04_the_period_starts_at_completion_and_zero_is_allowed() {
    let c = case(1_000);
    let kind = |_: &std::path::Path| TrashKind::Available;
    let moved = RefCell::new(Vec::new());
    let mv = |p: &std::path::Path| {
        moved.borrow_mut().push(p.to_path_buf());
        std::fs::remove_file(p)
    };
    let s = ExpirySettings {
        trash_kind: Some(&kind),
        move_to_trash: Some(&mv),
    };
    let r = expire_holds(
        &c.journal,
        1_000 + 30 * 86_400 - 1,
        Duration::from_secs(30 * DAY),
        &yes,
        &s,
    )
    .unwrap();
    assert_eq!(r.not_due, 1);
    assert!(c.hold.exists() && moved.borrow().is_empty());
    let r = expire_holds(
        &c.journal,
        1_000 + 30 * 86_400,
        Duration::from_secs(30 * DAY),
        &yes,
        &s,
    )
    .unwrap();
    assert_eq!(r.trashed, vec![c.hold.clone()]);
    assert!(!has_record(&c));

    let c = case(5);
    let r = expire_holds(&c.journal, 5, Duration::ZERO, &yes, &s).unwrap();
    assert_eq!(r.trashed.len(), 1);
}

#[test]
fn an_incomplete_hold_never_expires() {
    let c = case(0);
    c.journal.remove(&c.id).unwrap();
    c.journal
        .save(&WriteRecord::Hold(HoldRecord {
            id: c.id.clone(),
            original: c.new.clone(),
            hold_name: c.hold.clone(),
            method: super::write_journal::HoldMethod::Copy,
            new_temp: c.new.clone(),
            final_name: c.new.clone(),
        }))
        .unwrap();
    let kind = |_: &std::path::Path| TrashKind::Available;
    let mv = |_: &std::path::Path| -> std::io::Result<()> { panic!("must not move") };
    let s = ExpirySettings {
        trash_kind: Some(&kind),
        move_to_trash: Some(&mv),
    };
    let r = expire_holds(&c.journal, i64::MAX / 2, Duration::ZERO, &yes, &s).unwrap();
    assert_eq!(r.incomplete.len(), 1);
    assert!(c.hold.exists() && has_record(&c));
}

#[test]
fn k08_a_failed_trash_move_keeps_the_file_and_tries_again() {
    let c = case(0);
    let kind = |_: &std::path::Path| TrashKind::Available;
    let fail = |_: &std::path::Path| Err(std::io::Error::other("no"));
    let s = ExpirySettings {
        trash_kind: Some(&kind),
        move_to_trash: Some(&fail),
    };
    let r = expire_holds(&c.journal, 10, Duration::ZERO, &yes, &s).unwrap();
    assert!(matches!(r.kept[0].why, KeepWhy::TrashFailed(_)));
    assert!(c.hold.exists() && has_record(&c));
    // Next time it works.
    let ok = |p: &std::path::Path| std::fs::remove_file(p);
    let s = ExpirySettings {
        trash_kind: Some(&kind),
        move_to_trash: Some(&ok),
    };
    let r = expire_holds(&c.journal, 11, Duration::ZERO, &yes, &s).unwrap();
    assert_eq!(r.trashed.len(), 1);
    assert!(!c.hold.exists() && !has_record(&c));
}

#[test]
fn an_unknown_trash_is_treated_as_a_failed_move() {
    let c = case(0);
    let kind = |_: &std::path::Path| TrashKind::Unknown;
    let s = ExpirySettings {
        trash_kind: Some(&kind),
        move_to_trash: None,
    };
    let r = expire_holds(&c.journal, 10, Duration::ZERO, &yes, &s).unwrap();
    assert_eq!(r.kept[0].why, KeepWhy::TrashUnknown);
    assert!(c.hold.exists());
}

#[test]
fn k11_without_a_trash_it_deletes_only_once_the_new_file_is_confirmed() {
    let kind = |_: &std::path::Path| TrashKind::None;
    let s = ExpirySettings {
        trash_kind: Some(&kind),
        move_to_trash: None,
    };

    // The app cannot confirm: kept.
    let c = case(0);
    let no = |_: &HeldRecord| Confirmed::No {
        why: "check not run".into(),
    };
    let r = expire_holds(&c.journal, 10, Duration::ZERO, &no, &s).unwrap();
    assert!(matches!(r.kept[0].why, KeepWhy::NewFileNotConfirmed(_)));
    assert!(c.hold.exists());

    // Confirmed, but the new file was changed since: kept.
    std::fs::write(&c.new, b"changed").unwrap();
    let r = expire_holds(&c.journal, 10, Duration::ZERO, &yes, &s).unwrap();
    assert_eq!(r.kept.len(), 1);
    assert!(c.hold.exists());

    // Confirmed and unchanged: deleted.
    let c = case(0);
    let r = expire_holds(&c.journal, 10, Duration::ZERO, &yes, &s).unwrap();
    assert_eq!(r.deleted, vec![c.hold.clone()]);
    assert!(!c.hold.exists() && !has_record(&c));
}

#[test]
fn a_hold_already_gone_drops_its_record() {
    let c = case(0);
    std::fs::remove_file(&c.hold).unwrap();
    let r = expire_holds(
        &c.journal,
        10,
        Duration::ZERO,
        &yes,
        &ExpirySettings::default(),
    )
    .unwrap();
    assert_eq!(r.gone.len(), 1);
    assert!(!has_record(&c));
}

#[test]
fn k13_delete_now() {
    let c = case(i64::MAX / 2);
    assert!(delete_held_now(&c.id, &c.journal).unwrap());
    assert!(!c.hold.exists() && !has_record(&c));
    assert!(!delete_held_now(&c.id, &c.journal).unwrap());
}

#[test]
fn k15_put_back_when_the_name_is_taken_uses_a_number_and_overwrites_nothing() {
    let c = case(0);
    let back = put_back(&c.id, &c.journal, &PublishSettings::default()).unwrap();
    assert_ne!(back, c.new);
    assert_eq!(std::fs::read(&back).unwrap(), b"old bytes");
    assert_eq!(std::fs::read(&c.new).unwrap(), b"new bytes");
    assert!(!c.hold.exists() && !has_record(&c));
}

#[test]
fn k15_put_back_at_the_old_name_when_it_is_free() {
    let c = case(0);
    std::fs::remove_file(&c.new).unwrap();
    let back = put_back(&c.id, &c.journal, &PublishSettings::default()).unwrap();
    assert_eq!(back, c.new);
    assert_eq!(std::fs::read(&back).unwrap(), b"old bytes");
    assert!(matches!(
        put_back("nope", &c.journal, &PublishSettings::default()),
        Err(PutBackError::NoSuchHold)
    ));
}

/// No Trash and the new file was edited since: the held original is kept, the
/// report says why and that only the person can settle it, and "delete now"
/// still works.
#[test]
fn k11_an_edited_new_file_keeps_the_hold_and_says_so_until_the_person_decides() {
    let c = case(0);
    std::fs::write(&c.new, b"edited since").unwrap();
    let kind = |_: &std::path::Path| TrashKind::None;
    let s = ExpirySettings {
        trash_kind: Some(&kind),
        move_to_trash: None,
    };
    for _ in 0..2 {
        let r = expire_holds(
            &c.journal,
            10 * DAY as i64,
            Duration::from_secs(DAY),
            &yes,
            &s,
        )
        .unwrap();
        assert_eq!(r.kept.len(), 1);
        assert_eq!(r.kept[0].why, KeepWhy::NewFileChanged);
        assert!(r.kept[0].why.needs_person());
        assert!(c.hold.exists());
    }
    assert!(delete_held_now(&c.id, &c.journal).unwrap());
    assert!(!c.hold.exists());
}

/// Only a definite "not found" means a held file is gone.
#[test]
fn a_hold_name_that_cannot_be_looked_at_is_kept_not_called_gone() {
    let c = case(0);
    // A file used as a folder: looking beneath it is "not a directory", not
    // "not found" on Unix; elsewhere the case cannot be made.
    #[cfg(unix)]
    {
        let blocker = c.hold.with_file_name("blocker");
        std::fs::write(&blocker, b"x").unwrap();
        let journal = MemoryJournal::default();
        journal
            .save(&WriteRecord::Held(HeldRecord {
                id: "x".into(),
                hold_name: blocker.join("under"),
                original_name: c.new.clone(),
                completed_at: 0,
                new_identity: FileIdentity { volume: 0, file: 0 },
                new_fingerprint: String::new(),
                drive: 0,
            }))
            .unwrap();
        let kind = |_: &std::path::Path| TrashKind::None;
        let s = ExpirySettings {
            trash_kind: Some(&kind),
            move_to_trash: None,
        };
        let r = expire_holds(&journal, 10, Duration::ZERO, &yes, &s).unwrap();
        assert!(r.gone.is_empty(), "{r:?}");
        assert!(matches!(r.kept[0].why, KeepWhy::Unreadable(_)));
        assert_eq!(journal.records().unwrap().len(), 1);
    }
    let _ = c;
}
