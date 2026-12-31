//! Compiled-in verify scenarios (design §10.1, owner decision D5/D6:
//! fixtures under `tests/web/fixtures/`, same committed-scenario pattern as
//! the Android verify app).
//!
//! Every scenario is a pure function of its id: build the same committed
//! tree, layout, scene, display list and theme — same bytes, every time.
//! The wasm export `nxr_web_set_scenario` selects one; the committed JSON
//! fixtures consumed by the node recording-shim are the byte output of
//! [`build_scenario`] with `frame_sequence = 0` (see
//! `examples/dump_fixtures.rs`; `cargo test -p nxr-web` re-verifies the
//! committed files are byte-identical to regeneration).

use std::cell::Cell;
use std::collections::BTreeMap;
use std::rc::Rc;

use nexa_ui::a11y::{SemanticsIr, build_semantics, focus_order, next_focus, prev_focus};
use nexa_ui::layout::{
    Direction, LayoutMeasurements, Lu, NodeId, Size, TextMetrics, Viewport, layout_committed,
};
use nexa_ui::layout::{TextDirection, TextRequest, TextRole};
use nexa_ui::nav::{
    Animation, AnimationClock, Easing, TransitionKind, TransitionState, transition_transforms,
};
use nexa_ui::render::display_list::{DisplayList, emit_display_list, emit_route_transition};
use nexa_ui::render::input::{
    DispatchOutcome, HitOutcome, NormalizedInput, dispatch_input, hit_test,
};
use nexa_ui::render::renderer::px_to_lu;
use nexa_ui::render::scene::{Scene, TextBinding, build_scene};
use nexa_ui::text::{FontScale, TextPipeline};
use nexa_ui::{Context, Key, Node, PropValue, State, UiRuntime};

use crate::theme::ThemeSnapshot;

/// Result of building one scenario: the list plus the theme snapshot used
/// to paint it (and the text pipeline identity — kept for diagnostics).
/// The semantics projection accompanies every artifact (design §9).
#[derive(Clone, Debug)]
pub struct ScenarioBuild {
    /// Deterministic display list for the scenario.
    pub list: DisplayList,
    /// Theme the engine resolved tokens against.
    pub theme: ThemeSnapshot,
    /// Engine Semantics IR (A11Y §3.1), built at the scenario's initial
    /// focus — the projection the artifact carries (design §9).
    pub semantics: SemanticsIr,
}

/// The fixture set: seven impl-1 scenarios (design §12 impl-1), the four
/// impl-2 text-port scenarios (ADR-0060 amendment §5), and the two impl-3
/// input scenarios (ADR-0058 amendment §4): a bound `TextField` editing
/// session and a disabled-`Button` drop-through.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scenario {
    /// Single opaque `fill_rect` (empty-label Button — exactly one command).
    FillRect,
    /// Same painted node with a focus indicator appended (A11Y §6.4).
    FocusIndicator,
    /// Text node with no shaped binding ⇒ engine `TextPlaceholder`
    /// (RND-INV-11).
    TextPlaceholder,
    /// Text node with a shaped binding ⇒ `draw_text` carrying the additive
    /// §6.5 glyph payload (painter fail-closes it in impl-1).
    DrawText,
    /// TextField native slot ⇒ `present_native_leaf` (painter fail-closes —
    /// DOM proxy is 13D-impl-3).
    NativeSlot,
    /// Scroll-clipped subtree ⇒ balanced `push_clip`/`pop_clip` around a
    /// child `fill_rect`.
    ClipBalance,
    /// Route transition (fade, 100/200 ms) ⇒ v2 transform/opacity scope
    /// pairs with matching pops (ADR-0052).
    V2TransformOpacity,
    /// Latin text with an `ffi` ligature cluster ("office"): drawn through
    /// the impl-2 per-cluster path (ADR-0060 amendment §5).
    LigatureText,
    /// Arabic run (RTL): engine shapes it; the painter refuses it
    /// (script gate) and draws the placeholder (reason
    /// `web-unsupported-script`).
    ArabicRejection,
    /// Devanagari run: engine shapes it; the painter refuses it
    /// (script gate) and draws the placeholder.
    DevanagariPlaceholder,
    /// Mixed Latin/Hebrew LTR paragraph: the Hebrew run carries bidi
    /// level 1; the painter refuses it (level gate) and draws the
    /// placeholder.
    BiDiRejection,
    /// Bound `TextField` + `Button("Go")`: full editing round trip —
    /// ADR-0051 write-then-dispatch and focus navigation (impl-3).
    InputEdit,
    /// Disabled `Button`: hit-testing yields `HitOutcome::Disabled`;
    /// dispatch is dropped (impl-3).
    DisabledButton,
}

/// All scenarios, in stable id order (1..=13).
pub const ALL: [Scenario; 13] = [
    Scenario::FillRect,
    Scenario::FocusIndicator,
    Scenario::TextPlaceholder,
    Scenario::DrawText,
    Scenario::NativeSlot,
    Scenario::ClipBalance,
    Scenario::V2TransformOpacity,
    Scenario::LigatureText,
    Scenario::ArabicRejection,
    Scenario::DevanagariPlaceholder,
    Scenario::BiDiRejection,
    Scenario::InputEdit,
    Scenario::DisabledButton,
];

impl Scenario {
    /// Wire id used by `nxr_web_set_scenario` and the verify page.
    #[must_use]
    pub fn id(self) -> u32 {
        match self {
            Scenario::FillRect => 1,
            Scenario::FocusIndicator => 2,
            Scenario::TextPlaceholder => 3,
            Scenario::DrawText => 4,
            Scenario::NativeSlot => 5,
            Scenario::ClipBalance => 6,
            Scenario::V2TransformOpacity => 7,
            Scenario::LigatureText => 8,
            Scenario::ArabicRejection => 9,
            Scenario::DevanagariPlaceholder => 10,
            Scenario::BiDiRejection => 11,
            Scenario::InputEdit => 12,
            Scenario::DisabledButton => 13,
        }
    }

    /// Inverse of [`Scenario::id`].
    #[must_use]
    pub fn from_id(id: u32) -> Option<Scenario> {
        ALL.into_iter().find(|s| s.id() == id)
    }

    /// File stem of the committed fixture (`tests/web/fixtures/<stem>.json`).
    #[must_use]
    pub fn fixture_stem(self) -> &'static str {
        match self {
            Scenario::FillRect => "fill-rect",
            Scenario::FocusIndicator => "focus-indicator",
            Scenario::TextPlaceholder => "text-placeholder",
            Scenario::DrawText => "draw-text",
            Scenario::NativeSlot => "native-slot",
            Scenario::ClipBalance => "clip-balance",
            Scenario::V2TransformOpacity => "v2-transform-opacity",
            Scenario::LigatureText => "text-ligature",
            Scenario::ArabicRejection => "text-arabic-rejection",
            Scenario::DevanagariPlaceholder => "text-devanagari-placeholder",
            Scenario::BiDiRejection => "text-bidi-rejection",
            Scenario::InputEdit => "input-edit",
            Scenario::DisabledButton => "disabled-button",
        }
    }
}

fn viewport(width_dp: f32, height_dp: f32, pipeline: &TextPipeline) -> Viewport {
    Viewport {
        width: Lu::from_dp(width_dp).expect("positive dp"),
        height: Lu::from_dp(height_dp).expect("positive dp"),
        direction: Direction::Ltr,
        metrics: pipeline.metrics_id().clone(),
    }
}

/// Button with label `label` plus its 9E shaped binding (real geometry —
/// an empty label measures to a 0-sized leaf and the fixtures would paint
/// nothing). A live erased `on_click` handler is registered (the artifact
/// never serializes handler handles, so committed fixture bytes are
/// unaffected) and counted into the returned counter. `enabled == false`
/// commits `enabled: false` (disabled surface paint; dispatch dropped).
fn counter_button(
    rt: &mut UiRuntime,
    btn_ctx: &Context,
    pipeline: &TextPipeline,
    label: &str,
    enabled: bool,
) -> (Node, BTreeMap<NodeId, TextBinding>, Rc<Cell<u64>>) {
    let clicks = Rc::new(Cell::new(0u64));
    let clicks_cb = Rc::clone(&clicks);
    let handler = rt
        .handlers()
        .new_erased(move |_payload: &[u8]| clicks_cb.set(clicks_cb.get() + 1));
    let mut props = vec![
        ("label".into(), PropValue::Str(label.to_string())),
        ("on_click".into(), PropValue::Handler(handler)),
    ];
    if !enabled {
        props.push(("enabled".into(), PropValue::Bool(false)));
    }
    let btn = rt.element(btn_ctx, "Button", props);
    let btn_id = NodeId::from_context(btn_ctx);
    let shaped = pipeline
        .shape(TextRequest {
            utf8: label,
            role: TextRole::Body,
            direction: TextDirection::Ltr,
            max_width: None,
            metrics: pipeline.metrics_id(),
        })
        .expect("shape");
    let mut bindings = BTreeMap::new();
    bindings.insert(btn_id, TextBinding { shaped });
    (btn, bindings, clicks)
}

/// Column containing one labelled button; returns the committed tree, the
/// layout IR, the scene, the button's id and the shape bindings + click
/// counter. Used by the single-button scenarios (impl-1/2 shapes unchanged)
/// and by the session builder.
#[allow(clippy::type_complexity)]
fn button_tree(
    rt: &mut UiRuntime,
    pipeline: &TextPipeline,
    label: &str,
    enabled: bool,
) -> (
    Node,
    nexa_ui::layout::LayoutIr,
    Scene,
    NodeId,
    BTreeMap<NodeId, TextBinding>,
    Rc<Cell<u64>>,
) {
    let root = Context::root();
    let btn_ctx = root.child(1, Key::none());
    let (btn, bindings, clicks) = counter_button(rt, &btn_ctx, pipeline, label, enabled);
    let tree = rt.element(
        &root.child(0, Key::none()),
        "Column",
        vec![("children".into(), PropValue::Nodes(vec![btn]))],
    );
    rt.tree_set_root(&Context::root(), tree.clone());
    let vp = viewport(320.0, 480.0, pipeline);
    let ir = layout_committed(&tree, vp, pipeline, &LayoutMeasurements::default()).expect("layout");
    let scene = build_scene(&tree, &ir, &bindings, Direction::Ltr).expect("scene");
    (
        tree,
        ir,
        scene,
        NodeId::from_context(&btn_ctx),
        bindings,
        clicks,
    )
}

/// Live, stateful scenario session (13D-impl-3): retained across frames so
/// `dispatch_event` can hit-test and dispatch against the committed tree
/// (ADR-0058 amendment §2/§4). Never serialized into the artifact.
impl std::fmt::Debug for Session {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Session")
            .field("button_clicks", &self.button_clicks.get())
            .field("input_calls", &self.input_calls.get())
            .field("submit_calls", &self.submit_calls.get())
            .field("focus_calls", &self.focus_calls.get())
            .field("focus", &self.focus)
            .finish_non_exhaustive()
    }
}

pub struct Session {
    /// Live `on_click` invocations of the compiled-in `Button`, if any.
    pub button_clicks: Rc<Cell<u64>>,
    /// Live `on_input` invocations of the compiled-in bound `TextField`.
    pub input_calls: Rc<Cell<u64>>,
    /// Live `on_submit` invocations of the compiled-in bound `TextField`.
    pub submit_calls: Rc<Cell<u64>>,
    /// Live `on_focus` invocations of the compiled-in bound `TextField`.
    pub focus_calls: Rc<Cell<u64>>,
    /// Committed runtime (handlers, state slots) for dispatch.
    pub runtime: UiRuntime,
    /// Bundled text pipeline (identity + metrics gate inputs).
    pub pipeline: TextPipeline,
    /// Resolved theme snapshot.
    pub theme: ThemeSnapshot,
    /// Committed scene (the dispatch target).
    pub scene: Scene,
    /// Semantics IR (A11Y §3.1); rebuilt on every focus re-emission so the
    /// artifact's projection never lags the list (design §9).
    pub semantics: SemanticsIr,
    /// Committed tree (retained so the projection can be rebuilt).
    tree: Node,
    /// The committed layout IR the tree accompanies (projection input).
    ir: nexa_ui::layout::LayoutIr,
    /// Current display list (re-emitted on focus change).
    pub list: DisplayList,
    /// Engine focus (None = unfocused).
    pub focus: Option<NodeId>,
    /// The bound `TextField`'s `State<String>` (input-edit scenario only).
    pub text_field_state: Option<State<String>>,
    transition: Option<TransitionCtx>,
}

/// Committed-but-replaced transition context for the v2 route-transition
/// scenario, retained only so [`Session::refresh_list`] can re-emit the
/// merged list at the session's current focus.
struct TransitionCtx {
    exiting: Scene,
    transforms: nexa_ui::nav::TransitionTransforms,
}

fn emit_list(
    transition: Option<&TransitionCtx>,
    scene: &Scene,
    focus: Option<&NodeId>,
) -> DisplayList {
    if let Some(transition) = transition {
        emit_route_transition(
            &transition.exiting,
            scene,
            focus,
            &transition.transforms,
            true,
        )
        .expect("transition re-emit")
    } else {
        emit_display_list(scene, focus)
    }
}

impl Session {
    /// Re-emit the display list at the session's current focus (mirrors
    /// the 10.5i `set_focus` re-emission). The semantics projection is
    /// rebuilt alongside so the artifact carries the same focus state the
    /// list paints (design §9 — the DOM focus sync consumes it).
    pub fn refresh_list(&mut self) {
        self.list = emit_list(self.transition.as_ref(), &self.scene, self.focus.as_ref());
        self.semantics = build_semantics(
            &self.tree,
            &self.ir,
            Direction::Ltr,
            self.focus.as_ref(),
            self.pipeline.metrics_id(),
        );
    }

    /// Set engine focus, dispatching Focus notifications to the old and new
    /// targets (ADR-0058 amendment §2). Returns true when focus changed.
    pub fn set_focus(&mut self, next: Option<NodeId>) -> bool {
        if next == self.focus {
            return false;
        }
        let previous = self.focus.take();
        if let Some(previous) = previous {
            let _ = dispatch_input(
                &self.runtime,
                &self.scene,
                &self.list,
                NormalizedInput::Focus {
                    target: Some(previous),
                    focused: false,
                },
            );
        }
        if let Some(target) = next.clone() {
            let _ = dispatch_input(
                &self.runtime,
                &self.scene,
                &self.list,
                NormalizedInput::Focus {
                    target: Some(target),
                    focused: true,
                },
            );
        }
        self.focus = next;
        self.refresh_list();
        true
    }

    /// The committed scene's interaction view of `id`, if present.
    fn interaction_of(&self, id: &NodeId) -> Option<(bool, Vec<String>)> {
        self.scene
            .find(id)
            .and_then(|node| node.interaction.as_ref())
            .map(|interaction| (interaction.enabled, interaction.events.clone()))
    }

    /// Route one parsed event to the engine (ADR-0058 amendment §1..§3).
    /// Returns the outcome code; transport/parse failures are errors.
    pub fn dispatch_event_json(&mut self, input: &str) -> Result<u32, String> {
        let event = crate::event::parse_event(input).map_err(|error| error.message)?;
        Ok(match event {
            crate::event::WebEvent::Click { point, density } => {
                let x = px_to_lu(point.x_px, density);
                let y = px_to_lu(point.y_px, density);
                // ADR-0058 amendment §2: clicking a focusable node moves
                // engine focus before the click dispatch (mirrors 10.5i's
                // `pointer_click`).
                if let HitOutcome::Target(id) = hit_test(&self.list, &self.scene, x, y) {
                    let focusable = focus_order(&self.semantics).iter().any(|f| f == &id);
                    if focusable {
                        self.set_focus(Some(id));
                    }
                }
                outcome_code(dispatch_input(
                    &self.runtime,
                    &self.scene,
                    &self.list,
                    NormalizedInput::Click { x, y },
                ))
            }
            crate::event::WebEvent::TextEdit { value } => {
                let Some(target) = self.focus.clone() else {
                    return Ok(0);
                };
                if self.scene.find(&target).is_none() {
                    return Ok(3); // stale target (ADR-0058 amendment §2)
                }
                outcome_code(dispatch_input(
                    &self.runtime,
                    &self.scene,
                    &self.list,
                    NormalizedInput::TextEdit {
                        target: Some(target),
                        new_value: value,
                    },
                ))
            }
            crate::event::WebEvent::Submit => {
                let Some(target) = self.focus.clone() else {
                    return Ok(0);
                };
                if self.scene.find(&target).is_none() {
                    return Ok(3); // stale target
                }
                outcome_code(dispatch_input(
                    &self.runtime,
                    &self.scene,
                    &self.list,
                    NormalizedInput::Submit {
                        target: Some(target),
                    },
                ))
            }
            crate::event::WebEvent::Focus { focused } => {
                let Some(target) = self.focus.clone() else {
                    return Ok(0);
                };
                if self.scene.find(&target).is_none() {
                    return Ok(3); // stale target
                }
                if focused {
                    // Re-assert the current engine focus (proxy blur sync;
                    // no transition — focused:true is a no-op).
                    0
                } else {
                    // DOM blur notified: clear engine focus. `set_focus`
                    // notifies the old target's on_focus exactly once
                    // (payload [0]).
                    if self.set_focus(None) { 1 } else { 0 }
                }
            }
            crate::event::WebEvent::Key { key, shift } => match key {
                crate::event::WebKey::Tab => {
                    if focus_order(&self.semantics).is_empty() {
                        return Ok(0);
                    }
                    let next = if shift {
                        prev_focus(&self.semantics, self.focus.as_ref())
                    } else {
                        next_focus(&self.semantics, self.focus.as_ref())
                    };
                    if self.set_focus(next) { 1 } else { 0 }
                }
                crate::event::WebKey::Enter | crate::event::WebKey::Space => {
                    let Some(id) = self.focus.clone() else {
                        return Ok(0);
                    };
                    // Stale-target discard (ADR-0058 amendment §2).
                    let Some(node) = self.scene.find(&id) else {
                        return Ok(3);
                    };
                    let Some((enabled, events)) = self.interaction_of(&id) else {
                        return Ok(0);
                    };
                    // Enter inside a focused TextField flows as Submit
                    // (the native leaf stops propagation for other keys).
                    if key == crate::event::WebKey::Enter && events.iter().any(|e| e == "on_submit")
                    {
                        return Ok(outcome_code(dispatch_input(
                            &self.runtime,
                            &self.scene,
                            &self.list,
                            NormalizedInput::Submit { target: Some(id) },
                        )));
                    }
                    // Printable keys are the proxy's business (TextField).
                    if events.iter().any(|e| e == "on_submit") {
                        return Ok(0);
                    }
                    if !events.iter().any(|e| e == "on_click") {
                        return Ok(0);
                    }
                    if !enabled {
                        return Ok(2); // dropped disabled
                    }
                    // Click at the focused node's geometric center.
                    let frame = node.frame;
                    let cx = Lu::from_raw(frame.x.raw().saturating_add(frame.width.raw() / 2));
                    let cy = Lu::from_raw(frame.y.raw().saturating_add(frame.height.raw() / 2));
                    outcome_code(dispatch_input(
                        &self.runtime,
                        &self.scene,
                        &self.list,
                        NormalizedInput::Click { x: cx, y: cy },
                    ))
                }
                crate::event::WebKey::Unmapped => 5, // e.g. Escape — deliberately unmapped
            },
        })
    }
}

fn outcome_code(outcome: DispatchOutcome) -> u32 {
    match outcome {
        DispatchOutcome::Dispatched(_) => 1,
        DispatchOutcome::DroppedDisabled(_) => 2,
        DispatchOutcome::NoOp => 0,
        DispatchOutcome::ValueNotWritten(_) => 4,
    }
}

struct ArmOutput {
    rt: UiRuntime,
    tree: Node,
    ir: nexa_ui::layout::LayoutIr,
    scene: Scene,
    focus: Option<NodeId>,
    text_field_state: Option<State<String>>,
    button_clicks: Rc<Cell<u64>>,
    input_calls: Rc<Cell<u64>>,
    submit_calls: Rc<Cell<u64>>,
    focus_calls: Rc<Cell<u64>>,
    transition: Option<TransitionCtx>,
}

type CounterSet = (Rc<Cell<u64>>, Rc<Cell<u64>>, Rc<Cell<u64>>, Rc<Cell<u64>>);

fn counters() -> CounterSet {
    (
        Rc::new(Cell::new(0u64)),
        Rc::new(Cell::new(0u64)),
        Rc::new(Cell::new(0u64)),
        Rc::new(Cell::new(0u64)),
    )
}

/// Build the arm for `scenario`. `button_label` is always `"Save"` for the
/// impl-1/2 scenarios (committed bytes depend on it); the impl-3 input-edit
/// scenario uses `"Go"`.
fn build_arm(scenario: Scenario, pipeline: &TextPipeline, counters: &CounterSet) -> ArmOutput {
    let (button_clicks, input_calls, submit_calls, focus_calls) = (
        Rc::clone(&counters.0),
        Rc::clone(&counters.1),
        Rc::clone(&counters.2),
        Rc::clone(&counters.3),
    );
    match scenario {
        Scenario::FillRect => {
            let mut rt = UiRuntime::new();
            let (tree, ir, scene, _btn, _bindings, clicks) =
                button_tree(&mut rt, pipeline, "Save", true);
            ArmOutput {
                rt,
                tree,
                ir,
                scene,
                focus: None,
                text_field_state: None,
                button_clicks: clicks,
                input_calls,
                submit_calls,
                focus_calls,
                transition: None,
            }
        }
        Scenario::FocusIndicator => {
            let mut rt = UiRuntime::new();
            let (tree, ir, scene, btn_id, _bindings, clicks) =
                button_tree(&mut rt, pipeline, "Save", true);
            ArmOutput {
                rt,
                tree,
                ir,
                scene,
                focus: Some(btn_id),
                text_field_state: None,
                button_clicks: clicks,
                input_calls,
                submit_calls,
                focus_calls,
                transition: None,
            }
        }
        Scenario::TextPlaceholder
        | Scenario::DrawText
        | Scenario::LigatureText
        | Scenario::ArabicRejection
        | Scenario::DevanagariPlaceholder
        | Scenario::BiDiRejection => {
            // (text, role direction for the binding; None = no binding, which
            // the engine renders as the fail-closed TextPlaceholder command)
            let (utf8, direction): (&str, nexa_ui::layout::TextDirection) = match scenario {
                Scenario::LigatureText => ("office", nexa_ui::layout::TextDirection::Ltr),
                Scenario::ArabicRejection => ("مرحبا", nexa_ui::layout::TextDirection::Rtl),
                Scenario::DevanagariPlaceholder => ("नमस्ते", nexa_ui::layout::TextDirection::Ltr),
                Scenario::BiDiRejection => {
                    ("hello שלום world", nexa_ui::layout::TextDirection::Ltr)
                }
                _ => ("Hello", nexa_ui::layout::TextDirection::Ltr),
            };
            let bound = scenario != Scenario::TextPlaceholder;
            let mut rt = UiRuntime::new();
            let root = Context::root();
            let txt = rt.element(
                &root.child(1, Key::none()),
                "Text",
                vec![("text".into(), PropValue::Str(utf8.into()))],
            );
            let tree = rt.element(
                &root.child(0, Key::none()),
                "Column",
                vec![("children".into(), PropValue::Nodes(vec![txt]))],
            );
            rt.tree_set_root(&Context::root(), tree.clone());
            let vp = viewport(320.0, 480.0, pipeline);
            let m = LayoutMeasurements::default();
            let ir = layout_committed(&tree, vp, pipeline, &m).expect("layout");
            let txt_id = NodeId::from_context(&root.child(1, Key::none()));
            let mut bindings = BTreeMap::new();
            if bound {
                let shaped = pipeline
                    .shape(nexa_ui::layout::TextRequest {
                        utf8,
                        role: nexa_ui::layout::TextRole::Body,
                        direction,
                        max_width: None,
                        metrics: pipeline.metrics_id(),
                    })
                    .expect("shape");
                bindings.insert(txt_id, TextBinding { shaped });
            }
            let scene = build_scene(&tree, &ir, &bindings, Direction::Ltr).expect("scene");
            ArmOutput {
                rt,
                tree,
                ir,
                scene,
                focus: None,
                text_field_state: None,
                button_clicks,
                input_calls,
                submit_calls,
                focus_calls,
                transition: None,
            }
        }
        Scenario::NativeSlot => {
            let mut rt = UiRuntime::new();
            let root = Context::root();
            let tf = rt.element(
                &root.child(1, Key::none()),
                "TextField",
                vec![
                    ("value".into(), PropValue::Str(String::new())),
                    ("placeholder".into(), PropValue::Str("Search".into())),
                ],
            );
            let tree = rt.element(
                &root.child(0, Key::none()),
                "Column",
                vec![("children".into(), PropValue::Nodes(vec![tf]))],
            );
            rt.tree_set_root(&Context::root(), tree.clone());
            let vp = viewport(320.0, 480.0, pipeline);
            let mut m = LayoutMeasurements::default();
            let tf_id = NodeId::from_context(&root.child(1, Key::none()));
            m.set_intrinsic_size(
                tf_id,
                Size::new(
                    Lu::from_dp(160.0).expect("dp"),
                    Lu::from_dp(40.0).expect("dp"),
                ),
            )
            .expect("intrinsic size");
            let ir = layout_committed(&tree, vp, pipeline, &m).expect("layout");
            let scene = build_scene(&tree, &ir, &BTreeMap::new(), Direction::Ltr).expect("scene");
            ArmOutput {
                rt,
                tree,
                ir,
                scene,
                focus: None,
                text_field_state: None,
                button_clicks,
                input_calls,
                submit_calls,
                focus_calls,
                transition: None,
            }
        }
        Scenario::ClipBalance => {
            let mut rt = UiRuntime::new();
            let root = Context::root();
            let (btn, bindings, clicks) =
                counter_button(&mut rt, &root.child(2, Key::none()), pipeline, "Save", true);
            let scroll = rt.element(
                &root.child(1, Key::none()),
                "Scroll",
                vec![
                    (
                        "axis".into(),
                        // 0 = Axis::Vertical (matches the layout engine's encoding).
                        PropValue::U32(0),
                    ),
                    ("offset".into(), PropValue::F32(0.0)),
                    ("height".into(), PropValue::F32(50.0)),
                    ("children".into(), PropValue::Nodes(vec![btn])),
                ],
            );
            let tree = rt.element(
                &root.child(0, Key::none()),
                "Column",
                vec![("children".into(), PropValue::Nodes(vec![scroll]))],
            );
            rt.tree_set_root(&Context::root(), tree.clone());
            let vp = viewport(320.0, 480.0, pipeline);
            let mut m = LayoutMeasurements::default();
            m.set_scroll_offset(
                NodeId::from_context(&root.child(1, Key::none())),
                Lu::from_dp(0.0).expect("dp"),
            );
            let ir = layout_committed(&tree, vp, pipeline, &m).expect("layout");
            let scene = build_scene(&tree, &ir, &bindings, Direction::Ltr).expect("scene");
            ArmOutput {
                rt,
                tree,
                ir,
                scene,
                focus: None,
                text_field_state: None,
                button_clicks: clicks,
                input_calls,
                submit_calls,
                focus_calls,
                transition: None,
            }
        }
        Scenario::V2TransformOpacity => {
            let mut rt = UiRuntime::new();
            let (exiting_tree, exiting_ir, exiting_scene, _btn, _bindings, _clicks) =
                button_tree(&mut rt, pipeline, "Save", true);
            let _ = exiting_tree;
            let _ = exiting_ir;
            let exiting = exiting_scene;
            let mut rt2 = UiRuntime::new();
            let (tree, ir, entering, _btn2, _b2, clicks) =
                button_tree(&mut rt2, pipeline, "Save", true);
            let state = TransitionState {
                kind: TransitionKind::Fade,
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
                Lu::from_raw(entering.viewport.width_raw),
                Direction::Ltr,
                AnimationClock { now_ms: 100 },
            );
            ArmOutput {
                rt: rt2,
                tree,
                ir,
                scene: entering,
                focus: None,
                text_field_state: None,
                button_clicks: clicks,
                input_calls,
                submit_calls,
                focus_calls,
                transition: Some(TransitionCtx {
                    exiting,
                    transforms,
                }),
            }
        }
        Scenario::InputEdit => {
            let mut rt = UiRuntime::new();
            let root = Context::root();
            let tf_ctx = root.child(1, Key::none());
            let btn_ctx = root.child(2, Key::none());

            // Bound TextField: value prop is a State<String> handle (ADR-0051).
            let state = rt.state_slot(&tf_ctx, 0, || String::from("hi"));
            let value_handle = rt.state_prop_handle(&state).expect("state slot registered");
            let input_cb = Rc::clone(&input_calls);
            let on_input = rt
                .handlers()
                .new_erased(move |_payload: &[u8]| input_cb.set(input_cb.get() + 1));
            let submit_cb = Rc::clone(&submit_calls);
            let on_submit = rt
                .handlers()
                .new_erased(move |_payload: &[u8]| submit_cb.set(submit_cb.get() + 1));
            let focus_cb = Rc::clone(&focus_calls);
            let on_focus = rt
                .handlers()
                .new_erased(move |_payload: &[u8]| focus_cb.set(focus_cb.get() + 1));
            let tf = rt.element(
                &tf_ctx,
                "TextField",
                vec![
                    ("value".into(), PropValue::State(value_handle)),
                    ("placeholder".into(), PropValue::Str("Search".into())),
                    ("on_input".into(), PropValue::Handler(on_input)),
                    ("on_submit".into(), PropValue::Handler(on_submit)),
                    ("on_focus".into(), PropValue::Handler(on_focus)),
                ],
            );
            let (btn, bindings, clicks) = counter_button(&mut rt, &btn_ctx, pipeline, "Go", true);
            let tree = rt.element(
                &root.child(0, Key::none()),
                "Column",
                vec![("children".into(), PropValue::Nodes(vec![tf, btn]))],
            );
            rt.tree_set_root(&Context::root(), tree.clone());
            let vp = viewport(320.0, 480.0, pipeline);
            let tf_id = NodeId::from_context(&tf_ctx);
            let mut m = LayoutMeasurements::default();
            m.set_intrinsic_size(
                tf_id,
                Size::new(
                    Lu::from_dp(160.0).expect("dp"),
                    Lu::from_dp(40.0).expect("dp"),
                ),
            )
            .expect("intrinsic size");
            let ir = layout_committed(&tree, vp, pipeline, &m).expect("layout");
            let scene = build_scene(&tree, &ir, &bindings, Direction::Ltr).expect("scene");
            ArmOutput {
                rt,
                tree,
                ir,
                scene,
                focus: None,
                text_field_state: Some(state),
                button_clicks: clicks,
                input_calls,
                submit_calls,
                focus_calls,
                transition: None,
            }
        }
        Scenario::DisabledButton => {
            let mut rt = UiRuntime::new();
            let (tree, ir, scene, _btn, _bindings, clicks) =
                button_tree(&mut rt, pipeline, "Save", false);
            ArmOutput {
                rt,
                tree,
                ir,
                scene,
                focus: None,
                text_field_state: None,
                button_clicks: clicks,
                input_calls,
                submit_calls,
                focus_calls,
                transition: None,
            }
        }
    }
}

/// Build one scenario deterministically (fixture path).
///
/// # Panics
///
/// Panics only on internal fixture-authoring mistakes (the fixture set is
/// compiled in and exercised by tests).
#[must_use]
pub fn build_scenario(scenario: Scenario) -> ScenarioBuild {
    let pipeline = TextPipeline::bundled(FontScale::One).expect("bundled pipeline");
    let theme = crate::theme::snapshot(&nexa_ui::graphics::Theme::light());
    let counts = counters();
    let arm = build_arm(scenario, &pipeline, &counts);
    let list = emit_list(arm.transition.as_ref(), &arm.scene, arm.focus.as_ref());
    let semantics = build_semantics(
        &arm.tree,
        &arm.ir,
        Direction::Ltr,
        arm.focus.as_ref(),
        pipeline.metrics_id(),
    );
    ScenarioBuild {
        list,
        theme,
        semantics,
    }
}

/// Build one live session (the verify/dispatch path). Starts unfocused
/// (except [`Scenario::FocusIndicator`], which starts focused on its button).
///
/// # Panics
///
/// Panics only on internal fixture-authoring mistakes.
#[must_use]
pub fn build_session(scenario: Scenario) -> Session {
    let pipeline = TextPipeline::bundled(FontScale::One).expect("bundled pipeline");
    let theme = crate::theme::snapshot(&nexa_ui::graphics::Theme::light());
    let counts = counters();
    let arm = build_arm(scenario, &pipeline, &counts);
    let list = emit_list(arm.transition.as_ref(), &arm.scene, arm.focus.as_ref());
    let semantics = build_semantics(
        &arm.tree,
        &arm.ir,
        Direction::Ltr,
        arm.focus.as_ref(),
        pipeline.metrics_id(),
    );
    Session {
        button_clicks: arm.button_clicks,
        input_calls: arm.input_calls,
        submit_calls: arm.submit_calls,
        focus_calls: arm.focus_calls,
        runtime: arm.rt,
        pipeline,
        theme,
        scene: arm.scene,
        semantics,
        tree: arm.tree,
        ir: arm.ir,
        list,
        focus: arm.focus,
        text_field_state: arm.text_field_state,
        transition: arm.transition,
    }
}
