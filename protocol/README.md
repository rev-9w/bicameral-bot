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

## Rule

Protocol objects are reviewable claims, evidence, commands, or advisories. They are not canonical authority until governance policy accepts them and an event store adapter materializes the accepted event.

## Surface categories

`ExternalIngestEnvelope` is the evidence-submission contract for external/source-system integrations such as Jira, Fathom, Slack, Notion, GitHub, Linear, support inboxes, and meeting transcripts.

`ToolRequest` is the canonical local tool API contract. MCP, CLI, TUI, and dashboard actions map to `ToolRequest` before daemon validation and policy evaluation. A `ToolRequest` carries or inherits local actor/session/policy authority context and is used for governed actions or local queries such as review, preflight, bind, search, history, and locally initiated ingest.

`Egress` is the future outbound contract category for Bicameral publishing, notifying, syncing, or annotating external systems. It is separate from both ingest and local tool requests.

The protocol may share object schemas across these categories, but it must not share caller authority. External ingest must not emit review commands, canonical decisions, direct event-store writes, signoff approval, compliance resolution, local actor/session authority, policy grants, or blocking governance results.
