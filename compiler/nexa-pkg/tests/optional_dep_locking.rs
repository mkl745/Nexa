//! PD-13 (`OQ-PKG-02` resolved 2026-12-26): universal optional-dependency
//! locking — `nexa.lock` records **all** optional dependencies, so the
//! lockfile is invariant across feature selection (Cargo model).
//!
//! Before PD-13 the solver gated optional dependencies on the dependency
//! edge's own `features = [...]` list (root seeding) and on the active feature
//! set (transitive propagation), so an *activated* optional dependency was
//! absent from `nexa.lock` entirely: `--locked --offline` therefore did not
//! pin it, and the lockfile silently described only part of the declared
//! graph. These tests are the fail-before/pass-after evidence for the fix:
//! every assertion below fails on the pre-PD-13 solver.
//!
//! Coverage:
//! 1. solver level — a root optional dependency is resolved with no edge
//!    features and no active features;
//! 2. solver level — a *transitive* optional dependency is resolved even when
//!    its activating feature is inactive;
//! 3. end to end (`resolve_project`) — the locked package set and the
//!    serialized lockfile bytes are identical with and without the feature,
//!    and `--locked` accepts the toggle without an `E0816` drift error.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::PathBuf;

use nexa_pkg::conformance::LocalRegistryHarness;
use nexa_pkg::lockfile_v2::{ResolveProjectOptions, resolve_project};
use nexa_pkg::{
    CandidateDep, CandidateVersion, SolverOptions, SourceOrigin, VersionReq, solve_pubgrub,
};

// ---------------------------------------------------------------- helpers ---

fn req(text: &str) -> VersionReq {
    VersionReq::parse(text).expect("valid version requirement")
}

fn dep(name: &str, req_text: &str, optional: bool, edge_features: &[&str]) -> CandidateDep {
    CandidateDep {
        key: name.to_string(),
        package: name.to_string(),
        req: req(req_text),
        req_text: req_text.to_string(),
        cfg: None,
        target_cfg: None,
        optional,
        path_origin: None,
        git_origin: None,
        requested_features: edge_features.iter().map(|s| (*s).to_string()).collect(),
        default_features: true,
    }
}

fn cand(name: &str, version: &str, deps: Vec<CandidateDep>) -> CandidateVersion {
    CandidateVersion {
        name: name.to_string(),
        version: nexa_pkg::semver::Version::parse(version).expect("valid version"),
        origin: SourceOrigin::Registry {
            alias: "mirror-local".to_string(),
            url: "file:///tmp/mirror".to_string(),
        },
        license: Some("MIT".to_string()),
        features: BTreeMap::from([("default".to_string(), vec![])]),
        dependencies: deps,
        yanked: false,
        yanked_reason: None,
        published_epoch: 1_700_000_000,
        deprecated_message: None,
        archive_sha256: Some("0".repeat(64)),
        archive_size_bytes: 128,
        permissions: (Vec::new(), Vec::new(), Vec::new()),
        sigstore_sha256: None,
    }
}

fn names(res: &nexa_pkg::ResolutionResult) -> Vec<String> {
    let mut out: Vec<String> = res
        .packages
        .iter()
        .map(|p| format!("{}@{}", p.name, p.version))
        .collect();
    out.sort();
    out
}

// ------------------------------------------------------- 1. root optional ---

#[test]
fn root_optional_dependency_is_resolved_without_edge_features_or_active_features() {
    let mut cands: BTreeMap<String, Vec<CandidateVersion>> = BTreeMap::new();
    cands.insert("optdep".into(), vec![cand("optdep", "1.0.0", vec![])]);
    // `optional = true`, NO `features = [...]` on the edge, and no active
    // feature set: PD-13 requires it in the lock regardless.
    let root = vec![dep("optdep", "^1.0.0", true, &[])];

    let res = solve_pubgrub(
        "app",
        &root,
        &cands,
        &BTreeMap::new(),
        &SolverOptions::default(),
    )
    .expect("universal locking resolves the optional dependency");

    assert_eq!(
        names(&res),
        vec!["optdep@1.0.0".to_string()],
        "PD-13: an optional dependency must be locked even when no feature activates it"
    );
}

/// Control: the same graph with the dependency marked *non-optional* resolves
/// identically — the lock must not depend on the feature gate at all.
#[test]
fn optional_and_required_dependency_lock_identically() {
    let mut cands: BTreeMap<String, Vec<CandidateVersion>> = BTreeMap::new();
    cands.insert("optdep".into(), vec![cand("optdep", "1.2.3", vec![])]);
    let optional = solve_pubgrub(
        "app",
        &[dep("optdep", "^1.0.0", true, &[])],
        &cands,
        &BTreeMap::new(),
        &SolverOptions::default(),
    )
    .expect("optional resolution");
    let required = solve_pubgrub(
        "app",
        &[dep("optdep", "^1.0.0", false, &[])],
        &cands,
        &BTreeMap::new(),
        &SolverOptions::default(),
    )
    .expect("required resolution");
    assert_eq!(names(&optional), names(&required));
}

// ------------------------------------------------ 2. transitive optional ---

#[test]
fn transitive_optional_dependency_is_resolved_even_when_its_feature_is_inactive() {
    let mut cands: BTreeMap<String, Vec<CandidateVersion>> = BTreeMap::new();
    // `lib` depends optionally on `deep`; nothing activates `deep`.
    cands.insert(
        "lib".into(),
        vec![cand("lib", "1.0.0", vec![dep("deep", "^2.0.0", true, &[])])],
    );
    cands.insert("deep".into(), vec![cand("deep", "2.1.0", vec![])]);

    let res = solve_pubgrub(
        "app",
        &[dep("lib", "^1.0.0", false, &[])],
        &cands,
        &BTreeMap::new(),
        &SolverOptions::default(),
    )
    .expect("transitive universal locking resolves");

    assert_eq!(
        names(&res),
        vec!["deep@2.1.0".to_string(), "lib@1.0.0".to_string()],
        "PD-13: a transitive optional dependency must be locked even when its \
         activating feature is inactive"
    );
}

// ------------------------------------------ 3. feature-invariant lockfile ---

struct Workspace {
    root: PathBuf,
    harness: LocalRegistryHarness,
}

impl Workspace {
    fn new(tag: &str) -> Self {
        let root = std::env::temp_dir().join(format!("nexa_pd13_{tag}_{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let ws = root.join("ws");
        fs::create_dir_all(&ws).expect("workspace dir");
        let harness = LocalRegistryHarness::new(root.join("mirror"));
        Self { root, harness }
    }

    fn path(&self) -> PathBuf {
        self.root.join("ws")
    }

    fn options(&self, features: &[&str]) -> ResolveProjectOptions {
        let mut root_features = BTreeSet::new();
        for f in features {
            root_features.insert((*f).to_string());
        }
        ResolveProjectOptions {
            offline: true,
            now_epoch: self.harness.generated_epoch + 10,
            trust_policy: self.harness.trust_policy(self.harness.generated_epoch + 10),
            root_features,
            ..ResolveProjectOptions::default()
        }
    }
}

impl Drop for Workspace {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn write_optional_dep_workspace(ws: &Workspace) -> PathBuf {
    ws.harness
        .populate_valid_mirror(
            "optdep",
            "1.0.0",
            &[(
                "nexa.toml",
                b"[package]\nname = \"optdep\"\nversion = \"1.0.0\"\n",
            )],
            false,
            &[],
        )
        .expect("populate mirror");
    let dir = ws.path();
    let manifest = format!(
        "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2027\"\n\n\
         [registries]\nlocal = \"{}\"\n\n\
         [features]\nextra = [\"dep:optdep\"]\n\n\
         [dependencies]\noptdep = {{ registry = \"local\", version = \"^1.0.0\", optional = true }}\n",
        ws.harness.file_url()
    );
    fs::write(dir.join("nexa.toml"), manifest).expect("write manifest");
    dir
}

#[test]
fn lockfile_is_invariant_across_feature_selection_and_locked_accepts_toggle() {
    let ws = Workspace::new("invariance");
    let dir = write_optional_dep_workspace(&ws);

    // Lock without any feature.
    let without = resolve_project(&dir, &ws.options(&[])).expect("resolve without features");
    let names_without: Vec<String> = {
        let mut v: Vec<String> = without
            .lockfile_v2
            .packages
            .iter()
            .map(|p| p.name.clone())
            .collect();
        v.sort();
        v
    };
    assert_eq!(
        names_without,
        vec!["app".to_string(), "optdep".to_string()],
        "PD-13: the optional dependency must be recorded in nexa.lock"
    );
    fs::write(dir.join("nexa.lock"), without.lockfile_v2.to_toml()).expect("write lock");

    // Re-resolve with the activating feature: identical bytes, no drift.
    let mut with_opts = ws.options(&["extra"]);
    with_opts.locked = true;
    let with = resolve_project(&dir, &with_opts)
        .expect("--locked must accept a feature toggle (no E0816 drift)");
    assert!(
        !with.lockfile_changed,
        "PD-13: enabling a feature must not change nexa.lock"
    );
    assert_eq!(
        without.lockfile_v2.to_toml(),
        with.lockfile_v2.to_toml(),
        "PD-13: nexa.lock bytes must be identical across feature selection"
    );

    // And the reverse direction: locked resolve without features, too.
    let mut none_opts = ws.options(&[]);
    none_opts.locked = true;
    let again = resolve_project(&dir, &none_opts).expect("--locked resolve without features");
    assert_eq!(without.lockfile_v2.to_toml(), again.lockfile_v2.to_toml());
}
