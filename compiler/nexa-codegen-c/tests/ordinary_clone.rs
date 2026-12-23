//! Phase 10.5g / P2 — bounded ordinary owned `.clone()` regressions.
//!
//! The suite freezes the source-level String.clone E0801 repro, verifies the
//! typed shared-borrow MIR contract and existing structural clone glue, keeps
//! unsupported shapes fail-closed, and checks independent owners plus exact
//! drops under ASan/UBSan/LSan at O0 and O2.

use std::fmt::Write as _;
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use nexa_ast::Surface;
use nexa_codegen::{
    ArtifactKind, BuildProfile, CodegenOptions, OverflowMode, RuntimeProfile, TargetSpec,
    discover_toolchain,
};
use nexa_codegen_c::emit_c11;
use nexa_hir::{lower_to_hir, verify_hir};
use nexa_mir::{
    AdtKind, Callee, MirFn, MirProgram, MirTy, MirTyId, Operand, OptLevel, RuntimeOp,
    TerminatorKind, VerifiedMir, compile_hir_to_verified_mir, operand_ty, place_ty, verify_mir,
};
use nexa_parser::parse;
use nexa_sema::analyze_full;
use nexa_sema::model::SourceUnit;
use nexa_source::SourceMap;

static SEQ: AtomicU64 = AtomicU64::new(0);

struct Compilation {
    verified: VerifiedMir,
    sources: SourceMap,
    options: CodegenOptions,
}

fn compile_source(tag: &str, source: &str, opt_level: OptLevel) -> Compilation {
    let sequence = SEQ.fetch_add(1, Ordering::Relaxed);
    let out_path = std::env::temp_dir().join(format!(
        "nexa_ordinary_clone_{tag}_{}_{sequence}.o",
        std::process::id()
    ));
    let mut sources = SourceMap::new();
    let file = sources.add_file(
        PathBuf::from(format!("ordinary_clone_{tag}.nx")),
        source.to_string(),
    );
    let parsed = parse(file, source, Surface::Mixed);
    assert!(
        !parsed.diagnostics.has_errors(),
        "parse failed:\n{:?}",
        parsed.diagnostics
    );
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
        "sema failed:\n{}",
        render_diagnostics(&analysis.diagnostics, &sources)
    );
    let (hir, diagnostics) = lower_to_hir(&analysis);
    assert!(
        !diagnostics.has_errors(),
        "HIR lowering failed:\n{}",
        render_diagnostics(&diagnostics, &sources)
    );
    let diagnostics = verify_hir(&hir);
    assert!(
        !diagnostics.has_errors(),
        "HIR verification failed:\n{}",
        render_diagnostics(&diagnostics, &sources)
    );
    let (verified, stats) = compile_hir_to_verified_mir(&hir, opt_level)
        .expect("MIR verification failed for ordinary-clone fixture");
    let mut options = CodegenOptions::for_host(out_path, BuildProfile::Debug);
    options.artifact_kind = ArtifactKind::Object;
    options.opt_level = opt_level;
    options.overflow = OverflowMode::Checked;
    options.opt_stats = stats;
    options.runtime_profile = RuntimeProfile::Server;
    Compilation {
        verified,
        sources,
        options,
    }
}

fn render_diagnostics(diagnostics: &nexa_diag::Diagnostics, sources: &SourceMap) -> String {
    diagnostics
        .as_slice()
        .iter()
        .map(|diagnostic| diagnostic.render(sources))
        .collect::<Vec<_>>()
        .join("\n")
}

fn function<'a>(compilation: &'a Compilation, source_name: &str) -> &'a MirFn {
    compilation
        .verified
        .program()
        .functions
        .iter()
        .find(|function| function.source_name == source_name)
        .unwrap_or_else(|| panic!("missing MIR function `{source_name}`"))
}

fn ty_id(compilation: &Compilation, ty: MirTy) -> MirTyId {
    compilation
        .verified
        .program()
        .types
        .find_ty(&ty)
        .unwrap_or_else(|| panic!("MIR type {ty:?} was not interned"))
}

fn c_ty(compilation: &Compilation, ty: MirTyId) -> String {
    let types = &compilation.verified.program().types;
    match types.get(ty) {
        MirTy::Unit | MirTy::Never | MirTy::Error => "nx_unit".into(),
        MirTy::String => "nx_string".into(),
        MirTy::Vec(_) => format!("nx_vec_{}", ty.0),
        MirTy::Array(_, _) => format!("nx_arr_{}", ty.0),
        MirTy::Tuple(fields) if fields.is_empty() => "nx_unit".into(),
        MirTy::Tuple(_) => format!("nx_tup_{}", ty.0),
        MirTy::Adt(aid) => types.adt(*aid).c_name.clone(),
        other => panic!("test harness has no C type spelling for {other:?}"),
    }
}

fn ordinary_clone_calls(
    function: &MirFn,
) -> Vec<(MirTyId, Vec<nexa_mir::Operand>, nexa_mir::Place)> {
    let mut calls = Vec::new();
    for block in &function.blocks {
        let Some(terminator) = &block.terminator else {
            continue;
        };
        if let TerminatorKind::Call {
            func: Callee::Runtime(RuntimeOp::OrdinaryClone { ty }),
            args,
            destination,
            ..
        } = &terminator.kind
        {
            calls.push((*ty, args.clone(), destination.clone()));
        }
    }
    calls
}

fn mutate_ordinary_clone_call(
    program: &mut MirProgram,
    source_name: &str,
    mutate: impl FnOnce(&mut RuntimeOp, &mut Vec<Operand>, &mut nexa_mir::Place),
) {
    let function = program
        .functions
        .iter_mut()
        .find(|function| function.source_name == source_name)
        .unwrap_or_else(|| panic!("missing mutable MIR function `{source_name}`"));
    for block in &mut function.blocks {
        let Some(terminator) = &mut block.terminator else {
            continue;
        };
        if let TerminatorKind::Call {
            func: Callee::Runtime(operation),
            args,
            destination,
            ..
        } = &mut terminator.kind
            && matches!(operation, RuntimeOp::OrdinaryClone { .. })
        {
            mutate(operation, args, destination);
            return;
        }
    }
    panic!("missing OrdinaryClone operation in `{source_name}`");
}

fn assert_codegen_rejects_mutated_clone(
    compilation: &Compilation,
    program: MirProgram,
    description: &str,
) {
    let verified = verify_mir(program).unwrap_or_else(|diagnostics| {
        panic!("mutated MIR must pass generic verification: {diagnostics:?}")
    });
    let diagnostics = emit_c11(&verified, &compilation.sources, &compilation.options)
        .err()
        .unwrap_or_else(|| panic!("codegen accepted invalid ordinary-clone {description}"));
    let rendered = render_diagnostics(&diagnostics, &compilation.sources);
    assert!(
        rendered.contains("E0920"),
        "invalid ordinary-clone {description} must fail closed in codegen:\n{rendered}"
    );
}

fn assert_typed_clone_call(compilation: &Compilation, source_name: &str, expected_ty: MirTyId) {
    let function = function(compilation, source_name);
    let calls = ordinary_clone_calls(function);
    assert_eq!(
        calls.len(),
        1,
        "{source_name} must have one typed clone call"
    );
    let (clone_ty, args, destination) = &calls[0];
    assert_eq!(
        *clone_ty, expected_ty,
        "clone operation must carry concrete T"
    );
    assert_eq!(args.len(), 1, "clone source is one shared reference");
    assert_eq!(
        operand_ty(&compilation.verified.program().types, function, &args[0]).unwrap(),
        ty_id(compilation, MirTy::Ref(expected_ty)),
        "clone source operand must be `&T`"
    );
    assert_eq!(
        place_ty(&compilation.verified.program().types, function, destination).unwrap(),
        expected_ty,
        "fresh result destination must have the same T"
    );
    assert!(destination.is_local());
    assert!(
        function.locals[destination.local.0 as usize]
            .ownership
            .is_temp
    );
    assert!(
        matches!(args[0], nexa_mir::Operand::Copy(_)),
        "shared-reference source must be copied, never moved"
    );
}

fn instrument_string_drops(c: &mut String, string_ty: MirTyId) {
    let signature = format!("static void nx_drop_{}(nx_string *p) {{", string_ty.0);
    let original = format!("{signature}\n    if (p == NULL) return;\n    nx_string_drop(p);\n}}");
    let instrumented = format!(
        "{signature}\n    if (p == NULL) return;\n    if (p->ptr != NULL) {{ printf(\"DROP|%.*s\\n\", (int)p->len, (const char *)p->ptr); fflush(stdout); }}\n    nx_string_drop(p);\n}}"
    );
    assert!(
        c.contains(&original),
        "String drop helper missing from generated C"
    );
    *c = c.replacen(&original, &instrumented, 1);
}

fn run_sanitized_fixture(opt_level: OptLevel) -> Result<Vec<String>, String> {
    let sequence = SEQ.fetch_add(1, Ordering::Relaxed);
    let (opt_name, c_opt) = match opt_level {
        OptLevel::O0 => ("o0", "-O0"),
        OptLevel::O2 => ("o2", "-O2"),
        _ => unreachable!("ordinary-clone sanitizer matrix uses O0 and O2"),
    };
    let directory = std::env::temp_dir().join(format!(
        "nexa_ordinary_clone_{opt_name}_{}_{sequence}",
        std::process::id()
    ));
    fs::create_dir_all(&directory).unwrap();

    let compilation = compile_source("sanitized", SANITIZER_SOURCE, opt_level);
    let (mut c, _) = emit_c11(
        &compilation.verified,
        &compilation.sources,
        &compilation.options,
    )
    .map_err(|diagnostics| render_diagnostics(&diagnostics, &compilation.sources))?;

    let string_ty = ty_id(&compilation, MirTy::String);
    instrument_string_drops(&mut c, string_ty);

    let vec_string_ty = ty_id(&compilation, MirTy::Vec(string_ty));
    let tuple_name_vec_ty = ty_id(&compilation, MirTy::Tuple(vec![string_ty, vec_string_ty]));
    let string_array_ty = ty_id(&compilation, MirTy::Array(string_ty, 2));
    let nested_adt = compilation
        .verified
        .program()
        .types
        .adts
        .iter()
        .find(|adt| adt.kind == AdtKind::Struct && adt.display_name == "Nested")
        .unwrap_or_else(|| panic!("Nested MIR struct was not monomorphized"))
        .id;
    let nested_ty = ty_id(&compilation, MirTy::Adt(nested_adt));

    let string_pair_ty = ty_id(&compilation, MirTy::Tuple(vec![string_ty, string_ty]));
    let vec_pair_ty = ty_id(
        &compilation,
        MirTy::Tuple(vec![vec_string_ty, vec_string_ty]),
    );
    let tuple_pair_ty = ty_id(
        &compilation,
        MirTy::Tuple(vec![tuple_name_vec_ty, tuple_name_vec_ty]),
    );
    let array_pair_ty = ty_id(
        &compilation,
        MirTy::Tuple(vec![string_array_ty, string_array_ty]),
    );
    let nested_pair_ty = ty_id(&compilation, MirTy::Tuple(vec![nested_ty, nested_ty]));

    for (source_name, result_ty) in [
        ("clone_string_pair", string_pair_ty),
        ("clone_vec_pair", vec_pair_ty),
        ("clone_tuple_pair", tuple_pair_ty),
        ("clone_array_pair", array_pair_ty),
        ("clone_nested_pair", nested_pair_ty),
    ] {
        let calls = ordinary_clone_calls(function(&compilation, source_name));
        assert_eq!(calls.len(), 1, "{source_name} must use ordinary clone MIR");
        assert_eq!(
            calls[0].0,
            match compilation.verified.program().types.get(result_ty) {
                MirTy::Tuple(fields) => fields[0],
                other => panic!("expected clone result pair, found {other:?}"),
            },
            "clone operation must be typed to its source/result aggregate"
        );
        assert_typed_clone_call(&compilation, source_name, calls[0].0);
    }

    let string_fn = function(&compilation, "clone_string_pair")
        .mangled_name
        .clone();
    let vec_fn = function(&compilation, "clone_vec_pair")
        .mangled_name
        .clone();
    let tuple_fn = function(&compilation, "clone_tuple_pair")
        .mangled_name
        .clone();
    let array_fn = function(&compilation, "clone_array_pair")
        .mangled_name
        .clone();
    let nested_fn = function(&compilation, "clone_nested_pair")
        .mangled_name
        .clone();

    let mut main = String::new();
    writeln!(
        main,
        "static int clone_test_string_eq(nx_string value, const char *expected) {{\n    size_t n = strlen(expected);\n    return value.len == n && (n == 0 || (value.ptr != NULL && memcmp(value.ptr, expected, n) == 0));\n}}"
    )
    .unwrap();
    writeln!(main, "int main(void) {{").unwrap();

    let string_pair_c = c_ty(&compilation, string_pair_ty);
    writeln!(main, "    {string_pair_c} strings = {string_fn}();").unwrap();
    writeln!(main, "    if (strings.f0.ptr == strings.f1.ptr) return 11;").unwrap();
    writeln!(main, "    if (!clone_test_string_eq(strings.f0, \"string-source\") || !clone_test_string_eq(strings.f1, \"string\")) return 12;").unwrap();

    let vec_pair_c = c_ty(&compilation, vec_pair_ty);
    writeln!(main, "    {vec_pair_c} vectors = {vec_fn}();").unwrap();
    writeln!(main, "    if (vectors.f0.ptr == vectors.f1.ptr || vectors.f0.len != 3u || vectors.f1.len != 2u) return 21;").unwrap();
    writeln!(main, "    if (vectors.f0.ptr[0].ptr == vectors.f1.ptr[0].ptr || vectors.f0.ptr[1].ptr == vectors.f1.ptr[1].ptr) return 22;").unwrap();
    writeln!(main, "    if (!clone_test_string_eq(vectors.f0.ptr[0], \"vec-a-source\") || !clone_test_string_eq(vectors.f1.ptr[0], \"vec-a\") || !clone_test_string_eq(vectors.f0.ptr[1], \"vec-b\") || !clone_test_string_eq(vectors.f1.ptr[1], \"vec-b\") || !clone_test_string_eq(vectors.f0.ptr[2], \"vec-extra\")) return 23;").unwrap();

    let tuple_pair_c = c_ty(&compilation, tuple_pair_ty);
    writeln!(main, "    {tuple_pair_c} tuples = {tuple_fn}();").unwrap();
    writeln!(main, "    if (tuples.f0.f0.ptr == tuples.f1.f0.ptr || tuples.f0.f1.ptr == tuples.f1.f1.ptr || tuples.f0.f1.ptr[0].ptr == tuples.f1.f1.ptr[0].ptr) return 31;").unwrap();
    writeln!(
        main,
        "    if (tuples.f0.f1.len != 2u || tuples.f1.f1.len != 1u) return 32;"
    )
    .unwrap();
    writeln!(main, "    if (!clone_test_string_eq(tuples.f0.f0, \"tuple-name-source\") || !clone_test_string_eq(tuples.f1.f0, \"tuple-name\") || !clone_test_string_eq(tuples.f0.f1.ptr[0], \"tuple-a-source\") || !clone_test_string_eq(tuples.f1.f1.ptr[0], \"tuple-a\") || !clone_test_string_eq(tuples.f0.f1.ptr[1], \"tuple-extra\")) return 33;").unwrap();

    let array_pair_c = c_ty(&compilation, array_pair_ty);
    writeln!(main, "    {array_pair_c} arrays = {array_fn}();").unwrap();
    writeln!(main, "    if (arrays.f0.data[0].ptr == arrays.f1.data[0].ptr || arrays.f0.data[1].ptr == arrays.f1.data[1].ptr) return 41;").unwrap();
    writeln!(main, "    if (!clone_test_string_eq(arrays.f0.data[0], \"array-a-source\") || !clone_test_string_eq(arrays.f1.data[0], \"array-a\") || !clone_test_string_eq(arrays.f0.data[1], \"array-b-source\") || !clone_test_string_eq(arrays.f1.data[1], \"array-b\")) return 42;").unwrap();

    let nested_pair_c = c_ty(&compilation, nested_pair_ty);
    writeln!(main, "    {nested_pair_c} nested = {nested_fn}();").unwrap();
    writeln!(main, "    if (nested.f0.f0.ptr == nested.f1.f0.ptr || nested.f0.f1.ptr == nested.f1.f1.ptr || nested.f0.f1.ptr[0].ptr == nested.f1.f1.ptr[0].ptr || nested.f0.f2.f0.ptr == nested.f1.f2.f0.ptr || nested.f0.f2.f1.ptr == nested.f1.f2.f1.ptr || nested.f0.f3.data[0].ptr == nested.f1.f3.data[0].ptr || nested.f0.f3.data[1].ptr == nested.f1.f3.data[1].ptr) return 51;").unwrap();
    writeln!(
        main,
        "    if (nested.f0.f1.len != 2u || nested.f1.f1.len != 1u) return 52;"
    )
    .unwrap();
    writeln!(main, "    if (!clone_test_string_eq(nested.f0.f0, \"nested-label-source\") || !clone_test_string_eq(nested.f1.f0, \"nested-label\") || !clone_test_string_eq(nested.f0.f1.ptr[0], \"nested-item-source\") || !clone_test_string_eq(nested.f1.f1.ptr[0], \"nested-item\") || !clone_test_string_eq(nested.f0.f1.ptr[1], \"nested-extra\") || !clone_test_string_eq(nested.f0.f2.f0, \"nested-pair-a-source\") || !clone_test_string_eq(nested.f1.f2.f0, \"nested-pair-a\") || !clone_test_string_eq(nested.f0.f2.f1, \"nested-pair-b\") || !clone_test_string_eq(nested.f1.f2.f1, \"nested-pair-b\") || !clone_test_string_eq(nested.f0.f3.data[0], \"nested-tag-a-source\") || !clone_test_string_eq(nested.f1.f3.data[0], \"nested-tag-a\") || !clone_test_string_eq(nested.f0.f3.data[1], \"nested-tag-b-source\") || !clone_test_string_eq(nested.f1.f3.data[1], \"nested-tag-b\")) return 53;").unwrap();

    writeln!(main, "    nx_drop_{}(&strings);", string_pair_ty.0).unwrap();
    writeln!(main, "    nx_drop_{}(&vectors);", vec_pair_ty.0).unwrap();
    writeln!(main, "    nx_drop_{}(&tuples);", tuple_pair_ty.0).unwrap();
    writeln!(main, "    nx_drop_{}(&arrays);", array_pair_ty.0).unwrap();
    writeln!(main, "    nx_drop_{}(&nested);", nested_pair_ty.0).unwrap();
    writeln!(main, "    puts(\"CLONE_OK\");\n    return 0;\n}}").unwrap();
    c.push_str(&main);

    let c_path = directory.join("fixture.c");
    fs::write(&c_path, &c).unwrap();
    let binary = directory.join("fixture");
    let toolchain = discover_toolchain(None, &TargetSpec::host())
        .map_err(|error| format!("failed to discover C toolchain: {error}"))?;
    let compiled = Command::new(&toolchain.cc)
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
            "-fsanitize=address,undefined",
            "-fno-omit-frame-pointer",
            "-g",
            c_opt,
        ])
        .arg(&c_path)
        .arg("-o")
        .arg(&binary)
        .arg("-lm")
        .output()
        .map_err(|error| format!("failed to spawn sanitized C compiler: {error}"))?;
    if !compiled.status.success() {
        let message = format!(
            "sanitized C build failed at {opt_name}:\n{}\n--- generated C ---\n{c}",
            String::from_utf8_lossy(&compiled.stderr)
        );
        let _ = fs::remove_dir_all(&directory);
        return Err(message);
    }

    let run = Command::new(&binary)
        .env("ASAN_OPTIONS", "detect_leaks=1:halt_on_error=1")
        .env("LSAN_OPTIONS", "exitcode=23")
        .env("UBSAN_OPTIONS", "halt_on_error=1:print_stacktrace=1")
        .output()
        .map_err(|error| format!("failed to run sanitized fixture: {error}"))?;
    let stdout = String::from_utf8_lossy(&run.stdout);
    let stderr = String::from_utf8_lossy(&run.stderr);
    let actual: Vec<String> = stdout.lines().map(str::to_owned).collect();
    let _ = fs::remove_dir_all(&directory);
    if !run.status.success() {
        return Err(format!(
            "ordinary-clone C fixture failed at {opt_name} ({}):\nstdout:\n{stdout}\nstderr:\n{stderr}",
            run.status
        ));
    }
    if !stderr.is_empty() {
        return Err(format!(
            "ordinary-clone sanitizer reported at {opt_name}:\n{stderr}\nstdout:\n{stdout}"
        ));
    }
    Ok(actual)
}

const SANITIZER_SOURCE: &str = r#"
use std::collections::Vec;
use std::string::String;

#[derive(Clone)]
pub struct Nested {
    label: String,
    items: Vec<String>,
    pair: (String, String),
    tags: [String; 2],
}

pub fn clone_string_pair() -> (String, String) {
    let mut source: String = String::from("string");
    let cloned: String = source.clone();
    source.push_str("-source");
    (source, cloned)
}

pub fn clone_vec_pair() -> (Vec<String>, Vec<String>) {
    let mut source: Vec<String> = Vec::new();
    source.push(String::from("vec-a"));
    source.push(String::from("vec-b"));
    let cloned: Vec<String> = source.clone();
    source[0].push_str("-source");
    source.push(String::from("vec-extra"));
    (source, cloned)
}

pub fn clone_tuple_pair() -> ((String, Vec<String>), (String, Vec<String>)) {
    let mut source: (String, Vec<String>) = (String::from("tuple-name"), Vec::new());
    source.1.push(String::from("tuple-a"));
    let cloned: (String, Vec<String>) = source.clone();
    source.0.push_str("-source");
    source.1[0].push_str("-source");
    source.1.push(String::from("tuple-extra"));
    (source, cloned)
}

pub fn clone_array_pair() -> ([String; 2], [String; 2]) {
    let mut source: [String; 2] = [String::from("array-a"), String::from("array-b")];
    let cloned: [String; 2] = source.clone();
    source[0].push_str("-source");
    source[1].push_str("-source");
    (source, cloned)
}

pub fn clone_nested_pair() -> (Nested, Nested) {
    let mut items: Vec<String> = Vec::new();
    items.push(String::from("nested-item"));
    let mut source: Nested = Nested {
        label: String::from("nested-label"),
        items,
        pair: (String::from("nested-pair-a"), String::from("nested-pair-b")),
        tags: [String::from("nested-tag-a"), String::from("nested-tag-b")],
    };
    let cloned: Nested = source.clone();
    source.label.push_str("-source");
    source.items[0].push_str("-source");
    source.items.push(String::from("nested-extra"));
    source.pair.0.push_str("-source");
    source.tags[0].push_str("-source");
    source.tags[1].push_str("-source");
    (source, cloned)
}
"#;

#[test]
fn ordinary_clone_lowers_to_typed_shared_borrow_and_emits_clone_glue() {
    // This is the pre-implementation E0801 reproducer from the Phase 10.5g
    // fail-before capture: sema accepts it, MIR records the typed call, and C
    // emission must now wire the existing String clone glue.
    let source = r#"use std::string::String;

fn main() -> I32 {
    let source: String = String::from("ordinary-clone");
    let cloned: String = source.clone();
    std::assert(source.len_bytes() == 14);
    std::assert(cloned.len_bytes() == 14);
    0
}
"#;
    let mut compilation = compile_source("typed_string", source, OptLevel::O0);
    let string_ty = ty_id(&compilation, MirTy::String);
    assert_typed_clone_call(&compilation, "main", string_ty);
    compilation.options.artifact_kind = ArtifactKind::Executable;
    let (c, _) = emit_c11(
        &compilation.verified,
        &compilation.sources,
        &compilation.options,
    )
    .expect("ordinary String.clone must emit C");
    assert!(c.contains(&format!(
        "static void nx_clone_{}(void *src, void *dst) {{",
        string_ty.0
    )));
    assert!(c.contains(&format!("nx_clone_{}((void *)", string_ty.0)));

    let directory = std::env::temp_dir().join(format!(
        "nexa_ordinary_clone_fail_before_{}",
        std::process::id()
    ));
    fs::create_dir_all(&directory).unwrap();
    let c_path = directory.join("fail_before.c");
    let binary = directory.join("fail_before");
    fs::write(&c_path, &c).unwrap();
    let toolchain = discover_toolchain(None, &TargetSpec::host())
        .expect("C toolchain must be available for the fail-before regression");
    let compiled = Command::new(&toolchain.cc)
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
        ])
        .arg(&c_path)
        .arg("-o")
        .arg(&binary)
        .arg("-lm")
        .output()
        .expect("generated C compiler must start");
    assert!(
        compiled.status.success(),
        "fail-before source must compile as generated C:\n{}",
        String::from_utf8_lossy(&compiled.stderr)
    );
    let execution = Command::new(&binary)
        .output()
        .expect("generated fail-before binary must run");
    assert!(
        execution.status.success(),
        "fail-before source must execute successfully:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&execution.stdout),
        String::from_utf8_lossy(&execution.stderr)
    );
    assert!(execution.stdout.is_empty());
    assert!(execution.stderr.is_empty());
    let _ = fs::remove_dir_all(&directory);
}

#[test]
fn codegen_rejects_malformed_ordinary_clone_types_and_operands() {
    let source = r#"
pub fn clone_string(take source: String) -> String {
    let number: I32 = 7;
    let cloned: String = source.clone();
    let ignored: I32 = number;
    cloned
}
"#;
    let compilation = compile_source("malformed_op", source, OptLevel::O0);
    let function = function(&compilation, "clone_string");
    let number_local = function
        .locals
        .iter()
        .find(|local| local.name.as_deref() == Some("number"))
        .expect("I32 local must be available for the wrong-source mutation")
        .id;
    let i32_ty = ty_id(&compilation, MirTy::I32);

    let mut wrong_result_type = compilation.verified.clone().into_inner();
    mutate_ordinary_clone_call(&mut wrong_result_type, "clone_string", |operation, _, _| {
        let RuntimeOp::OrdinaryClone { ty } = operation else {
            unreachable!()
        };
        *ty = i32_ty;
    });
    assert_codegen_rejects_mutated_clone(&compilation, wrong_result_type, "result type");

    let mut wrong_source_type = compilation.verified.clone().into_inner();
    mutate_ordinary_clone_call(&mut wrong_source_type, "clone_string", |_, args, _| {
        args[0] = Operand::Copy(nexa_mir::Place::local(number_local));
    });
    assert_codegen_rejects_mutated_clone(&compilation, wrong_source_type, "source type");

    let mut wrong_operand_count = compilation.verified.clone().into_inner();
    mutate_ordinary_clone_call(&mut wrong_operand_count, "clone_string", |_, args, _| {
        args.clear();
    });
    assert_codegen_rejects_mutated_clone(&compilation, wrong_operand_count, "operand count");
}

#[test]
fn ordinary_clone_supported_shapes_are_independent_and_drop_exactly_once_at_o0_and_o2() {
    let expected = [
        "DROP|string-source",
        "DROP|string",
        "DROP|vec-a-source",
        "DROP|vec-b",
        "DROP|vec-extra",
        "DROP|vec-a",
        "DROP|vec-b",
        "DROP|tuple-name-source",
        "DROP|tuple-a-source",
        "DROP|tuple-extra",
        "DROP|tuple-name",
        "DROP|tuple-a",
        "DROP|array-a-source",
        "DROP|array-b-source",
        "DROP|array-a",
        "DROP|array-b",
        "DROP|nested-label-source",
        "DROP|nested-item-source",
        "DROP|nested-extra",
        "DROP|nested-pair-a-source",
        "DROP|nested-pair-b",
        "DROP|nested-tag-a-source",
        "DROP|nested-tag-b-source",
        "DROP|nested-label",
        "DROP|nested-item",
        "DROP|nested-pair-a",
        "DROP|nested-pair-b",
        "DROP|nested-tag-a",
        "DROP|nested-tag-b",
        "CLONE_OK",
    ];
    for opt_level in [OptLevel::O0, OptLevel::O2] {
        let actual = run_sanitized_fixture(opt_level)
            .unwrap_or_else(|error| panic!("ordinary clone sanitizer matrix failed:\n{error}"));
        assert_eq!(
            actual.iter().map(String::as_str).collect::<Vec<_>>(),
            expected
        );
    }
}

#[test]
fn supported_resource_free_aggregate_uses_a_value_copy_without_clone_glue() {
    let source = r#"
#[derive(Clone)]
pub struct Plain {
    count: I32,
    enabled: Bool,
}
pub fn clone_plain() -> (Plain, Plain) {
    let source: Plain = Plain { count: 7, enabled: true };
    let cloned: Plain = source.clone();
    (source, cloned)
}
"#;
    let compilation = compile_source("plain_copy", source, OptLevel::O0);
    let program = compilation.verified.program();
    let adt = program
        .types
        .adts
        .iter()
        .find(|adt| adt.kind == AdtKind::Struct && adt.display_name == "Plain")
        .expect("Plain MIR struct must exist");
    let plain_ty = program
        .types
        .find_ty(&MirTy::Adt(adt.id))
        .expect("Plain MIR type must exist");
    assert_typed_clone_call(&compilation, "clone_plain", plain_ty);
    let (c, _) = emit_c11(
        &compilation.verified,
        &compilation.sources,
        &compilation.options,
    )
    .expect("resource-free aggregate clone must emit C");
    assert!(
        !c.contains("nx_clone_"),
        "resource-free aggregate must not need clone glue:\n{c}"
    );
    let function = function(&compilation, "clone_plain");
    let body_start = c
        .find(&format!("{}(", function.mangled_name))
        .expect("generated clone_plain function missing");
    let body = &c[body_start..];
    assert!(
        body.contains(" = *(_a"),
        "ordinary clone without glue must copy through the shared source:\n{body}"
    );
}

#[test]
fn unsupported_root_and_child_clone_shapes_remain_e0801_gated() {
    let source = r#"
use std::collections::Vec;
use std::memory::Box;
use std::string::String;
pub fn clone_option(take source: Option<String>) -> Option<String> {
    source.clone()
}
pub fn clone_box(take source: Box<String>) -> Box<String> {
    source.clone()
}
pub fn clone_vec_box(take source: Vec<Box<String>>) -> Vec<Box<String>> {
    source.clone()
}
"#;
    let compilation = compile_source("unsupported_shapes", source, OptLevel::O0);
    for source_name in ["clone_option", "clone_box", "clone_vec_box"] {
        let function = function(&compilation, source_name);
        assert!(
            ordinary_clone_calls(function).is_empty(),
            "unsupported `{source_name}` must not lower to OrdinaryClone"
        );
        assert!(
            function.blocks.iter().any(|block| {
                block.terminator.as_ref().is_some_and(|terminator| {
                    matches!(
                        &terminator.kind,
                        TerminatorKind::Call {
                            func: Callee::Runtime(RuntimeOp::UnsupportedProfile { .. }),
                            ..
                        }
                    )
                })
            }),
            "unsupported `{source_name}` must retain UnsupportedProfile MIR"
        );
    }
    let diagnostics = emit_c11(
        &compilation.verified,
        &compilation.sources,
        &compilation.options,
    )
    .expect_err("unsupported ordinary clone shapes must not emit C");
    let rendered = render_diagnostics(&diagnostics, &compilation.sources);
    assert!(
        rendered.contains("E0801"),
        "expected retained E0801:\n{rendered}"
    );
}

#[test]
fn shared_and_handler_clone_keep_their_existing_special_mir_operations() {
    let source = r#"
use std::memory::Shared;
use ui::Handler;
pub fn clone_shared(take source: Shared<I32>) -> Shared<I32> {
    source.clone()
}
pub fn clone_handler(take source: Handler<I32>) -> Handler<I32> {
    source.clone()
}
"#;
    let compilation = compile_source("special_paths", source, OptLevel::O0);
    for (source_name, expected) in [
        ("clone_shared", "SharedClone"),
        ("clone_handler", "UiHandlerClone"),
    ] {
        let function = function(&compilation, source_name);
        assert!(ordinary_clone_calls(function).is_empty());
        let operations: Vec<&RuntimeOp> = function
            .blocks
            .iter()
            .filter_map(|block| block.terminator.as_ref())
            .filter_map(|terminator| match &terminator.kind {
                TerminatorKind::Call {
                    func: Callee::Runtime(operation),
                    ..
                } => Some(operation),
                _ => None,
            })
            .collect();
        let found = operations
            .iter()
            .any(|operation| match (expected, operation) {
                ("SharedClone", RuntimeOp::SharedClone(_)) => true,
                ("UiHandlerClone", RuntimeOp::UiHandlerClone) => true,
                _ => false,
            });
        assert!(
            found,
            "{source_name} must keep its {expected} operation; saw {operations:?}"
        );
    }
    let (c, _) = emit_c11(
        &compilation.verified,
        &compilation.sources,
        &compilation.options,
    )
    .expect("Shared and Handler clone special paths must still emit");
    assert!(
        c.contains("atomic_fetch_add"),
        "Shared clone must retain its reference-count increment"
    );
    assert!(
        c.contains("nx_ui_handler_retain"),
        "Handler clone must retain its existing handle-retain path"
    );
}

#[test]
fn user_impl_clone_method_resolution_is_not_replaced_by_ordinary_glue() {
    let source = r#"
use std::string::String;
pub struct Custom {
    label: String,
}
impl Clone for Custom {
    fn clone(borrow self) -> Custom {
        Custom { label: String::from("custom") }
    }
}
pub fn clone_custom(take source: Custom) -> Custom {
    source.clone()
}
"#;
    let compilation = compile_source("custom_impl", source, OptLevel::O0);
    let function = function(&compilation, "clone_custom");
    assert!(ordinary_clone_calls(function).is_empty());
    assert!(
        function.blocks.iter().any(|block| {
            block.terminator.as_ref().is_some_and(|terminator| {
                matches!(
                    &terminator.kind,
                    TerminatorKind::Call {
                        func: Callee::Direct(_),
                        ..
                    }
                )
            })
        }),
        "user `impl Clone` must keep existing method resolution"
    );
}
