# D-070 · A companion file with more than one name is read but never written

- **Date:** 2026-12-30
- **Question:** a `.meedyameta` file can have more than one name (hard links). Should writing it replace every name, as saving a media file does?
- **Answer:** applied from principles, not an owner answer; the owner may overrule. No: it is refused with a clear error (`hard-linked`), by the write and by the check before it, also when the second name appears during the write. Reading still works. A companion is also never saved in two steps: a drive that cannot swap a file in one step refuses it (`no-one-step`). Review found ways the several-name and two-step saves could lose a companion's only good copy, and a small text file with two names is rare enough that refusing costs little.
- **Rules out:** replacing a companion under several names; replacing one in two steps; changing only one of its names.
- **Does not change:** how media files with several names, or on such drives, are saved (D-008, D-022).
- **Implemented in:** `crates/meedya-metadata/src/companion.rs`, `safe_save.rs` (`publish_copy`).
- **Supersedes:** nothing. **Issues:** #140.
