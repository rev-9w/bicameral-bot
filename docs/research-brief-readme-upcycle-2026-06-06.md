# Research Brief — README Upcycle to bicameral-integrations Gold Standard

**Date**: 2026-06-06
**Analyst**: The Qor-logic Analyst
**Target**: All README documents in `bicameral-bot`, benchmarked against the `bicameral-integrations` README family
**Scope**: Documentation structure, accuracy/drift, and gold-standard parity. No code behavior in scope.

---

## Executive Summary

The `bicameral-integrations` README family is a high-quality, evidence-backed documentation system: a tagline blockquote, grouped CI/security and project-signal badges, a four-row maturity/footprint/safety/assurance table, bolded **Design Principles**, an ASCII architecture diagram and repository layout, component tables, a safety contract, and curated Testing / CI / Documentation / Governance sections. The `bicameral-bot` READMEs are thoughtful but **drifted and pre-implementation in tone**: the root README still declares the repo "architecture-first" and lists shipped capabilities as "planned," and `runtime/README.md` documents a ZeroClaw *import plan* even though the runtime is fully extracted into `crates/bicameral-runtime` (154 passing tests). `protocol/README.md` and `protocol/schemas/README.md` are accurate and close to gold standard; the root and runtime READMEs need the most work. This brief inventories the gold-standard patterns, records four drift findings, and defines the upcycle plan executed under `/qor-document`.

## Findings

### Gold-standard pattern inventory (source: `bicameral-integrations`)

Verified by fetching the live files (`gh api repos/BicameralAI/bicameral-integrations/contents/...`):

- **Root README** (`README.md`, 188 lines):
  - H1 + **bold blockquote tagline** (one-sentence value prop, names the safety boundary "observe, never act").
  - Two badge groups, HTML-commented (`<!-- CI / security posture -->`, `<!-- project signals -->`): CI/Governance/CodeQL/Security/Scorecard, then connectors-count/runtime-deps/typed/lint/commits/python/license/PRs/security.
  - One-paragraph intro ending in a **bolded authority boundary** ("They never own canonical state.").
  - A 4-row status table: **Maturity · Footprint · Safety model · Assurance**, each cell citing an ADR or mechanism.
  - **Design Principles** — bold-led bullets, each linking the ADR that earns the claim.
  - **Key Features**, **High-level Architecture** (ASCII), **Repository Layout** (ASCII tree with `# comments`, ends `└── README.md   # You are here`).
  - Component sections with **status tables**; **Related Repositories**; an explicit **safety contract** ("may / may not" lists); **Testing**, **CI Gates**, **Documentation** (curated link index), **Project Governance** (Contributing/Security/Changelog).
- **Component README** (`runtime/README.md`): H1 with em-dash subtitle + ADR ref; short boundary-framing paragraph; a **symbol → role table** ("What's here"); a readiness-ladder note; illustrative, runnable code; fail-closed/token-safe caveats stated inline.
- **Directory-index README** (`connectors/README.md`): framing paragraph + a single **Index table** (status/modes/surface/verify) with a legend.
- **Leaf/contract READMEs** (`adapter/README.md`, `mods/README.md`): tight, one concept each, link out to the governing doc.

Style signature throughout: **claims are earned and cited** ("26 connectors harness-proven"; every principle links its ADR), prose is terse, and the authority boundary is repeated at every level.

### Drift findings (target: `bicameral-bot`, branch `origin/dev` = canonical)

#### F1 — Root `README.md`: pre-implementation tone vs shipped reality (HIGH)
- The README states `## Status … This repo is currently architecture-first` and frames capabilities under "Planned public/local capabilities" / "should ship" / "Target … flow."
- Reality on `origin/dev`: working `crates/` (`bicameral-api`, `-audit`, `-config`, `-gateway`, `-mods`, `-runtime`), a root `bicameral` binary (`src/`), `dashboard/`, `tests/`, `scripts/`, ToolRequest daemon dispatch (PR #173), local Rust grounding (ADR-0012), event-store adapters (git/drive/memory), and a passing Rust CI gate.
- **Impact**: undersells the project and misleads contributors about maturity.

#### F2 — Root `README.md`: Repository Layout omits most of the repo (HIGH)
- The layout block lists only `protocol/`, `docs/adr/`, `CONTEXT.md`, `README.md`.
- Actual top-level tree (`git ls-tree origin/dev`): `crates/`, `dashboard/`, `src/`, `tests/`, `scripts/`, `runtime/`, `protocol/`, `docs/`, `.bicameral/`, `Cargo.toml`, `Cargo.lock`, `AGENTS.md`, `CONTEXT.md`, `LICENSE-APACHE`, `LICENSE-MIT`, `NOTICE`.
- **Impact**: the single most useful orientation aid is inaccurate.

#### F3 — `runtime/README.md`: documents an import plan, not the runtime (HIGH)
- Current content: "This branch imports ZeroClaw as a pinned upstream submodule at `third_party/zeroclaw` … Start by reading these upstream areas …" — i.e. extraction *instructions*.
- Reality: the runtime is extracted and operational as `crates/bicameral-runtime` (daemon, governance, event-store adapters, preflight, grounding, replay; 154 passing tests). The top-level `runtime/` directory is not the crate.
- **Impact**: actively misleading; reads as if the runtime does not yet exist.

#### F4 — Missing gold-standard scaffolding across all four READMEs (MEDIUM)
- No badges, no maturity/footprint/safety/assurance table, no bolded **Design Principles**, no **Testing** / **CI Gates** / **Documentation** index / **Project Governance** sections. Root "Philosophy" is the right material but verbose and unlinked to ADRs.
- Minor: root protocol-families list omits `ToolRequest`/`ToolResponse`/`AuthorityContext` (present in `protocol/README.md`); `protocol/README.md` lists `ToolRequest` and `ExternalIngestEnvelope` twice in its object-families list.

### Accuracy notes (what is already good)
- `protocol/README.md`: current and strong — ToolRequest v2 contract, command registry table, external-ingest separation, substrate-neutral contract. Needs only de-duplication + light gold-standard polish.
- `protocol/schemas/README.md`: current and strong — v1/v2 tables, compatibility notes, regeneration command. (Note: the `schema_gen` test is presently failing on `dev` due to a schemars drift — a separate code issue, not a docs issue.)

### Asset inventory for accurate upcycled content
- **CI workflows on `dev`**: `rust.yml`, `release.yml`, `factory-attestation.yml` (only these three — badges must not claim CodeQL/Scorecard/SBOM, which the bot does not yet run). The genesis branch adds `secret-scan.yml` (not yet on dev).
- **Licensing**: dual **Apache-2.0 OR MIT** (`LICENSE-APACHE`, `LICENSE-MIT`, `NOTICE`).
- **Absent files** (must NOT be linked/badged): `CONTRIBUTING.md`, `SECURITY.md`, `CHANGELOG.md`, `CODE_OF_CONDUCT.md`.
- **Crates**: 6 (above) + root binary crate `bicameral`.

## Blueprint Alignment

| Blueprint / gold-standard claim | Actual finding in `bicameral-bot` | Status |
|---|---|---|
| Root README opens with tagline + badges + status table | Centered HTML title + tagline; no badges, no status table | DRIFT (F4) |
| Repository Layout reflects the real tree | Lists 4 of ~16 top-level entries | DRIFT (F2) |
| Capabilities described as shipped where shipped | Framed as "planned"/"architecture-first" | DRIFT (F1) |
| Component README documents the component | `runtime/README.md` documents a ZeroClaw import plan | DRIFT (F3) |
| Each principle cites its ADR | "Philosophy" prose, largely unlinked | DRIFT (F4) |
| Protocol contract documented and current | `protocol/README.md` accurate (minor dupes) | MATCH |
| Schemas documented, generation reproducible | `protocol/schemas/README.md` accurate | MATCH |
| Only existing files are linked/badged | n/a (no badges yet) | MATCH (preserve in upcycle) |

## Recommendations

1. **[P0]** Rewrite root `README.md` to gold-standard structure and **shipped-reality tone**: tagline blockquote, two real badge groups (rust/release/factory-attestation/license/Rust-version), maturity/footprint/safety/assurance table, bolded **Design Principles** (port "Philosophy", link ADRs), accurate ASCII **Repository Layout**, **Testing**/**CI Gates**/**Documentation**/**Project Governance** sections. Keep the strong "Why/Shape/Architecture/FAQ" material; trim aspirational phrasing. (F1, F2, F4)
2. **[P0]** Replace `runtime/README.md` with documentation of the **actual** runtime crate (`crates/bicameral-runtime`): a symbol/role table, the daemon/gateway split, event-store adapters, and a clear note on the legacy top-level `runtime/` scaffold + ZeroClaw provenance (ADR-0009). (F3)
3. **[P1]** Polish `protocol/README.md` (de-duplicate the object-families list; add a short boundary-framing header) and `protocol/schemas/README.md` (light gold-standard headers); both are otherwise accurate. (F4)
4. **[P2 / follow-up]** Consider per-crate or a `crates/README.md` index to reach full component-README parity with the gold standard; out of scope for this pass to limit blast radius.
5. **[P2 / follow-up]** The gold standard links `CONTRIBUTING.md`/`SECURITY.md`/`CHANGELOG.md`; the bot lacks them. Recommend adding them later, but do **not** link non-existent files in this pass.

## Updated Knowledge

Recorded as a Shadow Genome lesson: **documentation drift across a repo split** — when authority/runtime is extracted from a scaffold (ZeroClaw → `crates/bicameral-runtime`) and a repo matures past "architecture-first," its READMEs silently become aspirational/stale. The gold-standard discipline that prevents this is *earned, ADR-cited claims* and a *repository-layout block that mirrors the real tree*. Upcycles must target the canonical branch (`dev`), since the genesis branch's READMEs are themselves stale (root +31 / protocol +72 / schemas +61 lines behind `dev`).

---

_Research complete. Findings are advisory — implementation (the README rewrites) proceeds under `/qor-document` on a branch off `dev`. The governance chain (this brief, META_LEDGER, SHADOW_GENOME) lives on the genesis branch._
