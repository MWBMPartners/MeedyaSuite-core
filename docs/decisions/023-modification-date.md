# D-023 · The modification date becomes now, unless the app keeps it

- **Date:** 2026-11-30
- **Question:** what modification date does a saved file get?
- **Answer:** now by default, with a setting to keep the old one.
- **Rules out:** keeping the old date by default.
- **Implemented in:** `SaveSettings::keep_modification_time`.
- **Issue:** #115
- **Supersedes:** in part D-005 (timestamps preserved sensibly).
