//! Stage ⑤: platform-renderer interface and exact integer device conversion
//! (`docs/ui/RENDERING_ARCHITECTURE.md` §§6.4, 7).
//!
//! Hybrid model (`ADR-0024`): shared structure in [`DisplayList`]; native
//! presentation leaves allowed at engine-computed frames via
//! [`Renderer::native_slot`]. A native leaf never determines geometry
//! (NFR-LAY-01/02, RND-R-11).

use std::fmt;

use crate::layout::{LU_PER_DP, Lu, NodeId, Rect};
use crate::render::display_list::DisplayList;
use crate::render::scene::NativeSlotKind;

/// Integer density ratio `num / den` (RA §6.4: no floating point in the
/// paint conversion path).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct DensityRatio {
    /// Numerator (e.g. `2` for 2× density).
    pub num: i64,
    /// Denominator (must be > 0; e.g. `1` for 2× density).
    pub den: i64,
}

impl DensityRatio {
    /// 1× baseline density (`1/1`).
    pub const ONE: Self = Self { num: 1, den: 1 };

    /// Creates a new density ratio; panics if `den <= 0`.
    #[must_use]
    pub const fn new(num: i64, den: i64) -> Self {
        assert!(den > 0, "density denominator must be positive");
        Self { num, den }
    }
}

/// Device-pixel rectangle produced by [`frame_to_px`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct DeviceRect {
    /// Left edge in device pixels.
    pub x: i64,
    /// Top edge in device pixels.
    pub y: i64,
    /// Non-negative width in device pixels.
    pub width: i64,
    /// Non-negative height in device pixels.
    pub height: i64,
}

/// Exact integer conversion from LU to device pixels (RA §6.4):
/// `floor(lu * density_num / (64 * density_den))`.
#[must_use]
pub fn lu_to_px(lu: Lu, density: DensityRatio) -> i64 {
    let numer = i64::from(lu.raw()) * density.num;
    let denom = i64::from(LU_PER_DP) * density.den;
    numer.div_euclid(denom)
}

/// Exact integer inverse conversion from device pixels to LU (RA §8.2):
/// `floor(px * 64 * density_den / density_num)`.
#[must_use]
pub fn px_to_lu(px: i64, density: DensityRatio) -> Lu {
    if density.num <= 0 {
        return Lu::ZERO;
    }
    let numer = px * i64::from(LU_PER_DP) * density.den;
    let raw = numer.div_euclid(density.num);
    Lu::from_raw(raw.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32)
}

/// Converts an LU frame to device pixels per edge (RA §6.4): adjacent boxes
/// share exact edges and cannot drift apart.
#[must_use]
pub fn frame_to_px(frame: Rect, density: DensityRatio) -> DeviceRect {
    let x0 = lu_to_px(frame.x, density);
    let y0 = lu_to_px(frame.y, density);
    let x1 = lu_to_px(
        Lu::from_raw(frame.x.raw().saturating_add(frame.width.raw())),
        density,
    );
    let y1 = lu_to_px(
        Lu::from_raw(frame.y.raw().saturating_add(frame.height.raw())),
        density,
    );
    DeviceRect {
        x: x0,
        y: y0,
        width: (x1 - x0).max(0),
        height: (y1 - y0).max(0),
    }
}

/// Renderer capability flags queried once before framing (RA §7.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Capabilities {
    /// Supports `DrawText` glyph runs.
    pub draw_text: bool,
    /// Supports `PushClip` / `PopClip`.
    pub clip: bool,
    /// Supports `PresentNativeLeaf`.
    pub native_slots: bool,
    /// Supports `FocusIndicator`.
    pub focus_indicator: bool,
}

impl Default for Capabilities {
    fn default() -> Self {
        Self {
            draw_text: true,
            clip: true,
            native_slots: true,
            focus_indicator: true,
        }
    }
}

/// Explicit failure returned by a [`Renderer`] (RA §7.1, §12, RND-R-10).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RenderError {
    /// Renderer lacks a capability required by the display list.
    MissingCapability(&'static str),
    /// Native leaf host refused the engine-computed frame (must never resize).
    NativeFrameRejected {
        /// Node identity.
        node: NodeId,
        /// Reason for rejection.
        reason: String,
    },
    /// Display list `metrics_id` does not match the renderer's text port.
    MetricsIdMismatch {
        /// `metrics_id` carried by the display list.
        expected: String,
        /// `metrics_id` supported by the renderer.
        actual: String,
    },
}

impl fmt::Display for RenderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingCapability(cap) => write!(f, "renderer missing capability: {cap}"),
            Self::NativeFrameRejected { node, reason } => {
                write!(f, "native leaf frame rejected at {node:?}: {reason}")
            }
            Self::MetricsIdMismatch { expected, actual } => {
                write!(
                    f,
                    "metrics_id mismatch: expected `{expected}`, got `{actual}`"
                )
            }
        }
    }
}

impl std::error::Error for RenderError {}

/// Platform-renderer contract (RA §7.1).
///
/// Implementations consume [`DisplayList`] commands in order, MUST NOT
/// compute geometry or call layout, and MUST reject native frames they cannot
/// honour rather than resizing them (RND-R-11).
pub trait Renderer {
    /// Queries supported capabilities once.
    fn capabilities(&self) -> Capabilities;

    /// Opens a frame with device density and optional focus identity.
    fn begin_frame(
        &mut self,
        density: DensityRatio,
        focus: Option<&NodeId>,
    ) -> Result<(), RenderError>;

    /// Consumes display-list commands in canonical order.
    fn paint(&mut self, list: &DisplayList) -> Result<(), RenderError>;

    /// Presents the completed frame.
    fn present(&mut self) -> Result<(), RenderError>;

    /// Places a native leaf at an engine-computed LU frame.
    fn native_slot(
        &mut self,
        node: &NodeId,
        kind: NativeSlotKind,
        rect: Rect,
    ) -> Result<(), RenderError>;
}
