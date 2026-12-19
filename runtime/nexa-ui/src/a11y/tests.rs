//! 9E accessibility tests: T-A11Y-* obligations of
//! `ACCESSIBILITY.md` §11.2 plus the A11Y-INV-* invariants.

use crate::a11y::{
    SemanticRole, SemanticsIr, build_semantics, focus_order, next_focus, prev_focus, resolve_focus,
};
use crate::layout::{
    Direction, LayoutIr, LayoutMeasurements, NodeId, TextMetrics, Viewport, layout_committed,
};
use crate::text::{FontScale, TextPipeline};
use crate::{Context, Key, Node, PropValue};

// --- Fixture helpers --------------------------------------------------------

fn str_prop(value: &str) -> PropValue {
    PropValue::Str(value.to_owned())
}

fn node(kind: &str, ctx: Context, props: Vec<(&str, PropValue)>, children: Vec<Node>) -> Node {
    Node {
        kind: kind.to_owned(),
        ctx,
        props: props
            .into_iter()
            .map(|(name, value)| (name.to_owned(), value))
            .collect(),
        children,
    }
}

fn pipeline() -> TextPipeline {
    TextPipeline::bundled(FontScale::One).expect("bundled pipeline")
}

/// The T-A11Y-DUMP fixture: button (a11y label), heading, disabled button,
/// text field, labelled + unlabelled image, scroll region with empty text
/// and a plain button, an empty-label button, and pruned Column/Spacer
/// containers under a pruned Column root (the root-anchor case).
fn fixture() -> Node {
    let root_ctx = Context::root().child(1, Key::from_str("app"));
    let feed_ctx = root_ctx.child(8, Key::from_str("feed"));
    let body_ctx = feed_ctx.child(1, Key::from_str("body"));
    node(
        "Column",
        root_ctx.clone(),
        vec![],
        vec![
            node(
                "Text",
                root_ctx.child(1, Key::from_str("welcome")),
                vec![("text", str_prop("Welcome"))],
                vec![],
            ),
            node(
                "Text",
                root_ctx.child(2, Key::from_str("secrets")),
                vec![("text", str_prop("Secrets")), ("role", PropValue::U32(1))],
                vec![],
            ),
            node(
                "Button",
                root_ctx.child(3, Key::from_str("save")),
                vec![
                    ("a11y_label", str_prop("Save document")),
                    ("label", str_prop("Save")),
                ],
                vec![],
            ),
            node(
                "Button",
                root_ctx.child(4, Key::from_str("delete")),
                vec![
                    ("label", str_prop("Delete")),
                    ("enabled", PropValue::Bool(false)),
                ],
                vec![],
            ),
            node(
                "TextField",
                root_ctx.child(5, Key::from_str("query")),
                vec![("placeholder", str_prop("Search")), ("value", str_prop(""))],
                vec![],
            ),
            node(
                "Image",
                root_ctx.child(6, Key::from_str("hero")),
                vec![
                    ("a11y_label", str_prop("Hero photo")),
                    ("source", str_prop("hero.png")),
                ],
                vec![],
            ),
            node(
                "Image",
                root_ctx.child(7, Key::from_str("deco")),
                vec![("source", str_prop("deco.png"))],
                vec![],
            ),
            node(
                "Scroll",
                feed_ctx.clone(),
                // OQ-LAY-06: the axis must be explicit — an absent axis is
                // an unresolved open question the engine refuses.
                vec![("axis", PropValue::U32(0))],
                vec![
                    // Scroll takes exactly one child (the content column).
                    node(
                        "Column",
                        body_ctx.clone(),
                        vec![],
                        vec![
                            node(
                                "Text",
                                body_ctx.child(1, Key::from_str("blank")),
                                vec![("text", str_prop(""))],
                                vec![],
                            ),
                            node(
                                "Button",
                                body_ctx.child(2, Key::from_str("more")),
                                vec![("label", str_prop("More"))],
                                vec![],
                            ),
                        ],
                    ),
                ],
            ),
            node(
                "Spacer",
                root_ctx.child(9, Key::from_str("gap")),
                vec![("size", PropValue::F32(8.0))],
                vec![],
            ),
            node(
                "Button",
                root_ctx.child(10, Key::from_str("ghost")),
                vec![("label", str_prop(""))],
                vec![],
            ),
        ],
    )
}

/// OQ-LAY-08: TextField/Image intrinsic sizes are explicit inputs — the
/// engine reads no state or asset metadata to discover them.
fn measurements_for(tree: &Node) -> LayoutMeasurements {
    fn walk(node: &Node, measurements: &mut LayoutMeasurements) {
        if node.kind == "Scroll" {
            // Scroll offsets are explicit inputs too (no engine-side state).
            measurements
                .set_scroll_offset(NodeId::from_context(&node.ctx), crate::layout::Lu::ZERO);
        }
        if matches!(node.kind.as_str(), "TextField" | "Image") {
            measurements
                .set_intrinsic_size(
                    NodeId::from_context(&node.ctx),
                    crate::layout::Size::new(
                        crate::layout::Lu::from_raw(320 * 64),
                        crate::layout::Lu::from_raw(48 * 64),
                    ),
                )
                .expect("non-negative intrinsic size");
        }
        for child in &node.children {
            walk(child, measurements);
        }
    }
    let mut measurements = LayoutMeasurements::default();
    walk(tree, &mut measurements);
    measurements
}

fn layout_of(tree: &Node, scale: FontScale) -> (LayoutIr, TextPipeline) {
    let pipeline = TextPipeline::bundled(scale).expect("pipeline");
    let viewport = Viewport::new(
        crate::layout::Lu::from_raw(800 * 64),
        crate::layout::Lu::from_raw(1200 * 64),
        Direction::Ltr,
        pipeline.metrics_id().clone(),
    );
    let measurements = measurements_for(tree);
    let ir = layout_committed(tree, viewport, &pipeline, &measurements).expect("layout");
    (ir, pipeline)
}

fn semantics_of(tree: &Node, focus: Option<&NodeId>) -> SemanticsIr {
    let (ir, pipeline) = layout_of(tree, FontScale::One);
    build_semantics(tree, &ir, Direction::Ltr, focus, pipeline.metrics_id())
}

fn find_role<'a>(
    node: &'a crate::a11y::SemanticNode,
    role: SemanticRole,
) -> Vec<&'a crate::a11y::SemanticNode> {
    let mut found = Vec::new();
    if node.role == role {
        found.push(node);
    }
    for child in &node.children {
        found.extend(find_role(child, role));
    }
    found
}

fn walk_ids(node: &crate::a11y::SemanticNode, out: &mut Vec<NodeId>) {
    out.push(node.id.clone());
    for child in &node.children {
        walk_ids(child, out);
    }
}

fn walk_boxes(ir: &LayoutIr, out: &mut Vec<NodeId>) {
    out.push(ir.root.node.clone());
    for child in &ir.root.children {
        walk_box_children(child, out);
    }
}

fn walk_box_children(b: &crate::layout::LayoutBox, out: &mut Vec<NodeId>) {
    out.push(b.node.clone());
    for child in &b.children {
        walk_box_children(child, out);
    }
}

// --- T-A11Y-DUMP ------------------------------------------------------------

const GOLDEN: &str = "{\"version\":1,\"layout_version\":1,\"viewport_dir\":\"ltr\",\"root\":{\"id\":\"context:1@16259677255724037174\",\"role\":\"container\",\"label\":null,\"hint\":null,\"value\":null,\"state\":{\"disabled\":false,\"focused\":false,\"checked\":null,\"expanded\":null,\"busy\":null},\"focusable\":false,\"focus_order\":null,\"children\":[{\"id\":\"context:1@16259677255724037174/1@12460105388401737681\",\"role\":\"text\",\"label\":\"Welcome\",\"hint\":null,\"value\":null,\"state\":{\"disabled\":false,\"focused\":false,\"checked\":null,\"expanded\":null,\"busy\":null},\"focusable\":false,\"focus_order\":null,\"children\":[]},{\"id\":\"context:1@16259677255724037174/2@15301295962323221712\",\"role\":\"heading\",\"label\":\"Secrets\",\"hint\":null,\"value\":null,\"state\":{\"disabled\":false,\"focused\":false,\"checked\":null,\"expanded\":null,\"busy\":null},\"focusable\":false,\"focus_order\":null,\"children\":[]},{\"id\":\"context:1@16259677255724037174/3@4781248495334183582\",\"role\":\"button\",\"label\":\"Save document\",\"hint\":null,\"value\":null,\"state\":{\"disabled\":false,\"focused\":false,\"checked\":null,\"expanded\":null,\"busy\":null},\"focusable\":true,\"focus_order\":0,\"children\":[]},{\"id\":\"context:1@16259677255724037174/4@9752261089826446080\",\"role\":\"button\",\"label\":\"Delete\",\"hint\":null,\"value\":null,\"state\":{\"disabled\":true,\"focused\":false,\"checked\":null,\"expanded\":null,\"busy\":null},\"focusable\":false,\"focus_order\":null,\"children\":[]},{\"id\":\"context:1@16259677255724037174/5@1678654762917954417\",\"role\":\"text_input\",\"label\":\"Search\",\"hint\":null,\"value\":null,\"state\":{\"disabled\":false,\"focused\":false,\"checked\":null,\"expanded\":null,\"busy\":null},\"focusable\":true,\"focus_order\":1,\"children\":[]},{\"id\":\"context:1@16259677255724037174/6@3700553730683981631\",\"role\":\"image\",\"label\":\"Hero photo\",\"hint\":null,\"value\":null,\"state\":{\"disabled\":false,\"focused\":false,\"checked\":null,\"expanded\":null,\"busy\":null},\"focusable\":false,\"focus_order\":null,\"children\":[]},{\"id\":\"context:1@16259677255724037174/7@14120194285227488194\",\"role\":\"image\",\"label\":null,\"hint\":null,\"value\":null,\"state\":{\"disabled\":false,\"focused\":false,\"checked\":null,\"expanded\":null,\"busy\":null},\"focusable\":false,\"focus_order\":null,\"children\":[]},{\"id\":\"context:1@16259677255724037174/8@9444695838833476303\",\"role\":\"scroll_view\",\"label\":null,\"hint\":null,\"value\":null,\"state\":{\"disabled\":false,\"focused\":false,\"checked\":null,\"expanded\":null,\"busy\":null},\"focusable\":false,\"focus_order\":null,\"children\":[{\"id\":\"context:1@16259677255724037174/8@9444695838833476303/1@2797199017772383115/1@15368198076167521871\",\"role\":\"text\",\"label\":null,\"hint\":null,\"value\":null,\"state\":{\"disabled\":false,\"focused\":false,\"checked\":null,\"expanded\":null,\"busy\":null},\"focusable\":false,\"focus_order\":null,\"children\":[]},{\"id\":\"context:1@16259677255724037174/8@9444695838833476303/1@2797199017772383115/2@11725568145904630454\",\"role\":\"button\",\"label\":\"More\",\"hint\":null,\"value\":null,\"state\":{\"disabled\":false,\"focused\":false,\"checked\":null,\"expanded\":null,\"busy\":null},\"focusable\":true,\"focus_order\":2,\"children\":[]}]},{\"id\":\"context:1@16259677255724037174/10@16155824162180645118\",\"role\":\"button\",\"label\":null,\"hint\":null,\"value\":null,\"state\":{\"disabled\":false,\"focused\":false,\"checked\":null,\"expanded\":null,\"busy\":null},\"focusable\":true,\"focus_order\":3,\"children\":[]}]},\"diagnostics\":[{\"node\":\"context:1@16259677255724037174/7@14120194285227488194\",\"message\":\"image has no non-empty a11y_label\"},{\"node\":\"context:1@16259677255724037174/8@9444695838833476303/1@2797199017772383115/1@15368198076167521871\",\"message\":\"text content is empty\"},{\"node\":\"context:1@16259677255724037174/10@16155824162180645118\",\"message\":\"button has no non-empty a11y_label or label\"}]}";

#[test]
fn t_a11y_dump_golden_and_determinism() {
    // T-A11Y-DUMP: byte-exact golden Semantics IR for the fixture
    // (A11Y-INV-1 determinism: identical inputs -> identical bytes; the
    // golden itself pins the §3.1 schema).
    let tree = fixture();
    let first = semantics_of(&tree, None);
    let second = semantics_of(&tree, None);
    assert_eq!(first.to_json(), second.to_json(), "A11Y-INV-1 determinism");
    assert_eq!(
        first.to_json(),
        GOLDEN,
        "T-A11Y-DUMP golden mismatch (regenerate only with a recorded reason)"
    );
    // Provenance envelope (§3.1).
    assert_eq!(first.version, 1);
    assert_eq!(
        first.layout_version, 1,
        "accompanies LayoutIr model_version 1"
    );
    assert_eq!(first.viewport_dir, Direction::Ltr);
}

// --- T-A11Y-ORDER -----------------------------------------------------------

#[test]
fn t_a11y_order_preorder_and_focus_indices() {
    // T-A11Y-ORDER: semantic preorder equals committed preorder of survivors;
    // focus_order is a strictly increasing subsequence (A11Y-INV-4).
    let tree = fixture();
    let ir = semantics_of(&tree, None);
    let mut ids = Vec::new();
    walk_ids(&ir.root, &mut ids);
    // Expected surviving preorder: Welcome, Secrets, save, delete, query,
    // hero, deco, Scroll(feed){blank, more}, ghost — Spacer and the Column
    // root are pruned (root becomes the container wrapper).
    let root_ctx = Context::root().child(1, Key::from_str("app"));
    let feed_ctx = root_ctx.child(8, Key::from_str("feed"));
    let body_ctx = feed_ctx.child(1, Key::from_str("body"));
    let expected: Vec<NodeId> = vec![
        NodeId::from_context(&root_ctx),
        NodeId::from_context(&root_ctx.child(1, Key::from_str("welcome"))),
        NodeId::from_context(&root_ctx.child(2, Key::from_str("secrets"))),
        NodeId::from_context(&root_ctx.child(3, Key::from_str("save"))),
        NodeId::from_context(&root_ctx.child(4, Key::from_str("delete"))),
        NodeId::from_context(&root_ctx.child(5, Key::from_str("query"))),
        NodeId::from_context(&root_ctx.child(6, Key::from_str("hero"))),
        NodeId::from_context(&root_ctx.child(7, Key::from_str("deco"))),
        NodeId::from_context(&feed_ctx),
        NodeId::from_context(&body_ctx.child(1, Key::from_str("blank"))),
        NodeId::from_context(&body_ctx.child(2, Key::from_str("more"))),
        NodeId::from_context(&root_ctx.child(10, Key::from_str("ghost"))),
    ];
    assert_eq!(ids, expected, "committed preorder of surviving nodes");

    // focus_order: save=0, query=1, more=2, ghost=3 (delete is disabled).
    let order = focus_order(&ir);
    let root_ctx = root_ctx;
    let want: Vec<NodeId> = vec![
        NodeId::from_context(&root_ctx.child(3, Key::from_str("save"))),
        NodeId::from_context(&root_ctx.child(5, Key::from_str("query"))),
        NodeId::from_context(&body_ctx.child(2, Key::from_str("more"))),
        NodeId::from_context(&root_ctx.child(10, Key::from_str("ghost"))),
    ];
    assert_eq!(order, want, "preorder of focusable nodes");
    let indices: Vec<u32> = {
        let mut collected = Vec::new();
        fn collect(node: &crate::a11y::SemanticNode, out: &mut Vec<u32>) {
            if let Some(index) = node.focus_order {
                out.push(index);
            }
            for child in &node.children {
                collect(child, out);
            }
        }
        collect(&ir.root, &mut collected);
        collected
    };
    assert_eq!(indices, vec![0, 1, 2, 3], "strictly increasing subsequence");
}

// --- T-A11Y-LABEL -----------------------------------------------------------

#[test]
fn t_a11y_label_resolution_and_diagnostics() {
    // T-A11Y-LABEL: §5.1 resolution order per primitive and §5.2
    // diagnostics for every missing/empty case (A11Y-INV-3, A11Y-R-10).
    let tree = fixture();
    let ir = semantics_of(&tree, None);
    let root_ctx = Context::root().child(1, Key::from_str("app"));
    let feed_ctx = root_ctx.child(8, Key::from_str("feed"));
    let body_ctx = feed_ctx.child(1, Key::from_str("body"));

    let mut by_id = std::collections::HashMap::new();
    fn index<'a>(
        node: &'a crate::a11y::SemanticNode,
        map: &mut std::collections::HashMap<NodeId, &'a crate::a11y::SemanticNode>,
    ) {
        map.insert(node.id.clone(), node);
        for child in &node.children {
            index(child, map);
        }
    }
    index(&ir.root, &mut by_id);

    let label_of = |ctx: Context| -> Option<String> {
        by_id
            .get(&NodeId::from_context(&ctx))
            .expect("semantic node")
            .label
            .clone()
    };
    // Button: a11y_label wins over label (§5.1).
    assert_eq!(
        label_of(root_ctx.child(3, Key::from_str("save"))).as_deref(),
        Some("Save document")
    );
    // Button: label only.
    assert_eq!(
        label_of(body_ctx.child(2, Key::from_str("more"))).as_deref(),
        Some("More")
    );
    // TextField: placeholder.
    assert_eq!(
        label_of(root_ctx.child(5, Key::from_str("query"))).as_deref(),
        Some("Search")
    );
    // Text/heading: the content itself.
    assert_eq!(
        label_of(root_ctx.child(1, Key::from_str("welcome"))).as_deref(),
        Some("Welcome")
    );
    // Image: a11y_label present / absent.
    assert_eq!(
        label_of(root_ctx.child(6, Key::from_str("hero"))).as_deref(),
        Some("Hero photo")
    );
    assert_eq!(label_of(root_ctx.child(7, Key::from_str("deco"))), None);

    // Diagnostics: unlabelled image, empty text, button with no usable
    // label — deterministic messages, no codes (§5.2, D18).
    let expected: Vec<(NodeId, &str)> = vec![
        (
            NodeId::from_context(&root_ctx.child(7, Key::from_str("deco"))),
            "image has no non-empty a11y_label",
        ),
        (
            NodeId::from_context(&body_ctx.child(1, Key::from_str("blank"))),
            "text content is empty",
        ),
        (
            NodeId::from_context(&root_ctx.child(10, Key::from_str("ghost"))),
            "button has no non-empty a11y_label or label",
        ),
    ];
    let got: Vec<(NodeId, String)> = ir
        .diagnostics
        .iter()
        .map(|d| (d.node.clone(), d.message.clone()))
        .collect();
    assert_eq!(
        got,
        expected
            .iter()
            .map(|(id, message)| (id.clone(), (*message).to_owned()))
            .collect::<Vec<_>>(),
        "exactly the three fixture diagnostics, in committed order"
    );
}

// --- T-A11Y-FOCUS -----------------------------------------------------------

#[test]
fn t_a11y_focus_traversal_wrap_and_loss() {
    // T-A11Y-FOCUS: Tab/Shift+Tab traversal, wrap at both ends, initial
    // focus none, focus loss on unmount clears to none (§6.2/§6.3,
    // OQ-A11Y-03 = clear, never restore).
    let tree = fixture();
    let ir = semantics_of(&tree, None);
    let root_ctx = Context::root().child(1, Key::from_str("app"));
    let feed_ctx = root_ctx.child(8, Key::from_str("feed"));
    let body_ctx = feed_ctx.child(1, Key::from_str("body"));
    let save = NodeId::from_context(&root_ctx.child(3, Key::from_str("save")));
    let query = NodeId::from_context(&root_ctx.child(5, Key::from_str("query")));
    let more = NodeId::from_context(&body_ctx.child(2, Key::from_str("more")));
    let ghost = NodeId::from_context(&root_ctx.child(10, Key::from_str("ghost")));
    let delete = NodeId::from_context(&root_ctx.child(4, Key::from_str("delete")));

    // Initial focus: none (§6.3); Tab enters at the first focusable.
    assert_eq!(next_focus(&ir, None), Some(save.clone()));
    assert_eq!(prev_focus(&ir, None), Some(ghost.clone()));
    assert_eq!(next_focus(&ir, Some(&save)), Some(query.clone()));
    assert_eq!(next_focus(&ir, Some(&more)), Some(ghost.clone()));
    // Wrap.
    assert_eq!(next_focus(&ir, Some(&ghost)), Some(save.clone()));
    assert_eq!(prev_focus(&ir, Some(&save)), Some(ghost.clone()));
    // A disabled Button is never a focus target.
    assert!(!focus_order(&ir).contains(&delete));
    // Focus loss on unmount: the save button disappears from a rebuilt tree.
    let mut rebuilt = fixture();
    rebuilt.children.retain(|child| {
        NodeId::from_context(&child.ctx)
            != NodeId::from_context(&root_ctx.child(3, Key::from_str("save")))
    });
    let rebuilt_ir = semantics_of(&rebuilt, None);
    assert_eq!(
        resolve_focus(&rebuilt_ir, Some(&save)),
        None,
        "cleared to none"
    );
    // While still mounted, resolve keeps it.
    assert_eq!(resolve_focus(&ir, Some(&save)), Some(save.clone()));
    assert_eq!(resolve_focus(&ir, Some(&delete)), None, "never focusable");

    // Keyed reorder keeps focus on the same identity (§6.3): swap the two
    // keyed Text children; focus keyed by NodeId survives.
    let mut reordered = fixture();
    reordered.children.swap(0, 1);
    let reordered_ir = semantics_of(&reordered, None);
    assert_eq!(
        resolve_focus(&reordered_ir, Some(&save)),
        Some(save),
        "keyed reorder retains focus by identity"
    );
}

// --- T-A11Y-NOGEO -----------------------------------------------------------

#[test]
fn t_a11y_nogeo_focus_changes_no_geometry() {
    // T-A11Y-NOGEO / A11Y-INV-5: focus is not a layout input — the Layout
    // IR bytes are identical whatever focus is supplied, and the semantics
    // differ only in the `focused` flags.
    let tree = fixture();
    let (ir_a, pipeline) = layout_of(&tree, FontScale::One);
    let (ir_b, _) = layout_of(&tree, FontScale::One);
    assert_eq!(
        ir_a.to_json(),
        ir_b.to_json(),
        "layout bytes are focus-free"
    );

    let root_ctx = Context::root().child(1, Key::from_str("app"));
    let save = NodeId::from_context(&root_ctx.child(3, Key::from_str("save")));
    let none = build_semantics(&tree, &ir_a, Direction::Ltr, None, pipeline.metrics_id());
    let focused = build_semantics(
        &tree,
        &ir_a,
        Direction::Ltr,
        Some(&save),
        pipeline.metrics_id(),
    );
    assert_ne!(
        none.to_json(),
        focused.to_json(),
        "focus input is visible in semantics"
    );

    fn assert_only_focused_differs(
        a: &crate::a11y::SemanticNode,
        b: &crate::a11y::SemanticNode,
        expected_a: Option<&NodeId>,
        expected_b: Option<&NodeId>,
    ) {
        assert_eq!(a.id, b.id);
        assert_eq!(a.role, b.role);
        assert_eq!(a.label, b.label);
        assert_eq!(a.hint, b.hint);
        assert_eq!(a.value, b.value);
        assert_eq!(a.state.disabled, b.state.disabled);
        assert_eq!(a.state.checked, b.state.checked);
        assert_eq!(a.state.expanded, b.state.expanded);
        assert_eq!(a.state.busy, b.state.busy);
        assert_eq!(a.focusable, b.focusable);
        assert_eq!(a.focus_order, b.focus_order);
        assert_eq!(
            a.state.focused,
            expected_a == Some(&a.id),
            "a reflects its focus input"
        );
        assert_eq!(
            b.state.focused,
            expected_b == Some(&b.id),
            "b reflects its focus input"
        );
        assert_eq!(a.children.len(), b.children.len());
        for (ca, cb) in a.children.iter().zip(&b.children) {
            assert_only_focused_differs(ca, cb, expected_a, expected_b);
        }
    }
    assert_only_focused_differs(&none.root, &focused.root, None, Some(&save));
}

// --- T-A11Y-SCALE -----------------------------------------------------------

#[test]
fn t_a11y_scale_ladder_relayouts_without_clipping() {
    // T-A11Y-SCALE / A11Y-INV-6: 1.0x/1.5x/2.0x give distinct metrics_ids,
    // relayout (taller frames), the §8.2 line-height invariant holds at
    // every step, and §7.4 — the engine never clips text to fit; overflow is
    // reported instead.
    let ids: Vec<String> = [FontScale::One, FontScale::OneAndAHalf, FontScale::Two]
        .iter()
        .map(|scale| {
            TextPipeline::bundled(*scale)
                .expect("pipeline")
                .metrics_id()
                .0
                .clone()
        })
        .collect();
    assert_ne!(ids[0], ids[1]);
    assert_ne!(ids[1], ids[2]);
    assert_ne!(ids[0], ids[2]);

    // Line-height invariant at every ladder step (§7.3/§8.2): building the
    // table runs the §8.2 check against the font data on every scale
    // (`TypographyTable::built` -> `check_invariants`), so construction
    // succeeding at all three steps IS the invariant holding; the grown
    // line heights are asserted through the relayout below.
    for scale in [FontScale::One, FontScale::OneAndAHalf, FontScale::Two] {
        let pipeline = TextPipeline::bundled(scale).expect("pipeline");
        let lh = pipeline
            .typography()
            .role(crate::layout::TextRole::Body)
            .line_height_lu();
        assert!(lh.raw() > 0, "{scale:?} has a positive line height");
    }

    // Relayout: identical committed tree, three scales, strictly growing
    // text-box heights. (The root frame fills the viewport, so the probe is
    // the single-line `Welcome` Text box: its height IS the line height.)
    let tree = fixture();
    let welcome = NodeId::from_context(
        &Context::root()
            .child(1, Key::from_str("app"))
            .child(1, Key::from_str("welcome")),
    );
    fn box_height(ir: &LayoutIr, target: &NodeId) -> Option<i32> {
        fn walk(b: &crate::layout::LayoutBox, target: &NodeId) -> Option<i32> {
            if &b.node == target {
                return Some(b.frame.height.raw());
            }
            b.children.iter().find_map(|child| walk(child, target))
        }
        walk(&ir.root, target)
    }
    let heights: Vec<i32> = [FontScale::One, FontScale::OneAndAHalf, FontScale::Two]
        .iter()
        .map(|scale| box_height(&layout_of(&tree, *scale).0, &welcome).expect("welcome box"))
        .collect();
    assert!(
        heights[1] > heights[0] && heights[2] > heights[1],
        "heights must grow with scale: {heights:?}"
    );

    // §7.4 no silent clipping: three Body lines exactly fill a bounded
    // viewport at 1.0x (no overflow) and exceed it at 2.0x (overflow
    // reported, text not shrunk).
    let lines = |scale: FontScale| -> bool {
        let root_ctx = Context::root().child(1, Key::from_str("app"));
        let tree = node(
            "Column",
            root_ctx.clone(),
            vec![],
            vec![
                node(
                    "Text",
                    root_ctx.child(1, Key::from_str("l1")),
                    vec![("text", str_prop("one"))],
                    vec![],
                ),
                node(
                    "Text",
                    root_ctx.child(2, Key::from_str("l2")),
                    vec![("text", str_prop("two"))],
                    vec![],
                ),
                node(
                    "Text",
                    root_ctx.child(3, Key::from_str("l3")),
                    vec![("text", str_prop("three"))],
                    vec![],
                ),
            ],
        );
        let pipeline = TextPipeline::bundled(scale).expect("pipeline");
        // FIXED viewport across scales: 3 Body lines at the default 1.0x
        // line height (the accessibility setting must not resize the box —
        // it reflows the content instead).
        let base = TextPipeline::bundled(FontScale::One).expect("1.0x table");
        let viewport = Viewport::new(
            crate::layout::Lu::from_raw(800 * 64),
            crate::layout::Lu::from_raw(
                base.typography()
                    .role(crate::layout::TextRole::Body)
                    .line_height_lu()
                    .raw()
                    * 3,
            ),
            Direction::Ltr,
            pipeline.metrics_id().clone(),
        );
        let ir = layout_committed(&tree, viewport, &pipeline, &LayoutMeasurements::default())
            .expect("layout");
        ir.root.overflow
    };
    assert!(!lines(FontScale::One), "1.0x exactly fills, no overflow");
    assert!(lines(FontScale::Two), "2.0x overflows and reports it");
}

// --- T-A11Y-CONTRAST (availability half; the pair targets are the
//     t_gfx_contrast_* tests, which assert the same §8.1 table) -----------

#[test]
fn t_a11y_high_contrast_is_a_host_input() {
    use crate::graphics::{Theme, TokenId, color_tokens, contrast_ratio};

    // §8.2: both high-contrast built-ins exist with the same token names;
    // the host selects by id (no OS read anywhere in the engine).
    let light = Theme::builtin("nexa-high-contrast-light").expect("hc light");
    let dark = Theme::builtin("nexa-high-contrast-dark").expect("hc dark");
    assert_eq!(light.mode(), crate::graphics::ThemeMode::HighContrast);
    assert_eq!(dark.mode(), crate::graphics::ThemeMode::HighContrast);
    for name in color_tokens::ALL {
        let token = TokenId::new(name);
        light.color(&token).expect("same token names");
        dark.color(&token).expect("same token names");
    }
    // Focus ring meets the high-contrast >=4.5:1 target against the surface.
    let ring = light
        .color(&TokenId::new(color_tokens::FOCUS_RING))
        .expect("ring");
    let surface = light
        .color(&TokenId::new(color_tokens::SURFACE))
        .expect("surface");
    assert!(contrast_ratio(ring, surface) >= 4.5);
}

// --- Not-MVP-4 fields and the root-anchor exception -------------------------

#[test]
fn t_a11y_not_mvp4_fields_stay_unset() {
    // §3.5 option (b): no invented triggers. Every node carries hint=None,
    // value=None, checked/expanded/busy=None; TextField disabled=false;
    // heading carries role only (level is 1 by absence of a field).
    let tree = fixture();
    let ir = semantics_of(&tree, None);
    fn check(node: &crate::a11y::SemanticNode) {
        assert!(node.hint.is_none(), "hint never emitted");
        assert!(node.value.is_none(), "value stays None (OQ-A11Y-02)");
        assert!(node.state.checked.is_none());
        assert!(node.state.expanded.is_none());
        assert!(node.state.busy.is_none());
        if node.role == SemanticRole::TextInput {
            assert!(!node.state.disabled, "TextField cannot be disabled (§3.5)");
        }
        for child in &node.children {
            check(child);
        }
    }
    check(&ir.root);
    let headings = find_role(&ir.root, SemanticRole::Heading);
    assert_eq!(headings.len(), 1, "the Secrets heading");
}

#[test]
fn t_a11y_root_anchor_column_wrapper_exception() {
    // The ONE explicit exception recorded in A11Y §3.2/§3.5: when pruning
    // leaves top-level survivors with no surviving ancestor, SemanticsIr.root
    // is the committed root's NodeId carrying the reserved `container` role
    // as a purely structural wrapper (A11Y-INV-2 identity, single-root
    // schema, committed order, paint order).
    let tree = fixture();
    let ir = semantics_of(&tree, None);
    let root_ctx = Context::root().child(1, Key::from_str("app"));
    assert_eq!(
        ir.root.id,
        NodeId::from_context(&root_ctx),
        "committed root id"
    );
    assert_eq!(
        ir.root.role,
        SemanticRole::Container,
        "reserved role, wrapper only"
    );
    assert!(ir.root.label.is_none());
    assert!(!ir.root.focusable);
    assert!(ir.root.focus_order.is_none());
    // Surviving descendants attach under it in committed order: Welcome,
    // Secrets, save, delete, query, hero, deco, Scroll, ghost (Spacer and
    // the Column body inside Scroll are pruned; blank/more nest there).
    assert_eq!(
        ir.root.children.len(),
        9,
        "top-level survivors under the wrapper"
    );
    assert_eq!(
        ir.root.children[0].id,
        NodeId::from_context(&root_ctx.child(1, Key::from_str("welcome")))
    );
    assert_eq!(
        ir.root.children[7].id,
        NodeId::from_context(&root_ctx.child(8, Key::from_str("feed"))),
        "the scroll_view survivor"
    );
    assert_eq!(
        ir.root.children[8].id,
        NodeId::from_context(&root_ctx.child(10, Key::from_str("ghost")))
    );

    // The complementary case: a semantic committed root needs NO wrapper.
    let button_ctx = Context::root().child(2, Key::from_str("only"));
    let button = node(
        "Button",
        button_ctx.clone(),
        vec![("label", str_prop("Go"))],
        vec![],
    );
    let ir = semantics_of(&button, None);
    assert_eq!(ir.root.id, NodeId::from_context(&button_ctx));
    assert_eq!(ir.root.role, SemanticRole::Button, "no container wrapper");
}

// --- A11Y-INV-2: identity shared with the Layout IR -------------------------

#[test]
fn t_a11y_inv2_every_semantic_id_exists_in_layout_ir() {
    let tree = fixture();
    let (layout, pipeline) = layout_of(&tree, FontScale::One);
    let ir = build_semantics(&tree, &layout, Direction::Ltr, None, pipeline.metrics_id());
    let mut semantic_ids = Vec::new();
    walk_ids(&ir.root, &mut semantic_ids);
    let mut box_ids = Vec::new();
    walk_boxes(&layout, &mut box_ids);
    for id in semantic_ids {
        assert!(
            box_ids.contains(&id),
            "semantic id {id} must exist in the Layout IR"
        );
    }
}
