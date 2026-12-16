//! Nexa compiler driver (`nexa`).
//!
//! Subcommands:
//! - `tokens`  — dump token stream
//! - `parse`   — dump AST
//! - `fmt`     — format source
//! - `check`   — lex, parse, and run semantic analysis (with optional `--diagnostic-format json`)
//! - `build`   — compile to native artifact (`bin`, `obj`, `staticlib`, `dylib`) or dump IR (`hir`, `mir`, `c`)
//! - `run`     — compile to a temporary native executable and execute it
//! - `targets` — list known compilation targets and their verification tier

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::sync::atomic::{AtomicU64, Ordering};

use nexa_ast::Surface;
use nexa_codegen::{
    ArtifactKind, BuildProfile, CodegenBackend, CodegenOptions, OverflowMode, Sanitizer,
    TargetSpec, TargetTriple, known_targets,
};
use nexa_codegen_c::C11Backend;
use nexa_diag::Diagnostics;
use nexa_format::format_program;
use nexa_hir::{dump_crate, lower_to_hir, verify_hir};
use nexa_lexer::lex;
use nexa_mir::{OptLevel, OptStats, compile_hir_to_verified_mir, dump_mir};
use nexa_parser::parse;
use nexa_sema::analyze_full;
use nexa_sema::model::SourceUnit;
use nexa_source::SourceMap;

static RUN_SEQ: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy, PartialEq, Eq)]
enum DiagFormat {
    Text,
    Json,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum EmitKind {
    Artifact(ArtifactKind),
    Hir,
    Mir,
    C,
}

struct CliOpts {
    surface: Option<Surface>,
    diag_format: DiagFormat,
    input: Option<PathBuf>,
    output: Option<PathBuf>,
    emit: EmitKind,
    emit_meta: Option<PathBuf>,
    release: bool,
    opt_level: Option<OptLevel>,
    overflow: OverflowMode,
    sanitizers: Vec<Sanitizer>,
    strip: bool,
    no_line_directives: bool,
    keep_temps: bool,
    target: Option<String>,
    cc: Option<PathBuf>,
    link_args: Vec<String>,
    run_args: Vec<String>,
}

impl Default for CliOpts {
    fn default() -> Self {
        Self {
            surface: None,
            diag_format: DiagFormat::Text,
            input: None,
            output: None,
            emit: EmitKind::Artifact(ArtifactKind::Executable),
            emit_meta: None,
            release: false,
            opt_level: None,
            overflow: OverflowMode::Checked,
            sanitizers: Vec::new(),
            strip: false,
            no_line_directives: false,
            keep_temps: false,
            target: None,
            cc: None,
            link_args: Vec::new(),
            run_args: Vec::new(),
        }
    }
}

fn main() -> ExitCode {
    let raw: Vec<String> = env::args().skip(1).collect();
    let Some(cmd) = raw.first().map(String::as_str) else {
        print_help();
        return ExitCode::SUCCESS;
    };
    match cmd {
        "-h" | "--help" | "help" => {
            print_help();
            ExitCode::SUCCESS
        }
        "-V" | "--version" | "version" => {
            println!("nexa {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        "targets" => {
            println!("{:<28} {:<14} ABI", "TARGET", "TIER");
            for spec in known_targets() {
                println!(
                    "{:<28} {:<14} {}",
                    spec.triple.raw,
                    spec.support_tier.as_str(),
                    spec.c_abi
                );
            }
            ExitCode::SUCCESS
        }
        "tokens" | "parse" | "fmt" | "check" | "build" | "run" => {
            let opts = match parse_args(&raw[1..]) {
                Ok(o) => o,
                Err(msg) => {
                    eprintln!("nexa: {msg}");
                    return ExitCode::from(2);
                }
            };
            let Some(input) = opts.input.clone() else {
                eprintln!("nexa: missing input file for `{cmd}`");
                print_help();
                return ExitCode::from(2);
            };
            match cmd {
                "tokens" => cmd_tokens(&input, &opts),
                "parse" => cmd_parse(&input, &opts),
                "fmt" => cmd_fmt(&input, &opts),
                "check" => cmd_check(&input, &opts),
                "build" => cmd_build(&input, &opts),
                "run" => cmd_run(&input, &opts),
                _ => unreachable!(),
            }
        }
        other => {
            eprintln!("nexa: unknown command `{other}`");
            print_help();
            ExitCode::from(2)
        }
    }
}

fn parse_args(args: &[String]) -> Result<CliOpts, String> {
    let mut opts = CliOpts::default();
    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        if a == "--" {
            opts.run_args.extend(args[i + 1..].iter().cloned());
            break;
        }
        match a {
            "--surface" => {
                i += 1;
                let v = args.get(i).ok_or("`--surface` requires a value")?;
                opts.surface = Some(match v.as_str() {
                    "compact" => Surface::Compact,
                    "pro" => Surface::Pro,
                    "mixed" => Surface::Mixed,
                    other => {
                        return Err(format!(
                            "invalid surface `{other}` (expected compact|pro|mixed)"
                        ));
                    }
                });
            }
            "--diagnostic-format" => {
                i += 1;
                let v = args
                    .get(i)
                    .ok_or("`--diagnostic-format` requires a value")?;
                opts.diag_format = match v.as_str() {
                    "text" => DiagFormat::Text,
                    "json" => DiagFormat::Json,
                    other => {
                        return Err(format!(
                            "invalid diagnostic format `{other}` (expected text|json)"
                        ));
                    }
                };
            }
            "-o" | "--output" => {
                i += 1;
                let v = args.get(i).ok_or("`-o` requires a path")?;
                opts.output = Some(PathBuf::from(v));
            }
            "--emit" => {
                i += 1;
                let v = args.get(i).ok_or("`--emit` requires a value")?;
                opts.emit = match v.as_str() {
                    "bin" | "exe" => EmitKind::Artifact(ArtifactKind::Executable),
                    "obj" | "o" => EmitKind::Artifact(ArtifactKind::Object),
                    "staticlib" | "a" => EmitKind::Artifact(ArtifactKind::StaticLib),
                    "dylib" | "cdylib" | "so" => EmitKind::Artifact(ArtifactKind::SharedLib),
                    "hir" => EmitKind::Hir,
                    "mir" => EmitKind::Mir,
                    "c" | "c11" => EmitKind::C,
                    other => {
                        return Err(format!(
                            "invalid `--emit` value `{other}` (expected bin|obj|staticlib|dylib|hir|mir|c)"
                        ));
                    }
                };
            }
            "--emit-meta" => {
                i += 1;
                let v = args.get(i).ok_or("`--emit-meta` requires a path")?;
                opts.emit_meta = Some(PathBuf::from(v));
            }
            "--release" => opts.release = true,
            "--opt-level" => {
                i += 1;
                let v = args.get(i).ok_or("`--opt-level` requires 0, 1, or 2")?;
                opts.opt_level = Some(match v.as_str() {
                    "0" | "O0" => OptLevel::O0,
                    "1" | "O1" => OptLevel::O1,
                    "2" | "O2" => OptLevel::O2,
                    other => {
                        return Err(format!("invalid `--opt-level` `{other}` (expected 0|1|2)"));
                    }
                });
            }
            "--overflow" => {
                i += 1;
                let v = args
                    .get(i)
                    .ok_or("`--overflow` requires `checked` or `wrap`")?;
                opts.overflow = match v.as_str() {
                    "checked" => OverflowMode::Checked,
                    "wrap" => OverflowMode::Wrap,
                    other => {
                        return Err(format!(
                            "invalid `--overflow` `{other}` (expected checked|wrap)"
                        ));
                    }
                };
            }
            "--sanitize" => {
                i += 1;
                let v = args
                    .get(i)
                    .ok_or("`--sanitize` requires a comma-separated list")?;
                for part in v.split(',') {
                    match part.trim() {
                        "address" | "asan" => {
                            if !opts.sanitizers.contains(&Sanitizer::Address) {
                                opts.sanitizers.push(Sanitizer::Address);
                            }
                        }
                        "undefined" | "ubsan" => {
                            if !opts.sanitizers.contains(&Sanitizer::Undefined) {
                                opts.sanitizers.push(Sanitizer::Undefined);
                            }
                        }
                        "" => {}
                        other => {
                            return Err(format!(
                                "invalid sanitizer `{other}` (expected address, undefined)"
                            ));
                        }
                    }
                }
            }
            "--strip" => opts.strip = true,
            "--no-line-directives" => opts.no_line_directives = true,
            "--keep-temps" => opts.keep_temps = true,
            "--target" => {
                i += 1;
                let v = args.get(i).ok_or("`--target` requires a triple")?;
                opts.target = Some(v.clone());
            }
            "--cc" => {
                i += 1;
                let v = args.get(i).ok_or("`--cc` requires a compiler path")?;
                opts.cc = Some(PathBuf::from(v));
            }
            "--link-arg" => {
                i += 1;
                let v = args.get(i).ok_or("`--link-arg` requires an argument")?;
                opts.link_args.push(v.clone());
            }
            flag if flag.starts_with("--") => {
                if let Some((k, v)) = flag.split_once('=') {
                    let pair = vec![k.to_string(), v.to_string()];
                    merge_flag(&mut opts, &pair)?;
                } else {
                    return Err(format!("unknown flag `{flag}`"));
                }
            }
            pos => {
                if opts.input.is_none() {
                    opts.input = Some(PathBuf::from(pos));
                } else {
                    return Err(format!("unexpected positional argument `{pos}`"));
                }
            }
        }
        i += 1;
    }
    Ok(opts)
}

fn merge_flag(opts: &mut CliOpts, pair: &[String]) -> Result<(), String> {
    let sub = parse_args(pair)?;
    if let Some(s) = sub.surface {
        opts.surface = Some(s);
    }
    if pair[0] == "--diagnostic-format" {
        opts.diag_format = sub.diag_format;
    }
    if let Some(o) = sub.output {
        opts.output = Some(o);
    }
    if pair[0] == "--emit" {
        opts.emit = sub.emit;
    }
    if let Some(m) = sub.emit_meta {
        opts.emit_meta = Some(m);
    }
    if let Some(l) = sub.opt_level {
        opts.opt_level = Some(l);
    }
    if pair[0] == "--overflow" {
        opts.overflow = sub.overflow;
    }
    for s in sub.sanitizers {
        if !opts.sanitizers.contains(&s) {
            opts.sanitizers.push(s);
        }
    }
    if let Some(t) = sub.target {
        opts.target = Some(t);
    }
    if let Some(c) = sub.cc {
        opts.cc = Some(c);
    }
    opts.link_args.extend(sub.link_args);
    Ok(())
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

fn cmd_tokens(input: &Path, opts: &CliOpts) -> ExitCode {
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

fn cmd_parse(input: &Path, opts: &CliOpts) -> ExitCode {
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

fn cmd_fmt(input: &Path, opts: &CliOpts) -> ExitCode {
    let surface = opts.surface.unwrap_or(Surface::Compact);
    let Ok((sources, file, source)) = read_source(input) else {
        return ExitCode::from(2);
    };
    let result = parse(file, &source, surface);
    emit_diagnostics(&result.diagnostics, &sources, opts.diag_format);
    match format_program(&result.program, surface) {
        Ok(output) => {
            print!("{output}");
            ExitCode::SUCCESS
        }
        Err(_) => ExitCode::from(1),
    }
}

fn cmd_check(input: &Path, opts: &CliOpts) -> ExitCode {
    let surface = opts.surface.unwrap_or(Surface::Compact);
    let Ok((mut sources, file, source)) = read_source(input) else {
        return ExitCode::from(2);
    };
    let parsed = parse(file, &source, surface);
    if parsed.diagnostics.has_errors() {
        emit_diagnostics(&parsed.diagnostics, &sources, opts.diag_format);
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
        return ExitCode::from(1);
    }
    println!(
        "check passed: {} function(s) analyzed",
        model.functions.len()
    );
    ExitCode::SUCCESS
}

fn cmd_build(input: &Path, opts: &CliOpts) -> ExitCode {
    let surface = opts.surface.unwrap_or(Surface::Mixed);
    let Ok((mut sources, file, source)) = read_source(input) else {
        return ExitCode::from(2);
    };
    let parsed = parse(file, &source, surface);
    if parsed.diagnostics.has_errors() {
        emit_diagnostics(&parsed.diagnostics, &sources, opts.diag_format);
        return ExitCode::from(1);
    }
    let unit = SourceUnit {
        file,
        module_path: Vec::new(),
        program: parsed.program,
    };
    let analysis = analyze_full(vec![unit], &mut sources, surface);
    if analysis.diagnostics.has_errors() {
        emit_diagnostics(&analysis.diagnostics, &sources, opts.diag_format);
        return ExitCode::from(1);
    }

    let (hir, hir_diags) = lower_to_hir(&analysis);
    if hir_diags.has_errors() {
        emit_diagnostics(&hir_diags, &sources, opts.diag_format);
        return ExitCode::from(1);
    }
    let hir_ver = verify_hir(&hir);
    if hir_ver.has_errors() {
        emit_diagnostics(&hir_ver, &sources, opts.diag_format);
        return ExitCode::from(1);
    }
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

    let (verified, opt_stats): (_, OptStats) = match compile_hir_to_verified_mir(&hir, opt_level) {
        Ok(pair) => pair,
        Err(diags) => {
            emit_diagnostics(&diags, &sources, opts.diag_format);
            return ExitCode::from(1);
        }
    };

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
    cg_opts.target = target;
    cg_opts.artifact_kind = artifact_kind;
    cg_opts.opt_level = opt_level;
    cg_opts.overflow = opts.overflow;
    cg_opts.line_directives = !opts.no_line_directives;
    cg_opts.strip = opts.strip;
    cg_opts.sanitizers = opts.sanitizers.clone();
    cg_opts.cc = opts.cc.clone();
    cg_opts.link_args = opts.link_args.clone();
    cg_opts.keep_temps = opts.keep_temps;
    cg_opts.opt_stats = opt_stats;

    if opts.emit == EmitKind::C {
        match nexa_codegen_c::emit_c11(&verified, &sources, &cg_opts) {
            Ok((c_src, _)) => return write_text_output(opts.output.as_deref(), &c_src),
            Err(diags) => {
                emit_diagnostics(&diags, &sources, opts.diag_format);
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
            if let Some(meta_path) = &opts.emit_meta
                && let Err(e) = fs::write(meta_path, res.metadata.to_json())
            {
                eprintln!(
                    "nexa: failed to write metadata `{}`: {e}",
                    meta_path.display()
                );
                return ExitCode::from(2);
            }
            ExitCode::SUCCESS
        }
        Err(diags) => {
            emit_diagnostics(&diags, &sources, opts.diag_format);
            ExitCode::from(1)
        }
    }
}

fn cmd_run(input: &Path, opts: &CliOpts) -> ExitCode {
    let seq = RUN_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp_bin = opts.output.clone().unwrap_or_else(|| {
        let stem = input
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("nexa_bin");
        env::temp_dir().join(format!("nexa_run_{stem}_{}_{}", std::process::id(), seq))
    });
    let build_opts = CliOpts {
        surface: opts.surface,
        diag_format: opts.diag_format,
        input: opts.input.clone(),
        output: Some(tmp_bin.clone()),
        emit: EmitKind::Artifact(ArtifactKind::Executable),
        emit_meta: opts.emit_meta.clone(),
        release: opts.release,
        opt_level: opts.opt_level,
        overflow: opts.overflow,
        sanitizers: opts.sanitizers.clone(),
        strip: opts.strip,
        no_line_directives: opts.no_line_directives,
        keep_temps: opts.keep_temps,
        target: opts.target.clone(),
        cc: opts.cc.clone(),
        link_args: opts.link_args.clone(),
        run_args: Vec::new(),
    };
    let status = cmd_build(input, &build_opts);
    if status != ExitCode::SUCCESS {
        return status;
    }
    let exec = Command::new(&tmp_bin).args(&opts.run_args).status();
    if opts.output.is_none() && !opts.keep_temps {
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

fn emit_diagnostics(diagnostics: &Diagnostics, sources: &SourceMap, format: DiagFormat) {
    match format {
        DiagFormat::Text => {
            for d in diagnostics.as_slice() {
                eprintln!("{}", d.render(sources));
            }
        }
        DiagFormat::Json => {
            eprint!("[");
            for (i, d) in diagnostics.as_slice().iter().enumerate() {
                if i > 0 {
                    eprint!(",");
                }
                eprint!("{}", d.to_json(sources));
            }
            eprintln!("]");
        }
    }
}

fn print_help() {
    eprintln!(
        "nexa {}\n\nUSAGE:\n  nexa tokens <file.nx>\n  nexa parse [--surface compact|pro|mixed] <file.nx>\n  nexa check [--surface compact|pro|mixed] [--diagnostic-format text|json] <file.nx>\n  nexa fmt [--surface compact|pro|mixed] <file.nx>\n  nexa build [OPTIONS] <file.nx>\n  nexa run [OPTIONS] <file.nx> [-- <args...>]\n  nexa targets\n\nBUILD OPTIONS:\n  -o, --output <path>              Output artifact path\n  --emit <kind>                    bin (default) | obj | staticlib | dylib | hir | mir | c\n  --emit-meta <path>               Write deterministic artifact metadata JSON\n  --release                        Optimize (-O2) and omit debug info (overflow remains checked)\n  --opt-level <0|1|2>              Override optimization level\n  --overflow <checked|wrap>        Integer overflow mode (default: checked in all profiles)\n  --sanitize <address,undefined>   Enable ASan/UBSan runtime checks\n  --strip                          Strip symbols from executables and shared libraries\n  --no-line-directives             Omit `#line` directives in emitted C11\n  --target <triple>                Target triple (see `nexa targets`)\n  --cc <path>                      Explicit C11 compiler (overrides NEXA_CC / CC / PATH)\n  --link-arg <arg>                 Forward an extra argument to the linker\n  --surface <compact|pro|mixed>    Input surface syntax (default: mixed for build/run)\n  --diagnostic-format <text|json>  Diagnostic output format",
        env!("CARGO_PKG_VERSION")
    );
}
