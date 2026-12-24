//! Integration tests for `nexa-agent` Step 2: `project/discover`,
//! `project/symbols` (incl. `view: "outline"`), `symbol/summary`,
//! `symbol/inspect` (incl. `view: "api"`), `type/inspect`, and `source/range`
//! (`AGENT_API.md` §4.1–§4.5, §5.1, §5.2).

use std::fs;
use std::path::PathBuf;

use nexa_agent::{AgentServer, Json, ServerConfig};

fn make_sample_package(name: &str) -> PathBuf {
    let dir =
        std::env::temp_dir().join(format!("nexa_agent_step2_{}_{}", name, std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("src")).unwrap();
    fs::write(
        dir.join("nexa.toml"),
        r#"[package]
name = "demo"
version = "0.1.0"
edition = "2027"
"#,
    )
    .unwrap();
    fs::write(
        dir.join("src/math.nx"),
        r#"/// Add two integers cleanly.
pub fn add(borrow a: I32, borrow b: I32) -> I32 {
    a + b
}

fn private_helper(x: I32) -> I32 {
    add(x, 1)
}

#[derive(Copy, Clone)]
pub struct Point {
    pub x: I32,
    pub y: I32,
}

pub enum Mode {
    Fast,
    Safe,
}

pub struct Counter {
    pub step: I32,
}

impl Counter {
    pub fn bump(borrow self: Counter, borrow n: I32) -> I32 {
        self.step + n
    }
}

pub extern "C" {
    fn abs_i32(v: I32) -> I32;
}
"#,
    )
    .unwrap();
    fs::write(
        dir.join("src/app.nx"),
        r#"use math::{add, Point};

/// Entry point with a Secret<T> literal that must redact on read.
fn main() -> I32 {
    let api_key: Secret<Str> = Secret<Str>("tok-secret-xyz");
    let p = Point { x: 1, y: 2 };
    add(p.x, p.y)
}
"#,
    )
    .unwrap();
    fs::write(dir.join(".env"), "SECRET_TOKEN=super-secret-999\n").unwrap();
    dir
}

fn rpc(server: &AgentServer, req: &str) -> Json {
    let raw = server
        .handle_line_bytes(req.as_bytes())
        .expect("expected response");
    Json::parse_str(&raw).expect("valid JSON response")
}

#[test]
fn project_discover_and_symbols_with_pagination_and_outline() {
    let ws = make_sample_package("discover");
    let server = AgentServer::new(ServerConfig::read_only(&ws)).unwrap();

    // 1. project/discover
    let disc = rpc(
        &server,
        r#"{"jsonrpc":"2.0","id":1,"method":"project/discover","params":{}}"#,
    );
    assert_eq!(
        disc["result"]["schema"].as_str(),
        Some("nexa.agent.project/v1")
    );
    assert_eq!(disc["result"]["data"]["mode"].as_str(), Some("package"));
    assert_eq!(
        disc["result"]["data"]["manifest"]["package"].as_str(),
        Some("demo")
    );
    assert_eq!(
        disc["result"]["data"]["manifest"]["edition"].as_str(),
        Some("2027")
    );
    let modules = disc["result"]["data"]["modules"].as_array().unwrap();
    assert_eq!(
        modules.len(),
        2,
        "should discover src/app.nx and src/math.nx"
    );

    // 2. project/symbols with limit=3 -> deterministic truncation + next_cursor
    let page1 = rpc(
        &server,
        r#"{"jsonrpc":"2.0","id":2,"method":"project/symbols","params":{"limit":3}}"#,
    );
    assert_eq!(
        page1["result"]["schema"].as_str(),
        Some("nexa.agent.symbols/v1")
    );
    assert_eq!(page1["result"]["truncated"], Json::Bool(true));
    assert_eq!(
        page1["result"]["truncation_reason"].as_str(),
        Some("max_items")
    );
    assert_eq!(
        page1["result"]["data"]["symbols"].as_array().unwrap().len(),
        3
    );
    let next_cursor = page1["result"]["next_cursor"].as_str().expect("cursor");
    assert!(next_cursor.starts_with("cur:"));

    let page2 = rpc(
        &server,
        &format!(
            r#"{{"jsonrpc":"2.0","id":3,"method":"project/symbols","params":{{"limit":3,"cursor":"{next_cursor}"}}}}"#
        ),
    );
    let p2_syms = page2["result"]["data"]["symbols"].as_array().unwrap();
    assert_eq!(p2_syms.len(), 3);
    assert_ne!(
        page1["result"]["data"]["symbols"][0]["symbol_id"],
        p2_syms[0]["symbol_id"]
    );

    // 3. project/symbols with view: "outline" -> nexa.agent.outline/v1
    let outline = rpc(
        &server,
        r#"{"jsonrpc":"2.0","id":4,"method":"project/symbols","params":{"view":"outline","scope_path":"src/math.nx"}}"#,
    );
    assert_eq!(
        outline["result"]["schema"].as_str(),
        Some("nexa.agent.outline/v1")
    );
    let mods = outline["result"]["data"]["modules"].as_array().unwrap();
    assert_eq!(mods.len(), 1);
    let items = mods[0]["items"].as_array().unwrap();
    assert!(items.iter().any(|i| i["name"].as_str() == Some("add")));
    assert!(items.iter().any(|i| i["name"].as_str() == Some("Point")));
    // Outline omits function bodies.
    assert!(items.iter().all(|i| i.get("body").is_none()));

    let _ = fs::remove_dir_all(&ws);
}

#[test]
fn symbol_summary_inspect_api_view_and_type_inspect_work() {
    let ws = make_sample_package("inspect");
    let server = AgentServer::new(ServerConfig::read_only(&ws)).unwrap();

    // 1. symbol/summary omits bodies and supports batch qualified_names.
    let sum = rpc(
        &server,
        r#"{"jsonrpc":"2.0","id":1,"method":"symbol/summary","params":{"qualified_names":["add","Point","Mode"]}}"#,
    );
    assert_eq!(
        sum["result"]["schema"].as_str(),
        Some("nexa.agent.symbol_summary/v1")
    );
    let syms = sum["result"]["data"]["symbols"].as_array().unwrap();
    assert_eq!(syms.len(), 3);
    assert!(syms.iter().all(|s| s.get("body").is_none()));
    assert!(
        syms.iter()
            .any(|s| s["qualified_name"].as_str() == Some("math::add")
                && s["doc_first_line"].as_str() == Some("Add two integers cleanly."))
    );

    // 2. symbol/inspect default omits body; include_body: true includes body.
    let insp_no_body = rpc(
        &server,
        r#"{"jsonrpc":"2.0","id":2,"method":"symbol/inspect","params":{"qualified_name":"math::add"}}"#,
    );
    assert_eq!(
        insp_no_body["result"]["schema"].as_str(),
        Some("nexa.agent.symbol_inspect/v1")
    );
    assert_eq!(insp_no_body["result"]["data"]["body"], Json::Null);
    assert!(
        insp_no_body["result"]["data"]["signature_pro"]
            .as_str()
            .unwrap()
            .contains("borrow")
    );

    let insp_with_body = rpc(
        &server,
        r#"{"jsonrpc":"2.0","id":3,"method":"symbol/inspect","params":{"qualified_name":"math::add","include_body":true}}"#,
    );
    assert!(
        insp_with_body["result"]["data"]["body"]
            .as_str()
            .unwrap()
            .contains("a + b")
    );

    // 3. symbol/inspect with view: "api" -> pub items ONLY (no private_helper!), includes extern "C".
    let api = rpc(
        &server,
        r#"{"jsonrpc":"2.0","id":4,"method":"symbol/inspect","params":{"view":"api","scope_path":"src/math.nx"}}"#,
    );
    assert_eq!(
        api["result"]["schema"].as_str(),
        Some("nexa.agent.api_signatures/v1")
    );
    let sigs = api["result"]["data"]["signatures"].as_array().unwrap();
    assert!(
        sigs.iter().any(|s| s["name"].as_str() == Some("add")),
        "sigs={sigs:?}"
    );
    assert!(
        sigs.iter()
            .any(|s| s["name"].as_str() == Some("abs_i32") && s["is_extern_c"] == Json::Bool(true)),
        "sigs={sigs:?}"
    );
    assert!(
        !sigs
            .iter()
            .any(|s| s["name"].as_str() == Some("private_helper")),
        "view: api must omit private items"
    );

    // 4. type/inspect for user struct Point, primitive I32, and builtin ui::State.
    let ty_pt = rpc(
        &server,
        r#"{"jsonrpc":"2.0","id":5,"method":"type/inspect","params":{"name":"Point"}}"#,
    );
    assert_eq!(
        ty_pt["result"]["schema"].as_str(),
        Some("nexa.agent.type_inspect/v1")
    );
    assert_eq!(ty_pt["result"]["data"]["kind"].as_str(), Some("struct"));
    assert_eq!(
        ty_pt["result"]["data"]["fields"].as_array().unwrap().len(),
        2
    );

    let ty_state = rpc(
        &server,
        r#"{"jsonrpc":"2.0","id":6,"method":"type/inspect","params":{"name":"ui::State"}}"#,
    );
    assert_eq!(
        ty_state["result"]["data"]["send_status"].as_str(),
        Some("!send")
    );
    assert_eq!(
        ty_state["result"]["data"]["sync_status"].as_str(),
        Some("!sync")
    );

    let ty_missing = rpc(
        &server,
        r#"{"jsonrpc":"2.0","id":7,"method":"type/inspect","params":{"name":"NoSuchType"}}"#,
    );
    assert_eq!(ty_missing["error"]["code"], Json::Int(-32005));
    assert_eq!(
        ty_missing["error"]["data"]["code"].as_str(),
        Some("AGT_SYMBOL_NOT_FOUND")
    );

    let _ = fs::remove_dir_all(&ws);
}

#[test]
fn source_range_enforces_explicit_bounds_anti_dumping_and_secret_redaction() {
    let ws = make_sample_package("range");
    let server = AgentServer::new(ServerConfig::read_only(&ws)).unwrap();

    // Implicit full-file dump rejected with AGT_INVALID_PARAMS.
    let dump = rpc(
        &server,
        r#"{"jsonrpc":"2.0","id":1,"method":"source/range","params":{"path":"src/math.nx"}}"#,
    );
    assert_eq!(dump["error"]["code"], Json::Int(-32602));
    assert_eq!(
        dump["error"]["data"]["code"].as_str(),
        Some("AGT_INVALID_PARAMS")
    );

    // Explicit line range with context_lines returns bounded text.
    let rng = rpc(
        &server,
        r#"{"jsonrpc":"2.0","id":2,"method":"source/range","params":{"path":"src/math.nx","start_line":2,"end_line":4,"context_lines":1}}"#,
    );
    assert_eq!(
        rng["result"]["schema"].as_str(),
        Some("nexa.agent.source_range/v1")
    );
    assert_eq!(rng["result"]["data"]["start_line"], Json::Int(1));
    assert!(
        rng["result"]["data"]["text"]
            .as_str()
            .unwrap()
            .contains("pub fn add")
    );
    assert!(
        !rng["result"]["data"]["text"]
            .as_str()
            .unwrap()
            .contains("abs_i32")
    );

    // Reading `.env` fails with AGT_SECRET_REDACTED (-32010).
    let sec = rpc(
        &server,
        r#"{"jsonrpc":"2.0","id":3,"method":"source/range","params":{"path":".env","start_line":1,"end_line":1}}"#,
    );
    assert_eq!(sec["error"]["code"], Json::Int(-32010));
    assert_eq!(
        sec["error"]["data"]["code"].as_str(),
        Some("AGT_SECRET_REDACTED")
    );

    // Reading `Secret<Str>(...)` in app.nx redacts the secret literal automatically.
    let red = rpc(
        &server,
        r#"{"jsonrpc":"2.0","id":4,"method":"source/range","params":{"path":"src/app.nx","start_line":3,"end_line":6,"context_lines":0}}"#,
    );
    let text = red["result"]["data"]["text"].as_str().unwrap();
    assert_eq!(red["result"]["data"]["redacted"], Json::Bool(true));
    assert!(text.contains("[REDACTED]"), "text was: {text}");
    assert!(!text.contains("tok-secret-xyz"), "secret leaked: {text}");

    let _ = fs::remove_dir_all(&ws);
}
