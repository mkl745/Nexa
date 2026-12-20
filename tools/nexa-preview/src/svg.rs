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

use nexa_ui::graphics::{Rgba8, Theme, TokenId};
use nexa_ui::layout::{Lu, NodeId, Rect};
use nexa_ui::render::{
    Capabilities, Command, DensityRatio, DisplayList, NativeSlotKind, RenderError, Renderer,
};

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
fn fmt_dp(raw: i32) -> String {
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

    #[test]
    fn text_is_escaped() {
        assert_eq!(xml_escape_text("a<b>&\"'"), "a&lt;b&gt;&amp;&quot;&apos;");
    }
}
