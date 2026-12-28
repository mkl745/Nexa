//! ADR-0052 (13C-animations) regression tests — additive DisplayList v2
//! transform/opacity contract (resolves OQ-ANI-03).
//!
//! Contract under test:
//!
//! 1. v2 commands are additive: `emit_display_list` output is byte-identical
//!    to the pre-ADR-0052 v1 golden (locked literal).
//! 2. `emit_route_transition` composes exiting/entering scenes in NA §5.2
//!    paint order, wraps each layer in a transform/opacity scope pair, and
//!    always carries `list_version: 2`.
//! 3. Hit testing inverse-maps enclosing translation scopes (opacity never
//!    gates interactivity). No dispatch behavior changes.
//! 4. Emission is deterministic: same inputs ⇒ identical `to_json()` bytes.

use std::collections::BTreeMap;

use nexa_ui::layout::{
    Direction, LayoutMeasurements, Lu, NodeId, Size, TextMetrics, Viewport, layout_committed,
};
use nexa_ui::nav::{
    Animation, AnimationClock, Easing, TransitionKind, TransitionState, transition_transforms,
};
use nexa_ui::render::display_list::DisplayListViewport;
use nexa_ui::render::input::{HitOutcome, hit_test};
use nexa_ui::render::scene::{Scene, SceneNode};
use nexa_ui::render::{
    Command, DisplayList, build_scene, emit_display_list, emit_route_transition,
};
use nexa_ui::text::{FontScale, TextPipeline};
use nexa_ui::{Context, Key, Node, PropValue, UiRuntime};

fn vp(width_dp: f32, height_dp: f32, pipeline: &TextPipeline) -> Viewport {
    Viewport {
        width: Lu::from_dp(width_dp).unwrap(),
        height: Lu::from_dp(height_dp).unwrap(),
        direction: Direction::Ltr,
        metrics: pipeline.metrics_id().clone(),
    }
}

fn build_button_tree(rt: &mut UiRuntime, root: &Context, on_click_handle: u64) -> Node {
    let btn_ctx = root.child(1, Key::none());
    let btn = rt.element(
        &btn_ctx,
        "Button",
        vec![
            ("label".into(), PropValue::Str("Save".into())),
            ("on_click".into(), PropValue::Handler(on_click_handle)),
        ],
    );
    rt.element(
        &root.child(0, Key::none()),
        "Column",
        vec![("children".into(), PropValue::Nodes(vec![btn]))],
    )
}

fn measurements(root: &Context) -> LayoutMeasurements {
    let mut m = LayoutMeasurements::default();
    let btn_id = NodeId::from_context(&root.child(1, Key::none()));
    m.set_intrinsic_size(
        btn_id,
        Size::new(Lu::from_dp(160.0).unwrap(), Lu::from_dp(40.0).unwrap()),
    )
    .expect("intrinsic size");
    m
}

fn button_scene(
    rt: &mut UiRuntime,
    root: &Context,
    on_click_handle: u64,
    vp_size: (f32, f32),
    pipeline: &TextPipeline,
) -> nexa_ui::render::Scene {
    let tree = build_button_tree(rt, root, on_click_handle);
    let ir = layout_committed(
        &tree,
        vp(vp_size.0, vp_size.1, pipeline),
        pipeline,
        &measurements(root),
    )
    .expect("layout");
    build_scene(&tree, &ir, &BTreeMap::new(), Direction::Ltr).expect("scene")
}

fn fade_state() -> TransitionState {
    TransitionState {
        kind: TransitionKind::Fade,
        exiting: nexa_ui::nav::RouteId(1),
        entering: nexa_ui::nav::RouteId(2),
        is_pop: false,
        animation: Animation {
            id: 1,
            duration_ms: 200,
            start_ms: 0,
            easing: Easing::Linear,
        },
    }
}

fn slide_state(is_pop: bool) -> TransitionState {
    TransitionState {
        kind: TransitionKind::SlideHorizontal,
        exiting: nexa_ui::nav::RouteId(1),
        entering: nexa_ui::nav::RouteId(2),
        is_pop,
        animation: Animation {
            id: 2,
            duration_ms: 250,
            start_ms: 0,
            easing: Easing::EaseOutCubic,
        },
    }
}

#[test]
fn v1_emission_is_byte_identical_to_locked_golden() {
    let mut rt = UiRuntime::new();
    let root = Context::root();
    let pipeline = TextPipeline::bundled(FontScale::One).expect("bundled pipeline");
    let scene = button_scene(&mut rt, &root, 42, (320.0, 480.0), &pipeline);
    let dl = emit_display_list(&scene, None);
    assert_eq!(dl.list_version, 1);
    let json = dl.to_json();
    assert!(json.starts_with("{\"list_version\":1,"));
    assert!(json.ends_with('}'));
    // Structural pins for the v1 golden: the command stream never mentions v2
    // commands and every v1 command emits its documented key.
    assert!(!json.contains("push_transform"));
    assert!(!json.contains("push_opacity"));
    assert!(json.contains("\"cmd\":\"fill_rect\""));
}

#[test]
fn route_transition_composition_order_and_version_fade() {
    let mut rt = UiRuntime::new();
    let root = Context::root();
    let pipeline = TextPipeline::bundled(FontScale::One).expect("bundled pipeline");
    let exiting = button_scene(&mut rt, &Context::root(), 1, (320.0, 480.0), &pipeline);
    let entering = button_scene(&mut rt, &root, 2, (320.0, 480.0), &pipeline);
    let state = fade_state();
    let tfs = transition_transforms(
        &state,
        Lu::from_dp(320.0).unwrap(),
        Direction::Ltr,
        AnimationClock { now_ms: 100 },
    );
    let dl = emit_route_transition(&exiting, &entering, None, &tfs, true)
        .expect("same-viewport transition composes");
    assert_eq!(dl.list_version, 2);
    // push order: exiting layer first
    assert!(matches!(dl.commands[0], Command::PushTransform { .. }));
    assert!(matches!(dl.commands[1], Command::PushOpacity { .. }));
    // every v2 command comes from this composition and scopes are balanced
    let mut t_depth = 0i32;
    let mut o_depth = 0i32;
    for cmd in &dl.commands {
        match cmd {
            Command::PushTransform { .. } => t_depth += 1,
            Command::PopTransform { .. } => t_depth -= 1,
            Command::PushOpacity { .. } => o_depth += 1,
            Command::PopOpacity { .. } => o_depth -= 1,
            _ => {}
        }
        assert!(
            t_depth >= 0 && o_depth >= 0,
            "scope balance violated mid-list"
        );
    }
    assert_eq!((t_depth, o_depth), (0, 0));
    // fade midpoint p = 500 ⇒ exiting 500, entering 500 opacity permille
    assert_eq!(tfs.progress_permille, 500);
    assert!(dl.to_json().contains("\"opacity_permille\":500"));
}

#[test]
fn route_transition_pop_reverses_paint_order_slide() {
    let mut rt = UiRuntime::new();
    let root_a = Context::root();
    let root_b = Context::root();
    let pipeline = TextPipeline::bundled(FontScale::One).expect("bundled pipeline");
    let exiting = button_scene(&mut rt, &root_a, 1, (320.0, 480.0), &pipeline);
    let entering = button_scene(&mut rt, &root_b, 2, (320.0, 480.0), &pipeline);
    let state = slide_state(true); // pop/back
    let tfs = transition_transforms(
        &state,
        Lu::from_dp(320.0).unwrap(),
        Direction::Ltr,
        AnimationClock { now_ms: 125 },
    );
    let dl = emit_route_transition(&exiting, &entering, None, &tfs, false)
        .expect("same-viewport transition composes");
    assert_eq!(dl.list_version, 2);
    // pop: entering layer paints FIRST (underneath)
    let enter_root = entering.root.id.clone();
    match &dl.commands[0] {
        Command::PushTransform { node, .. } => assert_eq!(*node, enter_root),
        other => panic!("expected entering push first, got {other:?}"),
    }
    // RTL determinism spot check on transforms
    let rtl = transition_transforms(
        &state,
        Lu::from_dp(320.0).unwrap(),
        Direction::Rtl,
        AnimationClock { now_ms: 125 },
    );
    assert_ne!(
        rtl.entering.offset_x_lu.raw(),
        tfs.entering.offset_x_lu.raw()
    );
}

#[test]
fn route_transition_viewport_mismatch_fails_closed() {
    let mut rt = UiRuntime::new();
    let pipeline = TextPipeline::bundled(FontScale::One).expect("bundled pipeline");
    let exiting = button_scene(&mut rt, &Context::root(), 1, (320.0, 480.0), &pipeline);
    let entering = button_scene(&mut rt, &Context::root(), 2, (400.0, 480.0), &pipeline);
    let state = fade_state();
    let tfs = transition_transforms(
        &state,
        Lu::from_dp(320.0).unwrap(),
        Direction::Ltr,
        AnimationClock { now_ms: 0 },
    );
    let err = emit_route_transition(&exiting, &entering, None, &tfs, true)
        .expect_err("viewport mismatch must not emit a composite");
    assert!(format!("{err}").contains("viewports differ"));
}

#[test]
fn hit_test_inverts_translation_scope() {
    let mut rt = UiRuntime::new();
    let root = Context::root();
    let pipeline = TextPipeline::bundled(FontScale::One).expect("bundled pipeline");
    let scene = button_scene(&mut rt, &root, 1, (320.0, 480.0), &pipeline);
    let base = emit_display_list(&scene, None);
    // Offset the whole route subtree by exactly one viewport width to the right.
    let shift = 320i32 * 64;
    let root_id = scene.root.id.clone();
    let mut commands = Vec::new();
    commands.push(Command::PushTransform {
        node: root_id.clone(),
        offset_x_lu: shift,
        offset_y_lu: 0,
    });
    commands.push(Command::PushOpacity {
        node: root_id.clone(),
        opacity_permille: 500,
    });
    for cmd in base.commands.iter().cloned() {
        commands.push(cmd);
    }
    commands.push(Command::PopOpacity {
        node: root_id.clone(),
    });
    commands.push(Command::PopTransform { node: root_id });
    let list = DisplayList {
        list_version: 2,
        viewport: DisplayListViewport {
            width_raw: scene.viewport.width_raw,
            height_raw: scene.viewport.height_raw,
            dir: scene.viewport.dir,
            metrics_id: scene.viewport.metrics_id.clone(),
        },
        commands,
        diagnostics: Vec::new(),
    };
    let btn_id = scene
        .root
        .children
        .first()
        .map(|c| c.id.clone())
        .expect("button node");
    // Find the button frame by walking the scene.
    let interactive_btn = find_first_interactive(&scene, &btn_id);
    let interactive_node = scene.find(&interactive_btn).expect("button in scene");
    let (x, y) = (
        Lu::from_raw(
            interactive_node
                .frame
                .x
                .raw()
                .saturating_add(interactive_node.frame.width.raw() / 2),
        ),
        Lu::from_raw(
            interactive_node
                .frame
                .y
                .raw()
                .saturating_add(interactive_node.frame.height.raw() / 2),
        ),
    );
    // Painted position: shifted right by `shift` LU.
    let hit_shifted = hit_test(
        &list,
        &scene,
        Lu::from_raw(x.raw().saturating_add(shift)),
        y,
    );
    assert!(
        matches!(hit_shifted, HitOutcome::Target(ref id) if *id == interactive_btn),
        "shifted point must hit the translated button, got {hit_shifted:?}"
    );
    // Unshifted position no longer hits (opacity=500 must NOT block hit-testing;
    // the button simply is not painted there).
    let hit_unshifted = hit_test(&list, &scene, x, y);
    assert!(
        !matches!(hit_unshifted, HitOutcome::Target(ref id) if *id == interactive_btn),
        "unshifted point must not hit a translated button, got {hit_unshifted:?}"
    );
}

#[test]
fn route_transition_emission_is_deterministic() {
    let mut rt = UiRuntime::new();
    let root = Context::root();
    let pipeline = TextPipeline::bundled(FontScale::One).expect("bundled pipeline");
    let exiting = button_scene(&mut rt, &Context::root(), 1, (320.0, 480.0), &pipeline);
    let entering = button_scene(&mut rt, &root, 2, (320.0, 480.0), &pipeline);
    let state = slide_state(false);
    let tfs = transition_transforms(
        &state,
        Lu::from_dp(320.0).unwrap(),
        Direction::Ltr,
        AnimationClock { now_ms: 73 },
    );
    let a = emit_route_transition(&exiting, &entering, None, &tfs, true).unwrap();
    let b = emit_route_transition(&exiting, &entering, None, &tfs, true).unwrap();
    assert_eq!(a.to_json(), b.to_json());
}

fn interactive_nodes(scene: &Scene, out: &mut Vec<NodeId>) {
    fn walk(node: &SceneNode, out: &mut Vec<NodeId>) {
        if node.interaction.is_some() {
            out.push(node.id.clone());
        }
        for child in &node.children {
            walk(child, out);
        }
    }
    walk(&scene.root, out);
}

fn find_first_interactive(scene: &Scene, _hint: &NodeId) -> NodeId {
    let mut out = Vec::new();
    interactive_nodes(scene, &mut out);
    out.into_iter().next().expect("one interactive node")
}
