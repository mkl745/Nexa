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
use nexa_http::Value;

/// Canonical JSON string for a `nexa_http::Value` (sorted keys).
pub(crate) fn value_to_json_string(v: &Value) -> String {
    v.to_json_string()
}

/// Parses JSON text into a `Value`; on malformed input keeps the raw text
/// as a string (a viewer panel must never crash on a bad side document).
pub(crate) fn parse_json_value(text: &str) -> Value {
    Value::parse(text).unwrap_or_else(|_| Value::String(text.to_string()))
}

/// Viewport structured value (dp + LU + theme + direction + bounds).
pub(crate) fn viewport_value(viewport: ViewportSpec, theme: &str, bounds: bool) -> Value {
    obj(vec![
        (
            "width_dp".to_string(),
            Value::Number(f64::from(viewport.width_dp)),
        ),
        (
            "height_dp".to_string(),
            Value::Number(f64::from(viewport.height_dp)),
        ),
        (
            "width_lu".to_string(),
            Value::Number(f64::from(viewport.width_dp * 64)),
        ),
        (
            "height_lu".to_string(),
            Value::Number(f64::from(viewport.height_dp * 64)),
        ),
        ("theme".to_string(), Value::String(theme.to_string())),
        ("bounds".to_string(), Value::Bool(bounds)),
        ("dir".to_string(), Value::String("ltr".to_string())),
    ])
}

/// Diagnostics structured value (code + name + message).
pub(crate) fn diagnostics_value(diagnostics: &[crate::errors::PreviewDiagnostic]) -> Value {
    Value::Array(
        diagnostics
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
    )
}

/// Placeholders structured value (code + label).
pub(crate) fn placeholders_value(placeholders: &[crate::errors::Placeholder]) -> Value {
    Value::Array(
        placeholders
            .iter()
            .map(|p| {
                obj(vec![
                    ("code".to_string(), Value::String(p.kind.code().to_string())),
                    ("label".to_string(), Value::String(p.label.clone())),
                ])
            })
            .collect(),
    )
}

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
            viewport_value(input.viewport, input.theme, input.bounds),
        ),
        ("provenance".to_string(), artifact.provenance.to_value()),
        ("component_tree".to_string(), tree),
        ("layout".to_string(), layout),
        ("inspector".to_string(), artifact.inspector.clone()),
        (
            "diagnostics".to_string(),
            diagnostics_value(&artifact.diagnostics),
        ),
        (
            "placeholders".to_string(),
            placeholders_value(&artifact.placeholders),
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

// ---------------------------------------------------------------------------
// Local viewer server (PREVIEW_ARCHITECTURE §5.4 / SECURITY_MODEL T8)
// ---------------------------------------------------------------------------

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};

/// CSPRNG session token delegated to OS primitives (`/dev/urandom`;
/// SECURITY_MODEL §4: never roll custom cryptography). 32 bytes, hex.
pub fn session_token() -> Result<String, String> {
    use std::io::Read as _;
    let mut f = std::fs::File::open("/dev/urandom")
        .map_err(|e| format!("cannot read OS CSPRNG (/dev/urandom): {e}"))?;
    let mut bytes = [0u8; 32];
    f.read_exact(&mut bytes)
        .map_err(|e| format!("cannot read OS CSPRNG: {e}"))?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

/// Maximum accepted request header block (bounded resources, T8).
const MAX_HEADER_BYTES: usize = 8 * 1024;
/// Request read/write timeout.
const IO_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);

/// A fixed document table for the local server (name, content-type, body).
/// The table IS the routing allowlist: only these exact names are served —
/// the server never reads host files (§5.4 / T8).
#[derive(Debug, Clone)]
pub struct ServerDocs {
    /// Root document name served at `/` (e.g. `viewer.html`, `studio.html`).
    pub root: &'static str,
    /// Documents as (name, content-type, body), deterministic order.
    pub docs: Vec<(&'static str, &'static str, String)>,
}

impl ServerDocs {
    /// Exact-name lookup (fixed allowlist).
    #[must_use]
    pub fn lookup(&self, name: &str) -> Option<(&str, &str)> {
        self.docs
            .iter()
            .find(|(n, _, _)| *n == name)
            .map(|(_, ct, body)| (*ct, body.as_str()))
    }
}

/// The §5.4 local viewer server: `127.0.0.1` only, per-session token,
/// strict CSP headers, fixed document allowlist (no arbitrary file reads),
/// GET-only, no request bodies, sequential handling (bounded concurrency).
///
/// `Debug` deliberately omits the session token (it is a transport secret).
impl std::fmt::Debug for ViewerServer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ViewerServer")
            .field("addr", &self.addr)
            .finish_non_exhaustive()
    }
}

pub struct ViewerServer {
    listener: TcpListener,
    addr: SocketAddr,
    token: String,
    docs: ServerDocs,
}

impl ViewerServer {
    /// Binds `127.0.0.1:port` (`0` = ephemeral) for the web viewer bundle.
    pub fn bind(bundle: ViewerBundle, port: u16) -> Result<Self, String> {
        let docs = ServerDocs {
            root: "viewer.html",
            docs: ViewerBundle::NAMES
                .iter()
                .map(|(name, ct)| (*name, *ct, bundle.document(name).unwrap_or("").to_string()))
                .collect(),
        };
        Self::bind_docs(docs, port)
    }

    /// Binds `127.0.0.1:port` (`0` = ephemeral) for an explicit document
    /// table (Studio and other consumers). Refuses any other bind.
    pub fn bind_docs(docs: ServerDocs, port: u16) -> Result<Self, String> {
        let listener = TcpListener::bind(("127.0.0.1", port))
            .map_err(|e| format!("cannot bind 127.0.0.1:{port}: {e}"))?;
        let addr = listener.local_addr().map_err(|e| e.to_string())?;
        Ok(Self {
            listener,
            addr,
            token: session_token()?,
            docs,
        })
    }

    /// The bound local address.
    #[must_use]
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// The per-session token (printed by the CLI as a query parameter).
    #[must_use]
    pub fn token(&self) -> &str {
        &self.token
    }

    /// Sequential accept loop — connection concurrency is bounded at one
    /// (the T8 "concurrency semaphore" in its simplest sound form).
    pub fn serve_forever(&self) -> Result<(), String> {
        for stream in self.listener.incoming() {
            match stream {
                Ok(s) => {
                    let _ = self.handle_stream(s);
                }
                Err(e) => return Err(format!("accept failed: {e}")),
            }
        }
        Ok(())
    }

    /// Handles one connection end-to-end (testable unit).
    pub fn handle_stream(&self, mut stream: TcpStream) -> Result<(), String> {
        let _ = stream.set_read_timeout(Some(IO_TIMEOUT));
        let _ = stream.set_write_timeout(Some(IO_TIMEOUT));
        // Read the header block only, with a hard cap (T8: oversized headers
        // never OOM the server).
        let mut buf = Vec::new();
        let mut chunk = [0u8; 1024];
        loop {
            match stream.read(&mut chunk) {
                Ok(0) => break,
                Ok(n) => {
                    buf.extend_from_slice(&chunk[..n]);
                    if buf.len() > MAX_HEADER_BYTES {
                        let _ = write_response(
                            &mut stream,
                            400,
                            "Bad Request",
                            "text/plain",
                            b"bad request",
                            &[],
                        );
                        discard_input(&mut stream);
                        return Ok(());
                    }
                    if buf.windows(4).any(|w| w == b"\r\n\r\n") {
                        break;
                    }
                }
                Err(_) => {
                    let _ = write_response(
                        &mut stream,
                        408,
                        "Request Timeout",
                        "text/plain",
                        b"timeout",
                        &[],
                    );
                    discard_input(&mut stream);
                    return Ok(());
                }
            }
        }
        let text = String::from_utf8_lossy(&buf);
        let mut lines = text.split("\r\n");
        let request_line = lines.next().unwrap_or("");
        let mut parts = request_line.split(' ');
        let method = parts.next().unwrap_or("");
        let target = parts.next().unwrap_or("");
        let version = parts.next().unwrap_or("");
        if method.is_empty() || target.is_empty() {
            let _ = write_response(
                &mut stream,
                400,
                "Bad Request",
                "text/plain",
                b"bad request",
                &[],
            );
            discard_input(&mut stream);
            let _ = write_response(
                &mut stream,
                400,
                "Bad Request",
                "text/plain",
                b"bad request",
                &[],
            );
            return Ok(());
        }
        if method != "GET" {
            let _ = write_response(
                &mut stream,
                405,
                "Method Not Allowed",
                "text/plain",
                b"GET only",
                &[("Allow", "GET".to_string())],
            );
            discard_input(&mut stream);
            let _ = write_response(
                &mut stream,
                405,
                "Method Not Allowed",
                "text/plain",
                b"GET only",
                &[("Allow", "GET".to_string())],
            );
            return Ok(());
        }
        if !(version == "HTTP/1.1" || version == "HTTP/1.0") {
            let _ = write_response(
                &mut stream,
                400,
                "Bad Request",
                "text/plain",
                b"bad request",
                &[],
            );
            discard_input(&mut stream);
            let _ = write_response(
                &mut stream,
                400,
                "Bad Request",
                "text/plain",
                b"bad request",
                &[],
            );
            return Ok(());
        }
        // Header lines: strict policy — no bodies, no transfer encodings.
        let mut auth_ok = false;
        let mut cookie_token: Option<String> = None;
        let mut query_token: Option<String> = None;
        let mut bad_headers = false;
        for line in lines {
            if line.is_empty() {
                break;
            }
            let Some((name, value)) = line.split_once(':') else {
                bad_headers = true;
                break;
            };
            let name = name.trim().to_ascii_lowercase();
            let value = value.trim();
            match name.as_str() {
                "transfer-encoding" | "content-length" if value != "0" => bad_headers = true,
                "content-length" => {}
                "authorization" => {
                    if let Some(t) = value.strip_prefix("Bearer ") {
                        auth_ok |= constant_time_eq(t.trim(), self.token());
                    }
                }
                "cookie" => {
                    for part in value.split(';') {
                        if let Some(t) = part.trim().strip_prefix("nx_preview_token=") {
                            cookie_token = Some(t.trim().to_string());
                        }
                    }
                }
                _ => {}
            }
            if bad_headers {
                break;
            }
        }
        if bad_headers {
            let _ = write_response(
                &mut stream,
                400,
                "Bad Request",
                "text/plain",
                b"bad request",
                &[],
            );
            discard_input(&mut stream);
            let _ = write_response(
                &mut stream,
                400,
                "Bad Request",
                "text/plain",
                b"bad request",
                &[],
            );
            return Ok(());
        }
        let (path, query) = match target.split_once('?') {
            Some((p, q)) => (p, Some(q)),
            None => (target, None),
        };
        if let Some(q) = query {
            for part in q.split('&') {
                if let Some(t) = part.strip_prefix("token=") {
                    query_token = Some(t.to_string());
                }
            }
        }
        let query_ok = query_token
            .as_deref()
            .is_some_and(|t| constant_time_eq(t, self.token()));
        let cookie_ok = cookie_token
            .as_deref()
            .is_some_and(|t| constant_time_eq(t, self.token()));
        if !(query_ok || cookie_ok || auth_ok) {
            let _ = write_response(
                &mut stream,
                401,
                "Unauthorized",
                "text/plain",
                b"missing or invalid session token",
                &[],
            );
            discard_input(&mut stream);
            let _ = write_response(
                &mut stream,
                401,
                "Unauthorized",
                "text/plain",
                b"missing or invalid session token",
                &[],
            );
            return Ok(());
        }
        // Fixed allowlist routing — anything else is 404 (no file reads, no
        // traversal: the path is matched exactly against document names).
        let name = if path == "/" {
            self.docs.root
        } else {
            path.trim_start_matches('/')
        };
        let Some((content_type, body)) = self.docs.lookup(name) else {
            let _ = write_response(
                &mut stream,
                404,
                "Not Found",
                "text/plain",
                b"not found",
                &[],
            );
            discard_input(&mut stream);
            return Ok(());
        };
        let body = body.as_bytes();
        let mut headers: Vec<(&str, String)> = Vec::new();
        if query_ok {
            // First hit via query token: pin the token to a strict cookie so
            // relative subresource requests authenticate without the token
            // ever entering the page bytes (determinism preserved).
            headers.push((
                "Set-Cookie",
                format!(
                    "nx_preview_token={}; HttpOnly; SameSite=Strict; Path=/",
                    self.token()
                ),
            ));
        }
        write_response(&mut stream, 200, "OK", content_type, body, &headers)?;
        discard_input(&mut stream);
        Ok(())
    }
}

/// Discards any bytes the client still has in flight before closing, so the
/// close is a clean FIN and not an RST that would eat the response.
fn discard_input(stream: &mut TcpStream) {
    let _ = stream.set_nonblocking(true);
    let mut buf = [0u8; 4096];
    for _ in 0..64 {
        match stream.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
    }
    let _ = stream.shutdown(std::net::Shutdown::Write);
}

/// Non-crypto equality for token comparison (tokens are high-entropy; the
/// comparison is not a secret oracle in this local single-user tool).
fn constant_time_eq(a: &str, b: &str) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.bytes()
        .zip(b.bytes())
        .fold(0u8, |acc, (x, y)| acc | (x ^ y))
        == 0
}

/// Writes one strict HTTP/1.1 response with the §5.4 security headers.
fn write_response(
    stream: &mut TcpStream,
    status: u16,
    reason: &str,
    content_type: &str,
    body: &[u8],
    extra: &[(&str, String)],
) -> Result<(), String> {
    let mut out = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\n",
        body.len()
    );
    out.push_str(&format!("Content-Security-Policy: {CSP}\r\n"));
    out.push_str("X-Content-Type-Options: nosniff\r\n");
    out.push_str("Referrer-Policy: no-referrer\r\n");
    out.push_str("Cache-Control: no-store\r\n");
    for (name, value) in extra {
        out.push_str(name);
        out.push_str(": ");
        out.push_str(value);
        out.push_str("\r\n");
    }
    out.push_str("Connection: close\r\n\r\n");
    stream
        .write_all(out.as_bytes())
        .and_then(|()| stream.write_all(body))
        .map_err(|e| format!("write failed: {e}"))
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

    // -------------------------- server (§5.4) ---------------------------

    use std::net::TcpStream;

    fn spawn_server(server: std::sync::Arc<ViewerServer>) -> std::net::SocketAddr {
        let addr = server.addr();
        let s = std::sync::Arc::clone(&server);
        std::thread::spawn(move || {
            let _ = s.serve_forever();
        });
        addr
    }

    fn http_get(addr: std::net::SocketAddr, target: &str, headers: &[String]) -> (u16, String) {
        let mut stream = TcpStream::connect(addr).unwrap();
        let mut req = format!("GET {target} HTTP/1.1\r\nHost: 127.0.0.1\r\n");
        for h in headers {
            req.push_str(h);
            req.push_str("\r\n");
        }
        req.push_str("\r\n");
        stream.write_all(req.as_bytes()).unwrap();
        let mut resp = Vec::new();
        stream.read_to_end(&mut resp).unwrap();
        let text = String::from_utf8_lossy(&resp).to_string();
        let status: u16 = text.split(' ').nth(1).unwrap_or("0").parse().unwrap_or(0);
        (status, text)
    }

    fn http_raw(addr: std::net::SocketAddr, request: &str) -> (u16, String) {
        let mut stream = TcpStream::connect(addr).unwrap();
        stream.write_all(request.as_bytes()).unwrap();
        let mut resp = Vec::new();
        stream.read_to_end(&mut resp).unwrap();
        let text = String::from_utf8_lossy(&resp).to_string();
        let status: u16 = text.split(' ').nth(1).unwrap_or("0").parse().unwrap_or(0);
        (status, text)
    }

    #[test]
    fn server_binds_localhost_only_and_requires_session_token() {
        let (_artifact, bundle) = sample_bundle(Some(sample_tree()));
        let server = std::sync::Arc::new(ViewerServer::bind(bundle, 0).unwrap());
        assert_eq!(
            server.addr().ip(),
            std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST),
            "viewer binds 127.0.0.1 only (§5.4)"
        );
        assert_eq!(server.token().len(), 64, "32 CSPRNG bytes as hex");
        let addr = spawn_server(server);
        // No token -> 401.
        let (status, _) = http_get(addr, "/", &[]);
        assert_eq!(status, 401);
        // Wrong token -> 401.
        let (status, _) = http_get(addr, "/?token=deadbeef", &[]);
        assert_eq!(status, 401);
    }

    #[test]
    fn server_serves_bundle_with_security_headers_and_strict_csp() {
        let (_artifact, bundle) = sample_bundle(Some(sample_tree()));
        let expected_html = bundle.html.clone();
        let expected_json = bundle.json.clone();
        let expected_svg = bundle.svg.clone();
        let expected_css = bundle.css.clone();
        let server = std::sync::Arc::new(ViewerServer::bind(bundle, 0).unwrap());
        let token = server.token().to_string();
        let addr = spawn_server(server);
        // Query token -> 200 with exact bytes + headers + cookie.
        let (status, resp) = http_get(addr, &format!("/?token={token}"), &[]);
        assert_eq!(status, 200);
        assert!(resp.contains(
            "Content-Security-Policy: default-src 'self'; script-src 'self'; object-src 'none'"
        ));
        assert!(resp.contains("X-Content-Type-Options: nosniff"));
        assert!(resp.contains("Set-Cookie: nx_preview_token="));
        assert!(resp.ends_with(&expected_html));
        // Bearer token works for machine clients.
        let (status, resp) = http_get(
            addr,
            "/viewer.json",
            &[format!("Authorization: Bearer {token}")],
        );
        assert_eq!(status, 200);
        assert!(resp.ends_with(&expected_json));
        // Cookie token works for subresources.
        let (status, resp) = http_get(
            addr,
            "/frame.svg",
            &[format!("Cookie: nx_preview_token={token}")],
        );
        assert_eq!(status, 200);
        assert!(resp.ends_with(&expected_svg));
        let (status, resp) = http_get(
            addr,
            "/style.css",
            &[format!("Cookie: nx_preview_token={token}")],
        );
        assert_eq!(status, 200);
        assert!(resp.ends_with(&expected_css));
    }

    #[test]
    fn server_rejects_paths_methods_and_traversal() {
        let (_artifact, bundle) = sample_bundle(Some(sample_tree()));
        let server = std::sync::Arc::new(ViewerServer::bind(bundle, 0).unwrap());
        let token = server.token().to_string();
        let addr = spawn_server(server);
        let auth = || format!("Cookie: nx_preview_token={token}");
        // Unknown paths and traversal attempts are 404 — no file reads.
        for path in [
            "/etc/passwd",
            "/../secret",
            "/..%2fsecret",
            "/%2e%2e/x",
            "/viewer.html/../etc/passwd",
            "/.git/config",
            "/unknown",
        ] {
            let (status, _) = http_get(addr, path, &[auth()]);
            assert_eq!(status, 404, "{path} must be rejected");
        }
        // Non-GET methods are 405.
        let (status, resp) = http_raw(
            addr,
            &format!(
                "POST / HTTP/1.1\r\nHost: x\r\nCookie: nx_preview_token={token}\r\nContent-Length: 0\r\n\r\n"
            ),
        );
        assert_eq!(status, 405);
        assert!(resp.contains("Allow: GET"));
        // Bodies and transfer encodings are rejected (T8 ambiguity policy).
        let (status, _) = http_raw(
            addr,
            &format!(
                "GET /?token={token} HTTP/1.1\r\nHost: x\r\nTransfer-Encoding: chunked\r\n\r\n"
            ),
        );
        assert_eq!(status, 400);
        let (status, _) = http_raw(
            addr,
            &format!("GET /?token={token} HTTP/1.1\r\nHost: x\r\nContent-Length: 5\r\n\r\nhello"),
        );
        assert_eq!(status, 400);
        // Malformed request line is 400.
        let (status, _) = http_raw(addr, "garbage\r\n\r\n");
        assert_eq!(status, 400);
    }

    #[test]
    fn server_caps_oversized_header_blocks() {
        let (_artifact, bundle) = sample_bundle(Some(sample_tree()));
        let server = std::sync::Arc::new(ViewerServer::bind(bundle, 0).unwrap());
        let token = server.token().to_string();
        let addr = spawn_server(server);
        let mut req = format!("GET /?token={token} HTTP/1.1\r\nHost: x\r\n");
        req.push_str(&format!("X-Pad: {}\r\n", "a".repeat(16 * 1024)));
        req.push_str("\r\n");
        let (status, _) = http_raw(addr, &req);
        assert_eq!(status, 400, "oversized header block must be rejected");
    }

    #[test]
    fn session_token_never_leaks_into_served_documents() {
        // Determinism invariant: documents are byte-stable, so the transport
        // secret must never appear in any served body (or the golden hashes
        // would depend on the session).
        let (_artifact, bundle) = sample_bundle(Some(sample_tree()));
        let server = std::sync::Arc::new(ViewerServer::bind(bundle, 0).unwrap());
        let token = server.token().to_string();
        let addr = spawn_server(server);
        for path in ["/", "/viewer.json", "/frame.svg", "/style.css"] {
            let (status, resp) =
                http_get(addr, path, &[format!("Cookie: nx_preview_token={token}")]);
            assert_eq!(status, 200, "{path}");
            let body = resp.split("\r\n\r\n").nth(1).unwrap_or("");
            assert!(!body.contains(&token), "{path} leaked the session token");
        }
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
