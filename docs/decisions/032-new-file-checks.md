# D-032 · New files are checked by one shared checker that runs FFmpeg

- **Date:** 2026-11-30
- **Question:** how does core check a new media file, and when may a file be called damaged?
- **Answer:** applied from principles under D-031 and the safe file writing standard's "Checking" section (C1 to C4); not a separate answer from the owner. One checker in `meedya-metadata`, behind the `ffmpeg` feature, runs the app's FFmpeg as a separate program: the quick check reads every packet without decoding, the full check decodes. The standard's depths are the defaults, and anything lower is not fully checked. A file is failed only on evidence about the file; a missing, crashing or silent tool, an unsupported format, a time limit or an unreadable file is "could not check". Where unsure, as with a length FFmpeg only estimates, the file is not failed and a note says what was not compared. A part that did not run is never reported as checked.
- **Rules out:** an app keeping its own competing checker; linking or shipping FFmpeg in core; failing a file because the check itself failed; changing or deleting a file from the checker.
- **Implemented in:** `crates/meedya-metadata/src/check/`; rules and commands in [docs/checking.md](../checking.md). Publishing, holding and the clash rules are not part of this.
- **Issue:** #125
- **Supersedes:** nothing.
