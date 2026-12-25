//! Single-target compilation pipeline: units → sema → HIR → MIR → C11 →
//! artifact (or textual IR dump), including `#[test]` harness injection.
//!
//! This module is pure compilation: no lockfile, cache, or output-layout
//! policy (those live in [`crate::system`]).

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Instant;

use nexa_ast::Surface;
use nexa_codegen::{
    ArtifactKind, ArtifactMetadata, BuildProfile, CodegenBackend, CodegenOptions,
    E_UNSUPPORTED_PROFILE, OverflowMode, RuntimeProfile, Sanitizer, TargetSpec,
    module_unavailable_message,
};
use nexa_codegen_c::C11Backend;
use nexa_diag::{Diagnostic, Diagnostics, Stage};
use nexa_hir::{lower_to_hir, verify_hir};
use nexa_mir::{OptLevel, compile_hir_to_verified_mir};
use nexa_sema::cfg::CfgEnv;
use nexa_sema::model::SourceUnit;
use nexa_sema::{AnalysisConfig, AnalysisOutput, PackageAnalysisConfig};
use nexa_source::SourceMap;

use crate::graph::PackageGraph;
use crate::harness::inject_harness;
use crate::manifest::BuildError;
use crate::profiler::BuildPhaseTimingsMs;
use crate::units::{BuildTarget, LoadedUnits, TargetKind, load_units};

/// What to produce for a compilation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EmitRequest {
    /// Native artifact of the given kind.
    Artifact(ArtifactKind),
    /// C11 source text.
    C,
    /// Canonical HIR dump.
    Hir,
    /// MIR dump.
    Mir,
    /// Stop after semantic analysis (type checked, no IR emitted).
    Check,
}

/// Compilation settings for one target.
#[derive(Clone, Debug)]
pub struct CompileSettings {
    /// Optimization profile.
    pub profile: BuildProfile,
    /// Explicit optimization level override.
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
    /// What to emit.
    pub emit: EmitRequest,
    /// Output artifact path (used for [`EmitRequest::Artifact`]).
    pub output_path: PathBuf,
    /// Optional path for writing the emitted C source as well.
    pub emit_c_path: Option<PathBuf>,
    /// Keep temporary build files.
    pub keep_temps: bool,
    /// Emit `nexa.debug.map/v1` JSON manifest in [`CompileSuccess::debug_map_json`].
    pub emit_debug_map: bool,
    /// Reproducible-build mode.
    pub reproducible: bool,
    /// `SOURCE_DATE_EPOCH` override.
    pub source_date_epoch: Option<u64>,
    /// Enable test discovery + harness injection.
    pub test_mode: bool,
    /// Optional substring filter selecting which tests become harness entries.
    pub test_filter: Option<String>,
    /// Root-package features.
    pub features: Vec<String>,
    /// Enable all root-package features.
    pub all_features: bool,
    /// Surface override for the root package (`--surface`).
    pub surface: Option<Surface>,
}

impl CompileSettings {
    /// Effective optimization level for the profile.
    #[must_use]
    pub fn effective_opt_level(&self) -> OptLevel {
        self.opt_level.unwrap_or(match self.profile {
            BuildProfile::Debug => OptLevel::O0,
            BuildProfile::Release => OptLevel::O2,
        })
    }

    /// Whether debug info is enabled.
    #[must_use]
    pub fn debug_info(&self) -> bool {
        match self.profile {
            BuildProfile::Debug => true,
            BuildProfile::Release => false,
        }
    }
}

/// Successful compilation result.
#[derive(Clone, Debug)]
pub struct CompileSuccess {
    /// Produced artifact path (for [`EmitRequest::Artifact`]).
    pub artifact_path: Option<PathBuf>,
    /// Artifact SHA-256 hex digest (when an artifact was produced).
    pub sha256: Option<String>,
    /// Artifact metadata (when an artifact was produced).
    pub metadata: Option<ArtifactMetadata>,
    /// Textual output for `Hir`/`Mir`/`C` emits.
    pub text: Option<String>,
    /// Discovered tests (test mode only).
    pub tests: Vec<crate::harness::TestCase>,
    /// Warnings surfaced while compiling.
    pub warnings: Vec<String>,
    /// Number of analyzed functions.
    pub function_count: usize,
    /// Loaded source units (for follow-up queries).
    pub sources: SourceMap,
    /// Deterministic `nexa.debug.map/v1` JSON manifest (when generated).
    pub debug_map_json: Option<String>,
    /// Wall-clock phase timings in milliseconds (host-specific telemetry, never cached).
    pub timings: BuildPhaseTimingsMs,
}

/// Compilation failure with renderable diagnostics.
#[derive(Clone, Debug)]
pub enum CompileFailure {
    /// Pre-compilation failure carrying build errors.
    Build(Vec<BuildError>),
    /// Compiler diagnostics with their source map for rendering.
    Diagnostics {
        /// Diagnostics in emission order.
        diagnostics: Diagnostics,
        /// Source map the diagnostics refer to.
        sources: SourceMap,
    },
}

impl CompileFailure {
    /// Creates a diagnostics failure.
    #[must_use]
    pub fn diag(diagnostics: Diagnostics, sources: SourceMap) -> Self {
        Self::Diagnostics {
            diagnostics,
            sources,
        }
    }

    /// Whether any error diagnostic is present.
    #[must_use]
    pub fn has_errors(&self) -> bool {
        match self {
            Self::Build(errors) => !errors.is_empty(),
            Self::Diagnostics { diagnostics, .. } => diagnostics.has_errors(),
        }
    }
}

/// Maps a target OS component to the sema cfg name.
#[must_use]
pub fn target_os_name(target: &TargetSpec) -> String {
    target.triple.os.as_str().to_string()
}

/// Builds the sema [`AnalysisConfig`] for a graph and target.
///
/// Every package root (canonicalized) gets its own cfg environment (target +
/// that package's enabled features). Test functions are stripped from all
/// packages except the root package in test mode.
#[must_use]
pub fn analysis_config(
    graph: &PackageGraph,
    settings: &CompileSettings,
    root_features: &[String],
) -> AnalysisConfig {
    let os = target_os_name(&settings.target);
    let arch = settings.target.triple.arch.as_str().to_string();
    let mut packages = BTreeMap::new();
    for (idx, node) in graph.packages.iter().enumerate() {
        if idx == graph.root {
            continue;
        }
        let features: Vec<String> = node.enabled_features.iter().cloned().collect();
        packages.insert(
            node.root.clone(),
            PackageAnalysisConfig {
                cfg: CfgEnv::new(os.clone(), arch.clone(), features),
                strip_tests: true,
            },
        );
    }
    AnalysisConfig {
        cfg: CfgEnv::new(os, arch, root_features.iter().cloned()),
        strip_tests: !settings.test_mode,
        packages,
    }
}

/// Computes root feature names selected for the build (`default` plus
/// requested features expanded through manifest implications).
#[must_use]
pub fn root_feature_list(graph: &PackageGraph, settings: &CompileSettings) -> Vec<String> {
    let manifest = &graph.root_package().manifest;
    let mut enabled = std::collections::BTreeSet::new();
    if settings.all_features {
        for feature in manifest.features.keys() {
            enabled.insert(feature.clone());
        }
    } else {
        enabled.insert("default".to_string());
        for feature in &settings.features {
            enabled.insert(feature.clone());
        }
    }
    let mut changed = true;
    while changed {
        changed = false;
        let snapshot: Vec<String> = enabled.iter().cloned().collect();
        for feature in snapshot {
            if let Some(items) = manifest.features.get(&feature) {
                for item in items {
                    if item.starts_with("dep:") || item.contains('/') {
                        continue;
                    }
                    if manifest.features.contains_key(item) && enabled.insert(item.clone()) {
                        changed = true;
                    }
                }
            }
        }
    }
    enabled.into_iter().collect()
}

/// Surface used to parse the root package's files.
#[must_use]
pub fn root_surface(graph: &PackageGraph, settings: &CompileSettings) -> Surface {
    if let Some(surface) = settings.surface {
        return surface;
    }
    match graph.root_package().manifest.surface.as_deref() {
        Some("compact") => Surface::Compact,
        Some("pro") => Surface::Pro,
        _ => Surface::Mixed,
    }
}

/// Classifies each unit by its owning package index using source paths.
#[must_use]
pub fn package_of_unit(
    graph: &PackageGraph,
    units: &[SourceUnit],
    sources: &SourceMap,
) -> Vec<usize> {
    units
        .iter()
        .map(|unit| {
            let path = sources
                .get(unit.file)
                .map(|f| f.path().to_path_buf())
                .unwrap_or_default();
            graph
                .packages
                .iter()
                .position(|p| path.starts_with(&p.root))
                .unwrap_or(graph.root)
        })
        .collect()
}

/// Compiles one target of `graph`: loads units, runs semantic analysis
/// (injecting the test harness in test mode), lowers to HIR/MIR, and emits
/// the requested output.
///
/// # Errors
/// Returns [`CompileFailure`] with build errors or compiler diagnostics.
pub fn compile_target(
    graph: &PackageGraph,
    target: &BuildTarget,
    settings: &CompileSettings,
) -> Result<CompileSuccess, CompileFailure> {
    // Fail closed if any package in the graph declares `[[build_extensions]]`
    // (`PLUGIN_SECURITY.md §2.1`, `ADR-0010`, `ADR-0046`): Wasmtime/WASI 0.3
    // execution is optional and not vendored in this offline build, and build
    // extensions must never silently execute native code or be silently skipped.
    let mut ext_errors = Vec::new();
    for node in &graph.packages {
        for ext in &node.manifest.build_extensions {
            ext_errors.push(BuildError::plain(
                crate::codes::E0846,
                format!(
                    "build extension `{}` in package `{}` cannot execute: Wasmtime/WASI 0.3 plugin hosting is optional and not vendored in this offline build (`ADR-0046`, `OQ-PLG-01`); prefer declarative `[[nidl]]` / `[[assets]]` rules or run `nexa plugin verify`",
                    ext.id, node.manifest.name
                ),
                Some(&node.manifest.manifest_path),
            ));
        }
    }
    if !ext_errors.is_empty() {
        return Err(CompileFailure::Build(ext_errors));
    }

    let t_total = Instant::now();
    let mut timings = BuildPhaseTimingsMs::default();

    let t_lex = Instant::now();
    let mut sources = SourceMap::new();
    let loaded: LoadedUnits = load_units(
        graph,
        target,
        settings.surface,
        settings.test_mode,
        &mut sources,
    )
    .map_err(|e| CompileFailure::Build(vec![e]))?;
    timings.lex_parse = t_lex.elapsed().as_secs_f64() * 1000.0;
    if loaded.diagnostics.has_errors() {
        return Err(CompileFailure::diag(loaded.diagnostics, sources));
    }

    let root_features = root_feature_list(graph, settings);
    let config = analysis_config(graph, settings, &root_features);
    let surface = root_surface(graph, settings);

    let t_sema = Instant::now();
    let mut analysis: AnalysisOutput =
        nexa_sema::analyze_full_with_config(loaded.units, &mut sources, surface, &config);
    if analysis.diagnostics.has_errors() {
        let diags = std::mem::take(&mut analysis.diagnostics);
        return Err(CompileFailure::diag(diags, sources));
    }

    let mut tests = Vec::new();
    if settings.test_mode {
        let root_index = graph.root;
        let root_module_path: Vec<String> = Vec::new();
        let mut units = std::mem::take(&mut analysis.units);
        let unit_packages = package_of_unit(graph, &units, &sources);
        let report = inject_harness(
            &analysis,
            &mut units,
            &mut sources,
            &unit_packages,
            root_index,
            &root_module_path,
            &excluded_test_namespaces(graph, target),
            settings.test_filter.as_deref(),
        )
        .map_err(|e| CompileFailure::Build(vec![e]))?;
        if report.diagnostics.has_errors() {
            return Err(CompileFailure::diag(report.diagnostics, sources));
        }
        tests = report.tests;
        // Re-analyze with harness items spliced in.
        let reanalysis = nexa_sema::analyze_full_with_config(units, &mut sources, surface, &config);
        if reanalysis.diagnostics.has_errors() {
            return Err(CompileFailure::diag(reanalysis.diagnostics, sources));
        }
        analysis = reanalysis;
    }
    timings.sema = t_sema.elapsed().as_secs_f64() * 1000.0;

    let function_count = analysis.model.functions.len();

    if settings.emit == EmitRequest::Check {
        timings.total = t_total.elapsed().as_secs_f64() * 1000.0;
        return Ok(CompileSuccess {
            artifact_path: None,
            sha256: None,
            metadata: None,
            text: None,
            tests,
            warnings: Vec::new(),
            function_count,
            sources,
            debug_map_json: None,
            timings,
        });
    }

    let t_hir = Instant::now();
    let (hir, hir_diags) = lower_to_hir(&analysis);
    if hir_diags.has_errors() {
        return Err(CompileFailure::diag(hir_diags, sources));
    }
    let hir_ver = verify_hir(&hir);
    if hir_ver.has_errors() {
        return Err(CompileFailure::diag(hir_ver, sources));
    }
    timings.hir_and_verify = t_hir.elapsed().as_secs_f64() * 1000.0;
    if settings.emit == EmitRequest::Hir {
        timings.total = t_total.elapsed().as_secs_f64() * 1000.0;
        return Ok(CompileSuccess {
            artifact_path: None,
            sha256: None,
            metadata: None,
            text: Some(nexa_hir::dump_crate(&hir)),
            tests,
            warnings: Vec::new(),
            function_count,
            sources,
            debug_map_json: None,
            timings,
        });
    }

    let t_mir = Instant::now();
    let opt_level = settings.effective_opt_level();
    let (verified, opt_stats) = compile_hir_to_verified_mir(&hir, opt_level)
        .map_err(|diags| CompileFailure::diag(diags, sources.clone()))?;
    timings.mir_and_verify = t_mir.elapsed().as_secs_f64() * 1000.0;
    if settings.emit == EmitRequest::Mir {
        timings.total = t_total.elapsed().as_secs_f64() * 1000.0;
        return Ok(CompileSuccess {
            artifact_path: None,
            sha256: None,
            metadata: None,
            text: Some(nexa_mir::dump_mir(verified.program())),
            tests,
            warnings: Vec::new(),
            function_count,
            sources,
            debug_map_json: None,
            timings,
        });
    }

    let artifact_kind = match &settings.emit {
        EmitRequest::Artifact(kind) => *kind,
        EmitRequest::C => {
            if verified.program().entry.is_some() {
                ArtifactKind::Executable
            } else {
                ArtifactKind::Object
            }
        }
        _ => unreachable!("handled above"),
    };

    // X-27 (docs/ui/UI_LANGUAGE.md §1.5 / §11.2): components in a package
    // whose manifest profile does not provide `ui` check and lower normally,
    // but emission of the package reports E0801 at the first component that
    // would be linked. Textual `--emit hir` / `--emit mir` dumps are
    // tooling/debug views and stay available everywhere, so the gate runs
    // only for artifact and C emission.
    let manifest_profile = graph.root_package().manifest.runtime;
    let runtime_profile = RuntimeProfile::parse(manifest_profile.as_str()).unwrap_or_default();
    if !runtime_profile.provides_ui()
        && let Some(span) = crate::ui_gate::first_ui_reference(&hir)
    {
        let mut diags = Diagnostics::new();
        diags.push(Diagnostic::error(
            E_UNSUPPORTED_PROFILE,
            Stage::Codegen,
            span,
            module_unavailable_message("ui", runtime_profile),
        ));
        return Err(CompileFailure::diag(diags, sources));
    }

    // `#[link(...)]` on `extern "C"` blocks is link metadata, not a hint: the
    // driver collects it here so declared libraries are always on the link line.
    let programs: Vec<nexa_ast::Program> =
        analysis.units.iter().map(|u| u.program.clone()).collect();
    let (links, link_diags) = nexa_ffi::collect_link_directives(&programs);
    if !link_diags.is_empty() {
        let mut diags = nexa_diag::Diagnostics::new();
        for d in link_diags {
            let span = d
                .span
                .unwrap_or_else(|| nexa_source::Span::new(nexa_source::FileId(0), 0, 0));
            diags.push(nexa_diag::Diagnostic::error(
                d.code,
                nexa_diag::Stage::Link,
                span,
                format!(
                    "{}: {}",
                    d.item.unwrap_or_else(|| "link".to_string()),
                    d.message
                ),
            ));
        }
        return Err(CompileFailure::diag(diags, sources));
    }

    let mut cg_opts = CodegenOptions::for_host(settings.output_path.clone(), settings.profile);
    cg_opts.target = settings.target.clone();
    cg_opts.artifact_kind = artifact_kind;
    cg_opts.opt_level = opt_level;
    cg_opts.overflow = settings.overflow;
    cg_opts.debug_info = settings.debug_info();
    cg_opts.line_directives = settings.line_directives;
    cg_opts.strip = settings.strip;
    cg_opts.emit_debug_map = settings.emit_debug_map;
    cg_opts.sanitizers = settings.sanitizers.clone();
    cg_opts.cc = settings.cc.clone();
    cg_opts.link_args = settings.link_args.clone();
    for link in &links {
        cg_opts.link_args.extend(link.linker_args());
    }
    cg_opts.emit_c_path = settings.emit_c_path.clone();
    cg_opts.keep_temps = settings.keep_temps;
    cg_opts.reproducible = settings.reproducible;
    cg_opts.source_date_epoch = settings.source_date_epoch;
    cg_opts.opt_stats = opt_stats;
    cg_opts.runtime_profile = runtime_profile;

    if settings.emit == EmitRequest::C {
        let t_cg = Instant::now();
        match nexa_codegen_c::emit_c11(&verified, &sources, &cg_opts) {
            Ok((c_src, _warnings)) => {
                timings.codegen_c = t_cg.elapsed().as_secs_f64() * 1000.0;
                timings.total = t_total.elapsed().as_secs_f64() * 1000.0;
                return Ok(CompileSuccess {
                    artifact_path: None,
                    sha256: None,
                    metadata: None,
                    text: Some(c_src),
                    tests,
                    warnings: Vec::new(),
                    function_count,
                    sources,
                    debug_map_json: None,
                    timings,
                });
            }
            Err(diags) => return Err(CompileFailure::diag(diags, sources)),
        }
    }

    let backend = C11Backend;
    match backend.emit_and_link(&verified, &sources, &cg_opts) {
        Ok(out) => {
            timings.codegen_c = out.codegen_c_ms;
            timings.cc_and_link = out.cc_link_ms;
            timings.total = t_total.elapsed().as_secs_f64() * 1000.0;
            Ok(CompileSuccess {
                artifact_path: Some(out.artifact_path),
                sha256: Some(out.sha256),
                metadata: Some(out.metadata),
                text: None,
                tests,
                warnings: out.warnings,
                function_count,
                sources,
                debug_map_json: out.debug_map_json,
                timings,
            })
        }
        Err(diags) => Err(CompileFailure::diag(diags, sources)),
    }
}

/// Number of tests discovered in a test-mode compilation.
#[must_use]
pub fn test_count(success: &CompileSuccess) -> usize {
    success.tests.len()
}

/// Module namespaces whose tests are not run by this target's harness.
///
/// A binary target of a package with a library mounts the library at the
/// package's module name; the library's own tests run through the library
/// target instead, so the binary harness skips them.
#[must_use]
pub fn excluded_test_namespaces(graph: &PackageGraph, target: &BuildTarget) -> Vec<Vec<String>> {
    let root = graph.root_package();
    if target.kind == TargetKind::Bin && root.manifest.lib.is_some() {
        vec![vec![root.manifest.module_name()]]
    } else {
        Vec::new()
    }
}

/// Resolves the artifact kind for a library target's default build.
#[must_use]
pub fn default_lib_artifact() -> ArtifactKind {
    ArtifactKind::StaticLib
}

/// Resolves the artifact kind for a binary target's default build.
#[must_use]
pub fn default_bin_artifact() -> ArtifactKind {
    ArtifactKind::Executable
}

/// Whether a target is compiled as an executable artifact by default.
#[must_use]
pub fn default_artifact_for(kind: TargetKind) -> ArtifactKind {
    match kind {
        TargetKind::Bin => default_bin_artifact(),
        TargetKind::Lib => default_lib_artifact(),
    }
}
