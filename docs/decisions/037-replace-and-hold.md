# D-037 · A replaced original is held first, and the replacement never overwrites

- **Date:** 2026-12-21
- **Question:** how is an existing file replaced by a new, checked one without risk?
- **Answer:** applied from the plan (§3 step 7) and the standard (K1-K8, L4), not decided by the owner. The original is moved to a per-drive hold folder (hard link, else rename, else a checked copy when on another drive) before the new file is published without overwriting. If the name is taken meanwhile, everything is kept and reported. Hold files are named `<id>-<original name>`, recorded with a SHA-256 fingerprint of the new file, and a hold inside a synced library is marked not to sync. A hold's extra name counts in the link count so the multi-name save still works. A shortcut is replaced only with overwriting on and is held by renaming. Cloud-only files are not opened unless allowed. Windows and cloud-only paths are NOT RUN.
- **Rules out:** overwriting in place; replacing with no hold; deleting the original to make room; opening a cloud-only file silently.
- **Implemented in:** `src/publish/hold.rs`, `src/safe_save.rs`, `src/hard_links.rs`
- **Issue:** #125
