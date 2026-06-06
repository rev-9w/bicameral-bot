# Research Brief

**Date**: 2026-06-02
**Analyst**: The Qor-logic Analyst
**Target**: Bicameral Bot repository genesis and local governance runtime
**Scope**: Current repo purpose, Rust workspace/API surface, runtime/gateway/dashboard flow, dependency chain, recent changes, and blueprint alignment.

---

## Executive Summary

Bicameral Bot is a local-first governance runtime whose current implementation already spans CLI commands, protocol/domain Rust types, event-store adapters, local grounding, HTTP gateway routes, and Svelte dashboard screens. The repo remains architecture-first in public positioning, but source code shows concrete implementation for evidence-backed ingest, review state, replay, preflight/search/history, and dashboard APIs. No blueprint-breaking drift was found for genesis; two follow-up risks remain: branch protection must be configured outside the repo, and the docs promise `.bicameral/decisions/N.yaml` while the current adapters include JSONL git storage that needs canonical-path confirmation.

## Findings

### Product Boundary

- The README defines Bicameral Bot as a local agent for software teams, optimized for spec alignment and code grounding, with local daemon plus gateway shape (`README.md:32`, `README.md:34`, `README.md:36`).
- Planned public/local capabilities include decision capture, local code grounding, preflight, review routing, Decision Ledger, gateway integrations, EM-safe mods, and cloud advisory mode (`README.md:102`, `README.md:103`, `README.md:104`, `README.md:105`, `README.md:106`, `README.md:107`, `README.md:108`, `README.md:109`).
- The repository explicitly states that protocol ownership lives here because the bot is the local authority boundary (`README.md:218`) and names the core object families (`README.md:220`, `protocol/README.md:7`).
- Status is still architecture-first: README says `README.md`, `CONTEXT.md`, `protocol/`, and ADRs define the product boundary implementation should follow (`README.md:262`).

### Rust Workspace and Dependency Chain

- The root package is `bicameral`, described as a "Local-first governance runtime for software teams" (`Cargo.toml:47`, `Cargo.toml:56`, `Cargo.toml:59`).
- Workspace crates are split by responsibility: protocol types (`crates/bicameral-api/Cargo.toml:2`, `crates/bicameral-api/Cargo.toml:8`), config/workspace discovery (`crates/bicameral-config/Cargo.toml:2`, `crates/bicameral-config/Cargo.toml:8`), runtime (`crates/bicameral-runtime/Cargo.toml:2`, `crates/bicameral-runtime/Cargo.toml:8`), gateway (`crates/bicameral-gateway/Cargo.toml:2`, `crates/bicameral-gateway/Cargo.toml:8`), EM-safe mods (`crates/bicameral-mods/Cargo.toml:2`, `crates/bicameral-mods/Cargo.toml:8`), and audit receipts (`crates/bicameral-audit/Cargo.toml:2`, `crates/bicameral-audit/Cargo.toml:8`).
- Dashboard tooling is Svelte/Vite/TypeScript with `dev`, `build`, `preview`, and `check` scripts (`dashboard/package.json:7`, `dashboard/package.json:8`, `dashboard/package.json:9`, `dashboard/package.json:10`, `dashboard/package.json:13`, `dashboard/package.json:15`, `dashboard/package.json:18`, `dashboard/package.json:19`).

### API Surface

- `DecisionCandidate`, promotion to `Decision`, and `DecisionLevel` are concrete Rust types (`crates/bicameral-api/src/candidate.rs:19`, `crates/bicameral-api/src/candidate.rs:38`, `crates/bicameral-api/src/candidate.rs:61`, `crates/bicameral-api/src/candidate.rs:129`).
- `BindingEvidence` and `GraphEvidenceState` are concrete evidence types (`crates/bicameral-api/src/evidence.rs:65`, `crates/bicameral-api/src/evidence.rs:126`).
- `GovernanceResult` is explicitly advisory in source comments and implemented as a serializable API type (`crates/bicameral-api/src/governance.rs:42`, `crates/bicameral-api/src/governance.rs:45`).
- `ReviewCommand` and `ReviewCommandKind` represent review actions (`crates/bicameral-api/src/review.rs:13`, `crates/bicameral-api/src/review.rs:40`).
- `EventStoreAdapter`, `EventType`, `IngestPayload`, and `BindToCodePayload` form the event-store interface and payload surface (`crates/bicameral-api/src/event_store.rs:17`, `crates/bicameral-api/src/event_store.rs:58`, `crates/bicameral-api/src/event_store.rs:114`, `crates/bicameral-api/src/event_store.rs:128`).

### Runtime, Gateway, and Dashboard

- CLI command modules exist for init, ingest, review, preflight, gateway, dashboard, doctor, mods, and service actions (`src/main.rs:24`, `src/main.rs:53`, `src/main.rs:110`).
- Workspace discovery and initialization are implemented in `bicameral-config` (`crates/bicameral-config/src/workspace.rs:8`, `crates/bicameral-config/src/workspace.rs:25`, `crates/bicameral-config/src/workspace.rs:41`), with default config in `schema.rs` (`crates/bicameral-config/src/schema.rs:9`, `crates/bicameral-config/src/schema.rs:35`).
- Runtime governance, grounding, replay, daemon lifecycle, and symbol resolution surfaces exist (`crates/bicameral-runtime/src/governance.rs:11`, `crates/bicameral-runtime/src/governance.rs:21`, `crates/bicameral-runtime/src/grounding.rs:23`, `crates/bicameral-runtime/src/replay.rs:33`, `crates/bicameral-runtime/src/daemon.rs:22`, `crates/bicameral-runtime/src/symbol_resolver.rs:57`).
- Memory, git, and drive-folder event-store adapters implement `EventStoreAdapter` (`crates/bicameral-runtime/src/event_store_adapters/memory.rs:9`, `crates/bicameral-runtime/src/event_store_adapters/memory.rs:27`, `crates/bicameral-runtime/src/event_store_adapters/git.rs:15`, `crates/bicameral-runtime/src/event_store_adapters/git.rs:27`, `crates/bicameral-runtime/src/event_store_adapters/drive_folder.rs:18`, `crates/bicameral-runtime/src/event_store_adapters/drive_folder.rs:44`).
- Gateway routes implement health, ingest, review, candidates, dashboard ingestion gate, dashboard ledger, history, search, preflight, and related review commands (`crates/bicameral-gateway/src/routes.rs:30`, `crates/bicameral-gateway/src/routes.rs:49`, `crates/bicameral-gateway/src/routes.rs:259`, `crates/bicameral-gateway/src/routes.rs:331`, `crates/bicameral-gateway/src/routes.rs:369`, `crates/bicameral-gateway/src/routes.rs:372`, `crates/bicameral-gateway/src/routes.rs:612`).
- Dashboard UI has an Ingestion Gate and Ledger View backed by gateway API calls (`dashboard/src/App.svelte:6`, `dashboard/src/lib/api.ts:12`, `dashboard/src/lib/api.ts:18`, `dashboard/src/pages/IngestionGate.svelte:7`, `dashboard/src/pages/LedgerView.svelte:3`).

### Recent Changes Audit

- Recent history shows active work on Rust symbol resolution, source-only preflight/search/history, dashboard replay, file-range binding evidence, replayable decision lifecycle, and event-sourced ingest (`git log`: `6b86171`, `b96058d`, `1126929`, `e366eb4`, `c1064d2`, `a219e2c`, `3c02dda`).
- Impact on genesis: HIGH for governance accuracy because the architecture docs must acknowledge implemented local grounding and replay paths, not only planned product language.
- Action required: Keep the research brief and architecture plan tied to current source interfaces before `/qor-plan` or `/qor-implement`.

## Blueprint Alignment

| Blueprint Claim | Actual Finding | Status |
|----------------|---------------|--------|
| Local daemon plus gateway is the product shape. | README states local daemon plus gateway, with gateway expressive and daemon deterministic (`README.md:32`, `README.md:34`, `README.md:36`). | MATCH |
| Protocol contracts live in this repo. | README states protocol lives here as the local authority boundary (`README.md:218`); protocol README lists core families (`protocol/README.md:7`). | MATCH |
| Governance results are advisory until policy/substrate enforcement accepts them. | Source comment says `GovernanceResults are advisory` (`crates/bicameral-api/src/governance.rs:42`). | MATCH |
| Event storage is substrate-neutral. | API has `EventStoreAdapter` (`crates/bicameral-api/src/event_store.rs:17`) and runtime implements memory, git, and drive-folder adapters. | MATCH |
| Local code grounding produces binding evidence. | `BindingEvidence`, `GraphEvidenceState`, `SnapshotResolver`, and `SymbolResolver` exist in source. | MATCH |
| Decision Ledger materialization uses git-backed `.bicameral/decisions/N.yaml` as first-class path. | README promises YAML materialization (`README.md:106`); current git adapter stores events as JSONL (`crates/bicameral-runtime/src/event_store_adapters/git.rs:3`). | DRIFT-RISK |
| Secret scanning is configured as part of genesis. | Added dependency-free scanner, pre-commit config, and GitHub workflow in this bootstrap. | MATCH |

## Recommendations

1. **P0**: Run `/qor-audit` next because the genesis risk grade is L3 and includes governance/security controls.
2. **P0**: Configure branch protection outside the repo for `main` and `dev`; require Rust CI, factory attestation, and secret scan checks.
3. **P1**: Resolve the materialization-path question: decide whether JSONL git adapter storage is an implementation event log beneath `.bicameral/decisions/N.yaml`, or whether public docs should be updated.
4. **P1**: Add concrete feature rows to `docs/FEATURE_INDEX.md` during the first implementation cycle.

## Updated Knowledge

- Added `docs/SHADOW_GENOME.md` entry SG-0001 to record that `docs/` is public product surface for this repository and must not be blanket-ignored by generic bootstrap privacy rules.

---

_Research complete. Findings are advisory; implementation decisions remain with the Governor._
