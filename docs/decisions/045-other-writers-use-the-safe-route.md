# D-045 · `TagFile::save` and the lyrics embed writer use the one safe route

- **Date:** 2026-12-21
- **Question:** `meedya-tags-extended` (`TagFile::save`, #121) and `meedya-lyrics` (`embed_synced`) opened files for writing and saved tags in place. Should they go through `safe_save`?
- **Answer:** applied from the plan (step 13) and the standard (one save route). **Not an owner answer; the owner may overrule.** Both now save through new public functions in `meedya-metadata`: `save_with_change` (any tag library: a copy is changed, checked, audio compared, then swapped in; a panic in the tag library refuses the save) and `save_tagged_file` (for this crate's `lofty`). Signatures of `TagFile::save`, `save_to` and `embed_synced` are unchanged; `TagFile::save_with` is new and takes the app's settings. A FLAC with no padding is refused by the audio comparison with the file as it was (#128).
- **Rules out:** a second, unchecked way to write tags.
- **Implemented in:** `meedya-metadata/src/tag_io.rs`, `meedya-tags-extended/src/io.rs`, `meedya-lyrics/src/embed.rs`, `meedya-tags-extended/tests/safe_save.rs`.
- **Supersedes:** nothing. **Issues:** #121, #128, #125
