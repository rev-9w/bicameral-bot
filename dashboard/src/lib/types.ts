/** Dashboard API contract types — mirrors ADR-0006 data contracts. */

// ── Source provenance ────────────────────────────────────────────

export type SourceRef = {
  uri: string;
  source_type: string;
};

export type SourceSnapshotRef = {
  snapshot_addr: string;
  snapshot_ref: string;
  captured_at: string;
};

export type SourceEvidenceItem = {
  id: string;
  source_uri: string;
  snapshot_addr: string;
  snapshot_ref: string;
  pointer_type: string;
  pointer_value: string;
  excerpt: string;
  captured_at: string;
};

// ── Ingestion Gate ───────────────────────────────────────────────

export type DecisionCandidatePreview = {
  id?: string;
  summary: string;
  feature_hint?: string;
  evidence_refs: string[];
  extraction_confidence?: number;
  conflict_hint?: boolean;
  review_state?: ReviewLifecycleState;
};

export type ContextDisposition =
  | "raw_source"
  | "candidate_context"
  | "tracked_decision";

export type IngestionGateItem = {
  source: SourceRef;
  snapshot: SourceSnapshotRef;
  source_title: string;
  source_freshness: "fresh" | "stale" | "offline" | "unknown";
  evidence: SourceEvidenceItem[];
  candidates: DecisionCandidatePreview[];
  tracked: boolean;
  context_disposition: ContextDisposition;
  stale_is_advisory: boolean;
};

// ── Ledger View ──────────────────────────────────────────────────

export type SignoffState =
  | "proposed"
  | "approved"
  | "rejected"
  | "collision_pending"
  | "superseded";

export type ComplianceState =
  | "reflected"
  | "partial"
  | "drifted"
  | "pending"
  | "ungrounded";

export type ReviewLifecycleState =
  | "advisory"
  | "proposed"
  | "needs_signoff_review"
  | "needs_grounding_review"
  | "needs_compliance_review"
  | "collision_pending"
  | "stale_source_pending"
  | "ready_to_materialize"
  | "materialized";

export type GraphEvidenceState =
  | "verified"
  | "not_found"
  | "unknown_not_indexed"
  | "unknown_stale"
  | "ambiguous"
  | "unsupported"
  | "approximate_candidate";

export type CandidateCommandKind =
  | "accept_candidate"
  | "reject_candidate"
  | "edit_candidate"
  | "request_context"
  | "assign_reviewer";

export type DecisionCommandKind =
  | "approve_signoff"
  | "reject_signoff"
  | "request_context"
  | "assign_reviewer"
  | "bind_to_code"
  | "resolve_compliance"
  | "supersede_decision"
  | "mark_different_scopes"
  | "refresh_source"
  | "untrack_decision";

export type CodeRegion = {
  file: string;
  start_line: number;
  end_line: number;
  content_hash?: string;
};

export type LedgerCandidate = {
  kind: "candidate";
  id: string;
  summary: string;
  feature_hint?: string;
  sources: SourceEvidenceItem[];
  review_state: ReviewLifecycleState;
  allowed_commands: CandidateCommandKind[];
};

export type TrackingState = "tracked" | "untracked";

export type CodeEvidenceAction =
  | "view_provenance"
  | "accept_binding"
  | "refine_target"
  | "revalidate"
  | "mark_review_needed"
  | "keep_source_only"
  | "build_index"
  | "expand_index"
  | "rebuild_graph"
  | "choose_target"
  | "refine_hint"
  | "request_hosted_check"
  | "validate_exactly"
  | "dismiss_suggestion"
  | "keep_as_advisory";

export type CodeEvidenceSection = {
  evidence_state: GraphEvidenceState;
  evidence_label: string;
  evidence_copy: string;
  graph_snapshot_id?: string;
  validated_sha?: string;
  scope_sufficiency?: string;
  allowed_actions: CodeEvidenceAction[];
};

export type FreshnessAction =
  | "refresh_source"
  | "revalidate_binding"
  | "mark_reviewed"
  | "untrack";

export type FreshnessWarning = {
  message: string;
  actions: FreshnessAction[];
};

export type LedgerDecision = {
  kind: "decision";
  id: string;
  summary: string;
  feature: string;
  parent_id?: string;
  signoff: SignoffState;
  compliance: ComplianceState;
  review_state: ReviewLifecycleState;
  sources: SourceEvidenceItem[];
  regions?: CodeRegion[];
  conflicts_with?: string[];
  discovered?: boolean;
  allowed_commands: DecisionCommandKind[];
  graph_readiness?: unknown;
  tracking_state: TrackingState;
  source_freshness: "fresh" | "stale" | "offline" | "unknown";
  code_evidence?: CodeEvidenceSection;
  freshness_warning?: FreshnessWarning;
};

export type LedgerReviewItem = LedgerDecision | LedgerCandidate;

// ── Review command (emitted by UI) ───────────────────────────────

export type ReviewCommandPayload = {
  target_id: string;
  command:
    | CandidateCommandKind
    | DecisionCommandKind
    | "ingest_batch"
    | "reject_candidate"
    | "demote_decision";
  reason?: string;
};
