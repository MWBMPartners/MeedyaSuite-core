// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.
//
// Tests of publishing a set: SFW-B-03 to B-06, B-10 to B-12, B-14, C-05, G-02
// (not allowed), G-11, L-04 and L-08, and a real killed process in the middle
// of a set.

use std::path::{Path, PathBuf};

use super::kill_tests::{kill_test, set_up_dirs, Mode, Store};
use super::one::PublishError;
use super::set::*;
use super::settings::PublishSettings;
use crate::fault::{self, Step};

struct Fixture {
    dir: tempfile::TempDir,
    library: PathBuf,
    staging: PathBuf,
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let library = dir.path().join("library");
    let staging = dir.path().join("staging");
    std::fs::create_dir_all(&library).unwrap();
    std::fs::create_dir_all(&staging).unwrap();
    Fixture {
        dir,
        library,
        staging,
    }
}

impl Fixture {
    fn media(&self, verdict: Verdict) -> NewFile {
        std::fs::write(self.staging.join("a.m4a"), b"new song").unwrap();
        NewFile::new(
            self.staging.join("a.m4a"),
            self.library.join("01 Song.m4a"),
            verdict,
        )
    }
    fn side(&self, temp: &str, name: &str, verdict: Verdict) -> NewFile {
        std::fs::write(self.staging.join(temp), format!("new {name}")).unwrap();
        NewFile::new(self.staging.join(temp), self.library.join(name), verdict)
    }
    fn names(&self) -> Vec<String> {
        let mut v: Vec<String> = std::fs::read_dir(&self.library)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        v.sort();
        v
    }
    fn read(&self, name: &str) -> String {
        std::fs::read_to_string(self.library.join(name)).unwrap()
    }
}

fn set(f: &Fixture, media: Verdict) -> FileSet {
    FileSet::with_media(f.media(media))
        .side(f.side("a.ttml", "01 Song.ttml", Verdict::Passed))
        .side(f.side("a.en.lrc", "01 Song.en.lrc", Verdict::Passed))
}

#[test]
fn free_names_are_published_media_first_under_their_real_names() {
    let f = fixture();
    let out = publish_set(&set(&f, Verdict::Passed), &PublishSettings::default()).unwrap();
    assert_eq!(out.number, None);
    assert!(out.why.is_empty());
    assert_eq!(f.names(), ["01 Song.en.lrc", "01 Song.m4a", "01 Song.ttml"]);
    // Media first (SFW-B-05).
    assert_eq!(out.published[0].final_name, f.library.join("01 Song.m4a"));
    assert_eq!(out.published.len(), 3);
}

/// SFW-B-03: a name is taken; the existing file is untouched, the new set is
/// numbered, and why is reported.
#[test]
fn a_taken_name_numbers_the_whole_set_and_changes_nothing_else() {
    let f = fixture();
    std::fs::write(f.library.join("01 Song.m4a"), "old").unwrap();
    let out = publish_set(&set(&f, Verdict::Passed), &PublishSettings::default()).unwrap();
    assert_eq!(out.number, Some(2));
    assert!(matches!(out.why[0], NumberedWhy::NameTaken { .. }));
    assert_eq!(f.read("01 Song.m4a"), "old");
    assert_eq!(f.read("01 Song (2).m4a"), "new song");
    assert_eq!(f.read("01 Song (2).en.lrc"), "new 01 Song.en.lrc");
    assert_eq!(f.read("01 Song (2).ttml"), "new 01 Song.ttml");
}

/// SFW-B-10 and B-11: the first number is taken for one side file only.
#[test]
fn the_number_is_free_for_the_media_file_and_every_side_file() {
    let f = fixture();
    std::fs::write(f.library.join("01 Song.m4a"), "old").unwrap();
    std::fs::write(f.library.join("01 Song (2).m4a"), "old2").unwrap();
    std::fs::write(f.library.join("01 Song (3).en.lrc"), "old3").unwrap();
    let out = publish_set(&set(&f, Verdict::Passed), &PublishSettings::default()).unwrap();
    assert_eq!(out.number, Some(4));
    assert_eq!(f.read("01 Song (3).en.lrc"), "old3");
    assert_eq!(f.read("01 Song (4).m4a"), "new song");
}

/// SFW-B-12: the media name is free but a different file holds a side name.
#[test]
fn a_taken_side_name_numbers_the_whole_set() {
    let f = fixture();
    std::fs::write(f.library.join("01 Song.ttml"), "someone else's").unwrap();
    let out = publish_set(&set(&f, Verdict::Passed), &PublishSettings::default()).unwrap();
    assert_eq!(out.number, Some(2));
    assert!(!f.library.join("01 Song.m4a").exists());
    assert_eq!(f.read("01 Song.ttml"), "someone else's");
    assert_eq!(f.read("01 Song (2).m4a"), "new song");
}

/// SFW-B-13 (overwriting off): a side file added later beside a different one.
#[test]
fn a_side_file_added_later_takes_the_next_number_when_its_name_is_taken() {
    let f = fixture();
    std::fs::write(f.library.join("01 Song.m4a"), "song").unwrap();
    std::fs::write(f.library.join("01 Song.ttml"), "first lyrics").unwrap();
    let new = FileSet::sides_only(f.library.join("01 Song.m4a")).side(f.side(
        "b.ttml",
        "01 Song.ttml",
        Verdict::Passed,
    ));
    let out = publish_set(&new, &PublishSettings::default()).unwrap();
    assert_eq!(f.read("01 Song.ttml"), "first lyrics");
    assert_eq!(f.read("01 Song (2).ttml"), "new 01 Song.ttml");
    assert_eq!(out.number, Some(2));
}

/// SFW-B-04 and B-06: a failed media file publishes nothing, companions too.
#[test]
fn a_failed_media_file_publishes_nothing_of_the_set() {
    let f = fixture();
    let out = publish_set(
        &set(
            &f,
            Verdict::Failed {
                reason: "damaged".into(),
            },
        ),
        &PublishSettings::default(),
    )
    .unwrap();
    assert!(out.published.is_empty());
    assert_eq!(out.skipped.len(), 3);
    assert!(f.names().is_empty());
    // The sources are all kept.
    assert!(f.staging.join("a.m4a").exists());
    assert!(f.staging.join("a.ttml").exists());
}

#[test]
fn a_failed_side_file_is_left_out_and_the_rest_published() {
    let f = fixture();
    let s = FileSet::with_media(f.media(Verdict::Passed))
        .side(f.side(
            "a.ttml",
            "01 Song.ttml",
            Verdict::Failed {
                reason: "bad".into(),
            },
        ))
        .side(f.side("a.lrc", "01 Song.lrc", Verdict::Passed));
    let out = publish_set(&s, &PublishSettings::default()).unwrap();
    assert_eq!(f.names(), ["01 Song.lrc", "01 Song.m4a"]);
    assert_eq!(out.skipped.len(), 1);
}

/// SFW-C-05: not fully checked; name free, then taken.
#[test]
fn a_file_not_fully_checked_is_published_when_free_and_numbered_when_taken() {
    let f = fixture();
    let unchecked = Verdict::NotFullyChecked {
        reason: "no FFmpeg".into(),
    };
    let out = publish_set(&set(&f, unchecked.clone()), &PublishSettings::default()).unwrap();
    assert_eq!(out.number, None);
    assert_eq!(out.published[0].verdict, unchecked);
    assert_eq!(f.read("01 Song.m4a"), "new song");

    let out = publish_set(&set(&f, unchecked), &PublishSettings::default()).unwrap();
    assert_eq!(out.number, Some(2));
    assert!(matches!(out.why[0], NumberedWhy::NotFullyChecked { .. }));
    assert_eq!(f.read("01 Song.m4a"), "new song");
}

/// A name taken just before publishing moves the set to the next number, and
/// what was already published goes back to its temporary name first.
#[test]
fn a_side_name_taken_meanwhile_moves_the_whole_set_on() {
    let f = fixture();
    let s = set(&f, Verdict::Passed);
    let (lib, mut publishes) = (f.library.clone(), 0);
    let out = fault::with(
        move |step| {
            if step == Step::Publish {
                publishes += 1;
                // Just before the first side file is published.
                if publishes == 2 {
                    std::fs::write(lib.join("01 Song.ttml"), "appeared").unwrap();
                }
            }
            Ok(())
        },
        || publish_set(&s, &PublishSettings::default()).unwrap(),
    )
    .unwrap();
    assert_eq!(out.number, Some(2));
    assert!(out
        .why
        .iter()
        .any(|w| matches!(w, NumberedWhy::TakenMeanwhile { .. })));
    assert_eq!(f.read("01 Song.ttml"), "appeared");
    assert!(!f.library.join("01 Song.m4a").exists(), "given back");
    assert_eq!(f.read("01 Song (2).m4a"), "new song");
    assert_eq!(f.read("01 Song (2).ttml"), "new 01 Song.ttml");
}

/// SFW-G-02 (overwriting not allowed): nothing is written through a shortcut.
#[cfg(unix)]
#[test]
fn a_shortcut_at_the_name_is_kept_and_the_set_is_numbered() {
    let f = fixture();
    let target = f.dir.path().join("elsewhere.m4a");
    std::fs::write(&target, "target").unwrap();
    std::os::unix::fs::symlink(&target, f.library.join("01 Song.m4a")).unwrap();
    let out = publish_set(&set(&f, Verdict::Passed), &PublishSettings::default()).unwrap();
    assert!(matches!(out.why[0], NumberedWhy::Shortcut { .. }));
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "target");
    assert_eq!(f.read("01 Song (2).m4a"), "new song");
}

#[test]
fn a_side_file_not_named_after_its_media_file_is_refused() {
    let f = fixture();
    let s = FileSet::with_media(f.media(Verdict::Passed)).side(f.side(
        "x",
        "Other.ttml",
        Verdict::Passed,
    ));
    assert!(matches!(
        publish_set(&s, &PublishSettings::default()),
        Err(PublishError::Refused { .. })
    ));
    assert!(f.names().is_empty());
}

/// SFW-L-04 / L-08: where publishing is refused the whole set is kept.
#[test]
fn where_publishing_is_refused_nothing_of_the_set_is_published() {
    let f = fixture();
    let s = set(&f, Verdict::Passed);
    fault::refuse_no_replace(true);
    fault::refuse_hard_links(true);
    fault::refuse_exclusive_create(true);
    let out = publish_set(&s, &PublishSettings::default());
    fault::refuse_no_replace(false);
    fault::refuse_hard_links(false);
    fault::refuse_exclusive_create(false);
    assert!(matches!(out, Err(PublishError::Refused { .. })));
    assert!(f.names().is_empty());
    assert!(f.staging.join("a.m4a").exists());
}

/// SFW-B-14.
#[test]
fn a_true_duplicate_is_discarded_only_when_the_existing_file_passed() {
    let f = fixture();
    let new = f.media(Verdict::Passed);
    let existing = f.library.join("01 Song.m4a");
    // Missing.
    assert!(matches!(
        discard_duplicate(&new, &existing, &Verdict::Passed).unwrap(),
        DuplicateOutcome::KeptBoth { .. }
    ));
    std::fs::write(&existing, "old").unwrap();
    // Damaged and unchecked.
    for v in [
        Verdict::Failed { reason: "x".into() },
        Verdict::NotFullyChecked { reason: "x".into() },
    ] {
        assert!(matches!(
            discard_duplicate(&new, &existing, &v).unwrap(),
            DuplicateOutcome::KeptBoth { .. }
        ));
        assert!(new.temp.exists());
    }
    assert_eq!(
        discard_duplicate(&new, &existing, &Verdict::Passed).unwrap(),
        DuplicateOutcome::Discarded
    );
    assert!(!new.temp.exists());
    assert_eq!(std::fs::read_to_string(existing).unwrap(), "old");
}

// ---- A real process killed in the middle of a set ----

const ROOT: &str = "MEEDYA_PUBLISH_KILL_ROOT";
const STEP: &str = "MEEDYA_PUBLISH_KILL_STEP";
const MODE: &str = "MEEDYA_PUBLISH_KILL_MODE";

fn kill_paths(root: &Path) -> (PathBuf, PathBuf) {
    (root.join("library"), root.join("staging"))
}

fn kill_set(root: &Path, stems: &str) -> FileSet {
    let (library, staging) = kill_paths(root);
    FileSet::with_media(NewFile::new(
        staging.join("a.m4a"),
        library.join(format!("{stems}.m4a")),
        Verdict::Passed,
    ))
    .side(NewFile::new(
        staging.join("a.ttml"),
        library.join(format!("{stems}.ttml")),
        Verdict::Passed,
    ))
}

/// The first app: publishes a set and, at the chosen step, waits to be killed.
#[test]
fn killed_publish_set() {
    let Ok(root) = std::env::var(ROOT) else {
        return;
    };
    let root = PathBuf::from(root);
    let wanted: usize = std::env::var(STEP).unwrap().parse().unwrap();
    let mode = Mode::ALL[std::env::var(MODE).unwrap().parse::<usize>().unwrap()];
    let store = Store(root.join("store"));
    let ready = root.join("ready");
    let mut seen = 0;
    mode.start();
    fault::with(
        move |step| {
            if seen == wanted {
                let part = ready.with_extension("part");
                std::fs::write(&part, format!("{step:?}")).unwrap();
                std::fs::rename(&part, &ready).unwrap();
                std::thread::sleep(std::time::Duration::from_secs(120));
            }
            seen += 1;
            Ok(())
        },
        || {
            let settings = PublishSettings {
                journal: Some(&store),
                ..Default::default()
            };
            let _ = publish_set(&kill_set(&root, "01 Song"), &settings);
        },
    );
}

#[test]
fn a_killed_set_never_leaves_a_partial_file_and_never_loses_a_song() {
    for (index, mode) in [Mode::Rename, Mode::Link, Mode::Cross].iter().enumerate() {
        let index = Mode::ALL.iter().position(|m| m == mode).unwrap_or(index);
        for step in 0.. {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path();
            set_up_dirs(root);
            // A different file already holds the side name: the set is
            // numbered, so every step of numbering is killed too.
            let (library, _) = kill_paths(root);
            std::fs::write(library.join("01 Song.ttml"), "someone else's").unwrap();
            let Some(at) = kill_test("publish::set_tests::killed_publish_set", root, step, index)
            else {
                break;
            };
            let label = format!("{mode:?} killed at step {step} ({at})");
            // Every final name holds a whole file.
            for entry in std::fs::read_dir(&library).unwrap() {
                let path = entry.unwrap().path();
                // Our own temporary names are not final names.
                if path
                    .file_name()
                    .unwrap()
                    .to_string_lossy()
                    .starts_with(".meedya-")
                {
                    continue;
                }
                let bytes = std::fs::read(&path).unwrap();
                assert!(
                    bytes == b"someone else's"
                        || bytes == super::kill_tests::CONTENT
                        || bytes == b"new lyrics",
                    "{label}: {} is partial",
                    path.display()
                );
            }
            // The other program's file is untouched.
            assert_eq!(
                std::fs::read(library.join("01 Song.ttml")).unwrap(),
                b"someone else's",
                "{label}"
            );
            // The song is somewhere, and so are the lyrics.
            let somewhere = |content: &[u8]| {
                let mut found = false;
                for dir in ["library", "staging"] {
                    for e in std::fs::read_dir(root.join(dir)).unwrap() {
                        found |= std::fs::read(e.unwrap().path()).is_ok_and(|b| b == content);
                    }
                }
                found
            };
            assert!(somewhere(super::kill_tests::CONTENT), "{label}");
            assert!(somewhere(b"new lyrics"), "{label}");
        }
    }
}
