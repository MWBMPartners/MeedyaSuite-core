# Build specification: exact timing in the layout model (issue #161 slice 4, #166)

- **Status:** specification, 29 December 2026, against `5fa8d66`. Not yet reviewed; provisional until Specs #17 is reviewed. No Rust written. When the work lands, add one closing line. Builder: Sonnet, medium effort. Reviewer: Opus.
- **Scope:** calculation only, from file index values already read. **Not in scope:** decoding; packet or sample times (`stts`, `ctts`, frame numbers, keyframes); sound tracks; writing edit lists; changing speed; joining the clocks of two files. **Never** work out or "correct" sync from a frame rate, a name or a likeness in length.
- **Checked at source** (Apple QuickTime File Format, read 29 December 2026): an edit's duration is in **movie** time units and its media time in **media** time units; media time −1 is an empty edit, used to delay a track's start; the last edit should never be empty; the rate "cannot be 0 or negative"; with no edit list the entire media is used, starting immediately. **From memory, NOT CONFIRMED** (ISO 14496-12 is paid): rate 0 is a "dwell" (one picture held); `mvex` inside `moov` marks a fragmented file; there, a last edit of length 0 means "the rest"; a duration of all ones means "not known". No player was tested.
## 1. Three clocks
- **Source time:** seconds in one track's own media (raw number / `mdhd` timescale). **Composition time:** seconds on the clock shared by everything shown together; for one MP4/MOV file it is the movie clock (raw number / `mvhd` timescale). **Output time:** the clock of a file yet to be made; not modelled here (slice 7).
- All times are `Rational` seconds, positive or negative. All ranges are **half open**: `[start, end)` holds its start, not its end.
## 2. Files
- `crates/meedya-composition/src/time.rs` (always compiled): `TimeRange`, `TimeSegment`, `TimeMap`, `TimeError`, `union_extent`, `common_extent`, `visible_ranges`. Re-export from `lib.rs`. `src/mp4_timing.rs` (`#[cfg(feature = "isobmff")] pub mod mp4_timing;`): section 5. No new feature or dependency.
- `src/model.rs` and `src/validate.rs`: section 3. `src/rational.rs`: only make `gcd` `pub(crate)`. `src/isobmff.rs`, new facts only: `VideoTrackFacts.mdhd_version: Option<u8>` and `media_duration: Option<u64>` (raw, as stored; `None` if there is no `mdhd` **or the box ends before the field**, so no file accepted today is refused); `Mp4Layout.fragmented: bool` (an `mvex` box sits directly in `moov`; do not enter it). Update the two test builders in `mp4_translate.rs` (`tk_sized`, `lay_m`). `translate_layout` and `plan_headers` do not change; add one sentence to `plan_headers`' documentation: it plans position only, never `shown` or `time_map`.
## 3. Model additions
```rust
pub struct TimeRange   { pub start: Rational, #[serde(skip if None)] pub end: Option<Rational> }                 // None = the end is not known
pub struct TimeSegment { pub start: Rational, #[serde(skip if None)] pub end: Option<Rational>, pub source_start: Rational }
pub struct TimeMap     { pub provenance: Provenance, pub segments: Vec<TimeSegment> /* + flattened extra, unknown_fields() */ }
// VideoTrack, after `raw`:     #[serde(default, skip_serializing_if = "Option::is_none")] pub time_map: Option<TimeMap>,
// View, after `mirrored`:      #[serde(default, skip_serializing_if = "Option::is_none")] pub shown: Option<Vec<TimeRange>>,
```
- **Meaning of a segment:** from composition time `start` to `end`, the track plays its media from `source_start`, at normal speed. The source end is **not stored** (it is `source_start + end - start`), so the two can never disagree.
- **Gaps are not stored.** A gap is any time no segment covers; there is one way to say it.
- **No `rate` field.** Speed is always exactly 1. A later slice that adds a speed changes what a segment means, so it must raise the schema version; an older reader that ignored it would play at the wrong speed. Say this in the documentation.
- **No `time_map`** means "timing not stated", **not** "starts at 0". No `shown` means "whenever its source has a picture". An empty `shown` list is an error, so clearing it cannot turn into "always".
- `shown` is the author's schedule; `time_map` is what the media covers. A view is visible where **both** say so. A picture-in-picture that comes and goes uses `shown`; do not copy a file's own gaps into it.
- **Schema version stays 1** (rule 6, as for `rotation` in slice 3): both fields are optional and left out when absent, so all slice 1 to 3 JSON is unchanged, byte for byte. `TimeMap` keeps unknown fields (the levels that do become seven); `TimeRange` and `TimeSegment` do not, like `Rect`. An open `end` is left out of the JSON. Constructors: `TimeRange::new(start, end)`, `TimeSegment::new(start, end, source_start)`, `TimeMap::new(provenance, segments)`. `VideoTrack::new` and `View::new` keep their signatures.

**Checking** (`validate`; document order; the time map after the MP4 flags check, `shown` after the rectangle):

| Kind | Name | When |
|---|---|---|
| Error | `EmptyTimeMap { track }` | no segments |
| Error | `InvalidTimeSegment { track, segment }` | a number beyond ±`MAX_TIME_SECONDS`; `end <= start`; starts before the previous segment's end; or the previous one is open. Once per segment. Touching is fine |
| Error | `EmptyShown { composition, view }` | `Some` of an empty list |
| Error | `InvalidShownRange { composition, view, range }` | the same four faults |
| Error | `LimitExceeded` | "time segments on a track", "shown ranges on a view" |
| Warning | `TimingIncomplete { composition }` | of all the tracks its views can show (every member of a group), some have a time map and some do not |
| Warning | `SeparateTimelines { composition }` | those tracks' `Native` or `Translated` time maps come from two or more assets: nothing proves the files share a zero |

Limits (public constants): `MAX_TIME_SECONDS: i64 = 100_000_000` (over three years), `MAX_TIME_SEGMENTS_PER_TRACK = 4096` (equal to `isobmff::MAX_EDIT_ENTRIES`), `MAX_SHOWN_RANGES_PER_VIEW = 1024`. The two warnings come after the composition's views, in the order above.
## 4. Calculations on a time map (`time.rs`)
```rust
pub enum TimeError { OutOfRange, NotExact }                                    // thiserror, code()
// TimeRange::contains(&self, t: Rational) -> bool: an open end holds everything from start on.  View::is_shown_at(&self, t: Rational) -> bool: `shown` only; true when absent
impl TimeMap {
    pub fn source_at(&self, t: Rational) -> Result<Option<Rational>, TimeError>;   // None = a gap, before, or after
    pub fn composition_at(&self, s: Rational) -> Result<Vec<Rational>, TimeError>; // rising; empty = never shown; several = media used again
    pub fn extent(&self) -> Option<TimeRange>;                                     // first start to last end; None if no segments
    pub fn start_offset(&self) -> Result<Option<Rational>, TimeError>;             // first start - its source_start
    pub fn covered(&self) -> Vec<TimeRange>;                                       // touching segments joined
    pub fn gaps(&self, within: TimeRange) -> Vec<TimeRange>;                       // the parts of `within` not covered
}
pub fn union_extent(extents: &[TimeRange]) -> Option<TimeRange>;  pub fn common_extent(extents: &[TimeRange]) -> Option<TimeRange>; // None if empty, or nothing shared
pub fn visible_ranges(map: &TimeMap, shown: Option<&[TimeRange]>) -> Vec<TimeRange>; // both, touching ranges joined
```
- `source_at`: in the segment with `start <= t < end`, the answer is `t + source_start - start`. `composition_at`: for each segment with `source_start <= s`, let `c = start + s - source_start`; keep it if the segment is open or `c < end`.
- **Exact or refused.** First refuse (`OutOfRange`) an argument beyond ±`MAX_TIME_SECONDS`. Then sum three fractions over the product of their bottom numbers in `i128`. **Decide whether the time is inside the segment first**, on the unreduced value; only then reduce with `gcd` and give `NotExact` if the bottom number is above 2^32. Never round, never return a near value. One `NotExact` answer fails the whole `composition_at` call. **Comparing `n/d < end`** (`d` up to 2^96): compare whole parts (`div_euclid`); if equal, compare `rem_euclid` parts cross-multiplied in **`u128`**: both products are below 2^128. A plain `i128` cross-multiplication overflows.
- **Overflow:** with every number within the limit, the sum needs at most 125 bits. A hand-built, unchecked map may hold anything, so use checked arithmetic throughout and return `OutOfRange` on overflow. Such a map may give a meaningless answer but never a panic.
- `extent`, `covered`, `gaps`, `union_extent`, `common_extent` and `visible_ranges` only compare stored numbers, so they cannot fail. `gaps` of an empty or backwards `within` is empty. `visible_ranges` walks both lists once, not one inside the other.
- **Open ends:** a union with any open end is open. A common extent ends at the earliest **known** end, and is open only if all are. Document it: while an input is open, the real common end may be earlier. A common extent may contain gaps; use `gaps`. `start_offset` may be negative: that means media before the start is skipped (pre-roll), not that anything plays before 0.
## 5. From an MP4/MOV edit list (`mp4_timing.rs`)
```rust
pub enum TimescaleKind { Movie, Media }
pub enum TimeNotTranslated { UnknownTrack { track_id: u32 }, DuplicateVideoTrackId { track_id: u32 }, NoMediaTimescale, ZeroTimescale { which: TimescaleKind },
    EmptyEditList, OnlyEmptyEdits, NegativeMediaTime { entry: usize }, Dwell { entry: usize }, RateNotOne { entry: usize },
    ZeroLengthEdit { entry: usize }, OutOfRange { entry: Option<usize> } }
pub enum TimingWarning { EditPastMediaEnd { entry: usize }, TrailingEmptyEdit }
pub struct Mp4Timing { pub time_map: TimeMap, pub warnings: Vec<TimingWarning> }
pub fn track_time_map(layout: &Mp4Layout, track_id: u32) -> Result<Mp4Timing, TimeNotTranslated>;
pub struct TrackTiming { pub track: TrackId, pub timing: Result<Mp4Timing, TimeNotTranslated> }  pub struct TimedTranslation { pub translation: Mp4Translation, pub timings: Vec<TrackTiming> }   // timings: every video track, file order
pub fn translate_layout_with_timing(asset: AssetId, layout: &Mp4Layout) -> Result<TimedTranslation, TranslateError>;
```
Let `M` = `mvhd` timescale, `S` = `mdhd` timescale, `D` = media duration. `D` is **not known** if it is `None`, 0, all ones for its version (`FFFFFFFF`, or sixteen `F`s for version 1), or the file is fragmented.
1. Find the video track: none gives `UnknownTrack`, two give `DuplicateVideoTrackId`. `S` missing: `NoMediaTimescale`; `S == 0`: `ZeroTimescale { Media }`.
2. **No edit list:** one segment, `start` 0, `source_start` 0, `end` = `D/S`, or open if `D` is not known. `D > MAX_TIME_SECONDS * S`: `OutOfRange { None }`. `M` is not used, so `M == 0` does not matter here.
3. **An edit list with no entries:** `EmptyEditList` (it could mean "all" or "nothing"). Then `M == 0`: `ZeroTimescale { Movie }`.
4. Walk the entries in order, with `pos = 0` movie ticks (`i128`). `d` = `segment_duration`, `m` = `media_time`. The **first** fault found is returned. For each entry, in this order:
   - `m < -1`: `NegativeMediaTime`. Only −1 has a meaning.
   - `m == -1`, an empty edit: `pos += d`; `OutOfRange` if `pos > MAX_TIME_SECONDS * M`; if it is the last entry and `d > 0`, warn `TrailingEmptyEdit`. No segment; its rate is not looked at; `d == 0` adds nothing. Next entry.
   - Rate, both halves as stored: `0, 0` is `Dwell`; anything but `1, 0` is `RateNotOne`.
   - `d == 0`: an **open** segment if it is the last entry of a fragmented file; otherwise `ZeroLengthEdit`.
   - `OutOfRange` if `pos + d > MAX_TIME_SECONDS * M` or `m > MAX_TIME_SECONDS * S` (test **before** any multiplication by `d` or `m`).
   - If `D` is known and `m*M + d*S > D*M`: warn `EditPastMediaEnd`. The map keeps the length the file states; it is common for this to be one movie tick too long.
   - Add the segment `start = pos/M`, `end = (pos+d)/M`, `source_start = m/S`; `pos += d`.
5. No segment made: `OnlyEmptyEdits`.
- **Always exact:** `start` and `source_start` are kept separately, each over one 32-bit timescale, so translation never needs `NotExact`. Every top number is at most 10^8 × (2^32 − 1), below 2^59; every product in step 4 is below 2^93.
- **Provenance** is always `Translated`: the seconds are worked out, not stored. The raw entries stay in `Mp4Layout`.
- `translate_layout_with_timing` calls `translate_layout`, fills each track's `time_map` where timing succeeded, then runs `validate()` again (errors, not expected: `InvalidResult`). It never sets `shown`. **A timing failure does not remove the composition:** the position is still true, the reason is in `timings`, and `TimingIncomplete` warns when only some tracks have timing.
- Not compared, and to be said in the docs: the `mvhd` and `tkhd` durations (the reader does not return them). All types: `#[non_exhaustive]`, documented, `Debug + Clone + PartialEq`. Error and warning enums have `code()`, the variant name in `snake_case` (`rate_not_one`); the error enums derive `thiserror::Error`.
## 6. Worked examples: one track
Recomputed on 29 December 2026 with an exact-fraction script that follows sections 4 and 5; 296,306 random mappings through the `i128`/`u128` route matched plain exact fractions. An entry is `(segment_duration, media_time, rate)`; rate `1` means `00010000`. A segment is written `[start, end) from source_start`. Version 0, not fragmented, unless stated.

| # | Case | `M` / `S` / `D` | Entries | Result |
|---|---|---|---|---|
| 1 | No edit list (240 frames of 1001/24000 s) | 1000 / 24000 / 240240 | none | `[0, 1001/100) from 0` |
| 2 | No edit list, length not known | 1000 / 24000 / 0 | none | `[0, open) from 0` |
| 3 | Starts half a second late | 600 / 90000 / 900000 | `(300, -1, 1) (6000, 0, 1)` | `[1/2, 21/2) from 0`; offset `1/2`; gap in its first 21/2 s: `[0, 1/2)` |
| 4 | Pre-roll of two 29.97 frames skipped | 1000 / 90000 / 906906 | `(10010, 6006, 1)` | `[0, 1001/100) from 1001/15000`; offset `-1001/15000` |
| 5 | Gap in the middle | 1000 / 25000 / 125000 | `(2000, 0, 1) (1000, -1, 1) (3000, 50000, 1)` | `[0, 2) from 0`, `[3, 6) from 2`; gap `[2, 3)` |
| 6 | Apple's own repeat example | 600 / 100 / 1000 | `(1200, 0, 1) (6000, 0, 1)` | `[0, 2) from 0`, `[2, 12) from 0`; covered `[0, 12)` |
| 7 | Double speed first | as 6 | `(600, 0, 00020000) (6000, 0, 1)` | `RateNotOne { 0 }` |
| 8 | Half speed (halves 0 and −32768) | 600 / 90000 / 900000 | `(6000, 0, 00008000)` | `RateNotOne { 0 }` |
| 9 | Dwell | as 8 | `(300, -1, 1) (600, 0, 00000000) (6000, 0, 1)` | `Dwell { 1 }` |
| 10 | Negative media time, not −1 | as 8 | `(6000, -2, 1)` | `NegativeMediaTime { 0 }` |
| 11 | 64-bit values (version 1) | 90000 / 90000 / 13500000000 | `(4500000000, 8589934592, 1)` | `[0, 50000) from 536870912/5625` |
| 12 | Version 1, media time `00000000FFFFFFFF`: a real number, **not** −1 | 1000 / 90000 / 900000 | `(1000, 4294967295, 1)` | `[0, 1) from 286331153/6000`; warning `EditPastMediaEnd { 0 }` |
| 13 | Too long (version 1) | as 12 | `(18446744073709551615, 0, 1)` | `OutOfRange { Some(0) }` |
| 14 | At the limit, and one over (version 1) | 1 / 1 / 100000000 | `(100000000, 0, 1)`; `(100000001, 0, 1)` | `[0, 100000000) from 0`; `OutOfRange { Some(0) }` |
| 15 | Empty edit last | 600 / 90000 / 900000 | `(6000, 0, 1) (600, -1, 1)` | `[0, 10) from 0`; warning `TrailingEmptyEdit` |
| 16 | Length 0, fragmented; the same, not fragmented | 1000 / 12800 / 0 | `(0, 1024, 1)` | `[0, open) from 2/25`; `ZeroLengthEdit { 0 }` |
| 17 | Exactly the media's length; one tick over | 1000 / 90000 / 900900 | `(10010, 0, 1)`; `(10011, 0, 1)` | `[0, 1001/100)`, no warning; `[0, 10011/1000)`, `EditPastMediaEnd { 0 }` |
| 18 | Only an empty edit; no entries | 600 / 90000 / 900000 | `(6000, -1, 1)`; count 0 | `OnlyEmptyEdits`; `EmptyEditList` |
| 19 | Huge timescales | 4294967291 / 4294967279 / 0 | `(1, -1, 1) (10, 1, 1)` | `[1/4294967291, 11/4294967291) from 1/4294967279`; offset is `NotExact` |
## 7. Worked examples: mapping, several tracks, views
- **A. Both ways, #5.** Source at `0`, `3/2`, `2`, `5/2`, `3`, `9/2`, `6`, `-1` = `0`, `3/2`, none, none, `2`, `7/2`, none, none. Composition for source `1`, `2`, `4`, `5` = `[1]`, `[3]`, `[5]`, `[]`. Gaps in `[-1, 8)`: `[-1, 0)`, `[2, 3)`, `[6, 8)`; in `[0, open)`: `[2, 3)`, `[6, open)`.
- **B. Media used twice, #6.** Composition for source `0`, `1`, `2`, `5`, `10` = `[0, 2]`, `[1, 3]`, `[4]`, `[7]`, `[]`. Source at `2` = `0`.
- **C. Pre-roll, #4.** Source at `0` = `1001/15000`. Composition for source `0` = `[]` (never shown); for `1001/10000` = `[1001/30000]`.
- **D. Three tracks, three clocks** (`M` = 600; `D` = 10 s each). `P`: `S` 600, `(6000, 0, 1)`. `Q`: `S` 90000, `(150, -1, 1) (5850, 1500, 1)`. `R`: `S` 44100, `(300, -1, 1) (5400, 441, 1)`. Maps `[0, 10) from 0`, `[1/4, 10) from 1/60`, `[1/2, 19/2) from 1/100`; offsets `0`, `7/30`, `49/100`; no warnings. Union `[0, 10)`; common `[1/2, 19/2)`. Source at `1` = `1`, `23/30`, `51/100`; at `39/4` = `39/4`, `571/60`, none.
- **E. Negative start** (built by hand; MP4 cannot store one). `[-1/2, 19/2) from -1/30`: offset `-7/15`; source at `0` = `7/15`; composition for source `0` = `[-7/15]`; gaps in `[-1, 10)`: `[-1, -1/2)`, `[19/2, 10)`.
- **F. Different frame rates.** #1 beside a 25-frames-a-second track (`S` 25000, `D` 250000, no edit list: `[0, 10) from 0`). Frame 24 of the first (counting from 0) starts at `24 × 1001 / 24000 = 1001/1000`; source at that time is `1001/1000` on **both**, which is 25.025 frames into the second. Nothing rounds to a frame. Common extent `[0, 10)`.
- **G. Not exact, #19.** Source at `1/4294967291` = `1/4294967279`; at `2/4294967291` = `NotExact`. Composition for `1/4294967279` = `[1/4294967291]`; for `2/4294967279` = `NotExact`.
- **H. A view that comes and goes.** `shown` = `[1, 4)`, `[8, 12)` over #5: visible `[1, 2)`, `[3, 4)`. Over #6: `[1, 4)`, `[8, 12)`. No `shown` over #6: `[0, 12)`.
- **I. JSON.** #3 on a track adds exactly `"time_map":{"provenance":"translated","segments":[{"start":"1/2","end":"21/2","source_start":"0"}]}`; #2 has no `end`. H's view adds `"shown":[{"start":"1","end":"4"},{"start":"8","end":"12"}]`.
## 8. Tests
`Mp4Layout` cannot be built outside the crate: put translation tests in `mp4_timing.rs`, model and mapping tests in a new `tests/time.rs`, real-byte tests in `tests/isobmff.rs`. At least 80% of changed lines covered.
1. Every row of section 6 and every example A to I, with the exact values above.
2. Reader: `media_duration` and `mdhd_version` for versions 0 and 1, and an `mdhd` that ends after the timescale (accepted, `None`); `fragmented` with and without `mvex`, and an `mvex` at the top level (not counted); all existing reader tests pass unchanged. From real bytes: rows 3, 11 and 16.
3. Each `TimeNotTranslated` and `TimingWarning`, with a near miss. `M == 0` with and without an edit list; `S == 0`; no `mdhd`; all ones as `D` for both versions, and `FFFFFFFF` in version 1 (a real number). Fault order: an entry with both a bad rate and media time −2 gives `NegativeMediaTime`; an empty edit with rate 0 is accepted; an empty edit of length 0 adds nothing.
4. Extremes, in debug so that overflow panics: `u64::MAX`, `i64::MAX`, `i64::MIN`, timescales 1 and `u32::MAX`, 4,096 entries of `u64::MAX`: a typed result, never a panic. The same for every `TimeMap` function on a hand-built map holding `i64::MIN` and `i64::MAX`, unsorted, overlapping and empty.
5. Edges: `t` equal to a start and to an end; touching segments; an open last segment; arguments at and just beyond ±100,000,000; the `u128` comparison with bottom numbers just below 2^32 that share no factor, and `c` less than 2^-32 either side of `end`.
6. There and back: for each example map except #19, and a list of times inside it, every time in `composition_at(source_at(t))` maps back to the same source time and the list holds `t`. `union_extent` and `common_extent`: empty list, one item, no overlap, touching only (nothing in common), one open, all open.
7. Validation: every new error and warning with a near miss; 4,096 and 4,097 segments; 1,024 and 1,025 ranges; an `Archival` time map does not trigger `SeparateTimelines`; a document with no time maps triggers neither warning.
8. JSON: the existing fixed-text tests pass **unchanged**; an unknown field in `time_map` survives; version still 1.
9. `translate_layout_with_timing`: slice 3's example A with one good and one half-speed track keeps its composition, has one `time_map`, and validates with `TimingIncomplete`. `translate_layout` on the same input sets no `time_map`. Codes: distinct in each enum and matching a fixed list.
## 9. Same change: documents, counts, decision
1. `lib.rs` header (it says "no ... timing"; six levels become seven in `model.rs`), and the feature text in `crates/meedya-core/src/lib.rs` and `Cargo.toml`.
2. `docs/API.md` (the `meedya-composition` section, table row, "Last refreshed"), `README.md`, `.claude/CLAUDE.md`, `.claude/CONTEXT.md`, `.claude/HISTORY.md` (append), `.claude/HANDOFF.md`.
3. **Counts:** before this slice macOS is 1402 / 1656, the documents state Linux 1394 / 1648, and this crate has 100. Measure on macOS, **subtract 8** (tests that exist only on macOS) and write the Linux totals as "worked out" beside the macOS figures, in the four files that state them; update the per-crate line (macOS). `tests/time.rs` raises both totals; `mp4_timing` and reader tests raise `--all-features` only. Run `scripts/check-doc-test-counts.sh <Linux default> <Linux all>`, then `scripts/test-check-doc-test-counts.sh`.
4. **Decision 054**, "applied from the plan, not an owner answer", plus its index line and a note on #166: one shared clock and exact seconds; gaps and source ends worked out, not stored; no speed field; missing timing is "not stated", never 0; anything but speed 1 refused; version 1 kept. Open one issue each for changing speed (needs a schema version) and for lining up two files' clocks.
5. Gate: `cargo fmt --all -- --check`; `cargo clippy --workspace --all-targets --all-features -- -D warnings`; `cargo test --workspace --all-features --locked`; the same tests without `--all-features`.
- **Known limits, for the docs:** a speed other than 1, a dwell or an edit list with no entries leaves that track untimed, with the reason; the points marked "from memory" in the header need the ISO text to confirm.

**Closing line (2026-12-29):** shipped on `work/issue-161-multiview` (issue #166, decision D-054); every worked example in sections 6 and 7 is a test with its exact numbers, and none disagreed with the code. Deviation: an edit list with no entries gives `empty_edit_list` before the movie-timescale-0 check (section 5 steps 3 listed both).
