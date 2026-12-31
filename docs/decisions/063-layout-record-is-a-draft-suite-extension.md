# D-063 · The layout record is the entry extension `com.meedyasuite.presentation`, marked draft

- **Date:** 2026-12-30
- **Question:** where in a `.meedyameta` entry does the layout go, and what happens to a version this code does not know?
- **Answer:** applied from the plan (`docs/plans/issue-140-170-171-plan.md`, parts 2.2 and 4.1), not an owner answer; the owner may overrule.
  - **One suite-owned extension,** `com.meedyasuite.presentation`, version 1, always `"draft": true`. The name and shape wait for MeedyaSuite-specs #15 and #17.
  - **Where a thing lives now** (`status`: native, translated, sidecar only, archival only, unsupported) is kept apart from **where it came from** (`Provenance`).
  - **An unknown version or essential member:** the record is not used, and is kept. A newer minor version is used where understood.
  - **Never lose:** a newer, unknown or newer-minor record is not replaced; replacing an understood one keeps its unknown members and its first `original`.
- **Rules out:** `mustUnderstand` for layouts (it would make the whole sidecar read-only for other apps); `status` inside the document.
- **Implemented in:** `crates/meedya-sidecar/src/presentation.rs`.
- **Supersedes:** nothing. **Issues:** #140, #170.
