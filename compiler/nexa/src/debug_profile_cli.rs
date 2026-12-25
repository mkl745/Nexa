//! Stage D1 (`nexa debug`) and Stage P1 (`nexa profile`) CLI subcommands
//! (`LSP_DEBUGGER_PROFILER.md §4–§5`, `ADR-0045`).
//!
//! Honesty invariants:
//! - `nexa debug --status [--json]` reports Stage D1 C11 `#line` + host `-g` + `nexa.debug.map/v1`
//!   and optional host `gdb`/`lldb` discovery; DAP / variable inspection / UI state debugger
//!   are explicitly reported `false`.
//! - Any non-status `nexa debug ...` invocation (e.g. `--dap`) fails honestly with `E0847` exit 1.
//! - `nexa profile --build` runs real build-phase timing telemetry (`nexa.profile.build/v1`)
//!   with `host_specific_timing: true` and `excluded_from_reproducibility_and_cache_keys: true`.
//! - `nexa profile cpu [--out <file>] [--json] -- <cmd...>` probes Linux `perf` and
//!   `perf_event_paranoid` first; when absent/blocked, fails with `E0847` exit 1 and writes
//!   NO fabricated output file. When available and permitted, executes real `perf record -g`
//!   and `perf report --stdio`.
//! - `nexa profile heap|ui|preview|interpreted|mocked|static-analysis ...` fails honestly
//!   with `E0847` exit 1 without writing fabricated outputs.

use std::env;
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use nexa_ast::Surface;
use nexa_build::codes;
use nexa_build::debug_status::DebugStatusReport;
use nexa_build::pipeline::{CompileFailure, EmitRequest};
use nexa_build::profiler::{
    BUILD_PROFILE_SCHEMA_V1, BuildPhaseTimingsMs, BuildProfileReport, CpuProfileOutcome,
    hash_build_inputs, read_peak_rss_bytes, run_cpu_profile,
};
use nexa_build::system::{Project, System, sync_lockfile};
use nexa_codegen::{ArtifactKind, BuildProfile, TargetSpec, TargetTriple};
use nexa_mir::{OptStats, compile_hir_to_verified_mir};
use nexa_sema::analyze_full;
use nexa_sema::model::SourceUnit;
use nexa_source::SourceMap;

use crate::{DiagFormat, GlobalOpts, emit_diagnostics};

static PROFILE_TMP_SEQ: AtomicU64 = AtomicU64::new(0);

/// `nexa debug --status [--json]` (and honest `E0847` rejection of DAP / interactive debugging).
pub fn cmd_debug(args: &[String]) -> ExitCode {
    if args
        .iter()
        .any(|a| matches!(a.as_str(), "-h" | "--help" | "help"))
    {
        eprintln!(
            "USAGE:\n  nexa debug --status [--json]\n\nDESCRIPTION:\n  Reports honest Stage D1 debug capabilities (C11 #line directives, host -g symbols,\n  deterministic nexa.debug.map/v1, optional host gdb/lldb discovery).\n\nOPTIONS:\n  --status    Print debugger capability status\n  --json      Emit status in canonical nexa.debug.status/v1 JSON format\n  -h, --help  Show this help message\n\nNOTE:\n  DAP server (Stage D2), native Nexa variable/ownership inspection, and UI state\n  debugging are not implemented in this release (ADR-0045)."
        );
        return ExitCode::SUCCESS;
    }

    if args.is_empty() {
        eprintln!(
            "error[{}]: interactive debugger / DAP (Stage D2) is not implemented in this release; use `nexa debug --status [--json]` to inspect Stage D1 debug capabilities",
            codes::E0847
        );
        return ExitCode::from(1);
    }

    let mut want_status = false;
    let mut want_json = false;
    for arg in args {
        match arg.as_str() {
            "--status" | "status" => want_status = true,
            "--json" => want_json = true,
            other => {
                eprintln!(
                    "error[{}]: unsupported `nexa debug` option `{other}` — DAP server (Stage D2), native Nexa variable inspection, and UI state debugging are not implemented in this release; only `nexa debug --status [--json]` is supported (ADR-0045)",
                    codes::E0847
                );
                return ExitCode::from(1);
            }
        }
    }

    if !want_status {
        eprintln!(
            "error[{}]: interactive debugger / DAP (Stage D2) is not implemented in this release; pass `--status [--json]` to inspect Stage D1 debug capabilities",
            codes::E0847
        );
        return ExitCode::from(1);
    }

    let report = DebugStatusReport::probe_host();
    if want_json {
        print!("{}", report.to_json());
        let _ = std::io::stdout().flush();
    } else {
        print!("{}", report.to_human_summary());
        let _ = std::io::stdout().flush();
    }
    ExitCode::SUCCESS
}

/// `nexa profile --build ...` | `nexa profile cpu ...` | honest `E0847` on deferred modes.
pub fn cmd_profile(args: &[String]) -> ExitCode {
    if args.is_empty() {
        eprintln!(
            "error[{}]: missing profiler mode (expected `--build` or `cpu`; `heap` and `ui` are not implemented in this release — see `nexa profile --help`)",
            codes::E0847
        );
        return ExitCode::from(1);
    }

    if args
        .iter()
        .any(|a| matches!(a.as_str(), "-h" | "--help" | "help"))
    {
        eprintln!(
            "USAGE:\n  nexa profile --build [--timings <path.json> | --out <path.json>] [--json] [path] [BUILD OPTIONS]\n  nexa profile cpu [--out <file>] [--json] -- <command> [args...]\n  nexa profile heap|ui ...   (returns E0847 — not implemented in this release)\n\nDESCRIPTION:\n  Stage P1 honest profiler and build telemetry (ADR-0045, LSP_DEBUGGER_PROFILER.md §5).\n\nMODES:\n  --build, build   Measure real build-phase wall-clock timings (nexa.profile.build/v1).\n                   Timings are host-specific and strictly excluded from reproducibility\n                   hashes and cache keys.\n  cpu              Probe Linux `perf` and kernel `perf_event_paranoid` first; runs real\n                   `perf record -g` + `perf report --stdio` when available, or fails\n                   with E0847 (exit 1) with no fabricated output when absent/restricted.\n  heap             Deferred (not implemented; OQ-ALLOC-01 remains OPEN -> E0847, exit 1).\n  ui               Deferred (not implemented; OQ-UI-22/OQ-PRV-02 remain OPEN -> E0847, exit 1).\n\nOPTIONS:\n  --timings <path.json>  Write nexa.profile.build/v1 JSON report to <path.json>\n  --out, -o <path>       Write report JSON to <path> (build or cpu mode)\n  --json                 Emit canonical JSON report to stdout\n  -h, --help             Show this help message"
        );
        return ExitCode::SUCCESS;
    }

    let first = args[0].as_str();
    match first {
        "--build" | "build" => cmd_profile_build(&args[1..]),
        "cpu" | "--cpu" => cmd_profile_cpu(&args[1..]),
        "heap" | "--heap" => reject_deferred_profiler(
            "heap profiling is not implemented in this release (OQ-ALLOC-01 remains OPEN; use `nexa profile --build` for build timings or `nexa profile cpu` on permitted Linux hosts)",
        ),
        "ui" | "--ui" => reject_deferred_profiler(
            "reactive UI frame profiling (Stage P2) is not implemented in this release (OQ-UI-22 and OQ-PRV-02 remain OPEN; simulated preview modes never claim runtime timings)",
        ),
        "preview" | "--preview" | "interpreted" | "mocked" | "static-analysis" => {
            reject_deferred_profiler(&format!(
                "simulated preview profiler mode `{first}` is not supported — simulated preview modes never claim native or UI timings (ADR-0045)"
            ))
        }
        other => {
            // Check if `--build` appears later or it's an unknown profiler mode.
            if args.iter().any(|a| a == "--build") {
                let filtered: Vec<String> = args
                    .iter()
                    .filter(|a| a.as_str() != "--build")
                    .cloned()
                    .collect();
                return cmd_profile_build(&filtered);
            }
            reject_deferred_profiler(&format!(
                "unsupported profiler mode `{other}` (supported: `--build`, `cpu`; deferred: `heap`, `ui`; see `nexa profile --help`)"
            ))
        }
    }
}

fn reject_deferred_profiler(msg: &str) -> ExitCode {
    eprintln!("error[{}]: {msg}", codes::E0847);
    ExitCode::from(1)
}

fn cmd_profile_build(args: &[String]) -> ExitCode {
    let mut timings_out: Option<PathBuf> = None;
    let mut json_stdout = false;
    let mut build_args: Vec<String> = Vec::new();
    let mut i = 0usize;
    while i < args.len() {
        let arg = args[i].as_str();
        if arg == "--json" {
            json_stdout = true;
            i += 1;
        } else if arg == "--timings" {
            let Some(val) = args.get(i + 1) else {
                eprintln!("nexa: `--timings` requires a path");
                return ExitCode::from(2);
            };
            timings_out = Some(PathBuf::from(val));
            i += 2;
        } else if let Some(val) = arg.strip_prefix("--timings=") {
            if val.is_empty() {
                eprintln!("nexa: `--timings` requires a path");
                return ExitCode::from(2);
            }
            timings_out = Some(PathBuf::from(val));
            i += 1;
        } else if arg == "--out" {
            let Some(val) = args.get(i + 1) else {
                eprintln!("nexa: `--out` requires a path");
                return ExitCode::from(2);
            };
            timings_out = Some(PathBuf::from(val));
            i += 2;
        } else if let Some(val) = arg.strip_prefix("--out=") {
            if val.is_empty() {
                eprintln!("nexa: `--out` requires a path");
                return ExitCode::from(2);
            }
            timings_out = Some(PathBuf::from(val));
            i += 1;
        } else {
            build_args.push(args[i].clone());
            i += 1;
        }
    }

    let mut opts = match crate::parse_args(&build_args, true) {
        Ok(o) => o,
        Err(msg) => {
            eprintln!("nexa: {msg}");
            return ExitCode::from(2);
        }
    };
    if timings_out.is_none() {
        timings_out = opts.timings.clone();
    }

    let input = crate::project_input(opts.input.as_deref());
    let report = if crate::is_package_mode(&input) {
        match profile_package_build(&input, &opts) {
            Ok(r) => r,
            Err(code) => return code,
        }
    } else {
        let Some(file) = opts.input.clone() else {
            eprintln!("nexa: missing input path for `nexa profile --build`");
            return ExitCode::from(2);
        };
        let (r, temp_bin) = match profile_single_file_build(&file, &mut opts) {
            Ok(v) => v,
            Err(code) => return code,
        };
        if let Some(p) = temp_bin {
            let _ = fs::remove_file(&p);
        }
        r
    };

    let json = report.to_json();
    if let Some(path) = &timings_out {
        if let Some(parent) = path.parent().filter(|d| !d.as_os_str().is_empty())
            && let Err(e) = fs::create_dir_all(parent)
        {
            eprintln!("nexa: failed to create `{}`: {e}", parent.display());
            return ExitCode::from(2);
        }
        if let Err(e) = fs::write(path, &json) {
            eprintln!("nexa: failed to write timings `{}`: {e}", path.display());
            return ExitCode::from(2);
        }
    }
    if json_stdout {
        print!("{json}");
        let _ = std::io::stdout().flush();
    } else {
        print_build_profile_human(&report);
        let _ = std::io::stdout().flush();
    }
    ExitCode::SUCCESS
}

fn profile_package_build(input: &Path, opts: &GlobalOpts) -> Result<BuildProfileReport, ExitCode> {
    let t_manifest = Instant::now();
    let mut system_opts = crate::build_system_options(opts)?;
    system_opts.emit_debug_map = opts.debug_map.is_some();
    let project = Project::load(input, &opts.features, opts.all_features)
        .map_err(|e| crate::report_build_error(&e, opts.diag_format))?;
    sync_lockfile(&project, opts.locked)
        .map_err(|e| crate::report_build_error(&e, opts.diag_format))?;
    let manifest_ms = t_manifest.elapsed().as_secs_f64() * 1000.0;

    let select = crate::target_select(opts).map_err(|msg| {
        eprintln!("nexa: {msg}");
        ExitCode::from(2)
    })?;
    let system = System::new(project.clone(), system_opts);
    let outcomes = system
        .build(
            &select,
            &EmitRequest::Artifact(ArtifactKind::Executable),
            opts.output.as_deref(),
        )
        .map_err(|f| handle_profile_compile_failure(f, opts.diag_format))?;

    let mut timings = BuildPhaseTimingsMs {
        manifest_and_graph: manifest_ms,
        ..BuildPhaseTimingsMs::default()
    };
    let mut cache_hit = !outcomes.is_empty();
    let mut artifact_sha256: Option<String> = None;
    let mut artifact_path: Option<PathBuf> = None;

    for outcome in &outcomes {
        timings.add_assign(&outcome.timings);
        if !outcome.cache_hit {
            cache_hit = false;
        }
        if let Some(art) = &outcome.artifact {
            artifact_sha256 = Some(format!("sha256:{}", art.sha256));
            artifact_path = Some(art.path.clone());
        }
    }
    timings.total += manifest_ms;

    let profile_str = effective_profile_name(opts);
    let target_str = effective_target_spec(opts)?.triple.raw;
    let artifact_bytes = artifact_path
        .as_ref()
        .and_then(|p| fs::read(p).ok())
        .map(|b| nexa_codegen::sha256::hex(&b))
        .unwrap_or_default();
    let input_sha256 = hash_build_inputs(&[
        env!("CARGO_PKG_VERSION"),
        "c11",
        &target_str,
        &profile_str,
        project.root().digest.as_str(),
        artifact_bytes.as_str(),
    ]);

    Ok(BuildProfileReport {
        schema: BUILD_PROFILE_SCHEMA_V1.to_string(),
        compiler_version: env!("CARGO_PKG_VERSION").to_string(),
        host_os: env::consts::OS.to_string(),
        host_arch: env::consts::ARCH.to_string(),
        target: target_str,
        profile: profile_str,
        cache_hit,
        phases_ms: timings,
        peak_rss_bytes: read_peak_rss_bytes(),
        artifact_sha256,
        input_sha256,
    })
}

fn profile_single_file_build(
    input: &Path,
    opts: &mut GlobalOpts,
) -> Result<(BuildProfileReport, Option<PathBuf>), ExitCode> {
    let t_total = Instant::now();
    let seq = PROFILE_TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let temp_bin = if opts.output.is_none() {
        let stem = input
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("nexa_prof");
        let p = env::temp_dir().join(format!("nexa_prof_{stem}_{}_{seq}", std::process::id()));
        opts.output = Some(p.clone());
        Some(p)
    } else {
        None
    };

    let t_lex = Instant::now();
    let source = fs::read_to_string(input).map_err(|e| {
        eprintln!("nexa: cannot read {}: {e}", input.display());
        ExitCode::from(2)
    })?;
    let surface = opts.surface.unwrap_or(Surface::Mixed);
    let mut sources = SourceMap::new();
    let file = sources.add_file(input.to_path_buf(), source.clone());
    let parsed = nexa_parser::parse(file, &source, surface);
    let lex_parse_ms = t_lex.elapsed().as_secs_f64() * 1000.0;
    if parsed.diagnostics.has_errors() {
        emit_diagnostics(&parsed.diagnostics, &sources, opts.diag_format);
        return Err(ExitCode::from(1));
    }

    let t_sema = Instant::now();
    let unit = SourceUnit {
        file,
        module_path: Vec::new(),
        program: parsed.program,
    };
    let analysis = analyze_full(vec![unit], &mut sources, surface);
    let sema_ms = t_sema.elapsed().as_secs_f64() * 1000.0;
    if analysis.diagnostics.has_errors() {
        emit_diagnostics(&analysis.diagnostics, &sources, opts.diag_format);
        return Err(ExitCode::from(1));
    }

    let t_hir = Instant::now();
    let (hir, hir_diags) = nexa_hir::lower_to_hir(&analysis);
    if hir_diags.has_errors() {
        emit_diagnostics(&hir_diags, &sources, opts.diag_format);
        return Err(ExitCode::from(1));
    }
    let hir_ver = nexa_hir::verify_hir(&hir);
    if hir_ver.has_errors() {
        emit_diagnostics(&hir_ver, &sources, opts.diag_format);
        return Err(ExitCode::from(1));
    }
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
        emit_diagnostics(&diags, &sources, opts.diag_format);
        return Err(ExitCode::from(1));
    }
    let hir_ms = t_hir.elapsed().as_secs_f64() * 1000.0;

    let profile = if opts.release {
        BuildProfile::Release
    } else if let Some(name) = &opts.profile_name {
        match name.as_str() {
            "dev" | "debug" => BuildProfile::Debug,
            "release" => BuildProfile::Release,
            other => {
                eprintln!("nexa: unknown profile `{other}` (expected dev|release)");
                return Err(ExitCode::from(2));
            }
        }
    } else {
        BuildProfile::Debug
    };
    let opt_level = opts.opt_level.unwrap_or(match profile {
        BuildProfile::Debug => nexa_mir::OptLevel::O0,
        BuildProfile::Release => nexa_mir::OptLevel::O2,
    });

    let t_mir = Instant::now();
    let (verified, opt_stats): (_, OptStats) = match compile_hir_to_verified_mir(&hir, opt_level) {
        Ok(pair) => pair,
        Err(diags) => {
            emit_diagnostics(&diags, &sources, opts.diag_format);
            return Err(ExitCode::from(1));
        }
    };
    let mir_ms = t_mir.elapsed().as_secs_f64() * 1000.0;

    let target = effective_target_spec(opts)?;
    let artifact_kind = if verified.program().entry.is_some() {
        ArtifactKind::Executable
    } else {
        ArtifactKind::Object
    };
    let out_path = opts
        .output
        .clone()
        .unwrap_or_else(|| input.with_extension("bin"));
    if let Some(parent) = out_path.parent().filter(|d| !d.as_os_str().is_empty()) {
        let _ = fs::create_dir_all(parent);
    }

    let mut cg_opts = nexa_codegen::CodegenOptions::for_host(out_path.clone(), profile);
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
    cg_opts.reproducible = !opts.no_repro;
    cg_opts.source_date_epoch = opts.source_date_epoch;

    let backend = nexa_codegen_c::C11Backend;
    let res = match nexa_codegen::CodegenBackend::emit_and_link(
        &backend, &verified, &sources, &cg_opts,
    ) {
        Ok(out) => out,
        Err(diags) => {
            emit_diagnostics(&diags, &sources, opts.diag_format);
            return Err(ExitCode::from(1));
        }
    };

    let timings = BuildPhaseTimingsMs {
        manifest_and_graph: 0.0,
        lex_parse: lex_parse_ms,
        sema: sema_ms,
        hir_and_verify: hir_ms,
        mir_and_verify: mir_ms,
        codegen_c: res.codegen_c_ms,
        cc_and_link: res.cc_link_ms,
        cache_lookup: 0.0,
        total: t_total.elapsed().as_secs_f64() * 1000.0,
    };
    let profile_str = match profile {
        BuildProfile::Debug => "debug".to_string(),
        BuildProfile::Release => "release".to_string(),
    };
    let input_sha256 = hash_build_inputs(&[
        env!("CARGO_PKG_VERSION"),
        "c11",
        &target.triple.raw,
        &profile_str,
        &nexa_codegen::sha256::hex(source.as_bytes()),
        &res.sha256,
    ]);
    let report = BuildProfileReport {
        schema: BUILD_PROFILE_SCHEMA_V1.to_string(),
        compiler_version: env!("CARGO_PKG_VERSION").to_string(),
        host_os: env::consts::OS.to_string(),
        host_arch: env::consts::ARCH.to_string(),
        target: target.triple.raw,
        profile: profile_str,
        cache_hit: false,
        phases_ms: timings,
        peak_rss_bytes: read_peak_rss_bytes(),
        artifact_sha256: Some(format!("sha256:{}", res.sha256)),
        input_sha256,
    };
    Ok((report, temp_bin))
}

fn cmd_profile_cpu(args: &[String]) -> ExitCode {
    let mut out_path: Option<PathBuf> = None;
    let mut json_stdout = false;
    let mut target_cmd: Vec<String> = Vec::new();
    let mut i = 0usize;
    while i < args.len() {
        let arg = args[i].as_str();
        if arg == "--" {
            target_cmd.extend(args[i + 1..].iter().cloned());
            break;
        } else if arg == "--json" {
            json_stdout = true;
            i += 1;
        } else if arg == "--out" || arg == "-o" {
            let Some(val) = args.get(i + 1) else {
                eprintln!("nexa: `{arg}` requires a file path");
                return ExitCode::from(2);
            };
            out_path = Some(PathBuf::from(val));
            i += 2;
        } else if let Some(val) = arg.strip_prefix("--out=") {
            if val.is_empty() {
                eprintln!("nexa: `--out` requires a file path");
                return ExitCode::from(2);
            }
            out_path = Some(PathBuf::from(val));
            i += 1;
        } else {
            eprintln!("nexa: unexpected argument `{arg}` before `--` in `nexa profile cpu`");
            return ExitCode::from(2);
        }
    }

    if target_cmd.is_empty() {
        eprintln!(
            "error[{}]: `nexa profile cpu` requires a target command after `--` (usage: `nexa profile cpu [--out <file>] [--json] -- <command> [args...]`)",
            codes::E0847
        );
        return ExitCode::from(1);
    }

    match run_cpu_profile(&target_cmd, out_path.as_deref()) {
        CpuProfileOutcome::Available(report) => {
            let json = report.to_json();
            if let Some(path) = &out_path {
                if let Some(parent) = path.parent().filter(|d| !d.as_os_str().is_empty())
                    && let Err(e) = fs::create_dir_all(parent)
                {
                    eprintln!("nexa: failed to create `{}`: {e}", parent.display());
                    return ExitCode::from(2);
                }
                if let Err(e) = fs::write(path, &json) {
                    eprintln!(
                        "nexa: failed to write CPU profile `{}`: {e}",
                        path.display()
                    );
                    return ExitCode::from(2);
                }
            }
            if json_stdout {
                print!("{json}");
            } else {
                println!(
                    "Nexa CPU Profile ({}) — {} ({})",
                    report.schema,
                    report.command.join(" "),
                    report.perf_version
                );
                if let Some(cpu) = &report.host_cpu_model {
                    println!("  host_cpu: {cpu}");
                }
                if let Some(k) = &report.kernel_version {
                    println!("  kernel: {k}");
                }
                if let Some(sha) = &report.binary_sha256 {
                    println!("  binary_sha256: {sha}");
                }
                println!("  note: {}", report.symbol_fidelity_note);
                println!("\n{}", report.raw_report);
            }
            let _ = std::io::stdout().flush();
            ExitCode::SUCCESS
        }
        CpuProfileOutcome::Unavailable { code, message, .. }
        | CpuProfileOutcome::ExecutionFailed { code, message, .. } => {
            // Strictly do NOT create or write `out_path` — never fabricate CPU profiles.
            eprintln!("error[{code}]: {message}");
            ExitCode::from(1)
        }
    }
}

/// Helper called from `file_mode::cmd_build` to emit `<meta_path>.debug-map.json` in Debug builds.
pub fn write_sibling_debug_map(meta_path: &Path, debug_map_json: &str) -> std::io::Result<()> {
    let mut os = meta_path.as_os_str().to_os_string();
    os.push(".debug-map.json");
    let sibling = PathBuf::from(os);
    if let Some(parent) = sibling.parent().filter(|d| !d.as_os_str().is_empty()) {
        fs::create_dir_all(parent)?;
    }
    fs::write(sibling, debug_map_json)
}

/// Helper called from `main.rs::finish_artifacts` to write `--debug-map` or sibling debug map.
pub fn write_debug_map_file(path: &Path, json: &str) -> std::io::Result<()> {
    if let Some(parent) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        fs::create_dir_all(parent)?;
    }
    fs::write(path, json)
}

/// Helper called from `main.rs::finish_artifacts` to write `--timings`.
pub fn write_timings_file(path: &Path, report: &BuildProfileReport) -> std::io::Result<()> {
    write_debug_map_file(path, &report.to_json())
}

/// Computes a `BuildProfileReport` from package-mode `TargetOutcome`s (for `nexa build --timings`).
pub fn build_profile_report_from_outcomes(
    opts: &GlobalOpts,
    outcomes: &[nexa_build::system::TargetOutcome],
    manifest_ms: f64,
) -> BuildProfileReport {
    let mut timings = BuildPhaseTimingsMs {
        manifest_and_graph: manifest_ms,
        ..BuildPhaseTimingsMs::default()
    };
    let mut cache_hit = !outcomes.is_empty();
    let mut artifact_sha256: Option<String> = None;
    for outcome in outcomes {
        timings.add_assign(&outcome.timings);
        if !outcome.cache_hit {
            cache_hit = false;
        }
        if let Some(art) = &outcome.artifact {
            artifact_sha256 = Some(format!("sha256:{}", art.sha256));
        }
    }
    timings.total += manifest_ms;
    let profile_str = effective_profile_name(opts);
    let target_str = opts
        .target
        .clone()
        .unwrap_or_else(|| TargetSpec::host().triple.raw);
    let artifact_hex = artifact_sha256
        .as_deref()
        .map(|s| s.trim_start_matches("sha256:").to_string())
        .unwrap_or_default();
    let input_sha256 = hash_build_inputs(&[
        env!("CARGO_PKG_VERSION"),
        "c11",
        &target_str,
        &profile_str,
        &artifact_hex,
    ]);
    BuildProfileReport {
        schema: BUILD_PROFILE_SCHEMA_V1.to_string(),
        compiler_version: env!("CARGO_PKG_VERSION").to_string(),
        host_os: env::consts::OS.to_string(),
        host_arch: env::consts::ARCH.to_string(),
        target: target_str,
        profile: profile_str,
        cache_hit,
        phases_ms: timings,
        peak_rss_bytes: read_peak_rss_bytes(),
        artifact_sha256,
        input_sha256,
    }
}

/// Builds a `BuildProfileReport` directly from a single-file `cmd_build` run.
#[allow(clippy::too_many_arguments)]
pub fn build_profile_report_from_single_file(
    opts: &GlobalOpts,
    target: &TargetSpec,
    profile: BuildProfile,
    source_bytes: &[u8],
    artifact_sha256: Option<&str>,
    timings: BuildPhaseTimingsMs,
) -> BuildProfileReport {
    let profile_str = match profile {
        BuildProfile::Debug => "debug".to_string(),
        BuildProfile::Release => "release".to_string(),
    };
    let input_sha256 = hash_build_inputs(&[
        env!("CARGO_PKG_VERSION"),
        "c11",
        &target.triple.raw,
        &profile_str,
        &nexa_codegen::sha256::hex(source_bytes),
        artifact_sha256.unwrap_or(""),
    ]);
    let _ = opts;
    BuildProfileReport {
        schema: BUILD_PROFILE_SCHEMA_V1.to_string(),
        compiler_version: env!("CARGO_PKG_VERSION").to_string(),
        host_os: env::consts::OS.to_string(),
        host_arch: env::consts::ARCH.to_string(),
        target: target.triple.raw.clone(),
        profile: profile_str,
        cache_hit: false,
        phases_ms: timings,
        peak_rss_bytes: read_peak_rss_bytes(),
        artifact_sha256: artifact_sha256.map(|s| format!("sha256:{s}")),
        input_sha256,
    }
}

fn effective_profile_name(opts: &GlobalOpts) -> String {
    if opts.release {
        "release".to_string()
    } else if let Some(name) = &opts.profile_name {
        match name.as_str() {
            "dev" | "debug" => "debug".to_string(),
            "release" => "release".to_string(),
            other => other.to_string(),
        }
    } else {
        "debug".to_string()
    }
}

fn effective_target_spec(opts: &GlobalOpts) -> Result<TargetSpec, ExitCode> {
    match &opts.target {
        Some(t) => match TargetTriple::parse(t) {
            Ok(tr) => Ok(TargetSpec::from_triple(&tr)),
            Err(e) => {
                eprintln!("nexa: {e}");
                Err(ExitCode::from(2))
            }
        },
        None => Ok(TargetSpec::host()),
    }
}

fn handle_profile_compile_failure(f: CompileFailure, fmt: DiagFormat) -> ExitCode {
    match f {
        CompileFailure::Build(errs) => {
            crate::emit_build_errors(&errs, fmt);
            ExitCode::from(1)
        }
        CompileFailure::Diagnostics {
            diagnostics,
            sources,
        } => {
            emit_diagnostics(&diagnostics, &sources, fmt);
            ExitCode::from(1)
        }
    }
}

fn print_build_profile_human(report: &BuildProfileReport) {
    println!(
        "Build Profile ({}) — {} {} ({})",
        report.schema, report.target, report.profile, report.host_os
    );
    println!("  host_specific_timing: true (excluded from reproducibility & cache keys)");
    println!("  cache_hit: {}", report.cache_hit);
    let p = &report.phases_ms;
    println!("  manifest_and_graph: {:>8.3} ms", p.manifest_and_graph);
    println!("  lex_parse:          {:>8.3} ms", p.lex_parse);
    println!("  sema:               {:>8.3} ms", p.sema);
    println!("  hir_and_verify:     {:>8.3} ms", p.hir_and_verify);
    println!("  mir_and_verify:     {:>8.3} ms", p.mir_and_verify);
    println!("  codegen_c:          {:>8.3} ms", p.codegen_c);
    println!("  cc_and_link:        {:>8.3} ms", p.cc_and_link);
    println!("  cache_lookup:       {:>8.3} ms", p.cache_lookup);
    println!("  total:              {:>8.3} ms", p.total);
    match report.peak_rss_bytes {
        Some(b) => println!("  peak_rss_bytes:     {b}"),
        None => println!("  peak_rss_bytes:     unavailable"),
    }
    if let Some(sha) = &report.artifact_sha256 {
        println!("  artifact_sha256:    {sha}");
    }
    println!("  input_sha256:       {}", report.input_sha256);
}
