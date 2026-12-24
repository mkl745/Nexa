//! End-to-end CLI tests for Phase 11C (`11C-nacr`, Workstream 4 — NACR Recovery Stages A–E).
//!
//! Drives the compiled `nexa` binary (`CARGO_BIN_EXE_nexa`) across:
//! - `--repair=off|syntax|suggest` strict parsing & reversible T1 repair + byte-exact rollback
//! - Advisory T2 suggestions requiring explicit `--approve` via `nexa repair apply`
//! - Hard-blocked T3 proposals (`AGT_TIER3_BLOCKED`) even with `--approve`
//! - Manual user-edit rollback safety (`AGT_PREIMAGE_MISMATCH`)
//! - `nexa check --keep-going` Stage C isolation & preserved diagnostics
//! - `nexa build --allow-partial` refusal (`E0850`) & production CAS isolation
//! - `nexa preview --allow-partial` Stage C/D sibling component isolation & `ADR-0031` `incomplete: true`
//! - `nexa repair status|diff|apply|rollback|audit`
//! - `nexa clean` removing `.nexa/partial/` without touching source files or `.nexa/agent-tx/`

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU64, Ordering};

static COUNTER: AtomicU64 = AtomicU64::new(0);

fn nexa_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_nexa"))
}

fn tmp_dir(name: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("nexa-11c-cli-{name}-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn run_nexa(cwd: &Path, args: &[&str]) -> Output {
    Command::new(nexa_bin())
        .args(args)
        .current_dir(cwd)
        .output()
        .unwrap()
}

fn assert_exit(out: &Output, expected: i32, label: &str) {
    assert_eq!(
        out.status.code(),
        Some(expected),
        "{label}: expected exit {expected}, got {:?}\nstdout: {}\nstderr: {}",
        out.status.code(),
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn cli_repair_flag_rejects_invalid_value_with_exit_2() {
    let dir = tmp_dir("bad_flag");
    let f = dir.join("ok.nx");
    fs::write(&f, "pub fn ok() -> I32 = 1\n").unwrap();

    let out1 = run_nexa(&dir, &["check", "--repair=bogus", f.to_str().unwrap()]);
    assert_exit(&out1, 2, "repair=bogus");
    assert!(String::from_utf8_lossy(&out1.stderr).contains("--repair"));

    let out2 = run_nexa(&dir, &["check", "--repair", "bogus", f.to_str().unwrap()]);
    assert_exit(&out2, 2, "repair bogus");
    assert!(String::from_utf8_lossy(&out2.stderr).contains("--repair"));
}

#[test]
fn cli_build_default_repair_off_never_mutates_source_and_exits_1() {
    let dir = tmp_dir("default_off");
    let bad = dir.join("bad.nx");
    let original = "fn main() -> I32 = true\n";
    fs::write(&bad, original).unwrap();
    let out_bin = dir.join("bad_bin");

    let out = run_nexa(
        &dir,
        &[
            "build",
            bad.to_str().unwrap(),
            "-o",
            out_bin.to_str().unwrap(),
        ],
    );
    assert_exit(&out, 1, "build broken default");
    assert_eq!(fs::read_to_string(&bad).unwrap(), original);
    assert!(!out_bin.exists(), "failed build must never emit binary");

    let manifest = dir.join(".nexa/partial/manifest.json");
    assert!(manifest.is_file(), "expected isolated partial manifest");
    let text = fs::read_to_string(&manifest).unwrap();
    assert!(text.contains("\"build_state\": \"FAILED\""));
    assert!(text.contains("\"release_eligible\": false"));
    assert!(
        !dir.join("target/cas").exists(),
        "failed build must not write production CAS"
    );
}

#[test]
fn cli_build_allow_partial_is_refused_with_e0850_and_exit_1() {
    let dir = tmp_dir("build_allow_partial");
    let bad = dir.join("bad.nx");
    fs::write(&bad, "fn main() -> I32 = 42\n").unwrap();
    let out_bin = dir.join("must_not_exist");

    let out = run_nexa(
        &dir,
        &[
            "build",
            "--allow-partial",
            bad.to_str().unwrap(),
            "-o",
            out_bin.to_str().unwrap(),
        ],
    );
    assert_exit(&out, 1, "build --allow-partial refused");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("E0850"), "stderr={stderr}");
    assert!(
        stderr.contains("release_eligible: false"),
        "stderr={stderr}"
    );
    assert!(
        !out_bin.exists(),
        "--allow-partial must never emit production binary"
    );
}

#[test]
fn cli_repair_syntax_opt_in_repairs_reversibly_audits_and_rolls_back_byte_exactly() {
    let dir = tmp_dir("repair_syntax_rb");
    let f = dir.join("unclosed.nx");
    let original = "// keep this comment\npub fn ok() -> I32 {\n    let x = 7\n    x\n";
    fs::write(&f, original).unwrap();

    // Default (--repair=off) fails and never modifies source.
    let strict = run_nexa(&dir, &["check", f.to_str().unwrap()]);
    assert_exit(&strict, 1, "strict check unclosed");
    assert_eq!(fs::read_to_string(&f).unwrap(), original);

    // Opt-in --repair=syntax repairs unclosed brace, preserves comment, audits, and passes check.
    let repaired = run_nexa(&dir, &["check", "--repair=syntax", f.to_str().unwrap()]);
    assert_exit(&repaired, 0, "check --repair=syntax");
    let after_text = fs::read_to_string(&f).unwrap();
    assert!(after_text.contains("// keep this comment"));
    assert!(after_text.len() > original.len());

    // Inspect status JSON, audit JSONL, and diff.
    let status = run_nexa(&dir, &["repair", "status", "--json"]);
    assert_exit(&status, 0, "repair status --json");
    let status_json = String::from_utf8_lossy(&status.stdout);
    assert!(status_json.contains("nexa.nacr.repair_status/v1"));
    assert!(status_json.contains("T1"));

    let audit = run_nexa(&dir, &["repair", "audit"]);
    assert_exit(&audit, 0, "repair audit");
    let audit_text = String::from_utf8_lossy(&audit.stdout);
    assert!(audit_text.contains("nexa.nacr.audit/v1"));
    assert!(audit_text.contains("auto_t1_opt_in"));

    // Extract real tx_id from index.json.
    let index_text = fs::read_to_string(dir.join(".nexa/agent-tx/index.json")).unwrap();
    let index_val = nexa_http::Value::parse(&index_text).unwrap();
    let tx_id = match &index_val {
        nexa_http::Value::Object(map) => match map.get("transactions") {
            Some(nexa_http::Value::Array(arr)) => match &arr[0] {
                nexa_http::Value::Object(tx) => match tx.get("tx_id") {
                    Some(nexa_http::Value::String(s)) => s.clone(),
                    other => panic!("unexpected tx_id: {other:?}"),
                },
                other => panic!("unexpected tx entry: {other:?}"),
            },
            other => panic!("unexpected transactions: {other:?}"),
        },
        other => panic!("unexpected index: {other:?}"),
    };

    let diff = run_nexa(&dir, &["repair", "diff", &tx_id]);
    assert_exit(&diff, 0, "repair diff");
    assert!(String::from_utf8_lossy(&diff.stdout).contains("+++"));

    // `--since <tx_id>` returns records strictly after `tx_id` (empty immediately after).
    let audit_json_empty = run_nexa(&dir, &["repair", "audit", "--since", &tx_id, "--json"]);
    assert_exit(&audit_json_empty, 0, "repair audit --since --json");
    let empty_arr =
        nexa_http::Value::parse(String::from_utf8_lossy(&audit_json_empty.stdout).trim()).unwrap();
    assert_eq!(empty_arr, nexa_http::Value::Array(vec![]));

    // Rollback restores original bytes 100% identically and appends rollback_applied to audit.jsonl!
    let rb = run_nexa(&dir, &["repair", "rollback", &tx_id]);
    assert_exit(&rb, 0, "repair rollback");
    assert_eq!(fs::read_to_string(&f).unwrap(), original);

    let audit_since_rb = run_nexa(&dir, &["repair", "audit", "--since", &tx_id, "--json"]);
    assert_exit(&audit_since_rb, 0, "repair audit --since after rollback");
    let since_str = String::from_utf8_lossy(&audit_since_rb.stdout);
    assert!(since_str.contains("nexa.nacr.audit/v1"));
    assert!(since_str.contains("rolled_back"));
}

#[test]
fn cli_repair_rollback_refuses_manual_user_edits_with_exit_1() {
    let dir = tmp_dir("rollback_mismatch");
    let f = dir.join("unclosed.nx");
    let original = "pub fn ok() -> I32 {\n    let x = 1\n    x\n";
    fs::write(&f, original).unwrap();

    let repaired = run_nexa(&dir, &["check", "--repair=syntax", f.to_str().unwrap()]);
    assert_exit(&repaired, 0, "repair syntax");

    let index_text = fs::read_to_string(dir.join(".nexa/agent-tx/index.json")).unwrap();
    let index_val = nexa_http::Value::parse(&index_text).unwrap();
    let tx_id = match &index_val {
        nexa_http::Value::Object(map) => match map.get("transactions") {
            Some(nexa_http::Value::Array(arr)) => match &arr[0] {
                nexa_http::Value::Object(tx) => match tx.get("tx_id") {
                    Some(nexa_http::Value::String(s)) => s.clone(),
                    other => panic!("unexpected tx_id: {other:?}"),
                },
                other => panic!("unexpected tx entry: {other:?}"),
            },
            other => panic!("unexpected transactions: {other:?}"),
        },
        other => panic!("unexpected index: {other:?}"),
    };

    // User manually edits the file after repair!
    let manual_edit = "// manual user edit\npub fn ok() -> I32 {\n    let x = 1\n    x\n}\n";
    fs::write(&f, manual_edit).unwrap();

    let rb = run_nexa(&dir, &["repair", "rollback", &tx_id]);
    assert_exit(&rb, 1, "rollback must refuse manual edits");
    let stderr = String::from_utf8_lossy(&rb.stderr);
    assert!(stderr.contains("AGT_PREIMAGE_MISMATCH"), "stderr={stderr}");
    assert_eq!(
        fs::read_to_string(&f).unwrap(),
        manual_edit,
        "refused rollback must leave manual user edits untouched"
    );
}

#[test]
fn cli_repair_syntax_never_silently_makes_unfixable_build_exit_0() {
    let dir = tmp_dir("unfixable");
    let f = dir.join("bad_type.nx");
    fs::write(&f, "fn main() -> I32 = true\n").unwrap();
    let out_bin = dir.join("bad_bin");

    let out = run_nexa(
        &dir,
        &[
            "build",
            "--repair=syntax",
            f.to_str().unwrap(),
            "-o",
            out_bin.to_str().unwrap(),
        ],
    );
    assert_exit(&out, 1, "build --repair=syntax on unfixable type error");
    assert!(!out_bin.exists(), "unfixable error must never emit binary");
    let manifest = fs::read_to_string(dir.join(".nexa/partial/manifest.json")).unwrap();
    assert!(manifest.contains("\"release_eligible\": false"));
}

#[test]
fn cli_repair_suggest_is_read_only_and_t2_requires_explicit_approve_via_cli() {
    let dir = tmp_dir("suggest_t2");
    let f = dir.join("type_err.nx");
    let original =
        "fn take_i64(v: I64) -> I64 {\n    v\n}\nfn main() -> I64 {\n    take_i64(0i32)\n}\n";
    fs::write(&f, original).unwrap();

    let suggest = run_nexa(
        &dir,
        &[
            "check",
            "--repair=suggest",
            "--diagnostic-format",
            "json",
            f.to_str().unwrap(),
        ],
    );
    assert_exit(&suggest, 1, "check --repair=suggest");
    assert_eq!(
        fs::read_to_string(&f).unwrap(),
        original,
        "--repair=suggest must NEVER modify source"
    );
    let stdout = String::from_utf8_lossy(&suggest.stdout);
    let parsed = nexa_http::Value::parse(&stdout).unwrap();
    let prop_id = match &parsed {
        nexa_http::Value::Object(map) => match map.get("t2_semantic_proposals") {
            Some(nexa_http::Value::Array(arr)) if !arr.is_empty() => match &arr[0] {
                nexa_http::Value::Object(p) => match p.get("proposal_id") {
                    Some(nexa_http::Value::String(s)) => s.clone(),
                    other => panic!("missing proposal_id: {other:?}"),
                },
                other => panic!("unexpected proposal: {other:?}"),
            },
            other => panic!("expected T2 proposal in stdout={stdout}, got {other:?}"),
        },
        other => panic!("unexpected suggest stdout: {other:?}"),
    };

    // Apply WITHOUT --approve MUST fail with AGT_APPROVAL_REQUIRED and leave file untouched!
    let no_approve = run_nexa(&dir, &["repair", "apply", &prop_id]);
    assert_exit(&no_approve, 1, "T2 apply without --approve");
    assert!(
        String::from_utf8_lossy(&no_approve.stderr).contains("AGT_APPROVAL_REQUIRED"),
        "stderr={}",
        String::from_utf8_lossy(&no_approve.stderr)
    );
    assert_eq!(fs::read_to_string(&f).unwrap(), original);

    // Apply WITH --approve succeeds, records user_approved in audit, and rolls back byte-exactly!
    let approved = run_nexa(&dir, &["repair", "apply", &prop_id, "--approve"]);
    assert_exit(&approved, 0, "T2 apply with --approve");
    let after_approved = fs::read_to_string(&f).unwrap();
    assert_ne!(
        after_approved, original,
        "approved T2 edit should update source"
    );

    let audit = run_nexa(&dir, &["repair", "audit"]);
    assert_exit(&audit, 0, "repair audit after T2 apply");
    assert!(String::from_utf8_lossy(&audit.stdout).contains("user_approved"));

    // Roll back the approved T2 transaction byte-exactly.
    let audit_line = String::from_utf8_lossy(&audit.stdout);
    let last_line = audit_line
        .lines()
        .rev()
        .find(|l| !l.trim().is_empty())
        .unwrap();
    let last_obj = nexa_http::Value::parse(last_line).unwrap();
    let tx_id = match &last_obj {
        nexa_http::Value::Object(m) => match m.get("tx_id") {
            Some(nexa_http::Value::String(s)) => s.clone(),
            other => panic!("missing tx_id: {other:?}"),
        },
        other => panic!("unexpected audit line: {other:?}"),
    };
    let rb = run_nexa(&dir, &["repair", "rollback", &tx_id]);
    assert_exit(&rb, 0, "rollback T2 tx");
    assert_eq!(fs::read_to_string(&f).unwrap(), original);
}

#[test]
fn cli_repair_apply_t3_proposal_is_hard_blocked_even_with_approve() {
    let dir = tmp_dir("t3_block");
    let f = dir.join("auth.nx");
    let original = "fn main() -> I32 = 0\n";
    fs::write(&f, original).unwrap();

    let store = nexa_recovery::TxStore::open(&dir).unwrap();
    let prop = store
        .record_proposal(nexa_recovery::ProposalRequest {
            trigger: "test:t3".to_string(),
            stage: nexa_recovery::RecoveryStage::B,
            tier: nexa_recovery::RepairTier::T3,
            confidence: 0.5,
            reason: "authorization policy edit".to_string(),
            affected_symbols: vec!["check_auth".to_string()],
            edits: vec![nexa_recovery::EditOperation {
                rel_path: "auth.nx".to_string(),
                start_byte: 0,
                end_byte: 0,
                replacement: "// hack\n".to_string(),
            }],
            diagnostics_before: vec![nexa_recovery::DiagBrief {
                code: "E0401".to_string(),
                severity: "error".to_string(),
                stage: "sema".to_string(),
                start_byte: 0,
                end_byte: 0,
            }],
            timestamp_epoch: Some(1_700_000_000),
        })
        .unwrap();

    let out = run_nexa(&dir, &["repair", "apply", &prop.proposal_id, "--approve"]);
    assert_exit(&out, 1, "T3 apply must be blocked even with --approve");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("AGT_TIER3_BLOCKED"), "stderr={stderr}");
    assert_eq!(fs::read_to_string(&f).unwrap(), original);

    let audit = run_nexa(&dir, &["repair", "audit"]);
    assert_exit(&audit, 0, "repair audit after T3 block");
    assert!(String::from_utf8_lossy(&audit.stdout).contains("blocked_t3"));
}

#[test]
fn cli_check_keep_going_isolates_errors_reports_blast_radius_and_exits_1() {
    let dir = tmp_dir("keep_going");
    let ok = dir.join("ok.nx");
    let bad = dir.join("bad.nx");
    fs::write(&ok, "pub fn ok() -> I32 = 1\n").unwrap();
    fs::write(&bad, "pub fn bad() -> I32 = true\n").unwrap();

    let out = run_nexa(&dir, &["check", "--keep-going", dir.to_str().unwrap()]);
    assert_exit(&out, 1, "check --keep-going with one broken file");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("ok.nx"), "stderr={stderr}");
    assert!(stderr.contains("bad.nx"), "stderr={stderr}");
    assert!(stderr.contains("DEGRADED"), "stderr={stderr}");

    let manifest = fs::read_to_string(dir.join(".nexa/partial/manifest.json")).unwrap();
    assert!(manifest.contains("\"build_state\": \"DEGRADED\""));
    assert!(manifest.contains("\"release_eligible\": false"));

    // When all files are healthy, --keep-going exits 0 with COMPLETE.
    fs::write(&bad, "pub fn good() -> I32 = 2\n").unwrap();
    let out_ok = run_nexa(&dir, &["check", "--keep-going", dir.to_str().unwrap()]);
    assert_exit(&out_ok, 0, "check --keep-going all healthy");
    assert!(String::from_utf8_lossy(&out_ok.stderr).contains("COMPLETE"));
}

#[test]
fn cli_preview_allow_partial_isolates_broken_sibling_component_and_labels_incomplete() {
    let dir = tmp_dir("preview_partial");
    let ui_file = dir.join("ui.nx");
    fs::write(
        &ui_file,
        r#"pub component HealthyBadge(label: borrow str) {
    view {
        Text(text: label)
    }
}

pub component BrokenCard(label: borrow str) {
    view {
        Text(text: missing_broken_var)
    }
}
"#,
    )
    .unwrap();
    let props_file = dir.join("props.json");
    fs::write(&props_file, r#"{"label": "Nexa"}"#).unwrap();

    let out_strict = dir.join("strict_out");
    let strict = run_nexa(
        &dir,
        &[
            "preview",
            ui_file.to_str().unwrap(),
            "--component",
            "HealthyBadge",
            "--props",
            props_file.to_str().unwrap(),
            "-o",
            out_strict.to_str().unwrap(),
        ],
    );
    assert_exit(
        &strict,
        1,
        "strict preview without --allow-partial must fail",
    );

    let out_partial = dir.join("partial_out");
    let partial = run_nexa(
        &dir,
        &[
            "preview",
            ui_file.to_str().unwrap(),
            "--component",
            "HealthyBadge",
            "--props",
            props_file.to_str().unwrap(),
            "--allow-partial",
            "-o",
            out_partial.to_str().unwrap(),
        ],
    );
    assert_exit(&partial, 0, "preview --allow-partial healthy root succeeds");
    let stderr = String::from_utf8_lossy(&partial.stderr);
    assert!(stderr.contains("PREVIEW_ONLY"), "stderr={stderr}");
    assert!(
        stderr.contains("release_eligible: false"),
        "stderr={stderr}"
    );
    assert!(out_partial.join("frame.txt").is_file());

    let prov_text = fs::read_to_string(out_partial.join("provenance.json")).unwrap();
    let prov_val = nexa_http::Value::parse(&prov_text).unwrap();
    match &prov_val {
        nexa_http::Value::Object(m) => match m.get("incomplete") {
            Some(nexa_http::Value::Bool(true)) => {}
            other => panic!("expected incomplete=true in provenance.json, got {other:?}"),
        },
        other => panic!("unexpected provenance.json: {other:?}"),
    }

    // Requesting the BROKEN root component MUST still exit 1 even with --allow-partial!
    let out_broken = dir.join("broken_out");
    let broken = run_nexa(
        &dir,
        &[
            "preview",
            ui_file.to_str().unwrap(),
            "--component",
            "BrokenCard",
            "--allow-partial",
            "-o",
            out_broken.to_str().unwrap(),
        ],
    );
    assert_exit(&broken, 1, "preview --allow-partial broken root must fail");
    assert!(!out_broken.join("frame.txt").exists());
}

#[test]
fn cli_clean_removes_partial_dir_without_touching_source_or_agent_tx() {
    let dir = tmp_dir("clean_partial");
    let pkg = dir.join("pkg");
    let create = run_nexa(&dir, &["new", pkg.to_str().unwrap()]);
    assert_exit(&create, 0, "nexa new");

    let partial_dir = pkg.join(".nexa/partial");
    let tx_dir = pkg.join(".nexa/agent-tx");
    fs::create_dir_all(&partial_dir).unwrap();
    fs::create_dir_all(&tx_dir).unwrap();
    fs::write(
        partial_dir.join("manifest.json"),
        "{\"build_state\":\"DEGRADED\"}",
    )
    .unwrap();
    fs::write(
        tx_dir.join("audit.jsonl"),
        "{\"schema\":\"nexa.nacr.audit/v1\"}\n",
    )
    .unwrap();
    let main_before = fs::read_to_string(pkg.join("src/main.nx")).unwrap();

    let clean = run_nexa(&pkg, &["clean"]);
    assert_exit(&clean, 0, "nexa clean");
    assert!(
        !partial_dir.exists(),
        "nexa clean must remove .nexa/partial/"
    );
    assert!(
        tx_dir.join("audit.jsonl").is_file(),
        "nexa clean must NEVER remove .nexa/agent-tx/"
    );
    assert_eq!(
        fs::read_to_string(pkg.join("src/main.nx")).unwrap(),
        main_before
    );
}
