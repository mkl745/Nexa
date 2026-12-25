//! Legacy single-file mode for `tokens`, `parse`, `check`, `build`, `run`
//! and `fmt` when an explicit `.nx` source file (not a package) is given.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use nexa_ast::Surface;
use nexa_codegen::CodegenBackend as _;
use nexa_codegen::{ArtifactKind, BuildProfile, CodegenOptions, TargetSpec, TargetTriple};
use nexa_codegen_c::C11Backend;
use nexa_hir::{dump_crate, lower_to_hir, verify_hir};
use nexa_lexer::lex;
use nexa_mir::{OptLevel, OptStats, compile_hir_to_verified_mir, dump_mir};
use nexa_parser::parse;
use nexa_sema::analyze_full;
use nexa_sema::model::SourceUnit;
use nexa_source::SourceMap;

use crate::{GlobalOpts, emit_diagnostics};

static RUN_SEQ: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy, PartialEq, Eq)]
enum EmitKind {
    Artifact(ArtifactKind),
    Hir,
    Mir,
    C,
}

struct FileOpts {
    surface: Option<Surface>,
    output: Option<PathBuf>,
    emit: EmitKind,
    emit_meta: Option<PathBuf>,
    debug_map: Option<PathBuf>,
    timings: Option<PathBuf>,
    release: bool,
    opt_level: Option<OptLevel>,
    overflow: nexa_codegen::OverflowMode,
    sanitizers: Vec<nexa_codegen::Sanitizer>,
    strip: bool,
    no_line_directives: bool,
    keep_temps: bool,
    target: Option<String>,
    cc: Option<PathBuf>,
    link_args: Vec<String>,
}

impl From<&GlobalOpts> for FileOpts {
    fn from(o: &GlobalOpts) -> Self {
        let emit = match &o.emit {
            Some(nexa_build::pipeline::EmitRequest::Artifact(k)) => EmitKind::Artifact(*k),
            Some(nexa_build::pipeline::EmitRequest::Hir) => EmitKind::Hir,
            Some(nexa_build::pipeline::EmitRequest::Mir) => EmitKind::Mir,
            Some(nexa_build::pipeline::EmitRequest::C) => EmitKind::C,
            Some(nexa_build::pipeline::EmitRequest::Check) | None => {
                EmitKind::Artifact(ArtifactKind::Executable)
            }
        };
        Self {
            surface: o.surface,
            output: o.output.clone(),
            emit,
            emit_meta: o.emit_meta.clone(),
            debug_map: o.debug_map.clone(),
            timings: o.timings.clone(),
            release: o.release,
            opt_level: o.opt_level,
            overflow: o.overflow,
            sanitizers: o.sanitizers.clone(),
            strip: o.strip,
            no_line_directives: o.no_line_directives,
            keep_temps: o.keep_temps,
            target: o.target.clone(),
            cc: o.cc.clone(),
            link_args: o.link_args.clone(),
        }
    }
}

fn read_source(path: &Path) -> Result<(SourceMap, nexa_source::FileId, String), ExitCode> {
    let source = match fs::read_to_string(path) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("nexa: cannot read {}: {e}", path.display());
            return Err(ExitCode::from(2));
        }
    };
    let mut sources = SourceMap::new();
    let file = sources.add_file(path.to_path_buf(), source.clone());
    Ok((sources, file, source))
}

pub fn cmd_tokens(input: &Path, opts: &GlobalOpts) -> ExitCode {
    let Ok((sources, file, source)) = read_source(input) else {
        return ExitCode::from(2);
    };
    let result = lex(file, &source);
    for token in &result.tokens {
        println!(
            "{}\t{}..{}\t{:?}",
            token.kind.name(),
            token.span.start.0,
            token.span.end.0,
            token.text
        );
    }
    emit_diagnostics(&result.diagnostics, &sources, opts.diag_format);
    if result.diagnostics.has_errors() {
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    }
}

pub fn cmd_parse(input: &Path, opts: &GlobalOpts) -> ExitCode {
    let surface = opts.surface.unwrap_or(Surface::Compact);
    let Ok((sources, file, source)) = read_source(input) else {
        return ExitCode::from(2);
    };
    let result = parse(file, &source, surface);
    println!("{:#?}", result.program);
    emit_diagnostics(&result.diagnostics, &sources, opts.diag_format);
    if result.diagnostics.has_errors() {
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    }
}

pub fn cmd_check(input: &Path, opts: &GlobalOpts) -> ExitCode {
    let surface = opts.surface.unwrap_or(Surface::Compact);
    if opts.keep_going {
        return crate::repair_cli::run_file_keep_going_check(input, surface, opts.diag_format);
    }
    if opts.repair_mode == crate::repair_cli::RepairMode::Syntax
        && let Err(code) = crate::repair_cli::apply_syntax_repair_single_file(
            input,
            surface,
            "check",
            opts.diag_format,
        )
    {
        return code;
    }
    if opts.repair_mode == crate::repair_cli::RepairMode::Suggest {
        return crate::repair_cli::run_file_repair_suggest(
            input,
            surface,
            "check",
            opts.diag_format,
        );
    }
    let ws_root = crate::repair_cli::workspace_root_for_file(input);
    let Ok((mut sources, file, source)) = read_source(input) else {
        return ExitCode::from(2);
    };
    let parsed = parse(file, &source, surface);
    if parsed.diagnostics.has_errors() {
        emit_diagnostics(&parsed.diagnostics, &sources, opts.diag_format);
        let rel = input
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| input.display().to_string());
        let err_cnt = parsed
            .diagnostics
            .as_slice()
            .iter()
            .filter(|d| d.severity == nexa_diag::Severity::Error)
            .count()
            .max(1);
        let _ = crate::repair_cli::record_failed_partial_state(
            &ws_root,
            "check",
            vec![rel],
            err_cnt,
            false,
        );
        return ExitCode::from(1);
    }
    let unit = SourceUnit {
        file,
        module_path: Vec::new(),
        program: parsed.program,
    };
    let (model, diagnostics) = nexa_sema::analyze(vec![unit], &mut sources, surface);
    emit_diagnostics(&diagnostics, &sources, opts.diag_format);
    if diagnostics.has_errors() {
        let rel = input
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| input.display().to_string());
        let err_cnt = diagnostics
            .as_slice()
            .iter()
            .filter(|d| d.severity == nexa_diag::Severity::Error)
            .count()
            .max(1);
        let _ = crate::repair_cli::record_failed_partial_state(
            &ws_root,
            "check",
            vec![rel],
            err_cnt,
            false,
        );
        return ExitCode::from(1);
    }
    println!(
        "check passed: {} function(s) analyzed",
        model.functions.len()
    );
    ExitCode::SUCCESS
}

/// Projects the frozen parser's item list into the Studio symbol outline
/// (kind/name/line) — a structured inspect-style projection, never a
/// parallel parser (PREVIEW_ARCHITECTURE §7 W6 row).
fn outline_items(
    program: &nexa_ast::Program,
    sources: &SourceMap,
) -> Vec<nexa_preview::studio::OutlineItem> {
    use nexa_ast::ItemKind;
    use nexa_preview::studio::OutlineItem;
    program
        .items
        .iter()
        .filter_map(|item| {
            let (kind, name): (&str, String) = match &item.kind {
                ItemKind::Function(f) => ("function", f.name.clone()),
                ItemKind::Struct(d) => ("struct", d.name.clone()),
                ItemKind::Enum(d) => ("enum", d.name.clone()),
                ItemKind::Trait(d) => ("trait", d.name.clone()),
                ItemKind::TypeAlias(d) => ("type alias", d.name.clone()),
                ItemKind::Const(d) => ("const", d.name.clone()),
                ItemKind::Module(d) => ("module", d.name.clone()),
                ItemKind::Component(d) => ("component", d.name.clone()),
                ItemKind::Impl(_) => ("impl", String::new()),
                ItemKind::Use(_) => ("use", String::new()),
                ItemKind::Extern(_) => ("extern", String::new()),
                _ => return None,
            };
            let line = sources
                .line_column(item.span)
                .map(|lc| lc.line)
                .unwrap_or(0);
            Some(OutlineItem {
                kind: kind.to_string(),
                name,
                line,
            })
        })
        .collect()
}

/// Projects real Stage L1+L2 LSP capabilities from `nexa_lsp::LspServer::build_capabilities_json()`
/// into `nexa_preview::studio::LspEditorDoc` (Stage L3; strictly read-only, no TCP).
fn project_lsp_editor_doc(
    root_dir: &Path,
    surface: Option<Surface>,
) -> nexa_preview::studio::LspEditorDoc {
    use nexa_preview::studio::{LspCapabilityDoc, LspEditorDoc};

    let server = nexa_lsp::LspServer::new(nexa_lsp::ServerConfig {
        root_dir: root_dir.to_path_buf(),
        enable_formatting: true,
        surface,
    });
    let caps_json = server.build_capabilities_json().to_canonical_string();
    let Ok(val) = nexa_http::Value::parse(&caps_json) else {
        return LspEditorDoc::stage_l1_l2_default();
    };
    let nexa_http::Value::Object(map) = val else {
        return LspEditorDoc::stage_l1_l2_default();
    };
    let flag = |k: &str| -> bool { matches!(map.get(k), Some(nexa_http::Value::Bool(true))) };
    let obj_present = |k: &str| -> bool { matches!(map.get(k), Some(nexa_http::Value::Object(_))) };

    let mut capabilities = Vec::new();
    capabilities.push(LspCapabilityDoc {
        name: "textDocument/publishDiagnostics".to_string(),
        status: "implemented (L1)".to_string(),
        detail: "verbatim nexa-diag schema v1 codes and spans (on open/change/save)".to_string(),
    });
    if flag("documentSymbolProvider") || flag("workspaceSymbolProvider") {
        capabilities.push(LspCapabilityDoc {
            name: "textDocument/documentSymbol + workspace/symbol".to_string(),
            status: "implemented (L1)".to_string(),
            detail: "hierarchical AST items and bounded workspace symbol search".to_string(),
        });
    }
    if flag("hoverProvider") || flag("definitionProvider") || flag("referencesProvider") {
        capabilities.push(LspCapabilityDoc {
            name: "textDocument/hover + definition + references".to_string(),
            status: "implemented (L1)".to_string(),
            detail: "SemanticModel types, ownership modes, and resolved sites".to_string(),
        });
    }
    if obj_present("completionProvider")
        || obj_present("signatureHelpProvider")
        || flag("documentHighlightProvider")
    {
        capabilities.push(LspCapabilityDoc {
            name: "textDocument/completion + signatureHelp + documentHighlight".to_string(),
            status: "implemented (L2)".to_string(),
            detail: "scope-aware identifiers, `.`/`:` triggers, and borrow/mut/take signatures"
                .to_string(),
        });
    }
    if obj_present("codeActionProvider") || obj_present("renameProvider") {
        capabilities.push(LspCapabilityDoc {
            name: "textDocument/codeAction + prepareRename + rename".to_string(),
            status: "implemented (L2, gated)".to_string(),
            detail: "T1 preferred / T2 review-required (never T3); approval-gated rename honoring ADR-0034 Core fences".to_string(),
        });
    }
    if flag("inlayHintProvider")
        || flag("documentFormattingProvider")
        || flag("documentRangeFormattingProvider")
    {
        capabilities.push(LspCapabilityDoc {
            name: "textDocument/inlayHint + formatting + rangeFormatting".to_string(),
            status: "implemented (L2)".to_string(),
            detail:
                "Compact inferred types and trivia-preserving comment-conserving region formatting"
                    .to_string(),
        });
    }

    let mut unsupported = Vec::new();
    if !flag("callHierarchyProvider") {
        unsupported.push("callHierarchyProvider (false)".to_string());
    }
    if !flag("typeHierarchyProvider") {
        unsupported.push("typeHierarchyProvider (false)".to_string());
    }
    if matches!(
        map.get("semanticTokensProvider"),
        Some(nexa_http::Value::Null) | None
    ) {
        unsupported.push("semanticTokensProvider (null)".to_string());
    }
    if !flag("codeLensProvider") {
        unsupported.push("codeLensProvider (false)".to_string());
    }
    if !flag("executeCommandProvider") {
        unsupported.push("executeCommandProvider (false)".to_string());
    }
    let dap_false = match map.get("experimental") {
        Some(nexa_http::Value::Object(exp)) => {
            matches!(
                exp.get("dapServer"),
                Some(nexa_http::Value::Bool(false)) | None
            )
        }
        _ => true,
    };
    if dap_false {
        unsupported.push("dapServer (false — Stage D2 deferred; ADR-0045)".to_string());
        unsupported.push("nexaVariableInspection (false)".to_string());
        unsupported.push("ownershipStateInspection (false)".to_string());
        unsupported.push("uiStateDebugger (false — OQ-UI-22 & OQ-PRV-02 OPEN)".to_string());
    }

    LspEditorDoc {
        server_command: format!("nexa lsp --root {}", root_dir.display()),
        transport: "stdio JSON-RPC 2.0 (Content-Length framed; no TCP socket)".to_string(),
        protocol_version: "LSP 3.17/3.18".to_string(),
        read_only_studio_boundary: true,
        dap_server: !dap_false,
        capabilities,
        unsupported_capabilities: unsupported,
    }
}

/// Reads real NACR Stage E audit records from `<ws_root>/.nexa/agent-tx/audit.jsonl`
/// (Stage L3). Returns `(entries, audit_present)` — never fabricates entries when absent.
fn load_recovery_history(ws_root: &Path) -> (Vec<nexa_preview::studio::RecoveryEntryDoc>, bool) {
    use nexa_preview::studio::RecoveryEntryDoc;

    let audit_file = ws_root.join(".nexa/agent-tx/audit.jsonl");
    if !audit_file.is_file() {
        return (Vec::new(), false);
    }
    let Ok(store) = nexa_recovery::TxStore::open(ws_root) else {
        return (Vec::new(), true);
    };
    let Ok(records) = store.read_audit(None) else {
        return (Vec::new(), true);
    };
    const MAX_STUDIO_RECOVERY_ENTRIES: usize = 128;
    let start = records.len().saturating_sub(MAX_STUDIO_RECOVERY_ENTRIES);
    let entries = records[start..]
        .iter()
        .map(|r| RecoveryEntryDoc {
            tx_id: r.tx_id.clone(),
            timestamp_epoch: r.timestamp_epoch,
            stage: r.stage.as_str().to_string(),
            tier: r.tier.clone(),
            trigger: r.trigger.clone(),
            reason: r.reason.clone(),
            user_approval_status: r.user_approval_status.as_str().to_string(),
            rollback_state: r.rollback_state.as_str().to_string(),
            changed_files: r.changes.iter().map(|c| c.path.clone()).collect(),
        })
        .collect();
    (entries, true)
}

/// `nexa studio` — the staged developer interface (Workstream 6 / Stage L3). Builds
/// the deterministic Studio bundle from existing structured surfaces and
/// optionally serves it behind the §5.4 local boundary.
pub fn cmd_studio(input: &Path, opts: &GlobalOpts) -> ExitCode {
    use nexa_preview::studio::{BuildStep, SourceFile, StudioInput, render_studio_bundle};

    if opts.preview_port.is_some() && !opts.studio_serve {
        eprintln!("nexa: `--port` requires `--serve`");
        return ExitCode::from(2);
    }
    let Some(out_dir) = opts.output.clone() else {
        eprintln!("nexa: studio requires `-o, --output <dir>` (artifact directory)");
        return ExitCode::from(2);
    };

    let mut steps: Vec<BuildStep> = Vec::new();
    let mut push = |name: &str, ok: bool, detail: String| {
        steps.push(BuildStep {
            name: name.to_string(),
            ok,
            detail,
        });
    };

    // 1. Load source (existing CLI surface).
    let (mut sources, file, source) = match read_source(input) {
        Ok(v) => v,
        Err(code) => return code,
    };
    let source_sha = nexa_codegen::sha256::hex(source.as_bytes());
    let source_doc = SourceFile {
        path: input.display().to_string(),
        content: source.clone(),
        sha256: source_sha,
    };
    push("load source", true, format!("{} bytes", source.len()));

    // 2. Parse (frozen parser) → symbol outline + diagnostics.
    let surface = opts.surface.unwrap_or(Surface::Compact);
    let parsed = parse(file, &source, surface);
    let outline = outline_items(&parsed.program, &sources);
    push(
        "parse",
        !parsed.diagnostics.has_errors(),
        format!("{} item(s)", outline.len()),
    );

    // 3. Check (frozen sema) — the same `nexa check` projection.
    let diagnostics = if parsed.diagnostics.has_errors() {
        parsed.diagnostics.clone()
    } else {
        let unit = SourceUnit {
            file,
            module_path: Vec::new(),
            program: parsed.program,
        };
        let (_model, diagnostics) = nexa_sema::analyze(vec![unit], &mut sources, surface);
        diagnostics
    };
    push(
        "check",
        !diagnostics.has_errors(),
        if diagnostics.has_errors() {
            "diagnostics present".to_string()
        } else {
            "clean".to_string()
        },
    );
    // Exactly the CLI's `--diagnostic-format json` projection (an array of
    // the stable per-diagnostic envelopes) — the same diagnostic list.
    let diagnostics_json = format!(
        "[{}]",
        diagnostics
            .as_slice()
            .iter()
            .map(|d| d.to_json(&sources))
            .collect::<Vec<_>>()
            .join(",")
    );

    // 4. Project explorer document (existing manifest/build-graph surface).
    let manifest_path = opts.studio_manifest.clone().unwrap_or_else(|| {
        input
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .join("nexa.toml")
    });
    let project = load_project_doc(&manifest_path, &mut push);

    // 4b. Stage L3 feeds: real NACR audit log (`.nexa/agent-tx/audit.jsonl`, never fabricated)
    //     and live `nexa lsp` Stage L1+L2 capability matrix (strictly read-only, no TCP).
    let ws_root = if manifest_path.is_file() {
        manifest_path
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."))
    } else {
        input
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."))
    };
    let (recovery_entries, recovery_audit_present) = load_recovery_history(&ws_root);
    let lsp_editor = project_lsp_editor_doc(&ws_root, opts.surface);

    // 5. Preview evaluation (shared 10B pipeline) — optional component.
    let artifact;
    let mut eval_error: Option<String> = None;
    if opts.preview_component.is_some() {
        match crate::evaluate_preview(input, opts, "studio") {
            Ok(a) => {
                artifact = a;
                push("preview evaluate", true, "interpreted session".to_string());
            }
            Err(code) => {
                if code == ExitCode::from(2) {
                    return code;
                }
                eval_error =
                    Some("preview evaluation failed (see stderr / diagnostics)".to_string());
                artifact = static_analysis_artifact();
                push(
                    "preview evaluate",
                    false,
                    eval_error.clone().unwrap_or_default(),
                );
            }
        }
    } else {
        artifact = static_analysis_artifact();
        push(
            "preview evaluate",
            true,
            "skipped — no `--component` selected".to_string(),
        );
    }

    // 6. SVG projection (10C/10D pipeline).
    let device = opts.preview_device.as_deref().unwrap_or("phone");
    let svg_result =
        crate::render_preview_svg(device, &opts.preview_theme, opts.preview_bounds, &artifact);
    if let Some(message) = &svg_result.error {
        push("svg projection", !svg_result.fatal, message.clone());
    } else {
        push("svg projection", true, "rendered".to_string());
    }

    // 7. Studio bundle (deterministic documents).
    let viewport = match nexa_preview::svg::parse_viewport(device) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("nexa: {e}");
            return ExitCode::from(2);
        }
    };
    let bundle = match render_studio_bundle(&StudioInput {
        artifact: &artifact,
        svg: &svg_result.body,
        tui_frame: &artifact.frame,
        viewport,
        theme: &opts.preview_theme,
        bounds: opts.preview_bounds,
        source: &source_doc,
        outline: &outline,
        project,
        diagnostics_json: &diagnostics_json,
        build_steps: &steps,
        recovery_entries: &recovery_entries,
        recovery_audit_path: Some(".nexa/agent-tx/audit.jsonl"),
        recovery_audit_present,
        lsp_editor: Some(lsp_editor),
    }) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("nexa: studio: {e}");
            return ExitCode::from(1);
        }
    };

    if let Err(e) = std::fs::create_dir_all(&out_dir) {
        eprintln!("nexa: {}: {e}", out_dir.display());
        return ExitCode::from(2);
    }
    for (name, _, body) in bundle.documents() {
        if let Err(e) = std::fs::write(out_dir.join(name), body) {
            eprintln!("nexa: {}: {e}", out_dir.display());
            return ExitCode::from(2);
        }
    }

    if opts.studio_serve {
        use nexa_preview::web::{ServerDocs, ViewerServer};
        let docs = ServerDocs {
            root: "studio.html",
            docs: bundle
                .documents()
                .into_iter()
                .map(|(n, ct, body)| (n, ct, body.to_string()))
                .collect(),
        };
        let server = match ViewerServer::bind_docs(docs, opts.preview_port.unwrap_or(0)) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("nexa: studio: {e}");
                return ExitCode::from(1);
            }
        };
        // §5.4: the CSPRNG per-session token is printed by the CLI.
        eprintln!(
            "nexa: studio: http://{}/?token={} (read-only; Ctrl-C to stop)",
            server.addr(),
            server.token()
        );
        if let Err(e) = server.serve_forever() {
            eprintln!("nexa: studio: {e}");
            return ExitCode::from(1);
        }
        return ExitCode::SUCCESS;
    }

    if eval_error.is_some() || diagnostics.has_errors() {
        return ExitCode::from(1);
    }
    ExitCode::SUCCESS
}

/// Loads the project explorer document from an existing manifest surface
/// (`nexa_build::manifest`), recording the step in the build log.
fn load_project_doc(
    manifest_path: &Path,
    push: &mut dyn FnMut(&str, bool, String),
) -> Option<nexa_preview::studio::ProjectDoc> {
    use nexa_preview::studio::{DependencyDoc, ProjectDoc, TargetDoc};
    let text = match std::fs::read_to_string(manifest_path) {
        Ok(t) => t,
        Err(_) => {
            push(
                "manifest",
                true,
                "no package manifest in context".to_string(),
            );
            return None;
        }
    };
    let manifest = match nexa_build::manifest::parse_manifest(manifest_path, &text) {
        Ok(m) => m,
        Err(e) => {
            push("manifest", false, format!("manifest error: {e}"));
            return None;
        }
    };
    let target = |t: &nexa_build::manifest::TargetDecl| TargetDoc {
        name: t.name.clone(),
        path: t.path.display().to_string(),
        is_lib: t.is_lib,
    };
    let doc = ProjectDoc {
        manifest_path: manifest_path.display().to_string(),
        name: manifest.name.clone(),
        version: manifest.version.clone(),
        edition: manifest.edition.clone(),
        bins: manifest.bins.iter().map(target).collect(),
        lib: manifest.lib.as_ref().map(target),
        dependencies: manifest
            .dependencies
            .values()
            .map(|d| DependencyDoc {
                name: d.name.clone(),
                path: d.path.as_ref().map(|p| p.display().to_string()),
                features: d.features.clone(),
                optional: d.optional,
            })
            .collect(),
        features: manifest
            .features
            .iter()
            .map(|(n, items)| (n.clone(), items.clone()))
            .collect(),
        workspace_members: manifest.workspace_members.clone(),
    };
    push(
        "manifest",
        true,
        format!("{} ({})", doc.name, manifest_path.display()),
    );
    Some(doc)
}

/// Honest static-analysis fallback session (provenance Mode::StaticAnalysis
/// — "diagnostics/structure/lints only; no behavioral claim") when preview
/// evaluation is skipped or fails.
fn static_analysis_artifact() -> nexa_preview::engine::PreviewArtifact {
    use nexa_preview::engine::PreviewArtifact;
    use nexa_preview::provenance::{Mode, Provenance};
    PreviewArtifact {
        root: None,
        frame: String::new(),
        provenance: Provenance::new(Mode::StaticAnalysis),
        diagnostics: Vec::new(),
        placeholders: Vec::new(),
        inspector: nexa_http::Value::Object(std::collections::BTreeMap::new()),
    }
}

pub fn cmd_build(input: &Path, gopts: &GlobalOpts) -> ExitCode {
    let t_total = Instant::now();
    let mut timings = nexa_build::BuildPhaseTimingsMs::default();
    let opts = FileOpts::from(gopts);
    let surface = opts.surface.unwrap_or(Surface::Mixed);
    let ws_root = crate::repair_cli::workspace_root_for_file(input);
    let rel = input
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| input.display().to_string());
    if gopts.allow_partial {
        let report = nexa_build::BuildStateReport::new(
            "build",
            nexa_build::BuildState::PreviewOnly,
            true,
            nexa_build::DiagnosticSummary {
                error_count: 1,
                warning_count: 0,
                failed_units: vec![rel.clone()],
                skipped_units: Vec::new(),
            },
            Vec::new(),
            vec![rel.clone()],
            std::collections::BTreeMap::new(),
            None,
        );
        let _ = nexa_build::write_partial_manifest(&ws_root, &report);
        eprintln!(
            "error[E0850]: `nexa build --allow-partial` is forbidden; production builds require `COMPLETE`. build_state: PREVIEW_ONLY (release_eligible: false)"
        );
        return ExitCode::from(1);
    }
    if gopts.repair_mode == crate::repair_cli::RepairMode::Syntax
        && let Err(code) = crate::repair_cli::apply_syntax_repair_single_file(
            input,
            surface,
            "build",
            gopts.diag_format,
        )
    {
        return code;
    }
    if gopts.repair_mode == crate::repair_cli::RepairMode::Suggest {
        return crate::repair_cli::run_file_repair_suggest(
            input,
            surface,
            "build",
            gopts.diag_format,
        );
    }
    let Ok((mut sources, file, source)) = read_source(input) else {
        return ExitCode::from(2);
    };
    let parsed = parse(file, &source, surface);
    if parsed.diagnostics.has_errors() {
        emit_diagnostics(&parsed.diagnostics, &sources, gopts.diag_format);
        let err_cnt = parsed
            .diagnostics
            .as_slice()
            .iter()
            .filter(|d| d.severity == nexa_diag::Severity::Error)
            .count()
            .max(1);
        let report = crate::repair_cli::record_failed_partial_state(
            &ws_root,
            "build",
            vec![rel],
            err_cnt,
            gopts.keep_going,
        );
        if gopts.diag_format == crate::DiagFormat::Text {
            eprintln!(
                "build_state: {} (release_eligible: {})",
                report.build_state.as_str(),
                report.release_eligible
            );
        }
        return ExitCode::from(1);
    }
    let unit = SourceUnit {
        file,
        module_path: Vec::new(),
        program: parsed.program,
    };
    let t_sema = Instant::now();
    let analysis = analyze_full(vec![unit], &mut sources, surface);
    timings.sema = t_sema.elapsed().as_secs_f64() * 1000.0;
    if analysis.diagnostics.has_errors() {
        emit_diagnostics(&analysis.diagnostics, &sources, gopts.diag_format);
        let err_cnt = analysis
            .diagnostics
            .as_slice()
            .iter()
            .filter(|d| d.severity == nexa_diag::Severity::Error)
            .count()
            .max(1);
        let report = crate::repair_cli::record_failed_partial_state(
            &ws_root,
            "build",
            vec![rel],
            err_cnt,
            gopts.keep_going,
        );
        if gopts.diag_format == crate::DiagFormat::Text {
            eprintln!(
                "build_state: {} (release_eligible: {})",
                report.build_state.as_str(),
                report.release_eligible
            );
        }
        return ExitCode::from(1);
    }

    // `#[link(...)]` metadata is declared on `extern "C"` blocks; collect it
    // here so the driver never guesses a library name. Declared dependencies are
    // appended to any `--link-arg` values in declaration order.
    let programs: Vec<nexa_ast::Program> =
        analysis.units.iter().map(|u| u.program.clone()).collect();
    let (links, link_diags) = nexa_ffi::collect_link_directives(&programs);
    if !link_diags.is_empty() {
        let mut diags = nexa_diag::Diagnostics::new();
        for d in link_diags {
            let span = d.span.unwrap_or_else(|| nexa_source::Span::point(file, 0));
            diags.push(nexa_diag::Diagnostic::error(
                d.code,
                nexa_diag::Stage::Link,
                span,
                format!("{}: {}", d.item.unwrap_or_else(|| "link".into()), d.message),
            ));
        }
        emit_diagnostics(&diags, &sources, gopts.diag_format);
        return ExitCode::from(1);
    }

    let t_hir = Instant::now();
    let (hir, hir_diags) = lower_to_hir(&analysis);
    if hir_diags.has_errors() {
        emit_diagnostics(&hir_diags, &sources, gopts.diag_format);
        return ExitCode::from(1);
    }
    let hir_ver = verify_hir(&hir);
    if hir_ver.has_errors() {
        emit_diagnostics(&hir_ver, &sources, gopts.diag_format);
        return ExitCode::from(1);
    }
    timings.hir_and_verify = t_hir.elapsed().as_secs_f64() * 1000.0;
    if opts.emit == EmitKind::Hir {
        let text = dump_crate(&hir);
        return write_text_output(opts.output.as_deref(), &text);
    }

    let profile = if opts.release {
        BuildProfile::Release
    } else {
        BuildProfile::Debug
    };
    let opt_level = opts.opt_level.unwrap_or(match profile {
        BuildProfile::Debug => OptLevel::O0,
        BuildProfile::Release => OptLevel::O2,
    });

    let t_mir = Instant::now();
    let (verified, opt_stats): (_, OptStats) = match compile_hir_to_verified_mir(&hir, opt_level) {
        Ok(pair) => pair,
        Err(diags) => {
            emit_diagnostics(&diags, &sources, gopts.diag_format);
            return ExitCode::from(1);
        }
    };
    timings.mir_and_verify = t_mir.elapsed().as_secs_f64() * 1000.0;

    if opts.emit == EmitKind::Mir {
        let text = dump_mir(verified.program());
        return write_text_output(opts.output.as_deref(), &text);
    }

    let target = match &opts.target {
        Some(t) => match TargetTriple::parse(t) {
            Ok(tr) => TargetSpec::from_triple(&tr),
            Err(e) => {
                eprintln!("nexa: {e}");
                return ExitCode::from(2);
            }
        },
        None => TargetSpec::host(),
    };

    let artifact_kind = match opts.emit {
        EmitKind::Artifact(k) => k,
        EmitKind::C => {
            if verified.program().entry.is_some() {
                ArtifactKind::Executable
            } else {
                ArtifactKind::Object
            }
        }
        EmitKind::Hir | EmitKind::Mir => unreachable!(),
    };

    let out_path = opts
        .output
        .clone()
        .unwrap_or_else(|| default_output_path(input, &target, artifact_kind));

    let mut cg_opts = CodegenOptions::for_host(out_path, profile);
    cg_opts.target = target.clone();
    cg_opts.artifact_kind = artifact_kind;
    cg_opts.opt_level = opt_level;
    cg_opts.overflow = opts.overflow;
    cg_opts.line_directives = !opts.no_line_directives;
    cg_opts.strip = opts.strip;
    cg_opts.emit_debug_map = opts.debug_map.is_some();
    cg_opts.sanitizers = opts.sanitizers.clone();
    cg_opts.cc = opts.cc.clone();
    cg_opts.link_args = opts.link_args.clone();
    for link in &links {
        cg_opts.link_args.extend(link.linker_args());
    }
    cg_opts.keep_temps = opts.keep_temps;
    cg_opts.opt_stats = opt_stats;
    cg_opts.reproducible = !gopts.no_repro;
    cg_opts.source_date_epoch = gopts.source_date_epoch;

    if opts.emit == EmitKind::C {
        match nexa_codegen_c::emit_c11(&verified, &sources, &cg_opts) {
            Ok((c_src, _)) => return write_text_output(opts.output.as_deref(), &c_src),
            Err(diags) => {
                emit_diagnostics(&diags, &sources, gopts.diag_format);
                return ExitCode::from(1);
            }
        }
    }

    let backend = C11Backend;
    match backend.emit_and_link(&verified, &sources, &cg_opts) {
        Ok(res) => {
            for w in &res.warnings {
                eprintln!("warning: {w}");
            }
            timings.codegen_c = res.codegen_c_ms;
            timings.cc_and_link = res.cc_link_ms;
            timings.total = t_total.elapsed().as_secs_f64() * 1000.0;
            let is_debug_unstripped =
                profile == BuildProfile::Debug && !opts.strip && !opts.no_line_directives;
            if let Some(meta_path) = &opts.emit_meta {
                if let Err(e) = fs::write(meta_path, res.metadata.to_json()) {
                    eprintln!(
                        "nexa: failed to write metadata `{}`: {e}",
                        meta_path.display()
                    );
                    return ExitCode::from(2);
                }
                if is_debug_unstripped
                    && let Some(dbg_json) = &res.debug_map_json
                    && let Err(e) =
                        crate::debug_profile_cli::write_sibling_debug_map(meta_path, dbg_json)
                {
                    eprintln!(
                        "nexa: failed to write debug map beside `{}`: {e}",
                        meta_path.display()
                    );
                    return ExitCode::from(2);
                }
            }
            if let Some(dbg_path) = &opts.debug_map {
                let Some(dbg_json) = &res.debug_map_json else {
                    eprintln!("nexa: debug map unavailable (backend did not emit C11 debug map)");
                    return ExitCode::from(1);
                };
                if let Err(e) = crate::debug_profile_cli::write_debug_map_file(dbg_path, dbg_json) {
                    eprintln!(
                        "nexa: failed to write debug map `{}`: {e}",
                        dbg_path.display()
                    );
                    return ExitCode::from(2);
                }
            }
            if let Some(timings_path) = &opts.timings {
                let report = crate::debug_profile_cli::build_profile_report_from_single_file(
                    gopts,
                    &target,
                    profile,
                    source.as_bytes(),
                    Some(&res.sha256),
                    timings,
                );
                if let Err(e) = crate::debug_profile_cli::write_timings_file(timings_path, &report)
                {
                    eprintln!(
                        "nexa: failed to write timings `{}`: {e}",
                        timings_path.display()
                    );
                    return ExitCode::from(2);
                }
            }
            ExitCode::SUCCESS
        }
        Err(diags) => {
            emit_diagnostics(&diags, &sources, gopts.diag_format);
            ExitCode::from(1)
        }
    }
}

#[allow(clippy::field_reassign_with_default)]
pub fn cmd_run(input: &Path, gopts: &GlobalOpts) -> ExitCode {
    let seq = RUN_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp_bin = gopts.output.clone().unwrap_or_else(|| {
        let stem = input
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("nexa_bin");
        env::temp_dir().join(format!("nexa_run_{stem}_{}_{}", std::process::id(), seq))
    });
    let mut build_opts = GlobalOpts::default();
    build_opts.surface = gopts.surface;
    build_opts.diag_format = gopts.diag_format;
    build_opts.output = Some(tmp_bin.clone());
    build_opts.emit = Some(nexa_build::pipeline::EmitRequest::Artifact(
        ArtifactKind::Executable,
    ));
    build_opts.emit_meta = gopts.emit_meta.clone();
    build_opts.release = gopts.release;
    build_opts.opt_level = gopts.opt_level;
    build_opts.overflow = gopts.overflow;
    build_opts.sanitizers = gopts.sanitizers.clone();
    build_opts.strip = gopts.strip;
    build_opts.no_line_directives = gopts.no_line_directives;
    build_opts.keep_temps = gopts.keep_temps;
    build_opts.no_repro = gopts.no_repro;
    build_opts.source_date_epoch = gopts.source_date_epoch;
    build_opts.target = gopts.target.clone();
    build_opts.cc = gopts.cc.clone();
    build_opts.link_args = gopts.link_args.clone();
    let status = cmd_build(input, &build_opts);
    if status != ExitCode::SUCCESS {
        return status;
    }
    let exec = Command::new(&tmp_bin).args(&gopts.args_after_sep).status();
    if gopts.output.is_none() && !gopts.keep_temps {
        let _ = fs::remove_file(&tmp_bin);
    }
    match exec {
        Ok(st) => {
            if let Some(code) = st.code() {
                ExitCode::from((code & 0xff) as u8)
            } else {
                // Terminated by signal (e.g. SIGABRT on panic).
                ExitCode::from(101)
            }
        }
        Err(e) => {
            eprintln!("nexa: failed to execute `{}`: {e}", tmp_bin.display());
            ExitCode::from(126)
        }
    }
}

fn default_output_path(input: &Path, target: &TargetSpec, kind: ArtifactKind) -> PathBuf {
    let stem = input
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("a.out");
    let dir = input
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    match kind {
        ArtifactKind::Executable => dir.join(format!("{stem}{}", target.exe_suffix)),
        ArtifactKind::Object => dir.join(format!("{stem}{}", target.obj_suffix)),
        ArtifactKind::StaticLib => dir.join(format!(
            "{}{stem}{}",
            target.staticlib_prefix, target.staticlib_suffix
        )),
        ArtifactKind::SharedLib => dir.join(format!(
            "{}{stem}{}",
            target.dylib_prefix, target.dylib_suffix
        )),
    }
}

fn write_text_output(path: Option<&Path>, text: &str) -> ExitCode {
    if let Some(p) = path {
        if let Some(parent) = p.parent().filter(|d| !d.as_os_str().is_empty())
            && let Err(e) = fs::create_dir_all(parent)
        {
            eprintln!("nexa: cannot create `{}`: {e}", parent.display());
            return ExitCode::from(2);
        }
        if let Err(e) = fs::write(p, text) {
            eprintln!("nexa: cannot write `{}`: {e}", p.display());
            return ExitCode::from(2);
        }
    } else {
        print!("{text}");
    }
    ExitCode::SUCCESS
}
