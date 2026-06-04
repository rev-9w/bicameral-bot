# Protocol Schemas

Versioned JSON Schemas for the Bicameral bot wire contracts. These schemas are
the canonical reference for any client integrating with the bot's HTTP API.

Schemas are **generated from the Rust serde types** (via `schemars`) so they
cannot drift from the implementation. A CI test in `bicameral-gateway` verifies
that committed schemas match the current types.

## v1

| File | Description |
|------|-------------|
| `v1/ingest-request.schema.json` | `POST /api/v1/ingest` request body |
| `v1/ingest-response.schema.json` | `POST /api/v1/ingest` response body |
| `v1/fixtures/clean-projection-ingest.json` | Minimal valid request with no `level` or `span_start`/`span_end` (clean adapter projection) |

### Compatibility notes

- **`level`** is optional. When omitted the bot infers it from `source_type`
  using the MCP #340 heuristic: product sources (`transcript`, `notion`,
  `slack`, `document`) → `product` (L1); implementation sources
  (`implementation_choice`, `agent_session`) → `implementation` (L3);
  everything else → `architecture` (L2). Explicit values are always honored.
- **`span_start` / `span_end`** on evidence items are optional. When omitted
  they default to `0` and the excerpt character length respectively, covering
  the full excerpt.
- **`evidence`** must contain at least one item (the `EmptyEvidence` rejection
  gate is unchanged).

## v2 — ToolRequest / ToolResponse (ADR-0002, issue #103)

| File | Description |
|------|-------------|
| `v2/tool-request.schema.json` | `ToolRequest` — canonical local tool API request |
| `v2/tool-response.schema.json` | `ToolResponse` — canonical local tool API response |
| `v2/fixtures/mcp-to-tool-request-ingest.json` | Valid MCP `bicameral.ingest` → `ingest.submit_local` mapping |
| `v2/fixtures/mcp-to-tool-request-review.json` | Valid MCP `bicameral.review` → `review.accept_candidate` mapping |
| `v2/fixtures/mcp-to-tool-request-preflight.json` | Valid MCP `bicameral.preflight` → `preflight.run` mapping |
| `v2/fixtures/invalid-external-ingest-review-command.json` | Invalid: external ingest attempting review command |
| `v2/fixtures/invalid-external-ingest-authority-injection.json` | Invalid: external ingest attempting authority injection |
| `v2/fixtures/invalid-external-ingest-compliance-resolution.json` | Invalid: external ingest attempting compliance resolution |

### Compatibility notes — v2 vs v1

**MCP v0.2 direct payload compatibility is not preserved.** MCP clients must
migrate to tool calls that map into canonical `ToolRequest` commands. The v1
ingest schemas remain for backward-compatible ingest-only flows; all other MCP
actions (preflight, bind, review, history, search) must use the v2 `ToolRequest`
contract.

## Regenerating

After changing `IngestRequest` or `IngestResponse` structs:

```bash
WRITE_SCHEMAS=1 cargo test -p bicameral-gateway --test schema_gen
```

Then commit the updated `.schema.json` files.
