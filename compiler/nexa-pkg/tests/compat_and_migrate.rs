//! Integration & adversarial tests for Phase 11E Workstream 8:
//! `nexa compat check`, `nexa.compat.manifest/v1`, `nexa.compat.check/v1`,
//! `nexa migrate --check|--dry-run|--apply`, byte-exact rollback, comment conservation,
//! and T2/T3/ADR-0034 hard-blocks (`COMPATIBILITY_STRATEGY.md §6`).

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use nexa_codegen::sha256::hex as sha256_hex;
use nexa_pkg::compat::{COMPAT_CHECK_SCHEMA_V1, COMPAT_MANIFEST_SCHEMA_V1};
use nexa_pkg::migrate::{MIGRATE_REPORT_SCHEMA_V1, rollback_migration_tx};
use nexa_pkg::{
    CompatCheckOptions, E0807, E0848, I0801, MigrateMode, MigrateOptions, W0801, W0802, W0803,
    check_project_compat, run_migrate,
};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

fn temp_dir(label: &str) -> PathBuf {
    let id = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "nexa_pkg_compat_{}_{}_{}",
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

fn write_clean_manifest(proj: &Path, name: &str, extra_pkg: &str) {
    write_file(
        proj,
        "nexa.toml",
        &format!(
            "manifest_version = 1\n[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2027\"\nlicense = \"MIT\"\n{extra_pkg}\n[targets]\nbin = \"src/main.nx\"\n[runtime]\nprofile = \"core\"\n"
        ),
    );
}

#[test]
fn compat_check_clean_project_and_honest_targets_manifest_v1() {
    let proj = temp_dir("clean_compat");
    write_clean_manifest(&proj, "clean_app", "nexa = \">=0.1.0, <0.3.0\"\n");
    write_file(
        &proj,
        "src/main.nx",
        "/// Entry point\npub fn main() -> Int {\n    return 0;\n}\n",
    );

    let opts = CompatCheckOptions::default();
    let rep = check_project_compat(&proj, &opts).expect("compat check");
    assert_eq!(rep.schema, COMPAT_CHECK_SCHEMA_V1);
    assert!(rep.is_compatible(), "diagnostics: {:?}", rep.diagnostics);
    assert!(rep.edition_compatible);
    assert!(rep.lockfile_compatible);
    assert!(rep.deps_compatible);
    assert_eq!(rep.adapters_compatible, None);
    assert!(rep.axes.surfaces_detected.contains(&"pro".to_string()));

    assert_eq!(rep.compat_manifest.schema, COMPAT_MANIFEST_SCHEMA_V1);
    assert_eq!(rep.compat_manifest.package_name, "clean_app");
    assert_eq!(rep.compat_manifest.edition, "2027");
    assert_eq!(
        rep.compat_manifest.targets_declared,
        vec!["x86_64-unknown-linux-gnu"]
    );
    assert_eq!(
        rep.compat_manifest.targets_verified,
        vec!["x86_64-unknown-linux-gnu"]
    );

    // Verify honest target tier for both `experimental` and `planned` target triples:
    // `targets_declared` includes them, `targets_verified` MUST remain empty!
    let arm_opts = CompatCheckOptions {
        target_triple: Some("aarch64-unknown-linux-gnu".to_string()),
        ..CompatCheckOptions::default()
    };
    let arm_rep = check_project_compat(&proj, &arm_opts).expect("arm compat");
    assert_eq!(arm_rep.axes.target_support_tier, "experimental");
    assert_eq!(
        arm_rep.compat_manifest.targets_declared,
        vec!["aarch64-unknown-linux-gnu"]
    );
    assert!(
        arm_rep.compat_manifest.targets_verified.is_empty(),
        "experimental target MUST NOT appear in targets_verified"
    );

    let android_opts = CompatCheckOptions {
        target_triple: Some("aarch64-linux-android".to_string()),
        ..CompatCheckOptions::default()
    };
    let android_rep = check_project_compat(&proj, &android_opts).expect("android compat");
    assert_eq!(android_rep.axes.target_support_tier, "planned");
    assert_eq!(
        android_rep.compat_manifest.targets_declared,
        vec!["aarch64-linux-android"]
    );
    assert!(
        android_rep.compat_manifest.targets_verified.is_empty(),
        "planned target MUST NOT appear in targets_verified"
    );

    let json = rep.to_json();
    assert!(json.contains("\"schema\":\"nexa.compat.check/v1\""));
    assert!(json.contains("\"schema\":\"nexa.compat.manifest/v1\""));
    let mjson = rep.compat_manifest.to_json();
    assert!(mjson.contains("\"schema\":\"nexa.compat.manifest/v1\""));

    let _ = fs::remove_dir_all(&proj);
}

#[test]
fn compat_check_reports_w0801_w0802_w0803_and_i0801() {
    let proj = temp_dir("diag_compat");
    // Declare `nexa = ">=0.1.0, <0.2.0"` so active compiler `0.1.0` vs `0.1.9` is near upper bound (`W0802`).
    write_clean_manifest(&proj, "dep_app", "nexa = \">=0.1.0, <0.2.0\"\n");
    write_file(
        &proj,
        "src/main.nx",
        concat!(
            "// nexa:surface=legacy\n",
            "#[deprecated(since = \"0.1.0\", note = \"use `greet_v2`\", replacement = \"greet_v2\")]\n",
            "pub fn old_greet() -> Int { return 1; }\n",
            "pub fn greet_v2() -> Int { return 2; }\n",
            "pub fn main() -> Int { return old_greet(); }\n",
        ),
    );
    // Legacy `nexa.lock` v1 triggers `W0803` + `I0801`.
    write_file(
        &proj,
        "nexa.lock",
        "version = 1\n\n[[package]]\nname = \"dep_app\"\nversion = \"0.1.0\"\nsource = \"path+.\"\ndigest = \"sha256:0000000000000000000000000000000000000000000000000000000000000000\"\n",
    );

    let opts = CompatCheckOptions {
        target_compiler_version: Some("0.1.9".to_string()),
        ..CompatCheckOptions::default()
    };
    let rep = check_project_compat(&proj, &opts).expect("compat check");
    assert!(
        rep.is_compatible(),
        "warnings/info must not break compatibility"
    );
    assert!(
        rep.diagnostics
            .iter()
            .any(|d| d.code == W0801 && d.replacement.as_deref() == Some("greet_v2")),
        "expected W0801 for old_greet, got {:?}",
        rep.diagnostics
    );
    assert!(
        rep.diagnostics
            .iter()
            .any(|d| d.code == I0801 && d.deterministic_fix_available),
        "expected I0801 deterministic fix available, got {:?}",
        rep.diagnostics
    );
    assert!(
        rep.diagnostics.iter().any(|d| d.code == W0802),
        "expected W0802 near upper bound, got {:?}",
        rep.diagnostics
    );
    assert!(
        rep.diagnostics
            .iter()
            .any(|d| d.code == W0803 && d.path.as_deref() == Some("src/main.nx")),
        "expected W0803 for legacy surface pragma, got {:?}",
        rep.diagnostics
    );
    assert!(
        rep.diagnostics
            .iter()
            .any(|d| d.code == W0803 && d.path.as_deref() == Some("nexa.lock")),
        "expected W0803 for legacy nexa.lock v1, got {:?}",
        rep.diagnostics
    );
    assert_eq!(rep.compat_manifest.deprecated_apis.len(), 1);
    assert_eq!(rep.compat_manifest.deprecated_apis[0].name, "old_greet");

    let _ = fs::remove_dir_all(&proj);
}

#[test]
fn compat_check_negative_cases_e0807_and_e0848() {
    let root = temp_dir("neg_compat");
    let proj = root.join("app");
    write_clean_manifest(&proj, "neg_app", "nexa = \">=0.1.0, <0.2.0\"\n");
    write_file(&proj, "src/main.nx", "pub fn main() -> Int { return 0; }\n");

    // 1. Unsupported target edition -> E0807
    let ed_bad = check_project_compat(
        &proj,
        &CompatCheckOptions {
            target_edition: Some("2028".to_string()),
            ..CompatCheckOptions::default()
        },
    )
    .expect("check ed");
    assert!(!ed_bad.is_compatible());
    assert!(ed_bad.diagnostics.iter().any(|d| d.code == E0807));

    // 2. Compiler out of range -> E0848
    let ver_bad = check_project_compat(
        &proj,
        &CompatCheckOptions {
            target_compiler_version: Some("0.9.0".to_string()),
            ..CompatCheckOptions::default()
        },
    )
    .expect("check ver");
    assert!(!ver_bad.is_compatible());
    assert!(ver_bad.diagnostics.iter().any(|d| d.code == E0848));

    // 3. Unknown target triple -> E0848
    let triple_bad = check_project_compat(
        &proj,
        &CompatCheckOptions {
            target_triple: Some("riscv64-unknown-none".to_string()),
            ..CompatCheckOptions::default()
        },
    )
    .expect("check triple");
    assert!(!triple_bad.is_compatible());
    assert!(triple_bad.diagnostics.iter().any(|d| d.code == E0848));

    // 4. Incompatible path dependency compiler range -> E0848
    let dep = root.join("bad_dep");
    write_file(
        &dep,
        "nexa.toml",
        "manifest_version = 1\n[package]\nname = \"bad_dep\"\nversion = \"0.1.0\"\nedition = \"2027\"\nnexa = \">=0.5.0, <0.6.0\"\nlicense = \"MIT\"\n[targets]\nlib = \"src/lib.nx\"\n[runtime]\nprofile = \"core\"\n",
    );
    write_file(&dep, "src/lib.nx", "pub fn x() -> Int { return 1; }\n");
    write_file(
        &proj,
        "nexa.toml",
        "manifest_version = 1\n[package]\nname = \"neg_app\"\nversion = \"0.1.0\"\nedition = \"2027\"\nlicense = \"MIT\"\n[targets]\nbin = \"src/main.nx\"\n[runtime]\nprofile = \"core\"\n[dependencies]\nbad_dep = { path = \"../bad_dep\" }\n",
    );
    let dep_bad = check_project_compat(&proj, &CompatCheckOptions::default()).expect("check dep");
    assert!(!dep_bad.is_compatible());
    assert!(!dep_bad.deps_compatible);
    assert!(dep_bad.diagnostics.iter().any(|d| d.code == E0848));

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn compat_check_real_repo_adapters_honesty() {
    let proj = temp_dir("adapter_compat");
    write_clean_manifest(&proj, "ad_app", "");
    write_file(&proj, "src/main.nx", "pub fn main() -> Int { return 0; }\n");

    let adapters_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../adapters");
    let opts = CompatCheckOptions {
        adapters_dir: Some(adapters_dir),
        ..CompatCheckOptions::default()
    };
    let rep = check_project_compat(&proj, &opts).expect("compat with adapters");
    assert_eq!(rep.adapters_compatible, Some(true));
    let ad = &rep.adapters;
    let c_abi = ad.iter().find(|e| e.id == "c-abi").unwrap();
    assert!(c_abi.verified_compatible);
    let py = ad.iter().find(|e| e.id == "python-embedded").unwrap();
    assert!(
        !py.verified_compatible,
        "experimental MUST NEVER be marked verified_compatible"
    );
    let jni = ad.iter().find(|e| e.id == "android-jni").unwrap();
    assert!(
        !jni.verified_compatible,
        "designed MUST NEVER be marked verified_compatible"
    );

    let _ = fs::remove_dir_all(&proj);
}

#[test]
fn migrate_check_dry_run_apply_rollback_and_comment_conservation() {
    let proj = temp_dir("migrate_e2e");
    write_clean_manifest(&proj, "mig_app", "");
    let orig_src = concat!(
        "// Copyright 2026 Nexa Example — MUST survive byte-exact!\n",
        "/// Deprecated greeting helper.\n",
        "#[deprecated(since = \"0.1.0\", note = \"use `greet_v2`\", replacement = \"greet_v2\")]\n",
        "pub fn old_greet() -> Int { return 1; }\n",
        "\n",
        "/// New greeting helper.\n",
        "pub fn greet_v2() -> Int { return 2; }\n",
        "\n",
        "/* outer /* nested */ block comment */\n",
        "pub fn main() -> Int {\n",
        "    // inline call comment\n",
        "    return old_greet(); // trailing comment\n",
        "}\n",
    );
    write_file(&proj, "src/main.nx", orig_src);
    let orig_lock = "version = 1\n\n[[package]]\nname = \"mig_app\"\nversion = \"0.1.0\"\nsource = \"path+.\"\ndigest = \"sha256:0000000000000000000000000000000000000000000000000000000000000000\"\n";
    write_file(&proj, "nexa.lock", orig_lock);

    let orig_src_sha = sha256_hex(orig_src.as_bytes());
    let orig_lock_sha = sha256_hex(orig_lock.as_bytes());

    // 1. `--check` discovers eligible deterministic T1 actions without mutating disk.
    let check = run_migrate(
        &proj,
        &MigrateOptions {
            mode: MigrateMode::Check,
            ..MigrateOptions::default()
        },
    )
    .expect("migrate --check");
    assert_eq!(check.schema, MIGRATE_REPORT_SCHEMA_V1);
    assert!(!check.has_breaking_incompatibilities);
    assert!(!check.applied);
    assert!(check.tx_id.is_none());
    assert!(
        check
            .eligible_actions
            .iter()
            .any(|a| a.rule == "t1-deprecated-rename")
    );
    assert!(
        check
            .eligible_actions
            .iter()
            .any(|a| a.rule == "t1-lockfile-v1-to-v2")
    );
    assert_eq!(
        fs::read_to_string(proj.join("src/main.nx")).unwrap(),
        orig_src
    );

    // 2. `--dry-run` previews unified diff and writes ZERO bytes (no `.nexa/agent-tx/`!).
    let dry = run_migrate(
        &proj,
        &MigrateOptions {
            mode: MigrateMode::DryRun,
            ..MigrateOptions::default()
        },
    )
    .expect("migrate --dry-run");
    assert!(!dry.applied);
    assert!(dry.tx_id.is_none());
    assert!(
        dry.unified_diff
            .contains("-    return old_greet(); // trailing comment")
    );
    assert!(
        dry.unified_diff
            .contains("+    return greet_v2(); // trailing comment")
    );
    assert!(
        !proj.join(".nexa").exists(),
        "dry-run MUST NOT create .nexa/agent-tx/"
    );
    assert_eq!(
        fs::read_to_string(proj.join("src/main.nx")).unwrap(),
        orig_src
    );

    // 3. `--apply` commits atomically via `.nexa/agent-tx/`, preserving 100% of comments & auditing `nexa.nacr.audit/v1`.
    let applied = run_migrate(
        &proj,
        &MigrateOptions {
            mode: MigrateMode::Apply,
            ..MigrateOptions::default()
        },
    )
    .expect("migrate --apply");
    assert!(applied.applied);
    assert!(applied.comments_preserved);
    let tx_id = applied.tx_id.clone().expect("tx_id recorded");
    let post_src = fs::read_to_string(proj.join("src/main.nx")).unwrap();
    assert!(post_src.contains("// Copyright 2026 Nexa Example — MUST survive byte-exact!"));
    assert!(post_src.contains("/* outer /* nested */ block comment */"));
    assert!(post_src.contains("    // inline call comment"));
    assert!(post_src.contains("    return greet_v2(); // trailing comment"));
    assert!(!post_src.contains("return old_greet();"));
    let post_lock = fs::read_to_string(proj.join("nexa.lock")).unwrap();
    assert!(post_lock.contains("version = 2"));

    // Verify `nexa.nacr.audit/v1` recorded in `.nexa/agent-tx/audit.jsonl`!
    let audit_log =
        fs::read_to_string(proj.join(".nexa/agent-tx/audit.jsonl")).expect("audit.jsonl");
    assert!(
        audit_log.contains("nexa.nacr.audit/v1"),
        "audit_log={audit_log}"
    );
    assert!(audit_log.contains(&tx_id));

    // 4. Byte-exact rollback restores 100% original bytes!
    rollback_migration_tx(&proj, &tx_id).expect("rollback migration tx");
    assert_eq!(
        sha256_hex(
            fs::read_to_string(proj.join("src/main.nx"))
                .unwrap()
                .as_bytes()
        ),
        orig_src_sha
    );
    assert_eq!(
        sha256_hex(
            fs::read_to_string(proj.join("nexa.lock"))
                .unwrap()
                .as_bytes()
        ),
        orig_lock_sha
    );

    let _ = fs::remove_dir_all(&proj);
}

#[test]
fn migrate_hard_blocks_t3_adr0034_core_fences_and_t2_advisory() {
    let proj = temp_dir("migrate_blocks");
    write_clean_manifest(&proj, "blk_app", "");
    let src = concat!(
        "#[deprecated(since = \"0.1.0\", note = \"manual review only\")]\n",
        "pub fn legacy_helper() -> Int { return 10; }\n",
        "\n",
        "#[deprecated(since = \"0.1.0\", note = \"auth critical\", replacement = \"auth_verify_v2\")]\n",
        "pub fn auth_verify_token() -> Int { return 1; }\n",
        "pub fn auth_verify_v2() -> Int { return 2; }\n",
        "\n",
        "#[deprecated(since = \"0.1.0\", note = \"core ownership fence\", replacement = \"panel_v2\")]\n",
        "pub component old_state_panel(st: State<Int>) {\n",
        "    view {\n",
        "        Text(text: \"locked\")\n",
        "    }\n",
        "}\n",
        "pub component panel_v2() {\n",
        "    view {\n",
        "        Text(text: \"ok\")\n",
        "    }\n",
        "}\n",
        "\n",
        "pub fn main() -> Int {\n",
        "    let a = legacy_helper();\n",
        "    let b = auth_verify_token();\n",
        "    return a + b;\n",
        "}\n",
    );
    write_file(&proj, "src/main.nx", src);

    let rep = run_migrate(
        &proj,
        &MigrateOptions {
            mode: MigrateMode::Apply,
            approved: true, // Even with --approve, T3 & ADR-0034 Core fences MUST stay hard-blocked!
            ..MigrateOptions::default()
        },
    )
    .expect("migrate apply");

    assert!(!rep.applied, "blocked migrations must not mutate disk");
    assert!(rep.tx_id.is_none());
    assert!(rep.eligible_actions.is_empty());
    assert!(
        rep.blocked_items
            .iter()
            .any(|b| b.gate == "T2-review-required" && b.code == W0801),
        "expected T2 advisory block, got {:?}",
        rep.blocked_items
    );
    assert!(
        rep.blocked_items
            .iter()
            .any(|b| b.gate == "T3-blocked" && b.code == E0848),
        "expected T3 hard-block for auth_verify_token, got {:?}",
        rep.blocked_items
    );
    assert!(
        rep.blocked_items
            .iter()
            .any(|b| b.gate == "adr0034-core-fence" && b.code == E0848),
        "expected adr0034-core-fence hard-block, got {:?}",
        rep.blocked_items
    );
    assert_eq!(fs::read_to_string(proj.join("src/main.nx")).unwrap(), src);

    let _ = fs::remove_dir_all(&proj);
}
