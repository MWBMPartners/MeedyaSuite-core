# D-026 · On a drive that cannot lock files, only single-name files are saved

- **Date:** 2026-11-30
- **Question:** what happens on a drive that cannot lock files?
- **Answer:** save and warn; but a file with several names is left unchanged and reported.
- **Rules out:** changing several names without a lock; refusing single-name files.
- **Implemented in:** `src/safe_save.rs`, `src/hard_links.rs`, `src/lock.rs`.
- **Issue:** #125 (and #115)
- **Supersedes:** in part D-022 (the drive limits that are saved with a warning).
