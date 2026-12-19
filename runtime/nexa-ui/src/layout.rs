//! Pure, deterministic UI layout (Phase 09 9C).
//!
//! This module deliberately has no platform-layout dependency. Its public
//! text-measure interface is the boundary for 9E's embedded HarfBuzz table;
//! [`LatinTableMetrics`] is only a deterministic 9C stub and does not claim
//! production typography or complex-script support.

use std::fmt;

mod engine;
mod ir;

pub use engine::{
    ConstrainedLayoutOutput, LayoutOutput, layout, layout_committed,
    layout_committed_with_text_log, layout_under_constraints,
    layout_under_constraints_with_text_log, layout_with_text_log,
};
pub use ir::{
    Align, Axis, Constraints, Direction, LAYOUT_MODEL_VERSION, LayoutBox, LayoutElementKind,
    LayoutError, LayoutIr, LayoutMeasurements, LayoutNode, LayoutNodeKind, NodeId, NodeIdFrame,
    Rect, Size, Viewport,
};

/// Number of layout units in one dp. A layout unit is exactly 1/64 dp.
pub const LU_PER_DP: i32 = 64;

/// Stable identifier for the deterministic, Latin-only 9C test table.
pub const LATIN_TABLE_METRICS_ID: &str = "nexa-latin-stub/v1";

/// Fixed-point layout unit (LU), stored as a signed 32-bit integer.
///
/// The value is exact in 1/64 dp. Converting source `F32` sizes is the only
/// floating-point operation in the layout pipeline; all layout arithmetic is
/// integer arithmetic after that conversion.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Lu(i32);

impl Lu {
    /// Zero layout units.
    pub const ZERO: Self = Self(0);

    /// Constructs an LU value from its exact raw integer representation.
    #[must_use]
    pub const fn from_raw(raw: i32) -> Self {
        Self(raw)
    }

    /// Returns the exact raw integer representation in 1/64 dp.
    #[must_use]
    pub const fn raw(self) -> i32 {
        self.0
    }

    /// Converts a finite dp `f32` to LU, rounding half-way cases to even.
    ///
    /// Conversion first multiplies in binary32 by the exact power of two 64,
    /// then performs an explicitly specified nearest/ties-to-even rounding.
    /// NaN, infinities, and values whose rounded result is outside `i32` fail.
    pub fn from_dp(value: f32) -> Result<Self, UnitError> {
        if !value.is_finite() {
            return Err(UnitError::NonFinite);
        }
        let scaled = value * LU_PER_DP as f32;
        if !scaled.is_finite() {
            return Err(UnitError::Overflow);
        }

        // `scaled` is exactly representable as f64 because it originated as
        // an f32. Using f64 here only makes the rounding decision explicit;
        // it does not introduce another approximation.
        let scaled = f64::from(scaled);
        let floor = scaled.floor();
        let fraction = scaled - floor;
        let rounded = if fraction < 0.5 {
            floor
        } else if fraction > 0.5 {
            floor + 1.0
        } else if floor.rem_euclid(2.0) == 0.0 {
            floor
        } else {
            floor + 1.0
        };

        if rounded < f64::from(i32::MIN) || rounded > f64::from(i32::MAX) {
            return Err(UnitError::Overflow);
        }
        Ok(Self(rounded as i32))
    }

    /// Converts a non-negative dp size/property to LU.
    ///
    /// Negative source values are rejected even when they would round to zero.
    pub fn from_non_negative_dp(value: f32) -> Result<Self, UnitError> {
        if !value.is_finite() {
            return Err(UnitError::NonFinite);
        }
        if value < 0.0 {
            return Err(UnitError::Negative);
        }
        Self::from_dp(value)
    }

    /// Returns the exact dp value represented by this LU, as `f64`.
    #[must_use]
    pub fn to_dp(self) -> f64 {
        f64::from(self.0) / f64::from(LU_PER_DP)
    }
}

/// Error converting a source `f32` value into fixed-point layout units.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnitError {
    /// The source value was NaN or infinite.
    NonFinite,
    /// Scaling or the rounded value exceeded the signed 32-bit range.
    Overflow,
    /// A non-negative size/property was negative.
    Negative,
}

impl fmt::Display for UnitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NonFinite => f.write_str("layout value must be finite"),
            Self::Overflow => f.write_str("layout value does not fit in signed 32-bit LU"),
            Self::Negative => f.write_str("layout size/property must be non-negative"),
        }
    }
}

impl std::error::Error for UnitError {}

/// Identity of the immutable text-metrics table used by a layout pass.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct MetricsId(pub String);

impl MetricsId {
    /// Creates an identifier from a stable table/version name.
    #[must_use]
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    /// The canonical identifier for [`LatinTableMetrics`].
    #[must_use]
    pub fn latin_stub() -> Self {
        Self::new(LATIN_TABLE_METRICS_ID)
    }
}

/// Semantic text role from `ui::TextRole`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TextRole {
    /// Ordinary body text.
    Body,
    /// Heading text.
    Heading,
    /// Caption text.
    Caption,
}

/// Logical direction supplied to the text-measure interface.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TextDirection {
    /// Left-to-right inline direction.
    Ltr,
    /// Right-to-left inline direction.
    Rtl,
}

/// Complete, deterministic input to a [`TextMetrics`] provider.
#[derive(Clone, Copy, Debug)]
pub struct TextRequest<'a> {
    /// UTF-8 text to measure.
    pub utf8: &'a str,
    /// Role selected by the committed UI element.
    pub role: TextRole,
    /// Maximum inline width in LU, or `None` for an unbounded width.
    pub max_width: Option<Lu>,
    /// Logical direction for this text run.
    pub direction: TextDirection,
    /// Metrics table identifier recorded by the viewport/result.
    pub metrics: &'a MetricsId,
}

/// Intrinsic text measurement returned by a [`TextMetrics`] provider.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextResult {
    /// Measured inline extent in LU.
    pub width: Lu,
    /// Measured block extent in LU.
    pub height: Lu,
    /// Baseline from the top of the first line in LU.
    pub baseline: Lu,
    /// Number of output lines (`0` for the empty string).
    pub line_count: u32,
}

/// One text measurement performed by a layout pass, with the request that produced it.
///
/// This is the **measurement provenance** 9E requires: the renderer cannot reproduce
/// measured line breaks from a frame alone, because the inline constraint that produced
/// them is not recoverable from the measured width. The recorded request is fully owned,
/// so it can be re-shaped later without borrowing anything from the layout pass.
///
/// See `docs/ui/GRAPHICS_TYPOGRAPHY.md` §8.4 (OQ-TXT-01) and `LAYOUT_ENGINE.md` §8.6.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MeasuredText {
    /// Committed identity of the text-bearing element (or button label) measured.
    pub node: crate::layout::ir::NodeId,
    /// UTF-8 text that was measured, copied from the committed element.
    pub text: String,
    /// Role the element selected (button labels use [`TextRole::Body`]).
    pub role: TextRole,
    /// Inline maximum width used for this measurement, or `None` when unbounded.
    pub max_width: Option<Lu>,
    /// Logical direction used for this measurement.
    pub direction: TextDirection,
    /// The exact measurement the provider returned for this request.
    pub result: TextResult,
}

impl MeasuredText {
    /// Rebuilds the exact request this measurement was produced from.
    #[must_use]
    pub fn request<'a>(&'a self, metrics: &'a MetricsId) -> TextRequest<'a> {
        TextRequest {
            utf8: &self.text,
            role: self.role,
            max_width: self.max_width,
            direction: self.direction,
            metrics,
        }
    }
}

/// Ordered, owned log of the text measurements behind one layout result.
///
/// Entries appear in layout preorder, which is the committed order and the same order the
/// Layout IR and the render tree use. There is exactly one entry per text-bearing box in
/// the result (`Text`, and `Button`'s label), and the entry is the measurement the arranged
/// box was built from: entries are collected from the measured tree that produced the
/// output, so an entry can never describe a different shaping run than the frame. The
/// arranged frame is that measurement *clamped* into the box's constraints, so a clamped box
/// is smaller than its `result` (the overflow is reported by the measurement pass, not lost).
/// A pass that measures the same box more than once (a memoizing or re-measuring
/// implementation) still yields one entry per box; [`TextMeasureLog::measurement_calls`]
/// then exceeds [`TextMeasureLog::len`].
///
/// The log is additive provenance: it is **not** part of the serialized Layout IR schema and
/// does not change `model_version`, so no golden byte changes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextMeasureLog {
    metrics: MetricsId,
    measurement_calls: usize,
    entries: Vec<MeasuredText>,
}

impl TextMeasureLog {
    pub(crate) fn new(
        metrics: MetricsId,
        measurement_calls: usize,
        entries: Vec<MeasuredText>,
    ) -> Self {
        Self {
            metrics,
            measurement_calls,
            entries,
        }
    }

    /// Metrics identity every entry was measured under.
    #[must_use]
    pub fn metrics(&self) -> &MetricsId {
        &self.metrics
    }

    /// Number of provider calls the pass made, including repeat measurements.
    ///
    /// This can exceed [`TextMeasureLog::len`] when a `Stretch` child is measured twice.
    #[must_use]
    pub fn measurement_calls(&self) -> usize {
        self.measurement_calls
    }

    /// Entries in layout preorder.
    #[must_use]
    pub fn entries(&self) -> &[MeasuredText] {
        &self.entries
    }

    /// Entry for one committed identity, if that element performed a text measurement.
    #[must_use]
    pub fn get(&self, node: &crate::layout::ir::NodeId) -> Option<&MeasuredText> {
        self.entries.iter().find(|entry| &entry.node == node)
    }

    /// Number of text-bearing boxes measured.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether the pass measured no text at all.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// Deterministic text-measurement contract consumed by the pure layout core.
///
/// Implementations must be pure functions of [`TextRequest`] and must return
/// identical results for identical requests. Host text APIs are not valid
/// implementations for the geometry path. 9C ships a Latin-only stub; the
/// production shared shaper is owned by 9E.
pub trait TextMetrics: fmt::Debug {
    /// Stable identity of this table/version.
    fn metrics_id(&self) -> &MetricsId;

    /// Measures exactly one request without reading host state.
    fn measure_text(&self, request: TextRequest<'_>) -> Result<TextResult, TextMeasureError>;
}

/// Failure from a deterministic text-measurement provider.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TextMeasureError {
    /// The request names a different metrics table than this provider.
    MetricsIdMismatch {
        /// Identifier carried by the request.
        requested: MetricsId,
        /// Identifier implemented by this provider.
        provider: MetricsId,
    },
    /// The 9C Latin-only stub does not contain this non-ASCII character.
    UnsupportedCharacter(char),
    /// An ASCII control character other than tab/newline is unsupported.
    UnsupportedControl(char),
    /// A checked line/extent calculation exceeded its integer range.
    Overflow,
}

impl fmt::Display for TextMeasureError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MetricsIdMismatch {
                requested,
                provider,
            } => write!(
                f,
                "requested metrics `{}` but provider implements `{}`",
                requested.0, provider.0
            ),
            Self::UnsupportedCharacter(ch) => write!(
                f,
                "9C Latin-only text metrics do not support U+{:04X}",
                u32::from(*ch)
            ),
            Self::UnsupportedControl(ch) => write!(
                f,
                "9C Latin-only text metrics do not support ASCII control U+{:04X}",
                u32::from(*ch)
            ),
            Self::Overflow => f.write_str("text measurement exceeded its integer range"),
        }
    }
}

impl std::error::Error for TextMeasureError {}

/// Deterministic, ASCII-Latin-only table used by 9C tests and preview stubs.
///
/// This table intentionally is not a production font and has no claim of
/// typography or complex-script parity. It uses fixed role-specific advances,
/// fixed line metrics, and simple character wrapping. Its identifier is
/// `nexa-latin-stub/v1`.
#[derive(Clone, Debug)]
pub struct LatinTableMetrics {
    id: MetricsId,
}

impl Default for LatinTableMetrics {
    fn default() -> Self {
        Self::new()
    }
}

impl LatinTableMetrics {
    /// Creates the version-1 deterministic Latin-only table.
    #[must_use]
    pub fn new() -> Self {
        Self {
            id: MetricsId::latin_stub(),
        }
    }

    fn role_metrics(role: TextRole) -> (i64, i64) {
        match role {
            TextRole::Body => (16 * i64::from(LU_PER_DP), 12 * i64::from(LU_PER_DP)),
            TextRole::Heading => (24 * i64::from(LU_PER_DP), 18 * i64::from(LU_PER_DP)),
            TextRole::Caption => (14 * i64::from(LU_PER_DP), 10 * i64::from(LU_PER_DP)),
        }
    }

    fn glyph_advance(character: char, role: TextRole) -> i64 {
        let (narrow, regular, wide, space) = match role {
            TextRole::Body => (3 * 64, 6 * 64, 9 * 64, 4 * 64),
            TextRole::Heading => (4 * 64, 9 * 64, 12 * 64, 6 * 64),
            TextRole::Caption => (160, 5 * 64, 480, 3 * 64),
        };
        if character == ' ' {
            space
        } else if character == '\t' {
            4 * space
        } else if "ilI.,:;!|'`".contains(character) {
            narrow
        } else if "MW@%#".contains(character) {
            wide
        } else {
            regular
        }
    }
}

impl TextMetrics for LatinTableMetrics {
    fn metrics_id(&self) -> &MetricsId {
        &self.id
    }

    fn measure_text(&self, request: TextRequest<'_>) -> Result<TextResult, TextMeasureError> {
        if request.metrics != &self.id {
            return Err(TextMeasureError::MetricsIdMismatch {
                requested: request.metrics.clone(),
                provider: self.id.clone(),
            });
        }
        if request.utf8.is_empty() {
            return Ok(TextResult {
                width: Lu::ZERO,
                height: Lu::ZERO,
                baseline: Lu::ZERO,
                line_count: 0,
            });
        }
        if request.max_width.is_some_and(|width| width.raw() < 0) {
            return Err(TextMeasureError::Overflow);
        }

        let (line_height, baseline) = Self::role_metrics(request.role);
        let max_width = request.max_width.map(|width| i64::from(width.raw()));
        let mut line_width = 0_i64;
        let mut widest_line = 0_i64;
        let mut line_count = 1_u32;
        let mut line_has_glyph = false;

        for character in request.utf8.chars() {
            if character == '\n' {
                widest_line = widest_line.max(line_width);
                line_count = line_count
                    .checked_add(1)
                    .ok_or(TextMeasureError::Overflow)?;
                line_width = 0;
                line_has_glyph = false;
                continue;
            }
            if !character.is_ascii() {
                return Err(TextMeasureError::UnsupportedCharacter(character));
            }
            if character.is_ascii_control() && character != '\t' {
                return Err(TextMeasureError::UnsupportedControl(character));
            }

            let advance = Self::glyph_advance(character, request.role);
            if let Some(limit) = max_width
                && line_has_glyph
                && line_width
                    .checked_add(advance)
                    .ok_or(TextMeasureError::Overflow)?
                    > limit
            {
                widest_line = widest_line.max(line_width);
                line_count = line_count
                    .checked_add(1)
                    .ok_or(TextMeasureError::Overflow)?;
                line_width = 0;
            }

            let next = line_width
                .checked_add(advance)
                .ok_or(TextMeasureError::Overflow)?;
            line_width = if let Some(limit) = max_width {
                next.min(limit)
            } else {
                next
            };
            line_has_glyph = true;
            widest_line = widest_line.max(line_width);
        }

        let height = line_height
            .checked_mul(i64::from(line_count))
            .ok_or(TextMeasureError::Overflow)?;
        let width = i32::try_from(widest_line).map_err(|_| TextMeasureError::Overflow)?;
        let height = i32::try_from(height).map_err(|_| TextMeasureError::Overflow)?;
        let baseline = i32::try_from(baseline).map_err(|_| TextMeasureError::Overflow)?;
        Ok(TextResult {
            width: Lu::from_raw(width),
            height: Lu::from_raw(height),
            baseline: Lu::from_raw(baseline),
            line_count,
        })
    }
}

#[cfg(test)]
mod unit_tests {
    use super::*;

    fn request<'a>(
        text: &'a str,
        role: TextRole,
        max_width: Option<Lu>,
        direction: TextDirection,
        metrics: &'a MetricsId,
    ) -> TextRequest<'a> {
        TextRequest {
            utf8: text,
            role,
            max_width,
            direction,
            metrics,
        }
    }

    #[test]
    fn lu_conversion_rounds_half_to_even_and_preserves_exact_values() {
        assert_eq!(Lu::from_dp(0.0078125).unwrap(), Lu::from_raw(0));
        assert_eq!(Lu::from_dp(0.0234375).unwrap(), Lu::from_raw(2));
        assert_eq!(Lu::from_dp(0.0390625).unwrap(), Lu::from_raw(2));
        assert_eq!(Lu::from_dp(0.5).unwrap(), Lu::from_raw(32));
        assert_eq!(Lu::from_dp(4.0).unwrap(), Lu::from_raw(256));
        assert_eq!(Lu::from_raw(1536).to_dp(), 24.0);
    }

    #[test]
    fn lu_conversion_rejects_non_finite_negative_sizes_and_overflow() {
        assert_eq!(Lu::from_dp(f32::NAN), Err(UnitError::NonFinite));
        assert_eq!(Lu::from_dp(f32::INFINITY), Err(UnitError::NonFinite));
        assert_eq!(Lu::from_dp(f32::NEG_INFINITY), Err(UnitError::NonFinite));
        assert_eq!(
            Lu::from_non_negative_dp(-0.0078125),
            Err(UnitError::Negative)
        );
        assert_eq!(Lu::from_dp(f32::MAX), Err(UnitError::Overflow));
        assert_eq!(Lu::from_non_negative_dp(f32::MAX), Err(UnitError::Overflow));
    }

    #[test]
    fn latin_metrics_is_deterministic_for_identical_requests() {
        let metrics = LatinTableMetrics::new();
        let id = metrics.metrics_id().clone();
        let first = metrics
            .measure_text(request(
                "Nexa layout",
                TextRole::Body,
                None,
                TextDirection::Ltr,
                &id,
            ))
            .unwrap();
        let second = metrics
            .measure_text(request(
                "Nexa layout",
                TextRole::Body,
                None,
                TextDirection::Ltr,
                &id,
            ))
            .unwrap();
        assert_eq!(first, second);
        assert_eq!(first.line_count, 1);
        assert_eq!(first.height, Lu::from_raw(16 * 64));
        assert!(first.width.raw() > 0);
    }

    #[test]
    fn latin_metrics_handles_empty_text_and_zero_width_wrapping() {
        let metrics = LatinTableMetrics::new();
        let id = metrics.metrics_id().clone();
        let empty = metrics
            .measure_text(request("", TextRole::Body, None, TextDirection::Ltr, &id))
            .unwrap();
        assert_eq!(empty.width, Lu::ZERO);
        assert_eq!(empty.height, Lu::ZERO);
        assert_eq!(empty.baseline, Lu::ZERO);
        assert_eq!(empty.line_count, 0);

        let wrapped = metrics
            .measure_text(request(
                "abc",
                TextRole::Body,
                Some(Lu::ZERO),
                TextDirection::Rtl,
                &id,
            ))
            .unwrap();
        assert_eq!(wrapped.width, Lu::ZERO);
        assert_eq!(wrapped.line_count, 3);
        assert_eq!(wrapped.height, Lu::from_raw(3 * 16 * 64));
    }

    #[test]
    fn latin_metrics_wraps_and_supports_newlines_but_rejects_non_latin() {
        let metrics = LatinTableMetrics::new();
        let id = metrics.metrics_id().clone();
        let wrapped = metrics
            .measure_text(request(
                "abc",
                TextRole::Body,
                Some(Lu::from_raw(6 * 64)),
                TextDirection::Ltr,
                &id,
            ))
            .unwrap();
        assert_eq!(wrapped.line_count, 3);
        assert_eq!(wrapped.width, Lu::from_raw(6 * 64));

        let explicit_lines = metrics
            .measure_text(request(
                "a\nb",
                TextRole::Body,
                None,
                TextDirection::Ltr,
                &id,
            ))
            .unwrap();
        assert_eq!(explicit_lines.line_count, 2);
        assert_eq!(explicit_lines.height, Lu::from_raw(2 * 16 * 64));

        assert_eq!(
            metrics.measure_text(request("é", TextRole::Body, None, TextDirection::Ltr, &id)),
            Err(TextMeasureError::UnsupportedCharacter('é'))
        );
    }

    #[test]
    fn latin_metrics_checks_requested_table_id() {
        let metrics = LatinTableMetrics::new();
        let requested = MetricsId::new("other/v1");
        assert!(matches!(
            metrics.measure_text(request(
                "x",
                TextRole::Body,
                None,
                TextDirection::Ltr,
                &requested
            )),
            Err(TextMeasureError::MetricsIdMismatch { .. })
        ));
    }
}
