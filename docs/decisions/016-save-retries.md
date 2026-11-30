# D-016 · Which failed saves are tried again

- **Date:** 2026-11-30
- **Question:** what happens after a save fails?
- **Answer:** failures are sorted. Temporary (file in use, sharing violation, drive or network dropped, file changed by another program): retried at once, 2 more times by default, then remembered for the next run, 3 runs by default; both configurable. Permanent (damaged, unsupported layout, read-only, permission): no retry, reported once. Not enough space: no immediate retry, remembered. Not all names found: not retried in the same run, remembered within the same limit. The library provides the pending record and the logic; the app stores it and supplies the settings. The original stays as it was, and a final failure is a distinct result the app can show as a warning.
- **Rules out:** endless retries; retrying permanent failures; the library keeping its own store.
- **Implemented in:** `src/save_settings.rs`.
- **Issue:** #115
- **Supersedes:** nothing.
