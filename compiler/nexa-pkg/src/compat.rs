//! W8 Language, Package, Edition, Adapter, and Deprecation Compatibility Checks
//! (`nexa compat check`, `nexa.compat.manifest/v1`, `nexa.compat.check/v1`,
//! `COMPATIBILITY_STRATEGY.md §6.1, §6.2, §6.4, §6.5`).
//!
//! Operates strictly read-only over frozen `nexa-parser` / `nexa-sema` / `nexa-hir`
//! (`OQ-CMP-01` respected without modifying frozen front-end crates).

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use nexa_adapter::compat::{
    AdapterCompatQuery, SemVer, SemVerRange, W0802 as ADAPTER_W0802, check_registry_compat,
};
use nexa_ast::{
    Block, ElseBranch, Expr, ExprKind, Function, FunctionBody, Item, ItemKind, StmtKind, Surface,
};
use nexa_build::manifest::SUPPORTED_EDITION;
use nexa_build::{parse_manifest, read_lockfile};
use nexa_codegen::{SupportTier, TargetTriple};
use nexa_source::SourceMap;

use crate::SourceOrigin;
use crate::codes::PkgError;
pub use crate::codes::{E0807, E0848, I0801, W0801, W0802, W0803};
use crate::lockfile_v2::{ResolveProjectOptions, resolve_project};

/// Normative package compatibility manifest schema (`COMPATIBILITY_STRATEGY.md §6.2`).
pub const COMPAT_MANIFEST_SCHEMA_V1: &str = "nexa.compat.manifest/v1";
/// Normative compatibility check report schema (`COMPATIBILITY_STRATEGY.md §6.1`).
pub const COMPAT_CHECK_SCHEMA_V1: &str = "nexa.compat.check/v1";

/// Current compiler SemVer string.
#[must_use]
pub fn active_compiler_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

/// Options for `nexa compat check`.
#[derive(Clone, Debug, Default)]
pub struct CompatCheckOptions {
    /// Optional target edition to check against (defaults to manifest's declared edition).
    pub target_edition: Option<String>,
    /// Optional target compiler version to test against `nexa_version_range` (defaults to active compiler).
    pub target_compiler_version: Option<String>,
    /// Target triple to check tier verification (`tier-1-verified` vs `experimental` vs `planned`).
    pub target_triple: Option<String>,
    /// Optional directory containing adapter manifests (`adapters/`).
    pub adapters_dir: Option<PathBuf>,
    /// Optional registry overrides for dependency compatibility checks.
    pub registry_overrides: BTreeMap<String, String>,
}

/// Structured compatibility / migration diagnostic (`COMPATIBILITY_STRATEGY.md §6.5`).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CompatDiag {
    /// Stable code (`W0801`, `W0802`, `W0803`, `I0801`, `E0807`, `E0848`).
    pub code: &'static str,
    /// Severity (`error | warning | info`).
    pub severity: &'static str,
    /// Human-readable message.
    pub message: String,
    /// Workspace-relative path (if tied to a file).
    pub path: Option<String>,
    /// 1-based line number (if tied to source).
    pub line: Option<u32>,
    /// Optional deprecation `since` field (`W0801`).
    pub since: Option<String>,
    /// Optional deprecation `note` field (`W0801`).
    pub note: Option<String>,
    /// Optional deterministic replacement identifier (`W0801` / `I0801`).
    pub replacement: Option<String>,
    /// Whether a deterministic byte-reversible T1 migration exists for this item.
    pub deterministic_fix_available: bool,
}

/// Declared deprecated API discovered by read-only AST/attribute scanning (`§6.4`, `OQ-CMP-01`).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DeprecatedApiDecl {
    /// Symbol name.
    pub name: String,
    /// Item kind (`fn | struct | enum | trait | type | const | component`).
    pub kind: String,
    /// Workspace-relative source path.
    pub file: String,
    /// 1-based source line.
    pub line: u32,
    /// Optional `since = "..."`.
    pub since: Option<String>,
    /// Optional `note = "..."`.
    pub note: Option<String>,
    /// Optional `replacement = "..."`.
    pub replacement: Option<String>,
}

/// Package compatibility metadata (`nexa.compat.manifest/v1`, `COMPATIBILITY_STRATEGY.md §6.2`).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CompatManifestV1 {
    /// Schema (`nexa.compat.manifest/v1`).
    pub schema: String,
    /// Package name.
    pub package_name: String,
    /// Package SemVer version.
    pub package_version: String,
    /// Declared language edition.
    pub edition: String,
    /// Supported Nexa compiler version range.
    pub nexa_version_range: String,
    /// Supported surface syntaxes (`compact`, `pro`, `mixed`).
    pub surfaces: Vec<String>,
    /// Supported runtime profiles.
    pub runtime_profiles: Vec<String>,
    /// Declared target triples.
    pub targets_declared: Vec<String>,
    /// Targets genuinely verified in CI (strictly honest — NEVER inferred as verified!).
    pub targets_verified: Vec<String>,
    /// NIDL interfaces declared (`[[nidl]]`).
    pub nidl_interfaces: Vec<String>,
    /// Deprecated public APIs discovered.
    pub deprecated_apis: Vec<DeprecatedApiDecl>,
}

impl CompatManifestV1 {
    /// Serializes to deterministic `nexa.compat.manifest/v1` JSON.
    #[must_use]
    pub fn to_json(&self) -> String {
        let mut out = String::from("{");
        let _ = write!(out, "\"deprecated_apis\":[");
        for (i, d) in self.deprecated_apis.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            let since = opt_str_json(d.since.as_deref());
            let note = opt_str_json(d.note.as_deref());
            let repl = opt_str_json(d.replacement.as_deref());
            let _ = write!(
                out,
                "{{\"file\":\"{}\",\"kind\":\"{}\",\"line\":{},\"name\":\"{}\",\"note\":{},\"replacement\":{},\"since\":{}}}",
                esc(&d.file),
                esc(&d.kind),
                d.line,
                esc(&d.name),
                note,
                repl,
                since
            );
        }
        let _ = write!(
            out,
            "],\"edition\":\"{}\",\"nexa_version_range\":\"{}\",\"nidl_interfaces\":{},\"package_name\":\"{}\",\"package_version\":\"{}\",\"runtime_profiles\":{},\"schema\":\"{}\",\"surfaces\":{},\"targets_declared\":{},\"targets_verified\":{}}}",
            esc(&self.edition),
            esc(&self.nexa_version_range),
            str_arr_json(&self.nidl_interfaces),
            esc(&self.package_name),
            esc(&self.package_version),
            str_arr_json(&self.runtime_profiles),
            esc(&self.schema),
            str_arr_json(&self.surfaces),
            str_arr_json(&self.targets_declared),
            str_arr_json(&self.targets_verified),
        );
        out
    }
}

/// Summary of active compatibility axes (`COMPATIBILITY_STRATEGY.md §6.1`).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CompatAxesSummary {
    /// Active compiler version.
    pub compiler_version: String,
    /// Declared package edition.
    pub edition: String,
    /// Active supported compiler edition.
    pub supported_edition: String,
    /// Manifest schema version (`1`).
    pub manifest_version: u32,
    /// Lockfile version on disk (`None` if no `nexa.lock`).
    pub lockfile_version: Option<u32>,
    /// Detected source surfaces (`compact`, `pro`, `mixed`).
    pub surfaces_detected: Vec<String>,
    /// Declared runtime profile (`core`, `async`, `server`, `mobile`, `dev`).
    pub runtime_profile: String,
    /// Target triple evaluated.
    pub target_triple: String,
    /// Honest target support tier (`tier-1-verified`, `unverified`, `planned`).
    pub target_support_tier: String,
}

/// Complete deterministic report returned by `nexa compat check` (`nexa.compat.check/v1`).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CompatCheckReportV1 {
    /// Schema (`nexa.compat.check/v1`).
    pub schema: String,
    /// Root package name.
    pub root_package: String,
    /// Root package version.
    pub root_version: String,
    /// Explicit six-axis summary.
    pub axes: CompatAxesSummary,
    /// Whether language edition & compiler version are compatible.
    pub edition_compatible: bool,
    /// Whether lockfile (if present) is compatible (`v1` or `v2`).
    pub lockfile_compatible: bool,
    /// Whether resolved dependencies' declared `nexa_compat` ranges are compatible.
    pub deps_compatible: bool,
    /// Adapter compatibility entries (if adapters checked).
    pub adapters: Vec<nexa_adapter::compat::AdapterCompatEntry>,
    /// Adapter compatibility verdict (`None` if no adapter directory was checked).
    pub adapters_compatible: Option<bool>,
    /// Structured compatibility & migration diagnostics (`W0801`–`W0803`, `I0801`, `E0807`, `E0848`).
    pub diagnostics: Vec<CompatDiag>,
    /// Generated package compatibility manifest (`nexa.compat.manifest/v1`).
    pub compat_manifest: CompatManifestV1,
}

impl CompatCheckReportV1 {
    /// Returns `true` iff zero error-level compatibility violations occurred.
    #[must_use]
    pub fn is_compatible(&self) -> bool {
        self.edition_compatible
            && self.lockfile_compatible
            && self.deps_compatible
            && self.adapters_compatible.unwrap_or(true)
            && !self.diagnostics.iter().any(|d| d.severity == "error")
    }

    /// Returns `true` iff at least one deterministic reversible T1 migration is available (`I0801`).
    #[must_use]
    pub fn has_deterministic_migrations(&self) -> bool {
        self.diagnostics
            .iter()
            .any(|d| d.deterministic_fix_available)
    }

    /// Serializes to deterministic `nexa.compat.check/v1` JSON.
    #[must_use]
    pub fn to_json(&self) -> String {
        let mut out = String::from("{");
        let _ = write!(out, "\"adapters\":[");
        for (i, a) in self.adapters.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            out.push_str(&a.to_json());
        }
        let _ = write!(
            out,
            "],\"adapters_compatible\":{},\"axes\":{{\"compiler_version\":\"{}\",\"edition\":\"{}\",\"lockfile_version\":{},\"manifest_version\":{},\"runtime_profile\":\"{}\",\"supported_edition\":\"{}\",\"surfaces_detected\":{},\"target_support_tier\":\"{}\",\"target_triple\":\"{}\"}},\"compat_manifest\":{},\"dependencies_compatible\":{},\"diagnostics\":{},\"edition_compatible\":{},\"lockfile_compatible\":{},\"root_package\":\"{}\",\"root_version\":\"{}\",\"schema\":\"{}\",\"status\":\"{}\"}}",
            opt_bool_json(self.adapters_compatible),
            esc(&self.axes.compiler_version),
            esc(&self.axes.edition),
            opt_u32_json(self.axes.lockfile_version),
            self.axes.manifest_version,
            esc(&self.axes.runtime_profile),
            esc(&self.axes.supported_edition),
            str_arr_json(&self.axes.surfaces_detected),
            esc(&self.axes.target_support_tier),
            esc(&self.axes.target_triple),
            self.compat_manifest.to_json(),
            self.deps_compatible,
            diags_json(&self.diagnostics),
            self.edition_compatible,
            self.lockfile_compatible,
            esc(&self.root_package),
            esc(&self.root_version),
            esc(&self.schema),
            if self.is_compatible() {
                "compatible"
            } else {
                "incompatible"
            },
        );
        out
    }

    /// Renders a clean human-readable compatibility report.
    #[must_use]
    pub fn format_text(&self) -> String {
        let mut out = format!(
            "compat check for `{} {}` (status: {}, compiler={}, edition={}, target={} [{}]):\n",
            self.root_package,
            self.root_version,
            if self.is_compatible() {
                "compatible"
            } else {
                "incompatible"
            },
            self.axes.compiler_version,
            self.axes.edition,
            self.axes.target_triple,
            self.axes.target_support_tier
        );
        let _ = writeln!(
            out,
            "  edition_compatible={} lockfile_compatible={} deps_compatible={} adapters_compatible={:?}",
            self.edition_compatible,
            self.lockfile_compatible,
            self.deps_compatible,
            self.adapters_compatible
        );
        for d in &self.diagnostics {
            let loc = match (&d.path, d.line) {
                (Some(p), Some(l)) => format!("{p}:{l}: "),
                (Some(p), None) => format!("{p}: "),
                _ => String::new(),
            };
            let _ = writeln!(out, "  {}[{}]: {loc}{}", d.severity, d.code, d.message);
        }
        out
    }
}

/// Executes `nexa compat check` across all compatibility axes (`COMPATIBILITY_STRATEGY.md §6.1–§6.5`).
///
/// # Errors
/// Returns [`PkgError`] if `nexa.toml` cannot be read or parsed (`E0848` / `E0820`–`E0832`).
#[allow(clippy::too_many_lines)]
pub fn check_project_compat(
    project_dir: &Path,
    options: &CompatCheckOptions,
) -> Result<CompatCheckReportV1, PkgError> {
    let manifest_path = project_dir.join("nexa.toml");
    let manifest_src = std::fs::read_to_string(&manifest_path).map_err(|e| {
        PkgError::new(
            E0848,
            format!("cannot read manifest `{}`: {e}", manifest_path.display()),
        )
        .with_path(&manifest_path)
    })?;
    let manifest = parse_manifest(&manifest_path, &manifest_src)?;

    let compiler_ver_str = options
        .target_compiler_version
        .clone()
        .unwrap_or_else(|| active_compiler_version().to_string());
    let compiler_ver = SemVer::parse(&compiler_ver_str);
    let mut diagnostics = Vec::new();

    // 1. Language edition check (`E0807` on unsupported edition).
    let checked_edition = options
        .target_edition
        .clone()
        .unwrap_or_else(|| manifest.edition.clone());
    let mut edition_compatible = true;
    if checked_edition != SUPPORTED_EDITION {
        edition_compatible = false;
        diagnostics.push(CompatDiag {
            code: E0807,
            severity: "error",
            message: format!(
                "edition `{checked_edition}` is not supported by this compiler (supported edition: `{SUPPORTED_EDITION}`)"
            ),
            path: Some("nexa.toml".to_string()),
            line: None,
            since: None,
            note: Some("opt-in edition migrations require a future edition ADR".to_string()),
            replacement: Some(SUPPORTED_EDITION.to_string()),
            deterministic_fix_available: false,
        });
    }
    if let Some(target_ed) = &options.target_edition {
        if target_ed != SUPPORTED_EDITION {
            edition_compatible = false;
            diagnostics.push(CompatDiag {
                code: E0807,
                severity: "error",
                message: format!(
                    "unsupported target edition `{target_ed}` (supported: `{SUPPORTED_EDITION}`)"
                ),
                path: Some("nexa.toml".to_string()),
                line: None,
                since: None,
                note: None,
                replacement: None,
                deterministic_fix_available: false,
            });
        } else if target_ed != &manifest.edition {
            edition_compatible = false;
            diagnostics.push(CompatDiag {
                code: E0807,
                severity: "error",
                message: format!(
                    "package declares edition `{}` which does not match requested `--target-edition {target_ed}`",
                    manifest.edition
                ),
                path: Some("nexa.toml".to_string()),
                line: None,
                since: None,
                note: None,
                replacement: None,
                deterministic_fix_available: false,
            });
        }
    }

    // 2. Compiler version range check (`E0848` / `W0802`).
    let nexa_range_str = manifest
        .nexa
        .clone()
        .unwrap_or_else(|| ">=0.1.0, <0.3.0".to_string());
    match (&compiler_ver, SemVerRange::parse(&nexa_range_str)) {
        (Ok(ver), Ok(range)) => {
            if !range.matches(ver) {
                edition_compatible = false;
                diagnostics.push(CompatDiag {
                    code: E0848,
                    severity: "error",
                    message: format!(
                        "package `nexa_compat` range `{nexa_range_str}` does not match target compiler `{ver}`"
                    ),
                    path: Some("nexa.toml".to_string()),
                    line: None,
                    since: None,
                    note: None,
                    replacement: None,
                    deterministic_fix_available: false,
                });
            } else if range.is_near_upper_bound(ver) {
                diagnostics.push(CompatDiag {
                    code: W0802,
                    severity: "warning",
                    message: format!(
                        "compiler `{ver}` is near upper bound of declared `nexa_compat` range `{nexa_range_str}`"
                    ),
                    path: Some("nexa.toml".to_string()),
                    line: None,
                    since: None,
                    note: None,
                    replacement: None,
                    deterministic_fix_available: false,
                });
            }
        }
        (Err(e), _) => {
            edition_compatible = false;
            diagnostics.push(CompatDiag {
                code: E0848,
                severity: "error",
                message: format!("invalid target compiler version `{compiler_ver_str}`: {e}"),
                path: None,
                line: None,
                since: None,
                note: None,
                replacement: None,
                deterministic_fix_available: false,
            });
        }
        (_, Err(e)) => {
            edition_compatible = false;
            diagnostics.push(CompatDiag {
                code: E0848,
                severity: "error",
                message: format!(
                    "invalid `nexa_compat` range `{nexa_range_str}` in `nexa.toml`: {e}"
                ),
                path: Some("nexa.toml".to_string()),
                line: None,
                since: None,
                note: None,
                replacement: None,
                deterministic_fix_available: false,
            });
        }
    }

    // 3. Surface syntax parity & read-only `#[deprecated(...)]` scan across `.nx` files (`§6.1 #3, §6.4`).
    let nx_files = discover_project_nx_files(project_dir, &manifest);
    let mut surfaces_set = BTreeSet::new();
    let mut deprecated_decls: Vec<DeprecatedApiDecl> = Vec::new();
    let mut parsed_files: Vec<(String, String, nexa_ast::Program)> = Vec::new();

    for (rel_path, abs_path) in &nx_files {
        let Ok(src) = std::fs::read_to_string(abs_path) else {
            continue;
        };
        // Detect deprecated surface/edition pragma idioms (`W0803`, `COMPATIBILITY_STRATEGY.md §6.5`).
        for (idx, line) in src.lines().enumerate() {
            let trimmed = line.trim();
            if trimmed.starts_with("// nexa:surface=legacy")
                || trimmed.starts_with("// nexa:edition=2025")
            {
                diagnostics.push(CompatDiag {
                    code: W0803,
                    severity: "warning",
                    message: format!(
                        "deprecated surface/edition pragma `{trimmed}` in `{rel_path}`"
                    ),
                    path: Some(rel_path.clone()),
                    line: Some((idx + 1) as u32),
                    since: Some("0.1.0".to_string()),
                    note: Some("remove legacy surface pragma; Nexa 2027 supports Compact/Pro parity directly".to_string()),
                    replacement: None,
                    deterministic_fix_available: false,
                });
            }
        }
        let mut sm = SourceMap::new();
        let fid = sm.add_file(abs_path.clone(), src.clone());
        let parsed = nexa_parser::parse(fid, &src, Surface::Mixed);
        surfaces_set.insert(detect_file_surface(&src, &parsed.program.items).to_string());
        collect_deprecated_decls(&parsed.program.items, &src, rel_path, &mut deprecated_decls);
        parsed_files.push((rel_path.clone(), src, parsed.program));
    }
    if surfaces_set.is_empty() {
        surfaces_set.insert("mixed".to_string());
    }
    let surfaces_detected: Vec<String> = surfaces_set.into_iter().collect();

    // Emit `W0801` warnings for every use of a `#[deprecated]` symbol across workspace files,
    // and `I0801` when a deterministic replacement resolves uniquely.
    let decl_counts = count_symbol_names(&parsed_files);
    for decl in &deprecated_decls {
        for (rel_path, src, prog) in &parsed_files {
            let mut usages = Vec::new();
            find_identifier_usages(&prog.items, &decl.name, src, rel_path, &mut usages);
            for (u_file, u_line) in usages {
                // Skip the declaration's own site.
                if u_file == decl.file && u_line == decl.line {
                    continue;
                }
                let fix_avail = decl.replacement.as_deref().is_some_and(|repl| {
                    nexa_edit::validate_identifier(repl).is_ok()
                        && repl != decl.name
                        && decl_counts.get(repl).copied().unwrap_or(0) == 1
                });
                let since_str = decl
                    .since
                    .as_deref()
                    .map(|s| format!(" since {s}"))
                    .unwrap_or_default();
                let note_str = decl
                    .note
                    .as_deref()
                    .map(|n| format!(": {n}"))
                    .unwrap_or_default();
                diagnostics.push(CompatDiag {
                    code: W0801,
                    severity: "warning",
                    message: format!(
                        "use of deprecated `{}` (`{}`{} in `{}`){}",
                        decl.name, decl.kind, since_str, decl.file, note_str
                    ),
                    path: Some(u_file.clone()),
                    line: Some(u_line),
                    since: decl.since.clone(),
                    note: decl.note.clone(),
                    replacement: decl.replacement.clone(),
                    deterministic_fix_available: fix_avail,
                });
                if fix_avail && let Some(repl) = &decl.replacement {
                    diagnostics.push(CompatDiag {
                        code: I0801,
                        severity: "info",
                        message: format!(
                            "deterministic reversible T1 migration available: replace deprecated `{}` with `{repl}`",
                            decl.name
                        ),
                        path: Some(u_file),
                        line: Some(u_line),
                        since: decl.since.clone(),
                        note: decl.note.clone(),
                        replacement: Some(repl.clone()),
                        deterministic_fix_available: true,
                    });
                }
            }
        }
    }

    // 4. Target triple & honest verification tier (`§3`, `§6.1 #5`).
    let target_triple = options
        .target_triple
        .clone()
        .unwrap_or_else(|| "x86_64-unknown-linux-gnu".to_string());
    let (target_support_tier, targets_declared, targets_verified) =
        match TargetTriple::parse(&target_triple) {
            Ok(parsed_triple) => {
                let target_spec = nexa_codegen::TargetSpec::from_triple(&parsed_triple);
                let tier = match target_spec.support_tier {
                    SupportTier::Verified => "tier-1-verified".to_string(),
                    SupportTier::Experimental => "experimental".to_string(),
                    SupportTier::Planned => "planned".to_string(),
                };
                // Strict honesty invariant (`§6.2 #2`): only `tier-1-verified` target is listed in `targets_verified`.
                let verified = if target_spec.support_tier == SupportTier::Verified {
                    vec![target_triple.clone()]
                } else {
                    Vec::new()
                };
                (tier, vec![target_triple.clone()], verified)
            }
            Err(msg) => {
                edition_compatible = false;
                diagnostics.push(CompatDiag {
                    code: E0848,
                    severity: "error",
                    message: msg,
                    path: Some("nexa.toml".to_string()),
                    line: None,
                    since: None,
                    note: Some(
                        "only declared target triples may be checked; unknown triples fail closed"
                            .to_string(),
                    ),
                    replacement: None,
                    deterministic_fix_available: false,
                });
                (
                    "unsupported".to_string(),
                    vec![target_triple.clone()],
                    Vec::new(),
                )
            }
        };

    // 5. Lockfile & dependency compatibility check (`§6.1 #6`).
    let lock_path = project_dir.join("nexa.lock");
    let (lockfile_version, lockfile_compatible) = if lock_path.is_file() {
        match read_lockfile(&lock_path) {
            Ok(lf) => {
                let ok = lf.version == 1 || lf.version == 2;
                if !ok {
                    diagnostics.push(CompatDiag {
                        code: E0848,
                        severity: "error",
                        message: format!("unsupported `nexa.lock` version `{}`", lf.version),
                        path: Some("nexa.lock".to_string()),
                        line: None,
                        since: None,
                        note: None,
                        replacement: None,
                        deterministic_fix_available: false,
                    });
                } else if lf.version == 1 {
                    diagnostics.push(CompatDiag {
                        code: W0803,
                        severity: "warning",
                        message: "legacy `nexa.lock` format version 1 (non-breaking upgrade to version 2 available via `nexa migrate --apply`)".to_string(),
                        path: Some("nexa.lock".to_string()),
                        line: Some(1),
                        since: Some("0.1.0".to_string()),
                        note: Some("run `nexa migrate --dry-run` to preview reversible v1 -> v2 upgrade".to_string()),
                        replacement: None,
                        deterministic_fix_available: true,
                    });
                    diagnostics.push(CompatDiag {
                        code: I0801,
                        severity: "info",
                        message: "deterministic reversible T1 migration available: upgrade `nexa.lock` version 1 -> 2".to_string(),
                        path: Some("nexa.lock".to_string()),
                        line: Some(1),
                        since: Some("0.1.0".to_string()),
                        note: None,
                        replacement: Some("nexa.lock version = 2".to_string()),
                        deterministic_fix_available: true,
                    });
                }
                (Some(lf.version), ok)
            }
            Err(e) => {
                diagnostics.push(CompatDiag {
                    code: E0848,
                    severity: "error",
                    message: format!("cannot parse `nexa.lock`: {}", e.message),
                    path: Some("nexa.lock".to_string()),
                    line: e.line,
                    since: None,
                    note: None,
                    replacement: None,
                    deterministic_fix_available: false,
                });
                (None, false)
            }
        }
    } else {
        (None, true)
    };

    let mut deps_compatible = true;
    let resolve_opts = ResolveProjectOptions {
        target_triple: options.target_triple.clone(),
        registry_overrides: options.registry_overrides.clone(),
        ..ResolveProjectOptions::default()
    };
    if let Ok(res) = resolve_project(project_dir, &resolve_opts) {
        for pkg in &res.resolution.packages {
            // Inspect path dependency manifests for compiler range and edition compatibility (`§6.1 #6`).
            if let SourceOrigin::Path(rel_path) = &pkg.origin {
                let dep_dir = project_dir.join(rel_path);
                let dep_manifest_path = dep_dir.join("nexa.toml");
                if let Ok(dep_src) = fs::read_to_string(&dep_manifest_path)
                    && let Ok(dep_manifest) = parse_manifest(&dep_manifest_path, &dep_src)
                {
                    if dep_manifest.edition != SUPPORTED_EDITION {
                        deps_compatible = false;
                        diagnostics.push(CompatDiag {
                            code: E0807,
                            severity: "error",
                            message: format!(
                                "dependency `{} {}` declares unsupported edition `{}` (supported: `{SUPPORTED_EDITION}`)",
                                pkg.name, pkg.version, dep_manifest.edition
                            ),
                            path: Some("nexa.toml".to_string()),
                            line: None,
                            since: None,
                            note: None,
                            replacement: None,
                            deterministic_fix_available: false,
                        });
                    }
                    if let Some(pkg_compat) = &dep_manifest.nexa {
                        match (&compiler_ver, SemVerRange::parse(pkg_compat)) {
                            (Ok(ver), Ok(range)) => {
                                if !range.matches(ver) {
                                    deps_compatible = false;
                                    diagnostics.push(CompatDiag {
                                        code: E0848,
                                        severity: "error",
                                        message: format!(
                                            "dependency `{} {}` declares `nexa = \"{pkg_compat}\"` incompatible with compiler `{ver}`",
                                            pkg.name, pkg.version
                                        ),
                                        path: Some("nexa.toml".to_string()),
                                        line: None,
                                        since: None,
                                        note: None,
                                        replacement: None,
                                        deterministic_fix_available: false,
                                    });
                                } else if range.is_near_upper_bound(ver) {
                                    diagnostics.push(CompatDiag {
                                        code: W0802,
                                        severity: "warning",
                                        message: format!(
                                            "compiler `{ver}` is near upper bound of dependency `{} {}` range `{pkg_compat}`",
                                            pkg.name, pkg.version
                                        ),
                                        path: Some("nexa.toml".to_string()),
                                        line: None,
                                        since: None,
                                        note: None,
                                        replacement: None,
                                        deterministic_fix_available: false,
                                    });
                                }
                            }
                            (_, Err(e)) => {
                                deps_compatible = false;
                                diagnostics.push(CompatDiag {
                                    code: E0848,
                                    severity: "error",
                                    message: format!(
                                        "dependency `{} {}` has invalid `nexa` range `{pkg_compat}`: {e}",
                                        pkg.name, pkg.version
                                    ),
                                    path: Some("nexa.toml".to_string()),
                                    line: None,
                                    since: None,
                                    note: None,
                                    replacement: None,
                                    deterministic_fix_available: false,
                                });
                            }
                            _ => {}
                        }
                    }
                }
            }
        }
    }

    // 6. Adapter compatibility check (`§6.3`).
    let (adapters, adapters_compatible) = if let Some(adir) = &options.adapters_dir {
        let query = AdapterCompatQuery {
            target_nexa: compiler_ver_str.clone(),
            framework_version: None,
            require_verified: false,
        };
        match check_registry_compat(adir, &query) {
            Ok(rep) => {
                for entry in &rep.entries {
                    for w in &entry.warnings {
                        let code = if w.code == ADAPTER_W0802 {
                            W0802
                        } else {
                            W0803
                        };
                        diagnostics.push(CompatDiag {
                            code,
                            severity: "warning",
                            message: w.message.clone(),
                            path: None,
                            line: None,
                            since: None,
                            note: None,
                            replacement: None,
                            deterministic_fix_available: false,
                        });
                    }
                    for err in &entry.errors {
                        diagnostics.push(CompatDiag {
                            code: E0848,
                            severity: "error",
                            message: err.message.clone(),
                            path: None,
                            line: None,
                            since: None,
                            note: None,
                            replacement: None,
                            deterministic_fix_available: false,
                        });
                    }
                }
                (rep.entries, Some(rep.all_compatible))
            }
            Err(e) => {
                return Err(PkgError::new(
                    E0848,
                    format!(
                        "cannot load adapter registry from `{}`: {e}",
                        adir.display()
                    ),
                ));
            }
        }
    } else {
        (Vec::new(), None)
    };

    // Deterministic diagnostic ordering.
    diagnostics.sort_by(|a, b| {
        (&a.path, a.line, a.code, &a.message).cmp(&(&b.path, b.line, b.code, &b.message))
    });
    diagnostics.dedup_by(|a, b| {
        a.code == b.code && a.path == b.path && a.line == b.line && a.message == b.message
    });

    let compat_manifest = CompatManifestV1 {
        schema: COMPAT_MANIFEST_SCHEMA_V1.to_string(),
        package_name: manifest.name.clone(),
        package_version: manifest.version.clone(),
        edition: manifest.edition.clone(),
        nexa_version_range: nexa_range_str,
        surfaces: vec!["compact".to_string(), "pro".to_string()],
        runtime_profiles: vec![manifest.runtime.as_str().to_string()],
        targets_declared,
        targets_verified,
        nidl_interfaces: manifest
            .nidl
            .iter()
            .map(|n| n.path.to_string_lossy().replace('\\', "/"))
            .collect(),
        deprecated_apis: deprecated_decls,
    };

    Ok(CompatCheckReportV1 {
        schema: COMPAT_CHECK_SCHEMA_V1.to_string(),
        root_package: manifest.name,
        root_version: manifest.version,
        axes: CompatAxesSummary {
            compiler_version: compiler_ver_str,
            edition: checked_edition,
            supported_edition: SUPPORTED_EDITION.to_string(),
            manifest_version: 1,
            lockfile_version,
            surfaces_detected,
            runtime_profile: manifest.runtime.as_str().to_string(),
            target_triple,
            target_support_tier,
        },
        edition_compatible,
        lockfile_compatible,
        deps_compatible,
        adapters,
        adapters_compatible,
        diagnostics,
        compat_manifest,
    })
}

/// Discovers workspace `.nx` source files deterministically (relative path, absolute path).
pub(crate) fn discover_project_nx_files(
    project_dir: &Path,
    manifest: &nexa_build::Manifest,
) -> Vec<(String, PathBuf)> {
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    let mut push_if_nx = |abs: PathBuf| {
        if abs.is_file() && abs.extension().and_then(|s| s.to_str()) == Some("nx") {
            let rel = abs
                .strip_prefix(project_dir)
                .unwrap_or(&abs)
                .to_string_lossy()
                .replace('\\', "/");
            if seen.insert(rel.clone()) {
                out.push((rel, abs));
            }
        }
    };
    if let Some(lib) = &manifest.lib {
        push_if_nx(project_dir.join(&lib.path));
    }
    for b in &manifest.bins {
        push_if_nx(project_dir.join(&b.path));
    }
    let src_dir = project_dir.join("src");
    if src_dir.is_dir() {
        let mut paths = Vec::new();
        collect_nx(&src_dir, &mut paths);
        for p in paths {
            push_if_nx(p);
        }
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

fn collect_nx(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    paths.sort();
    for p in paths {
        if p.is_dir() {
            collect_nx(&p, out);
        } else if p.extension().and_then(|s| s.to_str()) == Some("nx") {
            out.push(p);
        }
    }
}

fn detect_file_surface(src: &str, items: &[Item]) -> &'static str {
    // Heuristic derived strictly from AST features:
    // - explicit `pub fn f() -> T { ... }` with explicit return type & braces -> pro
    // - `fn f() { return ... }` without return annotation or `fn f() = ...` -> compact
    let mut pro_votes = 0usize;
    let mut compact_votes = 0usize;
    for item in items {
        if let ItemKind::Function(f) = &item.kind {
            if matches!(f.body, Some(FunctionBody::Expression(_))) {
                compact_votes += 1;
            } else if f.return_type.is_some() {
                pro_votes += 1;
            } else {
                compact_votes += 1;
            }
        }
    }
    if pro_votes > 0 && compact_votes > 0 {
        "mixed"
    } else if pro_votes > 0 || src.contains("pub fn ") && src.contains("->") {
        "pro"
    } else if compact_votes > 0 {
        "compact"
    } else {
        "mixed"
    }
}

fn line_col(src: &str, offset: nexa_source::ByteOffset) -> (u32, u32) {
    let mut line = 1u32;
    let mut col = 1u32;
    for (idx, ch) in src.char_indices() {
        if idx >= offset.0 as usize {
            break;
        }
        if ch == '\n' {
            line += 1;
            col = 1;
        } else {
            col += 1;
        }
    }
    (line, col)
}

/// Parses `#[deprecated]` / `#[deprecated(since = "...", note = "...", replacement = "...")]`
/// strictly read-only (`COMPATIBILITY_STRATEGY.md §6.4`, `OQ-CMP-01`).
pub(crate) fn parse_deprecated_attr(
    attr: &nexa_ast::Attribute,
) -> Option<(Option<String>, Option<String>, Option<String>)> {
    let seg = attr.path.segments.join("::");
    if seg != "deprecated" && !seg.ends_with("::deprecated") {
        return None;
    }
    let mut since = None;
    let mut note = None;
    let mut replacement = None;
    for arg in &attr.arguments {
        let key = arg.path.segments.join("::");
        let val = match &arg.value {
            Some(nexa_ast::AttributeValue::String(s)) | Some(nexa_ast::AttributeValue::Name(s)) => {
                Some(s.trim_matches('"').to_string())
            }
            _ => None,
        };
        match key.as_str() {
            "since" => since = val,
            "note" => note = val,
            "replacement" => replacement = val,
            _ => {}
        }
    }
    Some((since, note, replacement))
}

pub(crate) fn collect_deprecated_decls(
    items: &[Item],
    src: &str,
    rel_path: &str,
    out: &mut Vec<DeprecatedApiDecl>,
) {
    for item in items {
        let dep_attr = item.attributes.iter().find_map(parse_deprecated_attr);
        let vis_name: Option<(&'static str, String)> = match &item.kind {
            ItemKind::Function(f) => Some(("fn", f.name.clone())),
            ItemKind::Struct(s) => Some(("struct", s.name.clone())),
            ItemKind::Enum(e) => Some(("enum", e.name.clone())),
            ItemKind::Trait(t) => Some(("trait", t.name.clone())),
            ItemKind::TypeAlias(t) => Some(("type", t.name.clone())),
            ItemKind::Const(c) => Some(("const", c.name.clone())),
            ItemKind::Component(c) => Some(("component", c.name.clone())),
            ItemKind::Module(m) => {
                if let Some(body) = &m.body {
                    collect_deprecated_decls(body, src, rel_path, out);
                }
                Some(("module", m.name.clone()))
            }
            _ => None,
        };
        if let (Some((since, note, replacement)), Some((kind, name))) = (dep_attr, vis_name) {
            let (line, _) = line_col(src, item.span.start);
            out.push(DeprecatedApiDecl {
                name,
                kind: kind.to_string(),
                file: rel_path.to_string(),
                line,
                since,
                note,
                replacement,
            });
        }
    }
}

pub(crate) fn count_symbol_names(
    parsed_files: &[(String, String, nexa_ast::Program)],
) -> BTreeMap<String, usize> {
    let mut counts = BTreeMap::new();
    for (_, _, prog) in parsed_files {
        count_items(&prog.items, &mut counts);
    }
    counts
}

fn count_items(items: &[Item], counts: &mut BTreeMap<String, usize>) {
    for item in items {
        match &item.kind {
            ItemKind::Function(f) => {
                *counts.entry(f.name.clone()).or_default() += 1;
            }
            ItemKind::Struct(s) => {
                *counts.entry(s.name.clone()).or_default() += 1;
            }
            ItemKind::Enum(e) => {
                *counts.entry(e.name.clone()).or_default() += 1;
            }
            ItemKind::Trait(t) => {
                *counts.entry(t.name.clone()).or_default() += 1;
            }
            ItemKind::TypeAlias(t) => {
                *counts.entry(t.name.clone()).or_default() += 1;
            }
            ItemKind::Const(c) => {
                *counts.entry(c.name.clone()).or_default() += 1;
            }
            ItemKind::Module(m) => {
                if let Some(body) = &m.body {
                    count_items(body, counts);
                }
            }
            _ => {}
        }
    }
}

fn find_identifier_usages(
    items: &[Item],
    target: &str,
    src: &str,
    rel_path: &str,
    out: &mut Vec<(String, u32)>,
) {
    for item in items {
        match &item.kind {
            ItemKind::Function(f) => find_in_function(f, target, src, rel_path, out),
            ItemKind::Module(m) => {
                if let Some(body) = &m.body {
                    find_identifier_usages(body, target, src, rel_path, out);
                }
            }
            ItemKind::Impl(imp) => {
                for m in &imp.items {
                    if let nexa_ast::ImplItem::Function(f) = m {
                        find_in_function(f, target, src, rel_path, out);
                    }
                }
            }
            ItemKind::Component(comp) => {
                if let nexa_ast::ComponentBody::Full(full) = &comp.body {
                    for member in &full.members {
                        match member {
                            nexa_ast::ComponentMember::Let(stmt) => {
                                find_in_stmt(stmt, target, src, rel_path, out);
                            }
                            nexa_ast::ComponentMember::State(st) => {
                                find_in_expr(&st.initializer, target, src, rel_path, out);
                            }
                            nexa_ast::ComponentMember::Hook(hk) => {
                                find_in_block(&hk.body, target, src, rel_path, out);
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }
}

fn find_in_function(
    f: &Function,
    target: &str,
    src: &str,
    rel_path: &str,
    out: &mut Vec<(String, u32)>,
) {
    if let Some(body) = &f.body {
        match body {
            FunctionBody::Block(b) => find_in_block(b, target, src, rel_path, out),
            FunctionBody::Expression(e) => find_in_expr(e, target, src, rel_path, out),
        }
    }
}

fn find_in_block(b: &Block, target: &str, src: &str, rel_path: &str, out: &mut Vec<(String, u32)>) {
    for s in &b.statements {
        find_in_stmt(s, target, src, rel_path, out);
    }
    if let Some(t) = &b.tail {
        find_in_expr(t, target, src, rel_path, out);
    }
}

fn find_in_stmt(
    s: &nexa_ast::Stmt,
    target: &str,
    src: &str,
    rel_path: &str,
    out: &mut Vec<(String, u32)>,
) {
    match &s.kind {
        StmtKind::Let { initializer, .. } => find_in_expr(initializer, target, src, rel_path, out),
        StmtKind::Defer(e) | StmtKind::Expr { expr: e, .. } => {
            find_in_expr(e, target, src, rel_path, out);
        }
        StmtKind::Const(c) => {
            if let Some(v) = &c.value {
                find_in_expr(v, target, src, rel_path, out);
            }
        }
        StmtKind::Error => {}
    }
}

fn find_in_expr(e: &Expr, target: &str, src: &str, rel_path: &str, out: &mut Vec<(String, u32)>) {
    match &e.kind {
        ExprKind::Path(p) => {
            if p.segments.last().map(String::as_str) == Some(target) {
                let (line, _) = line_col(src, e.span.start);
                out.push((rel_path.to_string(), line));
            }
        }
        ExprKind::Call { callee, args } => {
            find_in_expr(callee, target, src, rel_path, out);
            for a in args {
                find_in_expr(a, target, src, rel_path, out);
            }
        }
        ExprKind::Unsafe(b)
        | ExprKind::Block(b)
        | ExprKind::Async { block: b, .. }
        | ExprKind::Loop { body: b } => find_in_block(b, target, src, rel_path, out),
        ExprKind::If {
            condition,
            then_branch,
            else_branch,
        } => {
            find_in_expr(condition, target, src, rel_path, out);
            find_in_block(then_branch, target, src, rel_path, out);
            if let Some(eb) = else_branch {
                match eb {
                    ElseBranch::Block(b) => find_in_block(b, target, src, rel_path, out),
                    ElseBranch::If(e2) => find_in_expr(e2, target, src, rel_path, out),
                }
            }
        }
        ExprKind::While { condition, body } => {
            find_in_expr(condition, target, src, rel_path, out);
            find_in_block(body, target, src, rel_path, out);
        }
        ExprKind::For { iterator, body, .. } => {
            find_in_expr(iterator, target, src, rel_path, out);
            find_in_block(body, target, src, rel_path, out);
        }
        ExprKind::Tuple(es) | ExprKind::Array(es) => {
            for x in es {
                find_in_expr(x, target, src, rel_path, out);
            }
        }
        ExprKind::Struct { path, fields } => {
            if path.segments.last().map(String::as_str) == Some(target) {
                let (line, _) = line_col(src, e.span.start);
                out.push((rel_path.to_string(), line));
            }
            for f in fields {
                find_in_expr(&f.value, target, src, rel_path, out);
            }
        }
        ExprKind::Index { target: t, index } => {
            find_in_expr(t, target, src, rel_path, out);
            find_in_expr(index, target, src, rel_path, out);
        }
        ExprKind::Field { target: t, .. }
        | ExprKind::Await(t)
        | ExprKind::Try(t)
        | ExprKind::Unary { expr: t, .. }
        | ExprKind::Cast { expr: t, .. } => find_in_expr(t, target, src, rel_path, out),
        ExprKind::Binary { left, right, .. }
        | ExprKind::Assign {
            target: left,
            value: right,
            ..
        } => {
            find_in_expr(left, target, src, rel_path, out);
            find_in_expr(right, target, src, rel_path, out);
        }
        ExprKind::Range { start, end, .. } => {
            find_in_expr(start, target, src, rel_path, out);
            find_in_expr(end, target, src, rel_path, out);
        }
        ExprKind::Match {
            scrutinee, arms, ..
        } => {
            find_in_expr(scrutinee, target, src, rel_path, out);
            for arm in arms {
                if let Some(g) = &arm.guard {
                    find_in_expr(g, target, src, rel_path, out);
                }
                find_in_expr(&arm.body, target, src, rel_path, out);
            }
        }
        ExprKind::Return(opt) | ExprKind::Break(opt) => {
            if let Some(x) = opt {
                find_in_expr(x, target, src, rel_path, out);
            }
        }
        ExprKind::Closure { body, .. } => match body {
            nexa_ast::ClosureBody::Expression(x) => find_in_expr(x, target, src, rel_path, out),
            nexa_ast::ClosureBody::Block(b) => find_in_block(b, target, src, rel_path, out),
        },
        ExprKind::Literal(_) | ExprKind::Continue | ExprKind::Error => {}
    }
}

pub(crate) fn esc(s: &str) -> String {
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

pub(crate) fn str_arr_json(items: &[String]) -> String {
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

pub(crate) fn opt_str_json(s: Option<&str>) -> String {
    match s {
        Some(v) => format!("\"{}\"", esc(v)),
        None => "null".to_string(),
    }
}

pub(crate) fn opt_bool_json(b: Option<bool>) -> String {
    match b {
        Some(true) => "true".to_string(),
        Some(false) => "false".to_string(),
        None => "null".to_string(),
    }
}

fn opt_u32_json(v: Option<u32>) -> String {
    match v {
        Some(n) => n.to_string(),
        None => "null".to_string(),
    }
}

fn diags_json(diags: &[CompatDiag]) -> String {
    let mut out = String::from("[");
    for (i, d) in diags.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        let _ = write!(
            out,
            "{{\"code\":\"{}\",\"deterministic_fix_available\":{},\"line\":{},\"message\":\"{}\",\"note\":{},\"path\":{},\"replacement\":{},\"severity\":\"{}\",\"since\":{}}}",
            d.code,
            d.deterministic_fix_available,
            opt_u32_json(d.line),
            esc(&d.message),
            opt_str_json(d.note.as_deref()),
            opt_str_json(d.path.as_deref()),
            opt_str_json(d.replacement.as_deref()),
            d.severity,
            opt_str_json(d.since.as_deref()),
        );
    }
    out.push(']');
    out
}
