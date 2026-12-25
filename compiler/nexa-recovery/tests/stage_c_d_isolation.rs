//! Stage C (Failure Isolation) & Stage D (`nexa.nacr.build_state/v1`, CAS & release isolation)
//! integration and negative tests.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use nexa_ast::Surface;
use nexa_build::{
    BUILD_STATE_SCHEMA_V1, BuildState, BuildStateReport, DiagnosticSummary, GuardedCas,
    assert_release_eligible, clean_partial_dir, read_partial_manifest, write_partial_manifest,
};
use nexa_recovery::{
    IsolationStatus, PackageUnitSpec, SourceFileSpec, extract_previewable_component_source,
    isolate_package_dag, isolate_source_files, isolate_ui_components,
};

static NEXT_DIR: AtomicU64 = AtomicU64::new(1);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(tag: &str) -> Self {
        let id = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "nexa_recovery_cd_{tag}_{}_{id}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("create temp dir");
        Self {
            path: path.canonicalize().expect("canonicalize temp dir"),
        }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

#[test]
fn stage_c_package_dag_isolates_broken_package_preserves_dependents_and_completes_independents() {
    let pkgs = vec![
        // Independent healthy package!
        PackageUnitSpec::new(
            "math_lib",
            vec![],
            vec![SourceFileSpec::new(
                "src/lib.nx",
                "pub fn add(a: I32, b: I32) -> I32 {\n    a + b\n}\n",
                Surface::Mixed,
            )],
        ),
        // Broken package (missing closing brace)!
        PackageUnitSpec::new(
            "broken_lib",
            vec![],
            vec![SourceFileSpec::new(
                "src/lib.nx",
                "pub fn broken() -> I32 {\n    1 + 2\n",
                Surface::Mixed,
            )],
        ),
        // Dependent package on broken_lib -> MUST be skipped_due_to, NEVER COMPLETE!
        PackageUnitSpec::new(
            "consumer_app",
            vec!["broken_lib".to_string()],
            vec![SourceFileSpec::new(
                "src/main.nx",
                "fn main() -> I32 {\n    0\n}\n",
                Surface::Mixed,
            )],
        ),
    ];

    let report = isolate_package_dag(&pkgs, "check --keep-going");
    assert_eq!(report.build_state.schema, BUILD_STATE_SCHEMA_V1);
    assert_eq!(report.build_state.build_state, BuildState::Degraded);
    assert!(!report.build_state.release_eligible);
    assert!(report.build_state.provenance_incomplete);

    let math = report
        .outcomes
        .iter()
        .find(|o| o.name == "math_lib")
        .unwrap();
    assert_eq!(math.status, IsolationStatus::Complete);

    let broken = report
        .outcomes
        .iter()
        .find(|o| o.name == "broken_lib")
        .unwrap();
    assert_eq!(broken.status, IsolationStatus::Failed);
    assert!(
        !broken.diagnostics.is_empty(),
        "failed package diagnostics must never be suppressed"
    );

    let consumer = report
        .outcomes
        .iter()
        .find(|o| o.name == "consumer_app")
        .unwrap();
    assert_eq!(
        consumer.status,
        IsolationStatus::SkippedDueToFailedDependency
    );
    assert_eq!(consumer.skipped_due_to, vec!["broken_lib".to_string()]);
    assert_eq!(
        report.build_state.skipped_due_to.get("consumer_app"),
        Some(&vec!["broken_lib".to_string()])
    );

    // Stage D anti-misrepresentation: cannot release, cannot write prod CAS, writes `.nexa/partial/`.
    let dir = TempDir::new("pkg_stage_d");
    let cas_root = dir.path().join("prod_cas");
    assert!(assert_release_eligible(&report.build_state).is_err());
    let gcas = GuardedCas::at(cas_root.clone(), report.build_state.build_state);
    assert!(gcas.store_production_artifact(b"bad-artifact").is_err());
    assert!(!cas_root.exists());
    let manifest = write_partial_manifest(dir.path(), &report.build_state).unwrap();
    assert!(manifest.is_file());
    let loaded = read_partial_manifest(dir.path()).unwrap().unwrap();
    assert_eq!(loaded.build_state, BuildState::Degraded);
    assert!(!loaded.release_eligible);
    assert!(clean_partial_dir(dir.path()).unwrap());
}

#[test]
fn stage_c_module_keep_going_isolates_failed_module_and_blocks_false_soundness_on_dependents() {
    let files = vec![
        SourceFileSpec::new(
            "good.nx",
            "pub fn double(x: I32) -> I32 {\n    x * 2\n}\n",
            Surface::Mixed,
        ),
        SourceFileSpec::new(
            "broken.nx",
            "pub fn bad() -> I32 {\n    let x: I64 = true\n    x\n}\n",
            Surface::Mixed,
        ),
        SourceFileSpec::new(
            "dependent.nx",
            "use broken::bad\npub fn caller() -> I32 {\n    bad()\n}\n",
            Surface::Mixed,
        ),
    ];

    let report = isolate_source_files(&files, "check --keep-going");
    assert_eq!(report.build_state.build_state, BuildState::Degraded);
    assert!(!report.build_state.release_eligible);

    let good = report
        .outcomes
        .iter()
        .find(|o| o.rel_path == "good.nx")
        .unwrap();
    assert_eq!(good.status, IsolationStatus::Complete);

    let broken = report
        .outcomes
        .iter()
        .find(|o| o.rel_path == "broken.nx")
        .unwrap();
    assert_eq!(broken.status, IsolationStatus::Failed);
    assert!(
        !broken.diagnostics.is_empty(),
        "broken module diagnostics must be preserved verbatim"
    );

    let dep = report
        .outcomes
        .iter()
        .find(|o| o.rel_path == "dependent.nx")
        .unwrap();
    assert_eq!(dep.status, IsolationStatus::SkippedDueToFailedDependency);
    assert_eq!(dep.skipped_due_to, vec!["broken.nx".to_string()]);
}

#[test]
fn stage_c_ui_component_isolation_allows_partial_preview_of_unaffected_component() {
    // File has:
    // - HealthyBadge: completely valid & independent
    // - BrokenCard: broken semantic type mismatch (`E0201`)
    // - DependentPage: calls BrokenCard (MUST be skipped_due_to = ["BrokenCard"], NOT previewable!)
    let ui_src = r#"
pub component HealthyBadge(label: borrow str) {
    view {
        Text(text: label)
    }
}

pub component BrokenCard(count: I32) {
    let bad: I64 = true
    view {
        Text(text: "broken")
    }
}

pub component DependentPage() {
    view {
        BrokenCard(count: 1)
    }
}
"#;

    let report = isolate_ui_components("src/ui.nx", ui_src, Surface::Mixed, None);
    assert_eq!(report.build_state.build_state, BuildState::PreviewOnly);
    assert!(!report.build_state.release_eligible);
    assert!(report.build_state.provenance_incomplete);
    assert_eq!(
        report.build_state.preview_badge.as_deref(),
        Some("STATIC ANALYSIS")
    );
    assert!(report.root_preview_usable);

    let badge = report
        .outcomes
        .iter()
        .find(|o| o.component == "HealthyBadge")
        .unwrap();
    assert_eq!(badge.status, IsolationStatus::Complete);
    assert!(badge.previewable);

    let broken = report
        .outcomes
        .iter()
        .find(|o| o.component == "BrokenCard")
        .unwrap();
    assert_eq!(broken.status, IsolationStatus::Failed);
    assert!(!broken.previewable);
    assert!(
        !broken.diagnostics.is_empty(),
        "BrokenCard diagnostics must be preserved"
    );

    let dep_page = report
        .outcomes
        .iter()
        .find(|o| o.component == "DependentPage")
        .unwrap();
    assert_eq!(
        dep_page.status,
        IsolationStatus::SkippedDueToFailedDependency
    );
    assert!(!dep_page.previewable);
    assert_eq!(dep_page.skipped_due_to, vec!["BrokenCard".to_string()]);

    // Isolated extracted source for HealthyBadge parses and typechecks with ZERO errors!
    let isolated_badge_src =
        extract_previewable_component_source(ui_src, Surface::Mixed, &report, "HealthyBadge")
            .expect("HealthyBadge source extracted");
    assert!(isolated_badge_src.contains("component HealthyBadge"));
    assert!(!isolated_badge_src.contains("BrokenCard"));
    assert!(!isolated_badge_src.contains("DependentPage"));
    let recheck = isolate_ui_components(
        "src/ui.nx",
        &isolated_badge_src,
        Surface::Mixed,
        Some("HealthyBadge"),
    );
    assert_eq!(recheck.build_state.build_state, BuildState::Complete);
    assert!(recheck.build_state.release_eligible);
}

#[test]
fn stage_c_root_component_broken_returns_failed_not_preview_only() {
    let ui_src = r#"
pub component BrokenRoot() {
    let x: I64 = true
    view {
        Text(text: "broken")
    }
}
pub component UnusedHealthy() {
    view {
        Text(text: "ok")
    }
}
"#;
    let report = isolate_ui_components("src/root.nx", ui_src, Surface::Mixed, Some("BrokenRoot"));
    assert!(!report.root_preview_usable);
    assert_eq!(report.build_state.build_state, BuildState::Failed);
    assert!(!report.build_state.release_eligible);
    assert_eq!(report.build_state.build_state.build_exit_code(), 1);
    assert!(
        report.build_state.skipped_due_to.is_empty() || !report.outcomes[0].diagnostics.is_empty()
    );
    let _ = BTreeMap::<String, Vec<String>>::new();
    let _ = BuildStateReport::new(
        "preview",
        BuildState::Failed,
        true,
        DiagnosticSummary::default(),
        vec![],
        vec![],
        BTreeMap::new(),
        None,
    );
}
