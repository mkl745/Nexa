//! The repository's own adapter manifests must validate and verify.
//!
//! This is the gate that stops a manifest from claiming support without
//! evidence: `--verify` semantics are exercised as a library call.

use std::path::PathBuf;

fn adapters_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("adapters")
}

#[test]
fn all_repository_manifests_validate_and_verify() {
    let dir = adapters_dir();
    let registry = nexa_adapter::Registry::load_dir(&dir).expect("registry loads");
    assert!(
        registry.manifests().len() >= 7,
        "expected the seven Phase 07 adapters, found {}",
        registry.manifests().len()
    );
    for m in registry.manifests() {
        assert!(
            m.errors().is_empty(),
            "{} has strategy errors: {:?}",
            m.id,
            m.errors()
        );
    }
    let report = registry.verify();
    let failures: Vec<&str> = report
        .lines
        .iter()
        .filter(|l| l.starts_with("FAIL"))
        .map(String::as_str)
        .collect();
    assert!(failures.is_empty(), "verification failures: {failures:#?}");
    assert!(report.warnings <= registry.manifests().len());
}

#[test]
fn every_strategy_is_represented() {
    use nexa_adapter::Strategy;
    let registry = nexa_adapter::Registry::load_dir(&adapters_dir()).unwrap();
    let strategies: Vec<Strategy> = registry.manifests().iter().map(|m| m.strategy).collect();
    for expected in [
        Strategy::Direct,
        Strategy::BindingGenerator,
        Strategy::SourceTransformer,
        Strategy::RuntimeBridge,
        Strategy::WasmComponent,
    ] {
        assert!(
            strategies.contains(&expected),
            "no manifest uses strategy {}",
            expected.as_str()
        );
    }
}

#[test]
fn verified_adapters_have_existing_reproducible_tests() {
    let registry = nexa_adapter::Registry::load_dir(&adapters_dir()).unwrap();
    for m in registry
        .manifests()
        .iter()
        .filter(|m| m.verification == nexa_adapter::Verification::Verified)
    {
        assert!(
            m.tests.iter().any(|t| t.verified),
            "{} is verified without a verified test",
            m.id
        );
        for t in m.tests.iter().filter(|t| t.verified) {
            assert!(
                m.root.join(&t.path).exists(),
                "{}: test path {} does not exist",
                m.id,
                t.path
            );
        }
    }
}

#[test]
fn no_conflicting_claims_and_matrix_renders() {
    let registry = nexa_adapter::Registry::load_dir(&adapters_dir()).unwrap();
    assert!(
        registry.conflicts().is_empty(),
        "{:?}",
        registry.conflicts()
    );
    let matrix = registry.language_support_matrix();
    assert!(matrix.starts_with("| Adapter |"));
    assert_eq!(matrix.lines().count(), registry.manifests().len() + 2);
}

#[test]
fn manifests_never_claim_regex_transformation() {
    let registry = nexa_adapter::Registry::load_dir(&adapters_dir()).unwrap();
    for m in registry.manifests() {
        if m.strategy == nexa_adapter::Strategy::SourceTransformer {
            let parser = m.parser.as_deref().unwrap_or("");
            assert!(
                !parser.to_lowercase().contains("regex"),
                "{} claims a regex parser",
                m.id
            );
        }
    }
}
