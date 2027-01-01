# Shared media track policy plan

## Goals

Give all Suite apps one language and track contract. Keep raw ISO/BCP 47 tags, canonical aliases, editable native display names, original titles, generated labels and track roles distinct. Prefer conventional regional wording such as Português brasileiro, Français canadien and British English where verified, with grammar appropriate to the language. Exact overrides take precedence. Use composed or registered labels when native data is unavailable.

Model stable source and output track IDs, original/companion provenance, requested and actual layout, default intent, alternate groups and acyclic fallback edges. Use language and role for matching. Treat layouts as preference signals. Track file-structure and device playback evidence separately. Keep file writes and platform tools in consuming apps.

## Work in order

1. Plan and independently review using the strongest tier at high effort. Build the versioned IANA/CLDR display data and override policy in [#99](https://github.com/MWBMPartners/MeedyaSuite-core/issues/99) on a suitable lower-cost tier at medium effort.
2. Add typed track identities, roles, labels and relationships to the shared schema in [#117](https://github.com/MWBMPartners/MeedyaSuite-core/issues/117). Add fixtures for legacy aliases, Matroska LanguageBCP47, MP4/MOV elng, known regional names, missing endonyms and ambiguous or mismatched fallback candidates.
3. Record preservation acceptance and evidence in [#110](https://github.com/MWBMPartners/MeedyaSuite-core/issues/110), under the shared project goal [#112](https://github.com/MWBMPartners/MeedyaSuite-core/issues/112). Coordinate with [Converter #551](https://github.com/MWBMPartners/MeedyaConverter/issues/551), [Manager #264](https://github.com/MWBMPartners/MeedyaManager/issues/264), and [Subtitler #19](https://github.com/MeedyaSuite/MeedyaSubtitler/issues/19).

## Reference notes

[MacRemuxHelper #8](https://github.com/MeedyaSuite/MacRemuxHelper/issues/8) contains file-level fallback and naming evidence. The helper supports editable language data and complete-tag overrides. Shared-library implementation and target-app playback remain separate acceptance work.


## MacRemuxHelper proof of concept and adoption

Add a shared, typed model for QuickTime track characteristics. Keep Original Content separate from default selection and companion provenance. Preserve authored and unknown characteristics. Add fixtures for public tagc values, translation and accessibility roles, source identity, ranking and fallback links.

The helper’s signed local MP4 fixture showed Main Program Content and Original Content checked in Subler for original video and audio. The wider mux, audio and subtitle evidence is recorded in the [MacRemuxHelper project plan](https://github.com/MeedyaSuite/MacRemuxHelper/blob/main/docs/PROJECT_PLAN.md). This is evidence for implementation and tests in this project. Track adoption in [MeedyaSuite-core #112](https://github.com/MWBMPartners/MeedyaSuite-core/issues/112).
