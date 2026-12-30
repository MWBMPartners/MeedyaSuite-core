# D-058 · Output plan fixes: picture times are read from the file's own tables; a thing is lost only with a name; a plan that cannot be true is refused

- **Date:** 2026-12-29
- **Question:** an independent review of the output planner (decision 057) found six serious faults. How should they be put right without widening the slice?
- **Answer:** applied from the principles and the fix plan (`docs/plans/issue-161-slice7-fixes.md`), not an owner answer; the owner may overrule.
  - **The reader works out the first and last picture start from `stts`/`ctts`** (exact whole-number sums, never refusing a file). Fragmented files give nothing (an issue records reading the first fragment). A Matroska trim is judged against those times; when they are unknown the plan says `trim_not_checked` (Minor) and never claims the trim is whole.
  - **Things the reader saw but could not turn into the document are `not_read` facts** and become items, so they are accounted for and a plan cannot hide them.
  - **Nothing is lost unnamed:** a turned picture's loss names the turn; a copy "bit for bit" is claimed only where the thing it names is still there; a drawn picture that needs a left-out track is `InvalidRequest`, never a quiet blank.
  - **A default that was left out never switches everything off;** a plan never leaves every picture (or every sound) "not automatic"; a made-automatic track is a warning, not a silent change.
  - **One movie timescale for everything in an ISO file,** worked out once; a time that cannot be held is reported.
  - **`validate_plan` refuses seven more kinds of plan that cannot be true** (claims, layout action, nothing automatic, dropped track named, new track without layout, time not held, turn not named).
- **Rules out:** a copy claim off a kept route; a loss with no name; a plan that switches off every picture; a timing guess where the file's own tables can be read.
- **Implemented in:** `crates/meedya-composition/src/isobmff.rs`, `source_facts.rs`, `output_plan.rs`, `output_rules.rs`, `tests/output_plan.rs`, `tests/fixtures/mp4_timing/`; commits named on issue #169.
- **Supersedes:** nothing (057 stands). **Issues:** #161, #169, #179 (items 1 and 2 can now be settled with `picture_times`; slice 4's warnings are unchanged). Follows decisions 054 and 057.
- **Known limit:** fixtures come from one tool (FFmpeg 9.1) and no player was tested; first-fragment times are not read.
