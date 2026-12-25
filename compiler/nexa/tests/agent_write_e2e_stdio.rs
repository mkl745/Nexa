//! End-to-end stdio NDJSON JSON-RPC 2.0 tests for Phase 11D write-gated Agent
//! API operations (`nexa agent serve --allow-writes --offline` and read-only
//! refusal in default `nexa agent serve --offline`).

use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use nexa_agent::Json;

struct TempProject {
    dir: PathBuf,
}

impl TempProject {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "nexa_agent_write_e2e_{}_{}",
            tag,
            std::process::id()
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
        fs::write(&p, content).unwrap();
    }

    fn read(&self, rel: &str) -> String {
        fs::read_to_string(self.dir.join(rel)).unwrap()
    }
}

impl Drop for TempProject {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn empty_obj() -> Json {
    Json::Object(BTreeMap::new())
}

fn req_line(id: i64, method: &str, params: Json) -> String {
    let mut s = Json::object([
        ("id", Json::int(id)),
        ("jsonrpc", Json::str("2.0")),
        ("method", Json::str(method)),
        ("params", params),
    ])
    .to_canonical_string();
    s.push('\n');
    s
}

fn run_stdio_session(root: &Path, extra_args: &[&str], payload: &[u8]) -> (String, String, i32) {
    let bin = env!("CARGO_BIN_EXE_nexa");
    let mut args = vec!["agent", "serve", "--root", root.to_str().unwrap()];
    args.extend_from_slice(extra_args);
    let mut child = Command::new(bin)
        .args(&args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn nexa agent serve");
    {
        let mut stdin = child.stdin.take().unwrap();
        stdin.write_all(payload).unwrap();
    }
    let out = child.wait_with_output().unwrap();
    (
        String::from_utf8(out.stdout).unwrap(),
        String::from_utf8(out.stderr).unwrap(),
        out.status.code().unwrap_or(-1),
    )
}

fn parse_ndjson_lines(stdout: &str) -> Vec<(String, Json)> {
    stdout
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|line| {
            let parsed =
                Json::parse_str(line).expect("every stdout line must be valid RFC 8259 JSON");
            assert_eq!(
                line,
                parsed.to_canonical_string(),
                "every stdout line must have canonical sorted keys"
            );
            (line.to_string(), parsed)
        })
        .collect()
}

#[test]
fn e2e_stdio_allow_writes_full_lifecycle_refactor_preview_apply_changed_rollback_and_gates() {
    let proj = TempProject::new("full_lifecycle");
    let orig =
        "// stdio header comment\nfn compute(x: I32) -> I32 {\n    let v = x + 1\n    v\n}\n";
    proj.write("src/main.nx", orig);

    // Phase A: capabilities + edit/refactor + patch/preview + T1 patch/apply + T2 unapproved + Core fence blocked.
    let mut reqs = String::new();
    reqs.push_str(&req_line(1, "agent/capabilities", empty_obj()));
    reqs.push_str(&req_line(
        2,
        "edit/refactor",
        Json::object([
            ("operation", Json::str("add_declaration")),
            (
                "params",
                Json::object([
                    ("path", Json::str("src/main.nx")),
                    ("anchor", Json::str("end_of_file")),
                    ("source_text", Json::str("fn added() -> I32 = 7")),
                ]),
            ),
        ]),
    ));
    reqs.push_str(&req_line(
        3,
        "patch/preview",
        Json::object([
            ("operation", Json::str("add_declaration")),
            (
                "params",
                Json::object([
                    ("path", Json::str("src/main.nx")),
                    ("anchor", Json::str("end_of_file")),
                    ("source_text", Json::str("fn added() -> I32 = 7")),
                ]),
            ),
        ]),
    ));
    reqs.push_str(&req_line(
        4,
        "patch/apply",
        Json::object([
            ("operation", Json::str("add_declaration")),
            (
                "params",
                Json::object([
                    ("path", Json::str("src/main.nx")),
                    ("anchor", Json::str("end_of_file")),
                    ("source_text", Json::str("fn added() -> I32 = 7")),
                ]),
            ),
        ]),
    ));
    // T2 unapproved (`pub fn`) -> AGT_APPROVAL_REQUIRED (-32007)
    reqs.push_str(&req_line(
        5,
        "patch/apply",
        Json::object([
            ("operation", Json::str("add_declaration")),
            (
                "params",
                Json::object([
                    ("path", Json::str("src/main.nx")),
                    ("anchor", Json::str("end_of_file")),
                    ("source_text", Json::str("pub fn added_pub() -> I32 = 8")),
                ]),
            ),
        ]),
    ));
    // ADR-0034 Core fence (`async fn` extract_function) -> AGT_CORE_WRITE_GATED (-32006)
    let a_src =
        "pub async fn g() -> I32 = 1\npub async fn f() -> I32 {\n    let v = g().await\n    v\n}\n";
    proj.write("src/async.nx", a_src);
    let a_s = a_src.find("let v").unwrap();
    let a_e = a_src.find("v\n}").unwrap();
    reqs.push_str(&req_line(
        6,
        "patch/apply",
        Json::object([
            ("operation", Json::str("extract_function")),
            (
                "params",
                Json::object([
                    ("path", Json::str("src/async.nx")),
                    ("start_byte", Json::uint(a_s as u64)),
                    ("end_byte", Json::uint(a_e as u64)),
                    ("new_fn_name", Json::str("bad_async")),
                ]),
            ),
            ("approved", Json::bool(true)),
            ("approval_token", Json::str("tok")),
        ]),
    ));

    let (out, err, code) =
        run_stdio_session(&proj.dir, &["--allow-writes", "--offline"], reqs.as_bytes());
    assert_eq!(code, 0);
    assert!(
        err.contains("write_enabled"),
        "stderr should report write_enabled mode: {err}"
    );
    let resps = parse_ndjson_lines(&out);
    assert_eq!(resps.len(), 6);
    assert_eq!(
        resps[0].1["result"]["data"]["session_mode"].as_str(),
        Some("write_enabled")
    );
    assert_eq!(
        resps[0].1["result"]["data"]["methods"]
            .as_array()
            .unwrap()
            .len(),
        21
    );
    assert_eq!(
        resps[1].1["result"]["data"]["schema"].as_str(),
        Some("nexa.agent.patch/v1")
    );
    assert_eq!(resps[1].1["result"]["data"]["applied"], Json::Bool(false));
    assert_eq!(resps[2].1["result"]["data"]["applied"], Json::Bool(false));
    assert_eq!(resps[3].1["result"]["data"]["applied"], Json::Bool(true));
    let tx_id = resps[3].1["result"]["data"]["tx_id"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(resps[4].1["error"]["code"], Json::Int(-32007));
    assert_eq!(
        resps[4].1["error"]["data"]["code"].as_str(),
        Some("AGT_APPROVAL_REQUIRED")
    );
    assert_eq!(resps[5].1["error"]["code"], Json::Int(-32006));
    assert_eq!(
        resps[5].1["error"]["data"]["code"].as_str(),
        Some("AGT_CORE_WRITE_GATED")
    );

    let after_apply = proj.read("src/main.nx");
    assert!(after_apply.contains("fn added() -> I32 = 7"));
    assert!(after_apply.contains("// stdio header comment\n"));

    // Phase B: symbols/changed(baseline_tx_id=tx_id) + patch/rollback(tx_id) in a fresh session!
    let mut reqs2 = String::new();
    reqs2.push_str(&req_line(
        10,
        "symbols/changed",
        Json::object([("baseline_tx_id", Json::str(tx_id.as_str()))]),
    ));
    reqs2.push_str(&req_line(
        11,
        "patch/rollback",
        Json::object([("tx_id", Json::str(tx_id.as_str()))]),
    ));
    let (out2, _err2, code2) = run_stdio_session(
        &proj.dir,
        &["--allow-writes", "--offline"],
        reqs2.as_bytes(),
    );
    assert_eq!(code2, 0);
    let resps2 = parse_ndjson_lines(&out2);
    assert!(
        resps2[0].1["result"]["data"]
            .to_canonical_string()
            .contains("added")
    );
    assert_eq!(
        resps2[1].1["result"]["data"]["rollback"]["schema"].as_str(),
        Some("nexa.semantic_edit.rollback/v1")
    );
    assert_eq!(proj.read("src/main.nx"), orig);
}

#[test]
fn e2e_stdio_read_only_blocks_all_write_methods_and_syntax_repair_without_touching_disk() {
    let proj = TempProject::new("ro_blocks");
    let orig = "// untouched\npub fn main() -> I32 = 0\n";
    proj.write("src/main.nx", orig);

    let mut reqs = String::new();
    reqs.push_str(&req_line(1, "agent/capabilities", empty_obj()));
    reqs.push_str(&req_line(2, "edit/refactor", empty_obj()));
    reqs.push_str(&req_line(3, "patch/preview", empty_obj()));
    reqs.push_str(&req_line(4, "patch/apply", empty_obj()));
    reqs.push_str(&req_line(5, "patch/rollback", empty_obj()));
    reqs.push_str(&req_line(
        6,
        "build/incremental",
        Json::object([
            ("operation", Json::str("check")),
            ("repair", Json::str("syntax")),
        ]),
    ));

    let (out, _err, code) = run_stdio_session(&proj.dir, &["--offline"], reqs.as_bytes());
    assert_eq!(code, 0);
    let resps = parse_ndjson_lines(&out);
    assert_eq!(resps.len(), 6);
    assert_eq!(
        resps[0].1["result"]["data"]["write_policy"]["writes_enabled"],
        Json::Bool(false)
    );
    for resp in resps.iter().take(6).skip(1) {
        assert_eq!(resp.1["error"]["code"], Json::Int(-32003));
        assert_eq!(
            resp.1["error"]["data"]["code"].as_str(),
            Some("AGT_WRITES_DISABLED")
        );
    }
    assert_eq!(proj.read("src/main.nx"), orig);
}
