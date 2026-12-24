//! NACR Stage C: Failure isolation across packages, modules/files, and UI components
//! (`RECOVERY_ENGINE.md §4`, `ADR-0031`, `ADR-0043`).
//!
//! Built strictly over the public APIs of `nexa-parser`, `nexa-ast`, `nexa-sema`,
//! `nexa-source`, `nexa-diag`, and `nexa-build::recovery_state` without editing frozen
//! `nexa-parser`, `nexa-sema`, or `nexa-hir` (`OQ-REC-02` remains explicitly OPEN).
//!
//! Hard invariants:
//! 1. Failed-unit diagnostics are ALWAYS preserved verbatim (never suppressed).
//! 2. Blast radius is explicitly reported via `skipped_due_to` (failed unit -> dependent
//!    units skipped); dependents of failed units are NEVER reported as verified `COMPLETE`.
//! 3. Independent units whose transitive dependency closure is error-free MAY complete
//!    under `--keep-going` / `--allow-partial`.
//! 4. Produces normative Stage D [`BuildStateReport`] (`nexa.nacr.build_state/v1`).

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use nexa_ast::{ComponentBody, Item, ItemKind, Program, Surface, ViewBlock, ViewEntry, ViewNode};
use nexa_build::{BuildState, BuildStateReport, DiagnosticSummary};
use nexa_diag::{Diagnostic, Diagnostics, Severity, Stage};
use nexa_parser::parse;
use nexa_sema::model::SourceUnit;
use nexa_sema::{AnalysisConfig, analyze_full_with_config};
use nexa_source::{SourceMap, Span};

/// One source file input for isolated checking (`rel_path`, UTF-8 source, syntax surface).
#[derive(Clone, Debug)]
pub struct SourceFileSpec {
    /// Workspace-relative path (e.g. `"src/main.nx"`).
    pub rel_path: String,
    /// UTF-8 source text.
    pub source: String,
    /// Syntax surface (`Compact`, `Pro`, or `Mixed`).
    pub surface: Surface,
}

impl SourceFileSpec {
    /// Creates a new [`SourceFileSpec`].
    #[must_use]
    pub fn new(rel_path: impl Into<String>, source: impl Into<String>, surface: Surface) -> Self {
        Self {
            rel_path: rel_path.into(),
            source: source.into(),
            surface,
        }
    }
}

/// One package node in a workspace package DAG (`RECOVERY_ENGINE.md §4.1.1`).
#[derive(Clone, Debug)]
pub struct PackageUnitSpec {
    /// Package name (e.g. `"app"`, `"core"`, `"broken_util"`).
    pub name: String,
    /// Direct dependency package names.
    pub deps: Vec<String>,
    /// Source files belonging to this package.
    pub files: Vec<SourceFileSpec>,
}

impl PackageUnitSpec {
    /// Creates a new [`PackageUnitSpec`].
    #[must_use]
    pub fn new(name: impl Into<String>, deps: Vec<String>, files: Vec<SourceFileSpec>) -> Self {
        Self {
            name: name.into(),
            deps,
            files,
        }
    }
}

/// Outcome status of an isolated unit (package, file/module, or component).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum IsolationStatus {
    /// Checked cleanly with zero errors.
    Complete,
    /// Failed with preserved diagnostics.
    Failed,
    /// Skipped because an upstream dependency failed (`skipped_due_to`).
    SkippedDueToFailedDependency,
}

impl IsolationStatus {
    /// Wire string (`"complete"`, `"failed"`, `"skipped_due_to_failed_dependency"`).
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Complete => "complete",
            Self::Failed => "failed",
            Self::SkippedDueToFailedDependency => "skipped_due_to_failed_dependency",
        }
    }
}

/// Preserved diagnostic tagged with its originating unit/file.
#[derive(Clone, Debug)]
pub struct UnitDiagnostic {
    /// Unit identifier (package, file, or component name).
    pub unit: String,
    /// Source file relative path.
    pub rel_path: String,
    /// Underlying compiler diagnostic (never suppressed).
    pub diagnostic: Diagnostic,
}

/// Result for one isolated package in a workspace DAG.
#[derive(Clone, Debug)]
pub struct PackageCheckOutcome {
    /// Package name.
    pub name: String,
    /// Isolation status.
    pub status: IsolationStatus,
    /// Failed upstream dependencies if skipped.
    pub skipped_due_to: Vec<String>,
    /// All preserved diagnostics from this package.
    pub diagnostics: Vec<UnitDiagnostic>,
}

/// Aggregate Stage C result for workspace package DAG isolation.
#[derive(Clone, Debug)]
pub struct PackageIsolationReport {
    /// Deterministic topological order of packages checked.
    pub package_order: Vec<String>,
    /// Per-package outcomes.
    pub outcomes: Vec<PackageCheckOutcome>,
    /// Normative Stage D build state report (`nexa.nacr.build_state/v1`).
    pub build_state: BuildStateReport,
}

/// Result for one isolated file/module inside a package.
#[derive(Clone, Debug)]
pub struct FileCheckOutcome {
    /// Relative file path.
    pub rel_path: String,
    /// Isolation status.
    pub status: IsolationStatus,
    /// Direct/transitive failed dependencies if skipped.
    pub skipped_due_to: Vec<String>,
    /// Module/file names this file explicitly depends on within the input set.
    pub module_deps: Vec<String>,
    /// Preserved diagnostics for this file.
    pub diagnostics: Vec<UnitDiagnostic>,
}

/// Aggregate Stage C result for `--keep-going` intra-package module/file isolation.
#[derive(Clone, Debug)]
pub struct ModuleIsolationReport {
    /// Deterministic topological order of files checked.
    pub file_order: Vec<String>,
    /// Per-file outcomes.
    pub outcomes: Vec<FileCheckOutcome>,
    /// Normative Stage D build state report (`nexa.nacr.build_state/v1`).
    pub build_state: BuildStateReport,
}

/// Result for one isolated UI component inside a source file.
#[derive(Clone, Debug)]
pub struct ComponentCheckOutcome {
    /// Component name.
    pub component: String,
    /// Isolation status (`Complete` for healthy, `Failed` if own error, `SkippedDueToFailedDependency` if upstream component/helper failed).
    pub status: IsolationStatus,
    /// Transitive dependency names (components & helpers referenced by this component).
    pub dependency_closure: Vec<String>,
    /// Failed dependency names if skipped.
    pub skipped_due_to: Vec<String>,
    /// Preserved diagnostics relevant to this component.
    pub diagnostics: Vec<UnitDiagnostic>,
    /// Whether this component may be rendered under `--allow-partial`.
    pub previewable: bool,
}

/// Aggregate Stage C result for `--allow-partial` UI component isolation.
#[derive(Clone, Debug)]
pub struct ComponentIsolationReport {
    /// Source file relative path.
    pub rel_path: String,
    /// All components discovered in source order.
    pub outcomes: Vec<ComponentCheckOutcome>,
    /// Preserved file-level / unattributed diagnostics (never suppressed).
    pub file_diagnostics: Vec<UnitDiagnostic>,
    /// Whether at least one healthy previewable component exists (or file has zero errors).
    pub root_preview_usable: bool,
    /// Normative Stage D build state report (`nexa.nacr.build_state/v1`).
    pub build_state: BuildStateReport,
}

/// Isolates failures across independent packages in a workspace DAG (`RECOVERY_ENGINE.md §4.1.1`).
///
/// Independent packages whose transitive dependency subgraph contains no failed package
/// continue checking and complete cleanly; packages depending on a failed package are
/// explicitly recorded in `skipped_due_to` and NEVER reported as `COMPLETE`.
#[must_use]
pub fn isolate_package_dag(packages: &[PackageUnitSpec], command: &str) -> PackageIsolationReport {
    let mut by_name: BTreeMap<String, &PackageUnitSpec> = BTreeMap::new();
    for pkg in packages {
        by_name.insert(pkg.name.clone(), pkg);
    }

    // Deterministic Kahn topological sort (lexicographical tie-breaking).
    let (order, cycle_nodes) = topo_sort_packages(&by_name);

    let mut outcomes_map: BTreeMap<String, PackageCheckOutcome> = BTreeMap::new();
    let mut failed_set: BTreeSet<String> = BTreeSet::new();
    let mut completed_units: Vec<String> = Vec::new();
    let mut failed_units: Vec<String> = Vec::new();
    let mut skipped_due_to: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut total_errors = 0usize;
    let mut total_warnings = 0usize;

    // Any package caught in a dependency cycle fails cleanly with E0120.
    for cyc in cycle_nodes {
        failed_set.insert(cyc.clone());
        failed_units.push(cyc.clone());
        total_errors += 1;
        let diags = vec![UnitDiagnostic {
            unit: cyc.clone(),
            rel_path: "nexa.toml".to_string(),
            diagnostic: Diagnostic::error(
                "E0120",
                Stage::Resolve,
                Span::new(nexa_source::FileId(0), 0, 0),
                format!("package `{cyc}` participates in a dependency cycle"),
            ),
        }];
        outcomes_map.insert(
            cyc.clone(),
            PackageCheckOutcome {
                name: cyc,
                status: IsolationStatus::Failed,
                skipped_due_to: Vec::new(),
                diagnostics: diags,
            },
        );
    }

    for name in &order {
        let Some(pkg) = by_name.get(name) else {
            continue;
        };
        // Check if any direct/transitive dependency failed or was skipped.
        let mut blocking_deps: BTreeSet<String> = BTreeSet::new();
        let mut queue: VecDeque<&str> = pkg.deps.iter().map(String::as_str).collect();
        let mut visited: BTreeSet<&str> = BTreeSet::new();
        while let Some(dep) = queue.pop_front() {
            if !visited.insert(dep) {
                continue;
            }
            if failed_set.contains(dep) {
                blocking_deps.insert(dep.to_string());
            }
            if let Some(dep_pkg) = by_name.get(dep) {
                for grand in &dep_pkg.deps {
                    queue.push_back(grand.as_str());
                }
            }
        }

        if !blocking_deps.is_empty() {
            let deps_vec: Vec<String> = blocking_deps.into_iter().collect();
            failed_set.insert(name.clone());
            failed_units.push(name.clone());
            skipped_due_to.insert(name.clone(), deps_vec.clone());
            outcomes_map.insert(
                name.clone(),
                PackageCheckOutcome {
                    name: name.clone(),
                    status: IsolationStatus::SkippedDueToFailedDependency,
                    skipped_due_to: deps_vec,
                    diagnostics: Vec::new(),
                },
            );
            continue;
        }

        // Check this package's files in isolation.
        let (ok, diags) = check_files_isolated(&pkg.files, name);
        let err_cnt = diags
            .iter()
            .filter(|d| d.diagnostic.severity == Severity::Error)
            .count();
        let warn_cnt = diags
            .iter()
            .filter(|d| d.diagnostic.severity == Severity::Warning)
            .count();
        total_errors += err_cnt;
        total_warnings += warn_cnt;

        if ok {
            completed_units.push(name.clone());
            outcomes_map.insert(
                name.clone(),
                PackageCheckOutcome {
                    name: name.clone(),
                    status: IsolationStatus::Complete,
                    skipped_due_to: Vec::new(),
                    diagnostics: diags,
                },
            );
        } else {
            failed_set.insert(name.clone());
            failed_units.push(name.clone());
            outcomes_map.insert(
                name.clone(),
                PackageCheckOutcome {
                    name: name.clone(),
                    status: IsolationStatus::Failed,
                    skipped_due_to: Vec::new(),
                    diagnostics: diags,
                },
            );
        }
    }

    let mut package_order = order;
    for cyc in &failed_units {
        if !package_order.contains(cyc) {
            package_order.push(cyc.clone());
        }
    }
    let outcomes: Vec<PackageCheckOutcome> = package_order
        .iter()
        .filter_map(|n| outcomes_map.remove(n))
        .collect();

    let state = if failed_units.is_empty() {
        BuildState::Complete
    } else if !completed_units.is_empty() {
        BuildState::Degraded
    } else {
        BuildState::Failed
    };

    let failed_diag_names: Vec<String> = outcomes
        .iter()
        .filter(|o| o.status == IsolationStatus::Failed)
        .map(|o| o.name.clone())
        .collect();
    let skipped_diag_names: Vec<String> = outcomes
        .iter()
        .filter(|o| o.status == IsolationStatus::SkippedDueToFailedDependency)
        .map(|o| o.name.clone())
        .collect();

    let build_state = BuildStateReport::new(
        command,
        state,
        true,
        DiagnosticSummary {
            error_count: total_errors,
            warning_count: total_warnings,
            failed_units: failed_diag_names,
            skipped_units: skipped_diag_names,
        },
        completed_units,
        failed_units,
        skipped_due_to,
        None,
    );

    PackageIsolationReport {
        package_order,
        outcomes,
        build_state,
    }
}

/// Isolates failures across independent modules/files inside a package (`nexa check --keep-going`,
/// `RECOVERY_ENGINE.md §4.1.1–§4.1.3`).
///
/// Failed files retain ALL diagnostics verbatim; files with a dependency edge to a failed
/// file are marked `SkippedDueToFailedDependency` with explicit `skipped_due_to`; independent
/// files still run full parse + semantic checks.
#[must_use]
pub fn isolate_source_files(files: &[SourceFileSpec], command: &str) -> ModuleIsolationReport {
    // Parse every file once to discover declared module stems and explicit `mod`/`use` edges.
    let mut parsed_files: BTreeMap<String, (Program, Diagnostics)> = BTreeMap::new();
    let mut stem_to_paths: BTreeMap<String, Vec<String>> = BTreeMap::new();

    for spec in files {
        let mut sources = SourceMap::new();
        let fid = sources.add_file(&spec.rel_path, spec.source.as_str());
        let parsed = parse(fid, &spec.source, spec.surface);
        let stem = module_stem(&spec.rel_path);
        stem_to_paths
            .entry(stem)
            .or_default()
            .push(spec.rel_path.clone());
        parsed_files.insert(spec.rel_path.clone(), (parsed.program, parsed.diagnostics));
    }

    // Build intra-package file dependency edges.
    let path_set: BTreeSet<String> = files.iter().map(|f| f.rel_path.clone()).collect();
    let mut file_deps: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for spec in files {
        let mut deps = BTreeSet::new();
        if let Some((prog, _)) = parsed_files.get(&spec.rel_path) {
            for dep_stem in extract_module_dep_stems(prog) {
                // Resolve against explicit paths first, then module stem.
                for cand in [
                    format!("{dep_stem}.nx"),
                    format!("{dep_stem}/mod.nx"),
                    format!("src/{dep_stem}.nx"),
                    format!("src/{dep_stem}/mod.nx"),
                ] {
                    if cand != spec.rel_path && path_set.contains(&cand) {
                        deps.insert(cand);
                    }
                }
                if let Some(paths) = stem_to_paths.get(&dep_stem) {
                    for p in paths {
                        if p != &spec.rel_path {
                            deps.insert(p.clone());
                        }
                    }
                }
            }
        }
        file_deps.insert(spec.rel_path.clone(), deps.into_iter().collect());
    }

    let order = topo_sort_files(&path_set, &file_deps);
    let mut file_order = order.order;
    for cyc in order.cycles {
        if !file_order.contains(&cyc) {
            file_order.push(cyc);
        }
    }

    let spec_map: BTreeMap<&str, &SourceFileSpec> =
        files.iter().map(|f| (f.rel_path.as_str(), f)).collect();
    let mut outcomes_map: BTreeMap<String, FileCheckOutcome> = BTreeMap::new();
    let mut failed_or_skipped: BTreeSet<String> = BTreeSet::new();
    let mut completed_units: Vec<String> = Vec::new();
    let mut failed_units: Vec<String> = Vec::new();
    let mut skipped_due_to: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut total_errors = 0usize;
    let mut total_warnings = 0usize;

    for path in &file_order {
        let Some(spec) = spec_map.get(path.as_str()) else {
            continue;
        };
        let direct_deps = file_deps.get(path).cloned().unwrap_or_default();

        // Collect all failed upstream dependencies transitively.
        let mut blocking: BTreeSet<String> = BTreeSet::new();
        let mut queue: VecDeque<&str> = direct_deps.iter().map(String::as_str).collect();
        let mut visited: BTreeSet<&str> = BTreeSet::new();
        while let Some(dep) = queue.pop_front() {
            if !visited.insert(dep) {
                continue;
            }
            if failed_or_skipped.contains(dep) {
                blocking.insert(dep.to_string());
            }
            if let Some(grand) = file_deps.get(dep) {
                for g in grand {
                    queue.push_back(g.as_str());
                }
            }
        }

        if !blocking.is_empty() {
            let deps_vec: Vec<String> = blocking.into_iter().collect();
            failed_or_skipped.insert(path.clone());
            failed_units.push(path.clone());
            skipped_due_to.insert(path.clone(), deps_vec.clone());
            outcomes_map.insert(
                path.clone(),
                FileCheckOutcome {
                    rel_path: path.clone(),
                    status: IsolationStatus::SkippedDueToFailedDependency,
                    skipped_due_to: deps_vec,
                    module_deps: direct_deps,
                    diagnostics: Vec::new(),
                },
            );
            continue;
        }

        let (_, parse_diags) = parsed_files.get(path).expect("parsed file exists");
        let mut unit_diags: Vec<UnitDiagnostic> = parse_diags
            .as_slice()
            .iter()
            .cloned()
            .map(|d| UnitDiagnostic {
                unit: path.clone(),
                rel_path: path.clone(),
                diagnostic: d,
            })
            .collect();

        let has_parse_err = unit_diags
            .iter()
            .any(|d| d.diagnostic.severity == Severity::Error);

        if !has_parse_err {
            // Run full semantic check in isolation on this file (`nexa-sema` public API).
            let sema_diags = run_sema_single_file(spec);
            for d in sema_diags {
                unit_diags.push(UnitDiagnostic {
                    unit: path.clone(),
                    rel_path: path.clone(),
                    diagnostic: d,
                });
            }
        }

        let err_cnt = unit_diags
            .iter()
            .filter(|d| d.diagnostic.severity == Severity::Error)
            .count();
        let warn_cnt = unit_diags
            .iter()
            .filter(|d| d.diagnostic.severity == Severity::Warning)
            .count();
        total_errors += err_cnt;
        total_warnings += warn_cnt;

        if err_cnt == 0 {
            completed_units.push(path.clone());
            outcomes_map.insert(
                path.clone(),
                FileCheckOutcome {
                    rel_path: path.clone(),
                    status: IsolationStatus::Complete,
                    skipped_due_to: Vec::new(),
                    module_deps: direct_deps,
                    diagnostics: unit_diags,
                },
            );
        } else {
            failed_or_skipped.insert(path.clone());
            failed_units.push(path.clone());
            outcomes_map.insert(
                path.clone(),
                FileCheckOutcome {
                    rel_path: path.clone(),
                    status: IsolationStatus::Failed,
                    skipped_due_to: Vec::new(),
                    module_deps: direct_deps,
                    diagnostics: unit_diags,
                },
            );
        }
    }

    let outcomes: Vec<FileCheckOutcome> = file_order
        .iter()
        .filter_map(|p| outcomes_map.remove(p))
        .collect();

    let state = if failed_units.is_empty() {
        BuildState::Complete
    } else if !completed_units.is_empty() {
        BuildState::Degraded
    } else {
        BuildState::Failed
    };

    let failed_diag_names: Vec<String> = outcomes
        .iter()
        .filter(|o| o.status == IsolationStatus::Failed)
        .map(|o| o.rel_path.clone())
        .collect();
    let skipped_diag_names: Vec<String> = outcomes
        .iter()
        .filter(|o| o.status == IsolationStatus::SkippedDueToFailedDependency)
        .map(|o| o.rel_path.clone())
        .collect();

    let build_state = BuildStateReport::new(
        command,
        state,
        true,
        DiagnosticSummary {
            error_count: total_errors,
            warning_count: total_warnings,
            failed_units: failed_diag_names,
            skipped_units: skipped_diag_names,
        },
        completed_units,
        failed_units,
        skipped_due_to,
        None,
    );

    ModuleIsolationReport {
        file_order,
        outcomes,
        build_state,
    }
}

/// Isolates UI components inside a single Nexa source file for `nexa preview --allow-partial`
/// (`RECOVERY_ENGINE.md §4.1.1`, `ADR-0031`, `ADR-0043 §4.3`).
///
/// A component whose transitive call/type dependency closure is error-free MAY be previewed
/// even when a sibling unrelated component has a compile error, strictly labeled
/// `PREVIEW_ONLY` with `provenance.incomplete = true` and badge retaining `STATIC ANALYSIS` /
/// `SIMULATED PREVIEW`. Components whose transitive closure depends on a broken component or
/// broken helper are explicitly marked `skipped_due_to` and NEVER reported as previewable.
#[must_use]
pub fn isolate_ui_components(
    rel_path: &str,
    source: &str,
    surface: Surface,
    root_component: Option<&str>,
) -> ComponentIsolationReport {
    let mut sources = SourceMap::new();
    let file_id = sources.add_file(rel_path, source);
    let parsed = parse(file_id, source, surface);

    // Collect top-level item declarations and their spans/names in source order.
    let mut decls: Vec<TopDecl> = Vec::new();
    let mut use_spans: Vec<Span> = Vec::new();
    for item in &parsed.program.items {
        if matches!(item.kind, ItemKind::Use(_)) {
            use_spans.push(item.span);
            continue;
        }
        if let Some((name, is_component)) = item_decl_name(&item.kind) {
            let refs = collect_item_ident_refs(item);
            decls.push(TopDecl {
                name,
                is_component,
                span: item.span,
                refs,
            });
        }
    }

    let decl_names: BTreeSet<String> = decls.iter().map(|d| d.name.clone()).collect();

    // Partition parse diagnostics by declaration span (or file-level if outside any decl).
    let mut decl_parse_diags: BTreeMap<String, Vec<Diagnostic>> = BTreeMap::new();
    let mut file_diags: Vec<UnitDiagnostic> = Vec::new();
    for diag in parsed.diagnostics.as_slice() {
        if diag.severity != Severity::Error {
            continue;
        }
        let owner = diag.primary_span.and_then(|sp| {
            decls
                .iter()
                .find(|d| sp.start.0 >= d.span.start.0 && sp.start.0 <= d.span.end.0)
                .map(|d| d.name.clone())
        });
        if let Some(owner_name) = owner {
            decl_parse_diags
                .entry(owner_name)
                .or_default()
                .push(diag.clone());
        } else {
            file_diags.push(UnitDiagnostic {
                unit: rel_path.to_string(),
                rel_path: rel_path.to_string(),
                diagnostic: diag.clone(),
            });
        }
    }

    // Check each declaration individually to identify which declarations have syntax/semantic errors.
    let mut broken_decls: BTreeSet<String> = decl_parse_diags.keys().cloned().collect();
    // If a declaration contains an explicit `ItemKind::Error` or `ViewNode::Error` inside its span, mark it broken.
    for item in &parsed.program.items {
        if item_contains_error_node(item)
            && let Some((name, _)) = item_decl_name(&item.kind)
        {
            broken_decls.insert(name);
        }
    }
    // If there are file-level syntax errors (e.g. unclosed brace at EOF), every unclosed tail decl
    // may be affected; preserve file-level diagnostics and treat affected tail as failed.
    let has_fatal_file_parse_error = !file_diags.is_empty();

    // Build direct dependency graph among top-level declarations.
    let mut direct_deps: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for d in &decls {
        let deps: Vec<String> = d
            .refs
            .iter()
            .filter(|r| *r != &d.name && decl_names.contains(*r))
            .cloned()
            .collect();
        direct_deps.insert(d.name.clone(), deps);
    }

    // Precompute transitive closure for every declaration and validate each non-broken decl
    // by running `nexa-sema` on its minimal error-free closure subset!
    let mut decl_closure: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for d in &decls {
        let mut closure = BTreeSet::new();
        closure.insert(d.name.clone());
        let mut queue: VecDeque<&str> = direct_deps
            .get(&d.name)
            .map(|v| v.iter().map(String::as_str).collect())
            .unwrap_or_default();
        while let Some(dep) = queue.pop_front() {
            if closure.insert(dep.to_string())
                && let Some(nexts) = direct_deps.get(dep)
            {
                for n in nexts {
                    queue.push_back(n.as_str());
                }
            }
        }
        decl_closure.insert(d.name.clone(), closure);
    }

    // Run semantic check on each declaration whose direct slice has no parse errors and whose
    // closure has no already-broken parse decls, to detect component-scoped semantic errors.
    let mut decl_own_sema_diags: BTreeMap<String, Vec<Diagnostic>> = BTreeMap::new();
    for d in &decls {
        if broken_decls.contains(&d.name) {
            continue;
        }
        let Some(closure) = decl_closure.get(&d.name) else {
            continue;
        };
        if closure.iter().any(|m| broken_decls.contains(m)) {
            continue;
        }
        if has_fatal_file_parse_error {
            continue;
        }
        let synthesized = synthesize_closure_source(source, &use_spans, &decls, closure);
        let mut c_sources = SourceMap::new();
        let c_file = c_sources.add_file(rel_path, synthesized.as_str());
        let c_parsed = parse(c_file, &synthesized, surface);
        if c_parsed.diagnostics.has_errors() {
            for diag in c_parsed.diagnostics.as_slice() {
                if diag.severity == Severity::Error {
                    decl_own_sema_diags
                        .entry(d.name.clone())
                        .or_default()
                        .push(diag.clone());
                }
            }
            broken_decls.insert(d.name.clone());
            continue;
        }
        let unit = SourceUnit {
            file: c_file,
            module_path: Vec::new(),
            program: c_parsed.program,
        };
        let cfg = AnalysisConfig::default();
        let analysis = analyze_full_with_config(vec![unit], &mut c_sources, surface, &cfg);
        for diag in analysis.diagnostics.as_slice() {
            if diag.severity == Severity::Error {
                decl_own_sema_diags
                    .entry(d.name.clone())
                    .or_default()
                    .push(diag.clone());
            }
        }
        if decl_own_sema_diags
            .get(&d.name)
            .is_some_and(|v| !v.is_empty())
        {
            broken_decls.insert(d.name.clone());
        }
    }

    // Evaluate each component declaration against its transitive closure.
    let mut outcomes: Vec<ComponentCheckOutcome> = Vec::new();
    let mut completed_units: Vec<String> = Vec::new();
    let mut failed_units: Vec<String> = Vec::new();
    let mut skipped_due_to: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut total_errors = file_diags.len();

    for d in decls.iter().filter(|d| d.is_component) {
        let closure = decl_closure.get(&d.name).cloned().unwrap_or_default();
        let mut dep_list: Vec<String> = closure.iter().filter(|n| *n != &d.name).cloned().collect();
        dep_list.sort();

        let mut own_diags: Vec<UnitDiagnostic> = Vec::new();
        if let Some(pds) = decl_parse_diags.get(&d.name) {
            for diag in pds {
                own_diags.push(UnitDiagnostic {
                    unit: d.name.clone(),
                    rel_path: rel_path.to_string(),
                    diagnostic: diag.clone(),
                });
            }
        }
        if let Some(sds) = decl_own_sema_diags.get(&d.name) {
            for diag in sds {
                own_diags.push(UnitDiagnostic {
                    unit: d.name.clone(),
                    rel_path: rel_path.to_string(),
                    diagnostic: diag.clone(),
                });
            }
        }

        // Identify broken dependencies in closure (excluding self).
        let broken_deps: Vec<String> = dep_list
            .iter()
            .filter(|dep| broken_decls.contains(*dep))
            .cloned()
            .collect();

        if !own_diags.is_empty() {
            total_errors += own_diags.len();
            failed_units.push(d.name.clone());
            outcomes.push(ComponentCheckOutcome {
                component: d.name.clone(),
                status: IsolationStatus::Failed,
                dependency_closure: dep_list,
                skipped_due_to: broken_deps,
                diagnostics: own_diags,
                previewable: false,
            });
        } else if !broken_deps.is_empty() {
            failed_units.push(d.name.clone());
            skipped_due_to.insert(d.name.clone(), broken_deps.clone());
            outcomes.push(ComponentCheckOutcome {
                component: d.name.clone(),
                status: IsolationStatus::SkippedDueToFailedDependency,
                dependency_closure: dep_list,
                skipped_due_to: broken_deps,
                diagnostics: Vec::new(),
                previewable: false,
            });
        } else if has_fatal_file_parse_error {
            failed_units.push(d.name.clone());
            skipped_due_to.insert(d.name.clone(), vec![rel_path.to_string()]);
            outcomes.push(ComponentCheckOutcome {
                component: d.name.clone(),
                status: IsolationStatus::SkippedDueToFailedDependency,
                dependency_closure: dep_list,
                skipped_due_to: vec![rel_path.to_string()],
                diagnostics: Vec::new(),
                previewable: false,
            });
        } else {
            completed_units.push(d.name.clone());
            outcomes.push(ComponentCheckOutcome {
                component: d.name.clone(),
                status: IsolationStatus::Complete,
                dependency_closure: dep_list,
                skipped_due_to: Vec::new(),
                diagnostics: Vec::new(),
                previewable: true,
            });
        }
    }

    // If the file has NO components at all and has errors, run full-file sema to count errors.
    if outcomes.is_empty() && !has_fatal_file_parse_error {
        let spec = SourceFileSpec::new(rel_path, source, surface);
        let sema_diags = run_sema_single_file(&spec);
        let errs: Vec<UnitDiagnostic> = sema_diags
            .into_iter()
            .filter(|d| d.severity == Severity::Error)
            .map(|d| UnitDiagnostic {
                unit: rel_path.to_string(),
                rel_path: rel_path.to_string(),
                diagnostic: d,
            })
            .collect();
        if !errs.is_empty() {
            total_errors += errs.len();
            failed_units.push(rel_path.to_string());
            file_diags.extend(errs);
        }
    }

    // Determine whether the requested root preview (or any healthy component) is usable.
    let root_preview_usable = if let Some(root) = root_component {
        outcomes
            .iter()
            .any(|o| o.component == root && o.previewable)
    } else if !outcomes.is_empty() {
        outcomes.iter().any(|o| o.previewable)
    } else {
        total_errors == 0
    };

    let any_errors = total_errors > 0 || !failed_units.is_empty();
    let (state, preview_badge) = if !any_errors {
        (BuildState::Complete, None)
    } else if root_preview_usable {
        (BuildState::PreviewOnly, Some("STATIC ANALYSIS".to_string()))
    } else {
        (BuildState::Failed, Some("STATIC ANALYSIS".to_string()))
    };

    let failed_diag_units: Vec<String> = outcomes
        .iter()
        .filter(|o| o.status == IsolationStatus::Failed)
        .map(|o| o.component.clone())
        .collect();
    let skipped_diag_units: Vec<String> = outcomes
        .iter()
        .filter(|o| o.status == IsolationStatus::SkippedDueToFailedDependency)
        .map(|o| o.component.clone())
        .collect();

    let build_state = BuildStateReport::new(
        "preview",
        state,
        true,
        DiagnosticSummary {
            error_count: total_errors,
            warning_count: 0,
            failed_units: if failed_diag_units.is_empty() && !file_diags.is_empty() {
                vec![rel_path.to_string()]
            } else {
                failed_diag_units
            },
            skipped_units: skipped_diag_units,
        },
        completed_units,
        failed_units,
        skipped_due_to,
        preview_badge,
    );

    ComponentIsolationReport {
        rel_path: rel_path.to_string(),
        outcomes,
        file_diagnostics: file_diags,
        root_preview_usable,
        build_state,
    }
}

/// Extracts a clean, compilable UTF-8 source slice containing only `target_component`,
/// its error-free transitive dependency closure, and any leading `use` imports from `source`.
///
/// Returns `None` if `target_component` is not declared or is not `previewable` in `report`.
#[must_use]
pub fn extract_previewable_component_source(
    source: &str,
    surface: Surface,
    report: &ComponentIsolationReport,
    target_component: &str,
) -> Option<String> {
    let outcome = report
        .outcomes
        .iter()
        .find(|o| o.component == target_component && o.previewable)?;
    let mut sources = SourceMap::new();
    let fid = sources.add_file(&report.rel_path, source);
    let parsed = parse(fid, source, surface);

    let mut use_spans = Vec::new();
    let mut decls = Vec::new();
    for item in &parsed.program.items {
        if matches!(item.kind, ItemKind::Use(_)) {
            use_spans.push(item.span);
        } else if let Some((name, is_component)) = item_decl_name(&item.kind) {
            let refs = collect_item_ident_refs(item);
            decls.push(TopDecl {
                name,
                is_component,
                span: item.span,
                refs,
            });
        }
    }

    let mut closure = BTreeSet::new();
    closure.insert(target_component.to_string());
    for dep in &outcome.dependency_closure {
        closure.insert(dep.clone());
    }
    Some(synthesize_closure_source(
        source, &use_spans, &decls, &closure,
    ))
}

#[derive(Debug)]
struct TopDecl {
    name: String,
    is_component: bool,
    span: Span,
    refs: BTreeSet<String>,
}

fn synthesize_closure_source(
    source: &str,
    use_spans: &[Span],
    decls: &[TopDecl],
    closure: &BTreeSet<String>,
) -> String {
    let mut parts: Vec<String> = Vec::new();
    for sp in use_spans {
        let s = (sp.start.0 as usize).min(source.len());
        let e = (sp.end.0 as usize).min(source.len());
        if s <= e
            && source.is_char_boundary(s)
            && source.is_char_boundary(e)
            && let Some(slice) = source.get(s..e)
        {
            parts.push(slice.to_string());
        }
    }
    for d in decls {
        if closure.contains(&d.name) {
            let s = (d.span.start.0 as usize).min(source.len());
            let e = (d.span.end.0 as usize).min(source.len());
            if s <= e
                && source.is_char_boundary(s)
                && source.is_char_boundary(e)
                && let Some(slice) = source.get(s..e)
            {
                parts.push(slice.to_string());
            }
        }
    }
    let mut out = parts.join("\n\n");
    if !out.ends_with('\n') {
        out.push('\n');
    }
    out
}

fn check_files_isolated(files: &[SourceFileSpec], unit_name: &str) -> (bool, Vec<UnitDiagnostic>) {
    let mut diags = Vec::new();
    // If multiple files belong to the same package, run isolated file isolation across them
    // first; if single file, check directly.
    let mod_report = isolate_source_files(files, "check");
    let any_err = mod_report.build_state.diagnostic_summary.error_count > 0;
    for outcome in mod_report.outcomes {
        for mut d in outcome.diagnostics {
            d.unit = unit_name.to_string();
            diags.push(d);
        }
    }
    (!any_err, diags)
}

fn run_sema_single_file(spec: &SourceFileSpec) -> Vec<Diagnostic> {
    let mut sources = SourceMap::new();
    let file = sources.add_file(&spec.rel_path, spec.source.as_str());
    let parsed = parse(file, &spec.source, spec.surface);
    let mut diagnostics = Diagnostics::new();
    diagnostics.extend(parsed.diagnostics.as_slice().iter().cloned());
    if parsed.diagnostics.has_errors() {
        return diagnostics.as_slice().to_vec();
    }
    let unit = SourceUnit {
        file,
        module_path: Vec::new(),
        program: parsed.program,
    };
    let cfg = AnalysisConfig::default();
    let analysis = analyze_full_with_config(vec![unit], &mut sources, spec.surface, &cfg);
    diagnostics.extend(analysis.diagnostics.as_slice().iter().cloned());
    diagnostics.as_slice().to_vec()
}

fn item_decl_name(kind: &ItemKind) -> Option<(String, bool)> {
    match kind {
        ItemKind::Function(f) => Some((f.name.clone(), false)),
        ItemKind::Struct(s) => Some((s.name.clone(), false)),
        ItemKind::Enum(e) => Some((e.name.clone(), false)),
        ItemKind::Trait(t) => Some((t.name.clone(), false)),
        ItemKind::TypeAlias(t) => Some((t.name.clone(), false)),
        ItemKind::Const(c) => Some((c.name.clone(), false)),
        ItemKind::Module(m) => Some((m.name.clone(), false)),
        ItemKind::Component(c) => Some((c.name.clone(), true)),
        _ => None,
    }
}

fn item_contains_error_node(item: &Item) -> bool {
    if matches!(item.kind, ItemKind::Error) {
        return true;
    }
    if let ItemKind::Component(c) = &item.kind {
        return match &c.body {
            ComponentBody::Short(vn) => view_node_has_error(vn),
            ComponentBody::Full(full) => {
                view_block_has_error(&full.view)
                    || full.members.iter().any(|m| match m {
                        nexa_ast::ComponentMember::Let(st) => stmt_has_error(st),
                        nexa_ast::ComponentMember::Hook(h) => block_has_error(&h.body),
                        nexa_ast::ComponentMember::State(s) => expr_has_error(&s.initializer),
                    })
            }
        };
    }
    if let ItemKind::Function(f) = &item.kind
        && let Some(body) = &f.body
    {
        return match body {
            nexa_ast::FunctionBody::Block(b) => block_has_error(b),
            nexa_ast::FunctionBody::Expression(e) => expr_has_error(e),
        };
    }
    false
}

fn view_block_has_error(vb: &ViewBlock) -> bool {
    vb.entries.iter().any(|entry| match entry {
        ViewEntry::Let(st) => stmt_has_error(st),
        ViewEntry::Node(vn) => view_node_has_error(vn),
    })
}

fn view_node_has_error(vn: &ViewNode) -> bool {
    match vn {
        ViewNode::Error => true,
        ViewNode::Element(el) => {
            el.properties.iter().any(|p| expr_has_error(&p.value))
                || el.children.as_ref().is_some_and(view_block_has_error)
        }
        ViewNode::If(vif) => {
            expr_has_error(&vif.condition)
                || view_block_has_error(&vif.then_block)
                || vif.else_branch.as_ref().is_some_and(|eb| match eb {
                    nexa_ast::ViewElseBranch::Block(b) => view_block_has_error(b),
                    nexa_ast::ViewElseBranch::If(inner) => {
                        view_node_has_error(&ViewNode::If((**inner).clone()))
                    }
                })
        }
        ViewNode::For(vf) => expr_has_error(&vf.iterator) || view_block_has_error(&vf.body),
        ViewNode::Match(vm) => {
            expr_has_error(&vm.scrutinee)
                || vm.arms.iter().any(|a| match &a.body {
                    nexa_ast::ViewArmBody::Block(b) => view_block_has_error(b),
                    nexa_ast::ViewArmBody::Node(n) => view_node_has_error(n),
                })
        }
        ViewNode::Embed(ve) => expr_has_error(&ve.expr),
    }
}

fn stmt_has_error(st: &nexa_ast::Stmt) -> bool {
    match &st.kind {
        nexa_ast::StmtKind::Error => true,
        nexa_ast::StmtKind::Let { initializer, .. } => expr_has_error(initializer),
        nexa_ast::StmtKind::Const(c) => c.value.as_ref().is_some_and(expr_has_error),
        nexa_ast::StmtKind::Defer(e) => expr_has_error(e),
        nexa_ast::StmtKind::Expr { expr, .. } => expr_has_error(expr),
    }
}

fn block_has_error(b: &nexa_ast::Block) -> bool {
    b.statements.iter().any(stmt_has_error) || b.tail.as_ref().is_some_and(|e| expr_has_error(e))
}

fn expr_has_error(e: &nexa_ast::Expr) -> bool {
    match &e.kind {
        nexa_ast::ExprKind::Error => true,
        nexa_ast::ExprKind::Binary { left, right, .. } => {
            expr_has_error(left) || expr_has_error(right)
        }
        nexa_ast::ExprKind::Unary { expr, .. }
        | nexa_ast::ExprKind::Try(expr)
        | nexa_ast::ExprKind::Await(expr) => expr_has_error(expr),
        nexa_ast::ExprKind::Call { callee, args } => {
            expr_has_error(callee) || args.iter().any(expr_has_error)
        }
        nexa_ast::ExprKind::Field { target, .. } => expr_has_error(target),
        nexa_ast::ExprKind::Index { target, index } => {
            expr_has_error(target) || expr_has_error(index)
        }
        nexa_ast::ExprKind::Block(b)
        | nexa_ast::ExprKind::Unsafe(b)
        | nexa_ast::ExprKind::Async { block: b, .. } => block_has_error(b),
        _ => false,
    }
}

fn collect_item_ident_refs(item: &Item) -> BTreeSet<String> {
    let mut refs = BTreeSet::new();
    collect_attr_refs(&item.attributes, &mut refs);
    match &item.kind {
        ItemKind::Component(c) => {
            for p in &c.properties {
                collect_type_refs(&p.ty, &mut refs);
            }
            match &c.body {
                ComponentBody::Short(vn) => collect_view_node_refs(vn, &mut refs),
                ComponentBody::Full(full) => {
                    for m in &full.members {
                        match m {
                            nexa_ast::ComponentMember::State(s) => {
                                if let Some(t) = &s.ty {
                                    collect_type_refs(t, &mut refs);
                                }
                                collect_expr_refs(&s.initializer, &mut refs);
                            }
                            nexa_ast::ComponentMember::Let(st) => collect_stmt_refs(st, &mut refs),
                            nexa_ast::ComponentMember::Hook(h) => {
                                collect_block_refs(&h.body, &mut refs);
                            }
                        }
                    }
                    collect_view_block_refs(&full.view, &mut refs);
                }
            }
        }
        ItemKind::Function(f) => {
            for p in &f.params {
                collect_type_refs(&p.ty, &mut refs);
            }
            if let Some(rt) = &f.return_type {
                collect_type_refs(rt, &mut refs);
            }
            if let Some(b) = &f.body {
                match b {
                    nexa_ast::FunctionBody::Block(blk) => collect_block_refs(blk, &mut refs),
                    nexa_ast::FunctionBody::Expression(e) => collect_expr_refs(e, &mut refs),
                }
            }
        }
        ItemKind::Struct(s) => {
            for f in &s.fields {
                collect_type_refs(&f.ty, &mut refs);
            }
        }
        ItemKind::Enum(e) => {
            for v in &e.variants {
                for t in &v.tuple_fields {
                    collect_type_refs(t, &mut refs);
                }
                for f in &v.record_fields {
                    collect_type_refs(&f.ty, &mut refs);
                }
            }
        }
        ItemKind::TypeAlias(t) => collect_type_refs(&t.target, &mut refs),
        ItemKind::Const(c) => {
            if let Some(t) = &c.ty {
                collect_type_refs(t, &mut refs);
            }
            if let Some(e) = &c.value {
                collect_expr_refs(e, &mut refs);
            }
        }
        ItemKind::Module(m) => {
            if let Some(body) = &m.body {
                for it in body {
                    refs.extend(collect_item_ident_refs(it));
                }
            }
        }
        _ => {}
    }
    refs
}

fn collect_attr_refs(attrs: &[nexa_ast::Attribute], out: &mut BTreeSet<String>) {
    for a in attrs {
        for seg in &a.path.segments {
            out.insert(seg.clone());
        }
    }
}

fn collect_path_refs(p: &nexa_ast::Path, out: &mut BTreeSet<String>) {
    for seg in &p.segments {
        out.insert(seg.clone());
    }
    for ga in &p.generic_args {
        collect_type_refs(ga, out);
    }
}

fn collect_type_refs(ty: &nexa_ast::Type, out: &mut BTreeSet<String>) {
    match &ty.kind {
        nexa_ast::TypeKind::Path(p) => collect_path_refs(p, out),
        nexa_ast::TypeKind::Reference { inner, .. }
        | nexa_ast::TypeKind::Pointer { inner, .. }
        | nexa_ast::TypeKind::Slice(inner) => collect_type_refs(inner, out),
        nexa_ast::TypeKind::Tuple(ts) => {
            for t in ts {
                collect_type_refs(t, out);
            }
        }
        nexa_ast::TypeKind::Array { element, length } => {
            collect_type_refs(element, out);
            collect_expr_refs(length, out);
        }
        nexa_ast::TypeKind::Function {
            params,
            return_type,
        } => {
            for p in params {
                collect_type_refs(p, out);
            }
            collect_type_refs(return_type, out);
        }
        _ => {}
    }
}

fn collect_view_block_refs(vb: &ViewBlock, out: &mut BTreeSet<String>) {
    for entry in &vb.entries {
        match entry {
            ViewEntry::Let(st) => collect_stmt_refs(st, out),
            ViewEntry::Node(vn) => collect_view_node_refs(vn, out),
        }
    }
}

fn collect_view_node_refs(vn: &ViewNode, out: &mut BTreeSet<String>) {
    match vn {
        ViewNode::Element(el) => {
            collect_path_refs(&el.path, out);
            for p in &el.properties {
                collect_expr_refs(&p.value, out);
            }
            if let Some(ch) = &el.children {
                collect_view_block_refs(ch, out);
            }
        }
        ViewNode::If(vif) => {
            collect_expr_refs(&vif.condition, out);
            collect_view_block_refs(&vif.then_block, out);
            if let Some(eb) = &vif.else_branch {
                match eb {
                    nexa_ast::ViewElseBranch::Block(b) => collect_view_block_refs(b, out),
                    nexa_ast::ViewElseBranch::If(inner) => {
                        collect_view_node_refs(&ViewNode::If((**inner).clone()), out);
                    }
                }
            }
        }
        ViewNode::For(vf) => {
            collect_expr_refs(&vf.iterator, out);
            if let Some(k) = &vf.key {
                collect_expr_refs(k, out);
            }
            collect_view_block_refs(&vf.body, out);
        }
        ViewNode::Match(vm) => {
            collect_expr_refs(&vm.scrutinee, out);
            for a in &vm.arms {
                if let Some(g) = &a.guard {
                    collect_expr_refs(g, out);
                }
                match &a.body {
                    nexa_ast::ViewArmBody::Block(b) => collect_view_block_refs(b, out),
                    nexa_ast::ViewArmBody::Node(n) => collect_view_node_refs(n, out),
                }
            }
        }
        ViewNode::Embed(ve) => collect_expr_refs(&ve.expr, out),
        ViewNode::Error => {}
    }
}

fn collect_block_refs(b: &nexa_ast::Block, out: &mut BTreeSet<String>) {
    for st in &b.statements {
        collect_stmt_refs(st, out);
    }
    if let Some(tail) = &b.tail {
        collect_expr_refs(tail, out);
    }
}

fn collect_stmt_refs(st: &nexa_ast::Stmt, out: &mut BTreeSet<String>) {
    match &st.kind {
        nexa_ast::StmtKind::Let {
            ty, initializer, ..
        } => {
            if let Some(t) = ty {
                collect_type_refs(t, out);
            }
            collect_expr_refs(initializer, out);
        }
        nexa_ast::StmtKind::Const(c) => {
            if let Some(t) = &c.ty {
                collect_type_refs(t, out);
            }
            if let Some(e) = &c.value {
                collect_expr_refs(e, out);
            }
        }
        nexa_ast::StmtKind::Defer(e) => collect_expr_refs(e, out),
        nexa_ast::StmtKind::Expr { expr, .. } => collect_expr_refs(expr, out),
        nexa_ast::StmtKind::Error => {}
    }
}

fn collect_expr_refs(e: &nexa_ast::Expr, out: &mut BTreeSet<String>) {
    match &e.kind {
        nexa_ast::ExprKind::Path(p) => collect_path_refs(p, out),
        nexa_ast::ExprKind::Binary { left, right, .. } => {
            collect_expr_refs(left, out);
            collect_expr_refs(right, out);
        }
        nexa_ast::ExprKind::Unary { expr, .. }
        | nexa_ast::ExprKind::Try(expr)
        | nexa_ast::ExprKind::Await(expr) => collect_expr_refs(expr, out),
        nexa_ast::ExprKind::Call { callee, args } => {
            collect_expr_refs(callee, out);
            for a in args {
                collect_expr_refs(a, out);
            }
        }
        nexa_ast::ExprKind::Field { target, field } => {
            collect_expr_refs(target, out);
            out.insert(field.clone());
        }
        nexa_ast::ExprKind::Index { target, index } => {
            collect_expr_refs(target, out);
            collect_expr_refs(index, out);
        }
        nexa_ast::ExprKind::Block(b)
        | nexa_ast::ExprKind::Unsafe(b)
        | nexa_ast::ExprKind::Async { block: b, .. }
        | nexa_ast::ExprKind::Loop { body: b } => collect_block_refs(b, out),
        nexa_ast::ExprKind::While { condition, body } => {
            collect_expr_refs(condition, out);
            collect_block_refs(body, out);
        }
        nexa_ast::ExprKind::For { iterator, body, .. } => {
            collect_expr_refs(iterator, out);
            collect_block_refs(body, out);
        }
        nexa_ast::ExprKind::Return(Some(ex)) | nexa_ast::ExprKind::Break(Some(ex)) => {
            collect_expr_refs(ex, out);
        }
        nexa_ast::ExprKind::If {
            condition,
            then_branch,
            else_branch,
        } => {
            collect_expr_refs(condition, out);
            collect_block_refs(then_branch, out);
            if let Some(eb) = else_branch {
                match eb {
                    nexa_ast::ElseBranch::Block(blk) => collect_block_refs(blk, out),
                    nexa_ast::ElseBranch::If(ex) => collect_expr_refs(ex, out),
                }
            }
        }
        nexa_ast::ExprKind::Match { scrutinee, arms } => {
            collect_expr_refs(scrutinee, out);
            for a in arms {
                if let Some(g) = &a.guard {
                    collect_expr_refs(g, out);
                }
                collect_expr_refs(&a.body, out);
            }
        }
        nexa_ast::ExprKind::Struct { path, fields } => {
            collect_path_refs(path, out);
            for f in fields {
                collect_expr_refs(&f.value, out);
            }
        }
        nexa_ast::ExprKind::Tuple(es) | nexa_ast::ExprKind::Array(es) => {
            for x in es {
                collect_expr_refs(x, out);
            }
        }
        nexa_ast::ExprKind::Closure { body, .. } => match body {
            nexa_ast::ClosureBody::Expression(ex) => collect_expr_refs(ex, out),
            nexa_ast::ClosureBody::Block(blk) => collect_block_refs(blk, out),
        },
        nexa_ast::ExprKind::Cast { expr, ty } => {
            collect_expr_refs(expr, out);
            collect_type_refs(ty, out);
        }
        nexa_ast::ExprKind::Assign { target, value, .. } => {
            collect_expr_refs(target, out);
            collect_expr_refs(value, out);
        }
        nexa_ast::ExprKind::Range { start, end, .. } => {
            collect_expr_refs(start, out);
            collect_expr_refs(end, out);
        }
        _ => {}
    }
}

fn extract_module_dep_stems(prog: &Program) -> BTreeSet<String> {
    let mut stems = BTreeSet::new();
    for item in &prog.items {
        match &item.kind {
            ItemKind::Module(m) if m.body.is_none() => {
                stems.insert(m.name.clone());
            }
            ItemKind::Use(u) => {
                if let Some(first) = u.path.segments.first()
                    && first != "std"
                    && first != "core"
                    && first != "nexa"
                {
                    stems.insert(first.clone());
                }
                if u.path.segments.first().map(String::as_str) == Some("crate")
                    && let Some(second) = u.path.segments.get(1)
                {
                    stems.insert(second.clone());
                }
            }
            _ => {}
        }
    }
    stems
}

fn module_stem(rel_path: &str) -> String {
    let normalized = rel_path.replace('\\', "/");
    let trimmed = normalized.strip_prefix("src/").unwrap_or(&normalized);
    let trimmed = trimmed.strip_suffix(".nx").unwrap_or(trimmed);
    let trimmed = trimmed.strip_suffix("/mod").unwrap_or(trimmed);
    trimmed.replace('/', "::")
}

fn topo_sort_packages(by_name: &BTreeMap<String, &PackageUnitSpec>) -> (Vec<String>, Vec<String>) {
    let mut indegree: BTreeMap<&str, usize> = BTreeMap::new();
    let mut rev_edges: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for (name, pkg) in by_name {
        indegree.entry(name.as_str()).or_insert(0);
        for dep in &pkg.deps {
            if by_name.contains_key(dep) {
                *indegree.entry(name.as_str()).or_insert(0) += 1;
                rev_edges
                    .entry(dep.as_str())
                    .or_default()
                    .push(name.as_str());
            }
        }
    }
    let mut ready: BTreeSet<&str> = indegree
        .iter()
        .filter(|(_, deg)| **deg == 0)
        .map(|(k, _)| *k)
        .collect();
    let mut order = Vec::new();
    while let Some(node) = ready.pop_first() {
        order.push(node.to_string());
        if let Some(dependents) = rev_edges.get(node) {
            for &dep_of in dependents {
                if let Some(deg) = indegree.get_mut(dep_of) {
                    *deg = deg.saturating_sub(1);
                    if *deg == 0 {
                        ready.insert(dep_of);
                    }
                }
            }
        }
    }
    let order_set: BTreeSet<&str> = order.iter().map(String::as_str).collect();
    let cycles: Vec<String> = by_name
        .keys()
        .filter(|k| !order_set.contains(k.as_str()))
        .cloned()
        .collect();
    (order, cycles)
}

struct FileTopoResult {
    order: Vec<String>,
    cycles: Vec<String>,
}

fn topo_sort_files(
    nodes: &BTreeSet<String>,
    file_deps: &BTreeMap<String, Vec<String>>,
) -> FileTopoResult {
    let mut indegree: BTreeMap<&str, usize> = BTreeMap::new();
    let mut rev_edges: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for n in nodes {
        indegree.entry(n.as_str()).or_insert(0);
    }
    for (n, deps) in file_deps {
        for d in deps {
            if nodes.contains(d) {
                *indegree.entry(n.as_str()).or_insert(0) += 1;
                rev_edges.entry(d.as_str()).or_default().push(n.as_str());
            }
        }
    }
    let mut ready: BTreeSet<&str> = indegree
        .iter()
        .filter(|(_, deg)| **deg == 0)
        .map(|(k, _)| *k)
        .collect();
    let mut order = Vec::new();
    while let Some(node) = ready.pop_first() {
        order.push(node.to_string());
        if let Some(dependents) = rev_edges.get(node) {
            for &dep_of in dependents {
                if let Some(deg) = indegree.get_mut(dep_of) {
                    *deg = deg.saturating_sub(1);
                    if *deg == 0 {
                        ready.insert(dep_of);
                    }
                }
            }
        }
    }
    let order_set: BTreeSet<&str> = order.iter().map(String::as_str).collect();
    let cycles: Vec<String> = nodes
        .iter()
        .filter(|k| !order_set.contains(k.as_str()))
        .cloned()
        .collect();
    FileTopoResult { order, cycles }
}
