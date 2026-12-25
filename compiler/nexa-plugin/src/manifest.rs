//! Plugin manifest schema (`nexa.plugin.manifest/v1`), strict JSON parsing (T7),
//! compatibility checks (`PLUGIN_SECURITY.md §2.2, §4, §5`), and deterministic
//! canonical JSON serialization.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use nexa_pkg::{Version, VersionReq};

use crate::codes::PluginError;

/// Normative plugin manifest schema identifier (`PLUGIN_SECURITY.md §2.2`).
pub const PLUGIN_MANIFEST_SCHEMA_V1: &str = "nexa.plugin.manifest/v1";

/// Normative host ABI identifier (`PLUGIN_SECURITY.md §5.1`).
pub const PLUGIN_HOST_ABI_V1: &str = "nexa.plugin.abi/v1";

/// Default linear memory ceiling: 64 MiB (`PLUGIN_SECURITY.md §4`).
pub const DEFAULT_MAX_MEMORY_BYTES: usize = 64 * 1024 * 1024;
/// Hard upper ceiling on declared linear memory: 256 MiB.
pub const HARD_MAX_MEMORY_BYTES: usize = 256 * 1024 * 1024;
/// Default instruction fuel ceiling: 500,000,000 Wasm instructions (`PLUGIN_SECURITY.md §4`).
pub const DEFAULT_MAX_FUEL: u64 = 500_000_000;
/// Default wall-clock epoch timeout for build extensions: 5,000 ms (`PLUGIN_SECURITY.md §4`).
pub const DEFAULT_BUILD_EXT_WALL_MS: u64 = 5_000;
/// Default wall-clock epoch timeout for interactive tooling/LSP/Studio plugins: 2,000 ms (`PLUGIN_SECURITY.md §4`).
pub const DEFAULT_INTERACTIVE_WALL_MS: u64 = 2_000;
/// Hard upper ceiling on wall-clock timeout: 60,000 ms.
pub const HARD_MAX_WALL_MS: u64 = 60_000;
/// Default host-broker call ceiling per invocation: 10,000 (`PLUGIN_SECURITY.md §4`).
pub const DEFAULT_MAX_HOST_CALLS: u64 = 10_000;
/// Default output byte ceiling: 16 MiB (`PLUGIN_SECURITY.md §4`).
pub const DEFAULT_MAX_OUTPUT_BYTES: usize = 16 * 1024 * 1024;
/// Default diagnostic count ceiling per invocation: 256 (`PLUGIN_SECURITY.md §4`).
pub const DEFAULT_MAX_DIAGNOSTICS: usize = 256;
/// Default maximum JSON/WIT payload nesting depth: 64 (`PLUGIN_SECURITY.md §4`, Threat T7).
pub const DEFAULT_MAX_PAYLOAD_DEPTH: usize = 64;
/// Hard upper ceiling on JSON nesting depth (`PLUGIN_SECURITY.md §4`).
pub const HARD_MAX_PAYLOAD_DEPTH: usize = 64;

/// Plugin class separating trust boundaries (`PLUGIN_SECURITY.md §2.1`).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub enum PluginClass {
    /// Sandboxed Wasm build extension (`[[build_extensions]]` in `nexa.toml`).
    BuildExtension,
    /// Sandboxed Wasm tooling / Agent / LSP / Studio plugin.
    Tooling,
    /// Opt-in runtime application plugin (`nxr-plugin` host profile, excluded from `nxr-core`).
    Runtime,
}

impl PluginClass {
    /// Canonical manifest spelling and WIT world segment.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::BuildExtension => "build-extension",
            Self::Tooling => "tooling",
            Self::Runtime => "runtime",
        }
    }

    /// Parses canonical class identifier.
    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "build-extension" => Some(Self::BuildExtension),
            "tooling" => Some(Self::Tooling),
            "runtime" => Some(Self::Runtime),
            _ => None,
        }
    }

    /// Default wall-clock timeout in milliseconds (`PLUGIN_SECURITY.md §4`).
    #[must_use]
    pub const fn default_wall_ms(self) -> u64 {
        match self {
            Self::BuildExtension => DEFAULT_BUILD_EXT_WALL_MS,
            Self::Tooling | Self::Runtime => DEFAULT_INTERACTIVE_WALL_MS,
        }
    }
}

/// Clock capability policy (`PLUGIN_SECURITY.md §2.2`).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ClockPolicy {
    /// Deterministic logical counter (default; no wall clock exposed).
    #[default]
    Logical,
    /// Host wall-clock access (must be explicitly granted; never default).
    Wall,
}

impl ClockPolicy {
    /// Canonical string spelling.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Logical => "logical",
            Self::Wall => "wall",
        }
    }

    /// Parses canonical string spelling.
    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "logical" => Some(Self::Logical),
            "wall" => Some(Self::Wall),
            _ => None,
        }
    }
}

/// Randomness capability policy (`PLUGIN_SECURITY.md §2.2`).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum RandomPolicy {
    /// Deterministic seeded PRNG (default; reproducible).
    #[default]
    Seeded,
    /// OS entropy source (must be explicitly granted; never default).
    Os,
}

impl RandomPolicy {
    /// Canonical string spelling.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Seeded => "seeded",
            Self::Os => "os",
        }
    }

    /// Parses canonical string spelling.
    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "seeded" => Some(Self::Seeded),
            "os" => Some(Self::Os),
            _ => None,
        }
    }
}

/// Explicit minimal permissions block in `nexa.plugin.manifest/v1` (deny-by-default, `ADR-0046 §3`).
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct PluginPermissions {
    /// Allowed relative read globs under workspace root (default empty `[]`).
    pub fs_read: Vec<String>,
    /// Allowed relative write output globs under workspace root (default empty `[]`; NEVER `.nx` user source).
    pub fs_write: Vec<String>,
    /// Allowed `host:port` network targets (default empty `[]`; ALWAYS empty for `build-extension`).
    pub net: Vec<String>,
    /// Allowed environment variable names (default empty `[]`; ALWAYS empty for `build-extension`).
    pub env: Vec<String>,
    /// Clock capability (`logical` by default).
    pub clock: ClockPolicy,
    /// Randomness capability (`seeded` by default).
    pub random: RandomPolicy,
    /// Whether emitting structured diagnostics is permitted (default `false` until declared).
    pub diagnostics: bool,
    /// Whether submitting structured `nexa.semantic_edit.op/v1` proposals is permitted (default `false`).
    pub propose_patch: bool,
}

impl PluginPermissions {
    /// Renders canonical sorted active permission strings for audit logs (`PLUGIN_SECURITY.md §7`).
    #[must_use]
    pub fn canonical_active_list(&self) -> Vec<String> {
        let mut out = Vec::new();
        for g in &self.fs_read {
            out.push(format!("fs_read:{g}"));
        }
        for g in &self.fs_write {
            out.push(format!("fs_write:{g}"));
        }
        for n in &self.net {
            out.push(format!("net:{n}"));
        }
        for e in &self.env {
            out.push(format!("env:{e}"));
        }
        out.push(format!("clock:{}", self.clock.as_str()));
        out.push(format!("random:{}", self.random.as_str()));
        if self.diagnostics {
            out.push("diagnostics:true".to_string());
        }
        if self.propose_patch {
            out.push("propose_patch:true".to_string());
        }
        out.sort();
        out
    }
}

/// Normative host-enforced resource ceilings per plugin invocation (`PLUGIN_SECURITY.md §4`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PluginLimits {
    /// Linear memory ceiling in bytes (default 64 MiB, hard ceiling 256 MiB).
    pub max_memory_bytes: usize,
    /// Instruction fuel ceiling (default 500,000,000).
    pub max_fuel: u64,
    /// Wall-clock liveness timeout in milliseconds (5,000 ms build ext / 2,000 ms interactive).
    pub max_wall_ms: u64,
    /// Host-broker call ceiling per invocation (default 10,000).
    pub max_host_calls: u64,
    /// Maximum emitted output bytes per invocation (default 16 MiB).
    pub max_output_bytes: usize,
    /// Maximum diagnostic count per invocation (default 256).
    pub max_diagnostics: usize,
    /// Maximum WIT / JSON nesting depth across host boundary (default 64, hard ceiling 64).
    pub max_payload_depth: usize,
}

impl Default for PluginLimits {
    fn default() -> Self {
        Self {
            max_memory_bytes: DEFAULT_MAX_MEMORY_BYTES,
            max_fuel: DEFAULT_MAX_FUEL,
            max_wall_ms: DEFAULT_BUILD_EXT_WALL_MS,
            max_host_calls: DEFAULT_MAX_HOST_CALLS,
            max_output_bytes: DEFAULT_MAX_OUTPUT_BYTES,
            max_diagnostics: DEFAULT_MAX_DIAGNOSTICS,
            max_payload_depth: DEFAULT_MAX_PAYLOAD_DEPTH,
        }
    }
}

/// Parsed and validated `nexa.plugin.manifest/v1` document (`PLUGIN_SECURITY.md §2.2`).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PluginManifestV1 {
    /// Schema identifier (`nexa.plugin.manifest/v1`).
    pub schema: String,
    /// Unique plugin identifier (ASCII reverse-DNS or slug).
    pub id: String,
    /// Human-readable plugin name.
    pub name: String,
    /// Strict SemVer 2.0 plugin version.
    pub version: String,
    /// Plugin trust-boundary class.
    pub plugin_class: PluginClass,
    /// Declared host ABI (`nexa.plugin.abi/v1`).
    pub host_abi: String,
    /// Supported Nexa compiler SemVer range (e.g. `>=0.1.0, <0.3.0`).
    pub nexa_compat: String,
    /// Declared WIT world (e.g. `nexa:plugin/build-extension@0.1.0`).
    pub wit_world: String,
    /// Pinned SHA-256 digest of the `.wasm` binary (`sha256:<64-hex>`).
    pub wasm_sha256: String,
    /// Explicit minimal permissions (deny-by-default).
    pub permissions: PluginPermissions,
    /// Explicit resource ceilings.
    pub limits: PluginLimits,
}

impl PluginManifestV1 {
    /// Validates this manifest against the active Nexa compiler version and all
    /// normative security, ABI, WIT, class, and ceiling rules (`PLUGIN_SECURITY.md §2–§5`).
    ///
    /// # Errors
    /// Returns [`PluginError`] with `E0844` or `E0846` on any violation.
    pub fn validate(&self, active_nexa_version: &str) -> Result<(), PluginError> {
        if self.schema != PLUGIN_MANIFEST_SCHEMA_V1 {
            return Err(PluginError::policy_blocked(
                "PLG_INVALID_MANIFEST",
                format!(
                    "unsupported plugin manifest schema `{}` (expected `{PLUGIN_MANIFEST_SCHEMA_V1}`)",
                    self.schema
                ),
            ));
        }
        validate_plugin_id(&self.id)?;
        if self.name.trim().is_empty() || self.name.len() > 128 || self.name.contains('\0') {
            return Err(PluginError::policy_blocked(
                "PLG_INVALID_MANIFEST",
                "plugin `name` must be non-empty, <= 128 bytes, and free of NUL bytes",
            ));
        }
        Version::parse(&self.version).map_err(|e| {
            PluginError::policy_blocked(
                "PLG_INVALID_MANIFEST",
                format!("invalid plugin SemVer `version` `{}`: {e}", self.version),
            )
        })?;
        if self.host_abi != PLUGIN_HOST_ABI_V1 {
            return Err(PluginError::policy_blocked(
                "PLG_ABI_MISMATCH",
                format!(
                    "plugin `{}` declares incompatible `host_abi` `{}` (host supports `{PLUGIN_HOST_ABI_V1}`)",
                    self.id, self.host_abi
                ),
            ));
        }
        validate_nexa_compat(&self.id, &self.nexa_compat, active_nexa_version)?;
        validate_wit_world(&self.id, self.plugin_class, &self.wit_world)?;
        validate_wasm_sha256_format(&self.id, &self.wasm_sha256)?;
        validate_permissions_for_class(self.plugin_class, &self.permissions)?;
        validate_limits(&self.id, &self.limits)?;
        Ok(())
    }

    /// Computes canonical `sha256:<64-hex>` digest over [`Self::to_json`].
    #[must_use]
    pub fn canonical_sha256(&self) -> String {
        nexa_pkg::sha256_prefixed(self.to_json().as_bytes())
    }

    /// Deterministic canonical JSON serialization (`PLUGIN_SECURITY.md §2.2`).
    #[must_use]
    pub fn to_json(&self) -> String {
        format!(
            "{{\"host_abi\":\"{}\",\"id\":\"{}\",\"limits\":{{\"max_diagnostics\":{},\"max_fuel\":{},\"max_host_calls\":{},\"max_memory_bytes\":{},\"max_output_bytes\":{},\"max_payload_depth\":{},\"max_wall_ms\":{}}},\"name\":\"{}\",\"nexa_compat\":\"{}\",\"permissions\":{{\"clock\":\"{}\",\"diagnostics\":{},\"env\":{},\"fs_read\":{},\"fs_write\":{},\"net\":{},\"propose_patch\":{},\"random\":\"{}\"}},\"plugin_class\":\"{}\",\"schema\":\"{}\",\"version\":\"{}\",\"wasm_sha256\":\"{}\",\"wit_world\":\"{}\"}}",
            json_escape(&self.host_abi),
            json_escape(&self.id),
            self.limits.max_diagnostics,
            self.limits.max_fuel,
            self.limits.max_host_calls,
            self.limits.max_memory_bytes,
            self.limits.max_output_bytes,
            self.limits.max_payload_depth,
            self.limits.max_wall_ms,
            json_escape(&self.name),
            json_escape(&self.nexa_compat),
            self.permissions.clock.as_str(),
            self.permissions.diagnostics,
            json_str_array(&self.permissions.env),
            json_str_array(&self.permissions.fs_read),
            json_str_array(&self.permissions.fs_write),
            json_str_array(&self.permissions.net),
            self.permissions.propose_patch,
            self.permissions.random.as_str(),
            self.plugin_class.as_str(),
            json_escape(&self.schema),
            json_escape(&self.version),
            json_escape(&self.wasm_sha256),
            json_escape(&self.wit_world),
        )
    }
}

/// Parses and strictly validates a `nexa.plugin.manifest/v1` JSON document against `active_nexa_version`.
///
/// Enforces Threat T7 strict JSON decoding: valid UTF-8, maximum nesting depth `<= 64`,
/// duplicate-key rejection, and fail-closed schema validation (`E0844` / `E0846`).
///
/// # Errors
/// Returns [`PluginError`] with `E0844` or `E0846`.
pub fn parse_plugin_manifest_json(
    bytes: &[u8],
    active_nexa_version: &str,
) -> Result<PluginManifestV1, PluginError> {
    let text = std::str::from_utf8(bytes).map_err(|_| {
        PluginError::policy_blocked("PLG_INVALID_PAYLOAD", "plugin manifest is not valid UTF-8")
    })?;
    let val = parse_json_strict(text, HARD_MAX_PAYLOAD_DEPTH)?;
    let obj = val.as_obj().ok_or_else(|| {
        PluginError::policy_blocked(
            "PLG_INVALID_MANIFEST",
            "plugin manifest root must be a JSON object",
        )
    })?;

    const ALLOWED_TOP: &[&str] = &[
        "schema",
        "id",
        "name",
        "version",
        "plugin_class",
        "host_abi",
        "nexa_compat",
        "wit_world",
        "wasm_sha256",
        "permissions",
        "limits",
    ];
    for key in obj.keys() {
        if !ALLOWED_TOP.contains(&key.as_str()) {
            return Err(PluginError::policy_blocked(
                "PLG_INVALID_MANIFEST",
                format!("unknown plugin manifest top-level key `{key}`"),
            ));
        }
    }

    let req_str = |key: &str| -> Result<String, PluginError> {
        obj.get(key)
            .and_then(StrictJson::as_str)
            .map(str::to_string)
            .ok_or_else(|| {
                PluginError::policy_blocked(
                    "PLG_INVALID_MANIFEST",
                    format!("plugin manifest missing required string `{key}`"),
                )
            })
    };

    let schema = req_str("schema")?;
    let id = req_str("id")?;
    let name = req_str("name")?;
    let version = req_str("version")?;
    let class_str = req_str("plugin_class")?;
    let plugin_class = PluginClass::parse(&class_str).ok_or_else(|| {
        PluginError::policy_blocked(
            "PLG_INVALID_MANIFEST",
            format!(
                "invalid `plugin_class` `{class_str}` (expected `build-extension`, `tooling`, or `runtime`)"
            ),
        )
    })?;
    let host_abi = req_str("host_abi")?;
    let nexa_compat = req_str("nexa_compat")?;
    let wit_world = req_str("wit_world")?;
    let wasm_sha256 = req_str("wasm_sha256")?;

    // Permissions block: deny-by-default if omitted or partially declared.
    let permissions = if let Some(pval) = obj.get("permissions") {
        let pobj = pval.as_obj().ok_or_else(|| {
            PluginError::policy_blocked(
                "PLG_INVALID_MANIFEST",
                "`permissions` must be a JSON object",
            )
        })?;
        const ALLOWED_PERMS: &[&str] = &[
            "fs_read",
            "fs_write",
            "net",
            "env",
            "clock",
            "random",
            "diagnostics",
            "propose_patch",
        ];
        for k in pobj.keys() {
            if !ALLOWED_PERMS.contains(&k.as_str()) {
                return Err(PluginError::policy_blocked(
                    "PLG_INVALID_MANIFEST",
                    format!("unknown `permissions` key `{k}`"),
                ));
            }
        }
        let str_list = |k: &str| -> Result<Vec<String>, PluginError> {
            match pobj.get(k) {
                None => Ok(Vec::new()),
                Some(v) => {
                    let arr = v.as_arr().ok_or_else(|| {
                        PluginError::policy_blocked(
                            "PLG_INVALID_MANIFEST",
                            format!("`permissions.{k}` must be a JSON array of strings"),
                        )
                    })?;
                    let mut out = Vec::with_capacity(arr.len());
                    for item in arr {
                        let s = item.as_str().ok_or_else(|| {
                            PluginError::policy_blocked(
                                "PLG_INVALID_MANIFEST",
                                format!("`permissions.{k}` elements must be strings"),
                            )
                        })?;
                        out.push(s.to_string());
                    }
                    Ok(out)
                }
            }
        };
        let clock = match pobj.get("clock") {
            None => ClockPolicy::Logical,
            Some(v) => {
                let s = v.as_str().ok_or_else(|| {
                    PluginError::policy_blocked(
                        "PLG_INVALID_MANIFEST",
                        "`permissions.clock` must be a string (`logical`|`wall`)",
                    )
                })?;
                ClockPolicy::parse(s).ok_or_else(|| {
                    PluginError::policy_blocked(
                        "PLG_INVALID_MANIFEST",
                        format!("invalid `permissions.clock` `{s}` (expected `logical`|`wall`)"),
                    )
                })?
            }
        };
        let random = match pobj.get("random") {
            None => RandomPolicy::Seeded,
            Some(v) => {
                let s = v.as_str().ok_or_else(|| {
                    PluginError::policy_blocked(
                        "PLG_INVALID_MANIFEST",
                        "`permissions.random` must be a string (`seeded`|`os`)",
                    )
                })?;
                RandomPolicy::parse(s).ok_or_else(|| {
                    PluginError::policy_blocked(
                        "PLG_INVALID_MANIFEST",
                        format!("invalid `permissions.random` `{s}` (expected `seeded`|`os`)"),
                    )
                })?
            }
        };
        let bool_field = |k: &str| -> Result<bool, PluginError> {
            match pobj.get(k) {
                None => Ok(false),
                Some(v) => v.as_bool().ok_or_else(|| {
                    PluginError::policy_blocked(
                        "PLG_INVALID_MANIFEST",
                        format!("`permissions.{k}` must be a boolean"),
                    )
                }),
            }
        };
        PluginPermissions {
            fs_read: str_list("fs_read")?,
            fs_write: str_list("fs_write")?,
            net: str_list("net")?,
            env: str_list("env")?,
            clock,
            random,
            diagnostics: bool_field("diagnostics")?,
            propose_patch: bool_field("propose_patch")?,
        }
    } else {
        PluginPermissions::default()
    };

    // Limits block: defaults scaled cleanly to `plugin_class.default_wall_ms()`.
    let mut limits = PluginLimits {
        max_wall_ms: plugin_class.default_wall_ms(),
        ..PluginLimits::default()
    };
    if let Some(lval) = obj.get("limits") {
        let lobj = lval.as_obj().ok_or_else(|| {
            PluginError::policy_blocked("PLG_INVALID_MANIFEST", "`limits` must be a JSON object")
        })?;
        const ALLOWED_LIMITS: &[&str] = &[
            "max_memory_bytes",
            "max_fuel",
            "max_wall_ms",
            "max_host_calls",
            "max_output_bytes",
            "max_diagnostics",
            "max_payload_depth",
        ];
        for k in lobj.keys() {
            if !ALLOWED_LIMITS.contains(&k.as_str()) {
                return Err(PluginError::policy_blocked(
                    "PLG_INVALID_MANIFEST",
                    format!("unknown `limits` key `{k}`"),
                ));
            }
        }
        let u64_field = |k: &str, current: u64| -> Result<u64, PluginError> {
            match lobj.get(k) {
                None => Ok(current),
                Some(v) => v.as_u64().ok_or_else(|| {
                    PluginError::policy_blocked(
                        "PLG_INVALID_MANIFEST",
                        format!("`limits.{k}` must be a non-negative integer"),
                    )
                }),
            }
        };
        limits.max_memory_bytes = usize::try_from(u64_field(
            "max_memory_bytes",
            limits.max_memory_bytes as u64,
        )?)
        .map_err(|_| {
            PluginError::policy_blocked(
                "PLG_INVALID_MANIFEST",
                "`limits.max_memory_bytes` overflows usize",
            )
        })?;
        limits.max_fuel = u64_field("max_fuel", limits.max_fuel)?;
        limits.max_wall_ms = u64_field("max_wall_ms", limits.max_wall_ms)?;
        limits.max_host_calls = u64_field("max_host_calls", limits.max_host_calls)?;
        limits.max_output_bytes = usize::try_from(u64_field(
            "max_output_bytes",
            limits.max_output_bytes as u64,
        )?)
        .map_err(|_| {
            PluginError::policy_blocked(
                "PLG_INVALID_MANIFEST",
                "`limits.max_output_bytes` overflows usize",
            )
        })?;
        limits.max_diagnostics =
            usize::try_from(u64_field("max_diagnostics", limits.max_diagnostics as u64)?).map_err(
                |_| {
                    PluginError::policy_blocked(
                        "PLG_INVALID_MANIFEST",
                        "`limits.max_diagnostics` overflows usize",
                    )
                },
            )?;
        limits.max_payload_depth = usize::try_from(u64_field(
            "max_payload_depth",
            limits.max_payload_depth as u64,
        )?)
        .map_err(|_| {
            PluginError::policy_blocked(
                "PLG_INVALID_MANIFEST",
                "`limits.max_payload_depth` overflows usize",
            )
        })?;
    }

    let manifest = PluginManifestV1 {
        schema,
        id,
        name,
        version,
        plugin_class,
        host_abi,
        nexa_compat,
        wit_world,
        wasm_sha256,
        permissions,
        limits,
    };
    manifest.validate(active_nexa_version)?;
    Ok(manifest)
}

/// Validates a plugin identifier: ASCII `[a-zA-Z0-9][a-zA-Z0-9._-]{0,127}`, no `..`, no native ext.
fn validate_plugin_id(id: &str) -> Result<(), PluginError> {
    if id.is_empty() || id.len() > 128 || !id.is_ascii() {
        return Err(PluginError::policy_blocked(
            "PLG_INVALID_MANIFEST",
            format!("invalid plugin id `{id}`: must be 1..=128 ASCII characters"),
        ));
    }
    if id.contains("..") || id.contains('/') || id.contains('\\') || id.contains('\0') {
        return Err(PluginError::policy_blocked(
            "PLG_INVALID_MANIFEST",
            format!("invalid plugin id `{id}`: path separators and `..` are forbidden"),
        ));
    }
    let mut chars = id.chars();
    let first = chars.next().unwrap_or('0');
    if !first.is_ascii_alphanumeric() {
        return Err(PluginError::policy_blocked(
            "PLG_INVALID_MANIFEST",
            format!("invalid plugin id `{id}`: must begin with ASCII alphanumeric"),
        ));
    }
    if !chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_')) {
        return Err(PluginError::policy_blocked(
            "PLG_INVALID_MANIFEST",
            format!("invalid plugin id `{id}`: only ASCII `[a-zA-Z0-9._-]` allowed"),
        ));
    }
    let lower = id.to_ascii_lowercase();
    if lower.ends_with(".so") || lower.ends_with(".dll") || lower.ends_with(".dylib") {
        return Err(PluginError::policy_blocked(
            "PLG_INVALID_MANIFEST",
            format!(
                "plugin id `{id}` references native library — in-process native plugins are forbidden (`ADR-0007`, `ADR-0046`)"
            ),
        ));
    }
    Ok(())
}

/// Validates `nexa_compat` SemVer range against the active Nexa compiler version (`PLUGIN_SECURITY.md §5.3`).
fn validate_nexa_compat(
    id: &str,
    nexa_compat: &str,
    active_nexa_version: &str,
) -> Result<(), PluginError> {
    let req = VersionReq::parse(nexa_compat).map_err(|e| {
        PluginError::policy_blocked(
            "PLG_NEXA_INCOMPATIBLE",
            format!("plugin `{id}` has malformed `nexa_compat` `{nexa_compat}`: {e}"),
        )
    })?;
    let active = Version::parse(active_nexa_version).map_err(|e| {
        PluginError::policy_blocked(
            "PLG_NEXA_INCOMPATIBLE",
            format!("invalid active Nexa version `{active_nexa_version}`: {e}"),
        )
    })?;
    if !req.matches_with_prerelease(&active, true) {
        return Err(PluginError::policy_blocked(
            "PLG_NEXA_INCOMPATIBLE",
            format!(
                "plugin `{id}` requires Nexa `{nexa_compat}`, incompatible with active compiler `{active_nexa_version}`"
            ),
        ));
    }
    Ok(())
}

/// Validates `wit_world` against `nexa:plugin/<class>@<major>.<minor>` (`PLUGIN_SECURITY.md §5.2`).
pub(crate) fn validate_wit_world(
    id: &str,
    class: PluginClass,
    wit_world: &str,
) -> Result<(), PluginError> {
    let prefix = format!("nexa:plugin/{}@", class.as_str());
    let Some(ver_part) = wit_world.strip_prefix(&prefix) else {
        return Err(PluginError::policy_blocked(
            "PLG_WIT_MISMATCH",
            format!(
                "plugin `{id}` declares `wit_world` `{wit_world}`, expected `{prefix}<major>.<minor>`"
            ),
        ));
    };
    let segs: Vec<&str> = ver_part.split('.').collect();
    if !(segs.len() == 2 || segs.len() == 3) {
        return Err(PluginError::policy_blocked(
            "PLG_WIT_MISMATCH",
            format!("plugin `{id}` has malformed WIT world version `{wit_world}`"),
        ));
    }
    let maj = segs[0].parse::<u32>().map_err(|_| {
        PluginError::policy_blocked(
            "PLG_WIT_MISMATCH",
            format!("plugin `{id}` has non-integer WIT major version `{wit_world}`"),
        )
    })?;
    let _min = segs[1].parse::<u32>().map_err(|_| {
        PluginError::policy_blocked(
            "PLG_WIT_MISMATCH",
            format!("plugin `{id}` has non-integer WIT minor version `{wit_world}`"),
        )
    })?;
    if let Some(patch) = segs.get(2) {
        let _patch_n = patch.parse::<u32>().map_err(|_| {
            PluginError::policy_blocked(
                "PLG_WIT_MISMATCH",
                format!("plugin `{id}` has non-integer WIT patch version `{wit_world}`"),
            )
        })?;
    }
    if maj != 0 {
        return Err(PluginError::policy_blocked(
            "PLG_WIT_MISMATCH",
            format!(
                "plugin `{id}` declares incompatible WIT major version `{maj}` in `{wit_world}` (host requires `@0.<minor>`)"
            ),
        ));
    }
    Ok(())
}

/// Validates `sha256:<64-lowercase-hex>` format.
pub(crate) fn validate_wasm_sha256_format(id: &str, digest: &str) -> Result<(), PluginError> {
    let Some(hex) = digest.strip_prefix("sha256:") else {
        return Err(PluginError::policy_blocked(
            "PLG_INVALID_MANIFEST",
            format!("plugin `{id}` `wasm_sha256` must start with `sha256:`"),
        ));
    };
    if hex.len() != 64 || !hex.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
        return Err(PluginError::policy_blocked(
            "PLG_INVALID_MANIFEST",
            format!("plugin `{id}` `wasm_sha256` must be `sha256:<64-lowercase-hex>`"),
        ));
    }
    Ok(())
}

/// Enforces deny-by-default and class-specific capability rules (`PLUGIN_SECURITY.md §2.3`).
fn validate_permissions_for_class(
    class: PluginClass,
    perms: &PluginPermissions,
) -> Result<(), PluginError> {
    // Reject NUL bytes and absolute path patterns with `..` in any glob.
    for pat in perms
        .fs_read
        .iter()
        .chain(perms.fs_write.iter())
        .chain(perms.net.iter())
        .chain(perms.env.iter())
    {
        if pat.is_empty() || pat.contains('\0') {
            return Err(PluginError::policy_blocked(
                "PLG_INVALID_MANIFEST",
                "permission pattern must be non-empty and free of NUL bytes",
            ));
        }
    }

    // Reject direct source-file write globs (`.nx`) or absolute/traversal `fs_write` globs!
    for wg in &perms.fs_write {
        if wg.starts_with('/')
            || wg.starts_with('\\')
            || wg.contains(':')
            || wg.split(['/', '\\']).any(|seg| seg == "..")
        {
            return Err(PluginError::permission_denied(
                "PLG_PATH_ESCAPE",
                format!("`fs_write` glob `{wg}` escapes workspace root"),
            ));
        }
        let lower = wg.to_ascii_lowercase();
        if lower.ends_with(".nx") || lower.ends_with(".nx/**") || lower == "**" || lower == "**/*" {
            return Err(PluginError::permission_denied(
                "PLG_PERMISSION_DENIED",
                format!(
                    "`fs_write` glob `{wg}` is forbidden: plugins must never overwrite user source files directly (`PLUGIN_SECURITY.md §2.3.3–§2.3.4`)"
                ),
            ));
        }
    }

    // Build extensions strictly forbid network, secret env, and patch proposals (SLSA Build L3 / T5 / T6).
    if class == PluginClass::BuildExtension {
        if !perms.net.is_empty() {
            return Err(PluginError::permission_denied(
                "PLG_NET_DENIED",
                "build-extension plugins MUST NOT declare `net` permissions (`PLUGIN_SECURITY.md §2.3.6`, SLSA Build L3)",
            ));
        }
        if !perms.env.is_empty() {
            return Err(PluginError::permission_denied(
                "PLG_SECRET_BLOCKED",
                "build-extension plugins MUST NOT declare `env` permissions (`PLUGIN_SECURITY.md §2.3.5`, Threat T6)",
            ));
        }
        if perms.propose_patch {
            return Err(PluginError::permission_denied(
                "PLG_PATCH_DENIED",
                "build-extension plugins MUST NOT declare `propose_patch: true` (`PLUGIN_SECURITY.md §2.3.4`)",
            ));
        }
    }

    // Reject secret env vars declared anywhere in manifest (Threat T6: unconditionally blocked!).
    for var in &perms.env {
        if is_secret_env_name(var) {
            return Err(PluginError::permission_denied(
                "PLG_SECRET_BLOCKED",
                format!(
                    "declared `env` variable `{var}` matches secret pattern and is unconditionally blocked (`SECURITY_MODEL.md` T6)"
                ),
            ));
        }
    }

    Ok(())
}

/// Returns `true` if an environment variable name matches secret patterns (`SECURITY_MODEL.md` T6).
#[must_use]
pub fn is_secret_env_name(name: &str) -> bool {
    let up = name.to_ascii_uppercase();
    const PATTERNS: &[&str] = &[
        "KEY",
        "TOKEN",
        "SECRET",
        "PASSWORD",
        "PASSWD",
        "CREDENTIAL",
        "PRIVATE",
        "AUTH",
        "SIGNING",
        "AWS_",
        "GITHUB_TOKEN",
        "SSH_",
        "NEXA_PLUGIN_TRUST",
    ];
    PATTERNS.iter().any(|p| up.contains(p))
}

/// Validates resource ceilings against hard host bounds (`PLUGIN_SECURITY.md §4`).
fn validate_limits(id: &str, limits: &PluginLimits) -> Result<(), PluginError> {
    if limits.max_memory_bytes == 0 || limits.max_memory_bytes > HARD_MAX_MEMORY_BYTES {
        return Err(PluginError::limit_exceeded(
            "PLG_MEMORY_LIMIT",
            format!(
                "plugin `{id}` `max_memory_bytes` ({}) must be in 1..={}",
                limits.max_memory_bytes, HARD_MAX_MEMORY_BYTES
            ),
        ));
    }
    if limits.max_fuel == 0 || limits.max_fuel > 10_000_000_000 {
        return Err(PluginError::limit_exceeded(
            "PLG_FUEL_EXCEEDED",
            format!(
                "plugin `{id}` `max_fuel` ({}) must be in 1..=10000000000",
                limits.max_fuel
            ),
        ));
    }
    if limits.max_wall_ms == 0 || limits.max_wall_ms > HARD_MAX_WALL_MS {
        return Err(PluginError::limit_exceeded(
            "PLG_TIMEOUT",
            format!(
                "plugin `{id}` `max_wall_ms` ({}) must be in 1..={}",
                limits.max_wall_ms, HARD_MAX_WALL_MS
            ),
        ));
    }
    if limits.max_host_calls == 0 || limits.max_host_calls > 1_000_000 {
        return Err(PluginError::limit_exceeded(
            "PLG_HOST_CALL_LIMIT",
            format!(
                "plugin `{id}` `max_host_calls` ({}) must be in 1..=1000000",
                limits.max_host_calls
            ),
        ));
    }
    if limits.max_output_bytes == 0 || limits.max_output_bytes > 128 * 1024 * 1024 {
        return Err(PluginError::limit_exceeded(
            "PLG_OUTPUT_TOO_LARGE",
            format!(
                "plugin `{id}` `max_output_bytes` ({}) must be in 1..=134217728",
                limits.max_output_bytes
            ),
        ));
    }
    if limits.max_diagnostics == 0 || limits.max_diagnostics > 4096 {
        return Err(PluginError::limit_exceeded(
            "PLG_DIAGNOSTIC_LIMIT",
            format!(
                "plugin `{id}` `max_diagnostics` ({}) must be in 1..=4096",
                limits.max_diagnostics
            ),
        ));
    }
    if limits.max_payload_depth == 0 || limits.max_payload_depth > HARD_MAX_PAYLOAD_DEPTH {
        return Err(PluginError::limit_exceeded(
            "PLG_INVALID_PAYLOAD",
            format!(
                "plugin `{id}` `max_payload_depth` ({}) must be in 1..={HARD_MAX_PAYLOAD_DEPTH}",
                limits.max_payload_depth
            ),
        ));
    }
    Ok(())
}

/// Escapes a string for deterministic JSON output.
#[must_use]
pub fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out
}

/// Serializes a string slice to a JSON array.
#[must_use]
pub fn json_str_array(items: &[String]) -> String {
    let mut out = String::from("[");
    for (i, s) in items.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        let _ = write!(out, "\"{}\"", json_escape(s));
    }
    out.push(']');
    out
}

// ---------------------------------------------------------------------------
// Strict pure-Rust JSON parser (Threat T7: depth cap, duplicate-key rejection)
// ---------------------------------------------------------------------------

/// Parsed strict JSON value rejecting duplicate keys and excessive nesting depth.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StrictJson {
    /// Null literal.
    Null,
    /// Boolean literal.
    Bool(bool),
    /// Unsigned integer literal.
    Uint(u64),
    /// Signed integer literal.
    Int(i64),
    /// String literal.
    Str(String),
    /// Array value.
    Arr(Vec<StrictJson>),
    /// Object value (sorted map guarantees deterministic traversal).
    Obj(BTreeMap<String, StrictJson>),
}

impl StrictJson {
    /// Returns `&str` if this value is a string.
    #[must_use]
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::Str(s) => Some(s),
            _ => None,
        }
    }

    /// Returns `bool` if this value is a boolean.
    #[must_use]
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(b) => Some(*b),
            _ => None,
        }
    }

    /// Returns `u64` if this value is a non-negative integer.
    #[must_use]
    pub fn as_u64(&self) -> Option<u64> {
        match self {
            Self::Uint(u) => Some(*u),
            Self::Int(i) if *i >= 0 => Some(*i as u64),
            _ => None,
        }
    }

    /// Returns slice if this value is an array.
    #[must_use]
    pub fn as_arr(&self) -> Option<&[StrictJson]> {
        match self {
            Self::Arr(a) => Some(a),
            _ => None,
        }
    }

    /// Returns map if this value is an object.
    #[must_use]
    pub fn as_obj(&self) -> Option<&BTreeMap<String, StrictJson>> {
        match self {
            Self::Obj(m) => Some(m),
            _ => None,
        }
    }
}

/// Parses JSON strictly, enforcing `max_depth` and rejecting duplicate object keys (Threat T7).
///
/// # Errors
/// Returns [`PluginError`] with `E0845` (`PLG_INVALID_PAYLOAD`) if nesting exceeds `max_depth`,
/// or `E0846` (`PLG_INVALID_PAYLOAD`) on malformed JSON or duplicate keys.
pub fn parse_json_strict(input: &str, max_depth: usize) -> Result<StrictJson, PluginError> {
    let mut parser = StrictJsonParser {
        bytes: input.as_bytes(),
        pos: 0,
        max_depth,
    };
    parser.skip_ws();
    let val = parser.parse_value(0)?;
    parser.skip_ws();
    if parser.pos != parser.bytes.len() {
        return Err(PluginError::policy_blocked(
            "PLG_INVALID_PAYLOAD",
            "trailing bytes after JSON value",
        ));
    }
    Ok(val)
}

struct StrictJsonParser<'a> {
    bytes: &'a [u8],
    pos: usize,
    max_depth: usize,
}

impl StrictJsonParser<'_> {
    fn skip_ws(&mut self) {
        while self.pos < self.bytes.len()
            && matches!(self.bytes[self.pos], b' ' | b'\t' | b'\n' | b'\r')
        {
            self.pos += 1;
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn parse_value(&mut self, depth: usize) -> Result<StrictJson, PluginError> {
        self.skip_ws();
        let b = self.peek().ok_or_else(|| {
            PluginError::policy_blocked("PLG_INVALID_PAYLOAD", "unexpected end of JSON input")
        })?;
        match b {
            b'{' => {
                if depth + 1 > self.max_depth {
                    return Err(PluginError::limit_exceeded(
                        "PLG_INVALID_PAYLOAD",
                        format!("JSON nesting depth exceeds ceiling {}", self.max_depth),
                    ));
                }
                self.parse_object(depth + 1)
            }
            b'[' => {
                if depth + 1 > self.max_depth {
                    return Err(PluginError::limit_exceeded(
                        "PLG_INVALID_PAYLOAD",
                        format!("JSON nesting depth exceeds ceiling {}", self.max_depth),
                    ));
                }
                self.parse_array(depth + 1)
            }
            b'"' => self.parse_string().map(StrictJson::Str),
            b't' => {
                self.expect_lit(b"true")?;
                Ok(StrictJson::Bool(true))
            }
            b'f' => {
                self.expect_lit(b"false")?;
                Ok(StrictJson::Bool(false))
            }
            b'n' => {
                self.expect_lit(b"null")?;
                Ok(StrictJson::Null)
            }
            b'-' | b'0'..=b'9' => self.parse_number(),
            other => Err(PluginError::policy_blocked(
                "PLG_INVALID_PAYLOAD",
                format!("unexpected byte 0x{other:02x} in JSON"),
            )),
        }
    }

    fn expect_lit(&mut self, lit: &[u8]) -> Result<(), PluginError> {
        if self.bytes[self.pos..].starts_with(lit) {
            self.pos += lit.len();
            Ok(())
        } else {
            Err(PluginError::policy_blocked(
                "PLG_INVALID_PAYLOAD",
                "invalid JSON literal",
            ))
        }
    }

    fn parse_string(&mut self) -> Result<String, PluginError> {
        if self.peek() != Some(b'"') {
            return Err(PluginError::policy_blocked(
                "PLG_INVALID_PAYLOAD",
                "expected opening quote",
            ));
        }
        self.pos += 1;
        let mut out = String::new();
        while self.pos < self.bytes.len() {
            let b = self.bytes[self.pos];
            if b == b'"' {
                self.pos += 1;
                return Ok(out);
            }
            if b < 0x20 {
                return Err(PluginError::policy_blocked(
                    "PLG_INVALID_PAYLOAD",
                    "unescaped control character in JSON string",
                ));
            }
            if b == b'\\' {
                self.pos += 1;
                let esc = self.peek().ok_or_else(|| {
                    PluginError::policy_blocked("PLG_INVALID_PAYLOAD", "unterminated escape")
                })?;
                self.pos += 1;
                match esc {
                    b'"' => out.push('"'),
                    b'\\' => out.push('\\'),
                    b'/' => out.push('/'),
                    b'b' => out.push('\u{0008}'),
                    b'f' => out.push('\u{000c}'),
                    b'n' => out.push('\n'),
                    b'r' => out.push('\r'),
                    b't' => out.push('\t'),
                    b'u' => {
                        let hex = self.bytes.get(self.pos..self.pos + 4).ok_or_else(|| {
                            PluginError::policy_blocked(
                                "PLG_INVALID_PAYLOAD",
                                "truncated \\uXXXX escape",
                            )
                        })?;
                        let hex_s = std::str::from_utf8(hex).map_err(|_| {
                            PluginError::policy_blocked(
                                "PLG_INVALID_PAYLOAD",
                                "invalid \\uXXXX escape",
                            )
                        })?;
                        let code = u16::from_str_radix(hex_s, 16).map_err(|_| {
                            PluginError::policy_blocked(
                                "PLG_INVALID_PAYLOAD",
                                "invalid \\uXXXX hex",
                            )
                        })?;
                        self.pos += 4;
                        let ch = char::from_u32(u32::from(code)).ok_or_else(|| {
                            PluginError::policy_blocked(
                                "PLG_INVALID_PAYLOAD",
                                "invalid unicode scalar",
                            )
                        })?;
                        out.push(ch);
                    }
                    _ => {
                        return Err(PluginError::policy_blocked(
                            "PLG_INVALID_PAYLOAD",
                            "invalid JSON escape sequence",
                        ));
                    }
                }
            } else {
                let rest = std::str::from_utf8(&self.bytes[self.pos..]).map_err(|_| {
                    PluginError::policy_blocked(
                        "PLG_INVALID_PAYLOAD",
                        "invalid UTF-8 in JSON string",
                    )
                })?;
                let ch = rest.chars().next().unwrap();
                out.push(ch);
                self.pos += ch.len_utf8();
            }
        }
        Err(PluginError::policy_blocked(
            "PLG_INVALID_PAYLOAD",
            "unterminated JSON string",
        ))
    }

    fn parse_number(&mut self) -> Result<StrictJson, PluginError> {
        let start = self.pos;
        let neg = self.peek() == Some(b'-');
        if neg {
            self.pos += 1;
        }
        while let Some(b'0'..=b'9') = self.peek() {
            self.pos += 1;
        }
        let is_float = matches!(self.peek(), Some(b'.' | b'e' | b'E'));
        if is_float {
            return Err(PluginError::policy_blocked(
                "PLG_INVALID_PAYLOAD",
                "floating-point numbers are not supported in strict plugin schema integers",
            ));
        }
        let s = std::str::from_utf8(&self.bytes[start..self.pos]).map_err(|_| {
            PluginError::policy_blocked("PLG_INVALID_PAYLOAD", "invalid number bytes")
        })?;
        if neg {
            s.parse::<i64>().map(StrictJson::Int).map_err(|_| {
                PluginError::policy_blocked(
                    "PLG_INVALID_PAYLOAD",
                    format!("integer overflow `{s}`"),
                )
            })
        } else {
            s.parse::<u64>().map(StrictJson::Uint).map_err(|_| {
                PluginError::policy_blocked(
                    "PLG_INVALID_PAYLOAD",
                    format!("integer overflow `{s}`"),
                )
            })
        }
    }

    fn parse_array(&mut self, depth: usize) -> Result<StrictJson, PluginError> {
        self.pos += 1; // '['
        let mut items = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b']') {
            self.pos += 1;
            return Ok(StrictJson::Arr(items));
        }
        loop {
            items.push(self.parse_value(depth)?);
            self.skip_ws();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b']') => {
                    self.pos += 1;
                    return Ok(StrictJson::Arr(items));
                }
                _ => {
                    return Err(PluginError::policy_blocked(
                        "PLG_INVALID_PAYLOAD",
                        "expected `,` or `]` in JSON array",
                    ));
                }
            }
        }
    }

    fn parse_object(&mut self, depth: usize) -> Result<StrictJson, PluginError> {
        self.pos += 1; // '{'
        let mut map = BTreeMap::new();
        self.skip_ws();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            return Ok(StrictJson::Obj(map));
        }
        loop {
            self.skip_ws();
            let key = self.parse_string()?;
            self.skip_ws();
            if self.peek() != Some(b':') {
                return Err(PluginError::policy_blocked(
                    "PLG_INVALID_PAYLOAD",
                    "expected `:` after JSON object key",
                ));
            }
            self.pos += 1;
            let val = self.parse_value(depth)?;
            if map.insert(key.clone(), val).is_some() {
                return Err(PluginError::policy_blocked(
                    "PLG_INVALID_PAYLOAD",
                    format!("duplicate JSON object key `{key}` rejected (Threat T7)"),
                ));
            }
            self.skip_ws();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b'}') => {
                    self.pos += 1;
                    return Ok(StrictJson::Obj(map));
                }
                _ => {
                    return Err(PluginError::policy_blocked(
                        "PLG_INVALID_PAYLOAD",
                        "expected `,` or `}` in JSON object",
                    ));
                }
            }
        }
    }
}

/// Canonical active Nexa compiler version string (`0.1.0`).
#[must_use]
pub fn active_nexa_version() -> &'static str {
    "0.1.0"
}

/// Helper that exposes `BTreeSet` determinism check when callers need deduplicated permission sets.
#[must_use]
pub fn dedup_sorted_strings(items: &[String]) -> Vec<String> {
    let set: BTreeSet<String> = items.iter().cloned().collect();
    set.into_iter().collect()
}
