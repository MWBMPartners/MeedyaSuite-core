# Where these files came from

These are the shared example files of the draft `.meedyameta` format: made-up data, good and deliberately broken, that every reader must answer the same way. They were copied under decision D-068 (`docs/decisions/`): **the data files only**, not the program that makes them.

- **Repository:** `MeedyaSuite/MacRemuxHelper` (MeedyaMuxer), https://github.com/MeedyaSuite/MacRemuxHelper
- **Folder:** `tests/vectors/meedyameta/`
- **Commit copied:** `4dc9baf51e1817feadc83a7c11b66372df7442ea` (branch `wip`)
- **Last change to the folder before it:** `7f61b07fd26cece19ab6f63d2658182bf4c86f16`, 2026-12-18
- **Copied on:** 2026-12-30
- **Not copied:** `make_vectors.py`, which `index.json` names.
- **Checksums:** `SHA256SUMS`, one SHA-256 per file. `crates/meedya-sidecar/tests/vectors.rs` checks them on every run.

Do not edit these files by hand. To take a newer set, copy it again, and renew this note and `SHA256SUMS`.
