# Build specification: MP4/MOV position to and from the layout model (issue #161 slice 3, #165)

- **Status:** specification, 29 December 2026, against `153fbeb`. Not yet reviewed; provisional until Specs #17 is reviewed. No Rust written. When the work lands, add one closing line. Builder: Sonnet, medium effort. Reviewer: Opus.
- **Scope:** calculation only. No file access, no writing of MP4 bytes, no timing, sound or subtitles. Never say "picture-in-picture" in a type, code or message: a position does not prove it.
- **Checked at source** (Apple QuickTime File Format, read 29 December 2026): the matrix is `[a b u; c d v; x y w]`, stored in the order `a b u c d v x y w`; a point is a **row** on the left, `[x y 1] × M`; all numbers are 16.16 except `u v w`, 2.30; the movie matrix applies to the track atoms; lower `layer` is in front; `alternate_group` 0 means none; flags `0x1` enabled, `0x2` in movie. **Our reading, not quoted text:** the track's picture is stretched to the rectangle `(0,0)` to `(width,height)` before the matrix. **NOT RUN:** the ISO 14496-12 text (paid); no player was tested.
## 1. Files
- `crates/meedya-composition/src/model.rs`: `Rotation`, and two new fields on `View` (always compiled). Re-export `Rotation` from `lib.rs`.
- `crates/meedya-composition/src/mp4_translate.rs`: everything else. `#[cfg(feature = "isobmff")] pub mod mp4_translate;`. No new feature, no new dependency.
- Tests: section 9. Do not change `isobmff.rs`, `rational.rs`, `validate.rs` or `SCHEMA_VERSION`.
## 2. Model change
```rust
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")] #[non_exhaustive]
pub enum Rotation { #[default] Rotate0, Rotate90, Rotate180, Rotate270 }  // "rotate0" .. "rotate270"
// View, after `fit`:
#[serde(default, skip_serializing_if = "Rotation::is_none")]  pub rotation: Rotation,  // is_none() = Rotate0
#[serde(default, skip_serializing_if = "std::ops::Not::not")] pub mirrored: bool,
```
- **Meaning:** the picture is first flipped left to right (if `mirrored`), then turned **clockwise**, then fitted into `rect`. `rect` is the **final** place on the canvas, after turning. `fit` works on the turned picture's shape. These two fields cover all eight right-angle positions; a top-to-bottom flip is `mirrored` + `Rotate180`.
- **Schema version stays 1** (rule 6: new optional fields). Defaults are not written, so existing JSON text is unchanged. A later new word in `Rotation` raises the version. An unknown word is a `DocumentError::Json`. `View::new` keeps its signature.
## 3. The calculation (whole numbers only, `i128`; no `f32`/`f64`, no rounding on reading)
Let `t` = track matrix, `m` = movie matrix, all raw numbers widened to `i128`; `W`, `H` = raw 16.16 track width and height.
- **Step 1, refuse what is not a flat placement.** Check the track matrix, then the movie matrix: `u != 0 || v != 0` gives `Perspective { matrix }`; `w != 0x4000_0000` gives `ScaleTermNotOne { matrix }`. An all-zero matrix therefore gives `ScaleTermNotOne`; do not read it as "identity".
- **Step 2, track first, then movie** (row convention, so `M = t × m`). Results are in units of 2^-32:
```text
A = ta*ma + tb*mc    B = ta*mb + tb*md
C = tc*ma + td*mc    D = tc*mb + td*md
X = tx*ma + ty*mc + mx*65536    Y = tx*mb + ty*md + my*65536
```
- **Step 3, classify by exact zeros and signs.** No tolerance: a nearly right angle is not a right angle. In this order: (1) `W == 0 || H == 0`: `ZeroSize`. (2) `B == 0 && C == 0`: `ZeroSize` if `A == 0 || D == 0`, else upright. (3) `A == 0 && D == 0`: `ZeroSize` if `B == 0 || C == 0`, else quarter turn. (4) Anything else: `NotRightAngle` (shear or a free angle).

| Upright: sign A, sign D | Result | Quarter turn: sign B, sign C | Result |
|---|---|---|---|
| + + | `Rotate0` | + − | `Rotate90` |
| − − | `Rotate180` | − + | `Rotate270` |
| − + | `Rotate0`, mirrored | − − | `Rotate90`, mirrored |
| + − | `Rotate180`, mirrored | + + | `Rotate270`, mirrored |

- **Step 4, the rectangle**, in units of 2^-48. One product in each sum is always 0: `dx = A*W + C*H`, `dy = B*W + D*H`; `left = X*65536 + min(dx, 0)`, `top = Y*65536 + min(dy, 0)`, `width = |dx|`, `height = |dy|`.
- **Step 5, limits, in this order.** If any of the four is not a multiple of 65,536: `NotExact` (`Rational` allows a bottom number of at most 2^32; **never round**). If any is beyond ±1,000,000 × 2^48: `OutOfRange` (the model's own limit). Otherwise each number is `Rational::new(n / 65536, 1 << 32)`.
- **Overflow:** `|A..D| <= 2^63`, `|dx|, |dy| < 2^95`, `|X*65536| < 2^80`, so `i128` cannot overflow. After step 5 every top number is below 2^52. With an identity movie matrix `NotExact` cannot happen.
## 4. From a file to a document
`translate_layout(asset, layout)` returns one self-contained document for one file:
1. **Refuse** if a video track has number 0 (`InvalidTrackId`) or two **video** tracks share a number (`DuplicateVideoTrackId`). A repeat among other tracks does not matter here.
2. **Tracks:** all video tracks, in file order, id `track-<track_id>`, with `native_id` `Mp4` and the raw `mp4_header` copied unchanged. Ids are unique in this document only.
3. **Placements:** `place_track` for **every** track, shown or not; each result goes in `tracks` in the same order.
4. **Shown** means `is_enabled() && is_in_movie()`. No other flag is looked at. Flag `0x8` is never interpreted.
5. **Alternates groups:** video tracks with the same nonzero `alternate_group` (negative numbers count), two or more members. Id `alt-<number>` (`alt-3`, `alt--1`), `Provenance::Native`, groups in rising number order, members in rising `track_id` order. `default` = the only shown member, if exactly one is shown; otherwise none. Number 0, or a number held by only one video track, makes no group (sound tracks may share it; the raw number stays in the header).
6. **What becomes a view.** An ungrouped shown track is one view of itself. For a group with at least one shown member, "members agree" means **every** member translated, with equal rectangle, rotation, mirroring and `layer`. Agree: one view, `ViewSource::AlternateGroup`. Differ, one shown: one view of that **track**, plus the warning `GroupPlacementsDiffer`. Differ, several shown: no composition (`GroupPlacementsDiffer`), because nothing says which is meant.
7. **Order, back to front:** `layer` **falling** (highest first), then `track_id` rising; a group counts as its lowest `track_id`. Each layer number held by two or more **views** gives one `LayerTie`, views listed back to front, `overlapping` true if any two of them share an area above 0 (touching edges do not count). The order chosen for a tie is a convention, not a fact.
8. **Canvas:** MP4/MOV states none. It is the smallest rectangle holding all views (their bounding box, after the movie matrix). Subtract its left and top from every view, so the canvas starts at 0,0, and give the amount subtracted in `origin`. Do this in the 2^-48 whole numbers, before making `Rational`s.
9. **All or nothing.** A part of a layout is never presented as the whole. In this order: `NoShownTrack`; `TrackNotTranslated` (every shown track that failed, in file order); `GroupPlacementsDiffer` (lowest number first); `TooManyViews` (over `MAX_VIEWS_PER_COMPOSITION`); `CanvasTooLarge` (a side over `MAX_CANVAS_SIDE`). Tracks, groups and each track's placement are still returned.
10. **Composition:** id `file-layout`, `Provenance::Translated`, every view `Fit::Stretch` (the header size already is the display size), and set as `default_composition`. One shown track gives one view filling the canvas, whatever its rotation.
11. Run `validate()` on the result; errors (not expected) give `InvalidResult`.
## 5. From the document to header values
`plan_headers(doc, composition)` gives the values to put in each track header with an **identity movie matrix**. It writes nothing and leaves flags and `alternate_group` alone (sound tracks this reader does not see may use the same numbers; that is slice 9). Refuse an invalid document, an unknown composition, or one that is not `is_actionable()`.
- **Layer:** view `i` of `n` gets `n - 1 - i`, so the front view is 0. No ties. **A group view** gives every member the same place and layer, each with its own size.
- **Size:** the track's stored `width`/`height` if it has a header and both are above 0. Otherwise the turned-back view size (`Rotate90`/`270` swap the sides), `round(side * 65536)`, with scale numbers of exactly ±`0x00010000`.
- **Matrix:** `u = v = 0`, `w = 0x4000_0000`. With `tw, th` the view's sides turned back, `sw = round(tw * 2^32 / W)` and `sh = round(th * 2^32 / H)`. Upright: `a = ±sw`, `d = ±sh`. Quarter turn: `b = ±sw`, `c = ±sh`. Signs from the table in section 3; the other two are 0.
- **Shift**, using the scale already rounded, so the left and top edges stay as close as possible: `x = round((left * 2^32 + max(0, -(a*W + c*H))) / 65536)`; `y` likewise with `top` and `b*W + d*H`.
- **Rounding** is to the nearest whole number, halves towards plus infinity: `(2n + d).div_euclid(2d)` with `d > 0`, all in `i128`, with `Rational` parts multiplied out first (tops stay below 2^97).
- **`DoesNotFit`** if a scale is 0 or above `i32::MAX`, a shift is outside `i32`, a size is 0 or above `u32::MAX`, or `place_track` refuses the header produced. The whole plan fails.
- **Exact, or the difference is reported.** Do not reason about exactness: run `place_track` on each header produced and compare. `Placement { track, wanted, stored }`: the rectangle read back differs from the view's. `Fit { view, track, fit }`: `fit` is not `Stretch`, and the track has no stored size or its turned shape differs from the rectangle's (compare by cross-multiplication). MP4 can only stretch. `Canvas { wanted, stored }`: the bounding box read back is not exactly `0, 0, canvas width, canvas height`. MP4 has nowhere to keep empty space around the views, or a view hanging over the edge.
- An empty `differences` list promises that reading the plan back gives the same canvas, order, rectangles, rotation and mirroring. It does **not** promise the same raw numbers when the original had a movie matrix or a nonzero `origin`; with neither, the matrix comes back bit for bit.
## 6. Public names
```rust
pub enum MatrixKind { Track, Movie }   pub struct Placement { pub rect: Rect, pub rotation: Rotation, pub mirrored: bool } // + new()
pub enum NotTranslated { Perspective { matrix: MatrixKind }, ScaleTermNotOne { matrix: MatrixKind }, ZeroSize, NotRightAngle, NotExact, OutOfRange }
pub fn place_track(header: &Mp4TrackHeader, movie_matrix: &[i32; 9]) -> Result<Placement, NotTranslated>;
pub struct TrackPlacement { pub track: TrackId, pub shown: bool, pub placement: Result<Placement, NotTranslated> } // before the origin is subtracted
pub enum NoComposition { NoShownTrack, TrackNotTranslated { tracks: Vec<TrackId> }, GroupPlacementsDiffer { group: GroupId }, TooManyViews { found: usize }, CanvasTooLarge }
pub enum TranslateWarning { GroupPlacementsDiffer { group: GroupId }, LayerTie { layer: i16, views: Vec<ViewSource>, overlapping: bool } }    // groups first, then ties back to front
pub struct Mp4Translation { pub presentation: VideoPresentation, pub tracks: Vec<TrackPlacement>,
    pub origin: Option<(Rational, Rational)>, pub no_composition: Option<NoComposition>, // exactly one is Some
    pub warnings: Vec<TranslateWarning> }
pub enum TranslateError { InvalidTrackId, DuplicateVideoTrackId { track_id: u32 }, InvalidResult(Vec<ModelError>) }
pub fn translate_layout(asset: AssetId, layout: &Mp4Layout) -> Result<Mp4Translation, TranslateError>;
pub struct PlannedHeader { pub track: TrackId, pub matrix: [i32; 9], pub width: u32, pub height: u32, pub layer: i16 }
pub enum Difference { Placement { track: TrackId, wanted: Rect, stored: Rect }, Fit { view: usize, track: TrackId, fit: Fit }, Canvas { wanted: Canvas, stored: Rect } }
pub struct HeaderPlan { pub headers: Vec<PlannedHeader>, pub differences: Vec<Difference> }  // view, then member order; Canvas last
pub enum PlanError { InvalidDocument(Vec<ModelError>), UnknownComposition(CompositionId), NotActionable(CompositionId), DoesNotFit { view: usize, track: TrackId } }
pub fn plan_headers(doc: &VideoPresentation, composition: &CompositionId) -> Result<HeaderPlan, PlanError>;
```
All are `#[non_exhaustive]`, documented, `Debug + Clone + PartialEq`. The enums except `MatrixKind` have `code() -> &'static str`, the variant name in `snake_case` (`scale_term_not_one`, `layer_tie`); all but `Difference` and `TranslateWarning` also derive `thiserror::Error`. For a wrapped result, `track_not_translated` is the code and each track's own reason is in `tracks`. No new limits: the reader's 256 tracks and the model's limits apply.
## 7. Worked examples: one track
Computed with an exact-fraction reference that also maps the four corners; 200,000 random right-angle matrices came back bit for bit. Numbers are the nine raw values in hex, stored order; `W0` = `40000000`. Size is `07800000 × 04380000` (1920 × 1080), and the movie matrix identity, unless stated.

| # | Case | Track matrix | Result: rectangle `x, y, w, h`; rotation |
|---|---|---|---|
| 1 | Identity | `00010000 0 0 0 00010000 0 0 0 W0` | `0, 0, 1920, 1080`; `Rotate0` |
| 2 | Half size, bottom right | `00008000 0 0 0 00008000 0 03C00000 021C0000 W0` | `960, 540, 960, 540`; `Rotate0` |
| 3 | Quarter size | `00004000 0 0 0 00004000 0 05780000 030C0000 W0` | `1400, 780, 480, 270`; `Rotate0` |
| 4 | Phone, 90° | `0 00010000 0 FFFF0000 0 0 04380000 0 W0` | `0, 0, 1080, 1920`; `Rotate90` |
| 5 | Phone, no shift stored | `0 00010000 0 FFFF0000 0 0 0 0 W0` | `-1080, 0, 1080, 1920`; `Rotate90` |
| 6 | 270° | `0 FFFF0000 0 00010000 0 0 0 07800000 W0` | `0, 0, 1080, 1920`; `Rotate270` |
| 7 | 180° | `FFFF0000 0 0 0 FFFF0000 0 07800000 04380000 W0` | `0, 0, 1920, 1080`; `Rotate180` |
| 8 | Flipped left to right | `FFFF0000 0 0 0 00010000 0 07800000 0 W0` | `0, 0, 1920, 1080`; `Rotate0`, mirrored |
| 9 | Flipped top to bottom | `00010000 0 0 0 FFFF0000 0 0 04380000 W0` | `0, 0, 1920, 1080`; `Rotate180`, mirrored |
| 10 | Sides swapped | `0 00010000 0 00010000 0 0 0 0 W0` | `0, 0, 1080, 1920`; `Rotate270`, mirrored |
| 11 | Swapped, other corner | `0 FFFF0000 0 FFFF0000 0 0 04380000 07800000 W0` | `0, 0, 1080, 1920`; `Rotate90`, mirrored |
| 12 | Shear | `00010000 0 0 00004000 00010000 0 0 0 W0` | `NotRightAngle` |
| 13 | 45° | `0000B505 0000B505 0 FFFF4AFB 0000B505 0 0 0 W0` | `NotRightAngle` |
| 14 | `u` = 1 | `00010000 0 00000001 0 00010000 0 0 0 W0` | `Perspective { Track }` |
| 15 | `w` = `00010000` | `00010000 0 0 0 00010000 0 0 0 00010000` | `ScaleTermNotOne { Track }` |
| 16 | #2, movie half size and shift 100, 50: `00008000 0 0 0 00008000 0 00640000 00320000 W0` | as #2 | `580, 320, 480, 270`; `Rotate0` |
| 17 | #4, movie half size and shift 10, 20: `00008000 0 0 0 00008000 0 000A0000 00140000 W0` | as #4 | `10, 20, 540, 960`; `Rotate90` |
| 18 | Order matters: movie matrix = #4 | `00010000 0 0 0 00010000 0 00640000 0 W0` (shift 100) | `0, 100, 1080, 1920`; `Rotate90` (the wrong order gives `100, 0`) |
| 19 | Too fine: `a` = `00000001` in track **and** movie (`d` = `00010000`), width `00000001` | `00000001 0 0 0 00010000 0 0 0 W0` | `NotExact` |
| 20 | `a` = `7FFF0000` | `7FFF0000 0 0 0 00010000 0 0 0 W0` | `OutOfRange` (62,912,640 wide) |
## 8. Worked examples: whole files and the way back
Flags are `000007` (shown) and `alternate_group` 0 unless stated. Views in I to L use `Stretch`.
- **A. Inset.** Track 1 = #1, layer 0; track 2 = #2, layer −1. Canvas 1920 × 1080; views `track-1`, `track-2`; origin 0, 0; no warnings.
- **B. Side by side.** Both `03C00000 × 04380000`, layer 0; track 2 has `x` = `03C00000`. Canvas 1920 × 1080; rectangles `0, 0, 960, 1080` and `960, 0, 960, 1080`; one `LayerTie { 0, [track-1, track-2], overlapping: false }`.
- **C. 2 × 2 grid.** Four tracks, `a` = `d` = `00008000`, `(x, y)` = `(0,0)`, `(03C00000,0)`, `(0,021C0000)`, `(03C00000,021C0000)`, layer 0. Canvas 1920 × 1080; four 960 × 540 views; one tie of four, not overlapping.
- **D. Phone video.** One track, #4: canvas 1080 × 1920, **one** view `0, 0, 1080, 1920`, `Rotate90`. With #5 the composition is identical and `origin` is `(-1080, 0)`.
- **E. Movie matrix.** Example A with the movie matrix of #16. In movie space the tracks are `100, 50, 960, 540` and `580, 320, 480, 270`. Canvas 960 × 540; views `0, 0, 960, 540` and `480, 270, 480, 270`; origin `(100, 50)`.
- **F. Tie that matters.** Example A with both layers 0: same views and order, and `LayerTie { 0, [track-1, track-2], overlapping: true }`.
- **G. Three angles.** Tracks 1 to 3, all #1, `alternate_group` 1, flags `000007`, `000006`, `000006`. Group `alt-1`, `Native`, default `track-1`; **one** view of the group; no tie. If all three are `000007`: the same, with no default. If track 3 is #2 instead: one view of `track-1`, warning `GroupPlacementsDiffer`; and if all three are also `000007`: no composition.
- **H. One bad track.** Example A with track 2 = #12: `composition` absent, `TrackNotTranslated { [track-2] }`; track 1's placement is still given.
- **I. Way back.** D returns #4's matrix exactly, even when read from #5 (`origin` is not written back). E returns track 1 `00008000 0 0 0 00008000 0 0 0 W0` layer 1 and track 2 `00004000 0 0 0 00004000 0 01E00000 010E0000 W0` layer 0. Neither has differences.
- **J. Way back, thirds.** Canvas 640 × 360, view `0, 0, 640, 360`, stored size 1920 × 1080: `a` = `d` = `00005555`; read back `327675/512` × `2949075/8192`; a `Placement` and a `Canvas` difference. With no stored header: size `02800000 × 01680000`, identity matrix, exact.
- **K. Way back, mirrored third.** View `1280, 0, 640, 360`, mirrored, stored size 1920 × 1080: `FFFFAAAB 0 0 0 00005555 0 077FFD80 0 W0`; left edge still exactly 1280.
- **L. Way back, empty edges.** Canvas 1920 × 1080, one view `240, 0, 1440, 1080`: exact place, but `Canvas { stored: 240, 0, 1440, 1080 }`.
## 9. Tests
`Mp4Layout` cannot be built outside the crate, so whole-file tests are unit tests in `mp4_translate.rs`; `place_track` and `plan_headers` tests go in `tests/mp4_translate.rs`. At least 80% of changed lines covered.
1. Every row of section 7, and every example A to L, with exact expected values. Bit-for-bit return of the matrix for rows 1 to 4 and 6 to 11, through `plan_headers` on a hand-made document holding that rectangle and turn. Row 5 can only come back as row 4's matrix (example I).
2. Extremes: matrices of all `i32::MIN` or `i32::MAX` (with valid `u v w`) and sizes `u32::MAX`, in every sign combination, for both matrices: a typed result, never a panic. Run in debug, so overflow would panic. Zero width, zero height, `a = 0`, an all-zero matrix; each `NotTranslated` reason for the track and, where it applies, the movie.
3. Flags: `0x1` only, `0x2` only, 0, and `0xB` against `0x3` (same result). None shown gives `NoShownTrack`; no video tracks at all gives the same, without error.
4. Order: layers `i16::MIN` and `i16::MAX`; the same tracks in a different file order give the same views. Groups: negative number; one lone member; members that differ only in `layer`, only in rotation, or because one did not translate.
5. Limits: 64 and 65 views; canvas side 65,536 and just over; track number 0; a duplicate video number refused, and a duplicate between video and sound accepted.
6. Way back: each `Difference` and each `PlanError`, with a near miss; `Contain` with the same shape gives no `Fit` difference, also after a quarter turn; a group view gives every member the same layer.
7. Model JSON: defaults not written (the existing fixed-text test must pass **unchanged**); `rotate90` and `mirrored` there and back; `"rotate45"` refused; version still 1.
8. Every code is distinct within its enum and matches a fixed list. One test from real bytes: `read_layout` then `translate_layout` for example D, reusing the helpers in `tests/isobmff.rs`.
## 10. Same change: documents, counts, decision
1. `lib.rs` header: remove "no rotation" and "Nothing here creates a composition from a file"; say what `mp4_translate` does and that it never claims picture-in-picture. Update the feature text in `crates/meedya-core/src/lib.rs` and `Cargo.toml` (`composition-isobmff`; no new feature).
2. `docs/API.md` (`meedya-composition` section, "no rotation" wording, table row, "Last refreshed"), `.claude/CONTEXT.md`, `.claude/HISTORY.md` (append), `.claude/HANDOFF.md`.
3. **Counts:** before this slice macOS is 1399 / 1623 and the documents state Linux, 1391 / 1615. Measure on macOS, **subtract 8** (tests that exist only on macOS), and write the Linux totals in `README.md`, `docs/API.md`, `.claude/CONTEXT.md` and `.claude/CLAUDE.md`, beside the macOS figures; update the per-crate line (macOS, now 67 for this crate). Only the model tests raise the default total; `isobmff` tests raise `--all-features` only. Then run `scripts/check-doc-test-counts.sh <Linux default> <Linux all>`.
4. **Decision 053**, "applied from the plan, not an owner answer", plus its index line: rotation and mirroring on `View` with version 1 kept; canvas is the bounding box; all or nothing; exact or refused on reading, nearest and reported on the way back; nothing named picture-in-picture.
5. Gate: `cargo fmt --all -- --check`; `cargo clippy --workspace --all-targets --all-features -- -D warnings`; `cargo test --workspace --all-features --locked`; the same tests without `--all-features`.
- **Known limit, to put in the docs and an issue:** some files may set only flag `0x1`. From memory, ISO 14496-12 says that if no track sets "in movie" or "in preview", all count as both. That could not be checked, and the reader does not return sound tracks' flags, so such a file gives `NoShownTrack`, never a guess.

**Closing line (2026-12-29):** shipped on `work/issue-161-multiview` (issue #165, decision D-053); every worked example in sections 7 and 8 is a test, and none disagreed with the code.
