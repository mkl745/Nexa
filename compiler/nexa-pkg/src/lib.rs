//! Nexa Package Manager, Clean-Room CDCL PubGrub Solver, `nexa-index/v1` Local
//! Mirror Client, `nexa.lock` v2, and Workstream 8 Compatibility & Migration
//! (Phase 11 — `11E-pkg`).
//!
//! Normative basis: `docs/tooling/PACKAGE_MANAGER.md`, `docs/tooling/REGISTRY_SECURITY.md`,
//! `docs/specification/COMPATIBILITY_STRATEGY.md`, `ADR-0015`, `ADR-0044`, `ADR-0009`,
//! `ADR-0034`, `ADR-0042`, `ADR-0043`.
//!
//! # Non-Operation Boundary (`ADR-0044 §5`)
//!
//! This crate implements the local client, resolver, lockfile v2, hardened archive
//! extractor, audit/query, and compatibility/migration tooling exclusively against
//! local `file://` mirror fixtures and local filesystem workspaces. **No public Nexa
//! registry service is created, deployed, or authorized.**

#![forbid(unsafe_code)]
#![warn(missing_debug_implementations)]

pub mod cfg;
pub mod codes;
pub mod features;
pub mod git;
pub mod semver;
pub mod spdx;

pub use cfg::{CfgExpr, CfgKey, TargetContext, parse_cfg_expr};
pub use codes::{PkgError, *};
pub use features::{ResolvedFeatures, resolve_package_features, validate_feature_cycles};
pub use git::{PinnedGitDep, validate_git_dependency, validate_git_parts};
pub use semver::{Comparator, PreIdent, SemVerError, Version, VersionReq, is_near_upper_bound};
pub use spdx::{
    KNOWN_SPDX_EXCEPTIONS, KNOWN_SPDX_LICENSE_IDS, SpdxExpr, evaluate_license_policy,
    validate_spdx_expression,
};
