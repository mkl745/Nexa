//! Integration tests for Phase 11E Step 1:
//! - Extended `nexa.toml` additive schema (`[package]`, `[target.'cfg(...)'.dependencies]`,
//!   `[patch]`, `[permissions]`, `[security]`, `[lints]`, `[registries]`, `[features]` cycles)
//! - Backward-compatible `nexa.lock` v1 parsing + `nexa.lock` v2 round-trip & `version >= 3` rejection
//! - Strict SemVer 2.0.0 & unified Cargo-style SemVer 2.0 range grammar (`OQ-CMP-02`)
//! - SPDX 2.x license expression validation & allowlist/denylist evaluation (`E0842`)
//! - Finite `cfg(...)` predicate validation & evaluation (`E0841`)
//! - Additive union & weak `dep?/feat` feature resolution (`E0815`)
//! - Immutable 40-hex `rev` git dependency validation (`E0836`)

use std::collections::BTreeSet;
use std::path::Path;

use nexa_build::codes;
use nexa_build::lockfile::{
    LOCKFILE_VERSION_V2, LockedPackage, Lockfile, parse_lockfile, write_lockfile_atomic,
};
use nexa_build::manifest::{AdvisoryPolicy, DeprecatedLintLevel, parse_manifest};
use nexa_pkg::cfg::{TargetContext, parse_cfg_expr};
use nexa_pkg::git::validate_git_parts;
use nexa_pkg::semver::{Version, VersionReq};
use nexa_pkg::spdx::{evaluate_license_policy, validate_spdx_expression};

#[test]
fn parses_extended_manifest_schema_additively() {
    let src = r#"
schema = 1

[package]
name = "http_client"
version = "0.2.0"
edition = "2027"
surface = "compact"
license = "Apache-2.0 OR MIT"
license-file = "LICENSE"
description = "Bounded HTTP/1.1 client for Nexa"
repository = "https://example.org/http_client"
authors = ["Nexa Team"]
nexa = ">=0.1.0, <0.3.0"

[registries]
mirror-local = "file://./fixtures/mirror"

[dependencies]
json_codec = "^1.2.0"
local_util = { path = "../local_util" }
pinned_dep = { git = "https://example.org/dep.git", rev = "0123456789abcdef0123456789abcdef01234567" }

[dependencies.metrics]
version = "^0.3.0"
optional = true
default-features = false
features = ["prom"]

[target.'cfg(target_os = "android")'.dependencies]
android_log = "^0.1.0"

[features]
default = ["tls"]
tls = []
tracing = ["metrics"]

[patch."file://./local-mirror"]
debug_log = { path = "../debug_log" }

[permissions]
net = ["connect:443"]
fs = ["read:./certs"]
env = []

[security]
advisory-policy = "deny-vulnerable"
min-publish-age = "7d"
allow-licenses = ["Apache-2.0", "MIT"]
deny-licenses = ["GPL-3.0-only"]

[lints]
deprecated = "deny"
"#;
    let m = parse_manifest(Path::new("/tmp/http_client/nexa.toml"), src).unwrap();
    assert_eq!(m.manifest_version, 1);
    assert_eq!(m.name, "http_client");
    assert_eq!(m.license.as_deref(), Some("Apache-2.0 OR MIT"));
    assert_eq!(m.license_file.as_deref(), Some(Path::new("LICENSE")));
    assert_eq!(m.nexa.as_deref(), Some(">=0.1.0, <0.3.0"));
    assert_eq!(
        m.dependencies["json_codec"].version.as_deref(),
        Some("^1.2.0")
    );
    assert!(m.dependencies["json_codec"].default_features);
    assert!(!m.dependencies["metrics"].default_features);
    assert!(m.dependencies["metrics"].optional);
    assert_eq!(
        m.dependencies["pinned_dep"].git_rev.as_deref(),
        Some("0123456789abcdef0123456789abcdef01234567")
    );
    assert!(
        m.target_dependencies
            .contains_key("cfg(target_os = \"android\")")
    );
    assert!(m.patches["file://./local-mirror"].contains_key("debug_log"));
    assert_eq!(m.permissions.net, vec!["connect:443"]);
    assert_eq!(m.permissions.fs, vec!["read:./certs"]);
    assert_eq!(m.security.advisory_policy, AdvisoryPolicy::DenyVulnerable);
    assert_eq!(m.security.min_publish_age.as_deref(), Some("7d"));
    assert_eq!(m.lints.deprecated, DeprecatedLintLevel::Deny);
}

#[test]
fn rejects_manifest_negative_cases_with_normative_codes() {
    let p = Path::new("/tmp/x/nexa.toml");

    // Reserved package name -> E0805
    let err = parse_manifest(
        p,
        "[package]\nname = \"std\"\nversion = \"0.1.0\"\nedition = \"2027\"\n",
    )
    .unwrap_err();
    assert_eq!(err.code, codes::E0805);

    // Feature cycle -> E0815
    let err = parse_manifest(
        p,
        "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2027\"\n\n[features]\na = [\"b\"]\nb = [\"a\"]\n",
    )
    .unwrap_err();
    assert_eq!(err.code, codes::E0815);

    // Unpinned git dep -> E0836
    let err = parse_manifest(
        p,
        "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2027\"\n\n[dependencies]\nfoo = { git = \"https://example.org/foo.git\" }\n",
    )
    .unwrap_err();
    assert_eq!(err.code, codes::E0836);

    // Short branch/tag rev -> E0836
    let err = parse_manifest(
        p,
        "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2027\"\n\n[dependencies]\nfoo = { git = \"https://example.org/foo.git\", rev = \"main\" }\n",
    )
    .unwrap_err();
    assert_eq!(err.code, codes::E0836);

    // Malformed cfg target key -> E0841
    let err = parse_manifest(
        p,
        "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2027\"\n\n[target.unix.dependencies]\nfoo = \"^1.0.0\"\n",
    )
    .unwrap_err();
    assert_eq!(err.code, codes::E0841);
}

#[test]
fn lockfile_v1_backward_compat_and_v2_roundtrip() {
    let p = Path::new("/tmp/nexa.lock");
    // v1 backward compatibility
    let v1_text = r#"
version = 1

[[package]]
name = "math_utils"
version = "0.1.0"
source = "path+../math_utils"
digest = "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
dependencies = []

[[package]]
name = "app"
version = "0.1.0"
source = "path+."
digest = "sha256:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"
dependencies = ["math_utils"]
"#;
    let parsed_v1 = parse_lockfile(p, v1_text).unwrap();
    assert_eq!(parsed_v1.version, 1);
    assert_eq!(parsed_v1.packages.len(), 2);
    assert!(parsed_v1.to_toml().contains("digest = \"sha256:aaaa"));

    // v2 round-trip & atomic write
    let digest_a = format!("sha256:{}", "a".repeat(64));
    let digest_b = format!("sha256:{}", "b".repeat(64));
    let v2 = Lockfile {
        version: LOCKFILE_VERSION_V2,
        nexa_version: Some("0.1.0".into()),
        packages: vec![LockedPackage {
            name: "http_client".into(),
            version: "0.2.0".into(),
            source: "registry:mirror-local".into(),
            digest: digest_a.clone(),
            dependencies: vec!["json_codec 1.2.3".into()],
            registry_url: Some("file://./fixtures/mirror".into()),
            checksum: Some(digest_a),
            features: vec!["tls".into(), "default".into()],
            provenance_sigstore_sha256: Some(digest_b),
        }],
    };
    let tmp = std::env::temp_dir().join(format!("nexa-pkg-step1-lock-{}", std::process::id()));
    let lock_path = tmp.join("nexa.lock");
    write_lockfile_atomic(&lock_path, &v2).unwrap();
    let written = std::fs::read_to_string(&lock_path).unwrap();
    let reparsed = parse_lockfile(&lock_path, &written).unwrap();
    assert_eq!(reparsed.version, 2);
    assert_eq!(reparsed.nexa_version.as_deref(), Some("0.1.0"));
    assert_eq!(reparsed.packages[0].features, vec!["default", "tls"]);
    assert_eq!(written, reparsed.to_toml());
    let _ = std::fs::remove_dir_all(&tmp);

    // version = 3 must fail closed with E0817
    let err = parse_lockfile(p, "version = 3\n").unwrap_err();
    assert_eq!(err.code, codes::E0817);

    // v2 non-path package missing valid sha256 checksum -> E0817
    let bad_v2 = "version = 2\n[[package]]\nname = \"a\"\nversion = \"1.0.0\"\nsource = \"registry:m\"\ndigest = \"bad\"\n";
    let err = parse_lockfile(p, bad_v2).unwrap_err();
    assert_eq!(err.code, codes::E0817);
}

#[test]
fn unified_semver_spdx_cfg_and_git_checks() {
    // Unified SemVer range grammar across manifest and adapter forms
    let nexa_req = VersionReq::parse(">=0.1, <0.2").unwrap();
    let ver_010 = Version::parse("0.1.0").unwrap();
    let ver_020 = Version::parse("0.2.0").unwrap();
    assert!(nexa_req.matches(&ver_010));
    assert!(!nexa_req.matches(&ver_020));

    let adapter_nexa_req = VersionReq::parse(">=0.1, <0.2").unwrap();
    let adapter_fw_req = VersionReq::parse_tolerant_annotation(">=3.10, <4.0 (stable)").unwrap();
    assert!(adapter_nexa_req.matches(&ver_010));
    assert!(adapter_fw_req.matches(&Version::parse("3.19.0").unwrap()));
    assert!(!adapter_fw_req.matches(&Version::parse("4.0.0").unwrap()));

    // SPDX
    let expr = validate_spdx_expression("(MIT OR Apache-2.0) AND BSD-3-Clause").unwrap();
    assert_eq!(
        expr.license_ids(),
        vec!["Apache-2.0", "BSD-3-Clause", "MIT"]
    );
    assert!(
        evaluate_license_policy(
            "(MIT OR Apache-2.0) AND BSD-3-Clause",
            &["MIT".into(), "BSD-3-Clause".into()],
            &[]
        )
        .unwrap()
    );
    assert!(
        !evaluate_license_policy("MIT AND GPL-3.0-only", &[], &["GPL-3.0-only".into()]).unwrap()
    );

    // Finite cfg(...)
    let cfg = parse_cfg_expr(
        r#"cfg(all(target_os = "linux", any(feature = "tls", not(target_arch = "wasm32"))))"#,
    )
    .unwrap();
    let ctx =
        TargetContext::from_triple("x86_64-unknown-linux-gnu", BTreeSet::from(["tls".into()]));
    assert!(cfg.evaluate(&ctx));
    let ctx_no_feat = TargetContext::from_triple("x86_64-unknown-linux-gnu", BTreeSet::new());
    assert!(cfg.evaluate(&ctx_no_feat));
    assert_eq!(
        parse_cfg_expr(r#"cfg(unknown_flag = "1")"#)
            .unwrap_err()
            .code,
        codes::E0841
    );

    // Pinned git rev
    assert_eq!(
        validate_git_parts("dep", "https://example.org/dep.git", Some("release"))
            .unwrap_err()
            .code,
        codes::E0836
    );
}
