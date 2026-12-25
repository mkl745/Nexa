//! NACR Stage D: closed 4-state partial build model (`nexa.nacr.build_state/v1`,
//! `RECOVERY_ENGINE.md §5`, `ADR-0031`, `ADR-0043`).
//!
//! Normative anti-misrepresentation & CAS-isolation invariants:
//! 1. Closed 4-state enum: `COMPLETE | DEGRADED | PREVIEW_ONLY | FAILED`.
//! 2. `release_eligible == (build_state == COMPLETE)` — enforced at construction and
//!    checked by [`assert_release_eligible`].
//! 3. Production artifacts and production [`Cas`] writes are strictly forbidden for
//!    `DEGRADED`, `PREVIEW_ONLY`, and `FAILED` ([`assert_production_cas_write_allowed`],
//!    [`GuardedCas`]).
//! 4. Partial metadata persists strictly under `.nexa/partial/manifest.json` with
//!    `"schema": "nexa.nacr.build_state/v1"`, `"build_state"`, `"release_eligible": false`,
//!    and `"diagnostic_summary"`; `COMPLETE` builds never write `.nexa/partial/`.
//! 5. [`clean_partial_dir`] removes `.nexa/partial/` without touching source files or
//!    `.nexa/agent-tx/`.

use std::collections::BTreeMap;
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};

use crate::cas::{CachePaths, Cas};
use crate::codes;
use crate::manifest::BuildError;
use crate::system::SystemOptions;

/// Normative schema identifier for build state reports and partial manifests.
pub const BUILD_STATE_SCHEMA_V1: &str = "nexa.nacr.build_state/v1";

/// Workspace-relative directory for isolated partial build metadata (never production).
pub const PARTIAL_DIR_REL: &str = ".nexa/partial";

/// Workspace-relative path for isolated partial build manifest.
pub const PARTIAL_MANIFEST_REL: &str = ".nexa/partial/manifest.json";

/// Closed 4-state build state required by `RECOVERY_ENGINE.md §5` and `ADR-0043`.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum BuildState {
    /// Zero errors across all required targets/modules; verified MIR & codegen complete.
    Complete,
    /// One or more modules/targets failed while independent modules/targets completed under
    /// `--keep-going` or `--repair=suggest`. Never release-eligible; never writes production CAS.
    Degraded,
    /// Partial preview permitted under `nexa preview --allow-partial` with labeled
    /// `provenance.incomplete = true` and `STATIC ANALYSIS` / `SIMULATED PREVIEW` badge (`ADR-0031`).
    PreviewOnly,
    /// Fatal manifest/build-graph/cycle/codegen/root failure with no usable output.
    Failed,
}

impl BuildState {
    /// Exact wire representation (`"COMPLETE"`, `"DEGRADED"`, `"PREVIEW_ONLY"`, `"FAILED"`).
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Complete => "COMPLETE",
            Self::Degraded => "DEGRADED",
            Self::PreviewOnly => "PREVIEW_ONLY",
            Self::Failed => "FAILED",
        }
    }

    /// Strictly parses one of the four normative state strings (never silently coerces).
    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "COMPLETE" => Some(Self::Complete),
            "DEGRADED" => Some(Self::Degraded),
            "PREVIEW_ONLY" => Some(Self::PreviewOnly),
            "FAILED" => Some(Self::Failed),
            _ => None,
        }
    }

    /// Hard invariant: `release_eligible` is `true` **if and only if** `self == Complete`.
    #[must_use]
    pub const fn release_eligible(self) -> bool {
        matches!(self, Self::Complete)
    }

    /// Hard invariant: production CAS writes are permitted **only** for `Complete`.
    #[must_use]
    pub const fn may_write_production_cas(self) -> bool {
        matches!(self, Self::Complete)
    }

    /// Hard invariant: production artifacts may be emitted **only** for `Complete`.
    #[must_use]
    pub const fn may_emit_production_artifact(self) -> bool {
        matches!(self, Self::Complete)
    }

    /// CLI exit code for `nexa build` (`0` ONLY for `Complete`, `1` for all non-`Complete`).
    #[must_use]
    pub const fn build_exit_code(self) -> i32 {
        match self {
            Self::Complete => 0,
            Self::Degraded | Self::PreviewOnly | Self::Failed => 1,
        }
    }
}

/// Concise diagnostic summary embedded in `nexa.nacr.build_state/v1` manifests.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct DiagnosticSummary {
    /// Total error diagnostics observed across all units.
    pub error_count: usize,
    /// Total warning diagnostics observed across all units.
    pub warning_count: usize,
    /// Units (packages, modules, or components) that failed diagnostics.
    pub failed_units: Vec<String>,
    /// Units skipped due to an upstream failed dependency.
    pub skipped_units: Vec<String>,
}

/// Structured Stage D report (`nexa.nacr.build_state/v1`).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BuildStateReport {
    /// Schema version (`"nexa.nacr.build_state/v1"`).
    pub schema: String,
    /// Closed 4-state build state.
    pub build_state: BuildState,
    /// Strictly `build_state.release_eligible()` (`true` iff `COMPLETE`).
    pub release_eligible: bool,
    /// Command that produced this report (`"build"`, `"check"`, `"preview"`, `"repair"`).
    pub command: String,
    /// Whether partial mode (`--keep-going` / `--allow-partial`) was explicitly requested.
    pub partial_mode: bool,
    /// Summary counts and failed/skipped unit lists.
    pub diagnostic_summary: DiagnosticSummary,
    /// Units that completed cleanly.
    pub completed_units: Vec<String>,
    /// Units that failed with preserved diagnostics.
    pub failed_units: Vec<String>,
    /// Explicit blast-radius map: `unit_id -> [failed_dependency_ids]` (`RECOVERY_ENGINE.md §4.1.2`).
    pub skipped_due_to: BTreeMap<String, Vec<String>>,
    /// Mandatory `ADR-0031` mode label for `PREVIEW_ONLY` (`"STATIC ANALYSIS"` / `"SIMULATED PREVIEW"`).
    pub preview_badge: Option<String>,
    /// `true` whenever `build_state != BuildState::Complete` (`PREVIEW_ARCHITECTURE.md §4.4`).
    pub provenance_incomplete: bool,
}

impl BuildStateReport {
    /// Constructs a valid `nexa.nacr.build_state/v1` report while enforcing
    /// `release_eligible == (build_state == COMPLETE)` and `provenance_incomplete == (build_state != COMPLETE)`.
    #[must_use]
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        command: impl Into<String>,
        build_state: BuildState,
        partial_mode: bool,
        diagnostic_summary: DiagnosticSummary,
        completed_units: Vec<String>,
        failed_units: Vec<String>,
        skipped_due_to: BTreeMap<String, Vec<String>>,
        preview_badge: Option<String>,
    ) -> Self {
        let mut completed_units = completed_units;
        completed_units.sort();
        completed_units.dedup();
        let mut failed_units = failed_units;
        failed_units.sort();
        failed_units.dedup();
        Self {
            schema: BUILD_STATE_SCHEMA_V1.to_string(),
            build_state,
            release_eligible: build_state.release_eligible(),
            command: command.into(),
            partial_mode,
            diagnostic_summary,
            completed_units,
            failed_units,
            skipped_due_to,
            preview_badge,
            provenance_incomplete: build_state != BuildState::Complete,
        }
    }

    /// Serializes the report to deterministic canonical JSON (`nexa.nacr.build_state/v1`).
    #[must_use]
    pub fn to_json(&self) -> String {
        let mut out = String::new();
        out.push_str("{\n");
        out.push_str(&format!(
            "  \"build_state\": \"{}\",\n",
            self.build_state.as_str()
        ));
        out.push_str("  \"command\": ");
        push_json_str(&mut out, &self.command);
        out.push_str(",\n  \"completed_units\": ");
        push_json_str_array(&mut out, &self.completed_units, 2);
        out.push_str(",\n  \"diagnostic_summary\": {\n");
        out.push_str(&format!(
            "    \"error_count\": {},\n",
            self.diagnostic_summary.error_count
        ));
        out.push_str("    \"failed_units\": ");
        push_json_str_array(&mut out, &self.diagnostic_summary.failed_units, 4);
        out.push_str(",\n    \"skipped_units\": ");
        push_json_str_array(&mut out, &self.diagnostic_summary.skipped_units, 4);
        out.push_str(&format!(
            ",\n    \"warning_count\": {}\n  }},\n",
            self.diagnostic_summary.warning_count
        ));
        out.push_str("  \"failed_units\": ");
        push_json_str_array(&mut out, &self.failed_units, 2);
        out.push_str(&format!(",\n  \"partial_mode\": {},\n", self.partial_mode));
        out.push_str("  \"preview_badge\": ");
        match &self.preview_badge {
            Some(b) => push_json_str(&mut out, b),
            None => out.push_str("null"),
        }
        out.push_str(&format!(
            ",\n  \"provenance_incomplete\": {},\n",
            self.provenance_incomplete
        ));
        out.push_str(&format!(
            "  \"release_eligible\": {},\n",
            self.release_eligible
        ));
        out.push_str(&format!(
            "  \"schema\": \"{}\",\n",
            escape_json_str(&self.schema)
        ));
        out.push_str("  \"skipped_due_to\": {");
        if self.skipped_due_to.is_empty() {
            out.push_str("}\n}\n");
        } else {
            out.push('\n');
            let count = self.skipped_due_to.len();
            for (idx, (unit, deps)) in self.skipped_due_to.iter().enumerate() {
                out.push_str("    ");
                push_json_str(&mut out, unit);
                out.push_str(": ");
                push_json_str_array(&mut out, deps, 4);
                if idx + 1 < count {
                    out.push(',');
                }
                out.push('\n');
            }
            out.push_str("  }\n}\n");
        }
        out
    }

    /// Parses a `nexa.nacr.build_state/v1` JSON document and verifies anti-misrepresentation
    /// invariants (`release_eligible == (build_state == COMPLETE)`).
    ///
    /// # Errors
    /// Returns `E0850` on malformed JSON, unsupported schema/state, or invariant violation.
    pub fn from_json(text: &str) -> Result<Self, BuildError> {
        let val = nexa_http::Value::parse(text).map_err(|e| {
            BuildError::plain(codes::E0850, format!("invalid build_state JSON: {e}"), None)
        })?;
        let schema = val
            .get("schema")
            .and_then(nexa_http::Value::as_str)
            .ok_or_else(|| {
                BuildError::plain(codes::E0850, "missing `schema` in build_state JSON", None)
            })?
            .to_string();
        if schema != BUILD_STATE_SCHEMA_V1 {
            return Err(BuildError::plain(
                codes::E0850,
                format!(
                    "unsupported build_state schema `{schema}` (expected `{BUILD_STATE_SCHEMA_V1}`)"
                ),
                None,
            ));
        }
        let state_str = val
            .get("build_state")
            .and_then(nexa_http::Value::as_str)
            .ok_or_else(|| BuildError::plain(codes::E0850, "missing `build_state` field", None))?;
        let build_state = BuildState::parse(state_str).ok_or_else(|| {
            BuildError::plain(
                codes::E0850,
                format!("invalid build_state `{state_str}`"),
                None,
            )
        })?;
        let release_eligible = val
            .get("release_eligible")
            .and_then(nexa_http::Value::as_bool)
            .ok_or_else(|| {
                BuildError::plain(codes::E0850, "missing `release_eligible` boolean", None)
            })?;
        if release_eligible != build_state.release_eligible() {
            return Err(BuildError::plain(
                codes::E0850,
                format!(
                    "anti-misrepresentation violation: build_state `{}` cannot have release_eligible={release_eligible}",
                    build_state.as_str()
                ),
                None,
            ));
        }
        let command = val
            .get("command")
            .and_then(nexa_http::Value::as_str)
            .unwrap_or("build")
            .to_string();
        let partial_mode = val
            .get("partial_mode")
            .and_then(nexa_http::Value::as_bool)
            .unwrap_or(false);
        let provenance_incomplete = val
            .get("provenance_incomplete")
            .and_then(nexa_http::Value::as_bool)
            .unwrap_or(build_state != BuildState::Complete);
        let preview_badge = val
            .get("preview_badge")
            .and_then(nexa_http::Value::as_str)
            .map(str::to_string);
        let str_vec = |v: Option<&nexa_http::Value>| -> Vec<String> {
            v.and_then(nexa_http::Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(nexa_http::Value::as_str)
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default()
        };
        let completed_units = str_vec(val.get("completed_units"));
        let failed_units = str_vec(val.get("failed_units"));
        let skipped_due_to = val
            .get("skipped_due_to")
            .and_then(nexa_http::Value::as_object)
            .map(|pairs| {
                pairs
                    .iter()
                    .map(|(k, v)| (k.clone(), str_vec(Some(v))))
                    .collect()
            })
            .unwrap_or_default();
        let diag_obj = val.get("diagnostic_summary");
        let diagnostic_summary = match diag_obj {
            Some(d) => DiagnosticSummary {
                error_count: d
                    .get("error_count")
                    .and_then(nexa_http::Value::as_f64)
                    .unwrap_or(0.0)
                    .max(0.0) as usize,
                warning_count: d
                    .get("warning_count")
                    .and_then(nexa_http::Value::as_f64)
                    .unwrap_or(0.0)
                    .max(0.0) as usize,
                failed_units: str_vec(d.get("failed_units")),
                skipped_units: str_vec(d.get("skipped_units")),
            },
            None => DiagnosticSummary::default(),
        };
        Ok(Self {
            schema,
            build_state,
            release_eligible,
            command,
            partial_mode,
            diagnostic_summary,
            completed_units,
            failed_units,
            skipped_due_to,
            preview_badge,
            provenance_incomplete,
        })
    }
}

/// Enforces the hard anti-misrepresentation rule (`RECOVERY_ENGINE.md §5.2.1`):
/// ONLY `COMPLETE` with `release_eligible == true` may be released or emit production artifacts.
///
/// # Errors
/// Returns `E0850` for `DEGRADED`, `PREVIEW_ONLY`, `FAILED`, or any tampered `release_eligible`.
pub fn assert_release_eligible(report: &BuildStateReport) -> Result<(), BuildError> {
    if report.schema != BUILD_STATE_SCHEMA_V1 {
        return Err(BuildError::plain(
            codes::E0850,
            format!(
                "refusing release: unexpected build state schema `{}`",
                report.schema
            ),
            None,
        ));
    }
    if report.build_state != BuildState::Complete || !report.release_eligible {
        return Err(BuildError::plain(
            codes::E0850,
            format!(
                "refusing production release: build_state is `{}` (release_eligible={}); ONLY `COMPLETE` builds are release-eligible",
                report.build_state.as_str(),
                report.release_eligible
            ),
            None,
        ));
    }
    Ok(())
}

/// Enforces CAS isolation (`RECOVERY_ENGINE.md §5.2.2`): ONLY `COMPLETE` builds may
/// write to the production [`Cas`] cache.
///
/// # Errors
/// Returns `E0851` for `DEGRADED`, `PREVIEW_ONLY`, or `FAILED`.
pub fn assert_production_cas_write_allowed(state: BuildState) -> Result<(), BuildError> {
    if !state.may_write_production_cas() {
        return Err(BuildError::plain(
            codes::E0851,
            format!(
                "refusing production CAS write for non-COMPLETE build_state `{}`; partial metadata must remain isolated under `{PARTIAL_DIR_REL}`",
                state.as_str()
            ),
            None,
        ));
    }
    Ok(())
}

/// CAS wrapper that enforces Stage D CAS isolation (`RECOVERY_ENGINE.md §5.2.2`).
#[derive(Clone, Debug)]
pub struct GuardedCas {
    cas: Cas,
    state: BuildState,
}

impl GuardedCas {
    /// Opens a guarded production CAS bound to `state`.
    #[must_use]
    pub fn new(cas: Cas, state: BuildState) -> Self {
        Self { cas, state }
    }

    /// Opens a guarded production CAS at `root` bound to `state`.
    #[must_use]
    pub fn at(root: PathBuf, state: BuildState) -> Self {
        Self {
            cas: Cas::new(CachePaths::at(root)),
            state,
        }
    }

    /// Build state guard enforced by this CAS handle.
    #[must_use]
    pub const fn build_state(&self) -> BuildState {
        self.state
    }

    /// Stores `bytes` in the production CAS **only** when `build_state == Complete`.
    ///
    /// # Errors
    /// Returns `E0851` without touching the CAS directory when `state != Complete`.
    pub fn store_production_artifact(&self, bytes: &[u8]) -> Result<String, BuildError> {
        assert_production_cas_write_allowed(self.state)?;
        self.cas.store(bytes)
    }

    /// Read-only lookup (allowed for all states, never mutates CAS).
    ///
    /// # Errors
    /// Propagates `E0832` on corruption/I/O failure.
    pub fn load(&self, digest_hex: &str) -> Result<Option<Vec<u8>>, BuildError> {
        self.cas.load(digest_hex)
    }
}

/// Returns [`SystemOptions`] hardened for isolated / partial builds so production CAS
/// is NEVER mutated (`no_cache = true`).
#[must_use]
pub fn isolated_system_options(base: &SystemOptions) -> SystemOptions {
    let mut opts = base.clone();
    opts.no_cache = true;
    opts
}

/// Atomically writes a non-`COMPLETE` [`BuildStateReport`] strictly under
/// `<workspace_root>/.nexa/partial/manifest.json` (`RECOVERY_ENGINE.md §5.2.2–§5.2.3`).
///
/// # Errors
/// - Returns `E0850` if `report.build_state == BuildState::Complete` (a complete build must
///   not write a partial manifest) or if `report.release_eligible` is `true`.
/// - Returns `E0832` on I/O failure.
pub fn write_partial_manifest(
    workspace_root: &Path,
    report: &BuildStateReport,
) -> Result<PathBuf, BuildError> {
    if report.build_state == BuildState::Complete || report.release_eligible {
        return Err(BuildError::plain(
            codes::E0850,
            "refusing to write `.nexa/partial/manifest.json` for a `COMPLETE` or release-eligible build",
            Some(workspace_root),
        ));
    }
    if report.schema != BUILD_STATE_SCHEMA_V1 {
        return Err(BuildError::plain(
            codes::E0850,
            format!(
                "refusing to write partial manifest with schema `{}` (expected `{BUILD_STATE_SCHEMA_V1}`)",
                report.schema
            ),
            Some(workspace_root),
        ));
    }
    let partial_dir = workspace_root.join(".nexa").join("partial");
    fs::create_dir_all(&partial_dir).map_err(|e| {
        BuildError::plain(
            codes::E0832,
            format!(
                "cannot create partial metadata directory `{}`: {e}",
                partial_dir.display()
            ),
            Some(&partial_dir),
        )
    })?;
    let manifest_path = partial_dir.join("manifest.json");
    let tmp_path = partial_dir.join(format!(".manifest.json.tmp.{}", std::process::id()));
    let json = report.to_json();
    {
        let mut f = fs::File::create(&tmp_path).map_err(|e| {
            BuildError::plain(
                codes::E0832,
                format!("cannot create temp partial manifest: {e}"),
                Some(&tmp_path),
            )
        })?;
        f.write_all(json.as_bytes()).map_err(|e| {
            let _ = fs::remove_file(&tmp_path);
            BuildError::plain(
                codes::E0832,
                format!("cannot write temp partial manifest: {e}"),
                Some(&tmp_path),
            )
        })?;
        f.sync_all().ok();
    }
    fs::rename(&tmp_path, &manifest_path).map_err(|e| {
        let _ = fs::remove_file(&tmp_path);
        BuildError::plain(
            codes::E0832,
            format!("cannot atomically rename partial manifest: {e}"),
            Some(&manifest_path),
        )
    })?;
    Ok(manifest_path)
}

/// Reads `<workspace_root>/.nexa/partial/manifest.json` if present.
///
/// # Errors
/// Returns `E0832` on I/O failure or `E0850` on malformed/violating manifest.
pub fn read_partial_manifest(
    workspace_root: &Path,
) -> Result<Option<BuildStateReport>, BuildError> {
    let manifest_path = workspace_root
        .join(".nexa")
        .join("partial")
        .join("manifest.json");
    if !manifest_path.is_file() {
        return Ok(None);
    }
    let text = fs::read_to_string(&manifest_path).map_err(|e| {
        BuildError::plain(
            codes::E0832,
            format!("cannot read `{}`: {e}", manifest_path.display()),
            Some(&manifest_path),
        )
    })?;
    let report = BuildStateReport::from_json(&text)?;
    Ok(Some(report))
}

/// Removes `<workspace_root>/.nexa/partial/` cleanly (`RECOVERY_ENGINE.md §5.2.2`).
/// Never modifies user source files or `.nexa/agent-tx/`.
///
/// # Errors
/// Returns `E0832` if deletion fails.
pub fn clean_partial_dir(workspace_root: &Path) -> Result<bool, BuildError> {
    let partial_dir = workspace_root.join(".nexa").join("partial");
    if !partial_dir.exists() {
        return Ok(false);
    }
    fs::remove_dir_all(&partial_dir).map_err(|e| {
        BuildError::plain(
            codes::E0832,
            format!(
                "cannot remove partial directory `{}`: {e}",
                partial_dir.display()
            ),
            Some(&partial_dir),
        )
    })?;
    Ok(true)
}

fn escape_json_str(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

fn push_json_str(out: &mut String, s: &str) {
    out.push('"');
    out.push_str(&escape_json_str(s));
    out.push('"');
}

fn push_json_str_array(out: &mut String, items: &[String], indent: usize) {
    if items.is_empty() {
        out.push_str("[]");
        return;
    }
    out.push('[');
    for (i, item) in items.iter().enumerate() {
        if i > 0 {
            out.push_str(", ");
        }
        push_json_str(out, item);
    }
    let _ = indent;
    out.push(']');
}
