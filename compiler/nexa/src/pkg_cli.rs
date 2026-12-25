//! Package manager & compatibility/migration CLI subcommands (`nexa fetch`, `nexa update`,
//! `nexa vendor`, `nexa audit`, `nexa query`, `nexa compat`, `nexa migrate`;
//! `PACKAGE_MANAGER.md §2.1, §6.3, §11–§13`, `COMPATIBILITY_STRATEGY.md §6`).

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use nexa_build::{BuildError, codes};
use nexa_pkg::{
    AuditOptions, CompatCheckOptions, MigrateMode, MigrateOptions, PkgError, QueryOptions,
    ResolveProjectOptions, VendorOptions, check_project_compat, fetch_project, query_deps,
    query_symbols, query_targets, rollback_migration_tx, run_audit, run_migrate, update_project,
    vendor_project,
};

use crate::{DiagFormat, emit_build_errors, report_build_error};

/// Attempts to dispatch `fetch | update | vendor | audit | query | compat | migrate`.
/// Returns `Some(ExitCode)` when handled, or `None` if `args[0]` is another command.
pub(crate) fn run(raw: &[String]) -> Option<ExitCode> {
    let sub = raw.first().map(String::as_str)?;
    match sub {
        "fetch" => Some(run_fetch(&raw[1..])),
        "update" => Some(run_update(&raw[1..])),
        "vendor" => Some(run_vendor(&raw[1..])),
        "audit" => Some(run_audit_cmd(&raw[1..])),
        "query" => Some(run_query(&raw[1..])),
        "compat" => Some(run_compat(&raw[1..])),
        "migrate" => Some(run_migrate_cmd(&raw[1..])),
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

    let plugins_only = opts.check_plugins
        && !(opts.check_deps || opts.check_unsafe || opts.check_licenses || opts.check_permissions);
    if plugins_only {
        let dir = if project_dir.is_file() {
            project_dir
                .parent()
                .map(Path::to_path_buf)
                .unwrap_or_else(|| PathBuf::from("."))
        } else {
            project_dir
        };
        return crate::plugin_cli::run_audit_plugins(&dir, as_json);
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

fn run_compat(args: &[String]) -> ExitCode {
    let fmt = format_err(args);
    let Some(sub) = args.first().map(String::as_str) else {
        return usage_err(
            "usage: nexa compat check [path] [--target-edition <ed>] [--target-compiler <ver>] [--target <triple>] [--adapters <dir>] [--registry alias=file://...] [--emit-manifest] [--json]",
            fmt,
        );
    };
    let (emit_manifest_default, rest) = match sub {
        "check" => (false, &args[1..]),
        "manifest" => (true, &args[1..]),
        other => {
            return usage_err(
                format!("unknown `nexa compat` subcommand `{other}` (expected check|manifest)"),
                fmt,
            );
        }
    };

    let mut project_dir = PathBuf::from(".");
    let mut opts = CompatCheckOptions::default();
    let mut as_json = false;
    let mut emit_manifest = emit_manifest_default;
    let mut i = 0;
    while i < rest.len() {
        let a = &rest[i];
        match a.as_str() {
            "--json" => as_json = true,
            "--emit-manifest" => emit_manifest = true,
            "--target-edition" => {
                i += 1;
                let Some(v) = rest.get(i) else {
                    return usage_err("missing value for `--target-edition`", fmt);
                };
                opts.target_edition = Some(v.clone());
            }
            s if s.starts_with("--target-edition=") => {
                opts.target_edition = Some(s["--target-edition=".len()..].to_string());
            }
            "--target-compiler" => {
                i += 1;
                let Some(v) = rest.get(i) else {
                    return usage_err("missing value for `--target-compiler`", fmt);
                };
                opts.target_compiler_version = Some(v.clone());
            }
            s if s.starts_with("--target-compiler=") => {
                opts.target_compiler_version = Some(s["--target-compiler=".len()..].to_string());
            }
            "--target" => {
                i += 1;
                let Some(v) = rest.get(i) else {
                    return usage_err("missing value for `--target`", fmt);
                };
                opts.target_triple = Some(v.clone());
            }
            s if s.starts_with("--target=") => {
                opts.target_triple = Some(s["--target=".len()..].to_string());
            }
            "--adapters" => {
                i += 1;
                let Some(v) = rest.get(i) else {
                    return usage_err("missing value for `--adapters`", fmt);
                };
                opts.adapters_dir = Some(PathBuf::from(v));
            }
            s if s.starts_with("--adapters=") => {
                opts.adapters_dir = Some(PathBuf::from(&s["--adapters=".len()..]));
            }
            "--registry" => {
                i += 1;
                let Some(val) = rest.get(i) else {
                    return usage_err("missing value for `--registry`", fmt);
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
                return usage_err(format!("unknown flag `{s}` for `nexa compat`"), fmt);
            }
            path => project_dir = PathBuf::from(path),
        }
        i += 1;
    }

    match check_project_compat(&project_dir, &opts) {
        Ok(report) => {
            if emit_manifest {
                if as_json {
                    println!("{}", report.compat_manifest.to_json());
                } else {
                    println!(
                        "compat manifest ({}): {} {} (edition {}, nexa {})",
                        report.compat_manifest.schema,
                        report.compat_manifest.package_name,
                        report.compat_manifest.package_version,
                        report.compat_manifest.edition,
                        report.compat_manifest.nexa_version_range,
                    );
                }
            } else if as_json {
                println!("{}", report.to_json());
            } else {
                print!("{}", report.format_text());
            }
            if report.is_compatible() {
                ExitCode::SUCCESS
            } else {
                ExitCode::from(1)
            }
        }
        Err(e) => report_pkg_err(&e, fmt),
    }
}

fn run_migrate_cmd(args: &[String]) -> ExitCode {
    let fmt = format_err(args);
    if let Some(first) = args.first().map(String::as_str)
        && first == "rollback"
    {
        let mut rest = &args[1..];
        let mut as_json = false;
        let mut pos: Vec<&str> = Vec::new();
        for a in rest.iter() {
            if a == "--json" {
                as_json = true;
            } else if a.starts_with('-') {
                return usage_err(
                    format!("unknown flag `{a}` for `nexa migrate rollback`"),
                    fmt,
                );
            } else {
                pos.push(a.as_str());
            }
        }
        let _ = &mut rest;
        let Some(tx_id) = pos.first().copied() else {
            return usage_err("usage: nexa migrate rollback <tx_id> [path] [--json]", fmt);
        };
        let project_dir = pos.get(1).map_or_else(|| PathBuf::from("."), PathBuf::from);
        return match rollback_migration_tx(&project_dir, tx_id) {
            Ok(()) => {
                if as_json {
                    println!(
                        "{{\"rolled_back\":true,\"tx_id\":\"{}\"}}",
                        tx_id.replace('\\', "\\\\").replace('"', "\\\"")
                    );
                } else {
                    println!(
                        "rolled back migration transaction `{tx_id}` (verified exact pre-image bytes)"
                    );
                }
                ExitCode::SUCCESS
            }
            Err(e) => report_pkg_err(&e, fmt),
        };
    }

    let mut project_dir = PathBuf::from(".");
    let mut opts = MigrateOptions {
        mode: MigrateMode::Check,
        ..MigrateOptions::default()
    };
    let mut explicit_modes = 0usize;
    let mut as_json = false;
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        match a.as_str() {
            "--check" => {
                opts.mode = MigrateMode::Check;
                explicit_modes += 1;
            }
            "--dry-run" => {
                opts.mode = MigrateMode::DryRun;
                explicit_modes += 1;
            }
            "--apply" => {
                opts.mode = MigrateMode::Apply;
                explicit_modes += 1;
            }
            "--approve" => opts.approved = true,
            "--json" => as_json = true,
            "--to-edition" => {
                i += 1;
                let Some(v) = args.get(i) else {
                    return usage_err("missing value for `--to-edition`", fmt);
                };
                opts.to_edition = Some(v.clone());
            }
            s if s.starts_with("--to-edition=") => {
                opts.to_edition = Some(s["--to-edition=".len()..].to_string());
            }
            "--target" => {
                i += 1;
                let Some(v) = args.get(i) else {
                    return usage_err("missing value for `--target`", fmt);
                };
                opts.target_triple = Some(v.clone());
            }
            s if s.starts_with("--target=") => {
                opts.target_triple = Some(s["--target=".len()..].to_string());
            }
            s if s.starts_with('-') => {
                return usage_err(format!("unknown flag `{s}` for `nexa migrate`"), fmt);
            }
            path => project_dir = PathBuf::from(path),
        }
        i += 1;
    }
    if explicit_modes > 1 {
        return usage_err(
            "cannot combine more than one of `--check`, `--dry-run`, `--apply`",
            fmt,
        );
    }

    match run_migrate(&project_dir, &opts) {
        Ok(report) => {
            if as_json {
                println!("{}", report.to_json());
            } else {
                print!("{}", report.format_text());
            }
            // `COMPATIBILITY_STRATEGY.md §6.6.3` exit codes:
            // `--check`: 0 clean, 1 breaking incompatibility, 2 breaking-free deterministic migrations available.
            // `--dry-run` / `--apply`: 0 clean/applied, 1 breaking incompatibility.
            match opts.mode {
                MigrateMode::Check => {
                    if report.has_breaking_incompatibilities {
                        ExitCode::from(1)
                    } else if !report.eligible_actions.is_empty() {
                        ExitCode::from(2)
                    } else {
                        ExitCode::SUCCESS
                    }
                }
                MigrateMode::DryRun | MigrateMode::Apply => {
                    if report.has_breaking_incompatibilities {
                        ExitCode::from(1)
                    } else {
                        ExitCode::SUCCESS
                    }
                }
            }
        }
        Err(e) => report_pkg_err(&e, fmt),
    }
}

fn usage_err(msg: impl Into<String>, fmt: DiagFormat) -> ExitCode {
    let err = BuildError::plain(codes::E0802, msg, None);
    emit_build_errors(std::slice::from_ref(&err), fmt);
    ExitCode::from(2)
}
