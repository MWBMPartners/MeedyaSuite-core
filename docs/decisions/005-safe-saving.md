# D-005 · Safe saving

- **Date:** 2026-11-30
- **Question:** how is a file saved so that nothing is lost if saving fails?
- **Answer:** write to a temporary copy beside the file, confirm the result by reading it back, then swap it in atomically. A crash at any point leaves the original intact. Preserve permissions and timestamps sensibly, remove the copy on failure, and say clearly when there is not enough disk space, leaving the file untouched.
- **Rules out:** changing a file in place.
- **Implemented in:** `src/safe_save.rs`, `src/migration.rs`.
- **Issue:** #115
- **Supersedes:** nothing.
- **Superseded in part by:** D-008, D-023
