//! Honest Stage P1 build telemetry (`nexa.profile.build/v1`) and Linux `perf`
//! CPU profiler probe/wrapper (`LSP_DEBUGGER_PROFILER.md §5.1, §6.2`, `ADR-0045`).
//!
//! Honesty & reproducibility guarantees:
//! - Wall-clock build timings are explicitly labeled `host_specific_timing: true` and
//!   `excluded_from_reproducibility_and_cache_keys: true` (never fed into cache keys,
//!   determinism hashes, or emitted artifact metadata).
//! - `nexa profile cpu` probes Linux `perf` and `/proc/sys/kernel/perf_event_paranoid`
//!   FIRST and fails cleanly with `E0847` when unavailable or restricted — NEVER emits
//!   fabricated flamegraphs or mock samples.
//! - Deferred profilers (`heap`, `ui`) and simulated preview modes (`interpreted`,
//!   `mocked`, `static-analysis`) fail explicitly with `E0847` — NEVER claim timings.

use std::fmt::Write;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use nexa_codegen::linker::find_on_path;
use nexa_codegen::sha256;

use crate::codes;

/// Canonical schema identifier for build-phase timing reports.
pub const BUILD_PROFILE_SCHEMA_V1: &str = "nexa.profile.build/v1";
/// Canonical schema identifier for verified Linux `perf` CPU profile reports.
pub const CPU_PROFILE_SCHEMA_V1: &str = "nexa.profile.cpu/v1";

/// Per-phase wall-clock durations in milliseconds (host-specific, never cached).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BuildPhaseTimingsMs {
    /// Manifest discovery, graph resolution, and lockfile check.
    pub manifest_and_graph: f64,
    /// Unit loading, lexing, and parsing.
    pub lex_parse: f64,
    /// Semantic analysis (`nexa-sema`).
    pub sema: f64,
    /// HIR lowering and verification (`nexa-hir`).
    pub hir_and_verify: f64,
    /// MIR lowering, optimization, and verification (`nexa-mir`).
    pub mir_and_verify: f64,
    /// C11 emission (`nexa-codegen-c`).
    pub codegen_c: f64,
    /// Host C compiler and linker invocation (`cc`).
    pub cc_and_link: f64,
    /// Content-addressed cache lookup duration.
    pub cache_lookup: f64,
    /// Total wall-clock build duration across phases.
    pub total: f64,
}

impl BuildPhaseTimingsMs {
    /// Adds `other`'s phase durations into `self`.
    pub fn add_assign(&mut self, other: &Self) {
        self.manifest_and_graph += other.manifest_and_graph;
        self.lex_parse += other.lex_parse;
        self.sema += other.sema;
        self.hir_and_verify += other.hir_and_verify;
        self.mir_and_verify += other.mir_and_verify;
        self.codegen_c += other.codegen_c;
        self.cc_and_link += other.cc_and_link;
        self.cache_lookup += other.cache_lookup;
        self.total += other.total;
    }
}

/// Structured `nexa.profile.build/v1` report (`LSP_DEBUGGER_PROFILER.md §6.2`).
#[derive(Clone, Debug, PartialEq)]
pub struct BuildProfileReport {
    /// Always `"nexa.profile.build/v1"`.
    pub schema: String,
    /// Compiler crate version.
    pub compiler_version: String,
    /// Host OS (`std::env::consts::OS`).
    pub host_os: String,
    /// Host architecture (`std::env::consts::ARCH`).
    pub host_arch: String,
    /// Target triple built.
    pub target: String,
    /// Build profile (`"debug"` or `"release"`).
    pub profile: String,
    /// True iff the artifact was restored from CAS cache.
    pub cache_hit: bool,
    /// Per-phase wall-clock milliseconds (host-specific).
    pub phases_ms: BuildPhaseTimingsMs,
    /// Peak resident set size in bytes (from Linux `/proc/self/status` `VmHWM`, if readable).
    pub peak_rss_bytes: Option<u64>,
    /// Lowercase hex SHA-256 of the built artifact (prefixed `sha256:<hex>`), when produced.
    pub artifact_sha256: Option<String>,
    /// Deterministic SHA-256 digest of build inputs (`sha256:<hex>`).
    pub input_sha256: String,
}

impl BuildProfileReport {
    /// Serializes this report to deterministic pretty JSON (`nexa.profile.build/v1`).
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
        let _ = writeln!(
            out,
            "  \"host\": {{\"os\": \"{}\", \"arch\": \"{}\"}},",
            json_esc(&self.host_os),
            json_esc(&self.host_arch)
        );
        let _ = writeln!(out, "  \"target\": \"{}\",", json_esc(&self.target));
        let _ = writeln!(out, "  \"profile\": \"{}\",", json_esc(&self.profile));
        let _ = writeln!(out, "  \"cache_hit\": {},", self.cache_hit);
        out.push_str("  \"host_specific_timing\": true,\n");
        out.push_str("  \"excluded_from_reproducibility_and_cache_keys\": true,\n");
        out.push_str("  \"phases_ms\": {\n");
        let _ = writeln!(
            out,
            "    \"manifest_and_graph\": {:.3},",
            self.phases_ms.manifest_and_graph
        );
        let _ = writeln!(out, "    \"lex_parse\": {:.3},", self.phases_ms.lex_parse);
        let _ = writeln!(out, "    \"sema\": {:.3},", self.phases_ms.sema);
        let _ = writeln!(
            out,
            "    \"hir_and_verify\": {:.3},",
            self.phases_ms.hir_and_verify
        );
        let _ = writeln!(
            out,
            "    \"mir_and_verify\": {:.3},",
            self.phases_ms.mir_and_verify
        );
        let _ = writeln!(out, "    \"codegen_c\": {:.3},", self.phases_ms.codegen_c);
        let _ = writeln!(
            out,
            "    \"cc_and_link\": {:.3},",
            self.phases_ms.cc_and_link
        );
        let _ = writeln!(
            out,
            "    \"cache_lookup\": {:.3},",
            self.phases_ms.cache_lookup
        );
        let _ = writeln!(out, "    \"total\": {:.3}", self.phases_ms.total);
        out.push_str("  },\n");
        match self.peak_rss_bytes {
            Some(bytes) => {
                let _ = writeln!(out, "  \"peak_rss_bytes\": {bytes},");
            }
            None => {
                out.push_str("  \"peak_rss_bytes\": null,\n");
            }
        }
        match &self.artifact_sha256 {
            Some(d) => {
                let _ = writeln!(out, "  \"artifact_sha256\": \"{}\",", json_esc(d));
            }
            None => {
                out.push_str("  \"artifact_sha256\": null,\n");
            }
        }
        let _ = writeln!(
            out,
            "  \"input_sha256\": \"{}\"",
            json_esc(&self.input_sha256)
        );
        out.push_str("}\n");
        out
    }
}

/// Reads process peak RSS (`VmHWM`) in bytes from `/proc/self/status` (pure safe Rust).
#[must_use]
pub fn read_peak_rss_bytes() -> Option<u64> {
    let status = fs::read_to_string("/proc/self/status").ok()?;
    for line in status.lines() {
        if let Some(rest) = line.strip_prefix("VmHWM:") {
            let parts: Vec<&str> = rest.split_whitespace().collect();
            if let Some(num) = parts.first().and_then(|s| s.parse::<u64>().ok()) {
                let multiplier = match parts.get(1).copied() {
                    Some("kB") | Some("KB") => 1024,
                    Some("mB") | Some("MB") => 1024 * 1024,
                    _ => 1,
                };
                return Some(num.saturating_mul(multiplier));
            }
        }
    }
    None
}

/// Deterministic digest helper for build inputs (never includes wall-clock timings).
#[must_use]
pub fn hash_build_inputs(parts: &[&str]) -> String {
    let joined = parts.join("\0");
    format!("sha256:{}", sha256::hex(joined.as_bytes()))
}

/// Result of probing Linux `perf` and kernel `perf_event_paranoid` before CPU profiling.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PerfCapabilityProbe {
    /// Host OS (`std::env::consts::OS`).
    pub os: String,
    /// Host CPU architecture (`std::env::consts::ARCH`).
    pub arch: String,
    /// True iff running on Linux (`x86_64-unknown-linux-gnu`).
    pub is_linux: bool,
    /// Resolved `perf` binary path on `PATH`, if present.
    pub perf_binary: Option<PathBuf>,
    /// Output of `perf --version`, if `perf` was present and executable.
    pub perf_version: Option<String>,
    /// Value read from `/proc/sys/kernel/perf_event_paranoid`, if readable.
    pub perf_event_paranoid: Option<i64>,
    /// True iff `perf` is present AND a non-destructive kernel permission probe succeeded.
    pub probe_permitted: bool,
    /// Honest reason why native CPU profiling is unavailable (`None` iff permitted).
    pub unavailable_reason: Option<String>,
}

/// Probes Linux `perf` presence and kernel `perf_event_paranoid` permission non-destructively.
#[must_use]
pub fn probe_linux_perf() -> PerfCapabilityProbe {
    let os = std::env::consts::OS.to_string();
    let arch = std::env::consts::ARCH.to_string();
    let is_linux = os == "linux";

    let paranoid = fs::read_to_string("/proc/sys/kernel/perf_event_paranoid")
        .ok()
        .and_then(|s| s.trim().parse::<i64>().ok());

    if !is_linux {
        return PerfCapabilityProbe {
            os,
            arch,
            is_linux,
            perf_binary: None,
            perf_version: None,
            perf_event_paranoid: None,
            probe_permitted: false,
            unavailable_reason: Some(
                "native CPU profiling is only supported on Linux hosts (x86_64-unknown-linux-gnu)"
                    .to_string(),
            ),
        };
    }

    let Some(perf_bin) = find_on_path(Path::new("perf")) else {
        let paranoid_note = match paranoid {
            Some(p) => format!(" (kernel perf_event_paranoid={p})"),
            None => String::new(),
        };
        return PerfCapabilityProbe {
            os,
            arch,
            is_linux,
            perf_binary: None,
            perf_version: None,
            perf_event_paranoid: paranoid,
            probe_permitted: false,
            unavailable_reason: Some(format!("`perf` binary not found on PATH{paranoid_note}")),
        };
    };

    let version_out = Command::new(&perf_bin).arg("--version").output();
    let perf_version = match version_out {
        Ok(o) if o.status.success() => Some(String::from_utf8_lossy(&o.stdout).trim().to_string()),
        Ok(o) => {
            let stderr = String::from_utf8_lossy(&o.stderr).trim().to_string();
            return PerfCapabilityProbe {
                os,
                arch,
                is_linux,
                perf_binary: Some(perf_bin),
                perf_version: None,
                perf_event_paranoid: paranoid,
                probe_permitted: false,
                unavailable_reason: Some(format!("`perf --version` failed ({stderr})")),
            };
        }
        Err(e) => {
            return PerfCapabilityProbe {
                os,
                arch,
                is_linux,
                perf_binary: Some(perf_bin),
                perf_version: None,
                perf_event_paranoid: paranoid,
                probe_permitted: false,
                unavailable_reason: Some(format!("failed to execute `perf --version`: {e}")),
            };
        }
    };

    // Non-destructive permission probe: try recording `/bin/true` or `true` into a scratch file.
    let tmp_probe =
        std::env::temp_dir().join(format!("nexa_perf_probe_{}.data", std::process::id()));
    let probe_cmd = Command::new(&perf_bin)
        .args(["record", "-o"])
        .arg(&tmp_probe)
        .args(["--", "true"])
        .output();
    let _ = fs::remove_file(&tmp_probe);

    match probe_cmd {
        Ok(o) if o.status.success() => PerfCapabilityProbe {
            os,
            arch,
            is_linux,
            perf_binary: Some(perf_bin),
            perf_version,
            perf_event_paranoid: paranoid,
            probe_permitted: true,
            unavailable_reason: None,
        },
        Ok(o) => {
            let stderr = String::from_utf8_lossy(&o.stderr).trim().to_string();
            let paranoid_note = match paranoid {
                Some(p) => format!(", perf_event_paranoid={p}"),
                None => String::new(),
            };
            PerfCapabilityProbe {
                os,
                arch,
                is_linux,
                perf_binary: Some(perf_bin),
                perf_version,
                perf_event_paranoid: paranoid,
                probe_permitted: false,
                unavailable_reason: Some(format!(
                    "`perf record` blocked by kernel permissions or restricted container{paranoid_note}: {stderr}"
                )),
            }
        }
        Err(e) => PerfCapabilityProbe {
            os,
            arch,
            is_linux,
            perf_binary: Some(perf_bin),
            perf_version,
            perf_event_paranoid: paranoid,
            probe_permitted: false,
            unavailable_reason: Some(format!("failed to run `perf record` probe: {e}")),
        },
    }
}

/// Verified Linux `perf` CPU profiling report (`nexa.profile.cpu/v1`).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CpuProfileReport {
    /// Always `"nexa.profile.cpu/v1"`.
    pub schema: String,
    /// Compiler crate version.
    pub compiler_version: String,
    /// Host CPU model string from `/proc/cpuinfo` (if readable).
    pub host_cpu_model: Option<String>,
    /// Kernel release string from `/proc/sys/kernel/osrelease` (if readable).
    pub kernel_version: Option<String>,
    /// Target binary or command line.
    pub command: Vec<String>,
    /// Binary SHA-256 hex digest (when first argument resolves to a readable file).
    pub binary_sha256: Option<String>,
    /// `perf --version` string.
    pub perf_version: String,
    /// Kernel `perf_event_paranoid` value, if readable.
    pub perf_event_paranoid: Option<i64>,
    /// Raw `perf report --stdio` text (never fabricated).
    pub raw_report: String,
    /// Symbol fidelity note (warning about `-O2` / `--strip`).
    pub symbol_fidelity_note: String,
}

impl CpuProfileReport {
    /// Serializes this verified profile to JSON (`nexa.profile.cpu/v1`).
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
        let _ = writeln!(
            out,
            "  \"host_cpu_model\": {},",
            opt_json_str(self.host_cpu_model.as_deref())
        );
        let _ = writeln!(
            out,
            "  \"kernel_version\": {},",
            opt_json_str(self.kernel_version.as_deref())
        );
        out.push_str("  \"command\": [");
        for (i, arg) in self.command.iter().enumerate() {
            if i > 0 {
                out.push_str(", ");
            }
            let _ = write!(out, "\"{}\"", json_esc(arg));
        }
        out.push_str("],\n");
        let _ = writeln!(
            out,
            "  \"binary_sha256\": {},",
            opt_json_str(self.binary_sha256.as_deref())
        );
        let _ = writeln!(
            out,
            "  \"perf_version\": \"{}\",",
            json_esc(&self.perf_version)
        );
        match self.perf_event_paranoid {
            Some(p) => {
                let _ = writeln!(out, "  \"perf_event_paranoid\": {p},");
            }
            None => out.push_str("  \"perf_event_paranoid\": null,\n"),
        }
        let _ = writeln!(
            out,
            "  \"symbol_fidelity_note\": \"{}\",",
            json_esc(&self.symbol_fidelity_note)
        );
        let _ = writeln!(out, "  \"raw_report\": \"{}\"", json_esc(&self.raw_report));
        out.push_str("}\n");
        out
    }
}

/// Honest outcome of `nexa profile cpu [--out <file>] -- <cmd>...`.
#[derive(Clone, Debug, PartialEq)]
pub enum CpuProfileOutcome {
    /// Verified Linux `perf` run completed.
    Available(CpuProfileReport),
    /// `perf` is missing, non-Linux, or blocked by `perf_event_paranoid` / container permissions (`E0847`).
    Unavailable {
        /// Always `codes::E0847` (`"E0847"`).
        code: &'static str,
        /// Honest diagnostic message.
        message: String,
        /// Full capability probe details.
        probe: PerfCapabilityProbe,
    },
    /// Target command or `perf report` failed after profiling started.
    ExecutionFailed {
        /// Diagnostic code (`E0847`).
        code: &'static str,
        /// Error message.
        message: String,
        /// Optional exit code.
        exit_code: Option<i32>,
    },
}

/// Probes Linux `perf` + `perf_event_paranoid` first and runs `perf record -g` + `perf report --stdio`.
///
/// When `perf` is absent or blocked by kernel permissions, returns [`CpuProfileOutcome::Unavailable`]
/// carrying `E0847` without writing any fabricated output file.
#[must_use]
pub fn run_cpu_profile(cmd: &[String], _out_path: Option<&Path>) -> CpuProfileOutcome {
    let probe = probe_linux_perf();
    if !probe.probe_permitted {
        let detail = probe
            .unavailable_reason
            .clone()
            .unwrap_or_else(|| "perf not found or restricted by perf_event_paranoid".to_string());
        return CpuProfileOutcome::Unavailable {
            code: codes::E0847,
            message: format!(
                "native CPU profiling unavailable — perf not found or restricted by perf_event_paranoid ({detail})"
            ),
            probe,
        };
    }

    let Some(perf_bin) = probe.perf_binary.as_ref() else {
        return CpuProfileOutcome::Unavailable {
            code: codes::E0847,
            message: "native CPU profiling unavailable — `perf` binary disappeared".to_string(),
            probe,
        };
    };

    if cmd.is_empty() {
        return CpuProfileOutcome::ExecutionFailed {
            code: codes::E0847,
            message: "missing target command after `--` for `nexa profile cpu`".to_string(),
            exit_code: None,
        };
    }

    let data_path = std::env::temp_dir().join(format!(
        "nexa_perf_record_{}_{}.data",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos())
    ));

    let mut record = Command::new(perf_bin);
    record
        .args(["record", "-g", "-o"])
        .arg(&data_path)
        .arg("--");
    record.arg(&cmd[0]);
    record.args(&cmd[1..]);

    let rec_out = match record.output() {
        Ok(o) => o,
        Err(e) => {
            return CpuProfileOutcome::ExecutionFailed {
                code: codes::E0847,
                message: format!("failed to execute `perf record`: {e}"),
                exit_code: None,
            };
        }
    };
    if !rec_out.status.success() {
        let _ = fs::remove_file(&data_path);
        let stderr = String::from_utf8_lossy(&rec_out.stderr).trim().to_string();
        return CpuProfileOutcome::ExecutionFailed {
            code: codes::E0847,
            message: format!("`perf record` failed: {stderr}"),
            exit_code: rec_out.status.code(),
        };
    }

    let rep_out = Command::new(perf_bin)
        .args(["report", "--stdio", "-i"])
        .arg(&data_path)
        .output();
    let _ = fs::remove_file(&data_path);

    let raw_report = match rep_out {
        Ok(o) if o.status.success() => String::from_utf8_lossy(&o.stdout).to_string(),
        Ok(o) => {
            let stderr = String::from_utf8_lossy(&o.stderr).trim().to_string();
            return CpuProfileOutcome::ExecutionFailed {
                code: codes::E0847,
                message: format!("`perf report --stdio` failed: {stderr}"),
                exit_code: o.status.code(),
            };
        }
        Err(e) => {
            return CpuProfileOutcome::ExecutionFailed {
                code: codes::E0847,
                message: format!("failed to execute `perf report`: {e}"),
                exit_code: None,
            };
        }
    };

    let binary_sha256 = resolve_binary_sha256(&cmd[0]);
    let host_cpu_model = read_cpu_model();
    let kernel_version = fs::read_to_string("/proc/sys/kernel/osrelease")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    CpuProfileOutcome::Available(CpuProfileReport {
        schema: CPU_PROFILE_SCHEMA_V1.to_string(),
        compiler_version: env!("CARGO_PKG_VERSION").to_string(),
        host_cpu_model,
        kernel_version,
        command: cmd.to_vec(),
        binary_sha256,
        perf_version: probe.perf_version.unwrap_or_else(|| "unknown".to_string()),
        perf_event_paranoid: probe.perf_event_paranoid,
        raw_report,
        symbol_fidelity_note:
            "Native C11 perf sampling reflects host debug symbols (-g); --release (-O2) or --strip reduces symbol fidelity."
                .to_string(),
    })
}

fn resolve_binary_sha256(arg0: &str) -> Option<String> {
    let p = Path::new(arg0);
    let resolved = if p.is_file() {
        Some(p.to_path_buf())
    } else {
        find_on_path(p)
    };
    let path = resolved?;
    let bytes = fs::read(path).ok()?;
    Some(format!("sha256:{}", sha256::hex(&bytes)))
}

fn read_cpu_model() -> Option<String> {
    let text = fs::read_to_string("/proc/cpuinfo").ok()?;
    for line in text.lines() {
        if let Some((k, v)) = line.split_once(':') {
            let key = k.trim();
            if key == "model name" || key == "Hardware" {
                return Some(v.trim().to_string());
            }
        }
    }
    None
}

fn opt_json_str(s: Option<&str>) -> String {
    match s {
        Some(v) => format!("\"{}\"", json_esc(v)),
        None => "null".to_string(),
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

    #[test]
    fn build_profile_json_marks_host_specific_and_excluded_from_cache() {
        let report = BuildProfileReport {
            schema: BUILD_PROFILE_SCHEMA_V1.to_string(),
            compiler_version: env!("CARGO_PKG_VERSION").to_string(),
            host_os: "linux".to_string(),
            host_arch: "x86_64".to_string(),
            target: "x86_64-unknown-linux-gnu".to_string(),
            profile: "debug".to_string(),
            cache_hit: false,
            phases_ms: BuildPhaseTimingsMs {
                lex_parse: 1.25,
                sema: 2.5,
                hir_and_verify: 0.75,
                mir_and_verify: 1.0,
                codegen_c: 0.5,
                cc_and_link: 45.125,
                total: 52.25,
                ..BuildPhaseTimingsMs::default()
            },
            peak_rss_bytes: read_peak_rss_bytes(),
            artifact_sha256: Some("sha256:0123456789abcdef".to_string()),
            input_sha256: hash_build_inputs(&["a", "b"]),
        };
        let json = report.to_json();
        assert!(json.contains("\"schema\": \"nexa.profile.build/v1\""));
        assert!(json.contains("\"host_specific_timing\": true"));
        assert!(json.contains("\"excluded_from_reproducibility_and_cache_keys\": true"));
        assert!(json.contains("\"cc_and_link\": 45.125"));
        assert!(report.input_sha256.starts_with("sha256:"));
    }

    #[test]
    fn perf_probe_and_cpu_profile_are_honest_on_current_host() {
        let probe = probe_linux_perf();
        assert!(probe.is_linux);
        match run_cpu_profile(&["/bin/true".to_string()], None) {
            CpuProfileOutcome::Available(rep) => {
                assert_eq!(rep.schema, CPU_PROFILE_SCHEMA_V1);
                assert!(!rep.raw_report.is_empty());
                assert!(!rep.perf_version.is_empty());
            }
            CpuProfileOutcome::Unavailable {
                code,
                message,
                probe: p,
            } => {
                assert_eq!(code, crate::codes::E0847);
                assert!(message.contains("perf"));
                assert!(!p.probe_permitted);
                assert!(p.unavailable_reason.is_some());
            }
            CpuProfileOutcome::ExecutionFailed { code, message, .. } => {
                assert_eq!(code, crate::codes::E0847);
                assert!(!message.is_empty());
            }
        }
    }
}
