# D-066 · MP4/MOV layout writing changes fixed-size header fields only

- **Date:** 2026-12-30
- **Question:** how does Core store a layout in an existing MP4 or MOV file (issue #171)?
- **Answer:** applied from the plan (docs/plans/issue-140-170-171-plan.md, parts 2.3 and 4), not an owner answer; the owner may overrule. Only fixed-size fields of each track header change (flag bits `0x1` and `0x2`, layer, alternates number, matrix, width, height), so no box changes size and no position moves. The save goes through the shared safe save (D-015, D-018, D-035): a copy is changed, every byte outside the planned ranges is proved identical by a masked SHA-256, and only then does the copy replace the file. The calculation is made inside the save, from the copy. Flag `0x8` is kept, and a change that would be ambiguous with it is refused. Anything unsure is refused and nothing changes, including a second `moov` and a file without `ftyp`.
- **Rules out:** edit lists, links, languages or tracks written this way (they change box sizes); "tidying" headers; changing the movie matrix; editing a file in place.
- **Implemented in:** `crates/meedya-composition/src/mp4_write.rs` (calculation), `mp4_save.rs` (saving); [docs/API.md](../API.md).
- **Supersedes:** nothing. **Issues:** #171.
- **Not checked:** the ISO 14496-12 text (paid) and any player.
