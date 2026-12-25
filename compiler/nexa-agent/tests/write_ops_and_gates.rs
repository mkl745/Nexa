//! Integration tests for Phase 11D W1 Agent API write methods, W3 semantic
//! editing integration, ADR-0009 T0–T3 gates, ADR-0034 Core ownership fences,
//! atomic `.nexa/agent-tx/` apply/rollback, `symbols/changed(baseline_tx_id)`,
//! and NACR `build/incremental` `repair: "suggest"` / `repair: "syntax"`
//! (`AGENT_API.md` §4.7, §4.10–§4.11, §5.1, §7; `SEMANTIC_EDITING.md` §4–§8).

use std::fs;
use std::path::PathBuf;

use nexa_agent::{AgentServer, ErrorCode, Json, ServerConfig};

fn make_workspace(name: &str, files: &[(&str, &str)]) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("nexa_agent_11d_{}_{}", name, std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("src")).unwrap();
    for (rel, content) in files {
        let p = dir.join(rel);
        if let Some(parent) = p.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(&p, content).unwrap();
    }
    dir
}

fn write_server(ws: &PathBuf) -> AgentServer {
    let mut cfg = ServerConfig::read_only(ws);
    cfg.allow_writes = true;
    AgentServer::new(cfg).unwrap()
}

fn read_only_server(ws: &PathBuf) -> AgentServer {
    AgentServer::new(ServerConfig::read_only(ws)).unwrap()
}

fn rpc(server: &AgentServer, id: i64, method: &str, params: Json) -> Json {
    let req = Json::object([
        ("id", Json::int(id)),
        ("jsonrpc", Json::str("2.0")),
        ("method", Json::str(method)),
        ("params", params),
    ])
    .to_canonical_string();
    let out = server
        .handle_line_bytes(req.as_bytes())
        .expect("expected JSON-RPC response");
    let parsed = Json::parse_str(&out).expect("valid JSON response");
    assert_eq!(
        out,
        parsed.to_canonical_string(),
        "response must have sorted canonical keys"
    );
    parsed
}

fn rpc_result(server: &AgentServer, id: i64, method: &str, params: Json) -> Json {
    let resp = rpc(server, id, method, params);
    assert!(
        resp.get("error").is_none(),
        "expected success for {method}, got error: {}",
        resp.to_canonical_string()
    );
    resp.get("result").expect("result envelope").clone()
}

fn rpc_data(server: &AgentServer, id: i64, method: &str, params: Json) -> Json {
    rpc_result(server, id, method, params)
        .get("data")
        .expect("envelope data")
        .clone()
}

fn rpc_error(server: &AgentServer, id: i64, method: &str, params: Json) -> (i64, String, Json) {
    let resp = rpc(server, id, method, params);
    let err = resp.get("error").unwrap_or_else(|| {
        panic!(
            "expected error for {method}, got: {}",
            resp.to_canonical_string()
        )
    });
    let rpc_code = err.get("code").and_then(Json::as_i64).unwrap();
    let agt_code = err
        .get("data")
        .and_then(|d| d.get("code"))
        .and_then(Json::as_str)
        .unwrap()
        .to_string();
    (rpc_code, agt_code, err.clone())
}

fn sha256_hex(text: &str) -> String {
    nexa_codegen::sha256::hex(text.as_bytes())
}

#[test]
fn capabilities_write_enabled_vs_read_only_modes_and_schemas() {
    let ws = make_workspace("caps_modes", &[("src/main.nx", "fn main() -> I32 = 0\n")]);
    let ro = read_only_server(&ws);
    let ro_caps = rpc_result(
        &ro,
        1,
        "agent/capabilities",
        Json::Object(std::collections::BTreeMap::new()),
    );
    let ro_data = ro_caps.get("data").unwrap();
    assert_eq!(
        ro_data.get("session_mode").and_then(Json::as_str),
        Some("read_only")
    );
    assert_eq!(
        ro_data
            .get("methods")
            .and_then(Json::as_array)
            .unwrap()
            .len(),
        17
    );
    assert_eq!(
        ro_data
            .get("implemented_methods_total")
            .and_then(Json::as_u64),
        Some(21)
    );
    assert_eq!(
        ro_data.get("write_policy").unwrap().get("writes_enabled"),
        Some(&Json::Bool(false))
    );
    let write_methods: Vec<&str> = ro_data
        .get("write_methods")
        .and_then(Json::as_array)
        .unwrap()
        .iter()
        .filter_map(Json::as_str)
        .collect();
    assert_eq!(
        write_methods,
        vec![
            "edit/refactor",
            "patch/apply",
            "patch/preview",
            "patch/rollback"
        ]
    );

    let rw = write_server(&ws);
    let rw_caps = rpc_result(
        &rw,
        2,
        "agent/capabilities",
        Json::Object(std::collections::BTreeMap::new()),
    );
    let rw_data = rw_caps.get("data").unwrap();
    assert_eq!(
        rw_data.get("session_mode").and_then(Json::as_str),
        Some("write_enabled")
    );
    assert_eq!(
        rw_data.get("write_policy").unwrap().get("writes_enabled"),
        Some(&Json::Bool(true))
    );
    assert_eq!(
        rw_data
            .get("write_policy")
            .unwrap()
            .get("adr0034_core_write_gate")
            .and_then(Json::as_str),
        Some("enforced")
    );
    assert_eq!(
        rw_data
            .get("write_policy")
            .unwrap()
            .get("t2_requires_explicit_approval"),
        Some(&Json::Bool(true))
    );
    assert_eq!(
        rw_data
            .get("write_policy")
            .unwrap()
            .get("t3_always_blocked"),
        Some(&Json::Bool(true))
    );
    let methods: Vec<&str> = rw_data
        .get("methods")
        .and_then(Json::as_array)
        .unwrap()
        .iter()
        .filter_map(Json::as_str)
        .collect();
    assert_eq!(methods.len(), 21);
    let mut sorted = methods.clone();
    sorted.sort();
    assert_eq!(methods, sorted);
    assert!(
        rw_data
            .get("deferred_methods")
            .and_then(Json::as_array)
            .unwrap()
            .is_empty()
    );

    let schemas: Vec<&str> = rw_data
        .get("schemas")
        .and_then(Json::as_array)
        .unwrap()
        .iter()
        .filter_map(Json::as_str)
        .collect();
    assert!(schemas.contains(&"nexa.agent.patch/v1"));
    assert!(schemas.contains(&"nexa.semantic_edit.op/v1"));
    assert!(schemas.contains(&"nexa.semantic_edit.plan/v1"));
    assert!(schemas.contains(&"nexa.semantic_edit.rollback/v1"));
    // OPEN questions MUST remain explicitly preserved (never silently resolved).
    let oqs: Vec<&str> = rw_data
        .get("open_questions")
        .and_then(Json::as_array)
        .unwrap()
        .iter()
        .filter_map(Json::as_str)
        .collect();
    for open in [
        "OQ-UI-22",
        "OQ-UI-23",
        "OQ-PRV-01",
        "OQ-PRV-02",
        "OQ-PRV-03",
        "OQ-PRV-04",
        "OQ-AGT-01",
        "OQ-AGT-02",
        "OQ-AGT-03",
        "OQ-EDT-01",
        "OQ-EDT-02",
    ] {
        assert!(oqs.contains(&open), "OPEN question {open} must remain OPEN");
    }

    let _ = fs::remove_dir_all(&ws);
}

#[test]
fn edit_refactor_all_7_operations_compact_and_pro_parity_and_no_disk_mutation() {
    let compact_src = concat!(
        "// file header comment 🙂\n",
        "pub struct Point {\n",
        "    pub x: I32, // keep x comment\n",
        "    pub y: I32,\n",
        "}\n",
        "\n",
        "pub fn compute(x: I32) -> I32 {\n",
        "    let a = x + 1\n",
        "    let b = a + 2\n",
        "    b\n",
        "}\n",
    );
    let pro_src = concat!(
        "// Pro header comment\n",
        "pub struct Point {\n",
        "    pub x: I32,\n",
        "    pub y: I32,\n",
        "}\n",
        "\n",
        "pub fn compute(borrow x: I32) -> I32 {\n",
        "    let a: I32 = x + 1;\n",
        "    let b: I32 = a + 2;\n",
        "    return b;\n",
        "}\n",
    );
    let ws = make_workspace(
        "refactor_7ops",
        &[("src/compact.nx", compact_src), ("src/pro.nx", pro_src)],
    );
    let rw = write_server(&ws);

    // 1. add_declaration (Compact + Pro)
    let r_add_c = rpc_data(
        &rw,
        1,
        "edit/refactor",
        Json::object([
            ("operation", Json::str("add_declaration")),
            (
                "params",
                Json::object([
                    ("path", Json::str("src/compact.nx")),
                    ("anchor", Json::str("end_of_file")),
                    (
                        "source_text",
                        Json::str("pub fn helper(v: I32) -> I32 = v * 2"),
                    ),
                ]),
            ),
            ("dry_run", Json::bool(false)),
        ]),
    );
    assert_eq!(
        r_add_c.get("schema").and_then(Json::as_str),
        Some("nexa.agent.patch/v1")
    );
    assert_eq!(r_add_c.get("applied"), Some(&Json::Bool(false)));
    assert_eq!(r_add_c.get("comments_preserved"), Some(&Json::Bool(true)));
    let fc0 = &r_add_c["plan"]["file_changes"][0];
    assert_eq!(fc0["comments_preserved"], Json::Bool(true));
    assert_eq!(fc0["comment_count_before"], Json::int(2));
    assert_eq!(fc0["comment_count_after"], Json::int(2));
    assert!(
        r_add_c
            .get("unified_diff")
            .and_then(Json::as_str)
            .unwrap()
            .contains("pub fn helper(v: I32) -> I32 = v * 2")
    );

    let r_add_p = rpc_data(
        &rw,
        2,
        "edit/refactor",
        Json::object([
            ("operation", Json::str("add_declaration")),
            (
                "params",
                Json::object([
                    ("path", Json::str("src/pro.nx")),
                    ("anchor", Json::str("after_symbol:Point")),
                    (
                        "source_text",
                        Json::str("pub fn helper(borrow v: I32) -> I32 {\n    return v * 2;\n}"),
                    ),
                ]),
            ),
        ]),
    );
    assert!(
        r_add_p
            .get("unified_diff")
            .and_then(Json::as_str)
            .unwrap()
            .contains("pub fn helper(borrow v: I32) -> I32")
    );

    // 2. remove_declaration
    let r_rm = rpc_data(
        &rw,
        3,
        "edit/refactor",
        Json::object([
            ("operation", Json::str("remove_declaration")),
            (
                "params",
                Json::object([
                    ("path", Json::str("src/compact.nx")),
                    ("qualified_name", Json::str("Point")),
                ]),
            ),
        ]),
    );
    assert_eq!(r_rm.get("comments_preserved"), Some(&Json::Bool(true)));
    let rm_diff = r_rm.get("unified_diff").and_then(Json::as_str).unwrap();
    assert!(rm_diff.lines().any(|l| l.starts_with("-pub struct Point")));

    // 3. update_import
    let r_imp = rpc_data(
        &rw,
        4,
        "edit/refactor",
        Json::object([
            ("operation", Json::str("update_import")),
            (
                "params",
                Json::object([
                    ("path", Json::str("src/compact.nx")),
                    ("action", Json::str("add")),
                    ("import_path", Json::str("std::console")),
                ]),
            ),
        ]),
    );
    assert!(
        r_imp
            .get("unified_diff")
            .and_then(Json::as_str)
            .unwrap()
            .contains("+use std::console;")
    );

    // 4. format_region
    let r_fmt = rpc_data(
        &rw,
        5,
        "edit/refactor",
        Json::object([
            ("operation", Json::str("format_region")),
            (
                "params",
                Json::object([
                    ("path", Json::str("src/compact.nx")),
                    ("start_byte", Json::uint(0)),
                    ("end_byte", Json::uint(compact_src.len() as u64)),
                ]),
            ),
        ]),
    );
    assert_eq!(r_fmt.get("comments_preserved"), Some(&Json::Bool(true)));

    // 5. rename_symbol
    let r_ren = rpc_data(
        &rw,
        6,
        "edit/refactor",
        Json::object([
            ("operation", Json::str("rename_symbol")),
            (
                "params",
                Json::object([
                    ("path", Json::str("src/compact.nx")),
                    ("qualified_name", Json::str("compute")),
                    ("new_name", Json::str("evaluate")),
                ]),
            ),
        ]),
    );
    assert_eq!(r_ren.get("highest_tier").and_then(Json::as_str), Some("T2"));
    assert_eq!(r_ren.get("approval_required"), Some(&Json::Bool(true)));
    assert!(
        r_ren
            .get("unified_diff")
            .and_then(Json::as_str)
            .unwrap()
            .contains("evaluate")
    );

    // 6. change_type
    let r_ty = rpc_data(
        &rw,
        7,
        "edit/refactor",
        Json::object([
            ("operation", Json::str("change_type")),
            (
                "params",
                Json::object([
                    ("path", Json::str("src/compact.nx")),
                    ("target", Json::str("Point::y")),
                    ("new_type", Json::str("I64")),
                ]),
            ),
        ]),
    );
    assert_eq!(r_ty.get("highest_tier").and_then(Json::as_str), Some("T2"));
    assert!(
        r_ty.get("unified_diff")
            .and_then(Json::as_str)
            .unwrap()
            .contains("pub y: I64")
    );

    // 7. extract_function (Compact + Pro)
    let c_start = compact_src.find("let a").unwrap();
    let c_end = compact_src.find("b\n}").unwrap();
    let r_ext_c = rpc_data(
        &rw,
        8,
        "edit/refactor",
        Json::object([
            ("operation", Json::str("extract_function")),
            (
                "params",
                Json::object([
                    ("path", Json::str("src/compact.nx")),
                    (
                        "range",
                        Json::object([
                            ("start_byte", Json::uint(c_start as u64)),
                            ("end_byte", Json::uint(c_end as u64)),
                        ]),
                    ),
                    ("new_fn_name", Json::str("calc_step")),
                ]),
            ),
        ]),
    );
    assert!(
        r_ext_c
            .get("unified_diff")
            .and_then(Json::as_str)
            .unwrap()
            .contains("fn calc_step")
    );

    let p_start = pro_src.find("let a").unwrap();
    let p_end = pro_src.find("let b").unwrap();
    let r_ext_p = rpc_data(
        &rw,
        9,
        "edit/refactor",
        Json::object([
            ("operation", Json::str("extract_function")),
            (
                "params",
                Json::object([
                    ("path", Json::str("src/pro.nx")),
                    ("start_byte", Json::uint(p_start as u64)),
                    ("end_byte", Json::uint(p_end as u64)),
                    ("new_fn_name", Json::str("step_a")),
                ]),
            ),
        ]),
    );
    assert!(
        r_ext_p
            .get("unified_diff")
            .and_then(Json::as_str)
            .unwrap()
            .contains("fn step_a(borrow x: I32)")
    );

    // `edit/refactor` MUST NEVER mutate disk files!
    assert_eq!(
        fs::read_to_string(ws.join("src/compact.nx")).unwrap(),
        compact_src
    );
    assert_eq!(fs::read_to_string(ws.join("src/pro.nx")).unwrap(), pro_src);
    let _ = fs::remove_dir_all(&ws);
}

#[test]
fn patch_preview_apply_t1_atomic_commit_byte_exact_rollback_and_user_edit_protection() {
    let original = concat!("// header comment\n", "fn main() -> I32 = 1\n",);
    let ws = make_workspace("apply_rollback", &[("src/main.nx", original)]);
    let rw = write_server(&ws);

    let new_decl = "fn extra() -> I32 = 42";
    let preview = rpc_data(
        &rw,
        1,
        "patch/preview",
        Json::object([
            ("operation", Json::str("add_declaration")),
            (
                "params",
                Json::object([
                    ("path", Json::str("src/main.nx")),
                    ("anchor", Json::str("end_of_file")),
                    ("source_text", Json::str(new_decl)),
                ]),
            ),
        ]),
    );
    assert_eq!(preview.get("applied"), Some(&Json::Bool(false)));
    assert_eq!(preview.get("auto_applicable"), Some(&Json::Bool(true)));
    assert_eq!(
        preview.get("highest_tier").and_then(Json::as_str),
        Some("T1")
    );
    // Preview did NOT mutate disk.
    assert_eq!(
        fs::read_to_string(ws.join("src/main.nx")).unwrap(),
        original
    );

    // Apply T1 atomically!
    let applied = rpc_data(
        &rw,
        2,
        "patch/apply",
        Json::object([
            ("operation", Json::str("add_declaration")),
            (
                "params",
                Json::object([
                    ("path", Json::str("src/main.nx")),
                    ("anchor", Json::str("end_of_file")),
                    ("source_text", Json::str(new_decl)),
                ]),
            ),
        ]),
    );
    assert_eq!(applied.get("applied"), Some(&Json::Bool(true)));
    let tx_id = applied
        .get("tx_id")
        .and_then(Json::as_str)
        .expect("tx_id returned")
        .to_string();
    assert!(tx_id.starts_with("tx-"));
    assert!(ws.join(".nexa/agent-tx/audit.jsonl").is_file());
    assert!(ws.join(".nexa/agent-tx/index.json").is_file());
    let after_apply = fs::read_to_string(ws.join("src/main.nx")).unwrap();
    assert!(after_apply.contains("fn extra() -> I32 = 42"));
    assert!(after_apply.contains("// header comment\n"));

    // Byte-exact rollback restores original bytes identically!
    let rb = rpc_data(
        &rw,
        3,
        "patch/rollback",
        Json::object([("tx_id", Json::str(tx_id.as_str()))]),
    );
    assert_eq!(rb.get("mode").and_then(Json::as_str), Some("rolled_back"));
    assert_eq!(
        rb.get("rollback")
            .unwrap()
            .get("schema")
            .and_then(Json::as_str),
        Some("nexa.semantic_edit.rollback/v1")
    );
    assert_eq!(
        fs::read_to_string(ws.join("src/main.nx")).unwrap(),
        original
    );

    // Re-apply, then simulate manual user edit -> rollback MUST refuse with AGT_PREIMAGE_MISMATCH and preserve user edit!
    let applied2 = rpc_data(
        &rw,
        4,
        "patch/apply",
        Json::object([
            ("operation", Json::str("add_declaration")),
            (
                "params",
                Json::object([
                    ("path", Json::str("src/main.nx")),
                    ("anchor", Json::str("end_of_file")),
                    ("source_text", Json::str(new_decl)),
                ]),
            ),
        ]),
    );
    let tx_id2 = applied2
        .get("tx_id")
        .and_then(Json::as_str)
        .unwrap()
        .to_string();
    let user_edited = format!("{after_apply}// manual user edit\n");
    fs::write(ws.join("src/main.nx"), &user_edited).unwrap();
    let (rpc_code, agt_code, _) = rpc_error(
        &rw,
        5,
        "patch/rollback",
        Json::object([("tx_id", Json::str(tx_id2.as_str()))]),
    );
    assert_eq!(rpc_code, ErrorCode::PreimageMismatch.rpc_code());
    assert_eq!(agt_code, "AGT_PREIMAGE_MISMATCH");
    assert_eq!(
        fs::read_to_string(ws.join("src/main.nx")).unwrap(),
        user_edited,
        "manual user edit MUST be preserved untouched on refused rollback"
    );

    let _ = fs::remove_dir_all(&ws);
}

#[test]
fn adr0009_and_adr0034_gates_t2_approval_t3_hard_block_core_fence_and_read_only_refusal() {
    let main_src = concat!(
        "// keep\n",
        "pub fn compute() {\n",
        "    let count: I32 = 1\n",
        "}\n",
    );
    let ffi_src = concat!(
        "// ffi boundary\n",
        "extern \"C\" {\n",
        "    pub fn c_abi_call(x: I32) -> I32;\n",
        "}\n",
    );
    let state_src = concat!(
        "pub struct State<T> {\n",
        "    pub val: T,\n",
        "}\n",
        "pub fn use_st(st: borrow State<I32>) -> I32 {\n",
        "    let v = st.val\n",
        "    v\n",
        "}\n",
    );
    let async_src = "pub async fn get_num() -> I32 = 1\npub async fn fetch() -> I32 {\n    let v = get_num().await\n    v\n}\n";
    let ws = make_workspace(
        "gates_all",
        &[
            ("src/main.nx", main_src),
            ("src/ffi.nx", ffi_src),
            ("src/st.nx", state_src),
            ("src/async.nx", async_src),
            (".env", "API_KEY=secret\n"),
        ],
    );
    let rw = write_server(&ws);
    let ro = read_only_server(&ws);

    // 1. Read-only session refuses all 4 write methods + build/incremental(repair="syntax") with AGT_WRITES_DISABLED (-32003).
    for (i, m) in [
        "edit/refactor",
        "patch/preview",
        "patch/apply",
        "patch/rollback",
    ]
    .iter()
    .enumerate()
    {
        let (code, agt, _) = rpc_error(
            &ro,
            i as i64,
            m,
            Json::Object(std::collections::BTreeMap::new()),
        );
        assert_eq!(code, -32003);
        assert_eq!(agt, "AGT_WRITES_DISABLED");
    }
    let (code, agt, _) = rpc_error(
        &ro,
        10,
        "build/incremental",
        Json::object([
            ("operation", Json::str("check")),
            ("repair", Json::str("syntax")),
        ]),
    );
    assert_eq!(code, -32003);
    assert_eq!(agt, "AGT_WRITES_DISABLED");

    // 2. T2 (`change_type`) WITHOUT approval -> AGT_APPROVAL_REQUIRED (-32007), zero disk writes!
    let (code, agt, _) = rpc_error(
        &rw,
        11,
        "patch/apply",
        Json::object([
            ("operation", Json::str("change_type")),
            (
                "params",
                Json::object([
                    ("path", Json::str("src/main.nx")),
                    ("target", Json::str("compute::count")),
                    ("new_type", Json::str("I64")),
                ]),
            ),
        ]),
    );
    assert_eq!(code, ErrorCode::ApprovalRequired.rpc_code());
    assert_eq!(agt, "AGT_APPROVAL_REQUIRED");
    assert_eq!(
        fs::read_to_string(ws.join("src/main.nx")).unwrap(),
        main_src
    );

    // T2 (`change_type`) WITH explicit approval_token -> succeeds & rolls back cleanly!
    let t2_ok = rpc_data(
        &rw,
        12,
        "patch/apply",
        Json::object([
            ("operation", Json::str("change_type")),
            (
                "params",
                Json::object([
                    ("path", Json::str("src/main.nx")),
                    ("target", Json::str("compute::count")),
                    ("new_type", Json::str("I64")),
                ]),
            ),
            ("approval_token", Json::str("user-approved-t2")),
        ]),
    );
    assert!(
        fs::read_to_string(ws.join("src/main.nx"))
            .unwrap()
            .contains("let count: I64 = 1")
    );
    let t2_tx = t2_ok.get("tx_id").and_then(Json::as_str).unwrap();
    rpc_result(
        &rw,
        13,
        "patch/rollback",
        Json::object([("tx_id", Json::str(t2_tx))]),
    );
    assert_eq!(
        fs::read_to_string(ws.join("src/main.nx")).unwrap(),
        main_src
    );

    // 3. T3 (`extern "C"` rename) even WITH approval + token -> AGT_TIER3_BLOCKED (-32008), zero disk writes!
    let (code, agt, _) = rpc_error(
        &rw,
        14,
        "patch/apply",
        Json::object([
            ("operation", Json::str("rename_symbol")),
            (
                "params",
                Json::object([
                    ("path", Json::str("src/ffi.nx")),
                    ("qualified_name", Json::str("c_abi_call")),
                    ("new_name", Json::str("c_abi_renamed")),
                ]),
            ),
            ("approved", Json::bool(true)),
            ("approval_token", Json::str("even-with-token")),
        ]),
    );
    assert_eq!(code, ErrorCode::Tier3Blocked.rpc_code());
    assert_eq!(agt, "AGT_TIER3_BLOCKED");

    // 4. ADR-0034 Core fence (`State<I32>` change_type & `async fn` extract_function) -> AGT_CORE_WRITE_GATED (-32006) even WITH approval!
    let (code, agt, _) = rpc_error(
        &rw,
        15,
        "patch/apply",
        Json::object([
            ("operation", Json::str("change_type")),
            (
                "params",
                Json::object([
                    ("path", Json::str("src/st.nx")),
                    ("target", Json::str("use_st::st")),
                    ("new_type", Json::str("State<I64>")),
                ]),
            ),
            ("approved", Json::bool(true)),
            ("approval_token", Json::str("try-bypass")),
        ]),
    );
    assert_eq!(code, ErrorCode::CoreWriteGated.rpc_code());
    assert_eq!(agt, "AGT_CORE_WRITE_GATED");

    let a_start = async_src.find("let v").unwrap();
    let a_end = async_src.find("v\n}").unwrap();
    let (code, agt, _) = rpc_error(
        &rw,
        16,
        "patch/apply",
        Json::object([
            ("operation", Json::str("extract_function")),
            (
                "params",
                Json::object([
                    ("path", Json::str("src/async.nx")),
                    ("start_byte", Json::uint(a_start as u64)),
                    ("end_byte", Json::uint(a_end as u64)),
                    ("new_fn_name", Json::str("bad_async")),
                ]),
            ),
            ("approved", Json::bool(true)),
            ("approval_token", Json::str("try-bypass")),
        ]),
    );
    assert_eq!(code, ErrorCode::CoreWriteGated.rpc_code());
    assert_eq!(agt, "AGT_CORE_WRITE_GATED");

    // 5. Preimage mismatch -> AGT_PREIMAGE_MISMATCH (-32009)!
    let (code, agt, _) = rpc_error(
        &rw,
        17,
        "patch/apply",
        Json::object([
            ("operation", Json::str("add_declaration")),
            (
                "params",
                Json::object([
                    ("path", Json::str("src/main.nx")),
                    ("anchor", Json::str("end_of_file")),
                    ("source_text", Json::str("fn z() -> I32 = 1")),
                    ("preimage_sha256", Json::str(sha256_hex("stale content"))),
                ]),
            ),
        ]),
    );
    assert_eq!(code, ErrorCode::PreimageMismatch.rpc_code());
    assert_eq!(agt, "AGT_PREIMAGE_MISMATCH");

    // 6. Secret path -> AGT_SECRET_REDACTED (-32010); Path traversal -> AGT_PATH_ESCAPE (-32002)!
    let (code, agt, _) = rpc_error(
        &rw,
        18,
        "patch/apply",
        Json::object([
            ("operation", Json::str("add_declaration")),
            (
                "params",
                Json::object([
                    ("path", Json::str(".env")),
                    ("anchor", Json::str("end_of_file")),
                    ("source_text", Json::str("SECRET=1")),
                ]),
            ),
        ]),
    );
    assert_eq!(code, ErrorCode::SecretRedacted.rpc_code());
    assert_eq!(agt, "AGT_SECRET_REDACTED");

    let (code, agt, _) = rpc_error(
        &rw,
        19,
        "patch/apply",
        Json::object([
            ("operation", Json::str("add_declaration")),
            (
                "params",
                Json::object([
                    ("path", Json::str("../outside.nx")),
                    ("anchor", Json::str("end_of_file")),
                    ("source_text", Json::str("fn z() -> I32 = 1")),
                ]),
            ),
        ]),
    );
    assert_eq!(code, ErrorCode::PathEscape.rpc_code());
    assert_eq!(agt, "AGT_PATH_ESCAPE");

    // Disk files unchanged after all rejected attempts.
    assert_eq!(
        fs::read_to_string(ws.join("src/main.nx")).unwrap(),
        main_src
    );
    let _ = fs::remove_dir_all(&ws);
}

#[test]
fn symbols_changed_baseline_tx_id_and_build_incremental_suggest_and_syntax_repair() {
    let good_src = "// top\nfn alpha() -> I32 = 1\n";
    let ws = make_workspace("changed_tx_and_repair", &[("src/lib.nx", good_src)]);
    let rw = write_server(&ws);
    let ro = read_only_server(&ws);

    // 1. Apply a T1 edit adding private `beta()` -> then query `symbols/changed(baseline_tx_id=tx_id)`!
    let applied = rpc_data(
        &rw,
        1,
        "patch/apply",
        Json::object([
            ("operation", Json::str("add_declaration")),
            (
                "params",
                Json::object([
                    ("path", Json::str("src/lib.nx")),
                    ("anchor", Json::str("end_of_file")),
                    ("source_text", Json::str("fn beta() -> I32 = 2")),
                ]),
            ),
        ]),
    );
    let tx_id = applied
        .get("tx_id")
        .and_then(Json::as_str)
        .unwrap()
        .to_string();

    let changed = rpc_result(
        &rw,
        2,
        "symbols/changed",
        Json::object([("baseline_tx_id", Json::str(tx_id.as_str()))]),
    );
    let cdata = changed.get("data").unwrap();
    assert_eq!(
        cdata.get("baseline_tx_id").and_then(Json::as_str),
        Some(tx_id.as_str())
    );
    let changed_str = cdata.to_canonical_string();
    assert!(
        changed_str.contains("beta"),
        "expected added symbol `beta` in: {changed_str}"
    );

    // 2. `build/incremental(repair="syntax")` on a file with unambiguous unclosed `{`!
    let broken_src = "// keep comment\npub fn ok() -> I32 {\n    let v = 1\n    v\n";
    fs::write(ws.join("src/broken.nx"), broken_src).unwrap();

    // In read-only mode, `repair="suggest"` succeeds read-only without modifying disk!
    let sug = rpc_result(
        &ro,
        3,
        "build/incremental",
        Json::object([
            ("operation", Json::str("check")),
            ("path", Json::str("src/broken.nx")),
            ("repair", Json::str("suggest")),
        ]),
    );
    assert_eq!(
        sug.get("data").unwrap().get("audit_tx_id"),
        Some(&Json::Null)
    );
    assert!(
        !sug.get("data")
            .unwrap()
            .get("repair_suggestions")
            .and_then(Json::as_array)
            .unwrap()
            .is_empty(),
        "expected repair suggestions for unclosed brace"
    );
    assert_eq!(
        fs::read_to_string(ws.join("src/broken.nx")).unwrap(),
        broken_src
    );

    // In `--allow-writes` mode, `repair="syntax"` applies Stage A T1 repair atomically via `.nexa/agent-tx/`!
    let rep = rpc_result(
        &rw,
        4,
        "build/incremental",
        Json::object([
            ("operation", Json::str("check")),
            ("path", Json::str("src/broken.nx")),
            ("repair", Json::str("syntax")),
        ]),
    );
    let rdata = rep.get("data").unwrap();
    let rep_tx = rdata
        .get("audit_tx_id")
        .and_then(Json::as_str)
        .expect("syntax repair returns audit_tx_id");
    assert!(rep_tx.starts_with("tx-"));
    assert_eq!(
        rdata.get("build_state").and_then(Json::as_str),
        Some("COMPLETE")
    );
    assert_eq!(rdata.get("release_eligible"), Some(&Json::Bool(true)));
    let repaired_text = fs::read_to_string(ws.join("src/broken.nx")).unwrap();
    assert!(repaired_text.contains("// keep comment\n"));

    // Roll back the syntax repair transaction -> restores original broken bytes identically!
    rpc_result(
        &rw,
        5,
        "patch/rollback",
        Json::object([("tx_id", Json::str(rep_tx))]),
    );
    assert_eq!(
        fs::read_to_string(ws.join("src/broken.nx")).unwrap(),
        broken_src
    );

    let _ = fs::remove_dir_all(&ws);
}
