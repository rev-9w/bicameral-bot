# Research Brief

**Date**: 2026-06-02
**Analyst**: The Qor-logic Analyst
**Target**: Potential and pending tasks for the evolution of the Bicameral Bot
**Scope**: Open GitHub issues, ADR follow-ups, the MCP v0.2 implementation sequence vs. actual source state, the governed backlog, and Promise↔Reality drift in the local-governance runtime.

---

## Executive Summary

Bicameral Bot's evolution is governed by one master roadmap — the MCP v0.2 spec (`docs/specs/mcp-integration-v02.md` §7), a nine-step build sequence — and a set of ADR follow-ups. Steps 1–6 are **already shipped** (closed issues #45–#51, #54: git event store, grounding baseline, candidate promotion, source-only preflight/history/search, verified file-range bindings, Rust tree-sitter SymbolResolver). The frontier sits at **step 7–8**: `ComplianceEvaluator` is specified and its enum exists but nothing produces a verdict — every decision reports `Ungrounded` (`crates/bicameral-gateway/src/routes.rs:1169`, test `preflight_returns_ungrounded_compliance` at `:2037`), tracked by **open issue #52** (agent-running). The MCP tool surface itself (`bicameral.*` routes/service methods) is **unexposed**, tracked by **open issue #53** (agent-blocked). One genuine **DRIFT** is confirmed and compounds the backlog's D1: the git adapter persists a single `events.jsonl` (`crates/bicameral-runtime/src/event_store_adapters/git.rs:13`), which diverges from *both* the README's promised `.bicameral/decisions/N.yaml` materialization *and* the v0.2 spec §4.2 `.bicameral/events/<…>.yaml` + materialized-directory layout. Beyond v0.2, the roadmap names multi-language symbol grounding, SurrealDB substrate, and external integration connectors as greenfield (no `bicameral-integrations` crate exists; no SurrealDB dependency).

## Findings

### Category 1 — Open work items (GitHub, 3 open issues)

| # | Title | Labels | State in source | Citation |
|---|-------|--------|-----------------|----------|
| #52 | Implement ComplianceEvaluator for reflected/partial/drifted/pending | enhancement, agent-task, **agent-running** | Enum exists, verdict hardcoded `Ungrounded` | `crates/bicameral-gateway/src/routes.rs:1169`; algorithm spec `docs/specs/mcp-integration-v02.md:361-383` |
| #53 | Expose bot-side MCP contract routes or service methods | enhancement, agent-task, **agent-blocked** | Runtime services exist (`preflight.rs`, `history.rs`, `search.rs`) but no MCP tool surface binds them | `crates/bicameral-runtime/src/preflight.rs:3`; spec tool list `docs/specs/mcp-integration-v02.md:43-52` |
| #6 | RFQ response: ingest integration protocol v0.1 | documentation | Documentation deliverable | — |

### Category 2 — MCP v0.2 build sequence: done vs pending (`docs/specs/mcp-integration-v02.md:618-631`)

| Step | Item | Status | Evidence |
|------|------|--------|----------|
| 1 | Git-backed event store + replay/materialization | **DONE (partial)** | `event_store_adapters/git.rs`; replay promotes in-memory (`replay.rs:102,135`). On-disk YAML materialization NOT implemented — see DRIFT D1 below |
| 2 | Source evidence pipeline (`Source`/`SourceSnapshot`/`SourceEvidence`) | **DONE** | `crates/bicameral-api/src/source.rs`, `evidence.rs`; closed #45 |
| 3 | Ingestion Gate with mandatory `evidence_refs` | **DONE** | gateway ingest route `routes.rs:53`; closed #45 |
| 4 | Promotion path (`accept_candidate`→proposed, `approve_signoff`→approved) | **DONE** | `replay.rs:448,464` (tests); closed #47 |
| 5 | SnapshotResolver + FileInspector | **DONE** | `grounding.rs`; closed #46 |
| 6 | SymbolResolver (tree-sitter) | **DONE — Rust only** | `symbol_resolver.rs`; closed #50; multi-language deferred (ADR-0012) |
| 7 | BindingValidator + **ComplianceEvaluator** | **PARTIAL** | `bind_to_code.rs` materializes verified bindings (#49 closed); ComplianceEvaluator **pending → #52** |
| 8 | **MCP tools** (`bicameral.ingest/preflight/bind/review/history/search`) | **PENDING → #53** | source-only runtime exists; MCP surface unexposed |
| 9 | Dashboard wiring to materialized state | **DONE** | closed #51; shows `ungrounded` pending step 7 (spec §1.1) |

### Category 3 — ADR-0012 symbol-grounding follow-ups (`docs/adr/0012-rust-symbolresolver-boundary-and-followups.md:25-31`)

Explicitly enumerated as future work items, none yet ticketed beyond the Rust slice (#50):

1. Real OSS Rust corpus validation that runs deterministically or opt-in without slowing CI (`:27`).
2. Resolve **qualified** Rust symbol names beyond file-local names (`:28`).
3. Connect verified symbol results into `bind_to_code` materialization once the symbol-evidence contract stabilizes (`:29`) — `bind_to_code.rs` currently materializes file/range bindings via `FileInspector`, not symbol-grounded results.
4. Decide whether current-`HEAD` validation suffices or historical/non-`HEAD` `GraphSnapshot` blob inspection is needed (`:30`).
5. Decide when reference captures (calls, impls) become graph edges vs. skipped/advisory data (`:31`).
6. Per-language expansion (TypeScript, Python, Go, Java, C#) — each requires its own capture-kind audit, corpus strategy, evidence-state expectations, and follow-up issue (`:14`). The v0.2 spec §3.4 lists Rust/TS/Python as the initial target (`:356`).

### Category 4 — Deferred v0.3+ scope (greenfield)

- **MCP `bicameral.dashboard` tool** — deferred v0.3 (`docs/specs/mcp-integration-v02.md:58`).
- **Integration connectors** — GitHub PR/issue, Linear, Slack, Meeting transcript, all "Planned v0.3 via `bicameral-integrations`" (`:567-570`). **The `bicameral-integrations` crate does not exist** (verified: 6 crates, none named integrations).
- **SurrealDB substrate / local materialization cache** — deferred; **no SurrealDB dependency present** (verified). Intended as additive substrate swap, not rewrite (`:460-466`).
- **Import/caller/callee graph traversal (SymbolDB)** — explicitly "Not in v0.2" (`:396`).
- **Collision-aware MCP fields** — #13 (collision-check ADR) is **CLOSED** → ADR-0011 known-evidence release valve; remaining additive surface is `conflicts` field in preflight and collision-aware review gating (`:608-614`).

### Category 5 — Governed backlog (`docs/BACKLOG.md`)

- **[S2]** "Run `/qor-audit` before implementation" — **RESOLVED this session** (META_LEDGER Entry #3, verdict PASS).
- **[S1]** Branch protection for `main`/`dev` — operator/infra task, outside the repo (`BACKLOG.md:7`).
- **[D1]** Materialization-path decision — **CONFIRMED as live drift** (see below) (`BACKLOG.md:12`).
- **[B1]** Expand `docs/FEATURE_INDEX.md` rows (currently 0 entries, `FEATURE_INDEX.md:11`); **[B2]** repo security policy; **[B3]** keep protocol docs ↔ Rust API types synced.
- **[W1]** External secret scanner; **[W2]** generated schema artifacts from Rust protocol types when protocol stabilizes.

### Category 6 — Code health

No real incompleteness markers in Rust source: a full scan for `TODO|FIXME|unimplemented!|todo!()|HACK|XXX` returned **0** functional markers (one benign descriptive comment at `crates/bicameral-gateway/src/routes.rs:552`). Pending work is roadmap- and issue-driven, not littered through the code — a healthy signal for an architecture-first project.

## Blueprint Alignment

| Blueprint Claim (`docs/ARCHITECTURE_PLAN.md`) | Actual Finding | Status |
|----------------------------------------------|----------------|--------|
| Runtime "materializes decisions through adapters" (`:73`) | Replay reconstructs decisions **in memory** (`replay.rs:102`); git adapter persists only `events.jsonl`, no on-disk materialized `decisions/` | **MATCH** (plan is adapter-neutral; no YAML path asserted) |
| README/D1 promise `.bicameral/decisions/N.yaml` first-class path | Git adapter stores single `events.jsonl` (`git.rs:13`); spec §4.2 itself specifies a *different* `.bicameral/events/<…>.yaml` layout (`:419-437`) | **DRIFT** (three-way: README vs spec vs implementation) |
| Mods return "evidence/advisories only … must not directly create canonical decisions" (`ARCHITECTURE_PLAN.md:91`) | `bicameral-mods` crate present; advisory boundary is an architectural invariant to preserve as connectors land | **MATCH** (watch on v0.3 connector work) |
| ComplianceState is a first-class governance signal (5 values, dashboard surface) | Enum exists (`candidate.rs:68`, `dashboard.rs:61`) but evaluator absent; always `Ungrounded` | **DRIFT** (Promise-without-Reality; tracked #52) |
| Dependency set is fixed (`ARCHITECTURE_PLAN.md:108-124`) | v0.3 roadmap implies future `bicameral-integrations` crate + possible SurrealDB — not yet in the contract | **MATCH today; plan will need amendment at v0.3** |

**DRIFT callouts requiring remediation:**
1. **Materialization layout (D1)** — README, MCP v0.2 §4.2, and the git adapter describe three different on-disk shapes. Until reconciled, "git-backed event store" means different things in docs vs. code.
2. **ComplianceState Promise-without-Reality** — a governance-grade signal that is structurally present but semantically inert; #52 is the in-flight fix.

## Recommendations

1. **P0 — Land #52 (`ComplianceEvaluator`)**: it is the single highest-leverage item — it unblocks the dashboard's real value (step 9 already wired) and turns a Promise-without-Reality into Reality. Implement the §3.3 minimum-viable algorithm (`docs/specs/mcp-integration-v02.md:367-383`). Next phase: `/qor-plan`.
2. **P0 — Resolve D1 materialization drift** before #53 hardens the public MCP surface on top of an undecided substrate layout. Decide: is `events.jsonl` the canonical event log (and README/§4.2 YAML layouts are aspirational), or should the adapter emit the spec'd `.bicameral/events/<…>.yaml` + materialized dirs? Route to `/qor-organize` if it becomes a topology question.
3. **P1 — Unblock #53 (MCP tool surface)**: its `agent-blocked` label likely reflects the #52 + D1 dependencies; sequence it after both. Expose `bicameral.*` as thin clients over existing runtime services (`preflight.rs`, `history.rs`, `search.rs`, `bind_to_code.rs`).
4. **P1 — Ticket the ADR-0012 follow-ups** (qualified-symbol resolution, symbol-grounded `bind_to_code`, non-HEAD snapshots, reference-edge policy) as discrete issues so the symbol-grounding roadmap stops living only in an ADR Consequences list.
5. **P2 — Seed `docs/FEATURE_INDEX.md` (B1)** during the first `/qor-implement` cycle so feature coverage is tracked from the frontier forward.
6. **P2 — Defer SurrealDB and `bicameral-integrations`** explicitly to a v0.3 ARCHITECTURE_PLAN amendment; do not let connector work erode the mods advisory-only boundary.

## Updated Knowledge

Recommended new `docs/SHADOW_GENOME.md` entry (SG-0002): the "git-backed event store" term is **drift-prone** — it is described three incompatible ways across README, MCP v0.2 spec §4.2, and `git.rs`. Future research/plans must cite the *implementation* shape (`events.jsonl`) and flag the spec/README layouts as not-yet-built, to avoid an infrastructure-mismatch VETO at audit time.

---

_Research complete. Findings are advisory — implementation decisions remain with the Governor._
