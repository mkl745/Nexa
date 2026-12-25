//! End-to-end Stage D1 (`nexa debug`, `--debug-map`) and Stage P1 (`nexa profile`, `--timings`)
//! CLI, determinism, and negative-capability (`E0847`) verification tests
//! (`LSP_DEBUGGER_PROFILER.md §4–§5`, `ADR-0045`).

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU64, Ordering};

static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

fn nexa_bin() -> &'static str {
    env!("CARGO_BIN_EXE_nexa")
}

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("repo root")
        .to_path_buf()
}

fn tmp_dir(tag: &str) -> PathBuf {
    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let dir =
        std::env::temp_dir().join(format!("nexa_dbg_prof_{tag}_{}_{seq}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn run_nexa(args: &[&str]) -> Output {
    Command::new(nexa_bin()).args(args).output().unwrap()
}

fn write_sample_nx(dir: &Path) -> PathBuf {
    let path = dir.join("hello.nx");
    fs::write(
        &path,
        "fn add(a: I32, b: I32) -> I32 { a + b }\nfn main() -> I32 {\n    let x: I32 = add(20, 22)\n    x\n}\n",
    )
    .unwrap();
    path
}

fn write_sample_pkg(dir: &Path) -> PathBuf {
    let pkg = dir.join("demo_pkg");
    fs::create_dir_all(pkg.join("src")).unwrap();
    fs::write(
        pkg.join("nexa.toml"),
        "[package]\nname = \"demo_pkg\"\nversion = \"0.1.0\"\nedition = \"2027\"\n\n[runtime]\nprofile = \"core\"\n",
    )
    .unwrap();
    fs::write(
        pkg.join("src/main.nx"),
        "fn compute(n: I32) -> I32 { n + 2 }\nfn main() -> I32 { compute(40) }\n",
    )
    .unwrap();
    pkg
}

#[test]
fn debug_status_json_and_human_report_honest_stage_d1() {
    let json_out = run_nexa(&["debug", "--status", "--json"]);
    assert!(
        json_out.status.success(),
        "stderr={}",
        String::from_utf8_lossy(&json_out.stderr)
    );
    let stdout = String::from_utf8_lossy(&json_out.stdout);
    assert!(stdout.contains("\"schema\": \"nexa.debug.status/v1\""));
    assert!(stdout.contains("\"backend\": \"c11\""));
    assert!(stdout.contains("\"c11_line_directives\": true"));
    assert!(stdout.contains("\"host_debug_symbols\": true"));
    assert!(stdout.contains("\"debug_map_schema\": \"nexa.debug.map/v1\""));
    assert!(stdout.contains("\"nexa_variable_inspection\": false"));
    assert!(stdout.contains("\"ownership_state_inspection\": false"));
    assert!(stdout.contains("\"async_task_stack_decoding\": false"));
    assert!(stdout.contains("\"dap_server\": false"));
    assert!(stdout.contains("\"ui_state_debugger\": false"));
    assert!(stdout.contains("\"name\": \"gdb\""));
    assert!(stdout.contains("\"name\": \"lldb\""));

    let human_out = run_nexa(&["debug", "--status"]);
    assert!(human_out.status.success());
    let hstdout = String::from_utf8_lossy(&human_out.stdout);
    assert!(hstdout.contains("dap_server:                   false"));
    assert!(hstdout.contains("nexa_variable_inspection:     false"));
    assert!(hstdout.contains("gdb"));
    assert!(hstdout.contains("lldb"));
}

#[test]
fn debug_dap_and_unsupported_modes_fail_honestly_with_e0847() {
    for args in [
        &["debug", "--dap"][..],
        &["debug"][..],
        &["debug", "--ui-debug"][..],
        &["debug", "--inspect"][..],
    ] {
        let out = run_nexa(args);
        assert_eq!(out.status.code(), Some(1), "expected exit 1 for {args:?}");
        let stderr = String::from_utf8_lossy(&out.stderr);
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(
            stderr.contains("E0847"),
            "stderr missing E0847 for {args:?}: {stderr}"
        );
        assert!(
            stdout.is_empty(),
            "stdout should stay empty on E0847 failure for {args:?}"
        );
    }
}

#[test]
fn doctor_succeeds_and_shows_optional_debugger_and_perf() {
    let out = run_nexa(&["doctor"]);
    assert!(
        out.status.success(),
        "nexa doctor must succeed even without optional gdb/lldb/perf; stderr={}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("[ok] host debugger (gdb/lldb)"));
    assert!(stdout.contains("[ok] host profiler (linux perf)"));
}

#[test]
fn build_debug_map_single_file_package_and_emit_meta_sibling() {
    let dir = tmp_dir("dbgmap");
    let hello = write_sample_nx(&dir);
    let bin = dir.join("hello_bin");
    let map_path = dir.join("hello.debug-map.json");
    let timings_path = dir.join("hello.timings.json");

    let out = run_nexa(&[
        "build",
        hello.to_str().unwrap(),
        "-o",
        bin.to_str().unwrap(),
        "--debug-map",
        map_path.to_str().unwrap(),
        "--timings",
        timings_path.to_str().unwrap(),
    ]);
    assert!(
        out.status.success(),
        "stderr={}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(bin.is_file());
    let map_txt = fs::read_to_string(&map_path).unwrap();
    assert!(map_txt.contains("\"schema\": \"nexa.debug.map/v1\""));
    assert!(map_txt.contains("\"backend\": \"c11\""));
    assert!(map_txt.contains("\"line_directives\": true"));
    assert!(map_txt.contains("\"host_debug_symbols\": true"));
    assert!(map_txt.contains("\"inspectable_in_host_debugger\": false"));
    assert!(map_txt.contains("generated-c-variable-layout-not-native-nexa-dwarf"));
    assert!(map_txt.contains("hello.nx"));

    let timings_txt = fs::read_to_string(&timings_path).unwrap();
    assert!(timings_txt.contains("\"schema\": \"nexa.profile.build/v1\""));
    assert!(timings_txt.contains("\"host_specific_timing\": true"));
    assert!(timings_txt.contains("\"excluded_from_reproducibility_and_cache_keys\": true"));

    // Verify Debug --emit-meta writes unchanged meta.json + sibling .debug-map.json.
    let meta_path = dir.join("meta.json");
    let bin2 = dir.join("hello_bin2");
    let out2 = run_nexa(&[
        "build",
        hello.to_str().unwrap(),
        "-o",
        bin2.to_str().unwrap(),
        "--emit-meta",
        meta_path.to_str().unwrap(),
    ]);
    assert!(
        out2.status.success(),
        "stderr={}",
        String::from_utf8_lossy(&out2.stderr)
    );
    let meta_txt = fs::read_to_string(&meta_path).unwrap();
    assert!(meta_txt.contains("\"backend\": \"c11\""));
    let sibling = dir.join("meta.json.debug-map.json");
    assert!(
        sibling.is_file(),
        "expected sibling debug map for Debug --emit-meta"
    );
    assert!(
        fs::read_to_string(&sibling)
            .unwrap()
            .contains("\"schema\": \"nexa.debug.map/v1\"")
    );

    // Verify C11 #line directive is emitted by default in debug mode and omitted with --no-line-directives.
    let c_default = run_nexa(&["build", "--emit", "c", hello.to_str().unwrap()]);
    assert!(c_default.status.success());
    assert!(String::from_utf8_lossy(&c_default.stdout).contains("#line "));

    let c_noline = run_nexa(&[
        "build",
        "--no-line-directives",
        "--emit",
        "c",
        hello.to_str().unwrap(),
    ]);
    assert!(c_noline.status.success());
    assert!(!String::from_utf8_lossy(&c_noline.stdout).contains("#line "));

    // Package mode --debug-map + --timings.
    let pkg = write_sample_pkg(&dir);
    let pkg_map = dir.join("pkg_map.json");
    let pkg_timings = dir.join("pkg_timings.json");
    let out_pkg = run_nexa(&[
        "build",
        pkg.to_str().unwrap(),
        "--debug-map",
        pkg_map.to_str().unwrap(),
        "--timings",
        pkg_timings.to_str().unwrap(),
    ]);
    assert!(
        out_pkg.status.success(),
        "stderr={}",
        String::from_utf8_lossy(&out_pkg.stderr)
    );
    assert!(
        fs::read_to_string(&pkg_map)
            .unwrap()
            .contains("\"schema\": \"nexa.debug.map/v1\"")
    );
    assert!(
        fs::read_to_string(&pkg_timings)
            .unwrap()
            .contains("\"schema\": \"nexa.profile.build/v1\"")
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn build_timings_and_debug_map_never_change_binary_sha256_or_cache_key() {
    let dir = tmp_dir("repro_guard");
    let pkg = write_sample_pkg(&dir);
    let out_plain = dir.join("plain_bin");
    let out_with_telemetry = dir.join("telemetry_bin");
    let dbg_map = dir.join("det_dbg.json");
    let timings_a = dir.join("det_timings_a.json");
    let timings_b = dir.join("det_timings_b.json");

    let r1 = run_nexa(&[
        "build",
        pkg.to_str().unwrap(),
        "--no-cache",
        "-o",
        out_plain.to_str().unwrap(),
    ]);
    assert!(
        r1.status.success(),
        "stderr={}",
        String::from_utf8_lossy(&r1.stderr)
    );

    let r2 = run_nexa(&[
        "build",
        pkg.to_str().unwrap(),
        "--no-cache",
        "-o",
        out_with_telemetry.to_str().unwrap(),
        "--debug-map",
        dbg_map.to_str().unwrap(),
        "--timings",
        timings_a.to_str().unwrap(),
    ]);
    assert!(
        r2.status.success(),
        "stderr={}",
        String::from_utf8_lossy(&r2.stderr)
    );

    let r3 = run_nexa(&[
        "build",
        pkg.to_str().unwrap(),
        "--no-cache",
        "-o",
        out_with_telemetry.to_str().unwrap(),
        "--timings",
        timings_b.to_str().unwrap(),
    ]);
    assert!(
        r3.status.success(),
        "stderr={}",
        String::from_utf8_lossy(&r3.stderr)
    );

    let bytes_plain = fs::read(&out_plain).unwrap();
    let bytes_telem = fs::read(&out_with_telemetry).unwrap();
    assert_eq!(
        bytes_plain, bytes_telem,
        "--debug-map and --timings MUST NOT alter emitted binary bytes"
    );

    // Also verify Rust-level cache_key() is unaffected by emit_debug_map.
    use nexa_build::{
        EmitRequest, Project, SystemOptions, TargetSelect, cache_key, resolve_targets,
    };
    use nexa_codegen::{ArtifactKind, TargetSpec};
    let project = Project::load(&pkg, &[], false).unwrap();
    let targets = resolve_targets(project.root(), &TargetSelect::Default).unwrap();
    let base_opts = SystemOptions::for_target(TargetSpec::host());
    let mut dbg_opts = base_opts.clone();
    dbg_opts.emit_debug_map = true;
    let emit = EmitRequest::Artifact(ArtifactKind::Executable);
    assert_eq!(
        cache_key(&project, &targets[0], &base_opts, &emit),
        cache_key(&project, &targets[0], &dbg_opts, &emit),
        "emit_debug_map MUST NOT alter cache_key()"
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn profile_build_json_timings_and_human_work_for_file_and_package() {
    let dir = tmp_dir("profbuild");
    let hello = write_sample_nx(&dir);
    let pkg = write_sample_pkg(&dir);
    let out_json = dir.join("profile.json");
    let bin = dir.join("hello_prof");

    let r1 = run_nexa(&["profile", "--build", "--json", hello.to_str().unwrap()]);
    assert!(
        r1.status.success(),
        "stderr={}",
        String::from_utf8_lossy(&r1.stderr)
    );
    let s1 = String::from_utf8_lossy(&r1.stdout);
    assert!(s1.contains("\"schema\": \"nexa.profile.build/v1\""));
    assert!(s1.contains("\"host_specific_timing\": true"));
    assert!(s1.contains("\"excluded_from_reproducibility_and_cache_keys\": true"));
    assert!(s1.contains("\"input_sha256\": \"sha256:"));
    assert!(s1.contains("\"artifact_sha256\": \"sha256:"));

    let r2 = run_nexa(&[
        "profile",
        "--build",
        "--timings",
        out_json.to_str().unwrap(),
        "-o",
        bin.to_str().unwrap(),
        hello.to_str().unwrap(),
    ]);
    assert!(
        r2.status.success(),
        "stderr={}",
        String::from_utf8_lossy(&r2.stderr)
    );
    assert!(bin.is_file());
    assert!(
        fs::read_to_string(&out_json)
            .unwrap()
            .contains("\"schema\": \"nexa.profile.build/v1\"")
    );

    let r3 = run_nexa(&["profile", "--build", "--json", pkg.to_str().unwrap()]);
    assert!(
        r3.status.success(),
        "stderr={}",
        String::from_utf8_lossy(&r3.stderr)
    );
    assert!(String::from_utf8_lossy(&r3.stdout).contains("\"schema\": \"nexa.profile.build/v1\""));

    let r4 = run_nexa(&["profile", "--build", hello.to_str().unwrap()]);
    assert!(r4.status.success());
    assert!(
        String::from_utf8_lossy(&r4.stdout).contains("excluded from reproducibility & cache keys")
    );

    // Also ensure existing examples/native/01_hello.nx builds cleanly under `profile --build`.
    let example = repo_root().join("examples/native/01_hello.nx");
    let r5 = run_nexa(&["profile", "--build", "--json", example.to_str().unwrap()]);
    assert!(
        r5.status.success(),
        "stderr={}",
        String::from_utf8_lossy(&r5.stderr)
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn profile_cpu_fails_e0847_without_fabricated_output_when_perf_unavailable() {
    let dir = tmp_dir("profcpu");
    let fake_out = dir.join("cpu_profile.json");
    let out = run_nexa(&[
        "profile",
        "cpu",
        "--out",
        fake_out.to_str().unwrap(),
        "--",
        "/bin/true",
    ]);
    if !out.status.success() {
        assert_eq!(out.status.code(), Some(1));
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(stderr.contains("E0847"), "stderr={stderr}");
        assert!(
            stderr.contains("perf") || stderr.contains("perf_event_paranoid"),
            "stderr={stderr}"
        );
        assert!(
            !fake_out.exists(),
            "MUST NOT write fabricated CPU profile when perf is unavailable"
        );
    } else {
        // On a host where Linux perf IS present and permitted, output MUST be real perf JSON.
        assert!(fake_out.is_file());
        let txt = fs::read_to_string(&fake_out).unwrap();
        assert!(txt.contains("\"schema\": \"nexa.profile.cpu/v1\""));
    }

    // Missing `-- <cmd>` always fails with E0847 exit 1.
    let missing_cmd = run_nexa(&["profile", "cpu"]);
    assert_eq!(missing_cmd.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&missing_cmd.stderr).contains("E0847"));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn profile_deferred_and_simulated_modes_fail_e0847_with_no_output() {
    let dir = tmp_dir("profneg");
    let h_out = dir.join("heap.json");
    let u_out = dir.join("ui.json");
    let p_out = dir.join("preview.json");

    let cases: Vec<Vec<String>> = vec![
        vec![
            "profile".into(),
            "heap".into(),
            "--out".into(),
            h_out.display().to_string(),
        ],
        vec![
            "profile".into(),
            "ui".into(),
            "--out".into(),
            u_out.display().to_string(),
        ],
        vec![
            "profile".into(),
            "preview".into(),
            "--out".into(),
            p_out.display().to_string(),
        ],
        vec!["profile".into(), "interpreted".into()],
        vec!["profile".into(), "mocked".into()],
        vec!["profile".into(), "static-analysis".into()],
        vec!["profile".into()],
    ];

    for args in &cases {
        let refs: Vec<&str> = args.iter().map(String::as_str).collect();
        let out = run_nexa(&refs);
        assert_eq!(out.status.code(), Some(1), "expected exit 1 for {refs:?}");
        let stderr = String::from_utf8_lossy(&out.stderr);
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(
            stderr.contains("E0847"),
            "stderr missing E0847 for {refs:?}: {stderr}"
        );
        assert!(stdout.is_empty(), "stdout should be empty for {refs:?}");
    }
    assert!(!h_out.exists());
    assert!(!u_out.exists());
    assert!(!p_out.exists());

    let _ = fs::remove_dir_all(&dir);
}
