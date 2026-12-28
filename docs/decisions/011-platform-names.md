# D-011 · Our names begin with the platform they belong to

- **Date:** 2026-11-30
- **Question:** our tags are for universal use: how do they show which platform a value relates to or came from?
- **Answer:** one group, with the platform name at the start: `MeedyaMeta:AppleMusic<Field>`, `iTunes<Field>`, `Spotify<Field>`, `YouTube<Field>`, `YouTubeMusic<Field>`, `BBCiPlayer<Field>`. Values that mean the same everywhere (last modified, subtitle labels, spatial type and so on) keep neutral names. Every `Apple<Field>` that means Apple Music becomes `AppleMusic<Field>`; the former names are recognised and moved by the existing old-name rule, with the same proof requirements.
- **Rules out:** a separate group per platform; a bare `Apple` prefix; a platform value under a neutral name.
- **Implemented in:** `crates/meedya-metadata/tags.toml` (`[platforms]`, `platform`), `src/platform.rs`, tests in `tests/registry_guard.rs`.
- **Issue:** #115
- **Supersedes:** in part D-003 (the name `MeedyaMeta:AppleAlbumArtistName`).
- **Superseded in part by:** D-019
