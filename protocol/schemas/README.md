# Protocol Schemas

Versioned JSON Schemas for the Bicameral bot wire contracts — the canonical
reference for any client integrating with the bot's HTTP API.

> **Generated, not hand-written.** Schemas are produced from the Rust `serde`
> types via [`schemars`](https://graham.cool/schemars/), so they cannot drift
> from the implementation. A CI test in `bicameral-gateway` (`schema_gen`)
> verifies that the committed schemas still match the current types. Edit the
> Rust types, then [regenerate](#regenerating) — never edit `.schema.json` by hand.

## v1 — ingest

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

## v2 — ToolRequest / ToolResponse ([ADR-0002](../../docs/adr/0002-agent-surfaces-and-bot-runtime-interface.md), issue #103)

| File | Description |
|------|-------------|
| `v2/tool-request.schema.json` | `ToolRequest` — canonical local tool API request |
| `v2/tool-response.schema.json` | `ToolResponse` — canonical local tool API response |

### Conformance fixtures (`v2/fixtures/`)

Fixtures ship in two flavors so positive and negative paths are both pinned:

- **Valid mappings** — `mcp-to-tool-request-{ingest,review,preflight}.json`: MCP tool calls mapped to canonical `ToolRequest` commands.
- **Invalid (must be rejected)** — `invalid-external-ingest-*.json`: an `ExternalIngestEnvelope` attempting a forbidden path (review command, authority injection, compliance resolution, role impersonation, injection canary, private key, sensitive data). These encode the authority boundary as test inputs the daemon must refuse.
- **Binding lineage** — `binding-lineage-*.json`: cross-snapshot revalidation and lineage cases.

See [`v2/fixtures/`](v2/fixtures/) for the full set.

### Compatibility notes — v2 vs v1

**MCP v0.2 direct payload compatibility is not preserved.** MCP clients must
migrate to tool calls that map into canonical `ToolRequest` commands. The v1
ingest schemas remain for backward-compatible ingest-only flows; all other MCP
actions (preflight, bind, review, history, search) use the v2 `ToolRequest`
contract.

## Regenerating

After changing the `IngestRequest` / `IngestResponse` structs:

```bash
WRITE_SCHEMAS=1 cargo test -p bicameral-gateway --test schema_gen
```

Then commit the updated `.schema.json` files.

## See also

- [`protocol/README.md`](../README.md) — the protocol contract and surface categories.
- [Root README](../../README.md) · [ADR-0002](../../docs/adr/0002-agent-surfaces-and-bot-runtime-interface.md)
