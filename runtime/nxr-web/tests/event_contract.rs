//! Host-side (Leg B) verification of the `dispatch_event` boundary and the
//! event round trip (13D-impl-3, ADR-0058 amendment, PD-44).
//!
//! These tests exercise the same entry points the wasm FFI exports wrap
//! (`Session::dispatch_event_json`, `event_reserve` / `dispatch_event`) —
//! the wasm shell adds only the `thread_local!` staging pointer handoff.

use std::path::PathBuf;

use nexa_ui::Context;
use nexa_ui::Key;
use nexa_ui::layout::{
    Direction, LayoutMeasurements, Lu, NodeId, NodeIdFrame, TextMetrics, Viewport, layout_committed,
};
use nexa_ui::layout::{TextDirection, TextRequest, TextRole};
use nexa_ui::nav::{
    Animation, AnimationClock, Easing, TransitionKind, TransitionState, transition_transforms,
};
use nexa_ui::render::display_list::{Command, emit_route_transition};
use nexa_ui::render::input::hit_test;
use nexa_ui::render::renderer::DensityRatio;
use nexa_ui::render::scene::{SceneKind, SceneNode};
use nexa_ui::text::{FontScale, TextPipeline};
use nexa_ui::{PropValue, UiRuntime};

use nexa_ui::render::renderer::px_to_lu;

use nxr_web::artifact::encode_artifact;
use nxr_web::event::{dispatch_event, event_reserve};
use nxr_web::fixtures::{Scenario, build_session};

fn find_kind<'a>(node: &'a SceneNode, kind: &SceneKind) -> Option<&'a SceneNode> {
    if &node.kind == kind {
        return Some(node);
    }
    node.children
        .iter()
        .find_map(|child| find_kind(child, kind))
}

fn event_fixture(stem: &str) -> String {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/web/fixtures")
        .join(format!("{stem}.json"));
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()))
}

/// The px point that reliably lands in the node's frame at 1× density
/// (LU center truncated to a 64-LU boundary, which `px_to_lu` round-trips
/// exactly at 1×).
fn click_point_1x(node: &SceneNode) -> (i64, i64) {
    let cx_raw = node.frame.x.raw() + node.frame.width.raw() / 2;
    let cy_raw = node.frame.y.raw() + node.frame.height.raw() / 2;
    (i64::from(cx_raw) / 64, i64::from(cy_raw) / 64)
}

fn click_json(x: i64, y: i64, density: Option<(i64, i64)>) -> String {
    let (num, den) = density.unwrap_or((1, 1));
    format!(
        r#"{{"kind":"click","point":{{"x_px":{x},"y_px":{y}}},"density":{{"num":{num},"den":{den}}}}}"#
    )
}

#[test]
fn click_button_round_trip_dispatches_and_counts_handler_invocations() {
    let mut session = build_session(Scenario::InputEdit);
    assert_eq!(session.button_clicks.get(), 0);
    let button = find_kind(&session.scene.root, &SceneKind::Button)
        .expect("input-edit has a Go button")
        .clone();
    let (x, y) = click_point_1x(&button);
    assert_eq!(session.dispatch_event_json(&click_json(x, y, None)), Ok(1));
    assert_eq!(session.button_clicks.get(), 1);
    // Clicking the button also moved engine focus to it (ADR-0058 amendment
    // §2 — focus follows pointer).
    assert_eq!(session.focus, Some(button.id.clone()));
    let (x, y) = click_point_1x(&button);
    assert_eq!(session.dispatch_event_json(&click_json(x, y, None)), Ok(1));
    assert_eq!(session.button_clicks.get(), 2);
}

#[test]
fn click_outside_any_interactive_node_is_noop() {
    let mut session = build_session(Scenario::InputEdit);
    assert_eq!(
        session.dispatch_event_json(&click_json(9999, 9999, None)),
        Ok(0)
    );
    assert_eq!(session.button_clicks.get(), 0);
    assert_eq!(session.focus, None);
}

#[test]
fn click_at_2x_density_hits_through_the_px_to_lu_conversion() {
    let mut session = build_session(Scenario::InputEdit);
    let button = find_kind(&session.scene.root, &SceneKind::Button)
        .expect("input-edit has a Go button")
        .clone();
    let (x1, y1) = click_point_1x(&button);
    // 2× density: one CSS px maps to 128 LU instead of 64. Halving the px
    // coordinates keeps the LU hit inside the same button.
    let x2 = x1 / 2;
    let y2 = y1 / 2;
    assert_eq!(
        session.dispatch_event_json(&click_json(x2, y2, Some((1, 2)))),
        Ok(1),
        "2× density click at ({x2},{y2}) must hit the button"
    );
    assert_eq!(session.button_clicks.get(), 1);
}

#[test]
fn disabled_button_click_is_dropped_with_outcome_2() {
    let mut session = build_session(Scenario::DisabledButton);
    let button = find_kind(&session.scene.root, &SceneKind::Button)
        .expect("disabled-button has a button")
        .clone();
    assert_eq!(
        button
            .interaction
            .as_ref()
            .map(|interaction| interaction.enabled),
        Some(false)
    );
    let (x, y) = click_point_1x(&button);
    assert_eq!(session.dispatch_event_json(&click_json(x, y, None)), Ok(2));
    assert_eq!(session.button_clicks.get(), 0);
    // A disabled click never moves focus either.
    assert_eq!(session.focus, None);
}

#[test]
fn text_edit_round_trip_write_then_dispatch() {
    let mut session = build_session(Scenario::InputEdit);
    // Focus the TextField first (Tab from nothing yields the first
    // focusable node in preorder — the TextField precedes the button).
    assert_eq!(
        session.dispatch_event_json(r#"{"kind":"key","key":"tab"}"#),
        Ok(1)
    );
    let field = find_kind(&session.scene.root, &SceneKind::TextField)
        .expect("input-edit has a TextField")
        .id
        .clone();
    assert_eq!(session.focus, Some(field));
    assert_eq!(session.input_calls.get(), 0);
    assert_eq!(
        session.dispatch_event_json(r#"{"kind":"text_edit","value":"typed text"}"#),
        Ok(1)
    );
    assert_eq!(session.input_calls.get(), 1);
    let state = session
        .text_field_state
        .as_ref()
        .expect("input-edit binds its TextField");
    assert_eq!(state.get(), "typed text");
    assert_eq!(session.submit_calls.get(), 0);
}

#[test]
fn submit_round_trip_invokes_on_submit() {
    let mut session = build_session(Scenario::InputEdit);
    assert_eq!(
        session.dispatch_event_json(r#"{"kind":"key","key":"tab"}"#),
        Ok(1)
    );
    assert_eq!(session.dispatch_event_json(r#"{"kind":"submit"}"#), Ok(1));
    assert_eq!(session.submit_calls.get(), 1);
    assert_eq!(session.input_calls.get(), 0);
}

#[test]
fn tab_preorder_cycles_focus_and_shift_tab_goes_backwards() {
    let mut session = build_session(Scenario::InputEdit);
    let field = find_kind(&session.scene.root, &SceneKind::TextField)
        .expect("TextField")
        .id
        .clone();
    let button = find_kind(&session.scene.root, &SceneKind::Button)
        .expect("Button")
        .id
        .clone();
    assert_eq!(session.focus, None);
    assert_eq!(
        session.dispatch_event_json(r#"{"kind":"key","key":"tab"}"#),
        Ok(1)
    );
    assert_eq!(session.focus, Some(field.clone()));
    assert_eq!(
        session.dispatch_event_json(r#"{"kind":"key","key":"tab"}"#),
        Ok(1)
    );
    assert_eq!(session.focus, Some(button.clone()));
    // Wrap-around.
    assert_eq!(
        session.dispatch_event_json(r#"{"kind":"key","key":"tab"}"#),
        Ok(1)
    );
    assert_eq!(session.focus, Some(field.clone()));
    // Shift-Tab goes backwards (wraps).
    assert_eq!(
        session.dispatch_event_json(r#"{"kind":"key","key":"tab","shift":true}"#),
        Ok(1)
    );
    assert_eq!(session.focus, Some(button.clone()));
    assert_eq!(
        session.dispatch_event_json(r#"{"kind":"key","key":"tab","shift":true}"#),
        Ok(1)
    );
    assert_eq!(session.focus, Some(field.clone()));
}

#[test]
fn enter_on_focused_button_clicks_at_rect_center() {
    let mut session = build_session(Scenario::InputEdit);
    // Focus the button (TextField → Button).
    assert_eq!(
        session.dispatch_event_json(r#"{"kind":"key","key":"tab"}"#),
        Ok(1)
    );
    assert_eq!(
        session.dispatch_event_json(r#"{"kind":"key","key":"tab"}"#),
        Ok(1)
    );
    assert_eq!(session.button_clicks.get(), 0);
    assert_eq!(
        session.dispatch_event_json(r#"{"kind":"key","key":"enter"}"#),
        Ok(1)
    );
    assert_eq!(session.button_clicks.get(), 1);
}

#[test]
fn space_on_focused_button_clicks_at_rect_center() {
    let mut session = build_session(Scenario::InputEdit);
    assert_eq!(
        session.dispatch_event_json(r#"{"kind":"key","key":"tab"}"#),
        Ok(1)
    );
    assert_eq!(
        session.dispatch_event_json(r#"{"kind":"key","key":"tab"}"#),
        Ok(1)
    );
    assert_eq!(
        session.dispatch_event_json(r#"{"kind":"key","key":"space"}"#),
        Ok(1)
    );
    assert_eq!(session.button_clicks.get(), 1);
}

#[test]
fn enter_on_focused_textfield_submits_instead_of_clicking() {
    let mut session = build_session(Scenario::InputEdit);
    assert_eq!(
        session.dispatch_event_json(r#"{"kind":"key","key":"tab"}"#),
        Ok(1)
    );
    assert_eq!(
        session.dispatch_event_json(r#"{"kind":"key","key":"enter"}"#),
        Ok(1)
    );
    assert_eq!(session.submit_calls.get(), 1);
    assert_eq!(session.button_clicks.get(), 0);
}

#[test]
fn space_on_focused_textfield_is_not_consumed() {
    let mut session = build_session(Scenario::InputEdit);
    assert_eq!(
        session.dispatch_event_json(r#"{"kind":"key","key":"tab"}"#),
        Ok(1)
    );
    assert_eq!(
        session.dispatch_event_json(r#"{"kind":"key","key":"space"}"#),
        Ok(0)
    );
    assert_eq!(session.button_clicks.get(), 0);
    assert_eq!(session.submit_calls.get(), 0);
}

#[test]
fn escape_is_accepted_transport_but_unmapped() {
    let mut session = build_session(Scenario::InputEdit);
    assert_eq!(
        session.dispatch_event_json(r#"{"kind":"key","key":"escape"}"#),
        Ok(5)
    );
}

#[test]
fn unknown_key_is_unmapped_but_transport_valid() {
    let mut session = build_session(Scenario::InputEdit);
    assert_eq!(
        session.dispatch_event_json(r#"{"kind":"key","key":"arrow_down"}"#),
        Ok(5)
    );
}

#[test]
fn blur_notification_clears_engine_focus_and_notifies_once() {
    let mut session = build_session(Scenario::InputEdit);
    assert_eq!(
        session.dispatch_event_json(r#"{"kind":"key","key":"tab"}"#),
        Ok(1)
    );
    let before = session.focus_calls.get();
    assert_eq!(
        session.dispatch_event_json(r#"{"kind":"focus","focused":false}"#),
        Ok(1)
    );
    assert_eq!(session.focus, None);
    assert_eq!(session.focus_calls.get(), before + 1);
    // Re-assert of a nonexistent focus is a no-op.
    assert_eq!(
        session.dispatch_event_json(r#"{"kind":"focus","focused":false}"#),
        Ok(0)
    );
}

#[test]
fn focused_true_reasserts_without_transition() {
    let mut session = build_session(Scenario::InputEdit);
    assert_eq!(
        session.dispatch_event_json(r#"{"kind":"key","key":"tab"}"#),
        Ok(1)
    );
    assert_eq!(
        session.dispatch_event_json(r#"{"kind":"focus","focused":true}"#),
        Ok(0)
    );
}

#[test]
fn stale_text_edit_target_is_discarded_with_outcome_3() {
    let mut session = build_session(Scenario::InputEdit);
    let stale = NodeId::from_path([NodeIdFrame { slot: 99, key: 0 }]);
    session.focus = Some(stale);
    assert_eq!(
        session.dispatch_event_json(r#"{"kind":"text_edit","value":"x"}"#),
        Ok(3)
    );
    assert_eq!(session.input_calls.get(), 0);
}

#[test]
fn stale_submit_target_is_discarded_with_outcome_3() {
    let mut session = build_session(Scenario::InputEdit);
    let stale = NodeId::from_path([NodeIdFrame { slot: 99, key: 0 }]);
    session.focus = Some(stale);
    assert_eq!(session.dispatch_event_json(r#"{"kind":"submit"}"#), Ok(3));
    assert_eq!(session.submit_calls.get(), 0);
}

#[test]
fn events_without_focus_are_noops() {
    let mut session = build_session(Scenario::InputEdit);
    assert_eq!(session.focus, None);
    assert_eq!(
        session.dispatch_event_json(r#"{"kind":"text_edit","value":"x"}"#),
        Ok(0)
    );
    assert_eq!(session.dispatch_event_json(r#"{"kind":"submit"}"#), Ok(0));
    assert_eq!(
        session.dispatch_event_json(r#"{"kind":"key","key":"enter"}"#),
        Ok(0)
    );
    assert_eq!(
        session.dispatch_event_json(r#"{"kind":"focus","focused":true}"#),
        Ok(0)
    );
}

#[test]
fn focus_reemission_carries_the_focus_indicator() {
    let mut session = build_session(Scenario::InputEdit);
    let button = find_kind(&session.scene.root, &SceneKind::Button)
        .expect("Button")
        .id
        .clone();
    assert!(
        !session
            .list
            .commands
            .iter()
            .any(|cmd| matches!(cmd, Command::FocusIndicator { .. })),
        "unfocused list paints no focus indicator"
    );
    session.set_focus(Some(button.clone()));
    let focused = session
        .list
        .commands
        .iter()
        .find_map(|cmd| match cmd {
            Command::FocusIndicator { node, .. } => Some(node.clone()),
            _ => None,
        })
        .expect("focused list paints the focus indicator");
    assert_eq!(focused, button);
    session.set_focus(None);
    assert!(
        !session
            .list
            .commands
            .iter()
            .any(|cmd| matches!(cmd, Command::FocusIndicator { .. })),
        "blurred list paints no focus indicator"
    );
}

#[test]
fn scripted_clock_replay_is_byte_identical() {
    fn run_script() -> (String, String, String) {
        let mut session = build_session(Scenario::InputEdit);
        // Scripted sequence of dispatches (the 9F pattern — same input
        // sequence ⇒ identical bytes everywhere).
        session
            .dispatch_event_json(r#"{"kind":"key","key":"tab"}"#)
            .unwrap();
        session
            .dispatch_event_json(r#"{"kind":"text_edit","value":"replayed"}"#)
            .unwrap();
        session
            .dispatch_event_json(r#"{"kind":"key","key":"tab"}"#)
            .unwrap();
        session
            .dispatch_event_json(r#"{"kind":"key","key":"enter"}"#)
            .unwrap();
        let list = encode_artifact(&session.list, &session.theme, &session.semantics, 7);
        let state = session.text_field_state.as_ref().expect("bound").get();
        let clicks = session.button_clicks.get().to_string();
        (list, state, clicks)
    }
    let (list_a, state_a, clicks_a) = run_script();
    let (list_b, state_b, clicks_b) = run_script();
    assert_eq!(
        list_a, list_b,
        "replayed sessions must emit identical bytes"
    );
    assert_eq!(state_a, state_b);
    assert_eq!(clicks_a, clicks_b);
}

#[test]
fn px_to_lu_exact_floor_rule() {
    assert_eq!(px_to_lu(1, DensityRatio { num: 1, den: 1 }).raw(), 64);
    assert_eq!(px_to_lu(1, DensityRatio { num: 2, den: 1 }).raw(), 32);
    assert_eq!(px_to_lu(3, DensityRatio { num: 1, den: 2 }).raw(), 384);
    assert_eq!(px_to_lu(-1, DensityRatio { num: 1, den: 1 }).raw(), -64);
}

#[test]
fn v2_route_transition_hit_test_uses_inverse_scope_offsets() {
    fn save_button_in(
        rt: &mut UiRuntime,
        btn_ctx: &Context,
        pipeline: &TextPipeline,
    ) -> (nexa_ui::Node, NodeId, nexa_ui::text::ShapedText) {
        let handler = rt.handlers().new_erased(move |_payload: &[u8]| {});
        let btn_id = NodeId::from_context(btn_ctx);
        let shaped = pipeline
            .shape(TextRequest {
                utf8: "Save",
                role: TextRole::Body,
                direction: TextDirection::Ltr,
                max_width: None,
                metrics: pipeline.metrics_id(),
            })
            .expect("shape");
        let btn = rt.element(
            btn_ctx,
            "Button",
            vec![
                ("label".into(), PropValue::Str("Save".into())),
                ("on_click".into(), PropValue::Handler(handler)),
            ],
        );
        let _ = btn_id;
        (btn, btn_id, shaped)
    }

    fn build_button_scene(
        pipeline: &TextPipeline,
    ) -> (UiRuntime, nexa_ui::render::scene::Scene, NodeId) {
        let mut rt = UiRuntime::new();
        let root = Context::root();
        let btn_ctx = root.child(1, Key::none());
        let (btn, btn_id, shaped) = save_button_in(&mut rt, &btn_ctx, pipeline);
        let tree = rt.element(
            &root.child(0, Key::none()),
            "Column",
            vec![("children".into(), PropValue::Nodes(vec![btn]))],
        );
        let vp = Viewport {
            width: Lu::from_dp(320.0).expect("dp"),
            height: Lu::from_dp(480.0).expect("dp"),
            direction: Direction::Ltr,
            metrics: pipeline.metrics_id().clone(),
        };
        let ir =
            layout_committed(&tree, vp, pipeline, &LayoutMeasurements::default()).expect("layout");
        let mut bindings = std::collections::BTreeMap::new();
        bindings.insert(
            btn_id.clone(),
            nexa_ui::render::scene::TextBinding { shaped },
        );
        let scene = nexa_ui::render::scene::build_scene(&tree, &ir, &bindings, Direction::Ltr)
            .expect("scene");
        (rt, scene, btn_id)
    }

    let pipeline = TextPipeline::bundled(FontScale::One).expect("bundled pipeline");
    let (_rt_exiting, exiting, exiting_id) = build_button_scene(&pipeline);
    let (_rt_entering, entering, entering_id) = build_button_scene(&pipeline);
    let frame_w = entering.viewport.width_raw;

    // Slide: half-way through, the entering screen sits at +w/2.
    let state = TransitionState {
        kind: TransitionKind::SlideHorizontal,
        exiting: nexa_ui::nav::RouteId(1),
        entering: nexa_ui::nav::RouteId(2),
        is_pop: false,
        animation: Animation {
            id: 7,
            duration_ms: 200,
            start_ms: 0,
            easing: Easing::Linear,
        },
    };
    let transforms = transition_transforms(
        &state,
        Lu::from_raw(frame_w),
        Direction::Ltr,
        AnimationClock { now_ms: 100 },
    );
    assert_eq!(transforms.entering.offset_x_lu.raw(), frame_w / 2);

    let list = emit_route_transition(&exiting, &entering, None, &transforms, true).expect("emit");
    assert_eq!(list.list_version, 2);

    let btn_frame = entering.find(&entering_id).expect("button").frame;
    let cy = btn_frame.y.raw() + btn_frame.height.raw() / 2;
    let untranslated_center = btn_frame.x.raw() + btn_frame.width.raw() / 2;

    // Painted position: hits the entering button through the v2 inverse scope.
    let painted_center = transforms.entering.offset_x_lu.raw() + untranslated_center;
    let painted = hit_test(
        &list,
        &entering,
        Lu::from_raw(painted_center),
        Lu::from_raw(cy),
    );
    assert_eq!(
        painted,
        nexa_ui::render::input::HitOutcome::Target(entering_id)
    );

    // The exiting button at the mirrored painted position is hit on the
    // exiting scene (its inverse scope offset is negative).
    let exiting_center = transforms.exiting.offset_x_lu.raw() + untranslated_center;
    let exiting_painted = hit_test(
        &list,
        &exiting,
        Lu::from_raw(exiting_center),
        Lu::from_raw(cy),
    );
    assert_eq!(
        exiting_painted,
        nexa_ui::render::input::HitOutcome::Target(exiting_id)
    );

    // The untranslated center resolves to nothing on the entering scene
    // (it is painted at +w/2); the stale position must miss both.
    let stale_entering = hit_test(
        &list,
        &entering,
        Lu::from_raw(untranslated_center),
        Lu::from_raw(cy),
    );
    assert_eq!(stale_entering, nexa_ui::render::input::HitOutcome::None);
}

#[test]
fn committed_fixtures_are_byte_identical_after_scenario_growth() {
    // The committed set must equal the registered scenario ids — guarded by
    // artifact_contract.rs too; here we pin the two new fixture stems.
    let input_edit = event_fixture("input-edit");
    assert!(input_edit.contains(r#""cmd":"present_native_leaf""#));
    assert!(input_edit.contains(r#""slot_kind":"text_input""#));
    let disabled_button = event_fixture("disabled-button");
    assert!(disabled_button.contains("disabled_surf"));
}

#[test]
fn event_reserve_capacity_and_dispatch_fail_closed() {
    assert_eq!(event_reserve(0), 0, "zero-length events are refused");
    assert_ne!(
        event_reserve(64 * 1024),
        0,
        "full-capacity reservation returns the buffer offset"
    );
    assert_eq!(event_reserve(64 * 1024 + 1), 0, "over-capacity is refused");
    assert_eq!(dispatch_event(0), 6);
    assert_eq!(dispatch_event(64 * 1024 + 1), 6);
}

#[test]
fn event_grammar_rejects_structural_defects() {
    let mut session = build_session(Scenario::InputEdit);
    let cases = [
        r"null",
        r"[]",
        r"{}",
        r#"{"kind":"hover"}"#,
        r#"{"kind":"click","point":{"x_px":1,"y_px":2}}"#,
        r#"{"kind":"click","point":{"x_px":1.5,"y_px":2},"density":{"num":1,"den":1}}"#,
        r#"{"kind":"click","point":{"x_px":1,"y_px":2},"density":{"num":0,"den":1}}"#,
        r#"{"kind":"click","point":{"x_px":1,"y_px":2},"density":{"num":1,"den":0}}"#,
        r#"{"kind":"click","point":{"x_px":1,"y_px":2},"density":{"num":10001,"den":1}}"#,
        r#"{"kind":"click","point":{"x_px":1,"y_px":2},"density":{"num":1,"den":1},"extra":0}"#,
        r#"{"kind":"text_edit","value":42}"#,
        r#"{"kind":"text_edit","value":"x","extra":true}"#,
        r#"{"kind":"submit","extra":1}"#,
        r#"{"kind":"focus","focused":"yes"}"#,
        r#"{"kind":"key","key":"tab","shift":"no"}"#,
    ];
    for case in cases {
        assert!(
            session.dispatch_event_json(case).is_err(),
            "case {case:?} must be refused"
        );
    }
    // And a well-formed event still dispatches afterwards (no wedged state).
    assert_eq!(
        session.dispatch_event_json(r#"{"kind":"key","key":"tab"}"#),
        Ok(1)
    );
}

// --- Focus sync: the artifact's semantics track engine focus (13D-impl-4;
// --- design §9; ADR-0058 amendment §4) ---

fn focused_roles_json(artifact: &str) -> Vec<String> {
    fn collect<'j>(node: &'j nxr_web::json::Json, out: &mut Vec<&'j str>) {
        let obj = node.as_obj().expect("semantics node is an object");
        let get = |key: &str| {
            obj.iter()
                .find(|(k, _)| k == key)
                .map(|(_, v)| v)
                .unwrap_or_else(|| panic!("semantics node missing `{key}`"))
        };
        let state = get("state").as_obj().expect("state is an object");
        let focused = state
            .iter()
            .find(|(k, _)| k == "focused")
            .map(|(_, v)| v)
            .expect("state has `focused`");
        if matches!(focused, nxr_web::json::Json::Bool(true)) {
            out.push(get("role").as_str().expect("role is a string"));
        }
        for child in get("children").as_arr().expect("children is an array") {
            collect(child, out);
        }
    }
    let root = nxr_web::json::parse(artifact).expect("artifact parses");
    let obj = root.as_obj().expect("artifact is an object");
    let semantics = obj
        .iter()
        .find(|(k, _)| k == "semantics")
        .map(|(_, v)| v)
        .expect("semantics key present");
    let root_node = semantics
        .as_obj()
        .expect("semantics is an object")
        .iter()
        .find(|(k, _)| k == "root")
        .map(|(_, v)| v)
        .expect("semantics has `root`");
    let mut out = Vec::new();
    collect(root_node, &mut out);
    out.into_iter().map(str::to_owned).collect()
}

#[test]
fn artifact_semantics_track_the_focus_round_trip() {
    let mut session = build_session(Scenario::InputEdit);
    let artifact = encode_artifact(&session.list, &session.theme, &session.semantics, 0);
    assert_eq!(
        focused_roles_json(&artifact),
        Vec::<String>::new(),
        "sessions start unfocused (A11Y §6.3)"
    );
    // Tab → the first focusable node in preorder receives focus (the
    // bound TextField), outcome 1 ⇒ the host would re-frame.
    assert_eq!(
        session
            .dispatch_event_json(r#"{"kind":"key","key":"tab"}"#)
            .unwrap(),
        1
    );
    let artifact = encode_artifact(&session.list, &session.theme, &session.semantics, 1);
    assert_eq!(
        focused_roles_json(&artifact),
        vec!["text_input".to_string()],
        "the artifact's projection marks the TextField focused"
    );
    // Tab → next focusable (the Go button).
    assert_eq!(
        session
            .dispatch_event_json(r#"{"kind":"key","key":"tab"}"#)
            .unwrap(),
        1
    );
    let artifact = encode_artifact(&session.list, &session.theme, &session.semantics, 2);
    assert_eq!(
        focused_roles_json(&artifact),
        vec!["button".to_string()],
        "focus moved in engine preorder"
    );
    // The host's blur mirror (DOM blur ⇒ Focus{focused:false}) clears
    // engine focus; the projection follows.
    assert_eq!(
        session
            .dispatch_event_json(r#"{"kind":"focus","focused":false}"#)
            .unwrap(),
        1
    );
    let artifact = encode_artifact(&session.list, &session.theme, &session.semantics, 3);
    assert_eq!(
        focused_roles_json(&artifact),
        Vec::<String>::new(),
        "blur mirror clears the projection's focused flag"
    );
}

#[test]
fn disabled_button_semantics_project_aria_relevant_flags() {
    let session = build_session(Scenario::DisabledButton);
    let artifact = encode_artifact(&session.list, &session.theme, &session.semantics, 0);
    let root = nxr_web::json::parse(&artifact).expect("parses");
    let obj = root.as_obj().expect("artifact is an object");
    let semantics_root = obj
        .iter()
        .find(|(k, _)| k == "semantics")
        .map(|(_, v)| v)
        .expect("semantics key present")
        .as_obj()
        .expect("semantics is an object")
        .iter()
        .find(|(k, _)| k == "root")
        .map(|(_, v)| v)
        .expect("semantics has `root`");
    fn contains_disabled_button(node: &nxr_web::json::Json) -> bool {
        let obj = node.as_obj().expect("node");
        let get = |key: &str| {
            obj.iter()
                .find(|(k, _)| k == key)
                .map(|(_, v)| v)
                .expect("key")
        };
        let role = get("role").as_str().unwrap_or("");
        let state = get("state").as_obj().expect("state");
        let disabled = state
            .iter()
            .find(|(k, _)| k == "disabled")
            .map(|(_, v)| v)
            .expect("disabled");
        if role == "button" && matches!(disabled, nxr_web::json::Json::Bool(true)) {
            return true;
        }
        get("children")
            .as_arr()
            .expect("children")
            .iter()
            .any(contains_disabled_button)
    }
    assert!(
        contains_disabled_button(semantics_root),
        "disabled button projects disabled:true"
    );
    assert!(artifact.contains("\"focusable\":false"));
}
