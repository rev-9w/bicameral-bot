# ADR-0021: GraphStore Snapshot and Slice Lifecycle

**Date:** 2026-06-05
**Status:** proposed
**Level:** L1
**Issue:** https://github.com/BicameralAI/bicameral-bot/issues/136
**Related:** ADR-0010, ADR-0017, ADR-0019, ADR-0011, ADR-0012

## Problem

The bot owns local graph indexing (ADR-0010), binding materialization
(ADR-0017), and grounded preflight (ADR-0019). Each of these subsystems
needs to locate, create, cache, evict, and invalidate graph data for
one or more locally resolvable snapshots.

No contract yet defines:

- how graph data is keyed in memory and on disk;
- the difference between a complete graph image (`GraphSnapshot`) and a
  scoped subset produced for a diff or a preflight query (`GraphSlice`);
- when cached graph data should be considered stale;
- which metadata must survive eviction so that durable `BindingEvidence`
  remains inspectable;
- or how branch names relate to graph identity (they should not).

Without this contract, the daemon risks:

- overclaiming completeness for a partial or diff-scoped graph;
- leaking stale index data across snapshots;
- evicting metadata needed to audit existing accepted bindings;
- using branch names as durable cache keys, breaking when branches move.

## Decision

### GraphStore

`GraphStore` is the daemon-owned cache and index subsystem that manages
graph data across snapshots. It is not a canonical event-store artifact.
Graph indexes live in implementation-specific storage (on-disk cache
directory, SQLite, content-addressed store, or in-memory maps) and may
be rebuilt or evicted without governance consequences.

`GraphStore` provides two abstractions: `GraphSnapshot` and `GraphSlice`.

### Cache Key Structure

Every `GraphStore` entry is keyed by the tuple:

```
(repo_id, workspace_id, validated_sha, index_version)
```

| Field | Meaning |
|---|---|
| `repo_id` | Repository identity (e.g. origin URL or local path hash). Distinguishes entries when the daemon serves multiple repositories. |
| `workspace_id` | Worktree or workspace identity within a repo. Allows the daemon to serve multiple worktrees for the same repository simultaneously without cross-contamination. For the primary worktree, this may be a sentinel value such as `"primary"`. |
| `validated_sha` | The git commit SHA against which the graph data was produced. This is the durable snapshot anchor. |
| `index_version` | A composite version identifier encoding the indexer version (tree-sitter grammar version, parser version) and the resolver version (`RustSymbolResolver` version or equivalent). When either changes, existing entries are stale. |

`ref_name` (branch name) is **provenance only** and never part of the
cache key. Branch names move; `validated_sha` does not. Two branches
pointing at the same commit and processed with the same index version
share one cache entry. A branch advancing to a new commit requires a
new cache entry keyed by the new `validated_sha`.

### GraphSnapshot vs GraphSlice

**GraphSnapshot** (defined in ADR-0010) represents the complete graph
image for a `validated_sha` — every parseable file indexed, every
resolvable symbol resolved, for the given `index_version`.

A `GraphSnapshot` has exactly one of the following completeness states:

| State | Meaning |
|---|---|
| `full` | Every parseable file in the repository at `validated_sha` has been indexed and resolved for this `index_version`. The graph may answer any symbol/file query for the snapshot. |
| `partial` | Some parseable files have been indexed but others have not. The graph can answer queries against indexed neighborhoods but must return `unknown_not_indexed` for unvisited files. |
| `indexing` | Indexing is in progress. The snapshot is not yet queryable. Surfaces should display `GraphReadiness::Indexing`. |

A full snapshot is the target state for binding materialization and
compliance reads. Partial snapshots are acceptable for incremental or
lazy indexing workflows, provided they report `unknown_not_indexed`
honestly for uncovered neighborhoods.

**GraphSlice** is a scoped subset of graph data produced for a specific
query or diff context. It does not attempt repository-wide coverage.

A `GraphSlice` carries:

| Field | Meaning |
|---|---|
| `slice_id` | Unique identifier for the slice. |
| `parent_snapshot_id` | The `graph_snapshot_id` of the underlying `GraphSnapshot` this slice was extracted from. |
| `scope` | The scope type: `diff`, `file_set`, `symbol_set`, or `query`. |
| `scope_description` | Human-readable or structured description of the scope (e.g. list of changed files, list of queried symbols). |
| `completeness` | Always `diff_scoped`, `file_scoped`, or `query_scoped` — never `full`. |

A `GraphSlice` is useful for:

- preflight over a diff (only files touched by the diff are needed);
- targeted binding inspection (only the bound files/symbols need
  revalidation);
- partial re-index after a small commit (only changed files are
  re-parsed).

A `GraphSlice` inherits the `validated_sha` and `index_version` of its
parent `GraphSnapshot`. It cannot exist without a parent. If the parent
snapshot is evicted, orphaned slices must also be evicted.

### Hot-Memory and Durable Local-Cache Lifecycle

Graph data lives in two tiers:

**Hot memory** — in-process data structures (hash maps, trees, parsed
ASTs, resolved symbol tables) kept by the daemon while it is running.

- Hot entries are created on first access or explicit index request.
- Each hot entry tracks `last_used_at` (updated on every read or
  validation operation).
- The daemon enforces a configurable `max_hot_entries` limit. When the
  limit is exceeded, entries are evicted by least-recently-used
  (`last_used_at`) order.
- Protected entries (see §Metadata Retention) are exempt from LRU
  eviction and can only be evicted explicitly or when the daemon shuts
  down.
- On daemon shutdown, dirty hot entries are flushed to the durable
  local cache if they are not already persisted.

**Durable local cache** — on-disk storage (cache directory, SQLite
database, or content-addressed store) that survives daemon restarts.

- Durable entries are written when a snapshot or slice is fully indexed
  or when a hot entry is flushed.
- Each durable entry records `last_used_at` and `created_at`.
- The daemon enforces a configurable `max_cache_size_bytes` limit. When
  exceeded, entries are evicted by least-recently-used order.
- Protected entries are exempt from automatic eviction (see §Metadata
  Retention).
- On daemon startup, the cache is scanned for stale entries (see
  §Stale Invalidation). Stale entries are marked but not immediately
  deleted — they may be rebuilt lazily on next access.

### Stale Invalidation

A cached graph entry becomes stale when any of the following conditions
hold:

| Trigger | Detection | Action |
|---|---|---|
| **Ref movement** | The ref that was used as provenance to create the entry now points to a different `validated_sha`. | Mark entry stale. A new entry keyed by the new `validated_sha` is needed. The old entry is not deleted (it may still be needed for `BindingEvidence` inspection). |
| **Dirty worktree** | The working tree has uncommitted changes that modify indexed files. | The daemon must not serve a clean-snapshot entry as current for the dirty worktree state. It may produce a separate ephemeral `GraphSlice` scoped to the dirty files, or report `unknown_stale` for affected neighborhoods. |
| **Indexer version change** | The tree-sitter grammar version, parser version, or index schema changed. The new `index_version` no longer matches the cached entry's `index_version`. | Mark entry stale. A full re-index at the same `validated_sha` with the new `index_version` produces a new entry. |
| **Resolver version change** | The `RustSymbolResolver` version (or equivalent for other languages) changed. The new resolver version is encoded in `index_version`. | Same as indexer version change: mark stale, re-index needed. |
| **File-hash mismatch** | The content hash of a file at `validated_sha` does not match the content hash recorded in the cached index for that file. This may happen if the index was built from a dirty tree or from a different checkout state. | Mark the affected file neighborhoods as `unknown_stale`. A targeted re-index of those files at the correct `validated_sha` restores `verified` state. |

Stale entries are not immediately deleted. They remain available for:

- read-only `BindingEvidence` inspection (the durable binding still
  references the snapshot);
- lineage comparison (old snapshot vs new snapshot for the same target);
- recovery/rebuild starting from the cached tree-sitter output.

### Metadata Retention for BindingEvidence Inspection

When a `GraphSnapshot` has been used as the anchor for accepted durable
`BindingEvidence` (i.e. `BindingEvidence.graph_snapshot_id` references
this snapshot), the following metadata **must not be evicted** from the
durable local cache:

| Retained metadata | Purpose |
|---|---|
| `graph_snapshot_id` | Identify the snapshot that the binding references. |
| `repo_id` | Repository identity. |
| `validated_sha` | The commit SHA anchoring the evidence. |
| `index_version` | The indexer/resolver version used when the evidence was produced. |
| `ref_name` (if known) | Provenance only; useful for display. |
| Per-file content hashes for bound files | Allow inspection to determine whether a bound file has changed since the binding was created, without a full re-index. |
| Per-symbol structural hashes for bound symbols | Allow inspection to determine whether a bound symbol's structure has changed. |
| Resolver/parser version metadata | Allow inspection to detect whether the resolver that produced the binding is still current. |

This retained metadata set is called the **BindingAnchor** — the
minimum metadata envelope needed to inspect and explain a durable
`BindingEvidence` record after the full graph index has been evicted.

The full graph index (parsed ASTs, complete symbol tables, occurrence
lists) **may** be evicted even for snapshots with durable bindings. The
`BindingAnchor` alone is sufficient to:

- display the binding's provenance (commit, ref, version);
- detect staleness (content hash mismatch, resolver version mismatch);
- decide whether a re-index is needed before revalidation;
- surface `needs_grounding_review` when the anchor reveals drift.

If a caller requests full graph operations (e.g. revalidation, neighbor
lookup) against an evicted snapshot, the daemon may rebuild the full
index from git at that `validated_sha`, or return `unknown_not_indexed`
if rebuild is not feasible.

### Branch Names Are Provenance Only

Branch names (`ref_name`) are:

- stored as optional provenance on `GraphSnapshot`;
- used as input for snapshot resolution (the daemon resolves `ref_name`
  to `validated_sha` via git);
- displayed in user-facing surfaces for context.

Branch names are **not**:

- part of the cache key;
- part of `graph_snapshot_id` derivation;
- durable graph identity;
- used for eviction decisions.

Two branches pointing at the same `validated_sha` resolve to the same
`GraphSnapshot`. A branch that advances produces a new snapshot keyed
by the new SHA. Old snapshots remain valid for their original
`validated_sha`.

### graph_snapshot_id Derivation

`graph_snapshot_id` is deterministically derived from the cache key
fields:

```
graph_snapshot_id = hash(repo_id, validated_sha, index_version)
```

`workspace_id` is excluded from `graph_snapshot_id` because two
worktrees at the same commit with the same index version produce
identical graph content. `workspace_id` is used only for cache
isolation (separate hot-memory slots per worktree) and dirty-state
tracking.

### Cross-Reference: Remediation (Issue #141)

This decision intentionally leaves room for the graph remediation and
revalidation repair paths defined in issue #141. Specifically:

- Stale invalidation marks entries rather than deleting them, so
  remediation can inspect old state and decide repair strategy.
- `BindingAnchor` retention ensures remediation can explain why a
  revalidation or rebuild is needed.
- `GraphSlice` supports targeted re-index of specific files or symbols,
  which is the expected granularity for remediation repair.

## Consequences

Positive:

- graph storage is keyed by commit SHA and version, not branch names,
  preventing stale cross-branch contamination;
- `GraphSnapshot` and `GraphSlice` make completeness explicit, so
  consumers (binding, preflight, compliance) know whether a query hit a
  full or scoped graph;
- eviction respects `BindingEvidence` inspection needs through the
  `BindingAnchor` retention contract;
- hot-memory and durable-cache tiers support both daemon performance
  and crash recovery;
- stale entries are preserved for inspection and lineage comparison
  rather than silently discarded.

Risks:

- `BindingAnchor` retention grows monotonically with the number of
  accepted bindings; a future compaction or archival strategy may be
  needed for long-lived repositories;
- partial snapshots require careful `unknown_not_indexed` reporting at
  every consumer site to avoid false completeness;
- `workspace_id` adds cache isolation complexity for multi-worktree
  scenarios that may not be exercised in first-pass implementation.

## Non-Goals

- Do not implement the `GraphStore` here; this ADR defines the storage
  strategy and lifecycle contract.
- Do not define graph remediation repair paths (see issue #141).
- Do not define preflight search strategy (see issue #137).
- Do not implement validation-token handling.
- Do not store graph indexes as canonical `.bicameral/` artifacts.
- Do not treat branch names as durable graph identity.
