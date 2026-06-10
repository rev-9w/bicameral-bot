# Bicameral Protocol

The typed wire contract for everything that enters Bicameral governance — evidence, candidates, decisions, review commands, and advisories. It is embedded in `bicameral-bot` because the bot is the **local authority boundary** where integrations, local tools, and cloud advisories converge.

The former standalone `bicameral-protocol` repository is deprecated; schemas, conformance fixtures, and compatibility notes live here. Machine-readable JSON Schemas (generated from the Rust types) are under [`schemas/`](schemas/README.md).

> **The rule.** Protocol objects are reviewable claims, evidence, commands, or advisories. They are **not** canonical authority until governance policy accepts them and an event-store adapter materializes the accepted event.

## Surface categories

The protocol may share object schemas across categories, but it **must not share caller authority.**

| Category | Contract | Who uses it | May carry authority? |
|---|---|---|---|
| **Local tool API** | `ToolRequest` / `ToolResponse` | MCP, CLI, TUI, dashboard | Yes — an enforced `AuthorityContext` |
| **External ingest** | `ExternalIngestEnvelope` | Jira, Fathom, Slack, Notion, GitHub, Linear, support, meetings | No — evidence only |
| **Egress** *(future)* | `Egress` | Bicameral publishing/notifying/syncing outward | n/a (outbound) |

External ingest must never emit review commands, canonical decisions, direct event-store writes, signoff approval, compliance resolution, local actor/session authority, policy grants, or blocking governance results.

## Core object families

- **Evidence & decisions** — `SourceEvidence`, `EvidenceReference`, `SourceKind`, `DecisionCandidate`, `Decision`, `TrackingState`
- **Binding & dependencies** — `BindingHint`, `BindingEvidence`, `DependencySignal`
- **Review & governance** — `ReviewCommand`, `ReviewEvent`, `ReviewState`, `GovernanceResult`
- **Grounding & conflict** — `ConflictSignal`, `GroundingSuggestion`
- **Local tool API** — `ToolRequest` (canonical local request, [ADR-0002](../docs/adr/0002-agent-surfaces-and-bot-runtime-interface.md), issue #103), `ToolResponse`, `AuthorityContext` (actor identity, auth method, policy scope, audit metadata), `ToolCommand` (the local command registry)
- **External ingest** — `ExternalIngestEnvelope` (evidence submission, separate from `ToolRequest`)

## ToolRequest contract (v2)

Per [ADR-0002](../docs/adr/0002-agent-surfaces-and-bot-runtime-interface.md) and issue #103, `ToolRequest` is the transport-neutral local action/query object. All local surfaces (MCP, CLI, TUI, dashboard) map their actions into a `ToolRequest` before the daemon validates and evaluates governance policy.

**MCP v0.2 direct payload compatibility is not preserved.** MCP clients must migrate to tool calls that map into canonical `ToolRequest` commands.

### Interface rule

```text
surface action
  → ToolRequest (command + AuthorityContext)
  → daemon validation and governance policy
  → ToolResponse (status + result + governance_result)
  → event-store adapter materialization, if accepted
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
| `review.approve_signoff` | Approve signoff on a promoted decision (ownership approval — does not imply compliance or enforcement) |
| `review.reject_signoff` | Reject signoff on a promoted decision (ownership rejection — does not alter compliance state) |
| `review.resolve_compliance` | Resolve compliance state for a decision |
| `history.list` | Read replayed/materialized decision state |
| `search.query` | Search decisions, candidates, and bindings |

### External ingest separation

`ExternalIngestEnvelope` is **not** a `ToolRequest`. It enters the daemon through the external ingest gate and cannot carry review commands, authority context, tool commands, policy grants, canonical decisions, event-store writes, signoff approval, compliance resolution, or blocking governance results. See [`schemas/v2/fixtures/invalid-external-ingest-*.json`](schemas/README.md) for forbidden-path examples.

## Substrate-neutral contract

The Decision Ledger contract is substrate-neutral. Both Git and Drive/basic-store substrates satisfy the same baseline ledger purpose:

- Durable append of accepted governance events.
- Deterministic replay into materialized decision state.
- Health/freshness reporting.
- Audit trail preservation.

**Git** extends the baseline with PR-resolution capabilities (branch-local proposals, PR-native review, native merge-conflict resolution, and optionally CI/merge-gate enforcement). These capabilities are advertised separately and do not change the baseline protocol contract.

**Drive/basic-store** substrates satisfy the baseline without PR-resolution. Governance enforcement on these substrates surfaces through dashboard warnings, queued actions, or paused review states — not through CI blocking.

See [ADR-0001](../docs/adr/0001-local-daemon-gateway-and-event-store-substrates.md) and [`docs/SUBSTRATE-MIGRATION.md`](../docs/SUBSTRATE-MIGRATION.md) for details.

## See also

- [`schemas/`](schemas/README.md) — versioned JSON Schemas (v1 ingest, v2 ToolRequest) and conformance fixtures, generated from the Rust types.
- [Root README](../README.md) · [ADR-0002](../docs/adr/0002-agent-surfaces-and-bot-runtime-interface.md) · [ADR-0007](../docs/adr/0007-substrate-neutral-governance-flow.md)
