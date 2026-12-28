# Plan: several videos in one file (multiview, picture-in-picture) — issue #161

**Status:** plan, 28 December 2026, against `424a57c`. No code written, nothing built or tested. Sources: the [brief](../advanced-multiview-implementation-brief.md), #161, #112, #137, #153, #140, MeedyaSuite-specs `main` at `9f171ce`. The shared specification (Specs #17) is **not yet reviewed**, so everything here is provisional. When the work lands, add one closing line.

**Words used.** *Alternates*: tracks of which one is shown at a time (camera angles). *Composition*: tracks shown together, each in its own place. *Canvas*: the area they are placed on. *Track header* (`tkhd`): the MP4/MOV record holding a track's on/off flags, front-to-back number (`layer`), alternates number (`alternate_group`), position numbers (`matrix`) and size.

## 1. Audit (read from the code, not the documents)

| Already here | What it really does | Use for #161 |
|---|---|---|
| `meedya-lang/src/presentation.rs` | Orders **language menus**. Nothing about video, position or layers. | Not a base, despite the name. |
| `meedya-lang/src/{tag,roles,tracks}.rs` | Language tags, track types, six roles (no sign-language role), stored order. Not re-exported by `meedya-core`. | Reuse in slice 5. |
| `meedya-codecs` `VideoCodec`, `ContainerFormat` | Lists of formats. `is_stereoscopic()` marks MV-HEVC and MV-H264. Nothing says what a container can do with several videos. Depends on `tokio` and `which`. | Names only, later. |
| `meedya-codecs/src/{ffprobe,mediainfo}.rs` | Read the **first audio track** only (`a:0`; first `Audio`). No video fields. | Not usable. |
| `meedya-metadata/src/media_check.rs` | **Private** MP4 walker: fingerprints media, checks chunk positions after a save. Never reads `tkhd`, `mvhd` or `elst`. | Good pattern (bounded nesting, damage refused). Do not alter it; it guards saves. |
| `meedya-metadata` `safe_save`, `publish`, `check` | The only permitted way to save or publish (D-015, D-018, D-035, D-045). | Required for slice 9. |
| `meedya-tags-extended/src/sidecar_json.rs` | Old `.meedya.json` file for DJ tags; refuses other versions. #140 replaces it. | Do not extend. |

**Missing entirely:** a model of several video tracks, alternates, compositions, geometry, exact fractions, a track-header or edit-list reader, any Matroska track reader, capability and loss reports. A search of the Rust code for `tkhd`, `alternate_group`, `TrackUID`, `elst`, `StereoMode`, multi-angle and picture-in-picture found no such code. The specs name the ideas `meedya.presentation` and `meedya.multi-angle` but contain no field-level model to copy.

**Neighbours, not to duplicate:** picture shape, black bars and crop belong to #137/#153; track descriptions and names to #112/#117; the sidecar file to #140.

**Facts checked at source.** Apple: lower `layer` is in front; `alternate_group` 0 means no group; the matrix is 32-bit fixed point, 16.16 except the last column, 2.30. RFC 9559: `TrackUID` is 1 to 2^64-1; `TrackCombinePlanes` builds a 3D track; `TrackOverlay` is reclaimed (withdrawn); the text contains no picture-in-picture or z-order wording. **NOT RUN:** the ISO 14496-12 text (paid), so its flag `0x8` ("size is an aspect ratio", where QuickTime says "in poster") is from memory; slice 2 must confirm it. No player was tested.

## 2. Proposed issues, in order

Opus plans and reviews; the tier shown builds. "Done" always includes tests, `docs/API.md`, and the format, lint and test commands in `AGENTS.md`.

| # | Title and scope | Needs | Accepted when | Builder |
|---|---|---|---|---|
| 1 | **Video layout model**: section 3 | nothing | Section 3 test list passes | Sonnet |
| 2 | **Read MP4/MOV layout facts** (read-only): brand, `mvhd` matrix, `tkhd`, `elst`, `tref`, for video tracks. Feature `isobmff`, no new dependency | 1 | Hand-made byte samples for versions 0 and 1, MP4 and MOV; raw numbers exact; cut-short, oversized and nested files refused, never a crash; work grows in line with file index size | Sonnet |
| 3 | **Translate MP4/MOV position to and from the model** (calculation only): track then movie matrix, right-angle rotation, layer to order, ties reported, anything else "not translated" with raw kept | 1, 2 | Opus-written worked examples pass; there-and-back is exact or reports the difference; a rotated phone video is **not** called picture-in-picture | Sonnet |
| 4 | **Timing**: exact time mapping, edit lists, start offsets, gaps, views that appear and disappear | 1, 2 | Exact fractions throughout; differing frame rates and negative starts covered | Sonnet |
| 5 | **Links and labels**: audio/subtitle to view, language, roles, title, fallback track | 1 | Uses `meedya-lang`; unknown and dangling links reported; a sign-language role, if wanted, follows the language policy's change process | Sonnet |
| 6 | **Read Matroska/WebM track facts** (read-only, bounded): TrackUID, flags, 3D plane links. Feature `matroska` | 1 | UIDs exact to 2^64-1; 3D planes never reported as picture-in-picture | Sonnet |
| 7 | **Capability and output planning** (no files touched): the brief's four output modes; what is native, translated, kept only as a record, or lost | 3, 4, 5, 6 | Every source track is accounted for in every plan; each loss has a stable code; nothing claims a player works without recorded evidence | Sonnet |
| 8 | **Store the layout where the container cannot** | 1, **#140**, **Specs #17** | One reviewed mapping; unknown versions kept untouched; file and record disagreeing is reported, the file's own values first | Sonnet |
| 9 | **Write native MP4/MOV layout** through the existing safe save | 3, 7, **Specs #17** | Only the intended header bytes change; media identical; an independent reader agrees | Sonnet, Opus-written byte plan |
| 10 | **Shared test files and Swift/web access** | 2 to 9, #28, #29 | Small synthetic files; the same expected results used by the apps | Sonnet; Haiku for lists |

**Not scheduled:** Blu-ray BonusView, DVD angles, HLS/DASH, live sources, MV-HEVC view identity. Keep them as a list on #161 until specs or lawful samples exist. Pixel composition, decoding and screens belong to the apps. Slices 2 to 7 are read-only or calculation, so they may proceed provisionally; 8 and 9 wait for the specification review.

## 3. First slice: the video layout model

**Where:** a new crate, `crates/meedya-composition`. Not `meedya-lang` (language policy only) or `meedya-codecs` (brings in process-running code that a browser build should not need). Dependencies: `serde`, `serde_json`, `thiserror`, all already in the workspace. In `meedya-core`: feature `composition`, included in `full`, **not** in `default` while the specification is unreviewed. Say in the crate header that it is provisional and that `meedya_lang::presentation` is unrelated.

**Files:** `lib.rs`, `id.rs`, `rational.rs`, `native.rs`, `model.rs`, `validate.rs`, `json.rs`.

Sketches only, **not compiled**. Public structs and enums are `#[non_exhaustive]`; structs get a `new`. Words serialise as `snake_case`.

```rust
// id.rs: AssetId, TrackId, GroupId, CompositionId. Separate types over a private String,
// read through TryFrom<String>. 1..=128 ASCII letters, digits, '.', '_', '-', ':'.
// rational.rs: private fields, always in lowest terms, den 1..=2^32. JSON text "1920" or "2973/2".
pub struct Rational { num: i64, den: u64 }          // Ord by i128 cross-multiplication
// native.rs
#[serde(tag = "scheme", rename_all = "snake_case")]
pub enum NativeTrackId {
    Mp4 { track_id: u32 },                          // not 0
    Matroska { track_uid: u64 },                    // not 0; JSON decimal text
    MpegTs { program_number: u16, pid: u16 },       // pid <= 0x1FFF
    Rendition { id: String },                       // HLS/DASH; 1..=1024 bytes
}
pub struct Mp4TrackHeader {                         // exactly as stored, never "tidied"
    pub flags: u32, pub layer: i16, pub alternate_group: i16,
    pub matrix: [i32; 9], pub width: u32, pub height: u32,
}                                                   // is_enabled() = 0x1, is_in_movie() = 0x2
pub struct RawField { pub name: String, pub value: String }   // other containers' values
pub enum Provenance { Native, Translated, Meedya, Archival, Unknown }
// model.rs
pub struct VideoPresentation {
    pub schema_version: u32,                        // SCHEMA_VERSION = 1
    pub assets: Vec<Asset>,                         // Asset { id }
    pub tracks: Vec<VideoTrack>,
    pub alternate_groups: Vec<AlternateGroup>,
    pub compositions: Vec<Composition>,
    pub default_composition: Option<CompositionId>,
    #[serde(flatten)] extra: BTreeMap<String, Value>, // private; read by unknown_fields()
}
pub struct VideoTrack { pub id: TrackId, pub asset: AssetId, pub native_id: Option<NativeTrackId>,
    pub mp4_header: Option<Mp4TrackHeader>, pub raw: Vec<RawField> /* + extra */ }
pub struct AlternateGroup { pub id: GroupId, pub provenance: Provenance,
    pub members: Vec<TrackId>, pub default: Option<TrackId> /* + extra */ }
pub struct Composition { pub id: CompositionId, pub provenance: Provenance,
    pub canvas: Canvas,                             // width, height: Rational
    pub views: Vec<View> /* BACK TO FRONT; + extra */ }
pub struct View { pub source: ViewSource, pub rect: Rect, pub fit: Fit /* + extra */ }
pub enum ViewSource { Track(TrackId), AlternateGroup(GroupId) }  // a group = whichever is chosen
pub struct Rect { pub x: Rational, pub y: Rational, pub width: Rational, pub height: Rational }
pub enum Fit { Contain, Cover, Stretch }            // default Contain: keeps the picture's shape
```

**Rules the builder must not change**
1. **Order is list order: the first view is furthest back.** There is no layer number in the model, because MP4 counts the other way and allows ties. The file's own `layer` stays in `mp4_header`.
2. Canvas: origin top left, x right, y down, square pixels. No decimals (`f32`/`f64`) anywhere.
3. A track may be in **one** alternates group at most (MP4 has one number per track). So each view claims one "slot": its group if it has one, else itself. Two views in a composition with the same slot is an error. This catches alternates shown together and a track shown twice, in one pass.
4. Raw header values are evidence. The model never derives a composition from them and never interprets flag `0x8`. If a `Native` group's members carry MP4 headers whose asset or `alternate_group` differ, or the number is 0, warn; never correct it.
5. `Archival` and `Unknown` values are records, not instructions: `Provenance::is_actionable()` is false for both. A default composition that is not actionable gives a warning.
6. A new optional field keeps the schema version. A new word in an enum, or a changed meaning, raises it.
7. An ordinary MV-HEVC or side-by-side 3D stream is **one** track here. Its two eyes are never two views.

**Checking.** `validate(&self) -> Validation { errors: Vec<ModelError>, warnings: Vec<ModelWarning> }` reports everything, in document order. Check the count limits first; if one is exceeded, return only those errors. Use hash maps, not nested searches.

- `ModelError` (`thiserror`, each with a stable `code()`): `LimitExceeded { what, found, max }`, `DuplicateId { kind, id }`, `DuplicateNativeId { asset, first, second }`, `InvalidNativeId { track }`, `InvalidMp4Flags { track }` (over 24 bits), `UnknownReference { from, kind, id }`, `EmptyGroup`, `RepeatedGroupMember`, `TrackInSeveralGroups`, `DefaultNotInGroup`, `EmptyComposition`, `SameSlotShownTwice { composition, first_view, second_view }`, `InvalidCanvas`, `InvalidRect`.
- `ModelWarning`: `NativeGroupDisagrees`, `ViewOutsideCanvas` (wholly outside; partly outside is fine), `DefaultNotActionable`.
- Limits (public constants): document 1 MiB; assets 64; tracks 256; groups 256; compositions 64; views per composition 64; raw fields per track 64; raw text 4,096 bytes; canvas side above 0 and at most 65,536; rectangle sides above 0; every rectangle number within ±1,000,000.

**Reading and writing JSON** (`json.rs`; bytes only, no files):
- `from_json(&[u8]) -> Result<(VideoPresentation, Vec<ModelWarning>), DocumentError>`: check the size **before** parsing, then read `schema_version` alone, then the whole document, then validate.
- `from_json_unchecked`: the same without validation, for tools that must show a broken document.
- `to_json(&self) -> Result<String, DocumentError>`: refuses an invalid or oversized document.
- `DocumentError`: `TooLarge`, `Json`, `UnsupportedVersion { found, supported }` (including 0), `Invalid(Vec<ModelError>)`. On an unsupported version the caller keeps the original bytes untouched.
- Unknown fields survive read then write. Known limit, to document: an unknown whole number above 2^64-1 becomes a decimal in `serde_json`.

**Tests** (Sonnet writes them with the code; at least 80% of changed lines covered)
1. Identifiers: empty, 128 and 129 characters, a space, a non-ASCII look-alike letter; the same through JSON.
2. `Rational`: reduces; zero, negative and too-large bottom numbers refused; `i64::MIN` and `i64::MAX` ordering without overflow; text there-and-back; `"1.5"`, `"+1"`, `" 1"`, `"1/"` refused.
3. TrackUID `18446744073709551615` is text in JSON and exact on return; a JSON number is refused.
4. MP4 header: negative `layer` and matrix extremes unchanged after there-and-back; only `0x1` and `0x2` interpreted.
5. Worked examples: picture-in-picture, side by side, 2×2 grid, angles only, and picture-in-picture whose main view is an alternates group. Compare one with a fixed JSON text, so a format change is noticed.
6. Every error and warning above: one document that triggers only it, and a near miss that does not.
7. Same slot: two alternates; a group with its own member; the same track twice; two different groups (allowed).
8. The same native ID in two assets is allowed; in one asset it is refused.
9. Several faults in one document are all reported, in order; over-limit documents return only limit errors.
10. Unknown fields at all six levels that keep them survive; versions 0 and 2 give `UnsupportedVersion`, even when the rest has a different shape.
11. Oversized, cut-short and deeply nested JSON gives an error, never a crash.
12. A largest-allowed document validates without repeated searching (check by reading the code; no timing test).

`Asset` also keeps `extra`; the six levels are document, asset, track, group, composition, view.

**Also in the same change:** workspace `Cargo.toml` and `Cargo.lock`; `meedya-core` feature, re-export and feature docs; `docs/API.md`, `README.md`, `.claude/CLAUDE.md`, `.claude/CONTEXT.md`, `.OpenAI/CONTEXT.md` (crate counts already disagree: 11 and 12; it becomes 13) and freshly **measured** test totals; `.claude/HISTORY.md` and `HANDOFF.md`; a decision file, next free number D-051, marked "applied from the plan, not an owner answer", plus its index line.

**Left out on purpose:** reading or writing media, rotation, opacity, cropping, timed changes, languages, audio links. Nothing creates compositions from files until slice 3, which adds rotation first.

## 4. Decisions

**Needing the owner now: none.** The owner has already chosen "audit, plan, then first slice". Two questions may arise later; asking now would be guessing:
- *Slice 8:* if the specification review finds more than one sound place to keep a layout in a Matroska file (inside it, or in the `.meedyameta` file beside it), the owner may need to choose.
- *Slice 9:* what an ordinary player shows for a picture-in-picture MP4 is unknown. Measure first; ask only if the result forces a choice between a good fallback and a larger file.

**Settled from the brief and the owner's principles (the owner may overrule):**
- Keep every video track by default; flatten to one picture only when a person asks.
- The file's own values win; Meedya's extra record only fills gaps; disagreements are shown.
- If a target cannot hold a layout, keep the tracks, keep the layout as a record where possible, and say what was lost.
- Position numbers alone never prove picture-in-picture; at most the app says "possible".
- Matroska: no withdrawn elements, and no claim that a standard picture-in-picture exists.
- No code is copied from MeedyaMuxer, which has no licence file (its D-307).
- Building uses Sonnet or Haiku under the newer core rules, although this repository's older rule 3 allows Opus for complex building. Reviews stop when no serious fault remains (core rule A6.4).
