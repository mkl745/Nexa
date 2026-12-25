//! Adapter version-range compatibility checks and Compatibility Registry v1
//! (`COMPATIBILITY_STRATEGY.md §5, §6.3, §6.5`).
//!
//! Pure-Rust, `#![forbid(unsafe_code)]`, zero external dependencies.
//! Enforces honesty invariants:
//! - `verified_compatible` is `true` ONLY when `verification == Verified` AND
//!   both `nexa_version` and `framework_version` constraints match.
//! - An `experimental` or `designed` adapter is NEVER reported as verified-compatible.
//! - Preserves `ADR-0007` C-ABI-first & sandboxed Wasm component rules.
//! - Emits `W0802` when near the upper bound of a declared compatibility range
//!   and `E0848` on range/protocol violations.

use std::fmt::Write as _;
use std::path::Path;

use crate::{Boundary, Manifest, Registry, Strategy, Verification};

/// Normative schema identifier for the machine-readable Compatibility Registry (`§5, §6.3`).
pub const COMPAT_REGISTRY_SCHEMA_V1: &str = "nexa.compat.registry/v1";
/// Normative schema identifier for `nexa adapter compat --json`.
pub const ADAPTER_COMPAT_SCHEMA_V1: &str = "nexa.adapter.compat/v1";

/// Warning: adapter near end of declared compatibility range (`COMPATIBILITY_STRATEGY.md §6.5`).
pub const W0802: &str = "W0802";
/// Error: compatibility / protocol / ADR-0007 boundary violation (`COMPATIBILITY_STRATEGY.md §6.5`).
pub const E0848: &str = "E0848";

/// Minimal pure-Rust SemVer (`MAJOR.MINOR.PATCH[-pre][+build]`) shared across adapter compat checks.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SemVer {
    /// Major version.
    pub major: u64,
    /// Minor version.
    pub minor: u64,
    /// Patch version.
    pub patch: u64,
    /// Optional prerelease identifier.
    pub pre: Option<String>,
}

impl Ord for SemVer {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        (self.major, self.minor, self.patch)
            .cmp(&(other.major, other.minor, other.patch))
            .then_with(|| match (&self.pre, &other.pre) {
                (None, None) => std::cmp::Ordering::Equal,
                (None, Some(_)) => std::cmp::Ordering::Greater,
                (Some(_), None) => std::cmp::Ordering::Less,
                (Some(a), Some(b)) => a.cmp(b),
            })
    }
}

impl PartialOrd for SemVer {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl std::fmt::Display for SemVer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)?;
        if let Some(p) = &self.pre {
            write!(f, "-{p}")?;
        }
        Ok(())
    }
}

impl SemVer {
    /// Parses `MAJOR[.MINOR[.PATCH]][-pre][+build]` (allowing 2-component `0.1` ranges to default patch=0).
    pub fn parse(raw: &str) -> Result<Self, String> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Err("empty version string".to_string());
        }
        let no_build = trimmed.split('+').next().unwrap_or(trimmed);
        let (core, pre) = match no_build.split_once('-') {
            Some((c, p)) if !p.is_empty() => (c, Some(p.to_string())),
            Some((_, _)) => return Err(format!("empty prerelease in `{raw}`")),
            None => (no_build, None),
        };
        let parts: Vec<&str> = core.split('.').collect();
        if parts.is_empty() || parts.len() > 3 {
            return Err(format!("invalid SemVer `{raw}`"));
        }
        let major = parts[0]
            .parse::<u64>()
            .map_err(|_| format!("invalid major version in `{raw}`"))?;
        let minor = if parts.len() >= 2 {
            parts[1]
                .parse::<u64>()
                .map_err(|_| format!("invalid minor version in `{raw}`"))?
        } else {
            0
        };
        let patch = if parts.len() >= 3 {
            parts[2]
                .parse::<u64>()
                .map_err(|_| format!("invalid patch version in `{raw}`"))?
        } else {
            0
        };
        Ok(Self {
            major,
            minor,
            patch,
            pre,
        })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum CmpOp {
    Ge,
    Gt,
    Le,
    Lt,
    Eq,
    Caret,
    Tilde,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct Comparator {
    op: CmpOp,
    version: SemVer,
    /// How many numeric components were written (`1`, `2`, or `3`, plus wildcard `*`).
    components: usize,
    wildcard: bool,
}

/// Parsed comma-separated SemVer comparator range (e.g. `>=0.1, <0.2`, `^1.2.0`, `~0.1.3`).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SemVerRange {
    raw: String,
    comparators: Vec<Comparator>,
}

impl SemVerRange {
    /// Parses a comma-separated comparator range.
    pub fn parse(raw: &str) -> Result<Self, String> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Err("empty version range".to_string());
        }
        let mut comparators = Vec::new();
        for part in trimmed.split(',') {
            let s = part.trim();
            if s.is_empty() {
                return Err(format!("empty comparator in range `{raw}`"));
            }
            let (op, rest) = if let Some(r) = s.strip_prefix(">=") {
                (CmpOp::Ge, r.trim())
            } else if let Some(r) = s.strip_prefix("<=") {
                (CmpOp::Le, r.trim())
            } else if let Some(r) = s.strip_prefix('>') {
                (CmpOp::Gt, r.trim())
            } else if let Some(r) = s.strip_prefix('<') {
                (CmpOp::Lt, r.trim())
            } else if let Some(r) = s.strip_prefix('=') {
                (CmpOp::Eq, r.trim())
            } else if let Some(r) = s.strip_prefix('^') {
                (CmpOp::Caret, r.trim())
            } else if let Some(r) = s.strip_prefix('~') {
                (CmpOp::Tilde, r.trim())
            } else {
                (CmpOp::Caret, s)
            };
            if rest == "*" || rest == "x" || rest == "X" {
                comparators.push(Comparator {
                    op: CmpOp::Ge,
                    version: SemVer {
                        major: 0,
                        minor: 0,
                        patch: 0,
                        pre: None,
                    },
                    components: 1,
                    wildcard: true,
                });
                continue;
            }
            let wildcard = rest.ends_with(".*") || rest.ends_with(".x") || rest.ends_with(".X");
            let clean = rest
                .trim_end_matches(".*")
                .trim_end_matches(".x")
                .trim_end_matches(".X");
            let components = clean
                .split('+')
                .next()
                .unwrap_or(clean)
                .split('-')
                .next()
                .unwrap()
                .split('.')
                .count();
            let version = SemVer::parse(clean)?;
            comparators.push(Comparator {
                op,
                version,
                components,
                wildcard,
            });
        }
        Ok(Self {
            raw: trimmed.to_string(),
            comparators,
        })
    }

    /// Returns `true` if `ver` satisfies every comparator in this range.
    #[must_use]
    pub fn matches(&self, ver: &SemVer) -> bool {
        self.comparators.iter().all(|c| match c.op {
            CmpOp::Ge => ver >= &c.version,
            CmpOp::Gt => ver > &c.version,
            CmpOp::Le => ver <= &c.version,
            CmpOp::Lt => {
                // Standard Cargo/SemVer `<0.2` matches `<0.2.0`.
                ver < &c.version
            }
            CmpOp::Eq => {
                if c.wildcard {
                    ver.major == c.version.major
                } else {
                    match c.components {
                        1 => ver.major == c.version.major,
                        2 => ver.major == c.version.major && ver.minor == c.version.minor,
                        _ => ver == &c.version,
                    }
                }
            }
            CmpOp::Caret => {
                if ver < &c.version {
                    return false;
                }
                if c.wildcard {
                    return ver.major == c.version.major;
                }
                if c.version.major > 0 {
                    ver.major == c.version.major
                } else if c.version.minor > 0 {
                    ver.major == 0 && ver.minor == c.version.minor
                } else {
                    ver.major == 0 && ver.minor == 0 && ver.patch == c.version.patch
                }
            }
            CmpOp::Tilde => {
                if ver < &c.version {
                    return false;
                }
                match c.components {
                    1 => ver.major == c.version.major,
                    _ => ver.major == c.version.major && ver.minor == c.version.minor,
                }
            }
        })
    }

    /// Returns `true` if `ver` is inside the range but within `0.0.1` of an exclusive upper bound (`W0802`).
    #[must_use]
    pub fn is_near_upper_bound(&self, ver: &SemVer) -> bool {
        if !self.matches(ver) {
            return false;
        }
        for c in &self.comparators {
            let upper_opt: Option<SemVer> = match c.op {
                CmpOp::Lt | CmpOp::Le => Some(c.version.clone()),
                CmpOp::Caret => {
                    if c.version.major > 0 {
                        Some(SemVer {
                            major: c.version.major + 1,
                            minor: 0,
                            patch: 0,
                            pre: None,
                        })
                    } else if c.version.minor > 0 {
                        Some(SemVer {
                            major: 0,
                            minor: c.version.minor + 1,
                            patch: 0,
                            pre: None,
                        })
                    } else {
                        None
                    }
                }
                _ => None,
            };
            if let Some(upper) = upper_opt {
                let next_patch = SemVer {
                    major: ver.major,
                    minor: ver.minor,
                    patch: ver.patch + 1,
                    pre: None,
                };
                if next_patch >= upper {
                    return true;
                }
                if upper.major == ver.major
                    && upper.minor == ver.minor + 1
                    && upper.patch == 0
                    && ver.patch >= 5
                {
                    return true;
                }
            }
        }
        false
    }

    /// Original range string.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.raw
    }
}

/// Structured compatibility diagnostic (`W0802` / `E0848`).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CompatDiagnostic {
    /// Diagnostic code (`W0802` or `E0848`).
    pub code: &'static str,
    /// Severity (`warning` or `error`).
    pub severity: &'static str,
    /// Human-readable explanation.
    pub message: String,
}

/// Query parameters for `nexa adapter compat`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AdapterCompatQuery {
    /// Target Nexa compiler version (e.g. `0.1.0`).
    pub target_nexa: String,
    /// Optional target foreign framework version to test against `framework_versions`.
    pub framework_version: Option<String>,
    /// If `true`, fail (`E0848`) whenever an adapter's `verification != Verified`.
    pub require_verified: bool,
}

impl Default for AdapterCompatQuery {
    fn default() -> Self {
        Self {
            target_nexa: env!("CARGO_PKG_VERSION").to_string(),
            framework_version: None,
            require_verified: false,
        }
    }
}

/// Compatibility evaluation result for a single adapter manifest (`§6.3`).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AdapterCompatEntry {
    /// Adapter identifier.
    pub id: String,
    /// Foreign framework name.
    pub framework: String,
    /// Declared `framework_versions` range/spec.
    pub framework_version: String,
    /// Declared `nexa_version` range.
    pub nexa_version: String,
    /// Supported platforms.
    pub platforms: Vec<String>,
    /// Adapter strategy.
    pub strategy: Strategy,
    /// Honest verification level (`verified | experimental | designed`).
    pub verification: Verification,
    /// Whether `target_nexa` falls inside `nexa_version` range.
    pub nexa_range_ok: bool,
    /// Whether `framework_version` matched (or `None` if unrequested / non-SemVer descriptor).
    pub framework_range_ok: Option<bool>,
    /// `true` iff version ranges & ADR-0007 constraints are satisfied (even for experimental/designed).
    pub version_compatible: bool,
    /// `true` ONLY when `verification == Verified` AND version ranges & ADR-0007 constraints are satisfied.
    pub verified_compatible: bool,
    /// Explicitly preserved unsupported APIs.
    pub unsupported_apis: Vec<String>,
    /// Explicitly preserved semantic differences.
    pub semantic_differences: Vec<String>,
    /// Explicitly preserved permissions.
    pub permissions: Vec<String>,
    /// Preserved `ADR-0007` limitations / notes.
    pub known_limitations: Vec<String>,
    /// Structured warnings (`W0802`).
    pub warnings: Vec<CompatDiagnostic>,
    /// Structured errors (`E0848`).
    pub errors: Vec<CompatDiagnostic>,
}

impl AdapterCompatEntry {
    /// Serializes one adapter entry to deterministic JSON.
    #[must_use]
    pub fn to_json(&self) -> String {
        let mut out = String::from("{");
        let _ = write!(
            out,
            "\"compatible\":{},\"framework\":\"{}\",\"framework_range_ok\":{},\"framework_version\":\"{}\",\"id\":\"{}\",\"known_limitations\":{},\"nexa_range_ok\":{},\"nexa_version\":\"{}\",\"permissions\":{},\"platforms\":{},\"semantic_differences\":{},\"strategy\":\"{}\",\"unsupported_apis\":{},\"verification\":\"{}\",\"verified_compatible\":{}",
            self.version_compatible,
            esc(&self.framework),
            opt_bool_json(self.framework_range_ok),
            esc(&self.framework_version),
            esc(&self.id),
            str_arr_json(&self.known_limitations),
            self.nexa_range_ok,
            esc(&self.nexa_version),
            str_arr_json(&self.permissions),
            str_arr_json(&self.platforms),
            str_arr_json(&self.semantic_differences),
            self.strategy.as_str(),
            str_arr_json(&self.unsupported_apis),
            self.verification.as_str(),
            self.verified_compatible,
        );
        let _ = write!(
            out,
            ",\"warnings\":{},\"errors\":{}}}",
            diags_json(&self.warnings),
            diags_json(&self.errors)
        );
        out
    }
}

/// Report returned by `nexa adapter compat <dir> --target-nexa <ver> [--framework-ver <v>] [--json]`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AdapterCompatReportV1 {
    /// Schema (`nexa.adapter.compat/v1`).
    pub schema: String,
    /// Evaluated Nexa compiler version.
    pub target_nexa: String,
    /// Optional evaluated foreign framework version.
    pub target_framework_version: Option<String>,
    /// Whether `require_verified` was requested.
    pub require_verified: bool,
    /// Per-adapter compatibility evaluations.
    pub entries: Vec<AdapterCompatEntry>,
    /// Overall compatibility verdict (`true` iff zero `E0848` errors across all evaluated adapters).
    pub all_compatible: bool,
}

impl AdapterCompatReportV1 {
    /// Serializes to deterministic `nexa.adapter.compat/v1` JSON.
    #[must_use]
    pub fn to_json(&self) -> String {
        let mut out = format!("{{\"all_compatible\":{},\"entries\":[", self.all_compatible);
        for (i, e) in self.entries.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            out.push_str(&e.to_json());
        }
        let fw = match &self.target_framework_version {
            Some(v) => format!("\"{}\"", esc(v)),
            None => "null".to_string(),
        };
        let _ = write!(
            out,
            "],\"require_verified\":{},\"schema\":\"{}\",\"target_framework_version\":{},\"target_nexa\":\"{}\"}}",
            self.require_verified,
            esc(&self.schema),
            fw,
            esc(&self.target_nexa),
        );
        out
    }

    /// Formats a deterministic human-readable report.
    #[must_use]
    pub fn format_text(&self) -> String {
        let mut out = format!(
            "adapter compatibility check (target_nexa={}, all_compatible={}):\n",
            self.target_nexa, self.all_compatible
        );
        for e in &self.entries {
            let _ = writeln!(
                out,
                "  - {:<22} verification={:<12} version_compat={:<5} verified_compat={:<5} (nexa {}, fw {})",
                e.id,
                e.verification.as_str(),
                e.version_compatible,
                e.verified_compatible,
                e.nexa_version,
                e.framework_version
            );
            for w in &e.warnings {
                let _ = writeln!(out, "      warning[{}]: {}", w.code, w.message);
            }
            for err in &e.errors {
                let _ = writeln!(out, "      error[{}]: {}", err.code, err.message);
            }
        }
        out
    }
}

/// Single entry in the Compatibility Registry (`nexa.compat.registry/v1`, `§5, §6.3`).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CompatRegistryEntryV1 {
    /// Compatibility axis (`compiler | edition | runtime | adapter`).
    pub axis: String,
    /// Entry identifier.
    pub id: String,
    /// Supported Nexa version range.
    pub nexa_range: String,
    /// Supported foreign runtime / framework range descriptor.
    pub foreign_range: String,
    /// Supported platforms.
    pub platforms: Vec<String>,
    /// Honest verification tier (`verified | experimental | designed`).
    pub verification: String,
    /// Explicit known limitations.
    pub known_limitations: Vec<String>,
}

/// Machine-readable Compatibility Registry (`nexa.compat.registry/v1`, `COMPATIBILITY_STRATEGY.md §5, §6.3`).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CompatRegistryV1 {
    /// Schema (`nexa.compat.registry/v1`).
    pub schema: String,
    /// Deterministic UTC epoch timestamp.
    pub generated_epoch: u64,
    /// Sorted registry entries across compiler, editions, runtime, and adapters.
    pub entries: Vec<CompatRegistryEntryV1>,
}

impl CompatRegistryV1 {
    /// Serializes to deterministic `nexa.compat.registry/v1` JSON.
    #[must_use]
    pub fn to_json(&self) -> String {
        let mut out = "{\"entries\":[".to_string();
        for (i, e) in self.entries.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            let _ = write!(
                out,
                "{{\"axis\":\"{}\",\"foreign_range\":\"{}\",\"id\":\"{}\",\"known_limitations\":{},\"nexa_range\":\"{}\",\"platforms\":{},\"verification\":\"{}\"}}",
                esc(&e.axis),
                esc(&e.foreign_range),
                esc(&e.id),
                str_arr_json(&e.known_limitations),
                esc(&e.nexa_range),
                str_arr_json(&e.platforms),
                esc(&e.verification),
            );
        }
        let _ = write!(
            out,
            "],\"generated_epoch\":{},\"schema\":\"{}\"}}",
            self.generated_epoch,
            esc(&self.schema),
        );
        out
    }
}

/// Evaluates compatibility of a single parsed adapter [`Manifest`] against `query`.
#[must_use]
pub fn check_manifest_compat(
    manifest: &Manifest,
    query: &AdapterCompatQuery,
) -> AdapterCompatEntry {
    let mut warnings = Vec::new();
    let mut errors = Vec::new();

    let target_nexa_parsed = SemVer::parse(&query.target_nexa);
    let nexa_range_parsed = SemVerRange::parse(&manifest.nexa_version);

    let nexa_range_ok = match (&target_nexa_parsed, &nexa_range_parsed) {
        (Ok(ver), Ok(range)) => {
            let ok = range.matches(ver);
            if ok && range.is_near_upper_bound(ver) {
                warnings.push(CompatDiagnostic {
                    code: W0802,
                    severity: "warning",
                    message: format!(
                        "adapter `{}` nexa range `{}` is near upper bound for compiler `{}`",
                        manifest.id, manifest.nexa_version, query.target_nexa
                    ),
                });
            }
            if !ok {
                errors.push(CompatDiagnostic {
                    code: E0848,
                    severity: "error",
                    message: format!(
                        "adapter `{}` declares `nexa_version = \"{}\"` which does not match target compiler `{}`",
                        manifest.id, manifest.nexa_version, query.target_nexa
                    ),
                });
            }
            ok
        }
        (Err(e), _) => {
            errors.push(CompatDiagnostic {
                code: E0848,
                severity: "error",
                message: format!("invalid target Nexa version `{}`: {e}", query.target_nexa),
            });
            false
        }
        (_, Err(e)) => {
            errors.push(CompatDiagnostic {
                code: E0848,
                severity: "error",
                message: format!(
                    "adapter `{}` has invalid `nexa_version` range `{}`: {e}",
                    manifest.id, manifest.nexa_version
                ),
            });
            false
        }
    };

    let framework_range_ok = if let Some(fw_ver) = &query.framework_version {
        let fw_parsed = SemVer::parse(fw_ver);
        let range_parsed = SemVerRange::parse(&manifest.framework_version);
        match (fw_parsed, range_parsed) {
            (Ok(v), Ok(r)) => {
                let ok = r.matches(&v);
                if !ok {
                    errors.push(CompatDiagnostic {
                        code: E0848,
                        severity: "error",
                        message: format!(
                            "adapter `{}` declares `framework_versions = \"{}\"` which does not match `{fw_ver}`",
                            manifest.id, manifest.framework_version
                        ),
                    });
                }
                Some(ok)
            }
            _ => {
                // Descriptor is non-SemVer (e.g. "C11, SysV x86_64 (verified)"); never fabricate a match.
                warnings.push(CompatDiagnostic {
                    code: W0802,
                    severity: "warning",
                    message: format!(
                        "adapter `{}` declares non-SemVer `framework_versions = \"{}\"`; manual verification required for `{fw_ver}`",
                        manifest.id, manifest.framework_version
                    ),
                });
                None
            }
        }
    } else {
        None
    };

    // ADR-0007 C-ABI-first & sandboxed Wasm component invariant.
    let mut adr0007_ok = true;
    if manifest.strategy == Strategy::WasmComponent && !manifest.sandboxed {
        adr0007_ok = false;
        errors.push(CompatDiagnostic {
            code: E0848,
            severity: "error",
            message: format!(
                "ADR-0007 violation: WasmComponent adapter `{}` must declare `sandboxed = true`",
                manifest.id
            ),
        });
    }
    if manifest.strategy == Strategy::RuntimeBridge && manifest.boundary.is_none() {
        adr0007_ok = false;
        errors.push(CompatDiagnostic {
            code: E0848,
            severity: "error",
            message: format!(
                "ADR-0007 violation: RuntimeBridge adapter `{}` must declare explicit `boundary`",
                manifest.id
            ),
        });
    }

    // Honesty invariant (`COMPATIBILITY_STRATEGY.md §6.3`): never report experimental/designed as verified-compatible.
    if query.require_verified && manifest.verification != Verification::Verified {
        errors.push(CompatDiagnostic {
            code: E0848,
            severity: "error",
            message: format!(
                "adapter `{}` has verification=`{}` (not `verified`) and cannot satisfy a verified-compatible requirement",
                manifest.id,
                manifest.verification.as_str()
            ),
        });
    }

    if manifest.verification != Verification::Verified {
        warnings.push(CompatDiagnostic {
            code: W0802,
            severity: "warning",
            message: format!(
                "adapter `{}` is `{}` (not `verified`); do not claim verified compatibility",
                manifest.id,
                manifest.verification.as_str()
            ),
        });
    }

    let fw_ok = framework_range_ok.unwrap_or(true);
    let version_compatible = nexa_range_ok && fw_ok && adr0007_ok;
    let verified_compatible = version_compatible && manifest.verification == Verification::Verified;

    let mut known_limitations = manifest.unsupported_apis.clone();
    known_limitations.extend(manifest.semantic_differences.iter().cloned());
    if manifest.strategy == Strategy::RuntimeBridge {
        let b = manifest.boundary.map_or("unspecified", Boundary::as_str);
        known_limitations.push(format!("ADR-0007 runtime-bridge boundary={b}"));
    } else if manifest.strategy == Strategy::WasmComponent {
        known_limitations.push(format!(
            "ADR-0007 wasm-component sandboxed={}",
            manifest.sandboxed
        ));
    }
    known_limitations.sort();
    known_limitations.dedup();

    AdapterCompatEntry {
        id: manifest.id.clone(),
        framework: manifest.framework.clone(),
        framework_version: manifest.framework_version.clone(),
        nexa_version: manifest.nexa_version.clone(),
        platforms: manifest.platforms.clone(),
        strategy: manifest.strategy,
        verification: manifest.verification,
        nexa_range_ok,
        framework_range_ok,
        version_compatible,
        verified_compatible,
        unsupported_apis: manifest.unsupported_apis.clone(),
        semantic_differences: manifest.semantic_differences.clone(),
        permissions: manifest.permissions.clone(),
        known_limitations,
        warnings,
        errors,
    }
}

/// Evaluates compatibility of every adapter manifest in `dir` against `query`.
///
/// # Errors
/// Returns `Err(String)` if `dir` cannot be loaded as an adapter registry.
pub fn check_registry_compat(
    dir: &Path,
    query: &AdapterCompatQuery,
) -> Result<AdapterCompatReportV1, String> {
    let reg = Registry::load_dir(dir)?;
    let mut entries: Vec<AdapterCompatEntry> = reg
        .manifests()
        .iter()
        .map(|m| check_manifest_compat(m, query))
        .collect();
    entries.sort_by(|a, b| a.id.cmp(&b.id));
    let all_compatible = entries.iter().all(|e| e.errors.is_empty());
    Ok(AdapterCompatReportV1 {
        schema: ADAPTER_COMPAT_SCHEMA_V1.to_string(),
        target_nexa: query.target_nexa.clone(),
        target_framework_version: query.framework_version.clone(),
        require_verified: query.require_verified,
        entries,
        all_compatible,
    })
}

/// Builds a machine-readable Compatibility Registry (`nexa.compat.registry/v1`) combining
/// known Nexa compiler/edition/runtime entries with the loaded adapter manifests.
#[must_use]
pub fn build_compat_registry_v1(reg: &Registry, generated_epoch: u64) -> CompatRegistryV1 {
    let mut entries = vec![
        CompatRegistryEntryV1 {
            axis: "compiler".to_string(),
            id: "nexa-compiler".to_string(),
            nexa_range: ">=0.1.0, <0.3.0".to_string(),
            foreign_range: "editions=2027; surfaces=compact,pro,mixed".to_string(),
            platforms: vec!["x86_64-unknown-linux-gnu".to_string()],
            verification: "verified".to_string(),
            known_limitations: vec![
                "internal Nexa native ABI is unstable across compiler versions".to_string(),
                "post-MVP targets remain unverified until CI runners exist".to_string(),
            ],
        },
        CompatRegistryEntryV1 {
            axis: "edition".to_string(),
            id: "edition-2027".to_string(),
            nexa_range: ">=0.1.0, <0.3.0".to_string(),
            foreign_range: "compact,pro,mixed".to_string(),
            platforms: vec!["x86_64-unknown-linux-gnu".to_string()],
            verification: "verified".to_string(),
            known_limitations: vec![
                "Compact/Pro surfaces lower to identical canonical HIR/MIR".to_string(),
            ],
        },
    ];
    for m in reg.manifests() {
        let mut lims = m.unsupported_apis.clone();
        lims.extend(m.semantic_differences.iter().cloned());
        lims.sort();
        lims.dedup();
        entries.push(CompatRegistryEntryV1 {
            axis: "adapter".to_string(),
            id: m.id.clone(),
            nexa_range: m.nexa_version.clone(),
            foreign_range: m.framework_version.clone(),
            platforms: m.platforms.clone(),
            verification: m.verification.as_str().to_string(),
            known_limitations: lims,
        });
    }
    entries.sort_by(|a, b| (&a.axis, &a.id).cmp(&(&b.axis, &b.id)));
    CompatRegistryV1 {
        schema: COMPAT_REGISTRY_SCHEMA_V1.to_string(),
        generated_epoch,
        entries,
    }
}

fn esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out
}

fn str_arr_json(items: &[String]) -> String {
    let mut out = String::from("[");
    for (i, s) in items.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        let _ = write!(out, "\"{}\"", esc(s));
    }
    out.push(']');
    out
}

fn opt_bool_json(b: Option<bool>) -> String {
    match b {
        Some(true) => "true".to_string(),
        Some(false) => "false".to_string(),
        None => "null".to_string(),
    }
}

fn diags_json(diags: &[CompatDiagnostic]) -> String {
    let mut out = String::from("[");
    for (i, d) in diags.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        let _ = write!(
            out,
            "{{\"code\":\"{}\",\"message\":\"{}\",\"severity\":\"{}\"}}",
            d.code,
            esc(&d.message),
            d.severity
        );
    }
    out.push(']');
    out
}
