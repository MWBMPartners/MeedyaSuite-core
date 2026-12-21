# D-024 · Three saving rules can never be switched off

- **Date:** 2026-11-30
- **Question:** which saving rules may an app or user change?
- **Answer:** never switchable: no editing in place; one-step publish wherever the drive can, otherwise two steps that never lose a good copy; never delete the last good copy.
- **Rules out:** any setting that turns one of these off.
- **Implemented in:** `src/safe_save.rs`, `src/hard_links.rs`, `src/leftovers.rs`.
- **Issue:** #115
- **Supersedes:** nothing.
