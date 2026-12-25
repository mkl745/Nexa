//! Four-tier plugin trust policy, signature verification, `nexa.lock` v2 digest pinning,
//! and runtime-profile optionality gates (`PLUGIN_SECURITY.md §5–§6`, `ADR-0046`,
//! `SECURITY_MODEL.md` Threats T8, T12).
//!
//! Reuses `nexa-pkg`'s pure-Rust SHA-256, RFC 2104 HMAC-SHA256, and constant-time comparison
//! (`nexa_pkg::registry::{sha256_prefixed, hmac_sha256, constant_time_eq}`) without duplicating crypto.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use nexa_build::lockfile::{LockedPackage, Lockfile};
use nexa_pkg::registry::{constant_time_eq, hex_encode, hmac_sha256, sha256_prefixed};

use crate::codes::PluginError;
use crate::manifest::{PluginManifestV1, PluginPermissions, parse_json_strict};

/// Schema identifier for local plugin trust & approval stores (`.nexa/plugin-trust.json`).
pub const PLUGIN_TRUST_STORE_SCHEMA_V1: &str = "nexa.plugin.trust/v1";

/// Algorithm identifier for detached local HMAC-SHA256 signatures (aligned with `nexa-pkg`).
pub const PLUGIN_SIG_ALG_HMAC_SHA256: &str = "hmac-sha256-local-v1";

/// Runtime profile controlling whether plugins may ever be loaded (`PLUGIN_SECURITY.md §6`,
/// `COMPATIBILITY_STRATEGY.md`, Contract §6 mandatory optionality).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum RuntimeProfile {
    /// Minimal `nxr-core` runtime profile: plugins are **ALWAYS disabled** (`E0846`,
    /// `PLG_PLUGIN_DISABLED_IN_CORE`). Minimal builds have zero dependency on `nexa-plugin`
    /// or Wasmtime.
    CoreRuntimeProfile,
    /// Optional `nxr-plugin` host profile: opt-in enabled or disabled explicitly.
    OptionalHostProfile {
        /// Whether the user explicitly enabled plugins (`--enable-plugins` / config opt-in).
        plugins_enabled: bool,
    },
    /// Default is fail-closed disabled (`OptionalHostProfile { plugins_enabled: false }`).
    #[default]
    DisabledByDefault,
}

impl RuntimeProfile {
    /// Canonical identifier for audit and reporting.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::CoreRuntimeProfile => "nxr-core",
            Self::OptionalHostProfile {
                plugins_enabled: true,
            } => "nxr-plugin-opt-in",
            Self::OptionalHostProfile {
                plugins_enabled: false,
            }
            | Self::DisabledByDefault => "plugins-disabled",
        }
    }

    /// Enforces mandatory optionality (`PLUGIN_SECURITY.md §6`).
    ///
    /// # Errors
    /// Returns `E0846` (`PLG_PLUGIN_DISABLED_IN_CORE` or `PLG_PLUGIN_DISABLED`) whenever
    /// the runtime profile does not explicitly permit plugin loading.
    pub fn check_plugins_permitted(self) -> Result<(), PluginError> {
        match self {
            Self::OptionalHostProfile {
                plugins_enabled: true,
            } => Ok(()),
            Self::CoreRuntimeProfile => Err(PluginError::policy_blocked(
                "PLG_PLUGIN_DISABLED_IN_CORE",
                "plugins are unconditionally disabled in minimal `nxr-core` runtime profile (PLUGIN_SECURITY.md §6)",
            )),
            Self::OptionalHostProfile {
                plugins_enabled: false,
            }
            | Self::DisabledByDefault => Err(PluginError::policy_blocked(
                "PLG_PLUGIN_DISABLED",
                "plugin host is disabled by default; pass explicit opt-in (`--enable-plugins`) to enable optional plugin support",
            )),
        }
    }
}

/// Four-tier plugin trust classification (`PLUGIN_SECURITY.md §5`, `ADR-0046`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PluginTrustTier {
    /// Tier 1: Official Nexa-maintained plugin (`trusted-first-party`). STILL executes inside
    /// Wasm sandbox + capability broker!
    TrustedFirstParty,
    /// Tier 2: Valid detached signature verified against a pinned publisher key (`signed-verified-publisher`).
    SignedVerifiedPublisher,
    /// Tier 3: Local plugin explicitly approved by user with pinned SHA-256 digest & permission subset
    /// (`explicit-user-approved-local`).
    ExplicitUserApprovedLocal,
    /// Tier 4: Unverified or unapproved plugin (`untrusted-blocked`). MUST fail closed (`E0846`).
    UntrustedBlocked,
}

impl PluginTrustTier {
    /// Canonical string spelling mandated by `PLUGIN_SECURITY.md §5`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::TrustedFirstParty => "trusted-first-party",
            Self::SignedVerifiedPublisher => "signed-verified-publisher",
            Self::ExplicitUserApprovedLocal => "explicit-user-approved-local",
            Self::UntrustedBlocked => "untrusted-blocked",
        }
    }
}

/// Detached signature metadata supplied when verifying a publisher-signed plugin.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PluginSignatureEvidence {
    /// Signing key identifier (must exist in [`PluginTrustStoreV1::pinned_keys`]).
    pub key_id: String,
    /// Algorithm (`hmac-sha256-local-v1`).
    pub algorithm: String,
    /// Detached signature hex over canonical `manifest.wasm_sha256`.
    pub signature_hex: String,
}

/// Computes a deterministic local HMAC-SHA256 signature over a plugin's canonical `wasm_sha256`
/// using `key_material` (aligned with `nexa-pkg`'s local trust model).
#[must_use]
pub fn sign_plugin_digest_local(key_material: &str, wasm_sha256: &str) -> String {
    let mac = hmac_sha256(key_material.as_bytes(), wasm_sha256.as_bytes());
    hex_encode(&mac)
}

/// Canonical record of an explicit user approval for a local plugin (`PLUGIN_SECURITY.md §5`).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ApprovedLocalPluginEntry {
    /// Plugin identifier (`id`).
    pub plugin_id: String,
    /// Exact pinned Wasm binary SHA-256 digest (`sha256:<64-hex>`).
    pub wasm_sha256: String,
    /// Exact pinned canonical manifest SHA-256 digest (`sha256:<64-hex>`).
    pub manifest_sha256: String,
    /// Explicit permission ceiling approved by the user (plugin cannot widen beyond this!).
    pub granted_permissions: PluginPermissions,
    /// Actor who granted approval (`user` | `workspace-policy`).
    pub approved_by: String,
    /// Approval epoch seconds.
    pub approved_epoch: u64,
}

/// Persistent trust & approval store (`.nexa/plugin-trust.json`, `PLUGIN_SECURITY.md §5`).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PluginTrustStoreV1 {
    /// Schema (`nexa.plugin.trust/v1`).
    pub schema: String,
    /// Pinned signing keys (`key_id -> key material`).
    pub pinned_keys: BTreeMap<String, String>,
    /// Explicitly designated official first-party plugin IDs.
    pub first_party_ids: BTreeSet<String>,
    /// Explicitly user-approved local plugins pinned by ID + Wasm SHA-256 + manifest SHA-256.
    pub approved_local: BTreeMap<String, ApprovedLocalPluginEntry>,
}

impl Default for PluginTrustStoreV1 {
    fn default() -> Self {
        Self::empty()
    }
}

impl PluginTrustStoreV1 {
    /// Creates an empty, deny-by-default trust store.
    #[must_use]
    pub fn empty() -> Self {
        Self {
            schema: PLUGIN_TRUST_STORE_SCHEMA_V1.to_string(),
            pinned_keys: BTreeMap::new(),
            first_party_ids: BTreeSet::new(),
            approved_local: BTreeMap::new(),
        }
    }

    /// Registers a pinned signing key (`key_id` is a public key label such as `nexa-publisher-1`).
    pub fn add_pinned_key(&mut self, key_id: impl Into<String>, key_material: impl Into<String>) {
        self.pinned_keys.insert(key_id.into(), key_material.into());
    }

    /// Designates an official first-party plugin identifier (`PLUGIN_SECURITY.md §5`).
    pub fn add_first_party_id(&mut self, plugin_id: impl Into<String>) {
        self.first_party_ids.insert(plugin_id.into());
    }

    /// Records explicit user approval for a local plugin pinned to its exact Wasm & manifest SHA-256.
    ///
    /// # Errors
    /// Returns [`PluginError`] (`E0844` or `E0846`) if requested permissions exceed `granted_permissions`
    /// or `wasm_bytes` does not match `manifest.wasm_sha256`.
    pub fn approve_local_plugin(
        &mut self,
        manifest: &PluginManifestV1,
        wasm_bytes: &[u8],
        granted_permissions: PluginPermissions,
        approved_by: impl Into<String>,
        approved_epoch: u64,
    ) -> Result<ApprovedLocalPluginEntry, PluginError> {
        if !permissions_subset_of(&manifest.permissions, &granted_permissions) {
            return Err(PluginError::permission_denied(
                "PLG_PERMISSION_DENIED",
                format!(
                    "requested permissions of plugin `{}` exceed user-approved permission ceiling",
                    manifest.id
                ),
            ));
        }
        let wasm_sha = sha256_prefixed(wasm_bytes);
        if wasm_sha != manifest.wasm_sha256 {
            return Err(PluginError::policy_blocked(
                "PLG_DIGEST_MISMATCH",
                "cannot approve local plugin: Wasm bytes do not match manifest `wasm_sha256`",
            ));
        }
        let manifest_sha = manifest.canonical_sha256();
        let entry = ApprovedLocalPluginEntry {
            plugin_id: manifest.id.clone(),
            wasm_sha256: wasm_sha,
            manifest_sha256: manifest_sha,
            granted_permissions,
            approved_by: approved_by.into(),
            approved_epoch,
        };
        self.approved_local
            .insert(manifest.id.clone(), entry.clone());
        Ok(entry)
    }

    /// Evaluates the normative 4-tier trust policy (`PLUGIN_SECURITY.md §5`) for `manifest`
    /// and `wasm_bytes`.
    ///
    /// Evaluation order (fail-closed):
    /// 1. **Wasm binary digest integrity**: actual `sha256(wasm_bytes)` MUST equal `manifest.wasm_sha256`
    ///    via constant-time equality (`E0846` `PLG_DIGEST_MISMATCH` on mismatch).
    /// 2. **Signed evidence (if provided)**: unsupported alg, unpinned key, or invalid MAC fails closed (`E0846`).
    /// 3. **Official first-party**: `manifest.id` in `first_party_ids` (or verified first-party key) -> `TrustedFirstParty`.
    /// 4. **Signed verified publisher**: valid HMAC-SHA256 against pinned key -> `SignedVerifiedPublisher`.
    /// 5. **Explicit user-approved local**: `manifest.id` in `approved_local`, BOTH `wasm_sha256` AND
    ///    `manifest_sha256` match via constant-time equality, AND `manifest.permissions` is a subset of
    ///    `granted_permissions` -> `ExplicitUserApprovedLocal`.
    /// 6. **Otherwise**: `UntrustedBlocked` -> returns `Err(E0846 / PLG_UNTRUSTED_BLOCKED)`.
    ///
    /// # Errors
    /// Returns [`PluginError`] (`E0846` or `E0844`) if digest mismatches, signature is invalid/unpinned,
    /// or plugin is untrusted.
    pub fn evaluate_trust(
        &self,
        manifest: &PluginManifestV1,
        wasm_bytes: &[u8],
        signature: Option<&PluginSignatureEvidence>,
    ) -> Result<TrustEvaluation, PluginError> {
        let actual_wasm_sha = sha256_prefixed(wasm_bytes);
        if !constant_time_eq(actual_wasm_sha.as_bytes(), manifest.wasm_sha256.as_bytes()) {
            return Err(PluginError::policy_blocked(
                "PLG_DIGEST_MISMATCH",
                format!(
                    "plugin `{}` Wasm SHA-256 mismatch (manifest `{}`, actual `{actual_wasm_sha}`)",
                    manifest.id, manifest.wasm_sha256
                ),
            )
            .with_target(&manifest.id));
        }
        let actual_manifest_sha = manifest.canonical_sha256();

        if let Some(sig) = signature {
            if sig.algorithm != PLUGIN_SIG_ALG_HMAC_SHA256 {
                return Err(PluginError::policy_blocked(
                    "PLG_INVALID_SIGNATURE",
                    format!(
                        "plugin `{}` uses unsupported signature algorithm `{}`",
                        manifest.id, sig.algorithm
                    ),
                )
                .with_target(&manifest.id));
            }
            if sig.key_id.is_empty()
                || sig.key_id.len() > 128
                || sig.key_id.contains('=')
                || sig.key_id.contains(char::is_whitespace)
            {
                return Err(PluginError::policy_blocked(
                    "PLG_INVALID_SIGNATURE",
                    "invalid signature `key_id` label",
                )
                .with_target("[REDACTED]"));
            }
            let Some(key_material) = self.pinned_keys.get(&sig.key_id) else {
                return Err(PluginError::policy_blocked(
                    "PLG_UNTRUSTED_KEY",
                    format!(
                        "plugin `{}` signed by unpinned key `{}` (fail-closed, PLUGIN_SECURITY.md §5)",
                        manifest.id, sig.key_id
                    ),
                )
                .with_target(&manifest.id));
            };
            let expected_sig = sign_plugin_digest_local(key_material, &actual_wasm_sha);
            if !constant_time_eq(expected_sig.as_bytes(), sig.signature_hex.as_bytes()) {
                return Err(PluginError::policy_blocked(
                    "PLG_INVALID_SIGNATURE",
                    format!(
                        "plugin `{}` signature verification failed (invalid HMAC-SHA256 MAC)",
                        manifest.id
                    ),
                )
                .with_target(&manifest.id));
            }

            if self.first_party_ids.contains(&manifest.id)
                || sig.key_id.starts_with("nexa-first-party")
            {
                return Ok(TrustEvaluation {
                    tier: PluginTrustTier::TrustedFirstParty,
                    key_id: Some(sig.key_id.clone()),
                    wasm_sha256: actual_wasm_sha,
                    manifest_sha256: actual_manifest_sha,
                    effective_permissions: manifest.permissions.clone(),
                });
            }
            return Ok(TrustEvaluation {
                tier: PluginTrustTier::SignedVerifiedPublisher,
                key_id: Some(sig.key_id.clone()),
                wasm_sha256: actual_wasm_sha,
                manifest_sha256: actual_manifest_sha,
                effective_permissions: manifest.permissions.clone(),
            });
        }

        if self.first_party_ids.contains(&manifest.id) {
            return Ok(TrustEvaluation {
                tier: PluginTrustTier::TrustedFirstParty,
                key_id: None,
                wasm_sha256: actual_wasm_sha,
                manifest_sha256: actual_manifest_sha,
                effective_permissions: manifest.permissions.clone(),
            });
        }

        if let Some(approved) = self.approved_local.get(&manifest.id) {
            if !constant_time_eq(approved.wasm_sha256.as_bytes(), actual_wasm_sha.as_bytes()) {
                return Err(PluginError::policy_blocked(
                    "PLG_DIGEST_MISMATCH",
                    format!(
                        "local plugin `{}` Wasm binary changed since explicit user approval (re-approval required)",
                        manifest.id
                    ),
                )
                .with_target(&manifest.id));
            }
            if !constant_time_eq(
                approved.manifest_sha256.as_bytes(),
                actual_manifest_sha.as_bytes(),
            ) {
                return Err(PluginError::policy_blocked(
                    "PLG_DIGEST_MISMATCH",
                    format!(
                        "local plugin `{}` manifest changed since explicit user approval (re-approval required)",
                        manifest.id
                    ),
                )
                .with_target(&manifest.id));
            }
            if !permissions_subset_of(&manifest.permissions, &approved.granted_permissions) {
                return Err(PluginError::permission_denied(
                    "PLG_PERMISSION_DENIED",
                    format!(
                        "local plugin `{}` manifest requests permissions beyond explicit user approval",
                        manifest.id
                    ),
                )
                .with_target(&manifest.id));
            }
            return Ok(TrustEvaluation {
                tier: PluginTrustTier::ExplicitUserApprovedLocal,
                key_id: None,
                wasm_sha256: actual_wasm_sha,
                manifest_sha256: actual_manifest_sha,
                effective_permissions: approved.granted_permissions.clone(),
            });
        }

        Err(PluginError::policy_blocked(
            "PLG_UNTRUSTED_BLOCKED",
            format!(
                "plugin `{}` is untrusted (unsigned and not in explicit local approval store; fail-closed, PLUGIN_SECURITY.md §5)",
                manifest.id
            ),
        )
        .with_target(&manifest.id))
    }

    /// Serializes trust store canonically to JSON (for `.nexa/plugin-trust.json`).
    #[must_use]
    pub fn to_json(&self) -> String {
        let mut out = String::from("{\"schema\":\"");
        out.push_str(&self.schema);
        out.push_str("\",\"first_party_ids\":[");
        for (i, id) in self.first_party_ids.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            let _ = write!(out, "\"{id}\"");
        }
        out.push_str("]}");
        out
    }
}

/// Result of evaluating [`PluginTrustStoreV1::evaluate_trust`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TrustEvaluation {
    /// Verified normative trust tier.
    pub tier: PluginTrustTier,
    /// Verified key identifier if signed.
    pub key_id: Option<String>,
    /// Verified Wasm binary SHA-256 digest.
    pub wasm_sha256: String,
    /// Canonical manifest SHA-256 digest.
    pub manifest_sha256: String,
    /// Effective approved permissions ceiling.
    pub effective_permissions: PluginPermissions,
}

/// Verifies that `requested` permissions are a strict subset of `granted` permissions.
#[must_use]
pub fn permissions_subset_of(requested: &PluginPermissions, granted: &PluginPermissions) -> bool {
    if requested.clock == crate::manifest::ClockPolicy::Wall
        && granted.clock != crate::manifest::ClockPolicy::Wall
    {
        return false;
    }
    if requested.random == crate::manifest::RandomPolicy::Os
        && granted.random != crate::manifest::RandomPolicy::Os
    {
        return false;
    }
    if requested.diagnostics && !granted.diagnostics {
        return false;
    }
    if requested.propose_patch && !granted.propose_patch {
        return false;
    }
    if !requested
        .fs_read
        .iter()
        .all(|x| granted.fs_read.contains(x))
    {
        return false;
    }
    if !requested
        .fs_write
        .iter()
        .all(|x| granted.fs_write.contains(x))
    {
        return false;
    }
    if !requested.net.iter().all(|x| granted.net.contains(x)) {
        return false;
    }
    if !requested.env.iter().all(|x| granted.env.contains(x)) {
        return false;
    }
    true
}

/// Verifies a plugin against `nexa.lock` v2 digest pinning (`PLUGIN_SECURITY.md §5`, `ADR-0046 §5`).
///
/// # Errors
/// Returns [`PluginError`] (`E0846`, `PLG_DIGEST_MISMATCH` or `PLG_LOCK_MISMATCH`).
pub fn verify_plugin_lock_pin(
    lock: &Lockfile,
    manifest: &PluginManifestV1,
    wasm_bytes: &[u8],
) -> Result<Option<String>, PluginError> {
    let actual_sha = sha256_prefixed(wasm_bytes);
    if !constant_time_eq(actual_sha.as_bytes(), manifest.wasm_sha256.as_bytes()) {
        return Err(PluginError::policy_blocked(
            "PLG_DIGEST_MISMATCH",
            format!(
                "plugin `{}` binary SHA-256 mismatch vs manifest",
                manifest.id
            ),
        )
        .with_target(&manifest.id));
    }
    if let Some(locked) = lock.find(&manifest.id, None) {
        if locked.version != *manifest.version.as_str() {
            return Err(PluginError::policy_blocked(
                "PLG_LOCK_MISMATCH",
                format!(
                    "plugin `{}` version `{}` does not match `nexa.lock` pinned version `{}`",
                    manifest.id, manifest.version, locked.version
                ),
            )
            .with_target(&manifest.id));
        }
        if !locked.digest.is_empty()
            && !constant_time_eq(locked.digest.as_bytes(), actual_sha.as_bytes())
        {
            return Err(PluginError::policy_blocked(
                "PLG_DIGEST_MISMATCH",
                format!(
                    "plugin `{}` Wasm digest drifted from `nexa.lock` pinned digest",
                    manifest.id
                ),
            )
            .with_target(&manifest.id));
        }
        if let Some(chk) = &locked.checksum
            && !constant_time_eq(chk.as_bytes(), actual_sha.as_bytes())
        {
            return Err(PluginError::policy_blocked(
                "PLG_DIGEST_MISMATCH",
                format!(
                    "plugin `{}` Wasm checksum drifted from `nexa.lock` v2 pinned checksum",
                    manifest.id
                ),
            )
            .with_target(&manifest.id));
        }
        return Ok(Some(actual_sha));
    }
    Ok(None)
}

/// Pins a verified plugin into `nexa.lock` v2 deterministically (`PLUGIN_SECURITY.md §5`).
///
/// # Errors
/// Returns [`PluginError`] (`E0846`, `PLG_DIGEST_MISMATCH`) if `wasm_bytes` does not match `manifest.wasm_sha256`.
pub fn pin_plugin_in_lockfile(
    lock: &mut Lockfile,
    manifest: &PluginManifestV1,
    wasm_bytes: &[u8],
    source: impl Into<String>,
) -> Result<LockedPackage, PluginError> {
    let actual_sha = sha256_prefixed(wasm_bytes);
    if !constant_time_eq(actual_sha.as_bytes(), manifest.wasm_sha256.as_bytes()) {
        return Err(PluginError::policy_blocked(
            "PLG_DIGEST_MISMATCH",
            format!(
                "cannot pin plugin `{}` in `nexa.lock`: Wasm digest mismatch",
                manifest.id
            ),
        )
        .with_target(&manifest.id));
    }
    let source_s = source.into();
    let entry = LockedPackage {
        name: manifest.id.clone(),
        version: manifest.version.to_string(),
        source: source_s.clone(),
        digest: actual_sha.clone(),
        dependencies: Vec::new(),
        registry_url: None,
        checksum: Some(actual_sha),
        features: vec![format!("class:{}", manifest.plugin_class.as_str())],
        provenance_sigstore_sha256: None,
    };
    lock.version = 2;
    lock.nexa_version = Some(env!("CARGO_PKG_VERSION").to_string());
    lock.packages
        .retain(|p| !(p.name == entry.name && p.source == source_s));
    lock.packages.push(entry.clone());
    lock.packages
        .sort_by(|a, b| (&a.name, &a.version, &a.source).cmp(&(&b.name, &b.version, &b.source)));
    Ok(entry)
}

/// Strictly parses a `.nexa/plugin-trust.json` file (`nexa.plugin.trust/v1`).
///
/// # Errors
/// Returns [`PluginError`] (`E0846`) on invalid JSON, duplicate keys, or unknown schema.
pub fn parse_plugin_trust_store_json(bytes: &[u8]) -> Result<PluginTrustStoreV1, PluginError> {
    let text = std::str::from_utf8(bytes).map_err(|_| {
        PluginError::policy_blocked(
            "PLG_INVALID_TRUST_STORE",
            "plugin trust store is not valid UTF-8",
        )
    })?;
    let parsed = parse_json_strict(text, 32)?;
    let Some(obj) = parsed.as_obj() else {
        return Err(PluginError::policy_blocked(
            "PLG_INVALID_TRUST_STORE",
            "plugin trust store must be a JSON object",
        ));
    };
    let schema = obj.get("schema").and_then(|v| v.as_str()).ok_or_else(|| {
        PluginError::policy_blocked("PLG_INVALID_TRUST_STORE", "missing `schema` field")
    })?;
    if schema != PLUGIN_TRUST_STORE_SCHEMA_V1 {
        return Err(PluginError::policy_blocked(
            "PLG_INVALID_TRUST_STORE",
            format!("unsupported plugin trust store schema `{schema}`"),
        ));
    }
    let mut store = PluginTrustStoreV1::empty();
    if let Some(fp) = obj.get("first_party_ids").and_then(|v| v.as_arr()) {
        for v in fp {
            if let Some(id) = v.as_str() {
                store.first_party_ids.insert(id.to_string());
            }
        }
    }
    Ok(store)
}
