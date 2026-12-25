//! End-to-end CLI tests for `nexa fetch`, `nexa update`, `nexa vendor`,
//! `nexa audit`, and `nexa query` (`PACKAGE_MANAGER.md §2.1, §6.3, §11–§13`).

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

use nexa_pkg::{
    AdvisorySeverity, AdvisoryV1, ExtractionLimits, IndexRootV1, REGISTRY_ADVISORY_SCHEMA_V1,
    REGISTRY_CONFIG_SCHEMA_V1, REGISTRY_ENTRY_SCHEMA_V1, REGISTRY_ROOT_SCHEMA_V1, RegistryConfigV1,
    RegistryEntryV1, RegistryPermissions, SignatureConfigV1, advisory_feed_to_json,
    compute_advisories_sha256, compute_index_tree_sha256, index_root_to_json,
    pack_directory_to_nxpkg, registry_config_to_json, registry_entry_to_json,
    shard_path_for_package,
};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

fn temp_dir(label: &str) -> PathBuf {
    let id = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "nexa_cli_pkg_{}_{}_{}",
        std::process::id(),
        label,
        id
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

fn write_file(root: &Path, rel: &str, content: &str) {
    let p = root.join(rel);
    if let Some(parent) = p.parent() {
        fs::create_dir_all(parent).expect("mkdir");
    }
    fs::write(p, content).expect("write file");
}

fn run_nexa(args: &[&str], cwd: &Path) -> (i32, String, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_nexa"))
        .args(args)
        .current_dir(cwd)
        .output()
        .expect("run nexa binary");
    (
        output.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&output.stdout).to_string(),
        String::from_utf8_lossy(&output.stderr).to_string(),
    )
}

fn build_fixture_mirror(mirror_root: &Path) {
    fs::create_dir_all(mirror_root).expect("mkdir mirror");
    let mut entries = Vec::new();
    for ver in ["1.0.0", "1.2.0"] {
        let pkg_src = temp_dir(&format!("tiny_{ver}"));
        write_file(
            &pkg_src,
            "nexa.toml",
            &format!(
                "manifest_version = 1\n[package]\nname = \"tiny_util\"\nversion = \"{ver}\"\nedition = \"2027\"\nlicense = \"MIT\"\n[targets]\nlib = \"src/lib.nx\"\n[runtime]\nprofile = \"core\"\n[permissions]\nenv = [\"TINY_MODE\"]\n"
            ),
        );
        write_file(
            &pkg_src,
            "src/lib.nx",
            "pub fn answer() -> Int { return 42; }\n",
        );
        let (archive, digest) =
            pack_directory_to_nxpkg(&pkg_src, ExtractionLimits::default()).expect("pack");
        let hh = &digest[..2];
        let adir = mirror_root.join("archives").join("sha256").join(hh);
        fs::create_dir_all(&adir).expect("mkdir archives");
        fs::write(adir.join(format!("{digest}.nxpkg")), &archive).expect("write nxpkg");
        let mut perms = RegistryPermissions::default();
        perms.env.push("TINY_MODE".to_string());
        entries.push(RegistryEntryV1 {
            schema: REGISTRY_ENTRY_SCHEMA_V1.to_string(),
            name: "tiny_util".to_string(),
            version: ver.to_string(),
            edition: "2027".to_string(),
            nexa_compat: Some(">=0.1.0, <0.3.0".to_string()),
            license: Some("MIT".to_string()),
            license_file: None,
            published_epoch: 1_700_000_000,
            yanked: false,
            yanked_reason: None,
            deprecated: None,
            sha256: digest,
            size_bytes: archive.len() as u64,
            features: BTreeMap::new(),
            dependencies: Vec::new(),
            permissions: perms,
            sigstore_sha256: None,
            compat_manifest_json: None,
        });
        let _ = fs::remove_dir_all(&pkg_src);
    }
    let shard = mirror_root
        .join("index")
        .join(shard_path_for_package("tiny_util"));
    fs::create_dir_all(shard.parent().unwrap()).expect("mkdir shard");
    let mut body = String::new();
    for e in &entries {
        body.push_str(&registry_entry_to_json(e));
        body.push('\n');
    }
    fs::write(shard, body).expect("write shard");

    let adv_rel = "advisories/advisories.json";
    let ap = mirror_root.join(adv_rel);
    fs::create_dir_all(ap.parent().unwrap()).expect("mkdir adv");
    fs::write(
        &ap,
        advisory_feed_to_json(&[AdvisoryV1 {
            schema: REGISTRY_ADVISORY_SCHEMA_V1.to_string(),
            advisory_id: "NXSA-2026-0099".to_string(),
            cve_id: Some("CVE-2026-0099".to_string()),
            package: "tiny_util".to_string(),
            registry: "local".to_string(),
            affected_versions: "=1.0.0".to_string(),
            patched_versions: vec!["=1.2.0".to_string()],
            severity: AdvisorySeverity::Critical,
            summary: "critical bug in tiny_util 1.0.0".to_string(),
            published_epoch: 1_700_000_000,
            withdrawn: false,
            references: vec![],
        }]),
    )
    .expect("write adv");

    let advisories_sha256 = compute_advisories_sha256(mirror_root, adv_rel).expect("adv sha");
    let index_tree_sha256 = compute_index_tree_sha256(mirror_root).expect("tree sha");
    let config = RegistryConfigV1 {
        schema: REGISTRY_CONFIG_SCHEMA_V1.to_string(),
        protocol: "nexa-index/v1".to_string(),
        dl: "archives/sha256/{hh}/{sha256}.nxpkg".to_string(),
        advisories: adv_rel.to_string(),
        index_root: "index-root.json".to_string(),
        signatures: SignatureConfigV1::default(),
    };
    fs::write(
        mirror_root.join("config.json"),
        registry_config_to_json(&config),
    )
    .expect("write config");
    let root_obj = IndexRootV1 {
        schema: REGISTRY_ROOT_SCHEMA_V1.to_string(),
        registry_id: "local".to_string(),
        sequence: 1,
        generated_epoch: 1_766_000_000,
        expires_epoch: 1_893_456_000,
        index_tree_sha256,
        advisories_sha256,
    };
    fs::write(
        mirror_root.join("index-root.json"),
        index_root_to_json(&root_obj),
    )
    .expect("write index-root");
}

#[test]
fn cli_fetch_update_vendor_audit_and_query_end_to_end() {
    let root = temp_dir("e2e");
    let mirror_dir = root.join("mirror");
    build_fixture_mirror(&mirror_dir);

    let proj = root.join("app");
    let mirror_url = format!("file://{}", mirror_dir.display());
    write_file(
        &proj,
        "nexa.toml",
        &format!(
            "manifest_version = 1\n[package]\nname = \"cli_app\"\nversion = \"0.1.0\"\nedition = \"2027\"\nlicense = \"MIT\"\n\n[targets]\nlib = \"src/lib.nx\"\nbin = [{{ name = \"cli-app\", path = \"src/main.nx\" }}]\n\n[runtime]\nprofile = \"core\"\n\n[dependencies]\ntiny_util = {{ version = \"=1.0.0\", registry = \"local\" }}\n\n[registries]\nlocal = \"{mirror_url}\"\n\n[security]\nallow-licenses = [\"MIT\"]\n"
        ),
    );
    write_file(&proj, "src/lib.nx", "pub fn greet() -> Int { return 7; }\n");
    write_file(
        &proj,
        "src/main.nx",
        "pub fn main() -> Int { return greet(); }\n",
    );

    // 1. `nexa fetch --json`
    let (code, stdout, stderr) = run_nexa(&["fetch", "--json"], &proj);
    assert_eq!(code, 0, "fetch failed: {stderr}");
    assert!(
        stdout.contains("\"schema\":\"nexa.pkg.fetch/v1\""),
        "stdout={stdout}"
    );
    assert!(proj.join("nexa.lock").is_file());

    // 2. `nexa update tiny_util --dry-run --json` (bump dep req to ^1.0.0 first)
    write_file(
        &proj,
        "nexa.toml",
        &format!(
            "manifest_version = 1\n[package]\nname = \"cli_app\"\nversion = \"0.1.0\"\nedition = \"2027\"\nlicense = \"MIT\"\n\n[targets]\nlib = \"src/lib.nx\"\nbin = [{{ name = \"cli-app\", path = \"src/main.nx\" }}]\n\n[runtime]\nprofile = \"core\"\n\n[dependencies]\ntiny_util = {{ version = \"^1.0.0\", registry = \"local\" }}\n\n[registries]\nlocal = \"{mirror_url}\"\n\n[security]\nallow-licenses = [\"MIT\"]\n"
        ),
    );
    let (code, stdout, stderr) = run_nexa(&["update", "tiny_util", "--dry-run", "--json"], &proj);
    assert_eq!(code, 0, "update --dry-run failed: {stderr}");
    assert!(
        stdout.contains("\"to_version\":\"1.2.0\""),
        "stdout={stdout}"
    );

    // 3. `nexa vendor --json`
    let (code, stdout, stderr) = run_nexa(&["vendor", "--json"], &proj);
    assert_eq!(code, 0, "vendor failed: {stderr}");
    assert!(
        stdout.contains("\"schema\":\"nexa.vendor.manifest/v1\""),
        "stdout={stdout}"
    );
    assert!(proj.join("vendor").join("vendor-manifest.json").is_file());

    // 4. `nexa audit --deny-vulnerable --json` on vulnerable lock (tiny_util 1.0.0) MUST exit 1!
    let (code, stdout, _stderr) = run_nexa(&["audit", "--deny-vulnerable", "--json"], &proj);
    assert_eq!(
        code, 1,
        "expected exit 1 on critical advisory, got stdout={stdout}"
    );
    assert!(
        stdout.contains("\"advisory_id\":\"NXSA-2026-0099\""),
        "stdout={stdout}"
    );
    assert!(stdout.contains("\"code\":\"E0843\""), "stdout={stdout}");

    // 5. `nexa audit --licenses --json` emits `nexa.audit.licenses/v1`
    let (code, stdout, stderr) = run_nexa(&["audit", "--licenses", "--json"], &proj);
    assert_eq!(code, 0, "audit --licenses failed: {stderr}");
    assert!(
        stdout.contains("\"schema\":\"nexa.audit.licenses/v1\""),
        "stdout={stdout}"
    );

    // 6. `nexa audit --permissions --json` reports transitive `TINY_MODE`
    let (code, stdout, stderr) = run_nexa(&["audit", "--permissions", "--json"], &proj);
    assert_eq!(code, 0, "audit --permissions failed: {stderr}");
    assert!(stdout.contains("\"TINY_MODE\""), "stdout={stdout}");

    // 7. `nexa query deps|targets|symbols --json`
    let (code, stdout, stderr) = run_nexa(&["query", "deps", "--json"], &proj);
    assert_eq!(code, 0, "query deps failed: {stderr}");
    assert!(
        stdout.contains("\"schema\":\"nexa.query.deps/v1\""),
        "stdout={stdout}"
    );

    let (code, stdout, stderr) = run_nexa(&["query", "targets", "--json"], &proj);
    assert_eq!(code, 0, "query targets failed: {stderr}");
    assert!(
        stdout.contains("\"schema\":\"nexa.query.targets/v1\""),
        "stdout={stdout}"
    );

    let (code, stdout, stderr) = run_nexa(
        &["query", "symbols", "--path", "src/lib.nx", "--json"],
        &proj,
    );
    assert_eq!(code, 0, "query symbols failed: {stderr}");
    assert!(
        stdout.contains("\"schema\":\"nexa.query.symbols/v1\""),
        "stdout={stdout}"
    );
    assert!(stdout.contains("\"name\":\"greet\""), "stdout={stdout}");

    // Symbol path escape must fail closed (exit 1, E0848).
    let (code, _stdout, stderr) = run_nexa(&["query", "symbols", "--path", "../outside.nx"], &proj);
    assert_eq!(code, 1, "expected exit 1 on path escape, stderr={stderr}");
    assert!(stderr.contains("E0848"), "stderr={stderr}");

    // 8. `--locked` fails closed (exit 1, E0816) when `nexa.lock` is missing
    let _ = fs::remove_file(proj.join("nexa.lock"));
    let (code, _stdout, stderr) = run_nexa(&["fetch", "--locked"], &proj);
    assert_eq!(
        code, 1,
        "expected exit 1 on --locked without nexa.lock, stderr={stderr}"
    );
    assert!(stderr.contains("E0816"), "stderr={stderr}");

    // 9. Usage errors exit 2
    let (code, _stdout, stderr) = run_nexa(&["query"], &proj);
    assert_eq!(
        code, 2,
        "expected exit 2 on missing query kind, stderr={stderr}"
    );

    let _ = fs::remove_dir_all(&root);
}
