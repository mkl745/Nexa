//! Compact ↔ Pro surface detection, AST type rendering, and surface-aware synthesis helpers
//! (`COMPACT_PRO_EQUIVALENCE.md`, `LANGUAGE_SPEC.md` §2.5).

use nexa_ast::{ParamMode, Surface, Type, TypeKind};
use nexa_source::FileId;

use crate::patch::EditError;
use crate::schema::SurfaceStyle;
use crate::source_index::LosslessSourceIndex;

/// Explicit target surface requested for a synthesized edit (defaults to detected file surface).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SurfaceTarget {
    /// Emit Compact idioms.
    Compact,
    /// Emit Pro idioms (explicit `borrow`/`mut`/`take`, explicit `-> Ret`, explicit `let: Ty`, `;`).
    Pro,
    /// Accept both Compact and Pro idioms (`Surface::Mixed`).
    Mixed,
}

impl SurfaceTarget {
    /// Converts from `SurfaceStyle`.
    pub const fn from_style(style: SurfaceStyle) -> Self {
        match style {
            SurfaceStyle::Compact => Self::Compact,
            SurfaceStyle::Pro => Self::Pro,
            SurfaceStyle::Mixed => Self::Mixed,
        }
    }

    /// Parses an optional user-specified surface string (`"compact"`, `"pro"`, `"mixed"`).
    pub fn parse_optional(opt: Option<&str>) -> Result<Option<Self>, EditError> {
        match opt {
            None => Ok(None),
            Some("compact") => Ok(Some(Self::Compact)),
            Some("pro") => Ok(Some(Self::Pro)),
            Some("mixed") => Ok(Some(Self::Mixed)),
            Some(other) => Err(EditError::invalid_request(format!(
                "unsupported surface `{other}` (expected `compact`, `pro`, or `mixed`)"
            ))),
        }
    }

    /// Resolves the effective target surface, preferring explicit override, then detected file surface.
    pub fn resolve(override_target: Option<Self>, detected: SurfaceStyle) -> Self {
        match override_target {
            Some(t) => t,
            None => match detected {
                SurfaceStyle::Pro => Self::Pro,
                SurfaceStyle::Compact => Self::Compact,
                SurfaceStyle::Mixed => Self::Mixed,
            },
        }
    }

    /// Converts to `nexa_ast::Surface`.
    pub const fn to_ast_surface(self) -> Surface {
        match self {
            Self::Compact => Surface::Compact,
            Self::Pro => Surface::Pro,
            Self::Mixed => Surface::Mixed,
        }
    }

    /// Converts to `SurfaceStyle`.
    pub const fn to_style(self) -> SurfaceStyle {
        match self {
            Self::Compact => SurfaceStyle::Compact,
            Self::Pro => SurfaceStyle::Pro,
            Self::Mixed => SurfaceStyle::Mixed,
        }
    }
}

/// Renders a `nexa_ast::Type` into valid Nexa source syntax in the requested surface.
#[allow(clippy::only_used_in_recursion)]
pub fn ast_type_to_source(ty: &Type, source: &str, target: SurfaceTarget) -> String {
    match &ty.kind {
        TypeKind::Never => "!".to_string(),
        TypeKind::Path(p) => {
            let base = p
                .segments
                .iter()
                .map(|s| s.as_str())
                .collect::<Vec<_>>()
                .join("::");
            if p.generic_args.is_empty() {
                base
            } else {
                let rendered_args: Vec<String> = p
                    .generic_args
                    .iter()
                    .map(|a| ast_type_to_source(a, source, target))
                    .collect();
                format!("{base}<{}>", rendered_args.join(", "))
            }
        }
        TypeKind::Reference { mode, inner } => {
            let inner_s = ast_type_to_source(inner, source, target);
            match mode {
                ParamMode::Borrow => format!("borrow {inner_s}"),
                ParamMode::Mut => format!("mut {inner_s}"),
                ParamMode::Take => format!("take {inner_s}"),
            }
        }
        TypeKind::Pointer { mutable, inner } => {
            let inner_s = ast_type_to_source(inner, source, target);
            if *mutable {
                format!("*mut {inner_s}")
            } else {
                format!("*const {inner_s}")
            }
        }
        TypeKind::Function {
            params,
            return_type,
        } => {
            let ps: Vec<String> = params
                .iter()
                .map(|p| ast_type_to_source(p, source, target))
                .collect();
            let ret = ast_type_to_source(return_type, source, target);
            format!("fn({}) -> {ret}", ps.join(", "))
        }
        TypeKind::Tuple(elems) => {
            if elems.is_empty() {
                "()".to_string()
            } else if elems.len() == 1 {
                format!("({},)", ast_type_to_source(&elems[0], source, target))
            } else {
                let es: Vec<String> = elems
                    .iter()
                    .map(|e| ast_type_to_source(e, source, target))
                    .collect();
                format!("({})", es.join(", "))
            }
        }
        TypeKind::Array { element, length } => {
            let el = ast_type_to_source(element, source, target);
            let len_span = length.span;
            let len_text =
                slice_source_span(source, len_span.start.0 as usize, len_span.end.0 as usize)
                    .unwrap_or_else(|| "0".to_string());
            format!("[{el}; {len_text}]")
        }
        TypeKind::Slice(elem) => {
            format!("[{}]", ast_type_to_source(elem, source, target))
        }
        TypeKind::Error => {
            slice_source_span(source, ty.span.start.0 as usize, ty.span.end.0 as usize)
                .unwrap_or_else(|| "()".to_string())
        }
    }
}

/// Validates that a type snippet parses cleanly under `target` (`Compact`, `Pro`, or `Mixed`).
///
/// Uses a valid Nexa identifier (`nexa_type_probe`, since `E0001` forbids leading `_` identifiers)
/// and handles both plain types (`I64`, `State<I32>`, `*const I32`) and reference-mode-prefixed
/// types (`borrow State<I64>`, `mut I32`) in both Compact and Pro surfaces.
pub fn validate_type_syntax(
    file_id: FileId,
    type_str: &str,
    target: SurfaceTarget,
) -> Result<Type, EditError> {
    let trimmed = type_str.trim();
    if trimmed.is_empty() {
        return Err(EditError::invalid_request(
            "type annotation must not be empty",
        ));
    }
    // Strip optional leading ownership mode (`borrow `, `mut `, `take `) if supplied, so we can parse the underlying Type AST cleanly.
    let bare_ty = strip_leading_mode_word(trimmed);
    let probe = match target {
        SurfaceTarget::Pro => {
            format!("fn nexa_type_probe(borrow x: {bare_ty}) -> I32 {{ return 0; }}")
        }
        SurfaceTarget::Compact | SurfaceTarget::Mixed => {
            format!("fn nexa_type_probe(x: {bare_ty}) -> I32 {{ 0 }}")
        }
    };
    let parsed = nexa_parser::parse(file_id, &probe, target.to_ast_surface());
    if parsed.program.recovered || parsed.diagnostics.has_errors() {
        let first_msg = parsed
            .diagnostics
            .iter()
            .find(|d| d.severity == nexa_diag::Severity::Error)
            .map(|d| format!("{}: {}", d.code, d.message))
            .unwrap_or_else(|| "parse error".to_string());
        return Err(EditError::invalid_request(format!(
            "invalid Nexa type syntax `{trimmed}` for {} surface ({first_msg})",
            target.to_style().as_str()
        )));
    }
    if let Some(nexa_ast::Item {
        kind: nexa_ast::ItemKind::Function(f),
        ..
    }) = parsed.program.items.first()
        && let Some(p) = f.params.first()
    {
        return Ok(p.ty.clone());
    }
    Err(EditError::invalid_request(format!(
        "could not parse type `{trimmed}`"
    )))
}

/// Validates that `decl_source` parses cleanly as one or more complete top-level items
/// in `target` surface.
pub fn validate_declarations_syntax(
    file_id: FileId,
    decl_source: &str,
    target: SurfaceTarget,
) -> Result<usize, EditError> {
    let parsed = nexa_parser::parse(file_id, decl_source, target.to_ast_surface());
    if parsed.program.recovered || parsed.diagnostics.has_errors() {
        let first_msg = parsed
            .diagnostics
            .iter()
            .find(|d| d.severity == nexa_diag::Severity::Error)
            .map(|d| format!("{}: {}", d.code, d.message))
            .unwrap_or_else(|| "parse error".to_string());
        return Err(EditError::invalid_request(format!(
            "declaration text failed to parse in {} surface ({first_msg})",
            target.to_style().as_str()
        )));
    }
    if parsed.program.items.is_empty() {
        return Err(EditError::invalid_request(
            "declaration text must contain at least one complete top-level item",
        ));
    }
    Ok(parsed.program.items.len())
}

/// Formats a `use` import statement cleanly for both Compact and Pro surfaces.
///
/// Note: `nexa-parser` requires trailing `;` on `use` declarations in BOTH Compact and Pro.
pub fn format_use_import(import_path: &str, alias: Option<&str>, group_items: &[String]) -> String {
    let trimmed = import_path.trim().trim_end_matches(';').trim();
    if !group_items.is_empty() {
        format!("use {trimmed}::{{{}}};", group_items.join(", "))
    } else if let Some(a) = alias {
        format!("use {trimmed} as {a};")
    } else {
        format!("use {trimmed};")
    }
}

/// Renders a clean, valid function declaration for `extract_function` in either Compact or Pro.
pub fn render_extracted_function(
    fn_name: &str,
    is_public: bool,
    params: &[(String, ParamMode, String)], // (param_name, mode, type_str_without_mode)
    return_type: Option<&str>,
    body_lines: &[String],
    target: SurfaceTarget,
    indent_unit: &str,
) -> String {
    let mut out = String::new();
    let vis = if is_public { "pub " } else { "" };
    out.push_str(vis);
    out.push_str("fn ");
    out.push_str(fn_name);
    out.push('(');

    let rendered_params: Vec<String> = params
        .iter()
        .map(|(name, mode, ty_str)| match target {
            SurfaceTarget::Pro => {
                let mode_kw = match mode {
                    ParamMode::Borrow => "borrow ",
                    ParamMode::Mut => "mut ",
                    ParamMode::Take => "take ",
                };
                let clean_ty = strip_leading_mode_word(ty_str);
                format!("{mode_kw}{name}: {clean_ty}")
            }
            SurfaceTarget::Compact | SurfaceTarget::Mixed => match mode {
                ParamMode::Borrow => format!("{name}: {ty_str}"),
                ParamMode::Mut => {
                    let clean_ty = strip_leading_mode_word(ty_str);
                    format!("mut {name}: {clean_ty}")
                }
                ParamMode::Take => {
                    let clean_ty = strip_leading_mode_word(ty_str);
                    format!("take {name}: {clean_ty}")
                }
            },
        })
        .collect();
    out.push_str(&rendered_params.join(", "));
    out.push(')');

    let effective_ret = match (target, return_type) {
        (SurfaceTarget::Pro, None) => Some("()"),
        (_, ret) => ret,
    };
    if let Some(ret) = effective_ret {
        out.push_str(" -> ");
        out.push_str(ret);
    }
    out.push_str(" {\n");
    for line in body_lines {
        if line.is_empty() {
            out.push('\n');
        } else {
            out.push_str(indent_unit);
            out.push_str(line);
            out.push('\n');
        }
    }
    out.push('}');
    out
}

fn strip_leading_mode_word(ty: &str) -> &str {
    let t = ty.trim_start();
    if let Some(rest) = t.strip_prefix("borrow ") {
        rest.trim_start()
    } else if let Some(rest) = t.strip_prefix("mut ") {
        rest.trim_start()
    } else if let Some(rest) = t.strip_prefix("take ") {
        rest.trim_start()
    } else {
        t
    }
}

/// Slices a UTF-8 byte span safely if bounds are valid char boundaries.
pub fn slice_source_span(source: &str, start: usize, end: usize) -> Option<String> {
    if start <= end
        && end <= source.len()
        && source.is_char_boundary(start)
        && source.is_char_boundary(end)
    {
        Some(source[start..end].to_string())
    } else {
        None
    }
}

/// Validates an import path (`a::b::c`) and rejects wildcard `*` imports (`MODULE_SYSTEM.md` §1).
pub fn validate_import_path(path_str: &str) -> Result<Vec<String>, EditError> {
    let trimmed = path_str.trim();
    if trimmed.is_empty() {
        return Err(EditError::invalid_request("import path must not be empty"));
    }
    if trimmed.contains('*') {
        return Err(EditError::invalid_request(
            "wildcard imports (`*`) are forbidden by MODULE_SYSTEM.md §1",
        ));
    }
    let segs: Vec<String> = trimmed.split("::").map(|s| s.trim().to_string()).collect();
    if segs.iter().any(|s| s.is_empty()) {
        return Err(EditError::invalid_request(format!(
            "malformed import path `{path_str}`"
        )));
    }
    for seg in &segs {
        crate::source_index::validate_identifier(seg)?;
    }
    Ok(segs)
}

/// Checks whether `source` parses cleanly in `target` surface (or in `Mixed` if `target == Mixed`).
pub fn parses_cleanly_in_surface(source: &str, target: SurfaceTarget) -> bool {
    let idx = LosslessSourceIndex::build(FileId(0), source, Some(target.to_style()));
    idx.is_clean_parse()
}
