//! Integration tests for Step 3 operations:
//! `deps/graph`, `deps/slice`, `symbols/changed`, and `compat/check`.

use std::collections::BTreeMap;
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
            "nexa_agent_step3_{tag}_{}_{}",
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

fn make_pro_project(tag: &str) -> (TempWs, AgentServer) {
    let ws = TempWs::new(tag);
    ws.write(
        "nexa.toml",
        r#"[package]
name = "demo_pkg"
version = "0.1.0"
edition = "2027"
"#,
    );
    ws.write(
        "src/types.nx",
        r#"#[derive(Copy, Clone)]
pub struct Point {
    pub x: I32,
    pub y: I32,
}

pub enum Color {
    Red,
    Green,
}
"#,
    );
    ws.write(
        "src/math.nx",
        r#"use types::{Point};

pub fn add_points(a: Point, b: Point) -> Point {
    Point { x: a.x + b.x, y: a.y + b.y }
}

pub fn scale_x(p: Point, factor: I32) -> I32 {
    p.x * factor
}
"#,
    );
    ws.write(
        "src/main.nx",
        r#"pub mod types;
pub mod math;
use types::{Point};
use math::{add_points, scale_x};

fn main() -> I32 {
    let p1 = Point { x: 1, y: 2 };
    let p2 = Point { x: 3, y: 4 };
    let sum = add_points(p1, p2);
    scale_x(sum, 10)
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

#[test]
fn deps_graph_and_slice_trace_imports_calls_types_and_impact() {
    let (ws, server) = make_pro_project("deps");

    let graph_resp = call_method(
        &server,
        "deps/graph",
        Json::object([("depth", Json::Int(2))]),
    );
    assert!(
        graph_resp.get("error").is_none(),
        "unexpected error: {graph_resp:?}"
    );
    let result = graph_resp.get("result").expect("result");
    assert_eq!(
        result.get("schema").and_then(Json::as_str),
        Some("nexa.agent.deps/v1")
    );
    let data = result.get("data").expect("data");
    let nodes = data.get("nodes").and_then(Json::as_array).expect("nodes");
    let edges = data.get("edges").and_then(Json::as_array).expect("edges");
    assert!(!nodes.is_empty(), "expected nodes in graph");
    assert!(!edges.is_empty(), "expected edges in graph");

    let has_import = edges
        .iter()
        .any(|e| e.get("kind").and_then(Json::as_str) == Some("import"));
    let has_type_ref = edges
        .iter()
        .any(|e| e.get("kind").and_then(Json::as_str) == Some("type_ref"));
    let has_call = edges
        .iter()
        .any(|e| e.get("kind").and_then(Json::as_str) == Some("call"));
    assert!(has_import, "expected import edges in graph: {edges:?}");
    assert!(has_type_ref, "expected type_ref edges in graph: {edges:?}");
    assert!(has_call, "expected call edges in graph: {edges:?}");

    // Invalid direction rejected.
    let bad_dir = call_method(
        &server,
        "deps/graph",
        Json::object([("direction", Json::str("sideways"))]),
    );
    assert!(bad_dir.get("error").is_some());
    assert_eq!(
        bad_dir
            .get("error")
            .and_then(|e| e.get("data"))
            .and_then(|d| d.get("code"))
            .and_then(Json::as_str),
        Some("AGT_INVALID_PARAMS")
    );

    // deps/slice with missing seeds -> AGT_INVALID_PARAMS.
    let bad_slice = call_method(
        &server,
        "deps/slice",
        Json::object(Vec::<(String, Json)>::new()),
    );
    assert!(bad_slice.get("error").is_some());
    assert_eq!(
        bad_slice
            .get("error")
            .and_then(|e| e.get("data"))
            .and_then(|d| d.get("code"))
            .and_then(Json::as_str),
        Some("AGT_INVALID_PARAMS")
    );

    // deps/slice around `Point` should include inbound users (`add_points`, `scale_x`, `main`) and related files.
    let slice_resp = call_method(
        &server,
        "deps/slice",
        Json::object([
            ("qualified_names", Json::Array(vec![Json::str("Point")])),
            ("include_reverse", Json::Bool(true)),
            ("max_depth", Json::Int(2)),
        ]),
    );
    assert!(
        slice_resp.get("error").is_none(),
        "unexpected slice error: {slice_resp:?}"
    );
    let sdata = slice_resp
        .get("result")
        .and_then(|r| r.get("data"))
        .expect("data");
    let rel_files: Vec<&str> = sdata
        .get("related_files")
        .and_then(Json::as_array)
        .expect("related_files")
        .iter()
        .filter_map(Json::as_str)
        .collect();
    assert!(rel_files.contains(&"src/types.nx"), "got {rel_files:?}");
    assert!(rel_files.contains(&"src/math.nx"), "got {rel_files:?}");
    assert!(rel_files.contains(&"src/main.nx"), "got {rel_files:?}");

    // Verify zero disk mutations even when using changed_files overlay.
    let orig_types = fs::read_to_string(ws.dir.join("src/types.nx")).unwrap();
    let _ = call_method(
        &server,
        "deps/slice",
        Json::object([(
            "changed_files",
            Json::Array(vec![Json::object([
                ("path", Json::str("src/types.nx")),
                (
                    "content",
                    Json::str("pub struct Point { pub x: I32, pub y: I32 }\n"),
                ),
            ])]),
        )]),
    );
    assert_eq!(
        fs::read_to_string(ws.dir.join("src/types.nx")).unwrap(),
        orig_types
    );
}

#[test]
fn symbols_changed_stateless_and_session_digest_omit_unchanged_files() {
    let (ws, server) = make_pro_project("changed");

    // Discover first to populate session baseline cache.
    let disc = call_method(
        &server,
        "project/discover",
        Json::object(Vec::<(String, Json)>::new()),
    );
    assert!(disc.get("error").is_none(), "discover failed: {disc:?}");
    let base_digest = disc
        .get("result")
        .and_then(|r| r.get("data"))
        .and_then(|d| d.get("workspace_digest"))
        .and_then(Json::as_str)
        .expect("workspace_digest")
        .to_string();
    let base_digest_raw = base_digest
        .strip_prefix("sha256:")
        .unwrap_or(&base_digest)
        .to_string();

    // Stateless baseline_files: only modify src/math.nx (change body of scale_x, change signature of add_points, add helper).
    let orig_math = fs::read_to_string(ws.dir.join("src/math.nx")).unwrap();
    let modified_math = r#"use types::{Point};

pub fn add_points(a: Point, b: Point, c: Point) -> Point {
    Point { x: a.x + b.x + c.x, y: a.y + b.y + c.y }
}

pub fn scale_x(p: Point, factor: I32) -> I32 {
    (p.x + 1) * factor
}

pub fn brand_new_helper(v: I32) -> I32 {
    v + 42
}
"#;

    let resp = call_method(
        &server,
        "symbols/changed",
        Json::object([
            (
                "baseline_files",
                Json::Array(vec![Json::object([
                    ("path", Json::str("src/math.nx")),
                    ("content", Json::str(orig_math.as_str())),
                ])]),
            ),
            (
                "changed_files",
                Json::Array(vec![Json::object([
                    ("path", Json::str("src/math.nx")),
                    ("content", Json::str(modified_math)),
                ])]),
            ),
        ]),
    );
    assert!(resp.get("error").is_none(), "changed failed: {resp:?}");
    let result = resp.get("result").expect("result");
    assert_eq!(
        result.get("schema").and_then(Json::as_str),
        Some("nexa.agent.changed_symbols/v1")
    );
    let data = result.get("data").expect("data");
    let changed_files = data
        .get("changed_files")
        .and_then(Json::as_array)
        .expect("changed_files");
    assert_eq!(
        changed_files.len(),
        1,
        "unchanged files (types.nx, main.nx) MUST be omitted: {changed_files:?}"
    );
    assert_eq!(
        changed_files[0].get("path").and_then(Json::as_str),
        Some("src/math.nx")
    );

    let syms = changed_files[0]
        .get("symbols")
        .and_then(Json::as_array)
        .expect("symbols");
    let changes: BTreeMap<&str, &str> = syms
        .iter()
        .filter_map(|s| {
            Some((
                s.get("qualified_name")?.as_str()?,
                s.get("change")?.as_str()?,
            ))
        })
        .collect();
    assert_eq!(
        changes.get("math::add_points"),
        Some(&"signature_changed"),
        "syms={syms:?}"
    );
    assert_eq!(changes.get("math::scale_x"), Some(&"body_changed"));
    assert_eq!(changes.get("math::brand_new_helper"), Some(&"added"));

    // Now test session-cached baseline_digest lookup after editing disk in temp dir.
    ws.write("src/math.nx", modified_math);
    let resp_cached = call_method(
        &server,
        "symbols/changed",
        Json::object([("baseline_digest", Json::str(base_digest_raw.as_str()))]),
    );
    assert!(
        resp_cached.get("error").is_none(),
        "cached changed failed: {resp_cached:?}"
    );
    let cdata = resp_cached
        .get("result")
        .and_then(|r| r.get("data"))
        .expect("data");
    let cfiles = cdata
        .get("changed_files")
        .and_then(Json::as_array)
        .expect("changed_files");
    assert_eq!(cfiles.len(), 1);
    assert_eq!(
        cfiles[0].get("path").and_then(Json::as_str),
        Some("src/math.nx")
    );
    // Reverse impact should include `main`.
    let impacted: Vec<&str> = cdata
        .get("impacted_symbols")
        .and_then(Json::as_array)
        .expect("impacted_symbols")
        .iter()
        .filter_map(|i| i.get("qualified_name").and_then(Json::as_str))
        .collect();
    assert!(
        impacted.contains(&"main"),
        "expected main in impacted_symbols, got {impacted:?}"
    );
}

#[test]
fn compat_check_audits_frozen_core_gates_api_diff_and_nidl() {
    let (ws, server) = make_pro_project("compat");

    // 1. Clean workspace with baseline -> compatible: true, honest claim scope.
    let base_math = fs::read_to_string(ws.dir.join("src/math.nx")).unwrap();
    let ok_resp = call_method(
        &server,
        "compat/check",
        Json::object([(
            "baseline_files",
            Json::Array(vec![Json::object([
                ("path", Json::str("src/math.nx")),
                ("content", Json::str(base_math.as_str())),
            ])]),
        )]),
    );
    assert!(ok_resp.get("error").is_none(), "compat failed: {ok_resp:?}");
    let result = ok_resp.get("result").expect("result");
    let data = result.get("data").expect("data");
    assert_eq!(
        result.get("schema").and_then(Json::as_str),
        Some("nexa.agent.compat/v1")
    );
    assert_eq!(
        data.get("compatible"),
        Some(&Json::Bool(true)),
        "expected clean workspace compatible, got: {data:?}"
    );
    assert_eq!(
        data.get("arbitrary_production_claim"),
        Some(&Json::Bool(false))
    );
    assert_eq!(
        data.get("claim_scope").and_then(Json::as_str),
        Some("static_compatibility_and_frozen_core_gate_audit")
    );

    // 2. Breaking API signature change detected against baseline.
    let breaking_overlay = "use types::{Point};\npub fn add_points(a: Point) -> Point { a }\n";
    let break_resp = call_method(
        &server,
        "compat/check",
        Json::object([
            (
                "baseline_files",
                Json::Array(vec![Json::object([
                    ("path", Json::str("src/math.nx")),
                    ("content", Json::str(base_math.as_str())),
                ])]),
            ),
            (
                "changed_files",
                Json::Array(vec![Json::object([
                    ("path", Json::str("src/math.nx")),
                    ("content", Json::str(breaking_overlay)),
                ])]),
            ),
        ]),
    );
    assert!(
        break_resp.get("error").is_none(),
        "compat break failed: {break_resp:?}"
    );
    let bdata = break_resp
        .get("result")
        .and_then(|r| r.get("data"))
        .expect("data");
    assert_eq!(bdata.get("compatible"), Some(&Json::Bool(false)));
    let bchanges = bdata
        .get("breaking_changes")
        .and_then(Json::as_array)
        .expect("breaking_changes");
    assert!(!bchanges.is_empty());

    // 3. Frozen-core gates (`async_codegen_gate` & `unsafe_ffi_gate`) reported honestly.
    let gate_overlay = r#"pub async fn fetch_data() -> I32 { 1 }
pub extern "C" {
    fn c_raw(x: I32) -> I32;
}
"#;
    let gate_resp = call_method(
        &server,
        "compat/check",
        Json::object([(
            "changed_files",
            Json::Array(vec![Json::object([
                ("path", Json::str("src/gated.nx")),
                ("content", Json::str(gate_overlay)),
            ])]),
        )]),
    );
    assert!(
        gate_resp.get("error").is_none(),
        "compat gate failed: {gate_resp:?}"
    );
    let gdata = gate_resp
        .get("result")
        .and_then(|r| r.get("data"))
        .expect("data");
    let triggered: Vec<&str> = gdata
        .get("core_gates")
        .and_then(|c| c.get("triggered"))
        .and_then(Json::as_array)
        .expect("triggered")
        .iter()
        .filter_map(Json::as_str)
        .collect();
    assert!(
        triggered.contains(&"async_codegen_gate"),
        "got {triggered:?}"
    );
    assert!(triggered.contains(&"unsafe_ffi_gate"), "got {triggered:?}");

    // 4. Parse error makes compatible: false.
    let parse_err_resp = call_method(
        &server,
        "compat/check",
        Json::object([(
            "changed_files",
            Json::Array(vec![Json::object([
                ("path", Json::str("src/broken.nx")),
                ("content", Json::str("pub fn broken( { ???")),
            ])]),
        )]),
    );
    let pdata = parse_err_resp
        .get("result")
        .and_then(|r| r.get("data"))
        .expect("data");
    assert_eq!(pdata.get("compatible"), Some(&Json::Bool(false)));
}

#[test]
fn symbols_changed_removed_moved_and_nidl_compat_breaking() {
    let (ws, server) = make_pro_project("moved_nidl");

    // Missing baseline_files and baseline_digest -> AGT_INVALID_PARAMS.
    let missing = call_method(
        &server,
        "symbols/changed",
        Json::object(Vec::<(String, Json)>::new()),
    );
    assert_eq!(
        missing
            .get("error")
            .and_then(|e| e.get("data"))
            .and_then(|d| d.get("code"))
            .and_then(Json::as_str),
        Some("AGT_INVALID_PARAMS")
    );

    // Remove `scale_x` from src/math.nx in overlay -> reported as `removed`.
    let orig_math = fs::read_to_string(ws.dir.join("src/math.nx")).unwrap();
    let resp = call_method(
        &server,
        "symbols/changed",
        Json::object([
            (
                "baseline_files",
                Json::Array(vec![Json::object([
                    ("path", Json::str("src/math.nx")),
                    ("content", Json::str(orig_math.as_str())),
                ])]),
            ),
            (
                "changed_files",
                Json::Array(vec![Json::object([
                    ("path", Json::str("src/math.nx")),
                    (
                        "content",
                        Json::str(
                            "use types::{Point};\npub fn add_points(a: Point, b: Point) -> Point { Point { x: a.x + b.x, y: a.y + b.y } }\n",
                        ),
                    ),
                ])]),
            ),
        ]),
    );
    assert!(resp.get("error").is_none(), "removed diff failed: {resp:?}");
    let syms = resp
        .get("result")
        .and_then(|r| r.get("data"))
        .and_then(|d| d.get("changed_files"))
        .and_then(Json::as_array)
        .and_then(|a| a.first())
        .and_then(|f| f.get("symbols"))
        .and_then(Json::as_array)
        .expect("symbols");
    assert!(
        syms.iter().any(|s| {
            s.get("qualified_name").and_then(Json::as_str) == Some("math::scale_x")
                && s.get("change").and_then(Json::as_str) == Some("removed")
        }),
        "expected math::scale_x removed, got {syms:?}"
    );

    // NIDL contract breaking change detected by compat/check.
    let base_nidl = r#"nidl 0.1;
package api:demo@1.0.0;
interface calc @1.0.0 {
    #[symbol = "demo_add"]
    add(a: i32, b: i32) -> i32;
}
"#;
    let broken_nidl = r#"nidl 0.1;
package api:demo@1.0.0;
interface calc @1.0.0 {
    #[symbol = "demo_add"]
    add(a: i64, b: i32) -> i32;
}
"#;
    let nidl_resp = call_method(
        &server,
        "compat/check",
        Json::object([
            (
                "baseline_files",
                Json::Array(vec![Json::object([
                    ("path", Json::str("idl/demo.nidl")),
                    ("content", Json::str(base_nidl)),
                ])]),
            ),
            (
                "changed_files",
                Json::Array(vec![Json::object([
                    ("path", Json::str("idl/demo.nidl")),
                    ("content", Json::str(broken_nidl)),
                ])]),
            ),
        ]),
    );
    assert!(
        nidl_resp.get("error").is_none(),
        "nidl compat failed: {nidl_resp:?}"
    );
    let ndata = nidl_resp
        .get("result")
        .and_then(|r| r.get("data"))
        .expect("data");
    assert_eq!(
        ndata.get("compatible"),
        Some(&Json::Bool(false)),
        "ndata={ndata:?}"
    );
    let nidl_reports = ndata
        .get("nidl_reports")
        .and_then(Json::as_array)
        .expect("nidl_reports");
    assert_eq!(nidl_reports.len(), 1);
    assert_eq!(
        nidl_reports[0].get("compatible"),
        Some(&Json::Bool(false)),
        "ndata={ndata:?}"
    );
}
