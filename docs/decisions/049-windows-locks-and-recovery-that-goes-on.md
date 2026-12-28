# D-049 · Windows locks leave content readable; a set is never split; recovery goes on past a failed record

- **Date:** 2026-12-21
- **Question:** real Windows runs of the new tests showed locks and sharing modes that stop other handles reading; the Opus review of PR #156 found places where a failed swap, a promote or a recovery could lose or strand the only copy. How are they closed?
- **Answer:** applied from the owner's principles, not an owner answer; the owner may overrule.
  - A lock file is locked on one byte far beyond its content (`fsx::try_lock_file`), so on Windows (where locks are mandatory) the owner note stays readable; elsewhere it is the same whole-file advisory lock.
  - A new-file placeholder on Windows is opened so that nothing else may open it; that is its lock. Others cannot write to it or rename over it, which is the point.
  - A swap that stopped part-way and left its own record keeps the held original and the hold's record; start-up recovery never undoes or removes a hold while a save that rests on it is unfinished.
  - A hold by copy is recorded before the copy is made; recovery undoes a recorded hold whose copy never appeared.
  - `recover_all` goes on past a record it cannot deal with, lists it (`RecoveryReport::errors`), and `has_recovered` stays false until none is left.
  - A publish that failed with nothing changed leaves no record that would fail at every start.
  - `promote_numbered` never leaves a set split: if a side file fails after the media file was promoted, every promotion is undone (never overwriting); what cannot be undone is reported as `LeftWhy::SetSplit`.
  - `HoldError`s that say where the original is kept stay structured (`PublishError::OriginalHeld`, `SkipReason::OriginalHeld`).
  - Windows extra data streams come with the copy (`CopyFileExW`), so no code of ours copies them; the macOS access list is read with `exacl` instead of raw calls.
- **Rules out:** a mandatory lock over a file whose content others must read; removing a hold on a guess; stopping recovery at the first fault; a set promoted in part.
- **Implemented in:** `src/fsx.rs`, `src/fsx/windows.rs`, `src/leftovers.rs`, `src/publish/{hold,recover,reserve,one,set,promote}.rs`, `src/safe_save.rs`, `src/replace.rs`.
- **Supersedes:** nothing.
- **Superseded in part by:** D-050 (the "never split" and "`has_recovered` stays false" lines).
- **Builds on:** D-036, D-037, D-039 and D-043. **Issue:** #125
