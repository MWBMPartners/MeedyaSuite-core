# D-018 · This saving is the standard for every MeedyaSuite app

- **Date:** 2026-11-30
- **Question:** does the safe saving apply to one app or to all?
- **Answer:** to all: MeedyaDL, MeedyaConverter, MeedyaManager and any later app use the library mechanism. The folders, retry limits and storage of the pending list are the app's.
- **Rules out:** an app saving media tags by its own route; `meedya-tags-extended` staying on its own saving (it must move: #121).
- **Implemented in:** `docs/tags.md`.
- **Issue:** #115
- **Supersedes:** nothing.
