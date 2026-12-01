# D-001 · Which tag list is the master

- **Date:** 2026-11-30
- **Question:** core `main`'s tag list and the names MeedyaDL releases wrote (from the side-line commit `0a4654ff`) differ. Which is the master, and what happens to the other names?
- **Answer:** core `main`'s list is the master. Any tag a MeedyaSuite app writes that it lacked is added to it. Old names, including those from `0a4654ff`, are listed as `read_aliases`: accepted when reading, never written.
- **Rules out:** a second list kept by any app; writing both old and new names.
- **Implemented in:** `crates/meedya-metadata/tags.toml`, `docs/tags.md`.
- **Issue:** #115; MWBMPartners/MeedyaDL#1444
- **Supersedes:** nothing.
