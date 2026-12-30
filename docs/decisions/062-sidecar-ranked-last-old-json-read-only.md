# D-062 · The `.meedyameta` sidecar is a source of its own, ranked last; the old `.meedya.json` is read and kept, no longer written

- **Date:** 2026-12-30
- **Question:** where does the sidecar come in the order of conflicting tag values, and what happens to the old `.meedya.json` files?
- **Answer:** applied from the plan (`docs/plans/issue-140-170-171-plan.md`, parts 2.1 and 4.1), following MeedyaMuxer D-255 and D-260; not an owner answer for this repository; the owner may overrule.
  - **The sidecar ranks below every source inside the media file.** `MeedyaMeta:*` tags inside the file keep their place. Preferring the sidecar is a policy the caller chooses, never the default.
  - **The old `.meedya.json` is read, never written, changed or deleted.** A newer or unreadable one is reported and left alone.
  - **What it holds can be carried** into an entry that already describes the media file, as the extension `com.meedyasuite.extended-tags`, version 1, marked draft. Fractions are written as the shortest text that reads back to the same number; one that is not finite is refused.
  - **Carrying twice changes nothing** (the old file's SHA-256 is stored). Tags already there from another source are kept, and the carry is refused.
- **Rules out:** treating in-file tags as the sidecar; deleting old files; replacing carried tags with another old file's.
- **Implemented in:** `crates/meedya-tags-extended/src/{model.rs, conflict_policy.rs, sidecar_json.rs}`, `crates/meedya-sidecar/src/extended_tags.rs`.
- **Supersedes:** nothing. **Issues:** #140.
