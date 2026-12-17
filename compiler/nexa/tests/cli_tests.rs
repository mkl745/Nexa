use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

static SEQ: AtomicU64 = AtomicU64::new(0);

fn nexa_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_nexa"))
}

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

fn tmp_dir(tag: &str) -> PathBuf {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let d = std::env::temp_dir().join(format!("nexa_cli_{tag}_{}_{}", std::process::id(), n));
    fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn cli_targets_and_version() {
    let v = Command::new(nexa_bin()).arg("--version").output().unwrap();
    assert!(v.status.success());
    assert!(String::from_utf8_lossy(&v.stdout).starts_with("nexa "));

    let t = Command::new(nexa_bin()).arg("targets").output().unwrap();
    assert!(t.status.success());
    let out = String::from_utf8_lossy(&t.stdout);
    assert!(out.contains("x86_64-unknown-linux-gnu"));
    assert!(out.contains("verified"));
    assert!(out.contains("aarch64-linux-android"));
    assert!(out.contains("planned"));
}

#[test]
fn cli_build_run_emit_ir_and_meta() {
    let dir = tmp_dir("build");
    let hello = repo_root().join("examples/native/01_hello.nx");
    let bin = dir.join("hello");
    let meta = dir.join("hello.meta.json");

    let st = Command::new(nexa_bin())
        .args(["build", "--release", "--strip", "--emit-meta"])
        .arg(&meta)
        .arg("-o")
        .arg(&bin)
        .arg(&hello)
        .output()
        .unwrap();
    assert!(
        st.status.success(),
        "stderr={}",
        String::from_utf8_lossy(&st.stderr)
    );
    let meta_txt = fs::read_to_string(&meta).unwrap();
    assert!(meta_txt.contains("\"backend\": \"c11\""));
    assert!(meta_txt.contains("\"profile\": \"release\""));
    assert!(meta_txt.contains("\"overflow\": \"checked\""));

    let run = Command::new(&bin).output().unwrap();
    assert_eq!(
        String::from_utf8_lossy(&run.stdout),
        "Hello from native Nexa!\n"
    );

    let run_cmd = Command::new(nexa_bin())
        .args(["run", "--opt-level=2"])
        .arg(&hello)
        .output()
        .unwrap();
    assert!(run_cmd.status.success());
    assert_eq!(
        String::from_utf8_lossy(&run_cmd.stdout),
        "Hello from native Nexa!\n"
    );

    let hir = Command::new(nexa_bin())
        .args(["build", "--emit", "hir"])
        .arg(&hello)
        .output()
        .unwrap();
    assert!(hir.status.success());
    assert!(String::from_utf8_lossy(&hir.stdout).contains("fn main"));

    let mir = Command::new(nexa_bin())
        .args(["build", "--emit", "mir"])
        .arg(&hello)
        .output()
        .unwrap();
    assert!(mir.status.success());
    assert!(String::from_utf8_lossy(&mir.stdout).contains("nx_u_main"));

    let c_no_line = Command::new(nexa_bin())
        .args(["build", "--emit", "c", "--no-line-directives"])
        .arg(&hello)
        .output()
        .unwrap();
    assert!(c_no_line.status.success());
    let c_txt = String::from_utf8_lossy(&c_no_line.stdout);
    assert!(c_txt.contains("int main(void)"));
    assert!(!c_txt.contains("\n#line "));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn cli_json_diagnostics_on_error_and_e0801() {
    let dir = tmp_dir("diag");
    let bad = dir.join("bad.nx");
    fs::write(&bad, "fn main() -> I32 = true\n").unwrap();
    let out = Command::new(nexa_bin())
        .args(["build", "--diagnostic-format", "json"])
        .arg(&bad)
        .output()
        .unwrap();
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.trim().starts_with('['));
    assert!(stderr.trim().ends_with(']'));
    assert!(stderr.contains("\"code\":\"E0201\"") || stderr.contains("\"code\": \"E0201\""));

    let async_nx = repo_root().join("examples/language/async_examples.nx");
    let out2 = Command::new(nexa_bin())
        .args([
            "build",
            "--emit",
            "obj",
            "--diagnostic-format",
            "json",
            "-o",
        ])
        .arg(dir.join("a.o"))
        .arg(&async_nx)
        .output()
        .unwrap();
    assert!(!out2.status.success());
    let s2 = String::from_utf8_lossy(&out2.stderr);
    assert!(s2.contains("E0801"), "stderr={s2}");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn cli_package_new_check_build_run_test_and_lockfile() {
    let dir = tmp_dir("package");
    let project = dir.join("sample");
    let create = Command::new(nexa_bin())
        .args(["new", project.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(
        create.status.success(),
        "stderr={}",
        String::from_utf8_lossy(&create.stderr)
    );
    let check = Command::new(nexa_bin())
        .arg("check")
        .current_dir(&project)
        .output()
        .unwrap();
    assert!(
        check.status.success(),
        "{}",
        String::from_utf8_lossy(&check.stderr)
    );
    let build = Command::new(nexa_bin())
        .args(["build", "--locked"])
        .current_dir(&project)
        .output()
        .unwrap();
    assert!(
        build.status.success(),
        "{}",
        String::from_utf8_lossy(&build.stderr)
    );
    assert!(String::from_utf8_lossy(&build.stderr).contains("built bin:sample"));
    assert!(String::from_utf8_lossy(&build.stdout).is_empty());
    let run = Command::new(nexa_bin())
        .arg("run")
        .current_dir(&project)
        .output()
        .unwrap();
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&run.stdout), "Hello from Nexa\n");
    let tests = Command::new(nexa_bin())
        .arg("test")
        .current_dir(&project)
        .output()
        .unwrap();
    assert!(
        tests.status.success(),
        "{}",
        String::from_utf8_lossy(&tests.stderr)
    );
    assert!(String::from_utf8_lossy(&tests.stderr).contains("1 test(s) passed"));
    assert!(project.join("nexa.lock").is_file());
    let _ = fs::remove_dir_all(&dir);
}
