//! The desktop engine session: a live committed tree plus input dispatch
//! (13F-impl-3; ADR-0061 amendment, `docs/decisions/ADR-0061-linux-display-subsystem-x11-first.md`).
//!
//! This mirrors the 13D-impl-3 web `Session` contract (`runtime/nxr-web`,
//! `Session::dispatch_event_json`) minus the JSON/FFI boundary — the desktop
//! client is in-process, so events arrive as typed calls. The dispatch core
//! is unchanged engine code: reverse paint-order hit test with ADR-0052 v2
//! inverse translation scopes ([`hit_test`]) and ADR-0051 write-then-dispatch
//! ([`dispatch_input`]; `ValueNotWritten` ⇒ handler NOT invoked; stale-target
//! discard ⇒ no-op).
//!
//! Focus model: the engine owns focus (the X server owns only the input
//! *delivery*); clicking a focusable node moves engine focus before the
//! click dispatch (mirrors 10.5i `pointer_click` and 13D). `Tab`/`Shift-Tab`
//! walk the derived preorder (OQ-RND-03). Host `FocusOut` clears engine
//! focus (the web proxy's `blur` path equivalent); `FocusIn` re-asserts
//! without transition.
//!
//! Determinism: there is no wall-clock input anywhere in the dispatch
//! path. The same sequence of calls against the same composition produces
//! byte-identical display lists.

use std::cell::Cell;
use std::collections::BTreeMap;
use std::rc::Rc;

use nexa_ui::a11y::{
    SemanticsIr, build_semantics, focus_order, next_focus, prev_focus, resolve_focus,
};
use nexa_ui::graphics::Theme;
use nexa_ui::layout::{
    Direction, LayoutIr, LayoutMeasurements, Lu, NodeId, Rect, Size, TextDirection, TextMetrics,
    TextRequest, TextRole, Viewport, layout_committed,
};
use nexa_ui::render::display_list::{Command, DisplayList, emit_display_list};
use nexa_ui::render::input::{HitOutcome, NormalizedInput, dispatch_input, hit_test};
use nexa_ui::render::renderer::DensityRatio;
use nexa_ui::render::scene::{Scene, SceneKind, TextBinding, build_scene};
use nexa_ui::text::{FontScale, TextPipeline};
use nexa_ui::{Context, Key, PropValue, State, UiRuntime};

use crate::input::{
    DesktopKey, PointerButton, classify_keysym, normalize_button, px_extent_to_lu, px_to_lu_point,
};
use crate::painter::{Framebuffer, PaintStats, Painter};

/// Density the verify fixture paints at: exactly 1 device pixel per dp.
pub const FIXTURE_DENSITY: DensityRatio = DensityRatio { num: 160, den: 160 };

/// What the current display list contains (verify-marker inputs).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrameOutcome {
    /// Display-list commands currently in the list.
    pub display_list_commands: usize,
    /// `DrawText` commands in the list.
    pub draw_text_commands: usize,
    /// `FocusIndicator` commands in the list.
    pub focus_indicator_commands: usize,
}

/// The live session: committed tree, layout, scene, display list, semantics
/// and engine focus, plus the input bookkeeping the verify harness reports.
///
/// Fields are public for the verify binary and the integration tests. All
/// fallible methods either complete or fail before mutating shared state, so
/// the session is never left half-updated.
pub struct DesktopSession {
    /// The UI runtime (owns handlers, state slots, committed root).
    pub runtime: UiRuntime,
    /// The committed root node.
    pub tree: nexa_ui::Node,
    /// Root viewport (LU); updated by [`DesktopSession::handle_configure`].
    pub viewport: Viewport,
    /// The bundled 9E text pipeline (metrics identity source).
    pub pipeline: TextPipeline,
    /// Layout measurements (intrinsic sizes), retained across relayouts.
    pub measurements: LayoutMeasurements,
    /// The current layout IR.
    pub layout: LayoutIr,
    /// The current scene (rebuilt on relayout).
    pub scene: Scene,
    /// Shaped-text bindings for the text-bearing nodes (size-independent).
    pub bindings: BTreeMap<NodeId, TextBinding>,
    /// The current display list (re-emitted on focus change and relayout).
    pub list: DisplayList,
    /// The current semantics IR (rebuilt alongside the list).
    pub semantics: SemanticsIr,
    /// Engine focus (`None` = unfocused).
    pub focus: Option<NodeId>,
    /// The bound `TextField`'s `State<String>` (ADR-0051).
    pub text_field_state: Option<State<String>>,
    /// Caret position in `char`s into the bound value.
    pub cursor: usize,
    /// Whether the X window currently holds input focus (indicator paint
    /// aid; never gates engine dispatch).
    pub x_focused: bool,
    /// Latest pointer position in LU (recorded, never dispatched — motion
    /// hover semantics are not commissioned).
    pub motion_lu: Option<(Lu, Lu)>,
    /// Count of recorded motion events.
    pub motion_count: u64,
    /// Count of recorded non-primary button events (wheel, right, middle);
    /// never dispatched in v0.1.
    pub ignored_button_count: u64,
    /// Count of `Button1` releases that followed a recorded press.
    pub primary_clicks: u64,
    /// Button handler activation counter (`Open detail` `on_click`).
    pub click_count: Rc<Cell<u64>>,
    /// TextField `on_input` invocation counter.
    pub input_count: Rc<Cell<u64>>,
    /// TextField `on_submit` invocation counter.
    pub submit_count: Rc<Cell<u64>>,
    /// TextField `on_focus` invocation counter.
    pub focus_count: Rc<Cell<u64>>,
    /// Density for px↔LU conversion (the fixture is fixed at 160/160).
    pub density: DensityRatio,
    dirty: bool,
    close_requested: bool,
    pressed: Option<(i64, i64)>,
}

impl DesktopSession {
    /// Compose the bundled verify scene (identical composition to the
    /// impl-1/2 fixture) and build the live session around it.
    ///
    /// # Errors
    /// A string naming the pipeline stage that failed.
    pub fn build() -> Result<Self, String> {
        // Composition (9B): identical to the Android verify app; the item-b
        // text carries non-Latin bytes on purpose (out of the closed
        // ADR-0063 subset; paints the labelled placeholder on purpose).
        let mut runtime = UiRuntime::new();
        let root = Context::root();

        let click_count = Rc::new(Cell::new(0u64));
        let observed_clicks = Rc::clone(&click_count);
        let click_handle = runtime
            .handlers()
            .new_erased(move |_| observed_clicks.set(observed_clicks.get() + 1));

        let input_count = Rc::new(Cell::new(0u64));
        let observed_inputs = Rc::clone(&input_count);
        let input_handle = runtime
            .handlers()
            .new_erased(move |_| observed_inputs.set(observed_inputs.get() + 1));

        let submit_count = Rc::new(Cell::new(0u64));
        let observed_submits = Rc::clone(&submit_count);
        let submit_handle = runtime
            .handlers()
            .new_erased(move |_| observed_submits.set(observed_submits.get() + 1));

        let focus_count = Rc::new(Cell::new(0u64));
        let observed_focus = Rc::clone(&focus_count);
        let focus_handle = runtime
            .handlers()
            .new_erased(move |_| observed_focus.set(observed_focus.get() + 1));

        let title = runtime.element(
            &root.child(1, Key::none()),
            "Text",
            vec![("text".into(), PropValue::Str("Nexa UI on Desktop".into()))],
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
        // The TextField's `value` is a bound `State<String>` (ADR-0051): a
        // plain string prop would leave the engine-owned editing path with
        // nothing to write. The leaf still paints the committed placeholder;
        // the bound value never enters the raster (RND-INV-11).
        let field_ctx = root.child(5, Key::none());
        let text_field_state = runtime.state_slot(&field_ctx, 0, String::new);
        let value_handle = runtime
            .state_prop_handle(&text_field_state)
            .ok_or_else(|| "TextField state slot not registered".to_owned())?;

        let field = runtime.element(
            &field_ctx,
            "TextField",
            vec![
                ("value".into(), PropValue::State(value_handle)),
                ("placeholder".into(), PropValue::Str("Search".into())),
                ("on_input".into(), PropValue::Handler(input_handle)),
                ("on_submit".into(), PropValue::Handler(submit_handle)),
                ("on_focus".into(), PropValue::Handler(focus_handle)),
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
        runtime.tree_set_root(&root, tree.clone());

        let pipeline = TextPipeline::bundled(FontScale::One)
            .map_err(|error| format!("bundled text pipeline: {error}"))?;
        crate::text::assert_faces_match_committed_record(pipeline.stack())
            .map_err(|error| format!("startup face gate: {error}"))?;
        let metrics_id = pipeline.metrics_id().clone();
        let viewport = Viewport {
            width: Lu::from_dp(320.0).map_err(|error| format!("viewport width: {error:?}"))?,
            height: Lu::from_dp(480.0).map_err(|error| format!("viewport height: {error:?}"))?,
            direction: Direction::Ltr,
            metrics: metrics_id,
        };
        let mut measurements = LayoutMeasurements::default();
        measurements
            .set_intrinsic_size(
                NodeId::from_context(&field_ctx),
                Size::new(
                    Lu::from_dp(120.0).map_err(|error| format!("TextField width: {error:?}"))?,
                    Lu::from_dp(40.0).map_err(|error| format!("TextField height: {error:?}"))?,
                ),
            )
            .map_err(|error| format!("TextField intrinsic size: {error:?}"))?;

        let layout = layout_committed(&tree, viewport.clone(), &pipeline, &measurements)
            .map_err(|error| format!("layout: {error}"))?;

        let mut bindings = BTreeMap::new();
        for (node_ctx, text) in [
            (&root.child(1, Key::none()), "Nexa UI on Desktop"),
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

        let default_focus = NodeId::from_context(&root.child(2, Key::none()));
        let list = emit_display_list(&scene, Some(&default_focus));
        let semantics = build_semantics(
            &tree,
            &layout,
            Direction::Ltr,
            Some(&default_focus),
            pipeline.metrics_id(),
        );

        Ok(Self {
            runtime,
            tree,
            viewport,
            pipeline,
            measurements,
            layout,
            scene,
            bindings,
            list,
            semantics,
            focus: Some(default_focus),
            text_field_state: Some(text_field_state),
            cursor: 0,
            x_focused: false,
            motion_lu: None,
            motion_count: 0,
            ignored_button_count: 0,
            primary_clicks: 0,
            click_count,
            input_count,
            submit_count,
            focus_count,
            density: FIXTURE_DENSITY,
            dirty: false,
            close_requested: false,
            pressed: None,
        })
    }

    /// Number of nodes in the committed tree.
    #[must_use]
    pub fn node_count(&self) -> usize {
        self.tree.count()
    }

    /// Re-emit the display list and rebuild the semantics IR at the current
    /// focus. Called after every focus change and relayout.
    pub fn refresh(&mut self) {
        self.list = emit_display_list(&self.scene, self.focus.as_ref());
        self.semantics = build_semantics(
            &self.tree,
            &self.layout,
            Direction::Ltr,
            self.focus.as_ref(),
            self.pipeline.metrics_id(),
        );
    }

    /// Repaint the current display list into a fresh framebuffer.
    ///
    /// # Errors
    /// A string naming the failing pipeline stage.
    pub fn repaint(&mut self) -> Result<(Framebuffer, PaintStats), String> {
        let theme = Theme::light();
        let mut painter = Painter::new(
            &theme,
            self.density,
            self.viewport.width,
            self.viewport.height,
            self.pipeline.stack(),
        )
        .map_err(|error| format!("painter init: {error}"))?;
        painter
            .paint(&self.list)
            .map_err(|error| error.to_string())?;
        painter.finish().map_err(|error| error.to_string())
    }

    /// Summary of the current display list (verify-marker inputs).
    #[must_use]
    pub fn frame_outcome(&self) -> FrameOutcome {
        FrameOutcome {
            display_list_commands: self.list.commands.len(),
            draw_text_commands: self
                .list
                .commands
                .iter()
                .filter(|command| matches!(command, Command::DrawText { .. }))
                .count(),
            focus_indicator_commands: self
                .list
                .commands
                .iter()
                .filter(|command| matches!(command, Command::FocusIndicator { .. }))
                .count(),
        }
    }

    /// Whether a close request was observed (`WM_DELETE_WINDOW` or
    /// `DestroyNotify`).
    #[must_use]
    pub fn close_requested(&self) -> bool {
        self.close_requested
    }

    /// Mark the session dirty (a frame should be repainted/presented).
    pub fn mark_dirty(&mut self) {
        self.dirty = true;
    }

    /// Take and clear the dirty flag (set by dispatch/focus/relayout).
    pub fn take_dirty(&mut self) -> bool {
        std::mem::take(&mut self.dirty)
    }

    /// Whether the session needs a repaint (frame coalescing hint).
    #[must_use]
    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    /// Set engine focus, dispatching Focus notifications to the old and new
    /// targets (mirrors the 13D `Session::set_focus`). Returns true when
    /// focus changed.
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
        self.refresh();
        self.dirty = true;
        true
    }

    /// The interaction view of `id` (enabled + event names), if present.
    fn interaction_of(&self, id: &NodeId) -> Option<(bool, Vec<String>)> {
        self.scene
            .find(id)
            .and_then(|node| node.interaction.as_ref())
            .map(|interaction| (interaction.enabled, interaction.events.clone()))
    }

    /// Handle a key press (keysym + the event's shift bit).
    ///
    /// Mapping per ADR-0061 amendment §3: `Tab`/`Shift-Tab` focus preorder;
    /// `Enter` activates the focused Button (or submits a focused
    /// `TextField`); `Space` activates the focused Button; printable keys,
    /// `Backspace` and `Left`/`Right` edit a focused `TextField`; `Escape`
    /// and every other keysym are unmapped in v0.1.
    pub fn handle_key_press(&mut self, keysym: u32, shift: bool) {
        match classify_keysym(keysym) {
            DesktopKey::Tab => {
                if focus_order(&self.semantics).is_empty() {
                    return;
                }
                let next = if shift {
                    prev_focus(&self.semantics, self.focus.as_ref())
                } else {
                    next_focus(&self.semantics, self.focus.as_ref())
                };
                let _ = self.set_focus(next);
            }
            DesktopKey::Enter => self.activate_focused(true),
            DesktopKey::Space => self.activate_focused(false),
            DesktopKey::Backspace => self.edit_backspace(),
            DesktopKey::Left => self.edit_move(-1),
            DesktopKey::Right => self.edit_move(1),
            DesktopKey::Text(ch) => self.edit_insert(ch),
            DesktopKey::Delete | DesktopKey::Escape | DesktopKey::Up | DesktopKey::Down => {}
            DesktopKey::Unmapped(_) => {}
        }
    }

    /// Key releases carry no semantics in v0.1 (no repeat tracking);
    /// accepted for event-mask completeness.
    pub fn handle_key_release(&mut self, _keysym: u32, _shift: bool) {}

    /// Activate the focused node: `Enter` on a focused `TextField` flows as
    /// `Submit`; otherwise `Enter`/`Space` on a focused node declaring
    /// `on_click` dispatches a `Click` at the engine rect center (ADR-0051
    /// write-then-dispatch via [`dispatch_input`]; disabled targets are
    /// dropped; stale targets are discarded and focus is cleared).
    fn activate_focused(&mut self, is_enter: bool) {
        let Some(id) = self.focus.clone() else { return };
        // Stale-target discard (§8.4): drop focus if the node vanished.
        let Some(node) = self.scene.find(&id) else {
            self.set_focus(None);
            return;
        };
        let frame: Rect = node.frame;
        let Some((enabled, events)) = self.interaction_of(&id) else {
            return;
        };
        if is_enter && events.iter().any(|event| event == "on_submit") {
            let _ = dispatch_input(
                &self.runtime,
                &self.scene,
                &self.list,
                NormalizedInput::Submit { target: Some(id) },
            );
            return;
        }
        if events.iter().any(|event| event == "on_submit") {
            return; // Space inside a TextField: no activation.
        }
        if !events.iter().any(|event| event == "on_click") {
            return;
        }
        if !enabled {
            return; // dropped: disabled
        }
        let cx = Lu::from_raw(frame.x.raw().saturating_add(frame.width.raw() / 2));
        let cy = Lu::from_raw(frame.y.raw().saturating_add(frame.height.raw() / 2));
        let _ = dispatch_input(
            &self.runtime,
            &self.scene,
            &self.list,
            NormalizedInput::Click { x: cx, y: cy },
        );
    }

    /// The focused node, iff it is a `TextField` (editing applies only
    /// there).
    fn focused_text_field(&self) -> Option<NodeId> {
        let id = self.focus.clone()?;
        match self.scene.find(&id)? {
            node if node.kind == SceneKind::TextField => Some(id),
            _ => None,
        }
    }

    /// Insert `ch` at the cursor into the bound value (write-then-dispatch
    /// per ADR-0051).
    fn edit_insert(&mut self, ch: char) {
        let Some(target) = self.focused_text_field() else {
            return;
        };
        let Some(state) = self.text_field_state.clone() else {
            return;
        };
        let current = state.get();
        let mut chars: Vec<char> = current.chars().collect();
        let pos = self.cursor.min(chars.len());
        chars.insert(pos, ch);
        let new_value: String = chars.into_iter().collect();
        self.cursor = pos + 1;
        let _ = dispatch_input(
            &self.runtime,
            &self.scene,
            &self.list,
            NormalizedInput::TextEdit {
                target: Some(target),
                new_value,
            },
        );
    }

    /// Delete the character before the cursor (write-then-dispatch).
    fn edit_backspace(&mut self) {
        let Some(target) = self.focused_text_field() else {
            return;
        };
        let Some(state) = self.text_field_state.clone() else {
            return;
        };
        let current = state.get();
        let mut chars: Vec<char> = current.chars().collect();
        let pos = self.cursor.min(chars.len());
        if pos == 0 {
            return;
        }
        chars.remove(pos - 1);
        let new_value: String = chars.into_iter().collect();
        self.cursor = pos - 1;
        let _ = dispatch_input(
            &self.runtime,
            &self.scene,
            &self.list,
            NormalizedInput::TextEdit {
                target: Some(target),
                new_value,
            },
        );
    }

    /// Move the caret by `delta` characters (clamped); no dispatch.
    fn edit_move(&mut self, delta: i64) {
        let Some(_target) = self.focused_text_field() else {
            return;
        };
        let Some(state) = self.text_field_state.clone() else {
            return;
        };
        let len = state.get().chars().count();
        let clamped = i64::try_from(self.cursor)
            .unwrap_or(0)
            .saturating_add(delta)
            .clamp(0, i64::try_from(len).unwrap_or(0));
        self.cursor = usize::try_from(clamped).unwrap_or(0);
    }

    /// Record a `ButtonPress`. Only `Button1` activates; anything else is
    /// counted and ignored (wheel is Button4/5 — no scroll in v0.1).
    pub fn handle_button_press(&mut self, x_px: i64, y_px: i64, button: u8) {
        match normalize_button(button) {
            PointerButton::Primary => self.pressed = Some((x_px, y_px)),
            PointerButton::Other(_) => self.ignored_button_count += 1,
        }
    }

    /// `ButtonRelease`: pair with the recorded press and dispatch the click
    /// at the release point (the DOM `click` analogue). Clicking a focusable
    /// node moves engine focus *before* the dispatch (focus-follows-pointer);
    /// the release point is hit-tested with the v2 inverse-scope mapping.
    pub fn handle_button_release(&mut self, x_px: i64, y_px: i64, button: u8) {
        match normalize_button(button) {
            PointerButton::Primary => {
                if self.pressed.take().is_none() {
                    // Release without a recorded press: never dispatch
                    // against a stale press; record only.
                    return;
                }
                self.primary_clicks += 1;
                let (lu_x, lu_y) = px_to_lu_point(x_px, y_px, self.density);
                if let HitOutcome::Target(id) = hit_test(&self.list, &self.scene, lu_x, lu_y) {
                    let focusable = focus_order(&self.semantics).iter().any(|f| f == &id);
                    if focusable {
                        let _ = self.set_focus(Some(id));
                    }
                }
                let _ = dispatch_input(
                    &self.runtime,
                    &self.scene,
                    &self.list,
                    NormalizedInput::Click { x: lu_x, y: lu_y },
                );
            }
            PointerButton::Other(_) => self.ignored_button_count += 1,
        }
    }

    /// Record a motion event (px→LU). **Not dispatched** — hover semantics
    /// are not commissioned (ADR-0061 amendment §2).
    pub fn handle_motion(&mut self, x_px: i64, y_px: i64) {
        self.motion_lu = Some(px_to_lu_point(x_px, y_px, self.density));
        self.motion_count += 1;
    }

    /// Host focus gained. The engine owns *which element* is focused; the
    /// host only notifies that the window is interactive again. Mirrors
    /// the web proxy's `focused:true` no-op (13D-impl-3): bookkeeping
    /// only, never a transition, never a notification.
    pub fn handle_focus_in(&mut self) {
        self.x_focused = true;
    }

    /// Host focus lost: engine clears focus (the web proxy's `blur` path
    /// equivalent); the indicator repaints away.
    pub fn handle_focus_out(&mut self) {
        self.x_focused = false;
        if self.focus.is_some() {
            let _ = self.set_focus(None);
        }
    }

    /// `ConfigureNotify`: relayout at the new logical viewport (integer
    /// floor per axis). A zero-sized axis (iconification) keeps the previous
    /// viewport instead of failing the frame. After relayout, a focused
    /// target that no longer resolves is cleared, never restored (§6.3 /
    /// OQ-A11Y-03 posture).
    ///
    /// # Errors
    /// A string naming the failing pipeline stage.
    pub fn handle_configure(&mut self, width_px: u32, height_px: u32) -> Result<(), String> {
        let width = match px_extent_to_lu(i64::from(width_px), self.density) {
            Ok(width) => width,
            Err(_) => return Ok(()), // iconified: keep the previous viewport
        };
        let height = match px_extent_to_lu(i64::from(height_px), self.density) {
            Ok(height) => height,
            Err(_) => return Ok(()),
        };
        if width == self.viewport.width && height == self.viewport.height {
            return Ok(());
        }
        let metrics = self.viewport.metrics.clone();
        self.viewport = Viewport {
            width,
            height,
            direction: Direction::Ltr,
            metrics,
        };
        let relayout = Viewport {
            width: self.viewport.width,
            height: self.viewport.height,
            direction: Direction::Ltr,
            metrics: self.viewport.metrics.clone(),
        };
        self.layout = layout_committed(&self.tree, relayout, &self.pipeline, &self.measurements)
            .map_err(|error| format!("layout: {error}"))?;
        self.scene = build_scene(&self.tree, &self.layout, &self.bindings, Direction::Ltr)
            .map_err(|error| format!("scene: {error}"))?;
        self.semantics = build_semantics(
            &self.tree,
            &self.layout,
            Direction::Ltr,
            self.focus.as_ref(),
            self.pipeline.metrics_id(),
        );
        // Stale-focus kill after relayout (§6.3).
        let resolved = resolve_focus(&self.semantics, self.focus.as_ref());
        if resolved != self.focus {
            let _ = self.set_focus(resolved);
        }
        self.refresh();
        self.dirty = true;
        Ok(())
    }

    /// `ClientMessage`/`WM_DELETE_WINDOW` or `DestroyNotify` arrived.
    pub fn handle_close_request(&mut self) {
        self.close_requested = true;
    }
}
impl std::fmt::Debug for DesktopSession {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("DesktopSession")
            .field("viewport", &self.viewport)
            .field("focus", &self.focus)
            .field("dirty", &self.dirty)
            .field("close_requested", &self.close_requested)
            .field("cursor", &self.cursor)
            .finish()
    }
}
