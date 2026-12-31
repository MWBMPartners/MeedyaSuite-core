# D-064 · Layout times stay exact fractions written as text, inside our document only

- **Date:** 2026-12-30
- **Question:** the sidecar format counts time in whole nanoseconds. Film rates cannot be held exactly that way. What does the layout record use?
- **Answer:** applied from the plan (`docs/plans/issue-140-170-171-plan.md`, part 4.1), not an owner answer; the owner may overrule.
  - Inside the layout `document`, times stay exact fractions of a second written as text (`"1001/24000"`), as the model already writes them.
  - Times belonging to the sidecar itself stay whole nanoseconds.
  - Reported to MeedyaSuite-specs when the record is reviewed (MeedyaMuxer D-262 says every time in the format is whole nanoseconds).
- **Rules out:** rounding; fractions written as floating-point numbers.
- **Implemented in:** `crates/meedya-composition/src/rational.rs` (unchanged), carried by `crates/meedya-sidecar/src/presentation.rs`.
- **Supersedes:** nothing. **Issues:** #140, #170.
