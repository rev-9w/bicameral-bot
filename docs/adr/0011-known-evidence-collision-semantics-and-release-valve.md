# ADR-0011: Known-Evidence Collision Semantics and Release Valve

**Date:** 2026-05-31  
**Status:** proposed  
**Level:** L1  
**Extends:** ADR-0006 Ledger View, ADR-0007 governance flow, ADR-0010 graph evidence contract
**Related:** `../releases/alpha/desync-ux-hitl-readiness.md`

## Problem

The Decision Ledger needs a conflict invariant, but Bicameral cannot honestly
mean "there are no conflicts anywhere." Local installs do not see every branch,
every repository, every future implementation, or every ungrounded semantic
relationship between source-only Decisions.

If the system treats absence of code grounding as a reason to hold every
Decision in `proposed`, the product becomes unusable before graph coverage is
complete. If it treats "no conflict found" as global truth, it overclaims and
hides later-discovered contradictions.

The missing distinction is:

- source-only approval should be allowed now;
- "no conflict" means no conflict was found within known evidence and enabled
  checks;
- later-discovered conflicts must reopen the relevant Ledger state instead of
  leaving stale approvals untouched.

## Decision

Source-only Decision approval is allowed by default. It is not a workspace
feature flag and not a paid capability. A Decision may move through normal
signoff review without `BindingEvidence` or verified graph evidence.

The Ledger invariant is:

> An approved Decision has no unresolved conflict known to Bicameral within the
> evidence and checks available at the time of approval.

This is a known-evidence invariant, not a global consistency proof.

When no grounded conflict check exists, the system treats the result as "no
known conflict" for signoff purposes. It must preserve the grounding/compliance
axis honestly, usually as `ungrounded`, but it must not block signoff solely
because code grounding or ungrounded semantic conflict detection is absent.

## Known Evidence Scope

Known evidence may include:

- reviewed `SourceEvidence`;
- explicit `conflicts_with` metadata;
- normalized source/Decision feature or scope hints;
- verified local `BindingEvidence`;
- verified local `GraphSnapshot`/`SymbolOccurrence` evidence from ADR-0010;
- hosted/team advisory conflict results, when the workspace opts into that
  service;
- drift or compliance evidence discovered when implementation is later grounded
  to code.

Evidence outside that set is unknown, not implicitly clean.

## Deferred Ungrounded Conflict Detection

Ungrounded conflict detection is a separate future feature. It may compare
source-only Decisions using semantic similarity, feature/scope modeling, or
reviewed domain signals before code grounding exists.

Until that feature exists, absence of ungrounded conflict detection is treated as
no known conflict. It does not keep a Decision in `proposed`.

This does not weaken later review. It simply means the release valve below must
handle contradictions discovered after approval.

## Release Valve: Later-Discovered Conflicts

If Bicameral later discovers that an approved Decision conflicts with another
Decision, the older affected approved Decision is reopened for review:

```text
Decision(signoff.state = approved)
  → later conflict evidence discovered
  → signoff.state = proposed
  → review_state = collision_pending
  → Ledger View shows conflict resolution popup
```

The automatic transition only reopens the Decision. It must not choose the
winner, supersede either Decision, reject either Decision, or claim compliance
resolution. A human reviewer resolves the popup with existing Ledger View
commands such as:

- `supersede_decision`;
- `mark_different_scopes`;
- `reject_signoff`;
- request more grounding or context.

This release valve is intentionally asymmetric: automatic approval may proceed
with no known conflict, but later verified conflict discovery can suspend prior
approval until a reviewer resolves the conflict.

## Conflict Discovery Sources

The release valve may be triggered by:

1. **Hosted/team advisory conflict detection.**  
   A team that opts into the paid advisory conflict service may receive
   cross-branch, cross-repo, active-PR, historical, or broader graph conflict
   evidence that local/free Bicameral could not see.

2. **New implementation grounding or drift evidence.**  
   A newly implemented feature may produce `BindingEvidence` or
   `ComplianceVerdict` evidence showing that an older approved Decision is now in
   conflict, drifted, or superseded by the implementation path.

3. **Future ungrounded conflict detection.**  
   When source-only semantic conflict detection is implemented, it may discover
   conflicts between Decisions that were previously approved under the
   known-evidence invariant.

Only reviewed, verified, or otherwise policy-accepted conflict evidence may
trigger the automatic reopen. Approximate candidates or weak advisories may
produce warnings, but they must not demote signoff state without governance
acceptance.

## Dashboard Behavior

Ledger View must make the release valve visible and reviewable.

When a later-discovered conflict reopens a Decision:

- the row returns to `signoff.state = proposed`;
- the row shows `collision_pending`;
- the detail pane shows the conflict evidence, source of discovery, and
  affected Decisions;
- the conflict resolution popup offers explicit reviewer commands;
- the UI must distinguish this from `stale_source_pending` and
  `needs_grounding_review`.

Ingestion Gate does not own this release valve. It promotes candidates into the
Ledger. Later conflict discovery is a Ledger View concern because it acts on
existing Decisions.

## Relationship To Grounding

`needs_grounding_review` is not the same as `collision_pending`.

- Graph readiness failures mean the view cannot honestly read compliance or
  grounded conflict state yet. Ledger View should show graph indexing/refresh
  progress and fail loudly if readiness does not complete.
- `needs_grounding_review` should be reserved for Decision-specific grounding
  problems such as ambiguous occurrence selection, unsupported constructs, or a
  mismatched binding token/evidence record.
- `collision_pending` means Bicameral has conflict evidence that requires human
  resolution.

Snapshot mismatch or unknown graph evidence must not be treated as a conflict by
itself. It may block a graph-grounded collision check, but it does not block
source-only signoff under this ADR.

## Graph Readiness And Grounding Review Actions

Ledger View must distinguish workspace or view-level graph readiness from
Decision-specific grounding review.

Keep `needs_grounding_review` as the current review-state name. Do not split
canonical governance state into separate states such as `grounding_blocked`,
`auto_revalidation_pending`, or `human_grounding_review_required`. That
distinction belongs in review projection metadata:

- workspace or view-level graph readiness uses `GraphReadiness`;
- Decision-specific grounding or binding evidence problems use
  `review_state = needs_grounding_review`;
- accepted conflict evidence uses `review_state = collision_pending`.

`needs_grounding_review` means that a specific Decision has a grounding or
binding evidence problem that needs reviewer input or explicit policy handling.
It does not mean general graph indexing progress, graph staleness, or conflict
evidence.

Graph readiness is checked before a Ledger View compliance or grounded-conflict
read. It applies to the requested snapshot scope for the view, not to every
Decision row individually.

ADR-0010 is the single source of truth for `GraphReadiness` and
`GraphEvidenceState` meanings, retryability, surface behavior, and required
actors. This ADR only adds the release-valve rule: unresolved graph grounding
must not produce `collision_pending`.

Unresolved graph grounding must not produce `collision_pending`. Source-only
signoff remains allowed when no conflict is known, and an approved Decision may
still have `compliance = ungrounded`. If verified or policy-accepted conflict
evidence is later discovered, the release valve in this ADR reopens the affected
Decision to `signoff.state = proposed` with `review_state = collision_pending`.

Ingestion Gate does not own graph readiness. It handles source evidence and
candidate promotion. Ledger View owns graph readiness because grounding,
bindings, compliance reads, and later-discovered conflicts operate over existing
Decision Ledger state.

Future protocol and dashboard work should add a concrete `GraphReadiness` view
model. The exact field names may change during implementation, but the shape
should carry state, snapshot scope, reason, retryability, required actor, and
allowed actions such as refresh status, retry index, fetch base ref, compute
merge-base, rebuild graph snapshot, request hosted graph check, configure local
graph, or proceed source-only.

Alpha UX and HITL routing for those readiness and grounding gaps are defined in
`../releases/alpha/desync-ux-hitl-readiness.md`. In alpha, unresolved graph
gaps should be shown as `review_needed`, `readiness_blocked`, or `source_only`
product states with explicit human actions. They must not be collapsed into
`collision_pending`, and they must not be hidden behind a generic "no conflict"
result.

## Consequences

Positive:

- Bicameral remains useful before code grounding and ungrounded conflict
  detection are complete.
- The product promise becomes honest: no known unresolved conflict, not global
  proof of consistency.
- Paid advisory conflict detection has a clear release valve without becoming
  durable authority.
- Dashboard conflict resolution stays human-owned.

Negative / risks:

- An approved Decision may later be reopened, which users must understand as a
  normal part of adaptive governance.
- The event model needs an auditable reopen transition.
- Dashboard v0.1 must distinguish "proposed because newly promoted" from
  "proposed because an approved Decision was reopened for conflict resolution."
- Dashboard and protocol work must carry graph readiness metadata without
  promoting operational indexing state into canonical Decision lifecycle state.

## Non-Goals

This ADR does not define:

- the ungrounded semantic conflict detection implementation;
- hosted Conflict Oracle internals;
- graph indexing behavior beyond ADR-0010;
- automatic winner selection between conflicting Decisions;
- automatic supersession or rejection.

## Follow-Up Implementation Work

1. Define the event that reopens an approved Decision to
   `signoff.state = proposed` with `review_state = collision_pending`.
2. Add Ledger View copy and actions for reopened approved Decisions.
3. Add conformance fixtures for later-discovered hosted advisory conflicts.
4. Add conformance fixtures for implementation grounding that causes an older
   Decision to become drifted/conflicting.
5. Track ungrounded conflict detection as a separate feature or ADR.
6. Add a concrete `GraphReadiness` dashboard/API view model carrying snapshot
   scope, retryability, required actor, and allowed actions.
7. Add Ledger View affordances for graph readiness failures and
   Decision-specific `needs_grounding_review` resolution.
8. Add conformance fixtures covering every ADR-0010 `GraphEvidenceState` mapping
   above.

## References

- [Issue #19](https://github.com/BicameralAI/bicameral-bot/issues/19):
  design-resolution request for HITL behavior around `needs_grounding_review`.
- [Issue #13](https://github.com/BicameralAI/bicameral-bot/issues/13):
  dependency/collision check design that established graph blockers are not
  conflicts.
- [Issue #2](https://github.com/BicameralAI/bicameral-bot/issues/2) and
  [PR #17](https://github.com/BicameralAI/bicameral-bot/pull/17):
  snapshot-scoped graph contract that introduced ADR-0010 evidence states.
- ADR-0006 for Ledger View and Ingestion Gate dashboard boundaries.
- ADR-0007 for substrate-neutral governance state and review commands.
- ADR-0010 for `GraphSnapshot`, `SymbolOccurrence`, `BindingEvidence`, and
  `GraphEvidenceState` semantics.
