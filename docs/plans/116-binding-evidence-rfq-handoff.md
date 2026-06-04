# Issue #116 Factory Handoff: Bot-Owned Binding Evidence

**Date:** 2026-06-04  
**Status:** HITL-blocked; factory-ready after payload confirmation  
**Issue:** https://github.com/BicameralAI/bicameral-bot/issues/116  
**Branch prepared by human-review agent:** `docs/116-binding-evidence-rfq`

## Summary

Issue #116 should not start as a product-code implementation until the human
owner confirms the binding evidence payload returned to MCP and whether
validation tokens are the first-pass handoff shape.

The safe deliverable is this factory handoff: it defines the current authority
boundary, proposes a minimal first-pass contract, identifies the precise human
decision points, and slices the implementation so Devin can proceed after the
blocker is resolved.

## Current Bot State

Primary files:

- `crates/bicameral-api/src/tool_request.rs`
- `crates/bicameral-api/src/evidence.rs`
- `crates/bicameral-runtime/src/bind_to_code.rs`
- `crates/bicameral-runtime/src/grounding.rs`
- `crates/bicameral-runtime/src/symbol_resolver.rs`
- `crates/bicameral-gateway/src/routes.rs`
- `crates/bicameral-runtime/src/replay.rs`
- `docs/adr/0002-agent-surfaces-and-bot-runtime-interface.md`
- `docs/adr/0010-snapshot-scoped-local-code-graph-contract.md`
- `docs/adr/0012-rust-symbolresolver-boundary-and-followups.md`
- `docs/plans/mcp-refactor-reassignment.md`

Current important facts:

- `ToolRequest` already declares `binding.create` and `binding.inspect`
  variants.
- `BindingCreateParams` currently accepts `decision_or_candidate_id`,
  `bindings`, optional `commit_sha`, and optional `ref_name`.
- `BindingInspectParams` currently accepts `decision_or_candidate_id` and
  optional `commit_sha`.
- `BindingSpec` currently carries `file`, optional `range`, and optional
  `symbol`.
- `BindingEvidence` carries `candidate_id`, `binding_type`, `target`,
  `confidence`, metadata, and optional `graph_snapshot_id`.
- `BindToCodeResult` already enforces verified-only file/range materialization
  and returns typed rejection or snapshot mismatch.
- `SnapshotResolver` already resolves `HEAD`, arbitrary local refs, and
  merge-base snapshots into `GraphSnapshot` / `SnapshotResolution`.
- `RustSymbolResolver` exists and returns ADR-0010 evidence states.
- The gateway `/api/v1/bind` route only materializes pre-validated verified
  evidence; it is not the canonical `ToolRequest` daemon dispatch path.
- There is no complete daemon dispatcher for `binding.create` or
  `binding.inspect` yet.

## Authority Boundary

Bot owns verified binding evidence.

MCP must not own:

- `bind` materialization authority;
- `validate_symbols` / `get_neighbors` authority;
- CodeGenome compatibility authority;
- direct event-store writes;
- hidden `link_commit` compliance or binding behavior.

MCP may submit local binding hints through `ToolRequest` and receive typed bot
responses. Only bot-owned graph/symbol evidence with
`GraphEvidenceState::Verified` may materialize `BindingEvidence`.

## Human Decisions Required

These decisions must be confirmed before implementation starts:

1. **MCP-facing binding payload:** confirm the exact JSON result shape returned
   by `binding.create` and `binding.inspect`.
2. **Validation token handoff:** confirm whether first-pass `binding.create`
   accepts validation tokens, direct binding hints with revalidation, or both.
3. **Materialization timing:** confirm whether `binding.create` materializes
   verified evidence immediately or returns verified evidence for a later
   governed review/materialization command.
4. **Existing evidence inspection:** confirm whether `binding.inspect` should
   be purely read-only replay state plus currentness warnings, or whether it
   may trigger local revalidation as derived view state.
5. **Symbol target minimum:** confirm whether first-pass symbol binding must use
   `RustSymbolResolver` only, with non-Rust targets returning `unsupported`.

Recommended first-pass choices:

- `binding.create` accepts direct binding hints and optional validation tokens.
- Direct hints are revalidated before materialization.
- Validation tokens are accepted only if integrity-protected, unexpired,
  snapshot-matched, and `evidence_state = verified`.
- If token signing/revocation is not ready, implement the direct-hint
  revalidation path first and return a typed `validation_token_unsupported`
  readiness warning rather than a fake token.
- `binding.inspect` is read-only for durable state; currentness checks are
  derived view state and must not rewrite existing `BindingEvidence`.
- First-pass exact symbol support is Rust only; unsupported languages return
  `GraphEvidenceState::Unsupported`.

## Proposed First-Pass Contract

This section is a proposal for human approval, not an already accepted protocol.

### `binding.create` Request

Keep the existing command name:

```json
{
  "name": "binding.create",
  "params": {
    "decision_or_candidate_id": "DEC-1",
    "bindings": [
      {
        "file": "crates/bicameral-runtime/src/bind_to_code.rs",
        "range": "53-112",
        "symbol": "bind_to_code"
      }
    ],
    "commit_sha": "optional requested durable snapshot",
    "ref_name": "optional provenance ref",
    "graph_snapshot_id": "optional expected snapshot",
    "validation_token": "optional future handoff token"
  }
}
```

Required schema extensions:

- add optional `graph_snapshot_id` to `BindingCreateParams`;
- add optional `validation_token` to `BindingCreateParams`, only if token
  support is approved;
- keep `ref_name` as provenance and resolution input, not durable identity.

### `binding.create` Success Response

```json
{
  "status": "bound",
  "decision_or_candidate_id": "DEC-1",
  "binding": {
    "id": "...",
    "binding_type": "code_region",
    "target": "crates/bicameral-runtime/src/bind_to_code.rs:53-112",
    "graph_snapshot_id": "gs-...",
    "metadata": {
      "validated_sha": "...",
      "validated_ref": "HEAD",
      "evidence_state": "verified",
      "content_hash": "...",
      "symbol": "bind_to_code",
      "resolver": "rust_symbol_resolver",
      "resolver_version": "..."
    }
  },
  "graph_snapshot": {
    "graph_snapshot_id": "gs-...",
    "repo_id": "BicameralAI/bicameral-bot",
    "commit_sha": "...",
    "index_version": "...",
    "ref_name": "HEAD",
    "merge_base_sha": null,
    "index_source": "local_daemon"
  },
  "validated_sha": "...",
  "warnings": []
}
```

Minimum requirements:

- only `verified` evidence can return `status = bound`;
- include `graph_snapshot` and `validated_sha`;
- include typed warnings even when empty;
- include enough metadata to replay and audit without storing the full graph
  index.

### `binding.create` Non-Bound Responses

Use explicit typed statuses:

- `snapshot_mismatch`
- `not_found`
- `unknown_not_indexed`
- `unknown_stale`
- `ambiguous`
- `unsupported`
- `approximate_candidate`
- `validation_token_invalid`
- `validation_token_expired`
- `validation_token_unsupported`

Non-bound responses must include:

- `evidence_state`, when this is a graph evidence result;
- `requested_snapshot`, if supplied;
- `resolved_snapshot`, if resolution succeeded;
- a bounded `detail`;
- `warnings`;
- no materialized `BindingEvidence`.

### `binding.inspect` Request

```json
{
  "name": "binding.inspect",
  "params": {
    "decision_or_candidate_id": "DEC-1",
    "commit_sha": "optional currentness snapshot",
    "ref_name": "optional currentness ref",
    "graph_snapshot_id": "optional expected currentness snapshot"
  }
}
```

Required schema extensions:

- add optional `ref_name` to `BindingInspectParams`;
- add optional `graph_snapshot_id` to `BindingInspectParams`.

### `binding.inspect` Response

```json
{
  "decision_or_candidate_id": "DEC-1",
  "bindings": [
    {
      "binding": { "id": "...", "target": "...", "graph_snapshot_id": "gs-original" },
      "accepted_snapshot": {
        "graph_snapshot_id": "gs-original",
        "validated_sha": "..."
      },
      "currentness": {
        "state": "verified",
        "graph_snapshot_id": "gs-current",
        "validated_sha": "...",
        "detail": "derived view state; original binding remains immutable"
      },
      "warnings": []
    }
  ],
  "readiness": {
    "state": "ready",
    "snapshot_resolution": { "status": "resolved" }
  }
}
```

Inspection must preserve ADR-0010's graph-fact vs governance-fact boundary.
Currentness is derived view state unless a later governed event accepts it.

## Snapshot Handling Rules

Implement against locally resolvable snapshots only:

- `HEAD` through `SnapshotResolver::resolve_head()`;
- authoritative base through `SnapshotResolver::resolve_ref(base_ref)` when
  the ref is locally present;
- feature branch `HEAD` through `SnapshotResolver::resolve_ref(feature_ref)`
  when the ref is locally present;
- merge-base through `SnapshotResolver::resolve_merge_base(head_ref, base_ref)`
  when both refs are locally present.

Rules:

- durable identity anchors to `graph_snapshot_id` and `validated_sha`;
- `ref_name` is provenance because refs move;
- unresolved refs return `SnapshotResolution` failures, not `not_found`;
- snapshot mismatch returns a typed mismatch and does not materialize;
- stale or dirty evidence returns `unknown_stale` and does not materialize;
- missing files or symbols in an inspected snapshot return `not_found`;
- approximate search output remains `approximate_candidate` until exact
  validation succeeds.

## Implementation Slices

### Slice 1: API Contract Types

Files:

- `crates/bicameral-api/src/tool_request.rs`
- `crates/bicameral-api/src/evidence.rs`

Work:

1. Add snapshot/token fields to `BindingCreateParams` and snapshot fields to
   `BindingInspectParams` after human confirmation.
2. Add typed response structs instead of returning ad hoc JSON payloads.
3. Add warnings/readiness enums if existing evidence-state enums are
   insufficient.
4. Add serde round-trip tests for all accepted and rejected response variants.

### Slice 2: Runtime Binding Service

Files:

- `crates/bicameral-runtime/src/bind_to_code.rs`
- `crates/bicameral-runtime/src/grounding.rs`
- `crates/bicameral-runtime/src/symbol_resolver.rs`
- new `crates/bicameral-runtime/src/binding_service.rs` if useful

Work:

1. Resolve requested snapshot from `graph_snapshot_id`, `commit_sha`, or
   `ref_name`.
2. Revalidate direct file/range hints through `FileInspector`.
3. Revalidate Rust symbol hints through `RustSymbolResolver`.
4. Materialize only verified `BindingEvidence`.
5. Return typed non-bound responses for stale, unsupported, ambiguous, not
   indexed, not found, approximate, and snapshot mismatch states.

### Slice 3: ToolRequest Dispatch Integration

Dependency:

- #114 daemon dispatch boundary.

Work:

1. Route `ToolCommand::BindingCreate` and `ToolCommand::BindingInspect` through
   daemon validation/policy once #114 confirms the dispatch boundary.
2. Ensure read-only inspect does not emit events.
3. Ensure create emits a governed event only after verified evidence and policy
   acceptance.
4. Keep MCP as a thin client that maps tool calls to canonical `ToolRequest`.

### Slice 4: Materialized State And Inspection

Files:

- `crates/bicameral-runtime/src/replay.rs`
- `crates/bicameral-gateway/src/state.rs`
- `crates/bicameral-gateway/src/routes.rs`

Work:

1. Inspect existing `BindingEvidence` from replayed/materialized state.
2. Include accepted snapshot identity and validated SHA.
3. Add derived currentness warnings without mutating existing evidence.
4. Preserve gateway verified-only materialization.

## Required Tests

API tests:

- `binding.create` request/response serde for verified binding.
- `binding.create` snapshot mismatch response.
- `binding.create` validation-token rejected/unsupported response, depending
  on the human decision.
- `binding.inspect` response with existing binding evidence and readiness.

Runtime tests:

- verified file binding materializes.
- verified range binding materializes.
- verified Rust symbol binding materializes.
- snapshot mismatch rejects.
- stale graph / dirty file rejects as `unknown_stale`.
- unsupported symbol target rejects as `unsupported`.
- ambiguous target remains visible and does not materialize.
- approximate target remains visible and does not materialize.
- existing binding inspection returns accepted snapshot metadata.

Branch/snapshot fixtures:

- validate then bind on `HEAD`;
- validate then bind on locally available authoritative base;
- validate then bind on locally available feature branch `HEAD`;
- validate then bind on locally resolvable merge-base;
- missing base/feature ref returns snapshot-resolution failure, not `not_found`.

## Validation

After implementation, run:

```sh
cargo fmt --all -- --check
cargo test -p bicameral-api --locked
cargo test -p bicameral-runtime --locked
cargo test -p bicameral-gateway --locked
cargo test --workspace --locked
cargo clippy --workspace --locked -- -D warnings
```

For this handoff-only PR, validation is limited to:

```sh
python3 scripts/validate_factory_signal_context.py
```

## Non-Goals

- Do not implement #114 daemon dispatch here before its human confirmation.
- Do not implement #117 grounded preflight surfacing here.
- Do not preserve MCP `validate_symbols`, `get_neighbors`, `link_commit`, or
  CodeGenome authority.
- Do not add a full graph-per-branch storage model.
- Do not treat branch names as durable identity.
- Do not mutate existing `BindingEvidence` during inspection/currentness checks.
- Do not materialize approximate, stale, ambiguous, unsupported, or not-indexed
  evidence.

## Suggested Human Confirmation Comment

Use this before changing labels:

````markdown
Human confirmation for #116:

Accepted first-pass binding payload decisions:

- `binding.create` will accept direct binding hints and revalidate them before materialization.
- Validation-token input is [accepted now / deferred]; if deferred, responses use `validation_token_unsupported`.
- `binding.create` materializes only verified evidence after bot policy accepts the command.
- `binding.inspect` is read-only over durable `BindingEvidence`; any currentness check is derived view state.
- First-pass symbol binding is Rust-only through bot `RustSymbolResolver`; non-Rust exact symbol targets return `unsupported`.
- Durable identity is `graph_snapshot_id` + `validated_sha`; `ref_name` is provenance only.

Factory handoff is in `docs/plans/116-binding-evidence-rfq-handoff.md`.
Please move this issue from `agent-needs-human` to `agent-ready` only after the bracketed token decision is resolved and #114's dispatch boundary is accepted.
````

## Factory Issue Comment Draft

After human acceptance, comment on #116:

````markdown
Factory-ready handoff for #116.

Implement bot-owned `binding.create` and `binding.inspect` with snapshot-handshake enforcement.

Scope:
- Extend canonical `ToolRequest` binding params only as confirmed by the human payload decision.
- Route through bot daemon dispatch after #114's boundary is accepted.
- Resolve local snapshots for `HEAD`, authoritative base, feature branch `HEAD`, and merge-base when locally available.
- Revalidate direct file/range hints with `FileInspector`.
- Revalidate Rust symbol hints with `RustSymbolResolver`.
- Materialize `BindingEvidence` only for `verified` graph evidence.
- Return typed non-bound responses for snapshot mismatch, stale, unsupported, ambiguous, not indexed, not found, approximate, and validation-token states.
- Keep `binding.inspect` read-only over durable evidence; currentness is derived view state unless later accepted by governance.

Non-goals:
- no #117 grounded preflight surfacing
- no MCP-owned `validate_symbols` / `get_neighbors`
- no CodeGenome compatibility layer
- no full graph-per-branch storage model
- no branch names as durable identity
- no materialization from approximate, stale, ambiguous, unsupported, or not-indexed evidence

Required tests:
- verified file/range binding
- verified Rust symbol binding
- snapshot mismatch
- stale graph
- unsupported target
- ambiguous target
- existing binding inspection
- ADR-0010 fixtures for `HEAD`, authoritative base, feature branch `HEAD`, and merge-base snapshots

Validation:

```sh
cargo fmt --all -- --check
cargo test -p bicameral-api --locked
cargo test -p bicameral-runtime --locked
cargo test -p bicameral-gateway --locked
cargo test --workspace --locked
cargo clippy --workspace --locked -- -D warnings
```

Please open a draft PR and report validation results and residual risks back on this issue.
````
