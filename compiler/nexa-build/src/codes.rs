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
/// Non-`COMPLETE` partial build (`DEGRADED`, `PREVIEW_ONLY`, `FAILED`) refused for release or production emission (`RECOVERY_ENGINE.md §5`).
pub const E0850: &str = "E0850";
/// Production CAS write refused for non-`COMPLETE` build state (`RECOVERY_ENGINE.md §5.2`).
pub const E0851: &str = "E0851";
/// Package dependency cycle (shared code with the module/name family).
pub const E0120: &str = "E0120";
