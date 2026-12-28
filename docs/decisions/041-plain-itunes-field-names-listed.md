# D-041 · Twelve plain MP4 field names are listed in the master tag list, with the spellings the code writes today

- **Date:** 2026-12-21
- **Question:** fourteen plain field names written into MP4/M4A files (TITLE, ARTIST, ALBUMARTIST, ALBUM, GENRE, DATE, TRACKNUMBER, DISCNUMBER, TOTALDISCS, COMPOSER, COMMENT, LYRICS, DESCRIPTION, ENCODER) were typed by hand in the code and not in the master tag list (D-040 left them open). Should they be listed too?
- **Answer:** applied from the master-list rule (#115, every label lives in that list) and the owner's principles (never change what is already written; when unsure change nothing). **This is not an owner answer; the owner may overrule it.** Twelve are listed in `com.apple.iTunes`, in the same group as the D-040 labels, with exactly the spellings written today. No spelling and no written value changes, so no file written today changes.
- **Left out, and why:** `COMPOSER` and `GENRE`. The list already writes `Composer` and `Genre` in the same group through the registry route; the two spellings differ only in capitals, which the list's own guard forbids. Choosing one is a change to files written today, so it waits for the owner. Both stay named in `LEFT_FOR_NOW` in the guard.
- **Rules out:** changing any of these spellings; adding a new hand-typed name to `itunes_atom_name`.
- **Implemented in:** `tags.toml` (twelve `[local.itunes_plain_*]` entries), `docs/tags.md`, `tests/golden/tag-names.txt`, `tests/registry_guard.rs`.
- **Supersedes:** the "left for now" note of D-040 for these twelve.
- **Issue:** #125
- **Update, 21 December 2026:** the open question above is settled by D-046 (owner: keep `Composer` and `Genre`). `LEFT_FOR_NOW` no longer exists.
- **Superseded in part by:** D-046 (the two names left out, `COMPOSER` and `GENRE`: the list keeps `Composer` and `Genre`).
