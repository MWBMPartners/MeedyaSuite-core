# D-015 · No file is ever edited in place, whatever its names

- **Date:** 2026-11-30
- **Question:** how is a file with several names (hard links) saved?
- **Answer:** an existing file's content is never edited, and no backup copy is made. The new copy is made and verified beside the file. All other names are found by file identity in the folders the app supplies; only if the number found equals the file's number of names is a temporary hard link to the new file made beside each, and renamed over it after checking that the name and the original have not changed. Otherwise nothing changes and the counts are reported. A record in the app's store lets the next run finish after a crash; without a matching record nothing is changed. A part-way failure is finished or undone by linking to the old content while it exists; a name is never lost.
- **Rules out:** writing into an existing file; keeping backups; updating only some names; breaking links; searching folders the app did not name.
- **Implemented in:** `src/safe_save.rs`, `src/hard_links.rs`; `docs/tags.md` (How saving works). A part-way failure is undone first, and finished from the record only if undoing fails or the process died.
- **Issue:** #115
- **Supersedes:** D-008, and an answer given earlier the same day (save in place with a temporary backup copy and restore it on failure), which was replaced before it was built.
- **Superseded in part by:** D-022
