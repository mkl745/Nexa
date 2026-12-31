//! Software (CPU) integer painter and row-major RGBA8 framebuffer.
//!
//! ADR-0062 / PD-45: this is the desktop rendering backend for v0.1 — no GPU,
//! no path engine, no anti-aliasing. Painting semantics intentionally mirror
//! the web/Android interpretation of the DisplayList (ADR-0058):
//!
//! * `FillRect` — axis-aligned integer fill (device pixels, LU → px via
//!   [`frame_to_px`]); pixels are straight-alpha blended with the accumulated
//!   permille opacity (`floor(a * op / 1000)` alpha, integer source-over).
//! * `PushClip`/`PopClip` — intersection clip in *device* pixels, captured at
//!   push time (encloses the scope's lifetime; scopes are properly nested).
//! * `PushTransform`/`PopTransform` — accumulated axis-aligned LU translation
//!   (saturating add), applied at paint time; inverse mapping lives in the
//!   engine's hit-test, never here.
//! * `PushOpacity`/`PopOpacity` — permille stack; effective opacity is the
//!   floor-composed product `floor(parent * child / 1000)`.
//! * `DrawText` rasterizes engine-shaped runs with the vendored `swash`
//!   coverage rasterizer from the same bundled faces the engine measured
//!   with (ADR-0063, 13F-impl-2): integer pen positions, `.hint(false)`,
//!   subset admission (Latin/Greek/Cyrillic, LTR) — failing nodes paint a
//!   visible labelled placeholder + the `desktop-unsupported-script`
//!   diagnostic; the frame proceeds. Structural failures refuse the frame.
//! * Anything without pixels yet (`TextPlaceholder`,
//!   `DrawImagePlaceholder`, `PresentNativeLeaf`) paints a **labelled,
//!   distinct placeholder** plus a diagnostics counter — never silence
//!   (RND-INV-11).
//!
//! Scope discipline: every push must be popped by the matching pop command
//! carrying the same node id, innermost first. Any imbalance — or a pop with
//! no enclosing scope — fails the frame with [`PaintError`] (fail-visible);
//! the painter never "guesses" a recovery.

use std::fmt;

use nexa_ui::graphics::{Rgba8, Theme};
use nexa_ui::layout::{Lu, NodeId, Rect};
use nexa_ui::render::display_list::{Command, DisplayList};
use nexa_ui::render::renderer::{DensityRatio, frame_to_px, lu_to_px};
use nexa_ui::text::FontStack;

use crate::text::{self, AdmitFailure};

/// One row-major RGBA8 framebuffer (tight stride, `width * height * 4` bytes).
#[derive(Clone, PartialEq, Eq)]
pub struct Framebuffer {
    width: u32,
    height: u32,
    pixels: Vec<u8>,
}

impl fmt::Debug for Framebuffer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Framebuffer")
            .field("width", &self.width)
            .field("height", &self.height)
            .field("bytes", &self.pixels.len())
            .finish()
    }
}

impl Framebuffer {
    /// New buffer filled with opaque black.
    #[must_use]
    pub fn new_black(width: u32, height: u32) -> Self {
        let mut pixels = vec![0u8; width as usize * height as usize * 4];
        for px in pixels.as_chunks_mut::<4>().0 {
            px[3] = 255;
        }
        Self {
            width,
            height,
            pixels,
        }
    }

    /// Width in device pixels.
    #[must_use]
    pub const fn width(&self) -> u32 {
        self.width
    }

    /// Height in device pixels.
    #[must_use]
    pub const fn height(&self) -> u32 {
        self.height
    }

    /// Raw RGBA8 bytes, row-major, top-down.
    #[must_use]
    pub fn pixels(&self) -> &[u8] {
        &self.pixels
    }
}

/// A paint-time failure. Every variant fails the frame visibly (PD-45 item 6):
/// the caller must surface it, never fall back to a silent partial frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PaintError {
    /// A v2 scope was closed out of order or by a different node than opened
    /// it, or a pop arrived with no enclosing scope.
    UnbalancedScope {
        /// Scope kind: `clip`, `transform`, or `opacity`.
        kind: &'static str,
        /// Node carried by the offending command.
        node: String,
    },
    /// The frame ended with scopes still open (list truncated by an upstream
    /// bug). The payload names the surviving scope kinds, outermost first.
    UnterminatedScopes {
        /// Comma-separated `kind:node` list, outermost first.
        open: String,
    },
    /// A paint command referenced a token the theme does not define
    /// (GFX-INV-1 — fail-closed, never a guessed colour).
    UnknownPaintToken {
        /// The offending token, stringified.
        token: String,
    },
    /// A `DrawText` command's shaped runs name a metrics table different
    /// from the display list's viewport metrics (ADR-0063 — frame refused).
    MetricsIdMismatch {
        /// Metrics identity carried by the viewport.
        expected: String,
        /// Metrics identity carried by the shaped text.
        actual: String,
    },
    /// A `DrawText` command's runs were structurally inconsistent with the
    /// engine contract (span/cluster/face violations; fail-closed).
    MalformedText {
        /// What failed.
        reason: &'static str,
    },
    /// A `DrawText` run referenced a face index outside the bundled stack
    /// (fail-closed).
    UnknownFace {
        /// The offending index.
        index: u16,
    },
}

impl fmt::Display for PaintError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnbalancedScope { kind, node } => {
                write!(
                    f,
                    "display list unbalanced: pop_{kind} without enclosing push for node {node}"
                )
            }
            Self::UnterminatedScopes { open } => {
                write!(f, "display list ended with scopes still open: {open}")
            }
            Self::UnknownPaintToken { token } => {
                write!(f, "paint token has no value in the active theme: {token}")
            }
            Self::MetricsIdMismatch { expected, actual } => {
                write!(
                    f,
                    "DrawText metrics identity {actual} does not match the display list viewport metrics {expected}"
                )
            }
            Self::MalformedText { reason } => {
                write!(f, "DrawText runs are structurally inconsistent: {reason}")
            }
            Self::UnknownFace { index } => {
                write!(
                    f,
                    "DrawText run references bundled face index {index}, outside the stack"
                )
            }
        }
    }
}

impl std::error::Error for PaintError {}

/// FNV-1a/64 over the framebuffer bytes (the golden contract, PD-47).
#[must_use]
pub fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &byte in bytes {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

/// Labelled placeholder strides a node's paint order without claiming pixels.
/// Translucent magenta field (composited, never erasure — the underlying
/// button/surface remains visible), 1px solid magenta inner border, a
/// per-type diagnostic in the marker. Fail-closed stand-in until the real
/// surface lands (text: 13F-impl-2; native slots: later slices). RND-INV-11.
const PLACEHOLDER_FILL: Rgba8 = Rgba8 {
    r: 0xff,
    g: 0x00,
    b: 0xff,
    a: 0x80,
};
const PLACEHOLDER_EDGE: Rgba8 = Rgba8 {
    r: 0xff,
    g: 0x00,
    b: 0xff,
    a: 0xff,
};

/// What one paint pass recorded beyond the pixels.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PaintStats {
    /// Total commands executed (push/pop included).
    pub commands: usize,
    /// Placeholders painted (text/image/native-leaf stand-ins).
    pub placeholders: usize,
    /// Machine-readable diagnostic codes, one per placeholder, in paint order.
    pub diagnostics: Vec<String>,
}

/// One-shot painter over a single immutable display list.
pub struct Painter<'a> {
    theme: &'a Theme,
    density: DensityRatio,
    stack: &'a FontStack,
    scale: swash::scale::ScaleContext,
    fb: Framebuffer,
    translate_x: i32,
    translate_y: i32,
    opacity_stack: Vec<u32>,
    clip_stack: Vec<Rect64>,
    scope_stack: Vec<OpenScope>,
    stats: PaintStats,
}

impl fmt::Debug for Painter<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Painter")
            .field("theme_id", &self.theme.id().0)
            .field("density", &self.density)
            .field("fb_width", &self.fb.width())
            .field("fb_height", &self.fb.height())
            .field("translate_x", &self.translate_x)
            .field("translate_y", &self.translate_y)
            .field("opacity_stack", &self.opacity_stack.len())
            .field("clip_stack", &self.clip_stack.len())
            .field("scope_stack", &self.scope_stack.len())
            .field("stats", &self.stats)
            .finish_non_exhaustive()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Rect64 {
    x0: i64,
    y0: i64,
    x1: i64,
    y1: i64,
}

impl Rect64 {
    const fn full(width: u32, height: u32) -> Self {
        Self {
            x0: 0,
            y0: 0,
            x1: width as i64,
            y1: height as i64,
        }
    }

    fn intersect(self, other: Self) -> Self {
        Self {
            x0: self.x0.max(other.x0),
            y0: self.y0.max(other.y0),
            x1: self.x1.min(other.x1),
            y1: self.y1.min(other.y1),
        }
    }

    const fn is_empty(self) -> bool {
        self.x0 >= self.x1 || self.y0 >= self.y1
    }
}

#[derive(Clone, Debug)]
enum OpenScope {
    Clip {
        node: NodeId,
    },
    Transform {
        node: NodeId,
        dx_lu: i32,
        dy_lu: i32,
    },
    Opacity {
        node: NodeId,
    },
}

impl OpenScope {
    fn kind(&self) -> &'static str {
        match self {
            Self::Clip { .. } => "clip",
            Self::Transform { .. } => "transform",
            Self::Opacity { .. } => "opacity",
        }
    }

    fn node(&self) -> &NodeId {
        match self {
            Self::Clip { node, .. } | Self::Transform { node, .. } | Self::Opacity { node } => node,
        }
    }
}

impl<'a> Painter<'a> {
    /// Builds a painter for `viewport_width` × `viewport_height` (LU).
    ///
    /// The buffer is pre-filled with the theme `surface` colour so no pixel is
    /// ever transparent in the presented frame (XPutImage depth-24 reads only
    /// colour bytes; the golden dump keeps alpha = 255 throughout).
    ///
    /// # Errors
    /// [`PaintError::UnknownPaintToken`] when the theme lacks `surface`.
    pub fn new(
        theme: &'a Theme,
        density: DensityRatio,
        viewport_width: Lu,
        viewport_height: Lu,
        stack: &'a FontStack,
    ) -> Result<Self, PaintError> {
        let vw = lu_to_px(viewport_width, density);
        let vh = lu_to_px(viewport_height, density);
        let width = u32::try_from(vw.max(0)).map_err(|_| PaintError::UnbalancedScope {
            kind: "viewport",
            node: "root".to_owned(),
        })?;
        let height = u32::try_from(vh.max(0)).map_err(|_| PaintError::UnbalancedScope {
            kind: "viewport",
            node: "root".to_owned(),
        })?;
        let surface = theme
            .color(&nexa_ui::graphics::TokenId::new("surface"))
            .map_err(|d| PaintError::UnknownPaintToken {
                token: d.token.to_string(),
            })?;
        let fb = Framebuffer::new_black(width, height);
        let mut painter = Self {
            theme,
            density,
            stack,
            scale: swash::scale::ScaleContext::new(),
            fb,
            translate_x: 0,
            translate_y: 0,
            opacity_stack: Vec::new(),
            clip_stack: Vec::new(),
            scope_stack: Vec::new(),
            stats: PaintStats::default(),
        };
        let full = Rect64::full(width, height);
        painter.fill_rect_px(full, surface, 1000);
        Ok(painter)
    }

    /// Paints one display list; the framebuffer is consumed by [`Self::finish`].
    ///
    /// # Errors
    /// Any [`PaintError`] — fail-visible; nothing is presented on error.
    pub fn paint(&mut self, list: &DisplayList) -> Result<(), PaintError> {
        for command in &list.commands {
            self.stats.commands += 1;
            match command {
                Command::FillRect {
                    node: _,
                    rect,
                    paint,
                } => {
                    let color = self.paint_color(paint)?;
                    let device = self.device_rect(*rect);
                    let opacity = self.effective_opacity();
                    self.fill_rect_px(device, color, opacity);
                }
                Command::PushClip { node, rect } => {
                    let device = self.device_rect(*rect);
                    self.clip_stack.push(device);
                    self.scope_stack
                        .push(OpenScope::Clip { node: node.clone() });
                }
                Command::PopClip { node } => {
                    self.pop_scope("clip", node)?;
                    // clip_stack mirrors push order of clip scopes only.
                    let _ = self.clip_stack.pop();
                }
                Command::PushTransform {
                    node,
                    offset_x_lu,
                    offset_y_lu,
                } => {
                    self.translate_x = self.translate_x.saturating_add(*offset_x_lu);
                    self.translate_y = self.translate_y.saturating_add(*offset_y_lu);
                    self.scope_stack.push(OpenScope::Transform {
                        node: node.clone(),
                        dx_lu: *offset_x_lu,
                        dy_lu: *offset_y_lu,
                    });
                }
                Command::PopTransform { node } => {
                    let scope = self.pop_scope("transform", node)?;
                    if let OpenScope::Transform { dx_lu, dy_lu, .. } = scope {
                        self.translate_x = self.translate_x.saturating_sub(dx_lu);
                        self.translate_y = self.translate_y.saturating_sub(dy_lu);
                    }
                }
                Command::PushOpacity {
                    node,
                    opacity_permille,
                } => {
                    let value = (*opacity_permille).min(1000);
                    self.opacity_stack.push(value);
                    self.scope_stack
                        .push(OpenScope::Opacity { node: node.clone() });
                }
                Command::PopOpacity { node } => {
                    self.pop_scope("opacity", node)?;
                    let _ = self.opacity_stack.pop();
                }
                Command::FocusIndicator {
                    node: _,
                    rect,
                    paint,
                } => {
                    let color = self.paint_color(paint)?;
                    let device = self.device_rect(*rect);
                    let opacity = self.effective_opacity();
                    let thickness_lu = self
                        .theme
                        .shape(&nexa_ui::graphics::TokenId::new("border_width"))
                        .map(|lu| lu.raw())
                        .unwrap_or(64);
                    let thickness_px = lu_to_px(Lu::from_raw(thickness_lu), self.density);
                    let thickness = u32::try_from(thickness_px).unwrap_or(1).max(1);
                    self.stroke_rect_px(device, thickness, color, opacity);
                }
                Command::DrawText {
                    node: _,
                    frame,
                    text,
                    paint,
                    shaped,
                    ..
                } => {
                    self.draw_text(*frame, text, paint, shaped, &list.viewport.metrics_id)?;
                }
                Command::TextPlaceholder { node: _, rect, .. } => {
                    let device = self.device_rect(*rect);
                    self.placeholder(device, "desktop-placeholder-text");
                }
                Command::DrawImagePlaceholder { node: _, rect, .. } => {
                    let device = self.device_rect(*rect);
                    self.placeholder(device, "desktop-placeholder-image");
                }
                Command::PresentNativeLeaf { node: _, rect, .. } => {
                    let device = self.device_rect(*rect);
                    self.placeholder(device, "desktop-native-leaf-placeholder");
                }
            }
        }
        if !self.scope_stack.is_empty() {
            let open = self
                .scope_stack
                .iter()
                .map(|s| format!("{}:{}", s.kind(), s.node()))
                .collect::<Vec<_>>()
                .join(", ");
            return Err(PaintError::UnterminatedScopes { open });
        }
        Ok(())
    }

    /// Consumes the painter, returning the framebuffer and the paint stats.
    ///
    /// # Errors
    /// [`PaintError::UnterminatedScopes`] if called while scopes are open
    /// (defensive; [`Self::paint`] already enforces this).
    pub fn finish(self) -> Result<(Framebuffer, PaintStats), PaintError> {
        if self.scope_stack.is_empty() {
            Ok((self.fb, self.stats))
        } else {
            let open = self
                .scope_stack
                .iter()
                .map(|s| format!("{}:{}", s.kind(), s.node()))
                .collect::<Vec<_>>()
                .join(", ");
            Err(PaintError::UnterminatedScopes { open })
        }
    }

    /// Pops the innermost enclosing scope of `kind`; it must belong to `node`
    /// (the node on the matching pop command). Scopes of other kinds
    /// interposed between the push and this pop are left untouched.
    fn pop_scope(&mut self, kind: &'static str, node: &NodeId) -> Result<OpenScope, PaintError> {
        let Some(index) = self
            .scope_stack
            .iter()
            .rposition(|scope| scope.kind() == kind)
        else {
            return Err(PaintError::UnbalancedScope {
                kind,
                node: node.to_string(),
            });
        };
        if self.scope_stack[index].node() != node {
            return Err(PaintError::UnbalancedScope {
                kind,
                node: node.to_string(),
            });
        }
        Ok(self.scope_stack.remove(index))
    }

    fn paint_color(&self, paint: &nexa_ui::graphics::TokenId) -> Result<Rgba8, PaintError> {
        self.theme
            .color(paint)
            .map_err(|d| PaintError::UnknownPaintToken {
                token: d.token.to_string(),
            })
    }

    fn device_rect(&self, rect: Rect) -> Rect64 {
        let base = frame_to_px(rect, self.density);
        let dx = lu_to_px(Lu::from_raw(self.translate_x), self.density);
        let dy = lu_to_px(Lu::from_raw(self.translate_y), self.density);
        Rect64 {
            x0: base.x + dx,
            y0: base.y + dy,
            x1: base.x + base.width + dx,
            y1: base.y + base.height + dy,
        }
    }

    fn effective_opacity(&self) -> u32 {
        let mut eff: u64 = 1000;
        for permille in &self.opacity_stack {
            eff = eff * u64::from(*permille) / 1000;
        }
        u32::try_from(eff).unwrap_or(0)
    }

    fn effective_clip(&self) -> Rect64 {
        let mut clip = Rect64::full(self.fb.width, self.fb.height);
        for scope in &self.clip_stack {
            clip = clip.intersect(*scope);
        }
        clip
    }

    fn blend_pixel(&mut self, x: i64, y: i64, src: Rgba8, opacity_permille: u32) {
        let clip = self.effective_clip();
        self.composite_clipped(clip, x, y, src, src.a, opacity_permille);
    }

    /// Composite `src` over the framebuffer at `(x, y)` with the per-pixel
    /// source-alpha scaled by `opacity_permille` (integer source-over). The
    /// clip check and the bounds check both live here. `src_alpha` carries
    /// the per-pixel coverage for text masks.
    fn composite_clipped(
        &mut self,
        clip: Rect64,
        x: i64,
        y: i64,
        src: Rgba8,
        src_alpha: u8,
        opacity_permille: u32,
    ) {
        if clip.is_empty() || x < clip.x0 || x >= clip.x1 || y < clip.y0 || y >= clip.y1 {
            return;
        }
        if x < 0 || y < 0 || x >= i64::from(self.fb.width) || y >= i64::from(self.fb.height) {
            return;
        }
        let sa = (u64::from(src_alpha) * u64::from(opacity_permille)) / 1000;
        self.composite_pixel(x, y, src.r, src.g, src.b, sa);
    }

    fn composite_pixel(&mut self, x: i64, y: i64, r: u8, g: u8, b: u8, sa: u64) {
        let idx = (y as usize * self.fb.width as usize + x as usize) * 4;
        if sa >= 255 {
            self.fb.pixels[idx] = r;
            self.fb.pixels[idx + 1] = g;
            self.fb.pixels[idx + 2] = b;
            self.fb.pixels[idx + 3] = 255;
            return;
        }
        if sa == 0 {
            return;
        }
        let inv = 255 - sa;
        let dst = &self.fb.pixels[idx..idx + 4];
        let mut out = [0u8; 4];
        for (channel, out_channel) in out.iter_mut().enumerate().take(3) {
            let s = u64::from(match channel {
                0 => r,
                1 => g,
                _ => b,
            });
            let d = u64::from(dst[channel]);
            *out_channel = ((s * sa + d * inv + 127) / 255) as u8;
        }
        out[3] = 255;
        self.fb.pixels[idx..idx + 4].copy_from_slice(&out);
    }

    fn fill_rect_px(&mut self, rect: Rect64, color: Rgba8, opacity_permille: u32) {
        let clip = self.effective_clip();
        let area = rect.intersect(clip);
        if area.is_empty() {
            return;
        }
        for y in area.y0..area.y1 {
            for x in area.x0..area.x1 {
                self.blend_pixel(x, y, color, opacity_permille);
            }
        }
    }

    fn stroke_rect_px(
        &mut self,
        rect: Rect64,
        thickness: u32,
        color: Rgba8,
        opacity_permille: u32,
    ) {
        let t = i64::from(thickness);
        let top = Rect64 {
            x0: rect.x0,
            y0: rect.y0,
            x1: rect.x1,
            y1: rect.y0 + t,
        };
        let bottom = Rect64 {
            x0: rect.x0,
            y0: rect.y1 - t,
            x1: rect.x1,
            y1: rect.y1,
        };
        let left = Rect64 {
            x0: rect.x0,
            y0: rect.y0 + t,
            x1: rect.x0 + t,
            y1: rect.y1 - t,
        };
        let right = Rect64 {
            x0: rect.x1 - t,
            y0: rect.y0 + t,
            x1: rect.x1,
            y1: rect.y1 - t,
        };
        for edge in [top, bottom, left, right] {
            self.fill_rect_px(edge, color, opacity_permille);
        }
    }

    /// Draws one `DrawText` command: ADR-0063 subset admission, then swash
    /// coverage blits of the engine-shaped glyphs at engine-computed integer
    /// positions. Policy failure ⇒ labelled placeholder + diagnostic (frame
    /// proceeds); structural failure ⇒ [`PaintError`] (frame refused).
    /// Empty canonical shapes draw nothing.
    fn draw_text(
        &mut self,
        frame: Rect,
        text: &str,
        paint: &nexa_ui::graphics::TokenId,
        shaped: &nexa_ui::text::ShapedText,
        viewport_metrics: &str,
    ) -> Result<(), PaintError> {
        if shaped.metrics_id.0 != viewport_metrics {
            return Err(PaintError::MetricsIdMismatch {
                expected: viewport_metrics.to_owned(),
                actual: shaped.metrics_id.0.clone(),
            });
        }
        if shaped.lines.len() != shaped.line_count as usize {
            return Err(PaintError::MalformedText {
                reason: "line count does not match lines payload",
            });
        }
        let device = self.device_rect(frame);
        if shaped.lines.is_empty() && shaped.line_count == 0 {
            // Canonical empty-string shape: nothing to draw, never a placeholder.
            return Ok(());
        }
        if let Err(failure) = text::admit_draw_text(text, shaped) {
            return match failure {
                AdmitFailure::Unsupported => {
                    self.placeholder(device, text::UNSUPPORTED_SCRIPT);
                    Ok(())
                }
                AdmitFailure::Structural(reason) => Err(PaintError::MalformedText { reason }),
            };
        }
        let color = self.paint_color(paint)?;
        let size_px = lu_to_px(shaped.size_lu, self.density);
        if size_px <= 0 {
            return Ok(());
        }
        #[allow(clippy::cast_precision_loss)]
        let size_px = size_px as f32;
        let opacity = self.effective_opacity();
        let clip = self.effective_clip();
        for line in &shaped.lines {
            let baseline_px = device.y0 + lu_to_px(line.baseline_y, self.density);
            for run in &line.runs {
                let face = self
                    .stack
                    .faces()
                    .get(run.face as usize)
                    .ok_or(PaintError::UnknownFace { index: run.face })?;
                let Some(font) = swash::FontRef::from_index(face.bytes, 0) else {
                    return Err(PaintError::MalformedText {
                        reason: "face bytes rejected by swash",
                    });
                };
                for glyph in &run.glyphs {
                    // Engine-computed integer positions; never re-derived.
                    let pen_x = device.x0 + lu_to_px(glyph.x, self.density);
                    let pen_y = baseline_px + lu_to_px(glyph.y, self.density);
                    // Scaler borrows the context; image is owned, so the
                    // borrow ends before compositing starts.
                    let image = {
                        let mut scaler = self.scale.builder(font).size(size_px).hint(false).build();
                        swash::scale::Render::new(&[swash::scale::Source::Outline])
                            .format(swash::zeno::Format::Alpha)
                            .render(&mut scaler, glyph.id)
                            .ok_or(PaintError::MalformedText {
                                reason: "glyph rasterization failed",
                            })?
                    };
                    if image.content != swash::scale::image::Content::Mask {
                        return Err(PaintError::MalformedText {
                            reason: "expected an 8-bit alpha mask from the outline source",
                        });
                    }
                    let dst_x = pen_x + i64::from(image.placement.left);
                    let dst_y = pen_y - i64::from(image.placement.top);
                    let width = i64::from(image.placement.width);
                    let height = i64::from(image.placement.height);
                    if image.data.len() != (width * height) as usize {
                        return Err(PaintError::MalformedText {
                            reason: "mask payload size does not match placement",
                        });
                    }
                    for row in 0..height {
                        for col in 0..width {
                            let coverage = image.data[(row * width + col) as usize];
                            if coverage == 0 {
                                continue;
                            }
                            let x = dst_x + col;
                            let y = dst_y + row;
                            let sa = (u64::from(coverage) * u64::from(opacity)) / 1000;
                            if clip.is_empty()
                                || x < clip.x0
                                || x >= clip.x1
                                || y < clip.y0
                                || y >= clip.y1
                            {
                                continue;
                            }
                            if x < 0
                                || y < 0
                                || x >= i64::from(self.fb.width)
                                || y >= i64::from(self.fb.height)
                            {
                                continue;
                            }
                            self.composite_pixel(x, y, color.r, color.g, color.b, sa);
                        }
                    }
                }
            }
        }
        Ok(())
    }

    fn placeholder(&mut self, rect: Rect64, diagnostic: &'static str) {
        self.stats.placeholders += 1;
        self.stats.diagnostics.push(diagnostic.to_owned());
        let opacity = self.effective_opacity();
        self.fill_rect_px(rect, PLACEHOLDER_FILL, opacity);
        self.stroke_rect_px(rect, 1, PLACEHOLDER_EDGE, opacity);
    }
}
