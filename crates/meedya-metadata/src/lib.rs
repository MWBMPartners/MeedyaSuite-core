// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License.
//
// meedya-metadata — Tag schemas, metadata read/write, TOML tag registry
// =====================================================================
//
// Provides a config-driven metadata tag system that maps API JSON fields
// to file-level metadata atoms. Two parallel surfaces co-exist:
//
// **Lofty-backed (extracted from MeedyaDL/MeedyaManager):**
// - `common_tags` — `CommonTag` enum + standard-namespace mapping.
// - `tag_io` — read/write via `lofty` (ID3v2 / Vorbis / MP4 ilst / APE / ...).
// - `tag_registry` — TOML-driven definitions (`TagDefinition`, `TagScope`).
// - `json_path` — dot-path extraction with array indexing.
//
// **The master tag list** is `tags.toml`; both surfaces read it. `names`
// holds the shared name constants, and `migration` holds the rule every
// MeedyaSuite app must follow for old tag names (see `docs/tags.md`).
//
// **mp4ameta-backed (sandbox / App Store safe — no subprocess spawning):**
// - `registry` — Tag definitions from `tags.toml`, JSON path extraction,
//   value type conversion. The `TAG_REGISTRY` static provides cached access.
// - `writer` — Writes registry-driven tags to M4A files, plus ISRC vendor
//   extraction and always-on local tags.
// - `codec_tags` — Codec-specific identification tags (lossless, Atmos,
//   binaural, downmix) and the `CodecKind` enum.
// - `playback_bounds` — User-supplied soft playback start/stop atoms,
//   honored by MeedyaSuite tools only.
// - identifier_types — cross-repo identifier-type registry (identifier_types.toml, #65).
//
// **Companion files:** `companion` reads and safely writes a small file beside
// a media file, on the same saving and publishing as everything else.
//
// **Checking new files:** `check` holds the results and retry rule every app
// shares; with the `ffmpeg` feature it also checks files by running the app's
// FFmpeg (see `docs/checking.md`).

// A failed save carries everything the app needs to report it; failures are
// rare, so their size does not matter.
#![allow(clippy::result_large_err)]

// Private: a file's access rules beyond its permission bits (access control
// lists), for the temporary copy a save is made on (see that file's top
// comment).
mod access_rules;
mod audio_check;
pub mod check;
pub mod codec_tags;
pub mod common_tags;
pub mod companion;
mod error;
mod fault;
mod fsx;
#[cfg(test)]
mod gap_tests;
mod hard_links;
// Private: reads a file's ID3v2 language (`TLAN`) frames straight from
// its bytes, for `tag_io` (see that file's top comment for why).
mod id3v2_language_frames;
pub mod identifier_types;
pub mod json_path;
mod leftovers;
mod lock;
mod media_check;
pub mod migration;
pub mod names;
mod platform;
pub mod playback_bounds;
pub mod publish;
pub mod registry;
mod replace;
mod safe_save;
mod save_settings;
pub mod tag_io;
pub mod tag_registry;
pub mod template;
pub mod writer;

pub use common_tags::{CommonTag, STANDARD_NAMESPACES};
pub use error::MetadataError;
pub use hard_links::{
    discard_interrupted_save, finish_interrupted_save, finish_interrupted_saves,
    force_finish_interrupted_save, Closed, Finished, LinkJournal, LinkRecord,
};
pub use identifier_types::{
    active_identifier_slugs, identifier_type, identifier_types, IdentifierScope, IdentifierStatus,
    IdentifierType, IdentifierValidation, IDENTIFIER_TYPES_TOML,
};
pub use json_path::{extract_json_value, normalise_utc_datetime, value_to_string};
pub use leftovers::{
    remove_leftover_save_files, remove_leftovers, set_machine_id, CleanupSettings, LeftoverKept,
    LeftoverReport, DEFAULT_CLEANUP_AGE, DEFAULT_NETWORK_CLEANUP_AGE,
};
pub use migration::{
    edit_tags, edit_tags_with, migrate_old_names_in_file, plan_migration, plan_removals,
    plan_writes, write_migrating, KeptReason, MigrationReport, MigrationRules, PlannedWrite,
    TagKey, TagSnapshot, TagValues,
};
pub use platform::{service_link_name, AppTag, Platform, PlatformItem};
pub use replace::{file_facts, replace_with_checked, FileFacts};
pub use safe_save::SaveError;
pub use save_settings::{
    after_failure, FailureClass, PendingRetry, RetrySettings, SaveFailure, SaveSettings,
    SaveWarning, WarnedStore,
};
pub use tag_io::{
    read_tags, save_tagged_file, save_with_change, save_with_typed_change, set_common_tag,
    write_acoustid_tags, write_registry_tags, write_registry_tags_with, write_replaygain_tags,
    write_tags, write_tags_with, ChangeError, TagMap,
};
pub use tag_registry::{
    AtomTarget, KnownAtom, KnownWrong, LocalTagDefinition, ReadAlias, TagDefinition, TagRegistry,
    TagScope, TagValueType,
};
pub use template::{TagSource, Template, TemplateError};
