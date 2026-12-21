# D-030 · Saving without settings refuses drives that need two steps

- **Date:** 2026-11-30
- **Question:** may the save forms without settings refuse files on drives without a one-step swap?
- **Answer:** yes.
- **Rules out:** two-step saving without a record store.
- **Implemented in:** `src/hard_links.rs` (`NoRecordStore`).
- **Issue:** #125 (and #115)
- **Supersedes:** nothing.
