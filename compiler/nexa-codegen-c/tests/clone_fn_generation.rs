//! Phase 09 9B.1f-impl-a — per-type clone function generation tests.
//!
//! These tests cover the `static void nx_clone_<id>(void *src, void *dst)`
//! glue that `reports/PHASE_09_9B1F_IMPL_A_REPORT.md` §4–§5 specifies. Clone
//! glue is a capability only: no state operation calls it yet (`get_clone`
//! wiring is 9B.1f-impl-b), so the emission tests also assert the functions
//! are not referenced, and the regression tests assert `get_clone` is still
//! rejected by the existing unsupported-profile diagnostic.

use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use nexa_ast::Surface;
use nexa_codegen::{
    ArtifactKind, BuildProfile, CodegenOptions, OverflowMode, RuntimeProfile, discover_toolchain,
};
use nexa_codegen_c::emit_c11;
use nexa_hir::{lower_to_hir, verify_hir};
use nexa_mir::{AdtKind, MirTy, MirTyId, OptLevel, VerifiedMir, compile_hir_to_verified_mir};
use nexa_parser::parse;
use nexa_sema::analyze_full;
use nexa_sema::model::SourceUnit;
use nexa_source::SourceMap;

static SEQ: AtomicU64 = AtomicU64::new(0);

struct Compiled {
    verified: VerifiedMir,
    sources: SourceMap,
    options: CodegenOptions,
}

/// Runs the frozen front end plus MIR lowering/verification. Does not emit C.
fn compile_source(tag: &str, source: &str) -> Compiled {
    let sequence = SEQ.fetch_add(1, Ordering::Relaxed);
    let out_path = std::env::temp_dir().join(format!(
        "nexa_clonefn_{tag}_{}_{sequence}.o",
        std::process::id()
    ));
    let mut sources = SourceMap::new();
    let file = sources.add_file(
        PathBuf::from(format!("clone_fn_generation_{tag}.nx")),
        source.to_string(),
    );
    let parsed = parse(file, source, Surface::Mixed);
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
        "sema failed: {}",
        analysis
            .diagnostics
            .as_slice()
            .iter()
            .map(|d| d.render(&sources))
            .collect::<Vec<_>>()
            .join("\n")
    );
    let (hir, hir_diagnostics) = lower_to_hir(&analysis);
    assert!(!hir_diagnostics.has_errors(), "{:?}", hir_diagnostics);
    let hir_verification = verify_hir(&hir);
    assert!(!hir_verification.has_errors(), "{:?}", hir_verification);
    let (verified, stats) = compile_hir_to_verified_mir(&hir, OptLevel::O0)
        .expect("MIR verification failed for clone fn fixture");
    let mut options = CodegenOptions::for_host(out_path, BuildProfile::Debug);
    options.artifact_kind = ArtifactKind::Object;
    options.opt_level = OptLevel::O0;
    options.overflow = OverflowMode::Checked;
    options.opt_stats = stats;
    options.runtime_profile = RuntimeProfile::Server;
    Compiled {
        verified,
        sources,
        options,
    }
}

fn emit_source(tag: &str, source: &str) -> Result<(String, VerifiedMir), nexa_diag::Diagnostics> {
    let compiled = compile_source(tag, source);
    let (c, _) = emit_c11(&compiled.verified, &compiled.sources, &compiled.options)?;
    Ok((c, compiled.verified))
}

/// Resolves the interned `MirTyId` for a MIR type; panics if it is absent.
fn id_for(verified: &VerifiedMir, ty: MirTy) -> u32 {
    verified
        .program()
        .types
        .find_ty(&ty)
        .unwrap_or_else(|| panic!("type {ty:?} must be interned in the MIR arena"))
        .0
}

fn adt_id(verified: &VerifiedMir, display_name: &str) -> nexa_mir::AdtId {
    verified
        .program()
        .types
        .adts
        .iter()
        .find(|adt| adt.display_name == display_name)
        .map(|adt| adt.id)
        .unwrap_or_else(|| panic!("{display_name} ADT must exist"))
}

fn state_source(component: &str, body: &str, view: &str) -> String {
    format!(
        "use std::collections::Vec;\n\
         use ui::State;\n\
         pub component {component}() {{\n\
         {body}\n\
             view {{ {view} }}\n\
         }}\n"
    )
}

fn clone_decl(id: u32) -> String {
    format!("static void nx_clone_{id}(void *src, void *dst);")
}

fn clone_def(id: u32) -> String {
    format!("static void nx_clone_{id}(void *src, void *dst) {{")
}

fn assert_clone_emitted_once(c: &str, id: u32) {
    assert_eq!(
        c.matches(&clone_decl(id)).count(),
        1,
        "expected exactly one forward declaration of nx_clone_{id}:\n{c}"
    );
    assert_eq!(
        c.matches(&clone_def(id)).count(),
        1,
        "expected exactly one definition of nx_clone_{id}:\n{c}"
    );
}

/// Returns the statements of `nx_clone_<id>`: the text after its definition
/// line, up to the closing `}` at column 0. The definition line itself is
/// excluded so that `nx_clone_` occurrences in it are not mistaken for calls.
fn clone_body(c: &str, id: u32) -> &str {
    let start = c
        .find(&clone_def(id))
        .unwrap_or_else(|| panic!("nx_clone_{id} must be defined:\n{c}"));
    let rest = &c[start..];
    let after_def = &rest[rest.find('\n').expect("definition line ends") + 1..];
    let end = after_def.find("\n}\n").expect("clone fn must close");
    &after_def[..end]
}

/// Every `nx_clone_<id>` that has a definition in the translation unit.
fn defined_clone_ids(c: &str) -> Vec<u32> {
    let mut ids = Vec::new();
    for (idx, _) in c.match_indices("static void nx_clone_") {
        let rest = &c[idx + "static void nx_clone_".len()..];
        let digits: String = rest.chars().take_while(|ch| ch.is_ascii_digit()).collect();
        if rest[digits.len()..].starts_with("(void *src, void *dst) {") {
            ids.push(digits.parse().expect("numeric clone id"));
        }
    }
    ids
}

// ---------------------------------------------------------------------------
// A. Clone fn emission tests
// ---------------------------------------------------------------------------

#[test]
fn state_string_payload_emits_clone_fn() {
    let source = state_source(
        "StringPayload",
        "    state title: String = String::from(\"a\")\n\
             let old: String = title.replace(String::from(\"bb\"))",
        "Text(text: \"x\")",
    );
    let (c, verified) = emit_source("string_payload", &source).expect("fixture must emit");
    let id = id_for(&verified, MirTy::String);
    assert_clone_emitted_once(&c, id);
    let body = clone_body(&c, id);
    assert!(
        body.contains("nx_alloc(s->len)") && body.contains("memcpy(d->ptr, s->ptr, s->len)"),
        "String clone must allocate exactly len bytes and copy them:\n{body}"
    );
    assert!(
        body.contains("d->cap = s->len;") && body.contains("d->len = s->len;"),
        "String clone must set len and an exact cap:\n{body}"
    );
}

#[test]
fn state_vec_i32_payload_emits_clone_fn() {
    let source = state_source(
        "VecI32Payload",
        "    state values: Vec<I32> = Vec::new()\n\
             let old: Vec<I32> = values.replace(Vec::new())",
        "Text(text: \"x\")",
    );
    let (c, verified) = emit_source("vec_i32_payload", &source).expect("fixture must emit");
    let i32_id = id_for(&verified, MirTy::I32);
    let vec_id = id_for(&verified, MirTy::Vec(nexa_mir::MirTyId(i32_id)));
    assert_clone_emitted_once(&c, vec_id);
    let body = clone_body(&c, vec_id);
    assert!(
        body.contains("nx_alloc(s->len * sizeof(int32_t))"),
        "Vec<I32> clone must allocate len elements:\n{body}"
    );
    assert!(
        body.contains("d->ptr[i] = s->ptr[i];") && !body.contains("nx_clone_"),
        "Copy element must be assigned, not cloned through a fn:\n{body}"
    );
    // The Copy element type itself gets no clone fn.
    assert!(
        !defined_clone_ids(&c).contains(&i32_id),
        "Copy I32 must not get a clone fn:\n{c}"
    );
}

#[test]
fn state_struct_payload_emits_clone_fn() {
    let source = "\
use ui::State;
struct Payload {
    name: String,
    count: I32,
}
pub component StructPayload() {
    state payload: Payload = Payload { name: String::from(\"a\"), count: 1 }
    let old: Payload = payload.replace(Payload { name: String::from(\"bb\"), count: 2 })
    view { Text(text: \"x\") }
}
";
    let (c, verified) = emit_source("struct_payload", source).expect("fixture must emit");
    let aid = adt_id(&verified, "Payload");
    let payload_id = id_for(&verified, MirTy::Adt(aid));
    assert_clone_emitted_once(&c, payload_id);
    let string_id = id_for(&verified, MirTy::String);
    assert_clone_emitted_once(&c, string_id);
    let body = clone_body(&c, payload_id);
    assert!(
        body.contains(&format!("nx_clone_{string_id}(&(s->f0), &(d->f0));")),
        "struct clone must delegate its String field:\n{body}"
    );
    assert!(
        body.contains("d->f1 = s->f1;"),
        "struct clone must copy its Copy field by assignment:\n{body}"
    );
}

#[test]
fn copy_i32_payload_emits_no_clone_fn() {
    let source = state_source(
        "I32Payload",
        "    state n: I32 = 1\n\
             let r: () = n.set(2)",
        "Text(text: \"x\")",
    );
    let (c, _) = emit_source("i32_payload", &source).expect("fixture must emit");
    assert_eq!(
        c.matches("static void nx_clone_").count(),
        0,
        "Copy-only program must emit no clone fns:\n{c}"
    );
}

#[test]
fn duplicate_state_string_emits_clone_fn_once() {
    let source = "\
use ui::State;
pub component First() {
    state title: String = String::from(\"a\")
    let old_first: String = title.replace(String::from(\"b\"))
    view { Text(text: \"x\") }
}
pub component Second() {
    state title: String = String::from(\"c\")
    let old_second: String = title.replace(String::from(\"d\"))
    view { Text(text: \"y\") }
}
";
    let (c, verified) = emit_source("duplicate_string_clone", source).expect("fixture must emit");
    let id = id_for(&verified, MirTy::String);
    assert_clone_emitted_once(&c, id);
}

/// Sweeps every interned MIR type: a clone fn exists exactly for owned,
/// non-Copy, supported types; never for Copy types, enums, or opaque handles.
#[test]
fn every_monomorphization_matches_clone_glue_predicate() {
    let source = "\
use std::collections::Vec;
use ui::State;
struct Payload { name: String, count: I32 }
enum Dir { Up, Down }
pub component Mixed() {
    state a: String = String::from(\"a\")
    state b: Vec<I32> = Vec::new()
    state c: Vec<String> = Vec::new()
    state d: Payload = Payload { name: String::from(\"p\"), count: 1 }
    state e: I32 = 3
    let ra: String = a.replace(String::from(\"b\"))
    let rb: Vec<I32> = b.replace(Vec::new())
    let rc: Vec<String> = c.replace(Vec::new())
    let rd: Payload = d.replace(Payload { name: String::from(\"q\"), count: 2 })
    let n: I32 = e.with(|v| *v)
    let dir: Dir = Dir::Up
    view { Text(text: \"x\") }
}
";
    let (c, verified) = emit_source("mixed_clone", source).expect("fixture must emit");
    let types = &verified.program().types;
    let defined: BTreeSet<u32> = defined_clone_ids(&c).into_iter().collect();
    let mut expected_owned = 0usize;
    for i in 0..types.len() {
        let tid = MirTyId(i as u32);
        let ty = types.get(tid).clone();
        let is_defined = defined.contains(&(i as u32));
        match ty {
            MirTy::Adt(aid) if types.adt(aid).kind == AdtKind::Enum => {
                assert!(!is_defined, "enum type {i} must never get a clone fn:\n{c}");
            }
            _ if types.is_copy(tid) => {
                assert!(!is_defined, "Copy type {i} must not get a clone fn:\n{c}");
            }
            MirTy::String | MirTy::Vec(_) => {
                assert!(
                    is_defined,
                    "owned type {i} ({ty:?}) must get a clone fn:\n{c}"
                );
                expected_owned += 1;
            }
            _ => {}
        }
        if is_defined {
            assert_clone_emitted_once(&c, i as u32);
        }
    }
    // String, Vec<I32>, and Vec<String> are the owned String/Vec types here;
    // Payload (struct) and Dir (enum) are covered by their own checks.
    assert_eq!(
        expected_owned, 3,
        "fixture owned String/Vec monomorphization count changed"
    );
    let payload_id = id_for(&verified, MirTy::Adt(adt_id(&verified, "Payload")));
    assert!(
        defined.contains(&payload_id),
        "struct Payload with an owned String field must get a clone fn:\n{c}"
    );
}

/// Owned enum payloads are rejected by the existing codegen enum gate
/// (E0920, 9B.1d; Core enum defect) before any clone emission. The clone
/// predicate also excludes them, so no enum clone fn can ever be produced.
#[test]
fn owned_enum_payload_is_gated_before_clone_emission() {
    let source = "\
enum Label { Empty, Text(String) }
pub component EnumLocal() {
    let label: Label = Label::Text(String::from(\"t\"))
    view { Text(text: \"x\") }
}
";
    let diagnostics = emit_source("owned_enum_clone", source)
        .err()
        .expect("owned enum payload must stay rejected by the existing gate");
    assert!(
        diagnostics
            .as_slice()
            .iter()
            .any(|d| d.code == "E0920" && d.message.contains("non-Copy")),
        "expected the existing non-Copy enum E0920 gate, got {:?}",
        diagnostics
            .as_slice()
            .iter()
            .map(|d| d.message.clone())
            .collect::<Vec<_>>()
    );
}

/// The clone fn is emitted but not called by any state operation: its only
/// occurrences are the forward declaration and the definition.
#[test]
fn clone_fn_is_emitted_but_not_wired_into_any_call_site() {
    let source = state_source(
        "NotWired",
        "    state title: String = String::from(\"a\")\n\
             let old: String = title.replace(String::from(\"bb\"))",
        "Text(text: \"x\")",
    );
    let (c, verified) = emit_source("not_wired", &source).expect("fixture must emit");
    let id = id_for(&verified, MirTy::String);
    assert_eq!(
        c.matches(&format!("nx_clone_{id}(")).count(),
        2,
        "nx_clone_{id} must have only its declaration and definition (no call site):\n{c}"
    );
}

// ---------------------------------------------------------------------------
// B. Clone fn correctness (C-level harness, ASan/UBSan + LSan)
// ---------------------------------------------------------------------------

const HARNESS_FLAGS: &[&str] = &[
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
];

/// Appends `harness` to the emitted C, builds it with sanitizers, runs it with
/// leak detection ON (the harness never touches the UI arena), and asserts the
/// exact stdout.
fn run_sanitized_harness(tag: &str, c: &str, harness: &str, expected_stdout: &str) {
    let mut full = c.to_string();
    full.push_str(harness);
    let sequence = SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "nexa_clonefn_harness_{tag}_{}_{sequence}",
        std::process::id()
    ));
    fs::create_dir_all(&dir).unwrap();
    let c_path = dir.join("clone_harness.c");
    fs::write(&c_path, &full).unwrap();
    let bin = dir.join("clone_harness");
    let toolchain = discover_toolchain(None, &nexa_codegen::TargetSpec::host()).unwrap();
    let built = Command::new(&toolchain.cc)
        .args(HARNESS_FLAGS)
        .arg(&c_path)
        .arg("-o")
        .arg(&bin)
        .arg("-lm")
        .output()
        .expect("failed to spawn sanitized C compiler");
    assert!(
        built.status.success(),
        "clone harness build failed:\n{}",
        String::from_utf8_lossy(&built.stderr)
    );
    let run = Command::new(&bin)
        .env("ASAN_OPTIONS", "detect_leaks=1:halt_on_error=1")
        .env("UBSAN_OPTIONS", "halt_on_error=1:print_stacktrace=1")
        .output()
        .expect("failed to run sanitized clone harness");
    let stdout = String::from_utf8_lossy(&run.stdout);
    let stderr = String::from_utf8_lossy(&run.stderr);
    assert!(
        run.status.success(),
        "sanitized clone harness failed (leak, double-free, or UB):\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    assert_eq!(
        stdout, expected_stdout,
        "unexpected clone harness output:\nstderr:\n{stderr}"
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn clone_string_is_deep_independent_and_leak_free() {
    let source = state_source(
        "StringHarness",
        "    state s: String = String::from(\"a\")\n\
             let r: String = s.replace(String::from(\"b\"))",
        "Text(text: \"x\")",
    );
    let (c, verified) = emit_source("string_harness", &source).expect("fixture must emit");
    let sid = id_for(&verified, MirTy::String);
    let harness = format!(
        "\n/* --- clone String harness (test only) --- */\n\
int main(void) {{\n\
    nx_str lit = {{ (const uint8_t *)\"hello\", 5u }};\n\
    nx_string src = nx_string_from_str(lit);\n\
    /* dst is write-only: poison it so any read would show up */\n\
    nx_string dst;\n\
    memset(&dst, 0xAB, sizeof dst);\n\
    nx_clone_{sid}(&src, &dst);\n\
    int deep = dst.ptr != src.ptr && dst.len == src.len && dst.cap == src.len\n\
        && memcmp(dst.ptr, src.ptr, src.len) == 0;\n\
    printf(\"deep=%d\\n\", deep);\n\
    dst.ptr[0] = 'J';\n\
    printf(\"src_after_dst_write=%.*s\\n\", (int)src.len, (const char *)src.ptr);\n\
    nx_drop_{sid}_void(&dst);\n\
    printf(\"src_after_dst_drop=%.*s\\n\", (int)src.len, (const char *)src.ptr);\n\
    nx_drop_{sid}_void(&src);\n\
\n\
    /* Empty String clones to NULL/0/0 without allocating. */\n\
    nx_string empty = nx_string_new();\n\
    nx_string empty_dst;\n\
    memset(&empty_dst, 0xAB, sizeof empty_dst);\n\
    nx_clone_{sid}(&empty, &empty_dst);\n\
    printf(\"empty=%d\\n\", empty_dst.ptr == NULL && empty_dst.len == 0 && empty_dst.cap == 0);\n\
    nx_drop_{sid}_void(&empty_dst);\n\
    nx_drop_{sid}_void(&empty);\n\
    printf(\"dropped-ok\\n\");\n\
    return 0;\n\
}}\n"
    );
    run_sanitized_harness(
        "string",
        &c,
        &harness,
        "deep=1\n\
         src_after_dst_write=hello\n\
         src_after_dst_drop=hello\n\
         empty=1\n\
         dropped-ok\n",
    );
}

#[test]
fn clone_vec_i32_and_vec_string_are_deep_and_leak_free() {
    let source = "\
use std::collections::Vec;
use ui::State;
pub component VecHarness() {
    state vi: Vec<I32> = Vec::new()
    state vs: Vec<String> = Vec::new()
    let r1: Vec<I32> = vi.replace(Vec::new())
    let r2: Vec<String> = vs.replace(Vec::new())
    view { Text(text: \"x\") }
}
";
    let (c, verified) = emit_source("vec_harness", source).expect("fixture must emit");
    let types = &verified.program().types;
    let i32_id = types.find_ty(&MirTy::I32).expect("I32 interned").0;
    let string_id = id_for(&verified, MirTy::String);
    let vi = id_for(&verified, MirTy::Vec(MirTyId(i32_id)));
    let vs = id_for(&verified, MirTy::Vec(MirTyId(string_id)));
    let harness = format!(
        "\n/* --- clone Vec harness (test only) --- */\n\
static void push_i32(nx_vec_{vi} *v, int32_t x) {{\n\
    nx_vec_raw raw = {{ v->ptr, v->len, v->cap }};\n\
    nx_vec_reserve_one(&raw, sizeof(int32_t));\n\
    v->ptr = (int32_t *)raw.ptr; v->cap = raw.cap;\n\
    v->ptr[v->len++] = x;\n\
}}\n\
static void push_string(nx_vec_{vs} *v, nx_string x) {{\n\
    nx_vec_raw raw = {{ v->ptr, v->len, v->cap }};\n\
    nx_vec_reserve_one(&raw, sizeof(nx_string));\n\
    v->ptr = (nx_string *)raw.ptr; v->cap = raw.cap;\n\
    v->ptr[v->len++] = x;\n\
}}\n\
int main(void) {{\n\
    nx_str ab = {{ (const uint8_t *)\"ab\", 2u }};\n\
    nx_str cd = {{ (const uint8_t *)\"cd\", 2u }};\n\
\n\
    nx_vec_{vi} vi = {{ NULL, 0, 0 }};\n\
    push_i32(&vi, 7); push_i32(&vi, 9); push_i32(&vi, 11);\n\
    nx_vec_{vi} vi_dst;\n\
    memset(&vi_dst, 0xAB, sizeof vi_dst);\n\
    nx_clone_{vi}(&vi, &vi_dst);\n\
    int vi_ok = vi_dst.ptr != vi.ptr && vi_dst.len == 3 && vi_dst.cap == 3\n\
        && vi_dst.ptr[0] == 7 && vi_dst.ptr[1] == 9 && vi_dst.ptr[2] == 11;\n\
    printf(\"vec_i32=%d\\n\", vi_ok);\n\
    vi_dst.ptr[0] = 100;\n\
    printf(\"vec_i32_src=%d,%zu\\n\", vi.ptr[0], vi.len);\n\
    nx_drop_{vi}_void(&vi_dst);\n\
    printf(\"vec_i32_src_after_dst_drop=%d,%d,%d\\n\", vi.ptr[0], vi.ptr[1], vi.ptr[2]);\n\
    nx_drop_{vi}_void(&vi);\n\
\n\
    nx_vec_{vs} vs = {{ NULL, 0, 0 }};\n\
    push_string(&vs, nx_string_from_str(ab));\n\
    push_string(&vs, nx_string_from_str(cd));\n\
    nx_vec_{vs} vs_dst;\n\
    memset(&vs_dst, 0xAB, sizeof vs_dst);\n\
    nx_clone_{vs}(&vs, &vs_dst);\n\
    int vs_ok = vs_dst.ptr != vs.ptr && vs_dst.len == 2\n\
        && vs_dst.ptr[0].ptr != vs.ptr[0].ptr && vs_dst.ptr[1].ptr != vs.ptr[1].ptr\n\
        && memcmp(vs_dst.ptr[0].ptr, \"ab\", 2) == 0 && memcmp(vs_dst.ptr[1].ptr, \"cd\", 2) == 0;\n\
    printf(\"vec_string=%d\\n\", vs_ok);\n\
    nx_drop_{vs}_void(&vs_dst);\n\
    printf(\"vec_string_src=%.*s%.*s\\n\", (int)vs.ptr[0].len, (const char *)vs.ptr[0].ptr,\n\
           (int)vs.ptr[1].len, (const char *)vs.ptr[1].ptr);\n\
    nx_drop_{vs}_void(&vs);\n\
\n\
    /* Empty Vec<String> clones to NULL/0/0. */\n\
    nx_vec_{vs} empty = {{ NULL, 0, 0 }};\n\
    nx_vec_{vs} empty_dst;\n\
    memset(&empty_dst, 0xAB, sizeof empty_dst);\n\
    nx_clone_{vs}(&empty, &empty_dst);\n\
    printf(\"empty_vec=%d\\n\", empty_dst.ptr == NULL && empty_dst.len == 0 && empty_dst.cap == 0);\n\
    nx_drop_{vs}_void(&empty_dst);\n\
    nx_drop_{vs}_void(&empty);\n\
    printf(\"dropped-ok\\n\");\n\
    return 0;\n\
}}\n"
    );
    run_sanitized_harness(
        "vec",
        &c,
        &harness,
        "vec_i32=1\n\
         vec_i32_src=7,3\n\
         vec_i32_src_after_dst_drop=7,9,11\n\
         vec_string=1\n\
         vec_string_src=abcd\n\
         empty_vec=1\n\
         dropped-ok\n",
    );
}

#[test]
fn clone_struct_with_string_and_nested_vec_are_deep_and_leak_free() {
    let source = "\
use std::collections::Vec;
use ui::State;
struct Payload { name: String, count: I32 }
struct Nested { items: Vec<String>, tag: I32 }
pub component StructHarness() {
    state p: Payload = Payload { name: String::from(\"p\"), count: 1 }
    state n: Nested = Nested { items: Vec::new(), tag: 2 }
    let rp: Payload = p.replace(Payload { name: String::from(\"q\"), count: 2 })
    let rn: Nested = n.replace(Nested { items: Vec::new(), tag: 3 })
    view { Text(text: \"x\") }
}
";
    let (c, verified) = emit_source("struct_harness", source).expect("fixture must emit");
    let payload = adt_id(&verified, "Payload");
    let nested = adt_id(&verified, "Nested");
    let payload_id = id_for(&verified, MirTy::Adt(payload));
    let nested_id = id_for(&verified, MirTy::Adt(nested));
    let string_id = id_for(&verified, MirTy::String);
    let vs = id_for(&verified, MirTy::Vec(MirTyId(string_id)));
    let payload_c = verified.program().types.adt(payload).c_name.clone();
    let nested_c = verified.program().types.adt(nested).c_name.clone();
    let harness = format!(
        "\n/* --- clone struct harness (test only) --- */\n\
static void push_string(nx_vec_{vs} *v, nx_string x) {{\n\
    nx_vec_raw raw = {{ v->ptr, v->len, v->cap }};\n\
    nx_vec_reserve_one(&raw, sizeof(nx_string));\n\
    v->ptr = (nx_string *)raw.ptr; v->cap = raw.cap;\n\
    v->ptr[v->len++] = x;\n\
}}\n\
int main(void) {{\n\
    nx_str lit = {{ (const uint8_t *)\"hello\", 5u }};\n\
\n\
    {payload_c} p;\n\
    p.f0 = nx_string_from_str(lit);\n\
    p.f1 = 3;\n\
    {payload_c} q;\n\
    memset(&q, 0xAB, sizeof q);\n\
    nx_clone_{payload_id}(&p, &q);\n\
    int payload_ok = q.f0.ptr != p.f0.ptr && q.f0.len == 5 && q.f1 == 3\n\
        && memcmp(q.f0.ptr, \"hello\", 5) == 0;\n\
    printf(\"payload=%d\\n\", payload_ok);\n\
    nx_drop_{payload_id}_void(&p);\n\
    printf(\"payload_clone_after_src_drop=%.*s\\n\", (int)q.f0.len, (const char *)q.f0.ptr);\n\
    nx_drop_{payload_id}_void(&q);\n\
\n\
    {nested_c} n;\n\
    memset(&n, 0, sizeof n);\n\
    push_string(&n.f0, nx_string_from_str(lit));\n\
    push_string(&n.f0, nx_string_from_str(lit));\n\
    n.f1 = 5;\n\
    {nested_c} m;\n\
    memset(&m, 0xAB, sizeof m);\n\
    nx_clone_{nested_id}(&n, &m);\n\
    int nested_ok = m.f0.ptr != n.f0.ptr && m.f0.len == 2 && m.f1 == 5\n\
        && m.f0.ptr[0].ptr != n.f0.ptr[0].ptr && m.f0.ptr[1].ptr != n.f0.ptr[1].ptr;\n\
    printf(\"nested=%d\\n\", nested_ok);\n\
    nx_drop_{nested_id}_void(&n);\n\
    printf(\"nested_clone_after_src_drop=%.*s%.*s\\n\", (int)m.f0.ptr[0].len,\n\
           (const char *)m.f0.ptr[0].ptr, (int)m.f0.ptr[1].len, (const char *)m.f0.ptr[1].ptr);\n\
    nx_drop_{nested_id}_void(&m);\n\
    printf(\"dropped-ok\\n\");\n\
    return 0;\n\
}}\n"
    );
    run_sanitized_harness(
        "struct",
        &c,
        &harness,
        "payload=1\n\
         payload_clone_after_src_drop=hello\n\
         nested=1\n\
         nested_clone_after_src_drop=hellohello\n\
         dropped-ok\n",
    );
}

// ---------------------------------------------------------------------------
// C. Copy passthrough
// ---------------------------------------------------------------------------

#[test]
fn copy_i32_state_ops_keep_raw_abi_and_get_read_unchanged() {
    let source = state_source(
        "I32Ops",
        "    state n: I32 = 1\n\
             let r: () = n.set(2)\n\
             let old: I32 = n.replace(5)\n\
             let g: I32 = n.get()",
        "Text(text: \"x\")",
    );
    let (c, _) = emit_source("i32_ops", &source).expect("Copy fixture must emit");
    // Match call-site indentation: the runtime header also declares these
    // functions, so a bare substring would match the prototypes too.
    assert!(
        c.contains("    nx_ui_state_write("),
        "Copy set stays on the raw write ABI"
    );
    assert!(
        c.contains("      nx_ui_state_read("),
        "Copy get/replace stay a bytewise read"
    );
    assert!(
        !c.contains("    nx_ui_state_write_drop("),
        "Copy payloads must not use the drop-aware write"
    );
    assert!(
        !c.contains("static void nx_clone_"),
        "Copy payloads must not emit clone glue"
    );
}

#[test]
fn get_clone_on_copy_payload_still_unsupported() {
    let source = state_source(
        "GetCloneCopy",
        "    state n: I32 = 1\n\
             let x: I32 = n.get_clone()",
        "Text(text: \"x\")",
    );
    let diagnostics = emit_source("get_clone_copy", &source)
        .err()
        .expect("State::get_clone must remain unwired");
    assert!(
        diagnostics
            .as_slice()
            .iter()
            .any(|d| d.code == nexa_codegen::E_UNSUPPORTED_PROFILE),
        "get_clone must keep the unsupported-profile diagnostic, got {:?}",
        diagnostics
            .as_slice()
            .iter()
            .map(|d| d.code.clone())
            .collect::<Vec<_>>()
    );
    assert!(
        diagnostics
            .as_slice()
            .iter()
            .any(|d| d.message.contains("State::get_clone")),
        "diagnostic must name State::get_clone"
    );
}

// ---------------------------------------------------------------------------
// D. Name collision
// ---------------------------------------------------------------------------

#[test]
fn distinct_vec_monomorphizations_get_distinct_clone_fns() {
    let source = "\
use std::collections::Vec;
use ui::State;
pub component TwoVecs() {
    state vi: Vec<I32> = Vec::new()
    state vs: Vec<String> = Vec::new()
    let r1: Vec<I32> = vi.replace(Vec::new())
    let r2: Vec<String> = vs.replace(Vec::new())
    view { Text(text: \"x\") }
}
";
    let (c, verified) = emit_source("two_vecs_clone", source).expect("fixture must emit");
    let i32_id = verified
        .program()
        .types
        .find_ty(&MirTy::I32)
        .expect("I32")
        .0;
    let string_id = id_for(&verified, MirTy::String);
    let vi = id_for(&verified, MirTy::Vec(MirTyId(i32_id)));
    let vs = id_for(&verified, MirTy::Vec(MirTyId(string_id)));
    assert_ne!(vi, vs, "Vec<I32> and Vec<String> are distinct types");
    assert_clone_emitted_once(&c, vi);
    assert_clone_emitted_once(&c, vs);
    assert!(
        clone_body(&c, vs).contains(&format!(
            "nx_clone_{string_id}(&(s->ptr[i]), &(d->ptr[i]));"
        )),
        "Vec<String> clone must clone each element"
    );
    assert!(
        !clone_body(&c, vi).contains("nx_clone_"),
        "Vec<I32> clone must not clone Copy elements"
    );
}

#[test]
fn distinct_struct_monomorphizations_with_same_field_names_get_distinct_clone_fns() {
    let source = "\
use std::collections::Vec;
use ui::State;
struct A { v: Vec<I32> }
struct B { v: Vec<String> }
pub component TwoStructs() {
    state a: A = A { v: Vec::new() }
    state b: B = B { v: Vec::new() }
    let ra: A = a.replace(A { v: Vec::new() })
    let rb: B = b.replace(B { v: Vec::new() })
    view { Text(text: \"x\") }
}
";
    let (c, verified) = emit_source("two_structs_clone", source).expect("fixture must emit");
    let a = adt_id(&verified, "A");
    let b = adt_id(&verified, "B");
    let a_id = id_for(&verified, MirTy::Adt(a));
    let b_id = id_for(&verified, MirTy::Adt(b));
    assert_ne!(
        a_id, b_id,
        "same field names, different types => distinct ids"
    );
    assert_clone_emitted_once(&c, a_id);
    assert_clone_emitted_once(&c, b_id);
    let i32_id = verified
        .program()
        .types
        .find_ty(&MirTy::I32)
        .expect("I32")
        .0;
    let string_id = id_for(&verified, MirTy::String);
    let vi = id_for(&verified, MirTy::Vec(MirTyId(i32_id)));
    let vs = id_for(&verified, MirTy::Vec(MirTyId(string_id)));
    // Each struct delegates its field to the clone fn of its own Vec type.
    assert!(
        clone_body(&c, a_id).contains(&format!("nx_clone_{vi}(&(s->f0), &(d->f0));")),
        "A must delegate to nx_clone_{vi} (Vec<I32>):\n{}",
        clone_body(&c, a_id)
    );
    assert!(
        clone_body(&c, b_id).contains(&format!("nx_clone_{vs}(&(s->f0), &(d->f0));")),
        "B must delegate to nx_clone_{vs} (Vec<String>):\n{}",
        clone_body(&c, b_id)
    );
    assert!(
        !clone_body(&c, a_id).contains(&format!("nx_clone_{vs}(")),
        "A must not reference B's Vec clone"
    );
}

// ---------------------------------------------------------------------------
// E. Regression: get_clone on a non-Copy payload stays unwired
// ---------------------------------------------------------------------------

#[test]
fn get_clone_on_non_copy_payload_still_unsupported() {
    let source = state_source(
        "GetCloneString",
        "    state s: String = String::from(\"a\")\n\
             let x: String = s.get_clone()",
        "Text(text: \"x\")",
    );
    let diagnostics = emit_source("get_clone_string", &source)
        .err()
        .expect("State::get_clone on String must remain unwired");
    assert!(
        diagnostics
            .as_slice()
            .iter()
            .any(|d| d.code == nexa_codegen::E_UNSUPPORTED_PROFILE),
        "non-Copy get_clone must keep E0801 (not wired; not E0920)"
    );
}
