//! Deterministic SVG render device (Phase 10 10C, Workstream 3).
//!
//! Stage-⑤ `Renderer` (RENDERING_ARCHITECTURE §3.1) consuming the canonical
//! 9D [`DisplayList`] and emitting deterministic SVG XML — the last stage of
//! the pipeline *Nexa UI → UI AST → Layout IR → Vector Scene Graph → SVG*.
//!
//! Determinism (PREVIEW_ARCHITECTURE §6.2): geometry is emitted in integer
//! LU (1 LU = 1/64 dp, exactly the 9C fixed-point values — never
//! re-approximated), attributes are sorted, ids are numbered in command
//! order, all text is XML-escaped, and no timestamps are written. Identical
//! inputs produce byte-identical SVG.
//!
//! Honest approximations (documented in `docs/ui/SVG_PREVIEW.md`):
//! - `DrawText` renders Unicode text at the 9E shaped line baselines and run
//!   offsets with the role's nominal em size — glyph outlines are not
//!   embedded, so the viewer's font substitutes shapes. Line breaks and text
//!   positions come from the 9E shaped runs; text is never re-wrapped.
//! - `PresentNativeLeaf` cannot host a platform view inside SVG; the slot
//!   renders as a labelled dashed placeholder at the exact engine frame.

use std::collections::BTreeMap;

use nexa_ui::Node;
use nexa_ui::graphics::{Rgba8, Theme, TokenId};
use nexa_ui::layout::{
    self, Direction, LayoutMeasurements, Lu, MetricsId, NodeId, Rect, TextDirection, TextRequest,
    TextRole, Viewport,
};
use nexa_ui::render::{
    Capabilities, Command, DensityRatio, DisplayList, NativeSlotKind, RenderError, Renderer,
    SceneNode, TextBinding, build_scene, emit_display_list,
};
use nexa_ui::text::{FontScale, TextPipeline, TypographyTable};

use crate::provenance::Provenance;

/// Schema id of the SVG preview output (embedded in the provenance comment).
pub const SVG_PREVIEW_SCHEMA: &str = "nexa.preview.svg/v1";

/// Renderer options (presentation only — geometry comes from the display
/// list unchanged).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SvgOptions {
    /// Draw the provenance badge overlay (always on for preview artifacts;
    /// can be disabled only for embedding consumers).
    pub badge: bool,
    /// Draw layout visualization overlays (component bounds + kind labels).
    pub bounds: bool,
}

impl Default for SvgOptions {
    fn default() -> Self {
        Self {
            badge: true,
            bounds: false,
        }
    }
}

/// The SVG render device. Consume a [`DisplayList`] in canonical order via
/// [`Renderer::paint`], then read [`SvgRenderer::svg`].
#[derive(Debug)]
pub struct SvgRenderer {
    theme: Theme,
    metrics_id: String,
    /// Nominal em size (LU) per text node, from the 9E role metrics.
    role_sizes: BTreeMap<NodeId, Lu>,
    options: SvgOptions,
    provenance_json: String,
    badge_label: String,
    /// Output buffer for body elements (command order preserved).
    body: String,
    /// Collected `<clipPath>` definitions in push order.
    defs: Vec<(String, Rect)>,
    /// Open clip group depth (balances `</g>` at `present`).
    open_groups: usize,
    /// Viewport size (LU) recorded from the display list at `paint`.
    viewport_size: Option<(i32, i32)>,
    /// Layout visualization overlays collected at `paint` (bounds mode).
    bounds: Vec<String>,
}

impl SvgRenderer {
    /// Builds a device for the given theme and metrics identity. `metrics_id`
    /// must match the display list's viewport ([`RenderError::MetricsIdMismatch`]
    /// otherwise, RA §7.1).
    #[must_use]
    pub fn new(
        theme: Theme,
        metrics_id: impl Into<String>,
        role_sizes: BTreeMap<NodeId, Lu>,
        options: SvgOptions,
        provenance: &Provenance,
    ) -> Self {
        Self {
            theme,
            metrics_id: metrics_id.into(),
            role_sizes,
            options,
            provenance_json: provenance.to_json_string(),
            badge_label: format!("{} · {}", provenance.mode.badge(), provenance.mode.as_str()),
            body: String::new(),
            defs: Vec::new(),
            open_groups: 0,
            viewport_size: None,
            bounds: Vec::new(),
        }
    }

    /// Records one layout-visualization overlay (component bounds). Call
    /// before `paint` results are read; overlays render after the body in
    /// deterministic (caller-supplied) order.
    pub fn add_bounds_overlay(&mut self, kind: &str, rect: Rect, label: &str) {
        self.bounds.push(format!(
            "<rect fill=\"none\" data-kind=\"{}\" height=\"{}\" stroke=\"#7c4dff\" stroke-dasharray=\"2 2\" stroke-width=\"1\" width=\"{}\" x=\"{}\" y=\"{}\"/>\n<text fill=\"#7c4dff\" font-family=\"monospace\" font-size=\"9\" x=\"{}\" y=\"{}\">{}</text>\n",
            xml_escape_attr(kind),
            rect.height.raw(),
            rect.width.raw(),
            rect.x.raw(),
            rect.y.raw(),
            rect.x.raw() + 1,
            rect.y.raw() + 10,
            xml_escape_text(label)
        ));
    }

    /// The completed SVG document (call after [`Renderer::present`]).
    #[must_use]
    pub fn svg(&self) -> String {
        let mut out = String::new();
        out.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
        // Machine-readable provenance (PREVIEW_ARCHITECTURE §4.2: SVG
        // comment/element embedding — specified in docs/ui/SVG_PREVIEW.md).
        out.push_str("<!-- ");
        out.push_str(SVG_PREVIEW_SCHEMA);
        out.push_str(" nexa.preview.provenance/v1 ");
        out.push_str(&xml_escape_attr(&self.provenance_json));
        out.push_str(" -->\n");
        let (w, h) = self.viewport_size.unwrap_or((0, 0));
        // Root element: attributes in sorted order (§6.2).
        let mut attrs: Vec<(&str, String)> = vec![
            ("height", fmt_dp(h)),
            ("preserveAspectRatio", "none".to_string()),
            ("version", "1.1".to_string()),
            ("viewBox", format!("0 0 {w} {h}")),
            ("width", fmt_dp(w)),
            ("xmlns", "http://www.w3.org/2000/svg".to_string()),
        ];
        attrs.sort_by(|a, b| a.0.cmp(b.0));
        out.push_str("<svg");
        for (k, v) in &attrs {
            out.push(' ');
            out.push_str(k);
            out.push_str("=\"");
            out.push_str(&xml_escape_attr(v));
            out.push('"');
        }
        out.push_str(">\n");
        if !self.defs.is_empty() {
            out.push_str("<defs>\n");
            for (id, r) in &self.defs {
                out.push_str(&format!(
                    "<clipPath id=\"{id}\"><rect height=\"{}\" width=\"{}\" x=\"{}\" y=\"{}\"/></clipPath>\n",
                    r.height.raw(),
                    r.width.raw(),
                    r.x.raw(),
                    r.y.raw()
                ));
            }
            out.push_str("</defs>\n");
        }
        out.push_str(&self.body);
        if self.options.bounds && !self.bounds.is_empty() {
            out.push_str("<g id=\"layout-bounds\">\n");
            for line in &self.bounds {
                out.push_str(line);
            }
            out.push_str("</g>\n");
        }
        if self.options.badge {
            out.push_str(&self.badge_group(w, h));
        }
        out.push_str("</svg>\n");
        out
    }

    fn resolve_paint(&self, token: &TokenId) -> Rgba8 {
        self.theme
            .color(token)
            .unwrap_or(Rgba8::new(255, 0, 255, 255))
    }

    /// Placeholder box + label (error visualization, PREVIEW_ARCHITECTURE
    /// §4.4: dashed box, never a crash).
    fn placeholder(&mut self, rect: &Rect, kind: &str, label: &str) {
        self.body.push_str(&format!(
            "<rect fill=\"#00000008\" height=\"{}\" stroke=\"#666666\" stroke-dasharray=\"4 3\" stroke-width=\"1\" width=\"{}\" x=\"{}\" y=\"{}\"/>\n",
            rect.height.raw(),
            rect.width.raw(),
            rect.x.raw(),
            rect.y.raw()
        ));
        self.body.push_str(&format!(
            "<text fill=\"#666666\" font-family=\"monospace\" font-size=\"11\" x=\"{}\" y=\"{}\">{}</text>\n",
            rect.x.raw() + 3,
            rect.y.raw() + 14,
            xml_escape_text(&format!("[{kind}] {label}"))
        ));
    }

    /// Deterministic provenance chrome: a bottom-right pill.
    fn badge_group(&self, w: i32, h: i32) -> String {
        let label = &self.badge_label;
        let char_w = 8;
        let pad = 8;
        let box_w = (label.len() as i32) * char_w + 2 * pad;
        let box_h = 28;
        let x = (w - box_w).max(0);
        let y = (h - box_h).max(0);
        let mut out = String::new();
        out.push_str("<g id=\"provenance-badge\">\n");
        out.push_str(&format!(
            "<rect fill=\"#101010e8\" height=\"{box_h}\" rx=\"6\" width=\"{box_w}\" x=\"{x}\" y=\"{y}\"/>\n"
        ));
        out.push_str(&format!(
            "<text fill=\"#ffffff\" font-family=\"monospace\" font-size=\"14\" x=\"{}\" y=\"{}\">{}</text>\n",
            x + pad,
            y + 19,
            xml_escape_text(label)
        ));
        out.push_str("</g>\n");
        out
    }

    fn text_lines(
        &self,
        node: &NodeId,
        frame: &Rect,
        text: &str,
        shaped: &nexa_ui::text::ShapedText,
    ) -> Vec<TextLineSpan> {
        let size = self
            .role_sizes
            .get(node)
            .copied()
            .unwrap_or(Lu::from_raw(16 * 64));
        let bytes = text.as_bytes();
        // Cluster offsets of every glyph give each run's byte span in the
        // original string (9E positions; no re-shaping or re-wrapping).
        let mut out = Vec::new();
        for line in &shaped.lines {
            let mut runs = Vec::new();
            for run in &line.runs {
                let Some(first) = run.glyphs.first() else {
                    continue;
                };
                let x = frame.x.raw() + first.x.raw();
                let min_c = run.glyphs.iter().map(|g| g.cluster).min().unwrap_or(0) as usize;
                let max_c = run.glyphs.iter().map(|g| g.cluster).max().unwrap_or(0) as usize;
                let end = utf8_char_end(bytes, max_c);
                let slice = text.get(min_c..end).unwrap_or("");
                runs.push((x, slice.to_string()));
            }
            if runs.is_empty() {
                continue;
            }
            out.push(TextLineSpan {
                x: frame.x.raw(),
                y: frame.y.raw() + line.baseline_y.raw(),
                size: size.raw(),
                runs,
            });
        }
        out
    }
}

/// One text line of a `DrawText` command in SVG coordinates (LU).
struct TextLineSpan {
    #[allow(dead_code)]
    x: i32,
    y: i32,
    size: i32,
    runs: Vec<(i32, String)>,
}

fn utf8_char_end(bytes: &[u8], start: usize) -> usize {
    if start >= bytes.len() {
        return bytes.len();
    }
    let mut end = start + 1;
    while end < bytes.len() && (bytes[end] & 0xC0) == 0x80 {
        end += 1;
    }
    end
}

/// Exact decimal spelling of an LU value in dp (integer when divisible,
/// otherwise the exact 6-place fixed-point decimal — never rounded).
#[must_use]
pub fn fmt_dp(raw: i32) -> String {
    if raw % 64 == 0 {
        format!("{}", raw / 64)
    } else {
        let sign = if raw < 0 { "-" } else { "" };
        let v = i64::from(raw).unsigned_abs();
        format!("{sign}{}.{:06}", v / 64, (v % 64) * 15625)
    }
}

/// XML text escaping (full, per §6.2).
fn xml_escape_text(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c if (c as u32) < 0x20 && c != '\n' && c != '\t' => {
                out.push_str(&format!("&#x{:X};", c as u32));
            }
            c => out.push(c),
        }
    }
    out
}

/// XML attribute escaping (also used for the provenance comment body).
fn xml_escape_attr(s: &str) -> String {
    xml_escape_text(s)
        .replace('\n', "&#10;")
        .replace('\t', "&#9;")
}

impl Renderer for SvgRenderer {
    fn capabilities(&self) -> Capabilities {
        // SVG has no native view slots; everything else is representable.
        Capabilities {
            draw_text: true,
            clip: true,
            native_slots: false,
            focus_indicator: true,
        }
    }

    fn begin_frame(
        &mut self,
        _density: DensityRatio,
        _focus: Option<&NodeId>,
    ) -> Result<(), RenderError> {
        self.body.clear();
        self.defs.clear();
        self.open_groups = 0;
        self.viewport_size = None;
        Ok(())
    }

    fn paint(&mut self, list: &DisplayList) -> Result<(), RenderError> {
        if list.viewport.metrics_id != self.metrics_id {
            return Err(RenderError::MetricsIdMismatch {
                expected: self.metrics_id.clone(),
                actual: list.viewport.metrics_id.clone(),
            });
        }
        self.viewport_size = Some((list.viewport.width_raw, list.viewport.height_raw));
        for cmd in &list.commands {
            match cmd {
                Command::FillRect { rect, paint, .. } => {
                    let c = self.resolve_paint(paint);
                    self.body.push_str(&format!(
                        "<rect fill=\"{}\" height=\"{}\" width=\"{}\" x=\"{}\" y=\"{}\"/>\n",
                        rgba_hex(c),
                        rect.height.raw(),
                        rect.width.raw(),
                        rect.x.raw(),
                        rect.y.raw()
                    ));
                }
                Command::PushClip { rect, .. } => {
                    let n = self.defs.len();
                    let id = format!("clip-{n}");
                    self.defs.push((id.clone(), *rect));
                    self.body
                        .push_str(&format!("<g clip-path=\"url(#{id})\">\n"));
                    self.open_groups += 1;
                }
                Command::PopClip { .. } => {
                    self.body.push_str("</g>\n");
                    self.open_groups = self.open_groups.saturating_sub(1);
                }
                Command::DrawText {
                    node,
                    frame,
                    text,
                    paint,
                    shaped,
                    ..
                } => {
                    let c = self.resolve_paint(paint);
                    for line in self.text_lines(node, frame, text, shaped) {
                        for (x, run_text) in &line.runs {
                            self.body.push_str(&format!(
                                "<text fill=\"{}\" font-family=\"sans-serif\" font-size=\"{}\" x=\"{}\" y=\"{}\">{}</text>\n",
                                rgba_hex(c),
                                line.size,
                                x,
                                line.y,
                                xml_escape_text(run_text)
                            ));
                        }
                    }
                }
                Command::TextPlaceholder { rect, reason, .. } => {
                    self.placeholder(rect, "text-placeholder", reason);
                }
                Command::DrawImagePlaceholder {
                    rect,
                    source,
                    paint,
                    ..
                } => {
                    let c = self.resolve_paint(paint);
                    self.body.push_str(&format!(
                        "<rect fill=\"{}\" fill-opacity=\"0.25\" height=\"{}\" stroke-dasharray=\"4 3\" stroke=\"{}\" stroke-width=\"1\" width=\"{}\" x=\"{}\" y=\"{}\"/>\n",
                        rgba_hex(c),
                        rect.height.raw(),
                        rgba_hex(c),
                        rect.width.raw(),
                        rect.x.raw(),
                        rect.y.raw()
                    ));
                    self.body.push_str(&format!(
                        "<text fill=\"{}\" font-family=\"sans-serif\" font-size=\"12\" x=\"{}\" y=\"{}\">{}</text>\n",
                        rgba_hex(c),
                        rect.x.raw() + 4,
                        rect.y.raw() + 16,
                        xml_escape_text(&format!("[image {source}]"))
                    ));
                }
                Command::PresentNativeLeaf {
                    slot_kind, rect, ..
                } => {
                    // Documented approximation: SVG cannot host native views;
                    // the exact engine frame is preserved as a labelled slot.
                    let label = match slot_kind {
                        NativeSlotKind::TextInput => "native:text_input",
                    };
                    self.placeholder(rect, "native-slot", label);
                }
                Command::PushTransform {
                    offset_x_lu,
                    offset_y_lu,
                    ..
                } => {
                    // Documented approximation: static transform, no playback.
                    self.body.push_str(&format!(
                        "<!-- transition: transform dx={offset_x_lu} LU dy={offset_y_lu} LU (static approximation) -->\n"
                    ));
                    self.body.push_str(&format!(
                        "<g transform=\"translate({offset_x_lu},{offset_y_lu})\">\n"
                    ));
                    self.open_groups += 1;
                }
                Command::PopTransform { .. } => {
                    self.body.push_str("</g>\n");
                    self.open_groups = self.open_groups.saturating_sub(1);
                }
                Command::PushOpacity {
                    opacity_permille,
                    ..
                } => {
                    let opacity = *opacity_permille as f64 / 1000.0;
                    self.body.push_str(&format!(
                        "<!-- transition: opacity {opacity_permille} permille (static approximation) -->\n"
                    ));
                    self.body.push_str(&format!(
                        "<g opacity=\"{opacity:.3}\">\n"
                    ));
                    self.open_groups += 1;
                }
                Command::PopOpacity { .. } => {
                    self.body.push_str("</g>\n");
                    self.open_groups = self.open_groups.saturating_sub(1);
                }
                Command::FocusIndicator { rect, paint, .. } => {
                    let c = self.resolve_paint(paint);
                    self.body.push_str(&format!(
                        "<rect fill=\"none\" height=\"{}\" stroke=\"{}\" stroke-width=\"2\" width=\"{}\" x=\"{}\" y=\"{}\"/>\n",
                        rect.height.raw(),
                        rgba_hex(c),
                        rect.width.raw(),
                        rect.x.raw(),
                        rect.y.raw()
                    ));
                }
            }
        }
        Ok(())
    }

    fn present(&mut self) -> Result<(), RenderError> {
        while self.open_groups > 0 {
            self.body.push_str("</g>\n");
            self.open_groups -= 1;
        }
        Ok(())
    }

    fn native_slot(
        &mut self,
        _node: &NodeId,
        _kind: NativeSlotKind,
        _rect: Rect,
    ) -> Result<(), RenderError> {
        // `Capabilities::native_slots = false`: real native slots cannot be
        // hosted inside an SVG document (drawn as placeholders by `paint`).
        Err(RenderError::MissingCapability("native_slots"))
    }
}

fn rgba_hex(c: Rgba8) -> String {
    format!("#{:02x}{:02x}{:02x}{:02x}", c.r, c.g, c.b, c.a)
}

// ---------------------------------------------------------------------------
// Pipeline driver: committed UI state → 9C layout → 9D vector scene → SVG
// ---------------------------------------------------------------------------

/// True when `id` names a built-in theme (the only kind available until
/// OQ-GFX-02 lands).
#[must_use]
pub fn theme_exists(id: &str) -> bool {
    Theme::builtin(id).is_some()
}

/// The exact text-metrics identity this pipeline shapes and lays out with
/// (exact observability — no duplicated version literals).
#[must_use]
pub fn preview_metrics_id() -> String {
    let pipeline = TextPipeline::bundled(FontScale::One).expect("bundled text pipeline");
    pipeline.typography().metrics_id(pipeline.stack()).0
}

/// A deterministic error document: structural failure is surfaced explicitly
/// (PREVIEW_ARCHITECTURE §4.4) as a visible placeholder, never a crash and
/// never a silent empty output.
#[must_use]
pub fn error_document(
    message: &str,
    provenance: &Provenance,
    width_dp: i32,
    height_dp: i32,
) -> String {
    use nexa_ui::render::display_list::DisplayListViewport;
    let w = width_dp.max(1) * 64;
    let h = height_dp.max(1) * 64;
    let mut r = SvgRenderer::new(
        Theme::builtin("nexa-light").expect("theme"),
        preview_metrics_id(),
        BTreeMap::new(),
        SvgOptions::default(),
        provenance,
    );
    let _ = r.begin_frame(DensityRatio::ONE, None);
    let rect = Rect::new(
        Lu::ZERO,
        Lu::ZERO,
        Lu::from_raw(w.min(640)),
        Lu::from_raw(128),
    )
    .expect("positive rect");
    r.placeholder(&rect, "structural-error", message);
    // Stamp the requested viewport size (normally recorded at `paint`).
    let _ = r.paint(&DisplayList {
        list_version: nexa_ui::render::LIST_VERSION,
        viewport: DisplayListViewport {
            width_raw: w,
            height_raw: h,
            dir: Direction::Ltr,
            metrics_id: preview_metrics_id(),
        },
        commands: Vec::new(),
        diagnostics: Vec::new(),
    });
    let _ = r.present();
    r.svg()
}

/// A named device preset (closed set — PREVIEW_ARCHITECTURE §7 viewport
/// validation for Workstream 3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DevicePreset {
    /// Stable id accepted by [`parse_viewport`].
    pub id: &'static str,
    /// Human label.
    pub label: &'static str,
    /// Viewport width in dp.
    pub width_dp: i32,
    /// Viewport height in dp.
    pub height_dp: i32,
}

/// The closed device preset set.
pub const DEVICE_PRESETS: [DevicePreset; 4] = [
    DevicePreset {
        id: "phone-small",
        label: "Small phone (360x640dp)",
        width_dp: 360,
        height_dp: 640,
    },
    DevicePreset {
        id: "phone",
        label: "Phone (390x844dp)",
        width_dp: 390,
        height_dp: 844,
    },
    DevicePreset {
        id: "tablet",
        label: "Tablet (800x1280dp)",
        width_dp: 800,
        height_dp: 1280,
    },
    DevicePreset {
        id: "desktop",
        label: "Desktop (1280x720dp)",
        width_dp: 1280,
        height_dp: 720,
    },
];

/// Maximum accepted viewport dimension (dp). Larger values are structurally
/// invalid input, not renderable failure.
pub const MAX_VIEWPORT_DP: i32 = 8192;

/// Validated viewport request (integer dp).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ViewportSpec {
    /// Width in dp (1..=MAX_VIEWPORT_DP).
    pub width_dp: i32,
    /// Height in dp (1..=MAX_VIEWPORT_DP).
    pub height_dp: i32,
}

/// Errors surfaced by the SVG preview pipeline (structural failure — renderable
/// failure such as image/native placeholders is rendered into the document,
/// never returned).
#[derive(Debug)]
pub enum SvgError {
    /// Viewport spec was not a preset id and not `WxH` with valid integers.
    InvalidViewport(String),
    /// No built-in theme with this id (OQ-GFX-02 custom themes are open).
    UnknownTheme(String),
    /// 9C layout rejected the committed tree at the requested viewport.
    Layout(String),
    /// 9D scene construction failed (structural geometry violation).
    Scene(String),
}

impl std::fmt::Display for SvgError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidViewport(v) => write!(f, "invalid viewport: {v}"),
            Self::UnknownTheme(v) => write!(f, "unknown built-in theme: {v}"),
            Self::Layout(v) => write!(f, "layout failed: {v}"),
            Self::Scene(v) => write!(f, "scene failed: {v}"),
        }
    }
}

impl std::error::Error for SvgError {}

/// Parses a device preset id (`"phone"`, …) or an explicit `WxH` dp size
/// (`"360x640"`). Invalid sizes are rejected — never silently coerced.
pub fn parse_viewport(spec: &str) -> Result<ViewportSpec, SvgError> {
    for p in DEVICE_PRESETS {
        if spec == p.id {
            return Ok(ViewportSpec {
                width_dp: p.width_dp,
                height_dp: p.height_dp,
            });
        }
    }
    let bad = |why: &str| SvgError::InvalidViewport(format!("`{spec}`: {why}"));
    let Some((w, h)) = spec.split_once('x') else {
        return Err(bad("expected a preset id or `WIDTHxHEIGHT` in dp"));
    };
    let parse = |s: &str| -> Result<i32, SvgError> {
        s.trim()
            .parse::<i32>()
            .map_err(|_| bad("dimension is not an integer"))
    };
    let width_dp = parse(w)?;
    let height_dp = parse(h)?;
    for (name, v) in [("width", width_dp), ("height", height_dp)] {
        if v < 1 {
            return Err(bad(&format!("{name} must be >= 1dp")));
        }
        if v > MAX_VIEWPORT_DP {
            return Err(bad(&format!("{name} exceeds {MAX_VIEWPORT_DP}dp")));
        }
    }
    Ok(ViewportSpec {
        width_dp,
        height_dp,
    })
}

/// SVG preview pipeline configuration (§7 Workstream 3: projection only —
/// UI semantics and layout come from 9C/9D/9E/9F unchanged).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SvgPipelineConfig {
    /// Validated viewport.
    pub viewport: ViewportSpec,
    /// Built-in theme id (`nexa-light`, `nexa-dark`, `nexa-high-contrast-light`,
    /// `nexa-high-contrast-dark`).
    pub theme: String,
    /// Render layout-visualization overlays (component bounds + kind labels).
    pub bounds: bool,
    /// Render the provenance badge overlay.
    pub badge: bool,
}

/// Projects a committed UI tree into a deterministic SVG document:
/// *Nexa UI → UI AST → Layout IR → Vector Scene Graph → SVG*.
///
/// The scene/display-list stages are the canonical 9D artifacts — this driver
/// adds no geometry, no layout semantics and no text re-wrapping.
pub fn render_svg(
    root: &Node,
    config: &SvgPipelineConfig,
    focus: Option<&NodeId>,
    provenance: &Provenance,
) -> Result<String, SvgError> {
    let theme = Theme::builtin(&config.theme)
        .ok_or_else(|| SvgError::UnknownTheme(config.theme.clone()))?;
    let pipeline = TextPipeline::bundled(FontScale::One)
        .map_err(|e| SvgError::Layout(format!("text pipeline init: {e:?}")))?;

    // Stage 2: 9C layout at the requested viewport (exact LU fixed point).
    let metrics = pipeline.typography().metrics_id(pipeline.stack());
    let viewport = Viewport::new(
        Lu::from_raw(config.viewport.width_dp * 64),
        Lu::from_raw(config.viewport.height_dp * 64),
        Direction::Ltr,
        metrics.clone(),
    );
    let measurements = LayoutMeasurements::default();
    let ir = layout::layout_committed(root, viewport, &pipeline, &measurements)
        .map_err(|e| SvgError::Layout(format!("{e:?}")))?;

    // Stage 3: shape text nodes with the 9E pipeline (never re-wrap).
    let mut text_bindings: std::collections::BTreeMap<NodeId, TextBinding> = Default::default();
    let mut role_sizes: std::collections::BTreeMap<NodeId, Lu> = Default::default();
    let mut shape_failures: Vec<String> = Vec::new();
    collect_text(
        root,
        &pipeline,
        pipeline.typography(),
        &metrics,
        &mut text_bindings,
        &mut role_sizes,
        &mut shape_failures,
    );

    // Stage 4: the vector scene graph (9D) + canonical display list.
    let scene = build_scene(root, &ir, &text_bindings, Direction::Ltr)
        .map_err(|e| SvgError::Scene(format!("{e:?}")))?;
    let list = emit_display_list(&scene, focus);

    // Stage 5: deterministic SVG projection (this module's device).
    let mut renderer = SvgRenderer::new(
        theme,
        metrics.0.clone(),
        role_sizes,
        SvgOptions {
            badge: config.badge,
            bounds: config.bounds,
        },
        provenance,
    );
    renderer
        .begin_frame(DensityRatio::ONE, focus)
        .map_err(|e| SvgError::Scene(format!("{e:?}")))?;
    renderer
        .paint(&list)
        .map_err(|e| SvgError::Scene(format!("{e:?}")))?;
    if config.bounds {
        collect_bounds(&scene.root, &mut renderer);
    }
    renderer
        .present()
        .map_err(|e| SvgError::Scene(format!("{e:?}")))?;
    let mut svg = renderer.svg();
    for failure in shape_failures {
        svg.push_str(&format!(
            "<!-- text shaping failed: {} -->\n",
            xml_escape_attr(&failure)
        ));
    }
    Ok(svg)
}

/// Role tag (`ui::TextRole` declaration order) → 9E role.
fn role_from_tag(tag: u32) -> TextRole {
    match tag {
        1 => TextRole::Heading,
        2 => TextRole::Caption,
        _ => TextRole::Body,
    }
}

fn get_str(node: &Node, name: &str) -> Option<String> {
    node.props
        .iter()
        .find(|(k, _)| k == name)
        .and_then(|(_, v)| match v {
            nexa_ui::PropValue::Str(s) => Some(s.clone()),
            _ => None,
        })
}

fn get_u32(node: &Node, name: &str) -> Option<u32> {
    node.props
        .iter()
        .find(|(k, _)| k == name)
        .and_then(|(_, v)| match v {
            nexa_ui::PropValue::U32(v) => Some(*v),
            _ => None,
        })
}

fn collect_text(
    node: &Node,
    pipeline: &TextPipeline,
    table: &TypographyTable,
    metrics: &MetricsId,
    bindings: &mut std::collections::BTreeMap<NodeId, TextBinding>,
    role_sizes: &mut std::collections::BTreeMap<NodeId, Lu>,
    failures: &mut Vec<String>,
) {
    let id = NodeId::from_context(&node.ctx);
    let (text, role) = match node.kind.as_str() {
        "Text" => (get_str(node, "text"), get_u32(node, "role")),
        "Button" | "Checkbox" => (get_str(node, "label"), get_u32(node, "role")),
        _ => (None, None),
    };
    if let Some(text) = text {
        let role = role_from_tag(role.unwrap_or(0));
        role_sizes.insert(id.clone(), table.role(role).size_lu);
        let request = TextRequest {
            utf8: &text,
            role,
            max_width: None,
            direction: TextDirection::Ltr,
            metrics,
        };
        match pipeline.shape(request) {
            Ok(shaped) => {
                bindings.insert(id, TextBinding { shaped });
            }
            Err(e) => {
                failures.push(format!("{:?}: {e:?}", node.ctx));
            }
        }
    }
    for child in &node.children {
        collect_text(
            child, pipeline, table, metrics, bindings, role_sizes, failures,
        );
    }
}

fn collect_bounds(node: &SceneNode, renderer: &mut SvgRenderer) {
    let kind = format!("{:?}", node.kind);
    let label = format!("{} {:?}", kind, node.id);
    renderer.add_bounds_overlay(&kind, node.frame, &label);
    for child in &node.children {
        collect_bounds(child, renderer);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nexa_ui::render::LIST_VERSION;
    use nexa_ui::render::display_list::DisplayListViewport;

    fn token(name: &str) -> TokenId {
        TokenId::new(name)
    }

    fn rect(x: i32, y: i32, w: i32, h: i32) -> Rect {
        Rect::new(
            Lu::from_raw(x),
            Lu::from_raw(y),
            Lu::from_raw(w),
            Lu::from_raw(h),
        )
        .unwrap()
    }

    fn empty_list() -> DisplayList {
        DisplayList {
            list_version: LIST_VERSION,
            viewport: DisplayListViewport {
                width_raw: 320 * 64,
                height_raw: 200 * 64,
                dir: nexa_ui::layout::Direction::Ltr,
                metrics_id: "nexa-latin-stub/v1".to_string(),
            },
            commands: Vec::new(),
            diagnostics: Vec::new(),
        }
    }

    fn renderer() -> SvgRenderer {
        SvgRenderer::new(
            Theme::builtin("nexa-light").expect("theme"),
            "nexa-latin-stub/v1",
            BTreeMap::new(),
            SvgOptions::default(),
            &Provenance::new(crate::Mode::Interpreted),
        )
    }

    #[test]
    fn rects_colors_and_clips_project_to_svg_with_sorted_attributes() {
        let mut r = renderer();
        r.begin_frame(DensityRatio::ONE, None).unwrap();
        let mut list = empty_list();
        list.commands = vec![
            Command::FillRect {
                node: NodeId::synthetic_root(),
                rect: rect(0, 0, 640, 64),
                paint: token("primary"),
            },
            Command::PushClip {
                node: NodeId::synthetic_root(),
                rect: rect(64, 64, 320, 320),
            },
            Command::FillRect {
                node: NodeId::synthetic_root(),
                rect: rect(128, 128, 64, 64),
                paint: token("error"),
            },
            Command::PopClip {
                node: NodeId::synthetic_root(),
            },
        ];
        r.paint(&list).unwrap();
        r.present().unwrap();
        let svg = r.svg();
        // Colours resolved from the built-in theme (stable hex).
        assert!(svg.contains("fill=\"#"), "rect fill present: {svg}");
        // Clip emitted as defs + group, ids numbered in push order.
        assert!(svg.contains("<clipPath id=\"clip-0\">"));
        assert!(svg.contains("<g clip-path=\"url(#clip-0)\">"));
        // Geometry stays exact integer LU (640 LU = 10dp).
        assert!(svg.contains("width=\"640\""));
        // Root attributes sorted: height < preserveAspectRatio < viewBox <
        // width < xmlns (alphabetical).
        let h = svg.find(" height=\"").unwrap();
        let p = svg.find(" preserveAspectRatio=\"").unwrap();
        let v = svg.find(" viewBox=\"").unwrap();
        let w = svg.find(" width=\"").unwrap();
        assert!(h < p && p < v && v < w, "sorted root attributes");
    }

    #[test]
    fn output_is_byte_identical_across_renders() {
        let render = || {
            let mut r = renderer();
            r.begin_frame(DensityRatio::ONE, None).unwrap();
            let mut list = empty_list();
            list.commands = vec![Command::FillRect {
                node: NodeId::synthetic_root(),
                rect: rect(0, 0, 640, 64),
                paint: token("surface"),
            }];
            r.paint(&list).unwrap();
            r.present().unwrap();
            r.svg()
        };
        assert_eq!(render(), render());
    }

    #[test]
    fn provenance_is_carried_and_badge_rendered() {
        let mut r = renderer();
        r.begin_frame(DensityRatio::ONE, None).unwrap();
        r.paint(&empty_list()).unwrap();
        r.present().unwrap();
        let svg = r.svg();
        assert!(svg.contains("nexa.preview.provenance/v1"));
        assert!(svg.contains("SIMULATED PREVIEW"));
        assert!(svg.contains("nexa.preview.svg/v1"));
        assert!(svg.contains("id=\"provenance-badge\""));
    }

    #[test]
    fn metrics_mismatch_is_rejected_and_unknown_paint_falls_back_visibly() {
        let mut r = renderer();
        r.begin_frame(DensityRatio::ONE, None).unwrap();
        let mut list = empty_list();
        list.viewport.metrics_id = "other/v9".to_string();
        assert!(matches!(
            r.paint(&list),
            Err(RenderError::MetricsIdMismatch { .. })
        ));
        let mut list = empty_list();
        list.commands = vec![Command::FillRect {
            node: NodeId::synthetic_root(),
            rect: rect(0, 0, 64, 64),
            paint: token("nonexistent"),
        }];
        r.paint(&list).unwrap();
        r.present().unwrap();
        assert!(r.svg().contains("#ff00ffff"));
    }

    #[test]
    fn placeholders_and_native_slots_render_visibly_never_silent() {
        let mut r = renderer();
        r.begin_frame(DensityRatio::ONE, None).unwrap();
        let mut list = empty_list();
        list.commands = vec![
            Command::TextPlaceholder {
                node: NodeId::synthetic_root(),
                rect: rect(0, 0, 128, 32),
                reason: "E0204".to_string(),
            },
            Command::PresentNativeLeaf {
                node: NodeId::synthetic_root(),
                slot_kind: NativeSlotKind::TextInput,
                rect: rect(0, 32, 128, 32),
            },
        ];
        r.paint(&list).unwrap();
        r.present().unwrap();
        let svg = r.svg();
        assert!(svg.contains("[text-placeholder] E0204"));
        assert!(svg.contains("[native-slot] native:text_input"));
    }

    #[test]
    fn fmt_dp_is_exact_for_fractions_of_a_lu() {
        assert_eq!(fmt_dp(360 * 64), "360");
        assert_eq!(fmt_dp(0), "0");
        assert_eq!(fmt_dp(64 + 1), "1.015625");
        assert_eq!(fmt_dp(-64), "-1");
    }

    // ------------------------- pipeline driver ---------------------------

    use nexa_ui::{Context, Key, PropValue};

    fn node(kind: &str, key: u64, props: Vec<(String, PropValue)>, children: Vec<Node>) -> Node {
        Node {
            kind: kind.to_string(),
            ctx: Context::root().child(key, Key::index(key)),
            props,
            children,
        }
    }

    fn text_node(key: u64, text: &str) -> Node {
        node(
            "Text",
            key,
            vec![("text".to_string(), PropValue::Str(text.to_string()))],
            vec![],
        )
    }

    fn sample_tree() -> Node {
        node(
            "Column",
            0,
            vec![],
            vec![
                text_node(1, "Hello <SVG> & \"quotes\""),
                node(
                    "Button",
                    2,
                    vec![("label".to_string(), PropValue::Str("Tap me".to_string()))],
                    vec![],
                ),
            ],
        )
    }

    fn config(viewport: &str) -> SvgPipelineConfig {
        SvgPipelineConfig {
            viewport: parse_viewport(viewport).unwrap(),
            theme: "nexa-light".to_string(),
            bounds: false,
            badge: true,
        }
    }

    #[test]
    fn device_presets_parse_and_invalid_sizes_are_rejected() {
        for p in DEVICE_PRESETS {
            let spec = parse_viewport(p.id).unwrap();
            assert_eq!(spec.width_dp, p.width_dp);
            assert_eq!(spec.height_dp, p.height_dp);
        }
        assert_eq!(
            parse_viewport("360x640").unwrap(),
            ViewportSpec {
                width_dp: 360,
                height_dp: 640
            }
        );
        for bad in [
            "0x0",
            "-1x100",
            "360x",
            "x640",
            "abc",
            "360x640x1",
            "99999x100",
            "100x99999",
            "",
        ] {
            assert!(
                matches!(parse_viewport(bad), Err(SvgError::InvalidViewport(_))),
                "should reject: {bad}"
            );
        }
    }

    #[test]
    fn pipeline_projects_committed_ui_to_svg_with_text_and_provenance() {
        let svg = render_svg(
            &sample_tree(),
            &config("phone-small"),
            None,
            &Provenance::new(crate::Mode::Interpreted),
        )
        .unwrap();
        // Viewport: 360x640dp = 23040x40960 LU viewBox.
        assert!(svg.contains("viewBox=\"0 0 23040 40960\""), "{svg}");
        assert!(svg.contains("width=\"360\""));
        assert!(svg.contains("height=\"640\""));
        // Text from 9E shaped runs, XML-escaped (never re-wrapped).
        assert!(svg.contains("Hello &lt;SVG&gt; &amp; &quot;quotes&quot;"));
        assert!(svg.contains("Tap me"));
        // Provenance carried.
        assert!(svg.contains("nexa.preview.provenance/v1"));
        assert!(svg.contains("SIMULATED PREVIEW"));
    }

    #[test]
    fn pipeline_output_is_byte_identical_across_runs() {
        let render = || {
            render_svg(
                &sample_tree(),
                &config("phone"),
                None,
                &Provenance::new(crate::Mode::Interpreted),
            )
            .unwrap()
        };
        assert_eq!(render(), render());
    }

    #[test]
    fn bounds_visualization_is_optional_and_labels_components() {
        let mut c = config("phone-small");
        c.bounds = true;
        let svg = render_svg(
            &sample_tree(),
            &c,
            None,
            &Provenance::new(crate::Mode::Mocked),
        )
        .unwrap();
        assert!(svg.contains("id=\"layout-bounds\""));
        assert!(svg.contains("data-kind=\"Flow\""));
        assert!(svg.contains("data-kind=\"Text\""));
        assert!(svg.contains("data-kind=\"Button\""));
        // Off by default.
        let svg = render_svg(
            &sample_tree(),
            &config("phone-small"),
            None,
            &Provenance::new(crate::Mode::Mocked),
        )
        .unwrap();
        assert!(!svg.contains("id=\"layout-bounds\""));
    }

    #[test]
    fn unknown_theme_is_a_structural_error() {
        let mut c = config("phone-small");
        c.theme = "nope".to_string();
        assert!(matches!(
            render_svg(
                &sample_tree(),
                &c,
                None,
                &Provenance::new(crate::Mode::Interpreted)
            ),
            Err(SvgError::UnknownTheme(_))
        ));
    }

    #[test]
    fn golden_snapshot_hash_is_stable() {
        let svg = render_svg(
            &sample_tree(),
            &config("phone-small"),
            None,
            &Provenance::new(crate::Mode::Interpreted),
        )
        .unwrap();
        let hash = nexa_codegen::sha256::hex(svg.as_bytes());
        // Golden snapshot (stable hash): any change to the deterministic
        // projection must be a reviewed change of this constant.
        assert_eq!(
            hash, "0d937f2588dab037001c5663b3a4b14a1633d4c63775801b4fa696ce7621e466",
            "SVG projection changed — review and update the golden hash deliberately"
        );
    }

    #[test]
    fn text_is_escaped() {
        assert_eq!(xml_escape_text("a<b>&\"'"), "a&lt;b&gt;&amp;&quot;&apos;");
    }
}
