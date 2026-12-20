//! Nexa Studio bundle generator (Workstream 6 / Phase 10 10F).
//!
//! The Studio shell is a **web-based, read-only** staged developer
//! interface built strictly on the surfaces unblocked by 10B–10E:
//!
//! - the 10B preview engine output (TUI frame, inspector envelope,
//!   provenance, diagnostics),
//! - the 10C/10D SVG projection (rendered through the 10E consumer
//!   contract, sanitized),
//! - existing structured CLI surfaces passed in as plain documents
//!   (project/manifest = build graph, symbol outline, `nexa-diag`
//!   projections, build status/logs).
//!
//! This module never links parser/sema/HIR/compiler internals: every
//! panel consumes pre-serialized structured data (PREVIEW_ARCHITECTURE
//! §7 W6 row: "use LSP/structured APIs (not compiler internals)" — the
//! structured surfaces are the `nexa inspect`-style documents assembled
//! by the CLI). Untrusted content handling reuses the 10E trust
//! boundary verbatim (`crate::web` escaping + SVG sanitizer + strict
//! CSP); see `docs/ui/WEB_VIEWER.md` §3 and `docs/tooling/STUDIO.md`.

use nexa_http::Value;

use crate::engine::PreviewArtifact;
use crate::svg::ViewportSpec;
use crate::web::{CSP, escape_html, sanitize_svg};

/// Canonical Studio session schema (`studio.json`).
pub const STUDIO_SCHEMA: &str = "nexa.studio.session/v1";
/// Structured project explorer document schema (inspect-style).
pub const PROJECT_SCHEMA: &str = "nexa.studio.project/v1";
/// Symbol outline document schema.
pub const OUTLINE_SCHEMA: &str = "nexa.studio.outline/v1";
/// TUI frame document name in the bundle.
pub const TUI_DOC: &str = "frame.txt";

/// Cap on the total bundle (bounded resources; 64 MiB output budget).
pub const MAX_STUDIO_BYTES: usize = 64 * 1024 * 1024;

/// One symbol-outline entry (projection of the frozen parser's item list —
/// no parallel parsing, no new UI semantics).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutlineItem {
    /// Item kind as written (`component`, `function`, `struct`, …).
    pub kind: String,
    /// Declared name.
    pub name: String,
    /// 1-based line of the item's span start.
    pub line: u32,
}

/// The read-only source file shown by the code view.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceFile {
    /// Display path (as presented by the CLI).
    pub path: String,
    /// Full source text (untrusted — always escaped on output).
    pub content: String,
    /// sha256 hex of the content (provenance-grade identity).
    pub sha256: String,
}

/// One project target (bin/lib) in the project explorer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TargetDoc {
    /// Target name.
    pub name: String,
    /// Source root path relative to the package directory.
    pub path: String,
    /// Whether this is the library target.
    pub is_lib: bool,
}

/// One dependency edge in the project/build graph.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DependencyDoc {
    /// Dependency name as written.
    pub name: String,
    /// Path dependency location, when local.
    pub path: Option<String>,
    /// Requested features.
    pub features: Vec<String>,
    /// Whether the dependency is optional.
    pub optional: bool,
}

/// Structured project document (inspect-style; derived by the CLI from
/// the existing manifest/build-graph surface — `nexa_build::manifest`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectDoc {
    /// Manifest display path.
    pub manifest_path: String,
    /// Package name.
    pub name: String,
    /// Version string (verbatim).
    pub version: String,
    /// Language edition.
    pub edition: String,
    /// Bin targets.
    pub bins: Vec<TargetDoc>,
    /// Library target, when declared.
    pub lib: Option<TargetDoc>,
    /// Dependency graph edges (deterministic order).
    pub dependencies: Vec<DependencyDoc>,
    /// Declared features (name → activations).
    pub features: Vec<(String, Vec<String>)>,
    /// Workspace member globs.
    pub workspace_members: Vec<String>,
}

/// One recorded build/session step (existing CLI outputs, verbatim).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuildStep {
    /// Step name (`load source`, `parse`, `check`, `preview evaluate`, …).
    pub name: String,
    /// Whether the step succeeded.
    pub ok: bool,
    /// Short human detail (untrusted — escaped on output).
    pub detail: String,
}

/// All inputs of one Studio session (structured surfaces only).
#[derive(Debug)]
pub struct StudioInput<'a> {
    /// The 10B preview artifact (tree, inspector, provenance, diagnostics).
    pub artifact: &'a PreviewArtifact,
    /// The 10C/10D SVG projection body (untrusted — sanitized on output).
    pub svg: &'a str,
    /// The 10B TUI frame text (untrusted — escaped on output).
    pub tui_frame: &'a str,
    /// Viewport of the preview session.
    pub viewport: ViewportSpec,
    /// Theme name of the preview session.
    pub theme: &'a str,
    /// Whether the SVG carries bounds overlays.
    pub bounds: bool,
    /// The code view's source file.
    pub source: &'a SourceFile,
    /// Symbol outline (frozen-parser projection).
    pub outline: &'a [OutlineItem],
    /// Project explorer document (manifest/build graph), when a package
    /// context was found.
    pub project: Option<ProjectDoc>,
    /// `nexa-diag` JSON projection text (the same diagnostic list the CLI
    /// prints — never re-worded or re-coded).
    pub diagnostics_json: &'a str,
    /// Build status + log steps of this session.
    pub build_steps: &'a [BuildStep],
}

/// The deterministic Studio bundle documents.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StudioBundle {
    /// The Studio shell page (script-free).
    pub html: String,
    /// Canonical `nexa.studio.session/v1` data document.
    pub json: String,
    /// Sanitized SVG projection.
    pub svg: String,
    /// TUI frame text document.
    pub tui: String,
    /// Page stylesheet (external — the CSP has no inline-style grant).
    pub css: String,
}

impl StudioBundle {
    /// Document table in stable order (name, content-type, bytes).
    #[must_use]
    pub fn documents(&self) -> Vec<(&'static str, &'static str, &str)> {
        vec![
            ("studio.html", "text/html; charset=utf-8", &self.html),
            ("studio.json", "application/json; charset=utf-8", &self.json),
            ("frame.svg", "image/svg+xml", &self.svg),
            (TUI_DOC, "text/plain; charset=utf-8", &self.tui),
            ("style.css", "text/css; charset=utf-8", &self.css),
        ]
    }

    /// Lookup a document body by exact name (fixed allowlist).
    #[must_use]
    pub fn document(&self, name: &str) -> Option<&str> {
        self.documents()
            .into_iter()
            .find(|(n, _, _)| *n == name)
            .map(|(_, _, b)| b)
    }
}

fn obj(entries: Vec<(String, Value)>) -> Value {
    Value::Object(entries.into_iter().collect())
}

fn s(v: &str) -> Value {
    Value::String(v.to_string())
}

/// Renders the deterministic Studio bundle from the structured surfaces.
pub fn render_studio_bundle(input: &StudioInput<'_>) -> Result<StudioBundle, String> {
    let svg_doc = sanitize_svg(input.svg);
    let css = style_css();
    let json = session_json(input, &svg_doc);
    let html = studio_html(input, &svg_doc);
    let tui = input.tui_frame.to_string();
    let bundle = StudioBundle {
        html,
        json,
        svg: svg_doc,
        tui,
        css,
    };
    let total: usize = bundle.html.len()
        + bundle.json.len()
        + bundle.svg.len()
        + bundle.tui.len()
        + bundle.css.len();
    if total > MAX_STUDIO_BYTES {
        return Err(format!(
            "studio bundle exceeds {MAX_STUDIO_BYTES} bytes (bounded output)"
        ));
    }
    Ok(bundle)
}

fn style_css() -> String {
    let mut css = String::new();
    css.push_str("/* nexa.studio/v1 stylesheet — external by CSP (no inline styles). */\n");
    css.push_str(
        "body { font-family: sans-serif; margin: 0; background: #f6f7f9; color: #1b1f24; }\n",
    );
    css.push_str("header { background: #232a33; color: #fff; padding: 12px 20px; }\n");
    css.push_str("main { padding: 16px 20px; }\n");
    css.push_str("section { background: #fff; border: 1px solid #d7dce2; border-radius: 6px; margin: 0 0 16px; padding: 12px 16px; }\n");
    css.push_str("h2 { font-size: 15px; margin: 0 0 8px; }\n");
    css.push_str("h3 { font-size: 13px; margin: 10px 0 6px; }\n");
    css.push_str("table { border-collapse: collapse; width: 100%; font-size: 12px; }\n");
    css.push_str("th, td { border: 1px solid #d7dce2; padding: 4px 8px; text-align: left; vertical-align: top; }\n");
    css.push_str("th { background: #eef1f4; }\n");
    css.push_str("pre { background: #f4f6f8; border: 1px solid #d7dce2; padding: 8px; overflow-x: auto; font-size: 12px; margin: 0; }\n");
    css.push_str("code { font-family: ui-monospace, monospace; }\n");
    css.push_str(".mode { display: inline-block; background: #b45309; color: #fff; border-radius: 3px; padding: 1px 6px; font-size: 10px; letter-spacing: .4px; vertical-align: middle; }\n");
    css.push_str(".badge { background: #b45309; color: #fff; border-radius: 3px; padding: 1px 6px; font-size: 10px; letter-spacing: .5px; }\n");
    css.push_str(".dim { color: #59636e; font-size: 11px; }\n");
    css.push_str(".unavailable { color: #6b7280; font-style: italic; }\n");
    css.push_str(".step-ok { color: #146c2e; }\n");
    css.push_str(".step-fail { color: #a4171b; }\n");
    css.push_str(".ln { color: #8a939d; user-select: none; display: inline-block; width: 4ch; text-align: right; margin-right: 12px; }\n");
    css
}

fn mode_label(mode: &str) -> String {
    format!(
        "<span class=\"mode\">SIMULATED PREVIEW · {}</span>",
        escape_html(mode)
    )
}

/// Section wrapper: every pane is labelled by mode (W6 row inherits the
/// mandatory mode labelling of ADR-0031).
fn section(title: &str, mode: &str, body: &str) -> String {
    format!(
        "<section>\n<h2>{} {}</h2>\n{}\n</section>\n",
        escape_html(title),
        mode_label(mode),
        body
    )
}

fn table(headers: &[&str], rows: &[Vec<String>]) -> String {
    let mut out = String::from("<table><thead><tr>");
    for h in headers {
        out.push_str(&format!("<th>{}</th>", escape_html(h)));
    }
    out.push_str("</tr></thead><tbody>");
    for row in rows {
        out.push_str("<tr>");
        for cell in row {
            out.push_str(&format!("<td>{}</td>", escape_html(cell)));
        }
        out.push_str("</tr>");
    }
    out.push_str("</tbody></table>");
    out
}

fn pre(text: &str) -> String {
    format!("<pre><code>{}</code></pre>", escape_html(text))
}

fn svg_inline(svg_doc: &str) -> String {
    let mut s = svg_doc.to_string();
    if s.starts_with("<?xml")
        && let Some(end) = s.find("?>")
    {
        s = s[end + 2..].trim_start().to_string();
    }
    s
}

fn studio_html(input: &StudioInput<'_>, svg_doc: &str) -> String {
    let p = &input.artifact.provenance;
    let mut html = String::new();
    html.push_str("<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n");
    html.push_str("<title>Nexa Studio (simulated preview session)</title>\n");
    html.push_str(&format!(
        "<meta http-equiv=\"Content-Security-Policy\" content=\"{CSP}\">\n"
    ));
    html.push_str("<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n");
    html.push_str("<link rel=\"stylesheet\" href=\"style.css\">\n");
    html.push_str("</head>\n<body>\n");
    html.push_str("<header>\n<h1>Nexa Studio — staged developer interface</h1>\n");
    html.push_str(&format!(
        "<p>{badge} Read-only simulated session. No pixel-perfect native claim; no state mutation (OQ-PRV-02 OPEN). LSP editor integration, NACR recovery history, and the agent API are Phase 11 — not implemented here.</p>\n",
        badge = mode_label("studio shell")
    ));
    html.push_str("</header>\n<main>\n");

    // 1. Project explorer.
    html.push_str(&section(
        "Project explorer",
        "build graph",
        &project_panel(input),
    ));

    // 2. Code view (read-only + symbol outline).
    html.push_str(&section(
        "Code view (read-only)",
        "frozen parser projection",
        &code_panel(input),
    ));

    // 3. Diagnostics (nexa-diag projections).
    html.push_str(&section(
        "Diagnostics",
        "nexa-diag projection",
        &diagnostics_panel(input),
    ));

    // 4. Build status + logs.
    html.push_str(&section(
        "Build status & build logs",
        "session transcript",
        &build_panel(input),
    ));

    // 5. Preview panel (TUI + SVG side by side).
    html.push_str(&section(
        "Preview panel (TUI + SVG)",
        p.mode.as_str(),
        &format!(
            "<h3>TUI preview (10B)</h3>\n{}\n<h3>SVG preview (10C/10D)</h3>\n<div>{}</div>\n",
            pre(input.tui_frame),
            svg_inline(svg_doc)
        ),
    ));

    // 6. Component inspector.
    html.push_str(&section(
        "Component inspector",
        "inspector read-only",
        &component_panel(input),
    ));

    // 7. State inspector.
    html.push_str(&section(
        "State inspector",
        "inspector read-only",
        &state_panel(input),
    ));

    // 8. TUI output viewer.
    html.push_str(&section(
        "TUI output viewer",
        "frame text",
        &pre(input.tui_frame),
    ));

    // 9. SVG viewer (10E consumer contract).
    html.push_str(&section(
        "SVG viewer",
        "10E consumer contract",
        &format!("<div>{}</div>\n<p class=\"dim\">Provenance comment and SIMULATED PREVIEW badge preserved; sanitizer drops script/handler/URL constructs.</p>\n", svg_inline(svg_doc)),
    ));

    // 10. Recovery history — honest Phase 11 deferral, no fake content.
    html.push_str(&section(
        "Recovery history",
        "not available",
        "<p class=\"unavailable\">Not available — NACR / recovery engine is Phase 11. This panel renders no history and fabricates none.</p>\n",
    ));

    // 11. Editor / LSP — honest Phase 11 deferral.
    html.push_str(&section(
        "Editor (LSP)",
        "not available",
        "<p class=\"unavailable\">Not available — full LSP-backed editor integration is Phase 11. The code view above is a basic read-only projection only.</p>\n",
    ));

    // 12. Provenance summary + OPEN items.
    html.push_str(&section(
        "Provenance & open items",
        "provenance",
        &provenance_panel(input),
    ));

    html.push_str("</main>\n</body>\n</html>\n");
    html
}

fn project_panel(input: &StudioInput<'_>) -> String {
    let mut out = String::new();
    match &input.project {
        Some(doc) => {
            out.push_str(&format!(
                "<p>Package <b>{}</b> {} (edition {}) — manifest <code>{}</code> (structured manifest/build-graph surface).</p>\n",
                escape_html(&doc.name),
                escape_html(&doc.version),
                escape_html(&doc.edition),
                escape_html(&doc.manifest_path),
            ));
            let mut rows: Vec<Vec<String>> = Vec::new();
            for t in &doc.bins {
                rows.push(vec!["bin".to_string(), t.name.clone(), t.path.clone()]);
            }
            if let Some(lib) = &doc.lib {
                rows.push(vec!["lib".to_string(), lib.name.clone(), lib.path.clone()]);
            }
            out.push_str("<h3>Targets</h3>\n");
            out.push_str(&table(&["kind", "name", "source root"], &rows));
            out.push_str("<h3>Dependency graph</h3>\n");
            let rows: Vec<Vec<String>> = doc
                .dependencies
                .iter()
                .map(|d| {
                    vec![
                        d.name.clone(),
                        d.path
                            .clone()
                            .unwrap_or_else(|| "(registry/git)".to_string()),
                        d.features.join(", "),
                        if d.optional {
                            "optional".to_string()
                        } else {
                            "required".to_string()
                        },
                    ]
                })
                .collect();
            if rows.is_empty() {
                out.push_str("<p class=\"dim\">No dependencies declared.</p>\n");
            } else {
                out.push_str(&table(&["name", "path", "features", "kind"], &rows));
            }
            if !doc.features.is_empty() {
                out.push_str("<h3>Features</h3>\n");
                let rows: Vec<Vec<String>> = doc
                    .features
                    .iter()
                    .map(|(n, items)| vec![n.clone(), items.join(", ")])
                    .collect();
                out.push_str(&table(&["feature", "activates"], &rows));
            }
            if !doc.workspace_members.is_empty() {
                out.push_str(&format!(
                    "<h3>Workspace members</h3>\n{}\n",
                    pre(&doc.workspace_members.join("\n"))
                ));
            }
        }
        None => {
            out.push_str(
                "<p class=\"dim\">No package manifest in context — single-file session. The project explorer falls back to the source-unit inventory below.</p>\n",
            );
        }
    }
    out.push_str("<h3>Source inventory</h3>\n");
    out.push_str(&table(
        &["path", "bytes", "sha256"],
        &[vec![
            input.source.path.clone(),
            input.source.content.len().to_string(),
            input.source.sha256.clone(),
        ]],
    ));
    out
}

fn code_panel(input: &StudioInput<'_>) -> String {
    let mut out = String::new();
    out.push_str(&format!(
        "<p class=\"dim\">Read-only source view of <code>{}</code> (sha256 {}). Full LSP-backed editor integration is Phase 11 (deferred).</p>\n",
        escape_html(&input.source.path),
        escape_html(&input.source.sha256),
    ));
    out.push_str("<h3>Symbol outline (frozen-parser item projection)</h3>\n");
    if input.outline.is_empty() {
        out.push_str("<p class=\"dim\">No top-level items parsed.</p>\n");
    } else {
        let rows: Vec<Vec<String>> = input
            .outline
            .iter()
            .map(|i| vec![i.kind.clone(), i.name.clone(), i.line.to_string()])
            .collect();
        out.push_str(&table(&["kind", "name", "line"], &rows));
    }
    out.push_str("<h3>Source</h3>\n");
    let numbered: String = input
        .source
        .content
        .lines()
        .enumerate()
        .map(|(n, line)| format!("<span class=\"ln\">{}</span>{}", n + 1, escape_html(line)))
        .collect::<Vec<_>>()
        .join("\n");
    out.push_str(&format!("<pre><code>{numbered}</code></pre>\n"));
    out
}

fn diagnostics_panel(input: &StudioInput<'_>) -> String {
    let mut out = String::from(
        "<p class=\"dim\">Alternate projection of the same <code>nexa-diag</code> diagnostic list the CLI emits (codes and spans preserved, never re-worded).</p>\n",
    );
    out.push_str(&pre(input.diagnostics_json));
    out
}

fn build_panel(input: &StudioInput<'_>) -> String {
    let mut rows: Vec<Vec<String>> = Vec::new();
    for step in input.build_steps {
        rows.push(vec![
            step.name.clone(),
            if step.ok {
                "ok".to_string()
            } else {
                "failed".to_string()
            },
            step.detail.clone(),
        ]);
    }
    if rows.is_empty() {
        rows.push(vec![
            "session".to_string(),
            "ok".to_string(),
            "no steps recorded".to_string(),
        ]);
    }
    let overall = if input.build_steps.iter().all(|s| s.ok) {
        "success"
    } else {
        "failed"
    };
    let mut out = format!("<p>Session status: <b>{overall}</b></p>\n");
    out.push_str(&table(&["step", "status", "detail"], &rows));
    out.push_str("<h3>Build log</h3>\n");
    let log: String = input
        .build_steps
        .iter()
        .map(|s| {
            format!(
                "[{}] {}: {}",
                if s.ok { " ok " } else { "FAIL" },
                s.name,
                s.detail
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    out.push_str(&pre(&log));
    out
}

fn component_panel(input: &StudioInput<'_>) -> String {
    let mut out = String::from(
        "<p class=\"dim\">Read-only <code>nexa.ui.state-inspector/v1</code> component projection (session-local snapshot; OQ-UI-22 transport/authorization stays OPEN). No mutation triggers (OQ-PRV-02 OPEN).</p>\n",
    );
    let mut rows: Vec<Vec<String>> = Vec::new();
    if let Value::Object(map) = &input.artifact.inspector
        && let Some(Value::Array(components)) = map.get("components")
    {
        for c in components {
            if let Value::Object(cmap) = c {
                let name = match cmap.get("name") {
                    Some(Value::String(v)) => v.clone(),
                    _ => String::new(),
                };
                let path = match cmap.get("path") {
                    Some(Value::String(v)) => v.clone(),
                    _ => String::new(),
                };
                rows.push(vec![name, path]);
            }
        }
    }
    if rows.is_empty() {
        out.push_str("<p class=\"dim\">No component instances in this session.</p>\n");
    } else {
        out.push_str(&table(&["name", "path"], &rows));
    }
    out
}

fn state_panel(input: &StudioInput<'_>) -> String {
    let mut out = String::from(
        "<p class=\"dim\">Read-only state snapshot (<code>nexa.ui.state-inspector/v1</code>); values as reported by the engine. Studio surfaces snapshots locally — it does not define a network inspector protocol (OQ-UI-22 stays OPEN).</p>\n",
    );
    let mut rows: Vec<Vec<String>> = Vec::new();
    if let Value::Object(map) = &input.artifact.inspector
        && let Some(Value::Array(components)) = map.get("components")
    {
        for c in components {
            if let Value::Object(cmap) = c {
                let path = match cmap.get("path") {
                    Some(Value::String(v)) => v.clone(),
                    _ => String::new(),
                };
                if let Some(Value::Array(states)) = cmap.get("states") {
                    for st in states {
                        if let Value::Object(smap) = st {
                            let member = match smap.get("member") {
                                Some(Value::String(v)) => v.clone(),
                                _ => String::new(),
                            };
                            let value = match smap.get("value") {
                                Some(Value::String(v)) => v.clone(),
                                Some(v) => crate::web::value_to_json_string(v),
                                None => String::new(),
                            };
                            rows.push(vec![path.clone(), member, value]);
                        }
                    }
                }
            }
        }
    }
    if rows.is_empty() {
        out.push_str("<p class=\"dim\">No state entries in this session.</p>\n");
    } else {
        out.push_str(&table(&["component", "member", "value"], &rows));
    }
    out
}

fn provenance_panel(input: &StudioInput<'_>) -> String {
    let p = &input.artifact.provenance;
    let mut rows = vec![
        vec![
            "schema".to_string(),
            crate::provenance::PROVENANCE_SCHEMA.to_string(),
        ],
        vec!["mode".to_string(), p.mode.as_str().to_string()],
        vec!["badge".to_string(), p.mode.badge().to_string()],
        vec!["determinism_key".to_string(), p.determinism_key.clone()],
        vec![
            "incomplete".to_string(),
            if p.incomplete {
                "true".to_string()
            } else {
                "false".to_string()
            },
        ],
    ];
    for f in &p.fixture_inputs {
        rows.push(vec![format!("fixture {}", f.label), f.digest.clone()]);
    }
    let mut out = table(&["field", "value"], &rows);
    out.push_str(
        "<h3>Open items (recorded, not resolved)</h3>\n<p class=\"dim\">OQ-UI-21 (workflow), OQ-UI-22 (inspector transport/authorization), OQ-UI-23 (fixture codecs/selectors), OQ-PRV-01 (PNG), OQ-PRV-02 (mutation triggers), OQ-PRV-03 (hot reload), OQ-PRV-04 (native harness grants). Phase 11 deferrals: LSP editor, NACR recovery history, agent API.</p>\n",
    );
    out
}

fn session_json(input: &StudioInput<'_>, svg_doc: &str) -> String {
    use nexa_http::Value as V;
    let p = &input.artifact.provenance;

    let outline: Vec<V> = input
        .outline
        .iter()
        .map(|i| {
            obj(vec![
                ("kind".to_string(), s(&i.kind)),
                ("name".to_string(), s(&i.name)),
                ("line".to_string(), V::Number(f64::from(i.line))),
            ])
        })
        .collect();

    let steps: Vec<V> = input
        .build_steps
        .iter()
        .map(|st| {
            obj(vec![
                ("name".to_string(), s(&st.name)),
                ("ok".to_string(), V::Bool(st.ok)),
                ("detail".to_string(), s(&st.detail)),
            ])
        })
        .collect();

    let project = match &input.project {
        Some(doc) => {
            let targets: Vec<V> = doc
                .bins
                .iter()
                .map(|t| {
                    obj(vec![
                        ("kind".to_string(), s("bin")),
                        ("name".to_string(), s(&t.name)),
                        ("path".to_string(), s(&t.path)),
                    ])
                })
                .chain(doc.lib.iter().map(|t| {
                    obj(vec![
                        ("kind".to_string(), s("lib")),
                        ("name".to_string(), s(&t.name)),
                        ("path".to_string(), s(&t.path)),
                    ])
                }))
                .collect();
            let deps: Vec<V> = doc
                .dependencies
                .iter()
                .map(|d| {
                    obj(vec![
                        ("name".to_string(), s(&d.name)),
                        ("path".to_string(), d.path.as_deref().map_or(V::Null, s)),
                        (
                            "features".to_string(),
                            V::Array(d.features.iter().map(|f| s(f)).collect()),
                        ),
                        ("optional".to_string(), V::Bool(d.optional)),
                    ])
                })
                .collect();
            let features: Vec<V> = doc
                .features
                .iter()
                .map(|(n, items)| {
                    obj(vec![
                        ("name".to_string(), s(n)),
                        (
                            "activates".to_string(),
                            V::Array(items.iter().map(|i| s(i)).collect()),
                        ),
                    ])
                })
                .collect();
            obj(vec![
                ("schema".to_string(), s(PROJECT_SCHEMA)),
                ("manifest_path".to_string(), s(&doc.manifest_path)),
                ("name".to_string(), s(&doc.name)),
                ("version".to_string(), s(&doc.version)),
                ("edition".to_string(), s(&doc.edition)),
                ("targets".to_string(), V::Array(targets)),
                ("dependencies".to_string(), V::Array(deps)),
                ("features".to_string(), V::Array(features)),
                (
                    "workspace_members".to_string(),
                    V::Array(doc.workspace_members.iter().map(|m| s(m)).collect()),
                ),
            ])
        }
        None => V::Null,
    };

    let provenance = obj(vec![
        (
            "schema".to_string(),
            s(crate::provenance::PROVENANCE_SCHEMA),
        ),
        ("mode".to_string(), s(p.mode.as_str())),
        ("badge".to_string(), s(p.mode.badge())),
        ("determinism_key".to_string(), s(&p.determinism_key)),
        ("incomplete".to_string(), V::Bool(p.incomplete)),
    ]);

    let doc = obj(vec![
        ("schema".to_string(), s(STUDIO_SCHEMA)),
        ("project".to_string(), project),
        (
            "outline".to_string(),
            obj(vec![
                ("schema".to_string(), s(OUTLINE_SCHEMA)),
                ("items".to_string(), V::Array(outline)),
            ]),
        ),
        (
            "code".to_string(),
            obj(vec![
                ("path".to_string(), s(&input.source.path)),
                ("sha256".to_string(), s(&input.source.sha256)),
                (
                    "bytes".to_string(),
                    V::Number(input.source.content.len() as f64),
                ),
            ]),
        ),
        (
            "diagnostics".to_string(),
            // The nexa-diag projection is embedded verbatim as structured
            // JSON (canonical via sorted-key re-serialization).
            crate::web::parse_json_value(input.diagnostics_json),
        ),
        ("build_steps".to_string(), V::Array(steps)),
        (
            "viewport".to_string(),
            crate::web::viewport_value(input.viewport, input.theme, input.bounds),
        ),
        (
            "preview".to_string(),
            obj(vec![
                ("svg".to_string(), s(svg_doc)),
                ("tui_frame".to_string(), s(input.tui_frame)),
                ("inspector".to_string(), input.artifact.inspector.clone()),
                (
                    "diagnostics".to_string(),
                    crate::web::diagnostics_value(&input.artifact.diagnostics),
                ),
                (
                    "placeholders".to_string(),
                    crate::web::placeholders_value(&input.artifact.placeholders),
                ),
            ]),
        ),
        (
            "deferred".to_string(),
            obj(vec![
                (
                    "lsp_editor".to_string(),
                    s("phase-11: not implemented (basic read-only code view only)"),
                ),
                (
                    "recovery_history".to_string(),
                    s("phase-11: not available (NACR / recovery engine) — no history fabricated"),
                ),
                ("agent_api".to_string(), s("phase-11: not implemented")),
            ]),
        ),
        ("provenance".to_string(), provenance),
    ]);
    crate::web::value_to_json_string(&doc)
}

/// Deterministic byte fingerprint over the studio documents (test hook).
#[must_use]
pub fn bundle_fingerprint(bundle: &StudioBundle) -> String {
    let mut all = bundle.html.clone();
    all.push_str(&bundle.json);
    all.push_str(&bundle.svg);
    all.push_str(&bundle.tui);
    all.push_str(&bundle.css);
    nexa_codegen::sha256::hex(all.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::errors::{DiagnosticKind, PreviewDiagnostic};
    use crate::provenance::{Mode, Provenance};
    use crate::svg::ViewportSpec;
    use nexa_ui::{Context, Key, Node, PropValue};

    fn node(kind: &str, key: u64, props: Vec<(String, PropValue)>, children: Vec<Node>) -> Node {
        Node {
            kind: kind.to_string(),
            ctx: Context::root().child(key, Key::index(key)),
            props,
            children,
        }
    }

    fn sample_artifact() -> PreviewArtifact {
        let root = node(
            "Column",
            0,
            vec![],
            vec![node(
                "Text",
                1,
                vec![(
                    "text".to_string(),
                    PropValue::Str("hello studio".to_string()),
                )],
                vec![],
            )],
        );
        PreviewArtifact {
            root: Some(root),
            frame: String::new(),
            provenance: Provenance::new(Mode::Interpreted),
            diagnostics: vec![PreviewDiagnostic::new(
                DiagnosticKind::UnsupportedInPreview,
                "nav is out-of-subset".to_string(),
            )],
            placeholders: vec![],
            inspector: crate::web::parse_json_value(
                r#"{"schema":"nexa.ui.state-inspector/v1","access":"read-only","components":[{"name":"Main","path":"root/Main","states":[{"member":"count","value":"5"}]}]}"#,
            ),
        }
    }

    fn sample_source() -> SourceFile {
        SourceFile {
            path: "app.nx".to_string(),
            content: "pub component Main() {\n    view {\n        Text(text: \"hi\")\n    }\n}\n"
                .to_string(),
            sha256: "sha256:src123".to_string(),
        }
    }

    fn sample_input<'a>(
        artifact: &'a PreviewArtifact,
        svg: &'a str,
        tui: &'a str,
        source: &'a SourceFile,
        outline: &'a [OutlineItem],
        project: Option<ProjectDoc>,
        steps: &'a [BuildStep],
    ) -> StudioInput<'a> {
        StudioInput {
            artifact,
            svg,
            tui_frame: tui,
            viewport: ViewportSpec {
                width_dp: 200,
                height_dp: 200,
            },
            theme: "nexa-light",
            bounds: false,
            source,
            outline,
            project,
            diagnostics_json: r#"[{"code":"E0516","message":"nav is out-of-subset"}]"#,
            build_steps: steps,
        }
    }

    fn sample_bundle(
        with_project: bool,
    ) -> (StudioBundle, SourceFile, Vec<OutlineItem>, Vec<BuildStep>) {
        let artifact = sample_artifact();
        let svg = crate::svg::render_svg(
            artifact.root.as_ref().unwrap(),
            &crate::svg::SvgPipelineConfig {
                viewport: ViewportSpec {
                    width_dp: 200,
                    height_dp: 200,
                },
                theme: "nexa-light".to_string(),
                bounds: false,
                badge: true,
            },
            None,
            &artifact.provenance,
        )
        .unwrap();
        let tui = "SIMULATED PREVIEW (interpreted)\n[hello studio]\n";
        let source = sample_source();
        let outline = vec![OutlineItem {
            kind: "component".to_string(),
            name: "Main".to_string(),
            line: 1,
        }];
        let steps = vec![
            BuildStep {
                name: "load source".to_string(),
                ok: true,
                detail: "app.nx".to_string(),
            },
            BuildStep {
                name: "parse".to_string(),
                ok: true,
                detail: "1 item".to_string(),
            },
            BuildStep {
                name: "check".to_string(),
                ok: true,
                detail: "0 errors".to_string(),
            },
            BuildStep {
                name: "preview evaluate".to_string(),
                ok: true,
                detail: "interpreted".to_string(),
            },
        ];
        let project = with_project.then(|| ProjectDoc {
            manifest_path: "nexa.toml".to_string(),
            name: "demo-app".to_string(),
            version: "0.1.0".to_string(),
            edition: "2027".to_string(),
            bins: vec![TargetDoc {
                name: "demo-app".to_string(),
                path: "src/main.nx".to_string(),
                is_lib: false,
            }],
            lib: None,
            dependencies: vec![DependencyDoc {
                name: "utils".to_string(),
                path: Some("../utils".to_string()),
                features: vec!["default".to_string()],
                optional: false,
            }],
            features: vec![("std".to_string(), vec!["default".to_string()])],
            workspace_members: vec!["crates/*".to_string()],
        });
        let input = sample_input(&artifact, &svg, tui, &source, &outline, project, &steps);
        let bundle = render_studio_bundle(&input).unwrap();
        (bundle, source, outline, steps)
    }

    #[test]
    fn studio_renders_every_workstream_panel_from_existing_surfaces() {
        let (bundle, _source, _outline, _steps) = sample_bundle(true);
        let html = &bundle.html;
        // All Workstream-6 panels.
        for panel in [
            "Project explorer",
            "Code view (read-only)",
            "Diagnostics",
            "Build status &amp; build logs",
            "Preview panel (TUI + SVG)",
            "Component inspector",
            "State inspector",
            "TUI output viewer",
            "SVG viewer",
            "Recovery history",
            "Editor (LSP)",
            "Provenance &amp; open items",
        ] {
            assert!(html.contains(panel), "missing panel: {panel}");
        }
        // Real content from each structured surface.
        assert!(html.contains("demo-app"), "project name shown");
        assert!(html.contains("../utils"), "dependency edge shown");
        assert!(html.contains("crates/*"), "workspace members shown");
        assert!(html.contains("component"), "outline kind shown");
        assert!(
            html.contains("hello studio"),
            "source + preview content shown"
        );
        assert!(html.contains("E0516"), "diagnostics projection shown");
        assert!(html.contains("preview evaluate"), "build step shown");
        assert!(html.contains("root/Main"), "component inspector shown");
        assert!(html.contains("count"), "state inspector shown");
        assert!(html.contains("provenance-badge"), "SVG badge preserved");
        assert!(
            html.contains("nexa.preview.provenance/v1"),
            "provenance comment preserved"
        );
        // Structured data document.
        assert!(bundle.json.contains(STUDIO_SCHEMA));
        assert!(bundle.json.contains(PROJECT_SCHEMA));
        assert!(bundle.json.contains(OUTLINE_SCHEMA));
        assert!(bundle.json.contains("nexa.ui.state-inspector/v1"));
    }

    #[test]
    fn hostile_content_is_neutralized_in_every_panel() {
        let artifact = sample_artifact();
        let svg = r#"<svg xmlns="http://www.w3.org/2000/svg"><script>alert(1)</script><rect opacity="0.5" width="1" height="1"/><image href="https://evil/x"/></svg>"#;
        let tui = "<script>alert(2)</script>frame text";
        let source = SourceFile {
            path: "app.nx".to_string(),
            content: "</pre><script>alert(3)</script><img src=x onerror=alert(4)>".to_string(),
            sha256: "sha256:x".to_string(),
        };
        let outline = vec![OutlineItem {
            kind: "component".to_string(),
            name: "<b onclick=alert(5)>Evil".to_string(),
            line: 1,
        }];
        let steps = vec![BuildStep {
            name: "check".to_string(),
            ok: false,
            detail: "<iframe src=javascript:alert(6)>".to_string(),
        }];
        let input = sample_input(&artifact, svg, tui, &source, &outline, None, &steps);
        let bundle = render_studio_bundle(&input).unwrap();
        // Handler names may only exist inside escaped text (inert), never as
        // live markup: no raw tags from content, no script/url constructs.
        for needle in ["<script", "<img", "<iframe", "https://evil"] {
            assert!(!bundle.html.contains(needle), "leaked `{needle}`");
        }
        assert!(
            bundle.html.contains("&lt;script&gt;"),
            "hostile text shown escaped"
        );
        assert!(
            bundle.html.contains("onerror=alert(4)&gt;"),
            "handler only as escaped text"
        );
        // URL schemes may only exist inside escaped text (inert); the
        // sanitized standalone SVG carries none at all.
        assert!(
            bundle.html.contains("src=javascript:alert(6)&gt;"),
            "url scheme only escaped"
        );
        assert!(
            !bundle.svg.contains("javascript:"),
            "svg carries no url scheme"
        );
        // Sanitized standalone SVG also carries nothing executable.
        for needle in ["<script", "https://", "onerror"] {
            assert!(!bundle.svg.contains(needle), "svg leaked `{needle}`");
        }
        assert!(bundle.svg.contains("opacity="), "legit content survives");
    }

    #[test]
    fn deferred_panels_are_honestly_marked_unavailable() {
        let (bundle, _, _, _) = sample_bundle(false);
        let html = &bundle.html;
        // Recovery history: Phase 11, no fake content.
        assert!(html.contains("Not available — NACR / recovery engine is Phase 11"));
        assert!(html.contains("fabricates none"));
        // LSP editor: Phase 11 deferral.
        assert!(html.contains("full LSP-backed editor integration is Phase 11"));
        // Agent API deferred marker in the structured document.
        assert!(bundle.json.contains("phase-11: not implemented"));
        // No invented recovery entries anywhere.
        assert!(!bundle.json.contains("recovery_entries"));
        assert!(!html.contains("recovery_entry"));
    }

    #[test]
    fn provenance_and_mode_labels_are_surfaced() {
        let (bundle, _, _, _) = sample_bundle(true);
        let html = &bundle.html;
        assert!(html.contains("determinism_key"), "provenance summary shown");
        assert!(html.contains("SIMULATED PREVIEW"), "mode labels shown");
        assert!(
            html.matches("SIMULATED PREVIEW").count() >= 12,
            "every pane labelled by mode"
        );
        assert!(bundle.json.contains("\"determinism_key\""));
        assert!(bundle.json.contains("interpreted"));
    }

    #[test]
    fn bundle_is_byte_identical_and_golden_hashed() {
        let render = || sample_bundle(true).0;
        let (a, b) = (render(), render());
        assert_eq!(a.html, b.html);
        assert_eq!(a.json, b.json);
        assert_eq!(a.svg, b.svg);
        assert_eq!(a.tui, b.tui);
        let hash = bundle_fingerprint(&a);
        assert_eq!(
            hash, "d0a9df322545a73c9edcb3aba74c78921d6b2a0beec782a0b353009eda10648c",
            "studio documents changed — review and update the golden hash deliberately"
        );
    }

    #[test]
    fn missing_and_empty_inputs_render_honest_panels() {
        let artifact = PreviewArtifact {
            root: None,
            frame: String::new(),
            provenance: Provenance::new(Mode::StaticAnalysis),
            diagnostics: vec![],
            placeholders: vec![],
            inspector: crate::web::parse_json_value("{}"),
        };
        let svg = crate::svg::error_document("no root component", &artifact.provenance, 200, 200);
        let source = SourceFile {
            path: "empty.nx".to_string(),
            content: String::new(),
            sha256: "sha256:empty".to_string(),
        };
        let input = sample_input(&artifact, &svg, "", &source, &[], None, &[]);
        let bundle = render_studio_bundle(&input).unwrap();
        assert!(bundle.html.contains("No package manifest in context"));
        assert!(bundle.html.contains("No top-level items parsed"));
        assert!(
            bundle
                .html
                .contains("No component instances in this session")
        );
        assert!(bundle.html.contains("No state entries in this session"));
        assert!(bundle.html.contains("No package manifest in context"));
        // JSON handles the absent project as null and empty lists.
        assert!(
            bundle.json.contains("\"project\":null") || bundle.json.contains("\"project\": null")
        );
        // Mode labels still present even for empty sessions.
        assert!(bundle.html.contains("SIMULATED PREVIEW"));
    }
}
