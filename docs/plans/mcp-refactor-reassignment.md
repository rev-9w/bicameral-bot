# MCP Refactor Reassignment Plan

**Date:** 2026-06-03  
**Status:** draft reassignment plan before RFQ creation  
**Target repos:** `bicameral-bot`, `bicameral-mcp`  
**Contract source:** `bicameral-bot` `dev` commit `6fe40b9` and ADR-0002 / ADR-0007 / ADR-0010 / ADR-0023  
**MCP pre-refactor pointer:** `bicameral-mcp` commit `0827444c80d45fe3474f68002166e1fc35708eda`  

## Purpose

`bicameral-mcp` is being reduced to a thin MCP client that maps tool calls to bot-owned `ToolRequest` commands. Large MCP subsystems should be stripped instead of preserved as compatibility shims. Before creating RFQs, this document maps the code being stripped to bot-owned replacement work and recommends contributors based on merged MCP history.

This is not the RFQ set. It is the reassignment map used to create RFQs.

## Assignment Principles

- Move authority to `bicameral-bot`; keep `bicameral-mcp` transport-only.
- Delete obsolete MCP implementations even if bot parity does not exist yet.
- Assign RFQs to contributors with demonstrated ownership of the stripped MCP code or its closest follow-up.
- Preserve a pointer to MCP commit `0827444c80d45fe3474f68002166e1fc35708eda` for recovery of old behavior.
- Prefer fewer vertical slices over one mega-refactor.
- Mark retirements explicitly when legacy behavior should not move.

## Contributor Handles Used

| Contributor | Evidence |
|---|---|
| `@jinhongkuan` | Primary author across MCP server, ledger core, event sourcing, protocol/daemon extraction, history/search, review handlers. |
| `@Knapp-Kevin` | Primary author for integrations/source adapters, Drive/webhooks, dashboard v2/Pulse, CodeGenome core, remove-source flows, guardrails. Commits also appear as `WulfForge` / Kevin Knapp. |
| `@silongtan` | Primary author for code-locator hardening, bind snapshot handshake, preflight dedup/eval hardening, CodeGenome cache, CI gates. |
| `@devin-ai-integration` | Authored or coauthored targeted relevance/noise and factory-run slices; use for agent-ready implementation tasks only after human owner is named. |

## Proposed RFQ Backlog

### 1. ToolRequest Runtime Dispatch Spine

**RFQ title:** Implement bot-owned ToolRequest dispatch runtime for MCP parity  
**Recommended owner:** `@jinhongkuan`  
**Secondary reviewers:** `@silongtan`, `@Knapp-Kevin`  
**MCP code stripped:** `server.py`, `protocol/`, `daemon/`, `handlers/*` dispatch paths  
**Historical evidence:** MCP PRs #485, #500, #501, #503, #505, #507, #509, #510, #511, #514, #517; bot issue #103 / PR #107.  
**Bot output:** Daemon accepts `ToolRequest`, routes commands through validation/policy, and returns `ToolResponse`.  
**Notes:** This is the dependency for most other RFQs.

### 2. Ledger Persistence, Replay, and History

**RFQ title:** Implement bot-owned ledger persistence, replay, and `history.list`  
**Recommended owner:** `@jinhongkuan`  
**Secondary reviewer:** `@Knapp-Kevin`  
**MCP code stripped:** `ledger/`, `adapters/ledger.py`, `events/models.py`, `events/writer.py`, `events/materializer.py`, `events/team_adapter.py`, `handlers/history.py`  
**Historical evidence:** PR #2, #80, #181, #190/#194, #242/#245, #277/#289, #301/#403, #368/#408/#421.  
**Bot output:** Bot-owned event-store adapter and replay path sufficient for `history.list` and governance materialization.  
**Risk:** Do not import SurrealDB assumptions as protocol authority.

### 3. Ingest Submit Local

**RFQ title:** Implement `ingest.submit_local` ToolRequest with source evidence and refusal semantics  
**Recommended owner:** `@Knapp-Kevin`  
**Secondary reviewer:** `@jinhongkuan`  
**MCP code stripped:** `handlers/ingest.py`, `sources/`, `filters/`, `dlq/`, ingest guardrails, source cursors  
**Historical evidence:** PRs #422, #423, #443, #444, #445, #530, #533; issues #418, #419, #393, #216, #212, #213, #221, #231-#233.  
**Bot output:** `ingest.submit_local` produces source snapshots/evidence/candidates through bot governance, with clear rejection/refusal responses.  
**Retirement call:** MCP-specific natural/internal dual payload compatibility should not be preserved unless mapped into bot protocol.

### 4. External Source Adapters and Drive Runtime

**RFQ title:** Move Drive and source-ingest adapters behind bot-owned gateway/runtime  
**Recommended owner:** `@Knapp-Kevin`  
**Secondary reviewer:** `@jinhongkuan`  
**MCP code stripped:** `sources/google_drive/`, `webhooks/google_drive.py`, `cli/drive_*`, `sources/github/`, `sources/*`, `webhooks/*`, `events/sources/`  
**Historical evidence:** PRs #424-#427, #430, #432-#435, #438-#439, #447-#457, #460-#462; issues #337, #344, #420.  
**Bot output:** Bot gateway/runtime owns source polling/webhook ingest.  
**Risk:** Some integration code may belong in `bicameral-integrations`, not bot. RFQ should decide repo target explicitly.

### 5. Team Sync and Remote Event Replication

**RFQ title:** Replace MCP team sync with bot-owned event replication substrate  
**Recommended owner:** `@jinhongkuan`  
**Secondary reviewer:** `@Knapp-Kevin`  
**MCP code stripped:** `events/backends/google_drive.py`, `events/backends/local_folder.py`, `ledger_locator/`, `cli/sync_and_brief_cli.py`, setup/team config paths  
**Historical evidence:** PRs #277/#289, #318, #321, #347, #408, #421; issues #277, #279, #344, #368.  
**Bot output:** Event replication is owned by bot substrate adapters, not MCP setup/hooks.  
**Open question:** Whether Google Drive remains a bot substrate or moves to integrations.

### 6. Local Graph Snapshot Service

**RFQ title:** Implement bot-owned local graph snapshot service  
**Recommended owner:** `@silongtan`  
**Secondary reviewer:** `@jinhongkuan`  
**MCP code stripped:** `code_locator/`, `code_locator_runtime.py`, `adapters/code_locator.py`, `code_locator/tools/*`  
**Historical evidence:** issues/PRs #334/#527/#531, #243/#294, #399/#407/#409/#411/#413/#414, #367/#400.  
**Bot output:** Snapshot-scoped `GraphSnapshot`, `SymbolOccurrence`, readiness, and evidence-state APIs per ADR-0010.  
**Risk:** Do not carry MCP cache/layout authority into bot. Protocol compatibility is by evidence objects.

### 7. Validate Symbols and Graph Neighbor Queries

**RFQ title:** Implement bot-owned symbol validation and graph neighbor query compatibility  
**Recommended owner:** `@silongtan`  
**Secondary reviewer:** `@jinhongkuan`  
**MCP code stripped:** `validate_symbols`, `get_neighbors`, `code_locator/tools/validate_symbols.py`, `code_locator/tools/get_neighbors.py`  
**Historical evidence:** PRs #527, #531; issues #334, #332, #280.  
**Bot output:** MCP no longer exposes `validate_symbols` / `get_neighbors` directly; bot exposes canonical graph validation behind `binding.create`, `binding.inspect`, and preflight.

### 8. Bind Snapshot Handshake and Binding Evidence

**RFQ title:** Implement `binding.create` and `binding.inspect` with snapshot-handshake enforcement  
**Recommended owner:** `@silongtan`  
**Secondary reviewers:** `@Knapp-Kevin`, `@jinhongkuan`  
**MCP code stripped:** `handlers/bind.py`, bind tests, binding portions of `handlers/link_commit.py`  
**Historical evidence:** issues/PRs #334/#527/#531, #332, #338, #280/#284/#285/#346.  
**Bot output:** Verified-only binding materialization with typed snapshot mismatch, validation tokens, and graph evidence states.  
**Dependency:** RFQ 6 local graph service.

### 9. Preflight Run

**RFQ title:** Implement `preflight.run` ToolRequest with graph-scoped decision surfacing  
**Recommended owner:** `@silongtan`  
**Secondary reviewers:** `@Knapp-Kevin`, `@jinhongkuan`  
**MCP code stripped:** `handlers/preflight.py`, `preflight_telemetry.py`, preflight skills/tests  
**Historical evidence:** PRs #174, #294, #309, #310, #322, #397, #401; issues #64, #65, #87, #112, #173, #243, #300, #306, #398.  
**Bot output:** File/symbol/diff preflight with graph snapshot metadata, dedup, relevance gates, and honest unknown states.  
**Retirement call:** MCP-local telemetry should become bot observability or be retired.

### 10. CodeGenome Drift and Continuity

**RFQ title:** Decide bot-owned replacement for CodeGenome identity, continuity, and drift  
**Recommended owner:** `@Knapp-Kevin`  
**Secondary reviewer:** `@silongtan`  
**MCP code stripped:** `codegenome/`, CodeGenome portions of `handlers/link_commit.py`, `handlers/resolve_compliance.py`  
**Historical evidence:** issues/PRs #59/#71, #60/#73, #61/#91, #136/#513, #515/#519.  
**Bot output:** Either replace CodeGenome with bot-owned graph/compliance services or explicitly retire legacy behavior.  
**Risk:** Do not keep MCP `link_commit` as a hidden compliance engine.

### 11. Review Commands: Signoff and Compliance

**RFQ title:** Implement review ToolRequests for signoff and compliance resolution  
**Recommended owner:** `@jinhongkuan`  
**Secondary reviewers:** `@Knapp-Kevin`, `@silongtan`  
**MCP code stripped:** `handlers/ratify.py`, `handlers/resolve_compliance.py`, review parts of `server.py`  
**Historical evidence:** issues/PRs #97, #129, #190/#194, #405/#406, #61/#91.  
**Bot output:** `review.approve_signoff`, `review.reject_signoff`, and `review.resolve_compliance` pass governance policy and event-store materialization.  
**Naming:** Use Signoff, not ratify.

### 12. Candidate Collision and Context Resolution

**RFQ title:** Replace `resolve_collision` with governed candidate/decision review commands  
**Recommended owner:** `@jinhongkuan`  
**Secondary reviewer:** `@Knapp-Kevin`  
**MCP code stripped:** `handlers/resolve_collision.py`, collision sections of ingest/preflight  
**Historical evidence:** MCP collision work around issues #108-#112, #190, #405; bot ADR-0011.  
**Bot output:** Use standard review commands such as `mark_different_scopes`, `supersede_decision`, `request_context`, or future explicit commands.  
**Risk:** Do not preserve a bespoke MCP collision command if bot ADRs do not own it.

### 13. Erasure, Remove Decision, and Remove Source

**RFQ title:** Decide bot-owned erasure/removal policy for decision and source deletion  
**Recommended owner:** `@Knapp-Kevin`  
**Secondary reviewer:** `@jinhongkuan`  
**MCP code stripped:** `handlers/remove_decision.py`, `handlers/remove_source.py`, `dashboard/admin.py`, erasure tests  
**Historical evidence:** issue/PR #278/#314/#386; PR #395/#357.  
**Bot output:** Either canonical bot removal commands with audit policy or explicit retirement in favor of demotion/supersession/untrack-source.  
**Risk:** Hard delete behavior conflicts with replay/audit if moved carelessly.

### 14. Dashboard and Ledger View

**RFQ title:** Move MCP dashboard/Pulse behavior to bot Ledger View or retire it  
**Recommended owner:** `@Knapp-Kevin`  
**Secondary reviewer:** `@jinhongkuan`  
**MCP code stripped:** `dashboard/`, `dashboard/frontend/`, `pulse/`, `assets/dashboard*`, `handlers/dashboard.py`  
**Historical evidence:** PRs #37, #106, #437/#461/#463/#464, #465, #466, #472; issues #76, #278, #437; dashboard ADRs under MCP `docs/architecture/`.  
**Bot output:** Bot owns review UI/Ledger View; MCP may later expose only a `bicameral.dashboard` convenience command if bot provides a URL.  
**Dependency:** RFQs 1, 2, 9, 11 for live data.

### 15. Setup, Install, Skills, and Slash Commands

**RFQ title:** Simplify MCP setup and move onboarding/state setup to bot  
**Recommended owner:** `@jinhongkuan`  
**Secondary reviewers:** `@Knapp-Kevin`, `@silongtan`  
**MCP code stripped:** `setup_wizard.py`, `cli/*`, `skills/`, `.claude/skills`, release/install hooks, reset/update/diagnose CLIs  
**Historical evidence:** PRs #55, #95, #107, #117, #201, #239, #459, #491-#496, #506, #508, #512, #521, #525; issues #124, #146, #147, #154, #156, #199, #200, #209, #218, #252, #263, #277, #278, #300; bot ADR-0013.  
**Bot output:** Bot owns onboarding, daemon install, service lifecycle, state migrations, diagnostics. MCP setup only registers the MCP server and points to bot.  
**Risk:** Keep contributor symlink/platform handling only where still relevant. Decide which CLI/skill behavior remains in MCP as transport help versus moves to bot onboarding, factory-governed skills, or retires.

### 16. Observability, Usage, Feedback, and Skill Telemetry

**RFQ title:** Retire MCP-local telemetry or map it to bot observability ToolRequests  
**Recommended owner:** `@jinhongkuan`  
**Secondary reviewers:** `@Knapp-Kevin`, `@silongtan`  
**MCP code stripped:** `handlers/usage_summary.py`, `handlers/feedback.py`, `handlers/skill.py`, `handlers/update.py`, `handlers/diagnose.py`, `cli/diagnose.py`, `cli/_diagnose_gather.py`, `local_counters.py`, `telemetry.py`, `telemetry_flags.py`, `preflight_telemetry.py`, update/diagnose/doctor skills  
**Historical evidence:** PRs #95, #101, #406, #488, #491, #498, #500, #503, #510, #511; issues #39, #42, #43, #65, #199, #200, #252, #301.  
**Bot output:** Either bot-owned observability contract or explicit removal from MCP.  
**Risk:** Do not retain telemetry write commands that look like governance commands. Diagnose/operator recovery likely belongs with bot-owned daemon lifecycle, while privacy-preserving report/consent behavior needs explicit product policy.

### 16A. CLI Retention Boundary

**RFQ title:** Define bicameral-mcp CLI retention boundary after bot migration  
**Recommended owner:** `@jinhongkuan`  
**Secondary reviewers:** `@Knapp-Kevin`, `@silongtan`  
**MCP code stripped:** `cli/*.py`, command entry points, release/update/reset/diagnose wrappers  
**Historical evidence:** PRs #107, #117, #406, #508; issues #124, #252, #277, #437.  
**Bot output:** Clear split between bot CLI commands and any MCP package helper commands that remain only for registration/smoke testing.  
**Risk:** Leaving operational CLI commands in MCP recreates the old hidden daemon/runtime boundary.

### 16B. Skills and Slash Command Rehome

**RFQ title:** Rehome slash-command skills into bot or factory-governed skill contracts  
**Recommended owner:** `@Knapp-Kevin`  
**Secondary reviewers:** `@jinhongkuan`, `@silongtan`  
**MCP code stripped:** `skills/**`, `.claude/skills`, skill packaging/release checks  
**Historical evidence:** PRs #55, #172, #174, #201, #521; issues #146, #147, #154, #156, #200, #218, #263, #278, #300, #357.  
**Bot output:** Skills either call bot/MCP ToolRequest surfaces, move to factory-governed skill distribution, or are retired with migration notes.  
**Risk:** Skills can silently preserve obsolete commands after MCP server removal unless treated as part of the refactor.

### 17. MCP Thin-Client Refactor and Compatibility Tests

**RFQ title:** Strip MCP to ToolRequest thin client and add compatibility tests  
**Recommended owner:** `@jinhongkuan`  
**Secondary reviewers:** `@silongtan`, `@Knapp-Kevin`  
**MCP code stripped:** all obsolete directories after bot parity/retirement decisions  
**Historical evidence:** MCP docs commits `cfd85a5`, `b713b34`; bot issue #103; bot ADR-0002.  
**MCP output:** `server.py`, request mapping, authority context, daemon client, response formatting, and schema tests only.  
**Dependency:** Does not need all bot parity if unsupported tools are omitted with clear migration notes.

## Suggested RFQ Order

1. RFQ 1 - ToolRequest runtime dispatch spine.
2. RFQ 2 - Ledger persistence/replay/history.
3. RFQs 6-8 - Graph snapshot, validation, bind.
4. RFQ 9 - Preflight.
5. RFQ 3 - Ingest submit local.
6. RFQs 11-12 - Review commands and collision/context review.
7. RFQs 4-5 - Source adapters and team sync, with repo-target decisions.
8. RFQ 10 - CodeGenome replacement/retirement.
9. RFQs 13-16B - removal, dashboard, setup, CLI, skills, observability retirements.
10. RFQ 17 - MCP thin-client strip and compatibility tests.

## RFQ Creation Notes

- Each RFQ should include the MCP pre-refactor pointer `0827444c80d45fe3474f68002166e1fc35708eda`.
- Each RFQ should explicitly say whether it is `move`, `replace`, or `retire`.
- RFQs should name both `bicameral-bot` and `bicameral-mcp` acceptance effects when relevant.
- RFQs involving source adapters should decide whether implementation belongs in bot or `bicameral-integrations`.
- RFQs involving hosted/team behavior should not conflict with ADR-0023: hosted advisory artifacts remain cloud-owned when applicable.
