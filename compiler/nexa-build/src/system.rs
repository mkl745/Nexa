//! Package-mode orchestration: project loading, lockfile synchronization,
//! content-addressed caching, target directory layout, and the
//! check/build/test operations.
//!
//! Side effects per operation:
//! * `check` writes no artifacts; it synchronizes `nexa.lock` unless
//!   `--locked`.
//! * `build` (and `run`/`test`, which build first) materialize artifacts under
//!   `target/<profile>/<triple>/` and use the build cache (CAS) keyed by a
//!   deterministic hash of compiler, backend, target, profile flags, source
//!   digests, dependency digests, NIDL digests, and allowlisted environment.

use std::path::{Path, PathBuf};
use std::time::Instant;

use nexa_ast::Surface;
use nexa_codegen::{
    ArtifactKind, BuildProfile, CODEGEN_ABI_VERSION, OverflowMode, Sanitizer, TargetSpec, sha256,
};
use nexa_diag::Diagnostics;
use nexa_mir::OptLevel;
use nexa_source::SourceMap;

use crate::cas::{BuildCache, CacheKeyBuilder, CachedOutput};
use crate::codes;
use crate::graph::{PackageGraph, ResolveOptions, resolve_graph, resolve_manifest_path};
use crate::harness::TestCase;
use crate::lockfile::{LockDrift, check_drift, lockfile_path, parse_lockfile};
use crate::manifest::BuildError;
use crate::pipeline::{
    CompileFailure, CompileSettings, CompileSuccess, EmitRequest, compile_target,
};
use crate::profiler::BuildPhaseTimingsMs;
use crate::units::{BuildTarget, TargetKind, TargetSelect, resolve_targets};

/// How an operation finished relative to the build cache.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CacheStatus {
    /// Artifact was compiled in this invocation.
    Compiled,
    /// Artifact was restored from the build cache.
    Restored,
}

/// Lockfile synchronization result.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LockStatus {
    /// Lockfile was already in sync.
    InSync,
    /// Lockfile was created or updated.
    Updated,
}

/// A compiled or cached artifact for one target.
#[derive(Clone, Debug)]
pub struct BuiltArtifact {
    /// Path to the materialized artifact.
    pub path: PathBuf,
    /// Whether it was freshly compiled or restored from cache.
    pub status: CacheStatus,
    /// SHA-256 hex digest of the artifact bytes.
    pub sha256: String,
    /// Deterministic metadata JSON, when produced in this invocation.
    pub metadata_json: Option<String>,
}

/// Per-target operation result.
#[derive(Clone, Debug)]
pub struct TargetOutcome {
    /// The target that was processed.
    pub target: BuildTarget,
    /// Built artifact (artifact-producing emits only).
    pub artifact: Option<BuiltArtifact>,
    /// Text output (`--emit c|hir|mir`).
    pub text: Option<String>,
    /// Discovered tests (test mode only; empty on cache restore).
    pub tests: Vec<TestCase>,
    /// Number of analyzed functions (0 on cache restore).
    pub function_count: usize,
    /// Compiler warnings.
    pub warnings: Vec<String>,
    /// Source map of the compilation (empty on cache restore).
    pub sources: SourceMap,
    /// Diagnostics (empty on success).
    pub diagnostics: Diagnostics,
    /// Number of actual test entries executed for this target (test mode).
    pub test_count: usize,
    /// Deterministic `nexa.debug.map/v1` JSON manifest (when generated).
    pub debug_map_json: Option<String>,
    /// Wall-clock phase timings in milliseconds (host-specific telemetry, never cached).
    pub timings: BuildPhaseTimingsMs,
    /// Whether the artifact was restored from CAS cache.
    pub cache_hit: bool,
}

/// Options shared by all package-mode operations.
#[derive(Clone, Debug)]
pub struct SystemOptions {
    /// Build profile.
    pub profile: BuildProfile,
    /// Optimization level override.
    pub opt_level: Option<OptLevel>,
    /// Overflow mode.
    pub overflow: OverflowMode,
    /// Strip symbols.
    pub strip: bool,
    /// Emit `#line` directives.
    pub line_directives: bool,
    /// Sanitizers.
    pub sanitizers: Vec<Sanitizer>,
    /// Target specification.
    pub target: TargetSpec,
    /// Explicit C compiler override.
    pub cc: Option<PathBuf>,
    /// Extra linker arguments.
    pub link_args: Vec<String>,
    /// Keep temporary files.
    pub keep_temps: bool,
    /// Generate `nexa.debug.map/v1` JSON alongside built targets.
    pub emit_debug_map: bool,
    /// Reproducible build mode.
    pub reproducible: bool,
    /// `SOURCE_DATE_EPOCH` override.
    pub source_date_epoch: Option<u64>,
    /// Requested root features.
    pub features: Vec<String>,
    /// Enable all root features.
    pub all_features: bool,
    /// Surface override.
    pub surface: Option<Surface>,
    /// Refuse to modify the lockfile (`--locked`).
    pub locked: bool,
    /// Disable network access (always effectively true in Phase 6).
    pub offline: bool,
    /// Bypass the build cache.
    pub no_cache: bool,
    /// Test-name substring filter (`nexa test --filter`).
    pub test_filter: Option<String>,
}

impl SystemOptions {
    /// Default options for `target` with debug profile.
    #[must_use]
    pub fn for_target(target: TargetSpec) -> Self {
        Self {
            profile: BuildProfile::Debug,
            opt_level: None,
            overflow: OverflowMode::Checked,
            strip: false,
            line_directives: true,
            sanitizers: Vec::new(),
            target,
            cc: None,
            link_args: Vec::new(),
            keep_temps: false,
            emit_debug_map: false,
            reproducible: true,
            source_date_epoch: None,
            features: Vec::new(),
            all_features: false,
            surface: None,
            locked: false,
            offline: false,
            no_cache: false,
            test_filter: None,
        }
    }
}

/// A loaded package project with its resolved graph and lockfile path.
#[derive(Clone, Debug)]
pub struct Project {
    /// Resolved package graph.
    pub graph: PackageGraph,
    /// Root manifest path.
    pub manifest_path: PathBuf,
    /// Lockfile path (workspace-root aware).
    pub lockfile_path: PathBuf,
}

impl Project {
    /// Loads a project from a directory, manifest path, or source file inside
    /// a project.
    ///
    /// # Errors
    /// Returns `E0802`/`E0803`/graph errors from manifest or dependency
    /// resolution.
    pub fn load(input: &Path, features: &[String], all_features: bool) -> Result<Self, BuildError> {
        let manifest_path = resolve_manifest_path(input)?;
        let options = ResolveOptions {
            features: features.to_vec(),
            all_features,
        };
        let graph = resolve_graph(&manifest_path, &options)?;
        let lockfile_path = locate_lockfile(&manifest_path, &graph);
        Ok(Self {
            graph,
            manifest_path,
            lockfile_path,
        })
    }

    /// Root package node.
    #[must_use]
    pub fn root(&self) -> &crate::graph::PackageNode {
        self.graph.root_package()
    }

    /// Root package directory.
    #[must_use]
    pub fn root_dir(&self) -> &Path {
        self.root().root.as_path()
    }

    /// Target directory root (`<package>/target`).
    #[must_use]
    pub fn target_root(&self) -> PathBuf {
        self.root().root.join("target")
    }

    /// Directory for artifacts of a profile/triple.
    #[must_use]
    pub fn artifact_dir(&self, profile: BuildProfile, target: &TargetSpec) -> PathBuf {
        self.target_root()
            .join(profile.as_str())
            .join(&target.triple.raw)
    }
}

/// Finds the lockfile location: the nearest ancestor manifest that declares
/// `[workspace]` and includes the package directory, else the package root.
fn locate_lockfile(manifest_path: &Path, graph: &PackageGraph) -> PathBuf {
    let root_dir = graph.root_package().root.as_path();
    let mut cursor = root_dir.parent();
    while let Some(dir) = cursor {
        let candidate = dir.join("nexa.toml");
        if candidate.is_file()
            && let Ok(text) = std::fs::read_to_string(&candidate)
            && let Ok(manifest) = crate::manifest::parse_manifest(&candidate, &text)
            && manifest.workspace
            && workspace_contains(&manifest, &candidate, root_dir)
        {
            return lockfile_path(dir);
        }
        cursor = dir.parent();
    }
    lockfile_path(manifest_path.parent().unwrap_or_else(|| Path::new(".")))
}

/// Whether a workspace manifest's `members` globs include `member_dir`.
fn workspace_contains(
    manifest: &crate::manifest::Manifest,
    manifest_path: &Path,
    member_dir: &Path,
) -> bool {
    let ws_dir = manifest_path.parent().unwrap_or_else(|| Path::new("."));
    let ws_canonical = ws_dir
        .canonicalize()
        .unwrap_or_else(|_| ws_dir.to_path_buf());
    for pattern in &manifest.workspace_members {
        for dir in expand_member_pattern(&ws_canonical, pattern) {
            if let Ok(c) = dir.canonicalize()
                && c == member_dir
            {
                return true;
            }
        }
    }
    false
}

/// Expands a workspace member pattern (`dir`, or `prefix/*`) to directories.
fn expand_member_pattern(base: &Path, pattern: &str) -> Vec<PathBuf> {
    if let Some(prefix) = pattern.strip_suffix("/*") {
        let dir = base.join(prefix);
        let mut out = Vec::new();
        if let Ok(entries) = std::fs::read_dir(&dir) {
            for entry in entries.flatten() {
                if entry.path().is_dir() {
                    out.push(entry.path());
                }
            }
        }
        out.sort();
        return out;
    }
    vec![base.join(pattern)]
}

/// Synchronizes the project lockfile with the resolved graph.
///
/// With `locked = true`, any drift returns `E0816` and nothing is written.
///
/// # Errors
/// Returns `E0817` for unreadable/unparsable existing lockfiles, `E0816` for
/// drift under `--locked`, and `E0823` on write failures.
pub fn sync_lockfile(project: &Project, locked: bool) -> Result<LockStatus, BuildError> {
    let resolved = project.graph.to_lockfile();
    let existing = if project.lockfile_path.is_file() {
        let text = std::fs::read_to_string(&project.lockfile_path).map_err(|e| {
            BuildError::plain(
                codes::E0817,
                format!(
                    "cannot read lockfile `{}`: {e}",
                    project.lockfile_path.display()
                ),
                Some(&project.lockfile_path),
            )
        })?;
        Some(parse_lockfile(&project.lockfile_path, &text)?)
    } else {
        None
    };
    match check_drift(existing.as_ref(), &resolved) {
        LockDrift::InSync => Ok(LockStatus::InSync),
        LockDrift::Missing => {
            if locked {
                return Err(BuildError::plain(
                    codes::E0816,
                    format!(
                        "lockfile `{}` is missing and `--locked` was specified; run `nexa build` without `--locked` to create it",
                        display_clean(&project.lockfile_path)
                    ),
                    Some(&project.lockfile_path),
                ));
            }
            write_lockfile(project, &resolved)?;
            Ok(LockStatus::Updated)
        }
        LockDrift::OutOfDate { differences } => {
            if locked {
                return Err(BuildError::plain(
                    codes::E0816,
                    format!(
                        "lockfile `{}` is out of date with `nexa.toml` ({} difference(s)); run `nexa build` without `--locked` to update it:\n  - {}",
                        display_clean(&project.lockfile_path),
                        differences.len(),
                        differences.join("\n  - ")
                    ),
                    Some(&project.lockfile_path),
                ));
            }
            write_lockfile(project, &resolved)?;
            Ok(LockStatus::Updated)
        }
    }
}

fn write_lockfile(project: &Project, lock: &crate::lockfile::Lockfile) -> Result<(), BuildError> {
    if let Some(parent) = project.lockfile_path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent).map_err(|e| {
            BuildError::plain(
                codes::E0823,
                format!("cannot create directory `{}`: {e}", parent.display()),
                Some(parent),
            )
        })?;
    }
    std::fs::write(&project.lockfile_path, lock.to_toml()).map_err(|e| {
        BuildError::plain(
            codes::E0823,
            format!(
                "cannot write lockfile `{}`: {e}",
                project.lockfile_path.display()
            ),
            Some(&project.lockfile_path),
        )
    })
}

/// Computes the build cache key for one target with the given emit request.
#[must_use]
pub fn cache_key(
    project: &Project,
    target: &BuildTarget,
    options: &SystemOptions,
    emit: &EmitRequest,
) -> String {
    let mut key = CacheKeyBuilder::new();
    key.field(
        "compiler_version_hash",
        &format!(
            "nexa {} abi {CODEGEN_ABI_VERSION}",
            env!("CARGO_PKG_VERSION")
        ),
    );
    let backend_id = match nexa_codegen::discover_toolchain(options.cc.as_deref(), &options.target)
    {
        Ok(tc) => format!("c11:{}", tc.version_line),
        Err(_) => "c11:unknown".to_string(),
    };
    key.field("backend_id", &backend_id);
    key.field("target_triple", &options.target.triple.raw);
    key.field("profile_flags", &profile_flags_string(options, emit));
    let root = project.root();
    key.field("package_name", &root.manifest.name);
    key.field("package_version", &root.manifest.version);
    key.field("target_name", &target.name);
    key.field("target_kind", target.kind.as_str());
    key.field("target_path", &target.decl.path.to_string_lossy());
    // Feature selection changes cfg filtering and therefore output.
    let mut feature_fields: Vec<String> = Vec::new();
    for node in &project.graph.packages {
        let mut enabled: Vec<String> = node.enabled_features.iter().cloned().collect();
        enabled.sort();
        feature_fields.push(format!("{}:[{}]", node.manifest.name, enabled.join(",")));
    }
    feature_fields.sort();
    key.list("features", &feature_fields);

    // Source hashes: per-package digests (root under source_hashes,
    // dependencies under dep_interface_hashes per BUILD_SYSTEM spec).
    let root_digest = &project.graph.root_package().digest;
    key.list(
        "source_hashes",
        &[format!(
            "root:{}",
            root_digest.trim_start_matches("sha256:")
        )],
    );
    let mut dep_digests: Vec<String> = project
        .graph
        .packages
        .iter()
        .skip(1)
        .map(|p| {
            format!(
                "{}:{}",
                p.manifest.name,
                p.digest.trim_start_matches("sha256:")
            )
        })
        .collect();
    dep_digests.sort();
    key.list("dep_interface_hashes", &dep_digests);

    // NIDL digests (declared interface files, hashed for future consumption).
    let mut nidl_digests = Vec::new();
    for node in &project.graph.packages {
        for rule in &node.manifest.nidl {
            let path = node.root.join(&rule.path);
            let digest = std::fs::read(&path)
                .map(|bytes| sha256::hex(&bytes))
                .unwrap_or_else(|_| "missing".to_string());
            nidl_digests.push(format!("{}:{}", rule.path.display(), digest));
        }
    }
    nidl_digests.sort();
    key.list("nidl_hashes", &nidl_digests);

    // Environment allowlist: only explicitly reproducible inputs.
    let mut env = Vec::new();
    if options.reproducible {
        env.push(format!(
            "SOURCE_DATE_EPOCH={}",
            effective_source_date_epoch(options)
        ));
        env.push(format!(
            "CC={}",
            options
                .cc
                .as_ref()
                .map_or_else(String::new, |p| p.display().to_string())
        ));
    } else {
        env.push("reproducible=0".to_string());
    }
    key.list("env_allowlist", &env);

    key.finish()
}

/// Effective `SOURCE_DATE_EPOCH` used for reproducible builds.
#[must_use]
pub fn effective_source_date_epoch(options: &SystemOptions) -> u64 {
    options.source_date_epoch.unwrap_or(0)
}

fn profile_flags_string(options: &SystemOptions, emit: &EmitRequest) -> String {
    let opt = options.opt_level.unwrap_or(match options.profile {
        BuildProfile::Debug => OptLevel::O0,
        BuildProfile::Release => OptLevel::O2,
    });
    let emit_tag = match emit {
        EmitRequest::Artifact(kind) => format!("artifact:{}", kind.as_str()),
        EmitRequest::C => "c".into(),
        EmitRequest::Hir => "hir".into(),
        EmitRequest::Mir => "mir".into(),
        EmitRequest::Check => "check".into(),
    };
    let sanitizers: Vec<String> = options
        .sanitizers
        .iter()
        .map(|s| s.as_str().to_string())
        .collect();
    let debug_info = options.profile == BuildProfile::Debug;
    format!(
        "profile={};opt={:?};overflow={};strip={};debug={};line_directives={};sanitizers=[{}];emit={};reproducible={};source_date_epoch={}",
        options.profile.as_str(),
        opt,
        options.overflow.as_str(),
        options.strip,
        debug_info,
        options.line_directives,
        sanitizers.join(","),
        emit_tag,
        options.reproducible,
        if options.reproducible {
            effective_source_date_epoch(options)
        } else {
            0
        },
    )
}

/// Output file name for a target artifact under `target/<profile>/<triple>/`.
#[must_use]
pub fn artifact_file_name(target: &BuildTarget, kind: ArtifactKind, spec: &TargetSpec) -> String {
    match kind {
        ArtifactKind::Executable => format!("{}{}", target.name, spec.exe_suffix),
        ArtifactKind::Object => format!("{}{}", target.name, spec.obj_suffix),
        ArtifactKind::StaticLib => format!(
            "{}{}{}",
            spec.staticlib_prefix, target.name, spec.staticlib_suffix
        ),
        ArtifactKind::SharedLib => {
            format!("{}{}{}", spec.dylib_prefix, target.name, spec.dylib_suffix)
        }
    }
}

/// Package-mode system bound to a project and options.
#[derive(Clone, Debug)]
pub struct System {
    /// Loaded project.
    pub project: Project,
    /// Operation options.
    pub options: SystemOptions,
}

impl System {
    /// Creates a system.
    #[must_use]
    pub fn new(project: Project, options: SystemOptions) -> Self {
        Self { project, options }
    }

    /// Resolves the selected targets, mapping build errors into failures.
    fn resolve(&self, select: &TargetSelect) -> Result<Vec<BuildTarget>, CompileFailure> {
        resolve_targets(self.project.root(), select).map_err(|e| CompileFailure::Build(vec![e]))
    }

    /// Builds compile settings for one target.
    fn settings(&self, emit: EmitRequest, output_path: PathBuf) -> CompileSettings {
        CompileSettings {
            profile: self.options.profile,
            opt_level: self.options.opt_level,
            overflow: self.options.overflow,
            strip: self.options.strip,
            line_directives: self.options.line_directives,
            sanitizers: self.options.sanitizers.clone(),
            target: self.options.target.clone(),
            cc: self.options.cc.clone(),
            link_args: self.options.link_args.clone(),
            emit,
            output_path,
            emit_c_path: None,
            keep_temps: self.options.keep_temps,
            emit_debug_map: self.options.emit_debug_map,
            reproducible: self.options.reproducible,
            source_date_epoch: self.options.source_date_epoch,
            test_mode: false,
            test_filter: self.options.test_filter.clone(),
            features: self.options.features.clone(),
            all_features: self.options.all_features,
            surface: self.options.surface,
        }
    }

    /// Default artifact kind for a target in this invocation.
    fn default_artifact_kind(&self, target: &BuildTarget) -> ArtifactKind {
        match target.kind {
            TargetKind::Bin => ArtifactKind::Executable,
            TargetKind::Lib => ArtifactKind::StaticLib,
        }
    }

    /// Resolves an artifact output path for `target` (explicit output override
    /// or the target directory layout).
    fn output_path(
        &self,
        target: &BuildTarget,
        kind: ArtifactKind,
        output_override: Option<&Path>,
        test_binary_name: Option<&str>,
    ) -> PathBuf {
        if let Some(out) = output_override {
            return out.to_path_buf();
        }
        let name = test_binary_name.map_or_else(
            || artifact_file_name(target, kind, &self.options.target),
            |n| format!("{n}{}", self.options.target.exe_suffix),
        );
        self.project
            .artifact_dir(self.options.profile, &self.options.target)
            .join(name)
    }

    /// Runs type checking over the selected targets without producing IR.
    ///
    /// # Errors
    /// Returns diagnostics on compile errors or build errors on project
    /// misuse.
    pub fn check(&self, select: &TargetSelect) -> Result<Vec<TargetOutcome>, CompileFailure> {
        let targets = self.resolve(select)?;
        let mut outcomes = Vec::new();
        for target in &targets {
            let out_path = self
                .project
                .artifact_dir(self.options.profile, &self.options.target)
                .join("check");
            let settings = self.settings(EmitRequest::Check, out_path);
            let success = compile_target(&self.project.graph, target, &settings)?;
            outcomes.push(outcome_from_success(target, success, None, false));
        }
        Ok(outcomes)
    }

    /// Builds the selected targets with the requested emit.
    ///
    /// Artifact emits consult the build cache (unless `no_cache`); textual
    /// emits always compile.
    ///
    /// # Errors
    /// Returns diagnostics on compile errors, or build errors (e.g. missing
    /// target, unwritable output).
    pub fn build(
        &self,
        select: &TargetSelect,
        emit: &EmitRequest,
        output_override: Option<&Path>,
    ) -> Result<Vec<TargetOutcome>, CompileFailure> {
        let targets = self.resolve(select)?;
        let mut outcomes = Vec::new();
        for target in &targets {
            let outcome = self.build_one(target, emit, output_override, false, None)?;
            outcomes.push(outcome);
        }
        Ok(outcomes)
    }

    /// Builds the selected targets in test mode (harness injected).
    ///
    /// Test binaries are always freshly compiled (test discovery must happen),
    /// but the produced binary is stored in the cache under a test-specific
    /// key for artifact reuse on repeated invocations of `nexa test`.
    ///
    /// # Errors
    /// Returns diagnostics on compile/test-harness errors.
    pub fn build_tests(
        &self,
        select: &TargetSelect,
        emit: &EmitRequest,
        output_override: Option<&Path>,
    ) -> Result<Vec<TargetOutcome>, CompileFailure> {
        let targets = self.resolve(select)?;
        let mut outcomes = Vec::new();
        for target in &targets {
            let outcome = self.build_one(target, emit, output_override, true, None)?;
            outcomes.push(outcome);
        }
        Ok(outcomes)
    }

    fn build_one(
        &self,
        target: &BuildTarget,
        emit: &EmitRequest,
        output_override: Option<&Path>,
        test_mode: bool,
        test_binary_name: Option<&str>,
    ) -> Result<TargetOutcome, CompileFailure> {
        let kind = if test_mode {
            ArtifactKind::Executable
        } else {
            match emit {
                EmitRequest::Artifact(ArtifactKind::Executable) => match target.kind {
                    TargetKind::Bin => ArtifactKind::Executable,
                    // Default (executable) request on a library target builds
                    // the library's natural artifact kind.
                    TargetKind::Lib => self.default_artifact_kind(target),
                },
                EmitRequest::Artifact(kind) => *kind,
                _ => self.default_artifact_kind(target),
            }
        };
        // Normalize the effective emit so cache keys and compile settings use
        // the resolved artifact kind.
        let effective_emit = match emit {
            EmitRequest::Artifact(_) => EmitRequest::Artifact(kind),
            other => other.clone(),
        };
        let emit = &effective_emit;
        let out_path = self.output_path(target, kind, output_override, test_binary_name);
        if let Some(parent) = out_path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|error| CompileFailure::Build(vec![write_error(parent, &error)]))?;
        }
        let mut settings = self.settings(emit.clone(), out_path.clone());
        settings.test_mode = test_mode;

        // Textual emits bypass the cache.
        let artifact_emit = matches!(emit, EmitRequest::Artifact(_));
        if !artifact_emit {
            let success = compile_target(&self.project.graph, target, &settings)?;
            return Ok(outcome_from_success(target, success, None, false));
        }

        // Cache lookup (note: `cache_key` strictly excludes wall-clock timings and
        // `--debug-map` / `--timings` paths so cache keys remain 100% deterministic).
        let t_cache = Instant::now();
        let use_cache = !self.options.no_cache && self.options.reproducible && !test_mode;
        let cache = BuildCache::discover();
        let key = if use_cache {
            Some(cache_key(&self.project, target, &self.options, emit))
        } else {
            None
        };
        let allow_cache_restore = use_cache && !self.options.emit_debug_map;
        if let (Some(key), Some(cache)) = (&key, allow_cache_restore.then_some(&cache))
            && let Some(entry) = cache.lookup(key)
            && let Some(output) = entry.outputs.iter().find(|o| o.name == "artifact")
            && let Ok(Some(bytes)) = cache.cas().load(&output.digest)
        {
            let cache_ms = t_cache.elapsed().as_secs_f64() * 1000.0;
            // Materialize from cache.
            if let Err(e) = std::fs::write(&out_path, &bytes) {
                return Err(CompileFailure::Build(vec![write_error(&out_path, &e)]));
            }
            #[cfg(unix)]
            if kind == ArtifactKind::Executable {
                use std::os::unix::fs::PermissionsExt;
                if let Err(error) =
                    std::fs::set_permissions(&out_path, std::fs::Permissions::from_mode(0o755))
                {
                    return Err(CompileFailure::Build(vec![write_error(&out_path, &error)]));
                }
            }
            let timings = BuildPhaseTimingsMs {
                cache_lookup: cache_ms,
                total: cache_ms,
                ..BuildPhaseTimingsMs::default()
            };
            return Ok(TargetOutcome {
                target: target.clone(),
                artifact: Some(BuiltArtifact {
                    path: out_path,
                    status: CacheStatus::Restored,
                    sha256: output.digest.clone(),
                    metadata_json: None,
                }),
                text: None,
                tests: Vec::new(),
                function_count: 0,
                warnings: Vec::new(),
                sources: SourceMap::new(),
                diagnostics: Diagnostics::new(),
                test_count: 0,
                debug_map_json: None,
                timings,
                cache_hit: true,
            });
        }
        let cache_ms = t_cache.elapsed().as_secs_f64() * 1000.0;

        // Compile.
        let mut success = compile_target(&self.project.graph, target, &settings)?;
        success.timings.cache_lookup = cache_ms;
        success.timings.total += cache_ms;
        let metadata_json = success.metadata.as_ref().map(|m| m.to_json());
        let sha = success.sha256.clone().unwrap_or_default();
        let artifact_path = success
            .artifact_path
            .clone()
            .unwrap_or_else(|| out_path.clone());

        // Store into cache.
        if let (Some(key), true) = (&key, use_cache)
            && let Ok(bytes) = std::fs::read(&artifact_path)
            && let Ok(digest) = cache.store_output(&bytes)
        {
            let size = bytes.len() as u64;
            let outputs = vec![CachedOutput {
                name: "artifact".into(),
                digest,
                size,
            }];
            let _ = cache.record_entry(key, outputs);
        }

        Ok(outcome_from_success(
            target,
            success,
            Some(BuiltArtifact {
                path: artifact_path,
                status: CacheStatus::Compiled,
                sha256: sha,
                metadata_json,
            }),
            false,
        ))
    }
}

fn write_error(path: &Path, err: &std::io::Error) -> BuildError {
    BuildError::plain(
        codes::E0823,
        format!("cannot write output `{}`: {err}", path.display()),
        Some(path),
    )
}

fn outcome_from_success(
    target: &BuildTarget,
    success: CompileSuccess,
    artifact: Option<BuiltArtifact>,
    cache_hit: bool,
) -> TargetOutcome {
    let test_count = success.tests.len();
    TargetOutcome {
        target: target.clone(),
        artifact,
        text: success.text,
        tests: success.tests,
        function_count: success.function_count,
        warnings: success.warnings,
        sources: success.sources,
        diagnostics: Diagnostics::new(),
        test_count,
        debug_map_json: success.debug_map_json,
        timings: success.timings,
        cache_hit,
    }
}

/// Convenience: loads a project from a path (directory, manifest, or file
/// inside a project).
///
/// # Errors
/// Returns build errors from manifest/graph resolution.
pub fn load_project(
    input: &Path,
    features: &[String],
    all_features: bool,
) -> Result<Project, BuildError> {
    Project::load(input, features, all_features)
}

/// Displays a path without a leading `./` component for readable messages.
fn display_clean(path: &Path) -> String {
    let text = path.display().to_string();
    text.strip_prefix("./").unwrap_or(&text).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codes;
    use crate::test_support::TempTree;

    #[test]
    fn declared_build_extensions_fail_closed_with_e0846_on_build() {
        let dir = TempTree::new("build_ext_fail_closed");
        std::fs::create_dir_all(dir.path().join("src")).unwrap();
        std::fs::write(
            dir.path().join("nexa.toml"),
            r#"
[package]
name = "ext_fail_closed"
version = "0.1.0"
edition = "2027"

[targets]
bin = [{ name = "ext_fail_closed", path = "src/main.nx" }]

[[build_extensions]]
id = "org.example.codegen"
manifest = "plugins/codegen/plugin.json"
"#,
        )
        .unwrap();
        std::fs::write(
            dir.path().join("src/main.nx"),
            "fn main() -> I32 { return 0 }\n",
        )
        .unwrap();

        let project = load_project(dir.path(), &[], false).expect("project loads");
        let system = System::new(project, SystemOptions::for_target(TargetSpec::host()));
        let err = match system.build(
            &TargetSelect::Default,
            &EmitRequest::Artifact(ArtifactKind::Executable),
            None,
        ) {
            Ok(_) => panic!("build with [[build_extensions]] must fail closed"),
            Err(e) => e,
        };
        match err {
            CompileFailure::Build(errs) => {
                assert_eq!(errs.len(), 1);
                assert_eq!(errs[0].code, codes::E0846);
                assert!(errs[0].message.contains("org.example.codegen"));
            }
            CompileFailure::Diagnostics { .. } => {
                panic!("expected E0846 Build failure, got Diagnostics");
            }
        }
    }
}
