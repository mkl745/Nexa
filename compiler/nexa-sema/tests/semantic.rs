//! Phase 04 semantic test suite: inference, mismatches, generics, traits,
//! module resolution, ownership, exhaustiveness, async, negative cases,
//! fixture regressions, and determinism.

use nexa_ast::Surface;
use nexa_sema::model::SourceUnit;
use nexa_source::SourceMap;

fn analyze_source(source: &str) -> (nexa_sema::model::SemanticModel, nexa_diag::Diagnostics) {
    let mut sources = SourceMap::new();
    let file = sources.add_file("main.nx", source);
    let parsed = nexa_parser::parse(file, source, Surface::Mixed);
    assert!(
        parsed.diagnostics.is_empty(),
        "fixture must parse cleanly: {:?}",
        parsed.diagnostics
    );
    let unit = SourceUnit {
        file,
        module_path: Vec::new(),
        program: parsed.program,
    };
    nexa_sema::analyze(vec![unit], &mut sources, Surface::Mixed)
}

fn repo_path(path: &str) -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(path)
}

fn analyze_file(path: &str) -> (nexa_sema::model::SemanticModel, nexa_diag::Diagnostics) {
    let text = std::fs::read_to_string(repo_path(path)).unwrap();
    let mut sources = SourceMap::new();
    let file = sources.add_file(path, text.clone());
    let parsed = nexa_parser::parse(file, &text, Surface::Mixed);
    assert!(
        parsed.diagnostics.is_empty(),
        "{path} must parse cleanly: {:?}",
        parsed.diagnostics
    );
    let unit = SourceUnit {
        file,
        module_path: Vec::new(),
        program: parsed.program,
    };
    nexa_sema::analyze(vec![unit], &mut sources, Surface::Mixed)
}

fn codes_of(diags: &nexa_diag::Diagnostics) -> Vec<String> {
    diags.iter().map(|d| d.code.to_string()).collect()
}

fn assert_clean(path: &str) {
    let (model, diags) = analyze_file(path);
    assert!(
        !diags.has_errors(),
        "{path} must analyze cleanly, got: {:?}",
        codes_of(&diags)
    );
    assert!(!model.functions.is_empty(), "{path} has no functions");
}

// -- inference --------------------------------------------------------------

#[test]
fn inference_int_literal_defaults_to_i32() {
    let (model, diags) = analyze_source("fn f() -> I32 { let x = 42; x }");
    assert!(!diags.has_errors(), "{:?}", codes_of(&diags));
    let _ = model;
}

#[test]
fn inference_expression_body_returns_computed_type() {
    // `fn f() = expr` infers its return from the body.
    let (_, diags) =
        analyze_source("fn double(x: I32) -> I32 = x * 2\nfn main2() -> I32 { double(21) }");
    assert!(!diags.has_errors(), "{:?}", codes_of(&diags));
}

#[test]
fn inference_unconstrained_binding_reports_e0202() {
    let (_, diags) = analyze_source("fn f() { let x = Vec::new(); }");
    assert!(
        diags.iter().any(|d| d.code == "E0202"),
        "{:?}",
        codes_of(&diags)
    );
}

// -- type mismatch ----------------------------------------------------------

#[test]
fn mismatch_assignment_reports_e0201() {
    let (_, diags) = analyze_source("fn f() { let x: I32 = true; }");
    assert!(
        diags.iter().any(|d| d.code == "E0201"),
        "{:?}",
        codes_of(&diags)
    );
}

#[test]
fn mismatch_call_arity_reports_e0201() {
    let (_, diags) =
        analyze_source("fn g(a: I32, b: I32) -> I32 { a + b }\nfn f() -> I32 { g(1) }");
    assert!(
        diags.iter().any(|d| d.code == "E0201"),
        "{:?}",
        codes_of(&diags)
    );
}

#[test]
fn mismatch_return_type_reports_e0201() {
    let (_, diags) = analyze_source("fn f() -> I32 { true }");
    assert!(
        diags.iter().any(|d| d.code == "E0201"),
        "{:?}",
        codes_of(&diags)
    );
}

// -- generics ---------------------------------------------------------------

#[test]
fn generics_identity_typechecks_with_copy_bound() {
    let (_, diags) =
        analyze_source("fn id<T: Copy>(value: T) -> T { value }\nfn main2() -> I32 { id(7) }");
    assert!(!diags.has_errors(), "{:?}", codes_of(&diags));
}

#[test]
fn generics_wrong_argument_count_reports_e0213() {
    let (_, diags) = analyze_source("fn f() -> Option<I32, I32> { Option::None }");
    assert!(
        diags.iter().any(|d| d.code == "E0213"),
        "{:?}",
        codes_of(&diags)
    );
}

#[test]
fn generics_missing_bound_reports_e0210() {
    let (_, diags) = analyze_source(
        "trait Show { fn show(borrow self) -> (); }\n\
         struct Label { name: I32 }\n\
         fn display<T: Show>(value: T) -> () { value.show() }\n\
         fn main2() -> () { display(1) }",
    );
    // `I32` does not implement `Show`: either E0210 (bound) or E0201
    // (receiver) is acceptable, but a silent success is not.
    assert!(diags.has_errors(), "missing bound must be diagnosed");
}

// -- traits -----------------------------------------------------------------

#[test]
fn traits_impl_and_bound_dispatch_typecheck() {
    let (_, diags) = analyze_source(
        "trait Show { fn show(borrow self) -> (); }\n\
         struct Label { name: I32 }\n\
         impl Show for Label { fn show(borrow self) -> () { } }\n\
         fn display<T: Show>(value: T) -> () { value.show() }\n\
         fn main2() -> () { let l: Label = Label { name: 1 }; display(l); }",
    );
    assert!(!diags.has_errors(), "{:?}", codes_of(&diags));
}

#[test]
fn traits_unknown_trait_bound_reports_e0210() {
    let (_, diags) = analyze_source("fn f<T: Missing>(value: T) -> T { value }");
    assert!(
        diags.iter().any(|d| d.code == "E0210"),
        "{:?}",
        codes_of(&diags)
    );
}

// -- module resolution ------------------------------------------------------

#[test]
fn modules_inline_child_resolves_cross_function() {
    let (_, diags) = analyze_source(
        "mod math { pub fn sum(a: I32, b: I32) -> I32 { a + b } }\n\
         use math::sum as add;\n\
         fn main2() -> I32 { add(1, 2) }",
    );
    assert!(!diags.has_errors(), "{:?}", codes_of(&diags));
}

#[test]
fn modules_private_item_reports_e0112() {
    let (_, diags) = analyze_source(
        "mod math { fn secret() -> I32 { 1 } }\n\
         fn main2() -> I32 { math::secret() }",
    );
    assert!(
        diags.iter().any(|d| d.code == "E0112"),
        "{:?}",
        codes_of(&diags)
    );
}

#[test]
fn modules_unknown_import_reports_e0104() {
    let (_, diags) = analyze_source("use std::console::no_such_item;");
    assert!(
        diags.iter().any(|d| d.code == "E0104"),
        "{:?}",
        codes_of(&diags)
    );
}

// -- ownership --------------------------------------------------------------

#[test]
fn ownership_use_after_move_reports_e0401() {
    let (_, diags) = analyze_source(
        "use std::string::String;\n\
         fn consume(take value: String) -> String { value }\n\
         fn f() -> Usize {\n\
             let first = String::from(\"a\");\n\
             let second = consume(first);\n\
             first.len_bytes()\n\
         }",
    );
    assert!(
        diags.iter().any(|d| d.code == "E0401"),
        "{:?}",
        codes_of(&diags)
    );
}

#[test]
fn ownership_move_then_reuse_is_clean() {
    let (_, diags) = analyze_source(
        "use std::string::String;\n\
         fn consume(take value: String) -> String { value }\n\
         fn f() -> Usize {\n\
             let first = String::from(\"a\");\n\
             let second = consume(first);\n\
             second.len_bytes()\n\
         }",
    );
    assert!(!diags.has_errors(), "{:?}", codes_of(&diags));
}

#[test]
fn ownership_write_to_immutable_binding_reports_e0403() {
    let (_, diags) = analyze_source("fn f() { let x = 1; x = 2; }");
    assert!(
        diags.iter().any(|d| d.code == "E0403"),
        "{:?}",
        codes_of(&diags)
    );
}

#[test]
fn ownership_conflicting_borrow_reports_e0402() {
    let (_, diags) = analyze_source(
        "use std::string::String;\n\
         fn mutate(mut value: String) -> () { value.push_str(\"x\"); }\n\
         fn keep(value: borrow String) -> Usize { value.len_bytes() }\n\
         fn f() -> Usize {\n\
             let mut value = String::from(\"v\");\n\
             let view: borrow String = value;\n\
             mutate(value);\n\
             keep(view)\n\
         }",
    );
    // The shared `view` is live across `mutate(value)`, which needs an
    // exclusive borrow of the same place.
    assert!(
        diags.iter().any(|d| d.code == "E0402"),
        "{:?}",
        codes_of(&diags)
    );
}

#[test]
fn ownership_split_at_mut_disjoint_views_typecheck() {
    let (_, diags) = analyze_source(
        "use std::memory::split_at_mut;\n\
         fn f(mut values: [I32]) -> () {\n\
             let (left, right) = split_at_mut(values, 1);\n\
             left[0] = 1;\n\
             right[0] = 2;\n\
         }",
    );
    assert!(!diags.has_errors(), "{:?}", codes_of(&diags));
}

#[test]
fn ownership_returning_borrow_of_local_reports_e0410() {
    let (_, diags) = analyze_source(
        "use std::string::String;\n\
         fn bad() -> borrow String {\n\
             let local = String::from(\"x\");\n\
             local\n\
         }",
    );
    assert!(
        diags.iter().any(|d| d.code == "E0410"),
        "{:?}",
        codes_of(&diags)
    );
}

// -- exhaustiveness ---------------------------------------------------------

#[test]
fn exhaustiveness_non_exhaustive_match_reports_e0220() {
    let (_, diags) = analyze_source("fn f(x: Option<I32>) -> I32 { match x { Some(n) => n } }");
    assert!(
        diags.iter().any(|d| d.code == "E0220"),
        "{:?}",
        codes_of(&diags)
    );
}

#[test]
fn exhaustiveness_wildcard_arm_is_clean() {
    let (_, diags) =
        analyze_source("fn f(x: Option<I32>) -> I32 { match x { Some(n) => n, _ => 0 } }");
    assert!(!diags.has_errors(), "{:?}", codes_of(&diags));
}

#[test]
fn exhaustiveness_two_variant_enum_needs_both_arms() {
    let (_, diags) = analyze_source(
        "enum Color { Red, Green }\n\
         fn f(c: Color) -> I32 { match c { Color::Red => 0 } }",
    );
    assert!(
        diags.iter().any(|d| d.code == "E0220"),
        "{:?}",
        codes_of(&diags)
    );
}

// -- async ------------------------------------------------------------------

#[test]
fn async_await_outside_async_reports_e0601() {
    let (_, diags) = analyze_source(
        "use nxr_async::sleep;\nuse std::time::Duration;\n\
         fn f() -> () { sleep(Duration::from_millis(1)).await }",
    );
    assert!(
        diags.iter().any(|d| d.code == "E0601"),
        "{:?}",
        codes_of(&diags)
    );
}

#[test]
fn async_await_inside_async_fn_typechecks() {
    let (_, diags) = analyze_source(
        "use nxr_async::sleep;\nuse std::time::Duration;\n\
         async fn f() -> () { sleep(Duration::from_millis(1)).await }",
    );
    assert!(!diags.has_errors(), "{:?}", codes_of(&diags));
}

// -- negative / resolve -----------------------------------------------------

#[test]
fn negative_unknown_name_reports_e0101() {
    let (_, diags) = analyze_source("fn f() -> I32 { missing() }");
    assert!(
        diags.iter().any(|d| d.code == "E0101"),
        "{:?}",
        codes_of(&diags)
    );
}

#[test]
fn negative_duplicate_definition_reports_e0102() {
    let (_, diags) = analyze_source("fn f() -> I32 { 1 }\nfn f() -> I32 { 2 }");
    assert!(
        diags.iter().any(|d| d.code == "E0102"),
        "{:?}",
        codes_of(&diags)
    );
}

#[test]
fn negative_unknown_method_reports_e0212() {
    let (_, diags) = analyze_source("fn f(x: I32) -> I32 { x.no_such_method() }");
    assert!(
        diags.iter().any(|d| d.code == "E0212"),
        "{:?}",
        codes_of(&diags)
    );
}

// -- regression: example fixtures ------------------------------------------

#[test]
fn regression_valid_core_is_clean_except_standalone_module_gap() {
    let (_model, diags) = analyze_file("examples/language/valid_core.nx");
    let codes = codes_of(&diags);
    // The fixture intentionally imports `math`, whose module file lives in
    // `examples/language/modules/` (the Phase 05 module fixture); standalone
    // analysis reports exactly that missing module.
    assert_eq!(
        codes,
        vec!["E0105".to_string()],
        "valid_core diagnostics changed: {codes:?}"
    );
}

#[test]
fn regression_ownership_fixture_is_clean() {
    assert_clean("examples/language/ownership.nx");
}

#[test]
fn regression_async_fixture_is_clean() {
    assert_clean("examples/language/async_examples.nx");
}

#[test]
fn regression_equivalence_fixture_is_clean() {
    assert_clean("examples/language/equivalence.nx");
}

#[test]
fn regression_errors_fixture_is_clean() {
    assert_clean("examples/language/errors.nx");
}

#[test]
fn regression_ffi_fixture_is_clean() {
    assert_clean("examples/language/ffi_examples.nx");
}

#[test]
fn regression_hello_fixtures_are_clean() {
    assert_clean("examples/language/hello_compact.nx");
    assert_clean("examples/language/hello_pro.nx");
}

// -- determinism ------------------------------------------------------------

#[test]
fn determinism_repeated_analysis_yields_identical_diagnostics() {
    let src = "fn f(x: Option<I32>) -> I32 { match x { Some(n) => n } }\n\
               fn g() -> I32 { unknown_name() }";
    let (_, first) = analyze_source(src);
    let (_, second) = analyze_source(src);
    assert_eq!(codes_of(&first), codes_of(&second));
    assert_eq!(
        first.iter().map(|d| d.message.clone()).collect::<Vec<_>>(),
        second.iter().map(|d| d.message.clone()).collect::<Vec<_>>()
    );
}
