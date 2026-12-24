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
pub mod graph;
pub mod harness;
pub mod lockfile;
pub mod manifest;
pub mod pipeline;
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
pub use graph::{PackageGraph, PackageNode, ResolveOptions, resolve_graph};
pub use harness::{HarnessReport, TestCase, TestReturn};
pub use lockfile::{LockDrift, LockedPackage, Lockfile, check_drift, parse_lockfile};
pub use manifest::{
    BuildError, Dependency, Manifest, RuntimeProfile, TargetDecl, find_manifest, parse_manifest,
};
pub use pipeline::{CompileFailure, CompileSettings, CompileSuccess, EmitRequest, compile_target};
pub use recovery_state::{
    BUILD_STATE_SCHEMA_V1, BuildState, BuildStateReport, DiagnosticSummary, GuardedCas,
    PARTIAL_DIR_REL, PARTIAL_MANIFEST_REL, assert_production_cas_write_allowed,
    assert_release_eligible, clean_partial_dir, isolated_system_options, read_partial_manifest,
    write_partial_manifest,
};
pub use system::{
    BuiltArtifact, CacheStatus, LockStatus, Project, System, SystemOptions, artifact_file_name,
    cache_key, load_project, sync_lockfile,
};
pub use units::{BuildTarget, LoadedUnits, TargetKind, TargetSelect, load_units, resolve_targets};
