# Fix specification: slice 7 review, round 1 of 3 (issue #161 slice 7, #169)

- **Status:** specification, 29 December 2026, against `03eef11`. No Rust written; not yet reviewed. Builder: Sonnet, medium effort. Re-check of the fixes: Opus. When it lands, add one closing line here and one in `issue-161-slice7-spec.md` ("the spec").
- **Scope:** the six serious faults and the smaller ones below, nothing else. Where this file and the spec differ, this file wins. If an example disagrees with a rule, **stop and report it**.
- **Settled from principles, no owner decision needed:** never a false Major loss on an ordinary file; never a silent real loss; when something cannot be checked, say exactly that.
- **Measured for this plan** (FFmpeg 9.1, code at `03eef11`): an ordinary x264 file starts its edit at the first picture shown (1024 of 12800, or 2002 of 24000) and is blocked today; a real trim (`-ss 0.6 -c copy`) starts it later than the first picture; `-ss 0.4` on a keyframe hides nothing. **An ordinary FFmpeg MKV with one picture and one sound stores `FlagDefault` 0 on both**, and is blocked today with `default_flag_lost`. Read at source: Apple's "Composition offset atom" page (offsets may be positive or negative; `stts` plus `ctts` give the first and last times by scanning) and RFC 9559 5.1.4.1.5. ISO 14496-12: **NOT RUN** (paid). **Versions:** `PLAN_SCHEMA_VERSION`, `CAPABILITY_VERSION` and the model's version stay 1: version 1 has never been released. No capability cell changes.

## 1. New types and facts
```rust
// isobmff.rs, VideoTrackFacts (also in the test builders that write the struct out)
pub picture_times: Option<PictureTimes>,          // None: not known
pub struct PictureTimes { pub first: i64, pub last: i64 }  // media ticks: when the first and the last picture START, in showing order
// source_facts.rs
TrackFacts   += pub first_picture: Option<Rational>, pub last_picture: Option<Rational>   // seconds of media time, start of that picture
SourceFacts  += pub movie_timescale: Option<u32>, pub not_read: Vec<NotRead>
pub struct NotRead { pub track: Option<TrackId>, pub to: Option<TrackId>, pub what: NotReadKind, pub detail: String }   // new(..)
pub enum NotReadKind { Timing, TrailingGap, Reference, DeadReference, SharedNumber, Language, Title, StereoMark, Links, Notes }   // code(), snake_case
// output_plan.rs
ItemRef::NotRead(usize)            // straight after the Unreadable items; the index is that of facts.not_read
LossCode::TrimNotChecked           // "trim_not_checked", Minor, after TimeNotExact; ALL has 42
PlanWarning::SamplesNotBitForBit { tracks }  // after StreamExtrasNotChecked
PlanWarning::MadeAutomatic { tracks }        // after AutomaticChoiceMade
```
- `trim_not_checked` is the one Minor code whose meaning is "could not be checked", not "nothing changes". Say so on the variant, on `severity()` and in API.md. It blocks under `Refuse`; `allow_minor()` lets it pass.
- **`check_inputs`, all `InvalidFacts`:** more than 2,048 `not_read`; a `detail` over 256 bytes; a `track` or `to` that is not known; any `media_end`, `first_picture`, `last_picture` beyond ±`MAX_TIME_SECONDS`; `media_end` not above 0; `first_picture` after `last_picture`; a `media_timescale` or `movie_timescale` of 0.

## 2. The reader (`isobmff.rs`): first and last picture
1. In `parse_trak`, inside `mdia`, keep the contents of `minf` > `stbl` > `stts` and `ctts` (first of each). **This walk must never refuse a file that is read today:** any fault in it stops it and gives `None`. Depth checks as elsewhere. Work the times out afterwards, for video tracks only.
2. `stts` version 0: pairs of (count, delta), both `u32`. `ctts` version 0 or 1: pairs of (count `u32`, offset `i32`, **signed in both versions**). No `ctts`: every offset is 0. `None` when: `stts` is missing, a version is another, the box is shorter than its entries, the two total counts differ, there are no samples, or a result does not fit `i64`.
3. Walk both lists together, taking `n = min(left in the stts run, left in the ctts run)`; skip counts of 0. In such a stretch the times rise, so only its first (`dts + offset`) and last (`+ (n - 1) * delta`) matter. `i128` arithmetic. The work is bounded by the number of entries, **never by the number of samples**.
4. `from_mp4`: `first_picture` and `last_picture` are the ticks over `media_timescale`, both or neither, and **`None` for a fragmented file** (its pictures are listed elsewhere). `media_end` over `MAX_TIME_SECONDS` becomes `None`. `movie_timescale` is `mvhd`'s, `None` for 0.

## 3. Finding 1: what the reader could not turn into the document
**`from_mp4` fills `not_read`** in this order: `timed.timings` in file order, then `read.notes` in order.

| Source | `what` | `track` / `to` | `detail` | Its own loss code |
|---|---|---|---|---|
| a timing that is an `Err` | `Timing` | track | the error's `code()` | `time_map_lost` |
| warning `TrailingEmptyEdit` | `TrailingGap` | track | `trailing_empty_edit` | `time_not_exact` |
| `ReferenceNotLinked`, reason `MissingTrack` or `ItselfReferenced` | `DeadReference` | holder / - | `<type> <from>><to> <reason code>` | `record_lost` |
| `ReferenceNotLinked`, any other reason | `Reference` | holder / target if it is one known track | the same | `link_lost` |
| `MixedAlternateNumber` | `SharedNumber` | - | the number | `companion_group_lost` |
| `ExtendedLanguageUnreadable`, `LanguageNotRecognised`, `BadPackedLanguage`, `MacLanguageCode` **not 0** | `Language` | track | note code, then the value (cut at 200 bytes, on a character) | `language_lost` |
| `TooManyLinks` / `NotesCut` | `Links` / `Notes` | - | the number | `link_lost` |

- Nothing for `UnreadableTracks` and `TrackLeftOut` (already `Unreadable`), `LanguageFieldsDisagree` (both values are kept as evidence), `EditPastMediaEnd` (section 4 covers it), or Macintosh code 0 (many writers leave it unset; #182).
- **`from_matroska`:** `LanguageUnreadable` and `LanguageNotRecognised` give `Language`; `NameUnreadable` and `NameTooLong` give `Title` (`title_lost`); `StereoModeOldMeaning` gives `StereoMark` (`stereo_mark_lost`); `NotesCut` gives `Notes`. `track` is `None`, `detail` starts `entry <n> `. The other notes are kept as raw fields, or are already in `missing`: say so in a comment.
- **When an entry is an item** (`source_entries`): always, except when its `track` is no longer in the document (`RemovedTrack` covers it); `Timing` or `TrailingGap` when the document now states a time map for that track that `as_read` does not have; `Language` when the document's language for the track now differs from `as_read`'s. The person has then stated it themselves.
- **Disposition, first that applies.** (a) `track` left out: `Dropped(track_left_out)`, Request; `to` left out: `names_missing_track`, Request. (b) Flatten: `track` a picture not drawn: `video_not_in_flatten`; a drawn picture's `Language`: `original_replaced`, Request; any other entry whose `track` or `to` is a picture: its own code. (c) Kept route: `CopyNative`, unless `to` is no longer in the document: its own code. (d) Otherwise `Dropped` with its own code. The loss's `detail` is `[detail]`. An unknown target gives `NotSupported`, as for every item.

## 4. Finding 2: trims, B-frames and the Matroska family (replaces the Matroska half of rule 5)
**Decision: read the first picture's time (section 2); do not guess from the size of `media_time`.** A trim and a B-frame delay look the same in the edit list; only the sample tables tell them apart.
A map is held only as **one** segment `[start, end)` from `src`, with `start` 0 or later. Anything else: `time_map_lost`. Let `played_to = src + (end - start)`.
- **Front.** `first_picture` known: **lost** if `first_picture < src` (a hidden picture would appear), else fine. Not known: fine if `src` is 0, lost if below 0, else *not checked*.
- **Back.** Fine if `end` is open; or `media_end` is known and `played_to >= media_end` (the file's own whole length); or `last_picture` is known and `played_to > last_picture` (every picture is still shown). Otherwise **lost** if `last_picture` or `media_end` is known, else *not checked*.
- Either one lost: `Dropped(time_map_lost)`. Else `CopyTranslated`, with `time_not_exact` if `start` is not a whole number of nanoseconds (as today), then `trim_not_checked` if either was not checked; the detail of both is the track.
- **What this keeps:** an ordinary one-picture MP4 to MKV costs nothing, with or without B-frames or an edit list. **The limit, stated openly:** a *fragmented* MP4 with a non-zero `media_time` gives `trim_not_checked`. Open an issue: "read the first fragment's picture times". Comment on #179 that items 1 and 2 can now be settled with `picture_times`; do not change slice 4's warnings here.

## 5. Finding 3: never every picture, or every sound, switched off (changes rule 9)
1. **A group's default that was left out is ignored**, for pictures and for sound, subtitles and others.
2. **The file's own marks.** `file_off(track)` is today's "marked off" test. A kind is *untouched* when the route is kept, `as_read` is given, both documents have the same tracks of that kind with the same `file_off`, none is left out, and the mode is not `Flatten`.
3. **Unchanged layout.** If the video part of `decide_layout`'s test holds, the mode is not `Hybrid`, and either the composition is carried or `main_video` is `None`: the pictures' `not_automatic` is exactly `file_off`. (An enabled picture that is not shown must not turn a plain copy into a rewrite.)
4. **After the ordinary rule, for pictures** that are not left out (`NotSupported` ones count as there, as in rule 2), when none is automatic, the kind is not untouched, the mode is not `Flatten` and no `NewTrack` is automatic:
   - exactly one: make it automatic;
   - several, all in one actionable group: the group's default if still there, else its first member still there;
   - several otherwise: change nothing, and add `RelationNotStated` naming them all, **for any target**. Which one is the main picture is not known; `main_video` or a group says it. Extend the blocker's text: "or none would play by itself".
5. **For sound**, under the same conditions but **also in `Flatten`**: the default of an actionable group if still there, else the first in document order; in both cases prefer a track without raw `FlagEnabled` 0. Subtitles are left alone: none automatic is normal.
6. Every track switched on by 4 or 5, and the sound that the Matroska-to-ISO rule keeps although it is marked off, is listed in `MadeAutomatic`, pictures first. `AutomaticChoiceMade` stays as it is.
7. **`Default` label.** `CopyNative` only if unchanged on a kept route **and** the track's automatic state equals the file's. Else: stated `false` on a track in `MadeAutomatic`: `CopyTranslated`, no loss (nothing else was there to choose; the warning reports it). Else, as today, `default_flag_lost` when the stated value is not what the plan does.

## 6. Finding 4: a turn is never lost without a name
New pass after the layout is settled; remove the `matrix` branch from `field_losses`. ISO source only. A track is *turned* when its stored matrix is not upright and unmirrored (today's test), **or** a view that shows it (directly or through its group), in the document or in `as_read`, is turned or mirrored (this also catches a turn in the movie header).
- For every turned picture that is carried: no loss if `layout` is `KeepFileValues`; or `Write(c)` and `c` shows it; or `Write(c)` and the target is ISO (**a picture `c` does not show keeps its stored header, only switched off**: write this into `LayoutAction::Write`'s text); or the chosen composition shows it and was dropped by a code that is **not** a Request.
- Otherwise the track becomes `CopyTranslated` with `track_field_lost`, detail `matrix` last. This now also covers ISO to ISO: `AlternatesOnly`, a composition dropped because a track was left out, and a file with no composition. The way to keep the turn is a one-view composition in the document; say so in the docs.
- `composition_lost` gets `detail`: the shown tracks that are turned or mirrored, in view order (empty when none, so example B's JSON is unchanged).

## 7. Finding 5: `CopyNative` only when what it names is still there
- **Links,** in this order: a left-out end, as today; Flatten and a picture, as today; target carried, kept route and unchanged: `CopyNative`; not actionable: `record_lost`; target not carried: its lost code; then as today. "Carried" for a track target: in the document and not left out.
- **Unknown fields:** first today's inherited cases; then, if the owner is not `CopyNative` or `CopyTranslated`: `unknown_field_lost`; then today's test. `document` and `asset` have no owner.
- **3D and joined parts:** any named track (holder, planes, parts) left out: `names_missing_track`, Request; else any of them no longer in the document: `stereo_mark_lost`, `stereo_pair_lost` or `joined_parts_lost`; then as today. A file's own `missing` count alone does not stop `CopyNative` on a kept route.
- **`KeepFileValues`** also needs the final `not_automatic` to equal `file_off` of `as_read` for every carried track, sound and subtitles included. It also needs the chosen composition to be `as_read`'s default one (or neither to have one). So decide `not_automatic` **before** `layout`. If only one of these fails: `Write(chosen)` when the composition is carried, else `None`.

## 8. Finding 6: one movie timescale for everything in the file
A movie has one timescale, and on a kept route everything not rewritten still counts in the old one: kept edit lists, untranslated ones, and those of sound tracks we never examined.
1. No edit list is written (`CopyTranslated` and not whole): `None`, as today; the source header stays.
2. **Base `B`.** Route not kept: 1. Kept: `movie_timescale` if known; else the least common multiple of the bottom numbers of the starts and ends of the kept (`CopyNative`) maps that are not whole (1 if there are none), and `TimeStepNotChecked` also lists, in document order, the tracks with an unread `Timing` that is kept, and the carried companions.
3. `L` = least common multiple of `B` and the written edits' bottom numbers (checked arithmetic). At most 4,294,967,295: `Some(L)`, no loss from this.
4. Too large, and `B` came from the file or from kept maps: `Some(B)`, and `time_not_exact` **only** on written edits with a start or end that is not a whole number of ticks of `B`. Too large with nothing kept: `None` and `time_not_exact` on each written edit (example M is unchanged). `B` itself too large: `None`, and the kept maps that are not whole become `CopyTranslated` with `time_not_exact` too. Correct the field's text: "the timescale to write; every kept edit list stays exact in it".

## 9. Smaller faults
- **Overflow.** `fadd`, `fneg`, `feq` and the timescale sums use checked arithmetic and return `Option`; `None` is treated as "not exact" or, in section 4, as lost. The limits of section 1 make it unreachable: test the limits. `CanvasShapeDiffers`: reduce each side's `width / height` to lowest terms and compare the pairs, without the four-way product (it can need 161 bits).
- **WebVTT.** MP4, Matroska and WebM each wrap a cue differently. `SamplesNotBitForBit` lists carried tracks whose codec is `WebVtt` when the source and target containers differ, except MP4 to MOV and back. Correct the text of `CopyTranslated` and the spec's words "copied bit for bit": "except tracks named in `samples_not_bit_for_bit`". Example G gains this warning for `track-42`.
- **Flatten or `Render` with a part missing.** In `decide_composition`, a group view with **every** member left out also counts as missing. If the mode is `Flatten` or `Hybrid(Render)` and the chosen composition is `Dropped(names_missing_track)`, return `InvalidRequest { what: "a track the drawn picture needs is left out" }`. In `Flatten`, a group with exactly one member left draws that member. `Hybrid(Existing)` is unchanged.
- **`large_documents_are_planned_within_bounds`** made 808 repeated links and returned early. Use 1,024 links, `c{64 + i % 192}` to `v{(i % 192 + i / 192) % 64}` (all different), and replace the early return with `assert_eq!(doc.validate().errors, vec![])`.

## 10. `validate_plan`: new faults, checked from the plan, document and facts alone
Do not call the planner. "Carried", for a track, means in the document and not `Dropped` (`NotSupported` counts as there, as in rule 2). Only `file_off`, *turned* and *untouched* may be shared, as small functions in `output_plan.rs`. For `Container::Other`, skip all of these.

| Fault, `code()` | When |
|---|---|
| `ClaimNotPossible(ItemRef)`, `claim_not_possible` | `CopyNative` on a route that is not kept; or `CopyNative` / `CopyTranslated` on: unknown fields whose owner is not carried; a link with an end that is missing, left out or not carried; a 3D or joined entry naming a track not in the document or dropped; a schedule whose composition is not carried |
| `LayoutMismatch`, `layout_mismatch` | `KeepFileValues` off a kept route, without `as_read`, or with on/off values that differ from the file's; `Write(c)` with `c` not carried |
| `NothingAutomatic { picture: bool }`, `nothing_automatic` | carried pictures (or sounds) all in `not_automatic`, kind not untouched, no automatic `NewTrack` (pictures only), no `RelationNotStated` (pictures only) |
| `DroppedTrackNamed(TrackId)`, `dropped_track_named` | `not_automatic` or `shows` names a `Dropped` track; `MadeAutomatic` names one that is dropped or in `not_automatic` |
| `NewTrackWithoutLayout(usize)`, `new_track_without_layout` | its composition is `Dropped` with `names_missing_track` or `composition_left_out`, or is not in the document |
| `TimeNotHeld(ItemRef)`, `time_not_held` | ISO target: a written edit whose start or stated end is not a whole number of ticks of `movie_timescale` (or there is none) with no `time_not_exact`; or, on a kept route with a known source timescale, `movie_timescale` is not a multiple of it. Matroska family: a carried map with `first_picture < src`, or `src` above 0, `first_picture` not known and no `trim_not_checked` |
| `TurnNotNamed(TrackId)`, `turn_not_named` | a turned, carried picture for which section 6 asks for `matrix` and it is not there |

## 11. Worked examples (numbers recomputed with a script)
CN, CT, "inset" and the "ordinary" file (example C: one picture, one sound; movie 1000, media 600, 10 s) as in the spec.
- **R1 Speed.** Ordinary, picture edit `(5000, 0, rate 2.0)`. `not_read` = `[Timing track-1 "rate_not_one"]`. To MKV: 6 items (no `TimeMap`), `NotRead(0)` `Dropped(time_map_lost)`, blocked `[time_map_lost]`. To MP4: all CN, `KeepFileValues`, no loss. Dwell (rate 0): the same with `dwell`.
- **R2 References.** Ordinary plus `track-3` (handler `tmcd`), picture `tref` `tmcd` to 3. To MKV: `track-3` `NotSupported`; `NotRead(0)` `link_lost`, detail `["tmcd 1>3 unknown_type"]`; blocked `[track_not_held, link_lost]`. With `leave_out` `track-3`: both by Request, proceeds. To MP4: CN; with `leave_out` `track-3`: `names_missing_track`, Request. A `tref` `cdsc` to 9 instead (no such track): `DeadReference`, blocked `[record_lost]`, and `allow_minor()` proceeds.
- **R3 B-frames, real bytes** (section 12), one picture, to MKV. **a** 25 fps: map `[0, 1)` from `2/25`; first `2/25`, last `26/25`, media end `1`; `played_to` `27/25`. **b** 23.976 fps: map `[0, 1001/1000)` from `1001/12000`; first `1001/12000`, last `1001/960`, media end `1001/1000`. Both: 4 items, all CT, `Write(file-layout)`, **no loss, no blocker**. **c** trimmed: map `[0, 2/5)` from `7/25`; first `2/25`, last `16/25`: `1/5` s (5 pictures) hidden, so blocked `[time_map_lost]`. **d** fragmented: map `[0, open)` from `2/25`, first not known: CT with `trim_not_checked`; `Refuse` blocks, `allow_minor()` proceeds.
- **R4 Edges, by facts.** `src` equal to `first_picture`: held; one tick more: lost. File **a** with the edit cut to 600 ms: `played_to` `17/25`, below last and media end: lost. `played_to` equal to `last_picture`: lost; one tick more: held. No edit list with first `2/25`, `src` 0, `end` = `media_end`: held.
- **R5 One-picture MKV from FFmpeg** (picture and sound both `FlagDefault` 0) to MP4: `not_automatic` empty, both `Default` labels CT, `MadeAutomatic [picture, sound]`, no loss, no blocker. To MKV: all CN, `not_automatic` is both, `KeepFileValues`, no `MadeAutomatic`. **Two** such pictures to MP4: `RelationNotStated` with both; with `main_video` the first: proceeds, `not_automatic` the second.
- **R6 Default left out.** MP4 with sound group `track-2` (on, default), `track-3` and `track-4` (off), one picture. To MP4 leaving out `track-2`: group CT with `group_member_left_out`; `not_automatic` `[track-4]`; `MadeAutomatic [track-3]`; `Write(file-layout)`. With only `track-2` and `track-3`: group `names_missing_track`, `track-3` automatic, `not_automatic` empty.
- **R7 Turn.** Inset with `track-1` turned as in example D. To MP4 leaving out `track-2`: composition `names_missing_track` (Request), `layout` `None`, `track-1` CT with `track_field_lost ["matrix"]`, blocked `[track_field_lost]`. Phone video to MP4, `AlternatesOnly`: the same block. Phone video to MKV: still blocked by `[composition_lost]` only, now with detail `["track-1"]`.
- **R8 Claims.** (i) `as_read` equal to a document with a second composition `pip` with an unknown field, and a link to it; to MP4: `pip` `extra_composition_lost`, its field `unknown_field_lost`, the link its lost code. (ii) Example F with `track-12` removed from the document, to MKV: `RemovedTrack` `track_removed`, `ThreeD(0)` `stereo_pair_lost`. (iii) The same with a joined part: `joined_parts_lost`. (iv) Two MKV pictures, both stored `FlagDefault` 1, to MKV, `main_video` the first: `not_automatic` the second, its `Default` label `default_flag_lost`, `layout` `None`. (v) Flatten the inset with a link `track-3` `sound_for` `track-1` that has an unknown field: `link_lost`, `unknown_field_lost`.
- **R9 Timescale.** MP4 to MP4, `main_video` `p`, media end 10. `p` kept: `[0, 1001/120)` from `1/30`. `q` edited to `[1/4, 10)` from 0. Source movie timescale 600: `Some(600)` (5005 ticks for `p`), no loss. Source timescale not known: `Some(120)`. `q` starting at `1/7`: `Some(4200)`; at `1/65537`: `Some(39322200)`; at `1/8388593`: the multiple would be 5,033,155,800, so `Some(600)` and `time_not_exact` on `q` only, `p` CN.
- **R10.** Flatten or `Render` of the inset leaving out `track-2`: `invalid_request`. A flatten to a canvas of 65536 by `1/4294967296`: no panic, `CanvasShapeDiffers`. `WebVtt` MKV to MP4: `SamplesNotBitForBit`; MKV to MKV: none.

## 12. Tests
1. R1 to R10 as tests; every new fault with a plan altered to have it and a near miss; `code()` lists, the count of codes and `allow_minor()` updated. Existing expected values may change **only** where this file says so (G's warning, 42 codes, D's detail). If another existing test must change, stop and report it.
2. **Fixtures:** `crates/meedya-composition/tests/fixtures/mp4_timing/{a,b,c,d}.hex`, each only the `ftyp` and `moov` boxes (1118, 1112, 1002 and 842 bytes here; sizes may differ, the times may not) of these commands, recorded in a `README.md` there with the FFmpeg version. Tests read the hex and never run FFmpeg. All start `ffmpeg -fflags +bitexact`:
   - a: `-f lavfi -i testsrc2=size=64x64:rate=25 -t 1 -c:v libx264 -g 10 -bf 2 -threads 1 -pix_fmt yuv420p -flags:v +bitexact -map_metadata -1 a.mp4`; b: the same with `rate=24000/1001` and `-video_track_timescale 24000`; c: `-ss 0.6 -i a.mp4 -c copy -map_metadata -1 c.mp4`; d: `-i a.mp4 -c copy -map_metadata -1 -movflags frag_keyframe+empty_moov+delay_moov d.mp4`
3. **Reader:** no `ctts`; version 1 with a negative offset; the smallest time not in the first sample; runs that split differently; a count of 4,294,967,295 finishing at once; totals that differ; an unknown version; a cut table; a damaged `minf` (still read, `None`); `None` for non-video.
4. **Each missing edge of the spec's section 9, one test each:**
   - unknown fields at every place, in this order: `document`, `asset f`, `track v1`, `time map of v1`, `labels of v1`, `track a1`, `group g` (pictures), `group cg` (sound), `composition pip`, `view 1 of pip`, `link 0`. Unchanged on a kept route: all CN. MP4 to MKV: all `unknown_field_lost`. Each sits straight after what it belongs to;
   - a lone group member (`names_missing_track`); a group default left out (R6);
   - an open end, MP4 to MP4, no `as_read`, `[1/2, open)` from 1: with `media_end` 10, CT and `Some(2)` (end `19/2`); without it, or with `media_end` 1 (not after the source start): `time_map_lost`;
   - MKV to WebM with StereoMode 3 (CT) and 4 (`stereo_mark_lost`). Separately, `sdh` on a `clcp` track to MP4 without `as_read` (CT), and the same on an ordinary subtitle (`roles_lost`);
   - on a route between families, an `Archival` group, link, label, time map and unchosen composition: `record_lost` for each.
5. **Generator:** add `not_read` entries, first and last pictures, a movie timescale, an `as_read` that differs from the document (moved view, changed map, removed track), left-out companions and link targets. Every plan passes the new `validate_plan`. Keep the thresholds (400 and 1000). Add a check that a generated ordinary file (one picture, `src` equal to `first_picture`, whole length) never has a loss from ISO to Matroska. Run in debug, where overflow panics, with facts and canvases at their limits too.

## 13. Same change: documents, counts, decision
1. **New decision 058** (057 is never edited; "applied from the principles, not an owner answer"; Supersedes: nothing; follows 054 and 057), with its index line and a note on #169: the reader now reads two sample tables, for only the first and last picture time (054 left this out of slice 4; nothing is decoded and no list of times is kept); a trim is lost only when a picture is really hidden; unknown is `trim_not_checked`, neither a false loss nor silence; the last remaining picture or sound is never switched off; what a reader could not understand is an item; `KeepFileValues` and `CopyNative` need their owner, target and on/off values unchanged; versions stay 1 until first release. Known limits: fragmented files; no player tested.
2. `docs/API.md` (section, "Last refreshed"), `lib.rs` and module headers, `isobmff.rs` header ("no `stts`/`ctts`" is no longer true there; `mp4_timing.rs` itself still uses neither), `README.md`, `.claude/CLAUDE.md`, `.claude/CONTEXT.md`, `.claude/HISTORY.md` (append only), `.claude/HANDOFF.md`, and a closing line in the spec that points here.
3. **Counts.** The documents state macOS 1451 / 1819, Linux 1443 / 1811, this crate 263. Measure again before and after; Linux is macOS **minus 8**, written as "worked out". Only `--all-features` should rise. Then `scripts/check-doc-test-counts.sh <Linux default> <Linux all>` and `scripts/test-check-doc-test-counts.sh`.
4. **Gate:** as the spec's section 10, item 5. Commit in this order, each passing its tests: reader and facts; rules; `validate_plan`; documents. Every message says "not yet reviewed". Push to `work/issue-161-multiview` only.
- **Not in this round:** reading fragments, keeping a turn without a composition, a mapping of rotation to Matroska (#192), codecs from `stsd` (#191), sound timing (#183), slice 4's warnings (#179). **Owner decisions needed: none.**

**Closing line:** shipped on `work/issue-161-multiview` (decision D-058, issue #169); built as described, with the deviations listed in `.claude/HISTORY.md` (2026-12-29, slice 7 fixes).
