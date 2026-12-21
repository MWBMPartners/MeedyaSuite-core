# D-028 · A file detail that cannot be carried over is reported, not refused

- **Date:** 2026-11-30
- **Question:** what if a replacement cannot keep a file detail?
- **Answer:** save and report.
- **Rules out:** refusing the save; saying nothing.
- **Implemented in:** `SaveWarning::DetailNotKept` in `src/safe_save.rs`.
- **Issue:** #125 (and #115)
- **Supersedes:** nothing.
