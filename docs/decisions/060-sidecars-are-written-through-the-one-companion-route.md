# D-060 · A `.meedyameta` file is written only through the one companion route, which never follows a link or overwrites a changed file

- **Date:** 2026-12-30
- **Question:** how is a sidecar put on disk, and what happens when something else changes it at the same time?
- **Answer:** applied from the plan (`docs/plans/issue-140-170-171-plan.md`, parts 2.1 and 4.1), not an owner answer; the owner may overrule.
  - **One route:** every write goes through `meedya_metadata::companion`, so there is no second safe write (D-015, D-018). A link at the name is never followed.
  - **A changed file is never overwritten:** the content is compared with what was read before the swap. If it differs, the file is read again and only the caller's own change is repeated, at most three more times; then it is reported and left.
  - **A newer or damaged sidecar is never written.**
  - **Media first, then sidecar:** two separate steps, with no claim of one atomic step.
- **Rules out:** a second safe-write system; `std::fs::write` for a sidecar; retrying without end; keeping one app's change by dropping another's.
- **Implemented in:** `crates/meedya-sidecar/src/files.rs`, `crates/meedya-metadata/src/companion.rs`.
- **Supersedes:** nothing. **Issues:** #140.
