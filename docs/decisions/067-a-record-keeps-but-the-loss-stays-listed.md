# D-067 · An item kept only in the layout record is still a listed loss, and a place that cannot hold the record blocks the plan (applied from the plan; owner may overrule)

- **Date:** 2026-12-31
- **Question:** when the output file cannot hold part of a layout and the `.meedyameta` record can, is that still a loss, and what if the record cannot be written?
- **Answer:** applied from the plan (`docs/plans/issue-140-170-171-plan.md`, parts 2.4 and 4.1), following MeedyaMuxer D-256 and the brief's warning rule; not an owner answer; the owner may overrule.
  - **It stays a listed loss that needs the same approval.** It is marked `kept_in_record`: kept beside the file, not inside it, and only Meedya apps use it.
  - **A place that cannot hold the record blocks the plan before any output** (`RecordUnavailable`, with the problem). With no record offered it is `RecordMissing`, as before.
  - **The record is promised only for what it will hold.** A layout that lost a view, and anything the reader never put in the document, is a plain loss.
  - **Only the two modes that keep a layout record ask for one:** tracks with a record, and hybrid. A hybrid's newly drawn picture and its link to the layout go into the record.
- **Effect worth knowing:** a hybrid with a newly drawn picture always loses its "stands in for" link, so it is now blocked unless a record place is offered.
- **Added while building:** the problem `newer_record` (the entry already holds a record this code must not replace), which the plan's list did not have.
- **Rules out:** hiding a loss because a sidecar keeps it; a plan that promises a record that cannot be written.
- **Implemented in:** `crates/meedya-composition/src/output_plan.rs` and `output_rules.rs`, `crates/meedya-sidecar/src/files.rs` (`record_place`) and `presentation.rs`.
- **Supersedes:** the rule in D-057 that no layout record is promised before #170 (that part only). **Issues:** #169, #170.
