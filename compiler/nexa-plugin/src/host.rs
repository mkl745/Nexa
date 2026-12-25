//! Plugin revocation (`nexa.plugin.revocation/v1`), advisory blocking (`nexa.registry.advisory/v1`),
//! and host session lifecycle with fail-closed mid-session teardown (`PLUGIN_SECURITY.md §5, §7, §8`,
//! `REGISTRY_SECURITY.md §8.3`, `ADR-0046`).

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use nexa_pkg::registry::{AdvisorySeverity, AdvisoryV1, constant_time_eq, sha256_prefixed};
use nexa_pkg::semver::{Version, VersionReq};

use crate::audit::{PluginAuditEvent, PluginAuditLog, current_epoch_secs};
use crate::codes::PluginError;
use crate::limits::LimitsObserved;
use crate::manifest::{
    PluginClass, PluginLimits, PluginManifestV1, parse_json_strict, parse_plugin_manifest_json,
};
use crate::trust::{
    PluginSignatureEvidence, PluginTrustStoreV1, PluginTrustTier, RuntimeProfile, TrustEvaluation,
    verify_plugin_lock_pin,
};
use crate::wasm_validate::{
    ReferenceCoreWasmSandbox, SandboxExecutionOutput, WasmFormat, WasmtimeWasi03Engine,
    validate_wasm_binary,
};

/// Normative revocation list schema (`PLUGIN_SECURITY.md §8`).
pub const PLUGIN_REVOCATION_SCHEMA_V1: &str = "nexa.plugin.revocation/v1";

/// Digest-based revocation entry (`revoked_digests`, `PLUGIN_SECURITY.md §8.1`).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RevokedDigestEntry {
    /// Revoked `sha256:<64-hex>` Wasm binary digest.
    pub wasm_sha256: String,
    /// Human-readable revocation reason / advisory summary.
    pub reason: String,
    /// Severity string (`critical` | `high` | `moderate` | `low`).
    pub severity: String,
}

/// Publisher-key-based revocation entry (`revoked_publishers`, `PLUGIN_SECURITY.md §8.1`).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RevokedPublisherEntry {
    /// Revoked signing key identifier.
    pub publisher_key: String,
    /// Human-readable revocation reason.
    pub reason: String,
    /// Effective epoch seconds.
    pub effective_epoch: u64,
}

/// Normative revocation reason enum (`PLUGIN_SECURITY.md §8`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RevocationReason {
    /// Malicious plugin behavior observed.
    MaliciousBehavior,
    /// Secret exfiltration attempt observed (`SECURITY_MODEL.md` T6).
    SecretExfiltration,
    /// Sandbox escape attempt observed.
    SandboxEscape,
    /// Publisher signing key compromised.
    CompromisedKey,
    /// Policy / capability violation.
    PolicyViolation,
}

impl RevocationReason {
    /// Canonical string spelling.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::MaliciousBehavior => "malicious-behavior",
            Self::SecretExfiltration => "secret-exfiltration",
            Self::SandboxEscape => "sandbox-escape",
            Self::CompromisedKey => "compromised-key",
            Self::PolicyViolation => "policy-violation",
        }
    }

    /// Parses canonical string spelling.
    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "malicious-behavior" => Some(Self::MaliciousBehavior),
            "secret-exfiltration" => Some(Self::SecretExfiltration),
            "sandbox-escape" => Some(Self::SandboxEscape),
            "compromised-key" => Some(Self::CompromisedKey),
            "policy-violation" => Some(Self::PolicyViolation),
            _ => None,
        }
    }
}

/// Single plugin revocation entry in `nexa.plugin.revocation/v1` (`PLUGIN_SECURITY.md §8`).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PluginRevocationEntry {
    /// Revoked plugin identifier (`id`).
    pub plugin_id: String,
    /// Affected SemVer range (e.g. `>=0.1.0` or `0.1.0` or `*`).
    pub revoked_versions: String,
    /// Structured revocation reason.
    pub reason: RevocationReason,
    /// Optional associated advisory ID (e.g. `NXSA-2026-0042`).
    pub advisory_id: Option<String>,
    /// Revocation UTC epoch seconds.
    pub revoked_epoch: u64,
}

impl PluginRevocationEntry {
    /// Evaluates whether this revocation entry matches `plugin_id` and `version`.
    #[must_use]
    pub fn matches(&self, plugin_id: &str, version: &Version) -> bool {
        if self.plugin_id != plugin_id {
            return false;
        }
        let trimmed = self.revoked_versions.trim();
        if trimmed == "*" {
            return true;
        }
        match VersionReq::parse(trimmed) {
            Ok(req) => req.matches_with_prerelease(version, true),
            Err(_) => false,
        }
    }
}

/// Signed, monotonic-sequence plugin revocation list (`nexa.plugin.revocation/v1`,
/// `PLUGIN_SECURITY.md §8`, `REGISTRY_SECURITY.md §8.1`).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PluginRevocationListV1 {
    /// Schema (`nexa.plugin.revocation/v1`).
    pub schema: String,
    /// Monotonically increasing sequence number (rollback fails closed with `E0846`).
    pub sequence: u64,
    /// Last update UTC epoch seconds.
    pub updated_epoch: u64,
    /// Revoked plugin entries (`entries`).
    pub entries: Vec<PluginRevocationEntry>,
    /// Revoked Wasm binary digests (`revoked_digests`, `PLUGIN_SECURITY.md §8.1`).
    pub revoked_digests: Vec<RevokedDigestEntry>,
    /// Revoked publisher signing keys (`revoked_publishers`, `PLUGIN_SECURITY.md §8.1`).
    pub revoked_publishers: Vec<RevokedPublisherEntry>,
}

impl Default for PluginRevocationListV1 {
    fn default() -> Self {
        Self::empty()
    }
}

impl PluginRevocationListV1 {
    /// Creates an empty revocation list at sequence `0`.
    #[must_use]
    pub fn empty() -> Self {
        Self {
            schema: PLUGIN_REVOCATION_SCHEMA_V1.to_string(),
            sequence: 0,
            updated_epoch: 0,
            entries: Vec::new(),
            revoked_digests: Vec::new(),
            revoked_publishers: Vec::new(),
        }
    }

    /// Serializes canonically to deterministic JSON.
    #[must_use]
    pub fn to_json(&self) -> String {
        let mut out = String::from("{\"entries\":[");
        for (i, e) in self.entries.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            let _ = write!(
                out,
                "{{\"advisory_id\":{},\"plugin_id\":\"{}\",\"reason\":\"{}\",\"revoked_epoch\":{},\"revoked_versions\":\"{}\"}}",
                match &e.advisory_id {
                    Some(a) => format!("\"{a}\""),
                    None => "null".to_string(),
                },
                e.plugin_id,
                e.reason.as_str(),
                e.revoked_epoch,
                e.revoked_versions,
            );
        }
        out.push_str("],\"issued_epoch\":");
        let _ = write!(out, "{},\"revoked_digests\":[", self.updated_epoch);
        for (i, d) in self.revoked_digests.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            let _ = write!(
                out,
                "{{\"reason\":\"{}\",\"severity\":\"{}\",\"wasm_sha256\":\"{}\"}}",
                d.reason, d.severity, d.wasm_sha256
            );
        }
        out.push_str("],\"revoked_publishers\":[");
        for (i, p) in self.revoked_publishers.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            let _ = write!(
                out,
                "{{\"effective_epoch\":{},\"publisher_key\":\"{}\",\"reason\":\"{}\"}}",
                p.effective_epoch, p.publisher_key, p.reason
            );
        }
        let _ = write!(
            out,
            "],\"schema\":\"{}\",\"sequence\":{},\"updated_epoch\":{}}}",
            self.schema, self.sequence, self.updated_epoch
        );
        out
    }

    /// Strictly parses a `nexa.plugin.revocation/v1` JSON document.
    ///
    /// # Errors
    /// Returns [`PluginError`] (`E0846`, `PLG_INVALID_REVOCATION_LIST`) on malformed input,
    /// duplicate keys, unknown schema, or invalid reason.
    pub fn parse_json(bytes: &[u8]) -> Result<Self, PluginError> {
        let text = std::str::from_utf8(bytes).map_err(|_| {
            PluginError::policy_blocked(
                "PLG_INVALID_REVOCATION_LIST",
                "revocation list is not valid UTF-8",
            )
        })?;
        let parsed = parse_json_strict(text, 32)?;
        let Some(obj) = parsed.as_obj() else {
            return Err(PluginError::policy_blocked(
                "PLG_INVALID_REVOCATION_LIST",
                "revocation list must be a JSON object",
            ));
        };
        let schema = obj.get("schema").and_then(|v| v.as_str()).ok_or_else(|| {
            PluginError::policy_blocked("PLG_INVALID_REVOCATION_LIST", "missing `schema`")
        })?;
        if schema != PLUGIN_REVOCATION_SCHEMA_V1 {
            return Err(PluginError::policy_blocked(
                "PLG_INVALID_REVOCATION_LIST",
                format!("unsupported revocation list schema `{schema}`"),
            ));
        }
        let sequence = obj
            .get("sequence")
            .and_then(|v| v.as_u64())
            .ok_or_else(|| {
                PluginError::policy_blocked(
                    "PLG_INVALID_REVOCATION_LIST",
                    "missing or invalid `sequence`",
                )
            })?;
        let updated_epoch = obj
            .get("updated_epoch")
            .or_else(|| obj.get("issued_epoch"))
            .and_then(|v| v.as_u64())
            .unwrap_or(0);
        let mut entries = Vec::new();
        if let Some(raw_entries) = obj.get("entries").and_then(|v| v.as_arr()) {
            for item in raw_entries {
                let Some(eobj) = item.as_obj() else {
                    return Err(PluginError::policy_blocked(
                        "PLG_INVALID_REVOCATION_LIST",
                        "revocation entry must be a JSON object",
                    ));
                };
                let plugin_id = eobj
                    .get("plugin_id")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| {
                        PluginError::policy_blocked(
                            "PLG_INVALID_REVOCATION_LIST",
                            "missing `plugin_id`",
                        )
                    })?
                    .to_string();
                let revoked_versions = eobj
                    .get("revoked_versions")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| {
                        PluginError::policy_blocked(
                            "PLG_INVALID_REVOCATION_LIST",
                            "missing `revoked_versions`",
                        )
                    })?
                    .to_string();
                if revoked_versions != "*" && VersionReq::parse(&revoked_versions).is_err() {
                    return Err(PluginError::policy_blocked(
                        "PLG_INVALID_REVOCATION_LIST",
                        format!("invalid `revoked_versions` range `{revoked_versions}`"),
                    ));
                }
                let reason_s = eobj.get("reason").and_then(|v| v.as_str()).ok_or_else(|| {
                    PluginError::policy_blocked("PLG_INVALID_REVOCATION_LIST", "missing `reason`")
                })?;
                let reason = RevocationReason::parse(reason_s).ok_or_else(|| {
                    PluginError::policy_blocked(
                        "PLG_INVALID_REVOCATION_LIST",
                        format!("unknown revocation reason `{reason_s}`"),
                    )
                })?;
                let advisory_id = eobj
                    .get("advisory_id")
                    .and_then(|v| v.as_str())
                    .map(str::to_string);
                let revoked_epoch = eobj
                    .get("revoked_epoch")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(0);
                entries.push(PluginRevocationEntry {
                    plugin_id,
                    revoked_versions,
                    reason,
                    advisory_id,
                    revoked_epoch,
                });
            }
        }
        let mut revoked_digests = Vec::new();
        if let Some(raw_digests) = obj.get("revoked_digests").and_then(|v| v.as_arr()) {
            for item in raw_digests {
                let Some(dobj) = item.as_obj() else {
                    return Err(PluginError::policy_blocked(
                        "PLG_INVALID_REVOCATION_LIST",
                        "`revoked_digests` entry must be a JSON object",
                    ));
                };
                let wasm_sha256 = dobj
                    .get("wasm_sha256")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| {
                        PluginError::policy_blocked(
                            "PLG_INVALID_REVOCATION_LIST",
                            "missing `wasm_sha256` in `revoked_digests`",
                        )
                    })?
                    .to_string();
                let reason = dobj
                    .get("reason")
                    .and_then(|v| v.as_str())
                    .unwrap_or("revoked digest")
                    .to_string();
                let severity = dobj
                    .get("severity")
                    .and_then(|v| v.as_str())
                    .unwrap_or("critical")
                    .to_ascii_lowercase();
                revoked_digests.push(RevokedDigestEntry {
                    wasm_sha256,
                    reason,
                    severity,
                });
            }
        }
        let mut revoked_publishers = Vec::new();
        if let Some(raw_pubs) = obj.get("revoked_publishers").and_then(|v| v.as_arr()) {
            for item in raw_pubs {
                let Some(pobj) = item.as_obj() else {
                    return Err(PluginError::policy_blocked(
                        "PLG_INVALID_REVOCATION_LIST",
                        "`revoked_publishers` entry must be a JSON object",
                    ));
                };
                let publisher_key = pobj
                    .get("publisher_key")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| {
                        PluginError::policy_blocked(
                            "PLG_INVALID_REVOCATION_LIST",
                            "missing `publisher_key` in `revoked_publishers`",
                        )
                    })?
                    .to_string();
                let reason = pobj
                    .get("reason")
                    .and_then(|v| v.as_str())
                    .unwrap_or("compromised publisher key")
                    .to_string();
                let effective_epoch = pobj
                    .get("effective_epoch")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(0);
                revoked_publishers.push(RevokedPublisherEntry {
                    publisher_key,
                    reason,
                    effective_epoch,
                });
            }
        }
        Ok(Self {
            schema: schema.to_string(),
            sequence,
            updated_epoch,
            entries,
            revoked_digests,
            revoked_publishers,
        })
    }
}

/// Verdict returned when a plugin matches a revocation entry or active security advisory.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RevocationVerdict {
    /// Whether blocked by `nexa.plugin.revocation/v1` or `nexa.registry.advisory/v1`.
    pub source: &'static str,
    /// Reason string.
    pub reason: String,
    /// Associated advisory ID if any.
    pub advisory_id: Option<String>,
    /// Advisory severity if blocked by `nexa.registry.advisory/v1`.
    pub severity: Option<AdvisorySeverity>,
}

/// Compiled-in fail-closed revocation & advisory blocker (`PLUGIN_SECURITY.md §8`,
/// `REGISTRY_SECURITY.md §8.3`, Residual Risk #2).
#[derive(Clone, Debug, Default)]
pub struct PluginRevocationSet {
    /// Current monotonic sequence of the revocation feed.
    pub last_seen_sequence: u64,
    /// Active revocation entries from `nexa.plugin.revocation/v1`.
    pub entries: Vec<PluginRevocationEntry>,
    /// Revoked Wasm binary digests (`revoked_digests`).
    pub revoked_digests: Vec<RevokedDigestEntry>,
    /// Active security advisories from `nexa.registry.advisory/v1`.
    pub advisories: Vec<AdvisoryV1>,
    /// Explicitly revoked compromised signing key IDs (optional).
    pub revoked_key_ids: BTreeSet<String>,
}

impl PluginRevocationSet {
    /// Creates an empty revocation set (sequence `0`).
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Merges a new `nexa.plugin.revocation/v1` document with strict rollback protection.
    ///
    /// # Errors
    /// Returns [`PluginError`] (`E0846`, `PLG_REVOCATION_ROLLBACK`) if `list.sequence < self.last_seen_sequence`.
    pub fn apply_revocation_list(
        &mut self,
        list: &PluginRevocationListV1,
    ) -> Result<(), PluginError> {
        if list.sequence < self.last_seen_sequence {
            return Err(PluginError::policy_blocked(
                "PLG_REVOCATION_ROLLBACK",
                format!(
                    "plugin revocation list sequence rollback detected (received {}, last seen {}; fail-closed)",
                    list.sequence, self.last_seen_sequence
                ),
            ));
        }
        if list.sequence > self.last_seen_sequence {
            self.last_seen_sequence = list.sequence;
        }
        for entry in &list.entries {
            if !self.entries.iter().any(|e| {
                e.plugin_id == entry.plugin_id && e.revoked_versions == entry.revoked_versions
            }) {
                self.entries.push(entry.clone());
            }
        }
        for d in &list.revoked_digests {
            if !self
                .revoked_digests
                .iter()
                .any(|x| x.wasm_sha256 == d.wasm_sha256)
            {
                self.revoked_digests.push(d.clone());
            }
        }
        for p in &list.revoked_publishers {
            self.revoked_key_ids.insert(p.publisher_key.clone());
        }
        Ok(())
    }

    /// Appends advisories from `nexa.registry.advisory/v1` feeds.
    pub fn add_advisories(&mut self, advisories: &[AdvisoryV1]) {
        for adv in advisories {
            if !self
                .advisories
                .iter()
                .any(|a| a.advisory_id == adv.advisory_id)
            {
                self.advisories.push(adv.clone());
            }
        }
    }

    /// Marks a publisher signing key ID as compromised and revoked.
    pub fn revoke_key_id(&mut self, key_id: impl Into<String>) {
        self.revoked_key_ids.insert(key_id.into());
    }

    /// Evaluates whether `manifest` (and optional `key_id` / `wasm_sha256`) is blocked by
    /// either `nexa.plugin.revocation/v1`, `revoked_key_ids`, `revoked_digests`, or an active `nexa.registry.advisory/v1`.
    ///
    /// Returns `Ok(None)` only when not revoked and no blocking advisory applies.
    ///
    /// # Errors
    /// Returns [`PluginError`] (`E0846`, `PLG_INVALID_VERSION`) if `manifest.version` is unparseable.
    pub fn check_plugin(
        &self,
        manifest: &PluginManifestV1,
        key_id: Option<&str>,
    ) -> Result<Option<RevocationVerdict>, PluginError> {
        let ver = Version::parse(&manifest.version.to_string()).map_err(|_| {
            PluginError::policy_blocked(
                "PLG_INVALID_VERSION",
                format!("invalid plugin version `{}`", manifest.version),
            )
        })?;

        // 0. Explicit Wasm binary digest revocation (`revoked_digests`, `PLUGIN_SECURITY.md §8.1`).
        for rd in &self.revoked_digests {
            if constant_time_eq(rd.wasm_sha256.as_bytes(), manifest.wasm_sha256.as_bytes()) {
                let sev = match rd.severity.as_str() {
                    "critical" => Some(AdvisorySeverity::Critical),
                    "high" => Some(AdvisorySeverity::High),
                    "moderate" | "medium" => Some(AdvisorySeverity::Medium),
                    _ => Some(AdvisorySeverity::Low),
                };
                return Ok(Some(RevocationVerdict {
                    source: PLUGIN_REVOCATION_SCHEMA_V1,
                    reason: format!(
                        "plugin `{}` digest `{}` is in `revoked_digests` ({})",
                        manifest.id, manifest.wasm_sha256, rd.reason
                    ),
                    advisory_id: None,
                    severity: sev,
                }));
            }
        }

        // 1. Compromised signing key revocation.
        if let Some(kid) = key_id
            && self.revoked_key_ids.contains(kid)
        {
            return Ok(Some(RevocationVerdict {
                source: "nexa.plugin.revocation/v1",
                reason: format!("signing key `{kid}` has been revoked (compromised-key)"),
                advisory_id: None,
                severity: Some(AdvisorySeverity::Critical),
            }));
        }

        // 2. Explicit `nexa.plugin.revocation/v1` entries.
        for entry in &self.entries {
            if entry.matches(&manifest.id, &ver) {
                return Ok(Some(RevocationVerdict {
                    source: PLUGIN_REVOCATION_SCHEMA_V1,
                    reason: format!(
                        "plugin `{}` {} is revoked ({})",
                        manifest.id,
                        ver,
                        entry.reason.as_str()
                    ),
                    advisory_id: entry.advisory_id.clone(),
                    severity: Some(AdvisorySeverity::Critical),
                }));
            }
        }

        // 3. Active `nexa.registry.advisory/v1` security advisories (`Critical`/`High` hard-blocked, no bypass!).
        for adv in &self.advisories {
            if (adv.affects(&manifest.id, &ver) || adv.affects(&manifest.name, &ver))
                && matches!(
                    adv.severity,
                    AdvisorySeverity::Critical | AdvisorySeverity::High
                )
            {
                return Ok(Some(RevocationVerdict {
                    source: "nexa.registry.advisory/v1",
                    reason: format!(
                        "plugin `{}` {} blocked by {} advisory `{}`: {}",
                        manifest.id,
                        ver,
                        adv.severity.as_str(),
                        adv.advisory_id,
                        adv.summary
                    ),
                    advisory_id: Some(adv.advisory_id.clone()),
                    severity: Some(adv.severity),
                }));
            }
        }

        Ok(None)
    }

    /// Evaluates whether an active `Critical` or `High` advisory blocks `plugin_id` even if
    /// `allow_unsigned` was passed (`REGISTRY_SECURITY.md §8.3` & `PLUGIN_SECURITY.md §8`).
    #[must_use]
    pub fn is_critical_or_high_advisory(verdict: &RevocationVerdict) -> bool {
        matches!(
            verdict.severity,
            Some(AdvisorySeverity::Critical | AdvisorySeverity::High)
        )
    }
}

/// Request to load and register an optional plugin into [`PluginSessionManager`].
#[derive(Clone, Debug)]
pub struct LoadPluginRequest<'a> {
    /// Runtime profile (must explicitly opt in; `CoreRuntimeProfile` ALWAYS fails closed).
    pub profile: RuntimeProfile,
    /// Raw manifest JSON bytes (`nexa.plugin.manifest/v1`).
    pub manifest_json: &'a [u8],
    /// Raw Wasm binary bytes.
    pub wasm_bytes: &'a [u8],
    /// Optional detached signature evidence for Tier-2 verification.
    pub signature: Option<PluginSignatureEvidence>,
    /// Optional `nexa.lock` v2 lockfile to enforce digest pinning if present.
    pub lockfile: Option<&'a nexa_build::lockfile::Lockfile>,
    /// If `true`, caller requests executing via `ReferenceCoreWasmSandbox` (Core Wasm 1.0 only)
    /// rather than requiring an external Wasmtime/WASI 0.3 runtime.
    pub use_reference_core_sandbox: bool,
    /// If `true`, caller passes `--allow-unsigned` — explicitly verified NEVER to bypass
    /// `Critical`/`High` security advisories or explicit revocations!
    pub allow_unsigned_bypass: bool,
    /// Epoch timestamp for deterministic audit records (`None` -> current UTC time).
    pub now_epoch: Option<u64>,
}

/// Metadata handle returned after a plugin passes ALL security, trust, digest, and revocation gates.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LoadedPluginHandle {
    /// Plugin identifier.
    pub plugin_id: String,
    /// Plugin SemVer version.
    pub plugin_version: String,
    /// Plugin class (`build-extension` | `tooling` | `runtime`).
    pub plugin_class: PluginClass,
    /// Verified trust tier.
    pub trust_tier: PluginTrustTier,
    /// Verified Wasm binary SHA-256 digest.
    pub wasm_sha256: String,
    /// Binary format detected (`CoreModuleV1` or `ComponentV1`).
    pub wasm_format: WasmFormat,
    /// Honest execution engine description.
    pub engine_kind: &'static str,
}

#[derive(Clone, Debug)]
struct ActiveSession {
    handle: LoadedPluginHandle,
    manifest: PluginManifestV1,
    wasm_bytes: Vec<u8>,
    effective_limits: PluginLimits,
    trust_eval: TrustEvaluation,
    loaded_epoch: u64,
}

/// Host-side optional plugin session manager enforcing every gate in `PLUGIN_SECURITY.md`
/// (`§2–§8`, `ADR-0046`).
#[derive(Clone, Debug)]
pub struct PluginSessionManager {
    workspace_root: PathBuf,
    trust_store: PluginTrustStoreV1,
    revocation_set: PluginRevocationSet,
    audit_log: PluginAuditLog,
    active: BTreeMap<String, ActiveSession>,
}

impl PluginSessionManager {
    /// Creates a new host session manager bound to `workspace_root`.
    #[must_use]
    pub fn new(workspace_root: &Path, trust_store: PluginTrustStoreV1) -> Self {
        Self {
            workspace_root: workspace_root.to_path_buf(),
            trust_store,
            revocation_set: PluginRevocationSet::new(),
            audit_log: PluginAuditLog::open(workspace_root),
            active: BTreeMap::new(),
        }
    }

    /// Replaces or mutates the trust store.
    pub fn trust_store_mut(&mut self) -> &mut PluginTrustStoreV1 {
        &mut self.trust_store
    }

    /// Mutable access to the revocation & advisory set.
    pub fn revocation_set_mut(&mut self) -> &mut PluginRevocationSet {
        &mut self.revocation_set
    }

    /// Immutable access to the audit log.
    #[must_use]
    pub fn audit_log(&self) -> &PluginAuditLog {
        &self.audit_log
    }

    /// Returns currently active loaded plugin IDs (sorted).
    #[must_use]
    pub fn active_plugin_ids(&self) -> Vec<String> {
        self.active.keys().cloned().collect()
    }

    /// Loads and registers a plugin strictly fail-closed (`PLUGIN_SECURITY.md §2, §5, §6, §8`).
    ///
    /// # Errors
    /// Returns [`PluginError`] (`E0844`, `E0845`, or `E0846`) and writes a `plugin_blocked` or
    /// `plugin_revoked` audit event on every denial.
    pub fn load_plugin(
        &mut self,
        req: LoadPluginRequest<'_>,
    ) -> Result<LoadedPluginHandle, PluginError> {
        let now = req.now_epoch.unwrap_or_else(current_epoch_secs);

        // 1. Mandatory optionality check (nxr-core ALWAYS blocks; default disabled ALWAYS blocks).
        if let Err(err) = req.profile.check_plugins_permitted() {
            let _ = self.audit_log.record(PluginAuditEvent::new(
                now,
                "<profile-gate>",
                "0.0.0",
                "unknown",
                sha256_prefixed(req.wasm_bytes),
                "plugin_blocked",
                req.profile.as_str(),
                vec![],
                "blocked",
                LimitsObserved::default(),
                Some(err.code),
                Some(err.plugin_code),
                Some(&err.message),
            ));
            return Err(err);
        }

        // 2. Parse & strictly validate `nexa.plugin.manifest/v1`.
        let manifest = match parse_plugin_manifest_json(
            req.manifest_json,
            crate::manifest::active_nexa_version(),
        ) {
            Ok(m) => m,
            Err(err) => {
                let _ = self.audit_log.record(PluginAuditEvent::new(
                    now,
                    "<invalid-manifest>",
                    "0.0.0",
                    "unknown",
                    sha256_prefixed(req.wasm_bytes),
                    "plugin_blocked",
                    "manifest",
                    vec![],
                    "blocked",
                    LimitsObserved::default(),
                    Some(err.code),
                    Some(err.plugin_code),
                    Some(&err.message),
                ));
                return Err(err);
            }
        };

        // 3. Validate Wasm binary structure (Core v1 or Component v1, no shared mem / sockets / threads).
        let wasm_report = match validate_wasm_binary(req.wasm_bytes, &manifest.limits) {
            Ok(r) => r,
            Err(err) => {
                let _ = self.audit_log.record(PluginAuditEvent::new(
                    now,
                    &manifest.id,
                    manifest.version.to_string(),
                    manifest.plugin_class.as_str(),
                    manifest.wasm_sha256.clone(),
                    "plugin_blocked",
                    "wasm_binary",
                    vec![],
                    "blocked",
                    LimitsObserved::default(),
                    Some(err.code),
                    Some(err.plugin_code),
                    Some(&err.message),
                ));
                return Err(err);
            }
        };

        // 4. Verify `nexa.lock` v2 digest pinning (if lockfile provided) & Wasm SHA-256 match.
        if let Some(lock) = req.lockfile
            && let Err(err) = verify_plugin_lock_pin(lock, &manifest, req.wasm_bytes)
        {
            let _ = self.audit_log.record(PluginAuditEvent::new(
                now,
                &manifest.id,
                manifest.version.to_string(),
                manifest.plugin_class.as_str(),
                manifest.wasm_sha256.clone(),
                "plugin_blocked",
                "nexa.lock",
                vec![],
                "blocked",
                LimitsObserved::default(),
                Some(err.code),
                Some(err.plugin_code),
                Some(&err.message),
            ));
            return Err(err);
        }

        // 5. Evaluate 4-tier trust policy (`PLUGIN_SECURITY.md §5`).
        let trust_eval =
            match self
                .trust_store
                .evaluate_trust(&manifest, req.wasm_bytes, req.signature.as_ref())
            {
                Ok(t) => t,
                Err(err) => {
                    let _ = self.audit_log.record(PluginAuditEvent::new(
                        now,
                        &manifest.id,
                        manifest.version.to_string(),
                        manifest.plugin_class.as_str(),
                        manifest.wasm_sha256.clone(),
                        "plugin_blocked",
                        "trust_policy",
                        vec![],
                        "blocked",
                        LimitsObserved::default(),
                        Some(err.code),
                        Some(err.plugin_code),
                        Some(&err.message),
                    ));
                    return Err(err);
                }
            };

        // 6. Fail-closed revocation & advisory gate (`PLUGIN_SECURITY.md §8`, `REGISTRY_SECURITY.md §8.3`).
        //    Critical/High advisories and explicit revocations are NEVER bypassed (even if `allow_unsigned_bypass: true`!).
        match self
            .revocation_set
            .check_plugin(&manifest, trust_eval.key_id.as_deref())
        {
            Ok(Some(verdict)) => {
                let err = PluginError::policy_blocked(
                    "PLG_REVOKED",
                    format!(
                        "plugin `{}` blocked by {} (NO BYPASS permitted{})",
                        manifest.id,
                        verdict.reason,
                        if req.allow_unsigned_bypass {
                            " — `--allow-unsigned` NEVER bypasses revocations or Critical/High advisories"
                        } else {
                            ""
                        }
                    ),
                )
                .with_target(&manifest.id);
                let _ = self.audit_log.record(PluginAuditEvent::new(
                    now,
                    &manifest.id,
                    manifest.version.to_string(),
                    manifest.plugin_class.as_str(),
                    trust_eval.wasm_sha256.clone(),
                    "plugin_revoked",
                    verdict.source,
                    vec![],
                    "revoked",
                    LimitsObserved::default(),
                    Some(err.code),
                    Some(err.plugin_code),
                    Some(&err.message),
                ));
                return Err(err);
            }
            Err(err) => {
                let _ = self.audit_log.record(PluginAuditEvent::new(
                    now,
                    &manifest.id,
                    manifest.version.to_string(),
                    manifest.plugin_class.as_str(),
                    trust_eval.wasm_sha256.clone(),
                    "plugin_blocked",
                    "revocation_check",
                    vec![],
                    "blocked",
                    LimitsObserved::default(),
                    Some(err.code),
                    Some(err.plugin_code),
                    Some(&err.message),
                ));
                return Err(err);
            }
            Ok(None) => {}
        }

        // 7. Honest execution engine selection (`OQ-PLG-01` — NEVER fabricate Wasmtime/WASI 0.3 execution!).
        let engine_kind = if req.use_reference_core_sandbox {
            if manifest.plugin_class == PluginClass::BuildExtension {
                let err = WasmtimeWasi03Engine
                    .execute_component(&manifest.id, req.wasm_bytes)
                    .unwrap_err();
                let _ = self.audit_log.record(PluginAuditEvent::new(
                    now,
                    &manifest.id,
                    manifest.version.to_string(),
                    manifest.plugin_class.as_str(),
                    trust_eval.wasm_sha256.clone(),
                    "plugin_blocked",
                    "wasmtime-wasi03",
                    vec![],
                    "blocked",
                    LimitsObserved::default(),
                    Some(err.code),
                    Some(err.plugin_code),
                    Some(&err.message),
                ));
                return Err(err);
            }
            if wasm_report.format != WasmFormat::CoreModuleV1 {
                let err = WasmtimeWasi03Engine
                    .execute_component(&manifest.id, req.wasm_bytes)
                    .unwrap_err();
                let _ = self.audit_log.record(PluginAuditEvent::new(
                    now,
                    &manifest.id,
                    manifest.version.to_string(),
                    manifest.plugin_class.as_str(),
                    trust_eval.wasm_sha256.clone(),
                    "plugin_blocked",
                    "component-engine",
                    vec![],
                    "blocked",
                    LimitsObserved::default(),
                    Some(err.code),
                    Some(err.plugin_code),
                    Some(&err.message),
                ));
                return Err(err);
            }
            "reference-core-wasm-sandbox (bounded, pure-Rust, non-Wasmtime)"
        } else {
            // Honest refusal when Wasmtime/WASI 0.3 backend requested (not vendored offline).
            let err = WasmtimeWasi03Engine
                .execute_component(&manifest.id, req.wasm_bytes)
                .unwrap_err();
            let _ = self.audit_log.record(PluginAuditEvent::new(
                now,
                &manifest.id,
                manifest.version.to_string(),
                manifest.plugin_class.as_str(),
                trust_eval.wasm_sha256.clone(),
                "plugin_blocked",
                "wasmtime-wasi03",
                vec![],
                "blocked",
                LimitsObserved::default(),
                Some(err.code),
                Some(err.plugin_code),
                Some(&err.message),
            ));
            return Err(err);
        };

        // 8. Register active session and write `plugin_load` audit record.
        let handle = LoadedPluginHandle {
            plugin_id: manifest.id.clone(),
            plugin_version: manifest.version.to_string(),
            plugin_class: manifest.plugin_class,
            trust_tier: trust_eval.tier,
            wasm_sha256: trust_eval.wasm_sha256.clone(),
            wasm_format: wasm_report.format,
            engine_kind,
        };
        let mut perms_summary = Vec::new();
        for g in &trust_eval.effective_permissions.fs_read {
            perms_summary.push(format!("fs_read:{g}"));
        }
        for g in &trust_eval.effective_permissions.fs_write {
            perms_summary.push(format!("fs_write:{g}"));
        }
        for n in &trust_eval.effective_permissions.net {
            perms_summary.push(format!("net:{n}"));
        }
        for e in &trust_eval.effective_permissions.env {
            perms_summary.push(format!("env:{e}"));
        }
        if trust_eval.effective_permissions.diagnostics {
            perms_summary.push("diagnostics".to_string());
        }
        if trust_eval.effective_permissions.propose_patch {
            perms_summary.push("propose_patch".to_string());
        }

        let _ = self.audit_log.record(PluginAuditEvent::new(
            now,
            &manifest.id,
            manifest.version.to_string(),
            manifest.plugin_class.as_str(),
            trust_eval.wasm_sha256.clone(),
            "plugin_load",
            req.profile.as_str(),
            perms_summary,
            "allowed",
            LimitsObserved::default(),
            None,
            None,
            Some(&format!(
                "loaded tier={} engine={}",
                trust_eval.tier.as_str(),
                engine_kind
            )),
        ));

        let effective_limits = manifest.limits;
        self.active.insert(
            manifest.id.clone(),
            ActiveSession {
                handle: handle.clone(),
                manifest,
                wasm_bytes: req.wasm_bytes.to_vec(),
                effective_limits,
                trust_eval,
                loaded_epoch: now,
            },
        );
        Ok(handle)
    }

    /// Invokes a currently loaded plugin inside a fresh isolated sandbox, re-checking
    /// revocations/advisories immediately before execution (`PLUGIN_SECURITY.md §8` mid-session teardown!).
    ///
    /// # Errors
    /// Returns [`PluginError`] (`E0844`, `E0845`, or `E0846`) on unrevocation, trap, limit, or permission denial.
    pub fn invoke_loaded(
        &mut self,
        plugin_id: &str,
        invocation_seed: &[u8],
        now_epoch: Option<u64>,
    ) -> Result<SandboxExecutionOutput, PluginError> {
        let now = now_epoch.unwrap_or_else(current_epoch_secs);
        let Some(session) = self.active.get(plugin_id).cloned() else {
            return Err(PluginError::policy_blocked(
                "PLG_NOT_LOADED",
                format!("plugin `{plugin_id}` is not loaded"),
            )
            .with_target(plugin_id));
        };

        // Re-check revocations & advisories BEFORE every invocation (fail-closed mid-session!).
        if let Some(verdict) = self
            .revocation_set
            .check_plugin(&session.manifest, session.trust_eval.key_id.as_deref())?
        {
            self.active.remove(plugin_id);
            let err = PluginError::policy_blocked(
                "PLG_REVOKED",
                format!(
                    "mid-session revocation triggered for `{plugin_id}` ({}); plugin unloaded immediately",
                    verdict.reason
                ),
            )
            .with_target(plugin_id);
            let _ = self.audit_log.record(PluginAuditEvent::new(
                now,
                &session.manifest.id,
                session.manifest.version.to_string(),
                session.manifest.plugin_class.as_str(),
                session.handle.wasm_sha256,
                "plugin_revoked",
                verdict.source,
                vec![],
                "unloaded",
                LimitsObserved::default(),
                Some(err.code),
                Some(err.plugin_code),
                Some(&err.message),
            ));
            return Err(err);
        }

        let result = ReferenceCoreWasmSandbox.invoke(
            &self.workspace_root,
            &session.wasm_bytes,
            &session.manifest,
            session.effective_limits,
            invocation_seed,
            now,
        );

        match result {
            Ok(output) => {
                // Record any broker denials that happened during execution.
                for rec in &output.audit_records {
                    if rec.decision == "denied" {
                        let _ = self.audit_log.record(PluginAuditEvent::new(
                            now,
                            &session.manifest.id,
                            session.manifest.version.to_string(),
                            session.manifest.plugin_class.as_str(),
                            session.handle.wasm_sha256.clone(),
                            "permission_denied",
                            &rec.target,
                            vec![rec.action.clone()],
                            "denied",
                            output.observed,
                            rec.plugin_code.map(|_| "E0844"),
                            rec.plugin_code,
                            rec.detail.as_deref(),
                        ));
                    } else if rec.decision == "proposed" {
                        let _ = self.audit_log.record(PluginAuditEvent::new(
                            now,
                            &session.manifest.id,
                            session.manifest.version.to_string(),
                            session.manifest.plugin_class.as_str(),
                            session.handle.wasm_sha256.clone(),
                            "patch_proposed",
                            &rec.target,
                            vec!["propose_patch".to_string()],
                            "proposed",
                            output.observed,
                            None,
                            None,
                            Some("requires_user_approval=true auto_applied=false"),
                        ));
                    }
                }
                let _ = self.audit_log.record(PluginAuditEvent::new(
                    now,
                    &session.manifest.id,
                    session.manifest.version.to_string(),
                    session.manifest.plugin_class.as_str(),
                    session.handle.wasm_sha256,
                    "plugin_invoke",
                    "run",
                    vec![],
                    "allowed",
                    output.observed,
                    None,
                    None,
                    Some(&format!("return_code={}", output.return_code)),
                ));
                Ok(output)
            }
            Err(err) => {
                let action = if err.code == "E0844" {
                    "permission_denied"
                } else {
                    "limit_exceeded"
                };
                let _ = self.audit_log.record(PluginAuditEvent::new(
                    now,
                    &session.manifest.id,
                    session.manifest.version.to_string(),
                    session.manifest.plugin_class.as_str(),
                    session.handle.wasm_sha256,
                    action,
                    err.target.as_deref().unwrap_or("sandbox"),
                    vec![],
                    "denied",
                    LimitsObserved::default(),
                    Some(err.code),
                    Some(err.plugin_code),
                    Some(&err.message),
                ));
                Err(err)
            }
        }
    }

    /// Applies a new `nexa.plugin.revocation/v1` list and/or updated `nexa.registry.advisory/v1`
    /// feed mid-session (`PLUGIN_SECURITY.md §8`, Residual Risk #2).
    ///
    /// - Rejects sequence rollback fail-closed (`E0846`, `PLG_REVOCATION_ROLLBACK`).
    /// - Immediately tears down every active loaded plugin now matching a revocation or advisory,
    ///   logging `plugin_revoked` (`decision: "unloaded"`) to `.nexa/audit/plugins.jsonl`.
    /// - Returns sorted IDs of torn-down plugins.
    ///
    /// # Errors
    /// Returns [`PluginError`] (`E0846`, `PLG_REVOCATION_ROLLBACK`) on sequence rollback.
    pub fn apply_revocation_update(
        &mut self,
        new_list: &PluginRevocationListV1,
        new_advisories: &[AdvisoryV1],
        now_epoch: Option<u64>,
    ) -> Result<Vec<String>, PluginError> {
        let now = now_epoch.unwrap_or_else(current_epoch_secs);
        self.revocation_set.apply_revocation_list(new_list)?;
        self.revocation_set.add_advisories(new_advisories);

        let active_ids: Vec<String> = self.active.keys().cloned().collect();
        let mut torn_down = Vec::new();
        for id in active_ids {
            if let Some(session) = self.active.get(&id).cloned()
                && let Some(verdict) = self
                    .revocation_set
                    .check_plugin(&session.manifest, session.trust_eval.key_id.as_deref())?
            {
                self.active.remove(&id);
                torn_down.push(id.clone());
                let _ = self.audit_log.record(PluginAuditEvent::new(
                    now,
                    &session.manifest.id,
                    session.manifest.version.to_string(),
                    session.manifest.plugin_class.as_str(),
                    session.handle.wasm_sha256.clone(),
                    "plugin_revoked",
                    verdict.source,
                    vec![],
                    "unloaded",
                    LimitsObserved::default(),
                    Some("E0846"),
                    Some("PLG_REVOKED"),
                    Some(&format!("mid-session teardown: {}", verdict.reason)),
                ));
            }
        }
        torn_down.sort();
        Ok(torn_down)
    }

    /// Explicitly unloads a loaded plugin session and records `plugin_unload` in audit log.
    pub fn unload_plugin(&mut self, plugin_id: &str, now_epoch: Option<u64>) -> bool {
        let now = now_epoch.unwrap_or_else(current_epoch_secs);
        if let Some(session) = self.active.remove(plugin_id) {
            let _ = self.audit_log.record(PluginAuditEvent::new(
                now,
                &session.manifest.id,
                session.manifest.version.to_string(),
                session.manifest.plugin_class.as_str(),
                session.handle.wasm_sha256,
                "plugin_unload",
                "session",
                vec![],
                "unloaded",
                LimitsObserved::default(),
                None,
                None,
                Some(&format!(
                    "active_secs={}",
                    now.saturating_sub(session.loaded_epoch)
                )),
            ));
            true
        } else {
            false
        }
    }

    /// Helper verifying constant-time digest comparison for external audit tooling.
    #[must_use]
    pub fn verify_digest_eq(a: &str, b: &str) -> bool {
        constant_time_eq(a.as_bytes(), b.as_bytes())
    }
}
