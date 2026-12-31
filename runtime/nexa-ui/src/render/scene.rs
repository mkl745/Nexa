//! Stage ③: pure value-based Scene builder (`docs/ui/RENDERING_ARCHITECTURE.md` §5,
//! `ADR-0024`).
//!
//! [`build_scene`] joins the committed `ui::Node` tree and its 9C
//! [`LayoutIr`] on [`NodeId`], performing the mandatory staleness check (§5.4)
//! because `LayoutIr` carries no commit epoch.

use std::collections::BTreeMap;
use std::fmt;
use std::fmt::Write as _;

use crate::graphics::{TokenId, color_tokens};
use crate::layout::{Direction, LayoutBox, LayoutElementKind, LayoutIr, NodeId, Rect};
use crate::text::ShapedText;
use crate::{Node, PropValue};

/// Version of the canonical 9D Scene data model (RA §5.2).
pub const SCENE_VERSION: u32 = 1;

/// Scene node kind mirroring [`LayoutElementKind`] (RA §5.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SceneKind {
    /// `Column` or `Row` flow container.
    Flow,
    /// `Stack` layered container.
    Stack,
    /// `Scroll` clipping container.
    Scroll,
    /// `Spacer` (kept for total identity mapping; emits no draw commands).
    Spacer,
    /// `Text` leaf.
    Text,
    /// `Button` interactive leaf.
    Button,
    /// `TextField` interactive text-input leaf.
    TextField,
    /// `Image` placeholder leaf.
    Image,
}

impl SceneKind {
    /// Maps from the 9C Layout IR element kind.
    #[must_use]
    pub const fn from_layout(kind: LayoutElementKind) -> Self {
        match kind {
            LayoutElementKind::Column | LayoutElementKind::Row => Self::Flow,
            LayoutElementKind::Stack => Self::Stack,
            LayoutElementKind::Scroll => Self::Scroll,
            LayoutElementKind::Spacer => Self::Spacer,
            LayoutElementKind::Text => Self::Text,
            LayoutElementKind::Button => Self::Button,
            LayoutElementKind::TextField => Self::TextField,
            LayoutElementKind::Image => Self::Image,
        }
    }

    /// Canonical schema spelling.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Flow => "flow",
            Self::Stack => "stack",
            Self::Scroll => "scroll",
            Self::Spacer => "spacer",
            Self::Text => "text",
            Self::Button => "button",
            Self::TextField => "text_field",
            Self::Image => "image",
        }
    }
}

impl fmt::Display for SceneKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Optional shaped text binding supplied by 9E for a text-bearing node
/// (`ADR-0025`, OQ-LAY-02 resolved).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextBinding {
    /// 9E shaped glyph runs and metrics.
    pub shaped: ShapedText,
}

/// Read-only content extracted from the committed tree (RA §5.2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Content {
    /// Containers and `Spacer`.
    Empty,
    /// `Text` element content.
    Text {
        /// Raw text string.
        text: String,
        /// Optional typography role tag (`TextRole`).
        role: Option<u32>,
        /// Optional 9E shaped text (present when text bindings are supplied).
        shaped: Option<ShapedText>,
    },
    /// `Button` label content.
    Label {
        /// Label string.
        label: String,
        /// Optional 9E shaped text for the label.
        shaped: Option<ShapedText>,
    },
    /// `Image` asset reference (placeholder in MVP 4, GFX-R-08).
    Image {
        /// Source asset string.
        source: String,
    },
    /// `TextField` content (`value` is the resolved string when the host
    /// supplied a resolution map via `build_scene_with_values`; never read
    /// from `State<T>` inside scene build).
    TextInput {
        /// Placeholder string.
        placeholder: String,
        /// Whether a `value` state handle is bound.
        bound: bool,
        /// Resolved text from the one-shot resolution map (ADR-0051);
        /// `None` when unresolved or when built via `build_scene`.
        value: Option<String>,
    },
}

/// Interactive event declaration on a scene node (RA §5.2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Interaction {
    /// Event property names this node can emit (`on_click`, `on_input`, ...).
    pub events: Vec<String>,
    /// Whether this node is currently enabled (absent = enabled for `Button`).
    pub enabled: bool,
}

/// Presentation slot kind for native leaves (RA §4.1, §6.2, OQ-RND-04).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NativeSlotKind {
    /// Native text input (IME / selection / cursor).
    TextInput,
}

impl NativeSlotKind {
    /// Canonical schema spelling.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::TextInput => "text_input",
        }
    }
}

/// Whether a node is engine-painted or hosted as a presentation-only native
/// leaf at the engine-computed frame (RA §5.2, RND-R-11).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LeafPresentation {
    /// Drawn by display-list primitives.
    Painted,
    /// Hosted as a native platform view at the engine-computed frame.
    NativeSlot(NativeSlotKind),
}

/// Diagnostic emitted during scene build (ordered, deterministic).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SceneDiagnostic {
    /// Affected node identity.
    pub node: NodeId,
    /// Stable diagnostic message.
    pub message: String,
}

/// Typed errors returned by [`build_scene`] (RA §5.4, §12, RND-R-10).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SceneError {
    /// Committed tree and `LayoutIr` do not match (stale IR).
    InputMismatch {
        /// Specific reason for the mismatch.
        reason: String,
    },
    /// Transition composition attempted on route scenes whose viewports
    /// disagree (ADR-0052); no v2 list is emitted on mismatch.
    TransitionViewportMismatch {
        /// Specific reason for the mismatch.
        reason: String,
    },
    /// Committed element kind outside the UI-2027 §4.7 set.
    UnknownKind {
        /// Node identity.
        node: NodeId,
        /// Unrecognised kind name.
        kind: String,
    },
}

impl fmt::Display for SceneError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InputMismatch { reason } => {
                write!(f, "scene input mismatch (stale Layout IR): {reason}")
            }
            Self::TransitionViewportMismatch { reason } => {
                write!(f, "transition route scene viewports differ: {reason}")
            }
            Self::UnknownKind { node, kind } => {
                write!(f, "unknown element kind `{kind}` at {node:?}")
            }
        }
    }
}

impl std::error::Error for SceneError {}

/// Viewport metadata copied verbatim from [`LayoutIr`] (RA §5.2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SceneViewport {
    /// Viewport width in LU.
    pub width_raw: i32,
    /// Viewport height in LU.
    pub height_raw: i32,
    /// Logical inline direction.
    pub dir: Direction,
    /// Metrics identity string copied from `LayoutIr`.
    pub metrics_id: String,
}

/// One node in the immutable [`Scene`] value (RA §5.2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SceneNode {
    /// Stable identity (exactly the Layout IR / committed [`NodeId`]).
    pub id: NodeId,
    /// Node kind.
    pub kind: SceneKind,
    /// Exact frame copied from `LayoutIr` (RND-INV-3).
    pub frame: Rect,
    /// Effective clip = intersection of all ancestor clips and this node's
    /// own `LayoutIr` clip (RND-INV-4). `None` means unclipped.
    pub clip: Option<Rect>,
    /// Copied verbatim from `LayoutIr` (diagnostic, never a clip).
    pub overflow: bool,
    /// Opaque paint token reference (9E owns values, OQ-RND-01).
    pub paint: Option<TokenId>,
    /// Content extracted read-only from the committed tree.
    pub content: Content,
    /// Interactive event capabilities, if any.
    pub interaction: Option<Interaction>,
    /// Painted vs native leaf slot.
    pub leaf: LeafPresentation,
    /// Children in committed preorder (`Fragment` flattened by 9C).
    pub children: Vec<SceneNode>,
}

/// Immutable Scene value produced per commit (RA §5.2, ADR-0024).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Scene {
    /// 9D scene schema version (`1`).
    pub scene_version: u32,
    /// Provenance copy of `LayoutIr::model_version`.
    pub layout_version: u32,
    /// Viewport provenance copied from `LayoutIr`.
    pub viewport: SceneViewport,
    /// Root scene node.
    pub root: SceneNode,
    /// Ordered, deterministic diagnostics.
    pub diagnostics: Vec<SceneDiagnostic>,
}

impl Scene {
    /// Canonical JSON serialization for byte-exact determinism / golden tests
    /// (RND-INV-2).
    #[must_use]
    pub fn to_json(&self) -> String {
        let mut out = String::new();
        let _ = write!(
            out,
            "{{\"scene_version\":{},\"layout_version\":{},\"viewport\":{{\"width\":{},\"height\":{},\"dir\":\"{}\",\"metrics_id\":\"{}\"}},\"root\":",
            self.scene_version,
            self.layout_version,
            self.viewport.width_raw,
            self.viewport.height_raw,
            self.viewport.dir.as_str(),
            escape_json(&self.viewport.metrics_id),
        );
        write_scene_node_json(&self.root, &mut out);
        out.push_str(",\"diagnostics\":[");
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

    /// Preorder lookup of a scene node by [`NodeId`].
    #[must_use]
    pub fn find(&self, id: &NodeId) -> Option<&SceneNode> {
        find_scene_node(&self.root, id)
    }
}

fn find_scene_node<'a>(node: &'a SceneNode, id: &NodeId) -> Option<&'a SceneNode> {
    if &node.id == id {
        return Some(node);
    }
    node.children.iter().find_map(|c| find_scene_node(c, id))
}

/// Pure function building a [`Scene`] from a committed `ui::Node` tree and
/// its 9C [`LayoutIr`] (RA §5.2–5.4, ADR-0024).
///
/// Performs the mandatory staleness check (§5.4):
/// 1. Every committed non-`Fragment` node has a corresponding `LayoutBox`.
/// 2. Every `LayoutBox`'s `NodeId` resolves to a committed node (except
///    `NodeId::synthetic_root()`).
pub fn build_scene(
    committed: &Node,
    layout_ir: &LayoutIr,
    text_bindings: &BTreeMap<NodeId, TextBinding>,
    dir: Direction,
) -> Result<Scene, SceneError> {
    // Default builder (RA §5.2): TextField `value` content is always `None`.
    build_scene_with_values(committed, layout_ir, text_bindings, dir, &BTreeMap::new())
}

/// Build the scene with an explicit resolution map for bound `TextField`
/// values (`ADR-0051`). `resolved` maps `NodeId` → current string, usually
/// produced by [`crate::UiRuntime::resolved_text_values`] at commit time.
/// Scene build never reads `State<T>`; `resolved` is an explicit input like
/// `layout_ir`. Deterministic: same tree + same input ⇒ identical output.
///
/// # Errors
/// Same variants as [`build_scene`].
pub fn build_scene_with_values(
    committed: &Node,
    layout_ir: &LayoutIr,
    text_bindings: &BTreeMap<NodeId, TextBinding>,
    dir: Direction,
    resolved: &BTreeMap<NodeId, String>,
) -> Result<Scene, SceneError> {
    // Index committed non-Fragment nodes by NodeId.
    let mut committed_map: BTreeMap<NodeId, &Node> = BTreeMap::new();
    collect_committed(committed, &mut committed_map)?;

    // Index LayoutIr boxes by NodeId.
    let mut layout_ids: BTreeMap<NodeId, ()> = BTreeMap::new();
    collect_layout_ids(&layout_ir.root, &mut layout_ids);

    // Staleness check (1): every committed non-Fragment node must exist in LayoutIr.
    for id in committed_map.keys() {
        if !layout_ids.contains_key(id) {
            return Err(SceneError::InputMismatch {
                reason: format!("committed node {id:?} missing from Layout IR"),
            });
        }
    }

    // Staleness check (2): every LayoutIr box must exist in committed tree
    // (synthetic root excepted).
    let synthetic = NodeId::synthetic_root();
    for id in layout_ids.keys() {
        if id != &synthetic && !committed_map.contains_key(id) {
            return Err(SceneError::InputMismatch {
                reason: format!("Layout IR box {id:?} missing from committed tree"),
            });
        }
    }

    let mut diagnostics = Vec::new();
    let root = build_scene_node(
        &layout_ir.root,
        &committed_map,
        text_bindings,
        None,
        &mut diagnostics,
        resolved,
    );

    let metrics_id = layout_ir.metrics.0.clone();

    Ok(Scene {
        scene_version: SCENE_VERSION,
        layout_version: layout_ir.model_version,
        viewport: SceneViewport {
            width_raw: layout_ir.viewport.width.raw(),
            height_raw: layout_ir.viewport.height.raw(),
            dir,
            metrics_id,
        },
        root,
        diagnostics,
    })
}

fn collect_committed<'a>(
    node: &'a Node,
    map: &mut BTreeMap<NodeId, &'a Node>,
) -> Result<(), SceneError> {
    if node.kind == "Fragment" {
        for child in &node.children {
            collect_committed(child, map)?;
        }
        return Ok(());
    }
    let id = NodeId::from_context(&node.ctx);
    if !matches!(
        node.kind.as_str(),
        "Column"
            | "Row"
            | "Stack"
            | "Scroll"
            | "Spacer"
            | "Text"
            | "Button"
            | "TextField"
            | "Image"
    ) {
        return Err(SceneError::UnknownKind {
            node: id,
            kind: node.kind.clone(),
        });
    }
    map.insert(id, node);
    for child in &node.children {
        collect_committed(child, map)?;
    }
    Ok(())
}

fn collect_layout_ids(lbox: &LayoutBox, map: &mut BTreeMap<NodeId, ()>) {
    map.insert(lbox.node.clone(), ());
    for child in &lbox.children {
        collect_layout_ids(child, map);
    }
}

/// Exact integer intersection of two LU rectangles (RND-INV-4).
#[must_use]
pub fn intersect_rect(a: Rect, b: Rect) -> Rect {
    let x0 = a.x.raw().max(b.x.raw());
    let y0 = a.y.raw().max(b.y.raw());
    let x1 =
        a.x.raw()
            .saturating_add(a.width.raw())
            .min(b.x.raw().saturating_add(b.width.raw()));
    let y1 =
        a.y.raw()
            .saturating_add(a.height.raw())
            .min(b.y.raw().saturating_add(b.height.raw()));
    let w = (x1.saturating_sub(x0)).max(0);
    let h = (y1.saturating_sub(y0)).max(0);
    Rect {
        x: crate::layout::Lu::from_raw(x0),
        y: crate::layout::Lu::from_raw(y0),
        width: crate::layout::Lu::from_raw(w),
        height: crate::layout::Lu::from_raw(h),
    }
}

fn build_scene_node(
    lbox: &LayoutBox,
    committed_map: &BTreeMap<NodeId, &Node>,
    text_bindings: &BTreeMap<NodeId, TextBinding>,
    ancestor_clip: Option<Rect>,
    diagnostics: &mut Vec<SceneDiagnostic>,
    resolved: &BTreeMap<NodeId, String>,
) -> SceneNode {
    let effective_clip = match (ancestor_clip, lbox.clip) {
        (Some(a), Some(b)) => Some(intersect_rect(a, b)),
        (Some(a), None) => Some(a),
        (None, Some(b)) => Some(b),
        (None, None) => None,
    };

    let kind = SceneKind::from_layout(lbox.kind);
    let committed = committed_map.get(&lbox.node).copied();

    let (paint, content, interaction, leaf) = match lbox.kind {
        LayoutElementKind::Column | LayoutElementKind::Row | LayoutElementKind::Stack => {
            (None, Content::Empty, None, LeafPresentation::Painted)
        }
        LayoutElementKind::Scroll => (None, Content::Empty, None, LeafPresentation::Painted),
        LayoutElementKind::Spacer => (None, Content::Empty, None, LeafPresentation::Painted),
        LayoutElementKind::Text => {
            let text = committed
                .and_then(|n| get_str_prop(n, "text"))
                .unwrap_or_default();
            let role = committed.and_then(|n| get_u32_prop(n, "role"));
            let shaped = text_bindings.get(&lbox.node).map(|b| b.shaped.clone());
            (
                Some(color_tokens::id(color_tokens::ON_SURFACE)),
                Content::Text { text, role, shaped },
                None,
                LeafPresentation::Painted,
            )
        }
        LayoutElementKind::Button => {
            let label = committed
                .and_then(|n| get_str_prop(n, "label"))
                .unwrap_or_default();
            let enabled = committed
                .and_then(|n| get_bool_prop(n, "enabled"))
                .unwrap_or(true);
            let shaped = text_bindings.get(&lbox.node).map(|b| b.shaped.clone());
            let mut events = Vec::new();
            if committed.is_some_and(|n| has_prop(n, "on_click")) {
                events.push("on_click".to_string());
            }
            let paint_token = if enabled {
                color_tokens::PRIMARY
            } else {
                color_tokens::DISABLED_SURFACE
            };
            (
                Some(color_tokens::id(paint_token)),
                Content::Label { label, shaped },
                Some(Interaction { events, enabled }),
                LeafPresentation::Painted,
            )
        }
        LayoutElementKind::TextField => {
            let placeholder = committed
                .and_then(|n| get_str_prop(n, "placeholder"))
                .unwrap_or_default();
            let bound = committed
                .is_some_and(|n| matches!(get_prop(n, "value"), Some(PropValue::State(_))));
            let value = resolved.get(&lbox.node).cloned();
            let mut events = Vec::new();
            if let Some(n) = committed {
                for name in ["on_input", "on_submit", "on_focus"] {
                    if has_prop(n, name) {
                        events.push(name.to_string());
                    }
                }
            }
            (
                Some(color_tokens::id(color_tokens::OUTLINE)),
                Content::TextInput {
                    placeholder,
                    bound,
                    value,
                },
                Some(Interaction {
                    events,
                    enabled: true,
                }),
                LeafPresentation::NativeSlot(NativeSlotKind::TextInput),
            )
        }
        LayoutElementKind::Image => {
            let source = committed
                .and_then(|n| get_str_prop(n, "source"))
                .unwrap_or_default();
            diagnostics.push(SceneDiagnostic {
                node: lbox.node.clone(),
                message: format!("image placeholder: {source}"),
            });
            (
                Some(color_tokens::id(color_tokens::SURFACE)),
                Content::Image { source },
                None,
                LeafPresentation::Painted,
            )
        }
    };

    let children = lbox
        .children
        .iter()
        .map(|child| {
            build_scene_node(
                child,
                committed_map,
                text_bindings,
                effective_clip,
                diagnostics,
                resolved,
            )
        })
        .collect();

    SceneNode {
        id: lbox.node.clone(),
        kind,
        frame: lbox.frame,
        clip: effective_clip,
        overflow: lbox.overflow,
        paint,
        content,
        interaction,
        leaf,
        children,
    }
}

fn get_prop<'a>(node: &'a Node, name: &str) -> Option<&'a PropValue> {
    node.props.iter().find(|(k, _)| k == name).map(|(_, v)| v)
}

fn has_prop(node: &Node, name: &str) -> bool {
    get_prop(node, name).is_some()
}

fn get_str_prop(node: &Node, name: &str) -> Option<String> {
    match get_prop(node, name) {
        Some(PropValue::Str(s)) => Some(s.clone()),
        _ => None,
    }
}

fn get_u32_prop(node: &Node, name: &str) -> Option<u32> {
    match get_prop(node, name) {
        Some(PropValue::U32(v)) => Some(*v),
        _ => None,
    }
}

fn get_bool_prop(node: &Node, name: &str) -> Option<bool> {
    match get_prop(node, name) {
        Some(PropValue::Bool(b)) => Some(*b),
        _ => None,
    }
}

pub(crate) fn node_id_str(id: &NodeId) -> String {
    match id.path() {
        None => "synthetic_root".to_string(),
        Some(frames) => {
            let mut s = String::new();
            for (i, f) in frames.iter().enumerate() {
                if i > 0 {
                    s.push('/');
                }
                let _ = write!(s, "{}:{}", f.slot, f.key);
            }
            s
        }
    }
}

pub(crate) fn escape_json(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out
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

fn write_scene_node_json(node: &SceneNode, out: &mut String) {
    let _ = write!(
        out,
        "{{\"id\":\"{}\",\"kind\":\"{}\",\"frame\":",
        node_id_str(&node.id),
        node.kind.as_str()
    );
    write_rect_json(node.frame, out);
    out.push_str(",\"clip\":");
    match node.clip {
        Some(c) => write_rect_json(c, out),
        None => out.push_str("null"),
    }
    let _ = write!(out, ",\"overflow\":{},\"paint\":", node.overflow);
    match &node.paint {
        Some(p) => {
            let _ = write!(out, "\"{}\"", escape_json(&p.0));
        }
        None => out.push_str("null"),
    }
    let _ = write!(out, ",\"leaf\":");
    match node.leaf {
        LeafPresentation::Painted => out.push_str("\"painted\""),
        LeafPresentation::NativeSlot(k) => {
            let _ = write!(out, "{{\"native_slot\":\"{}\"}}", k.as_str());
        }
    }
    out.push_str(",\"children\":[");
    for (i, c) in node.children.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        write_scene_node_json(c, out);
    }
    out.push_str("]}");
}
