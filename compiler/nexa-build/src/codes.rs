//! Stable diagnostic codes owned by the build system (`E0800–E0899`).
//!
//! Codes from `ERROR_SEMANTICS.md §4` keep their specified meaning (`E0801`
//! is reserved for codegen profile errors and is not used here). Codes
//! introduced in Phase 06 are documented in `docs/tooling/BUILD_SYSTEM.md`.

/// No `nexa.toml` manifest found at or above the requested path.
pub const E0802: &str = "E0802";
/// Manifest TOML syntax error or schema violation (e.g. missing required key).
pub const E0803: &str = "E0803";
/// Unsupported manifest `version` field value.
pub const E0804: &str = "E0804";
/// Invalid package name (must match `[a-z][a-z0-9_-]*`).
pub const E0805: &str = "E0805";
/// Invalid package version (must be valid SemVer).
pub const E0806: &str = "E0806";
/// Invalid `edition` value (only `"2027"` is supported).
pub const E0807: &str = "E0807";
/// Invalid `surface` value (expected `compact`, `pro`, or `mixed`).
pub const E0808: &str = "E0808";
/// Invalid dependency declaration (missing `path`, wrong value type, ...).
pub const E0809: &str = "E0809";
/// Invalid target declaration (`[targets]` entry or auto-discovery conflict).
pub const E0810: &str = "E0810";
/// Target source file missing (`src/main.nx`, `src/lib.nx`, explicit path).
pub const E0811: &str = "E0811";
/// Package declares no buildable target.
pub const E0812: &str = "E0812";
/// Dependency not found at its path or missing a valid manifest.
pub const E0813: &str = "E0813";
/// Invalid workspace declaration or workspace member error.
pub const E0814: &str = "E0814";
/// Invalid feature declaration or selection.
pub const E0815: &str = "E0815";
/// Lockfile drift under `--locked`.
pub const E0816: &str = "E0816";
/// Lockfile syntax or schema error.
pub const E0817: &str = "E0817";
/// Unknown or unsupported manifest key.
pub const E0818: &str = "E0818";
/// Source path escapes the package root.
pub const E0819: &str = "E0819";
/// Declarative build rule (`[[nidl]]` / `[[assets]]`) is malformed.
pub const E0820: &str = "E0820";
/// Declarative build rule failed while processing inputs.
pub const E0821: &str = "E0821";
/// Host toolchain (C compiler / archiver / linker) not found or unusable.
pub const E0822: &str = "E0822";
/// Output artifact could not be written.
pub const E0823: &str = "E0823";
/// Command-line usage error.
pub const E0824: &str = "E0824";
/// Dependency source kind requires a registry (unavailable in Phase 6).
pub const E0825: &str = "E0825";
/// Invalid value type for a manifest key.
pub const E0826: &str = "E0826";
/// Workspace member directory has no manifest.
pub const E0827: &str = "E0827";
/// Duplicate package identity in the dependency graph.
pub const E0828: &str = "E0828";
/// Duplicate target name.
pub const E0830: &str = "E0830";
/// Test harness construction failed (e.g. unsupported `#[test]` signature).
pub const E0831: &str = "E0831";
/// Build cache / CAS I/O error.
pub const E0832: &str = "E0832";
/// Package identity conflict (`PACKAGE_MANAGER.md §13.2`).
pub const E0833: &str = "E0833";
/// PubGrub dependency resolution conflict with derivation-tree explanation (`PACKAGE_MANAGER.md §13.2`).
pub const E0834: &str = "E0834";
/// Offline resolution failure — required package or index missing (`PACKAGE_MANAGER.md §13.2`).
pub const E0835: &str = "E0835";
/// Unpinned git dependency — immutable 40-hex commit `rev` required (`PACKAGE_MANAGER.md §13.2`).
pub const E0836: &str = "E0836";
/// Integrity / SHA-256 checksum mismatch (`PACKAGE_MANAGER.md §13.2`).
pub const E0837: &str = "E0837";
/// Archive extraction security violation (tar-slip, absolute path, escaping symlink, special file, or decompression bomb limit) (`PACKAGE_MANAGER.md §13.2`).
pub const E0838: &str = "E0838";
/// Yanked package version rejected during resolution or under `--deny-yanked` (`PACKAGE_MANAGER.md §13.2`).
pub const E0839: &str = "E0839";
/// Signature / registry trust policy failure (missing, invalid, rolled back, or expired) (`PACKAGE_MANAGER.md §13.2`).
pub const E0840: &str = "E0840";
/// Invalid platform / `cfg(...)` dependency predicate (`PACKAGE_MANAGER.md §13.2`).
pub const E0841: &str = "E0841";
/// License metadata error — invalid SPDX expression or missing license on registry package (`PACKAGE_MANAGER.md §13.2`).
pub const E0842: &str = "E0842";
/// Security advisory or audit policy violation (`PACKAGE_MANAGER.md §13.2`).
pub const E0843: &str = "E0843";
/// Plugin permission denied (undeclared `fs_read`, `fs_write`, `net`, `env`, or `propose_patch`; `PLUGIN_SECURITY.md §9`).
pub const E0844: &str = "E0844";
/// Plugin resource limit exceeded (memory, fuel, wall timeout, host-call cap, output cap; `PLUGIN_SECURITY.md §9`).
pub const E0845: &str = "E0845";
/// Plugin trust / signature / ABI mismatch, revoked, or sandbox engine unavailable (`PLUGIN_SECURITY.md §9`).
pub const E0846: &str = "E0846";
/// Deprecated package or version resolved (`REGISTRY_SECURITY.md §7.2`).
pub const W0844: &str = "W0844";
/// Debug Adapter Protocol (`DAP`), native CPU `perf`, heap profiler, or simulated preview
/// profiler requested on a target/host where the capability is unavailable or restricted
/// (`ADR-0045`, `LSP_DEBUGGER_PROFILER.md §4.2, §5.2`).
pub const E0847: &str = "E0847";
/// Deprecated symbol, API, or CLI flag used (`COMPATIBILITY_STRATEGY.md §6.5`).
pub const W0801: &str = "W0801";
/// Adapter or dependency version near end of declared compatibility range (`COMPATIBILITY_STRATEGY.md §6.5`).
pub const W0802: &str = "W0802";
/// Surface or edition idiom deprecation (`COMPATIBILITY_STRATEGY.md §6.5`).
pub const W0803: &str = "W0803";
/// Deterministic reversible migration available (`COMPATIBILITY_STRATEGY.md §6.5`).
pub const I0801: &str = "I0801";
/// Compatibility, edition, or registry protocol violation (`COMPATIBILITY_STRATEGY.md §6.5`).
pub const E0848: &str = "E0848";
/// Non-`COMPLETE` partial build (`DEGRADED`, `PREVIEW_ONLY`, `FAILED`) refused for release or production emission (`RECOVERY_ENGINE.md §5`).
pub const E0850: &str = "E0850";
/// Production CAS write refused for non-`COMPLETE` build state (`RECOVERY_ENGINE.md §5.2`).
pub const E0851: &str = "E0851";
/// Package dependency cycle (shared code with the module/name family).
pub const E0120: &str = "E0120";
