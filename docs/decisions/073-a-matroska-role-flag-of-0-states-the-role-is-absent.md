# D-073 · A Matroska role flag written as 0 states that the role is absent (applied from principles; owner may overrule)

- **Date:** 2026-12-31
- **Question:** a Matroska file may write a role flag as 0 (for example "this subtitle track is not forced"). Is that the file saying nothing, so that a layout record can fill the role in?
- **Answer:** applied from principles (the file wins what it states, D-065 and D-072; language policy TRACK-010 and TRACK-030), not an owner answer; the owner may overrule.
  - **A flag written as 0 is the file stating that this role is absent, and only this role.** The record's other roles still fill the gap.
  - **A record that claims that role is a difference.**
  - **Preferring the record** remains the caller's choice and then shows the record's roles.
  - A flag that is not written at all states nothing.
- **Rules out:** a record turning ordinary subtitles into forced ones, or ordinary sound into audio description, against what the file wrote, with no difference reported.
- **Implemented in:** `crates/meedya-sidecar/src/compare.rs`.
- **Supersedes:** nothing. **Issues:** #170.
