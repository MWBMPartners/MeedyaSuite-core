# Learnings from MeedyaMuxer for MeedyaSuite-core

Written 26 December 2026. MeedyaMuxer (our private proof-of-concept app) is where new MeedyaSuite ideas are tried first, and what it learns is passed on (its decision D-306). "D-" numbers below are MeedyaMuxer decision numbers.

**Not verified.** Everything below passes MeedyaMuxer's automated tests, mostly on made-up files. Nobody has yet tried the new screens by hand, HDR10+ or Dolby Vision on real films, the media-server apps (Plex, Jellyfin, Synology) with its output, or a real disc saved end to end. Treat it as a strong starting point, not proof.

## What to move here (suggestions, not decisions)
MeedyaSuite-core is Rust and MeedyaMuxer's worker is Python, so moving a part means writing it again and testing it against the same examples. One route already works: a small helper built from core and shipped inside the app (D-389).

| Part | Notes | Issue |
|---|---|---|
| Subtitle and caption writer (SRT, WebVTT, TTML, ASS, MP4 text) | Easiest to move: no ties to the app (D-449) | #152 |
| Picture-subtitle clean-up and correction table | Reading the letters stays in each app (Apple Vision) | #142 |
| Packet fingerprint comparison | Beside the existing file check; today that does not say it compares with an original | #142 |
| Safe publishing of new files | Compare with core's own rules before porting; do not port ours over them | #125 |
| Library names, subtitle names, "is this file ours?" | So every app makes and recognises the same names | #117 |
| Match ranking for lookups | `meedya-providers` | #142 |
| `.meedyameta` reader and writer | Use the shared examples in `tests/vectors/meedyameta/` | #140 |
| Immersive sound tags and Auro-3D detection | D-012, D-051, D-069 | #136 |
| Eclipsa Audio (IAMF) rules | D-309, D-392 to D-397 | #143 |
| Picture-shape signals and black bars | | #137, #153 |
| HDR measuring and Dolby Vision rules | Once tried on real films | none yet |
| MP4 index and chapter writing | Later; large and delicate, move with all its tests | none yet |

## Watch
Core is public and MIT-licensed. MeedyaMuxer has no licence file, so moving its code here makes that code public: it needs a licence check and the owner's yes each time (D-307). Core's own saving rules are newer and stricter than ours in places; treat them as the starting point.

## Ways of working that paid off
- One file per decision, searched before asking the owner anything (D-215).
- A strong model plans and reviews; a cheaper model builds.
- Hand over internal test builds first and run the long full checks afterwards (never for a published build).
- Compile with the real build options; a plain type check misses some errors.
- Build numbers only go up and never reset for a new version (D-225); update checkers depend on it.
- One order for every option: the choice for this file, then app Settings, then the built-in default (D-518). A privacy permission is the exception: Settings is a limit one file cannot override (D-548).
- Publish in one safe step: keep old files aside until everything has worked, then move them to the Trash last (D-395, D-399).
- Replace a file only when it is provably ours: a manifest naming this video, or a folder with no manifest and no other video. A similar file name proves nothing. If in doubt keep both and say so (D-555, D-556).
- Refuse early: find name clashes and lack of space before the long copy starts (D-142).
- One grouped pull request for dependency updates per target (D-406).
- Tag blocked work `blocked: no decoder or encoder` or `blocked: licence or patent` (D-308).

## Mistakes to avoid
- Checking a large MP4 searched the whole index again for every chunk; an 11 GB file took over 90 minutes. Walk the index once and keep a speed test with a file that has very many chunks.
- Never take "finished without error" as proof. FFmpeg once reported success for Eclipsa Audio with the sound in the wrong order, and kept a lone late chapter's own length. Read the file back and compare with the plan (D-558).
- A file rule that works with one title in a folder can destroy files when several titles share it. Test every file rule both ways (D-376, D-553, D-555).
- A subtitle file was trashed because a later run did not make it, and it was the only copy. Trash a file only after its replacement is published (D-556).
- Re-runs added another numbered copy of the same subtitle, and a hidden working folder was counted as another title. Compare contents before numbering; skip hidden folders (D-557).
- A new module left out of the app's copy list stopped the worker starting. Test by loading the program from a folder made only from that list.
- Running Python inside a signed app left a cache folder and broke the signature. Use `python3 -B` there and check the signature last.
- Helpers compiled on first use fail on a Mac without developer tools. Build and sign every helper into the app.
- Remembering every option froze old Settings values into new batches. Remember only what the person changed.
- Test builds quietly took an old FFmpeg by default. Print which tool was used and fail if it lacks a needed part.
