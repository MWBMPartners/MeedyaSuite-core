# D-038 · A hold ends after its period; only a confirmed new file lets a held file be deleted

- **Date:** 2026-12-21
- **Question:** when and how is a held original removed?
- **Answer:** applied from the plan (§3 step 8) and the standard (K7, K8, N3), not decided by the owner. The period (default 30 days, zero allowed) starts when the replacement completed; a hold with no completion record never expires. Where the drive has a Trash the file is moved there; a failed or unknown Trash keeps the file and retries. Where the drive positively has none, the file is deleted only after the app confirms the new file passes at least the default check and it is still the recorded file (same identity and fingerprint). The person may delete now or put a file back (never overwriting; a taken name gets a number). The app supplies the Trash move and kind check; defaults use the `trash` crate.
- **Rules out:** expiring an incomplete hold; deleting a held file on a drive without a Trash when the new file cannot be confirmed; putting back over an existing file.
- **Implemented in:** `src/publish/expiry.rs`
- **Issue:** #125
