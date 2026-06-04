# Issue #92 Closure Assessment: Clean-Projection Ingest Contract

**Date:** 2026-06-04  
**Status:** mostly implemented; small conformance-test follow-up recommended  
**Issue:** https://github.com/BicameralAI/bicameral-bot/issues/92  
**Branch prepared by human-review agent:** `docs/92-ingest-contract-assessment`

## Summary

Issue #92 asked the bot gateway to accept clean ingest projections from external
integrations:

- `level` optional and inferred by the bot;
- evidence `span_start` / `span_end` optional and defaulted by the bot;
- empty-evidence rejection unchanged;
- versioned request/response schemas published under `protocol/schemas/`;
- clean-projection fixture published for downstream conformance.

Current `dev` already implements the core behavior and schema surface. The only
remaining polish is explicit conformance coverage around the clean-projection
fixture and expected normalized output.

## Acceptance Matrix

| #92 acceptance item | Current status | Evidence |
|---|---|---|
| `POST /api/v1/ingest` accepts no `level` and infers it | Implemented | `crates/bicameral-gateway/src/routes.rs` has `level: Option<DecisionLevel>` and `classify_decision_level(source_type)` |
| Explicit `level` still honored | Implemented | Existing ingest helpers/tests still send explicit `level` and expect successful ingest |
| Evidence items may omit `span_start` / `span_end` | Implemented | `IngestEvidenceItem` has optional spans |
| Omitted spans default to full excerpt | Implemented | route code uses `span_start.unwrap_or(0)` and `span_end.unwrap_or(excerpt.len())` |
| Empty evidence rejection unchanged | Implemented and tested | `ingest_rejects_empty_evidence` still expects `422` |
| Versioned ingest JSON Schema committed | Implemented | `protocol/schemas/v1/ingest-request.schema.json` and `ingest-response.schema.json` |
| Schema generated from Rust serde types | Implemented | `crates/bicameral-gateway/tests/schema_gen.rs` verifies committed schemas |
| Clean-projection fixture committed | Implemented | `protocol/schemas/v1/fixtures/clean-projection-ingest.json` |
| Expected normalized candidate/response fixture | Missing | #92 requested at least one expected normalized candidate; current fixture is request-only |
| Explicit test posts the clean-projection fixture | Missing | Existing tests cover ingest generally but not this fixture path |

## Recommended Factory Follow-Up

This is a small test/fixture follow-up, not a redesign.

### Files To Inspect

- `crates/bicameral-gateway/src/routes.rs`
- `crates/bicameral-gateway/tests/mcp_v02_integration.rs`
- `crates/bicameral-gateway/tests/schema_gen.rs`
- `protocol/schemas/README.md`
- `protocol/schemas/v1/fixtures/clean-projection-ingest.json`
- `protocol/schemas/v1/ingest-request.schema.json`
- `protocol/schemas/v1/ingest-response.schema.json`

### Required Changes

1. Add an integration test that reads
   `protocol/schemas/v1/fixtures/clean-projection-ingest.json`, posts it to
   `/api/v1/ingest`, and asserts:
   - status is `201 Created`;
   - exactly one candidate is created;
   - inferred `level` is `product` for `source_type = "slack"`;
   - exactly one evidence item is created;
   - evidence span defaults to `0..excerpt.len()`;
   - empty-evidence rejection behavior remains unchanged.
2. Add an expected normalized fixture under `protocol/schemas/v1/fixtures/`,
   for example:
   - `clean-projection-ingest.expected.json`
3. The expected fixture should avoid unstable IDs and timestamps. Prefer a
   stable shape such as:
   - expected inferred level;
   - expected source URI/type;
   - expected evidence span;
   - expected candidate title/body/source;
   - expected candidate state/review state.
4. Update `protocol/schemas/README.md` to list the expected fixture.

### Non-Goals

- Do not change ingest behavior unless the new test exposes a real mismatch.
- Do not add #109 ingest security guards here.
- Do not add #108 actor/auth authority here.
- Do not redesign `ToolRequest` or `ExternalIngestEnvelope`.
- Do not move integration connector code into this repo.

### Validation

Run:

```sh
cargo fmt --all -- --check
cargo test -p bicameral-gateway --locked
cargo test --workspace --locked
```

If `IngestRequest` or `IngestResponse` changes, regenerate schemas:

```sh
WRITE_SCHEMAS=1 cargo test -p bicameral-gateway --test schema_gen
```

But this follow-up should not need schema changes.

## Suggested Issue Comment

After this assessment is accepted, comment on #92:

````markdown
Current `dev` appears to have implemented the core #92 behavior:

- `level` is optional and inferred by the gateway.
- evidence spans are optional and default to full excerpt coverage.
- empty-evidence rejection is unchanged.
- v1 ingest request/response schemas are committed and schema drift is tested.
- a clean-projection request fixture exists.

Remaining polish before closing:

- add an explicit integration test that posts `protocol/schemas/v1/fixtures/clean-projection-ingest.json`;
- add an expected normalized fixture/shape for downstream conformance.

Factory follow-up plan is in `docs/plans/92-ingest-contract-closure-assessment.md`.
````

## Factory Issue Comment Draft

If handing this to Devin:

````markdown
Factory-ready follow-up for #92.

The core clean-projection behavior is already implemented on `dev`. Please add
the missing conformance polish:

- integration test posts `protocol/schemas/v1/fixtures/clean-projection-ingest.json`
- asserts inferred level is `product` for `source_type = "slack"`
- asserts omitted evidence spans default to `0..excerpt.len()`
- adds expected normalized fixture with stable fields only
- updates `protocol/schemas/README.md` to list the expected fixture

Non-goals:
- no #108 auth/actor work
- no #109 ingest guard work
- no behavior changes unless the fixture test exposes a real mismatch

Validation:

```sh
cargo fmt --all -- --check
cargo test -p bicameral-gateway --locked
cargo test --workspace --locked
```

Please open a draft PR and report validation results and residual risks back on this issue.
````
