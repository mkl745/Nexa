//! Workstream 6 Local Registry Protocol Conformance Harness Tests
//! (`REGISTRY_SECURITY.md §13`, `ADR-0044 §5`, `PHASE_11_PLAN.md`).
//!
//! Verifies:
//! 1. `nexa-index/v1` flat package name grammar (`OQ-REG-02` stays OPEN for `@org/pkg`).
//! 2. Local `file://` signed mirror verification (`config.json`, `index-root.json`,
//!    `index-root.sig.json`, `advisories/advisories.json`, content-addressed `.nxpkg`).
//! 3. Ephemeral strictly loopback (`127.0.0.1:0`) HTTP/1.1 server & client — explicitly proves
//!    non-loopback addresses are rejected and `0.0.0.0` is NEVER bound.
//! 4. Rollback (`E0840`), freeze/expiry (`E0840`), tampered signature (`E0840`), tampered tree
//!    SHA-256 (`E0840`), tampered archive SHA-256 (`E0837`), and yanked version rejection (`E0806`).
//! 5. Built-in `run_local_registry_conformance_suite()` deterministic report.

use std::fs;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::PathBuf;

use nexa_pkg::conformance::{
    CONFORMANCE_REPORT_SCHEMA_V1, LocalLoopbackRegistryServer, LocalRegistryHarness,
    http_get_loopback, run_local_registry_conformance_suite, validate_registry_package_name,
};
use nexa_pkg::lockfile_v2::{ResolveProjectOptions, resolve_project};
use nexa_pkg::registry::{
    AdvisorySeverity, AdvisoryV1, LocalFileMirror, REGISTRY_ADVISORY_SCHEMA_V1, verify_sha256_bytes,
};

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "nexa_w6_{}_{}_{}",
            name,
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("create temp dir");
        let path = fs::canonicalize(&path).unwrap_or(path);
        Self { path }
    }

    fn path(&self) -> &std::path::Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

#[test]
fn w6_package_name_grammar_enforces_flat_lowercase_and_keeps_oq_reg_02_open() {
    assert!(validate_registry_package_name("a").is_ok());
    assert!(validate_registry_package_name("http_client-2").is_ok());
    assert!(validate_registry_package_name("z9_0-b").is_ok());

    // Rejects empty, uppercase, leading digit, path traversal, whitespace, and `@org/pkg` (OQ-REG-02 OPEN).
    for bad in [
        "",
        "A",
        "UpperPkg",
        "1starts_with_digit",
        "@org/pkg",
        "org/pkg",
        "../escape",
        "has space",
        "has.dot",
        &"a".repeat(65),
    ] {
        let err = validate_registry_package_name(bad).unwrap_err();
        assert_eq!(err.code, "E0806", "expected E0806 for `{bad}`");
    }
}

#[test]
fn w6_local_file_mirror_and_strict_loopback_http_protocol_conformance() {
    let tmp = TempDir::new("file_and_loopback");
    let harness = LocalRegistryHarness::new(tmp.path());
    let advisory = AdvisoryV1 {
        schema: REGISTRY_ADVISORY_SCHEMA_V1.to_string(),
        advisory_id: "NXSA-2026-8001".to_string(),
        cve_id: None,
        package: "bad_pkg".to_string(),
        registry: harness.registry_id.clone(),
        affected_versions: "<0.2.0".to_string(),
        patched_versions: vec![">=0.2.0".to_string()],
        severity: AdvisorySeverity::Critical,
        summary: "synthetic conformance advisory".to_string(),
        published_epoch: harness.generated_epoch,
        withdrawn: false,
        references: vec!["https://example.invalid/local-conformance".to_string()],
    };

    let entry = harness
        .populate_valid_mirror(
            "good_pkg",
            "1.2.3",
            &[(
                "nexa.toml",
                b"[package]\nname = \"good_pkg\"\nversion = \"1.2.3\"\n",
            )],
            false,
            std::slice::from_ref(&advisory),
        )
        .unwrap();

    let policy = harness.trust_policy(harness.generated_epoch + 60);
    let mirror = LocalFileMirror::open("local", &harness.file_url(), tmp.path(), true, &policy)
        .expect("valid signed local file:// mirror opens cleanly");

    // Verify advisory feed parsed and indexed in mirror.
    let advisories = mirror.read_advisories().unwrap();
    assert_eq!(advisories.len(), 1);
    assert_eq!(advisories[0].advisory_id, "NXSA-2026-8001");

    // Verify loopback HTTP/1.1 server binds strictly 127.0.0.1:0 and refuses non-loopback requests.
    let server = LocalLoopbackRegistryServer::start_loopback_only(tmp.path()).unwrap();
    assert_eq!(server.addr().ip(), IpAddr::V4(Ipv4Addr::LOCALHOST));
    assert!(server.addr().ip().is_loopback());
    assert_ne!(server.addr().ip(), IpAddr::V4(Ipv4Addr::UNSPECIFIED));

    let cfg_bytes = server.http_get_local("config.json").unwrap();
    let root_bytes = server.http_get_local("index-root.json").unwrap();
    let sig_bytes = server.http_get_local("index-root.sig.json").unwrap();
    let adv_bytes = server.http_get_local("advisories/advisories.json").unwrap();
    let hh = &entry.sha256[0..2];
    let arch_bytes = server
        .http_get_local(&format!("archives/sha256/{hh}/{}.nxpkg", entry.sha256))
        .unwrap();
    assert!(!cfg_bytes.is_empty());
    assert!(!root_bytes.is_empty());
    assert!(!sig_bytes.is_empty());
    assert!(!adv_bytes.is_empty());
    assert!(!arch_bytes.is_empty());

    // Path traversal attempt against loopback server fails closed with 400 -> E0848.
    assert_eq!(
        server.http_get_local("../etc/passwd").unwrap_err().code,
        "E0848"
    );
    assert_eq!(
        server.http_get_local("does-not-exist").unwrap_err().code,
        "E0848"
    );

    // Non-loopback IP (even 0.0.0.0 or non-loopback private IP) MUST be rejected by http_get_loopback.
    let non_loopback = SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 80);
    let err = http_get_loopback(non_loopback, "config.json").unwrap_err();
    assert_eq!(err.code, "E0848");
    assert!(err.message.contains("refusing non-loopback"));
}

#[test]
fn w6_rejects_rollback_expiry_tampered_signature_and_tampered_archive() {
    let tmp = TempDir::new("negative_checks");
    let harness = LocalRegistryHarness::new(tmp.path());
    let entry = harness
        .populate_valid_mirror(
            "tamper_pkg",
            "1.0.0",
            &[("src/lib.nx", b"fn ok() -> i32 { return 0; }\n")],
            false,
            &[],
        )
        .unwrap();

    // 1. Sequence rollback -> E0840.
    let mut rb_policy = harness.trust_policy(harness.generated_epoch + 10);
    rb_policy
        .last_seen_sequences
        .insert(harness.registry_id.clone(), harness.sequence + 1);
    let rb_err =
        match LocalFileMirror::open("local", &harness.file_url(), tmp.path(), true, &rb_policy) {
            Err(e) => e,
            Ok(_) => panic!("rollback must fail"),
        };
    assert_eq!(rb_err.code, "E0840");

    // 2. Expired/frozen mirror -> E0840.
    let exp_policy = harness.trust_policy(harness.expires_epoch + 1);
    let exp_err =
        match LocalFileMirror::open("local", &harness.file_url(), tmp.path(), true, &exp_policy) {
            Err(e) => e,
            Ok(_) => panic!("expired mirror must fail"),
        };
    assert_eq!(exp_err.code, "E0840");

    // 3. Tampered detached signature -> E0840.
    let sig_path = tmp.path().join("index-root.sig.json");
    let orig_sig = fs::read_to_string(&sig_path).unwrap();
    fs::write(
        &sig_path,
        orig_sig.replace("\"signature_hex\":\"", "\"signature_hex\":\"ff"),
    )
    .unwrap();
    let valid_policy = harness.trust_policy(harness.generated_epoch + 10);
    let sig_err = match LocalFileMirror::open(
        "local",
        &harness.file_url(),
        tmp.path(),
        true,
        &valid_policy,
    ) {
        Err(e) => e,
        Ok(_) => panic!("tampered sig must fail"),
    };
    assert_eq!(sig_err.code, "E0840");
    fs::write(&sig_path, &orig_sig).unwrap();

    // 4. Tampered index shard after signing -> tree SHA mismatch -> E0840.
    let shard_path = tmp
        .path()
        .join("index")
        .join(nexa_pkg::registry::shard_path_for_package("tamper_pkg"));
    let orig_shard = fs::read_to_string(&shard_path).unwrap();
    fs::write(&shard_path, orig_shard.replace("\"1.0.0\"", "\"9.9.9\"")).unwrap();
    let tree_err = match LocalFileMirror::open(
        "local",
        &harness.file_url(),
        tmp.path(),
        true,
        &valid_policy,
    ) {
        Err(e) => e,
        Ok(_) => panic!("tampered tree must fail"),
    };
    assert_eq!(tree_err.code, "E0840");
    fs::write(&shard_path, &orig_shard).unwrap();

    // 5. Tampered archive blob on disk -> SHA-256 verification failure -> E0837.
    let hh = &entry.sha256[0..2];
    let arch_path = tmp
        .path()
        .join(format!("archives/sha256/{hh}/{}.nxpkg", entry.sha256));
    fs::write(&arch_path, b"corrupted archive payload").unwrap();
    let mirror = LocalFileMirror::open(
        "local",
        &harness.file_url(),
        tmp.path(),
        true,
        &valid_policy,
    )
    .expect("mirror root still intact");
    let resolved_arch = mirror.archive_path_for(&entry.sha256).unwrap();
    let bytes = fs::read(&resolved_arch).unwrap();
    let fetched = verify_sha256_bytes(&bytes, &entry.sha256);
    assert!(fetched.is_err(), "corrupted archive blob must be rejected");
}

#[test]
fn w6_yanked_version_and_conformance_suite_end_to_end() {
    let tmp = TempDir::new("yank_and_adv");
    let reg_dir = tmp.path().join("registry");
    let ws_dir = tmp.path().join("workspace");
    fs::create_dir_all(&reg_dir).unwrap();
    fs::create_dir_all(&ws_dir).unwrap();

    let harness = LocalRegistryHarness::new(&reg_dir);
    let critical_adv = AdvisoryV1 {
        schema: REGISTRY_ADVISORY_SCHEMA_V1.to_string(),
        advisory_id: "NXSA-2026-8099".to_string(),
        cve_id: Some("CVE-2026-88001".to_string()),
        package: "exploit_lib".to_string(),
        registry: harness.registry_id.clone(),
        affected_versions: "<=1.0.0".to_string(),
        patched_versions: vec![],
        severity: AdvisorySeverity::Critical,
        summary: "critical exploit in local fixture".to_string(),
        published_epoch: harness.generated_epoch,
        withdrawn: false,
        references: vec![],
    };
    harness
        .populate_valid_mirror(
            "yanked_lib",
            "1.0.0",
            &[(
                "nexa.toml",
                b"[package]\nname = \"yanked_lib\"\nversion = \"1.0.0\"\n",
            )],
            true,
            std::slice::from_ref(&critical_adv),
        )
        .unwrap();

    let policy = harness.trust_policy(harness.generated_epoch + 10);

    // Workspace depending on yanked_lib ^1.0.0 -> rejected with E0806!
    let manifest_url = harness.file_url();
    let yanked_manifest = format!(
        "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2027\"\n\n[registries]\nlocal = \"{manifest_url}\"\n\n[dependencies]\nyanked_lib = {{ registry = \"local\", version = \"^1.0.0\" }}\n"
    );
    fs::write(ws_dir.join("nexa.toml"), yanked_manifest).unwrap();
    let opts = ResolveProjectOptions {
        offline: true,
        deny_yanked: true,
        now_epoch: harness.generated_epoch + 10,
        trust_policy: policy,
        ..ResolveProjectOptions::default()
    };
    let err = match resolve_project(&ws_dir, &opts) {
        Err(e) => e,
        Ok(_) => panic!("yanked version must be rejected"),
    };
    assert_eq!(err.code, "E0839", "unexpected error: {err}");
    assert!(err.message.contains("yanked"));

    // Built-in conformance report suite passes completely and reports loopback_only: true.
    let report = run_local_registry_conformance_suite().unwrap();
    assert_eq!(report.schema, CONFORMANCE_REPORT_SCHEMA_V1);
    assert!(report.loopback_only);
    assert!(report.all_passed(), "report checks: {:?}", report.checks);
    assert!(report.to_json().contains("\"loopback_only\":true"));
}
