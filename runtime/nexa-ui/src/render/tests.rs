use std::cell::Cell;
use std::collections::BTreeMap;
use std::rc::Rc;

use crate::a11y::{SemanticRole, build_semantics, next_focus};
use crate::layout::{
    Axis, Direction, LayoutMeasurements, Lu, NodeId, Rect, TextMetrics, Viewport, layout_committed,
};
use crate::render::display_list::{Command, emit_display_list};
use crate::render::input::{
    DispatchOutcome, HitOutcome, NormalizedInput, dispatch_input, hit_test, hit_test_px,
};
use crate::render::renderer::{DensityRatio, frame_to_px, lu_to_px, px_to_lu};
use crate::render::scene::{
    LeafPresentation, NativeSlotKind, SceneError, TextBinding, build_scene,
};
use crate::text::{FontScale, TextPipeline};
use crate::{Context, Key, Node, PropValue, UiRuntime};

fn make_pipeline() -> TextPipeline {
    TextPipeline::bundled(FontScale::One).expect("bundled pipeline")
}

fn vp(w_dp: f32, h_dp: f32, pipeline: &TextPipeline) -> Viewport {
    Viewport {
        width: Lu::from_dp(w_dp).unwrap(),
        height: Lu::from_dp(h_dp).unwrap(),
        direction: Direction::Ltr,
        metrics: pipeline.metrics_id().clone(),
    }
}

fn mvp4_measurements(root: &Context) -> LayoutMeasurements {
    let mut m = LayoutMeasurements::default();
    let img_id = NodeId::from_context(&root.child(4, Key::none()));
    let tf_id = NodeId::from_context(&root.child(5, Key::none()));
    let _ = m.set_intrinsic_size(
        img_id,
        crate::layout::Size::new(Lu::from_dp(48.0).unwrap(), Lu::from_dp(48.0).unwrap()),
    );
    let _ = m.set_intrinsic_size(
        tf_id,
        crate::layout::Size::new(Lu::from_dp(120.0).unwrap(), Lu::from_dp(40.0).unwrap()),
    );
    m
}

fn build_mvp4_tree(rt: &mut UiRuntime, root: &Context, on_click_handle: u64) -> Node {
    let btn_ctx = root.child(1, Key::none());
    let disabled_ctx = root.child(2, Key::none());
    let txt_ctx = root.child(3, Key::none());
    let img_ctx = root.child(4, Key::none());
    let tf_ctx = root.child(5, Key::none());

    let btn = rt.element(
        &btn_ctx,
        "Button",
        vec![
            ("label".into(), PropValue::Str("Save".into())),
            ("on_click".into(), PropValue::Handler(on_click_handle)),
        ],
    );
    let disabled_btn = rt.element(
        &disabled_ctx,
        "Button",
        vec![
            ("label".into(), PropValue::Str("Locked".into())),
            ("enabled".into(), PropValue::Bool(false)),
            ("on_click".into(), PropValue::Handler(on_click_handle)),
        ],
    );
    let txt = rt.element(
        &txt_ctx,
        "Text",
        vec![("text".into(), PropValue::Str("Hello".into()))],
    );
    let img = rt.element(
        &img_ctx,
        "Image",
        vec![
            ("source".into(), PropValue::Str("logo.png".into())),
            ("a11y_label".into(), PropValue::Str("Logo".into())),
            ("width".into(), PropValue::F32(48.0)),
            ("height".into(), PropValue::F32(48.0)),
        ],
    );
    let tf = rt.element(
        &tf_ctx,
        "TextField",
        vec![
            ("value".into(), PropValue::Str(String::new())),
            ("placeholder".into(), PropValue::Str("Search".into())),
        ],
    );
    rt.element(
        &root.child(0, Key::none()),
        "Column",
        vec![(
            "children".into(),
            PropValue::Nodes(vec![btn, disabled_btn, txt, img, tf]),
        )],
    )
}

#[test]
fn build_scene_is_pure_and_deterministic() {
    let mut rt = UiRuntime::new();
    let root = Context::root();
    let tree = build_mvp4_tree(&mut rt, &root, 0);
    let pipeline = make_pipeline();
    let ir = layout_committed(
        &tree,
        vp(320.0, 480.0, &pipeline),
        &pipeline,
        &mvp4_measurements(&root),
    )
    .unwrap();
    let bindings = BTreeMap::new();

    let s1 = build_scene(&tree, &ir, &bindings, Direction::Ltr).unwrap();
    let s2 = build_scene(&tree, &ir, &bindings, Direction::Ltr).unwrap();

    assert_eq!(s1, s2);
    assert_eq!(s1.to_json(), s2.to_json());
    assert_eq!(s1.layout_version, ir.model_version);
    assert_eq!(s1.root.frame, ir.root.frame);
}

#[test]
fn staleness_check_rejects_mismatched_layout_ir() {
    let mut rt = UiRuntime::new();
    let root = Context::root();
    let tree_a = build_mvp4_tree(&mut rt, &root, 0);
    let extra = rt.element(
        &root.child(99, Key::none()),
        "Spacer",
        vec![("size".into(), PropValue::F32(8.0))],
    );
    let tree_b = rt.element(
        &root.child(0, Key::none()),
        "Column",
        vec![("children".into(), PropValue::Nodes(vec![extra]))],
    );

    let pipeline = make_pipeline();
    let ir_a = layout_committed(
        &tree_a,
        vp(320.0, 480.0, &pipeline),
        &pipeline,
        &mvp4_measurements(&root),
    )
    .unwrap();

    let err = build_scene(&tree_b, &ir_a, &BTreeMap::new(), Direction::Ltr).unwrap_err();
    assert!(matches!(err, SceneError::InputMismatch { .. }), "{err}");
}

#[test]
fn unknown_kind_is_explicit_error() {
    let rt = UiRuntime::new();
    let root = Context::root();
    let bad = rt.element(&root.child(0, Key::none()), "Marquee", vec![]);
    let spacer = rt.element(
        &root.child(2, Key::none()),
        "Spacer",
        vec![("size".into(), PropValue::F32(8.0))],
    );
    let ok = rt.element(
        &root.child(1, Key::none()),
        "Column",
        vec![("children".into(), PropValue::Nodes(vec![spacer]))],
    );
    let pipeline = make_pipeline();
    let ir = layout_committed(
        &ok,
        vp(100.0, 100.0, &pipeline),
        &pipeline,
        &LayoutMeasurements::default(),
    )
    .unwrap();

    let err = build_scene(&bad, &ir, &BTreeMap::new(), Direction::Ltr).unwrap_err();
    assert!(matches!(err, SceneError::UnknownKind { .. }), "{err}");
}

#[test]
fn display_list_pure_deterministic_and_focus_changes_no_geometry() {
    let mut rt = UiRuntime::new();
    let root = Context::root();
    let tree = build_mvp4_tree(&mut rt, &root, 0);
    let pipeline = make_pipeline();
    let ir = layout_committed(
        &tree,
        vp(320.0, 480.0, &pipeline),
        &pipeline,
        &mvp4_measurements(&root),
    )
    .unwrap();
    let scene = build_scene(&tree, &ir, &BTreeMap::new(), Direction::Ltr).unwrap();

    let btn_id = NodeId::from_context(&root.child(1, Key::none()));
    let dl_none_1 = emit_display_list(&scene, None);
    let dl_none_2 = emit_display_list(&scene, None);
    assert_eq!(dl_none_1.to_json(), dl_none_2.to_json());
    assert!(
        !dl_none_1
            .commands
            .iter()
            .any(|c| matches!(c, Command::FocusIndicator { .. }))
    );

    let dl_focus = emit_display_list(&scene, Some(&btn_id));
    let focus_cmds: Vec<_> = dl_focus
        .commands
        .iter()
        .filter(|c| matches!(c, Command::FocusIndicator { .. }))
        .collect();
    assert_eq!(focus_cmds.len(), 1);
    assert_eq!(focus_cmds[0].node(), &btn_id);

    // Every non-focus command is identical.
    let non_focus: Vec<_> = dl_focus
        .commands
        .iter()
        .filter(|c| !matches!(c, Command::FocusIndicator { .. }))
        .cloned()
        .collect();
    assert_eq!(non_focus, dl_none_1.commands);
}

#[test]
fn draw_text_consumes_9e_glyph_runs_and_primitives() {
    let mut rt = UiRuntime::new();
    let root = Context::root();
    let tree = build_mvp4_tree(&mut rt, &root, 0);
    let pipeline = make_pipeline();
    let ir = layout_committed(
        &tree,
        vp(320.0, 480.0, &pipeline),
        &pipeline,
        &mvp4_measurements(&root),
    )
    .unwrap();

    let txt_id = NodeId::from_context(&root.child(3, Key::none()));
    let shaped = pipeline
        .shape(crate::layout::TextRequest {
            utf8: "Hello",
            role: crate::layout::TextRole::Body,
            direction: crate::layout::TextDirection::Ltr,
            max_width: None,
            metrics: pipeline.metrics_id(),
        })
        .unwrap();
    let mut bindings = BTreeMap::new();
    bindings.insert(
        txt_id.clone(),
        TextBinding {
            shaped: shaped.clone(),
        },
    );

    let scene = build_scene(&tree, &ir, &bindings, Direction::Ltr).unwrap();
    let dl = emit_display_list(&scene, None);

    // Text node emits DrawText with the exact 9E ShapedText.
    let draw_text = dl
        .commands
        .iter()
        .find(|c| matches!(c, Command::DrawText { node, .. } if node == &txt_id));
    assert!(draw_text.is_some(), "expected DrawText for Text node");
    if let Some(Command::DrawText { shaped: s, .. }) = draw_text {
        assert_eq!(s.metrics_id, shaped.metrics_id);
        assert_eq!(s.lines, shaped.lines);
    }

    // Image node emits DrawImagePlaceholder.
    let img_id = NodeId::from_context(&root.child(4, Key::none()));
    assert!(
        dl.commands.iter().any(|c| {
            matches!(c, Command::DrawImagePlaceholder { node, .. } if node == &img_id)
        })
    );

    // TextField emits PresentNativeLeaf (presentation-only slot).
    let tf_id = NodeId::from_context(&root.child(5, Key::none()));
    assert_eq!(
        scene.find(&tf_id).unwrap().leaf,
        LeafPresentation::NativeSlot(NativeSlotKind::TextInput)
    );
    assert!(dl.commands.iter().any(|c| {
        matches!(
            c,
            Command::PresentNativeLeaf {
                node,
                slot_kind: NativeSlotKind::TextInput,
                ..
            } if node == &tf_id
        )
    }));
}

#[test]
fn scroll_clipping_and_hit_test_exclusion() {
    let rt = UiRuntime::new();
    let root = Context::root();
    let btn_ctx = root.child(2, Key::none());
    let btn = rt.element(
        &btn_ctx,
        "Button",
        vec![("label".into(), PropValue::Str("Hidden".into()))],
    );
    let scroll = rt.element(
        &root.child(1, Key::none()),
        "Scroll",
        vec![
            (
                "axis".into(),
                PropValue::U32(match Axis::Vertical {
                    Axis::Vertical => 0,
                    Axis::Horizontal => 1,
                }),
            ),
            ("offset".into(), PropValue::F32(200.0)),
            ("height".into(), PropValue::F32(50.0)),
            ("children".into(), PropValue::Nodes(vec![btn])),
        ],
    );

    let pipeline = make_pipeline();
    let mut m = LayoutMeasurements::default();
    let _ = m.set_scroll_offset(
        NodeId::from_context(&root.child(1, Key::none())),
        Lu::from_dp(200.0).unwrap(),
    );
    let ir = layout_committed(&scroll, vp(200.0, 50.0, &pipeline), &pipeline, &m).unwrap();
    let scene = build_scene(&scroll, &ir, &BTreeMap::new(), Direction::Ltr).unwrap();
    let dl = emit_display_list(&scene, None);

    // Balanced PushClip / PopClip when emitted.
    let pushes = dl
        .commands
        .iter()
        .filter(|c| matches!(c, Command::PushClip { .. }))
        .count();
    let pops = dl
        .commands
        .iter()
        .filter(|c| matches!(c, Command::PopClip { .. }))
        .count();
    assert_eq!(pushes, pops);

    // Point outside the scroll clip must not hit the scrolled-away button.
    let btn_id = NodeId::from_context(&btn_ctx);
    let outside = hit_test(
        &dl,
        &scene,
        Lu::from_dp(10.0).unwrap(),
        Lu::from_dp(100.0).unwrap(),
    );
    assert_ne!(outside, HitOutcome::Target(btn_id));
}

#[test]
fn hit_test_and_event_dispatch_via_runtime() {
    let mut rt = UiRuntime::new();
    let root = Context::root();
    let clicks = Rc::new(Cell::new(0usize));
    let clicks_cb = Rc::clone(&clicks);
    let handle = rt.handlers().new_erased(move |_| {
        clicks_cb.set(clicks_cb.get() + 1);
    });

    let tree = build_mvp4_tree(&mut rt, &root, handle);
    rt.tree_set_root(&root, tree.clone());

    let pipeline = make_pipeline();
    let ir = layout_committed(
        &tree,
        vp(320.0, 480.0, &pipeline),
        &pipeline,
        &mvp4_measurements(&root),
    )
    .unwrap();
    let scene = build_scene(&tree, &ir, &BTreeMap::new(), Direction::Ltr).unwrap();
    let dl = emit_display_list(&scene, None);

    let btn_id = NodeId::from_context(&root.child(1, Key::none()));
    let btn_frame = scene.find(&btn_id).unwrap().frame;
    let cx = Lu::from_raw(btn_frame.x.raw() + btn_frame.width.raw() / 2);
    let cy = Lu::from_raw(btn_frame.y.raw() + btn_frame.height.raw() / 2);

    // Hit enabled button -> dispatches via UiRuntime::event_dispatch.
    assert_eq!(
        hit_test(&dl, &scene, cx, cy),
        HitOutcome::Target(btn_id.clone())
    );
    let outcome = dispatch_input(&rt, &scene, &dl, NormalizedInput::Click { x: cx, y: cy });
    assert_eq!(outcome, DispatchOutcome::Dispatched(btn_id));
    assert_eq!(clicks.get(), 1);

    // Hit disabled button -> dropped, no handler call.
    let dis_id = NodeId::from_context(&root.child(2, Key::none()));
    let dis_frame = scene.find(&dis_id).unwrap().frame;
    let dx = Lu::from_raw(dis_frame.x.raw() + dis_frame.width.raw() / 2);
    let dy = Lu::from_raw(dis_frame.y.raw() + dis_frame.height.raw() / 2);
    assert_eq!(
        hit_test(&dl, &scene, dx, dy),
        HitOutcome::Disabled(dis_id.clone())
    );
    let dis_outcome = dispatch_input(&rt, &scene, &dl, NormalizedInput::Click { x: dx, y: dy });
    assert_eq!(dis_outcome, DispatchOutcome::DroppedDisabled(dis_id));
    assert_eq!(clicks.get(), 1);

    // Miss -> no-op.
    let miss_outcome = dispatch_input(
        &rt,
        &scene,
        &dl,
        NormalizedInput::Click {
            x: Lu::from_dp(300.0).unwrap(),
            y: Lu::from_dp(470.0).unwrap(),
        },
    );
    assert_eq!(miss_outcome, DispatchOutcome::NoOp);
    assert_eq!(clicks.get(), 1);

    // Pixel hit-test at 2x density matches LU hit-test.
    let d2 = DensityRatio::new(2, 1);
    assert_eq!(
        hit_test_px(&dl, &scene, lu_to_px(cx, d2), lu_to_px(cy, d2), d2),
        hit_test(&dl, &scene, cx, cy)
    );
}

#[test]
fn a11y_tree_column_root_anchor_and_not_mvp4_fields() {
    let mut rt = UiRuntime::new();
    let root = Context::root();
    let tree = build_mvp4_tree(&mut rt, &root, 0);
    let pipeline = make_pipeline();
    let ir = layout_committed(
        &tree,
        vp(320.0, 480.0, &pipeline),
        &pipeline,
        &mvp4_measurements(&root),
    )
    .unwrap();

    let sem = build_semantics(&tree, &ir, Direction::Ltr, None, pipeline.metrics_id());
    // Root-anchor exception: committed Column root keeps its NodeId with Container role.
    assert_eq!(
        sem.root.id,
        NodeId::from_context(&root.child(0, Key::none()))
    );
    assert_eq!(sem.root.role, SemanticRole::Container);
    assert!(!sem.root.focusable);
    assert_eq!(sem.root.children.len(), 5);

    // Not-MVP-4 fields stay unset everywhere.
    for node in &sem.root.children {
        assert_eq!(node.hint, None);
        assert_eq!(node.value, None);
        assert_eq!(node.state.checked, None);
        assert_eq!(node.state.expanded, None);
        assert_eq!(node.state.busy, None);
    }

    // Focus traversal skips disabled Button.
    let first = next_focus(&sem, None).expect("first focusable");
    assert_eq!(first, NodeId::from_context(&root.child(1, Key::none())));
    let second = next_focus(&sem, Some(&first)).expect("second focusable");
    assert_eq!(second, NodeId::from_context(&root.child(5, Key::none())));
}

#[test]
fn device_conversion_is_exact_integer_and_density_independent() {
    let r = Rect {
        x: Lu::from_dp(10.0).unwrap(),
        y: Lu::from_dp(20.0).unwrap(),
        width: Lu::from_dp(100.0).unwrap(),
        height: Lu::from_dp(40.0).unwrap(),
    };
    let d1 = DensityRatio::ONE;
    let d2 = DensityRatio::new(2, 1);
    let px1 = frame_to_px(r, d1);
    let px2 = frame_to_px(r, d2);
    assert_eq!((px1.x, px1.y, px1.width, px1.height), (10, 20, 100, 40));
    assert_eq!((px2.x, px2.y, px2.width, px2.height), (20, 40, 200, 80));
    assert_eq!(px_to_lu(20, d2), Lu::from_dp(10.0).unwrap());
}
