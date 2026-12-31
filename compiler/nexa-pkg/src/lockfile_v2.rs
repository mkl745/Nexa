//! Lockfile v2 resolution, `--locked`/`--offline`/`--frozen` enforcement,
//! `fetch`, and `update` orchestration (`PACKAGE_MANAGER.md §6–9`, `ADR-0044`).

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use nexa_build::{
    BuildError, Dependency, LOCKFILE_VERSION_V1, LOCKFILE_VERSION_V2, LockedPackage, Lockfile,
    Manifest, parse_manifest, read_lockfile, write_lockfile_atomic,
};

use crate::cfg::{TargetContext, parse_cfg_expr};
use crate::codes::{E0816, E0835, E0837, E0848, PkgDiagnostic, PkgError};
use crate::pubgrub::{
    CandidateDep, CandidateVersion, PatchRule, ResolutionResult, ResolvedPackage, SolverOptions,
    SourceOrigin, VersionSelection, parse_publish_age_duration, solve_pubgrub,
};
use crate::registry::{LocalFileMirror, RegistryDepEntry, RegistryEntryV1, TrustPolicy};
use crate::semver::{Version, VersionReq};

/// Default package version used for local path packages that omit a version.
fn default_local_version() -> Version {
    Version::new(0, 1, 0)
}

/// Common options for `resolve_project`, `fetch_project`, and `update_project`.
#[derive(Clone, Debug)]
pub struct ResolveProjectOptions {
    /// Explicit target triple (defaults to host triple).
    pub target_triple: Option<String>,
    /// CLI `--registry alias=file://...` overrides (merged on top of manifest `[registries]`).
    pub registry_overrides: BTreeMap<String, String>,
    /// `--locked`: fail closed (`E0816`) if `nexa.lock` is missing or would change.
    pub locked: bool,
    /// `--offline`: forbid network / non-local sources (`E0835`).
    pub offline: bool,
    /// `--frozen`: implies both `--locked` and `--offline`.
    pub frozen: bool,
    /// `--minimal-versions`: select lowest compatible versions.
    pub minimal_versions: bool,
    /// `--allow-recent`: override `min-publish-age` cooldown.
    pub allow_recent: bool,
    /// `--deny-yanked`: reject even previously locked yanked versions.
    pub deny_yanked: bool,
    /// Active explicit root features.
    pub root_features: BTreeSet<String>,
    /// Current UTC epoch seconds (`0` disables publish-age check unless configured explicitly).
    pub now_epoch: u64,
    /// Trust policy for verifying local `file://` mirrors.
    pub trust_policy: TrustPolicy,
    /// Package cache directory (defaults to `<project_dir>/target/nexa/pkg-cache`).
    pub pkg_cache_dir: Option<PathBuf>,
    /// Optional advisory-filtered vulnerable pins to force off yanked/vulnerable versions.
    pub vulnerable_pins: BTreeSet<(String, String)>,
}

impl Default for ResolveProjectOptions {
    fn default() -> Self {
        Self {
            target_triple: None,
            registry_overrides: BTreeMap::new(),
            locked: false,
            offline: false,
            frozen: false,
            minimal_versions: false,
            allow_recent: false,
            deny_yanked: false,
            root_features: BTreeSet::new(),
            now_epoch: 0,
            trust_policy: TrustPolicy {
                require_signatures: false,
                allow_unsigned_local_dev: true,
                ..TrustPolicy::default()
            },
            pkg_cache_dir: None,
            vulnerable_pins: BTreeSet::new(),
        }
    }
}

impl ResolveProjectOptions {
    /// Effective `--locked` flag (`self.locked || self.frozen`).
    #[must_use]
    pub const fn effective_locked(&self) -> bool {
        self.locked || self.frozen
    }

    /// Effective `--offline` flag (`self.offline || self.frozen`).
    #[must_use]
    pub const fn effective_offline(&self) -> bool {
        self.offline || self.frozen
    }
}

/// Result of resolving a project against local path deps & local `file://` mirrors.
#[derive(Clone, Debug)]
pub struct ProjectResolution {
    /// Parsed project manifest.
    pub manifest: Manifest,
    /// Project root directory (parent of `nexa.toml`).
    pub project_dir: PathBuf,
    /// Optional existing lockfile loaded from `nexa.lock` (v1 or v2).
    pub existing_lockfile: Option<Lockfile>,
    /// Newly resolved PubGrub result.
    pub resolution: ResolutionResult,
    /// Constructed canonical `nexa.lock` v2 representation.
    pub lockfile_v2: Lockfile,
    /// Whether `lockfile_v2` differs from `existing_lockfile`.
    pub lockfile_changed: bool,
    /// Opened & verified local mirrors used during resolution (ordered by alias).
    pub mirrors: Vec<LocalFileMirror>,
    /// Non-fatal diagnostics (e.g. `W0844` deprecation warnings).
    pub warnings: Vec<PkgDiagnostic>,
}

fn convert_build_err(e: BuildError) -> PkgError {
    let mut err = PkgError::new(e.code, e.message);
    if let Some(p) = e.path {
        err = err.with_path(p);
    }
    err
}

/// Builds a `TargetContext` from optional `target_triple`, `root_features`, and `manifest`.
fn build_target_context(manifest: &Manifest, options: &ResolveProjectOptions) -> TargetContext {
    let mut active_features = options.root_features.clone();
    if manifest.features.contains_key("default") && options.root_features.is_empty() {
        active_features.insert("default".to_string());
    }
    match &options.target_triple {
        Some(triple) => TargetContext::from_triple(triple, active_features),
        None => {
            let mut ctx = TargetContext::host_default();
            ctx.features = active_features;
            ctx
        }
    }
}

type OpenedMirrors = (
    BTreeMap<String, LocalFileMirror>,
    Vec<LocalFileMirror>,
    Vec<PkgDiagnostic>,
);

/// Opens configured local `file://` mirrors from manifest `[registries]` and CLI overrides.
fn open_configured_mirrors(
    manifest: &Manifest,
    project_dir: &Path,
    options: &ResolveProjectOptions,
) -> Result<OpenedMirrors, PkgError> {
    let mut registry_map = manifest.registries.clone();
    for (k, v) in &options.registry_overrides {
        registry_map.insert(k.clone(), v.clone());
    }
    let offline = options.effective_offline();
    let mut mirrors_by_alias = BTreeMap::new();
    let mut opened_mirrors = Vec::new();
    let mut warnings = Vec::new();
    for (alias, url) in &registry_map {
        let mut policy = options.trust_policy.clone();
        if policy.now_epoch == 0 && options.now_epoch > 0 {
            policy.now_epoch = options.now_epoch;
        }
        let mirror = LocalFileMirror::open(alias, url, project_dir, offline, &policy)?;
        if mirror.signature_status == crate::registry::SignatureStatus::UnsignedAllowed {
            warnings.push(PkgDiagnostic::warning(
                crate::codes::W0803,
                format!(
                    "local mirror `{}` ({}) is unsigned (allowed by local dev policy)",
                    mirror.alias, mirror.canonical_url
                ),
            ));
        }
        mirrors_by_alias.insert(alias.clone(), mirror.clone());
        opened_mirrors.push(mirror);
    }
    Ok((mirrors_by_alias, opened_mirrors, warnings))
}

/// Collects all root and conditional target dependencies from `manifest`.
fn collect_all_manifest_deps(
    manifest: &Manifest,
    project_dir: &Path,
    target_ctx: &TargetContext,
) -> Result<Vec<CandidateDep>, PkgError> {
    let mut root_deps = Vec::new();
    collect_manifest_deps(
        &manifest.dependencies,
        project_dir,
        target_ctx,
        &mut root_deps,
    )?;
    for (cfg_key, deps) in &manifest.target_dependencies {
        let cfg = parse_cfg_expr(cfg_key)?;
        if cfg.evaluate(target_ctx) {
            collect_manifest_deps(deps, project_dir, target_ctx, &mut root_deps)?;
        }
    }
    Ok(root_deps)
}

/// Extracts `[patch]` overrides from `manifest.patches` into PubGrub [`PatchRule`]s.
fn collect_manifest_patches(
    manifest: &Manifest,
    project_dir: &Path,
    mirrors_by_alias: &BTreeMap<String, LocalFileMirror>,
    options: &ResolveProjectOptions,
) -> Result<BTreeMap<String, PatchRule>, PkgError> {
    let mut registry_map = manifest.registries.clone();
    for (k, v) in &options.registry_overrides {
        registry_map.insert(k.clone(), v.clone());
    }
    let mut patches = BTreeMap::new();
    for (target_registry, dep_map) in &manifest.patches {
        for (pkg_name, dep) in dep_map {
            let replacement_origin = if let Some(rel_path) = &dep.path {
                let resolved = project_dir.join(rel_path);
                let canon = resolved.canonicalize().unwrap_or(resolved);
                SourceOrigin::Path(canon.to_string_lossy().to_string())
            } else if let Some(reg_spec) = &dep.registry {
                let url = mirrors_by_alias
                    .get(reg_spec)
                    .map(|m| m.canonical_url.clone())
                    .or_else(|| registry_map.get(reg_spec).cloned())
                    .unwrap_or_else(|| reg_spec.clone());
                SourceOrigin::Registry {
                    alias: reg_spec.clone(),
                    url,
                }
            } else if target_registry == "local" {
                return Err(PkgError::new(
                    E0848,
                    format!(
                        "patch for `{pkg_name}` in `[patch.{target_registry}]` must specify `path` or `registry`"
                    ),
                ));
            } else {
                let url = mirrors_by_alias
                    .get(target_registry)
                    .map(|m| m.canonical_url.clone())
                    .or_else(|| registry_map.get(target_registry).cloned())
                    .unwrap_or_else(|| target_registry.clone());
                SourceOrigin::Registry {
                    alias: target_registry.clone(),
                    url,
                }
            };
            patches.insert(
                pkg_name.clone(),
                PatchRule {
                    package: pkg_name.clone(),
                    replacement_origin,
                    pinned_version: dep.version.as_deref().and_then(|v| Version::parse(v).ok()),
                    archive_sha256: None,
                },
            );
        }
    }
    Ok(patches)
}

/// Resolves `project_dir/nexa.toml` using PubGrub, validates lockfile compatibility,
/// and enforces `--locked` (`E0816`) / `--frozen`.
///
/// # Errors
/// Returns [`PkgError`] on manifest errors, lockfile errors (`E0816`/`E0817`), trust errors (`E0840`),
/// mirror errors (`E0835`/`E0848`), identity conflicts (`E0833`), or solver conflicts (`E0834`/`E0839`/`E0120`).
#[allow(clippy::too_many_lines)]
pub fn resolve_project(
    project_dir: &Path,
    options: &ResolveProjectOptions,
) -> Result<ProjectResolution, PkgError> {
    let manifest_path = project_dir.join("nexa.toml");
    let manifest_src = std::fs::read_to_string(&manifest_path).map_err(|e| {
        PkgError::new(
            E0848,
            format!("cannot read manifest `{}`: {e}", manifest_path.display()),
        )
        .with_path(&manifest_path)
    })?;
    let manifest = parse_manifest(&manifest_path, &manifest_src).map_err(convert_build_err)?;

    let lock_path = project_dir.join("nexa.lock");
    let existing_lockfile = if lock_path.is_file() {
        Some(read_lockfile(&lock_path).map_err(convert_build_err)?)
    } else {
        None
    };

    if options.effective_locked() && existing_lockfile.is_none() {
        return Err(PkgError::new(
            E0816,
            format!(
                "`--locked`/`--frozen` requires an existing `nexa.lock` at `{}`",
                lock_path.display()
            ),
        )
        .with_path(&lock_path));
    }

    let target_ctx = build_target_context(&manifest, options);
    let (mirrors_by_alias, opened_mirrors, mut warnings) =
        open_configured_mirrors(&manifest, project_dir, options)?;

    let mut locked_pins: BTreeMap<String, Version> = BTreeMap::new();
    if let Some(lf) = &existing_lockfile {
        for pkg in &lf.packages {
            if let Ok(v) = Version::parse(&pkg.version) {
                locked_pins.insert(pkg.name.clone(), v);
            }
        }
    }

    let root_deps = collect_all_manifest_deps(&manifest, project_dir, &target_ctx)?;

    let mut candidates_by_pkg: BTreeMap<String, Vec<CandidateVersion>> = BTreeMap::new();
    let mut visited_paths: BTreeSet<PathBuf> = BTreeSet::new();
    load_local_path_candidates(
        &manifest_path,
        project_dir,
        &root_deps,
        &mut candidates_by_pkg,
        &mut visited_paths,
        0,
    )?;
    query_mirrors_transitively(&root_deps, &mirrors_by_alias, &mut candidates_by_pkg)?;

    let patches = collect_manifest_patches(&manifest, project_dir, &mirrors_by_alias, options)?;

    let min_publish_age_secs = match &manifest.security.min_publish_age {
        Some(raw) => parse_publish_age_duration(raw)?,
        None => 0,
    };

    let solver_opts = SolverOptions {
        target_ctx,
        selection: if options.minimal_versions {
            VersionSelection::MinimalVersions
        } else {
            VersionSelection::LatestCompatible
        },
        min_publish_age_secs,
        now_epoch: options.now_epoch,
        allow_recent: options.allow_recent,
        deny_yanked: options.deny_yanked,
        locked_pins,
        vulnerable_pins: options.vulnerable_pins.clone(),
        compiler_version: Version::parse("0.1.0").ok(),
        ..SolverOptions::default()
    };

    let resolution = solve_pubgrub(
        &manifest.name,
        &root_deps,
        &candidates_by_pkg,
        &patches,
        &solver_opts,
    )?;
    warnings.extend(resolution.warnings.clone());

    let lockfile_v2 = build_lockfile_v2(&manifest, &resolution.packages);
    let lockfile_changed = match &existing_lockfile {
        None => true,
        Some(existing) => !lockfiles_equivalent(existing, &lockfile_v2),
    };

    let direct_dep_drift = if options.effective_locked()
        && let Some(lf) = &existing_lockfile
    {
        let locked_names: BTreeSet<&str> = lf.packages.iter().map(|p| p.name.as_str()).collect();
        // PD-13: optional dependencies are part of the locked graph, so they
        // participate in `--locked` drift detection as well.
        let root_dep_names: BTreeSet<&str> = root_deps.iter().map(|d| d.package.as_str()).collect();
        let locked_direct: BTreeSet<&str> = lf
            .packages
            .iter()
            .filter(|p| p.source.starts_with("root+"))
            .flat_map(|p| p.dependencies.iter().map(String::as_str))
            .collect();
        !root_dep_names.iter().all(|n| locked_names.contains(n))
            || (!locked_direct.is_empty() && locked_direct != root_dep_names)
    } else {
        false
    };

    if options.effective_locked() && (lockfile_changed || direct_dep_drift) {
        return Err(PkgError::new(
            E0816,
            "`--locked`/`--frozen` rejected lockfile drift: `nexa.lock` does not match resolved dependency graph (run `nexa update` or `nexa fetch` without `--locked` to refresh)",
        )
        .with_path(&lock_path));
    }

    Ok(ProjectResolution {
        manifest,
        project_dir: project_dir.to_path_buf(),
        existing_lockfile,
        resolution,
        lockfile_v2,
        lockfile_changed,
        mirrors: opened_mirrors,
        warnings,
    })
}

/// Converts resolved packages into a deterministic `nexa.lock` v2 (`version = 2`).
#[must_use]
pub fn build_lockfile_v2(manifest: &Manifest, packages: &[ResolvedPackage]) -> Lockfile {
    let mut locked_packages = Vec::with_capacity(packages.len());
    // PD-13 (`OQ-PKG-02`, resolved 2026-12-26): the root package's locked
    // dependency edges include **optional** dependencies, so the lockfile is
    // byte-identical no matter which features a build enables (Cargo model).
    let mut direct_deps: Vec<String> = manifest
        .dependencies
        .values()
        .map(|d| d.package_name().to_string())
        .collect();
    direct_deps.sort();
    direct_deps.dedup();
    let root_digest = std::fs::read(&manifest.manifest_path)
        .map(|b| crate::registry::sha256_prefixed(&b))
        .unwrap_or_else(|_| crate::registry::sha256_prefixed(manifest.name.as_bytes()));
    locked_packages.push(LockedPackage {
        name: manifest.name.clone(),
        version: manifest.version.clone(),
        source: "path+.".to_string(),
        digest: root_digest,
        dependencies: direct_deps,
        registry_url: None,
        checksum: None,
        features: Vec::new(),
        provenance_sigstore_sha256: None,
    });
    for p in packages {
        let source = p.origin.lockfile_source();
        let (registry_url, checksum, provenance_sigstore_sha256) = match &p.origin {
            SourceOrigin::Registry { url, .. } => (
                Some(url.clone()),
                p.archive_sha256.as_ref().map(|h| {
                    if h.starts_with("sha256:") {
                        h.clone()
                    } else {
                        format!("sha256:{h}")
                    }
                }),
                p.sigstore_sha256.clone(),
            ),
            SourceOrigin::Git { rev, .. } => (None, Some(format!("git:{rev}")), None),
            SourceOrigin::Path(_) => (None, None, None),
        };
        let digest = checksum.clone().unwrap_or_else(|| {
            if let SourceOrigin::Git { rev, .. } = &p.origin {
                format!("git:{rev}")
            } else {
                format!("path+{}", p.name)
            }
        });
        locked_packages.push(LockedPackage {
            name: p.name.clone(),
            version: p.version.to_string(),
            source,
            digest,
            dependencies: p.dependencies.clone(),
            registry_url,
            checksum,
            features: p.features.iter().cloned().collect(),
            provenance_sigstore_sha256,
        });
    }
    locked_packages.sort_by(|a, b| {
        (a.name.as_str(), a.version.as_str(), a.source.as_str()).cmp(&(
            b.name.as_str(),
            b.version.as_str(),
            b.source.as_str(),
        ))
    });
    Lockfile {
        version: LOCKFILE_VERSION_V2,
        nexa_version: Some("0.1.0".to_string()),
        packages: locked_packages,
    }
}

/// Checks whether an existing lockfile (v1 or v2) is semantically equivalent to `expected_v2`.
#[must_use]
pub fn lockfiles_equivalent(existing: &Lockfile, expected_v2: &Lockfile) -> bool {
    if existing.version == LOCKFILE_VERSION_V1 || existing.version != LOCKFILE_VERSION_V2 {
        return false;
    }
    if existing.packages.len() != expected_v2.packages.len() {
        return false;
    }
    let mut a = existing.packages.clone();
    let mut b = expected_v2.packages.clone();
    a.sort_by(|x, y| (&x.name, &x.version, &x.source).cmp(&(&y.name, &y.version, &y.source)));
    b.sort_by(|x, y| (&x.name, &x.version, &x.source).cmp(&(&y.name, &y.version, &y.source)));
    a.iter().zip(b.iter()).all(|(x, y)| {
        x.name == y.name
            && x.version == y.version
            && x.source == y.source
            && x.registry_url == y.registry_url
            && x.checksum == y.checksum
            && x.features == y.features
            && x.dependencies == y.dependencies
            && x.provenance_sigstore_sha256 == y.provenance_sigstore_sha256
            && (x.digest.is_empty() || y.digest.is_empty() || x.digest == y.digest)
    })
}

/// Result of `nexa fetch`.
#[derive(Clone, Debug)]
pub struct FetchReport {
    /// Resolved project data.
    pub project: ProjectResolution,
    /// Extracted / verified package cache directories (`pkg@ver -> cache_dir`).
    pub fetched_packages: Vec<(String, PathBuf)>,
    /// Whether `nexa.lock` was atomically written or updated.
    pub lockfile_written: bool,
    /// Package cache root directory.
    pub cache_dir: PathBuf,
}

impl FetchReport {
    /// Serializes `nexa fetch` output to deterministic `nexa.pkg.fetch/v1` JSON.
    #[must_use]
    pub fn to_json(&self) -> String {
        let mut out = format!(
            "{{\"cache_dir\":\"{}\",\"fetched_count\":{},\"lockfile_written\":{},\"packages\":[",
            crate::registry::json_escape(&self.cache_dir.to_string_lossy()),
            self.fetched_packages.len(),
            self.lockfile_written,
        );
        for (i, (pkg, dir)) in self.fetched_packages.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            let _ = std::fmt::Write::write_fmt(
                &mut out,
                format_args!(
                    "{{\"id\":\"{}\",\"path\":\"{}\"}}",
                    crate::registry::json_escape(pkg),
                    crate::registry::json_escape(&dir.to_string_lossy()),
                ),
            );
        }
        let _ = std::fmt::Write::write_fmt(
            &mut out,
            format_args!(
                "],\"root\":\"{}\",\"schema\":\"nexa.pkg.fetch/v1\"}}",
                crate::registry::json_escape(&self.project.manifest.name),
            ),
        );
        out
    }

    /// Formats a concise human-readable `nexa fetch` summary.
    #[must_use]
    pub fn format_text(&self) -> String {
        format!(
            "fetch complete for `{}`: {} registry package(s) cached in {} (lockfile_written={})\n",
            self.project.manifest.name,
            self.fetched_packages.len(),
            self.cache_dir.display(),
            self.lockfile_written,
        )
    }
}

/// Executes `nexa fetch` (`PACKAGE_MANAGER.md §7`): resolves project, enforces `--locked`/`--offline`/`--frozen`,
/// verifies SHA-256 & safely extracts all registry `.nxpkg` archives into `pkg-cache/sha256/<hh>/<digest>/`
/// with zero code execution, and writes `nexa.lock` v2 atomically (unless `--locked`/`--frozen` already verified it).
///
/// # Errors
/// Returns [`PkgError`] on resolution, integrity (`E0837`), archive safety (`E0838`), lockfile (`E0816`/`E0823`),
/// or offline errors (`E0835`).
pub fn fetch_project(
    project_dir: &Path,
    options: &ResolveProjectOptions,
) -> Result<FetchReport, PkgError> {
    let resolved = resolve_project(project_dir, options)?;
    let cache_dir = options
        .pkg_cache_dir
        .clone()
        .unwrap_or_else(|| project_dir.join("target").join("nexa").join("pkg-cache"));

    let mirrors_by_url: BTreeMap<String, &LocalFileMirror> = resolved
        .mirrors
        .iter()
        .map(|m| (m.canonical_url.clone(), m))
        .collect();

    let mut fetched_packages = Vec::new();
    let limits = crate::archive::ExtractionLimits::default();

    for pkg in &resolved.resolution.packages {
        if let SourceOrigin::Registry { url, .. } = &pkg.origin {
            let expected_sha = pkg.archive_sha256.as_deref().ok_or_else(|| {
                PkgError::new(
                    E0837,
                    format!(
                        "registry package `{} {}` missing SHA-256 digest",
                        pkg.name, pkg.version
                    ),
                )
            })?;
            let mirror = mirrors_by_url.get(url).ok_or_else(|| {
                PkgError::new(
                    E0835,
                    format!(
                        "mirror `{url}` unavailable while fetching `{} {}`",
                        pkg.name, pkg.version
                    ),
                )
            })?;
            let archive_path = mirror.archive_path_for(expected_sha)?;
            let bytes = std::fs::read(&archive_path).map_err(|e| {
                PkgError::new(
                    E0835,
                    format!("cannot read archive `{}`: {e}", archive_path.display()),
                )
                .with_path(&archive_path)
            })?;
            let lock_pin = resolved.existing_lockfile.as_ref().and_then(|lf| {
                lf.packages
                    .iter()
                    .find(|lp| lp.name == pkg.name && lp.version == pkg.version.to_string())
                    .and_then(|lp| lp.checksum.as_deref())
            });
            let extracted_dir = crate::archive::extract_nxpkg_to_cache(
                &bytes,
                expected_sha,
                lock_pin,
                &cache_dir,
                limits,
            )?;
            fetched_packages.push((format!("{}@{}", pkg.name, pkg.version), extracted_dir));
        }
    }

    let lock_path = project_dir.join("nexa.lock");
    let mut lockfile_written = false;
    if resolved.lockfile_changed && !options.effective_locked() {
        write_lockfile_atomic(&lock_path, &resolved.lockfile_v2).map_err(convert_build_err)?;
        lockfile_written = true;
    }

    Ok(FetchReport {
        project: resolved,
        fetched_packages,
        lockfile_written,
        cache_dir,
    })
}

/// Single package version or permission change item reported by `nexa update --dry-run` / `nexa update`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct UpdateChange {
    /// Package name.
    pub name: String,
    /// Previous version (None if newly added).
    pub from_version: Option<String>,
    /// New version (None if removed).
    pub to_version: Option<String>,
    /// Added/changed permissions relative to prior lockfile (if known).
    pub permission_notes: Vec<String>,
}

/// Result of `nexa update` (`PACKAGE_MANAGER.md §8`).
#[derive(Clone, Debug)]
pub struct UpdateReport {
    /// Underlying resolution result.
    pub project: ProjectResolution,
    /// Computed version changes (`name`, `from`, `to`).
    pub changes: Vec<UpdateChange>,
    /// Whether `--dry-run` was active (disk untouched).
    pub dry_run: bool,
    /// Whether `nexa.lock` was atomically updated.
    pub lockfile_written: bool,
}

impl UpdateReport {
    /// Serializes `nexa update` output to deterministic `nexa.pkg.update/v1` JSON.
    #[must_use]
    pub fn to_json(&self) -> String {
        let mut out = String::from("{\"changes\":[");
        for (i, c) in self.changes.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            let from = match &c.from_version {
                Some(v) => format!("\"{}\"", crate::registry::json_escape(v)),
                None => "null".to_string(),
            };
            let to = match &c.to_version {
                Some(v) => format!("\"{}\"", crate::registry::json_escape(v)),
                None => "null".to_string(),
            };
            let _ = std::fmt::Write::write_fmt(
                &mut out,
                format_args!(
                    "{{\"from_version\":{},\"name\":\"{}\",\"to_version\":{}}}",
                    from,
                    crate::registry::json_escape(&c.name),
                    to,
                ),
            );
        }
        let _ = std::fmt::Write::write_fmt(
            &mut out,
            format_args!(
                "],\"dry_run\":{},\"lockfile_written\":{},\"root\":\"{}\",\"schema\":\"nexa.pkg.update/v1\"}}",
                self.dry_run,
                self.lockfile_written,
                crate::registry::json_escape(&self.project.manifest.name),
            ),
        );
        out
    }

    /// Formats a concise human-readable `nexa update` summary.
    #[must_use]
    pub fn format_text(&self) -> String {
        let mut out = format!(
            "update for `{}` (dry_run={}, lockfile_written={}, changes={}):\n",
            self.project.manifest.name,
            self.dry_run,
            self.lockfile_written,
            self.changes.len()
        );
        for c in &self.changes {
            let _ = std::fmt::Write::write_fmt(
                &mut out,
                format_args!(
                    "  - {}: {} -> {}\n",
                    c.name,
                    c.from_version.as_deref().unwrap_or("<new>"),
                    c.to_version.as_deref().unwrap_or("<removed>"),
                ),
            );
        }
        out
    }
}

/// Executes `nexa update [pkg] [--dry-run] [--minimal-versions] [--allow-recent] [--deny-yanked]`.
///
/// When `target_pkg` is `Some(name)`, only that package is unlocked to advance while other packages
/// keep their locked versions if still compatible.
///
/// # Errors
/// Returns [`PkgError`] on resolution, `--locked` conflict (`E0816`), or lockfile write error (`E0823`).
pub fn update_project(
    project_dir: &Path,
    target_pkg: Option<&str>,
    dry_run: bool,
    options: &ResolveProjectOptions,
) -> Result<UpdateReport, PkgError> {
    if options.effective_locked() {
        return Err(PkgError::new(
            E0816,
            "`nexa update` cannot run with `--locked` or `--frozen`",
        ));
    }

    let lock_path = project_dir.join("nexa.lock");
    let existing_lf = if lock_path.is_file() {
        Some(read_lockfile(&lock_path).map_err(convert_build_err)?)
    } else {
        None
    };

    let resolved =
        resolve_project_forced_update(project_dir, target_pkg, options, existing_lf.as_ref())?;

    let mut old_map: BTreeMap<String, String> = BTreeMap::new();
    if let Some(lf) = &existing_lf {
        for p in &lf.packages {
            old_map.insert(p.name.clone(), p.version.clone());
        }
    }
    let mut new_map: BTreeMap<String, String> = BTreeMap::new();
    for p in &resolved.resolution.packages {
        new_map.insert(p.name.clone(), p.version.to_string());
    }

    let all_names: BTreeSet<String> = old_map.keys().chain(new_map.keys()).cloned().collect();
    let mut changes = Vec::new();
    for name in all_names {
        let old_v = old_map.get(&name).cloned();
        let new_v = new_map.get(&name).cloned();
        if old_v != new_v {
            let mut perm_notes = Vec::new();
            if let Some(rp) = resolved.resolution.packages.iter().find(|p| p.name == name) {
                if !rp.permissions.0.is_empty() {
                    perm_notes.push(format!("net:{}", rp.permissions.0.join(",")));
                }
                if !rp.permissions.1.is_empty() {
                    perm_notes.push(format!("fs:{}", rp.permissions.1.join(",")));
                }
                if !rp.permissions.2.is_empty() {
                    perm_notes.push(format!("env:{}", rp.permissions.2.join(",")));
                }
            }
            changes.push(UpdateChange {
                name,
                from_version: old_v,
                to_version: new_v,
                permission_notes: perm_notes,
            });
        }
    }

    if let Some(target) = target_pkg {
        let exists = resolved
            .resolution
            .packages
            .iter()
            .any(|p| p.name == target);
        if !exists {
            return Err(PkgError::new(
                E0848,
                format!("package `{target}` was not found in the resolved dependency graph"),
            ));
        }
    }

    let mut lockfile_written = false;
    if !dry_run && (resolved.lockfile_changed || existing_lf.is_none()) {
        write_lockfile_atomic(&lock_path, &resolved.lockfile_v2).map_err(convert_build_err)?;
        lockfile_written = true;
    }

    Ok(UpdateReport {
        project: resolved,
        changes,
        dry_run,
        lockfile_written,
    })
}

fn resolve_project_forced_update(
    project_dir: &Path,
    target_pkg: Option<&str>,
    options: &ResolveProjectOptions,
    existing_lf: Option<&Lockfile>,
) -> Result<ProjectResolution, PkgError> {
    let manifest_path = project_dir.join("nexa.toml");
    let manifest_src = std::fs::read_to_string(&manifest_path).map_err(|e| {
        PkgError::new(
            E0848,
            format!("cannot read manifest `{}`: {e}", manifest_path.display()),
        )
        .with_path(&manifest_path)
    })?;
    let manifest = parse_manifest(&manifest_path, &manifest_src).map_err(convert_build_err)?;

    let target_ctx = build_target_context(&manifest, options);
    let (mirrors_by_alias, opened_mirrors, mut warnings) =
        open_configured_mirrors(&manifest, project_dir, options)?;

    let mut locked_pins: BTreeMap<String, Version> = BTreeMap::new();
    if let (Some(target), Some(lf)) = (target_pkg, existing_lf) {
        for pkg in &lf.packages {
            if pkg.name != target
                && let Ok(v) = Version::parse(&pkg.version)
            {
                locked_pins.insert(pkg.name.clone(), v);
            }
        }
    }

    let root_deps = collect_all_manifest_deps(&manifest, project_dir, &target_ctx)?;

    let mut candidates_by_pkg: BTreeMap<String, Vec<CandidateVersion>> = BTreeMap::new();
    let mut visited_paths: BTreeSet<PathBuf> = BTreeSet::new();
    load_local_path_candidates(
        &manifest_path,
        project_dir,
        &root_deps,
        &mut candidates_by_pkg,
        &mut visited_paths,
        0,
    )?;
    query_mirrors_transitively(&root_deps, &mirrors_by_alias, &mut candidates_by_pkg)?;

    let patches = collect_manifest_patches(&manifest, project_dir, &mirrors_by_alias, options)?;
    let min_publish_age_secs = match &manifest.security.min_publish_age {
        Some(raw) => parse_publish_age_duration(raw)?,
        None => 0,
    };

    let solver_opts = SolverOptions {
        target_ctx,
        selection: if options.minimal_versions {
            VersionSelection::MinimalVersions
        } else {
            VersionSelection::LatestCompatible
        },
        min_publish_age_secs,
        now_epoch: options.now_epoch,
        allow_recent: options.allow_recent,
        deny_yanked: options.deny_yanked,
        locked_pins,
        vulnerable_pins: options.vulnerable_pins.clone(),
        compiler_version: Version::parse("0.1.0").ok(),
        ..SolverOptions::default()
    };

    let resolution = solve_pubgrub(
        &manifest.name,
        &root_deps,
        &candidates_by_pkg,
        &patches,
        &solver_opts,
    )?;
    warnings.extend(resolution.warnings.clone());

    let lockfile_v2 = build_lockfile_v2(&manifest, &resolution.packages);
    let lockfile_changed = match existing_lf {
        None => true,
        Some(existing) => !lockfiles_equivalent(existing, &lockfile_v2),
    };
    Ok(ProjectResolution {
        manifest,
        project_dir: project_dir.to_path_buf(),
        existing_lockfile: existing_lf.cloned(),
        resolution,
        lockfile_v2,
        lockfile_changed,
        mirrors: opened_mirrors,
        warnings,
    })
}

fn collect_manifest_deps(
    deps: &BTreeMap<String, Dependency>,
    project_dir: &Path,
    target_ctx: &TargetContext,
    out: &mut Vec<CandidateDep>,
) -> Result<(), PkgError> {
    for (key, dep) in deps {
        let pkg_name = dep.package_name().to_string();
        let (req_text, req, path_origin, git_origin) = if let Some(rel) = &dep.path {
            let resolved = project_dir.join(rel);
            let canon = resolved.canonicalize().unwrap_or(resolved);
            let orig = SourceOrigin::Path(canon.to_string_lossy().to_string());
            let req = match &dep.version {
                Some(v) => VersionReq::parse(v).map_err(|e| {
                    PkgError::new(
                        crate::codes::E0807,
                        format!("invalid SemVer requirement `{v}` for dependency `{key}`: {e}"),
                    )
                })?,
                None => VersionReq::parse("*").expect("wildcard valid"),
            };
            (
                dep.version.clone().unwrap_or_else(|| "*".to_string()),
                req,
                Some(orig),
                None,
            )
        } else if let Some(git_url) = &dep.git {
            let valid_rev =
                crate::git::validate_git_parts(&pkg_name, git_url, dep.git_rev.as_deref())?.rev;
            let req = match &dep.version {
                Some(v) => VersionReq::parse(v).map_err(|e| {
                    PkgError::new(
                        crate::codes::E0807,
                        format!("invalid SemVer requirement `{v}` for dependency `{key}`: {e}"),
                    )
                })?,
                None => VersionReq::parse("*").expect("wildcard valid"),
            };
            (
                dep.version.clone().unwrap_or_else(|| "*".to_string()),
                req,
                None,
                Some(SourceOrigin::Git {
                    url: git_url.clone(),
                    rev: valid_rev,
                }),
            )
        } else {
            let raw_req = dep.version.as_deref().unwrap_or("*");
            let req = VersionReq::parse(raw_req).map_err(|e| {
                PkgError::new(
                    crate::codes::E0807,
                    format!("invalid SemVer requirement `{raw_req}` for dependency `{key}`: {e}"),
                )
            })?;
            (raw_req.to_string(), req, None, None)
        };

        let target_cfg = match &dep.registry {
            Some(reg_val) if reg_val.starts_with("cfg(") => Some(parse_cfg_expr(reg_val)?),
            _ => None,
        };
        let _ = target_ctx;
        out.push(CandidateDep {
            key: key.clone(),
            package: pkg_name,
            req,
            req_text,
            cfg: None,
            target_cfg,
            optional: dep.optional,
            path_origin,
            git_origin,
            requested_features: dep.features.clone(),
            default_features: dep.default_features,
        });
    }
    Ok(())
}

fn load_local_path_candidates(
    _root_manifest_path: &Path,
    _dir: &Path,
    deps: &[CandidateDep],
    out: &mut BTreeMap<String, Vec<CandidateVersion>>,
    visited: &mut BTreeSet<PathBuf>,
    depth: usize,
) -> Result<(), PkgError> {
    if depth > 32 {
        return Err(PkgError::new(
            crate::codes::E0812,
            "local path dependency nesting exceeded maximum depth 32",
        ));
    }
    for dep in deps {
        if let Some(SourceOrigin::Path(path_str)) = &dep.path_origin {
            let dep_dir = PathBuf::from(path_str);
            let manifest_file = dep_dir.join("nexa.toml");
            if !manifest_file.is_file() {
                return Err(PkgError::new(
                    crate::codes::E0825,
                    format!(
                        "path dependency `{}` missing manifest at `{}`",
                        dep.package,
                        manifest_file.display()
                    ),
                )
                .with_path(&manifest_file));
            }
            let canon = manifest_file
                .canonicalize()
                .unwrap_or(manifest_file.clone());
            if !visited.insert(canon.clone()) {
                continue;
            }
            let src = std::fs::read_to_string(&canon).map_err(|e| {
                PkgError::new(
                    E0848,
                    format!(
                        "cannot read path dependency manifest `{}`: {e}",
                        canon.display()
                    ),
                )
                .with_path(&canon)
            })?;
            let m = parse_manifest(&canon, &src).map_err(convert_build_err)?;
            let ver = Version::parse(&m.version).unwrap_or_else(|_| default_local_version());
            let mut sub_deps = Vec::new();
            let tctx = TargetContext::host_default();
            collect_manifest_deps(&m.dependencies, &dep_dir, &tctx, &mut sub_deps)?;
            let features = m.features.clone();
            out.entry(m.name.clone())
                .or_default()
                .push(CandidateVersion {
                    name: m.name.clone(),
                    version: ver,
                    origin: SourceOrigin::Path(path_str.clone()),
                    license: m.license.clone(),
                    features,
                    dependencies: sub_deps.clone(),
                    yanked: false,
                    yanked_reason: None,
                    published_epoch: 0,
                    deprecated_message: None,
                    archive_sha256: None,
                    archive_size_bytes: 0,
                    permissions: (
                        m.permissions.net.clone(),
                        m.permissions.fs.clone(),
                        m.permissions.env.clone(),
                    ),
                    sigstore_sha256: None,
                });
            load_local_path_candidates(&canon, &dep_dir, &sub_deps, out, visited, depth + 1)?;
        }
    }
    Ok(())
}

fn query_mirrors_transitively(
    root_deps: &[CandidateDep],
    mirrors_by_alias: &BTreeMap<String, LocalFileMirror>,
    out: &mut BTreeMap<String, Vec<CandidateVersion>>,
) -> Result<(), PkgError> {
    let mut queue: BTreeSet<String> = root_deps.iter().map(|d| d.package.clone()).collect();
    let mut visited_pkgs: BTreeSet<String> = BTreeSet::new();
    while let Some(pkg) = queue.iter().next().cloned() {
        queue.remove(&pkg);
        if !visited_pkgs.insert(pkg.clone()) {
            continue;
        }
        if root_deps
            .iter()
            .any(|d| d.package == pkg && d.path_origin.is_some())
        {
            continue;
        }
        for (alias, mirror) in mirrors_by_alias {
            let entries = mirror.read_package_index(&pkg)?;
            for entry in entries {
                let (cand, sub_names) =
                    registry_entry_to_candidate(&entry, alias, &mirror.canonical_url)?;
                out.entry(pkg.clone()).or_default().push(cand);
                for sub in sub_names {
                    if !visited_pkgs.contains(&sub) {
                        queue.insert(sub);
                    }
                }
            }
        }
    }
    Ok(())
}

fn registry_entry_to_candidate(
    entry: &RegistryEntryV1,
    alias: &str,
    url: &str,
) -> Result<(CandidateVersion, Vec<String>), PkgError> {
    let version = entry.parsed_version()?;
    let mut sub_names = Vec::new();
    let mut deps = Vec::new();
    for d in &entry.dependencies {
        deps.push(convert_registry_dep(d)?);
        sub_names.push(d.package.clone().unwrap_or_else(|| d.name.clone()));
    }
    let cand = CandidateVersion {
        name: entry.name.clone(),
        version,
        origin: SourceOrigin::Registry {
            alias: alias.to_string(),
            url: url.to_string(),
        },
        license: entry.license.clone(),
        features: entry.features.clone(),
        dependencies: deps,
        yanked: entry.yanked,
        yanked_reason: entry.yanked_reason.clone(),
        published_epoch: entry.published_epoch,
        deprecated_message: entry.deprecated.as_ref().map(|d| d.message.clone()),
        archive_sha256: Some(entry.sha256.clone()),
        archive_size_bytes: entry.size_bytes,
        permissions: (
            entry.permissions.net.clone(),
            entry.permissions.fs.clone(),
            entry.permissions.env.clone(),
        ),
        sigstore_sha256: entry.sigstore_sha256.clone(),
    };
    Ok((cand, sub_names))
}

fn convert_registry_dep(d: &RegistryDepEntry) -> Result<CandidateDep, PkgError> {
    let req = VersionReq::parse(&d.req).map_err(|e| {
        PkgError::new(
            crate::codes::E0807,
            format!(
                "invalid SemVer req `{}` in registry dependency `{}`: {e}",
                d.req, d.name
            ),
        )
    })?;
    let cfg = match &d.target {
        Some(t) => Some(parse_cfg_expr(t)?),
        None => None,
    };
    Ok(CandidateDep {
        key: d.name.clone(),
        package: d.package.clone().unwrap_or_else(|| d.name.clone()),
        req,
        req_text: d.req.clone(),
        cfg,
        target_cfg: None,
        optional: d.optional,
        path_origin: None,
        git_origin: None,
        requested_features: d.features.clone(),
        default_features: d.default_features,
    })
}
