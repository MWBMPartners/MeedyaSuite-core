# D-052 · The MP4/MOV layout reader is read-only, keeps raw numbers, and does not interpret position or flag 0x8

- **Date:** 2026-12-29
- **Question:** how should the second piece of the multiview work (issue #161, slice 2, issue #164) read layout facts from MP4 and MOV files, and how much should it conclude from them?
- **Answer:** applied from the plan (`docs/plans/issue-161-multiview-plan.md`, section 2 row 2) and the owner's principles, not an owner answer; the owner may overrule.
  - It lives in `meedya-composition` behind a new cargo feature `isobmff` (no new dependency; `meedya-core` feature `composition-isobmff`, in `full`, not in `default`). Input is bytes only; no file access.
  - It reads the brand, the movie header and matrix, and for each video track the track header, edit list (versions 0 and 1) and track references. Every number is kept exactly as stored.
  - It does **not** interpret `tkhd` flag `0x8` (the ISO 14496-12 meaning could not be confirmed: the standard is paid) and does **not** decide picture-in-picture from a matrix; that stays with slice 3.
  - Hostile input is refused with typed errors with stable codes, never a crash; box counts, track counts and list sizes are limited by public constants. A repeated track number is reported, not refused. The buffer must hold the whole box structure.
- **Rules out:** guessing the meaning of flag `0x8`; turning matrices or layers into a layout in this slice; reading files from inside the crate; a new dependency; touching the private walker in `meedya-metadata` (it guards saves).
- **Implemented in:** `crates/meedya-composition/src/isobmff.rs`, `crates/meedya-composition/tests/isobmff.rs`, `crates/meedya-core/Cargo.toml`; commit named on issue #164.
- **Supersedes:** nothing. **Issues:** #161, #164. Follows on from the first slice (decision file 051).
