use std::cell::RefCell;
use std::rc::Rc;

use crate::layout::{Direction, Lu};
use crate::nav::animation::{
    Animation, AnimationClock, Easing, PERMILLE_MAX, TransitionKind, TransitionState, lerp_i32,
    step_progress_permille, transition_transforms,
};
use crate::nav::stack::{NavOutcome, NavStack, RouteId, RouteParams};
use crate::{HookKind, PropValue, UiRuntime};

#[test]
fn nav_stack_push_pop_replace_back_and_params() {
    let mut stack = NavStack::new("home", RouteParams::new().with("tab", "main"));
    assert_eq!(stack.len(), 1);
    assert_eq!(stack.top().unwrap().route_name, "home");
    assert_eq!(stack.top().unwrap().params.get("tab"), Some("main"));
    let home_id = stack.top().unwrap().route_id;

    // Push detail.
    let pushed = stack.push("detail", RouteParams::new().with("id", "42"));
    let detail_id = match pushed {
        NavOutcome::Pushed { entered, covered } => {
            assert_eq!(covered, Some(home_id));
            assert_eq!(entered.route_name, "detail");
            assert_eq!(entered.params.get("id"), Some("42"));
            entered.route_id
        }
        other => panic!("unexpected: {other:?}"),
    };
    assert_ne!(home_id, detail_id);
    assert_eq!(stack.len(), 2);

    // Replace detail with settings.
    let replaced = stack.replace("settings", RouteParams::new());
    let settings_id = match replaced {
        NavOutcome::Replaced { exited, entered } => {
            assert_eq!(exited.route_id, detail_id);
            assert_eq!(entered.route_name, "settings");
            entered.route_id
        }
        other => panic!("unexpected: {other:?}"),
    };
    assert_ne!(settings_id, detail_id);

    // Back == pop -> reveals home.
    match stack.back() {
        NavOutcome::Popped { exited, revealed } => {
            assert_eq!(exited.route_id, settings_id);
            assert_eq!(revealed, home_id);
        }
        other => panic!("unexpected: {other:?}"),
    }
    assert_eq!(stack.len(), 1);

    // Back at root signals RootExit (never panics).
    assert_eq!(stack.back(), NavOutcome::RootExit);
}

#[test]
fn same_route_pushed_twice_has_distinct_context_and_state() {
    let mut stack = NavStack::new("item", RouteParams::new());
    let id1 = stack.top().unwrap().route_id;
    let id2 = match stack.push("item", RouteParams::new()) {
        NavOutcome::Pushed { entered, .. } => entered.route_id,
        other => panic!("unexpected: {other:?}"),
    };
    assert_ne!(id1, id2);
    assert_ne!(id1.context(), id2.context());

    let mut rt = UiRuntime::new();
    let s1 = rt.state_slot(&id1.context(), 0, || 1i32);
    let s2 = rt.state_slot(&id2.context(), 0, || 2i32);
    s1.set(100);
    assert_eq!(s1.get(), 100);
    assert_eq!(s2.get(), 2);
}

#[test]
fn state_preservation_across_push_pop_and_unmount_on_pop() {
    let mut rt = UiRuntime::new();
    let mut stack = NavStack::new("home", RouteParams::new());
    let home_ctx = stack.top().unwrap().route_id.context();

    let home_state = rt.state_slot(&home_ctx, 0, || 7i32);
    home_state.set(42);
    let log = Rc::new(RefCell::new(Vec::<&'static str>::new()));

    // Push detail and mount its hook.
    let detail_ctx = match stack.push("detail", RouteParams::new()) {
        NavOutcome::Pushed { entered, .. } => entered.route_id.context(),
        other => panic!("unexpected: {other:?}"),
    };
    let log_cb = Rc::clone(&log);
    rt.hook_unmount(&detail_ctx, move || {
        log_cb.borrow_mut().push("detail_unmount")
    });
    let _detail_node = rt.element(
        &detail_ctx,
        "Text",
        vec![("text".into(), PropValue::Str("detail".into()))],
    );

    // Pop detail -> unmount hook runs and clears; home state is preserved.
    let popped = stack.pop();
    assert!(matches!(popped, NavOutcome::Popped { .. }));
    rt.hook_invoke(&detail_ctx, HookKind::Unmount);
    rt.hook_clear(&detail_ctx, HookKind::Unmount);

    assert_eq!(*log.borrow(), vec!["detail_unmount"]);
    assert!(!rt.hook_registered(&detail_ctx, HookKind::Unmount));
    assert_eq!(home_state.get(), 42);
}

#[test]
fn animation_timing_is_deterministic_integer_only() {
    let anim = Animation {
        id: 1,
        start_ms: 100,
        duration_ms: 200,
        easing: Easing::Linear,
    };
    assert_eq!(step_progress_permille(anim, AnimationClock::new(100)), 0);
    assert_eq!(step_progress_permille(anim, AnimationClock::new(200)), 500);
    assert_eq!(
        step_progress_permille(anim, AnimationClock::new(300)),
        PERMILLE_MAX
    );
    assert_eq!(
        step_progress_permille(anim, AnimationClock::new(999)),
        PERMILLE_MAX
    );

    let instant = Animation {
        id: 2,
        start_ms: 100,
        duration_ms: 0,
        easing: Easing::EaseOutCubic,
    };
    assert_eq!(
        step_progress_permille(instant, AnimationClock::new(100)),
        PERMILLE_MAX
    );
    assert_eq!(lerp_i32(0, 1000, 250), 250);
}

#[test]
fn transitions_none_fade_and_slide_horizontal_ltr_rtl() {
    let vw = Lu::from_dp(320.0).unwrap();
    let base = TransitionState {
        kind: TransitionKind::Fade,
        exiting: RouteId(1),
        entering: RouteId(2),
        is_pop: false,
        animation: Animation {
            id: 1,
            start_ms: 0,
            duration_ms: 200,
            easing: Easing::Linear,
        },
    };

    let t_mid = transition_transforms(&base, vw, Direction::Ltr, AnimationClock::new(100));
    assert_eq!(t_mid.entering.opacity_permille, 500);
    assert_eq!(t_mid.exiting.opacity_permille, 500);
    assert!(!base.is_complete(AnimationClock::new(100)));
    assert!(base.is_complete(AnimationClock::new(200)));

    let slide_ltr = TransitionState {
        kind: TransitionKind::SlideHorizontal,
        ..base
    };
    let s0 = transition_transforms(&slide_ltr, vw, Direction::Ltr, AnimationClock::new(0));
    let s1 = transition_transforms(&slide_ltr, vw, Direction::Ltr, AnimationClock::new(200));
    assert_eq!(s0.entering.offset_x_lu, vw);
    assert_eq!(s1.entering.offset_x_lu, Lu::ZERO);

    // RTL mirrors slide direction.
    let s0_rtl = transition_transforms(&slide_ltr, vw, Direction::Rtl, AnimationClock::new(0));
    assert_eq!(s0_rtl.entering.offset_x_lu, Lu::from_raw(-vw.raw()));
}
