//! Legacy single-file mode for `tokens`, `parse`, `check`, `build`, `run`
//! and `fmt` when an explicit `.nx` source file (not a package) is given.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::sync::atomic::{AtomicU64, Ordering};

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

pub fn cmd_build(input: &Path, gopts: &GlobalOpts) -> ExitCode {
    let opts = FileOpts::from(gopts);
    let surface = opts.surface.unwrap_or(Surface::Mixed);
    let Ok((mut sources, file, source)) = read_source(input) else {
        return ExitCode::from(2);
    };
    let parsed = parse(file, &source, surface);
    if parsed.diagnostics.has_errors() {
        emit_diagnostics(&parsed.diagnostics, &sources, gopts.diag_format);
        return ExitCode::from(1);
    }
    let unit = SourceUnit {
        file,
        module_path: Vec::new(),
        program: parsed.program,
    };
    let analysis = analyze_full(vec![unit], &mut sources, surface);
    if analysis.diagnostics.has_errors() {
        emit_diagnostics(&analysis.diagnostics, &sources, gopts.diag_format);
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
            emit_diagnostics(&diags, &sources, gopts.diag_format);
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
