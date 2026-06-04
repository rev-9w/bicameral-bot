# Bicameral Protocol

The Bicameral protocol is embedded in `bicameral-bot` because the bot is the local authority boundary where integrations, local tools, and cloud advisories enter governance.

The former standalone `bicameral-protocol` repository is deprecated. Keep schemas, conformance fixtures, and compatibility notes here.

## Core object families

- `ExternalIngestEnvelope`
- `ToolRequest`
- `ToolResponse`
- `Egress`
- `SourceEvidence`
- `DecisionCandidate`
- `Decision`
- `BindingHint`
- `BindingEvidence`
- `DependencySignal`
- `ReviewCommand`
- `ReviewEvent`
- `ReviewState`
- `GovernanceResult`
- `ConflictSignal`
- `GroundingSuggestion`
- `ToolRequest` — canonical local tool API request (ADR-0002, issue #103)
- `ToolResponse` — canonical local tool API response
- `AuthorityContext` — actor identity, auth method, policy scope, audit metadata
- `ToolCommand` — the local command registry (ingest, preflight, binding, review, history, search)
- `ExternalIngestEnvelope` — external/source-system evidence submission (separate from ToolRequest)

## Rule

Protocol objects are reviewable claims, evidence, commands, or advisories. They are not canonical authority until governance policy accepts them and an event store adapter materializes the accepted event.

## ToolRequest contract (v2)

Per ADR-0002 and issue #103, `ToolRequest` is the transport-neutral local action/query object. All local surfaces (MCP, CLI, TUI, dashboard) map their actions into a `ToolRequest` before the daemon validates and evaluates governance policy.

**MCP v0.2 direct payload compatibility is not preserved.** MCP clients must migrate to tool calls that map into canonical `ToolRequest` commands.

### Interface rule

```text
surface action
  → ToolRequest (command + AuthorityContext)
  → daemon validation and governance policy
  → ToolResponse (status + result + governance_result)
  → event store adapter materialization, if accepted
```

### Local command registry

| Command | Description |
|---------|-------------|
| `ingest.submit_local` | Submit source evidence and/or decision candidates |
| `preflight.run` | Surface relevant decisions before implementation |
| `binding.create` | Propose binding evidence for a decision/candidate |
| `binding.inspect` | Inspect existing bindings |
| `review.accept_candidate` | Accept a candidate through governance |
| `review.reject_candidate` | Reject a candidate |
| `review.approve_signoff` | Approve signoff on a promoted decision |
| `review.reject_signoff` | Reject signoff on a promoted decision |
| `review.resolve_compliance` | Resolve compliance state for a decision |
| `history.list` | Read replayed/materialized decision state |
| `search.query` | Search decisions, candidates, and bindings |

### External ingest separation

`ExternalIngestEnvelope` is **not** a `ToolRequest`. It enters the daemon through the external ingest gate and cannot carry review commands, authority context, tool commands, policy grants, canonical decisions, event-store writes, signoff approval, compliance resolution, or blocking governance results. See `v2/fixtures/invalid-external-ingest-*.json` for forbidden-path examples.

## Surface categories

`ExternalIngestEnvelope` is the evidence-submission contract for external/source-system integrations such as Jira, Fathom, Slack, Notion, GitHub, Linear, support inboxes, and meeting transcripts.

`ToolRequest` is the canonical local tool API contract. MCP, CLI, TUI, and dashboard actions map to `ToolRequest` before daemon validation and policy evaluation. A `ToolRequest` carries or inherits local actor/session/policy authority context and is used for governed actions or local queries such as review, preflight, bind, search, history, and locally initiated ingest.

`Egress` is the future outbound contract category for Bicameral publishing, notifying, syncing, or annotating external systems. It is separate from both ingest and local tool requests.

The protocol may share object schemas across these categories, but it must not share caller authority. External ingest must not emit review commands, canonical decisions, direct event-store writes, signoff approval, compliance resolution, local actor/session authority, policy grants, or blocking governance results.

## Substrate-neutral contract

The Decision Ledger contract is substrate-neutral. Both Git and Drive/basic-store substrates satisfy the same baseline ledger purpose:

- Durable append of accepted governance events.
- Deterministic replay into materialized decision state.
- Health/freshness reporting.
- Audit trail preservation.

Git extends the baseline with PR-resolution capabilities (branch-local proposals, PR-native review, native merge conflict resolution, and optionally CI/merge-gate enforcement). These capabilities are advertised separately and do not change the baseline protocol contract.

Drive/basic-store substrates satisfy the baseline contract without PR-resolution capabilities. Governance enforcement on these substrates surfaces through dashboard warnings, queued actions, or paused review states — not through CI blocking.

See `docs/adr/0001-local-daemon-gateway-and-event-store-substrates.md` and `docs/SUBSTRATE-MIGRATION.md` for details.
