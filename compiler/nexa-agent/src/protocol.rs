//! JSON-RPC 2.0 protocol framing, `nexa.agent.envelope/v1` construction,
//! `accept_schema_major` negotiation, and `agent/capabilities`
//! (`AGENT_API.md` §2, §3, §4.1).

use std::collections::BTreeMap;

use crate::budget::{Budget, DEFAULT_MAX_BYTES, HARD_MAX_BYTES, TruncationMeta};
use crate::error::{AgentError, ErrorCode};
use crate::json::{Json, MAX_JSON_DEPTH, MAX_REQUEST_LINE_BYTES};

/// Compiler / workspace version embedded in every `nexa.agent.envelope/v1`.
pub const COMPILER_VERSION: &str = env!("CARGO_PKG_VERSION");

/// JSON-RPC protocol version string.
pub const JSONRPC_VERSION: &str = "2.0";

/// Canonical protocol version advertised by `agent/capabilities`.
pub const PROTOCOL_VERSION: &str = "2.0";

/// Envelope schema identifier (`AGENT_API.md` §3.1).
pub const ENVELOPE_SCHEMA_V1: &str = "nexa.agent.envelope/v1";

/// Capabilities payload schema identifier (`AGENT_API.md` §3.2).
pub const CAPABILITIES_SCHEMA_V1: &str = "nexa.agent.capabilities/v1";

/// All 17 read-only methods implemented in Phase 11B (sorted lexicographically).
pub const IMPLEMENTED_METHODS_11B: &[&str] = &[
    "agent/capabilities",
    "build/incremental",
    "compat/check",
    "deps/graph",
    "deps/slice",
    "diag/check",
    "diag/summary",
    "preview/request",
    "project/discover",
    "project/symbols",
    "source/range",
    "symbol/inspect",
    "symbol/summary",
    "symbols/api_view",
    "symbols/changed",
    "test/run",
    "type/inspect",
];

/// All 4 write-gated semantic editing & patch methods implemented in Phase 11D
/// (sorted lexicographically; require `--allow-writes` at session boundary).
pub const WRITE_METHODS_11D: &[&str] = &[
    "edit/refactor",
    "patch/apply",
    "patch/preview",
    "patch/rollback",
];

/// All 21 methods implemented across Phase 11B + Phase 11D (sorted lexicographically).
pub const IMPLEMENTED_METHODS_11D: &[&str] = &[
    "agent/capabilities",
    "build/incremental",
    "compat/check",
    "deps/graph",
    "deps/slice",
    "diag/check",
    "diag/summary",
    "edit/refactor",
    "patch/apply",
    "patch/preview",
    "patch/rollback",
    "preview/request",
    "project/discover",
    "project/symbols",
    "source/range",
    "symbol/inspect",
    "symbol/summary",
    "symbols/api_view",
    "symbols/changed",
    "test/run",
    "type/inspect",
];

/// The 7 Workstream 2 context-efficient operations exposed in Phase 11B
/// (`AGENT_API.md` §5.1, sorted lexicographically).
pub const CONTEXT_OPERATIONS_11B: &[&str] = &[
    "deps/slice",
    "diag/summary",
    "project/symbols?view=outline",
    "source/range",
    "symbol/summary",
    "symbols/api_view",
    "symbols/changed",
];

/// All versioned `nexa.agent.*/v1` and `nexa.semantic_edit.*/v1` schema
/// identifiers implemented across Phase 11B + Phase 11D (sorted lexicographically).
pub const AGENT_SCHEMAS_V1: &[&str] = &[
    "nexa.agent.api_signatures/v1",
    "nexa.agent.capabilities/v1",
    "nexa.agent.changed_symbols/v1",
    "nexa.agent.check_build/v1",
    "nexa.agent.compat/v1",
    "nexa.agent.dep_slice/v1",
    "nexa.agent.deps/v1",
    "nexa.agent.diagnostic_summary/v1",
    "nexa.agent.diagnostics/v1",
    "nexa.agent.envelope/v1",
    "nexa.agent.error/v1",
    "nexa.agent.outline/v1",
    "nexa.agent.patch/v1",
    "nexa.agent.preview/v1",
    "nexa.agent.project/v1",
    "nexa.agent.source_range/v1",
    "nexa.agent.symbol_inspect/v1",
    "nexa.agent.symbol_summary/v1",
    "nexa.agent.symbols/v1",
    "nexa.agent.test/v1",
    "nexa.agent.type_inspect/v1",
    "nexa.semantic_edit.op/v1",
    "nexa.semantic_edit.plan/v1",
    "nexa.semantic_edit.rollback/v1",
];

/// Stable `AGT_*` application error codes defined in `AGENT_API.md` §3.3 and
/// `ADR-0041`.
pub const ERROR_CODES_V1: &[&str] = &[
    "AGT_APPROVAL_REQUIRED",
    "AGT_BUILD_FAILED",
    "AGT_CORE_WRITE_GATED",
    "AGT_INVALID_JSON",
    "AGT_INVALID_PARAMS",
    "AGT_INVALID_REQUEST",
    "AGT_MESSAGE_TOO_LARGE",
    "AGT_PATH_ESCAPE",
    "AGT_PAYLOAD_TOO_LARGE",
    "AGT_PREIMAGE_MISMATCH",
    "AGT_SCHEMA_UNSUPPORTED",
    "AGT_SECRET_REDACTED",
    "AGT_SYMBOL_NOT_FOUND",
    "AGT_TIER3_BLOCKED",
    "AGT_UNSUPPORTED_CAPABILITY",
    "AGT_WRITES_DISABLED",
];

/// Mutating methods defined in the Phase 11 architecture that are deferred
/// beyond Phase 11B (`AGENT_API.md` §2.4, §3.2).
pub const DEFERRED_MUTATING_METHODS: &[&str] = &[
    "edit/refactor",
    "patch/apply",
    "patch/preview",
    "patch/rollback",
];

/// Read-only query methods whose write-free contract is enforced in Phase 11B.
pub const READ_ONLY_METHODS_11B: &[&str] = IMPLEMENTED_METHODS_11B;

/// Open architectural boundaries explicitly preserved and advertised by
/// `agent/capabilities` (`AGENT_API.md` §3.2, ADR-0031).
pub const OPEN_BOUNDARIES: &[&str] = &[
    "OQ-UI-22",
    "OQ-UI-23",
    "OQ-PRV-01",
    "OQ-PRV-02",
    "OQ-PRV-03",
    "OQ-PRV-04",
];

/// Open questions explicitly preserved (NOT resolved) in Phase 11D.
pub const OPEN_QUESTIONS: &[&str] = &[
    "OQ-AGT-01",
    "OQ-AGT-02",
    "OQ-AGT-03",
    "OQ-EDT-01",
    "OQ-EDT-02",
    "OQ-PRV-01",
    "OQ-PRV-02",
    "OQ-PRV-03",
    "OQ-PRV-04",
    "OQ-REC-01",
    "OQ-REC-02",
    "OQ-UI-22",
    "OQ-UI-23",
];

/// Supported schema major versions (`AGENT_API.md` §3.1).
pub const SUPPORTED_SCHEMA_MAJORS: &[u64] = &[1];

/// Session snapshot digests embedded in every `nexa.agent.envelope/v1`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SnapshotMeta {
    /// Deterministic `sha256:<hex>` digest of the current workspace inputs.
    pub workspace_digest: String,
    /// Deterministic `sha256:<hex>` digest of this specific query's inputs.
    pub input_fingerprint: String,
}

impl SnapshotMeta {
    /// Serializes the `snapshot` member of `nexa.agent.envelope/v1`.
    #[must_use]
    pub fn to_json(&self) -> Json {
        Json::object([
            (
                "input_fingerprint",
                Json::str(self.input_fingerprint.as_str()),
            ),
            (
                "workspace_digest",
                Json::str(self.workspace_digest.as_str()),
            ),
        ])
    }
}

/// Parsed JSON-RPC 2.0 incoming request.
#[derive(Clone, Debug, PartialEq)]
pub struct RpcRequest {
    /// Request identifier (`None` for JSON-RPC 2.0 notifications).
    pub id: Option<Json>,
    /// Method name.
    pub method: String,
    /// Method parameters object (empty map if omitted).
    pub params: BTreeMap<String, Json>,
    /// Caller budget options extracted from `params.budget` / `params.max_bytes` /
    /// `params.max_items`.
    pub budget: Budget,
}

/// Validated execution context for a single method call.
#[derive(Clone, Debug, PartialEq)]
pub struct CallContext {
    /// Effective response budget.
    pub budget: Budget,
}

/// Result of parsing one JSON-RPC 2.0 request line.
#[derive(Debug)]
pub enum ParsedLine {
    /// Valid request expecting a response (with explicit JSON-RPC `id`).
    Request(RpcRequest),
    /// Valid JSON-RPC 2.0 notification (no `id` member — no response emitted).
    Notification,
    /// Structured JSON-RPC parse/validation error; caller emits error with `id`.
    Error { id: Json, error: AgentError },
}

/// Parses and validates one NDJSON line according to RFC 8259 and JSON-RPC 2.0
/// (`AGENT_API.md` §2.1, §2.2, §3.3).
#[must_use]
pub fn parse_request_bytes(raw: &[u8]) -> ParsedLine {
    // Strip trailing CR/LF if caller passed raw line with terminator.
    let trimmed = trim_line_ending(raw);
    if trimmed.is_empty() {
        return ParsedLine::Notification;
    }
    if trimmed.len() > MAX_REQUEST_LINE_BYTES {
        return ParsedLine::Error {
            id: Json::Null,
            error: AgentError::payload_too_large(trimmed.len(), MAX_REQUEST_LINE_BYTES),
        };
    }
    let parsed = match Json::parse_bytes(trimmed) {
        Ok(v) => v,
        Err(err) => {
            let agent_err = match &err {
                crate::json::JsonError::Utf8Bom => AgentError::invalid_request(
                    "UTF-8 BOM is forbidden in Agent API JSON-RPC requests",
                )
                .with_details(Json::object([("reason", Json::str("utf8_bom"))])),
                crate::json::JsonError::InvalidUtf8 => {
                    AgentError::invalid_request("request bytes are not valid UTF-8")
                        .with_details(Json::object([("reason", Json::str("invalid_utf8"))]))
                }
                crate::json::JsonError::DuplicateKey(k) => {
                    AgentError::invalid_request(format!("duplicate JSON object key `{k}`"))
                        .with_details(Json::object([
                            ("reason", Json::str("duplicate_key")),
                            ("key", Json::str(k.as_str())),
                        ]))
                }
                crate::json::JsonError::DepthExceeded(max) => {
                    AgentError::invalid_request(format!("JSON nesting depth exceeds maximum {max}"))
                        .with_details(Json::object([
                            ("reason", Json::str("depth_exceeded")),
                            ("max_depth", Json::uint(*max as u64)),
                        ]))
                }
                crate::json::JsonError::EmptyInput => {
                    return ParsedLine::Notification;
                }
                other => AgentError::new(ErrorCode::ParseError, other.to_string()).with_details(
                    Json::object([
                        ("reason", Json::str("malformed_json")),
                        ("detail", Json::str(other.to_string())),
                    ]),
                ),
            };
            return ParsedLine::Error {
                id: Json::Null,
                error: agent_err,
            };
        }
    };

    let Some(obj) = parsed.as_object() else {
        return ParsedLine::Error {
            id: Json::Null,
            error: AgentError::invalid_request(
                "JSON-RPC 2.0 request must be a single JSON object (batch arrays are rejected)",
            ),
        };
    };

    // Validate `id` first if present (to echo back on method errors, or reject invalid id).
    let has_id = obj.contains_key("id");
    let id_val = match obj.get("id") {
        None => None,
        Some(id @ (Json::Null | Json::Str(_) | Json::Int(_) | Json::UInt(_))) => Some(id.clone()),
        Some(_) => {
            return ParsedLine::Error {
                id: Json::Null,
                error: AgentError::invalid_request(
                    "JSON-RPC 2.0 `id` must be a string, integer, or null",
                ),
            };
        }
    };

    // Validate `jsonrpc == "2.0"`.
    match obj.get("jsonrpc").and_then(Json::as_str) {
        Some("2.0") => {}
        _ => {
            if !has_id {
                return ParsedLine::Notification;
            }
            return ParsedLine::Error {
                id: id_val.unwrap_or(Json::Null),
                error: AgentError::invalid_request("JSON-RPC 2.0 `jsonrpc` must be exact \"2.0\""),
            };
        }
    }

    // Validate `method` is a non-empty string.
    let Some(method) = obj.get("method").and_then(Json::as_str) else {
        if !has_id {
            return ParsedLine::Notification;
        }
        return ParsedLine::Error {
            id: id_val.unwrap_or(Json::Null),
            error: AgentError::invalid_request("JSON-RPC 2.0 `method` must be a string"),
        };
    };
    if method.is_empty() {
        if !has_id {
            return ParsedLine::Notification;
        }
        return ParsedLine::Error {
            id: id_val.unwrap_or(Json::Null),
            error: AgentError::invalid_request("JSON-RPC 2.0 `method` must not be empty"),
        };
    }

    // Validate `params` if present: must be null or JSON object.
    let params = match obj.get("params") {
        None | Some(Json::Null) => BTreeMap::new(),
        Some(Json::Object(map)) => map.clone(),
        Some(_) => {
            if !has_id {
                return ParsedLine::Notification;
            }
            return ParsedLine::Error {
                id: id_val.unwrap_or(Json::Null),
                error: AgentError::invalid_params("`params` must be a JSON object when present"),
            };
        }
    };

    // Validate `accept_schema_major` if present (`AGENT_API.md` §3.1).
    if let Some(raw_accept) = params.get("accept_schema_major")
        && !accepts_schema_major_1(raw_accept)
    {
        if !has_id {
            return ParsedLine::Notification;
        }
        return ParsedLine::Error {
            id: id_val.unwrap_or(Json::Null),
            error: AgentError::schema_unsupported(raw_accept.clone(), SUPPORTED_SCHEMA_MAJORS),
        };
    }

    // Parse budget options (`max_bytes`, `max_items`, or nested `budget: {...}`).
    let budget = match parse_budget(&params) {
        Ok(b) => b,
        Err(err) => {
            if !has_id {
                return ParsedLine::Notification;
            }
            return ParsedLine::Error {
                id: id_val.unwrap_or(Json::Null),
                error: err,
            };
        }
    };

    if !has_id {
        return ParsedLine::Notification;
    }

    ParsedLine::Request(RpcRequest {
        id: id_val,
        method: method.to_string(),
        params,
        budget,
    })
}

fn trim_line_ending(mut bytes: &[u8]) -> &[u8] {
    if let Some(rest) = bytes.strip_suffix(b"\n") {
        bytes = rest;
    }
    if let Some(rest) = bytes.strip_suffix(b"\r") {
        bytes = rest;
    }
    bytes
}

/// Validates `accept_schema_major` (`1` or an integer array containing `1`).
/// Returns `false` (triggering `AGT_SCHEMA_UNSUPPORTED`) for unsupported major
/// versions like `2` or `[2]`. Also rejects non-integer types as invalid.
fn accepts_schema_major_1(raw: &Json) -> bool {
    match raw {
        Json::Int(1) | Json::UInt(1) => true,
        Json::Array(arr) if !arr.is_empty() => arr
            .iter()
            .any(|v| matches!(v, Json::Int(1) | Json::UInt(1))),
        _ => false,
    }
}

/// Extracts `Budget` from top-level `params` (`max_bytes`, `max_items`) or
/// nested `params.budget` (`{ max_bytes?, max_items? }`).
pub fn parse_budget(params: &BTreeMap<String, Json>) -> Result<Budget, AgentError> {
    let mut budget = Budget::default();
    let source = if let Some(b_obj) = params.get("budget") {
        if b_obj.is_null() {
            params
        } else if let Some(map) = b_obj.as_object() {
            map
        } else {
            return Err(AgentError::invalid_params(
                "`budget` must be a JSON object when present",
            ));
        }
    } else {
        params
    };

    if let Some(v) = source.get("max_bytes")
        && !v.is_null()
    {
        let n = v.as_u64().ok_or_else(|| {
            AgentError::invalid_params("`max_bytes` must be a non-negative integer")
        })?;
        let clamped = (n as usize).clamp(1, HARD_MAX_BYTES);
        budget.max_bytes = clamped;
    }
    if let Some(v) = source.get("max_items")
        && !v.is_null()
    {
        let n = v.as_u64().ok_or_else(|| {
            AgentError::invalid_params("`max_items` must be a non-negative integer")
        })?;
        budget.max_items = Some(n as usize);
    }
    Ok(budget)
}

/// Builds a canonical JSON-RPC 2.0 success response carrying
/// `nexa.agent.envelope/v1`.
#[must_use]
pub fn build_envelope_response(
    id: Json,
    payload_schema: &str,
    workspace_root: &str,
    snapshot: &SnapshotMeta,
    data: Json,
    truncation: Option<&TruncationMeta>,
) -> Json {
    let mut env_entries: Vec<(&str, Json)> = vec![
        ("compiler_version", Json::str(COMPILER_VERSION)),
        ("data", data),
        (
            "next_cursor",
            match truncation.and_then(|t| t.next_cursor.as_deref()) {
                Some(c) => Json::str(c),
                None => Json::Null,
            },
        ),
        ("schema", Json::str(payload_schema)),
        ("snapshot", snapshot.to_json()),
        (
            "truncated",
            Json::bool(truncation.is_some_and(|t| t.truncated)),
        ),
        ("workspace_root", Json::str(workspace_root)),
    ];
    if let Some(trunc) = truncation
        && trunc.truncated
    {
        if let Some(reason) = trunc.reason {
            env_entries.push(("truncation_reason", Json::str(reason)));
        }
        env_entries.push(("total_available", Json::uint(trunc.total_available as u64)));
        env_entries.push(("returned_count", Json::uint(trunc.returned_count as u64)));
        if let Some(hint) = &trunc.refinement_hint {
            env_entries.push(("refinement_hint", Json::str(hint.as_str())));
        }
    }

    let envelope = Json::object(env_entries);
    Json::object([
        ("id", id),
        ("jsonrpc", Json::str(JSONRPC_VERSION)),
        ("result", envelope),
    ])
}

/// Builds a canonical JSON-RPC 2.0 error response carrying `nexa.agent.error/v1`.
#[must_use]
pub fn build_error_response(id: Json, error: &AgentError) -> Json {
    Json::object([
        ("error", error.to_rpc_error()),
        ("id", id),
        ("jsonrpc", Json::str(JSONRPC_VERSION)),
    ])
}

/// Returns `true` if `method` is a known mutating operation.
#[must_use]
pub fn is_mutating_method(method: &str) -> bool {
    DEFERRED_MUTATING_METHODS.contains(&method)
        || method.starts_with("patch/")
        || method.starts_with("edit/")
}

/// Builds the `agent/capabilities` (`nexa.agent.capabilities/v1`) payload
/// (`AGENT_API.md` §3.2, §4.1).
///
/// - In default `read_only` mode (`allow_writes_requested == false`), `methods`
///   advertises the 17 read-only query methods (preserving 11B callers) while
///   also disclosing the 4 implemented write-gated methods in `write_methods`
///   and `implemented_methods_total: 21`, with `write_policy.writes_enabled: false`.
/// - In `write_enabled` mode (`allow_writes_requested == true`), `methods`
///   advertises all 21 implemented methods (including `edit/refactor`,
///   `patch/preview`, `patch/apply`, `patch/rollback`) with `session_mode: "write_enabled"`
///   and `write_policy.writes_enabled: true`.
#[must_use]
pub fn build_capabilities_payload(allow_writes_requested: bool, offline: bool) -> Json {
    let active_methods: &[&str] = if allow_writes_requested {
        IMPLEMENTED_METHODS_11D
    } else {
        READ_ONLY_METHODS_11B
    };
    let methods = Json::Array(active_methods.iter().map(|m| Json::str(*m)).collect());
    let write_methods = Json::Array(WRITE_METHODS_11D.iter().map(|m| Json::str(*m)).collect());
    let deferred = Json::Array(Vec::new());
    let transports = Json::Array(vec![Json::str("stdio-jsonrpc-2.0"), Json::str("stdio")]);
    let open_boundaries = Json::Array(OPEN_BOUNDARIES.iter().map(|b| Json::str(*b)).collect());
    let open_questions = Json::Array(OPEN_QUESTIONS.iter().map(|q| Json::str(*q)).collect());
    let context_ops = Json::Array(
        CONTEXT_OPERATIONS_11B
            .iter()
            .map(|op| Json::str(*op))
            .collect(),
    );
    let schemas = Json::Array(AGENT_SCHEMAS_V1.iter().map(|s| Json::str(*s)).collect());
    let error_codes = Json::Array(ERROR_CODES_V1.iter().map(|c| Json::str(*c)).collect());
    let write_policy = Json::object([
        ("adr0034_core_write_gate", Json::str("enforced")),
        ("allow_writes_requested", Json::bool(allow_writes_requested)),
        ("core_writes", Json::str("gated")),
        ("max_auto_tier", Json::str("T1")),
        ("t2_requires_explicit_approval", Json::bool(true)),
        ("t3_always_blocked", Json::bool(true)),
        ("tier3_semantic_edits", Json::str("blocked")),
        ("writes_enabled", Json::bool(allow_writes_requested)),
    ]);
    let limits = Json::object([
        ("default_max_bytes", Json::uint(DEFAULT_MAX_BYTES as u64)),
        ("hard_max_bytes", Json::uint(HARD_MAX_BYTES as u64)),
        ("max_items_default", Json::uint(200)),
        ("max_items_hard", Json::uint(1000)),
        ("max_json_depth", Json::uint(MAX_JSON_DEPTH as u64)),
        (
            "max_request_line_bytes",
            Json::uint(MAX_REQUEST_LINE_BYTES as u64),
        ),
    ]);

    Json::object([
        ("compiler_version", Json::str(COMPILER_VERSION)),
        ("context_operations", context_ops),
        ("deferred_methods", deferred),
        ("error_codes", error_codes),
        (
            "implemented_methods_total",
            Json::uint(IMPLEMENTED_METHODS_11D.len() as u64),
        ),
        ("limits", limits),
        ("methods", methods),
        ("offline", Json::bool(offline)),
        ("open_boundaries", open_boundaries),
        ("open_questions", open_questions),
        ("protocol_version", Json::str(PROTOCOL_VERSION)),
        ("schema", Json::str(CAPABILITIES_SCHEMA_V1)),
        ("schemas", schemas),
        (
            "session_mode",
            Json::str(if allow_writes_requested {
                "write_enabled"
            } else {
                "read_only"
            }),
        ),
        ("transports", transports),
        ("write_methods", write_methods),
        ("write_policy", write_policy),
    ])
}
