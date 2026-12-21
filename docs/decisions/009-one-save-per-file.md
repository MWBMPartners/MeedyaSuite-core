# D-009 · One save per file

- **Date:** 2026-11-30
- **Question:** each safe save copies the whole file. How should apps with many changes save?
- **Answer:** MeedyaDL will later gather its tag changes so each file is saved once where possible; the library lets an app apply many changes in one save and says how.
- **Rules out:** an API that forces a save per change.
- **Implemented in:** `edit_tags` in `src/migration.rs`; `docs/tags.md`.
- **Issue:** #115
- **Supersedes:** nothing.
