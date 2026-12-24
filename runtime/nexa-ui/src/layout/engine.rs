//! Pure measure/arrange implementation for the canonical Layout IR.

use super::ir::{
    Align, Axis, Constraints, Direction, LayoutBox, LayoutElementKind, LayoutError, LayoutIr,
    LayoutMeasurements, LayoutNode, LayoutNodeKind, NodeId, Rect, Size, Viewport,
    checked_coordinate,
};
use super::{Lu, MeasuredText, TextMeasureLog, TextMetrics, TextRequest, TextResult, TextRole};
use crate::Node;
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug)]
struct Point {
    x: Lu,
    y: Lu,
}

#[derive(Clone, Copy, Debug)]
enum MeasuredLayout {
    Flow {
        axis: Axis,
        padding: Lu,
        gap: Lu,
        align: Align,
    },
    Stack {
        padding: Lu,
    },
    Scroll {
        axis: Axis,
        offset: Lu,
    },
    Leaf,
}

struct FlowSpec<'a> {
    id: NodeId,
    kind: LayoutElementKind,
    children: &'a [LayoutNode],
    axis: Axis,
    padding: Lu,
    gap: Lu,
    align: Align,
    constraints: Constraints,
}

#[derive(Clone, Debug)]
struct MeasuredNode {
    id: NodeId,
    kind: LayoutElementKind,
    size: Size,
    overflow: bool,
    layout: MeasuredLayout,
    children: Vec<MeasuredNode>,
    /// Text measurement provenance for `Text`/`Button` leaves. Set from the measurement
    /// whose result became this node's size, so the log cannot disagree with the
    /// arranged frame even if a future pass measures a box repeatedly.
    text: Option<MeasuredText>,
}

struct MeasurePass<'a> {
    direction: Direction,
    text_metrics: &'a dyn TextMetrics,
    measurements: &'a LayoutMeasurements,
    /// Counts provider calls so the log can report repeat measurements without
    /// changing any result.
    text_calls: std::cell::Cell<usize>,
}

/// Layout result plus the text-measurement provenance of the pass that produced it.
#[derive(Clone, Debug)]
pub struct LayoutOutput {
    /// The canonical version-1 Layout IR (unchanged by this addition).
    pub ir: LayoutIr,
    /// Every text measurement behind `ir`, in layout preorder.
    pub text: TextMeasureLog,
}

/// Constrained unit-level result plus its text-measurement provenance.
#[derive(Clone, Debug)]
pub struct ConstrainedLayoutOutput {
    /// The arranged box at origin `(0, 0)`.
    pub root: LayoutBox,
    /// Every text measurement behind `root`, in layout preorder.
    pub text: TextMeasureLog,
}

/// Lays out a committed list of typed nodes against the tight root viewport.
///
/// Zero or multiple flattened roots use a synthetic zero-gap/padding Column;
/// one flattened root preserves its committed identity. The function reads no
/// ambient state and writes neither the source tree nor the measurement inputs.
pub fn layout(
    roots: &[LayoutNode],
    viewport: Viewport,
    text_metrics: &dyn TextMetrics,
    measurements: &LayoutMeasurements,
) -> Result<LayoutIr, LayoutError> {
    layout_with_text_log(roots, viewport, text_metrics, measurements).map(|output| output.ir)
}

/// Lays out committed nodes and returns the Layout IR **plus** its text-measurement log.
///
/// The IR is byte-identical to what [`layout`] returns for the same inputs; the log is
/// additive provenance (`docs/ui/GRAPHICS_TYPOGRAPHY.md` §8.4). Callers that do not need
/// provenance should keep using [`layout`].
pub fn layout_with_text_log(
    roots: &[LayoutNode],
    viewport: Viewport,
    text_metrics: &dyn TextMetrics,
    measurements: &LayoutMeasurements,
) -> Result<LayoutOutput, LayoutError> {
    validate_non_negative(viewport.width, None, "viewport width")?;
    validate_non_negative(viewport.height, None, "viewport height")?;
    if viewport.metrics != *text_metrics.metrics_id() {
        return Err(LayoutError::MetricsIdMismatch {
            viewport: viewport.metrics,
            provider: text_metrics.metrics_id().clone(),
        });
    }
    ensure_unique_ids(roots)?;

    let pass = MeasurePass {
        direction: viewport.direction,
        text_metrics,
        measurements,
        text_calls: std::cell::Cell::new(0),
    };
    let roots = flatten_nodes(roots);
    let constraints = Constraints::tight(Size::new(viewport.width, viewport.height));
    let measured = if let [root] = roots.as_slice() {
        pass.measure_node(root, constraints, None)?
    } else {
        let children: Vec<LayoutNode> = roots.into_iter().cloned().collect();
        pass.measure_flow(FlowSpec {
            id: NodeId::synthetic_root(),
            kind: LayoutElementKind::Column,
            children: &children,
            axis: Axis::Vertical,
            padding: Lu::ZERO,
            gap: Lu::ZERO,
            align: Align::Start,
            constraints,
        })?
    };
    let mut entries = Vec::new();
    let root = pass.arrange(
        &measured,
        Point {
            x: Lu::ZERO,
            y: Lu::ZERO,
        },
        &mut entries,
    )?;
    Ok(LayoutOutput {
        ir: LayoutIr {
            model_version: super::ir::LAYOUT_MODEL_VERSION,
            viewport: viewport.clone(),
            metrics: viewport.metrics.clone(),
            root,
        },
        text: TextMeasureLog::new(viewport.metrics, pass.text_calls.get(), entries),
    })
}

/// Adapts the Rust UI runtime's committed tree and lays it out.
pub fn layout_committed(
    root: &Node,
    viewport: Viewport,
    text_metrics: &dyn TextMetrics,
    measurements: &LayoutMeasurements,
) -> Result<LayoutIr, LayoutError> {
    layout_committed_with_text_log(root, viewport, text_metrics, measurements)
        .map(|output| output.ir)
}

/// Adapts the committed runtime tree and returns the Layout IR plus its text log.
pub fn layout_committed_with_text_log(
    root: &Node,
    viewport: Viewport,
    text_metrics: &dyn TextMetrics,
    measurements: &LayoutMeasurements,
) -> Result<LayoutOutput, LayoutError> {
    let root = LayoutNode::from_committed(root)?;
    layout_with_text_log(&[root], viewport, text_metrics, measurements)
}

/// Measures and arranges one node under an explicit constraint.
///
/// This unit-level entry point is useful for the hand-derived unbounded
/// measure vector and deterministic layout tests. It returns a box at origin
/// `(0, 0)` and uses the selected provider's metrics ID.
pub fn layout_under_constraints(
    root: &LayoutNode,
    constraints: Constraints,
    direction: Direction,
    text_metrics: &dyn TextMetrics,
    measurements: &LayoutMeasurements,
) -> Result<LayoutBox, LayoutError> {
    layout_under_constraints_with_text_log(root, constraints, direction, text_metrics, measurements)
        .map(|output| output.root)
}

/// Measures and arranges one node under an explicit constraint, returning the box and
/// its text-measurement log.
pub fn layout_under_constraints_with_text_log(
    root: &LayoutNode,
    constraints: Constraints,
    direction: Direction,
    text_metrics: &dyn TextMetrics,
    measurements: &LayoutMeasurements,
) -> Result<ConstrainedLayoutOutput, LayoutError> {
    validate_constraints(constraints)?;
    ensure_unique_ids(std::slice::from_ref(root))?;
    let pass = MeasurePass {
        direction,
        text_metrics,
        measurements,
        text_calls: std::cell::Cell::new(0),
    };
    let roots = flatten_nodes(std::slice::from_ref(root));
    let measured = if let [root] = roots.as_slice() {
        pass.measure_node(root, constraints, None)?
    } else {
        let children: Vec<LayoutNode> = roots.into_iter().cloned().collect();
        pass.measure_flow(FlowSpec {
            id: NodeId::synthetic_root(),
            kind: LayoutElementKind::Column,
            children: &children,
            axis: Axis::Vertical,
            padding: Lu::ZERO,
            gap: Lu::ZERO,
            align: Align::Start,
            constraints,
        })?
    };
    let mut entries = Vec::new();
    let root = pass.arrange(
        &measured,
        Point {
            x: Lu::ZERO,
            y: Lu::ZERO,
        },
        &mut entries,
    )?;
    Ok(ConstrainedLayoutOutput {
        root,
        text: TextMeasureLog::new(
            text_metrics.metrics_id().clone(),
            pass.text_calls.get(),
            entries,
        ),
    })
}

impl MeasurePass<'_> {
    fn measure_node(
        &self,
        node: &LayoutNode,
        constraints: Constraints,
        parent_main_axis: Option<Axis>,
    ) -> Result<MeasuredNode, LayoutError> {
        validate_constraints(constraints)?;
        if matches!(&node.kind, LayoutNodeKind::Fragment) {
            return Err(LayoutError::UnflattenedFragment(node.id.clone()));
        }

        match &node.kind {
            LayoutNodeKind::Column {
                gap,
                padding,
                align,
            } => self.measure_flow(FlowSpec {
                id: node.id.clone(),
                kind: LayoutElementKind::Column,
                children: &node.children,
                axis: Axis::Vertical,
                padding: *padding,
                gap: *gap,
                align: *align,
                constraints,
            }),
            LayoutNodeKind::Row {
                gap,
                padding,
                align,
            } => self.measure_flow(FlowSpec {
                id: node.id.clone(),
                kind: LayoutElementKind::Row,
                children: &node.children,
                axis: Axis::Horizontal,
                padding: *padding,
                gap: *gap,
                align: *align,
                constraints,
            }),
            LayoutNodeKind::Stack { padding } => self.measure_stack(node, *padding, constraints),
            LayoutNodeKind::Scroll { axis } => self.measure_scroll(node, *axis, constraints),
            LayoutNodeKind::Spacer { size } => {
                self.measure_spacer(node, *size, parent_main_axis, constraints)
            }
            LayoutNodeKind::Text { text, role } => {
                self.measure_text_leaf(node, text, role.unwrap_or(TextRole::Body), constraints)
            }
            LayoutNodeKind::Button { label } => {
                self.measure_text_leaf(node, label, TextRole::Body, constraints)
            }
            LayoutNodeKind::TextField => {
                self.measure_intrinsic_leaf(node, LayoutElementKind::TextField, constraints)
            }
            LayoutNodeKind::Image { .. } => {
                self.measure_intrinsic_leaf(node, LayoutElementKind::Image, constraints)
            }
            LayoutNodeKind::Fragment => Err(LayoutError::UnflattenedFragment(node.id.clone())),
        }
    }

    fn measure_flow(&self, spec: FlowSpec<'_>) -> Result<MeasuredNode, LayoutError> {
        let FlowSpec {
            id,
            kind,
            children: raw_children,
            axis,
            padding,
            gap,
            align,
            constraints,
        } = spec;
        validate_non_negative(padding, Some(&id), "padding")?;
        validate_non_negative(gap, Some(&id), "gap")?;
        validate_constraints(constraints)?;
        let padding_total = doubled(padding, "flow padding")?;
        let child_constraints = Constraints {
            min_width: Lu::ZERO,
            max_width: content_max(constraints.max_width, padding_total, "content max width")?,
            min_height: Lu::ZERO,
            max_height: content_max(constraints.max_height, padding_total, "content max height")?,
        };
        let children = flatten_nodes(raw_children);
        let mut measured_children = Vec::with_capacity(children.len());
        let mut content_cross = 0_i64;

        if align != Align::Stretch {
            for child in &children {
                let child_constraints = flow_child_constraints(child, axis, child_constraints)?;
                let measured = self.measure_node(child, child_constraints, Some(axis))?;
                content_cross =
                    content_cross.max(i64::from(cross_extent(measured.size, axis).raw()));
                measured_children.push(measured);
            }
        }

        let cross_intrinsic = content_cross
            .checked_add(padding_total)
            .ok_or(LayoutError::ArithmeticOverflow("flow cross extent"))?;
        let (outer_cross, cross_overflow) = clamp_extent(
            cross_intrinsic,
            min_cross(constraints, axis),
            max_cross(constraints, axis),
            "flow cross size",
        )?;
        let inner_cross = inner_extent(outer_cross, padding_total)?;

        if align == Align::Stretch {
            let mut stretch_constraints = child_constraints;
            tighten_cross(&mut stretch_constraints, axis, inner_cross);
            for child in &children {
                let stretch_constraints = flow_child_constraints(child, axis, stretch_constraints)?;
                measured_children.push(self.measure_node(
                    child,
                    stretch_constraints,
                    Some(axis),
                )?);
            }
        }

        let content_main = sum_main_extent(&measured_children, axis, gap)?;
        let main_intrinsic = content_main
            .checked_add(padding_total)
            .ok_or(LayoutError::ArithmeticOverflow("flow main extent"))?;
        let (outer_main, main_overflow) = clamp_extent(
            main_intrinsic,
            min_main(constraints, axis),
            max_main(constraints, axis),
            "flow main size",
        )?;
        let size = match axis {
            Axis::Vertical => Size::new(outer_cross, outer_main),
            Axis::Horizontal => Size::new(outer_main, outer_cross),
        };

        Ok(MeasuredNode {
            id,
            kind,
            size,
            overflow: cross_overflow || main_overflow,
            layout: MeasuredLayout::Flow {
                axis,
                padding,
                gap,
                align,
            },
            children: measured_children,
            text: None,
        })
    }

    fn measure_stack(
        &self,
        node: &LayoutNode,
        padding: Lu,
        constraints: Constraints,
    ) -> Result<MeasuredNode, LayoutError> {
        validate_non_negative(padding, Some(&node.id), "padding")?;
        let padding_total = doubled(padding, "Stack padding")?;
        let child_constraints = Constraints {
            min_width: Lu::ZERO,
            max_width: content_max(constraints.max_width, padding_total, "Stack max width")?,
            min_height: Lu::ZERO,
            max_height: content_max(constraints.max_height, padding_total, "Stack max height")?,
        };
        let mut children = Vec::new();
        let mut content_width = 0_i64;
        let mut content_height = 0_i64;
        for child in flatten_nodes(&node.children) {
            let measured = self.measure_node(child, child_constraints, None)?;
            content_width = content_width.max(i64::from(measured.size.width.raw()));
            content_height = content_height.max(i64::from(measured.size.height.raw()));
            children.push(measured);
        }
        let (width, overflow_w) = clamp_extent(
            content_width
                .checked_add(padding_total)
                .ok_or(LayoutError::ArithmeticOverflow("Stack width"))?,
            constraints.min_width,
            constraints.max_width,
            "Stack width",
        )?;
        let (height, overflow_h) = clamp_extent(
            content_height
                .checked_add(padding_total)
                .ok_or(LayoutError::ArithmeticOverflow("Stack height"))?,
            constraints.min_height,
            constraints.max_height,
            "Stack height",
        )?;
        Ok(MeasuredNode {
            id: node.id.clone(),
            kind: LayoutElementKind::Stack,
            size: Size::new(width, height),
            overflow: overflow_w || overflow_h,
            layout: MeasuredLayout::Stack { padding },
            children,
            text: None,
        })
    }

    fn measure_scroll(
        &self,
        node: &LayoutNode,
        axis: Option<Axis>,
        constraints: Constraints,
    ) -> Result<MeasuredNode, LayoutError> {
        let axis = axis.ok_or_else(|| LayoutError::UnresolvedOpenQuestion {
            node: node.id.clone(),
            question: "OQ-LAY-06 (Scroll axis default)",
        })?;
        let offset = self
            .measurements
            .scroll_offset(&node.id)
            .ok_or_else(|| LayoutError::MissingScrollOffset(node.id.clone()))?;
        validate_non_negative(offset, Some(&node.id), "scroll offset")?;
        let children = flatten_nodes(&node.children);
        if children.len() > 1 {
            return Err(LayoutError::ScrollNeedsSingleChild {
                node: node.id.clone(),
                count: children.len(),
            });
        }

        let child = if let Some(child) = children.first() {
            let mut child_constraints = Constraints {
                min_width: Lu::ZERO,
                max_width: constraints.max_width,
                min_height: Lu::ZERO,
                max_height: constraints.max_height,
            };
            match axis {
                Axis::Vertical => child_constraints.max_height = None,
                Axis::Horizontal => child_constraints.max_width = None,
            }
            Some(self.measure_node(child, child_constraints, Some(axis))?)
        } else {
            None
        };
        let content_size = child.as_ref().map_or(Size::zero(), |child| child.size);
        let (width, overflow_w) = scroll_extent(
            cross_extent(content_size, axis),
            min_cross(constraints, axis),
            max_cross(constraints, axis),
            "Scroll cross size",
        )?;
        let (height_or_width, overflow_main) = scroll_main_extent(
            main_extent(content_size, axis),
            min_main(constraints, axis),
            max_main(constraints, axis),
            "Scroll main size",
        )?;
        let size = match axis {
            Axis::Vertical => Size::new(width, height_or_width),
            Axis::Horizontal => Size::new(height_or_width, width),
        };
        Ok(MeasuredNode {
            id: node.id.clone(),
            kind: LayoutElementKind::Scroll,
            size,
            overflow: overflow_w || overflow_main,
            layout: MeasuredLayout::Scroll { axis, offset },
            children: child.into_iter().collect(),
            text: None,
        })
    }

    fn measure_spacer(
        &self,
        node: &LayoutNode,
        size: Option<Lu>,
        parent_main_axis: Option<Axis>,
        constraints: Constraints,
    ) -> Result<MeasuredNode, LayoutError> {
        if !node.children.is_empty() {
            return Err(LayoutError::UnexpectedChildren {
                node: node.id.clone(),
                kind: LayoutElementKind::Spacer,
            });
        }
        let size = size.ok_or_else(|| LayoutError::UnresolvedOpenQuestion {
            node: node.id.clone(),
            question: "OQ-LAY-03 (Spacer size None)",
        })?;
        validate_non_negative(size, Some(&node.id), "Spacer size")?;
        let intrinsic = match parent_main_axis {
            Some(Axis::Vertical) => Size::new(Lu::ZERO, size),
            Some(Axis::Horizontal) => Size::new(size, Lu::ZERO),
            None if size == Lu::ZERO => Size::zero(),
            None => return Err(LayoutError::SpacerRequiresFlowParent(node.id.clone())),
        };
        let (width, overflow_w) = clamp_extent(
            i64::from(intrinsic.width.raw()),
            constraints.min_width,
            constraints.max_width,
            "Spacer width",
        )?;
        let (height, overflow_h) = clamp_extent(
            i64::from(intrinsic.height.raw()),
            constraints.min_height,
            constraints.max_height,
            "Spacer height",
        )?;
        Ok(MeasuredNode {
            id: node.id.clone(),
            kind: LayoutElementKind::Spacer,
            size: Size::new(width, height),
            overflow: overflow_w || overflow_h,
            layout: MeasuredLayout::Leaf,
            children: Vec::new(),
            text: None,
        })
    }

    fn measure_text_leaf(
        &self,
        node: &LayoutNode,
        text: &str,
        role: TextRole,
        constraints: Constraints,
    ) -> Result<MeasuredNode, LayoutError> {
        if !node.children.is_empty() {
            return Err(LayoutError::UnexpectedChildren {
                node: node.id.clone(),
                kind: node.kind.element_kind().expect("text is a box"),
            });
        }
        let request = TextRequest {
            utf8: text,
            role,
            max_width: constraints.max_width,
            direction: self.direction.as_text_direction(),
            metrics: self.text_metrics.metrics_id(),
        };
        self.text_calls.set(self.text_calls.get() + 1);
        let result =
            self.text_metrics
                .measure_text(request)
                .map_err(|source| LayoutError::TextMeasure {
                    node: node.id.clone(),
                    source,
                })?;
        validate_text_result(&node.id, result, constraints.max_width)?;
        let provenance = MeasuredText {
            node: node.id.clone(),
            text: text.to_string(),
            role,
            max_width: constraints.max_width,
            direction: request.direction,
            result,
        };
        self.measured_leaf(
            node.id.clone(),
            node.kind.element_kind().expect("text/button is a box"),
            Size::new(result.width, result.height),
            constraints,
            Some(provenance),
        )
    }

    fn measure_intrinsic_leaf(
        &self,
        node: &LayoutNode,
        kind: LayoutElementKind,
        constraints: Constraints,
    ) -> Result<MeasuredNode, LayoutError> {
        if !node.children.is_empty() {
            return Err(LayoutError::UnexpectedChildren {
                node: node.id.clone(),
                kind,
            });
        }
        let intrinsic = self.measurements.intrinsic_size(&node.id).ok_or_else(|| {
            LayoutError::MissingIntrinsicMeasurement {
                node: node.id.clone(),
                kind,
            }
        })?;
        self.measured_leaf(node.id.clone(), kind, intrinsic, constraints, None)
    }

    fn measured_leaf(
        &self,
        id: NodeId,
        kind: LayoutElementKind,
        intrinsic: Size,
        constraints: Constraints,
        text: Option<MeasuredText>,
    ) -> Result<MeasuredNode, LayoutError> {
        validate_size(intrinsic, Some(&id))?;
        let (width, overflow_w) = clamp_extent(
            i64::from(intrinsic.width.raw()),
            constraints.min_width,
            constraints.max_width,
            "leaf width",
        )?;
        let (height, overflow_h) = clamp_extent(
            i64::from(intrinsic.height.raw()),
            constraints.min_height,
            constraints.max_height,
            "leaf height",
        )?;
        Ok(MeasuredNode {
            id,
            kind,
            size: Size::new(width, height),
            overflow: overflow_w || overflow_h,
            layout: MeasuredLayout::Leaf,
            children: Vec::new(),
            text,
        })
    }

    fn arrange(
        &self,
        measured: &MeasuredNode,
        origin: Point,
        text_log: &mut Vec<MeasuredText>,
    ) -> Result<LayoutBox, LayoutError> {
        let frame = Rect::new(
            origin.x,
            origin.y,
            measured.size.width,
            measured.size.height,
        )?;
        let mut clip = None;
        if let Some(entry) = &measured.text {
            // Preorder: a node's own provenance precedes its children's.
            text_log.push(entry.clone());
        }
        let children = match measured.layout {
            MeasuredLayout::Flow {
                axis,
                padding,
                gap,
                align,
            } => self.arrange_flow(measured, frame, axis, padding, gap, align, text_log)?,
            MeasuredLayout::Stack { padding } => {
                self.arrange_stack(measured, frame, padding, text_log)?
            }
            MeasuredLayout::Scroll { axis, offset } => {
                clip = Some(frame);
                self.arrange_scroll(measured, frame, axis, offset, text_log)?
            }
            MeasuredLayout::Leaf => Vec::new(),
        };
        Ok(LayoutBox {
            node: measured.id.clone(),
            kind: measured.kind,
            frame,
            clip,
            overflow: measured.overflow,
            children,
        })
    }

    // Clippy `too_many_arguments` (8/7): the parameters mirror the measure pass
    // tuple (measured node, frame, axis, padding, gap, align, text log). Grouping
    // them into a struct is deferred to the layout refactor (documented allow,
    // hygiene F-04 extension); behavior is unchanged.
    #[allow(clippy::too_many_arguments)]
    fn arrange_flow(
        &self,
        measured: &MeasuredNode,
        frame: Rect,
        axis: Axis,
        padding: Lu,
        gap: Lu,
        align: Align,
        text_log: &mut Vec<MeasuredText>,
    ) -> Result<Vec<LayoutBox>, LayoutError> {
        let padding_total = doubled(padding, "arrange flow padding")?;
        let inner_width = inner_extent(frame.width, padding_total)?;
        let inner_height = inner_extent(frame.height, padding_total)?;
        let inner_cross = cross_extent(Size::new(inner_width, inner_height), axis);
        let mut cursor = 0_i64;
        let mut boxes = Vec::with_capacity(measured.children.len());
        for (index, child) in measured.children.iter().enumerate() {
            let child_cross = cross_extent(child.size, axis);
            let free = (i64::from(inner_cross.raw()) - i64::from(child_cross.raw())).max(0);
            let cross_offset = alignment_offset(free, align);
            let child_main = i64::from(main_extent(child.size, axis).raw());
            let (x, y) = match axis {
                Axis::Vertical => (
                    inline_coordinate(
                        frame.x,
                        frame.width,
                        padding,
                        cross_offset,
                        child.size.width,
                        self.direction,
                    )?,
                    checked_coordinate(
                        checked_add(
                            checked_add(
                                i64::from(frame.y.raw()),
                                i64::from(padding.raw()),
                                "Column child y",
                            )?,
                            cursor,
                            "Column child y",
                        )?,
                        "Column child y",
                    )?,
                ),
                Axis::Horizontal => (
                    inline_coordinate(
                        frame.x,
                        frame.width,
                        padding,
                        cursor,
                        child.size.width,
                        self.direction,
                    )?,
                    checked_coordinate(
                        checked_add(
                            checked_add(
                                i64::from(frame.y.raw()),
                                i64::from(padding.raw()),
                                "Row child y",
                            )?,
                            cross_offset,
                            "Row child y",
                        )?,
                        "Row child y",
                    )?,
                ),
            };
            boxes.push(self.arrange(child, Point { x, y }, text_log)?);
            cursor = cursor
                .checked_add(child_main)
                .ok_or(LayoutError::ArithmeticOverflow("flow child cursor"))?;
            if index + 1 < measured.children.len() {
                cursor = cursor
                    .checked_add(i64::from(gap.raw()))
                    .ok_or(LayoutError::ArithmeticOverflow("flow gap cursor"))?;
            }
        }
        Ok(boxes)
    }

    fn arrange_stack(
        &self,
        measured: &MeasuredNode,
        frame: Rect,
        padding: Lu,
        text_log: &mut Vec<MeasuredText>,
    ) -> Result<Vec<LayoutBox>, LayoutError> {
        let y_start = checked_coordinate(
            i64::from(frame.y.raw()) + i64::from(padding.raw()),
            "Stack content y",
        )?;
        let mut boxes = Vec::with_capacity(measured.children.len());
        for child in &measured.children {
            let x = inline_coordinate(
                frame.x,
                frame.width,
                padding,
                0,
                child.size.width,
                self.direction,
            )?;
            boxes.push(self.arrange(child, Point { x, y: y_start }, text_log)?);
        }
        Ok(boxes)
    }

    fn arrange_scroll(
        &self,
        measured: &MeasuredNode,
        frame: Rect,
        axis: Axis,
        offset: Lu,
        text_log: &mut Vec<MeasuredText>,
    ) -> Result<Vec<LayoutBox>, LayoutError> {
        let Some(child) = measured.children.first() else {
            return Ok(Vec::new());
        };
        let (x, y) = match axis {
            Axis::Vertical => (
                inline_coordinate(
                    frame.x,
                    frame.width,
                    Lu::ZERO,
                    0,
                    child.size.width,
                    self.direction,
                )?,
                checked_coordinate(
                    i64::from(frame.y.raw()) - i64::from(offset.raw()),
                    "vertical Scroll child y",
                )?,
            ),
            Axis::Horizontal => {
                let x = match self.direction {
                    Direction::Ltr => i64::from(frame.x.raw()) - i64::from(offset.raw()),
                    Direction::Rtl => {
                        i64::from(frame.x.raw()) + i64::from(frame.width.raw())
                            - i64::from(child.size.width.raw())
                            + i64::from(offset.raw())
                    }
                };
                (checked_coordinate(x, "horizontal Scroll child x")?, frame.y)
            }
        };
        Ok(vec![self.arrange(child, Point { x, y }, text_log)?])
    }
}

fn flow_child_constraints(
    child: &LayoutNode,
    main_axis: Axis,
    mut constraints: Constraints,
) -> Result<Constraints, LayoutError> {
    if let LayoutNodeKind::Spacer { size: Some(size) } = &child.kind {
        validate_non_negative(*size, Some(&child.id), "Spacer size")?;
        match main_axis {
            Axis::Vertical => {
                constraints.min_height = *size;
                constraints.max_height = Some(*size);
            }
            Axis::Horizontal => {
                constraints.min_width = *size;
                constraints.max_width = Some(*size);
            }
        }
    }
    validate_constraints(constraints)?;
    Ok(constraints)
}

fn flatten_nodes(nodes: &[LayoutNode]) -> Vec<&LayoutNode> {
    fn flatten<'a>(node: &'a LayoutNode, out: &mut Vec<&'a LayoutNode>) {
        if matches!(&node.kind, LayoutNodeKind::Fragment) {
            for child in &node.children {
                flatten(child, out);
            }
        } else {
            out.push(node);
        }
    }
    let mut out = Vec::new();
    for node in nodes {
        flatten(node, &mut out);
    }
    out
}

fn ensure_unique_ids(roots: &[LayoutNode]) -> Result<(), LayoutError> {
    fn visit(node: &LayoutNode, seen: &mut BTreeSet<NodeId>) -> Result<(), LayoutError> {
        if !matches!(&node.kind, LayoutNodeKind::Fragment) {
            if node.id.is_synthetic_root() {
                return Err(LayoutError::ReservedNodeId(node.id.clone()));
            }
            if !seen.insert(node.id.clone()) {
                return Err(LayoutError::DuplicateNodeId(node.id.clone()));
            }
        }
        for child in &node.children {
            visit(child, seen)?;
        }
        Ok(())
    }
    let mut seen = BTreeSet::new();
    for root in roots {
        visit(root, &mut seen)?;
    }
    Ok(())
}

fn validate_non_negative(
    value: Lu,
    node: Option<&NodeId>,
    property: &'static str,
) -> Result<(), LayoutError> {
    if value.raw() < 0 {
        return Err(LayoutError::NegativeDimension {
            node: node.cloned(),
            property,
            value,
        });
    }
    Ok(())
}

fn validate_size(size: Size, node: Option<&NodeId>) -> Result<(), LayoutError> {
    validate_non_negative(size.width, node, "width")?;
    validate_non_negative(size.height, node, "height")?;
    Ok(())
}

fn validate_constraints(constraints: Constraints) -> Result<(), LayoutError> {
    for (axis, min, max) in [
        (
            Axis::Horizontal,
            constraints.min_width,
            constraints.max_width,
        ),
        (
            Axis::Vertical,
            constraints.min_height,
            constraints.max_height,
        ),
    ] {
        validate_non_negative(min, None, "constraint minimum")?;
        if let Some(max) = max {
            validate_non_negative(max, None, "constraint maximum")?;
            if min > max {
                return Err(LayoutError::InvalidConstraint {
                    axis,
                    min,
                    max: Some(max),
                });
            }
        }
    }
    Ok(())
}

fn checked_add(left: i64, right: i64, operation: &'static str) -> Result<i64, LayoutError> {
    left.checked_add(right)
        .ok_or(LayoutError::ArithmeticOverflow(operation))
}

fn checked_sub(left: i64, right: i64, operation: &'static str) -> Result<i64, LayoutError> {
    left.checked_sub(right)
        .ok_or(LayoutError::ArithmeticOverflow(operation))
}

fn doubled(value: Lu, operation: &'static str) -> Result<i64, LayoutError> {
    i64::from(value.raw())
        .checked_mul(2)
        .ok_or(LayoutError::ArithmeticOverflow(operation))
}

fn content_max(
    max: Option<Lu>,
    padding_total: i64,
    operation: &'static str,
) -> Result<Option<Lu>, LayoutError> {
    max.map(|max| checked_extent((i64::from(max.raw()) - padding_total).max(0), operation))
        .transpose()
}

fn checked_extent(value: i64, operation: &'static str) -> Result<Lu, LayoutError> {
    if value < 0 {
        return Err(LayoutError::ArithmeticOverflow(operation));
    }
    i32::try_from(value)
        .map(Lu::from_raw)
        .map_err(|_| LayoutError::ArithmeticOverflow(operation))
}

fn inner_extent(outer: Lu, padding_total: i64) -> Result<Lu, LayoutError> {
    checked_extent(
        (i64::from(outer.raw()) - padding_total).max(0),
        "inner content extent",
    )
}

fn clamp_extent(
    intrinsic: i64,
    min: Lu,
    max: Option<Lu>,
    operation: &'static str,
) -> Result<(Lu, bool), LayoutError> {
    if intrinsic < 0 {
        return Err(LayoutError::ArithmeticOverflow(operation));
    }
    let overflow = max.is_some_and(|max| intrinsic > i64::from(max.raw()));
    let mut clamped = intrinsic.max(i64::from(min.raw()));
    if let Some(max) = max {
        clamped = clamped.min(i64::from(max.raw()));
    }
    Ok((checked_extent(clamped, operation)?, overflow))
}

fn scroll_extent(
    intrinsic: Lu,
    min: Lu,
    max: Option<Lu>,
    operation: &'static str,
) -> Result<(Lu, bool), LayoutError> {
    clamp_extent(i64::from(intrinsic.raw()), min, max, operation)
}

fn scroll_main_extent(
    content: Lu,
    min: Lu,
    max: Option<Lu>,
    operation: &'static str,
) -> Result<(Lu, bool), LayoutError> {
    if let Some(max) = max {
        let overflow = content > max;
        Ok((max, overflow))
    } else {
        scroll_extent(content, min, None, operation)
    }
}

fn sum_main_extent(children: &[MeasuredNode], axis: Axis, gap: Lu) -> Result<i64, LayoutError> {
    let mut total = 0_i64;
    for child in children {
        total = total
            .checked_add(i64::from(main_extent(child.size, axis).raw()))
            .ok_or(LayoutError::ArithmeticOverflow("flow child main sum"))?;
    }
    if children.len() > 1 {
        let gap_count = i64::try_from(children.len() - 1)
            .map_err(|_| LayoutError::ArithmeticOverflow("flow gap count"))?;
        let gaps = i64::from(gap.raw())
            .checked_mul(gap_count)
            .ok_or(LayoutError::ArithmeticOverflow("flow total gaps"))?;
        total = total
            .checked_add(gaps)
            .ok_or(LayoutError::ArithmeticOverflow("flow content main extent"))?;
    }
    Ok(total)
}

fn main_extent(size: Size, axis: Axis) -> Lu {
    match axis {
        Axis::Vertical => size.height,
        Axis::Horizontal => size.width,
    }
}

fn cross_extent(size: Size, axis: Axis) -> Lu {
    match axis {
        Axis::Vertical => size.width,
        Axis::Horizontal => size.height,
    }
}

fn min_main(constraints: Constraints, axis: Axis) -> Lu {
    match axis {
        Axis::Vertical => constraints.min_height,
        Axis::Horizontal => constraints.min_width,
    }
}

fn max_main(constraints: Constraints, axis: Axis) -> Option<Lu> {
    match axis {
        Axis::Vertical => constraints.max_height,
        Axis::Horizontal => constraints.max_width,
    }
}

fn min_cross(constraints: Constraints, axis: Axis) -> Lu {
    match axis {
        Axis::Vertical => constraints.min_width,
        Axis::Horizontal => constraints.min_height,
    }
}

fn max_cross(constraints: Constraints, axis: Axis) -> Option<Lu> {
    match axis {
        Axis::Vertical => constraints.max_width,
        Axis::Horizontal => constraints.max_height,
    }
}

fn tighten_cross(constraints: &mut Constraints, axis: Axis, value: Lu) {
    match axis {
        Axis::Vertical => {
            constraints.min_width = value;
            constraints.max_width = Some(value);
        }
        Axis::Horizontal => {
            constraints.min_height = value;
            constraints.max_height = Some(value);
        }
    }
}

fn alignment_offset(free: i64, align: Align) -> i64 {
    match align {
        Align::Start | Align::Stretch => 0,
        Align::Center => free / 2,
        Align::End => free,
    }
}

fn inline_coordinate(
    frame_x: Lu,
    frame_width: Lu,
    padding: Lu,
    logical_offset: i64,
    child_width: Lu,
    direction: Direction,
) -> Result<Lu, LayoutError> {
    let x = match direction {
        Direction::Ltr => checked_add(
            checked_add(
                i64::from(frame_x.raw()),
                i64::from(padding.raw()),
                "inline content start",
            )?,
            logical_offset,
            "inline child x",
        )?,
        Direction::Rtl => checked_sub(
            checked_sub(
                checked_sub(
                    checked_add(
                        i64::from(frame_x.raw()),
                        i64::from(frame_width.raw()),
                        "inline content end",
                    )?,
                    i64::from(padding.raw()),
                    "inline content end",
                )?,
                logical_offset,
                "RTL inline child x",
            )?,
            i64::from(child_width.raw()),
            "RTL inline child x",
        )?,
    };
    checked_coordinate(x, "inline child x")
}

fn validate_text_result(
    node: &NodeId,
    result: TextResult,
    max_width: Option<Lu>,
) -> Result<(), LayoutError> {
    for (name, value) in [
        ("text width", result.width),
        ("text height", result.height),
        ("text baseline", result.baseline),
    ] {
        validate_non_negative(value, Some(node), name)?;
    }
    if result.baseline > result.height {
        return Err(LayoutError::InvalidTextResult {
            node: node.clone(),
            reason: "baseline exceeds measured height",
        });
    }
    if max_width.is_some_and(|max| result.width > max) {
        return Err(LayoutError::InvalidTextResult {
            node: node.clone(),
            reason: "width exceeds the request's maximum",
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests;
