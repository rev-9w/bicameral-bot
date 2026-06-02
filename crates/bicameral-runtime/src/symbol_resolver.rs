//! Rust SymbolResolver — exact symbol grounding for the local workspace.
//!
//! This is the first bot-owned symbol grounding slice from #50. It uses the
//! audited tree-sitter Rust tags query, but does not depend on MCP internals or
//! MCP walker-retirement mechanics.

use bicameral_api::evidence::{
    GraphEvidenceState, GraphSnapshot, SymbolInspectionResult, SymbolKind, SymbolOccurrence,
};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::path::{Component, Path, PathBuf};
use std::process::Stdio;
use streaming_iterator::StreamingIterator;
use tree_sitter::{Node, Parser, Query, QueryCursor};

/// Current Rust symbol resolver index version.
///
/// Bump when symbol extraction, capture-kind mapping, or structural hashing
/// changes in a way that alters results for the same commit.
const RESOLVER_IDENTITY: &str = "rust-symbolresolver-v1";
const PARSER_IDENTITY: &str = "tree-sitter-rust-0.23.3";

/// Bot-owned Rust symbol resolver for the current repo/worktree.
pub struct RustSymbolResolver {
    workspace_root: PathBuf,
    snapshot: GraphSnapshot,
}

impl RustSymbolResolver {
    pub fn new(workspace_root: &Path, snapshot: GraphSnapshot) -> Self {
        Self {
            workspace_root: workspace_root.to_path_buf(),
            snapshot,
        }
    }

    /// Inspect all Rust symbol occurrences in a file.
    pub fn inspect_file(&self, path: &str) -> SymbolInspectionResult {
        let graph_snapshot_id = self.snapshot.graph_snapshot_id.clone();

        if !path.ends_with(".rs") {
            return SymbolInspectionResult {
                symbol: path.to_string(),
                evidence_state: GraphEvidenceState::Unsupported,
                graph_snapshot_id,
                occurrences: Vec::new(),
                detail: Some("Rust SymbolResolver only supports .rs files".to_string()),
            };
        }

        match self.extract_occurrences(path) {
            Ok(occurrences) => SymbolInspectionResult {
                symbol: path.to_string(),
                evidence_state: GraphEvidenceState::Verified,
                graph_snapshot_id,
                occurrences,
                detail: None,
            },
            Err(err) => self.error_result(path, err),
        }
    }

    /// Resolve a symbol name or qualified name in a Rust file.
    pub fn resolve_symbol(&self, path: &str, symbol: &str) -> SymbolInspectionResult {
        let graph_snapshot_id = self.snapshot.graph_snapshot_id.clone();

        if !path.ends_with(".rs") {
            return SymbolInspectionResult {
                symbol: symbol.to_string(),
                evidence_state: GraphEvidenceState::Unsupported,
                graph_snapshot_id,
                occurrences: Vec::new(),
                detail: Some("Rust SymbolResolver only supports .rs files".to_string()),
            };
        }

        match self.extract_occurrences(path) {
            Ok(occurrences) => {
                let matches: Vec<SymbolOccurrence> = occurrences
                    .into_iter()
                    .filter(|occ| occ.name == symbol || occ.qualified_name == symbol)
                    .collect();

                match matches.len() {
                    0 => SymbolInspectionResult {
                        symbol: symbol.to_string(),
                        evidence_state: GraphEvidenceState::NotFound,
                        graph_snapshot_id,
                        occurrences: Vec::new(),
                        detail: Some("symbol not found at requested snapshot".to_string()),
                    },
                    1 => SymbolInspectionResult {
                        symbol: symbol.to_string(),
                        evidence_state: GraphEvidenceState::Verified,
                        graph_snapshot_id,
                        occurrences: matches,
                        detail: None,
                    },
                    _ => SymbolInspectionResult {
                        symbol: symbol.to_string(),
                        evidence_state: GraphEvidenceState::Ambiguous,
                        graph_snapshot_id,
                        occurrences: matches,
                        detail: Some(
                            "multiple Rust symbol occurrences match; use qualified name or file/range"
                                .to_string(),
                        ),
                    },
                }
            }
            Err(err) => self.error_result(symbol, err),
        }
    }

    fn extract_occurrences(&self, path: &str) -> Result<Vec<SymbolOccurrence>, SymbolError> {
        let full_path = self.workspace_root.join(path);
        ensure_inside_workspace(&self.workspace_root, &full_path)?;
        self.ensure_snapshot_is_head()?;

        if !self.path_exists_at_snapshot(path) {
            return Err(SymbolError::NotFound(
                "file not found at requested snapshot".to_string(),
            ));
        }
        if !full_path.exists() {
            return Err(SymbolError::UnknownStale(
                "tracked file is missing from working tree".to_string(),
            ));
        }
        if !full_path.is_file() {
            return Err(SymbolError::Unsupported(
                "path is not a regular file".to_string(),
            ));
        }
        if self.is_dirty(path) {
            return Err(SymbolError::UnknownStale(
                "working tree differs from committed snapshot".to_string(),
            ));
        }

        let content = std::fs::read_to_string(&full_path)
            .map_err(|_| SymbolError::Unsupported("binary or unreadable file".to_string()))?;
        let source = content.as_bytes();

        let language = tree_sitter_rust::LANGUAGE.into();
        let mut parser = Parser::new();
        parser
            .set_language(&language)
            .map_err(|e| SymbolError::Unsupported(format!("failed to load Rust parser: {e:?}")))?;
        let tree = parser
            .parse(&content, None)
            .ok_or_else(|| SymbolError::Unsupported("failed to parse Rust source".to_string()))?;

        if tree.root_node().has_error() {
            return Err(SymbolError::Unsupported(
                "Rust parser reported syntax errors".to_string(),
            ));
        }

        let query = Query::new(&language, tree_sitter_rust::TAGS_QUERY)
            .map_err(|e| SymbolError::Unsupported(format!("invalid Rust tags query: {e:?}")))?;
        let capture_names = query.capture_names();
        let name_capture = query.capture_index_for_name("name").ok_or_else(|| {
            SymbolError::Unsupported("Rust tags query has no @name capture".into())
        })?;

        let mut cursor = QueryCursor::new();
        let mut matches = cursor.matches(&query, tree.root_node(), source);
        let mut seen = BTreeSet::new();
        let mut occurrences = Vec::new();

        while let Some(query_match) = matches.next() {
            let capture_kind = query_match
                .captures
                .iter()
                .filter_map(|capture| capture_names.get(capture.index as usize).copied())
                .find(|name| name.starts_with("definition."))
                .map(str::to_string);
            let Some(capture_kind) = capture_kind else {
                continue;
            };
            let Some(symbol_kind) = map_capture_kind(&capture_kind) else {
                continue;
            };

            let Some(name_node) = query_match
                .captures
                .iter()
                .find(|capture| capture.index == name_capture)
                .map(|capture| capture.node)
            else {
                continue;
            };

            let Some(def_node) = query_match
                .captures
                .iter()
                .find(|capture| {
                    capture_names
                        .get(capture.index as usize)
                        .is_some_and(|name| *name == capture_kind)
                })
                .map(|capture| capture.node)
            else {
                continue;
            };
            if capture_kind == "definition.function" && is_method_like_function(def_node) {
                continue;
            }

            let key = (
                capture_kind.clone(),
                name_node.start_byte(),
                name_node.end_byte(),
                def_node.start_byte(),
                def_node.end_byte(),
            );
            if !seen.insert(key) {
                continue;
            }

            let name = node_text(name_node, source)?;
            let qualified_name = qualified_name(def_node, &name, source);
            let body = node_text(def_node, source)?;
            let content_hash = sha256_hex(&body);
            let structural_input = format!(
                "{}:{}:{}:{}:{}",
                capture_kind,
                qualified_name,
                def_node.kind(),
                def_node.start_byte(),
                content_hash
            );
            let structural_hash = sha256_hex(&structural_input);
            let id_input = format!(
                "{}:{}:{}:{}",
                self.snapshot.graph_snapshot_id,
                path,
                def_node.start_byte(),
                structural_hash
            );

            occurrences.push(SymbolOccurrence {
                id: format!("sym-{}", &sha256_hex(&id_input)[..16]),
                name,
                qualified_name,
                symbol_kind,
                file: path.to_string(),
                graph_snapshot_id: self.snapshot.graph_snapshot_id.clone(),
                repo_id: self.snapshot.repo_id.clone(),
                commit_sha: self.snapshot.commit_sha.clone(),
                index_version: self.snapshot.index_version.clone(),
                line_start: def_node.start_position().row as u32 + 1,
                line_end: def_node.end_position().row as u32 + 1,
                byte_start: def_node.start_byte(),
                byte_end: def_node.end_byte(),
                content_hash,
                parser_identity: PARSER_IDENTITY.to_string(),
                resolver_identity: RESOLVER_IDENTITY.to_string(),
                capture_kind,
                structural_hash,
            });
        }

        occurrences.sort_by(|a, b| {
            a.file
                .cmp(&b.file)
                .then(a.line_start.cmp(&b.line_start))
                .then(a.qualified_name.cmp(&b.qualified_name))
        });

        Ok(occurrences)
    }

    fn ensure_snapshot_is_head(&self) -> Result<(), SymbolError> {
        let output = std::process::Command::new("git")
            .args(["rev-parse", "HEAD"])
            .current_dir(&self.workspace_root)
            .output()
            .map_err(|_| SymbolError::UnknownStale("cannot verify current git HEAD".to_string()))?;

        if !output.status.success() {
            return Err(SymbolError::UnknownStale(
                "cannot verify current git HEAD".to_string(),
            ));
        }

        let head = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if head != self.snapshot.commit_sha {
            return Err(SymbolError::UnknownStale(
                "requested graph snapshot does not match current HEAD".to_string(),
            ));
        }

        Ok(())
    }

    fn path_exists_at_snapshot(&self, path: &str) -> bool {
        let target = format!("{}:{}", self.snapshot.commit_sha, path);
        let output = std::process::Command::new("git")
            .args(["cat-file", "-e", &target])
            .current_dir(&self.workspace_root)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();

        output.is_ok_and(|status| status.success())
    }

    fn is_dirty(&self, path: &str) -> bool {
        let output = std::process::Command::new("git")
            .args(["diff", "--quiet", "HEAD", "--", path])
            .current_dir(&self.workspace_root)
            .status();

        match output {
            Ok(status) => !status.success(),
            Err(_) => true,
        }
    }

    fn error_result(&self, symbol: &str, err: SymbolError) -> SymbolInspectionResult {
        let (evidence_state, detail) = match err {
            SymbolError::NotFound(detail) => (GraphEvidenceState::NotFound, detail),
            SymbolError::UnknownStale(detail) => (GraphEvidenceState::UnknownStale, detail),
            SymbolError::Unsupported(detail) => (GraphEvidenceState::Unsupported, detail),
        };

        SymbolInspectionResult {
            symbol: symbol.to_string(),
            evidence_state,
            graph_snapshot_id: self.snapshot.graph_snapshot_id.clone(),
            occurrences: Vec::new(),
            detail: Some(detail),
        }
    }
}

fn ensure_inside_workspace(workspace_root: &Path, full_path: &Path) -> Result<(), SymbolError> {
    let relative = full_path
        .strip_prefix(workspace_root)
        .map_err(|_| SymbolError::Unsupported("path outside workspace".to_string()))?;
    if relative.components().any(|component| {
        matches!(
            component,
            Component::ParentDir | Component::RootDir | Component::Prefix(_)
        )
    }) {
        return Err(SymbolError::Unsupported(
            "path outside workspace".to_string(),
        ));
    }

    if let Ok(canonical) = full_path.canonicalize() {
        if let Ok(ws_canonical) = workspace_root.canonicalize() {
            if !canonical.starts_with(ws_canonical) {
                return Err(SymbolError::Unsupported(
                    "path outside workspace".to_string(),
                ));
            }
        }
    }
    Ok(())
}

fn map_capture_kind(capture_kind: &str) -> Option<SymbolKind> {
    match capture_kind {
        "definition.class" => Some(SymbolKind::Class),
        "definition.function" => Some(SymbolKind::Function),
        "definition.interface" => Some(SymbolKind::Interface),
        "definition.method" => Some(SymbolKind::Method),
        "definition.module" => Some(SymbolKind::Module),
        "definition.macro" => Some(SymbolKind::Macro),
        _ => None,
    }
}

fn is_method_like_function(def_node: Node<'_>) -> bool {
    if def_node.kind() != "function_item" {
        return false;
    }

    let Some(parent) = def_node.parent() else {
        return false;
    };
    if parent.kind() != "declaration_list" {
        return false;
    }

    parent
        .parent()
        .is_some_and(|ancestor| matches!(ancestor.kind(), "impl_item" | "trait_item"))
}

fn qualified_name(def_node: Node<'_>, name: &str, source: &[u8]) -> String {
    let mut parts = vec![name.to_string()];
    let mut current = def_node.parent();

    while let Some(node) = current {
        match node.kind() {
            "mod_item" => push_named_field(&mut parts, node, "name", source),
            "trait_item" => push_named_field(&mut parts, node, "name", source),
            "impl_item" => {
                if let Some(type_node) = node.child_by_field_name("type") {
                    if let Ok(type_name) = type_node.utf8_text(source) {
                        parts.push(type_name.trim().to_string());
                    }
                }
            }
            _ => {}
        }
        current = node.parent();
    }

    parts.reverse();
    parts.join("::")
}

fn push_named_field(parts: &mut Vec<String>, node: Node<'_>, field: &str, source: &[u8]) {
    if let Some(child) = node.child_by_field_name(field) {
        if let Ok(text) = child.utf8_text(source) {
            parts.push(text.trim().to_string());
        }
    }
}

fn node_text(node: Node<'_>, source: &[u8]) -> Result<String, SymbolError> {
    node.utf8_text(source)
        .map(str::to_string)
        .map_err(|_| SymbolError::Unsupported("symbol text is not valid UTF-8".to_string()))
}

fn sha256_hex(input: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(input.as_bytes());
    format!("{:x}", hasher.finalize())
}

#[derive(Debug)]
enum SymbolError {
    NotFound(String),
    UnknownStale(String),
    Unsupported(String),
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::grounding::SnapshotResolver;
    use std::process::Command;

    fn setup_temp_repo() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path();

        Command::new("git")
            .args(["init"])
            .current_dir(p)
            .output()
            .unwrap();
        Command::new("git")
            .args(["config", "user.email", "test@test.com"])
            .current_dir(p)
            .output()
            .unwrap();
        Command::new("git")
            .args(["config", "user.name", "Test"])
            .current_dir(p)
            .output()
            .unwrap();

        std::fs::create_dir_all(p.join("src")).unwrap();
        std::fs::write(
            p.join("src/lib.rs"),
            r#"
pub mod auth {
    pub trait Verifier {
        fn verify(&self, token: &str) -> bool;
    }

    pub struct JwtVerifier;

    impl JwtVerifier {
        pub fn verify(&self, token: &str) -> bool {
            !token.is_empty()
        }
    }

    pub enum AuthMode {
        Jwt,
    }

    macro_rules! auth_macro {
        () => {};
    }
}

pub mod backup {
    pub fn verify() -> bool {
        true
    }
}

pub fn verify() -> bool {
    true
}
"#,
        )
        .unwrap();
        std::fs::write(p.join("README.md"), "# fixture\n").unwrap();

        Command::new("git")
            .args(["add", "."])
            .current_dir(p)
            .output()
            .unwrap();
        Command::new("git")
            .args(["commit", "-m", "init"])
            .current_dir(p)
            .output()
            .unwrap();

        dir
    }

    fn resolver_for(dir: &tempfile::TempDir) -> RustSymbolResolver {
        let snap = SnapshotResolver::new(dir.path()).resolve_head().unwrap();
        RustSymbolResolver::new(dir.path(), snap)
    }

    fn resolver_for_root(root: &Path) -> RustSymbolResolver {
        let snap = SnapshotResolver::new(root).resolve_head().unwrap();
        RustSymbolResolver::new(root, snap)
    }

    #[test]
    fn inspect_file_returns_rust_symbol_occurrences() {
        let dir = setup_temp_repo();
        let resolver = resolver_for(&dir);

        let result = resolver.inspect_file("src/lib.rs");

        assert_eq!(result.evidence_state, GraphEvidenceState::Verified);
        assert!(result
            .occurrences
            .iter()
            .any(|occ| occ.qualified_name == "auth::JwtVerifier"
                && occ.symbol_kind == SymbolKind::Class));
        assert!(result
            .occurrences
            .iter()
            .any(|occ| occ.qualified_name == "auth::Verifier"
                && occ.symbol_kind == SymbolKind::Interface));
        assert!(result
            .occurrences
            .iter()
            .any(|occ| occ.qualified_name == "auth::JwtVerifier::verify"
                && occ.symbol_kind == SymbolKind::Method));
        assert!(result
            .occurrences
            .iter()
            .all(|occ| occ.parser_identity == PARSER_IDENTITY));
        assert!(result
            .occurrences
            .iter()
            .all(|occ| occ.resolver_identity == RESOLVER_IDENTITY));
        assert!(result
            .occurrences
            .iter()
            .all(|occ| !occ.structural_hash.is_empty()));
    }

    #[test]
    fn resolve_qualified_symbol_returns_verified_occurrence() {
        let dir = setup_temp_repo();
        let resolver = resolver_for(&dir);

        let result = resolver.resolve_symbol("src/lib.rs", "auth::JwtVerifier::verify");

        assert_eq!(result.evidence_state, GraphEvidenceState::Verified);
        assert_eq!(result.occurrences.len(), 1);
        let occ = &result.occurrences[0];
        assert_eq!(occ.name, "verify");
        assert_eq!(occ.symbol_kind, SymbolKind::Method);
        assert_eq!(occ.capture_kind, "definition.method");
        assert!(occ.repo_id.starts_with("local:"));
        assert!(!occ.content_hash.is_empty());
    }

    #[test]
    fn duplicate_unqualified_symbol_is_ambiguous() {
        let dir = setup_temp_repo();
        let resolver = resolver_for(&dir);

        let result = resolver.resolve_symbol("src/lib.rs", "verify");

        assert_eq!(result.evidence_state, GraphEvidenceState::Ambiguous);
        assert!(result.occurrences.len() > 1);
    }

    #[test]
    fn missing_symbol_is_not_found() {
        let dir = setup_temp_repo();
        let resolver = resolver_for(&dir);

        let result = resolver.resolve_symbol("src/lib.rs", "does_not_exist");

        assert_eq!(result.evidence_state, GraphEvidenceState::NotFound);
        assert!(result.occurrences.is_empty());
    }

    #[test]
    fn dirty_file_is_unknown_stale() {
        let dir = setup_temp_repo();
        let resolver = resolver_for(&dir);

        std::fs::write(dir.path().join("src/lib.rs"), "pub fn changed() {}\n").unwrap();

        let result = resolver.resolve_symbol("src/lib.rs", "changed");

        assert_eq!(result.evidence_state, GraphEvidenceState::UnknownStale);
    }

    #[test]
    fn untracked_rust_file_is_not_found_at_snapshot() {
        let dir = setup_temp_repo();
        let resolver = resolver_for(&dir);

        std::fs::write(dir.path().join("src/untracked.rs"), "pub fn ghost() {}\n").unwrap();

        let result = resolver.resolve_symbol("src/untracked.rs", "ghost");

        assert_eq!(result.evidence_state, GraphEvidenceState::NotFound);
        assert!(result.occurrences.is_empty());
    }

    #[test]
    fn stale_snapshot_is_unknown_stale_even_when_worktree_is_clean() {
        let dir = setup_temp_repo();
        let stale_snapshot = SnapshotResolver::new(dir.path()).resolve_head().unwrap();

        std::fs::write(
            dir.path().join("src/lib.rs"),
            "pub fn after_snapshot() {}\n",
        )
        .unwrap();
        Command::new("git")
            .args(["add", "."])
            .current_dir(dir.path())
            .output()
            .unwrap();
        Command::new("git")
            .args(["commit", "-m", "advance"])
            .current_dir(dir.path())
            .output()
            .unwrap();

        let resolver = RustSymbolResolver::new(dir.path(), stale_snapshot);
        let result = resolver.resolve_symbol("src/lib.rs", "after_snapshot");

        assert_eq!(result.evidence_state, GraphEvidenceState::UnknownStale);
        assert!(result.occurrences.is_empty());
    }

    #[test]
    fn deleted_tracked_file_is_unknown_stale() {
        let dir = setup_temp_repo();
        let resolver = resolver_for(&dir);

        std::fs::remove_file(dir.path().join("src/lib.rs")).unwrap();

        let result = resolver.resolve_symbol("src/lib.rs", "verify");

        assert_eq!(result.evidence_state, GraphEvidenceState::UnknownStale);
    }

    #[test]
    fn non_rust_file_is_unsupported() {
        let dir = setup_temp_repo();
        let resolver = resolver_for(&dir);

        let result = resolver.resolve_symbol("README.md", "anything");

        assert_eq!(result.evidence_state, GraphEvidenceState::Unsupported);
    }

    #[test]
    fn rust_capture_kind_audit_matches_expected_definition_captures() {
        let language = tree_sitter_rust::LANGUAGE.into();
        let query = Query::new(&language, tree_sitter_rust::TAGS_QUERY).unwrap();
        let definition_captures: BTreeSet<&str> = query
            .capture_names()
            .iter()
            .copied()
            .filter(|name| name.starts_with("definition."))
            .collect();

        let expected = BTreeSet::from([
            "definition.class",
            "definition.function",
            "definition.interface",
            "definition.macro",
            "definition.method",
            "definition.module",
        ]);

        assert_eq!(definition_captures, expected);
        for capture in expected {
            assert!(map_capture_kind(capture).is_some());
        }
    }

    #[test]
    #[ignore = "requires BICAMERAL_RUST_OSS_CORPUS pointing at a clean cloned Rust OSS repo"]
    fn real_oss_rust_corpus_examples_when_provided() {
        let corpus = std::env::var("BICAMERAL_RUST_OSS_CORPUS")
            .expect("set BICAMERAL_RUST_OSS_CORPUS to a clean cloned Rust OSS repo");
        let root = PathBuf::from(corpus);
        let resolver = resolver_for_root(&root);
        let files = collect_rust_files(&root, 40);

        assert!(
            files.len() >= 5,
            "expected at least five Rust files in corpus"
        );

        let mut total_occurrences = 0;
        let mut kinds = Vec::new();
        let mut files_with_verified_symbols = 0;
        let mut states = Vec::new();

        for file in files {
            let relative = file.strip_prefix(&root).unwrap().to_string_lossy();
            let result = resolver.inspect_file(&relative);
            states.push(result.evidence_state);

            if result.evidence_state == GraphEvidenceState::Verified
                && !result.occurrences.is_empty()
            {
                files_with_verified_symbols += 1;
                total_occurrences += result.occurrences.len();
                kinds.extend(result.occurrences.iter().map(|occ| occ.symbol_kind));
                assert!(result
                    .occurrences
                    .iter()
                    .all(|occ| occ.graph_snapshot_id == result.graph_snapshot_id));
                assert!(result
                    .occurrences
                    .iter()
                    .all(|occ| !occ.structural_hash.is_empty()));
            }
        }

        assert!(
            files_with_verified_symbols >= 5,
            "expected verified symbols across multiple corpus files; states: {states:?}"
        );
        assert!(
            total_occurrences >= 25,
            "expected broad real-corpus symbol coverage; saw {total_occurrences}"
        );
        assert!(kinds.contains(&SymbolKind::Function));
        assert!(kinds.contains(&SymbolKind::Class));

        assert_known_ripgrep_examples_if_present(&root, &resolver);
    }

    fn collect_rust_files(root: &Path, limit: usize) -> Vec<PathBuf> {
        let mut pending = vec![root.to_path_buf()];
        let mut files = Vec::new();

        while let Some(path) = pending.pop() {
            if files.len() >= limit {
                break;
            }

            let Ok(entries) = std::fs::read_dir(path) else {
                continue;
            };

            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    if path.file_name().and_then(|name| name.to_str()) != Some(".git") {
                        pending.push(path);
                    }
                } else if path.extension().and_then(|ext| ext.to_str()) == Some("rs") {
                    files.push(path);
                    if files.len() >= limit {
                        break;
                    }
                }
            }
        }

        files
    }

    fn assert_known_ripgrep_examples_if_present(root: &Path, resolver: &RustSymbolResolver) {
        let examples = [
            (
                "crates/pcre2/src/matcher.rs",
                "RegexMatcherBuilder",
                SymbolKind::Class,
            ),
            (
                "crates/pcre2/src/matcher.rs",
                "RegexMatcherBuilder::new",
                SymbolKind::Method,
            ),
            (
                "crates/cli/src/process.rs",
                "CommandReaderBuilder::build",
                SymbolKind::Method,
            ),
            (
                "crates/cli/src/lib.rs",
                "is_tty_stdout",
                SymbolKind::Function,
            ),
        ];

        if !examples.iter().all(|(file, _, _)| root.join(file).exists()) {
            return;
        }

        for (file, symbol, expected_kind) in examples {
            let result = resolver.resolve_symbol(file, symbol);
            assert_eq!(
                result.evidence_state,
                GraphEvidenceState::Verified,
                "expected ripgrep symbol {symbol} in {file}: {result:?}"
            );
            assert_eq!(result.occurrences.len(), 1);
            assert_eq!(result.occurrences[0].symbol_kind, expected_kind);
            assert_eq!(result.occurrences[0].qualified_name, symbol);
        }
    }
}
