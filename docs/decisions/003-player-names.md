# D-003 · Three player-facing names

- **Date:** 2026-11-30
- **Question:** three names in the list are read badly by players. Fix them or copy them unchanged?
- **Answer:** fix all three. `AlbumArtistSort` is retired in favour of the standard album artist plus `MeedyaMeta:AppleAlbumArtistName`. `com.apple.iTunes:BARCODE` is written as well as `Barcode`. ReplayGain names are lower case in MP4.
- **Rules out:** writing `AlbumArtistSort`; upper-case `REPLAYGAIN_*` in MP4.
- **Implemented in:** `crates/meedya-metadata/tags.toml`, `src/common_tags.rs`.
- **Issue:** #115
- **Supersedes:** nothing.
- **Superseded in part by:** D-006, D-011, D-021
