# D-022 · Drives that can do less are saved with a warning

- **Date:** 2026-11-30
- **Question:** what about a drive that cannot report a file's number of names, or cannot swap a file in one step?
- **Answer:** name count unknown: save and report a warning, once per drive. No one-step swap: allowed by default with a warning, using a two-step method that never edits in place and never leaves the user without a good copy, with crash recovery. The fixed rule is: one step wherever the drive can; otherwise two steps that never lose a good copy.
- **Rules out:** using two steps where one works; two steps without recovery.
- **Implemented in:** `src/hard_links.rs`, `src/safe_save.rs`, `SaveWarning`.
- **Issue:** #115
- **Supersedes:** in part D-015 (the publish always being one step).
- **Superseded in part by:** D-026
