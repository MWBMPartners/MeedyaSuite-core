# D-008 · Files with several hard links are saved in place

- **Date:** 2026-11-30
- **Question:** swapping in a new copy would leave a file's other hard-linked names on the old content. How are such files saved?
- **Answer:** in place, as before safe saving, documented as having no crash protection. Everything else keeps safe saving.
- **Rules out:** breaking hard links; claiming crash protection for these files.
- **Implemented in:** `src/safe_save.rs`, `docs/tags.md`.
- **Issue:** #115
- **Supersedes:** in part D-005.
- **Superseded by:** D-015
