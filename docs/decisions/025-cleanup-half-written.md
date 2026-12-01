# D-025 · Clean-up may delete a half-written copy of an intact file

- **Date:** 2026-11-30
- **Question:** which left-over temporary files may be deleted, and where is looked?
- **Answer:** a half-written temporary whose original is intact may be deleted; anything that might be the only good copy is kept. Clean-up covers nested folders.
- **Rules out:** deleting a whole copy that differs from its file; deleting a copy of a damaged file.
- **Implemented in:** `src/leftovers.rs`, `src/audio_check.rs`. A whole copy holding the same audio as its intact file is also deleted, since nothing is lost.
- **Issue:** #115
- **Supersedes:** in part D-017 (never removing the last remaining name of any content, and only the named folders themselves).
