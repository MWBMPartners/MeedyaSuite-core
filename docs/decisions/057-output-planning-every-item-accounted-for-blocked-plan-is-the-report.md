# D-057 · Output planning accounts for every item once; a blocked plan is the report; nothing is invented, written or promised early

- **Date:** 2026-12-29
- **Question:** how should the seventh piece of the multiview work (issue #161, slice 7, issue #169) decide what happens to each part of a document when it is written to another container, without touching any file?
- **Answer:** applied from the plan and the slice specification (`docs/plans/issue-161-slice7-spec.md`) and the owner's principles, not an owner answer; the owner may overrule.
  - **Every item is accounted for exactly once**, in order: copied as it was, translated, kept as a record, or dropped with a stated loss. `validate_plan` checks this and the planner checks its own result (`InvalidResult` otherwise).
  - **`Refuse` is the default policy.** A plan with a loss nobody allowed is *blocked*; the blocked plan, with every loss listed, is the report. Losses only a request can cause (leaving a track out, flattening) are allowed by that request. Three codes can never be allowed: the target cannot hold it at all, a track is not held, a codec is not known.
  - **Tracks and links are never invented.** A relation the document does not state stays unstated; several pictures that would play on top of each other without a stated relation block the plan.
  - **An ordinary one-picture file never costs a loss**, on a route that keeps its form (both ISO, the same container, or WebM into Matroska).
  - **`FlagDefault`, never `FlagEnabled`, is the Matroska switch** for "may be picked automatically".
  - **A hybrid's fallback is automatic only where the layout cannot be held**; otherwise the player's choice is left alone.
  - **No layout record is promised before #170:** the table holds none, so a request for tracks with a record is blocked as `RecordMissing`, and the rule is tested with a table that does hold one.
  - **An encode only when asked for** (flatten, or a hybrid fallback to render). Nothing is muxed or written; the table says `author: No` and `execute: NotMeasured` in every cell, and no text claims a player plays anything.
  - **Capability is data, with evidence:** a cell says what the format can hold, what this library does, where the entry comes from and which issue it waits for. Not on a checked list is `NotChecked`, never "no".
- **Rules out:** dropping anything without a loss; allowing a loss by default; making a track, group or link up to fill a gap; promising a record, a player result or an encode nobody asked for; writing from this slice.
- **Implemented in:** `crates/meedya-composition/src/capability.rs`, `source_facts.rs`, `output_plan.rs`, `output_rules.rs`, `tests/output_plan.rs`; feature `output-plan` (`composition-output` in `meedya-core`, in `full`, not `default`); commit named on issue #169.
- **Supersedes:** nothing. **Issues:** #161, #169 (follow-ups: MP4/MOV codecs, HDR and 3D marks from `stsd`; rotation, crop, display size and alpha mapping; `LanguageBCP47` in WebM; measured player results). Follows decisions 051 to 056.
- **Known limit:** no player was tested; the ISO 14496-12 text is paid and was not read (its cells say `Unverified`); WebM's allowed codec list is from the WebM project's guidelines.
- **Superseded in part by:** D-067 (a layout record can now be promised, and the item stays a listed loss).
