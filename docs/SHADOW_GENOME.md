# Shadow Genome

Persistent memory for mistakes, drifts, and corrected assumptions discovered by Qor-logic phases.

## Entries

### SG-0001: Public Docs Are Product Surface

- **Date**: 2026-06-02
- **Discovered During**: `/qor-bootstrap`
- **Pattern**: Generic public-repo bootstrap templates can recommend ignoring `docs/`, but this repository uses `docs/` for ADRs, research, plans, specs, and governance DNA.
- **Correction**: Do not add `docs/` to `.gitignore` for bicameral-bot. Protect local scratch directories and AI/session files instead.
- **Evidence**: Existing public documentation under `docs/adr/`, `docs/research/`, `docs/plans/`, and `docs/specs/`.

### SG-0002: "Git-Backed Event Store" Is a Drift-Prone Term

- **Date**: 2026-06-02
- **Discovered During**: `/qor-research` (evolution tasks)
- **Pattern**: The phrase "git-backed event store" is described three incompatible ways: the README promises `.bicameral/decisions/N.yaml` materialization, MCP v0.2 spec §4.2 specifies a `.bicameral/events/<timestamp>-<event-type>-<short-id>.yaml` + materialized-directory layout, and the actual adapter persists a single `events.jsonl` (`crates/bicameral-runtime/src/event_store_adapters/git.rs:13`). Replay materializes decisions in memory only — no on-disk materialized state files exist.
- **Correction**: Future plans/research must cite the *implementation* shape (`events.jsonl`) and explicitly flag the README and spec §4.2 layouts as not-yet-built. The materialization-path decision (BACKLOG D1) is unresolved.
- **Evidence**: `git.rs:13`; `replay.rs:102`; `docs/specs/mcp-integration-v02.md:419-437`; `docs/BACKLOG.md:12`.
- **Audit linkage**: prevents an `infrastructure-mismatch` VETO when a future `/qor-plan` cites the materialization layout.
