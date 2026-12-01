# D-021 · Standard atoms another party set are kept

- **Date:** 2026-11-30
- **Question:** when a file already has a standard atom, is it replaced?
- **Answer:** kept by default, with a setting to replace it.
- **Rules out:** replacing by default, the album artist included.
- **Implemented in:** `StandardAtoms` in `src/writer.rs`.
- **Issue:** #115
- **Supersedes:** in part D-003 (the writer setting the album artist over what was there) and D-013.
