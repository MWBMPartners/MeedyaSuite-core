# D-039 · A numbered set that later passes replaces the originals, with its side files

- **Date:** 2026-12-21
- **Question:** what happens to a numbered copy after a later check passes?
- **Answer:** applied from the plan (§3 step 9) and the standard (B5, C2), not decided by the owner. With overwriting still on and a pass, each numbered file replaces its original through the same hold route (or simply takes the name if the original is gone). Overwriting off or no pass changes nothing. If the media file is not promoted, its side files stay numbered, so a set is never split.
- **Rules out:** promoting without a pass; splitting a set across two names.
- **Implemented in:** `src/publish/promote.rs`
- **Issue:** #125
