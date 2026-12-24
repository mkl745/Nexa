//! NACR Stage E & Stage D CLI integration (`docs/compiler/RECOVERY_ENGINE.md §5–§7`, `ADR-0031`, `ADR-0043`).

use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use nexa_ast::Surface;
use nexa_build::{
    BuildState, BuildStateReport, DiagnosticSummary, clean_partial_dir, write_partial_manifest,
};
use nexa_diag::{Diagnostics, Severity};
use nexa_parser::parse;
use nexa_recovery::{
    AUDIT_SCHEMA_V1, AppliedSyntaxRepair, ComponentIsolationReport, RecoveryStage, TxStore,
    analyze_semantic_suggestions, analyze_syntax_recovery, apply_t1_syntax_repair_file,
    extract_previewable_component_source, isolate_source_files, isolate_ui_components,
    record_semantic_proposals, unified_diff,
};
use nexa_source::SourceMap;

use crate::{DiagFormat, GlobalOpts, emit_diagnostics};

/// Strict `--repair=off|syntax|suggest` option (`RECOVERY_ENGINE.md §7.1`).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum RepairMode {
    /// Default: strict compilation/checking; zero automated repairs.
    #[default]
    Off,
    /// Opt-in Stage A deterministic `T1` syntax repairs (with Stage E snapshot + audit log).
    Syntax,
    /// Read-only Stage A/B advisory proposals (`T0`/`T1`/`T2`, `T3` blocked); zero disk writes.
    Suggest,
}

impl RepairMode {
    /// Strictly parses `off|syntax|suggest` (never silently coerces; caller returns exit `2` on error).
    ///
    /// # Errors
    /// Returns an error string when an unknown mode is provided.
    pub fn parse(v: &str) -> Result<Self, String> {
        match v {
            "off" => Ok(Self::Off),
            "syntax" => Ok(Self::Syntax),
            "suggest" => Ok(Self::Suggest),
            other => Err(format!(
                "invalid `--repair` value `{other}` (expected off|syntax|suggest)"
            )),
        }
    }

    /// CLI wire name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Syntax => "syntax",
            Self::Suggest => "suggest",
        }
    }
}

/// Resolves a workspace root directory for `.nexa/agent-tx/` and `.nexa/partial/` from a file path.
#[must_use]
pub fn workspace_root_for_file(input: &Path) -> PathBuf {
    let parent = input
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    if let Ok(canon) = parent.canonicalize() {
        // If the file is inside `src/` of a package with `nexa.toml` one level up, use the package root.
        if canon.file_name().and_then(|n| n.to_str()) == Some("src")
            && let Some(pkg_root) = canon.parent()
            && pkg_root.join("nexa.toml").is_file()
        {
            return pkg_root.to_path_buf();
        }
        canon
    } else {
        parent.to_path_buf()
    }
}

/// Records an isolated `FAILED` build state report in `.nexa/partial/manifest.json`
/// (NEVER writes production CAS, ALWAYS `release_eligible: false`).
pub fn record_failed_partial_state(
    workspace_root: &Path,
    command: &str,
    failed_units: Vec<String>,
    error_count: usize,
    partial_mode: bool,
) -> BuildStateReport {
    let report = BuildStateReport::new(
        command,
        BuildState::Failed,
        partial_mode,
        DiagnosticSummary {
            error_count,
            warning_count: 0,
            failed_units: failed_units.clone(),
            skipped_units: Vec::new(),
        },
        Vec::new(),
        failed_units,
        BTreeMap::new(),
        None,
    );
    let _ = write_partial_manifest(workspace_root, &report);
    report
}

/// Runs opt-in `--repair=syntax` on a single `.nx` file via Stage E `TxStore`
/// before strict compilation/checking.
///
/// # Errors
/// Returns `Err(ExitCode::from(1))` if path escape/policy block occurs, or `Err(ExitCode::from(2))`
/// on I/O failure.
pub fn apply_syntax_repair_single_file(
    input: &Path,
    surface: Surface,
    cmd_name: &str,
    diag_format: DiagFormat,
) -> Result<Option<AppliedSyntaxRepair>, ExitCode> {
    let ws_root = workspace_root_for_file(input);
    let store = TxStore::open(&ws_root).map_err(|e| {
        eprintln!("error[{}]: {}", e.code, e.message);
        ExitCode::from(2)
    })?;
    let canon_input = input.canonicalize().unwrap_or_else(|_| input.to_path_buf());
    let rel = canon_input
        .strip_prefix(&ws_root)
        .map(|p| p.to_string_lossy().replace('\\', "/"))
        .unwrap_or_else(|_| {
            input
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default()
        });
    if rel.is_empty() {
        return Ok(None);
    }
    match apply_t1_syntax_repair_file(
        &store,
        &rel,
        surface,
        format!("cli:{cmd_name} --repair=syntax"),
    ) {
        Ok(Some(applied)) => {
            if diag_format == DiagFormat::Text {
                eprintln!(
                    "repair [T1]: applied {} deterministic syntax edit(s) to {} (tx_id: {})",
                    applied.applied_proposals.len(),
                    applied.rel_path,
                    applied.tx_id
                );
            }
            Ok(Some(applied))
        }
        Ok(None) => Ok(None),
        Err(e) => {
            eprintln!("error[{}]: {}", e.code, e.message);
            Err(ExitCode::from(1))
        }
    }
}

/// Runs `nexa check --keep-going` on a single file (or sibling `.nx` files when `input` is a directory).
pub fn run_file_keep_going_check(
    input: &Path,
    surface: Surface,
    diag_format: DiagFormat,
) -> ExitCode {
    let ws_root = if input.is_dir() {
        input.canonicalize().unwrap_or_else(|_| input.to_path_buf())
    } else {
        workspace_root_for_file(input)
    };
    let mut specs = Vec::new();
    if input.is_dir() {
        if let Ok(entries) = fs::read_dir(&ws_root) {
            let mut paths: Vec<PathBuf> = entries
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.is_file() && p.extension().and_then(|e| e.to_str()) == Some("nx"))
                .collect();
            paths.sort();
            for p in paths {
                if let Ok(text) = fs::read_to_string(&p) {
                    let rel = p
                        .strip_prefix(&ws_root)
                        .unwrap_or(&p)
                        .to_string_lossy()
                        .replace('\\', "/");
                    specs.push(nexa_recovery::SourceFileSpec::new(rel, text, surface));
                }
            }
        }
    } else {
        let source = match fs::read_to_string(input) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("nexa: cannot read {}: {e}", input.display());
                return ExitCode::from(2);
            }
        };
        let canon = input.canonicalize().unwrap_or_else(|_| input.to_path_buf());
        let rel = canon
            .strip_prefix(&ws_root)
            .map(|p| p.to_string_lossy().replace('\\', "/"))
            .unwrap_or_else(|_| {
                input
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_default()
            });
        specs.push(nexa_recovery::SourceFileSpec::new(rel, source, surface));
    }

    let report = isolate_source_files(&specs, "check");
    emit_isolation_report(&ws_root, &report.build_state, &report.outcomes, diag_format)
}

/// Runs read-only `nexa check|build --repair=suggest <file.nx>` without modifying any source file.
pub fn run_file_repair_suggest(
    input: &Path,
    surface: Surface,
    cmd_name: &str,
    diag_format: DiagFormat,
) -> ExitCode {
    let ws_root = workspace_root_for_file(input);
    let source = match fs::read_to_string(input) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("nexa: cannot read {}: {e}", input.display());
            return ExitCode::from(2);
        }
    };
    let canon = input.canonicalize().unwrap_or_else(|_| input.to_path_buf());
    let rel = canon
        .strip_prefix(&ws_root)
        .map(|p| p.to_string_lossy().replace('\\', "/"))
        .unwrap_or_else(|_| input.display().to_string());

    let syntax = analyze_syntax_recovery(&source, surface);
    let mut sources = SourceMap::new();
    let file_id = sources.add_file(input, source.as_str());
    let parsed = parse(file_id, &source, surface);
    let mut all_diags = Diagnostics::new();
    all_diags.extend(syntax.diagnostics.as_slice().iter().cloned());

    let sema_analysis = if !parsed.diagnostics.has_errors() {
        let unit = nexa_sema::model::SourceUnit {
            file: file_id,
            module_path: Vec::new(),
            program: parsed.program,
        };
        let cfg = nexa_sema::AnalysisConfig::default();
        let res = nexa_sema::analyze_full_with_config(vec![unit], &mut sources, surface, &cfg);
        all_diags.extend(res.diagnostics.as_slice().iter().cloned());
        nexa_recovery::classify_diagnostics_advisory(
            &rel,
            &source,
            &res.diagnostics,
            Some(&res.model),
        )
    } else {
        nexa_recovery::SemanticAnalysis {
            diagnostics: Diagnostics::new(),
            t2_suggestions: Vec::new(),
            t3_blocked: Vec::new(),
        }
    };

    // Record proposals in `.nexa/agent-tx/` (ZERO source modifications!).
    let store = TxStore::open(&ws_root).ok();
    let mut recorded_t2 = Vec::new();
    if let Some(ref st) = store {
        for prop in &syntax.t1_proposals {
            let _ = st.record_proposal(nexa_recovery::ProposalRequest {
                trigger: format!("cli:{cmd_name} --repair=suggest"),
                stage: RecoveryStage::A,
                tier: prop.tier,
                confidence: prop.confidence,
                reason: prop.reason.clone(),
                affected_symbols: prop.affected_symbols.clone(),
                edits: vec![nexa_recovery::EditOperation {
                    rel_path: rel.clone(),
                    start_byte: prop.start_byte,
                    end_byte: prop.end_byte,
                    replacement: prop.replacement.clone(),
                }],
                diagnostics_before: all_diags
                    .as_slice()
                    .iter()
                    .filter(|d| d.severity == Severity::Error)
                    .map(nexa_recovery::DiagBrief::from_diag)
                    .collect(),
                timestamp_epoch: None,
            });
        }
        if let Ok(props) = record_semantic_proposals(
            st,
            &sema_analysis,
            format!("cli:{cmd_name} --repair=suggest"),
        ) {
            recorded_t2 = props;
        }
    }

    let err_count = all_diags
        .as_slice()
        .iter()
        .filter(|d| d.severity == Severity::Error)
        .count();
    let warn_count = all_diags
        .as_slice()
        .iter()
        .filter(|d| d.severity == Severity::Warning)
        .count();
    let state = if err_count == 0 {
        BuildState::Complete
    } else {
        BuildState::Failed
    };
    let report = BuildStateReport::new(
        cmd_name,
        state,
        true,
        DiagnosticSummary {
            error_count: err_count,
            warning_count: warn_count,
            failed_units: if err_count > 0 {
                vec![rel.clone()]
            } else {
                Vec::new()
            },
            skipped_units: Vec::new(),
        },
        if err_count == 0 {
            vec![rel.clone()]
        } else {
            Vec::new()
        },
        if err_count > 0 {
            vec![rel.clone()]
        } else {
            Vec::new()
        },
        BTreeMap::new(),
        None,
    );
    if state != BuildState::Complete {
        let _ = write_partial_manifest(&ws_root, &report);
    }

    if diag_format == DiagFormat::Json {
        emit_diagnostics(&all_diags, &sources, diag_format);
        let payload = nexa_http::Value::object(vec![
            (
                "build_state",
                nexa_http::Value::parse(&report.to_json()).unwrap_or(nexa_http::Value::Null),
            ),
            (
                "t1_syntax_proposals",
                nexa_http::Value::Array(
                    syntax
                        .t1_proposals
                        .iter()
                        .map(|p| {
                            nexa_http::Value::object(vec![
                                ("rule_id", nexa_http::Value::String(p.rule_id.clone())),
                                (
                                    "tier",
                                    nexa_http::Value::String(p.tier.as_str().to_string()),
                                ),
                                ("confidence", nexa_http::Value::Number(p.confidence)),
                                ("reason", nexa_http::Value::String(p.reason.clone())),
                            ])
                        })
                        .collect(),
                ),
            ),
            (
                "t2_semantic_proposals",
                nexa_http::Value::Array(
                    recorded_t2
                        .iter()
                        .map(|p| {
                            nexa_http::Value::object(vec![
                                (
                                    "proposal_id",
                                    nexa_http::Value::String(p.proposal_id.clone()),
                                ),
                                (
                                    "tier",
                                    nexa_http::Value::String(p.tier.as_str().to_string()),
                                ),
                                ("reason", nexa_http::Value::String(p.reason.clone())),
                                (
                                    "user_approval_status",
                                    nexa_http::Value::String(
                                        p.user_approval_status.as_str().to_string(),
                                    ),
                                ),
                            ])
                        })
                        .collect(),
                ),
            ),
            (
                "t3_blocked",
                nexa_http::Value::Array(
                    sema_analysis
                        .t3_blocked
                        .iter()
                        .map(|b| {
                            nexa_http::Value::object(vec![
                                (
                                    "diagnostic_code",
                                    nexa_http::Value::String(b.diagnostic_code.clone()),
                                ),
                                (
                                    "blocked_code",
                                    nexa_http::Value::String(
                                        b.blocked_code.clone().unwrap_or_default(),
                                    ),
                                ),
                                ("reason", nexa_http::Value::String(b.reason.clone())),
                            ])
                        })
                        .collect(),
                ),
            ),
        ]);
        println!("{}", payload.to_json_string());
    } else {
        emit_diagnostics(&all_diags, &sources, diag_format);
        for p in &syntax.t1_proposals {
            eprintln!(
                "suggest [T1 syntax]: {} (confidence {:.2}, --repair=syntax): {}",
                p.rule_id, p.confidence, p.reason
            );
        }
        for p in &recorded_t2 {
            eprintln!(
                "suggest [{}] {}: {} (status: {}; apply with `nexa repair apply {} --approve`)",
                p.tier.as_str(),
                p.proposal_id,
                p.reason,
                p.user_approval_status.as_str(),
                p.proposal_id
            );
        }
        for b in &sema_analysis.t3_blocked {
            eprintln!(
                "blocked [T3 {}]: {}",
                b.blocked_code.as_deref().unwrap_or("AGT_TIER3_BLOCKED"),
                b.reason
            );
        }
        eprintln!(
            "build_state: {} (release_eligible: false; --repair=suggest never modifies source files)",
            report.build_state.as_str()
        );
    }

    if err_count > 0 {
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    }
}

/// Runs `nexa check --keep-going` in package mode across package targets and source files.
pub fn run_package_keep_going_check(project: &nexa_build::Project, opts: &GlobalOpts) -> ExitCode {
    let ws_root = project.root_dir().to_path_buf();
    let surface = opts
        .surface
        .unwrap_or_else(|| parse_manifest_surface(project.root().manifest.surface.as_deref()));
    let target_paths: Vec<PathBuf> = project
        .root()
        .manifest
        .lib
        .iter()
        .chain(project.root().manifest.bins.iter())
        .map(|t| ws_root.join(&t.path))
        .collect();
    let mut specs = Vec::new();
    for path in target_paths {
        if let Ok(text) = fs::read_to_string(&path) {
            let rel = path
                .strip_prefix(&ws_root)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            specs.push(nexa_recovery::SourceFileSpec::new(rel, text, surface));
        }
    }
    if specs.is_empty() {
        eprintln!("nexa: no source files found to check");
        return ExitCode::from(2);
    }
    let report = isolate_source_files(&specs, "check");
    emit_isolation_report(
        &ws_root,
        &report.build_state,
        &report.outcomes,
        opts.diag_format,
    )
}

/// Runs `nexa check|build --repair=suggest` in package mode across package targets.
pub fn run_package_repair_suggest(
    project: &nexa_build::Project,
    opts: &GlobalOpts,
    cmd_name: &str,
) -> ExitCode {
    let ws_root = project.root_dir().to_path_buf();
    let surface = opts
        .surface
        .unwrap_or_else(|| parse_manifest_surface(project.root().manifest.surface.as_deref()));
    let target_paths: Vec<PathBuf> = project
        .root()
        .manifest
        .lib
        .iter()
        .chain(project.root().manifest.bins.iter())
        .map(|t| ws_root.join(&t.path))
        .collect();
    let mut any_err = false;
    for path in target_paths {
        let source = match fs::read_to_string(&path) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("nexa: cannot read {}: {e}", path.display());
                return ExitCode::from(2);
            }
        };
        let rel = path
            .strip_prefix(&ws_root)
            .unwrap_or(&path)
            .to_string_lossy()
            .replace('\\', "/");
        let syntax = analyze_syntax_recovery(&source, surface);
        let sema = analyze_semantic_suggestions(&rel, &source, surface);
        let errs = syntax.diagnostics.has_errors() || sema.diagnostics.has_errors();
        if errs {
            any_err = true;
        }
        if let Ok(store) = TxStore::open(&ws_root) {
            let _ = record_semantic_proposals(
                &store,
                &sema,
                format!("cli:{cmd_name} --repair=suggest"),
            );
        }
        for p in &syntax.t1_proposals {
            eprintln!(
                "suggest [T1 syntax] {}: {} (confidence {:.2})",
                rel, p.reason, p.confidence
            );
        }
        for s in &sema.t2_suggestions {
            eprintln!("suggest [T2 advisory] {}: {}", rel, s.reason);
        }
        for b in &sema.t3_blocked {
            eprintln!("blocked [T3] {}: {}", rel, b.reason);
        }
    }
    if any_err {
        let _ = record_failed_partial_state(&ws_root, cmd_name, vec![], 1, true);
        eprintln!(
            "build_state: FAILED (release_eligible: false; --repair=suggest never modifies source files)"
        );
        ExitCode::from(1)
    } else {
        eprintln!("build_state: COMPLETE");
        ExitCode::SUCCESS
    }
}

fn emit_isolation_report(
    ws_root: &Path,
    build_state: &BuildStateReport,
    outcomes: &[nexa_recovery::FileCheckOutcome],
    diag_format: DiagFormat,
) -> ExitCode {
    if build_state.build_state != BuildState::Complete {
        let _ = write_partial_manifest(ws_root, build_state);
    }
    let mut all_sources = SourceMap::new();
    let mut all_diags = Diagnostics::new();
    let mut file_ids = BTreeMap::new();
    for outcome in outcomes {
        if let Ok(text) = fs::read_to_string(ws_root.join(&outcome.rel_path)) {
            file_ids.insert(
                outcome.rel_path.clone(),
                all_sources.add_file(&outcome.rel_path, text),
            );
        }
    }
    for outcome in outcomes {
        for ud in &outcome.diagnostics {
            let mut d = ud.diagnostic.clone();
            if let Some(fid) = file_ids.get(&ud.rel_path) {
                let len = all_sources
                    .get(*fid)
                    .map(|f| f.text().len() as u32)
                    .unwrap_or(0);
                let s = d.primary_span.map_or(0, |sp| sp.start.0.min(len));
                let e = d.primary_span.map_or(0, |sp| sp.end.0.min(len));
                d.primary_span = Some(nexa_source::Span::new(*fid, s, e));
            }
            all_diags.push(d);
        }
    }

    if diag_format == DiagFormat::Json {
        emit_diagnostics(&all_diags, &all_sources, diag_format);
        println!("{}", build_state.to_json());
    } else {
        emit_diagnostics(&all_diags, &all_sources, diag_format);
        for outcome in outcomes {
            if !outcome.skipped_due_to.is_empty() {
                eprintln!(
                    "isolated [skipped_due_to]: {} <- [{}]",
                    outcome.rel_path,
                    outcome.skipped_due_to.join(", ")
                );
            } else {
                eprintln!(
                    "isolated [{}]: {}",
                    outcome.status.as_str(),
                    outcome.rel_path
                );
            }
        }
        eprintln!(
            "build_state: {} (release_eligible: {})",
            build_state.build_state.as_str(),
            build_state.release_eligible
        );
    }

    if build_state.build_state == BuildState::Complete {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    }
}

/// Failure payload returned when root component preview cannot be isolated under `--allow-partial`.
pub struct PartialPreviewIsolationFailure {
    pub report: ComponentIsolationReport,
    pub diagnostics: Diagnostics,
    pub sources: SourceMap,
}

/// Evaluates Stage C/D partial UI component isolation for `nexa preview --allow-partial`.
///
/// # Errors
/// Returns `PartialPreviewIsolationFailure` (boxed) when the requested root component itself
/// fails or depends on a broken component (`root_preview_usable == false`).
pub fn isolate_partial_preview_component(
    input: &Path,
    source: &str,
    component: &str,
) -> Result<(String, ComponentIsolationReport), Box<PartialPreviewIsolationFailure>> {
    let ws_root = workspace_root_for_file(input);
    let canon = input.canonicalize().unwrap_or_else(|_| input.to_path_buf());
    let rel = canon
        .strip_prefix(&ws_root)
        .map(|p| p.to_string_lossy().replace('\\', "/"))
        .unwrap_or_else(|_| input.display().to_string());

    let report = isolate_ui_components(&rel, source, Surface::Mixed, Some(component));
    let mut sources = SourceMap::new();
    let fid = sources.add_file(input, source);
    let mut diags = Diagnostics::new();
    for fd in &report.file_diagnostics {
        diags.push(fd.diagnostic.clone());
    }
    for o in &report.outcomes {
        for d in &o.diagnostics {
            let mut dd = d.diagnostic.clone();
            if dd.primary_span.is_none() {
                dd.primary_span = Some(nexa_source::Span::point(fid, 0));
            }
            diags.push(dd);
        }
    }

    if report.root_preview_usable
        && let Some(clean_src) =
            extract_previewable_component_source(source, Surface::Mixed, &report, component)
    {
        let _ = write_partial_manifest(&ws_root, &report.build_state);
        Ok((clean_src, report))
    } else {
        let _ = write_partial_manifest(&ws_root, &report.build_state);
        Err(Box::new(PartialPreviewIsolationFailure {
            report,
            diagnostics: diags,
            sources,
        }))
    }
}

/// Cleans `.nexa/partial/` as part of `nexa clean` (`RECOVERY_ENGINE.md §5.2.2`).
pub fn clean_workspace_partial(ws_root: &Path) -> Result<bool, nexa_build::BuildError> {
    clean_partial_dir(ws_root)
}

// ---------------------------------------------------------------------------
// `nexa repair status|diff|apply|rollback|audit` (`RECOVERY_ENGINE.md §7.2`)
// ---------------------------------------------------------------------------

/// Entry point for `nexa repair <subcommand>`.
pub fn run_repair_cli(args: &[String]) -> ExitCode {
    if args.is_empty() || matches!(args[0].as_str(), "-h" | "--help" | "help") {
        eprintln!(
            "USAGE:\n  nexa repair status [--json] [--root <dir>]\n  nexa repair diff <tx_id> [--root <dir>]\n  nexa repair apply <proposal_id> [--approve] [--approval-token <tok>] [--root <dir>]\n  nexa repair rollback <tx_id> [--root <dir>]\n  nexa repair audit [--since <tx_id>] [--json] [--root <dir>]"
        );
        return if args.is_empty() {
            ExitCode::from(2)
        } else {
            ExitCode::SUCCESS
        };
    }

    let sub = args[0].as_str();
    let rest = &args[1..];

    let mut json_out = false;
    let mut approve = false;
    let mut approval_token: Option<String> = None;
    let mut root_dir: Option<PathBuf> = None;
    let mut since: Option<String> = None;
    let mut positionals: Vec<String> = Vec::new();

    let mut i = 0usize;
    while i < rest.len() {
        let a = rest[i].as_str();
        if a == "--json" {
            json_out = true;
            i += 1;
        } else if a == "--approve" {
            approve = true;
            i += 1;
        } else if a == "--approval-token" {
            let Some(v) = rest.get(i + 1) else {
                eprintln!("nexa: `--approval-token` requires a value");
                return ExitCode::from(2);
            };
            approval_token = Some(v.clone());
            i += 2;
        } else if let Some(v) = a.strip_prefix("--approval-token=") {
            approval_token = Some(v.to_string());
            i += 1;
        } else if a == "--root" {
            let Some(v) = rest.get(i + 1) else {
                eprintln!("nexa: `--root` requires a directory path");
                return ExitCode::from(2);
            };
            root_dir = Some(PathBuf::from(v));
            i += 2;
        } else if let Some(v) = a.strip_prefix("--root=") {
            root_dir = Some(PathBuf::from(v));
            i += 1;
        } else if a == "--since" {
            let Some(v) = rest.get(i + 1) else {
                eprintln!("nexa: `--since` requires a transaction id");
                return ExitCode::from(2);
            };
            since = Some(v.clone());
            i += 2;
        } else if let Some(v) = a.strip_prefix("--since=") {
            since = Some(v.to_string());
            i += 1;
        } else if a.starts_with('-') {
            eprintln!("nexa: unknown flag `{a}` for `nexa repair {sub}`");
            return ExitCode::from(2);
        } else {
            positionals.push(a.to_string());
            i += 1;
        }
    }

    let ws_root = match root_dir {
        Some(p) => p,
        None => match env::current_dir() {
            Ok(cwd) => cwd,
            Err(e) => {
                eprintln!("nexa: cannot determine workspace directory: {e}");
                return ExitCode::from(1);
            }
        },
    };
    let store = match TxStore::open(&ws_root) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("error[{}]: {}", e.code, e.message);
            return ExitCode::from(2);
        }
    };

    match sub {
        "status" => {
            if !positionals.is_empty() {
                eprintln!("nexa: `nexa repair status` takes no positional arguments");
                return ExitCode::from(2);
            }
            match store.load_index() {
                Ok(index) => {
                    let partial = nexa_build::read_partial_manifest(&ws_root).ok().flatten();
                    if json_out {
                        let txs: Vec<nexa_http::Value> = index
                            .transactions
                            .values()
                            .map(|t| {
                                nexa_http::Value::object(vec![
                                    ("tx_id", nexa_http::Value::String(t.tx_id.clone())),
                                    (
                                        "timestamp_epoch",
                                        nexa_http::Value::Number(t.timestamp_epoch as f64),
                                    ),
                                    (
                                        "stage",
                                        nexa_http::Value::String(t.stage.as_str().to_string()),
                                    ),
                                    ("tier", nexa_http::Value::String(t.tier.clone())),
                                    ("reason", nexa_http::Value::String(t.reason.clone())),
                                    (
                                        "rollback_state",
                                        nexa_http::Value::String(
                                            t.rollback_state.as_str().to_string(),
                                        ),
                                    ),
                                ])
                            })
                            .collect();
                        let props: Vec<nexa_http::Value> = index
                            .proposals
                            .values()
                            .map(|p| {
                                nexa_http::Value::object(vec![
                                    (
                                        "proposal_id",
                                        nexa_http::Value::String(p.proposal_id.clone()),
                                    ),
                                    (
                                        "stage",
                                        nexa_http::Value::String(p.stage.as_str().to_string()),
                                    ),
                                    (
                                        "tier",
                                        nexa_http::Value::String(p.tier.as_str().to_string()),
                                    ),
                                    ("confidence", nexa_http::Value::Number(p.confidence)),
                                    ("reason", nexa_http::Value::String(p.reason.clone())),
                                    (
                                        "user_approval_status",
                                        nexa_http::Value::String(
                                            p.user_approval_status.as_str().to_string(),
                                        ),
                                    ),
                                ])
                            })
                            .collect();
                        let obj = nexa_http::Value::object(vec![
                            (
                                "schema",
                                nexa_http::Value::String("nexa.nacr.repair_status/v1".to_string()),
                            ),
                            ("transactions", nexa_http::Value::Array(txs)),
                            ("proposals", nexa_http::Value::Array(props)),
                            (
                                "last_partial_build_state",
                                match &partial {
                                    Some(pm) => nexa_http::Value::String(
                                        pm.build_state.as_str().to_string(),
                                    ),
                                    None => nexa_http::Value::Null,
                                },
                            ),
                        ]);
                        println!("{}", obj.to_json_string());
                    } else {
                        println!(
                            "repair status ({}): {} transaction(s), {} proposal(s)",
                            ws_root.display(),
                            index.transactions.len(),
                            index.proposals.len()
                        );
                        for t in index.transactions.values() {
                            println!(
                                "  tx {} [stage={}, tier={}, rollback={}]: {}",
                                t.tx_id,
                                t.stage.as_str(),
                                t.tier,
                                t.rollback_state.as_str(),
                                t.reason
                            );
                        }
                        for p in index.proposals.values() {
                            println!(
                                "  proposal {} [stage={}, tier={}, status={}]: {}",
                                p.proposal_id,
                                p.stage.as_str(),
                                p.tier.as_str(),
                                p.user_approval_status.as_str(),
                                p.reason
                            );
                        }
                        if let Some(pm) = partial {
                            println!(
                                "  partial build_state: {} (release_eligible: {})",
                                pm.build_state.as_str(),
                                pm.release_eligible
                            );
                        }
                    }
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("error[{}]: {}", e.code, e.message);
                    ExitCode::from(1)
                }
            }
        }
        "diff" => {
            let Some(tx_id) = positionals.first() else {
                eprintln!("nexa: `nexa repair diff` requires a `<tx_id>`");
                return ExitCode::from(2);
            };
            if positionals.len() > 1 {
                eprintln!("nexa: unexpected extra arguments for `nexa repair diff`");
                return ExitCode::from(2);
            }
            match lookup_tx_diff(&store, tx_id) {
                Ok(diffs) => {
                    for (path, diff) in diffs {
                        if diff.is_empty() {
                            println!("# {path}: (no diff)");
                        } else {
                            print!("{diff}");
                        }
                    }
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("error[{}]: {}", e.code, e.message);
                    ExitCode::from(1)
                }
            }
        }
        "apply" => {
            let Some(proposal_id) = positionals.first() else {
                eprintln!("nexa: `nexa repair apply` requires a `<proposal_id>`");
                return ExitCode::from(2);
            };
            if positionals.len() > 1 {
                eprintln!("nexa: unexpected extra arguments for `nexa repair apply`");
                return ExitCode::from(2);
            }
            match store.apply_proposal(
                proposal_id,
                approve,
                approval_token,
                "cli:nexa repair apply",
            ) {
                Ok(applied) => {
                    println!(
                        "applied proposal {proposal_id} -> tx {} ({} file(s), status: {})",
                        applied.tx_id,
                        applied.changes.len(),
                        applied.audit_record.user_approval_status.as_str()
                    );
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("error[{}]: {}", e.code, e.message);
                    ExitCode::from(1)
                }
            }
        }
        "rollback" => {
            let Some(tx_id) = positionals.first() else {
                eprintln!("nexa: `nexa repair rollback` requires a `<tx_id>`");
                return ExitCode::from(2);
            };
            if positionals.len() > 1 {
                eprintln!("nexa: unexpected extra arguments for `nexa repair rollback`");
                return ExitCode::from(2);
            }
            match store.rollback_tx(tx_id, "cli:nexa repair rollback") {
                Ok(outcome) => {
                    for (path, sha) in &outcome.restored_files {
                        println!("restored {path} ({sha})");
                    }
                    println!(
                        "rolled back {} (audit status: {})",
                        outcome.tx_id,
                        outcome.audit_record.rollback_state.as_str()
                    );
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("error[{}]: {}", e.code, e.message);
                    if let Some(diff) = &e.diff_hint {
                        eprintln!("{diff}");
                    }
                    ExitCode::from(1)
                }
            }
        }
        "audit" => {
            if !positionals.is_empty() {
                eprintln!("nexa: `nexa repair audit` takes no positional arguments");
                return ExitCode::from(2);
            }
            match store.read_audit(since.as_deref()) {
                Ok(records) => {
                    if json_out {
                        let mut out = String::from("[\n");
                        for (idx, rec) in records.iter().enumerate() {
                            out.push_str("  ");
                            out.push_str(&rec.to_jsonl_line());
                            if idx + 1 < records.len() {
                                out.push(',');
                            }
                            out.push('\n');
                        }
                        out.push(']');
                        println!("{out}");
                    } else {
                        for rec in &records {
                            println!("{}", rec.to_jsonl_line());
                        }
                    }
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("error[{}]: {}", e.code, e.message);
                    ExitCode::from(1)
                }
            }
        }
        other => {
            eprintln!(
                "nexa: unknown `repair` subcommand `{other}` (expected status|diff|apply|rollback|audit)"
            );
            ExitCode::from(2)
        }
    }
}

fn lookup_tx_diff(
    store: &TxStore,
    tx_id: &str,
) -> Result<Vec<(String, String)>, nexa_recovery::RecoveryError> {
    let records = store.read_audit(None)?;
    if let Some(rec) = records.iter().rev().find(|r| r.tx_id == tx_id) {
        let mut out = Vec::new();
        for ch in &rec.changes {
            let diff = if !ch.unified_diff.is_empty() {
                ch.unified_diff.clone()
            } else {
                let pre_bytes = fs::read(store.root().join(&ch.snapshot_path)).unwrap_or_default();
                let pre_text = String::from_utf8_lossy(&pre_bytes);
                let cur_text = fs::read_to_string(store.root().join(&ch.path)).unwrap_or_default();
                unified_diff(&ch.path, &pre_text, &cur_text)
            };
            out.push((ch.path.clone(), diff));
        }
        return Ok(out);
    }
    // Also support diffing a stored proposal_id without modifying disk!
    let index = store.load_index()?;
    if let Some(prop) = index.proposals.get(tx_id) {
        return Ok(vec![(
            "(proposal)".to_string(),
            format!(
                "# proposal {tx_id} [stage={}, tier={}, status={}]: {}\n",
                prop.stage.as_str(),
                prop.tier.as_str(),
                prop.user_approval_status.as_str(),
                prop.reason
            ),
        )]);
    }
    Err(nexa_recovery::RecoveryError::new(
        nexa_recovery::codes::AGT_TX_NOT_FOUND,
        format!("transaction `{tx_id}` not found in `.nexa/agent-tx/`"),
    ))
}

fn parse_manifest_surface(s: Option<&str>) -> Surface {
    match s {
        Some("pro") => Surface::Pro,
        Some("mixed") => Surface::Mixed,
        _ => Surface::Compact,
    }
}

#[allow(dead_code)]
const _: &str = AUDIT_SCHEMA_V1;
#[allow(dead_code)]
fn _keep_surface(_: &GlobalOpts) {}
