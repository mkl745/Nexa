//! Native Android Canvas bridge for the Nexa UI verify app (Phase 10.5i).
//!
//! The Rust side builds the existing 9B/9C/9D/9E pipeline once and retains its
//! committed runtime, Scene, DisplayList inputs, host-selected Theme, and
//! bundled TextPipeline on the Android UI thread. `AndroidCanvasRenderer`
//! validates the unchanged 9D Renderer/DisplayList contract and serializes
//! immutable operations for the Android Canvas dispatcher. A software Bitmap
//! and the on-screen View use the same Java dispatcher.
//!
//! JNI pointer handling remains in `jni/jni_bridge.c`; this crate uses safe
//! Rust only (except the pre-existing, narrowly scoped no_mangle FFI boundary).

// Phase 12D hardening: the only `unsafe` in this crate is the JNI boundary
// below (`#[unsafe(no_mangle)] extern "C"` entries); deny anything else.
#![deny(unsafe_code)]

mod renderer;

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::os::raw::c_char;
use std::rc::Rc;

use nexa_ui::a11y::{SemanticsIr, build_semantics, focus_order, next_focus, prev_focus};
use nexa_ui::graphics::Theme;
use nexa_ui::layout::{
    Direction, LayoutMeasurements, Lu, NodeId, Rect, Size, TextDirection, TextMetrics, TextRequest,
    TextRole, Viewport, layout_committed,
};
use nexa_ui::nav::{NavStack, RouteParams};
use nexa_ui::render::display_list::{Command, DisplayList, emit_display_list};
use nexa_ui::render::input::{
    DispatchOutcome, HitOutcome, NormalizedInput, dispatch_input, hit_test_px,
};
use nexa_ui::render::renderer::{DensityRatio, Renderer, frame_to_px};
use nexa_ui::render::scene::{Scene, TextBinding};
use nexa_ui::render::{build_scene, emit_display_list as emit_scene_display_list};
use nexa_ui::text::{FontScale, TextPipeline};
use nexa_ui::{Context, Key, PropValue, UiRuntime};

use crate::renderer::{AndroidCanvasRenderer, PixelTarget};

/// Stable marker retained for existing Android workflow diagnostics.
pub const VERIFY_MARKER: &str = "NEXA_UI_OK";

/// UI-thread-owned integration state for the existing 9D input contract.
struct VerifySession {
    runtime: UiRuntime,
    pipeline: TextPipeline,
    theme: Theme,
    scene: Scene,
    semantics: SemanticsIr,
    focus: Option<NodeId>,
    display_list: DisplayList,
    click_count: Rc<Cell<usize>>,
    summary: String,
}

impl VerifySession {
    fn frame_json(&self, density_dpi: i32) -> Result<String, String> {
        let density = density_from_dpi(density_dpi)?;
        let viewport = Rect {
            x: Lu::ZERO,
            y: Lu::ZERO,
            width: Lu::from_raw(self.display_list.viewport.width_raw),
            height: Lu::from_raw(self.display_list.viewport.height_raw),
        };
        let pixel_viewport = frame_to_px(viewport, density);
        let target = PixelTarget {
            width_px: i32::try_from(pixel_viewport.width)
                .map_err(|_| "Android pixel target width overflows i32".to_owned())?,
            height_px: i32::try_from(pixel_viewport.height)
                .map_err(|_| "Android pixel target height overflows i32".to_owned())?,
        };
        let mut renderer = AndroidCanvasRenderer::new(&self.theme, &self.pipeline, target)
            .map_err(|error| error.to_string())?;
        renderer
            .begin_frame(density, self.focus.as_ref())
            .map_err(|error| error.to_string())?;
        renderer.paint(&self.display_list).map_err(|error| {
            renderer
                .failure()
                .map_or_else(|| error.to_string(), str::to_owned)
        })?;
        renderer.present().map_err(|error| error.to_string())?;
        renderer
            .to_json(&self.display_list)
            .map_err(|error| error.to_string())
    }

    fn dispatch_click(&self, x: Lu, y: Lu) -> DispatchOutcome {
        dispatch_input(
            &self.runtime,
            &self.scene,
            &self.display_list,
            NormalizedInput::Click { x, y },
        )
    }

    fn set_focus(&mut self, next: Option<NodeId>) {
        if next == self.focus {
            return;
        }
        if let Some(previous) = self.focus.clone() {
            let _ = dispatch_input(
                &self.runtime,
                &self.scene,
                &self.display_list,
                NormalizedInput::Focus {
                    target: Some(previous),
                    focused: false,
                },
            );
        }
        if let Some(target) = next.as_ref() {
            let _ = dispatch_input(
                &self.runtime,
                &self.scene,
                &self.display_list,
                NormalizedInput::Focus {
                    target: Some(target.clone()),
                    focused: true,
                },
            );
        }
        self.focus = next;
        self.display_list = emit_scene_display_list(&self.scene, self.focus.as_ref());
    }

    fn pointer_click(&mut self, x_px: i32, y_px: i32, density_dpi: i32) -> Result<String, String> {
        let density = density_from_dpi(density_dpi)?;
        let hit = hit_test_px(
            &self.display_list,
            &self.scene,
            i64::from(x_px),
            i64::from(y_px),
            density,
        );
        if let HitOutcome::Target(target) = &hit
            && focus_order(&self.semantics)
                .iter()
                .any(|candidate| candidate == target)
        {
            self.set_focus(Some(target.clone()));
        }
        let outcome = self.dispatch_click(
            nexa_ui::render::renderer::px_to_lu(i64::from(x_px), density),
            nexa_ui::render::renderer::px_to_lu(i64::from(y_px), density),
        );
        Ok(self.input_status("click", &hit, &outcome))
    }

    fn focus_step(&mut self, backwards: bool) -> String {
        let next = if backwards {
            prev_focus(&self.semantics, self.focus.as_ref())
        } else {
            next_focus(&self.semantics, self.focus.as_ref())
        };
        self.set_focus(next);
        format!(
            "NEXA_INPUT_OK action={} focus={} clicks={}",
            if backwards {
                "focus_previous"
            } else {
                "focus_next"
            },
            self.focus
                .as_ref()
                .map_or_else(|| "none".to_owned(), ToString::to_string),
            self.click_count.get()
        )
    }

    fn activate_focused(&self) -> String {
        let Some(focus) = self.focus.as_ref() else {
            return format!(
                "NEXA_INPUT_OK action=keyboard_activate outcome=no_focus clicks={}",
                self.click_count.get()
            );
        };
        let Some(node) = self.scene.find(focus) else {
            return format!(
                "NEXA_INPUT_OK action=keyboard_activate outcome=stale_focus clicks={}",
                self.click_count.get()
            );
        };
        let has_click = node
            .interaction
            .as_ref()
            .is_some_and(|interaction| interaction.events.iter().any(|event| event == "on_click"));
        if !has_click {
            return format!(
                "NEXA_INPUT_OK action=keyboard_activate outcome=no_on_click focus={focus} clicks={}",
                self.click_count.get()
            );
        }
        let x = Lu::from_raw(
            node.frame
                .x
                .raw()
                .saturating_add(node.frame.width.raw() / 2),
        );
        let y = Lu::from_raw(
            node.frame
                .y
                .raw()
                .saturating_add(node.frame.height.raw() / 2),
        );
        let outcome = self.dispatch_click(x, y);
        format!(
            "NEXA_INPUT_OK action=keyboard_activate outcome={} focus={focus} clicks={}",
            outcome_name(&outcome),
            self.click_count.get()
        )
    }

    fn input_status(&self, action: &str, hit: &HitOutcome, outcome: &DispatchOutcome) -> String {
        format!(
            "NEXA_INPUT_OK action={action} hit={} outcome={} focus={} clicks={}",
            hit_name(hit),
            outcome_name(outcome),
            self.focus
                .as_ref()
                .map_or_else(|| "none".to_owned(), ToString::to_string),
            self.click_count.get()
        )
    }
}

fn density_from_dpi(density_dpi: i32) -> Result<DensityRatio, String> {
    if density_dpi <= 0 {
        return Err(format!("invalid Android densityDpi {density_dpi}"));
    }
    Ok(DensityRatio {
        num: i64::from(density_dpi),
        den: 160,
    })
}

fn hit_name(hit: &HitOutcome) -> &'static str {
    match hit {
        HitOutcome::Target(_) => "target",
        HitOutcome::Disabled(_) => "disabled",
        HitOutcome::None => "none",
    }
}

fn outcome_name(outcome: &DispatchOutcome) -> &'static str {
    match outcome {
        DispatchOutcome::Dispatched(_) => "dispatched",
        DispatchOutcome::DroppedDisabled(_) => "disabled",
        DispatchOutcome::NoOp => "noop",
        DispatchOutcome::ValueNotWritten(_) => "value_not_written",
    }
}

fn build_session() -> Result<VerifySession, String> {
    // Composition (9B): title, interactive button, two body labels, and a
    // host-owned TextField slot. No TextField input/value synchronization is
    // added in this renderer slice.
    let mut runtime = UiRuntime::new();
    let root = Context::root();
    let click_count = Rc::new(Cell::new(0usize));
    let observed_clicks = Rc::clone(&click_count);
    let click_handle = runtime
        .handlers()
        .new_erased(move |_| observed_clicks.set(observed_clicks.get() + 1));
    let title = runtime.element(
        &root.child(1, Key::none()),
        "Text",
        vec![("text".into(), PropValue::Str("Nexa UI on Android".into()))],
    );
    let button = runtime.element(
        &root.child(2, Key::none()),
        "Button",
        vec![
            ("label".into(), PropValue::Str("Open detail".into())),
            ("on_click".into(), PropValue::Handler(click_handle)),
        ],
    );
    let item_a = runtime.element(
        &root.child(3, Key::none()),
        "Text",
        vec![("text".into(), PropValue::Str("Item 1".into()))],
    );
    let item_b = runtime.element(
        &root.child(4, Key::none()),
        "Text",
        vec![("text".into(), PropValue::Str("Item 2 שלום".into()))],
    );
    let field = runtime.element(
        &root.child(5, Key::none()),
        "TextField",
        vec![
            ("value".into(), PropValue::Str(String::new())),
            ("placeholder".into(), PropValue::Str("Search".into())),
        ],
    );
    let tree = runtime.element(
        &root.child(0, Key::none()),
        "Column",
        vec![(
            "children".into(),
            PropValue::Nodes(vec![title, button, item_a, item_b, field]),
        )],
    );
    let node_count = tree.count();
    runtime.tree_set_root(&root, tree.clone());

    // 9E shaping + 9C layout use the same exact bundled TextPipeline.
    let pipeline = TextPipeline::bundled(FontScale::One)
        .map_err(|error| format!("bundled text pipeline: {error}"))?;
    let viewport = Viewport {
        width: Lu::from_dp(320.0).map_err(|error| format!("viewport width: {error:?}"))?,
        height: Lu::from_dp(480.0).map_err(|error| format!("viewport height: {error:?}"))?,
        direction: Direction::Ltr,
        metrics: pipeline.metrics_id().clone(),
    };
    let mut measurements = LayoutMeasurements::default();
    measurements
        .set_intrinsic_size(
            NodeId::from_context(&root.child(5, Key::none())),
            Size::new(
                Lu::from_dp(120.0).map_err(|error| format!("TextField width: {error:?}"))?,
                Lu::from_dp(40.0).map_err(|error| format!("TextField height: {error:?}"))?,
            ),
        )
        .map_err(|error| format!("TextField intrinsic size: {error:?}"))?;
    let layout = layout_committed(&tree, viewport, &pipeline, &measurements)
        .map_err(|error| format!("layout: {error}"))?;

    let mut bindings = BTreeMap::new();
    for (node_ctx, text) in [
        (&root.child(1, Key::none()), "Nexa UI on Android"),
        (&root.child(2, Key::none()), "Open detail"),
        (&root.child(3, Key::none()), "Item 1"),
        (&root.child(4, Key::none()), "Item 2 שלום"),
    ] {
        let shaped = pipeline
            .shape(TextRequest {
                utf8: text,
                role: TextRole::Body,
                direction: TextDirection::Ltr,
                max_width: None,
                metrics: pipeline.metrics_id(),
            })
            .map_err(|error| format!("shape {text:?}: {error}"))?;
        bindings.insert(NodeId::from_context(node_ctx), TextBinding { shaped });
    }
    let scene = build_scene(&tree, &layout, &bindings, Direction::Ltr)
        .map_err(|error| format!("scene: {error}"))?;

    // Keep the existing 9G verify counters and navigation exercise.
    let default_focus = NodeId::from_context(&root.child(2, Key::none()));
    let display_list = emit_display_list(&scene, Some(&default_focus));
    let display_list_commands = display_list.commands.len();
    let text_commands = display_list
        .commands
        .iter()
        .filter(|command| matches!(command, Command::DrawText { .. }))
        .count();
    let text_lines: usize = display_list
        .commands
        .iter()
        .map(|command| match command {
            Command::DrawText { shaped, .. } => shaped.lines.len(),
            _ => 0,
        })
        .sum();
    let focus_commands = display_list
        .commands
        .iter()
        .filter(|command| matches!(command, Command::FocusIndicator { .. }))
        .count();
    let semantics = build_semantics(
        &tree,
        &layout,
        Direction::Ltr,
        Some(&default_focus),
        pipeline.metrics_id(),
    );
    let semantics_diagnostics = semantics.diagnostics.len();
    let mut nav = NavStack::new("home", RouteParams::new());
    nav.push("detail", RouteParams::new());
    nav.push("form", RouteParams::new());
    let _ = nav.back();
    let nav_depth = nav.len();
    let summary = format!(
        "{VERIFY_MARKER} nodes={node_count} dl_cmds={display_list_commands} \
         text_cmds={text_commands} text_lines={text_lines} focus_cmds={focus_commands} \
         sema_diags={semantics_diagnostics} nav_depth={nav_depth}"
    );

    Ok(VerifySession {
        runtime,
        pipeline,
        theme: Theme::light(),
        scene,
        semantics,
        focus: Some(default_focus),
        display_list,
        click_count,
        summary,
    })
}

/// Builds a small end-to-end 9G fixture and returns its established summary.
///
/// The Android JNI entry stores a separate `VerifySession` for subsequent
/// frame capture and 9D input calls. This pure summary helper remains useful
/// to host-side crate tests.
#[must_use]
pub fn verify_app_run() -> String {
    build_session()
        .expect("the bundled Android verification fixture must build")
        .summary
}

thread_local! {
    /// JNI calls from the Activity stay on the Android UI thread; keeping the
    /// RefCell-based runtime/text pipeline thread-local avoids a second owner
    /// or cross-thread access model.
    static SESSION: RefCell<Option<VerifySession>> = const { RefCell::new(None) };
    /// Scratch C string valid until the next Nexa JNI entry on this thread.
    /// C copies it immediately with `NewStringUTF`, so repeated frames do not
    /// leak one process-lifetime allocation per input/render callback.
    static C_STRING_BUFFER: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

fn into_c_string(value: String) -> *const c_char {
    let value = value.replace('\0', "\\0");
    let mut bytes = value.into_bytes();
    bytes.push(0);
    C_STRING_BUFFER.with(|buffer| {
        let mut buffer = buffer.borrow_mut();
        *buffer = bytes;
        buffer.as_ptr().cast()
    })
}

/// Initializes the retained verification fixture. Called by the existing
/// generated Android Activity before requesting its Canvas frame.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn nexa_ui_verify_run() -> *const c_char {
    match build_session() {
        Ok(session) => {
            let summary = session.summary.clone();
            SESSION.with(|slot| *slot.borrow_mut() = Some(session));
            into_c_string(summary)
        }
        Err(error) => into_c_string(format!("NEXA_VERIFY_FAIL {error}")),
    }
}

/// Serializes the currently retained frame for Android Canvas and Bitmap
/// presentation. `density_dpi` is passed from Android's display metrics.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn nexa_ui_render_frame(density_dpi: i32) -> *const c_char {
    let result = SESSION.with(|slot| {
        let slot = slot.borrow();
        let Some(session) = slot.as_ref() else {
            return "{\"error\":\"Nexa UI session has not been initialized\"}".to_owned();
        };
        session
            .frame_json(density_dpi)
            .unwrap_or_else(|error| format!("{{\"error\":\"{}\"}}", json_escape(&error)))
    });
    into_c_string(result)
}

/// Dispatches Android pointer activation through the existing 9D hit-test and
/// `UiRuntime::event_dispatch` path. Coordinates are relative to the Canvas
/// View and expressed in device pixels.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn nexa_ui_pointer_click(x_px: i32, y_px: i32, density_dpi: i32) -> *const c_char {
    let result = SESSION.with(|slot| {
        let mut slot = slot.borrow_mut();
        let Some(session) = slot.as_mut() else {
            return "NEXA_INPUT_FAIL action=click reason=session_not_initialized".to_owned();
        };
        session
            .pointer_click(x_px, y_px, density_dpi)
            .unwrap_or_else(|error| format!("NEXA_INPUT_FAIL action=click reason={error}"))
    });
    into_c_string(result)
}

/// Moves focus through the existing 9E focus-order helpers and dispatches
/// normalized 9D Focus notifications for the old and new identities.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn nexa_ui_focus_step(backwards: i32) -> *const c_char {
    let result = SESSION.with(|slot| {
        let mut slot = slot.borrow_mut();
        slot.as_mut().map_or_else(
            || "NEXA_INPUT_FAIL action=focus reason=session_not_initialized".to_owned(),
            |session| session.focus_step(backwards != 0),
        )
    });
    into_c_string(result)
}

/// Activates the currently focused `Button` through 9D Click normalization;
/// focusable nodes without an `on_click` event are not activated.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn nexa_ui_activate_focus() -> *const c_char {
    let result = SESSION.with(|slot| {
        let slot = slot.borrow();
        slot.as_ref().map_or_else(
            || "NEXA_INPUT_FAIL action=keyboard_activate reason=session_not_initialized".to_owned(),
            VerifySession::activate_focused,
        )
    });
    into_c_string(result)
}

fn json_escape(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '"' => escaped.push_str("\\\""),
            '\\' => escaped.push_str("\\\\"),
            '\n' => escaped.push_str("\\n"),
            '\r' => escaped.push_str("\\r"),
            '\t' => escaped.push_str("\\t"),
            c if c <= '\u{1f}' => escaped.push(' '),
            c => escaped.push(c),
        }
    }
    escaped
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verify_summary_reports_the_real_pipeline() {
        let summary = verify_app_run();
        assert!(
            summary.starts_with(VERIFY_MARKER),
            "marker missing: {summary}"
        );
        assert!(
            summary.contains("nodes=6"),
            "unexpected node count: {summary}"
        );
        let grab = |key: &str| {
            summary
                .split_whitespace()
                .find(|token| token.starts_with(&format!("{key}=")))
                .and_then(|token| token.split('=').nth(1))
                .and_then(|value| value.parse::<usize>().ok())
                .unwrap_or(0)
        };
        assert!(grab("dl_cmds") >= 5, "display list too small: {summary}");
        assert!(grab("text_cmds") >= 4, "shaped text missing: {summary}");
        assert!(grab("text_lines") >= 4, "shaped lines missing: {summary}");
        assert_eq!(grab("focus_cmds"), 1, "focus ring missing: {summary}");
        assert_eq!(grab("nav_depth"), 2, "nav push/back wrong: {summary}");
    }

    #[test]
    fn click_and_keyboard_focus_use_the_9d_input_contract() {
        let mut session = build_session().expect("verify fixture");
        let button = session.focus.clone().expect("initial button focus");
        let frame = session
            .scene
            .find(&button)
            .expect("button scene node")
            .frame;
        let px = frame_to_px(frame, DensityRatio::ONE);
        let outcome = session
            .pointer_click(
                i32::try_from(px.x + px.width / 2).unwrap(),
                i32::try_from(px.y + px.height / 2).unwrap(),
                160,
            )
            .expect("pointer click dispatch");
        assert!(outcome.contains("outcome=dispatched"), "{outcome}");
        assert_eq!(session.click_count.get(), 1);

        let next = session.focus_step(false);
        assert!(next.contains("action=focus_next"), "{next}");
        assert_ne!(session.focus.as_ref(), Some(&button));
        assert!(session.activate_focused().contains("outcome=no_on_click"));
        assert_eq!(session.click_count.get(), 1);

        let previous = session.focus_step(true);
        assert!(previous.contains("action=focus_previous"), "{previous}");
        assert_eq!(session.focus.as_ref(), Some(&button));
        assert!(session.activate_focused().contains("outcome=dispatched"));
        assert_eq!(session.click_count.get(), 2);
    }

    #[test]
    fn renderer_frame_is_theme_resolved_and_contains_only_shaped_glyph_data() {
        let session = build_session().expect("verify fixture");
        let frame = session.frame_json(160).expect("Canvas frame");
        assert!(frame.contains("\"schema\":\"nexa.android.canvas-frame/1\""));
        assert!(frame.contains("\"id\":\"nexa-light\""));
        assert!(frame.contains("\"focus_stroke_width_lu\":64"));
        assert!(frame.contains("\"op\":\"draw_glyphs\""));
        assert!(frame.contains("\"font_size_lu\":1024"));
        assert!(frame.contains("fonts/nexa-sans-hebrew-400.ttf"));
        assert!(frame.contains("\"native_slots\":1"));
        assert!(!frame.contains("Nexa UI on Android"));
        assert!(!frame.contains("Open detail"));
    }

    #[test]
    fn invalid_display_density_is_reported_without_fallback() {
        let session = build_session().expect("verify fixture");
        assert!(
            session
                .frame_json(0)
                .unwrap_err()
                .contains("invalid Android densityDpi")
        );
        assert!(
            session
                .frame_json(-1)
                .unwrap_err()
                .contains("invalid Android densityDpi")
        );
    }
}
