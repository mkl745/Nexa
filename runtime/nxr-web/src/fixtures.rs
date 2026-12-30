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

use std::collections::BTreeMap;

use nexa_ui::layout::{
    Direction, LayoutMeasurements, Lu, NodeId, Size, TextMetrics, Viewport, layout_committed,
};
use nexa_ui::layout::{TextDirection, TextRequest, TextRole};
use nexa_ui::nav::{
    Animation, AnimationClock, Easing, TransitionKind, TransitionState, transition_transforms,
};
use nexa_ui::render::display_list::{DisplayList, emit_display_list, emit_route_transition};
use nexa_ui::render::scene::{Scene, TextBinding, build_scene};
use nexa_ui::text::{FontScale, TextPipeline};
use nexa_ui::{Context, Key, Node, PropValue, UiRuntime};

use crate::theme::ThemeSnapshot;

/// Result of building one scenario: the list plus the theme snapshot used
/// to paint it (and the text pipeline identity — kept for diagnostics).
#[derive(Clone, Debug)]
pub struct ScenarioBuild {
    /// Deterministic display list for the scenario.
    pub list: DisplayList,
    /// Theme the engine resolved tokens against.
    pub theme: ThemeSnapshot,
}

/// The fixture set: seven impl-1 scenarios (design §12 impl-1) plus the
/// four impl-2 text-port scenarios (ADR-0060 amendment §5).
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
}

/// All scenarios, in stable id order (1..=11).
pub const ALL: [Scenario; 11] = [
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

/// Button with label `"Save"` plus its 9E shaped binding (real geometry —
/// an empty label measures to a 0-sized leaf and the fixtures would paint
/// nothing).
fn save_button(
    rt: &mut UiRuntime,
    btn_ctx: &Context,
    pipeline: &TextPipeline,
    handle: u64,
) -> (Node, BTreeMap<NodeId, TextBinding>) {
    let btn = rt.element(
        btn_ctx,
        "Button",
        vec![
            ("label".into(), PropValue::Str("Save".into())),
            ("on_click".into(), PropValue::Handler(handle)),
        ],
    );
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
    let mut bindings = BTreeMap::new();
    bindings.insert(btn_id, TextBinding { shaped });
    (btn, bindings)
}

/// Column containing one bound `"Save"` button; returns the scene and the
/// button's id (for focus).
fn button_scene(rt: &mut UiRuntime, pipeline: &TextPipeline, handle: u64) -> (Scene, NodeId) {
    let root = Context::root();
    let btn_ctx = root.child(1, Key::none());
    let (btn, bindings) = save_button(rt, &btn_ctx, pipeline, handle);
    let tree = rt.element(
        &root.child(0, Key::none()),
        "Column",
        vec![("children".into(), PropValue::Nodes(vec![btn]))],
    );
    let vp = viewport(320.0, 480.0, pipeline);
    let ir = layout_committed(&tree, vp, pipeline, &LayoutMeasurements::default()).expect("layout");
    let scene = build_scene(&tree, &ir, &bindings, Direction::Ltr).expect("scene");
    (scene, NodeId::from_context(&btn_ctx))
}

fn button_list(rt: &mut UiRuntime, pipeline: &TextPipeline, handle: u64) -> DisplayList {
    let (scene, _) = button_scene(rt, pipeline, handle);
    emit_display_list(&scene, None)
}

/// Build one scenario deterministically.
///
/// # Panics
///
/// Panics only on internal fixture-authoring mistakes (the fixture set is
/// compiled in and exercised by tests).
#[must_use]
pub fn build_scenario(scenario: Scenario) -> ScenarioBuild {
    let pipeline = TextPipeline::bundled(FontScale::One).expect("bundled pipeline");
    let theme = crate::theme::snapshot(&nexa_ui::graphics::Theme::light());

    let list = match scenario {
        Scenario::FillRect => {
            let mut rt = UiRuntime::new();
            button_list(&mut rt, &pipeline, 42)
        }
        Scenario::FocusIndicator => {
            let mut rt = UiRuntime::new();
            let (scene, btn_id) = button_scene(&mut rt, &pipeline, 42);
            emit_display_list(&scene, Some(&btn_id))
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
                Scenario::DevanagariPlaceholder => {
                    ("नमस्ते", nexa_ui::layout::TextDirection::Ltr)
                }
                Scenario::BiDiRejection => {
                    ("hello שלום world", nexa_ui::layout::TextDirection::Ltr)
                }
                _ => ("Hello", nexa_ui::layout::TextDirection::Ltr),
            };
            let bound = scenario != Scenario::TextPlaceholder;
            let rt = UiRuntime::new();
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
            let vp = viewport(320.0, 480.0, &pipeline);
            let m = LayoutMeasurements::default();
            let ir = layout_committed(&tree, vp, &pipeline, &m).expect("layout");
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
            emit_display_list(&scene, None)
        }
        Scenario::NativeSlot => {
            let rt = UiRuntime::new();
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
            let vp = viewport(320.0, 480.0, &pipeline);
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
            let ir = layout_committed(&tree, vp, &pipeline, &m).expect("layout");
            let scene = build_scene(&tree, &ir, &BTreeMap::new(), Direction::Ltr).expect("scene");
            emit_display_list(&scene, None)
        }
        Scenario::ClipBalance => {
            let mut rt = UiRuntime::new();
            let root = Context::root();
            let (btn, bindings) = save_button(&mut rt, &root.child(2, Key::none()), &pipeline, 42);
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
            let vp = viewport(320.0, 480.0, &pipeline);
            let mut m = LayoutMeasurements::default();
            m.set_scroll_offset(
                NodeId::from_context(&root.child(1, Key::none())),
                Lu::from_dp(0.0).expect("dp"),
            );
            let ir = layout_committed(&tree, vp, &pipeline, &m).expect("layout");
            let scene = build_scene(&tree, &ir, &bindings, Direction::Ltr).expect("scene");
            emit_display_list(&scene, None)
        }
        Scenario::V2TransformOpacity => {
            let mut rt = UiRuntime::new();
            let (exiting, _) = button_scene(&mut rt, &pipeline, 11);
            let mut rt2 = UiRuntime::new();
            let (entering, _) = button_scene(&mut rt2, &pipeline, 22);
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
                Lu::from_raw(exiting.viewport.width_raw),
                Direction::Ltr,
                AnimationClock { now_ms: 100 },
            );
            emit_route_transition(&exiting, &entering, None, &transforms, true).expect("transition")
        }
    };
    ScenarioBuild { list, theme }
}
