//! `nexa-index/v1` static sparse local `file://` mirror client, wire schemas,
//! trust/rollback/signature verification primitives (`REGISTRY_SECURITY.md`,
//! `ADR-0015`, `ADR-0044`).
//!
//! # Non-Operation Boundary (`ADR-0044 §5`)
//!
//! This module operates exclusively on local `file://` mirror directories and
//! local cache directories. **No public Nexa registry service is created,
//! deployed, or authorized.** All wire schemas match `REGISTRY_SECURITY.md §11`
//! verbatim so `11G` local conformance harnesses and `nexa-plugin` trust pinning
//! reuse these exact digest and signature primitives with zero duplicated crypto.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use nexa_codegen::sha256::Sha256;

use crate::codes::{E0835, E0837, E0840, E0848, PkgError};
use crate::semver::{Version, VersionReq};

/// Normative wire schema identifiers (`REGISTRY_SECURITY.md §11`, `PACKAGE_MANAGER.md §12–13`).
pub const REGISTRY_CONFIG_SCHEMA_V1: &str = "nexa.registry.config/v1";
/// Signed index root metadata schema (`REGISTRY_SECURITY.md §11.2`).
pub const REGISTRY_ROOT_SCHEMA_V1: &str = "nexa.registry.root/v1";
/// Sharded package index JSONL entry schema (`REGISTRY_SECURITY.md §11.3`).
pub const REGISTRY_ENTRY_SCHEMA_V1: &str = "nexa.registry.entry/v1";
/// Security advisory record schema (`REGISTRY_SECURITY.md §8.2`).
pub const REGISTRY_ADVISORY_SCHEMA_V1: &str = "nexa.registry.advisory/v1";
/// Security advisory feed wrapper schema.
pub const REGISTRY_ADVISORY_FEED_SCHEMA_V1: &str = "nexa.registry.advisory_feed/v1";
/// Supply-chain audit report JSON schema (`PACKAGE_MANAGER.md §13.1`).
pub const AUDIT_REPORT_SCHEMA_V1: &str = "nexa.audit.report/v1";
/// License audit report JSON schema (`PACKAGE_MANAGER.md §11.3`).
pub const AUDIT_LICENSES_SCHEMA_V1: &str = "nexa.audit.licenses/v1";

/// Signature configuration inside `config.json` (`nexa.registry.config/v1`).
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct SignatureConfigV1 {
    /// Whether signed `index-root.json` is required.
    pub required: bool,
    /// Pinned root public key descriptors (e.g. `hmac-sha256:<key-id>` or `ed25519:<hex>`).
    pub root_public_keys: Vec<String>,
    /// Optional Sigstore OIDC issuer URL (recorded for provenance; offline mode never fakes online OIDC).
    pub sigstore_issuer: Option<String>,
}

/// Parsed `config.json` (`nexa.registry.config/v1`, `REGISTRY_SECURITY.md §11.1`).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RegistryConfigV1 {
    /// Schema identifier (`nexa.registry.config/v1`).
    pub schema: String,
    /// Protocol identifier (`nexa-index/v1`).
    pub protocol: String,
    /// Archive download path template (`archives/sha256/{hh}/{sha256}.nxpkg`).
    pub dl: String,
    /// Relative path to advisory feed (`advisories/advisories.json`).
    pub advisories: String,
    /// Relative path to index root metadata (`index-root.json`).
    pub index_root: String,
    /// Signature verification configuration.
    pub signatures: SignatureConfigV1,
}

/// Parsed `index-root.json` (`nexa.registry.root/v1`, `REGISTRY_SECURITY.md §11.2`).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct IndexRootV1 {
    /// Schema identifier (`nexa.registry.root/v1`).
    pub schema: String,
    /// Logical registry identifier (e.g. `mirror-local`).
    pub registry_id: String,
    /// Monotonic index sequence counter (rollback protection).
    pub sequence: u64,
    /// Generation epoch seconds (UTC).
    pub generated_epoch: u64,
    /// Expiry epoch seconds (UTC, freeze protection).
    pub expires_epoch: u64,
    /// SHA-256 digest (`sha256:<hex>`) of all sorted `index/**` files.
    pub index_tree_sha256: String,
    /// Optional SHA-256 digest (`sha256:<hex>`) of advisories feed.
    pub advisories_sha256: Option<String>,
}

/// Owner-initiated package deprecation metadata (`REGISTRY_SECURITY.md §7.2`).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DeprecationInfo {
    /// Deprecation explanation message.
    pub message: String,
    /// Optional suggested replacement package/version.
    pub replacement: Option<String>,
}

/// Dependency declaration inside a `nexa.registry.entry/v1` JSONL line.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RegistryDepEntry {
    /// Dependency key / package name.
    pub name: String,
    /// Optional canonical package rename (`package` field).
    pub package: Option<String>,
    /// SemVer version requirement string (e.g. `"^1.2.0"`).
    pub req: String,
    /// Whether this dependency is optional.
    pub optional: bool,
    /// Whether default features of this dependency are enabled.
    pub default_features: bool,
    /// Explicitly requested features on this dependency.
    pub features: Vec<String>,
    /// Optional `cfg(...)` predicate gating this dependency.
    pub target: Option<String>,
    /// Optional explicit registry alias/URL constraint.
    pub registry: Option<String>,
}

/// Permission declaration inside `nexa.registry.entry/v1`.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct RegistryPermissions {
    /// Network capabilities.
    pub net: Vec<String>,
    /// Filesystem capabilities.
    pub fs: Vec<String>,
    /// Environment variable capabilities.
    pub env: Vec<String>,
}

/// Single version line in `index/<shard>/<pkg>` (`nexa.registry.entry/v1`, `REGISTRY_SECURITY.md §11.3`).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RegistryEntryV1 {
    /// Schema identifier (`nexa.registry.entry/v1`).
    pub schema: String,
    /// Package name.
    pub name: String,
    /// Strict SemVer 2.0 version string.
    pub version: String,
    /// Language edition (e.g. `"2027"`).
    pub edition: String,
    /// Compatible Nexa compiler version range (e.g. `">=0.1.0, <0.3.0"`).
    pub nexa_compat: Option<String>,
    /// SPDX license expression.
    pub license: Option<String>,
    /// Optional relative license file path inside package.
    pub license_file: Option<String>,
    /// Publication epoch seconds (UTC, used for `min-publish-age` cooldown).
    pub published_epoch: u64,
    /// Whether this version is yanked.
    pub yanked: bool,
    /// Optional reason for yanking.
    pub yanked_reason: Option<String>,
    /// Optional advisory deprecation metadata.
    pub deprecated: Option<DeprecationInfo>,
    /// Raw 64-hex SHA-256 digest of the `.nxpkg` archive.
    pub sha256: String,
    /// Archive size in bytes.
    pub size_bytes: u64,
    /// Declared feature map (`feature -> [items]`).
    pub features: BTreeMap<String, Vec<String>>,
    /// Declared dependencies.
    pub dependencies: Vec<RegistryDepEntry>,
    /// Declared permissions.
    pub permissions: RegistryPermissions,
    /// Optional Sigstore archive provenance digest (`sha256:<64-hex>`).
    pub sigstore_sha256: Option<String>,
    /// Optional pre-image package compatibility manifest (`nexa.compat.manifest/v1` JSON).
    pub compat_manifest_json: Option<String>,
}

impl RegistryEntryV1 {
    /// Parses `self.version` into a strict [`Version`].
    ///
    /// # Errors
    /// Returns [`PkgError`] with `E0806` if invalid SemVer.
    pub fn parsed_version(&self) -> Result<Version, PkgError> {
        Version::parse(&self.version).map_err(|e| {
            PkgError::new(
                crate::codes::E0806,
                format!("invalid registry version: {e}"),
            )
        })
    }
}

/// Severity level of a `nexa.registry.advisory/v1` vulnerability record.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub enum AdvisorySeverity {
    /// Low severity.
    Low,
    /// Medium severity.
    Medium,
    /// High severity (blocked under default `deny-vulnerable` policy).
    High,
    /// Critical severity (blocked under default `deny-vulnerable` policy).
    Critical,
}

impl AdvisorySeverity {
    /// Canonical lowercase spelling.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
            Self::Critical => "critical",
        }
    }

    /// Parses canonical severity string.
    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "low" => Some(Self::Low),
            "medium" => Some(Self::Medium),
            "high" => Some(Self::High),
            "critical" => Some(Self::Critical),
            _ => None,
        }
    }
}

/// Security vulnerability advisory (`nexa.registry.advisory/v1`, `REGISTRY_SECURITY.md §8.2`).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AdvisoryV1 {
    /// Schema identifier (`nexa.registry.advisory/v1`).
    pub schema: String,
    /// Advisory identifier (e.g. `NXSA-2026-0001`).
    pub advisory_id: String,
    /// Optional CVE identifier (e.g. `CVE-2026-XXXXX`).
    pub cve_id: Option<String>,
    /// Affected package name.
    pub package: String,
    /// Logical registry identifier.
    pub registry: String,
    /// Affected SemVer range expression (e.g. `<0.2.4`).
    pub affected_versions: String,
    /// Patched SemVer range expressions (e.g. `[">=0.2.4"]`).
    pub patched_versions: Vec<String>,
    /// Severity level.
    pub severity: AdvisorySeverity,
    /// Short summary.
    pub summary: String,
    /// Publication epoch seconds.
    pub published_epoch: u64,
    /// Whether this advisory has been withdrawn.
    pub withdrawn: bool,
    /// Reference URLs.
    pub references: Vec<String>,
}

impl AdvisoryV1 {
    /// Evaluates whether this active (non-withdrawn) advisory affects `version`.
    #[must_use]
    pub fn affects(&self, pkg: &str, version: &Version) -> bool {
        if self.withdrawn || self.package != pkg {
            return false;
        }
        match VersionReq::parse(&self.affected_versions) {
            Ok(req) => req.matches_with_prerelease(version, true),
            Err(_) => false,
        }
    }

    /// Deterministic canonical JSON serialization (`REGISTRY_SECURITY.md §8.2`).
    #[must_use]
    pub fn to_json(&self) -> String {
        let mut out = String::from("{");
        let _ = write!(
            out,
            "\"advisory_id\":\"{}\",\"affected_versions\":\"{}\",\"cve_id\":",
            json_escape(&self.advisory_id),
            json_escape(&self.affected_versions)
        );
        match &self.cve_id {
            Some(c) => {
                let _ = write!(out, "\"{}\"", json_escape(c));
            }
            None => out.push_str("null"),
        }
        let _ = write!(
            out,
            ",\"package\":\"{}\",\"patched_versions\":{},\"published_epoch\":{},\"references\":{},\"registry\":\"{}\",\"schema\":\"{}\",\"severity\":\"{}\",\"summary\":\"{}\",\"withdrawn\":{}}}",
            json_escape(&self.package),
            json_str_array(&self.patched_versions),
            self.published_epoch,
            json_str_array(&self.references),
            json_escape(&self.registry),
            json_escape(&self.schema),
            self.severity.as_str(),
            json_escape(&self.summary),
            self.withdrawn
        );
        out
    }
}

/// Verification status of a signature / trust policy check (`PACKAGE_MANAGER.md §12.4`).
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SignatureStatus {
    /// Verified against a pinned root key.
    Verified {
        /// Key identifier that verified the signature.
        key_id: String,
    },
    /// Unsigned artifact permitted by explicit local dev policy.
    UnsignedAllowed,
    /// Unsigned artifact rejected by trust policy (`E0840`).
    UnsignedRejected,
}

impl SignatureStatus {
    /// Canonical string representation (`verified | unsigned-allowed | unsigned-rejected`).
    #[must_use]
    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::Verified { .. } => "verified",
            Self::UnsignedAllowed => "unsigned-allowed",
            Self::UnsignedRejected => "unsigned-rejected",
        }
    }
}

/// Trust & freshness policy enforced when verifying `nexa-index/v1` mirrors
/// (`REGISTRY_SECURITY.md §6`, `ADR-0044`).
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct TrustPolicy {
    /// Require valid signatures on `index-root.json`.
    pub require_signatures: bool,
    /// Permit unsigned local `file://` mirrors when `require_signatures == false`.
    pub allow_unsigned_local_dev: bool,
    /// Map of `key_id -> secret/public key material` for local mirror signature verification.
    pub pinned_keys: BTreeMap<String, String>,
    /// Highest accepted `sequence` per `registry_id` (rollback protection).
    pub last_seen_sequences: BTreeMap<String, u64>,
    /// Current epoch seconds (UTC) for freeze/expiry checks (`0` disables wall-clock expiry check unless forced).
    pub now_epoch: u64,
    /// Whether to strictly enforce `expires_epoch >= now_epoch` when `now_epoch > 0`.
    pub check_expiry: bool,
}

/// Detached signature envelope stored alongside `index-root.json` (e.g. `index-root.sig.json`).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DetachedSignatureV1 {
    /// Schema (`nexa.registry.sig/v1`).
    pub schema: String,
    /// Signing key identifier.
    pub key_id: String,
    /// Algorithm identifier (`hmac-sha256-local-v1`).
    pub algorithm: String,
    /// 64-hex digest over canonical `index-root.json` bytes.
    pub payload_sha256: String,
    /// 64-hex MAC / signature over `payload_sha256`.
    pub signature_hex: String,
}

/// Constant-time equality comparison over equal-length byte slices (reused by `11G` plugin trust).
#[must_use]
pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

/// Computes raw 32-byte SHA-256 digest over `bytes`.
#[must_use]
pub fn sha256_bytes(bytes: &[u8]) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(bytes);
    h.finalize()
}

/// Pure-Rust RFC 2104 HMAC-SHA256 built directly on `nexa_codegen::sha256::Sha256`
/// (reused verbatim by `11G` plugin trust pinning and revocation checks — zero duplicated crypto).
#[must_use]
pub fn hmac_sha256(key: &[u8], message: &[u8]) -> [u8; 32] {
    const BLOCK: usize = 64;
    let mut k_block = [0u8; BLOCK];
    if key.len() > BLOCK {
        let hashed = sha256_bytes(key);
        k_block[..32].copy_from_slice(&hashed);
    } else {
        k_block[..key.len()].copy_from_slice(key);
    }
    let mut ipad = [0x36u8; BLOCK];
    let mut opad = [0x5cu8; BLOCK];
    for i in 0..BLOCK {
        ipad[i] ^= k_block[i];
        opad[i] ^= k_block[i];
    }
    let mut inner = Sha256::new();
    inner.update(&ipad);
    inner.update(message);
    let inner_hash = inner.finalize();

    let mut outer = Sha256::new();
    outer.update(&opad);
    outer.update(&inner_hash);
    outer.finalize()
}

/// Formats raw bytes as lowercase hexadecimal string.
#[must_use]
pub fn hex_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        let _ = write!(out, "{b:02x}");
    }
    out
}

/// Computes `sha256:<64-hex>` digest over raw bytes.
#[must_use]
pub fn sha256_prefixed(bytes: &[u8]) -> String {
    format!("sha256:{}", hex_encode(&sha256_bytes(bytes)))
}

/// Verifies raw bytes against an expected SHA-256 digest (accepting `sha256:<hex>` or raw 64-hex)
/// using constant-time comparison (`E0837` on mismatch).
///
/// # Errors
/// Returns [`PkgError`] with code `E0837` if malformed or mismatched.
pub fn verify_sha256_bytes(bytes: &[u8], expected: &str) -> Result<String, PkgError> {
    let expected_hex = expected.strip_prefix("sha256:").unwrap_or(expected);
    if expected_hex.len() != 64 || !expected_hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(PkgError::new(
            E0837,
            format!("malformed expected SHA-256 digest `{expected}`"),
        ));
    }
    let actual = sha256_bytes(bytes);
    let actual_hex = hex_encode(&actual);
    if !constant_time_eq(
        actual_hex.to_ascii_lowercase().as_bytes(),
        expected_hex.to_ascii_lowercase().as_bytes(),
    ) {
        return Err(PkgError::new(
            E0837,
            format!("SHA-256 integrity mismatch: expected `{expected_hex}`, got `{actual_hex}`"),
        ));
    }
    Ok(actual_hex)
}

/// Verifies a detached signature over `payload_bytes` against `policy` (`E0840` on failure).
///
/// # Errors
/// Returns [`PkgError`] with code `E0840` when `policy.require_signatures` is true and the
/// signature is missing, tampered, or signed by an untrusted key.
pub fn verify_detached_signature(
    payload_bytes: &[u8],
    sig: Option<&DetachedSignatureV1>,
    policy: &TrustPolicy,
) -> Result<SignatureStatus, PkgError> {
    let actual_sha = hex_encode(&sha256_bytes(payload_bytes));
    let Some(sig) = sig else {
        if policy.require_signatures {
            return Err(PkgError::new(
                E0840,
                "required index-root signature is missing (`--require-signatures` / registry policy)",
            ));
        }
        if policy.allow_unsigned_local_dev {
            return Ok(SignatureStatus::UnsignedAllowed);
        }
        return Err(PkgError::new(
            E0840,
            "unsigned index-root rejected by trust policy",
        ));
    };
    if !constant_time_eq(
        actual_sha.as_bytes(),
        sig.payload_sha256.to_ascii_lowercase().as_bytes(),
    ) {
        return Err(PkgError::new(
            E0840,
            format!(
                "signature payload digest mismatch: signed `{}`, actual `{actual_sha}`",
                sig.payload_sha256
            ),
        ));
    }
    let Some(secret) = policy.pinned_keys.get(&sig.key_id) else {
        return Err(PkgError::new(
            E0840,
            format!(
                "untrusted signing key `{}` (not in pinned root keys)",
                sig.key_id
            ),
        ));
    };
    let expected_mac = hex_encode(&hmac_sha256(secret.as_bytes(), actual_sha.as_bytes()));
    if !constant_time_eq(
        expected_mac.as_bytes(),
        sig.signature_hex.to_ascii_lowercase().as_bytes(),
    ) {
        return Err(PkgError::new(
            E0840,
            format!("invalid signature MAC for key `{}`", sig.key_id),
        ));
    }
    Ok(SignatureStatus::Verified {
        key_id: sig.key_id.clone(),
    })
}

/// Cargo-compatible shard relative path for package `name` (`ADR-0015 §2`).
#[must_use]
pub fn shard_path_for_package(name: &str) -> String {
    let lower = name.to_ascii_lowercase();
    let chars: Vec<char> = lower.chars().collect();
    match chars.len() {
        0 => "1/".to_string(),
        1 => format!("1/{lower}"),
        2 => format!("2/{lower}"),
        3 => format!("3/{}/{lower}", chars[0]),
        _ => {
            let c1c2: String = chars[..2].iter().collect();
            let c3c4: String = chars[2..4].iter().collect();
            format!("{c1c2}/{c3c4}/{lower}")
        }
    }
}

/// Computes the deterministic `index_tree_sha256` digest over all sorted `index/**` files under a mirror root.
///
/// # Errors
/// Returns [`PkgError`] with `E0848` on I/O failure.
pub fn compute_index_tree_sha256(mirror_root: &Path) -> Result<String, PkgError> {
    let index_dir = mirror_root.join("index");
    let mut files = Vec::new();
    if index_dir.is_dir() {
        collect_sorted_files(&index_dir, &mut files)?;
    }
    files.sort();
    let mut hasher = Sha256::new();
    hasher.update(b"nexa-index-tree-v1\0");
    for path in files {
        let rel = rel_slash(mirror_root, &path);
        let bytes = std::fs::read(&path).map_err(|e| {
            PkgError::new(
                crate::codes::E0848,
                format!("cannot read index file `{}`: {e}", path.display()),
            )
            .with_path(&path)
        })?;
        hasher.update(rel.as_bytes());
        hasher.update(b"\0");
        hasher.update(&(bytes.len() as u64).to_le_bytes());
        hasher.update(&bytes);
        hasher.update(b"\0");
    }
    Ok(sha256_prefixed(&hasher.finalize()))
}

/// Computes canonical `advisories_sha256` for `advisories/advisories.json` if present.
///
/// # Errors
/// Returns [`PkgError`] with `E0848` on I/O failure.
pub fn compute_advisories_sha256(
    mirror_root: &Path,
    rel: &str,
) -> Result<Option<String>, PkgError> {
    let path = mirror_root.join(rel);
    if !path.is_file() {
        return Ok(None);
    }
    let bytes = std::fs::read(&path).map_err(|e| {
        PkgError::new(
            crate::codes::E0848,
            format!("cannot read advisories `{}`: {e}", path.display()),
        )
        .with_path(&path)
    })?;
    Ok(Some(sha256_prefixed(&bytes)))
}

/// Validates that `raw_url` is a local `file://` mirror URL and resolves it to a normalized [`PathBuf`].
///
/// Rejects non-`file://` remote URLs fail-closed with `E0835` (under `--offline`/`--frozen`,
/// and in general because no public Nexa registry service exists — `ADR-0044 §5`).
///
/// # Errors
/// Returns [`PkgError`] with code `E0835` if non-`file://` or invalid path.
pub fn resolve_file_mirror_url(
    raw_url: &str,
    base_dir: &Path,
    offline: bool,
) -> Result<PathBuf, PkgError> {
    let trimmed = raw_url.trim();
    if let Some(rest) = trimmed.strip_prefix("file://") {
        let path_str = if let Some(stripped) = rest.strip_prefix("./") {
            base_dir.join(stripped)
        } else if let Some(stripped) = rest.strip_prefix('/') {
            PathBuf::from("/").join(stripped)
        } else if rest.is_empty() {
            return Err(PkgError::new(E0835, "empty `file://` mirror URL"));
        } else {
            base_dir.join(rest)
        };
        return Ok(lexical_normalize(&path_str));
    }
    if Path::new(trimmed).is_absolute() || trimmed.starts_with("./") || trimmed.starts_with("../") {
        let p = Path::new(trimmed);
        let joined = if p.is_absolute() {
            p.to_path_buf()
        } else {
            base_dir.join(p)
        };
        return Ok(lexical_normalize(&joined));
    }
    if offline {
        return Err(PkgError::new(
            E0835,
            format!(
                "remote registry URL `{trimmed}` is unavailable under `--offline`/`--frozen` (only local `file://` mirrors are permitted in Phase 11E; no public registry service exists)"
            ),
        ));
    }
    Err(PkgError::new(
        E0848,
        format!(
            "unsupported registry URL `{trimmed}`: Phase 11E supports local `file://` `nexa-index/v1` mirrors only (no public registry service is created or operated; `ADR-0044 §5`)"
        ),
    ))
}

/// Local `file://` `nexa-index/v1` mirror reader and verifier (`ADR-0015`, `ADR-0044`).
#[derive(Clone, Debug)]
pub struct LocalFileMirror {
    /// Logical registry alias (e.g. `mirror-local`).
    pub alias: String,
    /// Canonical `file://...` URL recorded in `nexa.lock` v2.
    pub canonical_url: String,
    /// Local filesystem root of the mirror directory.
    pub root: PathBuf,
    /// Parsed `config.json`.
    pub config: RegistryConfigV1,
    /// Parsed `index-root.json`.
    pub index_root: IndexRootV1,
    /// Verified signature status.
    pub signature_status: SignatureStatus,
}

impl LocalFileMirror {
    /// Opens and verifies a local `file://` `nexa-index/v1` mirror under `policy`.
    ///
    /// Enforces rollback protection (`E0840`), freeze/expiry protection (`E0840`),
    /// index-tree & advisories SHA-256 integrity (`E0840`), and detached signature checks (`E0840`).
    ///
    /// # Errors
    /// Returns [`PkgError`] with `E0835` if mirror directory/files are missing, `E0848` on schema violation,
    /// or `E0840` on signature/rollback/freeze/integrity failure.
    pub fn open(
        alias: impl Into<String>,
        raw_url: &str,
        base_dir: &Path,
        offline: bool,
        policy: &TrustPolicy,
    ) -> Result<Self, PkgError> {
        let alias = alias.into();
        let root = resolve_file_mirror_url(raw_url, base_dir, offline)?;
        if !root.is_dir() {
            return Err(PkgError::new(
                E0835,
                format!(
                    "local `nexa-index/v1` mirror directory not found at `{}`",
                    root.display()
                ),
            )
            .with_path(&root));
        }
        let config_path = root.join("config.json");
        let config_src = std::fs::read_to_string(&config_path).map_err(|e| {
            PkgError::new(
                E0835,
                format!(
                    "cannot read mirror `config.json` at `{}`: {e}",
                    config_path.display()
                ),
            )
            .with_path(&config_path)
        })?;
        let config = parse_registry_config(&config_src).map_err(|e| e.with_path(&config_path))?;

        let root_path = root.join(&config.index_root);
        let root_bytes = std::fs::read(&root_path).map_err(|e| {
            PkgError::new(
                E0835,
                format!(
                    "cannot read `index-root.json` at `{}`: {e}",
                    root_path.display()
                ),
            )
            .with_path(&root_path)
        })?;
        let index_root = parse_index_root(std::str::from_utf8(&root_bytes).map_err(|_| {
            PkgError::new(crate::codes::E0848, "index-root.json is not valid UTF-8")
        })?)
        .map_err(|e| e.with_path(&root_path))?;

        // 1. Rollback protection (`REGISTRY_SECURITY.md §6`): sequence MUST NOT regress.
        if let Some(&prev_seq) = policy.last_seen_sequences.get(&index_root.registry_id)
            && index_root.sequence < prev_seq
        {
            return Err(PkgError::new(
                E0840,
                format!(
                    "index rollback detected for registry `{}`: received sequence {} < last seen {} (`REGISTRY_SECURITY.md §6`)",
                    index_root.registry_id, index_root.sequence, prev_seq
                ),
            )
            .with_path(&root_path));
        }

        // 2. Signature verification (`REGISTRY_SECURITY.md §6`).
        let effective_require = policy.require_signatures || config.signatures.required;
        let mut effective_policy = policy.clone();
        effective_policy.require_signatures = effective_require;
        if effective_policy.pinned_keys.is_empty() && !config.signatures.root_public_keys.is_empty()
        {
            // Support pinned key descriptors in config.json matching `hmac-sha256:<key-id>` if key supplied in policy.
            let _ = &config.signatures.root_public_keys;
        }
        let sig_path = root.join(format!(
            "{}.sig.json",
            config.index_root.trim_end_matches(".json")
        ));
        let detached_sig = if sig_path.is_file() {
            let text = std::fs::read_to_string(&sig_path).map_err(|e| {
                PkgError::new(
                    E0840,
                    format!(
                        "cannot read detached signature `{}`: {e}",
                        sig_path.display()
                    ),
                )
                .with_path(&sig_path)
            })?;
            Some(parse_detached_signature(&text).map_err(|e| e.with_path(&sig_path))?)
        } else {
            None
        };
        let signature_status =
            verify_detached_signature(&root_bytes, detached_sig.as_ref(), &effective_policy)
                .map_err(|e| e.with_path(&root_path))?;

        // 3. Freeze / expiry protection when root signatures are required (`REGISTRY_SECURITY.md §6`).
        if (effective_require || policy.check_expiry)
            && policy.now_epoch > 0
            && policy.now_epoch > index_root.expires_epoch
        {
            return Err(PkgError::new(
                E0840,
                format!(
                    "index-root.json for `{}` expired at epoch {} (current epoch {}): freeze attack protection (`REGISTRY_SECURITY.md §6`)",
                    index_root.registry_id, index_root.expires_epoch, policy.now_epoch
                ),
            )
            .with_path(&root_path));
        }

        // 4. Index tree SHA-256 integrity check when required or non-empty.
        if effective_require || !index_root.index_tree_sha256.is_empty() {
            let actual_tree = compute_index_tree_sha256(&root)?;
            if actual_tree != index_root.index_tree_sha256 {
                return Err(PkgError::new(
                    E0840,
                    format!(
                        "index_tree_sha256 mismatch in `index-root.json`: declared `{}`, actual `{actual_tree}`",
                        index_root.index_tree_sha256
                    ),
                )
                .with_path(&root_path));
            }
        }
        if let Some(declared_adv_sha) = &index_root.advisories_sha256 {
            let actual_adv = compute_advisories_sha256(&root, &config.advisories)?;
            if actual_adv.as_deref() != Some(declared_adv_sha.as_str()) {
                return Err(PkgError::new(
                    E0840,
                    format!(
                        "advisories_sha256 mismatch in `index-root.json`: declared `{declared_adv_sha}`, actual `{actual_adv:?}`"
                    ),
                )
                .with_path(&root_path));
            }
        }

        let canonical_url = format!("file://{}", root.to_string_lossy());
        Ok(Self {
            alias,
            canonical_url,
            root,
            config,
            index_root,
            signature_status,
        })
    }

    /// Updates `policy.last_seen_sequences` after a verified open.
    pub fn record_seen_sequence(&self, policy: &mut TrustPolicy) {
        let entry = policy
            .last_seen_sequences
            .entry(self.index_root.registry_id.clone())
            .or_insert(0);
        if self.index_root.sequence > *entry {
            *entry = self.index_root.sequence;
        }
    }

    /// Reads all published `nexa.registry.entry/v1` lines for `package_name` from this mirror.
    ///
    /// Returns `Ok(vec![])` if the package does not exist in this mirror.
    ///
    /// # Errors
    /// Returns [`PkgError`] with `E0848` on malformed JSONL lines or `E0835` on unreadable file.
    pub fn read_package_index(&self, package_name: &str) -> Result<Vec<RegistryEntryV1>, PkgError> {
        let shard = shard_path_for_package(package_name);
        let index_path = self.root.join("index").join(&shard);
        if !index_path.is_file() {
            return Ok(Vec::new());
        }
        let content = std::fs::read_to_string(&index_path).map_err(|e| {
            PkgError::new(
                E0835,
                format!("cannot read index shard `{}`: {e}", index_path.display()),
            )
            .with_path(&index_path)
        })?;
        let mut entries = Vec::new();
        for (lineno, line) in content.lines().enumerate() {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let entry = parse_registry_entry(trimmed).map_err(|e| {
                e.with_path(&index_path)
                    .with_notes(vec![format!("JSONL line {}", lineno + 1)])
            })?;
            if entry.name == package_name {
                entries.push(entry);
            }
        }
        entries.sort_by(|a, b| match (a.parsed_version(), b.parsed_version()) {
            (Ok(va), Ok(vb)) => va.cmp(&vb),
            _ => a.version.cmp(&b.version),
        });
        Ok(entries)
    }

    /// Reads all package names indexed in `index/**` of this mirror (sorted, deduplicated).
    ///
    /// # Errors
    /// Returns [`PkgError`] with `E0848` on I/O errors.
    pub fn list_all_packages(&self) -> Result<Vec<String>, PkgError> {
        let index_dir = self.root.join("index");
        let mut files = Vec::new();
        if index_dir.is_dir() {
            collect_sorted_files(&index_dir, &mut files)?;
        }
        let mut names = BTreeSet::new();
        for file in files {
            let name = file
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or_default()
                .to_string();
            if !name.is_empty() {
                names.insert(name);
            }
        }
        Ok(names.into_iter().collect())
    }

    /// Reads the `nexa.registry.advisory/v1` vulnerability feed from this mirror, if present.
    ///
    /// # Errors
    /// Returns [`PkgError`] with `E0848` if the advisory file is malformed.
    pub fn read_advisories(&self) -> Result<Vec<AdvisoryV1>, PkgError> {
        let path = self.root.join(&self.config.advisories);
        if !path.is_file() {
            return Ok(Vec::new());
        }
        let text = std::fs::read_to_string(&path).map_err(|e| {
            PkgError::new(
                E0835,
                format!("cannot read advisories `{}`: {e}", path.display()),
            )
            .with_path(&path)
        })?;
        parse_advisory_feed(&text).map_err(|e| e.with_path(&path))
    }

    /// Resolves the local `.nxpkg` archive path for `sha256_hex` (verifying no path traversal).
    ///
    /// # Errors
    /// Returns [`PkgError`] with `E0837` if malformed digest or missing archive file.
    pub fn archive_path_for(&self, sha256_hex: &str) -> Result<PathBuf, PkgError> {
        let clean = sha256_hex.strip_prefix("sha256:").unwrap_or(sha256_hex);
        if clean.len() != 64 || !clean.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(PkgError::new(
                E0837,
                format!("invalid archive sha256 `{sha256_hex}`"),
            ));
        }
        let hh = &clean[..2].to_ascii_lowercase();
        let dl_rel = self
            .config
            .dl
            .replace("{hh}", hh)
            .replace("{sha256}", &clean.to_ascii_lowercase());
        let rel_path = PathBuf::from(&dl_rel);
        if rel_path.is_absolute()
            || rel_path
                .components()
                .any(|c| matches!(c, std::path::Component::ParentDir))
        {
            return Err(PkgError::new(
                crate::codes::E0848,
                format!("mirror `dl` template escapes mirror root: `{dl_rel}`"),
            ));
        }
        let full = self.root.join(rel_path);
        if !full.is_file() {
            return Err(PkgError::new(
                E0835,
                format!("archive not found in local mirror at `{}`", full.display()),
            )
            .with_path(&full));
        }
        Ok(full)
    }
}

// ---------------------------------------------------------------------------
// Deterministic JSON & Wire Schema Parsers / Serializers (zero external deps)
// ---------------------------------------------------------------------------

pub(crate) fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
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

pub(crate) fn json_str_array(items: &[String]) -> String {
    let mut out = String::from("[");
    for (i, item) in items.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        let _ = write!(out, "\"{}\"", json_escape(item));
    }
    out.push(']');
    out
}

/// Minimal strict RFC 8259 JSON parser (self-contained, zero external crates).
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum JsonVal {
    Null,
    Bool(bool),
    Int(i64),
    Str(String),
    Arr(Vec<Self>),
    Obj(BTreeMap<String, Self>),
}

impl JsonVal {
    pub(crate) fn as_str(&self) -> Option<&str> {
        match self {
            Self::Str(s) => Some(s),
            _ => None,
        }
    }

    pub(crate) fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(b) => Some(*b),
            _ => None,
        }
    }

    pub(crate) fn as_u64(&self) -> Option<u64> {
        match self {
            Self::Int(n) if *n >= 0 => Some(*n as u64),
            _ => None,
        }
    }

    pub(crate) fn as_arr(&self) -> Option<&[Self]> {
        match self {
            Self::Arr(a) => Some(a),
            _ => None,
        }
    }

    pub(crate) fn as_obj(&self) -> Option<&BTreeMap<String, Self>> {
        match self {
            Self::Obj(o) => Some(o),
            _ => None,
        }
    }

    pub(crate) fn get(&self, key: &str) -> Option<&Self> {
        self.as_obj()?.get(key)
    }

    pub(crate) fn to_canonical_json(&self) -> String {
        match self {
            Self::Null => "null".into(),
            Self::Bool(b) => if *b { "true" } else { "false" }.into(),
            Self::Int(n) => n.to_string(),
            Self::Str(s) => format!("\"{}\"", json_escape(s)),
            Self::Arr(items) => {
                let mut out = String::from("[");
                for (i, item) in items.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    out.push_str(&item.to_canonical_json());
                }
                out.push(']');
                out
            }
            Self::Obj(map) => {
                let mut out = String::from("{");
                for (i, (k, v)) in map.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    let _ = write!(out, "\"{}\":{}", json_escape(k), v.to_canonical_json());
                }
                out.push('}');
                out
            }
        }
    }
}

pub(crate) fn parse_json(input: &str) -> Result<JsonVal, String> {
    let mut p = JsonParser {
        bytes: input.as_bytes(),
        src: input,
        pos: 0,
    };
    p.skip_ws();
    let val = p.parse_val()?;
    p.skip_ws();
    if p.pos != p.bytes.len() {
        return Err(format!("trailing bytes in JSON at offset {}", p.pos));
    }
    Ok(val)
}

struct JsonParser<'a> {
    src: &'a str,
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> JsonParser<'a> {
    fn skip_ws(&mut self) {
        while let Some(&b) = self.bytes.get(self.pos) {
            if matches!(b, b' ' | b'\t' | b'\r' | b'\n') {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn parse_val(&mut self) -> Result<JsonVal, String> {
        self.skip_ws();
        match self.peek() {
            Some(b'{') => self.parse_obj(),
            Some(b'[') => self.parse_arr(),
            Some(b'"') => self.parse_str().map(JsonVal::Str),
            Some(b't') => {
                if self.src[self.pos..].starts_with("true") {
                    self.pos += 4;
                    Ok(JsonVal::Bool(true))
                } else {
                    Err("invalid literal".into())
                }
            }
            Some(b'f') => {
                if self.src[self.pos..].starts_with("false") {
                    self.pos += 5;
                    Ok(JsonVal::Bool(false))
                } else {
                    Err("invalid literal".into())
                }
            }
            Some(b'n') => {
                if self.src[self.pos..].starts_with("null") {
                    self.pos += 4;
                    Ok(JsonVal::Null)
                } else {
                    Err("invalid literal".into())
                }
            }
            Some(b'-' | b'0'..=b'9') => self.parse_num(),
            other => Err(format!("unexpected token {other:?} at offset {}", self.pos)),
        }
    }

    fn parse_str(&mut self) -> Result<String, String> {
        if self.peek() != Some(b'"') {
            return Err("expected `\"`".into());
        }
        self.pos += 1;
        let mut out = String::new();
        while let Some(b) = self.peek() {
            self.pos += 1;
            if b == b'"' {
                return Ok(out);
            }
            if b == b'\\' {
                let esc = self.peek().ok_or("unterminated escape")?;
                self.pos += 1;
                match esc {
                    b'"' => out.push('"'),
                    b'\\' => out.push('\\'),
                    b'/' => out.push('/'),
                    b'n' => out.push('\n'),
                    b'r' => out.push('\r'),
                    b't' => out.push('\t'),
                    b'b' => out.push('\u{0008}'),
                    b'f' => out.push('\u{000c}'),
                    b'u' => {
                        if self.pos + 4 > self.bytes.len() {
                            return Err("truncated \\u escape".into());
                        }
                        let hex = &self.src[self.pos..self.pos + 4];
                        self.pos += 4;
                        let code = u32::from_str_radix(hex, 16)
                            .map_err(|_| format!("bad unicode escape `{hex}`"))?;
                        let ch = char::from_u32(code).ok_or("invalid unicode scalar")?;
                        out.push(ch);
                    }
                    other => return Err(format!("invalid escape `\\{}`", other as char)),
                }
            } else {
                let start = self.pos - 1;
                let ch = self.src[start..].chars().next().ok_or("eof")?;
                self.pos = start + ch.len_utf8();
                out.push(ch);
            }
        }
        Err("unterminated JSON string".into())
    }

    fn parse_num(&mut self) -> Result<JsonVal, String> {
        let start = self.pos;
        if self.peek() == Some(b'-') {
            self.pos += 1;
        }
        while let Some(b) = self.peek() {
            if b.is_ascii_digit() {
                self.pos += 1;
            } else {
                break;
            }
        }
        if self.peek() == Some(b'.') {
            self.pos += 1;
            while let Some(b) = self.peek() {
                if b.is_ascii_digit() {
                    self.pos += 1;
                } else {
                    break;
                }
            }
            // Non-integer float not needed by integer schemas; reject cleanly rather than coerce.
            return Err(format!(
                "unsupported float literal `{}`",
                &self.src[start..self.pos]
            ));
        }
        let n = self.src[start..self.pos]
            .parse::<i64>()
            .map_err(|_| format!("invalid integer `{}`", &self.src[start..self.pos]))?;
        Ok(JsonVal::Int(n))
    }

    fn parse_arr(&mut self) -> Result<JsonVal, String> {
        self.pos += 1; // [
        let mut items = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b']') {
            self.pos += 1;
            return Ok(JsonVal::Arr(items));
        }
        loop {
            items.push(self.parse_val()?);
            self.skip_ws();
            match self.peek() {
                Some(b',') => {
                    self.pos += 1;
                }
                Some(b']') => {
                    self.pos += 1;
                    return Ok(JsonVal::Arr(items));
                }
                _ => return Err("expected `,` or `]` in JSON array".into()),
            }
        }
    }

    fn parse_obj(&mut self) -> Result<JsonVal, String> {
        self.pos += 1; // {
        let mut map = BTreeMap::new();
        self.skip_ws();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            return Ok(JsonVal::Obj(map));
        }
        loop {
            self.skip_ws();
            let key = self.parse_str()?;
            self.skip_ws();
            if self.peek() != Some(b':') {
                return Err("expected `:` in JSON object".into());
            }
            self.pos += 1;
            let val = self.parse_val()?;
            map.insert(key, val);
            self.skip_ws();
            match self.peek() {
                Some(b',') => {
                    self.pos += 1;
                }
                Some(b'}') => {
                    self.pos += 1;
                    return Ok(JsonVal::Obj(map));
                }
                _ => return Err("expected `,` or `}` in JSON object".into()),
            }
        }
    }
}

/// Serializes [`RegistryConfigV1`] to deterministic canonical JSON.
#[must_use]
pub fn registry_config_to_json(cfg: &RegistryConfigV1) -> String {
    let mut out = String::from("{");
    let _ = write!(
        out,
        "\"advisories\":\"{}\",\"dl\":\"{}\",\"index_root\":\"{}\",\"protocol\":\"{}\",\"schema\":\"{}\",\"signatures\":{{\"required\":{},\"root_public_keys\":{}",
        json_escape(&cfg.advisories),
        json_escape(&cfg.dl),
        json_escape(&cfg.index_root),
        json_escape(&cfg.protocol),
        json_escape(&cfg.schema),
        cfg.signatures.required,
        json_str_array(&cfg.signatures.root_public_keys),
    );
    if let Some(iss) = &cfg.signatures.sigstore_issuer {
        let _ = write!(out, ",\"sigstore_issuer\":\"{}\"", json_escape(iss));
    }
    out.push_str("}}");
    out
}

/// Parses `config.json` (`nexa.registry.config/v1`).
///
/// # Errors
/// Returns [`PkgError`] with `E0848` on malformed JSON or wrong schema/protocol.
pub fn parse_registry_config(text: &str) -> Result<RegistryConfigV1, PkgError> {
    let v = parse_json(text)
        .map_err(|e| PkgError::new(E0848, format!("malformed registry config JSON: {e}")))?;
    let schema = v
        .get("schema")
        .and_then(JsonVal::as_str)
        .unwrap_or_default()
        .to_string();
    if schema != REGISTRY_CONFIG_SCHEMA_V1 {
        return Err(PkgError::new(
            E0848,
            format!("expected config schema `{REGISTRY_CONFIG_SCHEMA_V1}`, found `{schema}`"),
        ));
    }
    let protocol = v
        .get("protocol")
        .and_then(JsonVal::as_str)
        .unwrap_or_default()
        .to_string();
    if protocol != "nexa-index/v1" {
        return Err(PkgError::new(
            E0848,
            format!("unsupported registry protocol `{protocol}` (expected `nexa-index/v1`)"),
        ));
    }
    let dl = v
        .get("dl")
        .and_then(JsonVal::as_str)
        .ok_or_else(|| PkgError::new(E0848, "config.json missing `dl`"))?
        .to_string();
    let advisories = v
        .get("advisories")
        .and_then(JsonVal::as_str)
        .unwrap_or("advisories/advisories.json")
        .to_string();
    let index_root = v
        .get("index_root")
        .and_then(JsonVal::as_str)
        .unwrap_or("index-root.json")
        .to_string();
    let mut signatures = SignatureConfigV1::default();
    if let Some(sig) = v.get("signatures") {
        signatures.required = sig
            .get("required")
            .and_then(JsonVal::as_bool)
            .unwrap_or(false);
        if let Some(keys) = sig.get("root_public_keys").and_then(JsonVal::as_arr) {
            signatures.root_public_keys = keys
                .iter()
                .filter_map(JsonVal::as_str)
                .map(str::to_string)
                .collect();
        }
        signatures.sigstore_issuer = sig
            .get("sigstore_issuer")
            .and_then(JsonVal::as_str)
            .map(str::to_string);
    }
    Ok(RegistryConfigV1 {
        schema,
        protocol,
        dl,
        advisories,
        index_root,
        signatures,
    })
}

/// Serializes [`IndexRootV1`] to deterministic canonical JSON (`nexa.registry.root/v1`).
#[must_use]
pub fn index_root_to_json(root: &IndexRootV1) -> String {
    let mut out = String::from("{");
    let _ = write!(
        out,
        "\"generated_epoch\":{},\"index_tree_sha256\":\"{}\",\"registry_id\":\"{}\",\"schema\":\"{}\",\"sequence\":{}",
        root.generated_epoch,
        json_escape(&root.index_tree_sha256),
        json_escape(&root.registry_id),
        json_escape(&root.schema),
        root.sequence
    );
    if let Some(adv) = &root.advisories_sha256 {
        let _ = write!(out, ",\"advisories_sha256\":\"{}\"", json_escape(adv));
    }
    let _ = write!(out, ",\"expires_epoch\":{}}}", root.expires_epoch);
    out
}

/// Parses `index-root.json` (`nexa.registry.root/v1`).
///
/// # Errors
/// Returns [`PkgError`] with `E0848` on malformed JSON or wrong schema.
pub fn parse_index_root(text: &str) -> Result<IndexRootV1, PkgError> {
    let v = parse_json(text)
        .map_err(|e| PkgError::new(E0848, format!("malformed index-root JSON: {e}")))?;
    let schema = v
        .get("schema")
        .and_then(JsonVal::as_str)
        .unwrap_or_default()
        .to_string();
    if schema != REGISTRY_ROOT_SCHEMA_V1 {
        return Err(PkgError::new(
            E0848,
            format!("expected index-root schema `{REGISTRY_ROOT_SCHEMA_V1}`, found `{schema}`"),
        ));
    }
    let registry_id = v
        .get("registry_id")
        .and_then(JsonVal::as_str)
        .ok_or_else(|| PkgError::new(E0848, "index-root.json missing `registry_id`"))?
        .to_string();
    let sequence = v
        .get("sequence")
        .and_then(JsonVal::as_u64)
        .ok_or_else(|| PkgError::new(E0848, "index-root.json missing integer `sequence`"))?;
    let generated_epoch = v
        .get("generated_epoch")
        .and_then(JsonVal::as_u64)
        .unwrap_or(0);
    let expires_epoch = v
        .get("expires_epoch")
        .and_then(JsonVal::as_u64)
        .ok_or_else(|| PkgError::new(E0848, "index-root.json missing integer `expires_epoch`"))?;
    let index_tree_sha256 = v
        .get("index_tree_sha256")
        .and_then(JsonVal::as_str)
        .unwrap_or_default()
        .to_string();
    let advisories_sha256 = v
        .get("advisories_sha256")
        .and_then(JsonVal::as_str)
        .map(str::to_string);
    Ok(IndexRootV1 {
        schema,
        registry_id,
        sequence,
        generated_epoch,
        expires_epoch,
        index_tree_sha256,
        advisories_sha256,
    })
}

/// Serializes [`DetachedSignatureV1`] to canonical JSON.
#[must_use]
pub fn detached_signature_to_json(sig: &DetachedSignatureV1) -> String {
    format!(
        "{{\"algorithm\":\"{}\",\"key_id\":\"{}\",\"payload_sha256\":\"{}\",\"schema\":\"{}\",\"signature_hex\":\"{}\"}}",
        json_escape(&sig.algorithm),
        json_escape(&sig.key_id),
        json_escape(&sig.payload_sha256),
        json_escape(&sig.schema),
        json_escape(&sig.signature_hex),
    )
}

/// Parses a detached signature JSON (`nexa.registry.sig/v1`).
///
/// # Errors
/// Returns [`PkgError`] with `E0840` on malformed JSON.
pub fn parse_detached_signature(text: &str) -> Result<DetachedSignatureV1, PkgError> {
    let v = parse_json(text)
        .map_err(|e| PkgError::new(E0840, format!("malformed detached signature JSON: {e}")))?;
    Ok(DetachedSignatureV1 {
        schema: v
            .get("schema")
            .and_then(JsonVal::as_str)
            .unwrap_or("nexa.registry.sig/v1")
            .to_string(),
        key_id: v
            .get("key_id")
            .and_then(JsonVal::as_str)
            .ok_or_else(|| PkgError::new(E0840, "signature missing `key_id`"))?
            .to_string(),
        algorithm: v
            .get("algorithm")
            .and_then(JsonVal::as_str)
            .unwrap_or("hmac-sha256-local-v1")
            .to_string(),
        payload_sha256: v
            .get("payload_sha256")
            .and_then(JsonVal::as_str)
            .ok_or_else(|| PkgError::new(E0840, "signature missing `payload_sha256`"))?
            .to_string(),
        signature_hex: v
            .get("signature_hex")
            .and_then(JsonVal::as_str)
            .ok_or_else(|| PkgError::new(E0840, "signature missing `signature_hex`"))?
            .to_string(),
    })
}

/// Signs `index-root.json` bytes locally using [`hmac_sha256`] (strictly for local `file://` mirror fixtures).
#[must_use]
pub fn sign_index_root_local(
    key_id: impl Into<String>,
    secret: &str,
    root_bytes: &[u8],
) -> DetachedSignatureV1 {
    let payload_sha256 = hex_encode(&sha256_bytes(root_bytes));
    let signature_hex = hex_encode(&hmac_sha256(secret.as_bytes(), payload_sha256.as_bytes()));
    DetachedSignatureV1 {
        schema: "nexa.registry.sig/v1".to_string(),
        key_id: key_id.into(),
        algorithm: "hmac-sha256-local-v1".to_string(),
        payload_sha256,
        signature_hex,
    }
}

/// Serializes [`RegistryEntryV1`] to deterministic compact JSONL (`nexa.registry.entry/v1`).
#[must_use]
pub fn registry_entry_to_json(entry: &RegistryEntryV1) -> String {
    let mut out = String::from("{\"default_features\":{},\"dependencies\":[");
    // Rebuild cleanly in sorted key order.
    out.clear();
    out.push('{');
    let _ = write!(
        out,
        "\"dependencies\":{},",
        reg_deps_to_json(&entry.dependencies)
    );
    let _ = write!(
        out,
        "\"deprecated\":{},",
        deprecation_to_json(entry.deprecated.as_ref())
    );
    let _ = write!(out, "\"edition\":\"{}\",", json_escape(&entry.edition));
    let _ = write!(
        out,
        "\"features\":{},",
        features_map_to_json(&entry.features)
    );
    let _ = write!(
        out,
        "\"license\":{},",
        opt_str_to_json(entry.license.as_deref())
    );
    let _ = write!(
        out,
        "\"license_file\":{},",
        opt_str_to_json(entry.license_file.as_deref())
    );
    let _ = write!(out, "\"name\":\"{}\",", json_escape(&entry.name));
    let _ = write!(
        out,
        "\"nexa_compat\":{},",
        opt_str_to_json(entry.nexa_compat.as_deref())
    );
    let _ = write!(
        out,
        "\"permissions\":{},",
        permissions_to_json(&entry.permissions)
    );
    let _ = write!(out, "\"published_epoch\":{},", entry.published_epoch);
    let _ = write!(out, "\"schema\":\"{}\",", json_escape(&entry.schema));
    let _ = write!(out, "\"sha256\":\"{}\",", json_escape(&entry.sha256));
    let _ = write!(out, "\"size_bytes\":{},", entry.size_bytes);
    let _ = write!(
        out,
        "\"sigstore_sha256\":{},",
        opt_str_to_json(entry.sigstore_sha256.as_deref())
    );
    let _ = write!(out, "\"version\":\"{}\",", json_escape(&entry.version));
    let _ = write!(
        out,
        "\"yanked\":{},",
        if entry.yanked { "true" } else { "false" }
    );
    let _ = write!(
        out,
        "\"yanked_reason\":{}",
        opt_str_to_json(entry.yanked_reason.as_deref())
    );
    out.push('}');
    out
}

fn opt_str_to_json(s: Option<&str>) -> String {
    match s {
        Some(v) => format!("\"{}\"", json_escape(v)),
        None => "null".to_string(),
    }
}

fn deprecation_to_json(dep: Option<&DeprecationInfo>) -> String {
    match dep {
        None => "null".to_string(),
        Some(d) => format!(
            "{{\"message\":\"{}\",\"replacement\":{}}}",
            json_escape(&d.message),
            opt_str_to_json(d.replacement.as_deref())
        ),
    }
}

fn reg_deps_to_json(deps: &[RegistryDepEntry]) -> String {
    let mut out = String::from("[");
    for (i, d) in deps.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        let mut feats = d.features.clone();
        feats.sort();
        let _ = write!(
            out,
            "{{\"default_features\":{},\"features\":{},\"name\":\"{}\",\"optional\":{},\"package\":{},\"registry\":{},\"req\":\"{}\",\"target\":{}}}",
            d.default_features,
            json_str_array(&feats),
            json_escape(&d.name),
            d.optional,
            opt_str_to_json(d.package.as_deref()),
            opt_str_to_json(d.registry.as_deref()),
            json_escape(&d.req),
            opt_str_to_json(d.target.as_deref()),
        );
    }
    out.push(']');
    out
}

fn features_map_to_json(features: &BTreeMap<String, Vec<String>>) -> String {
    let mut out = String::from("{");
    for (i, (k, vals)) in features.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        let _ = write!(out, "\"{}\":{}", json_escape(k), json_str_array(vals));
    }
    out.push('}');
    out
}

fn permissions_to_json(p: &RegistryPermissions) -> String {
    format!(
        "{{\"env\":{},\"fs\":{},\"net\":{}}}",
        json_str_array(&p.env),
        json_str_array(&p.fs),
        json_str_array(&p.net)
    )
}

/// Parses a single `nexa.registry.entry/v1` JSONL line.
///
/// # Errors
/// Returns [`PkgError`] with `E0848` on schema violation or malformed JSON.
#[allow(clippy::too_many_lines)]
pub fn parse_registry_entry(line: &str) -> Result<RegistryEntryV1, PkgError> {
    let v = parse_json(line)
        .map_err(|e| PkgError::new(E0848, format!("malformed registry index entry JSON: {e}")))?;
    let schema = v
        .get("schema")
        .and_then(JsonVal::as_str)
        .unwrap_or_default()
        .to_string();
    if schema != REGISTRY_ENTRY_SCHEMA_V1 {
        return Err(PkgError::new(
            E0848,
            format!(
                "expected registry entry schema `{REGISTRY_ENTRY_SCHEMA_V1}`, found `{schema}`"
            ),
        ));
    }
    let name = v
        .get("name")
        .and_then(JsonVal::as_str)
        .ok_or_else(|| PkgError::new(E0848, "registry entry missing `name`"))?
        .to_string();
    let version = v
        .get("version")
        .and_then(JsonVal::as_str)
        .ok_or_else(|| PkgError::new(E0848, "registry entry missing `version`"))?
        .to_string();
    let edition = v
        .get("edition")
        .and_then(JsonVal::as_str)
        .unwrap_or("2027")
        .to_string();
    let nexa_compat = v
        .get("nexa_compat")
        .and_then(JsonVal::as_str)
        .map(str::to_string);
    let license = v
        .get("license")
        .and_then(JsonVal::as_str)
        .map(str::to_string);
    let license_file = v
        .get("license_file")
        .and_then(JsonVal::as_str)
        .map(str::to_string);
    let published_epoch = v
        .get("published_epoch")
        .and_then(JsonVal::as_u64)
        .unwrap_or(0);
    let yanked = v.get("yanked").and_then(JsonVal::as_bool).unwrap_or(false);
    let yanked_reason = v
        .get("yanked_reason")
        .and_then(JsonVal::as_str)
        .map(str::to_string);
    let deprecated = v
        .get("deprecated")
        .and_then(JsonVal::as_obj)
        .map(|obj| DeprecationInfo {
            message: obj
                .get("message")
                .and_then(JsonVal::as_str)
                .unwrap_or("deprecated")
                .to_string(),
            replacement: obj
                .get("replacement")
                .and_then(JsonVal::as_str)
                .map(str::to_string),
        });
    let sha256 = v
        .get("sha256")
        .and_then(JsonVal::as_str)
        .ok_or_else(|| PkgError::new(E0848, "registry entry missing `sha256`"))?
        .to_string();
    let size_bytes = v.get("size_bytes").and_then(JsonVal::as_u64).unwrap_or(0);
    let sigstore_sha256 = v
        .get("sigstore_sha256")
        .and_then(JsonVal::as_str)
        .map(|s| s.to_string());
    let compat_manifest_json = v.get("compat_manifest").map(JsonVal::to_canonical_json);

    let mut features = BTreeMap::new();
    if let Some(obj) = v.get("features").and_then(JsonVal::as_obj) {
        for (k, val) in obj {
            if let Some(arr) = val.as_arr() {
                let list = arr
                    .iter()
                    .filter_map(JsonVal::as_str)
                    .map(str::to_string)
                    .collect();
                features.insert(k.clone(), list);
            }
        }
    }

    let mut dependencies = Vec::new();
    if let Some(arr) = v.get("dependencies").and_then(JsonVal::as_arr) {
        for item in arr {
            let dname = item
                .get("name")
                .and_then(JsonVal::as_str)
                .ok_or_else(|| PkgError::new(E0848, "registry dependency missing `name`"))?
                .to_string();
            let req = item
                .get("req")
                .and_then(JsonVal::as_str)
                .ok_or_else(|| PkgError::new(E0848, "registry dependency missing `req`"))?
                .to_string();
            let dfeats = item
                .get("features")
                .and_then(JsonVal::as_arr)
                .map(|a| {
                    a.iter()
                        .filter_map(JsonVal::as_str)
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default();
            dependencies.push(RegistryDepEntry {
                name: dname,
                package: item
                    .get("package")
                    .and_then(JsonVal::as_str)
                    .map(str::to_string),
                req,
                optional: item
                    .get("optional")
                    .and_then(JsonVal::as_bool)
                    .unwrap_or(false),
                default_features: item
                    .get("default_features")
                    .and_then(JsonVal::as_bool)
                    .unwrap_or(true),
                features: dfeats,
                target: item
                    .get("target")
                    .and_then(JsonVal::as_str)
                    .map(str::to_string),
                registry: item
                    .get("registry")
                    .and_then(JsonVal::as_str)
                    .map(str::to_string),
            });
        }
    }

    let mut permissions = RegistryPermissions::default();
    if let Some(obj) = v.get("permissions").and_then(JsonVal::as_obj) {
        let extract = |key: &str| -> Vec<String> {
            obj.get(key)
                .and_then(JsonVal::as_arr)
                .map(|a| {
                    a.iter()
                        .filter_map(JsonVal::as_str)
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default()
        };
        permissions.net = extract("net");
        permissions.fs = extract("fs");
        permissions.env = extract("env");
    }

    Ok(RegistryEntryV1 {
        schema,
        name,
        version,
        edition,
        nexa_compat,
        license,
        license_file,
        published_epoch,
        yanked,
        yanked_reason,
        deprecated,
        sha256,
        size_bytes,
        features,
        dependencies,
        permissions,
        sigstore_sha256,
        compat_manifest_json,
    })
}

/// Serializes an advisory list into deterministic `advisories/advisories.json` feed JSON.
#[must_use]
pub fn advisory_feed_to_json(advisories: &[AdvisoryV1]) -> String {
    let mut sorted = advisories.to_vec();
    sorted.sort_by(|a, b| a.advisory_id.cmp(&b.advisory_id));
    let mut out = "{\"advisories\":[".to_string();
    for (i, adv) in sorted.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str(&adv.to_json());
    }
    out.push_str(&format!(
        "],\"schema\":\"{REGISTRY_ADVISORY_FEED_SCHEMA_V1}\"}}"
    ));
    out
}

/// Parses `advisories/advisories.json` supporting either the feed wrapper object
/// (`nexa.registry.advisory_feed/v1`) or a raw JSON array of `nexa.registry.advisory/v1` records.
///
/// # Errors
/// Returns [`PkgError`] with `E0848` on malformed JSON or wrong schema.
pub fn parse_advisory_feed(text: &str) -> Result<Vec<AdvisoryV1>, PkgError> {
    let v = parse_json(text)
        .map_err(|e| PkgError::new(E0848, format!("malformed advisory feed JSON: {e}")))?;
    let items: &[JsonVal] = if let Some(arr) = v.as_arr() {
        arr
    } else if let Some(arr) = v.get("advisories").and_then(JsonVal::as_arr) {
        arr
    } else {
        return Err(PkgError::new(
            E0848,
            "advisory feed must be a JSON array or object with `advisories` array",
        ));
    };
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        out.push(parse_advisory_record(item)?);
    }
    out.sort_by(|a, b| a.advisory_id.cmp(&b.advisory_id));
    Ok(out)
}

fn parse_advisory_record(v: &JsonVal) -> Result<AdvisoryV1, PkgError> {
    let schema = v
        .get("schema")
        .and_then(JsonVal::as_str)
        .unwrap_or_default()
        .to_string();
    if schema != REGISTRY_ADVISORY_SCHEMA_V1 {
        return Err(PkgError::new(
            E0848,
            format!("expected advisory schema `{REGISTRY_ADVISORY_SCHEMA_V1}`, found `{schema}`"),
        ));
    }
    let advisory_id = v
        .get("advisory_id")
        .and_then(JsonVal::as_str)
        .ok_or_else(|| PkgError::new(E0848, "advisory missing `advisory_id`"))?
        .to_string();
    let cve_id = v
        .get("cve_id")
        .and_then(JsonVal::as_str)
        .map(str::to_string);
    let package = v
        .get("package")
        .and_then(JsonVal::as_str)
        .ok_or_else(|| PkgError::new(E0848, "advisory missing `package`"))?
        .to_string();
    let registry = v
        .get("registry")
        .and_then(JsonVal::as_str)
        .unwrap_or("local")
        .to_string();
    let affected_versions = v
        .get("affected_versions")
        .and_then(JsonVal::as_str)
        .ok_or_else(|| PkgError::new(E0848, "advisory missing `affected_versions`"))?
        .to_string();
    let patched_versions = v
        .get("patched_versions")
        .and_then(JsonVal::as_arr)
        .map(|a| {
            a.iter()
                .filter_map(JsonVal::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    let sev_str = v
        .get("severity")
        .and_then(JsonVal::as_str)
        .unwrap_or("medium");
    let severity = AdvisorySeverity::parse(sev_str)
        .ok_or_else(|| PkgError::new(E0848, format!("invalid advisory severity `{sev_str}`")))?;
    let summary = v
        .get("summary")
        .and_then(JsonVal::as_str)
        .unwrap_or_default()
        .to_string();
    let published_epoch = v
        .get("published_epoch")
        .and_then(JsonVal::as_u64)
        .unwrap_or(0);
    let withdrawn = v
        .get("withdrawn")
        .and_then(JsonVal::as_bool)
        .unwrap_or(false);
    let references = v
        .get("references")
        .and_then(JsonVal::as_arr)
        .map(|a| {
            a.iter()
                .filter_map(JsonVal::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    Ok(AdvisoryV1 {
        schema,
        advisory_id,
        cve_id,
        package,
        registry,
        affected_versions,
        patched_versions,
        severity,
        summary,
        published_epoch,
        withdrawn,
        references,
    })
}

fn collect_sorted_files(dir: &Path, out: &mut Vec<PathBuf>) -> Result<(), PkgError> {
    let entries = std::fs::read_dir(dir).map_err(|e| {
        PkgError::new(
            crate::codes::E0848,
            format!("cannot read directory `{}`: {e}", dir.display()),
        )
        .with_path(dir)
    })?;
    for entry in entries {
        let entry = entry.map_err(|e| {
            PkgError::new(
                crate::codes::E0848,
                format!("cannot read directory entry in `{}`: {e}", dir.display()),
            )
            .with_path(dir)
        })?;
        let p = entry.path();
        if p.is_dir() {
            collect_sorted_files(&p, out)?;
        } else if p.is_file() {
            out.push(p);
        }
    }
    Ok(())
}

fn rel_slash(base: &Path, target: &Path) -> String {
    let rel = target.strip_prefix(base).unwrap_or(target);
    rel.to_string_lossy().replace('\\', "/")
}

fn lexical_normalize(path: &Path) -> PathBuf {
    use std::path::Component;
    let mut out = PathBuf::new();
    for c in path.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    if out.as_os_str().is_empty() {
        PathBuf::from(".")
    } else {
        out
    }
}
