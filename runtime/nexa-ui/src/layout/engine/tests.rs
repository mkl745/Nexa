use super::*;
use crate::layout::{LatinTableMetrics, NodeIdFrame};

fn lu(dp: i32) -> Lu {
    Lu::from_raw(dp * 64)
}

fn id(slot: u64) -> NodeId {
    NodeId::from_path([NodeIdFrame {
        slot,
        key: slot ^ 0x5a5a,
    }])
}

fn node(slot: u64, kind: LayoutNodeKind, children: Vec<LayoutNode>) -> LayoutNode {
    LayoutNode::new(id(slot), kind, children)
}

fn spacer(slot: u64, size_dp: Option<i32>) -> LayoutNode {
    node(
        slot,
        LayoutNodeKind::Spacer {
            size: size_dp.map(lu),
        },
        Vec::new(),
    )
}

fn column(
    slot: u64,
    gap: i32,
    padding: i32,
    align: Align,
    children: Vec<LayoutNode>,
) -> LayoutNode {
    node(
        slot,
        LayoutNodeKind::Column {
            gap: lu(gap),
            padding: lu(padding),
            align,
        },
        children,
    )
}

fn row(slot: u64, gap: i32, padding: i32, align: Align, children: Vec<LayoutNode>) -> LayoutNode {
    node(
        slot,
        LayoutNodeKind::Row {
            gap: lu(gap),
            padding: lu(padding),
            align,
        },
        children,
    )
}

fn viewport(
    width_dp: i32,
    height_dp: i32,
    direction: Direction,
    metrics: &LatinTableMetrics,
) -> Viewport {
    Viewport::new(
        lu(width_dp),
        lu(height_dp),
        direction,
        metrics.metrics_id().clone(),
    )
}

fn full_layout(
    root: &LayoutNode,
    width_dp: i32,
    height_dp: i32,
    direction: Direction,
    metrics: &LatinTableMetrics,
    measurements: &LayoutMeasurements,
) -> LayoutIr {
    layout(
        std::slice::from_ref(root),
        viewport(width_dp, height_dp, direction, metrics),
        metrics,
        measurements,
    )
    .unwrap()
}

fn measure(
    root: &LayoutNode,
    constraints: Constraints,
    direction: Direction,
    metrics: &LatinTableMetrics,
    measurements: &LayoutMeasurements,
) -> Result<LayoutBox, LayoutError> {
    layout_under_constraints(root, constraints, direction, metrics, measurements)
}

fn assert_size(frame: Rect, width_dp: i32, height_dp: i32) {
    assert_eq!(frame.width, lu(width_dp));
    assert_eq!(frame.height, lu(height_dp));
}

fn assert_non_negative_geometry(node: &LayoutBox) {
    assert!(node.frame.width.raw() >= 0);
    assert!(node.frame.height.raw() >= 0);
    assert!(node.frame.right().is_ok());
    assert!(node.frame.bottom().is_ok());
    if let Some(clip) = node.clip {
        assert!(clip.width.raw() >= 0);
        assert!(clip.height.raw() >= 0);
        assert!(clip.right().is_ok());
        assert!(clip.bottom().is_ok());
    }
    for child in &node.children {
        assert_non_negative_geometry(child);
    }
}

fn frame_main_origin(frame: Rect, axis: Axis) -> Lu {
    match axis {
        Axis::Vertical => frame.y,
        Axis::Horizontal => frame.x,
    }
}

fn frame_main_extent(frame: Rect, axis: Axis) -> Lu {
    match axis {
        Axis::Vertical => frame.height,
        Axis::Horizontal => frame.width,
    }
}

fn assert_mirror(left: &LayoutBox, right: &LayoutBox, viewport_width: Lu) {
    assert_eq!(left.node, right.node);
    assert_eq!(left.kind, right.kind);
    assert_eq!(left.frame.y, right.frame.y);
    assert_eq!(left.frame.width, right.frame.width);
    assert_eq!(left.frame.height, right.frame.height);
    assert_eq!(left.overflow, right.overflow);
    assert_eq!(left.children.len(), right.children.len());
    assert_eq!(
        right.frame.x.raw(),
        viewport_width.raw() - left.frame.x.raw() - left.frame.width.raw()
    );
    for (ltr_child, rtl_child) in left.children.iter().zip(&right.children) {
        assert_mirror(ltr_child, rtl_child, viewport_width);
    }
}

fn assert_containment_or_overflow(node: &LayoutBox) {
    for child in &node.children {
        let within_frame = child.frame.x >= node.frame.x
            && child.frame.y >= node.frame.y
            && child.frame.right().unwrap() <= node.frame.right().unwrap()
            && child.frame.bottom().unwrap() <= node.frame.bottom().unwrap();
        assert!(within_frame || node.overflow || node.clip.is_some());
        assert_containment_or_overflow(child);
    }
}

#[test]
fn layout_containment_invariant_holds_for_representative_trees() {
    let metrics = LatinTableMetrics::new();
    let measurements = LayoutMeasurements::default();
    let child = node(
        2,
        LayoutNodeKind::Text {
            text: "abc".to_string(),
            role: None,
        },
        Vec::new(),
    );
    let root = column(1, 2, 1, Align::Start, vec![child]);
    let tree = measure(
        &root,
        Constraints {
            min_width: Lu::ZERO,
            max_width: Some(lu(8)),
            min_height: Lu::ZERO,
            max_height: Some(lu(5)),
        },
        Direction::Ltr,
        &metrics,
        &measurements,
    )
    .unwrap();
    assert_containment_or_overflow(&tree);
}

#[test]
fn generated_fixed_spacer_layouts_preserve_invariants() {
    let metrics = LatinTableMetrics::new();
    let measurements = LayoutMeasurements::default();

    for axis in [Axis::Vertical, Axis::Horizontal] {
        for max_main_dp in [0, 4, 10] {
            for padding_dp in [0, 1, 3] {
                for gap_dp in [0, 2] {
                    for first_size_dp in [0, 2, 7] {
                        for second_size_dp in [1, 4] {
                            let kind = match axis {
                                Axis::Vertical => LayoutNodeKind::Column {
                                    gap: lu(gap_dp),
                                    padding: lu(padding_dp),
                                    align: Align::Start,
                                },
                                Axis::Horizontal => LayoutNodeKind::Row {
                                    gap: lu(gap_dp),
                                    padding: lu(padding_dp),
                                    align: Align::Start,
                                },
                            };
                            let children = vec![
                                spacer(2, Some(first_size_dp)),
                                spacer(3, Some(second_size_dp)),
                            ];
                            let flat = node(1, kind.clone(), children.clone());
                            let wrapped =
                                node(1, kind, vec![node(4, LayoutNodeKind::Fragment, children)]);
                            let constraints = match axis {
                                Axis::Vertical => Constraints {
                                    min_width: Lu::ZERO,
                                    max_width: Some(lu(12)),
                                    min_height: Lu::ZERO,
                                    max_height: Some(lu(max_main_dp)),
                                },
                                Axis::Horizontal => Constraints {
                                    min_width: Lu::ZERO,
                                    max_width: Some(lu(max_main_dp)),
                                    min_height: Lu::ZERO,
                                    max_height: Some(lu(12)),
                                },
                            };

                            let ltr = measure(
                                &flat,
                                constraints,
                                Direction::Ltr,
                                &metrics,
                                &measurements,
                            )
                            .unwrap();
                            let rtl = measure(
                                &flat,
                                constraints,
                                Direction::Rtl,
                                &metrics,
                                &measurements,
                            )
                            .unwrap();
                            let wrapped_ltr = measure(
                                &wrapped,
                                constraints,
                                Direction::Ltr,
                                &metrics,
                                &measurements,
                            )
                            .unwrap();

                            let total_main_raw = i64::from(lu(first_size_dp).raw())
                                + i64::from(lu(second_size_dp).raw())
                                + i64::from(lu(gap_dp).raw())
                                + 2 * i64::from(lu(padding_dp).raw());
                            let max_main_raw = i64::from(lu(max_main_dp).raw());
                            let expected_overflow = total_main_raw > max_main_raw;
                            let expected_main_raw = total_main_raw.min(max_main_raw);

                            assert_eq!(ltr.overflow, expected_overflow);
                            assert_eq!(rtl.overflow, expected_overflow);
                            assert_eq!(
                                frame_main_extent(ltr.frame, axis).raw(),
                                expected_main_raw as i32
                            );
                            assert_eq!(
                                frame_main_extent(rtl.frame, axis),
                                frame_main_extent(ltr.frame, axis)
                            );
                            assert_eq!(
                                frame_main_extent(ltr.children[0].frame, axis),
                                lu(first_size_dp)
                            );
                            assert_eq!(
                                frame_main_extent(ltr.children[1].frame, axis),
                                lu(second_size_dp)
                            );
                            assert_eq!(ltr.children[0].node, id(2));
                            assert_eq!(ltr.children[1].node, id(3));
                            assert_mirror(&ltr, &rtl, ltr.frame.width);
                            assert_eq!(
                                wrapped_ltr,
                                measure(
                                    &flat,
                                    constraints,
                                    Direction::Ltr,
                                    &metrics,
                                    &measurements,
                                )
                                .unwrap()
                            );
                            assert_eq!(wrapped_ltr, ltr);
                            assert_non_negative_geometry(&ltr);
                            assert_non_negative_geometry(&rtl);
                            if !expected_overflow {
                                let content_start =
                                    frame_main_origin(ltr.frame, axis).raw() + lu(padding_dp).raw();
                                let content_end = frame_main_origin(ltr.frame, axis).raw()
                                    + frame_main_extent(ltr.frame, axis).raw()
                                    - lu(padding_dp).raw();
                                for child in &ltr.children {
                                    let child_start = frame_main_origin(child.frame, axis).raw();
                                    let child_end =
                                        child_start + frame_main_extent(child.frame, axis).raw();
                                    assert!(child_start >= content_start);
                                    assert!(child_end <= content_end);
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn v_lay_a_unbounded_column_gap_padding_and_spacer_frames() {
    let metrics = LatinTableMetrics::new();
    let root = column(
        1,
        4,
        12,
        Align::Start,
        vec![spacer(2, Some(10)), spacer(3, Some(20))],
    );
    let result = measure(
        &root,
        Constraints::unbounded(),
        Direction::Ltr,
        &metrics,
        &LayoutMeasurements::default(),
    )
    .unwrap();

    assert_size(result.frame, 24, 58);
    assert!(!result.overflow);
    assert_eq!(result.children[0].frame.x, lu(12));
    assert_eq!(result.children[0].frame.y, lu(12));
    assert_size(result.children[0].frame, 0, 10);
    assert_eq!(result.children[1].frame.x, lu(12));
    assert_eq!(result.children[1].frame.y, lu(26));
    assert_size(result.children[1].frame, 0, 20);
}

#[test]
fn v_lay_b_row_layout_mirrors_without_reordering_children() {
    let metrics = LatinTableMetrics::new();
    let root = row(
        1,
        8,
        0,
        Align::Start,
        vec![spacer(2, Some(10)), spacer(3, Some(20))],
    );
    let empty = LayoutMeasurements::default();
    let ltr = full_layout(&root, 38, 20, Direction::Ltr, &metrics, &empty);
    let rtl = full_layout(&root, 38, 20, Direction::Rtl, &metrics, &empty);

    assert_size(ltr.root.frame, 38, 20);
    assert_eq!(ltr.root.children[0].frame.x, lu(0));
    assert_eq!(ltr.root.children[1].frame.x, lu(18));
    assert_eq!(rtl.root.children[0].frame.x, lu(28));
    assert_eq!(rtl.root.children[1].frame.x, lu(0));
    assert_eq!(
        ltr.root
            .children
            .iter()
            .map(|child| &child.node)
            .collect::<Vec<_>>(),
        rtl.root
            .children
            .iter()
            .map(|child| &child.node)
            .collect::<Vec<_>>()
    );
    assert_mirror(&ltr.root, &rtl.root, lu(38));
}

#[test]
fn v_lay_c_fixed_spacer_keeps_extent_and_parent_clamps_with_overflow() {
    let metrics = LatinTableMetrics::new();
    let overflowing = column(1, 0, 0, Align::Start, vec![spacer(2, Some(25))]);
    let overflow = full_layout(
        &overflowing,
        30,
        20,
        Direction::Ltr,
        &metrics,
        &LayoutMeasurements::default(),
    );
    assert_size(overflow.root.frame, 30, 20);
    assert!(overflow.root.overflow);
    assert_eq!(overflow.root.children[0].frame.y, lu(0));
    assert_size(overflow.root.children[0].frame, 0, 25);
    assert_eq!(
        overflow.to_json(),
        r#"{"model_version":1,"viewport":{"width":1920,"height":1280,"dir":"ltr","metrics":"nexa-latin-stub/v1"},"metrics":"nexa-latin-stub/v1","root":{"node":"context:1@23131","kind":"Column","frame":{"x":0,"y":0,"w":1920,"h":1280},"clip":null,"overflow":true,"children":[{"node":"context:2@23128","kind":"Spacer","frame":{"x":0,"y":0,"w":0,"h":1600},"clip":null,"overflow":false,"children":[]}]}}"#
    );

    let within_bounds = column(1, 0, 0, Align::Start, vec![spacer(2, Some(15))]);
    let no_overflow = full_layout(
        &within_bounds,
        30,
        20,
        Direction::Ltr,
        &metrics,
        &LayoutMeasurements::default(),
    );
    assert_size(no_overflow.root.frame, 30, 20);
    assert!(!no_overflow.root.overflow);
    assert_size(no_overflow.root.children[0].frame, 0, 15);
    assert!(
        no_overflow.root.children[0].frame.bottom().unwrap()
            <= no_overflow.root.frame.bottom().unwrap()
    );
}

#[test]
fn ordinary_flow_child_receives_parent_content_maximum() {
    let metrics = LatinTableMetrics::new();
    let leaf = node(2, LayoutNodeKind::TextField, Vec::new());
    let root = column(1, 0, 0, Align::Start, vec![leaf]);
    let mut measurements = LayoutMeasurements::default();
    measurements
        .set_intrinsic_size(id(2), Size::new(lu(4), lu(25)))
        .unwrap();
    let result = full_layout(&root, 30, 20, Direction::Ltr, &metrics, &measurements);

    assert!(!result.root.overflow);
    assert_size(result.root.children[0].frame, 4, 20);
    assert!(result.root.children[0].overflow);
}

#[test]
fn v_lay_d_scroll_unbounds_main_axis_and_emits_clip() {
    let metrics = LatinTableMetrics::new();
    let scroll = node(
        1,
        LayoutNodeKind::Scroll {
            axis: Some(Axis::Vertical),
        },
        vec![spacer(2, Some(25))],
    );
    let mut measurements = LayoutMeasurements::default();
    measurements.set_scroll_offset(id(1), Lu::ZERO);
    let result = full_layout(&scroll, 30, 20, Direction::Ltr, &metrics, &measurements);

    assert_size(result.root.frame, 30, 20);
    assert_eq!(result.root.clip, Some(result.root.frame));
    assert_eq!(result.root.children[0].frame.y, lu(0));
    assert_size(result.root.children[0].frame, 0, 25);
    assert!(result.root.overflow);
}

#[test]
fn horizontal_scroll_offset_is_directional_and_preserves_the_mirror_invariant() {
    let metrics = LatinTableMetrics::new();
    let scroll = node(
        1,
        LayoutNodeKind::Scroll {
            axis: Some(Axis::Horizontal),
        },
        vec![spacer(2, Some(25))],
    );
    let mut measurements = LayoutMeasurements::default();
    measurements.set_scroll_offset(id(1), lu(2));
    let ltr = full_layout(&scroll, 30, 20, Direction::Ltr, &metrics, &measurements);
    let rtl = full_layout(&scroll, 30, 20, Direction::Rtl, &metrics, &measurements);

    assert_eq!(ltr.root.clip, Some(ltr.root.frame));
    assert_eq!(rtl.root.clip, Some(rtl.root.frame));
    assert_eq!(ltr.root.children[0].frame.x, lu(-2));
    assert_eq!(rtl.root.children[0].frame.x, lu(7));
    assert_mirror(&ltr.root, &rtl.root, lu(30));
}

#[test]
fn nested_scrolls_keep_independent_clips_and_offsets() {
    let metrics = LatinTableMetrics::new();
    let inner = node(
        2,
        LayoutNodeKind::Scroll {
            axis: Some(Axis::Vertical),
        },
        vec![spacer(3, Some(10))],
    );
    let outer = node(
        1,
        LayoutNodeKind::Scroll {
            axis: Some(Axis::Vertical),
        },
        vec![inner],
    );
    let mut measurements = LayoutMeasurements::default();
    measurements.set_scroll_offset(id(1), Lu::ZERO);
    measurements.set_scroll_offset(id(2), Lu::ZERO);
    let result = full_layout(&outer, 30, 5, Direction::Ltr, &metrics, &measurements);

    assert_eq!(result.root.clip, Some(result.root.frame));
    assert!(result.root.overflow);
    assert_eq!(
        result.root.children[0].clip,
        Some(result.root.children[0].frame)
    );
    assert_size(result.root.children[0].frame, 0, 10);
    assert_size(result.root.children[0].children[0].frame, 0, 10);
}

#[test]
fn center_uses_floor_for_odd_free_space_and_stretch_uses_final_content_size() {
    let metrics = LatinTableMetrics::new();
    let child = node(2, LayoutNodeKind::TextField, Vec::new());
    let mut measurements = LayoutMeasurements::default();
    measurements
        .set_intrinsic_size(id(2), Size::new(lu(7), lu(2)))
        .unwrap();
    let cross_width = Lu::from_raw(lu(20).raw() + 1);
    let constraints = Constraints::tight(Size::new(cross_width, lu(10)));

    for (align, expected_ltr, expected_rtl, expected_width) in [
        (Align::Start, Lu::ZERO, Lu::from_raw(833), lu(7)),
        (Align::Center, Lu::from_raw(416), Lu::from_raw(417), lu(7)),
        (Align::End, Lu::from_raw(833), Lu::ZERO, lu(7)),
        (Align::Stretch, Lu::ZERO, Lu::ZERO, cross_width),
    ] {
        let root = column(1, 0, 0, align, vec![child.clone()]);
        let ltr = measure(&root, constraints, Direction::Ltr, &metrics, &measurements).unwrap();
        let rtl = measure(&root, constraints, Direction::Rtl, &metrics, &measurements).unwrap();
        assert_eq!(ltr.children[0].frame.x, expected_ltr);
        assert_eq!(rtl.children[0].frame.x, expected_rtl);
        assert_eq!(ltr.children[0].frame.width, expected_width);
    }
}

#[test]
fn stretch_with_unbounded_cross_maximum_uses_content_cross_zero() {
    let metrics = LatinTableMetrics::new();
    let children = vec![node(2, LayoutNodeKind::TextField, Vec::new())];
    let root = column(1, 0, 0, Align::Stretch, children);
    let mut measurements = LayoutMeasurements::default();
    measurements
        .set_intrinsic_size(id(2), Size::new(lu(9), lu(3)))
        .unwrap();
    let result = measure(
        &root,
        Constraints::unbounded(),
        Direction::Ltr,
        &metrics,
        &measurements,
    )
    .unwrap();

    assert_eq!(result.frame.width, Lu::ZERO);
    assert_eq!(result.children[0].frame.width, Lu::ZERO);
}

#[test]
fn stack_mirror_holds_when_padding_exceeds_the_frame() {
    let metrics = LatinTableMetrics::new();
    let mut measurements = LayoutMeasurements::default();
    measurements
        .set_intrinsic_size(id(2), Size::new(lu(6), lu(2)))
        .unwrap();
    let root = node(
        1,
        LayoutNodeKind::Stack { padding: lu(3) },
        vec![node(2, LayoutNodeKind::TextField, Vec::new())],
    );
    let constraints = Constraints {
        min_width: Lu::ZERO,
        max_width: Some(lu(4)),
        min_height: Lu::ZERO,
        max_height: Some(lu(10)),
    };
    let ltr = measure(&root, constraints, Direction::Ltr, &metrics, &measurements).unwrap();
    let rtl = measure(&root, constraints, Direction::Rtl, &metrics, &measurements).unwrap();

    assert_eq!(ltr.frame.width, lu(4));
    assert!(ltr.overflow);
    assert_mirror(&ltr, &rtl, ltr.frame.width);
}

#[test]
fn stack_overlays_children_from_padded_logical_start() {
    let metrics = LatinTableMetrics::new();
    let children = vec![
        node(2, LayoutNodeKind::TextField, Vec::new()),
        node(3, LayoutNodeKind::TextField, Vec::new()),
    ];
    let root = node(1, LayoutNodeKind::Stack { padding: lu(3) }, children);
    let mut measurements = LayoutMeasurements::default();
    measurements
        .set_intrinsic_size(id(2), Size::new(lu(5), lu(4)))
        .unwrap();
    measurements
        .set_intrinsic_size(id(3), Size::new(lu(8), lu(2)))
        .unwrap();
    let ltr = measure(
        &root,
        Constraints::unbounded(),
        Direction::Ltr,
        &metrics,
        &measurements,
    )
    .unwrap();
    let rtl = measure(
        &root,
        Constraints::unbounded(),
        Direction::Rtl,
        &metrics,
        &measurements,
    )
    .unwrap();

    assert_size(ltr.frame, 14, 10);
    assert_eq!(ltr.children[0].frame.x, lu(3));
    assert_eq!(ltr.children[1].frame.x, lu(3));
    assert_eq!(ltr.children[0].frame.y, lu(3));
    assert_eq!(ltr.children[1].frame.y, lu(3));
    assert_eq!(rtl.children[0].frame.x, lu(6));
    assert_eq!(rtl.children[1].frame.x, lu(3));
}

#[test]
fn empty_containers_padding_overflow_and_nested_fragment_transparency() {
    let metrics = LatinTableMetrics::new();
    let empty = LayoutMeasurements::default();
    let constraints = Constraints::unbounded();
    for root in [
        column(1, 0, 3, Align::Start, Vec::new()),
        row(2, 0, 3, Align::Start, Vec::new()),
        node(3, LayoutNodeKind::Stack { padding: lu(3) }, Vec::new()),
    ] {
        let result = measure(&root, constraints, Direction::Ltr, &metrics, &empty).unwrap();
        assert_size(result.frame, 6, 6);
        assert!(result.children.is_empty());
    }
    let scroll = node(
        4,
        LayoutNodeKind::Scroll {
            axis: Some(Axis::Vertical),
        },
        Vec::new(),
    );
    let mut scroll_measurements = LayoutMeasurements::default();
    scroll_measurements.set_scroll_offset(id(4), Lu::ZERO);
    let empty_scroll = measure(
        &scroll,
        constraints,
        Direction::Ltr,
        &metrics,
        &scroll_measurements,
    )
    .unwrap();
    assert_size(empty_scroll.frame, 0, 0);

    let padded = column(5, 0, 15, Align::Start, Vec::new());
    let padding_overflow = measure(
        &padded,
        Constraints::tight(Size::new(lu(20), lu(20))),
        Direction::Ltr,
        &metrics,
        &empty,
    )
    .unwrap();
    assert_size(padding_overflow.frame, 20, 20);
    assert!(padding_overflow.overflow);

    let zero_stack_spacer = node(
        6,
        LayoutNodeKind::Stack { padding: Lu::ZERO },
        vec![spacer(7, Some(0))],
    );
    let zero_spacer_result = measure(
        &zero_stack_spacer,
        constraints,
        Direction::Ltr,
        &metrics,
        &empty,
    )
    .unwrap();
    assert_size(zero_spacer_result.frame, 0, 0);
    assert_size(zero_spacer_result.children[0].frame, 0, 0);

    let plain = column(
        10,
        2,
        1,
        Align::Start,
        vec![spacer(11, Some(3)), spacer(12, Some(4))],
    );
    let wrapped = column(
        10,
        2,
        1,
        Align::Start,
        vec![
            node(
                20,
                LayoutNodeKind::Fragment,
                vec![
                    spacer(11, Some(3)),
                    node(21, LayoutNodeKind::Fragment, vec![spacer(12, Some(4))]),
                ],
            ),
            node(22, LayoutNodeKind::Fragment, Vec::new()),
        ],
    );
    let plain_result = measure(&plain, constraints, Direction::Ltr, &metrics, &empty).unwrap();
    let wrapped_result = measure(&wrapped, constraints, Direction::Ltr, &metrics, &empty).unwrap();
    assert_eq!(plain_result, wrapped_result);
}

#[test]
fn nested_flow_tree_obeys_mirror_order_and_geometry_invariants() {
    let metrics = LatinTableMetrics::new();
    let nested_row = row(
        4,
        1,
        1,
        Align::End,
        vec![spacer(5, Some(2)), spacer(6, Some(3))],
    );
    let nested_column = column(3, 1, 1, Align::End, vec![spacer(7, Some(4)), nested_row]);
    let root = row(
        1,
        2,
        1,
        Align::Center,
        vec![spacer(2, Some(3)), nested_column],
    );
    let empty = LayoutMeasurements::default();
    let ltr = full_layout(&root, 30, 20, Direction::Ltr, &metrics, &empty);
    let rtl = full_layout(&root, 30, 20, Direction::Rtl, &metrics, &empty);

    assert_mirror(&ltr.root, &rtl.root, lu(30));
    assert_eq!(ltr.root.children[0].node, id(2));
    assert_eq!(ltr.root.children[1].node, id(3));
    assert_eq!(ltr.root.children[1].children[1].node, id(4));
    assert_non_negative_geometry(&ltr.root);
    assert_non_negative_geometry(&rtl.root);
}

#[test]
fn deterministic_serialization_is_repeatable_and_layout_does_not_mutate_inputs() {
    let metrics = LatinTableMetrics::new();
    let root = column(
        1,
        2,
        1,
        Align::Center,
        vec![spacer(2, Some(4)), spacer(3, Some(5))],
    );
    let measurements = LayoutMeasurements::default();
    let original_root = root.clone();
    let original_measurements = measurements.clone();
    let first = full_layout(&root, 20, 20, Direction::Ltr, &metrics, &measurements);
    let second = full_layout(&root, 20, 20, Direction::Ltr, &metrics, &measurements);

    assert_eq!(first, second);
    assert_eq!(first.to_json().as_bytes(), second.to_json().as_bytes());
    assert_eq!(root, original_root);
    assert_eq!(measurements, original_measurements);
    assert_eq!(first.root.children[0].node, id(2));
    assert_eq!(first.root.children[1].node, id(3));
}

#[test]
fn viewport_changes_are_the_only_responsive_input_for_fixed_content() {
    let metrics = LatinTableMetrics::new();
    let root = column(1, 0, 0, Align::Start, vec![spacer(2, Some(15))]);
    let measurements = LayoutMeasurements::default();
    let tall = full_layout(&root, 30, 20, Direction::Ltr, &metrics, &measurements);
    let short = full_layout(&root, 30, 10, Direction::Ltr, &metrics, &measurements);

    assert_size(tall.root.frame, 30, 20);
    assert!(!tall.root.overflow);
    assert_size(short.root.frame, 30, 10);
    assert!(short.root.overflow);
    assert_size(tall.root.children[0].frame, 0, 15);
    assert_size(short.root.children[0].frame, 0, 15);
}

#[test]
fn scroll_offset_clips_unbounded_content_and_negative_offsets_are_rejected() {
    let metrics = LatinTableMetrics::new();
    let scroll = node(
        1,
        LayoutNodeKind::Scroll {
            axis: Some(Axis::Vertical),
        },
        vec![spacer(2, Some(10))],
    );
    let mut measurements = LayoutMeasurements::default();
    measurements.set_scroll_offset(id(1), lu(2));
    let result = measure(
        &scroll,
        Constraints::unbounded(),
        Direction::Ltr,
        &metrics,
        &measurements,
    )
    .unwrap();
    assert_size(result.frame, 0, 10);
    assert_eq!(result.clip, Some(result.frame));
    assert_eq!(result.children[0].frame.y, lu(-2));
    assert!(!result.overflow);

    measurements.set_scroll_offset(id(1), lu(-1));
    assert!(matches!(
        measure(
            &scroll,
            Constraints::unbounded(),
            Direction::Ltr,
            &metrics,
            &measurements,
        ),
        Err(LayoutError::NegativeDimension {
            property: "scroll offset",
            ..
        })
    ));
}

#[test]
fn layout_errors_cover_open_semantics_and_invalid_arithmetic() {
    let metrics = LatinTableMetrics::new();
    let empty = LayoutMeasurements::default();
    let none_spacer = column(1, 0, 0, Align::Start, vec![spacer(2, None)]);
    assert!(matches!(
        measure(
            &none_spacer,
            Constraints::unbounded(),
            Direction::Ltr,
            &metrics,
            &empty
        ),
        Err(LayoutError::UnresolvedOpenQuestion {
            question: "OQ-LAY-03 (Spacer size None)",
            ..
        })
    ));

    let stack_spacer = node(
        3,
        LayoutNodeKind::Stack { padding: Lu::ZERO },
        vec![spacer(4, Some(5))],
    );
    assert!(matches!(
        measure(
            &stack_spacer,
            Constraints::unbounded(),
            Direction::Ltr,
            &metrics,
            &empty
        ),
        Err(LayoutError::SpacerRequiresFlowParent(_))
    ));

    let scroll_without_axis = node(5, LayoutNodeKind::Scroll { axis: None }, Vec::new());
    let mut scroll_inputs = LayoutMeasurements::default();
    scroll_inputs.set_scroll_offset(id(5), Lu::ZERO);
    assert!(matches!(
        measure(
            &scroll_without_axis,
            Constraints::unbounded(),
            Direction::Ltr,
            &metrics,
            &scroll_inputs
        ),
        Err(LayoutError::UnresolvedOpenQuestion {
            question: "OQ-LAY-06 (Scroll axis default)",
            ..
        })
    ));

    let invalid_constraints = Constraints {
        min_width: lu(3),
        max_width: Some(lu(2)),
        min_height: Lu::ZERO,
        max_height: None,
    };
    assert!(matches!(
        measure(
            &column(6, 0, 0, Align::Start, Vec::new()),
            invalid_constraints,
            Direction::Ltr,
            &metrics,
            &empty
        ),
        Err(LayoutError::InvalidConstraint {
            axis: Axis::Horizontal,
            ..
        })
    ));

    let negative_padding = column(7, 0, -1, Align::Start, Vec::new());
    assert!(matches!(
        measure(
            &negative_padding,
            Constraints::unbounded(),
            Direction::Ltr,
            &metrics,
            &empty
        ),
        Err(LayoutError::NegativeDimension {
            property: "padding",
            ..
        })
    ));

    let large = node(
        8,
        LayoutNodeKind::Column {
            gap: Lu::ZERO,
            padding: Lu::ZERO,
            align: Align::Start,
        },
        vec![
            node(
                9,
                LayoutNodeKind::Spacer {
                    size: Some(Lu::from_raw(i32::MAX)),
                },
                Vec::new(),
            ),
            node(
                10,
                LayoutNodeKind::Spacer {
                    size: Some(Lu::from_raw(1)),
                },
                Vec::new(),
            ),
        ],
    );
    assert!(matches!(
        measure(
            &large,
            Constraints::unbounded(),
            Direction::Ltr,
            &metrics,
            &empty
        ),
        Err(LayoutError::ArithmeticOverflow(_))
    ));

    let duplicate_ids = column(
        11,
        0,
        0,
        Align::Start,
        vec![spacer(12, Some(1)), spacer(12, Some(2))],
    );
    assert!(matches!(
        measure(
            &duplicate_ids,
            Constraints::unbounded(),
            Direction::Ltr,
            &metrics,
            &empty
        ),
        Err(LayoutError::DuplicateNodeId(_))
    ));

    let reserved = LayoutNode::new(
        NodeId::synthetic_root(),
        LayoutNodeKind::Column {
            gap: Lu::ZERO,
            padding: Lu::ZERO,
            align: Align::Start,
        },
        Vec::new(),
    );
    assert!(matches!(
        measure(
            &reserved,
            Constraints::unbounded(),
            Direction::Ltr,
            &metrics,
            &empty
        ),
        Err(LayoutError::ReservedNodeId(_))
    ));

    let spacer_with_children = node(
        13,
        LayoutNodeKind::Spacer { size: Some(lu(1)) },
        vec![spacer(14, Some(1))],
    );
    let parent = column(15, 0, 0, Align::Start, vec![spacer_with_children]);
    assert!(matches!(
        measure(
            &parent,
            Constraints::unbounded(),
            Direction::Ltr,
            &metrics,
            &empty
        ),
        Err(LayoutError::UnexpectedChildren {
            kind: LayoutElementKind::Spacer,
            ..
        })
    ));
}

#[test]
fn intrinsic_leaves_require_explicit_measures_and_button_uses_text_stub() {
    let metrics = LatinTableMetrics::new();
    let field = node(1, LayoutNodeKind::TextField, Vec::new());
    let image = node(
        2,
        LayoutNodeKind::Image {
            source: "asset://icon".to_string(),
        },
        Vec::new(),
    );
    let mut measurements = LayoutMeasurements::default();
    measurements
        .set_intrinsic_size(id(1), Size::new(lu(4), lu(5)))
        .unwrap();
    measurements
        .set_intrinsic_size(id(2), Size::new(lu(8), lu(7)))
        .unwrap();
    let field_box = measure(
        &field,
        Constraints::unbounded(),
        Direction::Ltr,
        &metrics,
        &measurements,
    )
    .unwrap();
    let image_box = measure(
        &image,
        Constraints::unbounded(),
        Direction::Ltr,
        &metrics,
        &measurements,
    )
    .unwrap();
    assert_size(field_box.frame, 4, 5);
    assert_size(image_box.frame, 8, 7);
    assert!(matches!(
        measure(
            &image,
            Constraints::unbounded(),
            Direction::Ltr,
            &metrics,
            &LayoutMeasurements::default(),
        ),
        Err(LayoutError::MissingIntrinsicMeasurement {
            kind: LayoutElementKind::Image,
            ..
        })
    ));

    let button = node(
        3,
        LayoutNodeKind::Button {
            label: "A".to_string(),
        },
        Vec::new(),
    );
    let button_box = measure(
        &button,
        Constraints::unbounded(),
        Direction::Ltr,
        &metrics,
        &measurements,
    )
    .unwrap();
    assert_eq!(button_box.kind, LayoutElementKind::Button);
    assert_size(button_box.frame, 6, 16);
}

#[test]
fn text_stub_drives_layout_and_reports_non_latin_as_a_defined_error() {
    let metrics = LatinTableMetrics::new();
    let text = node(
        1,
        LayoutNodeKind::Text {
            text: "abc".to_string(),
            role: Some(TextRole::Body),
        },
        Vec::new(),
    );
    let constraints = Constraints {
        min_width: Lu::ZERO,
        max_width: Some(lu(6)),
        min_height: Lu::ZERO,
        max_height: None,
    };
    let result = measure(
        &text,
        constraints,
        Direction::Ltr,
        &metrics,
        &LayoutMeasurements::default(),
    )
    .unwrap();
    assert_size(result.frame, 6, 48);

    let empty_text = node(
        3,
        LayoutNodeKind::Text {
            text: String::new(),
            role: None,
        },
        Vec::new(),
    );
    let empty_text_result = measure(
        &empty_text,
        Constraints::unbounded(),
        Direction::Ltr,
        &metrics,
        &LayoutMeasurements::default(),
    )
    .unwrap();
    assert_size(empty_text_result.frame, 0, 0);

    let unsupported = node(
        2,
        LayoutNodeKind::Text {
            text: "é".to_string(),
            role: Some(TextRole::Body),
        },
        Vec::new(),
    );
    assert!(matches!(
        measure(
            &unsupported,
            Constraints::unbounded(),
            Direction::Ltr,
            &metrics,
            &LayoutMeasurements::default(),
        ),
        Err(LayoutError::TextMeasure {
            source: super::super::TextMeasureError::UnsupportedCharacter('é'),
            ..
        })
    ));
}

#[test]
fn empty_and_multiple_roots_use_the_synthetic_column_boundary() {
    let metrics = LatinTableMetrics::new();
    let empty = LayoutMeasurements::default();
    let empty_result = layout(
        &[],
        viewport(20, 10, Direction::Ltr, &metrics),
        &metrics,
        &empty,
    )
    .unwrap();
    assert!(empty_result.root.node.is_synthetic_root());
    assert_eq!(empty_result.root.kind, LayoutElementKind::Column);
    assert_size(empty_result.root.frame, 20, 10);
    assert!(empty_result.root.children.is_empty());

    let roots = vec![
        node(1, LayoutNodeKind::TextField, Vec::new()),
        node(
            2,
            LayoutNodeKind::Fragment,
            vec![node(3, LayoutNodeKind::TextField, Vec::new())],
        ),
    ];
    let mut measurements = LayoutMeasurements::default();
    measurements
        .set_intrinsic_size(id(1), Size::new(lu(2), lu(3)))
        .unwrap();
    measurements
        .set_intrinsic_size(id(3), Size::new(lu(4), lu(5)))
        .unwrap();
    let result = layout(
        &roots,
        viewport(20, 10, Direction::Ltr, &metrics),
        &metrics,
        &measurements,
    )
    .unwrap();
    assert!(result.root.node.is_synthetic_root());
    assert_eq!(result.root.children[0].node, id(1));
    assert_eq!(result.root.children[1].node, id(3));
    assert_eq!(result.root.children[0].frame.y, Lu::ZERO);
    assert_eq!(result.root.children[1].frame.y, lu(3));

    let root_fragment = node(
        30,
        LayoutNodeKind::Fragment,
        vec![node(31, LayoutNodeKind::TextField, Vec::new())],
    );
    measurements
        .set_intrinsic_size(id(31), Size::new(lu(3), lu(4)))
        .unwrap();
    let single_fragment_result = full_layout(
        &root_fragment,
        20,
        10,
        Direction::Ltr,
        &metrics,
        &measurements,
    );
    assert_eq!(single_fragment_result.root.node, id(31));
    assert_eq!(
        single_fragment_result.root.kind,
        LayoutElementKind::TextField
    );
    assert_size(single_fragment_result.root.frame, 20, 10);
}

#[test]
fn viewport_metrics_mismatch_and_negative_dimensions_are_rejected() {
    let metrics = LatinTableMetrics::new();
    let root = column(1, 0, 0, Align::Start, Vec::new());
    let empty = LayoutMeasurements::default();
    let wrong_metrics = Viewport::new(
        lu(20),
        lu(10),
        Direction::Ltr,
        crate::layout::MetricsId::new("other/v1"),
    );
    assert!(matches!(
        layout(std::slice::from_ref(&root), wrong_metrics, &metrics, &empty),
        Err(LayoutError::MetricsIdMismatch { .. })
    ));

    let negative_viewport = Viewport::new(
        Lu::from_raw(-1),
        lu(10),
        Direction::Ltr,
        metrics.metrics_id().clone(),
    );
    assert!(matches!(
        layout(&[root], negative_viewport, &metrics, &empty),
        Err(LayoutError::NegativeDimension {
            property: "viewport width",
            ..
        })
    ));
}
