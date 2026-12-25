//! Optional Plugin Host CLI (`nexa plugin list|info|verify|trust|revoke`) and
//! `nexa audit --plugins --json` integration (`PLUGIN_SECURITY.md §6–§8, §11.5`,
//! `CLI.md`, `ADR-0046`).
//!
//! # Mandatory Optionality Invariant (Contract §6, `ADR-0046`)
//!
//! When `nexa` is built with default features (`default = []`, WITHOUT `--features plugins`),
//! `nexa-plugin` is NOT linked into the binary. Invoking `nexa plugin ...` fails closed
//! deterministically with `E0846` (`PLG_PLUGIN_FEATURE_DISABLED`) and honest diagnostics.
//! `nexa audit --plugins --json` remains usable in both default and `--features plugins` builds,
//! reporting feature availability honestly and reading `.nexa/audit/plugins.jsonl` with zero
//! secret leakage.

#![allow(dead_code)]

use std::path::Path;
#[cfg(feature = "plugins")]
use std::path::PathBuf;
use std::process::ExitCode;

use nexa_build::{BuildError, codes};

use crate::{DiagFormat, emit_build_errors};

/// Returns `true` if the optional `plugins` Cargo feature was compiled into this `nexa` binary.
#[must_use]
#[allow(dead_code)]
pub const fn plugins_feature_enabled() -> bool {
    cfg!(feature = "plugins")
}

/// Attempts to dispatch `nexa plugin <subcommand> ...`.
/// Returns `Some(ExitCode)` when `args[0] == "plugin"`, or `None` otherwise.
pub(crate) fn run(raw: &[String]) -> Option<ExitCode> {
    if raw.first().map(String::as_str) != Some("plugin") {
        return None;
    }
    Some(run_plugin_cmd(&raw[1..]))
}

fn diag_fmt(args: &[String]) -> DiagFormat {
    for a in args {
        if a == "--json" || a == "--diag-format=json" {
            return DiagFormat::Json;
        }
    }
    DiagFormat::Text
}

fn plugin_build_err(code: &'static str, msg: impl Into<String>) -> BuildError {
    BuildError::plain(code, msg, None)
}

fn report_plugin_err(err: &BuildError, fmt: DiagFormat) -> ExitCode {
    emit_build_errors(std::slice::from_ref(err), fmt);
    ExitCode::from(1)
}

fn usage_err(msg: impl Into<String>, fmt: DiagFormat) -> ExitCode {
    let err = plugin_build_err(codes::E0802, msg);
    emit_build_errors(std::slice::from_ref(&err), fmt);
    ExitCode::from(2)
}

#[cfg(not(feature = "plugins"))]
fn run_plugin_cmd(args: &[String]) -> ExitCode {
    let fmt = diag_fmt(args);
    let as_json = fmt == DiagFormat::Json;
    let sub = args.first().map(String::as_str).unwrap_or("");
    if !matches!(sub, "list" | "info" | "verify" | "trust" | "revoke") {
        return usage_err(
            "usage: nexa plugin <list|info|verify|trust|revoke> [args] [--json]",
            fmt,
        );
    }
    if as_json {
        println!(
            "{{\"code\":\"E0846\",\"feature_enabled\":false,\"plugin_code\":\"PLG_PLUGIN_FEATURE_DISABLED\",\"schema\":\"nexa.plugin.error/v1\",\"subcommand\":\"{sub}\"}}"
        );
    }
    let err = plugin_build_err(
        codes::E0846,
        "PLG_PLUGIN_FEATURE_DISABLED: optional plugin host is disabled in this build (`default = []`, zero mandatory Wasmtime/nexa-plugin dependency); rebuild with `--features plugins` to enable `nexa plugin`",
    );
    report_plugin_err(&err, fmt)
}

#[cfg(feature = "plugins")]
fn run_plugin_cmd(args: &[String]) -> ExitCode {
    let fmt = diag_fmt(args);
    let Some(sub) = args.first().map(String::as_str) else {
        return usage_err(
            "usage: nexa plugin <list|info|verify|trust|revoke> [args] [--json]",
            fmt,
        );
    };
    match sub {
        "list" => run_plugin_list(&args[1..], fmt),
        "info" => run_plugin_info(&args[1..], fmt),
        "verify" => run_plugin_verify(&args[1..], fmt),
        "trust" => run_plugin_trust(&args[1..], fmt),
        "revoke" => run_plugin_revoke(&args[1..], fmt),
        other => usage_err(
            format!(
                "unknown `nexa plugin` subcommand `{other}` (expected list|info|verify|trust|revoke)"
            ),
            fmt,
        ),
    }
}

#[cfg(feature = "plugins")]
fn run_plugin_list(args: &[String], fmt: DiagFormat) -> ExitCode {
    let mut project_dir = PathBuf::from(".");
    let mut as_json = fmt == DiagFormat::Json;
    for a in args {
        match a.as_str() {
            "--json" | "--diag-format=json" => as_json = true,
            s if s.starts_with('-') => {
                return usage_err(format!("unknown flag `{s}` for `nexa plugin list`"), fmt);
            }
            p => project_dir = PathBuf::from(p),
        }
    }
    let mut declared = Vec::new();
    let plugins_dir = project_dir.join(".nexa/plugins");
    if plugins_dir.is_dir()
        && let Ok(rd) = std::fs::read_dir(&plugins_dir)
    {
        for entry in rd.flatten() {
            let p = entry.path();
            if p.extension().and_then(|e| e.to_str()) == Some("json") {
                declared.push(p.to_string_lossy().replace('\\', "/"));
            }
        }
    }
    declared.sort();

    let audit_summary = match nexa_plugin::summarize_plugin_audit_log(&project_dir) {
        Ok(s) => s,
        Err(e) => return report_plugin_err(&plugin_build_err(e.code, e.to_string()), fmt),
    };
    let engine_note = nexa_plugin::WasmtimeWasi03Engine::status_reason();

    if as_json {
        let mut out = String::from("{\"declared_manifests\":[");
        for (i, p) in declared.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            out.push('"');
            out.push_str(&p.replace('\\', "\\\\").replace('"', "\\\""));
            out.push('"');
        }
        out.push_str(&format!(
            "],\"plugins_enabled\":false,\"runtime_profile\":\"plugins-disabled\",\"schema\":\"nexa.plugin.list/v1\",\"wasmtime_engine\":\"unavailable\",\"wasmtime_note\":\"{}\"}}",
            engine_note.replace('"', "\\\"")
        ));
        println!("{out}");
    } else {
        println!("runtime_profile: plugins-disabled (opt-in required)");
        println!("wasmtime_engine: unavailable ({engine_note})");
        println!("declared_manifests: {}", declared.len());
        println!("audit_events: {}", audit_summary.event_count);
    }
    ExitCode::SUCCESS
}

#[cfg(feature = "plugins")]
fn run_plugin_info(args: &[String], fmt: DiagFormat) -> ExitCode {
    let mut manifest_path: Option<PathBuf> = None;
    let mut as_json = fmt == DiagFormat::Json;
    for a in args {
        match a.as_str() {
            "--json" | "--diag-format=json" => as_json = true,
            s if s.starts_with('-') => {
                return usage_err(format!("unknown flag `{s}` for `nexa plugin info`"), fmt);
            }
            p => manifest_path = Some(PathBuf::from(p)),
        }
    }
    let Some(path) = manifest_path else {
        return usage_err("usage: nexa plugin info <manifest.json> [--json]", fmt);
    };
    let bytes = match std::fs::read(&path) {
        Ok(b) => b,
        Err(e) => {
            return report_plugin_err(
                &plugin_build_err(
                    codes::E0846,
                    format!("cannot read `{}`: {e}", path.display()),
                ),
                fmt,
            );
        }
    };
    let manifest =
        match nexa_plugin::parse_plugin_manifest_json(&bytes, nexa_plugin::active_nexa_version()) {
            Ok(m) => m,
            Err(e) => return report_plugin_err(&plugin_build_err(e.code, e.to_string()), fmt),
        };
    if as_json {
        println!("{}", manifest.to_json());
    } else {
        println!(
            "plugin: {} {} ({})",
            manifest.id,
            manifest.version,
            manifest.plugin_class.as_str()
        );
        println!("host_abi: {}", manifest.host_abi);
        println!("wit_world: {}", manifest.wit_world);
        println!("nexa_compat: {}", manifest.nexa_compat);
        println!("wasm_sha256: {}", manifest.wasm_sha256);
        println!(
            "permissions: {}",
            nexa_plugin::format_permissions_brief(&manifest.permissions)
        );
        println!(
            "engine_boundary: {}",
            nexa_plugin::WasmtimeWasi03Engine::status_reason()
        );
    }
    ExitCode::SUCCESS
}

#[cfg(feature = "plugins")]
fn run_plugin_verify(args: &[String], fmt: DiagFormat) -> ExitCode {
    let mut manifest_path: Option<PathBuf> = None;
    let mut wasm_path: Option<PathBuf> = None;
    let mut project_dir = PathBuf::from(".");
    let mut trusted_sha: Option<String> = None;
    let mut rev_path: Option<PathBuf> = None;
    let mut adv_path: Option<PathBuf> = None;
    let mut lock_path: Option<PathBuf> = None;
    let mut key_id: Option<String> = None;
    let mut key_secret: Option<String> = None;
    let mut sig_hex: Option<String> = None;
    let mut as_json = fmt == DiagFormat::Json;

    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        match a.as_str() {
            "--json" | "--diag-format=json" => as_json = true,
            "--wasm" => {
                i += 1;
                let Some(v) = args.get(i) else {
                    return usage_err("missing value for `--wasm`", fmt);
                };
                wasm_path = Some(PathBuf::from(v));
            }
            s if s.starts_with("--wasm=") => wasm_path = Some(PathBuf::from(&s["--wasm=".len()..])),
            "--project" => {
                i += 1;
                let Some(v) = args.get(i) else {
                    return usage_err("missing value for `--project`", fmt);
                };
                project_dir = PathBuf::from(v);
            }
            "--trust-plugin-sha256" => {
                i += 1;
                let Some(v) = args.get(i) else {
                    return usage_err("missing value for `--trust-plugin-sha256`", fmt);
                };
                trusted_sha = Some(v.clone());
            }
            s if s.starts_with("--trust-plugin-sha256=") => {
                trusted_sha = Some(s["--trust-plugin-sha256=".len()..].to_string());
            }
            "--revocation" => {
                i += 1;
                let Some(v) = args.get(i) else {
                    return usage_err("missing value for `--revocation`", fmt);
                };
                rev_path = Some(PathBuf::from(v));
            }
            "--advisories" => {
                i += 1;
                let Some(v) = args.get(i) else {
                    return usage_err("missing value for `--advisories`", fmt);
                };
                adv_path = Some(PathBuf::from(v));
            }
            "--lockfile" => {
                i += 1;
                let Some(v) = args.get(i) else {
                    return usage_err("missing value for `--lockfile`", fmt);
                };
                lock_path = Some(PathBuf::from(v));
            }
            "--key-id" => {
                i += 1;
                let Some(v) = args.get(i) else {
                    return usage_err("missing value for `--key-id`", fmt);
                };
                key_id = Some(v.clone());
            }
            "--key-material" => {
                i += 1;
                let Some(v) = args.get(i) else {
                    return usage_err("missing value for `--key-material`", fmt);
                };
                key_secret = Some(v.clone());
            }
            "--sig" => {
                i += 1;
                let Some(v) = args.get(i) else {
                    return usage_err("missing value for `--sig`", fmt);
                };
                sig_hex = Some(v.clone());
            }
            s if s.starts_with('-') => {
                return usage_err(format!("unknown flag `{s}` for `nexa plugin verify`"), fmt);
            }
            p => manifest_path = Some(PathBuf::from(p)),
        }
        i += 1;
    }

    let (Some(mpath), Some(wpath)) = (manifest_path, wasm_path) else {
        return usage_err(
            "usage: nexa plugin verify <manifest.json> --wasm <file.wasm> [--trust-plugin-sha256 <hex>] [--revocation <file.json>] [--advisories <file.json>] [--lockfile <nexa.lock>] [--json]",
            fmt,
        );
    };

    let mbytes = match std::fs::read(&mpath) {
        Ok(b) => b,
        Err(e) => {
            return report_plugin_err(
                &plugin_build_err(
                    codes::E0846,
                    format!("cannot read `{}`: {e}", mpath.display()),
                ),
                fmt,
            );
        }
    };
    let wbytes = match std::fs::read(&wpath) {
        Ok(b) => b,
        Err(e) => {
            return report_plugin_err(
                &plugin_build_err(
                    codes::E0846,
                    format!("cannot read `{}`: {e}", wpath.display()),
                ),
                fmt,
            );
        }
    };

    let manifest = match nexa_plugin::parse_plugin_manifest_json(
        &mbytes,
        nexa_plugin::active_nexa_version(),
    ) {
        Ok(m) => m,
        Err(e) => return report_plugin_err(&plugin_build_err(e.code, e.to_string()), fmt),
    };
    let wasm_report = match nexa_plugin::validate_wasm_binary(&wbytes, &manifest.limits) {
        Ok(r) => r,
        Err(e) => return report_plugin_err(&plugin_build_err(e.code, e.to_string()), fmt),
    };

    if let Some(lp) = lock_path {
        match nexa_build::lockfile::read_lockfile(&lp) {
            Ok(lock) => {
                if let Err(e) = nexa_plugin::verify_plugin_lock_pin(&lock, &manifest, &wbytes) {
                    return report_plugin_err(&plugin_build_err(e.code, e.to_string()), fmt);
                }
            }
            Err(e) => return report_plugin_err(&e, fmt),
        }
    }

    let mut trust_store = nexa_plugin::PluginTrustStoreV1::empty();
    if let (Some(kid), Some(ksec)) = (&key_id, &key_secret) {
        trust_store.add_pinned_key(kid.clone(), ksec.clone());
    }
    let actual_sha = nexa_pkg::sha256_prefixed(&wbytes);
    if let Some(user_hex) = &trusted_sha {
        let expected_prefixed = if user_hex.starts_with("sha256:") {
            user_hex.clone()
        } else {
            format!("sha256:{user_hex}")
        };
        if !nexa_pkg::registry::constant_time_eq(
            actual_sha.as_bytes(),
            expected_prefixed.as_bytes(),
        ) || !nexa_pkg::registry::constant_time_eq(
            expected_prefixed.as_bytes(),
            manifest.wasm_sha256.as_bytes(),
        ) {
            let err = plugin_build_err(
                codes::E0846,
                format!(
                    "PLG_DIGEST_MISMATCH: `--trust-plugin-sha256` does not match verified Wasm digest `{actual_sha}`"
                ),
            );
            return report_plugin_err(&err, fmt);
        }
        if let Err(e) = trust_store.approve_local_plugin(
            &manifest,
            &wbytes,
            manifest.permissions.clone(),
            "user-cli",
            nexa_plugin::current_epoch_secs(),
        ) {
            return report_plugin_err(&plugin_build_err(e.code, e.to_string()), fmt);
        }
    }

    let sig_ev = sig_hex.map(|sh| nexa_plugin::PluginSignatureEvidence {
        key_id: key_id.unwrap_or_default(),
        algorithm: nexa_plugin::PLUGIN_SIG_ALG_HMAC_SHA256.to_string(),
        signature_hex: sh,
    });
    let trust_eval = match trust_store.evaluate_trust(&manifest, &wbytes, sig_ev.as_ref()) {
        Ok(t) => t,
        Err(e) => {
            let mut audit = nexa_plugin::PluginAuditLog::open(&project_dir);
            let _ = audit.record(nexa_plugin::PluginAuditEvent::new(
                nexa_plugin::current_epoch_secs(),
                &manifest.id,
                manifest.version.to_string(),
                manifest.plugin_class.as_str(),
                actual_sha,
                "plugin_blocked",
                "cli_verify",
                vec![],
                "blocked",
                nexa_plugin::LimitsObserved::default(),
                Some(e.code),
                Some(e.plugin_code),
                Some(&e.message),
            ));
            return report_plugin_err(&plugin_build_err(e.code, e.to_string()), fmt);
        }
    };

    let mut rev_set = nexa_plugin::PluginRevocationSet::new();
    if let Some(rp) = rev_path {
        let rbytes = match std::fs::read(&rp) {
            Ok(b) => b,
            Err(e) => {
                return report_plugin_err(
                    &plugin_build_err(
                        codes::E0846,
                        format!("cannot read revocation file `{}`: {e}", rp.display()),
                    ),
                    fmt,
                );
            }
        };
        let rlist = match nexa_plugin::PluginRevocationListV1::parse_json(&rbytes) {
            Ok(l) => l,
            Err(e) => return report_plugin_err(&plugin_build_err(e.code, e.to_string()), fmt),
        };
        if let Err(e) = rev_set.apply_revocation_list(&rlist) {
            return report_plugin_err(&plugin_build_err(e.code, e.to_string()), fmt);
        }
    }
    if let Some(ap) = adv_path {
        let atext = match std::fs::read_to_string(&ap) {
            Ok(s) => s,
            Err(e) => {
                return report_plugin_err(
                    &plugin_build_err(
                        codes::E0846,
                        format!("cannot read advisories file `{}`: {e}", ap.display()),
                    ),
                    fmt,
                );
            }
        };
        match nexa_pkg::registry::parse_advisory_feed(&atext) {
            Ok(advs) => rev_set.add_advisories(&advs),
            Err(e) => return report_plugin_err(&plugin_build_err(e.code, e.to_string()), fmt),
        }
    }
    match rev_set.check_plugin(&manifest, trust_eval.key_id.as_deref()) {
        Ok(Some(verdict)) => {
            let mut audit = nexa_plugin::PluginAuditLog::open(&project_dir);
            let _ = audit.record(nexa_plugin::PluginAuditEvent::new(
                nexa_plugin::current_epoch_secs(),
                &manifest.id,
                manifest.version.to_string(),
                manifest.plugin_class.as_str(),
                actual_sha,
                "plugin_revoked",
                verdict.source,
                vec![],
                "revoked",
                nexa_plugin::LimitsObserved::default(),
                Some(codes::E0846),
                Some("PLG_REVOKED"),
                Some(&verdict.reason),
            ));
            return report_plugin_err(
                &plugin_build_err(codes::E0846, format!("PLG_REVOKED: {}", verdict.reason)),
                fmt,
            );
        }
        Err(e) => return report_plugin_err(&plugin_build_err(e.code, e.to_string()), fmt),
        Ok(None) => {}
    }

    let mut audit = nexa_plugin::PluginAuditLog::open(&project_dir);
    let _ = audit.record(nexa_plugin::PluginAuditEvent::new(
        nexa_plugin::current_epoch_secs(),
        &manifest.id,
        manifest.version.to_string(),
        manifest.plugin_class.as_str(),
        trust_eval.wasm_sha256.clone(),
        "plugin_verify",
        "cli_verify",
        vec![],
        "allowed",
        nexa_plugin::LimitsObserved::default(),
        None,
        None,
        Some(&format!("trust_tier={}", trust_eval.tier.as_str())),
    ));

    if as_json {
        println!(
            "{{\"ok\":true,\"plugin_class\":\"{}\",\"plugin_id\":\"{}\",\"schema\":\"nexa.plugin.verify/v1\",\"trust_tier\":\"{}\",\"wasm_format\":\"{:?}\",\"wasm_sha256\":\"{}\",\"wasmtime_execution\":\"unavailable\"}}",
            manifest.plugin_class.as_str(),
            manifest.id,
            trust_eval.tier.as_str(),
            wasm_report.format,
            trust_eval.wasm_sha256,
        );
    } else {
        println!(
            "verified plugin {} {} ({}) tier={} format={:?} sha256={}",
            manifest.id,
            manifest.version,
            manifest.plugin_class.as_str(),
            trust_eval.tier.as_str(),
            wasm_report.format,
            trust_eval.wasm_sha256,
        );
        println!(
            "note: {}",
            nexa_plugin::WasmtimeWasi03Engine::status_reason()
        );
    }
    ExitCode::SUCCESS
}

#[cfg(feature = "plugins")]
fn run_plugin_trust(args: &[String], fmt: DiagFormat) -> ExitCode {
    let mut manifest_path: Option<PathBuf> = None;
    let mut wasm_path: Option<PathBuf> = None;
    let mut project_dir = PathBuf::from(".");
    let mut approve_local = false;
    let mut as_json = fmt == DiagFormat::Json;

    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        match a.as_str() {
            "--json" | "--diag-format=json" => as_json = true,
            "--approve-local" => approve_local = true,
            "--wasm" => {
                i += 1;
                let Some(v) = args.get(i) else {
                    return usage_err("missing value for `--wasm`", fmt);
                };
                wasm_path = Some(PathBuf::from(v));
            }
            "--project" => {
                i += 1;
                let Some(v) = args.get(i) else {
                    return usage_err("missing value for `--project`", fmt);
                };
                project_dir = PathBuf::from(v);
            }
            s if s.starts_with('-') => {
                return usage_err(format!("unknown flag `{s}` for `nexa plugin trust`"), fmt);
            }
            p => manifest_path = Some(PathBuf::from(p)),
        }
        i += 1;
    }

    let (Some(mpath), Some(wpath)) = (manifest_path, wasm_path) else {
        return usage_err(
            "usage: nexa plugin trust <manifest.json> --wasm <file.wasm> [--approve-local] [--project <dir>] [--json]",
            fmt,
        );
    };

    let mbytes = match std::fs::read(&mpath) {
        Ok(b) => b,
        Err(e) => {
            return report_plugin_err(
                &plugin_build_err(
                    codes::E0846,
                    format!("cannot read `{}`: {e}", mpath.display()),
                ),
                fmt,
            );
        }
    };
    let wbytes = match std::fs::read(&wpath) {
        Ok(b) => b,
        Err(e) => {
            return report_plugin_err(
                &plugin_build_err(
                    codes::E0846,
                    format!("cannot read `{}`: {e}", wpath.display()),
                ),
                fmt,
            );
        }
    };
    let manifest = match nexa_plugin::parse_plugin_manifest_json(
        &mbytes,
        nexa_plugin::active_nexa_version(),
    ) {
        Ok(m) => m,
        Err(e) => return report_plugin_err(&plugin_build_err(e.code, e.to_string()), fmt),
    };
    let trust_file = project_dir.join(".nexa/plugin-trust.json");
    let mut store = if trust_file.is_file() {
        match std::fs::read(&trust_file)
            .map_err(|e| plugin_build_err(codes::E0846, e.to_string()))
            .and_then(|b| {
                nexa_plugin::parse_plugin_trust_store_json(&b)
                    .map_err(|e| plugin_build_err(e.code, e.to_string()))
            }) {
            Ok(s) => s,
            Err(e) => return report_plugin_err(&e, fmt),
        }
    } else {
        nexa_plugin::PluginTrustStoreV1::empty()
    };

    if approve_local {
        let now = nexa_plugin::current_epoch_secs();
        let entry = match store.approve_local_plugin(
            &manifest,
            &wbytes,
            manifest.permissions.clone(),
            "user",
            now,
        ) {
            Ok(e) => e,
            Err(e) => return report_plugin_err(&plugin_build_err(e.code, e.to_string()), fmt),
        };
        if let Some(parent) = trust_file.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Err(e) = std::fs::write(&trust_file, store.to_json()) {
            return report_plugin_err(
                &plugin_build_err(
                    codes::E0846,
                    format!("cannot write `{}`: {e}", trust_file.display()),
                ),
                fmt,
            );
        }
        if as_json {
            println!(
                "{{\"approved\":true,\"manifest_sha256\":\"{}\",\"plugin_id\":\"{}\",\"schema\":\"nexa.plugin.trust/v1\",\"trust_tier\":\"explicit-user-approved-local\",\"wasm_sha256\":\"{}\"}}",
                entry.manifest_sha256, entry.plugin_id, entry.wasm_sha256
            );
        } else {
            println!(
                "approved local plugin {} pinned to {} (stored in {})",
                entry.plugin_id,
                entry.wasm_sha256,
                trust_file.display()
            );
        }
    } else {
        match store.evaluate_trust(&manifest, &wbytes, None) {
            Ok(ev) => {
                if as_json {
                    println!(
                        "{{\"plugin_id\":\"{}\",\"schema\":\"nexa.plugin.trust/v1\",\"trusted\":true,\"trust_tier\":\"{}\",\"wasm_sha256\":\"{}\"}}",
                        manifest.id,
                        ev.tier.as_str(),
                        ev.wasm_sha256
                    );
                } else {
                    println!("plugin {} trust_tier={}", manifest.id, ev.tier.as_str());
                }
            }
            Err(e) => {
                if as_json {
                    println!(
                        "{{\"plugin_code\":\"{}\",\"plugin_id\":\"{}\",\"schema\":\"nexa.plugin.trust/v1\",\"trusted\":false,\"trust_tier\":\"untrusted-blocked\"}}",
                        e.plugin_code, manifest.id
                    );
                }
                return report_plugin_err(&plugin_build_err(e.code, e.to_string()), fmt);
            }
        }
    }
    ExitCode::SUCCESS
}

#[cfg(feature = "plugins")]
fn run_plugin_revoke(args: &[String], fmt: DiagFormat) -> ExitCode {
    let mut rev_path: Option<PathBuf> = None;
    let mut manifest_path: Option<PathBuf> = None;
    let mut as_json = fmt == DiagFormat::Json;
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        match a.as_str() {
            "--json" | "--diag-format=json" => as_json = true,
            "--manifest" => {
                i += 1;
                let Some(v) = args.get(i) else {
                    return usage_err("missing value for `--manifest`", fmt);
                };
                manifest_path = Some(PathBuf::from(v));
            }
            s if s.starts_with('-') => {
                return usage_err(format!("unknown flag `{s}` for `nexa plugin revoke`"), fmt);
            }
            p => rev_path = Some(PathBuf::from(p)),
        }
        i += 1;
    }
    let Some(rp) = rev_path else {
        return usage_err(
            "usage: nexa plugin revoke <revocation.json> [--manifest <manifest.json>] [--json]",
            fmt,
        );
    };
    let rbytes = match std::fs::read(&rp) {
        Ok(b) => b,
        Err(e) => {
            return report_plugin_err(
                &plugin_build_err(codes::E0846, format!("cannot read `{}`: {e}", rp.display())),
                fmt,
            );
        }
    };
    let rlist = match nexa_plugin::PluginRevocationListV1::parse_json(&rbytes) {
        Ok(l) => l,
        Err(e) => return report_plugin_err(&plugin_build_err(e.code, e.to_string()), fmt),
    };
    let mut rset = nexa_plugin::PluginRevocationSet::new();
    if let Err(e) = rset.apply_revocation_list(&rlist) {
        return report_plugin_err(&plugin_build_err(e.code, e.to_string()), fmt);
    }

    if let Some(mp) = manifest_path {
        let mbytes = match std::fs::read(&mp) {
            Ok(b) => b,
            Err(e) => {
                return report_plugin_err(
                    &plugin_build_err(codes::E0846, format!("cannot read `{}`: {e}", mp.display())),
                    fmt,
                );
            }
        };
        let manifest = match nexa_plugin::parse_plugin_manifest_json(
            &mbytes,
            nexa_plugin::active_nexa_version(),
        ) {
            Ok(m) => m,
            Err(e) => return report_plugin_err(&plugin_build_err(e.code, e.to_string()), fmt),
        };
        match rset.check_plugin(&manifest, None) {
            Ok(Some(v)) => {
                if as_json {
                    println!(
                        "{{\"advisory_id\":{},\"plugin_id\":\"{}\",\"revoked\":true,\"schema\":\"nexa.plugin.revocation/v1\",\"sequence\":{}}}",
                        match &v.advisory_id {
                            Some(a) => format!("\"{a}\""),
                            None => "null".to_string(),
                        },
                        manifest.id,
                        rlist.sequence
                    );
                }
                return report_plugin_err(
                    &plugin_build_err(codes::E0846, format!("PLG_REVOKED: {}", v.reason)),
                    fmt,
                );
            }
            Ok(None) => {
                if as_json {
                    println!(
                        "{{\"plugin_id\":\"{}\",\"revoked\":false,\"schema\":\"nexa.plugin.revocation/v1\",\"sequence\":{}}}",
                        manifest.id, rlist.sequence
                    );
                } else {
                    println!(
                        "plugin {} not revoked (revocation sequence {})",
                        manifest.id, rlist.sequence
                    );
                }
            }
            Err(e) => return report_plugin_err(&plugin_build_err(e.code, e.to_string()), fmt),
        }
    } else if as_json {
        println!("{}", rlist.to_json());
    } else {
        println!(
            "valid {} (sequence {}, entries {}, revoked_digests {}, revoked_publishers {})",
            rlist.schema,
            rlist.sequence,
            rlist.entries.len(),
            rlist.revoked_digests.len(),
            rlist.revoked_publishers.len()
        );
    }
    ExitCode::SUCCESS
}

/// Entry point invoked by `nexa audit --plugins ...` (`PLUGIN_SECURITY.md §7, §11.5`, `CLI.md`).
pub(crate) fn run_audit_plugins(project_dir: &Path, as_json: bool) -> ExitCode {
    #[cfg(feature = "plugins")]
    {
        match nexa_plugin::summarize_plugin_audit_log(project_dir) {
            Ok(summary) => {
                if as_json {
                    println!("{}", summary.to_json());
                } else {
                    println!(
                        "plugin audit ({}): log_present={} events={} actions={:?}",
                        summary.schema,
                        summary.audit_log_present,
                        summary.event_count,
                        summary.counts_by_action
                    );
                }
                ExitCode::SUCCESS
            }
            Err(e) => report_plugin_err(&plugin_build_err(e.code, e.to_string()), DiagFormat::Text),
        }
    }
    #[cfg(not(feature = "plugins"))]
    {
        let log_path = project_dir.join(".nexa/audit/plugins.jsonl");
        let present = log_path.is_file();
        let mut lines = Vec::new();
        if present {
            match std::fs::read_to_string(&log_path) {
                Ok(text) => {
                    for (idx, raw) in text.lines().enumerate() {
                        let t = raw.trim();
                        if t.is_empty() {
                            continue;
                        }
                        if !(t.starts_with('{') && t.ends_with('}')) {
                            return report_plugin_err(
                                &plugin_build_err(
                                    codes::E0846,
                                    format!(
                                        "PLG_AUDIT_CORRUPT: malformed JSONL at line {}",
                                        idx + 1
                                    ),
                                ),
                                DiagFormat::Text,
                            );
                        }
                        lines.push(t.to_string());
                    }
                }
                Err(e) => {
                    return report_plugin_err(
                        &plugin_build_err(
                            codes::E0846,
                            format!("cannot read plugin audit log: {e}"),
                        ),
                        DiagFormat::Text,
                    );
                }
            }
        }
        if as_json {
            let mut out = format!(
                "{{\"audit_log_path\":\".nexa/audit/plugins.jsonl\",\"audit_log_present\":{present},\"event_count\":{},\"plugins_feature_enabled\":false,\"schema\":\"nexa.plugin.audit.summary/v1\",\"events_jsonl\":[",
                lines.len()
            );
            for (i, l) in lines.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push('"');
                out.push_str(&l.replace('\\', "\\\\").replace('"', "\\\""));
                out.push('"');
            }
            out.push_str("]}");
            println!("{out}");
        } else {
            println!(
                "plugin audit (nexa.plugin.audit.summary/v1): plugins_feature_enabled=false log_present={present} events={}",
                lines.len()
            );
        }
        ExitCode::SUCCESS
    }
}
