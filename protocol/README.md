# Bicameral Protocol

The Bicameral protocol is embedded in `bicameral-bot` because the bot is the local authority boundary where integrations, MCP tools, and cloud advisories enter governance.

The former standalone `bicameral-protocol` repository is deprecated. Keep schemas, conformance fixtures, and compatibility notes here.

## Core object families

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

## Substrate-neutral contract

The Decision Ledger contract is substrate-neutral. Both Git and Drive/basic-store substrates satisfy the same baseline ledger purpose:

- Durable append of accepted governance events.
- Deterministic replay into materialized decision state.
- Health/freshness reporting.
- Audit trail preservation.

Git extends the baseline with PR-resolution capabilities (branch-local proposals, PR-native review, native merge conflict resolution, and optionally CI/merge-gate enforcement). These capabilities are advertised separately and do not change the baseline protocol contract.

Drive/basic-store substrates satisfy the baseline contract without PR-resolution capabilities. Governance enforcement on these substrates surfaces through dashboard warnings, queued actions, or paused review states — not through CI blocking.

See `docs/adr/0001-local-daemon-gateway-and-event-store-substrates.md` and `docs/SUBSTRATE-MIGRATION.md` for details.
