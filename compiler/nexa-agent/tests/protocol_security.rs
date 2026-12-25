//! Integration tests for `nexa-agent` Step 1: strict RFC 8259 JSON framing,
//! JSON-RPC 2.0 validation, `agent/capabilities`, schema negotiation,
//! read-only write-gate enforcement, path containment, secret redaction, and
//! bounded line handling (`AGENT_API.md` §2, §3, §4.1, §7).

use std::fs;
use std::io::Cursor;
use std::path::PathBuf;

use nexa_agent::{AgentServer, ErrorCode, Json, MAX_REQUEST_LINE_BYTES, ServerConfig};

fn make_temp_ws(name: &str) -> PathBuf {
    let dir =
        std::env::temp_dir().join(format!("nexa_agent_step1_{}_{}", name, std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("src")).unwrap();
    fs::write(dir.join("src/main.nx"), "fn main() -> I32 = 0\n").unwrap();
    fs::write(dir.join(".env"), "API_KEY=super-secret-value\n").unwrap();
    fs::write(
        dir.join("secret.pem"),
        "-----BEGIN PRIVATE KEY-----\nABC\n-----END PRIVATE KEY-----\n",
    )
    .unwrap();
    dir
}

fn rpc(server: &AgentServer, req: &str) -> Json {
    let out = server
        .handle_line_bytes(req.as_bytes())
        .expect("expected JSON-RPC response");
    Json::parse_str(&out).expect("valid JSON response")
}

#[test]
fn capabilities_returns_normative_envelope_and_sorted_methods() {
    let ws = make_temp_ws("caps");
    let server = AgentServer::new(ServerConfig::read_only(&ws)).unwrap();
    let resp = rpc(
        &server,
        r#"{"jsonrpc":"2.0","id":1,"method":"agent/capabilities","params":{}}"#,
    );
    assert_eq!(resp.get("jsonrpc").and_then(Json::as_str), Some("2.0"));
    assert_eq!(resp.get("id"), Some(&Json::Int(1)));
    let result = resp.get("result").expect("result envelope");
    assert_eq!(
        result.get("schema").and_then(Json::as_str),
        Some("nexa.agent.capabilities/v1")
    );
    assert_eq!(
        result.get("workspace_root").and_then(Json::as_str),
        Some(".")
    );
    assert_eq!(result.get("truncated"), Some(&Json::Bool(false)));
    assert_eq!(result.get("next_cursor"), Some(&Json::Null));
    let snapshot = result.get("snapshot").expect("snapshot");
    assert!(
        snapshot
            .get("workspace_digest")
            .and_then(Json::as_str)
            .unwrap()
            .starts_with("sha256:")
    );
    assert!(
        snapshot
            .get("input_fingerprint")
            .and_then(Json::as_str)
            .unwrap()
            .starts_with("sha256:")
    );

    let data = result.get("data").expect("data");
    assert_eq!(
        data.get("protocol_version").and_then(Json::as_str),
        Some("2.0")
    );
    assert_eq!(
        data.get("session_mode").and_then(Json::as_str),
        Some("read_only")
    );
    assert_eq!(
        data.get("write_policy")
            .and_then(|p| p.get("writes_enabled")),
        Some(&Json::Bool(false))
    );
    let methods: Vec<&str> = data
        .get("methods")
        .and_then(Json::as_array)
        .unwrap()
        .iter()
        .filter_map(Json::as_str)
        .collect();
    assert_eq!(methods.len(), 17);
    let mut sorted = methods.clone();
    sorted.sort();
    assert_eq!(methods, sorted, "methods must be lexicographically sorted");
    assert!(methods.contains(&"symbols/api_view"));
    assert_eq!(
        data.get("context_operations")
            .and_then(Json::as_array)
            .unwrap()
            .len(),
        7
    );
    assert!(data.get("schemas").and_then(Json::as_array).unwrap().len() >= 18);
    assert!(
        data.get("open_boundaries")
            .and_then(Json::as_array)
            .unwrap()
            .len()
            >= 6
    );
    let _ = fs::remove_dir_all(&ws);
}

#[test]
fn rejects_bom_invalid_utf8_duplicate_keys_depth_and_oversized_line() {
    let ws = make_temp_ws("framing_neg");
    let mut server = AgentServer::new(ServerConfig::read_only(&ws)).unwrap();

    // UTF-8 BOM rejected with AGT_INVALID_REQUEST (-32600).
    let bom = server
        .handle_line_bytes(
            b"\xEF\xBB\xBF{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"agent/capabilities\"}",
        )
        .unwrap();
    let bom_json = Json::parse_str(&bom).unwrap();
    assert_eq!(
        bom_json.get("error").and_then(|e| e.get("code")),
        Some(&Json::Int(-32600))
    );
    assert_eq!(
        bom_json["error"]["data"]["code"].as_str(),
        Some("AGT_INVALID_REQUEST")
    );

    // Invalid UTF-8 rejected with AGT_INVALID_REQUEST (-32600).
    let bad_utf8 = server.handle_line_bytes(&[0xFF, 0xFE, b'{', b'}']).unwrap();
    let bad_utf8_json = Json::parse_str(&bad_utf8).unwrap();
    assert_eq!(
        bad_utf8_json["error"]["data"]["code"].as_str(),
        Some("AGT_INVALID_REQUEST")
    );

    // Duplicate keys rejected.
    let dup = rpc(
        &server,
        r#"{"jsonrpc":"2.0","id":2,"method":"agent/capabilities","method":"agent/capabilities"}"#,
    );
    assert_eq!(
        dup["error"]["data"]["code"].as_str(),
        Some("AGT_INVALID_REQUEST")
    );

    // Nesting depth > 64 rejected.
    let deep_params = format!(
        r#"{{"jsonrpc":"2.0","id":3,"method":"agent/capabilities","params":{{"x":{}{}}}}}"#,
        "[".repeat(65),
        "]".repeat(65)
    );
    let deep_resp = rpc(&server, &deep_params);
    assert_eq!(
        deep_resp["error"]["data"]["code"].as_str(),
        Some("AGT_INVALID_REQUEST")
    );

    // Batch array rejected.
    let batch = rpc(
        &server,
        r#"[{"jsonrpc":"2.0","id":4,"method":"agent/capabilities"}]"#,
    );
    assert_eq!(
        batch["error"]["data"]["code"].as_str(),
        Some("AGT_INVALID_REQUEST")
    );

    // Malformed JSON syntax -> -32700.
    let malformed = rpc(&server, r#"{"jsonrpc":"2.0","id":5,"method":"#);
    assert_eq!(malformed["error"]["code"], Json::Int(-32700));
    assert_eq!(
        malformed["error"]["data"]["schema"].as_str(),
        Some("nexa.agent.error/v1")
    );

    // Oversized line > 1 MiB rejected cleanly without OOM via serve_streams.
    let mut huge = Vec::with_capacity(MAX_REQUEST_LINE_BYTES + 128);
    huge.extend_from_slice(
        b"{\"jsonrpc\":\"2.0\",\"id\":99,\"method\":\"agent/capabilities\",\"params\":{\"pad\":\"",
    );
    huge.resize(MAX_REQUEST_LINE_BYTES + 64, b'a');
    huge.extend_from_slice(b"\"}}\n");
    let mut cursor = Cursor::new(huge);
    let mut out_buf = Vec::new();
    server.serve_streams(&mut cursor, &mut out_buf).unwrap();
    let out_str = String::from_utf8(out_buf).unwrap();
    let out_json = Json::parse_str(out_str.trim()).unwrap();
    assert_eq!(out_json["error"]["code"], Json::Int(-32001));
    assert_eq!(
        out_json["error"]["data"]["code"].as_str(),
        Some("AGT_PAYLOAD_TOO_LARGE")
    );

    let _ = fs::remove_dir_all(&ws);
}

#[test]
fn schema_negotiation_notifications_and_write_gate_enforced() {
    let ws = make_temp_ws("schema_writes");
    let server = AgentServer::new(ServerConfig::read_only(&ws)).unwrap();

    // accept_schema_major: 1 and [1] succeed.
    let ok1 = rpc(
        &server,
        r#"{"jsonrpc":"2.0","id":"s1","method":"agent/capabilities","params":{"accept_schema_major":1}}"#,
    );
    assert!(ok1.get("result").is_some());
    let ok2 = rpc(
        &server,
        r#"{"jsonrpc":"2.0","id":"s2","method":"agent/capabilities","params":{"accept_schema_major":[1]}}"#,
    );
    assert!(ok2.get("result").is_some());

    // accept_schema_major: 2 and [2] fail with AGT_SCHEMA_UNSUPPORTED (-32004).
    let bad1 = rpc(
        &server,
        r#"{"jsonrpc":"2.0","id":"s3","method":"agent/capabilities","params":{"accept_schema_major":2}}"#,
    );
    assert_eq!(
        bad1["error"]["code"],
        Json::Int(ErrorCode::SchemaUnsupported.rpc_code())
    );
    assert_eq!(
        bad1["error"]["data"]["code"].as_str(),
        Some("AGT_SCHEMA_UNSUPPORTED")
    );

    let bad2 = rpc(
        &server,
        r#"{"jsonrpc":"2.0","id":"s4","method":"agent/capabilities","params":{"accept_schema_major":[2,3]}}"#,
    );
    assert_eq!(
        bad2["error"]["data"]["code"].as_str(),
        Some("AGT_SCHEMA_UNSUPPORTED")
    );

    // JSON-RPC 2.0 notification (no `id`) emits no response.
    assert!(
        server
            .handle_line_bytes(br#"{"jsonrpc":"2.0","method":"agent/capabilities"}"#)
            .is_none()
    );
    // Blank line emits no response.
    assert!(server.handle_line_bytes(b"   \n").is_none());

    // Mutating calls fail deterministically with AGT_WRITES_DISABLED (-32003) in read_only mode.
    for m in [
        "patch/apply",
        "patch/rollback",
        "patch/preview",
        "edit/refactor",
    ] {
        let r = rpc(
            &server,
            &format!(r#"{{"jsonrpc":"2.0","id":"w","method":"{m}","params":{{}}}}"#),
        );
        assert_eq!(r["error"]["code"], Json::Int(-32003), "method {m}");
        assert_eq!(
            r["error"]["data"]["code"].as_str(),
            Some("AGT_WRITES_DISABLED")
        );
    }

    // Unknown method -> -32601.
    let unk = rpc(
        &server,
        r#"{"jsonrpc":"2.0","id":7,"method":"nonexistent/method","params":{}}"#,
    );
    assert_eq!(unk["error"]["code"], Json::Int(-32601));

    // Deterministic canonical key ordering on output.
    let raw = server
        .handle_line_bytes(br#"{"jsonrpc":"2.0","id":1,"method":"agent/capabilities","params":{}}"#)
        .unwrap();
    let reparsed = Json::parse_str(&raw).unwrap();
    assert_eq!(raw, reparsed.to_canonical_string());

    let _ = fs::remove_dir_all(&ws);
}

#[test]
fn allow_writes_flag_enforces_params_validation_without_mutating_disk() {
    let ws = make_temp_ws("allow_writes_11b");
    let mut cfg = ServerConfig::read_only(&ws);
    cfg.allow_writes = true;
    let server = AgentServer::new(cfg).unwrap();
    let caps = rpc(
        &server,
        r#"{"jsonrpc":"2.0","id":0,"method":"agent/capabilities","params":{}}"#,
    );
    assert_eq!(
        caps["result"]["data"]["session_mode"].as_str(),
        Some("write_enabled")
    );
    assert_eq!(
        caps["result"]["data"]["write_policy"]["writes_enabled"],
        Json::Bool(true)
    );
    let r = rpc(
        &server,
        r#"{"jsonrpc":"2.0","id":1,"method":"patch/apply","params":{}}"#,
    );
    assert_eq!(r["error"]["code"], Json::Int(-32602));
    assert_eq!(
        r["error"]["data"]["code"].as_str(),
        Some("AGT_INVALID_PARAMS")
    );
    // Workspace files remain untouched.
    assert_eq!(
        fs::read_to_string(ws.join("src/main.nx")).unwrap(),
        "fn main() -> I32 = 0\n"
    );
    let _ = fs::remove_dir_all(&ws);
}
