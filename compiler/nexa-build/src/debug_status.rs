//! Honest Stage D1 debugger status & optional host `gdb`/`lldb` discovery
//! (`LSP_DEBUGGER_PROFILER.md §4.1–§4.2`, `ADR-0045`).
//!
//! Never fabricates DAP support or Nexa variable/state inspection capabilities.

use std::fmt::Write;
use std::path::PathBuf;

use nexa_codegen::linker::find_on_path;

/// Canonical schema identifier for `nexa debug --status --json`.
pub const DEBUG_STATUS_SCHEMA_V1: &str = "nexa.debug.status/v1";

/// Result of probing one optional host C debugger binary (`gdb` / `lldb`) on `PATH`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HostDebuggerProbe {
    /// Binary name (`"gdb"` or `"lldb"`).
    pub name: String,
    /// Whether the binary was found on `PATH`.
    pub available: bool,
    /// Resolved path if present.
    pub path: Option<PathBuf>,
    /// Honest capability note (always stating host C-debugger only; no Nexa DAP).
    pub note: String,
}

/// Honest Stage D1 debugger capability report returned by `nexa debug --status [--json]`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DebugStatusReport {
    /// Always `"nexa.debug.status/v1"`.
    pub schema: String,
    /// Compiler crate version.
    pub compiler_version: String,
    /// Active native backend (`"c11"`).
    pub backend: String,
    /// Debug builds emit C11 `#line` directives (`--no-line-directives` disables).
    pub c11_line_directives: bool,
    /// Debug builds compile C11 with host `-g` (disabled in `--release` or `--strip`).
    pub host_debug_symbols: bool,
    /// Supported debug source/symbol map schema (`"nexa.debug.map/v1"`).
    pub debug_map_schema: String,
    /// Optional host debugger probes (`gdb`, `lldb`).
    pub host_debuggers: Vec<HostDebuggerProbe>,
    /// Native Nexa variable/scope/type pretty printing is NOT implemented (`false`).
    pub nexa_variable_inspection: bool,
    /// Nexa ownership-state inspection in a debugger is NOT implemented (`false`).
    pub ownership_state_inspection: bool,
    /// Async task stack decoding in a debugger is NOT implemented (`false`).
    pub async_task_stack_decoding: bool,
    /// Debug Adapter Protocol (DAP) server is NOT implemented in Phase 11 (`false`).
    pub dap_server: bool,
    /// Reactive UI state debugging over DAP is NOT implemented (`false`, `OQ-UI-22`, `OQ-PRV-02` OPEN).
    pub ui_state_debugger: bool,
    /// Explicit honesty limitations.
    pub limitations: Vec<String>,
}

/// Probes `PATH` for an optional host debugger binary (`gdb` / `lldb`) without executing it.
#[must_use]
pub fn probe_host_debugger(name: &str) -> HostDebuggerProbe {
    let found = find_on_path(std::path::Path::new(name));
    let available = found.is_some();
    let note = if let Some(p) = &found {
        format!(
            "found at {} — optional (host C-debugger only; Nexa DAP not implemented)",
            p.display()
        )
    } else {
        "not found on PATH — optional (host C-debugger only; Nexa DAP not implemented)".to_string()
    };
    HostDebuggerProbe {
        name: name.to_string(),
        available,
        path: found,
        note,
    }
}

impl DebugStatusReport {
    /// Probes the host environment and builds an honest Stage D1 capability report.
    #[must_use]
    pub fn probe_host() -> Self {
        Self {
            schema: DEBUG_STATUS_SCHEMA_V1.to_string(),
            compiler_version: env!("CARGO_PKG_VERSION").to_string(),
            backend: "c11".to_string(),
            c11_line_directives: true,
            host_debug_symbols: true,
            debug_map_schema: "nexa.debug.map/v1".to_string(),
            host_debuggers: vec![probe_host_debugger("gdb"), probe_host_debugger("lldb")],
            nexa_variable_inspection: false,
            ownership_state_inspection: false,
            async_task_stack_decoding: false,
            dap_server: false,
            ui_state_debugger: false,
            limitations: vec![
                "Nexa Stage D1 provides C11 #line directives, host -g symbols, and deterministic nexa.debug.map/v1 only.".to_string(),
                "Host gdb/lldb can display .nx line numbers during native execution, NOT native Nexa variable/scope/ownership inspection.".to_string(),
                "DAP server (Stage D2) is explicitly deferred beyond Phase 11 and not implemented.".to_string(),
                "Native UI state debugging over DAP is not implemented (OQ-UI-22 and OQ-PRV-02 remain OPEN).".to_string(),
            ],
        }
    }

    /// Serializes this report to canonical JSON (`nexa.debug.status/v1`).
    #[must_use]
    pub fn to_json(&self) -> String {
        let mut out = String::new();
        out.push_str("{\n");
        let _ = writeln!(out, "  \"schema\": \"{}\",", json_esc(&self.schema));
        let _ = writeln!(
            out,
            "  \"compiler_version\": \"{}\",",
            json_esc(&self.compiler_version)
        );
        let _ = writeln!(out, "  \"backend\": \"{}\",", json_esc(&self.backend));
        let _ = writeln!(
            out,
            "  \"c11_line_directives\": {},",
            self.c11_line_directives
        );
        let _ = writeln!(
            out,
            "  \"host_debug_symbols\": {},",
            self.host_debug_symbols
        );
        let _ = writeln!(
            out,
            "  \"debug_map_schema\": \"{}\",",
            json_esc(&self.debug_map_schema)
        );
        let _ = writeln!(
            out,
            "  \"nexa_variable_inspection\": {},",
            self.nexa_variable_inspection
        );
        let _ = writeln!(
            out,
            "  \"ownership_state_inspection\": {},",
            self.ownership_state_inspection
        );
        let _ = writeln!(
            out,
            "  \"async_task_stack_decoding\": {},",
            self.async_task_stack_decoding
        );
        let _ = writeln!(out, "  \"dap_server\": {},", self.dap_server);
        let _ = writeln!(out, "  \"ui_state_debugger\": {},", self.ui_state_debugger);
        if self.host_debuggers.is_empty() {
            out.push_str("  \"host_debuggers\": [],\n");
        } else {
            out.push_str("  \"host_debuggers\": [\n");
            for (i, dbg) in self.host_debuggers.iter().enumerate() {
                let path_json = match &dbg.path {
                    Some(p) => format!("\"{}\"", json_esc(&p.display().to_string())),
                    None => "null".to_string(),
                };
                let _ = write!(
                    out,
                    "    {{\"name\": \"{}\", \"available\": {}, \"path\": {}, \"note\": \"{}\"}}",
                    json_esc(&dbg.name),
                    dbg.available,
                    path_json,
                    json_esc(&dbg.note)
                );
                if i + 1 < self.host_debuggers.len() {
                    out.push(',');
                }
                out.push('\n');
            }
            out.push_str("  ],\n");
        }
        out.push_str("  \"limitations\": [\n");
        for (i, lim) in self.limitations.iter().enumerate() {
            let _ = write!(out, "    \"{}\"", json_esc(lim));
            if i + 1 < self.limitations.len() {
                out.push(',');
            }
            out.push('\n');
        }
        out.push_str("  ]\n");
        out.push_str("}\n");
        out
    }

    /// Renders a clear, honest human-readable status table.
    #[must_use]
    pub fn to_human_summary(&self) -> String {
        let mut out = String::new();
        let _ = writeln!(
            out,
            "Nexa Debugger Capability Status (Stage D1 — backend: {}, compiler {})",
            self.backend, self.compiler_version
        );
        let _ = writeln!(
            out,
            "  c11_line_directives:          {}",
            self.c11_line_directives
        );
        let _ = writeln!(
            out,
            "  host_debug_symbols:           {}",
            self.host_debug_symbols
        );
        let _ = writeln!(
            out,
            "  debug_map_schema:             {}",
            self.debug_map_schema
        );
        let _ = writeln!(
            out,
            "  nexa_variable_inspection:     {}",
            self.nexa_variable_inspection
        );
        let _ = writeln!(
            out,
            "  ownership_state_inspection:   {}",
            self.ownership_state_inspection
        );
        let _ = writeln!(
            out,
            "  async_task_stack_decoding:    {}",
            self.async_task_stack_decoding
        );
        let _ = writeln!(out, "  dap_server:                   {}", self.dap_server);
        let _ = writeln!(
            out,
            "  ui_state_debugger:            {}",
            self.ui_state_debugger
        );
        out.push_str("  host_debuggers (optional):\n");
        for dbg in &self.host_debuggers {
            let _ = writeln!(out, "    - {}: {}", dbg.name, dbg.note);
        }
        out.push_str("  limitations:\n");
        for lim in &self.limitations {
            let _ = writeln!(out, "    - {lim}");
        }
        out
    }
}

fn json_esc(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use nexa_codegen::TargetSpec;

    #[test]
    fn debug_status_reports_honest_d1_boundaries() {
        let report = DebugStatusReport::probe_host();
        assert_eq!(report.schema, DEBUG_STATUS_SCHEMA_V1);
        assert_eq!(report.backend, "c11");
        assert!(report.c11_line_directives);
        assert!(report.host_debug_symbols);
        assert_eq!(report.debug_map_schema, "nexa.debug.map/v1");
        assert!(!report.nexa_variable_inspection);
        assert!(!report.ownership_state_inspection);
        assert!(!report.async_task_stack_decoding);
        assert!(!report.dap_server);
        assert!(!report.ui_state_debugger);
        let names: Vec<&str> = report
            .host_debuggers
            .iter()
            .map(|d| d.name.as_str())
            .collect();
        assert_eq!(names, vec!["gdb", "lldb"]);
        let json = report.to_json();
        assert!(json.contains("\"schema\": \"nexa.debug.status/v1\""));
        assert!(json.contains("\"dap_server\": false"));
        assert!(json.contains("\"nexa_variable_inspection\": false"));
        assert!(json.contains("\"ownership_state_inspection\": false"));
        assert!(json.contains("\"ui_state_debugger\": false"));
        let human = report.to_human_summary();
        assert!(human.contains("dap_server:                   false"));
        assert!(human.contains("gdb"));
        assert!(human.contains("lldb"));
    }

    #[test]
    fn doctor_includes_optional_debugger_and_perf_without_failing_all_ok() {
        let report = crate::sdk::doctor(None, &TargetSpec::host());
        let dbg = report
            .checks
            .iter()
            .find(|c| c.name == "host debugger (gdb/lldb)");
        assert!(dbg.is_some());
        assert!(dbg.unwrap().ok);
        let perf = report
            .checks
            .iter()
            .find(|c| c.name == "host profiler (linux perf)");
        assert!(perf.is_some());
        assert!(perf.unwrap().ok);
        assert!(report.all_ok());
    }
}
