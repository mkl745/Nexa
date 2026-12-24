//! `nexa.nacr.audit/v1` schema types, closed approval enum, and deterministic
//! unified diff generator (`RECOVERY_ENGINE.md §6.2–§6.4`, `ADR-0043`).

use nexa_diag::{Diagnostic, Severity, Stage};
use nexa_http::Value;

use crate::json_util::{obj, str_array, to_canonical_json};

/// Normative schema identifier for audit JSONL records.
pub const AUDIT_SCHEMA_V1: &str = "nexa.nacr.audit/v1";

/// NACR stage identifier (Stages A–E).
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum RecoveryStage {
    /// Syntax recovery.
    A,
    /// Type / semantic suggestions.
    B,
    /// Failure isolation.
    C,
    /// Partial build state.
    D,
    /// Audit, snapshots, rollback.
    E,
}

impl RecoveryStage {
    /// Stable single-letter spelling.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::A => "A",
            Self::B => "B",
            Self::C => "C",
            Self::D => "D",
            Self::E => "E",
        }
    }

    /// Parses a stage letter.
    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "A" => Some(Self::A),
            "B" => Some(Self::B),
            "C" => Some(Self::C),
            "D" => Some(Self::D),
            "E" => Some(Self::E),
            _ => None,
        }
    }
}

/// Closed approval status enum (`RECOVERY_ENGINE.md §6.3`).
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum UserApprovalStatus {
    /// T0 / T2 preview or suggestion only; nothing written to disk.
    ProposalOnly,
    /// T1 deterministic syntax/mechanical repair explicitly opted in via `--repair=syntax`.
    AutoT1OptIn,
    /// T2 repair explicitly approved by human user or authorized caller token.
    UserApproved,
    /// User declined the proposal.
    Rejected,
    /// Tier 3 behavior-sensitive edit hard-blocked (`ADR-0009`).
    BlockedT3,
    /// Blocked by ADR-0034 Core ownership fence.
    BlockedAdr0034,
}

impl UserApprovalStatus {
    /// Normative wire string.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ProposalOnly => "proposal_only",
            Self::AutoT1OptIn => "auto_t1_opt_in",
            Self::UserApproved => "user_approved",
            Self::Rejected => "rejected",
            Self::BlockedT3 => "blocked_t3",
            Self::BlockedAdr0034 => "blocked_adr0034",
        }
    }

    /// Parses a wire string from the closed enum.
    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "proposal_only" => Some(Self::ProposalOnly),
            "auto_t1_opt_in" => Some(Self::AutoT1OptIn),
            "user_approved" => Some(Self::UserApproved),
            "rejected" => Some(Self::Rejected),
            "blocked_t3" => Some(Self::BlockedT3),
            "blocked_adr0034" => Some(Self::BlockedAdr0034),
            _ => None,
        }
    }

    /// Every legal value in the closed enum (for schema tests).
    #[must_use]
    pub const fn all_variants() -> [Self; 6] {
        [
            Self::ProposalOnly,
            Self::AutoT1OptIn,
            Self::UserApproved,
            Self::Rejected,
            Self::BlockedT3,
            Self::BlockedAdr0034,
        ]
    }
}

/// Rollback state tracked per transaction.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum RollbackState {
    /// Transaction has not been rolled back (or proposal was never applied).
    NotRolledBack,
    /// Transaction was byte-exact restored from its pre-image snapshot.
    RolledBack,
    /// Rollback attempt refused because current file SHA-256 differed from expected post-image.
    RollbackRefused,
}

impl RollbackState {
    /// Normative wire string.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::NotRolledBack => "not_rolled_back",
            Self::RolledBack => "rolled_back",
            Self::RollbackRefused => "rollback_refused_preimage_mismatch",
        }
    }

    /// Parses a wire string.
    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "not_rolled_back" => Some(Self::NotRolledBack),
            "rolled_back" => Some(Self::RolledBack),
            "rollback_refused_preimage_mismatch" => Some(Self::RollbackRefused),
            _ => None,
        }
    }
}

/// Concise diagnostic reference embedded in audit records.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DiagBrief {
    /// Stable code such as `E0002`.
    pub code: String,
    /// `"error"`, `"warning"`, or `"info"`.
    pub severity: String,
    /// Pipeline stage such as `"parse"`.
    pub stage: String,
    /// Authoritative UTF-8 start byte.
    pub start_byte: u32,
    /// Authoritative UTF-8 end byte.
    pub end_byte: u32,
}

impl DiagBrief {
    /// Projects a [`Diagnostic`] into a [`DiagBrief`].
    #[must_use]
    pub fn from_diag(d: &Diagnostic) -> Self {
        let (start_byte, end_byte) = d
            .primary_span
            .map_or((0, 0), |span| (span.start.0, span.end.0));
        Self {
            code: d.code.clone(),
            severity: d.severity.as_str().to_string(),
            stage: d.stage.as_str().to_string(),
            start_byte,
            end_byte,
        }
    }

    /// Converts to JSON value.
    #[must_use]
    pub fn to_value(&self) -> Value {
        obj([
            ("code", Value::String(self.code.clone())),
            ("severity", Value::String(self.severity.clone())),
            ("stage", Value::String(self.stage.clone())),
            ("start_byte", Value::Number(f64::from(self.start_byte))),
            ("end_byte", Value::Number(f64::from(self.end_byte))),
        ])
    }

    /// Parses from JSON value.
    #[must_use]
    pub fn from_value(v: &Value) -> Option<Self> {
        Some(Self {
            code: v.get("code")?.as_str()?.to_string(),
            severity: v.get("severity")?.as_str()?.to_string(),
            stage: v.get("stage")?.as_str()?.to_string(),
            start_byte: v.get("start_byte")?.as_f64()? as u32,
            end_byte: v.get("end_byte")?.as_f64()? as u32,
        })
    }

    /// Severity helper for constructing custom briefs in tests.
    #[must_use]
    pub fn new(
        code: impl Into<String>,
        severity: Severity,
        stage: Stage,
        start_byte: u32,
        end_byte: u32,
    ) -> Self {
        Self {
            code: code.into(),
            severity: severity.as_str().to_string(),
            stage: stage.as_str().to_string(),
            start_byte,
            end_byte,
        }
    }
}

/// One file mutation entry within a repair transaction.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FileChange {
    /// Workspace-relative path with forward slashes (`src/main.nx`).
    pub path: String,
    /// Pre-image digest formatted as `sha256:<hex>`.
    pub preimage_sha256: String,
    /// Post-image digest formatted as `sha256:<hex>`.
    pub postimage_sha256: String,
    /// Workspace-relative path to immutable pre-image snapshot (`.nexa/agent-tx/snapshots/<hex>.snap`).
    pub snapshot_path: String,
    /// Deterministic unified diff between original and repaired bytes.
    pub unified_diff: String,
}

impl FileChange {
    /// Converts to JSON value.
    #[must_use]
    pub fn to_value(&self) -> Value {
        obj([
            ("path", Value::String(self.path.clone())),
            (
                "preimage_sha256",
                Value::String(self.preimage_sha256.clone()),
            ),
            (
                "postimage_sha256",
                Value::String(self.postimage_sha256.clone()),
            ),
            ("snapshot_path", Value::String(self.snapshot_path.clone())),
            ("unified_diff", Value::String(self.unified_diff.clone())),
        ])
    }

    /// Parses from JSON value.
    #[must_use]
    pub fn from_value(v: &Value) -> Option<Self> {
        Some(Self {
            path: v.get("path")?.as_str()?.to_string(),
            preimage_sha256: v.get("preimage_sha256")?.as_str()?.to_string(),
            postimage_sha256: v.get("postimage_sha256")?.as_str()?.to_string(),
            snapshot_path: v.get("snapshot_path")?.as_str()?.to_string(),
            unified_diff: v.get("unified_diff")?.as_str()?.to_string(),
        })
    }
}

/// Structured inverse operation enabling verified rollback (`RECOVERY_ENGINE.md §6.2`).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct InverseOperation {
    /// Operation kind (`"restore_snapshot"`).
    pub kind: String,
    /// Pre-image SHA-256 formatted as `sha256:<hex>`.
    pub preimage_sha256: String,
    /// Expected current file SHA-256 formatted as `sha256:<hex>`.
    pub expected_current_sha256: String,
}

impl InverseOperation {
    /// Converts to JSON value.
    #[must_use]
    pub fn to_value(&self) -> Value {
        obj([
            ("kind", Value::String(self.kind.clone())),
            (
                "preimage_sha256",
                Value::String(self.preimage_sha256.clone()),
            ),
            (
                "expected_current_sha256",
                Value::String(self.expected_current_sha256.clone()),
            ),
        ])
    }

    /// Parses from JSON value.
    #[must_use]
    pub fn from_value(v: &Value) -> Option<Self> {
        Some(Self {
            kind: v.get("kind")?.as_str()?.to_string(),
            preimage_sha256: v.get("preimage_sha256")?.as_str()?.to_string(),
            expected_current_sha256: v.get("expected_current_sha256")?.as_str()?.to_string(),
        })
    }
}

/// Summary of test execution associated with a repair record.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct TestOutcomeSummary {
    /// Tests passed.
    pub passed: u32,
    /// Tests failed.
    pub failed: u32,
    /// Tests skipped.
    pub skipped: u32,
}

impl TestOutcomeSummary {
    /// Converts to JSON value.
    #[must_use]
    pub fn to_value(self) -> Value {
        obj([
            ("passed", Value::Number(f64::from(self.passed))),
            ("failed", Value::Number(f64::from(self.failed))),
            ("skipped", Value::Number(f64::from(self.skipped))),
        ])
    }

    /// Parses from JSON value.
    #[must_use]
    pub fn from_value(v: &Value) -> Option<Self> {
        Some(Self {
            passed: v.get("passed")?.as_f64()? as u32,
            failed: v.get("failed")?.as_f64()? as u32,
            skipped: v.get("skipped")?.as_f64()? as u32,
        })
    }
}

/// Complete `nexa.nacr.audit/v1` record (`RECOVERY_ENGINE.md §6.2`, `ADR-0043`).
///
/// Contains all 10 mandatory Stage E fields plus file diffs, diagnostic deltas,
/// test outcomes, approval status, inverse operation, and rollback state.
#[derive(Clone, Debug, PartialEq)]
pub struct AuditRecordV1 {
    /// Always `"nexa.nacr.audit/v1"`.
    pub schema: String,
    /// Transaction identifier (`tx-YYYYMMDD-NNNN`).
    pub tx_id: String,
    /// Unix epoch timestamp (seconds).
    pub timestamp_epoch: u64,
    /// Compiler package version (`CARGO_PKG_VERSION`).
    pub compiler_version: String,
    /// Trigger description (`"cli:--repair=syntax"`, `"cli:nexa repair rollback"`, ...).
    pub trigger: String,
    /// NACR stage (`A`–`E`).
    pub stage: RecoveryStage,
    /// ADR-0009 repair tier (`T0`–`T3`).
    pub tier: String,
    /// Confidence score in `0.0..=1.0`.
    pub confidence: f64,
    /// Human-readable explanation of why the repair/action occurred.
    pub reason: String,
    /// Affected symbol identifiers.
    pub affected_symbols: Vec<String>,
    /// File changes applied (or planned for proposals).
    pub changes: Vec<FileChange>,
    /// Diagnostics present before repair.
    pub diagnostics_before: Vec<DiagBrief>,
    /// Diagnostics remaining after repair.
    pub diagnostics_after: Vec<DiagBrief>,
    /// Newly introduced diagnostics (must be empty for valid T1 repairs).
    pub diagnostics_introduced: Vec<DiagBrief>,
    /// Tests executed to validate the repair.
    pub tests_executed: Vec<String>,
    /// Aggregate test counts.
    pub test_outcomes: TestOutcomeSummary,
    /// Closed approval status enum (`RECOVERY_ENGINE.md §6.3`).
    pub user_approval_status: UserApprovalStatus,
    /// Inverse operation for verified rollback (`None` for proposal-only records).
    pub inverse_operation: Option<InverseOperation>,
    /// Rollback state at the moment this audit record was appended.
    pub rollback_state: RollbackState,
}

impl AuditRecordV1 {
    /// Serializes to a deterministic canonical JSON value.
    #[must_use]
    pub fn to_value(&self) -> Value {
        let changes = Value::array(self.changes.iter().map(FileChange::to_value).collect());
        let before = Value::array(
            self.diagnostics_before
                .iter()
                .map(DiagBrief::to_value)
                .collect(),
        );
        let after = Value::array(
            self.diagnostics_after
                .iter()
                .map(DiagBrief::to_value)
                .collect(),
        );
        let introduced = Value::array(
            self.diagnostics_introduced
                .iter()
                .map(DiagBrief::to_value)
                .collect(),
        );
        let inverse = self
            .inverse_operation
            .as_ref()
            .map_or(Value::Null, InverseOperation::to_value);
        obj([
            ("affected_symbols", str_array(&self.affected_symbols)),
            ("changes", changes),
            (
                "compiler_version",
                Value::String(self.compiler_version.clone()),
            ),
            ("confidence", Value::Number(self.confidence)),
            ("diagnostics_after", after),
            ("diagnostics_before", before),
            ("diagnostics_introduced", introduced),
            ("inverse_operation", inverse),
            ("reason", Value::String(self.reason.clone())),
            (
                "rollback_state",
                Value::String(self.rollback_state.as_str().to_string()),
            ),
            ("schema", Value::String(self.schema.clone())),
            ("stage", Value::String(self.stage.as_str().to_string())),
            ("test_outcomes", self.test_outcomes.to_value()),
            ("tests_executed", str_array(&self.tests_executed)),
            ("tier", Value::String(self.tier.clone())),
            (
                "timestamp_epoch",
                Value::Number(self.timestamp_epoch as f64),
            ),
            ("trigger", Value::String(self.trigger.clone())),
            ("tx_id", Value::String(self.tx_id.clone())),
            (
                "user_approval_status",
                Value::String(self.user_approval_status.as_str().to_string()),
            ),
        ])
    }

    /// Serializes to one compact deterministic JSON line suitable for `audit.jsonl`.
    #[must_use]
    pub fn to_jsonl_line(&self) -> String {
        to_canonical_json(&self.to_value())
    }

    /// Parses an `AuditRecordV1` from a JSON value, checking schema and closed enums.
    #[must_use]
    pub fn from_value(v: &Value) -> Option<Self> {
        let schema = v.get("schema")?.as_str()?.to_string();
        if schema != AUDIT_SCHEMA_V1 {
            return None;
        }
        let changes = v
            .get("changes")?
            .as_array()?
            .iter()
            .map(FileChange::from_value)
            .collect::<Option<Vec<_>>>()?;
        let diagnostics_before = v
            .get("diagnostics_before")?
            .as_array()?
            .iter()
            .map(DiagBrief::from_value)
            .collect::<Option<Vec<_>>>()?;
        let diagnostics_after = v
            .get("diagnostics_after")?
            .as_array()?
            .iter()
            .map(DiagBrief::from_value)
            .collect::<Option<Vec<_>>>()?;
        let diagnostics_introduced = v
            .get("diagnostics_introduced")?
            .as_array()?
            .iter()
            .map(DiagBrief::from_value)
            .collect::<Option<Vec<_>>>()?;
        let affected_symbols = v
            .get("affected_symbols")?
            .as_array()?
            .iter()
            .map(|item| item.as_str().map(ToString::to_string))
            .collect::<Option<Vec<_>>>()?;
        let tests_executed = v
            .get("tests_executed")?
            .as_array()?
            .iter()
            .map(|item| item.as_str().map(ToString::to_string))
            .collect::<Option<Vec<_>>>()?;
        let inverse_operation = match v.get("inverse_operation")? {
            Value::Null => None,
            other => Some(InverseOperation::from_value(other)?),
        };
        Some(Self {
            schema,
            tx_id: v.get("tx_id")?.as_str()?.to_string(),
            timestamp_epoch: v.get("timestamp_epoch")?.as_f64()? as u64,
            compiler_version: v.get("compiler_version")?.as_str()?.to_string(),
            trigger: v.get("trigger")?.as_str()?.to_string(),
            stage: RecoveryStage::parse(v.get("stage")?.as_str()?)?,
            tier: v.get("tier")?.as_str()?.to_string(),
            confidence: v.get("confidence")?.as_f64()?,
            reason: v.get("reason")?.as_str()?.to_string(),
            affected_symbols,
            changes,
            diagnostics_before,
            diagnostics_after,
            diagnostics_introduced,
            tests_executed,
            test_outcomes: TestOutcomeSummary::from_value(v.get("test_outcomes")?)?,
            user_approval_status: UserApprovalStatus::parse(
                v.get("user_approval_status")?.as_str()?,
            )?,
            inverse_operation,
            rollback_state: RollbackState::parse(v.get("rollback_state")?.as_str()?)?,
        })
    }

    /// Parses an `AuditRecordV1` from one JSONL line.
    #[must_use]
    pub fn from_jsonl_line(line: &str) -> Option<Self> {
        let v = Value::parse(line.trim()).ok()?;
        Self::from_value(&v)
    }
}

/// Produces a deterministic line-based unified diff between `before` and `after`
/// for `rel_path`.
#[must_use]
pub fn unified_diff(rel_path: &str, before: &str, after: &str) -> String {
    if before == after {
        return String::new();
    }
    let a_lines: Vec<&str> = split_lines_keep_ends(before);
    let b_lines: Vec<&str> = split_lines_keep_ends(after);
    // Find common prefix and common suffix lines for minimal deterministic hunk.
    let mut prefix = 0usize;
    while prefix < a_lines.len() && prefix < b_lines.len() && a_lines[prefix] == b_lines[prefix] {
        prefix += 1;
    }
    let mut suffix = 0usize;
    while prefix + suffix < a_lines.len()
        && prefix + suffix < b_lines.len()
        && a_lines[a_lines.len() - 1 - suffix] == b_lines[b_lines.len() - 1 - suffix]
    {
        suffix += 1;
    }
    let ctx_before = prefix.min(2);
    let ctx_after = suffix.min(2);
    let a_start = prefix - ctx_before;
    let a_end = (a_lines.len() - suffix + ctx_after).min(a_lines.len());
    let b_start = prefix - ctx_before;
    let b_end = (b_lines.len() - suffix + ctx_after).min(b_lines.len());
    let a_count = a_end - a_start;
    let b_count = b_end - b_start;
    let mut out = format!(
        "--- a/{rel_path}\n+++ b/{rel_path}\n@@ -{},{} +{},{} @@\n",
        a_start + 1,
        a_count,
        b_start + 1,
        b_count
    );
    for line in &a_lines[a_start..prefix] {
        out.push(' ');
        out.push_str(strip_eol(line));
        out.push('\n');
    }
    for line in &a_lines[prefix..a_lines.len() - suffix] {
        out.push('-');
        out.push_str(strip_eol(line));
        out.push('\n');
    }
    for line in &b_lines[prefix..b_lines.len() - suffix] {
        out.push('+');
        out.push_str(strip_eol(line));
        out.push('\n');
    }
    for line in &a_lines[a_lines.len() - suffix..a_end] {
        out.push(' ');
        out.push_str(strip_eol(line));
        out.push('\n');
    }
    out
}

fn split_lines_keep_ends(s: &str) -> Vec<&str> {
    if s.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut start = 0usize;
    let bytes = s.as_bytes();
    for (i, &b) in bytes.iter().enumerate() {
        if b == b'\n' {
            out.push(&s[start..=i]);
            start = i + 1;
        }
    }
    if start < s.len() {
        out.push(&s[start..]);
    }
    out
}

fn strip_eol(line: &str) -> &str {
    line.strip_suffix("\r\n")
        .or_else(|| line.strip_suffix('\n'))
        .unwrap_or(line)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closed_approval_enum_round_trips_all_six_variants() {
        let all = UserApprovalStatus::all_variants();
        let names: Vec<&str> = all.iter().map(|v| v.as_str()).collect();
        assert_eq!(
            names,
            vec![
                "proposal_only",
                "auto_t1_opt_in",
                "user_approved",
                "rejected",
                "blocked_t3",
                "blocked_adr0034",
            ]
        );
        for variant in all {
            assert_eq!(UserApprovalStatus::parse(variant.as_str()), Some(variant));
        }
        assert_eq!(UserApprovalStatus::parse("bogus"), None);
    }

    #[test]
    fn unified_diff_shows_inserted_closing_brace() {
        let before = "fn main() -> I32 {\n    1 + 2\n";
        let after = "fn main() -> I32 {\n    1 + 2\n}\n";
        let diff = unified_diff("src/main.nx", before, after);
        assert!(diff.contains("--- a/src/main.nx"));
        assert!(diff.contains("+++ b/src/main.nx"));
        assert!(diff.contains("+}"));
    }
}
