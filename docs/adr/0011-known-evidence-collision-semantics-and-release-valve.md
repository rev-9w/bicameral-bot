# ADR-0011: Known-Evidence Collision Semantics and Release Valve

**Date:** 2026-05-31  
**Status:** proposed  
**Level:** L1  
**Extends:** ADR-0006 Ledger View, ADR-0007 governance flow, ADR-0010 graph evidence contract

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

| `GraphReadiness.state` | Meaning | Automatic daemon action | Dashboard action | Required actor |
|---|---|---|---|---|
| `ready` | Required graph snapshot is available for the requested compliance or grounded read. | None. | Show grounded compliance, bindings, and grounded conflict state normally. | None. |
| `indexing` | Snapshot or graph neighborhood is being built. | Continue indexing or lazy expansion. | Show view-level indexing state and allow status refresh. | Daemon. |
| `stale` | Index exists but does not match the requested commit, index version, or parser/resolver version. | Revalidate or rebuild the graph snapshot. | Rebuild graph snapshot; if base or merge-base is missing, fetch or compute it before retrying. | Daemon; workspace member when fetching refs is required. |
| `failed` | Indexing or revalidation failed. | None after failure, except retry when recoverable. | Show the failure reason, offer retry, and allow source-only review when policy permits. | Daemon or workspace member, depending on the failure. |
| `not_configured` | Local graph support is unavailable for this workspace. | None. | Configure local graph support, request hosted/team graph check, or proceed source-only when policy permits. | Workspace member or admin. |

ADR-0010 graph evidence states then map to dashboard behavior as follows:

| `GraphEvidenceState` | Classification | Retryable | Dashboard behavior | Required actor |
|---|---|---|---|---|
| `verified` | Positive verified evidence. | No. | May materialize `BindingEvidence`, support compliance conclusions, or support blocking governance results when policy accepts the evidence. | None unless policy requires review. |
| `not_found` | Verified negative evidence: the requested snapshot was inspected and the target symbol, file, edge, or range was absent. | Yes, with a different target or snapshot. | Show that the inspected target was absent. If that contradicts the intended binding, offer binding refinement, retry at another snapshot, or source-only review. | Reviewer or workspace member only when correction is needed. |
| `unknown_not_indexed` | Usually a readiness or lazy-expansion gap. | Yes. | Queue indexing or lazy expansion and show view-level `indexing`, unless the unresolved gap remains scoped to one Decision after retry. | Daemon first. |
| `unknown_stale` | Usually a readiness or revalidation gap. | Yes. | Rebuild or revalidate the snapshot and show view-level `stale`. If accepted binding evidence no longer matches its declared snapshot, mark the Decision `needs_grounding_review`. | Daemon first; reviewer for mismatched accepted evidence. |
| `ambiguous` | Decision-specific grounding issue. | Yes, with disambiguation. | Mark the Decision `needs_grounding_review`, show candidate occurrences, and allow the reviewer to choose an occurrence or refine the binding hint. | Reviewer or workspace member. |
| `unsupported` | Capability limit for exact local validation. | Sometimes. | Block verified binding or compliance from this evidence. If tied to a Decision binding, show `needs_grounding_review`; allow hosted check, source-only/advisory review, or manual binding revision. | Reviewer, workspace member, or admin depending on the action. |
| `approximate_candidate` | Search hint, not graph evidence. | Yes, by exact validation. | Show as a suggestion only. Allow exact validation or query refinement. It must not materialize a binding or produce a blocking governance result. | Daemon or reviewer. |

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
