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

### SG-0003: READMEs Drift to Aspirational After a Repo Matures

- **Date**: 2026-06-06
- **Discovered During**: `/qor-research` (README upcycle to bicameral-integrations gold standard)
- **Pattern**: When authority/runtime is extracted from a scaffold and a repo matures past "architecture-first," its READMEs silently become stale and aspirational. In `bicameral-bot`: the root `README.md` still declares the repo "architecture-first" and lists shipped capabilities (daemon, gateway, ToolRequest dispatch, local grounding, event-store adapters, dashboard) as "planned," and `runtime/README.md` documents a ZeroClaw *import plan* (`third_party/zeroclaw`) even though the runtime is fully extracted into `crates/bicameral-runtime` (154 passing tests). The genesis branch's READMEs are themselves stale — root +31 / protocol +72 / schemas +61 lines behind `origin/dev`.
- **Correction**: Upcycle docs against the **canonical branch** (`dev`), describe shipped capability in shipped-reality tone, and adopt the gold-standard discipline of *earned, ADR-cited claims* plus a *Repository Layout block that mirrors the real `git ls-tree` output*. Never link/badge files that do not exist (`CONTRIBUTING.md`/`SECURITY.md`/`CHANGELOG.md` are absent in the bot).
- **Evidence**: `README.md` ("## Status … architecture-first"); `runtime/README.md` ("imports ZeroClaw as a pinned upstream submodule"); `git ls-tree origin/dev` (crates/, dashboard/, src/, tests/ unlisted in layout); gold standard `bicameral-integrations/README.md`.
- **Audit linkage**: prevents a `documentation-mismatch` finding when README claims are checked against the implemented surface.
