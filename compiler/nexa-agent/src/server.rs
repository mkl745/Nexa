//! Stateful read-only Agent API server over stdio NDJSON JSON-RPC 2.0
//! (`AGENT_API.md` §2.1, §2.3, §2.4).

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::io::{self, BufRead, Write};
use std::path::PathBuf;

use crate::budget::TruncationMeta;
use crate::error::AgentError;
use crate::json::{Json, MAX_REQUEST_LINE_BYTES};
use crate::protocol::{
    CAPABILITIES_SCHEMA_V1, ParsedLine, SnapshotMeta, build_capabilities_payload,
    build_envelope_response, build_error_response, is_mutating_method, parse_request_bytes,
};
use crate::security::WorkspaceBoundary;

/// Configuration for `nexa agent serve`.
#[derive(Clone, Debug)]
pub struct ServerConfig {
    /// Workspace root directory (canonicalized on startup).
    pub workspace_root: PathBuf,
    /// Whether `--allow-writes` is enabled (unlocks ADR-0009/ADR-0034-gated
    /// `edit/refactor`, `patch/preview`, `patch/apply`, `patch/rollback`, and
    /// `build/incremental(repair="syntax")`).
    pub allow_writes: bool,
    /// Whether `--offline` mode is active (defaults to `true`).
    pub offline: bool,
}

impl ServerConfig {
    /// Creates a default read-only offline configuration rooted at `workspace_root`.
    #[must_use]
    pub fn read_only(workspace_root: impl Into<PathBuf>) -> Self {
        Self {
            workspace_root: workspace_root.into(),
            allow_writes: false,
            offline: true,
        }
    }
}

/// Result returned by a method handler inside `AgentServer`.
#[derive(Clone, Debug)]
pub struct MethodOutput {
    /// Canonical response payload schema (`nexa.agent.<kind>/v1`).
    pub schema: &'static str,
    /// Response `data` JSON object.
    pub data: Json,
    /// Snapshot metadata for the envelope.
    pub snapshot: SnapshotMeta,
    /// Optional truncation/pagination metadata.
    pub truncation: Option<TruncationMeta>,
}

/// Read-only Agent API session server bound to one canonical workspace root.
#[derive(Debug)]
pub struct AgentServer {
    config: ServerConfig,
    boundary: WorkspaceBoundary,
    baseline_cache: RefCell<BTreeMap<String, crate::deps::CachedSnapshot>>,
}

impl AgentServer {
    /// Constructs a new `AgentServer`, canonicalizing and validating
    /// `config.workspace_root`.
    pub fn new(config: ServerConfig) -> Result<Self, AgentError> {
        let boundary = WorkspaceBoundary::new(&config.workspace_root)?;
        Ok(Self {
            config,
            boundary,
            baseline_cache: RefCell::new(BTreeMap::new()),
        })
    }

    /// Borrows the active server configuration.
    #[must_use]
    pub fn config(&self) -> &ServerConfig {
        &self.config
    }

    /// Borrows the canonical workspace boundary.
    #[must_use]
    pub fn boundary(&self) -> &WorkspaceBoundary {
        &self.boundary
    }

    /// Computes the deterministic snapshot metadata for lightweight calls such
    /// as `agent/capabilities`.
    #[must_use]
    pub fn current_snapshot(&self, extra_key: &str) -> SnapshotMeta {
        let ws_digest = crate::workspace::compute_lightweight_workspace_digest(&self.boundary);
        let fp = nexa_codegen::sha256::hex(format!("{ws_digest}:{extra_key}").as_bytes());
        SnapshotMeta {
            workspace_digest: format!("sha256:{ws_digest}"),
            input_fingerprint: format!("sha256:{fp}"),
        }
    }

    /// Processes a single raw NDJSON line (without trailing `\n`).
    ///
    /// Returns `Some(canonical_json_line)` for requests and framing errors, and
    /// `None` for blank lines or JSON-RPC 2.0 notifications.
    #[must_use]
    pub fn handle_line_bytes(&self, line: &[u8]) -> Option<String> {
        match parse_request_bytes(line) {
            ParsedLine::Notification => None,
            ParsedLine::Error { id, error } => {
                Some(build_error_response(id, &error).to_canonical_string())
            }
            ParsedLine::Request(req) => {
                let id = req.id.unwrap_or(Json::Null);
                let response = match self.dispatch_with_budget(&req.method, &req.params, req.budget)
                {
                    Ok(out) => build_envelope_response(
                        id,
                        out.schema,
                        ".",
                        &out.snapshot,
                        out.data,
                        out.truncation.as_ref(),
                    ),
                    Err(err) => build_error_response(id, &err),
                };
                Some(response.to_canonical_string())
            }
        }
    }

    /// Dispatches a validated method call to its read-only handler using params' budget.
    pub fn dispatch(
        &self,
        method: &str,
        params: &BTreeMap<String, Json>,
    ) -> Result<MethodOutput, AgentError> {
        let budget = crate::protocol::parse_budget(params)?;
        self.dispatch_with_budget(method, params, budget)
    }

    /// Dispatches a validated method call with an already-parsed budget.
    pub fn dispatch_with_budget(
        &self,
        method: &str,
        params: &BTreeMap<String, Json>,
        budget: crate::budget::Budget,
    ) -> Result<MethodOutput, AgentError> {
        // Enforce deterministic write-gate BEFORE anything else (`AGENT_API.md` §2.4).
        if is_mutating_method(method) && !self.config.allow_writes {
            return Err(AgentError::writes_disabled(method));
        }

        match method {
            "agent/capabilities" => {
                let data =
                    build_capabilities_payload(self.config.allow_writes, self.config.offline);
                let snapshot = self.current_snapshot("agent/capabilities");
                Ok(MethodOutput {
                    schema: CAPABILITIES_SCHEMA_V1,
                    data,
                    snapshot,
                    truncation: None,
                })
            }
            "edit/refactor" => {
                let out = crate::write_ops::handle_edit_refactor(&self.boundary, params, budget)?;
                Ok(out)
            }
            "patch/preview" => {
                let out = crate::write_ops::handle_patch_preview(&self.boundary, params, budget)?;
                Ok(out)
            }
            "patch/apply" => {
                let out = crate::write_ops::handle_patch_apply(&self.boundary, params, budget)?;
                self.record_current_snapshot_best_effort(params);
                Ok(out)
            }
            "patch/rollback" => {
                let out = crate::write_ops::handle_patch_rollback(&self.boundary, params, budget)?;
                self.record_current_snapshot_best_effort(params);
                Ok(out)
            }
            "project/discover" => {
                let out = crate::query::handle_project_discover(&self.boundary, params, budget)?;
                self.record_current_snapshot_best_effort(params);
                Ok(out)
            }
            "project/symbols" => {
                let out = crate::query::handle_project_symbols(&self.boundary, params, budget)?;
                self.record_current_snapshot_best_effort(params);
                Ok(out)
            }
            "symbol/summary" => crate::query::handle_symbol_summary(&self.boundary, params, budget),
            "symbol/inspect" => crate::query::handle_symbol_inspect(&self.boundary, params, budget),
            "symbols/api_view" => {
                crate::query::handle_symbols_api_view(&self.boundary, params, budget)
            }
            "type/inspect" => crate::query::handle_type_inspect(&self.boundary, params, budget),
            "source/range" => crate::query::handle_source_range(&self.boundary, params, budget),
            "deps/graph" => {
                let out = crate::deps::handle_deps_graph(&self.boundary, params, budget)?;
                self.record_current_snapshot_best_effort(params);
                Ok(out)
            }
            "deps/slice" => {
                let out = crate::deps::handle_deps_slice(&self.boundary, params, budget)?;
                self.record_current_snapshot_best_effort(params);
                Ok(out)
            }
            "symbols/changed" => {
                let mut cache = self.baseline_cache.borrow_mut();
                crate::deps::handle_symbols_changed(&self.boundary, params, budget, &mut cache)
            }
            "compat/check" => {
                let mut cache = self.baseline_cache.borrow_mut();
                crate::deps::handle_compat_check(&self.boundary, params, budget, &mut cache)
            }
            "diag/check" => {
                let out = crate::diagnostics::handle_diag_check(&self.boundary, params, budget)?;
                self.record_current_snapshot_best_effort(params);
                Ok(out)
            }
            "diag/summary" => {
                let out = crate::diagnostics::handle_diag_summary(&self.boundary, params, budget)?;
                self.record_current_snapshot_best_effort(params);
                Ok(out)
            }
            "build/incremental" => crate::build_test_preview::handle_build_incremental(
                &self.boundary,
                &self.config,
                params,
                budget,
            ),
            "test/run" => crate::build_test_preview::handle_test_run(
                &self.boundary,
                &self.config,
                params,
                budget,
            ),
            "preview/request" => {
                crate::build_test_preview::handle_preview_request(&self.boundary, params, budget)
            }
            _ => Err(AgentError::new(
                crate::error::ErrorCode::MethodNotFound,
                format!("method `{method}` is not supported by this Agent API server"),
            )
            .with_hint("call agent/capabilities to list supported methods")),
        }
    }

    fn record_current_snapshot_best_effort(&self, params: &BTreeMap<String, Json>) {
        let mut opts = crate::workspace::LoadOptions::standard();
        if let Some(Json::Str(p)) = params.get("path") {
            opts.path = Some(p.clone());
        }
        if let Some(Json::Str(t)) = params.get("target") {
            opts.target = Some(t.clone());
        }
        if let Some(Json::Array(arr)) = params.get("features") {
            opts.features = arr
                .iter()
                .filter_map(Json::as_str)
                .map(ToString::to_string)
                .collect();
        } else if let Some(Json::Str(f)) = params.get("features") {
            opts.features = vec![f.clone()];
        }
        if let Some(Json::Str(s)) = params.get("surface") {
            opts.surface = Some(s.clone());
        }
        if let Ok(overlay) =
            crate::workspace::parse_changed_files_param(&self.boundary, params.get("changed_files"))
        {
            opts.changed_files = overlay;
        }
        if let Ok(snap) = crate::workspace::load_workspace_snapshot(&self.boundary, &opts) {
            crate::deps::CachedSnapshot::insert_bounded(
                &mut self.baseline_cache.borrow_mut(),
                &snap,
            );
        }
    }

    /// Serves NDJSON JSON-RPC 2.0 requests over arbitrary reader/writer streams
    /// until EOF (`AGENT_API.md` §2.1).
    ///
    /// Never binds a TCP socket; enforces the `1 MiB` per-line cap without
    /// unbounded allocation; writes ONLY canonical JSON-RPC lines to `writer`.
    pub fn serve_streams<R: BufRead, W: Write>(
        &mut self,
        reader: &mut R,
        writer: &mut W,
    ) -> io::Result<()> {
        let mut buf = Vec::with_capacity(4096);
        loop {
            buf.clear();
            // Read bounded up to MAX_REQUEST_LINE_BYTES + 2 (room for \r\n).
            let mut overflowed = false;
            let mut total_raw_bytes = 0usize;
            let max_read = MAX_REQUEST_LINE_BYTES + 2;

            loop {
                let chunk = reader.fill_buf()?;
                if chunk.is_empty() {
                    break;
                }
                if let Some(nl_pos) = chunk.iter().position(|&b| b == b'\n') {
                    let take = nl_pos + 1;
                    let content_len = if nl_pos > 0 && chunk[nl_pos - 1] == b'\r' {
                        nl_pos - 1
                    } else {
                        nl_pos
                    };
                    total_raw_bytes = total_raw_bytes.saturating_add(content_len);
                    if !overflowed && total_raw_bytes <= MAX_REQUEST_LINE_BYTES {
                        buf.extend_from_slice(&chunk[..nl_pos]);
                    } else {
                        overflowed = true;
                    }
                    reader.consume(take);
                    break;
                } else {
                    total_raw_bytes = total_raw_bytes.saturating_add(chunk.len());
                    if !overflowed && buf.len() + chunk.len() <= max_read {
                        buf.extend_from_slice(chunk);
                    } else {
                        overflowed = true;
                    }
                    let n = chunk.len();
                    reader.consume(n);
                }
            }

            if buf.is_empty() && !overflowed {
                break;
            }

            let response_line = if overflowed {
                let err = AgentError::payload_too_large(total_raw_bytes, MAX_REQUEST_LINE_BYTES);
                Some(build_error_response(Json::Null, &err).to_canonical_string())
            } else {
                self.handle_line_bytes(&buf)
            };

            if let Some(line) = response_line {
                writer.write_all(line.as_bytes())?;
                writer.write_all(b"\n")?;
                writer.flush()?;
            }
        }
        Ok(())
    }
}
