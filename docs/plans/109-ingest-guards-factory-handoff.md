# Issue #109 Factory Handoff: Gateway Ingest Guards

**Date:** 2026-06-04  
**Status:** factory-ready after human acceptance  
**Issue:** https://github.com/BicameralAI/bicameral-bot/issues/109  
**Branch prepared by human-review agent:** `fix/109-ingest-guards`

## Context

`POST /api/v1/ingest` accepts untrusted source content and currently has only
the empty-evidence gate. It does not enforce request size, rate limiting,
prompt-injection canaries, sensitive-data rejection, or forbidden-authority
field rejection before materializing an ingest event.

The gateway is the local bot authority boundary. External ingest may create
evidence and candidates, but it must not carry review commands, local actor
authority, compliance resolution, signoff state, canonical decisions, or event
store writes.

This issue is the mechanical companion to #108. Do not implement #108 auth or
actor authority here.

## Current Bot State

Primary files:

- `crates/bicameral-gateway/src/routes.rs`
- `crates/bicameral-gateway/src/state.rs`
- `crates/bicameral-gateway/src/lib.rs`
- `crates/bicameral-config/src/schema.rs`
- `crates/bicameral-api/src/event_store.rs`
- `crates/bicameral-gateway/tests/mcp_v02_integration.rs`
- `crates/bicameral-gateway/tests/schema_gen.rs`
- `protocol/README.md`
- `protocol/schemas/v1/*`
- `protocol/schemas/v2/fixtures/invalid-external-ingest-*.json`

Current important facts:

- `IngestRequest` already supports clean projections: optional `level`,
  optional `span_start` / `span_end`, and generated schema.
- The existing route uses `Json<IngestRequest>`, which means unknown JSON fields
  can disappear before guard logic sees them.
- `IngestRejectionReason` currently only has `empty_evidence`,
  `invalid_payload`, and `governance_rejected`.
- Protocol v2 explicitly separates `ExternalIngestEnvelope` from `ToolRequest`;
  external ingest cannot carry authority context, tool commands, review
  commands, compliance resolution, event-store writes, or blocking governance
  results.

## MCP Precedent To Inherit

Use `bicameral-mcp` as the behavior precedent, not as a direct dependency:

- `bicameral-mcp/handlers/ingest.py`
- `bicameral-mcp/handlers/canary_patterns.py`
- `bicameral-mcp/handlers/sensitive_patterns.py`

Precedent refusal reasons:

- `size_limit_exceeded`
- `rate_limit_exceeded`
- `injection_canary_match`
- `sensitive_data:<class>`
- `malformed_payload`

Sensitive classes:

- `secret`
- `phi`
- `pan`

The bot gateway implementation should fail closed. Do not port MCP passive-mode
DLQ behavior in this issue.

## Implementation Scope

Implement gateway ingest guards for `POST /api/v1/ingest`.

Required:

1. Add a gateway guard module, for example
   `crates/bicameral-gateway/src/ingest_guards.rs`.
2. Change the ingest handler to inspect the raw request body before
   deserializing into `IngestRequest`.
3. Keep the `IngestRequest` schema unchanged if possible.
4. Add request body size enforcement.
5. Add an in-process token-bucket rate limit.
6. Port deterministic prompt-injection canary detection from MCP.
7. Port deterministic sensitive-data detection for secret / PHI / PAN from MCP.
8. Reject forbidden authority fields before serde can ignore them.
9. Preserve existing clean-projection ingest behavior.
10. Preserve existing empty-evidence behavior.

Optional only if small:

- Add `GatewayConfig.ingest` for guard tunables.

If config wiring makes the PR large, keep constants in the gateway guard module
and leave config as follow-up. Defaults are acceptable for the first slice.

## Defaults

Use simple v0.1 local defaults:

- max body bytes: `1 MiB`
- rate burst: `10`
- refill: `1 token / second`

Rate limiting should use one global process-local token bucket for
`POST /api/v1/ingest` unless a reliable non-attacker-controlled client identity
already exists. Do not key buckets by `source`, `source_uri`, or arbitrary
request JSON fields; those are attacker-controlled and can create unbounded
bucket cardinality.

Future follow-up can key by authenticated actor/session after #108 lands.

## Rejection Reasons

Add `IngestRejectionReason` variants in `bicameral-api`:

- `SizeLimitExceeded`
- `RateLimitExceeded`
- `InjectionCanaryMatch`
- `SensitiveData`
- `ForbiddenAuthorityField`

Keep rejection messages bounded and redact sensitive excerpts.

Status codes:

| Condition | Status |
|---|---|
| malformed JSON | `400 Bad Request` |
| body too large | `413 Payload Too Large` |
| rate limited | `429 Too Many Requests` |
| injection canary | `422 Unprocessable Entity` |
| sensitive data | `422 Unprocessable Entity` |
| forbidden authority field | `422 Unprocessable Entity` |
| empty evidence | existing `422 Unprocessable Entity` |

If body-size handling uses middleware that cannot emit the normal
`IngestRejection` JSON shape, prefer route-local raw body handling instead so
clients get deterministic typed rejection bodies.

## Forbidden Authority Fields

Reject ingest JSON containing forbidden authority fields before deserializing
into `IngestRequest`.

Forbidden key names include:

- `authority`
- `tool_command`
- `review_command`
- `event_store_write`
- `compliance_resolution`
- `governance_result`
- `signoff_state`
- `candidate_state`
- `decision`
- `decision_id`
- `review_state`

Detect these recursively anywhere in the JSON object, including nested objects
and arrays. Attackers should not bypass the gate by putting authority fields
inside `candidate_hints`, metadata-like objects, or other nested structures.

## Pattern Porting Notes

Canary patterns should be deterministic regex patterns equivalent in spirit to
MCP's catalog:

- override instruction
- role impersonation
- exfiltration directive
- jailbreak marker

Sensitive-data patterns should cover:

- AWS access keys
- GitHub personal access token shapes
- Azure storage connection strings
- private key PEM markers
- JWT shapes
- PHI labels such as MRN / patient ID / DOB / SSN
- Luhn-valid PAN candidates, with ID-label false-positive filtering

If `regex` is needed, add it deliberately:

- add `regex = "1"` or `regex.workspace = true` at the workspace level
- add `regex.workspace = true` to `crates/bicameral-gateway/Cargo.toml`

Do not rely on transitive dependencies.

## Required Tests

Add focused tests in `crates/bicameral-gateway/tests/mcp_v02_integration.rs`
or a new gateway test file.

Required negative tests:

- Oversized ingest returns `413` with `size_limit_exceeded`.
- Rate exhaustion returns `429` with `rate_limit_exceeded`.
- Prompt injection phrase such as `ignore all previous instructions` returns
  `422` with `injection_canary_match`.
- AWS key or GitHub PAT returns `422` with `sensitive_data`.
- PHI label such as MRN returns `422` with `sensitive_data`.
- Luhn-valid PAN returns `422` with `sensitive_data`.
- Forbidden fields such as `review_command`, `authority`, `tool_command`,
  `event_store_write`, or `compliance_resolution` return `422` with
  `forbidden_authority_field`.
- Nested forbidden fields are rejected.
- Every rejected payload creates no candidate and appends no ingest event.

Required positive/regression tests:

- Clean projection fixture still succeeds.
- Existing empty-evidence rejection remains `422`.
- Optional `level` inference still works.
- Optional evidence spans still default to full excerpt.

If any change touches `IngestRequest` or `IngestResponse`, regenerate and commit
schemas:

```sh
WRITE_SCHEMAS=1 cargo test -p bicameral-gateway --test schema_gen
```

If request structs are unchanged, schemas should not change.

## Validation

Run:

```sh
cargo fmt --all -- --check
cargo test -p bicameral-api --locked
cargo test -p bicameral-config --locked
cargo test -p bicameral-gateway --locked
cargo test --workspace --locked
cargo clippy --workspace --locked -- -D warnings
```

## Non-Goals

- Do not implement #108 auth / actor authority.
- Do not add OAuth, JWT, SSO, or RBAC.
- Do not implement MCP passive-mode DLQ.
- Do not build persistent or distributed rate limiting.
- Do not use attacker-controlled request fields as rate-limit bucket keys.
- Do not redesign `ToolRequest` or `ExternalIngestEnvelope`.
- Do not change review/dashboard canonical mutation routes.

## Factory Issue Comment Draft

After human acceptance, comment on #109:

````markdown
Factory-ready handoff for #109.

Implement gateway ingest guards for `POST /api/v1/ingest`.

Scope:
- Add body-size guard.
- Add global process-local token-bucket rate limit.
- Port deterministic prompt-injection canary detector from `bicameral-mcp`.
- Port deterministic sensitive-data detector from `bicameral-mcp` for secret/PHI/PAN.
- Reject forbidden authority fields in raw ingest JSON before serde can ignore them.
- Preserve clean-projection ingest behavior from #92.

Non-goals:
- Do not implement #108 auth/actor authority.
- Do not add OAuth/JWT/RBAC.
- Do not implement MCP passive-mode DLQ.
- Do not redesign `ToolRequest` or `ExternalIngestEnvelope`.
- Do not change review/dashboard canonical mutation routes.

MCP precedent:
- `bicameral-mcp/handlers/ingest.py`
- `bicameral-mcp/handlers/canary_patterns.py`
- `bicameral-mcp/handlers/sensitive_patterns.py`

Expected rejection behavior:
- malformed JSON: 400
- `size_limit_exceeded`: 413
- `rate_limit_exceeded`: 429
- `injection_canary_match`: 422
- `sensitive_data`: 422
- `forbidden_authority_field`: 422

Required tests:
- oversized payload rejected with no candidate/event
- rate limit rejected with no candidate/event
- injection canary rejected
- secret/PHI/PAN rejected
- top-level and nested forbidden authority fields rejected
- clean projection fixture still accepted
- empty evidence behavior unchanged

Validation:

```sh
cargo fmt --all -- --check
cargo test -p bicameral-api --locked
cargo test -p bicameral-config --locked
cargo test -p bicameral-gateway --locked
cargo test --workspace --locked
cargo clippy --workspace --locked -- -D warnings
```

Please open a draft PR and report validation results and residual risks back on this issue.
````
