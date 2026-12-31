# MeedyaSuite-core

Shared core library for the [MeedyaSuite](https://github.com/MWBMPartners) family of applications.

Written in Rust. Distributable to all Meedya apps via:

- **Rust/Tauri apps** (MeedyaDL, MeedyaManager) — native Cargo dependency
- **Swift/SwiftUI apps** (MeedyaConverter, MeedyaDB) — via [`bindings/swift`](bindings/swift) Swift Package (C FFI / XCFramework, planned)
- **Web targets** — via [`bindings/wasm`](bindings/wasm) (planned)

## Crates

| Crate | Purpose | Status | Tests |
|---|---|---|---|
| [`meedya-analysis-block`](crates/meedya-analysis-block) | The compressed, keyed-check-sealed chapter-analysis block kept in `.meedyameta` entries, plus a small helper program for non-Rust apps (format: `docs/specs/analysis-block.md`). Not encryption. | Implemented | 18 |
| [`meedya-codecs`](crates/meedya-codecs) | Audio/video/subtitle codecs, container formats, HDR, spatial audio, media classification, FFprobe + MediaInfo integration | Implemented | 47 |
| [`meedya-metadata`](crates/meedya-metadata) | The [master tag list](docs/tags.md) for every MeedyaSuite app, with the binding rule for moving old tag names. Two coexisting tag-I/O surfaces: lofty-backed multi-format (`CommonTag`, `tag_io`, `tag_registry`) and `mp4ameta`-backed sandbox-safe registry for the Apple Music tagging flow. Includes `playback_bounds` (soft start/stop atoms) and codec ID tags. [Checks new media files](docs/checking.md) (`check`; the FFmpeg checker is behind the `ffmpeg` feature). | Implemented | 704 (747 with `--all-features`) |
| [`meedya-tags-extended`](crates/meedya-tags-extended) | Multi-format tag I/O foundation with DJ metadata support. `ExtendedTags` model, `MusicalKey` (Camelot/Open Key/traditional), `CuePoint`/`LoopPoint`/`BeatGrid`, standard BPM+key+comment read/write, **Mixed In Key reader** (`mik` module). Other proprietary readers (Serato/Rekordbox/Traktor/VDJ) pending fixture-based sessions. | Implemented | 186 |
| [`meedya-library-import`](crates/meedya-library-import) | Ingest playback bounds + metadata from external library DBs. `itunes_xml` parses Music.app exports; `cuesheet` is a full CUE parser at CD-frame precision. | Implemented | 30 |
| [`meedya-lyrics`](crates/meedya-lyrics) | LRCLIB client, LRC parser/writer, `.lrc` sidecar + ID3v2 SYLT tag-embed, Lyricsfile YAML canonical model with Apple Music TTML import (syllable-level timing) and LRC/Enhanced-LRC/SRT/WebVTT/ASS export. | Implemented | 163 |
| [`meedya-lang`](crates/meedya-lang) | Shared implementation of the Media Language & BCP 47 Policy (`MWBM-MEDIA-LANG`): canonical BCP 47 tags, stored order, presentation order, role ordering, preference matching, automatic audio/subtitle selection, sidecar file naming. Conformance-tested against a 290-case fixture shared with the PHP implementation. | Implemented | 120 |
| [`meedya-providers`](crates/meedya-providers) | Metadata provider framework: traits, capabilities, registry, rate limiting, cover art helpers, match scoring, Lucene/Solr query escaping (`lucene`). | Implemented | 59 (201 with `--all-features`) |
| [`meedya-audio-analysis`](crates/meedya-audio-analysis) | Tempo (BPM) and musical key detection from the audio itself. Refuses to answer rather than guess when it is not sure. | Implemented | 68 |
| [`meedya-fingerprint`](crates/meedya-fingerprint) | AcoustID fingerprinting + ReplayGain/EBU R128 loudness analysis. | Implemented | 12 (17 with `--all-features`) |
| [`meedya-db`](crates/meedya-db) | MeedyaDB API client, shared media models (Track/Album/Artist), database export trait. | Implemented | 4 |
| [`meedya-composition`](crates/meedya-composition) | **Provisional** model of several video tracks in one file: alternates (camera angles), picture-in-picture, side by side, grids. Exact fractions, checked JSON; no media access. Opt-in `composition` feature (issue #161); a view may be turned a right angle and mirrored; exact timing (when each track's media plays, when a view is shown; normal speed only); stated links and labels (which sound or subtitle track goes with which picture, languages, roles, fallback; never inferred; uses `meedya-lang`); optional saving of a planned layout into an MP4/MOV file through the shared safe save (`mp4-save`, D-066); optional read-only MP4/MOV layout reader, position translation both ways, edit-list timing and the sound, subtitle and language facts of a file (`isobmff` feature; exact numbers only, never claims picture-in-picture); optional read-only Matroska/WebM track facts (`matroska` feature: identity, kind, flags, language, name, picture size, 3D; never a layout, group or link). Unrelated to `meedya-lang`'s menu ordering. Feature `output-plan` (`composition-output` in core; slice 7, issue #169; decision D-057) plans an output without touching a file: what each container can hold, and every item kept, translated or dropped with a stated loss. Feature `mp4-write` (issue #171) works out which header bytes of an MP4/MOV file must change to store a plan; it saves nothing. | Provisional | 98 (373 with `--all-features`) |
| [`meedya-sidecar`](crates/meedya-sidecar) | **Provisional** reader and writer for the draft `.meedyameta` companion file (issue #140; decision D-059). So far: the strict JSON scanner, reading a manifest with its version rules and structural checks, checking one asset at a time, the media fingerprint, choosing the entry for a file, changing that entry and writing the result, checked against the shared example files. With the `files` feature (`sidecar-files` in core) it also loads, saves and checks the file on disk. With the crate feature `presentation` it stores the provisional layout record and compares it with what the file states (D-063, D-065). With the crate feature `extended-tags` the old `.meedya.json` can be carried into an entry, and with `presentation` a provisional layout record can be stored and read. Opt-in `sidecar` feature of `meedya-core`. | Provisional | 85 (128 with `--all-features`) |
| [`meedya-core`](crates/meedya-core) | Unified facade crate re-exporting the implemented crates behind feature flags. | Implemented | — |

**Total: 1586 tests passing** (2180 with `--all-features`, the CI configuration), the Linux CI figures, worked out on 2026-12-31 from the macOS measurement (1594 / 2189; macOS runs 8 more tests (9 with all features) that only exist there; CI has not run on this branch), workspace builds clean. Windows: not measured here.

## Quick Start

```bash
# Build all crates
cargo build --workspace

# Run the full test suite (1586 tests; 2180 with --all-features)
cargo test --workspace

# Build a single crate
cargo build -p meedya-codecs

# Test a single crate
cargo test -p meedya-tags-extended
```

## Using in Your MeedyaSuite App (Rust)

Depend on individual crates or the `meedya-core` facade with feature flags:

```toml
[dependencies]
# Individual crates
meedya-codecs        = { git = "https://github.com/MWBMPartners/MeedyaSuite-core" }
meedya-metadata      = { git = "https://github.com/MWBMPartners/MeedyaSuite-core" }
meedya-tags-extended = { git = "https://github.com/MWBMPartners/MeedyaSuite-core" }
meedya-library-import = { git = "https://github.com/MWBMPartners/MeedyaSuite-core" }
meedya-lyrics        = { git = "https://github.com/MWBMPartners/MeedyaSuite-core" }
meedya-providers     = { git = "https://github.com/MWBMPartners/MeedyaSuite-core" }
meedya-fingerprint   = { git = "https://github.com/MWBMPartners/MeedyaSuite-core" }
meedya-lang          = { git = "https://github.com/MWBMPartners/MeedyaSuite-core" }
meedya-db            = { git = "https://github.com/MWBMPartners/MeedyaSuite-core" }

# Or the unified facade
meedya-core = { git = "https://github.com/MWBMPartners/MeedyaSuite-core", features = ["full"] }
```

**MSRV**: Rust 1.82 (declared via `rust-version` on `[workspace.package]`, inherited by all 14 crates; driven by `Option::is_none_or`).

## What's Shared

This library eliminates code duplication across MeedyaDL, MeedyaConverter, MeedyaManager, and MeedyaDB. Highlights:

### Codecs and formats (`meedya-codecs`)

- **42+ audio codecs** with lossless/spatial/object-based classification and FFmpeg mappings
- **21+ video codecs** with HDR/VideoToolbox support flags
- **36+ container formats** with extension/MIME/codec compatibility matrices
- **FFprobe + MediaInfo integration** for runtime detection (`ChannelConfig`, `SpatialType` etc.)

### Tag I/O (`meedya-metadata` + `meedya-tags-extended`)

Two coexisting foundations by design — they serve different code paths:

- **`mp4ameta`-backed** (in `meedya-metadata`) — App Store / sandbox safe, no subprocess spawning, drives the Apple Music JSON → atom flow. TOML-driven `tags.toml` registry adds tags with zero Rust changes.
- **`lofty`-backed** (in `meedya-metadata::tag_io` and `meedya-tags-extended`) — multi-format (MP3/M4A/FLAC/WAV/AIFF/OGG/MKV) with automatic foreign-frame pass-through (preserves Serato/Rekordbox/Traktor blobs on save).

Cross-format `CommonTag` enum maps the same logical tag across iTunes atoms, Vorbis Comments, and ID3v2 frames. Since #65, `CommonTag` is `#[non_exhaustive]` (new variants are non-breaking) and covers MB Release-Group/Work IDs, ISWC, and core-info/contributor-role fields (Subtitle, Language, Lyricist, Conductor, Remixer, Arranger, Producer, Engineer, Mixer).

Cross-repo **identifier-types registry** (`identifier_types.toml`, #65) — the canonical scope→slug→validation vocabulary for external/catalogue identifiers (ISRC, ISWC, ISNI, MusicBrainz IDs, EIDR, etc.), consumed via `meedya_metadata::identifier_types()`. It's DATA, not an enum — downstream repos (MeedyaManager, iHymns) hold their own mutation-tested guard against their own mirror of the artifact.

### DJ metadata (`meedya-tags-extended`)

- `ExtendedTags` aggregator across all source apps
- `MusicalKey` with full Camelot / Open Key / traditional round-tripping
- `CuePoint`, `LoopPoint`, `BeatGrid`, `Source` enum
- BPM + key + comment read/write works today
- **Mixed In Key reader** — recovers key/energy/tempo from every documented MIK write location (standard fields, artist/title prefixes+suffixes, comment, grouping, label) and normalises into standard tag fields. `MeedyaMeta:Energy` only when no standard exists.
- Serato, Rekordbox, Traktor, Virtual DJ proprietary readers pending — each requires fixture-based work against real DJ-tagged files

### Library import (`meedya-library-import`)

- **iTunes / Music.app XML** — emits one record per track with `Start Time` / `Stop Time` set
- **CUE sheets** — full parser at CD-frame precision (75 fps); rich `CueSheet` model preserves `CATALOG`, performers, ISRC, REMs. Designed for future chapter-authoring use cases (CD TOC → MP4 `chap`)
- Normalized `LibraryEntry` output; matching to local files is the consuming app's job

### Lyrics (`meedya-lyrics`)

- LRCLIB API client with pluggable `LyricsProvider` trait
- `.lrc` parser/writer with synced `[mm:ss.xx]` timestamps
- Sidecar writes + tag-embed (plain text + ID3v2 SYLT) via `meedya-metadata::CommonTag::Lyrics`
- `.lyrics` YAML canonical model (`Lyricsfile`) with Apple Music TTML import (syllable-level timing) and export to LRC, Enhanced LRC, SRT, WebVTT, and ASS
- `TtmlGranularity` classifier for detecting line/word/syllable timing precision in imported TTML

### Language, ordering and selection (`meedya-lang`)

Shared implementation of the **Media Language & BCP 47 Policy** (`MWBM-MEDIA-LANG`) — see
[`docs/standards/media-language-bcp47-policy.md`](docs/standards/media-language-bcp47-policy.md).

- Canonical BCP 47 tag parsing (`canonicalise`), reading old three-letter ISO 639-2 fields and
  OS locale names, and writing them back out
- Two separate ordering algorithms, on purpose: stored order (`sort_canonical`, `sort_tracks`)
  and menu/presentation order (`sort_for_presentation`, `subtitle_menu`) — the policy forbids
  implementing both with the same comparator, and this crate doesn't
- Preference matching (`match_tags`) and automatic audio/subtitle selection
  (`select_audio`/`select_subtitle`), never influenced by list order — and never guessing when
  two tracks share an identifier: both return `Err` rather than silently picking one
- Sidecar file naming and parsing (`build_sidecar_name`/`parse_sidecar_name`) — the builder
  refuses an invalid clash-avoiding number (`Err`) rather than writing an unreadable name
- Conformance-tested against `tests/fixtures/bcp47-language-policy-v1.json` — the same fixture
  file the PHP implementation runs against, so the two can never quietly disagree

### Audio identification + loudness (`meedya-fingerprint`)

- AcoustID API client with rate limiting and MusicBrainz recording extraction (fingerprint generation itself is behind the opt-in, non-default `chromaprint` Cargo feature)
- ReplayGain analyzer — EBU R128 loudness measurement, track + album gain

### Metadata providers (`meedya-providers`)

- Provider trait + capabilities system
- Rate limiting (`governor`-backed), credential storage, cover art helpers, fuzzy-match scoring
- In-repo `MetadataProvider` implementations, one per external service, each behind its own `provider-<name>` Cargo feature: MusicBrainz, Spotify, Apple Music, Deezer, TMDB, TheTVDB, OMDb, Apple TV, iTunes Store, Apple Podcasts, ISRC, EIDR, ISWC
- `lucene` module — Lucene/Solr query escaping used by the MusicBrainz-backed providers (MusicBrainz, ISRC, ISWC), hardened for MusicBrainz's Solr 9→10 search upgrade (2026-11-30)
- MusicBrainz free-text search strips a trailing parenthetical/bracket group from title/artist (e.g. "(2011 Remastered Version)", "[Live]") before phrase-quoting, to mitigate a recall miss against MusicBrainz's canonical (unsuffixed) titles — live-service validation tracked in issue #69

### Database integration (`meedya-db`)

- MeedyaDB API client (`api.meedya.tv/v1`) — search, match, lookup
- Shared `Track` / `Album` / `Artist` record types
- `DbExporter` trait for multi-backend export

See [`docs/integration-assessment.md`](docs/integration-assessment.md) for the original cross-project analysis and [`docs/cross-repo-issues.md`](docs/cross-repo-issues.md) for pre-drafted integration issues per downstream app.

## API documentation

This is a Rust library workspace, not a web service — there is **no HTTP server, no REST endpoints, and no Swagger/OpenAPI specification**. API documentation is maintained in two complementary forms:

- **[`docs/API.md`](docs/API.md)** — curated internal API specification for partner-app developers. Per-crate public surface, common workflows, integration patterns, stability tiers.
- **`cargo doc`** — exhaustive auto-generated reference:

  ```bash
  cargo doc --workspace --no-deps --open
  ```

External APIs that crates *consume* (AcoustID, MusicBrainz, LRCLIB, MeedyaDB) have their own specs maintained outside this repository.

## Platform Support

macOS · Windows · Linux · Raspberry Pi (armv7/arm64) · iOS · iPadOS · visionOS

## App Store Compatibility

The `mp4ameta`-backed surface in `meedya-metadata` is sandbox-safe (no subprocess spawning). When App Store distribution is the target, prefer it over the `lofty`-backed surface or `meedya-codecs` integrations that shell out to FFprobe/MediaInfo. Feature flags on `meedya-core` will scope what's compiled in.

## Repository Layout

```text
Cargo.toml                          # Workspace root with shared dependencies
crates/
  meedya-analysis-block/            # .meedyameta analysis block (+ helper program)
  meedya-codecs/                    # Codec/container/HDR/spatial enums + detection
  meedya-composition/               # PROVISIONAL several-video-tracks model (alternates, PiP, grids)
  meedya-core/                      # Facade with feature flags
  meedya-db/                        # MeedyaDB API client + media models
  meedya-fingerprint/               # AcoustID + ReplayGain
  meedya-lang/                      # Media Language & BCP 47 Policy (MWBM-MEDIA-LANG)
  meedya-library-import/            # iTunes XML, CUE sheet importers
  meedya-lyrics/                    # LRCLIB client, LRC I/O, sidecar
  meedya-metadata/                  # Tag registry, mp4ameta + lofty surfaces
  meedya-providers/                 # Provider framework (traits, rate limit, cover art)
  meedya-tags-extended/             # DJ metadata foundation (lofty-based)
bindings/
  swift/                            # Swift Package (planned)
  wasm/                             # WebAssembly target (planned)
docs/
  API.md                            # Internal API spec for partner apps
  integration-assessment.md         # Original cross-project duplication analysis
  cross-repo-issues.md              # Pre-drafted GitHub issues for downstream apps
.claude/
  CLAUDE.md / CONTEXT.md            # Project state + architecture for Claude Code sessions
  HANDOFF.md                        # Session-resumption state (read second, after CLAUDE.md)
  HISTORY.md                        # Append-only session log
  MEMORY.md / PROMPTS.md            # Durable facts + reusable task templates
```

## License

MIT. See [LICENSE](LICENSE).
## Media preservation planning

See [the application media preservation requirements](docs/media-preservation-integration.md) for proposed responsibilities, native caption protection, timelines, metadata, track relationships and verification. These are development requirements, not claims of implemented support.
