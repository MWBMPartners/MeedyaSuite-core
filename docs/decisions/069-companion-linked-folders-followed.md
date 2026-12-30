# D-069 · A linked folder on the way to a companion file is followed, by the check as by the write; a link at the file's own name is not

- **Date:** 2026-12-30
- **Question:** `check_writable` refused a linked folder while `write_companion` followed it. Which of the two is right?
- **Answer:** applied from principles, not an owner answer; the owner may overrule. Both follow linked folders, as the ordinary safe save does (a person's music folder is often a link to another drive, and refusing it would warn them of a problem that is not there). A link at the companion file's own name is still refused and never followed.
- **Rules out:** refusing a linked folder in either; following a link at the file's own name.
- **Implemented in:** `crates/meedya-metadata/src/companion.rs` (`check_writable`, `write_companion`), with `Target::open_named` in `safe_save.rs`.
- **Supersedes:** nothing. **Issues:** #140.
