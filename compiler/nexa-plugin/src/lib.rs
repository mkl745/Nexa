//! Optional Nexa plugin security host & capability broker (`W9`, Phase 11G, `ADR-0046`).
//!
//! # Architecture & Honesty Boundaries
//!
//! This crate implements the normative security architecture in `docs/tooling/PLUGIN_SECURITY.md`
//! and `ADR-0046`:
//!
//! - **Optional & zero core contamination (`Contract §6`, `ADR-0006`):** Pure Rust
//!   (`#![forbid(unsafe_code)]`), zero external crates.io dependencies, optional Cargo feature
//!   `wasmtime-backend` disabled by default. `runtime/nexa-runtime-core` (`nxr-core`) and
//!   `nexa-build` take zero dependency on this crate.
//! - **No fabricated Wasmtime / WASI 0.3 execution claims (`OQ-PLG-01`):**
//!   See `docs/release/WASMTIME_FEASIBILITY_REVIEW_OQ_PLG_01.md`. Production Wasmtime/WASI 0.3
//!   Component Model execution is NOT vendored in this offline build (`wasmtime_runtime_available: false`,
//!   `wasi03_component_execution: false`) and fails closed with `E0846` (`PLG_ENGINE_UNAVAILABLE`).
//! - **Defense in depth (`PLUGIN_SECURITY.md §3.2`):** Sandboxing alone does not eliminate all
//!   security risks. This crate enforces a deny-by-default capability broker, canonical path/symlink
//!   containment, secret redaction, host-enforced resource ceilings, closed 4-tier trust/signature
//!   policy, append-only `nexa.plugin.audit/v1` logs, and fail-closed `nexa.plugin.revocation/v1`
//!   with mid-session teardown — explicitly documenting all six residual risks (`§3.2`) and
//!   keeping `OQ-PLG-02` (OS-level Landlock/seccomp) OPEN.

#![forbid(unsafe_code)]
#![deny(missing_docs)]
#![warn(missing_debug_implementations)]

pub mod codes;
pub mod manifest;

pub use codes::{E0844, E0845, E0846, PluginError};
pub use manifest::{
    ClockPolicy, DEFAULT_BUILD_EXT_WALL_MS, DEFAULT_INTERACTIVE_WALL_MS, DEFAULT_MAX_DIAGNOSTICS,
    DEFAULT_MAX_FUEL, DEFAULT_MAX_HOST_CALLS, DEFAULT_MAX_MEMORY_BYTES, DEFAULT_MAX_OUTPUT_BYTES,
    DEFAULT_MAX_PAYLOAD_DEPTH, HARD_MAX_MEMORY_BYTES, HARD_MAX_PAYLOAD_DEPTH, HARD_MAX_WALL_MS,
    PLUGIN_HOST_ABI_V1, PLUGIN_MANIFEST_SCHEMA_V1, PluginClass, PluginLimits, PluginManifestV1,
    PluginPermissions, RandomPolicy, StrictJson, active_nexa_version, dedup_sorted_strings,
    is_secret_env_name, json_escape, json_str_array, parse_json_strict, parse_plugin_manifest_json,
};
