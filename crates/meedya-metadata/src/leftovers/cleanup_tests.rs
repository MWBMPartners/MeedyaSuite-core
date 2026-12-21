// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.
//
// Clean-up of the temporaries of new files and held copies (SFW-X-01 to
// SFW-X-08), the owner record in a lock file, and core issue 133 (names in use
// are told apart by folder).

use super::*;
use crate::fault;
use crate::publish::{
    FileIdentity, HeldRecord, HoldRecord, PublishRecord, WriteJournal, WriteRecord,
};

const MEDIA: &[u8] = include_bytes!("../../tests/fixtures/silence.m4a");
const OTHER: &[u8] = include_bytes!("../../tests/fixtures/fragmented-relative.m4a");
const HOUR: Duration = Duration::from_secs(3600);

struct Dir(tempfile::TempDir);

impl Dir {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("track.m4a"), MEDIA).unwrap();
        Self(dir)
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.path().join(name)
    }

    /// A temporary of `kind` for the file `of`, with its lock file and owner
    /// record, `old` old.
    fn temporary(&self, kind: Kind, of: &str, content: &[u8], old: Duration) -> PathBuf {
        self.temporary_owned(kind, of, content, old, &owner_text("", None))
    }

    fn temporary_owned(
        &self,
        kind: Kind,
        of: &str,
        content: &[u8],
        old: Duration,
        owner: &str,
    ) -> PathBuf {
        let mut scratch = Scratch::new(self.0.path(), kind, OsStr::new(of)).unwrap();
        std::fs::write(scratch.path(), content).unwrap();
        scratch.keep();
        let (data, lock_path) = (scratch.path().to_owned(), scratch.lock_path.clone());
        drop(scratch);
        // What a process that died leaves: the lock file with its owner.
        std::fs::write(&lock_path, owner).unwrap();
        for path in [&data, &lock_path] {
            age(path, old);
        }
        data
    }
}

fn age(path: &Path, old: Duration) {
    let file = OpenOptions::new().write(true).open(path).unwrap();
    file.set_modified(SystemTime::now() - old).unwrap();
}

fn owner_text(machine: &str, pid: Option<u32>) -> String {
    format!(
        "{OWNER_WORD}pid={} machine={machine} created=0\n",
        pid.unwrap_or(1)
    )
}

/// The number of a process that has ended.
fn dead_pid() -> u32 {
    let mut child = fault::starting_program(|| {
        std::process::Command::new("sh")
            .args(["-c", "exit 0"])
            .spawn()
    })
    .unwrap();
    let pid = child.id();
    child.wait().unwrap();
    pid
}

fn kept(report: &LeftoverReport) -> Vec<LeftoverKept> {
    report.kept.iter().map(|(_, why)| why.clone()).collect()
}

fn settings<'a>(journal: Option<&'a dyn WriteJournal>) -> CleanupSettings<'a> {
    CleanupSettings {
        write_journal: journal,
        ..CleanupSettings::default()
    }
}

fn clean(dir: &Dir, settings: &CleanupSettings<'_>) -> LeftoverReport {
    remove_leftovers(&[dir.0.path().to_owned()], settings)
}

fn store() -> crate::publish::MemoryJournal {
    crate::publish::MemoryJournal::default()
}

// ---- SFW-X-01, X-04

#[test]
fn x01_other_files_too_new_and_in_use_temporaries_are_left_alone() {
    let dir = Dir::new();
    std::fs::write(dir.path("notes.txt"), b"mine").unwrap();
    std::fs::write(dir.path(".meedya-save-nothex-abc123.tmp"), b"not ours").unwrap();
    let young = dir.temporary(Kind::New, "track.m4a", &MEDIA[..40], HOUR);
    let live = Scratch::new(dir.0.path(), Kind::New, OsStr::new("track.m4a")).unwrap();
    std::fs::write(live.path(), &MEDIA[..40]).unwrap();
    age(live.path(), 48 * HOUR);
    age(&live.lock_path, 48 * HOUR);
    let journal = store();
    let report = clean(&dir, &settings(Some(&journal)));
    assert!(report.removed.is_empty(), "{report:?}");
    assert!(young.exists() && live.path().exists());
    assert!(dir.path("notes.txt").exists());
    let reasons = kept(&report);
    assert!(reasons.contains(&LeftoverKept::TooNew));
    assert!(reasons.contains(&LeftoverKept::InUse));
}

#[test]
fn x04_an_unfinished_new_file_copy_goes_only_when_over_the_age() {
    let dir = Dir::new();
    let journal = store();
    let half = &MEDIA[..MEDIA.len() / 2];
    let young = dir.temporary(
        Kind::New,
        "track.m4a",
        half,
        DEFAULT_CLEANUP_AGE - Duration::from_secs(60),
    );
    let report = clean(&dir, &settings(Some(&journal)));
    assert_eq!(kept(&report), [LeftoverKept::TooNew]);
    assert!(young.exists());
    age(&young, DEFAULT_CLEANUP_AGE + Duration::from_secs(60));
    age(
        &young.with_extension(LOCK),
        DEFAULT_CLEANUP_AGE + Duration::from_secs(60),
    );
    let report = clean(&dir, &settings(Some(&journal)));
    assert_eq!(report.removed.len(), 2, "{report:?}");
    assert!(!young.exists());
    assert_eq!(std::fs::read(dir.path("track.m4a")).unwrap(), MEDIA);
}

// ---- SFW-X-06 (a network drive is played by the test switch)

#[test]
fn x06_a_network_drive_waits_seven_days_unless_the_owner_ended_here() {
    let dir = Dir::new();
    let journal = store();
    let half = &MEDIA[..MEDIA.len() / 2];
    fault::play_network_drive(Some(true));
    let mut s = settings(Some(&journal));
    s.machine_id = Some("this-machine".into());
    let two_days = 48 * HOUR;

    // No owner record at all: the full time.
    let none = dir.temporary_owned(Kind::New, "track.m4a", half, two_days, "");
    assert_eq!(
        kept(&clean(&dir, &s)),
        [LeftoverKept::WaitingOnNetworkDrive]
    );
    assert!(none.exists());
    std::fs::remove_file(&none).unwrap();
    std::fs::remove_file(none.with_extension(LOCK)).unwrap();

    // The owner was a process of another machine.
    let other = dir.temporary_owned(
        Kind::New,
        "track.m4a",
        half,
        two_days,
        &owner_text("another-machine", Some(dead_pid())),
    );
    assert_eq!(
        kept(&clean(&dir, &s)),
        [LeftoverKept::WaitingOnNetworkDrive]
    );
    std::fs::remove_file(&other).unwrap();
    std::fs::remove_file(other.with_extension(LOCK)).unwrap();

    // The owner is a process of this machine that is still running.
    let running = dir.temporary_owned(
        Kind::New,
        "track.m4a",
        half,
        two_days,
        &owner_text("this-machine", Some(std::process::id())),
    );
    assert_eq!(
        kept(&clean(&dir, &s)),
        [LeftoverKept::WaitingOnNetworkDrive]
    );
    std::fs::remove_file(&running).unwrap();
    std::fs::remove_file(running.with_extension(LOCK)).unwrap();

    // The owner is a process of this machine that has ended: the ordinary age.
    let ended = dir.temporary_owned(
        Kind::New,
        "track.m4a",
        half,
        two_days,
        &owner_text("this-machine", Some(dead_pid())),
    );
    let report = clean(&dir, &s);
    assert_eq!(report.removed.len(), 2, "{report:?}");
    assert!(!ended.exists());

    // Older than seven days: removed whoever the owner was.
    let old = dir.temporary_owned(
        Kind::New,
        "track.m4a",
        half,
        8 * 24 * HOUR,
        &owner_text("another-machine", Some(1)),
    );
    let report = clean(&dir, &s);
    assert_eq!(report.removed.len(), 2, "{report:?}");
    assert!(!old.exists());
    fault::play_network_drive(None);
}

#[test]
fn a_local_drive_follows_the_ordinary_age() {
    let dir = Dir::new();
    let journal = store();
    fault::play_network_drive(Some(false));
    let t = dir.temporary_owned(
        Kind::New,
        "track.m4a",
        &MEDIA[..40],
        2 * DEFAULT_CLEANUP_AGE,
        &owner_text("another-machine", Some(1)),
    );
    let report = clean(&dir, &settings(Some(&journal)));
    assert_eq!(report.removed.len(), 2, "{report:?}");
    assert!(!t.exists());
    fault::play_network_drive(None);
}

#[test]
fn the_older_form_waits_seven_days_on_a_network_drive() {
    let dir = Dir::new();
    fault::play_network_drive(Some(true));
    let t = dir.temporary(Kind::Copy, "track.m4a", &MEDIA[..40], 48 * HOUR);
    let report = remove_leftover_save_files(&[dir.0.path().to_owned()], Duration::ZERO, None);
    assert_eq!(kept(&report), [LeftoverKept::WaitingOnNetworkDrive]);
    assert!(t.exists());
    fault::play_network_drive(None);
    let report = remove_leftover_save_files(&[dir.0.path().to_owned()], Duration::ZERO, None);
    assert_eq!(report.removed.len(), 2);
}

// ---- SFW-X-07

#[test]
fn x07_a_spare_copy_of_a_new_file_goes_only_when_nothing_can_be_lost() {
    let dir = Dir::new();
    let journal = store();
    let old = 2 * DEFAULT_CLEANUP_AGE;
    // The same audio as the intact file: spare.
    let same = dir.temporary(Kind::New, "track.m4a", MEDIA, old);
    let report = clean(&dir, &settings(Some(&journal)));
    assert!(report.removed.contains(&same), "{report:?}");

    // Different data: it may be the only good copy of something.
    let different = dir.temporary(Kind::New, "track.m4a", OTHER, old);
    let report = clean(&dir, &settings(Some(&journal)));
    assert_eq!(kept(&report), [LeftoverKept::MayBeOnlyGoodCopy]);
    assert!(different.exists());
    std::fs::remove_file(&different).unwrap();
    std::fs::remove_file(different.with_extension(LOCK)).unwrap();

    // The file it belongs to is damaged: even half a copy stays.
    std::fs::write(dir.path("track.m4a"), &MEDIA[..MEDIA.len() / 2]).unwrap();
    let half = dir.temporary(Kind::New, "track.m4a", &MEDIA[..MEDIA.len() / 3], old);
    let report = clean(&dir, &settings(Some(&journal)));
    assert_eq!(kept(&report), [LeftoverKept::OriginalNotWhole]);
    assert!(half.exists());
}

#[test]
fn a_new_file_copy_a_record_needs_is_kept() {
    let dir = Dir::new();
    let journal = store();
    let t = dir.temporary(Kind::New, "track.m4a", MEDIA, 2 * DEFAULT_CLEANUP_AGE);
    journal
        .save(&WriteRecord::Publish(PublishRecord {
            id: "p".into(),
            temp: t.clone(),
            final_name: dir.path("track.m4a"),
            identity: FileIdentity { volume: 1, file: 2 },
        }))
        .unwrap();
    let report = clean(&dir, &settings(Some(&journal)));
    assert_eq!(kept(&report), [LeftoverKept::PartOfUnfinishedSave]);
    assert!(t.exists());
}

// ---- SFW-X-08

#[test]
fn x08_a_temporary_holding_a_missing_final_name_is_never_deleted() {
    let dir = Dir::new();
    let journal = store();
    let t = dir.temporary(Kind::New, "gone.m4a", MEDIA, 30 * 24 * HOUR);
    // The final name "gone.m4a" is not in the folder.
    let report = clean(&dir, &settings(Some(&journal)));
    assert_eq!(kept(&report), [LeftoverKept::HoldsMissingName]);
    assert_eq!(report.kept[0].0, t, "its location is reported");
    assert_eq!(std::fs::read(&t).unwrap(), MEDIA);
    // A copy made for saving behaves the same (it was already so).
    let copy = dir.temporary(Kind::Copy, "gone.m4a", MEDIA, 30 * 24 * HOUR);
    let report = clean(&dir, &settings(Some(&journal)));
    assert!(copy.exists());
    assert!(!report.removed.contains(&copy));
}

// ---- SFW-X-03, K8

#[test]
fn x03_a_held_file_and_a_placeholder_are_never_touched() {
    let dir = Dir::new();
    let journal = store();
    // A held file has the app's hold name, not one of ours.
    let held = dir.path("01 Song.m4a.held-2026-12-21-abc");
    std::fs::write(&held, MEDIA).unwrap();
    age(&held, 365 * 24 * HOUR);
    // The empty placeholder of rule L3 stands under a final name.
    let placeholder = dir.path("02 Song.m4a");
    std::fs::write(&placeholder, b"").unwrap();
    age(&placeholder, 365 * 24 * HOUR);
    let report = clean(&dir, &settings(Some(&journal)));
    assert!(
        report.removed.is_empty() && report.kept.is_empty(),
        "{report:?}"
    );
    assert!(held.exists() && placeholder.exists());
}

#[test]
fn a_held_copy_goes_when_old_unrecorded_and_the_app_has_a_store() {
    let dir = Dir::new();
    let old = 2 * DEFAULT_CLEANUP_AGE;
    let t = dir.temporary(Kind::Hold, "elsewhere.m4a", &MEDIA[..100], old);
    // No record store: nothing can be told, so nothing goes.
    let report = clean(&dir, &settings(None));
    assert_eq!(kept(&report), [LeftoverKept::PartOfUnfinishedSave]);
    assert!(t.exists());
    // A recorded unfinished hold by copy in this folder: left to recovery.
    let journal = store();
    journal
        .save(&WriteRecord::Hold(HoldRecord {
            id: "h".into(),
            original: PathBuf::from("/lib/elsewhere.m4a"),
            hold_name: dir.path("elsewhere.m4a.held"),
            method: HoldMethod::Copy,
            new_temp: PathBuf::from("/lib/.new"),
            final_name: PathBuf::from("/lib/elsewhere.m4a"),
        }))
        .unwrap();
    let report = clean(&dir, &settings(Some(&journal)));
    assert_eq!(kept(&report), [LeftoverKept::PartOfUnfinishedSave]);
    assert!(t.exists());
    // Once that hold has finished (a Held record), the copy is only a spare.
    journal.remove("h").unwrap();
    journal
        .save(&WriteRecord::Held(HeldRecord {
            id: "h".into(),
            hold_name: dir.path("elsewhere.m4a.held"),
            original_name: PathBuf::from("/lib/elsewhere.m4a"),
            completed_at: 0,
            new_identity: FileIdentity { volume: 1, file: 2 },
            new_fingerprint: "x".into(),
            drive: 1,
        }))
        .unwrap();
    let report = clean(&dir, &settings(Some(&journal)));
    assert_eq!(report.removed.len(), 2, "{report:?}");
    assert!(!t.exists());
}

#[test]
fn a_record_store_that_cannot_be_read_stops_the_clean_up() {
    let dir = Dir::new();
    let t = dir.temporary(
        Kind::New,
        "track.m4a",
        &MEDIA[..40],
        2 * DEFAULT_CLEANUP_AGE,
    );
    let broken = crate::publish::FailingJournal::reads_fail();
    let report = clean(&dir, &settings(Some(&broken)));
    assert!(report.removed.is_empty());
    assert_eq!(report.unreadable.len(), 1);
    assert!(t.exists());
}

#[test]
fn a_record_of_an_unknown_kind_keeps_every_new_file_temporary() {
    let dir = Dir::new();
    let journal = store();
    journal.save_raw(
        "future",
        r#"{"version":99,"kind":"teleport","id":"future"}"#,
    );
    let t = dir.temporary(
        Kind::New,
        "track.m4a",
        &MEDIA[..40],
        2 * DEFAULT_CLEANUP_AGE,
    );
    let report = clean(&dir, &settings(Some(&journal)));
    assert_eq!(kept(&report), [LeftoverKept::PartOfUnfinishedSave]);
    assert!(t.exists());
}

// ---- core issue 133

#[test]
fn issue_133_a_temporary_of_the_same_name_in_another_folder_is_not_in_use() {
    let busy = Dir::new();
    let other = Dir::new();
    let held = Scratch::new(busy.0.path(), Kind::Copy, OsStr::new("track.m4a")).unwrap();
    std::fs::write(held.path(), &MEDIA[..40]).unwrap();
    // The same names in the other folder.
    let name = held.path().file_name().unwrap().to_owned();
    let lock_name = held.lock_path.file_name().unwrap().to_owned();
    let copy = other.0.path().join(&name);
    std::fs::write(&copy, &MEDIA[..40]).unwrap();
    std::fs::write(other.0.path().join(&lock_name), b"").unwrap();
    assert!(is_live(&held.lock_path));
    assert!(!is_live(&other.0.path().join(&lock_name)));
    let report = remove_leftovers(
        &[other.0.path().to_owned()],
        &CleanupSettings {
            older_than: Duration::ZERO,
            older_than_on_network: Duration::ZERO,
            ..CleanupSettings::default()
        },
    );
    assert!(report.removed.contains(&copy), "{report:?}");
    // The one really in use is still in use.
    let report = remove_leftovers(
        &[busy.0.path().to_owned()],
        &CleanupSettings {
            older_than: Duration::ZERO,
            older_than_on_network: Duration::ZERO,
            ..CleanupSettings::default()
        },
    );
    assert_eq!(kept(&report), [LeftoverKept::InUse]);
    drop(held);
}

// ---- the owner record

#[test]
fn a_lock_file_names_its_owner_and_a_note_keeps_it() {
    set_machine_id("test machine one");
    let dir = Dir::new();
    let mut scratch = Scratch::new(dir.0.path(), Kind::New, OsStr::new("track.m4a")).unwrap();
    let mut file = OpenOptions::new()
        .read(true)
        .open(&scratch.lock_path)
        .unwrap();
    let (owner, note) = read_lock_file(&mut file).unwrap();
    assert_eq!(owner.pid, Some(std::process::id()));
    assert_eq!(owner.machine.as_deref(), Some("testmachineone"));
    assert!(owner.created.is_some_and(|t| t > 1_700_000_000));
    assert!(note.is_empty());
    scratch.mark("a recorded save").unwrap();
    let (owner, note) = read_lock_file(&mut file).unwrap();
    assert_eq!(owner.pid, Some(std::process::id()));
    assert_eq!(note, "a recorded save");
    set_machine_id("");
}

#[test]
fn adopting_a_marked_temporary_makes_this_process_its_owner_and_keeps_the_note() {
    let dir = Dir::new();
    let t = dir.temporary_owned(
        Kind::Link,
        "track.m4a",
        b"x",
        HOUR,
        &format!("{}a note", owner_text("m", Some(1))),
    );
    let mut adopted = Scratch::adopt(&t).unwrap().expect("not in use");
    assert!(adopted.marked);
    let mut file = OpenOptions::new()
        .read(true)
        .open(&adopted.lock_path)
        .unwrap();
    let (owner, note) = read_lock_file(&mut file).unwrap();
    assert_eq!(owner.pid, Some(std::process::id()));
    assert_eq!(note, "a note");
    adopted.discard();
}

#[test]
fn a_lock_file_from_before_the_owner_record_still_reads() {
    // Old lock files held only the note (or nothing).
    let (owner, note) = split_owner("an old note");
    assert_eq!(owner, Owner::default());
    assert_eq!(note, "an old note");
    assert_eq!(split_owner("").1, "");
}
