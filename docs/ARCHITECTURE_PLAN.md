# Architecture Plan

## Risk Grade: L3

### Risk Assessment

- [x] Contains security/governance logic -> L3
- [x] Configures secret scanning and repository trust-boundary controls -> L3
- [x] Defines decision authority, review routing, event-store materialization, and enforcement capabilities -> L3
- [ ] UI-only changes -> L1

## Privacy Configuration

**Repository Type**: Public/open-source
**Gitignore Status**: Updated for local AI/session scratch without hiding public project documentation.

### Protected from Public Commit

- AI governance/session directories: `.agent/`, `.agents/`, `.claude/`, `.failsafe/`, `.qor/`
- AI instruction files: `CLAUDE.md`, `GEMINI.md`, `COPILOT.md`, `CURSOR.md`
- IDE local settings: `.vscode/`, `.idea/`, `.cursor/`, `.windsurf/`
- Local planning scratch: `plan-*.md`
- Bicameral local-only factory state already covered by `.bicameral/factory-context.local.json` and `.bicameral/factory-skills/`

### Included in Repository

- Public product documentation under `docs/`
- Protocol contracts under `protocol/`
- Rust workspace crates under `crates/` and CLI entrypoint under `src/`
- Dashboard source under `dashboard/`

## File Tree (The Contract)

```text
.
|-- src/                         # CLI command dispatch and command modules
|-- crates/
|   |-- bicameral-api/           # Shared protocol/domain Rust types
|   |-- bicameral-config/        # Workspace discovery and config loading
|   |-- bicameral-runtime/       # Daemon, governance, replay, grounding, adapters
|   |-- bicameral-gateway/       # Local HTTP gateway and API routes
|   |-- bicameral-mods/          # EM-safe mod manifest validation and fixture runner
|   `-- bicameral-audit/         # Audit receipts
|-- dashboard/                   # Svelte dashboard for ingestion and ledger views
|-- protocol/                    # Human-readable protocol schema boundary
|-- docs/adr/                    # Architecture decisions
|-- docs/CONCEPT.md              # Genesis purpose
|-- docs/ARCHITECTURE_PLAN.md    # Genesis architecture promise
|-- docs/META_LEDGER.md          # Merkle-style governance chain
|-- docs/BACKLOG.md              # Governed backlog
|-- docs/FEATURE_INDEX.md        # Phase 73 feature coverage seed
`-- scripts/secret_scan.py       # Dependency-free secret scanning for CI/pre-commit
```

## Interface Contracts

### CLI

- **Input**: `bicameral` subcommands for init, ingest, review, preflight, gateway, dashboard, doctor, mods, and service operations.
- **Output**: Local filesystem changes, gateway service startup, review/preflight output, and process status.
- **Side Effects**: Initializes `.bicameral/`, reads/writes event-store data, emits audit receipts, starts local HTTP services.

### Protocol and API Types

- **Input**: Source evidence, decision candidates, review commands, binding evidence, governance policy, and event-store payloads.
- **Output**: Serializable Rust domain objects shared by runtime, gateway, and dashboard surfaces.
- **Side Effects**: None directly; these are typed contracts.

### Runtime

- **Input**: Workspace config, candidates, review commands, event-store entries, source snapshots, and local file/symbol queries.
- **Output**: Governance results, replayed ledger state, binding evidence, preflight/search/history responses, and daemon lifecycle state.
- **Side Effects**: Reads repository files, appends event-store records, materializes decisions through adapters, and computes graph/symbol evidence.

### Gateway

- **Input**: HTTP requests for health, ingest, review, dashboard, history, search, preflight, binding, and static dashboard assets.
- **Output**: JSON API responses and dashboard assets.
- **Side Effects**: Mutates in-memory/replayed state, appends event-store entries, advances review lifecycle.

### Dashboard

- **Input**: Gateway JSON endpoints.
- **Output**: Ingestion Gate and Ledger View UI state.
- **Side Effects**: Emits dashboard review commands through the gateway.

### Mods

- **Input**: Declarative mod manifests and JSON fixtures.
- **Output**: Validated advisory outputs such as candidates, hints, dependency signals, and routing hints.
- **Side Effects**: Must not directly create canonical decisions, approvals, compliance resolution, or blocking governance results.

## Data Flow

```text
External source / agent / mod
  -> SourceEvidence / DecisionCandidate / hints
  -> Gateway or CLI ingest
  -> Protocol validation
  -> Governance policy and review lifecycle
  -> EventStoreAdapter append
  -> Replay engine
  -> Decision Ledger / dashboard / preflight
  -> Optional cloud advisory evidence
  -> Local/team governance decides enforcement
```

## Dependencies

| Package | Justification | Vanilla Alternative |
|---------|---------------|---------------------|
| anyhow | Ergonomic CLI/runtime error propagation | Manual error enums, only where domain errors do not need structure |
| chrono | Timestamped evidence, audit, event, and ledger records | `std::time` plus custom formatting |
| clap | CLI subcommand parsing | Manual argument parsing |
| serde / serde_json / serde_yaml | Protocol and config serialization | Manual parsers are not appropriate for these contracts |
| thiserror | Domain error types | Manual `Display` / `Error` impls |
| tokio | Async daemon/gateway runtime | Blocking server model, not suitable for local service |
| tracing / tracing-subscriber | Runtime observability | `println!`, insufficient for daemon/gateway |
| uuid | Stable IDs for candidates, evidence, review, events | Custom IDs, higher collision/format risk |
| axum / tower-http | Local HTTP gateway and middleware | Hand-rolled HTTP server, unnecessary risk |
| sha2 | Content addressing and audit hashes | Non-cryptographic hashing is insufficient |
| tree-sitter / tree-sitter-rust / streaming-iterator | Rust symbol grounding | Regex parsing, too fragile for binding evidence |
| libc | Platform integration needed by runtime internals | Standard library where possible |
| Svelte / Vite / TypeScript | Dashboard application | Static HTML, insufficient for review workflow state |

## Security and Governance Controls

- Secret scanning is configured through `scripts/secret_scan.py`, `.pre-commit-config.yaml`, and `.github/workflows/secret-scan.yml`.
- Branch protection rule requirement: restrict force pushes on `main` and `dev`; require Rust CI, factory attestation, and secret scan checks before merge.
- Mods and cloud services return evidence/advisories only; local governance and substrate capability determine enforcement.
- Blocking governance results require reviewed evidence and an enforcement-capable substrate.

## Section 4 Razor Pre-Check

- [x] Genesis edits are documentation/configuration-first.
- [x] New secret scan script is intentionally dependency-free and bounded.
- [x] No new runtime feature is introduced by bootstrap.
- [x] Future implementation should keep command handlers and route handlers small enough to test at API boundaries.

---
*Blueprint sealed. Awaiting GATE tribunal.*
