//! Accessibility: Semantics IR v1 and the focus model
//! (`docs/ui/ACCESSIBILITY.md` §§3–6, ADR-0027).
//!
//! [`build_semantics`] is the pure function of A11Y §3.1 —
//! `build_semantics(committed, layout_ir, dir, focus, metrics_id) -> SemanticsIr` —
//! a value like the Scene and display list (ADR-0024/0027). It reads the
//! committed tree's props, the Layout IR's provenance, the viewport
//! direction, and the renderer's focus input: no clock, locale, platform API,
//! or `State<T>` handle is read (A11Y-INV-1, T-A11Y-PURITY), and its output
//! never feeds back into layout (A11Y-INV-5: focus and semantics are not
//! layout inputs).
//!
//! [`build_semantics_with_values`] (ADR-0051) accepts an additional explicit
//! input, `resolved: &BTreeMap<NodeId, String>` — one-shot resolved bound
//! `TextField` contents produced by the host at commit time. No `State<T>`
//! is read either way; with a `resolved` entry present, a `TextField` emits
//! `value: Some(s)`, otherwise `value: None`. Same tree + same input ⇒
//! byte-identical output (deterministic).
//!
//! MVP 4 scope is A11Y §3.5 option (b): `hint`, `checked`, `expanded`,
//! `busy`, live regions, heading levels above 1, and a disabled `TextField`
//! have no source trigger and stay unset — no semantics are invented for
//! them (OQ-A11Y-01/02, decided 2026-12-19).

use std::collections::BTreeMap;
use std::fmt;
use std::fmt::Write as _;

use crate::layout::{Direction, LayoutIr, MetricsId, NodeId};
use crate::{Node, PropValue};

/// Semantics IR version (A11Y §3.1: owned by 9E; additive role changes bump
/// this).
pub const SEMANTICS_VERSION: u32 = 1;

/// Closed role vocabulary v1 (A11Y §3.2, OQ-RND-08).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SemanticRole {
    /// `Button` — activatable; carries `disabled`.
    Button,
    /// `TextField` — editable; the only focusable text entry.
    TextInput,
    /// `Text` — static text; `label` is the content.
    Text,
    /// `Text` with `role: Heading` — level 1 in v1 (no level vocabulary).
    Heading,
    /// `Image` — `label` from `a11y_label`.
    Image,
    /// `Scroll` — container announcing a scrollable region.
    ScrollView,
    /// **Reserved** role, emitted only as the root-anchor structural wrapper
    /// — the single documented exception of A11Y §3.2/§3.5 (recorded in
    /// those sections and in the impl report).
    Container,
}

impl SemanticRole {
    /// Canonical schema spelling (§3.2).
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Button => "button",
            Self::TextInput => "text_input",
            Self::Text => "text",
            Self::Heading => "heading",
            Self::Image => "image",
            Self::ScrollView => "scroll_view",
            Self::Container => "container",
        }
    }
}

impl fmt::Display for SemanticRole {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Semantic state (A11Y §3.1).
///
/// `checked`/`expanded`/`busy` exist so the model does not churn when a
/// trigger arrives; they are always `None` in MVP 4 (§3.5, OQ-A11Y-01).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SemanticState {
    /// Button `enabled` (absent = enabled); `false` always for TextField.
    pub disabled: bool,
    /// From the renderer's focus input, never from state (§6.3).
    pub focused: bool,
    /// NOT MVP 4 — always `None`.
    pub checked: Option<bool>,
    /// NOT MVP 4 — always `None`.
    pub expanded: Option<bool>,
    /// NOT MVP 4 — always `None`.
    pub busy: Option<bool>,
}

impl SemanticState {
    /// The MVP 4 state for a node at the given focus input.
    #[must_use]
    pub fn new(disabled: bool, focused: bool) -> Self {
        Self {
            disabled,
            focused,
            checked: None,
            expanded: None,
            busy: None,
        }
    }
}

/// One node of the pruned semantic tree (A11Y §3.1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SemanticNode {
    /// Exactly the layout/scene identity (A11Y-R-02, no second id space).
    pub id: NodeId,
    /// §3.2 role.
    pub role: SemanticRole,
    /// Resolved text alternative (§5); `None` only with a diagnostic.
    pub label: Option<String>,
    /// Always `None` in v1 — no source property (§3.5).
    pub hint: Option<String>,
    /// TextField content — always `None` in MVP 4 (OQ-A11Y-02).
    pub value: Option<String>,
    /// §3.1 state.
    pub state: SemanticState,
    /// Enabled Button or TextField (§6.1).
    pub focusable: bool,
    /// Preorder index over focusable nodes; `None` when not focusable (§6.2).
    pub focus_order: Option<u32>,
    /// Pruned children in committed order (§3.4).
    pub children: Vec<SemanticNode>,
}

/// A diagnostic entry (A11Y §3.1/§5.2, impl decision D-16).
///
/// No code family is allocated here (A11Y §5.2, design D18): `message` is a
/// deterministic, code-free description, and `node` keeps the entry in the
/// same identity space as everything else (A11Y-R-02). §3.1 names the
/// `SemanticDiagnostic` type without defining its fields; this minimal
/// `{ node, message }` shape is the implementation's completion of that
/// schema and is recorded as decision D-16 in the impl report.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SemanticDiagnostic {
    /// The affected node's identity (the committed root for tree-level
    /// entries such as an unknown element kind).
    pub node: NodeId,
    /// Deterministic description, no `E####`/`P####`/`W1xxx` code.
    pub message: String,
}

/// Canonical versioned Semantics IR result (A11Y §3.1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SemanticsIr {
    /// [`SEMANTICS_VERSION`].
    pub version: u32,
    /// The `LayoutIr::model_version` this tree accompanies.
    pub layout_version: u32,
    /// Viewport direction of the accompanying layout.
    pub viewport_dir: Direction,
    /// Single root — the root-anchor wrapper when the committed root itself
    /// is not a semantic node (§3.1 single-root schema).
    pub root: SemanticNode,
    /// Missing labels, empty text, unknown kinds (§5.2, A11Y-R-10).
    pub diagnostics: Vec<SemanticDiagnostic>,
}

/// Builds the Semantics IR from the committed tree and its layout
/// (A11Y §3.1). Pure: the same inputs give byte-identical output
/// (A11Y-INV-1).
///
/// `metrics_id` is the declared provenance input of the §3.1 signature — the
/// metrics identity the tree accompanies (the "theme scale" of the rules
/// list). No v1 field varies with it: semantics are presentation state, not
/// measured geometry, so the value is accepted for signature parity with
/// `build_scene` and recorded as decision D-17 in the impl report.
pub fn build_semantics(
    committed: &Node,
    layout_ir: &LayoutIr,
    dir: Direction,
    focus: Option<&NodeId>,
    metrics_id: &MetricsId,
) -> SemanticsIr {
    // Default builder: TextField `value` is always `None` (back-compat).
    build_semantics_with_values(
        committed,
        layout_ir,
        dir,
        focus,
        metrics_id,
        &BTreeMap::new(),
    )
}

/// Build the Semantics IR with an explicit resolution map for bound
/// `TextField` values (ADR-0051). `resolved` usually comes from
/// [`crate::UiRuntime::resolved_text_values`] at commit time. Semantics
/// build never reads `State<T>`; `resolved` is an explicit input like the
/// rest of the signature. Deterministic (pure function of its inputs).
#[must_use]
pub fn build_semantics_with_values(
    committed: &Node,
    layout_ir: &LayoutIr,
    dir: Direction,
    focus: Option<&NodeId>,
    metrics_id: &MetricsId,
    resolved: &BTreeMap<NodeId, String>,
) -> SemanticsIr {
    let _ = metrics_id; // declared provenance input; no v1 field depends on it
    let root_id = NodeId::from_context(&committed.ctx);
    let mut diagnostics = Vec::new();
    // The root call's sink *is* the top-level survivor list: a pruned root
    // routes its children straight into it (nearest-surviving-ancestor rule).
    let mut top_level = Vec::new();
    visit(committed, focus, &mut top_level, &mut diagnostics, resolved);
    let root = match top_level.len() {
        1 if top_level[0].id == root_id => top_level.pop().expect("one root"),
        survivors => {
            // Root-anchor exception (A11Y §3.2/§3.5): the committed root is
            // not itself a semantic node, so the single-root schema is
            // satisfied by the committed root's own NodeId carrying the
            // reserved `container` role as a purely structural wrapper whose
            // children are the top-level survivors in committed order. This
            // is the ONLY emission of `container` in MVP 4.
            let focused = focus == Some(&root_id);
            let mut wrapper = SemanticNode {
                id: root_id,
                role: SemanticRole::Container,
                label: None,
                hint: None,
                value: None,
                state: SemanticState::new(false, focused),
                focusable: false,
                focus_order: None,
                children: Vec::with_capacity(survivors),
            };
            wrapper.children.append(&mut top_level);
            wrapper
        }
    };
    let mut root = root;
    let mut next_order = 0u32;
    assign_focus_order(&mut root, &mut next_order);
    SemanticsIr {
        version: SEMANTICS_VERSION,
        layout_version: layout_ir.model_version,
        viewport_dir: dir,
        root,
        diagnostics,
    }
}

/// One committed preorder step. `sink` receives this node if it is semantic;
/// pruned (or unknown) nodes hand the *same* `sink` to their children, which
/// is exactly the "attach to the nearest surviving ancestor" rule of §3.1 —
/// for the root call that sink is the top-level survivor list that root
/// assembly consumes.
fn visit(
    node: &Node,
    focus: Option<&NodeId>,
    sink: &mut Vec<SemanticNode>,
    diagnostics: &mut Vec<SemanticDiagnostic>,
    resolved: &BTreeMap<NodeId, String>,
) {
    let id = NodeId::from_context(&node.ctx);
    let focused = focus == Some(&id);
    let mut produced = derive(node, &id, focused, diagnostics, resolved);
    {
        // Children nest under the produced node, or travel to the nearest
        // surviving ancestor's sink unchanged.
        let child_sink: &mut Vec<SemanticNode> = match &mut produced {
            Some(parent) => &mut parent.children,
            None => sink,
        };
        for child in &node.children {
            visit(child, focus, child_sink, diagnostics, resolved);
        }
    }
    if let Some(semantic) = produced {
        sink.push(semantic);
    }
}

/// Derives the semantic node for one committed element (§3.3), or `None`
/// when the element is pruned/unknown. Diagnostics are appended for every
/// missing label and unknown kind (§5.2, A11Y-R-10).
fn derive(
    node: &Node,
    id: &NodeId,
    focused: bool,
    diagnostics: &mut Vec<SemanticDiagnostic>,
    resolved: &BTreeMap<NodeId, String>,
) -> Option<SemanticNode> {
    let kind = node.kind.as_str();
    let (role, label, disabled, focusable) = match kind {
        "Column" | "Row" | "Stack" | "Spacer" | "Fragment" => return None,
        "Scroll" => (SemanticRole::ScrollView, None, false, false),
        "Text" => {
            let text = str_prop(node, "text");
            let role = if enum_tag(node, "role") == Some(1) {
                SemanticRole::Heading
            } else {
                SemanticRole::Text
            };
            match non_empty(text) {
                Some(value) => (role, Some(value), false, false),
                None => {
                    diagnostics.push(SemanticDiagnostic {
                        node: id.clone(),
                        message: "text content is empty".to_owned(),
                    });
                    (role, None, false, false)
                }
            }
        }
        "Button" => {
            let label = non_empty(str_prop(node, "a11y_label"))
                .or_else(|| non_empty(str_prop(node, "label")));
            if label.is_none() {
                diagnostics.push(SemanticDiagnostic {
                    node: id.clone(),
                    message: "button has no non-empty a11y_label or label".to_owned(),
                });
            }
            // Absent `enabled` = enabled (§3.3).
            let enabled = bool_prop(node, "enabled").unwrap_or(true);
            (SemanticRole::Button, label, !enabled, enabled)
        }
        "TextField" => {
            let label = non_empty(str_prop(node, "placeholder"));
            if label.is_none() {
                diagnostics.push(SemanticDiagnostic {
                    node: id.clone(),
                    message: "text field has no non-empty placeholder".to_owned(),
                });
            }
            // `value` comes from the explicit resolution map (ADR-0051)
            // when the host supplied one; otherwise None (back-compat).
            // T-A11Y-PURITY holds: no State<String> handle is read. §4.7
            // gives TextField no `enabled` property, so `disabled` is
            // always false (§3.5, OQ-A11Y-02 unchanged).
            (SemanticRole::TextInput, label, false, true)
        }
        "Image" => {
            let label = non_empty(str_prop(node, "a11y_label"));
            if label.is_none() {
                diagnostics.push(SemanticDiagnostic {
                    node: id.clone(),
                    message: "image has no non-empty a11y_label".to_owned(),
                });
            }
            (SemanticRole::Image, label, false, false)
        }
        other => {
            // Unknown kind: diagnostic and no semantic node (§3.2,
            // fail-visible); children still attach to the nearest surviving
            // ancestor because `produced` stays None.
            diagnostics.push(SemanticDiagnostic {
                node: id.clone(),
                message: format!("unknown element kind `{other}`"),
            });
            return None;
        }
    };
    let value = if role == SemanticRole::TextInput {
        resolved.get(id).cloned()
    } else {
        None
    };
    Some(SemanticNode {
        id: id.clone(),
        role,
        label,
        hint: None, // NOT MVP 4 (§3.5)
        value,      // ADR-0051 resolution map; None for other roles
        state: SemanticState::new(disabled, focused),
        focusable,
        focus_order: None,
        children: Vec::new(),
    })
}

/// Assigns `focus_order` as the preorder index over focusable nodes
/// (§6.2, A11Y-INV-4: strictly increasing along the traversal).
fn assign_focus_order(node: &mut SemanticNode, next: &mut u32) {
    if node.focusable {
        node.focus_order = Some(*next);
        *next += 1;
    }
    for child in &mut node.children {
        assign_focus_order(child, next);
    }
}

// --- Focus model (§6) -------------------------------------------------------

/// Focusable nodes in traversal order (§6.2: the preorder of focusable
/// nodes, which is also paint order).
#[must_use]
pub fn focus_order(ir: &SemanticsIr) -> Vec<NodeId> {
    let mut order = Vec::new();
    collect_focusable(&ir.root, &mut order);
    order
}

fn collect_focusable(node: &SemanticNode, out: &mut Vec<NodeId>) {
    if node.focusable {
        out.push(node.id.clone());
    }
    for child in &node.children {
        collect_focusable(child, out);
    }
}

/// Clears focus if the identity is no longer a focusable node of this tree
/// (§6.3: focus loss on unmount — clear to none, never restore;
/// OQ-A11Y-03 records restoration as out of scope).
#[must_use]
pub fn resolve_focus(ir: &SemanticsIr, focus: Option<&NodeId>) -> Option<NodeId> {
    let focus = focus?;
    focus_order(ir)
        .into_iter()
        .find(|candidate| candidate == focus)
}

/// Tab / Shift+Tab transition (§6.5), wrapping at both ends (§6.2).
///
/// `None` (no focus, the §6.3 initial state) enters at the first focusable
/// for Tab and the last for Shift+Tab. A stale identity — the focused node
/// unmounted — is treated as `None`, i.e. focus was cleared for that frame.
#[must_use]
pub fn next_focus(ir: &SemanticsIr, current: Option<&NodeId>) -> Option<NodeId> {
    step_focus(ir, current, true)
}

/// See [`next_focus`] — Shift+Tab direction.
#[must_use]
pub fn prev_focus(ir: &SemanticsIr, current: Option<&NodeId>) -> Option<NodeId> {
    step_focus(ir, current, false)
}

fn step_focus(ir: &SemanticsIr, current: Option<&NodeId>, forward: bool) -> Option<NodeId> {
    let order = focus_order(ir);
    if order.is_empty() {
        return None;
    }
    let position = current.and_then(|id| order.iter().position(|c| c == id));
    let index = match (position, forward) {
        (Some(index), true) => (index + 1) % order.len(),
        (Some(index), false) => (index + order.len() - 1) % order.len(),
        (None, true) => 0,
        (None, false) => order.len() - 1,
    };
    Some(order[index].clone())
}

// --- Canonical JSON (A11Y §3.1 schema, stable field order) ------------------

impl SemanticsIr {
    /// Serializes the §3.1 schema to canonical UTF-8 JSON with stable field
    /// order (T-A11Y-DUMP goldens pin these bytes).
    #[must_use]
    pub fn to_json(&self) -> String {
        let mut out = String::new();
        let _ = write!(
            out,
            "{{\"version\":{},\"layout_version\":{},\"viewport_dir\":",
            self.version, self.layout_version
        );
        write_json_string(&mut out, self.viewport_dir.as_str());
        out.push_str(",\"root\":");
        write_node(&mut out, &self.root);
        out.push_str(",\"diagnostics\":[");
        for (index, diagnostic) in self.diagnostics.iter().enumerate() {
            if index > 0 {
                out.push(',');
            }
            out.push_str("{\"node\":");
            write_json_string(&mut out, &diagnostic.node.to_string());
            out.push_str(",\"message\":");
            write_json_string(&mut out, &diagnostic.message);
            out.push('}');
        }
        out.push_str("]}");
        out
    }
}

fn write_node(out: &mut String, node: &SemanticNode) {
    out.push_str("{\"id\":");
    write_json_string(out, &node.id.to_string());
    out.push_str(",\"role\":");
    write_json_string(out, node.role.as_str());
    out.push_str(",\"label\":");
    write_optional_string(out, node.label.as_deref());
    out.push_str(",\"hint\":");
    write_optional_string(out, node.hint.as_deref());
    out.push_str(",\"value\":");
    write_optional_string(out, node.value.as_deref());
    out.push_str(",\"state\":{\"disabled\":");
    out.push_str(if node.state.disabled { "true" } else { "false" });
    out.push_str(",\"focused\":");
    out.push_str(if node.state.focused { "true" } else { "false" });
    out.push_str(",\"checked\":null,\"expanded\":null,\"busy\":null}");
    out.push_str(",\"focusable\":");
    out.push_str(if node.focusable { "true" } else { "false" });
    out.push_str(",\"focus_order\":");
    match node.focus_order {
        Some(order) => out.push_str(&order.to_string()),
        None => out.push_str("null"),
    }
    out.push_str(",\"children\":[");
    for (index, child) in node.children.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        write_node(out, child);
    }
    out.push_str("]}");
}

fn write_optional_string(out: &mut String, value: Option<&str>) {
    match value {
        Some(value) => write_json_string(out, value),
        None => out.push_str("null"),
    }
}

/// Mirrors `layout::ir::write_json_string` (that module is private to
/// `layout`); the escaping table is the 9C producer contract's.
fn write_json_string(out: &mut String, value: &str) {
    out.push('"');
    for character in value.chars() {
        match character {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0C}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            character if character <= '\u{1F}' => {
                let _ = write!(out, "\\u{:04x}", u32::from(character));
            }
            character => out.push(character),
        }
    }
    out.push('"');
}

// --- Prop readers (committed tree, §3.3 derivation) -------------------------

fn str_prop<'a>(node: &'a Node, name: &str) -> Option<&'a str> {
    node.props.iter().find_map(|(key, value)| {
        if key == name {
            match value {
                PropValue::Str(value) => Some(value.as_str()),
                _ => None,
            }
        } else {
            None
        }
    })
}

fn bool_prop(node: &Node, name: &str) -> Option<bool> {
    node.props.iter().find_map(|(key, value)| {
        if key == name {
            match value {
                PropValue::Bool(value) => Some(*value),
                PropValue::None => None,
                _ => None,
            }
        } else {
            None
        }
    })
}

fn enum_tag(node: &Node, name: &str) -> Option<u64> {
    node.props.iter().find_map(|(key, value)| {
        if key == name {
            match value {
                PropValue::U32(tag) => Some(u64::from(*tag)),
                PropValue::U64(tag) => Some(*tag),
                PropValue::None => None,
                _ => None,
            }
        } else {
            None
        }
    })
}

fn non_empty(value: Option<&str>) -> Option<String> {
    value
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
}

#[cfg(test)]
mod tests;
