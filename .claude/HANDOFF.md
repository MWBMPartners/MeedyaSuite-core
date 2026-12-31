# MeedyaSuite-core — Session Handoff

> **Purpose**: pick up exactly where the last session left off, without re-deriving anything.
> **Read order at session start**: [CLAUDE.md](CLAUDE.md) (especially "Standing rules") → **§0 of this file** → [CONTEXT.md](CONTEXT.md).
> **Update rule**: amend this file *as work lands*, not at the end. If a session is interrupted, this file is the only thing that survives.
> Codex / other AIs: start at [`../AGENTS.md`](../AGENTS.md), which points here.

**Last updated**: 2026-12-31 (step 11 review fixes added in §0; before that multiview slices 5 to 7 added in §0; the language-policy notes in §0.0 are as of 2026-10-05)
**Active branch**: `feature/work-in-progress` — the one and only working branch
**Eventual PR target**: `main` (owner re-confirmed 2026-09-23)
**Open PR**: none

---

## 0. CURRENT POSITION — read this first

### CURRENT STATE (2026-12-31) - read this first; it replaces the "not yet reviewed" wording in the older notes below

Branch `work/issue-140-170-171-sidecar-and-store` (no PR). All 14 steps of `docs/plans/issue-140-170-171-plan.md` are built and reviewed, last at `34a11e8`; reviews found no serious fault left. Smaller points: #205. Follow-ups: #206 to #214. #140, #170, #171 stay open (Specs review, Swift binding, QuickTime Player and IINA, CI). The layout record format is provisional. Measured on macOS: 1594 / 2189 (`--all-features`). NOT RUN: CI, Linux, Windows, coverage, Rust 1.82/1.89, end-of-queue comments, standards and polish checks. Next: the owner decides on a pull request.

### Sidecar plan, step 14: the last step (2026-12-31, branch `work/issue-140-170-171-sidecar-and-store`; **not yet reviewed**)

`crates/meedya-sidecar/tests/round_trip.rs` (test-only feature `round-trip-tests`; skipped without `mkvmerge`, so CI skips it); player measurement in `docs/checking.md` (by default, without a video composition, VLC, Quick Look and AVFoundation showed the main picture only; AVFoundation with a video composition draws the inset; QuickTime Player and IINA NOT RUN). Review fixes, not yet re-reviewed: the test source has no time shift (with AAC, Matroska shifts the picture 23 ms: known gap, #208, #186), the plans lose exactly what they should, and packets are compared with `ffprobe`. All 14 steps are built. Follow-ups #206 to #213. #140, #170, #171 stay open: Specs review, Swift binding, QuickTime Player and IINA, CI and outstanding re-reviews. Measured on macOS: 1594 / 2189 (`--all-features`), 0 failing; Linux 1586 / 2180 worked out. NOT RUN: Linux CI, Windows. Next: reviews, then the owner decides on merging.

### Step 13 re-check fix (2026-12-31, same branch; **not yet re-reviewed**; counts below are superseded)

A saved plan's `RecordLost` on a label or time map is now accepted only while that value is not an instruction; `docs/API.md` overview rows corrected. Other re-check points are on #205. Measured on macOS: 1594 / 2187 (`--all-features`), 0 failing; Linux 1586 / 2178 worked out. NOT RUN: Linux CI, Windows.

### Step 13 review fixes (2026-12-31, same branch; **not yet re-reviewed**; counts in the step 13 note below are superseded)

Fixed: nothing is marked kept in a record that could not be written (new problem `unstorable`; `meedya_composition::unstorable` is shared with the sidecar writer); a hybrid fallback's track, link and bytes are counted against the limits; `record_place` needs a free entry for `SuppliedByApp`; track labels kept by the record are marked kept; `validate_plan` refuses a kept loss with a code its item cannot have; `NotOffered` no longer blocks when a record would hold nothing. Left, on #205: the sidecar read twice in `record_check`, a shrunk group shown as kept, under-claiming. Measured on macOS: 1594 / 2186 (`--all-features`), 0 failing; Linux 1586 / 2177 worked out. NOT RUN: Linux CI, Windows, real media files or tools.

### Sidecar plan, step 13: output plan and layout record (2026-12-31, branch `work/issue-140-170-171-sidecar-and-store`; **not yet reviewed**)

`OutputOptions.record` / `RecordPlace`, `KeptAsRecord` with the loss still listed (`Loss.kept_in_record`), plan and capability versions 2, `files::record_place`, and `derive_record` now records a hybrid's newly drawn picture and its link (`Job::fallback`); D-067. `remove_tracks` moved to `meedya_composition::output_plan::record_document`, so a plan promises only what the record keeps. `compare.rs` untouched. Measured on macOS: 1594 / 2178 (`--all-features`), 0 failing. NOT RUN: Linux CI, Windows, real media files or tools. Next: step 14 (round trip, player measurement).

### Step 12 second review fixes (2026-12-31, same branch; **not yet re-reviewed**; the counts below it are superseded)

Fixed: what a record keeps only for reference is in neither view (D-074); the hybrid exception only when unambiguous (one shown picture, one fallback composition), and nothing linked to a rejected alternative moves to the file's layout; a Matroska role flag of 0 keeps that role out (D-073); a refused link's difference names only the file's links in the way; unreadable or over-long titles and out-of-range flags are in `notes`. Other findings are on #205. Measured on macOS: 1594 / 2162 (`--all-features`), 0 failing; Linux 1586 / 2153 worked out. NOT RUN: Linux CI, Windows, real media files or tools.

### Step 12 review fixes (2026-12-31, same branch; **not yet re-reviewed**; counts in the step 12 note below are superseded)

Fixed: labels chosen one by one (D-072); hybrid known for Matroska and limited to the stated fallback; the file's fallback wins an opposite one; a record group no longer undoes the file's layout; a timing the model cannot hold is not replaced by the record's; the record is validated; archival values never mask; switched-off tracks; unreadable languages told (`notes`); view ids and native evidence; identifier exhaustion is an error. Smaller points are on #205. Measured on macOS: 1594 / 2149 (`--all-features`), 0 failing; Linux 1586 / 2140 worked out.

### Sidecar plan, step 12: the file against its record (2026-12-31, branch `work/issue-140-170-171-sidecar-and-store`; **not yet reviewed**)

`meedya-sidecar` feature `presentation`, module `compare`: `compare_with_file`, `Comparison` (differences, effective view, `either_or`); D-065. Measured on macOS: 1594 / 2135 (`--all-features`), 0 failing; Linux 1586 / 2126 worked out. NOT RUN: Linux CI, Windows, real media files or tools. Known limit: labels are one group, so a file's language alone hides the record's title and roles from the default view. Next: step 13 (output plan).

### Step 11 review fixes (2026-12-31, same branch; **not yet re-reviewed**)

Fixed: every read of an entry section checks the match again; part of a layout or a group is never kept as the whole (status `sidecar_only` for what lives only in `document`); a record with an unreadable document is not replaced; track IDs unique across the record; MP4 timing is in `written_against`; `raw` evidence comes from the output file; plus `RECORD_MINOR` written, newer-minor values passed over, whole `bpm` read and NaN/inf refused, undescribed tracks reported. Measured on macOS: 1594 / 2114 (`--all-features`), 0 failing; Linux 1586 / 2105 worked out. NOT RUN: Linux CI, Windows, real media tools, **Open (no issues opened yet):** unknown nested members and unknown document fields are dropped on replacing; repeated rows in `written_against.tracks` are not refused; language warnings from `document` are not passed on; edit lists of sound and subtitle tracks are not read, so not compared; the old `.meedya.json` digest is from a first read and an array-shaped newer version passes; unknown members of an old `.meedya.json` are dropped; `cargo doc` warnings.

### Step 11 re-check fixes (2026-12-31; **not yet re-reviewed**; the counts below this note are superseded)

A newer-minor record stored as ours keeps only this version's `written_against` values; an edit list's member order is not a change; MP4 `hdlr` evidence is taken track by track, and a Matroska track whose evidence cannot be read is an error. Measured on macOS: 1594 / 2116 (`--all-features`), 0 failing; Linux 1586 / 2107 worked out.

### Sidecar plan, step 11: the layout record (2026-12-31, branch `work/issue-140-170-171-sidecar-and-store`; **not yet reviewed**; format PROVISIONAL)

`meedya-sidecar` feature `presentation`: `Record`, `embed_record`, `read_record`, `derive_record` (`src/presentation.rs`); D-063, D-064. Measured on macOS: 1594 / 2101 (`--all-features`), 0 failing; Linux 1586 / 2092 worked out. NOT RUN: Linux CI, Windows, real media tools (test files are built byte by byte). Next: steps 12 (comparison) and 13 (output plan). Known: `cargo doc -D warnings` on `meedya-sidecar` fails on the older ambiguous `[`scan`]` link in `lib.rs`.

### Sidecar plan, step 9, the old `.meedya.json` part (2026-12-30, branch `work/issue-140-170-171-sidecar-and-store`; **not yet reviewed**)

`meedya-tags-extended`: `read_sidecar` only (the writers are removed). `meedya-sidecar` feature `extended-tags`: `carry_extended_tags` / `read_extended_tags`; D-062. Measured on macOS: 1594 / 2091 (`--all-features`), 0 failing; Linux 1586 / 2082 worked out. No `meedya-core` feature for `extended-tags` yet. NOT RUN: Linux CI, Windows. Next: step 11.

### MP4 save lane merged in (2026-12-30; **not yet re-reviewed**)

`work/140-lane-mp4-save` (plan step 10) is merged into `work/issue-140-170-171-sidecar-and-store`. Measured on the merge, macOS: 1597 / 2089 (`--all-features`), 0 failing; Linux 1589 / 2080 worked out. NOT RUN: Linux CI, Windows. The figures in the notes below are those of their own branches.

### Sidecar step 7: review findings fixed (2026-12-30, same branch; **not yet re-reviewed**)

Both reviews' findings on `files.rs` fixed: assets are copied only from bytes proved to be those first read; an empty file is waited for then `empty-file`, never overwritten; the old handle is closed before the swap; an edit that replaces the whole manifest is refused; no file over the read limit is written. Measured on macOS: 1592 / 2063 (`--all-features`), 0 failing; Linux 1584 / 2055 worked out. NOT RUN: Linux CI, Windows, exFAT/FAT, Rust 1.89, re-review. **Left open (no issue yet):** `preflight` cannot foresee access lists, delete-forbidding folders or an unwritable record store; `files` needs Rust 1.89, above the declared 1.82.

### Sidecar plan, step 7: the disk part (2026-12-30, branch `work/issue-140-170-171-sidecar-and-store`; **not yet reviewed**)

`meedya_sidecar::files` (feature `files`; core `sidecar-files`): `load`, `save` (re-reads and repeats the caller's change up to 3 more times), `preflight`; D-060. Measured on macOS: 1592 / 2052 (`--all-features`), 0 failing; Linux 1584 / 2044 worked out. NOT RUN: Linux CI, Windows, exFAT/FAT, Rust 1.89, cargo-hack, coverage, review. Note: `files` needs Rust 1.89 (from `meedya-metadata`), above the workspace's 1.82. Next: step 9's old-sidecar part, then steps 10 to 14 as the plan orders.

### Manifest lane merged in (2026-12-30; **not yet re-reviewed**)

`work/140-lane-manifest` (plan steps 3 to 5) is merged into `work/issue-140-170-171-sidecar-and-store`. Measured on the merge, macOS: 1592 / 2037 (`--all-features`), 0 failing; Linux 1584 / 2029 worked out. The figures in the notes below are those of their own branches.
### Step 10, fixes from Codex's review (2026-12-30; **not yet re-reviewed**)

A written layout must now be read back as asked before the copy replaces the file; group members of different sizes are given one length where possible, otherwise the save is refused; I/O errors are retried (`save_with_typed_change`); refusals are diagnosed on the resolved file; `composition-mp4-save` turns `metadata` on. Measured on macOS: 1534 / 1999 (`--all-features`); Linux 1526 / 1990 worked out. Open, to be reported as issues: a same-length edit by another program with the time put back is not noticed by `save_with_change`; cancel is not checked during a long copy; the message for bytes after the last box is vague; the safe save's own media check still reports an I/O error as not confirmed.

### Step 10, saving the MP4/MOV layout (2026-12-30, branch `work/140-lane-mp4-save`; **not yet reviewed**, needs its own Opus review)

`meedya-composition::mp4_save` (feature `mp4-save`; `meedya-core` `composition-mp4-save`), D-066. Saves through `save_with_change`; the calculation is made from the copy; masked SHA-256. Tested on `ffmpeg` files (MP4 and MOV, `moov` first and last, H.264, HEVC, fragmented); `ffprobe`, `MP4Box`, `mediainfo`, `exiftool` agreed. Measured on macOS: 1531 / 1989 (`--all-features`); Linux 1523 / 1981 worked out. Not run: any player, Linux, Windows, CI. Not done here: updating the sidecar fingerprint after a save.

### Reader and files with no movie marks (issue #203, first point; 2026-12-30; **not yet reviewed**)

The MP4/MOV reader now shows a picture on flag `0x1` alone when no track has `0x2` or `0x4` (D-071), so Apple `avconvert` `.mp4`/`.m4v` files have a layout and a written one reads back. Checked on real `avconvert` files (read, write, read, `ffmpeg` decode); no player. Measured on macOS: 1531 / 1976 (`--all-features`), 0 failing; Linux 1523 / 1968 worked out. The other points of #203 are open. This replaces the "Open" line under "Step 8 merged in" below.

### Step 9, conflict order only (2026-12-30; **not yet reviewed**)

`meedya-tags-extended`: `Source::Sidecar`, ranked last by default; `ConflictPolicy::prefer_sidecar`; a different value from the winner's own source is now reported. The old-sidecar part of step 9 (and decision D-062) still waits. Measured on macOS: 1531 / 1973 (`--all-features`), 0 failing; Linux 1523 / 1965 worked out.

### Sidecar review findings fixed (2026-12-30, same branch, not yet re-reviewed)

The Codex and second review findings on steps 3 to 5, and then the Codex re-check findings, are fixed (the latter not yet re-reviewed). Measured on macOS: 1586 / 2028 (`--all-features`), 0 failing; Linux 1578 / 2020 worked out. **Left, to go on an issue:** whole-manifest copies in memory on every edit and write; limits found only at write time, so an edit can succeed that can never be written; `-0` and escape normalisation on rewrite. Also open: `losses` and `omitted` come only from the caller (the draft lists no closed set of their words); a well-formed but unregistered language such as `eng` counts as canonical, because `meedya-lang` says so.

### Sidecar plan, step 5: editing, writing, shared examples (2026-12-30, same branch, not yet reviewed)

Steps 3, 4 and 5 are built on `work/140-lane-manifest`, waiting for review. The shared examples are copied to `tests/vectors/meedyameta/` (D-068; its "Implemented in" line still says "not yet", as records are not edited) and every case passes. Measured on macOS: 1559 / 2001 (`--all-features`), 0 failing; Linux 1551 / 1993 worked out. **For step 7:** give `not-regular-file` from the library itself (the two generated cases now ask `meedya_metadata::companion` from the test); compare the old file's SHA-256 before the swap. Still open from #201: count limits apply before the version is known.

### Sidecar plan, step 4: identity and matching (2026-12-30, same branch, not yet reviewed)

Fingerprint, sidecar name and `match_entry` are built. Measured on macOS: 1545 / 1987 (`--all-features`), 0 failing; Linux 1537 / 1979 worked out. Next: step 5.

### Sidecar plan, step 3: manifest, versions, assets (2026-12-30, branch `work/140-lane-manifest`, not yet reviewed)

`meedya-sidecar` now reads a manifest and checks assets one at a time. Measured on macOS: 1538 / 1980 (`--all-features`), 0 failing; Linux 1530 / 1972 worked out. Settled here: a reader's default whole-file limit is the 1 GiB ceiling (spec 15.1; 512 MiB is a writer's setting). Open: the draft gives no reason code for a claimed width or height that differs from the header, so claims are not checked. Next: step 4.

### Step 8 merged in, and two fixes (2026-12-30; **not yet reviewed**)

`work/140-lane-mp4-bytes` (tip `5fa508a`) is merged here. Since then: in an MP4/MOV file where no track has flag `0x2` or `0x4` (Apple `avconvert`), `mp4_write` neither requires nor adds `0x2`; and the relative-path companion test no longer assumes `../../target`. Measured on macOS: 1525 / 1967 (`--all-features`), 0 failing; Linux 1517 / 1959 worked out. The reader now reads such files too (D-071). Older totals below are of their own dates.

### Round 2 of review fixes, companion files (2026-12-30; built, **not yet re-reviewed**)

Measured on macOS: 1525 / 1931 (`--all-features`), 0 failing, 3 ignored; Linux 1517 / 1923 worked out. A companion with several names, or on a drive that cannot swap in one step, is refused (D-070; the several-name changes of the last round in `hard_links.rs` are undone). Also: name and details are looked at after the content comparison; the copy is made from the open handle; a new file's record holds a full path; both cancel flags stop publishing; only "file gone" is reported as changed; `check_writable` does not follow or wait. The automatic-selection design choice below is still open.

### Review fixes on the merged branch (2026-12-30; built, **not yet re-reviewed**)

Measured on macOS with these fixes: 1520 / 1926 (`--all-features`), 0 failing; Linux 1512 / 1918 worked out. Fixed from the Codex and Opus findings: companion content re-compared before every rename (also when an interrupted save is finished); no-follow, non-blocking opening of the companion name; `write_companion` and `check_writable` take `PublishSettings` (record store for exFAT/FAT32, checked on a real exFAT image); scanner capped at 4,000,000 values; removed-during-save is `changed`; D-069; view `id: null` refused, a view id no longer changes an output plan, `rebind` refuses MP4 and Matroska mixed in one asset.

**Stopped, needs a design choice:** automatic track selection still breaks ties by the document track identifier, not the current native one (AUTO-010). `SelectableTrack::Id` is what callers get back to find the track, native ids repeat across assets, and `compare_identifiers` orders one string, so changing it changes a public contract.

**Follow-up issues still to open:** the major version is counted before `schemaVersion` is known; `-0`; `Tree::get` speed; no text length limits; clean-up of a killed companion write; a hard-link publish can leave two names; warnings not forwarded on replace; Windows OneDrive placeholders.

### Sidecar plan, step 8: MP4/MOV byte calculation (2026-12-30, branch `work/140-lane-mp4-bytes`, not yet reviewed)

`meedya-composition` feature `mp4-write`, module `mp4_write` (`plan_mp4_changes`): works out which header bytes must change; saves nothing. **The step 8 review findings are fixed (not yet re-reviewed).** The movie matrix is never changed (a non-identity one refuses any picture write); plan part 2.3 is corrected. Measured on macOS: 1506 / 1945 (`--all-features`), 0 failing; Linux 1498 / 1937 worked out (macOS minus 8); CI has not run on this branch. Follow-ups needing `output_rules`: adding or removing a sound or subtitle group is refused; subtitles do not follow a changed canvas; removing a layout from placed pictures is refused without a recorded loss. For step 10: the caller must make sure the file has exactly one `moov`.

### Lanes merged (2026-12-30, branch `work/issue-140-170-171-sidecar-and-store`, not yet reviewed)

`work/140-lane-model` (plan step 1), `work/140-lane-sidecar` (step 2) and `work/140-lane-companion` (step 6) are merged here. 14 workspace crates. Measured on macOS on the merged tree: 1506 / 1911 (`--all-features`), 0 failing; Linux 1498 / 1903 worked out (macOS minus 8), not measured. This replaces the per-lane totals below, and the sidecar note about `.claude/CLAUDE.md` is done. Owner decision D-068 (copy the shared example files, data only) is recorded, not yet implemented (plan step 5).

### Sidecar plan, step 1: model fixes (2026-12-30, branch `work/140-lane-model`, not yet reviewed)

Step 1 of [docs/plans/issue-140-170-171-plan.md](../docs/plans/issue-140-170-171-plan.md) is built in `meedya-composition`: a `TrackUID` of `"0"` or with a leading zero is refused; `View.id` (optional `ViewId`, unique within its composition); `rebind` (all or nothing). Measured on macOS: 1463 / 1868 (`--all-features`), 0 failing; Linux 1455 / 1860 worked out (macOS minus 8); CI has not run on this branch. Waits for review. (The view-id comparison noted here is fixed, above.)

### `.meedyameta` reader and writer (issues #140, #170, #171; 2026-12-30)

Plan: [docs/plans/issue-140-170-171-plan.md](../docs/plans/issue-140-170-171-plan.md). **Step 2 landed on branch `work/140-lane-sidecar`, not yet reviewed:** new crate `crates/meedya-sidecar` (strict scanner, `Tree`, reason codes; decision D-059), `meedya-core` feature `sidecar` (in `full`), and `meedya-composition` plus the new crate added to CI's `--each-feature` line. Measured on macOS: 1473 / 1878 (`--all-features`), 0 failing; Linux 1465 / 1870 worked out. **To do at landing:** the totals and crate count in `.claude/CLAUDE.md` were left unchanged, so `scripts/check-doc-test-counts.sh` fails on that file until they are updated. Next: review of step 2, then step 3 (manifest, versions, assets). Step 3 must settle the reader's whole-file default (the plan says 512 MiB; the draft spec 15.1 says readers enforce the 1 GiB ceiling, which the scanner does).

### Issue #140 step 6: companion files (2026-12-30; built, not yet reviewed)

`meedya-metadata` has a new module `companion` (`read_companion`, `write_companion`, `check_writable`), branch `work/140-lane-companion`, from [the plan](../docs/plans/issue-140-170-171-plan.md). Data-loss risk: it **needs its own Opus review** (and the other AI system's) before landing. Decision D-060 is written in step 7, not yet. Open: clean-up keeps a killed write's temporary while the companion exists (it can only prove audio files whole); Windows refuses every reparse point, OneDrive placeholders included; Windows and Linux tests have not run.

### Owner-requested multiview and video composition (2026-12-27; queued, not implemented)

**2026-12-29 .meedyameta decision:** §12 of the verified [multiview brief](../docs/advanced-multiview-implementation-brief.md) makes the existing .meedyameta format the single canonical companion for unsupported/extended presentation instructions across MKV, MP4/MOV and other containers. Native first; full independent per-file entry, validated identity and exact IDs/timeline remapping, original/native vs residual semantics, preserve sibling and unknown data, restore representable native fields on MKV + .meedyameta → MP4/MOV, keep residual in output entry. Core #161/#140 and Specs #17/#15 coordinate canonical versioned schema, APIs and round-trip fixtures; Muxer/Converter/Player/NetPLAYER and other relevant issues updated. Documentation/intake only; no application implementation or tests claimed.

**2026-12-29 clarification:** disc-authored DVD/Blu-ray PiP/multiscreen versions must survive MP4/MOV lossless remux where representable or independent-track conversion, and play as authored in MeedyaPlayer/NetPLAYERapp. BonusView secondary video/audio and timing, authored visibility/layout, clean vs PiP versions, DVD precomposited/baked-only limits and native/supplemental mappings are covered in §11 of the brief and #161 / Specs #17. Coordinate Muxer #726/#635, Converter #579/#576, Player #49 and NetPLAYERapp #244; no implementation or media testing claimed.

- Full implementation brief: [docs/advanced-multiview-implementation-brief.md](../docs/advanced-multiview-implementation-brief.md), committed on `feature/work-in-progress`; Core tracker [#161](https://github.com/MWBMPartners/MeedyaSuite-core/issues/161), shared Specs tracker [#17](https://github.com/MeedyaSuite/MeedyaSuite-specs/issues/17).
- Extend the existing shared presentation/preservation contract; native MP4/MOV composition, MKV supplemental mapping only where needed, multi-angle and simultaneous PiP/PbP/grid, preservation-first muxing/conversion, runtime composition and cross-app fixture-based evidence. Keep 3D codec layers separate; follow MWBM-MEDIA-LANG and safe-write policy.
- This is an intake/documentation commit only, with no implementation, test results, or spec ratification. Next: reconcile reviewed spec requirements and existing work (#112, #137), plan staged Core API/fixtures and coordinate downstream adoption. Continue the existing work queue; no new Core PR.
- **Slice 1 landed (2026-12-28, branch `work/issue-161-multiview`, not yet independently reviewed):** new provisional crate `crates/meedya-composition` (plan: [docs/plans/issue-161-multiview-plan.md](../docs/plans/issue-161-multiview-plan.md) section 3; decision D-051). Opt-in `composition` feature on `meedya-core`. Measured on macOS: 1399 / 1589 (`--all-features`), 0 failing. Slice 2 followed (below). Slices 8 and 9 wait for the specification review (Specs #17).
- **Slice 2 landed (2026-12-29, same branch, not yet independently reviewed):** `isobmff` feature of `meedya-composition` (read-only MP4/MOV reader; issue #164; decision 052; core feature `composition-isobmff`, in `full`). Measured on macOS: 1399 / 1623 (`--all-features`), 0 failing; Linux 1391 / 1615 worked out from macOS minus 8. `tkhd` flag `0x8` meaning still NOT CONFIRMED (issue #164 stays open for that). Next: independent review (Opus) of slices 1 and 2, then slice 3 (below).
- **Slice 3 landed (2026-12-29, same branch, not yet independently reviewed):** `mp4_translate` in `meedya-composition` (feature `isobmff`; issue #165; decision D-053; spec `docs/plans/issue-161-slice3-spec.md`) plus `View.rotation` / `View.mirrored` (schema still 1). `place_track`, `translate_layout`, `plan_headers`; exact whole numbers, all-or-nothing, never says picture-in-picture. Measured on macOS: 1402 / 1656 (`--all-features`), 0 failing; Linux 1394 / 1648 worked out (macOS minus 8). Known limit: a file with only flag `0x1` set gives `no_shown_track`. Next: Opus review of slice 3, then the later slices (8 and 9 wait for Specs #17).
- **Slice 4 landed (2026-12-29, same branch, not yet independently reviewed):** exact timing in `meedya-composition` (issue #166; decision D-054; spec `docs/plans/issue-161-slice4-spec.md`): module `time` (always compiled; `TimeMap`, `TimeRange`, the mapping both ways, extents, gaps), `VideoTrack.time_map` and `View.shown` (schema still 1), `mp4_timing` under `isobmff` (`track_time_map`, `translate_layout_with_timing`), and the reader now returns `mdhd_version`, `media_duration` and `fragmented`. Speed is always 1 (follow-up #177); two files' clocks are not lined up (follow-up #178). Measured on macOS: 1427 / 1709 (`--all-features`), 0 failing; Linux 1419 / 1701 worked out (macOS minus 8); CI has not run on this branch. Next: Opus review of slices 3 and 4, then the later slices (8 and 9 wait for Specs #17).
- **Slice 5 landed (2026-12-29, same branch, not yet independently reviewed):** links and labels in `meedya-composition` (issue #167; decision D-055; spec `docs/plans/issue-161-slice5-spec.md`): sound, subtitle and other tracks as `companion_tracks` (own list; one identifier space), `companion_groups`, stated `links` (8 kinds) and `TrackLabels` (language, original, default, roles, title) with new checks, `links_for_view` / `unlinked_tracks` / `labelled_tracks` (works with `meedya-lang`'s ordering and choice traits); `mp4_links` under `isobmff` reads other tracks, `mdhd`/`elng` languages and the `fall`, `folw`, `forc`, `clcp` references. Schema still 1; slice 1 to 4 JSON unchanged; `meedya-lang` is now a dependency (D-055 replaces D-051's dependency list in part). Links are never inferred, so an MP4 sound track normally stays unlinked. Measured on macOS: 1451 / 1752 (`--all-features`), 0 failing; Linux 1443 / 1744 worked out (macOS minus 8); CI has not run on this branch. Follow-ups: #180 titles, characteristics and `txas`; #181 the ISO `subt` reference; #182 Macintosh language codes; #183 sound and subtitle timing. Next: Opus review of slices 3 to 5, then the later slices (8 and 9 wait for Specs #17).
- **Slice 6 landed (2026-12-29, same branch, not yet independently reviewed):** Matroska and WebM track facts in `meedya-composition` (issue #168; decision D-056; spec `docs/plans/issue-161-slice6-spec.md`; feature `matroska`, core feature `composition-matroska` in `full`, not `default`; no new dependency): module `matroska` reads `Tracks` without reading the film (stops at the first Cluster; a `SeekHead` entry when `Tracks` is later; pieces of a file with `MoreNeeded`), module `mkv_translate` puts it in the model. Never a layout, group or link; 3D planes (`TrackCombinePlanes`) and joined parts are reported beside the document (`stereo`, `joined`); a track without a usable `TrackUID` is kept as `entry-N`; `LanguageBCP47` always wins; withdrawn elements are reported, never used. Schema still 1; slice 1 to 5 output unchanged. UIDs and languages checked against `mkvmerge -J` on FFmpeg and mkvmerge files. Measured on macOS: 1451 / 1786 (`--all-features`), 0 failing; Linux 1443 / 1778 worked out (macOS minus 8); CI has not run on this branch. Follow-ups: #185 a word for 3D pairs (schema version); #186 Matroska timing; #187 chapters, editions and tags; #188 attachments; #189 `CRC-32`. Next: Opus review of slices 3 to 6, then the later slices (8 and 9 wait for Specs #17).
- **Slice 7 landed (2026-12-29, same branch, not yet independently reviewed):** capability and output planning in `meedya-composition` (issue #169; decision D-057; spec `docs/plans/issue-161-slice7-spec.md`; feature `output-plan`, needs `isobmff`; core feature `composition-output` in `full`, not `default`; no new dependency): modules `capability` (76-cell table, `author` No and `execute` NotMeasured everywhere), `source_facts` (`from_mp4`, `from_matroska`) and `output_plan` (`plan_output`, `validate_plan`, JSON; rules in private `output_rules`). Every item accounted for once; `Refuse` default, a blocked plan is the report; 41 loss codes; nothing written, no player tested; no record promised before #170. Examples A to Q are tests. Measured on macOS: 1451 / 1819 (`--all-features`), 0 failing (the crate: 263); Linux 1443 / 1811 worked out (macOS minus 8); CI has not run on this branch. Follow-ups: #191 MP4/MOV codecs, HDR and 3D marks from `stsd`; #192 rotation, crop, display size and alpha mapping; #193 `LanguageBCP47` in WebM; #194 measured player results. Next: Opus review of slices 3 to 7, then slice 8 and 9 (wait for Specs #17).
- **Slice 7 fixes landed (2026-12-29, same branch, not yet re-reviewed):** after an independent review found six serious faults, `docs/plans/issue-161-slice7-fixes.md` (decision D-058) was built: the reader works picture times out of `stts`/`ctts`; facts `not_read`; loss code `trim_not_checked` (42 codes); seven more `validate_plan` faults; rules R1 to R10. Measured on macOS: 1451 / 1849 (`--all-features`), 0 failing (the crate: 293); Linux 1443 / 1841 worked out (macOS minus 8); CI has not run on this branch. Follow-ups: first-fragment picture times; extending the generator with the new facts. Rounds 2 and 3 (same day, round 3 tests only): two more faults fixed (nothing may be left switched all off; a directly named angle and a group's stated default stay on); measured 1856 (crate 300) on macOS, Linux 1848 worked out; follow-ups #196 to #198. Next: Opus re-check of the round 2 fixes only.

### 0.0 Separate branch in flight: `feature/bcp47-language-policy` (from 28 Sept 2026)

The owner asked (27–28 Sept) for one shared language policy, **MWBM-MEDIA-LANG 1.0.0**, across
nine repositories, with this repository holding the master copy — issue **#99**. The owner
decided that this work gets its OWN branch in every repository, cut from that repository's
working branch, rather than landing on `feature/work-in-progress` directly (other sessions
were active). So this is a deliberate, owner-approved exception to "one branch only".

- Branch `feature/bcp47-language-policy`, cut from `feature/work-in-progress` at `82a45b3`.
- **Merge it back with a merge commit, never a squash:** other repositories pin full commits of
  this branch in their `MWBM-MEDIA-LANG.lock`, and a squash would make those commits vanish.
- Contents: `docs/standards/` (policy, index, data + schema), `tests/fixtures/` (test cases +
  schema), `scripts/media-lang/` (data generator, copy checker), then `crates/meedya-lang`
  (Rust) and `bindings/php/media-language/` (PHP).
- The coordinating notes for the whole cross-repository effort are in MeedyaDL's
  `.github/HANDOFF.md` (branch `feature/bcp47-language-policy` there).
- The doc test-count guard (`scripts/check-doc-test-counts.sh`) will need its numbers updated
  when the crate's tests land — measure, never guess.
- **`meedya-lyrics` and `meedya-metadata` brought into line with the policy** (28 Sept 2026,
  commits `649bde2`/`767fe7e`/`aeec2fe`): `embed::DEFAULT_LANGUAGE` no longer guesses English
  (it is `XXX`, ID3's own "not known" marker) and a new `embed::id3_language()` helper builds a
  real one from any language value; TTML `xml:lang` is read through the LANG-002 reader instead
  of stored raw; `CommonTag::Language` is written per TRACK-070 (ISO 639-2 terminology code, or
  `und`, on ID3v2; the canonical tag, or the original text unchanged, everywhere else) instead
  of being passed straight through. +20 tests (736 / 883 measured, doc-count guard passes). Not
  yet independently reviewed. Does not reach MeedyaDL, which pins `meedya-lyrics` from `main`.
- **Policy revision 4** (28 Sept 2026, `813f4e4`…docs): six rules settled + 20 cases (288, no old answer changed); Rust review findings fixed (+`RoleItem`, serde — API break for implementers), PHP updated, both runners refuse damaged case files, copy checker needs all three PHP files; Rust and PHP agree on every one of 210,736 random comparisons plus 217,219 aimed at whitespace (the one gap, the text a whitespace-only malformed value keeps, since settled as the trimmed text in LANG-026, in the commit after the docs commits); 780 / 927 tests. Not reviewed, not pushed.
- **Codex review r7 acted on** (28 Sept 2026, `1162b06`…docs): all six findings fixed — a language field writes every language it lists and refuses an unrecognised one (new `MetadataError::UnrecognisedLanguage`); an unrecognised `xml:lang` is `und` with the text in the new `LyricsfileMetadata::language_original`; both runners check top-level fields and every field's type (41 damaged copies refused); the copy checker needs all three PHP files per copy; the CI count step fails on a failing test run; empty label parts dropped in Rust as in PHP (+2 cases, 290, no old answer changed); Rust and PHP agree on 60,000 fresh random comparisons; 796 / 943 tests. Not reviewed, not pushed.
- **Stand-in review of revision 5 acted on** (28 Sept 2026, revision 6, `4245a98`…docs; the reviewer was a fresh Opus agent standing in for Codex, out of allowance until 12:35): several languages on MP3/WAV/AIFF and M4A now survive every later write (new public `tag_io::gather_languages_before_saving`, called before every save including `embed_synced`; MP4 language is one atom with one `data` atom per language, read and saved through lofty's `Ilst`); several `Language` entries in one call are all written; an unchanged value (as `read_tags` joins it) is left alone, so an `English` another tool wrote no longer blocks a save; `MetadataError` is `#[non_exhaustive]`; `Lyricsfile::parse` reads the language through the policy reader and `to_yaml` quotes language values (PyYAML read a bare `no` as false); both runners refuse a list where an object belongs (PHP decodes twice, Rust reads every struct object-only) and PHP names the case instead of exiting 255; the copy checker flags every unlisted `run-conformance.php`; UI-070 says an empty part is left out; the doc-count script matches whole numbers only. 290 cases, no answer changed; 812 / 959 tests. **Known, not fixed:** `meedya-tags-extended`'s `TagFile::save` still splits several ID3v2 languages (lofty 0.21; moving it to 0.22 changes its public API). Not reviewed, not pushed.
- **Stand-in review of revision 6 acted on** (28 Sept 2026, revision 7, `0da214d`…docs; the reviewer was a fresh Opus agent standing in for Codex): `write_tags` judges an unchanged language against the tag it writes into, so a language `read_tags` found in a RIFF-INFO-only WAV or an APE-only MP3 is written into the new ID3v2 tag (skipped, not refused, when unrecognised); a file already holding one `TLAN` frame per language (from `TagFile::save`, #100, or pre-revision-6 saves) keeps every language through every write and `embed_synced` — new private module `id3v2_language_frames` reads the frames from the file's bytes (plain case only; anything else refuses the save rather than deletes), new public `tag_io::keep_languages_whole_before_saving`; the old "already lost" wording corrected; `Lyricsfile::to_yaml` writes the language as `parse` reads it (`English` → `und` + original) and quotes every text value (multi-line text stays a YAML block — a judgement flagged for the lead); the `language_original` doc says the first paragraph is `from_ttml`'s and `parse` differs. Issues opened: #102 (M4A writes drop extra cover images and artist values, resize atoms), #103 (`write_registry_tags` reports an M4A tag written that is not); #101 cross-referenced. Only `crates/meedya-metadata`, `crates/meedya-lyrics` and docs changed. 837 / 984 tests. Not reviewed, not pushed.
- **Codex's review of revisions 5–7 acted on** (28 Sept 2026, revision 8, `dc28381`…docs; Codex itself reviewed `21fa942..7f944a7` — four new findings plus #102 / #103): ID3v2.3 language frames named with ID3v2.2's `TLA` (plus a zero byte), which lofty reads as `TLAN`, are merged like `TLAN` frames (two of them used to lose a language on a title write), and one inside an ID3v2.4 tag refuses the save (mutagen reads it as a language; lofty's save turned it into `TXXX:TLA`); the merge keeps a set beside the ordered list, so a crafted 100,000-value frame costs ~220,000 counted steps instead of ~5 billion comparisons; the public `keep_languages_whole_before_saving` (it read the disk just before the save and undid a caller's own language change) is replaced by `tag_io::recover_languages_after_reading` (straight after reading) and the existing `gather_languages_before_saving` (just before saving; never reads the disk) — no consumer clone used the old helper; `Lyricsfile::to_yaml` quotes text holding `\r`, U+0085, U+2028 or U+2029 even where a block would be written (U+2028/2029 blocks were misread by js-yaml); interim guards: an M4A write that would lose a value (several cover images, several values in a text atom, several rtng values, a colon inside a freeform name) is refused with nothing written (#102), and `write_registry_tags` refuses an M4A key it cannot store instead of reporting it written (#103 — with today's `namespace:name` keys, every M4A registry write with a value); real fixes stay open in both issues. Three meedya-lyrics rustdoc links mended; `cargo doc -D warnings` still fails, before and after, on 10 warnings in `meedya-lang` (protected), `meedya-audio-analysis` and `meedya-providers` (untouched this round). Only the two crates and docs changed; the five protected paths are unchanged since `7f944a7`. 853 / 1000 tests. Not reviewed, not pushed.
- **[Historical: the M4A route it describes (`mp4_save_check`, `mp4_file_check`, `save_by_copy`) was retired on 21 Dec 2026; saving is now `safe_save`.]** **Stand-in review of revision 8 acted on** (28 Sept 2026, revision 9; the reviewer was a fresh Opus agent standing in for Codex, out of allowance): **every M4A save is now checked, not predicted** — `tag_io` saves to a temporary copy, new private module `mp4_save_check` reads both files' `ilst` atoms from their bytes, and the copy replaces the original (one rename) only when every atom not asked for is byte for byte unchanged and every atom asked for holds exactly what was asked (#102, #103); revision 8's list of loss cases is gone (it missed flags rewritten as text, respelled freeform names and odd cover-art types, and wrongly refused replacing a two-artist atom on purpose). "Asked for" is recorded as each write is made (`keys_written`, registry keys). **Known consequence, deliberate:** lofty rewrites 1- and 2-byte numbers (`stik`, `rtng`, `tmpo`, `akID`) as 4 bytes and a 6-byte `disk` as 8, so a title-only write to an iTunes-style file is refused until #102's real fix. Language frames spread over more than one ID3v2 tag or ID3 chunk now refuse the save. Test gaps M8b, M10, M17, M22 closed and proved with the reviewer's planted faults, plus one found by planting faults in this round's own check (the asked-for atom count); every planted fault now turns a test red. Real M4A test files (ffmpeg + mutagen) and their script are in `crates/meedya-metadata/testdata/m4a/`. Only the two crates and docs changed; the five protected paths are unchanged since `354cfd5`. 877 / 1024 tests. Not reviewed, not pushed.
- **[Historical: the M4A route it describes (`mp4_save_check`, `mp4_file_check`, `save_by_copy`) was retired on 21 Dec 2026; saving is now `safe_save`.]** **Stand-in review of revision 9 acted on** (4 Oct 2026, revision 10, `f8c20c3`…docs; the reviewer was a fresh Opus agent standing in for Codex, out of allowance; built twice, because a restart on 2 Oct emptied the scratch folder holding the first, unpushed attempt): **an M4A save is now checked across the WHOLE file** — new private module `mp4_file_check`: every `mdat` byte for byte, every `stco`/`co64` entry moved exactly as far as its `mdat`, everything else in `moov` and at the top of the file unchanged (bar the tag list, the sizes on the path to it, and padding); fragmented files and a `meta` with no `ilst` refused before anything is written (lofty broke a fragmented file's audio and wrote over the handler); values measured against what the CALLER gave (track/disc 1–65535 in digits, four-digit year, compilation 1/0) and fields with no M4A atom refused by name, so **`write_acoustid_tags` / `write_replaygain_tags` now fail on every M4A file**; the copy written through its own `create_new` handle, flushed and identity-checked before the rename (new private module `save_by_copy`; Windows-only dependency `winapi-util`; it no longer keeps extended attributes on macOS); a language frame in a file with two or more ID3 tags refuses the save; the comparisons linear (32,000 atoms: 128.8 s → 0.19 s); 913 / 1060 tests. Not reviewed, not pushed. Drafts for #102, #103 and #99 are with the lead (not posted).
- **Codex's catch-up review of revisions 8–10 acted on** (5 Oct 2026, revision 11, `7f99e4d`…docs). Codex reviewed `7f944a7..cd3ca07` as one body of work and could not run the Rust tests in its sandbox, so every finding was reproduced here first (all but the Windows one, which needs Windows) and every fix proved by a planted fault: the temporary copy is owner-only (0600) from the moment it exists (it was 0644 while checked); a `meta` shorter than its version, 1–7 bytes left over in an `ilst`, and containers nested where no M4A file has them are refused before saving (they crashed the comparison, were dropped unseen, or — at 1,000 nested `minf` — overflowed **lofty's own save**, which is why that refusal sits before the save); the whole-file walk is linear (50,000 sibling atoms took 109 s; 100,000 now 0.4 s); an error names a copy that could not be deleted; the two permission tests cannot pass by skipping, and a `co64` corruption case is tested; `check-doc-test-counts.sh` compares the stated totals only (`1 4` used to pass) and a new `scripts/test-check-doc-test-counts.sh` that CI runs proves it fails where it must; reading ID3 language frames is held to a 1 MiB budget (410 MiB → under 8 MiB on the reviewer's shapes; revision 12 found it charged text only); Windows named streams written down as lost by a save (#105). Only `crates/meedya-metadata`, the two scripts, `ci.yml` and docs changed; the five protected paths are unchanged since `cd3ca07`. 931 / 1078 tests. The Windows issue is #105.
- **Codex's review of revision 11 acted on** (5 Oct 2026, revision 12, `e59caf4`…docs). Codex reviewed `cd3ca07..0e43b14` — not clean: 2 high, 1 medium, 3 low — and could not run anything in its sandbox, so each finding was reproduced here first and each fix proved by a planted fault: the M4A save's copy lets no access control list in (Linux: its folder's list taken off and the file's own put on, through the handles; macOS: lists only read, by name — new macOS-only dependency `exacl` — so a folder that passes entries on or a file with its own list is refused; any other Unix system: every M4A save refused), keeps the file's group or refuses, and refuses set-user-ID files; a copy moved away mid-save is reported; empty and many-valued ID3 language frames are charged against the budget and capped (a million empty frames: 52 MB → 2.3 MB, refused); the count checker fails on a missing document; the privacy tests run under an explicit 022 mask; the walk test counts real name comparisons and bytes read. Linux behaviour was run in a throwaway container. **Found, not fixed:** on macOS an M4A file on a FAT or exFAT disk cannot be saved (revision 10's identity check; the error now says so) — an issue is drafted for the lead. The five protected paths are unchanged since `0e43b14`. 945 / 1092 tests.

#### Review history of the Rust work on this branch

| Work | Reviewed by | Result |
|---|---|---|
| Revisions 5–7 (`21fa942..7f944a7`) | Codex | 4 findings, plus #102 / #103 — acted on in revision 8 |
| Revision 8 | Stand-in (a fresh Opus agent; Codex out of allowance) | acted on in revision 9 |
| Revision 9 | Stand-in (a fresh Opus agent; Codex out of allowance) | acted on in revision 10 |
| Revisions 8–10 (`7f944a7..cd3ca07`) | **Codex — catch-up review** | not clean: 10 findings and 2 documentation notes — acted on in revision 11 |
| Revision 11 (`cd3ca07..0e43b14`) | Codex | not clean: 6 findings (2 high, 1 medium, 3 low) — acted on in revision 12 |
| Revision 12 (after `0e43b14`) | — | **not yet reviewed** |

Commits after `0e43b14` are not yet reviewed.

#### What happens next (set 5 Oct 2026)

This repository's language-policy work is handed over to its own sessions; nothing more will
be run for it from the MeedyaDL session.

1. **Next: a review of the commits after `0e43b14`** (all of revision 12) — by Codex if it has
   allowance, otherwise by a fresh agent, named in the table above as a stand-in.
2. **The review loop now stops when a round finds no high or medium problems.** Low findings,
   wording points and older faults become GitHub issues, not new rounds.
3. **Still open:** #102 (M4A saves change atoms they were not asked to — the real fix), #103
   (`write_registry_tags` on M4A), #104 (the PHP policy code and a very long language value),
   #105 (Windows named streams), #106 (the copy checker's line-ending advice), #107 (an M4A
   file on a FAT or exFAT disk on macOS can never be saved), #108 (two doc links to private items
   fail `cargo doc` with warnings as errors; older than this work).
4. **Waiting on the maintainer: #109**, whether to keep the macOS-only `exacl` crate. Without it,
   every M4A save on macOS has to be refused.


### 0.1 In one paragraph

All work is on `feature/work-in-progress`, pushed, nothing uncommitted. The most recent
feature is the new **tempo and musical key detection crate** (`meedya-audio-analysis`,
issue #16), built and reviewed by Claude on 2026-09-09 and pushed as `aad49c7`. On
2026-09-23 the owner re-issued the project's working rules; they are now written into
[CLAUDE.md → Standing rules](CLAUDE.md), with a Codex mirror in [`../.OpenAI/`](../.OpenAI/)
and [`../AGENTS.md`](../AGENTS.md). **The next step is the Codex review of the branch**,
which the owner has lined up for 00:08 (the night of 23→24 Sept). The owner may restart the
session before then to update Claude Code — this file is written so that is safe.

### 0.2 Status board

| # | Task | State |
|---|---|---|
| 1 | Branch consolidation, MusicBrainz Solr-10 hardening, issue sweep (2026-09-01) | ✅ Done — details §2–§4, §10 |
| 2 | Five selected fixes #78 #79 #80 #81 #94 + review follow-ups (2026-09-02) | ✅ Done — §11 |
| 3 | Owner commit `bcb7766` (2026-09-02): AcoustID lookups sent by POST (fingerprint no longer in the URL), `wiremock` test server, shared `build_client` with timeouts for providers, `deny.toml` + cargo-deny CI job, doc test-count guard script `scripts/check-doc-test-counts.sh` + CI job | ✅ Landed — **not yet reviewed by anyone other than its author** |
| 4 | `meedya-audio-analysis` crate — tempo + key detection (#16), 9 commits `6ce005a`…`aad49c7` (2026-09-09) | ✅ Built, Claude-reviewed, 2 review faults fixed, docs updated, pushed. #16 still **open** |
| 5 | Standing rules re-issued and recorded (CLAUDE.md, MEMORY.md, `.OpenAI/`, `AGENTS.md`, `DEVICE-RULES.md`) (2026-09-23) | ✅ Done this session |
| 6 | **Codex review of the whole branch** (focus: items 3 and 4), fix → re-review until clean | ⏳ **NEXT** — owner scheduled 00:08 |
| 7 | Thorough documentation pass (all `.md`, `.claude/`, `.OpenAI/`) | ⏳ Queued, after the review loop so docs describe reviewed code |
| 8 | Open follow-up issues from #16's last comment: extra key profiles; better chroma; sampling several windows of long files; validating confidence thresholds on a real library; fix `deny.toml` so local `cargo-deny` accepts it | ⏳ Queued — **not yet opened as issues** (standing task says they must be) |
| 9 | MeedyaDL consumes the tempo/key crate and deletes its 266-line silence-counting estimator | ⏳ Separate work in the MeedyaDL repo |
| 9b | Issues **#76** (HTTP timeouts), **#84** (cargo-deny) and **#71** (doc test-count guard) look fixed by `bcb7766` but are still open. Confirm each against its acceptance criteria during the review, then close individually | ⏳ Queued |
| 10 | Open the single PR for this branch | ⏸ Waits for owner's say-so. Target: `main` (decided 2026-09-23) |
| — | OpenAPI / Swagger UI | ⛔ Not applicable — this is a library with no web API (owner decision 2026-09-01, re-checked 2026-09-23) |

### 0.3 Questions for the owner (asked 2026-09-23)

1. ~~Which branch should the eventual PR go into — `alpha` or `main`?~~ **ANSWERED
   2026-09-23: `main`.** (The re-issued rules had said `alpha`; the owner confirmed `main`,
   matching the 2026-09-01 decision. CI already runs for `main`, so no CI change is needed.
   `alpha`/`beta` stay untouched — they are old markers, 75 commits behind `main`.)
2. **Rule "all on this device"**: a cloud session cannot change the owner's own computer.
   The rule text is ready to paste in [DEVICE-RULES.md](DEVICE-RULES.md) — the owner needs
   to copy it into `~/.claude/CLAUDE.md` and `~/.codex/AGENTS.md` on their Mac.
3. **Codex availability**: this cloud container has no Codex installed and no
   `dev-team-plugins` plugin. The Codex review loop (standing rule 5) has to run where Codex
   is set up — the owner's machine — or the plugin needs adding to this environment.

### 0.4 Measured state (2026-09-23, this container)

All measured on 2026-09-23 at commit `aad49c7` (Rust 1.94.1 in the cloud container; the
owner's Mac uses 1.98.0 — MSRV is 1.82, so both are fine):

| Check | Result |
|---|---|
| `cargo test --workspace --all-features --locked` | **791 passed, 0 failed** |
| `cargo test --workspace --locked` (default features) | **644 passed, 0 failed** |
| `cargo fmt --all -- --check` | clean |
| `cargo clippy --workspace --all-targets --all-features --locked -- -D warnings` | clean |
| `scripts/check-doc-test-counts.sh 644 791` | OK — docs match |
| Workspace crates | 10 |
| `alpha` vs `main` | `alpha` is 75 commits behind `main`, 0 of its own (re-checked with full history) |

Note for cloud sessions: the clone starts **shallow** (partial history), which makes
branch comparisons lie. Run `git fetch --unshallow origin` before comparing branches.

### 0.5 How to resume cold

On the owner's Mac:

```bash
cd "/Users/lance.manasse/Projects/Coding & Development/MWBM Partners Ltd/GitHub/MeedyaSuite/MeedyaSuite-core"
export PATH="$HOME/.cargo/bin:$PATH"
git checkout feature/work-in-progress && git pull
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace --all-features --locked   # compare with §0.4
```

In a cloud session the repo is already cloned at `/home/user/MeedyaSuite-core`; same commands.

Then: check §0.3 for anything still open, and start task 6 (Codex review). Kick-off prompt for Codex:

> Review every commit on `feature/work-in-progress` since `d6f7224` (i.e. `bcb7766` and the
> nine `meedya-audio-analysis` commits). Read `AGENTS.md` and `.claude/MEMORY.md` first —
> several things that look wrong are deliberate. Report real bugs, with a failing case for
> each. Plain English.

---

> **Sections below are the history of how we got here.** They are accurate for their dates;
> where they conflict with §0, §0 wins.

## 1. Ground truth as of 2026-09-02 (superseded by §0.4)

Numbers here were **measured by running cargo**, not copied from docs. Docs across the repo
have historically disagreed (248 / 466 / 653 / 664 all appear somewhere and are all wrong).

| Fact | Value | How verified |
|---|---|---|
| Tests on `main` | **601 passing, 0 failing** | `cargo test --workspace --all-features --locked` |
| Tests on `feature/work-in-progress` | **575 default-feature / 720 `--all-features`, 0 failing** | same command |
| `cargo fmt --all -- --check` | clean on both | run directly |
| `cargo clippy --workspace --all-targets --all-features -- -D warnings` | **clean** (was 4 warnings; fixed, and CI now enforces) | run directly |
| `cargo build --workspace --all-features --locked` | 0 errors | run directly |
| Workspace crates | 9 | `ls crates` |
| Web/HTTP-server/OpenAPI surface | **none** | no axum/actix/warp/rocket/utoipa anywhere; `bindings/` is 2 README stubs |

### Toolchain note (important)

**Rust was not installed on this machine** at session start. Installed via rustup:
`~/.cargo/bin`, stable **1.98.0** (same version MeedyaDL pins). `cargo` is **not on the
default PATH** — every command needs:

```bash
export PATH="$HOME/.cargo/bin:$PATH"
```

CI only triggers on `pull_request`/`push` to `main`, so **a WIP branch gets no CI at all**.
Local verification is the only gate until the PR is opened.

---

## 2. Branch consolidation — COMPLETE

### What was done

Four WIP branches were audited by **full file content** (not commit messages) and
consolidated into a single branch, `feature/work-in-progress`, based on `main`.

| Former branch | Disposition | Evidence |
|---|---|---|
| `claude/branch-audit-musicbrainz-migration-l5h8zh` | merged | ancestor of WIP branch |
| `claude/issue-65-identifier-registry` | merged (was already contained in the above) | ancestor |
| `fix/musicbrainz-lucene-hardening` | merged as **semantic union** | ancestor |
| `feat/60-syllable-schema-and-classifier` | **not merged — nothing to merge** | see below |

All four remote branches were **deleted**. Archive tags were pushed first so no commit
became unreachable:

```
archive/branch-audit-musicbrainz-migration  -> dd3dff5
archive/issue-65-identifier-registry        -> fd2a7c5
archive/musicbrainz-lucene-hardening        -> bc13f21
archive/feat-60-syllable-schema             -> 21a20b3
```

Recover any of them with `git checkout -b <name> archive/<tag>`.

### The critical finding — why a plain merge would have lost work

The two MusicBrainz branches were **divergent siblings, not superset/subset**. Each had
dropped features the other introduced. Taking either side wholesale would have silently
regressed real functionality.

**Only on `fix/musicbrainz-lucene-hardening`** (would have been lost by taking the audit branch):
- 30s reqwest timeout on the MusicBrainz / ISRC / ISWC clients
- `ProviderResult.musicbrainz_id` population
- Genre extraction from MB `genres`/`tags`, highest-vote first (refs #73)
- `album` → `release:"…"` and `year` → `date:NNNN` query-narrowing clauses

**Only on `claude/branch-audit-…`** (would have been lost by taking the fix branch):
- `strip_trailing_bracket_groups()` recall helper
- ISRC normalisation + 12-char validation
- Explicit error when no searchable field is present
- `validate_isrc` ASCII-only fix — a **real panic** on non-ASCII alphanumeric input
- Solr-10 forward-compat response-shape tests
- The entire #65 identifier-types registry

All 21 at-risk features were verified present after the merge by explicit grep audit.
`main` was the weakest baseline of all three (naive `title.replace('"', "")`, no timeout,
no `lucene.rs`).

### `lucene.rs` — API unified

The branches exposed **incompatible public APIs** for the same module:
`lucene_escape`/`lucene_phrase_clause` vs `escape_lucene`/`quote_phrase`. Neither had
shipped in a release (the module doesn't exist on `main`), so they were unified on one
correct API. The distinction now reflects **actual Lucene semantics**, which both branches
had conflated:

| Helper | Escapes | Use for |
|---|---|---|
| `escape_lucene(v)` | all 19 Lucene specials | **bare / unquoted** terms |
| `quote_phrase(v)` | only `\` and `"` | **inside a quoted phrase** |
| `phrase_clause(f, v)` | delegates to `quote_phrase` | a whole `field:"value"` clause |

Inside a quoted phrase Lucene treats `( ) : + - ?` as literal text — escaping them there
would make the backslashes part of the searched string. Outside a phrase they are
operators and must be escaped. The MusicBrainz docs' own `AC/DC` example escapes the
slash for exactly this reason.

Exported from `meedya-providers`: `pub use lucene::{escape_lucene, phrase_clause, quote_phrase};`

### `feat/60` — fully accounted for, nothing lost

Its feature work (#60) landed via PR #62; its agent configs via PR #67. Its only *additive*
unique content was `.claude/settings.local.json` — machine-local Claude Code permission
grants containing absolute `/Users/...` paths, which must never be committed. That file is
now in `.gitignore`. The branch also carried a **deletion** of `.github/workflows/lint.yml`,
deliberately **not** taken: that workflow is the actionlint CI added later by PR #64, and
the branch simply predates it.

### `alpha` / `beta` — NOT touched

Both are **ancestors of `main`** (75 commits behind, zero unique commits) — effectively
stale release pointers. They were outside the audit scope and have been left alone.

> **Open recommendation for the owner**: fast-forward `alpha` and `beta` to `main`, or
> delete them, so they stop reading as live branches. Not done — needs an explicit call.

---

## 3. Decisions taken by the owner this session

| Question | Decision |
|---|---|
| PR target for the consolidated branch | **`main`** |
| Scope of MusicBrainz code changes | **This repo only** — no code changes in MeedyaDL |
| GitHub issues for the MeedyaDL→core MusicBrainz migration | **Log in BOTH repos** (revised mid-session; supersedes the earlier "core only, no MeedyaDL issues") |
| OpenAPI / Swagger UI | **Skip** — no web surface exists in this workspace |
| PR strategy | **One branch, one eventual PR.** No PR stacking. |

---

## 4. MusicBrainz Solr 10 migration (2026-11-30)

Source: <https://blog.metabrainz.org/2026/08/31/search-upgrades-nov-30-2026/>

### Ticket inventory

**Breaking**: SEARCH-444 (relation-list in area/URL JSON), SEARCH-642 (drop `id` for
cdstub/tag), SEARCH-666 (release `quality`: names replace numeric IDs), SEARCH-752
(relationships lose the redundant `target` property), SEARCH-764 (Solr 9 → 10).

**New/changed**: SEARCH-680 (genre annotations in annotation search), SEARCH-681 (new
"Genre" search target type), SEARCH-751 + SEARCH-753 (`target-type` added to relationships
in event/work/area/URL JSON).

**Non-breaking**: SEARCH-452 (index all URL relationships), SEARCH-646 (exact-match
priority for tag search), SEARCH-677 (disambiguation for event places / work recordings).

### Our exposure (verified by reading code, not inferred)

- `crates/meedya-providers/src/providers/iswc.rs` **does parse `relations`** (`MbRelation`)
  → in the SEARCH-752/751/753 blast radius. It reads `type` and the entity-specific
  `artist` object and **never reads `target`**, so it is already forward-compatible. A
  forward-compat test for the new relation shape is present.
- `musicbrainz.rs` / `isrc.rs` use the **search** endpoint, which does not return
  relationships → not exposed to SEARCH-752.
- We do **not** read release `quality` (SEARCH-666) or cdstub/tag `id` (SEARCH-642).
- Forward-compat response-shape tests exist for `musicbrainz.rs` and `isrc.rs`, asserting
  that Solr-10-shaped noise (`target-type`, string `quality`, `release-group`, `genres`)
  parses identically.

### RESOLVED: ISWC query form (was "deliberately unresolved")

Settled by **live probing** `musicbrainz.org/ws/2/` on 2026-09-01, since MusicBrainz
documents the indexed form for neither identifier:

| Field | Query form | Live result |
|---|---|---|
| ISRC | `isrc:GBAYE0601498` (compact) | **matches** |
| ISRC | `isrc:GB-AYE-06-01498` (hyphenated) | 0 results |
| ISWC | `iswc:"T-304.031.869-8"` (dotted display form) | **matches** |
| ISWC | `iswc:T3040318698` (compact) | 0 results |
| ISWC | `iswc:"T-304031869-8"` (hyphen-only) | **parse error** |

This caught a real bug: **both** prior branches were wrong about ISWC, and the
consolidation had inherited the audit branch's hyphen-only form — a parse error in
production. `format_iswc_dotted` now reformats to the stored display form; all three input
forms converge on the working query, verified end-to-end live.

ISRC and ISWC are therefore **deliberately asymmetric**, because MusicBrainz indexes them
asymmetrically. Evidence is recorded in `docs/API.md`, `.claude/HISTORY.md`, and as a
comment on issue #69 with the post-cutover re-check list.

### Solr-10 ticket audit — only one ticket affects us

**SEARCH-764** (Solr 9→10) affects us, and only indirectly: the risk is our own query
construction under a stricter parser, not any response change. Verified **not** applicable:
SEARCH-444, -642, -666, -752, -751, -753, -680, -681, -452, -646, -677 — we never call the
area/url/cdstub/tag/annotation endpoints, never read relationship `target` or release
`quality`, and no response struct uses `deny_unknown_fields`.

Solr 10's upgrade notes document no query-parser changes visible to API clients, so **one
conservative code path is valid on both sides of the cutover**. No runtime switching is
needed — or possible: there is no version-negotiation header, parameter, or response field.

> **Fetch note**: `tickets.metabrainz.org` HTML is behind Anubis anti-bot protection. The
> JIRA REST API works: `https://tickets.metabrainz.org/rest/api/2/issue/SEARCH-<n>`.

---

## 5. Incidental findings (real, verified, not yet fixed)

These were found while reading the code and are **not** covered by the consolidation:

1. ~~**`rate_limiter.rs` is dead code.**~~ **Fixed by #94** — `ProviderRateLimiter` is now
   wired across all 13 providers (see §11). No longer outstanding.

2. **Likely fixed by `bcb7766`** (shared `build_client` with timeouts; #76 still open — verify then close).
   Original finding: **10+ providers have no HTTP timeout.** These use bare `Client::new()`:
   `tmdb`, `spotify`, `deezer`, `omdb`, `apple_music`, `itunes_store`, `apple_tv`,
   `apple_podcasts`, `thetvdb`, `eidr`. Issue #15 covers only AcoustID — the gap is
   workspace-wide. (`musicbrainz`, `isrc`, `iswc` now have 30s timeouts via this merge.)

3. **`firstreleasedate` exists as a MusicBrainz recording search field** — "the release
   date of the earliest release including this recording". Directly relevant to issue #74
   (earliest-dated release selection); we currently use `date`.

4. ~~**Pre-existing build warning**: unused import `MEEDYA_NAMESPACE` at
   `crates/meedya-tags-extended/src/mik.rs:43`.~~ **Fixed by #93** — the clippy-enforcement
   pass scoped the import to `#[cfg(test)]`, where it's actually used. No longer outstanding.

---

## 6. MeedyaDL ↔ core MusicBrainz consolidation (owner-requested, issues in both repos)

**Intent**: the MusicBrainz *lookup mechanism* becomes central in MeedyaSuite-core so every
Meedya app shares one implementation. App-specific workflow stays in the app.

**Core cannot absorb MeedyaDL today.** Verified capability gap:

| MeedyaDL needs | Core status |
|---|---|
| `/recording?query=isrc:…` search | present (only overlap) |
| `/recording/{id}?inc=url-rels+recording-rels` entity lookup | **absent** — `lookup()` not overridden, returns `NotSupported` |
| Relationship parsing → external/video URLs | **absent** in `musicbrainz.rs` |
| URL search (`url:"…"` exact + `url:*tail` wildcard) | **absent** |
| Platform URL classification | **absent** |
| Rate limiting | present but **not wired** (see §5.1) |

MeedyaDL has made **no** Solr-10 changes (no such commits) and builds queries by raw
interpolation at `musicbrainz_service.rs:124`, `:533`, `:578`. It *does* already read
`target-type` at `:809`, so its relation parsing is forward-compatible.

**Recommended sequence** (do not skip step 2):
1. ✅ Consolidate + harden core's MB *search* path — done this session.
2. Grow core: `lookup()` with `inc=` includes, URL search, a `target-type`-first relation
   model that tolerates the legacy shape, wire the rate limiter. **No MeedyaDL change.**
3. Oct–Nov, pre-cutover: MeedyaDL swaps `musicbrainz_service.rs` *internals* to delegate to
   core, keeping its public fn signatures as a thin adapter.
4. Post-2026-11-30: validate against live Solr 10 (issue #69).

**Must NOT move into core** (app-specific, violates CLAUDE.md principle #4):
`rewrite_apple_music_storefront`, activity-log emission, progress staging.

---

## 6b. Documentation contract — repaired 2026-09-02

`docs/API.md` had drifted badly: **12 documented signatures did not exist as written**,
including `MetadataProvider::search` (documented returning `Result<ProviderResult, _>`; it
returns `Result<Vec<…>, _>`) and `LyricsProvider::fetch` (documented returning `Option`;
not-found is an `Err`). A partner app coding against the published spec would not have
compiled. Two whole public surfaces were undocumented — `meedya_metadata::template` and the
fact that Chromaprint generation sits behind a **non-default** cargo feature.

All fixed in `68a638d`, and every markdown relative link in the repo now resolves.

> **The lesson, for next session**: CLAUDE.md's standing task already said to keep API.md in
> sync, and it drifted anyway, because nothing enforced it. Evidence added to **#30**, with
> a suggestion: `cargo public-api` diffing catches *undocumented changes*, but most of these
> were wrong from the start. A check that extracts the ```rust``` blocks from API.md and
> compiles them as doctests would turn "the spec compiles" into a CI-enforced property.

---

## 7. Status board (as of 2026-09-02 — superseded by §0.2)

| Task | State |
|---|---|
| Branch audit + consolidation | ✅ Complete — merged, pushed, old branches deleted, archive tags pushed |
| `feat/60` accounted for | ✅ Complete — gitignore commit |
| MusicBrainz Solr-10 hardening (search path) | ✅ Landed via consolidation |
| MusicBrainz Solr-10 audit | ✅ Complete — only SEARCH-764 applies; ISWC form fixed |
| MSRV declared (`rust-version = "1.82"`) | ✅ Complete — workspace + all 9 crates |
| GitHub issue sweep (62 issues verified vs code) | ✅ Complete — 7 closed, 13 updated, 12 relabelled |
| Documentation sweep | ✅ Complete — README, CLAUDE.md, CONTEXT.md, API.md, HISTORY.md |
| MeedyaDL + core migration issues (both repos) | ✅ Complete — core #75, MeedyaDL #1119 |
| New-work proposals | ✅ Complete — 18 proposals, issues #78–#94 opened |
| Clippy clean + enforcing in CI | ✅ Complete — 4 warnings fixed (not suppressed), #93 closed |
| Claude MEMORY.md / CLAUDE.md / CONTEXT.md / HISTORY.md | ✅ Complete |
| OpenAPI / Swagger | ⛔ N/A by owner decision — no web surface |

---

## 8. Commits on `feature/work-in-progress` (beyond `main`)

```
b201de6 docs: sync all documentation to measured reality after consolidation
05bc5b4 fix(meedya-providers): query ISWC in MusicBrainz's dotted display form
7e3692c docs(api): document unified lucene API + measured test counts
795ad77 docs(claude): add HANDOFF.md session-resumption document
c84a003 chore(git): ignore .claude/settings.local.json
5dc94ce merge: consolidate fix/musicbrainz-lucene-hardening (semantic union)
d15102c merge: consolidate claude/branch-audit-musicbrainz-migration into work-in-progress
dd3dff5 docs(context): fix stale --all-features test count (653 -> 664) in build snippet
ee53944 feat(meedya-providers): strip trailing (…)/[…] before MusicBrainz phrase query
8836967 fix(meedya-providers): prevent validate_isrc panic on non-ASCII alphanumeric input
bc13f21 feat(providers): populate ProviderResult.genre from MusicBrainz results
2d847b0 feat(providers): add request timeouts, populate musicbrainz_id, album/year in MB query
a7354d3 fix(providers): Lucene-escape & phrase-quote MusicBrainz search queries
97ba626 feat(meedya-providers): harden MusicBrainz search queries for the Solr 9->10 upgrade
f72e79a fix(meedya-metadata): complete #65 — reserve GRid/ICPN, per-scheme normalisation
fd2a7c5 feat(metadata): identifier-types registry + CommonTag expansion (#65)
```

---

## 9. If you are resuming cold (2026-09-02 version — use §0.5)

```bash
cd "/Users/lance.manasse/Projects/Coding & Development/MWBM Partners Ltd/GitHub/MeedyaSuite/MeedyaSuite-core"
export PATH="$HOME/.cargo/bin:$PATH"
git checkout feature/work-in-progress && git pull
cargo test --workspace --all-features --locked   # expect 720 passing, 0 failing
```

Then read §7 for what is outstanding.

---

## 10. Issue state after the 2026-09-01 verification sweep

All 62 issues (open + closed) were checked against **actual file contents**, not commit
messages or docs.

**Closed as verified-complete** (7): #6 (bundled `tags.toml`), #7 (duplicate of #2), #8
(config-driven registry), #9 (codec detection), #13 (`extract_json_value` hardening), #14
(credential storage — all four fixes present; the file moved to `meedya-providers`), #15
(AcoustID timeout).

**Updated with corrected state** (13): #2, #4, #5, #11, #17, #45, #52, #53, #61, #68, #69,
#73, #74. **Relabelled** (12). **No closed issue needed reopening** — 21 were spot-verified
as genuinely done.

### New issues opened this session

| # | Subject |
|---|---|
| #75 | Core absorbs the shared MusicBrainz lookup mechanism (**blocks** MeedyaDL#1119) |
| #76 | 11 HTTP clients with no timeout (workspace gap left by #15) |
| #77 | Three divergent copies of ISRC normalisation |
| #78–#94 | The 18 ranked review proposals (rank 4 folded into #76) |
| MeedyaDL#1119 | MeedyaDL delegates its MusicBrainz service to core |

> **Correction on #76**: its original body listed `meedya-lyrics/lrclib.rs` as already
> covered. That was an *inference* from it using `Client::builder()` rather than a reading —
> it has **no** timeout. Corrected in a comment; the real count is 11, not 10.

---

## 11. COMPLETE — five fixes (#78, #79, #80, #81, #94)

Owner selected these on 2026-09-01; all five landed as separate commits on
`feature/work-in-progress` and all five issues are closed.

| Issue | Subject | Commit |
|---|---|---|
| #78 | year byte-slice panic in 11 provider parsers | `eb70ddd` |
| #79 | insert-then-unwrap panic on unsupported tag type | `bce3c6c` |
| #81 | ReplayGain subprocess unbounded + orphaned child | `e3a1026` |
| #80 | API keys leaked via reqwest error `Display` | `125011f` |
| #94 | rate limiter wired to nothing | `1639e7a` |

Measured after all five (plus review follow-ups): **575** default-features / **720** `--all-features`, 0 failing.
fmt clean; clippy clean under the enforcing CI invocation.

### Corrections to the issue premises found during implementation

Three of the five issue bodies were wrong in ways that changed the fix. Recorded here
because the issue body is the spec:

- **#79** — blast radius is wider and non-uniform. Untagged MP4/Ogg/WavPack **panic**;
  untagged FLAC/APE/MPC do **not** panic but write into a read-only Id3v2 tag and fail later
  at save. And **no new error variant was needed**, contrary to the issue — using
  `primary_tag_type()` removes the fallible path entirely.
- **#81** — the issue cites `meedya-codecs`' ffprobe/mediainfo as the correct counter-pattern.
  **They were also broken**: `tokio::time::timeout` around `Command::output()` does *not*
  kill the child without `kill_on_drop`, so both leaked a runaway process on every timeout.
  Fixed there too.
- **#80** — only **3** capture points were actually vulnerable (tmdb, omdb, acoustid — all
  query-param secrets). spotify/thetvdb/eidr use header auth and were never exposed;
  meedya-db uses a header; LRCLIB has no secret.
- **#78** — no corrections. A workspace-wide sweep found **zero** further instances of the
  byte-slice bug class. Near-miss worth remembering: `meedya-metadata/src/writer.rs:142` is
  safe *only* because it uses `to_ascii_lowercase` (byte-length-preserving); `to_lowercase`
  there would reintroduce the bug.

### Two non-obvious design points in #94 — do not "simplify" these away

1. **Limiters are keyed by HOST BUDGET, not provider name.** `musicbrainz.org` is shared by
   musicbrainz+isrc+iswc; `itunes.apple.com` by apple_music+apple_tv+itunes_store+
   apple_podcasts. Per-provider-name limiters would give the four Apple providers 4× Apple's
   per-IP allowance while looking correct. Pinned by tests.
2. **MusicBrainz uses `per_second(1)`, not `per_minute(60)`.** governor's per-minute quota
   permits an immediate 60-request burst — exactly what MusicBrainz forbids, and it answers
   bursts with 503s. `per_minute_burst_capacity_equals_rpm` documents the trap.

Defaults live in a process-global `OnceLock` table so limiters are shared **across provider
instances** — a per-instance limiter is useless when batch apps construct providers per task.

Follow-up filed: **#95** — governor's default clock breaks `wasm32`, which now matters
because the limiter is load-bearing. Blocks #29.

---

## 12. Originally proposed ranking — all five since implemented, see §11

This section originally read "Nothing here has been implemented — these are proposals,"
ranked by value-for-effort. That is now **stale and contradicts §11**: all five (issues #78,
#79, #80, #81 and #94) landed as separate commits and are closed. Kept only as a historical
record of the original ranking rationale; do not treat anything below as outstanding.

1. **#78** — `d[..4.min(d.len())]` year extraction panics on multi-byte UTF-8 dates, in
   **11 provider parsers**. Same bug class as the `validate_isrc` panic already fixed. `S`
2. **#79** — insert-then-`unwrap()` panics when lofty silently refuses an unsupported tag
   type. Tagging a freshly-downloaded untagged M4A is a first-class MeedyaSuite flow. `S`
3. **#80** — API keys leak into error text: `reqwest`'s `Display` appends the full URL
   including secret query params, so keys reach logs and bug reports. `S`
4. **#81** — ReplayGain's FFmpeg subprocess has no timeout; one bad file freezes an album
   scan. `S`
5. **#94** — `rate_limiter.rs` is fully built and wired to **nothing**. First real batch run
   risks getting partner apps throttled or banned. `M`

Full ranked list with evidence is in each issue body (all now closed).
