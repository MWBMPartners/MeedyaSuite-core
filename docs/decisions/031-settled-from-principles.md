# D-031 · Further points are settled from three principles

- **Date:** 2026-11-30
- **Question:** how are the remaining edge cases of safe saving to be settled?
- **Answer:** no more edge-case questions. In #123, fix what could lose or damage data. Settle the rest from the principles: never lose the only good copy; when unsure, change nothing and report; preferences are settings with the safe default. Record them as applied from principles and file other work as issues.
- **Rules out:** holding the change back for further questions; growing it with work that loses and damages nothing.
- **Implemented in:** applied from principles in this change: `SourceStore` is written only for an Apple Music answer (unsure where the file came from: leave it); a part-way save that can still be finished cannot be discarded; the folders a name search skips are the app's setting. Filed instead: #128, #129; other work stays on #121 and #125.
- **Issue:** #125 (and #115)
- **Supersedes:** nothing.
