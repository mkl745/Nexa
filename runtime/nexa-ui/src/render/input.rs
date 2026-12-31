//! Stage ⑥: hit-testing and input dispatch wiring (`docs/ui/RENDERING_ARCHITECTURE.md` §8).
//!
//! Hit testing walks the [`DisplayList`] in reverse paint order, respecting
//! effective clips and overflow-visible children (§8.2). Dispatch routes
//! exclusively through [`UiRuntime::event_dispatch`] (RND-R-07).

use crate::layout::{Lu, NodeId, Rect};
use crate::render::display_list::{Command, DisplayList};
use crate::render::renderer::{DensityRatio, px_to_lu};
use crate::render::scene::{Scene, SceneNode};
use crate::{Context, Event, Key, UiRuntime};

/// Normalised platform input (RA §8.1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NormalizedInput {
    /// Pointer / keyboard / assistive activation at an LU point.
    Click {
        /// Point in LU.
        x: Lu,
        /// Point in LU.
        y: Lu,
    },
    /// Text edit directed at a focused `TextField`.
    TextEdit {
        /// Target hint (focused field).
        target: Option<NodeId>,
        /// New text value bytes.
        new_value: String,
    },
    /// Submit directed at a focused `TextField`.
    Submit {
        /// Target hint (focused field).
        target: Option<NodeId>,
    },
    /// Focus change notification.
    Focus {
        /// Target node.
        target: Option<NodeId>,
        /// Whether the target gained focus.
        focused: bool,
    },
}

/// Result of [`hit_test`] (RA §8.2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HitOutcome {
    /// Innermost enabled interactive node containing the point.
    Target(NodeId),
    /// Innermost interactive node was disabled (click dropped, a11y informed).
    Disabled(NodeId),
    /// No interactive node contains the point.
    None,
}

/// Result of [`dispatch_input`] (RA §8.3–8.4).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DispatchOutcome {
    /// Event was routed to the target's handler via `UiRuntime::event_dispatch`.
    Dispatched(NodeId),
    /// Hit a disabled node; no event dispatched.
    DroppedDisabled(NodeId),
    /// No target or target unmounted / absent handler (no-op).
    NoOp,
    /// The bound `State<String>` could not be written (ADR-0051
    /// pre-dispatch step); handler NOT invoked. Indicates a stale or
    /// corruptive bound handle — a fail-closed drop, not a silent success.
    ValueNotWritten(NodeId),
}

/// Returns true if `(x, y)` lies inside `[r.x, r.x+r.w) × [r.y, r.y+r.h)`.
fn rect_contains(r: Rect, x: Lu, y: Lu) -> bool {
    let x0 = r.x.raw();
    let y0 = r.y.raw();
    let x1 = x0.saturating_add(r.width.raw());
    let y1 = y0.saturating_add(r.height.raw());
    let px = x.raw();
    let py = y.raw();
    px >= x0 && px < x1 && py >= y0 && py < y1
}

/// Hit-test a device-pixel pointer point by converting to LU with [`px_to_lu`].
#[must_use]
pub fn hit_test_px(
    display_list: &DisplayList,
    scene: &Scene,
    x_px: i64,
    y_px: i64,
    density: DensityRatio,
) -> HitOutcome {
    hit_test(
        display_list,
        scene,
        px_to_lu(x_px, density),
        px_to_lu(y_px, density),
    )
}

/// Hit-test an LU point against the display list in reverse paint order
/// (topmost first, RA §8.2).
///
/// Respects each node's effective `clip` (so a child scrolled outside a
/// `Scroll` clip is NOT hittable) and allows overflow-visible children to be
/// hit where they are painted.
#[must_use]
pub fn hit_test(display_list: &DisplayList, scene: &Scene, x: Lu, y: Lu) -> HitOutcome {
    for (index, cmd) in display_list.commands.iter().enumerate().rev() {
        let id = cmd.node();
        // v2 (ADR-0052): inverse-map the cumulative translation scopes that
        // enclose this command so a node translated by a route-transition
        // PushTransform is hit at its painted position. v1 lists carry no
        // scope commands, so this is a no-op there.
        let (vx, vy) = inverse_offset(display_list, index);
        let x = Lu::from_raw(x.raw().saturating_sub(vx));
        let y = Lu::from_raw(y.raw().saturating_sub(vy));
        let Some(node) = scene.find(id) else {
            continue;
        };
        let Some(interaction) = &node.interaction else {
            continue;
        };
        if !rect_contains(node.frame, x, y) {
            continue;
        }
        if let Some(clip) = node.clip
            && !rect_contains(clip, x, y)
        {
            continue;
        }
        if !interaction.enabled {
            return HitOutcome::Disabled(node.id.clone());
        }
        return HitOutcome::Target(node.id.clone());
    }
    HitOutcome::None
}

/// Cumulative translation offset (in LU) enclosing command `index`.
///
/// Paint order is canonical, so the enclosing scope of command `i` is the
/// matching `PushTransform`s before `i` minus any closed by a `PopTransform`
/// before `i` (LIFO). Nested scopes saturate-add. Opacity scopes are
/// hit-transparent and do not affect this mapping.
fn inverse_offset(display_list: &DisplayList, index: usize) -> (i32, i32) {
    let mut stack: Vec<(i32, i32)> = Vec::new();
    for cmd in display_list.commands.iter().take(index + 1) {
        match cmd {
            Command::PushTransform {
                offset_x_lu,
                offset_y_lu,
                ..
            } => stack.push((*offset_x_lu, *offset_y_lu)),
            Command::PopTransform { .. } => {
                let _ = stack.pop();
            }
            _ => {}
        }
    }
    // The scope enclosing command `index` is the set of still-open scopes
    // at that point, i.e. `stack` minus the scope opened by `index` itself
    // when `index` is a PopTransform (it is popped already above).
    let mut x: i64 = 0;
    let mut y: i64 = 0;
    for (sx, sy) in stack {
        x = x.saturating_add(i64::from(sx));
        y = y.saturating_add(i64::from(sy));
    }
    (
        x.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32,
        y.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32,
    )
}

/// Reconstruct a [`Context`] from a committed [`NodeId`].
fn context_from_node_id(id: &NodeId) -> Option<Context> {
    let frames = id.path()?;
    let mut ctx = Context::root();
    for frame in frames {
        ctx = ctx.child(frame.slot, key_from_raw(frame.key));
    }
    Some(ctx)
}

/// Reconstruct a [`Key`] from its raw value.
fn key_from_raw(raw: u64) -> Key {
    // Key wraps u64 with no public from_raw; for index/none/hash keys we use
    // Context::child in runtime lookup by matching NodeId instead.
    if raw == 0 {
        Key::none()
    } else {
        Key::from_i64(raw as i64)
    }
}

/// Find the exact [`Context`] of a node in the committed tree matching `id`.
fn find_context_in_committed(runtime: &UiRuntime, id: &NodeId) -> Option<Context> {
    let root = runtime.tree_root()?;
    find_context_rec(root, id)
}

fn find_context_rec(node: &crate::Node, target: &NodeId) -> Option<Context> {
    if NodeId::from_context(&node.ctx) == *target {
        return Some(node.ctx.clone());
    }
    node.children
        .iter()
        .find_map(|c| find_context_rec(c, target))
}

/// Dispatch a [`NormalizedInput`] exclusively through
/// [`UiRuntime::event_dispatch`] (RND-R-07, RA §8.3–8.4).
pub fn dispatch_input(
    runtime: &UiRuntime,
    scene: &Scene,
    display_list: &DisplayList,
    input: NormalizedInput,
) -> DispatchOutcome {
    let mut text_edit_value: Option<String> = None;
    let (target_id, kind, payload) = match input {
        NormalizedInput::Click { x, y } => match hit_test(display_list, scene, x, y) {
            HitOutcome::Target(id) => (id, "on_click", Vec::new()),
            HitOutcome::Disabled(id) => return DispatchOutcome::DroppedDisabled(id),
            HitOutcome::None => return DispatchOutcome::NoOp,
        },
        NormalizedInput::TextEdit { target, new_value } => {
            let Some(id) = target else {
                return DispatchOutcome::NoOp;
            };
            text_edit_value = Some(new_value.clone());
            (id, "on_input", new_value.into_bytes())
        }
        NormalizedInput::Submit { target } => {
            let Some(id) = target else {
                return DispatchOutcome::NoOp;
            };
            (id, "on_submit", Vec::new())
        }
        NormalizedInput::Focus { target, focused } => {
            let Some(id) = target else {
                return DispatchOutcome::NoOp;
            };
            (id, "on_focus", vec![u8::from(focused)])
        }
    };

    // Staleness guard (§8.4): drop if no longer in the current scene.
    let Some(_scene_node): Option<&SceneNode> = scene.find(&target_id) else {
        return DispatchOutcome::NoOp;
    };

    // Resolve exact committed Context (preferring live committed tree).
    let Some(target_ctx) =
        find_context_in_committed(runtime, &target_id).or_else(|| context_from_node_id(&target_id))
    else {
        return DispatchOutcome::NoOp;
    };

    // ADR-0051 pre-dispatch step (write-then-dispatch): if the committed
    // target is a bound `TextField` (`value: PropValue::State`), write the
    // full new text into the bound slot *before* the handler runs. The
    // handler is NOT invoked when the write fails.
    if let Some(new_value) = text_edit_value
        && let Some(value_handle) = bound_state_handle(runtime, &target_id)
        && let Err(_error) = runtime.textfield_value_write(value_handle, &new_value)
    {
        return DispatchOutcome::ValueNotWritten(target_id);
    }

    let ev = Event::make(target_ctx, kind, payload, None);
    if runtime.event_dispatch(ev) {
        DispatchOutcome::Dispatched(target_id)
    } else {
        DispatchOutcome::NoOp
    }
}

/// Find the committed node's bound `State<String>` handle for `target_id`
/// (ADR-0051): `Some(handle)` when the committed target exists and its
/// `value` property is `PropValue::State(h)`.
fn bound_state_handle(runtime: &UiRuntime, target_id: &NodeId) -> Option<crate::Handle> {
    let root = runtime.tree_root()?;
    let mut stack: Vec<&crate::Node> = vec![root];
    while let Some(node) = stack.pop() {
        if crate::layout::NodeId::from_context(&node.ctx) == *target_id {
            return node
                .props
                .iter()
                .find(|(name, _)| name == "value")
                .and_then(|(_, value)| match value {
                    crate::PropValue::State(handle) => Some(*handle),
                    _ => None,
                });
        }
        for child in &node.children {
            stack.push(child);
        }
    }
    None
}
