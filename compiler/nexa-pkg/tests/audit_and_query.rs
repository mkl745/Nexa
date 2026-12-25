//! Integration tests for `nexa audit` (`PACKAGE_MANAGER.md §11–§13`) and
//! `nexa query deps|targets|symbols` (`PACKAGE_MANAGER.md §6.3`).

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use nexa_pkg::{
    AUDIT_REPORT_SCHEMA_V1, AdvisorySeverity, AdvisoryV1, AuditOptions, DetachedSignatureV1,
    ExtractionLimits, IndexRootV1, QUERY_DEPS_SCHEMA_V1, QUERY_SYMBOLS_SCHEMA_V1,
    QUERY_TARGETS_SCHEMA_V1, QueryOptions, REGISTRY_ADVISORY_SCHEMA_V1, REGISTRY_CONFIG_SCHEMA_V1,
    REGISTRY_ENTRY_SCHEMA_V1, REGISTRY_ROOT_SCHEMA_V1, RegistryConfigV1, RegistryEntryV1,
    RegistryPermissions, ResolveProjectOptions, SignatureConfigV1, advisory_feed_to_json,
    compute_advisories_sha256, compute_index_tree_sha256, detached_signature_to_json,
    evaluate_license_policy, fetch_project, index_root_to_json, pack_directory_to_nxpkg,
    query_deps, query_symbols, query_targets, registry_config_to_json, registry_entry_to_json,
    run_audit, shard_path_for_package, sign_index_root_local,
};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

fn temp_dir(label: &str) -> PathBuf {
    let id = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "nexa_pkg_audit_query_{}_{}_{}",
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

struct MirrorPkgSpec {
    entry: RegistryEntryV1,
    archive_bytes: Vec<u8>,
}

fn add_mirror_pkg(
    specs: &mut Vec<MirrorPkgSpec>,
    name: &str,
    version: &str,
    spdx: &str,
    perms: RegistryPermissions,
    lib_src: &str,
) {
    let src_dir = temp_dir(&format!("src_{name}_{version}"));
    write_file(
        &src_dir,
        "nexa.toml",
        &format!(
            "manifest_version = 1\n[package]\nname = \"{name}\"\nversion = \"{version}\"\nedition = \"2027\"\nlicense = \"{spdx}\"\n[targets]\nlib = \"src/lib.nx\"\n[runtime]\nprofile = \"core\"\n"
        ),
    );
    write_file(&src_dir, "src/lib.nx", lib_src);
    let (archive, digest) =
        pack_directory_to_nxpkg(&src_dir, ExtractionLimits::default()).expect("pack");
    let entry = RegistryEntryV1 {
        schema: REGISTRY_ENTRY_SCHEMA_V1.to_string(),
        name: name.to_string(),
        version: version.to_string(),
        edition: "2027".to_string(),
        nexa_compat: Some(">=0.1.0, <0.3.0".to_string()),
        license: Some(spdx.to_string()),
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
    };
    specs.push(MirrorPkgSpec {
        entry,
        archive_bytes: archive,
    });
    let _ = fs::remove_dir_all(&src_dir);
}

fn write_mirror(
    mirror_root: &Path,
    registry_id: &str,
    specs: Vec<MirrorPkgSpec>,
    advisories: Vec<AdvisoryV1>,
    sign_key: Option<(String, String)>,
) {
    fs::create_dir_all(mirror_root).expect("mkdir mirror");
    let mut by_pkg: BTreeMap<String, Vec<RegistryEntryV1>> = BTreeMap::new();
    for spec in specs {
        let lower = spec.entry.sha256.to_ascii_lowercase();
        let hh = &lower[..2];
        let adir = mirror_root.join("archives").join("sha256").join(hh);
        fs::create_dir_all(&adir).expect("mkdir archives");
        fs::write(adir.join(format!("{lower}.nxpkg")), &spec.archive_bytes).expect("write nxpkg");
        by_pkg
            .entry(spec.entry.name.clone())
            .or_default()
            .push(spec.entry);
    }
    for (pkg, mut entries) in by_pkg {
        entries.sort_by(|a, b| a.version.cmp(&b.version));
        let p = mirror_root.join("index").join(shard_path_for_package(&pkg));
        fs::create_dir_all(p.parent().unwrap()).expect("mkdir shard");
        let mut body = String::new();
        for e in entries {
            body.push_str(&registry_entry_to_json(&e));
            body.push('\n');
        }
        fs::write(p, body).expect("write shard");
    }

    let adv_rel = "advisories/advisories.json";
    if !advisories.is_empty() {
        let ap = mirror_root.join(adv_rel);
        fs::create_dir_all(ap.parent().unwrap()).expect("mkdir adv");
        fs::write(&ap, advisory_feed_to_json(&advisories)).expect("write adv");
    }

    let root_keys = sign_key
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
            required: false,
            root_public_keys: root_keys,
            sigstore_issuer: None,
        },
    };
    fs::write(
        mirror_root.join("config.json"),
        registry_config_to_json(&cfg),
    )
    .expect("write config");

    let tree_sha = compute_index_tree_sha256(mirror_root).expect("tree sha");
    let adv_sha = compute_advisories_sha256(mirror_root, adv_rel).expect("adv sha");
    let idx_root = IndexRootV1 {
        schema: REGISTRY_ROOT_SCHEMA_V1.to_string(),
        registry_id: registry_id.to_string(),
        sequence: 1,
        generated_epoch: 1_766_000_000,
        expires_epoch: 1_893_456_000,
        index_tree_sha256: tree_sha,
        advisories_sha256: adv_sha,
    };
    let root_json = index_root_to_json(&idx_root);
    fs::write(mirror_root.join("index-root.json"), &root_json).expect("write index-root");
    if let Some((key_id, secret)) = sign_key {
        let sig: DetachedSignatureV1 = sign_index_root_local(key_id, &secret, root_json.as_bytes());
        fs::write(
            mirror_root.join("index-root.sig.json"),
            detached_signature_to_json(&sig),
        )
        .expect("write sig");
    }
}

#[test]
fn audit_full_report_detects_advisory_unsafe_licenses_permissions_and_plugins() {
    let root = temp_dir("audit_full");
    let mirror_dir = root.join("mirror");
    let mut specs = Vec::new();
    let mut perms = RegistryPermissions::default();
    perms.net.push("api.example.com".to_string());
    perms.env.push("API_KEY".to_string());
    add_mirror_pkg(
        &mut specs,
        "vuln_lib",
        "1.0.0",
        "MIT",
        perms,
        "extern \"C\" {\n    fn c_ping(x: Int) -> Int;\n}\n\n#[link(name = \"m\")]\npub fn run_ping(x: Int) -> Int {\n    let v = unsafe {\n        c_ping(x)\n    };\n    return v;\n}\n",
    );
    write_mirror(
        &mirror_dir,
        "local",
        specs,
        vec![AdvisoryV1 {
            schema: REGISTRY_ADVISORY_SCHEMA_V1.to_string(),
            advisory_id: "NXSA-2026-0001".to_string(),
            cve_id: Some("CVE-2026-9999".to_string()),
            package: "vuln_lib".to_string(),
            registry: "local".to_string(),
            affected_versions: ">=1.0.0, <1.2.0".to_string(),
            patched_versions: vec![">=1.2.0".to_string()],
            severity: AdvisorySeverity::High,
            summary: "synthetic test vulnerability in vuln_lib 1.0.0".to_string(),
            published_epoch: 1_700_000_000,
            withdrawn: false,
            references: vec![],
        }],
        Some(("k-local".to_string(), "secret-11e".to_string())),
    );

    let mirror_url = format!("file://{}", mirror_dir.display());
    let proj = root.join("app");
    write_file(
        &proj,
        "nexa.toml",
        &format!(
            r#"manifest_version = 1
[package]
name = "audit_app"
version = "0.1.0"
edition = "2027"
license = "MIT"

[targets]
lib = "src/lib.nx"
bin = "src/main.nx"

[runtime]
profile = "core"

[permissions]
fs = ["./data"]

[dependencies]
vuln_lib = {{ version = "^1.0.0", registry = "local" }}

[registries]
local = "{mirror_url}"

[security]
advisory-policy = "warn"
allow-licenses = ["MIT", "Apache-2.0"]
deny-licenses = ["GPL-3.0-only"]
"#
        ),
    );
    write_file(
        &proj,
        "src/lib.nx",
        "pub fn helper(x: Int) -> Int {\n    return x + 1;\n}\n",
    );
    write_file(
        &proj,
        "src/main.nx",
        "pub fn main() -> Int {\n    let y = unsafe {\n        helper(1)\n    };\n    return y;\n}\n",
    );
    write_file(
        &proj,
        ".nexa/plugins/sample-plugin/plugin.toml",
        "id = \"sample-plugin\"\n",
    );

    let mut resolve_opts = ResolveProjectOptions::default();
    resolve_opts
        .trust_policy
        .pinned_keys
        .insert("k-local".to_string(), "secret-11e".to_string());
    // Fetch once so vuln_lib is unpacked into pkg-cache for AST unsafe inspection.
    let _ = fetch_project(&proj, &resolve_opts).expect("fetch");

    // 1. Default audit (advisory-policy = "warn") -> clean exit, advisory reported as warning,
    //    all 5 sections populated accurately.
    let opts_warn = AuditOptions {
        resolve: resolve_opts.clone(),
        ..AuditOptions::default()
    };
    let report = run_audit(&proj, &opts_warn).expect("run_audit");
    assert!(
        report.is_clean(),
        "warn policy should not fail: {:?}",
        report.policy_errors
    );
    assert_eq!(report.schema, AUDIT_REPORT_SCHEMA_V1);
    assert_eq!(report.advisories.len(), 1);
    assert_eq!(report.advisories[0].advisory_id, "NXSA-2026-0001");
    assert!(!report.advisories[0].blocked);
    assert_eq!(
        report.mirror_signatures.get("local").map(String::as_str),
        Some("verified")
    );

    // Unsafe scan detected 1 unsafe block in audit_app AND unsafe + extern + #[link] in vuln_lib.
    let app_u = report
        .unsafe_summary
        .iter()
        .find(|u| u.package == "audit_app")
        .expect("app unsafe");
    assert_eq!(app_u.unsafe_blocks, 1);
    let vuln_u = report
        .unsafe_summary
        .iter()
        .find(|u| u.package == "vuln_lib")
        .expect("vuln unsafe");
    assert_eq!(vuln_u.unsafe_blocks, 1);
    assert_eq!(vuln_u.extern_blocks, 1);
    assert_eq!(vuln_u.link_attrs, 1);

    // Transitive permissions union combines app (`fs`) + vuln_lib (`net`, `env`).
    assert_eq!(report.transitive_fs, vec!["./data".to_string()]);
    assert_eq!(report.transitive_net, vec!["api.example.com".to_string()]);
    assert_eq!(report.transitive_env, vec!["API_KEY".to_string()]);

    // License audit passed MIT for both root and vuln_lib.
    assert_eq!(report.licenses.len(), 2);
    assert!(
        report
            .licenses
            .iter()
            .all(|l| l.valid_spdx && l.policy_allowed)
    );
    assert!(
        report
            .to_licenses_json()
            .contains("\"schema\":\"nexa.audit.licenses/v1\"")
    );
    assert!(report.plugins.iter().any(|p| p.id == "sample-plugin"));

    // 2. `--deny-vulnerable` -> fails closed with E0843!
    let opts_deny = AuditOptions {
        resolve: resolve_opts,
        check_deps: true,
        deny_vulnerable: true,
        ..AuditOptions::default()
    };
    let report_deny = run_audit(&proj, &opts_deny).expect("run_audit deny");
    assert!(!report_deny.is_clean());
    assert!(report_deny.advisories[0].blocked);
    assert!(report_deny.policy_errors.iter().any(|e| e.code == "E0843"));
    assert!(
        report_deny
            .to_json()
            .contains("\"status\":\"policy-violation\"")
    );

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn audit_licenses_enforces_allow_deny_and_rejects_invalid_spdx() {
    let root = temp_dir("audit_licenses");
    let proj = root.join("gpl_app");
    write_file(
        &proj,
        "nexa.toml",
        r#"manifest_version = 1
[package]
name = "gpl_app"
version = "0.1.0"
edition = "2027"
license = "GPL-3.0-only"

[targets]
lib = "src/lib.nx"

[security]
allow-licenses = ["MIT", "Apache-2.0"]
deny-licenses = ["GPL-3.0-only"]
"#,
    );
    write_file(&proj, "src/lib.nx", "pub fn f() -> Int { return 1; }\n");

    let report = run_audit(
        &proj,
        &AuditOptions {
            check_licenses: true,
            ..AuditOptions::default()
        },
    )
    .expect("run_audit licenses");
    assert!(!report.is_clean());
    assert!(report.policy_errors.iter().any(|e| e.code == "E0843"));

    // SPDX 2.x parser & policy evaluator edge cases.
    assert!(matches!(
        nexa_pkg::validate_spdx_expression("ORMIT"),
        Err(e) if e.code == "E0842"
    ));
    assert!(matches!(
        nexa_pkg::validate_spdx_expression("MIT AND"),
        Err(e) if e.code == "E0842"
    ));
    let expr = nexa_pkg::validate_spdx_expression("(MIT OR Apache-2.0) AND Zlib").unwrap();
    assert!(
        evaluate_license_policy(
            "(MIT OR Apache-2.0) AND Zlib",
            &["MIT".to_string(), "Zlib".to_string()],
            &[]
        )
        .unwrap()
    );
    assert!(
        !evaluate_license_policy(
            "(MIT OR Apache-2.0) AND Zlib",
            &["MIT".to_string()],
            &["Zlib".to_string()]
        )
        .unwrap()
    );
    let _ = expr;

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn query_deps_targets_and_symbols_are_deterministic_and_contained() {
    let root = temp_dir("query_all");
    let mirror_dir = root.join("mirror");
    let mut specs = Vec::new();
    add_mirror_pkg(
        &mut specs,
        "math_core",
        "1.2.3",
        "Apache-2.0",
        RegistryPermissions::default(),
        "pub fn add(a: Int, b: Int) -> Int { return a + b; }\n",
    );
    write_mirror(&mirror_dir, "local", specs, vec![], None);

    let mirror_url = format!("file://{}", mirror_dir.display());
    let proj = root.join("demo");
    write_file(
        &proj,
        "nexa.toml",
        &format!(
            r#"manifest_version = 1
[package]
name = "demo"
version = "0.2.0"
edition = "2027"
license = "MIT"

[features]
default = []
metrics = []

[targets]
lib = "src/lib.nx"
bin = [{{ name = "demo-cli", path = "src/main.nx" }}]

[runtime]
profile = "server"

[dependencies]
math_core = {{ version = "^1.0.0", registry = "local" }}

[registries]
local = "{mirror_url}"
"#
        ),
    );
    write_file(
        &proj,
        "src/lib.nx",
        "pub struct Point { x: Int, y: Int }\npub fn origin() -> Int { return 0; }\n",
    );
    write_file(
        &proj,
        "src/main.nx",
        "pub fn main() -> Int { return origin(); }\n",
    );

    let opts = QueryOptions::default();

    // 1. `query deps`
    let deps = query_deps(&proj, &opts).expect("query_deps");
    assert_eq!(deps.schema, QUERY_DEPS_SCHEMA_V1);
    assert_eq!(deps.nodes.len(), 1);
    assert_eq!(deps.nodes[0].name, "math_core");
    assert_eq!(deps.nodes[0].version, "1.2.3");
    assert!(
        deps.nodes[0]
            .sha256
            .as_deref()
            .unwrap()
            .starts_with("sha256:")
    );
    assert!(deps.to_json().contains("\"schema\":\"nexa.query.deps/v1\""));
    assert!(deps.format_text().contains("math_core 1.2.3"));

    // 2. `query targets`
    let targets = query_targets(&proj, &opts).expect("query_targets");
    assert_eq!(targets.schema, QUERY_TARGETS_SCHEMA_V1);
    assert_eq!(targets.targets.len(), 3); // bin demo-cli, lib demo, test demo_tests
    assert!(
        targets
            .targets
            .iter()
            .any(|t| t.kind == "bin" && t.name == "demo-cli")
    );
    assert!(
        targets
            .targets
            .iter()
            .any(|t| t.kind == "lib" && t.name == "demo")
    );
    assert!(
        targets
            .targets
            .iter()
            .any(|t| t.kind == "test" && t.name == "demo_tests")
    );
    assert!(targets.to_json().contains("\"runtime_profile\":\"server\""));

    // 3. `query symbols` (defaults to src/lib.nx)
    let syms = query_symbols(&proj, &opts).expect("query_symbols");
    assert_eq!(syms.schema, QUERY_SYMBOLS_SCHEMA_V1);
    assert!(!syms.recovered);
    assert!(
        syms.symbols
            .iter()
            .any(|s| s.name == "Point" && s.kind == "struct" && s.visibility == "public")
    );
    assert!(
        syms.symbols
            .iter()
            .any(|s| s.name == "origin" && s.kind == "fn" && s.visibility == "public")
    );
    assert!(
        syms.to_json()
            .contains("\"schema\":\"nexa.query.symbols/v1\"")
    );

    // 4. Containment: symbol query path escaping workspace root is rejected (E0848)!
    write_file(
        &root,
        "outside.nx",
        "pub fn secret() -> Int { return 0; }\n",
    );
    let escape_opts = QueryOptions {
        symbol_path: Some(PathBuf::from("../outside.nx")),
        ..opts
    };
    let err = query_symbols(&proj, &escape_opts).expect_err("path escape must fail");
    assert_eq!(err.code, "E0848");

    let _ = fs::remove_dir_all(&root);
}
