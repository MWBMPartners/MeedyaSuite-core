# D-053 · MP4/MOV position is read exactly or refused, written back to the nearest and reported; rotation and mirroring join the view; nothing is called picture-in-picture

- **Date:** 2026-12-29
- **Question:** how should the third piece of the multiview work (issue #161, slice 3, issue #165) turn an MP4 or MOV track's matrix into a place on a canvas, and back?
- **Answer:** applied from the plan and the slice specification (`docs/plans/issue-161-slice3-spec.md`) and the owner's principles, not an owner answer; the owner may overrule.
  - `View` gains `rotation` (a clockwise right angle) and `mirrored` (flipped left to right first). `rect` is the final place, after turning. The JSON schema stays version 1: both are optional and a default is not written, so earlier text is unchanged; a new word in `Rotation` later would raise the version.
  - **Reading is exact or refused.** Whole-number arithmetic only (no floating point), no tolerance: only an exactly upright or exactly quarter-turn matrix is accepted; anything that cannot be held exactly (a bottom number above 2^32) is refused as `not_exact`, never rounded.
  - **The canvas is the bounding box of the views** (MP4/MOV states none), moved to 0, 0 with the amount taken off kept in `origin`.
  - **All or nothing:** a layout is never presented as a part of itself. If a shown track cannot be placed, several shown members of a group disagree, there are too many views or the canvas is too large, there is no composition and the reason is given; tracks, groups and each track's own result are still returned.
  - **Writing back is nearest** (halves toward plus infinity), with an identity movie matrix, and **every difference is reported** by reading the plan back with the reading code, so no loss is silent.
  - **Nothing is named picture-in-picture.** A small rectangle on a larger one does not prove intent; a turned phone video is one turned view.
- **Rules out:** floating point; rounding on reading; guessing which shown group member is meant; reading a free angle or shear as "nearly" a right angle; a new cargo feature or dependency; changing the slice 1 or 2 schema version, validation or reader.
- **Implemented in:** `crates/meedya-composition/src/model.rs` (`Rotation`, `View`), `crates/meedya-composition/src/mp4_translate.rs`, tests in `tests/mp4_translate.rs`, `tests/model.rs` and the module's unit tests; commit named on issue #165.
- **Supersedes:** nothing. **Issues:** #161, #165. Follows decisions 051 and 052.
- **Superseded in part by:** D-071 (the known limit below: a file that marks no track is now read by flag `0x1` alone).
- **Known limit:** a file that sets only flag `0x1` may rely on ISO 14496-12's "none set means all set" rule (from memory; the standard is paid and was not checked); such a file gives `no_shown_track`, never a guess.
