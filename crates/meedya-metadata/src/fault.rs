// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.
//
// Places in a save where this crate's own tests can make something go wrong:
// an error, another program's action, or a crash. Outside tests every call
// does nothing.

#[cfg(not(test))]
use std::io;

/// A point reached during a save. Numbers count the file's names from 0.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Step {
    /// A companion file has been looked at by name and is about to be opened
    /// for replacing.
    Named,
    /// A companion file has been checked for the last time before it is
    /// copied (from the handle already open).
    Copying,
    /// A companion file's content has been compared; its name, details and
    /// link count are about to be looked at again.
    Hashed,
    /// The temporary name is reserved; nothing has been copied.
    Reserved,
    /// The copy is made.
    Copied,
    /// The copy is changed.
    Changed,
    /// About to give the copy the original's details.
    Details,
    /// The copy is verified and flushed.
    Verified,
    /// All names of a hard-linked file are found.
    Found,
    /// The record is stored.
    Recorded,
    /// About to link the new file beside a name.
    Link(usize),
    /// About to check and rename over a name.
    Rename(usize),
    /// About to swap the new file in over a name in one step.
    Swap(usize),
    /// A name is moved aside, the first of two steps.
    Aside(usize),
    /// A name now holds the new file.
    Renamed(usize),
    /// About to put the old file back on a name.
    Restore(usize),
    /// Every name is replaced; temporaries are still there.
    Swapped,
    /// Temporaries are gone; the record is still stored.
    Tidied,
    /// A new file's data is flushed to the drive.
    FileFlushed,
    /// A new file is flushed and about to be given its final name.
    Publish,
    /// A new file has its final name; the folder is not yet flushed.
    Published,
    /// The folder is flushed after a new file was given its final name.
    FolderFlushed,
    /// The intention to reserve a final name is recorded.
    Intended,
    /// The empty placeholder exists, unlocked and unrecorded.
    PlaceholderMade,
    /// The placeholder is locked, still unrecorded.
    PlaceholderLocked,
    /// The placeholder's identity is recorded.
    PlaceholderRecorded,
    /// The last check found the placeholder still ours and empty.
    PlaceholderChecked,
    /// A new file on another drive is copied beside its final name, not yet
    /// compared with the source.
    CrossCopied,
    /// A replaced original has a name in the hold folder; the new file is not
    /// yet in its place.
    HoldMade,
    /// The original was renamed into the hold folder; the final name is absent.
    HoldRenamed,
    /// The new file has replaced the original; the hold is not yet marked
    /// complete.
    Replaced,
    /// A held original was written back to its name (undoing a promotion),
    /// not yet flushed.
    CopiedBack,
}

#[cfg(not(test))]
pub(crate) fn at(_step: Step) -> io::Result<()> {
    Ok(())
}

#[cfg(not(test))]
pub(crate) fn crashed() -> bool {
    false
}

#[cfg(not(test))]
pub(crate) fn links_unknown() -> bool {
    false
}

#[cfg(not(test))]
pub(crate) fn locks_unsupported() -> bool {
    false
}

#[cfg(not(test))]
pub(crate) fn drive_tag() -> String {
    String::new()
}

#[cfg(not(test))]
pub(crate) fn no_replace_unsupported() -> bool {
    false
}

#[cfg(not(test))]
pub(crate) fn hard_links_unsupported() -> bool {
    false
}

#[cfg(not(test))]
pub(crate) fn exclusive_create_unsupported() -> bool {
    false
}

#[cfg(not(test))]
pub(crate) fn other_drive() -> bool {
    false
}

#[cfg(not(test))]
pub(crate) fn network_drive() -> Option<bool> {
    None
}

#[cfg(not(test))]
pub(crate) fn cloud_only() -> bool {
    false
}

#[cfg(not(test))]
pub(crate) fn coarse_times() -> bool {
    false
}

#[cfg(not(test))]
pub(crate) fn reparse_point() -> bool {
    false
}

#[cfg(not(test))]
pub(crate) fn free_space() -> Option<u64> {
    None
}

#[cfg(test)]
pub(crate) use test::{
    at, cloud_only, coarse_times, crash, crashed, drive_tag, exclusive_create_unsupported,
    free_space, hard_links_unsupported, hide_link_counts, links_unknown, locks_unsupported,
    network_drive, no_program_starts, no_replace_unsupported, other_drive, play_cloud_only,
    play_coarse_times, play_free_space, play_network_drive, play_other_drive, play_reparse_point,
    refuse_exclusive_create, refuse_hard_links, refuse_locks, refuse_no_replace, reparse_point,
    starting_program, with, NoProgramStarts,
};

#[cfg(test)]
mod test {
    use super::Step;
    use std::cell::{Cell, RefCell};
    use std::io;
    use std::sync::{Condvar, Mutex, MutexGuard};

    type Hook = Box<dyn FnMut(Step) -> io::Result<()>>;

    thread_local! {
        static HOOK: RefCell<Option<Hook>> = const { RefCell::new(None) };
        static CRASHED: Cell<bool> = const { Cell::new(false) };
        static HIDDEN: Cell<bool> = const { Cell::new(false) };
        static NO_LOCKS: Cell<bool> = const { Cell::new(false) };
        static NO_REPLACE: Cell<bool> = const { Cell::new(false) };
        static NO_LINKS: Cell<bool> = const { Cell::new(false) };
        static NO_EXCLUSIVE: Cell<bool> = const { Cell::new(false) };
        static OTHER_DRIVE: Cell<bool> = const { Cell::new(false) };
        static NETWORK: Cell<Option<bool>> = const { Cell::new(None) };
        static CLOUD_ONLY: Cell<bool> = const { Cell::new(false) };
        static COARSE_TIMES: Cell<bool> = const { Cell::new(false) };
        static REPARSE_POINT: Cell<bool> = const { Cell::new(false) };
        static FREE_SPACE: Cell<Option<u64>> = const { Cell::new(None) };
    }

    /// Program starts that are going on, and tests holding them off.
    static PROGRAMS: (Mutex<(usize, bool)>, Condvar) = (Mutex::new((0, false)), Condvar::new());

    fn programs() -> MutexGuard<'static, (usize, bool)> {
        PROGRAMS.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// While one is held, no test in this process starts a program.
    ///
    /// A program being started holds a copy of every open file for a moment,
    /// file locks included, so a lock a test has just released can still look
    /// held. A test that depends on that holds one of these.
    pub(crate) struct NoProgramStarts(());

    pub(crate) fn no_program_starts() -> NoProgramStarts {
        let mut state = programs();
        while state.1 {
            state = PROGRAMS.1.wait(state).unwrap_or_else(|e| e.into_inner());
        }
        state.0 += 1;
        NoProgramStarts(())
    }

    impl Drop for NoProgramStarts {
        fn drop(&mut self) {
            programs().0 -= 1;
            PROGRAMS.1.notify_all();
        }
    }

    /// Start a program once nothing holds starts off. `start` returns when the
    /// program is running, and so no longer holds this process's files. Never
    /// call it while holding [`NoProgramStarts`]: it would wait for ever.
    pub(crate) fn starting_program<T>(start: impl FnOnce() -> T) -> T {
        let mut state = programs();
        // Holders are not made to wait for a start that has not begun, so a
        // test may hold more than one.
        while state.0 > 0 || state.1 {
            state = PROGRAMS.1.wait(state).unwrap_or_else(|e| e.into_inner());
        }
        state.1 = true;
        drop(state);
        let started = std::panic::catch_unwind(std::panic::AssertUnwindSafe(start));
        programs().1 = false;
        PROGRAMS.1.notify_all();
        started.unwrap_or_else(|payload| std::panic::resume_unwind(payload))
    }

    /// The payload of a simulated crash.
    pub(crate) struct Crash;

    pub(crate) fn at(step: Step) -> io::Result<()> {
        HOOK.with(|hook| match hook.borrow_mut().as_mut() {
            Some(hook) => hook(step),
            None => Ok(()),
        })
    }

    pub(crate) fn crashed() -> bool {
        CRASHED.with(Cell::get)
    }

    /// Whether to behave as a drive that cannot count a file's names.
    pub(crate) fn links_unknown() -> bool {
        HIDDEN.with(Cell::get)
    }

    /// Whether to behave as a drive that cannot lock files.
    pub(crate) fn locks_unsupported() -> bool {
        NO_LOCKS.with(Cell::get)
    }

    pub(crate) fn refuse_locks(refuse: bool) {
        NO_LOCKS.with(|c| c.set(refuse));
    }

    /// Whether to behave as a drive that cannot rename without overwriting.
    pub(crate) fn no_replace_unsupported() -> bool {
        NO_REPLACE.with(Cell::get)
    }

    pub(crate) fn refuse_no_replace(refuse: bool) {
        NO_REPLACE.with(|c| c.set(refuse));
    }

    /// Whether to behave as a drive that cannot hold hard links.
    pub(crate) fn hard_links_unsupported() -> bool {
        NO_LINKS.with(Cell::get)
    }

    pub(crate) fn refuse_hard_links(refuse: bool) {
        NO_LINKS.with(|c| c.set(refuse));
    }

    /// Whether to behave as a drive that cannot create a file exclusively.
    pub(crate) fn exclusive_create_unsupported() -> bool {
        NO_EXCLUSIVE.with(Cell::get)
    }

    pub(crate) fn refuse_exclusive_create(refuse: bool) {
        NO_EXCLUSIVE.with(|c| c.set(refuse));
    }

    /// Whether to behave as if a new file's source were on another drive.
    pub(crate) fn other_drive() -> bool {
        OTHER_DRIVE.with(Cell::get)
    }

    pub(crate) fn play_other_drive(on: bool) {
        OTHER_DRIVE.with(|c| c.set(on));
    }

    /// Whether to behave as if every drive were a network drive (`Some(true)`)
    /// or a local one (`Some(false)`) in clean-up.
    pub(crate) fn network_drive() -> Option<bool> {
        NETWORK.with(Cell::get)
    }

    pub(crate) fn play_network_drive(on: Option<bool>) {
        NETWORK.with(|c| c.set(on));
    }

    /// Behave as if every file were held only by an online service.
    pub(crate) fn cloud_only() -> bool {
        CLOUD_ONLY.with(Cell::get)
    }

    pub(crate) fn play_cloud_only(on: bool) {
        CLOUD_ONLY.with(|c| c.set(on));
    }

    /// Behave as a drive that keeps no change time.
    pub(crate) fn coarse_times() -> bool {
        COARSE_TIMES.with(Cell::get)
    }

    pub(crate) fn play_coarse_times(on: bool) {
        COARSE_TIMES.with(|c| c.set(on));
    }

    /// Behave as if every file were a Windows reparse point of a kind that
    /// is not a link (an online drive's placeholder, say).
    pub(crate) fn reparse_point() -> bool {
        REPARSE_POINT.with(Cell::get)
    }

    pub(crate) fn play_reparse_point(on: bool) {
        REPARSE_POINT.with(|c| c.set(on));
    }

    /// Behave as if only this many bytes were free.
    pub(crate) fn free_space() -> Option<u64> {
        FREE_SPACE.with(Cell::get)
    }

    pub(crate) fn play_free_space(bytes: Option<u64>) {
        FREE_SPACE.with(|c| c.set(bytes));
    }

    /// Keeps "once per drive" apart between tests.
    pub(crate) fn drive_tag() -> String {
        format!("{:?}", std::thread::current().id())
    }

    pub(crate) fn hide_link_counts(hide: bool) {
        HIDDEN.with(|h| h.set(hide));
    }

    /// Stop here, as a killed process would.
    pub(crate) fn crash() -> ! {
        CRASHED.with(|c| c.set(true));
        std::panic::resume_unwind(Box::new(Crash))
    }

    /// Run `work` with `hook` called at every step. `None`: it "crashed".
    pub(crate) fn with<T>(
        hook: impl FnMut(Step) -> io::Result<()> + 'static,
        work: impl FnOnce() -> T,
    ) -> Option<T> {
        HOOK.with(|h| *h.borrow_mut() = Some(Box::new(hook)));
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(work));
        HOOK.with(|h| *h.borrow_mut() = None);
        CRASHED.with(|c| c.set(false));
        match result {
            Ok(value) => Some(value),
            Err(payload) if payload.is::<Crash>() => None,
            Err(payload) => std::panic::resume_unwind(payload),
        }
    }
}
