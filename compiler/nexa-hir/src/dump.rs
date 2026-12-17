//! Deterministic HIR printer, including span- and ID-canonicalized output for
//! Compact↔Pro equivalence verification (`COMPACT_PRO_EQUIVALENCE.md`).

use std::fmt::Write as _;

use nexa_ast::ParamMode;
use nexa_sema::builtins::is_builtin_def;

use crate::ir::*;

/// Formats the full crate HIR including source spans.
pub fn dump_crate(hir: &HirCrate) -> String {
    dump_inner(hir, false)
}

/// Formats the full crate HIR with spans and incidental IDs stripped so
/// equivalent Compact and Pro sources produce byte-identical output.
pub fn dump_crate_canonical(hir: &HirCrate) -> String {
    dump_inner(hir, true)
}

/// Formats a single function canonically (omitting spans and the function's own
/// name when comparing paired Compact/Pro functions such as `add_c` vs `add_p`).
pub fn dump_fn_canonical(hir: &HirCrate, hfn: &HirFn, erase_name: bool) -> String {
    let mut out = String::new();
    let mut p = Printer {
        hir,
        canonical: true,
        out: &mut out,
    };
    p.write_fn(hfn, erase_name);
    out
}

fn dump_inner(hir: &HirCrate, canonical: bool) -> String {
    let mut out = String::new();
    let mut p = Printer {
        hir,
        canonical,
        out: &mut out,
    };
    for def in hir.defs.values() {
        if is_builtin_def(def.def) {
            continue;
        }
        let vis = if def.is_pub { "pub " } else { "" };
        let kind = match def.kind {
            HirDefKind::Struct => "struct",
            HirDefKind::Enum => "enum",
        };
        let repr = if def.repr_c { "#[repr(C)] " } else { "" };
        let qname = qual(&def.module_path, &def.name);
        let _ = writeln!(p.out, "{repr}{vis}{kind} {qname} {{");
        for (i, f) in def.fields.iter().enumerate() {
            let fvis = if f.is_pub { "pub " } else { "" };
            let _ = writeln!(
                p.out,
                "    f{i}: {fvis}{}: {},",
                f.name,
                hir.types.format(f.ty, &hir.defs)
            );
        }
        for (i, v) in def.variants.iter().enumerate() {
            let fs: Vec<String> = v
                .fields
                .iter()
                .map(|t| hir.types.format(*t, &hir.defs))
                .collect();
            let _ = writeln!(p.out, "    v{i}: {}({}),", v.name, fs.join(", "));
        }
        let _ = writeln!(p.out, "}}");
    }
    for c in hir.consts.values() {
        let _ = writeln!(
            p.out,
            "const {}: {} = {};",
            c.name,
            hir.types.format(c.ty, &hir.defs),
            c.value
        );
    }
    for e in hir.extern_fns.values() {
        let ps: Vec<String> = e
            .params
            .iter()
            .map(|(n, t)| format!("{n}: {}", hir.types.format(*t, &hir.defs)))
            .collect();
        let _ = writeln!(
            p.out,
            "extern {:?} fn {}({}) -> {};",
            e.abi,
            e.name,
            ps.join(", "),
            hir.types.format(e.ret, &hir.defs)
        );
    }
    for hfn in hir.functions.values() {
        p.write_fn(hfn, false);
    }
    out
}

struct Printer<'a> {
    hir: &'a HirCrate,
    canonical: bool,
    out: &'a mut String,
}

impl Printer<'_> {
    fn write_fn(&mut self, hfn: &HirFn, erase_name: bool) {
        let vis = if hfn.is_pub { "pub " } else { "" };
        let asyn = if hfn.is_async { "async " } else { "" };
        let name = if erase_name {
            "<fn>".to_string()
        } else {
            qual(&hfn.module_path, &hfn.name)
        };
        let ps: Vec<String> = hfn
            .params
            .iter()
            .map(|p| {
                let mode = match p.mode {
                    ParamMode::Borrow => "borrow",
                    ParamMode::Mut => "mut",
                    ParamMode::Take => "take",
                };
                format!(
                    "{mode} _{}: {}",
                    p.local.0,
                    self.fmt_ty(p.ty, &hfn.generics)
                )
            })
            .collect();
        let _ = writeln!(
            self.out,
            "{vis}{asyn}fn {name}({}) -> {} {{",
            ps.join(", "),
            self.fmt_ty(hfn.ret_ty, &hfn.generics)
        );
        self.write_indent(1);
        self.write_expr(&hfn.body, &hfn.generics, 1);
        let _ = writeln!(self.out, "\n}}");
    }

    fn fmt_ty(&self, ty: HirTyId, generics: &[u32]) -> String {
        if !self.canonical {
            return self.hir.types.format(ty, &self.hir.defs);
        }
        // Canonicalize closure IDs and generic parameter numbering.
        match self.hir.types.try_get(ty) {
            Some(HirTy::Param(p)) => {
                let idx = generics.iter().position(|g| g == p).unwrap_or(*p as usize);
                format!("G{idx}")
            }
            Some(HirTy::Closure { params, ret, .. }) => {
                let ps: Vec<String> = params.iter().map(|p| self.fmt_ty(*p, generics)).collect();
                format!(
                    "closure({}) -> {}",
                    ps.join(", "),
                    self.fmt_ty(*ret, generics)
                )
            }
            Some(HirTy::Tuple(es)) => {
                let inner: Vec<String> = es.iter().map(|e| self.fmt_ty(*e, generics)).collect();
                format!("({})", inner.join(", "))
            }
            Some(HirTy::Array(i, n)) => format!("[{}; {}]", self.fmt_ty(*i, generics), n),
            Some(HirTy::Slice(i)) => format!("[{}]", self.fmt_ty(*i, generics)),
            Some(HirTy::Struct(d, a)) | Some(HirTy::Enum(d, a)) => {
                let name = self
                    .hir
                    .defs
                    .get(d)
                    .map(|info| info.name.as_str())
                    .unwrap_or("?");
                if a.is_empty() {
                    name.to_string()
                } else {
                    let inner: Vec<String> = a.iter().map(|x| self.fmt_ty(*x, generics)).collect();
                    format!("{name}<{}>", inner.join(", "))
                }
            }
            Some(HirTy::Ref(HirRefMode::Borrow, i)) => {
                format!("borrow {}", self.fmt_ty(*i, generics))
            }
            Some(HirTy::Ref(HirRefMode::Mut, i)) => format!("mut {}", self.fmt_ty(*i, generics)),
            Some(HirTy::RawPtr { mutable, inner }) => {
                format!(
                    "*{} {}",
                    if *mutable { "mut" } else { "const" },
                    self.fmt_ty(*inner, generics)
                )
            }
            Some(HirTy::FnPtr { params, ret }) => {
                let ps: Vec<String> = params.iter().map(|p| self.fmt_ty(*p, generics)).collect();
                format!("fn({}) -> {}", ps.join(", "), self.fmt_ty(*ret, generics))
            }
            Some(HirTy::Future(i)) => format!("Future<{}>", self.fmt_ty(*i, generics)),
            _ => self.hir.types.format(ty, &self.hir.defs),
        }
    }

    fn write_indent(&mut self, depth: usize) {
        for _ in 0..depth {
            self.out.push_str("    ");
        }
    }

    fn write_block(&mut self, block: &HirBlock, generics: &[u32], depth: usize) {
        let _ = writeln!(self.out, "{{");
        for s in &block.stmts {
            self.write_indent(depth + 1);
            match &s.kind {
                HirStmtKind::Let { pattern, ty, init } => {
                    self.out.push_str("let ");
                    self.write_pat(pattern, generics);
                    let _ = write!(self.out, ": {} = ", self.fmt_ty(*ty, generics));
                    self.write_expr(init, generics, depth + 1);
                    let _ = writeln!(self.out, ";");
                }
                HirStmtKind::Defer(e) => {
                    self.out.push_str("defer ");
                    self.write_expr(e, generics, depth + 1);
                    let _ = writeln!(self.out, ";");
                }
                HirStmtKind::Expr(e) => {
                    self.write_expr(e, generics, depth + 1);
                    let _ = writeln!(self.out, ";");
                }
            }
        }
        if let Some(tail) = &block.tail {
            self.write_indent(depth + 1);
            self.write_expr(tail, generics, depth + 1);
            let _ = writeln!(self.out);
        }
        self.write_indent(depth);
        self.out.push('}');
    }

    fn write_pat(&mut self, pat: &HirPattern, _generics: &[u32]) {
        match &pat.kind {
            HirPatternKind::Wildcard => self.out.push('_'),
            HirPatternKind::Binding { local, mutable } => {
                let m = if *mutable { "mut " } else { "" };
                let _ = write!(self.out, "{m}_{}", local.0);
            }
            HirPatternKind::Literal(v) => {
                let _ = write!(self.out, "{v}");
            }
            HirPatternKind::Tuple(subs) => {
                self.out.push('(');
                for (i, s) in subs.iter().enumerate() {
                    if i > 0 {
                        self.out.push_str(", ");
                    }
                    self.write_pat(s, _generics);
                }
                self.out.push(')');
            }
            HirPatternKind::Struct { def, fields } => {
                let name = self
                    .hir
                    .defs
                    .get(def)
                    .map(|d| d.name.as_str())
                    .unwrap_or("?");
                let _ = write!(self.out, "{name} {{ ");
                for (i, (idx, sub)) in fields.iter().enumerate() {
                    if i > 0 {
                        self.out.push_str(", ");
                    }
                    let _ = write!(self.out, "f{idx}: ");
                    self.write_pat(sub, _generics);
                }
                self.out.push_str(" }");
            }
            HirPatternKind::Variant {
                def,
                variant,
                payload,
            } => {
                let (ename, vname) = self
                    .hir
                    .defs
                    .get(def)
                    .map(|d| {
                        let vn = d
                            .variants
                            .get(*variant)
                            .map(|v| v.name.as_str())
                            .unwrap_or("?");
                        (d.name.as_str(), vn)
                    })
                    .unwrap_or(("?", "?"));
                let _ = write!(self.out, "{ename}::{vname}");
                if !payload.is_empty() {
                    self.out.push('(');
                    for (i, s) in payload.iter().enumerate() {
                        if i > 0 {
                            self.out.push_str(", ");
                        }
                        self.write_pat(s, _generics);
                    }
                    self.out.push(')');
                }
            }
            HirPatternKind::Or(alts) => {
                for (i, a) in alts.iter().enumerate() {
                    if i > 0 {
                        self.out.push_str(" | ");
                    }
                    self.write_pat(a, _generics);
                }
            }
        }
    }

    fn write_expr(&mut self, expr: &HirExpr, generics: &[u32], depth: usize) {
        match &expr.kind {
            HirExprKind::Const(v) => {
                let _ = write!(self.out, "({v}: {})", self.fmt_ty(expr.ty, generics));
            }
            HirExprKind::Local(id) => {
                let _ = write!(self.out, "_{}", id.0);
            }
            HirExprKind::FnItem { symbol } => {
                let name = self
                    .hir
                    .functions
                    .get(symbol)
                    .map(|f| qual(&f.module_path, &f.name))
                    .or_else(|| self.hir.builtin_fns.get(symbol).cloned())
                    .unwrap_or_else(|| format!("sym#{}", symbol.0));
                let _ = write!(self.out, "fn_item({name})");
            }
            HirExprKind::Tuple(es) => {
                self.out.push('(');
                for (i, e) in es.iter().enumerate() {
                    if i > 0 {
                        self.out.push_str(", ");
                    }
                    self.write_expr(e, generics, depth);
                }
                self.out.push(')');
            }
            HirExprKind::Array(es) => {
                self.out.push('[');
                for (i, e) in es.iter().enumerate() {
                    if i > 0 {
                        self.out.push_str(", ");
                    }
                    self.write_expr(e, generics, depth);
                }
                self.out.push(']');
            }
            HirExprKind::Struct { def, fields, .. } => {
                let name = self
                    .hir
                    .defs
                    .get(def)
                    .map(|d| d.name.as_str())
                    .unwrap_or("?");
                let _ = write!(self.out, "{name} {{ ");
                for (i, (idx, e)) in fields.iter().enumerate() {
                    if i > 0 {
                        self.out.push_str(", ");
                    }
                    let _ = write!(self.out, "f{idx}: ");
                    self.write_expr(e, generics, depth);
                }
                self.out.push_str(" }");
            }
            HirExprKind::UnitVariant { def, variant, .. } => {
                let (ename, vname) = self
                    .hir
                    .defs
                    .get(def)
                    .map(|d| {
                        let vn = d
                            .variants
                            .get(*variant)
                            .map(|v| v.name.as_str())
                            .unwrap_or("?");
                        (d.name.as_str(), vn)
                    })
                    .unwrap_or(("?", "?"));
                let _ = write!(self.out, "{ename}::{vname}");
            }
            HirExprKind::Call { kind, args } => {
                match kind {
                    HirCallKind::Function { symbol, .. } => {
                        let name = self
                            .hir
                            .functions
                            .get(symbol)
                            .map(|f| qual(&f.module_path, &f.name))
                            .or_else(|| self.hir.builtin_fns.get(symbol).cloned())
                            .unwrap_or_else(|| format!("sym#{}", symbol.0));
                        self.out.push_str(&name);
                    }
                    HirCallKind::BuiltinFn { path, .. } => self.out.push_str(path),
                    HirCallKind::ExternFn { symbol } => {
                        let name = self
                            .hir
                            .extern_fns
                            .get(symbol)
                            .map(|e| e.name.as_str())
                            .unwrap_or("?");
                        let _ = write!(self.out, "extern::{name}");
                    }
                    HirCallKind::BuiltinAssoc { owner, name, .. } => {
                        let _ = write!(self.out, "{owner}::{name}");
                    }
                    HirCallKind::BuiltinMethod {
                        owner,
                        name,
                        receiver,
                        ..
                    } => {
                        self.write_expr(receiver, generics, depth);
                        let _ = write!(self.out, ".{owner}::{name}");
                    }
                    HirCallKind::UserMethod {
                        symbol, receiver, ..
                    } => {
                        let name = self
                            .hir
                            .functions
                            .get(symbol)
                            .map(|f| f.name.as_str())
                            .unwrap_or("?");
                        self.write_expr(receiver, generics, depth);
                        let _ = write!(self.out, ".{name}");
                    }
                    HirCallKind::TraitMethod {
                        method, receiver, ..
                    } => {
                        self.write_expr(receiver, generics, depth);
                        let _ = write!(self.out, ".{method}");
                    }
                    HirCallKind::Variant { def, variant, .. } => {
                        let (ename, vname) = self
                            .hir
                            .defs
                            .get(def)
                            .map(|d| {
                                let vn = d
                                    .variants
                                    .get(*variant)
                                    .map(|v| v.name.as_str())
                                    .unwrap_or("?");
                                (d.name.as_str(), vn)
                            })
                            .unwrap_or(("?", "?"));
                        let _ = write!(self.out, "{ename}::{vname}");
                    }
                    HirCallKind::Indirect { callee } => {
                        self.write_expr(callee, generics, depth);
                    }
                }
                self.out.push('(');
                for (i, a) in args.iter().enumerate() {
                    if i > 0 {
                        self.out.push_str(", ");
                    }
                    self.write_expr(a, generics, depth);
                }
                self.out.push(')');
            }
            HirExprKind::Field { target, index, .. } => {
                self.write_expr(target, generics, depth);
                let _ = write!(self.out, ".f{index}");
            }
            HirExprKind::Index { target, index } => {
                self.write_expr(target, generics, depth);
                self.out.push('[');
                self.write_expr(index, generics, depth);
                self.out.push(']');
            }
            HirExprKind::Unary { op, expr: e } => {
                let s = match op {
                    HirUnaryOp::Not => "!",
                    HirUnaryOp::Neg => "-",
                    HirUnaryOp::BitNot => "~",
                    HirUnaryOp::Deref => "*",
                    HirUnaryOp::AddrOf => "&",
                    HirUnaryOp::AddrOfMut => "&mut ",
                };
                self.out.push_str(s);
                self.write_expr(e, generics, depth);
            }
            HirExprKind::Binary { op, left, right } => {
                self.out.push('(');
                self.write_expr(left, generics, depth);
                let _ = write!(self.out, " {op:?} ");
                self.write_expr(right, generics, depth);
                self.out.push(')');
            }
            HirExprKind::Assign { target, value, op } => {
                self.write_expr(target, generics, depth);
                match op {
                    None => self.out.push_str(" = "),
                    Some(b) => {
                        let _ = write!(self.out, " {b:?}= ");
                    }
                }
                self.write_expr(value, generics, depth);
            }
            HirExprKind::Cast { expr: e, to } => {
                self.out.push('(');
                self.write_expr(e, generics, depth);
                let _ = write!(self.out, " as {})", self.fmt_ty(*to, generics));
            }
            HirExprKind::Range {
                start,
                end,
                inclusive,
            } => {
                self.write_expr(start, generics, depth);
                self.out.push_str(if *inclusive { "..=" } else { ".." });
                self.write_expr(end, generics, depth);
            }
            HirExprKind::Block(b) => self.write_block(b, generics, depth),
            HirExprKind::Unsafe(b) => {
                self.out.push_str("unsafe ");
                self.write_block(b, generics, depth);
            }
            HirExprKind::If {
                cond,
                then_branch,
                else_branch,
            } => {
                self.out.push_str("if ");
                self.write_expr(cond, generics, depth);
                self.out.push(' ');
                self.write_block(then_branch, generics, depth);
                if let Some(eb) = else_branch {
                    self.out.push_str(" else ");
                    self.write_expr(eb, generics, depth);
                }
            }
            HirExprKind::Match { scrutinee, arms } => {
                self.out.push_str("match ");
                self.write_expr(scrutinee, generics, depth);
                let _ = writeln!(self.out, " {{");
                for arm in arms {
                    self.write_indent(depth + 1);
                    self.write_pat(&arm.pattern, generics);
                    if let Some(g) = &arm.guard {
                        self.out.push_str(" if ");
                        self.write_expr(g, generics, depth + 1);
                    }
                    self.out.push_str(" => ");
                    self.write_expr(&arm.body, generics, depth + 1);
                    let _ = writeln!(self.out, ",");
                }
                self.write_indent(depth);
                self.out.push('}');
            }
            HirExprKind::While { cond, body } => {
                self.out.push_str("while ");
                self.write_expr(cond, generics, depth);
                self.out.push(' ');
                self.write_block(body, generics, depth);
            }
            HirExprKind::Loop { body } => {
                self.out.push_str("loop ");
                self.write_block(body, generics, depth);
            }
            HirExprKind::For {
                pattern,
                iter,
                body,
            } => {
                self.out.push_str("for ");
                self.write_pat(pattern, generics);
                self.out.push_str(" in ");
                self.write_expr(iter, generics, depth);
                self.out.push(' ');
                self.write_block(body, generics, depth);
            }
            HirExprKind::Return(inner) => {
                self.out.push_str("return");
                if let Some(e) = inner {
                    self.out.push(' ');
                    self.write_expr(e, generics, depth);
                }
            }
            HirExprKind::Break(inner) => {
                self.out.push_str("break");
                if let Some(e) = inner {
                    self.out.push(' ');
                    self.write_expr(e, generics, depth);
                }
            }
            HirExprKind::Continue => self.out.push_str("continue"),
            HirExprKind::Closure {
                is_move,
                params,
                body,
                ..
            } => {
                if *is_move {
                    self.out.push_str("move ");
                }
                self.out.push('|');
                for (i, p) in params.iter().enumerate() {
                    if i > 0 {
                        self.out.push_str(", ");
                    }
                    let _ = write!(self.out, "_{}: {}", p.local.0, self.fmt_ty(p.ty, generics));
                }
                self.out.push_str("| ");
                self.write_expr(body, generics, depth);
            }
            HirExprKind::AsyncBlock { is_move, body, .. } => {
                self.out
                    .push_str(if *is_move { "async move " } else { "async " });
                self.write_block(body, generics, depth);
            }
            HirExprKind::Await(e) => {
                self.write_expr(e, generics, depth);
                self.out.push_str(".await");
            }
            HirExprKind::Error => self.out.push_str("<error>"),
        }
        if !self.canonical {
            let _ = write!(
                self.out,
                "@f{}:{}..{}",
                expr.span.file.0, expr.span.start.0, expr.span.end.0
            );
        }
    }
}

fn qual(module_path: &[String], name: &str) -> String {
    if module_path.is_empty() {
        name.to_string()
    } else {
        format!("{}::{name}", module_path.join("::"))
    }
}
