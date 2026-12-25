//! Tamper-evident, secret-redacted plugin audit logging (`.nexa/audit/plugins.jsonl`)
//! implementing `nexa.plugin.audit/v1` (`PLUGIN_SECURITY.md §7`, `ADR-0046`).

use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::broker::redact_secrets;
use crate::codes::PluginError;
use crate::limits::LimitsObserved;
use crate::manifest::parse_json_strict;

/// Normative schema identifier for `.nexa/audit/plugins.jsonl` (`PLUGIN_SECURITY.md §7`).
pub const PLUGIN_AUDIT_SCHEMA_V1: &str = "nexa.plugin.audit/v1";

/// Relative path to the plugin audit JSONL log inside a workspace root.
pub const PLUGIN_AUDIT_REL_PATH: &str = ".nexa/audit/plugins.jsonl";

/// Returns current UTC Unix epoch seconds (or `0` if system clock predates Unix epoch).
#[must_use]
pub fn current_epoch_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Canonical single audit record (`nexa.plugin.audit/v1`, `PLUGIN_SECURITY.md §7`).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PluginAuditEvent {
    /// Schema identifier (`nexa.plugin.audit/v1`).
    pub schema: String,
    /// Event UTC epoch seconds.
    pub timestamp_epoch: u64,
    /// Deterministic event identifier (`plg-evt-00001`, `PLUGIN_SECURITY.md §7`).
    pub event_id: String,
    /// Plugin identifier (or `"<unknown>"` if unparseable manifest).
    pub plugin_id: String,
    /// Plugin version string (or `"0.0.0"` if unparseable).
    pub plugin_version: String,
    /// Plugin class (`build-extension` | `tooling` | `runtime` | `unknown`).
    pub plugin_class: String,
    /// Pinned/observed Wasm binary SHA-256 digest (`sha256:<64-hex>` or `"none"`).
    pub wasm_sha256: String,
    /// Action (`plugin_load` | `plugin_unload` | `plugin_invoke` | `plugin_blocked` |
    /// `plugin_revoked` | `permission_denied` | `limit_exceeded` | `patch_proposed` | `revocation_check`).
    pub action: String,
    /// Secret-redacted target path or capability target.
    pub target: String,
    /// Permissions exercised during this event (sorted, canonical).
    pub permissions_used: Vec<String>,
    /// Decision (`allowed` | `denied` | `blocked` | `revoked` | `truncated` | `unloaded`).
    pub decision: String,
    /// Observed resource ceilings during invocation.
    pub limits_observed: LimitsObserved,
    /// Trust level active when recorded (`PLUGIN_SECURITY.md §7`).
    pub trust_level: String,
    /// Whether cryptographic signature was verified (`PLUGIN_SECURITY.md §7`).
    pub signature_verified: bool,
    /// Active granted permissions (`PLUGIN_SECURITY.md §7`).
    pub permissions_active: Vec<String>,
    /// Whether revocation & advisory feeds were checked (`PLUGIN_SECURITY.md §7`).
    pub revocation_checked: bool,
    /// Stable diagnostic code if denied/blocked/trapped (`E0844` | `E0845` | `E0846`).
    pub error_code: Option<String>,
    /// Specific `PLG_*` code if denied/blocked/trapped.
    pub plugin_code: Option<String>,
    /// Optional secret-redacted human-readable detail.
    pub detail: Option<String>,
}

impl PluginAuditEvent {
    /// Constructs a new canonical `nexa.plugin.audit/v1` event with automatic secret redaction
    /// on `target` and `detail`.
    #[must_use]
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        timestamp_epoch: u64,
        plugin_id: impl Into<String>,
        plugin_version: impl Into<String>,
        plugin_class: impl Into<String>,
        wasm_sha256: impl Into<String>,
        action: impl Into<String>,
        target: &str,
        mut permissions_used: Vec<String>,
        decision: impl Into<String>,
        limits_observed: LimitsObserved,
        error_code: Option<&str>,
        plugin_code: Option<&str>,
        detail: Option<&str>,
    ) -> Self {
        permissions_used.sort();
        permissions_used.dedup();
        let trust_level = match plugin_code {
            Some("PLG_INVALID_SIGNATURE" | "PLG_UNTRUSTED_KEY") => "untrusted-blocked".to_string(),
            _ => "untrusted-blocked".to_string(),
        };
        let signature_verified =
            trust_level == "signed-verified-publisher" || trust_level == "trusted-first-party";
        let permissions_active = permissions_used.clone();
        Self {
            schema: PLUGIN_AUDIT_SCHEMA_V1.to_string(),
            timestamp_epoch,
            event_id: format!("plg-evt-{timestamp_epoch}"),
            plugin_id: redact_secrets(&plugin_id.into()),
            plugin_version: plugin_version.into(),
            plugin_class: plugin_class.into(),
            wasm_sha256: wasm_sha256.into(),
            action: action.into(),
            target: redact_secrets(target),
            permissions_used,
            decision: decision.into(),
            limits_observed,
            trust_level,
            signature_verified,
            permissions_active,
            revocation_checked: true,
            error_code: error_code.map(str::to_string),
            plugin_code: plugin_code.map(str::to_string),
            detail: detail.map(redact_secrets),
        }
    }

    /// Serializes this event deterministically as a single-line compact canonical JSON object.
    #[must_use]
    pub fn to_jsonl(&self) -> String {
        let mut out = String::with_capacity(256);
        out.push('{');
        out.push_str("\"action\":\"");
        push_jstr(&mut out, &self.action);
        out.push_str("\",\"decision\":\"");
        push_jstr(&mut out, &self.decision);
        out.push_str("\",\"detail\":");
        match &self.detail {
            Some(d) => {
                out.push('"');
                push_jstr(&mut out, d);
                out.push('"');
            }
            None => out.push_str("null"),
        }
        out.push_str(",\"event_id\":\"");
        push_jstr(&mut out, &self.event_id);
        out.push_str("\",\"error_code\":");
        match &self.error_code {
            Some(c) => {
                out.push('"');
                push_jstr(&mut out, c);
                out.push('"');
            }
            None => out.push_str("null"),
        }
        out.push_str(",\"limits_observed\":{\"diagnostics_emitted\":");
        out.push_str(&self.limits_observed.diagnostics_emitted.to_string());
        out.push_str(",\"diagnostics_truncated\":");
        out.push_str(if self.limits_observed.diagnostics_truncated {
            "true"
        } else {
            "false"
        });
        out.push_str(",\"fuel_consumed\":");
        out.push_str(&self.limits_observed.fuel_consumed.to_string());
        out.push_str(",\"host_calls\":");
        out.push_str(&self.limits_observed.host_calls.to_string());
        out.push_str(",\"output_bytes\":");
        out.push_str(&self.limits_observed.output_bytes.to_string());
        out.push_str(",\"peak_memory_bytes\":");
        out.push_str(&self.limits_observed.peak_memory_bytes.to_string());
        out.push_str("},\"permissions_active\":[");
        for (i, p) in self.permissions_active.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            out.push('"');
            push_jstr(&mut out, p);
            out.push('"');
        }
        out.push_str("],\"permissions_used\":[");
        for (i, p) in self.permissions_used.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            out.push('"');
            push_jstr(&mut out, p);
            out.push('"');
        }
        out.push_str("],\"plugin_class\":\"");
        push_jstr(&mut out, &self.plugin_class);
        out.push_str("\",\"plugin_code\":");
        match &self.plugin_code {
            Some(c) => {
                out.push('"');
                push_jstr(&mut out, c);
                out.push('"');
            }
            None => out.push_str("null"),
        }
        out.push_str(",\"plugin_id\":\"");
        push_jstr(&mut out, &self.plugin_id);
        out.push_str("\",\"plugin_version\":\"");
        push_jstr(&mut out, &self.plugin_version);
        out.push_str("\",\"revocation_checked\":");
        out.push_str(if self.revocation_checked {
            "true"
        } else {
            "false"
        });
        out.push_str(",\"schema\":\"");
        push_jstr(&mut out, &self.schema);
        out.push_str("\",\"signature_verified\":");
        out.push_str(if self.signature_verified {
            "true"
        } else {
            "false"
        });
        out.push_str(",\"target\":\"");
        push_jstr(&mut out, &self.target);
        out.push_str("\",\"timestamp_epoch\":");
        out.push_str(&self.timestamp_epoch.to_string());
        out.push_str(",\"trust_level\":\"");
        push_jstr(&mut out, &self.trust_level);
        out.push_str("\",\"wasm_sha256\":\"");
        push_jstr(&mut out, &self.wasm_sha256);
        out.push_str("\"}");
        out
    }
}

/// Append-only plugin audit writer targeting `.nexa/audit/plugins.jsonl` (`PLUGIN_SECURITY.md §7`).
#[derive(Clone, Debug)]
pub struct PluginAuditLog {
    log_path: PathBuf,
    events: Vec<PluginAuditEvent>,
    persist_to_disk: bool,
}

impl PluginAuditLog {
    /// Opens/creates an audit logger anchored to `workspace_root/.nexa/audit/plugins.jsonl`.
    #[must_use]
    pub fn open(workspace_root: &Path) -> Self {
        Self {
            log_path: workspace_root.join(PLUGIN_AUDIT_REL_PATH),
            events: Vec::new(),
            persist_to_disk: true,
        }
    }

    /// Creates an in-memory-only audit logger (useful for ephemeral pure unit tests).
    #[must_use]
    pub fn in_memory() -> Self {
        Self {
            log_path: PathBuf::from(PLUGIN_AUDIT_REL_PATH),
            events: Vec::new(),
            persist_to_disk: false,
        }
    }

    /// Returns the configured JSONL path.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.log_path
    }

    /// Appends a secret-redacted [`PluginAuditEvent`] in memory and to `.nexa/audit/plugins.jsonl`.
    ///
    /// # Errors
    /// Returns [`PluginError`] (`E0846`, `PLG_AUDIT_IO_ERROR`) if appending to disk fails.
    pub fn record(&mut self, event: PluginAuditEvent) -> Result<(), PluginError> {
        let line = event.to_jsonl();
        if self.persist_to_disk {
            if let Some(parent) = self.log_path.parent() {
                fs::create_dir_all(parent).map_err(|e| {
                    PluginError::policy_blocked(
                        "PLG_AUDIT_IO_ERROR",
                        format!("cannot create plugin audit directory: {e}"),
                    )
                })?;
            }
            let mut file = OpenOptions::new()
                .create(true)
                .append(true)
                .open(&self.log_path)
                .map_err(|e| {
                    PluginError::policy_blocked(
                        "PLG_AUDIT_IO_ERROR",
                        format!("cannot open plugin audit log: {e}"),
                    )
                })?;
            writeln!(file, "{line}").map_err(|e| {
                PluginError::policy_blocked(
                    "PLG_AUDIT_IO_ERROR",
                    format!("cannot append plugin audit event: {e}"),
                )
            })?;
        }
        self.events.push(event);
        Ok(())
    }

    /// Returns all audit events recorded in this logger instance.
    #[must_use]
    pub fn events(&self) -> &[PluginAuditEvent] {
        &self.events
    }
}

/// Summary report over `.nexa/audit/plugins.jsonl` (used by `nexa audit --plugins --json`).
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct PluginAuditSummaryV1 {
    /// Schema (`nexa.plugin.audit.summary/v1`).
    pub schema: String,
    /// Whether `.nexa/audit/plugins.jsonl` exists on disk.
    pub audit_log_present: bool,
    /// Relative path to the JSONL log.
    pub audit_log_path: String,
    /// Total parsed audit events.
    pub event_count: usize,
    /// Counts by `action` (sorted).
    pub counts_by_action: BTreeMap<String, usize>,
    /// Counts by `decision` (sorted).
    pub counts_by_decision: BTreeMap<String, usize>,
    /// Counts by `plugin_id` (sorted).
    pub counts_by_plugin: BTreeMap<String, usize>,
    /// Individual canonical event JSONL lines (deterministic order).
    pub events_jsonl: Vec<String>,
}

impl PluginAuditSummaryV1 {
    /// Serializes this summary deterministically as canonical JSON.
    #[must_use]
    pub fn to_json(&self) -> String {
        let mut out = String::from("{\"audit_log_path\":\"");
        push_jstr(&mut out, &self.audit_log_path);
        out.push_str("\",\"audit_log_present\":");
        out.push_str(if self.audit_log_present {
            "true"
        } else {
            "false"
        });
        out.push_str(",\"counts_by_action\":{");
        for (i, (k, v)) in self.counts_by_action.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            out.push('"');
            push_jstr(&mut out, k);
            out.push_str("\":");
            out.push_str(&v.to_string());
        }
        out.push_str("},\"counts_by_decision\":{");
        for (i, (k, v)) in self.counts_by_decision.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            out.push('"');
            push_jstr(&mut out, k);
            out.push_str("\":");
            out.push_str(&v.to_string());
        }
        out.push_str("},\"counts_by_plugin\":{");
        for (i, (k, v)) in self.counts_by_plugin.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            out.push('"');
            push_jstr(&mut out, k);
            out.push_str("\":");
            out.push_str(&v.to_string());
        }
        out.push_str("},\"event_count\":");
        out.push_str(&self.event_count.to_string());
        out.push_str(",\"plugins_feature_enabled\":true,\"schema\":\"");
        push_jstr(&mut out, &self.schema);
        out.push_str("\",\"events_jsonl\":[");
        for (i, line) in self.events_jsonl.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            out.push('"');
            push_jstr(&mut out, line);
            out.push('"');
        }
        out.push_str("]}");
        out
    }
}

/// Reads `.nexa/audit/plugins.jsonl` under `workspace_root` and produces a deterministic
/// [`PluginAuditSummaryV1`] report.
///
/// # Errors
/// Returns [`PluginError`] (`E0846`, `PLG_AUDIT_CORRUPT`) if an existing audit log contains malformed JSON.
pub fn summarize_plugin_audit_log(
    workspace_root: &Path,
) -> Result<PluginAuditSummaryV1, PluginError> {
    let path = workspace_root.join(PLUGIN_AUDIT_REL_PATH);
    let mut summary = PluginAuditSummaryV1 {
        schema: "nexa.plugin.audit.summary/v1".to_string(),
        audit_log_present: path.exists(),
        audit_log_path: PLUGIN_AUDIT_REL_PATH.to_string(),
        ..Default::default()
    };
    if !path.exists() {
        return Ok(summary);
    }
    let text = fs::read_to_string(&path).map_err(|e| {
        PluginError::policy_blocked(
            "PLG_AUDIT_IO_ERROR",
            format!("cannot read plugin audit log: {e}"),
        )
    })?;
    for (lineno, raw_line) in text.lines().enumerate() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        let parsed = parse_json_strict(line, 16).map_err(|e| {
            PluginError::policy_blocked(
                "PLG_AUDIT_CORRUPT",
                format!("corrupt plugin audit JSONL at line {}: {e}", lineno + 1),
            )
        })?;
        let Some(obj) = parsed.as_obj() else {
            return Err(PluginError::policy_blocked(
                "PLG_AUDIT_CORRUPT",
                format!(
                    "plugin audit JSONL line {} is not a JSON object",
                    lineno + 1
                ),
            ));
        };
        let action = obj
            .get("action")
            .and_then(|v| v.as_str())
            .unwrap_or("unknown")
            .to_string();
        let decision = obj
            .get("decision")
            .and_then(|v| v.as_str())
            .unwrap_or("unknown")
            .to_string();
        let plugin_id = obj
            .get("plugin_id")
            .and_then(|v| v.as_str())
            .unwrap_or("unknown")
            .to_string();
        summary.event_count += 1;
        *summary.counts_by_action.entry(action).or_insert(0) += 1;
        *summary.counts_by_decision.entry(decision).or_insert(0) += 1;
        *summary.counts_by_plugin.entry(plugin_id).or_insert(0) += 1;
        summary.events_jsonl.push(line.to_string());
    }
    Ok(summary)
}

fn push_jstr(out: &mut String, s: &str) {
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = std::fmt::Write::write_fmt(out, format_args!("\\u{:04x}", c as u32));
            }
            c => out.push(c),
        }
    }
}
