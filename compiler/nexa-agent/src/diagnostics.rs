//! Diagnostics & context-efficient diagnostic aggregation handlers
//! (`AGENT_API.md` §4.6, §5.1 #4; `RECOVERY_ENGINE.md` Stage C & D).
//! - `diag/check` (`nexa.agent.diagnostics/v1`)
//! - `diag/summary` (`nexa.agent.diagnostic_summary/v1`)

use std::collections::{BTreeMap, BTreeSet};

use nexa_diag::{Diagnostic, Fix, RepairTier, Severity, Stage};
use nexa_source::{FileId, SourceMap};

use crate::budget::{ArrayBudgetSpec, Budget, parse_cursor, truncate_json_array};
use crate::error::AgentError;
use crate::json::Json;
use crate::security::WorkspaceBoundary;
use crate::server::MethodOutput;
use crate::workspace::{
    LoadOptions, SpanDto, WorkspaceSnapshot, load_workspace_snapshot, parse_changed_files_param,
};

/// Schema constants for Step 4 diagnostic methods.
pub const DIAG_CHECK_SCHEMA_V1: &str = "nexa.agent.diagnostics/v1";
pub const DIAG_SUMMARY_SCHEMA_V1: &str = "nexa.agent.diagnostic_summary/v1";

/// Normalized diagnostic entry carrying its owning `SourceMap` lookup and path.
#[derive(Clone, Debug)]
pub struct CollectedDiag {
    pub diag: Diagnostic,
    pub file_path: Option<String>,
    pub span_dto: Option<SpanDto>,
    pub repair_tier: &'static str,
    pub auto_applicable: bool,
}

/// Collects, normalizes, and deterministically sorts all lex/parse/sema/NIDL
/// diagnostics from a [`WorkspaceSnapshot`].
#[must_use]
pub fn collect_snapshot_diagnostics(snap: &WorkspaceSnapshot) -> Vec<CollectedDiag> {
    let mut out: Vec<CollectedDiag> = Vec::new();

    // 1. Parse diagnostics from `nexa-parser`.
    for d in snap.parse_diagnostics.as_slice() {
        out.push(normalize_diag(d, &snap.source_map, snap));
    }

    // 2. Semantic diagnostics from `nexa-sema`.
    if let Some(analysis) = &snap.analysis {
        for d in analysis.diagnostics.as_slice() {
            out.push(normalize_diag(d, &snap.source_map, snap));
        }
    }

    // 3. NIDL diagnostics from `.nidl` files.
    for (rel, loaded) in &snap.nidl_files {
        if !loaded.is_ok() {
            for d in &loaded.diagnostics {
                if d.severity == nexa_nidl::ast::Severity::Error {
                    let tier = infer_repair_tier(d.code, &[]);
                    out.push(CollectedDiag {
                        diag: Diagnostic::error_without_span(
                            d.code,
                            Stage::Parse,
                            format!("{rel}: {}", d.message),
                        ),
                        file_path: Some(rel.clone()),
                        span_dto: Some(SpanDto {
                            file_id: 0,
                            path: rel.clone(),
                            start_byte: 0,
                            end_byte: 0,
                            line: d.line.max(1),
                            column: d.column.max(1),
                            end_line: d.line.max(1),
                            end_column: d.column.max(1),
                        }),
                        repair_tier: tier.as_str(),
                        auto_applicable: matches!(tier, RepairTier::T0 | RepairTier::T1),
                    });
                }
            }
        }
    }

    // Deterministic ordering: severity (error < warning < info), path, start_byte, code, message.
    out.sort_by(|a, b| {
        let sa = severity_rank(a.diag.severity);
        let sb = severity_rank(b.diag.severity);
        sa.cmp(&sb)
            .then_with(|| a.file_path.cmp(&b.file_path))
            .then_with(|| {
                let ba = a.span_dto.as_ref().map_or(0, |s| s.start_byte);
                let bb = b.span_dto.as_ref().map_or(0, |s| s.start_byte);
                ba.cmp(&bb)
            })
            .then_with(|| a.diag.code.cmp(&b.diag.code))
            .then_with(|| a.diag.message.cmp(&b.diag.message))
    });
    out
}

/// Normalizes a `nexa_diag::Diagnostic` into a [`CollectedDiag`].
#[must_use]
pub fn normalize_diag(
    d: &Diagnostic,
    source_map: &SourceMap,
    snap: &WorkspaceSnapshot,
) -> CollectedDiag {
    let (file_path, span_dto) = match d.primary_span {
        Some(sp) => {
            let dto = span_to_dto(sp.file, sp.start.0, sp.end.0, source_map, snap);
            (Some(dto.path.clone()), Some(dto))
        }
        None => (None, None),
    };
    let tier = infer_repair_tier(&d.code, &d.fixes);
    let auto_applicable = matches!(tier, RepairTier::T0 | RepairTier::T1)
        && d.fixes
            .iter()
            .any(|f| matches!(f.repair_tier, RepairTier::T0 | RepairTier::T1));
    CollectedDiag {
        diag: d.clone(),
        file_path,
        span_dto,
        repair_tier: tier.as_str(),
        auto_applicable,
    }
}

/// Converts a raw `nexa_source::Span` into a canonical UTF-8 byte/scalar-column [`SpanDto`].
#[must_use]
pub fn span_to_dto(
    file_id: FileId,
    start_byte: u32,
    end_byte: u32,
    source_map: &SourceMap,
    snap: &WorkspaceSnapshot,
) -> SpanDto {
    let rel_path = snap
        .file_by_id(file_id)
        .map(|f| f.rel_path.clone())
        .unwrap_or_else(|| {
            source_map
                .get(file_id)
                .map(|f| f.path().to_string_lossy().replace('\\', "/"))
                .unwrap_or_else(|| "<unknown>".to_string())
        });
    if let Some(sf) = source_map.get(file_id) {
        let slc = sf.line_column(start_byte);
        let elc = sf.line_column(end_byte);
        SpanDto {
            file_id: file_id.0,
            path: rel_path,
            start_byte,
            end_byte,
            line: slc.line,
            column: slc.column,
            end_line: elc.line,
            end_column: elc.column,
        }
    } else {
        SpanDto {
            file_id: file_id.0,
            path: rel_path,
            start_byte,
            end_byte,
            line: 1,
            column: 1,
            end_line: 1,
            end_column: 1,
        }
    }
}

/// Infers canonical ADR-0034 / `RECOVERY_ENGINE.md` repair tier (`T0`..`T3`).
#[must_use]
pub fn infer_repair_tier(code: &str, fixes: &[Fix]) -> RepairTier {
    if let Some(f) = fixes.first() {
        return f.repair_tier;
    }
    // T3 security/auth/crypto/unsafe/FFI/ownership gates.
    if matches!(
        code,
        "E0502" | "E0601" | "E0603" | "E0701" | "E0702" | "E0801" | "E0920" | "E0921" | "E0922"
    ) {
        return RepairTier::T3;
    }
    // T2 type/borrow/move/semantic edits.
    if code.starts_with("E02") || code.starts_with("E03") || code.starts_with("E04") {
        return RepairTier::T2;
    }
    // T1 mechanical deterministic syntax/import fixes when parser/import code.
    if code.starts_with("E01") || code.starts_with("P0") {
        return RepairTier::T1;
    }
    RepairTier::T0
}

/// Serializes a [`CollectedDiag`] preserving `nexa-diag` `schema_version: 1` fields verbatim.
#[must_use]
pub fn collected_diag_to_json(entry: &CollectedDiag, source_map: &SourceMap) -> Json {
    let d = &entry.diag;
    let labels: Vec<Json> = d
        .secondary_labels
        .iter()
        .map(|lbl| {
            let sp = lbl.span;
            let dto = if let Some(sf) = source_map.get(sp.file) {
                let slc = sf.line_column(sp.start.0);
                let elc = sf.line_column(sp.end.0);
                SpanDto {
                    file_id: sp.file.0,
                    path: sf.path().to_string_lossy().replace('\\', "/"),
                    start_byte: sp.start.0,
                    end_byte: sp.end.0,
                    line: slc.line,
                    column: slc.column,
                    end_line: elc.line,
                    end_column: elc.column,
                }
            } else {
                SpanDto {
                    file_id: sp.file.0,
                    path: entry
                        .file_path
                        .clone()
                        .unwrap_or_else(|| "<unknown>".to_string()),
                    start_byte: sp.start.0,
                    end_byte: sp.end.0,
                    line: 1,
                    column: 1,
                    end_line: 1,
                    end_column: 1,
                }
            };
            Json::object([
                ("message", Json::str(lbl.message.as_str())),
                ("span", dto.to_json()),
            ])
        })
        .collect();

    let fixes: Vec<Json> = d
        .fixes
        .iter()
        .map(|f| {
            Json::object([
                (
                    "auto_applicable",
                    Json::bool(matches!(f.repair_tier, RepairTier::T0 | RepairTier::T1)),
                ),
                ("id", Json::str(f.id.as_str())),
                ("replacement", Json::str(f.replacement.as_str())),
                ("repair_tier", Json::str(f.repair_tier.as_str())),
                ("span_start_byte", Json::uint(f.span.start.0 as u64)),
                ("span_end_byte", Json::uint(f.span.end.0 as u64)),
                ("summary", Json::str(f.summary.as_str())),
                ("tier", Json::str(f.repair_tier.as_str())),
            ])
        })
        .collect();

    Json::object([
        ("auto_applicable", Json::bool(entry.auto_applicable)),
        ("code", Json::str(d.code.as_str())),
        (
            "file_path",
            entry.file_path.as_deref().map_or(Json::Null, Json::str),
        ),
        ("fixes", Json::Array(fixes)),
        ("labels", Json::Array(labels)),
        ("message", Json::str(d.message.as_str())),
        (
            "notes",
            Json::Array(d.notes.iter().map(|n| Json::str(n.as_str())).collect()),
        ),
        ("repair_tier", Json::str(entry.repair_tier)),
        ("schema_version", Json::uint(d.schema_version as u64)),
        ("severity", Json::str(d.severity.as_str())),
        ("stage", Json::str(d.stage.as_str())),
        (
            "span",
            entry.span_dto.as_ref().map_or(Json::Null, SpanDto::to_json),
        ),
    ])
}

/// `diag/check` (`nexa.agent.diagnostics/v1`, `AGENT_API.md` §4.6).
pub fn handle_diag_check(
    boundary: &WorkspaceBoundary,
    params: &BTreeMap<String, Json>,
    budget: Budget,
) -> Result<MethodOutput, AgentError> {
    let mut opts = LoadOptions::standard();
    if let Some(sf) = opt_str(params, "single_file")? {
        opts.path = Some(sf);
    } else {
        opts.path = opt_str(params, "path")?;
    }
    opts.surface = opt_str(params, "surface")?;
    opts.features = opt_str_vec(params, "features")?;
    opts.changed_files = parse_changed_files_param(boundary, params.get("changed_files"))?;
    opts.run_sema = true;

    let scope_path = opt_str(params, "scope_path")?;
    let min_sev = parse_min_severity(opt_str(params, "min_severity")?.as_deref())?;
    let cursor_str = opt_str(params, "cursor")?;
    let explicit_limit = opt_u32(params, "limit")?;

    let snap = load_workspace_snapshot(boundary, &opts)?;
    let all_diags = collect_snapshot_diagnostics(&snap);

    let mut error_count: u32 = 0;
    let mut warning_count: u32 = 0;
    let mut info_count: u32 = 0;
    let mut filtered: Vec<Json> = Vec::new();

    for entry in &all_diags {
        if !matches_diag_scope(entry, scope_path.as_deref()) {
            continue;
        }
        match entry.diag.severity {
            Severity::Error => error_count += 1,
            Severity::Warning => warning_count += 1,
            Severity::Info => info_count += 1,
        }
        if severity_rank(entry.diag.severity) <= severity_rank(min_sev) {
            filtered.push(collected_diag_to_json(entry, &snap.source_map));
        }
    }

    // Stage D build_state (`RECOVERY_ENGINE.md`).
    let build_state = if error_count == 0 {
        "COMPLETE"
    } else if !snap.files.is_empty() {
        "DEGRADED"
    } else {
        "FAILED"
    };

    // Stage C affected vs isolated modules.
    let affected_set: BTreeSet<String> = snap
        .files
        .iter()
        .filter(|f| matches_path_scope(&f.rel_path, scope_path.as_deref()))
        .map(|f| {
            if f.module_path.is_empty() {
                f.rel_path.clone()
            } else {
                f.module_path.clone()
            }
        })
        .collect();
    let error_modules: BTreeSet<String> = all_diags
        .iter()
        .filter(|d| d.diag.severity == Severity::Error)
        .filter_map(|d| d.file_path.clone())
        .collect();
    let affected_json = Json::object([
        (
            "checked",
            Json::Array(affected_set.iter().map(|m| Json::str(m.as_str())).collect()),
        ),
        (
            "isolated_or_errored",
            Json::Array(
                error_modules
                    .iter()
                    .map(|m| Json::str(m.as_str()))
                    .collect(),
            ),
        ),
        ("skipped", Json::Array(vec![])),
    ]);

    let scope_key = format!("diag/check:{}:{:?}", snap.workspace_digest, scope_path);
    let cursor_offset = match &cursor_str {
        Some(c) => parse_cursor(c, &scope_key).map_err(AgentError::invalid_params)?,
        None => 0,
    };
    let item_limit = budget.effective_item_limit(explicit_limit.map_or(100, |n| n as usize), 512);
    let (kept_diags, trunc) = truncate_json_array(
        filtered,
        ArrayBudgetSpec {
            item_limit,
            cursor_offset,
            cursor_scope: &scope_key,
            max_bytes: budget.effective_max_bytes(),
            envelope_overhead_bytes: 512,
            base_data_overhead_bytes: 256,
            refinement_hint: "use diag/summary to aggregate diagnostics by code, or pass scope_path",
        },
    );

    let data = Json::object([
        ("affected_modules", affected_json),
        ("build_state", Json::str(build_state)),
        ("diagnostics", Json::Array(kept_diags)),
        ("error_count", Json::uint(error_count as u64)),
        ("has_overlay", Json::bool(snap.has_overlay)),
        ("info_count", Json::uint(info_count as u64)),
        ("returned_count", Json::uint(trunc.returned_count as u64)),
        ("schema_version", Json::uint(1)),
        ("total_available", Json::uint(trunc.total_available as u64)),
        ("truncated", Json::bool(trunc.truncated)),
        ("warning_count", Json::uint(warning_count as u64)),
    ]);

    Ok(MethodOutput {
        schema: DIAG_CHECK_SCHEMA_V1,
        data,
        snapshot: snap.snapshot_meta(&scope_key),
        truncation: Some(trunc),
    })
}

/// `diag/summary` (`nexa.agent.diagnostic_summary/v1`, `AGENT_API.md` §5.1 #4).
pub fn handle_diag_summary(
    boundary: &WorkspaceBoundary,
    params: &BTreeMap<String, Json>,
    budget: Budget,
) -> Result<MethodOutput, AgentError> {
    let mut opts = LoadOptions::standard();
    if let Some(sf) = opt_str(params, "single_file")? {
        opts.path = Some(sf);
    } else {
        opts.path = opt_str(params, "path")?;
    }
    opts.surface = opt_str(params, "surface")?;
    opts.features = opt_str_vec(params, "features")?;
    opts.changed_files = parse_changed_files_param(boundary, params.get("changed_files"))?;
    opts.run_sema = true;

    let scope_path = opt_str(params, "scope_path")?;
    let min_sev = parse_min_severity(opt_str(params, "min_severity")?.as_deref())?;
    let max_samples = opt_u32(params, "max_samples_per_code")?
        .unwrap_or(2)
        .clamp(1, 10) as usize;

    let snap = load_workspace_snapshot(boundary, &opts)?;
    let all_diags = collect_snapshot_diagnostics(&snap);

    let mut error_count: u32 = 0;
    let mut warning_count: u32 = 0;
    let mut info_count: u32 = 0;

    struct Group {
        code: String,
        severity: Severity,
        stage: Stage,
        repair_tier: &'static str,
        count: u32,
        samples: Vec<Json>,
    }

    let mut groups: BTreeMap<(u8, String, String), Group> = BTreeMap::new();
    for entry in &all_diags {
        if !matches_diag_scope(entry, scope_path.as_deref()) {
            continue;
        }
        match entry.diag.severity {
            Severity::Error => error_count += 1,
            Severity::Warning => warning_count += 1,
            Severity::Info => info_count += 1,
        }
        if severity_rank(entry.diag.severity) <= severity_rank(min_sev) {
            let key = (
                severity_rank(entry.diag.severity),
                entry.diag.code.clone(),
                entry.diag.stage.as_str().to_string(),
            );
            let g = groups.entry(key).or_insert_with(|| Group {
                code: entry.diag.code.clone(),
                severity: entry.diag.severity,
                stage: entry.diag.stage,
                repair_tier: entry.repair_tier,
                count: 0,
                samples: Vec::new(),
            });
            g.count += 1;
            if g.samples.len() < max_samples {
                g.samples.push(Json::object([
                    ("message", Json::str(entry.diag.message.as_str())),
                    ("repair_tier", Json::str(entry.repair_tier)),
                    ("severity", Json::str(entry.diag.severity.as_str())),
                    ("stage", Json::str(entry.diag.stage.as_str())),
                    (
                        "span",
                        entry.span_dto.as_ref().map_or(Json::Null, SpanDto::to_json),
                    ),
                ]));
            }
        }
    }

    let total_groups = groups.len();
    let group_dtos: Vec<Json> = groups
        .into_values()
        .map(|g| {
            Json::object([
                ("code", Json::str(g.code.as_str())),
                ("count", Json::uint(g.count as u64)),
                ("repair_tier", Json::str(g.repair_tier)),
                ("samples", Json::Array(g.samples)),
                ("severity", Json::str(g.severity.as_str())),
                ("stage", Json::str(g.stage.as_str())),
            ])
        })
        .collect();

    let scope_key = format!("diag/summary:{}:{:?}", snap.workspace_digest, scope_path);
    let item_limit = budget.effective_item_limit(100, 256);
    let (kept_groups, trunc) = truncate_json_array(
        group_dtos,
        ArrayBudgetSpec {
            item_limit,
            cursor_offset: 0,
            cursor_scope: &scope_key,
            max_bytes: budget.effective_max_bytes(),
            envelope_overhead_bytes: 512,
            base_data_overhead_bytes: 256,
            refinement_hint: "pass scope_path or min_severity to narrow diagnostic summary",
        },
    );

    let build_state = if error_count == 0 {
        "COMPLETE"
    } else if !snap.files.is_empty() {
        "DEGRADED"
    } else {
        "FAILED"
    };

    let data = Json::object([
        ("build_state", Json::str(build_state)),
        ("error_count", Json::uint(error_count as u64)),
        ("groups", Json::Array(kept_groups)),
        ("info_count", Json::uint(info_count as u64)),
        ("max_samples_per_code", Json::uint(max_samples as u64)),
        ("returned_count", Json::uint(trunc.returned_count as u64)),
        ("schema_version", Json::uint(1)),
        ("total_available", Json::uint(total_groups as u64)),
        ("total_groups", Json::uint(total_groups as u64)),
        (
            "total_diagnostics",
            Json::uint((error_count + warning_count + info_count) as u64),
        ),
        ("truncated", Json::bool(trunc.truncated)),
        ("warning_count", Json::uint(warning_count as u64)),
    ]);

    Ok(MethodOutput {
        schema: DIAG_SUMMARY_SCHEMA_V1,
        data,
        snapshot: snap.snapshot_meta(&scope_key),
        truncation: Some(trunc),
    })
}

const fn severity_rank(s: Severity) -> u8 {
    match s {
        Severity::Error => 0,
        Severity::Warning => 1,
        Severity::Info => 2,
    }
}

fn parse_min_severity(raw: Option<&str>) -> Result<Severity, AgentError> {
    match raw {
        None | Some("info" | "all") => Ok(Severity::Info),
        Some("error") => Ok(Severity::Error),
        Some("warning") => Ok(Severity::Warning),
        Some(other) => Err(AgentError::invalid_params(format!(
            "invalid `min_severity` `{other}` (expected `error`, `warning`, or `info`)"
        ))),
    }
}

fn matches_diag_scope(entry: &CollectedDiag, scope_path: Option<&str>) -> bool {
    let Some(scope) = scope_path else {
        return true;
    };
    match &entry.file_path {
        Some(fp) => matches_path_scope(fp, Some(scope)),
        None => true,
    }
}

fn matches_path_scope(file_path: &str, scope_path: Option<&str>) -> bool {
    let Some(scope) = scope_path else {
        return true;
    };
    let norm = scope.replace('\\', "/");
    let norm = norm.trim_start_matches("./").trim_end_matches('/');
    if norm.is_empty() || norm == "." {
        return true;
    }
    file_path == norm
        || file_path.starts_with(&format!("{norm}/"))
        || file_path.trim_end_matches(".nx") == norm.trim_end_matches(".nx")
        || file_path.starts_with(&format!("{}/", norm.trim_end_matches(".nx")))
}

fn opt_str(params: &BTreeMap<String, Json>, key: &str) -> Result<Option<String>, AgentError> {
    match params.get(key) {
        None | Some(Json::Null) => Ok(None),
        Some(Json::Str(s)) => Ok(Some(s.clone())),
        Some(_) => Err(AgentError::invalid_params(format!(
            "`{key}` must be a string when present"
        ))),
    }
}

fn opt_u32(params: &BTreeMap<String, Json>, key: &str) -> Result<Option<u32>, AgentError> {
    match params.get(key) {
        None | Some(Json::Null) => Ok(None),
        Some(v) => {
            let n = v.as_u64().ok_or_else(|| {
                AgentError::invalid_params(format!("`{key}` must be a non-negative integer"))
            })?;
            u32::try_from(n)
                .map(Some)
                .map_err(|_| AgentError::invalid_params(format!("`{key}` exceeds u32 range")))
        }
    }
}

fn opt_str_vec(params: &BTreeMap<String, Json>, key: &str) -> Result<Vec<String>, AgentError> {
    match params.get(key) {
        None | Some(Json::Null) => Ok(Vec::new()),
        Some(Json::Array(arr)) => {
            let mut out = Vec::with_capacity(arr.len());
            for v in arr {
                let s = v.as_str().ok_or_else(|| {
                    AgentError::invalid_params(format!("`{key}` elements must be strings"))
                })?;
                out.push(s.to_string());
            }
            Ok(out)
        }
        Some(Json::Str(s)) => Ok(vec![s.clone()]),
        Some(_) => Err(AgentError::invalid_params(format!(
            "`{key}` must be a string or array of strings"
        ))),
    }
}
