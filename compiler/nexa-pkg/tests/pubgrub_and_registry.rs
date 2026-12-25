//! Integration & adversarial test suite for Phase 11E Step 2:
//! Clean-room CDCL PubGrub solver, `nexa-index/v1` local `file://` mirror & trust
//! (`E0840`), hardened `.nxpkg` extraction (`E0837`/`E0838`), `nexa.lock` v2
//! (`--locked` `E0816`, `--offline` `E0835`, `--frozen`), `fetch`, `update`,
//! and air-gapped `vendor` round-trip.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use nexa_pkg::{
    AdvisorySeverity, AdvisoryV1, ArchiveEntry, CandidateDep, CandidateVersion, DeprecationInfo,
    DetachedSignatureV1, ExtractionLimits, IndexRootV1, LocalFileMirror,
    REGISTRY_ADVISORY_SCHEMA_V1, REGISTRY_CONFIG_SCHEMA_V1, REGISTRY_ENTRY_SCHEMA_V1,
    REGISTRY_ROOT_SCHEMA_V1, RegistryConfigV1, RegistryDepEntry, RegistryEntryV1,
    RegistryPermissions, SignatureConfigV1, SignatureStatus, SolverOptions, SourceOrigin,
    TrustPolicy, VendorOptions, Version, VersionReq, advisory_feed_to_json,
    compute_advisories_sha256, compute_index_tree_sha256, detached_signature_to_json,
    extract_nxpkg_bytes, extract_nxpkg_to_cache, fetch_project, index_root_to_json,
    pack_entries_to_nxpkg, registry_config_to_json, registry_entry_to_json, resolve_project,
    shard_path_for_package, sign_index_root_local, solve_pubgrub, update_project, vendor_project,
};

static TEMP_SEQ: AtomicU64 = AtomicU64::new(1);

struct TempDirGuard(PathBuf);

impl TempDirGuard {
    fn new(prefix: &str) -> Self {
        let id = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("nexa-pkg-11e-{prefix}-{}-{id}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct MirrorEntrySpec {
    entry: RegistryEntryV1,
    archive_bytes: Vec<u8>,
}

struct MirrorBuilder {
    root: PathBuf,
    registry_id: String,
    sequence: u64,
    generated_epoch: u64,
    expires_epoch: u64,
    require_sig: bool,
    sign_key: Option<(String, String)>,
    advisories: Vec<AdvisoryV1>,
    entries: Vec<MirrorEntrySpec>,
}

impl MirrorBuilder {
    fn new(root: PathBuf, registry_id: &str) -> Self {
        Self {
            root,
            registry_id: registry_id.to_string(),
            sequence: 1,
            generated_epoch: 1_766_000_000,
            expires_epoch: 1_893_456_000,
            require_sig: false,
            sign_key: None,
            advisories: Vec::new(),
            entries: Vec::new(),
        }
    }

    fn sequence(mut self, seq: u64) -> Self {
        self.sequence = seq;
        self
    }

    fn expires_epoch(mut self, epoch: u64) -> Self {
        self.expires_epoch = epoch;
        self
    }

    fn require_sig(mut self, req: bool) -> Self {
        self.require_sig = req;
        self
    }

    fn sign_key(mut self, key: Option<(String, String)>) -> Self {
        self.sign_key = key;
        self
    }

    fn add_package(
        mut self,
        name: &str,
        version: &str,
        files: &[(&str, &[u8])],
        configure: impl FnOnce(&mut RegistryEntryV1),
    ) -> Self {
        let archive_entries: Vec<ArchiveEntry> = files
            .iter()
            .map(|(p, d)| ArchiveEntry::File {
                path: (*p).to_string(),
                data: d.to_vec(),
                mode: 0o644,
            })
            .collect();
        let archive_bytes = pack_entries_to_nxpkg(&archive_entries).unwrap();
        let sha = nexa_pkg::hex_encode(&nexa_pkg::sha256_bytes(&archive_bytes));
        let mut entry = RegistryEntryV1 {
            schema: REGISTRY_ENTRY_SCHEMA_V1.to_string(),
            name: name.to_string(),
            version: version.to_string(),
            edition: "2027".to_string(),
            nexa_compat: Some(">=0.1.0, <0.3.0".to_string()),
            license: Some("MIT".to_string()),
            license_file: None,
            published_epoch: 1_700_000_000,
            yanked: false,
            yanked_reason: None,
            deprecated: None,
            sha256: sha,
            size_bytes: archive_bytes.len() as u64,
            features: BTreeMap::new(),
            dependencies: Vec::new(),
            permissions: RegistryPermissions::default(),
            sigstore_sha256: None,
            compat_manifest_json: None,
        };
        configure(&mut entry);
        self.entries.push(MirrorEntrySpec {
            entry,
            archive_bytes,
        });
        self
    }

    fn add_advisory(mut self, adv: AdvisoryV1) -> Self {
        self.advisories.push(adv);
        self
    }

    fn build(self) -> PathBuf {
        std::fs::create_dir_all(&self.root).unwrap();
        // Write archives & index shards
        let mut by_pkg: BTreeMap<String, Vec<RegistryEntryV1>> = BTreeMap::new();
        for spec in self.entries {
            let lower = spec.entry.sha256.to_ascii_lowercase();
            let hh = &lower[..2];
            let adir = self.root.join("archives").join("sha256").join(hh);
            std::fs::create_dir_all(&adir).unwrap();
            std::fs::write(adir.join(format!("{lower}.nxpkg")), &spec.archive_bytes).unwrap();
            by_pkg
                .entry(spec.entry.name.clone())
                .or_default()
                .push(spec.entry);
        }
        for (pkg, mut entries) in by_pkg {
            entries.sort_by(|a, b| a.version.cmp(&b.version));
            let shard = shard_path_for_package(&pkg);
            let p = self.root.join("index").join(shard);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            let mut body = String::new();
            for e in entries {
                body.push_str(&registry_entry_to_json(&e));
                body.push('\n');
            }
            std::fs::write(p, body).unwrap();
        }
        let adv_rel = "advisories/advisories.json";
        if !self.advisories.is_empty() {
            let ap = self.root.join(adv_rel);
            std::fs::create_dir_all(ap.parent().unwrap()).unwrap();
            std::fs::write(&ap, advisory_feed_to_json(&self.advisories)).unwrap();
        }
        let root_keys = self
            .sign_key
            .as_ref()
            .map(|(k, _)| vec![format!("hmac-sha256:{k}")])
            .unwrap_or_default();
        let cfg = RegistryConfigV1 {
            schema: REGISTRY_CONFIG_SCHEMA_V1.to_string(),
            protocol: "nexa-index/v1".to_string(),
            dl: "archives/sha256/{hh}/{sha256}.nxpkg".to_string(),
            advisories: adv_rel.to_string(),
            index_root: "index-root.json".to_string(),
            signatures: SignatureConfigV1 {
                required: self.require_sig,
                root_public_keys: root_keys,
                sigstore_issuer: None,
            },
        };
        std::fs::write(self.root.join("config.json"), registry_config_to_json(&cfg)).unwrap();

        let tree_sha = compute_index_tree_sha256(&self.root).unwrap();
        let adv_sha = compute_advisories_sha256(&self.root, adv_rel).unwrap();
        let idx_root = IndexRootV1 {
            schema: REGISTRY_ROOT_SCHEMA_V1.to_string(),
            registry_id: self.registry_id,
            sequence: self.sequence,
            generated_epoch: self.generated_epoch,
            expires_epoch: self.expires_epoch,
            index_tree_sha256: tree_sha,
            advisories_sha256: adv_sha,
        };
        let root_json = index_root_to_json(&idx_root);
        std::fs::write(self.root.join("index-root.json"), &root_json).unwrap();
        if let Some((key_id, secret)) = self.sign_key {
            let sig: DetachedSignatureV1 =
                sign_index_root_local(key_id, &secret, root_json.as_bytes());
            std::fs::write(
                self.root.join("index-root.sig.json"),
                detached_signature_to_json(&sig),
            )
            .unwrap();
        }
        self.root
    }
}

fn dep(name: &str, req: &str) -> CandidateDep {
    CandidateDep {
        key: name.to_string(),
        package: name.to_string(),
        req: VersionReq::parse(req).unwrap(),
        req_text: req.to_string(),
        cfg: None,
        target_cfg: None,
        optional: false,
        path_origin: None,
        git_origin: None,
        requested_features: Vec::new(),
        default_features: true,
    }
}

fn cand(name: &str, ver: &str, deps: Vec<CandidateDep>) -> CandidateVersion {
    CandidateVersion {
        name: name.to_string(),
        version: Version::parse(ver).unwrap(),
        origin: SourceOrigin::Registry {
            alias: "mirror-local".to_string(),
            url: "file:///tmp/mirror".to_string(),
        },
        license: Some("MIT".to_string()),
        features: BTreeMap::from([("default".to_string(), vec![])]),
        dependencies: deps,
        yanked: false,
        yanked_reason: None,
        published_epoch: 1_700_000_000,
        deprecated_message: None,
        archive_sha256: Some("0".repeat(64)),
        archive_size_bytes: 128,
        permissions: (Vec::new(), Vec::new(), Vec::new()),
        sigstore_sha256: None,
    }
}

#[test]
fn pubgrub_resolves_diamond_and_reports_derivation_tree_on_conflict_e0834() {
    let mut cands: BTreeMap<String, Vec<CandidateVersion>> = BTreeMap::new();
    cands.insert(
        "a".into(),
        vec![
            cand("a", "1.0.0", vec![dep("shared", "^1.0.0")]),
            cand("a", "1.2.0", vec![dep("shared", "^1.0.0")]),
        ],
    );
    cands.insert(
        "b".into(),
        vec![cand("b", "1.0.0", vec![dep("shared", "^1.2.0")])],
    );
    cands.insert(
        "shared".into(),
        vec![
            cand("shared", "1.0.0", vec![]),
            cand("shared", "1.2.3", vec![]),
            cand("shared", "1.5.0", vec![]),
            cand("shared", "2.0.0", vec![]),
        ],
    );

    // 1. Latest-compatible diamond converges cleanly to a@1.2.0, b@1.0.0, shared@1.5.0.
    let res = solve_pubgrub(
        "app",
        &[dep("a", "^1.0.0"), dep("b", "^1.0.0")],
        &cands,
        &BTreeMap::new(),
        &SolverOptions::default(),
    )
    .unwrap();
    let summary: Vec<String> = res
        .packages
        .iter()
        .map(|p| format!("{}@{}", p.name, p.version))
        .collect();
    assert_eq!(summary, vec!["a@1.2.0", "b@1.0.0", "shared@1.5.0"]);

    // 2. Minimal-versions selects lowest compatible versions: a@1.0.0, b@1.0.0, shared@1.2.3.
    let min_res = solve_pubgrub(
        "app",
        &[dep("a", "^1.0.0"), dep("b", "^1.0.0")],
        &cands,
        &BTreeMap::new(),
        &SolverOptions {
            selection: nexa_pkg::VersionSelection::MinimalVersions,
            ..SolverOptions::default()
        },
    )
    .unwrap();
    let min_summary: Vec<String> = min_res
        .packages
        .iter()
        .map(|p| format!("{}@{}", p.name, p.version))
        .collect();
    assert_eq!(min_summary, vec!["a@1.0.0", "b@1.0.0", "shared@1.2.3"]);

    // 3. Unsatisfiable conflict (a needs shared ^1.0, b needs shared ^2.0) -> E0834 with derivation tree!
    let mut conflict_cands = cands.clone();
    conflict_cands.insert(
        "b".into(),
        vec![cand("b", "2.0.0", vec![dep("shared", "^2.1.0")])],
    );
    let err = solve_pubgrub(
        "app",
        &[dep("a", "^1.0.0"), dep("b", "^2.0.0")],
        &conflict_cands,
        &BTreeMap::new(),
        &SolverOptions::default(),
    )
    .unwrap_err();
    assert_eq!(err.code, "E0834");
    assert!(
        err.message.contains("conflict resolving `shared`"),
        "msg: {}",
        err.message
    );
    assert!(err.notes.iter().any(|n| n.starts_with("derivation_json=")));
}

#[test]
fn pubgrub_enforces_yanked_e0839_prerelease_optin_publish_age_deprecation_w0844_and_patch() {
    let mut cands: BTreeMap<String, Vec<CandidateVersion>> = BTreeMap::new();
    let mut yanked_pkg = cand("ypkg", "1.0.0", vec![]);
    yanked_pkg.yanked = true;
    yanked_pkg.yanked_reason = Some("CVE-2026-0001".to_string());
    cands.insert("ypkg".into(), vec![yanked_pkg]);

    let mut pre_only = cand("prepkg", "1.0.0-alpha.1", vec![]);
    pre_only.deprecated_message = Some("use prepkg2 instead".to_string());
    cands.insert("prepkg".into(), vec![pre_only]);

    let mut recent = cand("fresh", "1.0.0", vec![]);
    recent.published_epoch = 1_800_000_000;
    cands.insert("fresh".into(), vec![recent]);

    // Yanked on new resolution -> E0839
    let err_yanked = solve_pubgrub(
        "app",
        &[dep("ypkg", "^1.0.0")],
        &cands,
        &BTreeMap::new(),
        &SolverOptions::default(),
    )
    .unwrap_err();
    assert_eq!(err_yanked.code, "E0839");

    // Prerelease without opt-in -> E0834
    let err_pre = solve_pubgrub(
        "app",
        &[dep("prepkg", "^1.0.0")],
        &cands,
        &BTreeMap::new(),
        &SolverOptions::default(),
    )
    .unwrap_err();
    assert_eq!(err_pre.code, "E0834");
    assert!(err_pre.message.contains("prerelease"));

    // Prerelease with explicit opt-in -> succeeds & emits W0844 deprecation warning!
    let ok_pre = solve_pubgrub(
        "app",
        &[dep("prepkg", "=1.0.0-alpha.1")],
        &cands,
        &BTreeMap::new(),
        &SolverOptions::default(),
    )
    .unwrap();
    assert_eq!(ok_pre.packages.len(), 1);
    assert!(ok_pre.warnings.iter().any(|w| w.code == "W0844"));

    // min-publish-age cooldown rejects freshly published 1.0.0 unless --allow-recent.
    let opts_age = SolverOptions {
        now_epoch: 1_800_003_600, // 1 hour after publish
        min_publish_age_secs: 7 * 86_400,
        allow_recent: false,
        ..SolverOptions::default()
    };
    let err_age = solve_pubgrub(
        "app",
        &[dep("fresh", "^1.0.0")],
        &cands,
        &BTreeMap::new(),
        &opts_age,
    )
    .unwrap_err();
    assert_eq!(err_age.code, "E0834");
    assert!(err_age.message.contains("min-publish-age"));

    let opts_allow_recent = SolverOptions {
        allow_recent: true,
        ..opts_age
    };
    let ok_recent = solve_pubgrub(
        "app",
        &[dep("fresh", "^1.0.0")],
        &cands,
        &BTreeMap::new(),
        &opts_allow_recent,
    )
    .unwrap();
    assert_eq!(ok_recent.packages[0].version.to_string(), "1.0.0");

    // Identity conflict (E0833): same package supplied by path AND registry without [patch].
    let mut conflict_cands: BTreeMap<String, Vec<CandidateVersion>> = BTreeMap::new();
    let mut c_path = cand("dup", "1.0.0", vec![]);
    c_path.origin = SourceOrigin::Path("/tmp/dup".into());
    let c_reg = cand("dup", "1.0.0", vec![]);
    conflict_cands.insert("dup".into(), vec![c_path.clone(), c_reg.clone()]);

    let err_id = solve_pubgrub(
        "app",
        &[dep("dup", "^1.0.0")],
        &conflict_cands,
        &BTreeMap::new(),
        &SolverOptions::default(),
    )
    .unwrap_err();
    assert_eq!(err_id.code, "E0833");

    // Resolved visibly via `[patch]`!
    let patches = BTreeMap::from([(
        "dup".to_string(),
        nexa_pkg::PatchRule {
            package: "dup".into(),
            replacement_origin: SourceOrigin::Path("/tmp/dup".into()),
            pinned_version: None,
            archive_sha256: None,
        },
    )]);
    let patched_res = solve_pubgrub(
        "app",
        &[dep("dup", "^1.0.0")],
        &conflict_cands,
        &patches,
        &SolverOptions::default(),
    )
    .unwrap();
    assert_eq!(
        patched_res.packages[0].origin,
        SourceOrigin::Path("/tmp/dup".into())
    );
    assert!(patched_res.packages[0].patched_from.is_some());

    // Dependency cycle -> E0120.
    let mut cyc_cands: BTreeMap<String, Vec<CandidateVersion>> = BTreeMap::new();
    cyc_cands.insert(
        "x".into(),
        vec![cand("x", "1.0.0", vec![dep("y", "^1.0.0")])],
    );
    cyc_cands.insert(
        "y".into(),
        vec![cand("y", "1.0.0", vec![dep("x", "^1.0.0")])],
    );
    let err_cyc = solve_pubgrub(
        "app",
        &[dep("x", "^1.0.0")],
        &cyc_cands,
        &BTreeMap::new(),
        &SolverOptions::default(),
    )
    .unwrap_err();
    assert_eq!(err_cyc.code, "E0120");
}

#[test]
fn archive_extraction_defends_against_tamper_tarslip_symlink_escape_special_files_and_bombs() {
    let tmp = TempDirGuard::new("archive-sec");
    let cache = tmp.path().join("pkg-cache");
    let limits = ExtractionLimits::default();

    // 1. Valid archive packs & extracts cleanly into pkg-cache/sha256/<hh>/<digest>/.
    let good_bytes = pack_entries_to_nxpkg(&[ArchiveEntry::File {
        path: "src/lib.nx".into(),
        data: b"pub fn hello() -> i64 { 42 }\n".to_vec(),
        mode: 0o644,
    }])
    .unwrap();
    let good_sha = nexa_pkg::hex_encode(&nexa_pkg::sha256_bytes(&good_bytes));
    let extracted = extract_nxpkg_to_cache(&good_bytes, &good_sha, None, &cache, limits).unwrap();
    assert!(extracted.join("src/lib.nx").is_file());

    // 2. Tampered archive -> E0837 BEFORE extraction.
    let mut tampered = good_bytes.clone();
    tampered[520] ^= 0xff;
    let err_tamper =
        extract_nxpkg_to_cache(&tampered, &good_sha, None, &cache, limits).unwrap_err();
    assert_eq!(err_tamper.code, "E0837");

    // Lockfile pin mismatch against index digest -> E0837!
    let wrong_lock = "sha256:1111111111111111111111111111111111111111111111111111111111111111";
    let err_lock = extract_nxpkg_to_cache(&good_bytes, &good_sha, Some(wrong_lock), &cache, limits)
        .unwrap_err();
    assert_eq!(err_lock.code, "E0837");

    // 3. Tar-slip (`../../etc/passwd`) -> E0838!
    let slip = pack_entries_to_nxpkg(&[ArchiveEntry::File {
        path: "../../etc/passwd".into(),
        data: b"pwned".to_vec(),
        mode: 0o644,
    }])
    .unwrap();
    let err_slip = extract_nxpkg_bytes(&slip, &tmp.path().join("out1"), limits).unwrap_err();
    assert_eq!(err_slip.code, "E0838");

    // 4. Absolute path (`/etc/shadow`) -> E0838!
    let abs = pack_entries_to_nxpkg(&[ArchiveEntry::File {
        path: "/etc/shadow".into(),
        data: b"pwned".to_vec(),
        mode: 0o644,
    }])
    .unwrap();
    let err_abs = extract_nxpkg_bytes(&abs, &tmp.path().join("out2"), limits).unwrap_err();
    assert_eq!(err_abs.code, "E0838");

    // 5. Escaping symlink -> E0838!
    let sym = pack_entries_to_nxpkg(&[ArchiveEntry::Symlink {
        path: "escape".into(),
        target: "/etc/passwd".into(),
    }])
    .unwrap();
    let err_sym = extract_nxpkg_bytes(&sym, &tmp.path().join("out3"), limits).unwrap_err();
    assert_eq!(err_sym.code, "E0838");

    // 6. Escaping hardlink (`../../outside`) -> E0838!
    let hl = pack_entries_to_nxpkg(&[ArchiveEntry::Hardlink {
        path: "badlink".into(),
        target: "../../outside".into(),
    }])
    .unwrap();
    let err_hl = extract_nxpkg_bytes(&hl, &tmp.path().join("out4"), limits).unwrap_err();
    assert_eq!(err_hl.code, "E0838");

    // 7. Special file (FIFO typeflag b'6') -> E0838!
    let fifo = pack_entries_to_nxpkg(&[ArchiveEntry::Special {
        path: "myfifo".into(),
        typeflag: b'6',
    }])
    .unwrap();
    let err_fifo = extract_nxpkg_bytes(&fifo, &tmp.path().join("out5"), limits).unwrap_err();
    assert_eq!(err_fifo.code, "E0838");

    // 8. Decompression bomb guard (uncompressed limit exceeded) -> E0838!
    let big = pack_entries_to_nxpkg(&[ArchiveEntry::File {
        path: "big.bin".into(),
        data: vec![0x41; 2048],
        mode: 0o644,
    }])
    .unwrap();
    let tight_limits = ExtractionLimits {
        max_compressed_bytes: 64 * 1024,
        max_uncompressed_bytes: 1024,
        max_file_count: 100,
        max_path_depth: 32,
    };
    let err_bomb = extract_nxpkg_bytes(&big, &tmp.path().join("out6"), tight_limits).unwrap_err();
    assert_eq!(err_bomb.code, "E0838");
}

#[test]
fn local_file_mirror_trust_enforces_signature_rollback_freeze_tree_integrity_e0840() {
    let tmp = TempDirGuard::new("mirror-trust");
    let secret = "local-test-signing-secret-v1";
    let key_id = "mirror-root-1";
    let mirror_root = MirrorBuilder::new(tmp.path().join("mirror"), "mirror-signed")
        .sequence(5)
        .expires_epoch(2_000_000_000)
        .require_sig(true)
        .sign_key(Some((key_id.to_string(), secret.to_string())))
        .add_package(
            "mathx",
            "1.0.0",
            &[(
                "nexa.toml",
                b"[package]\nname = \"mathx\"\nversion = \"1.0.0\"\n",
            )],
            |_| {},
        )
        .build();

    let base = tmp.path();
    // 1. Valid signed mirror opens with Verified status.
    let valid_policy = TrustPolicy {
        require_signatures: true,
        allow_unsigned_local_dev: false,
        pinned_keys: BTreeMap::from([(key_id.to_string(), secret.to_string())]),
        last_seen_sequences: BTreeMap::from([("mirror-signed".to_string(), 5)]),
        now_epoch: 1_800_000_000,
        check_expiry: true,
    };
    let opened = LocalFileMirror::open(
        "mirror-signed",
        &format!("file://{}", mirror_root.display()),
        base,
        true,
        &valid_policy,
    )
    .unwrap();
    assert_eq!(
        opened.signature_status,
        SignatureStatus::Verified {
            key_id: key_id.to_string()
        }
    );

    // 2. Rollback (last_seen = 6 > mirror sequence 5) -> E0840!
    let mut rollback_policy = valid_policy.clone();
    rollback_policy
        .last_seen_sequences
        .insert("mirror-signed".to_string(), 6);
    let err_rb = LocalFileMirror::open(
        "mirror-signed",
        &format!("file://{}", mirror_root.display()),
        base,
        true,
        &rollback_policy,
    )
    .err()
    .unwrap();
    assert_eq!(err_rb.code, "E0840");
    assert!(err_rb.message.contains("rollback"));

    // 3. Freeze/expiry (now_epoch > expires_epoch) -> E0840!
    let mut expired_policy = valid_policy.clone();
    expired_policy.now_epoch = 2_000_000_001;
    let err_exp = LocalFileMirror::open(
        "mirror-signed",
        &format!("file://{}", mirror_root.display()),
        base,
        true,
        &expired_policy,
    )
    .err()
    .unwrap();
    assert_eq!(err_exp.code, "E0840");
    assert!(err_exp.message.contains("expired"));

    // 4. Missing signature when required -> E0840!
    let unsigned_policy = TrustPolicy {
        require_signatures: true,
        allow_unsigned_local_dev: false,
        pinned_keys: BTreeMap::from([(key_id.to_string(), secret.to_string())]),
        ..TrustPolicy::default()
    };
    std::fs::remove_file(mirror_root.join("index-root.sig.json")).unwrap();
    let err_nosig = LocalFileMirror::open(
        "mirror-signed",
        &format!("file://{}", mirror_root.display()),
        base,
        true,
        &unsigned_policy,
    )
    .err()
    .unwrap();
    assert_eq!(err_nosig.code, "E0840");

    // 5. Restore valid signature, then tamper index file -> index_tree_sha256 fails -> E0840!
    let root_bytes = std::fs::read(mirror_root.join("index-root.json")).unwrap();
    let sig = sign_index_root_local(key_id, secret, &root_bytes);
    std::fs::write(
        mirror_root.join("index-root.sig.json"),
        detached_signature_to_json(&sig),
    )
    .unwrap();
    let idx_file = mirror_root
        .join("index")
        .join("ma")
        .join("th")
        .join("mathx");
    let mut content = std::fs::read_to_string(&idx_file).unwrap();
    content.push('\n');
    std::fs::write(&idx_file, content).unwrap();
    let err_tree = LocalFileMirror::open(
        "mirror-signed",
        &format!("file://{}", mirror_root.display()),
        base,
        true,
        &valid_policy,
    )
    .err()
    .unwrap();
    assert_eq!(err_tree.code, "E0840");

    // 6. Remote URL rejected under `--offline`/`--frozen` -> E0835; non-local URL -> E0848!
    let err_off =
        nexa_pkg::resolve_file_mirror_url("https://registry.example.org", base, true).unwrap_err();
    assert_eq!(err_off.code, "E0835");
    let err_remote =
        nexa_pkg::resolve_file_mirror_url("https://registry.example.org", base, false).unwrap_err();
    assert_eq!(err_remote.code, "E0848");
}

#[test]
fn end_to_end_fetch_locked_update_dry_run_and_airgapped_vendor_roundtrip() {
    let tmp = TempDirGuard::new("e2e-fetch-vendor");
    let _mirror_dir = MirrorBuilder::new(tmp.path().join("mirror"), "mirror-local")
        .add_package(
            "logx",
            "1.0.0",
            &[
                (
                    "nexa.toml",
                    b"[package]\nname = \"logx\"\nversion = \"1.0.0\"\n",
                ),
                ("src/lib.nx", b"pub fn v() -> i64 { 1 }\n"),
            ],
            |e| {
                e.dependencies = vec![RegistryDepEntry {
                    name: "utilx".into(),
                    package: None,
                    req: "^1.0.0".into(),
                    optional: false,
                    default_features: true,
                    features: vec![],
                    target: None,
                    registry: None,
                }];
            },
        )
        .add_package(
            "logx",
            "1.2.0",
            &[
                (
                    "nexa.toml",
                    b"[package]\nname = \"logx\"\nversion = \"1.2.0\"\n",
                ),
                ("src/lib.nx", b"pub fn v() -> i64 { 2 }\n"),
            ],
            |e| {
                e.dependencies = vec![RegistryDepEntry {
                    name: "utilx".into(),
                    package: None,
                    req: "^1.0.0".into(),
                    optional: false,
                    default_features: true,
                    features: vec![],
                    target: None,
                    registry: None,
                }];
                e.permissions.net.push("api.example.org".into());
            },
        )
        .add_package(
            "utilx",
            "1.1.0",
            &[
                (
                    "nexa.toml",
                    b"[package]\nname = \"utilx\"\nversion = \"1.1.0\"\n",
                ),
                ("src/lib.nx", b"pub fn u() -> i64 { 7 }\n"),
            ],
            |_| {},
        )
        .add_advisory(AdvisoryV1 {
            schema: REGISTRY_ADVISORY_SCHEMA_V1.into(),
            advisory_id: "NXSA-2026-0001".into(),
            cve_id: Some("CVE-2026-1001".into()),
            package: "utilx".into(),
            registry: "mirror-local".into(),
            affected_versions: "<1.1.0".into(),
            patched_versions: vec![">=1.1.0".into()],
            severity: AdvisorySeverity::High,
            summary: "Old utilx bug".into(),
            published_epoch: 1_700_000_000,
            withdrawn: false,
            references: vec![],
        })
        .build();

    let proj = tmp.path().join("app");
    std::fs::create_dir_all(proj.join("src")).unwrap();
    std::fs::write(
        proj.join("nexa.toml"),
        r#"schema = 1

[package]
name = "demo_app"
version = "0.1.0"
edition = "2027"
license = "MIT"

[registries]
mirror-local = "file://../mirror"

[dependencies]
logx = "=1.0.0"
"#,
    )
    .unwrap();
    std::fs::write(proj.join("src/main.nx"), "fn main() -> i64 { 0 }\n").unwrap();

    // 1. `nexa fetch` resolves logx@1.0.0 + utilx@1.1.0, extracts into pkg-cache, writes nexa.lock v2.
    let opts = nexa_pkg::ResolveProjectOptions {
        offline: true,
        ..Default::default()
    };
    let fetch_rep = fetch_project(&proj, &opts).unwrap();
    assert_eq!(fetch_rep.fetched_packages.len(), 2);
    assert!(fetch_rep.lockfile_written);
    assert_eq!(fetch_rep.project.lockfile_v2.version, 2);
    assert!(proj.join("nexa.lock").is_file());

    // 2. Re-fetching with `--locked --offline` succeeds deterministically!
    let locked_opts = nexa_pkg::ResolveProjectOptions {
        locked: true,
        offline: true,
        ..Default::default()
    };
    let fetch_locked = fetch_project(&proj, &locked_opts).unwrap();
    assert!(!fetch_locked.lockfile_written);
    assert!(!fetch_locked.project.lockfile_changed);

    // 3. Add a new dep in nexa.toml -> `--locked` MUST fail with E0816!
    let orig_manifest = std::fs::read_to_string(proj.join("nexa.toml")).unwrap();
    std::fs::write(
        proj.join("nexa.toml"),
        orig_manifest.replace("logx = \"=1.0.0\"", "logx = \"=1.0.0\"\nutilx = \"^1.0.0\""),
    )
    .unwrap();
    let err_drift = resolve_project(&proj, &locked_opts).err().unwrap();
    assert_eq!(err_drift.code, "E0816");
    std::fs::write(proj.join("nexa.toml"), &orig_manifest).unwrap();

    // 4. Widen requirement to `^1.0.0` -> `nexa update --dry-run` reports 1.0.0 -> 1.2.0 WITHOUT writing nexa.lock!
    let widened = orig_manifest.replace("logx = \"=1.0.0\"", "logx = \"^1.0.0\"");
    std::fs::write(proj.join("nexa.toml"), &widened).unwrap();
    let lock_before = std::fs::read_to_string(proj.join("nexa.lock")).unwrap();
    let dry = update_project(&proj, None, true, &opts).unwrap();
    assert!(dry.dry_run);
    assert!(!dry.lockfile_written);
    assert!(dry.changes.iter().any(|c| c.name == "logx"
        && c.from_version.as_deref() == Some("1.0.0")
        && c.to_version.as_deref() == Some("1.2.0")));
    assert_eq!(
        std::fs::read_to_string(proj.join("nexa.lock")).unwrap(),
        lock_before
    );

    // Real `nexa update` upgrades & atomically updates `nexa.lock` v2.
    let upd = update_project(&proj, Some("logx"), false, &opts).unwrap();
    assert!(upd.lockfile_written);
    assert!(
        std::fs::read_to_string(proj.join("nexa.lock"))
            .unwrap()
            .contains("version = \"1.2.0\"")
    );

    // 5. `nexa vendor --out <vendor_dir>` -> consumer project runs 100% air-gapped `--frozen`!
    let vendor_dir = tmp.path().join("vendored-mirror");
    let vrep = vendor_project(
        &proj,
        &VendorOptions {
            out_dir: vendor_dir.clone(),
            resolve: locked_opts.clone(),
            registry_alias: "vendored".into(),
            sequence: 1,
            generated_epoch: 1_766_000_000,
            expires_epoch: 1_893_456_000,
        },
    )
    .unwrap();
    assert_eq!(vrep.packages.len(), 2);
    assert!(vendor_dir.join("vendor-manifest.json").is_file());

    let consumer = tmp.path().join("offline-consumer");
    std::fs::create_dir_all(consumer.join("src")).unwrap();
    std::fs::write(consumer.join("src/main.nx"), "fn main() -> i64 { 0 }\n").unwrap();
    std::fs::write(
        consumer.join("nexa.toml"),
        r#"schema = 1

[package]
name = "offline_consumer"
version = "0.1.0"
edition = "2027"
license = "MIT"

[registries]
vendored = "file://../vendored-mirror"

[dependencies]
logx = "^1.0.0"
"#,
    )
    .unwrap();
    let frozen_opts = nexa_pkg::ResolveProjectOptions {
        frozen: true,
        ..Default::default()
    };
    // First write lockfile offline from vendored mirror (no internet, no original mirror!).
    let offline_opts = nexa_pkg::ResolveProjectOptions {
        offline: true,
        ..Default::default()
    };
    let c_fetch1 = fetch_project(&consumer, &offline_opts).unwrap();
    assert_eq!(c_fetch1.fetched_packages.len(), 2);
    // Now `--frozen` (implies `--locked --offline`) succeeds completely air-gapped!
    let c_fetch2 = fetch_project(&consumer, &frozen_opts).unwrap();
    assert!(!c_fetch2.lockfile_written);
    assert_eq!(
        c_fetch2.project.resolution.packages[0].version.to_string(),
        "1.2.0"
    );
    let _ = (
        BTreeSet::<String>::new(),
        DeprecationInfo {
            message: "test".into(),
            replacement: None,
        },
    );
}
