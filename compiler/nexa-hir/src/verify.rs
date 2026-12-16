//! Structural and type-integrity verifier for [`HirCrate`].

use nexa_diag::{Diagnostic, Diagnostics, Stage};
use nexa_source::Span;

use crate::ir::*;

/// Diagnostic code emitted on HIR verification failures.
pub const E_HIR_VERIFY: &str = "E0902";

/// Verifies HIR invariants across the entire crate:
/// - no `HirTy::Error` on types, locals, expressions, or patterns;
/// - every `HirLocalId` is in bounds of its enclosing function;
/// - every `HirTyId` is in bounds of `crate.types`;
/// - every `DefId` referenced in structs/enums/variants exists;
/// - every `SymbolId` in direct/method/extern calls exists in the crate tables;
/// - no `HirExprKind::Error` node survives lowering;
/// - `break`/`continue` appear inside a loop; `await` appears in async context.
pub fn verify_hir(hir: &HirCrate) -> Diagnostics {
    let mut diags = Diagnostics::new();
    for hfn in hir.functions.values() {
        let mut v = FnVerifier {
            hir,
            hfn,
            diags: &mut diags,
            loop_depth: 0,
            is_async: hfn.is_async,
        };
        v.verify();
    }
    diags
}

struct FnVerifier<'a> {
    hir: &'a HirCrate,
    hfn: &'a HirFn,
    diags: &'a mut Diagnostics,
    loop_depth: usize,
    is_async: bool,
}

impl FnVerifier<'_> {
    fn error(&mut self, span: Span, msg: impl Into<String>) {
        self.diags
            .push(Diagnostic::error(E_HIR_VERIFY, Stage::Hir, span, msg));
    }

    fn check_ty(&mut self, ty: HirTyId, span: Span, what: &str) {
        if self.hir.types.try_get(ty).is_none() {
            self.error(span, format!("invalid HIR type id {} on {what}", ty.0));
        } else if self.hir.types.contains_error(ty) {
            self.error(span, format!("unresolved error type on {what}"));
        }
    }

    fn check_local(&mut self, id: HirLocalId, span: Span) {
        if (id.0 as usize) >= self.hfn.locals.len() {
            self.error(
                span,
                format!(
                    "HIR local _{} out of bounds (function `{}` has {} locals)",
                    id.0,
                    self.hfn.name,
                    self.hfn.locals.len()
                ),
            );
        }
    }

    fn verify(&mut self) {
        self.check_ty(self.hfn.ret_ty, self.hfn.span, "function return type");
        for local in &self.hfn.locals {
            self.check_ty(local.ty, local.span, &format!("local `{}`", local.name));
        }
        for param in &self.hfn.params {
            self.check_local(param.local, param.span);
            self.check_ty(param.ty, param.span, &format!("param `{}`", param.name));
            if let Some(pat) = &param.pattern {
                self.check_pattern(pat);
            }
        }
        self.check_expr(&self.hfn.body);
    }

    fn check_block(&mut self, block: &HirBlock) {
        self.check_ty(block.ty, block.span, "block");
        for stmt in &block.stmts {
            match &stmt.kind {
                HirStmtKind::Let { pattern, ty, init } => {
                    self.check_ty(*ty, stmt.span, "let binding");
                    self.check_expr(init);
                    self.check_pattern(pattern);
                }
                HirStmtKind::Defer(e) => {
                    let saved = self.loop_depth;
                    self.loop_depth = 0;
                    self.check_expr(e);
                    self.loop_depth = saved;
                }
                HirStmtKind::Expr(e) => self.check_expr(e),
            }
        }
        if let Some(tail) = &block.tail {
            self.check_expr(tail);
        }
    }

    fn check_pattern(&mut self, pat: &HirPattern) {
        self.check_ty(pat.ty, pat.span, "pattern");
        match &pat.kind {
            HirPatternKind::Wildcard | HirPatternKind::Literal(_) => {}
            HirPatternKind::Binding { local, .. } => self.check_local(*local, pat.span),
            HirPatternKind::Tuple(subs) | HirPatternKind::Or(subs) => {
                for s in subs {
                    self.check_pattern(s);
                }
            }
            HirPatternKind::Struct { def, fields } => {
                let Some(info) = self.hir.defs.get(def) else {
                    self.error(pat.span, format!("unknown struct def {} in pattern", def.0));
                    return;
                };
                for (idx, sub) in fields {
                    if *idx >= info.fields.len() {
                        self.error(pat.span, format!("field index {idx} out of range"));
                    }
                    self.check_pattern(sub);
                }
            }
            HirPatternKind::Variant {
                def,
                variant,
                payload,
            } => {
                let Some(info) = self.hir.defs.get(def) else {
                    self.error(pat.span, format!("unknown enum def {} in pattern", def.0));
                    return;
                };
                let Some(v) = info.variants.get(*variant) else {
                    self.error(pat.span, format!("variant index {variant} out of range"));
                    return;
                };
                if v.fields.len() != payload.len() {
                    self.error(
                        pat.span,
                        format!(
                            "variant `{}` expects {} payload(s), pattern has {}",
                            v.name,
                            v.fields.len(),
                            payload.len()
                        ),
                    );
                }
                for sub in payload {
                    self.check_pattern(sub);
                }
            }
        }
    }

    fn check_expr(&mut self, expr: &HirExpr) {
        self.check_ty(expr.ty, expr.span, "expression");
        match &expr.kind {
            HirExprKind::Error => {
                self.error(expr.span, "error node present in HIR");
            }
            HirExprKind::Const(_) => {}
            HirExprKind::Local(id) => self.check_local(*id, expr.span),
            HirExprKind::FnItem { symbol } => {
                if !self.hir.functions.contains_key(symbol)
                    && !self.hir.builtin_fns.contains_key(symbol)
                {
                    self.error(expr.span, format!("unknown function symbol {}", symbol.0));
                }
            }
            HirExprKind::Tuple(es) | HirExprKind::Array(es) => {
                for e in es {
                    self.check_expr(e);
                }
            }
            HirExprKind::Struct { def, fields, .. } => {
                let Some(info) = self.hir.defs.get(def) else {
                    self.error(expr.span, format!("unknown struct def {}", def.0));
                    return;
                };
                if fields.len() != info.fields.len() {
                    self.error(
                        expr.span,
                        format!(
                            "struct `{}` expects {} fields, got {}",
                            info.name,
                            info.fields.len(),
                            fields.len()
                        ),
                    );
                }
                for (idx, e) in fields {
                    if *idx >= info.fields.len() {
                        self.error(e.span, format!("field index {idx} out of range"));
                    }
                    self.check_expr(e);
                }
            }
            HirExprKind::UnitVariant { def, variant, .. } => match self.hir.defs.get(def) {
                None => self.error(expr.span, format!("unknown enum def {}", def.0)),
                Some(info) if info.variants.get(*variant).is_none() => {
                    self.error(expr.span, format!("variant index {variant} out of range"))
                }
                Some(info) if !info.variants[*variant].fields.is_empty() => self.error(
                    expr.span,
                    format!(
                        "variant `{}` requires payload arguments",
                        info.variants[*variant].name
                    ),
                ),
                _ => {}
            },
            HirExprKind::Call { kind, args } => {
                match kind {
                    HirCallKind::Function { symbol, .. } => {
                        if !self.hir.functions.contains_key(symbol)
                            && !self.hir.builtin_fns.contains_key(symbol)
                        {
                            self.error(expr.span, format!("unknown callee symbol {}", symbol.0));
                        }
                    }
                    HirCallKind::ExternFn { symbol } => {
                        if !self.hir.extern_fns.contains_key(symbol) {
                            self.error(expr.span, format!("unknown extern symbol {}", symbol.0));
                        }
                    }
                    HirCallKind::UserMethod {
                        symbol, receiver, ..
                    } => {
                        if !self.hir.functions.contains_key(symbol) {
                            self.error(expr.span, format!("unknown method symbol {}", symbol.0));
                        }
                        self.check_expr(receiver);
                    }
                    HirCallKind::BuiltinMethod { receiver, .. }
                    | HirCallKind::TraitMethod { receiver, .. } => {
                        self.check_expr(receiver);
                    }
                    HirCallKind::Variant { def, variant, .. } => match self.hir.defs.get(def) {
                        None => self.error(expr.span, format!("unknown enum def {}", def.0)),
                        Some(info) => match info.variants.get(*variant) {
                            None => self
                                .error(expr.span, format!("variant index {variant} out of range")),
                            Some(v) if v.fields.len() != args.len() => self.error(
                                expr.span,
                                format!(
                                    "variant `{}` expects {} args, got {}",
                                    v.name,
                                    v.fields.len(),
                                    args.len()
                                ),
                            ),
                            _ => {}
                        },
                    },
                    HirCallKind::Indirect { callee } => self.check_expr(callee),
                    HirCallKind::BuiltinFn { .. } | HirCallKind::BuiltinAssoc { .. } => {}
                }
                for a in args {
                    self.check_expr(a);
                }
            }
            HirExprKind::Field { target, index, .. } => {
                self.check_expr(target);
                if *index == usize::MAX {
                    self.error(expr.span, "unresolved field index in HIR");
                }
            }
            HirExprKind::Index { target, index } => {
                self.check_expr(target);
                self.check_expr(index);
            }
            HirExprKind::Unary { expr: e, .. } | HirExprKind::Cast { expr: e, .. } => {
                self.check_expr(e);
            }
            HirExprKind::Binary { left, right, .. }
            | HirExprKind::Assign {
                target: left,
                value: right,
                ..
            }
            | HirExprKind::Range {
                start: left,
                end: right,
                ..
            } => {
                self.check_expr(left);
                self.check_expr(right);
            }
            HirExprKind::Block(b) | HirExprKind::Unsafe(b) => self.check_block(b),
            HirExprKind::If {
                cond,
                then_branch,
                else_branch,
            } => {
                self.check_expr(cond);
                self.check_block(then_branch);
                if let Some(eb) = else_branch {
                    self.check_expr(eb);
                }
            }
            HirExprKind::Match { scrutinee, arms } => {
                self.check_expr(scrutinee);
                for arm in arms {
                    self.check_pattern(&arm.pattern);
                    if let Some(g) = &arm.guard {
                        self.check_expr(g);
                    }
                    self.check_expr(&arm.body);
                }
            }
            HirExprKind::While { cond, body } => {
                self.check_expr(cond);
                self.loop_depth += 1;
                self.check_block(body);
                self.loop_depth -= 1;
            }
            HirExprKind::Loop { body } => {
                self.loop_depth += 1;
                self.check_block(body);
                self.loop_depth -= 1;
            }
            HirExprKind::For {
                pattern,
                iter,
                body,
            } => {
                self.check_expr(iter);
                self.check_pattern(pattern);
                self.loop_depth += 1;
                self.check_block(body);
                self.loop_depth -= 1;
            }
            HirExprKind::Return(inner) => {
                if let Some(e) = inner {
                    self.check_expr(e);
                }
            }
            HirExprKind::Break(inner) => {
                if self.loop_depth == 0 {
                    self.error(expr.span, "`break` outside loop in HIR");
                }
                if let Some(e) = inner {
                    self.check_expr(e);
                }
            }
            HirExprKind::Continue => {
                if self.loop_depth == 0 {
                    self.error(expr.span, "`continue` outside loop in HIR");
                }
            }
            HirExprKind::Closure {
                params,
                captures,
                body,
                ..
            } => {
                for p in params {
                    self.check_local(p.local, p.span);
                }
                for c in captures {
                    self.check_local(c.local, expr.span);
                }
                let saved_loop = self.loop_depth;
                let saved_async = self.is_async;
                self.loop_depth = 0;
                self.is_async = false;
                self.check_expr(body);
                self.loop_depth = saved_loop;
                self.is_async = saved_async;
            }
            HirExprKind::AsyncBlock { captures, body, .. } => {
                for c in captures {
                    self.check_local(c.local, expr.span);
                }
                let saved_loop = self.loop_depth;
                let saved_async = self.is_async;
                self.loop_depth = 0;
                self.is_async = true;
                self.check_block(body);
                self.loop_depth = saved_loop;
                self.is_async = saved_async;
            }
            HirExprKind::Await(inner) => {
                if !self.is_async {
                    self.error(expr.span, "`.await` outside async context in HIR");
                }
                self.check_expr(inner);
            }
        }
    }
}
