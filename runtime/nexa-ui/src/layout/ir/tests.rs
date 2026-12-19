use super::*;
use crate::{Key, Node};

fn lu(dp: i32) -> Lu {
    Lu::from_raw(dp * 64)
}

fn context(slot: u64) -> Context {
    Context::root().child(slot, Key::from_i64(slot as i64))
}

fn runtime_node(kind: &str, slot: u64, props: Vec<(&str, PropValue)>, children: Vec<Node>) -> Node {
    Node {
        kind: kind.to_string(),
        ctx: context(slot),
        props: props
            .into_iter()
            .map(|(name, value)| (name.to_string(), value))
            .collect(),
        children,
    }
}

#[test]
fn committed_adapter_preserves_context_identity_and_geometry_properties() {
    let spacer = runtime_node(
        "Spacer",
        12,
        vec![("size", PropValue::F32(10.0))],
        Vec::new(),
    );
    let committed = runtime_node(
        "Column",
        10,
        vec![
            ("gap", PropValue::F32(4.0)),
            ("padding", PropValue::F32(12.0)),
            ("align", PropValue::U32(3)),
        ],
        vec![spacer],
    );

    let typed = LayoutNode::from_committed(&committed).unwrap();
    assert_eq!(
        typed.id.path(),
        Some(
            &[NodeIdFrame {
                slot: 10,
                key: Key::from_i64(10).raw(),
            }][..]
        )
    );
    assert!(matches!(
        typed.kind,
        LayoutNodeKind::Column {
            gap,
            padding,
            align: Align::Stretch,
        } if gap == lu(4) && padding == lu(12)
    ));
    assert_eq!(typed.children.len(), 1);
    assert!(matches!(
        typed.children[0].kind,
        LayoutNodeKind::Spacer { size: Some(size) } if size == lu(10)
    ));
    assert_eq!(typed.children[0].id.path().unwrap()[0].slot, 12);
}

#[test]
fn committed_adapter_applies_resolved_defaults_and_preserves_open_options() {
    let column = runtime_node("Column", 1, Vec::new(), Vec::new());
    let spacer = runtime_node("Spacer", 2, Vec::new(), Vec::new());
    let scroll = runtime_node("Scroll", 3, vec![("axis", PropValue::None)], Vec::new());

    let column = LayoutNode::from_committed(&column).unwrap();
    assert!(matches!(
        column.kind,
        LayoutNodeKind::Column {
            gap: Lu::ZERO,
            padding: Lu::ZERO,
            align: Align::Start,
        }
    ));
    assert!(matches!(
        LayoutNode::from_committed(&spacer).unwrap().kind,
        LayoutNodeKind::Spacer { size: None }
    ));
    assert!(matches!(
        LayoutNode::from_committed(&scroll).unwrap().kind,
        LayoutNodeKind::Scroll { axis: None }
    ));
}

#[test]
fn committed_adapter_maps_enum_and_leaf_values_and_rejects_malformed_props() {
    let horizontal_scroll =
        runtime_node("Scroll", 1, vec![("axis", PropValue::U32(1))], Vec::new());
    assert!(matches!(
        LayoutNode::from_committed(&horizontal_scroll).unwrap().kind,
        LayoutNodeKind::Scroll {
            axis: Some(Axis::Horizontal)
        }
    ));

    let caption = runtime_node(
        "Text",
        2,
        vec![
            ("text", PropValue::Str("hello".to_string())),
            ("role", PropValue::U32(2)),
        ],
        Vec::new(),
    );
    assert!(matches!(
        LayoutNode::from_committed(&caption).unwrap().kind,
        LayoutNodeKind::Text {
            text,
            role: Some(TextRole::Caption),
        } if text == "hello"
    ));

    let field = runtime_node(
        "TextField",
        3,
        vec![("value", PropValue::State(17))],
        Vec::new(),
    );
    assert!(matches!(
        LayoutNode::from_committed(&field).unwrap().kind,
        LayoutNodeKind::TextField
    ));

    let duplicate = runtime_node(
        "Column",
        4,
        vec![("gap", PropValue::F32(1.0)), ("gap", PropValue::F32(2.0))],
        Vec::new(),
    );
    assert!(matches!(
        LayoutNode::from_committed(&duplicate),
        Err(LayoutError::DuplicateProperty { name, .. }) if name == "gap"
    ));

    let negative = runtime_node(
        "Stack",
        5,
        vec![("padding", PropValue::F32(-1.0))],
        Vec::new(),
    );
    assert!(matches!(
        LayoutNode::from_committed(&negative),
        Err(LayoutError::UnitConversion {
            property: "padding",
            source: UnitError::Negative,
            ..
        })
    ));

    let invalid_enum = runtime_node("Row", 6, vec![("align", PropValue::U32(9))], Vec::new());
    assert!(matches!(
        LayoutNode::from_committed(&invalid_enum),
        Err(LayoutError::InvalidProperty { name, .. }) if name == "align"
    ));
}

#[test]
fn canonical_json_has_stable_field_order_raw_units_and_child_order() {
    let metrics = MetricsId::new("stub-v1");
    let viewport = Viewport::new(lu(10), lu(5), Direction::Rtl, metrics.clone());
    let child = LayoutBox {
        node: NodeId::from_path([NodeIdFrame { slot: 8, key: 10 }]),
        kind: LayoutElementKind::Spacer,
        frame: Rect::new(Lu::ZERO, Lu::ZERO, Lu::ZERO, lu(25)).unwrap(),
        clip: None,
        overflow: false,
        children: Vec::new(),
    };
    let root = LayoutBox {
        node: NodeId::from_path([NodeIdFrame { slot: 7, key: 9 }]),
        kind: LayoutElementKind::Column,
        frame: Rect::new(Lu::ZERO, Lu::ZERO, lu(10), lu(5)).unwrap(),
        clip: None,
        overflow: true,
        children: vec![child],
    };
    let ir = LayoutIr {
        model_version: LAYOUT_MODEL_VERSION,
        viewport,
        metrics,
        root,
    };

    assert_eq!(
        ir.to_json(),
        r#"{"model_version":1,"viewport":{"width":640,"height":320,"dir":"rtl","metrics":"stub-v1"},"metrics":"stub-v1","root":{"node":"context:7@9","kind":"Column","frame":{"x":0,"y":0,"w":640,"h":320},"clip":null,"overflow":true,"children":[{"node":"context:8@10","kind":"Spacer","frame":{"x":0,"y":0,"w":0,"h":1600},"clip":null,"overflow":false,"children":[]}]}}"#
    );
}

#[test]
fn canonical_json_string_escaping_covers_quotes_slashes_and_controls() {
    let mut output = String::new();
    write_json_string(&mut output, "a\"\n\u{0001}\\");
    assert_eq!(output, "\"a\\\"\\n\\u0001\\\\\"");
}

#[test]
fn rect_rejects_negative_extents_and_coordinate_overflow() {
    assert!(matches!(
        Rect::new(Lu::ZERO, Lu::ZERO, Lu::from_raw(-1), Lu::ZERO),
        Err(LayoutError::NegativeDimension {
            property: "width",
            ..
        })
    ));
    assert!(matches!(
        Rect::new(Lu::from_raw(i32::MAX), Lu::ZERO, Lu::from_raw(1), Lu::ZERO),
        Err(LayoutError::ArithmeticOverflow("rectangle right edge"))
    ));
}

#[test]
fn committed_tree_adapter_feeds_the_public_layout_producer() {
    let spacer = runtime_node("Spacer", 2, vec![("size", PropValue::F32(5.0))], Vec::new());
    let committed = runtime_node(
        "Column",
        1,
        vec![
            ("gap", PropValue::F32(0.0)),
            ("padding", PropValue::F32(0.0)),
        ],
        vec![spacer],
    );
    let metrics = crate::layout::LatinTableMetrics::new();
    let viewport = Viewport::new(lu(20), lu(10), Direction::Ltr, MetricsId::latin_stub());
    let result = crate::layout::layout_committed(
        &committed,
        viewport,
        &metrics,
        &LayoutMeasurements::default(),
    )
    .unwrap();

    assert_eq!(result.root.kind, LayoutElementKind::Column);
    assert_eq!(
        result.root.node.path().unwrap()[0],
        NodeIdFrame {
            slot: 1,
            key: Key::from_i64(1).raw(),
        }
    );
    assert_eq!(result.root.children.len(), 1);
    assert_eq!(result.root.children[0].kind, LayoutElementKind::Spacer);
    assert_eq!(result.root.children[0].frame.height, lu(5));
    assert!(!result.root.overflow);
}
