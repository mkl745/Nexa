//! Layout input/output schema and committed-node adapter.

use super::{Lu, MetricsId, TextDirection, TextMeasureError, TextRole, UnitError};
use crate::{Context, Node, PropValue};
use std::collections::BTreeMap;
use std::fmt;
use std::fmt::Write as _;

/// Version of the canonical 9C Layout IR data model.
pub const LAYOUT_MODEL_VERSION: u32 = 1;

/// Main/cross flow axis or a scroll axis.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Axis {
    /// Vertical/block axis.
    Vertical,
    /// Horizontal/inline axis.
    Horizontal,
}

/// Cross-axis alignment used by `Column` and `Row`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Align {
    /// Align to logical start (or top for a `Row`).
    Start,
    /// Centre; any odd LU remainder falls at the end.
    Center,
    /// Align to the end edge.
    End,
    /// Measure at the final content cross extent.
    Stretch,
}

/// Logical inline direction for the root viewport.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Direction {
    /// Left-to-right.
    Ltr,
    /// Right-to-left.
    Rtl,
}

impl Direction {
    /// Lower-case schema spelling.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Ltr => "ltr",
            Self::Rtl => "rtl",
        }
    }

    pub(crate) const fn as_text_direction(self) -> TextDirection {
        match self {
            Self::Ltr => TextDirection::Ltr,
            Self::Rtl => TextDirection::Rtl,
        }
    }
}

/// Stable committed element identity encoded as its complete `(slot, key)` path.
///
/// `SyntheticRoot` is reserved for the implicit zero-gap root Column used for
/// zero or multiple root nodes. Ordinary identities are constructed from a
/// committed [`Context`] path, not from traversal order.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NodeId {
    identity: NodeIdentity,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum NodeIdentity {
    Committed(Vec<NodeIdFrame>),
    SyntheticRoot,
}

/// One `(slot, key)` component of a committed element identity.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NodeIdFrame {
    /// Compile-time element slot.
    pub slot: u64,
    /// Raw stable key value.
    pub key: u64,
}

impl NodeId {
    /// Builds an identity from a committed runtime context.
    #[must_use]
    pub fn from_context(context: &Context) -> Self {
        Self::from_path(context.path().iter().map(|(slot, key)| NodeIdFrame {
            slot: *slot,
            key: key.raw(),
        }))
    }

    /// Builds an identity from its full stable path.
    #[must_use]
    pub fn from_path(frames: impl IntoIterator<Item = NodeIdFrame>) -> Self {
        Self {
            identity: NodeIdentity::Committed(frames.into_iter().collect()),
        }
    }

    /// Returns the reserved identity for an implicit root Column.
    #[must_use]
    pub fn synthetic_root() -> Self {
        Self {
            identity: NodeIdentity::SyntheticRoot,
        }
    }

    /// Returns the committed path, or `None` for the synthetic root.
    #[must_use]
    pub fn path(&self) -> Option<&[NodeIdFrame]> {
        match &self.identity {
            NodeIdentity::Committed(path) => Some(path),
            NodeIdentity::SyntheticRoot => None,
        }
    }

    /// True for the implicit root Column identity.
    #[must_use]
    pub fn is_synthetic_root(&self) -> bool {
        matches!(self.identity, NodeIdentity::SyntheticRoot)
    }
}

impl fmt::Display for NodeId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.identity {
            NodeIdentity::SyntheticRoot => f.write_str("synthetic:root"),
            NodeIdentity::Committed(frames) if frames.is_empty() => f.write_str("context:root"),
            NodeIdentity::Committed(frames) => {
                f.write_str("context:")?;
                for (index, frame) in frames.iter().enumerate() {
                    if index > 0 {
                        f.write_str("/")?;
                    }
                    write!(f, "{}@{}", frame.slot, frame.key)?;
                }
                Ok(())
            }
        }
    }
}

/// Non-negative width and height in LU.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Size {
    /// Width in 1/64 dp.
    pub width: Lu,
    /// Height in 1/64 dp.
    pub height: Lu,
}

impl Size {
    /// Constructs a size from raw LU values. The layout entry point validates
    /// that both dimensions are non-negative.
    #[must_use]
    pub const fn new(width: Lu, height: Lu) -> Self {
        Self { width, height }
    }

    /// The zero size.
    #[must_use]
    pub const fn zero() -> Self {
        Self::new(Lu::ZERO, Lu::ZERO)
    }
}

/// Absolute rectangle in LU. Width and height are non-negative; `x` and `y`
/// may be negative for scrolled content.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rect {
    /// Absolute x coordinate in LU.
    pub x: Lu,
    /// Absolute y coordinate in LU.
    pub y: Lu,
    /// Width in LU.
    pub width: Lu,
    /// Height in LU.
    pub height: Lu,
}

impl Rect {
    /// Constructs and validates a rectangle, including its right/bottom edge.
    pub fn new(x: Lu, y: Lu, width: Lu, height: Lu) -> Result<Self, LayoutError> {
        let rect = Self {
            x,
            y,
            width,
            height,
        };
        validate_rect(rect)?;
        Ok(rect)
    }

    /// Right edge, checked to fit in signed 32-bit LU.
    pub fn right(self) -> Result<Lu, LayoutError> {
        checked_coordinate(
            i64::from(self.x.raw()) + i64::from(self.width.raw()),
            "rectangle right edge",
        )
    }

    /// Bottom edge, checked to fit in signed 32-bit LU.
    pub fn bottom(self) -> Result<Lu, LayoutError> {
        checked_coordinate(
            i64::from(self.y.raw()) + i64::from(self.height.raw()),
            "rectangle bottom edge",
        )
    }
}

/// Minimum/maximum size constraints; `None` maximum means unbounded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Constraints {
    /// Minimum width.
    pub min_width: Lu,
    /// Maximum width, if bounded.
    pub max_width: Option<Lu>,
    /// Minimum height.
    pub min_height: Lu,
    /// Maximum height, if bounded.
    pub max_height: Option<Lu>,
}

impl Constraints {
    /// Fully unbounded constraints with zero minimums.
    #[must_use]
    pub const fn unbounded() -> Self {
        Self {
            min_width: Lu::ZERO,
            max_width: None,
            min_height: Lu::ZERO,
            max_height: None,
        }
    }

    /// Tight constraints for an exact size.
    #[must_use]
    pub const fn tight(size: Size) -> Self {
        Self {
            min_width: size.width,
            max_width: Some(size.width),
            min_height: size.height,
            max_height: Some(size.height),
        }
    }
}

/// Root viewport and its text metrics identity.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Viewport {
    /// Width in LU.
    pub width: Lu,
    /// Height in LU.
    pub height: Lu,
    /// Logical direction.
    pub direction: Direction,
    /// Text metrics table used by this pass.
    pub metrics: MetricsId,
}

impl Viewport {
    /// Creates a viewport; layout validates non-negative dimensions and the
    /// metrics ID against the selected [`TextMetrics`] provider.
    #[must_use]
    pub fn new(width: Lu, height: Lu, direction: Direction, metrics: MetricsId) -> Self {
        Self {
            width,
            height,
            direction,
            metrics,
        }
    }
}

/// Supported element kind in an emitted Layout IR box. `Fragment` is omitted.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LayoutElementKind {
    /// Vertical flow.
    Column,
    /// Horizontal flow.
    Row,
    /// Overlay container.
    Stack,
    /// Clipping scroll viewport.
    Scroll,
    /// Fixed or unresolved spacer.
    Spacer,
    /// Text leaf.
    Text,
    /// Button leaf.
    Button,
    /// Text-field leaf.
    TextField,
    /// Image leaf.
    Image,
}

impl LayoutElementKind {
    /// Canonical schema spelling.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Column => "Column",
            Self::Row => "Row",
            Self::Stack => "Stack",
            Self::Scroll => "Scroll",
            Self::Spacer => "Spacer",
            Self::Text => "Text",
            Self::Button => "Button",
            Self::TextField => "TextField",
            Self::Image => "Image",
        }
    }
}

/// Typed input element and its 9C geometry-relevant properties.
#[derive(Clone, Debug, PartialEq)]
pub enum LayoutNodeKind {
    /// Vertical flow with optional source gap/padding already converted to LU.
    Column {
        /// Gap between flattened children.
        gap: Lu,
        /// Uniform padding.
        padding: Lu,
        /// Cross-axis alignment (absent source prop resolves to `Start`).
        align: Align,
    },
    /// Horizontal flow with optional source gap/padding already converted to LU.
    Row {
        /// Gap between flattened children.
        gap: Lu,
        /// Uniform padding.
        padding: Lu,
        /// Cross-axis alignment (absent source prop resolves to `Start`).
        align: Align,
    },
    /// Overlay container.
    Stack {
        /// Uniform padding.
        padding: Lu,
    },
    /// Clipping viewport; an absent axis stays unresolved per OQ-LAY-06.
    Scroll {
        /// Scroll axis.
        axis: Option<Axis>,
    },
    /// Extent along the parent flow's main axis. `None` remains unresolved.
    Spacer {
        /// Fixed extent, if specified.
        size: Option<Lu>,
    },
    /// Text content. Missing role is passed as Body only by the 9C stub path.
    Text {
        /// Display text copied into the committed node.
        text: String,
        /// Optional language-level role.
        role: Option<TextRole>,
    },
    /// Button label, measured with the text interface as Body.
    Button {
        /// Label copied into the committed node.
        label: String,
    },
    /// Intrinsic size is supplied as an explicit layout measurement (OQ-LAY-08).
    TextField,
    /// Intrinsic size is supplied as an explicit asset measurement.
    Image {
        /// Asset reference.
        source: String,
    },
    /// Transparent wrapper; never emitted as a box.
    Fragment,
}

impl LayoutNodeKind {
    pub(crate) const fn element_kind(&self) -> Option<LayoutElementKind> {
        Some(match self {
            Self::Column { .. } => LayoutElementKind::Column,
            Self::Row { .. } => LayoutElementKind::Row,
            Self::Stack { .. } => LayoutElementKind::Stack,
            Self::Scroll { .. } => LayoutElementKind::Scroll,
            Self::Spacer { .. } => LayoutElementKind::Spacer,
            Self::Text { .. } => LayoutElementKind::Text,
            Self::Button { .. } => LayoutElementKind::Button,
            Self::TextField => LayoutElementKind::TextField,
            Self::Image { .. } => LayoutElementKind::Image,
            Self::Fragment => return None,
        })
    }
}

/// One node of the committed layout input tree.
#[derive(Clone, Debug, PartialEq)]
pub struct LayoutNode {
    /// Stable committed identity.
    pub id: NodeId,
    /// Typed primitive and geometry properties.
    pub kind: LayoutNodeKind,
    /// Ordered committed children.
    pub children: Vec<LayoutNode>,
}

impl LayoutNode {
    /// Creates a typed node.
    #[must_use]
    pub fn new(id: NodeId, kind: LayoutNodeKind, children: Vec<Self>) -> Self {
        Self { id, kind, children }
    }

    /// Converts a committed runtime node, rejecting malformed geometry props.
    pub fn from_committed(node: &Node) -> Result<Self, LayoutError> {
        Self::try_from(node)
    }
}

impl TryFrom<&Node> for LayoutNode {
    type Error = LayoutError;

    fn try_from(node: &Node) -> Result<Self, Self::Error> {
        let id = NodeId::from_context(&node.ctx);
        let kind = match node.kind.as_str() {
            "Column" | "Row" => {
                let gap = optional_size_prop(node, &id, "gap", Lu::ZERO)?;
                let padding = optional_size_prop(node, &id, "padding", Lu::ZERO)?;
                let align = optional_align_prop(node, &id)?.unwrap_or(Align::Start);
                if node.kind == "Column" {
                    LayoutNodeKind::Column {
                        gap,
                        padding,
                        align,
                    }
                } else {
                    LayoutNodeKind::Row {
                        gap,
                        padding,
                        align,
                    }
                }
            }
            "Stack" => LayoutNodeKind::Stack {
                padding: optional_size_prop(node, &id, "padding", Lu::ZERO)?,
            },
            "Scroll" => LayoutNodeKind::Scroll {
                axis: optional_axis_prop(node, &id)?,
            },
            "Spacer" => LayoutNodeKind::Spacer {
                size: optional_size_prop(node, &id, "size", Lu::ZERO).and_then(|size| {
                    match find_prop(node, &id, "size")? {
                        None | Some(PropValue::None) => Ok(None),
                        _ => Ok(Some(size)),
                    }
                })?,
            },
            "Text" => LayoutNodeKind::Text {
                text: required_str_prop(node, &id, "text")?,
                role: optional_text_role_prop(node, &id)?,
            },
            "Button" => LayoutNodeKind::Button {
                label: required_str_prop(node, &id, "label")?,
            },
            "TextField" => {
                match find_prop(node, &id, "value")? {
                    Some(PropValue::State(_)) | Some(PropValue::Str(_)) => {}
                    _ => {
                        return Err(LayoutError::InvalidProperty {
                            node: id,
                            name: "value".to_string(),
                            expected: "State<String> or a committed string value",
                        });
                    }
                }
                LayoutNodeKind::TextField
            }
            "Image" => LayoutNodeKind::Image {
                source: required_str_prop(node, &id, "source")?,
            },
            "Fragment" => LayoutNodeKind::Fragment,
            other => return Err(LayoutError::UnsupportedElement(other.to_string())),
        };
        let children = node
            .children
            .iter()
            .map(Self::try_from)
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Self { id, kind, children })
    }
}

/// Additional pure layout inputs that are not stored as primitive props.
///
/// TextField/Image intrinsic sizes and Scroll offsets are explicit inputs; the
/// layout engine does not inspect state, assets, clocks, or platform APIs.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LayoutMeasurements {
    intrinsic_sizes: BTreeMap<NodeId, Size>,
    scroll_offsets: BTreeMap<NodeId, Lu>,
}

impl LayoutMeasurements {
    /// Supplies an intrinsic size for a TextField or Image node.
    pub fn set_intrinsic_size(&mut self, node: NodeId, size: Size) -> Result<(), LayoutError> {
        validate_size(size, Some(&node))?;
        self.intrinsic_sizes.insert(node, size);
        Ok(())
    }

    /// Supplies the non-negative logical scroll offset for a Scroll node.
    /// A negative value is rejected when the layout pass consumes this input.
    pub fn set_scroll_offset(&mut self, node: NodeId, offset: Lu) {
        self.scroll_offsets.insert(node, offset);
    }

    /// Returns a supplied intrinsic size, if present.
    #[must_use]
    pub fn intrinsic_size(&self, node: &NodeId) -> Option<Size> {
        self.intrinsic_sizes.get(node).copied()
    }

    /// Returns a supplied scroll offset, if present.
    #[must_use]
    pub fn scroll_offset(&self, node: &NodeId) -> Option<Lu> {
        self.scroll_offsets.get(node).copied()
    }
}

/// One measured output box in the canonical Layout IR tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LayoutBox {
    /// Committed element identity.
    pub node: NodeId,
    /// Primitive kind; Fragment is never emitted.
    pub kind: LayoutElementKind,
    /// Absolute border frame in LU.
    pub frame: Rect,
    /// Scroll viewport clip, otherwise `None`.
    pub clip: Option<Rect>,
    /// True when this box's measured content exceeded a bounded maximum.
    pub overflow: bool,
    /// Ordered committed child boxes, with Fragment flattened.
    pub children: Vec<LayoutBox>,
}

/// Canonical versioned 9C Layout IR result.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LayoutIr {
    /// Layout data-model version.
    pub model_version: u32,
    /// Root viewport, including direction and metrics identity.
    pub viewport: Viewport,
    /// Metrics table identity used for all text requests.
    pub metrics: MetricsId,
    /// Absolute root box.
    pub root: LayoutBox,
}

impl LayoutIr {
    /// Serializes the schema to canonical UTF-8 JSON with stable field order.
    /// LU values are emitted as exact raw integers; children retain committed
    /// order. This serializer is part of the 9C producer contract.
    #[must_use]
    pub fn to_json(&self) -> String {
        let mut out = String::new();
        let _ = write!(
            out,
            "{{\"model_version\":{},\"viewport\":{{\"width\":{},\"height\":{},\"dir\":",
            self.model_version,
            self.viewport.width.raw(),
            self.viewport.height.raw()
        );
        write_json_string(&mut out, self.viewport.direction.as_str());
        out.push_str(",\"metrics\":");
        write_json_string(&mut out, &self.viewport.metrics.0);
        out.push_str("},\"metrics\":");
        write_json_string(&mut out, &self.metrics.0);
        out.push_str(",\"root\":");
        write_box(&mut out, &self.root);
        out.push('}');
        out
    }
}

/// Errors returned by fixed-point conversion, input adaptation, or layout.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LayoutError {
    /// A source property failed fixed-point conversion.
    UnitConversion {
        /// Affected node identity.
        node: NodeId,
        /// Property name.
        property: &'static str,
        /// Conversion failure.
        source: UnitError,
    },
    /// A viewport, constraint, offset, property, or supplied size was negative.
    NegativeDimension {
        /// Affected node, when applicable.
        node: Option<NodeId>,
        /// Size/property name.
        property: &'static str,
        /// Invalid fixed-point value.
        value: Lu,
    },
    /// A min/max pair is invalid.
    InvalidConstraint {
        /// Axis whose bound is invalid.
        axis: Axis,
        /// Minimum extent.
        min: Lu,
        /// Optional maximum extent.
        max: Option<Lu>,
    },
    /// A checked sum, product, coordinate, or conversion exceeded `i32`/`i64`.
    ArithmeticOverflow(&'static str),
    /// Unknown committed element spelling.
    UnsupportedElement(String),
    /// Missing or mistyped committed prop.
    InvalidProperty {
        /// Affected node identity.
        node: NodeId,
        /// Property name.
        name: String,
        /// Expected shape.
        expected: &'static str,
    },
    /// Same named property appeared more than once.
    DuplicateProperty {
        /// Affected node identity.
        node: NodeId,
        /// Duplicate property name.
        name: String,
    },
    /// A leaf element unexpectedly has children.
    UnexpectedChildren {
        /// Affected node identity.
        node: NodeId,
        /// Leaf kind.
        kind: LayoutElementKind,
    },
    /// Two emitted nodes share the same committed identity.
    DuplicateNodeId(NodeId),
    /// A committed node attempted to use the reserved synthetic-root identity.
    ReservedNodeId(NodeId),
    /// A behavior remains open in the normative design.
    UnresolvedOpenQuestion {
        /// Affected node identity.
        node: NodeId,
        /// Open-question identifier.
        question: &'static str,
    },
    /// TextField or Image lacks its explicit intrinsic-size input.
    MissingIntrinsicMeasurement {
        /// Affected node identity.
        node: NodeId,
        /// Affected leaf kind.
        kind: LayoutElementKind,
    },
    /// Scroll node lacks an explicit offset input.
    MissingScrollOffset(NodeId),
    /// Scroll has more than one flattened child; the model specifies one child.
    ScrollNeedsSingleChild {
        /// Affected Scroll identity.
        node: NodeId,
        /// Number of flattened children.
        count: usize,
    },
    /// Nonzero Spacer has no flow main axis (for example, a Stack child).
    SpacerRequiresFlowParent(NodeId),
    /// Viewport and provider identify different metrics tables.
    MetricsIdMismatch {
        /// Viewport/request metrics identity.
        viewport: MetricsId,
        /// Provider metrics identity.
        provider: MetricsId,
    },
    /// Text provider failed for the named node.
    TextMeasure {
        /// Affected text node.
        node: NodeId,
        /// Provider error.
        source: TextMeasureError,
    },
    /// Text provider returned a value outside its contract.
    InvalidTextResult {
        /// Affected text node.
        node: NodeId,
        /// Violated result condition.
        reason: &'static str,
    },
    /// A fragment was passed to a function that requires a box.
    UnflattenedFragment(NodeId),
}

impl fmt::Display for LayoutError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnitConversion {
                node,
                property,
                source,
            } => write!(f, "invalid `{property}` on {node}: {source}"),
            Self::NegativeDimension {
                node,
                property,
                value,
            } => match node {
                Some(node) => write!(f, "negative {property} {} on {node}", value.raw()),
                None => write!(f, "negative {property} {}", value.raw()),
            },
            Self::InvalidConstraint { axis, min, max } => {
                write!(
                    f,
                    "invalid {axis:?} constraint: min {} > max {max:?}",
                    min.raw()
                )
            }
            Self::ArithmeticOverflow(operation) => {
                write!(f, "layout arithmetic overflow while computing {operation}")
            }
            Self::UnsupportedElement(name) => write!(f, "unsupported layout element `{name}`"),
            Self::InvalidProperty {
                node,
                name,
                expected,
            } => write!(f, "invalid `{name}` on {node}: expected {expected}"),
            Self::DuplicateProperty { node, name } => {
                write!(f, "duplicate `{name}` property on {node}")
            }
            Self::UnexpectedChildren { node, kind } => {
                write!(f, "leaf {kind:?} at {node} cannot have children")
            }
            Self::DuplicateNodeId(node) => write!(f, "duplicate layout NodeId {node}"),
            Self::ReservedNodeId(node) => {
                write!(
                    f,
                    "committed node uses reserved synthetic-root NodeId {node}"
                )
            }
            Self::UnresolvedOpenQuestion { node, question } => {
                write!(f, "layout behavior {question} is unresolved for {node}")
            }
            Self::MissingIntrinsicMeasurement { node, kind } => {
                write!(f, "missing intrinsic size for {kind:?} node {node}")
            }
            Self::MissingScrollOffset(node) => write!(f, "missing Scroll offset for {node}"),
            Self::ScrollNeedsSingleChild { node, count } => {
                write!(
                    f,
                    "Scroll {node} requires one flattened child, found {count}"
                )
            }
            Self::SpacerRequiresFlowParent(node) => {
                write!(f, "nonzero Spacer {node} requires a flow main axis")
            }
            Self::MetricsIdMismatch { viewport, provider } => write!(
                f,
                "viewport metrics `{}` differ from provider `{}`",
                viewport.0, provider.0
            ),
            Self::TextMeasure { node, source } => {
                write!(f, "text measure failed for {node}: {source}")
            }
            Self::InvalidTextResult { node, reason } => {
                write!(f, "invalid text measurement for {node}: {reason}")
            }
            Self::UnflattenedFragment(node) => {
                write!(f, "transparent Fragment {node} reached box measurement")
            }
        }
    }
}

impl std::error::Error for LayoutError {}

fn find_prop<'a>(
    node: &'a Node,
    id: &NodeId,
    name: &str,
) -> Result<Option<&'a PropValue>, LayoutError> {
    let mut found = None;
    for (prop_name, value) in &node.props {
        if prop_name == name {
            if found.is_some() {
                return Err(LayoutError::DuplicateProperty {
                    node: id.clone(),
                    name: name.to_string(),
                });
            }
            found = Some(value);
        }
    }
    Ok(found)
}

fn optional_size_prop(
    node: &Node,
    id: &NodeId,
    name: &'static str,
    default: Lu,
) -> Result<Lu, LayoutError> {
    match find_prop(node, id, name)? {
        None | Some(PropValue::None) => Ok(default),
        Some(PropValue::F32(value)) => {
            Lu::from_non_negative_dp(*value).map_err(|source| LayoutError::UnitConversion {
                node: id.clone(),
                property: name,
                source,
            })
        }
        _ => Err(LayoutError::InvalidProperty {
            node: id.clone(),
            name: name.to_string(),
            expected: "Option<F32>",
        }),
    }
}

fn enum_tag(node: &Node, id: &NodeId, name: &'static str) -> Result<Option<u64>, LayoutError> {
    match find_prop(node, id, name)? {
        None | Some(PropValue::None) => Ok(None),
        Some(PropValue::U32(tag)) => Ok(Some(u64::from(*tag))),
        Some(PropValue::U64(tag)) => Ok(Some(*tag)),
        _ => Err(LayoutError::InvalidProperty {
            node: id.clone(),
            name: name.to_string(),
            expected: "an enum tag or None",
        }),
    }
}

fn optional_align_prop(node: &Node, id: &NodeId) -> Result<Option<Align>, LayoutError> {
    enum_tag(node, id, "align")?
        .map(|tag| match tag {
            0 => Ok(Align::Start),
            1 => Ok(Align::Center),
            2 => Ok(Align::End),
            3 => Ok(Align::Stretch),
            _ => Err(LayoutError::InvalidProperty {
                node: id.clone(),
                name: "align".to_string(),
                expected: "Align::{Start,Center,End,Stretch}",
            }),
        })
        .transpose()
}

fn optional_axis_prop(node: &Node, id: &NodeId) -> Result<Option<Axis>, LayoutError> {
    enum_tag(node, id, "axis")?
        .map(|tag| match tag {
            0 => Ok(Axis::Vertical),
            1 => Ok(Axis::Horizontal),
            _ => Err(LayoutError::InvalidProperty {
                node: id.clone(),
                name: "axis".to_string(),
                expected: "Axis::{Vertical,Horizontal}",
            }),
        })
        .transpose()
}

fn optional_text_role_prop(node: &Node, id: &NodeId) -> Result<Option<TextRole>, LayoutError> {
    enum_tag(node, id, "role")?
        .map(|tag| match tag {
            0 => Ok(TextRole::Body),
            1 => Ok(TextRole::Heading),
            2 => Ok(TextRole::Caption),
            _ => Err(LayoutError::InvalidProperty {
                node: id.clone(),
                name: "role".to_string(),
                expected: "TextRole::{Body,Heading,Caption}",
            }),
        })
        .transpose()
}

fn required_str_prop(node: &Node, id: &NodeId, name: &'static str) -> Result<String, LayoutError> {
    match find_prop(node, id, name)? {
        Some(PropValue::Str(value)) => Ok(value.clone()),
        _ => Err(LayoutError::InvalidProperty {
            node: id.clone(),
            name: name.to_string(),
            expected: "a string",
        }),
    }
}

fn validate_size(size: Size, node: Option<&NodeId>) -> Result<(), LayoutError> {
    for (property, value) in [("width", size.width), ("height", size.height)] {
        if value.raw() < 0 {
            return Err(LayoutError::NegativeDimension {
                node: node.cloned(),
                property,
                value,
            });
        }
    }
    Ok(())
}

fn validate_rect(rect: Rect) -> Result<(), LayoutError> {
    validate_size(Size::new(rect.width, rect.height), None)?;
    let _ = rect.right()?;
    let _ = rect.bottom()?;
    Ok(())
}

pub(crate) fn checked_coordinate(value: i64, operation: &'static str) -> Result<Lu, LayoutError> {
    i32::try_from(value)
        .map(Lu::from_raw)
        .map_err(|_| LayoutError::ArithmeticOverflow(operation))
}

fn write_box(out: &mut String, node: &LayoutBox) {
    out.push_str("{\"node\":");
    write_json_string(out, &node.node.to_string());
    out.push_str(",\"kind\":");
    write_json_string(out, node.kind.as_str());
    out.push_str(",\"frame\":");
    write_rect(out, node.frame);
    out.push_str(",\"clip\":");
    if let Some(clip) = node.clip {
        write_rect(out, clip);
    } else {
        out.push_str("null");
    }
    let _ = write!(out, ",\"overflow\":{},\"children\":[", node.overflow);
    for (index, child) in node.children.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        write_box(out, child);
    }
    out.push_str("]}");
}

fn write_rect(out: &mut String, rect: Rect) {
    let _ = write!(
        out,
        "{{\"x\":{},\"y\":{},\"w\":{},\"h\":{}}}",
        rect.x.raw(),
        rect.y.raw(),
        rect.width.raw(),
        rect.height.raw()
    );
}

pub(crate) fn write_json_string(out: &mut String, value: &str) {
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

#[cfg(test)]
mod tests;
