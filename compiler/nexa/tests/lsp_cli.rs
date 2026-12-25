//! End-to-end CLI process test for `nexa lsp` over real OS stdin/stdout pipes (`11F-lsp-dbg`).

use std::io::{BufReader, Write};
use std::process::{Command, Stdio};

use nexa_agent::json::Json;
use nexa_lsp::{file_uri_for_path, read_message, write_message};

#[test]
fn nexa_lsp_binary_speaks_framed_jsonrpc_over_stdio_and_exits_cleanly() {
    let dir = std::env::temp_dir().join(format!("nexa_lsp_cli_test_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    let file = dir.join("src/main.nx");
    let src = "fn main() -> I32 {\n    7\n}\n";
    std::fs::write(&file, src).unwrap();
    let uri = file_uri_for_path(&file);

    let bin = env!("CARGO_BIN_EXE_nexa");
    let mut child = Command::new(bin)
        .args(["lsp", "--root", dir.to_str().unwrap()])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn `nexa lsp`");

    let mut stdin = child.stdin.take().unwrap();
    let mut stdout = BufReader::new(child.stdout.take().unwrap());

    let send = |w: &mut std::process::ChildStdin, m: &Json| {
        let mut buf = Vec::new();
        write_message(&mut buf, m).unwrap();
        w.write_all(&buf).unwrap();
        w.flush().unwrap();
    };

    send(
        &mut stdin,
        &Json::object([
            ("jsonrpc", Json::str("2.0")),
            ("id", Json::int(1)),
            ("method", Json::str("initialize")),
            (
                "params",
                Json::object([("rootUri", Json::str(file_uri_for_path(&dir)))]),
            ),
        ]),
    );
    let init_resp = read_message(&mut stdout).unwrap().unwrap();
    assert_eq!(init_resp.get("id").and_then(Json::as_i64), Some(1));
    let caps = init_resp
        .get("result")
        .unwrap()
        .get("capabilities")
        .unwrap()
        .as_object()
        .unwrap();
    assert_eq!(
        caps.get("documentSymbolProvider").and_then(Json::as_bool),
        Some(true)
    );
    assert_eq!(
        caps.get("experimental")
            .unwrap()
            .get("dapServer")
            .and_then(Json::as_bool),
        Some(false)
    );

    send(
        &mut stdin,
        &Json::object([
            ("jsonrpc", Json::str("2.0")),
            ("method", Json::str("initialized")),
            ("params", Json::object(Vec::<(&str, Json)>::new())),
        ]),
    );
    send(
        &mut stdin,
        &Json::object([
            ("jsonrpc", Json::str("2.0")),
            ("method", Json::str("textDocument/didOpen")),
            (
                "params",
                Json::object([(
                    "textDocument",
                    Json::object([
                        ("uri", Json::str(&uri)),
                        ("languageId", Json::str("nexa")),
                        ("version", Json::int(1)),
                        ("text", Json::str(src)),
                    ]),
                )]),
            ),
        ]),
    );
    let pub_notif = read_message(&mut stdout).unwrap().unwrap();
    assert_eq!(
        pub_notif.get("method").and_then(Json::as_str),
        Some("textDocument/publishDiagnostics")
    );

    send(
        &mut stdin,
        &Json::object([
            ("jsonrpc", Json::str("2.0")),
            ("id", Json::int(2)),
            ("method", Json::str("textDocument/documentSymbol")),
            (
                "params",
                Json::object([("textDocument", Json::object([("uri", Json::str(&uri))]))]),
            ),
        ]),
    );
    let sym_resp = read_message(&mut stdout).unwrap().unwrap();
    assert_eq!(sym_resp.get("id").and_then(Json::as_i64), Some(2));
    assert_eq!(sym_resp.get("result").unwrap().as_array().unwrap().len(), 1);

    send(
        &mut stdin,
        &Json::object([
            ("jsonrpc", Json::str("2.0")),
            ("id", Json::int(3)),
            ("method", Json::str("shutdown")),
        ]),
    );
    let sh_resp = read_message(&mut stdout).unwrap().unwrap();
    assert_eq!(sh_resp.get("id").and_then(Json::as_i64), Some(3));

    send(
        &mut stdin,
        &Json::object([("jsonrpc", Json::str("2.0")), ("method", Json::str("exit"))]),
    );
    drop(stdin);

    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "`nexa lsp` must exit 0 after shutdown+exit"
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("nexa-lsp"),
        "startup log goes to stderr: {stderr}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn nexa_lsp_no_formatting_flag_advertises_false() {
    let dir = std::env::temp_dir().join(format!("nexa_lsp_nofmt_test_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let bin = env!("CARGO_BIN_EXE_nexa");
    let mut child = Command::new(bin)
        .args(["lsp", "--root", dir.to_str().unwrap(), "--no-formatting"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn `nexa lsp --no-formatting`");

    let mut stdin = child.stdin.take().unwrap();
    let mut stdout = BufReader::new(child.stdout.take().unwrap());

    let send = |w: &mut std::process::ChildStdin, m: &Json| {
        let mut buf = Vec::new();
        write_message(&mut buf, m).unwrap();
        w.write_all(&buf).unwrap();
        w.flush().unwrap();
    };

    send(
        &mut stdin,
        &Json::object([
            ("jsonrpc", Json::str("2.0")),
            ("id", Json::int(1)),
            ("method", Json::str("initialize")),
            (
                "params",
                Json::object([("rootUri", Json::str(file_uri_for_path(&dir)))]),
            ),
        ]),
    );
    let init_resp = read_message(&mut stdout).unwrap().unwrap();
    let caps = init_resp
        .get("result")
        .unwrap()
        .get("capabilities")
        .unwrap()
        .as_object()
        .unwrap();
    assert_eq!(
        caps.get("documentFormattingProvider")
            .and_then(Json::as_bool),
        Some(false)
    );
    assert_eq!(
        caps.get("documentRangeFormattingProvider")
            .and_then(Json::as_bool),
        Some(false)
    );

    send(
        &mut stdin,
        &Json::object([
            ("jsonrpc", Json::str("2.0")),
            ("id", Json::int(2)),
            ("method", Json::str("shutdown")),
        ]),
    );
    let _ = read_message(&mut stdout).unwrap().unwrap();
    send(
        &mut stdin,
        &Json::object([("jsonrpc", Json::str("2.0")), ("method", Json::str("exit"))]),
    );
    drop(stdin);
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success());

    let _ = std::fs::remove_dir_all(&dir);
}
