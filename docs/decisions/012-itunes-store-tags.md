# D-012 · iTunes Store information has its own names, beside Apple Music's

- **Date:** 2026-11-30
- **Question:** how is information from an iTunes Store lookup named, and what if Apple Music and the iTunes Store both confirm an item?
- **Answer:** it uses `MeedyaMeta:iTunes<Field>`. When both confirm the item, both sets are written (for example `AppleMusicSongId` and `iTunesSongId`). An app can write a platform's tags only when that platform returned the item.
- **Rules out:** writing a platform's tags from another platform's answer; choosing one set when both confirm.
- **Implemented in:** `[itunes.*]` in `tags.toml`; `PlatformItem` in `src/platform.rs`.
- **Issue:** #115
- **Supersedes:** nothing.
