# D-002 · Old tag names are moved when a file is written

- **Date:** 2026-11-30
- **Question:** what happens to old tag names already in people's files?
- **Answer:** every MeedyaSuite app, when it writes to a file anyway, moves each old name present to its new name: write the new name with the old value if it is absent, confirm, then remove the old one. Never remove it if the new name holds a different value, except where the old value is known to be wrong (a list of IDs stored as a date), which is simply not carried over. Cases of one old name to several new ones, and several old to one new, are handled explicitly and conservatively. Tags with several values keep all of them. Other files are never touched.
- **Rules out:** leaving old names in files an app is rewriting; rewriting files only to rename tags; overwriting a differing new value.
- **Implemented in:** `crates/meedya-metadata/src/migration.rs`; the rule in `docs/tags.md`.
- **Issue:** #115; MWBMPartners/MeedyaDL#1444
- **Supersedes:** nothing.
- **Superseded in part by:** D-004, D-007
