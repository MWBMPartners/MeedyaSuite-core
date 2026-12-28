# D-050 · Undoing a promoted set is honest about several-name originals; recovery counts as called even with a record left

- **Date:** 2026-12-21
- **Question:** the Opus re-review of the fixes for D-049 found that "a set is never split" was not true for an original with several names, that a hold on another drive could not be undone, and that `has_recovered` stayed false while one bad record remained (so the debug check in `publish_one` would stop every publish).
- **Answer:** applied from the owner's principles, not an owner answer; the owner may overrule.
  - Undoing a promotion puts back the held original by copy when the hold is on another drive (compared, never overwriting). A failure only to remove the hold's record is reported as rolled back, with a note, not as a split set.
  - An original that had several names cannot be put back whole (only one name is recorded). It is NOT undone: it stays promoted and is reported as `SetSplit` with the reason and where the original is kept. The full fix is #158.
  - `has_recovered` is true once `recover_all` has been called and finished; a record it could not settle is in the report, not in the flag.
  - A hold copy made on another drive that stopped half-way is removed when recovery undoes the hold.
  - A lock is released explicitly (`fsx::unlock_file`) before its handle is closed, because Windows frees it at an undefined time otherwise.
- **Rules out:** putting back one name of several; a debug check that fails every publish while a record stays; leaving half-made copies on a drive no clean-up looks at.
- **Implemented in:** `src/publish/{promote,recover,hold,reserve,one}.rs`, `src/leftovers.rs`, `src/fsx.rs`, `src/fsx/windows.rs`.
- **Supersedes:** D-049 in part (its "never split" and "`has_recovered` stays false" lines). **Issue:** #125, #158
