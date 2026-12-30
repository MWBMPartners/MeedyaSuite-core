# D-061 · Core never creates a `.meedyameta` entry holding only a layout: it adds to a matched entry, or takes a complete entry from the app

- **Date:** 2026-12-30
- **Question:** may MeedyaSuite-core make a sidecar entry from what it knows, such as a video layout alone?
- **Answer:** applied from the plan (`docs/plans/issue-140-170-171-plan.md`, parts 2.1 and 4.1), not an owner answer; the owner may overrule.
  - **An entry is a full copy** (MeedyaMuxer D-249). Core cannot gather everything known about a media file, so it has no "new entry with only a layout".
  - **A new or rebuilt entry comes whole from the app,** with `losses` and `omitted` given, if only as empty lists.
  - **One extension may be set on an entry that already exists.**
  - **Editing needs a real match:** replacing an entry, setting its extension and giving it a new identity all take the proof that only matching makes. The plan's sketch showed an entry ID for two of these; its own rule, and the draft specification's 6.4, ask for the match.
- **Rules out:** thin entries that look complete; editing an entry for another media file.
- **Implemented in:** `crates/meedya-sidecar/src/edit.rs`.
- **Supersedes:** nothing. **Issues:** #140.
