# D-065 · The file's own values win, one property group at a time (applied from the plan; owner may overrule)

- **Date:** 2026-12-31
- **Question:** when a media file and its layout record say different things, which is used, and how much of each?
- **Answer:** applied from the plan (`docs/plans/issue-140-170-171-plan.md`, parts 2.2 and 4.1), following the draft multiview standard's M18, M19 and O6 and MeedyaMuxer D-255; not an owner answer; the owner may overrule.
  - **Every difference is listed with both values.** None is settled in silence.
  - **One property group of one composition, track or group comes from one side:** placement and order; on/off and default; groups; links; labels; timing; schedules. Where the file states the group, its values are used; otherwise the record's. Never part of each.
  - **A hybrid's "either this one or those"** (a flattened picture on, the composition's tracks off) is not a difference.
  - **Preferring the record** is the caller's choice, off by default. It changes only the view worked out, never the file.
  - **A record written against other values is out of date** and is not combined with the file at all. That is why the record stores those values: the fingerprint alone can miss a layout change in a large file.
  - **Two readings of "the file states it", made here:** a value a Matroska file only has because the element is absent does not count, and neither does a language of `und` with no other label.
- **Effect worth knowing:** labels are one group, so a file that states only a language hides the record's title and roles from the worked-out view. Both values are reported, the record keeps them, and preferring the record shows them.
- **Rules out:** mixing both inside one group; settling a difference silently; changing a file because the record differs.
- **Implemented in:** `crates/meedya-sidecar/src/compare.rs`.
- **Supersedes:** nothing. **Issues:** #170.
- **Superseded in part by:** D-072 (labels are no longer one group: each is chosen on its own).
