# D-036 · A cross-drive copy counts as checked when byte-identical; a lone placeholder is never removed by itself

- **Date:** 2026-12-21
- **Question:** how is a file from another drive trusted, and what happens to a name placeholder after a crash?
- **Answer:** applied from the plan (§5). A copy made across drives counts as checked once it is byte-identical to the source, then follows the normal path. After a crash, a placeholder is removed only when it is recorded, still empty and still ours; where only the intention was recorded it is reported and removed only when the person asks, and only if still empty. Reserving is refused where exclusive creation or a record store is missing, or `placeholder_publish` is off. Windows is compiled but not run.
- **Rules out:** removing a file that cannot be shown to be ours; trusting an unchecked copy.
- **Implemented in:** `src/publish/one.rs`, `src/publish/reserve.rs`.
- **Issue:** #125
