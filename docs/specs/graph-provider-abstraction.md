# Graph Provider Abstraction And CodeTargetIdentity

**Date:** 2026-06-06
**Status:** proposed
**Issue:** https://github.com/BicameralAI/bicameral-bot/issues/154
**Related:** ADR-0010, ADR-0012, ADR-0015, ADR-0017, ADR-0021;
`code-grounding-governance-guideline.md`;
`enforcement-memory-projection.md`

## Problem

Bicameral's current local grounding path is intentionally conservative. The
Rust `SymbolResolver` is a safe first implementation slice for exact
snapshot-scoped evidence, but it is not the completed graph-grounding roadmap.

Issue #154 asks whether Bicameral should evaluate a CodeGenome-style graph
substrate for:

- code facts;
- code target identity and continuity;
- impact analysis;
- cross-language graph intelligence;
- preflight and enforcement-memory grounding;
- richer support for `BindingProposal`, Binding Revalidation, and
  `RevalidationOutcome`.

The question is not whether CodeGenome, or any graph engine, should own
Bicameral governance authority. It must not. The question is whether richer
graph engines should be accepted as optional evidence providers behind the
ADR-0010 codegraph contract.

## External Reference

The referenced CodeGenome repository describes itself as a research prototype
for a content-addressed, multi-layer program analysis graph. Its README says it
combines syntax, semantic, control/data-flow, process, runtime, SCIP, and LSP
observations into one graph; uses BLAKE3 identities; fuses independent edge
confidence via noisy-OR; and includes an experiment engine for hill-climbing on
graph quality. It also explicitly marks the project as not production-ready
with changing APIs.

That makes CodeGenome useful as direction and research input, not as a direct
production dependency for Bicameral v0.x.

Reference:
https://github.com/MythologIQ-Labs-LLC/CodeGenome

## Decision

Adopt a graph provider abstraction direction.

CodeGenome-style capability is directionally useful, but it should be treated
as an optional provider behind ADR-0010, not as:

- a replacement for the Bicameral event store;
- a replacement for daemon governance policy;
- a direct required dependency;
- an authority surface;
- a reason to retire the Rust resolver before a provider contract is accepted.

The Rust `SymbolResolver` remains the reference exact-validation slice and
conformance baseline. A richer provider may add language coverage, identity
continuity, impact analysis, and advisory ranking only by mapping its outputs
into Bicameral-owned graph vocabulary.

## Provider Contract

A graph provider may feed Bicameral graph-backed workflows only when it can
return provider output through this minimum contract:

- `GraphSnapshot` identity:
  - `graph_snapshot_id`;
  - `repo_id`;
  - `validated_sha` / commit SHA;
  - `index_version`;
  - provider identity and version.
- claim identity:
  - file path;
  - range, when relevant;
  - symbol name or qualified name, when relevant;
  - binding target kind;
  - structural hash or provider-specific identity, when available.
- evidence state:
  - one ADR-0010 `GraphEvidenceState`;
  - exact-vs-approximate classification;
  - readiness/freshness metadata.
- provenance:
  - parser/resolver/indexer identity;
  - source overlay or observation kind;
  - confidence score when the provider has one;
  - evidence bundle or trace sufficient for review.
- scope:
  - requested `TaskIntent`;
  - `GraphScopePlan`;
  - `ScopeSufficiencyProof` for verified or absent claims.

Only substrate-specific exact checks over a sufficient scope may return
`GraphEvidenceState::verified`. Confidence-fused or probabilistic provider
outputs may rank candidates and support policy recommendations, but they remain
`approximate_candidate` or another non-verified state until exact validation
succeeds.

## CodeTargetIdentity

`CodeTargetIdentity` is a Bicameral-owned abstraction. Providers may contribute
identity evidence, but they do not define canonical product identity.

`CodeTargetIdentity` relates code targets across `GraphSnapshot`s when line
ranges, file locations, symbols, or implementation structure change.

Required shape:

- original and current `GraphSnapshot` identity;
- target kind, such as file path, code region, symbol, dependency, workflow, or
  deploy surface;
- original and current target coordinates;
- continuity evidence, such as:
  - content/blob hash;
  - structural hash;
  - symbol name or qualified name;
  - resolver-specific identity;
  - provider-specific identity;
  - move/rename evidence;
  - matching imports, callers, callees, implementations, or references when
    relevant;
- evidence state;
- confidence, when the provider supplies it;
- provenance and freshness;
- sufficiency proof for the requested identity task.

Provider-specific identity, including UOR-style or content-addressed identity,
is evidence inside `CodeTargetIdentity`. It is not the canonical identity by
itself.

## Evidence Mapping Rules

Graph providers must map into ADR-0010 states without probability laundering:

| Provider output | Bicameral state |
|---|---|
| Exact proof over sufficient requested scope | `verified` |
| Exact inspected absence over sufficient requested scope | `not_found` |
| Unindexed required file/neighborhood | `unknown_not_indexed` |
| Stale snapshot, stale file hash, parser/index drift, or dirty mismatch | `unknown_stale` |
| Multiple unresolved candidate targets | `ambiguous` |
| Language, file type, generated artifact, macro behavior, or edge kind outside exact support | `unsupported` |
| Ranked, semantic, confidence-fused, or LLM-assisted candidate without exact proof | `approximate_candidate` |
| Cross-repo, team-active-PR, hosted-only, or unavailable remote visibility | `hosted_required` readiness/scope output |

High confidence may influence ordering, reviewer prompts, cost policy, hosted
recommendations, or advisory governance proposals. It must not promote a claim
to `verified`.

## Useful v0.x Capabilities

Useful local or optional-provider capabilities for v0.x:

- multi-language extraction that maps into Bicameral evidence states;
- content-addressed file/region/symbol identity as continuity evidence;
- snapshot-scoped occurrence evidence;
- move and rename candidate generation;
- bounded impact analysis over local files/symbols;
- exact validation gates for AI-suggested grounding;
- provider provenance and freshness reporting.

Hosted/team-only or future capabilities:

- cross-repo/federated graphs;
- continuous multi-branch refresh;
- team active-PR visibility;
- large-scale confidence fusion;
- Conflict-Oracle-style intelligence;
- historical organization-wide grounding optimization.

## Research Loop Option

Kevin's review noted that CodeGenome is itself a lab experiment around active
memory representation, retrieval, and self-improving graph quality. Bicameral
should consider owning that research loop under its governance model rather
than only consuming an external provider.

If Bicameral runs an active-memory experiment loop, each experiment step should
be governed as evidence-bearing work:

- proposed graph-quality change;
- input corpus and snapshot scope;
- metric and fitness function;
- observed result;
- regression or falsification evidence;
- reviewer or policy acceptance before the result affects product behavior.

This remains future research scope. It does not change v0.x provider
boundaries.

## Integration Posture

Evaluation stance:

- Direct dependency: rejected for now.
- Optional provider behind ADR-0010: accepted direction.
- Hosted advisory inspiration: accepted interim use.
- Substrate replacement: rejected.

No implementation should wire a provider directly into governance
materialization. Provider output enters Bicameral as graph facts,
`BindingProposal`s, search/relevance candidates, impact evidence, or
revalidation observations. Accepted `BindingEvidence`, durable
`RevalidateBinding` history, compliance, signoff, and conflict outcomes still
require daemon policy and event-store materialization.

## Required Follow-Up

Open implementation/design follow-ups only after this RFQ is accepted:

- define concrete provider response structs and fixtures;
- sharpen `CodeTargetIdentity` in protocol/API docs when implementation starts;
- decide whether provider support lands first as local optional configuration
  or hosted advisory service;
- add conformance fixtures showing probability does not become `verified`;
- add provider-agnostic enforcement-memory fixtures for accepted
  `BindingEvidence`;
- decide whether CodeGenome research-loop evaluation belongs in a factory or
  product research track.

## Source Anchors

- [ADR-0010](../adr/0010-snapshot-scoped-local-code-graph-contract.md)
  defines snapshot-scoped graph evidence and the `GraphEvidenceState`
  authority boundary.
- [ADR-0012](../adr/0012-rust-symbolresolver-boundary-and-followups.md)
  keeps the Rust resolver as a first local slice, not the completed roadmap.
- [ADR-0015](../adr/0015-reasoning-provider-boundary-and-hosted-artifact-exception.md)
  provides the analogous provider-backed enrichment boundary for LLM reasoning.
- [ADR-0017](../adr/0017-binding-toolrequest-evidence-contract.md)
  restricts binding materialization to verified graph evidence.
- [ADR-0021](../adr/0021-graphstore-snapshot-slice-lifecycle.md)
  defines GraphStore snapshot and slice lifecycle identity.
- [Code-Grounding Governance Guideline](../code-grounding-governance-guideline.md)
  states the bot-owned authority and CodeIdentity/CodeGenome direction.
- [Enforcement Memory Projection](enforcement-memory-projection.md)
  defines provider-agnostic projection of accepted authority to code/work
  relationships.

## Non-Goals

- Do not implement a CodeGenome integration here.
- Do not require replacing the Rust resolver.
- Do not change governance authority or event-store materialization rules.
- Do not make provider confidence equivalent to accepted governance evidence.
- Do not store provider graph indexes as canonical event-store artifacts.
