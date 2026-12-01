# D-007 · Other programs' names

- **Date:** 2026-11-30
- **Question:** old names in `com.apple.iTunes` may have been written by another program: when are they moved?
- **Answer:** only when the file shows a MeedyaSuite app wrote it: a matching tag from the same era in `MeedyaMeta` holds the same value, or equivalent proof justified per name. Otherwise it is left. Where no proof is possible it is never moved.
- **Rules out:** moving an unproven `com.apple.iTunes` name.
- **Implemented in:** `tags.toml` (`proof`), `src/migration.rs`, `docs/tags.md`.
- **Issue:** #115
- **Supersedes:** in part D-002 (for names shared with other programs).
