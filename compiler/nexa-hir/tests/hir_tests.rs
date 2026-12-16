use std::fs;
use std::path::PathBuf;

use nexa_ast::Surface;
use nexa_hir::verify::E_HIR_VERIFY;
use nexa_hir::{
    HirCrate, HirExprKind, HirLocalId, HirTy, dump_crate_canonical, lower_to_hir, verify_hir,
};
use nexa_parser::parse;
use nexa_sema::analyze_full;
use nexa_sema::model::SourceUnit;
use nexa_source::SourceMap;

fn lower_str(src: &str, surface: Surface) -> HirCrate {
    let mut sources = SourceMap::new();
    let file = sources.add_file("test.nx", src);
    let parsed = parse(file, src, surface);
    assert!(
        !parsed.diagnostics.has_errors(),
        "parse failed: {:?}",
        parsed.diagnostics
    );
    let analysis = analyze_full(
        vec![SourceUnit {
            file,
            module_path: Vec::new(),
            program: parsed.program,
        }],
        &mut sources,
        surface,
    );
    assert!(
        !analysis.diagnostics.has_errors(),
        "sema failed: {:?}",
        analysis.diagnostics
    );
    let (hir, diags) = lower_to_hir(&analysis);
    assert!(!diags.has_errors(), "hir lower failed: {:?}", diags);
    let v = verify_hir(&hir);
    assert!(!v.has_errors(), "hir verify failed: {:?}", v);
    hir
}

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

#[test]
fn compact_and_pro_hello_produce_identical_canonical_hir() {
    let root = repo_root();
    let compact = fs::read_to_string(root.join("examples/language/hello_compact.nx")).unwrap();
    let pro = fs::read_to_string(root.join("examples/language/hello_pro.nx")).unwrap();
    let hc = lower_str(&compact, Surface::Compact);
    let hp = lower_str(&pro, Surface::Pro);
    assert_eq!(dump_crate_canonical(&hc), dump_crate_canonical(&hp));
}

#[test]
fn expr_body_and_block_body_canonical_equivalence() {
    let a = lower_str("fn add(x: I32, y: I32) -> I32 = x + y", Surface::Compact);
    let b = lower_str(
        "fn add(borrow x: I32, borrow y: I32) -> I32 { return x + y; }",
        Surface::Pro,
    );
    let c = lower_str(
        "fn add(borrow x: I32, y: I32) -> I32 { x + y; }",
        Surface::Mixed,
    );
    assert_eq!(dump_crate_canonical(&a), dump_crate_canonical(&b));
    assert_eq!(dump_crate_canonical(&a), dump_crate_canonical(&c));
}

#[test]
fn struct_shorthand_and_explicit_field_canonical_equivalence() {
    let a = lower_str(
        "struct P { x: I32, y: I32 }\nfn mk(x: I32, y: I32) -> P = P { x, y }",
        Surface::Compact,
    );
    let b = lower_str(
        "struct P { x: I32, y: I32 }\nfn mk(borrow x: I32, borrow y: I32) -> P { P { x: x, y: y } }",
        Surface::Pro,
    );
    assert_eq!(dump_crate_canonical(&a), dump_crate_canonical(&b));
}

#[test]
fn postfix_try_desugars_to_match_and_return() {
    let src = "\
enum E { Fail }
fn inner() -> Result<I32, E> = Ok(1)
fn outer() -> Result<I32, E> {
    let v = inner()?
    Ok(v + 1)
}";
    let hir = lower_str(src, Surface::Compact);
    let dump = dump_crate_canonical(&hir);
    assert!(dump.contains("match"), "expected desugared match:\n{dump}");
    assert!(dump.contains("return"), "expected early return:\n{dump}");
}

#[test]
fn verifier_rejects_error_type_and_bad_local() {
    let mut hir = lower_str("fn f(x: I32) -> I32 = x", Surface::Compact);
    let err_ty = hir.types.intern(HirTy::Error);
    let hfn = hir.functions.values_mut().next().unwrap();
    hfn.body.ty = err_ty;
    let diags = verify_hir(&hir);
    assert!(
        diags.as_slice().iter().any(|d| d.code == E_HIR_VERIFY),
        "expected {E_HIR_VERIFY}, got {:?}",
        diags
    );

    let mut hir2 = lower_str("fn f(x: I32) -> I32 = x", Surface::Compact);
    let hfn2 = hir2.functions.values_mut().next().unwrap();
    hfn2.body.kind = HirExprKind::Local(HirLocalId(999));
    let diags2 = verify_hir(&hir2);
    assert!(
        diags2.as_slice().iter().any(|d| d.code == E_HIR_VERIFY),
        "expected {E_HIR_VERIFY}, got {:?}",
        diags2
    );

    let mut hir3 = lower_str("fn f(x: I32) -> I32 = x", Surface::Compact);
    let hfn3 = hir3.functions.values_mut().next().unwrap();
    hfn3.body.kind = HirExprKind::Error;
    let diags3 = verify_hir(&hir3);
    assert!(
        diags3.as_slice().iter().any(|d| d.code == E_HIR_VERIFY),
        "expected {E_HIR_VERIFY}, got {:?}",
        diags3
    );
}
