//! End-to-End CLI tests for optional plugin host (`nexa plugin ...`) and
//! `nexa audit --plugins --json` (`PLUGIN_SECURITY.md §6–§8, §11.5`, `ADR-0046`).
//!
//! Verifies mandatory optionality in default builds (`default = []`, `E0846`
//! `PLG_PLUGIN_FEATURE_DISABLED`) AND full functionality when compiled with `--features plugins`.

use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn nexa_bin() -> &'static str {
    env!("CARGO_BIN_EXE_nexa")
}

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "nexa_plugin_cli_{}_{}_{}",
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
fn plugin_cli_respects_optional_feature_gate_and_audit_plugins_json_works_in_all_builds() {
    let tmp = TempDir::new("gate_and_audit");

    // 1. `nexa plugin list --json` behavior matches compiled `plugins` feature state.
    let list_out = Command::new(nexa_bin())
        .args(["plugin", "list", "--json"])
        .current_dir(tmp.path())
        .output()
        .expect("spawn nexa plugin list");

    #[cfg(not(feature = "plugins"))]
    {
        assert!(
            !list_out.status.success(),
            "default build without --features plugins must fail closed"
        );
        let stdout = String::from_utf8_lossy(&list_out.stdout);
        let stderr = String::from_utf8_lossy(&list_out.stderr);
        assert!(
            stdout.contains("\"code\":\"E0846\"")
                && stdout.contains("\"plugin_code\":\"PLG_PLUGIN_FEATURE_DISABLED\"")
                && stdout.contains("\"feature_enabled\":false"),
            "unexpected stdout: {stdout}"
        );
        assert!(
            stderr.contains("E0846") && stderr.contains("PLG_PLUGIN_FEATURE_DISABLED"),
            "unexpected stderr: {stderr}"
        );

        for sub in ["info", "verify", "trust", "revoke"] {
            let out = Command::new(nexa_bin())
                .args(["plugin", sub, "--json"])
                .current_dir(tmp.path())
                .output()
                .expect("spawn nexa plugin");
            assert!(!out.status.success(), "expected fail-closed for {sub}");
            let combined = format!(
                "{}{}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            );
            assert!(
                combined.contains("E0846") && combined.contains("PLG_PLUGIN_FEATURE_DISABLED"),
                "expected E0846 for {sub}, got: {combined}"
            );
        }
    }

    #[cfg(feature = "plugins")]
    {
        assert!(
            list_out.status.success(),
            "--features plugins build should succeed: {}",
            String::from_utf8_lossy(&list_out.stderr)
        );
        let stdout = String::from_utf8_lossy(&list_out.stdout);
        assert!(stdout.contains("\"schema\":\"nexa.plugin.list/v1\""));
        assert!(stdout.contains("\"wasmtime_engine\":\"unavailable\""));
        assert!(stdout.contains("\"plugins_enabled\":false"));
    }

    // 2. `nexa audit --plugins --json` works in BOTH default and `--features plugins` builds!
    let audit_empty = Command::new(nexa_bin())
        .args(["audit", "--plugins", "--json"])
        .current_dir(tmp.path())
        .output()
        .expect("spawn nexa audit --plugins --json");
    assert!(
        audit_empty.status.success(),
        "nexa audit --plugins --json failed: {}",
        String::from_utf8_lossy(&audit_empty.stderr)
    );
    let audit_stdout = String::from_utf8_lossy(&audit_empty.stdout);
    assert!(audit_stdout.contains("\"schema\":\"nexa.plugin.audit.summary/v1\""));
    assert!(audit_stdout.contains("\"audit_log_present\":false"));
    assert!(audit_stdout.contains("\"event_count\":0"));

    // 3. `nexa --help` mentions `plugin` and `audit --plugins`.
    let help_out = Command::new(nexa_bin())
        .arg("--help")
        .current_dir(tmp.path())
        .output()
        .expect("spawn nexa --help");
    assert!(help_out.status.success());
    let help_text = format!(
        "{}{}",
        String::from_utf8_lossy(&help_out.stdout),
        String::from_utf8_lossy(&help_out.stderr)
    );
    assert!(help_text.contains("plugin") && help_text.contains("--plugins"));
}

#[cfg(feature = "plugins")]
#[test]
fn plugin_cli_full_verify_trust_revoke_and_audit_e2e_with_plugins_feature() {
    let tmp = TempDir::new("full_plugins_e2e");
    let wasm = nexa_plugin::build_core_wasm_module(&nexa_plugin::CoreWasmModuleSpec {
        imports: vec![nexa_plugin::CoreWasmImportSpec::env(
            "emit_output",
            nexa_plugin::AllowedHostImport::EmitOutput,
        )],
        extra_raw_imports: vec![],
        memory_min_pages: 1,
        declare_shared_memory: false,
        local_i32_count: 0,
        run_opcodes: vec![0x41, 0x00],
        initial_data: vec![],
    });
    let wasm_path = tmp.path().join("sample.wasm");
    fs::write(&wasm_path, &wasm).unwrap();
    let wasm_sha = nexa_pkg::sha256_prefixed(&wasm);

    let manifest = nexa_plugin::PluginManifestV1 {
        schema: nexa_plugin::PLUGIN_MANIFEST_SCHEMA_V1.to_string(),
        id: "org.acme.cli-demo".to_string(),
        name: "CLI Demo Tooling Plugin".to_string(),
        version: "1.0.0".to_string(),
        plugin_class: nexa_plugin::PluginClass::Tooling,
        host_abi: nexa_plugin::PLUGIN_HOST_ABI_V1.to_string(),
        wit_world: "nexa:plugin/tooling@0.1".to_string(),
        nexa_compat: ">=0.1.0, <0.3.0".to_string(),
        wasm_sha256: wasm_sha.clone(),
        permissions: nexa_plugin::PluginPermissions::default(),
        limits: nexa_plugin::PluginLimits::default(),
    };
    let manifest_path = tmp.path().join("plugin.json");
    fs::write(&manifest_path, manifest.to_json()).unwrap();

    // 1. `nexa plugin info` validates manifest & prints JSON.
    let info_out = Command::new(nexa_bin())
        .args(["plugin", "info", manifest_path.to_str().unwrap(), "--json"])
        .current_dir(tmp.path())
        .output()
        .unwrap();
    assert!(info_out.status.success());
    let info_s = String::from_utf8_lossy(&info_out.stdout);
    assert!(info_s.contains("\"id\":\"org.acme.cli-demo\""));
    assert!(info_s.contains("\"plugin_class\":\"tooling\""));

    // 2. `nexa plugin verify` without trust fails closed with E0846 PLG_UNTRUSTED_KEY.
    let untrusted = Command::new(nexa_bin())
        .args([
            "plugin",
            "verify",
            manifest_path.to_str().unwrap(),
            "--wasm",
            wasm_path.to_str().unwrap(),
            "--json",
        ])
        .current_dir(tmp.path())
        .output()
        .unwrap();
    assert!(!untrusted.status.success());
    let untrusted_s = format!(
        "{}{}",
        String::from_utf8_lossy(&untrusted.stdout),
        String::from_utf8_lossy(&untrusted.stderr)
    );
    assert!(
        untrusted_s.contains("E0846") && untrusted_s.contains("PLG_UNTRUSTED_BLOCKED"),
        "unexpected untrusted output: {untrusted_s}"
    );

    // 3. `nexa plugin verify --trust-plugin-sha256 <hex>` succeeds and records audit event!
    let raw_hex = wasm_sha.strip_prefix("sha256:").unwrap();
    let trusted = Command::new(nexa_bin())
        .args([
            "plugin",
            "verify",
            manifest_path.to_str().unwrap(),
            "--wasm",
            wasm_path.to_str().unwrap(),
            "--trust-plugin-sha256",
            raw_hex,
            "--json",
        ])
        .current_dir(tmp.path())
        .output()
        .unwrap();
    assert!(
        trusted.status.success(),
        "trusted verify failed: {}",
        String::from_utf8_lossy(&trusted.stderr)
    );
    let trusted_s = String::from_utf8_lossy(&trusted.stdout);
    assert!(trusted_s.contains("\"ok\":true"));
    assert!(trusted_s.contains("\"trust_tier\":\"explicit-user-approved-local\""));
    assert!(trusted_s.contains("\"wasmtime_execution\":\"unavailable\""));

    // 4. `nexa plugin trust --approve-local` pins digest into `.nexa/plugin-trust.json`.
    let trust_out = Command::new(nexa_bin())
        .args([
            "plugin",
            "trust",
            manifest_path.to_str().unwrap(),
            "--wasm",
            wasm_path.to_str().unwrap(),
            "--approve-local",
            "--project",
            tmp.path().to_str().unwrap(),
            "--json",
        ])
        .current_dir(tmp.path())
        .output()
        .unwrap();
    assert!(trust_out.status.success());
    assert!(tmp.path().join(".nexa/plugin-trust.json").is_file());

    // 5. `nexa plugin revoke --manifest` blocks revoked plugin with E0846 PLG_REVOKED!
    let rev_list = nexa_plugin::PluginRevocationListV1 {
        schema: nexa_plugin::PLUGIN_REVOCATION_SCHEMA_V1.to_string(),
        sequence: 1,
        updated_epoch: 5000,
        entries: vec![nexa_plugin::PluginRevocationEntry {
            plugin_id: "org.acme.cli-demo".to_string(),
            revoked_versions: ">=1.0.0".to_string(),
            reason: nexa_plugin::RevocationReason::CompromisedKey,
            advisory_id: Some("NXSA-2026-7777".to_string()),
            revoked_epoch: 5000,
        }],
        revoked_digests: vec![],
        revoked_publishers: vec![],
    };
    let rev_path = tmp.path().join("revocations.json");
    fs::write(&rev_path, rev_list.to_json()).unwrap();
    let rev_out = Command::new(nexa_bin())
        .args([
            "plugin",
            "revoke",
            rev_path.to_str().unwrap(),
            "--manifest",
            manifest_path.to_str().unwrap(),
            "--json",
        ])
        .current_dir(tmp.path())
        .output()
        .unwrap();
    assert!(!rev_out.status.success());
    let rev_s = format!(
        "{}{}",
        String::from_utf8_lossy(&rev_out.stdout),
        String::from_utf8_lossy(&rev_out.stderr)
    );
    assert!(rev_s.contains("E0846") && rev_s.contains("PLG_REVOKED"));

    // 6. `nexa audit --plugins --json` reads `.nexa/audit/plugins.jsonl` and reports summary!
    let audit_out = Command::new(nexa_bin())
        .args(["audit", "--plugins", "--json"])
        .current_dir(tmp.path())
        .output()
        .unwrap();
    assert!(audit_out.status.success());
    let audit_s = String::from_utf8_lossy(&audit_out.stdout);
    assert!(audit_s.contains("\"audit_log_present\":true"));
    assert!(audit_s.contains("\"plugins_feature_enabled\":true"));
    assert!(audit_s.contains("org.acme.cli-demo"));
}
