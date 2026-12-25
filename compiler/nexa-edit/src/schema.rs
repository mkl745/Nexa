//! Normative versioned schemas and types for Nexa Semantic Editing (`SEMANTIC_EDITING.md` §5, `AGENT_API.md` §4.10–§4.11).

/// Canonical schema identifier for semantic edit operations (`SEMANTIC_EDITING.md` §5.1).
pub const SEMANTIC_EDIT_OP_SCHEMA_V1: &str = "nexa.semantic_edit.op/v1";

/// Canonical schema identifier for semantic edit plans (`SEMANTIC_EDITING.md` §5.2).
pub const SEMANTIC_EDIT_PLAN_SCHEMA_V1: &str = "nexa.semantic_edit.plan/v1";

/// Canonical schema identifier for agent patch/refactor RPC responses (`AGENT_API.md` §4.10–§4.11).
pub const AGENT_PATCH_SCHEMA_V1: &str = "nexa.agent.patch/v1";

/// Canonical schema identifier for rollback responses.
pub const SEMANTIC_EDIT_ROLLBACK_SCHEMA_V1: &str = "nexa.semantic_edit.rollback/v1";

/// Normative semantic editing operation names (`SEMANTIC_EDITING.md` §4).
pub const EDIT_OPERATIONS_V1: &[&str] = &[
    "add_declaration",
    "apply_structured_patch",
    "change_type",
    "extract_function",
    "format_affected_region",
    "remove_declaration",
    "rename_symbol",
    "update_import",
];

/// `ADR-0009` repair/automation tier (`docs/decisions/ADR-0009.md`).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub enum EditTier {
    /// T0: Read-only inspection / proposal / suggestion.
    T0,
    /// T1: Deterministic, locally provable, reversible edit (opt-in apply).
    T1,
    /// T2: Contract-preserving local semantic edit (explicit user approval required).
    T2,
    /// T3: Behavior-sensitive edit (ALWAYS hard-blocked).
    T3,
}

impl EditTier {
    /// Canonical string code.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::T0 => "T0",
            Self::T1 => "T1",
            Self::T2 => "T2",
            Self::T3 => "T3",
        }
    }

    /// Parses a normative tier string (`"T0"`, `"T1"`, `"T2"`, `"T3"`).
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "T0" => Some(Self::T0),
            "T1" => Some(Self::T1),
            "T2" => Some(Self::T2),
            "T3" => Some(Self::T3),
            _ => None,
        }
    }
}

/// `ADR-0034` Core write-gate verdict (`AGENT_API.md` §4.10).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum Adr0034GateStatus {
    /// Allowed under the active write policy and tier rules.
    Allowed,
    /// Safe T2 semantic edit requiring explicit user approval (`AGT_APPROVAL_REQUIRED`).
    ApprovalRequired,
    /// Refused fail-closed by `ADR-0034` Core ownership/safety fence (`AGT_CORE_WRITE_GATED`).
    GatedByCoreFence,
    /// Refused hard by `ADR-0009` Tier 3 behavior-sensitive gate (`AGT_TIER3_BLOCKED`).
    BlockedT3,
}

impl Adr0034GateStatus {
    /// Canonical string matching `AGENT_API.md` §4.10.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Allowed => "allowed",
            Self::ApprovalRequired => "approval_required",
            Self::GatedByCoreFence => "gated_by_core_fence",
            Self::BlockedT3 => "blocked_t3",
        }
    }
}

/// Surface syntax style (`COMPACT_PRO_EQUIVALENCE.md`).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum SurfaceStyle {
    /// Inference-friendly Compact syntax.
    Compact,
    /// Explicit Pro syntax.
    Pro,
    /// File mixes Compact and Pro constructs (compatible with `Surface::Mixed`).
    Mixed,
}

impl SurfaceStyle {
    /// Canonical string code.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Compact => "compact",
            Self::Pro => "pro",
            Self::Mixed => "mixed",
        }
    }

    /// Parses a surface label (`"compact"`, `"pro"`, `"mixed"`).
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "compact" => Some(Self::Compact),
            "pro" => Some(Self::Pro),
            "mixed" => Some(Self::Mixed),
            _ => None,
        }
    }

    /// Converts to `nexa_ast::Surface`.
    pub const fn to_ast_surface(self) -> nexa_ast::Surface {
        match self {
            Self::Compact => nexa_ast::Surface::Compact,
            Self::Pro => nexa_ast::Surface::Pro,
            Self::Mixed => nexa_ast::Surface::Mixed,
        }
    }
}

/// Structured diagnostic summary embedded in edit plans (`AGENT_API.md` §3.4).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DiagnosticBrief {
    /// Stable diagnostic code (e.g. `E0201`, `E0920`).
    pub code: String,
    /// Severity string (`"error"`, `"warning"`, `"note"`).
    pub severity: String,
    /// Diagnostic message.
    pub message: String,
    /// Optional 1-based start line.
    pub line: Option<u32>,
    /// Optional 1-based start column.
    pub column: Option<u32>,
}

/// One localized byte-range edit (`SEMANTIC_EDITING.md` §4.6, §5.2).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AppliedEdit {
    /// Inclusive UTF-8 byte offset start in the original source.
    pub start_byte: usize,
    /// Exclusive UTF-8 byte offset end in the original source.
    pub end_byte: usize,
    /// Expected exact original UTF-8 slice `[start_byte..end_byte)`.
    pub expected_old_text: String,
    /// Replacement UTF-8 text.
    pub new_text: String,
    /// Human-readable rationale for this localized edit.
    pub reason: String,
}

/// Per-file change summary inside an `EditPlan` (`SEMANTIC_EDITING.md` §5.2).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FileChange {
    /// Workspace-relative POSIX path (e.g. `"src/math.nx"`).
    pub path: String,
    /// Pre-image SHA-256 hex digest of the original file bytes.
    pub preimage_sha256: String,
    /// Post-image SHA-256 hex digest after applying `edits`.
    pub postimage_sha256: String,
    /// Comment count in the original file (`//`, `///`, nested `/* */ `).
    pub comment_count_before: usize,
    /// Comment count in the post-edit file.
    pub comment_count_after: usize,
    /// True iff 100% of unrelated comments are preserved verbatim.
    pub comments_preserved: bool,
    /// Non-overlapping, sorted byte edits relative to the original file.
    pub edits: Vec<AppliedEdit>,
}

/// Structured semantic editing plan (`nexa.semantic_edit.plan/v1`).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EditPlan {
    /// Always `"nexa.semantic_edit.plan/v1"`.
    pub schema: String,
    /// Deterministic plan identifier (e.g. `"plan-20261225-0001"` or content-derived).
    pub plan_id: String,
    /// Canonical operation name (`add_declaration`, `rename_symbol`, etc.).
    pub operation: String,
    /// Highest `ADR-0009` tier across all edits in this plan.
    pub highest_tier: EditTier,
    /// True iff eligible for T1 opt-in automatic application (`highest_tier == T1`, gate allowed, zero introduced errors).
    pub auto_applicable: bool,
    /// True iff `highest_tier == T2` and explicit user approval is required before applying.
    pub approval_required: bool,
    /// `ADR-0034` Core write-gate verdict.
    pub adr0034_gate_status: Adr0034GateStatus,
    /// Affected symbol IDs / qualified names (sorted, deduplicated).
    pub affected_symbols: Vec<String>,
    /// Per-file localized edits and digests.
    pub file_changes: Vec<FileChange>,
    /// Deterministic unified diff across all changed files.
    pub unified_diff: String,
    /// True iff exact byte-level inverse patch has been verified to restore pre-image bytes identically.
    pub inverse_patch_available: bool,
    /// Semantic diagnostics before the edit.
    pub diagnostics_before: Vec<DiagnosticBrief>,
    /// Semantic diagnostics after the edit.
    pub diagnostics_after: Vec<DiagnosticBrief>,
    /// New diagnostics introduced by the edit.
    pub diagnostics_introduced: Vec<DiagnosticBrief>,
    /// Core ownership/safety fence flags detected by `ADR-0034` evaluation.
    pub core_gate_flags: Vec<String>,
    /// Detected or target surface style (`compact`, `pro`, `mixed`).
    pub surface: SurfaceStyle,
    /// Human-readable summary rationale.
    pub reason: String,
    /// True if built in draft preview-only mode (never persisted).
    pub draft_preview_only: bool,
}

impl EditPlan {
    /// Computes a deterministic content-derived plan ID from operation and changed file digests.
    pub fn derive_plan_id(operation: &str, file_changes: &[FileChange]) -> String {
        let mut payload = String::from(operation);
        for fc in file_changes {
            payload.push('\0');
            payload.push_str(&fc.path);
            payload.push('\0');
            payload.push_str(&fc.preimage_sha256);
            payload.push('\0');
            payload.push_str(&fc.postimage_sha256);
        }
        let digest = nexa_codegen::sha256::hex(payload.as_bytes());
        format!("plan-{}-{}", operation.replace('_', "-"), &digest[..12])
    }

    /// Serializes this `EditPlan` to canonical JSON (`nexa.semantic_edit.plan/v1`).
    pub fn to_json_value(&self) -> JsonValue {
        JsonValue::Object(vec![
            (
                "adr0034_gate_status".into(),
                JsonValue::Str(self.adr0034_gate_status.as_str().into()),
            ),
            (
                "affected_symbols".into(),
                JsonValue::Array(
                    self.affected_symbols
                        .iter()
                        .map(|s| JsonValue::Str(s.clone()))
                        .collect(),
                ),
            ),
            (
                "approval_required".into(),
                JsonValue::Bool(self.approval_required),
            ),
            (
                "auto_applicable".into(),
                JsonValue::Bool(self.auto_applicable),
            ),
            (
                "core_gate_flags".into(),
                JsonValue::Array(
                    self.core_gate_flags
                        .iter()
                        .map(|s| JsonValue::Str(s.clone()))
                        .collect(),
                ),
            ),
            (
                "diagnostics_after".into(),
                JsonValue::Array(
                    self.diagnostics_after
                        .iter()
                        .map(DiagnosticBrief::to_json_value)
                        .collect(),
                ),
            ),
            (
                "diagnostics_before".into(),
                JsonValue::Array(
                    self.diagnostics_before
                        .iter()
                        .map(DiagnosticBrief::to_json_value)
                        .collect(),
                ),
            ),
            (
                "diagnostics_introduced".into(),
                JsonValue::Array(
                    self.diagnostics_introduced
                        .iter()
                        .map(DiagnosticBrief::to_json_value)
                        .collect(),
                ),
            ),
            (
                "draft_preview_only".into(),
                JsonValue::Bool(self.draft_preview_only),
            ),
            (
                "file_changes".into(),
                JsonValue::Array(
                    self.file_changes
                        .iter()
                        .map(FileChange::to_json_value)
                        .collect(),
                ),
            ),
            (
                "highest_tier".into(),
                JsonValue::Str(self.highest_tier.as_str().into()),
            ),
            (
                "inverse_patch_available".into(),
                JsonValue::Bool(self.inverse_patch_available),
            ),
            ("operation".into(), JsonValue::Str(self.operation.clone())),
            ("plan_id".into(), JsonValue::Str(self.plan_id.clone())),
            ("reason".into(), JsonValue::Str(self.reason.clone())),
            ("schema".into(), JsonValue::Str(self.schema.clone())),
            (
                "surface".into(),
                JsonValue::Str(self.surface.as_str().into()),
            ),
            (
                "unified_diff".into(),
                JsonValue::Str(self.unified_diff.clone()),
            ),
        ])
    }

    /// Serializes this `EditPlan` to a deterministic compact JSON string.
    pub fn to_canonical_json(&self) -> String {
        self.to_json_value().to_canonical_string()
    }
}

impl DiagnosticBrief {
    /// Converts a `nexa_diag::Diagnostic` into a compact `DiagnosticBrief`.
    pub fn from_diag(d: &nexa_diag::Diagnostic) -> Self {
        let (line, column) = d
            .primary_span
            .map(|s| (Some(s.start.0.max(1)), Some(s.end.0.max(1))))
            .unwrap_or((None, None));
        Self {
            code: d.code.clone(),
            severity: d.severity.as_str().to_string(),
            message: d.message.clone(),
            line,
            column,
        }
    }

    /// Converts to `nexa_recovery::DiagBrief`.
    pub fn to_recovery_brief(&self) -> nexa_recovery::DiagBrief {
        nexa_recovery::DiagBrief {
            code: self.code.clone(),
            severity: self.severity.clone(),
            stage: "sema".to_string(),
            start_byte: self.line.unwrap_or(0),
            end_byte: self.column.unwrap_or(0),
        }
    }

    /// Converts to canonical JSON object.
    pub fn to_json_value(&self) -> JsonValue {
        let mut fields: Vec<(String, JsonValue)> = vec![
            ("code".into(), JsonValue::Str(self.code.clone())),
            ("message".into(), JsonValue::Str(self.message.clone())),
            ("severity".into(), JsonValue::Str(self.severity.clone())),
        ];
        if let Some(line) = self.line {
            fields.push(("line".into(), JsonValue::Int(i64::from(line))));
        }
        if let Some(col) = self.column {
            fields.push(("column".into(), JsonValue::Int(i64::from(col))));
        }
        fields.sort_by(|a, b| a.0.cmp(&b.0));
        JsonValue::Object(fields)
    }
}

impl AppliedEdit {
    /// Converts to canonical JSON object.
    pub fn to_json_value(&self) -> JsonValue {
        JsonValue::Object(vec![
            ("end_byte".into(), JsonValue::Int(self.end_byte as i64)),
            (
                "expected_old_text".into(),
                JsonValue::Str(self.expected_old_text.clone()),
            ),
            ("new_text".into(), JsonValue::Str(self.new_text.clone())),
            ("reason".into(), JsonValue::Str(self.reason.clone())),
            ("start_byte".into(), JsonValue::Int(self.start_byte as i64)),
        ])
    }
}

impl FileChange {
    /// Converts to canonical JSON object.
    pub fn to_json_value(&self) -> JsonValue {
        JsonValue::Object(vec![
            (
                "comment_count_after".into(),
                JsonValue::Int(self.comment_count_after as i64),
            ),
            (
                "comment_count_before".into(),
                JsonValue::Int(self.comment_count_before as i64),
            ),
            (
                "comments_preserved".into(),
                JsonValue::Bool(self.comments_preserved),
            ),
            (
                "edits".into(),
                JsonValue::Array(self.edits.iter().map(AppliedEdit::to_json_value).collect()),
            ),
            ("path".into(), JsonValue::Str(self.path.clone())),
            (
                "postimage_sha256".into(),
                JsonValue::Str(self.postimage_sha256.clone()),
            ),
            (
                "preimage_sha256".into(),
                JsonValue::Str(self.preimage_sha256.clone()),
            ),
        ])
    }
}

/// Structured rollback result (`nexa.semantic_edit.rollback/v1`).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RollbackResult {
    /// Always `"nexa.semantic_edit.rollback/v1"`.
    pub schema: String,
    /// Transaction ID that was rolled back.
    pub tx_id: String,
    /// True iff bytes were restored identically to pre-image snapshot.
    pub rolled_back: bool,
    /// Restored files and their verified SHA-256 digests.
    pub restored_files: Vec<(String, String)>,
    /// JSON audit record appended to `.nexa/agent-tx/audit.jsonl`.
    pub audit_record_json: String,
}

impl RollbackResult {
    /// Converts to canonical JSON object.
    pub fn to_json_value(&self) -> JsonValue {
        let mut files = self.restored_files.clone();
        files.sort_by(|a, b| a.0.cmp(&b.0));
        JsonValue::Object(vec![
            (
                "audit_record_json".into(),
                JsonValue::Str(self.audit_record_json.clone()),
            ),
            ("rolled_back".into(), JsonValue::Bool(self.rolled_back)),
            ("schema".into(), JsonValue::Str(self.schema.clone())),
            (
                "restored_files".into(),
                JsonValue::Array(
                    files
                        .into_iter()
                        .map(|(path, sha)| {
                            JsonValue::Object(vec![
                                ("path".into(), JsonValue::Str(path)),
                                ("sha256".into(), JsonValue::Str(sha)),
                            ])
                        })
                        .collect(),
                ),
            ),
            ("tx_id".into(), JsonValue::Str(self.tx_id.clone())),
        ])
    }
}

/// Applied patch result returned by atomic apply via `.nexa/agent-tx/`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ApplyResult {
    /// Always `"nexa.agent.patch/v1"`.
    pub schema: String,
    /// True iff the patch was atomically applied to disk.
    pub applied: bool,
    /// Assigned NACR transaction ID in `.nexa/agent-tx/`.
    pub tx_id: String,
    /// Deterministic plan summary.
    pub plan: EditPlan,
    /// Canonical `nexa.nacr.audit/v1` audit record appended to `.nexa/agent-tx/audit.jsonl`.
    pub audit_record_json: String,
    /// True (always true because verified `.snap` was written before apply).
    pub rollback_available: bool,
}

/// Self-contained deterministic RFC 8259 JSON value for `nexa-edit` serialization
/// (avoids circular crate dependency on `nexa-agent::json`).
#[derive(Clone, Debug, PartialEq)]
pub enum JsonValue {
    /// JSON null.
    Null,
    /// JSON boolean.
    Bool(bool),
    /// JSON integer.
    Int(i64),
    /// JSON UTF-8 string.
    Str(String),
    /// JSON array.
    Array(Vec<JsonValue>),
    /// JSON object with keys sorted lexicographically for canonical determinism.
    Object(Vec<(String, JsonValue)>),
}

impl Eq for JsonValue {}

impl JsonValue {
    /// Serializes deterministically to compact RFC 8259 JSON.
    pub fn to_canonical_string(&self) -> String {
        let mut out = String::new();
        self.write_canonical(&mut out);
        out
    }

    fn write_canonical(&self, out: &mut String) {
        match self {
            Self::Null => out.push_str("null"),
            Self::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
            Self::Int(n) => out.push_str(&n.to_string()),
            Self::Str(s) => write_json_string(s, out),
            Self::Array(items) => {
                out.push('[');
                for (i, item) in items.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    item.write_canonical(out);
                }
                out.push(']');
            }
            Self::Object(entries) => {
                let mut sorted: Vec<(&str, &JsonValue)> =
                    entries.iter().map(|(k, v)| (k.as_str(), v)).collect();
                sorted.sort_by(|a, b| a.0.cmp(b.0));
                out.push('{');
                for (i, (k, v)) in sorted.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    write_json_string(k, out);
                    out.push(':');
                    v.write_canonical(out);
                }
                out.push('}');
            }
        }
    }
}

fn write_json_string(s: &str, out: &mut String) {
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                use std::fmt::Write;
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}
