# D-046 · The master list keeps the existing `Composer` and `Genre` spellings

- **Date:** 2026-12-21
- **Question:** the code wrote the plain MP4 labels `COMPOSER` and `GENRE`, but the master tag list already has `Composer` and `Genre`. The list's own rule forbids two names that differ only in capitals. Which spelling should the list use?
- **Answer:** decided by the owner on 21 December 2026: keep the existing `Composer` and `Genre`.
- **Rules out:** listing `COMPOSER` or `GENRE`; two spellings of one label; losing a value held under an older spelling.
- **What changes:** `itunes_atom_name` now gives `Composer` and `Genre`. Reading still recognises a plain `COMPOSER` or `GENRE` atom in older files (capitals ignored), when the standard atom gives nothing. Saving a new Composer or Genre value moves it to the listed spelling and removes the old-spelling atom; nothing is touched when no such value is saved. `LEFT_FOR_NOW` is removed from the guard, so it covers every name.
- **Implemented in:** `crates/meedya-metadata/src/common_tags.rs`, `src/tag_io.rs`, `tests/registry_guard.rs`.
- **Supersedes:** the open question in D-041 ("Left out, and why").
- **Issue:** #125
