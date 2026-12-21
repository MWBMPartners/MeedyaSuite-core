# D-019 · Addresses from song.link are named for song.link

- **Date:** 2026-11-30
- **Question:** what are the addresses song.link reports named?
- **Answer:** `MeedyaMeta:SongLink<Platform>Url` (for example `SongLinkSpotifyUrl`, `SongLinkiTunesUrl`). Older names released apps wrote from song.link are moved to them.
- **Rules out:** naming a third party's report as the platform's own answer; two names differing only in capitals in use.
- **Implemented in:** `tags.toml`, `service_link_name`, tests in `tests/registry_guard.rs` and `tests/platforms.rs`.
- **Issue:** #115
- **Supersedes:** in part D-011 (song.link addresses beginning with the platform's name).
