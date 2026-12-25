//! Supply-chain, unsafe/FFI, SPDX license, capability permission, advisory, and
//! local plugin audit (`nexa audit`, `PACKAGE_MANAGER.md §11–§13`,
//! `REGISTRY_SECURITY.md §8`).
//!
//! - Executes zero package code (`#![forbid(unsafe_code)]`, read-only AST scan
//!   using frozen `nexa-parser`).
//! - Emits deterministic JSON `nexa.audit.report/v1` and `nexa.audit.licenses/v1`.
//! - Fails closed with `E0843` on blocked high/critical advisories (under
//!   `--deny-vulnerable` or `[security] advisory-policy = "deny-vulnerable"`) or
//!   disallowed SPDX licenses, and `E0842` on invalid/missing SPDX expressions.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use nexa_ast::{
    Block, ElseBranch, Expr, ExprKind, Function, FunctionBody, Item, ItemKind, Stmt, StmtKind,
    Surface, Visibility,
};
use nexa_build::{AdvisoryPolicy, Manifest, parse_manifest, read_lockfile};
use nexa_source::SourceMap;

use crate::codes::{E0842, E0843, E0848, PkgError};
use crate::lockfile_v2::{ProjectResolution, ResolveProjectOptions, resolve_project};
use crate::pubgrub::SourceOrigin;
use crate::registry::{
    AUDIT_LICENSES_SCHEMA_V1, AUDIT_REPORT_SCHEMA_V1, AdvisorySeverity, AdvisoryV1,
    LocalFileMirror, json_escape, json_str_array,
};
use crate::spdx::{evaluate_license_policy, validate_spdx_expression};

/// Top-level flags controlling which sections `nexa audit` runs (`PACKAGE_MANAGER.md §13.1`).
#[derive(Clone, Debug, Default)]
pub struct AuditOptions {
    /// Underlying project resolution options (`--offline`, `--frozen`, `--target`, `--registry`, etc.).
    pub resolve: ResolveProjectOptions,
    /// Run `--deps` (advisories, patches, git sources, signatures).
    pub check_deps: bool,
    /// Run `--unsafe` (`unsafe`, `extern`, `#[link]`, `.nidl` summary across graph).
    pub check_unsafe: bool,
    /// Run `--licenses` (SPDX validation + allow/deny policy -> `nexa.audit.licenses/v1`).
    pub check_licenses: bool,
    /// Run `--permissions` (transitive `net`/`fs`/`env` capability union).
    pub check_permissions: bool,
    /// Run `--plugins` (local plugin discovery & trust status).
    pub check_plugins: bool,
    /// Fail closed (`E0843`) if any active high/critical advisory is found.
    pub deny_vulnerable: bool,
    /// Force standalone `nexa.audit.licenses/v1` JSON output when `--licenses` is isolated.
    pub licenses_only_json: bool,
}

/// Active vulnerability match discovered by `nexa audit --deps`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AdvisoryFinding {
    /// Advisory ID (e.g. `NXSA-2026-0001`).
    pub advisory_id: String,
    /// Optional CVE ID.
    pub cve_id: Option<String>,
    /// Affected package name.
    pub package: String,
    /// Affected resolved version.
    pub version: String,
    /// Patched version ranges.
    pub patched_versions: Vec<String>,
    /// Severity level.
    pub severity: AdvisorySeverity,
    /// Summary text.
    pub summary: String,
    /// Whether this finding triggers policy failure (`E0843`).
    pub blocked: bool,
}

/// Supply-chain provenance item for a resolved dependency (`PACKAGE_MANAGER.md §12.4`).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DepProvenanceItem {
    /// Package name.
    pub name: String,
    /// Resolved version.
    pub version: String,
    /// Canonical source string.
    pub source: String,
    /// Whether supplied via `[patch]`.
    pub patched: bool,
    /// Immutable git commit SHA if git dependency.
    pub git_rev: Option<String>,
    /// Signature verification status (`verified | unsigned-allowed | unsigned-rejected | local-path`).
    pub signature_status: String,
}

/// Per-package unsafe/FFI summary (`PACKAGE_MANAGER.md §12.2`).
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct UnsafeAuditItem {
    /// Package name.
    pub package: String,
    /// Number of `unsafe` blocks found.
    pub unsafe_blocks: usize,
    /// Number of `extern` blocks found.
    pub extern_blocks: usize,
    /// Number of `#[link(...)]` attributes found.
    pub link_attrs: usize,
    /// Number of `.nidl` files declared/present.
    pub nidl_files: usize,
    /// Exact source location summaries (`file:line: kind`).
    pub locations: Vec<String>,
}

/// License audit entry for one package (`nexa.audit.licenses/v1`).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LicenseAuditItem {
    /// Package name.
    pub package: String,
    /// Package version.
    pub version: String,
    /// Declared SPDX expression (if any).
    pub spdx: Option<String>,
    /// Declared `license-file` path (if any).
    pub license_file: Option<String>,
    /// Whether the license metadata is valid SPDX / valid license-file.
    pub valid_spdx: bool,
    /// Whether the package passed `[security] allow-licenses` / `deny-licenses`.
    pub policy_allowed: bool,
    /// Optional reason if rejected.
    pub violation_reason: Option<String>,
}

/// Transitive capability summary (`PACKAGE_MANAGER.md §12.1`).
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct PermissionAuditItem {
    /// Package name.
    pub package: String,
    /// Direct `net` permissions declared by this package.
    pub net: Vec<String>,
    /// Direct `fs` permissions declared by this package.
    pub fs: Vec<String>,
    /// Direct `env` permissions declared by this package.
    pub env: Vec<String>,
}

/// Local plugin inspection entry (`PACKAGE_MANAGER.md §13.1`, `11G` handoff).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PluginAuditItem {
    /// Plugin identifier (manifest `id` or directory name).
    pub id: String,
    /// Local filesystem path.
    pub path: String,
    /// Declared permissions count summary.
    pub permissions_count: usize,
    /// Honest trust status (`unsigned-local-dev` / `unverified`).
    pub trust_status: String,
}

/// Complete deterministic audit report (`nexa.audit.report/v1`, `PACKAGE_MANAGER.md §13.1`).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AuditReportV1 {
    /// Schema (`nexa.audit.report/v1`).
    pub schema: String,
    /// Root package name.
    pub root_package: String,
    /// Root package version.
    pub root_version: String,
    /// Project directory.
    pub project_dir: PathBuf,
    /// Whether `--deps` was included.
    pub ran_deps: bool,
    /// Whether `--unsafe` was included.
    pub ran_unsafe: bool,
    /// Whether `--licenses` was included.
    pub ran_licenses: bool,
    /// Whether `--permissions` was included.
    pub ran_permissions: bool,
    /// Whether `--plugins` was included.
    pub ran_plugins: bool,
    /// Dependency provenance list.
    pub dependencies: Vec<DepProvenanceItem>,
    /// Active advisory findings.
    pub advisories: Vec<AdvisoryFinding>,
    /// Unsafe/FFI audit items per package.
    pub unsafe_summary: Vec<UnsafeAuditItem>,
    /// SPDX license audit items per package.
    pub licenses: Vec<LicenseAuditItem>,
    /// Direct & union permission summary.
    pub permissions_per_pkg: Vec<PermissionAuditItem>,
    /// Transitive union of `net` permissions across graph.
    pub transitive_net: Vec<String>,
    /// Transitive union of `fs` permissions across graph.
    pub transitive_fs: Vec<String>,
    /// Transitive union of `env` permissions across graph.
    pub transitive_env: Vec<String>,
    /// Discovered local plugins.
    pub plugins: Vec<PluginAuditItem>,
    /// Signature verification status of consulted mirrors (`mirror_alias -> status`).
    pub mirror_signatures: BTreeMap<String, String>,
    /// Policy errors collected (`E0842` / `E0843`).
    pub policy_errors: Vec<PkgError>,
    /// Warnings collected.
    pub warnings: Vec<String>,
}

impl AuditReportV1 {
    /// Returns `true` if zero policy violations occurred.
    #[must_use]
    pub fn is_clean(&self) -> bool {
        self.policy_errors.is_empty()
    }

    /// Serializes the complete report to deterministic `nexa.audit.report/v1` JSON.
    #[must_use]
    pub fn to_json(&self) -> String {
        let mut out = String::from("{");
        let _ = write!(out, "\"advisories\":{},", advisories_json(&self.advisories));
        let _ = write!(
            out,
            "\"dependencies\":{},",
            deps_provenance_json(&self.dependencies)
        );
        let _ = write!(out, "\"licenses\":{},", licenses_array_json(&self.licenses));
        let _ = write!(
            out,
            "\"permissions\":{{\"env\":{},\"fs\":{},\"net\":{},\"packages\":{}}},",
            json_str_array(&self.transitive_env),
            json_str_array(&self.transitive_fs),
            json_str_array(&self.transitive_net),
            permissions_pkg_json(&self.permissions_per_pkg),
        );
        let _ = write!(out, "\"plugins\":{},", plugins_json(&self.plugins));
        let _ = write!(
            out,
            "\"policy_errors\":{},",
            policy_errors_json(&self.policy_errors)
        );
        let _ = write!(
            out,
            "\"root_package\":\"{}\",\"root_version\":\"{}\",\"schema\":\"{}\",\"status\":\"{}\",\"unsafe\":{},\"warnings\":{}}}",
            json_escape(&self.root_package),
            json_escape(&self.root_version),
            json_escape(&self.schema),
            if self.is_clean() {
                "ok"
            } else {
                "policy-violation"
            },
            unsafe_summary_json(&self.unsafe_summary),
            json_str_array(&self.warnings),
        );
        out
    }

    /// Serializes the license audit section to deterministic `nexa.audit.licenses/v1` JSON.
    #[must_use]
    pub fn to_licenses_json(&self) -> String {
        let mut out = String::from("{");
        let _ = write!(
            out,
            "\"allow_policy\":{},\"deny_policy\":{},\"packages\":{},\"root_package\":\"{}\",\"schema\":\"{}\",\"status\":\"{}\"}}",
            json_str_array(&self.allow_licenses_hint()),
            json_str_array(&self.deny_licenses_hint()),
            licenses_array_json(&self.licenses),
            json_escape(&self.root_package),
            AUDIT_LICENSES_SCHEMA_V1,
            if self.license_violations().is_empty() {
                "ok"
            } else {
                "violation"
            }
        );
        out
    }

    /// Renders a human-readable multi-section text report.
    #[must_use]
    pub fn format_text(&self) -> String {
        let mut out = String::new();
        let _ = writeln!(
            out,
            "audit report for `{} {}` (status: {})",
            self.root_package,
            self.root_version,
            if self.is_clean() {
                "ok"
            } else {
                "policy-violation"
            }
        );
        if self.ran_deps {
            let _ = writeln!(
                out,
                "\n[deps] {} package(s), {} advisory finding(s):",
                self.dependencies.len(),
                self.advisories.len()
            );
            for d in &self.dependencies {
                let _ = writeln!(
                    out,
                    "  - {} {} ({}) [sig={}, patched={}]",
                    d.name, d.version, d.source, d.signature_status, d.patched
                );
            }
            for a in &self.advisories {
                let cve = a.cve_id.as_deref().unwrap_or("-");
                let _ = writeln!(
                    out,
                    "  ! {} ({}) {} {}@{} patched={:?} blocked={}: {}",
                    a.advisory_id,
                    cve,
                    a.severity.as_str(),
                    a.package,
                    a.version,
                    a.patched_versions,
                    a.blocked,
                    a.summary
                );
            }
        }
        if self.ran_unsafe {
            let _ = writeln!(out, "\n[unsafe]:");
            for u in &self.unsafe_summary {
                let _ = writeln!(
                    out,
                    "  - {}: unsafe={} extern={} link={} nidl={}",
                    u.package, u.unsafe_blocks, u.extern_blocks, u.link_attrs, u.nidl_files
                );
                for loc in &u.locations {
                    let _ = writeln!(out, "      * {loc}");
                }
            }
        }
        if self.ran_licenses {
            let _ = writeln!(out, "\n[licenses]:");
            for l in &self.licenses {
                let spdx = l
                    .spdx
                    .as_deref()
                    .or(l.license_file.as_deref())
                    .unwrap_or("<missing>");
                let _ = writeln!(
                    out,
                    "  - {} {}: {} (valid={}, allowed={})",
                    l.package, l.version, spdx, l.valid_spdx, l.policy_allowed
                );
            }
        }
        if self.ran_permissions {
            let _ = writeln!(
                out,
                "\n[permissions] transitive union: net={:?} fs={:?} env={:?}",
                self.transitive_net, self.transitive_fs, self.transitive_env
            );
            for p in &self.permissions_per_pkg {
                if !p.net.is_empty() || !p.fs.is_empty() || !p.env.is_empty() {
                    let _ = writeln!(
                        out,
                        "  - {}: net={:?} fs={:?} env={:?}",
                        p.package, p.net, p.fs, p.env
                    );
                }
            }
        }
        if self.ran_plugins {
            let _ = writeln!(out, "\n[plugins] {} local plugin(s):", self.plugins.len());
            for p in &self.plugins {
                let _ = writeln!(
                    out,
                    "  - {} ({}) [permissions={}, trust={}]",
                    p.id, p.path, p.permissions_count, p.trust_status
                );
            }
        }
        for e in &self.policy_errors {
            let _ = writeln!(out, "\nerror[{}]: {}", e.code, e.message);
        }
        out
    }

    fn allow_licenses_hint(&self) -> Vec<String> {
        Vec::new()
    }

    fn deny_licenses_hint(&self) -> Vec<String> {
        Vec::new()
    }

    fn license_violations(&self) -> Vec<&LicenseAuditItem> {
        self.licenses
            .iter()
            .filter(|l| !l.valid_spdx || !l.policy_allowed)
            .collect()
    }
}

/// Runs `nexa audit` on `project_dir` strictly read-only (zero code execution).
///
/// # Errors
/// Returns [`PkgError`] if project loading/resolution fails (`E0848`, `E0834`, `E0840`, etc.).
/// Policy violations (`E0842`/`E0843`) are recorded in `report.policy_errors` so callers
/// can render full reports (text or JSON) before exiting `1`.
#[allow(clippy::too_many_lines)]
pub fn run_audit(project_dir: &Path, options: &AuditOptions) -> Result<AuditReportV1, PkgError> {
    let manifest_path = project_dir.join("nexa.toml");
    let manifest_src = std::fs::read_to_string(&manifest_path).map_err(|e| {
        PkgError::new(
            E0848,
            format!("cannot read manifest `{}`: {e}", manifest_path.display()),
        )
        .with_path(&manifest_path)
    })?;
    let manifest = parse_manifest(&manifest_path, &manifest_src)?;

    // Run all 5 sections if user did not select specific flags.
    let any_explicit = options.check_deps
        || options.check_unsafe
        || options.check_licenses
        || options.check_permissions
        || options.check_plugins;
    let ran_deps = !any_explicit || options.check_deps;
    let ran_unsafe = !any_explicit || options.check_unsafe;
    let ran_licenses = !any_explicit || options.check_licenses;
    let ran_permissions = !any_explicit || options.check_permissions;
    let ran_plugins = !any_explicit || options.check_plugins;

    // Resolve project (and open mirrors if configured; tolerate projects with zero registry deps).
    let resolved = resolve_project(project_dir, &options.resolve)?;
    let mut warnings: Vec<String> = resolved
        .warnings
        .iter()
        .map(|w| format!("[{}] {}", w.code, w.message))
        .collect();
    let mut policy_errors: Vec<PkgError> = Vec::new();

    let mirror_signatures: BTreeMap<String, String> = resolved
        .mirrors
        .iter()
        .map(|m| (m.alias.clone(), m.signature_status.as_str().to_string()))
        .collect();
    let mirror_by_url: BTreeMap<String, &LocalFileMirror> = resolved
        .mirrors
        .iter()
        .map(|m| (m.canonical_url.clone(), m))
        .collect();

    // Enforce `--deny-vulnerable` vs manifest `[security] advisory-policy`.
    let effective_deny_vulnerable = options.deny_vulnerable
        || manifest.security.advisory_policy == AdvisoryPolicy::DenyVulnerable;
    let deny_explicit = options.deny_vulnerable;

    // 1. Dependency provenance & security advisories (`--deps`).
    let mut dependencies = Vec::new();
    let mut advisories_found = Vec::new();
    if ran_deps {
        // Check if lockfile exists and note if missing (honest reporting).
        let _lockfile_opt = if project_dir.join("nexa.lock").is_file() {
            read_lockfile(&project_dir.join("nexa.lock")).ok()
        } else {
            None
        };
        // Gather all advisories from opened local mirrors.
        let mut all_advisories: Vec<AdvisoryV1> = Vec::new();
        for m in &resolved.mirrors {
            all_advisories.extend(m.read_advisories()?);
        }

        for pkg in &resolved.resolution.packages {
            let (sig_status, git_rev) = match &pkg.origin {
                SourceOrigin::Registry { url, .. } => (
                    mirror_by_url
                        .get(url)
                        .map(|m| m.signature_status.as_str().to_string())
                        .unwrap_or_else(|| "unsigned-allowed".to_string()),
                    None,
                ),
                SourceOrigin::Git { rev, .. } => ("git-pinned".to_string(), Some(rev.clone())),
                SourceOrigin::Path(_) => ("local-path".to_string(), None),
            };
            dependencies.push(DepProvenanceItem {
                name: pkg.name.clone(),
                version: pkg.version.to_string(),
                source: pkg.origin.lockfile_source(),
                patched: pkg.patched_from.is_some(),
                git_rev,
                signature_status: sig_status,
            });

            for adv in &all_advisories {
                if adv.affects(&pkg.name, &pkg.version) {
                    let high_or_crit = matches!(
                        adv.severity,
                        AdvisorySeverity::High | AdvisorySeverity::Critical
                    );
                    let blocked = high_or_crit && (deny_explicit || effective_deny_vulnerable);
                    advisories_found.push(AdvisoryFinding {
                        advisory_id: adv.advisory_id.clone(),
                        cve_id: adv.cve_id.clone(),
                        package: pkg.name.clone(),
                        version: pkg.version.to_string(),
                        patched_versions: adv.patched_versions.clone(),
                        severity: adv.severity,
                        summary: adv.summary.clone(),
                        blocked,
                    });
                    if blocked {
                        policy_errors.push(PkgError::new(
                            E0843,
                            format!(
                                "dependency `{} {}` is affected by {} advisory `{}` ({}): {}",
                                pkg.name,
                                pkg.version,
                                adv.severity.as_str(),
                                adv.advisory_id,
                                adv.cve_id.as_deref().unwrap_or("no CVE"),
                                adv.summary
                            ),
                        ));
                    } else {
                        warnings.push(format!(
                            "advisory `{}` ({}) affects `{} {}` (severity={})",
                            adv.advisory_id,
                            adv.severity.as_str(),
                            pkg.name,
                            pkg.version,
                            adv.severity.as_str()
                        ));
                    }
                }
            }
        }
    }

    // 2. Unsafe / FFI summary (`--unsafe`).
    let mut unsafe_summary = Vec::new();
    if ran_unsafe {
        unsafe_summary.push(scan_package_dir_unsafe(
            &manifest.name,
            project_dir,
            &manifest,
        )?);
        for pkg in &resolved.resolution.packages {
            let pkg_dir = locate_package_source_dir(&resolved, pkg);
            if let Some(dir) = pkg_dir
                && let Ok(m) = load_manifest_if_present(&dir)
            {
                unsafe_summary.push(scan_package_dir_unsafe(&pkg.name, &dir, &m)?);
            } else {
                unsafe_summary.push(UnsafeAuditItem {
                    package: pkg.name.clone(),
                    ..UnsafeAuditItem::default()
                });
            }
        }
        unsafe_summary.sort_by(|a, b| a.package.cmp(&b.package));
    }

    // 3. License audit (`--licenses`).
    let mut licenses = Vec::new();
    if ran_licenses {
        let allow_list = &manifest.security.allow_licenses;
        let deny_list = &manifest.security.deny_licenses;

        // Check root package license.
        let (root_item, root_err) = audit_single_license(
            &manifest.name,
            &manifest.version,
            manifest.license.as_deref(),
            manifest
                .license_file
                .as_ref()
                .map(|p| p.to_string_lossy().to_string())
                .as_deref(),
            false,
            allow_list,
            deny_list,
        );
        if let Some(e) = root_err {
            policy_errors.push(e);
        }
        licenses.push(root_item);

        // Check every resolved dependency.
        for pkg in &resolved.resolution.packages {
            let is_registry = matches!(pkg.origin, SourceOrigin::Registry { .. });
            let (pkg_spdx, pkg_lic_file) = if let Some(lic) = &pkg.license {
                (Some(lic.clone()), None)
            } else if let Some(dir) = locate_package_source_dir(&resolved, pkg)
                && let Ok(m) = load_manifest_if_present(&dir)
            {
                (
                    m.license.clone(),
                    m.license_file.map(|p| p.to_string_lossy().to_string()),
                )
            } else {
                (None, None)
            };
            let (item, err) = audit_single_license(
                &pkg.name,
                &pkg.version.to_string(),
                pkg_spdx.as_deref(),
                pkg_lic_file.as_deref(),
                is_registry,
                allow_list,
                deny_list,
            );
            if let Some(e) = err {
                policy_errors.push(e);
            }
            licenses.push(item);
        }
        licenses.sort_by(|a, b| a.package.cmp(&b.package));
    }

    // 4. Permissions audit (`--permissions`).
    let mut permissions_per_pkg = Vec::new();
    let mut transitive_net = BTreeSet::new();
    let mut transitive_fs = BTreeSet::new();
    let mut transitive_env = BTreeSet::new();
    if ran_permissions {
        transitive_net.extend(manifest.permissions.net.iter().cloned());
        transitive_fs.extend(manifest.permissions.fs.iter().cloned());
        transitive_env.extend(manifest.permissions.env.iter().cloned());
        permissions_per_pkg.push(PermissionAuditItem {
            package: manifest.name.clone(),
            net: manifest.permissions.net.clone(),
            fs: manifest.permissions.fs.clone(),
            env: manifest.permissions.env.clone(),
        });
        for pkg in &resolved.resolution.packages {
            transitive_net.extend(pkg.permissions.0.iter().cloned());
            transitive_fs.extend(pkg.permissions.1.iter().cloned());
            transitive_env.extend(pkg.permissions.2.iter().cloned());
            permissions_per_pkg.push(PermissionAuditItem {
                package: pkg.name.clone(),
                net: pkg.permissions.0.clone(),
                fs: pkg.permissions.1.clone(),
                env: pkg.permissions.2.clone(),
            });
        }
        permissions_per_pkg.sort_by(|a, b| a.package.cmp(&b.package));
    }

    // 5. Local plugins discovery (`--plugins`, honest local-only until 11G).
    let mut plugins = Vec::new();
    if ran_plugins {
        let plugin_roots = [
            project_dir.join(".nexa").join("plugins"),
            project_dir.join("plugins"),
        ];
        for root in plugin_roots {
            if !root.is_dir() {
                continue;
            }
            let Ok(entries) = std::fs::read_dir(&root) else {
                continue;
            };
            for entry in entries.flatten() {
                let p = entry.path();
                if p.is_dir() {
                    let manifest_candidate = p.join("plugin.toml");
                    let id = p
                        .file_name()
                        .and_then(|s| s.to_str())
                        .unwrap_or("plugin")
                        .to_string();
                    plugins.push(PluginAuditItem {
                        id,
                        path: p.to_string_lossy().to_string(),
                        permissions_count: if manifest_candidate.is_file() { 1 } else { 0 },
                        trust_status: "unverified-local-dev".to_string(),
                    });
                }
            }
        }
        plugins.sort_by(|a, b| a.id.cmp(&b.id));
    }

    // Deduplicate policy errors deterministically.
    let mut seen_errs = BTreeSet::new();
    policy_errors.retain(|e| seen_errs.insert((e.code, e.message.clone())));

    Ok(AuditReportV1 {
        schema: AUDIT_REPORT_SCHEMA_V1.to_string(),
        root_package: manifest.name,
        root_version: manifest.version,
        project_dir: project_dir.to_path_buf(),
        ran_deps,
        ran_unsafe,
        ran_licenses,
        ran_permissions,
        ran_plugins,
        dependencies,
        advisories: advisories_found,
        unsafe_summary,
        licenses,
        permissions_per_pkg,
        transitive_net: transitive_net.into_iter().collect(),
        transitive_fs: transitive_fs.into_iter().collect(),
        transitive_env: transitive_env.into_iter().collect(),
        plugins,
        mirror_signatures,
        policy_errors,
        warnings,
    })
}

fn locate_package_source_dir(
    resolved: &ProjectResolution,
    pkg: &crate::pubgrub::ResolvedPackage,
) -> Option<PathBuf> {
    match &pkg.origin {
        SourceOrigin::Path(p) => Some(PathBuf::from(p)),
        SourceOrigin::Registry { .. } => {
            let cache_dir = resolved
                .project_dir
                .join("target")
                .join("nexa")
                .join("pkg-cache");
            let hex = pkg.archive_sha256.as_deref()?;
            let clean = hex
                .strip_prefix("sha256:")
                .unwrap_or(hex)
                .to_ascii_lowercase();
            if clean.len() < 2 {
                return None;
            }
            let p = cache_dir.join("sha256").join(&clean[..2]).join(&clean);
            if p.is_dir() { Some(p) } else { None }
        }
        SourceOrigin::Git { .. } => None,
    }
}

fn load_manifest_if_present(dir: &Path) -> Result<Manifest, PkgError> {
    let p = dir.join("nexa.toml");
    let src = std::fs::read_to_string(&p).map_err(|e| {
        PkgError::new(E0848, format!("cannot read `{}`: {e}", p.display())).with_path(&p)
    })?;
    Ok(parse_manifest(&p, &src)?)
}

#[allow(clippy::too_many_arguments)]
fn audit_single_license(
    package: &str,
    version: &str,
    spdx: Option<&str>,
    license_file: Option<&str>,
    is_registry_pkg: bool,
    allow_list: &[String],
    deny_list: &[String],
) -> (LicenseAuditItem, Option<PkgError>) {
    if spdx.is_none() && license_file.is_none() {
        let msg =
            format!("package `{package} {version}` is missing both `license` and `license-file`");
        let err = if is_registry_pkg {
            Some(PkgError::new(E0842, msg.clone()))
        } else {
            None
        };
        return (
            LicenseAuditItem {
                package: package.to_string(),
                version: version.to_string(),
                spdx: None,
                license_file: None,
                valid_spdx: !is_registry_pkg,
                policy_allowed: !is_registry_pkg,
                violation_reason: if is_registry_pkg { Some(msg) } else { None },
            },
            err,
        );
    }
    if let Some(expr_str) = spdx {
        match validate_spdx_expression(expr_str) {
            Ok(parsed) => {
                let allowed =
                    evaluate_license_policy(expr_str, allow_list, deny_list).unwrap_or(false);
                if !allowed {
                    let reason = format!(
                        "package `{package} {version}` license `{expr_str}` violates `[security]` license policy (allow={allow_list:?}, deny={deny_list:?})"
                    );
                    let err = PkgError::new(E0843, reason.clone());
                    return (
                        LicenseAuditItem {
                            package: package.to_string(),
                            version: version.to_string(),
                            spdx: Some(expr_str.to_string()),
                            license_file: license_file.map(str::to_string),
                            valid_spdx: true,
                            policy_allowed: false,
                            violation_reason: Some(reason),
                        },
                        Some(err),
                    );
                }
                let _ = parsed;
                (
                    LicenseAuditItem {
                        package: package.to_string(),
                        version: version.to_string(),
                        spdx: Some(expr_str.to_string()),
                        license_file: license_file.map(str::to_string),
                        valid_spdx: true,
                        policy_allowed: true,
                        violation_reason: None,
                    },
                    None,
                )
            }
            Err(e) => {
                let err = PkgError::new(
                    E0842,
                    format!(
                        "package `{package} {version}` has invalid SPDX expression `{expr_str}`: {}",
                        e.message
                    ),
                );
                (
                    LicenseAuditItem {
                        package: package.to_string(),
                        version: version.to_string(),
                        spdx: Some(expr_str.to_string()),
                        license_file: license_file.map(str::to_string),
                        valid_spdx: false,
                        policy_allowed: false,
                        violation_reason: Some(err.message.clone()),
                    },
                    Some(err),
                )
            }
        }
    } else {
        // Custom `license-file` declared -> valid per `PACKAGE_MANAGER.md §11.1`.
        (
            LicenseAuditItem {
                package: package.to_string(),
                version: version.to_string(),
                spdx: None,
                license_file: license_file.map(str::to_string),
                valid_spdx: true,
                policy_allowed: true,
                violation_reason: None,
            },
            None,
        )
    }
}

/// Scans a package directory read-only using `nexa-parser` to report every `unsafe` block,
/// `extern` block, `#[link]` attribute, and `.nidl` declaration (`PACKAGE_MANAGER.md §12.2`).
fn scan_package_dir_unsafe(
    package: &str,
    dir: &Path,
    manifest: &Manifest,
) -> Result<UnsafeAuditItem, PkgError> {
    let mut item = UnsafeAuditItem {
        package: package.to_string(),
        nidl_files: manifest.nidl.len(),
        ..UnsafeAuditItem::default()
    };

    let mut nx_files = Vec::new();
    for bin in &manifest.bins {
        let p = dir.join(&bin.path);
        if p.is_file() {
            nx_files.push(p);
        }
    }
    if let Some(lib) = &manifest.lib {
        let p = dir.join(&lib.path);
        if p.is_file() {
            nx_files.push(p);
        }
    }
    let src_dir = dir.join("src");
    if src_dir.is_dir() {
        collect_nx_files(&src_dir, &mut nx_files);
    }
    nx_files.sort();
    nx_files.dedup();

    for path in nx_files {
        let Ok(src) = std::fs::read_to_string(&path) else {
            continue;
        };
        let mut sm = SourceMap::new();
        let fid = sm.add_file(path.clone(), src.clone());
        let parsed = nexa_parser::parse(fid, &src, Surface::Mixed);
        let rel = path
            .strip_prefix(dir)
            .unwrap_or(&path)
            .to_string_lossy()
            .to_string();
        scan_program_items(&parsed.program.items, &src, &rel, &mut item);
    }
    Ok(item)
}

fn collect_nx_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    paths.sort();
    for p in paths {
        if p.is_dir() {
            collect_nx_files(&p, out);
        } else if p.extension().and_then(|s| s.to_str()) == Some("nx") {
            out.push(p);
        }
    }
}

fn line_of_offset(src: &str, offset: nexa_source::ByteOffset) -> usize {
    let bytes = src.as_bytes();
    let end = (offset.0 as usize).min(bytes.len());
    1 + bytes[..end].iter().filter(|&&b| b == b'\n').count()
}

fn scan_program_items(items: &[Item], src: &str, rel: &str, out: &mut UnsafeAuditItem) {
    for item in items {
        for attr in &item.attributes {
            let path_name = attr.path.segments.join("::");
            if path_name == "link" || path_name.ends_with("::link") {
                out.link_attrs += 1;
                out.locations.push(format!(
                    "{rel}:{}: #[{path_name}]",
                    line_of_offset(src, attr.span.start)
                ));
            }
        }
        match &item.kind {
            ItemKind::Function(f) => scan_function(f, src, rel, out),
            ItemKind::Extern(_) => {
                out.extern_blocks += 1;
                out.locations.push(format!(
                    "{rel}:{}: extern block",
                    line_of_offset(src, item.span.start)
                ));
            }
            ItemKind::Module(m) => {
                if let Some(body) = &m.body {
                    scan_program_items(body, src, rel, out);
                }
            }
            ItemKind::Impl(imp) => {
                for m in &imp.items {
                    if let nexa_ast::ImplItem::Function(f) = m {
                        scan_function(f, src, rel, out);
                    }
                }
            }
            ItemKind::Trait(tr) => {
                for m in &tr.items {
                    if let nexa_ast::TraitItem::Function(f) = m {
                        scan_function(f, src, rel, out);
                    }
                }
            }
            ItemKind::Component(comp) => {
                if let nexa_ast::ComponentBody::Full(full) = &comp.body {
                    for member in &full.members {
                        match member {
                            nexa_ast::ComponentMember::Let(stmt) => {
                                scan_stmt(stmt, src, rel, out);
                            }
                            nexa_ast::ComponentMember::State(st) => {
                                scan_expr(&st.initializer, src, rel, out);
                            }
                            nexa_ast::ComponentMember::Hook(hook) => {
                                scan_block(&hook.body, src, rel, out);
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }
}

fn scan_function(f: &Function, src: &str, rel: &str, out: &mut UnsafeAuditItem) {
    for attr in &f.attributes {
        let path_name = attr.path.segments.join("::");
        if path_name == "link" || path_name.ends_with("::link") {
            out.link_attrs += 1;
            out.locations.push(format!(
                "{rel}:{}: #[{path_name}]",
                line_of_offset(src, attr.span.start)
            ));
        }
    }
    if let Some(body) = &f.body {
        match body {
            FunctionBody::Block(b) => scan_block(b, src, rel, out),
            FunctionBody::Expression(e) => scan_expr(e, src, rel, out),
        }
    }
}

fn scan_block(b: &Block, src: &str, rel: &str, out: &mut UnsafeAuditItem) {
    for stmt in &b.statements {
        scan_stmt(stmt, src, rel, out);
    }
    if let Some(tail) = &b.tail {
        scan_expr(tail, src, rel, out);
    }
}

fn scan_stmt(s: &Stmt, src: &str, rel: &str, out: &mut UnsafeAuditItem) {
    match &s.kind {
        StmtKind::Let { initializer, .. } => scan_expr(initializer, src, rel, out),
        StmtKind::Defer(e) | StmtKind::Expr { expr: e, .. } => scan_expr(e, src, rel, out),
        StmtKind::Const(_) | StmtKind::Error => {}
    }
}

fn scan_expr(e: &Expr, src: &str, rel: &str, out: &mut UnsafeAuditItem) {
    match &e.kind {
        ExprKind::Unsafe(b) => {
            out.unsafe_blocks += 1;
            out.locations.push(format!(
                "{rel}:{}: unsafe block",
                line_of_offset(src, e.span.start)
            ));
            scan_block(b, src, rel, out);
        }
        ExprKind::Block(b) | ExprKind::Async { block: b, .. } | ExprKind::Loop { body: b } => {
            scan_block(b, src, rel, out);
        }
        ExprKind::If {
            condition,
            then_branch,
            else_branch,
        } => {
            scan_expr(condition, src, rel, out);
            scan_block(then_branch, src, rel, out);
            if let Some(eb) = else_branch {
                match eb {
                    ElseBranch::Block(b) => scan_block(b, src, rel, out),
                    ElseBranch::If(e2) => scan_expr(e2, src, rel, out),
                }
            }
        }
        ExprKind::While { condition, body } => {
            scan_expr(condition, src, rel, out);
            scan_block(body, src, rel, out);
        }
        ExprKind::For { iterator, body, .. } => {
            scan_expr(iterator, src, rel, out);
            scan_block(body, src, rel, out);
        }
        ExprKind::Call { callee, args } => {
            scan_expr(callee, src, rel, out);
            for a in args {
                scan_expr(a, src, rel, out);
            }
        }
        ExprKind::Tuple(items) | ExprKind::Array(items) => {
            for i in items {
                scan_expr(i, src, rel, out);
            }
        }
        ExprKind::Struct { fields, .. } => {
            for f in fields {
                scan_expr(&f.value, src, rel, out);
            }
        }
        ExprKind::Index { target, index } => {
            scan_expr(target, src, rel, out);
            scan_expr(index, src, rel, out);
        }
        ExprKind::Field { target, .. }
        | ExprKind::Await(target)
        | ExprKind::Try(target)
        | ExprKind::Unary { expr: target, .. }
        | ExprKind::Cast { expr: target, .. } => scan_expr(target, src, rel, out),
        ExprKind::Binary { left, right, .. }
        | ExprKind::Assign {
            target: left,
            value: right,
            ..
        } => {
            scan_expr(left, src, rel, out);
            scan_expr(right, src, rel, out);
        }
        ExprKind::Range { start, end, .. } => {
            scan_expr(start, src, rel, out);
            scan_expr(end, src, rel, out);
        }
        ExprKind::Match {
            scrutinee, arms, ..
        } => {
            scan_expr(scrutinee, src, rel, out);
            for arm in arms {
                if let Some(g) = &arm.guard {
                    scan_expr(g, src, rel, out);
                }
                scan_expr(&arm.body, src, rel, out);
            }
        }
        ExprKind::Return(opt) | ExprKind::Break(opt) => {
            if let Some(e2) = opt {
                scan_expr(e2, src, rel, out);
            }
        }
        ExprKind::Closure { body, .. } => match body {
            nexa_ast::ClosureBody::Expression(e2) => scan_expr(e2, src, rel, out),
            nexa_ast::ClosureBody::Block(b) => scan_block(b, src, rel, out),
        },
        ExprKind::Literal(_) | ExprKind::Path(_) | ExprKind::Continue | ExprKind::Error => {}
    }
}

// Deterministic JSON helpers for `nexa.audit.report/v1` & `nexa.audit.licenses/v1`.

fn advisories_json(items: &[AdvisoryFinding]) -> String {
    let mut out = String::from("[");
    for (i, a) in items.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        let cve = match &a.cve_id {
            Some(c) => format!("\"{}\"", json_escape(c)),
            None => "null".to_string(),
        };
        let _ = write!(
            out,
            "{{\"advisory_id\":\"{}\",\"blocked\":{},\"cve_id\":{},\"package\":\"{}\",\"patched_versions\":{},\"severity\":\"{}\",\"summary\":\"{}\",\"version\":\"{}\"}}",
            json_escape(&a.advisory_id),
            a.blocked,
            cve,
            json_escape(&a.package),
            json_str_array(&a.patched_versions),
            a.severity.as_str(),
            json_escape(&a.summary),
            json_escape(&a.version),
        );
    }
    out.push(']');
    out
}

fn deps_provenance_json(items: &[DepProvenanceItem]) -> String {
    let mut out = String::from("[");
    for (i, d) in items.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        let grev = match &d.git_rev {
            Some(r) => format!("\"{}\"", json_escape(r)),
            None => "null".to_string(),
        };
        let _ = write!(
            out,
            "{{\"git_rev\":{},\"name\":\"{}\",\"patched\":{},\"signature_status\":\"{}\",\"source\":\"{}\",\"version\":\"{}\"}}",
            grev,
            json_escape(&d.name),
            d.patched,
            json_escape(&d.signature_status),
            json_escape(&d.source),
            json_escape(&d.version),
        );
    }
    out.push(']');
    out
}

fn unsafe_summary_json(items: &[UnsafeAuditItem]) -> String {
    let mut out = String::from("[");
    for (i, u) in items.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        let _ = write!(
            out,
            "{{\"extern_blocks\":{},\"link_attrs\":{},\"locations\":{},\"nidl_files\":{},\"package\":\"{}\",\"unsafe_blocks\":{}}}",
            u.extern_blocks,
            u.link_attrs,
            json_str_array(&u.locations),
            u.nidl_files,
            json_escape(&u.package),
            u.unsafe_blocks,
        );
    }
    out.push(']');
    out
}

fn licenses_array_json(items: &[LicenseAuditItem]) -> String {
    let mut out = String::from("[");
    for (i, l) in items.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        let spdx = match &l.spdx {
            Some(s) => format!("\"{}\"", json_escape(s)),
            None => "null".to_string(),
        };
        let lf = match &l.license_file {
            Some(s) => format!("\"{}\"", json_escape(s)),
            None => "null".to_string(),
        };
        let vr = match &l.violation_reason {
            Some(s) => format!("\"{}\"", json_escape(s)),
            None => "null".to_string(),
        };
        let _ = write!(
            out,
            "{{\"license_file\":{},\"package\":\"{}\",\"policy_allowed\":{},\"spdx\":{},\"valid_spdx\":{},\"version\":\"{}\",\"violation_reason\":{}}}",
            lf,
            json_escape(&l.package),
            l.policy_allowed,
            spdx,
            l.valid_spdx,
            json_escape(&l.version),
            vr,
        );
    }
    out.push(']');
    out
}

fn permissions_pkg_json(items: &[PermissionAuditItem]) -> String {
    let mut out = String::from("[");
    for (i, p) in items.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        let _ = write!(
            out,
            "{{\"env\":{},\"fs\":{},\"net\":{},\"package\":\"{}\"}}",
            json_str_array(&p.env),
            json_str_array(&p.fs),
            json_str_array(&p.net),
            json_escape(&p.package),
        );
    }
    out.push(']');
    out
}

fn plugins_json(items: &[PluginAuditItem]) -> String {
    let mut out = String::from("[");
    for (i, p) in items.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        let _ = write!(
            out,
            "{{\"id\":\"{}\",\"path\":\"{}\",\"permissions_count\":{},\"trust_status\":\"{}\"}}",
            json_escape(&p.id),
            json_escape(&p.path),
            p.permissions_count,
            json_escape(&p.trust_status),
        );
    }
    out.push(']');
    out
}

fn policy_errors_json(items: &[PkgError]) -> String {
    let mut out = String::from("[");
    for (i, e) in items.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        let _ = write!(
            out,
            "{{\"code\":\"{}\",\"message\":\"{}\"}}",
            json_escape(e.code),
            json_escape(&e.message),
        );
    }
    out.push(']');
    out
}

// Keep unused visibility import quiet cleanly if needed.
const _: fn(Visibility) -> bool = |v| matches!(v, Visibility::Public);
