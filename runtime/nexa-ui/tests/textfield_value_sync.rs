//! ADR-0051 (13C-textfield) regression tests — TextField value ownership and
//! on_input ordering (resolves OQ-RND-05).
//!
//! The engine contract under test, at the host/runtime level:
//!
//! 1. Write-then-dispatch: a bound `TextField` (`value: PropValue::State(h)`
//!    where `h` encodes a live `State<String>`) has the full new text written
//!    into the slot **before** the `on_input` handler is invoked.
//! 2. Fail closed: stale target ⇒ no write, no handler. Bound handle that is
//!    unknown, destroyed, or not a `String` slot ⇒ `DispatchOutcome::ValueNotWritten`,
//!    handler not invoked. Unbound/`Str` value ⇒ dispatch proceeds unchanged.
//! 3. Semantics/Scene value: both builders gain an explicit resolution map
//!    (`build_semantics_with_values` / `build_scene_with_values`, fed by
//!    `UiRuntime::resolved_text_values`); a TextField emits `value: Some(s)`.
//!    The default builders are byte-identical to the pre-ADR-0051 shape.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use nexa_ui::a11y::{SemanticRole, build_semantics, build_semantics_with_values};
use nexa_ui::layout::{
    Direction, LayoutMeasurements, Lu, NodeId, Size, TextMetrics, Viewport, layout_committed,
};
use nexa_ui::render::{
    Content, DispatchOutcome, NormalizedInput, build_scene, build_scene_with_values,
    dispatch_input, emit_display_list,
};
use nexa_ui::text::{FontScale, TextPipeline};
use nexa_ui::{Context, Key, Node, PropValue, UiRuntime};

struct FieldSession {
    root: Context,
    field_ctx: Context,
}

fn vp(pipeline: &TextPipeline) -> Viewport {
    Viewport {
        width: Lu::from_dp(320.0).unwrap(),
        height: Lu::from_dp(480.0).unwrap(),
        direction: Direction::Ltr,
        metrics: pipeline.metrics_id().clone(),
    }
}

fn field_session(
    rt: &mut UiRuntime,
    value_prop: PropValue,
    on_input: Option<u64>,
) -> (Node, LayoutMeasurements, FieldSession) {
    let root = Context::root();
    let field_ctx = root.child(5, Key::none());
    let mut props = vec![
        ("value".into(), value_prop),
        ("placeholder".into(), PropValue::Str("Name".into())),
    ];
    if let Some(handle) = on_input {
        props.push(("on_input".into(), PropValue::Handler(handle)));
    }
    let field = rt.element(&field_ctx, "TextField", props);
    let tree = rt.element(
        &root.child(0, Key::none()),
        "Column",
        vec![("children".into(), PropValue::Nodes(vec![field]))],
    );
    let mut m = LayoutMeasurements::default();
    m.set_intrinsic_size(
        NodeId::from_context(&field_ctx),
        Size::new(Lu::from_dp(160.0).unwrap(), Lu::from_dp(40.0).unwrap()),
    )
    .expect("intrinsic size");
    (
        tree,
        m,
        FieldSession { root, field_ctx },
    )
}

#[test]
fn text_edit_writes_bound_state_before_handler_runs() {
    let mut rt = UiRuntime::new();
    let pipeline = TextPipeline::bundled(FontScale::One).expect("bundled text pipeline");
    let field_ctx_probe = Context::root().child(5, Key::none());
    let state = rt.state_slot(&field_ctx_probe, 0, || String::from("initial"));
    let handle = rt
        .state_prop_handle(&state)
        .expect("live slot has a handle");
    let observed = Rc::new(RefCell::new(Vec::<(String, String)>::new()));
    let observed_cb = Rc::clone(&observed);
    let state_cb = state.clone();
    let input_handle = rt.handlers().new_erased(move |payload: &[u8]| {
        // ADR-0051 ordering contract: the bound slot must already hold the
        // edit's new full text when the handler runs.
        observed_cb
            .borrow_mut()
            .push((String::from_utf8(payload.to_vec()).unwrap(), state_cb.get()));
    });

    let (tree, m, _session) = field_session(&mut rt, PropValue::State(handle), Some(input_handle));
    rt.tree_set_root(&Context::root(), tree.clone());
    let ir = layout_committed(&tree, vp(&pipeline), &pipeline, &m).expect("layout");
    let scene = build_scene(&tree, &ir, &BTreeMap::new(), Direction::Ltr).expect("scene");
    let dl = emit_display_list(&scene, None);
    let field_id = NodeId::from_context(&field_ctx_probe);

    let outcome = dispatch_input(
        &rt,
        &scene,
        &dl,
        NormalizedInput::TextEdit {
            target: Some(field_id.clone()),
            new_value: "correct".to_owned(),
        },
    );
    assert_eq!(outcome, DispatchOutcome::Dispatched(field_id.clone()));
    assert_eq!(state.get(), "correct");
    let observed = observed.borrow();
    assert_eq!(observed.len(), 1);
    assert_eq!(observed[0], ("correct".to_string(), "correct".to_string()));
}

#[test]
fn unbound_str_value_dispatches_without_any_write() {
    let mut rt = UiRuntime::new();
    let pipeline = TextPipeline::bundled(FontScale::One).expect("bundled text pipeline");
    let clicked = Rc::new(RefCell::new(0usize));
    let clicked_cb = Rc::clone(&clicked);
    let input_handle = rt.handlers().new_erased(move |_payload| {
        *clicked_cb.borrow_mut() += 1;
    });

    let (tree, m, session) =
        field_session(&mut rt, PropValue::Str(String::new()), Some(input_handle));
    rt.tree_set_root(&session.root, tree.clone());
    let ir = layout_committed(&tree, vp(&pipeline), &pipeline, &m).expect("layout");
    let scene = build_scene(&tree, &ir, &BTreeMap::new(), Direction::Ltr).expect("scene");
    let dl = emit_display_list(&scene, None);
    let field_id = NodeId::from_context(&session.field_ctx);

    let outcome = dispatch_input(
        &rt,
        &scene,
        &dl,
        NormalizedInput::TextEdit {
            target: Some(field_id.clone()),
            new_value: "abc".to_owned(),
        },
    );
    assert_eq!(outcome, DispatchOutcome::Dispatched(field_id));
    assert_eq!(*clicked.borrow(), 1);
}

#[test]
fn bound_handle_unknown_handle_fails_closed() {
    let mut rt = UiRuntime::new();
    let pipeline = TextPipeline::bundled(FontScale::One).expect("bundled text pipeline");
    let clicked = Rc::new(RefCell::new(0usize));
    let clicked_cb = Rc::clone(&clicked);
    let input_handle = rt.handlers().new_erased(move |_payload| {
        *clicked_cb.borrow_mut() += 1;
    });

    let (tree, m, session) = field_session(&mut rt, PropValue::State(9999), Some(input_handle));
    rt.tree_set_root(&session.root, tree.clone());
    let ir = layout_committed(&tree, vp(&pipeline), &pipeline, &m).expect("layout");
    let scene = build_scene(&tree, &ir, &BTreeMap::new(), Direction::Ltr).expect("scene");
    let dl = emit_display_list(&scene, None);
    let field_id = NodeId::from_context(&session.field_ctx);

    let outcome = dispatch_input(
        &rt,
        &scene,
        &dl,
        NormalizedInput::TextEdit {
            target: Some(field_id.clone()),
            new_value: "abc".to_owned(),
        },
    );
    assert_eq!(outcome, DispatchOutcome::ValueNotWritten(field_id));
    assert_eq!(*clicked.borrow(), 0);
}

#[test]
fn bound_handle_wrong_type_fails_closed() {
    let mut rt = UiRuntime::new();
    let pipeline = TextPipeline::bundled(FontScale::One).expect("bundled text pipeline");
    let field_ctx_probe = Context::root().child(5, Key::none());
    let non_string = rt.state_slot(&field_ctx_probe, 0, || 0i32);
    let non_string_handle = rt
        .state_prop_handle(&non_string)
        .expect("live slot has a handle");
    let clicked = Rc::new(RefCell::new(0usize));
    let clicked_cb = Rc::clone(&clicked);
    let input_handle = rt.handlers().new_erased(move |_payload| {
        *clicked_cb.borrow_mut() += 1;
    });

    let (tree, m, session) = field_session(
        &mut rt,
        PropValue::State(non_string_handle),
        Some(input_handle),
    );
    rt.tree_set_root(&session.root, tree.clone());
    let ir = layout_committed(&tree, vp(&pipeline), &pipeline, &m).expect("layout");
    let scene = build_scene(&tree, &ir, &BTreeMap::new(), Direction::Ltr).expect("scene");
    let dl = emit_display_list(&scene, None);
    let field_id = NodeId::from_context(&session.field_ctx);

    let outcome = dispatch_input(
        &rt,
        &scene,
        &dl,
        NormalizedInput::TextEdit {
            target: Some(field_id.clone()),
            new_value: "abc".to_owned(),
        },
    );
    assert_eq!(outcome, DispatchOutcome::ValueNotWritten(field_id));
    assert_eq!(*clicked.borrow(), 0);
    assert_eq!(non_string.get(), 0);
}

#[test]
fn stale_target_dispatches_nothing_and_writes_nothing() {
    let mut rt = UiRuntime::new();
    let pipeline = TextPipeline::bundled(FontScale::One).expect("bundled text pipeline");
    let field_ctx_probe = Context::root().child(5, Key::none());
    let state = rt.state_slot(&field_ctx_probe, 0, || String::from("initial"));
    let handle = rt
        .state_prop_handle(&state)
        .expect("live slot has a handle");
    let clicked = Rc::new(RefCell::new(0usize));
    let clicked_cb = Rc::clone(&clicked);
    let input_handle = rt.handlers().new_erased(move |_payload| {
        *clicked_cb.borrow_mut() += 1;
    });

    let (tree, m, session) = field_session(&mut rt, PropValue::State(handle), Some(input_handle));
    rt.tree_set_root(&session.root, tree.clone());
    let ir = layout_committed(&tree, vp(&pipeline), &pipeline, &m).expect("layout");
    let scene = build_scene(&tree, &ir, &BTreeMap::new(), Direction::Ltr).expect("scene");
    let dl = emit_display_list(&scene, None);

    let stale = NodeId::from_context(&Context::root().child(99, Key::none()));
    let outcome = dispatch_input(
        &rt,
        &scene,
        &dl,
        NormalizedInput::TextEdit {
            target: Some(stale),
            new_value: "changed".to_owned(),
        },
    );
    assert_eq!(outcome, DispatchOutcome::NoOp);
    assert_eq!(state.get(), "initial");
    assert_eq!(*clicked.borrow(), 0);
}

fn semantics_textfield_value(sem: &nexa_ui::a11y::SemanticsIr) -> Option<String> {
    fn find(node: &nexa_ui::a11y::SemanticNode) -> Option<String> {
        if node.role == SemanticRole::TextInput {
            return node.value.clone();
        }
        node.children.iter().find_map(find)
    }
    find(&sem.root)
}

#[test]
fn semantics_snapshot_carries_resolved_value() {
    let mut rt = UiRuntime::new();
    let pipeline = TextPipeline::bundled(FontScale::One).expect("bundled text pipeline");
    let field_ctx_probe = Context::root().child(5, Key::none());
    let state = rt.state_slot(&field_ctx_probe, 0, || String::from("hello nexa"));
    let handle = rt
        .state_prop_handle(&state)
        .expect("live slot has a handle");

    let (tree, m, _session) = field_session(&mut rt, PropValue::State(handle), None);
    rt.tree_set_root(&Context::root(), tree.clone());
    let ir = layout_committed(&tree, vp(&pipeline), &pipeline, &m).expect("layout");

    // Default builder: byte-identical back-compat — value stays None.
    let sem_default = build_semantics(&tree, &ir, Direction::Ltr, None, pipeline.metrics_id());
    assert_eq!(semantics_textfield_value(&sem_default), None);

    // With-values builder: committed value resolution flows into semantics.
    let resolved = rt.resolved_text_values(&tree);
    assert_eq!(resolved.len(), 1);
    let sem = build_semantics_with_values(
        &tree,
        &ir,
        Direction::Ltr,
        None,
        pipeline.metrics_id(),
        &resolved,
    );
    assert_eq!(
        semantics_textfield_value(&sem),
        Some("hello nexa".to_owned())
    );
    let scene_default = build_scene(&tree, &ir, &BTreeMap::new(), Direction::Ltr).expect("scene");
    let scene_resolved =
        build_scene_with_values(&tree, &ir, &BTreeMap::new(), Direction::Ltr, &resolved)
            .expect("scene");
    fn find_text_input(node: &nexa_ui::render::SceneNode) -> Option<(bool, Option<String>)> {
        if let Content::TextInput { bound, value, .. } = &node.content {
            return Some((*bound, value.clone()));
        }
        node.children.iter().find_map(find_text_input)
    }
    let (bound_d, value_d) = find_text_input(&scene_default.root).expect("TextField present");
    let (bound_r, value_r) = find_text_input(&scene_resolved.root).expect("TextField present");
    assert!(bound_d && bound_r);
    assert_eq!(value_d, None);
    assert_eq!(value_r, Some("hello nexa".to_owned()));
}
