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

/// X-27 (docs/ui/UI_LANGUAGE.md §11.2): a `core`-profile package containing a
/// component must pass `nexa check` (no UI gate at analysis time, §1.5) and
/// fail emission with E0801 naming the module and the profile. Textual
/// `--emit hir` dumps stay available everywhere (tooling carve-out).
#[test]
fn x27_ui_component_in_core_profile_rejected_with_e0801() {
    let dir = tmp_dir("x27");
    let pkg = dir.join("pkg");
    fs::create_dir_all(pkg.join("src")).unwrap();
    fs::write(
        pkg.join("nexa.toml"),
        "[package]\nname = \"x27pkg\"\nversion = \"0.1.0\"\nedition = \"2027\"\n\
         surface = \"compact\"\n\n[targets]\n\
         bin = [{ name = \"x27pkg\", path = \"src/main.nx\" }]\n\n[runtime]\nprofile = \"core\"\n",
    )
    .unwrap();
    fs::write(
        pkg.join("src/main.nx"),
        "use std::console::{print, IoError};\n\
         \n\
         pub component Greet(label: borrow str) {\n\
         \x20   view {\n\
         \x20       Text(text: label)\n\
         \x20   }\n\
         }\n\
         \n\
         fn main() -> Result<(), IoError> {\n\
         \x20   print(\"hi\")?\n\
         \x20   Ok(())\n\
         }\n",
    )
    .unwrap();

    // 1. Check passes: components are analyzed in every profile (§1.5).
    let check = Command::new(nexa_bin())
        .arg("check")
        .current_dir(&pkg)
        .output()
        .unwrap();
    assert!(
        check.status.success(),
        "check must pass in core profile: {}",
        String::from_utf8_lossy(&check.stderr)
    );

    // 2. Textual HIR emission stays available (debug/tooling view).
    let hir = Command::new(nexa_bin())
        .args(["build", "--emit", "hir"])
        .current_dir(&pkg)
        .output()
        .unwrap();
    assert!(
        hir.status.success(),
        "--emit hir must stay available: {}",
        String::from_utf8_lossy(&hir.stderr)
    );

    // 3. Emission fails with E0801 naming module and profile.
    let build = Command::new(nexa_bin())
        .arg("build")
        .current_dir(&pkg)
        .output()
        .unwrap();
    assert!(
        !build.status.success(),
        "core-profile UI build must fail with E0801"
    );
    let stderr = String::from_utf8_lossy(&build.stderr);
    assert!(stderr.contains("E0801"), "stderr={stderr}");
    assert!(
        stderr.contains("module `ui` is not available in profile `core`"),
        "stderr={stderr}"
    );

    // 4. Positive control: the same package without the component builds
    //    cleanly under `core` (the gate must not fire on non-UI code).
    fs::write(
        pkg.join("src/main.nx"),
        "use std::console::{print, IoError};\n\
         \n\
         fn main() -> Result<(), IoError> {\n\
         \x20   print(\"hi\")?\n\
         \x20   Ok(())\n\
         }\n",
    )
    .unwrap();
    let plain = Command::new(nexa_bin())
        .arg("build")
        .current_dir(&pkg)
        .output()
        .unwrap();
    assert!(
        plain.status.success(),
        "non-UI core build must succeed: {}",
        String::from_utf8_lossy(&plain.stderr)
    );

    let _ = fs::remove_dir_all(&dir);
}

/// X-27 counterpart (Part 6, sub-task 3/4): the same UI component in a
/// `server`-profile project passes check, builds, and runs — the positive
/// case paired with `x27_..._rejected_with_e0801`.
#[test]
fn ui_component_in_server_profile_builds_and_runs() {
    let dir = tmp_dir("ui_server");
    let pkg = dir.join("pkg");
    fs::create_dir_all(pkg.join("src")).unwrap();
    fs::write(
        pkg.join("nexa.toml"),
        "[package]\nname = \"uisrv\"\nversion = \"0.1.0\"\nedition = \"2027\"\n\
         surface = \"compact\"\n\n[targets]\n\
         bin = [{ name = \"uisrv\", path = \"src/main.nx\" }]\n\n[runtime]\n\
         profile = \"server\"\n",
    )
    .unwrap();
    fs::write(
        pkg.join("src/main.nx"),
        "use std::collections::Vec;\n\
         use std::console;\n\
         use ui::{State, ClickEvent};\n\
         \n\
         pub component Toggle(label: borrow str, take children: Vec<ui::Node>) {\n\
         \x20   state open: Bool = false\n\
         \n\
         \x20   view {\n\
         \x20       Column(gap: 4.0) {\n\
         \x20           Button(label: label, on_click: move |_| open.set(!open.get()))\n\
         \x20           if open.get() {\n\
         \x20               { children }\n\
         \x20           }\n\
         \x20       }\n\
         \x20   }\n\
         }\n\
         \n\
         fn main() {\n\
         \x20   let _ = console::write(\"uisrv ok\\n\");\n\
         }\n",
    )
    .unwrap();

    let check = Command::new(nexa_bin())
        .arg("check")
        .current_dir(&pkg)
        .output()
        .unwrap();
    assert!(
        check.status.success(),
        "check must pass in server profile: {}",
        String::from_utf8_lossy(&check.stderr)
    );

    let build = Command::new(nexa_bin())
        .arg("build")
        .current_dir(&pkg)
        .output()
        .unwrap();
    assert!(
        build.status.success(),
        "server-profile UI package must build: {}",
        String::from_utf8_lossy(&build.stderr)
    );

    let run = Command::new(nexa_bin())
        .arg("run")
        .current_dir(&pkg)
        .output()
        .unwrap();
    assert!(
        run.status.success(),
        "nexa run must succeed: {}",
        String::from_utf8_lossy(&run.stderr)
    );
    let out = String::from_utf8_lossy(&run.stdout);
    assert!(out.contains("uisrv ok"), "unexpected output: {out}");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn cli_preview_renders_artifacts_and_dispatches_events() {
    let d = tmp_dir("preview");
    let src = d.join("counter.nx");
    fs::write(
        &src,
        r#"use std::collections::Vec;
use ui::{State, ClickEvent};

pub component Counter(label: borrow str, start: I32) {
    let initial = *start
    state count = initial
    view {
        Row(gap: 8.0) {
            Text(text: label)
            Text(text: count.get())
            Button(label: "+", on_click: move |_| count.set(count.get() + 1))
            if count.get() != initial {
                Button(label: "reset", on_click: move |_| count.set(initial))
            }
        }
    }
}
"#,
    )
    .unwrap();
    let fixture = d.join("fixture.json");
    fs::write(
        &fixture,
        r#"{"schema":"nexa.ui.state-fixture/v1","component":"Counter","states":{"count":10}}"#,
    )
    .unwrap();
    let props = d.join("props.json");
    fs::write(&props, r#"{"label":"hi","start":0}"#).unwrap();
    let out = d.join("out");
    let r = Command::new(nexa_bin())
        .arg("preview")
        .arg(&src)
        .args(["--component", "Counter"])
        .arg("--props")
        .arg(&props)
        .arg("--fixture")
        .arg(&fixture)
        .args(["--event", "on_click@0,3"])
        .arg("-o")
        .arg(&out)
        .output()
        .unwrap();
    assert!(
        r.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&r.stderr)
    );
    // stdout stays empty (CLI discipline R-006).
    assert!(r.stdout.is_empty());
    // All four artifacts land in the output directory.
    for name in [
        "frame.txt",
        "provenance.json",
        "inspector.json",
        "diagnostics.json",
    ] {
        assert!(out.join(name).is_file(), "artifact {name} missing");
    }
    let frame = fs::read_to_string(out.join("frame.txt")).unwrap();
    // Fixture start 10, click at the "+" button (child slot 3) -> 11.
    assert!(frame.contains("hi"), "frame: {frame}");
    assert!(frame.contains("11"), "frame: {frame}");
    assert!(frame.contains("[+]"), "frame: {frame}");
    let provenance = fs::read_to_string(out.join("provenance.json")).unwrap();
    assert!(provenance.contains("nexa.preview.provenance/v1"));
    assert!(provenance.contains("determinism_key"));
    let inspector = fs::read_to_string(out.join("inspector.json")).unwrap();
    assert!(inspector.contains("nexa.ui.state-inspector/v1"));
    assert!(inspector.contains("read-only"));
}

#[test]
fn cli_preview_unknown_component_fails_with_invalid_input() {
    let d = tmp_dir("preview_missing");
    let src = d.join("app.nx");
    fs::write(&src, "fn unused() -> I32 { 1 }\n").unwrap();
    let out = d.join("out");
    let r = Command::new(nexa_bin())
        .arg("preview")
        .arg(&src)
        .args(["--component", "Nope"])
        .arg("-o")
        .arg(&out)
        .output()
        .unwrap();
    assert_eq!(r.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&r.stderr).contains("Nope"));
}

#[test]
fn cli_preview_unmocked_externs_still_produce_artifacts_with_diagnostics() {
    let d = tmp_dir("preview_mock");
    let src = d.join("app.nx");
    fs::write(
        &src,
        r#"pub component Status() {
    let v = unsafe { fetch() }
    view {
        Text(text: v)
    }
}
extern "C" { fn fetch() -> I32; }
"#,
    )
    .unwrap();
    let out = d.join("out");
    let r = Command::new(nexa_bin())
        .arg("preview")
        .arg(&src)
        .args(["--component", "Status"])
        .arg("-o")
        .arg(&out)
        .output()
        .unwrap();
    assert!(
        r.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&r.stderr)
    );
    let diagnostics = fs::read_to_string(out.join("diagnostics.json")).unwrap();
    assert!(
        diagnostics.contains("MockNotConfigured"),
        "diagnostics: {diagnostics}"
    );
    let frame = fs::read_to_string(out.join("frame.txt")).unwrap();
    // The gap is visible — never silent.
    assert!(
        frame.contains("preview error") || frame.contains("MockNotConfigured"),
        "frame: {frame}"
    );
}

#[test]
fn cli_preview_runs_are_byte_identical_and_key_sensitive() {
    let d = tmp_dir("preview_det");
    let src = d.join("counter.nx");
    fs::write(
        &src,
        r#"use std::collections::Vec;
use ui::{State, ClickEvent};

pub component Counter(label: borrow str, start: I32) {
    let initial = *start
    state count = initial
    view {
        Row(gap: 8.0) {
            Text(text: label)
            Text(text: count.get())
            Button(label: "+", on_click: move |_| count.set(count.get() + 1))
        }
    }
}
"#,
    )
    .unwrap();
    let fixture = d.join("fixture.json");
    fs::write(
        &fixture,
        r#"{"schema":"nexa.ui.state-fixture/v1","component":"Counter","states":{"count":10}}"#,
    )
    .unwrap();
    let props = d.join("props.json");
    fs::write(&props, r#"{"label":"hi","start":0}"#).unwrap();

    let run = |out_name: &str| {
        let out = d.join(out_name);
        let r = Command::new(nexa_bin())
            .arg("preview")
            .arg(&src)
            .args(["--component", "Counter"])
            .arg("--props")
            .arg(&props)
            .arg("--fixture")
            .arg(&fixture)
            .args(["--event", "on_click@0,3"])
            .arg("-o")
            .arg(&out)
            .output()
            .unwrap();
        assert!(r.status.success());
        out
    };
    let a = run("out_a");
    let b = run("out_b");
    // Identical inputs -> byte-identical artifacts (§6).
    for name in [
        "frame.txt",
        "provenance.json",
        "inspector.json",
        "diagnostics.json",
    ] {
        let x = fs::read(a.join(name)).unwrap();
        let y = fs::read(b.join(name)).unwrap();
        assert_eq!(x, y, "artifact {name} must be byte-identical across runs");
    }

    // The determinism key is input-sensitive: changing the fixture moves it.
    fs::write(
        &fixture,
        r#"{"schema":"nexa.ui.state-fixture/v1","component":"Counter","states":{"count":11}}"#,
    )
    .unwrap();
    let c = run("out_c");
    // Substring extraction keeps the test dependency-free.
    let extract = |out: &PathBuf| -> String {
        let s = fs::read_to_string(out.join("provenance.json")).unwrap();
        s.split("\"determinism_key\":\"")
            .nth(1)
            .and_then(|rest| rest.split('"').next())
            .unwrap_or("")
            .to_string()
    };
    let ka = extract(&a);
    let kc = extract(&c);
    assert!(!ka.is_empty(), "determinism_key present in provenance");
    assert_ne!(
        ka, kc,
        "determinism_key must change when the fixture changes"
    );
}

#[test]
fn cli_preview_writes_svg_that_is_byte_identical_across_runs() {
    let d = tmp_dir("preview_svg");
    let src = d.join("counter.nx");
    fs::write(
        &src,
        r#"use std::collections::Vec;
use ui::{State, ClickEvent};

pub component Counter(label: borrow str, start: I32) {
    let initial = *start
    state count = initial
    view {
        Row(gap: 8.0) {
            Text(text: label)
            Text(text: count.get())
            Button(label: "+", on_click: move |_| count.set(count.get() + 1))
        }
    }
}
"#,
    )
    .unwrap();
    let props = d.join("props.json");
    fs::write(&props, r#"{"label":"hi & <bye>","start":0}"#).unwrap();
    let run = |tag: &str| -> PathBuf {
        let out = d.join(format!("out_{tag}"));
        let r = Command::new(nexa_bin())
            .arg("preview")
            .arg(&src)
            .args(["--component", "Counter"])
            .arg("--props")
            .arg(&props)
            .arg("-o")
            .arg(&out)
            .output()
            .unwrap();
        assert!(
            r.status.success(),
            "run {tag} failed: {}",
            String::from_utf8_lossy(&r.stderr)
        );
        out
    };
    let a = run("a");
    let b = run("b");
    let svg_a = fs::read(a.join("preview.svg")).unwrap();
    let svg_b = fs::read(b.join("preview.svg")).unwrap();
    // Determinism: identical inputs -> byte-identical SVG (§6.2).
    assert_eq!(svg_a, svg_b, "preview.svg differs across identical runs");
    let svg = String::from_utf8(svg_a).unwrap();
    assert!(svg.starts_with("<?xml version=\"1.0\" encoding=\"UTF-8\"?>"));
    assert!(svg.contains("nexa.preview.provenance/v1"));
    assert!(svg.contains("SIMULATED PREVIEW"));
    assert!(svg.contains("nexa.preview.svg/v1"));
    // Escaped text from the 9E shaped runs.
    assert!(svg.contains("hi &amp; &lt;bye&gt;"));
    // Default device = phone (390x844dp).
    assert!(svg.contains("viewBox=\"0 0 24960 54016\""));
}

#[test]
fn cli_preview_svg_device_presets_and_validation() {
    let d = tmp_dir("preview_svg_device");
    let src = d.join("t.nx");
    fs::write(
        &src,
        r#"use std::collections::Vec;
use ui::State;

pub component T() {
    view {
        Column {
            Text(text: "device")
        }
    }
}
"#,
    )
    .unwrap();
    // Preset: tablet 800x1280dp = 51200x81920 LU.
    let out = d.join("out_tablet");
    let r = Command::new(nexa_bin())
        .arg("preview")
        .arg(&src)
        .args(["--component", "T", "--device", "tablet"])
        .arg("-o")
        .arg(&out)
        .output()
        .unwrap();
    assert!(
        r.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&r.stderr)
    );
    let svg = fs::read_to_string(out.join("preview.svg")).unwrap();
    assert!(svg.contains("viewBox=\"0 0 51200 81920\""), "{svg}");
    assert!(svg.contains("width=\"800\""));
    assert!(svg.contains("height=\"1280\""));
    // Custom size.
    let out = d.join("out_custom");
    let r = Command::new(nexa_bin())
        .arg("preview")
        .arg(&src)
        .args(["--component", "T", "--device", "240x320"])
        .arg("-o")
        .arg(&out)
        .output()
        .unwrap();
    assert!(r.status.success());
    let svg = fs::read_to_string(out.join("preview.svg")).unwrap();
    assert!(svg.contains("viewBox=\"0 0 15360 20480\""));
    // Invalid sizes are rejected as usage errors (never coerced).
    for bad in ["0x0", "abc", "-5x100"] {
        let r = Command::new(nexa_bin())
            .arg("preview")
            .arg(&src)
            .args(["--component", "T", "--device", bad])
            .arg("-o")
            .arg(d.join("out_bad"))
            .output()
            .unwrap();
        assert_eq!(r.status.code(), Some(2), "device {bad} should be rejected");
        assert!(String::from_utf8_lossy(&r.stderr).contains("invalid viewport"));
    }
    // Unknown theme is a usage error.
    let r = Command::new(nexa_bin())
        .arg("preview")
        .arg(&src)
        .args(["--component", "T", "--theme", "nope"])
        .arg("-o")
        .arg(d.join("out_theme"))
        .output()
        .unwrap();
    assert_eq!(r.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&r.stderr).contains("unknown built-in theme"));
}

#[test]
fn cli_preview_svg_bounds_visualization_option() {
    let d = tmp_dir("preview_svg_bounds");
    let src = d.join("t.nx");
    fs::write(
        &src,
        r#"use std::collections::Vec;
use ui::State;

pub component T() {
    view {
        Column {
            Text(text: "bounds")
            Button(label: "go", on_click: move |_| ())
        }
    }
}
"#,
    )
    .unwrap();
    let out = d.join("out");
    let r = Command::new(nexa_bin())
        .arg("preview")
        .arg(&src)
        .args(["--component", "T", "--bounds"])
        .arg("-o")
        .arg(&out)
        .output()
        .unwrap();
    assert!(
        r.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&r.stderr)
    );
    let svg = fs::read_to_string(out.join("preview.svg")).unwrap();
    assert!(svg.contains("id=\"layout-bounds\""), "{svg}");
    assert!(svg.contains("data-kind=\"Flow\""));
    assert!(svg.contains("data-kind=\"Text\""));
    assert!(svg.contains("data-kind=\"Button\""));
}

#[test]
fn cli_screenshot_svg_deterministic_with_provenance_and_golden_hash() {
    let d = tmp_dir("screenshot_det");
    let src = d.join("app.nx");
    fs::write(
        &src,
        r#"use std::collections::Vec;
use ui::State;

pub component Main() {
    state count = 5
    view {
        Column {
            Text(text: "Hello screenshot")
            Text(text: count.get())
            Button(label: "tap", on_click: move |_| count.set(count.get() + 1))
        }
    }
}
"#,
    )
    .unwrap();
    let run = |tag: &str| -> PathBuf {
        let out = d.join(format!("run_{tag}"));
        fs::create_dir_all(&out).unwrap();
        let r = Command::new(nexa_bin())
            .current_dir(&d)
            .arg("screenshot")
            .arg("app.nx")
            .args(["--component", "Main"])
            .arg("-o")
            .arg(out.join("shot.svg"))
            .output()
            .unwrap();
        assert!(
            r.status.success(),
            "run {tag} failed: {}",
            String::from_utf8_lossy(&r.stderr)
        );
        out.join("shot.svg")
    };
    let a = fs::read(run("a")).unwrap();
    let b = fs::read(run("b")).unwrap();
    // Determinism (PREVIEW_ARCHITECTURE §6/§7 W4): identical inputs ->
    // byte-identical artifact.
    assert_eq!(a, b, "screenshot differs across identical runs");
    // Golden snapshot with a stable hash.
    let hash = nexa_codegen::sha256::hex(&a);
    assert_eq!(
        hash, "e628b2b0ec622877ea65f52ed2f32d7f687de4367eaf42e1032340e35a34ea22",
        "screenshot projection changed — review and update the golden hash deliberately"
    );
    let svg = String::from_utf8(a).unwrap();
    assert!(svg.starts_with("<?xml version=\"1.0\" encoding=\"UTF-8\"?>"));
    // Provenance + mode labels carried (never dropped).
    assert!(svg.contains("nexa.preview.provenance/v1"));
    assert!(svg.contains("nexa.preview.svg/v1"));
    assert!(svg.contains("SIMULATED PREVIEW"));
    assert!(svg.contains("determinism_key"));
    // Text from 9E shaped runs.
    assert!(svg.contains("Hello screenshot"));
    // Default size = phone (390x844dp) when no --size/--device given.
    assert!(svg.contains("viewBox=\"0 0 24960 54016\""));
}

#[test]
fn cli_screenshot_validates_size_device_presets_and_conflicts() {
    let d = tmp_dir("screenshot_size");
    let src = d.join("app.nx");
    fs::write(
        &src,
        "pub component T() {\n    view {\n        Text(text: \"s\")\n    }\n}\n",
    )
    .unwrap();
    let run = |args: &[&str]| -> (Option<i32>, String) {
        let r = Command::new(nexa_bin())
            .current_dir(&d)
            .arg("screenshot")
            .arg("app.nx")
            .args(["--component", "T"])
            .args(args)
            .output()
            .unwrap();
        (
            r.status.code(),
            format!(
                "{}{}",
                String::from_utf8_lossy(&r.stdout),
                String::from_utf8_lossy(&r.stderr)
            ),
        )
    };
    // Preset: tablet 800x1280dp = 51200x81920 LU.
    let (code, _) = run(&["--device", "tablet", "-o", "t.svg"]);
    assert_eq!(code, Some(0));
    let svg = fs::read_to_string(d.join("t.svg")).unwrap();
    assert!(svg.contains("viewBox=\"0 0 51200 81920\""), "{svg}");
    // Custom --size.
    let (code, _) = run(&["--size", "240x320", "-o", "c.svg"]);
    assert_eq!(code, Some(0));
    let svg = fs::read_to_string(d.join("c.svg")).unwrap();
    assert!(svg.contains("viewBox=\"0 0 15360 20480\""));
    // Agreeing --size + --device is accepted.
    let (code, _) = run(&["--size", "800x1280", "--device", "tablet", "-o", "ok.svg"]);
    assert_eq!(code, Some(0));
    // Disagreeing --size + --device is rejected (no silent precedence).
    let (code, out) = run(&["--size", "240x320", "--device", "tablet", "-o", "x.svg"]);
    assert_eq!(code, Some(2));
    assert!(out.contains("specify different sizes"), "{out}");
    // Invalid/zero/negative/overflow/oversized dimensions are rejected.
    for bad in [
        "0x0",
        "abc",
        "-5x100",
        "360x",
        "x640",
        "360x640x1",
        "99999999999999999999x100",
        "99999x100",
    ] {
        let (code, out) = run(&["--size", bad, "-o", "bad.svg"]);
        assert_eq!(code, Some(2), "--size {bad} should be rejected");
        assert!(!out.is_empty());
    }
}

#[test]
fn cli_screenshot_validates_output_paths() {
    let d = tmp_dir("screenshot_paths");
    let src = d.join("app.nx");
    fs::write(
        &src,
        "pub component T() {\n    view {\n        Text(text: \"s\")\n    }\n}\n",
    )
    .unwrap();
    let run = |out: &std::path::Path| -> (Option<i32>, String) {
        let r = Command::new(nexa_bin())
            .current_dir(&d)
            .arg("screenshot")
            .arg("app.nx")
            .args(["--component", "T"])
            .arg("-o")
            .arg(out)
            .output()
            .unwrap();
        (
            r.status.code(),
            String::from_utf8_lossy(&r.stderr).to_string(),
        )
    };
    // Bad paths: existing directory, trailing separator, no file name,
    // escaping the working directory (lexically and absolutely).
    fs::create_dir_all(d.join("adir")).unwrap();
    assert_eq!(run(&d.join("adir")).0, Some(2));
    assert_eq!(run(std::path::Path::new("adir/")).0, Some(2));
    assert_eq!(run(std::path::Path::new("..")).0, Some(2));
    assert_eq!(run(std::path::Path::new("../escape.svg")).0, Some(2));
    assert_eq!(run(&std::env::temp_dir().join("outside.svg")).0, Some(2));
    // Default output path: <target-file-name>.screenshot.svg in the CWD.
    let (code, _) = run(std::path::Path::new(""));
    // empty string -o is a bad path (rejected before the default applies).
    assert_eq!(code, Some(2));
    // Nested good path is created and written.
    let (code, _) = run(std::path::Path::new("out/deep/shot.svg"));
    assert_eq!(code, Some(0));
    assert!(d.join("out/deep/shot.svg").is_file());
    // Overwriting an existing regular file is fine (deterministic re-render).
    let (code, _) = run(std::path::Path::new("out/deep/shot.svg"));
    assert_eq!(code, Some(0));
    #[cfg(unix)]
    {
        // Symlink escape is rejected (canonical path outside the CWD).
        std::os::unix::fs::symlink(std::env::temp_dir(), d.join("link")).unwrap();
        let (code, err) = run(std::path::Path::new("link/escape.svg"));
        assert_eq!(code, Some(2));
        assert!(err.contains("symlink"), "{err}");
    }
}

#[test]
fn cli_screenshot_rejects_invalid_targets() {
    let d = tmp_dir("screenshot_targets");
    let run = |target: &str, src_text: Option<&str>, component: &str| -> Option<i32> {
        if let Some(text) = src_text {
            fs::write(d.join(target), text).unwrap();
        }
        let r = Command::new(nexa_bin())
            .current_dir(&d)
            .arg("screenshot")
            .arg(target)
            .args(["--component", component])
            .arg("-o")
            .arg("shot.svg")
            .output()
            .unwrap();
        r.status.code()
    };
    // Missing target file.
    assert_eq!(run("missing.nx", None, "T"), Some(1));
    // Directory as target.
    fs::create_dir_all(d.join("adir")).unwrap();
    assert_eq!(run("adir", None, "T"), Some(1));
    // Source that does not compile.
    assert_eq!(run("broken.nx", Some("fn oops( {\n"), "T"), Some(1));
    // Unknown component.
    assert_eq!(
        run(
            "app.nx",
            Some("pub component T() {\n    view {\n        Text(text: \"s\")\n    }\n}\n"),
            "Nope"
        ),
        Some(1)
    );
}

#[test]
fn cli_screenshot_theme_and_bounds_flags_reach_the_projection() {
    let d = tmp_dir("screenshot_flags");
    fs::write(
        d.join("app.nx"),
        "pub component T() {\n    view {\n        Column {\n            Text(text: \"s\")\n        }\n    }\n}\n",
    )
    .unwrap();
    let r = Command::new(nexa_bin())
        .current_dir(&d)
        .arg("screenshot")
        .arg("app.nx")
        .args([
            "--component",
            "T",
            "--theme",
            "nexa-dark",
            "--bounds",
            "--size",
            "200x200",
        ])
        .arg("-o")
        .arg("shot.svg")
        .output()
        .unwrap();
    assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
    let svg = fs::read_to_string(d.join("shot.svg")).unwrap();
    assert!(svg.contains("id=\"layout-bounds\""));
    assert!(svg.contains("viewBox=\"0 0 12800 12800\""));
    // Theme identity is recorded in the provenance engine versions
    // (exact observability — PREVIEW_ARCHITECTURE §6.3).
    assert!(svg.contains("nexa-dark"));
    // Unknown theme is a usage error.
    let r = Command::new(nexa_bin())
        .current_dir(&d)
        .arg("screenshot")
        .arg("app.nx")
        .args(["--component", "T", "--theme", "nope"])
        .arg("-o")
        .arg("shot2.svg")
        .output()
        .unwrap();
    assert_eq!(r.status.code(), Some(2));
}

#[test]
fn cli_screenshot_format_png_is_honestly_rejected_and_svg_is_default() {
    let d = tmp_dir("screenshot_format");
    fs::write(
        d.join("app.nx"),
        "pub component T() {\n    view {\n        Text(text: \"s\")\n    }\n}\n",
    )
    .unwrap();
    let run = |args: &[&str]| -> (Option<i32>, String) {
        let r = Command::new(nexa_bin())
            .current_dir(&d)
            .arg("screenshot")
            .arg("app.nx")
            .args(["--component", "T"])
            .args(args)
            .output()
            .unwrap();
        (
            r.status.code(),
            String::from_utf8_lossy(&r.stderr).to_string(),
        )
    };
    // Default and explicit svg write the artifact.
    assert_eq!(run(&["-o", "a.svg"]).0, Some(0));
    assert_eq!(run(&["--format", "svg", "-o", "b.svg"]).0, Some(0));
    assert!(d.join("a.svg").is_file() && d.join("b.svg").is_file());
    // PNG is not implemented and never faked: a documented rejection that
    // names the limitation and the OPEN question it would resolve.
    let (code, err) = run(&["--format", "png", "-o", "c.png"]);
    assert_eq!(code, Some(2));
    assert!(err.contains("not implemented"), "{err}");
    assert!(err.contains("OQ-PRV-01"), "{err}");
    assert!(err.contains("docs/ui/SVG_PREVIEW.md"), "{err}");
    assert!(!d.join("c.png").exists(), "no PNG must ever be written");
    // Unknown formats are usage errors.
    let (code, err) = run(&["--format", "gif", "-o", "d.gif"]);
    assert_eq!(code, Some(2));
    assert!(err.contains("expected svg|png"), "{err}");
}

#[test]
fn cli_preview_web_bundle_is_written_and_byte_identical() {
    let d = tmp_dir("web_bundle");
    let src = d.join("app.nx");
    fs::write(
        &src,
        r#"use std::collections::Vec;
use ui::State;

pub component Main() {
    state count = 5
    view {
        Column {
            Text(text: "web viewer <b>bold</b>")
            Text(text: count.get())
            Button(label: "tap", on_click: move |_| count.set(count.get() + 1))
        }
    }
}
"#,
    )
    .unwrap();
    let run = |tag: &str| -> PathBuf {
        let out = d.join(format!("out_{tag}"));
        let r = Command::new(nexa_bin())
            .current_dir(&d)
            .arg("preview")
            .arg("app.nx")
            .args(["--component", "Main", "--web"])
            .arg("-o")
            .arg(&out)
            .output()
            .unwrap();
        assert!(
            r.status.success(),
            "run {tag} failed: {}",
            String::from_utf8_lossy(&r.stderr)
        );
        out
    };
    let a = run("a");
    let b = run("b");
    for name in ["viewer.html", "viewer.json", "frame.svg", "style.css"] {
        let bytes_a = fs::read(a.join(name)).unwrap();
        let bytes_b = fs::read(b.join(name)).unwrap();
        assert_eq!(bytes_a, bytes_b, "{name} differs across identical runs");
        assert!(!bytes_a.is_empty(), "{name} is empty");
    }
    let html = fs::read_to_string(a.join("viewer.html")).unwrap();
    // Panes + mode labels + provenance surfaced.
    for needle in [
        "SVG canvas",
        "Component tree",
        "Layout hierarchy",
        "State &amp; properties",
        "Viewport",
        "Errors &amp; warnings",
        "Preview fixtures &amp; mocks",
        "Supported animation information",
        "Provenance",
        "SIMULATED PREVIEW",
        "determinism_key",
        "web viewer &lt;b&gt;bold&lt;/b&gt;",
    ] {
        assert!(html.contains(needle), "viewer.html missing: {needle}");
    }
    // Untrusted content is escaped, never live.
    assert!(!html.contains("<script"), "no scripts in viewer page");
    assert!(!html.contains("<b>bold</b>"), "content must be escaped");
    // The standard preview artifacts are unchanged alongside the bundle.
    assert!(a.join("preview.svg").is_file());
    assert!(a.join("provenance.json").is_file());
}

#[test]
fn cli_preview_web_serve_flag_validation() {
    let d = tmp_dir("web_serve_flags");
    fs::write(
        d.join("app.nx"),
        "pub component T() {\n    view {\n        Text(text: \"s\")\n    }\n}\n",
    )
    .unwrap();
    let run = |args: &[&str]| -> Option<i32> {
        let r = Command::new(nexa_bin())
            .current_dir(&d)
            .arg("preview")
            .arg("app.nx")
            .args(["--component", "T"])
            .args(args)
            .arg("-o")
            .arg("out")
            .output()
            .unwrap();
        r.status.code()
    };
    // --port without --web-serve is a usage error.
    assert_eq!(run(&["--port", "8080"]), Some(2));
    // Invalid ports are rejected (overflow/non-numeric).
    assert_eq!(run(&["--web-serve", "--port", "99999"]), Some(2));
    assert_eq!(run(&["--web-serve", "--port", "abc"]), Some(2));
    assert_eq!(run(&["--web-serve", "--port", "-1"]), Some(2));
}

#[test]
fn cli_studio_bundle_renders_all_panels_deterministically() {
    let d = tmp_dir("studio_bundle");
    fs::write(
        d.join("app.nx"),
        r#"use ui::State;

pub component Main() {
    state count = 5
    view {
        Column {
            Text(text: "studio <b>bold</b>")
            Text(text: count.get())
            Button(label: "tap", on_click: move |_| count.set(count.get() + 1))
        }
    }
}

pub fn helper() {}
"#,
    )
    .unwrap();
    fs::write(
        d.join("nexa.toml"),
        r#"manifest_version = 1

[package]
name = "studio-app"
version = "0.3.1"
edition = "2027"

[dependencies]
utils = { path = "../utils" }
"#,
    )
    .unwrap();
    let run = |tag: &str| -> PathBuf {
        let out = d.join(format!("out_{tag}"));
        let r = Command::new(nexa_bin())
            .current_dir(&d)
            .arg("studio")
            .arg("app.nx")
            .args(["--component", "Main"])
            .arg("-o")
            .arg(&out)
            .output()
            .unwrap();
        assert!(
            r.status.success(),
            "run {tag} failed: {}",
            String::from_utf8_lossy(&r.stderr)
        );
        out
    };
    let a = run("a");
    let b = run("b");
    for name in [
        "studio.html",
        "studio.json",
        "frame.svg",
        "frame.txt",
        "style.css",
    ] {
        let bytes_a = fs::read(a.join(name)).unwrap();
        let bytes_b = fs::read(b.join(name)).unwrap();
        assert_eq!(bytes_a, bytes_b, "{name} differs across identical runs");
        assert!(!bytes_a.is_empty(), "{name} is empty");
    }
    let html = fs::read_to_string(a.join("studio.html")).unwrap();
    for panel in [
        "Project explorer",
        "Code view (read-only)",
        "Diagnostics",
        "Build status &amp; build logs",
        "Preview panel (TUI + SVG)",
        "Component inspector",
        "State inspector",
        "TUI output viewer",
        "SVG viewer",
        "Recovery history",
        "Editor (LSP)",
        "Provenance &amp; open items",
    ] {
        assert!(html.contains(panel), "missing panel: {panel}");
    }
    // Real content from the structured surfaces.
    assert!(html.contains("studio-app"), "manifest name shown");
    assert!(html.contains("0.3.1"), "manifest version shown");
    assert!(html.contains("../utils"), "dependency edge shown");
    assert!(html.contains("helper"), "symbol outline shown");
    assert!(html.contains("count"), "state inspector shown");
    assert!(html.contains("preview evaluate"), "build step shown");
    // Honesty (Stage L3): real NACR audit history (honest empty state when absent, never fabricated)
    // and real Stage L1+L2 LSP capability matrix (Studio stays read-only; DAP deferred).
    assert!(html.contains("No NACR recovery audit log found"));
    assert!(html.contains("fabricates none"));
    assert!(html.contains("nexa lsp --root"));
    assert!(html.contains("textDocument/publishDiagnostics"));
    assert!(html.contains("dapServer (false"));
    // Untrusted content escaped; page script-free.
    assert!(!html.contains("<script"), "no scripts in studio page");
    assert!(!html.contains("<b>bold</b>"), "content must be escaped");
    assert!(
        html.matches("SIMULATED PREVIEW").count() >= 12,
        "every pane mode-labelled"
    );
    // Structured data document.
    let json = fs::read_to_string(a.join("studio.json")).unwrap();
    assert!(json.contains("nexa.studio.session/v1"));
    assert!(json.contains("nexa.studio.project/v1"));
    assert!(json.contains("nexa.studio.outline/v1"));
    assert!(json.contains("nexa.ui.state-inspector/v1"));
}

#[test]
fn cli_studio_flag_validation_and_missing_inputs() {
    let d = tmp_dir("studio_flags");
    fs::write(
        d.join("app.nx"),
        "pub component T() {\n    view {\n        Text(text: \"s\")\n    }\n}\n",
    )
    .unwrap();
    let run = |args: &[&str]| -> (Option<i32>, String) {
        let r = Command::new(nexa_bin())
            .current_dir(&d)
            .arg("studio")
            .args(args)
            .output()
            .unwrap();
        (
            r.status.code(),
            String::from_utf8_lossy(&r.stderr).to_string(),
        )
    };
    // --port without --serve is a usage error.
    let (code, err) = run(&["app.nx", "--component", "T", "--port", "8080", "-o", "out"]);
    assert_eq!(code, Some(2), "{err}");
    // Missing -o is a usage error.
    let (code, err) = run(&["app.nx", "--component", "T"]);
    assert_eq!(code, Some(2), "{err}");
    assert!(
        err.contains("output"),
        "mentions the missing output dir: {err}"
    );
    // Missing source file is an I/O usage error.
    let (code, _) = run(&["missing.nx", "--component", "T", "-o", "out2"]);
    assert_eq!(code, Some(2));
    // Invalid ports rejected.
    let (code, _) = run(&[
        "app.nx",
        "--component",
        "T",
        "--serve",
        "--port",
        "99999",
        "-o",
        "out3",
    ]);
    assert_eq!(code, Some(2));
}

#[test]
fn cli_studio_static_analysis_without_component_is_honest() {
    let d = tmp_dir("studio_static");
    fs::write(
        d.join("app.nx"),
        "pub component T() {\n    view {\n        Text(text: \"s\")\n    }\n}\n",
    )
    .unwrap();
    let out = d.join("out");
    let r = Command::new(nexa_bin())
        .current_dir(&d)
        .arg("studio")
        .arg("app.nx")
        .arg("-o")
        .arg(&out)
        .output()
        .unwrap();
    assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
    let html = fs::read_to_string(out.join("studio.html")).unwrap();
    // Static-analysis session: no behavioral claim, preview skipped note.
    // The mode badge is ADR-0031's STATIC ANALYSIS (not SIMULATED PREVIEW).
    assert!(html.contains("skipped — no `--component` selected"));
    assert!(
        html.contains("STATIC ANALYSIS"),
        "mode badge = static analysis"
    );
    assert!(html.contains("static-analysis"), "mode string surfaced");
    assert!(
        !html.contains("SIMULATED PREVIEW"),
        "no simulated claim when static"
    );
}

#[test]
fn cli_studio_broken_source_reports_diagnostics_and_writes_bundle() {
    let d = tmp_dir("studio_broken");
    fs::write(d.join("app.nx"), "pub component Broken( {\n    view {\n").unwrap();
    let out = d.join("out");
    let r = Command::new(nexa_bin())
        .current_dir(&d)
        .arg("studio")
        .arg("app.nx")
        .args(["--component", "Broken"])
        .arg("-o")
        .arg(&out)
        .output()
        .unwrap();
    // Compile failure is exit 1 — but the Studio bundle still lands so the
    // problems view works (that is the point of the tool).
    assert_eq!(
        r.status.code(),
        Some(1),
        "{}",
        String::from_utf8_lossy(&r.stderr)
    );
    let html = fs::read_to_string(out.join("studio.html")).unwrap();
    let json = fs::read_to_string(out.join("studio.json")).unwrap();
    assert!(html.contains("parse"), "build step recorded");
    assert!(html.contains("failed"), "failed step shown");
    assert!(
        json.contains("nexa.studio.session/v1"),
        "bundle written despite errors"
    );
    // The diagnostics projection carries parser codes/spans.
    assert!(json.contains("E0"), "diagnostic codes present");
}

// ── Phase 12B / PD-10: whole-file `nexa fmt` must never silently delete
// comments (plan B-2, Contract §13; OQ-EDT-01 mitigated fail-closed). ──

#[test]
fn fmt_refuses_commented_file_in_place_and_leaves_it_untouched() {
    let dir = tmp_dir("fmt_comment");
    let f = dir.join("sample.nx");
    let src = "// leading comment must survive\nfn add(a: I32, b: I32) = a+b*2 // trailing comment\n/// doc comment\nfn main() = add(1, 2)\n";
    fs::write(&f, src).unwrap();
    let r = Command::new(nexa_bin())
        .args(["fmt"])
        .arg(&f)
        .output()
        .unwrap();
    assert_eq!(
        r.status.code(),
        Some(1),
        "stderr={}",
        String::from_utf8_lossy(&r.stderr)
    );
    assert!(
        String::from_utf8_lossy(&r.stderr).contains("comment"),
        "stderr={}",
        String::from_utf8_lossy(&r.stderr)
    );
    assert_eq!(
        fs::read_to_string(&f).unwrap(),
        src,
        "commented file must be byte-identical after refusal"
    );
}

#[test]
fn fmt_refuses_commented_file_stdout_mode() {
    let dir = tmp_dir("fmt_comment_stdout");
    let f = dir.join("sample.nx");
    fs::write(&f, "/* block */ fn answer() = 42\n").unwrap();
    let r = Command::new(nexa_bin())
        .args(["fmt", "--stdout"])
        .arg(&f)
        .output()
        .unwrap();
    assert_eq!(
        r.status.code(),
        Some(1),
        "stderr={}",
        String::from_utf8_lossy(&r.stderr)
    );
    assert!(
        r.stdout.is_empty(),
        "stdout={}",
        String::from_utf8_lossy(&r.stdout)
    );
}

#[test]
fn fmt_refuses_commented_file_check_mode() {
    let dir = tmp_dir("fmt_comment_check");
    let f = dir.join("sample.nx");
    let src = "fn a() = 1\n// trailing file comment\n";
    fs::write(&f, src).unwrap();
    let r = Command::new(nexa_bin())
        .args(["fmt", "--check"])
        .arg(&f)
        .output()
        .unwrap();
    assert_eq!(
        r.status.code(),
        Some(1),
        "stderr={}",
        String::from_utf8_lossy(&r.stderr)
    );
    assert_eq!(fs::read_to_string(&f).unwrap(), src);
}

#[test]
fn fmt_refuses_block_doc_and_nested_comments() {
    let dir = tmp_dir("fmt_comment_kinds");
    let f = dir.join("sample.nx");
    let src = "/* outer /* nested */ still comment */\n/// doc line\nfn a() = 1\n";
    fs::write(&f, src).unwrap();
    let r = Command::new(nexa_bin())
        .args(["fmt"])
        .arg(&f)
        .output()
        .unwrap();
    assert_eq!(
        r.status.code(),
        Some(1),
        "stderr={}",
        String::from_utf8_lossy(&r.stderr)
    );
    assert_eq!(fs::read_to_string(&f).unwrap(), src);
}

#[test]
fn fmt_formats_comment_free_file() {
    let dir = tmp_dir("fmt_plain");
    let f = dir.join("sample.nx");
    fs::write(&f, "fn add(a: I32, b: I32) = a+b*2\n").unwrap();
    let r = Command::new(nexa_bin())
        .args(["fmt"])
        .arg(&f)
        .output()
        .unwrap();
    assert!(
        r.status.success(),
        "stderr={}",
        String::from_utf8_lossy(&r.stderr)
    );
    let out = fs::read_to_string(&f).unwrap();
    assert!(out.contains("(a + (b * 2))"), "formatted={out}");
}

#[test]
fn fmt_allows_comment_markers_inside_string_literals() {
    let dir = tmp_dir("fmt_string_commentlike");
    let f = dir.join("sample.nx");
    fs::write(&f, "fn label() = \"// not a comment /* also not */\"\n").unwrap();
    let r = Command::new(nexa_bin())
        .args(["fmt", "--stdout"])
        .arg(&f)
        .output()
        .unwrap();
    assert!(
        r.status.success(),
        "stderr={}",
        String::from_utf8_lossy(&r.stderr)
    );
    let out = String::from_utf8_lossy(&r.stdout);
    assert!(
        out.contains("\"// not a comment /* also not */\""),
        "stdout={out}"
    );
}
