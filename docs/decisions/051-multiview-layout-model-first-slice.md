# D-051 · The multiview layout model starts as a provisional crate of its own, `meedya-composition`

- **Date:** 2026-12-28
- **Question:** where should the first piece of the multiview, picture-in-picture and video composition work (issue #161) live, and how much should it commit to before the shared specification (MeedyaSuite-specs #17) is reviewed?
- **Answer:** applied from the plan (`docs/plans/issue-161-multiview-plan.md`, section 3) and the owner's principles, not an owner answer; the owner may overrule. The owner chose only "audit, plan, then first slice".
  - A new crate, `crates/meedya-composition`, not `meedya-lang` (language policy only) and not `meedya-codecs` (brings in process-running code a browser build should not need). It depends only on `serde`, `serde_json` and `thiserror`.
  - It is opt-in in `meedya-core` (feature `composition`, in `full`, not in `default`) while the specification is unreviewed, and says so in its header.
  - Seven rules are fixed: list order is back-to-front; exact fractions, never floating point; a track is in at most one alternates group and one slot is shown once per composition; raw MP4 header values are evidence and never corrected; `Archival` and `Unknown` are records, not instructions; a new optional field keeps the schema version while a new enum word or changed meaning raises it; an ordinary 3D stream is one track.
  - It reads and writes bytes only: no files, no media, no rotation, opacity, cropping, timing, languages or audio links.
- **Rules out:** a layer number in the model (MP4 counts the other way and allows ties); deriving a composition from raw header values; putting this in the default feature set before the specification review; copying code from MeedyaMuxer (no licence file, its D-307).
- **Implemented in:** `crates/meedya-composition/`, `crates/meedya-core/` (feature and re-export), commit named on issue #161.
- **Supersedes:** nothing.
- **Superseded in part by:** D-055 (its list of dependencies only: `meedya-lang` is added).
- **Issue:** #161
