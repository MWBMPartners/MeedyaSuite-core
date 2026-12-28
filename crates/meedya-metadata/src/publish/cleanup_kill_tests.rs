// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.
//
// Real processes are killed, then clean-up looks at what they left
// (SFW-X-02, X-06, X-08 and the rule that clean-up never removes the only good
// copy).

use std::path::PathBuf;
use std::time::Duration;

use super::kill_tests::{kill_at, kill_test, paths, set_up, survivors, Mode, Store, CONTENT};
use crate::fault;
use crate::leftovers::{
    remove_leftovers, set_machine_id, CleanupSettings, Kind, LeftoverKept, Scratch,
};

const ROOT: &str = "MEEDYA_PUBLISH_KILL_ROOT";
const MEDIA: &[u8] = include_bytes!("../../tests/fixtures/silence.m4a");

fn everything_now<'a>(store: &'a Store) -> CleanupSettings<'a> {
    CleanupSettings {
        older_than: Duration::ZERO,
        older_than_on_network: Duration::ZERO,
        write_journal: Some(store),
        ..CleanupSettings::default()
    }
}

/// After a process is killed at any step of publishing, clean-up (with no age
/// to wait) never takes the finished song out of existence.
#[test]
fn clean_up_after_a_killed_publish_never_removes_the_only_copy() {
    for (index, mode) in Mode::ALL.iter().enumerate() {
        for step in 0.. {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path();
            set_up(root);
            let (library, _, _) = paths(root);
            let Some(at) = kill_at(root, step, index) else {
                break;
            };
            let store = Store(root.join("store"));
            let folders = [library, root.join("staging")];
            let report = remove_leftovers(&folders, &everything_now(&store));
            assert!(
                !survivors(root).is_empty(),
                "{mode:?} killed at step {step} ({at}): clean-up removed the only copy: {report:?}"
            );
            // A second clean-up changes nothing more.
            let again = remove_leftovers(&folders, &everything_now(&store));
            assert!(again.removed.is_empty(), "{mode:?} step {step}: {again:?}");
            let _ = CONTENT;
        }
    }
}

/// The first app: makes a partial copy of a new file under its own temporary
/// name and waits to be killed, as a process killed in the middle of a copy.
#[test]
fn killed_holder_of_a_new_file_copy() {
    let Ok(root) = std::env::var(ROOT) else {
        return;
    };
    let root = PathBuf::from(root);
    set_machine_id("kill-machine");
    let library = root.join("library");
    let scratch = Scratch::new(&library, Kind::New, std::ffi::OsStr::new("01 Song.m4a")).unwrap();
    std::fs::write(scratch.path(), &MEDIA[..MEDIA.len() / 2]).unwrap();
    let ready = root.join("ready");
    let part = ready.with_extension("part");
    std::fs::write(&part, scratch.path().display().to_string()).unwrap();
    std::fs::rename(&part, &ready).unwrap();
    std::thread::sleep(Duration::from_secs(120));
    drop(scratch);
}

#[test]
fn a_killed_process_leaves_an_owner_record_that_shows_it_ended() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    set_up(root);
    let (library, ..) = paths(root);
    // The intact file the copy belongs to.
    std::fs::write(library.join("01 Song.m4a"), MEDIA).unwrap();
    let at = kill_test(
        "publish::cleanup_kill_tests::killed_holder_of_a_new_file_copy",
        root,
        0,
        0,
    )
    .expect("the holder ran");
    let temporary = PathBuf::from(at);
    assert!(temporary.exists());

    let store = Store(root.join("store"));
    fault::play_network_drive(Some(true));
    let waiting = CleanupSettings {
        older_than: Duration::ZERO,
        older_than_on_network: Duration::from_secs(7 * 24 * 3600),
        machine_id: Some("another-machine".into()),
        write_journal: Some(&store),
        ..CleanupSettings::default()
    };
    // Another machine cannot know the process has ended: seven days.
    let report = remove_leftovers(std::slice::from_ref(&library), &waiting);
    assert_eq!(
        report.kept.iter().map(|(_, why)| why).collect::<Vec<_>>(),
        [&LeftoverKept::WaitingOnNetworkDrive],
        "{report:?}"
    );
    assert!(temporary.exists());
    // This machine can: the ordinary age applies, and the half copy of an
    // intact file goes (SFW-X-02, X-06).
    let here = CleanupSettings {
        machine_id: Some("kill-machine".into()),
        ..waiting
    };
    let report = remove_leftovers(std::slice::from_ref(&library), &here);
    assert!(report.removed.contains(&temporary), "{report:?}");
    assert_eq!(std::fs::read(library.join("01 Song.m4a")).unwrap(), MEDIA);
    fault::play_network_drive(None);
}
