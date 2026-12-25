use std::fs;
use std::path::PathBuf;

use nexa_build::lockfile::Lockfile;
use nexa_pkg::registry::{AdvisorySeverity, parse_advisory_feed};
use nexa_pkg::sha256_prefixed;
use nexa_plugin::wasm_validate::op;
use nexa_plugin::*;

struct TempDir {
    root: PathBuf,
}

impl TempDir {
    fn new(tag: &str) -> Self {
        let root =
            std::env::temp_dir().join(format!("nexa_plg_step3_{tag}_{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let canon = fs::canonicalize(&root).unwrap();
        Self { root: canon }
    }
    fn path(&self) -> &std::path::Path {
        &self.root
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn sample_wasm() -> Vec<u8> {
    let mut ops = Vec::new();
    op::i32_const(&mut ops, 0);
    build_core_wasm_module(&CoreWasmModuleSpec {
        run_opcodes: ops,
        ..Default::default()
    })
}

fn make_tooling_manifest(id: &str, ver: &str, wasm: &[u8]) -> (String, PluginManifestV1) {
    let sha = sha256_prefixed(wasm);
    let src = format!(
        r#"{{
  "schema": "{PLUGIN_MANIFEST_SCHEMA_V1}",
  "id": "{id}",
  "name": "{id}",
  "version": "{ver}",
  "plugin_class": "tooling",
  "host_abi": "{PLUGIN_HOST_ABI_V1}",
  "nexa_compat": ">=0.1.0, <0.3.0",
  "wit_world": "nexa:plugin/tooling@0.1.0",
  "wasm_sha256": "{sha}",
  "permissions": {{ "diagnostics": true }}
}}"#
    );
    let m = parse_plugin_manifest_json(src.as_bytes(), active_nexa_version()).unwrap();
    (src, m)
}

#[test]
fn four_tier_trust_policy_signatures_lockfile_pinning_and_untrusted_fail_closed() {
    let wasm = sample_wasm();
    let (src_pub, m_pub) = make_tooling_manifest("org.acme.publisher-lint", "1.2.0", &wasm);
    let mut store = PluginTrustStoreV1::empty();

    // 1. Untrusted unsigned plugin -> E0846 PLG_UNTRUSTED_BLOCKED.
    let e = store.evaluate_trust(&m_pub, &wasm, None).unwrap_err();
    assert_eq!(e.code, "E0846");
    assert_eq!(e.plugin_code, "PLG_UNTRUSTED_BLOCKED");

    // 2. Tier 1: Official first-party -> TrustedFirstParty.
    let mut fp_store = PluginTrustStoreV1::empty();
    fp_store.add_first_party_id("nexa.fmt-official");
    let (_, m_fp) = make_tooling_manifest("nexa.fmt-official", "0.1.0", &wasm);
    let t1 = fp_store.evaluate_trust(&m_fp, &wasm, None).unwrap();
    assert_eq!(t1.tier, PluginTrustTier::TrustedFirstParty);
    assert_eq!(t1.tier.as_str(), "trusted-first-party");

    // 3. Tier 2: Signed verified publisher (valid HMAC-SHA256 against pinned key).
    store.add_pinned_key("acme-publisher-2026", "acme-trusted-key-material-v1");
    let valid_sig = PluginSignatureEvidence {
        key_id: "acme-publisher-2026".to_string(),
        algorithm: PLUGIN_SIG_ALG_HMAC_SHA256.to_string(),
        signature_hex: sign_plugin_digest_local("acme-trusted-key-material-v1", &m_pub.wasm_sha256),
    };
    let t2 = store
        .evaluate_trust(&m_pub, &wasm, Some(&valid_sig))
        .unwrap();
    assert_eq!(t2.tier, PluginTrustTier::SignedVerifiedPublisher);
    assert_eq!(t2.tier.as_str(), "signed-verified-publisher");

    // 3a. Forged signature -> E0846 PLG_INVALID_SIGNATURE.
    let forged_sig = PluginSignatureEvidence {
        key_id: "acme-publisher-2026".to_string(),
        algorithm: PLUGIN_SIG_ALG_HMAC_SHA256.to_string(),
        signature_hex: "0".repeat(64),
    };
    let e = store
        .evaluate_trust(&m_pub, &wasm, Some(&forged_sig))
        .unwrap_err();
    assert_eq!(e.code, "E0846");
    assert_eq!(e.plugin_code, "PLG_INVALID_SIGNATURE");

    // 3b. Unpinned signing key -> E0846 PLG_UNTRUSTED_KEY.
    let unpinned_sig = PluginSignatureEvidence {
        key_id: "unknown-attacker-key".to_string(),
        algorithm: PLUGIN_SIG_ALG_HMAC_SHA256.to_string(),
        signature_hex: sign_plugin_digest_local("wrong", &m_pub.wasm_sha256),
    };
    let e = store
        .evaluate_trust(&m_pub, &wasm, Some(&unpinned_sig))
        .unwrap_err();
    assert_eq!(e.code, "E0846");
    assert_eq!(e.plugin_code, "PLG_UNTRUSTED_KEY");

    // 3c. Tampered Wasm binary -> E0846 PLG_DIGEST_MISMATCH.
    let mut tampered_wasm = wasm.clone();
    tampered_wasm.push(0x00);
    let e = store
        .evaluate_trust(&m_pub, &tampered_wasm, Some(&valid_sig))
        .unwrap_err();
    assert_eq!(e.code, "E0846");
    assert_eq!(e.plugin_code, "PLG_DIGEST_MISMATCH");

    // 4. Tier 3: Explicit user-approved local plugin pinned by Wasm SHA-256 + manifest SHA-256 + perms.
    let (_, m_local) = make_tooling_manifest("org.local.custom-tool", "0.1.0", &wasm);
    store
        .approve_local_plugin(
            &m_local,
            &wasm,
            m_local.permissions.clone(),
            "user",
            1_700_000_000,
        )
        .unwrap();
    let t3 = store.evaluate_trust(&m_local, &wasm, None).unwrap();
    assert_eq!(t3.tier, PluginTrustTier::ExplicitUserApprovedLocal);
    assert_eq!(t3.tier.as_str(), "explicit-user-approved-local");

    // 4a. Modifying manifest after approval invalidates approval -> E0846 PLG_DIGEST_MISMATCH.
    let src_mod = src_pub
        .replace("org.acme.publisher-lint", "org.local.custom-tool")
        .replace(
            "\"diagnostics\": true",
            "\"diagnostics\": true, \"propose_patch\": true",
        );
    let m_mod = parse_plugin_manifest_json(src_mod.as_bytes(), active_nexa_version()).unwrap();
    let e = store.evaluate_trust(&m_mod, &wasm, None).unwrap_err();
    assert_eq!(e.code, "E0846");
    assert_eq!(e.plugin_code, "PLG_DIGEST_MISMATCH");

    // 5. `nexa.lock` v2 digest pinning & tamper detection.
    let mut lock = Lockfile::default();
    pin_plugin_in_lockfile(&mut lock, &m_pub, &wasm, "registry:local").unwrap();
    assert_eq!(lock.version, 2);
    assert!(
        verify_plugin_lock_pin(&lock, &m_pub, &wasm)
            .unwrap()
            .is_some()
    );
    // Tamper lock digest -> E0846 PLG_DIGEST_MISMATCH.
    lock.packages[0].checksum = Some(format!("sha256:{}", "f".repeat(64)));
    let e = verify_plugin_lock_pin(&lock, &m_pub, &wasm).unwrap_err();
    assert_eq!(e.code, "E0846");
    assert_eq!(e.plugin_code, "PLG_DIGEST_MISMATCH");
}

#[test]
fn mandatory_optionality_blocks_nxr_core_and_default_disabled_profile() {
    let tmp = TempDir::new("optionality");
    let wasm = sample_wasm();
    let (src, m) = make_tooling_manifest("org.acme.tool", "0.1.0", &wasm);
    let mut store = PluginTrustStoreV1::empty();
    store.add_first_party_id(&m.id);

    let mut mgr = PluginSessionManager::new(tmp.path(), store);

    // 1. Minimal `nxr-core` profile ALWAYS blocks plugins -> E0846 PLG_PLUGIN_DISABLED_IN_CORE.
    let e = mgr
        .load_plugin(LoadPluginRequest {
            profile: RuntimeProfile::CoreRuntimeProfile,
            manifest_json: src.as_bytes(),
            wasm_bytes: &wasm,
            signature: None,
            lockfile: None,
            use_reference_core_sandbox: true,
            allow_unsigned_bypass: false,
            now_epoch: Some(1000),
        })
        .unwrap_err();
    assert_eq!(e.code, "E0846");
    assert_eq!(e.plugin_code, "PLG_PLUGIN_DISABLED_IN_CORE");

    // 2. Default disabled profile -> E0846 PLG_PLUGIN_DISABLED.
    let e = mgr
        .load_plugin(LoadPluginRequest {
            profile: RuntimeProfile::DisabledByDefault,
            manifest_json: src.as_bytes(),
            wasm_bytes: &wasm,
            signature: None,
            lockfile: None,
            use_reference_core_sandbox: true,
            allow_unsigned_bypass: false,
            now_epoch: Some(1001),
        })
        .unwrap_err();
    assert_eq!(e.code, "E0846");
    assert_eq!(e.plugin_code, "PLG_PLUGIN_DISABLED");
    assert!(mgr.active_plugin_ids().is_empty());

    // Both blocks are recorded in `.nexa/audit/plugins.jsonl`.
    let summary = summarize_plugin_audit_log(tmp.path()).unwrap();
    assert!(summary.audit_log_present);
    assert_eq!(summary.event_count, 2);
    assert_eq!(summary.counts_by_action.get("plugin_blocked"), Some(&2));
}

#[test]
fn revocation_list_rollback_blocking_advisory_no_bypass_and_mid_session_teardown() {
    let tmp = TempDir::new("revocation");
    let wasm_a = sample_wasm();
    let wasm_b = build_core_wasm_module(&CoreWasmModuleSpec {
        imports: vec![],
        extra_raw_imports: vec![],
        memory_min_pages: 1,
        declare_shared_memory: false,
        local_i32_count: 0,
        run_opcodes: vec![0x41, 0x07],
        initial_data: vec![],
    });
    let (src_a, m_a) = make_tooling_manifest("org.acme.alpha", "1.0.0", &wasm_a);
    let (src_b, m_b) = make_tooling_manifest("org.acme.beta", "1.1.0", &wasm_b);
    let (src_c, m_c) = make_tooling_manifest("org.acme.gamma", "2.0.0", &wasm_a);

    let mut store = PluginTrustStoreV1::empty();
    store.add_first_party_id(&m_a.id);
    store.add_first_party_id(&m_b.id);
    store.add_first_party_id(&m_c.id);

    let mut mgr = PluginSessionManager::new(tmp.path(), store);
    let opt_in = RuntimeProfile::OptionalHostProfile {
        plugins_enabled: true,
    };

    // Load alpha & beta initially cleanly.
    mgr.load_plugin(LoadPluginRequest {
        profile: opt_in,
        manifest_json: src_a.as_bytes(),
        wasm_bytes: &wasm_a,
        signature: None,
        lockfile: None,
        use_reference_core_sandbox: true,
        allow_unsigned_bypass: false,
        now_epoch: Some(2000),
    })
    .unwrap();
    mgr.load_plugin(LoadPluginRequest {
        profile: opt_in,
        manifest_json: src_b.as_bytes(),
        wasm_bytes: &wasm_b,
        signature: None,
        lockfile: None,
        use_reference_core_sandbox: true,
        allow_unsigned_bypass: false,
        now_epoch: Some(2001),
    })
    .unwrap();
    assert_eq!(
        mgr.active_plugin_ids(),
        vec!["org.acme.alpha", "org.acme.beta"]
    );

    // Invoke alpha succeeds BEFORE revocation.
    assert_eq!(
        mgr.invoke_loaded(&m_a.id, b"seed", Some(2002))
            .unwrap()
            .return_code,
        0
    );

    // Apply revocation list v1 (seq 2) revoking org.acme.alpha + High advisory blocking org.acme.gamma.
    let rev_list = PluginRevocationListV1 {
        schema: PLUGIN_REVOCATION_SCHEMA_V1.to_string(),
        sequence: 2,
        updated_epoch: 2005,
        entries: vec![PluginRevocationEntry {
            plugin_id: "org.acme.alpha".to_string(),
            revoked_versions: ">=1.0.0".to_string(),
            reason: RevocationReason::SecretExfiltration,
            advisory_id: Some("NXSA-2026-0099".to_string()),
            revoked_epoch: 2005,
        }],
        revoked_digests: vec![RevokedDigestEntry {
            wasm_sha256: m_b.wasm_sha256.clone(),
            reason: "NXSA-2026-0101: revoked digest supply-chain test".to_string(),
            severity: "critical".to_string(),
        }],
        revoked_publishers: vec![],
    };
    let adv_json = r#"[{
      "schema": "nexa.registry.advisory/v1",
      "advisory_id": "NXSA-2026-0100",
      "cve_id": "CVE-2026-99999",
      "package": "org.acme.gamma",
      "registry": "local",
      "affected_versions": "<=2.0.0",
      "patched_versions": [">2.0.0"],
      "severity": "high",
      "summary": "capability escape vulnerability",
      "published_epoch": 2004,
      "withdrawn": false,
      "references": ["https://example.invalid/adv/100"]
    }]"#;
    let advisories = parse_advisory_feed(adv_json).unwrap();

    // Round-trip JSON verification of revocation list.
    let rev_parsed = PluginRevocationListV1::parse_json(rev_list.to_json().as_bytes()).unwrap();
    assert_eq!(rev_parsed, rev_list);

    // Mid-session revocation IMMEDIATELY tears down alpha (via entries) AND beta (via `revoked_digests`!)
    let torn_down = mgr
        .apply_revocation_update(&rev_list, &advisories, Some(2006))
        .unwrap();
    assert_eq!(torn_down, vec!["org.acme.alpha", "org.acme.beta"]);
    assert!(mgr.active_plugin_ids().is_empty());

    // Subsequent invocation of alpha fails closed with E0846 PLG_NOT_LOADED / PLG_REVOKED.
    assert_eq!(
        mgr.invoke_loaded(&m_a.id, b"seed", Some(2007))
            .unwrap_err()
            .code,
        "E0846"
    );
    // Re-loading beta (whose digest is in `revoked_digests`) immediately fails closed with E0846 PLG_REVOKED!
    let e_beta = mgr
        .load_plugin(LoadPluginRequest {
            profile: opt_in,
            manifest_json: src_b.as_bytes(),
            wasm_bytes: &wasm_b,
            signature: None,
            lockfile: None,
            use_reference_core_sandbox: true,
            allow_unsigned_bypass: true,
            now_epoch: Some(2007),
        })
        .unwrap_err();
    assert_eq!(e_beta.code, "E0846");
    assert_eq!(e_beta.plugin_code, "PLG_REVOKED");
    // Re-loading alpha fails closed with E0846 PLG_REVOKED (even if allow_unsigned_bypass=true!).
    let e_rev = mgr
        .load_plugin(LoadPluginRequest {
            profile: opt_in,
            manifest_json: src_a.as_bytes(),
            wasm_bytes: &wasm_a,
            signature: None,
            lockfile: None,
            use_reference_core_sandbox: true,
            allow_unsigned_bypass: true,
            now_epoch: Some(2008),
        })
        .unwrap_err();
    assert_eq!(e_rev.code, "E0846");
    assert_eq!(e_rev.plugin_code, "PLG_REVOKED");

    // Loading gamma fails closed due to High advisory EVEN WITH `allow_unsigned_bypass: true`!
    let e_adv = mgr
        .load_plugin(LoadPluginRequest {
            profile: opt_in,
            manifest_json: src_c.as_bytes(),
            wasm_bytes: &wasm_a,
            signature: None,
            lockfile: None,
            use_reference_core_sandbox: true,
            allow_unsigned_bypass: true,
            now_epoch: Some(2009),
        })
        .unwrap_err();
    assert_eq!(e_adv.code, "E0846");
    assert_eq!(e_adv.plugin_code, "PLG_REVOKED");
    assert!(e_adv.message.contains("NXSA-2026-0100"));

    // Revocation list sequence rollback (seq 1 < last_seen 2) fails closed -> E0846 PLG_REVOCATION_ROLLBACK.
    let rolled_back = PluginRevocationListV1 {
        schema: PLUGIN_REVOCATION_SCHEMA_V1.to_string(),
        sequence: 1,
        updated_epoch: 2010,
        entries: vec![],
        revoked_digests: vec![],
        revoked_publishers: vec![],
    };
    let e_rb = mgr
        .apply_revocation_update(&rolled_back, &[], Some(2010))
        .unwrap_err();
    assert_eq!(e_rb.code, "E0846");
    assert_eq!(e_rb.plugin_code, "PLG_REVOCATION_ROLLBACK");

    // Advisory severity guard unit check.
    assert!(PluginRevocationSet::is_critical_or_high_advisory(
        &RevocationVerdict {
            source: "nexa.registry.advisory/v1",
            reason: "high".to_string(),
            advisory_id: Some("NXSA-1".to_string()),
            severity: Some(AdvisorySeverity::High),
        }
    ));
}

#[test]
fn audit_jsonl_is_canonical_append_only_and_redacts_secrets_and_honest_wasmtime_refusal() {
    let tmp = TempDir::new("audit");
    let wasm = sample_wasm();
    let (src, m) = make_tooling_manifest("org.acme.audited", "0.1.0", &wasm);
    let mut store = PluginTrustStoreV1::empty();
    store.add_first_party_id(&m.id);

    let mut mgr = PluginSessionManager::new(tmp.path(), store);

    // Requesting Wasmtime/WASI 0.3 execution (`use_reference_core_sandbox: false`) MUST fail
    // honestly with E0846 PLG_ENGINE_UNAVAILABLE and record `plugin_blocked` in audit!
    let e = mgr
        .load_plugin(LoadPluginRequest {
            profile: RuntimeProfile::OptionalHostProfile {
                plugins_enabled: true,
            },
            manifest_json: src.as_bytes(),
            wasm_bytes: &wasm,
            signature: None,
            lockfile: None,
            use_reference_core_sandbox: false,
            allow_unsigned_bypass: false,
            now_epoch: Some(3000),
        })
        .unwrap_err();
    assert_eq!(e.code, "E0846");
    assert_eq!(e.plugin_code, "PLG_ENGINE_UNAVAILABLE");

    // Load in reference sandbox, invoke, attempt secret leak diagnostic, then unload.
    mgr.load_plugin(LoadPluginRequest {
        profile: RuntimeProfile::OptionalHostProfile {
            plugins_enabled: true,
        },
        manifest_json: src.as_bytes(),
        wasm_bytes: &wasm,
        signature: None,
        lockfile: None,
        use_reference_core_sandbox: true,
        allow_unsigned_bypass: false,
        now_epoch: Some(3001),
    })
    .unwrap();
    let _ = mgr.invoke_loaded(&m.id, b"seed", Some(3002)).unwrap();
    assert!(mgr.unload_plugin(&m.id, Some(3003)));

    // Explicitly verify secret redaction in PluginAuditEvent.
    let mut log = PluginAuditLog::open(tmp.path());
    log.record(PluginAuditEvent::new(
        3004,
        "org.acme.audited",
        "0.1.0",
        "tooling",
        &m.wasm_sha256,
        "permission_denied",
        "AWS_SECRET_ACCESS_KEY",
        vec!["env".to_string()],
        "denied",
        LimitsObserved::default(),
        Some("E0844"),
        Some("PLG_SECRET_BLOCKED"),
        Some("leaked TOKEN=ghp_secret123 in AWS_SECRET_ACCESS_KEY"),
    ))
    .unwrap();

    let raw = fs::read_to_string(tmp.path().join(PLUGIN_AUDIT_REL_PATH)).unwrap();
    assert!(
        !raw.contains("ghp_secret123"),
        "secret leaked into audit log: {raw}"
    );
    assert!(
        !raw.contains("AWS_SECRET_ACCESS_KEY"),
        "secret env name leaked into audit log: {raw}"
    );
    assert!(raw.contains("[REDACTED]"));
    assert!(raw.contains("\"schema\":\"nexa.plugin.audit/v1\""));

    let summary = summarize_plugin_audit_log(tmp.path()).unwrap();
    assert!(summary.audit_log_present);
    assert!(summary.event_count >= 5);
    assert!(summary.counts_by_action.contains_key("plugin_blocked"));
    assert!(summary.counts_by_action.contains_key("plugin_load"));
    assert!(summary.counts_by_action.contains_key("plugin_invoke"));
    assert!(summary.counts_by_action.contains_key("plugin_unload"));
    assert!(summary.counts_by_action.contains_key("permission_denied"));
    assert!(
        summary
            .to_json()
            .contains("\"schema\":\"nexa.plugin.audit.summary/v1\"")
    );
}
