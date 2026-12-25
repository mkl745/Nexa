//! Adversarial tests for `nexa.plugin.manifest/v1` parsing, deny-by-default permissions,
//! class invariants, ABI/WIT/SemVer compatibility, and Threat T7 strict JSON hardening.

use nexa_plugin::{
    ClockPolicy, DEFAULT_MAX_MEMORY_BYTES, PLUGIN_HOST_ABI_V1, PLUGIN_MANIFEST_SCHEMA_V1,
    PluginClass, RandomPolicy, active_nexa_version, parse_json_strict, parse_plugin_manifest_json,
};

fn sample_build_ext_json() -> String {
    format!(
        r#"{{
  "schema": "{PLUGIN_MANIFEST_SCHEMA_V1}",
  "id": "org.example.nidl-codegen-extra",
  "name": "extra-nidl-target",
  "version": "0.1.0",
  "plugin_class": "build-extension",
  "host_abi": "{PLUGIN_HOST_ABI_V1}",
  "nexa_compat": ">=0.1.0, <0.3.0",
  "wit_world": "nexa:plugin/build-extension@0.1.0",
  "wasm_sha256": "sha256:{}",
  "permissions": {{
    "fs_read": ["src/**/*.nx", "api/**/*.nidl"],
    "fs_write": ["target/generated/**"],
    "net": [],
    "env": [],
    "clock": "logical",
    "random": "seeded",
    "diagnostics": true,
    "propose_patch": false
  }},
  "limits": {{
    "max_memory_bytes": 67108864,
    "max_fuel": 500000000,
    "max_wall_ms": 5000,
    "max_output_bytes": 16777216,
    "max_diagnostics": 256
  }}
}}"#,
        "a".repeat(64)
    )
}

#[test]
fn parses_normative_build_extension_manifest_and_roundtrips_canonically() {
    let src = sample_build_ext_json();
    let m = parse_plugin_manifest_json(src.as_bytes(), active_nexa_version()).unwrap();
    assert_eq!(m.id, "org.example.nidl-codegen-extra");
    assert_eq!(m.plugin_class, PluginClass::BuildExtension);
    assert_eq!(m.host_abi, PLUGIN_HOST_ABI_V1);
    assert_eq!(m.permissions.clock, ClockPolicy::Logical);
    assert_eq!(m.permissions.random, RandomPolicy::Seeded);
    assert!(m.permissions.net.is_empty());
    assert!(m.permissions.env.is_empty());
    assert!(!m.permissions.propose_patch);
    assert_eq!(m.limits.max_memory_bytes, DEFAULT_MAX_MEMORY_BYTES);

    let canonical = m.to_json();
    let reparsed = parse_plugin_manifest_json(canonical.as_bytes(), active_nexa_version()).unwrap();
    assert_eq!(m, reparsed);
}

#[test]
fn omitted_permissions_are_strictly_deny_by_default() {
    let src = format!(
        r#"{{
  "schema": "{PLUGIN_MANIFEST_SCHEMA_V1}",
  "id": "org.example.minimal",
  "name": "minimal",
  "version": "0.1.0",
  "plugin_class": "tooling",
  "host_abi": "{PLUGIN_HOST_ABI_V1}",
  "nexa_compat": ">=0.1.0, <0.2.0",
  "wit_world": "nexa:plugin/tooling@0.1.0",
  "wasm_sha256": "sha256:{}"
}}"#,
        "b".repeat(64)
    );
    let m = parse_plugin_manifest_json(src.as_bytes(), active_nexa_version()).unwrap();
    assert!(m.permissions.fs_read.is_empty());
    assert!(m.permissions.fs_write.is_empty());
    assert!(m.permissions.net.is_empty());
    assert!(m.permissions.env.is_empty());
    assert!(!m.permissions.diagnostics);
    assert!(!m.permissions.propose_patch);
    assert_eq!(m.permissions.clock, ClockPolicy::Logical);
    assert_eq!(m.permissions.random, RandomPolicy::Seeded);
}

#[test]
fn build_extension_rejects_net_env_and_propose_patch() {
    // 1. Build extension declaring net -> E0844 PLG_NET_DENIED
    let net_src = sample_build_ext_json().replace("\"net\": []", "\"net\": [\"example.org:443\"]");
    let err = parse_plugin_manifest_json(net_src.as_bytes(), active_nexa_version()).unwrap_err();
    assert_eq!(err.code, "E0844");
    assert_eq!(err.plugin_code, "PLG_NET_DENIED");

    // 2. Build extension declaring env -> E0844 PLG_SECRET_BLOCKED
    let env_src = sample_build_ext_json().replace("\"env\": []", "\"env\": [\"LANG\"]");
    let err2 = parse_plugin_manifest_json(env_src.as_bytes(), active_nexa_version()).unwrap_err();
    assert_eq!(err2.code, "E0844");
    assert_eq!(err2.plugin_code, "PLG_SECRET_BLOCKED");

    // 3. Build extension declaring propose_patch: true -> E0844 PLG_PATCH_DENIED
    let patch_src =
        sample_build_ext_json().replace("\"propose_patch\": false", "\"propose_patch\": true");
    let err3 = parse_plugin_manifest_json(patch_src.as_bytes(), active_nexa_version()).unwrap_err();
    assert_eq!(err3.code, "E0844");
    assert_eq!(err3.plugin_code, "PLG_PATCH_DENIED");
}

#[test]
fn rejects_hostile_fs_write_and_secret_env_even_on_tooling_plugin() {
    let make_base = |perm_body: &str| {
        format!(
            r#"{{
  "schema": "{PLUGIN_MANIFEST_SCHEMA_V1}",
  "id": "org.example.editor-helper",
  "name": "editor-helper",
  "version": "0.1.0",
  "plugin_class": "tooling",
  "host_abi": "{PLUGIN_HOST_ABI_V1}",
  "nexa_compat": ">=0.1.0, <0.3.0",
  "wit_world": "nexa:plugin/tooling@0.1.0",
  "wasm_sha256": "sha256:{}",
  "permissions": {{ {perm_body} }}
}}"#,
            "c".repeat(64)
        )
    };

    // Writing .nx source directly MUST fail with E0844.
    let nx_write = make_base(r#""fs_write": ["src/main.nx"]"#);
    let e1 = parse_plugin_manifest_json(nx_write.as_bytes(), active_nexa_version()).unwrap_err();
    assert_eq!(e1.code, "E0844");

    // Escaping fs_write MUST fail with E0844 PLG_PATH_ESCAPE.
    let esc_write = make_base(r#""fs_write": ["../outside/**"]"#);
    let e2 = parse_plugin_manifest_json(esc_write.as_bytes(), active_nexa_version()).unwrap_err();
    assert_eq!(e2.code, "E0844");
    assert_eq!(e2.plugin_code, "PLG_PATH_ESCAPE");

    // Secret env var declaration MUST fail with E0844 PLG_SECRET_BLOCKED.
    let secret_env = make_base(r#""env": ["AWS_SECRET_ACCESS_KEY"]"#);
    let e3 = parse_plugin_manifest_json(secret_env.as_bytes(), active_nexa_version()).unwrap_err();
    assert_eq!(e3.code, "E0844");
    assert_eq!(e3.plugin_code, "PLG_SECRET_BLOCKED");
}

#[test]
fn rejects_abi_wit_nexa_version_native_id_and_bad_digest() {
    // ABI mismatch -> E0846 PLG_ABI_MISMATCH
    let abi = sample_build_ext_json().replace(PLUGIN_HOST_ABI_V1, "nexa.plugin.abi/v2");
    let e = parse_plugin_manifest_json(abi.as_bytes(), active_nexa_version()).unwrap_err();
    assert_eq!(e.code, "E0846");
    assert_eq!(e.plugin_code, "PLG_ABI_MISMATCH");

    // WIT world class/major mismatch -> E0846 PLG_WIT_MISMATCH
    let wit = sample_build_ext_json().replace(
        "nexa:plugin/build-extension@0.1.0",
        "nexa:plugin/build-extension@1.0.0",
    );
    let e = parse_plugin_manifest_json(wit.as_bytes(), active_nexa_version()).unwrap_err();
    assert_eq!(e.code, "E0846");
    assert_eq!(e.plugin_code, "PLG_WIT_MISMATCH");

    let wit_class = sample_build_ext_json().replace(
        "nexa:plugin/build-extension@0.1.0",
        "nexa:plugin/tooling@0.1.0",
    );
    let e = parse_plugin_manifest_json(wit_class.as_bytes(), active_nexa_version()).unwrap_err();
    assert_eq!(e.code, "E0846");
    assert_eq!(e.plugin_code, "PLG_WIT_MISMATCH");

    // Incompatible nexa_compat -> E0846 PLG_NEXA_INCOMPATIBLE
    let compat = sample_build_ext_json().replace(">=0.1.0, <0.3.0", ">=0.2.0, <0.4.0");
    let e = parse_plugin_manifest_json(compat.as_bytes(), active_nexa_version()).unwrap_err();
    assert_eq!(e.code, "E0846");
    assert_eq!(e.plugin_code, "PLG_NEXA_INCOMPATIBLE");

    // Native .so plugin id rejected -> E0846 PLG_INVALID_MANIFEST
    let native = sample_build_ext_json().replace("org.example.nidl-codegen-extra", "evil.so");
    let e = parse_plugin_manifest_json(native.as_bytes(), active_nexa_version()).unwrap_err();
    assert_eq!(e.code, "E0846");
    assert_eq!(e.plugin_code, "PLG_INVALID_MANIFEST");

    // Bad sha256 format -> E0846 PLG_INVALID_MANIFEST
    let bad_sha = sample_build_ext_json().replace(&"a".repeat(64), "deadbeef");
    let e = parse_plugin_manifest_json(bad_sha.as_bytes(), active_nexa_version()).unwrap_err();
    assert_eq!(e.code, "E0846");
    assert_eq!(e.plugin_code, "PLG_INVALID_MANIFEST");
}

#[test]
fn strict_json_rejects_duplicate_keys_deep_nesting_bad_utf8_and_unknown_fields() {
    // Duplicate JSON key rejected (Threat T7)
    let dup = r#"{"schema":"nexa.plugin.manifest/v1","schema":"evil"}"#;
    let e1 = parse_json_strict(dup, 64).unwrap_err();
    assert_eq!(e1.code, "E0846");
    assert_eq!(e1.plugin_code, "PLG_INVALID_PAYLOAD");

    // Deeply nested JSON > 64 rejected with E0845 PLG_INVALID_PAYLOAD (Threat T7)
    let deep = format!("{}{}{}", "[".repeat(70), "1", "]".repeat(70));
    let e2 = parse_json_strict(&deep, 64).unwrap_err();
    assert_eq!(e2.code, "E0845");
    assert_eq!(e2.plugin_code, "PLG_INVALID_PAYLOAD");

    // Invalid UTF-8 rejected (Threat T7)
    let bad_utf8 = [0xff, 0xfe, 0xfd];
    let e3 = parse_plugin_manifest_json(&bad_utf8, active_nexa_version()).unwrap_err();
    assert_eq!(e3.code, "E0846");
    assert_eq!(e3.plugin_code, "PLG_INVALID_PAYLOAD");

    // Unknown top-level key rejected
    let extra_key = sample_build_ext_json().replace("\"name\":", "\"unexpected\": true, \"name\":");
    let e4 = parse_plugin_manifest_json(extra_key.as_bytes(), active_nexa_version()).unwrap_err();
    assert_eq!(e4.code, "E0846");
    assert_eq!(e4.plugin_code, "PLG_INVALID_MANIFEST");
}
