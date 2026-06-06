# ADR-0022: Graph Provider Abstraction

**Date:** 2026-06-06
**Status:** proposed
**Level:** L1
**Issue:** https://github.com/BicameralAI/bicameral-bot/issues/154
**Extends:** ADR-0010 snapshot-scoped local code graph contract; ADR-0012 Rust
SymbolResolver boundary
**Related:** ADR-0015 enforcement memory projection; ADR-0017 binding
ToolRequest evidence contract; ADR-0019 grounded preflight compliance
readiness; ADR-0021 GraphStore snapshot and slice lifecycle;
[Enforcement Memory Projection Spec](../specs/enforcement-memory-projection.md)

## Problem

ADR-0010 defines snapshot-scoped graph evidence and an evidence-state
vocabulary. ADR-0012 ships the first bot-owned grounding slice as a Rust-first
`SymbolResolver` and is explicit that additional languages are not implied by
that slice.

That leaves a direction question raised in #154: should Bicameral's long-term
code-facts layer remain a series of one-language resolvers, or should it source
code facts from a richer multi-language graph substrate (for example a
CodeGenome-style content-addressed program graph)?

The risk is not capability. The risk is authority laundering. A richer
substrate brings multi-language extraction, content-addressed identity, impact
propagation, and per-edge confidence — but it also brings probability-scored
edges and self-tuning accuracy loops that must never become accepted governance
authority by accident. ADR-0010 already forbids promoting approximate evidence
to `verified`; this ADR defines how an external graph provider plugs in without
breaking that rule.

## Decision

Bicameral defines a **graph provider abstraction**. A richer code graph
substrate is adopted as an **optional provider behind ADR-0010**, not as a
replacement for the bot-owned grounding authority or the event-store
materialization model.

The authority boundary is unchanged. Graph providers return evidence,
identity, confidence, provenance, and freshness. The local daemon's governance
and the selected event store decide what becomes accepted `BindingEvidence`.
The Rust `SymbolResolver` (ADR-0012) remains the reference exact-validation
slice and the conformance baseline until a provider contract is accepted; it is
not retired by this ADR.

### Provider contract

Any graph provider — the built-in Rust resolver, an external substrate, or a
hosted service — must map its outputs into the existing ADR-0010 vocabulary
before they can influence governance:

- `GraphSnapshot` identity: `graph_snapshot_id`, `repo_id`, `commit_sha`,
  `index_version`, plus provenance fields when known.
- Per-claim `GraphEvidenceState` drawn only from the ADR-0010 enum
  (`verified`, `not_found`, `unknown_not_indexed`, `unknown_stale`,
  `ambiguous`, `unsupported`, `approximate_candidate`).
- File/range plus blob or structural evidence on every `verified` claim.
- Parser/resolver provenance metadata identifying the producing provider and
  version.
- Freshness/readiness consistent with ADR-0019 graph readiness.
- An explicit exact-vs-approximate boundary: only the provider's own
  substrate-specific **exact** check may yield `verified`.

A provider that cannot supply these for a given claim returns an explicit
non-verified state. It does not substitute a best-effort answer.

### Confidence mapping

Provider confidence (including fused, noisy-OR, or self-tuned scores) maps to
`approximate_candidate` and may inform policy **recommendations** only. It can
never promote a claim to `verified`. Promotion to `verified`, and therefore
eligibility to materialize `BindingEvidence`, requires an exact snapshot-scoped
check. This is the non-negotiable mapping rule and the primary thing a provider
integration is reviewed against.

### CodeTargetIdentity

`CodeTargetIdentity` is a **product-owned abstraction**. It must be
*expressible* as content-addressed identity (blob or structural hash) over a
`GraphSnapshot`, but Bicameral does not adopt a provider's identity scheme
(UOR-style or otherwise) as its canonical identity. Providers map *into*
Bicameral's `SymbolOccurrence` / `GraphSnapshot` identity; they do not define
it. A sharper definition of `CodeTargetIdentity` for cross-snapshot continuity
is in scope for this ADR's follow-up work, informed by — but not bound to —
content-addressed and UOR identity concepts.

## Product Boundary

Useful for local/v0.x behind this contract: multi-language extraction,
content-addressed identity, snapshot-scoped occurrence evidence, and
move/rename/impact continuity.

Hosted/team only, consistent with the ADR-0010 split: cross-repo/federated
graphs, confidence fusion at scale, continuously refreshed multi-branch graphs,
and Conflict-Oracle-style intelligence. Hosted providers still return evidence
and proposals; they do not become durable decision authority.

## Research Note

The candidate substrate evaluated in #154
([MythologIQ-Labs-LLC/CodeGenome](https://github.com/MythologIQ-Labs-LLC/CodeGenome))
is itself a research prototype: a content-addressed "Unified Code Reality
Graph" whose central thesis is the efficiency of storage and retrieval for an
active-memory system, driven by a self-evolving experiment engine that
hill-climbs on its own accuracy (a Karpathy-style loop).

This ADR records an explicit strategic option beyond pure consumption:
Bicameral may **take up that research loop within its own framework**, running
the active-memory storage/retrieval experiment under Bicameral governance so
that each hill-climb iteration is a governed, evidence-bearing Decision. The
governed harness is attractive precisely because it forces provenance and
falsifiability on every iteration, and because the confidence-to-`verified`
boundary above is exactly the invariant such a loop must respect. Pursuing the
loop is not decided here; it is recorded as a candidate research direction for a
separate proposal.

## Consequences

Positive:

- A clear seam lets Bicameral source richer code facts without moving
  authority into a probabilistic substrate.
- The Rust resolver stays the conformance baseline, so provider integrations
  are testable against known-exact behavior.
- The confidence boundary is stated once and reused for every provider.

Negative / risks:

- A provider abstraction adds an integration surface that must be conformance
  tested per provider.
- Mapping rich provider output into the ADR-0010 vocabulary will lose
  provider-native richness at the governance boundary, by design.
- Evaluating an unstable research prototype as a provider carries churn risk;
  the optional-provider stance contains it.

## Non-Goals

- Do not implement a graph-provider integration in this ADR (per #154, the RFQ
  is documentation-only).
- Do not change governance authority or event-store materialization rules
  (ADR-0005, ADR-0007).
- Do not make graph confidence equivalent to accepted governance evidence.
- Do not require replacing the Rust resolver before a provider contract is
  accepted.
- Do not adopt a provider's identity scheme as Bicameral's canonical
  `CodeTargetIdentity`.

## Follow-up

1. Define the sharper `CodeTargetIdentity` continuity contract (cross-snapshot
   identity over moves/renames/structural change).
2. Specify the provider conformance fixture set, reusing the ADR-0010
   validate-then-bind snapshot cases against any candidate provider.
3. Decide, in a separate proposal, whether Bicameral adopts the active-memory
   research loop internally.

## References

- [#154 RFQ: Evaluate CodeGenome-style codegraph substrate for code target
  identity](https://github.com/BicameralAI/bicameral-bot/issues/154)
- [MythologIQ-Labs-LLC/CodeGenome](https://github.com/MythologIQ-Labs-LLC/CodeGenome)
- ADR-0010 snapshot-scoped local code graph contract
- ADR-0012 Rust SymbolResolver boundary and follow-ups
- [Code Property Graph specification](https://cpg.joern.io/)
