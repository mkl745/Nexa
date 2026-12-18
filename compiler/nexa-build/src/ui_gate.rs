//! Emission-time availability gate for the `ui` module (X-27).
//!
//! `docs/ui/UI_LANGUAGE.md` §1.5 / §11.2: a package whose manifest
//! `[runtime] profile` does not provide `ui` must still parse and type-check
//! components, but **emission** reports the ordinary unavailable-API
//! diagnostic `E0801` at the first component that would be linked. This
//! module answers the only question the gate needs: *does this HIR program
//! reference the `ui` module at all?*
//!
//! The scan is deliberately syntactic over HIR (canonical builtin paths,
//! builtin call owners, and nominal types whose module path is `ui`), so it
//! cannot be defeated by a component whose body happens to be empty: every
//! component function signature mentions `ui::Context` and `ui::Node`.

use nexa_hir::{
    HirCallKind, HirCrate, HirExpr, HirExprKind, HirFn, HirMatchArm, HirPattern, HirPatternKind,
    HirStmt, HirStmtKind, HirTy, HirTyId,
};
use nexa_source::Span;

/// Builtin assoc/method owners that only exist in the `ui` module.
const UI_OWNERS: &[&str] = &["Context", "State", "Handler", "Key"];

/// Returns the span of the earliest (file, offset) HIR function that
/// references the `ui` module, or `None` when nothing does.
///
/// "Earliest" is by source position so the diagnostic lands on the first
/// component a reader would expect, independent of `SymbolId` numbering.
#[must_use]
pub fn first_ui_reference(hir: &HirCrate) -> Option<Span> {
    let mut best: Option<Span> = None;
    for func in hir.functions.values() {
        if !fn_references_ui(hir, func) {
            continue;
        }
        best = Some(match best {
            Some(cur) if (cur.file.0, cur.start.0) <= (func.span.file.0, func.span.start.0) => cur,
            _ => func.span,
        });
    }
    best
}

/// Whether a single lowered function mentions `ui` in its signature or body.
#[must_use]
pub fn fn_references_ui(hir: &HirCrate, func: &HirFn) -> bool {
    for param in &func.params {
        if ty_references_ui(hir, param.ty) {
            return true;
        }
    }
    if ty_references_ui(hir, func.ret_ty) {
        return true;
    }
    expr_references_ui(hir, &func.body)
}

/// Whether a HIR type mentions any nominal definition in the `ui` module.
#[must_use]
pub fn ty_references_ui(hir: &HirCrate, ty: HirTyId) -> bool {
    match hir.types.get(ty) {
        HirTy::Struct(def, args) | HirTy::Enum(def, args) => {
            if hir
                .defs
                .get(def)
                .is_some_and(|d| d.module_path.len() == 1 && d.module_path[0] == "ui")
            {
                return true;
            }
            args.iter().any(|&a| ty_references_ui(hir, a))
        }
        HirTy::Tuple(items) => items.iter().any(|&a| ty_references_ui(hir, a)),
        HirTy::Array(item, _) | HirTy::Slice(item) | HirTy::Future(item) => {
            ty_references_ui(hir, *item)
        }
        HirTy::Ref(_, inner) | HirTy::RawPtr { inner, .. } => ty_references_ui(hir, *inner),
        HirTy::FnPtr { params, ret } => {
            params.iter().any(|&a| ty_references_ui(hir, a)) || ty_references_ui(hir, *ret)
        }
        HirTy::Closure { params, ret, .. } => {
            params.iter().any(|&a| ty_references_ui(hir, a)) || ty_references_ui(hir, *ret)
        }
        _ => false,
    }
}

fn expr_references_ui(hir: &HirCrate, expr: &HirExpr) -> bool {
    match &expr.kind {
        HirExprKind::Const(_)
        | HirExprKind::Local(_)
        | HirExprKind::FnItem { .. }
        | HirExprKind::Continue
        | HirExprKind::Error => false,
        HirExprKind::Tuple(items) | HirExprKind::Array(items) => {
            items.iter().any(|e| expr_references_ui(hir, e))
        }
        HirExprKind::Struct { fields, .. } => {
            fields.iter().any(|(_, e)| expr_references_ui(hir, e))
        }
        HirExprKind::UnitVariant { .. } => false,
        HirExprKind::Call { kind, args } => {
            call_kind_references_ui(hir, kind) || args.iter().any(|e| expr_references_ui(hir, e))
        }
        HirExprKind::Field { target, .. } => expr_references_ui(hir, target),
        HirExprKind::Index { target, index } => {
            expr_references_ui(hir, target) || expr_references_ui(hir, index)
        }
        HirExprKind::Unary { expr: inner, .. } | HirExprKind::Await(inner) => {
            expr_references_ui(hir, inner)
        }
        HirExprKind::Binary { left, right, .. } => {
            expr_references_ui(hir, left) || expr_references_ui(hir, right)
        }
        HirExprKind::Assign { target, value, .. } => {
            expr_references_ui(hir, target) || expr_references_ui(hir, value)
        }
        HirExprKind::Cast { expr: inner, .. } => expr_references_ui(hir, inner),
        HirExprKind::Range { start, end, .. } => {
            expr_references_ui(hir, start) || expr_references_ui(hir, end)
        }
        HirExprKind::Block(block) => block_references_ui(hir, &block.stmts, &block.tail),
        HirExprKind::If {
            cond,
            then_branch,
            else_branch,
        } => {
            expr_references_ui(hir, cond)
                || block_references_ui(hir, &then_branch.stmts, &then_branch.tail)
                || else_branch
                    .as_deref()
                    .is_some_and(|e| expr_references_ui(hir, e))
        }
        HirExprKind::Match { scrutinee, arms } => {
            expr_references_ui(hir, scrutinee)
                || arms.iter().any(|arm| match_arm_references_ui(hir, arm))
        }
        HirExprKind::While { cond, body } => {
            expr_references_ui(hir, cond) || block_references_ui(hir, &body.stmts, &body.tail)
        }
        HirExprKind::Loop { body } | HirExprKind::AsyncBlock { body, .. } => {
            block_references_ui(hir, &body.stmts, &body.tail)
        }
        HirExprKind::For { iter, body, .. } => {
            expr_references_ui(hir, iter) || block_references_ui(hir, &body.stmts, &body.tail)
        }
        HirExprKind::Return(inner) | HirExprKind::Break(inner) => {
            inner.as_deref().is_some_and(|e| expr_references_ui(hir, e))
        }
        HirExprKind::Closure { body, .. } => expr_references_ui(hir, body),
        HirExprKind::Unsafe(block) => block_references_ui(hir, &block.stmts, &block.tail),
    }
}

fn block_references_ui(hir: &HirCrate, stmts: &[HirStmt], tail: &Option<Box<HirExpr>>) -> bool {
    stmts.iter().any(|stmt| match &stmt.kind {
        HirStmtKind::Let { init, .. } | HirStmtKind::Defer(init) => expr_references_ui(hir, init),
        HirStmtKind::Expr(e) => expr_references_ui(hir, e),
    }) || tail.as_deref().is_some_and(|e| expr_references_ui(hir, e))
}

fn match_arm_references_ui(hir: &HirCrate, arm: &HirMatchArm) -> bool {
    pattern_references_ui(hir, &arm.pattern)
        || arm
            .guard
            .as_ref()
            .is_some_and(|g| expr_references_ui(hir, g))
        || expr_references_ui(hir, &arm.body)
}

fn pattern_references_ui(hir: &HirCrate, pattern: &HirPattern) -> bool {
    match &pattern.kind {
        HirPatternKind::Wildcard | HirPatternKind::Binding { .. } | HirPatternKind::Literal(_) => {
            false
        }
        HirPatternKind::Tuple(items) | HirPatternKind::Or(items) => {
            items.iter().any(|p| pattern_references_ui(hir, p))
        }
        HirPatternKind::Struct { fields, .. } => {
            fields.iter().any(|(_, p)| pattern_references_ui(hir, p))
        }
        HirPatternKind::Variant { payload, .. } => {
            payload.iter().any(|p| pattern_references_ui(hir, p))
        }
    }
}

fn call_kind_references_ui(hir: &HirCrate, kind: &HirCallKind) -> bool {
    match kind {
        // Builtin elements (`ui::Text`, `ui::Fragment`, …) publish their
        // canonical path in `builtin_fns` even though the call node is an
        // ordinary direct call (see HIR lowering of element heads).
        HirCallKind::Function { symbol, .. } => hir
            .builtin_fns
            .get(symbol)
            .is_some_and(|p| p.starts_with("ui::")),
        HirCallKind::BuiltinFn { path, .. } => path.starts_with("ui::"),
        HirCallKind::BuiltinAssoc { owner, .. } => UI_OWNERS.contains(&owner.as_str()),
        HirCallKind::BuiltinMethod {
            owner, receiver, ..
        } => UI_OWNERS.contains(&owner.as_str()) || expr_references_ui(hir, receiver),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nexa_ast::Surface;
    use nexa_sema::model::SourceUnit;
    use nexa_source::SourceMap;

    fn lower(src: &str) -> (HirCrate, SourceMap) {
        let mut sources = SourceMap::new();
        let file = sources.add_file(std::path::PathBuf::from("gate.nx"), src.to_string());
        let parsed = nexa_parser::parse(file, src, Surface::Mixed);
        assert!(!parsed.diagnostics.has_errors(), "{:?}", parsed.diagnostics);
        let analysis = nexa_sema::analyze_full(
            vec![SourceUnit {
                file,
                module_path: Vec::new(),
                program: parsed.program,
            }],
            &mut sources,
            Surface::Mixed,
        );
        assert!(
            !analysis.diagnostics.has_errors(),
            "{:?}",
            analysis.diagnostics
        );
        let (hir, diags) = nexa_hir::lower_to_hir(&analysis);
        assert!(!diags.has_errors(), "{:?}", diags);
        let ver = nexa_hir::verify_hir(&hir);
        assert!(!ver.has_errors(), "{:?}", ver);
        (hir, sources)
    }

    const WITH_COMPONENT: &str = "use ui::State;\n\
        pub component Greet(label: borrow str) {\n\
            view { Text(text: label) }\n\
        }\n\
        fn main() -> () {}\n";

    const WITHOUT_UI: &str = "fn add(a: I32, b: I32) -> I32 = a + b\n\
        fn main() -> () {\n\
            let x = add(1, 2)\n\
        }\n";

    #[test]
    fn component_is_detected_as_ui_reference() {
        let (hir, _sources) = lower(WITH_COMPONENT);
        assert!(
            first_ui_reference(&hir).is_some(),
            "a component must count as a `ui` reference for X-27"
        );
    }

    #[test]
    fn plain_core_program_is_not_a_ui_reference() {
        let (hir, _sources) = lower(WITHOUT_UI);
        assert_eq!(
            first_ui_reference(&hir),
            None,
            "non-UI programs must not be gated"
        );
    }

    #[test]
    fn detected_span_points_at_the_component_function() {
        let (hir, sources) = lower(WITH_COMPONENT);
        let span = first_ui_reference(&hir).expect("component detected");
        let text = sources.get(span.file).map(|f| f.text()).unwrap_or_default();
        let end = (span.end.0 as usize).min(text.len());
        let start = (span.start.0 as usize).min(end);
        // The span must land inside the component's declaration region, i.e.
        // at or before the `view` block of `Greet`.
        assert!(
            start <= text.find("view").unwrap_or(start),
            "span should point at the component, got {:?}",
            &text[start..end]
        );
    }
}
