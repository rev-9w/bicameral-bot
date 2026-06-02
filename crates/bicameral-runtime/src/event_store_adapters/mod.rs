//! Event-store adapter implementations.
//!
//! Both git-backed and drive-folder substrates are in architectural scope.
//! The interface is substrate-neutral per plan section 7.1.

pub mod drive_folder;
pub mod git;
pub mod memory;

pub use drive_folder::DriveFolderAdapter;
pub use git::GitAdapter;
pub use memory::MemoryAdapter;

#[cfg(test)]
mod tests {
    use super::*;
    use bicameral_api::event_store::{EventStoreAdapter, SubstrateCapability, SubstrateKind};

    #[test]
    fn git_adapter_advertises_all_pr_capabilities() {
        let dir = tempfile::tempdir().unwrap();
        let adapter = GitAdapter::new(dir.path());
        let caps = adapter.capabilities();

        assert!(caps.contains(&SubstrateCapability::DurableReplay));
        assert!(caps.contains(&SubstrateCapability::BranchLocalProposals));
        assert!(caps.contains(&SubstrateCapability::PrNativeReview));
        assert!(caps.contains(&SubstrateCapability::NativeMergeConflictResolution));
        assert!(caps.contains(&SubstrateCapability::CiMergeGateEnforcement));
        assert_eq!(caps.len(), 5);
    }

    #[test]
    fn drive_folder_advertises_durable_replay_only() {
        let dir = tempfile::tempdir().unwrap();
        let adapter = DriveFolderAdapter::new(dir.path());
        let caps = adapter.capabilities();

        assert!(caps.contains(&SubstrateCapability::DurableReplay));
        assert!(!caps.contains(&SubstrateCapability::BranchLocalProposals));
        assert!(!caps.contains(&SubstrateCapability::PrNativeReview));
        assert!(!caps.contains(&SubstrateCapability::NativeMergeConflictResolution));
        assert!(!caps.contains(&SubstrateCapability::CiMergeGateEnforcement));
        assert_eq!(caps.len(), 1);
    }

    #[test]
    fn memory_adapter_advertises_no_capabilities() {
        let adapter = MemoryAdapter::new();
        let caps = adapter.capabilities();

        assert!(caps.is_empty());
    }

    #[test]
    fn git_has_strict_superset_of_drive_capabilities() {
        let dir = tempfile::tempdir().unwrap();
        let git = GitAdapter::new(dir.path());
        let drive = DriveFolderAdapter::new(dir.path());

        assert!(git.capabilities().is_superset(&drive.capabilities()));
        assert!(!drive.capabilities().is_superset(&git.capabilities()));
    }

    #[test]
    fn drive_has_strict_superset_of_memory_capabilities() {
        let dir = tempfile::tempdir().unwrap();
        let drive = DriveFolderAdapter::new(dir.path());
        let mem = MemoryAdapter::new();

        assert!(drive.capabilities().is_superset(&mem.capabilities()));
        assert!(!mem.capabilities().is_superset(&drive.capabilities()));
    }

    #[test]
    fn health_check_includes_capabilities() {
        let dir = tempfile::tempdir().unwrap();
        let git = GitAdapter::new(dir.path());
        let health = git.health_check().unwrap();

        assert_eq!(health.capabilities, git.capabilities());
        assert!(health
            .capabilities
            .contains(&SubstrateCapability::DurableReplay));
    }

    #[test]
    fn substrate_kind_unchanged_by_capability_addition() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            GitAdapter::new(dir.path()).substrate_kind(),
            SubstrateKind::Git
        );
        assert_eq!(
            DriveFolderAdapter::new(dir.path()).substrate_kind(),
            SubstrateKind::DriveFolder
        );
        assert_eq!(MemoryAdapter::new().substrate_kind(), SubstrateKind::Memory);
    }

    #[test]
    fn capability_serializes_to_snake_case() {
        let json = serde_json::to_string(&SubstrateCapability::PrNativeReview).unwrap();
        assert_eq!(json, "\"pr_native_review\"");

        let round_tripped: SubstrateCapability = serde_json::from_str(&json).unwrap();
        assert_eq!(round_tripped, SubstrateCapability::PrNativeReview);
    }
}
