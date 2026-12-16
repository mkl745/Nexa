//! C toolchain discovery (via `PATH` and standard environment variables — never
//! hardcoded machine paths) and native artifact compilation / archiving / strip.

use std::env;
use std::path::{Path, PathBuf};
use std::process::Command;

use nexa_mir::OptLevel;

use crate::target::{TargetArch, TargetEnv, TargetOs, TargetSpec};
use crate::{ArtifactKind, CodegenOptions, Sanitizer};

/// Detected C compiler flavor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CompilerKind {
    /// GNU Compiler Collection (`gcc`).
    Gcc,
    /// LLVM Clang (`clang`).
    Clang,
    /// Unrecognized POSIX `cc`.
    Unknown,
}

/// Discovered native C toolchain.
#[derive(Clone, Debug)]
pub struct Toolchain {
    /// Path or executable name of the C compiler driver.
    pub cc: PathBuf,
    /// Path or executable name of the static archiver (`ar`), if found.
    pub ar: Option<PathBuf>,
    /// Path or executable name of `strip`, if found.
    pub strip: Option<PathBuf>,
    /// Detected compiler flavor.
    pub kind: CompilerKind,
    /// First line of `<cc> --version`.
    pub version_line: String,
}

/// Result of invoking the C compiler / linker / archiver.
#[derive(Clone, Debug)]
pub struct LinkResult {
    /// Full command lines executed (for diagnostics and artifact metadata).
    pub commands: Vec<Vec<String>>,
    /// Any stderr warnings produced (non-fatal).
    pub stderr: String,
}

/// Searches `PATH` for `name` (or returns `name` directly if it already contains
/// a path separator and exists on disk).
#[must_use]
pub fn find_on_path(name: &Path) -> Option<PathBuf> {
    if name.components().count() > 1 {
        return name.is_file().then(|| name.to_path_buf());
    }
    let path_var = env::var_os("PATH")?;
    for dir in env::split_paths(&path_var) {
        let candidate = dir.join(name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

/// Discovers the C compiler, archiver, and strip utility without hardcoding
/// local machine paths.
///
/// Precedence for the C compiler:
/// 1. `cc_override` (`--cc`)
/// 2. `NEXA_CC` environment variable
/// 3. `CC` environment variable
/// 4. Target-prefixed compiler (when cross-compiling)
/// 5. `cc`, `gcc`, `clang` on `PATH`
///
/// # Errors
/// Returns a descriptive error string when no C compiler can be located.
pub fn discover_toolchain(
    cc_override: Option<&Path>,
    target: &TargetSpec,
) -> Result<Toolchain, String> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(ov) = cc_override {
        candidates.push(ov.to_path_buf());
    }
    if let Some(v) = env::var_os("NEXA_CC").filter(|s| !s.is_empty()) {
        candidates.push(PathBuf::from(v));
    }
    if let Some(v) = env::var_os("CC").filter(|s| !s.is_empty()) {
        candidates.push(PathBuf::from(v));
    }
    if !target.triple.is_host() {
        match (target.triple.arch, target.triple.os, target.triple.env) {
            (TargetArch::Aarch64, TargetOs::Linux, TargetEnv::Gnu) => {
                candidates.push(PathBuf::from("aarch64-linux-gnu-gcc"));
                candidates.push(PathBuf::from("clang"));
            }
            (TargetArch::X86_64, TargetOs::Windows, TargetEnv::Gnu) => {
                candidates.push(PathBuf::from("x86_64-w64-mingw32-gcc"));
            }
            (TargetArch::Aarch64, TargetOs::Linux, TargetEnv::Android) => {
                candidates.push(PathBuf::from("aarch64-linux-android30-clang"));
            }
            _ => {
                candidates.push(PathBuf::from("clang"));
            }
        }
    }
    for default in ["cc", "gcc", "clang"] {
        candidates.push(PathBuf::from(default));
    }

    let cc = candidates
        .iter()
        .find_map(|c| find_on_path(c))
        .ok_or_else(|| {
            format!(
                "no C11 compiler found on PATH (checked: {}); set `NEXA_CC`, `CC`, or pass `--cc`",
                candidates
                    .iter()
                    .map(|p| p.display().to_string())
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        })?;

    let version_line = Command::new(&cc)
        .arg("--version")
        .output()
        .ok()
        .and_then(|o| {
            let s = String::from_utf8_lossy(&o.stdout);
            s.lines()
                .next()
                .map(|l| l.trim().to_string())
                .filter(|l| !l.is_empty())
        })
        .unwrap_or_else(|| "unknown".into());
    let lower = version_line.to_ascii_lowercase();
    let kind = if lower.contains("clang") {
        CompilerKind::Clang
    } else if lower.contains("gcc") || lower.contains("free software foundation") {
        CompilerKind::Gcc
    } else {
        CompilerKind::Unknown
    };

    let ar = env::var_os("AR")
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .and_then(|p| find_on_path(&p))
        .or_else(|| find_on_path(Path::new("ar")))
        .or_else(|| find_on_path(Path::new("llvm-ar")));

    let strip = env::var_os("STRIP")
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .and_then(|p| find_on_path(&p))
        .or_else(|| find_on_path(Path::new("strip")))
        .or_else(|| find_on_path(Path::new("llvm-strip")));

    Ok(Toolchain {
        cc,
        ar,
        strip,
        kind,
        version_line,
    })
}

/// Compiles `c_source` into the artifact specified by `options`.
///
/// # Errors
/// Returns a human-readable error message when `cc`, `ar`, or `strip` fails.
pub fn compile_c_artifact(
    toolchain: &Toolchain,
    c_source: &Path,
    options: &CodegenOptions,
) -> Result<LinkResult, String> {
    if let Some(parent) = options
        .output_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
    {
        std::fs::create_dir_all(parent).map_err(|e| {
            format!(
                "failed to create output directory `{}`: {e}",
                parent.display()
            )
        })?;
    }

    let mut commands = Vec::new();
    let mut stderr_buf = String::new();

    let mut base_flags: Vec<String> = vec![
        "-std=c11".into(),
        "-Wall".into(),
        "-Wextra".into(),
        "-Werror".into(),
        "-Wno-unused-function".into(),
        "-Wno-unused-label".into(),
        "-Wno-unused-but-set-variable".into(),
        "-Wno-unused-variable".into(),
        "-Wno-unused-parameter".into(),
        "-fno-fast-math".into(),
        "-fvisibility=hidden".into(),
    ];

    if !options.target.triple.is_host() && toolchain.kind == CompilerKind::Clang {
        base_flags.push(format!("--target={}", options.target.triple.raw));
    }

    match options.opt_level {
        OptLevel::O0 => base_flags.push("-O0".into()),
        OptLevel::O1 => base_flags.push("-O1".into()),
        OptLevel::O2 => base_flags.push("-O2".into()),
    }

    if options.debug_info {
        base_flags.push("-g".into());
    }

    if !options.sanitizers.is_empty() {
        let mut names = Vec::new();
        for s in &options.sanitizers {
            match s {
                Sanitizer::Address => names.push("address"),
                Sanitizer::Undefined => names.push("undefined"),
            }
        }
        base_flags.push(format!("-fsanitize={}", names.join(",")));
        base_flags.push("-fno-sanitize-recover=all".into());
        base_flags.push("-fno-omit-frame-pointer".into());
    }

    match options.artifact_kind {
        ArtifactKind::Executable => {
            let mut args = base_flags;
            args.push(c_source.display().to_string());
            args.push("-o".into());
            args.push(options.output_path.display().to_string());
            for flag in &options.target.default_link_args {
                args.push((*flag).to_string());
            }
            for flag in &options.link_args {
                args.push(flag.clone());
            }
            run_cmd(&toolchain.cc, &args, &mut commands, &mut stderr_buf)?;
            if options.strip {
                run_strip(
                    toolchain,
                    &options.output_path,
                    false,
                    &mut commands,
                    &mut stderr_buf,
                )?;
            }
        }
        ArtifactKind::Object => {
            let mut args = base_flags;
            if options.target.triple.os != TargetOs::Windows {
                args.push("-fPIC".into());
            }
            args.push("-c".into());
            args.push(c_source.display().to_string());
            args.push("-o".into());
            args.push(options.output_path.display().to_string());
            run_cmd(&toolchain.cc, &args, &mut commands, &mut stderr_buf)?;
        }
        ArtifactKind::StaticLib => {
            let ar = toolchain.ar.as_ref().ok_or_else(|| {
                "no archiver (`ar`) found on PATH to build static library".to_string()
            })?;
            let obj_path = c_source.with_extension("o");
            let mut c_args = base_flags;
            if options.target.triple.os != TargetOs::Windows {
                c_args.push("-fPIC".into());
            }
            c_args.push("-c".into());
            c_args.push(c_source.display().to_string());
            c_args.push("-o".into());
            c_args.push(obj_path.display().to_string());
            run_cmd(&toolchain.cc, &c_args, &mut commands, &mut stderr_buf)?;
            // Remove any stale archive first so deleted members don't linger.
            let _ = std::fs::remove_file(&options.output_path);
            let ar_args = vec![
                "rcs".into(),
                options.output_path.display().to_string(),
                obj_path.display().to_string(),
            ];
            let res = run_cmd(ar, &ar_args, &mut commands, &mut stderr_buf);
            if !options.keep_temps {
                let _ = std::fs::remove_file(&obj_path);
            }
            res?;
        }
        ArtifactKind::SharedLib => {
            let mut args = base_flags;
            if options.target.triple.os != TargetOs::Windows {
                args.push("-fPIC".into());
            }
            args.push("-shared".into());
            args.push(c_source.display().to_string());
            args.push("-o".into());
            args.push(options.output_path.display().to_string());
            for flag in &options.target.default_link_args {
                args.push((*flag).to_string());
            }
            for flag in &options.link_args {
                args.push(flag.clone());
            }
            run_cmd(&toolchain.cc, &args, &mut commands, &mut stderr_buf)?;
            if options.strip {
                run_strip(
                    toolchain,
                    &options.output_path,
                    true,
                    &mut commands,
                    &mut stderr_buf,
                )?;
            }
        }
    }

    Ok(LinkResult {
        commands,
        stderr: stderr_buf,
    })
}

fn run_strip(
    toolchain: &Toolchain,
    path: &Path,
    unneeded_only: bool,
    commands: &mut Vec<Vec<String>>,
    stderr_buf: &mut String,
) -> Result<(), String> {
    let strip = toolchain
        .strip
        .as_ref()
        .ok_or_else(|| "no `strip` utility found on PATH (requested by `--strip`)".to_string())?;
    let mut args = Vec::new();
    if unneeded_only {
        args.push("--strip-unneeded".into());
    }
    args.push(path.display().to_string());
    run_cmd(strip, &args, commands, stderr_buf)
}

fn run_cmd(
    program: &Path,
    args: &[String],
    commands: &mut Vec<Vec<String>>,
    stderr_buf: &mut String,
) -> Result<(), String> {
    let mut cmd_vec = Vec::with_capacity(args.len() + 1);
    cmd_vec.push(program.display().to_string());
    cmd_vec.extend(args.iter().cloned());
    commands.push(cmd_vec);

    let output = Command::new(program)
        .args(args)
        .output()
        .map_err(|e| format!("failed to invoke `{}`: {e}", program.display()))?;
    let stderr = String::from_utf8_lossy(&output.stderr);
    if !stderr.is_empty() {
        stderr_buf.push_str(&stderr);
    }
    if !output.status.success() {
        return Err(format!(
            "`{}` exited with {}:\n{}",
            program.display(),
            output
                .status
                .code()
                .map_or_else(|| "signal".into(), |c| format!("status {c}")),
            stderr.trim()
        ));
    }
    Ok(())
}
