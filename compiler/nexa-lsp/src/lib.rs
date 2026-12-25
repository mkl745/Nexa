//! Nexa Language Server Protocol 3.17/3.18 implementation (`11F-lsp-dbg`, W7).
//!
//! Implements `docs/tooling/LSP_DEBUGGER_PROFILER.md §3` and `ADR-0045`:
//! - **Transport:** Strictly stdio (`Content-Length` framed JSON-RPC 2.0). Never binds TCP.
//! - **Stage L1 (read-only core):** lifecycle (`initialize`/`initialized`/`shutdown`/`exit`),
//!   document sync (`didOpen`/`didChange`/`didSave`/`didClose`), `publishDiagnostics`,
//!   `documentSymbol`, `workspace/symbol`, `hover`, `definition`, `references`.
//! - **Stage L2 (interactive & safety-gated):** `completion`, `signatureHelp`,
//!   `documentHighlight`, `codeAction` (T1 preferred, T2 review-required, NEVER T3),
//!   approval-gated `prepareRename`/`rename` (backed by `nexa-edit`, refusing `extern "C"`/
//!   NIDL/`#[repr(C)]` and ADR-0034 Core-fenced symbols), `inlayHint`, and trivia-preserving
//!   comment-conserving `formatting`/`rangeFormatting` (backed exclusively by
//!   `nexa-edit::format_affected_region`; can be disabled via `--no-formatting` or
//!   `initializationOptions.enableFormatting = false`, advertising `documentFormattingProvider: false`).
//! - **Honesty:** Unsupported capabilities and DAP/debugger requests are explicitly advertised
//!   as `false` / `null` and rejected with JSON-RPC `-32601 MethodNotFound`.

#![forbid(unsafe_code)]
#![warn(missing_debug_implementations)]

pub mod features;
pub mod position;
pub mod server;
pub mod transport;
pub mod workspace;

pub use position::{LspPosition, LspRange, PositionEncoding, file_uri_to_path, path_to_file_uri};
pub use server::{
    LSP_PROTOCOL_VERSION, LSP_SERVER_NAME, LspServer, ServerConfig, ServerExitCode,
    file_uri_for_path, handle_stdio_streams, run_stdio_server,
};
pub use transport::{MAX_LSP_MESSAGE_BYTES, TransportError, read_message, write_message};
pub use workspace::{AnalysisSnapshot, ContentChange, Document, WorkspaceState};
