//! Git-backed event-store adapter.
//!
//! Stores accepted governance events as individual YAML files under an
//! `events/` directory, matching the ADR-0001 event-first layout:
//!
//! ```text
//! <root>/events/<timestamp>-<event_type>.yaml
//! ```
//!
//! Each event file is a PR-reviewable text artifact. Replay reads and
//! timestamp-sorts all `.yaml` files in the events directory.
//!
//! **Backward compatibility:** if no `events/` directory exists but a legacy
//! `events.jsonl` file is present, replay reads from the JSONL file instead.
//! New appends always write to the event-first layout.

use bicameral_api::event_store::{
    EventStoreAdapter, EventStoreEntry, EventStoreError, SubstrateCapability, SubstrateHealth,
    SubstrateKind,
};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// Configuration for the Git-backed event store adapter.
///
/// Controls which optional capabilities the adapter advertises beyond the
/// baseline append/replay/health contract and the always-present Git
/// capabilities (branch-local proposals, PR-native review, merge conflict
/// resolution).
#[derive(Debug, Clone, Default)]
pub struct GitAdapterConfig {
    /// Whether CI or merge-gate enforcement is available on this repository.
    ///
    /// Only set to `true` when the repository actually has a merge boundary
    /// (e.g. GitHub branch protection with required checks). Per ADR-0001 §6,
    /// an adapter must not claim CI/merge blocking unless the substrate
    /// provides it.
    pub ci_merge_gate_configured: bool,
}

/// Git-backed event store adapter.
///
/// Events are stored as individual YAML files under `<root>/events/`,
/// producing PR-reviewable artifacts per ADR-0001. The caller is responsible
/// for `git add`/`commit`/`push` to share with other team members.
pub struct GitAdapter {
    root: PathBuf,
    config: GitAdapterConfig,
}

impl GitAdapter {
    /// Create an adapter with default config (no CI/merge-gate enforcement).
    pub fn new(repo_path: &Path) -> Self {
        Self {
            root: repo_path.to_path_buf(),
            config: GitAdapterConfig::default(),
        }
    }

    /// Create an adapter with explicit capability configuration.
    pub fn with_config(repo_path: &Path, config: GitAdapterConfig) -> Self {
        Self {
            root: repo_path.to_path_buf(),
            config,
        }
    }

    fn legacy_jsonl_path(&self) -> PathBuf {
        self.root.join("events.jsonl")
    }

    /// Build a deterministic filename for an event entry.
    ///
    /// Format: `<rfc3339-timestamp>-<event_type>-<uuid-prefix>.yaml`
    /// The UUID prefix disambiguates events with identical timestamps and types.
    fn event_filename(entry: &EventStoreEntry) -> String {
        let ts = entry.timestamp.format("%Y%m%dT%H%M%S%.3fZ");
        let etype = serde_json::to_value(entry.event_type)
            .ok()
            .and_then(|v| v.as_str().map(String::from))
            .unwrap_or_else(|| "unknown".to_string());
        let id_prefix = &entry.id.to_string()[..8];
        format!("{ts}-{etype}-{id_prefix}.yaml")
    }

    /// Read events from the event-first YAML directory layout.
    fn replay_from_events_dir(&self) -> Result<Vec<EventStoreEntry>, EventStoreError> {
        let dir = &self.root;
        if !dir.exists() {
            return Ok(Vec::new());
        }

        let mut entries = Vec::new();
        let read_dir = std::fs::read_dir(dir).map_err(|e| EventStoreError::Io {
            reason: e.to_string(),
        })?;

        for dir_entry in read_dir {
            let dir_entry = dir_entry.map_err(|e| EventStoreError::Io {
                reason: e.to_string(),
            })?;
            let path = dir_entry.path();

            if path.extension().and_then(|e| e.to_str()) != Some("yaml") {
                continue;
            }

            let content = std::fs::read_to_string(&path).map_err(|e| EventStoreError::Io {
                reason: e.to_string(),
            })?;

            let entry: EventStoreEntry =
                serde_yaml::from_str(&content).map_err(|e| EventStoreError::Serialization {
                    reason: format!("failed to deserialize {}: {e}", path.display()),
                })?;
            entries.push(entry);
        }

        entries.sort_by_key(|e| e.timestamp);
        Ok(entries)
    }

    /// Read events from the legacy single-file JSONL format.
    fn replay_from_legacy_jsonl(&self) -> Result<Vec<EventStoreEntry>, EventStoreError> {
        let path = self.legacy_jsonl_path();
        if !path.exists() {
            return Ok(Vec::new());
        }

        let content = std::fs::read_to_string(&path).map_err(|e| EventStoreError::Io {
            reason: e.to_string(),
        })?;

        let mut entries = Vec::new();
        for line in content.lines() {
            if line.trim().is_empty() {
                continue;
            }
            let entry: EventStoreEntry =
                serde_json::from_str(line).map_err(|e| EventStoreError::Serialization {
                    reason: e.to_string(),
                })?;
            entries.push(entry);
        }

        Ok(entries)
    }

    /// Count YAML event files in the events directory.
    fn yaml_event_count(&self) -> usize {
        let dir = &self.root;
        if !dir.exists() {
            return 0;
        }
        std::fs::read_dir(dir)
            .map(|rd| {
                rd.filter_map(|e| e.ok())
                    .filter(|e| {
                        e.path().extension().and_then(|ext| ext.to_str()) == Some("yaml")
                    })
                    .count()
            })
            .unwrap_or(0)
    }
}

impl EventStoreAdapter for GitAdapter {
    fn append(&self, entry: EventStoreEntry) -> Result<(), EventStoreError> {
        std::fs::create_dir_all(&self.root).map_err(|e| EventStoreError::Io {
            reason: e.to_string(),
        })?;

        let filename = Self::event_filename(&entry);
        let path = self.root.join(filename);

        let content =
            serde_yaml::to_string(&entry).map_err(|e| EventStoreError::Serialization {
                reason: e.to_string(),
            })?;

        std::fs::write(path, content).map_err(|e| EventStoreError::Io {
            reason: e.to_string(),
        })?;

        Ok(())
    }

    fn replay(&self) -> Result<Vec<EventStoreEntry>, EventStoreError> {
        // Prefer event-first YAML layout if any .yaml files exist;
        // fall back to legacy JSONL.
        if self.root.exists() && self.yaml_event_count() > 0 {
            return self.replay_from_events_dir();
        }

        self.replay_from_legacy_jsonl()
    }

    fn substrate_kind(&self) -> SubstrateKind {
        SubstrateKind::Git
    }

    fn health_check(&self) -> Result<SubstrateHealth, EventStoreError> {
        let yaml_count = self.yaml_event_count();
        let entry_count = if yaml_count > 0 {
            yaml_count
        } else if self.legacy_jsonl_path().exists() {
            std::fs::read_to_string(self.legacy_jsonl_path())
                .map(|c| c.lines().filter(|l| !l.trim().is_empty()).count())
                .unwrap_or(0)
        } else {
            0
        };

        let mut warnings = Vec::new();
        if yaml_count == 0 && self.legacy_jsonl_path().exists() {
            warnings.push(
                "Legacy JSONL layout detected — consider migrating to event-first YAML".to_string(),
            );
        }

        Ok(SubstrateHealth {
            kind: SubstrateKind::Git,
            reachable: true,
            last_synced: None,
            entry_count,
            warnings,
            capabilities: self.capabilities(),
        })
    }

    fn capabilities(&self) -> BTreeSet<SubstrateCapability> {
        let mut caps = BTreeSet::from([
            SubstrateCapability::DurableReplay,
            SubstrateCapability::BranchLocalProposals,
            SubstrateCapability::PrNativeReview,
            SubstrateCapability::NativeMergeConflictResolution,
        ]);
        if self.config.ci_merge_gate_configured {
            caps.insert(SubstrateCapability::CiMergeGateEnforcement);
        }
        caps
    }
}
