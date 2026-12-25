//! Nexa Agent API (`nexa-agent`, Phase 11 11B + 11D).
//!
//! Implements the JSON-RPC 2.0 over stdio server (`AGENT_API.md`), strict
//! RFC 8259 JSON framing, `nexa.agent.envelope/v1` and `nexa.agent.error/v1`
//! schemas, workspace path containment, secret redaction, deterministic
//! context-budget truncation, and ADR-0009 / ADR-0034 write-gated semantic
//! editing & atomic transaction operations (`edit/refactor`, `patch/preview`,
//! `patch/apply`, `patch/rollback`) without external crates.io dependencies.
//!
//! Compiler core crates (`nexa-parser`, `nexa-sema`, `nexa-hir`, ...) MUST NOT
//! depend on this crate (`ADR-0041`).

#![forbid(unsafe_code)]
#![warn(missing_debug_implementations)]

pub mod budget;
pub mod build_test_preview;
pub mod deps;
pub mod diagnostics;
pub mod error;
pub mod json;
pub mod protocol;
pub mod query;
pub mod security;
pub mod server;
pub mod workspace;
pub mod write_ops;

pub use budget::{Budget, DEFAULT_MAX_BYTES, HARD_MAX_BYTES, TruncationMeta};
pub use error::{AgentError, ERROR_SCHEMA_V1, ErrorCode};
pub use json::{Json, JsonError, MAX_JSON_DEPTH, MAX_REQUEST_LINE_BYTES};
pub use protocol::{
    CAPABILITIES_SCHEMA_V1, COMPILER_VERSION, DEFERRED_MUTATING_METHODS, ENVELOPE_SCHEMA_V1,
    IMPLEMENTED_METHODS_11B, IMPLEMENTED_METHODS_11D, JSONRPC_VERSION, OPEN_BOUNDARIES,
    PROTOCOL_VERSION, READ_ONLY_METHODS_11B, SUPPORTED_SCHEMA_MAJORS, SnapshotMeta,
    WRITE_METHODS_11D,
};
pub use security::{REDACTED_PLACEHOLDER, WorkspaceBoundary, is_secret_path, redact_secrets_text};
pub use server::{AgentServer, MethodOutput, ServerConfig};
pub use write_ops::{AGENT_PATCH_SCHEMA_V1, edit_error_to_agent_error};
