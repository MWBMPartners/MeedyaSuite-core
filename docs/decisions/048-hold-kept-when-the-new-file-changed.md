# D-048 · A held original is kept, and reported as needing a person, when the new file changed and there is no Trash

- **Date:** 2026-12-21
- **Question:** on a drive with no Trash, a held original is deleted after its period only if the app confirms the new file is still the recorded one (D-038). If the person edited the new file since, what then? Silently keeping it for ever hides a file nobody will look at; deleting it could lose the only good copy.
- **Answer:** applied from the owner's principles (never lose the only good copy; when unsure change nothing and report), not an owner answer; the owner may overrule. The held original is kept. `expire_holds` reports it every time as `KeepWhy::NewFileChanged` (the new file is no longer the recorded one) or `NewFileNotConfirmed` (the app said no), and `KeepWhy::needs_person()` is true for both, so an app can show it as "needs your decision" instead of retrying quietly. The person settles it with `delete_held_now` (they accept the loss) or `put_back` (the original returns, never over anything). A held name that cannot be looked at (a permission or drive fault, not "not found") is `KeepWhy::Unreadable` and is never treated as gone.
- **Rules out:** deleting the held original of an edited file by itself; keeping it with no report; treating any error as "the file is gone".
- **Implemented in:** `src/publish/expiry.rs`; tests in `src/publish/expiry_tests.rs`.
- **Supersedes:** nothing.
- **Builds on:** D-038. **Issue:** #125
