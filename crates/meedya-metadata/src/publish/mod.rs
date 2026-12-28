// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.
//
// Writing new files (SAFE-FILE-WRITING rule B, holding, and the drive limits
// L2 to L4). This is the one implementation every MeedyaSuite app uses; an
// app passes its settings in as plain values and keeps its own record store.
//
// What is here, step by step (see docs/API.md, "Writing new files"):
// 1. drive basics (`fsx`): rename without overwriting, shortcuts, cloud-only
//    files, free space, Trash;
// 2. records for multi-step writes (`write_journal`);
// 3. numbered names (`numbering`);
// 4. publishing one file (`one`);
// 5. reserving a name where the drive cannot publish without overwriting
//    (`reserve`).

pub use crate::fsx::{
    available_space, create_exclusive, flush_folder, identity_at, identity_of, is_cloud_only,
    is_network, link_kind, link_no_replace, lock_placeholder, rename_no_replace, trash_kind,
    LinkKind, NoReplace, TrashKind,
};

mod write_journal;
#[cfg(test)]
pub(crate) use write_journal::{FailingJournal, MemoryJournal};
pub use write_journal::{
    FileIdentity, HeldRecord, HoldMethod, HoldRecord, PublishRecord, ReserveRecord, WriteJournal,
    WriteRecord,
};

mod numbering;
pub use numbering::{first_free_number, numbered, numbered_side, side_suffix};

mod one;
mod settings;
pub use one::{publish_one, PublishError, PublishMethod, PublishedOne};
pub use settings::{DriveLimits, HoldPlace, HoldPlaceFn, PublishSettings, PublishWarning};

#[cfg(test)]
mod one_tests;

#[cfg(test)]
mod cleanup_kill_tests;
#[cfg(test)]
mod kill_tests;

mod expiry;
pub use expiry::{
    delete_held_now, expire_holds, new_file_unchanged, put_back, Confirmed, ExpiryReport,
    ExpirySettings, IncompleteHold, KeepWhy, Kept, PutBackError,
};

#[cfg(test)]
mod expiry_tests;

mod hold;
mod promote;
pub use promote::{promote_numbered, LeftWhy, PromoteReport, Promoted, Promotion};
#[cfg(test)]
mod promote_tests;

pub use hold::{replace_and_hold, HeldFile, HoldError, Replaced};

mod set;
pub use set::{
    discard_duplicate, publish_set, DuplicateOutcome, FileSet, NewFile, NumberedWhy, PublishedFile,
    PublishedSet, SkipReason, Skipped, Verdict,
};

#[cfg(test)]
mod hold_tests;
#[cfg(test)]
mod set_tests;

mod reserve;
pub use reserve::{recover_reservations, remove_placeholder_on_request, Recovery};

#[cfg(test)]
mod reserve_tests;

mod recover;
pub use recover::{
    has_recovered, recover_all, HoldRecovery, PublishRecovery, RecoveryProblem, RecoveryReport,
};

#[cfg(test)]
mod recover_tests;
