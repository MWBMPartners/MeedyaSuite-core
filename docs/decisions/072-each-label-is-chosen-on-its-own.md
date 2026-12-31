# D-072 · Each label is chosen on its own: the file wins what it states, the record fills the rest (applied from principles; owner may overrule)

- **Date:** 2026-12-31
- **Question:** D-065 took a track's labels as one group. A file that states only a language (nearly every MP4 and Matroska track does) then hid the record's title and roles, such as audio description. What is the unit for labels?
- **Answer:** applied from principles (never lose what was said; the draft multiview standard's "only for what the native fields do not or cannot say"), not an owner answer; the owner may overrule.
  - **Language, "original", roles and title are each chosen separately.** The file's value wins where the file really states one; otherwise the record's is used.
  - **A difference is listed only where both state different values.**
  - **A value filled in by the container's rules, or a language of `und`, never beats a stated one.**
  - Preferring the record stays the caller's choice, per label.
- **Rules out:** one label from the file hiding the record's other labels.
- **Implemented in:** `crates/meedya-sidecar/src/compare.rs`.
- **Supersedes:** in part, D-065: labels as one property group. Its other groups stand. **Issues:** #170.
