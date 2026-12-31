//! The production text pipeline: itemisation, bidi, shaping, wrapping, and
//! measurement for the 9C `TextMetrics` interface
//! (`docs/ui/GRAPHICS_TYPOGRAPHY.md` §§3–11).
//!
//! One shaping pass serves geometry and drawing (TXT-INV-5): [`TextPipeline::shape`]
//! produces the [`ShapedText`] the 9D display list draws, and
//! [`TextMetrics::measure_text`] is its [`ShapedText::to_text_result`] projection.
//!
//! Purity (TXT-INV-1/TXT-R-10): every input is the [`TextRequest`] plus the
//! identity inputs of §10 baked into the pipeline at construction. No host
//! state, locale, clock, or platform text API is read (TXT-R-09); no floating
//! point appears after the table's exact `F32`→`LU` conversion (TXT-R-07).

mod fonts;
mod sha256;
pub(crate) mod shaped;
mod typography;

pub use fonts::{BundledFace, FONT_COUNT, FontLoadError, FontSlot, FontStack};
pub use shaped::{Glyph, GlyphRun, ScriptId, ShapedLine, ShapedText};
pub use typography::{
    FontScale, LINE_HEIGHT_DEN, LINE_HEIGHT_NUM, RoleMetrics, TypographyError, TypographyTable,
};

use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt;
use std::ops::Range;
use std::sync::Arc;

use unicode_bidi::{BidiInfo, Level, ParagraphInfo};
use unicode_linebreak::{BreakOpportunity, linebreaks};
use unicode_script::UnicodeScript;

use crate::layout::{
    Lu, MetricsId, TextDirection, TextMeasureError, TextMetrics, TextRequest, TextResult, TextRole,
};

/// Documented cache capacity (§11): bounded, clearable, output-identical.
const DEFAULT_CACHE_CAPACITY: usize = 1024;

/// Startup failure constructing the pipeline.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TextInitError {
    /// A bundled face failed to parse (§4.2: startup error naming the digest).
    Fonts(FontLoadError),
    /// The typography table violates the §8.2 line-height invariant.
    Typography(TypographyError),
}

impl fmt::Display for TextInitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Fonts(error) => write!(f, "font stack failed to load: {error}"),
            Self::Typography(error) => write!(f, "typography table invalid: {error}"),
        }
    }
}

impl std::error::Error for TextInitError {}

impl From<FontLoadError> for TextInitError {
    fn from(error: FontLoadError) -> Self {
        Self::Fonts(error)
    }
}

impl From<TypographyError> for TextInitError {
    fn from(error: TypographyError) -> Self {
        Self::Typography(error)
    }
}

/// Failure of one shaping/measurement request.
///
/// Every variant maps onto 9C's [`TextMeasureError`] so the production
/// provider extends the interface without modifying it. The unsupported-text
/// variants carry TXT-R-08's label via [`TextShapeError::placeholder_label`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TextShapeError {
    /// The request names a different metrics table (§15: typed error).
    MetricsIdMismatch {
        /// Identifier carried by the request.
        requested: MetricsId,
        /// Identifier implemented by this pipeline.
        provider: MetricsId,
    },
    /// No bundled face covers this codepoint (TXT-R-08).
    UnsupportedCharacter(char),
    /// An ASCII control other than `\n`/`\t` (§6: `\r` unsupported).
    UnsupportedControl(char),
    /// A checked line/extent calculation exceeded its integer range.
    Overflow,
}

impl TextShapeError {
    /// The labelled placeholder text for the TXT-R-08 unsupported-text path.
    ///
    /// 9D renders this label as the `TextPlaceholder` reason plus a diagnostic;
    /// 9E never substitutes a system font and never draws bare `.notdef`.
    #[must_use]
    pub fn placeholder_label(&self) -> Option<String> {
        match self {
            Self::UnsupportedCharacter(ch) => Some(format!(
                "unsupported text: U+{:04X} is not covered by the bundled font stack",
                u32::from(*ch)
            )),
            Self::UnsupportedControl(ch) => Some(format!(
                "unsupported text: control character U+{:04X}",
                u32::from(*ch)
            )),
            _ => None,
        }
    }
}

impl fmt::Display for TextShapeError {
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
            Self::UnsupportedCharacter(ch) => {
                write!(f, "no bundled face covers U+{:04X}", u32::from(*ch))
            }
            Self::UnsupportedControl(ch) => {
                write!(f, "unsupported control character U+{:04X}", u32::from(*ch))
            }
            Self::Overflow => f.write_str("text shaping exceeded its integer range"),
        }
    }
}

impl std::error::Error for TextShapeError {}

impl From<TextMeasureError> for TextShapeError {
    fn from(error: TextMeasureError) -> Self {
        match error {
            TextMeasureError::MetricsIdMismatch {
                requested,
                provider,
            } => Self::MetricsIdMismatch {
                requested,
                provider,
            },
            TextMeasureError::UnsupportedCharacter(ch) => Self::UnsupportedCharacter(ch),
            TextMeasureError::UnsupportedControl(ch) => Self::UnsupportedControl(ch),
            TextMeasureError::Overflow => Self::Overflow,
        }
    }
}

impl From<TextShapeError> for TextMeasureError {
    fn from(error: TextShapeError) -> Self {
        match error {
            TextShapeError::MetricsIdMismatch {
                requested,
                provider,
            } => Self::MetricsIdMismatch {
                requested,
                provider,
            },
            TextShapeError::UnsupportedCharacter(ch) => Self::UnsupportedCharacter(ch),
            TextShapeError::UnsupportedControl(ch) => Self::UnsupportedControl(ch),
            TextShapeError::Overflow => Self::Overflow,
        }
    }
}

/// Cache key of §11: `(utf8, role, max_width, direction)` + the pipeline's
/// fixed `metrics_id` (one pipeline = one identity).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct CacheKey {
    utf8: String,
    role: TextRole,
    max_width: Option<i32>,
    direction: TextDirection,
}

/// The production `TextMetrics` provider and shaping entry point.
pub struct TextPipeline {
    stack: FontStack,
    typography: TypographyTable,
    metrics_id: MetricsId,
    cache: RefCell<HashMap<CacheKey, Arc<ShapedText>>>,
    capacity: usize,
}

impl fmt::Debug for TextPipeline {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TextPipeline")
            .field("metrics_id", &self.metrics_id)
            .field("font_scale", &self.typography.font_scale)
            .field("cache_len", &self.cache.borrow().len())
            .finish_non_exhaustive()
    }
}

impl TextPipeline {
    /// Builds the pipeline over the bundled stack for `font_scale`.
    ///
    /// # Errors
    ///
    /// Returns a startup error when a face fails to parse (§4.2) or the
    /// typography table violates the §8.2 invariant.
    pub fn bundled(font_scale: FontScale) -> Result<Self, TextInitError> {
        let stack = FontStack::bundled()?;
        let typography = TypographyTable::built(font_scale, &stack)?;
        let metrics_id = typography.metrics_id(&stack);
        Ok(Self {
            stack,
            typography,
            metrics_id,
            cache: RefCell::new(HashMap::new()),
            capacity: DEFAULT_CACHE_CAPACITY,
        })
    }

    /// The bundled face stack.
    #[must_use]
    pub fn stack(&self) -> &FontStack {
        &self.stack
    }

    /// The typography table this pipeline was built with.
    #[must_use]
    pub fn typography(&self) -> &TypographyTable {
        &self.typography
    }

    /// Number of cached shaped results (§11 observability for tests).
    #[must_use]
    pub fn cache_len(&self) -> usize {
        self.cache.borrow().len()
    }

    /// Clears the cache. Output-identical before and after (§11).
    pub fn clear_cache(&self) {
        self.cache.borrow_mut().clear();
    }

    /// Shapes one request into the §9 `ShapedText` (TXT-INV-5 by construction:
    /// [`TextMetrics::measure_text`] is this result's metrics projection).
    ///
    /// # Errors
    ///
    /// See [`TextShapeError`]: identity mismatch, unsupported text (TXT-R-08),
    /// or integer overflow.
    pub fn shape(&self, request: TextRequest<'_>) -> Result<ShapedText, TextShapeError> {
        if request.metrics != &self.metrics_id {
            return Err(TextShapeError::MetricsIdMismatch {
                requested: request.metrics.clone(),
                provider: self.metrics_id.clone(),
            });
        }
        if request.max_width.is_some_and(|width| width.raw() < 0) {
            return Err(TextShapeError::Overflow);
        }

        let key = CacheKey {
            utf8: request.utf8.to_owned(),
            role: request.role,
            max_width: request.max_width.map(Lu::raw),
            direction: request.direction,
        };
        if let Some(hit) = self.cache.borrow().get(&key) {
            return Ok((**hit).clone());
        }

        let shaped = self.shape_uncached(request)?;
        let mut cache = self.cache.borrow_mut();
        if cache.len() >= self.capacity {
            // Documented bounded policy: clear on full. Never changes output.
            cache.clear();
        }
        cache.insert(key, Arc::new(shaped.clone()));
        Ok(shaped)
    }

    fn shape_uncached(&self, request: TextRequest<'_>) -> Result<ShapedText, TextShapeError> {
        let role_metrics = self.typography.role(request.role);
        let size = role_metrics.size_lu;
        let line_height = role_metrics.line_height_lu();

        // Empty string: the interface's §6 convention.
        if request.utf8.is_empty() {
            return Ok(ShapedText {
                metrics_id: self.metrics_id.clone(),
                base_dir: request.direction,
                width: Lu::ZERO,
                height: Lu::ZERO,
                baseline: Lu::ZERO,
                line_count: 0,
                lines: Vec::new(),
                size_lu: role_metrics.size_lu,
            });
        }

        self.validate_characters(request.utf8, role_metrics.weight)?;

        // Paragraph base direction comes only from the request (TXT-R-09/§5.1).
        let base_level = match request.direction {
            TextDirection::Ltr => Level::ltr(),
            TextDirection::Rtl => Level::rtl(),
        };
        let bidi = BidiInfo::new(request.utf8, Some(base_level));
        let itemised = self.itemise(request.utf8, &bidi, role_metrics.weight);

        let line_ranges = plan_lines(request.utf8, request.max_width, &mut |candidate: Range<
            usize,
        >|
         -> Result<
            i64,
            TextShapeError,
        > {
            Ok(self
                .shape_line(request.utf8, candidate, &bidi, &itemised, size)?
                .advance_true)
        })?;

        // §8.2 metrics.
        let primary = self.stack.primary_face(role_metrics.weight);
        let upem = i64::from(primary.ttf.units_per_em());
        let first_baseline =
            Lu::from_raw((i64::from(primary.ttf.ascender()) * i64::from(size.raw()) / upem) as i32);
        let line_count = u32::try_from(line_ranges.len()).map_err(|_| TextShapeError::Overflow)?;
        let height_raw = i64::from(line_count) * i64::from(line_height.raw());
        let height = i32::try_from(height_raw).map_err(|_| TextShapeError::Overflow)?;
        let max_raw = request.max_width.map(Lu::raw);

        let mut lines = Vec::with_capacity(line_ranges.len());
        let mut widest = 0_i64;
        for (index, range) in line_ranges.into_iter().enumerate() {
            let mut line = self.shape_line(request.utf8, range, &bidi, &itemised, size)?;
            if let Some(max) = max_raw {
                // §9.1: line advance ≤ max_width when bounded; glyph
                // positions stay true (visual overflow is the port's clip).
                line.advance = Lu::from_raw(line.advance.raw().min(max));
            }
            widest = widest.max(i64::from(line.advance.raw()));
            let offset = i64::try_from(index).map_err(|_| TextShapeError::Overflow)?;
            let baseline_y =
                i64::from(first_baseline.raw()) + offset * i64::from(line_height.raw());
            lines.push(ShapedLine {
                baseline_y: Lu::from_raw(
                    i32::try_from(baseline_y).map_err(|_| TextShapeError::Overflow)?,
                ),
                advance: line.advance,
                runs: line.runs,
            });
        }
        let width = i32::try_from(widest).map_err(|_| TextShapeError::Overflow)?;

        Ok(ShapedText {
            metrics_id: self.metrics_id.clone(),
            base_dir: request.direction,
            width: Lu::from_raw(width),
            height: Lu::from_raw(height),
            baseline: first_baseline,
            line_count,
            lines,
            size_lu: role_metrics.size_lu,
        })
    }

    /// Control-character policy (§6) plus the TXT-R-08 coverage scan.
    fn validate_characters(&self, text: &str, weight: u16) -> Result<(), TextShapeError> {
        for ch in text.chars() {
            if ch == '\n' || ch == '\t' {
                continue;
            }
            if ch.is_ascii_control() {
                return Err(TextShapeError::UnsupportedControl(ch));
            }
            if self.stack.select(ch, weight).is_none() {
                return Err(TextShapeError::UnsupportedCharacter(ch));
            }
        }
        Ok(())
    }

    /// Stage ③: per-character (face, script, bidi level) with contextual
    /// Common/Inherited attachment, then logical runs (boundary on any change
    /// of face/script/level, §5.3; `\n` is a hard barrier).
    fn itemise(&self, text: &str, bidi: &BidiInfo<'_>, weight: u16) -> Itemised {
        let mut chars = Vec::new();
        let mut offsets = Vec::new();
        let mut raw_scripts = Vec::new();
        let mut faces = Vec::new();
        let mut levels = Vec::new();

        for (offset, ch) in text.char_indices() {
            chars.push(ch);
            offsets.push(offset);
            levels.push(bidi.levels[offset].number());
            if ch == '\n' {
                // Hard barrier: no face, no propagation across it.
                faces.push(u16::MAX);
                raw_scripts.push(ScriptId::from_short_name("Zyyy"));
                continue;
            }
            // `	` shapes as one space (§6): coverage and script resolve on
            // the substituted character; byte lengths stay identical.
            let effective = if ch == '\t' { ' ' } else { ch };
            // `validate_characters` guaranteed coverage for every non-newline
            // character, so `select` cannot fail here.
            faces.push(self.stack.select(effective, weight).expect("covered") as u16);
            raw_scripts.push(ScriptId::from_short_name(effective.script().short_name()));
        }

        // Contextual attachment for Common/Inherited codepoints, per segment
        // between `\n` barriers (ZWJ/ZWNJ, marks, and spaces must not split a
        // joining sequence — shaping config "ctx-common-v1").
        let mut scripts = raw_scripts.clone();
        let mut segment_start = 0;
        for i in 0..=chars.len() {
            let barrier = i == chars.len() || chars[i] == '\n';
            if barrier {
                attach_context(
                    &self.stack,
                    &chars,
                    &raw_scripts,
                    &mut scripts,
                    &mut faces,
                    segment_start,
                    i,
                );
                segment_start = i + 1;
            }
        }

        // Logical runs (§5.3): boundary on any change of (face, script, level).
        let mut runs = Vec::new();
        let mut run_start: Option<usize> = None;
        let mut prev: Option<(u16, ScriptId, u8)> = None;
        for i in 0..chars.len() {
            if chars[i] == '\n' {
                if let Some(start) = run_start.take() {
                    runs.push(LogicalRun {
                        range: offsets[start]..end_of(&chars, &offsets, i - 1),
                        face: faces[start],
                        script: scripts[start],
                    });
                }
                prev = None;
                continue;
            }
            let current = (faces[i], scripts[i], levels[i]); // level = boundary only
            match prev {
                Some(p) if p == current => {}
                _ => {
                    if let Some(start) = run_start.take() {
                        runs.push(LogicalRun {
                            range: offsets[start]..end_of(&chars, &offsets, i - 1),
                            face: faces[start],
                            script: scripts[start],
                        });
                    }
                    run_start = Some(i);
                }
            }
            prev = Some(current);
        }
        if let Some(start) = run_start {
            runs.push(LogicalRun {
                range: offsets[start]..text.len(),
                face: faces[start],
                script: scripts[start],
            });
        }

        Itemised { runs }
    }

    /// Shapes one line's content range into a [`ShapedLineInternal`]
    /// (stages ④–⑥ for that line): L1/L2 visual order from UAX #9 via the
    /// pinned implementation, runs cut and shaped per (face, script, level),
    /// positions accumulated in LU with integer arithmetic only.
    fn shape_line(
        &self,
        text: &str,
        range: Range<usize>,
        bidi: &BidiInfo<'_>,
        itemised: &Itemised,
        size: Lu,
    ) -> Result<ShapedLineInternal, TextShapeError> {
        let content = strip_trailing_newlines(text, range);
        if content.start >= content.end {
            return Ok(ShapedLineInternal {
                advance: Lu::ZERO,
                advance_true: 0,
                runs: Vec::new(),
            });
        }

        let para = find_paragraph(&bidi.paragraphs, content.start);
        let (levels, visual_runs) = bidi.visual_runs(para, content.clone());

        let mut runs: Vec<GlyphRun> = Vec::new();
        let mut pen_x = 0_i64;

        for visual_run in visual_runs {
            if visual_run.start >= visual_run.end {
                continue;
            }
            let run_level = levels[visual_run.start].number();
            // Pieces of this visual run in byte order; display order within an
            // odd-level visual run is reversed (UAX #9 L2 at run granularity).
            let mut pieces: Vec<&LogicalRun> = itemised
                .runs
                .iter()
                .filter(|run| run.range.start < visual_run.end && run.range.end > visual_run.start)
                .collect();
            pieces.sort_by_key(|run| run.range.start);
            if run_level % 2 == 1 {
                pieces.reverse();
            }

            for piece in pieces {
                let piece_range =
                    piece.range.start.max(visual_run.start)..piece.range.end.min(visual_run.end);
                if piece_range.start >= piece_range.end {
                    continue;
                }
                let origin_x = pen_x;
                let span = piece_range.clone();
                let (glyphs, run_advance) =
                    self.shape_piece(text, piece_range, piece, run_level, size, origin_x)?;
                if glyphs.is_empty() && run_advance == 0 {
                    continue;
                }
                pen_x += i64::from(run_advance);
                runs.push(GlyphRun {
                    face: piece.face,
                    script: piece.script,
                    level: run_level,
                    glyphs,
                    advance: Lu::from_raw(run_advance),
                    span,
                });
            }
        }

        Ok(ShapedLineInternal {
            advance: Lu::from_raw(i32::try_from(pen_x).map_err(|_| TextShapeError::Overflow)?),
            advance_true: pen_x,
            runs,
        })
    }

    /// Shapes one (face, script, level) piece with the scaled integer rule.
    /// Returns glyphs with line-absolute positions and the run's advance.
    fn shape_piece(
        &self,
        text: &str,
        piece: Range<usize>,
        run: &LogicalRun,
        run_level: u8,
        size: Lu,
        origin_x: i64,
    ) -> Result<(Vec<Glyph>, i32), TextShapeError> {
        let face_meta = &self.stack.faces()[run.face as usize];
        let upem = i64::from(face_meta.ttf.units_per_em());

        // §6: `\t` advances as one space in the resolved face; byte lengths
        // are preserved so clusters stay absolute.
        let slice = &text[piece.clone()];
        let shaped_input: String = if slice.contains('\t') {
            slice
                .chars()
                .map(|c| if c == '\t' { ' ' } else { c })
                .collect()
        } else {
            slice.to_owned()
        };

        let face = rustybuzz::Face::from_slice(face_meta.bytes, 0)
            .expect("bundled face parses (startup-checked)");
        let mut buffer = rustybuzz::UnicodeBuffer::new();
        buffer.push_str(&shaped_input);
        buffer.set_direction(if run_level % 2 == 1 {
            rustybuzz::Direction::RightToLeft
        } else {
            rustybuzz::Direction::LeftToRight
        });
        let script_tag = String::from_utf8(run.script.as_str().to_vec()).expect("ascii script");
        buffer.set_script(script_tag.parse().expect("ISO 15924 script tag"));
        buffer.set_language("und".parse().expect("und is a valid language tag"));
        let output = rustybuzz::shape(&face, &[], buffer);

        let scale = |value: i32| -> i32 {
            // HarfBuzz `em_scale` rule: integer, truncation toward zero
            // (engine-side application — rustybuzz exposes no scale API).
            ((i64::from(value) * i64::from(size.raw())) / upem) as i32
        };

        let infos = output.glyph_infos();
        let positions = output.glyph_positions();
        let mut glyphs = Vec::with_capacity(infos.len());
        let mut local_pen = 0_i32;
        let mut run_advance = 0_i32;
        for (info, position) in infos.iter().zip(positions.iter()) {
            let x_offset = scale(position.x_offset);
            let y_offset = scale(position.y_offset);
            let x_advance = scale(position.x_advance);
            let glyph_x = origin_x + i64::from(local_pen) + i64::from(x_offset);
            glyphs.push(Glyph {
                id: u16::try_from(info.glyph_id).expect("glyph ids fit u16"),
                x: Lu::from_raw(i32::try_from(glyph_x).map_err(|_| TextShapeError::Overflow)?),
                // Horizontal text: y_offset from the line baseline (§9.1).
                y: Lu::from_raw(y_offset),
                // Absolute UTF-8 byte offset into the request text.
                cluster: u32::try_from(piece.start + info.cluster as usize)
                    .map_err(|_| TextShapeError::Overflow)?,
            });
            local_pen = local_pen
                .checked_add(x_advance)
                .ok_or(TextShapeError::Overflow)?;
            run_advance = run_advance
                .checked_add(x_advance)
                .ok_or(TextShapeError::Overflow)?;
        }
        Ok((glyphs, run_advance))
    }
}

impl TextMetrics for TextPipeline {
    fn metrics_id(&self) -> &MetricsId {
        &self.metrics_id
    }

    fn measure_text(&self, request: TextRequest<'_>) -> Result<TextResult, TextMeasureError> {
        let shaped = self.shape(request)?;
        Ok(shaped.to_text_result())
    }
}

/// Per-character offsets plus the paragraph-wide logical runs.
struct Itemised {
    /// Logical runs in byte order.
    runs: Vec<LogicalRun>,
}

/// One logical (face, script) run; the bidi level participates only in the
/// run-boundary rule (§5.3), display levels come from `visual_runs`.
struct LogicalRun {
    /// Byte range in the request text.
    range: Range<usize>,
    /// Face index into the stack.
    face: u16,
    /// Resolved script.
    script: ScriptId,
}

/// A shaped line before the caller applies §8.2 line indexing and clamping.
struct ShapedLineInternal {
    /// Reported advance (clamped when bounded).
    advance: Lu,
    /// True advance used by the wrap fit test.
    advance_true: i64,
    /// Runs in display order.
    runs: Vec<GlyphRun>,
}

/// Byte offset just past character `index`.
fn end_of(chars: &[char], offsets: &[usize], index: usize) -> usize {
    offsets[index] + chars[index].len_utf8()
}

/// The paragraph containing `offset` (paragraph ranges include their `\n`).
fn find_paragraph(paragraphs: &[ParagraphInfo], offset: usize) -> &ParagraphInfo {
    paragraphs
        .iter()
        .find(|para| para.range.contains(&offset))
        .expect("every byte belongs to a paragraph")
}

/// Contextual Common/Inherited attachment over one segment (no `\n` inside).
fn attach_context(
    stack: &FontStack,
    chars: &[char],
    raw_scripts: &[ScriptId],
    scripts: &mut [ScriptId],
    faces: &mut [u16],
    start: usize,
    end: usize,
) {
    if start >= end {
        return;
    }
    let is_common = |id: ScriptId| -> bool { matches!(&id.as_str(), b"Zyyy" | b"Zinh") };

    // Forward: common takes the previous non-common script.
    let mut last: Option<usize> = None;
    for i in start..end {
        if is_common(raw_scripts[i]) {
            if let Some(prev) = last {
                scripts[i] = scripts[prev];
            }
        } else {
            last = Some(i);
        }
    }
    // Backward: leading commons take the next non-common script.
    let first = (start..end).find(|&i| !is_common(raw_scripts[i]));
    if let Some(first) = first {
        for i in start..first {
            scripts[i] = scripts[first];
        }
    }
    // Face attachment: a common/inherited char joins the neighbouring
    // non-common char's face when that face covers it.
    for i in start..end {
        if !is_common(raw_scripts[i]) {
            continue;
        }
        let neighbour = (start..i)
            .rev()
            .find(|&j| !is_common(raw_scripts[j]))
            .or_else(|| ((i + 1)..end).find(|&j| !is_common(raw_scripts[j])));
        if let Some(j) = neighbour {
            let candidate = faces[j];
            if candidate != u16::MAX && stack.covers_at(candidate as usize, chars[i]) {
                faces[i] = candidate;
            }
        }
    }
}

/// Stage ⑥: greedy UAX #14 line planning (`wrap_strategy = v1`, §7).
///
/// Line starts come from [`linebreaks`] (line-break data is pinned, so this is
/// deterministic). When `max_width` is bounded, each mandatory block greedily
/// takes the longest fitting candidate; a block whose first candidate does not
/// fit overflows as one unbreakable unit (§7.3) instead of being split.
fn plan_lines(
    text: &str,
    max_width: Option<Lu>,
    fit: &mut dyn FnMut(Range<usize>) -> Result<i64, TextShapeError>,
) -> Result<Vec<Range<usize>>, TextShapeError> {
    let entries: Vec<(usize, BreakOpportunity)> = linebreaks(text).collect();
    let mut starts = Vec::with_capacity(entries.len() + 1);
    starts.push(0);
    starts.extend(entries.iter().map(|(index, _)| *index));

    // Segment `i` is `starts[i]..starts[i+1]`; its ending entry is `entries[i]`.
    let mut lines = Vec::new();
    let mut index = 0;
    while index < entries.len() {
        // Collect one mandatory block: allowed-ending segments, then the
        // mandatory-ending segment.
        let block_start = starts[index];
        let mut candidates = Vec::new();
        let mut end = index;
        loop {
            candidates.push(starts[end + 1]);
            let mandatory = entries[end].1 == BreakOpportunity::Mandatory;
            end += 1;
            if mandatory || end >= entries.len() {
                break;
            }
        }

        let chosen = if let Some(max) = max_width {
            let mut last_fitting: Option<usize> = None;
            for candidate in &candidates {
                let content = strip_trailing_newlines(text, block_start..*candidate);
                let width = fit(content)?;
                if width <= i64::from(max.raw()) {
                    last_fitting = Some(*candidate);
                } else {
                    break;
                }
            }
            // §7.3: the first candidate is the first permitted break — it is
            // taken even when it overflows (never split mid-unit).
            last_fitting.unwrap_or(candidates[0])
        } else {
            // Unbounded: mandatory breaks only, which are exactly the block
            // ends.
            candidates[candidates.len() - 1]
        };

        lines.push(block_start..chosen);
        // Continue at the chosen line start so later allowed breaks inside the
        // same mandatory block remain available to the next line.
        index = starts
            .iter()
            .position(|&start| start == chosen)
            .expect("chosen candidate is a line start");
    }
    Ok(lines)
}

/// Drops trailing `\n` terminators from a candidate line range (§6: the
/// terminator forces the break but carries no glyphs).
fn strip_trailing_newlines(text: &str, range: Range<usize>) -> Range<usize> {
    let mut end = range.end;
    while end > range.start && text.as_bytes()[end - 1] == b'\n' {
        end -= 1;
    }
    range.start..end
}

#[cfg(test)]
mod tests;
