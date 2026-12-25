//! LSP 3.17/3.18 JSON-RPC 2.0 server state machine and stdio loop (`nexa lsp`).
//!
//! Security & honesty guarantees (`LSP_DEBUGGER_PROFILER.md §3.1–§3.3`, `ADR-0045`):
//! - Strictly stdio (`stdin`/`stdout`); NEVER opens any TCP socket.
//! - Logs ONLY to `stderr`.
//! - Advertises exact implemented capabilities and sets unsupported capabilities to `false`.
//! - Rejects unsupported methods (including DAP/debugger methods) with `-32601 MethodNotFound`.
//! - Unsaved editor buffers stay strictly in memory; `rename` and `formatting` return
//!   `WorkspaceEdit` proposals for editor/user approval and NEVER silently write to disk.

use std::io::{self, BufRead, BufReader, BufWriter, Write};
use std::path::PathBuf;

use nexa_agent::json::Json;
use nexa_ast::Surface;

use crate::features::{
    RenameOutcome, build_diagnostics, code_actions, code_actions_from_lsp_diagnostics, completion,
    document_highlight, document_symbols, find_references, format_region_edits, goto_definition,
    hover, inlay_hints, lsp_position_to_offset, parse_lsp_position, parse_lsp_range,
    prepare_rename_at, rename_at, signature_help, workspace_symbols,
};
use crate::position::{PositionEncoding, file_uri_to_path, path_to_file_uri};
use crate::transport::{TransportError, read_message, write_message};
use crate::workspace::{ContentChange, WorkspaceState};

/// LSP protocol version implemented by `nexa-lsp`.
pub const LSP_PROTOCOL_VERSION: &str = "3.17";
/// Server identifier returned in `initializeResult.serverInfo`.
pub const LSP_SERVER_NAME: &str = "nexa-lsp";

// Standard JSON-RPC 2.0 & LSP error codes.
const ERR_PARSE_ERROR: i64 = -32700;
const ERR_INVALID_REQUEST: i64 = -32600;
const ERR_METHOD_NOT_FOUND: i64 = -32601;
const ERR_INVALID_PARAMS: i64 = -32602;
const ERR_SERVER_NOT_INITIALIZED: i64 = -32002;

/// Exit status returned by `exit` notification per LSP 3.17 spec.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ServerExitCode {
    /// Clean exit (`exit` received after `shutdown`).
    Clean = 0,
    /// Abnormal exit (`exit` received without prior `shutdown`).
    Abnormal = 1,
}

/// Configuration for [`LspServer`].
#[derive(Clone, Debug)]
pub struct ServerConfig {
    /// Workspace root directory (defaults to current working directory).
    pub root_dir: PathBuf,
    /// Whether trivia-preserving formatting (`nexa-edit::format_affected_region`) is enabled.
    /// When `false`, `documentFormattingProvider` and `documentRangeFormattingProvider` are
    /// explicitly advertised as `false` and requests return `-32601 MethodNotFound` (`ADR-0045`).
    pub enable_formatting: bool,
    /// Optional explicit surface override (`compact` / `pro` / `mixed`).
    pub surface: Option<Surface>,
}

impl ServerConfig {
    /// Default configuration rooted at `root_dir` with trivia-preserving formatting enabled.
    #[must_use]
    pub fn new(root_dir: PathBuf) -> Self {
        Self {
            root_dir,
            enable_formatting: true,
            surface: None,
        }
    }
}

/// Result of processing one incoming JSON-RPC message.
#[derive(Debug, Default)]
pub struct HandleOutcome {
    /// Optional JSON-RPC response (present for requests, `None` for notifications).
    pub response: Option<Json>,
    /// Server-initiated notifications (e.g. `textDocument/publishDiagnostics`).
    pub notifications: Vec<Json>,
    /// Set when the client sent `exit`.
    pub exit_code: Option<ServerExitCode>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum LifecycleState {
    Uninitialized,
    Initialized,
    Shutdown,
}

/// Headless LSP 3.17/3.18 server engine.
#[derive(Debug)]
pub struct LspServer {
    config: ServerConfig,
    workspace: WorkspaceState,
    lifecycle: LifecycleState,
    shutdown_requested: bool,
}

impl LspServer {
    /// Creates a new LSP server with the given [`ServerConfig`].
    #[must_use]
    pub fn new(config: ServerConfig) -> Self {
        let workspace = WorkspaceState::new(config.root_dir.clone(), config.surface);
        Self {
            config,
            workspace,
            lifecycle: LifecycleState::Uninitialized,
            shutdown_requested: false,
        }
    }

    /// Returns the negotiated position encoding.
    #[must_use]
    pub fn position_encoding(&self) -> PositionEncoding {
        self.workspace.position_encoding
    }

    /// Returns whether formatting is currently enabled.
    #[must_use]
    pub fn formatting_enabled(&self) -> bool {
        self.config.enable_formatting
    }

    /// Returns the workspace root directory.
    #[must_use]
    pub fn root_dir(&self) -> &std::path::Path {
        &self.workspace.root_dir
    }

    /// Processes one parsed JSON-RPC 2.0 message and returns response, notifications, and exit state.
    pub fn handle_message(&mut self, msg: &Json) -> HandleOutcome {
        let Some(obj) = msg.as_object() else {
            return HandleOutcome {
                response: Some(error_response(
                    Json::Null,
                    ERR_INVALID_REQUEST,
                    "JSON-RPC message must be an object",
                )),
                notifications: Vec::new(),
                exit_code: None,
            };
        };

        let method = obj.get("method").and_then(Json::as_str);
        let id = obj.get("id").cloned();
        let params = obj.get("params");

        let Some(method) = method else {
            // Response from client (e.g. to server request) — ignore silently.
            return HandleOutcome::default();
        };

        // Notifications vs requests.
        let is_request = id.is_some() && !matches!(id, Some(Json::Null));
        let req_id = id.unwrap_or(Json::Null);

        match method {
            "initialize" => self.on_initialize(req_id, params),
            "initialized" => {
                if self.lifecycle == LifecycleState::Uninitialized {
                    self.lifecycle = LifecycleState::Initialized;
                }
                HandleOutcome::default()
            }
            "shutdown" => self.on_shutdown(req_id),
            "exit" => {
                let code = if self.shutdown_requested {
                    ServerExitCode::Clean
                } else {
                    ServerExitCode::Abnormal
                };
                HandleOutcome {
                    response: None,
                    notifications: Vec::new(),
                    exit_code: Some(code),
                }
            }
            _ if !is_request && method.starts_with("$/") => {
                // CancelRequest / Progress notifications from client — accept silently.
                HandleOutcome::default()
            }
            _ if self.lifecycle == LifecycleState::Uninitialized => {
                if is_request {
                    HandleOutcome {
                        response: Some(error_response(
                            req_id,
                            ERR_SERVER_NOT_INITIALIZED,
                            "server has not received `initialize`",
                        )),
                        notifications: Vec::new(),
                        exit_code: None,
                    }
                } else {
                    HandleOutcome::default()
                }
            }
            _ if self.lifecycle == LifecycleState::Shutdown => {
                if is_request {
                    HandleOutcome {
                        response: Some(error_response(
                            req_id,
                            ERR_INVALID_REQUEST,
                            "server is shutting down",
                        )),
                        notifications: Vec::new(),
                        exit_code: None,
                    }
                } else {
                    HandleOutcome::default()
                }
            }
            "textDocument/didOpen" => self.on_did_open(params),
            "textDocument/didChange" => self.on_did_change(params),
            "textDocument/didSave" => self.on_did_save(params),
            "textDocument/didClose" => self.on_did_close(params),
            "textDocument/documentSymbol" => self.on_document_symbol(req_id, params),
            "workspace/symbol" => self.on_workspace_symbol(req_id, params),
            "textDocument/hover" => self.on_hover(req_id, params),
            "textDocument/definition" => self.on_definition(req_id, params),
            "textDocument/references" => self.on_references(req_id, params),
            "textDocument/completion" => self.on_completion(req_id, params),
            "textDocument/signatureHelp" => self.on_signature_help(req_id, params),
            "textDocument/documentHighlight" => self.on_document_highlight(req_id, params),
            "textDocument/codeAction" => self.on_code_action(req_id, params),
            "textDocument/prepareRename" => self.on_prepare_rename(req_id, params),
            "textDocument/rename" => self.on_rename(req_id, params),
            "textDocument/inlayHint" => self.on_inlay_hint(req_id, params),
            "textDocument/formatting" => self.on_formatting(req_id, params),
            "textDocument/rangeFormatting" => self.on_range_formatting(req_id, params),
            _ => {
                // Honesty boundary: unsupported methods (including DAP/debugger commands)
                // MUST return standard JSON-RPC -32601 MethodNotFound.
                if is_request {
                    HandleOutcome {
                        response: Some(error_response(
                            req_id,
                            ERR_METHOD_NOT_FOUND,
                            &format!("method not supported by nexa-lsp: `{method}`"),
                        )),
                        notifications: Vec::new(),
                        exit_code: None,
                    }
                } else {
                    HandleOutcome::default()
                }
            }
        }
    }

    fn on_initialize(&mut self, req_id: Json, params: Option<&Json>) -> HandleOutcome {
        if let Some(p) = params.and_then(Json::as_object) {
            // Root URI / rootPath override if provided by client.
            if let Some(root_uri) = p.get("rootUri").and_then(Json::as_str)
                && let Ok(path) = file_uri_to_path(root_uri)
            {
                self.workspace.root_dir = path;
            } else if let Some(root_path) = p.get("rootPath").and_then(Json::as_str) {
                self.workspace.root_dir = PathBuf::from(root_path);
            }

            // Negotiate positionEncoding (prefer utf-8 if client advertises it, else utf-16).
            if let Some(encs) = p
                .get("capabilities")
                .and_then(Json::as_object)
                .and_then(|c| c.get("general"))
                .and_then(Json::as_object)
                .and_then(|g| g.get("positionEncodings"))
                .and_then(Json::as_array)
            {
                let parsed: Vec<PositionEncoding> = encs
                    .iter()
                    .filter_map(Json::as_str)
                    .filter_map(PositionEncoding::parse)
                    .collect();
                if parsed.contains(&PositionEncoding::Utf8) {
                    self.workspace.position_encoding = PositionEncoding::Utf8;
                } else {
                    self.workspace.position_encoding = PositionEncoding::Utf16;
                }
            }

            // Honor explicit `initializationOptions.enableFormatting` boolean override.
            if let Some(init_opts) = p.get("initializationOptions").and_then(Json::as_object)
                && let Some(flag) = init_opts.get("enableFormatting").and_then(Json::as_bool)
            {
                self.config.enable_formatting = flag;
            }
        }

        self.workspace.discover_workspace_files();
        self.lifecycle = LifecycleState::Initialized;

        let capabilities = self.build_capabilities_json();
        let result = Json::object([
            ("capabilities", capabilities),
            (
                "serverInfo",
                Json::object([
                    ("name", Json::str(LSP_SERVER_NAME)),
                    ("version", Json::str(env!("CARGO_PKG_VERSION"))),
                ]),
            ),
        ]);

        HandleOutcome {
            response: Some(ok_response(req_id, result)),
            notifications: Vec::new(),
            exit_code: None,
        }
    }

    /// Constructs the honest LSP 3.17/3.18 `ServerCapabilities` object.
    ///
    /// Unsupported capabilities are explicitly advertised as `false` (`ADR-0045`,
    /// `LSP_DEBUGGER_PROFILER.md §3.2–§3.3`).
    #[must_use]
    pub fn build_capabilities_json(&self) -> Json {
        let fmt_flag = self.config.enable_formatting;
        Json::object([
            // Position encoding & text document sync (incremental = 2).
            (
                "positionEncoding",
                Json::str(self.workspace.position_encoding.as_str()),
            ),
            (
                "textDocumentSync",
                Json::object([
                    ("openClose", Json::bool(true)),
                    ("change", Json::uint(2)), // Incremental
                    ("save", Json::object([("includeText", Json::bool(true))])),
                ]),
            ),
            // Stage L1 capabilities (implemented).
            ("documentSymbolProvider", Json::bool(true)),
            ("workspaceSymbolProvider", Json::bool(true)),
            ("hoverProvider", Json::bool(true)),
            ("definitionProvider", Json::bool(true)),
            ("referencesProvider", Json::bool(true)),
            // Stage L2 capabilities (implemented).
            (
                "completionProvider",
                Json::object([
                    (
                        "triggerCharacters",
                        Json::Array(vec![Json::str("."), Json::str(":"), Json::str(":")]),
                    ),
                    ("resolveProvider", Json::bool(false)),
                ]),
            ),
            (
                "signatureHelpProvider",
                Json::object([(
                    "triggerCharacters",
                    Json::Array(vec![Json::str("("), Json::str(",")]),
                )]),
            ),
            ("documentHighlightProvider", Json::bool(true)),
            (
                "codeActionProvider",
                Json::object([(
                    "codeActionKinds",
                    Json::Array(vec![
                        Json::str("quickfix"),
                        Json::str("quickfix.reviewRequired"),
                    ]),
                )]),
            ),
            (
                "renameProvider",
                Json::object([("prepareProvider", Json::bool(true))]),
            ),
            ("inlayHintProvider", Json::bool(true)),
            // Trivia-preserving formatting (nexa-edit::format_affected_region, ADR-0042).
            // Explicitly `false` when disabled (`--no-formatting` / `enableFormatting: false`).
            ("documentFormattingProvider", Json::bool(fmt_flag)),
            ("documentRangeFormattingProvider", Json::bool(fmt_flag)),
            // Explicitly advertised unsupported capabilities (honesty boundary).
            ("declarationProvider", Json::bool(false)),
            ("typeDefinitionProvider", Json::bool(false)),
            ("implementationProvider", Json::bool(false)),
            ("callHierarchyProvider", Json::bool(false)),
            ("typeHierarchyProvider", Json::bool(false)),
            ("semanticTokensProvider", Json::Null),
            ("foldingRangeProvider", Json::bool(false)),
            ("selectionRangeProvider", Json::bool(false)),
            ("codeLensProvider", Json::bool(false)),
            ("documentOnTypeFormattingProvider", Json::Null),
            ("executeCommandProvider", Json::bool(false)),
            (
                "experimental",
                Json::object([
                    ("dapServer", Json::bool(false)),
                    ("nexaVariableInspection", Json::bool(false)),
                    ("ownershipStateInspection", Json::bool(false)),
                    ("uiStateDebugger", Json::bool(false)),
                ]),
            ),
        ])
    }

    fn on_shutdown(&mut self, req_id: Json) -> HandleOutcome {
        self.shutdown_requested = true;
        self.lifecycle = LifecycleState::Shutdown;
        HandleOutcome {
            response: Some(ok_response(req_id, Json::Null)),
            notifications: Vec::new(),
            exit_code: None,
        }
    }

    fn on_did_open(&mut self, params: Option<&Json>) -> HandleOutcome {
        let Some(td) = params
            .and_then(Json::as_object)
            .and_then(|p| p.get("textDocument"))
            .and_then(Json::as_object)
        else {
            return HandleOutcome::default();
        };
        let Some(uri) = td.get("uri").and_then(Json::as_str) else {
            return HandleOutcome::default();
        };
        let text = td
            .get("text")
            .and_then(Json::as_str)
            .unwrap_or("")
            .to_string();
        let version = td.get("version").and_then(Json::as_i64).unwrap_or(1);
        let lang = td
            .get("languageId")
            .and_then(Json::as_str)
            .unwrap_or("nexa")
            .to_string();

        match self.workspace.open_document(uri, lang, version, text) {
            Ok(path) => self.publish_diagnostics_for(&path, uri),
            Err(_) => HandleOutcome::default(),
        }
    }

    fn on_did_change(&mut self, params: Option<&Json>) -> HandleOutcome {
        let Some(p) = params.and_then(Json::as_object) else {
            return HandleOutcome::default();
        };
        let Some(td) = p.get("textDocument").and_then(Json::as_object) else {
            return HandleOutcome::default();
        };
        let Some(uri) = td.get("uri").and_then(Json::as_str) else {
            return HandleOutcome::default();
        };
        let version = td.get("version").and_then(Json::as_i64).unwrap_or(1);
        let enc = self.workspace.position_encoding;

        let mut changes = Vec::new();
        if let Some(arr) = p.get("contentChanges").and_then(Json::as_array) {
            for ch in arr {
                let Some(co) = ch.as_object() else {
                    continue;
                };
                let new_text = co
                    .get("text")
                    .and_then(Json::as_str)
                    .unwrap_or("")
                    .to_string();
                if let Some(range_val) = co.get("range").and_then(parse_lsp_range) {
                    changes.push(ContentChange::Incremental {
                        range: range_val,
                        text: new_text,
                    });
                } else {
                    changes.push(ContentChange::Full(new_text));
                }
            }
        }
        let _ = enc;
        match self.workspace.change_document(uri, version, changes) {
            Ok(path) => self.publish_diagnostics_for(&path, uri),
            Err(_) => HandleOutcome::default(),
        }
    }

    fn on_did_save(&mut self, params: Option<&Json>) -> HandleOutcome {
        let Some(p) = params.and_then(Json::as_object) else {
            return HandleOutcome::default();
        };
        let Some(uri) = p
            .get("textDocument")
            .and_then(Json::as_object)
            .and_then(|td| td.get("uri"))
            .and_then(Json::as_str)
        else {
            return HandleOutcome::default();
        };
        let text = p.get("text").and_then(Json::as_str).map(str::to_string);
        match self.workspace.save_document(uri, text) {
            Ok(path) => self.publish_diagnostics_for(&path, uri),
            Err(_) => HandleOutcome::default(),
        }
    }

    fn on_did_close(&mut self, params: Option<&Json>) -> HandleOutcome {
        let Some(uri) = extract_doc_uri(params) else {
            return HandleOutcome::default();
        };
        let _ = self.workspace.close_document(&uri);
        // Clear diagnostics for closed document per LSP convention.
        let notif = Json::object([
            ("jsonrpc", Json::str("2.0")),
            ("method", Json::str("textDocument/publishDiagnostics")),
            (
                "params",
                Json::object([
                    ("uri", Json::str(&uri)),
                    ("diagnostics", Json::Array(vec![])),
                ]),
            ),
        ]);
        HandleOutcome {
            response: None,
            notifications: vec![notif],
            exit_code: None,
        }
    }

    fn publish_diagnostics_for(&self, path: &std::path::Path, uri: &str) -> HandleOutcome {
        let snapshot = self.workspace.analyze_snapshot(path);
        let enc = self.workspace.position_encoding;
        let diags = snapshot
            .file_by_path(&crate::workspace::normalize_path(path))
            .map(|f| build_diagnostics(&snapshot, f.file_id, uri, enc))
            .unwrap_or_default();
        let notif = Json::object([
            ("jsonrpc", Json::str("2.0")),
            ("method", Json::str("textDocument/publishDiagnostics")),
            (
                "params",
                Json::object([("uri", Json::str(uri)), ("diagnostics", Json::Array(diags))]),
            ),
        ]);
        HandleOutcome {
            response: None,
            notifications: vec![notif],
            exit_code: None,
        }
    }

    fn on_document_symbol(&self, req_id: Json, params: Option<&Json>) -> HandleOutcome {
        let Some(uri) = extract_doc_uri(params) else {
            return invalid_params(req_id, "missing textDocument.uri");
        };
        let Ok(path) = file_uri_to_path(&uri) else {
            return invalid_params(req_id, "invalid file URI");
        };
        let snapshot = self.workspace.analyze_snapshot(&path);
        let enc = self.workspace.position_encoding;
        let syms = snapshot
            .file_by_path(&crate::workspace::normalize_path(&path))
            .map(|f| document_symbols(&snapshot, f.file_id, enc))
            .unwrap_or_default();
        ok_outcome(req_id, Json::Array(syms))
    }

    fn on_workspace_symbol(&self, req_id: Json, params: Option<&Json>) -> HandleOutcome {
        let query = params
            .and_then(Json::as_object)
            .and_then(|p| p.get("query"))
            .and_then(Json::as_str)
            .unwrap_or("");
        // Analyze across open docs + discovered workspace files.
        let anchor = self
            .workspace
            .open_docs
            .keys()
            .next()
            .cloned()
            .or_else(|| self.workspace.all_known_paths().into_iter().next())
            .unwrap_or_else(|| self.workspace.root_dir.join("main.nx"));
        let snapshot = self.workspace.analyze_snapshot(&anchor);
        let syms = workspace_symbols(&snapshot, query, self.workspace.position_encoding);
        ok_outcome(req_id, Json::Array(syms))
    }

    fn on_hover(&self, req_id: Json, params: Option<&Json>) -> HandleOutcome {
        let Some((uri, pos)) = extract_doc_position(params) else {
            return invalid_params(req_id, "missing textDocument.uri or position");
        };
        let Ok(path) = file_uri_to_path(&uri) else {
            return invalid_params(req_id, "invalid file URI");
        };
        let enc = self.workspace.position_encoding;
        let snapshot = self.workspace.analyze_snapshot(&path);
        let res = snapshot
            .file_by_path(&crate::workspace::normalize_path(&path))
            .and_then(|f| {
                let off = lsp_position_to_offset(&f.text, pos, enc);
                hover(&snapshot, f.file_id, off, enc)
            })
            .unwrap_or(Json::Null);
        ok_outcome(req_id, res)
    }

    fn on_definition(&self, req_id: Json, params: Option<&Json>) -> HandleOutcome {
        let Some((uri, pos)) = extract_doc_position(params) else {
            return invalid_params(req_id, "missing textDocument.uri or position");
        };
        let Ok(path) = file_uri_to_path(&uri) else {
            return invalid_params(req_id, "invalid file URI");
        };
        let enc = self.workspace.position_encoding;
        let snapshot = self.workspace.analyze_snapshot(&path);
        let locs = snapshot
            .file_by_path(&crate::workspace::normalize_path(&path))
            .map(|f| {
                let off = lsp_position_to_offset(&f.text, pos, enc);
                goto_definition(&snapshot, f.file_id, off, enc)
            })
            .unwrap_or_default();
        ok_outcome(req_id, Json::Array(locs))
    }

    fn on_references(&self, req_id: Json, params: Option<&Json>) -> HandleOutcome {
        let Some((uri, pos)) = extract_doc_position(params) else {
            return invalid_params(req_id, "missing textDocument.uri or position");
        };
        let include_decl = params
            .and_then(Json::as_object)
            .and_then(|p| p.get("context"))
            .and_then(Json::as_object)
            .and_then(|c| c.get("includeDeclaration"))
            .and_then(Json::as_bool)
            .unwrap_or(true);
        let Ok(path) = file_uri_to_path(&uri) else {
            return invalid_params(req_id, "invalid file URI");
        };
        let enc = self.workspace.position_encoding;
        let snapshot = self.workspace.analyze_snapshot(&path);
        let locs = snapshot
            .file_by_path(&crate::workspace::normalize_path(&path))
            .map(|f| {
                let off = lsp_position_to_offset(&f.text, pos, enc);
                find_references(&snapshot, f.file_id, off, include_decl, enc)
            })
            .unwrap_or_default();
        ok_outcome(req_id, Json::Array(locs))
    }

    fn on_completion(&self, req_id: Json, params: Option<&Json>) -> HandleOutcome {
        let Some((uri, pos)) = extract_doc_position(params) else {
            return invalid_params(req_id, "missing textDocument.uri or position");
        };
        let Ok(path) = file_uri_to_path(&uri) else {
            return invalid_params(req_id, "invalid file URI");
        };
        let enc = self.workspace.position_encoding;
        let snapshot = self.workspace.analyze_snapshot(&path);
        let res = snapshot
            .file_by_path(&crate::workspace::normalize_path(&path))
            .map(|f| {
                let off = lsp_position_to_offset(&f.text, pos, enc);
                completion(&snapshot, f.file_id, off)
            })
            .unwrap_or_else(|| {
                Json::object([
                    ("isIncomplete", Json::bool(false)),
                    ("items", Json::Array(vec![])),
                ])
            });
        ok_outcome(req_id, res)
    }

    fn on_signature_help(&self, req_id: Json, params: Option<&Json>) -> HandleOutcome {
        let Some((uri, pos)) = extract_doc_position(params) else {
            return invalid_params(req_id, "missing textDocument.uri or position");
        };
        let Ok(path) = file_uri_to_path(&uri) else {
            return invalid_params(req_id, "invalid file URI");
        };
        let enc = self.workspace.position_encoding;
        let snapshot = self.workspace.analyze_snapshot(&path);
        let res = snapshot
            .file_by_path(&crate::workspace::normalize_path(&path))
            .and_then(|f| {
                let off = lsp_position_to_offset(&f.text, pos, enc);
                signature_help(&snapshot, f.file_id, off)
            })
            .unwrap_or(Json::Null);
        ok_outcome(req_id, res)
    }

    fn on_document_highlight(&self, req_id: Json, params: Option<&Json>) -> HandleOutcome {
        let Some((uri, pos)) = extract_doc_position(params) else {
            return invalid_params(req_id, "missing textDocument.uri or position");
        };
        let Ok(path) = file_uri_to_path(&uri) else {
            return invalid_params(req_id, "invalid file URI");
        };
        let enc = self.workspace.position_encoding;
        let snapshot = self.workspace.analyze_snapshot(&path);
        let res = snapshot
            .file_by_path(&crate::workspace::normalize_path(&path))
            .map(|f| {
                let off = lsp_position_to_offset(&f.text, pos, enc);
                document_highlight(&snapshot, f.file_id, off, enc)
            })
            .unwrap_or_default();
        ok_outcome(req_id, Json::Array(res))
    }

    fn on_code_action(&self, req_id: Json, params: Option<&Json>) -> HandleOutcome {
        let Some(p) = params.and_then(Json::as_object) else {
            return invalid_params(req_id, "missing params");
        };
        let Some(uri) = p
            .get("textDocument")
            .and_then(Json::as_object)
            .and_then(|td| td.get("uri"))
            .and_then(Json::as_str)
        else {
            return invalid_params(req_id, "missing textDocument.uri");
        };
        let Some(range) = p.get("range").and_then(parse_lsp_range) else {
            return invalid_params(req_id, "missing range");
        };
        let Ok(path) = file_uri_to_path(uri) else {
            return invalid_params(req_id, "invalid file URI");
        };
        let enc = self.workspace.position_encoding;
        let snapshot = self.workspace.analyze_snapshot(&path);
        let mut actions = snapshot
            .file_by_path(&crate::workspace::normalize_path(&path))
            .map(|f| code_actions(&snapshot, f.file_id, range, enc))
            .unwrap_or_default();
        if let Some(client_diags) = p
            .get("context")
            .and_then(Json::as_object)
            .and_then(|c| c.get("diagnostics"))
            .and_then(Json::as_array)
            && let Some(text) = self.workspace.text_for_path(&path)
        {
            let from_client =
                code_actions_from_lsp_diagnostics(&text, uri, client_diags, range, enc);
            for act in from_client {
                if !actions.contains(&act) {
                    actions.push(act);
                }
            }
        }
        ok_outcome(req_id, Json::Array(actions))
    }

    fn on_prepare_rename(&self, req_id: Json, params: Option<&Json>) -> HandleOutcome {
        let Some((uri, pos)) = extract_doc_position(params) else {
            return invalid_params(req_id, "missing textDocument.uri or position");
        };
        let Ok(path) = file_uri_to_path(&uri) else {
            return invalid_params(req_id, "invalid file URI");
        };
        let enc = self.workspace.position_encoding;
        let snapshot = self.workspace.analyze_snapshot(&path);
        let Some(f) = snapshot.file_by_path(&crate::workspace::normalize_path(&path)) else {
            return ok_outcome(req_id, Json::Null);
        };
        let off = lsp_position_to_offset(&f.text, pos, enc);
        match prepare_rename_at(&snapshot, &self.workspace, &path, off, enc) {
            RenameOutcome::Ok(val) => ok_outcome(req_id, val),
            RenameOutcome::Refused(msg) => error_response_outcome(req_id, ERR_INVALID_PARAMS, &msg),
            RenameOutcome::NotRenameable => ok_outcome(req_id, Json::Null),
        }
    }

    fn on_rename(&self, req_id: Json, params: Option<&Json>) -> HandleOutcome {
        let Some((uri, pos)) = extract_doc_position(params) else {
            return invalid_params(req_id, "missing textDocument.uri or position");
        };
        let Some(new_name) = params
            .and_then(Json::as_object)
            .and_then(|p| p.get("newName"))
            .and_then(Json::as_str)
        else {
            return invalid_params(req_id, "missing newName");
        };
        let Ok(path) = file_uri_to_path(&uri) else {
            return invalid_params(req_id, "invalid file URI");
        };
        let enc = self.workspace.position_encoding;
        let snapshot = self.workspace.analyze_snapshot(&path);
        let Some(f) = snapshot.file_by_path(&crate::workspace::normalize_path(&path)) else {
            return error_response_outcome(req_id, ERR_INVALID_PARAMS, "document not found");
        };
        let off = lsp_position_to_offset(&f.text, pos, enc);
        match rename_at(&snapshot, &self.workspace, &path, off, new_name, enc) {
            RenameOutcome::Ok(val) => ok_outcome(req_id, val),
            RenameOutcome::Refused(msg) => error_response_outcome(req_id, ERR_INVALID_PARAMS, &msg),
            RenameOutcome::NotRenameable => error_response_outcome(
                req_id,
                ERR_INVALID_PARAMS,
                "no renameable symbol at position",
            ),
        }
    }

    fn on_inlay_hint(&self, req_id: Json, params: Option<&Json>) -> HandleOutcome {
        let Some(p) = params.and_then(Json::as_object) else {
            return invalid_params(req_id, "missing params");
        };
        let Some(uri) = p
            .get("textDocument")
            .and_then(Json::as_object)
            .and_then(|td| td.get("uri"))
            .and_then(Json::as_str)
        else {
            return invalid_params(req_id, "missing textDocument.uri");
        };
        let Some(range) = p.get("range").and_then(parse_lsp_range) else {
            return invalid_params(req_id, "missing range");
        };
        let Ok(path) = file_uri_to_path(uri) else {
            return invalid_params(req_id, "invalid file URI");
        };
        let enc = self.workspace.position_encoding;
        let snapshot = self.workspace.analyze_snapshot(&path);
        let hints = snapshot
            .file_by_path(&crate::workspace::normalize_path(&path))
            .map(|f| inlay_hints(&snapshot, f.file_id, range, enc))
            .unwrap_or_default();
        ok_outcome(req_id, Json::Array(hints))
    }

    fn on_formatting(&self, req_id: Json, params: Option<&Json>) -> HandleOutcome {
        if !self.config.enable_formatting {
            return error_response_outcome(
                req_id,
                ERR_METHOD_NOT_FOUND,
                "textDocument/formatting is disabled (documentFormattingProvider: false)",
            );
        }
        let Some(uri) = extract_doc_uri(params) else {
            return invalid_params(req_id, "missing textDocument.uri");
        };
        let Ok(path) = file_uri_to_path(&uri) else {
            return invalid_params(req_id, "invalid file URI");
        };
        match format_region_edits(
            &self.workspace,
            &path,
            None,
            self.workspace.position_encoding,
        ) {
            Ok(edits) => ok_outcome(req_id, Json::Array(edits)),
            Err(msg) => error_response_outcome(req_id, ERR_INVALID_PARAMS, &msg),
        }
    }

    fn on_range_formatting(&self, req_id: Json, params: Option<&Json>) -> HandleOutcome {
        if !self.config.enable_formatting {
            return error_response_outcome(
                req_id,
                ERR_METHOD_NOT_FOUND,
                "textDocument/rangeFormatting is disabled (documentRangeFormattingProvider: false)",
            );
        }
        let Some(p) = params.and_then(Json::as_object) else {
            return invalid_params(req_id, "missing params");
        };
        let Some(uri) = p
            .get("textDocument")
            .and_then(Json::as_object)
            .and_then(|td| td.get("uri"))
            .and_then(Json::as_str)
        else {
            return invalid_params(req_id, "missing textDocument.uri");
        };
        let Some(range) = p.get("range").and_then(parse_lsp_range) else {
            return invalid_params(req_id, "missing range");
        };
        let Ok(path) = file_uri_to_path(uri) else {
            return invalid_params(req_id, "invalid file URI");
        };
        match format_region_edits(
            &self.workspace,
            &path,
            Some(range),
            self.workspace.position_encoding,
        ) {
            Ok(edits) => ok_outcome(req_id, Json::Array(edits)),
            Err(msg) => error_response_outcome(req_id, ERR_INVALID_PARAMS, &msg),
        }
    }
}

/// Drives an [`LspServer`] over arbitrary `BufRead`/`Write` streams (used by stdio CLI
/// and in-process headless protocol tests).
///
/// # Errors
/// Returns [`TransportError`] if stream I/O or framing fails fatally.
pub fn handle_stdio_streams<R: BufRead, W: Write>(
    server: &mut LspServer,
    reader: &mut R,
    writer: &mut W,
) -> Result<ServerExitCode, TransportError> {
    loop {
        let msg = match read_message(reader) {
            Ok(Some(m)) => m,
            Ok(None) => {
                // Client closed stdin without `exit`.
                return Ok(ServerExitCode::Abnormal);
            }
            Err(TransportError::InvalidJson(e)) => {
                let resp = error_response(Json::Null, ERR_PARSE_ERROR, &e);
                write_message(writer, &resp)?;
                continue;
            }
            Err(e) => return Err(e),
        };

        let outcome = server.handle_message(&msg);
        for notif in &outcome.notifications {
            write_message(writer, notif)?;
        }
        if let Some(resp) = &outcome.response {
            write_message(writer, resp)?;
        }
        if let Some(code) = outcome.exit_code {
            return Ok(code);
        }
    }
}

/// Runs `nexa lsp` over process `stdin`/`stdout` (logs strictly on `stderr`, zero TCP).
///
/// # Errors
/// Returns [`TransportError`] on fatal stdio framing/I/O error.
pub fn run_stdio_server(config: ServerConfig) -> Result<ServerExitCode, TransportError> {
    eprintln!(
        "nexa-lsp {} (LSP {} over stdio; no TCP listener; formatting: {})",
        env!("CARGO_PKG_VERSION"),
        LSP_PROTOCOL_VERSION,
        if config.enable_formatting {
            "trivia-preserving (enabled)"
        } else {
            "disabled (documentFormattingProvider: false)"
        }
    );
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut reader = BufReader::new(stdin.lock());
    let mut writer = BufWriter::new(stdout.lock());
    let mut server = LspServer::new(config);
    handle_stdio_streams(&mut server, &mut reader, &mut writer)
}

// ---------------------------------------------------------------------------
// JSON-RPC 2.0 helpers
// ---------------------------------------------------------------------------

fn ok_response(id: Json, result: Json) -> Json {
    Json::object([
        ("jsonrpc", Json::str("2.0")),
        ("id", id),
        ("result", result),
    ])
}

fn error_response(id: Json, code: i64, message: &str) -> Json {
    Json::object([
        ("jsonrpc", Json::str("2.0")),
        ("id", id),
        (
            "error",
            Json::object([("code", Json::int(code)), ("message", Json::str(message))]),
        ),
    ])
}

fn ok_outcome(id: Json, result: Json) -> HandleOutcome {
    HandleOutcome {
        response: Some(ok_response(id, result)),
        notifications: Vec::new(),
        exit_code: None,
    }
}

fn error_response_outcome(id: Json, code: i64, message: &str) -> HandleOutcome {
    HandleOutcome {
        response: Some(error_response(id, code, message)),
        notifications: Vec::new(),
        exit_code: None,
    }
}

fn invalid_params(id: Json, message: &str) -> HandleOutcome {
    error_response_outcome(id, ERR_INVALID_PARAMS, message)
}

fn extract_doc_uri(params: Option<&Json>) -> Option<String> {
    params?
        .as_object()?
        .get("textDocument")?
        .as_object()?
        .get("uri")?
        .as_str()
        .map(str::to_string)
}

fn extract_doc_position(params: Option<&Json>) -> Option<(String, crate::position::LspPosition)> {
    let p = params?.as_object()?;
    let uri = p
        .get("textDocument")?
        .as_object()?
        .get("uri")?
        .as_str()?
        .to_string();
    let pos = parse_lsp_position(p.get("position")?)?;
    Some((uri, pos))
}

/// Convenience helper to build a `file://` URI for a filesystem path.
#[must_use]
pub fn file_uri_for_path(path: &std::path::Path) -> String {
    path_to_file_uri(path)
}
