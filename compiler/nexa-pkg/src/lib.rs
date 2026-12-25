//! Nexa Package Manager (`W5`) and Compatibility & Migration (`W8`) library.
//!
//! Built 100% in pure Rust (`#![forbid(unsafe_code)]`, `MIT OR Apache-2.0`, zero
//! external crates.io dependencies) per `docs/architecture/PHASE_11_PLAN.md`,
//! `docs/tooling/PACKAGE_MANAGER.md`, `docs/tooling/REGISTRY_SECURITY.md`,
//! `docs/specification/COMPATIBILITY_STRATEGY.md`, `ADR-0015`, and `ADR-0044`.
//!
//! # Non-Operation Boundary (`ADR-0044 §5`)
//!
//! No public Nexa registry service is created, deployed, or authorized. All
//! registry operations target local `file://` `nexa-index/v1` mirrors and
//! local content-addressed package caches with zero code execution during
//! fetch, vendor, or audit.

#![forbid(unsafe_code)]
#![deny(missing_docs)]

pub mod archive;
pub mod audit;
pub mod cfg;
pub mod codes;
pub mod compat;
pub mod conformance;
pub mod features;
pub mod git;
pub mod lockfile_v2;
pub mod migrate;
pub mod pubgrub;
pub mod query;
pub mod registry;
pub mod semver;
pub mod spdx;
pub mod vendor;

pub use archive::{
    ArchiveEntry, ExtractionLimits, digest_file_map, extract_nxpkg_bytes, extract_nxpkg_to_cache,
    pack_directory_to_nxpkg, pack_entries_to_nxpkg, validate_safe_archive_path,
};
pub use audit::{
    AdvisoryFinding, AuditOptions, AuditReportV1, DepProvenanceItem, LicenseAuditItem,
    PermissionAuditItem, PluginAuditItem, UnsafeAuditItem, run_audit,
};
pub use cfg::{CfgExpr, TargetContext, parse_cfg_expr};
pub use codes::{
    E0120, E0803, E0805, E0806, E0807, E0815, E0816, E0817, E0823, E0833, E0834, E0835, E0836,
    E0837, E0838, E0839, E0840, E0841, E0842, E0843, E0844, E0845, E0846, E0848, I0801,
    PkgDiagnostic, PkgError, W0801, W0802, W0803, W0844,
};
pub use compat::{
    COMPAT_CHECK_SCHEMA_V1, COMPAT_MANIFEST_SCHEMA_V1, CompatAxesSummary, CompatCheckOptions,
    CompatCheckReportV1, CompatDiag, CompatManifestV1, DeprecatedApiDecl, active_compiler_version,
    check_project_compat,
};
pub use conformance::{
    CONFORMANCE_REPORT_SCHEMA_V1, ConformanceCheckResult, ConformanceReportV1,
    LocalLoopbackRegistryServer, LocalRegistryHarness, http_get_loopback,
    run_local_registry_conformance_suite, validate_registry_package_name,
};
pub use features::{ResolvedFeatures, resolve_features, resolve_package_features};
pub use git::{PinnedGitDep, is_valid_git_rev, validate_git_dependency, validate_git_parts};
pub use lockfile_v2::{
    FetchReport, ProjectResolution, ResolveProjectOptions, UpdateChange, UpdateReport,
    build_lockfile_v2, fetch_project, lockfiles_equivalent, resolve_project, update_project,
};
pub use migrate::{
    BlockedMigration, MIGRATE_REPORT_SCHEMA_V1, MigrateMode, MigrateOptions, MigrateReportV1,
    MigrationAction, rollback_migration_tx, run_migrate,
};
pub use pubgrub::{
    CandidateDep, CandidateVersion, DerivationNode, IncompatCause, Incompatibility, PatchRule,
    ResolutionResult, ResolvedPackage, SolverOptions, SourceOrigin, Term, VersionSelection,
    VersionSet, parse_publish_age_duration, solve_pubgrub,
};
pub use query::{
    DepGraphNode, DepsQueryResult, QUERY_DEPS_SCHEMA_V1, QUERY_SYMBOLS_SCHEMA_V1,
    QUERY_TARGETS_SCHEMA_V1, QueryOptions, SymbolInfo, SymbolsQueryResult, TargetInfo,
    TargetsQueryResult, query_deps, query_symbols, query_targets,
};
pub use registry::{
    AUDIT_LICENSES_SCHEMA_V1, AUDIT_REPORT_SCHEMA_V1, AdvisorySeverity, AdvisoryV1,
    DeprecationInfo, DetachedSignatureV1, IndexRootV1, LocalFileMirror,
    REGISTRY_ADVISORY_SCHEMA_V1, REGISTRY_CONFIG_SCHEMA_V1, REGISTRY_ENTRY_SCHEMA_V1,
    REGISTRY_ROOT_SCHEMA_V1, RegistryConfigV1, RegistryDepEntry, RegistryEntryV1,
    RegistryPermissions, SignatureConfigV1, SignatureStatus, TrustPolicy, advisory_feed_to_json,
    compute_advisories_sha256, compute_index_tree_sha256, constant_time_eq,
    detached_signature_to_json, hex_encode, hmac_sha256, index_root_to_json, parse_advisory_feed,
    parse_detached_signature, parse_index_root, parse_registry_config, parse_registry_entry,
    registry_config_to_json, registry_entry_to_json, resolve_file_mirror_url, sha256_bytes,
    sha256_prefixed, shard_path_for_package, sign_index_root_local, verify_detached_signature,
    verify_sha256_bytes,
};
pub use semver::{
    Comparator, PreIdent, SemVerError, Version, VersionReq, check_upper_bound_proximity,
};
pub use spdx::{SpdxExpr, evaluate_license_policy, validate_spdx_expression};
pub use vendor::{VENDOR_MANIFEST_SCHEMA_V1, VendorManifestV1, VendorOptions, vendor_project};
