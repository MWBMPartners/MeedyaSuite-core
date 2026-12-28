# D-035 · New files are published by core, never over another file

- **Date:** 2026-12-21
- **Question:** where does giving a new file its final name live, and who chooses a numbered name?
- **Answer:** applied from the plan (core-safe-writing-plan §5), not a separate answer from the owner. New-file writing lives in `meedya-metadata` (`publish`). Core chooses the numbered name at publish time, comparing ignoring case and Unicode form. The name is given by a rename that refuses to overwrite, else a hard link, else the L3 reservation; a drive with none refuses and keeps the finished file. A shortcut or symbolic link at the name counts as a taken name.
- **Rules out:** a rename that can overwrite; the app choosing a number before publish; replacing a shortcut.
- **Implemented in:** `src/publish/`, `src/fsx*`; [docs/API.md](../API.md#writing-new-files-meedya_metadatapublish).
- **Issue:** #125
