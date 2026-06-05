# ADR-0021: Preflight Search Strategy And Readiness Semantics

**Date:** 2026-06-05  
**Status:** proposed  
**Level:** L1  
**Issue:** https://github.com/BicameralAI/bicameral-bot/issues/137  
**Related:** ADR-0010, ADR-0011, ADR-0017, ADR-0019  
**Parent:** ADR-0019 grounded preflight and compliance readiness

## Problem

ADR-0019 establishes the contract for `preflight.run` as a bot-owned
`ToolRequest` query that returns relevant Decisions and candidates with
deterministic relevance results, graph readiness metadata, evidence states, and
compliance readiness visibility. It defines the response shape and implementation
boundary but intentionally defers the concrete search pipeline, readiness mode
taxonomy, partial-graph sufficiency criteria, and the separation between
top-level readiness and per-Decision evidence state.

This ADR fills that gap. Without these definitions, implementers must invent
the search order, readiness progression, partial-graph thresholds, and
readiness-versus-evidence separation at implementation time, producing
inconsistent behavior across surfaces and untestable ordering.

## Decision

### Preflight Search Order

`preflight.run` executes a deterministic six-stage pipeline. Each stage enriches
the result set; no stage may silently discard results produced by earlier stages.

```text
Stage 1 — Source-only retrieval
Stage 2 — Diff/path/symbol extraction
Stage 3 — Graph lookup
Stage 4 — Binding overlap
Stage 5 — Deduplication
Stage 6 — Deterministic ordering
```

#### Stage 1: Source-only retrieval

Query the Decision Ledger and candidate store for Decisions and candidates whose
source text, title, or scope hints match the requested preflight query terms.

Input: caller-supplied query terms, file paths, or symbol names.

Output: a set of `(decision_or_candidate_id, relevance_reason: source_text_match)`.

This stage always runs. It is the baseline that makes preflight useful before any
graph or diff context exists.

#### Stage 2: Diff/path/symbol extraction

Extract structured context from the workspace state:

- changed file paths from `git diff` against the resolved base;
- changed or added symbol names when a supported parser is available;
- diff-context terms from changed hunks.

Input: locally resolved snapshot scope (HEAD, base, merge-base).

Output: enriched query signals — file paths, symbol names, diff terms — that
feed into Stage 3 and Stage 4.

If the workspace has no diff (e.g. preflight at HEAD with no uncommitted
changes), this stage produces an empty signal set and the pipeline continues
with Stage 1 results only.

#### Stage 3: Graph lookup

For each resolved `GraphSnapshot` in the preflight scope, query the local graph
index for `SymbolOccurrence` records and file-neighborhood facts matching the
signals from Stage 2.

Input: Stage 2 signals, resolved `GraphSnapshot` identities.

Output: `(decision_or_candidate_id, relevance_reason: graph_match, evidence_state)`
tuples for Decisions or candidates whose existing grounding overlaps the
queried graph facts.

Graph lookup only runs when at least one `GraphSnapshot` in the requested scope
has `GraphReadiness.state = ready` or `indexing` (with available partial
results). When no graph snapshot is available, this stage is skipped and the
pipeline continues with whatever results Stages 1–2 produced.

#### Stage 4: Binding overlap

Compare Stage 2 signals (file paths, symbol names, diff regions) against
existing materialized `BindingEvidence` in the Decision Ledger.

Input: Stage 2 signals, durable `BindingEvidence` records.

Output: `(decision_or_candidate_id, relevance_reason: binding_overlap)` tuples
for Decisions whose accepted binding targets overlap the current diff scope.

Binding overlap is deterministic: it compares file paths, ranges, and qualified
symbol names from accepted `BindingEvidence` against the extracted diff signals.
It does not require graph indexing — it reads previously accepted evidence.

#### Stage 5: Deduplication

Merge results from Stages 1–4:

- A Decision or candidate appears at most once in the final result set.
- When a Decision matches through multiple stages, all relevance reasons are
  preserved on the single result row.
- Promoted candidates do not duplicate their materialized Decisions.
  If a candidate has been promoted to a Decision, only the Decision appears.

#### Stage 6: Deterministic ordering

Sort the deduplicated result set by:

1. Readiness severity (descending): results requiring attention sort first.
   Order: `hosted_required` > `stale` > `not_indexed` > `partially_grounded` >
   `grounded_local` > `diff_scoped` > `source_only`.
2. Within the same readiness mode: stable sort by `decision_or_candidate_id`.

This ordering is deterministic for any given input and must be reproducible in
fixture tests.

## Progressive Readiness Modes

Each preflight result carries a `result_readiness` mode that describes how much
evidence supported the match. These modes form a progression from least to most
grounded:

| Mode | Meaning | Minimum evidence |
|---|---|---|
| `source_only` | Matched by source text, title, or scope hints only. No diff context, graph evidence, or binding overlap contributed. | Stage 1 match. |
| `diff_scoped` | Matched or enriched by diff/path/symbol extraction, but no graph evidence or binding overlap is available. | Stage 2 signals contributed to the match. |
| `partially_grounded` | Some binding evidence or graph evidence exists for this Decision, but not all relevant snapshots in the requested scope are indexed or current. | At least one Stage 3 or Stage 4 match, plus at least one unresolved or stale snapshot in scope. |
| `grounded_local` | All locally resolvable snapshots in the requested scope are indexed and graph/binding evidence is available for this Decision's targets. | Stage 3 or Stage 4 match with all requested local snapshots resolved and `GraphReadiness.state = ready`. |
| `hosted_required` | The result requires hosted or team graph visibility for completeness. Local evidence may exist but the requested or implied scope includes branches, repos, or team state not visible locally. | Any match, plus at least one `unknown_scope` entry in the preflight response. |
| `stale` | Graph index exists for this Decision's targets but does not match the requested snapshot, parser version, or index version. | Stage 3 attempted but `GraphEvidenceState = unknown_stale` for the relevant targets. |
| `not_indexed` | Required snapshots or file neighborhoods have not been parsed or resolved. | Stage 3 attempted but `GraphEvidenceState = unknown_not_indexed` for the relevant targets. |

### Mode assignment rules

1. A result starts at `source_only`.
2. If Stage 2 signals contributed to the match, upgrade to `diff_scoped`.
3. If Stage 3 or Stage 4 produced evidence:
   - If all local snapshots are resolved and ready: `grounded_local`.
   - If some but not all are resolved/ready: `partially_grounded`.
   - If the relevant graph evidence is stale: `stale`.
   - If the relevant graph evidence is not indexed: `not_indexed`.
4. If the preflight scope includes `unknown_scope` entries that affect this
   Decision's targets: `hosted_required` overrides the local mode.
5. Stale and not-indexed take priority over `partially_grounded` when the
   degraded evidence is for the specific Decision's targets — they signal
   actionable remediation, not partial success.

### Top-level readiness vs per-result readiness

The preflight response carries two readiness layers:

**Top-level readiness** (`readiness` in the response root) describes the
environment state for the entire preflight scope:

- `readiness.state`: ADR-0010 `GraphReadiness` for the requested scope.
- `readiness.snapshot_scope`: which snapshots were considered.
- `readiness.snapshot_resolution`: resolved and unresolved refs.
- `readiness.unknown_scope`: scopes not visible locally.
- `readiness.warnings`: bounded user-facing warnings.

Top-level readiness is a transient environment fact. It reflects the current
indexing state, ref availability, and daemon capabilities at query time. It must
not be copied into durable Decision lifecycle state (signoff, compliance,
review).

**Per-result readiness** (`result_readiness` on each result row) describes how
much evidence supported this specific Decision's match. It is derived from the
pipeline stages and the evidence states encountered for this Decision's targets.

Per-result readiness is also transient — it describes the query-time evidence
quality, not a durable Decision property. A Decision that shows `stale` in one
preflight may show `grounded_local` after the daemon rebuilds the graph index.

The separation ensures:

- Top-level readiness tells the caller whether the environment is healthy enough
  for useful preflight results overall.
- Per-result readiness tells the caller how confident to be about each
  individual Decision's relevance and evidence.
- Neither layer writes into `Decision.signoff`, `Decision.compliance_state`, or
  `Decision.review_state`. Those are durable lifecycle states that change only
  through governed events.

## Partial Graph Sufficiency

Not every preflight query requires a fully indexed graph across all snapshots.
The following criteria define when partial graph slices are sufficient and when
full or hosted graph is required:

### Partial graph is sufficient when

1. **Source-only or diff-scoped preflight is the goal.** If the caller requests
   preflight for relevance surfacing (not compliance assessment), source-only
   and diff-scoped results are useful without any graph evidence.

2. **HEAD-only scope with ready snapshot.** If the requested scope is only
   `HEAD` and the HEAD snapshot is indexed and ready, the graph slice for HEAD
   is sufficient. Unindexed base or merge-base snapshots degrade individual
   result readiness to `partially_grounded` but do not block the query.

3. **Binding overlap covers the diff.** If existing `BindingEvidence` targets
   overlap the diff signals from Stage 2, those results are `grounded_local` or
   `partially_grounded` regardless of whether the graph index covers additional
   non-overlapping neighborhoods.

4. **Advisory/informational use.** When the caller is an LLM agent requesting
   context before code changes (the primary `preflight.run` use case), partial
   results with honest readiness modes are more useful than blocking until full
   indexing completes.

### Full local graph is required when

1. **Compliance readiness assessment.** If the caller or governance policy
   requests compliance readiness for a specific Decision, all locally resolvable
   snapshots in the requested scope must be indexed and ready for that
   Decision's binding targets. Otherwise, the compliance readiness result must
   carry `partially_grounded`, `stale`, or `not_indexed` and cannot produce a
   grounded compliance conclusion.

2. **Grounded conflict check.** ADR-0011's known-evidence collision check
   requires verified evidence. A partial graph cannot support a grounded
   conflict conclusion — only a `grounded_local` result with all requested
   snapshots resolved may contribute to collision evidence.

### Hosted graph is required when

1. **Cross-branch or cross-repo scope.** If the requested or implied scope
   includes branches not locally present, other repositories, or team-wide
   active PR state, the local daemon cannot resolve those snapshots. The
   response must include `unknown_scope` entries with `state: hosted_required`.

2. **Team-wide conflict detection.** Local no-conflict results are limited to
   locally resolved snapshots. Team-wide or cross-repo conflict detection
   requires the hosted Conflict Oracle or equivalent team graph service.

3. **Stale binding verification across remote refs.** If accepted
   `BindingEvidence` references a snapshot that is no longer locally available
   (e.g. a force-pushed or deleted remote branch), verifying currentness
   requires hosted graph access or explicit ref fetch.

## Local No-Conflict Reporting

Local preflight must not present "no conflict found" as global consistency.

### Reporting contract

When preflight finds no conflicts within its resolved scope:

```json
{
  "conflicts": [],
  "conflict_scope": "local_resolved_snapshots",
  "conflict_scope_detail": {
    "resolved_snapshots": ["HEAD", "merge-base(origin/dev, HEAD)"],
    "unknown_scope": [
      {
        "scope": "team_active_prs",
        "state": "hosted_required"
      },
      {
        "scope": "cross_repo_decisions",
        "state": "hosted_required"
      }
    ]
  },
  "warnings": [
    "No conflict found within locally resolved snapshots. This does not imply global or team-wide consistency."
  ]
}
```

### Rules

1. `conflict_scope` is always `local_resolved_snapshots` for local preflight.
   It must never be `global`, `team`, or `complete`.

2. Every `unknown_scope` entry from top-level readiness that could contain
   conflict-relevant state must appear in `conflict_scope_detail.unknown_scope`.

3. The no-conflict warning is mandatory when `unknown_scope` is non-empty.
   Surfaces may present this as a subtle indicator rather than an alert, but
   they must not suppress it.

4. ADR-0011 collision semantics apply: unknown graph visibility is not a
   conflict by itself, but it is also not evidence of no conflict. The
   known-evidence invariant holds — approval proceeds with no known conflict,
   but later-discovered conflicts may trigger the release valve.

5. Preflight must not produce `collision_pending` from unresolved graph
   grounding. Only verified or policy-accepted conflict evidence may trigger
   `collision_pending` through a governed event, not through a query result.

## Implementation Notes

This ADR is a design decision, not implementation. Implementation is tracked
separately under issue #140. The following notes constrain future implementation:

- The six-stage pipeline must be testable with fixture inputs at each stage
  boundary, not only at the final output.
- Stage ordering is strict: Stages 1–4 produce results, Stage 5 deduplicates,
  Stage 6 orders. No stage may reorder or filter results from a prior stage
  except through the defined dedup rules.
- `result_readiness` assignment must be deterministic given the same pipeline
  inputs and graph/binding state.
- Readiness mode names must be stable across versions for API consumers.
- The pipeline must degrade gracefully: if graph indexing is unavailable, the
  pipeline still returns source-only and diff-scoped results. If diff context
  is unavailable, the pipeline still returns source-only results.

## Consequences

Positive:

- preflight search order is explicit and fixture-testable at each stage;
- progressive readiness modes give callers actionable confidence signals without
  false precision;
- partial graph sufficiency criteria prevent blocking on full indexing when
  partial results are useful;
- top-level readiness and per-result readiness are cleanly separated, preventing
  transient environment state from leaking into durable Decision lifecycle;
- local no-conflict reporting is honest about its scope and integrates with
  ADR-0011 known-evidence collision semantics.

Risks:

- seven readiness modes may be more granularity than early callers need;
  surfaces should consider collapsing display into fewer visual states while
  preserving the full mode in the API;
- deterministic ordering by readiness severity may surface low-evidence results
  prominently; callers must understand that high sort position means "needs
  attention" not "most relevant";
- the six-stage pipeline assumes that source-only retrieval, diff extraction,
  graph lookup, and binding overlap are independently testable; implementation
  must preserve these boundaries rather than merging stages for optimization.

## Non-Goals

- Do not implement the search pipeline here; implementation is issue #140.
- Do not define the hosted/team graph service API; that requires a separate
  hosted-graph ADR.
- Do not define dashboard rendering of readiness modes; that is a Ledger View
  concern.
- Do not recreate MCP CodeGenome, telemetry, or relevance-ranking authority.
- Do not define compliance verdict materialization from preflight results;
  preflight is read-only per ADR-0019.
- Do not define binding materialization; that is ADR-0017's scope.
