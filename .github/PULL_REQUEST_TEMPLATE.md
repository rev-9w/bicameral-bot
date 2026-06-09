## Summary

-

## Authority boundary check

- [ ] Edges propose; the daemon decides what becomes canonical (ADR-0007). No surface writes canonical state directly.
- [ ] Local actions enter as `ToolRequest` with an enforced `AuthorityContext`; external/source evidence enters only through the `ExternalIngestEnvelope` gate.
- [ ] Source evidence, refs, timestamps, and prompt/manifest versions are preserved where relevant.

## Governance

- [ ] No local-process or sibling-tool artifacts are committed (the governance-boundary check passes). See `docs/governance/BOUNDARY.md`.
- [ ] For product PRs: a valid factory attestation is included under `.bicameral/factory-attestations/` (see `AGENTS.md`), or this is a docs/governance-only PR.

## Tests

- [ ] `cargo test --workspace --locked`
- [ ] `cargo fmt --all -- --check` and `cargo clippy --workspace --locked -- -D warnings`
- [ ] `python scripts/secret_scan.py`
