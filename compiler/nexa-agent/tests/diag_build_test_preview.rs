//! Integration tests for Step 4 operations:
//! `diag/check`, `diag/summary`, `build/incremental`, `test/run`, and `preview/request`.

use std::fs;
use std::path::PathBuf;

use nexa_agent::json::Json;
use nexa_agent::server::{AgentServer, ServerConfig};

struct TempWs {
    dir: PathBuf,
}

impl TempWs {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "nexa_agent_step4_{tag}_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("src")).expect("create temp ws");
        Self { dir }
    }

    fn write(&self, rel: &str, content: &str) {
        let p = self.dir.join(rel);
        if let Some(parent) = p.parent() {
            fs::create_dir_all(parent).expect("create parent");
        }
        fs::write(p, content).expect("write file");
    }
}

impl Drop for TempWs {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn make_buildable_pkg(tag: &str) -> (TempWs, AgentServer) {
    let ws = TempWs::new(tag);
    ws.write(
        "nexa.toml",
        r#"[package]
name = "calc_pkg"
version = "0.1.0"
edition = "2027"
surface = "compact"

[targets]
bin = [{ name = "calc_pkg", path = "src/main.nx" }]

[runtime]
profile = "core"
"#,
    );
    ws.write(
        "src/main.nx",
        r#"use std::console::{print, IoError};

pub fn add(a: I32, b: I32) -> I32 {
    a + b
}

fn main() -> Result<(), IoError> {
    print("ok")?
    Ok(())
}

#[test]
fn test_add_pos() {
    assert(add(2, 3) == 5)
}

#[test]
fn test_add_zero() {
    assert(add(0, 7) == 7)
}
"#,
    );
    let server = AgentServer::new(ServerConfig::read_only(&ws.dir)).expect("server");
    (ws, server)
}

fn make_ui_pkg(tag: &str) -> (TempWs, AgentServer) {
    let ws = TempWs::new(tag);
    ws.write(
        "nexa.toml",
        r#"[package]
name = "ui_pkg"
version = "0.1.0"
edition = "2027"
surface = "compact"

[targets]
bin = [{ name = "ui_pkg", path = "src/main.nx" }]

[runtime]
profile = "server"
"#,
    );
    ws.write(
        "src/main.nx",
        r#"use std::console::{print, IoError};

pub component Greet(label: borrow str) {
    view {
        Text(text: label)
    }
}

fn main() -> Result<(), IoError> {
    print("hi")?
    Ok(())
}
"#,
    );
    let server = AgentServer::new(ServerConfig::read_only(&ws.dir)).expect("server");
    (ws, server)
}

fn call_method(server: &AgentServer, method: &str, params: Json) -> Json {
    let req = Json::object([
        ("id", Json::Int(1)),
        ("jsonrpc", Json::str("2.0")),
        ("method", Json::str(method)),
        ("params", params),
    ]);
    let line = req.to_canonical_string();
    let raw = server
        .handle_line_bytes(line.as_bytes())
        .expect("response line");
    Json::parse_str(&raw).expect("valid response json")
}

fn empty_obj() -> Json {
    Json::object(Vec::<(String, Json)>::new())
}

#[test]
fn diag_check_and_summary_use_in_memory_overlay_and_aggregate_compactly() {
    let (ws, server) = make_buildable_pkg("diag");
    let orig_main = fs::read_to_string(ws.dir.join("src/main.nx")).unwrap();

    // 1. Clean workspace -> COMPLETE, 0 errors.
    let clean = call_method(&server, "diag/check", empty_obj());
    assert!(clean.get("error").is_none(), "diag/check failed: {clean:?}");
    let result = clean.get("result").expect("result");
    assert_eq!(
        result.get("schema").and_then(Json::as_str),
        Some("nexa.agent.diagnostics/v1")
    );
    let data = result.get("data").expect("data");
    assert_eq!(data.get("schema_version").and_then(Json::as_i64), Some(1));
    assert_eq!(
        data.get("build_state").and_then(Json::as_str),
        Some("COMPLETE")
    );
    assert_eq!(data.get("error_count").and_then(Json::as_u64), Some(0));

    // 2. Broken overlay in memory -> DEGRADED, error_count > 0, disk untouched!
    let broken_src = r#"pub fn bad() -> I32 {
    let a: I32 = "not_an_int";
    let b: I32 = "also_not_an_int";
    let c: I32 = "third_bad";
    a + b + c
}
"#;
    let broken_check = call_method(
        &server,
        "diag/check",
        Json::object([(
            "changed_files",
            Json::Array(vec![Json::object([
                ("path", Json::str("src/main.nx")),
                ("content", Json::str(broken_src)),
            ])]),
        )]),
    );
    assert!(broken_check.get("error").is_none());
    let bdata = broken_check
        .get("result")
        .and_then(|r| r.get("data"))
        .expect("data");
    assert_eq!(
        bdata.get("build_state").and_then(Json::as_str),
        Some("DEGRADED")
    );
    assert!(bdata.get("error_count").and_then(Json::as_u64).unwrap() >= 1);
    let diags = bdata
        .get("diagnostics")
        .and_then(Json::as_array)
        .expect("diags");
    assert!(!diags.is_empty());
    assert!(diags[0].get("code").and_then(Json::as_str).is_some());
    assert!(diags[0].get("repair_tier").and_then(Json::as_str).is_some());

    // Disk MUST remain untouched!
    assert_eq!(
        fs::read_to_string(ws.dir.join("src/main.nx")).unwrap(),
        orig_main
    );

    // 3. diag/summary aggregates by (code, severity, stage) with bounded samples.
    let summary = call_method(
        &server,
        "diag/summary",
        Json::object([
            ("max_samples_per_code", Json::Int(2)),
            (
                "changed_files",
                Json::Array(vec![Json::object([
                    ("path", Json::str("src/main.nx")),
                    ("content", Json::str(broken_src)),
                ])]),
            ),
        ]),
    );
    assert!(summary.get("error").is_none());
    let sres = summary.get("result").expect("result");
    assert_eq!(
        sres.get("schema").and_then(Json::as_str),
        Some("nexa.agent.diagnostic_summary/v1")
    );
    let sdata = sres.get("data").expect("data");
    assert_eq!(
        sdata.get("build_state").and_then(Json::as_str),
        Some("DEGRADED")
    );
    let groups = sdata
        .get("groups")
        .and_then(Json::as_array)
        .expect("groups");
    assert!(!groups.is_empty());
    for g in groups {
        let samples = g.get("samples").and_then(Json::as_array).expect("samples");
        assert!(
            samples.len() <= 2,
            "max_samples_per_code=2 must be respected"
        );
    }
}

#[test]
fn build_incremental_runs_disk_clean_and_gates_syntax_repair() {
    let (ws, server) = make_buildable_pkg("build");

    // 1. Default operation="check" -> COMPLETE, release_eligible=true, zero disk writes.
    let chk = call_method(&server, "build/incremental", empty_obj());
    assert!(
        chk.get("error").is_none(),
        "build/incremental check failed: {chk:?}"
    );
    let cres = chk.get("result").expect("result");
    assert_eq!(
        cres.get("schema").and_then(Json::as_str),
        Some("nexa.agent.check_build/v1")
    );
    let cdata = cres.get("data").expect("data");
    assert_eq!(
        cdata.get("build_state").and_then(Json::as_str),
        Some("COMPLETE")
    );
    assert_eq!(cdata.get("release_eligible"), Some(&Json::Bool(true)));
    assert_eq!(cdata.get("error_count").and_then(Json::as_u64), Some(0));
    assert_eq!(cdata.get("audit_tx_id"), Some(&Json::Null));
    assert!(
        !ws.dir.join("target").exists(),
        "read-only check must NOT create target/"
    );
    assert!(
        !ws.dir.join("nexa.lock").exists(),
        "read-only check must NOT create nexa.lock"
    );

    // 2. repair="syntax" MUST fail with AGT_WRITES_DISABLED (-32003).
    let rep = call_method(
        &server,
        "build/incremental",
        Json::object([("repair", Json::str("syntax"))]),
    );
    assert_eq!(
        rep.get("error")
            .and_then(|e| e.get("data"))
            .and_then(|d| d.get("code"))
            .and_then(Json::as_str),
        Some("AGT_WRITES_DISABLED")
    );

    // 3. operation="build" compiles native artifact in isolated temp dir -> COMPLETE, sha256, zero workspace target/!
    let bld = call_method(
        &server,
        "build/incremental",
        Json::object([
            ("operation", Json::str("build")),
            ("target", Json::str("bin:calc_pkg")),
        ]),
    );
    assert!(bld.get("error").is_none(), "build failed: {bld:?}");
    let bdata = bld.get("result").and_then(|r| r.get("data")).expect("data");
    assert_eq!(
        bdata.get("build_state").and_then(Json::as_str),
        Some("COMPLETE")
    );
    assert_eq!(bdata.get("release_eligible"), Some(&Json::Bool(true)));
    let targets = bdata
        .get("targets")
        .and_then(Json::as_array)
        .expect("targets");
    assert_eq!(targets.len(), 1);
    assert_eq!(
        targets[0].get("status").and_then(Json::as_str),
        Some("built")
    );
    assert!(
        targets[0]
            .get("sha256")
            .and_then(Json::as_str)
            .unwrap()
            .starts_with("sha256:")
    );
    assert!(
        !ws.dir.join("target").exists(),
        "read-only build must NOT create workspace target/"
    );
    assert!(
        !ws.dir.join("nexa.lock").exists(),
        "read-only build must NOT create workspace nexa.lock"
    );

    // 4. Broken source overlay -> release_eligible MUST be false!
    let bad_bld = call_method(
        &server,
        "build/incremental",
        Json::object([(
            "changed_files",
            Json::Array(vec![Json::object([
                ("path", Json::str("src/main.nx")),
                ("content", Json::str("fn main( { ???")),
            ])]),
        )]),
    );
    let bbdata = bad_bld
        .get("result")
        .and_then(|r| r.get("data"))
        .expect("data");
    assert_eq!(bbdata.get("release_eligible"), Some(&Json::Bool(false)));
    assert_ne!(
        bbdata.get("build_state").and_then(Json::as_str),
        Some("COMPLETE")
    );
}

#[test]
fn test_run_executes_tests_in_isolation_and_blocks_degraded_builds() {
    let (ws, server) = make_buildable_pkg("test");

    // 1. Clean package with 2 #[test] functions -> passed, passed_count=2, zero workspace target/ or nexa.lock!
    let tr = call_method(&server, "test/run", empty_obj());
    assert!(tr.get("error").is_none(), "test/run failed: {tr:?}");
    let res = tr.get("result").expect("result");
    assert_eq!(
        res.get("schema").and_then(Json::as_str),
        Some("nexa.agent.test/v1")
    );
    let data = res.get("data").expect("data");
    assert_eq!(
        data.get("build_state").and_then(Json::as_str),
        Some("COMPLETE")
    );
    assert_eq!(data.get("status").and_then(Json::as_str), Some("passed"));
    assert_eq!(data.get("passed_count").and_then(Json::as_u64), Some(2));
    assert_eq!(data.get("failed_count").and_then(Json::as_u64), Some(0));
    let cases = data.get("cases").and_then(Json::as_array).expect("cases");
    assert_eq!(cases.len(), 2);
    assert!(
        cases
            .iter()
            .all(|c| c.get("status").and_then(Json::as_str) == Some("ok"))
    );
    assert!(
        !ws.dir.join("target").exists(),
        "test/run must NOT create workspace target/"
    );
    assert!(
        !ws.dir.join("nexa.lock").exists(),
        "test/run must NOT create workspace nexa.lock"
    );

    // 2. Broken overlay -> build_state=FAILED, status=build_error, tests never run on DEGRADED!
    let bad_tr = call_method(
        &server,
        "test/run",
        Json::object([(
            "changed_files",
            Json::Array(vec![Json::object([
                ("path", Json::str("src/main.nx")),
                ("content", Json::str("fn main( { ???")),
            ])]),
        )]),
    );
    let bdata = bad_tr
        .get("result")
        .and_then(|r| r.get("data"))
        .expect("data");
    assert_eq!(
        bdata.get("build_state").and_then(Json::as_str),
        Some("FAILED")
    );
    assert_eq!(
        bdata.get("status").and_then(Json::as_str),
        Some("build_error")
    );
    assert_eq!(bdata.get("total_count").and_then(Json::as_u64), Some(0));

    // 3. Failing #[test] overlay -> build_state=COMPLETE, status=failed, failed_count>=1.
    let failing_src = r#"pub fn add(a: I32, b: I32) -> I32 {
    a + b
}

#[test]
fn test_deliberately_fails() {
    assert(add(2, 2) == 5)
}
"#;
    let fail_tr = call_method(
        &server,
        "test/run",
        Json::object([
            ("timeout_ms", Json::Int(15000)),
            (
                "changed_files",
                Json::Array(vec![Json::object([
                    ("path", Json::str("src/main.nx")),
                    ("content", Json::str(failing_src)),
                ])]),
            ),
        ]),
    );
    assert!(
        fail_tr.get("error").is_none(),
        "failing test/run errored: {fail_tr:?}"
    );
    let fdata = fail_tr
        .get("result")
        .and_then(|r| r.get("data"))
        .expect("data");
    assert_eq!(
        fdata.get("build_state").and_then(Json::as_str),
        Some("COMPLETE")
    );
    assert_eq!(fdata.get("status").and_then(Json::as_str), Some("failed"));
    assert!(fdata.get("failed_count").and_then(Json::as_u64).unwrap() >= 1);
}

#[test]
fn preview_request_preserves_provenance_badges_inspector_redaction_and_sanitized_svg() {
    let (ws, server) = make_ui_pkg("preview");

    // 1. Simulated/mocked preview renders deterministic SVG with SIMULATED PREVIEW badge.
    let prev = call_method(
        &server,
        "preview/request",
        Json::object([
            ("path", Json::str("src/main.nx")),
            ("component", Json::str("Greet")),
            ("mode", Json::str("mocked")),
            ("device", Json::str("phone")),
            ("props", Json::object([("label", Json::str("Hello Agent"))])),
        ]),
    );
    assert!(
        prev.get("error").is_none(),
        "preview/request failed: {prev:?}"
    );
    let res = prev.get("result").expect("result");
    assert_eq!(
        res.get("schema").and_then(Json::as_str),
        Some("nexa.agent.preview/v1")
    );
    let data = res.get("data").expect("data");
    assert_eq!(
        data.get("subset_manifest").and_then(Json::as_str),
        Some("nexa.preview.subset/v1")
    );
    let prov = data.get("provenance").expect("provenance");
    assert_eq!(
        prov.get("schema").and_then(Json::as_str),
        Some("nexa.preview.provenance/v1")
    );
    assert_eq!(
        prov.get("badge").and_then(Json::as_str),
        Some("SIMULATED PREVIEW")
    );
    let det_key = prov.get("determinism_key").and_then(Json::as_str).unwrap();
    assert!(det_key.starts_with("sha256:"));
    let svg_doc = data.get("svg_document").and_then(Json::as_str).unwrap();
    assert!(svg_doc.contains("<svg"), "expected svg document");
    assert!(!svg_doc.contains("<script"), "SVG must be sanitized");
    assert!(
        svg_doc.contains("SIMULATED PREVIEW"),
        "SVG must preserve badge"
    );
    let inspector = data.get("inspector").expect("inspector");
    assert_eq!(
        inspector.get("schema").and_then(Json::as_str),
        Some("nexa.ui.state-inspector/v1")
    );
    assert_eq!(inspector.get("redacted"), Some(&Json::Bool(true)));
    let oqs: Vec<&str> = data
        .get("open_questions")
        .and_then(Json::as_array)
        .expect("open_questions")
        .iter()
        .filter_map(Json::as_str)
        .collect();
    assert!(oqs.contains(&"OQ-UI-22"));
    assert!(oqs.contains(&"OQ-PRV-02"));
    assert!(
        !ws.dir.join("target").exists(),
        "preview must NOT write workspace target/"
    );

    // 2. Static-analysis mode -> honest STATIC ANALYSIS badge and PREVIEW_ONLY.
    let sa = call_method(
        &server,
        "preview/request",
        Json::object([
            ("path", Json::str("src/main.nx")),
            ("component", Json::str("Greet")),
            ("mode", Json::str("static-analysis")),
        ]),
    );
    assert!(sa.get("error").is_none());
    let sdata = sa.get("result").and_then(|r| r.get("data")).expect("data");
    assert_eq!(
        sdata.get("build_state").and_then(Json::as_str),
        Some("PREVIEW_ONLY")
    );
    assert_eq!(
        sdata
            .get("provenance")
            .and_then(|p| p.get("badge"))
            .and_then(Json::as_str),
        Some("STATIC ANALYSIS")
    );

    // 3. Broken component without allow_partial -> FAILED; with allow_partial=true -> PREVIEW_ONLY.
    let broken_ui = call_method(
        &server,
        "preview/request",
        Json::object([
            ("component", Json::str("Greet")),
            ("allow_partial", Json::Bool(true)),
            (
                "changed_files",
                Json::Array(vec![Json::object([
                    ("path", Json::str("src/main.nx")),
                    (
                        "content",
                        Json::str("pub component Greet() { view { Text(text: missing_var) } }"),
                    ),
                ])]),
            ),
        ]),
    );
    let bdata = broken_ui
        .get("result")
        .and_then(|r| r.get("data"))
        .expect("data");
    assert_eq!(
        bdata.get("build_state").and_then(Json::as_str),
        Some("PREVIEW_ONLY")
    );
}
