# MeedyaSuite-core — Internal API Specification

> **Audience**: developers of partner apps (MeedyaDL, MeedyaConverter, MeedyaManager, MeedyaPlayer, MeedyaDB) integrating with `MeedyaSuite-core`.
>
> **Scope**: the public API surface of every crate in the workspace — what to import, what types to expect, how the crates compose. This document is the curated, human-readable reference; the exhaustive auto-generated reference is `cargo doc --workspace --no-deps --open`.
>
> **This is not a Swagger/OpenAPI spec.** `MeedyaSuite-core` is a Rust library workspace, not a web service. There are no HTTP endpoints. If you need an HTTP-shaped contract, build one in your downstream app on top of these crates.
>
> **Last refreshed**: 2026-12-31 (plan step 14: counts re-measured, a test-only feature `round-trip-tests` on `meedya-sidecar`, no public API change; output plan connected to the layout record, plan step 13, D-067, not yet reviewed; second review fixes in `meedya-sidecar` `compare`, D-073, D-074, not yet re-reviewed; review fixes in `meedya-sidecar` `compare`, D-072, not yet re-reviewed; `meedya-sidecar` gains `compare`, the file against its layout record, plan step 12, D-065; step 11 review fixes in `meedya-sidecar` `presentation` and `extended_tags`, not yet re-reviewed; `meedya-sidecar` gains `presentation`, the provisional layout record, D-063, D-064; the old `.meedya.json` is read only and can be carried into a sidecar entry, feature `extended-tags`, D-062; `meedya-composition` gains `mp4_save`, saving an MP4/MOV layout through the safe save, feature `mp4-save`, issue #171, D-066; `meedya-sidecar` gains `files`: load, save and preflight, issue #140 plan step 7, D-060; the MP4/MOV reader reads files that mark no track, D-071, issue #203; `meedya-tags-extended` conflict order: `Source::Sidecar`, issue #140 plan step 9, first part; `meedya-sidecar` re-check findings fixed, `read_picture` added, not yet re-reviewed; `meedya-sidecar` review findings on reading, matching and editing fixed, not yet re-reviewed; `meedya-sidecar` editing, writing and the shared example files, plan step 5; `meedya-sidecar` identity and matching, plan step 4; `meedya-sidecar` reads a manifest and checks assets, plan step 3; `meedya-composition` gains `mp4_write`, the MP4/MOV byte calculation, feature `mp4-write`, issue #171, its review findings fixed (the movie matrix is no longer changed); `meedya-composition`: optional view ids, `rebind`, and leading-zero or zero `TrackUID` text now refused, issue #170 plan step 1; new crate `meedya-sidecar`, its strict scanner only, issue #140, decision D-059; `meedya-metadata` gains `companion`, issue #140 step 6; counts re-measured on macOS). Earlier refreshes are in the git history and `.claude/HISTORY.md`. See the [maintenance section](#maintenance) for how this stays in sync with the code.

---

## Table of Contents

- [Workspace overview](#workspace-overview)
- [Crate APIs](#crate-apis)
  - [`meedya-analysis-block`](#meedya-analysis-block)
  - [`meedya-codecs`](#meedya-codecs)
  - [`meedya-composition`](#meedya-composition)
  - [`meedya-core`](#meedya-core)
  - [`meedya-db`](#meedya-db)
  - [`meedya-audio-analysis`](#meedya-audio-analysis)
  - [`meedya-fingerprint`](#meedya-fingerprint)
  - [`meedya-lang`](#meedya-lang)
  - [`meedya-library-import`](#meedya-library-import)
  - [`meedya-lyrics`](#meedya-lyrics)
  - [`meedya-metadata`](#meedya-metadata)
  - [`meedya-providers`](#meedya-providers)
  - [`meedya-sidecar`](#meedya-sidecar)
  - [`meedya-tags-extended`](#meedya-tags-extended)
- [Common workflows](#common-workflows)
- [Stability and versioning](#stability-and-versioning)
- [Consumption by language](#consumption-by-language)
- [Maintenance](#maintenance)

---

## Workspace overview

All crates are workspace members at `crates/<name>/`. Edition 2021, MIT licensed.

| Crate | Public modules | Tests (`--all-features`, macOS) | Stability |
|---|---|---|---|
| `meedya-analysis-block` | crate root only (`encode_block`, `decode_block`, `canonical_payload`, `check_payload`, `BlockError`, limits) plus the `meedya-analysis-block` helper program | 18 | New; format version 1 |
| `meedya-codecs` | `audio_codec`, `channel_config`, `classify`, `container`, `ffprobe`, `hdr`, `mediainfo`, `registry`, `spatial`, `spatial_type`, `subtitle_codec`, `tool_path`, `video_codec` | 47 | Stable for partner-app consumption |
| `meedya-composition` | `id`, `rational`, `native`, `model`, `time`, `validate`, `json`, `labels`, `links`, `isobmff`, `mp4_translate`, `mp4_timing`, `mp4_links`, `matroska`, `mkv_translate`, `capability`, `source_facts`, `output_plan`, `mp4_write` and `mp4_save` (the last eleven feature-gated) (provisional model of several video tracks, their sound and subtitle tracks and the links between them; opt-in `composition` feature on `meedya-core`; depends on `meedya-lang`) | 389 | Provisional — specification not yet reviewed (#161) |
| `meedya-core` | (facade re-exports only — `tags-extended` and `library-import` now included; `composition` opt-in) | 1 | Stable |
| `meedya-db` | `client`, `export`, `models` | 4 | Foundation stable; specific endpoints may evolve |
| `meedya-audio-analysis` | `tempo`, `key`, `decode` (feature-gated, default-on) | 68 | Experimental |
| `meedya-fingerprint` | `acoustid`, `chromaprint` (feature-gated, non-default), `replaygain` | 17 | Stable |
| `meedya-lang` | `tag`, `canonical`, `roles`, `tracks`, `presentation`, `matching`, `select`, `sidecar` | 120 | Stable — fixture-conformance tested against `tests/fixtures/bcp47-language-policy-v1.json` (290 cases) |
| `meedya-library-import` | `cuesheet`, `itunes_xml` | 30 | Stable |
| `meedya-lyrics` | `embed`, `error`, `lrc`, `lyrics`, `lyricsfile`, `lyricsfile_export`, `lyricsfile_lrc`, `lyricsfile_ttml`, `lyricsfile_ttml_classify`, `provider`, `sidecar` | 163 | Stable (plain + synced via SYLT for ID3v2; Lyricsfile YAML model + TTML import/export) |
| `meedya-metadata` | `codec_tags`, `common_tags`, `companion`, `identifier_types`, `json_path`, `playback_bounds`, `registry`, `tag_io`, `tag_registry`, `template`, `writer` | 747 | Stable (two co-existing surfaces + identifier-types registry + filename template engine) |
| `meedya-providers` | `cover_art`, `credentials`, `extra_keys`, `lucene`, `match_scoring`, `providers` (feature-gated), `rate_limiter`, `traits`, `types` | 201 | Stable foundation; specific provider implementations may evolve |
| `meedya-sidecar` | `asset`, `edit`, `identity`, `manifest`, `matching`, `reason`, `scan`, `tree`, `write`, `files`, `presentation`, `compare` (feature-gated) (reading, matching, editing and writing the draft `.meedyameta` file and its provisional layout record; disk access only with `files`; opt-in `sidecar` and `sidecar-files` features on `meedya-core`) | 198 | Provisional — format not yet reviewed (#140) |
| `meedya-tags-extended` | `ai_content`, `conflict_policy`, `genre_hierarchy`, `io`, `mik`, `model`, `play_history`, `quick_tag`, `sidecar_json`, `standard`, `stems` | 186 | Foundation stable + Mixed In Key reader; other proprietary DJ readers pending |

**Total: 1586 tests** with default features, **2180** with `--all-features` (the CI configuration), the Linux CI figures, worked out on 2026-12-31 as the macOS measurement (1594 / 2189, nothing failed) minus the tests that exist only on macOS (8, or 9 with all features); CI has not run on this branch. Windows: not measured here.

> Measured on 2026-12-21 with `cargo test --workspace [--all-features] --locked --no-fail-fast` on the merge of main and the language-policy line (`work/safe-new-file-writing`). On a machine with FFmpeg 9.1 the test `ffmpeg_check::an_empty_final_alac_packet_is_only_a_note` can fail (it is a test from main and untouched here); on this run it passed. The figures count the tests that passed. Only ever write a number you just measured.
>
> Earlier revisions of this file accumulated a long narrative of incremental count deltas (466 → 511 → 533 → 546 → 664 …) which had drifted from reality. That narration has been removed: the only trustworthy number is one you just measured. Guarding these counts automatically in CI is tracked in issue #71.

Per-crate, `--all-features` (measured on macOS): `meedya-analysis-block` 18 · `meedya-audio-analysis` 68 · `meedya-codecs` 47 · `meedya-composition` 389 · `meedya-core` 1 · `meedya-db` 4 · `meedya-fingerprint` 17 · `meedya-lang` 120 · `meedya-library-import` 30 · `meedya-lyrics` 163 · `meedya-metadata` 747 · `meedya-providers` 201 · `meedya-sidecar` 198 · `meedya-tags-extended` 186 (add up to 2189 on macOS). With default features the figures differ in the crates whose tests depend on a feature (`meedya-composition`, `meedya-core`, `meedya-providers`, `meedya-fingerprint`, `meedya-metadata`, `meedya-sidecar`) and sum to 1586 on Linux (the per-crate figures above were measured on macOS, which runs more tests that exist only there: 8 by default, 9 with all features).

---

## Crate APIs

### `meedya-analysis-block`

The one shared implementation of the block kept in `.meedyameta` entries under
`extensions["com.meedyasuite.analysis"]` (MeedyaMuxer D-348, D-388, D-389). Compressed, scrambled
with a key built into MeedyaSuite products, sealed with a keyed check. **Not encryption**: anyone
with the key can read or forge a block; it holds only whole numbers about pictures and sound, and a
block that passes its check is still untrusted. Format: [`docs/specs/analysis-block.md`](specs/analysis-block.md).

```rust
pub type Summary = serde_json::Value;                 // an object that passes check_payload
pub fn encode_block(summary: &Summary, nonce: Option<[u8; 16]>) -> Result<String, BlockError>;
pub fn decode_block(text: &str) -> Result<Summary, BlockError>;
pub fn canonical_payload(v: &serde_json::Value) -> Result<Vec<u8>, BlockError>;
pub fn check_payload(v: &serde_json::Value) -> Result<(), BlockError>;
pub fn uses_test_key() -> bool;                        // true: built with the PUBLIC test key
pub fn key_id() -> u8;
pub enum BlockError { NotABlock, NewerVersion, UnknownKey, BadTag, TooLarge, BadCompression, BadPayload, NoRandom }
impl BlockError { pub fn reason(&self) -> &'static str }   // "not-a-block" ... "bad-payload" ("no-random": writing only)
pub const MAX_BLOCK_BYTES: usize = 262_144;           pub const MAX_UNPACKED_BYTES: usize = 4_194_304;
```

`nonce` is for tests and vectors; pass `None` in products. The key is added at build time from the
file named by `MEEDYA_ANALYSIS_KEY_FILE` (never in the repository); without it the crate uses the
public test key (feature `test-key`, on by default).

Helper program for non-Rust apps: `meedya-analysis-block encode` (JSON on stdin, base64 block on
stdout) and `meedya-analysis-block decode` (block on stdin, canonical JSON on stdout). Exit 0 on
success; on refusal exit 3 with only the reason word on stderr; `usage` exit 2; `no-random` exit 4.
Size-optimised build: `cargo build --profile release-helper -p meedya-analysis-block`.

---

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
use std::path::Path;
use meedya_codecs::{AudioCodec, ContainerFormat, ffprobe};

// Detect codec from a file (async; needs the resolved ffprobe binary path —
// see the `tool_path` module)
let info = ffprobe::detect_audio_info(&ffprobe_bin, Path::new("/path/to/song.m4a")).await;
let codec = info.and_then(|i| ffprobe::resolve_codec(&i)); // Option<AudioCodec>

// Check container compatibility
let is_compatible = ContainerFormat::M4a.supports_audio_codec(AudioCodec::Alac);
```

---

### `meedya-composition`

**PROVISIONAL.** A model of several video tracks in one file: *alternates* (camera angles, one shown at a time) and *compositions* (tracks shown together on a canvas: picture-in-picture, side by side, a grid). Built for issue #161, slice 1; the shared specification (MeedyaSuite-specs #17) is not yet reviewed, so names and the JSON layout may change. Opt-in through `meedya-core`'s `composition` feature (in `full`, not in `default`). Unrelated to `meedya_lang::presentation`, which only orders language menus. Reads and writes bytes only: no files, no media, no opacity or cropping; a view may be turned a right angle and mirrored; timing is exact seconds at normal speed (slice 4, issue #166).

- **Ids:** `AssetId`, `TrackId`, `GroupId`, `CompositionId`, `ViewId` (1 to 128 ASCII letters, digits, `. _ - :`; `new` or `TryFrom<String>`).
- **`Rational`:** exact fraction in lowest terms, bottom number 1 to 2^32; JSON text `"1920"` or `"2973/2"`. Never floating point.
- **Native facts:** `NativeTrackId` (`Mp4`, `Matroska` with `TrackUID` as decimal text of 1 or more with no leading zero (**changed:** a document with `"0"` or a leading zero such as `"007"`, accepted before, is now refused), `MpegTs`, `Rendition`), `Mp4TrackHeader` (raw `tkhd` values, never tidied; only flags `0x1` and `0x2` are read as a track's own state; `0x2` and `0x4` anywhere in a file say whether it marks tracks, D-071), `RawField`, `Provenance` (`is_actionable()` false for `Archival` and `Unknown`).
- **Model:** `VideoPresentation { schema_version, assets, tracks, alternate_groups, compositions, default_composition, companion_tracks, companion_groups, links }`, `Asset`, `VideoTrack`, `AlternateGroup`, `Composition { canvas, views }` (views are **back to front**), `View { id, source, rect, fit, rotation, mirrored, shown }` (`id: Option<ViewId>` is an optional label, unique within its composition, else error `duplicate_view_id`; not written when absent, so schema stays 1; an existing view key `id` that is not a valid identifier, `null` included, once kept as an unknown field, is now refused; an `id` alone changes nothing in an output plan), `Rotation` (`Rotate0`, `Rotate90`, `Rotate180`, `Rotate270`, clockwise; JSON `rotate0` to `rotate270`, not written when `Rotate0`; `mirrored` flips left to right first, not written when false; schema version stays 1), `ViewSource`, `Rect`, `Canvas`, `Fit`. Public structs are `#[non_exhaustive]` (build with `new`); ten levels keep unknown fields (`unknown_fields()`; the time map is the seventh, then `CompanionTrack`, `TrackLabels` and `Link`).
- **Checking:** `VideoPresentation::validate() -> Validation { errors: Vec<ModelError>, warnings: Vec<ModelWarning> }`; each has a stable `code()`. Limits are public constants (`MAX_TRACKS` and so on). One slot (a group, or a track outside any group) may be shown once per composition.
- **New identifiers after a remux (issue #170, plan step 1):** `rebind(&VideoPresentation, &[NewTrackId { track, kind: TrackKind (video, audio, subtitle, other), native_id }]) -> Result<VideoPresentation, RebindError>` (build entries with `NewTrackId::new`). All or nothing: every video and companion track listed exactly once, right kind, valid identifier, none used twice within an asset; swaps work; only `native_id` changes (document ids, `mp4_header` and `raw` stay). It checks the list against the document, not against a file: the caller states what it read from the new file. `RebindError::code()`: `invalid_document`, `missing`, `extra`, `repeated_track`, `wrong_kind`, `invalid_native_id`, `repeated_native_id`, `mixed_schemes` (MP4 and Matroska identifiers within one asset). **Known gap:** `labelled_tracks` still gives automatic selection the document track identifier for its tie-break, not the new native one (AUTO-010), so swapping two equal tracks' identifiers does not swap which is chosen.
- **Timing (slice 4, issue #166; always compiled, module `time`; decision D-054):** exact `Rational` seconds, one shared clock per composition (for one MP4/MOV file, the movie clock); all ranges half open `[start, end)`; **speed is always exactly 1** (no speed field: a later speed changes what a segment means, so it must raise the schema version). `TimeRange { start, end: Option }` (an open end is `None`, not written), `TimeSegment { start, end, source_start }` (from composition `start` to `end` the track plays its media from `source_start`; the source end is not stored; gaps are not stored), `TimeMap { provenance, segments }` (keeps unknown fields). New optional fields, schema stays 1 and earlier JSON is unchanged: `VideoTrack.time_map` (absent = timing **not stated**, not "starts at 0") and `View.shown` (the author's schedule; absent = whenever the source has a picture; an empty list is an error). A view is visible where **both** say so. Calculations on a map: `source_at(t)`, `composition_at(s)` (several answers = media used again), `extent()`, `start_offset()` (negative = pre-roll skipped), `covered()`, `gaps(within)`, plus `union_extent`, `common_extent` (while an input is open, the real common end may be earlier) and `visible_ranges(map, shown)`; `View::is_shown_at(t)`; `TimeRange::contains`. **Exact or refused:** an argument beyond ±`MAX_TIME_SECONDS` (100,000,000 s) is `TimeError::OutOfRange`; an answer whose reduced bottom number is above 2^32 is `TimeError::NotExact`, never rounded; a hand-built map never panics. New checks: errors `empty_time_map`, `invalid_time_segment`, `empty_shown`, `invalid_shown_range`; warnings `timing_incomplete` (some of a composition's tracks have a time map, some do not) and `separate_timelines` (the `Native`/`Translated` maps come from two or more assets: nothing proves the files share a zero). Limits `MAX_TIME_SECONDS`, `MAX_TIME_SEGMENTS_PER_TRACK` (4096), `MAX_SHOWN_RANGES_PER_VIEW` (1024). Not covered: decoding, frame or packet times, sound, a speed other than 1 (#177), lining up two files' clocks (#178).
- **JSON:** `from_json`, `from_json_unchecked`, `to_json`, `DocumentError`, `SCHEMA_VERSION` (1), `MAX_DOCUMENT_BYTES` (1 MiB). An unsupported version (including 0) is refused; keep the original bytes.
- Known limit: an unknown whole number above 2^64-1 in a kept unknown field becomes a decimal in `serde_json`.
- **Feature `isobmff`** (off by default; no new dependency; `meedya-core` feature `composition-isobmff`, in `full`): module `isobmff`, `read_layout(&[u8]) -> Result<Mp4Layout, IsobmffError>`. **Read-only, bytes only.** Returns `brand` (`ftyp`: `Brand { major, minor_version, compatible }`, `is_quicktime()`), `movie` (`MovieHeader { version, timescale, matrix: [i32; 9] }`), and for each **video** track (`hdlr` `vide`) a `VideoTrackFacts { track_id, tkhd_version, header: Mp4TrackHeader, width/height: Rational, media_timescale, edit_list: Option<EditList>, references: Vec<TrackReference> }`; `duplicate_track_ids` (reported, not refused) and `track_count`. `EditEntry { segment_duration, media_time, rate_integer, rate_fraction }` for `elst` versions 0 and 1. Every number is exactly as stored; nothing is tidied; no picture-in-picture verdict is drawn from a matrix; `tkhd` flag `0x8` is **not interpreted** (ISO 14496-12 meaning not confirmed: the standard is paid).
- **Refusals** (`IsobmffError`, each with a stable `code()`): `truncated`, `bad_box_size`, `box_exceeds_input`, `too_deep`, `limit_exceeded`, `missing_box`, `unsupported_version`, `malformed`. Box sizes 0 (to the end) and 1 (64-bit) are handled. The input must hold the whole box structure (a box claiming more than the buffer holds is refused). Public limits: `MAX_NESTING_DEPTH` 8, `MAX_BOXES` 1,000,000, `MAX_TRACKS` 256, `MAX_EDIT_ENTRIES` 4,096, `MAX_REFERENCE_TYPES` 64, `MAX_REFERENCED_IDS` 4,096, `MAX_COMPATIBLE_BRANDS` 1,024. Only `moov`, `trak`, `mdia`, `edts` and `tref` are entered, from their proper parent; all else is skipped by size, so work grows with input size. A second copy of `ftyp`, `moov`, `tkhd`, `mdhd`, `hdlr` or `elst` is ignored.
- **Feature `isobmff`, module `mp4_translate`** (issue #165; calculation only, exact whole numbers, no floating point, never panics): `place_track(&Mp4TrackHeader, &[i32; 9]) -> Result<Placement { rect, rotation, mirrored }, NotTranslated>` works out the final place from the track matrix then the movie matrix (row convention, 16.16, `u v w` flat; shear and free angles refused with `not_right_angle`; a value that needs a bottom number above 2^32 is refused as `not_exact`, never rounded; beyond the model's limit `out_of_range`; codes `perspective`, `scale_term_not_one`, `zero_size`, `not_right_angle`, `not_exact`, `out_of_range`). `translate_layout(AssetId, &Mp4Layout) -> Result<Mp4Translation, TranslateError>` returns a self-contained `VideoPresentation` for one file (video tracks `track-<id>`, native alternates groups `alt-<number>`, composition `file-layout` with `Provenance::Translated`, every view `Stretch`, canvas = bounding box moved to 0, 0 with the amount taken off in `origin`), each track's own `TrackPlacement`, and `warnings` (`group_placements_differ`, `layer_tie`). All or nothing: when a shown track cannot be placed, several shown members of a group disagree, there are over 64 views or the canvas side is over 65,536, there is **no** composition and `no_composition` says why (`no_shown_track`, `track_not_translated`, `group_placements_differ`, `too_many_views`, `canvas_too_large`). `plan_headers(&VideoPresentation, &CompositionId) -> Result<HeaderPlan, PlanError>` works out header values (identity movie matrix; front view layer 0; nearest, halves toward plus infinity) and reports every `Difference` (`placement`, `fit`, `canvas`) found by reading the plan back with `place_track`; it writes nothing. Nothing here says picture-in-picture: a position does not prove it. **Shown** means flags `0x1` and `0x2`; when no track in the file, of any kind, has `0x2` or `0x4` (Apple `avconvert` `.mp4`/`.m4v`), flag `0x1` alone is enough (D-071; before this such files gave `no_shown_track`). Known limit: `avconvert` drops the marks on copying, so a picture hidden in the source (`0x1` without `0x2`) can read as shown in the copy; no `qt  ` file of this kind has been seen. NOT RUN: the ISO 14496-12 text (paid) and any player.
- **Feature `isobmff`, module `mp4_timing`** (issue #166; exact whole numbers, never panics): `track_time_map(&Mp4Layout, track_id) -> Result<Mp4Timing { time_map, warnings }, TimeNotTranslated>` works out one video track's time map (provenance `Translated`) from its edit list: an edit's length is in **movie** ticks and its media time in **media** ticks; media time -1 is an empty edit (a delay); no edit list means the whole media from 0 (open end when the length is not known: missing, 0, all ones, or a fragmented file). Only speed 1 is translated: refused with the reason (`unknown_track`, `duplicate_video_track_id`, `no_media_timescale`, `zero_timescale`, `empty_edit_list`, `only_empty_edits`, `negative_media_time`, `dwell`, `rate_not_one`, `zero_length_edit` except a last zero-length edit of a fragmented file, which is an open segment, `out_of_range`). Warnings: `edit_past_media_end`, `trailing_empty_edit`. `translate_layout_with_timing(AssetId, &Mp4Layout) -> Result<TimedTranslation { translation, timings }, TranslateError>` is `translate_layout` plus each track's `time_map` where timing worked; a timing failure keeps the composition (the reason is in `timings`); it never sets `shown`. `translate_layout` and `plan_headers` do not change (`plan_headers` plans position only). Not compared: the `mvhd` and `tkhd` durations. From memory, NOT CONFIRMED (ISO 14496-12 is paid): rate 0 as a dwell, `mvex` marking a fragmented file, last edit length 0 meaning "the rest", all ones meaning "not known". No player was tested.
- **Links and labels (slice 5, issue #167; always compiled, modules `labels` and `links`; decision D-055; depends on `meedya-lang`, re-exported as `LanguageTag`, `Role`, `TagKind`, `TagNote`):** sound, subtitle and other tracks are **companion tracks**, kept in their own lists so an older reader never mistakes one for a picture: `VideoPresentation.companion_tracks: Vec<CompanionTrack { id, asset, kind: CompanionKind (audio, subtitle, other), native_id, mp4_header, raw, labels }>`, `companion_groups` (groups of companion tracks: play at most one) and `links: Vec<Link { from, to: LinkTarget, kind: LinkKind, provenance, evidence }>`; `VideoTrack.labels` too. All new fields are optional and not written when empty: **schema stays 1**, earlier JSON is unchanged. One identifier space covers video and companion tracks; `alternate_groups` and view sources still name video tracks only. `TrackLabels { language, original, default, roles, title }` — each a `Stated<T> { value, provenance, evidence }` (the file's own words). **Not stated is not "none":** an absent `labels`, `language` or `roles` means the file does not say; a stated empty `roles` list means the main programme or full subtitles; `und` means not known. A title is for people only and is never read for a role or a language. Forced is `Role::Forced` only. **No new sign-language role:** the picture's language tag (for example `bfi`) and a `sign_language_for` link say it. `LinkKind`: `sound_for`, `subtitles_for`, `commentary_on`, `audio_description_of`, `sign_language_for`, `default_subtitles`, `forced_subtitles`, `fallback_for` (read "`from` is the `kind` `to`"; fallback means one or the other, never both). `LinkTarget`: `track`, `alternate_group`, `view { composition, source }` (a view has no identifier; it is named by its composition and source) or `composition`. Links are **stated, never inferred** from order, numbers, names, titles or matching languages. Functions: `read_language(field, raw)`, `TrackLabels::language_tag()`, `VideoPresentation::links_for_view(composition, source) -> Vec<ViewLink { link, scope: LinkScope }>` (actionable links, document order, not an order of preference), `unlinked_tracks()`, `labelled_tracks(kind) -> Vec<LabelledTrack>` (implements `meedya-lang`'s `LanguageItem`, `RoleItem`, `TrackItem`, `PresentationItem` and `SelectableTrack`, so stored order, menu order and automatic choice stay `meedya-lang`'s; with `roles_stated` false an app should show the track as unlabelled). New errors: `repeated_role`, `link_to_itself`, `invalid_link_ends`, `duplicate_link`, `several_link_targets`, `fallback_shown_too`, `link_cycle` (plus the existing ones for companion tracks and groups); new warnings: `language_not_recognised`, `language_not_canonical`, `language_doubt`, `mixed_companion_group`, `default_disagrees`, `role_disagrees_with_link`. Limits: `MAX_COMPANION_TRACKS` 256, `MAX_COMPANION_GROUPS` 256, `MAX_LINKS` 1024, `MAX_EVIDENCE_FIELDS` 16, `MAX_ROLES_PER_TRACK` 16, `MAX_TITLE_BYTES` 1024, `MAX_LANGUAGE_BYTES` 256.
- **Feature `isobmff`, module `mp4_links`** (slice 5; read only): the reader now also returns each track's `mdhd` language and first `elng` (`ExtendedLanguage`), and `Mp4Layout.other_tracks` / `unreadable_other_tracks` for sound, subtitle and other tracks (a bad `tkhd` there is counted, never refused). `translate_layout_with_links(AssetId, &Mp4Layout) -> Result<LinkedTranslation { timed, notes }, TranslateError>` is `translate_layout_with_timing` plus companion tracks `track-<id>` (`soun` audio; `sbtl`, `subt`, `clcp` subtitle; everything else other), native companion groups `alt-<n>-audio` / `alt-<n>-subtitle`, each track's language (`elng` first when valid, else `mdhd`; Macintosh codes below `0x400` give `und` and a note, **never English**), a `clcp` track's role `sdh`, and the links the file states through track references: `fall` (the named track `fallback_for` the holder), `folw` (`default_subtitles`), `forc` (`forced_subtitles`, and the named track gets the role `forced`), `clcp` (`subtitles_for`). Every other reference type (`sync`, `subt`, `chap`, `cdsc`, `tmcd`) is reported as `unknown_type`: **an MP4 sound track normally ends up unlinked, and that is the honest answer.** Notes (`LinkNote`, at most 1024 then one `notes_cut`) say what was left out and why (`NotLinked`: `missing_track`, `ambiguous_track`, `itself_referenced`, `unknown_type`, `wrong_track_kinds`, `several_targets`, `cycle`); over 1024 links none is kept (`too_many_links`). Not read: titles (`tnam`), characteristics (`tagc`), `txas` (#180); the ISO `subt` reference (#181, meaning NOT CONFIRMED); Macintosh language codes (#182); the timing of sound and subtitle tracks (#183). No player was tested.
- **Feature `mp4-write`** (issue #171 plan step 8; off by default; needs `isobmff` and `output-plan`; no new dependency; `meedya-core` reaches it through `composition-mp4-save`). Module `mp4_write`, **calculation only: nothing is read from or written to disk**; saving is `mp4_save` below. `plan_mp4_changes(ftyp: &[u8], moov: &[u8], moov_offset: u64, &VideoPresentation, &OutputPlan) -> Result<Vec<ByteChange { file_offset, old_bytes, new_bytes, field: HeaderField, track: TrackId }>, Mp4WriteError>`: sorted, never overlapping, old and new the same length; empty when nothing needs to change. Only `tkhd` flag bits `0x1`/`0x2`, layer, alternates number, matrix, width and height ever change; the `mvhd` (movie) matrix never does. Sound and subtitle tracks only have bit `0x1` changed (a change to their groups, or switching on one without bit `0x2`, is refused; **exception:** when no track in the file has bit `0x2` or `0x4`, as in an Apple `avconvert` `.mp4`/`.m4v`, bit `0x2` is neither required nor added for any track, and only bit `0x1` is used — the reader follows the same rule, so it reads the written layout back, D-071); pictures are left alone when pictures, groups and layouts are as read. A picture matrix changes only for a layout that differs from the file's own or with an allowed loss naming it, and every view of the written layout keeps a track switched on. The document must be the one `translate_layout_with_links` read from this file (then edited; track ids `track-<number>`), `moov` must be the file's only one (the caller's job), and the plan must be for the same container. `Mp4WriteError::code()`: `plan_blocked`, `plan_invalid`, `wrong_container`, `no_file_type_box`, `no_movie_box`, `movie_box_repeated`, `movie_box_too_large` (over `MAX_MOVIE_BOX_BYTES`, 64 MiB), `file_type_box_too_large`, `movie_matrix_set` (the movie matrix is not "no change" and a picture would be written), `compressed_movie_header`, `unreadable_file`, `bad_movie_header`, `bad_track_header`, `bad_track_number`, `tracks_differ`, `file_changed_since_read`, `needs_remux` (time map, label other than the default mark, link, movie timescale, new or dropped track), `plan_contradicts_document`, `layout_not_storable`, `difference_not_accepted` (a rounded place, a fit, a canvas change or an unasked matrix change needs its allowed loss in the plan), `size_may_not_be_pixels` (flag `0x8` on a picture whose matrix or size would change, file not QuickTime), `shown_together_share_group`, `no_free_group_number`. No player was tested, and ISO 14496-12 (paid) was not read.
- **Feature `matroska`** (slice 6, issue #168; decision D-056; off by default; no new dependency, does not need `isobmff`; `meedya-core` feature `composition-matroska`, in `full`): module `matroska`, **read-only, bytes only**. `read_tracks(&[u8]) -> Result<MkvLayout, MatroskaError>` reads a whole file; `read_tracks_from_pieces(file_len, &[FilePiece { offset, bytes }])` reads parts of one (`file_len` `u64::MAX` = not known): if more is needed the answer is `MoreNeeded { from, at_least }`, the caller reads that range, adds it as another piece and calls again (a range lies inside one piece; nothing is kept between calls; at most `MAX_PIECES` 64). It finds `Tracks` without reading the film: it walks the Segment's children by size and **stops at the first Cluster** (RFC 9559 section 6.1), using a `SeekHead` entry when `Tracks` is later; no Cluster is entered. `MkvLayout { doc_type: DocType (Matroska, WebM), doc_type_version, doc_type_read_version, segment_size_known, cut_short, tracks: Vec<MkvTrackFacts> }`; a cut-off film is not refused when the track list is whole. `MkvTrackFacts { entry, track_number, track_uid, track_type, enabled/default/forced: OrDefault { value, stored }, hearing_impaired, visual_impaired, text_descriptions, original, commentary, name/language/language_bcp47/codec_id: Option<MkvText>, video: Option<MkvVideoFacts>, operation: Option<TrackOperation>, deprecated }`; `MkvVideoFacts` has the pixel size, crops, display size and unit, interlacing, `stereo_mode`, `alpha_mode`, `has_projection` and `display_size()`; `TrackOperation { combine_planes: Option<Vec<TrackPlane { uid, plane_type }>>, join_blocks: Option<Vec<u64>> }`. Numbers are exactly as stored (`TrackUID` exact to 2^64-1); only structure is refused; an RFC default is `OrDefault { stored: false }`; zero bytes means the default, else 0. Withdrawn elements go in `deprecated` and are never used (`DeprecatedValue::Number` or `Bytes { length }`, so a stored web address is not handed on). `CRC-32` is skipped and **not checked**. `MatroskaError` (`code()`): `not_ebml`, `truncated`, `more_needed`, `bad_element_id`, `bad_element_size`, `unknown_size`, `element_exceeds_parent`, `bad_length`, `missing_element`, `bad_seek`, `unsupported_doc_type`, `unsupported_version`, `limit_exceeded`. Limits: `MAX_ELEMENTS` 1,000,000, `MAX_HEADER_BYTES` 65,536, `MAX_SEEK_HEAD_BYTES` 1 MiB, `MAX_TRACKS_BYTES` 16 MiB, `MAX_TRACK_ENTRIES` 256, `MAX_PLANES`, `MAX_JOINED_TRACKS` and `MAX_DEPRECATED` 64, `MAX_TEXT_BYTES` 4,096, `MAX_PIECES` 64. Module `mkv_translate`: `translate_matroska(AssetId, &MkvLayout) -> Result<MkvTranslation, MkvTranslateError>` gives `presentation` (video tracks in `tracks`, sound, subtitle and other tracks in `companion_tracks`, ids `track-<uid>` with a Matroska `native_id`, or `entry-<N>` with none when the UID is missing, 0 or used twice; the track is kept), `stereo`, `joined`, `disabled` (tracks with `FlagEnabled` 0, kept) and `notes` (`MkvNote`, at most `MAX_MKV_NOTES` 1024 then one `notes_cut`). **No composition, alternates group, companion group, link or time map is ever made**: Matroska states none, and two video tracks may be angles, a 3D pair or a small picture. Labels: `LanguageBCP47` always wins over `Language` (no falling back; absent `Language` is `eng`, translated, evidence `Language (default)`); roles from the flags (TRACK-010: `audio_description`, `commentary`, `sdh`, `forced` for subtitles only, `other` for `FlagTextDescriptions`; stated empty only when all four of the other flags are stored 0); a name is the title and is never read for a role or language. **`default: true` is common** (the RFC default is 1) and means "may be picked automatically", not "the one to pick". 3D: `StereoKind::Packed { mode }` (both eyes in one track; a `matroska` file below DocTypeVersion 3 gives `stereo_mode_old_meaning` instead), `StereoKind::Planes(Vec<PlaneLink { plane: PlaneKind, uid, track }>)` (one track per eye) and `JoinedTrack { track, parts: Vec<JoinedPart> }` (the same track in several parts) are **reported apart from the document**, because the model has no word for them (schema stays 1; follow-up #185); **an app must not offer `stereo` planes as camera angles**. `OperationFault`: `no_uid`, `itself_referenced`, `missing_track`, `ambiguous_track`, `not_video`. Notes: `track_uid_unusable`, `track_number_unusable`, `track_type_not_mapped`, `language_unreadable`, `language_not_recognised`, `language_fields_disagree`, `flag_out_of_range`, `flag_not_for_this_track`, `name_unreadable`, `name_too_long`, `stereo_mode_old_meaning`, `unknown_value`, `not_in_webm`, `withdrawn`, `operation_not_linked`, `notes_cut`. Not read: Clusters and blocks, timing (#186), chapters, editions and tags (#187), attachments (#188), checksums (#189), audio settings, colour, encryption. UIDs and languages were checked against `mkvmerge -J` on files made with FFmpeg and mkvmerge on 29 December 2026; no player was tested.
- **Feature `mp4-save`** (issue #171 plan step 10; decision D-066; off by default; needs `mp4-write`; adds `meedya-metadata` and `sha2`; `meedya-core` feature `composition-mp4-save`, in `full`, not `default`, turns `metadata` on; **not yet reviewed**). Module `mp4_save`: `save_mp4_layout(path: &Path, &VideoPresentation, &OutputPlan, &meedya_metadata::SaveSettings, Option<&PendingRetry>) -> Result<Mp4SaveOutcome, Mp4SaveError>`. **Never edits in place**: it goes through `meedya_metadata::save_with_typed_change` (hard links, permissions, retries and cancel follow its settings). `ftyp` (which must come first) and the one `moov` are read **from the temporary copy** and given to `plan_mp4_changes`, so a file that no longer matches the document is refused. Before the copy replaces the file: every old byte matched; the changed copy has the same length and, with the planned ranges as zeros, the same SHA-256 as the copy had before the change (so nothing outside those ranges changed); the new bytes are there; this crate's reader finds the planned picture headers and, when a layout is written, makes from them a layout with the planned views (sources, group members, order, turn, mirroring, and the planned places, whose rounding the plan accepted); the safe save's media check passes. **Groups:** the members of a group view must lie in exactly the same place. When their stored sizes would round differently, `plan_headers` takes a length all of them can hold, at most one scale step of the largest member from the view's (so even a member that was exact may then be rounded, and the plan lists it). Where there is none (unrelated sizes such as 854 and 1920 wide) nothing is saved (`not_saved`). Input and output errors are tried again as the safe save's own (D-016). A file that cannot be verified is diagnosed on the file the save works on (links and aliases followed). `Mp4SaveOutcome`: `Unchanged` (nothing to change, file not replaced) or `Saved { changes: Vec<ByteChange> }`. `Mp4SaveError`: `Refused(Mp4WriteError)` or `NotSaved(Box<SaveFailure>)`; `code()` `refused`, `not_saved`. A file is copied even to find that nothing needs to change, so a read-only file or a full drive is reported then too. Refused: a second `moov`, no `ftyp` (old MOV), bytes after the last whole box. Fragmented files made by `ffmpeg` were saved. Tests use files made by `ffmpeg`; where installed, `ffprobe`, `MP4Box`, `mediainfo` and `exiftool` read the same position, turn and order back. **No player was tested.** The sidecar fingerprint is not updated here (a later step).
- **Feature `output-plan`** (slice 7, issue #169; decision D-057; off by default; needs `isobmff`, works with or without `matroska`; no new dependency; `meedya-core` feature `composition-output`, in `full`, not `default`). **Calculation only: no file is read or written, nothing is encoded.** Modules:
  - `capability`: `capabilities() -> &'static [Cell]` (19 `Feature`s x 4 `Container`s `Mp4`, `Mov`, `Matroska`, `WebM` = 76 cells), `capability(feature, &container)`, `CAPABILITY_VERSION` 1. A `Cell` says what the **format** can hold (`Holds`: `Native`, `Subset`, `NotMapped`, `No`), what **this library** does (`recognise`, `preserve`, `inspect`, `author`, `execute`: `Level` `Yes`, `Partial`, `No`, `NotMeasured`), the `Evidence` (`Standard`, `Measured`, `Unverified`) and the issue it waits for. **`author` is `No` in every cell and `execute` is `NotMeasured` in every cell:** nothing is written before slice 9 and no player was tested; no text claims a player plays or honours anything. `Codec` (`from_matroska_id`) and `codec_support(&Codec, &Container) -> CodecSupport` (`Held`, `NotHeld`, `NotChecked`: not on a checked list is unknown, not "no").
  - `source_facts`: `SourceFacts` (source container, per-track `TrackFacts` with codec, HDR, `media_end`, `media_timescale`, eyes-in-stream; `three_d`, `joined`, `unreadable`, `not_examined`, and `as_read`, the document as the reader first made it), `SourceFacts::from_mp4(&Mp4Layout)` and (with `matroska`) `from_matroska(&MkvLayout)`.
  - `output_plan`: `plan_output(&VideoPresentation, &SourceFacts, &Target, &OutputOptions) -> Result<OutputPlan, OutputPlanError>`. `OutputOptions { mode: OutputMode (Native, TracksWithRecord, AlternatesOnly, Flatten, Hybrid), loss_policy: LossPolicy (Refuse by default, Allow(set), allow_minor()), composition, leave_out, main_video, group_choice }`. `OutputPlan { items, losses, blockers, warnings, new_tracks, not_automatic, allowed_losses, .. }` with `can_proceed()`, `needs_encode()`, `to_json()` / `from_json()` (schema 2; a saved schema 1 plan is refused, `MAX_PLAN_BYTES` 16 MiB). **Every item of the document and the facts appears once**, in order, as `CopyNative`, `CopyTranslated`, `KeptAsRecord` or `Dropped(LossCode)`; each drop has a `Loss` (42 stable `LossCode`s, `Severity` `Minor`/`Serious`; request-only codes such as `track_left_out` are allowed by the request; `target_not_supported`, `track_not_held` and `codec_not_known` can never be allowed). A plan with a loss nobody allowed is **blocked** (`Blocker`: `LossesNotAllowed`, `RelationNotStated`, `MemberNotChosen`, `RecordMissing`, `RecordUnavailable { problem }`); the blocked plan is the report. Tracks and links are never invented; an ordinary one-picture file costs no loss; an encode (`new_tracks`) happens only when asked for; **Layout record** (issue #170, D-067): `OutputOptions.record: RecordPlace { NotOffered (default), Ready, Unavailable(RecordProblem) }`; `RecordProblem` (`code()`, `ALL`): `disabled`, `no_folder_access`, `not_writable`, `read_only_manifest`, `entries_conflict`, `over_limit`, `no_entry`, `unreadable`, `newer_record`, `unstorable`. Used only by `TracksWithRecord` and `Hybrid`: something waiting on a record (`waiting_for` `#170`) is `KeptAsRecord` when `Ready` **and stays a loss** with `Loss.kept_in_record: true`, needing the same approval; `Unavailable` blocks with `RecordUnavailable`; `NotOffered` blocks with `RecordMissing` (so a hybrid that draws a new picture needs a record place). Neither blocks when a record would hold nothing. Even when `Ready`, the plan blocks with `unstorable` when the source (which the record also keeps) has something a sidecar cannot store (`unstorable(&doc) -> Option<Unstorable { Fraction, IntegerTooLarge, TooDeep, TooLarge }>`, `MAX_STORED_DEPTH` 58; the sidecar writer asks the same function), and with `over_limit` when the fallback picture's track, link or bytes would take the record past a model limit. `record_document(&doc, &items)` is what the record holds: a layout or group that lost part of itself, and `not_read` items, are plain losses. `validate_plan` also finds `kept_without_loss` and `kept_claim_not_possible` (which includes a kept loss carrying a code its item cannot have, and a record that could not be written). The table's `LayoutRecord` cells are `Subset` (`Unverified`, draft extension); MP4/MOV `author` is `Partial` for `Layout`, `PlainPicture`, `VideoAlternates`, `AutomaticChoice`; `execute` stays `NotMeasured`; `CAPABILITY_VERSION` 2. `PlanWarning` lists what was not checked (and `SamplesNotBitForBit`, `MadeAutomatic`). `validate_plan(&doc, &facts, &plan) -> Vec<PlanFault>` checks the accounting and seven more kinds of plan that cannot be true (`claim_not_possible`, `layout_mismatch`, `nothing_automatic`, `dropped_track_named`, `new_track_without_layout`, `time_not_held`, `turn_not_named`); `source_items`. `OutputPlanError` (`code()`): `unsupported_schema`, `invalid_document`, `several_assets`, `invalid_facts`, `unknown_track`, `unknown_composition`, `not_actionable`, `composition_not_chosen`, `no_composition`, `invalid_request`, `fallback_not_stated`, `cannot_be_allowed`, `invalid_result`. `SourceFacts` now also holds `not_read` (what the reader saw but could not put in the document: `NotRead`, `NotReadKind`, `MAX_NOT_READ` 2048; each is an item, `ItemRef::NotRead(i)`), `movie_timescale`, and per track `first_picture` / `last_picture` (read from `stts`/`ctts` by `isobmff`'s `PictureTimes`, `VideoTrackFacts.picture_times`; none for a fragmented file). New loss code `trim_not_checked` (Minor) when a Matroska trim cannot be checked. Limits: `MAX_PLAN_TEXT_BYTES` 256, `MAX_UNREADABLE` 512, `MAX_THREE_D` 256, `MAX_JOINED` 256, `MAX_FRAME_RATE` 1000. Not here: muxing, encoding, any file (slice 9), storing the record itself (`meedya-sidecar`), codec or bit-rate choice. Follow-ups: MP4/MOV codecs, HDR and 3D marks from `stsd`; rotation, crop, display size and alpha mapping between MP4 and Matroska; `LanguageBCP47` in WebM; measured player results.
- Plan and rules: `docs/plans/issue-161-multiview-plan.md`, `docs/plans/issue-161-slice3-spec.md`, `docs/plans/issue-161-slice5-spec.md`. Decisions: D-051, D-052, D-053, D-054, D-055, D-056, D-057.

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
| `sidecar` | `meedya-sidecar`, re-exported as `meedya_core::sidecar` (PROVISIONAL; in `full`) |  |
| `sidecar-files` | `sidecar` + `meedya-sidecar/files` (load, save, preflight on disk; brings in `meedya-metadata`; in `full`) |  |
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
pub use meedya_metadata::{CommonTag, IdentifierType, MetadataError, TagRegistry};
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

### `meedya-audio-analysis`

Works out a track's tempo (beats per minute) and musical key by listening to the audio itself. Returns what it found and how sure it is — writing tags is the caller's job, as with `meedya-fingerprint`.

**Stability: Experimental.** The confidence figures have been calibrated against generated test signals, not against a large body of real music, so the thresholds may move.

#### The rule that shapes the whole crate

**It refuses rather than guesses.** A wrong tempo written into somebody's music is worse than none at all: it is hard to notice, annoying to undo, and other software will simply trust it. So every answer comes with a confidence, and the caller is expected to write nothing below a threshold. Noise, silence, and a track that genuinely could be read as either 70 or 140 beats per minute all come back with low confidence by design.

The caller should also **read any tempo already in the file first and skip the analysis entirely if one is present**. Somebody who beat-matched a track by hand has better information than any detector, and skipping saves the work as well.

#### Public re-exports

```rust
pub use error::AnalysisError;
pub use key::KeyEstimate;
pub use signal::MonoSignal;
pub use tempo::TempoEstimate;
pub use {AudioAnalyser, AudioAnalysis, detect_key, detect_tempo};
pub use {DEFAULT_MAX_ANALYSIS_SECONDS, DEFAULT_MAX_BPM, DEFAULT_MIN_BPM};
```

#### `AudioAnalyser`

```rust
impl AudioAnalyser {
    pub fn new() -> Self;
    pub fn with_max_duration(self, seconds: f64) -> Self;
    pub fn with_tempo_range(self, min_bpm: f64, max_bpm: f64) -> Self;
    pub fn with_tempo(self, enabled: bool) -> Self;
    pub fn with_key(self, enabled: bool) -> Self;

    #[cfg(feature = "decode")]
    pub fn analyse_file(&self, path: &Path) -> Result<AudioAnalysis, AnalysisError>;
    pub fn analyse_samples(&self, interleaved: &[f32], channels: u16, sample_rate: u32)
        -> Result<AudioAnalysis, AnalysisError>;
}
```

**These are ordinary functions, not `async`.** The work is entirely processor-bound and never waits for anything. An `async` function that computes without pausing blocks the worker thread it lands on for its whole duration, while its signature tells the caller it is cheap to await. Async callers should use `spawn_blocking`, exactly as they already do for `meedya-fingerprint`'s fingerprint generation.

#### What comes back

```rust
pub struct AudioAnalysis {
    pub tempo: Option<TempoEstimate>,
    pub key: Option<KeyEstimate>,
    pub analysed_seconds: f64,
    pub truncated: bool,
    pub working_sample_rate: u32,
}
```

`None` means "could not work it out at all". `Some` with a low confidence means "worked something out, but do not trust it". They are deliberately not two separate optional fields, so a value without a confidence cannot be represented.

`TempoEstimate` carries `bpm`, `confidence`, and three diagnostics — `prominence`, `segment_agreement`, and an optional `rival_bpm`/`rival_score`. The rival is the other tempo the audio could plausibly be, which is what makes an ambiguous track visibly ambiguous rather than silently halved.

`KeyEstimate` carries a `MusicalKey` from `meedya-tags-extended` — not a string, so it round-trips traditional, Camelot and Open Key notation and matches what the tag writer takes. Plus `confidence`, the raw `correlation`, the `runner_up` key, and `tuning_cents` for recordings that are not at concert pitch.

#### Honest expectations

Key detection by this method is roughly **65 to 75% accurate on real polyphonic music**. Combined with the refusal rule, that means **a large share of real tracks will come back with no key**. That is correct behaviour, not a shortfall — but it does mean key should not be expected on most tracks.

Tempo is considerably more reliable on music with clear percussion, and correspondingly less so on ballads, ambient and classical, where low confidence is the honest answer.

#### Features

`decode` (**on by default**) brings in the audio decoder so `analyse_file` works. Turn it off if you already have decoded samples in hand and only want `analyse_samples` — that skips compiling the decoding stack entirely.

Note that the decoder has no Opus support, and high-efficiency AAC decodes as its core layer, so expect reduced bandwidth there. Neither affects the analysis, which only looks below 5 kHz.

### `meedya-fingerprint`

Audio fingerprinting and loudness analysis. Returns analysis results — callers handle tag-writing (typically via `meedya-metadata::tag_io::write_acoustid_tags` and `write_replaygain_tags`; on an M4A file both are refused, because an M4A file has no atom for the AcoustID item or the reference loudness they always write — write the other fields with `write_tags` there).

#### Public re-exports

```rust
pub use acoustid::{AcoustIdClient, AcoustIdResult};
pub use error::FingerprintError;
pub use replaygain::{
    AlbumGainResult, ReplayGainAnalyzer, ReplayGainResult,
    DEFAULT_REFERENCE_LEVEL, DEFAULT_ANALYSIS_TIMEOUT
};
```

#### `AcoustIdClient`

AcoustID API client with built-in rate limiting (3 requests/second per the AcoustID terms). Returns `AcoustIdResult` containing matched MusicBrainz recording IDs and scores.

`AcoustIdClient` itself only performs the HTTP lookup — it takes an already-computed fingerprint string. Producing that fingerprint is a **separate, non-default** step: see `chromaprint` below.

```rust
impl AcoustIdClient {
    pub fn new(api_key: String) -> Self;
    pub fn with_base_url(api_key: String, base_url: impl Into<String>) -> Self;
    pub async fn lookup(&self, fingerprint: &str, duration_secs: u32) -> Result<AcoustIdResult, FingerprintError>;
    pub async fn rate_limit_delay();
}
```

`with_base_url` points the client at a caller-supplied endpoint instead of the real `api.acoustid.org` — useful for test mocking (e.g. against a `wiremock` server). `new` is unchanged and delegates to it with the real API URL, mirroring the `with_base_url` convention used throughout `meedya-providers`.

**Lookups are POST, not GET (#87).** `lookup` sends `client`, `meta`, `fingerprint` and `duration` as a form-encoded POST body, not as a GET query string. A compressed Chromaprint fingerprint scales with track duration, and DJ mixes / continuous albums — core MeedyaSuite content — routinely produce base64 blobs that reach several KB, well past the ~8KB URL length many proxies and CDNs cap. AcoustID's own docs direct clients to POST for fingerprint lookups. This also moves the API key out of the URL entirely (it now travels in the body, not a `client` query parameter), which is strictly better for the #80 leak class than a key sitting in a URL that gets logged, cached, or captured by an intermediary. Response parsing, `NoMatch` handling and score semantics are unchanged — this was a transport-only change.

#### `chromaprint` — fingerprint generation (opt-in feature)

Fingerprint generation is **not** compiled in by default (`meedya-fingerprint`'s `Cargo.toml` declares `default = []`). It is gated behind the `chromaprint` Cargo feature, which pulls in `rusty-chromaprint` (pure-Rust Chromaprint port) + `symphonia` (pure-Rust audio decode) + `base64` — a real compile-time and binary-size cost that consumers who only want the AcoustID HTTP client or the ReplayGain analyser shouldn't have to pay:

```toml
meedya-fingerprint = { git = "https://github.com/MWBMPartners/MeedyaSuite-core", features = ["chromaprint"] }
```

With the feature enabled, the crate root additionally exposes:

```rust
#[cfg(feature = "chromaprint")]
pub use chromaprint::generate_fingerprint;
```

No external `fpcalc` binary is required either way — this is the path that enables AcoustID support on platforms (e.g. ARM Linux) where no `fpcalc` binaries exist. `meedya-core` does **not** forward this feature — a consumer going through the facade needs `meedya-fingerprint` as a direct dependency to opt in. See MWBMPartners/MeedyaDL#353 Phase 3 for the consumer migration.

#### `ReplayGainAnalyzer`

EBU R128 loudness measurement. Computes track gain + peak; aggregates multiple tracks into `AlbumGainResult` for album-mode normalisation. Reference level defaults to `DEFAULT_REFERENCE_LEVEL` (-18 LUFS).

```rust
pub const DEFAULT_ANALYSIS_TIMEOUT: Duration; // 600s
impl ReplayGainAnalyzer {
    pub fn with_reference_level(self, level: f64) -> Self;
    pub fn with_timeout(self, timeout: Duration) -> Self;
}
```

**Subprocess timeout.** `analyze_track` shells out to FFmpeg, and that call is bounded by
`DEFAULT_ANALYSIS_TIMEOUT` (10 minutes), overridable with `with_timeout`. On expiry the
child is **SIGKILLed** (`kill_on_drop`) rather than left running, and the call returns
`FingerprintError::FfmpegTimeout { seconds }`.

The default is deliberately far longer than the 30s used by `meedya-codecs`' `ffprobe` /
`mediainfo` wrappers: `ebur128` decodes the *entire* file, so a two-hour DJ mix on a slow
volume can legitimately take minutes, whereas `ffprobe` only reads headers. Tune it with
`with_timeout` if your media profile differs — library code cannot know it.

`FingerprintError::FfmpegTimeout` is distinct from `FfmpegError` precisely so callers can
retry a timeout with a longer limit, which is sensible, without also retrying a genuine
FFmpeg failure, which is not.

> `FingerprintError` is a non-exhaustive-in-practice error enum; adding `FfmpegTimeout` will
> break a downstream `match` that enumerates every variant without a `_` arm.

**Non-UTF-8 paths** are supported — the file path is passed to FFmpeg as an `OsStr`, so
media under a path that is not valid UTF-8 analyses normally.

---

### `meedya-lang`

The shared Rust implementation of policy **MWBM-MEDIA-LANG** — see
[`docs/standards/media-language-bcp47-policy.md`](../docs/standards/media-language-bcp47-policy.md)
for the normative rules. Identifies, orders, matches and selects languages for audio tracks,
subtitle tracks, lyrics, translations and multilingual metadata. Synchronous, no I/O, no
network — the only dependencies are `serde` (derives on the public data types, so an app can
store them or send them over IPC) and `serde_json` (to parse the reference data compiled into
the crate, `docs/standards/data/bcp47-language-data-v1.json`, embedded byte-for-byte via
`include_str!`).

**Two orders, kept as two separate algorithms on purpose**: [`canonical::sort_canonical`] is
Part A, the order things are *stored* in (a file, a database) — it depends only on the
language tags, so every machine agrees. [`presentation::sort_for_presentation`] is Part B, the
order a *menu* shows to a person — it depends on their preferences and interface language, and
must never be written back into stored content. The policy forbids implementing both with one
comparison function, and this crate doesn't.

#### Public re-exports

```rust
pub use canonical::{sort_canonical, LanguageItem};
pub use matching::{match_tags, MatchLevel, TagMatch};
pub use presentation::{
    label, sort_for_presentation, subtitle_menu, Accessibility, MenuEntry, PresentationContext,
    PresentationItem, PresentationKind,
};
pub use roles::{role_rank, Role, RoleItem, TrackType, UnknownWordError};
pub use select::{
    compare_identifiers, select_audio, select_subtitle, DuplicateIdentifierError, SelectableTrack,
    SubtitleMode,
};
pub use sidecar::{build_sidecar_name, parse_sidecar_name, InvalidSidecarNumber, SidecarParts};
pub use tag::{
    canonicalise, from_legacy_three_letter, from_legacy_three_letter_all, from_posix_locale,
    iso639_2_code, iso639_2_write, Extension, Iso639Form, Iso639Write, LanguageTag, TagKind,
    TagNote,
};
pub use tracks::{sort_tracks, TrackItem};
pub use embedded_data_version; // the reference-data version this build was compiled against
```

#### The item traits

```rust
pub trait LanguageItem { fn language(&self) -> &LanguageTag; fn is_original(&self) -> bool { false } }
pub trait RoleItem: LanguageItem { fn roles(&self) -> &[Role] { &[] } }
pub trait TrackItem: RoleItem { fn track_type(&self) -> TrackType; }
pub trait PresentationItem: RoleItem { fn kind(&self) -> Option<PresentationKind> { None } }
pub trait SelectableTrack: RoleItem {
    type Id: Clone + Eq + Hash + AsRef<str>;
    fn id(&self) -> Self::Id;
    fn is_default(&self) -> bool { false }
}
```

`language()`, `is_original()` and `roles()` are each declared exactly once, so one app track
type can implement `TrackItem`, `PresentationItem` and `SelectableTrack` together and still call
`track.roles()` without naming a trait. **Breaking change (policy revision 4):** before it,
all three traits declared their own `roles()` and `SelectableTrack` its own `language()` and
`is_original()`. An implementation now writes `impl LanguageItem` + `impl RoleItem` (an empty
`impl RoleItem for T {}` for an item with no roles) and drops those methods from the other
impls.

#### Key modules

- **`tag`** — `canonicalise(&str) -> LanguageTag` (LANG-001, never panics: anything not a
  well-formed tag comes back `TagKind::Malformed` with its trimmed text kept, not guessed at).
  `from_legacy_three_letter` reads an old ISO 639-2 field (LANG-002 — `eng` → `en`, `fre-ca` →
  `fr-CA`, `XXX` → `und`, unrecognised → `None`); for a field holding several null-separated
  values it gives the first (the primary language), and `from_legacy_three_letter_all` gives
  every one as `Vec<Option<LanguageTag>>` — one entry per value, in order, `None` for an
  unrecognised one, entry 0 always equal to what `from_legacy_three_letter` returns.
  `from_posix_locale` converts an OS locale name (LANG-004 — `en_US.UTF-8` → `en-US`; only
  LANG-001's four whitespace characters are trimmed, so a no-break space makes it malformed).
  `iso639_2_code`/`iso639_2_write` produce the bibliographic/terminology forms for writing an old
  three-letter field back out (TRACK-070; only a three-letter `qaa`–`qtz` code is written as
  itself — `qb` writes `und`). A `TagNote` on `LanguageTag.notes` records anything worth telling
  a person about a tag — an unregistered subtag, one deprecated with no replacement, one replaced
  during canonicalisation — without ever refusing to use the tag itself. `LanguageTag` equality
  and hashing use `tag` and `kind` only, never `notes` (so `canonicalise("iw") ==
  canonicalise("he")`); an ordinary tag ending in a private-use part keeps it in
  `private_use` (`en-x-foo` → `["foo"]`).
- **`canonical`** — Part A's comparator: `sort_canonical<T: LanguageItem>` implements LANG-010
  to LANG-027 (original-language promotion, ordering by primary language code, specificity,
  stability).
- **`roles`** / **`tracks`** — `TrackType`, `Role`, the shared `RoleItem` trait, and
  `sort_tracks<T: TrackItem>`, the role-aware variant of Part A's ordering for container tracks
  (TRACK-050, TRACK-060; roles never reorder malformed values among themselves, LANG-026).
  `Role::as_str()`, `Display` and `FromStr` use the policy's words (`alternate`,
  `audio_description`, `commentary`, `sdh`, `forced`, `other`); an unknown word is an
  `UnknownWordError` (TRACK-050 says to treat it as `other`: `word.parse().unwrap_or(Role::Other)`).
- **`presentation`** — Part B's comparator: `sort_for_presentation<T: PresentationItem>`
  (UI-020 to UI-050 — preferences, then the original, then everything else by localised name,
  which the crate never invents itself; the caller's closure compares names only, and the crate
  itself breaks a tie by primary language code), `subtitle_menu` (UI-060, prepends a fixed
  "Off"; `MenuEntry` is always `Clone`/`Copy`, and `PartialEq`/`Eq` when the item type is), and
  `label` (UI-070, builds a menu label from structured data, each role once; an empty part —
  empty channels, an empty role name, an empty language name — adds nothing, not even a separator).
- **`matching`** — `match_tags(&LanguageTag, &LanguageTag) -> TagMatch` (MATCH-010 to
  MATCH-040): exact, general, specific, related or none, with a distance count for the
  first two (`TagMatch::distance` is a `usize` — it was a `u8`, which wrapped past 255). A
  malformed value matches nothing, not even an identical one. `MatchLevel` derives `Ord` so the
  best match sorts first.
- **`select`** — `select_audio`/`select_subtitle` (AUTO-010 to AUTO-040): automatic selection,
  never influenced by list order — every tie-break bottoms out in the track's own identifier
  (compared per `compare_identifiers`: ASCII-digit-only identifiers first, as numbers of any
  length — no number type, so a 40-digit identifier still counts — then as text; everything
  else after, as text) or a position in stored order among *all* tracks of the type, computed
  from an identifier-sorted copy, never a position in whatever slice the caller happened to
  pass. Malformed preferences are ignored, and all-malformed preferences count as none; when
  every audio track is commentary or other, commentary ranks first; forced-only mode matches a
  private-use or grandfathered audio tag to a forced track with exactly that tag. Both return
  `Result<Option<T::Id>, DuplicateIdentifierError>` — two tracks sharing an identifier is
  refused rather than guessed at. `SubtitleMode` defaults to `Automatic` and has `as_str()`,
  `Display` and `FromStr` with the policy's words (`automatic`, `always`, `forced_only`, `off`).
- **`sidecar`** — `build_sidecar_name`/`parse_sidecar_name` (TEXT-030): sidecar file naming
  (`Film.en-GB.sdh.srt`) and reading one back, both through the old three-letter reader — so
  `eng` in a file name is understood, and a builder given `fre` writes `Film.fr.srt` (and
  `Film.und.srt` for a value the reader does not recognise): what it writes is what the reader
  reads back. `build_sidecar_name` returns `Result<String, InvalidSidecarNumber>` — a
  clash-avoiding number outside 2..=999,999,999 is refused rather than silently written into an
  unreadable name. `SidecarParts::ignored` lists the parts that were neither a role word nor a
  number (`Film.en.sdh.backup.srt` → `["backup"]`), which TEXT-030 says should be reported.

#### Serialisation

The public data types derive serde's `Serialize` and `Deserialize`: `LanguageTag`, `TagKind`,
`Extension`, `TagNote`, `Iso639Form`, `Iso639Write`, `MatchLevel`, `TagMatch`, `Role`,
`TrackType`, `UnknownWordError`, `Accessibility`, `PresentationContext`, `PresentationKind`,
`SubtitleMode`, `DuplicateIdentifierError`, `SidecarParts`, `InvalidSidecarNumber`. Words
match the policy's test cases (`TagKind` → `ordinary`/`grandfathered`/`privateuse`/`malformed`;
`Role` → `audio_description` …; `SubtitleMode` → `forced_only` …). `MenuEntry` is not
serialisable — it borrows the items it lists. Deserialising a `LanguageTag` trusts its fields
as given; for storage, keep the canonical `tag` text and read it back through `canonicalise`
or `from_legacy_three_letter`.

#### Typical usage

```rust
use meedya_lang::{
    canonicalise, select_audio, sort_canonical, sort_tracks, Accessibility, LanguageItem,
    LanguageTag, Role, RoleItem, SelectableTrack, TrackItem, TrackType,
};

struct Track { id: String, tag: LanguageTag, roles: Vec<Role>, original: bool }
impl LanguageItem for Track {
    fn language(&self) -> &LanguageTag { &self.tag }
    fn is_original(&self) -> bool { self.original }
}
impl RoleItem for Track {
    fn roles(&self) -> &[Role] { &self.roles }
}
impl TrackItem for Track {
    fn track_type(&self) -> TrackType { TrackType::Audio }
}
impl SelectableTrack for Track {
    type Id = String;
    fn id(&self) -> String { self.id.clone() }
}

let mut tracks = vec![
    Track { id: "a".into(), tag: canonicalise("en-US"), roles: vec![], original: false },
    Track { id: "b".into(), tag: canonicalise("ja"), roles: vec![], original: true },
];
sort_canonical(&mut tracks); // Japanese (the original) comes first
sort_tracks(&mut tracks);    // the same, role-aware, for container tracks
let chosen = select_audio(&tracks, &[canonicalise("en")], &Accessibility::default());
assert_eq!(chosen, Ok(Some("a".to_string())));
```

#### Conformance

Every rule the policy defines has a fixture-driven test in
`crates/meedya-lang/tests/conformance.rs`, which loads
`tests/fixtures/bcp47-language-policy-v1.json` (290 cases) — the same file the PHP
implementation runs against — and fails loudly (collecting every mismatch, not just the first)
rather than stopping at the first one. Besides comparing each case's answer, it also checks: a
canonical-form **stability** property (canonicalising a `canonicalise` case's non-null answer
again must return it completely unchanged); that no section was silently skipped (the number of
cases actually run must equal the number the file has); that the fixture file names no section
this harness does not know how to run, and that none of the sections it needs is empty (policy
8.1); that the file's own fields are right (`policy`, `policy_version`, a `fixtures_version` of
three dot-separated numbers, a `data_version` matching the embedded data, a string `$schema`); and
that every case matches the schema's shape — a missing required field (including inside a nested
`expected` object and in every item and track), a field the schema does not allow (so an
`error: true` flag in a section with no refusal cases), a value of the wrong type (including `null`
where the schema allows none, such as an optional `description` or a track's `original`, and a
JSON list where the schema wants an object: serde would otherwise read a struct from a list, so
`accessibility: []` passed as "no preferences" until the stand-in review of revision 5), or an
`error` flag that is not `true` or sits on a case that does not expect `null` fails the run, naming
the case, rather than being quietly defaulted or ignored. Twenty-one `harness_refuses::*` tests
prove that by running the harness on damaged copies of the real case file — eighteen with one
damage each, and three that each run a table of damaged copies (ten to the top-level fields,
thirty-one to field types and nulls, fourteen with a list where an object belongs or the other way
round). The harness's stand-in collation compares names only, so the
crate's own tie-break by language code (UI-040) is what the tied-name case checks. A unit test separately asserts the crate's embedded copy of the reference
data is byte-for-byte identical to the master copy under `docs/standards/`.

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
pub use embed::{embed, embed_synced, id3_language, DEFAULT_LANGUAGE};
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
pub trait LyricsProvider: Send + Sync {
    async fn fetch(&self, query: &TrackQuery) -> Result<Lyrics>;
}
```

Note the return type is `Result<Lyrics>`, **not** `Result<Option<Lyrics>>` — "no lyrics found" is surfaced as an `Err`, not a `None`. Callers should `?`-propagate rather than pattern-match an `Option`.

Implementation: `LrclibProvider` (calls lrclib.net).

#### Write targets

- **`sidecar::write(media: &Path, lyrics: &Lyrics) -> Result<Option<PathBuf>>`** — writes a `.lrc` file next to `media`. Returns `Ok(None)` (not an error) when `lyrics` has no synced lines to write; `Ok(Some(path))` with the sidecar path on success.
- **`embed::embed(media: &Path, lyrics: &Lyrics) -> Result<bool>`** — plain-text tag-embed via `meedya-metadata` (USLT for ID3v2, `LYRICS` for Vorbis, `©lyr` for MP4).
- **`embed::embed_synced(media: &Path, lyrics: &Lyrics, lang: [u8; 3]) -> Result<()>`** — synchronised ID3v2 SYLT frame. ID3v2-only by design; errors with `Error::UnsupportedForSync` on other formats. Encoding: UTF-16 with BOM; timestamp format: milliseconds. Recommended pattern: call both `embed()` and `embed_synced()` — the former handles cross-format plain text, the latter adds SYLT where applicable. Takes `meedya_metadata::tag_io`'s two language steps — `recover_languages_after_reading` straight after reading the file, `gather_languages_before_saving` just before saving it — so a file listing several languages keeps them all in one `TLAN` frame — including a file that already held one `TLAN` frame per language (before the stand-in review of revision 5, adding lyrics cut several languages down to the last one; before the stand-in review of revision 6, it still did so for a file whose languages were already split into several frames). When such split frames cannot be read, it fails with `Error::Metadata(MetadataError::WriteError(..))` and saves nothing.
- **`embed::DEFAULT_LANGUAGE`** — `*b"XXX"`, ID3's own "language not known" marker (policy MWBM-MEDIA-LANG's LANG-003: an unknown language is never guessed). Changed from `*b"eng"` — the old value silently claimed English.
- **`embed::id3_language(value: &str) -> [u8; 3]`** — turns a BCP 47 tag or an old three-letter code into the ISO 639-2 terminology code the SYLT frame's language field wants, via the shared `meedya-lang` reader; falls back to `DEFAULT_LANGUAGE` when `value` does not resolve to a real language. Use this to build `embed_synced`'s `lang` argument instead of hand-writing three bytes.

#### `lrc` module

```rust
pub fn parse(input: &str) -> Vec<SyncedLine>;
pub fn write(lines: &[SyncedLine]) -> String;
```

---

#### Lyricsfile (canonical YAML lyrics model) + TTML

The `.lyrics` YAML format (#34) is the canonical in-memory lyrics model, with TTML and LRC
import/export around it. Missing from earlier revisions of this file despite being
root-re-exported.

```rust
pub struct Lyricsfile;
pub struct LyricsfileMetadata;
pub struct LyricsfileLine;
pub struct LyricsfileWord;
pub struct LyricsfileSyllable;      // syllable-level timing (#60)
pub const LYRICSFILE_VERSION;
pub const INSTRUMENTAL_MARKER;

pub enum TtmlGranularity;            // Unknown | Line | Word | Syllable
pub fn classify_ttml_granularity(..) -> TtmlGranularity;
```

`Unknown` is the parse-failure signal (XML parse error or empty input) — treated as "lowest
known granularity," i.e. it still needs upgrading if a syllable-capable source is reachable.
Consumers matching on `TtmlGranularity` must handle all four variants.

**Language (policy MWBM-MEDIA-LANG).** `LyricsfileMetadata::language` is always a canonical
BCP 47 tag or `None`, never free text, when it comes from this crate. Both `Lyricsfile::from_ttml`
(reading `xml:lang`) and `Lyricsfile::parse` (reading a file's `language`) go through the LANG-002
reader: a recognised value is stored canonicalised (`EN-gb` → `en-GB`, `eng` → `en`); an
unrecognised one (`zzz`, `English`, `en_GB`, empty) is stored as `und`, with the text kept,
exactly as found, in the new field **`LyricsfileMetadata::language_original: Option<String>`**
(LANG-002: "the original text SHOULD be kept alongside"); an absent (or, in YAML, `null`) value
leaves both `None`. From `from_ttml`, `language_original` is set ONLY when `language` is `und`
for an unrecognised value. `parse` differs: when the file already has a `language_original`, it
is kept exactly as it is — so an unrecognised `language` then becomes `und` and its own text is
not kept a second time, and a recognised `language` can come with a `language_original` — and
`parse` never changes or removes a `language_original` the file gives. `to_yaml` applies the
same reading as `parse` to its own copy before writing (stand-in review of revision 6): a struct
built by hand with `language: English` is written as `language: 'und'` with
`language_original: 'English'`, and `eng` as `en`, so a file never holds a name or an old code
as its language and `parse` reads back exactly what was written; the struct is not changed. `language_original` is a MeedyaSuite addition to LRCGET's
schema, written to YAML only when present; readers that ignore unknown keys (this module's stated
forward-compatibility policy) still read it. Adding the field is a breaking change for code that
builds `LyricsfileMetadata` with a struct literal: add `language_original: None`. (Changed after
Codex's review r7: the unrecognised text used to be stored as the language itself; changed after
the stand-in review of revision 5: `parse` used to store a file's `language` text as it was.)

**Every text value is quoted.** `Lyricsfile::to_yaml` writes every text value in quotes — the
version, title, artist, album, `language`, `language_original`, every line's, word's and
syllable's text, and the plain lyrics (`title: 'no'`, `language: 'no'`). The YAML library this
crate uses follows YAML 1.2 and would write `no` bare, but a YAML 1.1 reader (PyYAML; older Ruby
and JavaScript libraries) reads a bare `no` — a song called "No", or Norwegian — as false, and
likewise `yes`, `on`, `off`, `y` and `n` (and `~`/`null` as nothing, `12:30` as a number). The
language values were quoted after the stand-in review of revision 5; the review of revision 6
found `title: no` and `artist: yes` read as false and true, so every text value is quoted now.
Single quotes are used when every character may appear in them, double quotes with escapes
otherwise. One exception: text holding a line break that the YAML library writes as a block
(`plain: |-` followed by the lines) stays a block — no YAML reader reads a block as anything but
text, and it keeps multi-line lyrics readable and editable one line per line, as LRCGET writes
them. Text holding a carriage return, NEXT LINE (U+0085), LINE SEPARATOR (U+2028) or PARAGRAPH
SEPARATOR (U+2029) is never left as a block, though: a block holds such a character as it is,
and readers disagree about it (a YAML 1.1 reader turns some into a plain line break; js-yaml, a
YAML 1.2 reader, read the next line's indent into the text after U+2028, or failed), so it is
quoted, the character written as an escape (`\u2028`) — found by Codex's review of revisions
5–7; measured before the fix, the library wrote `"a\nb\u{2028}c"` as a block holding the
character. Checked with PyYAML 6.0.3 and serde_yaml: 65 awkward values (the review's 55 plus ten
line-break cases), each in all ten text fields and in the language, read back as the text
written; and 20 values holding those four characters (alone, and before and after an ordinary
line break) read back exactly by serde_yaml, PyYAML 6.0.3 and js-yaml 4.1.1. Every file therefore reads `title: 'Hello'` where it used to read `title: Hello`; both
are the same string to any YAML reader. Serialising the struct with `serde_yaml` directly
bypasses this — use `to_yaml`.

Modules: `lyricsfile` (model + YAML I/O), `lyricsfile_ttml` (Apple Music TTML import,
including `lyricOffset` extraction — see #61), `lyricsfile_lrc` (LRC bridge),
`lyricsfile_export` (multi-format export), `lyricsfile_ttml_classify` (granularity
classifier, consumed by MeedyaDL's enrichment Step 1b), `error` (`Error`, `Result`).

See [`crates/meedya-lyrics/docs/APPLE_MUSIC_TTML_SPEC.md`](../crates/meedya-lyrics/docs/APPLE_MUSIC_TTML_SPEC.md) where present for the TTML dialect notes.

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
pub use identifier_types::{active_identifier_slugs, identifier_type, identifier_types,
                        IdentifierScope, IdentifierStatus, IdentifierType,
                        IdentifierValidation, IDENTIFIER_TYPES_TOML};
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
- **Safe saving** (binding for every app) — no file is ever edited in place: a verified temporary copy (audio checked in every supported format) takes the file's place, under every one of its names or none, under one cross-process lock per file. `edit_tags_with` / `write_tags_with` take `SaveSettings` (hard-link folders and folders to skip, search limits, cancel, a `LinkJournal`, `RetrySettings`, `keep_modification_time`, `two_step_publish`, `lock_wait`, `on_warning`, `warned`, `refuse_unknown_link_count`, `refuse_without_locks`, `open_cloud_only`) and return `SaveFailure`; `finish_interrupted_saves`, `discard_interrupted_save`, `force_finish_interrupted_save` and `remove_leftover_save_files` deal with what was interrupted. The forms without settings refuse a file with more than one name. Build `SaveSettings` and `RetrySettings` with `..Default::default()`; every public enum that can grow is `#[non_exhaustive]`. A file with several names is refused on a drive that cannot lock files, and while any app's save of it is unfinished (`OtherUnfinishedSave`); file details that cannot be kept are reported (`DetailNotKept`), so match with a `_` arm. See [`tags.md`](tags.md#how-saving-works).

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

#### Companion files (`companion`)

A small file beside a media file (the `.meedyameta` sidecar of issue #140 is the first user). It adds no second way of writing: replacing uses the ordinary safe save and making uses `publish::publish_one`.

```rust
pub fn read_companion(path: &Path, max: u64) -> Result<Option<CompanionFile>, CompanionError>;
pub fn write_companion(path: &Path, expected: &Expected, settings: &SaveSettings<'_>,
                       new_files: &publish::PublishSettings<'_>,
                       write: &mut dyn FnMut(&mut dyn Write) -> Result<(), String>)
                       -> Result<(), CompanionError>;
pub fn check_writable(folder: &Path, name: &OsStr, needed_bytes: u64,
                      new_files: &publish::PublishSettings<'_>) -> Result<(), CompanionError>;
pub enum Expected /* non_exhaustive */ { Absent, Exactly { size: u64, sha256: [u8; 32] } }
// CompanionFile: Read + Seek, size(), sha256(), expected()
```

- **A link at the name is never followed.** A symbolic link, macOS alias, Windows reparse point (online-drive placeholders included), folder or pipe there is `NotRegularFile`, by `read_companion`, `check_writable` and `write_companion` alike; one put there during a write is `Changed`, and is neither followed nor waited for. A linked **folder** on the way is followed, as the safe save does (decision D-069).
- **A changed file is refused.** Anything but `expected` at the name is `Changed`, a file removed during the write included. Just before the rename the length and SHA-256 are compared again, and after that the name, identity, length, times and link count. **A gap remains:** a program that does not take this library's lock is overwritten, and the call returns `Ok`, if its change comes after that last look and before the rename; or if it comes while the content is being compared, keeps the same file, length and modification time, and the drive keeps no change time (or, on Windows, the program puts it back). A further name made in that last gap goes unnoticed too and keeps the old content. One attempt is made: read again, repeat your own change and try again (with a limit).
- **A file with more than one name (hard links) is read but never written** (decision D-070): `write_companion` and `check_writable` refuse with `hard-linked`, also when the second name appears during a write. Where the drive cannot count names, the write goes ahead.
- **A drive that cannot swap a file in one step** refuses a replacement with `no-one-step`, whatever `SaveSettings::two_step_publish` says (D-070).
- **Drives that need a record store.** Where a drive can neither rename nor link without overwriting (exFAT and FAT32 on macOS), a new file can only be made with `new_files.journal` set; the app must then call `publish::recover_all` once at start-up, as for any use of `publish`. Without it `check_writable` and `write_companion` refuse with `publish-refused`. Replacing an existing file is governed by `settings`, not `new_files`.
- `write` produces the whole new content and may read the old `CompanionFile` while doing so. If it returns an error, or any write to the file fails, nothing changes.
- Replacing keeps permissions and the rest a save keeps. The copy is made from the handle already opened without following a link (on Windows the name is held against rename and removal while it is copied).
- `check_writable` is advice for warning a person early. It can be out of date at once. Where nothing is at the name, it tries on a temporary file what the drive can do. A bare file name's folder (`""`) is the current one.
- Writing the media and its companion are two steps, never one.
- A temporary left by a killed process is found by `remove_leftover_save_files`, but **kept and reported** while the companion exists, because clean-up can only prove audio files whole. It blocks no later write.
- `CompanionError::code()`: `not-regular-file`, `too-large`, `cloud-only`, `cancelled`, `changed`, `hard-linked`, `no-one-step`, `write-failed`, `not-enough-space`, `read-only`, `invalid-path`, `io`, `save-refused`, `publish-refused`.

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

- **`common_tags`** — `CommonTag` enum (core identifiers — `Isrc`/`Upc`/MusicBrainz IDs/`AcoustId`; basic metadata — `Title`/`Artist`/`Album`/etc.; extended metadata; ReplayGain; catalog/date fields; and, as of #65, MB Release-Group/Work IDs + `Iswc` + core-info/contributor-role fields — see below) with `STANDARD_NAMESPACES` mapping each to its ID3v2 / Vorbis / MP4 ilst frame name. `Bpm`/`InitialKey` are **not** `CommonTag` concepts — those live in `meedya-tags-extended::standard` (DJ metadata), a distinct surface.
- **`identifier_types`** — Cross-repo identifier-type registry (#65). DATA, not an enum: see the dedicated subsection below.
- **`tag_io`** — Lofty-driven file I/O:
  - `read_tags(path: &Path) -> Result<TagMap>`
  - `write_tags(path: &Path, tags: &[(CommonTag, String)]) -> Result<()>` (MP4: `mp4ameta`; empty values skipped)
  - `write_registry_tags(path, registry: &TagRegistry, item: &PlatformItem, scope: TagScope) -> Result<usize>` (`write_registry_tags_with` also takes `StandardAtoms`)
  - `write_acoustid_tags(path, result: &AcoustIdResult) -> Result<()>`
  - `write_replaygain_tags(path, result: &ReplayGainResult) -> Result<()>`
- **`tag_registry`** — The one parser of the tag list. `TagRegistry::bundled()`, `from_toml`, `all_atoms()` (old names included, for readers), `local_tags`, `TagDefinition::value_from(json)`. `TagValueType` includes `UtcDateTime`.
- **`json_path`** — Dot-path extraction (`extract_json_value`, `value_to_string`, `normalise_utc_datetime`; the string type never turns an object or array into text) with array indexing for API JSON → tag-value pipelines.
  - Language (policy MWBM-MEDIA-LANG, TRACK-070): `CommonTag::Language` is read with `meedya-lang`'s reader before it is written. An unchanged value is left alone, and a value that is not a recognised language fails the whole call with `MetadataError::UnrecognisedLanguage` (nothing is saved). ID3v2 gets the ISO 639-2 code or `und`; other formats get the canonical BCP 47 tag. `recover_languages_after_reading` and `gather_languages_before_saving` stay public for `meedya-lyrics`.

#### Identifier-types registry (`identifier_types`, #65)

The canonical, cross-repo vocabulary of external/catalogue identifier types: scope → slug → validation shape. This is **DATA, not an enum** — adding an identifier type is a TOML edit (`crates/meedya-metadata/identifier_types.toml`), not a Rust code change.

**Consumers**: MeedyaManager / MeedyaDL (Rust) via `identifier_types()`; MeedyaConverter (Swift, planned bindings) via the raw `IDENTIFIER_TYPES_TOML` byte-level artifact; iHymns (PHP) mirrors the artifact and appends its own domain-only extensions (`ccli`, `hymnary-tune`, ...) — domain IDs never flow upstream into this repo's artifact.

Per-entry schema (`[[identifier]]` in the TOML):

| Field | Type | Required | Meaning |
|---|---|---|---|
| `slug` | string | yes | Canonical kebab-case key (`^[a-z0-9][a-z0-9-]*$`). The map key consumers use in `external_ids` / `ProviderResult.metadata` / iHymns' mirror. |
| `display_name` | string | yes | Human label ("ISRC"). |
| `standard` | string | no | Issuing standard ("ISO 3901:2019"). |
| `scope` | string | yes | Luminate entity: `artist` \| `song` \| `recording` \| `work` \| `release-group` \| `release` \| `product` \| `party` \| `audiovisual-work`. |
| `status` | string | yes | `active` (consumers may store/exchange under this slug now) \| `reserved` (slug + shape claimed at zero cost; no storage surface yet). |
| `validation` | inline table | yes | `{ kind = "regex", pattern = '<anchored regex>' }` or `{ kind = "free" }`. Validates the **canonical compact form** — normalisation to reach that form is **per-scheme**, not a blanket rule: uppercase + strip `-`/`.`/spaces for `isrc`/`iswc`/`isni`/`ipi`/`grid`/`upc`/`icpn`/`label-code`; `musicbrainz-*` and `acoustid` stay **lowercase** hyphenated UUIDs (the regex patterns require lowercase hex + hyphens); `eidr` keeps its `10.5240/` DOI-prefix dot. |
| `check` | string | no | Advisory check-digit algorithm name (`gs1`, `iswc-mod10`, `iso7064-mod11-2`, `iso7064-mod37-36`) — **data only, not executed in v1**. |
| `example` | string | required when `validation.kind = "regex"` | A syntactically valid sample; guard-tested to match its own pattern. |
| `notes` | string | no | Cross-references / caveats. |

**Seed set**: 13 active — `acoustid, bowi, eidr, ipi, isni, isrc, iswc, musicbrainz-artist, musicbrainz-recording, musicbrainz-release, musicbrainz-release-group, musicbrainz-work, upc` — and 6 reserved — `dpid, grid, hfa, icpn, ipn, label-code` (GRid and ICPN reserved per #65: no storage surface yet — no `CommonTag` variant, no `extra_keys` const).

```rust
pub const IDENTIFIER_TYPES_TOML: &str = /* compiled-in artifact, byte-for-byte */;

pub enum IdentifierScope { Artist, Song, Recording, Work, ReleaseGroup, Release, Product, Party, AudiovisualWork } // #[non_exhaustive]
pub enum IdentifierStatus { Active, Reserved }                                                                     // #[non_exhaustive]
pub enum IdentifierValidation { Regex { pattern: String }, Free }                                                  // #[non_exhaustive]

pub struct IdentifierType {
    pub slug: String,
    pub display_name: String,
    pub standard: Option<String>,
    pub scope: IdentifierScope,
    pub status: IdentifierStatus,
    pub validation: IdentifierValidation,
    pub check: Option<String>,
    pub example: Option<String>,
    pub notes: Option<String>,
}
impl IdentifierType {
    pub fn matches_format(&self, value: &str) -> bool; // caller normalises first
}

pub fn identifier_types() -> &'static [IdentifierType];       // all, sorted by slug
pub fn identifier_type(slug: &str) -> Option<&'static IdentifierType>;
pub fn active_identifier_slugs() -> Vec<&'static str>;         // active slugs, sorted
```

**Guard contract**: `crates/meedya-metadata/tests/identifier_registry_guard.rs` holds the *deliberate declaration* side of a change-detector (`EXPECTED_ACTIVE_SLUGS` / `EXPECTED_RESERVED_SLUGS`) — the other side is always **derived** (parsed from the artifact via `identifier_types()`, or iterated from `CommonTag` via `strum::EnumIter`), never a second hand-typed copy. Changing the TOML without updating the expected lists (or vice versa) fails CI. Each downstream repo that mirrors the artifact (MeedyaManager, iHymns) holds its own guard against its own mirror — this repo does not, and cannot, verify another repo's copy stayed in sync.

**FFI note**: `IdentifierType` is Rust-only for now (`String`/`Option<String>` fields, no `#[repr(C)]`) — no Swift binding exists yet. The FFI story is `IDENTIFIER_TYPES_TOML`: bindings and non-Rust consumers parse or pass through the raw artifact, and cross-repo CI diffs the bytes directly.

#### `CommonTag` is `#[non_exhaustive]` as of 0.2.0 (#65)

Downstream crates matching on `CommonTag` must add a `_ =>` wildcard arm (a compile error otherwise — `#[non_exhaustive]` has no effect on in-crate matches, so `common_tags.rs`'s own mapping methods and `tag_io.rs::write_common_tag_to_lofty()` stay exhaustive and total). This landed alongside the workspace `0.1.0 → 0.2.0` bump — the attribute itself is the one breaking change; every variant added *after* it is non-breaking for downstream consumers. Serde behaviour is unaffected: `CommonTag` still (de)serializes as the variant-name string, so an older consumer reading a newer producer's payload can still fail on an unrecognised variant name — cross-version payload tolerance remains the consumer's job.

**12 new variants** (#65), with their container mappings:

| Variant | iTunes/MP4 atom | Vorbis comment | ID3v2 frame |
|---|---|---|---|
| `MusicBrainzReleaseGroupId` | `MusicBrainz Release Group Id` | `MUSICBRAINZ_RELEASEGROUPID` | `TXXX:MusicBrainz Release Group Id` |
| `MusicBrainzWorkId` | `MusicBrainz Work Id` | `MUSICBRAINZ_WORKID` | `TXXX:MusicBrainz Work Id` |
| `Iswc` | `ISWC` | `ISWC` | `TXXX:ISWC` (lofty has no dedicated ISWC key) |
| `Subtitle` | `SUBTITLE` | `SUBTITLE` | `TIT3` |
| `Language` | `LANGUAGE`¹ | `LANGUAGE`¹ | `TLAN`¹ |
| `Lyricist` | `LYRICIST` | `LYRICIST` | `TEXT` |
| `Conductor` | `CONDUCTOR` | `CONDUCTOR` | `TPE3` |
| `Remixer` | `REMIXER` | `REMIXER` | `TPE4` |
| `Arranger` | `ARRANGER` | `ARRANGER` | `TIPL:arranger` (no MP4 ilst mapping in lofty 0.22 — MP4 writes drop silently) |
| `Producer` | `PRODUCER` | `PRODUCER` | `TIPL:producer` |
| `Engineer` | `ENGINEER` | `ENGINEER` | `TIPL:engineer` |
| `Mixer` | `MIXER` | `MIXER` | `TIPL:mix` |

`Performer` and `Translator` were deliberately **excluded**: `Performer` has no lofty 0.22 ID3v2 write mapping (ID3v2 models it as the multi-valued, instrument-qualified TMCL frame — a flat-string variant would silently no-op on MP3); `Translator` has no standard frame in any container and stays an iHymns-domain concept in its own mirror.

¹ **`Language`'s write is not a plain pass-through** (policy MWBM-MEDIA-LANG, TRACK-070). `write_tags` reads the caller's value with the LANG-002 reader for several values (`meedya_lang::from_legacy_three_letter_all`) first, so a value listing several languages separated by a null character (`"eng\0fra"`) has **every** language written, in order — and so do several `Language` entries in one call (`[(Language, "eng"), (Language, "fra")]`), which are written together, once, in order (each used to replace the one before, until the stand-in review of revision 5). On ID3v2 (which has no full-tag language field — only `TLAN`) each becomes its ISO 639-2 **terminology** three-letter code (`und` for a language with no ISO 639-2 code of its own), all in one `TLAN` frame separated by null characters (ID3v2.4's multi-value form); on Vorbis `LANGUAGE` (a free-text field) each becomes its canonical BCP 47 tag, one field per language; on MP4 the canonical tags go in **one** `----:com.apple.iTunes:LANGUAGE` atom holding one `data` atom per language (the form iTunes, mutagen and mp4ameta write, and the one ffprobe takes its first value from — revision 5 wrote one atom per language, and ffprobe showed the last); on APE, the canonical tags go in one item separated by null characters (APEv2's list form). **A value the reader does not recognise — `zzz`, a name such as `English`, a locale name such as `en_GB`, an empty value — is refused** with `MetadataError::UnrecognisedLanguage { value, problem }`, whose message says what was wrong and gives examples (`en`, `pt-BR`, `und` for not known); one unrecognised value among several refuses them all, and the whole `write_tags` call writes nothing to the file. **But a value identical to what the tag being written already holds is left alone** — that tag's language values joined with null characters, compared as text — not checked, converted or rewritten, exactly as if no `Language` entry had been given; so reading a file whose `LANGUAGE` another tool set to `English`, changing the title and writing every field back works (it used to refuse the whole save). Only a changed value is checked. The tag being written is the file's main tag, which is not always the one `read_tags` reads: for a WAV file holding only a RIFF INFO list, or an MP3 holding only an APE tag, `read_tags` reports that tag's language, and a write goes into a new ID3v2 tag. A value carried back exactly as `read_tags` returned it is then written into the ID3v2 tag when it is recognised, and skipped — neither written nor refused — when it is not; the other tag keeps its language. (Stand-in review of revision 6: the comparison used to be made against the tag `read_tags` read, so such a value counted as unchanged, the new tag got no language, and `read_tags` then reported none.) `und`, `mul`, `zxx`, `mis`, local-use (`qaa`–`qtz`), private-use and grandfathered tags are recognised and written normally. (Changed after Codex's review r7: before, only the first of several languages was written, and an unrecognised value was written unchanged — or as `und` on ID3v2.) **Every write keeps the file's languages whole** — `write_tags`, `write_replaygain_tags`, `write_acoustid_tags` and `write_registry_tags` alike: an unrelated write used to cut several ID3v2 languages down to the last one (lofty splits the `TLAN` frame on reading and saved one frame per language) and to delete every MP4 value but the first (lofty's format-neutral tag keeps only an atom's first `data` atom); MP4 files are now read and saved through lofty's own `Mp4File`/`Ilst` for the language atom, and an MP4 file written by revision 5, with one atom per language, is mended on its next save. An ID3v2 file (MP3, WAV, AIFF) that already holds one `TLAN` frame per language — written by this crate before revision 6, or by `meedya-tags-extended`'s `TagFile::save` (#100) — also keeps every language through every write, merged into one frame, and `read_tags` returns them all (stand-in review of revision 6: lofty reads only the last such frame, and the next save deleted the rest) — and so does a file whose language frames carry the older names lofty also reads as `TLAN` (`TLA` in an ID3v2.2 tag, `TLA` followed by a zero byte in an ID3v2.3 tag; Codex's review of revisions 5–7, which found two such frames still losing a language); when those frames cannot be read (an unsynchronised tag, a compressed frame, an unknown text encoding and the like), or an ID3v2.4 tag holds a `TLA`-and-zero frame (a language to mutagen, which lofty's save would turn into an ordinary `TXXX:TLA` text frame), or the language frames are in more than one ID3v2 tag (an MP3 file's tags one after another, or several ID3 chunks of a WAV or AIFF file — lofty's save rewrites only one of them, so merging left the languages in two places, in an order that changed from one save to the next; the stand-in review of revision 8), the write fails with `MetadataError::WriteError`, saying why, and saves nothing. `read_tags` returns every language the file lists, one entry per language (one entry with null characters between the values for APE); on MP4 every `data` atom is now returned, not just the first. **A caller reading `CommonTag::Language` back MUST pass each entry through `meedya_lang::from_legacy_three_letter_all` (or `from_legacy_three_letter` for the primary language only) before treating it as a language**; the raw value could be a three-letter code, a BCP 47 tag, or text another tool wrote.

#### `MetadataError` is `#[non_exhaustive]` (policy MWBM-MEDIA-LANG, this branch)

**Two breaking changes for a crate that matches every `MetadataError` variant**, taken together
on purpose: the variant `UnrecognisedLanguage { value: String, problem: String }` was added
(after Codex's review r7 — see footnote ¹), and the enum is now `#[non_exhaustive]` (after the
stand-in review of revision 5). A `match` on `MetadataError` in another crate needs a `_ =>` arm.
Because the enum was already changing, callers take one break now instead of one per future
variant: from here on, adding a variant does not break them. Matches inside `meedya-metadata`
are not affected, and nothing else in this workspace matches every variant.

```rust
impl CommonTag {
    /// The `identifier_types.toml` registry slug for identifier-carrying
    /// variants; `None` for descriptive tags. Total match — no wildcard —
    /// so a new variant must decide, at compile time, whether it's an
    /// external identifier.
    pub fn identifier_slug(&self) -> Option<&'static str>;
}
```

**Growth-path policy**: new external identifier types go through the `identifier_types` registry + `meedya-providers::extra_keys` + the `external_ids`/`metadata` maps — **not** a new `CommonTag` variant. A `CommonTag` variant is reserved for tags with a genuine per-container frame mapping (ID3v2/Vorbis/MP4 ilst) — like the 3 additions in §3 of the #65 build spec. `CatalogNumber.identifier_slug()` deliberately returns `None`: label catalogue codes are not a global identifier scheme.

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

#### `template` — filename template engine (#47)

Format-agnostic filename template engine shared across MeedyaConverter / MeedyaDL /
MeedyaManager for composing filenames from tag values. Root re-exported (`use
meedya_metadata::{Template, TemplateError, TagSource};`).

```rust
pub struct Template { /* parsed AST */ }
pub enum TemplateError {
    UnclosedPlaceholder { column: usize },
    UnexpectedCloseBrace { column: usize },
    EmptyPlaceholder { column: usize },
    UnknownTransform { column: usize, name: String },
    InvalidWidthSpec { column: usize, raw: String },
    MissingVariable { name: String },
}

pub trait TagSource {
    fn get(&self, name: &str) -> Option<String>;
}
// Implemented for HashMap<String, String> and HashMap<&'static str, &'static str>.
// Callers wrap their own Tag type (lofty / mp4ameta / etc.) in a thin newtype.

impl Template {
    pub fn parse(template: &str) -> Result<Self, TemplateError>;
    pub fn render<S: TagSource>(&self, source: &S) -> Result<String, TemplateError>;
}
```

Syntax: `{name}` placeholders, `|` to pipe through transformations, `:NN` for a width
specifier (zero-pads a numeric value, truncates a string):

```text
"{tracknumber:02} - {artist|fallback:albumartist} - {title|sanitize}.{ext}"
→ "03 - Aphex Twin - Selected Ambient Works.flac"
```

Transforms (applied left-to-right in the pipe): `sanitize` (replaces `/ \ : * ? " < > |` and
control characters with `_`), `ascii` (folds common Latin diacritics, e.g. `é` → `e`),
`lower`, `upper`, `title`, `trim`, `round` (numeric strings only; non-numeric input passes
through unchanged), `fallback:VAR` (substitute another variable when the placeholder's own
lookup misses — evaluated before other transforms), `max:N` (truncate to `N` characters).
A missing variable with no `fallback` in its pipe is a `TemplateError::MissingVariable`
returned from `render`, not a panic.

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

#### Writing new files (`meedya_metadata::publish`)

Gives a finished, checked file its final name without ever overwriting
another file (SAFE-FILE-WRITING rules B, G, L, N). The caller builds the file
under a temporary name beside or away from the final name, checks it, then
calls `publish_one`. Settings are passed in as plain structs; nothing is global.

```rust
pub fn publish_one(temp: &Path, final_name: &Path, settings: &PublishSettings<'_>)
    -> Result<PublishedOne, PublishError>;
pub struct PublishSettings<'a> { pub journal: Option<&'a dyn WriteJournal>,
    pub drive_limits: DriveLimits, pub space_margin: u64,
    pub cancel: Option<&'a AtomicBool>, pub on_warning: Option<&'a dyn Fn(&PublishWarning)> }
pub struct DriveLimits { pub placeholder_publish: bool } // default true
pub enum PublishMethod { Rename, Link, Reservation }
pub enum PublishError { NameTaken, NotEnoughSpace, CopyDiffers, Refused, Cancelled, Io }
// Numbered names: core chooses them, comparing ignoring case and Unicode form.
pub fn numbered(..); pub fn numbered_side(..); pub fn side_suffix(..);
pub fn first_free_number(folder, media_final, side_suffixes, start) -> ..;
// Records of multi-step writes, kept by the app and handed in as a trait.
pub trait WriteJournal { fn save(..); fn remove(..); fn records(..); }
pub enum WriteRecord { Publish, Reserve, Hold, Held, Unknown { .. } } // unknown kinds are kept
// Crash recovery of a name reservation (rule L3); run before any new publish.
pub fn recover_reservations(journal: &dyn WriteJournal) -> io::Result<Vec<Recovery>>;
pub fn remove_placeholder_on_request(path: &Path, journal: &dyn WriteJournal) -> io::Result<bool>;
// Drive basics: rename_no_replace, link_no_replace, create_exclusive, lock_placeholder,
// identity_of, identity_at, link_kind, is_cloud_only, available_space, trash_kind,
// is_network, flush_folder; enums NoReplace, LinkKind, TrashKind.
```

How a name is given, in order: rename that refuses to overwrite (Linux/macOS
`renameat2`/`RENAME_EXCL`, Windows `MoveFileExW` without replace) → a hard link
then removing the temporary name → reserving the name (an exclusive empty
placeholder, locked, recorded, checked, renamed over; needs a record store and
`placeholder_publish`; a warning is given). A drive that supports none refuses
and keeps the finished file. A file on another drive is copied beside the final
name, flushed, and counts as checked only when byte-identical. A name that
already exists, a shortcut or symbolic link included, is never replaced.
A crash can leave an empty placeholder: it is removed only when recorded, still
empty and still ours; one with only the intention recorded is reported and
removed only on the person's request. Not run on Windows (compiled only).

**Start-up recovery and clean-up** (rules A12, A13, K5, K7, L3, X):

```rust
// Call once at start, before any saving, publishing or clean-up.
pub fn recover_all(save: &SaveSettings<'_>, journal: &dyn WriteJournal, settings: &PublishSettings<'_>)
    -> io::Result<RecoveryReport>;  // saves, then reservations, publishes, holds
pub fn has_recovered() -> bool;
pub struct RecoveryReport { pub saves, pub reservations, pub publishes: Vec<PublishRecovery>,
    pub holds: Vec<HoldRecovery>, pub unknown_records: usize,
    pub errors: Vec<RecoveryProblem> /* record_id, why: records whose recovery failed; kept and retried */ }  // .needs_attention()
pub fn remove_leftovers(folders: &[PathBuf], &CleanupSettings) -> LeftoverReport;
pub struct CleanupSettings { pub older_than /*24h*/, pub older_than_on_network /*7d*/,
    pub machine_id, pub link_journal, pub write_journal }
pub fn set_machine_id(&str);   // names this machine in owner records
```

An unresolved hold stays recorded and is reported every run; it never expires.
A temporary holding the content of a missing final name is kept (`LeftoverKept::HoldsMissingName`).

**Other writers** use the same safe route:

```rust
pub fn save_with_change(path, &SaveSettings, previous: Option<&PendingRetry>,
    change: &mut dyn FnMut(&Path) -> Result<(), String>, confirm: Option<&Confirm>)
    -> Result<(), SaveFailure>;     // any tag library; a panic refuses the save
pub fn save_tagged_file(path, &lofty::file::TaggedFile, &SaveSettings, previous) -> Result<(), SaveFailure>;
// The same, for closures that report I/O errors as such, so that they are
// classified and tried again (D-016). `unverifiable` gets the resolved file
// (links and aliases followed) when its media cannot be verified; read only.
pub fn save_with_typed_change(path, &SaveSettings, previous,
    change: &mut dyn FnMut(&Path) -> Result<(), ChangeError>, confirm: Option<&TypedConfirm>,
    unverifiable: &mut dyn FnMut(&Path)) -> Result<(), SaveFailure>;
pub enum ChangeError { Io(io::Error), Failed(String) }   // non_exhaustive; Error + Display, `Io` keeps its source
// A panic in `unverifiable` is ignored: the refusal stands.
// TagFile::save_with(&SaveSettings, previous) in meedya-tags-extended.
```

**Replacing, holding, expiry and promotion** (rules B5, K, L4, C2):

```rust
pub fn publish_set(set: &FileSet, settings: &PublishSettings<'_>) -> Result<PublishedSet, PublishError>;
pub fn discard_duplicate(new, existing, &Verdict) -> io::Result<DuplicateOutcome>;
pub fn replace_and_hold(new_file, final_name, &Verdict, &SaveSettings, &PublishSettings)
    -> Result<Replaced, HoldError>;            // needs overwrite + hold_place + Verdict::Passed
pub fn expire_holds(journal, now_secs, period, confirm: &dyn Fn(&HeldRecord)->Confirmed,
    &ExpirySettings) -> io::Result<ExpiryReport>;
pub fn delete_held_now(id, journal) -> io::Result<bool>;
pub fn put_back(id, journal, &PublishSettings) -> Result<PathBuf, PutBackError>;
pub fn promote_numbered(&[Promotion], has_media, &Verdict, &PublishSettings) -> PromoteReport;
```

`PublishSettings` also has `overwrite` (off by default), `hold_place` (the app says
where each folder's holds go; none means nothing is replaced), `open_cloud_only` and
`save`. A clashing set takes the next free number for all its files together; a true
duplicate is discarded only when the existing file is present and passed its check.
`ExpirySettings` lets the app supply the Trash kind and move. Not run: Windows,
cloud-only files, real drives and the real Trash.

### `meedya-providers`

Shared metadata provider framework — traits, capabilities, registry, rate limiting, credentials, cover art, match scoring.

#### Public re-exports

```rust
pub use cover_art::CoverArtSize;
pub use credentials::{CredentialSource, CredentialStore, ResolvedCredential};
pub use error::CredentialError;
pub use lucene::{escape_lucene, phrase_clause, quote_phrase};
pub use match_scoring::{MatchScorer, ScoringWeights};
pub use rate_limiter::{default_limiter_for, ProviderRateLimiter, RateLimiterRegistry};
pub use traits::{MetadataProvider, ProviderCapabilities, ProviderError};
pub use types::{CoverArtInfo, MediaType, ProviderResult, SearchQuery};
```

#### `lucene`

Lucene/Solr query escaping for MusicBrainz search — always compiled (pure `std`, no feature gate, no dependencies). Every `providers::musicbrainz` / `providers::isrc` / `providers::iswc` query built from user-supplied text goes through this module rather than interpolating raw strings into the Lucene query.

```rust
pub fn escape_lucene(value: &str) -> String;
pub fn quote_phrase(value: &str) -> String;
pub fn phrase_clause(field: &str, value: &str) -> String;
```

The three helpers are **not interchangeable** — they implement two genuinely different
Lucene escaping regimes:

| Context | Helper | Escapes |
| --- | --- | --- |
| Bare / unquoted term | `escape_lucene` | all 19 Lucene special characters |
| Inside a double-quoted phrase | `quote_phrase` | only `\` and `"` |
| A whole `field:"value"` clause | `phrase_clause` | delegates to `quote_phrase` |

Inside a quoted phrase Lucene treats `( ) : + - ?` as literal text, so escaping them there
would make the backslashes part of the searched string. Outside a phrase they are operators
and must be escaped — the MusicBrainz documentation's own `AC/DC` example escapes the slash
for exactly this reason.

- **`escape_lucene`** — backslash-escapes every Lucene special character (`+ - ! ( ) { } [ ] ^ " ~ * ? : \ /` and the boolean operators `&`/`|`, so `&&`/`||` become `\&\&`/`\|\|`). Does not handle whitespace or field-scoping.
- **`quote_phrase`** — the quoting policy providers actually use for free-text field values (`title`, `artist`, etc.): escapes embedded `\` and `"` (backslash first, to avoid double-escaping), then wraps the result in double quotes. Other Lucene special characters are left as-is inside the phrase. The field qualifier stays outside the quoted value, e.g. `format!("recording:{}", quote_phrase(title))`.
- **`phrase_clause`** — convenience over `quote_phrase` producing a complete `field:"value"` clause. `field` is a developer-controlled literal emitted verbatim; only `value` is escaped and quoted. This is the helper to reach for when building recording/release/artist search clauses from tag data.

`MusicBrainzProvider::build_lucene_query` (private, returns `Result`) is the reference consumer:

- **ISRC takes priority.** Normalised to the canonical 12-character form (ASCII alphanumerics only, uppercased) and emitted as `isrc:<CODE>`. Normalisation leaves nothing Lucene could misparse, so no quoting is applied. An ISRC that does not normalise to exactly 12 characters is **rejected** rather than forwarded upstream. `album`/`year` are ignored in this branch — an exact identifier needs no narrowing, and narrowing could only exclude the correct recording.
- **Free-text search.** A trailing parenthetical/bracket group is stripped from `title`, `artist` and `album` (`strip_trailing_bracket_groups`, private) — this mitigates the common `"(2011 Remastered Version)"` / `"[Live]"` recall miss against MusicBrainz's canonical title. A *leading* group (e.g. `"(I Can't Get No) Satisfaction"`), or one whose removal would empty the term, is preserved.
- **Clause composition.** `recording:"…"`, `artistname:"…"`, and — when present — `release:"…"` and `date:NNNN`, joined with ` AND `. A title or artist is **required**; `album`/`year` only narrow an already-anchored query, so an album/year-only query is rejected as too broad.
- **`date` caveat.** This is an exact-year match, not a range: a recording whose only indexed release date falls outside `year` (a reissue vs. the original year) will not match. MusicBrainz also exposes `firstreleasedate` ("the release date of the earliest release including this recording"), which may suit earliest-release selection better — see issue #74.

Tracked for live-service recall validation post-2026-11-30 in issue #69.

**ISRC vs ISWC are normalised differently, on purpose.** MusicBrainz documents neither field's indexed form, so this was settled by **live probing** `musicbrainz.org/ws/2/` on 2026-09-01:

| Field | Query form | Live result |
| --- | --- | --- |
| ISRC | `isrc:GBAYE0601498` (compact) | matches |
| ISRC | `isrc:GB-AYE-06-01498` (hyphenated) | 0 results |
| ISWC | `iswc:"T-304.031.869-8"` (dotted display form) | matches |
| ISWC | `iswc:T3040318698` (compact) | 0 results |
| ISWC | `iswc:"T-304031869-8"` (hyphen-only) | parse error |

So `providers::isrc` strips separators and uppercases (`normalise_isrc`), while `providers::iswc` **reformats to MusicBrainz's stored display form** `T-DDD.DDD.DDD-C` (`normalise_iswc` -> `format_iswc_dotted`) and phrase-quotes it so its `-` and `.` cannot parse as Lucene operators. All accepted input forms (compact, hyphen-only, dotted) converge on the dotted query.

`providers::iswc` additionally exposes `pub fn normalise_iswc(&str) -> String` (compact canonical form). Re-validate after the 2026-11-30 reindex — no ticket announces an identifier-analyzer change, but the stored-form query is the safest bet either way (issue #69).

#### Error text contains no credentials

Every `reqwest` error captured by a provider has its **query string stripped** before being
stringified into `ProviderError::NetworkError`. `meedya-fingerprint`'s AcoustID client does
the same for both its transport and decode errors.

This matters because `reqwest`'s `Display` appends `" for url (…)"` with the *complete* URL,
and three services take their credential as a query parameter — TMDb (`api_key`), OMDb
(`apikey`) and AcoustID (`client`). Without redaction, any send failure (DNS, timeout, TLS)
would produce an error string containing the live API key, which then flows into logs,
tracing output and UI error surfaces.

Scheme, host and path are **kept** — they are the useful part for diagnosing a failure in a
multi-provider batch, and no secret appears in a path in this workspace. So a TMDb failure
reads `error sending request for url (https://api.themoviedb.org/3/search/multi)`.

The redaction is applied to **every** provider, not only the three that currently use query
auth, so a provider added later with query-string credentials is safe by default. Both crates
carry a canary test asserting a known secret cannot appear in the error string.

> Providers using header auth (Spotify, TheTVDB, EIDR) were never exposed this way —
> `reqwest` does not print headers. They go through the same helper regardless.

#### `MetadataProvider` trait

```rust
pub trait MetadataProvider {
    fn capabilities(&self) -> ProviderCapabilities;
    async fn search(&self, query: &SearchQuery) -> Result<Vec<ProviderResult>, ProviderError>;
    // ... (lookup, get_by_id, etc.)
}
```

Implemented in-repo, one file per external service, each gated behind its own `provider-<name>` Cargo feature (`crates/meedya-providers/src/providers/`): `musicbrainz`, `spotify`, `apple_music`, `deezer`, `tmdb`, `thetvdb`, `omdb`, `apple_tv`, `itunes_store`, `apple_podcasts`, `isrc`, `eidr`, `iswc`. These are not stubs for downstream apps to fill in — apps opt into the ones they need via Cargo features and get a working `MetadataProvider` impl; a downstream app would only implement this trait itself for a service not already covered here.

**MusicBrainz Solr 9→10 upgrade (2026-11-30)**: `musicbrainz`/`isrc`/`iswc` all default to `https://musicbrainz.org` but expose `with_base_url` for pointing at a self-hosted MusicBrainz mirror (e.g. a local `mbslave`/search-server instance). Anyone running such a mirror is responsible for following MusicBrainz's own Solr 9→10 re-index instructions (SEARCH-764) on their own schedule — this crate's query construction is hardened against the stricter Solr 10 parser (see `lucene` above), but it cannot re-index a mirror's search server for you.

#### Rate limiting

```rust
impl ProviderRateLimiter {
    pub fn new(provider_name: impl Into<String>, rpm: u32) -> Self;         // per-minute quota
    pub fn per_second(provider_name: impl Into<String>, rps: u32) -> Self;  // per-second quota
    pub fn check(&self) -> bool;            // non-blocking; consumes a cell when it returns true
    pub async fn wait_until_ready(&self);   // blocking
    pub fn provider_name(&self) -> &str;
    pub fn rpm(&self) -> u32;               // sustained rate
    pub fn burst(&self) -> u32;             // requests admissible back-to-back
}

pub fn default_limiter_for(provider_id: &str) -> Arc<ProviderRateLimiter>;

// …and on every provider struct:
pub fn with_rate_limiter(self, limiter: Arc<ProviderRateLimiter>) -> Self;
```

**The contract — read this before building a batch caller.**

1. **Providers are throttled by default.** Every provider awaits its limiter immediately
   before each outbound request (Spotify does so twice per search — the token POST and the
   search GET both spend from its budget). There is nothing to opt into and no retry loop to
   write; a caller that ignores rate limiting entirely still behaves.
2. **It blocks, it does not error.** `wait_until_ready` delays the request rather than
   returning `ProviderError::RateLimited`, because the correct response to "too fast" is to
   go slower, and every caller writing its own backoff would be the same loop thirteen times.
   `check()` stays public for fail-fast callers that would rather skip a provider than queue
   behind it.
3. **Budgets are keyed by upstream host, not by provider name.** Several providers share one
   upstream allowance, and a limiter per provider name would multiply it by the number of
   providers pointed at that host:

   | Budget | Default | Providers sharing it |
   | --- | --- | --- |
   | `musicbrainz.org` | 1 req/**sec** | `musicbrainz`, `isrc`, `iswc` |
   | `itunes.apple.com` | 20 RPM | `apple_music`, `apple_tv`, `itunes_store`, `apple_podcasts` |
   | `api.spotify.com` | 100 RPM | `spotify` |
   | `api.deezer.com` | 50 RPM | `deezer` |
   | `api.themoviedb.org` | 40 RPM | `tmdb` |
   | `api4.thetvdb.com` | 30 RPM | `thetvdb` |
   | `www.omdbapi.com` | 10 RPM | `omdb` |
   | `id.eidr.org` | 10 RPM | `eidr` |
   | *(unrecognised id)* | 30 RPM | shared conservative fallback |

   Each figure carries its source in `rate_limiter.rs`; where a service publishes no limit
   the default is labelled a conservative guess.
4. **`per_second` is not `per_minute / 60`.** `governor` treats a quota's cell count as its
   burst capacity too, so `new(name, 60)` admits sixty requests back-to-back. MusicBrainz
   documents a *one-per-second average* and answers such a burst with 503s, which is why its
   budget is `per_second(1)` — `rpm()` reports 60, `burst()` reports 1.
5. **Limiters are shared process-wide, across provider instances.** `default_limiter_for`
   hands out `Arc`s from a `OnceLock` table; two `MusicBrainzProvider`s constructed in
   different tasks share one budget, as do a `MusicBrainzProvider` and an `IsrcProvider`.
   A per-instance limiter would throttle nothing useful, since batch callers construct a
   provider per work item.
6. **Overriding.** Provider constructors are unchanged (this addition is non-breaking); pass
   a different budget with the consuming builder, e.g.
   `MusicBrainzProvider::new(ua).with_rate_limiter(mine)`. Use it for a self-hosted mirror
   with no published limit, a paid tier, or a permissive limiter in a test that points a
   provider at a mock server — a test hitting the shared default would otherwise queue on a
   real 1 req/sec budget.
7. **`RateLimiterRegistry` is the app-level custom-budget mechanism**, not the source of the
   defaults. `RateLimiterRegistry::with_defaults()` is pre-populated with the *same* `Arc`s
   the process table hands to providers, so it observes the budgets already in force;
   `get_or_create(name, rpm)` adds app-specific ones. Registry entries reach a provider only
   when you install one with `with_rate_limiter`.

#### `CredentialStore`

Pluggable credential storage with `CredentialSource` variants (in-memory, env var, OS keyring via the `keyring` feature). `ResolvedCredential` is the result of a lookup.

#### `MatchScorer`

Fuzzy-match scoring for metadata search results. `ScoringWeights` configures per-field weight (title vs artist vs album vs year, etc.).

#### `cover_art`

Helpers for cover art selection. `CoverArtSize` variants: `Unknown`, `Thumbnail` (<200px), `Small` (200–499px), `Medium` (500–999px), `Large` (1000–1999px), `ExtraLarge` (>=2000px) — classified from the larger of an image's width/height via `CoverArtSize::from_dimension(px: u32)`. `CoverArtInfo` carries the URL + dimensions.

`best_cover_art` and `has_cover_art` are crate-root re-exports; the rest live in the `cover_art` module:

```rust
pub fn best_cover_art(r: &ProviderResult) -> Option<&CoverArtInfo>;      // root re-export
pub fn has_cover_art(r: &ProviderResult) -> bool;                        // root re-export

pub fn classify(art: &CoverArtInfo) -> CoverArtSize;
pub fn select_largest(arts: &[CoverArtInfo]) -> Option<&CoverArtInfo>;
pub fn select_smallest(arts: &[CoverArtInfo]) -> Option<&CoverArtInfo>;
pub fn select_best(arts: &[CoverArtInfo], min_size: CoverArtSize) -> Option<&CoverArtInfo>;
pub fn filter_by_min_size(arts: &[CoverArtInfo], min_size: CoverArtSize) -> Vec<&CoverArtInfo>;
pub fn is_valid_art_url(url: &str) -> bool;
pub fn url_has_image_extension(url: &str) -> bool;
pub fn mime_type_for_url(url: &str) -> &'static str;
pub fn deduplicate(arts: &[CoverArtInfo]) -> Vec<CoverArtInfo>;
```

---

### `meedya-sidecar`

**PROVISIONAL.** The `.meedyameta` file beside a media file (issue #140; decision D-059). The format is a draft and unreviewed (MeedyaSuite-specs #15 and #17); the crate follows MeedyaMuxer's `docs/specs/meedyameta.md` at commit `243079a5`. Opt-in `sidecar` feature of `meedya-core` (in `full`, not `default`). Features of its own, all off by default (`round-trip-tests` is only for `tests/round_trip.rs`, issue #140 plan step 14): `presentation` and `extended-tags` (below; no `meedya-core` feature yet for either) and `files` ( `meedya-core` feature `sidecar-files`, in `full`): the disk part, which brings in `meedya-metadata` and so needs Rust 1.89.

**In memory,** nothing opens or replaces a file: the caller does that, or uses `files` (below). The list of reason codes and the scanner are below, after the manifest.

```rust
impl Manifest {
    pub fn read<R: Read + Seek>(r: R, limits: &ReadLimits) -> Result<Manifest, FileFault>;
    pub fn new(generator: Generator, written: Timestamp) -> Manifest;
    pub fn state(&self) -> ReadState;                    // Usable | ReadOnly(Reason)
    pub fn schema_version(&self) -> &str;
    pub fn generator(&self) -> Option<Generator>;
    pub fn entries(&self) -> impl Iterator<Item = EntryRef<'_>>;   // id(), file_name(), tree()
    pub fn asset_keys(&self) -> impl Iterator<Item = &str>;
    pub fn referenced_assets(&self) -> Vec<&str>;
    pub fn read_asset<S: Read + Seek>(&self, key: &str, source: &mut S) -> Result<Asset, AssetError>;
    pub fn read_picture<S: Read + Seek>(&self, picture: &Tree, still: bool, source: &mut S) -> Result<Asset, AssetError>;
}
pub struct Generator { pub app: String, pub version: Option<String>, pub build: Option<u64> }
pub struct Timestamp;            // parse("2026-12-07T15:00:00Z") -> Option, as_str()
pub struct Stamp { pub generator: Generator, pub written: Timestamp }
pub enum FileFault { Refused(Reason), Io(std::io::Error) }     // reason()
pub enum AssetError { Refused(Reason), Io(std::io::Error) }    // reason()
pub struct Asset { pub media_type: String, pub bytes: Vec<u8>, pub size: Option<(u64, u64)> }
pub struct ReadLimits;           // default = the specification's ceilings; with_max_*(n) lower only
```

Identity and matching:

```rust
pub const HT4M: &str = "sha256-ht4m";
pub fn fingerprint_ht4m<R: Read + Seek>(r: &mut R, size: u64) -> io::Result<[u8; 32]>;
pub fn sidecar_name_for(media_file_name: &OsStr) -> Option<OsString>;  // Concert.2024.mkv -> Concert.2024.meedyameta
pub struct Fingerprint { pub algorithm: String, pub value: String }     // ht4m([u8; 32])
pub struct MediaIdentity { file_name, container, size_bytes, duration_ns, fingerprint,
                           sha256, segment_uid, content_digest, streams }  // new(the first five)

impl Manifest {
    pub fn match_entry(&self, file: &MediaIdentity) -> MatchReport;     // { result, notes }
    pub fn differences_from(&self, used: &SameFile, present: &[&str]) -> Vec<Difference>;
}
pub enum Match { SameFile(SameFile), SameContent(EntryId), Stale(EntryId), None, Conflict(Vec<EntryId>) }
pub enum Difference { Tag(String), Chapters, FrontCover }
```

- `EntryRef::media()` gives an entry's identity. `SameFile` (id(), media()) is made only by `match_entry`.
- **Same file** = container, size and fingerprint equal, durations both unknown or within 1,000,000 ns, and `sha256` equal when both have it. The name is not part of it (`name-differs` is noted); names are compared in normalisation form C. Two such entries are a `Conflict` (`entries-conflict`).
- **Same content** = equal `contentDigest` under the same algorithm name. Core never computes one. **Stale** = same name and container, other bytes.
- `differences_from` is section 6.5: with the other media files actually in the folder, file-level tags both entries have, the default edition's chapter starts and first names, and the front covers. Anything returned is the note `entries-differ`.
- A read-only manifest matches nothing.

Editing and writing:

```rust
impl Manifest {
    pub fn add_entry(&mut self, entry: NewEntry) -> Result<EntryId, EditError>;
    pub fn replace_entry(&mut self, at: &SameFile, entry: NewEntry) -> Result<(), EditError>;
    pub fn set_entry_extension(&mut self, at: &SameFile, key: &ExtensionKey, value: Tree, stamp: &Stamp) -> Result<(), EditError>;
    pub fn rebase_entry(&mut self, was: &SameFile, now: MediaIdentity, stamp: &Stamp) -> Result<(), EditError>;
    pub fn write_limits(&self) -> WriteLimits;  pub fn set_write_limits(&mut self, limits: WriteLimits);
    pub fn write_to<W: Write, S: Read + Seek>(&self, out: W, old: Option<S>) -> Result<(), WriteError>;
}
pub struct NewEntry { media, stamp, tags, editions, pictures, attachments, losses, omitted,  // records are Tree
                      extensions: Vec<(ExtensionKey, Tree)>, assets: Vec<NewAsset> }          // new(media, stamp, losses, omitted)
pub struct NewAsset { pub media_type: String, pub bytes: Vec<u8> }
pub fn asset_key(bytes: &[u8]) -> String;                        // the key records name the bytes by
pub struct WriteLimits;   // defaults of 15.1; with_still/animated/pdf/other/file(n) clamp to lowest..ceiling
pub enum EditError { ReadOnly, NoSuchEntry, AmbiguousEntry, Conflict, AlreadyDescribed, TooManyEntries, MissingAsset,
                     UnnamedAsset, AssetTypeConflict, NotCanonicalLanguage,
                     AssetHeldExternally, ItemRefused, OverSetting, Invalid, NewerExtension, BadExtensionKey, NoRandom }
pub enum WriteError { ReadOnly, Refused, TooLarge, NoSource, SourceChanged, Io }
```

- A change is made on a copy and checked; on an error the manifest is as it was. Every edit of a read-only manifest, and writing it, is refused.
- Core never makes an entry from part of the facts (decision D-061): `add_entry` and `replace_entry` take a whole entry, and `set_entry_extension` needs an existing, matched one.
- **Kept:** every other entry, other apps' extensions, unknown members and member order; in a rebuilt entry, unknown members follow the key table of 13.3. An extension is never replaced by a lower `version`. `integrity` is dropped on any change; `schemaVersion` is never changed.
- **Records 1.0 does not define** (a picture or attachment `role`, or a tag `scope.kind`, not in sections 7, 9 and 10) are kept by `replace_entry`, with their bytes, unless a new record of the same key replaced them. A record handed back whole is paired with itself first, then records identical in what 1.0 defines, then records by key. A chapter reference with a null UID is identified by edition, path and start. Chapters with a UID are found anywhere in the entry, and a chapter reference matches whatever order its members are in.
- **Losses** are what `replace_entry` is given, with one exception, so that bytes are not lost: an old loss naming an asset stays, though not supplied again, when a record of an unknown role or scope kind carried into the new entry names that asset, or when no tag, picture or attachment of the old entry named it.
- `replace_entry` keeps `sha256`, `segmentUid`, `contentDigest` and `streams` when the media file is the same and the new identity leaves them out.
- An edit with an earlier `SameFile` checks again that only that entry is for the file (`EditError::Conflict`). `set_entry_extension` writes the file's present name when the match was under a new one.
- **Refused:** a supplied asset nothing in the entry names; a language not already in the entry that is not the canonical BCP 47 tag `meedya-lang` gives, or is an old three-letter code such as `eng` (`NotCanonicalLanguage`); a new `sha256-ht4m` value that is not 64 lower-case hex digits.
- **Pictures that are new or changed** (one handed back as it was is left alone): an asset held as `application/octet-stream` or `text/plain` needs its bytes supplied, and they must show a picture or video type (`AssetTypeConflict` otherwise; the held type stays); a GIF or TIFF needs `origin` `carried` or `kept`.
- **Reading pictures:** use `read_picture`, which applies the GIF and TIFF rule to the record asked about and gives an opaque item the picture type its bytes show. `read_asset` refuses a GIF or TIFF that any picture names other than as `carried` or `kept`.
- An asset held in the reserved `external` form is never removed.
- An asset is removed only when the changed entry named it and no string outside `assets`, values and member names alike, equals its key.
- `rebase_entry` is for a file the app changed itself and proved unchanged in sound and picture: a `sha256` not given is dropped; `streams`, `segmentUid` and `contentDigest` stay when the new identity has none.
- `write_to`: the text without asset data is first read back by this crate's own reader, so nothing it would refuse is produced. Unchanged asset data is copied byte for byte from `old`, which must be the file that was read; non-ASCII that was in it when read is copied too (that item stays unavailable), and any other is `SourceChanged`. For this, the scanner's `Span` (in `Tree::Data`) has the field `non_ascii`, 0 when the text is all ASCII. Output is UTF-8, LF, indented (compact if white space would pass the metadata limit). On an error, throw away what was written. **It does not compare the old file's digest and does not replace any file;** `files::save` does both.
- **Not built:** the order of omission when the whole-file limit is reached (17.7): writing is refused (`TooLarge`) and the app must leave items out and list them in `omitted`.

On disk (feature `files`, module `files`; plan step 7; decision D-060):

```rust
pub fn load(path: &Path, limits: &ReadLimits) -> Result<Option<Loaded>, FilesError>;   // None: nothing there
pub struct Loaded { pub manifest: Manifest, pub file: CompanionFile }                  // give `file` to read_asset
pub fn save<R>(path: &Path, stamp: &Stamp, settings: &FileSettings<'_>,
               edit: impl FnMut(&mut Manifest) -> Result<R, EditError>) -> Result<R, FilesError>;
pub fn preflight(path: &Path, needed_bytes: u64, settings: &FileSettings<'_>) -> Result<Preflight, FilesError>;
// with feature `presentation` too (D-067):
pub enum RecordEntry<'a> { Matched(&'a MediaIdentity), SuppliedByApp }
pub fn record_place(path: &Path, entry: RecordEntry, added_bytes: u64, settings: &FileSettings<'_>) -> RecordPlace;   // never `disabled`; `SuppliedByApp` needs a free entry (64 at most)
pub enum Preflight { New, Update }
pub struct FileSettings<'a> { pub read: ReadLimits, pub write: WriteLimits,
                              pub save: SaveSettings<'a>, pub new_files: PublishSettings<'a> }  // Default
pub enum FilesError { Refused(Reason), ReadOnly(Reason), Edit(EditError), Write(WriteError),
                      Disk(CompanionError), KeptChanging { attempts: u32 },
                      Empty, NotSidecarName, Replaced }                        // code(), reason()
pub const RETRIES: u32 = 3;
// Re-exported from meedya-metadata: CompanionFile, SaveSettings, PublishSettings.
```

- All disk access goes through `meedya_metadata::companion`: a link at the name is never followed, a file with several names is not written (D-070), a read-only one is not written.
- **`save` calls `edit` again** after re-reading if the file changed before the swap, at most 3 more times, so `edit` must match its entry afresh each time and make only its own change. Then `kept-changing`, and the file is left as it is. An error from `edit` writes nothing.
- A missing file is made; `edit` must then add an entry, or nothing can be written. **The entry's stamp decides what is saved:** `add_entry` replaces the file-level generator and time with the entry's, for a new file as for any other, so `save`'s `stamp` is only what a new manifest holds before `edit`.
- **`edit` must change the manifest it is given.** Putting another one in its place (`*m = other`, loaded earlier or `Manifest::new`) would drop what is on disk, so it is refused (`Replaced`, code `manifest-replaced`) with nothing written.
- Assets are copied only from bytes proved to be the ones first read: they are hashed as they are copied, so an old file changed meanwhile (even after being renamed away) makes `save` start again. The old file is closed before the swap.
- **An empty file** is taken to be a name still being reserved for a new file: `load`, `save` and `preflight` look again for about 2 s, then report `Empty` (code `empty-file`, no `reason()`), and never overwrite it. One that is not JSON is read once more after 100 ms before `bad-json` is reported.
- The path must end `.meedyameta`, in any letter case (`NotSidecarName`, code `not-sidecar-name`).
- A missing folder is `io` from both `save` and `preflight`; a folder that cannot be written to is `read-only` from both.
- `save` never writes a file over the read limit, and `preflight` refuses `needed_bytes` over it or over the write limit (`not-produced`, `WriteError::TooLarge`).
- `reason()` also gives the reason inside `Edit` and `Write` errors.
- A short wait of uneven length comes before each new try.
- A newer or `mustUnderstand` file is never given to `edit` (`ReadOnly`); a damaged one is `Refused`. Anything but an ordinary file is `Refused(Reason::NotRegularFile)`; one over the read limit `Refused(Reason::TooLarge)`.
- **A new file on exFAT or FAT32 (macOS)** needs `new_files.journal`, and the app must run `meedya_metadata::publish::recover_all` at start-up.
- `preflight` refuses the same things and a folder or space problem, and leaves nothing behind. Its answer can be out of date at once; only `save` decides.
- `save` does not repeat on `Busy` (another save held the lock past `save.lock_wait`) or any other disk error.

Carrying the old `.meedya.json` (feature `extended-tags`, module `extended_tags`; plan step 9; decision D-062; **provisional** section shape):

```rust
pub const EXTENDED_TAGS_KEY: &str = "com.meedyasuite.extended-tags";
pub fn carry_extended_tags(manifest: &mut Manifest, at: &SameFile, old: &OldFile, stamp: &Stamp)
    -> Result<Carried, ExtendedTagsError>;                       // Added | Already
pub fn read_extended_tags(manifest: &Manifest, at: &SameFile)
    -> Result<Option<ExtendedTags>, ExtendedTagsError>;
pub enum ExtendedTagsError { NotFinite { field }, Fraction, AlreadyHoldsOther, Newer, Malformed(String), Edit(EditError) }  // code()
```

- The section is `{ "version": 1, "draft": true, "carriedFrom": { "fileName", "sha256" }, "tags": {…} }` in an entry that already matched.
- The five fraction fields (`bpm`, each beat-grid `bpm`, and the Serato, Spotify and unknown energies) are written as text that reads back to the same number. NaN and infinity are refused with the field named.
- `Already`: the same old file (by SHA-256) was carried before; nothing changes, even if the carried tags were edited since, so the manifest need not be saved (`files::save` would still rewrite the file). Tags from any other source are never replaced (`already-holds-other`).

`read_extended_tags` accepts a whole-number `bpm` and refuses NaN and the infinities (`not-finite`).

The layout record (feature `presentation`, module `presentation`; issue #170, plan step 11; decisions D-063, D-064; **PROVISIONAL**, the shared specification is not reviewed). Brings in `meedya-composition` (with `matroska` and `output-plan`).

```rust
pub const PRESENTATION_KEY: &str = "com.meedyasuite.presentation";
pub const RECORD_VERSION: i64 = 1;  pub const RECORD_MINOR: i64 = 0;
pub enum FileFacts<'a> { Mp4(&'a Mp4Layout), Matroska(&'a MkvLayout) }    // the media file as just read
pub struct Record { minor, document: VideoPresentation, mapping: Vec<Mapping>,
                    written_against: Tree, status: Vec<Tree>, original: Option<Tree> }
pub struct Mapping { track: TrackId, id: NativeTrackId, stream_index_seen: Option<u64> }
impl Record { pub fn new(document, file: &FileFacts) -> Result<Record, RecordError>; }
pub fn embed_record(m: &mut Manifest, at: &SameFile, record: &Record, stamp: &Stamp) -> Result<(), RecordError>;
pub fn read_record(m: &Manifest, at: &SameFile, file: &FileFacts) -> Result<Option<Reading>, NotApplied>;  // { record, notes }
pub fn derive_record(job: &Job) -> Result<Record, RecordError>;
pub struct Job<'a> { source, source_record: Option<&Record>, output: FileFacts, plan: &OutputPlan,
                     new_ids: &[NewTrackId],
                     fallback: Option<&NativeTrackId>,                     // a hybrid's newly drawn picture
                     timeline: Timeline }                                  // Unchanged | Changed { corrected }
pub enum NotApplied { VersionUnknown, Entry(EditError), Malformed, Document, TrackMissing, TrackRepeated,
                      TrackKindDiffers, TrackShared, MappingDisagrees, OutOfDate(Vec<Changed>),
                      FileUnreadable(String) }                                            // code()
pub enum Note { NewerMinor(i64), UnknownFieldsIgnored, TracksNotDescribed(usize),
                StreamIndexDiffers { .. } }                                           // code()
pub enum RecordError { Document, Unstorable(Reason), Track { .. }, TimelineChanged, Fallback, Rebind, NewerRecord, Edit }  // code()
```

- **The match is checked again** by every function here and by `read_extended_tags` / `carry_extended_tags`: an entry that is gone or changed, two entries with its ID, another entry claiming the file, or a read-only manifest is an error (`presentation-entry`, `edit-refused`), never "there is none".
- **Native track IDs are unique across the whole record**, whatever its assets (`presentation-track-shared` on reading, `track-not-in-file` on making).
- **Reading** needs a `SameFile`, then checks in order: version and `essential`; the document; every mapped identifier once in the file with the right kind; `mapping` agrees with `document`; the file's layout values equal `written_against` (else `presentation-out-of-date` with both values). The first failure means: play the file normally; the record is kept. Nothing is changed by reading.
- Nothing is matched by position, name or size. A changed place among the tracks is only a note (Matroska only; the MP4 reader gives none).
- `written_against` holds the track headers and, for MP4/MOV video tracks, the edit list and clocks that `mp4_timing` works from (large numbers as text). A newer minor version's extra values are passed over and reported; tracks the record does not describe are reported.
- `Record::new` replaces the document's `mp4_header` and `raw` values by the file's (no header for Matroska); what the source said stays in `original`. Every document track needs a `native_id` in the file.
- **Embedding** refuses a document with fractions, numbers past ±(2^53-1) or too deep nesting. It never replaces a record of an unknown or newer (also newer minor) version, or one whose document it cannot read (such as a newer `schema_version`); it always writes `RECORD_MINOR`, with only that version's `written_against` values; when it replaces one it keeps its unknown members and its first `original`.
- `derive_record` drops the tracks the plan does not carry, with what depends on them: a composition that lost any view, or that the plan did not carry whole (left out, or naming a missing track), is removed, as is a group the planner drops; part of a layout is never offered as the whole. It rebinds the rest, and keeps `original` (the source record's, else made from the source document). `original` is never used to write or play.
- **Hybrid with a newly drawn picture** (D-067): `Job::fallback` must be given exactly when the plan has a `new_tracks` entry with `stands_in` (else `fallback-not-recorded`). The record gains that video track (`fallback`, or `fallback-2`…) and its `FallbackFor` link to the composition, when the composition is kept. A flattened picture (`Flatten`) is not added.
- `status` is descriptive only (what the document holds but the file does not is `sidecar_only`); no `part` is written.

Comparing a record with the file (module `compare`, same feature; plan step 12; decisions D-065, D-072 to D-074; **PROVISIONAL**):

```rust
pub fn compare_with_file(record: &Record, file: &FileFacts) -> Result<Comparison, NotApplied>;
impl Comparison {
    pub fn differences(&self) -> &[Difference];                    // { group, subject, file: Tree, record: Tree }
    pub fn effective(&self, prefer_record: bool) -> &VideoPresentation;
    pub fn left_out(&self, prefer_record: bool) -> &[LeftOut];     // Composition | Link | Schedule
    pub fn either_or(&self) -> Option<&CompositionId>;             // a hybrid's "this or those"
    pub fn notes(&self) -> &[FileNote];                            // { code, track, value }: unreadable values
}
pub enum PropertyGroup { Placement, OnOff, Groups, Links, Labels, Timing, Schedules }
pub enum Subject { Presentation, Composition(CompositionId), Track(TrackId), Group(GroupId) }
```

- The record must fit the file by the same checks as `read_record`; a record written against other values is refused (`presentation-out-of-date`, with both values) and is never combined with the file.
- **The file wins what it states; the record fills the rest** (D-065, D-072). The unit is one property group of a composition, track or group, and **each of language, "original", roles and title on its own**; a difference is listed only where both state different values. `prefer_record` (normally `false`) changes only the effective view. Nothing is changed on disk.
- A Matroska value that exists only because the element is absent, and a language of `und`, never beat a stated one. Matroska states no layout or links.
- **The record is validated** as a stored one is (version, size, structure): `presentation-document-refused`, also when no identifier is left for something only the file holds.
- **Kept for reference** (archival or unknown provenance): such groups, links, time maps and compositions are in **neither** effective view and never make a difference; they stay in the record. Anything in use that rests on one (a composition showing such a group, a link to such a composition) is in `left_out` (D-074). Such a label never masks the file's.
- **A Matroska role flag written as 0** states that this role, and no other, is absent: the record cannot fill it in, and claiming it is a difference (D-073). `prefer_record` still shows the record's roles.
- A track the file switches off is not a default, described by the record or not. A record repeating the file's own default flag is no difference.
- A record group of pictures the file shows together is a difference; the file's layout stays.
- Where two links cannot both stand (fallbacks in opposite directions, a loop, a second target where one is allowed), the side in use wins and the difference names only the file's links in the way.
- `notes` covers unreadable or unrecognised languages, language fields that disagree, a title that is unreadable or too long, a flag out of range and a timing the model cannot hold.
- A timing the file states that the model cannot hold (a speed other than 1, a held picture) gives no time map in the default view, never the record's; it is in `differences` and `notes`.
- Each mapped track's `mp4_header` and `raw` are the file's. A view keeps its identifier when the file's placement is used.
- A schedule goes with the file's placement only when the views show the same things; otherwise it is in `left_out`, as is any other composition or link that no longer fits.
- **Hybrid, only when unambiguous:** the file shows exactly one picture (MP4/MOV: the reader's own `shown`, D-071; Matroska: enabled and not `FlagDefault` 0, or the only enabled one) and the record links it as `FallbackFor` exactly one composition, whose tracks are all others: no difference for that composition; `either_or` names it and it is the default. A composition showing both is left out; another default in the record is a difference. With two such compositions, or none shown alone, there is no exception. If the alternative cannot be placed beside what the file states, it is left out with every link to it or its views, its identifier is not reused, and `either_or` is `None`. Never show both.

The shared example files are in `tests/vectors/meedyameta/` (copied data only; decision D-068; `ORIGIN.md`, `SHA256SUMS`), checked by `crates/meedya-sidecar/tests/vectors.rs` on every run.

- Reading order: length against the file limit, the scan, `format`, `schemaVersion`, `mustUnderstand`, then the structure. A higher major version or any `mustUnderstand` name gives `ReadOnly`; such a file's structure is not judged and none of its assets is handed out.
- The structural check follows the draft's JSON schema, plus the UID value, path forms in names, and the text length limits. A `sha256-ht4m` value that is not 64 lower-case hex digits is read, as the schema allows 1 to 256 characters, but never matches a file. Unknown members, roles and kinds are accepted and kept.
- A reader enforces the ceilings (15.1), not anybody's writing settings. The default whole-file limit is therefore 1 GiB.
- An asset is checked only when asked for: base64 alphabet, `bytes` against the data, the type from the first bytes, its class ceiling, the digest, then the picture header (D-129's limits as kept by D-377: 16,384 a side, 268,435,456 pixels; 150 million for WebP and JPEG XL; 64 million for a PNG with a palette or interlacing). A header that cannot be measured gives `size: None` and is not refused, so whoever decodes must still bound it. The claimed `width`, `height`, `frames` and `durationNs` are not compared with the header: the draft gives no reason code for a difference.
- SVG is always `svg-not-supported`: there is no cleaner here.
- **Not checked:** `integrity.documentDigest`.

```rust
pub fn scan<R: Read>(reader: R, limits: &ScanLimits) -> Result<Tree, ScanError>;

pub struct ScanLimits { /* private */ }   // Default: 1 GiB file, 64 MiB metadata part
// with_max_file_bytes(n), with_max_metadata_bytes(n): lower only; max_file_bytes(), max_metadata_bytes()

pub enum ScanError { Refused { reason: Reason, offset: u64 }, Io(std::io::Error) }  // reason() -> Option<Reason>

pub enum Tree { Null, Bool(bool), Int(i64), Text(String), List(Vec<Tree>),
                Object(Vec<(String, Tree)>), Data(Span) }   // get(name) -> Option<&Tree>
pub struct Span { pub start: u64, pub len: u64 }

#[non_exhaustive] pub enum Reason { /* the 31 codes of the draft, section 21 */ }  // ALL, code(), Display
```

- One pass, no recursion, any JSON value at the top. Refuses: a byte-order mark (`bom`), bad UTF-8 or a lone surrogate (`bad-utf8`), anything not JSON or cut off (`bad-json`), a repeated member name (`duplicate-key`), `NaN`/`Infinity` (`non-finite-number`), a decimal point or exponent (`fraction-number`), more than 16 digits or beyond ±(2^53-1) (`integer-too-large`), more than 64 levels or chapters over 16 deep (`too-deep`), the fixed count limits (`too-many`), more than 4,000,000 values in all (`metadata-too-large`; see below), and the two size limits (`too-large`, `metadata-too-large`). `-0` is read as 0.
- Count limits applied: 64 entries, 4,096 assets; per entry 50,000 tags, 256 editions, 100,000 chapters in all, 100,000 pictures, 4,096 attachments; 1,024 values per tag. **Text length limits are not applied here.**
- At most 4,000,000 values in the whole file (every object, list, string, number, `true`, `false` and `null`; member names are not counted), else `metadata-too-large`: without it a 64 MiB file of one-digit numbers holds gigabytes. **The draft specification's 15.2 has no such limit**; it is MeedyaMuxer's (`src/engine/meedyameta.py`, `VALUE_LIMIT`), with the same code.
- The `data` string of an asset (`assets.<key>.data`) is checked as JSON but not kept: `Tree::Data` says where it is, counted from where reading started. It does not count towards the metadata limit. Base64 is not checked here.
- An error holds a reason and a byte offset, never any of the file's content.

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

**Known fault, not yet fixed: several languages on an ID3v2 file do not survive `save`.** Measured on a real MP3 (stand-in review of revision 5): a file whose one `TLAN` frame lists `por`, `deu` and `zho` comes back from `open` → `save` with three `TLAN` frames, and lofty then reads only the last (`zho`). It is the fault `meedya-metadata`'s `gather_languages_before_saving` fixes for that crate's saves, but this crate is built on lofty **0.21**, whose `TaggedFile` is a different type that helper cannot take; moving this crate to lofty 0.22 changes the lofty types its public API hands out (`inner`, `primary_tag`, …), so it is left for a separate change. Until then, a caller that needs several languages kept should not save such a file through `TagFile`. Since the stand-in review of revision 6, a file split this way is mended by `meedya-metadata`'s next save (`tag_io` writes and `embed_synced` read every split frame back and write one), and `read_tags` returns every language; it is `TagFile::save` itself that still splits them (#100).

#### `model::ExtendedTags`

```rust
pub struct ExtendedTags {
    pub bpm: Option<f64>,
    pub key: Option<MusicalKey>,
    /// Source-scale-aware. NOT `Option<u8>` — see EnergyValue below.
    pub energy: Option<EnergyValue>,
    pub cue_points: Vec<CuePoint>,
    pub loops: Vec<LoopPoint>,
    pub beat_grid: Option<BeatGrid>,
    pub comment: Option<String>,
    pub ai_content: AiContentFlags,
    pub stems: Option<StemMetadata>,
    pub play_history: PlayHistory,
}

/// Energy carries its source scale so consumers can canonicalise correctly.
/// `to_canonical()` returns `Option<u8>` on a 1-10 scale, and `None` for
/// `Unknown` — we do not guess about scale.
pub enum EnergyValue {
    Mik(u8),          // canonical 1-10
    Serato(f32),      // float, typically 1.0-10.0
    Rekordbox(u8),    // 1-10
    Beatport(u8),     // 1-10
    Spotify(f32),     // continuous 0.0-1.0
    Normalised(u8),   // already canonical 1-10
    Unknown(f32),     // scale unknown; to_canonical() -> None
}

pub enum Source {
    MeedyaMeta, Standard, Serato, Rekordbox, Traktor,
    VirtualDj, MixedInKey, Unknown, Sidecar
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

#### Modules not covered above

These are fully implemented and root-re-exported, and were missing from earlier revisions of
this file. Signatures below are the crate-root re-exports.

**`ai_content`** — AI-disclosure flags (#43).
```rust
pub struct AiContentFlags { /* is_ai, ai_used, ai_enhanced, detail */ }
pub fn read_ai_content(..); pub fn write_ai_content(..); pub fn clear_ai_content(..);
pub fn parse_bool_truthy(value: &str) -> Option<bool>;
```

**`stems`** — stem-collection metadata (#42).
```rust
pub struct StemMetadata; pub enum StemRole; pub enum StemSource;
pub fn read_stems(..); pub fn write_stems(..); pub fn clear_stems(..);
```

**`play_history`** — play/skip counts with timestamps (#56).
```rust
pub struct PlayHistory;
pub fn read_play_history(..); pub fn write_play_history(..); pub fn clear_play_history(..);
pub fn record_play(..); pub fn record_skip(..);
```

**`genre_hierarchy`** — Beatport-style genre → subgenre → style (#46). Writes the leaf to the
standard `Genre` field and the structured levels to `MeedyaMeta` (standards-first).
```rust
pub struct GenreHierarchy;
pub fn read_genre_hierarchy(..); pub fn write_genre_hierarchy(..); pub fn clear_genre_hierarchy(..);
```

**`quick_tag`** — TOML-driven mood/energy/style buckets (#48).
```rust
pub struct QuickTagSchema; pub struct QuickTagCategory; pub struct QuickTagValues;
pub enum QuickTagValidationError;
pub fn read_quick_tags(..); pub fn write_quick_tags(..); pub fn clear_quick_tags(..);
pub fn validate_quick_tags(..);   // re-export of quick_tag::validate
```

**`conflict_policy`** — declarative tag-conflict resolution with an audit trail (#54). The
caller builds `Vec<Candidate<T>>` from source-specific readers and calls `resolve_conflict`;
`Resolution<T>` carries the winner **and** the losers.
```rust
pub struct Candidate<T>; pub struct ConflictPolicy; pub enum Tiebreak;
pub enum ResolvableField; pub enum ResolutionError;
pub fn resolve_conflict(..);      // re-export of conflict_policy::resolve
ConflictPolicy::default_policy(); ConflictPolicy::prefer_sidecar();
```
`Source::Sidecar` is the `.meedyameta` file beside the media file; `Source::MeedyaMeta` still
means tags inside the media file. `default_policy` ranks `Sidecar` last for every field (now
listed below `Unknown`, which is listed too), and a policy that does not list it ranks it below
every other unlisted source. `prefer_sidecar` puts it first and is never applied by itself.
`Resolution::conflicts` now also holds a **different** value from the winner's own source (before,
it was dropped); only an exact repeat of the winner is left out. **Changes for callers:** `Source`
has a new variant (an exhaustive `match` needs it), and `resolve_conflict` now needs
`T: PartialEq`. Nothing reads a sidecar into a candidate yet.

**`sidecar_json`** — the old `.meedya.json` file, **read only** (#57; decision D-062).
**Removed:** `write_sidecar`, `write_sidecar_with_format`, `SidecarFormat` and `SidecarError`,
and `read_sidecar` now returns a different type. No caller was found in the MeedyaSuite
repositories on the planning machine; an app kept elsewhere must change.
```rust
pub fn read_sidecar(media: &Path) -> Option<OldSidecar>;     // None: there is none
pub enum OldSidecar { Old(Box<OldFile>), Newer { version: u64 }, Unreadable(String) }
pub struct OldFile { pub sidecar: MeedyaSidecar, pub file_name: String, pub sha256: [u8; 32] }
pub struct MeedyaSidecar { version, generated_by, generated_at, extended_tags }
pub fn sidecar_path_for(media: &Path) -> PathBuf;
pub const SIDECAR_SCHEMA_VERSION; pub const SIDECAR_SUFFIX; pub const MAX_SIDECAR_BYTES;  // 1 MiB
```
A link at the name is never followed, nothing over 1 MiB is read, and no result changes the
file. `serde_json` now has `float_roundtrip` on, so that old numbers are read exactly.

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
   // refused on an M4A file (no atom for the AcoustID item): there, write
   // CommonTag::MusicBrainzRecordingId with write_tags instead
```

### ReplayGain analysis + tagging

```text
1. let analyzer = fingerprint::ReplayGainAnalyzer::new(ffmpeg_path);
2. let result = analyzer.analyze_track(&path).await? → ReplayGainResult
3a. Track mode: metadata::tag_io::write_replaygain_tags(&path, &result, None)?
3b. Album mode: collect one ReplayGainResult per track into `tracks: Vec<ReplayGainResult>`,
    then let album_result = analyzer.compute_album_gain(&tracks); // Option<AlbumGainResult>
    and call write_replaygain_tags(&track_path, &track_result, album_result.as_ref())? per
    track (album_result is threaded through the same call, not a separate write)
   // refused on an M4A file (no atom for the reference loudness): there, write
   // the gains and peaks with write_tags instead
```

### Lyrics fetch + write

```text
1. let lyrics = lyrics::LrclibProvider::new().fetch(&TrackQuery { ... }).await?;  // Err, not None, when not found
2a. lyrics::sidecar::write(&media_path, &lyrics)?;        // .lrc next to file; Ok(None) if no synced lines
2b. lyrics::embed::embed(&media_path, &lyrics)?;          // tag-embed via meedya-metadata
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
1. let lyrics = LrclibProvider::new().fetch(&query).await?;   // Err (not None) when not found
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

All crates share workspace `version = "0.4.0"` (0.4.0 made every writer save through one safe route and added `publish`, see [release notes](release-notes/0.4.0.md); 0.3.0 added `meedya-metadata::check` and the `check-ffmpeg` feature; 0.2.0 changed `meedya-metadata`'s tag types: new fields and the `UtcDateTime` value type). Pre-1.0, minor-version bumps may include breaking changes; please pin to a git revision or tag in downstream apps until 1.0.

As of **0.2.0** (#65), `CommonTag` is `#[non_exhaustive]` and `identifier_types` is a new additive module. `meedya_metadata::MetadataError` gained `UnrecognisedLanguage` and is `#[non_exhaustive]`.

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

**MSRV**: Rust 1.82 (declared via `rust-version` on `[workspace.package]`, inherited by every member crate; driven by `Option::is_none_or`).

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
