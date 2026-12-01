# MeedyaSuite-core — Internal API Specification

> **Audience**: developers of partner apps (MeedyaDL, MeedyaConverter, MeedyaManager, MeedyaPlayer, MeedyaDB) integrating with `MeedyaSuite-core`.
>
> **Scope**: the public API surface of every crate in the workspace — what to import, what types to expect, how the crates compose. This document is the curated, human-readable reference; the exhaustive auto-generated reference is `cargo doc --workspace --no-deps --open`.
>
> **This is not a Swagger/OpenAPI spec.** `MeedyaSuite-core` is a Rust library workspace, not a web service. There are no HTTP endpoints. If you need an HTTP-shaped contract, build one in your downstream app on top of these crates.
>
> **Last refreshed**: 2026-11-30 (issue #125: new-file checking and replacing a damaged file, 0.3.0; before it #115: master tag list, schema 2, old-name migration; only the `meedya-metadata` and `meedya-core` sections were re-checked). See the [maintenance section](#maintenance) for how this stays in sync with the code.

---

## Table of Contents

- [Workspace overview](#workspace-overview)
- [Crate APIs](#crate-apis)
  - [`meedya-codecs`](#meedya-codecs)
  - [`meedya-core`](#meedya-core)
  - [`meedya-db`](#meedya-db)
  - [`meedya-fingerprint`](#meedya-fingerprint)
  - [`meedya-library-import`](#meedya-library-import)
  - [`meedya-lyrics`](#meedya-lyrics)
  - [`meedya-metadata`](#meedya-metadata)
  - [`meedya-providers`](#meedya-providers)
  - [`meedya-tags-extended`](#meedya-tags-extended)
- [Common workflows](#common-workflows)
- [Stability and versioning](#stability-and-versioning)
- [Consumption by language](#consumption-by-language)
- [Maintenance](#maintenance)

---

## Workspace overview

All crates are workspace members at `crates/<name>/`. Edition 2021, MIT licensed.

| Crate | Public modules | Tests | Stability |
|---|---|---|---|
| `meedya-codecs` | `audio_codec`, `channel_config`, `classify`, `container`, `ffprobe`, `hdr`, `mediainfo`, `registry`, `spatial`, `spatial_type`, `subtitle_codec`, `tool_path`, `video_codec` | 47 | Stable for partner-app consumption |
| `meedya-core` | (facade re-exports only — `tags-extended` and `library-import` now included) | 0 | Stable |
| `meedya-db` | `client`, `export`, `models` | 3 | Foundation stable; specific endpoints may evolve |
| `meedya-fingerprint` | `acoustid`, `replaygain` | 6 | Stable |
| `meedya-library-import` | `cuesheet`, `itunes_xml` | 30 | Stable |
| `meedya-lyrics` | `embed`, `lrc`, `lyrics`, `provider`, `sidecar` | 15 | Stable (plain + synced via SYLT for ID3v2) |
| `meedya-metadata` | `check`, `codec_tags`, `common_tags`, `json_path`, `migration`, `names`, `playback_bounds`, `registry`, `tag_io`, `tag_registry`, `template`, `writer` | 401 | Stable (two co-existing surfaces); `check` is new |
| `meedya-providers` | `cover_art`, `credentials`, `match_scoring`, `rate_limiter`, `traits`, `types` | 27 | Stable foundation; specific provider implementations may evolve |
| `meedya-tags-extended` | `io`, `mik`, `model`, `standard` | 61 | Foundation stable + Mixed In Key reader; other proprietary DJ readers pending |

**Total: 912 tests passing, 1 ignored** (2026-12-01, all features, with FFmpeg present; only the `meedya-metadata` row was recounted). This is the macOS count; the automatic checks pass 911 on Linux and 889 on Windows, because some tests exist only on some systems.

---

## Crate APIs

### `meedya-codecs`

Canonical type definitions for audio/video/subtitle codecs, container formats, HDR formats, spatial audio formats, and media classification. Includes FFprobe + MediaInfo integration for runtime detection.

#### Public re-exports

```rust
pub use audio_codec::AudioCodec;                           // 42+ variants
pub use channel_config::ChannelConfig;                     // mono/stereo/5.1/7.1/Atmos etc.
pub use classify::{MediaClass, MediaClassification, MediaFormat, MediaGroup, MediaQuality};
pub use container::ContainerFormat;                        // 36+ variants
pub use error::CodecError;
pub use hdr::HdrFormat;                                    // HDR10, HDR10+, Dolby Vision, HLG
pub use registry::CodecRegistry;                           // TOML-driven runtime registry
pub use spatial::SpatialAudioFormat;
pub use spatial_type::SpatialType;                         // Atmos / DD+ JOC / binaural etc.
pub use subtitle_codec::SubtitleCodec;
pub use video_codec::VideoCodec;                           // 21+ variants
```

#### Key modules

- **`audio_codec`** — `AudioCodec` enum with FFmpeg names, lossless flags, channel-config compatibility, container compatibility matrices.
- **`video_codec`** — `VideoCodec` enum with HDR support flags, VideoToolbox flags, container compatibility.
- **`container`** — `ContainerFormat` enum with extensions, MIME types, codec compatibility.
- **`classify`** — `MediaClass`/`MediaClassification`/`MediaFormat`/`MediaGroup`/`MediaQuality` for sorting/categorising media files (music, audiobook, movie, TV, etc.).
- **`ffprobe`** — Runtime FFprobe invocation + JSON parsing for codec/track detection.
- **`mediainfo`** — MediaInfo CLI integration as an alternative detector.
- **`tool_path`** — Locator for FFprobe/MediaInfo binaries across user-installed locations.
- **`registry::CodecRegistry`** — Optional TOML-driven codec registry loaded at runtime; mirrors the static enum data for callers that want declarative configuration.

#### Typical usage

```rust
use meedya_codecs::{AudioCodec, ContainerFormat, ffprobe};

// Detect codec from a file
let info = ffprobe::probe("/path/to/song.m4a")?;
let codec = info.audio_codec(); // Option<AudioCodec>

// Check container compatibility
let is_compatible = ContainerFormat::M4a.supports_audio(AudioCodec::Alac);
```

---

### `meedya-core`

Unified facade crate that re-exports the other implemented crates behind feature flags. Use it when you want one dependency instead of nine.

#### Feature flags

| Feature | Pulls in | Default |
|---|---|---|
| `metadata` | `meedya-metadata` | ✓ |
| `codecs` | `meedya-codecs` | ✓ |
| `fingerprint` | `meedya-fingerprint` | ✓ |
| `lyrics` | `meedya-lyrics` (+ `metadata`) | ✓ |
| `providers` | `meedya-providers` | ✓ |
| `tags-extended` | `meedya-tags-extended` | ✓ |
| `library-import` | `meedya-library-import` | ✓ |
| `db` | `meedya-db` |  |
| `check-ffmpeg` | `metadata` + `meedya-metadata/ffmpeg` (new-file checks that run the app's FFmpeg) |  |
| `keyring` | OS keyring (pulls `providers`) |  |
| `full` | Everything |  |

#### Re-exports

```rust
pub use meedya_metadata as metadata;
pub use meedya_codecs as codecs;
pub use meedya_fingerprint as fingerprint;
pub use meedya_lyrics as lyrics;
pub use meedya_providers as providers;
pub use meedya_db as db;
pub use meedya_tags_extended as tags_extended;
pub use meedya_library_import as library_import;
```

#### `meedya_core::prelude`

```rust
// With default features
pub use meedya_metadata::{CommonTag, MetadataError, TagRegistry};
pub use meedya_codecs::{AudioCodec, ChannelConfig, CodecRegistry, ContainerFormat, SpatialType};
pub use meedya_providers::{CredentialStore, MetadataProvider, ProviderCapabilities,
                            ProviderRateLimiter, ProviderResult, SearchQuery};
pub use meedya_lyrics::{Lyrics, LyricsProvider, SyncedLine, TrackQuery};
pub use meedya_tags_extended::{
    BeatGrid, CuePoint, ExtendedTags, KeyMode, LoopPoint, MusicalKey, Note, Source, TagFile,
};
pub use meedya_library_import::{EntryLocator, ImportReport, LibraryEntry, SourceInfo};
```

---

### `meedya-db`

MeedyaDB API client and shared media record models.

#### Public re-exports

```rust
pub use client::MeedyaDbClient;
pub use error::DbError;
pub use export::DbExporter;
pub use models::{Album, Artist, MediaRecord, Track};
```

#### `MeedyaDbClient`

HTTP client for `api.meedya.tv/v1`. Search, match, and lookup operations against the shared MeedyaDB.

#### `DbExporter` trait

Export trait that downstream apps implement to persist `Track`/`Album`/`Artist` records to their local database (SQLite, etc.). The core crate doesn't ship a default backend — apps own their schema.

#### Models

- `MediaRecord` — top-level enum (`Track | Album | Artist`).
- `Track`, `Album`, `Artist` — canonical record types shared across all apps.

---

### `meedya-fingerprint`

Audio fingerprinting and loudness analysis. Returns analysis results — callers handle tag-writing (typically via `meedya-metadata::tag_io::write_acoustid_tags` and `write_replaygain_tags`).

#### Public re-exports

```rust
pub use acoustid::{AcoustIdClient, AcoustIdResult};
pub use error::FingerprintError;
pub use replaygain::{
    AlbumGainResult, ReplayGainAnalyzer, ReplayGainResult, DEFAULT_REFERENCE_LEVEL
};
```

#### `AcoustIdClient`

AcoustID API client with built-in rate limiting (3 requests/second per the AcoustID terms). Returns `AcoustIdResult` containing matched MusicBrainz recording IDs and scores. Uses pure-Rust Chromaprint via `rusty-chromaprint` — no `fpcalc` binary required.

#### `ReplayGainAnalyzer`

EBU R128 loudness measurement. Computes track gain + peak; aggregates multiple tracks into `AlbumGainResult` for album-mode normalisation. Reference level defaults to `DEFAULT_REFERENCE_LEVEL` (-18 LUFS).

---

### `meedya-library-import`

Ingest playback bounds and metadata from external library databases. Emits a normalized `LibraryEntry` stream; the consuming app matches entries to local files and applies them (typically via `meedya_metadata::playback_bounds`).

#### Public types

```rust
pub struct LibraryEntry {
    pub locator: EntryLocator,
    pub start_ms: Option<u64>,
    pub stop_ms: Option<u64>,
}

pub enum EntryLocator {
    Path(PathBuf),
    PersistentId { kind: &'static str, value: String },
}

pub struct SourceInfo { pub kind: &'static str, pub path: PathBuf }

pub struct ImportReport {
    pub source: SourceInfo,
    pub entries: Vec<LibraryEntry>,
    pub warnings: Vec<String>,
}
```

#### `itunes_xml` module

```rust
pub const KIND: &str = "itunes-xml";
pub fn import(path: &Path) -> Result<ImportReport, String>;
```

Parses iTunes / Music.app `iTunes Music Library.xml`. Emits one `LibraryEntry` per track that has `Start Time` and/or `Stop Time` set. Cross-platform `file://` URL decoding (Windows drive-letter detection by path shape, not `cfg(windows)`).

#### `cuesheet` module

```rust
pub const KIND: &str = "cuesheet";
pub fn parse_str(input: &str) -> Result<CueSheet, String>;
pub fn parse_file(path: &Path) -> Result<CueSheet, String>;
pub fn import(path: &Path) -> Result<ImportReport, String>;
```

Public data model:

```rust
pub struct CueSheet { catalog, title, performer, songwriter, rems, files }
pub struct CueFile { path, format: FileFormat, tracks: Vec<CueTrack> }
pub enum  FileFormat { Wave, Aiff, Mp3, Flac, Binary, Other(String) }
pub struct CueTrack { number, kind: TrackKind, title, performer, songwriter,
                      isrc, flags, pregap, postgap, indexes: Vec<CueIndex>, rems }
pub enum  TrackKind { Audio, Other(String) }
pub struct CueIndex { number: u8, time: CueTime }
pub struct CueTime { minutes: u32, seconds: u8, frames: u8 }   // 75 fps
impl CueTime { pub const ZERO: CueTime; pub fn to_milliseconds(self) -> u64 }
pub struct RemEntry { key, value }
```

Use `parse_file()` directly when you need the full structured data (for chapter authoring, metadata enrichment, etc.). Use `import()` only when you specifically want the narrow LibraryEntry adapter.

---

### `meedya-lyrics`

LRCLIB client, LRC parser/writer, sidecar + tag-embed writes.

#### Public re-exports

```rust
pub use embed::{embed, embed_synced, DEFAULT_LANGUAGE};
pub use error::{Error, Result};
pub use lyrics::{Lyrics, SyncedLine};
pub use provider::lrclib::LrclibProvider;
pub use provider::{LyricsProvider, TrackQuery};
```

#### `Lyrics` and `SyncedLine`

```rust
pub struct Lyrics {
    pub plain: Option<String>,                // unsynchronised
    pub synced: Option<Vec<SyncedLine>>,      // [mm:ss.xx] timestamps
    // ... (metadata fields)
}

pub struct SyncedLine {
    pub timestamp_ms: u64,
    pub text: String,
}
```

#### `LyricsProvider` trait

```rust
pub trait LyricsProvider {
    async fn fetch(&self, query: &TrackQuery) -> Result<Option<Lyrics>>;
}
```

Implementation: `LrclibProvider` (calls lrclib.net).

#### Write targets

- **`sidecar::write(lyrics: &Lyrics, target_path: &Path) -> Result<()>`** — writes a `.lrc` file next to the source media.
- **`embed::embed(media: &Path, lyrics: &Lyrics) -> Result<bool>`** — plain-text tag-embed via `meedya-metadata` (USLT for ID3v2, `LYRICS` for Vorbis, `©lyr` for MP4).
- **`embed::embed_synced(media: &Path, lyrics: &Lyrics, lang: [u8; 3]) -> Result<()>`** — synchronised ID3v2 SYLT frame. ID3v2-only by design; errors with `Error::UnsupportedForSync` on other formats. Encoding: UTF-16 with BOM; timestamp format: milliseconds. Recommended pattern: call both `embed()` and `embed_synced()` — the former handles cross-format plain text, the latter adds SYLT where applicable.
- **`embed::DEFAULT_LANGUAGE`** — `*b"eng"`, the ISO-639-2 default for callers without a known language code.

#### `lrc` module

```rust
pub fn parse(text: &str) -> Result<Lyrics>;
pub fn write(lyrics: &Lyrics) -> String;
```

---

### `meedya-metadata`

Tag schemas, metadata read/write, and a config-driven TOML tag registry. Two parallel surfaces co-exist intentionally — they serve different code paths.

#### Public re-exports

```rust
pub use common_tags::{CommonTag, STANDARD_NAMESPACES};
pub use error::MetadataError;
pub use hard_links::{discard_interrupted_save, finish_interrupted_save,
                     finish_interrupted_saves, force_finish_interrupted_save, Closed, Finished,
                     LinkJournal, LinkRecord};
pub use leftovers::{remove_leftover_save_files, LeftoverKept, LeftoverReport};
pub use json_path::{extract_json_value, normalise_utc_datetime, value_to_string};
pub use migration::{edit_tags, edit_tags_with, migrate_old_names_in_file, plan_migration, plan_removals,
                    plan_writes, write_migrating, KeptReason, MigrationReport,
                    MigrationRules, PlannedWrite, TagKey, TagSnapshot, TagValues};
pub use platform::{service_link_name, AppTag, Platform, PlatformItem};
pub use replace::{file_facts, replace_with_checked, FileFacts};
pub use safe_save::SaveError;
pub use save_settings::{after_failure, FailureClass, PendingRetry, RetrySettings, SaveFailure,
                        SaveSettings, SaveWarning};
pub use tag_io::{read_tags, set_common_tag, write_acoustid_tags, write_registry_tags,
                 write_replaygain_tags, write_tags, write_tags_with, TagMap};
pub use tag_registry::{AtomTarget, KnownAtom, KnownWrong, LocalTagDefinition, ReadAlias,
                       TagDefinition, TagRegistry, TagScope, TagValueType};
```

#### The master tag list and the old-name rule

`tags.toml` is the one list of tag names for every MeedyaSuite app; see
[`tags.md`](tags.md). **Binding for every MeedyaSuite app:** write only live
names, accept old names when reading, and when writing a file anyway move each
old name in it to its new name (`write_migrating`, or
`migrate_old_names_in_file` after another writer). The full rule is in
[`tags.md`](tags.md#moving-old-names-binding).

- **`names`** — constants for the namespaces and tag names. Use them.
- **`migration`** — the rule as pure functions (`plan_writes`, `plan_removals`, `plan_migration`, each given the file's tags as found and as about to be saved) and the `mp4ameta` writer hook: `edit_tags(path, |tag| ...)` makes all changes to a file in one save (also `write_migrating`, `migrate_old_names_in_file`). See [`tags.md`](tags.md#making-all-changes-in-one-save).
- **`platform`** — `Platform` and `PlatformItem`: a platform's tags are written only for an item it returned; `PlatformItem::app_written_tags` gives the values the app writes; `service_link_name`. See [`tags.md`](tags.md#platforms).
- **Safe saving** (binding for every app) — no file is ever edited in place: a verified temporary copy (audio checked in every supported format) takes the file's place, under every one of its names or none, under one cross-process lock per file. `edit_tags_with` / `write_tags_with` take `SaveSettings` (hard-link folders and folders to skip, search limits, cancel, a `LinkJournal`, `RetrySettings`, `keep_modification_time`, `two_step_publish`, `lock_wait`, `on_warning`) and return `SaveFailure`; `finish_interrupted_saves`, `discard_interrupted_save`, `force_finish_interrupted_save` and `remove_leftover_save_files` deal with what was interrupted. The forms without settings refuse a file with more than one name. Build `SaveSettings` and `RetrySettings` with `..Default::default()`; every public enum that can grow is `#[non_exhaustive]`. A file with several names is refused on a drive that cannot lock files, and while any app's save of it is unfinished (`OtherUnfinishedSave`); file details that cannot be kept are reported (`DetailNotKept`), so match with a `_` arm. See [`tags.md`](tags.md#how-saving-works).

#### Replacing a damaged file

```rust
pub struct FileFacts { pub len: u64, pub modified: Option<SystemTime>, pub identity: (u64, u64),
                       pub changed: Option<SystemTime> }   // change time
pub fn file_facts(path: &Path) -> io::Result<FileFacts>;
pub fn replace_with_checked(path: &Path, new_file: &Path, expected: &FileFacts,
    settings: &SaveSettings<'_>, previous: Option<&PendingRetry>) -> Result<(), SaveFailure>;
```

Puts a copy the app has checked in the place of a damaged file, only while the
file is still as `expected` (change time included); the old content is not kept
(D-033, D-034). New error:
`SaveError::ChangedSinceChecked` (permanent). Rules and limits:
[`tags.md`](tags.md#replacing-a-damaged-file).

#### Checking new files (`check`)

Shared checking of a new media file: [`checking.md`](checking.md) gives the
depths, the commands, the results and the tolerances. It only reads files.

```rust
pub enum Depth { Off, Quick, Full }                       // ordered
pub struct CheckDepths { pub audio: Depth, pub video: Depth, pub sound_in_video: Depth }
// CheckDepths::STANDARD (= default): Full, Quick, Full; .below_standard()
pub enum MediaKind { Audio, Video }
pub struct Expect { pub kind: Option<MediaKind>, pub has_sound: Option<bool>, pub length_ms: Option<u64> }
pub struct CheckRequest<'a> { pub path: &'a Path, pub expect: Expect, pub depths: CheckDepths,
                              pub cancel: Option<&'a AtomicBool> }
pub enum Part { Structure, Sound, Picture }
pub enum CannotRun { ToolMissing { tool }, ToolFailed { detail }, Unsupported { what },
                     TimedOut { after_secs }, Unreadable { detail } }     // .is_temporary()
pub enum Outcome { Passed, BelowStandard, Failed { part, reason }, CouldNotRun { part, why }, Cancelled }
pub struct Ran { pub structure: Depth, pub sound: Option<Depth>, pub picture: Option<Depth> }
pub struct CheckReport { path, kind, outcome, ran, length_ms, played_ms, notes, tool, took_ms }
                     // .fully_checked(), .needs_record(), .summary()
pub trait MediaChecker: Send + Sync { fn check(&self, request: &CheckRequest<'_>) -> CheckReport; }
pub fn not_checked(path: &Path, part: Part, why: CannotRun) -> CheckReport;
pub fn check_with_retries(checker: &dyn MediaChecker, request: &CheckRequest<'_>,
                          retries: &RetrySettings) -> CheckReport;

// Feature `ffmpeg` (off by default):
pub struct FfmpegChecker;   // new(ffmpeg, ffprobe), with_limits(Limits), version()
pub struct Limits { stall, floor, per_media_second, shortfall_ms, shortfall_share,
                    expected_slack_ms, expected_slack_share, low_priority }
```

Public enums are `#[non_exhaustive]`; serde names are `snake_case`
(`Outcome` is tagged `result`, `CannotRun` is tagged `kind`). Core ships and
links no FFmpeg.

#### Surface 1: `lofty`-backed (multi-format)

For MP3 / M4A / FLAC / WAV / AIFF / OGG and downstream-app general use.

- **`common_tags`** — `CommonTag` enum (`Title`, `Artist`, `Album`, `Lyrics`, `Bpm`, `InitialKey`, etc.) with `STANDARD_NAMESPACES` mapping each to its ID3v2 / Vorbis / MP4 ilst frame name.
- **`tag_io`** — Lofty-driven file I/O:
  - `read_tags(path: &Path) -> Result<TagMap>`
  - `write_tags(path: &Path, tags: &[(CommonTag, String)]) -> Result<()>` (MP4: `mp4ameta`; empty values skipped)
  - `write_registry_tags(path, registry: &TagRegistry, item: &PlatformItem, scope: TagScope) -> Result<usize>` (`write_registry_tags_with` also takes `StandardAtoms`)
  - `write_acoustid_tags(path, result: &AcoustIdResult) -> Result<()>`
  - `write_replaygain_tags(path, result: &ReplayGainResult) -> Result<()>`
- **`tag_registry`** — The one parser of the tag list. `TagRegistry::bundled()`, `from_toml`, `all_atoms()` (old names included, for readers), `local_tags`, `TagDefinition::value_from(json)`. `TagValueType` includes `UtcDateTime`.
- **`json_path`** — Dot-path extraction (`extract_json_value`, `value_to_string`, `normalise_utc_datetime`; the string type never turns an object or array into text) with array indexing for API JSON → tag-value pipelines.

#### Surface 2: `mp4ameta`-backed (M4A, sandbox-safe)

For the App Store distribution path. No subprocess spawning, no `lofty` dependency surface.

- **`registry`** — The same list in `mp4ameta`-friendly types. `TAG_REGISTRY` static; functions `extract_json_value`, `value_to_string`, `all_known_paths`, `all_atoms`.
- **`writer`** — Apple Music JSON → freeform atoms:
  - `write_tags_from_registry(tag, registry, item: &PlatformItem)` — one platform's tags; skips `auto_write = false` entries; keeps former iTunes IDs; fills standard atoms (`aART` included) when absent; `write_tags_from_registry_with(.., StandardAtoms::Replace)` replaces them
  - `fill_standard_atom(tag, atom, value) -> bool` / `set_standard_atom(.., StandardAtoms)`; `FILLABLE_ATOMS` lists the atoms
  - `write_last_modified(tag, date) -> bool` — `MeedyaMeta:LastModified` + `AlbumLastModified`, only for files the current download saved
  - `write_local_tags(tag, item: &PlatformItem)` — SourceStore ("Apple Music", only for an Apple Music answer) / EncodeSource / iTunesMediaType (songs only) / isMedley
  - `extract_isrc_from_vendor(tag)` — reconciles Apple's Vendor tag with the standard ISRC atom
  - `tag_single_file(path, tag_writer)` (applies the old-name rule), `tag_directory_recursive`, `is_m4a`, `collect_m4a_files`
- **`codec_tags`** — Codec ID tags:
  - `CodecKind` enum (`Lossless | Atmos | DolbyDigital | Binaural | Downmix | StandardLossy`)
  - `apply_codec_metadata_tags(output_path, codec)`
  - `write_lossless_tags`, `write_atmos_tags`, `write_dolby_digital_tags`, `write_binaural_tags`, `write_downmix_tags`, `write_spatial_codec_tag`, `clear_binaural_downmix_tags`
- **`playback_bounds`** — Soft playback start/stop atoms in the `MeedyaMeta` namespace (iTunes Start/Stop Time analog):
  - `set_playback_start(tag, ms)`, `set_playback_stop(tag, ms)`
  - `clear_playback_start(tag)`, `clear_playback_stop(tag)`
  - `get_playback_start_ms(tag) -> Option<u64>`, `get_playback_stop_ms(tag) -> Option<u64>`
  - `format_hms_ms(ms) -> String` (helper for UI)

Both surfaces share the `json_path` module.

#### Adding a metadata tag

Edit `crates/meedya-metadata/tags.toml`:

```toml
[album.<tag_id>]
json_path  = "attributes.someField"
value_type = "string"
atoms      = [
    { namespace = "itunes", name = "MyAtom" },
    { namespace = "meedya", name = "MyAtom" },
]
```

Names must not clash with another entry, ignoring case. To rename a tag, list
the old name under `read_aliases` with its new name in `to` (and, in
`com.apple.iTunes`, the `proof` it needs, or `never_move`); never just delete
it. A tag the apps write that does not come from the JSON goes in a
`[local.<id>]` entry, with a constant in `names.rs` if code uses it.

No Rust changes are needed for a new JSON tag. Bump the test count in
`registry.rs`, then run
`UPDATE_GOLDEN=1 cargo test -p meedya-metadata --test registry_guard`,
review the golden file and `docs/tags.md`, and run `cargo test -p meedya-metadata`.

---

### `meedya-providers`

Shared metadata provider framework — traits, capabilities, registry, rate limiting, credentials, cover art, match scoring.

#### Public re-exports

```rust
pub use cover_art::CoverArtSize;
pub use credentials::{CredentialSource, CredentialStore, ResolvedCredential};
pub use error::CredentialError;
pub use match_scoring::{MatchScorer, ScoringWeights};
pub use rate_limiter::{ProviderRateLimiter, RateLimiterRegistry};
pub use traits::{MetadataProvider, ProviderCapabilities, ProviderError};
pub use types::{CoverArtInfo, MediaType, ProviderResult, SearchQuery};
```

#### `MetadataProvider` trait

```rust
pub trait MetadataProvider {
    fn capabilities(&self) -> ProviderCapabilities;
    async fn search(&self, query: &SearchQuery) -> Result<ProviderResult, ProviderError>;
    // ... (lookup, get_by_id, etc.)
}
```

Downstream apps implement this for each external service (MusicBrainz, TMDB, TheTVDB, Discogs, FanArt.tv, etc.).

#### `ProviderRateLimiter`

`governor`-backed rate limiter with configurable quotas per provider. `RateLimiterRegistry` manages multiple providers' limits.

#### `CredentialStore`

Pluggable credential storage with `CredentialSource` variants (in-memory, env var, OS keyring via the `keyring` feature). `ResolvedCredential` is the result of a lookup.

#### `MatchScorer`

Fuzzy-match scoring for metadata search results. `ScoringWeights` configures per-field weight (title vs artist vs album vs year, etc.).

#### `cover_art`

Helpers for cover art selection — `CoverArtSize` (e.g., `Thumbnail`, `Square500`, `Full`), `CoverArtInfo` (URL + dimensions).

---

### `meedya-tags-extended`

Multi-format tag I/O foundation with DJ metadata support. Built on `lofty`. Designed to host proprietary DJ-software readers (Serato, Rekordbox, Traktor, Virtual DJ) populating a unified `ExtendedTags` shape.

#### Public re-exports

```rust
pub use io::TagFile;
pub use mik::{
    read_mik, normalise_to_standards,
    MikAnalysis, MikField, MikKinds, MikPosition, MikSourceLocation,
};
pub use model::{
    BeatGrid, BeatGridMarker, CuePoint, ExtendedTags, KeyMode,
    LoopPoint, MusicalKey, Note, Rgb, Source,
};
```

#### `io::TagFile`

```rust
pub struct TagFile { /* wraps lofty::TaggedFile */ }

impl TagFile {
    pub fn open(path: &Path) -> Result<Self, String>;
    pub fn save(&mut self) -> Result<(), String>;
    pub fn save_to(&mut self, dest: &Path) -> Result<(), String>;
    pub fn path(&self) -> &Path;
    pub fn primary_tag(&self) -> Option<&lofty::tag::Tag>;
    pub fn primary_tag_mut(&mut self) -> &mut lofty::tag::Tag;
    pub fn tag(&self, tag_type: lofty::tag::TagType) -> Option<&lofty::tag::Tag>;
    pub fn tag_mut(&mut self, tag_type: lofty::tag::TagType) -> Option<&mut lofty::tag::Tag>;
    pub fn inner(&self) -> &lofty::file::TaggedFile;
    pub fn inner_mut(&mut self) -> &mut lofty::file::TaggedFile;
}
```

Lofty preserves unrecognised frames automatically. Open → edit standard fields → save will round-trip Serato/Rekordbox/Traktor blobs untouched.

#### `model::ExtendedTags`

```rust
pub struct ExtendedTags {
    pub bpm: Option<f64>,
    pub key: Option<MusicalKey>,
    pub energy: Option<u8>,
    pub cue_points: Vec<CuePoint>,
    pub loops: Vec<LoopPoint>,
    pub beat_grid: Option<BeatGrid>,
    pub comment: Option<String>,
}

pub enum Source {
    MeedyaMeta, Standard, Serato, Rekordbox, Traktor,
    VirtualDj, MixedInKey, Unknown
}

pub struct CuePoint {
    pub position_ms: u64,
    pub label: Option<String>,
    pub color: Option<Rgb>,
    pub hot_cue_index: Option<u8>,
    pub source: Source,
}

pub struct MusicalKey { pub tonic: Note, pub mode: KeyMode }
impl MusicalKey {
    pub fn parse(s: &str) -> Option<Self>;       // Accepts Camelot / Open Key / traditional
    pub fn camelot(&self) -> String;             // "8A"
    pub fn open_key(&self) -> String;            // "8m"
    pub fn traditional(&self) -> String;         // "Am"
}
```

#### `standard` module

BPM / key / comment read+write across all `lofty`-supported formats.

```rust
pub fn read_bpm(tag: &Tag) -> Option<f64>;
pub fn write_bpm(tag: &mut Tag, bpm: f64);
pub fn clear_bpm(tag: &mut Tag);
pub fn read_key(tag: &Tag) -> Option<MusicalKey>;
pub fn read_key_raw(tag: &Tag) -> Option<String>;
pub fn write_key(tag: &mut Tag, key: MusicalKey);
pub fn write_key_raw(tag: &mut Tag, value: String);
pub fn clear_key(tag: &mut Tag);
pub fn read_comment(tag: &Tag) -> Option<String>;
pub fn write_comment(tag: &mut Tag, value: String);
pub fn clear_comment(tag: &mut Tag);
```

#### `mik` module — Mixed In Key reader

Recovers MIK's key / energy / tempo from every location MIK is documented to write to (standard fields, artist/title prefixes and suffixes, comment, grouping, label) and normalises into standard tag fields. Standards-first by design — only Energy falls back to `MeedyaMeta:Energy` because no widely-supported standard exists for it.

```rust
pub fn read_mik(tag: &Tag) -> MikAnalysis;
pub fn normalise_to_standards(tag: &mut Tag, analysis: &MikAnalysis);

pub struct MikAnalysis {
    pub key: Option<MusicalKey>,
    pub energy: Option<u8>,        // 1-10
    pub bpm: Option<f64>,
    pub sources: Vec<MikSourceLocation>,
}

pub struct MikSourceLocation {
    pub field: MikField,
    pub position: MikPosition,
    pub kinds: MikKinds,
}
pub enum MikField { InitialKey, Bpm, Artist, Title, Comment, Grouping, Label }
pub enum MikPosition { Whole, Prefix, Suffix }
pub struct MikKinds { pub key: bool, pub bpm: bool, pub energy: bool }
```

**Normalisation** writes:

- Key → `ItemKey::InitialKey` (TKEY / `----:com.apple.iTunes:initialkey` / INITIALKEY)
- BPM → `ItemKey::IntegerBpm` + `ItemKey::Bpm` (TBPM / tmpo / BPM)
- Energy → `MeedyaMeta:Energy` (no standard exists)
- Audit trail → `MeedyaMeta:MikSourceLocations` (which location each datapoint came from)

Source fields (Artist/Title/Comment/Grouping/Label) are **read-only**; the original strings are preserved verbatim. A separate opt-in cleanup pass could strip MIK prefixes later.

**Token classification** (greedy prefix/suffix matching):

- Camelot/OpenKey/traditional (with sharps OR flats) → key. Zero-padded `05A` supported.
- `"Energy N"` (case-insensitive) → energy (1-10).
- Bare integer 1-10 → energy.
- Bare integer 40-250 → tempo.
- `" - "` (space-dash-space) is the separator. `"10A-Feel"` (no spaces) is NOT classified as MIK.

#### Pending (proprietary readers, fixture-driven)

`serato`, `rekordbox`, `traktor`, `virtualdj` modules. Each will be implemented in its own focused session against real DJ-tagged fixture files. See [`.claude/PROMPTS.md`](../.claude/PROMPTS.md#implementing-a-proprietary-dj-reader) for the procedure and guardrails.

---

## Common workflows

### Apple Music download + tag (MeedyaDL flow)

```text
1. Download via MeedyaDL pipeline (out of scope here)
2. item = meedya_metadata::PlatformItem::apple_music_track(album_json, track_json)?
   meedya_metadata::writer::write_tags_from_registry(tag, &TAG_REGISTRY, &item)
3. meedya_metadata::writer::write_local_tags(tag, &item) // SourceStore etc.
4. meedya_metadata::codec_tags::apply_codec_metadata_tags(path, &codec)
5. meedya_metadata::writer::extract_isrc_from_vendor(tag)
```

### Audio fingerprinting + tagging

```text
1. fingerprint::AcoustIdClient::new(...).lookup(&fingerprint, duration_seconds)?
   → AcoustIdResult
2. metadata::tag_io::write_acoustid_tags(&path, &acoustid_result)?
```

### ReplayGain analysis + tagging

```text
1. fingerprint::ReplayGainAnalyzer.analyze(&path)? → ReplayGainResult
2. metadata::tag_io::write_replaygain_tags(&path, &replaygain_result)?
   // For album mode: collect ReplayGainResult per track, build AlbumGainResult, then write both
```

### Lyrics fetch + write

```text
1. let lyrics = lyrics::LrclibProvider::new().fetch(&TrackQuery { ... }).await?;
2a. lyrics::sidecar::write(&lyrics, &media_path)?;        // .lrc next to file
2b. lyrics::embed::embed(&lyrics, &media_path)?;          // tag-embed via meedya-metadata
```

### Library import → apply soft trim

```text
1. let report = library_import::itunes_xml::import(Path::new("Library.xml"))?;
2. For each entry in report.entries:
   - Resolve entry.locator to a local file path
   - tag_file = meedya_tags_extended::TagFile::open(path)?
   - apply (start_ms, stop_ms) — currently via meedya-metadata mp4ameta surface:
     metadata::playback_bounds::set_playback_start(tag, start_ms)
     metadata::playback_bounds::set_playback_stop(tag, stop_ms)
   - tag_file.save()?
```

### CUE-driven chapter authoring (planned)

```text
1. let sheet = library_import::cuesheet::parse_file(&cue_path)?;
2. For each track in sheet.files[0].tracks:
   - chapter_start_ms = track.indexes.iter().find(|i| i.number == 1)?.time.to_milliseconds()
   - chapter_title    = track.title.clone().unwrap_or_else(|| format!("Track {}", track.number))
3. (Future) Write MP4 chap track + chpl atom via a meedya-chapters crate
```

### Read DJ metadata from a file

```text
1. let mut tag_file = meedya_tags_extended::TagFile::open(&path)?;
2. let tag         = tag_file.primary_tag().ok_or(...)?;
3. let bpm         = meedya_tags_extended::standard::read_bpm(tag);
4. let key         = meedya_tags_extended::standard::read_key(tag);
5. (Future) let serato_data = meedya_tags_extended::serato::read(&tag_file)?;
```

### Recover Mixed In Key analysis and normalise to standard tags

```text
1. let mut tag_file = meedya_tags_extended::TagFile::open(&path)?;
2. let analysis = meedya_tags_extended::read_mik(tag_file.primary_tag().unwrap());
3. // Inspect analysis.key / .bpm / .energy / .sources for UI display, etc.
4. meedya_tags_extended::normalise_to_standards(tag_file.primary_tag_mut(), &analysis);
5. tag_file.save()?;
// Result: standard InitialKey + IntegerBpm + Bpm now populated regardless of
// where MIK originally wrote the data (e.g., comment prefix "10A - 126 - 7").
// MeedyaMeta:Energy carries the energy rating (no standard for that field).
// Original source fields (artist/title/comment/etc.) are NOT modified.
```

### Embed lyrics with both plain text and synchronised SYLT (MP3)

```text
1. let lyrics = LrclibProvider::new().fetch(&query).await?.unwrap();
2. let _ = meedya_lyrics::embed(&path, &lyrics)?;     // USLT/©lyr/LYRICS
3. if lyrics.synced.is_some() {
       // SYLT — succeeds on ID3v2 (MP3) only; ignore Error::UnsupportedForSync.
       let _ = meedya_lyrics::embed_synced(&path, &lyrics, meedya_lyrics::DEFAULT_LANGUAGE);
   }
```

---

## Stability and versioning

| Tier | Crates | Compatibility guarantee |
|---|---|---|
| **Stable** | `meedya-codecs`, `meedya-core`, `meedya-fingerprint`, `meedya-library-import`, `meedya-lyrics`, `meedya-metadata`, `meedya-providers` | Public APIs follow semver; breaking changes get a major-version bump. Foundation types (`AudioCodec`, `ContainerFormat`, `CommonTag`, `Track`/`Album`/`Artist`) are particularly stable. |
| **Foundation stable + MIK reader** | `meedya-tags-extended` | Core types (`ExtendedTags`, `MusicalKey`, `CuePoint`) and the Mixed In Key reader (`read_mik`, `normalise_to_standards`, `MikAnalysis`) are stable. Other proprietary reader modules (`serato`, `rekordbox`, `traktor`, `virtualdj`) are not yet implemented — when added, they will populate the existing `ExtendedTags` shape, not change it. |
| **Experimental** | (none currently) | — |

All crates share workspace `version = "0.3.0"` (0.3.0 added `meedya-metadata::check` and the `check-ffmpeg` feature; 0.2.0 changed `meedya-metadata`'s tag types: new fields and the `UtcDateTime` value type). Pre-1.0, minor-version bumps may include breaking changes; please pin to a git revision or tag in downstream apps until 1.0.

---

## Consumption by language

### Rust (MeedyaDL, MeedyaManager)

Direct Cargo dependency. Pick individual crates or use `meedya-core` with feature flags:

```toml
# Individual
meedya-metadata = { git = "https://github.com/MWBMPartners/MeedyaSuite-core", rev = "..." }

# Or facade
meedya-core = { git = "https://github.com/MWBMPartners/MeedyaSuite-core", rev = "...", features = ["full"] }
```

Pin to a specific `rev = "<sha>"` or `tag = "..."` in production — `branch = "main"` will pull the latest and may break unexpectedly until 1.0.

### Swift (MeedyaConverter, MeedyaDB)

Planned via [`bindings/swift/`](../bindings/swift/) — Swift Package wrapping a Rust static library through C FFI / XCFramework. **Not yet scaffolded.** Until then, MeedyaConverter / MeedyaDB cannot directly consume this workspace.

When scaffolded, the binding will expose a C-FFI-compatible subset:

- `AudioCodec`, `VideoCodec`, `ContainerFormat` etc. as C-shaped enums + helpers
- `CommonTag` + tag I/O as opaque-handle-style APIs (init, set, get, save)
- `Track`/`Album`/`Artist` as serialized JSON across the FFI boundary (simpler than fully marshalling structs)

### Web (future)

Planned via [`bindings/wasm/`](../bindings/wasm/) — `wasm-bindgen` wrapping a subset of the workspace for browser/Node.js targets. **Not yet scaffolded.**

---

## Maintenance

This document is the curated human-readable reference. **It must be kept in sync with the code.**

### When to update

Refresh this spec whenever a public API surface changes:

- New crate added or renamed
- New public module added
- New `pub` type, function, trait, or constant added at module root
- Existing public item removed or renamed
- Trait method signature changed
- Feature flag added / renamed / removed in `meedya-core`
- Workspace test count materially changes (≥5 net change)

Cosmetic edits (doc comment changes, internal refactors) do not require this update.

### Refresh procedure

The procedure is captured in [`.claude/PROMPTS.md`](../.claude/PROMPTS.md#refresh-internal-api-spec). Summary:

1. Run `cargo test --workspace` and capture per-crate test counts.
2. Read each crate's `src/lib.rs` to list `pub use` re-exports and `pub mod` declarations.
3. For changed modules, walk `pub fn` / `pub struct` / `pub enum` / `pub trait` items.
4. Update the relevant crate section in this file, the overview table at the top, and the "Last refreshed" date.
5. Cross-reference [`README.md`](../README.md) — bump test counts if the totals changed.
6. Commit alongside the API-touching change (not as a follow-up PR).

### Auto-generated companion

```bash
cargo doc --workspace --no-deps --open
```

Produces the full auto-generated reference. Use it for exhaustive signatures and trait bounds; use this `API.md` for orientation and integration patterns.

### Stale-spec safeguard

Future improvement: a CI check that diffs `cargo public-api` output against the previous `main` and fails if `docs/API.md` wasn't touched in the same commit. Not yet implemented.
