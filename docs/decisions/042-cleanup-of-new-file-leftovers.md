# D-042 · Clean-up of leftovers from saving new files: own names only, nothing that holds the only copy

- **Date:** 2026-12-21
- **Question:** which temporary files from publishing and holding may the clean-up remove, and when?
- **Answer:** applied from the plan (step 10) and the owner's principles (never lose the only good copy; when unsure change nothing and report). **Not an owner answer; the owner may overrule.**
  - Only files with our own temporary name (`.meedya-<kind>-…tmp`, kinds `new` and `hold` added) whose owner record shows no live owner are considered.
  - Old enough: 24 hours by default; 7 days on a network drive (or one that cannot be identified), unless the owner record shows this machine and a process that has ended.
  - A temporary of a new file whose final name is missing is kept and reported (`HoldsMissingName`), because half-written media cannot be told from a complete side file. It is removed only if empty.
  - Without a record store, `new` and `hold` temporaries are kept. A record that needs the temporary, or a record that cannot be read, keeps it.
  - The "live" list is keyed by folder and name, not name alone (fixes #133).
- **Rules out:** removing a temporary by age alone; guessing that a missing name means abandoned.
- **Implemented in:** `src/leftovers.rs`, `src/leftovers/cleanup_tests.rs`, `src/publish/cleanup_kill_tests.rs`.
- **Supersedes:** nothing. **Issues:** #125, #133
