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
/// Recovery history document schema (Stage L3 projection of `nexa.nacr.audit/v1`).
pub const RECOVERY_SCHEMA: &str = "nexa.studio.recovery/v1";
/// Editor (LSP) capability matrix schema (Stage L3 projection of `nexa lsp`).
pub const LSP_EDITOR_SCHEMA: &str = "nexa.studio.lsp/v1";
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

/// One NACR recovery audit entry projected from `.nexa/agent-tx/audit.jsonl`
/// (`nexa.nacr.audit/v1`, Stage L3). All string fields are treated as untrusted
/// and HTML-escaped on output.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecoveryEntryDoc {
    /// Transaction identifier (`tx-YYYYMMDD-NNNN`).
    pub tx_id: String,
    /// Unix epoch timestamp (seconds).
    pub timestamp_epoch: u64,
    /// NACR stage (`A`–`E`).
    pub stage: String,
    /// ADR-0009 repair tier (`T0`–`T3`).
    pub tier: String,
    /// Trigger description (`cli:--repair=syntax`, `agent:patch/apply`, …).
    pub trigger: String,
    /// Human-readable reason (untrusted — escaped on output).
    pub reason: String,
    /// Closed approval status enum.
    pub user_approval_status: String,
    /// Rollback state at audit time.
    pub rollback_state: String,
    /// Affected file paths (untrusted — escaped on output).
    pub changed_files: Vec<String>,
}

/// One LSP capability row in the Stage L3 Editor (LSP) panel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LspCapabilityDoc {
    /// LSP method or capability name.
    pub name: String,
    /// Honest status (`implemented` or `unsupported / deferred`).
    pub status: String,
    /// Short boundary detail.
    pub detail: String,
}

/// Structured Stage L3 Editor (LSP) capability matrix and stdio server metadata.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LspEditorDoc {
    /// Launch command for external editors/IDES (`nexa lsp --root <dir>`).
    pub server_command: String,
    /// Transport description (`stdio JSON-RPC 2.0 (Content-Length framed; no TCP socket)`).
    pub transport: String,
    /// Supported LSP protocol versions (`LSP 3.17/3.18`).
    pub protocol_version: String,
    /// Studio itself stays read-only (`true`; `OQ-UI-22` & `OQ-PRV-02` OPEN).
    pub read_only_studio_boundary: bool,
    /// DAP server status (always `false` in Phase 11 — `ADR-0045`).
    pub dap_server: bool,
    /// Advertised Stage L1/L2 capabilities.
    pub capabilities: Vec<LspCapabilityDoc>,
    /// Explicitly unsupported / deferred capabilities (advertised `false` / `null`).
    pub unsupported_capabilities: Vec<String>,
}

impl LspEditorDoc {
    /// Default Stage L1+L2 capability matrix matching `nexa lsp` (`ADR-0045`).
    #[must_use]
    pub fn stage_l1_l2_default() -> Self {
        Self {
            server_command: "nexa lsp --root .".to_string(),
            transport: "stdio JSON-RPC 2.0 (Content-Length framed; no TCP socket)".to_string(),
            protocol_version: "LSP 3.17/3.18".to_string(),
            read_only_studio_boundary: true,
            dap_server: false,
            capabilities: vec![
                LspCapabilityDoc {
                    name: "textDocument/publishDiagnostics".to_string(),
                    status: "implemented (L1)".to_string(),
                    detail: "verbatim nexa-diag schema v1 codes and spans".to_string(),
                },
                LspCapabilityDoc {
                    name: "textDocument/documentSymbol + workspace/symbol".to_string(),
                    status: "implemented (L1)".to_string(),
                    detail: "hierarchical AST items and bounded workspace search".to_string(),
                },
                LspCapabilityDoc {
                    name: "textDocument/hover + definition + references".to_string(),
                    status: "implemented (L1)".to_string(),
                    detail: "SemanticModel types, ownership modes, and resolved sites".to_string(),
                },
                LspCapabilityDoc {
                    name: "textDocument/completion + signatureHelp + documentHighlight".to_string(),
                    status: "implemented (L2)".to_string(),
                    detail: "scope-aware identifiers, member/path triggers, borrow/mut/take".to_string(),
                },
                LspCapabilityDoc {
                    name: "textDocument/codeAction + prepareRename + rename".to_string(),
                    status: "implemented (L2, gated)".to_string(),
                    detail: "T1 preferred / T2 review-required (never T3); approval-gated rename honoring ADR-0034 Core fences".to_string(),
                },
                LspCapabilityDoc {
                    name: "textDocument/inlayHint + formatting + rangeFormatting".to_string(),
                    status: "implemented (L2)".to_string(),
                    detail: "Compact inferred types and trivia-preserving comment-conserving region formatting".to_string(),
                },
            ],
            unsupported_capabilities: vec![
                "callHierarchyProvider (false)".to_string(),
                "typeHierarchyProvider (false)".to_string(),
                "semanticTokensProvider (null)".to_string(),
                "codeLensProvider (false)".to_string(),
                "executeCommandProvider (false)".to_string(),
                "dapServer (false — Stage D2 deferred; ADR-0045)".to_string(),
                "nexaVariableInspection (false)".to_string(),
                "ownershipStateInspection (false)".to_string(),
                "uiStateDebugger (false — OQ-UI-22 & OQ-PRV-02 OPEN)".to_string(),
            ],
        }
    }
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
    /// Real NACR recovery audit entries read from `.nexa/agent-tx/audit.jsonl`
    /// (empty when absent — never fabricated).
    pub recovery_entries: &'a [RecoveryEntryDoc],
    /// Display path of the inspected NACR audit log (e.g. `.nexa/agent-tx/audit.jsonl`).
    pub recovery_audit_path: Option<&'a str>,
    /// Whether `.nexa/agent-tx/audit.jsonl` existed on disk when this bundle was built.
    pub recovery_audit_present: bool,
    /// Real Stage L1+L2 LSP capability matrix & stdio server metadata.
    pub lsp_editor: Option<LspEditorDoc>,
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

fn mode_label(badge: &str, tag: &str) -> String {
    format!(
        "<span class=\"mode\">{} · {}</span>",
        escape_html(badge),
        escape_html(tag)
    )
}

/// Section wrapper: every pane is labelled by the session's mode badge
/// (W6 row inherits the mandatory mode labelling of ADR-0031).
fn section(title: &str, badge: &str, tag: &str, body: &str) -> String {
    format!(
        "<section>\n<h2>{} {}</h2>\n{}\n</section>\n",
        escape_html(title),
        mode_label(badge, tag),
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
    let badge = p.mode.badge();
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
        "<p>{badge} Read-only simulated session. No pixel-perfect native claim; no state mutation (OQ-PRV-02 OPEN, OQ-UI-22 OPEN). Stage L3 surfaces live Stage L1+L2 <code>nexa lsp</code> capabilities and real <code>.nexa/agent-tx/audit.jsonl</code> NACR recovery history (honest empty state when absent; never fabricated). In-browser code mutation, DAP (Stage D2), and live UI state debugging remain unimplemented (ADR-0045).</p>\n",
        badge = mode_label(badge, "studio shell")
    ));
    html.push_str("</header>\n<main>\n");

    // 1. Project explorer.
    html.push_str(&section(
        "Project explorer",
        badge,
        "build graph",
        &project_panel(input),
    ));

    // 2. Code view (read-only + symbol outline).
    html.push_str(&section(
        "Code view (read-only)",
        badge,
        "frozen parser projection",
        &code_panel(input),
    ));

    // 3. Diagnostics (nexa-diag projections).
    html.push_str(&section(
        "Diagnostics",
        badge,
        "nexa-diag projection",
        &diagnostics_panel(input),
    ));

    // 4. Build status + logs.
    html.push_str(&section(
        "Build status & build logs",
        badge,
        "session transcript",
        &build_panel(input),
    ));

    // 5. Preview panel (TUI + SVG side by side).
    html.push_str(&section(
        "Preview panel (TUI + SVG)",
        badge,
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
        badge,
        "inspector read-only",
        &component_panel(input),
    ));

    // 7. State inspector.
    html.push_str(&section(
        "State inspector",
        badge,
        "inspector read-only",
        &state_panel(input),
    ));

    // 8. TUI output viewer.
    html.push_str(&section(
        "TUI output viewer",
        badge,
        "frame text",
        &pre(input.tui_frame),
    ));

    // 9. SVG viewer (10E consumer contract).
    html.push_str(&section(
        "SVG viewer",
        badge,
        "10E consumer contract",
        &format!("<div>{}</div>\n<p class=\"dim\">Provenance comment and mode badge preserved; sanitizer drops script/handler/URL constructs.</p>\n", svg_inline(svg_doc)),
    ));

    // 10. Recovery history (Stage L3 — real `.nexa/agent-tx/audit.jsonl` or honest empty state).
    html.push_str(&section(
        "Recovery history",
        badge,
        if input.recovery_entries.is_empty() {
            "empty / NACR audit log"
        } else {
            "NACR Stage E audit log (read-only)"
        },
        &recovery_panel(input),
    ));

    // 11. Editor / LSP (Stage L3 — real Stage L1+L2 capability matrix, read-only Studio boundary).
    html.push_str(&section(
        "Editor (LSP)",
        badge,
        "Stage L1+L2 stdio server (read-only Studio boundary)",
        &lsp_editor_panel(input),
    ));

    // 12. Provenance summary + OPEN items.
    html.push_str(&section(
        "Provenance & open items",
        badge,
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
        "<p class=\"dim\">Read-only source view of <code>{}</code> (sha256 {}). Connect external editors to <code>nexa lsp</code> over stdio (Stage L1+L2); Studio remains read-only (OQ-UI-22 and OQ-PRV-02 remain OPEN).</p>\n",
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

fn recovery_panel(input: &StudioInput<'_>) -> String {
    let audit_label = input
        .recovery_audit_path
        .unwrap_or(".nexa/agent-tx/audit.jsonl");
    let mut out = String::new();
    out.push_str(&format!(
        "<p class=\"dim\">Read-only projection of NACR Stage E audit records (<code>nexa.nacr.audit/v1</code>) from <code>{}</code>. Studio renders recorded transactions verbatim and never fabricates recovery entries.</p>\n",
        escape_html(audit_label)
    ));
    if input.recovery_entries.is_empty() {
        if input.recovery_audit_present {
            out.push_str(&format!(
                "<p class=\"unavailable\">No NACR recovery transactions recorded in <code>{}</code> (audit log exists and is empty; fabricates none).</p>\n",
                escape_html(audit_label)
            ));
        } else {
            out.push_str(&format!(
                "<p class=\"unavailable\">No NACR recovery audit log found at <code>{}</code> (no recovery transactions recorded in this workspace; fabricates none).</p>\n",
                escape_html(audit_label)
            ));
        }
        return out;
    }
    out.push_str(&format!(
        "<p>Recorded NACR transactions: <b>{}</b> (most recent shown in chronological order).</p>\n",
        input.recovery_entries.len()
    ));
    let rows: Vec<Vec<String>> = input
        .recovery_entries
        .iter()
        .map(|e| {
            vec![
                e.tx_id.clone(),
                e.stage.clone(),
                e.tier.clone(),
                e.trigger.clone(),
                e.user_approval_status.clone(),
                e.rollback_state.clone(),
                e.reason.clone(),
                e.changed_files.join(", "),
            ]
        })
        .collect();
    out.push_str(&table(
        &[
            "tx_id", "stage", "tier", "trigger", "approval", "rollback", "reason", "files",
        ],
        &rows,
    ));
    out
}

fn lsp_editor_panel(input: &StudioInput<'_>) -> String {
    let mut out = String::new();
    let Some(doc) = &input.lsp_editor else {
        out.push_str(
            "<p class=\"unavailable\">LSP capability metadata not supplied for this session. Launch <code>nexa lsp --root .</code> over stdio for Stage L1+L2 language intelligence; Studio remains read-only (OQ-UI-22 and OQ-PRV-02 OPEN).</p>\n",
        );
        return out;
    };
    out.push_str(&format!(
        "<p>Language server: <code>{}</code> ({}, {}). The Studio code view above remains <b>read-only</b> — in-browser mutation triggers and network inspector protocols are not implemented (OQ-UI-22 and OQ-PRV-02 remain OPEN).</p>\n",
        escape_html(&doc.server_command),
        escape_html(&doc.protocol_version),
        escape_html(&doc.transport),
    ));
    out.push_str("<h3>Implemented LSP capabilities (Stage L1+L2)</h3>\n");
    if doc.capabilities.is_empty() {
        out.push_str("<p class=\"dim\">No LSP capabilities supplied.</p>\n");
    } else {
        let rows: Vec<Vec<String>> = doc
            .capabilities
            .iter()
            .map(|c| vec![c.name.clone(), c.status.clone(), c.detail.clone()])
            .collect();
        out.push_str(&table(&["capability", "status", "notes"], &rows));
    }
    out.push_str("<h3>Explicitly unsupported / deferred capabilities (ADR-0045)</h3>\n");
    if doc.unsupported_capabilities.is_empty() {
        out.push_str("<p class=\"dim\">None listed.</p>\n");
    } else {
        let rows: Vec<Vec<String>> = doc
            .unsupported_capabilities
            .iter()
            .map(|u| vec![u.clone(), "unsupported / deferred".to_string()])
            .collect();
        out.push_str(&table(&["capability", "status"], &rows));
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
        "<h3>Open items (recorded, not resolved)</h3>\n<p class=\"dim\">OQ-UI-21 (workflow), OQ-UI-22 (inspector transport/authorization), OQ-UI-23 (fixture codecs/selectors), OQ-PRV-01 (PNG), OQ-PRV-02 (mutation triggers), OQ-PRV-03 (hot reload), OQ-PRV-04 (native harness grants). Stage D2 DAP, native UI state debugging, and in-browser code mutation remain deferred/unimplemented (ADR-0045).</p>\n",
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

    let recovery_entries_val: Vec<V> = input
        .recovery_entries
        .iter()
        .map(|e| {
            obj(vec![
                ("tx_id".to_string(), s(&e.tx_id)),
                (
                    "timestamp_epoch".to_string(),
                    V::Number(e.timestamp_epoch as f64),
                ),
                ("stage".to_string(), s(&e.stage)),
                ("tier".to_string(), s(&e.tier)),
                ("trigger".to_string(), s(&e.trigger)),
                ("reason".to_string(), s(&e.reason)),
                (
                    "user_approval_status".to_string(),
                    s(&e.user_approval_status),
                ),
                ("rollback_state".to_string(), s(&e.rollback_state)),
                (
                    "changed_files".to_string(),
                    V::Array(e.changed_files.iter().map(|f| s(f)).collect()),
                ),
            ])
        })
        .collect();
    let recovery_history = obj(vec![
        ("schema".to_string(), s(RECOVERY_SCHEMA)),
        (
            "audit_path".to_string(),
            input.recovery_audit_path.map_or(V::Null, s),
        ),
        (
            "audit_present".to_string(),
            V::Bool(input.recovery_audit_present),
        ),
        (
            "count".to_string(),
            V::Number(input.recovery_entries.len() as f64),
        ),
        ("entries".to_string(), V::Array(recovery_entries_val)),
    ]);
    let lsp_editor = match &input.lsp_editor {
        Some(doc) => {
            let caps: Vec<V> = doc
                .capabilities
                .iter()
                .map(|c| {
                    obj(vec![
                        ("name".to_string(), s(&c.name)),
                        ("status".to_string(), s(&c.status)),
                        ("detail".to_string(), s(&c.detail)),
                    ])
                })
                .collect();
            let unsup: Vec<V> = doc.unsupported_capabilities.iter().map(|u| s(u)).collect();
            obj(vec![
                ("schema".to_string(), s(LSP_EDITOR_SCHEMA)),
                ("server_command".to_string(), s(&doc.server_command)),
                ("transport".to_string(), s(&doc.transport)),
                ("protocol_version".to_string(), s(&doc.protocol_version)),
                (
                    "read_only_studio_boundary".to_string(),
                    V::Bool(doc.read_only_studio_boundary),
                ),
                ("dap_server".to_string(), V::Bool(doc.dap_server)),
                ("capabilities".to_string(), V::Array(caps)),
                ("unsupported_capabilities".to_string(), V::Array(unsup)),
            ])
        }
        None => V::Null,
    };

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
        ("recovery_history".to_string(), recovery_history),
        ("lsp_editor".to_string(), lsp_editor),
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
                    "in_browser_editor_mutation".to_string(),
                    s(
                        "not implemented (Studio remains read-only; connect external editors to nexa lsp over stdio; OQ-UI-22 & OQ-PRV-02 OPEN)",
                    ),
                ),
                (
                    "dap_and_live_ui_debugger".to_string(),
                    s("not implemented in this release (Stage D2 deferred; ADR-0045)"),
                ),
                (
                    "agent_api_studio_endpoint".to_string(),
                    s(
                        "implemented via stdio `nexa agent serve`; Studio remains read-only without network mutation endpoints",
                    ),
                ),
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
            recovery_entries: &[],
            recovery_audit_path: Some(".nexa/agent-tx/audit.jsonl"),
            recovery_audit_present: false,
            lsp_editor: Some(LspEditorDoc::stage_l1_l2_default()),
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
    fn recovery_and_editor_panels_are_honest_when_empty_and_render_real_data_when_present() {
        let (bundle, _, _, _) = sample_bundle(false);
        let html = &bundle.html;
        // Empty recovery history: honest empty state, never fabricates entries.
        assert!(html.contains("No NACR recovery audit log found"));
        assert!(html.contains("fabricates none"));
        assert!(bundle.json.contains("\"audit_present\":false"));
        assert!(bundle.json.contains("\"count\":0"));
        // Editor (LSP): real Stage L1+L2 capability matrix, read-only Studio boundary, DAP false.
        assert!(html.contains("nexa lsp --root ."));
        assert!(html.contains("textDocument/publishDiagnostics"));
        assert!(html.contains("dapServer (false"));
        assert!(html.contains("OQ-UI-22 and OQ-PRV-02 remain OPEN"));
        assert!(bundle.json.contains("\"schema\":\"nexa.studio.lsp/v1\""));
        assert!(bundle.json.contains("\"read_only_studio_boundary\":true"));
        assert!(bundle.json.contains("\"dap_server\":false"));

        // Now verify real NACR recovery entries render safely with HTML/XSS neutralization.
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
        let source = sample_source();
        let outline = vec![];
        let steps = vec![];
        let entries = vec![RecoveryEntryDoc {
            tx_id: "tx-20261224-0001".to_string(),
            timestamp_epoch: 1_797_523_200,
            stage: "E".to_string(),
            tier: "T1".to_string(),
            trigger: "cli:--repair=syntax <b>xss</b>".to_string(),
            reason: "inserted missing `)` <script>alert(9)</script>".to_string(),
            user_approval_status: "auto_applied_t1".to_string(),
            rollback_state: "available".to_string(),
            changed_files: vec!["src/main.nx".to_string()],
        }];
        let mut input = sample_input(&artifact, &svg, "", &source, &outline, None, &steps);
        input.recovery_entries = &entries;
        input.recovery_audit_present = true;
        let with_hist = render_studio_bundle(&input).unwrap();
        assert!(with_hist.html.contains("tx-20261224-0001"));
        assert!(with_hist.html.contains("inserted missing `)`"));
        assert!(!with_hist.html.contains("<script"));
        assert!(!with_hist.html.contains("<b>xss</b>"));
        assert!(
            with_hist
                .html
                .contains("&lt;script&gt;alert(9)&lt;/script&gt;")
        );
        assert!(with_hist.json.contains("\"count\":1"));
        assert!(with_hist.json.contains("tx-20261224-0001"));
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
            hash, "f86ef2e185d2a756fbb8a35aec662b5184186f7858073281b4b955f87d704097",
            "studio documents changed — review and update the golden hash deliberately"
        );
    }

    // ------------------- local server (S5.4 boundary) -------------------

    use crate::web::{ServerDocs, ViewerServer};
    use std::io::{Read, Write};
    use std::net::TcpStream;

    fn studio_server(bundle: StudioBundle) -> (std::sync::Arc<ViewerServer>, std::net::SocketAddr) {
        let docs = ServerDocs {
            root: "studio.html",
            docs: bundle
                .documents()
                .into_iter()
                .map(|(n, ct, body)| (n, ct, body.to_string()))
                .collect(),
        };
        let server = std::sync::Arc::new(ViewerServer::bind_docs(docs, 0).unwrap());
        let addr = server.addr();
        let s = std::sync::Arc::clone(&server);
        std::thread::spawn(move || {
            let _ = s.serve_forever();
        });
        (server, addr)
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
    fn studio_server_serves_doc_set_with_token_and_security_headers() {
        let (bundle, _, _, _) = sample_bundle(true);
        let (html, json, svg, tui) = (
            bundle.html.clone(),
            bundle.json.clone(),
            bundle.svg.clone(),
            bundle.tui.clone(),
        );
        let (server, addr) = studio_server(bundle);
        let token = server.token().to_string();
        assert_eq!(
            server.addr().ip(),
            std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST),
            "studio binds 127.0.0.1 only"
        );
        // Missing token -> 401 on every path.
        let (status, _) = http_get(addr, "/", &[]);
        assert_eq!(status, 401);
        // Root + every document byte-exact with the strict CSP.
        for (path, expected) in [
            ("/?token=__T__", html.as_str()),
            ("/studio.html", html.as_str()),
            ("/studio.json", json.as_str()),
            ("/frame.svg", svg.as_str()),
            ("/frame.txt", tui.as_str()),
            ("/style.css", ""),
        ] {
            let path = path.replace("__T__", &token);
            let (status, resp) =
                http_get(addr, &path, &[format!("Cookie: nx_preview_token={token}")]);
            assert_eq!(status, 200, "{path}");
            assert!(
                resp.contains("Content-Security-Policy: default-src 'self'; script-src 'self'; object-src 'none'"),
                "{path} carries the strict CSP"
            );
            if !expected.is_empty() {
                assert!(resp.ends_with(expected), "{path} body byte-exact");
            }
        }
    }

    #[test]
    fn studio_server_rejects_traversal_methods_and_bodies() {
        let (bundle, _, _, _) = sample_bundle(true);
        let (server, addr) = studio_server(bundle);
        let token = server.token().to_string();
        let auth = || format!("Cookie: nx_preview_token={token}");
        for path in [
            "/etc/passwd",
            "/../secret",
            "/%2e%2e/x",
            "/studio.html/../etc/passwd",
            "/.git/config",
            "/unknown",
            "/frame.bin",
        ] {
            let (status, _) = http_get(addr, path, &[auth()]);
            assert_eq!(status, 404, "{path} must be rejected");
        }
        let (status, resp) = http_raw(
            addr,
            &format!(
                "POST / HTTP/1.1\r\nHost: x\r\nCookie: nx_preview_token={token}\r\nContent-Length: 0\r\n\r\n"
            ),
        );
        assert_eq!(status, 405);
        assert!(resp.contains("Allow: GET"));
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
        // The session token never appears in served document bodies.
        let (status, resp) = http_get(
            addr,
            "/studio.html",
            &[format!("Authorization: Bearer {token}")],
        );
        assert_eq!(status, 200);
        let body = resp.split("\r\n\r\n").nth(1).unwrap_or("");
        assert!(!body.contains(&token), "token leaked into studio.html");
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
        // Mode labels still present even for empty sessions (the badge
        // follows the session mode — STATIC ANALYSIS here).
        assert!(bundle.html.contains("STATIC ANALYSIS"));
    }
}
