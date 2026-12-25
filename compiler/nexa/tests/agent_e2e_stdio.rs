//! End-to-end stdio subprocess, security boundary, and context-budget golden
//! tests for `nexa agent serve` (Phase 11B Step 5; `AGENT_API.md` §2–§7).

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use nexa_agent::json::Json;

struct TempProject {
    dir: PathBuf,
}

impl TempProject {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "nexa_agent_e2e_{tag}_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("src")).unwrap();
        Self { dir }
    }

    fn write(&self, rel: &str, content: &str) {
        let p = self.dir.join(rel);
        if let Some(parent) = p.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(p, content).unwrap();
    }
}

impl Drop for TempProject {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn run_stdio_session(root: &Path, extra_args: &[&str], payload: &[u8]) -> (Vec<u8>, Vec<u8>, i32) {
    let bin = env!("CARGO_BIN_EXE_nexa");
    let mut args = vec!["agent", "serve", "--root", root.to_str().unwrap()];
    args.extend_from_slice(extra_args);

    let mut child = Command::new(bin)
        .args(&args)
        .env("NEXA_AGENT_ALLOW_WRITES", "1")
        .env("NEXA_AGENT_ROOT", "/")
        .env("NEXA_AGENT_UNRESTRICTED", "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn nexa agent serve");

    {
        let mut stdin = child.stdin.take().expect("stdin piped");
        stdin.write_all(payload).expect("write stdin");
    }
    let output = child.wait_with_output().expect("wait nexa agent serve");
    (
        output.stdout,
        output.stderr,
        output.status.code().unwrap_or(-1),
    )
}

fn parse_ndjson_lines(stdout: &[u8]) -> Vec<(String, Json)> {
    let text = std::str::from_utf8(stdout).expect("stdout must be valid UTF-8");
    text.lines()
        .map(|line| {
            let parsed =
                Json::parse_str(line).expect("every stdout line must be valid RFC 8259 JSON");
            assert_eq!(
                parsed.get("jsonrpc").and_then(Json::as_str),
                Some("2.0"),
                "every stdout line must be JSON-RPC 2.0 (zero stdout pollution): {line}"
            );
            (line.to_string(), parsed)
        })
        .collect()
}

fn make_rich_workspace(tag: &str) -> TempProject {
    let p = TempProject::new(tag);
    p.write(
        "nexa.toml",
        r#"[package]
name = "demo_ws"
version = "0.1.0"
edition = "2027"
surface = "compact"

[targets]
bin = [{ name = "demo_ws", path = "src/main.nx" }]

[runtime]
profile = "server"
"#,
    );
    p.write(
        "contracts/calc.nidl",
        r#"nidl 0.1;

@1.0.0
interface Calc {
    fn add(a: i32, b: i32) -> i32;
}
"#,
    );
    p.write(
        "src/math.nx",
        r#"pub struct Point {
    pub x: I32,
    pub y: I32,
}

pub fn add_points(a: borrow Point, b: borrow Point) -> Point {
    Point { x: a.x + b.x, y: a.y + b.y }
}

fn internal_scale(p: borrow Point) -> I32 {
    p.x * 2 + p.y
}
"#,
    );
    p.write(
        "src/ui.nx",
        r#"pub component Badge(label: borrow str) {
    view {
        Text(text: label)
    }
}
"#,
    );
    p.write(
        "src/main.nx",
        r#"mod math;
mod ui;
use std::console::{print, IoError};
use math::{Point, add_points};

pub fn compute() -> I32 {
    let p = add_points(Point { x: 1, y: 2 }, Point { x: 3, y: 4 });
    p.x + p.y
}

fn main() -> Result<(), IoError> {
    print("hello")?
    Ok(())
}

#[test]
fn test_compute() {
    assert(compute() == 10)
}
"#,
    );
    p.write(".env", "SECRET_KEY=sk-live-super-secret-value\n");
    p.write(
        "id_rsa.pem",
        "-----BEGIN PRIVATE KEY-----\nMIIBVQ==\n-----END PRIVATE KEY-----\n",
    );
    p
}

fn req_line(id: i64, method: &str, params: Json) -> String {
    Json::object([
        ("id", Json::int(id)),
        ("jsonrpc", Json::str("2.0")),
        ("method", Json::str(method)),
        ("params", params),
    ])
    .to_canonical_string()
        + "\n"
}

fn empty_obj() -> Json {
    Json::object(Vec::<(String, Json)>::new())
}

#[test]
fn e2e_stdio_exercises_all_17_methods_with_zero_stdout_pollution_and_zero_disk_writes() {
    let proj = make_rich_workspace("all17");
    let orig_main = fs::read_to_string(proj.dir.join("src/main.nx")).unwrap();

    let mut input = String::new();
    // Notification (no id) -> emits zero response lines.
    input.push_str("{\"jsonrpc\":\"2.0\",\"method\":\"agent/capabilities\",\"params\":{}}\n");
    // 1. agent/capabilities
    input.push_str(&req_line(1, "agent/capabilities", empty_obj()));
    // 2. project/discover (anti-dumping: no include_files -> files omitted)
    input.push_str(&req_line(2, "project/discover", empty_obj()));
    // 3. project/symbols (list view)
    input.push_str(&req_line(3, "project/symbols", empty_obj()));
    // 4. project/symbols (view=outline -> nexa.agent.outline/v1)
    input.push_str(&req_line(
        4,
        "project/symbols",
        Json::object([("view", Json::str("outline"))]),
    ));
    // 5. symbol/summary (W2 #1)
    input.push_str(&req_line(
        5,
        "symbol/summary",
        Json::object([(
            "qualified_names",
            Json::Array(vec![Json::str("compute"), Json::str("math::add_points")]),
        )]),
    ));
    // 6. symbol/inspect (default view)
    input.push_str(&req_line(
        6,
        "symbol/inspect",
        Json::object([("qualified_name", Json::str("math::add_points"))]),
    ));
    // 7. symbols/api_view (W2 #5)
    input.push_str(&req_line(7, "symbols/api_view", empty_obj()));
    // 8. type/inspect
    input.push_str(&req_line(
        8,
        "type/inspect",
        Json::object([("name", Json::str("Point"))]),
    ));
    // 9. source/range (W2 #7)
    input.push_str(&req_line(
        9,
        "source/range",
        Json::object([
            ("path", Json::str("src/math.nx")),
            ("start_line", Json::int(1)),
            ("end_line", Json::int(5)),
        ]),
    ));
    // 10. deps/graph
    input.push_str(&req_line(10, "deps/graph", empty_obj()));
    // 11. deps/slice (W2 #3)
    input.push_str(&req_line(
        11,
        "deps/slice",
        Json::object([
            ("qualified_names", Json::Array(vec![Json::str("compute")])),
            ("max_depth", Json::int(2)),
        ]),
    ));
    // 12. symbols/changed (W2 #6 — explicit baseline_files comparing prev vs current)
    input.push_str(&req_line(
        12,
        "symbols/changed",
        Json::object([(
            "baseline_files",
            Json::Array(vec![Json::object([
                ("path", Json::str("src/math.nx")),
                (
                    "content",
                    Json::str("pub fn add_points(a: I32, b: I32) -> I32 = a + b\n"),
                ),
            ])]),
        )]),
    ));
    // 13. compat/check
    input.push_str(&req_line(13, "compat/check", empty_obj()));
    // 14. diag/check
    input.push_str(&req_line(14, "diag/check", empty_obj()));
    // 15. diag/summary (W2 #4)
    input.push_str(&req_line(15, "diag/summary", empty_obj()));
    // 16. build/incremental
    input.push_str(&req_line(
        16,
        "build/incremental",
        Json::object([("operation", Json::str("check"))]),
    ));
    // 17. test/run
    input.push_str(&req_line(17, "test/run", empty_obj()));
    // 18. preview/request
    input.push_str(&req_line(
        18,
        "preview/request",
        Json::object([
            ("path", Json::str("src/ui.nx")),
            ("component", Json::str("Badge")),
            ("mode", Json::str("mocked")),
            ("props", Json::object([("label", Json::str("Nexa"))])),
        ]),
    ));
    // 19. Mutating call -> AGT_WRITES_DISABLED
    input.push_str(&req_line(19, "patch/apply", empty_obj()));

    let (stdout, stderr, code) = run_stdio_session(&proj.dir, &["--offline"], input.as_bytes());
    assert_eq!(
        code,
        0,
        "expected clean exit 0; stderr: {}",
        String::from_utf8_lossy(&stderr)
    );
    let responses = parse_ndjson_lines(&stdout);
    assert_eq!(
        responses.len(),
        19,
        "expected 19 responses (notification emits 0)"
    );

    let expected_schemas = [
        (1, "nexa.agent.capabilities/v1"),
        (2, "nexa.agent.project/v1"),
        (3, "nexa.agent.symbols/v1"),
        (4, "nexa.agent.outline/v1"),
        (5, "nexa.agent.symbol_summary/v1"),
        (6, "nexa.agent.symbol_inspect/v1"),
        (7, "nexa.agent.api_signatures/v1"),
        (8, "nexa.agent.type_inspect/v1"),
        (9, "nexa.agent.source_range/v1"),
        (10, "nexa.agent.deps/v1"),
        (11, "nexa.agent.dep_slice/v1"),
        (12, "nexa.agent.changed_symbols/v1"),
        (13, "nexa.agent.compat/v1"),
        (14, "nexa.agent.diagnostics/v1"),
        (15, "nexa.agent.diagnostic_summary/v1"),
        (16, "nexa.agent.check_build/v1"),
        (17, "nexa.agent.test/v1"),
        (18, "nexa.agent.preview/v1"),
    ];

    for (idx, (exp_id, exp_schema)) in expected_schemas.iter().enumerate() {
        let resp = &responses[idx].1;
        assert_eq!(resp.get("id"), Some(&Json::int(*exp_id)));
        let result = resp.get("result").unwrap_or_else(|| {
            panic!("request id={exp_id} ({exp_schema}) errored: {resp:?}");
        });
        assert!(
            result.get("ok").is_none(),
            "success envelope must NOT include legacy `ok` key"
        );
        assert_eq!(
            result.get("schema").and_then(Json::as_str),
            Some(*exp_schema)
        );
        assert_eq!(
            result.get("workspace_root").and_then(Json::as_str),
            Some(".")
        );
        assert!(
            result
                .get("compiler_version")
                .and_then(Json::as_str)
                .is_some()
        );
        assert_eq!(result.get("truncated"), Some(&Json::Bool(false)));
        assert_eq!(result.get("next_cursor"), Some(&Json::Null));
        let snap = result.get("snapshot").expect("snapshot");
        assert!(
            snap.get("workspace_digest")
                .and_then(Json::as_str)
                .unwrap()
                .starts_with("sha256:")
        );
        assert!(
            snap.get("input_fingerprint")
                .and_then(Json::as_str)
                .unwrap()
                .starts_with("sha256:")
        );
    }

    // project/discover without include_files MUST NOT dump file list!
    let disc_data = responses[1].1["result"]["data"].as_object().unwrap();
    assert!(
        !disc_data.contains_key("files"),
        "project/discover must not dump files unless requested"
    );

    // Request 19 must be AGT_WRITES_DISABLED (-32003).
    let err19 = &responses[18].1["error"];
    assert_eq!(err19["code"], Json::Int(-32003));
    assert_eq!(err19["data"]["code"].as_str(), Some("AGT_WRITES_DISABLED"));

    // Disk MUST remain completely untouched!
    assert_eq!(
        fs::read_to_string(proj.dir.join("src/main.nx")).unwrap(),
        orig_main
    );
    assert!(
        !proj.dir.join("target").exists(),
        "stdio session must NOT create target/"
    );
    assert!(
        !proj.dir.join("nexa.lock").exists(),
        "stdio session must NOT create nexa.lock"
    );
}

#[test]
fn e2e_stdio_security_boundary_and_env_isolation() {
    let proj = make_rich_workspace("security");
    // Plant symlink escape inside workspace (Unix).
    #[cfg(unix)]
    {
        let _ = std::os::unix::fs::symlink("/etc/passwd", proj.dir.join("src/escape.nx"));
    }

    let mut payload = Vec::new();
    // 1. Capabilities under hostile env NEXA_AGENT_ALLOW_WRITES=1 must stay read_only.
    payload.extend_from_slice(req_line(1, "agent/capabilities", empty_obj()).as_bytes());
    // 2. Write call must fail with AGT_WRITES_DISABLED.
    payload.extend_from_slice(req_line(2, "patch/apply", empty_obj()).as_bytes());
    // 3. Path traversal -> AGT_PATH_ESCAPE.
    payload.extend_from_slice(
        req_line(
            3,
            "source/range",
            Json::object([
                ("path", Json::str("../outside.nx")),
                ("start_line", Json::int(1)),
                ("end_line", Json::int(2)),
            ]),
        )
        .as_bytes(),
    );
    // 4. Absolute path -> AGT_PATH_ESCAPE.
    payload.extend_from_slice(
        req_line(
            4,
            "source/range",
            Json::object([
                ("path", Json::str("/etc/passwd")),
                ("start_line", Json::int(1)),
                ("end_line", Json::int(2)),
            ]),
        )
        .as_bytes(),
    );
    // 5. Secret file `.env` -> AGT_SECRET_REDACTED.
    payload.extend_from_slice(
        req_line(
            5,
            "source/range",
            Json::object([
                ("path", Json::str(".env")),
                ("start_line", Json::int(1)),
                ("end_line", Json::int(2)),
            ]),
        )
        .as_bytes(),
    );
    // 6. Secret PEM file -> AGT_SECRET_REDACTED.
    payload.extend_from_slice(
        req_line(
            6,
            "source/range",
            Json::object([
                ("path", Json::str("id_rsa.pem")),
                ("start_line", Json::int(1)),
                ("end_line", Json::int(2)),
            ]),
        )
        .as_bytes(),
    );
    // 7. Symlink escape -> AGT_PATH_ESCAPE (on Unix).
    #[cfg(unix)]
    payload.extend_from_slice(
        req_line(
            7,
            "source/range",
            Json::object([
                ("path", Json::str("src/escape.nx")),
                ("start_line", Json::int(1)),
                ("end_line", Json::int(2)),
            ]),
        )
        .as_bytes(),
    );
    // 8. Duplicate JSON keys -> AGT_INVALID_REQUEST.
    payload.extend_from_slice(
        b"{\"jsonrpc\":\"2.0\",\"id\":8,\"method\":\"agent/capabilities\",\"method\":\"agent/capabilities\"}\n",
    );
    // 9. Nesting depth > 64 -> AGT_INVALID_REQUEST.
    let deep = format!(
        "{{\"jsonrpc\":\"2.0\",\"id\":9,\"method\":\"agent/capabilities\",\"params\":{{\"a\":{}{}}}}}\n",
        "[".repeat(65),
        "]".repeat(65)
    );
    payload.extend_from_slice(deep.as_bytes());
    // 10. Oversized > 1 MiB line -> AGT_PAYLOAD_TOO_LARGE, then loop recovers!
    payload.extend_from_slice(
        b"{\"jsonrpc\":\"2.0\",\"id\":10,\"method\":\"agent/capabilities\",\"params\":{\"x\":\"",
    );
    payload.resize(payload.len() + 1_048_600, b'z');
    payload.extend_from_slice(b"\"}}\n");
    // 11. Valid request AFTER malformed/oversized inputs MUST still succeed!
    payload.extend_from_slice(
        req_line(
            11,
            "source/range",
            Json::object([
                ("path", Json::str("src/math.nx")),
                ("start_line", Json::int(1)),
                ("end_line", Json::int(3)),
                (
                    "changed_files",
                    Json::Array(vec![Json::object([
                        ("path", Json::str("src/math.nx")),
                        ("content", Json::str("pub const api_key = \"sk-secret-123456\"\npub fn ok() -> I32 = 1\n")),
                    ])]),
                ),
            ]),
        )
        .as_bytes(),
    );

    let (stdout, _stderr, code) = run_stdio_session(&proj.dir, &["--offline"], &payload);
    assert_eq!(code, 0);
    let responses = parse_ndjson_lines(&stdout);
    // Per JSON-RPC 2.0 §5, JSON parse / framing errors (duplicate keys, depth>64, >1 MiB line)
    // return `id: null`; well-formed requests echo their numeric `id`.
    let by_id = |id: i64| -> &Json {
        responses
            .iter()
            .map(|(_, j)| j)
            .find(|j| j.get("id") == Some(&Json::int(id)))
            .unwrap_or_else(|| panic!("missing response for id={id}"))
    };
    let null_id_errs: Vec<&Json> = responses
        .iter()
        .map(|(_, j)| j)
        .filter(|j| j.get("id") == Some(&Json::Null))
        .collect();
    assert_eq!(
        null_id_errs.len(),
        3,
        "expected 3 parse/overflow errors with id=null"
    );

    // Hostile env vars MUST NOT enable writes!
    assert_eq!(
        by_id(1)["result"]["data"]["session_mode"].as_str(),
        Some("read_only")
    );
    assert_eq!(
        by_id(1)["result"]["data"]["write_policy"]["writes_enabled"],
        Json::Bool(false)
    );
    assert_eq!(
        by_id(2)["error"]["data"]["code"].as_str(),
        Some("AGT_WRITES_DISABLED")
    );
    assert_eq!(
        by_id(3)["error"]["data"]["code"].as_str(),
        Some("AGT_PATH_ESCAPE")
    );
    assert_eq!(
        by_id(4)["error"]["data"]["code"].as_str(),
        Some("AGT_PATH_ESCAPE")
    );
    assert_eq!(
        by_id(5)["error"]["data"]["code"].as_str(),
        Some("AGT_SECRET_REDACTED")
    );
    assert_eq!(
        by_id(6)["error"]["data"]["code"].as_str(),
        Some("AGT_SECRET_REDACTED")
    );
    #[cfg(unix)]
    assert_eq!(
        by_id(7)["error"]["data"]["code"].as_str(),
        Some("AGT_PATH_ESCAPE")
    );
    assert!(
        null_id_errs
            .iter()
            .filter(|j| j["error"]["data"]["code"].as_str() == Some("AGT_INVALID_REQUEST"))
            .count()
            >= 2
    );
    assert!(
        null_id_errs
            .iter()
            .any(|j| j["error"]["data"]["code"].as_str() == Some("AGT_PAYLOAD_TOO_LARGE"))
    );

    // Server recovered and redacted inline secret in response 11!
    let excerpt = by_id(11)["result"]["data"]["text"].as_str().unwrap();
    assert!(
        excerpt.contains("[REDACTED]"),
        "secret literal must be redacted: {excerpt}"
    );
    assert!(
        !excerpt.contains("sk-secret-123456"),
        "raw secret must NEVER leak: {excerpt}"
    );

    // --allow-writes in Phase 11D activates write_enabled mode and validates empty patch/apply params (-32602) without mutating disk.
    let aw_payload = format!(
        "{}{}",
        req_line(1, "agent/capabilities", empty_obj()),
        req_line(2, "patch/apply", empty_obj())
    );
    let (aw_out, _aw_err, aw_code) = run_stdio_session(
        &proj.dir,
        &["--allow-writes", "--offline"],
        aw_payload.as_bytes(),
    );
    assert_eq!(aw_code, 0);
    let aw_resps = parse_ndjson_lines(&aw_out);
    assert_eq!(
        aw_resps[0].1["result"]["data"]["session_mode"].as_str(),
        Some("write_enabled")
    );
    assert_eq!(
        aw_resps[0].1["result"]["data"]["write_policy"]["writes_enabled"],
        Json::Bool(true)
    );
    assert_eq!(aw_resps[1].1["error"]["code"], Json::Int(-32602));
    assert_eq!(
        aw_resps[1].1["error"]["data"]["code"].as_str(),
        Some("AGT_INVALID_PARAMS")
    );
}

#[test]
fn e2e_stdio_context_budget_golden_anti_dumping_and_token_efficiency() {
    let proj = TempProject::new("budget_golden");
    proj.write(
        "nexa.toml",
        r#"[package]
name = "big_ws"
version = "0.1.0"
edition = "2027"
surface = "compact"

[targets]
lib = { name = "big_ws", path = "src/lib.nx" }

[runtime]
profile = "core"
"#,
    );

    let mut lib_mods = String::new();
    let mut total_raw_source_bytes = 0usize;
    for m in 0..6usize {
        lib_mods.push_str(&format!("pub mod mod{m};\n"));
        let mut body = String::new();
        body.push_str("pub struct Record {\n    pub id: I32,\n}\n");
        for f in 0..20usize {
            let vis = if f < 3 { "pub " } else { "" };
            body.push_str(&format!(
                "{vis}fn sym_{m}_{f}(x: I32, y: I32) -> I32 {{\n    let a = x + {f}\n    let b = y + {m}\n    let c = a + b\n    c + 1\n}}\n\n"
            ));
        }
        total_raw_source_bytes += body.len();
        proj.write(&format!("src/mod{m}.nx"), &body);
    }
    proj.write("src/lib.nx", &lib_mods);
    total_raw_source_bytes += lib_mods.len();
    assert!(
        total_raw_source_bytes > 8000,
        "fixture must be multi-module & sizable"
    );

    // Run identical context-efficient queries twice to verify byte-for-byte determinism AND token savings!
    let make_session = || {
        let mut s = String::new();
        // 1. project/discover without include_files
        s.push_str(&req_line(1, "project/discover", empty_obj()));
        // 2. project/symbols bounded max_items=3 -> truncated + cursor
        s.push_str(&req_line(
            2,
            "project/symbols",
            Json::object([("max_items", Json::int(3))]),
        ));
        // 3. symbol/summary for single target symbol (omits bodies & unrelated modules)
        s.push_str(&req_line(
            3,
            "symbol/summary",
            Json::object([(
                "qualified_names",
                Json::Array(vec![Json::str("mod0::sym_0_0")]),
            )]),
        ));
        // 4. symbols/api_view bounded (omits private items & bodies)
        s.push_str(&req_line(
            4,
            "symbols/api_view",
            Json::object([("scope_path", Json::str("src/mod0.nx"))]),
        ));
        // 5. deps/slice on 1 symbol (bounded slice, omits unrelated modules)
        s.push_str(&req_line(
            5,
            "deps/slice",
            Json::object([
                (
                    "qualified_names",
                    Json::Array(vec![Json::str("mod0::sym_0_0")]),
                ),
                ("max_depth", Json::int(1)),
                ("max_symbols", Json::int(8)),
            ]),
        ));
        // 6. source/range with tight max_bytes truncation
        s.push_str(&req_line(
            6,
            "source/range",
            Json::object([
                ("path", Json::str("src/mod0.nx")),
                ("start_line", Json::int(1)),
                ("end_line", Json::int(30)),
                ("max_bytes", Json::int(220)),
            ]),
        ));
        s
    };

    let (out1, _, c1) = run_stdio_session(&proj.dir, &["--offline"], make_session().as_bytes());
    let (out2, _, c2) = run_stdio_session(&proj.dir, &["--offline"], make_session().as_bytes());
    assert_eq!(c1, 0);
    assert_eq!(c2, 0);
    assert_eq!(
        out1, out2,
        "identical queries + workspace must yield byte-identical stdio output"
    );

    let resps = parse_ndjson_lines(&out1);
    let by_id = |id: i64| -> &(String, Json) {
        resps
            .iter()
            .find(|(_, j)| j.get("id") == Some(&Json::int(id)))
            .unwrap()
    };

    let discover_bytes = by_id(1).0.len();
    let summary_bytes = by_id(3).0.len();
    let api_view_bytes = by_id(4).0.len();
    let slice_bytes = by_id(5).0.len();

    // Token-efficiency golden assertions (ADR-0041 §2 & AGENT_API.md §5.2 #5):
    // Targeted queries must remain strictly bounded and tiny compared to raw source dump!
    assert!(
        discover_bytes < total_raw_source_bytes / 3,
        "project/discover ({discover_bytes} B) must be < 1/3 of raw source ({total_raw_source_bytes} B)"
    );
    assert!(
        summary_bytes < total_raw_source_bytes / 6,
        "symbol/summary ({summary_bytes} B) must be < 1/6 of raw source ({total_raw_source_bytes} B)"
    );
    assert!(
        api_view_bytes < total_raw_source_bytes / 3,
        "symbols/api_view ({api_view_bytes} B) must be < 1/3 of raw source ({total_raw_source_bytes} B)"
    );
    assert!(
        slice_bytes < total_raw_source_bytes / 4,
        "deps/slice ({slice_bytes} B) must be < 1/4 of raw source ({total_raw_source_bytes} B)"
    );

    // Explicit truncation metadata on project/symbols (id=2) and source/range (id=6).
    let r2 = &by_id(2).1["result"];
    assert_eq!(r2["truncated"], Json::Bool(true));
    assert_eq!(r2["truncation_reason"].as_str(), Some("max_items"));
    assert_eq!(r2["returned_count"].as_u64(), Some(3));
    assert!(r2["total_available"].as_u64().unwrap() > 3);
    let cursor = r2["next_cursor"].as_str().expect("next_cursor");
    assert!(cursor.starts_with("cur:"));

    // Follow next_cursor in a second call to verify deterministic pagination.
    let page2_req = req_line(
        1,
        "project/symbols",
        Json::object([("max_items", Json::int(3)), ("cursor", Json::str(cursor))]),
    );
    let (p2_out, _, p2_code) = run_stdio_session(&proj.dir, &["--offline"], page2_req.as_bytes());
    assert_eq!(p2_code, 0);
    let p2 = &parse_ndjson_lines(&p2_out)[0].1["result"];
    assert_eq!(p2["returned_count"].as_u64(), Some(3));
    let first_page_names: Vec<&str> = r2["data"]["symbols"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|x| x["name"].as_str())
        .collect();
    let second_page_names: Vec<&str> = p2["data"]["symbols"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|x| x["name"].as_str())
        .collect();
    assert_ne!(
        first_page_names, second_page_names,
        "cursor page 2 must advance"
    );

    // source/range tight max_bytes truncation (id=6): valid UTF-8, line-bounded, truncated=true.
    let r6 = &by_id(6).1["result"];
    assert_eq!(r6["truncated"], Json::Bool(true));
    assert_eq!(r6["truncation_reason"].as_str(), Some("max_bytes"));
    assert!(r6["data"]["text"].as_str().unwrap().len() <= 300);
}

#[test]
fn e2e_stdio_schema_negotiation_and_nested_budget_enforcement() {
    let proj = TempProject::new("neg_budget");
    proj.write(
        "nexa.toml",
        r#"[package]
name = "neg_pkg"
version = "0.1.0"
edition = "2027"
surface = "compact"

[targets]
lib = { name = "neg_pkg", path = "src/lib.nx" }

[runtime]
profile = "core"
"#,
    );
    let mut src = String::new();
    for i in 0..15usize {
        src.push_str(&format!("pub fn f_{i}() -> I32 = {i}\n"));
    }
    proj.write("src/lib.nx", &src);

    let mut inp = String::new();
    // 1. accept_schema_major: 1 succeeds.
    inp.push_str(&req_line(
        1,
        "agent/capabilities",
        Json::object([("accept_schema_major", Json::int(1))]),
    ));
    // 2. accept_schema_major: 2 -> AGT_SCHEMA_UNSUPPORTED (-32004).
    inp.push_str(&req_line(
        2,
        "agent/capabilities",
        Json::object([("accept_schema_major", Json::int(2))]),
    ));
    // 3. Nested `budget: { max_items: 4 }` enforces truncation cleanly on envelope + data.
    inp.push_str(&req_line(
        3,
        "project/symbols",
        Json::object([(
            "budget",
            Json::object([("max_items", Json::int(4)), ("max_bytes", Json::int(16384))]),
        )]),
    ));
    // 4. diag/check with broken overlay -> DEGRADED + bounded diagnostics.
    inp.push_str(&req_line(
        4,
        "diag/check",
        Json::object([
            ("max_items", Json::int(1)),
            (
                "changed_files",
                Json::Array(vec![Json::object([
                    ("path", Json::str("src/lib.nx")),
                    (
                        "content",
                        Json::str("pub fn bad1() -> I32 = true\npub fn bad2() -> I32 = \"x\"\npub fn bad3() -> I32 = false\n"),
                    ),
                ])]),
            ),
        ]),
    ));

    let (stdout, _stderr, code) = run_stdio_session(&proj.dir, &["--offline"], inp.as_bytes());
    assert_eq!(code, 0);
    let resps = parse_ndjson_lines(&stdout);
    let by_id = |id: i64| -> &Json {
        resps
            .iter()
            .find(|(_, j)| j.get("id") == Some(&Json::int(id)))
            .map(|(_, j)| j)
            .unwrap()
    };

    assert!(by_id(1).get("result").is_some());
    assert_eq!(by_id(2)["error"]["code"], Json::Int(-32004));
    assert_eq!(
        by_id(2)["error"]["data"]["code"].as_str(),
        Some("AGT_SCHEMA_UNSUPPORTED")
    );
    let r3 = &by_id(3)["result"];
    assert_eq!(r3["truncated"], Json::Bool(true));
    assert_eq!(r3["truncation_reason"].as_str(), Some("max_items"));
    assert_eq!(r3["returned_count"].as_u64(), Some(4));
    assert!(r3["next_cursor"].as_str().is_some());

    let r4 = &by_id(4)["result"];
    assert_eq!(r4["data"]["build_state"].as_str(), Some("DEGRADED"));
    assert!(r4["data"]["error_count"].as_u64().unwrap() >= 3);
    assert!(r4["data"]["diagnostics"].as_array().unwrap().len() <= 1);
}
