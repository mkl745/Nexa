//! Web viewer (Phase 10 10E, Workstream 5) — deterministic viewer bundle
//! generation and the local-only serving boundary (PREVIEW_ARCHITECTURE
//! §5.4 / §7 W5 row).
//!
//! The viewer is a **stage-⑤ consumer** of the same preview artifacts (10B
//! engine + 10C/10D SVG projection): it renders the SVG canvas, component
//! tree, layout hierarchy (9C), read-only inspector state/properties,
//! viewport dimensions, errors/warnings, fixture list and supported-
//! animation information, with every pane labelled by the producing mode.
//!
//! Security boundary (§5.4, SECURITY_MODEL T8) — project content is
//! **untrusted input**:
//! - every user/fixture/diagnostic string is HTML-escaped;
//! - the pipeline SVG is passed through [`sanitize_svg`] before it is
//!   embedded or served (no `<script>`, no `on*` handlers, no
//!   `javascript:`/external refs, no doctype/entities — defence in depth on
//!   top of the 10C generator's escaping);
//! - the page executes **no scripts** and references no external
//!   host/file/network resources (script-free, self-contained);
//! - the transport (added in step 2) binds `127.0.0.1` only, requires a
//!   CSPRNG per-session token, and sends the strict §5.4 CSP.
//!
//! Determinism: identical inputs produce byte-identical bundle documents
//! ([`ViewerBundle`]); the session token is a transport secret and never
//! enters the documents. No state-mutation triggers exist (inspector is
//! read-only — OQ-PRV-02 stays OPEN).

use nexa_ui::Node;
use nexa_ui::layout::{Direction, LayoutMeasurements, MetricsId, Viewport};
use nexa_ui::text::{FontScale, TextPipeline};

use crate::engine::PreviewArtifact;
use crate::subset::SubsetManifest;
use crate::svg::ViewportSpec;

/// Schema id of the viewer data document.
pub const VIEWER_SCHEMA: &str = "nexa.preview.web/v1";

/// Cap on the total bundle size (bytes) — bounded resource usage (rule 3).
/// Aligns with the PREVIEW_ARCHITECTURE limits profile `output` budget.
pub const MAX_BUNDLE_BYTES: usize = 64 * 1024 * 1024;

/// Deterministic viewer bundle: four documents with stable bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ViewerBundle {
    /// `viewer.html` — the rendered page (panels + inline sanitized SVG).
    pub html: String,
    /// `viewer.json` — canonical machine-readable data document.
    pub json: String,
    /// `frame.svg` — the sanitized SVG projection as standalone data.
    pub svg: String,
    /// `style.css` — the page stylesheet (kept external for the §5.4 CSP,
    /// which has no `style-src 'unsafe-inline'`).
    pub css: String,
}

impl ViewerBundle {
    /// All document names in stable order.
    pub const NAMES: [(&'static str, &'static str); 4] = [
        ("viewer.html", "text/html; charset=utf-8"),
        ("viewer.json", "application/json; charset=utf-8"),
        ("frame.svg", "image/svg+xml; charset=utf-8"),
        ("style.css", "text/css; charset=utf-8"),
    ];

    /// The bytes of one bundle document by name.
    #[must_use]
    pub fn document(&self, name: &str) -> Option<&str> {
        match name {
            "viewer.html" => Some(&self.html),
            "viewer.json" => Some(&self.json),
            "frame.svg" => Some(&self.svg),
            "style.css" => Some(&self.css),
            _ => None,
        }
    }

    /// Total bundle size in bytes.
    #[must_use]
    pub fn total_bytes(&self) -> usize {
        self.html.len() + self.json.len() + self.svg.len() + self.css.len()
    }
}

/// Everything the viewer renders. All fields come from the shared pipeline
/// artifacts — the viewer computes nothing beyond presentation.
impl std::fmt::Debug for ViewerInput<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ViewerInput")
            .field("viewport", &self.viewport)
            .field("theme", &self.theme)
            .field("bounds", &self.bounds)
            .finish_non_exhaustive()
    }
}

pub struct ViewerInput<'a> {
    /// The 10B preview artifact (committed tree, inspector, diagnostics,
    /// provenance, placeholders).
    pub artifact: &'a PreviewArtifact,
    /// The 10C/10D SVG document (`render_preview_svg` body).
    pub svg: &'a str,
    /// Viewport used for the SVG projection (dp).
    pub viewport: ViewportSpec,
    /// Built-in theme id used for the projection.
    pub theme: &'a str,
    /// Whether the projection included layout-visualization overlays.
    pub bounds: bool,
}

/// One component-tree row.
fn tree_rows(node: &Node, depth: usize, out: &mut Vec<(usize, String, String)>) {
    let mut props = Vec::new();
    for (name, value) in &node.props {
        if name == "children" {
            continue;
        }
        props.push(format!(
            "{}={}",
            escape_html(name),
            escape_html(&prop_str(value))
        ));
    }
    out.push((depth, escape_html(&node.kind), props.join(" ")));
    for child in &node.children {
        tree_rows(child, depth + 1, out);
    }
}

/// Short display form of a packed prop value (read-only summary).
fn prop_str(value: &nexa_ui::PropValue) -> String {
    match value {
        nexa_ui::PropValue::None => "null".to_string(),
        nexa_ui::PropValue::Str(s) => s.clone(),
        nexa_ui::PropValue::F32(v) => v.to_string(),
        nexa_ui::PropValue::F64(v) => v.to_string(),
        nexa_ui::PropValue::I64(v) => v.to_string(),
        nexa_ui::PropValue::U64(v) => v.to_string(),
        nexa_ui::PropValue::Bool(v) => v.to_string(),
        nexa_ui::PropValue::U32(v) => v.to_string(),
        nexa_ui::PropValue::Nodes(nodes) => format!("[{} children]", nodes.len()),
        other => format!("{other:?}"),
    }
}

/// One layout-hierarchy row (9C frames).
fn layout_rows(
    lbox: &nexa_ui::layout::LayoutBox,
    depth: usize,
    out: &mut Vec<(usize, String, String)>,
) {
    let f = &lbox.frame;
    let mut detail = format!(
        "x={} y={} w={} h={} LU ({}x{} dp)",
        f.x.raw(),
        f.y.raw(),
        f.width.raw(),
        f.height.raw(),
        crate::svg::fmt_dp(f.width.raw()),
        crate::svg::fmt_dp(f.height.raw()),
    );
    if let Some(clip) = &lbox.clip {
        detail.push_str(&format!(
            "; clip=({},{},{},{})",
            clip.x.raw(),
            clip.y.raw(),
            clip.width.raw(),
            clip.height.raw()
        ));
    }
    if lbox.overflow {
        detail.push_str("; overflow");
    }
    out.push((depth, format!("{:?}", lbox.kind), detail));
    for child in &lbox.children {
        layout_rows(child, depth + 1, out);
    }
}

/// HTML text escaping (full — `& < > " '` plus control refs).
#[must_use]
pub fn escape_html(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c if (c as u32) < 0x20 && c != '\n' && c != '\t' => {
                out.push_str(&format!("&#x{:X};", c as u32));
            }
            c => out.push(c),
        }
    }
    out
}

/// True for attribute names that execute script (`onclick`, `onerror`, …).
fn is_event_attr(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    // Broad heuristic: `on` + all-alpha is an event handler unless it is the
    // one legitimate SVG presentation attribute (`opacity`) — conservative
    // for untrusted input, lossless for the 10C generator's attribute set.
    lower.len() > 2
        && lower.starts_with("on")
        && lower[2..].chars().all(|c| c.is_ascii_alphabetic())
        && lower != "opacity"
}

/// True for URL-bearing attribute names.
fn is_url_attr(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        "href" | "xlink:href" | "src" | "action" | "formaction" | "data" | "poster" | "srcset"
    )
}

/// True when a URL attribute value can execute script or reach a host/file.
fn dangerous_url(value: &str) -> bool {
    let v: String = value
        .chars()
        .filter(|c| !c.is_ascii_whitespace() && *c != '\u{0}')
        .collect();
    let lower = v.to_ascii_lowercase();
    lower.starts_with("javascript:")
        || lower.starts_with("vbscript:")
        || lower.starts_with("data:text/html")
        || lower.starts_with("file:")
        || lower.starts_with("//")
        || lower.starts_with("http:")
        || lower.starts_with("https:")
}

/// Elements dropped wholesale by [`sanitize_svg`] (script carriers, host
/// embedding, external resource loaders, document-type constructs).
const DROP_ELEMENTS: [&str; 12] = [
    "script",
    "foreignobject",
    "iframe",
    "embed",
    "object",
    "link",
    "meta",
    "base",
    "form",
    "audio",
    "video",
    "animate",
];

/// Sanitizes SVG markup for embedding/serving as data (§5.4: preview frames
/// are *data* the viewer renders — never executable project content).
///
/// Defensive pass over arbitrary markup: drops `<!DOCTYPE`/`<!ENTITY`,
/// script-carrying and external-resource elements, `on*` event attributes,
/// and URL attributes with script/host/file schemes. Everything else is
/// preserved with attribute values re-escaped. Deterministic.
#[must_use]
pub fn sanitize_svg(svg: &str) -> String {
    let mut out = String::with_capacity(svg.len());
    let bytes: Vec<char> = svg.chars().collect();
    let mut i = 0;
    while i < bytes.len() {
        let c = bytes[i];
        if c != '<' {
            out.push(c);
            i += 1;
            continue;
        }
        // Comments and the XML declaration pass through (the provenance
        // comment must survive — SVG_PREVIEW.md §2); doctypes/entities die.
        if bytes[i..].starts_with(&['<', '!']) {
            if bytes[i..].starts_with(&['<', '!', '-', '-']) {
                // HTML/XML comment: copy verbatim to the closing -->.
                let mut j = i + 4;
                while j + 2 < bytes.len()
                    && !(bytes[j] == '-' && bytes[j + 1] == '-' && bytes[j + 2] == '>')
                {
                    j += 1;
                }
                let end = (j + 3).min(bytes.len());
                out.extend(&bytes[i..end]);
                i = end;
            } else if bytes[i..].starts_with(&['<', '?']) {
                // Processing instruction (XML declaration): copy to ?>.
                let mut j = i + 2;
                while j + 1 < bytes.len() && !(bytes[j] == '?' && bytes[j + 1] == '>') {
                    j += 1;
                }
                let end = (j + 2).min(bytes.len());
                out.extend(&bytes[i..end]);
                i = end;
            } else {
                // <!DOCTYPE …> / <!ENTITY …> / other declarations: dropped.
                let mut j = i + 2;
                while j < bytes.len() && bytes[j] != '>' {
                    j += 1;
                }
                i = (j + 1).min(bytes.len());
            }
            continue;
        }
        // A tag: parse name + attributes, filter, re-serialize.
        let mut j = i + 1;
        let closing = j < bytes.len() && bytes[j] == '/';
        if closing {
            j += 1;
        }
        let name_start = j;
        while j < bytes.len()
            && (bytes[j].is_ascii_alphanumeric()
                || bytes[j] == '-'
                || bytes[j] == ':'
                || bytes[j] == '_')
        {
            j += 1;
        }
        let name: String = bytes[name_start..j].iter().collect();
        let lower_name = name.to_ascii_lowercase();
        // Collect attributes until '>' or '/>'.
        let mut attrs: Vec<(String, String)> = Vec::new();
        let mut self_closing = false;
        while j < bytes.len() {
            while j < bytes.len() && bytes[j].is_whitespace() {
                j += 1;
            }
            if j >= bytes.len() {
                break;
            }
            if bytes[j] == '>' {
                j += 1;
                break;
            }
            if bytes[j] == '/' && j + 1 < bytes.len() && bytes[j + 1] == '>' {
                self_closing = true;
                j += 2;
                break;
            }
            let attr_start = j;
            while j < bytes.len()
                && !bytes[j].is_whitespace()
                && bytes[j] != '='
                && bytes[j] != '>'
                && !(bytes[j] == '/' && j + 1 < bytes.len() && bytes[j + 1] == '>')
            {
                j += 1;
            }
            let attr_name: String = bytes[attr_start..j].iter().collect();
            while j < bytes.len() && bytes[j].is_whitespace() {
                j += 1;
            }
            let mut value = String::new();
            if j < bytes.len() && bytes[j] == '=' {
                j += 1;
                while j < bytes.len() && bytes[j].is_whitespace() {
                    j += 1;
                }
                if j < bytes.len() && (bytes[j] == '"' || bytes[j] == '\'') {
                    let quote = bytes[j];
                    j += 1;
                    let vstart = j;
                    while j < bytes.len() && bytes[j] != quote {
                        j += 1;
                    }
                    value = bytes[vstart..j].iter().collect();
                    j += 1; // closing quote
                } else {
                    let vstart = j;
                    while j < bytes.len() && !bytes[j].is_whitespace() && bytes[j] != '>' {
                        j += 1;
                    }
                    value = bytes[vstart..j].iter().collect();
                }
            }
            if attr_name.is_empty() {
                continue;
            }
            if is_event_attr(&attr_name) {
                continue; // drop on* handlers
            }
            if is_url_attr(&attr_name) && dangerous_url(&value) {
                continue; // drop script/host/file refs
            }
            let lower_attr = attr_name.to_ascii_lowercase();
            if lower_attr == "style" && (value.contains("url(") || value.contains("expression(")) {
                continue;
            }
            attrs.push((attr_name, value));
        }
        i = j;
        if closing {
            out.push_str("</");
            out.push_str(&name);
            out.push('>');
            continue;
        }
        if DROP_ELEMENTS.contains(&lower_name.as_str()) {
            // Drop the element entirely: for non-self-closing tags also drop
            // content up to the matching close tag (no nesting support needed
            // for the dropped set — script content is never valid SVG).
            if !self_closing {
                let close = format!("</{name}>");
                let rest: String = bytes[i..].iter().collect();
                if let Some(pos) = rest.to_ascii_lowercase().find(&close.to_ascii_lowercase()) {
                    let skip: usize = rest[..pos].chars().count();
                    i += skip + close.chars().count();
                }
            }
            continue;
        }
        out.push('<');
        out.push_str(&name);
        for (aname, avalue) in &attrs {
            out.push(' ');
            out.push_str(aname);
            out.push_str("=\"");
            out.push_str(&escape_html(avalue));
            out.push('"');
        }
        if self_closing {
            out.push_str("/>");
        } else {
            out.push('>');
        }
    }
    out
}

/// Renders one indented panel table.
fn panel(title: &str, mode_label: &str, body: &str) -> String {
    format!(
        "<section class=\"pane\"><h2>{}</h2><p class=\"mode\">{}</p>{}</section>",
        escape_html(title),
        escape_html(mode_label),
        body
    )
}

fn rows_table(rows: &[(usize, String, String)]) -> String {
    let mut out = String::from("<table class=\"rows\"><tbody>");
    for (depth, kind, detail) in rows {
        out.push_str(&format!(
            "<tr><td class=\"d{depth}\">{kind}</td><td>{detail}</td></tr>"
        ));
    }
    out.push_str("</tbody></table>");
    out
}

/// Builds the deterministic viewer bundle.
///
/// Errors are structural (no9C layout at the requested viewport); renderable
/// failure (no committed tree, missing inspector entries) renders as visible
/// panels — never a crash (§4.4).
pub fn render_bundle(input: &ViewerInput<'_>) -> Result<ViewerBundle, String> {
    let artifact = input.artifact;
    let mode = artifact.provenance.mode;
    let mode_label = format!("{} · {}", mode.badge(), mode.as_str());

    // Sanitized SVG projection (data, never executable content).
    let svg_doc = sanitize_svg(input.svg);

    // Layout hierarchy via the same 9C engine (contract reuse — no parallel
    // layout semantics).
    let layout_body;
    if let Some(root) = &artifact.root {
        let pipeline = TextPipeline::bundled(FontScale::One)
            .map_err(|e| format!("text pipeline init: {e:?}"))?;
        let metrics = pipeline.typography().metrics_id(pipeline.stack());
        let viewport = Viewport::new(
            nexa_ui::layout::Lu::from_raw(input.viewport.width_dp * 64),
            nexa_ui::layout::Lu::from_raw(input.viewport.height_dp * 64),
            Direction::Ltr,
            metrics.clone(),
        );
        let measurements = LayoutMeasurements::default();
        let ir = nexa_ui::layout::layout_committed(root, viewport, &pipeline, &measurements)
            .map_err(|e| format!("layout failed: {e:?}"))?;
        let mut rows = Vec::new();
        layout_rows(&ir.root, 0, &mut rows);
        layout_body = rows_table(&rows);
    } else {
        layout_body =
            "<p class=\"placeholder\">[layout unavailable] evaluation produced no root</p>"
                .to_string();
    }

    // Component tree.
    let tree_body = match &artifact.root {
        Some(root) => {
            let mut rows = Vec::new();
            tree_rows(root, 0, &mut rows);
            rows_table(&rows)
        }
        None => "<p class=\"placeholder\">[tree unavailable] evaluation produced no root</p>"
            .to_string(),
    };

    // State & properties — read-only inspector envelope (OQ-PRV-02: no
    // mutation triggers may exist).
    let inspector_json = artifact.inspector.to_json_string();
    let inspector_body = format!(
        "<p class=\"note\">read-only (state mutation is unapproved — OQ-PRV-02 OPEN)</p><pre>{}</pre>",
        escape_html(&inspector_json)
    );

    // Viewport dimensions.
    let viewport_body = format!(
        "<table class=\"rows\"><tbody>\
         <tr><td>size</td><td>{}x{} dp ({}x{} LU)</td></tr>\
         <tr><td>theme</td><td>{}</td></tr>\
         <tr><td>direction</td><td>ltr</td></tr>\
         <tr><td>bounds overlay</td><td>{}</td></tr>\
         </tbody></table>",
        input.viewport.width_dp,
        input.viewport.height_dp,
        input.viewport.width_dp * 64,
        input.viewport.height_dp * 64,
        escape_html(input.theme),
        if input.bounds { "on" } else { "off" },
    );

    // Errors and warnings.
    let mut diag_rows = Vec::new();
    for d in &artifact.diagnostics {
        diag_rows.push((
            0usize,
            escape_html(d.kind.error_name()),
            escape_html(&format!("[{}] {}", d.kind.code(), d.message)),
        ));
    }
    for p in &artifact.placeholders {
        diag_rows.push((
            0usize,
            "placeholder".to_string(),
            escape_html(&format!("[{}] {}", p.kind.code(), p.label)),
        ));
    }
    if artifact.provenance.incomplete {
        diag_rows.push((
            0usize,
            "incomplete".to_string(),
            escape_html(&match &artifact.provenance.limit {
                Some((category, budget, consumed)) => format!(
                    "evaluation stopped at limit: {category} (budget {budget}, consumed {consumed})"
                ),
                None => "evaluation stopped early".to_string(),
            }),
        ));
    }
    let diag_body = if diag_rows.is_empty() {
        "<p class=\"note\">no errors or warnings</p>".to_string()
    } else {
        rows_table(&diag_rows)
    };

    // Fixtures and mocks.
    let mut fix_rows = Vec::new();
    for f in &artifact.provenance.fixture_inputs {
        fix_rows.push((
            0usize,
            "fixture".to_string(),
            escape_html(&format!("{} {}", f.label, f.digest)),
        ));
    }
    for m in &artifact.provenance.mock_inputs {
        fix_rows.push((
            0usize,
            "mock".to_string(),
            escape_html(&format!("{} {}", m.label, m.digest)),
        ));
    }
    let fix_body = if fix_rows.is_empty() {
        "<p class=\"note\">no fixture or mock inputs applied</p>".to_string()
    } else {
        rows_table(&fix_rows)
    };

    // Supported-animation information — the read-only subset manifest. The
    // v1 manifest declares `async`/`nav`/`animation` empty (never invented);
    // 10F nav/animation data would appear here when present.
    let manifest = &SubsetManifest::TUI_V1;
    let mut anim_rows = Vec::new();
    for category in manifest.categories {
        if matches!(category.name, "async" | "nav" | "animation") {
            let status = if category.entries.is_empty() {
                "declared empty in preview v1 (no animation semantics invented)".to_string()
            } else {
                category.entries.join(", ")
            };
            anim_rows.push((0usize, escape_html(category.name), escape_html(&status)));
        }
    }
    anim_rows.push((
        0usize,
        "engine".to_string(),
        escape_html(&format!("{} {}", manifest.engine, manifest.engine_version)),
    ));
    let anim_body = rows_table(&anim_rows);

    // Provenance summary (the full envelope is in viewer.json and the SVG
    // comment; the page surfaces the fields the W5 row requires).
    let p = &artifact.provenance;
    let prov_body = format!(
        "<table class=\"rows\"><tbody>\
         <tr><td>schema</td><td>{}</td></tr>\
         <tr><td>mode</td><td>{}</td></tr>\
         <tr><td>badge</td><td>{}</td></tr>\
         <tr><td>determinism_key</td><td>{}</td></tr>\
         <tr><td>incomplete</td><td>{}</td></tr>\
         </tbody></table>",
        escape_html(crate::provenance::PROVENANCE_SCHEMA),
        escape_html(p.mode.as_str()),
        escape_html(p.mode.badge()),
        escape_html(&p.determinism_key),
        p.incomplete,
    );

    // ---- viewer.json (canonical data document) ----
    let json = serde_json_like(input, &svg_doc);

    // ---- viewer.html ----
    let svg_inline = {
        // Strip the XML declaration for HTML embedding; keep the provenance
        // comment and the full <svg> element (badge preserved — never
        // cropped, per the 10D handoff contract).
        let mut s = svg_doc.clone();
        if s.starts_with("<?xml")
            && let Some(end) = s.find("?>")
        {
            s = s[end + 2..].trim_start().to_string();
        }
        s
    };
    let html = format!(
        r#"<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<meta http-equiv="Content-Security-Policy" content="{csp}">
<title>{title}</title>
<link rel="stylesheet" href="style.css">
</head>
<body>
<header>
<h1>Nexa Preview — Web Viewer (W5)</h1>
<p class="mode big">{mode_label}</p>
<p class="note">Read-only simulated preview. Project content is untrusted data and is rendered inert (no scripts, no host file/network access from this page). No pixel-perfect native rendering is claimed.</p>
</header>
<main>
{svg_pane}
{tree_pane}
{layout_pane}
{inspector_pane}
{viewport_pane}
{diag_pane}
{fix_pane}
{anim_pane}
{prov_pane}
</main>
<footer><p class="note">schema {schema} · viewer documents are deterministic (identical inputs → identical bytes); the session token is transport-only and never embedded here.</p></footer>
</body>
</html>
"#,
        csp = CSP,
        title = escape_html(&format!("Nexa Preview — {}", mode.badge())),
        mode_label = escape_html(&mode_label),
        svg_pane = panel(
            "SVG canvas (10C/10D projection)",
            &mode_label,
            &format!("<div class=\"svg-frame\">{svg_inline}</div>"),
        ),
        tree_pane = panel("Component tree", &mode_label, &tree_body),
        layout_pane = panel("Layout hierarchy (9C LU)", &mode_label, &layout_body),
        inspector_pane = panel(
            "State & properties (inspector)",
            &mode_label,
            &inspector_body
        ),
        viewport_pane = panel("Viewport", &mode_label, &viewport_body),
        diag_pane = panel("Errors & warnings", &mode_label, &diag_body),
        fix_pane = panel("Preview fixtures & mocks", &mode_label, &fix_body),
        anim_pane = panel("Supported animation information", &mode_label, &anim_body),
        prov_pane = panel("Provenance", &mode_label, &prov_body),
        schema = escape_html(VIEWER_SCHEMA),
    );

    // ---- style.css ----
    let css = STYLE_CSS.to_string();

    let bundle = ViewerBundle {
        html,
        json,
        svg: svg_doc,
        css,
    };
    if bundle.total_bytes() > MAX_BUNDLE_BYTES {
        return Err(format!(
            "viewer bundle exceeds {MAX_BUNDLE_BYTES} bytes (bounded output budget)"
        ));
    }
    Ok(bundle)
}

/// The strict §5.4 Content-Security-Policy, sent as an HTTP header and a
/// meta element. `style-src 'self'` is stated explicitly (same effect as the
/// `default-src` fallback, clearer intent); nothing may load off-origin and
/// no script may run.
pub const CSP: &str = "default-src 'self'; script-src 'self'; object-src 'none'; style-src 'self'; img-src 'self' data:; base-uri 'none'; form-action 'none'; frame-ancestors 'none'";

const STYLE_CSS: &str = r#":root { color-scheme: light dark; }
body { font: 14px/1.5 system-ui, sans-serif; margin: 0; padding: 0 16px 32px; }
h1 { font-size: 18px; margin: 16px 0 4px; }
h2 { font-size: 15px; margin: 0 0 4px; }
.mode { color: #666; font-size: 12px; margin: 2px 0 8px; }
.mode.big { font-weight: 600; }
.note { color: #666; font-size: 12px; }
.placeholder { color: #864; font-family: monospace; }
.pane { border: 1px solid #ccc; border-radius: 6px; padding: 10px 12px; margin: 12px 0; }
.svg-frame { overflow: auto; background: #fff; border: 1px dashed #ddd; padding: 8px; }
table.rows { border-collapse: collapse; width: 100%; }
table.rows td { border-top: 1px solid #eee; padding: 3px 6px; vertical-align: top; font-size: 12px; }
table.rows td:first-child { white-space: nowrap; font-family: monospace; }
td.d0 { padding-left: 6px; } td.d1 { padding-left: 22px; } td.d2 { padding-left: 38px; }
td.d3 { padding-left: 54px; } td.d4 { padding-left: 70px; } td.d5 { padding-left: 86px; }
pre { white-space: pre-wrap; word-break: break-all; background: #f6f6f6; padding: 8px; border-radius: 4px; font-size: 12px; }
footer { margin-top: 24px; }
"#;

/// Object constructor (nexa_http::Value::Object holds a sorted map).
fn obj(entries: Vec<(String, nexa_http::Value)>) -> nexa_http::Value {
    nexa_http::Value::Object(entries.into_iter().collect())
}

/// Canonical `viewer.json` data document (sorted-key JSON — deterministic).
fn serde_json_like(input: &ViewerInput<'_>, svg_doc: &str) -> String {
    use nexa_http::Value;
    let artifact = input.artifact;
    let tree = artifact.root.as_ref().map(tree_json).unwrap_or(Value::Null);
    let layout = match &artifact.root {
        Some(root) => layout_json(root, input),
        None => Value::Null,
    };
    let mut map: std::collections::BTreeMap<String, Value> = std::collections::BTreeMap::new();
    let entries: Vec<(String, Value)> = vec![
        (
            "schema".to_string(),
            Value::String(VIEWER_SCHEMA.to_string()),
        ),
        (
            "mode".to_string(),
            Value::String(artifact.provenance.mode.as_str().to_string()),
        ),
        (
            "badge".to_string(),
            Value::String(artifact.provenance.mode.badge().to_string()),
        ),
        (
            "viewport".to_string(),
            obj(vec![
                (
                    "width_dp".to_string(),
                    Value::Number(f64::from(input.viewport.width_dp)),
                ),
                (
                    "height_dp".to_string(),
                    Value::Number(f64::from(input.viewport.height_dp)),
                ),
                (
                    "width_lu".to_string(),
                    Value::Number(f64::from(input.viewport.width_dp * 64)),
                ),
                (
                    "height_lu".to_string(),
                    Value::Number(f64::from(input.viewport.height_dp * 64)),
                ),
                ("theme".to_string(), Value::String(input.theme.to_string())),
                ("bounds".to_string(), Value::Bool(input.bounds)),
                ("dir".to_string(), Value::String("ltr".to_string())),
            ]),
        ),
        ("provenance".to_string(), artifact.provenance.to_value()),
        ("component_tree".to_string(), tree),
        ("layout".to_string(), layout),
        ("inspector".to_string(), artifact.inspector.clone()),
        (
            "diagnostics".to_string(),
            Value::Array(
                artifact
                    .diagnostics
                    .iter()
                    .map(|d| {
                        obj(vec![
                            ("code".to_string(), Value::String(d.kind.code().to_string())),
                            (
                                "name".to_string(),
                                Value::String(d.kind.error_name().to_string()),
                            ),
                            ("message".to_string(), Value::String(d.message.clone())),
                        ])
                    })
                    .collect(),
            ),
        ),
        (
            "placeholders".to_string(),
            Value::Array(
                artifact
                    .placeholders
                    .iter()
                    .map(|p| {
                        obj(vec![
                            ("code".to_string(), Value::String(p.kind.code().to_string())),
                            ("label".to_string(), Value::String(p.label.clone())),
                        ])
                    })
                    .collect(),
            ),
        ),
        ("subset".to_string(), SubsetManifest::TUI_V1.to_value()),
        ("frame_svg".to_string(), Value::String(svg_doc.to_string())),
    ];
    for (k, v) in entries {
        map.insert(k, v);
    }
    Value::Object(map).to_json_string()
}

fn tree_json(node: &Node) -> nexa_http::Value {
    use nexa_http::Value;
    let props: Vec<(String, Value)> = node
        .props
        .iter()
        .filter(|(name, _)| name != "children")
        .map(|(name, value)| (name.clone(), Value::String(prop_str(value))))
        .collect();
    obj(vec![
        ("kind".to_string(), Value::String(node.kind.clone())),
        ("ctx".to_string(), Value::String(format!("{:?}", node.ctx))),
        ("props".to_string(), obj(props)),
        (
            "children".to_string(),
            Value::Array(node.children.iter().map(tree_json).collect()),
        ),
    ])
}

fn layout_json(node: &Node, input: &ViewerInput<'_>) -> nexa_http::Value {
    use nexa_http::Value;
    // Re-run the 9C layout for the JSON document (same deterministic
    // function and inputs as the HTML panel — identical frames).
    let pipeline = TextPipeline::bundled(FontScale::One).expect("text pipeline");
    let metrics = pipeline.typography().metrics_id(pipeline.stack());
    let viewport = Viewport::new(
        nexa_ui::layout::Lu::from_raw(input.viewport.width_dp * 64),
        nexa_ui::layout::Lu::from_raw(input.viewport.height_dp * 64),
        Direction::Ltr,
        MetricsId(metrics.0.clone()),
    );
    let measurements = LayoutMeasurements::default();
    let ir = nexa_ui::layout::layout_committed(node, viewport, &pipeline, &measurements)
        .expect("layout succeeded for HTML panel");
    fn box_json(b: &nexa_ui::layout::LayoutBox) -> Value {
        obj(vec![
            ("kind".to_string(), Value::String(format!("{:?}", b.kind))),
            (
                "frame".to_string(),
                obj(vec![
                    ("x".to_string(), Value::Number(f64::from(b.frame.x.raw()))),
                    ("y".to_string(), Value::Number(f64::from(b.frame.y.raw()))),
                    (
                        "width".to_string(),
                        Value::Number(f64::from(b.frame.width.raw())),
                    ),
                    (
                        "height".to_string(),
                        Value::Number(f64::from(b.frame.height.raw())),
                    ),
                ]),
            ),
            (
                "clip".to_string(),
                b.clip
                    .as_ref()
                    .map(|c| {
                        obj(vec![
                            ("x".to_string(), Value::Number(f64::from(c.x.raw()))),
                            ("y".to_string(), Value::Number(f64::from(c.y.raw()))),
                            ("width".to_string(), Value::Number(f64::from(c.width.raw()))),
                            (
                                "height".to_string(),
                                Value::Number(f64::from(c.height.raw())),
                            ),
                        ])
                    })
                    .unwrap_or(Value::Null),
            ),
            ("overflow".to_string(), Value::Bool(b.overflow)),
            (
                "children".to_string(),
                Value::Array(b.children.iter().map(box_json).collect()),
            ),
        ])
    }
    box_json(&ir.root)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::errors::{DiagnosticKind, Placeholder, PreviewDiagnostic};
    use crate::provenance::{InputRef, Mode, Provenance};
    use crate::svg::{SvgPipelineConfig, ViewportSpec};
    use nexa_ui::{Context, Key, PropValue};

    fn node(kind: &str, key: u64, props: Vec<(String, PropValue)>, children: Vec<Node>) -> Node {
        Node {
            kind: kind.to_string(),
            ctx: Context::root().child(key, Key::index(key)),
            props,
            children,
        }
    }

    fn sample_tree() -> Node {
        node(
            "Column",
            0,
            vec![],
            vec![
                node(
                    "Text",
                    1,
                    vec![("text".to_string(), PropValue::Str("hi & <bye>".to_string()))],
                    vec![],
                ),
                node(
                    "Button",
                    2,
                    vec![("label".to_string(), PropValue::Str("tap".to_string()))],
                    vec![],
                ),
            ],
        )
    }

    fn sample_artifact(root: Option<Node>) -> PreviewArtifact {
        let mut provenance = Provenance::new(Mode::Interpreted);
        provenance.fixture_inputs.push(InputRef {
            label: "fixture.json".to_string(),
            digest: "sha256:abc123".to_string(),
        });
        PreviewArtifact {
            root,
            frame: String::new(),
            provenance,
            diagnostics: vec![PreviewDiagnostic::new(
                DiagnosticKind::UnsupportedInPreview,
                "nav is out-of-subset <b>bold</b>".to_string(),
            )],
            placeholders: vec![Placeholder {
                kind: DiagnosticKind::UnsupportedInPreview,
                label: "nav placeholder".to_string(),
            }],
            inspector: nexa_http::Value::Object(
                [(
                    "states".to_string(),
                    nexa_http::Value::Object(
                        [(
                            "count".to_string(),
                            nexa_http::Value::String("5".to_string()),
                        )]
                        .into_iter()
                        .collect(),
                    ),
                )]
                .into_iter()
                .collect(),
            ),
        }
    }

    fn sample_bundle(root: Option<Node>) -> (PreviewArtifact, ViewerBundle) {
        let artifact = sample_artifact(root);
        let svg = match &artifact.root {
            Some(root) => {
                let config = SvgPipelineConfig {
                    viewport: ViewportSpec {
                        width_dp: 200,
                        height_dp: 200,
                    },
                    theme: "nexa-light".to_string(),
                    bounds: false,
                    badge: true,
                };
                crate::svg::render_svg(root, &config, None, &artifact.provenance).unwrap()
            }
            None => crate::svg::error_document("no root", &artifact.provenance, 200, 200),
        };
        let input = ViewerInput {
            artifact: &artifact,
            svg: &svg,
            viewport: ViewportSpec {
                width_dp: 200,
                height_dp: 200,
            },
            theme: "nexa-light",
            bounds: false,
        };
        let bundle = render_bundle(&input).unwrap();
        (artifact, bundle)
    }

    #[test]
    fn viewer_renders_every_required_pane_with_real_content() {
        let (_artifact, bundle) = sample_bundle(Some(sample_tree()));
        let html = &bundle.html;
        // All W5-row panes.
        for pane in [
            "SVG canvas",
            "Component tree",
            "Layout hierarchy",
            "State &amp; properties",
            "Viewport",
            "Errors &amp; warnings",
            "Preview fixtures &amp; mocks",
            "Supported animation information",
            "Provenance",
        ] {
            assert!(html.contains(pane), "missing pane: {pane}");
        }
        // Real content: component kinds, escaped text, layout frames,
        // inspector state, viewport numbers, diagnostics, fixtures,
        // animation status, provenance.
        assert!(html.contains("hi &amp; &lt;bye&gt;"));
        assert!(html.contains("Button"));
        assert!(html.contains("LU ("));
        assert!(html.contains("count"));
        assert!(html.contains("200x200 dp (12800x12800 LU)"));
        assert!(html.contains("E0516") || html.contains("nav is out-of-subset"));
        assert!(html.contains("fixture.json"));
        assert!(html.contains("sha256:abc123"));
        assert!(html.contains("declared empty in preview v1"));
        assert!(html.contains("determinism_key"));
        // Every pane is labelled by mode (W5 row).
        assert!(
            html.matches("SIMULATED PREVIEW").count() >= 9,
            "every pane must be labelled by mode"
        );
        // JSON data document carries the same facts.
        assert!(bundle.json.contains("nexa.preview.web/v1"));
        assert!(bundle.json.contains("hi & <bye>") || bundle.json.contains("hi &amp;"));
        assert!(bundle.json.contains("sha256:abc123"));
    }

    #[test]
    fn hostile_text_is_escaped_in_every_surface() {
        let hostile = "</svg><script>alert(1)</script><img src=x onerror=alert(2)>";
        let tree = node(
            "Text",
            1,
            vec![("text".to_string(), PropValue::Str(hostile.to_string()))],
            vec![],
        );
        let (_artifact, bundle) = sample_bundle(Some(tree));
        // The hostile string may appear only as escaped text (inert), never
        // as live markup: no raw tags from content, no script elements.
        assert!(
            !bundle.html.contains("<script"),
            "script tag must never appear"
        );
        assert!(!bundle.html.contains("<img"), "no img element may appear");
        assert!(
            bundle
                .html
                .contains("&lt;/svg&gt;&lt;script&gt;alert(1)&lt;/script&gt;"),
            "hostile text must show in escaped form"
        );
    }

    #[test]
    fn sanitize_svg_strips_executable_and_external_constructs() {
        let hostile = r#"<svg xmlns="http://www.w3.org/2000/svg">
<!DOCTYPE svg [<!ENTITY xxe "boom">]>
<script>alert(1)</script>
<rect onerror="alert(2)" x="0" opacity="0.5" width="10" height="10"/>
<a href="javascript:alert(3)"><rect width="1" height="1"/></a>
<image href="https://evil.example/x.png"/>
<image xlink:href="file:///etc/passwd"/>
<foreignObject><iframe src="https://evil"></iframe></foreignObject>
<g onclick="alert(4)"><circle r="1"/></g>
<use href="data:text/html,<script>1</script>"/>
</svg>"#;
        let clean = sanitize_svg(hostile);
        for needle in [
            "<script",
            "alert(",
            "onerror",
            "onclick",
            "javascript:",
            "https://",
            "file:",
            "foreignObject",
            "iframe",
            "DOCTYPE",
            "ENTITY",
            "data:text/html",
        ] {
            assert!(
                !clean.contains(needle),
                "sanitizer leaked `{needle}`: {clean}"
            );
        }
        // Legitimate content survives (opacity is not an event handler).
        assert!(clean.contains("opacity=\"0.5\""), "{clean}");
        assert!(clean.contains("circle"), "{clean}");
    }

    #[test]
    fn sanitize_preserves_generated_svg_including_provenance_comment() {
        let (_artifact, bundle) = sample_bundle(Some(sample_tree()));
        let clean = sanitize_svg(&bundle.svg);
        assert!(
            clean.contains("nexa.preview.provenance/v1"),
            "provenance comment survives"
        );
        assert!(clean.contains("provenance-badge"), "badge is never cropped");
        assert!(clean.contains("tap"), "content survives");
    }

    #[test]
    fn page_has_no_scripts_no_handlers_and_no_external_loads() {
        let (_artifact, bundle) = sample_bundle(Some(sample_tree()));
        let html = &bundle.html;
        assert!(!html.contains("<script"), "page is script-free");
        assert!(!html.contains("fetch("), "no fetch");
        assert!(!html.contains("XMLHttpRequest"), "no XHR");
        assert!(!html.contains("file://"), "no file URLs");
        // No fetchable host references (href/src must not be http(s)).
        assert!(!html.contains("href=\"http"), "no external links");
        assert!(!html.contains("src=\"http"), "no external sources");
        assert!(!html.contains("https://evil"));
        // Strict CSP present in the document.
        assert!(html.contains(CSP), "CSP meta present");
    }

    #[test]
    fn bundle_is_byte_identical_and_golden_hashed() {
        let render = || {
            let (_artifact, bundle) = sample_bundle(Some(sample_tree()));
            bundle
        };
        let (a, b) = (render(), render());
        assert_eq!(a.html, b.html);
        assert_eq!(a.json, b.json);
        assert_eq!(a.svg, b.svg);
        let mut all = a.html.clone();
        all.push_str(&a.json);
        all.push_str(&a.svg);
        let hash = nexa_codegen::sha256::hex(all.as_bytes());
        assert_eq!(
            hash, "3615fc591c4d142ee5daf37535a096acc08abbb68ef04a499bbf28bab5ff011c",
            "viewer documents changed — review and update the golden hash deliberately"
        );
    }

    #[test]
    fn missing_root_renders_error_panels_never_a_crash() {
        let (_artifact, bundle) = sample_bundle(None);
        assert!(bundle.html.contains("tree unavailable"));
        assert!(bundle.html.contains("layout unavailable"));
        assert!(
            bundle.json.contains("component_tree\":null")
                || bundle.json.contains("\"component_tree\": null")
        );
        // Even without a tree the mode labels and provenance are surfaced.
        assert!(bundle.html.contains("SIMULATED PREVIEW"));
        assert!(bundle.html.contains("determinism_key"));
    }
}
