// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.
//
// Saving files with several names: success, refusals, failures part-way,
// crashes at every step, and the next run.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use mp4ameta::Tag;

use super::{
    discard_interrupted_save, finish_interrupted_save, finish_interrupted_saves,
    force_finish_interrupted_save, Finished, LinkJournal, LinkRecord,
};
use crate::fault::{self, Step};
use crate::leftovers::{is_ours, remove_leftover_save_files, LeftoverKept};
use crate::media_check::MediaMap;
use crate::migration::{edit_tags, edit_tags_with};
use crate::safe_save::{stamp, SaveError};
use crate::save_settings::{FailureClass, PendingRetry, SaveFailure, SaveSettings, SaveWarning};

const SILENCE: &[u8] = include_bytes!("../tests/fixtures/silence.m4a");

/// A record store that keeps the records as an app would: as text.
#[derive(Clone, Default)]
struct Journal(Rc<RefCell<BTreeMap<String, String>>>);

impl LinkJournal for Journal {
    fn save(&self, record: &LinkRecord) -> io::Result<()> {
        let text = serde_json::to_string(record)?;
        self.0.borrow_mut().insert(record.id().into(), text);
        Ok(())
    }
    fn remove(&self, id: &str) -> io::Result<()> {
        self.0.borrow_mut().remove(id);
        Ok(())
    }
    fn records(&self) -> io::Result<Vec<LinkRecord>> {
        self.0
            .borrow()
            .values()
            .map(|text| Ok(serde_json::from_str(text)?))
            .collect()
    }
}

/// An output folder, an extra folder, and one the app never mentions.
struct World {
    _dir: tempfile::TempDir,
    root: PathBuf,
    names: Vec<PathBuf>,
    journal: Journal,
    _no_starts: fault::NoProgramStarts,
}

const NAMES: [&str; 3] = [
    "out/track.m4a",
    "out/sub/Caf\u{e9} \u{66f2}.m4a",
    "extra/Cafe\u{301} TWO.m4a",
];

impl World {
    fn new() -> Self {
        Self::with(&NAMES)
    }

    /// A file known by each of `names`.
    fn with(names: &[&str]) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(dir.path()).unwrap();
        for folder in ["out/sub", "extra", "elsewhere"] {
            std::fs::create_dir_all(root.join(folder)).unwrap();
        }
        let names: Vec<PathBuf> = names.iter().map(|n| root.join(n)).collect();
        std::fs::write(&names[0], SILENCE).unwrap();
        for name in &names[1..] {
            std::fs::hard_link(&names[0], name).unwrap();
        }
        Self {
            _dir: dir,
            root,
            names,
            journal: Journal::default(),
            _no_starts: fault::no_program_starts(),
        }
    }

    fn settings(&self) -> SaveSettings<'_> {
        SaveSettings {
            link_folders: vec![self.root.join("out"), self.root.join("extra")],
            journal: Some(&self.journal),
            ..SaveSettings::default()
        }
    }

    /// One try, with the app's settings.
    fn save(&self) -> Result<(), SaveError> {
        let mut settings = self.settings();
        settings.retries.immediate = 0;
        match edit_tags_with(&self.names[0], &settings, None, change) {
            Ok(_) => Ok(()),
            Err(SaveFailure::RetryLater { error, .. } | SaveFailure::Final { error, .. }) => {
                Err(error)
            }
            Err(other) => panic!("{other}"),
        }
    }

    fn inode(&self, name: usize) -> (u64, u64) {
        stamp(&self.names[name]).unwrap().0.identity
    }

    /// Every name opens a whole file with the original media; which are new.
    fn states(&self) -> Vec<bool> {
        let original = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(original.path(), SILENCE).unwrap();
        let media = MediaMap::read(original.path()).unwrap();
        self.names
            .iter()
            .map(|n| {
                media.check_unchanged(&MediaMap::read(n).unwrap()).unwrap();
                Tag::read_from_path(n).unwrap().comment() == Some("new")
            })
            .collect()
    }

    fn temporaries(&self) -> Vec<PathBuf> {
        let mut found = Vec::new();
        for folder in ["out", "out/sub", "extra", "elsewhere"] {
            for entry in std::fs::read_dir(self.root.join(folder)).unwrap() {
                let entry = entry.unwrap();
                if is_ours(&entry.file_name()) {
                    found.push(entry.path());
                }
            }
        }
        found
    }

    fn clean(&self, journal: bool) -> crate::leftovers::LeftoverReport {
        let folders: Vec<PathBuf> = ["out", "out/sub", "extra"]
            .iter()
            .map(|f| self.root.join(f))
            .collect();
        let journal: Option<&dyn LinkJournal> = journal.then_some(&self.journal as _);
        remove_leftover_save_files(&folders, Duration::ZERO, journal)
    }

    /// One file under every name, all `new` or all old, and nothing left over.
    fn assert_settled(&self, new: bool) {
        assert_eq!(self.states(), vec![new; self.names.len()]);
        for i in 0..self.names.len() {
            assert_eq!(self.inode(i), self.inode(0));
        }
        assert_eq!(stamp(&self.names[0]).unwrap().1, self.names.len() as u64);
        assert_eq!(self.temporaries(), Vec::<PathBuf>::new());
        assert!(self.journal.0.borrow().is_empty());
    }

    /// As [`World::assert_settled`] for the old file, byte for byte.
    fn assert_untouched(&self) {
        self.assert_settled(false);
        assert_eq!(std::fs::read(&self.names[0]).unwrap(), SILENCE);
    }

    fn assert_untouched_but_for(&self, extra: &Path) {
        assert_eq!(std::fs::read(extra).unwrap(), SILENCE);
        std::fs::remove_file(extra).unwrap();
        self.assert_untouched();
    }

    /// The next run of the app: finish what is recorded, then clean up.
    fn next_run(&self) {
        for (record, result) in finish_interrupted_saves(&self.settings()).unwrap() {
            result.unwrap_or_else(|e| panic!("{}: {e}", record.target().display()));
        }
        self.clean(true);
    }
}

fn change(tag: &mut Tag) {
    tag.set_comment("new");
}

fn fail(kind: io::ErrorKind) -> io::Result<()> {
    Err(io::Error::from(kind))
}

// ------------------------------------------------------------
// Success and refusals
// ------------------------------------------------------------

#[test]
fn every_name_gets_the_new_file_and_the_old_one_is_never_written() {
    let w = World::new();
    let old = w.inode(0);
    // An open handle on the old file: it must never change.
    let mut handle = std::fs::File::open(&w.names[2]).unwrap();
    w.save().unwrap();
    w.assert_settled(true);
    assert_ne!(w.inode(0), old);
    let mut bytes = Vec::new();
    io::Read::read_to_end(&mut handle, &mut bytes).unwrap();
    assert_eq!(bytes, SILENCE);
}

#[test]
fn a_file_with_one_name_is_never_written_either() {
    let w = World::with(&["out/track.m4a"]);
    let mut handle = std::fs::File::open(&w.names[0]).unwrap();
    edit_tags(&w.names[0], change).unwrap();
    w.assert_settled(true);
    let mut bytes = Vec::new();
    io::Read::read_to_end(&mut handle, &mut bytes).unwrap();
    assert_eq!(bytes, SILENCE);
}

#[test]
fn a_name_outside_the_folders_searched_stops_everything() {
    let w = World::with(&["out/track.m4a", "extra/b.m4a", "elsewhere/c.m4a"]);
    let error = w.save().unwrap_err();
    match &error {
        SaveError::NamesNotAllFound {
            expected, found, ..
        } => assert_eq!((*expected, found.len()), (3, 2)),
        other => panic!("{other}"),
    }
    assert_eq!(error.class(), FailureClass::NamesNotFound);
    assert!(error.to_string().contains("3 names"), "{error}");
    w.assert_untouched();
}

#[test]
fn no_folders_or_no_record_store_changes_nothing() {
    let w = World::new();
    let error = edit_tags(&w.names[0], change).unwrap_err();
    assert!(
        matches!(error, SaveError::NamesNotAllFound { expected: 3, .. }),
        "{error}"
    );
    let mut settings = w.settings();
    settings.journal = None;
    let error = edit_tags_with(&w.names[0], &settings, None, change).unwrap_err();
    assert!(matches!(
        error,
        SaveFailure::Final {
            error: SaveError::NoRecordStore { names: 3, .. },
            ..
        }
    ));
    w.assert_untouched();
}

#[test]
fn skipped_folders_limits_and_cancelling_change_nothing() {
    let w = World::new();
    let mut skipping = w.settings();
    skipping.skip_folders = vec![w.root.join("out/sub")];
    let mut shallow = w.settings();
    shallow.max_search_depth = 0;
    let mut short = w.settings();
    short.max_search_entries = 1;
    for settings in [skipping, shallow, short] {
        let error = edit_tags_with(&w.names[0], &settings, None, change).unwrap_err();
        assert!(
            matches!(error.error(), Some(SaveError::NamesNotAllFound { .. })),
            "{error}"
        );
        w.assert_untouched();
    }
    // Cancelled before the names are searched for.
    static STOP: AtomicBool = AtomicBool::new(false);
    let mut settings = w.settings();
    settings.cancel = Some(&STOP);
    let result = fault::with(
        |step| {
            if step == Step::Verified {
                STOP.store(true, std::sync::atomic::Ordering::Relaxed);
            }
            Ok(())
        },
        || edit_tags_with(&w.names[0], &settings, None, change),
    )
    .unwrap();
    assert!(matches!(result, Err(SaveFailure::Cancelled { .. })));
    w.assert_untouched();
}

#[test]
fn a_name_in_the_asked_paths_own_folder_counts_without_being_searched() {
    let w = World::with(&["elsewhere/track.m4a", "out/b.m4a"]);
    w.save().unwrap();
    w.assert_settled(true);
}

#[cfg(unix)]
#[test]
fn links_to_folders_are_not_followed_and_folders_are_counted_once() {
    use std::os::unix::fs::symlink;
    let w = World::new();
    symlink(&w.root, w.root.join("out/sub/loop")).unwrap();
    symlink(w.root.join("elsewhere"), w.root.join("out/away")).unwrap();
    symlink(&w.names[0], w.root.join("out/pointer.m4a")).unwrap();
    let mut settings = w.settings();
    // The same folders again, and one inside another.
    settings.link_folders.extend([
        w.root.join("out"),
        w.root.join("out/sub"),
        w.root.join("out/sub/loop/extra"),
    ]);
    edit_tags_with(&w.names[1], &settings, None, change).unwrap();
    w.assert_settled(true);

    // A name reachable only through a link out of the folders is not found.
    let w = World::with(&["out/track.m4a", "elsewhere/b.m4a"]);
    symlink(w.root.join("elsewhere"), w.root.join("out/away")).unwrap();
    assert!(matches!(
        w.save().unwrap_err(),
        SaveError::NamesNotAllFound { .. }
    ));
    w.assert_untouched();
}

#[test]
fn capitals_and_unicode_spellings_count_each_name_once() {
    let w = World::new();
    let shouted = w.root.join("OUT/TRACK.M4A");
    if !shouted.exists() {
        return; // this file system tells capitals apart
    }
    let mut settings = w.settings();
    settings.link_folders.push(w.root.join("Out"));
    settings.link_folders.push(w.root.join("EXTRA"));
    edit_tags_with(&shouted, &settings, None, change).unwrap();
    w.assert_settled(true);
    // The names keep their own spelling.
    for name in &w.names {
        let listed: Vec<_> = std::fs::read_dir(name.parent().unwrap())
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert!(listed
            .iter()
            .any(|n| Some(n.as_os_str()) == name.file_name()));
    }
}

// ------------------------------------------------------------
// Failures part-way
// ------------------------------------------------------------

#[test]
fn a_link_that_cannot_be_made_changes_nothing() {
    for failing in 0..3 {
        let w = World::new();
        let result = fault::with(
            move |step| match step {
                Step::Link(i) if i == failing => fail(io::ErrorKind::Unsupported),
                _ => Ok(()),
            },
            || w.save(),
        )
        .unwrap();
        let error = result.unwrap_err();
        assert!(matches!(error, SaveError::Links { .. }), "{error}");
        assert_eq!(error.class(), FailureClass::Permanent);
        w.assert_untouched();
    }
}

#[cfg(unix)]
#[test]
fn a_folder_that_takes_no_new_names_changes_nothing() {
    use std::os::unix::fs::PermissionsExt;
    let w = World::new();
    let folder = w.root.join("extra");
    std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o500)).unwrap();
    if std::fs::write(folder.join("probe"), b"x").is_ok() {
        return; // running as root
    }
    let result = w.save();
    std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o700)).unwrap();
    let error = result.unwrap_err();
    assert!(matches!(error, SaveError::Links { .. }), "{error}");
    w.assert_untouched();
}

#[test]
fn a_failed_rename_puts_the_old_file_back_on_every_name() {
    for failing in 0..3 {
        let w = World::new();
        let old = w.inode(0);
        let result = fault::with(
            move |step| match step {
                Step::Rename(i) if i == failing => fail(io::ErrorKind::ResourceBusy),
                _ => Ok(()),
            },
            || w.save(),
        )
        .unwrap();
        let error = result.unwrap_err();
        assert_eq!(error.class(), FailureClass::Temporary, "{error}");
        w.assert_untouched();
        assert_eq!(w.inode(0), old);
    }
}

#[test]
fn another_writer_part_way_keeps_its_change() {
    // Written into the old file, through a name not yet replaced.
    let w = World::new();
    let old = w.inode(0);
    // Names are replaced in sorted order.
    let mut sorted = w.names.clone();
    sorted.sort();
    let second = sorted[1].clone();
    let mut theirs = SILENCE.to_vec();
    theirs.extend([0, 0, 0, 8, b'f', b'r', b'e', b'e']);
    let write = theirs.clone();
    let result = fault::with(
        move |step| {
            if step == Step::Rename(1) {
                std::fs::write(&second, &write).unwrap();
            }
            Ok(())
        },
        || w.save(),
    )
    .unwrap();
    assert!(matches!(result, Err(SaveError::Changed { .. })));
    // One file again, under every name, holding their change.
    for name in &w.names {
        assert_eq!(std::fs::read(name).unwrap(), theirs);
    }
    assert_eq!(w.inode(0), old);
    w.assert_settled(false);

    // A name replaced by another program's own file.
    let w = World::new();
    let old = w.inode(0);
    let mut sorted = w.names.clone();
    sorted.sort();
    let second = sorted[1].clone();
    let other = w.root.join("elsewhere/theirs");
    std::fs::write(&other, b"theirs").unwrap();
    let target = second.clone();
    let result = fault::with(
        move |step| {
            if step == Step::Rename(1) {
                std::fs::rename(&other, &target).unwrap();
            }
            Ok(())
        },
        || w.save(),
    )
    .unwrap();
    assert!(matches!(result, Err(SaveError::Changed { .. })));
    assert_eq!(std::fs::read(&second).unwrap(), b"theirs");
    for name in w.names.iter().filter(|n| **n != second) {
        assert_eq!(std::fs::read(name).unwrap(), SILENCE);
        assert_eq!(stamp(name).unwrap().0.identity, old);
    }
    assert!(w.temporaries().is_empty());
    assert!(w.journal.0.borrow().is_empty());
}

/// Fail the last rename and the putting back of the first name.
fn leave_unfinished(w: &World) -> SaveError {
    fault::with(
        |step| match step {
            Step::Rename(2) | Step::Restore(0) => fail(io::ErrorKind::TimedOut),
            _ => Ok(()),
        },
        || w.save(),
    )
    .unwrap()
    .unwrap_err()
}

#[test]
fn a_save_that_cannot_be_undone_is_reported_and_finished_later() {
    let w = World::new();
    let error = leave_unfinished(&w);
    match &error {
        SaveError::Incomplete {
            updated,
            not_updated,
            ..
        } => assert_eq!((updated.len(), not_updated.len()), (2, 1)),
        other => panic!("{other}"),
    }
    assert_eq!(error.class(), FailureClass::Unfinished);
    assert_eq!(w.states().iter().filter(|new| **new).count(), 2);
    assert_eq!(w.journal.0.borrow().len(), 1);
    // Clean-up leaves what the record needs.
    let report = w.clean(true);
    assert!(report
        .kept
        .iter()
        .any(|(_, why)| *why == LeftoverKept::PartOfUnfinishedSave));
    let record = w.journal.records().unwrap().remove(0);
    assert_eq!(
        finish_interrupted_save(&record, &w.settings()).unwrap(),
        Finished::Completed
    );
    w.clean(true);
    w.assert_settled(true);
}

#[test]
fn a_save_in_progress_cannot_be_finished_by_anyone_else() {
    let w = World::new();
    let journal = w.journal.clone();
    let busy = Rc::new(Cell::new(false));
    let seen = busy.clone();
    fault::with(
        move |step| {
            if step == Step::Rename(1) {
                let record = journal.records().unwrap().remove(0);
                let settings = SaveSettings {
                    journal: Some(&journal),
                    lock_wait: Duration::from_millis(50),
                    ..SaveSettings::default()
                };
                let result = finish_interrupted_save(&record, &settings);
                seen.set(matches!(result, Err(SaveError::Busy { .. })));
            }
            Ok(())
        },
        || w.save().unwrap(),
    )
    .unwrap();
    assert!(busy.get());
    w.assert_settled(true);
}

// ------------------------------------------------------------
// Crashes
// ------------------------------------------------------------

/// Crash at the `n`th step of `work`; `failing` steps return an error.
/// `false`: `work` has fewer steps.
fn crash_at(n: usize, failing: Option<Step>, work: impl FnOnce()) -> bool {
    let mut count = 0;
    fault::with(
        move |step| {
            if count == n {
                fault::crash();
            }
            count += 1;
            if Some(step) == failing {
                return fail(io::ErrorKind::TimedOut);
            }
            Ok(())
        },
        work,
    )
    .is_none()
}

#[test]
fn a_crash_at_any_step_is_finished_and_cleaned_by_the_next_run() {
    // While saving, and while undoing a failed rename.
    for failing in [None, Some(Step::Rename(2))] {
        let mut steps = 0;
        let (mut finished_new, mut left_old) = (0, 0);
        loop {
            let w = World::new();
            if !crash_at(steps, failing, || drop(w.save())) {
                break;
            }
            // Every name opens a whole file, old or new, straight away.
            w.states();
            w.next_run();
            let new = w.states()[0];
            w.assert_settled(new);
            if new {
                finished_new += 1;
            } else {
                left_old += 1;
            }
            steps += 1;
        }
        assert!(steps > 12, "{steps}");
        assert!(
            finished_new > 0 && left_old > 0,
            "{finished_new} {left_old}"
        );
    }
}

#[test]
fn a_crash_while_finishing_is_finished_by_the_run_after() {
    let mut steps = 0;
    loop {
        let w = World::new();
        assert!(crash_at(8, None, || drop(w.save())));
        let crashed = crash_at(steps, None, || w.next_run());
        w.states();
        w.next_run();
        let new = w.states()[0];
        w.assert_settled(new);
        if !crashed {
            break;
        }
        steps += 1;
    }
    assert!(steps > 3, "{steps}");
}

#[test]
fn a_crash_with_one_name_leaves_it_whole() {
    let mut steps = 0;
    loop {
        let w = World::with(&["out/track.m4a"]);
        if !crash_at(steps, None, || drop(w.save())) {
            break;
        }
        w.states();
        w.next_run();
        let new = w.states()[0];
        w.assert_settled(new);
        steps += 1;
    }
    assert_eq!(steps, 8);
}

#[test]
fn cleaning_first_without_the_record_never_loses_a_file() {
    for n in 0..20 {
        let w = World::new();
        if !crash_at(n, None, || drop(w.save())) {
            break;
        }
        let before = w.states();
        w.clean(false);
        assert_eq!(w.states(), before, "step {n}");
        // The record can still be used, or says why not.
        for (_, result) in finish_interrupted_saves(&w.settings()).unwrap() {
            if let Err(e) = result {
                assert!(matches!(e, SaveError::RecordMismatch { .. }), "{e}");
            }
        }
        w.states();
    }
}

/// A save stopped by a crash with one name replaced.
fn half_done() -> (World, Vec<PathBuf>) {
    let w = World::new();
    assert!(fault::with(
        |step| {
            if step == Step::Rename(1) {
                fault::crash();
            }
            Ok(())
        },
        || drop(w.save()),
    )
    .is_none());
    let mut old: Vec<PathBuf> = w.names.clone();
    old.sort();
    old.remove(0);
    (w, old)
}

/// A name's content and identity, if it exists.
type Seen = Option<(Vec<u8>, (u64, u64))>;

fn snapshot(w: &World) -> Vec<Seen> {
    w.names
        .iter()
        .map(|n| Some((std::fs::read(n).ok()?, stamp(n).ok()?.0.identity)))
        .collect()
}

fn assert_mismatch(w: &World) {
    let before = snapshot(w);
    let results = finish_interrupted_saves(&w.settings()).unwrap();
    assert_eq!(results.len(), 1);
    let error = results[0].1.as_ref().unwrap_err();
    assert!(matches!(error, SaveError::RecordMismatch { .. }), "{error}");
    assert_eq!(error.class(), FailureClass::Permanent);
    assert_eq!(snapshot(w), before);
    assert_eq!(w.journal.0.borrow().len(), 1);
}

#[test]
fn a_record_that_no_longer_matches_changes_nothing() {
    // The old file was changed.
    let (w, old) = half_done();
    std::fs::write(&old[0], b"edited since").unwrap();
    assert_mismatch(&w);
    // A name now holds something else.
    let (w, old) = half_done();
    std::fs::remove_file(&old[0]).unwrap();
    std::fs::write(&old[0], SILENCE).unwrap();
    assert_mismatch(&w);
    // A name is gone.
    let (w, old) = half_done();
    std::fs::remove_file(&old[0]).unwrap();
    assert_mismatch(&w);
    // The old file gained a name.
    let (w, old) = half_done();
    std::fs::hard_link(&old[0], w.root.join("elsewhere/new-name.m4a")).unwrap();
    assert_mismatch(&w);
    // A record naming something that is not a temporary of ours.
    let (w, _) = half_done();
    let victim = w.root.join("elsewhere/victim");
    std::fs::write(&victim, b"keep me").unwrap();
    let mut record = w.journal.records().unwrap().remove(0);
    record.names[0].new = victim.clone();
    w.journal.save(&record).unwrap();
    assert_mismatch(&w);
    assert_eq!(std::fs::read(victim).unwrap(), b"keep me");
}

#[test]
fn without_its_record_an_unfinished_save_is_reported_and_left() {
    let (w, _) = half_done();
    w.journal.0.borrow_mut().clear();
    let before = snapshot(&w);
    assert!(finish_interrupted_saves(&w.settings()).unwrap().is_empty());
    let report = w.clean(true);
    assert!(report
        .kept
        .iter()
        .any(|(_, why)| *why == LeftoverKept::PartOfUnfinishedSave));
    assert_eq!(snapshot(&w), before);
}

// ------------------------------------------------------------
// Retries
// ------------------------------------------------------------

/// Run a save whose first rename fails with `kind` the first `times` times.
/// Returns the result and the number of tries.
fn failing_save(
    w: &World,
    kind: io::ErrorKind,
    times: u32,
    previous: Option<&PendingRetry>,
    settings: &SaveSettings<'_>,
) -> (Result<(), SaveFailure>, u32) {
    let tries = Rc::new(Cell::new(0));
    let count = tries.clone();
    let result = fault::with(
        move |step| match step {
            Step::Rename(0) => {
                count.set(count.get() + 1);
                if count.get() <= times {
                    fail(kind)
                } else {
                    Ok(())
                }
            }
            _ => Ok(()),
        },
        || edit_tags_with(&w.names[0], settings, previous, change).map(|_| ()),
    )
    .unwrap();
    (result, tries.get())
}

#[test]
fn a_temporary_failure_is_tried_again_at_once_then_in_later_runs() {
    for names in [&NAMES[..], &NAMES[..1]] {
        let w = World::with(names);
        let busy = io::ErrorKind::ResourceBusy;
        let (result, tries) = failing_save(&w, busy, 2, None, &w.settings());
        assert!(result.is_ok());
        assert_eq!(tries, 3);
        w.assert_settled(true);

        let w = World::with(names);
        let mut previous = None;
        for left in [3, 2, 1] {
            let (result, tries) = failing_save(&w, busy, 99, previous.as_ref(), &w.settings());
            assert_eq!(tries, 3);
            match result.unwrap_err() {
                SaveFailure::RetryLater { pending, .. } => {
                    assert_eq!(pending.runs_left, left);
                    assert_eq!(pending.class, FailureClass::Temporary);
                    // The app stores it between runs.
                    let text = serde_json::to_string(&pending).unwrap();
                    previous = Some(serde_json::from_str(&text).unwrap());
                }
                other => panic!("{other}"),
            }
            w.assert_untouched();
        }
        let (result, _) = failing_save(&w, busy, 99, previous.as_ref(), &w.settings());
        assert!(matches!(
            result,
            Err(SaveFailure::Final { attempts: 3, .. })
        ));
        w.assert_untouched();
    }
}

#[test]
fn the_limits_are_the_apps() {
    let w = World::new();
    let mut settings = w.settings();
    settings.retries.immediate = 4;
    settings.retries.later_runs = 0;
    let (result, tries) = failing_save(&w, io::ErrorKind::TimedOut, 99, None, &settings);
    assert_eq!(tries, 5);
    assert!(matches!(result, Err(SaveFailure::Final { .. })));
}

#[test]
fn other_failures_are_not_tried_again_at_once() {
    use io::ErrorKind as K;
    for (kind, class) in [
        (K::PermissionDenied, FailureClass::Permanent),
        (K::Unsupported, FailureClass::Permanent),
        (K::InvalidData, FailureClass::Permanent),
        (K::StorageFull, FailureClass::NoSpace),
    ] {
        let w = World::new();
        let (result, tries) = failing_save(&w, kind, 99, None, &w.settings());
        assert_eq!(tries, 1, "{kind:?}");
        match result.unwrap_err() {
            SaveFailure::Final { error, .. } => {
                assert_eq!(error.class(), class);
                assert_eq!(class, FailureClass::Permanent);
            }
            SaveFailure::RetryLater { pending, .. } => {
                assert_eq!((pending.class, pending.runs_left), (class, 3));
                assert_eq!(class, FailureClass::NoSpace);
            }
            other => panic!("{other}"),
        }
        w.assert_untouched();
    }

    // Names not all found: once now, remembered for later.
    let w = World::with(&["out/track.m4a", "elsewhere/b.m4a"]);
    let tries = Cell::new(0);
    let result = edit_tags_with(&w.names[0], &w.settings(), None, |tag| {
        tries.set(tries.get() + 1);
        change(tag);
    });
    assert_eq!(tries.get(), 1);
    assert!(matches!(
        result,
        Err(SaveFailure::RetryLater { ref pending, .. })
            if pending.class == FailureClass::NamesNotFound
    ));
    w.assert_untouched();
}

#[test]
fn a_damaged_file_is_a_final_failure_and_left_unchanged() {
    let w = World::new();
    std::fs::write(&w.names[0], b"not a media file at all").unwrap();
    let result = edit_tags_with(&w.names[0], &w.settings(), None, change);
    assert!(matches!(
        result,
        Err(SaveFailure::Final { attempts: 1, .. })
    ));
    for name in &w.names {
        assert_eq!(std::fs::read(name).unwrap(), b"not a media file at all");
    }
    assert!(w.temporaries().is_empty());
}

#[test]
fn only_these_system_errors_pass_by_themselves() {
    use crate::save_settings::classify_io;
    use io::ErrorKind as K;
    for kind in [K::ResourceBusy, K::TimedOut, K::NetworkDown, K::NotFound] {
        assert_eq!(
            classify_io(&kind.into()),
            FailureClass::Temporary,
            "{kind:?}"
        );
    }
    #[cfg(unix)]
    assert_eq!(
        classify_io(&io::Error::from_raw_os_error(5)),
        FailureClass::Temporary
    );
    #[cfg(windows)]
    assert_eq!(
        classify_io(&io::Error::from_raw_os_error(32)),
        FailureClass::Temporary
    );
    assert_eq!(
        classify_io(&io::Error::other("unknown")),
        FailureClass::Permanent
    );
}

#[test]
fn a_file_with_an_unfinished_save_is_not_saved_again_until_it_is_finished() {
    let w = World::new();
    leave_unfinished(&w);
    // Through a name holding the new file, and one holding the old.
    for name in &w.names {
        let before = snapshot(&w);
        let result = edit_tags_with(name, &w.settings(), None, change);
        assert!(
            matches!(
                result,
                Err(SaveFailure::RetryLater {
                    error: SaveError::UnfinishedSave { .. },
                    ..
                })
            ),
            "{result:?}"
        );
        assert_eq!(snapshot(&w), before);
    }
    w.next_run();
    w.assert_settled(true);
}

#[test]
fn a_name_added_part_way_stops_the_save() {
    for step in [Step::Rename(0), Step::Rename(2)] {
        let w = World::new();
        let old = w.inode(0);
        // `names[0]` sorts last, so it holds the old file at both steps.
        let holder = w.names[0].clone();
        let extra = w.root.join("elsewhere/late.m4a");
        let added = extra.clone();
        let result = fault::with(
            move |at| {
                if at == step {
                    std::fs::hard_link(&holder, &added).unwrap();
                }
                Ok(())
            },
            || w.save(),
        )
        .unwrap();
        let error = result.unwrap_err();
        assert!(matches!(error, SaveError::Changed { .. }), "{error}");
        assert_eq!(w.inode(0), old);
        w.assert_untouched_but_for(&extra);
    }
}

// ------------------------------------------------------------
// A drive that cannot swap a file in one step
// ------------------------------------------------------------

/// As on such a drive: every one-step swap over an existing file fails.
fn no_one_step(step: Step) -> io::Result<()> {
    match step {
        Step::Swap(_) => fail(io::ErrorKind::Unsupported),
        _ => Ok(()),
    }
}

#[test]
fn a_drive_without_a_one_step_swap_is_saved_in_two_steps() {
    for names in [&NAMES[..], &NAMES[..1]] {
        let w = World::with(names);
        let old = std::fs::File::open(&w.names[0]).unwrap();
        fault::with(no_one_step, || w.save()).unwrap().unwrap();
        w.assert_settled(true);
        // Still never written to.
        let mut bytes = Vec::new();
        io::Read::read_to_end(&mut &old, &mut bytes).unwrap();
        assert_eq!(bytes, SILENCE);

        // Switched off by the app: nothing changes.
        let w = World::with(names);
        let mut settings = w.settings();
        settings.two_step_publish = false;
        let result = fault::with(no_one_step, || {
            edit_tags_with(&w.names[0], &settings, None, change)
        })
        .unwrap();
        assert!(matches!(
            result,
            Err(SaveFailure::Final {
                error: SaveError::NoOneStep { .. },
                ..
            })
        ));
        w.assert_untouched();

        // No store for the record: nothing changes.
        let w = World::with(names);
        let mut settings = w.settings();
        settings.journal = None;
        let result = fault::with(no_one_step, || {
            edit_tags_with(&w.names[0], &settings, None, change)
        })
        .unwrap();
        assert!(matches!(
            result.unwrap_err().error(),
            Some(SaveError::NoRecordStore { .. })
        ));
        w.assert_untouched();
    }
}

#[test]
fn a_failed_second_step_puts_the_name_back() {
    for names in [&NAMES[..], &NAMES[..1]] {
        for failing in 0..names.len() {
            let w = World::with(names);
            let old = w.inode(0);
            let result = fault::with(
                move |step| match step {
                    Step::Aside(i) if i == failing => fail(io::ErrorKind::TimedOut),
                    other => no_one_step(other),
                },
                || w.save(),
            )
            .unwrap();
            // Putting earlier names back also takes two steps here.
            let error = result.unwrap_err();
            assert_eq!(error.class(), FailureClass::Temporary, "{error}");
            w.assert_untouched();
            assert_eq!(w.inode(0), old);
        }
    }
}

#[test]
fn a_crash_at_any_two_step_point_leaves_a_good_copy_and_is_repaired() {
    for names in [&NAMES[..], &NAMES[..1]] {
        for failing in [None, Some(Step::Aside(names.len() - 1))] {
            let mut steps = 0;
            let mut missing_seen = false;
            loop {
                let w = World::with(names);
                let mut count = 0;
                let crashed = fault::with(
                    move |step| {
                        if count == steps {
                            fault::crash();
                        }
                        count += 1;
                        if Some(step) == failing {
                            return fail(io::ErrorKind::TimedOut);
                        }
                        no_one_step(step)
                    },
                    || drop(w.save()),
                )
                .is_none();
                if !crashed {
                    break;
                }
                // A name may be missing for a moment; its content is aside.
                for name in &w.names {
                    if !name.exists() {
                        missing_seen = true;
                        assert!(!w.temporaries().is_empty());
                    }
                }
                // Clean-up first must not remove anything needed.
                w.clean(true);
                fault::with(no_one_step, || w.next_run()).unwrap();
                let new = w.states()[0];
                w.assert_settled(new);
                steps += 1;
            }
            assert!(steps > 6, "{steps}");
            assert!(missing_seen);
        }
    }
}

#[test]
fn a_drive_that_cannot_count_names_is_saved_and_reported_once() {
    let w = World::with(&["out/track.m4a"]);
    let told = Rc::new(RefCell::new(Vec::new()));
    let seen = told.clone();
    let tell = move |warning: &SaveWarning| seen.borrow_mut().push(warning.clone());
    let mut settings = w.settings();
    settings.on_warning = Some(&tell);
    fault::hide_link_counts(true);
    edit_tags_with(&w.names[0], &settings, None, change).unwrap();
    edit_tags_with(&w.names[0], &settings, None, change).unwrap();
    fault::hide_link_counts(false);
    assert_eq!(w.states(), [true]);
    assert!(matches!(
        told.borrow().as_slice(),
        [SaveWarning::LinkCountUnknown { .. }]
    ));
}

#[test]
fn the_modification_date_is_now_unless_the_app_keeps_it() {
    let long_ago = std::time::SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000);
    for keep in [false, true] {
        for names in [&NAMES[..], &NAMES[..1]] {
            let w = World::with(names);
            std::fs::File::options()
                .write(true)
                .open(&w.names[0])
                .unwrap()
                .set_modified(long_ago)
                .unwrap();
            let mut settings = w.settings();
            settings.keep_modification_time = keep;
            edit_tags_with(&w.names[0], &settings, None, change).unwrap();
            let now = std::fs::metadata(&w.names[0]).unwrap().modified().unwrap();
            assert_eq!(now == long_ago, keep);
            w.assert_settled(true);
        }
    }
}

#[test]
fn a_name_keeps_its_stored_spelling_however_it_is_asked_for() {
    for stored in ["out/track.m4a", "out/Beyonce\u{301}.m4a"] {
        let w = World::with(&[stored]);
        let asked = if stored.contains('\u{301}') {
            w.root.join("out/Beyonc\u{e9}.m4a")
        } else {
            w.root.join("out/TRACK.M4A")
        };
        if !asked.exists() {
            continue; // this file system tells the two apart
        }
        edit_tags(&asked, change).unwrap();
        w.assert_settled(true);
        let listed: Vec<_> = std::fs::read_dir(w.root.join("out"))
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .filter(|n| n != "sub")
            .collect();
        assert_eq!(listed, [w.names[0].file_name().unwrap()]);
    }
}

#[test]
fn a_save_waits_for_another_and_gives_up_after_the_limit() {
    let w = World::with(&["out/track.m4a"]);
    let path = w.names[0].clone();
    let waited = Rc::new(Cell::new(false));
    let seen = waited.clone();
    fault::with(
        move |step| {
            if step == Step::Verified && !seen.get() {
                seen.set(true);
                let settings = SaveSettings {
                    lock_wait: Duration::from_millis(50),
                    retries: crate::save_settings::RetrySettings {
                        immediate: 0,
                        ..Default::default()
                    },
                    ..Default::default()
                };
                let other = path.clone();
                let result = edit_tags_with(&other, &settings, None, change);
                assert!(matches!(
                    result.unwrap_err().error(),
                    Some(SaveError::Busy { .. })
                ));
            }
            Ok(())
        },
        || w.save().unwrap(),
    )
    .unwrap();
    assert!(waited.get());
}

// ------------------------------------------------------------
// Records that no longer match
// ------------------------------------------------------------

/// Every content a name or temporary held before is still there somewhere.
fn contents(w: &World) -> std::collections::BTreeSet<Vec<u8>> {
    w.names
        .iter()
        .cloned()
        // Lock files are marks, not content.
        .chain(
            w.temporaries()
                .into_iter()
                .filter(|p| p.extension().is_some_and(|e| e == "tmp")),
        )
        .chain([w.root.join("elsewhere/new-name.m4a")])
        .filter_map(|p| std::fs::read(p).ok())
        .collect()
}

#[test]
fn a_record_that_no_longer_matches_can_be_discarded_or_forced_without_loss() {
    for force in [false, true] {
        // 0: changed, 1: replaced, 2: removed, 3: a name added.
        for damage in 0..4 {
            let (w, old) = half_done();
            match damage {
                0 => std::fs::write(&old[0], b"edited since").unwrap(),
                1 => {
                    std::fs::remove_file(&old[0]).unwrap();
                    std::fs::write(&old[0], b"theirs").unwrap();
                }
                2 => std::fs::remove_file(&old[0]).unwrap(),
                _ => {
                    std::fs::hard_link(&old[0], w.root.join("elsewhere/new-name.m4a")).unwrap();
                }
            }
            assert_mismatch(&w);
            let before = contents(&w);
            let untouched = std::fs::read(&old[0]).ok();
            let record = w.journal.records().unwrap().remove(0);
            let closed = if force {
                force_finish_interrupted_save(&record, &w.settings())
            } else {
                discard_interrupted_save(&record, &w.settings())
            }
            .unwrap_or_else(|e| panic!("{force} {damage}: {e}"));
            assert!(w.journal.0.borrow().is_empty());
            // Nothing that was there before is gone, and another program's
            // change to a name is left.
            w.clean(true);
            let after = contents(&w);
            if damage < 3 {
                assert_eq!(std::fs::read(&old[0]).ok(), untouched, "{force} {damage}");
            }
            // The other name still waiting is updated only when forced, and
            // only while it holds the unchanged old file (writing into one
            // name, as for damage 0, changes them all).
            let updated = Tag::read_from_path(&old[1]).is_ok_and(|t| t.comment() == Some("new"));
            assert_eq!(updated, force && damage != 0, "{force} {damage}");
            assert_eq!(closed.updated.len(), closed_expected(force, damage));
            for content in before {
                // The unused copy of an edit may go once its file is whole.
                let ours = tempfile::NamedTempFile::new().unwrap();
                std::fs::write(ours.path(), &content).unwrap();
                let is_edit =
                    Tag::read_from_path(ours.path()).is_ok_and(|t| t.comment() == Some("new"));
                assert!(
                    after.contains(&content) || is_edit || content == SILENCE,
                    "{force} {damage}: {} bytes lost",
                    content.len()
                );
            }
        }
    }
}

fn closed_expected(force: bool, damage: usize) -> usize {
    match (force, damage) {
        (false, _) => 1,
        // Both waiting names hold the changed file.
        (true, 0) => 1,
        // A name added elsewhere does not stop the two recorded ones.
        (true, 3) => 3,
        (true, _) => 2,
    }
}

#[test]
fn forcing_keeps_the_old_content_a_user_changed() {
    let (w, old) = half_done();
    std::fs::write(&old[0], b"edited since").unwrap();
    let record = w.journal.records().unwrap().remove(0);
    force_finish_interrupted_save(&record, &w.settings()).unwrap();
    // Their change stays under the names that held it.
    assert_eq!(std::fs::read(&old[0]).unwrap(), b"edited since");
}

#[test]
fn a_save_that_changes_the_audio_of_another_format_is_refused() {
    let original: &[u8] = include_bytes!("../tests/fixtures/tone.flac");
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("t.flac");
    std::fs::write(&path, original).unwrap();
    let folder = dir.path().to_owned();
    // Something damages the audio of the copy after it was written.
    let result = fault::with(
        move |step| {
            if step == Step::Copied {
                for entry in std::fs::read_dir(&folder).unwrap() {
                    let path = entry.unwrap().path();
                    if path.extension().is_some_and(|e| e == "tmp") {
                        let mut bytes = std::fs::read(&path).unwrap();
                        let at = bytes.len() - 40;
                        bytes[at] ^= 1;
                        std::fs::write(&path, bytes).unwrap();
                    }
                }
            }
            Ok(())
        },
        || {
            crate::tag_io::write_tags(&path, &[(crate::CommonTag::Title, "T".into())])
                .map_err(|e| e.to_string())
        },
    )
    .unwrap();
    // `lofty` rewrites only the tags, so the damaged audio reaches the check.
    let error = result.unwrap_err();
    assert!(error.contains("audio data"), "{error}");
    assert_eq!(std::fs::read(&path).unwrap(), original);
}

#[test]
fn a_name_another_program_deletes_part_way_is_left_deleted() {
    let w = World::new();
    let mut sorted = w.names.clone();
    sorted.sort();
    let second = sorted[1].clone();
    let deleted = second.clone();
    let result = fault::with(
        move |step| {
            if step == Step::Rename(1) {
                std::fs::remove_file(&deleted).unwrap();
            }
            Ok(())
        },
        || w.save(),
    )
    .unwrap();
    let error = result.unwrap_err();
    assert!(matches!(error, SaveError::Io { .. }), "{error}");
    assert!(!second.exists());
    for name in w.names.iter().filter(|n| **n != second) {
        assert_eq!(std::fs::read(name).unwrap(), SILENCE);
    }
    assert!(w.temporaries().is_empty());
    assert!(w.journal.0.borrow().is_empty());
}

/// A drive that can neither count names nor tell files apart.
#[test]
fn a_drive_that_cannot_tell_files_apart_never_claims_a_save_it_did_not_make() {
    let w = World::with(&["out/track.m4a"]);
    std::fs::write(w.root.join("out/other.m4a"), SILENCE).unwrap();
    let settings = w.settings();
    fault::hide_link_counts(true);
    // One step works: saved.
    edit_tags_with(&w.names[0], &settings, None, change).unwrap();
    assert_eq!(w.states(), [true]);
    // A path spelled differently never picks some other file.
    let shouted = w.root.join("out/TRACK.M4A");
    if shouted.exists() {
        edit_tags_with(&shouted, &settings, None, |t| t.set_title("again")).unwrap();
        let other = Tag::read_from_path(w.root.join("out/other.m4a")).unwrap();
        assert_eq!(other.title(), None);
    }
    // No one-step swap either: two steps cannot be recorded safely.
    let before = std::fs::read(&w.names[0]).unwrap();
    let result = fault::with(no_one_step, || {
        edit_tags_with(&w.names[0], &settings, None, |t| t.set_title("two steps"))
    })
    .unwrap();
    fault::hide_link_counts(false);
    let error = result.unwrap_err();
    assert!(
        matches!(error.error(), Some(SaveError::NotConfirmed { .. })),
        "{error}"
    );
    assert_eq!(std::fs::read(&w.names[0]).unwrap(), before);
    assert!(w.temporaries().is_empty());
    assert!(w.journal.0.borrow().is_empty());
}

// ------------------------------------------------------------
// Drives that cannot lock, and details that cannot be kept
// ------------------------------------------------------------

#[test]
fn without_locks_one_name_is_saved_with_a_warning_and_several_are_left() {
    for names in [&NAMES[..], &NAMES[..1]] {
        let w = World::with(names);
        let told = Rc::new(RefCell::new(Vec::new()));
        let seen = told.clone();
        let tell = move |warning: &SaveWarning| seen.borrow_mut().push(warning.clone());
        let mut settings = w.settings();
        settings.on_warning = Some(&tell);
        fault::refuse_locks(true);
        let result = edit_tags_with(&w.names[0], &settings, None, change);
        fault::refuse_locks(false);
        if names.len() == 1 {
            result.unwrap();
            w.assert_settled(true);
            assert!(matches!(
                told.borrow().as_slice(),
                [SaveWarning::NotLocked { .. }]
            ));
        } else {
            match result.unwrap_err() {
                SaveFailure::Final { error, .. } => {
                    assert!(
                        matches!(error, SaveError::CannotLock { names: 3, .. }),
                        "{error}"
                    );
                }
                other => panic!("{other}"),
            }
            w.assert_untouched();
            assert!(told.borrow().is_empty());
        }
    }
}

#[test]
fn without_locks_an_unfinished_save_of_several_names_is_not_finished() {
    let (w, _) = half_done();
    let before = snapshot(&w);
    fault::refuse_locks(true);
    let results = finish_interrupted_saves(&w.settings()).unwrap();
    fault::refuse_locks(false);
    assert!(matches!(results[0].1, Err(SaveError::CannotLock { .. })));
    assert_eq!(snapshot(&w), before);
    w.next_run();
    w.assert_settled(true);
}

#[test]
fn a_detail_that_cannot_be_kept_is_reported_and_the_file_still_saved() {
    for names in [&NAMES[..], &NAMES[..1]] {
        let w = World::with(names);
        let told = Rc::new(RefCell::new(Vec::new()));
        let seen = told.clone();
        let tell = move |warning: &SaveWarning| seen.borrow_mut().push(warning.clone());
        let mut settings = w.settings();
        settings.on_warning = Some(&tell);
        settings.keep_modification_time = true;
        fault::with(
            |step| match step {
                Step::Details => fail(io::ErrorKind::PermissionDenied),
                _ => Ok(()),
            },
            || edit_tags_with(&w.names[0], &settings, None, change),
        )
        .unwrap()
        .unwrap();
        w.assert_settled(true);
        let details: Vec<String> = told
            .borrow()
            .iter()
            .filter_map(|warning| match warning {
                SaveWarning::DetailNotKept { detail, .. } => Some(detail.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(details.len(), 2, "{details:?}");
        assert!(details[0].starts_with("the permissions"), "{details:?}");
        assert!(details[1].starts_with("the modification date"));
    }
}

#[test]
fn another_unfinished_save_is_named_in_the_refusal() {
    let (w, old) = half_done();
    // Another app: its own, empty store.
    let theirs = Journal::default();
    let mut settings = w.settings();
    settings.journal = Some(&theirs);
    for name in &old {
        let before = snapshot(&w);
        let error = edit_tags_with(name, &settings, None, change).unwrap_err();
        match error.error() {
            Some(SaveError::OtherUnfinishedSave { temporary, .. }) => {
                assert!(temporary.symlink_metadata().is_ok());
            }
            _ => panic!("{error}"),
        }
        assert!(error.to_string().contains("unfinished save"), "{error}");
        assert_eq!(snapshot(&w), before);
    }
    w.next_run();
    w.assert_settled(true);
}

#[test]
fn a_save_that_can_still_be_finished_cannot_be_discarded() {
    let (w, _) = half_done();
    let before = snapshot(&w);
    let record = w.journal.records().unwrap().remove(0);
    let error = discard_interrupted_save(&record, &w.settings()).unwrap_err();
    assert!(
        matches!(error, SaveError::CanStillBeFinished { .. }),
        "{error}"
    );
    assert_eq!(snapshot(&w), before);
    assert_eq!(w.journal.0.borrow().len(), 1);
    w.next_run();
    w.assert_settled(true);
}
