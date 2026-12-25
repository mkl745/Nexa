//! Context-efficient read-only frontend query handlers (`AGENT_API.md` §4.1–§4.5,
//! §5.1):
//! - `project/discover` (`nexa.agent.project/v1`)
//! - `project/symbols` (`nexa.agent.symbols/v1` and `view: "outline"` -> `nexa.agent.outline/v1`)
//! - `symbol/summary` (`nexa.agent.symbol_summary/v1`)
//! - `symbol/inspect` (`nexa.agent.symbol_inspect/v1` and `view: "api"` -> `nexa.agent.api_signatures/v1`)
//! - `type/inspect` (`nexa.agent.type_inspect/v1`)
//! - `source/range` (`nexa.agent.source_range/v1`)

use std::collections::{BTreeMap, BTreeSet};

use nexa_sema::model::{NominalKind, SemanticModel};
use nexa_sema::types::{BUILTIN_DEF_COUNT, Ty, TyId, TypeInterner};

use crate::budget::{
    ArrayBudgetSpec, Budget, parse_cursor, truncate_json_array, truncate_source_lines,
};
use crate::error::AgentError;
use crate::json::Json;
use crate::security::{WorkspaceBoundary, is_secret_path, redact_secrets_text};
use crate::server::MethodOutput;
use crate::workspace::{
    LoadOptions, SymbolEntry, WorkspaceSnapshot, find_def_info, find_trait_info,
    load_workspace_snapshot, matching_impls, nominal_kind_str, parse_changed_files_param,
    render_fn_sig_pro, render_sema_ty,
};

/// Schema constants for the 6 frontend query methods.
pub const PROJECT_SCHEMA_V1: &str = "nexa.agent.project/v1";
pub const SYMBOLS_SCHEMA_V1: &str = "nexa.agent.symbols/v1";
pub const OUTLINE_SCHEMA_V1: &str = "nexa.agent.outline/v1";
pub const SYMBOL_SUMMARY_SCHEMA_V1: &str = "nexa.agent.symbol_summary/v1";
pub const SYMBOL_INSPECT_SCHEMA_V1: &str = "nexa.agent.symbol_inspect/v1";
pub const API_SIGNATURES_SCHEMA_V1: &str = "nexa.agent.api_signatures/v1";
pub const TYPE_INSPECT_SCHEMA_V1: &str = "nexa.agent.type_inspect/v1";
pub const SOURCE_RANGE_SCHEMA_V1: &str = "nexa.agent.source_range/v1";

fn opt_str_param(params: &BTreeMap<String, Json>, key: &str) -> Result<Option<String>, AgentError> {
    match params.get(key) {
        None | Some(Json::Null) => Ok(None),
        Some(Json::Str(s)) => Ok(Some(s.clone())),
        Some(_) => Err(AgentError::invalid_params(format!(
            "`{key}` must be a string when present"
        ))),
    }
}

fn opt_bool_param(
    params: &BTreeMap<String, Json>,
    key: &str,
    default: bool,
) -> Result<bool, AgentError> {
    match params.get(key) {
        None | Some(Json::Null) => Ok(default),
        Some(Json::Bool(b)) => Ok(*b),
        Some(_) => Err(AgentError::invalid_params(format!(
            "`{key}` must be a boolean when present"
        ))),
    }
}

fn opt_u32_param(params: &BTreeMap<String, Json>, key: &str) -> Result<Option<u32>, AgentError> {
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

fn opt_str_vec_param(
    params: &BTreeMap<String, Json>,
    key: &str,
) -> Result<Vec<String>, AgentError> {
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

fn build_load_options(
    boundary: &WorkspaceBoundary,
    params: &BTreeMap<String, Json>,
    run_sema: bool,
) -> Result<LoadOptions, AgentError> {
    let path = opt_str_param(params, "path")?;
    let target = opt_str_param(params, "target")?;
    let features = opt_str_vec_param(params, "features")?;
    let surface = opt_str_param(params, "surface")?;
    let changed_files = parse_changed_files_param(boundary, params.get("changed_files"))?;
    Ok(LoadOptions {
        path,
        target,
        features,
        changed_files,
        run_sema,
        surface,
    })
}

fn matches_scope(file_path: &str, scope_path: Option<&str>) -> bool {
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

fn matches_kind(kind: &str, kind_filter: &[String]) -> bool {
    if kind_filter.is_empty() {
        return true;
    }
    kind_filter.iter().any(|k| k == kind)
}

fn matches_visibility(vis: &str, filter: Option<&str>) -> bool {
    match filter {
        None | Some("") | Some("all") => true,
        Some("pub" | "public") => vis == "pub",
        Some("private") => vis == "private",
        Some(_) => false,
    }
}

fn first_doc_line(doc: &Option<String>) -> Option<String> {
    doc.as_deref()
        .and_then(|d| d.lines().next())
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty())
}

/// `project/discover` (`nexa.agent.project/v1`, `AGENT_API.md` §4.1).
pub fn handle_project_discover(
    boundary: &WorkspaceBoundary,
    params: &BTreeMap<String, Json>,
    _budget: Budget,
) -> Result<MethodOutput, AgentError> {
    let opts = build_load_options(boundary, params, false)?;
    let snap = load_workspace_snapshot(boundary, &opts)?;

    let manifest_json = match &snap.manifest {
        Some(m) => Json::object([
            ("edition", Json::str(m.edition.as_str())),
            ("package", Json::str(m.package.as_str())),
            ("path", Json::str(m.path.as_str())),
            ("runtime_profile", Json::str(m.runtime_profile.as_str())),
            (
                "surfaces",
                Json::Array(m.surfaces.iter().map(|s| Json::str(s.as_str())).collect()),
            ),
            ("version", Json::str(m.version.as_str())),
        ]),
        None => Json::Null,
    };

    let targets_json = Json::Array(
        snap.targets
            .iter()
            .map(|t| {
                let rel_entry = boundary.rel_posix(&t.root_file);
                Json::object([
                    ("kind", Json::str(t.kind.as_str())),
                    ("name", Json::str(t.name.as_str())),
                    ("root_path", Json::str(rel_entry)),
                ])
            })
            .collect(),
    );

    let declared_set: BTreeSet<&str> = snap.declared_features.iter().map(String::as_str).collect();
    let features_json = Json::object([
        (
            "declared",
            Json::Array(declared_set.into_iter().map(Json::str).collect()),
        ),
        (
            "enabled",
            Json::Array(
                snap.enabled_features
                    .iter()
                    .map(|f| Json::str(f.as_str()))
                    .collect(),
            ),
        ),
    ]);

    let modules_json = Json::Array(
        snap.files
            .iter()
            .map(|f| {
                let line_count = f.content.lines().count();
                Json::object([
                    ("byte_length", Json::uint(f.content.len() as u64)),
                    ("file_id", Json::uint(f.file_id.0 as u64)),
                    ("line_count", Json::uint(line_count as u64)),
                    ("module_path", Json::str(f.module_path.as_str())),
                    ("path", Json::str(f.rel_path.as_str())),
                    ("sha256", Json::str(f.sha256.as_str())),
                    ("surface_hint", Json::str(f.surface_hint.as_str())),
                ])
            })
            .collect(),
    );

    let lockfile_json = if snap.manifest.is_some() {
        Json::object([
            (
                "drift",
                Json::Array(
                    snap.lockfile_drift
                        .iter()
                        .map(|d| Json::str(d.as_str()))
                        .collect(),
                ),
            ),
            ("in_sync", Json::bool(snap.lockfile_in_sync)),
            ("path", Json::str("nexa.lock")),
            ("present", Json::bool(snap.lockfile_present)),
        ])
    } else {
        Json::Null
    };

    let packages_json = match &snap.manifest {
        Some(m) => Json::Array(vec![Json::object([
            ("digest", Json::str(snap.workspace_digest.as_str())),
            ("edition", Json::str(m.edition.as_str())),
            ("name", Json::str(m.package.as_str())),
            ("version", Json::str(m.version.as_str())),
        ])]),
        None => Json::Array(vec![]),
    };

    let snap_meta = snap.snapshot_meta(&format!("project/discover:{}", snap.workspace_digest));
    let data = Json::object([
        ("features", features_json),
        ("has_overlay", Json::bool(snap.has_overlay)),
        (
            "input_fingerprint",
            Json::str(snap_meta.input_fingerprint.as_str()),
        ),
        ("lockfile", lockfile_json),
        ("manifest", manifest_json),
        ("mode", Json::str(snap.mode.as_str())),
        ("modules", modules_json),
        ("packages", packages_json),
        ("targets", targets_json),
        (
            "workspace_digest",
            Json::str(snap.workspace_digest.as_str()),
        ),
        ("workspace_root", Json::str(".")),
    ]);
    let _ = boundary;
    Ok(MethodOutput {
        schema: PROJECT_SCHEMA_V1,
        data,
        snapshot: snap_meta,
        truncation: None,
    })
}

/// `project/symbols` (`nexa.agent.symbols/v1` and `view: "outline"` -> `nexa.agent.outline/v1`,
/// `AGENT_API.md` §4.2, §5.1 #2).
pub fn handle_project_symbols(
    boundary: &WorkspaceBoundary,
    params: &BTreeMap<String, Json>,
    budget: Budget,
) -> Result<MethodOutput, AgentError> {
    let view = opt_str_param(params, "view")?.unwrap_or_else(|| "symbols".to_string());
    if view != "symbols" && view != "outline" {
        return Err(AgentError::invalid_params(format!(
            "unsupported `view` value `{view}` (expected `symbols` or `outline`)"
        )));
    }
    let scope_path = opt_str_param(params, "scope_path")?;
    let kind_filter = opt_str_vec_param(params, "kind_filter")?;
    let vis_filter = opt_str_param(params, "visibility")?;
    let cursor_str = opt_str_param(params, "cursor")?;
    let explicit_limit = opt_u32_param(params, "limit")?;

    let mut opts = build_load_options(boundary, params, false)?;
    if let Some(sp) = &scope_path
        && opts.path.is_none()
        && sp.ends_with(".nx")
    {
        opts.path = Some(sp.clone());
    }
    let snap = load_workspace_snapshot(boundary, &opts)?;

    if view == "outline" {
        return handle_symbols_outline(
            &snap,
            scope_path.as_deref(),
            &kind_filter,
            vis_filter.as_deref(),
            budget,
        );
    }

    let mut filtered: Vec<&SymbolEntry> = snap
        .symbols
        .iter()
        .filter(|s| {
            matches_scope(&s.file_path, scope_path.as_deref())
                && matches_kind(&s.kind, &kind_filter)
                && matches_visibility(&s.visibility, vis_filter.as_deref())
        })
        .collect();
    // Deterministically sorted by `(file_path, span.start_byte, name)` (AGENT_API.md §5.2 #1).
    filtered.sort_by(|a, b| {
        (&a.file_path, a.span.start_byte, &a.name, &a.symbol_id).cmp(&(
            &b.file_path,
            b.span.start_byte,
            &b.name,
            &b.symbol_id,
        ))
    });

    let scope_key = format!(
        "project/symbols:{}:{:?}:{:?}:{:?}",
        snap.workspace_digest, scope_path, kind_filter, vis_filter
    );
    let cursor_offset = match &cursor_str {
        Some(c) => parse_cursor(c, &scope_key).map_err(AgentError::invalid_params)?,
        None => 0,
    };

    let default_limit = explicit_limit.map_or(200, |n| n as usize);
    let item_limit = budget.effective_item_limit(default_limit, 1000);

    let all_json: Vec<Json> = filtered
        .iter()
        .map(|s| {
            Json::object([
                (
                    "attributes",
                    Json::Array(s.attributes.iter().map(|a| Json::str(a.as_str())).collect()),
                ),
                ("kind", Json::str(s.kind.as_str())),
                ("module_path", Json::str(s.module_path.as_str())),
                ("name", Json::str(s.name.as_str())),
                ("qualified_name", Json::str(s.qualified_name.as_str())),
                ("signature", Json::str(s.signature_pro.as_str())),
                ("span", s.span.to_json()),
                ("symbol_id", Json::str(s.symbol_id.as_str())),
                ("visibility", Json::str(s.visibility.as_str())),
            ])
        })
        .collect();

    let total_count = all_json.len();
    let (kept, trunc) = truncate_json_array(
        all_json,
        ArrayBudgetSpec {
            item_limit,
            cursor_offset,
            cursor_scope: &scope_key,
            max_bytes: budget.effective_max_bytes(),
            envelope_overhead_bytes: 512,
            base_data_overhead_bytes: 256,
            refinement_hint: "pass scope_path, kind_filter, visibility, or a smaller limit",
        },
    );

    let snap_meta = snap.snapshot_meta(&scope_key);
    let mut data_entries: Vec<(&str, Json)> = vec![
        ("returned_count", Json::uint(trunc.returned_count as u64)),
        ("symbols", Json::Array(kept)),
        ("total_count", Json::uint(total_count as u64)),
        ("total_available", Json::uint(trunc.total_available as u64)),
        ("truncated", Json::bool(trunc.truncated)),
    ];
    if let Some(r) = trunc.reason {
        data_entries.push(("truncation_reason", Json::str(r)));
    }
    if let Some(c) = &trunc.next_cursor {
        data_entries.push(("next_cursor", Json::str(c.as_str())));
    }
    if let Some(h) = &trunc.refinement_hint {
        data_entries.push(("refinement_hint", Json::str(h.as_str())));
    }

    Ok(MethodOutput {
        schema: SYMBOLS_SCHEMA_V1,
        data: Json::object(data_entries),
        snapshot: snap_meta,
        truncation: Some(trunc),
    })
}

fn handle_symbols_outline(
    snap: &WorkspaceSnapshot,
    scope_path: Option<&str>,
    kind_filter: &[String],
    vis_filter: Option<&str>,
    budget: Budget,
) -> Result<MethodOutput, AgentError> {
    // Hierarchical module-grouped outline (AGENT_API.md §5.1 #2): omits expressions & bodies.
    let mut by_module: BTreeMap<(String, String), Vec<&SymbolEntry>> = BTreeMap::new();
    for sym in &snap.symbols {
        if sym.kind == "impl" {
            // Methods are surfaced under their owning module/type; skip raw impl container noise in outline unless filtered.
            if !kind_filter.iter().any(|k| k == "impl") {
                continue;
            }
        }
        if matches_scope(&sym.file_path, scope_path)
            && matches_kind(&sym.kind, kind_filter)
            && matches_visibility(&sym.visibility, vis_filter)
        {
            by_module
                .entry((sym.file_path.clone(), sym.module_path.clone()))
                .or_default()
                .push(sym);
        }
    }

    let mut flat_items: Vec<(String, String, Json)> = Vec::new();
    for ((file_path, module_path), mut syms) in by_module {
        syms.sort_by(|a, b| (a.span.start_byte, &a.name).cmp(&(b.span.start_byte, &b.name)));
        for s in syms {
            let span_bytes = s.span.end_byte.saturating_sub(s.span.start_byte);
            let item_json = Json::object([
                (
                    "child_names",
                    Json::Array(
                        s.child_names
                            .iter()
                            .map(|c| Json::str(c.as_str()))
                            .collect(),
                    ),
                ),
                ("kind", Json::str(s.kind.as_str())),
                ("line", Json::uint(s.span.line as u64)),
                ("name", Json::str(s.name.as_str())),
                ("span_bytes", Json::uint(span_bytes as u64)),
                ("symbol_id", Json::str(s.symbol_id.as_str())),
                ("visibility", Json::str(s.visibility.as_str())),
            ]);
            flat_items.push((file_path.clone(), module_path.clone(), item_json));
        }
    }

    let scope_key = format!(
        "project/symbols:outline:{}:{:?}",
        snap.workspace_digest, scope_path
    );
    let item_limit = budget.effective_item_limit(300, 1000);
    let all_json: Vec<Json> = flat_items.iter().map(|(_, _, j)| j.clone()).collect();
    let (kept, trunc) = truncate_json_array(
        all_json,
        ArrayBudgetSpec {
            item_limit,
            cursor_offset: 0,
            cursor_scope: &scope_key,
            max_bytes: budget.effective_max_bytes(),
            envelope_overhead_bytes: 512,
            base_data_overhead_bytes: 256,
            refinement_hint: "pass scope_path or kind_filter to narrow the outline",
        },
    );

    let mut grouped: BTreeMap<(String, String), Vec<Json>> = BTreeMap::new();
    for ((fp, mp, _), item) in flat_items.into_iter().zip(kept) {
        grouped.entry((fp, mp)).or_default().push(item);
    }

    let modules_json = Json::Array(
        grouped
            .into_iter()
            .map(|((file_path, module_path), items)| {
                Json::object([
                    ("file_path", Json::str(file_path)),
                    ("items", Json::Array(items)),
                    ("module_path", Json::str(module_path)),
                ])
            })
            .collect(),
    );

    let snap_meta = snap.snapshot_meta(&scope_key);
    let mut data_entries: Vec<(&str, Json)> = vec![
        ("modules", modules_json),
        ("returned_count", Json::uint(trunc.returned_count as u64)),
        ("schema", Json::str(OUTLINE_SCHEMA_V1)),
        ("total_available", Json::uint(trunc.total_available as u64)),
        ("truncated", Json::bool(trunc.truncated)),
    ];
    if let Some(r) = trunc.reason {
        data_entries.push(("truncation_reason", Json::str(r)));
    }
    if let Some(h) = &trunc.refinement_hint {
        data_entries.push(("refinement_hint", Json::str(h.as_str())));
    }

    Ok(MethodOutput {
        schema: OUTLINE_SCHEMA_V1,
        data: Json::object(data_entries),
        snapshot: snap_meta,
        truncation: Some(trunc),
    })
}

/// `symbol/summary` (`nexa.agent.symbol_summary/v1`, `AGENT_API.md` §5.1 #3).
pub fn handle_symbol_summary(
    boundary: &WorkspaceBoundary,
    params: &BTreeMap<String, Json>,
    budget: Budget,
) -> Result<MethodOutput, AgentError> {
    let symbol_ids = opt_str_vec_param(params, "symbol_ids")?;
    let qualified_names = opt_str_vec_param(params, "qualified_names")?;
    let scope_path = opt_str_param(params, "scope_path")?;
    let kind_filter = opt_str_vec_param(params, "kind_filter")?;
    let vis_filter = opt_str_param(params, "visibility")?;
    let cursor_str = opt_str_param(params, "cursor")?;
    let explicit_limit = opt_u32_param(params, "limit")?;
    let max_symbols = opt_u32_param(params, "max_symbols")?;

    let mut opts = build_load_options(boundary, params, false)?;
    if let Some(sp) = &scope_path
        && opts.path.is_none()
        && sp.ends_with(".nx")
    {
        opts.path = Some(sp.clone());
    }
    let snap = load_workspace_snapshot(boundary, &opts)?;

    let explicit_lookup = !symbol_ids.is_empty() || !qualified_names.is_empty();
    let mut matched: Vec<&SymbolEntry> = Vec::new();
    let mut missing: Vec<String> = Vec::new();

    if explicit_lookup {
        let mut seen_ids = BTreeSet::new();
        for req_id in &symbol_ids {
            if let Some(sym) = snap.symbols.iter().find(|s| &s.symbol_id == req_id) {
                if seen_ids.insert(sym.symbol_id.clone()) {
                    matched.push(sym);
                }
            } else {
                missing.push(req_id.clone());
            }
        }
        for req_name in &qualified_names {
            let norm = req_name.replace("::", "__");
            let _ = norm;
            let norm_sep = req_name.replace('.', "::");
            let found: Vec<&SymbolEntry> = snap
                .symbols
                .iter()
                .filter(|s| {
                    s.qualified_name == *req_name
                        || s.qualified_name == norm_sep
                        || s.name == *req_name
                        || s.qualified_name.ends_with(&format!("::{req_name}"))
                })
                .collect();
            if found.is_empty() {
                missing.push(req_name.clone());
            } else {
                for sym in found {
                    if seen_ids.insert(sym.symbol_id.clone()) {
                        matched.push(sym);
                    }
                }
            }
        }
        if matched.is_empty() {
            return Err(AgentError::symbol_not_found(
                "no symbols matched the requested ids or qualified_names",
            )
            .with_details(Json::object([(
                "not_found",
                Json::Array(missing.iter().map(|m| Json::str(m.as_str())).collect()),
            )]))
            .with_hint("call project/symbols to list valid symbol_id and qualified_name values"));
        }
    } else {
        matched = snap
            .symbols
            .iter()
            .filter(|s| {
                matches_scope(&s.file_path, scope_path.as_deref())
                    && matches_kind(&s.kind, &kind_filter)
                    && matches_visibility(&s.visibility, vis_filter.as_deref())
            })
            .collect();
    }

    matched.sort_by(|a, b| {
        (&a.qualified_name, &a.file_path, a.span.start_byte).cmp(&(
            &b.qualified_name,
            &b.file_path,
            b.span.start_byte,
        ))
    });

    let scope_key = format!(
        "symbol/summary:{}:{:?}:{:?}:{:?}",
        snap.workspace_digest, symbol_ids, qualified_names, scope_path
    );
    let cursor_offset = match &cursor_str {
        Some(c) => parse_cursor(c, &scope_key).map_err(AgentError::invalid_params)?,
        None => 0,
    };
    let requested_limit = max_symbols.or(explicit_limit).map_or(100, |n| n as usize);
    let item_limit = budget.effective_item_limit(requested_limit, 512);

    let all_json: Vec<Json> = matched
        .iter()
        .map(|s| {
            let mut obj = vec![
                (
                    "core_gate_flags",
                    Json::Array(
                        s.core_gate_flags
                            .iter()
                            .map(|g| Json::str(g.as_str()))
                            .collect(),
                    ),
                ),
                ("kind", Json::str(s.kind.as_str())),
                ("module_path", Json::str(s.module_path.as_str())),
                ("name", Json::str(s.name.as_str())),
                ("qualified_name", Json::str(s.qualified_name.as_str())),
                ("signature_pro", Json::str(s.signature_pro.as_str())),
                ("span", s.span.to_json()),
                ("symbol_id", Json::str(s.symbol_id.as_str())),
                ("visibility", Json::str(s.visibility.as_str())),
            ];
            if let Some(doc1) = first_doc_line(&s.doc_comment) {
                obj.push(("doc_first_line", Json::str(doc1)));
            }
            Json::object(obj)
        })
        .collect();

    let (kept, trunc) = truncate_json_array(
        all_json,
        ArrayBudgetSpec {
            item_limit,
            cursor_offset,
            cursor_scope: &scope_key,
            max_bytes: budget.effective_max_bytes(),
            envelope_overhead_bytes: 512,
            base_data_overhead_bytes: 256,
            refinement_hint: "pass explicit symbol_ids, qualified_names, or scope_path",
        },
    );

    let snap_meta = snap.snapshot_meta(&scope_key);
    let mut data_entries: Vec<(&str, Json)> = vec![
        (
            "missing",
            Json::Array(missing.iter().map(|m| Json::str(m.as_str())).collect()),
        ),
        ("returned_count", Json::uint(trunc.returned_count as u64)),
        ("symbols", Json::Array(kept)),
        ("total_available", Json::uint(trunc.total_available as u64)),
        ("truncated", Json::bool(trunc.truncated)),
    ];
    if let Some(r) = trunc.reason {
        data_entries.push(("truncation_reason", Json::str(r)));
    }
    if let Some(c) = &trunc.next_cursor {
        data_entries.push(("next_cursor", Json::str(c.as_str())));
    }
    if let Some(h) = &trunc.refinement_hint {
        data_entries.push(("refinement_hint", Json::str(h.as_str())));
    }

    Ok(MethodOutput {
        schema: SYMBOL_SUMMARY_SCHEMA_V1,
        data: Json::object(data_entries),
        snapshot: snap_meta,
        truncation: Some(trunc),
    })
}

/// `symbol/inspect` (`nexa.agent.symbol_inspect/v1` and `view: "api"` ->
/// `symbols/api_view` (dedicated W2 #5 alias returning `nexa.agent.api_signatures/v1`,
/// `AGENT_API.md` §5.1 #5).
pub fn handle_symbols_api_view(
    boundary: &WorkspaceBoundary,
    params: &BTreeMap<String, Json>,
    budget: Budget,
) -> Result<MethodOutput, AgentError> {
    let scope_path = opt_str_param(params, "scope_path")?;
    let mut opts = build_load_options(boundary, params, true)?;
    if let Some(sp) = &scope_path
        && opts.path.is_none()
        && sp.ends_with(".nx")
    {
        opts.path = Some(sp.clone());
    }
    let snap = load_workspace_snapshot(boundary, &opts)?;
    handle_api_signatures(&snap, scope_path.as_deref(), budget)
}

/// `nexa.agent.api_signatures/v1`, `AGENT_API.md` §4.4, §5.1 #5).
pub fn handle_symbol_inspect(
    boundary: &WorkspaceBoundary,
    params: &BTreeMap<String, Json>,
    budget: Budget,
) -> Result<MethodOutput, AgentError> {
    let view = opt_str_param(params, "view")?.unwrap_or_else(|| "inspect".to_string());
    if view != "inspect" && view != "api" {
        return Err(AgentError::invalid_params(format!(
            "unsupported `view` value `{view}` (expected `inspect` or `api`)"
        )));
    }

    let scope_path = opt_str_param(params, "scope_path")?;
    let mut opts = build_load_options(boundary, params, true)?;
    if let Some(sp) = &scope_path
        && opts.path.is_none()
        && sp.ends_with(".nx")
    {
        opts.path = Some(sp.clone());
    }
    let snap = load_workspace_snapshot(boundary, &opts)?;

    if view == "api" {
        return handle_api_signatures(&snap, scope_path.as_deref(), budget);
    }

    let symbol_id = opt_str_param(params, "symbol_id")?;
    let qualified_name = opt_str_param(params, "qualified_name")?;
    let at_loc = parse_at_param(params.get("at"))?;
    let include_body = opt_bool_param(params, "include_body", false)?;
    let include_docs = opt_bool_param(params, "include_docs", true)?;

    if symbol_id.is_none() && qualified_name.is_none() && at_loc.is_none() {
        return Err(AgentError::invalid_params(
            "symbol/inspect requires one of `symbol_id`, `qualified_name`, or `at: { path, line, column? }`",
        )
        .with_hint("pass qualified_name or call project/symbols first"));
    }

    let sym = locate_symbol(
        &snap,
        symbol_id.as_deref(),
        qualified_name.as_deref(),
        at_loc.as_ref(),
    )?;
    let snap_meta = snap.snapshot_meta(&format!("symbol/inspect:{}", sym.symbol_id));

    // Collect direct callers within workspace symbols.
    let callers: Vec<Json> = snap
        .symbols
        .iter()
        .filter(|cand| {
            cand.symbol_id != sym.symbol_id
                && cand
                    .callees
                    .iter()
                    .any(|c| c == &sym.name || c == &sym.qualified_name)
        })
        .map(|cand| {
            Json::object([
                ("qualified_name", Json::str(cand.qualified_name.as_str())),
                ("span", cand.span.to_json()),
                ("symbol_id", Json::str(cand.symbol_id.as_str())),
            ])
        })
        .collect();

    let callees: Vec<Json> = sym
        .callees
        .iter()
        .map(|c| {
            if let Some(target) = snap
                .symbols
                .iter()
                .find(|s| s.name == *c || s.qualified_name == *c)
            {
                Json::object([
                    ("name", Json::str(c.as_str())),
                    ("qualified_name", Json::str(target.qualified_name.as_str())),
                    ("symbol_id", Json::str(target.symbol_id.as_str())),
                ])
            } else {
                Json::object([("name", Json::str(c.as_str()))])
            }
        })
        .collect();

    let mut data_entries: Vec<(&str, Json)> = vec![
        (
            "attributes",
            Json::Array(
                sym.attributes
                    .iter()
                    .map(|a| Json::str(a.as_str()))
                    .collect(),
            ),
        ),
        ("callees", Json::Array(callees)),
        ("callers", Json::Array(callers)),
        (
            "core_gate_flags",
            Json::Array(
                sym.core_gate_flags
                    .iter()
                    .map(|g| Json::str(g.as_str()))
                    .collect(),
            ),
        ),
        ("kind", Json::str(sym.kind.as_str())),
        ("module_path", Json::str(sym.module_path.as_str())),
        ("name", Json::str(sym.name.as_str())),
        ("qualified_name", Json::str(sym.qualified_name.as_str())),
        (
            "related_types",
            Json::Array(
                sym.related_types
                    .iter()
                    .map(|t| Json::str(t.as_str()))
                    .collect(),
            ),
        ),
        ("signature_ast", sym.signature_ast.clone()),
        ("signature_pro", Json::str(sym.signature_pro.as_str())),
        ("span", sym.span.to_json()),
        ("symbol_id", Json::str(sym.symbol_id.as_str())),
        ("visibility", Json::str(sym.visibility.as_str())),
    ];
    if include_docs {
        data_entries.push((
            "doc_comment",
            Json::from_opt_str(sym.doc_comment.as_deref()),
        ));
    }
    if include_body {
        let body_budget = budget.effective_max_bytes().saturating_sub(1024).max(128);
        let redacted = redact_secrets_text(&sym.source_slice);
        let truncated_body = if redacted.len() > body_budget {
            let mut end = body_budget.min(redacted.len());
            while end > 0 && !redacted.is_char_boundary(end) {
                end -= 1;
            }
            format!("{}\n/* truncated by max_bytes */", &redacted[..end])
        } else {
            redacted
        };
        data_entries.push(("body", Json::str(truncated_body)));
    }

    Ok(MethodOutput {
        schema: SYMBOL_INSPECT_SCHEMA_V1,
        data: Json::object(data_entries),
        snapshot: snap_meta,
        truncation: None,
    })
}

fn handle_api_signatures(
    snap: &WorkspaceSnapshot,
    scope_path: Option<&str>,
    budget: Budget,
) -> Result<MethodOutput, AgentError> {
    // Public API surface (`pub` ONLY, NO bodies, includes `extern "C"` signatures;
    // AGENT_API.md §5.1 #5).
    let mut pub_syms: Vec<&SymbolEntry> = snap
        .symbols
        .iter()
        .filter(|s| {
            (s.visibility == "pub" || s.is_extern_c)
                && s.kind != "impl"
                && matches_scope(&s.file_path, scope_path)
        })
        .collect();
    pub_syms.sort_by(|a, b| {
        (
            &a.module_path,
            &a.qualified_name,
            &a.file_path,
            a.span.start_byte,
        )
            .cmp(&(
                &b.module_path,
                &b.qualified_name,
                &b.file_path,
                b.span.start_byte,
            ))
    });

    let all_json: Vec<Json> = pub_syms
        .iter()
        .map(|s| {
            Json::object([
                ("is_extern_c", Json::bool(s.is_extern_c)),
                ("kind", Json::str(s.kind.as_str())),
                ("module_path", Json::str(s.module_path.as_str())),
                ("name", Json::str(s.name.as_str())),
                ("qualified_name", Json::str(s.qualified_name.as_str())),
                ("signature_pro", Json::str(s.signature_pro.as_str())),
                ("span", s.span.to_json()),
                ("symbol_id", Json::str(s.symbol_id.as_str())),
                ("visibility", Json::str("pub")),
            ])
        })
        .collect();

    let scope_key = format!(
        "symbol/inspect:api:{}:{:?}",
        snap.workspace_digest, scope_path
    );
    let item_limit = budget.effective_item_limit(200, 512);
    let (kept, trunc) = truncate_json_array(
        all_json,
        ArrayBudgetSpec {
            item_limit,
            cursor_offset: 0,
            cursor_scope: &scope_key,
            max_bytes: budget.effective_max_bytes(),
            envelope_overhead_bytes: 512,
            base_data_overhead_bytes: 256,
            refinement_hint: "pass scope_path to inspect one module's public API",
        },
    );

    // Include NIDL extern "C" interfaces when in scope.
    let extern_c_interfaces: Vec<Json> = snap
        .nidl_files
        .iter()
        .filter(|(rel, _)| matches_scope(rel, scope_path))
        .map(|(rel, loaded)| {
            let funcs: Vec<Json> = loaded
                .contract
                .interfaces
                .iter()
                .flat_map(|i| i.functions.iter())
                .map(|f| {
                    Json::object([
                        ("name", Json::str(f.name.as_str())),
                        (
                            "params",
                            Json::Array(
                                f.params
                                    .iter()
                                    .map(|p| {
                                        Json::object([
                                            ("name", Json::str(p.name.as_str())),
                                            ("ty", Json::str(p.ty.spelling())),
                                        ])
                                    })
                                    .collect(),
                            ),
                        ),
                        ("return_type", Json::str(f.ret.spelling())),
                    ])
                })
                .collect();
            Json::object([
                ("functions", Json::Array(funcs)),
                ("package", Json::str(loaded.contract.package.name.as_str())),
                ("path", Json::str(rel.as_str())),
                (
                    "version",
                    Json::str(loaded.contract.package.version.as_str()),
                ),
            ])
        })
        .collect();

    let mut data_entries: Vec<(&str, Json)> = vec![
        ("extern_c_interfaces", Json::Array(extern_c_interfaces)),
        ("returned_count", Json::uint(trunc.returned_count as u64)),
        ("schema", Json::str(API_SIGNATURES_SCHEMA_V1)),
        ("scope_path", Json::str(scope_path.unwrap_or("."))),
        ("signatures", Json::Array(kept)),
        ("total_available", Json::uint(trunc.total_available as u64)),
        ("truncated", Json::bool(trunc.truncated)),
    ];
    if let Some(r) = trunc.reason {
        data_entries.push(("truncation_reason", Json::str(r)));
    }
    if let Some(h) = &trunc.refinement_hint {
        data_entries.push(("refinement_hint", Json::str(h.as_str())));
    }

    Ok(MethodOutput {
        schema: API_SIGNATURES_SCHEMA_V1,
        data: Json::object(data_entries),
        snapshot: snap.snapshot_meta(&scope_key),
        truncation: Some(trunc),
    })
}

/// `type/inspect` (`nexa.agent.type_inspect/v1`, `AGENT_API.md` §4.5).
pub fn handle_type_inspect(
    boundary: &WorkspaceBoundary,
    params: &BTreeMap<String, Json>,
    _budget: Budget,
) -> Result<MethodOutput, AgentError> {
    let name = opt_str_param(params, "name")?;
    let symbol_id = opt_str_param(params, "symbol_id")?;
    let at_loc = parse_at_param(params.get("at"))?;

    if name.is_none() && symbol_id.is_none() && at_loc.is_none() {
        return Err(AgentError::invalid_params(
            "type/inspect requires one of `name`, `symbol_id`, or `at: { path, line, column? }`",
        ));
    }

    let opts = build_load_options(boundary, params, true)?;
    let snap = load_workspace_snapshot(boundary, &opts)?;

    // Case 1: inspect type at source location `(path, line, column?)`.
    if let Some((ref path, line, col)) = at_loc {
        let (_, rel) = boundary.resolve_non_secret_path(path)?;
        let Some(file) = snap.file_by_path(&rel) else {
            return Err(AgentError::invalid_params(format!(
                "file `{rel}` is not loaded in this workspace"
            )));
        };
        let src_file = snap
            .source_map
            .get(file.file_id)
            .expect("loaded file present in SourceMap");
        let line_start = src_file
            .line_starts()
            .get(line.saturating_sub(1) as usize)
            .copied()
            .unwrap_or(0);
        let target_byte = if let Some(c) = col {
            advance_scalar_col(
                &file.content,
                line_start as usize,
                c.saturating_sub(1) as usize,
            ) as u32
        } else {
            line_start
        };

        // Check semantic expression types covering this byte offset.
        if let Some(model) = snap.analysis.as_ref().map(|a| &a.model) {
            let mut best: Option<(u32, TyId)> = None;
            // Map expr_types via AST node lookup for this file.
            if let Some(prog) = snap.programs.get(&file.file_id) {
                let mut node_spans: BTreeMap<nexa_ast::NodeId, nexa_source::Span> = BTreeMap::new();
                collect_expr_node_spans(prog, &mut node_spans);
                for ((fid, nid), ty_id) in &model.expr_types {
                    if *fid == file.file_id
                        && let Some(sp) = node_spans.get(nid)
                        && target_byte >= sp.start.0
                        && target_byte <= sp.end.0
                    {
                        let len = sp.end.0.saturating_sub(sp.start.0);
                        if best.is_none_or(|(blen, _)| len < blen) {
                            best = Some((len, *ty_id));
                        }
                    }
                }
            }
            if let Some((_, ty_id)) = best {
                let rendered = render_sema_ty(&model.types, model, ty_id);
                let snap_meta = snap.snapshot_meta(&format!("type/inspect:at:{rel}:{line}"));
                let data = describe_resolved_ty(&rendered, Some(ty_id), &snap_meta, &snap);
                return Ok(MethodOutput {
                    schema: TYPE_INSPECT_SCHEMA_V1,
                    data,
                    snapshot: snap_meta,
                    truncation: None,
                });
            }
        }
        // Fall back to enclosing symbol's type/signature at `at`.
        if let Ok(sym) = locate_symbol(&snap, None, None, Some(&(path.clone(), line, col))) {
            let snap_meta = snap.snapshot_meta(&format!("type/inspect:at:{rel}:{line}"));
            let mut data = describe_type_by_name(&sym.name, &snap);
            if let Some(obj) = data.as_object().cloned() {
                let mut m = obj;
                m.insert(
                    "enclosing_symbol_id".to_string(),
                    Json::str(sym.symbol_id.as_str()),
                );
                m.insert(
                    "inferred_signature".to_string(),
                    Json::str(sym.signature_pro.as_str()),
                );
                m.insert("span".to_string(), sym.span.to_json());
                data = Json::Object(m);
            }
            return Ok(MethodOutput {
                schema: TYPE_INSPECT_SCHEMA_V1,
                data,
                snapshot: snap_meta,
                truncation: None,
            });
        }
        return Err(AgentError::symbol_not_found(format!(
            "no type or symbol found at `{rel}:{line}`"
        )));
    }

    // Case 2: resolve by `symbol_id`.
    let target_name = if let Some(sid) = symbol_id.as_deref() {
        let Some(sym) = snap.symbols.iter().find(|s| s.symbol_id == sid) else {
            return Err(AgentError::symbol_not_found(format!(
                "symbol_id `{sid}` not found"
            )));
        };
        sym.name.clone()
    } else {
        name.unwrap_or_default()
    };

    let snap_meta = snap.snapshot_meta(&format!("type/inspect:{target_name}"));
    let data = describe_type_by_name(&target_name, &snap);
    if data.get("found") == Some(&Json::Bool(false)) {
        return Err(AgentError::symbol_not_found(format!(
            "type `{target_name}` not found in workspace or builtin prelude"
        ))
        .with_hint("pass a declared struct/enum/trait/component name or builtin type"));
    }

    Ok(MethodOutput {
        schema: TYPE_INSPECT_SCHEMA_V1,
        data,
        snapshot: snap_meta,
        truncation: None,
    })
}

fn describe_resolved_ty(
    rendered: &str,
    ty_id: Option<TyId>,
    snap_meta: &crate::protocol::SnapshotMeta,
    snap: &WorkspaceSnapshot,
) -> Json {
    let mut base = describe_type_by_name(rendered, snap);
    if let Some(mut map) = base.as_object().cloned() {
        map.insert("canonical_name".to_string(), Json::str(rendered));
        map.insert("kind".to_string(), Json::str("expression_type"));
        map.insert(
            "input_fingerprint".to_string(),
            Json::str(snap_meta.input_fingerprint.as_str()),
        );
        if let Some(tid) = ty_id {
            map.insert("ty_id".to_string(), Json::uint(tid.0 as u64));
            if let Some(model) = snap.analysis.as_ref().map(|a| &a.model) {
                let (send_s, sync_s) = infer_send_sync(&model.types, model, Some(tid));
                map.insert("send_status".to_string(), Json::str(send_s));
                map.insert("sync_status".to_string(), Json::str(sync_s));
            }
        }
        base = Json::Object(map);
    }
    base
}

fn infer_send_sync(
    types: &TypeInterner,
    model: &SemanticModel,
    ty_id: Option<TyId>,
) -> (&'static str, &'static str) {
    let Some(tid) = ty_id else {
        return ("unknown", "unknown");
    };
    match types.ty(types.resolve(tid)) {
        Ty::Bool
        | Ty::I8
        | Ty::I16
        | Ty::I32
        | Ty::I64
        | Ty::I128
        | Ty::Isize
        | Ty::U8
        | Ty::U16
        | Ty::U32
        | Ty::U64
        | Ty::U128
        | Ty::Usize
        | Ty::F32
        | Ty::F64
        | Ty::Char
        | Ty::Unit
        | Ty::Never => ("send", "sync"),
        Ty::Struct(def, _) if *def == nexa_sema::builtins::DEF_UI_STATE => ("!send", "!sync"),
        Ty::Struct(def, _) if *def == nexa_sema::builtins::DEF_SHARED => ("send", "sync"),
        Ty::Struct(def, _) if *def == nexa_sema::builtins::DEF_LOCAL_SHARED => ("!send", "!sync"),
        Ty::Reference(_, _) => ("unknown", "unknown"),
        Ty::Struct(def, _) | Ty::Enum(def, _) if def.0 >= BUILTIN_DEF_COUNT => {
            // Honest: unknown unless verified by trait solver.
            let _ = model;
            ("unknown", "unknown")
        }
        Ty::Struct(_, _) | Ty::Enum(_, _) => ("unknown", "unknown"),
        _ => ("unknown", "unknown"),
    }
}

#[allow(clippy::too_many_lines)]
fn describe_type_by_name(name: &str, snap: &WorkspaceSnapshot) -> Json {
    // Strip generic arguments if caller passed e.g. `Option<I32>` or `ui::State<I32>`.
    let base_name = name.split('<').next().unwrap_or(name).trim();
    let norm_name = base_name.strip_prefix("ui::").unwrap_or(base_name);

    // 1. Primitives.
    if let Some((is_copy, send_s, sync_s)) = primitive_traits(norm_name) {
        return Json::object([
            ("canonical_name", Json::str(norm_name)),
            ("clone_status", Json::bool(is_copy)),
            ("copy_status", Json::bool(is_copy)),
            ("fields", Json::Array(vec![])),
            ("found", Json::bool(true)),
            ("generic_params", Json::Array(vec![])),
            ("kind", Json::str("primitive")),
            ("methods", Json::Array(vec![])),
            (
                "ownership_modes_allowed",
                Json::Array(vec![
                    Json::str("borrow"),
                    Json::str("mut"),
                    Json::str("take"),
                ]),
            ),
            (
                "representation",
                Json::str(if is_copy { "Copy" } else { "Owned" }),
            ),
            ("send_status", Json::str(send_s)),
            ("span", Json::Null),
            ("symbol_id", Json::Null),
            ("sync_status", Json::str(sync_s)),
            ("trait_impls", Json::Array(vec![])),
        ]);
    }

    // 2. Builtin std/ui types from SemanticModel.
    if let Some(model) = snap.analysis.as_ref().map(|a| &a.model)
        && let Some(def) = find_def_info(model, name).or_else(|| find_def_info(model, norm_name))
    {
        let mut tmp_types = model.types.clone();
        let tid = tmp_types.intern(if def.kind == NominalKind::Struct {
            Ty::Struct(def.def, vec![])
        } else {
            Ty::Enum(def.def, vec![])
        });
        let canonical = render_sema_ty(&tmp_types, model, tid);
        let is_state = def.def == nexa_sema::builtins::DEF_UI_STATE;
        let is_local_shared = def.def == nexa_sema::builtins::DEF_LOCAL_SHARED;
        let (send_s, sync_s) =
            if is_state || is_local_shared || def.def == nexa_sema::builtins::DEF_UI_NODE {
                ("!send", "!sync")
            } else if def.def == nexa_sema::builtins::DEF_SHARED {
                ("send", "sync")
            } else {
                ("unknown", "unknown")
            };
        let gate_notes = if is_state {
            vec![Json::str("state_enum_gate")]
        } else if is_local_shared {
            vec![Json::str("e0603_send_gate")]
        } else {
            vec![]
        };
        let kind_label = nominal_kind_str(def.kind);
        let matching_sym = snap.symbols.iter().find(|s| {
            matches!(s.kind.as_str(), "struct" | "enum")
                && (s.name == def.name || s.name == norm_name || s.qualified_name == name)
        });
        let fields_json = match matching_sym {
            Some(sym) => Json::Array(
                sym.struct_fields
                    .iter()
                    .map(|f| {
                        Json::object([
                            ("name", Json::str(f.name.as_str())),
                            ("span", f.span.to_json()),
                            ("ty", Json::str(f.ty.as_str())),
                            ("visibility", Json::str(f.visibility.as_str())),
                        ])
                    })
                    .collect(),
            ),
            None => Json::Array(vec![]),
        };
        let methods_json = Json::Array(
            matching_impls(model, &def.name)
                .into_iter()
                .flat_map(|imp| imp.methods.keys().cloned())
                .map(Json::str)
                .collect(),
        );
        let trait_impls = Json::Array(
            matching_impls(model, &def.name)
                .into_iter()
                .filter_map(|imp| {
                    imp.trait_ref.as_ref().map(|(tdef, _)| {
                        let tname = model
                            .traits
                            .get(tdef)
                            .map(|t| t.name.clone())
                            .unwrap_or_else(|| format!("Trait{}", tdef.0));
                        Json::str(tname)
                    })
                })
                .collect(),
        );
        let (span_json, sym_id_json) = match matching_sym {
            Some(sym) => (sym.span.to_json(), Json::str(sym.symbol_id.as_str())),
            None if !def.span.is_empty() && def.span.file.0 > 0 => {
                (snap.span_dto(def.span).to_json(), Json::Null)
            }
            None => (Json::Null, Json::Null),
        };
        return Json::object([
            ("canonical_name", Json::str(canonical)),
            (
                "clone_status",
                Json::bool(def.derive_clone || def.derive_copy),
            ),
            ("copy_status", Json::bool(def.derive_copy)),
            ("core_gate_notes", Json::Array(gate_notes)),
            ("fields", fields_json),
            ("found", Json::bool(true)),
            (
                "generic_params",
                Json::Array(
                    def.generics
                        .iter()
                        .map(|p| {
                            let pn = model
                                .types
                                .param_info(*p)
                                .map(|(n, _)| n.to_string())
                                .unwrap_or_else(|| format!("T{}", p.0));
                            Json::str(pn)
                        })
                        .collect(),
                ),
            ),
            ("kind", Json::str(kind_label)),
            ("methods", methods_json),
            (
                "ownership_modes_allowed",
                Json::Array(vec![
                    Json::str("borrow"),
                    Json::str("mut"),
                    Json::str("take"),
                ]),
            ),
            (
                "representation",
                Json::str(if def.derive_copy { "Copy" } else { "Owned" }),
            ),
            ("send_status", Json::str(send_s)),
            ("span", span_json),
            ("symbol_id", sym_id_json),
            ("sync_status", Json::str(sync_s)),
            ("trait_impls", trait_impls),
        ]);
    }

    // 3. User symbols in workspace snapshot (struct, enum, trait, type_alias, component).
    if let Some(sym) = snap.symbols.iter().find(|s| {
        matches!(
            s.kind.as_str(),
            "struct" | "enum" | "trait" | "type_alias" | "component"
        ) && (s.name == name || s.qualified_name == name || s.name == norm_name)
    }) {
        let (copy_status, clone_status, representation) = match &sym.sema_def_id {
            Some(def_id) => {
                if let Some(model) = snap.analysis.as_ref().map(|a| &a.model)
                    && let Some(def) = model.defs.get(def_id)
                {
                    (
                        def.derive_copy,
                        def.derive_clone || def.derive_copy,
                        if def.derive_copy { "Copy" } else { "Owned" },
                    )
                } else {
                    let c = sym.attributes.iter().any(|a| a.contains("Copy"));
                    let cl = sym.attributes.iter().any(|a| a.contains("Clone")) || c;
                    (c, cl, if c { "Copy" } else { "Owned" })
                }
            }
            None => {
                let c = sym.attributes.iter().any(|a| a.contains("Copy"));
                let cl = sym.attributes.iter().any(|a| a.contains("Clone")) || c;
                (c, cl, if c { "Copy" } else { "Owned" })
            }
        };

        let fields_json = Json::Array(
            sym.struct_fields
                .iter()
                .map(|f| {
                    Json::object([
                        ("name", Json::str(f.name.as_str())),
                        ("span", f.span.to_json()),
                        ("ty", Json::str(f.ty.as_str())),
                        ("visibility", Json::str(f.visibility.as_str())),
                    ])
                })
                .collect(),
        );

        let variants_json = Json::Array(
            sym.enum_variants
                .iter()
                .map(|v| {
                    Json::object([
                        ("name", Json::str(v.name.as_str())),
                        (
                            "record_fields",
                            Json::Array(
                                v.record_fields
                                    .iter()
                                    .map(|f| {
                                        Json::object([
                                            ("name", Json::str(f.name.as_str())),
                                            ("ty", Json::str(f.ty.as_str())),
                                        ])
                                    })
                                    .collect(),
                            ),
                        ),
                        ("span", v.span.to_json()),
                        (
                            "tuple_fields",
                            Json::Array(
                                v.tuple_fields
                                    .iter()
                                    .map(|t| Json::str(t.as_str()))
                                    .collect(),
                            ),
                        ),
                    ])
                })
                .collect(),
        );

        let is_method_of_sym = |s: &SymbolEntry| {
            s.kind == "method"
                && (s.qualified_name.starts_with(&format!("{}::", sym.name))
                    || s.qualified_name
                        .starts_with(&format!("{}::", sym.qualified_name)))
        };
        let impl_methods: Vec<Json> = if let Some(model) = snap.analysis.as_ref().map(|a| &a.model)
        {
            matching_impls(model, &sym.name)
                .into_iter()
                .flat_map(|imp| imp.methods.keys().cloned())
                .map(Json::str)
                .collect()
        } else {
            snap.symbols
                .iter()
                .filter(|s| is_method_of_sym(s))
                .map(|s| Json::str(s.name.as_str()))
                .collect()
        };

        let trait_impls: Vec<Json> = if let Some(model) = snap.analysis.as_ref().map(|a| &a.model) {
            matching_impls(model, &sym.name)
                .into_iter()
                .filter_map(|imp| {
                    imp.trait_ref.as_ref().map(|(tdef, _)| {
                        let tname = model
                            .traits
                            .get(tdef)
                            .map(|t| t.name.clone())
                            .unwrap_or_else(|| format!("Trait{}", tdef.0));
                        Json::str(tname)
                    })
                })
                .collect()
        } else {
            vec![]
        };

        let mut entries: Vec<(&str, Json)> = vec![
            ("canonical_name", Json::str(sym.qualified_name.as_str())),
            ("clone_status", Json::bool(clone_status)),
            ("copy_status", Json::bool(copy_status)),
            (
                ("core_gate_notes"),
                Json::Array(
                    sym.core_gate_flags
                        .iter()
                        .map(|g| Json::str(g.as_str()))
                        .collect(),
                ),
            ),
            ("fields", fields_json),
            ("found", Json::bool(true)),
            (
                "generic_params",
                Json::Array(
                    sym.generic_params
                        .iter()
                        .map(|g| Json::str(g.as_str()))
                        .collect(),
                ),
            ),
            ("kind", Json::str(sym.kind.as_str())),
            ("methods", Json::Array(impl_methods)),
            (
                "ownership_modes_allowed",
                Json::Array(vec![
                    Json::str("borrow"),
                    Json::str("mut"),
                    Json::str("take"),
                ]),
            ),
            ("representation", Json::str(representation)),
            ("send_status", Json::str("unknown")),
            ("span", sym.span.to_json()),
            ("symbol_id", Json::str(sym.symbol_id.as_str())),
            ("sync_status", Json::str("unknown")),
            ("trait_impls", Json::Array(trait_impls)),
        ];
        if !sym.enum_variants.is_empty() {
            entries.push(("variants", variants_json));
        }
        if sym.kind == "component" {
            entries.push((
                "component_props",
                Json::Array(
                    sym.component_props
                        .iter()
                        .map(|p| {
                            Json::object([
                                ("mode", Json::str(p.mode.as_str())),
                                ("name", Json::str(p.name.as_str())),
                                ("span", p.span.to_json()),
                                ("ty", Json::str(p.ty.as_str())),
                            ])
                        })
                        .collect(),
                ),
            ));
            entries.push((
                "component_state_slots",
                Json::Array(
                    sym.component_state_slots
                        .iter()
                        .map(|s| {
                            Json::object([
                                ("name", Json::str(s.name.as_str())),
                                ("ty", Json::str(s.ty.as_str())),
                            ])
                        })
                        .collect(),
                ),
            ));
        }
        return Json::object(entries);
    }

    // 4. Check user traits in SemanticModel.
    if let Some(model) = snap.analysis.as_ref().map(|a| &a.model)
        && let Some(tr) = find_trait_info(model, name)
    {
        return Json::object([
            ("canonical_name", Json::str(tr.name.as_str())),
            ("clone_status", Json::bool(false)),
            ("copy_status", Json::bool(false)),
            ("fields", Json::Array(vec![])),
            ("found", Json::bool(true)),
            ("kind", Json::str("trait")),
            (
                "methods",
                Json::Array(
                    tr.methods
                        .iter()
                        .map(|(n, sig, _)| {
                            Json::str(render_fn_sig_pro("pub", n, sig, &model.types, model))
                        })
                        .collect(),
                ),
            ),
            (
                "ownership_modes_allowed",
                Json::Array(vec![
                    Json::str("borrow"),
                    Json::str("mut"),
                    Json::str("take"),
                ]),
            ),
            ("representation", Json::str("Trait")),
            ("send_status", Json::str("unknown")),
            ("span", snap.span_dto(tr.span).to_json()),
            ("symbol_id", Json::Null),
            ("sync_status", Json::str("unknown")),
            ("trait_impls", Json::Array(vec![])),
        ]);
    }

    Json::object([("found", Json::bool(false))])
}

fn primitive_traits(name: &str) -> Option<(bool, &'static str, &'static str)> {
    match name {
        "Bool" | "I8" | "I16" | "I32" | "I64" | "I128" | "Isize" | "U8" | "U16" | "U32" | "U64"
        | "U128" | "Usize" | "F32" | "F64" | "Char" => Some((true, "send", "sync")),
        "String" => Some((false, "send", "sync")),
        "str" => Some((true, "send", "sync")),
        "Unit" | "()" => Some((true, "send", "sync")),
        "Never" | "!" => Some((true, "send", "sync")),
        _ => None,
    }
}

/// `source/range` (`nexa.agent.source_range/v1`, `AGENT_API.md` §5.1 #7).
pub fn handle_source_range(
    boundary: &WorkspaceBoundary,
    params: &BTreeMap<String, Json>,
    budget: Budget,
) -> Result<MethodOutput, AgentError> {
    let path_param = opt_str_param(params, "path")?;
    let start_line_param = opt_u32_param(params, "start_line")?;
    let end_line_param = opt_u32_param(params, "end_line")?;
    let start_byte_param = opt_u32_param(params, "start_byte")?;
    let end_byte_param = opt_u32_param(params, "end_byte")?;
    let symbol_id_param = opt_str_param(params, "symbol_id")?;
    let qualified_name_param = opt_str_param(params, "qualified_name")?;
    let context_lines_param = opt_u32_param(params, "context_lines")?.unwrap_or(2).min(50);

    // Enforce anti-dumping invariant (`AGENT_API.md` §5.1 #7): never dump an
    // entire file unless an explicit range or symbol is supplied.
    let has_explicit_range =
        (path_param.is_some() && start_line_param.is_some() && end_line_param.is_some())
            || (path_param.is_some() && start_byte_param.is_some() && end_byte_param.is_some())
            || symbol_id_param.is_some()
            || qualified_name_param.is_some();
    if !has_explicit_range {
        return Err(AgentError::invalid_params(
            "source/range requires explicit (path, start_line, end_line), (path, start_byte, end_byte), symbol_id, or qualified_name",
        )
        .with_hint("pass start_line and end_line, or call project/symbols to obtain a symbol_id"));
    }

    let changed_files = parse_changed_files_param(boundary, params.get("changed_files"))?;

    // Determine target path and bounds.
    let (rel_path, target_file_id, req_start_line, req_end_line, req_start_byte, req_end_byte) =
        if let Some(sid) = &symbol_id_param {
            let snap = load_workspace_snapshot(
                boundary,
                &LoadOptions {
                    changed_files: changed_files.clone(),
                    run_sema: false,
                    ..LoadOptions::standard()
                },
            )?;
            let sym = locate_symbol(&snap, Some(sid), None, None)?;
            if is_secret_path(&sym.file_path) {
                return Err(AgentError::secret_redacted(&sym.file_path));
            }
            (
                sym.file_path.clone(),
                sym.span.file_id,
                sym.span.line,
                sym.span.end_line,
                sym.span.start_byte,
                sym.span.end_byte,
            )
        } else if let Some(qn) = &qualified_name_param {
            let snap = load_workspace_snapshot(
                boundary,
                &LoadOptions {
                    changed_files: changed_files.clone(),
                    run_sema: false,
                    ..LoadOptions::standard()
                },
            )?;
            let sym = locate_symbol(&snap, None, Some(qn), None)?;
            if is_secret_path(&sym.file_path) {
                return Err(AgentError::secret_redacted(&sym.file_path));
            }
            (
                sym.file_path.clone(),
                sym.span.file_id,
                sym.span.line,
                sym.span.end_line,
                sym.span.start_byte,
                sym.span.end_byte,
            )
        } else {
            let p = path_param.unwrap_or_default();
            let (_, rel) = boundary.resolve_non_secret_path(&p)?;
            (
                rel,
                0u32,
                start_line_param.unwrap_or(1),
                end_line_param.unwrap_or(u32::MAX),
                start_byte_param.unwrap_or(0),
                end_byte_param.unwrap_or(u32::MAX),
            )
        };

    if is_secret_path(&rel_path) {
        return Err(AgentError::secret_redacted(&rel_path));
    }

    // Read from in-memory overlay first, else disk (never modifies disk).
    let raw_content = if let Some(ov) = changed_files.get(&rel_path) {
        let Some(text) = ov else {
            return Err(AgentError::invalid_params(format!(
                "file `{rel_path}` does not exist in current overlay"
            )));
        };
        text.clone()
    } else {
        let (abs, _) = boundary.resolve_non_secret_path(&rel_path)?;
        std::fs::read_to_string(&abs)
            .map_err(|e| AgentError::invalid_params(format!("cannot read `{rel_path}`: {e}")))?
    };

    let total_lines = raw_content.lines().count().max(1);
    let file_sha = nexa_codegen::sha256::hex(raw_content.as_bytes());
    let redacted_content = redact_secrets_text(&raw_content);
    let was_redacted = redacted_content != raw_content;

    let line_slices = split_lines_with_offsets(&redacted_content);

    // Compute requested line window.
    let (win_start_line, win_end_line) = if start_line_param.is_some() && end_line_param.is_some() {
        let s = req_start_line.max(1) as usize;
        let e = req_end_line.max(req_start_line) as usize;
        (s, e.min(total_lines))
    } else if start_byte_param.is_some() && end_byte_param.is_some() {
        let s_byte = (req_start_byte as usize).min(redacted_content.len());
        let e_byte = (req_end_byte as usize).min(redacted_content.len());
        let s_line = byte_offset_to_line(&line_slices, s_byte);
        let e_line = byte_offset_to_line(&line_slices, e_byte);
        (s_line, e_line.max(s_line))
    } else {
        // Symbol-derived line bounds.
        let s = (req_start_line.max(1) as usize).min(total_lines);
        let e = (req_end_line.max(req_start_line) as usize).min(total_lines);
        (s, e)
    };

    let ctx = context_lines_param as usize;
    let eff_start_line = win_start_line.saturating_sub(ctx).max(1);
    let eff_end_line = win_end_line.saturating_add(ctx).min(total_lines);

    let selected_lines: Vec<(usize, String)> = line_slices
        .iter()
        .enumerate()
        .skip(eff_start_line.saturating_sub(1))
        .take(eff_end_line.saturating_sub(eff_start_line) + 1)
        .map(|(idx, (s, _))| (idx + 1, (*s).to_string()))
        .collect();

    let text_budget = budget.effective_max_bytes().saturating_sub(512).max(128);
    let trunc = truncate_source_lines(&selected_lines, text_budget, eff_start_line);

    let (actual_start_byte, actual_end_byte) =
        line_range_bytes(&line_slices, eff_start_line, trunc.end_line);
    let effective_file_id = if target_file_id > 0 {
        target_file_id
    } else {
        line_slices.first().map_or(0, |_| 0)
    };
    let _ = (req_start_byte, req_end_byte);

    let scope_key = format!(
        "source/range:{rel_path}:{eff_start_line}-{}",
        trunc.end_line
    );
    let snap_meta = crate::protocol::SnapshotMeta {
        workspace_digest: format!("sha256:{file_sha}"),
        input_fingerprint: format!("sha256:{}", nexa_codegen::sha256::hex(scope_key.as_bytes())),
    };

    let mut data_entries: Vec<(&str, Json)> = vec![
        ("context_lines", Json::uint(context_lines_param as u64)),
        ("end_byte", Json::uint(actual_end_byte as u64)),
        ("end_line", Json::uint(trunc.end_line as u64)),
        ("file_id", Json::uint(effective_file_id as u64)),
        ("omitted_lines", Json::uint(trunc.omitted_lines as u64)),
        ("path", Json::str(rel_path.as_str())),
        ("redacted", Json::bool(was_redacted)),
        ("sha256", Json::str(file_sha)),
        ("start_byte", Json::uint(actual_start_byte as u64)),
        ("start_line", Json::uint(eff_start_line as u64)),
        ("text", Json::str(trunc.text)),
        ("total_file_lines", Json::uint(total_lines as u64)),
        ("truncated", Json::bool(trunc.truncated)),
    ];
    let envelope_trunc = if trunc.truncated {
        data_entries.push(("truncation_reason", Json::str("max_bytes")));
        data_entries.push((
            "refinement_hint",
            Json::str("narrow start_line..end_line or reduce context_lines"),
        ));
        Some(crate::budget::TruncationMeta {
            truncated: true,
            reason: Some("max_bytes"),
            total_available: line_slices.len(),
            returned_count: line_slices.len().saturating_sub(trunc.omitted_lines),
            next_cursor: None,
            refinement_hint: Some(
                "narrow start_line..end_line or reduce context_lines".to_string(),
            ),
        })
    } else {
        None
    };

    Ok(MethodOutput {
        schema: SOURCE_RANGE_SCHEMA_V1,
        data: Json::object(data_entries),
        snapshot: snap_meta,
        truncation: envelope_trunc,
    })
}

/// Helper: `(path, line, optional column)` location query.
pub type AtLocation = (String, u32, Option<u32>);

fn parse_at_param(raw: Option<&Json>) -> Result<Option<AtLocation>, AgentError> {
    let Some(v) = raw else {
        return Ok(None);
    };
    if v.is_null() {
        return Ok(None);
    }
    let Some(obj) = v.as_object() else {
        return Err(AgentError::invalid_params(
            "`at` must be an object `{ path, line, column? }`",
        ));
    };
    let path = obj
        .get("path")
        .and_then(Json::as_str)
        .ok_or_else(|| AgentError::invalid_params("`at.path` must be a string"))?
        .to_string();
    let line = obj
        .get("line")
        .and_then(Json::as_u64)
        .and_then(|n| u32::try_from(n).ok())
        .ok_or_else(|| AgentError::invalid_params("`at.line` must be a positive integer"))?;
    if line == 0 {
        return Err(AgentError::invalid_params("`at.line` must be >= 1"));
    }
    let column = match obj.get("column") {
        None | Some(Json::Null) => None,
        Some(c) => Some(
            c.as_u64()
                .and_then(|n| u32::try_from(n).ok())
                .ok_or_else(|| {
                    AgentError::invalid_params("`at.column` must be a positive integer")
                })?,
        ),
    };
    Ok(Some((path, line, column)))
}

/// Locates a symbol by `symbol_id`, `qualified_name`, or innermost enclosing
/// declaration at `at: (path, line, column?)`.
pub fn locate_symbol<'a>(
    snap: &'a WorkspaceSnapshot,
    symbol_id: Option<&str>,
    qualified_name: Option<&str>,
    at: Option<&AtLocation>,
) -> Result<&'a SymbolEntry, AgentError> {
    if let Some(sid) = symbol_id {
        return snap
            .symbols
            .iter()
            .find(|s| s.symbol_id == sid)
            .ok_or_else(|| AgentError::symbol_not_found(format!("symbol_id `{sid}` not found")));
    }
    if let Some(qn) = qualified_name {
        let norm_sep = qn.replace('.', "::");
        let exact: Vec<&SymbolEntry> = snap
            .symbols
            .iter()
            .filter(|s| s.qualified_name == qn || s.qualified_name == norm_sep)
            .collect();
        if exact.len() == 1 {
            return Ok(exact[0]);
        }
        if exact.len() > 1 {
            return Err(AgentError::symbol_not_found(format!(
                "qualified_name `{qn}` is ambiguous across multiple declarations"
            ))
            .with_details(Json::object([(
                "candidates",
                Json::Array(
                    exact
                        .iter()
                        .map(|s| Json::str(s.symbol_id.as_str()))
                        .collect(),
                ),
            )]))
            .with_hint("pass explicit symbol_id"));
        }
        let suffix: Vec<&SymbolEntry> = snap
            .symbols
            .iter()
            .filter(|s| s.name == qn || s.qualified_name.ends_with(&format!("::{qn}")))
            .collect();
        if suffix.len() == 1 {
            return Ok(suffix[0]);
        }
        if suffix.len() > 1 {
            return Err(AgentError::symbol_not_found(format!(
                "qualified_name `{qn}` matched multiple symbols"
            ))
            .with_details(Json::object([(
                "candidates",
                Json::Array(
                    suffix
                        .iter()
                        .map(|s| Json::str(s.qualified_name.as_str()))
                        .collect(),
                ),
            )]))
            .with_hint("pass full qualified_name or symbol_id"));
        }
        return Err(
            AgentError::symbol_not_found(format!("symbol `{qn}` not found in workspace"))
                .with_hint("call project/symbols to list declared symbols"),
        );
    }
    if let Some((path, line, _col)) = at {
        let norm = path.replace('\\', "/");
        let norm = norm.trim_start_matches("./");
        let mut candidates: Vec<&SymbolEntry> = snap
            .symbols
            .iter()
            .filter(|s| s.file_path == norm && *line >= s.span.line && *line <= s.span.end_line)
            .collect();
        candidates.sort_by_key(|s| s.span.end_byte.saturating_sub(s.span.start_byte));
        if let Some(best) = candidates.first() {
            return Ok(best);
        }
        return Err(AgentError::symbol_not_found(format!(
            "no enclosing symbol found at `{norm}:{line}`"
        )));
    }
    Err(AgentError::invalid_params("no symbol locator provided"))
}

fn advance_scalar_col(text: &str, line_start_byte: usize, zero_based_col: usize) -> usize {
    let mut pos = line_start_byte.min(text.len());
    for (seen, ch) in text[pos..].chars().enumerate() {
        if ch == '\n' || seen >= zero_based_col {
            break;
        }
        pos += ch.len_utf8();
    }
    pos
}

fn split_lines_with_offsets(text: &str) -> Vec<(&str, usize)> {
    let mut out = Vec::new();
    let mut offset = 0usize;
    for seg in text.split_inclusive('\n') {
        let trimmed = seg
            .strip_suffix("\r\n")
            .or_else(|| seg.strip_suffix('\n'))
            .unwrap_or(seg);
        out.push((trimmed, offset));
        offset += seg.len();
    }
    if out.is_empty() {
        out.push(("", 0));
    }
    out
}

fn byte_offset_to_line(lines: &[(&str, usize)], byte_off: usize) -> usize {
    for (idx, (_, start)) in lines.iter().enumerate().rev() {
        if byte_off >= *start {
            return idx + 1;
        }
    }
    1
}

fn line_range_bytes(lines: &[(&str, usize)], start_line: usize, end_line: usize) -> (usize, usize) {
    let s_idx = start_line
        .saturating_sub(1)
        .min(lines.len().saturating_sub(1));
    let e_idx = end_line
        .saturating_sub(1)
        .min(lines.len().saturating_sub(1));
    let start_b = lines.get(s_idx).map_or(0, |(_, off)| *off);
    let end_b = lines
        .get(e_idx)
        .map_or(start_b, |(line, off)| off + line.len());
    (start_b, end_b)
}

fn collect_expr_node_spans(
    prog: &nexa_ast::Program,
    out: &mut BTreeMap<nexa_ast::NodeId, nexa_source::Span>,
) {
    for item in &prog.items {
        match &item.kind {
            nexa_ast::ItemKind::Function(f) => {
                if let Some(b) = &f.body {
                    match b {
                        nexa_ast::FunctionBody::Block(blk) => collect_blk_spans(blk, out),
                        nexa_ast::FunctionBody::Expression(e) => collect_e_spans(e, out),
                    }
                }
            }
            nexa_ast::ItemKind::Impl(imp) => {
                for it in &imp.items {
                    if let nexa_ast::ImplItem::Function(f) = it
                        && let Some(b) = &f.body
                    {
                        match b {
                            nexa_ast::FunctionBody::Block(blk) => collect_blk_spans(blk, out),
                            nexa_ast::FunctionBody::Expression(e) => collect_e_spans(e, out),
                        }
                    }
                }
            }
            _ => {}
        }
    }
}

fn collect_blk_spans(
    blk: &nexa_ast::Block,
    out: &mut BTreeMap<nexa_ast::NodeId, nexa_source::Span>,
) {
    for st in &blk.statements {
        match &st.kind {
            nexa_ast::StmtKind::Let { initializer, .. } => collect_e_spans(initializer, out),
            nexa_ast::StmtKind::Expr { expr, .. } => collect_e_spans(expr, out),
            _ => {}
        }
    }
    if let Some(t) = &blk.tail {
        collect_e_spans(t, out);
    }
}

fn collect_e_spans(e: &nexa_ast::Expr, out: &mut BTreeMap<nexa_ast::NodeId, nexa_source::Span>) {
    out.insert(e.id, e.span);
    use nexa_ast::ExprKind;
    match &e.kind {
        ExprKind::Call { callee, args } => {
            collect_e_spans(callee, out);
            for a in args {
                collect_e_spans(a, out);
            }
        }
        ExprKind::Binary { left, right, .. } => {
            collect_e_spans(left, out);
            collect_e_spans(right, out);
        }
        ExprKind::Block(b) | ExprKind::Unsafe(b) | ExprKind::Async { block: b, .. } => {
            collect_blk_spans(b, out);
        }
        ExprKind::If {
            condition,
            then_branch,
            else_branch,
        } => {
            collect_e_spans(condition, out);
            collect_blk_spans(then_branch, out);
            if let Some(eb) = else_branch {
                match eb {
                    nexa_ast::ElseBranch::Block(b) => collect_blk_spans(b, out),
                    nexa_ast::ElseBranch::If(ie) => collect_e_spans(ie, out),
                }
            }
        }
        ExprKind::Return(Some(inner)) => collect_e_spans(inner, out),
        _ => {}
    }
}
