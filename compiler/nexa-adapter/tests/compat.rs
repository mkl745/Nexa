//! Integration tests for Phase 11E W8 adapter compatibility & Compatibility Registry v1
//! (`COMPATIBILITY_STRATEGY.md §5, §6.3, §6.5`).

use std::path::Path;

use nexa_adapter::Registry;
use nexa_adapter::compat::{
    ADAPTER_COMPAT_SCHEMA_V1, AdapterCompatQuery, COMPAT_REGISTRY_SCHEMA_V1, E0848, SemVer,
    SemVerRange, W0802, build_compat_registry_v1, check_manifest_compat, check_registry_compat,
};

#[test]
fn real_repo_adapters_preserve_honest_verification_tiers() {
    let adapters_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../adapters");
    let query = AdapterCompatQuery {
        target_nexa: "0.1.0".to_string(),
        framework_version: None,
        require_verified: false,
    };
    let report = check_registry_compat(&adapters_dir, &query).expect("check adapters");
    assert_eq!(report.schema, ADAPTER_COMPAT_SCHEMA_V1);
    assert!(report.all_compatible);

    let c_abi = report
        .entries
        .iter()
        .find(|e| e.id == "c-abi")
        .expect("c-abi");
    assert!(c_abi.verified_compatible);
    assert_eq!(c_abi.verification.as_str(), "verified");

    let py = report
        .entries
        .iter()
        .find(|e| e.id == "python-embedded")
        .expect("python-embedded");
    assert!(py.version_compatible);
    // Honesty invariant: experimental adapter MUST NEVER be reported as verified-compatible!
    assert!(!py.verified_compatible);
    assert_eq!(py.verification.as_str(), "experimental");
    assert!(py.warnings.iter().any(|w| w.code == W0802));

    let jni = report
        .entries
        .iter()
        .find(|e| e.id == "android-jni")
        .expect("android-jni");
    assert!(!jni.verified_compatible);
    assert_eq!(jni.verification.as_str(), "designed");
    assert!(!jni.unsupported_apis.is_empty());
}

#[test]
fn require_verified_rejects_experimental_and_designed_and_out_of_range_fails_e0848() {
    let adapters_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../adapters");

    // `--require-verified` MUST fail (E0848) on python-embedded (experimental) and designed adapters.
    let strict = AdapterCompatQuery {
        target_nexa: "0.1.0".to_string(),
        framework_version: None,
        require_verified: true,
    };
    let report = check_registry_compat(&adapters_dir, &strict).expect("strict compat");
    assert!(!report.all_compatible);
    let py = report
        .entries
        .iter()
        .find(|e| e.id == "python-embedded")
        .unwrap();
    assert!(!py.verified_compatible);
    assert!(py.errors.iter().any(|e| e.code == E0848));

    // Out-of-range Nexa version `0.2.0` against `>=0.1, <0.2` -> E0848!
    let oob = AdapterCompatQuery {
        target_nexa: "0.2.0".to_string(),
        framework_version: None,
        require_verified: false,
    };
    let oob_report = check_registry_compat(&adapters_dir, &oob).expect("oob compat");
    assert!(!oob_report.all_compatible);
    let c_abi = oob_report.entries.iter().find(|e| e.id == "c-abi").unwrap();
    assert!(!c_abi.nexa_range_ok);
    assert!(c_abi.errors.iter().any(|e| e.code == E0848));
}

#[test]
fn semver_range_w0802_and_compat_registry_v1_json() {
    let r = SemVerRange::parse(">=0.1, <0.2").expect("parse range");
    assert!(r.matches(&SemVer::parse("0.1.0").unwrap()));
    assert!(r.matches(&SemVer::parse("0.1.9").unwrap()));
    assert!(!r.matches(&SemVer::parse("0.2.0").unwrap()));
    assert!(r.is_near_upper_bound(&SemVer::parse("0.1.9").unwrap()));
    assert!(!r.is_near_upper_bound(&SemVer::parse("0.1.2").unwrap()));

    let adapters_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../adapters");
    let reg = Registry::load_dir(&adapters_dir).expect("load registry");
    let compat_reg = build_compat_registry_v1(&reg, 1_798_134_400);
    assert_eq!(compat_reg.schema, COMPAT_REGISTRY_SCHEMA_V1);
    let json = compat_reg.to_json();
    assert!(json.contains("\"schema\":\"nexa.compat.registry/v1\""));
    assert!(json.contains("\"id\":\"c-abi\""));
    assert!(json.contains("\"verification\":\"verified\""));
    assert!(json.contains("\"verification\":\"experimental\""));

    // Framework SemVer check on python-embedded (`>=3.8, <3.14`)
    let py_manifest = reg
        .manifests()
        .iter()
        .find(|m| m.id == "python-embedded")
        .unwrap();
    let ok_py = check_manifest_compat(
        py_manifest,
        &AdapterCompatQuery {
            target_nexa: "0.1.0".to_string(),
            framework_version: Some("3.12.4".to_string()),
            require_verified: false,
        },
    );
    assert_eq!(ok_py.framework_range_ok, Some(true));
    let bad_py = check_manifest_compat(
        py_manifest,
        &AdapterCompatQuery {
            target_nexa: "0.1.0".to_string(),
            framework_version: Some("3.15.0".to_string()),
            require_verified: false,
        },
    );
    assert_eq!(bad_py.framework_range_ok, Some(false));
    assert!(bad_py.errors.iter().any(|e| e.code == E0848));
}

#[test]
fn w0802_near_upper_bound_and_adr0007_boundary_checks() {
    let adapters_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../adapters");

    // Near upper bound `0.1.9` against `>=0.1, <0.2` emits `W0802` even for verified `c-abi`.
    let near = check_registry_compat(
        &adapters_dir,
        &AdapterCompatQuery {
            target_nexa: "0.1.9".to_string(),
            framework_version: None,
            require_verified: false,
        },
    )
    .expect("near bound check");
    let c_abi = near.entries.iter().find(|e| e.id == "c-abi").unwrap();
    assert!(c_abi.verified_compatible);
    assert!(c_abi.warnings.iter().any(|w| w.code == W0802));

    // ADR-0007 check 1: WasmComponent adapter with `sandboxed = false` MUST fail with E0848!
    let reg = Registry::load_dir(&adapters_dir).expect("load registry");
    let mut bad_wasm = reg.manifests()[0].clone();
    bad_wasm.id = "unsandboxed-wasm".to_string();
    bad_wasm.strategy = nexa_adapter::Strategy::WasmComponent;
    bad_wasm.sandboxed = false;
    let rep_wasm = check_manifest_compat(
        &bad_wasm,
        &AdapterCompatQuery {
            target_nexa: "0.1.0".to_string(),
            framework_version: None,
            require_verified: false,
        },
    );
    assert!(!rep_wasm.version_compatible);
    assert!(rep_wasm.errors.iter().any(|e| e.code == E0848));

    // ADR-0007 check 2: RuntimeBridge adapter without explicit `boundary` MUST fail with E0848!
    let mut bad_bridge = reg.manifests()[0].clone();
    bad_bridge.id = "unbounded-bridge".to_string();
    bad_bridge.strategy = nexa_adapter::Strategy::RuntimeBridge;
    bad_bridge.boundary = None;
    let rep_bridge = check_manifest_compat(
        &bad_bridge,
        &AdapterCompatQuery {
            target_nexa: "0.1.0".to_string(),
            framework_version: None,
            require_verified: false,
        },
    );
    assert!(!rep_bridge.version_compatible);
    assert!(rep_bridge.errors.iter().any(|e| e.code == E0848));
}
