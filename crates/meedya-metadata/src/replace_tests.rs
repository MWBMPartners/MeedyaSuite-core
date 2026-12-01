// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.
//
// Replacing a damaged file: what is refused, what a failure leaves, and what a
// crash leaves, simulated at every step and with a process really killed.

use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant, SystemTime};

use super::{file_facts, replace_with_checked, FileFacts};
use crate::fault::{self, Step};
use crate::hard_links::{finish_interrupted_saves, LinkJournal, LinkRecord};
use crate::leftovers::{is_ours, remove_leftover_save_files, Kind, LeftoverKept, Scratch};
use crate::safe_save::{stamp, SaveError, Target};
use crate::save_settings::{SaveFailure, SaveSettings, SaveWarning};

/// Stands for the damaged file: a whole MP4, so that clean-up can read it.
const OLD: &[u8] = include_bytes!("../tests/fixtures/silence.m4a");
/// The new copy: other content.
const NEW: &[u8] = include_bytes!("../tests/fixtures/fragmented-relative.m4a");

const ONE: [&str; 1] = ["library/a/x.m4a"];
const THREE: [&str; 3] = ["library/a/x.m4a", "library/a/b/y.m4a", "library/c/z.m4a"];

/// A record store: a folder of files, as an app's would be.
struct Store(PathBuf);

impl LinkJournal for Store {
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
                records.push(serde_json::from_slice(&std::fs::read(path)?)?);
            }
        }
        Ok(records)
    }
}

/// A library holding one damaged file under each of its names, the new copy in
/// a folder of the app's own, and a record store.
struct World {
    _dir: tempfile::TempDir,
    root: PathBuf,
    names: Vec<PathBuf>,
    new: PathBuf,
    store: Store,
    facts: FileFacts,
    /// What the damaged file holds.
    old: Vec<u8>,
}

/// Damaged for good: cut short, so that it no longer reads as media.
fn cut_short() -> Vec<u8> {
    OLD[..OLD.len() / 3].to_vec()
}

impl World {
    fn new(names: &[&str]) -> Self {
        Self::holding(names, OLD.to_vec())
    }

    fn holding(names: &[&str], old: Vec<u8>) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(dir.path()).unwrap();
        for folder in ["library/a/b", "library/c", "private", "store", "elsewhere"] {
            std::fs::create_dir_all(root.join(folder)).unwrap();
        }
        let names: Vec<PathBuf> = names.iter().map(|n| unique(&root, n)).collect();
        std::fs::write(&names[0], &old).unwrap();
        for name in &names[1..] {
            std::fs::hard_link(&names[0], name).unwrap();
        }
        let new = root.join("private/new.m4a");
        std::fs::write(&new, NEW).unwrap();
        let facts = file_facts(&names[0]).unwrap();
        Self {
            store: Store(root.join("store")),
            _dir: dir,
            root,
            names,
            new,
            facts,
            old,
        }
    }

    fn settings(&self) -> SaveSettings<'_> {
        settings(&self.root, &self.store)
    }

    fn replace(&self) -> Result<(), SaveError> {
        self.replace_with(&self.settings())
    }

    fn replace_with(&self, settings: &SaveSettings<'_>) -> Result<(), SaveError> {
        match replace_with_checked(&self.names[0], &self.new, &self.facts, settings, None) {
            Ok(()) => Ok(()),
            Err(SaveFailure::RetryLater { error, .. } | SaveFailure::Final { error, .. }) => {
                Err(error)
            }
            Err(other) => panic!("{other}"),
        }
    }

    /// Every name opens the old file or the new one, whole, and all of them the
    /// same file. Returns whether it is the new one. The new copy is untouched.
    fn one_file(&self, context: &str) -> bool {
        assert_eq!(std::fs::read(&self.new).unwrap(), NEW, "{context}");
        let seen: Vec<(Vec<u8>, (u64, u64))> = self
            .names
            .iter()
            .map(|n| {
                (
                    std::fs::read(n).unwrap_or_else(|e| panic!("{context}: {n:?}: {e}")),
                    stamp(n).unwrap().0.identity,
                )
            })
            .collect();
        assert!(seen.windows(2).all(|w| w[0] == w[1]), "{context}: split");
        assert!(
            seen[0].0 == self.old || seen[0].0 == NEW,
            "{context}: neither the old file nor the new one"
        );
        seen[0].0 == NEW
    }

    fn temporaries(&self) -> Vec<PathBuf> {
        temporaries(&self.root)
    }

    fn untouched(&self) {
        assert!(!self.one_file("untouched"));
        assert_eq!(self.temporaries(), Vec::<PathBuf>::new());
        assert_eq!(file_facts(&self.names[0]).unwrap(), self.facts);
        assert!(self.store.records().unwrap().is_empty());
    }

    /// As [`World::untouched`], for a file something else has been at.
    fn untouched_but_for_the_change_time(&self) {
        assert!(!self.one_file("untouched"));
        assert_eq!(self.temporaries(), Vec::<PathBuf>::new());
        assert!(self.store.records().unwrap().is_empty());
    }

    fn replaced(&self) {
        assert!(self.one_file("replaced"));
        assert_eq!(self.temporaries(), Vec::<PathBuf>::new());
        assert!(self.store.records().unwrap().is_empty());
        assert_eq!(
            stamp(&self.names[0]).unwrap().1,
            self.names.len() as u64,
            "link count"
        );
    }

    fn clean(&self) -> crate::leftovers::LeftoverReport {
        remove_leftover_save_files(
            &[self.root.join("library")],
            Duration::ZERO,
            Some(&self.store),
        )
    }
}

fn settings<'a>(root: &Path, store: &'a Store) -> SaveSettings<'a> {
    let mut settings = SaveSettings {
        link_folders: vec![root.join("library")],
        journal: Some(store),
        ..Default::default()
    };
    settings.retries.immediate = 0;
    settings
}

/// `name` made unique to the folder `root`.
///
/// The processes these tests start can give their temporaries the same random
/// part. This process then takes one test's temporary for another's, which it
/// is holding, when both are for files of the same name (the names held are
/// kept by name alone). So no two tests share a file name.
fn unique(root: &Path, name: &str) -> PathBuf {
    let folder = root.file_name().unwrap().to_string_lossy();
    root.join(format!(
        "{}-{folder}.m4a",
        name.strip_suffix(".m4a").unwrap()
    ))
}

fn temporaries(root: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for folder in ["library/a", "library/a/b", "library/c", "elsewhere"] {
        for entry in std::fs::read_dir(root.join(folder)).unwrap() {
            let entry = entry.unwrap();
            if is_ours(&entry.file_name()) {
                found.push(entry.path());
            }
        }
    }
    found.sort();
    found
}

fn with_extension(paths: &[PathBuf], extension: &str) -> Vec<PathBuf> {
    paths
        .iter()
        .filter(|p| p.extension().is_some_and(|e| e == extension))
        .cloned()
        .collect()
}

#[test]
fn the_new_copy_takes_the_files_place() {
    let _no_starts = fault::no_program_starts();
    let w = World::new(&ONE);
    let before = stamp(&w.names[0]).unwrap().0.identity;
    w.replace().unwrap();
    w.replaced();
    assert_ne!(stamp(&w.names[0]).unwrap().0.identity, before);
    // Asked again with the same facts: the file is not as checked any more.
    assert!(matches!(
        w.replace(),
        Err(SaveError::ChangedSinceChecked { .. })
    ));
    w.replaced();
}

#[test]
fn facts_survive_being_stored() {
    let _no_starts = fault::no_program_starts();
    let w = World::new(&ONE);
    let json = serde_json::to_string(&w.facts).unwrap();
    assert_eq!(serde_json::from_str::<FileFacts>(&json).unwrap(), w.facts);
    assert_eq!(w.facts.len, OLD.len() as u64);
}

#[test]
fn a_file_changed_since_it_was_checked_is_left_alone() {
    let _no_starts = fault::no_program_starts();
    // Each fact on its own.
    let w = World::new(&ONE);
    for expected in [
        FileFacts {
            len: w.facts.len + 1,
            ..w.facts
        },
        FileFacts {
            modified: Some(SystemTime::UNIX_EPOCH),
            ..w.facts
        },
        FileFacts {
            modified: None,
            ..w.facts
        },
        FileFacts {
            identity: (w.facts.identity.0, w.facts.identity.1 + 1),
            ..w.facts
        },
        FileFacts {
            changed: Some(SystemTime::UNIX_EPOCH),
            ..w.facts
        },
        FileFacts {
            changed: None,
            ..w.facts
        },
    ] {
        let failure =
            replace_with_checked(&w.names[0], &w.new, &expected, &w.settings(), None).unwrap_err();
        match failure {
            SaveFailure::Final {
                error: SaveError::ChangedSinceChecked { .. },
                attempts: 1,
                ..
            } => {}
            other => panic!("{other:?}"),
        }
        w.untouched();
    }

    // Another program writes to it, and replaces it, after the check.
    let w = World::new(&ONE);
    let theirs = [OLD, b"theirs"].concat();
    std::fs::write(&w.names[0], &theirs).unwrap();
    assert!(matches!(
        w.replace(),
        Err(SaveError::ChangedSinceChecked { .. })
    ));
    assert_eq!(std::fs::read(&w.names[0]).unwrap(), theirs);
    let other = w.root.join("private/other");
    std::fs::write(&other, OLD).unwrap();
    std::fs::File::options()
        .write(true)
        .open(&other)
        .unwrap()
        .set_modified(w.facts.modified.unwrap())
        .unwrap();
    std::fs::rename(&other, &w.names[0]).unwrap();
    // The same bytes and time, but another file.
    assert!(matches!(
        w.replace(),
        Err(SaveError::ChangedSinceChecked { .. })
    ));
    assert_eq!(w.temporaries(), Vec::<PathBuf>::new());
}

#[test]
fn a_change_made_while_replacing_is_left_in_place() {
    let _no_starts = fault::no_program_starts();
    for at in [Step::Reserved, Step::Verified, Step::Rename(0)] {
        let w = World::new(&ONE);
        let name = w.names[0].clone();
        let theirs = [OLD, b"theirs"].concat();
        let written = theirs.clone();
        let result = fault::with(
            move |step| {
                if step == at {
                    std::fs::write(&name, &written).unwrap();
                }
                Ok(())
            },
            || w.replace(),
        )
        .unwrap();
        assert!(matches!(result, Err(SaveError::Changed { .. })), "{at:?}");
        assert_eq!(std::fs::read(&w.names[0]).unwrap(), theirs);
        assert_eq!(w.temporaries(), Vec::<PathBuf>::new());
    }
}

#[test]
fn a_drive_without_identities_is_judged_by_length_and_time() {
    let _no_starts = fault::no_program_starts();
    let w = World::new(&ONE);
    fault::hide_link_counts(true);
    let facts = file_facts(&w.names[0]).unwrap();
    assert_eq!(facts.identity, (0, 0));
    let told = std::cell::RefCell::new(Vec::new());
    let tell = |warning: &SaveWarning| told.borrow_mut().push(warning.clone());
    let mut settings = w.settings();
    settings.on_warning = Some(&tell);
    let result = replace_with_checked(&w.names[0], &w.new, &facts, &settings, None);
    fault::hide_link_counts(false);
    result.unwrap();
    assert!(w.one_file("no identities"));
    assert!(told
        .borrow()
        .iter()
        .any(|w| matches!(w, SaveWarning::LinkCountUnknown { .. })));
}

#[test]
fn a_copy_that_does_not_match_is_never_swapped_in() {
    let _no_starts = fault::no_program_starts();
    // One byte different, cut short, and with a byte more.
    let changed = {
        let mut bytes = NEW.to_vec();
        *bytes.last_mut().unwrap() ^= 1;
        bytes
    };
    for wrong in [changed, NEW[..NEW.len() - 1].to_vec(), [NEW, b"x"].concat()] {
        let w = World::new(&ONE);
        let root = w.root.clone();
        let result = fault::with(
            move |step| {
                if step == Step::Copied {
                    let copy = with_extension(&temporaries(&root), "tmp");
                    std::fs::write(&copy[0], &wrong).unwrap();
                }
                Ok(())
            },
            || w.replace(),
        )
        .unwrap();
        assert!(
            matches!(result, Err(SaveError::NotConfirmed { .. })),
            "{result:?}"
        );
        w.untouched();
    }
}

#[test]
fn files_larger_than_one_chunk_are_copied_and_compared_whole() {
    let _no_starts = fault::no_program_starts();
    let w = World::new(&ONE);
    let big: Vec<u8> = (0..super::CHUNK * 2 + 17)
        .map(|i| (i % 251) as u8)
        .collect();
    std::fs::write(&w.new, &big).unwrap();
    w.replace().unwrap();
    assert_eq!(std::fs::read(&w.names[0]).unwrap(), big);
    // A difference in the last chunk is seen.
    let w = World::new(&ONE);
    std::fs::write(&w.new, &big).unwrap();
    let new = w.new.clone();
    let result = fault::with(
        move |step| {
            if step == Step::Copied {
                let mut changed = std::fs::read(&new).unwrap();
                *changed.last_mut().unwrap() ^= 1;
                std::fs::write(&new, changed).unwrap();
            }
            Ok(())
        },
        || w.replace(),
    )
    .unwrap();
    assert!(matches!(result, Err(SaveError::NotConfirmed { .. })));
    assert_eq!(std::fs::read(&w.names[0]).unwrap(), OLD);
    assert_eq!(w.temporaries(), Vec::<PathBuf>::new());
}

#[test]
fn not_enough_space_leaves_the_file_and_is_tried_later() {
    let _no_starts = fault::no_program_starts();
    for at in [Step::Reserved, Step::Copied] {
        let w = World::new(&ONE);
        let failure = fault::with(
            move |step| match step == at {
                true => Err(io::ErrorKind::StorageFull.into()),
                false => Ok(()),
            },
            || replace_with_checked(&w.names[0], &w.new, &w.facts, &w.settings(), None),
        )
        .unwrap()
        .unwrap_err();
        let SaveFailure::RetryLater { pending, error, .. } = failure else {
            panic!("{failure:?}");
        };
        assert!(matches!(error, SaveError::NotEnoughSpace { .. }), "{error}");
        w.untouched();
        // The later run, with the same facts.
        replace_with_checked(&w.names[0], &w.new, &w.facts, &w.settings(), Some(&pending)).unwrap();
        w.replaced();
    }
}

#[test]
fn a_temporary_fault_is_tried_again_at_once() {
    let _no_starts = fault::no_program_starts();
    let w = World::new(&ONE);
    let mut failures = 2;
    let mut settings = w.settings();
    settings.retries.immediate = 2;
    fault::with(
        move |step| {
            if step == Step::Copied && failures > 0 {
                failures -= 1;
                return Err(io::ErrorKind::TimedOut.into());
            }
            Ok(())
        },
        || replace_with_checked(&w.names[0], &w.new, &w.facts, &settings, None),
    )
    .unwrap()
    .unwrap();
    w.replaced();
}

#[test]
fn cancelling_leaves_the_file() {
    let _no_starts = fault::no_program_starts();
    let w = World::new(&ONE);
    let cancel = AtomicBool::new(true);
    let mut settings = w.settings();
    settings.cancel = Some(&cancel);
    assert!(matches!(
        replace_with_checked(&w.names[0], &w.new, &w.facts, &settings, None),
        Err(SaveFailure::Cancelled { .. })
    ));
    w.untouched();
}

#[test]
fn a_missing_new_copy_or_the_file_itself_changes_nothing() {
    let _no_starts = fault::no_program_starts();
    let w = World::new(&["library/a/x.m4a", "library/c/z.m4a"]);
    let settings = w.settings();
    let missing = w.root.join("private/none");
    let folder = w.root.join("private");
    for (new, refused) in [
        (&missing, false),
        (&folder, true),
        (&w.names[0], true),
        (&w.names[1], true),
    ] {
        let failure =
            replace_with_checked(&w.names[0], new, &w.facts, &settings, None).unwrap_err();
        let error = failure.error().unwrap();
        assert_eq!(
            matches!(error, SaveError::NotConfirmed { .. }),
            refused,
            "{error}"
        );
        w.untouched();
    }
}

#[test]
fn a_read_only_file_is_left_alone() {
    let _no_starts = fault::no_program_starts();
    let w = World::new(&ONE);
    let mut permissions = std::fs::metadata(&w.names[0]).unwrap().permissions();
    permissions.set_readonly(true);
    std::fs::set_permissions(&w.names[0], permissions.clone()).unwrap();
    assert!(matches!(w.replace(), Err(SaveError::ReadOnly { .. })));
    w.untouched_but_for_the_change_time();
    #[allow(clippy::permissions_set_readonly_false)]
    permissions.set_readonly(false);
    std::fs::set_permissions(&w.names[0], permissions).unwrap();
}

#[test]
fn the_modification_date_is_now_unless_the_app_keeps_it() {
    let _no_starts = fault::no_program_starts();
    let long_ago = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000_000);
    for keep in [false, true] {
        let w = World::new(&ONE);
        for path in [&w.names[0], &w.new] {
            std::fs::File::options()
                .write(true)
                .open(path)
                .unwrap()
                .set_modified(long_ago)
                .unwrap();
        }
        let facts = file_facts(&w.names[0]).unwrap();
        let mut settings = w.settings();
        settings.keep_modification_time = keep;
        replace_with_checked(&w.names[0], &w.new, &facts, &settings, None).unwrap();
        let now = std::fs::metadata(&w.names[0]).unwrap().modified().unwrap();
        assert_eq!(now == long_ago, keep, "{now:?}");
    }
}

#[cfg(unix)]
#[test]
fn the_old_files_permissions_are_kept() {
    use std::os::unix::fs::PermissionsExt;
    let _no_starts = fault::no_program_starts();
    let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o7777;
    for (old, new) in [(0o640, 0o600), (0o664, 0o400), (0o600, 0o666)] {
        let w = World::new(&ONE);
        for (path, bits) in [(&w.names[0], old), (&w.new, new)] {
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(bits)).unwrap();
        }
        let facts = file_facts(&w.names[0]).unwrap();
        replace_with_checked(&w.names[0], &w.new, &facts, &w.settings(), None).unwrap();
        assert_eq!(mode(&w.names[0]), old);
        assert_eq!(mode(&w.new), new);
        w.replaced();
    }
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn the_old_files_extended_attributes_are_kept() {
    let _no_starts = fault::no_program_starts();
    let w = World::new(&ONE);
    let name = if cfg!(target_os = "linux") {
        "user.meedya.test"
    } else {
        "com.meedya.test"
    };
    if xattr::set(&w.names[0], name, b"the person's").is_err() {
        eprintln!("NOT RUN: this drive keeps no extended attributes");
        return;
    }
    xattr::set(&w.new, "user.meedya.new", b"not wanted").ok();
    // Setting an attribute moved the change time, so the facts are taken now.
    let facts = file_facts(&w.names[0]).unwrap();
    replace_with_checked(&w.names[0], &w.new, &facts, &w.settings(), None).unwrap();
    assert_eq!(
        xattr::get(&w.names[0], name).unwrap().as_deref(),
        Some(&b"the person's"[..])
    );
    assert_eq!(xattr::get(&w.names[0], "user.meedya.new").unwrap(), None);
}

#[cfg(unix)]
#[test]
fn a_symbolic_link_stays_and_the_file_it_points_to_is_replaced() {
    let _no_starts = fault::no_program_starts();
    let w = World::new(&ONE);
    let link = w.root.join("library/c/link.m4a");
    std::os::unix::fs::symlink(&w.names[0], &link).unwrap();
    replace_with_checked(&link, &w.new, &w.facts, &w.settings(), None).unwrap();
    assert!(link.symlink_metadata().unwrap().file_type().is_symlink());
    assert_eq!(std::fs::read(&w.names[0]).unwrap(), NEW);
}

#[test]
fn a_file_being_saved_by_another_is_left_alone() {
    let _no_starts = fault::no_program_starts();
    let w = World::new(&ONE);
    let held = Target::open(&w.names[0], &w.settings()).unwrap();
    let mut settings = w.settings();
    settings.lock_wait = Duration::from_millis(50);
    assert!(matches!(
        w.replace_with(&settings),
        Err(SaveError::Busy { .. })
    ));
    drop(held);
    w.untouched();
}

#[test]
fn every_name_is_replaced() {
    let _no_starts = fault::no_program_starts();
    let w = World::new(&THREE);
    w.replace().unwrap();
    w.replaced();
}

#[test]
fn with_a_name_not_found_no_name_is_replaced() {
    let _no_starts = fault::no_program_starts();
    let w = World::new(&["library/a/x.m4a", "library/c/z.m4a", "elsewhere/e.m4a"]);
    let error = w.replace().unwrap_err();
    assert!(
        matches!(error, SaveError::NamesNotAllFound { expected: 3, .. }),
        "{error}"
    );
    w.untouched();
}

#[test]
fn several_names_need_a_record_store() {
    let _no_starts = fault::no_program_starts();
    let w = World::new(&THREE);
    let mut settings = w.settings();
    settings.journal = None;
    assert!(matches!(
        w.replace_with(&settings),
        Err(SaveError::NoRecordStore { names: 3, .. })
    ));
    w.untouched();
}

#[test]
fn several_names_on_a_drive_without_locks_are_left_alone() {
    let _no_starts = fault::no_program_starts();
    let w = World::new(&THREE);
    fault::refuse_locks(true);
    let result = w.replace();
    fault::refuse_locks(false);
    assert!(matches!(result, Err(SaveError::CannotLock { .. })));
    w.untouched();
}

#[test]
fn an_unfinished_save_is_not_overtaken() {
    let _no_starts = fault::no_program_starts();
    // A save of three names stopped after it was recorded.
    let w = World::new(&THREE);
    let stopped = fault::with(
        |step| match step {
            Step::Rename(0) => fault::crash(),
            _ => Ok(()),
        },
        || drop(w.replace()),
    );
    assert!(stopped.is_none());
    assert!(matches!(w.replace(), Err(SaveError::UnfinishedSave { .. })));
    // An app with another record store sees it by the names beside the file.
    let theirs = Store(w.root.join("private"));
    let other = settings(&w.root, &theirs);
    assert!(matches!(
        w.replace_with(&other),
        Err(SaveError::OtherUnfinishedSave { .. })
    ));
    assert!(!w.one_file("still old"));
    for (_, result) in finish_interrupted_saves(&w.settings()).unwrap() {
        result.unwrap();
    }
    w.replaced();
}

/// Crash at each step in turn. `failing` also makes one step fail, so that the
/// undoing is crashed too; `two_step` is a drive without a one-step swap.
fn crash_everywhere(names: &[&str], two_step: bool, failing: Option<Step>) -> usize {
    crash_everywhere_holding(names, OLD.to_vec(), two_step, failing)
}

fn crash_everywhere_holding(
    names: &[&str],
    old: Vec<u8>,
    two_step: bool,
    failing: Option<Step>,
) -> usize {
    let mut steps = 0;
    loop {
        let w = World::holding(names, old.clone());
        let mut count = 0;
        let crashed = fault::with(
            move |step| {
                if count == steps {
                    fault::crash();
                }
                count += 1;
                if Some(step) == failing {
                    return Err(io::ErrorKind::TimedOut.into());
                }
                if two_step && matches!(step, Step::Swap(_)) {
                    return Err(io::ErrorKind::Unsupported.into());
                }
                Ok(())
            },
            || drop(w.replace()),
        )
        .is_none();
        if !crashed {
            break;
        }
        let context = format!(
            "{} names, two step {two_step}, failing {failing:?}, crash at {steps}",
            names.len()
        );
        // Clean-up first must not remove anything needed.
        w.clean();
        for (_, result) in finish_interrupted_saves(&w.settings()).unwrap() {
            result.unwrap_or_else(|e| panic!("{context}: {e}"));
        }
        w.clean();
        recovered(&w, &context);
        steps += 1;
    }
    steps
}

/// After a crash, clean-up and finishing: one whole file under every name. If
/// it is still the old one, it can be replaced. What clean-up kept is only ever
/// a copy of the new file (all or part) or of the old one.
fn recovered(w: &World, context: &str) {
    let new = w.one_file(context);
    assert!(w.store.records().unwrap().is_empty(), "{context}");
    for left in w.temporaries() {
        let bytes = std::fs::read(&left).unwrap();
        assert!(
            NEW.starts_with(&bytes) || bytes == w.old,
            "{context}: {left:?}"
        );
    }
    if new {
        return;
    }
    match w.replace() {
        Ok(()) => {}
        // Finishing put names back, which moved the change time. An app must
        // leave such a file as it is. The test takes new facts only because it
        // knows nothing else touched the file, to show it can still be saved.
        Err(SaveError::ChangedSinceChecked { .. }) => {
            let facts = file_facts(&w.names[0]).unwrap();
            assert_ne!(facts, w.facts, "{context}");
            replace_with_checked(&w.names[0], &w.new, &facts, &w.settings(), None)
                .unwrap_or_else(|e| panic!("{context}: {e}"));
        }
        Err(e) => panic!("{context}: {e}"),
    }
    assert!(w.one_file(context), "{context}");
}

#[test]
fn a_crash_at_any_step_leaves_a_whole_file() {
    let _no_starts = fault::no_program_starts();
    for two_step in [false, true] {
        let steps = crash_everywhere(&ONE, two_step, None);
        assert!(steps >= 5, "{steps}");
    }
    let steps = crash_everywhere(&ONE, true, Some(Step::Aside(0)));
    assert!(steps >= 5, "{steps}");
}

#[test]
fn a_crash_at_any_step_never_splits_the_names() {
    let _no_starts = fault::no_program_starts();
    for two_step in [false, true] {
        let steps = crash_everywhere(&THREE, two_step, None);
        assert!(steps > 10, "{steps}");
    }
    let steps = crash_everywhere(&THREE, false, Some(Step::Rename(2)));
    assert!(steps > 10, "{steps}");
    let steps = crash_everywhere(&THREE, true, Some(Step::Aside(2)));
    assert!(steps > 10, "{steps}");
}

#[test]
fn clean_up_removes_a_half_written_copy_and_keeps_a_whole_one() {
    let _no_starts = fault::no_program_starts();
    for half in [true, false] {
        let w = World::new(&ONE);
        let stopped = fault::with(
            |step| match step {
                Step::Verified => fault::crash(),
                _ => Ok(()),
            },
            || drop(w.replace()),
        );
        assert!(stopped.is_none());
        let copy = with_extension(&w.temporaries(), "tmp").remove(0);
        assert_eq!(std::fs::read(&copy).unwrap(), NEW);
        if half {
            std::fs::write(&copy, &NEW[..NEW.len() / 2]).unwrap();
        }
        let report = w.clean();
        if half {
            assert_eq!(w.temporaries(), Vec::<PathBuf>::new(), "{report:?}");
        } else {
            // It may be the only good copy: the damaged file differs.
            assert!(
                report
                    .kept
                    .iter()
                    .any(|(_, why)| *why == LeftoverKept::MayBeOnlyGoodCopy),
                "{report:?}"
            );
            assert!(copy.exists());
        }
        // Either way a file with one name can still be replaced.
        w.replace().unwrap();
        assert!(w.one_file("after clean-up"));
    }
}

/// A damaged file may not read as media at all. Clean-up then keeps even a
/// half-written copy; a file with one name can still be replaced.
#[test]
fn beside_a_file_that_cannot_be_read_even_a_half_written_copy_is_kept() {
    let _no_starts = fault::no_program_starts();
    let w = World::new(&ONE);
    std::fs::write(&w.names[0], &OLD[..OLD.len() / 3]).unwrap();
    let facts = file_facts(&w.names[0]).unwrap();
    let stopped = fault::with(
        |step| match step {
            Step::Verified => fault::crash(),
            _ => Ok(()),
        },
        || {
            drop(replace_with_checked(
                &w.names[0],
                &w.new,
                &facts,
                &w.settings(),
                None,
            ))
        },
    );
    assert!(stopped.is_none());
    let copy = with_extension(&w.temporaries(), "tmp").remove(0);
    std::fs::write(&copy, &NEW[..NEW.len() / 2]).unwrap();
    let report = w.clean();
    assert!(
        report
            .kept
            .iter()
            .any(|(_, why)| *why == LeftoverKept::OriginalNotWhole),
        "{report:?}"
    );
    replace_with_checked(&w.names[0], &w.new, &facts, &w.settings(), None).unwrap();
    assert_eq!(std::fs::read(&w.names[0]).unwrap(), NEW);
}

/// A process stopped before the record of a save of several names leaves a
/// copy that records nothing and is held by nobody: it blocks no later save,
/// whether or not clean-up can remove it.
#[test]
fn a_copy_abandoned_beside_several_names_does_not_block_them() {
    let _no_starts = fault::no_program_starts();
    for old in [OLD.to_vec(), cut_short()] {
        let steps = crash_everywhere_holding(&THREE, old.clone(), false, None);
        assert!(steps > 10, "{steps}");

        let w = World::holding(&THREE, old);
        let stopped = fault::with(
            |step| match step {
                Step::Verified => fault::crash(),
                _ => Ok(()),
            },
            || drop(w.replace()),
        );
        assert!(stopped.is_none());
        let left = w.temporaries();
        // Without any clean-up first.
        w.replace().unwrap();
        assert!(w.one_file("replaced beside a leftover"));
        // Nothing was removed by the save.
        assert_eq!(w.temporaries(), left);
    }
}

#[test]
fn anything_unclear_beside_a_name_still_blocks() {
    let _no_starts = fault::no_program_starts();
    let leave = |w: &World| {
        let name = w.names[2].file_name().unwrap();
        let folder = w.names[2].parent().unwrap();
        let scratch = Scratch::new(folder, Kind::Copy, name).unwrap();
        std::fs::write(scratch.path(), b"half").unwrap();
        scratch
    };
    let blocked = |w: &World| {
        let result = w.replace();
        assert!(
            matches!(result, Err(SaveError::OtherUnfinishedSave { .. })),
            "{result:?}"
        );
        assert!(!w.one_file("blocked"));
    };

    // Held: a save is using it.
    let w = World::new(&THREE);
    let scratch = leave(&w);
    blocked(&w);
    drop(scratch);
    w.replace().unwrap();

    // No lock file.
    let w = World::new(&THREE);
    let mut scratch = leave(&w);
    scratch.keep();
    let copy = scratch.path().to_owned();
    drop(scratch);
    assert!(!copy.with_extension("lock").exists());
    blocked(&w);

    // A marked lock file.
    let w = World::new(&THREE);
    let mut scratch = leave(&w);
    scratch.keep();
    scratch.mark("unfinished").unwrap();
    drop(scratch);
    blocked(&w);

    // A further name, whatever its lock file says.
    let w = World::new(&THREE);
    let folder = w.names[2].parent().unwrap();
    let mut scratch = Scratch::new(folder, Kind::Link, w.names[2].file_name().unwrap()).unwrap();
    std::fs::write(scratch.path(), b"x").unwrap();
    scratch.keep();
    scratch.mark("unfinished").unwrap();
    drop(scratch);
    blocked(&w);
}

// ============================================================
// What counts as a change
// ============================================================

/// Long enough for the drive's clock to move on.
fn tick() {
    std::thread::sleep(Duration::from_millis(30));
}

fn put_modified_back(path: &Path, facts: &FileFacts) {
    std::fs::File::options()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(facts.modified.unwrap())
        .unwrap();
}

/// Change a byte where it lies, then put the modification time back.
fn edit_quietly(path: &Path, facts: &FileFacts) {
    let mut bytes = std::fs::read(path).unwrap();
    *bytes.last_mut().unwrap() ^= 1;
    std::fs::write(path, bytes).unwrap();
    put_modified_back(path, facts);
}

#[track_caller]
fn refused_as_changed(w: &World) {
    let result = w.replace();
    assert!(
        matches!(result, Err(SaveError::ChangedSinceChecked { .. })),
        "{result:?}"
    );
    assert_eq!(w.temporaries(), Vec::<PathBuf>::new());
}

#[test]
fn an_edit_that_puts_length_and_time_back_is_still_a_change() {
    let _no_starts = fault::no_program_starts();
    let w = World::new(&ONE);
    tick();
    edit_quietly(&w.names[0], &w.facts);
    let now = file_facts(&w.names[0]).unwrap();
    assert_eq!(
        (now.len, now.modified, now.identity),
        (w.facts.len, w.facts.modified, w.facts.identity),
        "only the change time may give it away"
    );
    assert_ne!(now.changed, w.facts.changed);
    let theirs = std::fs::read(&w.names[0]).unwrap();
    refused_as_changed(&w);
    assert_eq!(std::fs::read(&w.names[0]).unwrap(), theirs);
}

#[test]
fn the_apps_own_rename_or_permission_change_counts_too() {
    let _no_starts = fault::no_program_starts();
    // Renamed away and back.
    let w = World::new(&ONE);
    tick();
    let aside = w.root.join("library/a/aside");
    std::fs::rename(&w.names[0], &aside).unwrap();
    std::fs::rename(&aside, &w.names[0]).unwrap();
    refused_as_changed(&w);
    w.untouched_but_for_the_change_time();

    // Permissions set, even to what they were.
    let w = World::new(&ONE);
    tick();
    let permissions = std::fs::metadata(&w.names[0]).unwrap().permissions();
    std::fs::set_permissions(&w.names[0], permissions).unwrap();
    refused_as_changed(&w);

    // Tagged by the app.
    let w = World::new(&ONE);
    tick();
    crate::migration::edit_tags_with(&w.names[0], &w.settings(), None, |t| {
        t.set_comment("tagged")
    })
    .unwrap();
    refused_as_changed(&w);
}

#[test]
fn facts_without_a_change_time_replace_nothing() {
    let _no_starts = fault::no_program_starts();
    let w = World::new(&ONE);
    let facts = FileFacts {
        changed: None,
        ..w.facts
    };
    assert!(replace_with_checked(&w.names[0], &w.new, &facts, &w.settings(), None).is_err());
    w.untouched();
    // As stored by something that did not note it.
    let mut json = serde_json::to_value(w.facts).unwrap();
    json.as_object_mut().unwrap().remove("changed");
    assert_eq!(serde_json::from_value::<FileFacts>(json).unwrap(), facts);
}

#[test]
fn a_quiet_edit_made_while_replacing_is_left_in_place() {
    let _no_starts = fault::no_program_starts();
    for at in [Step::Reserved, Step::Verified, Step::Rename(0)] {
        let w = World::new(&ONE);
        let (name, facts) = (w.names[0].clone(), w.facts);
        tick();
        let result = fault::with(
            move |step| {
                if step == at {
                    edit_quietly(&name, &facts);
                }
                Ok(())
            },
            || w.replace(),
        )
        .unwrap();
        assert!(matches!(result, Err(SaveError::Changed { .. })), "{at:?}");
        assert_ne!(std::fs::read(&w.names[0]).unwrap(), NEW);
        assert_eq!(w.temporaries(), Vec::<PathBuf>::new());
    }
}

/// A try that renamed a name and put it back has moved the change time, so the
/// next one asks for the file to be checked again.
#[test]
fn after_a_try_that_was_undone_new_facts_are_needed() {
    let _no_starts = fault::no_program_starts();
    let w = World::new(&THREE);
    tick();
    let first = fault::with(
        |step| match step {
            Step::Rename(2) => Err(io::ErrorKind::TimedOut.into()),
            _ => Ok(()),
        },
        || w.replace(),
    )
    .unwrap();
    assert!(matches!(first, Err(SaveError::Io { .. })), "{first:?}");
    assert!(!w.one_file("undone"));
    refused_as_changed(&w);
    let facts = file_facts(&w.names[0]).unwrap();
    replace_with_checked(&w.names[0], &w.new, &facts, &w.settings(), None).unwrap();
    w.replaced();
}

// ============================================================
// Details that are not kept
// ============================================================

fn details_reported(w: &World) -> Vec<String> {
    let told = std::cell::RefCell::new(Vec::new());
    let tell = |warning: &SaveWarning| {
        if let SaveWarning::DetailNotKept { detail, .. } = warning {
            told.borrow_mut().push(detail.clone());
        }
    };
    let mut settings = w.settings();
    settings.on_warning = Some(&tell);
    let facts = file_facts(&w.names[0]).unwrap();
    replace_with_checked(&w.names[0], &w.new, &facts, &settings, None).unwrap();
    told.into_inner()
}

#[test]
fn only_details_the_old_file_had_are_reported() {
    let _no_starts = fault::no_program_starts();
    let w = World::new(&ONE);
    tick();
    let told = details_reported(&w);
    if cfg!(target_os = "macos") {
        // A creation date every file has; nothing else was there to lose.
        assert_eq!(told, ["the creation date"]);
    } else if cfg!(target_os = "linux") {
        assert_eq!(told, Vec::<String>::new());
    }
}

#[cfg(target_os = "macos")]
#[test]
fn an_access_list_and_flags_are_reported_where_there_were_some() {
    let w = World::new(&ONE);
    for (program, args) in [
        ("chmod", &["+a", "everyone allow read"][..]),
        ("chflags", &["hidden"][..]),
    ] {
        let mut command = Command::new(program);
        command.args(args).arg(&w.names[0]);
        let status = fault::starting_program(|| command.status()).unwrap();
        assert!(status.success(), "{program}");
    }
    let _no_starts = fault::no_program_starts();
    tick();
    let told = details_reported(&w);
    assert!(told.contains(&"the access list".into()), "{told:?}");
    assert!(told.iter().any(|d| d.contains("Hidden")), "{told:?}");
}

// ============================================================
// A process really killed
// ============================================================

const ROOT: &str = "MEEDYA_REPLACE_ROOT";
const STEP: &str = "MEEDYA_REPLACE_STEP";
const NAMED: &str = "MEEDYA_REPLACE_NAMES";
const TWO_STEP: &str = "MEEDYA_REPLACE_TWO_STEP";

/// The process to be killed: replaces, and waits at the chosen step.
#[test]
fn killed_replacer() {
    let Ok(root) = std::env::var(ROOT) else {
        return;
    };
    let root = PathBuf::from(root);
    let wanted: usize = std::env::var(STEP).unwrap().parse().unwrap();
    let names: usize = std::env::var(NAMED).unwrap().parse().unwrap();
    let two_step = std::env::var_os(TWO_STEP).is_some();
    let target = unique(&root, if names == 1 { ONE[0] } else { THREE[0] });
    let store = Store(root.join("store"));
    let facts = file_facts(&target).unwrap();
    let ready = root.join("ready");
    let mut seen = 0;
    fault::with(
        move |step| {
            if seen == wanted {
                // Renamed into place, so that it is never read half written.
                let part = ready.with_extension("part");
                std::fs::write(&part, format!("{step:?}")).unwrap();
                std::fs::rename(&part, &ready).unwrap();
                std::thread::sleep(Duration::from_secs(120));
            }
            seen += 1;
            match step {
                Step::Swap(_) if two_step => Err(io::ErrorKind::Unsupported.into()),
                _ => Ok(()),
            }
        },
        || {
            let settings = settings(&root, &store);
            replace_with_checked(
                &target,
                &root.join("private/new.m4a"),
                &facts,
                &settings,
                None,
            )
            .unwrap();
        },
    );
}

/// Run the replacer and kill it at step `step`. `None`: it has fewer steps.
fn kill_at(w: &World, step: usize, two_step: bool) -> Option<String> {
    let ready = w.root.join("ready");
    let mut command = Command::new(std::env::current_exe().unwrap());
    command
        .args([
            "--exact",
            "replace::tests::killed_replacer",
            "--test-threads=1",
        ])
        .env(ROOT, &w.root)
        .env(STEP, step.to_string())
        .env(NAMED, w.names.len().to_string())
        .envs(two_step.then_some((TWO_STEP, "1")))
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    // Not while a test that depends on file locks is running.
    let mut child = fault::starting_program(|| command.spawn()).unwrap();
    let started = Instant::now();
    loop {
        if ready.exists() {
            let at = std::fs::read_to_string(&ready).unwrap();
            // A real kill: nothing in the process runs again.
            child.kill().unwrap();
            child.wait().unwrap();
            return Some(at);
        }
        if let Some(status) = child.try_wait().unwrap() {
            assert!(status.success());
            return None;
        }
        assert!(started.elapsed() < Duration::from_secs(60), "no answer");
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn kill_everywhere(names: &[&str], two_step: bool) -> usize {
    kill_everywhere_holding(names, OLD.to_vec(), two_step)
}

fn kill_everywhere_holding(names: &[&str], old: Vec<u8>, two_step: bool) -> usize {
    let mut step = 0;
    loop {
        let w = World::holding(names, old.clone());
        let Some(at) = kill_at(&w, step, two_step) else {
            // It ran to its end.
            let _no_starts = fault::no_program_starts();
            w.replaced();
            break;
        };
        // Released before the next process is started.
        let _no_starts = fault::no_program_starts();
        let context = format!("{} names, two step {two_step}, killed at {at}", names.len());
        w.clean();
        for (_, result) in finish_interrupted_saves(&w.settings()).unwrap() {
            result.unwrap_or_else(|e| panic!("{context}: {e}"));
        }
        w.clean();
        recovered(&w, &context);
        step += 1;
    }
    step
}

#[test]
fn a_killed_replacement_leaves_a_whole_file() {
    for two_step in [false, true] {
        let steps = kill_everywhere(&ONE, two_step);
        assert!(steps >= 5, "{steps}");
    }
}

#[test]
fn a_killed_replacement_never_splits_the_names() {
    for two_step in [false, true] {
        let steps = kill_everywhere(&THREE, two_step);
        assert!(steps > 10, "{steps}");
    }
}

/// The case that once locked a file out: a file that no longer reads as media,
/// under several names, with the process killed while the copy was made.
/// Nothing is cleaned up before the repair is tried again.
#[test]
fn a_repair_killed_while_copying_can_simply_be_run_again() {
    // Which step that is.
    let copied = (0..)
        .find(|&step| {
            let w = World::holding(&THREE, cut_short());
            kill_at(&w, step, false).expect("the step exists") == "Copied"
        })
        .unwrap();
    let w = World::holding(&THREE, cut_short());
    assert_eq!(kill_at(&w, copied, false).as_deref(), Some("Copied"));
    let _no_starts = fault::no_program_starts();
    assert!(!w.temporaries().is_empty());
    w.replace().unwrap();
    assert!(w.one_file("run again"));
    // The old leftover is judged against a whole file now: a copy that matches
    // goes.
    w.clean();
    assert_eq!(w.temporaries(), Vec::<PathBuf>::new());
}

#[test]
fn a_killed_repair_of_an_unreadable_file_never_locks_it_out() {
    for two_step in [false, true] {
        let steps = kill_everywhere_holding(&THREE, cut_short(), two_step);
        assert!(steps > 10, "{steps}");
    }
}

// TEMPORARY: reports what Windows does to the change time. To be removed.
#[test]
fn zz_report_change_time_behaviour() {
    if !cfg!(windows) {
        return;
    }
    let _no_starts = fault::no_program_starts();
    let mut report = String::new();
    let mut case = |name: &str, act: &dyn Fn(&World)| {
        let w = World::new(&ONE);
        std::thread::sleep(Duration::from_millis(200));
        act(&w);
        let now = file_facts(&w.names[0]).unwrap();
        report.push_str(&format!(
            "\n{name}: changed moved={} len/mtime/id same={}",
            now.changed != w.facts.changed,
            (now.len, now.modified, now.identity)
                == (w.facts.len, w.facts.modified, w.facts.identity)
        ));
    };
    case("rename away and back", &|w| {
        let aside = w.root.join("library/a/aside");
        std::fs::rename(&w.names[0], &aside).unwrap();
        std::fs::rename(&aside, &w.names[0]).unwrap();
    });
    case("set the same permissions", &|w| {
        let p = std::fs::metadata(&w.names[0]).unwrap().permissions();
        std::fs::set_permissions(&w.names[0], p).unwrap();
    });
    case("read-only on and off", &|w| {
        let mut p = std::fs::metadata(&w.names[0]).unwrap().permissions();
        p.set_readonly(true);
        std::fs::set_permissions(&w.names[0], p.clone()).unwrap();
        #[allow(clippy::permissions_set_readonly_false)]
        p.set_readonly(false);
        std::fs::set_permissions(&w.names[0], p).unwrap();
    });
    case("new hard link", &|w| {
        std::fs::hard_link(&w.names[0], w.root.join("elsewhere/more")).unwrap();
    });
    case("write an extra data stream", &|w| {
        let mut stream = w.names[0].clone().into_os_string();
        stream.push(":note");
        std::fs::write(stream, b"x").unwrap();
    });
    case("edit in place, time put back", &|w| {
        edit_quietly(&w.names[0], &w.facts)
    });
    case("read only", &|w| {
        std::fs::read(&w.names[0]).unwrap();
    });
    // A write seen while the writer still has the file open.
    let w = World::new(&ONE);
    std::thread::sleep(Duration::from_millis(200));
    let mut open = std::fs::File::options()
        .write(true)
        .open(&w.names[0])
        .unwrap();
    std::io::Write::write_all(&mut open, b"Z").unwrap();
    let now = file_facts(&w.names[0]).unwrap();
    report.push_str(&format!(
        "\nwrite, handle still open: changed moved={} mtime moved={}",
        now.changed != w.facts.changed,
        now.modified != w.facts.modified
    ));
    drop(open);
    panic!("{report}");
}
