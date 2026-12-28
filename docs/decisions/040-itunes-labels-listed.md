# D-040 · Twelve MP4 labels are listed in the master tag list, with industry spellings

- **Date:** 2026-12-21
- **Question:** twelve labels written into MP4/M4A files were typed by hand in the code and not in the master tag list (MusicBrainz Release Group Id, MusicBrainz Work Id, ISWC, SUBTITLE, LANGUAGE, LYRICIST, CONDUCTOR, REMIXER, ARRANGER, PRODUCER, ENGINEER, MIXER). How should they be listed?
- **Answer:** decided by the owner on 21 December 2026: list them with exactly those industry spellings, in the shared group other programs (Picard, foobar2000) already use, `com.apple.iTunes`, written in full (D-010). Our own invented names stay in MeedyaMeta. No file written before is affected, because the spellings do not change.
- **Rules out:** renaming these labels; putting them in MeedyaMeta; leaving a freeform label typed by hand in the code.
- **Implemented in:** `tags.toml` (twelve `[local.*]` entries), `docs/tags.md`, `tests/golden/tag-names.txt`, and `tests/registry_guard.rs` (`no_hand_typed_name_in_itunes_atom_name_is_unlisted`, which fails on any new hand-typed name in `itunes_atom_name`; fourteen plain field names typed there earlier are left for now and named in the test).
- **Issue:** #125
- **Superseded in part by:** D-041 (the fourteen plain field names this decision left for now: twelve listed there, `COMPOSER` and `GENRE` settled by D-046).
