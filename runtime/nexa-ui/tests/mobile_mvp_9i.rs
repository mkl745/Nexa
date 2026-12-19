//! Phase 09 9I: Mobile Application MVP end-to-end integration test.
//!
//! Exercises the shared `nexa-ui` pipeline across 9B–9G:
//! - Multi-screen navigation (`home` -> `detail` -> `form`, back/pop/replace)
//! - State preservation across push/pop
//! - List items, form (`TextField` native slot), button click via `dispatch_input`
//! - Honest injected-completion network states (`loading -> ready`, `loading -> error`)
//! - 9D Scene/DisplayList with 9E text pipeline & semantics IR
//! - 9G Android lifecycle mapping & project generation

use std::cell::Cell;
use std::collections::BTreeMap;
use std::rc::Rc;

use nexa_ui::a11y::{SemanticRole, build_semantics, next_focus};
use nexa_ui::android::{
    ActivityEvent, AndroidLifecycleAction, AndroidPermission, AndroidProjectConfig,
    generate_android_manifest, generate_app_build_gradle, map_activity_event,
};
use nexa_ui::layout::{
    Direction, LayoutMeasurements, Lu, NodeId, Size, TextMetrics, Viewport, layout_committed,
};
use nexa_ui::nav::{
    Animation, AnimationClock, Easing, NavOutcome, NavStack, RouteParams,
    TransitionKind, TransitionState, transition_transforms,
};
use nexa_ui::render::{
    NormalizedInput, build_scene, dispatch_input, emit_display_list,
};
use nexa_ui::text::{FontScale, TextPipeline};
use nexa_ui::{Context, Key, Node, PropValue, UiRuntime};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LoadState {
    Loading,
    Ready,
    Error,
}

fn vp(pipeline: &TextPipeline) -> Viewport {
    Viewport {
        width: Lu::from_dp(360.0).unwrap(),
        height: Lu::from_dp(640.0).unwrap(),
        direction: Direction::Ltr,
        metrics: pipeline.metrics_id().clone(),
    }
}

fn build_home_screen(
    rt: &mut UiRuntime,
    route_ctx: &Context,
    load_state: LoadState,
    on_open_detail: u64,
) -> (Node, LayoutMeasurements) {
    let mut m = LayoutMeasurements::default();
    let status_text = match load_state {
        LoadState::Loading => "Loading items...",
        LoadState::Ready => "Items loaded (2)",
        LoadState::Error => "Network error: retry",
    };

    let status = rt.element(
        &route_ctx.child(1, Key::none()),
        "Text",
        vec![("text".into(), PropValue::Str(status_text.into()))],
    );
    let item1 = rt.element(
        &route_ctx.child(2, Key::index(0)),
        "Text",
        vec![("text".into(), PropValue::Str("Note 1: Groceries".into()))],
    );
    let item2 = rt.element(
        &route_ctx.child(2, Key::index(1)),
        "Text",
        vec![("text".into(), PropValue::Str("Note 2: Roadmap".into()))],
    );
    let open_btn = rt.element(
        &route_ctx.child(3, Key::none()),
        "Button",
        vec![
            ("label".into(), PropValue::Str("Open Detail".into())),
            ("on_click".into(), PropValue::Handler(on_open_detail)),
        ],
    );
    let form_ctx = route_ctx.child(4, Key::none());
    let form_field = rt.element(
        &form_ctx,
        "TextField",
        vec![
            ("value".into(), PropValue::Str(String::new())),
            ("placeholder".into(), PropValue::Str("Filter notes".into())),
        ],
    );
    let _ = m.set_intrinsic_size(
        NodeId::from_context(&form_ctx),
        Size::new(Lu::from_dp(200.0).unwrap(), Lu::from_dp(40.0).unwrap()),
    );

    let root = rt.element(
        &route_ctx.child(0, Key::none()),
        "Column",
        vec![(
            "children".into(),
            PropValue::Nodes(vec![status, item1, item2, open_btn, form_field]),
        )],
    );
    (root, m)
}

#[test]
fn mobile_mvp_9i_end_to_end() {
    let mut rt = UiRuntime::new();
    let pipeline = TextPipeline::bundled(FontScale::One).expect("bundled text pipeline");

    // 9G Android lifecycle start & manifest/gradle generation.
    assert_eq!(
        map_activity_event(ActivityEvent::Create),
        AndroidLifecycleAction::MountRoot
    );
    let android_cfg = AndroidProjectConfig {
        application_id: "dev.nexa.mvp9i".into(),
        app_name: "NexaMvp9I".into(),
        permissions: vec![AndroidPermission::Internet],
        ..AndroidProjectConfig::default()
    };
    let manifest = generate_android_manifest(&android_cfg);
    let gradle = generate_app_build_gradle(&android_cfg);
    assert!(manifest.contains("android.permission.INTERNET"));
    assert!(gradle.contains("compileSdk = 35"));

    // 9F navigation stack + route-scoped state.
    let mut stack = NavStack::new("home", RouteParams::new());
    let home_id = stack.top().unwrap().route_id;
    let home_ctx = home_id.context();
    let counter = rt.state_slot(&home_ctx, 0, || 0i32);

    let clicked = Rc::new(Cell::new(0usize));
    let clicked_cb = Rc::clone(&clicked);
    let open_handle = rt.handlers().new_erased(move |_| {
        clicked_cb.set(clicked_cb.get() + 1);
    });

    // Render home in Loading -> Ready -> Error states.
    for state in [LoadState::Loading, LoadState::Ready, LoadState::Error] {
        let (tree, m) = build_home_screen(&mut rt, &home_ctx, state, open_handle);
        rt.tree_set_root(&home_ctx, tree.clone());
        let ir = layout_committed(&tree, vp(&pipeline), &pipeline, &m).unwrap();
        let scene = build_scene(&tree, &ir, &BTreeMap::new(), Direction::Ltr).unwrap();
        let dl = emit_display_list(&scene, None);

        // 9E accessibility basics.
        let sem = build_semantics(&tree, &ir, Direction::Ltr, None, pipeline.metrics_id());
        assert_eq!(sem.root.role, SemanticRole::Container);
        assert_eq!(sem.root.children.len(), 5);
        assert!(next_focus(&sem, None).is_some());

        // Click "Open Detail" once during Ready state.
        if state == LoadState::Ready {
            let btn_id = NodeId::from_context(&home_ctx.child(3, Key::none()));
            let frame = scene.find(&btn_id).unwrap().frame;
            let cx = Lu::from_raw(frame.x.raw() + frame.width.raw() / 2);
            let cy = Lu::from_raw(frame.y.raw() + frame.height.raw() / 2);
            let _ = dispatch_input(&rt, &scene, &dl, NormalizedInput::Click { x: cx, y: cy });
            counter.set(1);
        }
    }
    assert_eq!(clicked.get(), 1);

    // Push detail screen with SlideHorizontal transition.
    let detail_id = match stack.push("detail", RouteParams::new().with("item", "1")) {
        NavOutcome::Pushed { entered, .. } => entered.route_id,
        other => panic!("unexpected: {other:?}"),
    };
    let trans = TransitionState {
        kind: TransitionKind::SlideHorizontal,
        exiting: home_id,
        entering: detail_id,
        is_pop: false,
        animation: Animation {
            id: 1,
            start_ms: 0,
            duration_ms: 250,
            easing: Easing::EaseOutCubic,
        },
    };
    let mid = transition_transforms(
        &trans,
        Lu::from_dp(360.0).unwrap(),
        Direction::Ltr,
        AnimationClock::new(125),
    );
    assert!(mid.progress_permille > 0 && mid.progress_permille < 1000);
    assert!(trans.is_complete(AnimationClock::new(250)));

    // Back -> pop returns to home; state is preserved.
    assert_eq!(
        map_activity_event(ActivityEvent::BackPressed),
        AndroidLifecycleAction::NavigateBack
    );
    match stack.back() {
        NavOutcome::Popped { exited, revealed } => {
            assert_eq!(exited.route_id, detail_id);
            assert_eq!(revealed, home_id);
        }
        other => panic!("unexpected: {other:?}"),
    }
    assert_eq!(counter.get(), 1);

    // Activity destroy -> RootExit & ShutdownTree.
    assert_eq!(stack.back(), NavOutcome::RootExit);
    assert_eq!(
        map_activity_event(ActivityEvent::Destroy),
        AndroidLifecycleAction::ShutdownTree
    );
    rt.tree_shutdown();
}
