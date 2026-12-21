# D-043 · One start-up recovery, `recover_all`, in a fixed order

- **Date:** 2026-12-21
- **Question:** how are unfinished saves, reservations, publishes and holds recovered after a crash?
- **Answer:** applied from the plan (step 11) and the owner's principles. **Not an owner answer; the owner may overrule.** The app calls `recover_all` once at start, before any saving, publishing or clean-up. Order: unfinished saves of existing files, reservations, publishes, then holds.
  - Nothing is ever overwritten. A taken name keeps both files and is reported.
  - A completed hold becomes a "held" record and its holding period starts at recovery time (K7). A hold that cannot be shown to be complete stays recorded and never expires; it is reported every run.
  - An empty placeholder only the intention of which was recorded is reported, and removed only on request (SFW-L-11).
  - A record this library cannot read is left exactly as it is and counted.
  - Publishing with a record store before `recover_all` has run trips a debug assertion (not in tests, so callers keep working).
- **Rules out:** guessing when the files do not show what happened; expiring an unresolved hold.
- **Implemented in:** `src/publish/recover.rs`, `src/publish/recover_tests.rs`.
- **Supersedes:** nothing. **Issue:** #125
