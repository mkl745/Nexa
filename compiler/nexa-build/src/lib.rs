//! Nexa build system: manifest/lockfile handling, package graph resolution,
//! content-addressed build cache, SDK discovery, test harness generation, and
//! the package-mode compilation pipeline (Phase 06).
//!
//! The compiler crates (`nexa-sema`, `nexa-hir`, `nexa-mir`, `nexa-codegen*`)
//! know nothing about manifests or build graphs; this crate owns all build
//! policy and consumes the compiler through its public APIs (`ADR-0010`).

#![forbid(unsafe_code)]
#![warn(missing_debug_implementations)]

pub mod cas;
pub mod codes;
pub mod debug_status;
pub mod graph;
pub mod harness;
pub mod lockfile;
pub mod manifest;
pub mod pipeline;
pub mod profiler;
pub mod recovery_state;
pub mod sdk;
pub mod system;
pub mod templates;
pub mod toml;
pub mod ui_gate;
pub mod units;

#[cfg(test)]
mod test_support;

pub use cas::{BuildCache, CacheEntry, CacheKeyBuilder, CachePaths, CachedOutput, Cas};
pub use codes::{
    E0802, E0803, E0804, E0805, E0806, E0807, E0808, E0809, E0810, E0811, E0812, E0813, E0814,
    E0815, E0816, E0817, E0818, E0819, E0820, E0821, E0822, E0823, E0824, E0825, E0826, E0827,
    E0828, E0830, E0831, E0832, E0833, E0834, E0835, E0836, E0837, E0838, E0839, E0840, E0841,
    E0842, E0843, E0844, E0845, E0846, E0847, W0844,
};
pub use debug_status::{
    DEBUG_STATUS_SCHEMA_V1, DebugStatusReport, HostDebuggerProbe, probe_host_debugger,
};
pub use graph::{PackageGraph, PackageNode, ResolveOptions, resolve_graph};
pub use harness::{HarnessReport, TestCase, TestReturn};
pub use lockfile::{
    LOCKFILE_VERSION, LOCKFILE_VERSION_V1, LOCKFILE_VERSION_V2, LockDrift, LockedPackage, Lockfile,
    MAX_LOCKFILE_VERSION, check_drift, parse_digest, parse_lockfile, read_lockfile,
    write_lockfile_atomic,
};
pub use manifest::{
    AdvisoryPolicy, BuildError, BuildExtensionRule, Dependency, DeprecatedLintLevel, LintsDecl,
    Manifest, PermissionDecl, RuntimeProfile, SecurityPolicyDecl, TargetDecl, find_manifest,
    is_valid_git_rev, looks_like_semver_req, parse_manifest, validate_package_name,
    validate_semver,
};
pub use pipeline::{CompileFailure, CompileSettings, CompileSuccess, EmitRequest, compile_target};
pub use profiler::{
    BUILD_PROFILE_SCHEMA_V1, BuildPhaseTimingsMs, BuildProfileReport, CPU_PROFILE_SCHEMA_V1,
    CpuProfileOutcome, CpuProfileReport, PerfCapabilityProbe, hash_build_inputs, probe_linux_perf,
    read_peak_rss_bytes, run_cpu_profile,
};
pub use recovery_state::{
    BUILD_STATE_SCHEMA_V1, BuildState, BuildStateReport, DiagnosticSummary, GuardedCas,
    PARTIAL_DIR_REL, PARTIAL_MANIFEST_REL, assert_production_cas_write_allowed,
    assert_release_eligible, clean_partial_dir, isolated_system_options, read_partial_manifest,
    write_partial_manifest,
};
pub use system::{
    BuiltArtifact, CacheStatus, LockStatus, Project, System, SystemOptions, TargetOutcome,
    artifact_file_name, cache_key, load_project, sync_lockfile,
};
pub use units::{BuildTarget, LoadedUnits, TargetKind, TargetSelect, load_units, resolve_targets};
