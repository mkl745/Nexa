//! Nexa Read-Only Agent API (`nexa-agent`, Phase 11 11B).
//!
//! Implements the JSON-RPC 2.0 over stdio server (`AGENT_API.md`), strict
//! RFC 8259 JSON framing, `nexa.agent.envelope/v1` and `nexa.agent.error/v1`
//! schemas, workspace path containment, secret redaction, and deterministic
//! context-budget truncation without external crates.io dependencies.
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

pub use budget::{Budget, DEFAULT_MAX_BYTES, HARD_MAX_BYTES, TruncationMeta};
pub use error::{AgentError, ERROR_SCHEMA_V1, ErrorCode};
pub use json::{Json, JsonError, MAX_JSON_DEPTH, MAX_REQUEST_LINE_BYTES};
pub use protocol::{
    CAPABILITIES_SCHEMA_V1, COMPILER_VERSION, DEFERRED_MUTATING_METHODS, ENVELOPE_SCHEMA_V1,
    IMPLEMENTED_METHODS_11B, JSONRPC_VERSION, OPEN_BOUNDARIES, PROTOCOL_VERSION,
    READ_ONLY_METHODS_11B, SUPPORTED_SCHEMA_MAJORS, SnapshotMeta,
};
pub use security::{REDACTED_PLACEHOLDER, WorkspaceBoundary, is_secret_path, redact_secrets_text};
pub use server::{AgentServer, MethodOutput, ServerConfig};
