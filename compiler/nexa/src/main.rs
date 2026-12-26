//! Nexa compiler driver (`nexa`).
//!
//! Subcommands:
//! - `tokens`  — dump token stream
//! - `parse`   — dump AST
//! - `fmt`     — format source (`--check`, `--stdout`)
//! - `check`   — lex, parse, and run semantic analysis (file or package mode)
//! - `build`   — compile to native artifact (`bin`, `obj`, `staticlib`, `dylib`) or dump IR (`hir`, `mir`, `c`)
//! - `run`     — compile and execute (file or package mode)
//! - `test`    — compile and run `#[test]` functions (package mode)
//! - `new`     — scaffold a project
//! - `clean`   — remove build artifacts
//! - `doctor`  — check toolchain health
//! - `targets` — list known compilation targets and their verification tier

mod debug_profile_cli;
mod file_mode;
mod interop_cli;
mod pkg_cli;
mod plugin_cli;
mod repair_cli;

use std::env;
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};

use nexa_ast::Surface;
use nexa_build::codes;
use nexa_build::manifest::BuildError;
use nexa_build::pipeline::{CompileFailure, EmitRequest};
use nexa_build::sdk::doctor;
use nexa_build::system::{
    CacheStatus, Project, System, SystemOptions, TargetOutcome, cache_key, sync_lockfile,
};
use nexa_build::templates::{Template, TemplateSurface, render, write_files};
use nexa_build::units::{TargetKind, TargetSelect};
use nexa_codegen::{
    ArtifactKind, BuildProfile, Sanitizer, TargetSpec, TargetTriple, known_targets,
};
use nexa_diag::Diagnostics;
use nexa_mir::OptLevel;
use nexa_source::SourceMap;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DiagFormat {
    Text,
    Json,
}

#[derive(Debug)]
pub struct GlobalOpts {
    pub surface: Option<Surface>,
    pub diag_format: DiagFormat,
    pub input: Option<PathBuf>,
    pub output: Option<PathBuf>,
    pub emit: Option<EmitRequest>,
    pub emit_meta: Option<PathBuf>,
    pub debug_map: Option<PathBuf>,
    pub timings: Option<PathBuf>,
    pub release: bool,
    pub profile_name: Option<String>,
    pub opt_level: Option<OptLevel>,
    pub overflow: nexa_codegen::OverflowMode,
    pub sanitizers: Vec<Sanitizer>,
    pub strip: bool,
    pub no_line_directives: bool,
    pub keep_temps: bool,
    pub no_repro: bool,
    pub source_date_epoch: Option<u64>,
    pub target: Option<String>,
    pub cc: Option<PathBuf>,
    pub link_args: Vec<String>,
    pub features: Vec<String>,
    pub all_features: bool,
    pub locked: bool,
    pub no_cache: bool,
    pub check_fmt: bool,
    pub fmt_stdout: bool,
    pub template: Option<String>,
    pub args_after_sep: Vec<String>,
    pub lib: bool,
    pub bin: Option<String>,
    pub filter: Option<String>,
    pub all_clean: bool,
    pub preview_component: Option<String>,
    pub preview_fixture: Option<PathBuf>,
    pub preview_mocks: Option<PathBuf>,
    pub preview_props: Option<PathBuf>,
    pub preview_events: Vec<String>,
    pub preview_ticks: u64,
    pub preview_viewport: (u32, u32),
    pub preview_device: Option<String>,
    pub preview_theme: String,
    pub preview_bounds: bool,
    pub screenshot_size: Option<String>,
    pub screenshot_format: String,
    pub preview_web: bool,
    pub preview_web_serve: bool,
    pub preview_port: Option<u16>,
    pub studio_serve: bool,
    pub studio_manifest: Option<PathBuf>,
    pub repair_mode: repair_cli::RepairMode,
    pub keep_going: bool,
    pub allow_partial: bool,
}

impl Default for GlobalOpts {
    fn default() -> Self {
        Self {
            surface: None,
            diag_format: DiagFormat::Text,
            input: None,
            output: None,
            emit: None,
            emit_meta: None,
            debug_map: None,
            timings: None,
            release: false,
            profile_name: None,
            opt_level: None,
            overflow: nexa_codegen::OverflowMode::Checked,
            sanitizers: Vec::new(),
            strip: false,
            no_line_directives: false,
            keep_temps: false,
            no_repro: false,
            source_date_epoch: None,
            target: None,
            cc: None,
            link_args: Vec::new(),
            features: Vec::new(),
            all_features: false,
            locked: false,
            no_cache: false,
            check_fmt: false,
            fmt_stdout: false,
            template: None,
            args_after_sep: Vec::new(),
            lib: false,
            bin: None,
            filter: None,
            all_clean: false,
            preview_component: None,
            preview_fixture: None,
            preview_mocks: None,
            preview_props: None,
            preview_events: Vec::new(),
            preview_ticks: 1,
            preview_viewport: (80, 24),
            preview_device: None,
            preview_theme: "nexa-light".to_string(),
            preview_bounds: false,
            screenshot_size: None,
            screenshot_format: "svg".to_string(),
            preview_web: false,
            preview_web_serve: false,
            preview_port: None,
            studio_serve: false,
            studio_manifest: None,
            repair_mode: repair_cli::RepairMode::Off,
            keep_going: false,
            allow_partial: false,
        }
    }
}

fn main() -> ExitCode {
    let raw: Vec<String> = env::args().skip(1).collect();
    let Some(cmd) = raw.first().map(String::as_str) else {
        print_help();
        return ExitCode::SUCCESS;
    };
    if let Some(code) = interop_cli::run(&raw) {
        return code;
    }
    if let Some(code) = plugin_cli::run(&raw) {
        return code;
    }
    if let Some(code) = pkg_cli::run(&raw) {
        return code;
    }
    match cmd {
        "-h" | "--help" | "help" => {
            print_help();
            ExitCode::SUCCESS
        }
        "help-interop" => {
            print!("{}", interop_cli::usage());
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
        "tokens" | "parse" | "fmt" | "check" | "build" | "run" | "test" | "new" | "init"
        | "clean" | "doctor" | "preview" | "screenshot" | "studio" => {
            let opts = match parse_args(&raw[1..], accepts_positional_input(cmd)) {
                Ok(o) => o,
                Err(msg) => {
                    eprintln!("nexa: {msg}");
                    return ExitCode::from(2);
                }
            };
            match cmd {
                "tokens" => require_file_then(&opts, "tokens", file_mode::cmd_tokens),
                "parse" => require_file_then(&opts, "parse", file_mode::cmd_parse),
                "fmt" => cmd_fmt(&opts),
                "check" => cmd_check(&opts),
                "build" => cmd_build(&opts),
                "run" => cmd_run(&opts),
                "test" => cmd_test(&opts),
                "new" | "init" => cmd_new(cmd, &opts),
                "clean" => cmd_clean(&opts),
                "doctor" => cmd_doctor(&opts),
                "preview" => require_file_then(&opts, "preview", cmd_preview),
                "screenshot" => require_file_then(&opts, "screenshot", cmd_screenshot),
                "studio" => require_file_then(&opts, "studio", file_mode::cmd_studio),
                _ => unreachable!(),
            }
        }
        "repair" => repair_cli::run_repair_cli(&raw[1..]),
        "agent" => cmd_agent(&raw[1..]),
        "lsp" => cmd_lsp(&raw[1..]),
        "debug" => debug_profile_cli::cmd_debug(&raw[1..]),
        "profile" => debug_profile_cli::cmd_profile(&raw[1..]),
        other => {
            eprintln!("nexa: unknown command `{other}`");
            print_help();
            ExitCode::from(2)
        }
    }
}

/// Whether the command treats a bare positional argument as an input path.
fn accepts_positional_input(cmd: &str) -> bool {
    matches!(
        cmd,
        "tokens"
            | "parse"
            | "check"
            | "build"
            | "run"
            | "fmt"
            | "test"
            | "clean"
            | "new"
            | "init"
            | "preview"
            | "screenshot"
            | "studio"
    )
}

fn require_file_then(
    opts: &GlobalOpts,
    cmd: &str,
    f: impl FnOnce(&Path, &GlobalOpts) -> ExitCode,
) -> ExitCode {
    let Some(input) = opts.input.clone() else {
        eprintln!("nexa: missing input file for `{cmd}`");
        return ExitCode::from(2);
    };
    f(&input, opts)
}

pub fn parse_args(args: &[String], positional_input: bool) -> Result<GlobalOpts, String> {
    let mut opts = GlobalOpts::default();
    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        if a == "--" {
            opts.args_after_sep.extend(args[i + 1..].iter().cloned());
            break;
        }
        if let Some((k, v)) = a.split_once('=') {
            merge_eq_flag(&mut opts, k, v)?;
            i += 1;
            continue;
        }
        match a {
            "--surface" => {
                i += 1;
                let v = args.get(i).ok_or("`--surface` requires a value")?;
                opts.surface = Some(parse_surface(v)?);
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
                opts.emit = Some(parse_emit(v)?);
            }
            "--emit-meta" => {
                i += 1;
                let v = args.get(i).ok_or("`--emit-meta` requires a path")?;
                opts.emit_meta = Some(PathBuf::from(v));
            }
            "--debug-map" => {
                i += 1;
                let v = args.get(i).ok_or("`--debug-map` requires a path")?;
                opts.debug_map = Some(PathBuf::from(v));
            }
            "--timings" => {
                i += 1;
                let v = args.get(i).ok_or("`--timings` requires a path")?;
                opts.timings = Some(PathBuf::from(v));
            }
            "--release" => opts.release = true,
            "--profile" => {
                i += 1;
                let v = args.get(i).ok_or("`--profile` requires a value")?;
                opts.profile_name = Some(v.clone());
            }
            "--opt-level" => {
                i += 1;
                let v = args.get(i).ok_or("`--opt-level` requires 0, 1, or 2")?;
                opts.opt_level = Some(parse_opt_level(v)?);
            }
            "--overflow" => {
                i += 1;
                let v = args
                    .get(i)
                    .ok_or("`--overflow` requires `checked` or `wrap`")?;
                opts.overflow = match v.as_str() {
                    "checked" => nexa_codegen::OverflowMode::Checked,
                    "wrap" => nexa_codegen::OverflowMode::Wrap,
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
                add_sanitizers(&mut opts, v)?;
            }
            "--strip" => opts.strip = true,
            "--no-line-directives" => opts.no_line_directives = true,
            "--keep-temps" => opts.keep_temps = true,
            "--no-reproducible" | "--no-repro" => opts.no_repro = true,
            "--source-date-epoch" => {
                i += 1;
                let v = args
                    .get(i)
                    .ok_or("`--source-date-epoch` requires a number")?;
                opts.source_date_epoch = Some(
                    v.parse::<u64>()
                        .map_err(|_| format!("invalid `--source-date-epoch` `{v}`"))?,
                );
            }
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
            "--features" => {
                i += 1;
                let v = args.get(i).ok_or("`--features` requires a list")?;
                add_features(&mut opts, v);
            }
            "--all-features" => opts.all_features = true,
            "--locked" => opts.locked = true,
            "--no-cache" => opts.no_cache = true,
            "--check" => opts.check_fmt = true,
            "--stdout" => opts.fmt_stdout = true,
            "--template" => {
                i += 1;
                let v = args.get(i).ok_or("`--template` requires a value")?;
                opts.template = Some(v.clone());
            }
            "--lib" => opts.lib = true,
            "--bin" => {
                i += 1;
                let v = args.get(i).ok_or("`--bin` requires a target name")?;
                opts.bin = Some(v.clone());
            }
            "--filter" => {
                i += 1;
                let v = args.get(i).ok_or("`--filter` requires a pattern")?;
                opts.filter = Some(v.clone());
            }
            "--component" => {
                i += 1;
                let v = args.get(i).ok_or("`--component` requires a value")?;
                opts.preview_component = Some(v.clone());
            }
            "--fixture" => {
                i += 1;
                let v = args.get(i).ok_or("`--fixture` requires a path")?;
                opts.preview_fixture = Some(PathBuf::from(v));
            }
            "--mocks" => {
                i += 1;
                let v = args.get(i).ok_or("`--mocks` requires a path")?;
                opts.preview_mocks = Some(PathBuf::from(v));
            }
            "--props" => {
                i += 1;
                let v = args.get(i).ok_or("`--props` requires a path")?;
                opts.preview_props = Some(PathBuf::from(v));
            }
            "--event" => {
                i += 1;
                let v = args.get(i).ok_or("`--event` requires kind@targets")?;
                opts.preview_events.push(v.clone());
            }
            "--ticks" => {
                i += 1;
                let v = args.get(i).ok_or("`--ticks` requires a number")?;
                opts.preview_ticks = v
                    .parse::<u64>()
                    .map_err(|_| format!("invalid `--ticks` `{v}`"))?;
            }
            "--viewport" => {
                i += 1;
                let v = args.get(i).ok_or("`--viewport` requires WxH")?;
                let (w, h) = v
                    .split_once('x')
                    .ok_or_else(|| format!("invalid `--viewport` `{v}` (expected WxH)"))?;
                opts.preview_viewport = (
                    w.parse::<u32>()
                        .map_err(|_| format!("invalid `--viewport` `{v}`"))?,
                    h.parse::<u32>()
                        .map_err(|_| format!("invalid `--viewport` `{v}`"))?,
                );
            }
            "--device" => {
                i += 1;
                let v = args
                    .get(i)
                    .ok_or("`--device` requires a preset id or WxH")?;
                opts.preview_device = Some(v.clone());
            }
            "--theme" => {
                i += 1;
                let v = args
                    .get(i)
                    .ok_or("`--theme` requires a built-in theme id")?;
                opts.preview_theme = v.clone();
            }
            "--bounds" => opts.preview_bounds = true,
            "--web" => opts.preview_web = true,
            "--web-serve" => opts.preview_web_serve = true,
            "--serve" => opts.studio_serve = true,
            "--manifest" => {
                i += 1;
                let v = args.get(i).ok_or("`--manifest` requires a path")?;
                opts.studio_manifest = Some(PathBuf::from(v));
            }
            "--port" => {
                i += 1;
                let v = args.get(i).ok_or("`--port` requires a number")?;
                opts.preview_port = Some(
                    v.parse::<u16>()
                        .map_err(|_| format!("invalid `--port` `{v}` (expected 0-65535)"))?,
                );
            }
            "--size" => {
                i += 1;
                let v = args.get(i).ok_or("`--size` requires WIDTHxHEIGHT in dp")?;
                opts.screenshot_size = Some(v.clone());
            }
            "--format" => {
                i += 1;
                let v = args.get(i).ok_or("`--format` requires svg|png")?;
                opts.screenshot_format = v.clone();
            }
            "--all" => opts.all_clean = true,
            "--repair" => {
                i += 1;
                let v = args
                    .get(i)
                    .ok_or("`--repair` requires off|syntax|suggest")?;
                opts.repair_mode = repair_cli::RepairMode::parse(v)?;
            }
            "--keep-going" => opts.keep_going = true,
            "--allow-partial" => opts.allow_partial = true,
            flag if flag.starts_with('-') => {
                return Err(format!("unknown flag `{flag}`"));
            }
            pos => {
                if positional_input && opts.input.is_none() {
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

fn merge_eq_flag(opts: &mut GlobalOpts, k: &str, v: &str) -> Result<(), String> {
    match k {
        "--surface" => opts.surface = Some(parse_surface(v)?),
        "--diagnostic-format" => {
            opts.diag_format = match v {
                "text" => DiagFormat::Text,
                "json" => DiagFormat::Json,
                other => {
                    return Err(format!(
                        "invalid diagnostic format `{other}` (expected text|json)"
                    ));
                }
            };
        }
        "--output" => opts.output = Some(PathBuf::from(v)),
        "--device" => opts.preview_device = Some(v.to_string()),
        "--theme" => opts.preview_theme = v.to_string(),
        "--size" => opts.screenshot_size = Some(v.to_string()),
        "--format" => opts.screenshot_format = v.to_string(),
        "--port" => {
            opts.preview_port = Some(
                v.parse::<u16>()
                    .map_err(|_| format!("invalid `--port` `{v}` (expected 0-65535)"))?,
            );
        }
        "--manifest" => opts.studio_manifest = Some(PathBuf::from(v)),
        "--emit" => opts.emit = Some(parse_emit(v)?),
        "--emit-meta" => opts.emit_meta = Some(PathBuf::from(v)),
        "--debug-map" => opts.debug_map = Some(PathBuf::from(v)),
        "--timings" => opts.timings = Some(PathBuf::from(v)),
        "--profile" => opts.profile_name = Some(v.to_string()),
        "--opt-level" => opts.opt_level = Some(parse_opt_level(v)?),
        "--overflow" => {
            opts.overflow = match v {
                "checked" => nexa_codegen::OverflowMode::Checked,
                "wrap" => nexa_codegen::OverflowMode::Wrap,
                other => {
                    return Err(format!(
                        "invalid `--overflow` `{other}` (expected checked|wrap)"
                    ));
                }
            };
        }
        "--sanitize" => add_sanitizers(opts, v)?,
        "--source-date-epoch" => {
            opts.source_date_epoch = Some(
                v.parse::<u64>()
                    .map_err(|_| format!("invalid `--source-date-epoch` `{v}`"))?,
            );
        }
        "--target" => opts.target = Some(v.to_string()),
        "--cc" => opts.cc = Some(PathBuf::from(v)),
        "--link-arg" => opts.link_args.push(v.to_string()),
        "--features" => add_features(opts, v),
        "--template" => opts.template = Some(v.to_string()),
        "--bin" => opts.bin = Some(v.to_string()),
        "--filter" => opts.filter = Some(v.to_string()),
        "--component" => opts.preview_component = Some(v.to_string()),
        "--fixture" => opts.preview_fixture = Some(PathBuf::from(v)),
        "--mocks" => opts.preview_mocks = Some(PathBuf::from(v)),
        "--props" => opts.preview_props = Some(PathBuf::from(v)),
        "--event" => opts.preview_events.push(v.to_string()),
        "--ticks" => {
            opts.preview_ticks = v
                .parse::<u64>()
                .map_err(|_| format!("invalid `--ticks` `{v}`"))?;
        }
        "--viewport" => {
            let (w, h) = v
                .split_once('x')
                .ok_or_else(|| format!("invalid `--viewport` `{v}` (expected WxH)"))?;
            opts.preview_viewport = (
                w.parse::<u32>()
                    .map_err(|_| format!("invalid `--viewport` `{v}`"))?,
                h.parse::<u32>()
                    .map_err(|_| format!("invalid `--viewport` `{v}`"))?,
            );
        }
        "--repair" => opts.repair_mode = repair_cli::RepairMode::parse(v)?,
        other => return Err(format!("unknown flag `{other}`")),
    }
    Ok(())
}

fn parse_surface(v: &str) -> Result<Surface, String> {
    match v {
        "compact" => Ok(Surface::Compact),
        "pro" => Ok(Surface::Pro),
        "mixed" => Ok(Surface::Mixed),
        other => Err(format!(
            "invalid surface `{other}` (expected compact|pro|mixed)"
        )),
    }
}

fn parse_emit(v: &str) -> Result<EmitRequest, String> {
    Ok(match v {
        "bin" | "exe" => EmitRequest::Artifact(ArtifactKind::Executable),
        "obj" | "o" => EmitRequest::Artifact(ArtifactKind::Object),
        "staticlib" | "a" => EmitRequest::Artifact(ArtifactKind::StaticLib),
        "dylib" | "cdylib" | "so" => EmitRequest::Artifact(ArtifactKind::SharedLib),
        "hir" => EmitRequest::Hir,
        "mir" => EmitRequest::Mir,
        "c" | "c11" => EmitRequest::C,
        other => {
            return Err(format!(
                "invalid `--emit` value `{other}` (expected bin|obj|staticlib|dylib|hir|mir|c)"
            ));
        }
    })
}

fn parse_opt_level(v: &str) -> Result<OptLevel, String> {
    match v {
        "0" | "O0" => Ok(OptLevel::O0),
        "1" | "O1" => Ok(OptLevel::O1),
        "2" | "O2" => Ok(OptLevel::O2),
        other => Err(format!("invalid `--opt-level` `{other}` (expected 0|1|2)")),
    }
}

fn add_sanitizers(opts: &mut GlobalOpts, v: &str) -> Result<(), String> {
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
    Ok(())
}

fn add_features(opts: &mut GlobalOpts, v: &str) {
    for part in v.split(',') {
        let name = part.trim();
        if !name.is_empty() && !opts.features.iter().any(|f| f == name) {
            opts.features.push(name.to_string());
        }
    }
}

/// In package mode, an explicit path is a project input when it is a
/// directory, a manifest, or a package root file (`src/main.nx`, `src/lib.nx`),
/// or a source file nested inside a directory that has a `nexa.toml`.
fn is_package_mode(input: &Path) -> bool {
    if input.is_dir() {
        return true;
    }
    let name = input.file_name().and_then(|n| n.to_str()).unwrap_or("");
    if name == "nexa.toml" {
        return true;
    }
    if matches!(name, "main.nx" | "lib.nx")
        && let Some(parent) = input.parent()
        && (parent.join("nexa.toml").is_file()
            || parent
                .parent()
                .is_some_and(|p| p.join("nexa.toml").is_file()))
    {
        return true;
    }
    if let Some(abs) = input.canonicalize().ok()
        && let Some(parent) = input.parent()
        && parent.join("nexa.toml").is_file()
    {
        let _ = abs;
        return true;
    }
    false
}

fn project_input(input: Option<&Path>) -> PathBuf {
    input
        .filter(|p| !p.as_os_str().is_empty())
        .map_or_else(|| PathBuf::from("."), Path::to_path_buf)
}

fn build_system_options(opts: &GlobalOpts) -> Result<SystemOptions, ExitCode> {
    let target = match &opts.target {
        Some(t) => match TargetTriple::parse(t) {
            Ok(tr) => TargetSpec::from_triple(&tr),
            Err(e) => {
                eprintln!("nexa: {e}");
                return Err(ExitCode::from(2));
            }
        },
        None => TargetSpec::host(),
    };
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
    let mut o = SystemOptions::for_target(target);
    o.profile = profile;
    o.opt_level = opts.opt_level;
    o.overflow = opts.overflow;
    o.strip = opts.strip;
    o.line_directives = !opts.no_line_directives;
    o.sanitizers = opts.sanitizers.clone();
    o.cc = opts.cc.clone();
    o.link_args = opts.link_args.clone();
    o.keep_temps = opts.keep_temps;
    o.emit_debug_map = opts.debug_map.is_some();
    o.reproducible = !opts.no_repro;
    o.source_date_epoch = opts.source_date_epoch;
    o.features = opts.features.clone();
    o.all_features = opts.all_features;
    o.surface = opts.surface;
    o.locked = opts.locked;
    o.no_cache = opts.no_cache;
    o.test_filter = opts.filter.clone();
    Ok(o)
}

/// Parses env for `NEXA_CACHE_DIR`? (handled by `CachePaths::discover`.)
fn target_select(opts: &GlobalOpts) -> Result<TargetSelect, String> {
    if opts.lib && opts.bin.is_some() {
        return Err("`--lib` and `--bin` are mutually exclusive".to_string());
    }
    if opts.lib {
        Ok(TargetSelect::Lib)
    } else if let Some(name) = &opts.bin {
        Ok(TargetSelect::Bin(name.clone()))
    } else {
        Ok(TargetSelect::Default)
    }
}

fn report_build_error(err: &BuildError, format: DiagFormat) -> ExitCode {
    emit_build_errors(std::slice::from_ref(err), format);
    ExitCode::from(1)
}

pub(crate) fn emit_build_errors(errors: &[BuildError], format: DiagFormat) {
    match format {
        DiagFormat::Text => {
            for e in errors {
                eprintln!("{}", format_build_error_text(e));
            }
        }
        DiagFormat::Json => {
            eprint!("[");
            for (i, e) in errors.iter().enumerate() {
                if i > 0 {
                    eprint!(",");
                }
                eprint!("{}", build_error_json(e));
            }
            eprintln!("]");
        }
    }
}

fn format_build_error_text(e: &BuildError) -> String {
    let mut out = format!("error[{}]: {}", e.code, e.message);
    if let Some(path) = &e.path {
        if let (Some(line), Some(col)) = (e.line, e.column) {
            out.push_str(&format!("\n  --> {}:{}:{}", path.display(), line, col));
        } else {
            out.push_str(&format!("\n  --> {}", path.display()));
        }
    }
    out
}

fn build_error_json(e: &BuildError) -> String {
    let mut out = String::from("{");
    out.push_str(&format!("\"code\":\"{}\"", escape_json(e.code)));
    out.push_str(&format!(",\"message\":\"{}\"", escape_json(&e.message)));
    if let Some(path) = &e.path {
        out.push_str(&format!(
            ",\"path\":\"{}\"",
            escape_json(&path.display().to_string())
        ));
    }
    if let Some(line) = e.line {
        out.push_str(&format!(",\"line\":{line}"));
    }
    if let Some(col) = e.column {
        out.push_str(&format!(",\"column\":{col}"));
    }
    out.push_str(&format!(
        ",\"severity\":\"{}\"",
        if e.warning { "warning" } else { "error" }
    ));
    out.push('}');
    out
}

fn escape_json(s: &str) -> String {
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

pub fn emit_diagnostics(diagnostics: &Diagnostics, sources: &SourceMap, format: DiagFormat) {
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

fn handle_compile_failure(failure: CompileFailure, format: DiagFormat) -> ExitCode {
    match failure {
        CompileFailure::Build(errors) => {
            emit_build_errors(&errors, format);
            ExitCode::from(1)
        }
        CompileFailure::Diagnostics {
            diagnostics,
            sources,
        } => {
            emit_diagnostics(&diagnostics, &sources, format);
            ExitCode::from(1)
        }
    }
}

/// Handles textual emits (hir/mir/c) that write to stdout or `-o`.
fn handle_text_outcome(outcome: &TargetOutcome, opts: &GlobalOpts) -> ExitCode {
    let Some(text) = &outcome.text else {
        return ExitCode::SUCCESS;
    };
    if let Some(path) = &opts.output {
        if let Some(parent) = path.parent().filter(|d| !d.as_os_str().is_empty())
            && let Err(e) = fs::create_dir_all(parent)
        {
            eprintln!("nexa: cannot create `{}`: {e}", parent.display());
            return ExitCode::from(2);
        }
        if let Err(e) = fs::write(path, text) {
            eprintln!("nexa: cannot write `{}`: {e}", path.display());
            return ExitCode::from(2);
        }
    } else {
        print!("{text}");
        let _ = std::io::stdout().flush();
    }
    ExitCode::SUCCESS
}

fn print_outcome_warnings(outcome: &TargetOutcome, opts: &GlobalOpts) {
    for w in &outcome.warnings {
        eprintln!("warning: {w}");
    }
    let _ = opts;
}

// ---------------------------------------------------------------------------
// build / check / run
// ---------------------------------------------------------------------------

fn cmd_build(opts: &GlobalOpts) -> ExitCode {
    let input = project_input(opts.input.as_deref());
    if opts.allow_partial {
        // RECOVERY_ENGINE.md §5.1 / ADR-0043: production `nexa build` NEVER emits
        // partial production binaries and NEVER exits 0 on non-COMPLETE build states.
        let ws_root = if input.is_dir() {
            input.canonicalize().unwrap_or_else(|_| input.clone())
        } else {
            repair_cli::workspace_root_for_file(&input)
        };
        let report = nexa_build::BuildStateReport::new(
            "build",
            nexa_build::BuildState::PreviewOnly,
            true,
            nexa_build::DiagnosticSummary {
                error_count: 1,
                warning_count: 0,
                failed_units: vec![input.display().to_string()],
                skipped_units: Vec::new(),
            },
            Vec::new(),
            vec![input.display().to_string()],
            std::collections::BTreeMap::new(),
            None,
        );
        let _ = nexa_build::write_partial_manifest(&ws_root, &report);
        eprintln!(
            "error[{}]: `nexa build --allow-partial` is forbidden; production builds require `COMPLETE` (use `nexa preview --allow-partial` for labeled partial preview). build_state: PREVIEW_ONLY (release_eligible: false)",
            codes::E0850
        );
        return ExitCode::from(1);
    }
    if !is_package_mode(&input) {
        let Some(file) = opts.input.clone() else {
            eprintln!("nexa: missing input file for `build`");
            return ExitCode::from(2);
        };
        return file_mode::cmd_build(&file, opts);
    }
    if opts.repair_mode == repair_cli::RepairMode::Syntax {
        let surface = opts.surface.unwrap_or(Surface::Compact);
        for candidate in ["src/main.nx", "src/lib.nx"] {
            let p = input.join(candidate);
            if p.is_file()
                && let Err(code) = repair_cli::apply_syntax_repair_single_file(
                    &p,
                    surface,
                    "build",
                    opts.diag_format,
                )
            {
                return code;
            }
        }
    }
    let t_manifest = std::time::Instant::now();
    let system_opts = match build_system_options(opts) {
        Ok(o) => o,
        Err(code) => return code,
    };
    let project = match Project::load(&input, &opts.features, opts.all_features) {
        Ok(p) => p,
        Err(e) => return report_build_error(&e, opts.diag_format),
    };
    if opts.repair_mode == repair_cli::RepairMode::Suggest {
        return repair_cli::run_package_repair_suggest(&project, opts, "build");
    }
    match sync_lockfile(&project, opts.locked) {
        Ok(_status) => {}
        Err(e) => return report_build_error(&e, opts.diag_format),
    }
    let select = match target_select(opts) {
        Ok(s) => s,
        Err(msg) => {
            eprintln!("nexa: {msg}");
            return ExitCode::from(2);
        }
    };
    let ws_root = project.root_dir().to_path_buf();
    let pkg_name = project.root().manifest.name.clone();
    let system = System::new(project, system_opts);
    let emit = opts
        .emit
        .clone()
        .unwrap_or(EmitRequest::Artifact(ArtifactKind::Executable));
    let outcomes = match system.build(&select, &emit, opts.output.as_deref()) {
        Ok(o) => o,
        Err(f) => {
            let err_count = match &f {
                CompileFailure::Build(errs) => errs.len(),
                CompileFailure::Diagnostics { diagnostics, .. } => diagnostics
                    .as_slice()
                    .iter()
                    .filter(|d| d.severity == nexa_diag::Severity::Error)
                    .count()
                    .max(1),
            };
            let report = repair_cli::record_failed_partial_state(
                &ws_root,
                "build",
                vec![pkg_name],
                err_count,
                opts.keep_going,
            );
            let code = handle_compile_failure(f, opts.diag_format);
            if opts.diag_format == DiagFormat::Text {
                eprintln!(
                    "build_state: {} (release_eligible: {})",
                    report.build_state.as_str(),
                    report.release_eligible
                );
            }
            return code;
        }
    };
    let manifest_ms = t_manifest.elapsed().as_secs_f64() * 1000.0;
    finish_artifacts(&outcomes, opts, manifest_ms)
}

fn finish_artifacts(outcomes: &[TargetOutcome], opts: &GlobalOpts, manifest_ms: f64) -> ExitCode {
    let is_debug_unstripped = !opts.release
        && !opts.strip
        && !opts.no_line_directives
        && !matches!(opts.profile_name.as_deref(), Some("release"));
    let mut code = ExitCode::SUCCESS;
    for outcome in outcomes {
        print_outcome_warnings(outcome, opts);
        if outcome.text.is_some() {
            let c = handle_text_outcome(outcome, opts);
            if c != ExitCode::SUCCESS {
                code = c;
            }
            continue;
        }
        if let Some(artifact) = &outcome.artifact {
            if let Some(meta_path) = &opts.emit_meta {
                let json = artifact.metadata_json.clone().unwrap_or_default();
                if let Err(e) = fs::write(meta_path, json) {
                    eprintln!(
                        "nexa: failed to write metadata `{}`: {e}",
                        meta_path.display()
                    );
                    return ExitCode::from(2);
                }
                if is_debug_unstripped
                    && let Some(dbg_json) = &outcome.debug_map_json
                    && let Err(e) = debug_profile_cli::write_sibling_debug_map(meta_path, dbg_json)
                {
                    eprintln!(
                        "nexa: failed to write debug map beside `{}`: {e}",
                        meta_path.display()
                    );
                    return ExitCode::from(2);
                }
            }
            if let Some(dbg_path) = &opts.debug_map {
                let Some(dbg_json) = &outcome.debug_map_json else {
                    eprintln!(
                        "nexa: debug map unavailable for `{}` (backend did not emit C11 debug map)",
                        outcome.target.label()
                    );
                    return ExitCode::from(1);
                };
                if let Err(e) = debug_profile_cli::write_debug_map_file(dbg_path, dbg_json) {
                    eprintln!(
                        "nexa: failed to write debug map `{}`: {e}",
                        dbg_path.display()
                    );
                    return ExitCode::from(2);
                }
            }
            let suffix = if artifact.status == CacheStatus::Restored {
                " (cached)"
            } else {
                ""
            };
            eprintln!(
                "built {} -> {}{}",
                outcome.target.label(),
                artifact.path.display(),
                suffix
            );
        }
    }
    if let Some(timings_path) = &opts.timings {
        let report =
            debug_profile_cli::build_profile_report_from_outcomes(opts, outcomes, manifest_ms);
        if let Err(e) = debug_profile_cli::write_timings_file(timings_path, &report) {
            eprintln!(
                "nexa: failed to write timings `{}`: {e}",
                timings_path.display()
            );
            return ExitCode::from(2);
        }
    }
    code
}

fn cmd_check(opts: &GlobalOpts) -> ExitCode {
    let input = project_input(opts.input.as_deref());
    if opts.keep_going {
        let bare_dir = input.is_dir() && !input.join("nexa.toml").is_file();
        if bare_dir || !is_package_mode(&input) {
            let Some(path) = opts.input.clone() else {
                eprintln!("nexa: missing input file for `check`");
                return ExitCode::from(2);
            };
            let surface = opts.surface.unwrap_or(Surface::Compact);
            return repair_cli::run_file_keep_going_check(&path, surface, opts.diag_format);
        }
        let project = match Project::load(&input, &opts.features, opts.all_features) {
            Ok(p) => p,
            Err(e) => return report_build_error(&e, opts.diag_format),
        };
        return repair_cli::run_package_keep_going_check(&project, opts);
    }
    if !is_package_mode(&input) {
        let Some(file) = opts.input.clone() else {
            eprintln!("nexa: missing input file for `check`");
            return ExitCode::from(2);
        };
        return file_mode::cmd_check(&file, opts);
    }
    if opts.repair_mode == repair_cli::RepairMode::Syntax {
        let surface = opts.surface.unwrap_or(Surface::Compact);
        for candidate in ["src/main.nx", "src/lib.nx"] {
            let p = input.join(candidate);
            if p.is_file()
                && let Err(code) = repair_cli::apply_syntax_repair_single_file(
                    &p,
                    surface,
                    "check",
                    opts.diag_format,
                )
            {
                return code;
            }
        }
    }
    let system_opts = match build_system_options(opts) {
        Ok(o) => o,
        Err(code) => return code,
    };
    let project = match Project::load(&input, &opts.features, opts.all_features) {
        Ok(p) => p,
        Err(e) => return report_build_error(&e, opts.diag_format),
    };
    if opts.repair_mode == repair_cli::RepairMode::Suggest {
        return repair_cli::run_package_repair_suggest(&project, opts, "check");
    }
    match sync_lockfile(&project, opts.locked) {
        Ok(_status) => {}
        Err(e) => return report_build_error(&e, opts.diag_format),
    }
    let select = match target_select(opts) {
        Ok(s) => s,
        Err(msg) => {
            eprintln!("nexa: {msg}");
            return ExitCode::from(2);
        }
    };
    let ws_root = project.root_dir().to_path_buf();
    let pkg_name = project.root().manifest.name.clone();
    let system = System::new(project, system_opts);
    let outcomes = match system.check(&select) {
        Ok(o) => o,
        Err(f) => {
            let err_count = match &f {
                CompileFailure::Build(errs) => errs.len(),
                CompileFailure::Diagnostics { diagnostics, .. } => diagnostics
                    .as_slice()
                    .iter()
                    .filter(|d| d.severity == nexa_diag::Severity::Error)
                    .count()
                    .max(1),
            };
            let _ = repair_cli::record_failed_partial_state(
                &ws_root,
                "check",
                vec![pkg_name],
                err_count,
                false,
            );
            return handle_compile_failure(f, opts.diag_format);
        }
    };
    let mut total = 0usize;
    for outcome in &outcomes {
        print_outcome_warnings(outcome, opts);
        total += outcome.function_count;
    }
    eprintln!("check passed: {total} function(s) analyzed");
    ExitCode::SUCCESS
}

fn cmd_run(opts: &GlobalOpts) -> ExitCode {
    let input = project_input(opts.input.as_deref());
    if !is_package_mode(&input) {
        let Some(file) = opts.input.clone() else {
            eprintln!("nexa: missing input file for `run`");
            return ExitCode::from(2);
        };
        return file_mode::cmd_run(&file, opts);
    }
    let build_opts = GlobalOpts {
        preview_component: opts.preview_component.clone(),
        preview_fixture: opts.preview_fixture.clone(),
        preview_mocks: opts.preview_mocks.clone(),
        preview_props: opts.preview_props.clone(),
        preview_events: opts.preview_events.clone(),
        preview_ticks: opts.preview_ticks,
        preview_viewport: opts.preview_viewport,
        preview_device: opts.preview_device.clone(),
        preview_theme: opts.preview_theme.clone(),
        preview_bounds: opts.preview_bounds,
        screenshot_size: opts.screenshot_size.clone(),
        screenshot_format: opts.screenshot_format.clone(),
        preview_web: opts.preview_web,
        preview_web_serve: opts.preview_web_serve,
        preview_port: opts.preview_port,
        studio_serve: opts.studio_serve,
        studio_manifest: opts.studio_manifest.clone(),
        surface: opts.surface,
        diag_format: opts.diag_format,
        input: opts.input.clone(),
        output: opts.output.clone(),
        emit: Some(EmitRequest::Artifact(ArtifactKind::Executable)),
        emit_meta: opts.emit_meta.clone(),
        debug_map: None,
        timings: None,
        release: opts.release,
        profile_name: opts.profile_name.clone(),
        opt_level: opts.opt_level,
        overflow: opts.overflow,
        sanitizers: opts.sanitizers.clone(),
        strip: opts.strip,
        no_line_directives: opts.no_line_directives,
        keep_temps: opts.keep_temps,
        no_repro: opts.no_repro,
        source_date_epoch: opts.source_date_epoch,
        target: opts.target.clone(),
        cc: opts.cc.clone(),
        link_args: opts.link_args.clone(),
        features: opts.features.clone(),
        all_features: opts.all_features,
        locked: opts.locked,
        no_cache: opts.no_cache,
        check_fmt: false,
        fmt_stdout: false,
        template: None,
        args_after_sep: Vec::new(),
        lib: opts.lib,
        bin: opts.bin.clone(),
        filter: None,
        all_clean: false,
        repair_mode: opts.repair_mode,
        keep_going: opts.keep_going,
        allow_partial: opts.allow_partial,
    };
    let system_opts = match build_system_options(&build_opts) {
        Ok(o) => o,
        Err(code) => return code,
    };
    let project = match Project::load(&input, &opts.features, opts.all_features) {
        Ok(p) => p,
        Err(e) => return report_build_error(&e, opts.diag_format),
    };
    match sync_lockfile(&project, opts.locked) {
        Ok(_status) => {}
        Err(e) => return report_build_error(&e, opts.diag_format),
    }
    let select = match run_target_select(opts, &project) {
        Ok(s) => s,
        Err(msg) => {
            eprintln!("nexa: {msg}");
            return ExitCode::from(2);
        }
    };
    let system = System::new(project, system_opts);
    let outcomes = match system.build(
        &select,
        &EmitRequest::Artifact(ArtifactKind::Executable),
        opts.output.as_deref(),
    ) {
        Ok(o) => o,
        Err(f) => return handle_compile_failure(f, opts.diag_format),
    };
    let mut last_code = ExitCode::SUCCESS;
    for outcome in &outcomes {
        print_outcome_warnings(outcome, opts);
        let Some(artifact) = &outcome.artifact else {
            continue;
        };
        if let Some(meta_path) = &opts.emit_meta {
            let json = artifact.metadata_json.clone().unwrap_or_default();
            if let Err(e) = fs::write(meta_path, json) {
                eprintln!(
                    "nexa: failed to write metadata `{}`: {e}",
                    meta_path.display()
                );
                return ExitCode::from(2);
            }
        }
        match Command::new(&artifact.path)
            .args(&opts.args_after_sep)
            .status()
        {
            Ok(st) => {
                last_code = if let Some(code) = st.code() {
                    ExitCode::from((code & 0xff) as u8)
                } else {
                    // Terminated by signal (e.g. SIGABRT on panic).
                    ExitCode::from(101)
                };
            }
            Err(e) => {
                eprintln!("nexa: failed to execute `{}`: {e}", artifact.path.display());
                return ExitCode::from(126);
            }
        }
    }
    last_code
}

// ---------------------------------------------------------------------------
// test
// ---------------------------------------------------------------------------

fn cmd_test(opts: &GlobalOpts) -> ExitCode {
    let input = project_input(opts.input.as_deref());
    if !input.exists()
        || (!input.is_dir()
            && input.file_stem().and_then(|s| s.to_str()) != Some("nexa")
            && input.file_name().and_then(|n| n.to_str()) != Some("nexa.toml")
            && !input
                .parent()
                .map(Path::to_path_buf)
                .unwrap_or_default()
                .join("nexa.toml")
                .is_file())
    {
        // For test, require an actual package.
        if !is_package_mode(&input) {
            eprintln!(
                "nexa: `nexa test` requires a package (no `nexa.toml` found near `{}`)",
                input.display()
            );
            return ExitCode::from(2);
        }
    }
    let mut system_opts = match build_system_options(opts) {
        Ok(o) => o,
        Err(code) => return code,
    };
    system_opts.test_filter = opts.filter.clone();
    let project = match Project::load(&input, &opts.features, opts.all_features) {
        Ok(p) => p,
        Err(e) => return report_build_error(&e, opts.diag_format),
    };
    match sync_lockfile(&project, opts.locked) {
        Ok(_status) => {}
        Err(e) => return report_build_error(&e, opts.diag_format),
    }
    let select = match test_target_select(opts, &project) {
        Ok(s) => s,
        Err(msg) => {
            eprintln!("nexa: {msg}");
            return ExitCode::from(2);
        }
    };
    let system = System::new(project, system_opts);
    let emit = EmitRequest::Artifact(ArtifactKind::Executable);
    let outcomes = match system.build_tests(&select, &emit, None) {
        Ok(o) => o,
        Err(f) => return handle_compile_failure(f, opts.diag_format),
    };
    let mut failed_targets = 0usize;
    let mut total_tests = 0usize;
    let mut total_failed = 0usize;
    for outcome in &outcomes {
        print_outcome_warnings(outcome, opts);
        let Some(artifact) = &outcome.artifact else {
            continue;
        };
        let expected = outcome.tests.len();
        total_tests += expected;
        let output = Command::new(&artifact.path)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .output();
        match output {
            Ok(out) => {
                let stdout = String::from_utf8_lossy(&out.stdout);
                let stderr = String::from_utf8_lossy(&out.stderr);
                print!("{stdout}");
                if !stderr.is_empty() {
                    eprint!("{stderr}");
                }
                let _ = std::io::stdout().flush();
                let ok_count = count_test_ok_lines(&stdout);
                let reported_failed = count_test_failed_lines(&stdout);
                // Tests that panicked (assert failures) terminate the harness
                // before printing a `FAILED` marker; treat every expected test
                // that did not report `ok` as failed when the binary aborted.
                let mut failed = reported_failed;
                let missing = expected.saturating_sub(ok_count + reported_failed);
                if !out.status.success() {
                    failed = failed.max(expected.saturating_sub(ok_count)).max(1);
                }
                let _ = missing;
                if failed > 0 || !out.status.success() {
                    failed_targets += 1;
                    total_failed += failed;
                }
            }
            Err(e) => {
                eprintln!(
                    "nexa: failed to execute test binary `{}`: {e}",
                    artifact.path.display()
                );
                return ExitCode::from(126);
            }
        }
    }
    if failed_targets > 0 || total_failed > 0 {
        eprintln!("test result: FAILED. {total_tests} test(s), {total_failed} failed");
        ExitCode::from(1)
    } else {
        eprintln!("test result: ok. {total_tests} test(s) passed");
        ExitCode::SUCCESS
    }
}

/// Selects the binary target for `nexa run`.
fn run_target_select(opts: &GlobalOpts, project: &Project) -> Result<TargetSelect, String> {
    if opts.lib {
        return Err(
            "cannot run a library target (`--lib` cannot be used with `nexa run`)".to_string(),
        );
    }
    if let Some(name) = &opts.bin {
        return Ok(TargetSelect::Bin(name.clone()));
    }
    let bins = &project.root().manifest.bins;
    match bins.len() {
        0 => Err(format!(
            "package `{}` has no binary target to run (add `src/main.nx` or `--bin <name>`)",
            project.root().manifest.name
        )),
        1 => Ok(TargetSelect::Bin(bins[0].name.clone())),
        _ => Err(format!(
            "package `{}` has multiple binary targets ({}); select one with `--bin <name>`",
            project.root().manifest.name,
            bins.iter()
                .map(|b| b.name.clone())
                .collect::<Vec<_>>()
                .join(", ")
        )),
    }
}

fn test_target_select(opts: &GlobalOpts, project: &Project) -> Result<TargetSelect, String> {
    if opts.lib && opts.bin.is_some() {
        return Err("`--lib` and `--bin` are mutually exclusive".to_string());
    }
    if opts.lib {
        return Ok(TargetSelect::Lib);
    }
    if let Some(name) = &opts.bin {
        return Ok(TargetSelect::Bin(name.clone()));
    }
    if project.root().manifest.lib.is_some() {
        Ok(TargetSelect::Lib)
    } else {
        Ok(TargetSelect::Default)
    }
}

/// Counts `... ok` markers produced by the generated harness.
fn count_test_ok_lines(stdout: &str) -> usize {
    stdout
        .lines()
        .filter(|line| line.trim_end().ends_with("... ok"))
        .count()
}

/// Counts `... FAILED` markers produced by the generated harness.
fn count_test_failed_lines(stdout: &str) -> usize {
    stdout
        .lines()
        .filter(|line| line.trim_end().ends_with("... FAILED"))
        .count()
}

// ---------------------------------------------------------------------------
// fmt / new / clean / doctor
// ---------------------------------------------------------------------------

fn cmd_fmt(opts: &GlobalOpts) -> ExitCode {
    let Some(input) = opts.input.clone() else {
        eprintln!("nexa: missing input file for `fmt`");
        return ExitCode::from(2);
    };
    let surface = opts.surface.unwrap_or(Surface::Compact);
    let surface_name = match surface {
        Surface::Compact => "compact",
        Surface::Pro => "pro",
        Surface::Mixed => "mixed",
    };
    let source = match fs::read_to_string(&input) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("nexa: cannot read {}: {e}", input.display());
            return ExitCode::from(2);
        }
    };
    let mut sources = SourceMap::new();
    let file = sources.add_file(input.clone(), source.clone());
    let result = nexa_parser::parse(file, &source, surface);
    if result.diagnostics.has_errors() {
        emit_diagnostics(&result.diagnostics, &sources, opts.diag_format);
        return ExitCode::from(1);
    }
    // Phase 12B / PD-10 (plan B-2): whole-file canonical printing is
    // AST-based and cannot preserve comments (OQ-EDT-01). Never silently
    // delete them — refuse in every mode and leave the file untouched.
    // Localized formatting (LSP/agent via nexa-edit) preserves comments
    // and remains the comment-safe path (ADR-0042).
    let comment_count = count_source_comments(&source);
    if comment_count > 0 {
        eprintln!(
            "nexa: refusing to format {}: whole-file formatting would delete {comment_count} comment(s) \
             (whole-file comment preservation is not yet implemented, OQ-EDT-01); \
             use LSP/agent localized formatting, which preserves comments",
            input.display()
        );
        return ExitCode::from(1);
    }
    let formatted = match nexa_format::format_program(&result.program, surface) {
        Ok(f) => f,
        Err(_) => {
            eprintln!(
                "nexa: cannot format {} in {surface_name} surface (recovered tree)",
                input.display()
            );
            return ExitCode::from(1);
        }
    };
    if opts.check_fmt {
        if formatted == source {
            ExitCode::SUCCESS
        } else {
            eprintln!("would reformat: {}", input.display());
            ExitCode::from(1)
        }
    } else if opts.fmt_stdout {
        print!("{formatted}");
        ExitCode::SUCCESS
    } else if let Err(e) = fs::write(&input, &formatted) {
        eprintln!("nexa: cannot write {}: {e}", input.display());
        ExitCode::from(2)
    } else {
        ExitCode::SUCCESS
    }
}

/// Counts `//`, `///`, and (nested) `/* */` comments in `source` via lexer
/// token-leading trivia, so comment-like text inside string/char/bytes
/// literals is (correctly) not counted. Used by `cmd_fmt` fail-closed gate.
fn count_source_comments(source: &str) -> usize {
    let lexed = nexa_lexer::lex(nexa_source::FileId(0), source);
    lexed
        .tokens
        .iter()
        .flat_map(|token| token.leading.iter())
        .filter(|trivia| {
            matches!(
                trivia,
                nexa_token::Trivia::LineComment(_) | nexa_token::Trivia::BlockComment(_)
            )
        })
        .count()
}

fn cmd_new(cmd: &str, opts: &GlobalOpts) -> ExitCode {
    let Some(dir) = opts.input.clone() else {
        eprintln!("nexa: `nexa {cmd}` requires a target directory");
        return ExitCode::from(2);
    };
    let template_name = opts.template.as_deref().unwrap_or("cli");
    let Some(template) = Template::parse(template_name) else {
        eprintln!("nexa: unknown template `{template_name}` (expected cli|lib)");
        return ExitCode::from(2);
    };
    let surface_name = opts.surface.map_or("compact", |s| match s {
        Surface::Compact => "compact",
        Surface::Pro => "pro",
        Surface::Mixed => "mixed",
    });
    let Some(surface) = TemplateSurface::parse(surface_name) else {
        eprintln!("nexa: unsupported template surface `{surface_name}` (expected compact|pro)");
        return ExitCode::from(2);
    };
    let stem = dir
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("nexa_app")
        .to_string();
    let pkg_name = match validate_package_name(&stem) {
        Ok(n) => n,
        Err(msg) => {
            eprintln!("nexa: {msg}");
            return ExitCode::from(2);
        }
    };
    let files = render(template, surface, &pkg_name);
    let existing_dir = if cmd == "init" {
        true
    } else {
        dir.is_dir()
            && fs::read_dir(&dir)
                .map(|mut d| d.next().is_some())
                .unwrap_or(false)
    };
    if cmd == "new" && dir.exists() && dir.is_dir() && !existing_dir {
        // Empty directory is fine.
    } else if cmd == "new" && dir.exists() {
        eprintln!(
            "nexa: directory `{}` already exists and is not empty",
            dir.display()
        );
        return ExitCode::from(2);
    }
    if cmd == "init" && !dir.exists() {
        eprintln!(
            "nexa: directory `{}` does not exist for `init`",
            dir.display()
        );
        return ExitCode::from(2);
    }
    if let Err(e) = write_files(&dir, &files, existing_dir) {
        return report_build_error(&e, opts.diag_format);
    }
    eprintln!(
        "created {} project `{pkg_name}` in {}",
        template.as_str(),
        dir.display()
    );
    ExitCode::SUCCESS
}

fn validate_package_name(stem: &str) -> Result<String, String> {
    let mut chars = stem.chars();
    let Some(first) = chars.next() else {
        return Err("cannot derive a package name from an empty path".to_string());
    };
    if !first.is_ascii_lowercase() {
        return Err(format!(
            "package name `{stem}` must start with a lowercase ASCII letter"
        ));
    }
    if !stem
        .chars()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
    {
        return Err(format!(
            "package name `{stem}` may contain only lowercase letters, digits, `_`, and `-`"
        ));
    }
    let reserved = ["test", "src", "target", "build"];
    if reserved.contains(&stem) {
        return Err(format!("package name `{stem}` is reserved"));
    }
    Ok(stem.to_string())
}

fn cmd_clean(opts: &GlobalOpts) -> ExitCode {
    let input = project_input(opts.input.as_deref());
    if !is_package_mode(&input) {
        eprintln!(
            "nexa: `nexa clean` requires a package (no `nexa.toml` found near `{}`)",
            input.display()
        );
        return ExitCode::from(2);
    }
    let project = match Project::load(&input, &opts.features, opts.all_features) {
        Ok(p) => p,
        Err(e) => return report_build_error(&e, opts.diag_format),
    };
    let target_root = project.target_root();
    let mut cleaned_any = false;
    if target_root.exists() {
        if let Err(e) = fs::remove_dir_all(&target_root) {
            eprintln!("nexa: cannot remove `{}`: {e}", target_root.display());
            return ExitCode::from(2);
        }
        eprintln!("removed {}", target_root.display());
        cleaned_any = true;
    }
    match repair_cli::clean_workspace_partial(project.root_dir()) {
        Ok(true) => {
            eprintln!(
                "removed {}",
                project.root_dir().join(".nexa/partial").display()
            );
            cleaned_any = true;
        }
        Ok(false) => {}
        Err(e) => {
            eprintln!("nexa: cannot remove partial directory: {}", e.message);
            return ExitCode::from(2);
        }
    }
    if !cleaned_any {
        eprintln!("nothing to clean ({})", target_root.display());
    }
    if opts.all_clean {
        let cache = nexa_build::cas::Cas::discover();
        match cache.clear() {
            Ok(()) => eprintln!("cleared build cache at {}", cache.paths().root.display()),
            Err(e) => {
                eprintln!("nexa: cannot clear build cache: {}", e.message);
                return ExitCode::from(2);
            }
        }
    }
    ExitCode::SUCCESS
}

fn cmd_doctor(opts: &GlobalOpts) -> ExitCode {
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
    let report = doctor(opts.cc.as_deref(), &target);
    for check in &report.checks {
        let mark = if check.ok { "ok" } else { "FAIL" };
        println!("[{mark}] {} — {}", check.name, check.detail);
        if let Some(source) = (!check.source.is_empty()).then_some(&check.source) {
            println!("       source: {source}");
        }
        if let Some(hint) = &check.hint {
            println!("       hint: {hint}");
        }
    }
    if report.all_ok() {
        eprintln!("doctor: all checks passed");
        ExitCode::SUCCESS
    } else {
        eprintln!("doctor: one or more checks failed");
        ExitCode::from(1)
    }
}

// ---------------------------------------------------------------------------
// help
// ---------------------------------------------------------------------------

/// SVG output of a preview run: always a document (error placeholder on
/// structural failure), plus the failure message if any. `fatal` distinguishes
/// a real projection failure (root exists but 9C/9D/SVG failed) from an
/// evaluation that stopped early (no root — 10B error-visualization contract:
/// diagnostics carry the failure, the exit code stays success).
struct SvgPreviewOutput {
    body: String,
    error: Option<String>,
    fatal: bool,
}

fn render_preview_svg(
    device_spec: &str,
    theme: &str,
    bounds: bool,
    artifact: &nexa_preview::engine::PreviewArtifact,
) -> SvgPreviewOutput {
    use nexa_preview::svg::{self, SvgPipelineConfig};
    let viewport = match svg::parse_viewport(device_spec) {
        Ok(v) => v,
        Err(e) => {
            let message = e.to_string();
            let body = svg::error_document(&message, &artifact.provenance, 360, 640);
            return SvgPreviewOutput {
                body,
                error: Some(message),
                fatal: true,
            };
        }
    };
    let config = SvgPipelineConfig {
        viewport,
        theme: theme.to_string(),
        bounds,
        badge: true,
    };
    let Some(root) = &artifact.root else {
        // Evaluation stopped early (limit/error): the diagnostics artifact
        // carries the failure (PREVIEW_ARCHITECTURE §4.4 error visualization);
        // the SVG shows the visible placeholder without failing the run.
        let message = "no committed UI tree (evaluation produced no root)".to_string();
        let body = svg::error_document(
            &message,
            &artifact.provenance,
            config.viewport.width_dp,
            config.viewport.height_dp,
        );
        return SvgPreviewOutput {
            body,
            error: Some(message),
            fatal: false,
        };
    };
    // The embedded envelope is complete for THIS artifact: SVG device/scene/
    // display-list/text-metrics identities via exact observability
    // (PREVIEW_ARCHITECTURE §6.3; no duplicated version literals).
    let mut provenance = artifact.provenance.clone();
    provenance.viewport_width = config.viewport.width_dp as u32;
    provenance.viewport_height = config.viewport.height_dp as u32;
    provenance.dir = "ltr".to_string();
    provenance.engine_versions.push((
        "svg_schema".to_string(),
        nexa_preview::svg::SVG_PREVIEW_SCHEMA.to_string(),
    ));
    provenance
        .engine_versions
        .push(("text_metrics".to_string(), svg::preview_metrics_id()));
    provenance
        .engine_versions
        .push(("svg_theme".to_string(), theme.to_string()));
    provenance
        .engine_versions
        .push(("svg_bounds".to_string(), bounds.to_string()));
    provenance.simulated_aspects.push(
        "svg-text-approximation: viewer-font substitution at 9E shaped positions; no glyph outlines"
            .to_string(),
    );
    match svg::render_svg(root, &config, None, &provenance) {
        Ok(body) => SvgPreviewOutput {
            body,
            error: None,
            fatal: false,
        },
        Err(e) => {
            let message = e.to_string();
            let body = svg::error_document(
                &message,
                &provenance,
                config.viewport.width_dp,
                config.viewport.height_dp,
            );
            SvgPreviewOutput {
                body,
                error: Some(message),
                fatal: true,
            }
        }
    }
}

/// Shared `preview`/`screenshot` evaluation: compile the source, render the
/// committed UI state, dispatch events/ticks, return the final artifact.
/// Both commands run the identical evaluation semantics (exit codes: `2`
/// usage/I-O, `1` source/preview failure — PREVIEW_ARCHITECTURE §5.2 CLI.md
/// conventions).
fn evaluate_preview(
    input: &std::path::Path,
    opts: &GlobalOpts,
    cmd_name: &str,
) -> Result<nexa_preview::engine::PreviewArtifact, ExitCode> {
    use nexa_preview::engine::{PreviewConfig, PreviewSession};
    use nexa_preview::fixtures::StateFixture;
    use nexa_preview::mocks::{MockManifest, MockRegistry};

    let Some(component) = opts.preview_component.clone() else {
        eprintln!("nexa: {cmd_name} requires `--component <name>`");
        return Err(ExitCode::from(2));
    };
    let source = match std::fs::read_to_string(input) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("nexa: {}: {e}", input.display());
            return Err(ExitCode::from(1));
        }
    };
    let load_json = |path: &std::path::Path| -> Result<nexa_http::Value, String> {
        let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
        nexa_http::Value::parse(&text).map_err(|e| format!("{}: {e}", path.display()))
    };

    let mut root_props: Vec<(String, nexa_http::Value)> = Vec::new();
    if let Some(path) = &opts.preview_props {
        match load_json(path) {
            Ok(nexa_http::Value::Object(map)) => {
                root_props = map.into_iter().collect();
            }
            Ok(_) => {
                eprintln!("nexa: {}: props must be a JSON object", path.display());
                return Err(ExitCode::from(1));
            }
            Err(e) => {
                eprintln!("nexa: {e}");
                return Err(ExitCode::from(1));
            }
        }
    }
    let mut fixture = None;
    if let Some(path) = &opts.preview_fixture {
        match std::fs::read_to_string(path) {
            Ok(text) => match StateFixture::parse(path.display().to_string(), &text) {
                Ok(f) => fixture = Some(f),
                Err(d) => {
                    eprintln!("nexa: {}: {}", path.display(), d.message);
                    return Err(ExitCode::from(1));
                }
            },
            Err(e) => {
                eprintln!("nexa: {}: {e}", path.display());
                return Err(ExitCode::from(1));
            }
        }
    }
    let mut mocks = MockRegistry::deny_all();
    if let Some(path) = &opts.preview_mocks {
        match std::fs::read_to_string(path) {
            Ok(text) => match MockManifest::parse(path.display().to_string(), &text) {
                Ok(m) => mocks = MockRegistry::from_manifest(&m),
                Err(d) => {
                    eprintln!("nexa: {}: {}", path.display(), d.message);
                    return Err(ExitCode::from(1));
                }
            },
            Err(e) => {
                eprintln!("nexa: {}: {e}", path.display());
                return Err(ExitCode::from(1));
            }
        }
    }

    let config = PreviewConfig {
        root_component: component.clone(),
        root_props,
        fixture,
        mocks,
        viewport: opts.preview_viewport,
        ..PreviewConfig::default()
    };
    let mut used_partial_isolation = false;
    let mut session = match PreviewSession::compile(&source, config.clone()) {
        Ok(s) => s,
        Err(diagnostics) => {
            if opts.allow_partial {
                match repair_cli::isolate_partial_preview_component(input, &source, &component) {
                    Ok((clean_src, report)) => {
                        used_partial_isolation = true;
                        eprintln!(
                            "nexa preview --allow-partial: build_state={} (release_eligible: {}, incomplete: true, badge: {})",
                            report.build_state.build_state.as_str(),
                            report.build_state.release_eligible,
                            report
                                .build_state
                                .preview_badge
                                .as_deref()
                                .unwrap_or("STATIC ANALYSIS")
                        );
                        for o in &report.outcomes {
                            if !o.previewable {
                                if o.skipped_due_to.is_empty() {
                                    eprintln!("  excluded failed component: {}", o.component);
                                } else {
                                    eprintln!(
                                        "  excluded component: {} (skipped_due_to: [{}])",
                                        o.component,
                                        o.skipped_due_to.join(", ")
                                    );
                                }
                            }
                        }
                        match PreviewSession::compile(&clean_src, config) {
                            Ok(s) => s,
                            Err(d2) => {
                                for d in &d2 {
                                    eprintln!("nexa: {}: {}", d.kind.error_name(), d.message);
                                }
                                return Err(ExitCode::from(1));
                            }
                        }
                    }
                    Err(boxed_err) => {
                        let repair_cli::PartialPreviewIsolationFailure {
                            report,
                            diagnostics: iso_diags,
                            sources: iso_sources,
                        } = *boxed_err;
                        emit_diagnostics(&iso_diags, &iso_sources, opts.diag_format);
                        for o in &report.outcomes {
                            if !o.skipped_due_to.is_empty() {
                                eprintln!(
                                    "nexa preview --allow-partial: component `{}` skipped_due_to: [{}]",
                                    o.component,
                                    o.skipped_due_to.join(", ")
                                );
                            }
                        }
                        eprintln!(
                            "build_state: {} (release_eligible: false; root preview unavailable)",
                            report.build_state.build_state.as_str()
                        );
                        return Err(ExitCode::from(1));
                    }
                }
            } else {
                for d in &diagnostics {
                    eprintln!("nexa: {}: {}", d.kind.error_name(), d.message);
                }
                return Err(ExitCode::from(1));
            }
        }
    };
    let mut artifact = session.render(opts.preview_ticks);
    for spec in &opts.preview_events {
        let (kind, path) = spec.split_once('@').unwrap_or((spec.as_str(), ""));
        let mut target = nexa_ui::Context::root();
        for seg in path.split(',').filter(|s| !s.is_empty()) {
            let (slot, key) = match seg.split_once(':') {
                Some(p) => p,
                None => (seg, "-"),
            };
            let slot: u64 = match slot.parse() {
                Ok(s) => s,
                Err(_) => {
                    eprintln!("nexa: invalid `--event` slot `{slot}`");
                    return Err(ExitCode::from(2));
                }
            };
            // Key ::= `i<idx>` (loop counter) | `n<int>` (from_i64) |
            // `s<text>` (from_str) | `-` (none).
            let key = if key == "-" {
                nexa_ui::Key::none()
            } else if let Some(idx) = key.strip_prefix('i') {
                match idx.parse::<u64>() {
                    Ok(k) => nexa_ui::Key::index(k),
                    Err(_) => {
                        eprintln!("nexa: invalid `--event` key `{key}`");
                        return Err(ExitCode::from(2));
                    }
                }
            } else if let Some(n) = key.strip_prefix('n') {
                match n.parse::<i64>() {
                    Ok(k) => nexa_ui::Key::from_i64(k),
                    Err(_) => {
                        eprintln!("nexa: invalid `--event` key `{key}`");
                        return Err(ExitCode::from(2));
                    }
                }
            } else if let Some(text) = key.strip_prefix('s') {
                nexa_ui::Key::from_str(text)
            } else {
                eprintln!("nexa: invalid `--event` key `{key}` (expected i<idx>|n<int>|s<text>|-)");
                return Err(ExitCode::from(2));
            };
            target = target.child(slot, key);
        }
        artifact = session.dispatch_event(target, kind, "[]");
    }
    if used_partial_isolation {
        artifact.provenance.incomplete = true;
    }
    Ok(artifact)
}

/// Resolves the screenshot viewport from `--size WxH` and/or `--device
/// <preset|WxH>`: both must agree when both are given (silent precedence is
/// non-deterministic UX); neither defaults to `phone` (consistent with
/// `nexa preview`). Invalid values are rejected — never coerced.
fn resolve_screenshot_device(opts: &GlobalOpts) -> Result<String, String> {
    use nexa_preview::svg;
    let size_spec = match &opts.screenshot_size {
        Some(raw) => {
            if !raw.contains('x') {
                return Err(format!(
                    "invalid `--size` `{raw}` (expected WIDTHxHEIGHT in dp)"
                ));
            }
            Some((
                raw.clone(),
                svg::parse_viewport(raw).map_err(|e| e.to_string())?,
            ))
        }
        None => None,
    };
    let device_spec = match &opts.preview_device {
        Some(raw) => Some((
            raw.clone(),
            svg::parse_viewport(raw).map_err(|e| e.to_string())?,
        )),
        None => None,
    };
    match (size_spec, device_spec) {
        (None, None) => Ok("phone".to_string()),
        (Some((raw, _)), None) | (None, Some((raw, _))) => Ok(raw),
        (Some((sraw, sv)), Some((draw, dv))) => {
            if sv == dv {
                Ok(sraw)
            } else {
                Err(format!(
                    "`--size {sraw}` and `--device {draw}` specify different sizes"
                ))
            }
        }
    }
}

/// Lexically normalizes `.`/`..` (no filesystem access). `None` = escapes
/// above the filesystem root.
fn lex_normalize(path: &Path) -> Option<PathBuf> {
    use std::path::Component;
    let mut out = PathBuf::new();
    for c in path.components() {
        match c {
            Component::Prefix(p) => out.push(p.as_os_str()),
            Component::RootDir => out.push("/"),
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() {
                    return None;
                }
            }
            Component::Normal(n) => out.push(n),
        }
    }
    Some(out)
}

/// Screenshot output-path validation (PREVIEW_ARCHITECTURE §7 W4 must-not:
/// "accept unbounded sizes/paths"). Rules — the path must:
/// 1. have a non-empty file name (no trailing separator, `.`, `..`, empty);
/// 2. not exist as a non-regular file (directories, devices, fifos);
/// 3. resolve lexically inside the invocation working directory tree;
/// 4. resolve (after `create_dir_all`) *canonically* inside the working
///    directory — symlink escapes are rejected.
fn validate_screenshot_output(path: &Path) -> Result<(), String> {
    let raw = path.as_os_str().to_string_lossy();
    if raw.is_empty() {
        return Err("empty output path".to_string());
    }
    if raw.ends_with('/') || raw.ends_with('\\') {
        return Err("output path must name a file (trailing separator)".to_string());
    }
    match path.file_name() {
        Some(n) if !n.is_empty() => {}
        _ => return Err("output path must name a file".to_string()),
    }
    if path.exists() && !path.is_file() {
        return Err("output path exists and is not a regular file".to_string());
    }
    let cwd =
        std::env::current_dir().map_err(|e| format!("cannot resolve working directory: {e}"))?;
    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else {
        cwd.join(path)
    };
    let norm_abs =
        lex_normalize(&abs).ok_or_else(|| "output path escapes the filesystem root".to_string())?;
    let norm_cwd =
        lex_normalize(&cwd).ok_or_else(|| "cannot normalize working directory".to_string())?;
    if !norm_abs.starts_with(&norm_cwd) {
        return Err("output path must stay inside the working directory".to_string());
    }
    let parent = abs.parent().unwrap_or(&cwd).to_path_buf();
    std::fs::create_dir_all(&parent)
        .map_err(|e| format!("cannot create output directory {}: {e}", parent.display()))?;
    let canon_parent = parent
        .canonicalize()
        .map_err(|e| format!("cannot resolve output directory: {e}"))?;
    let canon_cwd = cwd
        .canonicalize()
        .map_err(|e| format!("cannot resolve working directory: {e}"))?;
    if !canon_parent.starts_with(&canon_cwd) {
        return Err("output path escapes the working directory via a symlink".to_string());
    }
    Ok(())
}

/// `nexa screenshot` (Workstream 4) — deterministic SVG screenshot of the
/// committed UI state, reusing the 10C SVG pipeline (identical evaluation,
/// 9C/9D/9E projection, provenance + `SIMULATED PREVIEW` badge). This is a
/// simulated vector preview, never a pixel-perfect native screenshot
/// (docs/ui/SVG_PREVIEW.md §5).
fn cmd_screenshot(input: &std::path::Path, opts: &GlobalOpts) -> ExitCode {
    // (1) Format. PNG rasterization is not implemented: a faithful raster
    // needs a font/pixel rasterizer (no new external deps; the native pixel
    // renderer is out of scope) and a normative raster representation is the
    // OPEN question OQ-PRV-01 (PREVIEW_ARCHITECTURE §8) which must not be
    // resolved here. SVG-as-screenshot is the settled embedding.
    match opts.screenshot_format.as_str() {
        "svg" => {}
        "png" => {
            eprintln!(
                "nexa: PNG screenshots are not implemented (documented limitation:                  honest rasterization needs a pixel/font rasterizer and a normative                  raster representation is OPEN question OQ-PRV-01; see                  docs/ui/SVG_PREVIEW.md). Use `--format svg`."
            );
            return ExitCode::from(2);
        }
        other => {
            eprintln!("nexa: invalid `--format` `{other}` (expected svg|png)");
            return ExitCode::from(2);
        }
    }
    // (2) Theme (built-in only until OQ-GFX-02).
    if !nexa_preview::svg::theme_exists(&opts.preview_theme) {
        eprintln!("nexa: unknown built-in theme `{}`", opts.preview_theme);
        return ExitCode::from(2);
    }
    // (3) Dimensions: `--size WxH` and/or `--device <preset|WxH>`, bounded
    // and validated (reject invalid/zero/overflow — §7 W4).
    let device = match resolve_screenshot_device(opts) {
        Ok(d) => d,
        Err(message) => {
            eprintln!("nexa: {message}");
            return ExitCode::from(2);
        }
    };
    // (4) Output path: bounded and validated before any evaluation work.
    let out = opts.output.clone().unwrap_or_else(|| {
        let name = input
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "screenshot".to_string());
        PathBuf::from(format!("{name}.screenshot.svg"))
    });
    if let Err(message) = validate_screenshot_output(&out) {
        eprintln!("nexa: {}: {message}", out.display());
        return ExitCode::from(2);
    }
    // (5) Evaluate exactly like `nexa preview` (same semantics, same exit
    // codes), then project through the 10C SVG pipeline.
    let artifact = match evaluate_preview(input, opts, "screenshot") {
        Ok(a) => a,
        Err(code) => return code,
    };
    let svg_result =
        render_preview_svg(&device, &opts.preview_theme, opts.preview_bounds, &artifact);
    if let Err(e) = std::fs::write(&out, &svg_result.body) {
        eprintln!("nexa: {}: {e}", out.display());
        return ExitCode::from(2);
    }
    if let Some(message) = &svg_result.error {
        // The artifact always carries the visible placeholder; only a real
        // projection failure of an existing tree fails the command.
        eprintln!("nexa: screenshot: {message}");
        if svg_result.fatal {
            return ExitCode::from(1);
        }
    }
    ExitCode::SUCCESS
}

/// `nexa preview` — drive the deterministic TUI preview evaluator and write
/// its artifacts (PREVIEW_ARCHITECTURE §5/§7). stdout stays empty; the frame,
/// provenance, inspector snapshot, and diagnostics land in the output
/// directory.
fn cmd_preview(input: &std::path::Path, opts: &GlobalOpts) -> ExitCode {
    // Usage-level validation of SVG projection options (invalid values are
    // rejected, never silently coerced — PREVIEW_ARCHITECTURE §7).
    if opts.preview_port.is_some() && !opts.preview_web_serve {
        eprintln!("nexa: `--port` requires `--web-serve`");
        return ExitCode::from(2);
    }
    let device = opts.preview_device.as_deref().unwrap_or("phone");
    if let Err(e) = nexa_preview::svg::parse_viewport(device) {
        eprintln!("nexa: {e}");
        return ExitCode::from(2);
    }
    if !nexa_preview::svg::theme_exists(&opts.preview_theme) {
        eprintln!("nexa: unknown built-in theme `{}`", opts.preview_theme);
        return ExitCode::from(2);
    }
    let artifact = match evaluate_preview(input, opts, "preview") {
        Ok(a) => a,
        Err(code) => return code,
    };
    let out_dir = opts
        .output
        .clone()
        .unwrap_or_else(|| PathBuf::from(format!("{}.preview", input.display())));
    if let Err(e) = std::fs::create_dir_all(&out_dir) {
        eprintln!("nexa: {}: {e}", out_dir.display());
        return ExitCode::from(1);
    }
    let write = |name: &str, body: String| -> std::io::Result<()> {
        std::fs::write(out_dir.join(name), body)
    };
    let provenance = artifact.provenance.to_json_string();
    let inspector = artifact.inspector.to_json_string();
    let diagnostics = nexa_http::Value::Array(
        artifact
            .diagnostics
            .iter()
            .map(nexa_preview::errors::PreviewDiagnostic::to_value)
            .collect(),
    )
    .to_json_string();
    // SVG preview projection (Workstream 3): the same committed UI state,
    // 9C layout, 9D scene/display list and 9E shaped text, deterministically
    // projected to SVG (docs/ui/SVG_PREVIEW.md).
    let svg_result =
        render_preview_svg(device, &opts.preview_theme, opts.preview_bounds, &artifact);
    let result = (|| {
        write("frame.txt", artifact.frame.clone())?;
        write("provenance.json", provenance)?;
        write("inspector.json", inspector)?;
        write("diagnostics.json", diagnostics)?;
        write("preview.svg", svg_result.body.clone())?;
        std::io::Result::Ok(())
    })();
    if let Err(e) = result {
        eprintln!("nexa: {}: {e}", out_dir.display());
        return ExitCode::from(1);
    }
    // Web viewer (Workstream 5, PREVIEW_ARCHITECTURE §5.4): deterministic
    // bundle documents and/or the local token-gated server.
    if opts.preview_web || opts.preview_web_serve {
        use nexa_preview::web::{ViewerBundle, ViewerInput, ViewerServer, render_bundle};
        if let Some(message) = &svg_result.error {
            eprintln!("nexa: web viewer: {message}");
            if svg_result.fatal {
                return ExitCode::from(1);
            }
        }
        let viewport = match nexa_preview::svg::parse_viewport(device) {
            Ok(v) => v,
            Err(e) => {
                eprintln!("nexa: {e}");
                return ExitCode::from(2);
            }
        };
        let bundle = match render_bundle(&ViewerInput {
            artifact: &artifact,
            svg: &svg_result.body,
            viewport,
            theme: &opts.preview_theme,
            bounds: opts.preview_bounds,
        }) {
            Ok(b) => b,
            Err(e) => {
                eprintln!("nexa: web viewer: {e}");
                return ExitCode::from(1);
            }
        };
        if opts.preview_web {
            let write_doc = |name: &str| -> std::io::Result<()> {
                std::fs::write(out_dir.join(name), bundle.document(name).unwrap_or(""))
            };
            let result = (|| {
                for (name, _) in ViewerBundle::NAMES {
                    write_doc(name)?;
                }
                std::io::Result::Ok(())
            })();
            if let Err(e) = result {
                eprintln!("nexa: {}: {e}", out_dir.display());
                return ExitCode::from(1);
            }
        }
        if opts.preview_web_serve {
            let server = match ViewerServer::bind(bundle, opts.preview_port.unwrap_or(0)) {
                Ok(s) => s,
                Err(e) => {
                    eprintln!("nexa: web viewer: {e}");
                    return ExitCode::from(1);
                }
            };
            // §5.4: the CSPRNG per-session token is printed by the CLI.
            eprintln!(
                "nexa: web viewer: http://{}/?token={} (read-only; Ctrl-C to stop)",
                server.addr(),
                server.token()
            );
            if let Err(e) = server.serve_forever() {
                eprintln!("nexa: web viewer: {e}");
                return ExitCode::from(1);
            }
            return ExitCode::SUCCESS;
        }
    }
    if let Some(message) = &svg_result.error {
        // preview.svg always carries the visible error placeholder; only a
        // real projection failure of an existing tree changes the exit code.
        eprintln!("nexa: svg preview: {message}");
        if svg_result.fatal {
            return ExitCode::from(1);
        }
    }
    // Simulation diagnostics are part of the artifact (error visualization);
    // only real failures change the exit code.
    let _ = &artifact;
    if opts.diag_format == DiagFormat::Json {
        for d in &artifact.diagnostics {
            eprintln!("{}", d.to_value().to_json_string());
        }
    }
    ExitCode::SUCCESS
}

/// `nexa agent serve [--root <dir>] [--allow-writes] [--offline]` — start the
/// read-only JSON-RPC 2.0 Agent API server over stdin/stdout NDJSON
/// (`AGENT_API.md` §2.1). Logs go strictly to stderr; stdout carries only
/// canonical JSON-RPC 2.0 responses; no TCP socket is bound.
fn cmd_agent(args: &[String]) -> ExitCode {
    if args.is_empty() || matches!(args[0].as_str(), "-h" | "--help" | "help") {
        eprintln!(
            "USAGE:\n  nexa agent serve [--root <dir>] [--allow-writes] [--offline]\n\nOPTIONS:\n  --root <dir>      Workspace root directory (default: current directory)\n  --allow-writes    Enable ADR-0009/ADR-0034-gated write/refactor/patch/rollback operations\n  --offline         Force offline operation (default: enabled)\n  -h, --help        Show this help message"
        );
        return if args.is_empty() {
            ExitCode::from(2)
        } else {
            ExitCode::SUCCESS
        };
    }
    if args[0] != "serve" {
        eprintln!(
            "nexa: unknown `agent` subcommand `{}` (expected `serve`)",
            args[0]
        );
        return ExitCode::from(2);
    }
    let mut root: Option<PathBuf> = None;
    let mut allow_writes = false;
    let mut offline = true;
    let mut i = 1usize;
    while i < args.len() {
        let arg = args[i].as_str();
        if arg == "-h" || arg == "--help" {
            eprintln!("USAGE:\n  nexa agent serve [--root <dir>] [--allow-writes] [--offline]");
            return ExitCode::SUCCESS;
        } else if arg == "--allow-writes" {
            allow_writes = true;
            i += 1;
        } else if arg == "--offline" {
            offline = true;
            i += 1;
        } else if arg == "--root" {
            let Some(val) = args.get(i + 1) else {
                eprintln!("nexa: `--root` requires a directory path");
                return ExitCode::from(2);
            };
            root = Some(PathBuf::from(val));
            i += 2;
        } else if let Some(val) = arg.strip_prefix("--root=") {
            if val.is_empty() {
                eprintln!("nexa: `--root` requires a directory path");
                return ExitCode::from(2);
            }
            root = Some(PathBuf::from(val));
            i += 1;
        } else {
            eprintln!("nexa: unknown option `{arg}` for `nexa agent serve`");
            return ExitCode::from(2);
        }
    }

    let workspace_root = match root {
        Some(p) => p,
        None => match env::current_dir() {
            Ok(cwd) => cwd,
            Err(e) => {
                eprintln!("nexa: cannot determine current directory: {e}");
                return ExitCode::from(1);
            }
        },
    };
    let config = nexa_agent::ServerConfig {
        workspace_root,
        allow_writes,
        offline,
    };
    let mut server = match nexa_agent::AgentServer::new(config) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("nexa: agent serve: {e}");
            return ExitCode::from(2);
        }
    };
    eprintln!(
        "nexa agent serve: listening on stdio JSON-RPC 2.0 (mode={}, root={})",
        if allow_writes {
            "write_enabled"
        } else {
            "read_only"
        },
        server.boundary().root().display()
    );
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    let mut reader = stdin.lock();
    let mut writer = stdout.lock();
    if let Err(e) = server.serve_streams(&mut reader, &mut writer) {
        eprintln!("nexa: agent serve io error: {e}");
        return ExitCode::from(1);
    }
    ExitCode::SUCCESS
}

/// `nexa lsp [--root <dir>] [--no-formatting] [--surface compact|pro|mixed]` —
/// start the LSP 3.17/3.18 JSON-RPC 2.0 language server strictly over stdio
/// (`LSP_DEBUGGER_PROFILER.md §3.1`, `ADR-0045`). Never binds a TCP socket.
fn cmd_lsp(args: &[String]) -> ExitCode {
    let mut root: Option<PathBuf> = None;
    let mut enable_formatting = true;
    let mut surface: Option<Surface> = None;
    let mut i = 0usize;
    while i < args.len() {
        let arg = args[i].as_str();
        if arg == "-h" || arg == "--help" || arg == "help" {
            eprintln!(
                "USAGE:\n  nexa lsp [--root <dir>] [--no-formatting] [--surface compact|pro|mixed]\n\nOPTIONS:\n  --root <dir>                  Workspace root directory (default: current directory)\n  --no-formatting               Disable trivia-preserving formatting (advertises documentFormattingProvider: false)\n  --surface <compact|pro|mixed> Override surface syntax detection\n  -h, --help                    Show this help message"
            );
            return ExitCode::SUCCESS;
        } else if arg == "--no-formatting" {
            enable_formatting = false;
            i += 1;
        } else if arg == "--root" {
            let Some(val) = args.get(i + 1) else {
                eprintln!("nexa: `--root` requires a directory path");
                return ExitCode::from(2);
            };
            root = Some(PathBuf::from(val));
            i += 2;
        } else if let Some(val) = arg.strip_prefix("--root=") {
            if val.is_empty() {
                eprintln!("nexa: `--root` requires a directory path");
                return ExitCode::from(2);
            }
            root = Some(PathBuf::from(val));
            i += 1;
        } else if arg == "--surface" {
            let Some(val) = args.get(i + 1) else {
                eprintln!("nexa: `--surface` requires compact|pro|mixed");
                return ExitCode::from(2);
            };
            surface = match val.as_str() {
                "compact" => Some(Surface::Compact),
                "pro" => Some(Surface::Pro),
                "mixed" => Some(Surface::Mixed),
                other => {
                    eprintln!("nexa: invalid `--surface` `{other}` (expected compact|pro|mixed)");
                    return ExitCode::from(2);
                }
            };
            i += 2;
        } else {
            eprintln!("nexa: unknown option `{arg}` for `nexa lsp`");
            return ExitCode::from(2);
        }
    }

    let root_dir = match root {
        Some(p) => p,
        None => match env::current_dir() {
            Ok(cwd) => cwd,
            Err(e) => {
                eprintln!("nexa: cannot determine current directory: {e}");
                return ExitCode::from(1);
            }
        },
    };
    let config = nexa_lsp::ServerConfig {
        root_dir,
        enable_formatting,
        surface,
    };
    match nexa_lsp::run_stdio_server(config) {
        Ok(nexa_lsp::ServerExitCode::Clean) => ExitCode::SUCCESS,
        Ok(nexa_lsp::ServerExitCode::Abnormal) => ExitCode::from(1),
        Err(e) => {
            eprintln!("nexa: lsp stdio error: {e}");
            ExitCode::from(1)
        }
    }
}

fn print_help() {
    eprintln!(
        "nexa {}\n\nUSAGE:\n  nexa new <dir> [--template cli|lib] [--surface compact|pro]\n  nexa init [dir]\n  nexa check [path] [--diagnostic-format text|json]\n  nexa build [path] [OPTIONS]\n  nexa run [path] [OPTIONS] [-- <args...>]\n  nexa test [path] [OPTIONS]\n  nexa fmt [--surface compact|pro|mixed] [--check|--stdout] <file.nx>\n  nexa clean [path] [--all]\n  nexa doctor [--cc <path>] [--target <triple>]\n  nexa targets\n  nexa nidl check|gen|compat <args...>   (see `nexa help interop`)\n  nexa bindgen c-header <header.h> --package <ns:name@ver> [--out <f>]\n  nexa adapter validate|list|compat <path> [--verify|--target-nexa <ver>|--framework-ver <v>|--require-verified|--registry-json|--json]
  nexa fetch [--locked|--offline|--frozen] [--target triple] [--registry alias=file://...] [--json] [path]
  nexa update [pkg] [--dry-run] [--minimal-versions] [--allow-recent] [--deny-yanked] [--registry alias=file://...] [--json] [path]
  nexa vendor [--out dir] [--locked|--offline|--frozen] [--target triple] [--registry alias=file://...] [--json] [path]
  nexa audit [--deps|--unsafe|--licenses|--permissions|--plugins] [--deny-vulnerable] [--registry alias=file://...] [--json] [path]
  nexa plugin list|info|verify|trust|revoke [args] [--json] (optional --features plugins; default fails closed E0846)
  nexa query <deps|targets|symbols> [--features a,b] [--all-features] [--target triple] [--path file] [--registry alias=file://...] [--json] [path]
  nexa compat check|manifest [path] [--target-edition <ed>] [--target-compiler <ver>] [--target <triple>] [--adapters <dir>] [--registry alias=file://...] [--emit-manifest] [--json]
  nexa migrate [path] --check|--dry-run|--apply [--approve] [--to-edition <ed>] [--target <triple>] [--json] | rollback <tx_id> [path] [--json]\n  nexa tokens <file.nx>\n  nexa parse [--surface compact|pro|mixed] <file.nx>\n  nexa preview <file.nx> --component <name> [--allow-partial] [OPTIONS] (deterministic TUI preview)
  nexa screenshot <file.nx> --component <name> [OPTIONS] (deterministic SVG screenshot)\n  nexa repair status|diff|apply|rollback|audit [OPTIONS] (NACR Stage E audit, snapshots, verified rollback)\n  nexa agent serve [--root <dir>] [--allow-writes] [--offline] (JSON-RPC 2.0 over stdio; read-only default, ADR-0009/0034 write-gated with --allow-writes)\n  nexa lsp [--root <dir>] [--no-formatting] [--surface compact|pro|mixed] (LSP 3.17/3.18 over stdio; no TCP)\n  nexa debug --status [--json] (Stage D1 debugger capability status; DAP not implemented -> E0847)\n  nexa profile --build|cpu|heap|ui [OPTIONS] (Stage P1 honest build telemetry & Linux perf CPU profiling)\n\nWithout a path, commands operate on the package in the current directory.\nA positional source file keeps single-file mode (e.g. `nexa build main.nx`).\n\nBUILD/TEST OPTIONS:\n  -o, --output <path>               Output artifact path\n  --emit <kind>                     bin (default) | obj | staticlib | dylib | hir | mir | c\n  --emit-meta <path>                Write deterministic artifact metadata JSON\n  --debug-map <path>                Write deterministic nexa.debug.map/v1 JSON\n  --timings <path>                  Write host-specific nexa.profile.build/v1 JSON timings\n  --release                         Release profile (-O2, no debug info)\n  --profile <dev|release>           Select a build profile\n  --opt-level <0|1|2>               Override optimization level\n  --overflow <checked|wrap>         Integer overflow mode (default: checked)\n  --sanitize <address,undefined>    Enable ASan/UBSan runtime checks\n  --strip                           Strip symbols from executables/shared libraries\n  --no-line-directives              Omit `#line` directives in emitted C11\n  --target <triple>                 Target triple (see `nexa targets`)\n  --cc <path>                       Explicit C11 compiler (overrides NEXA_CC / CC / PATH)\n  --link-arg <arg>                  Forward an extra argument to the linker\n  --surface <compact|pro|mixed>     Input surface syntax\n  --features <a,b>                  Enable root package features\n  --all-features                    Enable all root package features\n  --locked                          Refuse to update nexa.lock\n  --no-cache                        Bypass the content-addressed build cache\n  --lib / --bin <name>              Select a library/binary target\n  --filter <pattern>                Select tests whose name contains <pattern>\n  --no-reproducible                 Disable reproducible-build mode\n  --source-date-epoch <n>           Override SOURCE_DATE_EPOCH\n  --diagnostic-format <text|json>   Diagnostic output format\n\nFMT OPTIONS:\n  --check                           Exit 1 if the file is not formatted\n  --stdout                          Print formatted source instead of writing in place\n\nPREVIEW OPTIONS:\n  --component <name>                Root component to preview (required)\n  --props <path.json>               Root props as a JSON object (STATE_MODEL §16 codec)\n  --fixture <path.json>             State fixture (nexa.ui.state-fixture/v1)\n  --mocks <path.json>               Mock manifest (nexa.preview.mocks/v1; deny-by-default)\n  --event <kind@slot:key,...>       Dispatch one event (repeatable)\n  --ticks <n>                       Frame ticks after the initial render (default 1)\n  --viewport <WxH>                  TUI viewport in cells (default 80x24)
  --device <preset|WxH>             SVG device preset (phone-small|phone|tablet|
                                    desktop) or WIDTHxHEIGHT dp (default phone)
  --theme <id>                      SVG built-in theme (nexa-light|nexa-dark|
                                    nexa-high-contrast-light|nexa-high-contrast-dark)
  --bounds                          SVG layout-visualization overlays
  --size <WxH>                      Screenshot size in dp (screenshot only;
                                    must agree with --device when both given)
  --format <svg|png>                Screenshot format (default svg; png is not
                                    implemented - see docs/ui/SVG_PREVIEW.md)
  --web                             Also write the Web viewer bundle
                                    (viewer.html, viewer.json, frame.svg,
                                    style.css) into the artifact directory
  --web-serve                       Serve the viewer on 127.0.0.1 with a
                                    per-session token (PREVIEW_ARCHITECTURE
                                    §5.4); prints the tokenized URL on stderr
  --port <n>                        Port for --web-serve / studio --serve (default
                                    0 = ephemeral)

STUDIO OPTIONS (nexa studio <file.nx> --component <name> [PREVIEW OPTIONS]):
  --serve                           Serve the Studio shell on 127.0.0.1 with a
                                    per-session token (same boundary as --web-serve)
  --manifest <path>                 Package manifest for the project explorer
                                    (default: nexa.toml beside the source file)\n  -o, --output <dir>                Artifact directory (frame.txt, provenance.json,\n                                    inspector.json, diagnostics.json)",
        env!("CARGO_PKG_VERSION")
    );
}

// Silence unused-import warnings for items used only in file_mode/other arms.
const _: () = {
    let _ = codes::E0802;
    let _ = TargetKind::Bin;
    let _ = cache_key;
};
