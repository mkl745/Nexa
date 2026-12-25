//! Package manager CLI subcommands (`nexa fetch`, `nexa update`, `nexa vendor`,
//! `nexa audit`, `nexa query`, `PACKAGE_MANAGER.md §2.1, §6.3, §11–§13`).

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use nexa_build::{BuildError, codes};
use nexa_pkg::{
    AuditOptions, PkgError, QueryOptions, ResolveProjectOptions, VendorOptions, fetch_project,
    query_deps, query_symbols, query_targets, run_audit, update_project, vendor_project,
};

use crate::{DiagFormat, emit_build_errors, report_build_error};

/// Attempts to dispatch `fetch | update | vendor | audit | query`.
/// Returns `Some(ExitCode)` when handled, or `None` if `args[0]` is another command.
pub(crate) fn run(raw: &[String]) -> Option<ExitCode> {
    let sub = raw.first().map(String::as_str)?;
    match sub {
        "fetch" => Some(run_fetch(&raw[1..])),
        "update" => Some(run_update(&raw[1..])),
        "vendor" => Some(run_vendor(&raw[1..])),
        "audit" => Some(run_audit_cmd(&raw[1..])),
        "query" => Some(run_query(&raw[1..])),
        _ => None,
    }
}

fn format_err(args: &[String]) -> DiagFormat {
    for a in args {
        if a == "--json" || a == "--diag-format=json" {
            return DiagFormat::Json;
        }
    }
    DiagFormat::Text
}

fn pkg_err_to_build_err(err: &PkgError) -> BuildError {
    BuildError {
        code: err.code,
        message: err.message.clone(),
        path: err.path.clone(),
        line: None,
        column: None,
        warning: false,
    }
}

fn report_pkg_err(err: &PkgError, fmt: DiagFormat) -> ExitCode {
    report_build_error(&pkg_err_to_build_err(err), fmt)
}

fn parse_registry_override(
    raw: &str,
    out: &mut std::collections::BTreeMap<String, String>,
) -> Result<(), String> {
    let Some((alias, url)) = raw.split_once('=') else {
        return Err(
            "invalid `--registry` value; expected `alias=file:///path/to/index`".to_string(),
        );
    };
    if alias.is_empty() || url.is_empty() {
        return Err("invalid `--registry` value; alias and url must be non-empty".to_string());
    }
    out.insert(alias.to_string(), url.to_string());
    Ok(())
}

fn run_fetch(args: &[String]) -> ExitCode {
    let fmt = format_err(args);
    let mut project_dir = PathBuf::from(".");
    let mut opts = ResolveProjectOptions::default();
    let mut as_json = false;
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        match a.as_str() {
            "--locked" => opts.locked = true,
            "--offline" => opts.offline = true,
            "--frozen" => {
                opts.frozen = true;
                opts.locked = true;
                opts.offline = true;
            }
            "--require-signatures" => opts.trust_policy.require_signatures = true,
            "--json" | "--diag-format=json" => as_json = true,
            "--target" => {
                i += 1;
                let Some(val) = args.get(i) else {
                    return usage_err("missing value for `--target`", fmt);
                };
                opts.target_triple = Some(val.clone());
            }
            "--registry" => {
                i += 1;
                let Some(val) = args.get(i) else {
                    return usage_err(
                        "missing value for `--registry` (expected alias=file://...)",
                        fmt,
                    );
                };
                if let Err(msg) = parse_registry_override(val, &mut opts.registry_overrides) {
                    return usage_err(msg, fmt);
                }
            }
            s if s.starts_with("--registry=") => {
                if let Err(msg) =
                    parse_registry_override(&s["--registry=".len()..], &mut opts.registry_overrides)
                {
                    return usage_err(msg, fmt);
                }
            }
            s if s.starts_with('-') => {
                return usage_err(format!("unknown flag `{s}` for `nexa fetch`"), fmt);
            }
            path => project_dir = PathBuf::from(path),
        }
        i += 1;
    }

    match fetch_project(&project_dir, &opts) {
        Ok(res) => {
            if as_json {
                println!("{}", res.to_json());
            } else {
                print!("{}", res.format_text());
            }
            ExitCode::SUCCESS
        }
        Err(e) => report_pkg_err(&e, fmt),
    }
}

fn run_update(args: &[String]) -> ExitCode {
    let fmt = format_err(args);
    let mut project_dir = PathBuf::from(".");
    let mut target_pkg: Option<String> = None;
    let mut opts = ResolveProjectOptions::default();
    let mut dry_run = false;
    let mut as_json = false;
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        match a.as_str() {
            "--dry-run" => dry_run = true,
            "--minimal-versions" => opts.minimal_versions = true,
            "--allow-recent" => opts.allow_recent = true,
            "--deny-yanked" => opts.deny_yanked = true,
            "--offline" => opts.offline = true,
            "--frozen" => {
                opts.frozen = true;
                opts.locked = true;
                opts.offline = true;
            }
            "--json" | "--diag-format=json" => as_json = true,
            "--target" => {
                i += 1;
                let Some(val) = args.get(i) else {
                    return usage_err("missing value for `--target`", fmt);
                };
                opts.target_triple = Some(val.clone());
            }
            "--registry" => {
                i += 1;
                let Some(val) = args.get(i) else {
                    return usage_err(
                        "missing value for `--registry` (expected alias=file://...)",
                        fmt,
                    );
                };
                if let Err(msg) = parse_registry_override(val, &mut opts.registry_overrides) {
                    return usage_err(msg, fmt);
                }
            }
            s if s.starts_with("--registry=") => {
                if let Err(msg) =
                    parse_registry_override(&s["--registry=".len()..], &mut opts.registry_overrides)
                {
                    return usage_err(msg, fmt);
                }
            }
            s if s.starts_with('-') => {
                return usage_err(format!("unknown flag `{s}` for `nexa update`"), fmt);
            }
            pos => {
                if pos != "." && Path::new(pos).join("nexa.toml").is_file() {
                    project_dir = PathBuf::from(pos);
                } else if target_pkg.is_none() && !Path::new(pos).is_dir() {
                    target_pkg = Some(pos.to_string());
                } else {
                    project_dir = PathBuf::from(pos);
                }
            }
        }
        i += 1;
    }

    match update_project(&project_dir, target_pkg.as_deref(), dry_run, &opts) {
        Ok(res) => {
            if as_json {
                println!("{}", res.to_json());
            } else {
                print!("{}", res.format_text());
            }
            ExitCode::SUCCESS
        }
        Err(e) => report_pkg_err(&e, fmt),
    }
}

fn run_vendor(args: &[String]) -> ExitCode {
    let fmt = format_err(args);
    let mut project_dir = PathBuf::from(".");
    let mut opts = VendorOptions {
        out_dir: PathBuf::from("vendor"),
        resolve: ResolveProjectOptions::default(),
        registry_alias: "vendored".to_string(),
        sequence: 1,
        generated_epoch: 1_766_611_200,
        expires_epoch: 1_893_456_000,
    };
    let mut as_json = false;
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        match a.as_str() {
            "--locked" => opts.resolve.locked = true,
            "--offline" => opts.resolve.offline = true,
            "--frozen" => {
                opts.resolve.frozen = true;
                opts.resolve.locked = true;
                opts.resolve.offline = true;
            }
            "--json" | "--diag-format=json" => as_json = true,
            "--out" => {
                i += 1;
                let Some(val) = args.get(i) else {
                    return usage_err("missing value for `--out`", fmt);
                };
                opts.out_dir = PathBuf::from(val);
            }
            s if s.starts_with("--out=") => {
                opts.out_dir = PathBuf::from(&s["--out=".len()..]);
            }
            "--target" => {
                i += 1;
                let Some(val) = args.get(i) else {
                    return usage_err("missing value for `--target`", fmt);
                };
                opts.resolve.target_triple = Some(val.clone());
            }
            "--registry" => {
                i += 1;
                let Some(val) = args.get(i) else {
                    return usage_err(
                        "missing value for `--registry` (expected alias=file://...)",
                        fmt,
                    );
                };
                if let Err(msg) = parse_registry_override(val, &mut opts.resolve.registry_overrides)
                {
                    return usage_err(msg, fmt);
                }
            }
            s if s.starts_with("--registry=") => {
                if let Err(msg) = parse_registry_override(
                    &s["--registry=".len()..],
                    &mut opts.resolve.registry_overrides,
                ) {
                    return usage_err(msg, fmt);
                }
            }
            s if s.starts_with('-') => {
                return usage_err(format!("unknown flag `{s}` for `nexa vendor`"), fmt);
            }
            path => project_dir = PathBuf::from(path),
        }
        i += 1;
    }

    match vendor_project(&project_dir, &opts) {
        Ok(res) => {
            if as_json {
                println!("{}", res.to_json());
            } else {
                print!("{}", res.format_text());
            }
            ExitCode::SUCCESS
        }
        Err(e) => report_pkg_err(&e, fmt),
    }
}

fn run_audit_cmd(args: &[String]) -> ExitCode {
    let fmt = format_err(args);
    let mut project_dir = PathBuf::from(".");
    let mut opts = AuditOptions::default();
    let mut as_json = false;
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        match a.as_str() {
            "--deps" => opts.check_deps = true,
            "--unsafe" => opts.check_unsafe = true,
            "--licenses" => opts.check_licenses = true,
            "--permissions" => opts.check_permissions = true,
            "--plugins" => opts.check_plugins = true,
            "--deny-vulnerable" => opts.deny_vulnerable = true,
            "--offline" => opts.resolve.offline = true,
            "--frozen" => {
                opts.resolve.frozen = true;
                opts.resolve.locked = true;
                opts.resolve.offline = true;
            }
            "--require-signatures" => opts.resolve.trust_policy.require_signatures = true,
            "--json" | "--diag-format=json" => as_json = true,
            "--target" => {
                i += 1;
                let Some(val) = args.get(i) else {
                    return usage_err("missing value for `--target`", fmt);
                };
                opts.resolve.target_triple = Some(val.clone());
            }
            "--registry" => {
                i += 1;
                let Some(val) = args.get(i) else {
                    return usage_err(
                        "missing value for `--registry` (expected alias=file://...)",
                        fmt,
                    );
                };
                if let Err(msg) = parse_registry_override(val, &mut opts.resolve.registry_overrides)
                {
                    return usage_err(msg, fmt);
                }
            }
            s if s.starts_with("--registry=") => {
                if let Err(msg) = parse_registry_override(
                    &s["--registry=".len()..],
                    &mut opts.resolve.registry_overrides,
                ) {
                    return usage_err(msg, fmt);
                }
            }
            s if s.starts_with('-') => {
                return usage_err(format!("unknown flag `{s}` for `nexa audit`"), fmt);
            }
            path => project_dir = PathBuf::from(path),
        }
        i += 1;
    }

    let licenses_only = opts.check_licenses
        && !(opts.check_deps || opts.check_unsafe || opts.check_permissions || opts.check_plugins);
    opts.licenses_only_json = licenses_only && as_json;

    match run_audit(&project_dir, &opts) {
        Ok(report) => {
            if as_json {
                if opts.licenses_only_json {
                    println!("{}", report.to_licenses_json());
                } else {
                    println!("{}", report.to_json());
                }
            } else {
                print!("{}", report.format_text());
            }
            if report.is_clean() {
                ExitCode::SUCCESS
            } else {
                if !as_json && let Some(first) = report.policy_errors.first() {
                    eprintln!("error[{}]: {}", first.code, first.message);
                }
                ExitCode::from(1)
            }
        }
        Err(e) => report_pkg_err(&e, fmt),
    }
}

fn run_query(args: &[String]) -> ExitCode {
    let fmt = format_err(args);
    let Some(kind) = args.first().map(String::as_str) else {
        return usage_err(
            "missing query kind for `nexa query` (expected `deps`, `targets`, or `symbols`)",
            fmt,
        );
    };
    if !matches!(kind, "deps" | "targets" | "symbols") {
        return usage_err(
            format!("unknown query kind `{kind}` (expected `deps`, `targets`, or `symbols`)"),
            fmt,
        );
    }

    let mut project_dir = PathBuf::from(".");
    let mut opts = QueryOptions::default();
    let mut as_json = false;
    let mut i = 1;
    while i < args.len() {
        let a = &args[i];
        match a.as_str() {
            "--all-features" => {
                let _ = opts.resolve.root_features.insert("*".to_string());
            }
            "--json" | "--diag-format=json" => as_json = true,
            "--features" => {
                i += 1;
                let Some(val) = args.get(i) else {
                    return usage_err("missing value for `--features`", fmt);
                };
                for f in val.split(',').map(str::trim).filter(|s| !s.is_empty()) {
                    opts.resolve.root_features.insert(f.to_string());
                }
            }
            s if s.starts_with("--features=") => {
                let val = &s["--features=".len()..];
                for f in val.split(',').map(str::trim).filter(|s| !s.is_empty()) {
                    opts.resolve.root_features.insert(f.to_string());
                }
            }
            "--path" => {
                i += 1;
                let Some(val) = args.get(i) else {
                    return usage_err("missing value for `--path`", fmt);
                };
                opts.symbol_path = Some(PathBuf::from(val));
            }
            s if s.starts_with("--path=") => {
                opts.symbol_path = Some(PathBuf::from(&s["--path=".len()..]));
            }
            "--target" => {
                i += 1;
                let Some(val) = args.get(i) else {
                    return usage_err("missing value for `--target`", fmt);
                };
                opts.resolve.target_triple = Some(val.clone());
            }
            "--registry" => {
                i += 1;
                let Some(val) = args.get(i) else {
                    return usage_err(
                        "missing value for `--registry` (expected alias=file://...)",
                        fmt,
                    );
                };
                if let Err(msg) = parse_registry_override(val, &mut opts.resolve.registry_overrides)
                {
                    return usage_err(msg, fmt);
                }
            }
            s if s.starts_with("--registry=") => {
                if let Err(msg) = parse_registry_override(
                    &s["--registry=".len()..],
                    &mut opts.resolve.registry_overrides,
                ) {
                    return usage_err(msg, fmt);
                }
            }
            "--offline" => opts.resolve.offline = true,
            "--frozen" => {
                opts.resolve.frozen = true;
                opts.resolve.locked = true;
                opts.resolve.offline = true;
            }
            s if s.starts_with('-') => {
                return usage_err(format!("unknown flag `{s}` for `nexa query`"), fmt);
            }
            path => project_dir = PathBuf::from(path),
        }
        i += 1;
    }

    match kind {
        "deps" => match query_deps(&project_dir, &opts) {
            Ok(res) => {
                if as_json {
                    println!("{}", res.to_json());
                } else {
                    print!("{}", res.format_text());
                }
                ExitCode::SUCCESS
            }
            Err(e) => report_pkg_err(&e, fmt),
        },
        "targets" => match query_targets(&project_dir, &opts) {
            Ok(res) => {
                if as_json {
                    println!("{}", res.to_json());
                } else {
                    print!("{}", res.format_text());
                }
                ExitCode::SUCCESS
            }
            Err(e) => report_pkg_err(&e, fmt),
        },
        "symbols" => match query_symbols(&project_dir, &opts) {
            Ok(res) => {
                if as_json {
                    println!("{}", res.to_json());
                } else {
                    print!("{}", res.format_text());
                }
                ExitCode::SUCCESS
            }
            Err(e) => report_pkg_err(&e, fmt),
        },
        _ => usage_err(format!("unknown query kind `{kind}`"), fmt),
    }
}

fn usage_err(msg: impl Into<String>, fmt: DiagFormat) -> ExitCode {
    let err = BuildError::plain(codes::E0802, msg, None);
    emit_build_errors(std::slice::from_ref(&err), fmt);
    ExitCode::from(2)
}
