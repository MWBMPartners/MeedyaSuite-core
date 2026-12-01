# D-020 · Former iTunes Store IDs are kept

- **Date:** 2026-11-30
- **Question:** what happens to an iTunes Store ID that is replaced?
- **Answer:** it joins a former-ID list, as for Apple Music.
- **Rules out:** overwriting an ID without a record of it.
- **Implemented in:** `former_list` in `tags.toml`; `src/writer.rs`.
- **Issue:** #115
- **Supersedes:** nothing.
