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
    /// The temporary name is reserved; nothing has been copied.
    Reserved,
    /// The copy is made.
    Copied,
    /// The copy is changed.
    Changed,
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

#[cfg(test)]
pub(crate) use test::{at, crash, crashed, hide_link_counts, links_unknown, with};

#[cfg(test)]
mod test {
    use super::Step;
    use std::cell::{Cell, RefCell};
    use std::io;

    type Hook = Box<dyn FnMut(Step) -> io::Result<()>>;

    thread_local! {
        static HOOK: RefCell<Option<Hook>> = const { RefCell::new(None) };
        static CRASHED: Cell<bool> = const { Cell::new(false) };
        static HIDDEN: Cell<bool> = const { Cell::new(false) };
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
