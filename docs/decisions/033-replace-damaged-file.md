# D-033 · A damaged download is replaced by a checked copy, and not held

- **Date:** 2026-12-01
- **Question:** may MeedyaDL, by itself, put a good copy in the place of a download that failed its check, without keeping the damaged file?
- **Answer:** yes (the maintainer, 1 December 2026, recorded on #125). MeedyaDL downloads that one item into a private folder, checks it fully and swaps the good copy into the damaged file's place, even when Overwrite Existing Files is off and without holding the damaged file, only when nothing else has changed the file since MeedyaDL saved it. A setting, on by default, can switch repair off. The first alpha release waits for this. Core's part is `replace_with_checked`.
- **Rules out:** replacing a file whose length, modification time or identity is not what was noted when it was checked; replacing without a checked new copy; using this for a good file, or for any replacement that must hold the old one. It does not change D-024: the last good copy is never deleted, and no file is edited in place.
- **Implemented in:** `crates/meedya-metadata/src/replace.rs`; described in [docs/tags.md](../tags.md#replacing-a-damaged-file). The download, the full check, the setting and the records are the app's. Settled here from the principles: a crash can leave a whole copy that clean-up keeps, which for a file with several names stops later saves of it until it is removed.
- **Issue:** #125
- **Supersedes:** nothing.
- **Superseded in part by:** D-034
