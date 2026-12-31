use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU64, Ordering};

use nexa_ast::Surface;
use nexa_codegen::{
    ArtifactKind, BuildProfile, CodegenBackend, CodegenOptions, CodegenOutput, E_CODEGEN,
    E_UNSUPPORTED_PROFILE, OverflowMode, RuntimeProfile, Sanitizer, TargetSpec, discover_toolchain,
    sha256,
};
use nexa_codegen_c::C11Backend;
use nexa_hir::{lower_to_hir, verify_hir};
use nexa_mir::{OptLevel, compile_hir_to_verified_mir};
use nexa_parser::parse;
use nexa_sema::analyze_full;
use nexa_sema::model::SourceUnit;
use nexa_source::SourceMap;

static SEQ: AtomicU64 = AtomicU64::new(0);

fn tmp_dir(tag: &str) -> PathBuf {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let d = std::env::temp_dir().join(format!("nexa_cg_test_{tag}_{}_{}", std::process::id(), n));
    fs::create_dir_all(&d).unwrap();
    d
}

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

#[allow(clippy::too_many_arguments)]
fn build_file(
    path: &Path,
    out_path: &Path,
    kind: ArtifactKind,
    opt: OptLevel,
    overflow: OverflowMode,
    sanitizers: Vec<Sanitizer>,
    strip: bool,
    link_args: Vec<String>,
) -> Result<CodegenOutput, nexa_diag::Diagnostics> {
    build_file_with(
        path, out_path, kind, opt, overflow, sanitizers, strip, link_args, None,
    )
}

/// [`build_file`] with an explicit runtime profile (the plain helper always
/// analyses against the default `core` profile).
#[allow(clippy::too_many_arguments)]
fn build_file_profiled(
    path: &Path,
    out_path: &Path,
    kind: ArtifactKind,
    opt: OptLevel,
    overflow: OverflowMode,
    sanitizers: Vec<Sanitizer>,
    strip: bool,
    link_args: Vec<String>,
    runtime_profile: RuntimeProfile,
) -> Result<CodegenOutput, nexa_diag::Diagnostics> {
    build_file_with(
        path,
        out_path,
        kind,
        opt,
        overflow,
        sanitizers,
        strip,
        link_args,
        Some(runtime_profile),
    )
}

#[allow(clippy::too_many_arguments)]
fn build_file_with(
    path: &Path,
    out_path: &Path,
    kind: ArtifactKind,
    opt: OptLevel,
    overflow: OverflowMode,
    sanitizers: Vec<Sanitizer>,
    strip: bool,
    link_args: Vec<String>,
    runtime_profile: Option<RuntimeProfile>,
) -> Result<CodegenOutput, nexa_diag::Diagnostics> {
    let src = fs::read_to_string(path).unwrap();
    let mut sources = SourceMap::new();
    let file = sources.add_file(path.to_path_buf(), src.clone());
    let parsed = parse(file, &src, Surface::Mixed);
    assert!(!parsed.diagnostics.has_errors(), "{:?}", parsed.diagnostics);
    let analysis = analyze_full(
        vec![SourceUnit {
            file,
            module_path: Vec::new(),
            program: parsed.program,
        }],
        &mut sources,
        Surface::Mixed,
    );
    assert!(
        !analysis.diagnostics.has_errors(),
        "sema failed on {}:\n{}",
        path.display(),
        analysis
            .diagnostics
            .as_slice()
            .iter()
            .map(|d| d.render(&sources))
            .collect::<Vec<_>>()
            .join("\n")
    );
    let (hir, hdiags) = lower_to_hir(&analysis);
    assert!(!hdiags.has_errors(), "{:?}", hdiags);
    let hv = verify_hir(&hir);
    assert!(!hv.has_errors(), "{:?}", hv);
    let (verified, stats) = compile_hir_to_verified_mir(&hir, opt).expect("MIR verify failed");
    let mut opts = CodegenOptions::for_host(
        out_path.to_path_buf(),
        if opt == OptLevel::O0 {
            BuildProfile::Debug
        } else {
            BuildProfile::Release
        },
    );
    opts.artifact_kind = kind;
    opts.opt_level = opt;
    opts.overflow = overflow;
    opts.sanitizers = sanitizers;
    opts.strip = strip;
    opts.link_args = link_args;
    opts.opt_stats = stats;
    if let Some(profile) = runtime_profile {
        opts.runtime_profile = profile;
    }
    C11Backend.emit_and_link(&verified, &sources, &opts)
}

/// docs/ui/UI_LANGUAGE.md §10.1 V-01 — children property, state, handler,
/// conditional. The canonical end-to-end UI fixture.
fn v01_toggle_source() -> String {
    concat!(
        "use std::collections::Vec;\n",
        "use ui::{State, ClickEvent};\n",
        "\n",
        "pub component Toggle(label: borrow str, take children: Vec<ui::Node>) {\n",
        "    state open: Bool = false\n",
        "\n",
        "    view {\n",
        "        Column(gap: 4.0) {\n",
        "            Button(label: label, on_click: move |_| open.set(!open.get()))\n",
        "            if open.get() {\n",
        "                { children }\n",
        "            }\n",
        "        }\n",
        "    }\n",
        "}\n",
    )
    .to_string()
}

fn build_and_run_src(
    tag: &str,
    src: &str,
    opt: OptLevel,
    overflow: OverflowMode,
    sanitizers: Vec<Sanitizer>,
) -> Output {
    let dir = tmp_dir(tag);
    let nx = dir.join("main.nx");
    let bin = dir.join("app");
    fs::write(&nx, src).unwrap();
    build_file(
        &nx,
        &bin,
        ArtifactKind::Executable,
        opt,
        overflow,
        sanitizers,
        false,
        Vec::new(),
    )
    .expect("build failed");
    let out = Command::new(&bin).output().expect("exec failed");
    let _ = fs::remove_dir_all(&dir);
    out
}

#[test]
fn native_examples_exact_output_and_differential_o0_o1_o2() {
    let root = repo_root();
    let cases = [
        ("examples/native/01_hello.nx", "Hello from native Nexa!\n"),
        (
            "examples/native/02_arithmetic_and_control.nx",
            "3628800\n610\n55\n42\n0\nzero\nneg\nsmall\nlarge\n",
        ),
        (
            "examples/native/03_structs_enums_generics.nx",
            "12\n48\n0\n25\n42\nok\n10\n14\n",
        ),
        (
            "examples/native/04_errors_and_try.nx",
            "42\ntrue\ntrue\n8\ntrue\ntrue\n",
        ),
        (
            "examples/native/05_ownership_and_cleanup.nx",
            "body\ndefer:2\ndefer:1\ndrop:second\ndrop:first\nmoved\ndrop:cond\nafter_if\nafter_if\ndrop:cond\n11\nnexa-native\n3\n20\n30\n2\n15\n42\n",
        ),
        (
            "examples/native/06_closures_and_fnptr.nx",
            "42\n7\n42\n123\n",
        ),
        ("examples/native/07_modules/main.nx", "39\n"),
    ];
    for (rel, expected) in cases {
        let path = root.join(rel);
        for opt in [OptLevel::O0, OptLevel::O1, OptLevel::O2] {
            let dir = tmp_dir("ex");
            let bin = dir.join("app");
            let sans = if opt == OptLevel::O1
                && (rel.contains("01_") || rel.contains("02_") || rel.contains("05_"))
            {
                vec![Sanitizer::Address, Sanitizer::Undefined]
            } else {
                Vec::new()
            };
            build_file(
                &path,
                &bin,
                ArtifactKind::Executable,
                opt,
                OverflowMode::Checked,
                sans,
                false,
                Vec::new(),
            )
            .unwrap_or_else(|e| panic!("failed {rel} at {opt:?}: {e:?}"));
            let out = Command::new(&bin).output().unwrap();
            let _ = fs::remove_dir_all(&dir);
            assert!(
                out.status.success(),
                "{rel} at {opt:?} exited {:?}, stderr={}",
                out.status,
                String::from_utf8_lossy(&out.stderr)
            );
            assert_eq!(
                String::from_utf8_lossy(&out.stdout),
                expected,
                "stdout mismatch for {rel} at {opt:?}"
            );
        }
    }
}

#[test]
fn language_examples_compile_and_run() {
    let root = repo_root();
    for (rel, expected) in [
        ("examples/language/hello_compact.nx", "Nexa\n"),
        ("examples/language/hello_pro.nx", "Nexa\n"),
        ("examples/language/errors.nx", ""),
        ("examples/language/modules/src/main.nx", "5\n"),
    ] {
        let dir = tmp_dir("lang");
        let bin = dir.join("app");
        build_file(
            &root.join(rel),
            &bin,
            ArtifactKind::Executable,
            OptLevel::O0,
            OverflowMode::Checked,
            vec![Sanitizer::Address, Sanitizer::Undefined],
            false,
            Vec::new(),
        )
        .unwrap();
        let out = Command::new(&bin).output().unwrap();
        let _ = fs::remove_dir_all(&dir);
        assert!(out.status.success(), "{rel}: {:?}", out.status);
        assert_eq!(String::from_utf8_lossy(&out.stdout), expected);
    }

    for rel in [
        "examples/language/ownership.nx",
        "examples/language/equivalence.nx",
        "examples/language/ffi_examples.nx",
    ] {
        let dir = tmp_dir("lang_obj");
        let obj = dir.join("mod.o");
        build_file(
            &root.join(rel),
            &obj,
            ArtifactKind::Object,
            OptLevel::O2,
            OverflowMode::Checked,
            Vec::new(),
            false,
            Vec::new(),
        )
        .unwrap_or_else(|e| panic!("failed {rel}: {e:?}"));
        let bytes = fs::read(&obj).unwrap();
        assert_eq!(&bytes[..4], b"\x7fELF");
        let _ = fs::remove_dir_all(&dir);
    }
}

#[test]
fn checked_overflow_default_in_release_and_wrap_opt_in() {
    let src = "\
use std::console::{print, IoError};
fn main() -> Result<(), IoError> {
    let x: I32 = 2147483647
    let y: I32 = 1
    let z = x + y
    print(z)?
    Ok(())
}";
    // Even at -O2 (release), default overflow is Checked and must abort.
    let checked = build_and_run_src("ovf_chk", src, OptLevel::O2, OverflowMode::Checked, vec![]);
    assert!(!checked.status.success(), "expected overflow abort");
    assert!(String::from_utf8_lossy(&checked.stderr).contains("overflow"));

    // With explicit `--overflow wrap`, returns I32::MIN with zero UB under UBSan.
    let wrapped = build_and_run_src(
        "ovf_wrap",
        src,
        OptLevel::O2,
        OverflowMode::Wrap,
        vec![Sanitizer::Undefined],
    );
    assert!(wrapped.status.success(), "{:?}", wrapped.status);
    assert_eq!(String::from_utf8_lossy(&wrapped.stdout), "-2147483648\n");
}

#[test]
fn runtime_safety_traps_and_main_err_exit() {
    let cases = [
        (
            "div0",
            "fn main() -> () { let a: I32 = 10; let b: I32 = 0; let _ = a / b; }",
            "divide by zero",
        ),
        (
            "divmin",
            "fn main() -> () { let a: I32 = -2147483647 - 1; let b: I32 = -1; let _ = a / b; }",
            "overflow",
        ),
        (
            "shl_oob",
            "fn main() -> () { let a: I32 = 1; let b: I32 = 32; let _ = a << b; }",
            "shift",
        ),
        (
            "idx_oob",
            "fn main() -> () { let a: [I32; 2] = [1, 2]; let i: Usize = 5; let _ = a[i]; }",
            "bounds",
        ),
        (
            "panic_msg",
            "fn main() -> () { std::panic(\"boom-42\"); }",
            "boom-42",
        ),
        (
            "assert_fail",
            "fn main() -> () { std::assert(false); }",
            "assertion failed",
        ),
    ];
    for (tag, src, needle) in cases {
        let out = build_and_run_src(tag, src, OptLevel::O0, OverflowMode::Checked, vec![]);
        assert!(!out.status.success(), "{tag} must fail");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(stderr.contains(needle), "{tag} stderr={stderr}");
    }

    let err_main = "\
enum Boom { Failed }
fn main() -> Result<(), Boom> = Err(Boom::Failed)";
    let out = build_and_run_src(
        "err_main",
        err_main,
        OptLevel::O0,
        OverflowMode::Checked,
        vec![],
    );
    assert_eq!(out.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("Boom::Failed"), "stderr={stderr}");
}

#[test]
fn primitives_try_from_radix_write_and_inclusive_u8_range() {
    let src = "\
use std::console::{print, write, IoError};
use std::string::String;
fn main() -> Result<(), IoError> {
    write(\"A\")?
    write(\"B\")?
    print(\"\")?
    let hex: I32 = 0x10
    let oct: I32 = 0o10
    let bin: I32 = 0b1010
    print(hex + oct + bin)?
    print(3.5f64)?
    print(true)?
    print('λ')?
    print(String::from(\"hello world\").as_str().contains(\"world\"))?
    print(String::from(\"hello\").as_str().starts_with(\"he\"))?
    print(I8::try_from(127i32).ok().is_some())?
    print(I8::try_from(128i32).err().is_some())?
    let mut sum: U32 = 0
    for i in 0u8..=255u8 {
        sum += i as U32
    }
    print(sum)?
    let big: I128 = 1000000000000000000i128 * 1000i128
    print(big)?
    Ok(())
}";
    let out = build_and_run_src(
        "prims",
        src,
        OptLevel::O1,
        OverflowMode::Checked,
        vec![Sanitizer::Address, Sanitizer::Undefined],
    );
    assert!(
        out.status.success(),
        "{:?} {}",
        out.status,
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "AB\n34\n3.5\ntrue\nλ\ntrue\ntrue\ntrue\ntrue\n32640\n1000000000000000000000\n"
    );
}

#[test]
fn artifacts_visibility_strip_and_metadata() {
    let dir = tmp_dir("art");
    let lib_nx = dir.join("lib.nx");
    fs::write(
        &lib_nx,
        "\
fn secret(x: I32) -> I32 = x * 2
pub fn public_fn(x: I32) -> I32 = secret(x) + 1
",
    )
    .unwrap();

    // .o
    let obj = dir.join("lib.o");
    build_file(
        &lib_nx,
        &obj,
        ArtifactKind::Object,
        OptLevel::O1,
        OverflowMode::Checked,
        vec![],
        false,
        vec![],
    )
    .unwrap();
    let re = Command::new("readelf")
        .args(["-h"])
        .arg(&obj)
        .output()
        .unwrap();
    assert!(String::from_utf8_lossy(&re.stdout).contains("REL"));

    // .a
    let archive = dir.join("libdemo.a");
    let a_out = build_file(
        &lib_nx,
        &archive,
        ArtifactKind::StaticLib,
        OptLevel::O1,
        OverflowMode::Checked,
        vec![],
        false,
        vec![],
    )
    .unwrap();
    assert_eq!(&fs::read(&archive).unwrap()[..8], b"!<arch>\n");
    assert_eq!(a_out.metadata.exported_symbols, vec!["nx_u_public_fn"]);
    let nm = Command::new("nm").arg(&archive).output().unwrap();
    let nm_txt = String::from_utf8_lossy(&nm.stdout);
    assert!(nm_txt.contains(" T nx_u_public_fn"), "nm:\n{nm_txt}");
    assert!(
        !nm_txt.contains(" T nx_u_secret"),
        "secret leaked:\n{nm_txt}"
    );

    // .so
    let so = dir.join("libdemo.so");
    let so_out = build_file(
        &lib_nx,
        &so,
        ArtifactKind::SharedLib,
        OptLevel::O1,
        OverflowMode::Checked,
        vec![],
        false,
        vec![],
    )
    .unwrap();
    let nmd = Command::new("nm")
        .args(["-D", "--defined-only"])
        .arg(&so)
        .output()
        .unwrap();
    let nmd_txt = String::from_utf8_lossy(&nmd.stdout);
    assert!(nmd_txt.contains("nx_u_public_fn"), "nm -D:\n{nmd_txt}");
    assert!(
        !nmd_txt.contains("nx_u_secret"),
        "secret leaked in dylib:\n{nmd_txt}"
    );
    let json = so_out.metadata.to_json();
    assert!(json.contains("\"schema_version\": 1"));
    assert!(json.contains(&format!(
        "\"sha256\": \"{}\"",
        sha256::hex(&fs::read(&so).unwrap())
    )));
    assert!(json.contains("\"target_tier\": \"verified\""));
    assert!(json.contains("\"overflow\": \"checked\""));

    // Link a C driver against the Nexa static library (ABI round-trip).
    let tc = discover_toolchain(None, &TargetSpec::host()).unwrap();
    let driver_c = dir.join("driver.c");
    let driver_bin = dir.join("driver");
    fs::write(
        &driver_c,
        "#include <stdint.h>\n#include <stdio.h>\nextern int32_t nx_u_public_fn(const int32_t *x);\nint main(void){ int32_t v = 20; printf(\"%d\\n\", (int)nx_u_public_fn(&v)); return 0; }\n",
    )
    .unwrap();
    let st = Command::new(&tc.cc)
        .args(["-std=c11", "-Wall", "-Wextra", "-Werror"])
        .arg(&driver_c)
        .arg(&archive)
        .arg("-o")
        .arg(&driver_bin)
        .status()
        .unwrap();
    assert!(st.success());
    let run = Command::new(&driver_bin).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&run.stdout), "41\n");

    // Strip shrinks executable and preserves execution.
    let hello = repo_root().join("examples/native/01_hello.nx");
    let unstripped = dir.join("hello_u");
    let stripped = dir.join("hello_s");
    build_file(
        &hello,
        &unstripped,
        ArtifactKind::Executable,
        OptLevel::O2,
        OverflowMode::Checked,
        vec![],
        false,
        vec![],
    )
    .unwrap();
    let s_out = build_file(
        &hello,
        &stripped,
        ArtifactKind::Executable,
        OptLevel::O2,
        OverflowMode::Checked,
        vec![],
        true,
        vec![],
    )
    .unwrap();
    assert!(s_out.size_bytes < fs::metadata(&unstripped).unwrap().len());
    let run_s = Command::new(&stripped).output().unwrap();
    assert_eq!(
        String::from_utf8_lossy(&run_s.stdout),
        "Hello from native Nexa!\n"
    );

    // `#line` directives present.
    assert!(s_out.emitted_c.as_deref().unwrap().contains("#line "));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn extern_c_helper_linkage_round_trip() {
    let dir = tmp_dir("ffi");
    let helper_c = dir.join("helper.c");
    let helper_o = dir.join("helper.o");
    fs::write(
        &helper_c,
        "#include <stdint.h>\nint32_t c_triple_add(int32_t a, int32_t b) { return 3 * (a + b); }\n",
    )
    .unwrap();
    let tc = discover_toolchain(None, &TargetSpec::host()).unwrap();
    assert!(
        Command::new(&tc.cc)
            .args(["-std=c11", "-c"])
            .arg(&helper_c)
            .arg("-o")
            .arg(&helper_o)
            .status()
            .unwrap()
            .success()
    );
    let nx = dir.join("main.nx");
    fs::write(
        &nx,
        "\
use std::console::{print, IoError};
extern \"C\" {
    fn c_triple_add(a: I32, b: I32) -> I32;
}
fn main() -> Result<(), IoError> {
    let r = unsafe { c_triple_add(5, 9) }
    print(r)?
    Ok(())
}",
    )
    .unwrap();
    let bin = dir.join("app");
    build_file(
        &nx,
        &bin,
        ArtifactKind::Executable,
        OptLevel::O1,
        OverflowMode::Checked,
        vec![Sanitizer::Address, Sanitizer::Undefined],
        false,
        vec![helper_o.display().to_string()],
    )
    .unwrap();
    let out = Command::new(&bin).output().unwrap();
    assert!(out.status.success());
    assert_eq!(String::from_utf8_lossy(&out.stdout), "42\n");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn async_example_rejected_with_e0801() {
    let dir = tmp_dir("async");
    let obj = dir.join("async.o");
    let err = build_file(
        &repo_root().join("examples/language/async_examples.nx"),
        &obj,
        ArtifactKind::Object,
        OptLevel::O0,
        OverflowMode::Checked,
        vec![],
        false,
        vec![],
    )
    .expect_err("async must fail with E0801 under nxr-core");
    assert!(
        err.as_slice()
            .iter()
            .any(|d| d.code == E_UNSUPPORTED_PROFILE),
        "expected {E_UNSUPPORTED_PROFILE}, got {:?}",
        err
    );
    assert!(!obj.exists());
    let _ = fs::remove_dir_all(&dir);
}

/// X-27 codegen backstop: emission of a program that references `ui` types
/// fails with E0801 when the codegen runtime profile does not provide `ui`
/// (the default `core`), naming the module and the profile. Non-UI programs
/// under the same default are covered by every other test in this file.
#[test]
fn ui_component_in_core_profile_rejected_with_e0801() {
    let dir = tmp_dir("uigate");
    let nx = dir.join("main.nx");
    fs::write(
        &nx,
        "pub component Greet(label: borrow str) {\n\
         \x20   view { Text(text: label) }\n\
         }\n\
         \n\
         fn main() -> () {}\n",
    )
    .unwrap();
    let obj = dir.join("out.o");
    let err = build_file(
        &nx,
        &obj,
        ArtifactKind::Object,
        OptLevel::O0,
        OverflowMode::Checked,
        vec![],
        false,
        vec![],
    )
    .expect_err("UI in core profile must fail with E0801");
    assert!(
        err.as_slice()
            .iter()
            .any(|d| d.code == E_UNSUPPORTED_PROFILE),
        "expected {E_UNSUPPORTED_PROFILE}, got {:?}",
        err
    );
    assert!(
        err.as_slice().iter().any(|d| d
            .message
            .contains("module `ui` is not available in profile `core`")),
        "expected the X-27 module/profile message, got {:?}",
        err
    );
    assert!(!obj.exists());
    let _ = fs::remove_dir_all(&dir);
}

/// Sub-task 3 (X-27 positive case, deferred from sub-task 1 — report
/// §4/§11): with UI emission implemented, a `server`-profile component
/// containing UI builtins compiles to an object with `nxr_ui` embedded.
#[test]
fn ui_component_in_server_profile_builds_object() {
    let dir = tmp_dir("uiserver");
    let nx = dir.join("main.nx");
    fs::write(&nx, v01_toggle_source()).unwrap();
    let obj = dir.join("out.o");
    let out = build_file_profiled(
        &nx,
        &obj,
        ArtifactKind::Object,
        OptLevel::O0,
        OverflowMode::Checked,
        vec![],
        false,
        vec![],
        RuntimeProfile::Server,
    )
    .expect("server-profile UI component must build");
    assert!(obj.exists(), "object artifact must be produced");
    let c = out.emitted_c.expect("emitted C source");
    // Embedded runtime + generated calls for each builtin family (V-01).
    assert!(c.contains("NXR_UI_EMBEDDED"), "nxr_ui must be embedded");
    assert!(c.contains("nx_ui_state_slot(_"), "state slot call");
    assert!(
        c.contains("nx_ui_handler_new_erased(_nx_handler_adapter_"),
        "handler construction must use the erased handle-table ABI"
    );
    assert!(
        !c.contains("nx_ui_handler_new((nx_ui_thunk)"),
        "generated Handler::new must not use the legacy thunk ABI"
    );
    assert!(
        c.contains("_nx_handler_adapter_"),
        "per-closure adapter emitted"
    );
    assert!(
        c.lines().any(|line| {
            line.contains("nx_ui_handler_new_erased(_nx_handler_adapter_")
                && line.contains(", NULL,")
        }),
        "all-Copy captured env must use NULL drop glue"
    );
    assert!(
        c.contains("nx_ui_handler_drop(*p)"),
        "Handler drop helper emitted"
    );
    assert!(c.contains("nx_ui_element(_"), "element call");
    assert!(c.contains("nx_ui_context_child(_"), "context child call");
    let _ = fs::remove_dir_all(&dir);
}

/// The X-27 backstop must catch UI handle types with generics
/// (`Handler<T>` — `display_name` carries the arguments), not just the
/// monomorphic `Node`/`Context` signatures.
#[test]
fn erased_handler_adapter_call_and_owned_env_drop_end_to_end() {
    let dir = tmp_dir("handler_erased_e2e");
    let nx = dir.join("main.nx");
    fs::write(
        &nx,
        "use std::string::String;\n\
         use ui::Handler;\n\
         pub fn make_handler() -> Handler<Usize> {\n\
         \x20   let captured: String = String::from(\"four\")\n\
         \x20   Handler::new(move |event| { std::assert(event == captured.len_bytes()); })\n\
         }\n\
         pub fn call_through_language() -> () {\n\
         \x20   let handler = make_handler()\n\
         \x20   handler.call(4)\n\
         }\n\
         pub fn call_owned_event() -> () {\n\
         \x20   let handler = Handler::new(move |event: String| { std::assert(event.len_bytes() == 1); })\n\
         \x20   handler.call(String::from(\"x\"))\n\
         }\n",
    )
    .unwrap();
    let obj = dir.join("handler.o");
    let out = build_file_profiled(
        &nx,
        &obj,
        ArtifactKind::Object,
        OptLevel::O0,
        OverflowMode::Checked,
        vec![],
        false,
        vec![],
        RuntimeProfile::Server,
    )
    .expect("Handler::new and Handler::call must compile in the server profile");
    let mut c = out.emitted_c.expect("emitted C source");
    assert!(c.contains("static void _nx_handler_adapter_"));
    assert!(c.contains("void *event_ptr, size_t event_size)"));
    assert!(c.contains("nx_ui_handler_new_erased(_nx_handler_adapter_"));
    assert!(
        c.lines().any(|line| {
            line.contains("nx_ui_handler_new_erased(_nx_handler_adapter_")
                && line.contains("nx_drop_")
                && !line.contains(", NULL,")
        }),
        "non-Copy String environment must register generated drop glue"
    );
    assert!(
        c.contains("nx_ui_handler_call("),
        "Handler::call reaches handle ABI"
    );
    assert!(
        c.lines()
            .any(|line| line.contains("nx_ui_handler_call_with_drop(*(")),
        "drop-needing event calls use call_with_drop"
    );
    assert!(
        c.contains("nx_ui_handler_drop(*p)"),
        "Handler scope-drop helper"
    );
    assert!(!c.contains("nx_ui_handler_new((nx_ui_thunk)"));
    c.push_str(
        r#"
int main(void) {
    uint64_t handle = nx_u_make_handler();
    size_t event = 4u;
    nx_ui_handler_call(handle, &event, sizeof(event));
    nx_ui_handler_drop(handle);
    nx_u_call_through_language();
    /* Phase 09 9B.2 owned-event leak reproducer: successful dispatch transfers
     * this String to the generated closure's take parameter. */
    nx_u_call_owned_event();
    return 0;
}
"#,
    );
    let c_path = dir.join("handler_e2e.c");
    fs::write(&c_path, &c).unwrap();
    let bin = dir.join("handler_e2e");
    let tc = discover_toolchain(None, &TargetSpec::host()).unwrap();
    let comp = Command::new(&tc.cc)
        .args([
            "-std=c11",
            "-Wall",
            "-Wextra",
            "-Werror",
            "-Wno-unused-function",
            "-Wno-unused-label",
            "-Wno-unused-but-set-variable",
            "-Wno-unused-variable",
            "-Wno-unused-parameter",
            "-fsanitize=address,undefined",
            "-fno-omit-frame-pointer",
        ])
        .arg(&c_path)
        .arg("-o")
        .arg(&bin)
        .arg("-lm")
        .output()
        .expect("spawn C compiler for generated handler harness");
    assert!(
        comp.status.success(),
        "generated handler C must compile with -Wall -Wextra -Werror:\\n{}",
        String::from_utf8_lossy(&comp.stderr)
    );
    let run = Command::new(&bin)
        .env("ASAN_OPTIONS", "detect_leaks=1:halt_on_error=1")
        .env("UBSAN_OPTIONS", "halt_on_error=1:print_stacktrace=1")
        .output()
        .expect("run generated handler harness");
    assert!(
        run.status.success(),
        "handler env must survive return, call correctly, and be dropped:\\n{}",
        String::from_utf8_lossy(&run.stderr)
    );
    let _ = fs::remove_dir_all(&dir);
}

/// P0.2: a successful generated Handler call transfers its owned event to the
/// closure parameter. The parameter must be dropped on normal exit, but not
/// after it has been moved onward. Run at both optimization levels with
/// ASan/UBSan/LSan and assert one custom Drop per event.
#[test]
fn generated_owned_event_parameters_drop_exactly_once_at_o0_and_o2() {
    let source = r#"
use std::string::String;
use std::console::write;
use ui::Handler;

struct OwnedEvent { payload: String }
impl Drop for OwnedEvent {
    fn drop(mut self) -> () {
        let ignored = write("E")
    }
}

pub fn call_ignored_drop_event() -> () {
    let handler = Handler::new(move |event: OwnedEvent| { () })
    handler.call(OwnedEvent { payload: String::from("i") })
}

pub fn call_observed_drop_event() -> () {
    let handler = Handler::new(move |event: OwnedEvent| {
        std::assert(event.payload.len_bytes() == 1);
    })
    handler.call(OwnedEvent { payload: String::from("o") })
}

pub fn call_forwarded_drop_event() -> () {
    let handler = Handler::new(move |event: OwnedEvent| {
        let forwarded: OwnedEvent = event
    })
    handler.call(OwnedEvent { payload: String::from("f") })
}

fn main() -> () {
    call_ignored_drop_event()
    call_observed_drop_event()
    call_forwarded_drop_event()
}
"#;
    let dir = tmp_dir("handler_owned_event_drops");
    fs::write(dir.join("main.nx"), source).unwrap();
    let tc = discover_toolchain(None, &TargetSpec::host()).unwrap();

    for (label, opt_level) in [("o0", OptLevel::O0), ("o2", OptLevel::O2)] {
        let obj = dir.join(format!("handler_owned_event_{label}.o"));
        let out = build_file_profiled(
            &dir.join("main.nx"),
            &obj,
            ArtifactKind::Object,
            opt_level,
            OverflowMode::Checked,
            vec![],
            false,
            vec![],
            RuntimeProfile::Server,
        )
        .expect("owned event Handler fixtures must compile in the server profile");
        let mut c = out.emitted_c.expect("emitted C source");
        c.push_str("\nint main(void) { nx_u_main(); return 0; }\n");
        let c_path = dir.join(format!("handler_owned_event_{label}.c"));
        fs::write(&c_path, c).unwrap();
        let bin = dir.join(format!("handler_owned_event_{label}"));
        let comp = Command::new(&tc.cc)
            .args([
                "-std=c11",
                "-Wall",
                "-Wextra",
                "-Werror",
                "-Wno-unused-function",
                "-Wno-unused-label",
                "-Wno-unused-but-set-variable",
                "-Wno-unused-variable",
                "-Wno-unused-parameter",
                "-fsanitize=address,undefined",
                "-fno-omit-frame-pointer",
            ])
            .arg(&c_path)
            .arg("-o")
            .arg(&bin)
            .arg("-lm")
            .output()
            .expect("spawn C compiler for owned event harness");
        assert!(
            comp.status.success(),
            "generated {label} owned-event C must compile:\\n{}",
            String::from_utf8_lossy(&comp.stderr)
        );
        let run = Command::new(&bin)
            .env("ASAN_OPTIONS", "detect_leaks=1:halt_on_error=1")
            .env("UBSAN_OPTIONS", "halt_on_error=1:print_stacktrace=1")
            .output()
            .expect("run generated owned-event harness");
        let stdout = String::from_utf8_lossy(&run.stdout);
        let stderr = String::from_utf8_lossy(&run.stderr);
        assert!(
            run.status.success(),
            "sanitized {label} owned-event harness failed:\\nstdout:\\n{stdout}\\nstderr:\\n{stderr}"
        );
        assert_eq!(
            stdout, "EEE",
            "ignored, observed, and forwarded events must each be destroyed exactly once at {label}"
        );
    }
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn handler_typed_component_in_core_profile_rejected_with_e0801() {
    let dir = tmp_dir("uihandler");
    let nx = dir.join("main.nx");
    fs::write(
        &nx,
        "use ui::Handler;\n\
         pub component Modal(take on_close: Handler<()>) {\n\
         \x20   view { Text(text: \"hi\") }\n\
         }\n\
         \n\
         fn main() -> () {}\n",
    )
    .unwrap();
    let obj = dir.join("out.o");
    let err = build_file(
        &nx,
        &obj,
        ArtifactKind::Object,
        OptLevel::O0,
        OverflowMode::Checked,
        vec![],
        false,
        vec![],
    )
    .expect_err("Handler-typed UI in core profile must fail with E0801");
    assert!(
        err.as_slice()
            .iter()
            .any(|d| d.code == E_UNSUPPORTED_PROFILE),
        "expected {E_UNSUPPORTED_PROFILE}, got {:?}",
        err
    );
    assert!(
        err.as_slice().iter().any(|d| d
            .message
            .contains("module `ui` is not available in profile `core`")),
        "expected the X-27 module/profile message, got {:?}",
        err
    );
    let _ = fs::remove_dir_all(&dir);
}

/// Sub-task 4 — V-01 end-to-end (docs/ui/UI_LANGUAGE.md §10.1): parse →
/// sema → HIR → MIR → C → object → harness main → cc → run, with the
/// inspectable in-memory tree as the observable output. The harness passes
/// one `Text` child; the toggle starts closed, so the child must NOT be
/// embedded (`count` stays 2) — the §9.3.1 conditional is observable.
#[test]
fn v01_toggle_end_to_end_dumps_tree() {
    let dir = tmp_dir("v01e2e");
    let nx = dir.join("main.nx");
    fs::write(&nx, v01_toggle_source()).unwrap();
    let obj = dir.join("toggle.o");
    let out = build_file_profiled(
        &nx,
        &obj,
        ArtifactKind::Object,
        OptLevel::O0,
        OverflowMode::Checked,
        vec![],
        false,
        vec![],
        RuntimeProfile::Server,
    )
    .expect("V-01 must compile to an object");
    assert!(obj.exists());
    let mut c = out.emitted_c.expect("emitted C source");

    // `Vec<ui::Node>` parameter type from Toggle's forward declaration.
    let sig = c
        .lines()
        .find(|l| l.contains("nx_u_Toggle(") && l.contains(';'))
        .expect("Toggle forward declaration")
        .to_string();
    let vec_ty = sig
        .split(|ch: char| !ch.is_ascii_alphanumeric() && ch != '_')
        .find(|tok| tok.starts_with("nx_vec_"))
        .expect("Vec parameter type in the Toggle signature")
        .to_string();

    // Harness: root context, a `Text` child passed as `children`, call the
    // component, print the tree (embedded nxr_ui is in this same TU).
    let harness = format!(
        r#"/* --- V-01 end-to-end harness (test only) --- */
int main(void) {{
    uint64_t root = nx_ui_context_root();
    nx_str label = {{ (const uint8_t *)"toggle", 6u }};
    nx_ui_prop cp[2];
    cp[0] = (nx_ui_prop){{ "text", NX_UIV_STR, {{ .s = {{ (const uint8_t *)"child", 5u }} }} }};
    cp[1] = (nx_ui_prop){{ "role", NX_UIV_NONE, {{ {{0}} }} }};
    uint64_t child = nx_ui_element(root, "Text", 2, cp);
    {vec_ty} kids = {{0}};
    kids.ptr = (uint64_t *)nx_alloc(sizeof(uint64_t));
    kids.cap = 1;
    kids.ptr[0] = child;
    kids.len = 1;
    uint64_t res = nx_u_Toggle(root, label, kids);
    printf("count=%zu\n", nx_ui_node_count(res));
    nx_ui_dump(res);
    return 0;
}}
"#
    );
    c.push_str(&harness);
    let c_path = dir.join("v01_e2e.c");
    fs::write(&c_path, &c).unwrap();
    let bin = dir.join("v01_e2e");
    let tc = discover_toolchain(None, &TargetSpec::host()).unwrap();
    let comp = Command::new(&tc.cc)
        .args([
            "-std=c11",
            "-Wall",
            "-Wextra",
            "-Werror",
            "-Wno-unused-function",
            "-Wno-unused-label",
            "-Wno-unused-but-set-variable",
            "-Wno-unused-variable",
            "-Wno-unused-parameter",
            "-fno-fast-math",
            "-fvisibility=hidden",
        ])
        .arg(&c_path)
        .arg("-o")
        .arg(&bin)
        .arg("-lm")
        .output()
        .expect("failed to spawn cc");
    assert!(
        comp.status.success(),
        "harness must compile clean under -Werror:\n{}",
        String::from_utf8_lossy(&comp.stderr)
    );

    let run = Command::new(&bin).output().expect("exec failed");
    assert!(
        run.status.success(),
        "harness run failed: {}",
        String::from_utf8_lossy(&run.stderr)
    );
    let stdout = String::from_utf8_lossy(&run.stdout);
    assert_eq!(
        stdout,
        "count=2\n\
         Column(gap: 4, padding: <none>, align: <none>)\n\
         \x20 Button(label: \"toggle\", on_click: <handler#4294967297>, enabled: <none>, a11y_label: <none>)\n",
        "V-01 tree dump must match exactly (child not embedded while closed)"
    );
    let _ = fs::remove_dir_all(&dir);
}

/// 9B.1a — `State::replace` for Copy payloads (docs/ui/STATE_MODEL.md §3.
/// §3.1–3.2: `replace(take value: T) -> T` swaps in the new value and
/// returns the previous one. The component exercises the three Copy shapes
/// named by the session scope (`I32`, `Bool`, `F32`), chained replaces on
/// one slot, and interaction with `get`. Each `if` in the view only embeds
/// its `Text` when the observed value matches the specified semantics, so
/// the dumped tree is the observable proof.
fn state_replace_source() -> String {
    concat!(
        "use std::collections::Vec;\n",
        "use ui::{State, ClickEvent};\n",
        "\n",
        "pub component Swap(take children: Vec<ui::Node>) {\n",
        "    state n: I32 = 10\n",
        "    state flag: Bool = false\n",
        "    state ratio: F32 = 1.5\n",
        "    state saved_first: I32 = 0\n",
        "    state saved_second: I32 = 0\n",
        "    state saved_prev_flag: Bool = false\n",
        "    state saved_prev_ratio: F32 = 0.0\n",
        "    on mount {\n",
        "        let seeded = n.set(10)\n",
        "        let first: I32 = n.replace(20)\n",
        "        let second: I32 = n.replace(30)\n",
        "        let prev_flag: Bool = flag.replace(true)\n",
        "        let prev_ratio: F32 = ratio.replace(2.5)\n",
        "        saved_first.set(first)\n",
        "        saved_second.set(second)\n",
        "        saved_prev_flag.set(prev_flag)\n",
        "        saved_prev_ratio.set(prev_ratio)\n",
        "    }\n",
        "    let first: I32 = saved_first.get()\n",
        "    let second: I32 = saved_second.get()\n",
        "    let prev_flag: Bool = saved_prev_flag.get()\n",
        "    let prev_ratio: F32 = saved_prev_ratio.get()\n",
        "\n",
        "    view {\n",
        "        Column(gap: 4.0) {\n",
        "            if first == 10 && second == 20 && n.get() == 30 {\n",
        "                Text(text: \"i32-ok\")\n",
        "            }\n",
        "            if prev_flag == false && flag.get() == true {\n",
        "                Text(text: \"bool-ok\")\n",
        "            }\n",
        "            if prev_ratio < 2.0 && ratio.get() > 2.0 {\n",
        "                Text(text: \"f32-ok\")\n",
        "            }\n",
        "            { children }\n",
        "        }\n",
        "    }\n",
        "}\n",
    )
    .to_string()
}

/// The emission side of 9B.1a: every `replace` lowers to exactly one
/// read-then-write pair over the existing size-checked ABI, with the old
/// value landing in the operation's destination temporary.
#[test]
fn state_replace_emits_read_then_write_for_copy_types() {
    let dir = tmp_dir("statrepl");
    let nx = dir.join("main.nx");
    fs::write(&nx, state_replace_source()).unwrap();
    let obj = dir.join("swap.o");
    let out = build_file_profiled(
        &nx,
        &obj,
        ArtifactKind::Object,
        OptLevel::O0,
        OverflowMode::Checked,
        vec![],
        false,
        vec![],
        RuntimeProfile::Server,
    )
    .expect("State::replace must compile in the server profile");
    let c = out.emitted_c.expect("emitted C source");

    // Four replaces: I32, I32 (chained), Bool, F32. Replace's old-value
    // ownership transfer is deliberately untracked under STATE_MODEL §4;
    // get/get_clone/with use the tracking read entry point.
    let reads = c.matches("nx_ui_state_read_untracked(_a").count();
    assert!(
        reads >= 4,
        "expected an untracked old-value read per replace, got {reads}:\n{c}"
    );
    assert!(
        c.contains("_sr") && c.contains("nx_ui_state_write(_a"),
        "replace must emit a read into a distinct temporary then a write"
    );
    // The old value is read before the new one is written: for each emitted
    // pair the read statement must precede the write statement.
    let lines: Vec<&str> = c.lines().collect();
    let pair_count = lines
        .windows(2)
        .filter(|w| {
            w[0].contains("nx_ui_state_read_untracked(_a") && w[1].contains("nx_ui_state_write(_a")
        })
        .count();
    assert!(
        pair_count >= 4,
        "expected >=4 adjacent read-then-write pairs, got {pair_count}"
    );
    let _ = fs::remove_dir_all(&dir);
}

/// 9B.1a end-to-end: parse → sema → HIR → MIR → C → object → harness → cc →
/// run. The harness calls the component and dumps the tree; the three
/// `Text` nodes only appear when `replace` returned the previous value and
/// stored the new one, for `I32` (chained), `Bool`, and `F32`.
#[test]
fn state_replace_copy_types_end_to_end_dumps_tree() {
    let dir = tmp_dir("statrepl_e2e");
    let nx = dir.join("main.nx");
    fs::write(&nx, state_replace_source()).unwrap();
    let obj = dir.join("swap.o");
    let out = build_file_profiled(
        &nx,
        &obj,
        ArtifactKind::Object,
        OptLevel::O0,
        OverflowMode::Checked,
        vec![],
        false,
        vec![],
        RuntimeProfile::Server,
    )
    .expect("State::replace must compile to an object");
    let mut c = out.emitted_c.expect("emitted C source");

    let sig = c
        .lines()
        .find(|l| l.contains("nx_u_Swap(") && l.contains(';'))
        .expect("Swap forward declaration")
        .to_string();
    let vec_ty = sig
        .split(|ch: char| !ch.is_ascii_alphanumeric() && ch != '_')
        .find(|tok| tok.starts_with("nx_vec_"))
        .expect("Vec parameter type in the Swap signature")
        .to_string();

    let harness = format!(
        r#"/* --- 9B.1a replace end-to-end harness (test only) --- */
int main(void) {{
    uint64_t root = nx_ui_context_root();
    nx_ui_prop cp[2];
    cp[0] = (nx_ui_prop){{ "text", NX_UIV_STR, {{ .s = {{ (const uint8_t *)"child", 5u }} }} }};
    cp[1] = (nx_ui_prop){{ "role", NX_UIV_NONE, {{ {{0}} }} }};
    uint64_t child = nx_ui_element(root, "Text", 2, cp);
    {vec_ty} kids = {{0}};
    kids.ptr = (uint64_t *)nx_alloc(sizeof(uint64_t));
    kids.cap = 1;
    kids.ptr[0] = child;
    kids.len = 1;
    (void)nx_u_Swap(root, kids);
    /* State mutation belongs to a hook segment, not the render body. */
    nx_ui_hook_invoke(root, NX_UI_HOOK_MOUNT);

    uint64_t child2 = nx_ui_element(root, "Text", 2, cp);
    {vec_ty} kids2 = {{0}};
    kids2.ptr = (uint64_t *)nx_alloc(sizeof(uint64_t));
    kids2.cap = 1;
    kids2.ptr[0] = child2;
    kids2.len = 1;
    uint64_t res = nx_u_Swap(root, kids2);
    printf("count=%zu\n", nx_ui_node_count(res));
    nx_ui_dump(res);
    return 0;
}}
"#
    );
    c.push_str(&harness);
    let c_path = dir.join("replace_e2e.c");
    fs::write(&c_path, &c).unwrap();
    let bin = dir.join("replace_e2e");
    let tc = discover_toolchain(None, &TargetSpec::host()).unwrap();
    let comp = Command::new(&tc.cc)
        .args([
            "-std=c11",
            "-Wall",
            "-Wextra",
            "-Werror",
            "-Wno-unused-function",
            "-Wno-unused-label",
            "-Wno-unused-but-set-variable",
            "-Wno-unused-variable",
            "-Wno-unused-parameter",
            "-fno-fast-math",
            "-fvisibility=hidden",
        ])
        .arg(&c_path)
        .arg("-o")
        .arg(&bin)
        .arg("-lm")
        .output()
        .expect("failed to spawn cc");
    assert!(
        comp.status.success(),
        "harness must compile clean under -Werror:\n{}",
        String::from_utf8_lossy(&comp.stderr)
    );

    let run = Command::new(&bin).output().expect("exec failed");
    assert!(
        run.status.success(),
        "harness run failed: {}",
        String::from_utf8_lossy(&run.stderr)
    );
    let stdout = String::from_utf8_lossy(&run.stdout);
    assert_eq!(
        stdout,
        "count=5\n\
         Column(gap: 4, padding: <none>, align: <none>)\n\
         \x20 Text(text: \"i32-ok\", role: <none>)\n\
         \x20 Text(text: \"bool-ok\", role: <none>)\n\
         \x20 Text(text: \"f32-ok\", role: <none>)\n\
         \x20 Text(text: \"child\", role: <none>)\n",
        "replace must return the old value and store the new one for I32 (chained), Bool and F32"
    );
    let _ = fs::remove_dir_all(&dir);
}

/// 9B.1d Step 2 — non-Copy String replace returns each previous value and
/// stores its replacement. The second replace observes the first replacement,
/// so both sides of the transfer are checked by the component harness.
#[test]
fn state_string_replace_non_copy_payload_works() {
    run_state_case(
        "state_string_replace_noncopy",
        "StringReplace",
        r#"use ui::State;
pub component StringReplace() {
    state title: String = String::from("a")
    state saved_first_length: Usize = 0
    state saved_second_length: Usize = 0
    on mount {
        let first: String = title.replace(String::from("bb"))
        let second: String = title.replace(String::from("ccc"))
        saved_first_length.set(first.len_bytes())
        saved_second_length.set(second.len_bytes())
    }
    let first_length: Usize = saved_first_length.get()
    let second_length: Usize = saved_second_length.get()
    view {
        Column(gap: 4.0) {
            if first_length == 1 && second_length == 2 {
                Text(text: "string-replace-ok")
            }
        }
    }
}
"#
        .into(),
        "string-replace-ok",
    );
}

/// Build and run one State component. The component emits its marker only
/// when every observed value matches the expected state transition.
fn run_state_case(tag: &str, component: &str, source: String, marker: &str) {
    let dir = tmp_dir(tag);
    let nx = dir.join("main.nx");
    fs::write(&nx, source).unwrap();
    let obj = dir.join("state.o");
    let out = build_file_profiled(
        &nx,
        &obj,
        ArtifactKind::Object,
        OptLevel::O0,
        OverflowMode::Checked,
        vec![],
        false,
        vec![],
        RuntimeProfile::Server,
    )
    .expect("State component must compile in the server profile");
    let mut c = out.emitted_c.expect("emitted C source");
    let harness = format!(
        r#"/* --- State end-to-end harness (test only) --- */
int main(void) {{
    uint64_t root = nx_ui_context_root();
    uint64_t first_res = nx_u_{component}(root);
    (void)first_res;
    /* Explicit test-driver hook invocation is outside render; a second manual
     * render observes any state written by the hook. */
    nx_ui_hook_invoke(root, NX_UI_HOOK_MOUNT);
    uint64_t res = nx_u_{component}(root);
    printf("count=%zu\n", nx_ui_node_count(res));
    nx_ui_dump(res);
    return 0;
}}
"#
    );
    c.push_str(&harness);
    let c_path = dir.join("state_e2e.c");
    fs::write(&c_path, &c).unwrap();
    let bin = dir.join("state_e2e");
    let tc = discover_toolchain(None, &TargetSpec::host()).unwrap();
    let comp = Command::new(&tc.cc)
        .args([
            "-std=c11",
            "-Wall",
            "-Wextra",
            "-Werror",
            "-Wno-unused-function",
            "-Wno-unused-label",
            "-Wno-unused-but-set-variable",
            "-Wno-unused-variable",
            "-Wno-unused-parameter",
            "-fno-fast-math",
            "-fvisibility=hidden",
        ])
        .arg(&c_path)
        .arg("-o")
        .arg(&bin)
        .arg("-lm")
        .output()
        .expect("failed to spawn cc");
    assert!(
        comp.status.success(),
        "State harness must compile clean under -Werror:\n{}",
        String::from_utf8_lossy(&comp.stderr)
    );
    let run = Command::new(&bin).output().expect("exec failed");
    assert!(
        run.status.success(),
        "State harness run failed: {}",
        String::from_utf8_lossy(&run.stderr)
    );
    let stdout = String::from_utf8_lossy(&run.stdout);
    assert!(
        stdout.starts_with("count=2\n") && stdout.contains(&format!("Text(text: \"{marker}\"")),
        "State operations produced an unexpected tree for {component}:\n{stdout}"
    );
    let _ = fs::remove_dir_all(&dir);
}

fn state_copy_source(
    component: &str,
    payload_ty: &str,
    initial: &str,
    set_value: &str,
    replace_value: &str,
    condition: &str,
    marker: &str,
) -> String {
    format!(
        r#"use ui::State;

pub component {component}() {{
    state value: {payload_ty} = {initial}
    state saved_initial: {payload_ty} = {initial}
    state saved_after_set: {payload_ty} = {initial}
    state saved_previous: {payload_ty} = {initial}
    state saved_final: {payload_ty} = {initial}
    on mount {{
        let initial_value: {payload_ty} = value.get()
        let set_result = value.set({set_value})
        let after_set: {payload_ty} = value.get()
        let previous: {payload_ty} = value.replace({replace_value})
        let final_value: {payload_ty} = value.get()
        saved_initial.set(initial_value)
        saved_after_set.set(after_set)
        saved_previous.set(previous)
        saved_final.set(final_value)
    }}
    let initial_value: {payload_ty} = saved_initial.get()
    let after_set: {payload_ty} = saved_after_set.get()
    let previous: {payload_ty} = saved_previous.get()
    let final_value: {payload_ty} = saved_final.get()
    view {{
        Column(gap: 4.0) {{
            if {condition} {{
                Text(text: "{marker}")
            }}
        }}
    }}
}}
"#
    )
}

#[test]
fn state_i32_get_set_replace_copy_payload_works() {
    run_state_case(
        "state_i32_copy",
        "CopyI32",
        state_copy_source(
            "CopyI32",
            "I32",
            "1",
            "2",
            "3",
            "initial_value == 1 && after_set == 2 && previous == 2 && final_value == 3",
            "i32-ok",
        ),
        "i32-ok",
    );
}

#[test]
fn state_bool_get_set_replace_copy_payload_works() {
    run_state_case(
        "state_bool_copy",
        "CopyBool",
        state_copy_source(
            "CopyBool",
            "Bool",
            "false",
            "true",
            "false",
            "initial_value == false && after_set == true && previous == true && final_value == false",
            "bool-ok",
        ),
        "bool-ok",
    );
}

#[test]
fn state_f32_get_set_replace_copy_payload_works() {
    run_state_case(
        "state_f32_copy",
        "CopyF32",
        state_copy_source(
            "CopyF32",
            "F32",
            "1.0",
            "2.0",
            "3.0",
            "initial_value < 1.5 && after_set > 1.5 && after_set < 2.5 && previous > 1.5 && previous < 2.5 && final_value > 2.5",
            "f32-ok",
        ),
        "f32-ok",
    );
}

/// Assert that one operation remains stopped by the C emitter, rather than
/// by an earlier stage or by a successful bytewise emission.
fn assert_state_non_copy_rejected(
    tag: &str,
    component: &str,
    payload_ty: &str,
    initializer: &str,
    operation: &str,
    operation_name: &str,
    expected_payload: &str,
) {
    let dir = tmp_dir(tag);
    let nx = dir.join("main.nx");
    let source = format!(
        "use std::collections::Vec;\n\
         use ui::State;\n\
         \n\
         pub component {component}() {{\n\
         \x20   state value: {payload_ty} = {initializer}\n\
         \x20   {operation}\n\
         \n\
         \x20   view {{ Text(text: \"x\") }}\n\
         }}\n"
    );
    fs::write(&nx, source).unwrap();
    let obj = dir.join("bad.o");
    let err = build_file_profiled(
        &nx,
        &obj,
        ArtifactKind::Object,
        OptLevel::O0,
        OverflowMode::Checked,
        vec![],
        false,
        vec![],
        RuntimeProfile::Server,
    )
    .expect_err("this non-Copy State operation must be rejected at codegen");
    let expected_message = format!(
        "State<T>::{operation_name} requires a Copy payload; T = {expected_payload} is not Copy"
    );
    assert!(
        err.as_slice()
            .iter()
            .any(|d| d.code == E_CODEGEN && d.message.contains(&expected_message)),
        "expected E0920 with {expected_message:?}, got {:?}",
        err
    );
    assert!(
        !obj.exists(),
        "rejected state operation produced an artifact"
    );
    let _ = fs::remove_dir_all(&dir);
}

fn assert_state_non_copy_set_emits_drop_abi(
    tag: &str,
    component: &str,
    payload_ty: &str,
    initializer: &str,
    operation: &str,
) {
    let dir = tmp_dir(tag);
    let nx = dir.join("main.nx");
    let source = format!(
        "use std::collections::Vec;\n\
         use ui::State;\n\
         pub component {component}() {{\n\
         \x20   state value: {payload_ty} = {initializer}\n\
         \x20   {operation}\n\
         \n\
         \x20   view {{ Text(text: \"x\") }}\n\
         }}\n"
    );
    fs::write(&nx, source).unwrap();
    let obj = dir.join("set.o");
    let output = build_file_profiled(
        &nx,
        &obj,
        ArtifactKind::Object,
        OptLevel::O0,
        OverflowMode::Checked,
        vec![],
        false,
        vec![],
        RuntimeProfile::Server,
    )
    .expect("non-Copy set must compile through the drop-aware ABI");
    let c = output.emitted_c.expect("emitted C source");
    assert!(c.contains("nx_ui_state_slot_with_drop("), "{payload_ty}");
    assert!(c.contains("    nx_ui_state_write_drop("), "{payload_ty}");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn state_string_get_non_copy_payload_rejected_at_codegen() {
    assert_state_non_copy_rejected(
        "state_string_get_noncopy",
        "BadStringGet",
        "String",
        "String::from(\"a\")",
        "let copied: String = value.get()",
        "get",
        "String",
    );
}

#[test]
fn state_string_set_non_copy_payload_uses_drop_abi() {
    assert_state_non_copy_set_emits_drop_abi(
        "state_string_set_noncopy",
        "StringSet",
        "String",
        "String::from(\"a\")",
        "let result: () = value.set(String::from(\"b\"))",
    );
}

#[test]
fn state_vec_i32_get_non_copy_payload_rejected_at_codegen() {
    assert_state_non_copy_rejected(
        "state_vec_get_noncopy",
        "BadVecGet",
        "Vec<I32>",
        "Vec::new()",
        "let copied: Vec<I32> = value.get()",
        "get",
        "Vec<I32>",
    );
}

#[test]
fn state_vec_i32_set_non_copy_payload_uses_drop_abi() {
    assert_state_non_copy_set_emits_drop_abi(
        "state_vec_set_noncopy",
        "VecSet",
        "Vec<I32>",
        "Vec::new()",
        "let result: () = value.set(Vec::new())",
    );
}

/// 9B.1b — Copy payloads, different result types, and the unit result.
fn state_with_basic_source() -> String {
    concat!(
        "use ui::State;\n",
        "\n",
        "pub component WithBasic() {\n",
        "    state n: I32 = 10\n",
        "    state flag: Bool = false\n",
        "    state ratio: F32 = 1.5\n",
        "    let plus: I32 = n.with(|v| *v + 1)\n",
        "    let different: Bool = n.with(|v| *v > 5)\n",
        "    let flag_result: Bool = flag.with(|v| !*v)\n",
        "    let ratio_result: F32 = ratio.with(|v| *v * 2.0)\n",
        "    let unit_result: () = n.with(|v| ())\n",
        "\n",
        "    view {\n",
        "        Column(gap: 4.0) {\n",
        "            if plus == 11 && different && flag_result && ratio_result > 2.9 && ratio_result < 3.1 {\n",
        "                Text(text: \"with-basic-ok\")\n",
        "            }\n",
        "        }\n",
        "    }\n",
        "}\n",
    )
    .to_string()
}

#[test]
fn state_with_copy_types_and_return_values_end_to_end() {
    run_state_case(
        "state_with_basic",
        "WithBasic",
        state_with_basic_source(),
        "with-basic-ok",
    );
}

/// Captures, explicit borrow annotations, and immutable same-slot reentrancy.
fn state_with_capture_source() -> String {
    concat!(
        "use ui::State;\n",
        "\n",
        "pub component WithCapture() {\n",
        "    state n: I32 = 10\n",
        "    let captured: I32 = 5\n",
        "    let captured_result: I32 = n.with(|v| *v + captured)\n",
        "    let explicit: I32 = n.with(|v: borrow I32| *v + 2)\n",
        "    let read_result: I32 = n.with(|v| n.get() + *v)\n",
        "    let nested_result: I32 = n.with(|v| n.with(|w| *w + *v))\n",
        "\n",
        "    view {\n",
        "        Column(gap: 4.0) {\n",
        "            if captured_result == 15 && explicit == 12 && read_result == 20 && nested_result == 20 {\n",
        "                Text(text: \"with-capture-ok\")\n",
        "            }\n",
        "        }\n",
        "    }\n",
        "}\n",
    )
    .to_string()
}

#[test]
fn state_with_captures_and_immutable_reentrancy_end_to_end() {
    run_state_case(
        "state_with_capture",
        "WithCapture",
        state_with_capture_source(),
        "with-capture-ok",
    );
}

#[test]
fn state_with_emits_typed_adapters_for_copy_types() {
    let dir = tmp_dir("state_with_emit");
    let nx = dir.join("main.nx");
    fs::write(&nx, state_with_basic_source()).unwrap();
    let obj = dir.join("with.o");
    let out = build_file_profiled(
        &nx,
        &obj,
        ArtifactKind::Object,
        OptLevel::O0,
        OverflowMode::Checked,
        vec![],
        false,
        vec![],
        RuntimeProfile::Server,
    )
    .expect("State::with must emit in the server profile");
    let c = out.emitted_c.expect("emitted C source");
    assert!(
        c.matches("static void _ui_with_adapter_").count() >= 5,
        "expected one typed adapter per with call:\n{c}"
    );
    assert!(
        c.contains("nx_ui_state_with("),
        "missing runtime call:\n{c}"
    );
    assert!(
        c.contains("(const int32_t *)slot"),
        "missing I32 adapter cast"
    );
    assert!(
        c.contains("(const bool *)slot"),
        "missing Bool adapter cast"
    );
    assert!(
        c.contains("(const float *)slot"),
        "missing F32 adapter cast"
    );
    assert!(c.contains("*(nx_unit *)out"), "missing unit result adapter");
    let _ = fs::remove_dir_all(&dir);
}

/// 9B.1d Step 2 — with lends a non-Copy String without requiring Copy.
#[test]
fn state_string_with_non_copy_payload_works() {
    run_state_case(
        "state_string_with_noncopy",
        "StringWith",
        r#"use ui::State;
pub component StringWith() {
    state title: String = String::from("hello")
    let length: Usize = title.with(|v| v.len_bytes())
    view {
        Column(gap: 4.0) {
            if length == 5 {
                Text(text: "string-with-ok")
            }
        }
    }
}
"#
        .into(),
        "string-with-ok",
    );
}

/// 9B.1d Step 2 — with lends an allocated non-Copy Vec<I32> without copying it.
#[test]
fn state_vec_i32_with_non_copy_payload_works() {
    run_state_case(
        "state_vec_with_noncopy",
        "VecWith",
        r#"use std::collections::Vec;
use ui::State;
fn make_values() -> Vec<I32> {
    let mut values: Vec<I32> = Vec::new()
    values.push(7)
    values.push(11)
    values
}
pub component VecWith() {
    state values: Vec<I32> = make_values()
    let length: Usize = values.with(|v| v.len())
    view {
        Column(gap: 4.0) {
            if length == 2 {
                Text(text: "vec-with-ok")
            }
        }
    }
}
"#
        .into(),
        "vec-with-ok",
    );
}

#[test]
fn state_with_borrowed_result_rejected_at_codegen() {
    let dir = tmp_dir("state_with_borrowed_result");
    let nx = dir.join("main.nx");
    fs::write(
        &nx,
        "use ui::State;\n\
         \n\
         pub component BadBorrowedWith() {\n\
         \x20   state value: I32 = 1\n\
         \x20   let bad = value.with(|v| v)\n\
         \n\
         \x20   view { Text(text: \"x\") }\n\
         }\n",
    )
    .unwrap();
    let obj = dir.join("bad.o");
    let err = build_file_profiled(
        &nx,
        &obj,
        ArtifactKind::Object,
        OptLevel::O0,
        OverflowMode::Checked,
        vec![],
        false,
        vec![],
        RuntimeProfile::Server,
    )
    .expect_err("a with result borrowing the slot must be rejected");
    assert!(
        err.as_slice()
            .iter()
            .any(|d| d.code == E_CODEGEN
                && d.message.contains("result must not borrow from the slot")),
        "expected the with escape guard, got {:?}",
        err
    );
    assert!(!obj.exists(), "rejected with result produced an artifact");
    let _ = fs::remove_dir_all(&dir);
}

fn state_with_owned_result_source() -> String {
    concat!(
        "use ui::State;\n",
        "\n",
        "pub component WithOwnedResult() {\n",
        "    state n: I32 = 4\n",
        "    let owned: String = n.with(|v| String::from(\"ok\"))\n",
        "    view {\n",
        "        Column(gap: 4.0) {\n",
        "            if owned.len_bytes() == 2 { Text(text: \"with-owned-ok\") }\n",
        "        }\n",
        "    }\n",
        "}\n",
    )
    .to_string()
}

#[test]
fn state_with_owned_result_end_to_end() {
    run_state_case(
        "state_with_owned_result",
        "WithOwnedResult",
        state_with_owned_result_source(),
        "with-owned-ok",
    );
}

#[test]
fn state_with_same_slot_write_panics_end_to_end() {
    check_state_panic(
        "state_with_reentrant_write",
        "n.with(|v| n.set(*v))",
        "reentrant ui state write during with",
    );
}

#[test]
fn state_update_reentrancy_end_to_end() {
    for (name, nested) in [
        ("get", "n.get()"),
        ("with", "n.with(|x| *x)"),
        ("set", "n.set(2)"),
        ("replace", "n.replace(2)"),
        ("update", "n.update(|x| ())"),
    ] {
        check_state_panic(
            &format!("update_{name}"),
            &format!("n.update(|v| {{ let ignored = {nested}; }})"),
            "reentrant ui state access during update",
        );
    }
    check_state_panic(
        "with_update",
        "n.with(|v| n.update(|x| ()))",
        "reentrant ui state write during with",
    );
}

fn check_state_panic(name: &str, expr: &str, diagnostic: &str) {
    let dir = tmp_dir(name);
    let nx = dir.join("main.nx");
    fs::write(
        &nx,
        concat!(
            "use ui::State;\n",
            "\n",
            "pub component WithReentrantWrite() {\n",
            "    state n: I32 = 1\n",
            "    on mount { EXPR }\n",
            "    view { Text(text: \"unreachable\") }\n",
            "}\n",
        )
        .replace("EXPR", expr),
    )
    .unwrap();
    let obj = dir.join("with-reentrant.o");
    let out = build_file_profiled(
        &nx,
        &obj,
        ArtifactKind::Object,
        OptLevel::O0,
        OverflowMode::Checked,
        vec![],
        false,
        vec![],
        RuntimeProfile::Server,
    )
    .expect("the with lowering itself must compile");
    let mut c = out.emitted_c.expect("emitted C source");
    c.push_str(
        r#"/* --- 9B.1b reentrant-write harness --- */
int main(void) {
    uint64_t root = nx_ui_context_root();
    (void)nx_u_WithReentrantWrite(root);
    nx_ui_hook_invoke(root, NX_UI_HOOK_MOUNT);
    return 0;
}
"#,
    );
    let c_path = dir.join("with_reentrant.c");
    fs::write(&c_path, &c).unwrap();
    let bin = dir.join("with_reentrant");
    let tc = discover_toolchain(None, &TargetSpec::host()).unwrap();
    let comp = Command::new(&tc.cc)
        .args([
            "-std=c11",
            "-Wall",
            "-Wextra",
            "-Werror",
            "-Wno-unused-function",
            "-Wno-unused-label",
            "-Wno-unused-but-set-variable",
            "-Wno-unused-variable",
            "-Wno-unused-parameter",
            "-fno-fast-math",
            "-fvisibility=hidden",
        ])
        .arg(&c_path)
        .arg("-o")
        .arg(&bin)
        .arg("-lm")
        .output()
        .expect("failed to spawn cc");
    assert!(
        comp.status.success(),
        "reentrant-write harness must compile clean:\n{}",
        String::from_utf8_lossy(&comp.stderr)
    );
    let run = Command::new(&bin).output().expect("exec failed");
    assert!(
        !run.status.success(),
        "same-slot write unexpectedly succeeded"
    );
    assert!(
        String::from_utf8_lossy(&run.stderr).contains(diagnostic),
        "unexpected reentrancy diagnostic: {}",
        String::from_utf8_lossy(&run.stderr)
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn state_with_captures_borrow_property_end_to_end() {
    check_property_capture(
        "state_with_property",
        "let result: Bool = current.with(|v| !*v && *flag)",
    );
}

#[test]
fn state_update_borrow_property() {
    check_property_capture(
        "state_update_property",
        "on mount { current.update(|v| { *v = *flag; }) }\n    let result = current.get()",
    );
}

fn check_property_capture(name: &str, body: &str) {
    let dir = tmp_dir(name);
    let nx = dir.join("main.nx");
    fs::write(
        &nx,
        concat!(
            "use ui::State;\n",
            "\n",
            "pub component WithProperty(borrow flag: Bool) {\n",
            "    state current: Bool = false\n",
            "    BODY\n",
            "    view {\n",
            "        Column(gap: 4.0) {\n",
            "            if result { Text(text: \"with-property-ok\") }\n",
            "        }\n",
            "    }\n",
            "}\n",
        )
        .replace("BODY", body),
    )
    .unwrap();
    let obj = dir.join("with-property.o");
    let out = build_file_profiled(
        &nx,
        &obj,
        ArtifactKind::Object,
        OptLevel::O0,
        OverflowMode::Checked,
        vec![],
        false,
        vec![],
        RuntimeProfile::Server,
    )
    .expect("State::with must capture a borrow property");
    let mut c = out.emitted_c.expect("emitted C source");
    c.push_str(
        r#"/* --- 9B.1b borrowed-property capture harness --- */
int main(void) {
    uint64_t root = nx_ui_context_root();
    bool flag = true;
    uint64_t first_res = nx_u_WithProperty(root, &flag);
    (void)first_res;
    nx_ui_hook_invoke(root, NX_UI_HOOK_MOUNT);
    uint64_t res = nx_u_WithProperty(root, &flag);
    printf("count=%zu\n", nx_ui_node_count(res));
    nx_ui_dump(res);
    return 0;
}
"#,
    );
    let c_path = dir.join("with_property.c");
    fs::write(&c_path, &c).unwrap();
    let bin = dir.join("with_property");
    let tc = discover_toolchain(None, &TargetSpec::host()).unwrap();
    let comp = Command::new(&tc.cc)
        .args([
            "-std=c11",
            "-Wall",
            "-Wextra",
            "-Werror",
            "-Wno-unused-function",
            "-Wno-unused-label",
            "-Wno-unused-but-set-variable",
            "-Wno-unused-variable",
            "-Wno-unused-parameter",
            "-fno-fast-math",
            "-fvisibility=hidden",
        ])
        .arg(&c_path)
        .arg("-o")
        .arg(&bin)
        .arg("-lm")
        .output()
        .expect("failed to spawn cc");
    assert!(
        comp.status.success(),
        "borrow-property harness must compile clean:\n{}",
        String::from_utf8_lossy(&comp.stderr)
    );
    let run = Command::new(&bin).output().expect("exec failed");
    assert!(
        run.status.success(),
        "borrow-property harness failed: {}",
        String::from_utf8_lossy(&run.stderr)
    );
    let stdout = String::from_utf8_lossy(&run.stdout);
    assert!(
        stdout.starts_with("count=2\n") && stdout.contains("Text(text: \"with-property-ok\""),
        "unexpected property-capture tree:\n{stdout}"
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn state_update_copy_end_to_end() {
    run_state_case(
        "state_update_copy",
        "UpdateCopy",
        r#"use ui::State;
pub component UpdateCopy() {
    state n: I32 = 10
    state flag: Bool = false
    state ratio: F32 = 1.5
    let delta: I32 = 5
    on mount {
        let result: () = n.update(|v| { *v += 1; *v *= 2; })
        let second = n.update(|v| { *v += delta; flag.update(|b| { *b = !*b; }); })
        let third = ratio.update(|v| { *v *= 2.0; })
    }
    view {
        Column(gap: 4.0) {
            if n.get() == 27 && flag.get() && ratio.get() == 3.0 {
                Text(text: "update-ok")
            }
        }
    }
}
"#
        .into(),
        "update-ok",
    );
}

#[test]
fn state_update_non_copy_string_end_to_end() {
    run_state_case(
        "update_string_noncopy",
        "UpdateStringNonCopy",
        r#"use ui::State;
fn replacement() -> String { String::from("updated") }
pub component UpdateStringNonCopy() {
    state value: String = String::from("initial")
    on mount {
        let result = value.update(|current| { *current = replacement(); })
    }
    let updated: Bool = value.with(|current| current.as_str() == "updated")
    view {
        Column(gap: 4.0) {
            if updated { Text(text: "update-noncopy-ok") }
        }
    }
}
"#
        .into(),
        "update-noncopy-ok",
    );
}

/// ADR-0050 §Decision 2 — dispatch-site registry matrix hardening for the
/// single `Handler::new` registry entry. Additive cases only; every existing
/// assertion (including the `EEE` markers in
/// `generated_owned_event_parameters_drop_exactly_once_at_o0_and_o2` and the
/// stale-handle path in `runtime/nexa-ui/tests/handler_abi_smoke.rs`) is
/// retained and re-run. Cases already passing pre-conversion pin behavior
/// across the registry conversion and protect future dispatch sites; they
/// are recorded as pass-before/pass-after in the report.
///
/// C-body ownership assertions are opt-level aware: at O0 a registered
/// by-value event parameter is emitted with a `bool` drop flag that is set
/// to `true` in the body prologue and cleared on an onward move, plus one
/// `nx_drop_*` call on the scope-exit path; at O2 the flag is optimized
/// away but the `nx_drop_*` call remains for still-owned parameters and is
/// absent after an onward move. Ordinary (`Borrow`) closure parameters and
/// Copy parameters never receive either.
struct CClosureBody {
    /// Function name, e.g. `nx_fn_closure_3`.
    name: String,
    /// Raw parameter list between the parentheses, e.g. `size_t _l1`.
    params: String,
    /// Function body without the surrounding braces.
    body: String,
}

/// Count direct calls to generated drop glue (`nx_drop_<n>(&...`) in a C
/// body. References to the `_void` adapter aliases (used as function
/// pointers, e.g. as the `nx_drop` argument of
/// `nx_ui_handler_call_with_drop`) are not calls and are not counted.
fn nx_drop_calls(body: &str) -> usize {
    let bytes = body.as_bytes();
    let mut count = 0;
    let mut idx = 0;
    while let Some(rel) = body[idx..].find("nx_drop_") {
        let start = idx + rel + "nx_drop_".len();
        let mut i = start;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
        }
        if i > start && i < bytes.len() && bytes[i] == b'(' {
            count += 1;
        }
        idx = start;
    }
    count
}

fn c_closure_bodies(c: &str) -> Vec<CClosureBody> {
    let mut out = Vec::new();
    let mut idx = 0;
    const MARKER: &str = "static nx_unit nx_fn_closure_";
    while let Some(rel) = c[idx..].find(MARKER) {
        let start = idx + rel;
        let Some(paren) = c[start..].find('(').map(|i| start + i) else {
            idx = start + MARKER.len();
            continue;
        };
        let name = c[start + "static nx_unit ".len()..paren].to_string();
        let rest = &c[paren + 1..];
        let Some(close_paren) = rest.find(')') else {
            idx = paren + 1;
            continue;
        };
        let params = rest[..close_paren].to_string();
        let after_paren = &rest[close_paren + 1..];
        if !after_paren.starts_with(" {\n") {
            // Forward declaration, not a definition.
            idx = paren + 1;
            continue;
        }
        let close = close_paren;
        let body_start = paren + 1 + close + ") {\n".len();
        let Some(rel_end) = c[body_start..].find("\n}\n") else {
            panic!("{name} body has no terminating brace");
        };
        out.push(CClosureBody {
            name,
            params,
            body: c[body_start..body_start + rel_end].to_string(),
        });
        idx = body_start + rel_end + 3;
    }
    out
}

fn build_and_run_matrix_source(
    tag: &str,
    source: &str,
    opt_level: OptLevel,
    opt_label: &str,
    expected_stdout: &str,
) -> String {
    let dir = tmp_dir(tag);
    fs::write(dir.join("main.nx"), source).unwrap();
    let obj = dir.join(format!("{tag}.o"));
    let out = build_file_profiled(
        &dir.join("main.nx"),
        &obj,
        ArtifactKind::Object,
        opt_level,
        OverflowMode::Checked,
        vec![],
        false,
        vec![],
        RuntimeProfile::Server,
    )
    .unwrap_or_else(|d| {
        panic!(
            "{tag} must compile in the server profile: {}",
            d.as_slice()
                .iter()
                .map(|x| format!("{}: {}", x.code, x.message))
                .collect::<Vec<_>>()
                .join("; ")
        )
    });
    let mut c = out.emitted_c.expect("emitted C source");
    c.push_str("\nint main(void) { nx_u_main(); return 0; }\n");
    let c_path = dir.join(format!("{tag}.c"));
    fs::write(&c_path, &c).unwrap();
    let bin = dir.join(tag);
    let tc = discover_toolchain(None, &TargetSpec::host()).unwrap();
    let comp = Command::new(&tc.cc)
        .args([
            "-std=c11",
            "-Wall",
            "-Wextra",
            "-Werror",
            "-Wno-unused-function",
            "-Wno-unused-label",
            "-Wno-unused-but-set-variable",
            "-Wno-unused-variable",
            "-Wno-unused-parameter",
            "-fsanitize=address,undefined",
            "-fno-omit-frame-pointer",
        ])
        .arg(&c_path)
        .arg("-o")
        .arg(&bin)
        .arg("-lm")
        .output()
        .expect("spawn C compiler for dispatch-site matrix harness");
    assert!(
        comp.status.success(),
        "{tag} generated C must compile at {opt_label}:\n{}",
        String::from_utf8_lossy(&comp.stderr)
    );
    let run = Command::new(&bin)
        .env("ASAN_OPTIONS", "detect_leaks=1:halt_on_error=1")
        .env("UBSAN_OPTIONS", "halt_on_error=1:print_stacktrace=1")
        .output()
        .expect("run dispatch-site matrix harness");
    let stdout = String::from_utf8_lossy(&run.stdout).to_string();
    let stderr = String::from_utf8_lossy(&run.stderr).to_string();
    assert!(
        run.status.success(),
        "sanitized {tag} harness failed at {opt_label}:\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    assert_eq!(
        stdout, expected_stdout,
        "{tag} exact-drop accounting mismatch at {opt_label}"
    );
    let _ = fs::remove_dir_all(&dir);
    c
}

#[test]
fn dispatch_site_registry_hardening_matrix_at_o0_and_o2() {
    const OWNED_EVENT: &str = r#"
struct OwnedEvent { payload: String }
impl Drop for OwnedEvent {
    fn drop(mut self) -> () {
        let ignored = write("E")
    }
}
"#;
    const PRELUDE: &str = "use std::string::String;\nuse std::console::write;\nuse ui::Handler;\n";

    // Case 1 — two `Handler::new` closures in one function, both receiving
    // drop-needing events: both owned-at-entry, each event dropped once.
    let dual_source = format!(
        "{PRELUDE}{OWNED_EVENT}\nfn main() -> () {{\n    let first = Handler::new(move |event: OwnedEvent| {{ () }})\n    let second = Handler::new(move |event: OwnedEvent| {{ () }})\n    first.call(OwnedEvent {{ payload: String::from(\"1\") }})\n    second.call(OwnedEvent {{ payload: String::from(\"2\") }})\n}}\n"
    );
    // Case 3 — an ordinary closure nested inside a marked callback: the
    // inner closure's parameter stays `Borrow`, is never registered, and
    // its drop ledger is empty (control case for the `Borrow` default).
    let nested_source = format!(
        "{PRELUDE}{OWNED_EVENT}\nfn main() -> () {{\n    let handler = Handler::new(move |event: OwnedEvent| {{\n        let inner = |nested: OwnedEvent| {{ () }}\n        let ignored = write(\"M\")\n    }})\n    handler.call(OwnedEvent {{ payload: String::from(\"n\") }})\n}}\n"
    );
    // Case 4 — an event forwarded onward via a second `Handler::call` inside
    // the callback: ownership passes toward the nested dispatch; exactly one
    // drop totals across the chain.
    let forwarded_source = format!(
        "{PRELUDE}{OWNED_EVENT}\nfn main() -> () {{\n    let inner = Handler::new(move |event: OwnedEvent| {{ () }})\n    let outer = Handler::new(move |event: OwnedEvent| {{\n        inner.call(event)\n    }})\n    outer.call(OwnedEvent {{ payload: String::from(\"f\") }})\n}}\n"
    );

    for (label, opt_level) in [("o0", OptLevel::O0), ("o2", OptLevel::O2)] {
        // ---- Case 1: dual handlers. --------------------------------------
        let c = build_and_run_matrix_source(
            &format!("dual_handlers_{label}"),
            &dual_source,
            opt_level,
            label,
            "EE",
        );
        let bodies = c_closure_bodies(&c);
        let event_closures: Vec<&CClosureBody> = bodies
            .iter()
            .filter(|b| b.params.contains("nx_t_OwnedEvent"))
            .collect();
        assert_eq!(
            event_closures.len(),
            2,
            "dual-handler case at {label}: expected both registered callbacks, bodies: {:?}",
            bodies
                .iter()
                .map(|b| (&b.name, &b.params))
                .collect::<Vec<_>>()
        );
        for closure in &event_closures {
            assert_eq!(
                nx_drop_calls(&closure.body),
                1,
                "dual-handler case at {label}: {} must drop the event exactly once; body:\n{}",
                closure.name,
                closure.body
            );
        }

        // ---- Case 3: nested ordinary closure. ----------------------------
        let c = build_and_run_matrix_source(
            &format!("nested_ordinary_closure_{label}"),
            &nested_source,
            opt_level,
            label,
            "ME",
        );
        let bodies = c_closure_bodies(&c);
        let event_closures: Vec<&CClosureBody> = bodies
            .iter()
            .filter(|b| b.params.contains("nx_t_OwnedEvent"))
            .collect();
        let marked: Vec<&&CClosureBody> = event_closures
            .iter()
            .filter(|b| b.body.contains("nx_write_str"))
            .collect();
        let ordinary: Vec<&&CClosureBody> = event_closures
            .iter()
            .filter(|b| !b.body.contains("nx_write_str"))
            .collect();
        assert_eq!(
            marked.len(),
            1,
            "nested case at {label}: expected exactly one marked callback, bodies: {:?}",
            bodies
                .iter()
                .map(|b| (&b.name, &b.params))
                .collect::<Vec<_>>()
        );
        assert_eq!(
            ordinary.len(),
            1,
            "nested case at {label}: expected exactly one ordinary inner closure, bodies: {:?}",
            bodies
                .iter()
                .map(|b| (&b.name, &b.params))
                .collect::<Vec<_>>()
        );
        assert_eq!(
            nx_drop_calls(&marked[0].body),
            1,
            "nested case at {label}: marked callback must drop the event exactly once"
        );
        assert_eq!(
            nx_drop_calls(&ordinary[0].body),
            0,
            "nested case at {label}: ordinary inner closure must never register or drop its Borrow parameter; body:\n{}",
            ordinary[0].body
        );
        assert!(
            !ordinary[0].body.contains("bool "),
            "nested case at {label}: ordinary inner closure must not emit an owned-at-entry drop flag"
        );

        // ---- Case 4: forwarded onward through a second Handler::call. ----
        let c = build_and_run_matrix_source(
            &format!("forwarded_chain_{label}"),
            &forwarded_source,
            opt_level,
            label,
            "E",
        );
        let bodies = c_closure_bodies(&c);
        let forwarded: Vec<&CClosureBody> = bodies
            .iter()
            .filter(|b| b.body.contains("nx_ui_handler_call_with_drop"))
            .collect();
        assert_eq!(
            forwarded.len(),
            1,
            "forwarded case at {label}: expected exactly one forwarding callback, bodies: {:?}",
            bodies
                .iter()
                .map(|b| (&b.name, &b.params))
                .collect::<Vec<_>>()
        );
        assert_eq!(
            nx_drop_calls(&forwarded[0].body),
            0,
            "forwarded case at {label}: the onward move must clear the owned-at-entry flag; no drop at the forwarding scope exit; body:\n{}",
            forwarded[0].body
        );
        let receivers: Vec<&CClosureBody> = bodies
            .iter()
            .filter(|b| b.params.contains("nx_t_OwnedEvent"))
            .filter(|b| !b.body.contains("nx_ui_handler_call_with_drop"))
            .collect();
        assert_eq!(
            receivers.len(),
            1,
            "forwarded case at {label}: expected exactly one receiving callback, bodies: {:?}",
            bodies
                .iter()
                .map(|b| (&b.name, &b.params))
                .collect::<Vec<_>>()
        );
        assert_eq!(
            nx_drop_calls(&receivers[0].body),
            1,
            "forwarded case at {label}: receiving callback must drop the forwarded event exactly once"
        );
    }

    // ---- Case 2: a mixed Copy and a non-Copy event in the same --------
    // component. A user `impl Drop` cannot be declared inside a UI source
    // file in this tree (MIR verification rejects the `drop` function with
    // E0910), so the non-Copy event is a String-payload struct carrying
    // ordinary drop glue — sufficient for the scope-registration property
    // under test. The Copy parameter is never scope-registered; the
    // non-Copy one is.
    for (label, opt_level) in [("o0", OptLevel::O0), ("o2", OptLevel::O2)] {
        let dir = tmp_dir(&format!("mixed_events_{label}"));
        let nx = dir.join("main.nx");
        fs::write(
            &nx,
            r#"use ui::State;
use ui::Handler;
use std::string::String;

struct OwnedEvent { payload: String }

pub component MixedEvents() {
    state done: Bool = false
    on mount {
        let copy_handler = Handler::new(move |event: Usize| { () })
        let owned_handler = Handler::new(move |event: OwnedEvent| { () })
        copy_handler.call(7)
        owned_handler.call(OwnedEvent { payload: String::from("o") })
        done.set(true)
    }
    let done_value: Bool = done.get()
    view {
        Column(gap: 4.0) {
            if done_value {
                Text(text: "mixed-ok")
            }
        }
    }
}
"#,
        )
        .unwrap();
        let obj = dir.join("mixed.o");
        let out = build_file_profiled(
            &nx,
            &obj,
            ArtifactKind::Object,
            opt_level,
            OverflowMode::Checked,
            vec![],
            false,
            vec![],
            RuntimeProfile::Server,
        )
        .unwrap_or_else(|d| {
            panic!(
                "mixed component must compile in the server profile at {label}: {}",
                d.as_slice()
                    .iter()
                    .map(|x| format!("{}: {}", x.code, x.message))
                    .collect::<Vec<_>>()
                    .join("; ")
            )
        });
        let mut c = out.emitted_c.expect("emitted C source");
        let harness = "/* --- dispatch-site matrix component harness (test only) --- */\n\
            int main(void) {\n\
            \x20   uint64_t root = nx_ui_context_root();\n\
            \x20   uint64_t first_res = nx_u_MixedEvents(root);\n\
            \x20   (void)first_res;\n\
            \x20   nx_ui_hook_invoke(root, NX_UI_HOOK_MOUNT);\n\
            \x20   uint64_t res = nx_u_MixedEvents(root);\n\
            \x20   (void)printf(\"count=%zu\\n\", nx_ui_node_count(res));\n\
            \x20   nx_ui_dump(res);\n\
            \x20   return 0;\n\
            }\n";
        c.push_str(harness);
        let c_path = dir.join("mixed_e2e.c");
        fs::write(&c_path, &c).unwrap();
        let bin = dir.join("mixed_e2e");
        let tc = discover_toolchain(None, &TargetSpec::host()).unwrap();
        let comp = Command::new(&tc.cc)
            .args([
                "-std=c11",
                "-Wall",
                "-Wextra",
                "-Werror",
                "-Wno-unused-function",
                "-Wno-unused-label",
                "-Wno-unused-but-set-variable",
                "-Wno-unused-variable",
                "-Wno-unused-parameter",
                "-fsanitize=address,undefined",
                "-fno-omit-frame-pointer",
            ])
            .arg(&c_path)
            .arg("-o")
            .arg(&bin)
            .arg("-lm")
            .output()
            .expect("spawn C compiler for mixed-events harness");
        assert!(
            comp.status.success(),
            "mixed component harness must compile at {label}:\n{}",
            String::from_utf8_lossy(&comp.stderr)
        );
        let run = Command::new(&bin)
            .env("ASAN_OPTIONS", "detect_leaks=1:halt_on_error=1")
            .env("UBSAN_OPTIONS", "halt_on_error=1:print_stacktrace=1")
            .output()
            .expect("run mixed-events harness");
        let stdout = String::from_utf8_lossy(&run.stdout).to_string();
        let stderr = String::from_utf8_lossy(&run.stderr).to_string();
        assert!(
            run.status.success(),
            "sanitized mixed component harness failed at {label}:\nstdout:\n{stdout}\nstderr:\n{stderr}"
        );
        assert!(
            stdout.contains("mixed-ok"),
            "mixed component must render its marker at {label}:\n{stdout}"
        );
        let bodies = c_closure_bodies(&c);
        let copy_fn = bodies
            .iter()
            .find(|b| b.params.contains("size_t"))
            .unwrap_or_else(|| {
                panic!(
                    "mixed case at {label}: no size_t-parameter closure found; bodies: {:?}",
                    bodies
                        .iter()
                        .map(|b| (&b.name, &b.params))
                        .collect::<Vec<_>>()
                )
            });
        let owned_fn = bodies
            .iter()
            .find(|b| b.params.contains("nx_t_OwnedEvent"))
            .unwrap_or_else(|| {
                panic!(
                    "mixed case at {label}: no OwnedEvent-parameter closure found; bodies: {:?}",
                    bodies
                        .iter()
                        .map(|b| (&b.name, &b.params))
                        .collect::<Vec<_>>()
                )
            });
        assert_eq!(
            nx_drop_calls(&copy_fn.body),
            0,
            "mixed case at {label}: Copy event parameter must never be scope-registered"
        );
        assert_eq!(
            nx_drop_calls(&owned_fn.body),
            1,
            "mixed case at {label}: non-Copy event parameter must be registered and dropped exactly once"
        );
        let _ = fs::remove_dir_all(&dir);
    }
}
