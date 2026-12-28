//! Android Canvas command backend for the existing 9D `Renderer` contract.
//!
//! This Rust backend consumes the committed 9D `DisplayList`, resolves the
//! host-selected 9E `Theme`, and emits a validated immutable Canvas frame
//! packet. The generated Android View is the platform sink for that packet:
//! the same Canvas dispatcher draws both the on-screen surface and a software
//! `Bitmap`. It never shapes source strings, runs layout, or changes command
//! order. API 31 glyph calls live in an isolated Java helper.

use std::fmt::Write as _;

use nexa_ui::graphics::{Rgba8, Theme, TokenId, color_tokens, shape_tokens};
use nexa_ui::layout::{Lu, NodeId, Rect, TextMetrics, TextRole};
use nexa_ui::render::display_list::{Command, DisplayList};
use nexa_ui::render::renderer::{
    Capabilities, DensityRatio, DeviceRect, RenderError, Renderer, frame_to_px, lu_to_px,
};
use nexa_ui::render::scene::NativeSlotKind;
use nexa_ui::text::{ShapedText, TextPipeline};

/// Fixed software/on-screen output dimensions in device pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PixelTarget {
    /// Width of the Android View/Bitmap.
    pub width_px: i32,
    /// Height of the Android View/Bitmap.
    pub height_px: i32,
}

/// One validated, platform-neutral operation for the Android Canvas sink.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CanvasOp {
    /// Solid resolved token fill.
    FillRect {
        /// Owning scene node.
        node: String,
        /// Rect edges after the canonical absolute-edge LU→px conversion.
        rect: DeviceRect,
        /// Resolved sRGB ARGB color.
        argb: u32,
        /// Original token identity for diagnostics.
        token: String,
    },
    /// Pushes a clip in command order.
    PushClip {
        /// Owning scene node.
        node: String,
        /// Canonical pixel clip rectangle.
        rect: DeviceRect,
    },
    /// Pops the most recently pushed clip.
    PopClip {
        /// Node whose clip is popped.
        node: String,
    },
    /// One supplied 9E glyph run. Glyph IDs and absolute positions are passed
    /// unchanged except for adding the DisplayList text frame origin and line
    /// baseline; conversion to fractional device pixels happens in Java.
    DrawGlyphs {
        /// Owning scene node.
        node: String,
        /// Exact text frame converted by the canonical absolute-edge rule.
        frame_px: DeviceRect,
        /// Index into the ordered bundled `FontStack`.
        face: usize,
        /// Asset path containing the exact face bytes.
        font_asset: String,
        /// SHA-256 expected for the asset bytes.
        font_sha256: String,
        /// Reconstructed 9E role size in LU, not a platform font size.
        font_size_lu: i32,
        /// Resolved text paint.
        argb: u32,
        /// Glyph IDs in the exact 9E drawing order.
        glyph_ids: Vec<u16>,
        /// Absolute x/y positions in LU, flattened `[x0,y0,x1,y1,…]`.
        positions_lu: Vec<i32>,
        /// Original emitted token identity.
        token: String,
    },
    /// Focus ring inset rectangle and the accepted 1 dp theme border width.
    FocusRing {
        /// Focused scene node.
        node: String,
        /// Canonical pixel rectangle.
        rect: DeviceRect,
        /// Resolved focus token.
        argb: u32,
        /// Theme shape token value in LU (`border_width`, 64 LU for built-ins).
        stroke_width_lu: i32,
        /// Original emitted token identity.
        token: String,
    },
    /// Translation scope start (ADR-0052); paired with [`CanvasOp::PopTransform`].
    PushTransform {
        /// Scope id.
        node: String,
        /// X translation in device px (exact integer conversion).
        dx_px: i32,
        /// Y translation in device px (exact integer conversion).
        dy_px: i32,
    },
    /// Translation scope end (matches the innermost open push for `node`).
    PopTransform {
        /// Scope id.
        node: String,
    },
    /// Opacity scope start (already multiplied against any parent scope).
    PushOpacity {
        /// Scope id.
        node: String,
        /// Effective absolute opacity in permille `[0, 1000]`.
        opacity_permille: u32,
    },
    /// Opacity scope end (matches the innermost open push for `node`).
    PopOpacity {
        /// Scope id.
        node: String,
    },
    /// Host-owned interactive leaf at its engine-computed frame.
    NativeSlot {
        /// Native leaf identity.
        node: String,
        /// Native slot kind.
        kind: NativeSlotKind,
        /// Canonical pixel rectangle; Android may not measure/resize the slot.
        rect: DeviceRect,
        /// Original engine frame retained for evidence and assertions.
        rect_lu: Rect,
    },
}

/// Deterministic command counters recorded in a frame packet.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CanvasCounts {
    /// Number of display-list commands consumed.
    pub commands: usize,
    /// Number of fills.
    pub fills: usize,
    /// Number of clip operations (push + pop).
    pub clip_ops: usize,
    /// Number of glyph runs.
    pub glyph_runs: usize,
    /// Number of supplied glyph IDs.
    pub glyphs: usize,
    /// Number of focus rings.
    pub focus_rings: usize,
    /// Number of native slots (host-rendered; omitted from the software bitmap).
    pub native_slots: usize,
    /// Number of transform operations (push+pop); 0 for v1 lists.
    pub transform_ops: usize,
    /// Number of opacity operations (push+pop); 0 for v1 lists.
    pub opacity_ops: usize,
}

/// Implementation of 9D `Renderer` that validates and resolves the initial
/// Android Canvas subset without changing Layout IR or DisplayList v1.
pub struct AndroidCanvasRenderer<'a> {
    theme: &'a Theme,
    pipeline: &'a TextPipeline,
    target: PixelTarget,
    density: DensityRatio,
    focus: Option<NodeId>,
    ops: Vec<CanvasOp>,
    clip_stack: Vec<NodeId>,
    transform_stack: Vec<(NodeId, i64, i64)>,
    opacity_stack: Vec<(NodeId, u32)>,
    scoped_offset_x: i64,
    scoped_offset_y: i64,
    counts: CanvasCounts,
    clear_argb: u32,
    focus_stroke_width_lu: i32,
    display_list_hash: Option<String>,
    presented: bool,
    failure: Option<String>,
}

impl std::fmt::Debug for AndroidCanvasRenderer<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AndroidCanvasRenderer")
            .field("theme", self.theme.id())
            .field("target", &self.target)
            .field("density", &self.density)
            .field("ops", &self.ops.len())
            .field("presented", &self.presented)
            .finish_non_exhaustive()
    }
}

impl<'a> AndroidCanvasRenderer<'a> {
    /// Creates a renderer for one Android View/Bitmap target.
    ///
    /// # Errors
    ///
    /// Fails closed when the selected host theme has no surface or border-width
    /// token; no Android/platform fallback is substituted.
    pub fn new(
        theme: &'a Theme,
        pipeline: &'a TextPipeline,
        target: PixelTarget,
    ) -> Result<Self, RenderError> {
        let clear_argb = theme
            .color(&TokenId::new(color_tokens::SURFACE))
            .map(argb)
            .map_err(|_| RenderError::MissingCapability("android_theme_surface_token"))?;
        let focus_stroke_width_lu = theme
            .shape(&TokenId::new(shape_tokens::BORDER_WIDTH))
            .map(Lu::raw)
            .map_err(|_| RenderError::MissingCapability("android_theme_border_width_token"))?;
        if focus_stroke_width_lu <= 0 {
            return Err(RenderError::MissingCapability(
                "android_theme_border_width_value",
            ));
        }
        Ok(Self {
            theme,
            pipeline,
            target,
            density: DensityRatio::ONE,
            focus: None,
            ops: Vec::new(),
            clip_stack: Vec::new(),
            transform_stack: Vec::new(),
            opacity_stack: Vec::new(),
            scoped_offset_x: 0,
            scoped_offset_y: 0,
            counts: CanvasCounts::default(),
            clear_argb,
            focus_stroke_width_lu,
            display_list_hash: None,
            presented: false,
            failure: None,
        })
    }

    /// The validated operations in canonical display-list order.
    #[cfg(test)]
    #[must_use]
    pub fn operations(&self) -> &[CanvasOp] {
        &self.ops
    }

    /// Summary counters for verification and capture metadata.
    #[cfg(test)]
    #[must_use]
    pub const fn counts(&self) -> CanvasCounts {
        self.counts
    }

    /// Stable FNV-1a-64 palette fingerprint including theme identity.
    #[must_use]
    pub fn theme_palette_hash(&self) -> String {
        let mut canonical = self.theme.id().0.as_bytes().to_vec();
        for (token, color) in self.theme.color_tokens() {
            canonical.extend_from_slice(token.0.as_bytes());
            canonical.extend_from_slice(&[color.r, color.g, color.b, color.a]);
        }
        canonical.extend_from_slice(shape_tokens::BORDER_WIDTH.as_bytes());
        canonical.extend_from_slice(&self.focus_stroke_width_lu.to_le_bytes());
        format!("fnv1a64:{:016x}", fnv1a64(&canonical))
    }

    /// Structured detail for the most recent fail-closed result.
    #[must_use]
    pub fn failure(&self) -> Option<&str> {
        self.failure.as_deref()
    }

    /// Serializes a complete, validated frame packet consumed by the Android
    /// Canvas/Bitmap dispatcher. The packet contains no source text to reshape.
    pub fn to_json(&self, list: &DisplayList) -> Result<String, RenderError> {
        if !self.presented {
            return Err(RenderError::MissingCapability(
                "android_frame_not_presented",
            ));
        }
        let display_list_hash =
            self.display_list_hash
                .as_deref()
                .ok_or(RenderError::MissingCapability(
                    "android_display_list_not_painted",
                ))?;
        let theme_palette_hash = self.theme_palette_hash();
        let mut out = String::new();
        out.push_str("{\"schema\":\"nexa.android.canvas-frame/1\",\"viewport\":{");
        let _ = write!(
            out,
            "\"width_px\":{},\"height_px\":{},\"width_lu\":{},\"height_lu\":{}",
            self.target.width_px,
            self.target.height_px,
            list.viewport.width_raw,
            list.viewport.height_raw
        );
        out.push_str("},\"density\":{");
        let _ = write!(
            out,
            "\"num\":{},\"den\":{}",
            self.density.num, self.density.den
        );
        out.push_str("},\"theme\":{");
        out.push_str("\"id\":");
        write_json_string(&mut out, self.theme.id().0.as_str());
        out.push_str(",\"palette_hash\":");
        write_json_string(&mut out, &theme_palette_hash);
        let _ = write!(
            out,
            ",\"clear_argb\":{},\"focus_stroke_width_lu\":{},\"composite\":\"source-over\"",
            self.clear_argb, self.focus_stroke_width_lu
        );
        out.push_str("},\"metrics_id\":");
        write_json_string(&mut out, &list.viewport.metrics_id);
        let _ = write!(out, ",\"list_version\":{}", list.list_version);
        out.push_str(",\"display_list_hash\":");
        write_json_string(&mut out, display_list_hash);
        out.push_str(",\"counts\":{");
        let _ = write!(
            out,
                        "\"commands\":{},\"fills\":{},\"clip_ops\":{},\"glyph_runs\":{},\"glyphs\":{},\"focus_rings\":{},\"native_slots\":{},\"transform_ops\":{},\"opacity_ops\":{}",
            self.counts.commands,
            self.counts.fills,
            self.counts.clip_ops,
            self.counts.glyph_runs,
            self.counts.glyphs,
            self.counts.focus_rings,
            self.counts.native_slots,
            self.counts.transform_ops,
            self.counts.opacity_ops
        );
        out.push_str("},\"ops\":[");
        for (index, op) in self.ops.iter().enumerate() {
            if index > 0 {
                out.push(',');
            }
            write_op_json(&mut out, op);
        }
        out.push_str("],\"diagnostics\":[");
        if self.counts.native_slots > 0 {
            write_json_string(
                &mut out,
                "native slots are host-owned and are not included in the software Bitmap capture",
            );
        }
        out.push_str("]}");
        Ok(out)
    }

    fn resolve_color(&mut self, token: &nexa_ui::graphics::TokenId) -> Result<u32, RenderError> {
        self.theme.color(token).map(argb).map_err(|_| {
            let detail = format!("unresolved theme color token `{}`", token.0);
            self.failure = Some(detail);
            RenderError::MissingCapability("unresolved_theme_color_token")
        })
    }

    fn unsupported(&mut self, command: &'static str) -> RenderError {
        self.failure = Some(format!(
            "unsupported visible Android Canvas command: {command}"
        ));
        RenderError::MissingCapability(command)
    }
}

impl Renderer for AndroidCanvasRenderer<'_> {
    fn capabilities(&self) -> Capabilities {
        Capabilities {
            draw_text: true,
            clip: true,
            native_slots: true,
            focus_indicator: true,
        }
    }

    fn begin_frame(
        &mut self,
        density: DensityRatio,
        focus: Option<&NodeId>,
    ) -> Result<(), RenderError> {
        if density.num <= 0 || density.den <= 0 {
            self.failure = Some(format!(
                "invalid density ratio {}/{}",
                density.num, density.den
            ));
            return Err(RenderError::MissingCapability("invalid_android_density"));
        }
        if self.target.width_px <= 0 || self.target.height_px <= 0 {
            self.failure = Some("zero-sized Android Canvas target".to_owned());
            return Err(RenderError::MissingCapability("zero_sized_android_target"));
        }
        self.density = density;
        self.focus = focus.cloned();
        self.ops.clear();
        self.clip_stack.clear();
        self.counts = CanvasCounts::default();
        self.transform_stack.clear();
        self.opacity_stack.clear();
        self.scoped_offset_x = 0;
        self.scoped_offset_y = 0;
        self.display_list_hash = None;
        self.failure = None;
        self.presented = false;
        Ok(())
    }

    fn paint(&mut self, list: &DisplayList) -> Result<(), RenderError> {
        if list.list_version != 1 && list.list_version != 2 {
            self.failure = Some(format!(
                "unsupported DisplayList version {}",
                list.list_version
            ));
            return Err(RenderError::MissingCapability(
                "android_display_list_version",
            ));
        }
        if list.viewport.metrics_id != self.pipeline.metrics_id().0 {
            return Err(RenderError::MetricsIdMismatch {
                expected: list.viewport.metrics_id.clone(),
                actual: self.pipeline.metrics_id().0.clone(),
            });
        }
        self.display_list_hash = Some(format!(
            "fnv1a64:{:016x}",
            fnv1a64(list.to_json().as_bytes())
        ));
        self.counts.commands = list.commands.len();

        for command in &list.commands {
            match command {
                Command::FillRect { node, rect, paint } => {
                    let color = self.resolve_color(paint)?;
                    self.ops.push(CanvasOp::FillRect {
                        node: node.to_string(),
                        rect: frame_to_px(*rect, self.density),
                        argb: color,
                        token: paint.0.clone(),
                    });
                    self.counts.fills += 1;
                }
                Command::PushClip { node, rect } => {
                    self.clip_stack.push(node.clone());
                    self.ops.push(CanvasOp::PushClip {
                        node: node.to_string(),
                        rect: frame_to_px(*rect, self.density),
                    });
                    self.counts.clip_ops += 1;
                }
                Command::PopClip { node } => {
                    match self.clip_stack.pop() {
                        Some(open) if open == *node => {}
                        _ => {
                            self.failure =
                                Some(format!("unbalanced or mismatched clip PopClip for {node}"));
                            return Err(RenderError::MissingCapability("android_clip_balance"));
                        }
                    }
                    self.ops.push(CanvasOp::PopClip {
                        node: node.to_string(),
                    });
                    self.counts.clip_ops += 1;
                }
                Command::DrawText {
                    node,
                    frame,
                    paint,
                    shaped,
                    ..
                } => {
                    if shaped.metrics_id.0 != list.viewport.metrics_id {
                        return Err(RenderError::MetricsIdMismatch {
                            expected: list.viewport.metrics_id.clone(),
                            actual: shaped.metrics_id.0.clone(),
                        });
                    }
                    let color = self.resolve_color(paint)?;
                    let font_size_lu = match font_size_lu(self.pipeline, shaped) {
                        Ok(Some(size)) => size,
                        Ok(None) => continue, // canonical empty-string shape
                        Err(reason) => {
                            self.failure = Some(reason.to_owned());
                            return Err(RenderError::MissingCapability("android_shaped_font_size"));
                        }
                    };
                    for line in &shaped.lines {
                        for run in &line.runs {
                            let Some(face) = self.pipeline.stack().faces().get(run.face as usize)
                            else {
                                self.failure = Some(format!(
                                    "font face index {} is outside the bundled stack",
                                    run.face
                                ));
                                return Err(RenderError::MissingCapability("android_font_face"));
                            };
                            let mut glyph_ids = Vec::with_capacity(run.glyphs.len());
                            let mut positions_lu = Vec::with_capacity(run.glyphs.len() * 2);
                            for glyph in &run.glyphs {
                                let x = i64::from(frame.x.raw()) + i64::from(glyph.x.raw());
                                let y = i64::from(frame.y.raw())
                                    + i64::from(line.baseline_y.raw())
                                    + i64::from(glyph.y.raw());
                                let (Ok(x), Ok(y)) = (i32::try_from(x), i32::try_from(y)) else {
                                    self.failure =
                                        Some("absolute glyph position overflow".to_owned());
                                    return Err(RenderError::MissingCapability(
                                        "android_glyph_position",
                                    ));
                                };
                                glyph_ids.push(glyph.id);
                                positions_lu.push(x);
                                positions_lu.push(y);
                            }
                            self.ops.push(CanvasOp::DrawGlyphs {
                                node: node.to_string(),
                                frame_px: frame_to_px(*frame, self.density),
                                face: run.face as usize,
                                font_asset: font_asset_name(face.slot.as_str(), face.weight),
                                font_sha256: face.sha256.clone(),
                                font_size_lu: font_size_lu.raw(),
                                argb: color,
                                glyph_ids,
                                positions_lu,
                                token: paint.0.clone(),
                            });
                            self.counts.glyph_runs += 1;
                            self.counts.glyphs += run.glyphs.len();
                        }
                    }
                }
                Command::FocusIndicator { node, rect, paint } => {
                    if self.focus.as_ref() != Some(node) {
                        self.failure = Some(format!(
                            "DisplayList focus indicator {node} disagrees with begin_frame focus"
                        ));
                        return Err(RenderError::MissingCapability("android_focus_mismatch"));
                    }
                    let color = self.resolve_color(paint)?;
                    self.ops.push(CanvasOp::FocusRing {
                        node: node.to_string(),
                        rect: frame_to_px(*rect, self.density),
                        argb: color,
                        stroke_width_lu: self.focus_stroke_width_lu,
                        token: paint.0.clone(),
                    });
                    self.counts.focus_rings += 1;
                }
                Command::PresentNativeLeaf {
                    node,
                    slot_kind,
                    rect,
                } => {
                    let translated = translate_rect(
                        *rect,
                        self.scoped_offset_x,
                        self.scoped_offset_y,
                    );
                    self.native_slot(node, *slot_kind, translated)?
                }
                Command::PushTransform {
                    node,
                    offset_x_lu,
                    offset_y_lu,
                } => {
                    let prev_x = self.scoped_offset_x;
                    let prev_y = self.scoped_offset_y;
                    self.scoped_offset_x = self
                        .scoped_offset_x
                        .saturating_add(i64::from(*offset_x_lu));
                    self.scoped_offset_y = self
                        .scoped_offset_y
                        .saturating_add(i64::from(*offset_y_lu));
                    // Push the base offsets so a matching pop restores them.
                    self.transform_stack.push((node.clone(), prev_x, prev_y));
                    self.ops.push(CanvasOp::PushTransform {
                        node: node.to_string(),
                        dx_px: dx_to_px(*offset_x_lu, self.density),
                        dy_px: dx_to_px(*offset_y_lu, self.density),
                    });
                    self.counts.transform_ops += 1;
                }
                Command::PopTransform { node } => {
                    match self.transform_stack.pop() {
                        Some((open, base_x, base_y)) if open == *node => {
                            self.scoped_offset_x = base_x;
                            self.scoped_offset_y = base_y;
                        }
                        _ => {
                            self.failure = Some(format!(
                                "unbalanced or mismatched transform PopTransform for {node}"
                            ));
                            return Err(RenderError::MissingCapability(
                                "android_transform_balance",
                            ));
                        }
                    }
                    self.ops.push(CanvasOp::PopTransform {
                        node: node.to_string(),
                    });
                    self.counts.transform_ops += 1;
                }
                Command::PushOpacity {
                    node,
                    opacity_permille,
                } => {
                    if *opacity_permille > 1000 {
                        self.failure = Some(format!(
                            "opacity permille {opacity_permille} out of range for {node}"
                        ));
                        return Err(RenderError::MissingCapability("android_opacity_range"));
                    }
                    let parent = self
                        .opacity_stack
                        .last()
                        .map(|(_, p)| *p)
                        .unwrap_or(1000);
                    let effective = u32::try_from(
                        (u64::from(parent) * u64::from(*opacity_permille)) / 1000,
                    )
                    .unwrap_or_default();
                    self.opacity_stack.push((node.clone(), effective));
                    self.ops.push(CanvasOp::PushOpacity {
                        node: node.to_string(),
                        opacity_permille: effective,
                    });
                    self.counts.opacity_ops += 1;
                }
                Command::PopOpacity { node } => {
                    match self.opacity_stack.pop() {
                        Some((open, _)) if open == *node => {}
                        _ => {
                            self.failure = Some(format!(
                                "unbalanced or mismatched opacity PopOpacity for {node}"
                            ));
                            return Err(RenderError::MissingCapability("android_opacity_balance"));
                        }
                    }
                    self.ops.push(CanvasOp::PopOpacity {
                        node: node.to_string(),
                    });
                    self.counts.opacity_ops += 1;
                }
                Command::TextPlaceholder { .. } => {
                    return Err(self.unsupported("android_text_placeholder"));
                }
                Command::DrawImagePlaceholder { .. } => {
                    return Err(self.unsupported("android_image_placeholder"));
                }
            }
        }
        if !self.clip_stack.is_empty() {
            self.failure = Some(format!(
                "{} clips remained open at frame end",
                self.clip_stack.len()
            ));
            return Err(RenderError::MissingCapability("android_clip_balance"));
        }
        if !self.transform_stack.is_empty() {
            self.failure = Some(format!(
                "{} transform scopes remained open at frame end",
                self.transform_stack.len()
            ));
            return Err(RenderError::MissingCapability("android_transform_balance"));
        }
        if !self.opacity_stack.is_empty() {
            self.failure = Some(format!(
                "{} opacity scopes remained open at frame end",
                self.opacity_stack.len()
            ));
            return Err(RenderError::MissingCapability("android_opacity_balance"));
        }
        Ok(())
    }

    fn present(&mut self) -> Result<(), RenderError> {
        if self.display_list_hash.is_none() {
            return Err(RenderError::MissingCapability(
                "android_present_without_paint",
            ));
        }
        if !self.clip_stack.is_empty() {
            return Err(RenderError::MissingCapability("android_clip_balance"));
        }
        if !self.transform_stack.is_empty() {
            return Err(RenderError::MissingCapability("android_transform_balance"));
        }
        if !self.opacity_stack.is_empty() {
            return Err(RenderError::MissingCapability("android_opacity_balance"));
        }
        self.presented = true;
        Ok(())
    }

    fn native_slot(
        &mut self,
        node: &NodeId,
        kind: NativeSlotKind,
        rect: Rect,
    ) -> Result<(), RenderError> {
        if !self.capabilities().native_slots {
            return Err(RenderError::MissingCapability("android_native_slots"));
        }
        self.ops.push(CanvasOp::NativeSlot {
            node: node.to_string(),
            kind,
            rect: frame_to_px(rect, self.density),
            rect_lu: rect,
        });
        self.counts.native_slots += 1;
        Ok(())
    }
}

/// Applies the cumulative scope translation (in LU) to a rect, clamping by
/// `i32` saturation. Used for native slots, whose position is not canvas-
/// translated by the dispatcher.
fn translate_rect(rect: Rect, dx_lu: i64, dy_lu: i64) -> Rect {
    fn add(v: Lu, d: i64) -> Lu {
        Lu::from_raw(i32::try_from(i64::from(v.raw()) + d).unwrap_or(if d >= 0 {
            i32::MAX
        } else {
            i32::MIN
        }))
    }
    Rect {
        x: add(rect.x, dx_lu),
        y: add(rect.y, dy_lu),
        width: rect.width,
        height: rect.height,
    }
}

/// Exact integer LU→px conversion for a translation offset.
fn dx_to_px(offset_lu: i32, density: DensityRatio) -> i32 {
    i32::try_from(lu_to_px(Lu::from_raw(offset_lu), density)).unwrap_or(if offset_lu >= 0 {
        i32::MAX
    } else {
        i32::MIN
    })
}

/// Reconstructs the raster size from 9E's exact measured line height and the
/// active typography table. It does not read `Scene::Content::Text::role` or
/// reshape source text. The versioned metrics identity and height/line_count
/// must identify exactly one size; future ambiguity fails closed.
fn font_size_lu(pipeline: &TextPipeline, shaped: &ShapedText) -> Result<Option<Lu>, &'static str> {
    if shaped.line_count == 0 {
        return if shaped.lines.is_empty() && shaped.height == Lu::ZERO {
            Ok(None)
        } else {
            Err("empty ShapedText has inconsistent line data")
        };
    }
    if shaped.line_count as usize != shaped.lines.len() || shaped.height.raw() <= 0 {
        return Err("ShapedText line count/height is inconsistent");
    }
    let line_count =
        i32::try_from(shaped.line_count).map_err(|_| "ShapedText line count overflows")?;
    if shaped.height.raw() % line_count != 0 {
        return Err("ShapedText height is not an integral number of line heights");
    }
    let line_height = shaped.height.raw() / line_count;
    let table = pipeline.typography();
    let mut candidates = [TextRole::Body, TextRole::Heading, TextRole::Caption]
        .into_iter()
        .map(|role| table.role(role))
        .filter(|role| role.line_height_lu().raw() == line_height)
        .map(|role| role.size_lu.raw())
        .collect::<Vec<_>>();
    candidates.sort_unstable();
    candidates.dedup();
    match candidates.as_slice() {
        [size] if *size > 0 => Ok(Some(Lu::from_raw(*size))),
        [] => Err("ShapedText line height does not identify a typography-table size"),
        _ => Err("ShapedText line height ambiguously identifies typography-table sizes"),
    }
}

/// Stable Android asset basename matching the vendored font inventory.
#[must_use]
pub fn font_asset_name(slot: &str, weight: u16) -> String {
    let style = match weight {
        400 => "400",
        600 => "600",
        other => return format!("fonts/unsupported-{slot}-{other}.ttf"),
    };
    format!("fonts/nexa-{slot}-{style}.ttf")
}

/// Converts straight-alpha 8-bit sRGB to Android's canonical ARGB integer.
#[must_use]
pub const fn argb(color: Rgba8) -> u32 {
    ((color.a as u32) << 24) | ((color.r as u32) << 16) | ((color.g as u32) << 8) | color.b as u32
}

/// Stable, implementation-independent FNV-1a-64 used only for capture
/// fingerprints (not for identity, security, or a parity claim).
#[must_use]
pub fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf29ce484222325_u64;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

fn write_op_json(out: &mut String, op: &CanvasOp) {
    match op {
        CanvasOp::FillRect {
            node,
            rect,
            argb,
            token,
        } => {
            out.push_str("{\"op\":\"fill_rect\",\"node\":");
            write_json_string(out, node);
            out.push_str(",\"rect_px\":");
            write_rect_px(out, *rect);
            let _ = write!(out, ",\"argb\":{argb},\"token\":");
            write_json_string(out, token);
            out.push('}');
        }
        CanvasOp::PushClip { node, rect } => {
            out.push_str("{\"op\":\"push_clip\",\"node\":");
            write_json_string(out, node);
            out.push_str(",\"rect_px\":");
            write_rect_px(out, *rect);
            out.push('}');
        }
        CanvasOp::PopClip { node } => {
            out.push_str("{\"op\":\"pop_clip\",\"node\":");
            write_json_string(out, node);
            out.push('}');
        }
        CanvasOp::DrawGlyphs {
            node,
            frame_px,
            face,
            font_asset,
            font_sha256,
            font_size_lu,
            argb,
            glyph_ids,
            positions_lu,
            token,
        } => {
            out.push_str("{\"op\":\"draw_glyphs\",\"node\":");
            write_json_string(out, node);
            out.push_str(",\"frame_px\":");
            write_rect_px(out, *frame_px);
            let _ = write!(
                out,
                ",\"face\":{face},\"font_size_lu\":{font_size_lu},\"argb\":{argb},\"glyph_ids\":["
            );
            for (index, glyph) in glyph_ids.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                let _ = write!(out, "{glyph}");
            }
            out.push_str("],\"positions_lu\":[");
            for (index, position) in positions_lu.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                let _ = write!(out, "{position}");
            }
            out.push_str("],\"font_asset\":");
            write_json_string(out, font_asset);
            out.push_str(",\"font_sha256\":");
            write_json_string(out, font_sha256);
            out.push_str(",\"token\":");
            write_json_string(out, token);
            out.push('}');
        }
        CanvasOp::FocusRing {
            node,
            rect,
            argb,
            stroke_width_lu,
            token,
        } => {
            out.push_str("{\"op\":\"focus_ring\",\"node\":");
            write_json_string(out, node);
            out.push_str(",\"rect_px\":");
            write_rect_px(out, *rect);
            let _ = write!(
                out,
                ",\"argb\":{argb},\"stroke_width_lu\":{stroke_width_lu},\"token\":"
            );
            write_json_string(out, token);
            out.push('}');
        }
        CanvasOp::PushTransform { node, dx_px, dy_px } => {
            out.push_str("{\"op\":\"push_transform\",\"node\":");
            write_json_string(out, node);
            let _ = write!(out, ",\"dx_px\":{dx_px},\"dy_px\":{dy_px}}}");
        }
        CanvasOp::PopTransform { node } => {
            out.push_str("{\"op\":\"pop_transform\",\"node\":");
            write_json_string(out, node);
            out.push('}');
        }
        CanvasOp::PushOpacity {
            node,
            opacity_permille,
        } => {
            out.push_str("{\"op\":\"push_opacity\",\"node\":");
            write_json_string(out, node);
            let _ = write!(out, ",\"opacity_permille\":{opacity_permille}}}");
        }
        CanvasOp::PopOpacity { node } => {
            out.push_str("{\"op\":\"pop_opacity\",\"node\":");
            write_json_string(out, node);
            out.push('}');
        }
        CanvasOp::NativeSlot {
            node,
            kind,
            rect,
            rect_lu,
        } => {
            out.push_str("{\"op\":\"native_slot\",\"node\":");
            write_json_string(out, node);
            out.push_str(",\"kind\":");
            write_json_string(out, kind.as_str());
            out.push_str(",\"rect_px\":");
            write_rect_px(out, *rect);
            let _ = write!(
                out,
                ",\"rect_lu\":[{},{},{},{}]}}",
                rect_lu.x.raw(),
                rect_lu.y.raw(),
                rect_lu.width.raw(),
                rect_lu.height.raw()
            );
        }
    }
}

fn write_rect_px(out: &mut String, rect: DeviceRect) {
    let right = rect.x.saturating_add(rect.width);
    let bottom = rect.y.saturating_add(rect.height);
    let _ = write!(out, "[{}, {}, {}, {}]", rect.x, rect.y, right, bottom);
}

fn write_json_string(out: &mut String, value: &str) {
    out.push('"');
    for character in value.chars() {
        match character {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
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
mod tests {
    use nexa_ui::graphics::{Theme, TokenId, color_tokens};
    use nexa_ui::layout::{
        Direction, Lu, NodeId, Rect, TextDirection, TextMetrics, TextRequest, TextRole,
    };
    use nexa_ui::render::display_list::{Command, DisplayList, DisplayListViewport};
    use nexa_ui::render::renderer::Renderer;
    use nexa_ui::render::scene::NativeSlotKind;
    use nexa_ui::text::{FontScale, FontStack, TextPipeline};

    use super::{
        AndroidCanvasRenderer, CanvasOp, DensityRatio, PixelTarget, argb, font_asset_name,
        font_size_lu, frame_to_px,
    };

    fn fixture() -> (Theme, TextPipeline, DisplayList, NodeId, Rect) {
        let pipeline = TextPipeline::bundled(FontScale::One).expect("bundled pipeline");
        let shaped = pipeline
            .shape(TextRequest {
                utf8: "Pixels",
                role: TextRole::Body,
                direction: TextDirection::Ltr,
                max_width: None,
                metrics: pipeline.metrics_id(),
            })
            .expect("shape fixture");
        let id = NodeId::synthetic_root();
        let frame = Rect {
            x: Lu::from_raw(64),
            y: Lu::from_raw(128),
            width: Lu::from_raw(2_048),
            height: Lu::from_raw(2_048),
        };
        let list = DisplayList {
            list_version: 1,
            viewport: DisplayListViewport {
                width_raw: 20_480,
                height_raw: 20_480,
                dir: Direction::Ltr,
                metrics_id: pipeline.metrics_id().0.clone(),
            },
            commands: vec![
                Command::FillRect {
                    node: id.clone(),
                    rect: frame,
                    paint: TokenId::new(color_tokens::SURFACE),
                },
                Command::PushClip {
                    node: id.clone(),
                    rect: frame,
                },
                Command::DrawText {
                    node: id.clone(),
                    frame,
                    text: "Pixels".to_owned(),
                    dir: Direction::Ltr,
                    paint: TokenId::new(color_tokens::ON_SURFACE),
                    shaped,
                },
                Command::PopClip { node: id.clone() },
                Command::FocusIndicator {
                    node: id.clone(),
                    rect: frame,
                    paint: TokenId::new(color_tokens::FOCUS_RING),
                },
                Command::PresentNativeLeaf {
                    node: id.clone(),
                    slot_kind: NativeSlotKind::TextInput,
                    rect: frame,
                },
            ],
            diagnostics: Vec::new(),
        };
        (Theme::light(), pipeline, list, id, frame)
    }

    #[test]
    fn consumes_ordered_9d_commands_resolves_tokens_and_preserves_glyphs() {
        let (theme, pipeline, list, id, frame) = fixture();
        let mut renderer = AndroidCanvasRenderer::new(
            &theme,
            &pipeline,
            PixelTarget {
                width_px: 320,
                height_px: 320,
            },
        )
        .expect("theme tokens");
        let density = DensityRatio::new(3, 2);
        renderer.begin_frame(density, Some(&id)).expect("begin");
        renderer.paint(&list).expect("paint");
        renderer.present().expect("present");

        assert_eq!(renderer.counts().commands, 6);
        assert_eq!(renderer.counts().fills, 1);
        assert_eq!(renderer.counts().clip_ops, 2);
        assert_eq!(renderer.counts().glyph_runs, 1);
        assert_eq!(renderer.counts().glyphs, 6);
        assert_eq!(renderer.counts().focus_rings, 1);
        assert_eq!(renderer.counts().native_slots, 1);
        assert!(matches!(
            renderer.operations()[0],
            CanvasOp::FillRect { .. }
        ));
        assert!(matches!(
            renderer.operations()[1],
            CanvasOp::PushClip { .. }
        ));
        assert!(matches!(
            renderer.operations()[2],
            CanvasOp::DrawGlyphs { .. }
        ));
        assert!(matches!(renderer.operations()[3], CanvasOp::PopClip { .. }));
        assert!(matches!(
            renderer.operations()[4],
            CanvasOp::FocusRing { .. }
        ));
        assert!(matches!(
            renderer.operations()[5],
            CanvasOp::NativeSlot { .. }
        ));
        let CanvasOp::DrawGlyphs {
            frame_px,
            face,
            font_asset,
            font_size_lu,
            argb: text_argb,
            glyph_ids,
            positions_lu,
            ..
        } = &renderer.operations()[2]
        else {
            unreachable!("operation order asserted above")
        };
        assert_eq!(*frame_px, frame_to_px(frame, density));
        assert_eq!(*face, 0);
        assert_eq!(font_asset, "fonts/nexa-sans-latin-400.ttf");
        assert_eq!(*font_size_lu, 1_024);
        assert_eq!(glyph_ids.len(), 6);
        assert_eq!(positions_lu.len(), glyph_ids.len() * 2);
        assert_eq!(
            *text_argb,
            argb(
                theme
                    .color(&TokenId::new(color_tokens::ON_SURFACE))
                    .unwrap()
            )
        );

        let CanvasOp::FocusRing {
            stroke_width_lu,
            argb: focus_argb,
            ..
        } = &renderer.operations()[4]
        else {
            unreachable!("operation order asserted above")
        };
        assert_eq!(*stroke_width_lu, 64);
        assert_eq!(
            *focus_argb,
            argb(
                theme
                    .color(&TokenId::new(color_tokens::FOCUS_RING))
                    .unwrap()
            )
        );
        let json = renderer.to_json(&list).expect("frame packet");
        assert!(json.contains("\"schema\":\"nexa.android.canvas-frame/1\""));
        assert!(json.contains("\"focus_stroke_width_lu\":64"));
        assert!(json.contains("\"display_list_hash\":\"fnv1a64:"));
        assert!(!json.contains("Pixels"));
    }

    #[test]
    fn focus_indicator_must_match_the_frame_focus() {
        let (theme, pipeline, list, _id, _) = fixture();
        let mut renderer = AndroidCanvasRenderer::new(
            &theme,
            &pipeline,
            PixelTarget {
                width_px: 320,
                height_px: 320,
            },
        )
        .expect("theme tokens");
        renderer
            .begin_frame(DensityRatio::ONE, None)
            .expect("begin");
        assert!(renderer.paint(&list).is_err());
        assert!(
            renderer
                .failure()
                .expect("focus mismatch diagnostic")
                .contains("disagrees with begin_frame focus")
        );
    }

    #[test]
    fn mismatched_clips_and_visible_placeholders_fail_closed() {
        let (theme, pipeline, mut list, id, frame) = fixture();
        list.commands = vec![Command::PopClip { node: id.clone() }];
        let mut renderer = AndroidCanvasRenderer::new(
            &theme,
            &pipeline,
            PixelTarget {
                width_px: 320,
                height_px: 320,
            },
        )
        .unwrap();
        renderer.begin_frame(DensityRatio::ONE, None).unwrap();
        assert!(renderer.paint(&list).is_err());
        assert!(renderer.failure().unwrap().contains("unbalanced"));

        list.commands = vec![Command::TextPlaceholder {
            node: id,
            rect: frame,
            reason: "test placeholder".to_owned(),
        }];
        renderer.begin_frame(DensityRatio::ONE, None).unwrap();
        assert!(renderer.paint(&list).is_err());
        assert!(renderer.failure().unwrap().contains("unsupported visible"));
    }

    #[test]
    fn unresolved_paint_and_non_unique_font_size_fail_closed() {
        let (theme, pipeline, mut list, id, frame) = fixture();
        list.commands = vec![Command::FillRect {
            node: id.clone(),
            rect: frame,
            paint: TokenId::new("not-in-theme"),
        }];
        let mut renderer = AndroidCanvasRenderer::new(
            &theme,
            &pipeline,
            PixelTarget {
                width_px: 320,
                height_px: 320,
            },
        )
        .unwrap();
        renderer.begin_frame(DensityRatio::ONE, None).unwrap();
        assert!(renderer.paint(&list).is_err());
        assert!(
            renderer
                .failure()
                .unwrap()
                .contains("unresolved theme color token")
        );

        let mut shaped = pipeline
            .shape(TextRequest {
                utf8: "X",
                role: TextRole::Body,
                direction: TextDirection::Ltr,
                max_width: None,
                metrics: pipeline.metrics_id(),
            })
            .unwrap();
        shaped.height = Lu::from_raw(1);
        assert!(font_size_lu(&pipeline, &shaped).is_err());
    }

    #[test]
    fn font_assets_are_explicitly_limited_to_bundled_weights() {
        assert_eq!(
            font_asset_name("sans-latin", 400),
            "fonts/nexa-sans-latin-400.ttf"
        );
        assert_eq!(
            font_asset_name("sans-hebrew", 600),
            "fonts/nexa-sans-hebrew-600.ttf"
        );
        assert_eq!(
            font_asset_name("sans-thai", 500),
            "fonts/unsupported-sans-thai-500.ttf"
        );

        let faces = FontStack::bundled().expect("FontStack");
        let assets = nexa_ui::android::project::ANDROID_BUNDLED_FONT_ASSETS;
        assert_eq!(faces.faces().len(), assets.len());
        for (face, (_, asset)) in faces.faces().iter().zip(assets) {
            assert_eq!(
                font_asset_name(face.slot.as_str(), face.weight),
                asset,
                "asset order and name follow the 9E face stack"
            );
            assert_eq!(face.sha256.len(), 64);
        }
    }
}
