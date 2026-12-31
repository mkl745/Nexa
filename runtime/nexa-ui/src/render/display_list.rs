//! Stage ④: pure display-list emitter (`docs/ui/RENDERING_ARCHITECTURE.md` §6,
//! `ADR-0024`).
//!
//! [`emit_display_list`] is a pure function of `(&Scene, Option<&NodeId>)`.
//! Focus is a paint input only and never changes geometry (RND-INV-3/10).

use std::fmt::Write as _;

use crate::graphics::{TokenId, color_tokens, focus_ring_rect};
use crate::layout::{Direction, NodeId, Rect};
use crate::nav::TransitionTransforms;
use crate::render::scene::{
    Content, LeafPresentation, NativeSlotKind, Scene, SceneDiagnostic, SceneNode, escape_json,
    node_id_str,
};
use crate::text::{ShapedText, shaped::write_lines_json};

/// Version of the canonical 9D display-list command set (RA §6.1).
pub const LIST_VERSION: u32 = 1;

/// Version of the additive v2 command set (ADR-0052): v1 commands plus the
/// transform/opacity composition commands used for route transitions.
/// A list contains v2 commands only when it wraps transition scopes.
pub const LIST_VERSION_V2: u32 = 2;

/// Display-list viewport metadata copied from [`Scene`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DisplayListViewport {
    /// Viewport width in LU.
    pub width_raw: i32,
    /// Viewport height in LU.
    pub height_raw: i32,
    /// Logical inline direction.
    pub dir: Direction,
    /// Metrics identity string.
    pub metrics_id: String,
}

/// One platform-agnostic draw command (RA §6.2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    /// Axis-aligned rectangle fill.
    FillRect {
        /// Owning node identity.
        node: NodeId,
        /// Exact LU frame.
        rect: Rect,
        /// Paint token reference.
        paint: TokenId,
    },
    /// Push clip rectangle (balanced with [`Command::PopClip`]).
    PushClip {
        /// Node establishing the clip.
        node: NodeId,
        /// Exact LU clip rectangle.
        rect: Rect,
    },
    /// Pop clip rectangle.
    PopClip {
        /// Node whose clip is popped.
        node: NodeId,
    },
    /// Draw shaped text produced by the 9E text pipeline (`ADR-0025`).
    DrawText {
        /// Owning node identity.
        node: NodeId,
        /// Exact LU frame.
        frame: Rect,
        /// Raw text string.
        text: String,
        /// Logical inline direction.
        dir: Direction,
        /// Paint token for glyphs.
        paint: TokenId,
        /// 9E shaped glyph runs and metrics.
        shaped: ShapedText,
    },
    /// Structural-mode placeholder for text-bearing nodes without shaped runs
    /// (RND-INV-11).
    TextPlaceholder {
        /// Owning node identity.
        node: NodeId,
        /// Exact LU frame.
        rect: Rect,
        /// Explicit reason this node is a placeholder.
        reason: String,
    },
    /// MVP 4 image placeholder (GFX-R-08, OQ-RND-10).
    DrawImagePlaceholder {
        /// Owning node identity.
        node: NodeId,
        /// Exact LU frame.
        rect: Rect,
        /// Source asset reference.
        source: String,
        /// Paint token for the placeholder fill.
        paint: TokenId,
    },
    /// Presentation-only native leaf slot at an engine-computed frame
    /// (RA §4.1, §6.2, RND-R-11).
    PresentNativeLeaf {
        /// Owning node identity.
        node: NodeId,
        /// Kind of native slot.
        slot_kind: NativeSlotKind,
        /// Exact LU frame the host MUST honour without resizing.
        rect: Rect,
    },
    /// Focus indicator drawn inside the focused node's frame (A11Y §6.4).
    FocusIndicator {
        /// Focused node identity.
        node: NodeId,
        /// Inset LU rectangle inside the node's frame (GFX-INV-3).
        rect: Rect,
        /// Focus-ring paint token.
        paint: TokenId,
    },
    /// Opens a translation scope for the subtree until the matching
    /// [`Command::PopTransform`] (ADR-0052, additive v2).
    PushTransform {
        /// Node establishing the scope (the route subtree root).
        node: NodeId,
        /// X translation in LU (may be negative); nested scopes saturate-add.
        offset_x_lu: i32,
        /// Y translation in LU (MVP 4 emitters always emit `0`).
        offset_y_lu: i32,
    },
    /// Closes the most recent matching [`Command::PushTransform`] (v2).
    PopTransform {
        /// Node whose transform scope is popped.
        node: NodeId,
    },
    /// Opens an opacity scope (permille, `0..=1000`) until the matching
    /// [`Command::PopOpacity`] (ADR-0052, additive v2).
    PushOpacity {
        /// Node establishing the scope (the route subtree root).
        node: NodeId,
        /// Opacity in permille `[0, 1000]`; nested scopes multiply
        /// (`floor(parent * child / 1000)`).
        opacity_permille: u32,
    },
    /// Closes the most recent matching [`Command::PushOpacity`] (v2).
    PopOpacity {
        /// Node whose opacity scope is popped.
        node: NodeId,
    },
}

impl Command {
    /// Returns the `NodeId` associated with this command.
    #[must_use]
    pub fn node(&self) -> &NodeId {
        match self {
            Self::FillRect { node, .. }
            | Self::PushClip { node, .. }
            | Self::PopClip { node }
            | Self::DrawText { node, .. }
            | Self::TextPlaceholder { node, .. }
            | Self::DrawImagePlaceholder { node, .. }
            | Self::PresentNativeLeaf { node, .. }
            | Self::FocusIndicator { node, .. }
            | Self::PushTransform { node, .. }
            | Self::PopTransform { node }
            | Self::PushOpacity { node, .. }
            | Self::PopOpacity { node } => node,
        }
    }

    /// True if this command is part of the v2 composition set (ADR-0052).
    #[must_use]
    pub fn is_v2(&self) -> bool {
        matches!(
            self,
            Self::PushTransform { .. }
                | Self::PopTransform { .. }
                | Self::PushOpacity { .. }
                | Self::PopOpacity { .. }
        )
    }
}

/// Ordered, deterministic, device-independent display list (RA §6.1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DisplayList {
    /// 9D display-list version (`1`).
    pub list_version: u32,
    /// Viewport metadata copied from `Scene`.
    pub viewport: DisplayListViewport,
    /// Canonical ordered draw commands.
    pub commands: Vec<Command>,
    /// Diagnostics propagated from `Scene` plus any emission diagnostics.
    pub diagnostics: Vec<SceneDiagnostic>,
}

impl DisplayList {
    /// Canonical JSON serialization for byte-exact determinism / golden tests.
    #[must_use]
    pub fn to_json(&self) -> String {
        let mut out = String::new();
        let _ = write!(
            out,
            "{{\"list_version\":{},\"viewport\":{{\"width\":{},\"height\":{},\"dir\":\"{}\",\"metrics_id\":\"{}\"}},\"commands\":[",
            self.list_version,
            self.viewport.width_raw,
            self.viewport.height_raw,
            self.viewport.dir.as_str(),
            escape_json(&self.viewport.metrics_id),
        );
        for (i, cmd) in self.commands.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            write_command_json(cmd, &mut out);
        }
        out.push_str("],\"diagnostics\":[");
        for (i, d) in self.diagnostics.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            let _ = write!(
                out,
                "{{\"node\":\"{}\",\"message\":\"{}\"}}",
                node_id_str(&d.node),
                escape_json(&d.message)
            );
        }
        out.push_str("]}");
        out
    }
}

/// Pure function emitting a [`DisplayList`] from a [`Scene`] and optional
/// focused [`NodeId`] (RA §6.1–6.3, ADR-0024).
#[must_use]
pub fn emit_display_list(scene: &Scene, focus: Option<&NodeId>) -> DisplayList {
    let mut commands = Vec::new();
    let mut diagnostics = Vec::new();
    emit_layer(scene, focus, &mut commands, &mut diagnostics);

    DisplayList {
        list_version: LIST_VERSION,
        viewport: DisplayListViewport {
            width_raw: scene.viewport.width_raw,
            height_raw: scene.viewport.height_raw,
            dir: scene.viewport.dir,
            metrics_id: scene.viewport.metrics_id.clone(),
        },
        commands,
        diagnostics,
    }
}

/// Emits the command stream and diagnostics of one scene (paint layers are
/// emitted in paint order for transition composition).
fn emit_layer(
    scene: &Scene,
    focus: Option<&NodeId>,
    commands: &mut Vec<Command>,
    diagnostics: &mut Vec<SceneDiagnostic>,
) {
    diagnostics.extend(scene.diagnostics.iter().cloned());
    emit_node(
        &scene.root,
        scene.viewport.dir,
        focus,
        None,
        commands,
        diagnostics,
    );
}

/// Composes two route scenes (exiting/entering) into one v2 [`DisplayList`]
/// for an active transition (ADR-0052, `NAVIGATION_ANIMATION.md` §5.2).
///
/// - `exiting_below`: `true` paints the exiting layer first (push/replace);
///   `false` paints it above the entering layer (pop/back).
/// - Both layers are wrapped in `PushTransform`(offset, 0) and
///   `PushOpacity` scopes rooted at each layer's scene-root node id
///   (`offset_y_lu` is always `0` in MVP 4 emission).
/// - The two scenes must carry identical viewports (width/height/dir/
///   metrics_id in LU); a mismatch is `SceneError::TransitionViewportMismatch`.
///
/// The result always carries `list_version: 2`.
///
/// # Errors
///
/// [`SceneError::TransitionViewportMismatch`] when the two scenes disagree on
/// their viewport metadata.
pub fn emit_route_transition(
    exiting: &Scene,
    entering: &Scene,
    focus: Option<&NodeId>,
    transforms: &TransitionTransforms,
    exiting_below: bool,
) -> Result<DisplayList, crate::render::scene::SceneError> {
    if exiting.viewport != entering.viewport {
        return Err(
            crate::render::scene::SceneError::TransitionViewportMismatch {
                reason: "route scene viewports differ (width/height/dir/metrics_id)".to_string(),
            },
        );
    }

    let mut commands = Vec::new();
    let mut diagnostics = Vec::new();
    let layers: [(&Scene, &crate::nav::TransitionTransform); 2] = if exiting_below {
        [
            (exiting, &transforms.exiting),
            (entering, &transforms.entering),
        ]
    } else {
        [
            (entering, &transforms.entering),
            (exiting, &transforms.exiting),
        ]
    };
    for (layer, tf) in layers {
        let node = layer.root.id.clone();
        commands.push(Command::PushTransform {
            node: node.clone(),
            offset_x_lu: tf.offset_x_lu.raw(),
            offset_y_lu: 0,
        });
        commands.push(Command::PushOpacity {
            node: node.clone(),
            opacity_permille: tf.opacity_permille.min(crate::nav::PERMILLE_MAX),
        });
        emit_layer(layer, focus, &mut commands, &mut diagnostics);
        commands.push(Command::PopOpacity { node: node.clone() });
        commands.push(Command::PopTransform { node });
    }

    Ok(DisplayList {
        list_version: LIST_VERSION_V2,
        viewport: DisplayListViewport {
            width_raw: entering.viewport.width_raw,
            height_raw: entering.viewport.height_raw,
            dir: entering.viewport.dir,
            metrics_id: entering.viewport.metrics_id.clone(),
        },
        commands,
        diagnostics,
    })
}

fn is_empty_rect(r: Rect) -> bool {
    r.width.raw() <= 0 || r.height.raw() <= 0
}

/// Default focus-ring border width in LU (2 dp = 128 LU).
const FOCUS_RING_WIDTH_LU: i32 = 128;

fn emit_node(
    node: &SceneNode,
    dir: Direction,
    focus: Option<&NodeId>,
    active_clip: Option<Rect>,
    commands: &mut Vec<Command>,
    diagnostics: &mut Vec<SceneDiagnostic>,
) {
    // RND-INV-4: empty effective clip culls the node and its entire subtree.
    if let Some(clip) = node.clip
        && is_empty_rect(clip)
    {
        return;
    }

    // Push clip only when the effective clip changes from the parent's.
    let pushed_clip = match node.clip {
        Some(clip) if Some(clip) != active_clip => {
            commands.push(Command::PushClip {
                node: node.id.clone(),
                rect: clip,
            });
            true
        }
        _ => false,
    };
    let next_clip = node.clip.or(active_clip);

    // Emit background / content / native leaf per PAINT_ORDER.
    match node.leaf {
        LeafPresentation::NativeSlot(slot_kind) => {
            commands.push(Command::PresentNativeLeaf {
                node: node.id.clone(),
                slot_kind,
                rect: node.frame,
            });
        }
        LeafPresentation::Painted => match &node.content {
            Content::Empty => {
                if let Some(paint) = &node.paint {
                    commands.push(Command::FillRect {
                        node: node.id.clone(),
                        rect: node.frame,
                        paint: paint.clone(),
                    });
                }
            }
            Content::Text { text, shaped, .. } => {
                if let Some(shaped_text) = shaped {
                    let paint = node
                        .paint
                        .clone()
                        .unwrap_or_else(|| color_tokens::id(color_tokens::ON_SURFACE));
                    commands.push(Command::DrawText {
                        node: node.id.clone(),
                        frame: node.frame,
                        text: text.clone(),
                        dir,
                        paint,
                        shaped: shaped_text.clone(),
                    });
                } else {
                    diagnostics.push(SceneDiagnostic {
                        node: node.id.clone(),
                        message: "text placeholder: no shaped text binding".to_string(),
                    });
                    commands.push(Command::TextPlaceholder {
                        node: node.id.clone(),
                        rect: node.frame,
                        reason: "no shaped text binding".to_string(),
                    });
                }
            }
            Content::Label { label, shaped } => {
                if let Some(paint) = &node.paint {
                    commands.push(Command::FillRect {
                        node: node.id.clone(),
                        rect: node.frame,
                        paint: paint.clone(),
                    });
                }
                if let Some(shaped_text) = shaped {
                    commands.push(Command::DrawText {
                        node: node.id.clone(),
                        frame: node.frame,
                        text: label.clone(),
                        dir,
                        paint: color_tokens::id(color_tokens::ON_PRIMARY),
                        shaped: shaped_text.clone(),
                    });
                } else if !label.is_empty() {
                    commands.push(Command::TextPlaceholder {
                        node: node.id.clone(),
                        rect: node.frame,
                        reason: "no shaped label binding".to_string(),
                    });
                }
            }
            Content::Image { source } => {
                let paint = node
                    .paint
                    .clone()
                    .unwrap_or_else(|| color_tokens::id(color_tokens::SURFACE));
                commands.push(Command::DrawImagePlaceholder {
                    node: node.id.clone(),
                    rect: node.frame,
                    source: source.clone(),
                    paint,
                });
            }
            Content::TextInput { .. } => {
                // Handled by NativeSlot above; painted fallback draws outline.
                if let Some(paint) = &node.paint {
                    commands.push(Command::FillRect {
                        node: node.id.clone(),
                        rect: node.frame,
                        paint: paint.clone(),
                    });
                }
            }
        },
    }

    // Children in committed preorder (RND-INV-5).
    for child in &node.children {
        emit_node(child, dir, focus, next_clip, commands, diagnostics);
    }

    // Focus indicator drawn inside the frame, after children (A11Y §6.4, GFX-INV-3).
    if focus == Some(&node.id) {
        let ring = focus_ring_rect(node.frame, FOCUS_RING_WIDTH_LU);
        commands.push(Command::FocusIndicator {
            node: node.id.clone(),
            rect: ring,
            paint: color_tokens::id(color_tokens::FOCUS_RING),
        });
    }

    if pushed_clip {
        commands.push(Command::PopClip {
            node: node.id.clone(),
        });
    }
}

fn write_rect_json(r: Rect, out: &mut String) {
    let _ = write!(
        out,
        "{{\"x\":{},\"y\":{},\"w\":{},\"h\":{}}}",
        r.x.raw(),
        r.y.raw(),
        r.width.raw(),
        r.height.raw()
    );
}

fn write_command_json(cmd: &Command, out: &mut String) {
    match cmd {
        Command::FillRect { node, rect, paint } => {
            let _ = write!(
                out,
                "{{\"cmd\":\"fill_rect\",\"node\":\"{}\",\"rect\":",
                node_id_str(node)
            );
            write_rect_json(*rect, out);
            let _ = write!(out, ",\"paint\":\"{}\"}}", escape_json(&paint.0));
        }
        Command::PushClip { node, rect } => {
            let _ = write!(
                out,
                "{{\"cmd\":\"push_clip\",\"node\":\"{}\",\"rect\":",
                node_id_str(node)
            );
            write_rect_json(*rect, out);
            out.push('}');
        }
        Command::PopClip { node } => {
            let _ = write!(
                out,
                "{{\"cmd\":\"pop_clip\",\"node\":\"{}\"}}",
                node_id_str(node)
            );
        }
        Command::DrawText {
            node,
            frame,
            text,
            dir,
            paint,
            shaped,
        } => {
            let _ = write!(
                out,
                "{{\"cmd\":\"draw_text\",\"node\":\"{}\",\"frame\":",
                node_id_str(node)
            );
            write_rect_json(*frame, out);
            let _ = write!(
                out,
                ",\"text\":\"{}\",\"dir\":\"{}\",\"paint\":\"{}\",\"metrics_id\":\"{}\",\"size_lu\":{},\"line_count\":{},\"lines\":[",
                escape_json(text),
                dir.as_str(),
                escape_json(&paint.0),
                escape_json(shaped.metrics_id.0.as_str()),
                shaped.size_lu.raw(),
                shaped.line_count
            );
            // Additive payload (design §6.5; ADR-0058/0060, PD-36/PD-37):
            // per-line glyph runs in the same byte shape as
            // `ShapedText::to_json`'s lines array. Additive only — commands
            // without this field are untouched and `list_version` is
            // unchanged.
            write_lines_json(&shaped.lines, out);
            out.push_str("]}");
        }
        Command::TextPlaceholder { node, rect, reason } => {
            let _ = write!(
                out,
                "{{\"cmd\":\"text_placeholder\",\"node\":\"{}\",\"rect\":",
                node_id_str(node)
            );
            write_rect_json(*rect, out);
            let _ = write!(out, ",\"reason\":\"{}\"}}", escape_json(reason));
        }
        Command::DrawImagePlaceholder {
            node,
            rect,
            source,
            paint,
        } => {
            let _ = write!(
                out,
                "{{\"cmd\":\"draw_image_placeholder\",\"node\":\"{}\",\"rect\":",
                node_id_str(node)
            );
            write_rect_json(*rect, out);
            let _ = write!(
                out,
                ",\"source\":\"{}\",\"paint\":\"{}\"}}",
                escape_json(source),
                escape_json(&paint.0)
            );
        }
        Command::PresentNativeLeaf {
            node,
            slot_kind,
            rect,
        } => {
            let _ = write!(
                out,
                "{{\"cmd\":\"present_native_leaf\",\"node\":\"{}\",\"slot_kind\":\"{}\",\"rect\":",
                node_id_str(node),
                slot_kind.as_str()
            );
            write_rect_json(*rect, out);
            out.push('}');
        }
        Command::FocusIndicator { node, rect, paint } => {
            let _ = write!(
                out,
                "{{\"cmd\":\"focus_indicator\",\"node\":\"{}\",\"rect\":",
                node_id_str(node)
            );
            write_rect_json(*rect, out);
            let _ = write!(out, ",\"paint\":\"{}\"}}", escape_json(&paint.0));
        }
        Command::PushTransform {
            node,
            offset_x_lu,
            offset_y_lu,
        } => {
            let _ = write!(
                out,
                "{{\"cmd\":\"push_transform\",\"node\":\"{}\",\"dx\":{},\"dy\":{}}}",
                node_id_str(node),
                offset_x_lu,
                offset_y_lu
            );
        }
        Command::PopTransform { node } => {
            let _ = write!(
                out,
                "{{\"cmd\":\"pop_transform\",\"node\":\"{}\"}}",
                node_id_str(node)
            );
        }
        Command::PushOpacity {
            node,
            opacity_permille,
        } => {
            let _ = write!(
                out,
                "{{\"cmd\":\"push_opacity\",\"node\":\"{}\",\"opacity_permille\":{}}}",
                node_id_str(node),
                opacity_permille
            );
        }
        Command::PopOpacity { node } => {
            let _ = write!(
                out,
                "{{\"cmd\":\"pop_opacity\",\"node\":\"{}\"}}",
                node_id_str(node)
            );
        }
    }
}
