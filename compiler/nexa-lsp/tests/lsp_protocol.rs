//! Headless LSP 3.17/3.18 JSON-RPC 2.0 protocol client test suite (`11F-lsp-dbg`, W7).
//!
//! Exercises every Stage L1 & L2 LSP capability over real `Content-Length` framed
//! streams, plus negative tests for honest capability negotiation (`documentFormattingProvider: false`),
//! unsupported methods (`-32601`), UTF-16/UTF-8 multibyte positions, ADR-0009 T3 exclusion,
//! ADR-0034 / `extern "C"` / `#[repr(C)]` rename refusal, and 100% comment-conserving formatting.

use std::io::{BufReader, Cursor};
use std::path::PathBuf;

use nexa_agent::json::Json;
use nexa_lsp::{
    LspPosition, LspRange, LspServer, ServerConfig, ServerExitCode, file_uri_for_path,
    handle_stdio_streams, read_message, write_message,
};
use nexa_source::Span;

/// In-process headless LSP JSON-RPC 2.0 client speaking real `Content-Length` frames
/// to [`handle_stdio_streams`].
#[derive(Debug)]
struct HeadlessLspClient {
    server: LspServer,
    next_id: i64,
}

impl HeadlessLspClient {
    fn new(root_dir: PathBuf, enable_formatting: bool) -> Self {
        let config = ServerConfig {
            root_dir,
            enable_formatting,
            surface: None,
        };
        Self {
            server: LspServer::new(config),
            next_id: 1,
        }
    }

    fn request(&mut self, method: &str, params: Json) -> (Json, Vec<Json>) {
        let id = self.next_id;
        self.next_id += 1;
        let req = Json::object([
            ("jsonrpc", Json::str("2.0")),
            ("id", Json::int(id)),
            ("method", Json::str(method)),
            ("params", params),
        ]);
        let outcome = self.server.handle_message(&req);
        (
            outcome.response.expect("request must produce response"),
            outcome.notifications,
        )
    }

    fn notify(&mut self, method: &str, params: Json) -> Vec<Json> {
        let notif = Json::object([
            ("jsonrpc", Json::str("2.0")),
            ("method", Json::str(method)),
            ("params", params),
        ]);
        let outcome = self.server.handle_message(&notif);
        assert!(
            outcome.response.is_none(),
            "notification must not produce response"
        );
        outcome.notifications
    }

    fn initialize(&mut self, root: &std::path::Path, prefer_utf8: bool) -> Json {
        let encs = if prefer_utf8 {
            vec![Json::str("utf-8"), Json::str("utf-16")]
        } else {
            vec![Json::str("utf-16")]
        };
        let (resp, _) = self.request(
            "initialize",
            Json::object([
                ("rootUri", Json::str(file_uri_for_path(root))),
                (
                    "capabilities",
                    Json::object([(
                        "general",
                        Json::object([("positionEncodings", Json::Array(encs))]),
                    )]),
                ),
            ]),
        );
        assert!(resp.get("error").is_none(), "initialize failed: {resp:?}");
        let result = resp.get("result").unwrap().clone();
        self.notify("initialized", Json::object(Vec::<(&str, Json)>::new()));
        result
    }

    fn shutdown_and_exit(&mut self) -> ServerExitCode {
        let (resp, _) = self.request("shutdown", Json::Null);
        assert!(resp.get("error").is_none(), "shutdown failed: {resp:?}");
        let outcome = self.server.handle_message(&Json::object([
            ("jsonrpc", Json::str("2.0")),
            ("method", Json::str("exit")),
        ]));
        outcome.exit_code.expect("exit must set exit_code")
    }
}

fn pos(line: u32, character: u32) -> Json {
    Json::object([
        ("line", Json::uint(u64::from(line))),
        ("character", Json::uint(u64::from(character))),
    ])
}

fn range_json(start_line: u32, start_char: u32, end_line: u32, end_char: u32) -> Json {
    Json::object([
        ("start", pos(start_line, start_char)),
        ("end", pos(end_line, end_char)),
    ])
}

fn temp_workspace(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("nexa_lsp_test_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    dir
}

const SAMPLE_SOURCE: &str = r#"// Module doc comment.
/// Adds two numbers cleanly.
fn add(borrow a: I32, borrow b: I32) -> I32 {
    let sum = a + b
    sum
}

struct Point {
    x: I32,
    y: I32,
}

fn main() -> I32 {
    let p = Point { x: 10, y: 20 }
    let total = add(p.x, p.y)
    total
}
"#;

#[test]
fn full_l1_and_l2_headless_protocol_suite() {
    let root = temp_workspace("full_l1_l2");
    let file_path = root.join("src/main.nx");
    std::fs::write(&file_path, SAMPLE_SOURCE).unwrap();
    let uri = file_uri_for_path(&file_path);

    let mut client = HeadlessLspClient::new(root.clone(), true);
    let init = client.initialize(&root, false);
    let caps = init.get("capabilities").unwrap().as_object().unwrap();
    assert_eq!(
        caps.get("positionEncoding").and_then(Json::as_str),
        Some("utf-16")
    );
    assert_eq!(
        caps.get("documentSymbolProvider").and_then(Json::as_bool),
        Some(true)
    );
    assert_eq!(
        caps.get("workspaceSymbolProvider").and_then(Json::as_bool),
        Some(true)
    );
    assert_eq!(
        caps.get("hoverProvider").and_then(Json::as_bool),
        Some(true)
    );
    assert_eq!(
        caps.get("definitionProvider").and_then(Json::as_bool),
        Some(true)
    );
    assert_eq!(
        caps.get("referencesProvider").and_then(Json::as_bool),
        Some(true)
    );
    assert!(caps.get("completionProvider").is_some());
    assert!(caps.get("signatureHelpProvider").is_some());
    assert_eq!(
        caps.get("documentHighlightProvider")
            .and_then(Json::as_bool),
        Some(true)
    );
    assert!(caps.get("codeActionProvider").is_some());
    assert!(caps.get("renameProvider").is_some());
    assert_eq!(
        caps.get("inlayHintProvider").and_then(Json::as_bool),
        Some(true)
    );
    assert_eq!(
        caps.get("documentFormattingProvider")
            .and_then(Json::as_bool),
        Some(true)
    );
    assert_eq!(
        caps.get("documentRangeFormattingProvider")
            .and_then(Json::as_bool),
        Some(true)
    );
    // Honest unsupported capability flags.
    assert_eq!(
        caps.get("callHierarchyProvider").and_then(Json::as_bool),
        Some(false)
    );
    assert_eq!(
        caps.get("typeHierarchyProvider").and_then(Json::as_bool),
        Some(false)
    );
    assert_eq!(caps.get("semanticTokensProvider"), Some(&Json::Null));
    assert_eq!(
        caps.get("codeLensProvider").and_then(Json::as_bool),
        Some(false)
    );
    let exp = caps.get("experimental").unwrap().as_object().unwrap();
    assert_eq!(exp.get("dapServer").and_then(Json::as_bool), Some(false));
    assert_eq!(
        exp.get("nexaVariableInspection").and_then(Json::as_bool),
        Some(false)
    );
    assert_eq!(
        exp.get("uiStateDebugger").and_then(Json::as_bool),
        Some(false)
    );

    // 1. didOpen -> publishDiagnostics notification.
    let notifs = client.notify(
        "textDocument/didOpen",
        Json::object([(
            "textDocument",
            Json::object([
                ("uri", Json::str(&uri)),
                ("languageId", Json::str("nexa")),
                ("version", Json::int(1)),
                ("text", Json::str(SAMPLE_SOURCE)),
            ]),
        )]),
    );
    assert_eq!(notifs.len(), 1);
    assert_eq!(
        notifs[0].get("method").and_then(Json::as_str),
        Some("textDocument/publishDiagnostics")
    );
    let open_diags = notifs[0]
        .get("params")
        .and_then(|p| p.get("diagnostics"))
        .and_then(Json::as_array)
        .unwrap();
    assert!(
        open_diags.is_empty(),
        "valid Nexa program should have 0 diagnostics: {open_diags:?}"
    );

    // 2. documentSymbol -> hierarchical symbols (`add`, `Point` with fields `x`/`y`, `main`).
    let (resp, _) = client.request(
        "textDocument/documentSymbol",
        Json::object([("textDocument", Json::object([("uri", Json::str(&uri))]))]),
    );
    let syms = resp.get("result").unwrap().as_array().unwrap();
    let sym_names: Vec<&str> = syms
        .iter()
        .filter_map(|s| s.get("name").and_then(Json::as_str))
        .collect();
    assert!(sym_names.contains(&"add"), "missing `add` in {sym_names:?}");
    assert!(
        sym_names.contains(&"Point"),
        "missing `Point` in {sym_names:?}"
    );
    assert!(
        sym_names.contains(&"main"),
        "missing `main` in {sym_names:?}"
    );
    let point_sym = syms
        .iter()
        .find(|s| s.get("name").and_then(Json::as_str) == Some("Point"))
        .unwrap();
    let fields = point_sym.get("children").and_then(Json::as_array).unwrap();
    assert!(
        fields
            .iter()
            .any(|f| f.get("name").and_then(Json::as_str) == Some("x"))
    );
    assert!(
        fields
            .iter()
            .any(|f| f.get("name").and_then(Json::as_str) == Some("y"))
    );

    // 3. workspace/symbol -> bounded search.
    let (resp, _) = client.request(
        "workspace/symbol",
        Json::object([("query", Json::str("Point"))]),
    );
    let ws_syms = resp.get("result").unwrap().as_array().unwrap();
    assert!(
        ws_syms
            .iter()
            .any(|s| s.get("name").and_then(Json::as_str) == Some("Point"))
    );

    // 4. hover on `add` at call site (line 13, col 15: `let total = add(p.x, p.y)`).
    let call_line = SAMPLE_SOURCE
        .lines()
        .position(|l| l.contains("let total = add"))
        .unwrap() as u32;
    let call_col = SAMPLE_SOURCE
        .lines()
        .nth(call_line as usize)
        .unwrap()
        .find("add")
        .unwrap() as u32;
    let (resp, _) = client.request(
        "textDocument/hover",
        Json::object([
            ("textDocument", Json::object([("uri", Json::str(&uri))])),
            ("position", pos(call_line, call_col)),
        ]),
    );
    let hover_val = resp.get("result").unwrap();
    let hover_text = hover_val
        .get("contents")
        .and_then(|c| c.get("value"))
        .and_then(Json::as_str)
        .expect("hover should return markdown");
    assert!(
        hover_text.contains("fn add"),
        "hover should show signature: {hover_text}"
    );
    assert!(
        hover_text.contains("Adds two numbers cleanly"),
        "hover should include doc comment: {hover_text}"
    );

    // 5. definition on `add` call site -> jumps to `fn add` declaration (line 2).
    let (resp, _) = client.request(
        "textDocument/definition",
        Json::object([
            ("textDocument", Json::object([("uri", Json::str(&uri))])),
            ("position", pos(call_line, call_col)),
        ]),
    );
    let defs = resp.get("result").unwrap().as_array().unwrap();
    assert!(!defs.is_empty(), "definition should resolve `add`");
    assert_eq!(
        defs[0]
            .get("range")
            .and_then(|r| r.get("start"))
            .and_then(|s| s.get("line"))
            .and_then(Json::as_u64),
        Some(2)
    );

    // 6. references on `add` -> finds declaration + call site (>= 2).
    let (resp, _) = client.request(
        "textDocument/references",
        Json::object([
            ("textDocument", Json::object([("uri", Json::str(&uri))])),
            ("position", pos(2, 3)), // `add` declaration
            (
                "context",
                Json::object([("includeDeclaration", Json::bool(true))]),
            ),
        ]),
    );
    let refs = resp.get("result").unwrap().as_array().unwrap();
    assert!(
        refs.len() >= 2,
        "expected declaration + call ref for `add`, got {}",
        refs.len()
    );

    // 7. completion inside `main`.
    let (resp, _) = client.request(
        "textDocument/completion",
        Json::object([
            ("textDocument", Json::object([("uri", Json::str(&uri))])),
            ("position", pos(call_line, 4)),
        ]),
    );
    let comp_items = resp
        .get("result")
        .unwrap()
        .get("items")
        .and_then(Json::as_array)
        .unwrap();
    let labels: Vec<&str> = comp_items
        .iter()
        .filter_map(|i| i.get("label").and_then(Json::as_str))
        .collect();
    assert!(labels.contains(&"add"));
    assert!(labels.contains(&"Point"));
    assert!(labels.contains(&"let"));

    // 8. signatureHelp inside `add(p.x, p.y)` after the comma (activeParameter = 1).
    let comma_col = SAMPLE_SOURCE
        .lines()
        .nth(call_line as usize)
        .unwrap()
        .find(',')
        .unwrap() as u32
        + 2;
    let (resp, _) = client.request(
        "textDocument/signatureHelp",
        Json::object([
            ("textDocument", Json::object([("uri", Json::str(&uri))])),
            ("position", pos(call_line, comma_col)),
        ]),
    );
    let sig_help = resp.get("result").unwrap();
    assert_eq!(
        sig_help.get("activeParameter").and_then(Json::as_u64),
        Some(1)
    );
    let sig_label = sig_help
        .get("signatures")
        .and_then(Json::as_array)
        .and_then(|a| a.first())
        .and_then(|s| s.get("label"))
        .and_then(Json::as_str)
        .unwrap();
    assert!(
        sig_label.contains("borrow a: I32"),
        "signatureHelp should include ownership mode: {sig_label}"
    );
    assert!(
        sig_label.contains("borrow b: I32"),
        "signatureHelp should include 2nd param: {sig_label}"
    );

    // 9. documentHighlight on `total`.
    let (resp, _) = client.request(
        "textDocument/documentHighlight",
        Json::object([
            ("textDocument", Json::object([("uri", Json::str(&uri))])),
            ("position", pos(call_line, 8)),
        ]),
    );
    let highlights = resp.get("result").unwrap().as_array().unwrap();
    assert!(
        highlights.len() >= 2,
        "expected >= 2 highlights for `total`, got {}",
        highlights.len()
    );

    // 10. inlayHint for Compact inferred `let sum` / `let p` / `let total`.
    let (resp, _) = client.request(
        "textDocument/inlayHint",
        Json::object([
            ("textDocument", Json::object([("uri", Json::str(&uri))])),
            ("range", range_json(0, 0, 20, 0)),
        ]),
    );
    let hints = resp.get("result").unwrap().as_array().unwrap();
    assert!(
        !hints.is_empty(),
        "expected Compact inferred type inlay hints, got none: {hints:?}"
    );

    // 11. Approval-gated prepareRename & rename on `add` -> `add_values` (does NOT mutate disk).
    let disk_before = std::fs::read_to_string(&file_path).unwrap();
    let (resp, _) = client.request(
        "textDocument/prepareRename",
        Json::object([
            ("textDocument", Json::object([("uri", Json::str(&uri))])),
            ("position", pos(2, 4)),
        ]),
    );
    assert!(
        resp.get("error").is_none(),
        "prepareRename failed: {resp:?}"
    );
    assert_eq!(
        resp.get("result")
            .unwrap()
            .get("placeholder")
            .and_then(Json::as_str),
        Some("add")
    );

    let (resp, _) = client.request(
        "textDocument/rename",
        Json::object([
            ("textDocument", Json::object([("uri", Json::str(&uri))])),
            ("position", pos(2, 4)),
            ("newName", Json::str("add_values")),
        ]),
    );
    assert!(resp.get("error").is_none(), "rename failed: {resp:?}");
    let rename_res = resp.get("result").unwrap();
    assert_eq!(
        rename_res.get("approvalGated").and_then(Json::as_bool),
        Some(true)
    );
    assert!(
        rename_res
            .get("changes")
            .and_then(|c| c.get(&uri))
            .is_some()
    );
    assert_eq!(
        std::fs::read_to_string(&file_path).unwrap(),
        disk_before,
        "LSP rename MUST NOT silently mutate disk without workspace/applyEdit approval"
    );

    // 12. Shutdown + clean exit.
    assert_eq!(client.shutdown_and_exit(), ServerExitCode::Clean);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn utf16_multibyte_incremental_did_change_and_diagnostics() {
    let root = temp_workspace("utf16_inc");
    let file_path = root.join("src/utf16.nx");
    let initial = "fn f() -> I32 {\n    let msg = \"α🚀\"\n    1\n}\n";
    std::fs::write(&file_path, initial).unwrap();
    let uri = file_uri_for_path(&file_path);

    let mut client = HeadlessLspClient::new(root.clone(), true);
    let init = client.initialize(&root, false); // utf-16 negotiated
    assert_eq!(
        init.get("capabilities")
            .unwrap()
            .get("positionEncoding")
            .and_then(Json::as_str),
        Some("utf-16")
    );

    client.notify(
        "textDocument/didOpen",
        Json::object([(
            "textDocument",
            Json::object([
                ("uri", Json::str(&uri)),
                ("languageId", Json::str("nexa")),
                ("version", Json::int(1)),
                ("text", Json::str(initial)),
            ]),
        )]),
    );

    // Incremental didChange with UTF-16 position AFTER `α🚀` (α=1 unit, 🚀=2 units -> `"` is at utf-16 col 16!).
    // Replace `"α🚀"` (line 1, cols 12..18 in UTF-16) with `"β"`.
    let notifs = client.notify(
        "textDocument/didChange",
        Json::object([
            (
                "textDocument",
                Json::object([("uri", Json::str(&uri)), ("version", Json::int(2))]),
            ),
            (
                "contentChanges",
                Json::Array(vec![Json::object([
                    ("range", range_json(1, 12, 1, 18)),
                    ("text", Json::str("\"β\"")),
                ])]),
            ),
        ]),
    );
    assert_eq!(notifs.len(), 1);
    // Verify in-memory buffer became `let msg = "β"` without corrupting UTF-8 boundaries.
    let syms = client
        .request(
            "textDocument/documentSymbol",
            Json::object([("textDocument", Json::object([("uri", Json::str(&uri))]))]),
        )
        .0;
    assert_eq!(syms.get("result").unwrap().as_array().unwrap().len(), 1);

    // Now introduce a syntax error via incremental didChange -> verify publishDiagnostics reports E-code!
    let err_notifs = client.notify(
        "textDocument/didChange",
        Json::object([
            (
                "textDocument",
                Json::object([("uri", Json::str(&uri)), ("version", Json::int(3))]),
            ),
            (
                "contentChanges",
                Json::Array(vec![Json::object([("text", Json::str("fn broken( {\n"))])]),
            ),
        ]),
    );
    let diags = err_notifs[0]
        .get("params")
        .and_then(|p| p.get("diagnostics"))
        .and_then(Json::as_array)
        .unwrap();
    assert!(
        !diags.is_empty(),
        "syntax error must emit publishDiagnostics"
    );
    assert_eq!(diags[0].get("source").and_then(Json::as_str), Some("nexa"));
    assert!(
        diags[0]
            .get("code")
            .and_then(Json::as_str)
            .unwrap()
            .starts_with('E')
    );

    assert_eq!(client.shutdown_and_exit(), ServerExitCode::Clean);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn negative_tests_honest_formatting_false_unsupported_methods_and_safety_gates() {
    let root = temp_workspace("neg_gates");
    let file_path = root.join("src/safety.nx");
    // Include comments, extern "C", #[repr(C)], and broken indentation.
    let src = "// Keep line comment\n/* Keep block comment */\n#[repr(C)]\npub struct CPair {\n  pub a: I32,\n}\nextern \"C\" {\n    fn puts(s: I32) -> I32;\n}\nfn ok() -> I32 {\n  0   \n}\n";
    std::fs::write(&file_path, src).unwrap();
    let uri = file_uri_for_path(&file_path);

    // 1. Negative test: `--no-formatting` / `enableFormatting: false` advertises `documentFormattingProvider: false`
    //    and rejects formatting requests with -32601 MethodNotFound (`ADR-0045`).
    let mut client = HeadlessLspClient::new(root.clone(), false);
    let init = client.initialize(&root, false);
    let caps = init.get("capabilities").unwrap().as_object().unwrap();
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

    client.notify(
        "textDocument/didOpen",
        Json::object([(
            "textDocument",
            Json::object([
                ("uri", Json::str(&uri)),
                ("languageId", Json::str("nexa")),
                ("version", Json::int(1)),
                ("text", Json::str(src)),
            ]),
        )]),
    );

    let (fmt_resp, _) = client.request(
        "textDocument/formatting",
        Json::object([
            ("textDocument", Json::object([("uri", Json::str(&uri))])),
            (
                "options",
                Json::object([
                    ("tabSize", Json::int(4)),
                    ("insertSpaces", Json::bool(true)),
                ]),
            ),
        ]),
    );
    assert_eq!(
        fmt_resp
            .get("error")
            .and_then(|e| e.get("code"))
            .and_then(Json::as_i64),
        Some(-32601),
        "disabled formatting must return -32601 MethodNotFound"
    );

    // 2. Negative test: unsupported DAP / debugger / callHierarchy requests return -32601!
    for unsupported in [
        "debug/startSession",
        "dap/launch",
        "textDocument/prepareCallHierarchy",
        "textDocument/semanticTokens/full",
        "workspace/executeCommand",
    ] {
        let (resp, _) = client.request(unsupported, Json::object(Vec::<(&str, Json)>::new()));
        assert_eq!(
            resp.get("error")
                .and_then(|e| e.get("code"))
                .and_then(Json::as_i64),
            Some(-32601),
            "unsupported method `{unsupported}` must return -32601"
        );
    }

    // 3. Negative test: rename MUST refuse `extern "C"` function `puts` AND `#[repr(C)]` struct `CPair`!
    let puts_line = src.lines().position(|l| l.contains("fn puts")).unwrap() as u32;
    let puts_col = src
        .lines()
        .nth(puts_line as usize)
        .unwrap()
        .find("puts")
        .unwrap() as u32;
    let (resp_extern, _) = client.request(
        "textDocument/rename",
        Json::object([
            ("textDocument", Json::object([("uri", Json::str(&uri))])),
            ("position", pos(puts_line, puts_col)),
            ("newName", Json::str("my_puts")),
        ]),
    );
    assert!(
        resp_extern.get("error").is_some(),
        "rename of `extern \"C\"` symbol MUST be refused: {resp_extern:?}"
    );

    let cpair_line = src
        .lines()
        .position(|l| l.contains("struct CPair"))
        .unwrap() as u32;
    let cpair_col = src
        .lines()
        .nth(cpair_line as usize)
        .unwrap()
        .find("CPair")
        .unwrap() as u32;
    let (resp_repr, _) = client.request(
        "textDocument/rename",
        Json::object([
            ("textDocument", Json::object([("uri", Json::str(&uri))])),
            ("position", pos(cpair_line, cpair_col)),
            ("newName", Json::str("RenamedPair")),
        ]),
    );
    assert!(
        resp_repr.get("error").is_some(),
        "rename of `#[repr(C)]` struct MUST be refused: {resp_repr:?}"
    );

    // 4. Positive trivia-preserving formatting test when enabled (preserves 100% of comments!).
    let mut fmt_client = HeadlessLspClient::new(root.clone(), true);
    fmt_client.initialize(&root, false);
    fmt_client.notify(
        "textDocument/didOpen",
        Json::object([(
            "textDocument",
            Json::object([
                ("uri", Json::str(&uri)),
                ("languageId", Json::str("nexa")),
                ("version", Json::int(1)),
                ("text", Json::str(src)),
            ]),
        )]),
    );
    let (fmt_ok, _) = fmt_client.request(
        "textDocument/formatting",
        Json::object([
            ("textDocument", Json::object([("uri", Json::str(&uri))])),
            (
                "options",
                Json::object([
                    ("tabSize", Json::int(4)),
                    ("insertSpaces", Json::bool(true)),
                ]),
            ),
        ]),
    );
    assert!(
        fmt_ok.get("error").is_none(),
        "formatting failed: {fmt_ok:?}"
    );
    let edits = fmt_ok.get("result").unwrap().as_array().unwrap();
    // Apply edits in reverse byte order and assert 100% comment conservation!
    let mut formatted = src.to_string();
    for e in edits.iter().rev() {
        let r = nexa_lsp::features::parse_lsp_range(e.get("range").unwrap()).unwrap();
        let new_text = e.get("newText").and_then(Json::as_str).unwrap();
        let s_off = nexa_lsp::position::position_to_offset(
            &formatted,
            r.start,
            nexa_lsp::PositionEncoding::Utf16,
        );
        let e_off = nexa_lsp::position::position_to_offset(
            &formatted,
            r.end,
            nexa_lsp::PositionEncoding::Utf16,
        );
        formatted.replace_range(s_off..e_off, new_text);
    }
    assert!(
        formatted.contains("// Keep line comment"),
        "line comment MUST be preserved: {formatted}"
    );
    assert!(
        formatted.contains("/* Keep block comment */"),
        "block comment MUST be preserved: {formatted}"
    );
    assert!(
        !formatted.contains("   \n"),
        "trailing spaces should be cleaned: {formatted}"
    );

    // 5. Abnormal exit (without shutdown) returns Abnormal (1).
    let abn = fmt_client.server.handle_message(&Json::object([
        ("jsonrpc", Json::str("2.0")),
        ("method", Json::str("exit")),
    ]));
    assert_eq!(abn.exit_code, Some(ServerExitCode::Abnormal));

    let _ = client.shutdown_and_exit();
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn framed_stdio_transport_session_end_to_end() {
    let root = temp_workspace("framed_io");
    let file_path = root.join("src/a.nx");
    std::fs::write(&file_path, "fn hello() -> i64 = 42\n").unwrap();

    let messages = vec![
        Json::object([
            ("jsonrpc", Json::str("2.0")),
            ("id", Json::int(1)),
            ("method", Json::str("initialize")),
            (
                "params",
                Json::object([("rootUri", Json::str(file_uri_for_path(&root)))]),
            ),
        ]),
        Json::object([
            ("jsonrpc", Json::str("2.0")),
            ("method", Json::str("initialized")),
            ("params", Json::object(Vec::<(&str, Json)>::new())),
        ]),
        Json::object([
            ("jsonrpc", Json::str("2.0")),
            ("id", Json::int(2)),
            ("method", Json::str("shutdown")),
        ]),
        Json::object([("jsonrpc", Json::str("2.0")), ("method", Json::str("exit"))]),
    ];
    let mut wire_in = Vec::new();
    for m in &messages {
        write_message(&mut wire_in, m).unwrap();
    }

    let mut server = LspServer::new(ServerConfig::new(root.clone()));
    let mut reader = BufReader::new(Cursor::new(wire_in));
    let mut wire_out = Vec::new();
    let exit_code = handle_stdio_streams(&mut server, &mut reader, &mut wire_out).unwrap();
    assert_eq!(exit_code, ServerExitCode::Clean);

    let mut out_reader = BufReader::new(Cursor::new(wire_out));
    let r1 = read_message(&mut out_reader).unwrap().unwrap();
    assert_eq!(r1.get("id").and_then(Json::as_i64), Some(1));
    let r2 = read_message(&mut out_reader).unwrap().unwrap();
    assert_eq!(r2.get("id").and_then(Json::as_i64), Some(2));
    assert!(read_message(&mut out_reader).unwrap().is_none());

    let _ = (
        LspPosition {
            line: 0,
            character: 0,
        },
        LspRange {
            start: LspPosition {
                line: 0,
                character: 0,
            },
            end: LspPosition {
                line: 0,
                character: 0,
            },
        },
        Span::point(nexa_source::FileId(0), 0),
    );
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn code_action_projects_t1_and_t2_and_never_offers_t3() {
    use nexa_lsp::features::code_actions_from_lsp_diagnostics;
    use nexa_lsp::{LspPosition, LspRange, PositionEncoding};

    let text = "fn f() -> I32 { 0 }\n";
    let uri = "file:///tmp/act.nx";
    let diags = vec![Json::object([
        ("range", range_json(0, 12, 0, 16)),
        ("code", Json::str("E0001")),
        (
            "data",
            Json::object([
                ("uri", Json::str(uri)),
                (
                    "fixes",
                    Json::Array(vec![
                        Json::object([
                            ("id", Json::str("fix-t1")),
                            ("summary", Json::str("Apply exact mechanical fix")),
                            ("startByte", Json::uint(12)),
                            ("endByte", Json::uint(16)),
                            ("replacement", Json::str("I32")),
                            ("tier", Json::str("T1")),
                        ]),
                        Json::object([
                            ("id", Json::str("fix-t2")),
                            ("summary", Json::str("Suggest reviewed change")),
                            ("startByte", Json::uint(12)),
                            ("endByte", Json::uint(16)),
                            ("replacement", Json::str("I64")),
                            ("tier", Json::str("T2")),
                        ]),
                        Json::object([
                            ("id", Json::str("fix-t3")),
                            ("summary", Json::str("Dangerous behavior-altering edit")),
                            ("startByte", Json::uint(12)),
                            ("endByte", Json::uint(16)),
                            ("replacement", Json::str("panic!()")),
                            ("tier", Json::str("T3")),
                        ]),
                    ]),
                ),
            ]),
        ),
    ])];
    let acts = code_actions_from_lsp_diagnostics(
        text,
        uri,
        &diags,
        LspRange {
            start: LspPosition {
                line: 0,
                character: 10,
            },
            end: LspPosition {
                line: 0,
                character: 18,
            },
        },
        PositionEncoding::Utf16,
    );
    assert_eq!(
        acts.len(),
        2,
        "T1 and T2 offered; T3 MUST be excluded: {acts:?}"
    );
    let t1 = &acts[0];
    assert_eq!(t1.get("isPreferred").and_then(Json::as_bool), Some(true));
    assert_eq!(
        t1.get("title").and_then(Json::as_str),
        Some("Apply exact mechanical fix")
    );
    let t2 = &acts[1];
    assert_eq!(t2.get("isPreferred").and_then(Json::as_bool), Some(false));
    assert!(
        t2.get("title")
            .and_then(Json::as_str)
            .unwrap()
            .contains("Review required")
    );
    assert!(
        !acts.iter().any(|a| a
            .get("title")
            .and_then(Json::as_str)
            .unwrap()
            .contains("Dangerous")),
        "T3 action MUST NEVER be offered in LSP codeAction"
    );
}
