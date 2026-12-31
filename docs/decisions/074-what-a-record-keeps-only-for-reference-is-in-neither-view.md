# D-074 · What a layout record keeps only for reference is in neither worked-out layout (applied from principles; owner may overrule)

- **Date:** 2026-12-31
- **Question:** a record may hold groups, links, time maps and compositions marked archival or of unknown origin. Do they take part when the record is compared with its file?
- **Answer:** applied from principles (such a value is not an instruction), not an owner answer; the owner may overrule.
  - **They are in neither effective layout (file preferred or record preferred) and never make a difference.** They stay in the stored record.
  - **What is in use but rests on one of them** (a composition showing such a group, a link to such a composition) is left out too, and reported as left out.
  - Labels are not covered: a label kept for reference still never beats or masks the file's (D-065, D-072).
- **Rules out:** a reference-only item removing the file's layout, displacing the file's links or being offered as something to show.
- **Implemented in:** `crates/meedya-sidecar/src/compare.rs`.
- **Supersedes:** nothing. **Issues:** #170.
