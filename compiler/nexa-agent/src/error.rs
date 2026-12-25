//! Structured Agent API errors (`nexa.agent.error/v1`) and JSON-RPC 2.0 error
//! codes (`AGENT_API.md` §3.3, `RECOVERY_ENGINE.md` §6.1).

use std::fmt;

use crate::json::Json;

/// Schema identifier for Agent API structured error payloads.
pub const ERROR_SCHEMA_V1: &str = "nexa.agent.error/v1";

/// Canonical Agent API error codes and their exact JSON-RPC numeric codes
/// (`AGENT_API.md` §3.3).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum ErrorCode {
    /// `-32600` Invalid JSON-RPC request structure.
    InvalidRequest,
    /// `-32700` Parse error (malformed JSON / framing error).
    ParseError,
    /// `-32601` Unknown JSON-RPC method.
    MethodNotFound,
    /// `-32602` Invalid method parameters.
    InvalidParams,
    /// `-32001` Request line exceeds 1 MiB limit.
    PayloadTooLarge,
    /// `-32002` Path escapes workspace root (traversal / absolute outside / symlink escape).
    PathEscape,
    /// `-32003` Mutating operation rejected because session is read-only.
    WritesDisabled,
    /// `-32004` Requested `accept_schema_major` is unsupported.
    SchemaUnsupported,
    /// `-32005` Requested symbol / qualified name / location not found.
    SymbolNotFound,
    /// `-32006` Mutating operation targets a gated frozen compiler-core invariant.
    CoreWriteGated,
    /// `-32007` Mutating operation requires explicit user/host approval.
    ApprovalRequired,
    /// `-32008` Tier-3 semantic edit is permanently blocked.
    Tier3Blocked,
    /// `-32009` Optimistic concurrency preimage digest mismatch.
    PreimageMismatch,
    /// `-32010` Request targeted a denylisted secret path (`.env`, `*.pem`, `*.key`, ...).
    SecretRedacted,
    /// `-32011` Capability is unsupported or deferred in this build.
    UnsupportedCapability,
    /// `-32012` Build/check/test execution failed.
    BuildFailed,
}

impl ErrorCode {
    /// Canonical `AGT_*` string code (`AGENT_API.md` §3.3).
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::InvalidRequest => "AGT_INVALID_REQUEST",
            Self::ParseError => "AGT_PARSE_ERROR",
            Self::MethodNotFound => "AGT_METHOD_NOT_FOUND",
            Self::InvalidParams => "AGT_INVALID_PARAMS",
            Self::PayloadTooLarge => "AGT_PAYLOAD_TOO_LARGE",
            Self::PathEscape => "AGT_PATH_ESCAPE",
            Self::WritesDisabled => "AGT_WRITES_DISABLED",
            Self::SchemaUnsupported => "AGT_SCHEMA_UNSUPPORTED",
            Self::SymbolNotFound => "AGT_SYMBOL_NOT_FOUND",
            Self::CoreWriteGated => "AGT_CORE_WRITE_GATED",
            Self::ApprovalRequired => "AGT_APPROVAL_REQUIRED",
            Self::Tier3Blocked => "AGT_TIER3_BLOCKED",
            Self::PreimageMismatch => "AGT_PREIMAGE_MISMATCH",
            Self::SecretRedacted => "AGT_SECRET_REDACTED",
            Self::UnsupportedCapability => "AGT_UNSUPPORTED_CAPABILITY",
            Self::BuildFailed => "AGT_BUILD_FAILED",
        }
    }

    /// JSON-RPC 2.0 numeric error code (`AGENT_API.md` §3.3).
    #[must_use]
    pub const fn rpc_code(self) -> i64 {
        match self {
            Self::ParseError => -32700,
            Self::InvalidRequest => -32600,
            Self::MethodNotFound => -32601,
            Self::InvalidParams => -32602,
            Self::PayloadTooLarge => -32001,
            Self::PathEscape => -32002,
            Self::WritesDisabled => -32003,
            Self::SchemaUnsupported => -32004,
            Self::SymbolNotFound => -32005,
            Self::CoreWriteGated => -32006,
            Self::ApprovalRequired => -32007,
            Self::Tier3Blocked => -32008,
            Self::PreimageMismatch => -32009,
            Self::SecretRedacted => -32010,
            Self::UnsupportedCapability => -32011,
            Self::BuildFailed => -32012,
        }
    }
}

/// Structured Agent API error carrying code, human-readable message, optional
/// structured details, and optional concrete refinement hint.
#[derive(Clone, Debug, PartialEq)]
pub struct AgentError {
    /// Canonical error code.
    pub code: ErrorCode,
    /// Non-secret human-readable error description.
    pub message: String,
    /// Optional structured JSON details (e.g. supported schema versions, path).
    pub details: Option<Json>,
    /// Optional concrete refinement hint for callers.
    pub refinement_hint: Option<String>,
}

impl AgentError {
    /// Creates a new structured Agent API error.
    #[must_use]
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            details: None,
            refinement_hint: None,
        }
    }

    /// Attaches optional structured details.
    #[must_use]
    pub fn with_details(mut self, details: Json) -> Self {
        self.details = Some(details);
        self
    }

    /// Attaches a concrete refinement hint.
    #[must_use]
    pub fn with_hint(mut self, hint: impl Into<String>) -> Self {
        self.refinement_hint = Some(hint.into());
        self
    }

    /// Shorthand constructors for common errors.
    #[must_use]
    pub fn invalid_request(msg: impl Into<String>) -> Self {
        Self::new(ErrorCode::InvalidRequest, msg)
    }

    /// Invalid method parameters (`-32602`).
    #[must_use]
    pub fn invalid_params(msg: impl Into<String>) -> Self {
        Self::new(ErrorCode::InvalidParams, msg)
    }

    /// Payload exceeds 1 MiB line cap (`-32001`).
    #[must_use]
    pub fn payload_too_large(actual_bytes: usize, max_bytes: usize) -> Self {
        Self::new(
            ErrorCode::PayloadTooLarge,
            format!("request line size {actual_bytes} bytes exceeds {max_bytes} byte limit"),
        )
        .with_details(Json::object([
            ("actual_bytes", Json::uint(actual_bytes as u64)),
            ("max_bytes", Json::uint(max_bytes as u64)),
        ]))
    }

    /// Workspace path escape (`-32002`).
    #[must_use]
    pub fn path_escape(msg: impl Into<String>) -> Self {
        Self::new(ErrorCode::PathEscape, msg)
    }

    /// Write operation rejected in read-only mode (`-32003`).
    #[must_use]
    pub fn writes_disabled(method: &str) -> Self {
        Self::new(
            ErrorCode::WritesDisabled,
            format!("method `{method}` is disabled in read-only session mode"),
        )
        .with_details(Json::object([
            ("method", Json::str(method)),
            ("session_mode", Json::str("read_only")),
        ]))
        .with_hint("restart with --allow-writes when write operations are enabled, or use read-only query methods")
    }

    /// Unsupported schema major version (`-32004`).
    #[must_use]
    pub fn schema_unsupported(requested: Json, supported_majors: &[u64]) -> Self {
        let supported = Json::Array(supported_majors.iter().map(|m| Json::uint(*m)).collect());
        Self::new(
            ErrorCode::SchemaUnsupported,
            "requested schema major version is not supported by this server",
        )
        .with_details(Json::object([
            ("requested", requested),
            ("supported_majors", supported),
        ]))
        .with_hint("pass accept_schema_major: 1 or omit accept_schema_major")
    }

    /// Symbol not found (`-32005`).
    #[must_use]
    pub fn symbol_not_found(msg: impl Into<String>) -> Self {
        Self::new(ErrorCode::SymbolNotFound, msg)
    }

    /// Secret path access denied (`-32010`).
    #[must_use]
    pub fn secret_redacted(rel_path: &str) -> Self {
        Self::new(
            ErrorCode::SecretRedacted,
            format!("access to secret-bearing path `{rel_path}` is denied"),
        )
        .with_details(Json::object([
            ("path", Json::str(rel_path)),
            ("redacted", Json::bool(true)),
        ]))
    }

    /// Unsupported or deferred capability (`-32011`).
    #[must_use]
    pub fn unsupported_capability(msg: impl Into<String>) -> Self {
        Self::new(ErrorCode::UnsupportedCapability, msg)
    }

    /// Build/check/test failure (`-32012`).
    #[must_use]
    pub fn build_failed(msg: impl Into<String>) -> Self {
        Self::new(ErrorCode::BuildFailed, msg)
    }

    /// Builds the JSON-RPC 2.0 `error` member object with `nexa.agent.error/v1`
    /// structured `data`.
    #[must_use]
    pub fn to_rpc_error(&self) -> Json {
        let mut data_entries: Vec<(&str, Json)> = vec![
            ("schema", Json::str(ERROR_SCHEMA_V1)),
            ("code", Json::str(self.code.as_str())),
        ];
        if let Some(details) = &self.details {
            data_entries.push(("details", details.clone()));
        }
        if let Some(hint) = &self.refinement_hint {
            data_entries.push(("refinement_hint", Json::str(hint.as_str())));
        }
        Json::object([
            ("code", Json::int(self.code.rpc_code())),
            ("message", Json::str(self.message.as_str())),
            ("data", Json::object(data_entries)),
        ])
    }
}

impl fmt::Display for AgentError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code.as_str(), self.message)
    }
}

impl std::error::Error for AgentError {}
