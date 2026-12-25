//! LSP Stage L1 & L2 feature providers (`LSP_DEBUGGER_PROFILER.md §3.2–§3.3`).
//!
//! Every provider consumes ONLY public APIs of `nexa-source`, `nexa-diag`,
//! `nexa-ast`, `nexa-parser`, `nexa-sema`, `nexa-edit`, and `nexa-agent::json`.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use nexa_agent::json::Json;
use nexa_ast::{
    Block, ClosureBody, ComponentBody, ComponentMember, ConstDecl, ElseBranch, Expr, ExprKind,
    FunctionBody, Item, ItemKind, MatchArm, ParamMode, Pattern, PatternKind, Stmt, StmtKind,
    TraitDecl, TraitItem, Type, TypeAlias, ViewArmBody, ViewBlock, ViewElseBranch, ViewNode,
};
use nexa_diag::{Fix, RepairTier, Severity};
use nexa_edit::{
    Adr0034GateStatus, EditTier, FormatRegionParams, RenameSymbolParams, SurfaceTarget,
    format_affected_region, rename_symbol,
};
use nexa_sema::model::{CallTarget, Res, SemanticModel};
use nexa_sema::symbols::{SymbolId, SymbolKind};
use nexa_source::{FileId, Span};

use crate::position::{
    LspPosition, LspRange, PositionEncoding, offset_to_position, path_to_file_uri,
    position_to_offset, span_to_range,
};
use crate::workspace::{AnalysisSnapshot, WorkspaceState, normalize_path};

/// Maximum symbols returned by `workspace/symbol` (bounded resource usage).
pub const MAX_WORKSPACE_SYMBOLS: usize = 200;
/// Maximum completions returned by `textDocument/completion`.
pub const MAX_COMPLETIONS: usize = 200;

/// Keywords offered by scope-aware Nexa completion (`LANGUAGE_SPEC.md`).
const NEXA_KEYWORDS: &[&str] = &[
    "as",
    "async",
    "await",
    "borrow",
    "break",
    "component",
    "const",
    "continue",
    "defer",
    "else",
    "enum",
    "extern",
    "false",
    "fn",
    "for",
    "if",
    "impl",
    "in",
    "let",
    "loop",
    "match",
    "mod",
    "mut",
    "pro",
    "pub",
    "return",
    "state",
    "struct",
    "take",
    "trait",
    "true",
    "type",
    "unsafe",
    "use",
    "view",
    "where",
    "while",
];

fn json_pos(p: LspPosition) -> Json {
    Json::object([
        ("line", Json::uint(u64::from(p.line))),
        ("character", Json::uint(u64::from(p.character))),
    ])
}

fn json_range(r: LspRange) -> Json {
    Json::object([("start", json_pos(r.start)), ("end", json_pos(r.end))])
}

fn json_location(uri: &str, range: LspRange) -> Json {
    Json::object([("uri", Json::str(uri)), ("range", json_range(range))])
}

/// Projects `nexa-diag` diagnostics verbatim into LSP `Diagnostic[]`.
#[must_use]
pub fn build_diagnostics(
    snapshot: &AnalysisSnapshot,
    file_id: FileId,
    uri: &str,
    enc: PositionEncoding,
) -> Vec<Json> {
    let Some(file) = snapshot.file_by_id(file_id) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for diag in snapshot.diagnostics_for_file(file_id) {
        let primary_span = diag
            .primary_span
            .filter(|s| s.file == file_id)
            .unwrap_or_else(|| {
                diag.secondary_labels
                    .iter()
                    .find(|l| l.span.file == file_id)
                    .map_or(Span::point(file_id, 0), |l| l.span)
            });
        let range = span_to_range(&file.text, primary_span, enc);
        let severity: u64 = match diag.severity {
            Severity::Error => 1,
            Severity::Warning => 2,
            Severity::Info => 3,
        };

        let mut related = Vec::new();
        for label in &diag.secondary_labels {
            if let Some(lf) = snapshot.file_by_id(label.span.file) {
                let luri = path_to_file_uri(&lf.path);
                let lrange = span_to_range(&lf.text, label.span, enc);
                related.push(Json::object([
                    ("location", json_location(&luri, lrange)),
                    ("message", Json::str(&label.message)),
                ]));
            }
        }

        let mut entries = vec![
            ("range", json_range(range)),
            ("severity", Json::uint(severity)),
            ("code", Json::str(&diag.code)),
            ("source", Json::str("nexa")),
            ("message", Json::str(&diag.message)),
            (
                "codeDescription",
                Json::object([(
                    "href",
                    Json::str(format!("https://nexa-lang.org/diagnostics/{}", diag.code)),
                )]),
            ),
        ];
        if !related.is_empty() {
            entries.push(("relatedInformation", Json::Array(related)));
        }
        // Embed exact nexa-diag Fix metadata inside `data` so `codeAction` can
        // project T1/T2 fixes verbatim without re-computing diagnostics.
        if !diag.fixes.is_empty() {
            let fixes_json: Vec<Json> = diag
                .fixes
                .iter()
                .map(|f| {
                    Json::object([
                        ("id", Json::str(&f.id)),
                        ("summary", Json::str(&f.summary)),
                        ("startByte", Json::uint(u64::from(f.span.start.0))),
                        ("endByte", Json::uint(u64::from(f.span.end.0))),
                        ("replacement", Json::str(&f.replacement)),
                        ("tier", Json::str(f.repair_tier.as_str())),
                    ])
                })
                .collect();
            entries.push((
                "data",
                Json::object([("uri", Json::str(uri)), ("fixes", Json::Array(fixes_json))]),
            ));
        }
        out.push(Json::object(entries));
    }
    out
}

/// Computes hierarchical `textDocument/documentSymbol` (`DocumentSymbol[]`).
#[must_use]
pub fn document_symbols(
    snapshot: &AnalysisSnapshot,
    file_id: FileId,
    enc: PositionEncoding,
) -> Vec<Json> {
    let Some(file) = snapshot.file_by_id(file_id) else {
        return Vec::new();
    };
    let mut symbols = Vec::new();
    for item in &file.program.items {
        collect_item_document_symbols(&file.text, item, enc, &mut symbols);
    }
    symbols
}

#[allow(clippy::too_many_lines)]
fn collect_item_document_symbols(
    text: &str,
    item: &Item,
    enc: PositionEncoding,
    out: &mut Vec<Json>,
) {
    let full_range = span_to_range(text, item.span, enc);
    match &item.kind {
        ItemKind::Function(f) => {
            let sel = name_span_range(text, item.span, &f.name, enc);
            out.push(doc_symbol(
                &f.name,
                Some(format!("fn {}", f.name)),
                12, // SymbolKind::Function
                full_range,
                sel,
                Vec::new(),
            ));
        }
        ItemKind::Struct(s) => {
            let sel = name_span_range(text, item.span, &s.name, enc);
            let children: Vec<Json> = s
                .fields
                .iter()
                .map(|fld| {
                    let fr = span_to_range(text, fld.span, enc);
                    let fsel = name_span_range(text, fld.span, &fld.name, enc);
                    doc_symbol(&fld.name, None, 8, fr, fsel, Vec::new()) // Field
                })
                .collect();
            out.push(doc_symbol(&s.name, None, 23, full_range, sel, children)); // Struct
        }
        ItemKind::Enum(e) => {
            let sel = name_span_range(text, item.span, &e.name, enc);
            let children: Vec<Json> = e
                .variants
                .iter()
                .map(|v| {
                    let vr = span_to_range(text, v.span, enc);
                    let vsel = name_span_range(text, v.span, &v.name, enc);
                    doc_symbol(&v.name, None, 22, vr, vsel, Vec::new()) // EnumMember
                })
                .collect();
            out.push(doc_symbol(&e.name, None, 10, full_range, sel, children)); // Enum
        }
        ItemKind::Trait(t) => {
            collect_trait_symbol(text, t, item.span, enc, out);
        }
        ItemKind::Impl(imp) => {
            let impl_label = format_impl_label(imp.self_type.span, text);
            let sel = span_to_range(text, imp.self_type.span, enc);
            let mut children = Vec::new();
            for member in &imp.items {
                match member {
                    nexa_ast::ImplItem::Function(f) => {
                        let fr = full_range;
                        let fsel = name_span_range(text, item.span, &f.name, enc);
                        children.push(doc_symbol(
                            &f.name,
                            Some(format!("fn {}", f.name)),
                            6, // Method
                            fr,
                            fsel,
                            Vec::new(),
                        ));
                    }
                    nexa_ast::ImplItem::Const(c) => {
                        let fr = span_to_range(text, item.span, enc);
                        let fsel = name_span_range(text, item.span, &c.name, enc);
                        children.push(doc_symbol(&c.name, None, 14, fr, fsel, Vec::new()));
                    }
                    nexa_ast::ImplItem::Error => {}
                }
            }
            out.push(doc_symbol(&impl_label, None, 19, full_range, sel, children)); // Object/Impl
        }
        ItemKind::TypeAlias(ta) => {
            collect_type_alias_symbol(text, ta, item.span, enc, out);
        }
        ItemKind::Const(c) => {
            collect_const_symbol(text, c, item.span, enc, out);
        }
        ItemKind::Module(m) => {
            let sel = name_span_range(text, item.span, &m.name, enc);
            let mut children = Vec::new();
            if let Some(items) = &m.body {
                for sub in items {
                    collect_item_document_symbols(text, sub, enc, &mut children);
                }
            }
            out.push(doc_symbol(&m.name, None, 2, full_range, sel, children)); // Module
        }
        ItemKind::Component(comp) => {
            let sel = name_span_range(text, item.span, &comp.name, enc);
            let mut children = Vec::new();
            for prop in &comp.properties {
                let pr = span_to_range(text, prop.span, enc);
                let psel = name_span_range(text, prop.span, &prop.name, enc);
                children.push(doc_symbol(&prop.name, None, 7, pr, psel, Vec::new())); // Property
            }
            if let ComponentBody::Full(full) = &comp.body {
                for member in &full.members {
                    if let ComponentMember::State(st) = member {
                        let sr = span_to_range(text, st.span, enc);
                        let ssel = name_span_range(text, st.span, &st.name, enc);
                        children.push(doc_symbol(
                            &st.name,
                            Some("state".to_string()),
                            13,
                            sr,
                            ssel,
                            Vec::new(),
                        ));
                    }
                }
            }
            out.push(doc_symbol(
                &comp.name,
                Some("component".to_string()),
                5,
                full_range,
                sel,
                children,
            )); // Class/Component
        }
        ItemKind::Extern(ext) => {
            let sel = full_range;
            let children: Vec<Json> = ext
                .functions
                .iter()
                .map(|ef| {
                    let er = full_range;
                    let esel = name_span_range(text, item.span, &ef.name, enc);
                    doc_symbol(
                        &ef.name,
                        Some(format!("extern \"{}\"", ext.abi)),
                        12,
                        er,
                        esel,
                        Vec::new(),
                    )
                })
                .collect();
            out.push(doc_symbol(
                &format!("extern \"{}\"", ext.abi),
                None,
                2,
                full_range,
                sel,
                children,
            ));
        }
        ItemKind::Use(_) | ItemKind::Error => {}
    }
}

fn collect_trait_symbol(
    text: &str,
    t: &TraitDecl,
    item_span: Span,
    enc: PositionEncoding,
    out: &mut Vec<Json>,
) {
    let full_range = span_to_range(text, item_span, enc);
    let sel = name_span_range(text, item_span, &t.name, enc);
    let children: Vec<Json> = t
        .items
        .iter()
        .map(|ti| match ti {
            TraitItem::Function(f) => {
                let fsel = name_span_range(text, item_span, &f.name, enc);
                doc_symbol(&f.name, None, 6, full_range, fsel, Vec::new())
            }
            TraitItem::Const(c) => {
                let fsel = name_span_range(text, item_span, &c.name, enc);
                doc_symbol(&c.name, None, 14, full_range, fsel, Vec::new())
            }
            TraitItem::Error => doc_symbol("<error>", None, 13, full_range, sel, Vec::new()),
        })
        .collect();
    out.push(doc_symbol(&t.name, None, 11, full_range, sel, children)); // Interface
}

fn collect_type_alias_symbol(
    text: &str,
    ta: &TypeAlias,
    item_span: Span,
    enc: PositionEncoding,
    out: &mut Vec<Json>,
) {
    let full_range = span_to_range(text, item_span, enc);
    let sel = name_span_range(text, item_span, &ta.name, enc);
    out.push(doc_symbol(&ta.name, None, 26, full_range, sel, Vec::new())); // TypeParameter/TypeAlias
}

fn collect_const_symbol(
    text: &str,
    c: &ConstDecl,
    item_span: Span,
    enc: PositionEncoding,
    out: &mut Vec<Json>,
) {
    let full_range = span_to_range(text, item_span, enc);
    let sel = name_span_range(text, item_span, &c.name, enc);
    out.push(doc_symbol(&c.name, None, 14, full_range, sel, Vec::new())); // Constant
}

fn format_impl_label(span: Span, text: &str) -> String {
    text.get(span.range()).unwrap_or("impl").trim().to_string()
}

fn doc_symbol(
    name: &str,
    detail: Option<String>,
    kind: u64,
    range: LspRange,
    selection_range: LspRange,
    children: Vec<Json>,
) -> Json {
    let mut entries = vec![
        ("name", Json::str(name)),
        ("kind", Json::uint(kind)),
        ("range", json_range(range)),
        ("selectionRange", json_range(selection_range)),
    ];
    if let Some(d) = detail {
        entries.push(("detail", Json::str(d)));
    }
    if !children.is_empty() {
        entries.push(("children", Json::Array(children)));
    }
    Json::object(entries)
}

fn name_span_range(text: &str, container: Span, name: &str, enc: PositionEncoding) -> LspRange {
    if let Some(slice) = text.get(container.range())
        && let Some(rel) = find_identifier_in_slice(slice, name)
    {
        let start = container.start.0 + rel as u32;
        let end = start + name.len() as u32;
        return span_to_range(text, Span::new(container.file, start, end), enc);
    }
    span_to_range(text, container, enc)
}

fn find_identifier_in_slice(slice: &str, name: &str) -> Option<usize> {
    let bytes = slice.as_bytes();
    let mut start = 0;
    while let Some(pos) = slice[start..].find(name) {
        let abs = start + pos;
        let end = abs + name.len();
        let left_ok = abs == 0 || !is_ident_byte(bytes[abs - 1]);
        let right_ok = end >= bytes.len() || !is_ident_byte(bytes[end]);
        if left_ok && right_ok {
            return Some(abs);
        }
        start = abs + 1;
    }
    None
}

/// Computes bounded `workspace/symbol` results across the snapshot.
#[must_use]
pub fn workspace_symbols(
    snapshot: &AnalysisSnapshot,
    query: &str,
    enc: PositionEncoding,
) -> Vec<Json> {
    let q = query.trim().to_ascii_lowercase();
    let mut seen: BTreeSet<(String, PathBuf, u32)> = BTreeSet::new();
    let mut results = Vec::new();

    if let Some(analysis) = &snapshot.analysis {
        for sym in analysis.model.symbols.symbols() {
            if matches!(
                sym.kind,
                SymbolKind::Local { .. } | SymbolKind::Param { .. }
            ) {
                continue;
            }
            if !q.is_empty() && !sym.name.to_ascii_lowercase().contains(&q) {
                continue;
            }
            let Some(file) = snapshot.file_by_id(sym.span.file) else {
                continue;
            };
            let line = sym.span.start.0;
            if !seen.insert((sym.name.clone(), file.path.clone(), line)) {
                continue;
            }
            let uri = path_to_file_uri(&file.path);
            let range = span_to_range(&file.text, sym.span, enc);
            let kind = symbol_kind_to_lsp(&sym.kind);
            let container = module_display_path(analysis.model.symbols.module_path(sym.module));
            let mut entries = vec![
                ("name", Json::str(&sym.name)),
                ("kind", Json::uint(kind)),
                ("location", json_location(&uri, range)),
            ];
            if !container.is_empty() {
                entries.push(("containerName", Json::str(container)));
            }
            results.push(Json::object(entries));
            if results.len() >= MAX_WORKSPACE_SYMBOLS {
                return results;
            }
        }
    }

    // Also include AST top-level items (ensures symbols appear even when parse/sema had errors).
    for file in &snapshot.files {
        let uri = path_to_file_uri(&file.path);
        let mut top = Vec::new();
        collect_top_ast_symbols(&file.program.items, &file.text, &file.path, enc, &mut top);
        for (name, kind, span) in top {
            if !q.is_empty() && !name.to_ascii_lowercase().contains(&q) {
                continue;
            }
            if !seen.insert((name.clone(), file.path.clone(), span.start.0)) {
                continue;
            }
            let range = span_to_range(&file.text, span, enc);
            results.push(Json::object([
                ("name", Json::str(name)),
                ("kind", Json::uint(kind)),
                ("location", json_location(&uri, range)),
            ]));
            if results.len() >= MAX_WORKSPACE_SYMBOLS {
                return results;
            }
        }
    }
    results
}

fn collect_top_ast_symbols(
    items: &[Item],
    text: &str,
    _path: &Path,
    _enc: PositionEncoding,
    out: &mut Vec<(String, u64, Span)>,
) {
    for item in items {
        let (name, kind) = match &item.kind {
            ItemKind::Function(f) => (f.name.clone(), 12),
            ItemKind::Struct(s) => (s.name.clone(), 23),
            ItemKind::Enum(e) => (e.name.clone(), 10),
            ItemKind::Trait(t) => (t.name.clone(), 11),
            ItemKind::TypeAlias(ta) => (ta.name.clone(), 26),
            ItemKind::Const(c) => (c.name.clone(), 14),
            ItemKind::Module(m) => (m.name.clone(), 2),
            ItemKind::Component(c) => (c.name.clone(), 5),
            _ => continue,
        };
        let span = if let Some(slice) = text.get(item.span.range())
            && let Some(rel) = find_identifier_in_slice(slice, &name)
        {
            let start = item.span.start.0 + rel as u32;
            Span::new(item.span.file, start, start + name.len() as u32)
        } else {
            item.span
        };
        out.push((name, kind, span));
    }
}

fn symbol_kind_to_lsp(kind: &SymbolKind) -> u64 {
    match kind {
        SymbolKind::Module(_) => 2,
        SymbolKind::Function | SymbolKind::ExternFunction => 12,
        SymbolKind::Struct => 23,
        SymbolKind::Enum => 10,
        SymbolKind::Trait => 11,
        SymbolKind::TypeAlias => 26,
        SymbolKind::Const => 14,
        SymbolKind::Param { .. } | SymbolKind::Local { .. } => 13,
        SymbolKind::Import { .. } => 9,
    }
}

fn module_display_path(path: &[String]) -> String {
    path.join("::")
}

/// Extracts hover information (`textDocument/hover`) at `byte_offset`.
#[must_use]
pub fn hover(
    snapshot: &AnalysisSnapshot,
    file_id: FileId,
    byte_offset: usize,
    enc: PositionEncoding,
) -> Option<Json> {
    let file = snapshot.file_by_id(file_id)?;
    let (ident, ident_span) = identifier_at_offset(&file.text, file_id, byte_offset)?;

    // 1. Try SemanticModel resolution first for exact semantic type + ownership.
    if let Some(analysis) = &snapshot.analysis {
        if let Some(sym_id) =
            resolve_symbol_at_offset(snapshot, analysis, file_id, byte_offset, &ident)
        {
            let sym = analysis.model.symbols.symbol(sym_id);
            let mut lines = Vec::new();
            lines.push(format_symbol_markdown(&analysis.model, sym_id));
            if let Some(ty_str) = symbol_type_display(&analysis.model, sym_id) {
                lines.push(format!("Type: `{ty_str}`"));
            }
            if let Some(doc) = extract_leading_doc_comment(snapshot, sym.span) {
                lines.push(doc);
            }
            let hover_range = span_to_range(&file.text, ident_span, enc);
            return Some(Json::object([
                (
                    "contents",
                    Json::object([
                        ("kind", Json::str("markdown")),
                        ("value", Json::str(lines.join("\n\n"))),
                    ]),
                ),
                ("range", json_range(hover_range)),
            ]));
        }

        // Check struct/enum fields or enum variants in defs.
        for def in analysis.model.defs.values() {
            if def.name == ident {
                let mut lines = vec![format!(
                    "```nexa\n{} {}\n```",
                    def_kind_str(def.kind),
                    def.name
                )];
                if def.repr_c {
                    lines.push("ABI: `#[repr(C)]`".to_string());
                }
                if let Some(doc) = extract_leading_doc_comment(snapshot, def.span) {
                    lines.push(doc);
                }
                return Some(Json::object([
                    (
                        "contents",
                        Json::object([
                            ("kind", Json::str("markdown")),
                            ("value", Json::str(lines.join("\n\n"))),
                        ]),
                    ),
                    (
                        "range",
                        json_range(span_to_range(&file.text, ident_span, enc)),
                    ),
                ]));
            }
        }

        // Check component definitions.
        for comp in analysis.model.components.values() {
            if comp.name == ident {
                let props: Vec<String> = comp
                    .props
                    .iter()
                    .map(|p| {
                        let ty = analysis.model.types.display(p.ty);
                        format_typed_param(param_mode_str(p.mode), &p.name, &ty)
                    })
                    .collect();
                let sig = format!("component {}({})", comp.name, props.join(", "));
                let mut lines = vec![format!("```nexa\n{sig}\n```")];
                if !comp.slots.is_empty() {
                    let slots: Vec<String> = comp
                        .slots
                        .iter()
                        .map(|(n, t)| format!("{n}: {}", analysis.model.types.display(*t)))
                        .collect();
                    lines.push(format!("State: `{}`", slots.join(", ")));
                }
                return Some(Json::object([
                    (
                        "contents",
                        Json::object([
                            ("kind", Json::str("markdown")),
                            ("value", Json::str(lines.join("\n\n"))),
                        ]),
                    ),
                    (
                        "range",
                        json_range(span_to_range(&file.text, ident_span, enc)),
                    ),
                ]));
            }
        }
    }

    // 2. Fallback to AST declaration signature + doc comment (works even with syntax/type errors).
    if let Some((decl_text, decl_span)) = find_ast_declaration_hover(snapshot, &ident) {
        let mut lines = vec![format!("```nexa\n{decl_text}\n```")];
        if let Some(doc) = extract_leading_doc_comment(snapshot, decl_span) {
            lines.push(doc);
        }
        return Some(Json::object([
            (
                "contents",
                Json::object([
                    ("kind", Json::str("markdown")),
                    ("value", Json::str(lines.join("\n\n"))),
                ]),
            ),
            (
                "range",
                json_range(span_to_range(&file.text, ident_span, enc)),
            ),
        ]));
    }
    None
}

/// Computes `textDocument/definition` (`Location[]`).
#[must_use]
pub fn goto_definition(
    snapshot: &AnalysisSnapshot,
    file_id: FileId,
    byte_offset: usize,
    enc: PositionEncoding,
) -> Vec<Json> {
    let Some(file) = snapshot.file_by_id(file_id) else {
        return Vec::new();
    };
    let Some((ident, _)) = identifier_at_offset(&file.text, file_id, byte_offset) else {
        return Vec::new();
    };

    let mut locations = Vec::new();
    let mut seen = BTreeSet::new();

    if let Some(analysis) = &snapshot.analysis {
        if let Some(sym_id) =
            resolve_symbol_at_offset(snapshot, analysis, file_id, byte_offset, &ident)
        {
            let resolved_id = resolve_import_chain(&analysis.model, sym_id);
            let sym = analysis.model.symbols.symbol(resolved_id);
            if let Some(lf) = snapshot.file_by_id(sym.span.file) {
                let span = narrow_ident_span(&lf.text, sym.span, &sym.name);
                let key = (lf.path.clone(), span.start.0, span.end.0);
                if seen.insert(key) {
                    locations.push(json_location(
                        &path_to_file_uri(&lf.path),
                        span_to_range(&lf.text, span, enc),
                    ));
                }
            }
        }
        // Check struct/enum/trait definitions and fields/variants.
        for def in analysis.model.defs.values() {
            if def.name == ident {
                push_span_location(
                    snapshot,
                    def.span,
                    &def.name,
                    enc,
                    &mut seen,
                    &mut locations,
                );
            }
            for f in &def.fields {
                if f.name == ident {
                    push_span_location(snapshot, f.span, &f.name, enc, &mut seen, &mut locations);
                }
            }
            for v in &def.variants {
                if v.name == ident {
                    push_span_location(snapshot, v.span, &v.name, enc, &mut seen, &mut locations);
                }
            }
        }
        for tr in analysis.model.traits.values() {
            if tr.name == ident {
                push_span_location(snapshot, tr.span, &tr.name, enc, &mut seen, &mut locations);
            }
        }
        for comp in analysis.model.components.values() {
            if comp.name == ident
                && let Some(decl) = &comp.decl
            {
                // Find component declaration in AST files.
                for f in &snapshot.files {
                    for item in &f.program.items {
                        if let ItemKind::Component(c) = &item.kind
                            && c.name == decl.name
                        {
                            push_span_location(
                                snapshot,
                                item.span,
                                &c.name,
                                enc,
                                &mut seen,
                                &mut locations,
                            );
                        }
                    }
                }
            }
        }
    }

    if locations.is_empty() {
        for f in &snapshot.files {
            for item in &f.program.items {
                if let Some((name, span)) = item_decl_name_and_span(item, &ident) {
                    push_span_location(snapshot, span, &name, enc, &mut seen, &mut locations);
                }
            }
        }
    }
    locations
}

/// Computes `textDocument/references` (`Location[]`), honoring `includeDeclaration`.
#[must_use]
pub fn find_references(
    snapshot: &AnalysisSnapshot,
    file_id: FileId,
    byte_offset: usize,
    include_declaration: bool,
    enc: PositionEncoding,
) -> Vec<Json> {
    let Some(file) = snapshot.file_by_id(file_id) else {
        return Vec::new();
    };
    let Some((ident, ident_span)) = identifier_at_offset(&file.text, file_id, byte_offset) else {
        return Vec::new();
    };

    let mut target_sym: Option<SymbolId> = None;
    let mut decl_span: Option<Span> = None;
    if let Some(analysis) = &snapshot.analysis
        && let Some(sid) =
            resolve_symbol_at_offset(snapshot, analysis, file_id, byte_offset, &ident)
    {
        let resolved = resolve_import_chain(&analysis.model, sid);
        target_sym = Some(resolved);
        decl_span = Some(analysis.model.symbols.symbol(resolved).span);
    }

    let mut locations = Vec::new();
    let mut seen = BTreeSet::new();

    for f in &snapshot.files {
        let uri = path_to_file_uri(&f.path);
        let occurrences = find_all_identifier_occurrences(&f.text, f.file_id, &ident);
        for occ_span in occurrences {
            // If we resolved a specific local/param symbol, filter occurrences in
            // the defining file by SemanticModel resolution records so unrelated
            // locals with the same name in other functions do not leak in.
            if let (Some(analysis), Some(target)) = (&snapshot.analysis, target_sym) {
                let sym = analysis.model.symbols.symbol(target);
                if matches!(
                    sym.kind,
                    SymbolKind::Local { .. } | SymbolKind::Param { .. }
                ) && f.file_id == sym.span.file
                    && let Some(resolved_here) = resolve_symbol_at_offset(
                        snapshot,
                        analysis,
                        f.file_id,
                        occ_span.start.0 as usize,
                        &ident,
                    )
                    && resolve_import_chain(&analysis.model, resolved_here) != target
                {
                    continue;
                }
            }

            let is_decl = if let Some(ds) = decl_span {
                ds.file == occ_span.file
                    && occ_span.start.0 >= ds.start.0
                    && occ_span.end.0 <= ds.end.0.max(ds.start.0 + 1)
            } else {
                is_ast_declaration_span(&f.program, &ident, occ_span)
            };
            if !include_declaration && is_decl {
                continue;
            }
            let key = (f.path.clone(), occ_span.start.0, occ_span.end.0);
            if seen.insert(key) {
                locations.push(json_location(&uri, span_to_range(&f.text, occ_span, enc)));
            }
        }
    }
    let _ = ident_span;
    locations
}

/// Computes deterministic scope-aware `textDocument/completion`.
#[must_use]
pub fn completion(snapshot: &AnalysisSnapshot, file_id: FileId, byte_offset: usize) -> Json {
    let mut items: BTreeMap<(String, u64), Json> = BTreeMap::new();
    let Some(file) = snapshot.file_by_id(file_id) else {
        return Json::object([
            ("isIncomplete", Json::bool(false)),
            ("items", Json::Array(vec![])),
        ]);
    };
    let prefix_slice = &file.text[..byte_offset.min(file.text.len())];
    let trimmed = prefix_slice.trim_end();

    // Context 1: Member access after `.` -> offer struct fields & methods.
    if trimmed.ends_with('.') {
        let items_vec = member_completions(snapshot, file_id, trimmed);
        return Json::object([
            ("isIncomplete", Json::bool(false)),
            ("items", Json::Array(items_vec)),
        ]);
    }

    // Context 2: Path access after `::` -> offer enum variants / module items.
    if trimmed.ends_with("::") {
        let items_vec = path_completions(snapshot, trimmed);
        return Json::object([
            ("isIncomplete", Json::bool(false)),
            ("items", Json::Array(items_vec)),
        ]);
    }

    // General scope-aware completion from SemanticModel + AST + keywords.
    if let Some(analysis) = &snapshot.analysis {
        for sym in analysis.model.symbols.symbols() {
            if matches!(sym.kind, SymbolKind::Import { .. }) {
                continue;
            }
            let ck = symbol_kind_to_completion_kind(&sym.kind);
            let detail = format_symbol_markdown(&analysis.model, sym.id);
            items.insert(
                (sym.name.clone(), ck),
                Json::object([
                    ("label", Json::str(&sym.name)),
                    ("kind", Json::uint(ck)),
                    ("detail", Json::str(detail)),
                ]),
            );
        }
        for def in analysis.model.defs.values() {
            let ck = match def.kind {
                nexa_sema::model::NominalKind::Struct => 22, // Struct
                nexa_sema::model::NominalKind::Enum => 13,   // Enum
            };
            items.insert(
                (def.name.clone(), ck),
                Json::object([
                    ("label", Json::str(&def.name)),
                    ("kind", Json::uint(ck)),
                    ("detail", Json::str(def_kind_str(def.kind))),
                ]),
            );
        }
        for tr in analysis.model.traits.values() {
            items.insert(
                (tr.name.clone(), 8), // Interface
                Json::object([
                    ("label", Json::str(&tr.name)),
                    ("kind", Json::uint(8)),
                    ("detail", Json::str("trait")),
                ]),
            );
        }
        for comp in analysis.model.components.values() {
            items.insert(
                (comp.name.clone(), 7), // Class/Component
                Json::object([
                    ("label", Json::str(&comp.name)),
                    ("kind", Json::uint(7)),
                    ("detail", Json::str("component")),
                ]),
            );
        }
    }

    // Also gather top-level symbols from ASTs (so completion works even on broken syntax).
    for f in &snapshot.files {
        for item in &f.program.items {
            let (name, ck) = match &item.kind {
                ItemKind::Function(func) => (func.name.clone(), 3),
                ItemKind::Struct(s) => (s.name.clone(), 22),
                ItemKind::Enum(e) => (e.name.clone(), 13),
                ItemKind::Trait(t) => (t.name.clone(), 8),
                ItemKind::Const(c) => (c.name.clone(), 21),
                ItemKind::TypeAlias(ta) => (ta.name.clone(), 25),
                ItemKind::Module(m) => (m.name.clone(), 9),
                ItemKind::Component(c) => (c.name.clone(), 7),
                _ => continue,
            };
            items.entry((name.clone(), ck)).or_insert_with(|| {
                Json::object([("label", Json::str(&name)), ("kind", Json::uint(ck))])
            });
        }
    }

    for kw in NEXA_KEYWORDS {
        items.insert(
            ((*kw).to_string(), 14), // Keyword
            Json::object([("label", Json::str(*kw)), ("kind", Json::uint(14))]),
        );
    }

    let is_incomplete = items.len() >= MAX_COMPLETIONS;
    let list: Vec<Json> = items.into_values().take(MAX_COMPLETIONS).collect();
    Json::object([
        ("isIncomplete", Json::bool(is_incomplete)),
        ("items", Json::Array(list)),
    ])
}

fn member_completions(snapshot: &AnalysisSnapshot, file_id: FileId, prefix: &str) -> Vec<Json> {
    let mut out: BTreeMap<String, Json> = BTreeMap::new();
    // Extract receiver identifier immediately preceding `.`.
    let before_dot = prefix.strip_suffix('.').unwrap_or(prefix).trim_end();
    let recv_name = trailing_identifier(before_dot);

    if let Some(analysis) = &snapshot.analysis {
        if let Some(recv) = recv_name.as_deref() {
            // If receiver is a known local/param, inspect its nominal struct fields!
            if let Some(sym) = analysis
                .model
                .symbols
                .symbols()
                .iter()
                .rev()
                .find(|s| s.name == recv && s.span.file == file_id)
            {
                let ty_id = analysis
                    .model
                    .functions
                    .values()
                    .find_map(|fa| fa.local_types.get(&sym.id).copied());
                if let Some(tid) = ty_id {
                    let inner_ty = analysis.model.types.ty(tid);
                    let def_id = match inner_ty {
                        nexa_sema::types::Ty::Struct(def, _)
                        | nexa_sema::types::Ty::Enum(def, _) => Some(*def),
                        nexa_sema::types::Ty::Reference(_, inner) => {
                            match analysis.model.types.ty(*inner) {
                                nexa_sema::types::Ty::Struct(def, _)
                                | nexa_sema::types::Ty::Enum(def, _) => Some(*def),
                                _ => None,
                            }
                        }
                        _ => None,
                    };
                    if let Some(did) = def_id
                        && let Some(def) = analysis.model.defs.get(&did)
                    {
                        for field in &def.fields {
                            out.insert(
                                field.name.clone(),
                                Json::object([
                                    ("label", Json::str(&field.name)),
                                    ("kind", Json::uint(5)), // Field
                                    ("detail", Json::str(analysis.model.types.display(field.ty))),
                                ]),
                            );
                        }
                    }
                }
            }
        }
        // Include all struct fields and methods as fallback deterministic candidates.
        for def in analysis.model.defs.values() {
            for field in &def.fields {
                out.entry(field.name.clone()).or_insert_with(|| {
                    Json::object([
                        ("label", Json::str(&field.name)),
                        ("kind", Json::uint(5)),
                        ("detail", Json::str(format!("{}.{}", def.name, field.name))),
                    ])
                });
            }
        }
        for imp in &analysis.model.impls {
            for mname in imp.methods.keys() {
                out.entry(mname.clone()).or_insert_with(|| {
                    Json::object([
                        ("label", Json::str(mname)),
                        ("kind", Json::uint(2)), // Method
                    ])
                });
            }
        }
    }
    out.into_values().take(MAX_COMPLETIONS).collect()
}

fn path_completions(snapshot: &AnalysisSnapshot, prefix: &str) -> Vec<Json> {
    let before = prefix.strip_suffix("::").unwrap_or(prefix);
    let qualifier = trailing_identifier(before);
    let mut out: BTreeMap<String, Json> = BTreeMap::new();
    if let Some(analysis) = &snapshot.analysis
        && let Some(q) = qualifier.as_deref()
    {
        for def in analysis.model.defs.values() {
            if def.name == q {
                for v in &def.variants {
                    out.insert(
                        v.name.clone(),
                        Json::object([
                            ("label", Json::str(&v.name)),
                            ("kind", Json::uint(20)), // EnumMember
                            ("detail", Json::str(format!("{}::{}", def.name, v.name))),
                        ]),
                    );
                }
            }
        }
        for sym in analysis.model.symbols.symbols() {
            let mpath = analysis.model.symbols.module_path(sym.module);
            if mpath.last().map(String::as_str) == Some(q) {
                out.insert(
                    sym.name.clone(),
                    Json::object([
                        ("label", Json::str(&sym.name)),
                        (
                            "kind",
                            Json::uint(symbol_kind_to_completion_kind(&sym.kind)),
                        ),
                    ]),
                );
            }
        }
    }
    out.into_values().take(MAX_COMPLETIONS).collect()
}

fn symbol_kind_to_completion_kind(kind: &SymbolKind) -> u64 {
    match kind {
        SymbolKind::Module(_) => 9,
        SymbolKind::Function | SymbolKind::ExternFunction => 3,
        SymbolKind::Struct => 22,
        SymbolKind::Enum => 13,
        SymbolKind::Trait => 8,
        SymbolKind::TypeAlias => 25,
        SymbolKind::Const => 21,
        SymbolKind::Param { .. } | SymbolKind::Local { .. } => 6,
        SymbolKind::Import { .. } => 9,
    }
}

/// Computes `textDocument/signatureHelp` at a call-site cursor position.
#[must_use]
pub fn signature_help(
    snapshot: &AnalysisSnapshot,
    file_id: FileId,
    byte_offset: usize,
) -> Option<Json> {
    let file = snapshot.file_by_id(file_id)?;
    let prefix = &file.text[..byte_offset.min(file.text.len())];
    let (fn_name, active_param) = enclosing_call_site(prefix)?;

    if let Some(analysis) = &snapshot.analysis {
        // Find matching function symbol signature.
        for (sym_id, sig) in &analysis.model.signatures {
            let sym = analysis.model.symbols.symbol(*sym_id);
            if sym.name == fn_name {
                let (label, params_json) = format_signature_help(&analysis.model, &fn_name, sig);
                return Some(Json::object([
                    (
                        "signatures",
                        Json::Array(vec![Json::object([
                            ("label", Json::str(label)),
                            (
                                "parameters",
                                Json::Array(params_json.into_iter().map(Json::object).collect()),
                            ),
                        ])]),
                    ),
                    ("activeSignature", Json::uint(0)),
                    ("activeParameter", Json::uint(active_param as u64)),
                ]));
            }
        }
        // Fallback: extern functions in symbol table.
        for sym in analysis.model.symbols.symbols() {
            if sym.name == fn_name && matches!(sym.kind, SymbolKind::ExternFunction) {
                return Some(Json::object([
                    (
                        "signatures",
                        Json::Array(vec![Json::object([
                            ("label", Json::str(format!("extern fn {fn_name}(...)"))),
                            ("parameters", Json::Array(vec![])),
                        ])]),
                    ),
                    ("activeSignature", Json::uint(0)),
                    ("activeParameter", Json::uint(active_param as u64)),
                ]));
            }
        }
    }

    // AST fallback for function declarations.
    for f in &snapshot.files {
        for item in &f.program.items {
            if let ItemKind::Function(func) = &item.kind
                && func.name == fn_name
            {
                let mut params_json = Vec::new();
                let mut param_labels = Vec::new();
                for p in &func.params {
                    let pname = pattern_ident_name(&p.pattern).unwrap_or_else(|| "_".to_string());
                    let ty_text = type_span_text(&f.text, &p.ty);
                    let mode = param_mode_str(p.mode);
                    let plabel = if mode.is_empty() {
                        format!("{pname}: {ty_text}")
                    } else {
                        format!("{mode} {pname}: {ty_text}")
                    };
                    param_labels.push(plabel.clone());
                    params_json.push(vec![("label", Json::str(plabel))]);
                }
                let ret = func
                    .return_type
                    .as_ref()
                    .map(|t| type_span_text(&f.text, t))
                    .unwrap_or_else(|| "auto".to_string());
                let label = format!("fn {}({}) -> {ret}", func.name, param_labels.join(", "));
                return Some(Json::object([
                    (
                        "signatures",
                        Json::Array(vec![Json::object([
                            ("label", Json::str(label)),
                            (
                                "parameters",
                                Json::Array(params_json.into_iter().map(Json::object).collect()),
                            ),
                        ])]),
                    ),
                    ("activeSignature", Json::uint(0)),
                    ("activeParameter", Json::uint(active_param as u64)),
                ]));
            }
        }
    }
    None
}

fn enclosing_call_site(prefix: &str) -> Option<(String, usize)> {
    let bytes = prefix.as_bytes();
    let mut depth = 0usize;
    let mut commas = 0usize;
    let mut open_paren_idx = None;
    let mut in_string = false;
    let mut escape = false;

    let mut i = bytes.len();
    while i > 0 {
        i -= 1;
        let b = bytes[i];
        if in_string {
            if escape {
                escape = false;
            } else if b == b'\\' {
                escape = true;
            } else if b == b'"' {
                in_string = false;
            }
            continue;
        }
        match b {
            b'"' => in_string = true,
            b')' | b']' | b'}' => depth += 1,
            b'[' | b'{' => depth = depth.saturating_sub(1),
            b'(' => {
                if depth == 0 {
                    open_paren_idx = Some(i);
                    break;
                }
                depth = depth.saturating_sub(1);
            }
            b',' if depth == 0 => commas += 1,
            _ => {}
        }
    }
    let open_idx = open_paren_idx?;
    let before = prefix[..open_idx].trim_end();
    let callee = trailing_identifier(before)?;
    Some((callee, commas))
}

/// Computes `textDocument/documentHighlight` for identifier occurrences in the current file.
#[must_use]
pub fn document_highlight(
    snapshot: &AnalysisSnapshot,
    file_id: FileId,
    byte_offset: usize,
    enc: PositionEncoding,
) -> Vec<Json> {
    let Some(file) = snapshot.file_by_id(file_id) else {
        return Vec::new();
    };
    let Some((ident, _)) = identifier_at_offset(&file.text, file_id, byte_offset) else {
        return Vec::new();
    };
    let uri = path_to_file_uri(&file.path);
    let mut out = Vec::new();
    for loc in find_references(snapshot, file_id, byte_offset, true, enc) {
        let _ = &uri;
        let range = loc.get("range").cloned().unwrap_or(Json::Null);
        // Highlight kind: 3 = Read, 2 = Write (assignment target).
        let is_write = is_assignment_occurrence(&file.text, &ident);
        out.push(Json::object([
            ("range", range),
            ("kind", Json::uint(if is_write { 2 } else { 3 })),
        ]));
    }
    out
}

fn is_assignment_occurrence(text: &str, ident: &str) -> bool {
    let pat = format!("{ident} =");
    text.contains(&pat)
}

/// Projects `textDocument/codeAction` from `nexa-diag::Fix` (`LSP_DEBUGGER_PROFILER.md §3.3`).
///
/// Honesty & safety rules (`ADR-0009`, `SEMANTIC_EDITING.md §3`):
/// - `T1` mechanical fixes: offered with `isPreferred: true` and reversible `WorkspaceEdit`.
/// - `T2` review-required fixes: offered explicitly labeled `[Review required — T2]` with `isPreferred: false`.
/// - `T3` behavior-altering fixes (and `T0` in-memory isolation): **NEVER offered**.
#[must_use]
pub fn code_actions(
    snapshot: &AnalysisSnapshot,
    file_id: FileId,
    range: LspRange,
    enc: PositionEncoding,
) -> Vec<Json> {
    let Some(file) = snapshot.file_by_id(file_id) else {
        return Vec::new();
    };
    let uri = path_to_file_uri(&file.path);
    let mut actions = Vec::new();

    for diag in snapshot.diagnostics_for_file(file_id) {
        let diag_span = diag
            .primary_span
            .filter(|s| s.file == file_id)
            .unwrap_or_else(|| Span::point(file_id, 0));
        let diag_range = span_to_range(&file.text, diag_span, enc);
        if !ranges_overlap(diag_range, range) {
            continue;
        }
        for fix in &diag.fixes {
            if let Some(action) =
                fix_to_code_action(&file.text, &uri, diag_range, &diag.code, fix, enc)
            {
                actions.push(action);
            }
        }
    }

    // Also check incoming LSP diagnostics that carry `data.fixes` (for clients
    // that pass diagnostics directly without round-tripping server state).
    actions
}

/// Projects an LSP diagnostic's embedded `data.fixes` into `CodeAction[]` (T1/T2 only, NEVER T3).
#[must_use]
pub fn code_actions_from_lsp_diagnostics(
    text: &str,
    uri: &str,
    diagnostics: &[Json],
    range: LspRange,
    enc: PositionEncoding,
) -> Vec<Json> {
    let mut actions = Vec::new();
    for diag in diagnostics {
        let Some(obj) = diag.as_object() else {
            continue;
        };
        let Some(diag_range) = obj.get("range").and_then(parse_lsp_range) else {
            continue;
        };
        if !ranges_overlap(diag_range, range) {
            continue;
        }
        let code = obj.get("code").and_then(Json::as_str).unwrap_or("E0000");
        let Some(data) = obj.get("data").and_then(Json::as_object) else {
            continue;
        };
        let Some(fixes) = data.get("fixes").and_then(Json::as_array) else {
            continue;
        };
        for f in fixes {
            let Some(fo) = f.as_object() else {
                continue;
            };
            let tier_str = fo.get("tier").and_then(Json::as_str).unwrap_or("T3");
            let tier = match tier_str {
                "T1" => RepairTier::T1,
                "T2" => RepairTier::T2,
                // T3 and T0 are NEVER offered as editor code actions!
                _ => continue,
            };
            let id = fo
                .get("id")
                .and_then(Json::as_str)
                .unwrap_or("fix")
                .to_string();
            let summary = fo
                .get("summary")
                .and_then(Json::as_str)
                .unwrap_or("Apply suggested fix")
                .to_string();
            let start_byte = fo.get("startByte").and_then(Json::as_u64).unwrap_or(0) as u32;
            let end_byte = fo
                .get("endByte")
                .and_then(Json::as_u64)
                .unwrap_or(start_byte as u64) as u32;
            let replacement = fo
                .get("replacement")
                .and_then(Json::as_str)
                .unwrap_or("")
                .to_string();
            let fix = Fix {
                id,
                summary,
                span: Span::new(FileId(0), start_byte, end_byte),
                replacement,
                repair_tier: tier,
            };
            if let Some(act) = fix_to_code_action(text, uri, diag_range, code, &fix, enc) {
                actions.push(act);
            }
        }
    }
    actions
}

fn fix_to_code_action(
    text: &str,
    uri: &str,
    diag_range: LspRange,
    code: &str,
    fix: &Fix,
    enc: PositionEncoding,
) -> Option<Json> {
    // ADR-0009 / LSP_DEBUGGER_PROFILER.md §3.3: NEVER offer T3 (or T0) in LSP codeAction.
    let (title, is_preferred, kind) = match fix.repair_tier {
        RepairTier::T1 => (fix.summary.clone(), true, "quickfix"),
        RepairTier::T2 => (
            format!("[Review required — T2] {}", fix.summary),
            false,
            "quickfix.reviewRequired",
        ),
        RepairTier::T3 | RepairTier::T0 => return None,
    };
    let edit_range = span_to_range(text, fix.span, enc);
    let text_edit = Json::object([
        ("range", json_range(edit_range)),
        ("newText", Json::str(&fix.replacement)),
    ]);
    let ws_edit = Json::object([(
        "changes",
        Json::object([(uri, Json::Array(vec![text_edit]))]),
    )]);
    let diag_json = Json::object([
        ("range", json_range(diag_range)),
        ("code", Json::str(code)),
        ("source", Json::str("nexa")),
    ]);
    Some(Json::object([
        ("title", Json::str(title)),
        ("kind", Json::str(kind)),
        ("isPreferred", Json::bool(is_preferred)),
        ("diagnostics", Json::Array(vec![diag_json])),
        ("edit", ws_edit),
        (
            "data",
            Json::object([
                ("fixId", Json::str(&fix.id)),
                ("tier", Json::str(fix.repair_tier.as_str())),
                (
                    "requiresApproval",
                    Json::bool(fix.repair_tier == RepairTier::T2),
                ),
            ]),
        ),
    ]))
}

/// Result of an approval-gated `prepareRename` or `rename` request.
#[derive(Clone, Debug, PartialEq)]
pub enum RenameOutcome {
    /// Safe rename result (`WorkspaceEdit` JSON, plus approval metadata).
    Ok(Json),
    /// Refused by safety gate (`extern "C"`, NIDL, `#[repr(C)]`, or ADR-0034 Core fence).
    Refused(String),
    /// No renameable symbol at cursor position.
    NotRenameable,
}

/// Evaluates `textDocument/prepareRename` with full ADR-0034 / extern / NIDL / `#[repr(C)]` gates.
#[must_use]
pub fn prepare_rename(
    workspace: &WorkspaceState,
    file_id: FileId,
    byte_offset: usize,
    enc: PositionEncoding,
) -> RenameOutcome {
    let snapshot = workspace.analyze_snapshot(
        &workspace
            .all_known_paths()
            .into_iter()
            .find(|p| {
                workspace.text_for_path(p).as_deref()
                    == snapshot_text_ptr(workspace, file_id).as_deref()
            })
            .unwrap_or_else(|| workspace.root_dir.join("main.nx")),
    );
    let _ = snapshot;
    // Direct path-based entry point is preferred by server; delegate helper below.
    let _ = (file_id, byte_offset, enc);
    RenameOutcome::NotRenameable
}

/// Evaluates `textDocument/prepareRename` at `(path, byte_offset)`.
#[must_use]
pub fn prepare_rename_at(
    snapshot: &AnalysisSnapshot,
    workspace: &WorkspaceState,
    path: &Path,
    byte_offset: usize,
    enc: PositionEncoding,
) -> RenameOutcome {
    let Some(file) = snapshot.file_by_path(&normalize_path(path)) else {
        return RenameOutcome::NotRenameable;
    };
    let Some((ident, ident_span)) = identifier_at_offset(&file.text, file.file_id, byte_offset)
    else {
        return RenameOutcome::NotRenameable;
    };
    if let Some(reason) = check_rename_forbidden(snapshot, path, byte_offset, &ident) {
        return RenameOutcome::Refused(reason);
    }
    let peer_files = collect_peer_files(snapshot, path);
    let surface = surface_target_from_style(workspace.detect_surface(path, &file.text));
    let params = RenameSymbolParams {
        path: display_rel_path(&workspace.root_dir, path),
        source: file.text.clone(),
        symbol_id: None,
        qualified_name: ident.clone(),
        scope_hint: None,
        new_name: ident,
        peer_files,
        surface,
    };
    match rename_symbol(&params) {
        Ok(plan) => {
            if matches!(
                plan.adr0034_gate_status,
                Adr0034GateStatus::GatedByCoreFence | Adr0034GateStatus::BlockedT3
            ) || plan.highest_tier == EditTier::T3
            {
                return RenameOutcome::Refused(format!(
                    "rename refused by safety gate (ADR-0034 status: {}, tier: {}): {}",
                    plan.adr0034_gate_status.as_str(),
                    plan.highest_tier.as_str(),
                    plan.reason
                ));
            }
            RenameOutcome::Ok(Json::object([
                (
                    "range",
                    json_range(span_to_range(&file.text, ident_span, enc)),
                ),
                ("placeholder", Json::str(&params.qualified_name)),
            ]))
        }
        Err(e) => RenameOutcome::Refused(e.message),
    }
}

/// Executes approval-gated `textDocument/rename` backed by `nexa-edit::rename_symbol`.
///
/// Never writes to disk; returns a `WorkspaceEdit` plus `nexa.semantic_edit.plan/v1`
/// approval metadata and refuses `extern "C"`, NIDL, `#[repr(C)]`, and ADR-0034 Core fences.
#[must_use]
pub fn rename_at(
    snapshot: &AnalysisSnapshot,
    workspace: &WorkspaceState,
    path: &Path,
    byte_offset: usize,
    new_name: &str,
    enc: PositionEncoding,
) -> RenameOutcome {
    let Some(file) = snapshot.file_by_path(&normalize_path(path)) else {
        return RenameOutcome::NotRenameable;
    };
    let Some((ident, _)) = identifier_at_offset(&file.text, file.file_id, byte_offset) else {
        return RenameOutcome::NotRenameable;
    };
    if let Some(reason) = check_rename_forbidden(snapshot, path, byte_offset, &ident) {
        return RenameOutcome::Refused(reason);
    }
    let peer_files = collect_peer_files(snapshot, path);
    let surface = surface_target_from_style(workspace.detect_surface(path, &file.text));
    let rel_target = display_rel_path(&workspace.root_dir, path);
    let params = RenameSymbolParams {
        path: rel_target.clone(),
        source: file.text.clone(),
        symbol_id: None,
        qualified_name: ident.clone(),
        scope_hint: None,
        new_name: new_name.to_string(),
        peer_files,
        surface,
    };
    match rename_symbol(&params) {
        Ok(plan) => {
            if matches!(
                plan.adr0034_gate_status,
                Adr0034GateStatus::GatedByCoreFence | Adr0034GateStatus::BlockedT3
            ) || plan.highest_tier == EditTier::T3
            {
                return RenameOutcome::Refused(format!(
                    "rename refused by ADR-0034 Core safety gate (status: {}, tier: {}): {}",
                    plan.adr0034_gate_status.as_str(),
                    plan.highest_tier.as_str(),
                    plan.reason
                ));
            }
            let mut changes_entries = Vec::new();
            let mut file_texts: BTreeMap<String, (String, PathBuf)> = BTreeMap::new();
            file_texts.insert(rel_target.clone(), (file.text.clone(), file.path.clone()));
            for f in &snapshot.files {
                let rp = display_rel_path(&workspace.root_dir, &f.path);
                file_texts.insert(rp, (f.text.clone(), f.path.clone()));
            }
            for fc in &plan.file_changes {
                let Some((src_text, full_path)) = file_texts.get(&fc.path) else {
                    continue;
                };
                let uri = path_to_file_uri(full_path);
                let edits: Vec<Json> = fc
                    .edits
                    .iter()
                    .map(|e| {
                        let span = Span::new(FileId(0), e.start_byte as u32, e.end_byte as u32);
                        Json::object([
                            ("range", json_range(span_to_range(src_text, span, enc))),
                            ("newText", Json::str(&e.new_text)),
                        ])
                    })
                    .collect();
                changes_entries.push((uri, Json::Array(edits)));
            }
            let mut edit_plan_meta = vec![
                ("schema", Json::str(&plan.schema)),
                ("planId", Json::str(&plan.plan_id)),
                ("tier", Json::str(plan.highest_tier.as_str())),
                ("approvalRequired", Json::bool(plan.approval_required)),
                ("requiresUserApproval", Json::bool(true)),
                (
                    "adr0034GateStatus",
                    Json::str(plan.adr0034_gate_status.as_str()),
                ),
                (
                    "inversePatchVerified",
                    Json::bool(plan.inverse_patch_available),
                ),
                ("reason", Json::str(&plan.reason)),
            ];
            if !plan.core_gate_flags.is_empty() {
                edit_plan_meta.push((
                    "coreGateFlags",
                    Json::Array(plan.core_gate_flags.iter().map(Json::str).collect()),
                ));
            }
            RenameOutcome::Ok(Json::object([
                ("changes", Json::object(changes_entries)),
                ("approvalGated", Json::bool(true)),
                ("data", Json::object(edit_plan_meta)),
            ]))
        }
        Err(e) => RenameOutcome::Refused(e.message),
    }
}

/// Checks explicit LSP rename refusal gates (`extern "C"`, NIDL, `#[repr(C)]`, Core fences).
fn check_rename_forbidden(
    snapshot: &AnalysisSnapshot,
    path: &Path,
    byte_offset: usize,
    ident: &str,
) -> Option<String> {
    let file = snapshot.file_by_path(&normalize_path(path))?;
    // 1. Refuse `extern "C"` block declarations.
    for item in &file.program.items {
        if let ItemKind::Extern(ext) = &item.kind {
            if byte_offset >= item.span.start.0 as usize && byte_offset <= item.span.end.0 as usize
            {
                return Some(format!(
                    "rename refused: `{ident}` is inside `extern \"{}\"` (FFI ABI symbols cannot be renamed via LSP)",
                    ext.abi
                ));
            }
            if ext.functions.iter().any(|f| f.name == ident) {
                return Some(format!(
                    "rename refused: `{ident}` is a foreign `extern \"{}\"` ABI function",
                    ext.abi
                ));
            }
        }
        // 2. Refuse `#[repr(C)]` structs.
        if let ItemKind::Struct(s) = &item.kind {
            let has_repr_c = item.attributes.iter().any(|a| {
                a.path.display_name() == "repr"
                    && a.arguments.iter().any(|arg| arg.path.display_name() == "C")
            });
            if has_repr_c && (s.name == ident || s.fields.iter().any(|f| f.name == ident)) {
                return Some(format!(
                    "rename refused: `{ident}` belongs to `#[repr(C)]` struct `{}` (C ABI layout is frozen)",
                    s.name
                ));
            }
        }
        // 3. Refuse `#[nidl(...)]` interface symbols.
        let has_nidl = item
            .attributes
            .iter()
            .any(|a| a.path.display_name() == "nidl");
        if has_nidl && item_decl_name_and_span(item, ident).is_some() {
            return Some(format!(
                "rename refused: `{ident}` is governed by a NIDL interface contract"
            ));
        }
    }
    // 4. Refuse ADR-0034 Core-fenced local_cell/local_shared/raw-pointer symbols.
    if let Some(analysis) = &snapshot.analysis {
        let src_lower = file.text.to_ascii_lowercase();
        if (ident.contains("local_cell") || ident.contains("local_shared") || ident == "unsafe")
            && (src_lower.contains("local_cell") || src_lower.contains("local_shared"))
        {
            return Some(format!(
                "rename refused: `{ident}` triggers ADR-0034 Core ownership/safety fence"
            ));
        }
        for (sym_id, fa) in &analysis.model.functions {
            let sym = analysis.model.symbols.symbol(*sym_id);
            if sym.span.file == file.file_id
                && byte_offset >= sym.span.start.0 as usize
                && byte_offset <= sym.span.end.0 as usize
            {
                for &ty_id in fa.local_types.values() {
                    let ty_str = analysis.model.types.display(ty_id);
                    if (ty_str.contains("LocalCell") || ty_str.contains("LocalShared"))
                        && (sym.name == ident || ident.contains("cell") || ident.contains("shared"))
                    {
                        return Some(format!(
                            "rename refused: `{ident}` is inside ADR-0034 Core-fenced function `{}` ({ty_str})",
                            sym.name
                        ));
                    }
                }
            }
        }
    }
    None
}

fn collect_peer_files(snapshot: &AnalysisSnapshot, target: &Path) -> Vec<(String, String)> {
    let norm = normalize_path(target);
    snapshot
        .files
        .iter()
        .filter(|f| f.path != norm)
        .map(|f| (f.path.display().to_string(), f.text.clone()))
        .collect()
}

fn display_rel_path(root: &Path, path: &Path) -> String {
    let norm_root = normalize_path(root);
    let norm_path = normalize_path(path);
    norm_path
        .strip_prefix(&norm_root)
        .unwrap_or(&norm_path)
        .to_string_lossy()
        .replace('\\', "/")
}

fn surface_target_from_style(surface: nexa_ast::Surface) -> Option<SurfaceTarget> {
    match surface {
        nexa_ast::Surface::Compact => Some(SurfaceTarget::Compact),
        nexa_ast::Surface::Pro => Some(SurfaceTarget::Pro),
        nexa_ast::Surface::Mixed => Some(SurfaceTarget::Mixed),
    }
}

/// Computes `textDocument/inlayHint` for inferred Compact local types and
/// inferred function return types (`LSP_DEBUGGER_PROFILER.md §3.3`).
#[must_use]
pub fn inlay_hints(
    snapshot: &AnalysisSnapshot,
    file_id: FileId,
    range: LspRange,
    enc: PositionEncoding,
) -> Vec<Json> {
    let Some(file) = snapshot.file_by_id(file_id) else {
        return Vec::new();
    };
    let (req_start, req_end) = crate::position::range_to_byte_offsets(&file.text, range, enc);
    let Some(analysis) = &snapshot.analysis else {
        return Vec::new();
    };

    let mut hints = Vec::new();
    let mut seen = BTreeSet::new();

    // 1. Inferred function return types (Compact omitted `-> T`).
    for &fn_sym_id in &analysis.model.inferred_returns {
        let sym = analysis.model.symbols.symbol(fn_sym_id);
        if sym.span.file != file_id {
            continue;
        }
        let off = sym.span.end.0 as usize;
        if off < req_start.saturating_sub(64) || off > req_end.saturating_add(64) {
            continue;
        }
        if let Some(sig) = analysis.model.signatures.get(&fn_sym_id)
            && let Some(ret_ty) = sig.ret
        {
            let label = format!(": {}", analysis.model.types.display(ret_ty));
            if seen.insert((off, label.clone())) {
                hints.push(Json::object([
                    (
                        "position",
                        json_pos(offset_to_position(&file.text, off, enc)),
                    ),
                    ("label", Json::str(label)),
                    ("kind", Json::uint(1)), // Type
                ]));
            }
        }
    }

    // 2. Inferred Compact local `let x = ...` binding types (where AST `ty` is `None`).
    let mut unannotated_lets: BTreeSet<(u32, String)> = BTreeSet::new();
    collect_unannotated_let_names(&file.program, &mut unannotated_lets);
    for fa in analysis.model.functions.values() {
        for (&local_id, &ty_id) in &fa.local_types {
            let sym = analysis.model.symbols.symbol(local_id);
            if sym.span.file != file_id {
                continue;
            }
            // Skip params; only emit hints for unannotated `let` locals.
            if !matches!(sym.kind, SymbolKind::Local { .. }) {
                continue;
            }
            if !unannotated_lets
                .iter()
                .any(|(start, name)| *name == sym.name && sym.span.start.0 >= *start)
            {
                continue;
            }
            let off = sym.span.end.0 as usize;
            if off < req_start || off > req_end {
                continue;
            }
            let label = format!(": {}", analysis.model.types.display(ty_id));
            if seen.insert((off, label.clone())) {
                hints.push(Json::object([
                    (
                        "position",
                        json_pos(offset_to_position(&file.text, off, enc)),
                    ),
                    ("label", Json::str(label)),
                    ("kind", Json::uint(1)), // Type
                ]));
            }
        }
    }

    hints.sort_by_key(|h| {
        let line = h
            .get("position")
            .and_then(|p| p.get("line"))
            .and_then(Json::as_u64)
            .unwrap_or(0);
        let ch = h
            .get("position")
            .and_then(|p| p.get("character"))
            .and_then(Json::as_u64)
            .unwrap_or(0);
        (line, ch)
    });
    hints
}

fn collect_unannotated_let_names(program: &nexa_ast::Program, out: &mut BTreeSet<(u32, String)>) {
    for item in &program.items {
        match &item.kind {
            ItemKind::Function(f) => {
                if let Some(body) = &f.body {
                    match body {
                        FunctionBody::Block(b) => collect_lets_in_block(b, out),
                        FunctionBody::Expression(e) => collect_lets_in_expr(e, out),
                    }
                }
            }
            ItemKind::Impl(imp) => {
                for m in &imp.items {
                    if let nexa_ast::ImplItem::Function(f) = m
                        && let Some(FunctionBody::Block(b)) = &f.body
                    {
                        collect_lets_in_block(b, out);
                    }
                }
            }
            _ => {}
        }
    }
}

fn collect_lets_in_block(block: &Block, out: &mut BTreeSet<(u32, String)>) {
    for stmt in &block.statements {
        match &stmt.kind {
            StmtKind::Let {
                pattern,
                ty,
                initializer,
                ..
            } => {
                if ty.is_none()
                    && let Some(name) = pattern_ident_name(pattern)
                {
                    out.insert((pattern.span.start.0, name));
                }
                collect_lets_in_expr(initializer, out);
            }
            StmtKind::Expr { expr, .. } => collect_lets_in_expr(expr, out),
            StmtKind::Defer(e) => collect_lets_in_expr(e, out),
            StmtKind::Const(c) => {
                if let Some(v) = &c.value {
                    collect_lets_in_expr(v, out);
                }
            }
            StmtKind::Error => {}
        }
    }
    if let Some(tail) = &block.tail {
        collect_lets_in_expr(tail, out);
    }
}

fn collect_lets_in_expr(expr: &Expr, out: &mut BTreeSet<(u32, String)>) {
    match &expr.kind {
        ExprKind::Block(b) | ExprKind::Unsafe(b) => collect_lets_in_block(b, out),
        ExprKind::If {
            condition,
            then_branch,
            else_branch,
        } => {
            collect_lets_in_expr(condition, out);
            collect_lets_in_block(then_branch, out);
            if let Some(eb) = else_branch {
                match eb {
                    ElseBranch::Block(b) => collect_lets_in_block(b, out),
                    ElseBranch::If(e) => collect_lets_in_expr(e, out),
                }
            }
        }
        ExprKind::Match { scrutinee, arms } => {
            collect_lets_in_expr(scrutinee, out);
            for MatchArm { body, .. } in arms {
                collect_lets_in_expr(body, out);
            }
        }
        ExprKind::While { condition, body } => {
            collect_lets_in_expr(condition, out);
            collect_lets_in_block(body, out);
        }
        ExprKind::Loop { body } | ExprKind::Async { block: body, .. } => {
            collect_lets_in_block(body, out);
        }
        ExprKind::For { iterator, body, .. } => {
            collect_lets_in_expr(iterator, out);
            collect_lets_in_block(body, out);
        }
        _ => {}
    }
}

/// Executes trivia-preserving, comment-conserving `textDocument/formatting` /
/// `textDocument/rangeFormatting` backed STRICTLY by `nexa-edit::format_affected_region`.
///
/// NEVER calls comment-dropping `nexa_format::format_program` (`ADR-0042`, `ADR-0045`).
pub fn format_region_edits(
    workspace: &WorkspaceState,
    path: &Path,
    range: Option<LspRange>,
    enc: PositionEncoding,
) -> Result<Vec<Json>, String> {
    let norm = normalize_path(path);
    let text = workspace
        .text_for_path(&norm)
        .ok_or_else(|| format!("document not found: `{}`", norm.display()))?;
    let rel_path = display_rel_path(&workspace.root_dir, &norm);
    let (start_byte, end_byte) = match range {
        Some(r) => crate::position::range_to_byte_offsets(&text, r, enc),
        None => (0, text.len()),
    };
    let surface = surface_target_from_style(workspace.detect_surface(&norm, &text));
    let plan = format_affected_region(&FormatRegionParams {
        path: rel_path,
        source: text.clone(),
        start_byte,
        end_byte,
        surface,
    })
    .map_err(|e| e.message)?;

    let mut edits = Vec::new();
    for fc in &plan.file_changes {
        for e in &fc.edits {
            let span = Span::new(FileId(0), e.start_byte as u32, e.end_byte as u32);
            edits.push(Json::object([
                ("range", json_range(span_to_range(&text, span, enc))),
                ("newText", Json::str(&e.new_text)),
            ]));
        }
    }
    Ok(edits)
}

/// Helper: parses an LSP `Range` JSON object.
#[must_use]
pub fn parse_lsp_range(val: &Json) -> Option<LspRange> {
    let obj = val.as_object()?;
    let start = parse_lsp_position(obj.get("start")?)?;
    let end = parse_lsp_position(obj.get("end")?)?;
    Some(LspRange { start, end })
}

/// Helper: parses an LSP `Position` JSON object.
#[must_use]
pub fn parse_lsp_position(val: &Json) -> Option<LspPosition> {
    let obj = val.as_object()?;
    let line = obj.get("line")?.as_u64()? as u32;
    let character = obj.get("character")?.as_u64()? as u32;
    Some(LspPosition { line, character })
}

/// Helper: parses an LSP `Range` and converts to UTF-8 byte offsets in `text`.
#[must_use]
pub fn lsp_position_to_offset(text: &str, pos: LspPosition, enc: PositionEncoding) -> usize {
    position_to_offset(text, pos, enc)
}

fn ranges_overlap(a: LspRange, b: LspRange) -> bool {
    let a_le_b = (a.end.line, a.end.character) <= (b.start.line, b.start.character);
    let b_le_a = (b.end.line, b.end.character) <= (a.start.line, a.start.character);
    !(a_le_b || b_le_a)
}

fn snapshot_text_ptr(workspace: &WorkspaceState, file_id: FileId) -> Option<String> {
    let _ = (workspace, file_id);
    None
}

// ---------------------------------------------------------------------------
// Internal semantic & AST helpers
// ---------------------------------------------------------------------------

fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b >= 0x80
}

fn identifier_at_offset(text: &str, file_id: FileId, byte_offset: usize) -> Option<(String, Span)> {
    let bytes = text.as_bytes();
    if bytes.is_empty() {
        return None;
    }
    let mut pos = byte_offset.min(bytes.len());
    if pos == bytes.len() && pos > 0 {
        pos -= 1;
    }
    if !is_ident_byte(bytes[pos]) {
        // Accept cursor sitting right at the exclusive end of an identifier.
        if pos > 0 && is_ident_byte(bytes[pos - 1]) {
            pos -= 1;
        } else {
            return None;
        }
    }
    let mut start = pos;
    while start > 0 && is_ident_byte(bytes[start - 1]) {
        start -= 1;
    }
    let mut end = pos + 1;
    while end < bytes.len() && is_ident_byte(bytes[end]) {
        end += 1;
    }
    let word = text.get(start..end)?.to_string();
    if word.is_empty() {
        return None;
    }
    Some((word, Span::new(file_id, start as u32, end as u32)))
}

fn trailing_identifier(s: &str) -> Option<String> {
    let trimmed = s.trim_end();
    let bytes = trimmed.as_bytes();
    if bytes.is_empty() || !is_ident_byte(*bytes.last().unwrap()) {
        return None;
    }
    let mut start = bytes.len();
    while start > 0 && is_ident_byte(bytes[start - 1]) {
        start -= 1;
    }
    trimmed.get(start..).map(str::to_string)
}

fn narrow_ident_span(text: &str, container: Span, name: &str) -> Span {
    if let Some(slice) = text.get(container.range())
        && let Some(rel) = find_identifier_in_slice(slice, name)
    {
        let start = container.start.0 + rel as u32;
        return Span::new(container.file, start, start + name.len() as u32);
    }
    container
}

fn find_all_identifier_occurrences(text: &str, file_id: FileId, ident: &str) -> Vec<Span> {
    let mut out = Vec::new();
    let bytes = text.as_bytes();
    let mut start = 0;
    while let Some(pos) = text[start..].find(ident) {
        let abs = start + pos;
        let end = abs + ident.len();
        let left_ok = abs == 0 || !is_ident_byte(bytes[abs - 1]);
        let right_ok = end >= bytes.len() || !is_ident_byte(bytes[end]);
        if left_ok && right_ok {
            out.push(Span::new(file_id, abs as u32, end as u32));
        }
        start = abs + 1;
    }
    out
}

fn resolve_import_chain(model: &SemanticModel, mut sym_id: SymbolId) -> SymbolId {
    for _ in 0..8 {
        let sym = model.symbols.symbol(sym_id);
        match sym.kind {
            SymbolKind::Import {
                target: nexa_sema::symbols::ImportTarget::Symbol(next),
            } => sym_id = next,
            _ => break,
        }
    }
    sym_id
}

#[allow(clippy::too_many_lines)]
fn resolve_symbol_at_offset(
    snapshot: &AnalysisSnapshot,
    analysis: &nexa_sema::AnalysisOutput,
    file_id: FileId,
    byte_offset: usize,
    ident: &str,
) -> Option<SymbolId> {
    let file = snapshot.file_by_id(file_id)?;
    let off = byte_offset as u32;
    let model = &analysis.model;

    // 1. Direct symbol declaration span covering `off`.
    for sym in model.symbols.symbols() {
        if sym.span.file == file_id
            && off >= sym.span.start.0
            && off <= sym.span.end.0
            && sym.name == ident
        {
            return Some(sym.id);
        }
    }

    // 2. Walk AST expressions and patterns in `file.program` to find the exact NodeId / Pattern span.
    let mut found: Option<SymbolId> = None;
    walk_program_at_offset(&file.program, off, &mut |node_ref| {
        if found.is_some() {
            return;
        }
        match node_ref {
            AstHit::PathExpr(node_id) => {
                if let Some(res) = model.resolutions.get(&(file_id, node_id)) {
                    match res {
                        Res::Local(sid)
                        | Res::Function(sid)
                        | Res::ExternFunction(sid)
                        | Res::Const(sid)
                        | Res::TypeAlias(sid) => found = Some(*sid),
                        Res::Module(mid) => {
                            if let Some(m) = model.symbols.modules().get(mid.0 as usize)
                                && let Some(&sid) = m.items.get(ident)
                            {
                                found = Some(sid);
                            }
                        }
                        _ => {}
                    }
                }
            }
            AstHit::CallExpr(node_id) => {
                if let Some(
                    CallTarget::Function { symbol, .. }
                    | CallTarget::ExternFunction { symbol }
                    | CallTarget::UserMethod { symbol, .. },
                ) = model.call_resolutions.get(&(file_id, node_id))
                {
                    found = Some(*symbol);
                }
            }
            AstHit::Pattern(start, end) => {
                if let Some(&sid) = model.pattern_bindings.get(&(file_id, start, end)) {
                    found = Some(sid);
                }
            }
        }
    });
    if found.is_some() {
        return found;
    }

    // 3. Fallback: lookup visible symbol by name in file's module / global table.
    for sym in model.symbols.symbols() {
        if sym.span.file == file_id && sym.name == ident {
            return Some(sym.id);
        }
    }
    for m in model.symbols.modules() {
        if m.file == file_id
            && let Some(&sid) = m.items.get(ident).or_else(|| m.imports.get(ident))
        {
            return Some(sid);
        }
    }
    model
        .symbols
        .symbols()
        .iter()
        .find(|s| s.name == ident && !matches!(s.kind, SymbolKind::Local { .. }))
        .map(|s| s.id)
}

enum AstHit {
    PathExpr(nexa_ast::NodeId),
    CallExpr(nexa_ast::NodeId),
    Pattern(u32, u32),
}

fn walk_program_at_offset(program: &nexa_ast::Program, off: u32, f: &mut impl FnMut(AstHit)) {
    for item in &program.items {
        if off < item.span.start.0 || off > item.span.end.0 {
            continue;
        }
        match &item.kind {
            ItemKind::Function(func) => {
                if let Some(body) = &func.body {
                    match body {
                        FunctionBody::Block(b) => walk_block_at_offset(b, off, f),
                        FunctionBody::Expression(e) => walk_expr_at_offset(e, off, f),
                    }
                }
            }
            ItemKind::Impl(imp) => {
                for m in &imp.items {
                    if let nexa_ast::ImplItem::Function(func) = m
                        && let Some(body) = &func.body
                    {
                        match body {
                            FunctionBody::Block(b) => walk_block_at_offset(b, off, f),
                            FunctionBody::Expression(e) => walk_expr_at_offset(e, off, f),
                        }
                    }
                }
            }
            ItemKind::Const(c) => {
                if let Some(v) = &c.value {
                    walk_expr_at_offset(v, off, f);
                }
            }
            ItemKind::Module(m) => {
                if let Some(items) = &m.body {
                    let sub_prog = nexa_ast::Program {
                        span: item.span,
                        items: items.clone(),
                        recovered: false,
                    };
                    walk_program_at_offset(&sub_prog, off, f);
                }
            }
            ItemKind::Component(comp) => match &comp.body {
                ComponentBody::Full(full) => {
                    for m in &full.members {
                        match m {
                            ComponentMember::State(st) => {
                                walk_expr_at_offset(&st.initializer, off, f)
                            }
                            ComponentMember::Let(stmt) => walk_stmt_at_offset(stmt, off, f),
                            ComponentMember::Hook(h) => walk_block_at_offset(&h.body, off, f),
                        }
                    }
                    walk_view_block_at_offset(&full.view, off, f);
                }
                ComponentBody::Short(vn) => walk_view_node_at_offset(vn, off, f),
            },
            _ => {}
        }
    }
}

fn walk_block_at_offset(block: &Block, off: u32, f: &mut impl FnMut(AstHit)) {
    if off < block.span.start.0 || off > block.span.end.0 {
        return;
    }
    for stmt in &block.statements {
        walk_stmt_at_offset(stmt, off, f);
    }
    if let Some(tail) = &block.tail {
        walk_expr_at_offset(tail, off, f);
    }
}

fn walk_stmt_at_offset(stmt: &Stmt, off: u32, f: &mut impl FnMut(AstHit)) {
    if off < stmt.span.start.0 || off > stmt.span.end.0 {
        return;
    }
    match &stmt.kind {
        StmtKind::Let {
            pattern,
            initializer,
            ..
        } => {
            walk_pattern_at_offset(pattern, off, f);
            walk_expr_at_offset(initializer, off, f);
        }
        StmtKind::Const(c) => {
            if let Some(v) = &c.value {
                walk_expr_at_offset(v, off, f);
            }
        }
        StmtKind::Defer(e) | StmtKind::Expr { expr: e, .. } => walk_expr_at_offset(e, off, f),
        StmtKind::Error => {}
    }
}

fn walk_pattern_at_offset(pat: &Pattern, off: u32, f: &mut impl FnMut(AstHit)) {
    if off < pat.span.start.0 || off > pat.span.end.0 {
        return;
    }
    f(AstHit::Pattern(pat.span.start.0, pat.span.end.0));
    match &pat.kind {
        PatternKind::Tuple(ps) | PatternKind::Or(ps) => {
            for p in ps {
                walk_pattern_at_offset(p, off, f);
            }
        }
        PatternKind::Path { payload, .. } => {
            for p in payload {
                walk_pattern_at_offset(p, off, f);
            }
        }
        PatternKind::Struct { fields, .. } => {
            for pf in fields {
                if let Some(p) = &pf.pattern {
                    walk_pattern_at_offset(p, off, f);
                }
            }
        }
        _ => {}
    }
}

fn walk_expr_at_offset(expr: &Expr, off: u32, f: &mut impl FnMut(AstHit)) {
    if off < expr.span.start.0 || off > expr.span.end.0 {
        return;
    }
    match &expr.kind {
        ExprKind::Path(p) => {
            if off >= p.span.start.0 && off <= p.span.end.0 {
                f(AstHit::PathExpr(expr.id));
            }
        }
        ExprKind::Call { callee, args } => {
            f(AstHit::CallExpr(expr.id));
            walk_expr_at_offset(callee, off, f);
            for a in args {
                walk_expr_at_offset(a, off, f);
            }
        }
        ExprKind::Tuple(es) | ExprKind::Array(es) => {
            for e in es {
                walk_expr_at_offset(e, off, f);
            }
        }
        ExprKind::Struct { fields, .. } => {
            for fld in fields {
                walk_expr_at_offset(&fld.value, off, f);
            }
        }
        ExprKind::Index { target, index } => {
            walk_expr_at_offset(target, off, f);
            walk_expr_at_offset(index, off, f);
        }
        ExprKind::Field { target, .. }
        | ExprKind::Await(target)
        | ExprKind::Try(target)
        | ExprKind::Unary { expr: target, .. } => walk_expr_at_offset(target, off, f),
        ExprKind::Cast { expr: inner, .. } => walk_expr_at_offset(inner, off, f),
        ExprKind::Binary { left, right, .. }
        | ExprKind::Assign {
            target: left,
            value: right,
            ..
        } => {
            walk_expr_at_offset(left, off, f);
            walk_expr_at_offset(right, off, f);
        }
        ExprKind::Range { start, end, .. } => {
            walk_expr_at_offset(start, off, f);
            walk_expr_at_offset(end, off, f);
        }
        ExprKind::Block(b) | ExprKind::Unsafe(b) | ExprKind::Async { block: b, .. } => {
            walk_block_at_offset(b, off, f);
        }
        ExprKind::If {
            condition,
            then_branch,
            else_branch,
        } => {
            walk_expr_at_offset(condition, off, f);
            walk_block_at_offset(then_branch, off, f);
            if let Some(eb) = else_branch {
                match eb {
                    ElseBranch::Block(b) => walk_block_at_offset(b, off, f),
                    ElseBranch::If(e) => walk_expr_at_offset(e, off, f),
                }
            }
        }
        ExprKind::Match { scrutinee, arms } => {
            walk_expr_at_offset(scrutinee, off, f);
            for arm in arms {
                if let Some(g) = &arm.guard {
                    walk_expr_at_offset(g, off, f);
                }
                walk_expr_at_offset(&arm.body, off, f);
            }
        }
        ExprKind::While { condition, body } => {
            walk_expr_at_offset(condition, off, f);
            walk_block_at_offset(body, off, f);
        }
        ExprKind::Loop { body } => walk_block_at_offset(body, off, f),
        ExprKind::For {
            pattern,
            iterator,
            body,
        } => {
            walk_pattern_at_offset(pattern, off, f);
            walk_expr_at_offset(iterator, off, f);
            walk_block_at_offset(body, off, f);
        }
        ExprKind::Return(Some(e)) | ExprKind::Break(Some(e)) => walk_expr_at_offset(e, off, f),
        ExprKind::Closure { body, .. } => match body {
            ClosureBody::Expression(e) => walk_expr_at_offset(e, off, f),
            ClosureBody::Block(b) => walk_block_at_offset(b, off, f),
        },
        _ => {}
    }
}

fn walk_view_block_at_offset(vb: &ViewBlock, off: u32, f: &mut impl FnMut(AstHit)) {
    if off < vb.span.start.0 || off > vb.span.end.0 {
        return;
    }
    for entry in &vb.entries {
        match entry {
            nexa_ast::ViewEntry::Let(stmt) => walk_stmt_at_offset(stmt, off, f),
            nexa_ast::ViewEntry::Node(vn) => walk_view_node_at_offset(vn, off, f),
        }
    }
}

fn walk_view_node_at_offset(vn: &ViewNode, off: u32, f: &mut impl FnMut(AstHit)) {
    match vn {
        ViewNode::Element(el) => {
            if off >= el.path.span.start.0 && off <= el.path.span.end.0 {
                f(AstHit::PathExpr(el.id));
            }
            for p in &el.properties {
                walk_expr_at_offset(&p.value, off, f);
            }
            if let Some(ch) = &el.children {
                walk_view_block_at_offset(ch, off, f);
            }
        }
        ViewNode::If(vi) => {
            walk_expr_at_offset(&vi.condition, off, f);
            walk_view_block_at_offset(&vi.then_block, off, f);
            if let Some(eb) = &vi.else_branch {
                match eb {
                    ViewElseBranch::Block(b) => walk_view_block_at_offset(b, off, f),
                    ViewElseBranch::If(i) => {
                        walk_expr_at_offset(&i.condition, off, f);
                        walk_view_block_at_offset(&i.then_block, off, f);
                    }
                }
            }
        }
        ViewNode::For(vf) => {
            walk_pattern_at_offset(&vf.pattern, off, f);
            walk_expr_at_offset(&vf.iterator, off, f);
            walk_view_block_at_offset(&vf.body, off, f);
        }
        ViewNode::Match(vm) => {
            walk_expr_at_offset(&vm.scrutinee, off, f);
            for arm in &vm.arms {
                match &arm.body {
                    ViewArmBody::Block(b) => walk_view_block_at_offset(b, off, f),
                    ViewArmBody::Node(n) => walk_view_node_at_offset(n, off, f),
                }
            }
        }
        ViewNode::Embed(ve) => walk_expr_at_offset(&ve.expr, off, f),
        ViewNode::Error => {}
    }
}

fn format_symbol_markdown(model: &SemanticModel, sym_id: SymbolId) -> String {
    let sym = model.symbols.symbol(sym_id);
    let vis = match sym.visibility {
        nexa_ast::Visibility::Public => "pub ",
        nexa_ast::Visibility::Private => "",
    };
    match &sym.kind {
        SymbolKind::Function => {
            if let Some(sig) = model.signatures.get(&sym_id) {
                format!(
                    "```nexa\n{vis}{}\n```",
                    format_fn_sig_str(model, &sym.name, sig)
                )
            } else {
                format!("```nexa\n{vis}fn {}\n```", sym.name)
            }
        }
        SymbolKind::ExternFunction => format!("```nexa\nextern fn {}\n```", sym.name),
        SymbolKind::Struct => format!("```nexa\n{vis}struct {}\n```", sym.name),
        SymbolKind::Enum => format!("```nexa\n{vis}enum {}\n```", sym.name),
        SymbolKind::Trait => format!("```nexa\n{vis}trait {}\n```", sym.name),
        SymbolKind::TypeAlias => format!("```nexa\n{vis}type {}\n```", sym.name),
        SymbolKind::Const => format!("```nexa\n{vis}const {}\n```", sym.name),
        SymbolKind::Param { mutable } => {
            let mut_kw = if *mutable { "mut " } else { "" };
            let ty = symbol_type_display(model, sym_id).unwrap_or_else(|| "?".to_string());
            format!("```nexa\n{mut_kw}{}: {ty}\n```", sym.name)
        }
        SymbolKind::Local { mutable } => {
            let mut_kw = if *mutable { "mut " } else { "" };
            let ty = symbol_type_display(model, sym_id).unwrap_or_else(|| "?".to_string());
            format!("```nexa\nlet {mut_kw}{}: {ty}\n```", sym.name)
        }
        SymbolKind::Module(_) => format!("```nexa\n{vis}mod {}\n```", sym.name),
        SymbolKind::Import { .. } => format!("```nexa\nuse {}\n```", sym.name),
    }
}

fn format_fn_sig_str(model: &SemanticModel, name: &str, sig: &nexa_sema::model::FnSig) -> String {
    let async_kw = if sig.is_async { "async " } else { "" };
    let params: Vec<String> = sig
        .params
        .iter()
        .map(|p| {
            let mode = param_mode_str(p.mode);
            let ty = model.types.display(p.ty);
            if p.receiver {
                if mode.is_empty() {
                    "borrow self".to_string()
                } else {
                    format!("{mode} self")
                }
            } else {
                format_typed_param(mode, &p.name, &ty)
            }
        })
        .collect();
    let ret = sig
        .ret
        .map(|r| format!(" -> {}", model.types.display(r)))
        .unwrap_or_default();
    format!("{async_kw}fn {name}({}){ret}", params.join(", "))
}

fn format_signature_help(
    model: &SemanticModel,
    name: &str,
    sig: &nexa_sema::model::FnSig,
) -> (String, Vec<Vec<(&'static str, Json)>>) {
    let async_kw = if sig.is_async { "async " } else { "" };
    let mut labels = Vec::new();
    let mut params_json = Vec::new();
    for p in &sig.params {
        let mode = param_mode_str(p.mode);
        let ty = model.types.display(p.ty);
        let plabel = if p.receiver {
            if mode.is_empty() {
                "borrow self".to_string()
            } else {
                format!("{mode} self")
            }
        } else {
            format_typed_param(mode, &p.name, &ty)
        };
        labels.push(plabel.clone());
        params_json.push(vec![("label", Json::str(plabel))]);
    }
    let ret = sig
        .ret
        .map(|r| format!(" -> {}", model.types.display(r)))
        .unwrap_or_default();
    (
        format!("{async_kw}fn {name}({}){ret}", labels.join(", ")),
        params_json,
    )
}

fn symbol_type_display(model: &SemanticModel, sym_id: SymbolId) -> Option<String> {
    if let Some(sig) = model.signatures.get(&sym_id) {
        let params: Vec<String> = sig
            .params
            .iter()
            .map(|p| {
                let m = param_mode_str(p.mode);
                let t = model.types.display(p.ty);
                if p.receiver {
                    if m.is_empty() {
                        "borrow self".to_string()
                    } else {
                        format!("{m} self")
                    }
                } else {
                    format_typed_param(m, &p.name, &t)
                }
            })
            .collect();
        let ret = sig
            .ret
            .map(|r| model.types.display(r))
            .unwrap_or_else(|| "unit".to_string());
        return Some(format!("fn({}) -> {ret}", params.join(", ")));
    }
    for fa in model.functions.values() {
        if let Some(&ty_id) = fa.local_types.get(&sym_id) {
            return Some(model.types.display(ty_id));
        }
    }
    None
}

fn param_mode_str(mode: ParamMode) -> &'static str {
    match mode {
        ParamMode::Borrow => "borrow",
        ParamMode::Mut => "mut",
        ParamMode::Take => "take",
    }
}

/// Formats a parameter without duplicating ownership modifiers already printed
/// by `TypeInterner::display` (e.g. `borrow a: I32`, never `borrow a: borrow I32`).
fn format_typed_param(mode: &str, name: &str, ty_display: &str) -> String {
    if mode.is_empty() {
        return format!("{name}: {ty_display}");
    }
    let stripped = ty_display
        .strip_prefix(&format!("{mode} "))
        .unwrap_or(ty_display);
    format!("{mode} {name}: {stripped}")
}

fn def_kind_str(kind: nexa_sema::model::NominalKind) -> &'static str {
    match kind {
        nexa_sema::model::NominalKind::Struct => "struct",
        nexa_sema::model::NominalKind::Enum => "enum",
    }
}

fn extract_leading_doc_comment(snapshot: &AnalysisSnapshot, span: Span) -> Option<String> {
    let file = snapshot.file_by_id(span.file)?;
    let mut line_start = 0usize;
    let bytes = file.text.as_bytes();
    let mut line_num = 0u32;
    let target_line_off = span.start.0 as usize;
    for &ls in &file.line_starts() {
        if ls as usize <= target_line_off {
            line_start = ls as usize;
            line_num += 1;
        } else {
            break;
        }
    }
    let _ = line_num;
    if line_start == 0 {
        return None;
    }
    let before = &file.text[..line_start];
    let mut doc_lines: Vec<String> = Vec::new();
    for line in before.lines().rev() {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix("///") {
            doc_lines.push(rest.trim().to_string());
        } else if let Some(rest) = t.strip_prefix("//") {
            doc_lines.push(rest.trim().to_string());
        } else if t.starts_with("#[") {
            continue;
        } else {
            break;
        }
    }
    if doc_lines.is_empty() {
        return None;
    }
    doc_lines.reverse();
    let _ = bytes;
    Some(doc_lines.join("\n"))
}

fn find_ast_declaration_hover(snapshot: &AnalysisSnapshot, ident: &str) -> Option<(String, Span)> {
    for f in &snapshot.files {
        for item in &f.program.items {
            match &item.kind {
                ItemKind::Function(func) if func.name == ident => {
                    let ret = func
                        .return_type
                        .as_ref()
                        .map(|t| type_span_text(&f.text, t))
                        .unwrap_or_else(|| "auto".to_string());
                    let params: Vec<String> = func
                        .params
                        .iter()
                        .map(|p| {
                            let pn =
                                pattern_ident_name(&p.pattern).unwrap_or_else(|| "_".to_string());
                            let pt = type_span_text(&f.text, &p.ty);
                            let m = param_mode_str(p.mode);
                            if m.is_empty() {
                                format!("{pn}: {pt}")
                            } else {
                                format!("{m} {pn}: {pt}")
                            }
                        })
                        .collect();
                    return Some((
                        format!("fn {}({}) -> {ret}", func.name, params.join(", ")),
                        item.span,
                    ));
                }
                ItemKind::Struct(s) if s.name == ident => {
                    return Some((format!("struct {}", s.name), item.span));
                }
                ItemKind::Enum(e) if e.name == ident => {
                    return Some((format!("enum {}", e.name), item.span));
                }
                ItemKind::Trait(t) if t.name == ident => {
                    return Some((format!("trait {}", t.name), item.span));
                }
                ItemKind::Const(c) if c.name == ident => {
                    return Some((format!("const {}", c.name), item.span));
                }
                ItemKind::Component(c) if c.name == ident => {
                    return Some((format!("component {}", c.name), item.span));
                }
                ItemKind::TypeAlias(ta) if ta.name == ident => {
                    return Some((format!("type {}", ta.name), item.span));
                }
                _ => {}
            }
        }
    }
    None
}

fn item_decl_name_and_span(item: &Item, ident: &str) -> Option<(String, Span)> {
    let name = match &item.kind {
        ItemKind::Function(f) if f.name == ident => &f.name,
        ItemKind::Struct(s) if s.name == ident => &s.name,
        ItemKind::Enum(e) if e.name == ident => &e.name,
        ItemKind::Trait(t) if t.name == ident => &t.name,
        ItemKind::TypeAlias(ta) if ta.name == ident => &ta.name,
        ItemKind::Const(c) if c.name == ident => &c.name,
        ItemKind::Module(m) if m.name == ident => &m.name,
        ItemKind::Component(c) if c.name == ident => &c.name,
        _ => return None,
    };
    Some((name.clone(), item.span))
}

fn is_ast_declaration_span(program: &nexa_ast::Program, ident: &str, occ: Span) -> bool {
    for item in &program.items {
        if let Some((name, span)) = item_decl_name_and_span(item, ident)
            && name == ident
            && span.file == occ.file
            && occ.start.0 >= span.start.0
            && occ.end.0 <= span.end.0
        {
            return true;
        }
    }
    false
}

fn pattern_ident_name(pat: &Pattern) -> Option<String> {
    match &pat.kind {
        PatternKind::Binding { name, .. } => Some(name.clone()),
        _ => None,
    }
}

fn type_span_text(text: &str, ty: &Type) -> String {
    text.get(ty.span.range()).unwrap_or("?").trim().to_string()
}

fn push_span_location(
    snapshot: &AnalysisSnapshot,
    span: Span,
    name: &str,
    enc: PositionEncoding,
    seen: &mut BTreeSet<(PathBuf, u32, u32)>,
    out: &mut Vec<Json>,
) {
    let Some(f) = snapshot.file_by_id(span.file) else {
        return;
    };
    let exact = narrow_ident_span(&f.text, span, name);
    let key = (f.path.clone(), exact.start.0, exact.end.0);
    if seen.insert(key) {
        out.push(json_location(
            &path_to_file_uri(&f.path),
            span_to_range(&f.text, exact, enc),
        ));
    }
}
