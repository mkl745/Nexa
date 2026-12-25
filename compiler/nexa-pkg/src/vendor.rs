//! Self-contained air-gapped offline vendoring (`nexa vendor`, `PACKAGE_MANAGER.md §9`).
//!
//! Bundles all resolved registry `.nxpkg` archives, their exact `nexa-index/v1`
//! index shards, `config.json`, `index-root.json` (with optional local signature),
//! and `vendor-manifest.json` into an explicit target directory with zero code
//! execution. A consuming project can then set `[registries] <alias> = "file://<dir>"`
//! and build/fetch completely air-gapped with `--offline` / `--frozen`.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::Path;

use crate::codes::{E0835, E0837, E0848, PkgError};
use crate::lockfile_v2::{ResolveProjectOptions, resolve_project};
use crate::registry::{
    IndexRootV1, REGISTRY_CONFIG_SCHEMA_V1, REGISTRY_ROOT_SCHEMA_V1, RegistryConfigV1,
    SignatureConfigV1, TrustPolicy, advisory_feed_to_json, compute_advisories_sha256,
    compute_index_tree_sha256, detached_signature_to_json, registry_config_to_json,
    registry_entry_to_json, sha256_prefixed, shard_path_for_package, sign_index_root_local,
    verify_sha256_bytes,
};

/// Wire schema identifier for `vendor-manifest.json`.
pub const VENDOR_MANIFEST_SCHEMA_V1: &str = "nexa.vendor.manifest/v1";

/// Options for [`vendor_project`].
#[derive(Clone, Debug)]
pub struct VendorOptions {
    /// Output directory to materialize the self-contained offline mirror.
    pub out_dir: std::path::PathBuf,
    /// Underlying resolution options (`--offline`, `--frozen`, `--locked`, `--target`, etc.).
    pub resolve: ResolveProjectOptions,
    /// Optional registry alias name recorded in `vendor-manifest.json` (default: `"vendored"`).
    pub registry_alias: String,
    /// Optional deterministic sequence counter for the vendored `index-root.json` (default: `1`).
    pub sequence: u64,
    /// Optional deterministic generation epoch for vendored `index-root.json` (default: `1766611200`).
    pub generated_epoch: u64,
    /// Optional deterministic expiry epoch for vendored `index-root.json` (default: `1893456000`).
    pub expires_epoch: u64,
}

/// Deterministic manifest record describing a vendored air-gapped offline mirror.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VendorManifestV1 {
    /// Schema (`nexa.vendor.manifest/v1`).
    pub schema: String,
    /// Root package name that was vendored.
    pub root_package: String,
    /// Root package version.
    pub root_version: String,
    /// Logical alias recommended for `[registries]`.
    pub registry_alias: String,
    /// Canonical SHA-256 of vendored `index-root.json`.
    pub index_root_sha256: String,
    /// Ordered list of vendored packages `(name, version, sha256)`.
    pub packages: Vec<(String, String, String)>,
}

impl VendorManifestV1 {
    /// Serializes `vendor-manifest.json` to deterministic canonical JSON.
    #[must_use]
    pub fn to_json(&self) -> String {
        let mut out = String::from("{");
        let _ = write!(
            out,
            "\"index_root_sha256\":\"{}\",\"packages\":[",
            crate::registry::json_escape(&self.index_root_sha256)
        );
        for (i, (name, ver, sha)) in self.packages.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            let _ = write!(
                out,
                "{{\"name\":\"{}\",\"sha256\":\"{}\",\"version\":\"{}\"}}",
                crate::registry::json_escape(name),
                crate::registry::json_escape(sha),
                crate::registry::json_escape(ver),
            );
        }
        let _ = write!(
            out,
            "],\"registry_alias\":\"{}\",\"root_package\":\"{}\",\"root_version\":\"{}\",\"schema\":\"{}\"}}",
            crate::registry::json_escape(&self.registry_alias),
            crate::registry::json_escape(&self.root_package),
            crate::registry::json_escape(&self.root_version),
            crate::registry::json_escape(&self.schema),
        );
        out
    }

    /// Formats a concise human-readable `nexa vendor` summary.
    #[must_use]
    pub fn format_text(&self) -> String {
        let mut out = format!(
            "vendored {} package(s) for `{} {}` (alias={}, index_root_sha256={}):\n",
            self.packages.len(),
            self.root_package,
            self.root_version,
            self.registry_alias,
            self.index_root_sha256,
        );
        for (name, ver, sha) in &self.packages {
            let _ = writeln!(out, "  - {name} {ver} ({sha})");
        }
        out
    }
}

/// Materializes a complete, self-contained, air-gapped `nexa-index/v1` mirror under `options.out_dir`
/// containing every resolved registry `.nxpkg` archive, its index shard, advisory feed, `config.json`,
/// `index-root.json`, and `vendor-manifest.json` with zero code execution.
///
/// # Errors
/// Returns [`PkgError`] on resolution failure, missing archive (`E0835`), SHA-256 mismatch (`E0837`),
/// or filesystem write failure (`E0848`).
#[allow(clippy::too_many_lines)]
pub fn vendor_project(
    project_dir: &Path,
    options: &VendorOptions,
) -> Result<VendorManifestV1, PkgError> {
    let resolved = resolve_project(project_dir, &options.resolve)?;
    let out_dir = &options.out_dir;

    std::fs::create_dir_all(out_dir).map_err(|e| {
        PkgError::new(
            E0848,
            format!(
                "cannot create vendor directory `{}`: {e}",
                out_dir.display()
            ),
        )
        .with_path(out_dir)
    })?;

    let mirrors_by_url: BTreeMap<String, &crate::registry::LocalFileMirror> = resolved
        .mirrors
        .iter()
        .map(|m| (m.canonical_url.clone(), m))
        .collect();

    let mut index_entries_by_pkg: BTreeMap<String, Vec<crate::registry::RegistryEntryV1>> =
        BTreeMap::new();
    let mut vendored_pkgs: Vec<(String, String, String)> = Vec::new();
    let mut collected_advisories = Vec::new();

    for pkg in &resolved.resolution.packages {
        if let crate::pubgrub::SourceOrigin::Registry { url, .. } = &pkg.origin {
            let expected_sha = pkg.archive_sha256.as_deref().ok_or_else(|| {
                PkgError::new(
                    E0837,
                    format!(
                        "registry package `{} {}` missing SHA-256",
                        pkg.name, pkg.version
                    ),
                )
            })?;
            let mirror = mirrors_by_url.get(url).ok_or_else(|| {
                PkgError::new(
                    E0835,
                    format!("source mirror `{url}` not found during vendoring"),
                )
            })?;
            // Copy & SHA-256 verify archive bytes (never unpacks or executes code during vendor!).
            let src_archive = mirror.archive_path_for(expected_sha)?;
            let bytes = std::fs::read(&src_archive).map_err(|e| {
                PkgError::new(
                    E0835,
                    format!("cannot read archive `{}`: {e}", src_archive.display()),
                )
                .with_path(&src_archive)
            })?;
            let actual_hex = verify_sha256_bytes(&bytes, expected_sha)?;
            let lower_hex = actual_hex.to_ascii_lowercase();
            let hh = &lower_hex[..2];
            let dst_archive_dir = out_dir.join("archives").join("sha256").join(hh);
            std::fs::create_dir_all(&dst_archive_dir).map_err(|e| {
                PkgError::new(E0848, format!("cannot create vendor archive dir: {e}"))
            })?;
            let dst_archive = dst_archive_dir.join(format!("{lower_hex}.nxpkg"));
            std::fs::write(&dst_archive, &bytes).map_err(|e| {
                PkgError::new(
                    E0848,
                    format!(
                        "cannot write vendored archive `{}`: {e}",
                        dst_archive.display()
                    ),
                )
                .with_path(&dst_archive)
            })?;

            // Locate matching index entry and write to vendored `index/<shard>/<pkg>`.
            let entries = mirror.read_package_index(&pkg.name)?;
            let matched = entries
                .into_iter()
                .find(|e| {
                    e.version == pkg.version.to_string()
                        && e.sha256.eq_ignore_ascii_case(&lower_hex)
                })
                .ok_or_else(|| {
                    PkgError::new(
                        E0848,
                        format!(
                            "index entry for `{} {}` not found in source mirror",
                            pkg.name, pkg.version
                        ),
                    )
                })?;
            index_entries_by_pkg
                .entry(pkg.name.clone())
                .or_default()
                .push(matched);
            vendored_pkgs.push((pkg.name.clone(), pkg.version.to_string(), lower_hex));
        }
    }

    // Collect advisories from all opened source mirrors for complete offline `nexa audit`.
    for mirror in &resolved.mirrors {
        for adv in mirror.read_advisories()? {
            if !collected_advisories
                .iter()
                .any(|a: &crate::registry::AdvisoryV1| a.advisory_id == adv.advisory_id)
            {
                collected_advisories.push(adv);
            }
        }
    }

    // Write `index/<shard>/<pkg>` JSONL files deterministically.
    for (pkg_name, mut entries) in index_entries_by_pkg {
        entries.sort_by(|a, b| a.version.cmp(&b.version));
        let shard = shard_path_for_package(&pkg_name);
        let shard_path = out_dir.join("index").join(&shard);
        if let Some(parent) = shard_path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| {
                PkgError::new(E0848, format!("cannot create vendor index shard dir: {e}"))
            })?;
        }
        let mut jsonl = String::new();
        for entry in &entries {
            jsonl.push_str(&registry_entry_to_json(entry));
            jsonl.push('\n');
        }
        std::fs::write(&shard_path, jsonl).map_err(|e| {
            PkgError::new(
                E0848,
                format!(
                    "cannot write vendored index shard `{}`: {e}",
                    shard_path.display()
                ),
            )
            .with_path(&shard_path)
        })?;
    }

    // Write `advisories/advisories.json` deterministically.
    let adv_rel = "advisories/advisories.json";
    let adv_path = out_dir.join(adv_rel);
    if let Some(parent) = adv_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| {
            PkgError::new(E0848, format!("cannot create vendor advisories dir: {e}"))
        })?;
    }
    std::fs::write(&adv_path, advisory_feed_to_json(&collected_advisories))
        .map_err(|e| PkgError::new(E0848, format!("cannot write vendored advisories: {e}")))?;

    // Write `config.json` (`nexa.registry.config/v1`).
    let cfg = RegistryConfigV1 {
        schema: REGISTRY_CONFIG_SCHEMA_V1.to_string(),
        protocol: "nexa-index/v1".to_string(),
        dl: "archives/sha256/{hh}/{sha256}.nxpkg".to_string(),
        advisories: adv_rel.to_string(),
        index_root: "index-root.json".to_string(),
        signatures: SignatureConfigV1 {
            required: false,
            root_public_keys: Vec::new(),
            sigstore_issuer: None,
        },
    };
    std::fs::write(out_dir.join("config.json"), registry_config_to_json(&cfg))
        .map_err(|e| PkgError::new(E0848, format!("cannot write vendor `config.json`: {e}")))?;

    // Compute deterministic `index_tree_sha256` & `advisories_sha256` and write `index-root.json`.
    let tree_sha = compute_index_tree_sha256(out_dir)?;
    let adv_sha = compute_advisories_sha256(out_dir, adv_rel)?;
    let index_root = IndexRootV1 {
        schema: REGISTRY_ROOT_SCHEMA_V1.to_string(),
        registry_id: options.registry_alias.clone(),
        sequence: options.sequence,
        generated_epoch: options.generated_epoch,
        expires_epoch: options.expires_epoch,
        index_tree_sha256: tree_sha,
        advisories_sha256: adv_sha,
    };
    let root_json = crate::registry::index_root_to_json(&index_root);
    std::fs::write(out_dir.join("index-root.json"), &root_json)
        .map_err(|e| PkgError::new(E0848, format!("cannot write vendor `index-root.json`: {e}")))?;
    let root_sha = sha256_prefixed(root_json.as_bytes());

    vendored_pkgs.sort();

    let vendor_manifest = VendorManifestV1 {
        schema: VENDOR_MANIFEST_SCHEMA_V1.to_string(),
        root_package: resolved.manifest.name.clone(),
        root_version: resolved.manifest.version.clone(),
        registry_alias: options.registry_alias.clone(),
        index_root_sha256: root_sha,
        packages: vendored_pkgs,
    };
    let manifest_path = out_dir.join("vendor-manifest.json");
    let tmp_manifest = out_dir.join(".vendor-manifest.json.tmp");
    std::fs::write(&tmp_manifest, vendor_manifest.to_json()).map_err(|e| {
        PkgError::new(
            E0848,
            format!("cannot write temporary vendor-manifest.json: {e}"),
        )
    })?;
    std::fs::rename(&tmp_manifest, &manifest_path)
        .map_err(|e| PkgError::new(E0848, format!("cannot commit vendor-manifest.json: {e}")))?;

    // Self-verify the freshly materialized offline vendor mirror can be opened cleanly!
    let check_policy = TrustPolicy {
        require_signatures: false,
        allow_unsigned_local_dev: true,
        ..TrustPolicy::default()
    };
    let _verified = crate::registry::LocalFileMirror::open(
        options.registry_alias.clone(),
        &format!("file://{}", out_dir.to_string_lossy()),
        project_dir,
        true,
        &check_policy,
    )?;

    // Optional signed local dev envelope if caller provided pinned keys.
    if let Some((key_id, secret)) = options.resolve.trust_policy.pinned_keys.iter().next() {
        let sig = sign_index_root_local(key_id.clone(), secret, root_json.as_bytes());
        let sig_path = out_dir.join("index-root.sig.json");
        std::fs::write(&sig_path, detached_signature_to_json(&sig))
            .map_err(|e| PkgError::new(E0848, format!("cannot write vendor signature: {e}")))?;
    }

    Ok(vendor_manifest)
}
