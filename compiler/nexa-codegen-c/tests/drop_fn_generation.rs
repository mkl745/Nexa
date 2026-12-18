//! Phase 09 9B.1e-impl-a — per-type erased drop function generation tests.
//!
//! These tests cover the `static void nx_drop_<id>_void(void *v)` adapter that
//! `DROP_GLUE_DESIGN.md` Q4 requires for a state slot's `void (*)(void *)`
//! drop callback. No test runs a non-Copy `State::set`; it remains rejected by
//! the existing `E0920` Copy guard.

use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use nexa_ast::Surface;
use nexa_codegen::{
    ArtifactKind, BuildProfile, CodegenOptions, E_CODEGEN, OverflowMode, RuntimeProfile,
    discover_toolchain,
};
use nexa_codegen_c::emit_c11;
use nexa_diag::Stage;
use nexa_hir::{lower_to_hir, verify_hir};
use nexa_mir::{MirTy, OptLevel, VerifiedMir, compile_hir_to_verified_mir};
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
        "nexa_dropfn_{tag}_{}_{sequence}.o",
        std::process::id()
    ));
    let mut sources = SourceMap::new();
    let file = sources.add_file(
        PathBuf::from(format!("drop_fn_generation_{tag}.nx")),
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
        .expect("MIR verification failed for drop fn fixture");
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

/// Resolves the interned `MirTyId` for a MIR type and returns the adapter name
/// `nx_drop_<id>_void` the generator must have emitted for it.
fn adapter_for(verified: &VerifiedMir, ty: MirTy) -> (u32, String) {
    let types = &verified.program().types;
    let id = types
        .find_ty(&ty)
        .unwrap_or_else(|| panic!("type {ty:?} must be interned in the MIR arena"));
    (id.0, format!("nx_drop_{}_void", id.0))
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

fn declaration(name: &str) -> String {
    format!("static void {name}(void *v);")
}

fn definition(name: &str) -> String {
    format!("static void {name}(void *v) {{")
}

fn assert_emitted_once(c: &str, name: &str) {
    assert_eq!(
        c.matches(&declaration(name)).count(),
        1,
        "expected exactly one forward declaration of {name}:\n{c}"
    );
    assert_eq!(
        c.matches(&definition(name)).count(),
        1,
        "expected exactly one definition of {name}:\n{c}"
    );
}

// ---------------------------------------------------------------------------
// A. Drop fn emission tests
// ---------------------------------------------------------------------------

#[test]
fn state_string_payload_emits_drop_adapter() {
    let source = state_source(
        "StringPayload",
        "    state title: String = String::from(\"a\")\n\
             let old: String = title.replace(String::from(\"bb\"))",
        "Text(text: \"x\")",
    );
    let (c, verified) = emit_source("string_payload", &source).expect("fixture must emit");
    let (id, name) = adapter_for(&verified, MirTy::String);
    assert!(verified.program().types.needs_drop(nexa_mir::MirTyId(id)));
    assert_emitted_once(&c, &name);
    assert!(
        c.contains(&format!("nx_drop_{id}((nx_string *)v);")),
        "adapter must delegate to the typed helper:\n{c}"
    );
}

#[test]
fn state_vec_i32_payload_emits_drop_adapter() {
    let source = state_source(
        "VecI32Payload",
        "    state values: Vec<I32> = Vec::new()\n\
             let old: Vec<I32> = values.replace(Vec::new())",
        "Text(text: \"x\")",
    );
    let (c, verified) = emit_source("vec_i32_payload", &source).expect("fixture must emit");
    let types = &verified.program().types;
    let i32_id = types.find_ty(&MirTy::I32).expect("I32 interned");
    let (id, name) = adapter_for(&verified, MirTy::Vec(i32_id));
    assert!(types.needs_drop(nexa_mir::MirTyId(id)));
    assert_emitted_once(&c, &name);
    // The element type is Copy, so no adapter is generated for it.
    let i32_adapter = format!("nx_drop_{}_void", i32_id.0);
    assert!(
        !c.contains(&definition(&i32_adapter)),
        "Copy element type must not get a drop adapter:\n{c}"
    );
}

#[test]
fn state_struct_payload_emits_drop_adapter() {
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
    let types = &verified.program().types;
    let aid = types
        .adts
        .iter()
        .find(|adt| adt.display_name == "Payload")
        .map(|adt| adt.id)
        .expect("Payload ADT must exist");
    let (id, name) = adapter_for(&verified, MirTy::Adt(aid));
    assert!(types.needs_drop(nexa_mir::MirTyId(id)));
    assert_emitted_once(&c, &name);
    // The struct's owned String field also has its own adapter.
    let (str_id, str_name) = adapter_for(&verified, MirTy::String);
    assert_emitted_once(&c, &str_name);
    assert!(
        c.contains(&format!("nx_drop_{}(&p->f0);", str_id)),
        "struct drop helper must drop its owned String field:\n{c}"
    );
}

#[test]
fn copy_i32_payload_emits_no_drop_adapter() {
    let source = state_source(
        "I32Payload",
        "    state n: I32 = 1\n\
             let r: () = n.set(2)",
        "Text(text: \"x\")",
    );
    let (c, verified) = emit_source("i32_payload", &source).expect("fixture must emit");
    let types = &verified.program().types;
    let i32_id = types.find_ty(&MirTy::I32).expect("I32 interned");
    assert!(!types.needs_drop(i32_id));
    let i32_adapter = format!("nx_drop_{}_void", i32_id.0);
    assert!(
        !c.contains(&definition(&i32_adapter)),
        "Copy I32 payload must not get a drop adapter:\n{c}"
    );
    // No drop-bearing type exists in this program, so no adapter is emitted at
    // all.
    assert_eq!(
        c.matches("_void(void *v)").count(),
        0,
        "Copy-only program must emit no drop adapters:\n{c}"
    );
}

#[test]
fn duplicate_state_string_uses_emit_adapter_once() {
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
    let (c, verified) = emit_source("duplicate_string", source).expect("fixture must emit");
    let (_, name) = adapter_for(&verified, MirTy::String);
    assert_emitted_once(&c, &name);
}

#[test]
fn every_needs_drop_monomorphization_gets_exactly_one_adapter() {
    let source = "\
use std::collections::Vec;
use ui::State;
struct Payload { name: String, count: I32 }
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
    view { Text(text: \"x\") }
}
";
    let (c, verified) = emit_source("mixed", source).expect("fixture must emit");
    let types = &verified.program().types;
    let mut expected = 0usize;
    for i in 0..types.len() {
        let tid = nexa_mir::MirTyId(i as u32);
        let name = format!("nx_drop_{}_void", i);
        if types.needs_drop(tid) {
            expected += 1;
            assert_emitted_once(&c, &name);
        } else {
            assert!(
                !c.contains(&definition(&name)),
                "type {i} does not need drop but got an adapter:\n{c}"
            );
        }
    }
    assert!(
        expected >= 4,
        "fixture should contain multiple drop-bearing monomorphizations, got {expected}"
    );
    assert_eq!(
        c.matches("_void(void *v) {").count(),
        expected,
        "adapter definition count must equal the needs_drop type count:\n{c}"
    );
}

// ---------------------------------------------------------------------------
// D. Drop fn name collision
// ---------------------------------------------------------------------------

#[test]
fn distinct_vec_monomorphizations_get_distinct_adapter_names() {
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
    let (c, verified) = emit_source("two_vecs", source).expect("fixture must emit");
    let types = &verified.program().types;
    let i32_id = types.find_ty(&MirTy::I32).expect("I32 interned");
    let string_id = types.find_ty(&MirTy::String).expect("String interned");
    let (vi_id, vi_name) = adapter_for(&verified, MirTy::Vec(i32_id));
    let (vs_id, vs_name) = adapter_for(&verified, MirTy::Vec(string_id));
    assert_ne!(vi_id, vs_id, "Vec<I32> and Vec<String> are distinct types");
    assert_ne!(
        vi_name, vs_name,
        "distinct monomorphizations must get distinct adapter names"
    );
    assert_emitted_once(&c, &vi_name);
    assert_emitted_once(&c, &vs_name);
    // Vec<String> must drop its elements; Vec<I32> must not.
    assert!(
        c.contains(&format!(
            "for (size_t i = 0; i < p->len; i++) {{\n        nx_drop_{}(&p->ptr[i]);",
            string_id.0
        )),
        "Vec<String> helper must drop its elements:\n{c}"
    );
    assert!(
        !c.contains(&format!("nx_drop_{}(&p->ptr[i]);", i32_id.0)),
        "Vec<I32> helper must not drop Copy elements:\n{c}"
    );
}

// ---------------------------------------------------------------------------
// C. Regression: non-Copy `set` remains E0920 (still Copy-guarded)
// ---------------------------------------------------------------------------

#[test]
fn non_copy_set_remains_rejected_after_drop_fn_generation() {
    let source = state_source(
        "BadSet",
        "    state value: String = String::from(\"a\")\n\
             let result: () = value.set(String::from(\"b\"))",
        "Text(text: \"x\")",
    );
    let diagnostics = emit_source("non_copy_set", &source)
        .expect_err("non-Copy set must remain rejected by the Copy guard");
    assert_eq!(diagnostics.as_slice().len(), 1, "{diagnostics:?}");
    let diagnostic = &diagnostics.as_slice()[0];
    assert_eq!(diagnostic.code, E_CODEGEN);
    assert_eq!(diagnostic.stage, Stage::Codegen);
    assert_eq!(
        diagnostic.message,
        "State<T>::set requires a Copy payload; T = String is not Copy"
    );
}

// ---------------------------------------------------------------------------
// B. Drop fn correctness (C-level harness, ASan + LSan)
// ---------------------------------------------------------------------------

#[test]
fn drop_adapters_free_string_vec_struct_and_are_leak_free() {
    let source = "\
use std::collections::Vec;
use ui::State;
struct Payload { name: String, count: I32 }
pub component DropHarness() {
    state s: String = String::from(\"a\")
    state vi: Vec<I32> = Vec::new()
    state vs: Vec<String> = Vec::new()
    state p: Payload = Payload { name: String::from(\"p\"), count: 1 }
    let r1: String = s.replace(String::from(\"b\"))
    let r2: Vec<I32> = vi.replace(Vec::new())
    let r3: Vec<String> = vs.replace(Vec::new())
    let r4: Payload = p.replace(Payload { name: String::from(\"q\"), count: 2 })
    view { Text(text: \"x\") }
}
";
    let (mut c, verified) = emit_source("drop_correctness", source).expect("fixture must emit");
    let types = &verified.program().types;
    let i32_id = types.find_ty(&MirTy::I32).expect("I32 interned");
    let string_id = types.find_ty(&MirTy::String).expect("String interned");
    let vi_id = types
        .find_ty(&MirTy::Vec(i32_id))
        .expect("Vec<I32> interned");
    let vs_id = types
        .find_ty(&MirTy::Vec(string_id))
        .expect("Vec<String> interned");
    let payload_aid = types
        .adts
        .iter()
        .find(|adt| adt.display_name == "Payload")
        .map(|adt| adt.id)
        .expect("Payload ADT must exist");
    let payload_id = types
        .find_ty(&MirTy::Adt(payload_aid))
        .expect("Payload MirTy interned");
    let payload_c_name = types.adt(payload_aid).c_name.clone();

    let harness = format!(
        "\n/* --- drop adapter C harness (test only) --- */\n\
int main(void) {{\n\
    nx_str lit = {{ (const uint8_t *)\"hello\", 5u }};\n\
\n\
    /* String: heap buffer freed, helper zeroes the struct */\n\
    nx_string s = nx_string_from_str(lit);\n\
    nx_drop_{string}_void(&s);\n\
    printf(\"string=%d,%zu\\n\", s.ptr == NULL ? 1 : 0, s.len);\n\
\n\
    /* Vec<I32>: buffer freed, helper zeroes ptr/len/cap */\n\
    nx_vec_{vi} vi = {{ NULL, 0, 0 }};\n\
    {{\n\
        nx_vec_raw raw = {{ vi.ptr, vi.len, vi.cap }};\n\
        nx_vec_reserve_one(&raw, sizeof(int32_t));\n\
        vi.ptr = (int32_t *)raw.ptr; vi.cap = raw.cap;\n\
        vi.ptr[vi.len++] = 7;\n\
        vi.ptr[vi.len++] = 9;\n\
    }}\n\
    nx_drop_{vi}_void(&vi);\n\
    printf(\"vec_i32=%d,%zu,%zu\\n\", vi.ptr == NULL ? 1 : 0, vi.len, vi.cap);\n\
\n\
    /* Vec<String>: elements dropped then buffer freed */\n\
    nx_vec_{vs} vs = {{ NULL, 0, 0 }};\n\
    {{\n\
        nx_vec_raw raw = {{ vs.ptr, vs.len, vs.cap }};\n\
        nx_vec_reserve_one(&raw, sizeof(nx_string));\n\
        vs.ptr = (nx_string *)raw.ptr; vs.cap = raw.cap;\n\
        vs.ptr[vs.len++] = nx_string_from_str(lit);\n\
        vs.ptr[vs.len++] = nx_string_from_str(lit);\n\
    }}\n\
    nx_drop_{vs}_void(&vs);\n\
    printf(\"vec_string=%d,%zu\\n\", vs.ptr == NULL ? 1 : 0, vs.len);\n\
\n\
    /* Struct with an owned String field */\n\
    {payload_c} p;\n\
    p.f0 = nx_string_from_str(lit);\n\
    p.f1 = 3;\n\
    nx_drop_{payload}_void(&p);\n\
    printf(\"payload=%d\\n\", p.f0.ptr == NULL ? 1 : 0);\n\
\n\
    /* NULL is accepted without dereference */\n\
    nx_drop_{string}_void(NULL);\n\
    nx_drop_{vi}_void(NULL);\n\
    nx_drop_{vs}_void(NULL);\n\
    nx_drop_{payload}_void(NULL);\n\
\n\
    printf(\"dropped-ok\\n\");\n\
    return 0;\n\
}}\n",
        string = string_id.0,
        vi = vi_id.0,
        vs = vs_id.0,
        payload = payload_id.0,
        payload_c = payload_c_name,
    );
    c.push_str(&harness);

    let sequence = SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "nexa_dropfn_harness_{}_{sequence}",
        std::process::id()
    ));
    fs::create_dir_all(&dir).unwrap();
    let c_path = dir.join("drop_harness.c");
    fs::write(&c_path, &c).unwrap();
    let bin = dir.join("drop_harness");
    let toolchain = discover_toolchain(None, &nexa_codegen::TargetSpec::host()).unwrap();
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
        ])
        .arg(&c_path)
        .arg("-o")
        .arg(&bin)
        .arg("-lm")
        .output()
        .expect("failed to spawn sanitized C compiler");
    assert!(
        compiled.status.success(),
        "drop harness build failed:\n{}",
        String::from_utf8_lossy(&compiled.stderr)
    );
    let run = Command::new(&bin)
        // Leak checking stays ON: this harness never touches the UI arena, so
        // every allocation it makes must be released by the drop adapters.
        .env("ASAN_OPTIONS", "detect_leaks=1:halt_on_error=1")
        .env("UBSAN_OPTIONS", "halt_on_error=1:print_stacktrace=1")
        .output()
        .expect("failed to run sanitized drop harness");
    let stdout = String::from_utf8_lossy(&run.stdout);
    let stderr = String::from_utf8_lossy(&run.stderr);
    assert!(
        run.status.success(),
        "sanitized drop harness failed (leak or memory error):\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    assert_eq!(
        stdout,
        "string=1,0\n\
         vec_i32=1,0,0\n\
         vec_string=1,0\n\
         payload=1\n\
         dropped-ok\n",
        "unexpected drop harness output:\nstderr:\n{stderr}"
    );
    let _ = fs::remove_dir_all(&dir);
}

// ---------------------------------------------------------------------------
// Step 0 §4.6 — incoming-move proof at the MIR boundary (design Q5)
// ---------------------------------------------------------------------------

/// Returns `(uses_set_operand_is_move, source_locals_dropped)` for the first
/// `UiStateSet` terminator found in `verified`.
fn inspect_state_set(verified: &VerifiedMir, source_local_names: &[&str]) -> (bool, Vec<String>) {
    let program = verified.program();
    for f in &program.functions {
        let names: Vec<Option<&str>> = f.locals.iter().map(|l| l.name.as_deref()).collect();
        let mut result: Option<(bool, Vec<String>)> = None;
        for bb in &f.blocks {
            if let Some(term) = &bb.terminator
                && let nexa_mir::TerminatorKind::Call {
                    func: nexa_mir::Callee::Runtime(nexa_mir::RuntimeOp::UiStateSet),
                    args,
                    ..
                } = &term.kind
            {
                let is_move = matches!(args.get(1), Some(nexa_mir::Operand::Move(_)));
                let mut dropped = Vec::new();
                for b in &f.blocks {
                    for stmt in &b.statements {
                        if let nexa_mir::StatementKind::Drop(place) = &stmt.kind
                            && let Some(name) = names.get(place.local.0 as usize).copied().flatten()
                            && source_local_names.contains(&name)
                        {
                            dropped.push(name.to_string());
                        }
                    }
                }
                result = Some((is_move, dropped));
                break;
            }
        }
        if let Some(r) = result {
            return r;
        }
    }
    panic!("no UiStateSet terminator found");
}

#[test]
fn non_copy_set_operand_moves_local_and_suppresses_source_drop() {
    // The `set` path is still rejected by codegen (E0920), so this test stops
    // at MIR: it proves the value operand is a `Move` of the incoming source
    // local and that the source local is not dropped at lexical exit, which is
    // the "incoming move" precondition recorded in the report §4.6.
    let source = "\
use ui::State;
pub component MoveProbe() {
    state title: String = String::from(\"a\")
    let incoming: String = String::from(\"bb\")
    let r: () = title.set(incoming)
    view { Text(text: \"x\") }
}
";
    let compiled = compile_source("move_probe", source);
    let (is_move, dropped) = inspect_state_set(&compiled.verified, &["incoming"]);
    assert!(
        is_move,
        "UiStateSet value operand must be a Move for an owned incoming local"
    );
    assert!(
        dropped.is_empty(),
        "incoming moved local must not be dropped at lexical exit, got {dropped:?}"
    );
}
