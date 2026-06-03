# Bicameral

Bicameral captures implementation-constraining decisions from product, code, and collaboration evidence, then routes them through review into a durable event authority.

## Domain Model

### Entities

`Decision`
: Binding constraint on implementation.

`DecisionCandidate`
: Extracted claim awaiting governed promotion into the Decision Ledger.

`Source`
: Mutable external object linkage identified by URI.

`SourceSnapshot`
: Immutable captured view of a Source, identified by content address.

`SourceEvidence`
: Pointer into one SourceSnapshot.

`BindingEvidence`
: Reviewable evidence relating a Decision to a code path, symbol, diff, dependency, workflow, or deploy surface.

`ReasoningArtifact`
: Immutable advisory output from a configured reasoning provider for one reasoning task and canonical request. It may support candidates, hints, summaries, and rationale, but it is not Decision Ledger authority.

`BindingLineage`
: Derived or governed relationship that connects BindingEvidence observations for the same Decision target across multiple GraphSnapshots.

`GraphSnapshot`
: Named code snapshot against which local or hosted graph evidence is validated. In git-backed workspaces this is anchored by repository identity, commit SHA, and graph index version; branch names are provenance, not durable identity.

`SymbolOccurrence`
: Symbol observed at a specific GraphSnapshot with enough path, range, content hash, and parser or resolver evidence to support reviewable grounding.

`GovernanceResult`
: Substrate-neutral outcome of governance or conflict analysis.

`CollisionCheck`
: Evaluation that compares a Decision against known evidence and active Decisions for contradictions. A clean result means no conflict is known within available evidence, not global proof that no conflict exists.

`ModManifest`
: Declarative configuration artifact for EM-safe evidence-producing mods.

### Lifecycle Verbs

`Promote`
: Governed transition that turns a DecisionCandidate into a Decision Ledger record.

`Demote`
: Governed Ledger View transition that lowers a Decision's authority without recreating it as a candidate.

`Refresh extraction`
: User-facing action that requests a new hosted ReasoningArtifact for the same extraction task despite an existing memoized artifact.

`ReasoningArtifact replacement`
: Team-visible hosted transition that marks a refreshed ReasoningArtifact as current and supersedes the prior hosted artifact for that extraction task.

## Relationships

`DecisionCandidate` cites `SourceEvidence` [0..*].

`DecisionCandidate` may reference `ReasoningArtifact` [0..*].

`Decision` cites `SourceEvidence` [1..*].

`SourceEvidence` points into `SourceSnapshot` [1].

`SourceSnapshot` captures `Source` [1].

`Source` has `SourceSnapshot` [0..*].

`Promote` turns `DecisionCandidate` into `Decision` [0..1].

`Demote` targets `Decision` [1].

`Refresh extraction` creates `ReasoningArtifact` [1].

`ReasoningArtifact replacement` supersedes `ReasoningArtifact` [1].

## Supporting Terms

`Decision Ledger`
: Canonical materialized decision state derived by replaying the selected event store substrate.

`Ledger View`
: Human-facing surface for inspecting Decision Ledger state and emitting review commands.

`Governance policy`
: Rules that decide how candidates, review commands, and evidence route to review, advisory state, materialization, or enforcement.

`EventStoreAdapter`
: Substrate-specific materialization boundary for accepted governance events.

`Signoff`
: Ownership lifecycle on a Decision, separate from candidate acceptance and code compliance.

`Status / compliance state`
: Code-compliance state for a Decision, computed or reviewed from grounding and drift evidence.

`GraphEvidenceState`
: Evidence state of a graph or symbol claim, such as verified, not found, unknown_not_indexed, unknown_stale, ambiguous, unsupported, or approximate candidate. Only verified graph claims can become BindingEvidence or support blocking governance results.

`Graph fact`
: Recomputable claim about code evidence at a GraphSnapshot.

`Governance fact`
: Accepted authority transition that affects Decision Ledger state, review state, compliance state, signoff, or enforcement.

`Known evidence`
: Evidence available to Bicameral at a point in time, including reviewed source evidence, explicit conflict metadata, feature/scope hints, verified binding evidence, accepted hosted advisories, and drift/compliance evidence. Unknown evidence is not assumed clean.

`Read/write path`
: Review surfaces, MCP tools, integrations, and mods emit substrate-neutral commands/evidence; governance policy and event store adapters decide materialization.

`Local daemon`
: Local core that validates protocol objects, evaluates governance policy, preserves audit state, performs local grounding, and materializes accepted events.

`Gateway`
: Local edge boundary that adapts operational sources into typed protocol objects before they enter daemon governance.

`Protocol folder`
: In-repo `protocol/` module containing shared object schemas and conformance fixtures used by bot, MCP, integrations, and cloud clients.

## Terminology Notes

- `Decision` is not a suggestion, opinion, note, or general product knowledge.
- `DecisionCandidate` is non-canonical until governance policy accepts a review command and the selected event store substrate materializes the event.
- `ReasoningArtifact` is not canonical Decision Ledger authority, model truth, ReviewEvent authority, or a substitute for governance policy.
- `Refresh extraction` is not Decision promotion; it creates a new hosted advisory artifact for team-visible replacement review.
- `Source` is not immutable evidence; immutable evidence is cited through `SourceSnapshot` and `SourceEvidence`.
- `Ledger View`, dashboards, SurrealDB, search indexes, and hosted graphs are not durable authority.
- `Signoff` is not compliance, drift, or grounding status.
- `No conflict` means no known unresolved conflict within available evidence, not global consistency across unseen branches, repos, future implementation, or unimplemented checks.
- Frontend, CLI, MCP, connector, and mod surfaces must not create Decisions directly; they use `Promote`.
