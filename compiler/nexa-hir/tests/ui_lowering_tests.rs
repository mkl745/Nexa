//! UI AST-to-HIR lowering tests for Phase 09 Part 5.
//!
//! The fixtures mirror §10 examples V-01 through V-13, with the already
//! documented test-harness adaptation that imports `Vec` explicitly.

use nexa_ast::Surface;
use nexa_diag::Diagnostics;
use nexa_hir::verify::E_HIR_VERIFY;
use nexa_hir::{
    HirCrate, HirExpr, HirExprKind, HirLocalId, HirPatternKind, HirStmtKind, HirTy,
    dump_crate_canonical, lower_to_hir, verify_hir,
};
use nexa_parser::parse;
use nexa_sema::analyze_full;
use nexa_sema::builtins::{DEF_UI_CONTEXT, DEF_UI_NODE, DEF_UI_STATE};
use nexa_sema::model::SourceUnit;
use nexa_source::SourceMap;

fn lower_with_diagnostics(source: &str, surface: Surface) -> (HirCrate, Diagnostics) {
    let mut sources = SourceMap::new();
    let file = sources.add_file("ui_test.nx", source);
    let parsed = parse(file, source, surface);
    assert!(
        !parsed.diagnostics.has_errors(),
        "parse failed: {:?}\nsource:\n{source}",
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
        "sema failed: {:?}\nsource:\n{source}",
        analysis.diagnostics
    );
    lower_to_hir(&analysis)
}

fn lower_str(source: &str, surface: Surface) -> HirCrate {
    let (hir, lower_diags) = lower_with_diagnostics(source, surface);
    assert!(
        !lower_diags.has_errors(),
        "HIR lowering failed: {:?}\nsource:\n{source}",
        lower_diags
    );
    let verify_diags = verify_hir(&hir);
    assert!(
        !verify_diags.has_errors(),
        "HIR verification failed: {:?}\nsource:\n{source}",
        verify_diags
    );
    hir
}

#[test]
fn compact_examples_v01_through_v06_lower_and_verify() {
    let examples = [
        ("Toggle", include_str!("fixtures/ui/v01_toggle.nx")),
        ("Notes", include_str!("fixtures/ui/v02_notes.nx")),
        ("TodoList", include_str!("fixtures/ui/v03_todo_list.nx")),
        ("Chooser", include_str!("fixtures/ui/v04_chooser.nx")),
        ("Accordion", include_str!("fixtures/ui/v05_accordion.nx")),
        ("Modal", include_str!("fixtures/ui/v06_modal.nx")),
    ];
    for (component_name, source) in examples {
        let hir = lower_str(source, Surface::Compact);
        assert!(
            hir.functions
                .values()
                .any(|function| function.name == component_name),
            "{component_name} must lower as an ordinary HIR function"
        );
    }
}

#[test]
fn pro_examples_v07_through_v10_lower_and_verify() {
    let examples = [
        ("Toggle", include_str!("fixtures/ui/v07_toggle_pro.nx")),
        ("Status", include_str!("fixtures/ui/v08_status.nx")),
        ("LoginForm", include_str!("fixtures/ui/v09_login_form.nx")),
        ("Gallery", include_str!("fixtures/ui/v10_gallery.nx")),
    ];
    for (component_name, source) in examples {
        let hir = lower_str(source, Surface::Pro);
        assert!(
            hir.functions
                .values()
                .any(|function| function.name == component_name),
            "{component_name} must lower as an ordinary HIR function"
        );
    }
}

#[test]
fn compact_and_pro_v11_counter_lower_to_identical_canonical_hir() {
    let compact = lower_str(
        include_str!("fixtures/ui/v11_counter_compact.nx"),
        Surface::Compact,
    );
    let pro = lower_str(include_str!("fixtures/ui/v11_counter_pro.nx"), Surface::Pro);
    assert_eq!(
        dump_crate_canonical(&compact),
        dump_crate_canonical(&pro),
        "V-11 Compact and Pro Counter must have byte-identical canonical HIR"
    );
}

#[test]
fn compact_and_pro_v12_card_lower_to_identical_canonical_hir() {
    let compact = lower_str(
        include_str!("fixtures/ui/v12_card_compact.nx"),
        Surface::Compact,
    );
    let pro = lower_str(include_str!("fixtures/ui/v12_card_pro.nx"), Surface::Pro);
    assert_eq!(
        dump_crate_canonical(&compact),
        dump_crate_canonical(&pro),
        "V-12 Compact and Pro Card must have byte-identical canonical HIR"
    );
}

fn corrupt_first_closure_body(expr: &mut HirExpr) -> bool {
    match &mut expr.kind {
        HirExprKind::Closure { body, .. } => {
            body.kind = HirExprKind::Local(HirLocalId(u32::MAX));
            true
        }
        HirExprKind::Block(block) | HirExprKind::Unsafe(block) => {
            for stmt in &mut block.stmts {
                let target = match &mut stmt.kind {
                    HirStmtKind::Let { init, .. } | HirStmtKind::Expr(init) => init,
                    HirStmtKind::Defer(init) => init,
                };
                if corrupt_first_closure_body(target) {
                    return true;
                }
            }
            block
                .tail
                .as_deref_mut()
                .is_some_and(corrupt_first_closure_body)
        }
        HirExprKind::Call { args, .. } => args.iter_mut().any(corrupt_first_closure_body),
        _ => false,
    }
}

#[test]
fn component_signature_state_handle_and_builtin_calls_match_ui_contract() {
    let hir = lower_str(include_str!("fixtures/ui/v01_toggle.nx"), Surface::Compact);
    let function = hir
        .functions
        .values()
        .find(|function| function.name == "Toggle")
        .expect("Toggle component lowered");

    let context = function.params.first().expect("hidden context parameter");
    assert_eq!(context.name, "__ctx");
    assert!(matches!(
        hir.types.get(context.ty),
        HirTy::Struct(def, args) if *def == DEF_UI_CONTEXT && args.is_empty()
    ));
    assert!(matches!(
        hir.types.get(function.ret_ty),
        HirTy::Struct(def, args) if *def == DEF_UI_NODE && args.is_empty()
    ));
    let context_local = &function.locals[context.local.0 as usize];
    assert!(context_local.is_copy, "ui::Context is Copy per §9.1");
    assert!(!context_local.needs_drop);

    let state = function
        .locals
        .iter()
        .find(|local| local.name == "open")
        .expect("state handle local");
    assert!(matches!(
        hir.types.get(state.ty),
        HirTy::Struct(def, args) if *def == DEF_UI_STATE && args.len() == 1
    ));
    assert!(state.is_copy, "ui::State<T> handles are Copy per §4.7");
    assert!(
        !state.needs_drop,
        "state handles do not own the stored slot value"
    );

    let dump = dump_crate_canonical(&hir);
    assert!(
        dump.contains("ui::__state_slot"),
        "state slot lowering missing:\n{dump}"
    );
    assert!(
        dump.contains("ui::Column"),
        "builtin element call missing:\n{dump}"
    );
    assert!(
        dump.contains("ui::Button"),
        "builtin element call missing:\n{dump}"
    );
    assert!(
        dump.contains("Context::child"),
        "element context lowering missing:\n{dump}"
    );
    assert!(
        dump.contains("Handler::new"),
        "handler wrapper lowering missing:\n{dump}"
    );
}

#[test]
fn root_element_is_materialized_before_trailing_view_lets() {
    let hir = lower_str(
        r#"
use ui::{ClickEvent};
pub component Ordered() {
    state active = false
    view {
        Button(label: "go", on_click: move |_| active.set(true))
        let trailing = 1
    }
}
"#,
        Surface::Compact,
    );
    let function = hir
        .functions
        .values()
        .find(|function| function.name == "Ordered")
        .expect("Ordered component lowered");
    let root_local = function
        .locals
        .iter()
        .find(|local| local.name == "__root")
        .expect("root element is materialized before the trailing let")
        .id;
    let trailing_local = function
        .locals
        .iter()
        .find(|local| local.name == "trailing")
        .expect("trailing view let lowered")
        .id;
    let body = match &function.body.kind {
        HirExprKind::Block(block) => block,
        other => panic!("expected component body block, found {other:?}"),
    };
    let top_level_lets: Vec<_> = body
        .stmts
        .iter()
        .filter_map(|stmt| match &stmt.kind {
            HirStmtKind::Let { pattern, .. } => match &pattern.kind {
                HirPatternKind::Binding { local, .. } => Some(*local),
                _ => None,
            },
            _ => None,
        })
        .collect();
    let root_position = top_level_lets
        .iter()
        .position(|local| *local == root_local)
        .expect("root temporary is a top-level let");
    let trailing_position = top_level_lets
        .iter()
        .position(|local| *local == trailing_local)
        .expect("trailing let follows the root element");
    assert!(root_position < trailing_position);
    match body.tail.as_deref().map(|tail| &tail.kind) {
        Some(HirExprKind::Local(local)) => assert_eq!(*local, root_local),
        other => panic!("expected root temporary as component tail, found {other:?}"),
    }
}

#[test]
fn verifier_walks_into_generated_ui_closure_bodies() {
    let mut hir = lower_str(include_str!("fixtures/ui/v01_toggle.nx"), Surface::Compact);
    let function = hir
        .functions
        .values_mut()
        .find(|function| function.name == "Toggle")
        .expect("Toggle component lowered");
    assert!(corrupt_first_closure_body(&mut function.body));
    let diagnostics = verify_hir(&hir);
    assert!(
        diagnostics
            .as_slice()
            .iter()
            .any(|d| d.code == E_HIR_VERIFY),
        "expected verifier to reject the invalid local in a generated closure, got {diagnostics:?}"
    );
}

#[test]
fn v13_compact_and_pro_report_the_same_unspecified_root_fragment_ordinal() {
    let (compact, compact_diags) = lower_with_diagnostics(
        include_str!("fixtures/ui/v13_pager_compact.nx"),
        Surface::Compact,
    );
    let (pro, pro_diags) =
        lower_with_diagnostics(include_str!("fixtures/ui/v13_pager_pro.nx"), Surface::Pro);

    for diagnostics in [&compact_diags, &pro_diags] {
        assert!(diagnostics.has_errors());
        assert!(diagnostics.as_slice().iter().any(|diagnostic| {
            diagnostic.code == nexa_hir::lower::E_HIR_LOWER
                && diagnostic.message.contains("σ_root")
                && diagnostic.message.contains("unspecified")
        }));
    }
    let compact_messages: Vec<_> = compact_diags
        .as_slice()
        .iter()
        .map(|diagnostic| (&diagnostic.code, &diagnostic.message))
        .collect();
    let pro_messages: Vec<_> = pro_diags
        .as_slice()
        .iter()
        .map(|diagnostic| (&diagnostic.code, &diagnostic.message))
        .collect();
    assert_eq!(compact_messages, pro_messages);
    assert!(
        !compact
            .functions
            .values()
            .any(|function| function.name == "Pager")
    );
    assert!(
        !pro.functions
            .values()
            .any(|function| function.name == "Pager")
    );
    assert!(!verify_hir(&compact).has_errors());
    assert!(!verify_hir(&pro).has_errors());
}
