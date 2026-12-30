# D-059 · The `.meedyameta` reader and writer is a crate of its own, `meedya-sidecar`, with its own strict scanner

- **Date:** 2026-12-30
- **Question:** where does the `.meedyameta` code of issue #140 live, and can it read the file with `serde_json::Value`?
- **Answer:** applied from the plan (`docs/plans/issue-140-170-171-plan.md`, parts 2.1 and 4.1), not an owner answer; the owner may overrule.
  - **One new crate, `meedya-sidecar`,** provisional while the format is a draft, following MeedyaMuxer's `docs/specs/meedyameta.md` at commit `243079a5`. No code is copied from that project.
  - **Not on by default:** `meedya-core` has a `sidecar` feature, in `full`, not in `default`.
  - **Its own scanner,** because the specification needs exact reason codes, member order kept and repeated member names refused, which `serde_json::Value` cannot give.
  - **Record IDs are checked when they are bound to a new file** (built in the plan's later steps).
- **Rules out:** a second `.meedyameta` parser elsewhere; changing `serde_json` for the whole workspace (such as `preserve_order`); forcing the provisional format on apps.
- **Implemented in:** `crates/meedya-sidecar/` (so far: the scanner, the value it returns and the reason codes), `crates/meedya-core`.
- **Supersedes:** nothing. **Issues:** #140.
