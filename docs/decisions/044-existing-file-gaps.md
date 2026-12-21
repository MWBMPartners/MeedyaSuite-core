# D-044 · Saving an existing file: cloud-only, space, no-lock drives, stricter settings, creation date

- **Date:** 2026-12-21
- **Question:** how are the remaining gaps of saving an existing file closed (rules G3, G5, L5, A14)?
- **Answer:** applied from the plan (step 12) and the owner's principles. **Not an owner answer; the owner may overrule.**
  - A cloud-only file is refused before it is opened (`SaveError::CloudOnly`) unless `SaveSettings.open_cloud_only` is on; that changes nothing else.
  - Before copying, free space is checked against the file's size plus 1 MiB; too little stops the save (`NotEnoughSpace`, remembered for a later run). A drive that cannot say what is free goes ahead.
  - A drive that can neither count a file's names nor lock files leaves the file unchanged (`CannotCountOrLock`).
  - `refuse_unknown_link_count` and `refuse_without_locks` (both off) can only make saving stricter; there is no way to relax a rule.
  - `SaveSettings.warned` (`WarnedStore`) lets the app remember warnings between runs.
  - The creation date is carried to the copy on macOS and Windows; Windows extra data streams are copied; what cannot be carried over is a `DetailNotKept` warning.
  - A macOS alias is recognised and refused (`IsAlias`), never written. **Following the alias to its target is not built**: it needs the system's alias-resolving call, which the library does not use yet. Open for the owner.
  - `rtng` and track totals are not touched: they wait for real files (D-029).
- **Rules out:** opening a cloud-only file to see what it is; relaxing a rule by a setting.
- **Implemented in:** `src/safe_save.rs`, `src/save_settings.rs`, `src/fault.rs`, `src/fsx.rs`, `src/gap_tests.rs`.
- **Supersedes:** nothing. **Issue:** #125
- **Superseded in part by:** D-047 (a macOS alias is now followed, not refused; the rest of this decision stands).
