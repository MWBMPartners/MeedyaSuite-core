# D-047 · A macOS alias is followed to its file when saving tags

- **Date:** 2026-12-21
- **Question:** a macOS alias is a small file that points to another file. D-044 refused to save through one. Should saving follow the alias, as it does a symbolic link?
- **Answer:** decided by the owner on 21 December 2026 (asked for the open item "not done in core" to be done): follow it. The file the alias points to is changed; the alias stays exactly as it was.
- **Rules out:** changing or replacing the alias file itself; mounting a drive or asking the person anything to find the target.
- **What changes:** `fsx::resolve_mac_alias` uses the system's own call (`NSURL URLByResolvingAliasFileAtURL`, through the safe methods of `objc2-foundation`, MIT, already in the build through `trash`; macOS only). `Target::open` and the entry points that read the file first (`write_tags`, `write_registry_tags_with`) follow aliases (up to 16 in a row). The target's other hard-linked names are searched and changed with it, as for any file. An alias whose file cannot be found, or that points round in a circle, is still refused (`SaveError::IsAlias`, message changed). A new file that replaces an alias at its final name already holds the alias by renaming (`publish::hold`); a test now covers it.
- **Implemented in:** `src/fsx.rs`, `src/fsx/unix.rs`, `src/safe_save.rs`, `src/tag_io.rs`; tests `tests/mac_alias.rs`, `publish/hold_tests.rs`, `gap_tests.rs`.
- **Supersedes:** the alias line of D-044 (the rest of D-044 stands). **Issue:** #125
