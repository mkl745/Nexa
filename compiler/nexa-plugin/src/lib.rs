//! Optional Nexa Plugin Security & Host Boundary (`PLUGIN_SECURITY.md`, `ADR-0046`).
//!
//! Crate `nexa-plugin` is strictly optional and has ZERO external crates.io dependencies
//! (`#![forbid(unsafe_code)]`, non-default `wasmtime-backend = []` feature). Minimal runtime
//! profiles (`nxr-core`), `nexa-build`, and default `nexa` CLI builds do NOT depend on
//! `nexa-plugin` or Wasmtime.
//!
//! # Honest Execution Boundary (`OQ-PLG-01`)
//!
//! - Wasmtime / WASI 0.3 execution is NOT vendored in offline builds; [`wasm_validate::WasmtimeWasi03Engine`]
//!   ALWAYS fails closed with `E0846` (`PLG_ENGINE_UNAVAILABLE`) and never fabricates WASI 0.3 execution.
//! - [`wasm_validate::validate_wasm_binary`] validates WebAssembly Core Module v1 (`\0asm\x01\x00\x00\x00`)
//!   and Component Model v1 (`\0asm\x0d\x00\x01\x00`) binaries without unsafe code.
//! - [`wasm_validate::ReferenceCoreWasmSandbox`] provides a bounded, isolated, fuel-metered,
//!   zero-shared-memory Core Wasm 1.0 reference interpreter that routes every host call strictly
//!   through [`broker::CapabilityBroker`].

#![forbid(unsafe_code)]
#![deny(missing_docs)]
#![warn(missing_debug_implementations)]

pub mod audit;
pub mod broker;
pub mod codes;
pub mod host;
pub mod limits;
pub mod manifest;
pub mod trust;
pub mod wasm_validate;

pub use audit::{
    PLUGIN_AUDIT_REL_PATH, PLUGIN_AUDIT_SCHEMA_V1, PluginAuditEvent, PluginAuditLog,
    PluginAuditSummaryV1, current_epoch_secs, summarize_plugin_audit_log,
};
pub use broker::{
    BrokerAuditRecord, CapabilityBroker, ValidatedPatchProposal, format_permissions_brief,
    is_forbidden_direct_write_path, is_secret_file_path, matches_glob, redact_secrets,
};
pub use codes::{E0844, E0845, E0846, PluginError};
pub use host::{
    LoadPluginRequest, LoadedPluginHandle, PLUGIN_REVOCATION_SCHEMA_V1, PluginRevocationEntry,
    PluginRevocationListV1, PluginRevocationSet, PluginSessionManager, RevocationReason,
    RevocationVerdict, RevokedDigestEntry, RevokedPublisherEntry,
};
pub use limits::{InvocationBudget, LimitsObserved};
pub use manifest::{
    ClockPolicy, DEFAULT_BUILD_EXT_WALL_MS, DEFAULT_INTERACTIVE_WALL_MS, DEFAULT_MAX_DIAGNOSTICS,
    DEFAULT_MAX_FUEL, DEFAULT_MAX_HOST_CALLS, DEFAULT_MAX_MEMORY_BYTES, DEFAULT_MAX_OUTPUT_BYTES,
    DEFAULT_MAX_PAYLOAD_DEPTH, HARD_MAX_MEMORY_BYTES, HARD_MAX_PAYLOAD_DEPTH, HARD_MAX_WALL_MS,
    PLUGIN_HOST_ABI_V1, PLUGIN_MANIFEST_SCHEMA_V1, PluginClass, PluginLimits, PluginManifestV1,
    PluginPermissions, RandomPolicy, StrictJson as JsonValue, active_nexa_version,
    parse_json_strict, parse_plugin_manifest_json,
};
pub use trust::{
    ApprovedLocalPluginEntry, PLUGIN_SIG_ALG_HMAC_SHA256, PLUGIN_TRUST_STORE_SCHEMA_V1,
    PluginSignatureEvidence, PluginTrustStoreV1, PluginTrustTier, RuntimeProfile, TrustEvaluation,
    parse_plugin_trust_store_json, permissions_subset_of, pin_plugin_in_lockfile,
    sign_plugin_digest_local, verify_plugin_lock_pin,
};
pub use wasm_validate::{
    AllowedHostImport, CoreWasmImportSpec, CoreWasmModuleSpec, ReferenceCoreWasmSandbox,
    SandboxExecutionOutput, WASM_COMPONENT_V1_VERSION, WASM_CORE_V1_VERSION, WASM_MAGIC,
    WasmFormat, WasmValidationReport, WasmtimeWasi03Engine, build_core_wasm_module,
    validate_wasm_binary,
};

/// Active Nexa compiler parsed SemVer `Version`.
#[must_use]
pub fn active_nexa_semver() -> nexa_pkg::semver::Version {
    nexa_pkg::semver::Version::parse(active_nexa_version())
        .unwrap_or_else(|_| nexa_pkg::semver::Version::new(0, 1, 0))
}
