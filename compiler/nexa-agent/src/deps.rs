//! Dependency graph, impact slice, incremental symbol diff, and compatibility
//! & frozen-core gate handlers (`AGENT_API.md` §4.6, §4.11, §4.16, §5.1;
//! `COMPATIBILITY_STRATEGY.md`).
//! - `deps/graph` (`nexa.agent.deps/v1`)
//! - `deps/slice` (`nexa.agent.dep_slice/v1`)
//! - `symbols/changed` (`nexa.agent.changed_symbols/v1`)
//! - `compat/check` (`nexa.agent.compat/v1`)

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use nexa_nidl::compat::{ChangeKind, check_compatibility as nidl_check_compat};

use crate::budget::{ArrayBudgetSpec, Budget, parse_cursor, truncate_json_array};
use crate::error::AgentError;
use crate::json::Json;
use crate::security::WorkspaceBoundary;
use crate::server::MethodOutput;
use crate::workspace::{
    LoadOptions, SymbolEntry, WorkspaceSnapshot, load_workspace_snapshot, parse_changed_files_param,
};

/// Schema constants for Step 3 methods.
pub const DEPS_SCHEMA_V1: &str = "nexa.agent.deps/v1";
pub const DEP_SLICE_SCHEMA_V1: &str = "nexa.agent.dep_slice/v1";
pub const CHANGED_SYMBOLS_SCHEMA_V1: &str = "nexa.agent.changed_symbols/v1";
pub const COMPAT_SCHEMA_V1: &str = "nexa.agent.compat/v1";

/// Maximum number of cached lightweight baseline snapshots retained per session.
pub const MAX_CACHED_BASELINES: usize = 32;

/// Lightweight immutable snapshot entry cached in memory for `symbols/changed`
/// and `compat/check` `baseline_digest` lookups (strictly in-memory, bounded).
#[derive(Clone, Debug)]
pub struct CachedSnapshot {
    /// Deterministic workspace digest (`sha256:<hex>`).
    pub workspace_digest: String,
    /// Source file contents by workspace-relative POSIX path.
    pub files: BTreeMap<String, String>,
    /// Indexed symbol summaries by `(file_path, start_byte, qualified_name)`.
    pub symbols: Vec<SymbolEntry>,
    /// Discovered `.nidl` file contents by workspace-relative POSIX path.
    pub nidl_texts: BTreeMap<String, String>,
}

impl CachedSnapshot {
    /// Captures a lightweight immutable baseline from a [`WorkspaceSnapshot`].
    #[must_use]
    pub fn from_snapshot(snap: &WorkspaceSnapshot) -> Self {
        let mut files = BTreeMap::new();
        for f in &snap.files {
            files.insert(f.rel_path.clone(), f.content.clone());
        }
        let nidl_texts = snap.nidl_texts.clone();
        Self {
            workspace_digest: snap.workspace_digest.clone(),
            files,
            symbols: snap.symbols.clone(),
            nidl_texts,
        }
    }

    /// Inserts a baseline into the bounded session cache (evicting oldest if full).
    pub fn insert_bounded(cache: &mut BTreeMap<String, CachedSnapshot>, snap: &WorkspaceSnapshot) {
        let digest = snap.workspace_digest.clone();
        if !cache.contains_key(&digest)
            && cache.len() >= MAX_CACHED_BASELINES
            && let Some(oldest_key) = cache.keys().next().cloned()
        {
            cache.remove(&oldest_key);
        }
        cache.insert(digest, Self::from_snapshot(snap));
    }
}

/// Directed dependency graph representation over modules and symbols.
#[derive(Clone, Debug, Default)]
pub struct DepGraph {
    /// Nodes keyed by stable node id (`mod:<path>` or `sym:<...>`).
    pub nodes: BTreeMap<String, DepNode>,
    /// Deduplicated, deterministically sorted edges.
    pub edges: Vec<DepEdge>,
}

/// One node in [`DepGraph`].
#[derive(Clone, Debug)]
pub struct DepNode {
    pub id: String,
    pub kind: String,
    pub label: String,
    pub file_path: String,
    pub symbol_kind: Option<String>,
    pub core_gate_flags: Vec<String>,
}

/// One directed edge `from -> to` in [`DepGraph`].
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct DepEdge {
    pub from: String,
    pub to: String,
    pub kind: String,
    pub external: bool,
}

/// Builds the deterministic module + symbol dependency graph for `snap`.
#[must_use]
pub fn build_dep_graph(snap: &WorkspaceSnapshot) -> DepGraph {
    let mut nodes: BTreeMap<String, DepNode> = BTreeMap::new();
    let mut edge_set: BTreeSet<DepEdge> = BTreeSet::new();

    // 1. Module nodes from loaded source files.
    let mut mod_to_id: BTreeMap<String, String> = BTreeMap::new();
    for f in &snap.files {
        let mod_key = if f.module_path.is_empty() {
            f.rel_path.clone()
        } else {
            f.module_path.clone()
        };
        let node_id = format!("mod:{mod_key}");
        mod_to_id.insert(mod_key.clone(), node_id.clone());
        mod_to_id.insert(f.rel_path.clone(), node_id.clone());
        nodes.insert(
            node_id.clone(),
            DepNode {
                id: node_id,
                kind: "module".to_string(),
                label: mod_key,
                file_path: f.rel_path.clone(),
                symbol_kind: None,
                core_gate_flags: vec![],
            },
        );
    }

    // 2. Import edges between modules (and external std/ui modules).
    for imp in &snap.imports {
        let from_key = if imp.module_path.is_empty() {
            imp.file_path.clone()
        } else {
            imp.module_path.clone()
        };
        let from_id = mod_to_id
            .get(&from_key)
            .cloned()
            .unwrap_or_else(|| format!("mod:{from_key}"));
        let norm_target = imp.target_path.replace('.', "::");
        let first_seg = norm_target.split("::").next().unwrap_or(&norm_target);
        let last_seg = norm_target.split("::").last().unwrap_or(&norm_target);

        let target_id = mod_to_id
            .get(&imp.target_path)
            .or_else(|| mod_to_id.get(&norm_target))
            .or_else(|| mod_to_id.get(first_seg))
            .or_else(|| mod_to_id.get(last_seg))
            .cloned();

        if let Some(tid) = target_id {
            if tid != from_id {
                edge_set.insert(DepEdge {
                    from: from_id,
                    to: tid,
                    kind: "import".to_string(),
                    external: false,
                });
            }
        } else {
            let ext_id = format!("ext:{first_seg}");
            nodes.entry(ext_id.clone()).or_insert_with(|| DepNode {
                id: ext_id.clone(),
                kind: "external_module".to_string(),
                label: norm_target.clone(),
                file_path: String::new(),
                symbol_kind: Some(if first_seg == "std" {
                    "std".to_string()
                } else if first_seg == "ui" {
                    "ui".to_string()
                } else {
                    "external".to_string()
                }),
                core_gate_flags: vec![],
            });
            edge_set.insert(DepEdge {
                from: from_id,
                to: ext_id,
                kind: "import".to_string(),
                external: true,
            });
        }
    }

    // 3. Symbol nodes + indexes by simple name and qualified name.
    let mut by_simple: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut by_qualified: BTreeMap<String, String> = BTreeMap::new();
    for sym in &snap.symbols {
        let id = sym.symbol_id.clone();
        by_simple
            .entry(sym.name.clone())
            .or_default()
            .push(id.clone());
        by_qualified.insert(sym.qualified_name.clone(), id.clone());
        nodes.insert(
            id.clone(),
            DepNode {
                id,
                kind: "symbol".to_string(),
                label: sym.qualified_name.clone(),
                file_path: sym.file_path.clone(),
                symbol_kind: Some(sym.kind.clone()),
                core_gate_flags: sym.core_gate_flags.clone(),
            },
        );
        // Containment edge module -> symbol.
        let mod_key = if sym.module_path.is_empty() {
            sym.file_path.clone()
        } else {
            sym.module_path.clone()
        };
        if let Some(mid) = mod_to_id.get(&mod_key) {
            edge_set.insert(DepEdge {
                from: mid.clone(),
                to: sym.symbol_id.clone(),
                kind: "declares".to_string(),
                external: false,
            });
        }
    }

    // 4. Symbol-to-symbol edges: type_ref, call, impl, component_ref.
    for sym in &snap.symbols {
        // Type references.
        for ty in &sym.related_types {
            let base = ty.split('<').next().unwrap_or(ty).trim();
            let norm = base
                .strip_prefix("borrow ")
                .or_else(|| base.strip_prefix("mut "))
                .unwrap_or(base)
                .trim();
            if let Some(target_ids) = resolve_symbol_refs(norm, &by_qualified, &by_simple) {
                for tid in target_ids {
                    if tid != sym.symbol_id {
                        edge_set.insert(DepEdge {
                            from: sym.symbol_id.clone(),
                            to: tid,
                            kind: "type_ref".to_string(),
                            external: false,
                        });
                    }
                }
            }
        }

        // Call edges.
        for callee in &sym.callees {
            let norm = callee.replace('.', "::");
            if let Some(target_ids) = resolve_symbol_refs(&norm, &by_qualified, &by_simple) {
                let edge_kind = if sym.kind == "component" {
                    "component_ref"
                } else {
                    "call"
                };
                for tid in target_ids {
                    if tid != sym.symbol_id {
                        edge_set.insert(DepEdge {
                            from: sym.symbol_id.clone(),
                            to: tid,
                            kind: edge_kind.to_string(),
                            external: false,
                        });
                    }
                }
            }
        }

        // Impl -> self_type / trait / method edges.
        if sym.kind == "impl" {
            for ty in &sym.related_types {
                let base = ty.split('<').next().unwrap_or(ty).trim();
                if let Some(target_ids) = resolve_symbol_refs(base, &by_qualified, &by_simple) {
                    for tid in target_ids {
                        if tid != sym.symbol_id {
                            edge_set.insert(DepEdge {
                                from: sym.symbol_id.clone(),
                                to: tid,
                                kind: "impl".to_string(),
                                external: false,
                            });
                        }
                    }
                }
            }
            for child in &sym.child_names {
                let q = format!("{}::{child}", sym.name);
                if let Some(mid) = by_qualified.get(&q) {
                    edge_set.insert(DepEdge {
                        from: sym.symbol_id.clone(),
                        to: mid.clone(),
                        kind: "impl".to_string(),
                        external: false,
                    });
                }
            }
        }
    }

    let edges: Vec<DepEdge> = edge_set.into_iter().collect();
    DepGraph { nodes, edges }
}

fn resolve_symbol_refs(
    name: &str,
    by_qualified: &BTreeMap<String, String>,
    by_simple: &BTreeMap<String, Vec<String>>,
) -> Option<Vec<String>> {
    if let Some(id) = by_qualified.get(name) {
        return Some(vec![id.clone()]);
    }
    let tail = name.rsplit("::").next().unwrap_or(name);
    if let Some(ids) = by_simple.get(tail) {
        return Some(ids.clone());
    }
    None
}

/// `deps/graph` (`nexa.agent.deps/v1`, `AGENT_API.md` §4.6).
pub fn handle_deps_graph(
    boundary: &WorkspaceBoundary,
    params: &BTreeMap<String, Json>,
    budget: Budget,
) -> Result<MethodOutput, AgentError> {
    let path = opt_str(params, "path")?;
    let scope_path = opt_str(params, "scope_path")?;
    let direction = opt_str(params, "direction")?.unwrap_or_else(|| "both".to_string());
    if !matches!(direction.as_str(), "outbound" | "inbound" | "both") {
        return Err(AgentError::invalid_params(format!(
            "invalid `direction` `{direction}` (expected `outbound`, `inbound`, or `both`)"
        )));
    }
    let depth = opt_u32(params, "depth")?.unwrap_or(2).min(16);
    let cursor_str = opt_str(params, "cursor")?;

    let mut opts = LoadOptions::standard();
    opts.path = path.clone().or_else(|| {
        scope_path
            .as_deref()
            .filter(|s| s.ends_with(".nx"))
            .map(ToString::to_string)
    });
    opts.target = opt_str(params, "target")?;
    opts.features = opt_str_vec(params, "features")?;
    opts.surface = opt_str(params, "surface")?;
    opts.changed_files = parse_changed_files_param(boundary, params.get("changed_files"))?;

    let snap = load_workspace_snapshot(boundary, &opts)?;
    let graph = build_dep_graph(&snap);

    // Select seed nodes within `scope_path` (or all nodes if `scope_path` is None and depth traversal).
    let scoped_nodes: BTreeSet<String> = graph
        .nodes
        .values()
        .filter(|n| matches_scope(&n.file_path, scope_path.as_deref()))
        .map(|n| n.id.clone())
        .collect();

    let (kept_nodes, kept_edges) = if scope_path.is_some() || depth < 16 {
        bfs_slice(&graph, &scoped_nodes, &direction, depth, true)
    } else {
        let all_ids: BTreeSet<String> = graph.nodes.keys().cloned().collect();
        (all_ids, graph.edges.clone())
    };

    let node_jsons: Vec<Json> = kept_nodes
        .iter()
        .filter_map(|id| graph.nodes.get(id))
        .map(|n| {
            let mut obj = vec![
                ("file_path", Json::str(n.file_path.as_str())),
                ("id", Json::str(n.id.as_str())),
                ("kind", Json::str(n.kind.as_str())),
                ("label", Json::str(n.label.as_str())),
            ];
            if let Some(sk) = &n.symbol_kind {
                obj.push(("symbol_kind", Json::str(sk.as_str())));
            }
            if !n.core_gate_flags.is_empty() {
                obj.push((
                    "core_gate_flags",
                    Json::Array(
                        n.core_gate_flags
                            .iter()
                            .map(|g| Json::str(g.as_str()))
                            .collect(),
                    ),
                ));
            }
            Json::object(obj)
        })
        .collect();

    let edge_jsons: Vec<Json> = kept_edges
        .iter()
        .map(|e| {
            Json::object([
                ("external", Json::bool(e.external)),
                ("from", Json::str(e.from.as_str())),
                ("kind", Json::str(e.kind.as_str())),
                ("to", Json::str(e.to.as_str())),
            ])
        })
        .collect();

    let scope_key = format!(
        "deps/graph:{}:{:?}:{direction}:{depth}",
        snap.workspace_digest, scope_path
    );
    let cursor_offset = match &cursor_str {
        Some(c) => parse_cursor(c, &scope_key).map_err(AgentError::invalid_params)?,
        None => 0,
    };
    let item_limit = budget.effective_item_limit(400, 1000);

    let (kept_node_jsons, mut trunc) = truncate_json_array(
        node_jsons,
        ArrayBudgetSpec {
            item_limit,
            cursor_offset,
            cursor_scope: &scope_key,
            max_bytes: budget.effective_max_bytes(),
            envelope_overhead_bytes: 512,
            base_data_overhead_bytes: 256,
            refinement_hint: "pass scope_path, smaller depth, or direction (`outbound`/`inbound`)",
        },
    );
    let kept_id_set: BTreeSet<String> = kept_node_jsons
        .iter()
        .filter_map(|n| n.get("id").and_then(Json::as_str).map(ToString::to_string))
        .collect();
    let filtered_edges: Vec<Json> = edge_jsons
        .into_iter()
        .filter(|e| {
            let f = e.get("from").and_then(Json::as_str).unwrap_or("");
            let t = e.get("to").and_then(Json::as_str).unwrap_or("");
            kept_id_set.contains(f) && kept_id_set.contains(t)
        })
        .collect();

    if filtered_edges.len() > item_limit {
        trunc.truncated = true;
        trunc.reason = Some("max_items");
    }

    let edges_kept: Vec<Json> = filtered_edges.into_iter().take(item_limit).collect();
    let data = Json::object([
        ("depth", Json::uint(depth as u64)),
        ("direction", Json::str(direction)),
        ("edges", Json::Array(edges_kept)),
        ("has_overlay", Json::bool(snap.has_overlay)),
        ("nodes", Json::Array(kept_node_jsons)),
        ("returned_count", Json::uint(trunc.returned_count as u64)),
        ("scope_path", Json::from_opt_str(scope_path.as_deref())),
        ("total_available", Json::uint(trunc.total_available as u64)),
        ("truncated", Json::bool(trunc.truncated)),
    ]);
    Ok(MethodOutput {
        schema: DEPS_SCHEMA_V1,
        data,
        snapshot: snap.snapshot_meta(&scope_key),
        truncation: Some(trunc),
    })
}

/// `deps/slice` (`nexa.agent.dep_slice/v1`, `AGENT_API.md` §4.6).
pub fn handle_deps_slice(
    boundary: &WorkspaceBoundary,
    params: &BTreeMap<String, Json>,
    budget: Budget,
) -> Result<MethodOutput, AgentError> {
    let symbol_ids = opt_str_vec(params, "symbol_ids")?;
    let qualified_names = opt_str_vec(params, "qualified_names")?;
    let scope_path = opt_str(params, "scope_path")?;
    let include_reverse = opt_bool(params, "include_reverse", true)?;
    let max_depth = opt_u32(params, "max_depth")?.unwrap_or(2).min(8);

    let mut opts = LoadOptions::standard();
    opts.path = opt_str(params, "path")?;
    opts.target = opt_str(params, "target")?;
    opts.features = opt_str_vec(params, "features")?;
    opts.surface = opt_str(params, "surface")?;
    opts.changed_files = parse_changed_files_param(boundary, params.get("changed_files"))?;

    if symbol_ids.is_empty() && qualified_names.is_empty() && opts.changed_files.is_empty() {
        return Err(AgentError::invalid_params(
            "deps/slice requires `symbol_ids`, `qualified_names`, or non-empty `changed_files`",
        )
        .with_hint("pass target symbols to compute their dependency slice"));
    }

    let snap = load_workspace_snapshot(boundary, &opts)?;
    let graph = build_dep_graph(&snap);

    let mut seeds: BTreeSet<String> = BTreeSet::new();
    let mut unresolved: Vec<String> = Vec::new();

    for sid in &symbol_ids {
        if graph.nodes.contains_key(sid) {
            seeds.insert(sid.clone());
        } else {
            unresolved.push(sid.clone());
        }
    }
    for qn in &qualified_names {
        let norm = qn.replace('.', "::");
        let found: Vec<String> = snap
            .symbols
            .iter()
            .filter(|s| {
                s.qualified_name == *qn
                    || s.qualified_name == norm
                    || s.name == *qn
                    || s.qualified_name.ends_with(&format!("::{qn}"))
            })
            .map(|s| s.symbol_id.clone())
            .collect();
        if found.is_empty() {
            unresolved.push(qn.clone());
        } else {
            seeds.extend(found);
        }
    }
    if seeds.is_empty() && !opts.changed_files.is_empty() {
        let changed_paths: BTreeSet<&str> = opts.changed_files.keys().map(String::as_str).collect();
        for s in &snap.symbols {
            if changed_paths.contains(s.file_path.as_str())
                && matches_scope(&s.file_path, scope_path.as_deref())
            {
                seeds.insert(s.symbol_id.clone());
            }
        }
    }

    if seeds.is_empty() {
        return Err(
            AgentError::symbol_not_found("no seed symbols matched for deps/slice")
                .with_details(Json::object([(
                    "unresolved",
                    Json::Array(unresolved.iter().map(|u| Json::str(u.as_str())).collect()),
                )]))
                .with_hint("call project/symbols to obtain valid symbol_ids or qualified_names"),
        );
    }

    let dir = if include_reverse { "both" } else { "outbound" };
    let (node_ids, edges) = bfs_slice(&graph, &seeds, dir, max_depth, false);

    let mut related_files: BTreeSet<String> = BTreeSet::new();
    let mut core_gates: BTreeSet<String> = BTreeSet::new();
    let mut node_dtos: Vec<Json> = Vec::new();
    for id in &node_ids {
        if let Some(n) = graph.nodes.get(id) {
            if !n.file_path.is_empty() {
                related_files.insert(n.file_path.clone());
            }
            for g in &n.core_gate_flags {
                core_gates.insert(g.clone());
            }
            node_dtos.push(Json::object([
                (
                    "core_gate_flags",
                    Json::Array(
                        n.core_gate_flags
                            .iter()
                            .map(|g| Json::str(g.as_str()))
                            .collect(),
                    ),
                ),
                ("file_path", Json::str(n.file_path.as_str())),
                ("id", Json::str(n.id.as_str())),
                ("in_slice_seed", Json::bool(seeds.contains(id))),
                ("kind", Json::str(n.kind.as_str())),
                ("label", Json::str(n.label.as_str())),
                (
                    "symbol_kind",
                    n.symbol_kind.as_deref().map_or(Json::Null, Json::str),
                ),
            ]));
        }
    }

    let edge_dtos: Vec<Json> = edges
        .iter()
        .map(|e| {
            Json::object([
                ("external", Json::bool(e.external)),
                ("from", Json::str(e.from.as_str())),
                ("kind", Json::str(e.kind.as_str())),
                ("to", Json::str(e.to.as_str())),
            ])
        })
        .collect();

    let scope_key = format!(
        "deps/slice:{}:{:?}:{:?}",
        snap.workspace_digest, symbol_ids, qualified_names
    );
    let item_limit = budget.effective_item_limit(200, 512);
    let (kept_nodes, trunc) = truncate_json_array(
        node_dtos,
        ArrayBudgetSpec {
            item_limit,
            cursor_offset: 0,
            cursor_scope: &scope_key,
            max_bytes: budget.effective_max_bytes(),
            envelope_overhead_bytes: 512,
            base_data_overhead_bytes: 256,
            refinement_hint: "reduce max_depth or narrow seed symbols",
        },
    );
    let kept_ids: BTreeSet<String> = kept_nodes
        .iter()
        .filter_map(|n| n.get("id").and_then(Json::as_str).map(ToString::to_string))
        .collect();
    let kept_edges: Vec<Json> = edge_dtos
        .into_iter()
        .filter(|e| {
            let f = e.get("from").and_then(Json::as_str).unwrap_or("");
            let t = e.get("to").and_then(Json::as_str).unwrap_or("");
            kept_ids.contains(f) && kept_ids.contains(t)
        })
        .collect();

    let data = Json::object([
        (
            "core_gate_flags",
            Json::Array(core_gates.into_iter().map(Json::str).collect()),
        ),
        ("edges", Json::Array(kept_edges)),
        ("include_reverse", Json::bool(include_reverse)),
        ("max_depth", Json::uint(max_depth as u64)),
        ("nodes", Json::Array(kept_nodes)),
        (
            "related_files",
            Json::Array(related_files.into_iter().map(Json::str).collect()),
        ),
        ("returned_count", Json::uint(trunc.returned_count as u64)),
        (
            "seeds",
            Json::Array(seeds.into_iter().map(Json::str).collect()),
        ),
        ("total_available", Json::uint(trunc.total_available as u64)),
        ("truncated", Json::bool(trunc.truncated)),
        (
            "unresolved",
            Json::Array(unresolved.iter().map(|u| Json::str(u.as_str())).collect()),
        ),
    ]);
    Ok(MethodOutput {
        schema: DEP_SLICE_SCHEMA_V1,
        data,
        snapshot: snap.snapshot_meta(&scope_key),
        truncation: Some(trunc),
    })
}

/// `symbols/changed` (`nexa.agent.changed_symbols/v1`, `AGENT_API.md` §4.11, §5.1 #8).
pub fn handle_symbols_changed(
    boundary: &WorkspaceBoundary,
    params: &BTreeMap<String, Json>,
    budget: Budget,
    baseline_cache: &mut BTreeMap<String, CachedSnapshot>,
) -> Result<MethodOutput, AgentError> {
    let scope_path = opt_str(params, "scope_path")?;
    let baseline_digest = opt_str(params, "baseline_digest")?;
    let baseline_tx_id = opt_str(params, "baseline_tx_id")?;
    let include_impact = opt_bool(params, "include_impact", true)?;
    let cursor_str = opt_str(params, "cursor")?;
    let explicit_limit = opt_u32(params, "limit")?;

    let current_opts = LoadOptions {
        path: opt_str(params, "path")?,
        target: opt_str(params, "target")?,
        features: opt_str_vec(params, "features")?,
        changed_files: parse_changed_files_param(boundary, params.get("changed_files"))?,
        run_sema: false,
        surface: opt_str(params, "surface")?,
    };
    let current_snap = load_workspace_snapshot(boundary, &current_opts)?;
    CachedSnapshot::insert_bounded(baseline_cache, &current_snap);

    // Resolve baseline from stateless `baseline_files`, `.nexa/agent-tx/` `baseline_tx_id`,
    // OR session `baseline_digest` (`AGENT_API.md` §5.1 #6).
    let baseline_snap: CachedSnapshot = if let Some(bf) = params.get("baseline_files") {
        let bf_overlay = parse_baseline_files_param(boundary, Some(bf))?;
        let base_opts = LoadOptions {
            path: current_opts.path.clone(),
            target: current_opts.target.clone(),
            features: current_opts.features.clone(),
            changed_files: bf_overlay,
            run_sema: false,
            surface: current_opts.surface.clone(),
        };
        let loaded = load_workspace_snapshot(boundary, &base_opts)?;
        CachedSnapshot::from_snapshot(&loaded)
    } else if let Some(tx_id) = baseline_tx_id.as_deref() {
        load_baseline_from_tx_id(boundary, &current_snap, &current_opts, tx_id)?
    } else if let Some(digest) = baseline_digest.as_deref() {
        let norm_key = digest.strip_prefix("sha256:").unwrap_or(digest);
        let full_key = format!("sha256:{norm_key}");
        if let Some(cached) = baseline_cache
            .get(digest)
            .or_else(|| baseline_cache.get(&full_key))
            .or_else(|| baseline_cache.get(norm_key))
        {
            cached.clone()
        } else {
            let known: Vec<&str> = baseline_cache.keys().map(String::as_str).collect();
            return Err(AgentError::invalid_params(format!(
                "baseline_digest `{digest}` is not present in this session's snapshot cache (cached: {known:?})"
            ))
            .with_hint("pass stateless `baseline_files`, `baseline_tx_id`, or a cached `workspace_digest`"));
        }
    } else {
        return Err(AgentError::invalid_params(
            "symbols/changed requires `baseline_files`, `baseline_tx_id`, or `baseline_digest`",
        )
        .with_hint(
            "pass `baseline_files`, `baseline_tx_id` (from `.nexa/agent-tx/`), or a `workspace_digest` returned earlier in this session",
        ));
    };

    let (changed_file_entries, changed_symbol_ids, changed_gates) =
        diff_snapshots(&baseline_snap, &current_snap, scope_path.as_deref());

    // Compute bounded impacted symbols (reverse callers / type users of changed symbols).
    let mut impacted_symbols: Vec<Json> = Vec::new();
    if include_impact && !changed_symbol_ids.is_empty() {
        let graph = build_dep_graph(&current_snap);
        let dir = "inbound";
        let (impacted_ids, _) = bfs_slice(&graph, &changed_symbol_ids, dir, 2, false);
        let sym_map: BTreeMap<&str, &SymbolEntry> = current_snap
            .symbols
            .iter()
            .map(|s| (s.symbol_id.as_str(), s))
            .collect();
        for id in impacted_ids {
            if !changed_symbol_ids.contains(&id)
                && let Some(sym) = sym_map.get(id.as_str())
                && matches_scope(&sym.file_path, scope_path.as_deref())
            {
                impacted_symbols.push(Json::object([
                    ("file_path", Json::str(sym.file_path.as_str())),
                    ("qualified_name", Json::str(sym.qualified_name.as_str())),
                    ("symbol_id", Json::str(sym.symbol_id.as_str())),
                ]));
            }
        }
    }

    let total_changed_files = changed_file_entries.len();
    let scope_key = format!(
        "symbols/changed:{}:{}",
        baseline_snap.workspace_digest, current_snap.workspace_digest
    );
    let cursor_offset = match &cursor_str {
        Some(c) => parse_cursor(c, &scope_key).map_err(AgentError::invalid_params)?,
        None => 0,
    };
    let item_limit = budget.effective_item_limit(explicit_limit.map_or(100, |n| n as usize), 512);
    let (kept_files, trunc) = truncate_json_array(
        changed_file_entries,
        ArrayBudgetSpec {
            item_limit,
            cursor_offset,
            cursor_scope: &scope_key,
            max_bytes: budget.effective_max_bytes(),
            envelope_overhead_bytes: 512,
            base_data_overhead_bytes: 256,
            refinement_hint: "pass scope_path to narrow changed symbols",
        },
    );

    let mut fields: Vec<(&str, Json)> = vec![
        (
            "baseline_digest",
            Json::str(baseline_snap.workspace_digest.as_str()),
        ),
        ("changed_files", Json::Array(kept_files)),
        (
            "core_gate_flags",
            Json::Array(changed_gates.into_iter().map(Json::str).collect()),
        ),
        (
            "current_digest",
            Json::str(current_snap.workspace_digest.as_str()),
        ),
        ("impacted_symbols", Json::Array(impacted_symbols)),
        ("returned_count", Json::uint(trunc.returned_count as u64)),
        (
            "total_changed_files",
            Json::uint(total_changed_files as u64),
        ),
        ("total_available", Json::uint(trunc.total_available as u64)),
        ("truncated", Json::bool(trunc.truncated)),
    ];
    if let Some(tx_id) = baseline_tx_id {
        fields.push(("baseline_tx_id", Json::str(tx_id)));
    }
    let data = Json::object(fields);
    Ok(MethodOutput {
        schema: CHANGED_SYMBOLS_SCHEMA_V1,
        data,
        snapshot: current_snap.snapshot_meta(&scope_key),
        truncation: Some(trunc),
    })
}

/// Reconstructs a read-only pre-transaction baseline snapshot from `.nexa/agent-tx/`
/// for `symbols/changed(baseline_tx_id=...)` (`AGENT_API.md` §5.1 #6).
fn load_baseline_from_tx_id(
    boundary: &WorkspaceBoundary,
    current_snap: &WorkspaceSnapshot,
    current_opts: &LoadOptions,
    tx_id: &str,
) -> Result<CachedSnapshot, AgentError> {
    let store = nexa_recovery::TxStore::open(boundary.root()).map_err(|e| {
        AgentError::invalid_params(format!("cannot open `.nexa/agent-tx/`: {}", e.message))
    })?;
    let records = store.read_audit(None).map_err(|e| {
        AgentError::invalid_params(format!(
            "cannot read `.nexa/agent-tx/` audit log: {}",
            e.message
        ))
    })?;
    let Some(rec) = records.into_iter().find(|r| r.tx_id == tx_id) else {
        return Err(AgentError::invalid_params(format!(
            "baseline_tx_id `{tx_id}` not found in `.nexa/agent-tx/audit.jsonl`"
        ))
        .with_hint("verify the tx_id returned by `patch/apply`, `build/incremental`, or `nexa repair audit`"));
    };

    let mut pre_files: BTreeMap<String, String> = BTreeMap::new();
    for f in &current_snap.files {
        pre_files.insert(f.rel_path.clone(), f.content.clone());
    }
    let mut pre_overlay: BTreeMap<String, Option<String>> = current_opts.changed_files.clone();

    for ch in &rec.changes {
        let (target_abs, rel_target) = boundary.resolve_non_secret_path(&ch.path)?;
        let _ = target_abs;
        let (snap_abs, _) = boundary.resolve_non_secret_path(&ch.snapshot_path)?;
        let snap_bytes = std::fs::read(snap_bytes_path(&snap_abs)).map_err(|e| {
            AgentError::invalid_params(format!(
                "cannot read pre-image snapshot `{}` for transaction `{tx_id}`: {e}",
                ch.snapshot_path
            ))
        })?;
        let snap_hex = nexa_codegen::sha256::hex(&snap_bytes);
        let expected_hex = ch
            .preimage_sha256
            .strip_prefix("sha256:")
            .unwrap_or(&ch.preimage_sha256);
        if snap_hex != expected_hex {
            return Err(AgentError::new(
                crate::error::ErrorCode::PreimageMismatch,
                format!(
                    "pre-image snapshot digest mismatch for `{rel_target}` in transaction `{tx_id}`"
                ),
            ));
        }
        let pre_text = String::from_utf8(snap_bytes).map_err(|_| {
            AgentError::invalid_params(format!(
                "pre-image snapshot `{}` for `{rel_target}` is not valid UTF-8",
                ch.snapshot_path
            ))
        })?;
        pre_files.insert(rel_target.clone(), pre_text.clone());
        pre_overlay.insert(rel_target, Some(pre_text));
    }

    let base_opts = LoadOptions {
        path: current_opts.path.clone(),
        target: current_opts.target.clone(),
        features: current_opts.features.clone(),
        changed_files: pre_overlay,
        run_sema: false,
        surface: current_opts.surface.clone(),
    };
    let loaded = load_workspace_snapshot(boundary, &base_opts)?;
    Ok(CachedSnapshot::from_snapshot(&loaded))
}

fn snap_bytes_path(p: &std::path::Path) -> &std::path::Path {
    p
}

/// `compat/check` (`nexa.agent.compat/v1`, `AGENT_API.md` §4.16, §5.1 #10,
/// `COMPATIBILITY_STRATEGY.md`).
#[allow(clippy::too_many_lines)]
pub fn handle_compat_check(
    boundary: &WorkspaceBoundary,
    params: &BTreeMap<String, Json>,
    budget: Budget,
    baseline_cache: &mut BTreeMap<String, CachedSnapshot>,
) -> Result<MethodOutput, AgentError> {
    let scope_path = opt_str(params, "scope_path")?;
    let strict_core_gate = opt_bool(params, "strict_core_gate", true)?;
    let api_paths = opt_str_vec(params, "api_paths")?;

    let opts = LoadOptions {
        path: opt_str(params, "path")?,
        target: opt_str(params, "target")?,
        features: opt_str_vec(params, "features")?,
        changed_files: parse_changed_files_param(boundary, params.get("changed_files"))?,
        run_sema: true,
        surface: opt_str(params, "surface")?,
    };
    let snap = load_workspace_snapshot(boundary, &opts)?;
    CachedSnapshot::insert_bounded(baseline_cache, &snap);

    let mut breaking_changes: Vec<Json> = Vec::new();
    let mut warnings: Vec<Json> = Vec::new();
    let mut triggered_gates: BTreeSet<String> = BTreeSet::new();
    let mut gate_details: Vec<Json> = Vec::new();

    // 1. Parse & semantic errors are always incompatible.
    let parse_err_count = snap
        .parse_diagnostics
        .as_slice()
        .iter()
        .filter(|d| d.severity == nexa_diag::Severity::Error)
        .count();
    if parse_err_count > 0 {
        breaking_changes.push(Json::object([
            ("code", Json::str("COMPAT_PARSE_ERROR")),
            ("count", Json::uint(parse_err_count as u64)),
            (
                ("message"),
                Json::str(format!(
                    "workspace has {parse_err_count} parse error(s); compatibility cannot be certified"
                )),
            ),
            ("severity", Json::str("breaking")),
        ]));
    }
    if let Some(analysis) = &snap.analysis {
        let sema_errs: Vec<&nexa_diag::Diagnostic> = analysis
            .diagnostics
            .as_slice()
            .iter()
            .filter(|d| d.severity == nexa_diag::Severity::Error)
            .collect();
        if !sema_errs.is_empty() {
            breaking_changes.push(Json::object([
                ("code", Json::str("COMPAT_SEMA_ERROR")),
                ("count", Json::uint(sema_errs.len() as u64)),
                (
                    "message",
                    Json::str(format!(
                        "workspace has {} semantic error(s) (first: {} — {})",
                        sema_errs.len(),
                        sema_errs[0].code,
                        sema_errs[0].message
                    )),
                ),
                ("severity", Json::str("breaking")),
            ]));
        }
    }

    // 2. Lockfile drift check (strictly read-only).
    if snap.manifest.is_some() && snap.lockfile_present && !snap.lockfile_in_sync {
        warnings.push(Json::object([
            ("code", Json::str("COMPAT_LOCKFILE_DRIFT")),
            (
                "message",
                Json::str(format!(
                    "nexa.lock is out of sync with nexa.toml ({} difference(s))",
                    snap.lockfile_drift.len()
                )),
            ),
            ("severity", Json::str("warning")),
        ]));
    }

    // 3. Frozen compiler-core gate audit (`COMPATIBILITY_STRATEGY.md` §2–§5,
    // `KNOWN_LIMITATIONS.md`).
    let scoped_symbols: Vec<&SymbolEntry> = snap
        .symbols
        .iter()
        .filter(|s| matches_scope(&s.file_path, scope_path.as_deref()))
        .collect();

    for sym in &scoped_symbols {
        for gate in &sym.core_gate_flags {
            triggered_gates.insert(gate.clone());
            let (desc, oqs) = core_gate_description(gate);
            gate_details.push(Json::object([
                ("affected_symbol", Json::str(sym.qualified_name.as_str())),
                ("affected_span", sym.span.to_json()),
                ("gate", Json::str(gate.as_str())),
                (
                    "open_questions",
                    Json::Array(oqs.iter().map(|q| Json::str(*q)).collect()),
                ),
                ("summary", Json::str(desc)),
            ]));
            if strict_core_gate {
                warnings.push(Json::object([
                    (
                        "code",
                        Json::str(format!("COMPAT_GATE_{}", gate.to_ascii_uppercase())),
                    ),
                    ("gate", Json::str(gate.as_str())),
                    (
                        "message",
                        Json::str(format!(
                            "symbol `{}` triggers open frozen-core gate `{gate}` ({desc})",
                            sym.qualified_name
                        )),
                    ),
                    ("severity", Json::str("warning")),
                    ("span", sym.span.to_json()),
                ]));
            }
        }
    }

    // Check E0603 / State-in-Shared patterns explicitly via AST/model scan.
    for file in &snap.files {
        if !matches_scope(&file.rel_path, scope_path.as_deref()) {
            continue;
        }
        if file.content.contains("Shared<") && file.content.contains("LocalShared<") {
            triggered_gates.insert("e0603_send_gate".to_string());
            warnings.push(Json::object([
                ("code", Json::str("COMPAT_GATE_E0603_SEND")),
                ("file_path", Json::str(file.rel_path.as_str())),
                ("gate", Json::str("e0603_send_gate")),
                ("message", Json::str(
                    "`LocalShared<T>` is !Send/!Sync and cannot cross `Shared<T>` / async boundaries",
                )),
                ("severity", Json::str("warning")),
            ]));
        }
    }

    // 4. NIDL contract validation & optional NIDL compatibility diff.
    let mut nidl_reports: Vec<Json> = Vec::new();
    let mut baseline_snap: Option<CachedSnapshot> = None;
    if let Some(bf) = params.get("baseline_files") {
        let bf_overlay = parse_baseline_files_param(boundary, Some(bf))?;
        let base_opts = LoadOptions {
            path: opts.path.clone(),
            target: opts.target.clone(),
            features: opts.features.clone(),
            changed_files: bf_overlay,
            run_sema: false,
            surface: opts.surface.clone(),
        };
        baseline_snap = Some(CachedSnapshot::from_snapshot(&load_workspace_snapshot(
            boundary, &base_opts,
        )?));
    } else if let Some(digest) = opt_str(params, "baseline_digest")? {
        let norm_key = digest.strip_prefix("sha256:").unwrap_or(&digest);
        if let Some(c) = baseline_cache
            .get(&digest)
            .or_else(|| baseline_cache.get(norm_key))
        {
            baseline_snap = Some(c.clone());
        } else {
            return Err(AgentError::invalid_params(format!(
                "baseline_digest `{digest}` not found in session cache"
            )));
        }
    }

    for (rel, loaded) in &snap.nidl_files {
        if !matches_scope(rel, scope_path.as_deref()) {
            continue;
        }
        triggered_gates.insert("unsafe_ffi_gate".to_string());
        if !loaded.is_ok() {
            for d in &loaded.diagnostics {
                if d.severity == nexa_nidl::ast::Severity::Error {
                    breaking_changes.push(Json::object([
                        ("code", Json::str(d.code)),
                        (
                            "message",
                            Json::str(format!("NIDL error in {rel}: {}", d.message)),
                        ),
                        ("path", Json::str(rel.as_str())),
                        ("severity", Json::str("breaking")),
                    ]));
                }
            }
        }
        if let Some(base) = &baseline_snap
            && let Some(base_text) = base.nidl_texts.get(rel)
        {
            let old_loaded = nexa_nidl::load(base_text, rel);
            let report = nidl_check_compat(&old_loaded.contract, &loaded.contract);
            for ch in &report.changes {
                let (kind_s, is_break) = match ch.kind {
                    ChangeKind::Breaking => ("breaking", true),
                    ChangeKind::AbiBreaking => ("abi_breaking", true),
                    ChangeKind::Compatible => ("compatible", false),
                };
                let item = Json::object([
                    ("kind", Json::str(kind_s)),
                    ("message", Json::str(ch.message.as_str())),
                    ("path", Json::str(rel.as_str())),
                ]);
                if is_break {
                    breaking_changes.push(item.clone());
                } else {
                    warnings.push(item.clone());
                }
            }
            nidl_reports.push(Json::object([
                ("compatible", Json::bool(report.is_compatible())),
                ("path", Json::str(rel.as_str())),
            ]));
        }
    }

    // 5. Public API diff when baseline is supplied (`api_paths` or `pub` surface).
    let api_scope_set: BTreeSet<&str> = api_paths.iter().map(String::as_str).collect();
    let mut api_diff_json = Json::Null;
    if let Some(base) = &baseline_snap {
        let in_api = |file_path: &str| -> bool {
            if !api_scope_set.is_empty() {
                api_scope_set.contains(file_path)
            } else {
                matches_scope(file_path, scope_path.as_deref())
            }
        };
        let base_pub: BTreeMap<(String, String, String), &SymbolEntry> = base
            .symbols
            .iter()
            .filter(|s| {
                (s.visibility == "pub" || s.is_extern_c) && s.kind != "impl" && in_api(&s.file_path)
            })
            .map(|s| {
                (
                    (
                        s.file_path.clone(),
                        s.qualified_name.clone(),
                        s.kind.clone(),
                    ),
                    s,
                )
            })
            .collect();
        let curr_pub: BTreeMap<(String, String, String), &SymbolEntry> = snap
            .symbols
            .iter()
            .filter(|s| {
                (s.visibility == "pub" || s.is_extern_c) && s.kind != "impl" && in_api(&s.file_path)
            })
            .map(|s| {
                (
                    (
                        s.file_path.clone(),
                        s.qualified_name.clone(),
                        s.kind.clone(),
                    ),
                    s,
                )
            })
            .collect();

        let mut added = Vec::new();
        let mut removed = Vec::new();
        let mut sig_changed = Vec::new();

        for (k, cur_sym) in &curr_pub {
            match base_pub.get(k) {
                None => {
                    added.push(Json::object([
                        ("file_path", Json::str(cur_sym.file_path.as_str())),
                        ("qualified_name", Json::str(cur_sym.qualified_name.as_str())),
                        ("signature_pro", Json::str(cur_sym.signature_pro.as_str())),
                    ]));
                }
                Some(old_sym) => {
                    if old_sym.signature_sha256 != cur_sym.signature_sha256 {
                        let entry = Json::object([
                            ("file_path", Json::str(cur_sym.file_path.as_str())),
                            ("new_signature", Json::str(cur_sym.signature_pro.as_str())),
                            ("old_signature", Json::str(old_sym.signature_pro.as_str())),
                            ("qualified_name", Json::str(cur_sym.qualified_name.as_str())),
                        ]);
                        breaking_changes.push(Json::object([
                            ("code", Json::str("COMPAT_API_SIGNATURE_CHANGED")),
                            ("file_path", Json::str(cur_sym.file_path.as_str())),
                            (
                                "message",
                                Json::str(format!(
                                    "public symbol `{}` signature changed: `{}` -> `{}`",
                                    cur_sym.qualified_name,
                                    old_sym.signature_pro,
                                    cur_sym.signature_pro
                                )),
                            ),
                            ("qualified_name", Json::str(cur_sym.qualified_name.as_str())),
                            ("severity", Json::str("breaking")),
                        ]));
                        sig_changed.push(entry);
                    }
                }
            }
        }
        for (k, old_sym) in &base_pub {
            if !curr_pub.contains_key(k) {
                removed.push(Json::object([
                    ("file_path", Json::str(old_sym.file_path.as_str())),
                    ("old_signature", Json::str(old_sym.signature_pro.as_str())),
                    ("qualified_name", Json::str(old_sym.qualified_name.as_str())),
                ]));
                breaking_changes.push(Json::object([
                    ("code", Json::str("COMPAT_API_SYMBOL_REMOVED")),
                    ("file_path", Json::str(old_sym.file_path.as_str())),
                    (
                        "message",
                        Json::str(format!(
                            "public symbol `{}` (`{}`) was removed",
                            old_sym.qualified_name, old_sym.signature_pro
                        )),
                    ),
                    ("qualified_name", Json::str(old_sym.qualified_name.as_str())),
                    ("severity", Json::str("breaking")),
                ]));
            }
        }

        api_diff_json = Json::object([
            ("added", Json::Array(added)),
            ("baseline_digest", Json::str(base.workspace_digest.as_str())),
            ("removed", Json::Array(removed)),
            ("signature_changed", Json::Array(sig_changed)),
        ]);
    }

    let compatible = breaking_changes.is_empty();
    let scope_key = format!("compat/check:{}", snap.workspace_digest);
    let item_limit = budget.effective_item_limit(200, 512);
    let (kept_breaking, trunc) = truncate_json_array(
        breaking_changes,
        ArrayBudgetSpec {
            item_limit,
            cursor_offset: 0,
            cursor_scope: &scope_key,
            max_bytes: budget.effective_max_bytes(),
            envelope_overhead_bytes: 512,
            base_data_overhead_bytes: 512,
            refinement_hint: "pass scope_path or api_paths to narrow compatibility check",
        },
    );

    let data = Json::object([
        ("api_diff", api_diff_json),
        ("arbitrary_production_claim", Json::bool(false)),
        ("breaking_changes", Json::Array(kept_breaking)),
        (
            "claim_scope",
            Json::str("static_compatibility_and_frozen_core_gate_audit"),
        ),
        ("compatible", Json::bool(compatible)),
        (
            ("core_gates"),
            Json::object([
                ("core_gates_open", Json::bool(true)),
                ("details", Json::Array(gate_details)),
                (
                    "frozen_crates",
                    Json::Array(vec![
                        Json::str("nexa-parser"),
                        Json::str("nexa-sema"),
                        Json::str("nexa-hir"),
                    ]),
                ),
                (
                    "triggered",
                    Json::Array(triggered_gates.into_iter().map(Json::str).collect()),
                ),
            ]),
        ),
        ("nidl_reports", Json::Array(nidl_reports)),
        ("returned_count", Json::uint(trunc.returned_count as u64)),
        (
            "surface_profiles",
            Json::Array(vec![Json::str("compact"), Json::str("pro")]),
        ),
        ("truncated", Json::bool(trunc.truncated)),
        ("warnings", Json::Array(warnings)),
    ]);

    Ok(MethodOutput {
        schema: COMPAT_SCHEMA_V1,
        data,
        snapshot: snap.snapshot_meta(&scope_key),
        truncation: Some(trunc),
    })
}

/// Compares two snapshots and returns `(changed_file_dtos, changed_symbol_ids, changed_core_gates)`,
/// omitting unchanged files (`AGENT_API.md` §5.1 #8).
fn diff_snapshots(
    baseline: &CachedSnapshot,
    current: &WorkspaceSnapshot,
    scope_path: Option<&str>,
) -> (Vec<Json>, BTreeSet<String>, BTreeSet<String>) {
    let base_by_file: BTreeMap<&str, BTreeMap<(&str, &str, &str), &SymbolEntry>> = {
        let mut m: BTreeMap<&str, BTreeMap<(&str, &str, &str), &SymbolEntry>> = BTreeMap::new();
        for s in &baseline.symbols {
            m.entry(s.file_path.as_str()).or_default().insert(
                (s.qualified_name.as_str(), s.kind.as_str(), s.name.as_str()),
                s,
            );
        }
        m
    };
    let curr_by_file: BTreeMap<&str, BTreeMap<(&str, &str, &str), &SymbolEntry>> = {
        let mut m: BTreeMap<&str, BTreeMap<(&str, &str, &str), &SymbolEntry>> = BTreeMap::new();
        for s in &current.symbols {
            m.entry(s.file_path.as_str()).or_default().insert(
                (s.qualified_name.as_str(), s.kind.as_str(), s.name.as_str()),
                s,
            );
        }
        m
    };

    // Detect moved symbols across files (same qualified_name + kind + signature_sha256).
    let mut base_global: BTreeMap<(&str, &str, &str), &SymbolEntry> = BTreeMap::new();
    for s in &baseline.symbols {
        base_global.insert(
            (
                s.qualified_name.as_str(),
                s.kind.as_str(),
                s.signature_sha256.as_str(),
            ),
            s,
        );
    }
    let mut curr_global: BTreeMap<(&str, &str, &str), &SymbolEntry> = BTreeMap::new();
    for s in &current.symbols {
        curr_global.insert(
            (
                s.qualified_name.as_str(),
                s.kind.as_str(),
                s.signature_sha256.as_str(),
            ),
            s,
        );
    }

    let mut all_files: BTreeSet<String> = BTreeSet::new();
    for k in baseline.files.keys() {
        if matches_scope(k, scope_path) {
            all_files.insert(k.clone());
        }
    }
    for f in &current.files {
        if matches_scope(&f.rel_path, scope_path) {
            all_files.insert(f.rel_path.clone());
        }
    }

    let mut changed_file_dtos = Vec::new();
    let mut changed_symbol_ids = BTreeSet::new();
    let mut changed_gates = BTreeSet::new();

    for fp in all_files {
        let base_text = baseline.files.get(&fp);
        let curr_file = current.file_by_path(&fp);
        let curr_text = curr_file.map(|f| f.content.as_str());

        if base_text.map(String::as_str) == curr_text {
            // Unchanged file — MUST be omitted (`AGENT_API.md` §5.1 #8).
            continue;
        }

        let mut sym_changes: Vec<Json> = Vec::new();
        let empty_map = BTreeMap::new();
        let b_syms = base_by_file.get(fp.as_str()).unwrap_or(&empty_map);
        let c_syms = curr_by_file.get(fp.as_str()).unwrap_or(&empty_map);

        // Added / modified / moved-in symbols.
        for (k, cs) in c_syms {
            for g in &cs.core_gate_flags {
                changed_gates.insert(g.clone());
            }
            match b_syms.get(k) {
                None => {
                    if let Some(old_in_other) = base_global.get(&(
                        cs.qualified_name.as_str(),
                        cs.kind.as_str(),
                        cs.signature_sha256.as_str(),
                    )) {
                        sym_changes.push(Json::object([
                            ("change", Json::str("moved")),
                            ("from_path", Json::str(old_in_other.file_path.as_str())),
                            ("kind", Json::str(cs.kind.as_str())),
                            ("new_signature", Json::str(cs.signature_pro.as_str())),
                            ("old_path", Json::str(old_in_other.file_path.as_str())),
                            ("qualified_name", Json::str(cs.qualified_name.as_str())),
                            ("symbol_id", Json::str(cs.symbol_id.as_str())),
                        ]));
                    } else {
                        sym_changes.push(Json::object([
                            ("change", Json::str("added")),
                            ("kind", Json::str(cs.kind.as_str())),
                            ("new_signature", Json::str(cs.signature_pro.as_str())),
                            ("qualified_name", Json::str(cs.qualified_name.as_str())),
                            ("symbol_id", Json::str(cs.symbol_id.as_str())),
                        ]));
                    }
                    changed_symbol_ids.insert(cs.symbol_id.clone());
                }
                Some(bs) => {
                    if bs.signature_sha256 != cs.signature_sha256 {
                        sym_changes.push(Json::object([
                            ("change", Json::str("signature_changed")),
                            ("kind", Json::str(cs.kind.as_str())),
                            ("new_signature", Json::str(cs.signature_pro.as_str())),
                            ("old_signature", Json::str(bs.signature_pro.as_str())),
                            ("qualified_name", Json::str(cs.qualified_name.as_str())),
                            ("symbol_id", Json::str(cs.symbol_id.as_str())),
                        ]));
                        changed_symbol_ids.insert(cs.symbol_id.clone());
                    } else if bs.body_sha256 != cs.body_sha256 {
                        sym_changes.push(Json::object([
                            ("change", Json::str("body_changed")),
                            ("kind", Json::str(cs.kind.as_str())),
                            ("new_signature", Json::str(cs.signature_pro.as_str())),
                            ("old_signature", Json::str(bs.signature_pro.as_str())),
                            ("qualified_name", Json::str(cs.qualified_name.as_str())),
                            ("symbol_id", Json::str(cs.symbol_id.as_str())),
                        ]));
                        changed_symbol_ids.insert(cs.symbol_id.clone());
                    }
                }
            }
        }
        // Removed / moved-out symbols.
        for (k, bs) in b_syms {
            if !c_syms.contains_key(k) {
                let moved_out = curr_global.contains_key(&(
                    bs.qualified_name.as_str(),
                    bs.kind.as_str(),
                    bs.signature_sha256.as_str(),
                ));
                if !moved_out {
                    sym_changes.push(Json::object([
                        ("change", Json::str("removed")),
                        ("kind", Json::str(bs.kind.as_str())),
                        ("old_signature", Json::str(bs.signature_pro.as_str())),
                        ("qualified_name", Json::str(bs.qualified_name.as_str())),
                        ("symbol_id", Json::str(bs.symbol_id.as_str())),
                    ]));
                }
            }
        }

        let file_status = match (base_text.is_some(), curr_text.is_some()) {
            (false, true) => "added",
            (true, false) => "deleted",
            _ => "modified",
        };
        sym_changes.sort_by(|a, b| {
            let qa = a.get("qualified_name").and_then(Json::as_str).unwrap_or("");
            let qb = b.get("qualified_name").and_then(Json::as_str).unwrap_or("");
            qa.cmp(qb)
        });

        changed_file_dtos.push(Json::object([
            ("file_status", Json::str(file_status)),
            ("path", Json::str(fp.as_str())),
            ("symbols", Json::Array(sym_changes)),
        ]));
    }

    (changed_file_dtos, changed_symbol_ids, changed_gates)
}

/// Parses `baseline_files` in either array form `[{ path, content }]` or object
/// map `{ "path": "content" | null }` (`AGENT_API.md` §4.11).
pub fn parse_baseline_files_param(
    boundary: &WorkspaceBoundary,
    raw: Option<&Json>,
) -> Result<BTreeMap<String, Option<String>>, AgentError> {
    parse_changed_files_param(boundary, raw)
}

fn bfs_slice(
    graph: &DepGraph,
    seeds: &BTreeSet<String>,
    direction: &str,
    max_depth: u32,
    include_module_declared_symbols: bool,
) -> (BTreeSet<String>, Vec<DepEdge>) {
    let mut out_adj: BTreeMap<&str, Vec<&DepEdge>> = BTreeMap::new();
    let mut in_adj: BTreeMap<&str, Vec<&DepEdge>> = BTreeMap::new();
    for e in &graph.edges {
        out_adj.entry(e.from.as_str()).or_default().push(e);
        in_adj.entry(e.to.as_str()).or_default().push(e);
    }

    let mut visited: BTreeSet<String> = seeds.clone();
    let mut queue: VecDeque<(String, u32)> = seeds.iter().cloned().map(|s| (s, 0)).collect();
    let mut edge_set: BTreeSet<DepEdge> = BTreeSet::new();

    while let Some((node, d)) = queue.pop_front() {
        if d >= max_depth {
            continue;
        }
        if (direction == "outbound" || direction == "both")
            && let Some(edges) = out_adj.get(node.as_str())
        {
            for e in edges {
                if !include_module_declared_symbols && e.kind == "declares" {
                    continue;
                }
                edge_set.insert((*e).clone());
                if visited.insert(e.to.clone()) {
                    queue.push_back((e.to.clone(), d + 1));
                }
            }
        }
        if (direction == "inbound" || direction == "both")
            && let Some(edges) = in_adj.get(node.as_str())
        {
            for e in edges {
                if !include_module_declared_symbols && e.kind == "declares" {
                    continue;
                }
                edge_set.insert((*e).clone());
                if visited.insert(e.from.clone()) {
                    queue.push_back((e.from.clone(), d + 1));
                }
            }
        }
    }

    (visited, edge_set.into_iter().collect())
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

fn core_gate_description(gate: &str) -> (&'static str, &'static [&'static str]) {
    match gate {
        "async_codegen_gate" => (
            "Async lowering/codegen remains open (OQ-CG-03 / OQ-AS-01).",
            &["OQ-CG-03", "OQ-AS-01"],
        ),
        "noncopy_clone_gate" => (
            "Non-Copy/Clone ownership & move rules remain open (OQ-MEM-01..03).",
            &["OQ-MEM-01", "OQ-MEM-02", "OQ-MEM-03"],
        ),
        "e0603_send_gate" => (
            "E0603 Send/Sync crossing rules remain open (OQ-MEM-04).",
            &["OQ-MEM-04"],
        ),
        "state_enum_gate" => (
            "UI state enum exhaustiveness & transitions remain open (OQ-ST-01..03).",
            &["OQ-ST-01", "OQ-ST-02", "OQ-ST-03"],
        ),
        "unsafe_ffi_gate" => (
            "Unsafe / C-ABI / FFI surface requires explicit audit (OQ-FFI-01..02).",
            &["OQ-FFI-01", "OQ-FFI-02"],
        ),
        "preview_subset_boundary" => (
            "Preview subset excludes navigation/side-effectful externs (OQ-PRV-01..04).",
            &["OQ-PRV-01", "OQ-PRV-02", "OQ-PRV-03", "OQ-PRV-04"],
        ),
        _ => ("Frozen compiler-core gate triggered.", &[]),
    }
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

fn opt_bool(params: &BTreeMap<String, Json>, key: &str, default: bool) -> Result<bool, AgentError> {
    match params.get(key) {
        None | Some(Json::Null) => Ok(default),
        Some(Json::Bool(b)) => Ok(*b),
        Some(_) => Err(AgentError::invalid_params(format!(
            "`{key}` must be a boolean when present"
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
