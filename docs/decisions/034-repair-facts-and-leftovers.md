# D-034 · A repair is never locked out, and any change to the file counts

- **Date:** 2026-12-01
- **Question:** what do review findings on replacing a damaged file (D-033) settle, before an app stores a file's facts?
- **Answer:** applied from principles under D-031; not a separate answer from the owner. (1) A copy whose lock file is there, unmarked and held by nobody was left by a save that ended before anything was recorded: it no longer stops saves of a file with several names. Nothing is deleted, and anything unclear still stops them. (2) A file's facts include its change time (Unix `ctime`, Windows `ChangeTime`); where no change cannot be shown, the file counts as changed, so a drive that gives no change time is never repaired, and the app's own rename or retag after taking the facts refuses the repair. (3) A detail is reported as not kept where the old file had it and that is cheap to tell; the Windows access list is not looked into and is reported every time.
- **Rules out:** a crash during a repair locking a file out of later saves; replacing on length, modification time and identity alone; deleting a left-over copy in order to save.
- **Implemented in:** `src/leftovers.rs`, `src/replace.rs`, `src/safe_save.rs`; [docs/tags.md](../tags.md#replacing-a-damaged-file).
- **Issue:** #125
- **Supersedes in part:** D-033 (that a left-over copy stops later saves of a file with several names, and which facts are compared).
