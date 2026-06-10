# Bicameral

Bicameral captures reviewable claims and context from product, code, and collaboration evidence, then routes them through review into a durable event authority.

## Domain Model

### Entities

`Decision`
: Reviewed claim or decision that has been promoted into the Decision Ledger.

`Tracked Decision`
: Promoted Decision whose cited evidence remains within Bicameral's governance freshness scope. In V1, candidate promotion makes a Decision tracked by default; signoff is a separate ownership lifecycle.

`Product`
: Governance scope for Decisions, source evidence, review, and member participation.

`Product Owner`
: Accountable reviewer for a Product's Decision meaning and signoff.

`Workspace Member`
: Participant who may contribute evidence, request review, or perform allowed member actions for a Product.

`DecisionCandidate`
: Extracted claim awaiting governed promotion into the Decision Ledger.

`Source`
: Mutable observed surface identified by URI or stable key, such as a tracker issue, transcript, MCP session, command run, pull request, file, diff, or code snapshot.

`SourceSnapshot`
: Immutable captured view of a Source, identified by content address.

`SourceEvidence`
: Current concrete evidence pointer into one SourceSnapshot. It is a source-backed form of EvidenceReference.

`EvidenceReference`
: Citeable reference into a SourceSnapshot. It may point at text spans, transcript segments, tool calls, command output, file ranges, diff hunks, or code snapshot regions.

`BindingEvidence`
: Future-extension verified relationship between a Decision and a code-shaped evidence target at a specific GraphSnapshot.

`BindingProposal`
: Runtime or codegraph prevalidation output that carries verified graph facts for a requested binding before governance acceptance.

`Binding Revalidation`
: Governed evaluation of whether accepted BindingEvidence still holds at a later GraphSnapshot.

`RevalidationOutcome`
: Accepted result of Binding Revalidation, such as confirmed, replaced, failed, or inconclusive.

`ReasoningArtifact`
: Immutable advisory output from a configured reasoning provider for one reasoning task and canonical request. It may support candidates, hints, summaries, and rationale, but it is not Decision Ledger authority.

`BindingLineage`
: Derived or governed relationship that connects BindingEvidence and Binding Revalidation observations for the same Decision target across GraphSnapshots.

`GraphSnapshot`
: Named code snapshot against which local or hosted graph evidence is validated. In git-backed workspaces this is anchored by repository identity, commit SHA, and graph index version; branch names are provenance, not durable identity.

`SymbolOccurrence`
: Symbol observed at a specific GraphSnapshot with enough path, range, content hash, and parser or resolver evidence to support reviewable grounding.

`CodeTargetIdentity`
: Continuity evidence used to relate code targets across GraphSnapshots when line ranges, file locations, or implementation structure change.

`GovernanceResult`
: Substrate-neutral outcome of governance or conflict analysis.

`ExternalIngestEnvelope`
: Evidence-submission contract for external source integrations such as Jira, Fathom, Slack, Notion, GitHub, or support inboxes.

`ToolRequest`
: Action contract for local tool surfaces such as MCP, CLI, dashboard, or TUI.

`Egress`
: Outbound publication, notification, sync, or annotation from Bicameral to an external system.

`CollisionCheck`
: Evaluation that compares a Decision against known evidence and active Decisions for contradictions. A clean result means no conflict is known within available evidence, not global proof that no conflict exists.

`ModManifest`
: Declarative configuration artifact for EM-safe evidence-producing mods.

`Enforcement Path`
: Evaluation lens for asking whether Bicameral's architecture can make an accepted Decision affect constrained work. It is not itself a hotpath routing model.

### Lifecycle Verbs

`Promote`
: Governed transition that turns a DecisionCandidate into a Decision Ledger record.

`Demote`
: Governed Ledger View transition that lowers a Decision's authority without recreating it as a candidate.

`Refresh extraction`
: User-facing action that requests a new hosted ReasoningArtifact for the same extraction task despite an existing memoized artifact.

`Source Refresh`
: Recapture or re-index a Source so Bicameral can compare a newer SourceSnapshot or source-specific readiness state against previously cited evidence.

`Untrack Source`
: Governed transition that stops automatic Source Refresh for a Decision. It does not delete the Decision, remove historical evidence, or imply that the cited Source was shredded.

`ReasoningArtifact replacement`
: Team-visible hosted transition that marks a refreshed ReasoningArtifact as current and supersedes the prior hosted artifact for that extraction task.

## Relationships

`DecisionCandidate` cites `SourceEvidence` [0..*].

`Product` has `Product Owner` [1].

`Product` has `Workspace Member` [0..*].

`Decision` belongs to `Product` [1].

`Tracked Decision` is a `Decision` [1].

`DecisionCandidate` may reference `ReasoningArtifact` [0..*].

`Decision` cites `SourceEvidence` [1..*].

`DecisionCandidate` cites `EvidenceReference` [0..*].

`Decision` cites `EvidenceReference` [0..*].

`BindingProposal` may become `BindingEvidence` [0..1].

`Binding Revalidation` evaluates `BindingEvidence` [1].

`Binding Revalidation` produces `RevalidationOutcome` [1].

`CodeTargetIdentity` relates code targets across `GraphSnapshot`s [0..*].

`SourceEvidence` points into `SourceSnapshot` [1].

`SourceSnapshot` captures `Source` [1].

`Source` has `SourceSnapshot` [0..*].

`Promote` turns `DecisionCandidate` into `Decision` [0..1].

`Demote` targets `Decision` [1].

`Refresh extraction` creates `ReasoningArtifact` [1].

`ReasoningArtifact replacement` supersedes `ReasoningArtifact` [1].

`Source Refresh` targets `Source` [1].

`Source Refresh` may create `SourceSnapshot` [0..1].

`Untrack Source` targets `Decision` [1].

`Untrack Source` records `UntrackReason` [1].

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
: Ownership lifecycle on a Decision, separate from candidate acceptance and code compliance. Future enforcement may require signoff as one input, but signoff alone is not enforcement.

`Status / compliance state`
: Future-extension code-compliance state for a Decision, computed or reviewed from grounding and drift evidence.

`GraphEvidenceState`
: Evidence state of a graph or symbol claim, such as verified, not found, unknown_not_indexed, unknown_stale, ambiguous, unsupported, or approximate candidate. Only verified graph claims can become BindingEvidence or support blocking governance results.

`Graph fact`
: Recomputable claim about code evidence at a GraphSnapshot.

`Governance fact`
: Accepted authority transition that affects Decision Ledger state, review state, compliance state, signoff, or enforcement.

`Enforcement state`
: Architectural assessment of whether an Enforcement Path is unknown, detectable, reachable, actionable, enforced, degraded, or broken.

`Enforcement Memory Projection`
: Future-extension rebuildable SurrealDB projection that connects accepted Decisions, source evidence, bindings, code/work context, signoff, compliance checks, and operational observations so Bicameral can query whether authority is reflected in implementation.

`Operational receipt`
: Rebuildable daemon-side record that an enforcement-related check, search, preflight, or local surface happened, useful for debugging, architecture evaluation, and local audit, but not itself an accepted governance fact.

`Known evidence`
: Evidence available to Bicameral at a point in time, including reviewed source evidence, explicit conflict metadata, feature/scope hints, verified binding evidence, accepted hosted advisories, and drift/compliance evidence. Unknown evidence is not assumed clean.

`RefreshMode`
: Query posture for Source Refresh eligibility. Automatic refresh is daemon- or policy-driven and is scoped to tracked Decisions by default; manual refresh is explicitly requested and may inspect Decisions outside the automatic tracking filter.

`UntrackReason`
: Audit reason supplied when an Untrack Source event is emitted, recording why automatic Source Refresh stopped for a Decision, such as rejected signoff, supersession, explicit untrack, or demotion policy. It explains the untracking event; replay does not derive it from neighboring lifecycle events.

`Read/write path`
: Review surfaces, MCP tools, integrations, and mods emit substrate-neutral commands/evidence; governance policy and event store adapters decide materialization.

`Local daemon`
: Local core that validates protocol objects, evaluates governance policy, preserves audit state, performs local grounding, and materializes accepted events.

`Gateway`
: Local edge boundary that adapts operational sources into typed protocol objects before they enter daemon governance.

`Protocol folder`
: In-repo `protocol/` module containing shared object schemas and conformance fixtures used by bot, MCP, integrations, and cloud clients.

`Shared object schema`
: Reusable protocol schema for a core domain object shared by multiple surface contracts.

## Terminology Notes

- `Decision` is not a suggestion, opinion, note, or general product knowledge; in V1 it is also not by itself a code-compliance or feature-readiness verdict.
- `Product Owner` is the default alpha reviewer for product-scoped Decision meaning; it is not a per-candidate reviewer assignment field.
- `Workspace Member` is not a domain-specific role such as compliance owner, payments owner, or security owner.
- `Source` covers both code and non-code observed surfaces; source kinds share governance semantics but may have different capture, refresh, indexing, and grounding implementations.
- `Tracked Decision` is the V1 maintenance boundary: Bicameral keeps promoted shared memory reviewable, not every raw source, rejected candidate, or unpromoted context excerpt ever observed.
- `EvidenceReference` is not proof that the cited source satisfies the claim; it records exactly what source region, tool call, output, file range, or diff hunk the claim cited.
- `SourceEvidence` is retained for the existing source-backed evidence object; use `EvidenceReference` for the broader abstraction across text, agent sessions, commands, diffs, and code regions.
- `Source Refresh` has source-kind-specific implementations. Code source refresh uses GraphStore, GraphSnapshot, GraphSlice, BindingAnchor, and Binding Revalidation machinery; non-code source refresh may use polling, webhooks, API reads, or manual recapture. Automatic refresh is scoped to tracked Decisions unless workspace policy adds another explicit refresh class.
- `RefreshEntry` is an implementation read-model row for Source Refresh queries, not a domain entity.
- `UntrackSourcePayload` is an implementation event payload name, not a domain entity; use `Untrack Source` for the lifecycle verb.
- `DecisionCandidate` is non-canonical until governance policy accepts a review command and the selected event store substrate materializes the event.
- `BindingEvidence` is not compliance, reflection, readiness, or enforcement; it only records a verified relationship between a Decision and a code-shaped target at one GraphSnapshot.
- `BindingProposal` is not accepted `BindingEvidence`; it becomes governance evidence only after daemon governance accepts the transition and the selected event store substrate materializes the accepted event.
- Use `Binding Revalidation` for the domain concept; `RevalidateBindingPayload` is an implementation payload name.
- `ReasoningArtifact` is not canonical Decision Ledger authority, model truth, ReviewEvent authority, or a substitute for governance policy.
- `Refresh extraction` is not Decision promotion; it creates a new hosted advisory artifact for team-visible replacement review.
- `Source` is not immutable evidence; immutable evidence is cited through `SourceSnapshot` and `SourceEvidence`.
- `Ledger View`, dashboards, SurrealDB, search indexes, and hosted graphs are not durable authority.
- SurrealDB is the Enforcement Memory Projection, not an event authority substrate.
- `Enforcement Path` is an architectural evaluation method, not a required hotpath subsystem.
- `Operational receipt` is not a governance event; a receipt that later justifies, challenges, or changes shared authority must be represented through the event store.
- `Signoff` is not compliance, drift, or grounding status.
- `No conflict` means no known unresolved conflict within available evidence, not global consistency across unseen branches, repos, future implementation, or unimplemented checks.
- Frontend, CLI, MCP, connector, and mod surfaces must not create Decisions directly; they use `Promote`.
- External ingest envelopes and tool requests share object vocabulary, but they are separate contracts with different authority and actor semantics.
- Ingest, tool, and egress are separate surface categories: ingest imports evidence, tools request governed actions or queries, and egress exports Bicameral state or advisories outward.
