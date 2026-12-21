# D-017 · Left-over temporary files are removed, carefully

- **Date:** 2026-11-30
- **Question:** what removes temporary files a killed process leaves behind?
- **Answer:** a clean-up function apps call. Only this library's own temporary names (exact pattern), regular files, older than a threshold, not in use, and only in folders the app names. It never removes the last remaining name of any content and never touches a name that is not one of its temporaries; if an original name is missing and a temporary is the only copy, it is kept and reported.
- **Rules out:** pattern matches that could catch a person's files; removing a file in use.
- **Implemented in:** `src/leftovers.rs`. As implemented, an unfinished copy of a file that is still there is removed: its half-written or discarded bytes are not treated as content to preserve (see `docs/tags.md`; to be confirmed by the maintainer).
- **Issue:** #115
- **Supersedes:** nothing.
- **Superseded in part by:** D-025
