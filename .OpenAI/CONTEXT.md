# Codex / OpenAI — Project Context

> Codex-side mirror. The **canonical** architecture snapshot is [`../.claude/CONTEXT.md`](../.claude/CONTEXT.md),
> and the live state of work is [`../.claude/HANDOFF.md`](../.claude/HANDOFF.md) §0. This file is a short
> orientation so Codex can start without reading everything. Last updated: 2026-12-31.

## What this is

A Rust library (14 crates, a "workspace") shared by the MeedyaSuite apps — MeedyaDL,
MeedyaManager, MeedyaConverter and others. It has **no web server and no web API**; partner apps
use it as a code dependency. Its contract with those apps is [`docs/API.md`](../docs/API.md).

## Where things stand (2026-09-23)

- Working branch `feature/work-in-progress`, well ahead of `main`, **no PR open yet**. The PR will target `main` (owner-confirmed 2026-09-23).
- Latest work: new crate `meedya-audio-analysis` (tempo and musical key detection, issue #16),
  built and reviewed by Claude on 2026-09-09. **A Codex review of that work is the next step.**
- Separate branch in flight (from 2026-09-28): `feature/bcp47-language-policy`, the shared
  language policy MWBM-MEDIA-LANG (issue #99). Its latest round is revision 12, acting on
  Codex's review of revision 11 (`cd3ca07..0e43b14`); commits after `0e43b14` are not yet
  reviewed. See `.claude/HANDOFF.md` §0.0.
- 2026-12-30, branch `work/140-lane-mp4-save`: step 10 (saving an MP4/MOV layout, `mp4_save`, D-066) is built; findings of a Codex review fixed, not yet re-reviewed. See `.claude/HANDOFF.md` §0.
- 2026-12-30, branch `work/140-lane-policy`: the MP4/MOV reader reads files that mark no track (D-071, issue #203), not yet reviewed.
- 2026-12-30, branch `work/140-lane-policy`: the conflict-order part of plan step 9 is built, not yet reviewed. See `.claude/HANDOFF.md` §0.
- 2026-12-30, branch `work/140-lane-model`: step 1 of `docs/plans/issue-140-170-171-plan.md` (model fixes in `meedya-composition`) is built, not yet reviewed. See `.claude/HANDOFF.md` §0.
- 2026-12-30, branch `work/140-lane-mp4-bytes`: step 8 (MP4/MOV byte calculation, `mp4_write`) is built; its review findings are fixed, not yet re-reviewed. See `.claude/HANDOFF.md` §0.
- Full status board and open questions: `.claude/HANDOFF.md` §0.

- Branch `work/140-lane-manifest` (2026-12-30): plan steps 3 to 5 built (`meedya-sidecar` reads, matches, edits and writes a manifest; shared examples pass); review and re-check findings fixed, the latter not yet re-reviewed.

`.meedyameta` work (issues #140, #170, #171; plan `docs/plans/issue-140-170-171-plan.md`): see
`.claude/HANDOFF.md` §0.
- Issue #140 step 7 (2026-12-30): `meedya-sidecar` feature `files` loads, saves and checks a sidecar (D-060). Built; review findings fixed, not yet re-reviewed (data-loss risk).
- Issue #140 step 9, old-file part (2026-12-30): `.meedya.json` is read only and can be carried into a sidecar entry (`meedya-sidecar` feature `extended-tags`, D-062). Built; not yet reviewed.
- Plan step 14 (2026-12-31): round trip test and player measurement (`docs/checking.md`); the plan is built, not merged, reviews outstanding.
- Plan step 11 (2026-12-31): `meedya-sidecar` feature `presentation` stores, reads and carries the layout record (PROVISIONAL; D-063, D-064). Built; review findings fixed, not yet re-reviewed.
- Plan step 13 (2026-12-31): the output plan uses the layout record (`RecordPlace`, `kept_in_record`, `record_place`, D-067). Built; review findings fixed; not yet re-reviewed (see `.claude/HANDOFF.md` §0).
- Plan step 12 (2026-12-31): `compare_with_file` compares that record with what the file states; the file wins one property group at a time (D-065), each label on its own (D-072), a role flag of 0 as absent (D-073), reference-only items in neither view (D-074). Review findings fixed, not yet re-reviewed.
- Issue #140 step 6 (2026-12-30, branch `work/140-lane-companion`): new `meedya-metadata::companion`,
  safe reading and writing of the file beside a media file. Built; review findings fixed, not yet re-reviewed (data-loss risk).

## Languages, tracks, subtitles and lyrics (mandatory)

Work touching language tags, translations, audio or subtitle tracks, lyrics, track order or
naming, language preferences or accessibility roles MUST follow
[`docs/standards/media-language-bcp47-policy.md`](../docs/standards/media-language-bcp47-policy.md)
(policy `MWBM-MEDIA-LANG`) — the master copy lives in this repository. See the matching
section in [`.claude/CLAUDE.md`](../.claude/CLAUDE.md); the rules are not repeated here.
