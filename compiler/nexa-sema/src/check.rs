//! Function-body type checking: statements, expressions, patterns,
//! exhaustiveness, control flow, and the flow-sensitive ownership state that
//! the MVP ownership pass ([`crate::ownership`]) builds on.
//!
//! Checking is deterministic: functions are visited in module dependency
//! order, then declaration order; expressions are typed bottom-up with
//! top-down expectation flow where it improves inference (literals, closures,
//! variant constructors, branches). Inference variables are union-find
//! records in [`crate::types::TypeInterner`]; unresolved integer/float
//! variables default at the end of each function (I32/F64), and variables
//! that remain unconstrained emit `E0202`.

use std::collections::{BTreeMap, BTreeSet};

use nexa_ast::{
    AssignOp, BinaryOp, Block, ClosureBody, ClosureParam, Expr, ExprKind, FunctionBody, Literal,
    MatchArm, ParamMode, Pattern, PatternKind, Stmt, StmtKind, StructExprField, TypeKind, UnaryOp,
    Visibility,
};
use nexa_source::Span;

use crate::Analyzer;
use crate::builtins::{AssocFnDef, BuiltinTypeRef, owner_key};
use crate::diag_codes as codes;
use crate::model::{
    AccessKind, AccessRecord, AwaitRecord, BorrowRecord, CallTarget, FnAnalysis, MoveRecord, Place,
    Res, RetOrigin, VariantInfo,
};
use crate::resolve::FnEntry;
use crate::symbols::{ModuleId, ScopeId, ScopeKind, SymbolId, SymbolKind};
use crate::types::{DefId, ParamId, RefMode, Ty, TyId};

/// UI component/element checking (9A.1.3) — a child module of `check` so it
/// can use `FnChecker`'s private fields.
pub(crate) mod ui;

/// Records for one loop: entry state and collected break values.
pub(crate) struct LoopFrame {
    /// Whether this is a value-producing `loop`.
    is_value_loop: bool,
    /// Types of `break value` expressions.
    break_values: Vec<TyId>,
    /// Statement index just before the loop body starts.
    stmt_start: u32,
}

/// Per-function body checker.
pub(crate) struct FnChecker<'a, 'b> {
    /// Analyzer under construction.
    pub(crate) analyzer: &'b mut Analyzer<'a>,
    /// Function being checked.
    pub(crate) fn_symbol: SymbolId,
    /// Module the function is declared in.
    pub(crate) module: ModuleId,
    /// Current lexical scope.
    pub(crate) scope: ScopeId,
    /// Whether the current context is `async` (function or block).
    pub(crate) is_async: bool,
    /// Current `unsafe` block nesting depth.
    pub(crate) unsafe_depth: usize,
    /// Current statement index (borrow/liveness records).
    pub(crate) stmt: u32,
    /// Current loop nesting.
    pub(crate) loop_depth: usize,
    /// Stack of loop entry states.
    pub(crate) loop_stack: Vec<LoopFrame>,
    /// Resolved return type of the function.
    pub(crate) ret_ty: Option<TyId>,
    /// Declared mutable bindings (for E0403).
    pub(crate) mutable: BTreeMap<SymbolId, bool>,
    /// Whether the current statement path has diverged.
    pub(crate) diverged: bool,
    /// Whether a W0101 was already emitted for the current block.
    pub(crate) unreachable_emitted: bool,
    /// Symbols declared by the current closure frames (capture analysis).
    pub(crate) closure_frames: Vec<BTreeSet<SymbolId>>,
    /// Outer symbols captured by the current closure frames — kept
    /// separate from `closure_frames`, which also marks symbols *declared*
    /// inside the closure so their uses are not treated as captures.
    pub(crate) capture_frames: Vec<BTreeSet<SymbolId>>,
    /// Integer literal observations for range checks: (type, span, value).
    pub(crate) int_literals: Vec<(TyId, Span, Result<i128, u128>)>,
    /// Unsuffixed float literal inference variables to default to `F64`.
    pub(crate) float_literals: Vec<TyId>,
    /// Local declaration spans for E0202 attribution.
    pub(crate) declared_at: BTreeMap<SymbolId, Span>,
    /// Whether this function's return type was inferred (Compact).
    pub(crate) inferred_return: bool,
    /// Flow-sensitive moved places.
    pub(crate) moved: Vec<Place>,
    /// Parameter-rooted return-borrow origins: (root, span).
    pub(crate) ret_origins: Vec<(SymbolId, Span)>,
    /// Deduplicated emissions: (code, start, end).
    pub(crate) emitted: BTreeSet<(String, u32, u32)>,
    /// Per-function analysis output.
    pub(crate) analysis: FnAnalysis,
    /// Pending handler-shape check (rule H): `(event span, event type)`.
    /// Set immediately before checking the handler closure argument; taken
    /// by the outermost `check_closure` so nested closures are unaffected.
    pub(crate) pending_handler_check: Option<(Span, TyId)>,
    /// Whether the current position is inside a component's render context
    /// (member lets, state inits, view/property expressions — `E1016`).
    pub(crate) render_ctx: bool,
    /// Whether the current function/closure lexically belongs to a
    /// component (enables `ui::spawn` in hooks/handler bodies, `E0602`
    /// otherwise outside a task scope).
    pub(crate) component_context: bool,
    /// Span + name of the component whose body is being checked (`E1015`).
    pub(crate) current_component: Option<(Span, String)>,
    /// Nesting depth of unkeyed `for` loops in the current view (`W1001`).
    pub(crate) unkeyed_for_depth: u32,
    /// Nesting depth of view `for` bodies (`E1016`: `break`/`continue`
    /// are rejected inside them — the body is node construction, not a
    /// statement loop).
    pub(crate) view_for_depth: u32,
}

/// Checks every collected function body in deterministic order.
pub(crate) fn check_bodies(analyzer: &mut Analyzer<'_>) {
    // Concrete where-clause subjects must be satisfied (E0210).
    let pending = analyzer.pending_where_bounds.clone();
    for bound in pending {
        if let Ty::Param(_) = analyzer.model.types.deep_resolved(bound.subject) {
            continue;
        }
        if !crate::ownership::trait_satisfied(analyzer, bound.trait_def, bound.subject) {
            let name = analyzer
                .model
                .traits
                .get(&bound.trait_def)
                .map(|t| t.name.clone())
                .unwrap_or_else(|| "trait".to_string());
            let ty = analyzer.model.types.display(bound.subject);
            analyzer.emit(
                codes::E0210,
                nexa_diag::Stage::Type,
                bound.span,
                format!("`{ty}` does not implement required trait `{name}`"),
                vec![],
                vec![],
            );
        }
    }

    let order = analyzer.model.module_order.clone();
    let mut by_module: BTreeMap<ModuleId, Vec<SymbolId>> = BTreeMap::new();
    for &symbol in analyzer.fns.keys() {
        let module = analyzer.fns[&symbol].module;
        by_module.entry(module).or_default().push(symbol);
    }
    for module in order {
        if let Some(symbols) = by_module.remove(&module) {
            for symbol in symbols {
                check_function(analyzer, symbol);
            }
        }
    }
    // Defensive: any module not present in the order (should not happen).
    for (_, symbols) in by_module {
        for symbol in symbols {
            check_function(analyzer, symbol);
        }
    }
}

fn check_function(analyzer: &mut Analyzer<'_>, symbol: SymbolId) {
    {
        let entry = &analyzer.fns[&symbol];
        if entry.checked || entry.in_progress || entry.body.is_none() {
            if let Some(entry) = analyzer.fns.get_mut(&symbol) {
                entry.checked = true;
            }
            return;
        }
    }
    if let Some(entry) = analyzer.fns.get_mut(&symbol) {
        entry.in_progress = true;
    }

    let entry = analyzer.fns[&symbol].clone();
    let body = entry.body.clone().expect("checked above");
    let fn_generics = entry.generics.clone();
    let ret_ty = entry.ret;

    let sig_clone = analyzer
        .model
        .signatures
        .get(&symbol)
        .cloned()
        .unwrap_or_default();
    let mut checker = FnChecker::new(analyzer, symbol);
    checker.bind_params(&entry);
    checker.analysis.sig = sig_clone;

    // Compact return inference: start from a fresh variable.
    let mut inferred_ret = false;
    let effective_ret = match ret_ty {
        Some(ty) => ty,
        None => {
            inferred_ret = true;
            let fresh = checker.analyzer.model.types.fresh_infer();
            checker.ret_ty = Some(fresh);
            fresh
        }
    };
    checker.inferred_return = inferred_ret;
    checker.ret_ty = Some(effective_ret);

    let (body_ty, diverged, tail) = match &body {
        FunctionBody::Block(block) => checker.check_block(block, Some(effective_ret)),
        FunctionBody::Expression(expr) => {
            let ty = checker.check_expr(expr, Some(effective_ret));
            (ty, checker.diverged, Some(expr.clone()))
        }
    };
    let _ = diverged;

    // Return-borrow origin for the tail expression.
    if let Some(tail_expr) = &tail {
        if !checker.diverged_flag() {
            checker.check_return_origin(tail_expr, effective_ret, tail_expr.span);
        }
    }

    if inferred_ret {
        let defaulted = checker.default_ty(body_ty, entry.span);
        checker.ret_ty = Some(defaulted);
        if let Some(slot) = checker.analyzer.fns.get_mut(&symbol) {
            slot.ret = Some(defaulted);
        }
        if let Some(sig) = checker.analyzer.model.signatures.get_mut(&symbol) {
            sig.ret = Some(defaulted);
        }
        checker.analysis.sig.ret = Some(defaulted);
        checker.analyzer.model.inferred_returns.push(symbol);
    }

    // Resolve generic-parameter defaults and E0202 boundaries.
    checker.finalize_types();
    // MVP ownership post-pass: borrow conflicts, awaits, unused results.
    checker.ownership_post_pass();

    let analysis = std::mem::take(&mut checker.analysis);
    checker.analyzer.model.functions.insert(symbol, analysis);
    drop(checker);

    if let Some(entry) = analyzer.fns.get_mut(&symbol) {
        entry.checked = true;
        entry.in_progress = false;
    }
    let _ = fn_generics;
}

impl<'a, 'b> FnChecker<'a, 'b> {
    pub(crate) fn new(analyzer: &'b mut Analyzer<'a>, symbol: SymbolId) -> Self {
        let (module, scope, ret_ty, is_async) = {
            let entry = &analyzer.fns[&symbol];
            (entry.module, entry.scope, entry.ret, entry.is_async)
        };
        // Component bodies are render contexts; their closures/hooks are not.
        let is_component = analyzer.model.components.contains_key(&symbol);
        Self {
            analyzer,
            fn_symbol: symbol,
            module,
            scope,
            is_async,
            pending_handler_check: None,
            render_ctx: is_component,
            component_context: is_component,
            current_component: None,
            unkeyed_for_depth: 0,
            view_for_depth: 0,
            unsafe_depth: 0,
            stmt: 0,
            loop_depth: 0,
            loop_stack: Vec::new(),
            ret_ty,
            mutable: BTreeMap::new(),
            diverged: false,
            unreachable_emitted: false,
            closure_frames: Vec::new(),
            capture_frames: Vec::new(),
            int_literals: Vec::new(),
            float_literals: Vec::new(),
            declared_at: BTreeMap::new(),
            inferred_return: false,
            moved: Vec::new(),
            ret_origins: Vec::new(),
            emitted: BTreeSet::new(),
            analysis: FnAnalysis {
                sig: crate::model::FnSig::default(),
                ..FnAnalysis::default()
            },
        }
    }

    /// Emits a diagnostic once per (code, span).
    pub(crate) fn emit(
        &mut self,
        code: &str,
        stage: nexa_diag::Stage,
        span: Span,
        message: impl Into<String>,
        labels: Vec<(Span, String)>,
        notes: Vec<String>,
    ) {
        if !self
            .emitted
            .insert((code.to_string(), span.start.0, span.end.0))
        {
            return;
        }
        self.analyzer
            .emit(code, stage, span, message, labels, notes);
    }

    /// Emits a warning once per (code, span).
    pub(crate) fn emit_warning(
        &mut self,
        code: &str,
        stage: nexa_diag::Stage,
        span: Span,
        message: impl Into<String>,
        notes: Vec<String>,
    ) {
        if !self
            .emitted
            .insert((code.to_string(), span.start.0, span.end.0))
        {
            return;
        }
        self.analyzer
            .emit_warning(code, stage, span, message, notes);
    }

    fn record_expr(&mut self, expr: &Expr, ty: TyId) {
        let key = (expr.span.file, expr.id);
        self.analyzer.model.expr_types.insert(key, ty);
    }

    fn record_res(&mut self, expr: &Expr, res: Res) {
        let key = (expr.span.file, expr.id);
        self.analyzer.model.resolutions.insert(key, res);
    }

    fn record_call(&mut self, expr: &Expr, target: CallTarget) {
        let key = (expr.span.file, expr.id);
        self.analyzer.model.call_resolutions.insert(key, target);
    }

    fn record_pattern_binding(&mut self, pattern: &Pattern, symbol: SymbolId) {
        let key = (pattern.span.file, pattern.span.start.0, pattern.span.end.0);
        self.analyzer.model.pattern_bindings.insert(key, symbol);
    }

    fn record_pattern_field_binding(&mut self, pattern: &Pattern, field: &str, symbol: SymbolId) {
        let key = (
            pattern.span.file,
            pattern.span.start.0,
            pattern.span.end.0,
            field.to_string(),
        );
        self.analyzer
            .model
            .pattern_field_bindings
            .insert(key, symbol);
    }

    fn record_pattern_res(&mut self, pattern: &Pattern, def: DefId, variant: Option<usize>) {
        let key = (pattern.span.file, pattern.span.start.0, pattern.span.end.0);
        self.analyzer
            .model
            .pattern_resolutions
            .insert(key, (def, variant));
    }

    pub(crate) fn record_access(&mut self, place: Place, kind: AccessKind, span: Span) {
        let stmt = self.stmt;
        let function = self.fn_symbol;
        self.analysis.accesses.push(AccessRecord {
            function,
            span,
            place,
            kind,
            stmt,
        });
    }

    fn record_move(&mut self, place: Place, span: Span) {
        let function = self.fn_symbol;
        self.analysis.moves.push(MoveRecord {
            function,
            span,
            place: place.clone(),
        });
        self.record_access(place.clone(), AccessKind::Move, span);
        self.mark_moved(place);
    }

    fn record_borrow(&mut self, place: Place, mutable: bool, holder: Option<SymbolId>) {
        let stmt = self.stmt;
        let function = self.fn_symbol;
        let span = self.current_span_hint();
        // Borrow creation is itself an access: an exclusive borrow taken
        // while a shared view of the same place is live conflicts (E0402).
        self.record_access(
            place.clone(),
            if mutable {
                AccessKind::BorrowMut
            } else {
                AccessKind::BorrowShared
            },
            span,
        );
        self.analysis.borrows.push(BorrowRecord {
            function,
            span,
            place,
            mutable,
            holder,
            stmt,
        });
    }

    /// Span of the statement currently being checked (best effort).
    pub(crate) fn current_span_hint(&self) -> Span {
        self.analysis
            .accesses
            .last()
            .map(|a| a.span)
            .unwrap_or_default()
    }

    // -- flow-sensitive move state -----------------------------------------

    /// Snapshot of the current moved set.
    pub(crate) fn moved_state(&self) -> Vec<Place> {
        self.moved.clone()
    }

    /// Restores a previously snapshotted moved set.
    pub(crate) fn set_moved_state(&mut self, state: Vec<Place>) {
        self.moved = state;
    }

    fn mark_moved(&mut self, place: Place) {
        // Drop records subsumed by (or containing) this move.
        self.moved
            .retain(|existing| !(is_prefix(existing, &place) || is_prefix(&place, existing)));
        self.moved.push(place);
        self.moved.sort();
        self.moved.dedup();
    }

    fn clear_moved(&mut self, place: &Place) {
        // Re-initialization: the place and everything inside it is valid again.
        self.moved
            .retain(|existing| !(is_prefix(place, existing) || is_prefix(existing, place)));
    }

    /// Returns the moved prefix blocking a use of `place`, if any.
    pub(crate) fn moved_blocker(&self, place: &Place) -> Option<Place> {
        self.moved
            .iter()
            .find(|moved| is_prefix(moved, place) || (is_prefix(place, moved) && **moved != *place))
            .cloned()
    }

    fn diverged_flag(&self) -> bool {
        self.diverged
    }

    // -- parameters ----------------------------------------------------------

    fn bind_params(&mut self, entry: &FnEntry) {
        let scope = entry.scope;
        for (index, param) in entry.params.iter().enumerate() {
            let ty = entry
                .sig
                .params
                .get(index)
                .map(|p| p.ty)
                .unwrap_or_else(|| self.analyzer.model.types.fresh_infer());
            self.bind_pattern_types(&param.pattern, ty, scope, true);
        }
    }

    /// Assigns types to already-declared parameter bindings.
    fn bind_pattern_types(&mut self, pattern: &Pattern, ty: TyId, scope: ScopeId, is_param: bool) {
        match &pattern.kind {
            PatternKind::Wildcard | PatternKind::Error | PatternKind::Literal(_) => {}
            PatternKind::Binding { name, mutable } => {
                if let Some(symbol) = self.analyzer.model.symbols.lookup_scope(scope, name) {
                    self.analysis.local_types.insert(symbol, ty);
                    self.analysis.mutable.insert(symbol, *mutable);
                    self.mutable.insert(symbol, *mutable);
                    self.record_pattern_type(pattern, ty);
                    self.record_pattern_binding(pattern, symbol);
                }
            }
            PatternKind::Tuple(patterns) => {
                // `()` is `Ty::Unit`, not a zero-element tuple: `Ok(())` and
                // `match value { () => … }` must type-check against unit.
                if patterns.is_empty()
                    && matches!(self.analyzer.model.types.deep_resolved(ty), Ty::Unit)
                {
                    return;
                }
                let elems = match self.analyzer.model.types.deep_resolved(ty) {
                    Ty::Tuple(elems) => Some(elems),
                    Ty::Infer(_) => {
                        // Infer a tuple from the pattern shape.
                        let fresh: Vec<TyId> = patterns
                            .iter()
                            .map(|_| self.analyzer.model.types.fresh_infer())
                            .collect();
                        let tuple = self.analyzer.model.types.intern(Ty::Tuple(fresh.clone()));
                        self.unify(tuple, ty, pattern.span, "pattern");
                        Some(fresh)
                    }
                    _ => None,
                };
                match elems {
                    Some(elems) if elems.len() == patterns.len() => {
                        for (sub, elem) in patterns.iter().zip(elems) {
                            self.bind_pattern_types(sub, elem, scope, is_param);
                        }
                    }
                    _ => {
                        self.emit(
                            codes::E0201,
                            nexa_diag::Stage::Type,
                            pattern.span,
                            format!(
                                "pattern does not match tuple type `{}`",
                                self.analyzer.model.types.display(ty)
                            ),
                            vec![],
                            vec![],
                        );
                    }
                }
            }
            PatternKind::Struct { path, fields } => {
                let resolved = self.resolve_pattern_path_type(path);
                match resolved {
                    Some((def, args)) => {
                        self.record_pattern_res(pattern, def, None);
                        let info = self.analyzer.model.defs.get(&def).cloned();
                        if let Some(info) = info {
                            let map = param_map(&self.analyzer.model, &info.generics, &args);
                            for field in fields {
                                let field_info = info.field(&field.name).cloned();
                                match field_info {
                                    Some(fi) => {
                                        let fty = self.analyzer.model.types.subst(fi.ty, &map);
                                        if let Some(sub) = &field.pattern {
                                            self.bind_pattern_types(sub, fty, scope, is_param);
                                        } else {
                                            // Shorthand binds the same name.
                                            if let Some(symbol) = self
                                                .analyzer
                                                .model
                                                .symbols
                                                .lookup_scope(scope, &field.name)
                                            {
                                                self.analysis.local_types.insert(symbol, fty);
                                                self.record_pattern_type(pattern, fty);
                                                self.record_pattern_field_binding(
                                                    pattern,
                                                    &field.name,
                                                    symbol,
                                                );
                                            }
                                        }
                                    }
                                    None => {
                                        self.emit(
                                            codes::E0212,
                                            nexa_diag::Stage::Type,
                                            pattern.span,
                                            format!(
                                                "struct `{}` has no field `{}`",
                                                info.name, field.name
                                            ),
                                            vec![],
                                            vec![],
                                        );
                                    }
                                }
                            }
                        }
                    }
                    None => {
                        self.emit(
                            codes::E0101,
                            nexa_diag::Stage::Resolve,
                            path.span,
                            format!("unknown type `{}`", path.display_name()),
                            vec![],
                            vec![],
                        );
                    }
                }
            }
            PatternKind::Path { path, payload } => {
                // Variant destructure in a parameter position (rare): check
                // payload types against the enum payload.
                let res = self.resolve_path_res(path, false);
                if let Some((def, index)) = variant_of_res(&res) {
                    self.record_pattern_res(pattern, def, Some(index));
                    let variant = self.variant_of(def, index, path.span).map(|(_, v)| v);
                    if let Some(variant) = variant {
                        if variant.tuple.len() != payload.len() {
                            self.emit(
                                codes::E0201,
                                nexa_diag::Stage::Type,
                                pattern.span,
                                format!(
                                    "variant `{}` takes {} argument(s), pattern has {}",
                                    variant.name,
                                    variant.tuple.len(),
                                    payload.len()
                                ),
                                vec![],
                                vec![],
                            );
                        } else {
                            for (sub, pty) in payload.iter().zip(variant.tuple.clone()) {
                                self.bind_pattern_types(sub, pty, scope, is_param);
                            }
                        }
                    }
                }
            }
            PatternKind::Or(alternatives) => {
                if let Some(first) = alternatives.first() {
                    self.bind_pattern_types(first, ty, scope, is_param);
                }
            }
        }
    }

    fn record_pattern_type(&mut self, pattern: &Pattern, ty: TyId) {
        let key = (pattern.span.file, pattern.span.start.0, pattern.span.end.0);
        self.analyzer.model.pattern_types.insert(key, ty);
    }

    // -- blocks and statements ----------------------------------------------

    /// Checks a block, returning its value type, divergence, and tail expr.
    pub(crate) fn check_block(
        &mut self,
        block: &Block,
        expected: Option<TyId>,
    ) -> (TyId, bool, Option<Expr>) {
        let saved_scope = self.scope;
        let saved_diverged = self.diverged;
        self.scope = self
            .analyzer
            .model
            .symbols
            .new_scope(Some(saved_scope), ScopeKind::Block);
        self.diverged = false;
        self.unreachable_emitted = false;

        for stmt in &block.statements {
            let was_diverged = self.diverged;
            if was_diverged && !self.unreachable_emitted {
                self.unreachable_emitted = true;
                self.emit_warning(
                    codes::W0101,
                    nexa_diag::Stage::Type,
                    stmt.span,
                    "unreachable statement",
                    vec!["the preceding expression diverges".to_string()],
                );
            }
            self.stmt += 1;
            self.check_stmt(stmt);
            // Divergence only persists within the block when the statement
            // itself diverged; a new statement resets the flag unless the
            // previous statement diverged (kept: code after `return` stays
            // unreachable). Reset happens at block entry.
        }

        let tail_ty = if let Some(tail) = &block.tail {
            if self.diverged && !self.unreachable_emitted {
                self.unreachable_emitted = true;
                self.emit_warning(
                    codes::W0101,
                    nexa_diag::Stage::Type,
                    tail.span,
                    "unreachable expression",
                    vec!["the preceding statement diverges".to_string()],
                );
            }
            self.stmt += 1;
            let ty = self.check_expr(tail, expected);
            Some(ty)
        } else {
            None
        };

        let diverged = self.diverged;
        let unit = self.analyzer.model.types.intern(Ty::Unit);
        let ty = tail_ty.unwrap_or(unit);

        self.scope = saved_scope;
        self.diverged = saved_diverged || diverged;
        // A block that diverged yields Never for outer unreachable analysis.
        let ty = if diverged && tail_ty.is_none() {
            self.analyzer.model.types.intern(Ty::Never)
        } else {
            ty
        };
        (ty, diverged, block.tail.as_ref().map(|e| (**e).clone()))
    }

    fn check_stmt(&mut self, stmt: &Stmt) {
        match &stmt.kind {
            StmtKind::Error => {}
            StmtKind::Let {
                mutable,
                pattern,
                ty,
                initializer,
            } => {
                let expected = ty.as_ref().map(|t| {
                    let module = self.module;
                    let unit = 0;
                    self.resolve_type_in(t, module, self.scope, unit)
                });
                let init_ty = self.check_expr(initializer, expected);
                let bound_ty = match expected {
                    Some(exp) => {
                        self.unify(exp, init_ty, initializer.span, "binding");
                        exp
                    }
                    None => init_ty,
                };
                let scope = self.scope;
                self.declare_pattern(pattern, bound_ty, scope, *mutable, false);
                // Flow: the initializer may move a place into the binding.
                if let Some(origin) = self.expr_origin(initializer) {
                    if self.analyzer.model.types.is_view(bound_ty) {
                        // View binding: record a borrow rooted at origin so it
                        // stays live while the view binding is used.
                        if let PatternKind::Binding { name, mutable: m } = &pattern.kind {
                            if let Some(symbol) =
                                self.analyzer.model.symbols.lookup_scope(scope, name)
                            {
                                self.record_borrow(origin.clone(), false, Some(symbol));
                                self.analysis.view_origins.insert(symbol, origin);
                                let _ = m;
                            }
                        }
                    }
                }
            }
            StmtKind::Const(const_decl) => {
                let expected = const_decl.ty.as_ref().map(|t| {
                    let module = self.module;
                    self.resolve_type_in(t, module, self.scope, 0)
                });
                let value_ty = match &const_decl.value {
                    Some(value) => {
                        let ty = self.check_expr(value, expected);
                        if let Some(exp) = expected {
                            self.unify(exp, ty, value.span, "const");
                        }
                        ty
                    }
                    None => expected.unwrap_or_else(|| self.analyzer.model.types.fresh_infer()),
                };
                // Local const symbol.
                let symbol = SymbolId(self.analyzer.model.symbols.symbols().len() as u32);
                let span = const_decl
                    .value
                    .as_ref()
                    .map(|v| v.span)
                    .unwrap_or(stmt.span);
                let scope = self.scope;
                let decl = crate::symbols::Symbol {
                    id: symbol,
                    name: const_decl.name.clone(),
                    kind: SymbolKind::Const,
                    module: self.module,
                    visibility: Visibility::Private,
                    span,
                    node: None,
                };
                match self.analyzer.model.symbols.declare_binding(scope, decl) {
                    Some(symbol) => {
                        self.analysis.local_types.insert(symbol, value_ty);
                        self.declared_at.insert(symbol, span);
                        if let Some(value) = &const_decl.value {
                            let module = self.module;
                            if let Some(folded) = self.analyzer.fold_const(value, module, 0) {
                                self.analyzer
                                    .model
                                    .local_const_values
                                    .insert(symbol, folded);
                            }
                        }
                    }
                    None => {
                        self.emit(
                            codes::E0102,
                            nexa_diag::Stage::Resolve,
                            span,
                            format!("duplicate binding `{}`", const_decl.name),
                            vec![],
                            vec![],
                        );
                    }
                }
            }
            StmtKind::Defer(expr) => {
                let ty = self.check_expr(expr, None);
                self.warn_must_use(ty, expr.span);
            }
            StmtKind::Expr { expr, .. } => {
                let ty = self.check_expr(expr, None);
                // Statement-position Results that are not the function tail
                // are warnings (W0201); the tail is checked separately.
                self.warn_must_use(ty, expr.span);
                if self.analyzer.model.types.deep_resolved(ty) == Ty::Never {
                    self.diverged = true;
                }
            }
        }
    }

    fn warn_must_use(&mut self, ty: TyId, span: Span) {
        let is_result = matches!(
            self.analyzer.model.types.deep_resolved(ty),
            Ty::Enum(def, _) if def == crate::builtins::DEF_RESULT
        );
        if is_result {
            self.emit_warning(
                codes::W0201,
                nexa_diag::Stage::Type,
                span,
                "unused `Result` that must be used or explicitly discarded",
                vec!["bind it with `let _ = ...` to discard intentionally".to_string()],
            );
        }
    }

    fn declare_pattern(
        &mut self,
        pattern: &Pattern,
        ty: TyId,
        scope: ScopeId,
        mutable: bool,
        is_param: bool,
    ) {
        self.declare_pattern_with_mode(pattern, ty, scope, mutable, is_param, None, None);
    }

    /// Declares a pattern while retaining a borrowed match scrutinee's mode
    /// and origin. The borrowed mode applies only to non-Copy bindings; pattern
    /// constructors continue to be checked against their owned field types.
    fn declare_pattern_with_mode(
        &mut self,
        pattern: &Pattern,
        ty: TyId,
        scope: ScopeId,
        mutable: bool,
        is_param: bool,
        borrow_mode: Option<RefMode>,
        origin: Option<Place>,
    ) {
        match &pattern.kind {
            PatternKind::Wildcard | PatternKind::Error => {
                self.record_pattern_type(pattern, ty);
            }
            PatternKind::Binding {
                name,
                mutable: pat_mut,
            } => {
                let binds_borrow = borrow_mode.is_some()
                    && !crate::ownership::is_copy(self.analyzer, ty);
                let binding_ty = if let Some(mode) = borrow_mode.filter(|_| binds_borrow) {
                    self.analyzer
                        .model
                        .types
                        .intern(Ty::Reference(mode, ty))
                } else {
                    ty
                };
                let id = SymbolId(self.analyzer.model.symbols.symbols().len() as u32);
                let symbol = crate::symbols::Symbol {
                    id,
                    name: name.clone(),
                    kind: if is_param {
                        SymbolKind::Param {
                            mutable: *pat_mut || mutable,
                        }
                    } else {
                        SymbolKind::Local {
                            mutable: *pat_mut || mutable,
                        }
                    },
                    module: ModuleId(u32::MAX),
                    visibility: Visibility::Private,
                    span: pattern.span,
                    node: None,
                };
                match self.analyzer.model.symbols.declare_binding(scope, symbol) {
                    Some(symbol) => {
                        self.analysis.local_types.insert(symbol, binding_ty);
                        let is_mut = *pat_mut || mutable;
                        self.analysis.mutable.insert(symbol, is_mut);
                        self.mutable.insert(symbol, is_mut);
                        self.declared_at.insert(symbol, pattern.span);
                        if let Some(frame) = self.closure_frames.last_mut() {
                            frame.insert(symbol);
                        }
                        self.record_pattern_type(pattern, binding_ty);
                        self.record_pattern_binding(pattern, symbol);
                        if binds_borrow
                            && let (Some(mode), Some(origin)) = (borrow_mode, origin.clone())
                        {
                            self.analysis.view_origins.insert(symbol, origin.clone());
                            self.record_borrow(origin, mode == RefMode::Mut, Some(symbol));
                        }
                    }
                    None => {
                        self.emit(
                            codes::E0102,
                            nexa_diag::Stage::Resolve,
                            pattern.span,
                            format!("duplicate binding `{name}` in the same scope"),
                            vec![],
                            vec![],
                        );
                    }
                }
            }
            PatternKind::Literal(literal) => {
                let lit_ty = self.literal_ty(literal, pattern.span);
                self.unify(ty, lit_ty, pattern.span, "pattern");
                self.record_pattern_type(pattern, ty);
            }
            PatternKind::Tuple(patterns) => {
                // `()` is `Ty::Unit`, not a zero-element tuple: `Ok(())` and
                // `match value { () => … }` must type-check against unit.
                if patterns.is_empty()
                    && matches!(self.analyzer.model.types.deep_resolved(ty), Ty::Unit)
                {
                    return;
                }
                let elems = match self.analyzer.model.types.deep_resolved(ty) {
                    Ty::Tuple(elems) => Some(elems),
                    Ty::Infer(_) => {
                        let fresh: Vec<TyId> = patterns
                            .iter()
                            .map(|_| self.analyzer.model.types.fresh_infer())
                            .collect();
                        let tuple = self.analyzer.model.types.intern(Ty::Tuple(fresh.clone()));
                        self.unify(tuple, ty, pattern.span, "pattern");
                        Some(fresh)
                    }
                    _ => None,
                };
                match elems {
                    Some(elems) if elems.len() == patterns.len() => {
                        for (index, (sub, elem)) in patterns.iter().zip(elems).enumerate() {
                            let child_origin = origin.clone().map(|mut place| {
                                place.fields.push(format!("tuple.{index}"));
                                place
                            });
                            self.declare_pattern_with_mode(
                                sub,
                                elem,
                                scope,
                                mutable,
                                is_param,
                                borrow_mode,
                                child_origin,
                            );
                        }
                    }
                    _ => {
                        let shown = self.analyzer.model.types.display(ty);
                        self.emit(
                            codes::E0201,
                            nexa_diag::Stage::Type,
                            pattern.span,
                            format!("pattern does not match type `{shown}`"),
                            vec![],
                            vec![],
                        );
                    }
                }
                self.record_pattern_type(pattern, ty);
            }
            PatternKind::Struct { path, fields } => {
                self.record_pattern_type(pattern, ty);
                let Some((def, args)) = self.pattern_struct_target(path, ty) else {
                    return;
                };
                self.record_pattern_res(pattern, def, None);
                let Some(info) = self.analyzer.model.defs.get(&def).cloned() else {
                    return;
                };
                let map = param_map(&self.analyzer.model, &info.generics, &args);
                for field in fields.iter() {
                    let Some(field_info) = info.field(&field.name).cloned() else {
                        self.emit(
                            codes::E0212,
                            nexa_diag::Stage::Type,
                            pattern.span,
                            format!("struct `{}` has no field `{}`", info.name, field.name),
                            vec![],
                            vec![],
                        );
                        continue;
                    };
                    let fty = self.analyzer.model.types.subst(field_info.ty, &map);
                    let child_origin = origin.clone().map(|mut place| {
                        place.fields.push(field.name.clone());
                        place
                    });
                    match &field.pattern {
                        Some(sub) => self.declare_pattern_with_mode(
                            sub,
                            fty,
                            scope,
                            mutable,
                            is_param,
                            borrow_mode,
                            child_origin,
                        ),
                        None => {
                            // Shorthand: bind `field.name`.
                            let id = SymbolId(self.analyzer.model.symbols.symbols().len() as u32);
                            let symbol = crate::symbols::Symbol {
                                id,
                                name: field.name.clone(),
                                kind: SymbolKind::Local { mutable },
                                module: ModuleId(u32::MAX),
                                visibility: Visibility::Private,
                                span: pattern.span,
                                node: None,
                            };
                            if let Some(symbol) =
                                self.analyzer.model.symbols.declare_binding(scope, symbol)
                            {
                                let binds_borrow = borrow_mode.is_some()
                                    && !crate::ownership::is_copy(self.analyzer, fty);
                                let binding_ty = if let Some(mode) =
                                    borrow_mode.filter(|_| binds_borrow)
                                {
                                    self.analyzer
                                        .model
                                        .types
                                        .intern(Ty::Reference(mode, fty))
                                } else {
                                    fty
                                };
                                self.analysis.local_types.insert(symbol, binding_ty);
                                self.analysis.mutable.insert(symbol, mutable);
                                self.declared_at.insert(symbol, pattern.span);
                                if let Some(frame) = self.closure_frames.last_mut() {
                                    frame.insert(symbol);
                                }
                                self.record_pattern_field_binding(pattern, &field.name, symbol);
                                if binds_borrow
                                    && let (Some(mode), Some(origin)) =
                                        (borrow_mode, child_origin.clone())
                                {
                                    self.analysis.view_origins.insert(symbol, origin.clone());
                                    self.record_borrow(origin, mode == RefMode::Mut, Some(symbol));
                                }
                            } else {
                                self.emit(
                                    codes::E0102,
                                    nexa_diag::Stage::Resolve,
                                    pattern.span,
                                    format!("duplicate binding `{}`", field.name),
                                    vec![],
                                    vec![],
                                );
                            }
                        }
                    }
                }
            }
            PatternKind::Path { path, payload } => {
                self.record_pattern_type(pattern, ty);
                let res = self.resolve_path_res(path, false);
                let Some((def, index)) = variant_of_res(&res) else {
                    self.emit(
                        codes::E0101,
                        nexa_diag::Stage::Resolve,
                        path.span,
                        format!("unknown variant `{}`", path.display_name()),
                        vec![],
                        vec![],
                    );
                    return;
                };
                self.record_pattern_res(pattern, def, Some(index));
                // Unify scrutinee enum with this enum first.
                let enum_args: Vec<TyId> = self
                    .analyzer
                    .model
                    .defs
                    .get(&def)
                    .map(|d| {
                        d.generics
                            .iter()
                            .map(|_| self.analyzer.model.types.fresh_infer())
                            .collect()
                    })
                    .unwrap_or_default();
                let enum_ty = if matches!(
                    self.analyzer.model.defs.get(&def).map(|d| d.kind),
                    Some(crate::model::NominalKind::Enum)
                ) {
                    self.analyzer
                        .model
                        .types
                        .intern(Ty::Enum(def, enum_args.clone()))
                } else {
                    self.analyzer
                        .model
                        .types
                        .intern(Ty::Struct(def, enum_args.clone()))
                };
                self.unify(ty, enum_ty, path.span, "pattern");
                let Some((args, variant)) = self.variant_of(def, index, path.span) else {
                    return;
                };
                let _ = args;
                let variant_name = variant.name.clone();
                if variant.tuple.len() != payload.len() {
                    self.emit(
                        codes::E0201,
                        nexa_diag::Stage::Type,
                        pattern.span,
                        format!(
                            "variant `{}` takes {} argument(s), pattern has {}",
                            variant.name,
                            variant.tuple.len(),
                            payload.len()
                        ),
                        vec![],
                        vec![],
                    );
                } else {
                    let map = param_map_defs(&self.analyzer.model, def, &enum_args);
                    for (index, (sub, pty)) in payload
                        .iter()
                        .zip(variant.tuple.clone())
                        .enumerate()
                    {
                        let pty = self.analyzer.model.types.subst(pty, &map);
                        let child_origin = origin.clone().map(|mut place| {
                            place.fields.push(format!("{variant_name}.{index}"));
                            place
                        });
                        self.declare_pattern_with_mode(
                            sub,
                            pty,
                            scope,
                            mutable,
                            is_param,
                            borrow_mode,
                            child_origin,
                        );
                    }
                }
            }
            PatternKind::Or(alternatives) => {
                // Declare bindings from the first alternative; check the rest
                // for type compatibility without re-declaring.
                if let Some(first) = alternatives.first() {
                    self.declare_pattern_with_mode(
                        first,
                        ty,
                        scope,
                        mutable,
                        is_param,
                        borrow_mode,
                        origin,
                    );
                }
                for alt in alternatives.iter().skip(1) {
                    self.check_pattern_refutable(alt, ty);
                }
            }
        }
    }

    /// Type-checks a pattern without declaring bindings (or-pattern tails).
    fn check_pattern_refutable(&mut self, pattern: &Pattern, ty: TyId) {
        match &pattern.kind {
            PatternKind::Literal(literal) => {
                let lit_ty = self.literal_ty(literal, pattern.span);
                self.unify(ty, lit_ty, pattern.span, "pattern");
            }
            PatternKind::Tuple(patterns) => {
                if let Ty::Tuple(elems) = self.analyzer.model.types.deep_resolved(ty) {
                    for (sub, elem) in patterns.iter().zip(elems) {
                        self.check_pattern_refutable(sub, elem);
                    }
                }
            }
            PatternKind::Path { path, payload } => {
                let res = self.resolve_path_res(path, false);
                if let Some((def, index)) = variant_of_res(&res) {
                    self.record_pattern_res(pattern, def, Some(index));
                }
                let _ = payload;
                // Variant payloads already constrained by unification above.
            }
            PatternKind::Or(alternatives) => {
                for alt in alternatives {
                    self.check_pattern_refutable(alt, ty);
                }
            }
            _ => {}
        }
    }

    fn pattern_struct_target(
        &mut self,
        path: &nexa_ast::Path,
        ty: TyId,
    ) -> Option<(DefId, Vec<TyId>)> {
        // Prefer the path; fall back to the scrutinee type when the path is
        // a bare type name (`Point { .. }`).
        let ty_name = self.analyzer.model.types.deep_resolved(ty);
        let resolved = self.resolve_pattern_path_type(path);
        match resolved {
            Some(found) => Some(found),
            None => match ty_name {
                Ty::Struct(def, args) => Some((def, args)),
                Ty::Infer(_) => None,
                _ => None,
            },
        }
    }

    /// Resolves a pattern path written as a type (`Point`).
    fn resolve_pattern_path_type(&mut self, path: &nexa_ast::Path) -> Option<(DefId, Vec<TyId>)> {
        let ty = self.analyzer.resolve_type(
            &nexa_ast::Type {
                span: path.span,
                kind: TypeKind::Path(path.clone()),
            },
            self.module,
            &crate::resolve::GenericScope::default(),
            0,
        );
        match self.analyzer.model.types.deep_resolved(ty) {
            Ty::Struct(def, args) | Ty::Enum(def, args) => Some((def, args)),
            _ => None,
        }
    }

    fn variant_of(
        &mut self,
        def: DefId,
        index: usize,
        span: Span,
    ) -> Option<(Vec<TyId>, VariantInfo)> {
        if let Some(info) = self.analyzer.model.defs.get(&def) {
            if let Some(variant) = info.variants.get(index).cloned() {
                let generics = info.generics.clone();
                let args: Vec<TyId> = generics
                    .iter()
                    .map(|_| self.analyzer.model.types.fresh_infer())
                    .collect();
                return Some((args, variant));
            }
            let _ = span;
            None
        } else {
            None
        }
    }

    // -- expressions ---------------------------------------------------------

    /// Checks an expression against an optional expected type.
    pub(crate) fn check_expr(&mut self, expr: &Expr, expected: Option<TyId>) -> TyId {
        match &expr.kind {
            ExprKind::Error => {
                let ty = self.analyzer.model.types.fresh_infer();
                self.record_expr(expr, ty);
                ty
            }
            ExprKind::Literal(literal) => {
                let ty = self.literal_ty(literal, expr.span);
                self.finish(expr, ty, expected)
            }
            ExprKind::Path(path) => {
                let res = self.resolve_path_res(path, true);
                self.record_res(expr, res.clone());
                let ty = self.path_expr_ty(&res, path, expr);
                self.finish(expr, ty, expected)
            }
            ExprKind::Tuple(elems) => {
                let expected_elems =
                    match expected.map(|e| self.analyzer.model.types.deep_resolved(e)) {
                        Some(Ty::Tuple(ex)) if ex.len() == elems.len() => Some(ex),
                        _ => None,
                    };
                let mut out = Vec::with_capacity(elems.len());
                for (i, elem) in elems.iter().enumerate() {
                    let exp = expected_elems.as_ref().and_then(|e| e.get(i).copied());
                    let ty = self.check_expr(elem, exp);
                    out.push(ty);
                }
                let ty = if out.is_empty() {
                    self.analyzer.model.types.intern(Ty::Unit)
                } else {
                    self.analyzer.model.types.intern(Ty::Tuple(out))
                };
                self.finish(expr, ty, expected)
            }
            ExprKind::Array(elems) => {
                let elem_expected =
                    match expected.map(|e| self.analyzer.model.types.deep_resolved(e)) {
                        Some(Ty::Array(elem, _)) => Some(elem),
                        Some(Ty::Slice(elem)) => Some(elem),
                        _ => None,
                    };
                let mut elem_ty: Option<TyId> = None;
                for elem in elems {
                    let ty = self.check_expr(elem, elem_expected.or(elem_ty));
                    match elem_ty {
                        None => elem_ty = Some(ty),
                        Some(prev) => {
                            self.unify(prev, ty, elem.span, "array element");
                        }
                    }
                }
                let elem_ty = elem_ty.unwrap_or_else(|| self.analyzer.model.types.fresh_infer());
                let ty = self
                    .analyzer
                    .model
                    .types
                    .intern(Ty::Array(elem_ty, elems.len() as u64));
                self.finish(expr, ty, expected)
            }
            ExprKind::Struct { path, fields } => {
                let ty = self.check_struct_literal(expr, path, fields, expected);
                self.finish(expr, ty, expected)
            }
            ExprKind::Call { callee, args } => {
                let ty = self.check_call(expr, callee, args, expected);
                self.finish(expr, ty, expected)
            }
            ExprKind::Index { target, index } => {
                let target_raw = self.check_expr(target, None);
                let target_ty = auto_deref_ty(&mut self.analyzer.model.types, target_raw);
                let index_ty = self.check_expr(index, None);
                let usize_ty = self.analyzer.model.types.intern(Ty::Usize);
                self.unify(usize_ty, index_ty, index.span, "index");
                if let Some(place) = self.expr_place(target, AccessKind::Read) {
                    self.record_access(place, AccessKind::Read, expr.span);
                }
                let elem = match self.analyzer.model.types.deep_resolved(target_ty) {
                    Ty::Array(elem, _) | Ty::Slice(elem) => Some(elem),
                    Ty::Struct(def, args) if def == crate::builtins::DEF_VEC => {
                        args.first().copied()
                    }
                    Ty::Str => Some(self.analyzer.model.types.intern(Ty::U8)),
                    _ => None,
                };
                match elem {
                    Some(elem) => self.finish(expr, elem, expected),
                    None => {
                        let shown = self.analyzer.model.types.display(target_ty);
                        self.emit(
                            codes::E0201,
                            nexa_diag::Stage::Type,
                            expr.span,
                            format!("type `{shown}` cannot be indexed"),
                            vec![],
                            vec![],
                        );
                        let ty = self.analyzer.model.types.fresh_infer();
                        self.finish(expr, ty, expected)
                    }
                }
            }
            ExprKind::Field { target, field } => {
                let target_ty = self.check_expr(target, None);
                match self.field_ty(target_ty, field, expr.span) {
                    Some(ty) => {
                        if let Some(place) = self.expr_place(target, AccessKind::Read) {
                            let mut place = place;
                            place.fields.push(field.clone());
                            self.record_access(place, AccessKind::Read, expr.span);
                        }
                        self.finish(expr, ty, expected)
                    }
                    None => {
                        let ty = self.analyzer.model.types.fresh_infer();
                        self.finish(expr, ty, expected)
                    }
                }
            }
            ExprKind::Await(inner) => self.check_await(expr, inner, expected),
            ExprKind::Try(inner) => self.check_try(expr, inner, expected),
            ExprKind::Cast { expr: inner, ty } => {
                let inner_raw = self.check_expr(inner, None);
                let inner_ty = auto_deref_ty(&mut self.analyzer.model.types, inner_raw);
                let target = {
                    let module = self.module;
                    self.resolve_type_in(ty, module, self.scope, 0)
                };
                let inner_resolved = self.analyzer.model.types.deep_resolved(inner_ty);
                let ok = match inner_resolved {
                    Ty::Infer(_) if self.analyzer.model.types.is_int_infer(inner_ty) => {
                        // Bind the literal to the cast target.
                        self.unify(target, inner_ty, inner.span, "cast");
                        true
                    }
                    _ => {
                        let target_numeric = self.analyzer.model.types.is_numeric(target);
                        let inner_numeric = self.analyzer.model.types.is_numeric(inner_ty)
                            || matches!(inner_resolved, Ty::Infer(_) | Ty::Char);
                        target_numeric && inner_numeric
                    }
                };
                if !ok {
                    self.emit(
                        codes::E0201,
                        nexa_diag::Stage::Type,
                        expr.span,
                        format!(
                            "cannot cast `{}` to `{}`",
                            self.analyzer.model.types.display(inner_ty),
                            self.analyzer.model.types.display(target)
                        ),
                        vec![],
                        vec![],
                    );
                }
                self.finish(expr, target, expected)
            }
            ExprKind::Unary { op, expr: inner } => self.check_unary(expr, *op, inner, expected),
            ExprKind::Binary { op, left, right } => {
                let ty = self.check_binary(expr, *op, left, right);
                self.finish(expr, ty, expected)
            }
            ExprKind::Assign { op, target, value } => {
                self.check_assign(expr, *op, target, value);
                let unit = self.analyzer.model.types.intern(Ty::Unit);
                self.finish(expr, unit, expected)
            }
            ExprKind::Range {
                inclusive,
                start,
                end,
            } => {
                let start_raw = self.check_expr(start, None);
                let start_ty = auto_deref_ty(&mut self.analyzer.model.types, start_raw);
                let end_raw = self.check_expr(end, Some(start_ty));
                let end_ty = auto_deref_ty(&mut self.analyzer.model.types, end_raw);
                self.unify(start_ty, end_ty, end.span, "range");
                let range = self
                    .analyzer
                    .model
                    .types
                    .intern(Ty::Struct(crate::builtins::DEF_RANGE, vec![start_ty]));
                let _ = inclusive;
                self.finish(expr, range, expected)
            }
            ExprKind::Block(block) => {
                let (ty, _, _) = self.check_block(block, expected);
                self.record_expr(expr, ty);
                ty
            }
            ExprKind::If {
                condition,
                then_branch,
                else_branch,
            } => {
                let ty = self.check_if(expr, condition, then_branch, else_branch, expected);
                self.finish(expr, ty, expected)
            }
            ExprKind::Match { scrutinee, arms } => {
                let ty = self.check_match(expr, scrutinee, arms, expected);
                self.finish(expr, ty, expected)
            }
            ExprKind::While { condition, body } => {
                self.check_while(expr, condition, body);
                let unit = self.analyzer.model.types.intern(Ty::Unit);
                self.finish(expr, unit, expected)
            }
            ExprKind::Loop { body } => {
                let ty = self.check_loop(expr, body);
                self.finish(expr, ty, expected)
            }
            ExprKind::For {
                pattern,
                iterator,
                body,
            } => {
                self.check_for(expr, pattern, iterator, body);
                let unit = self.analyzer.model.types.intern(Ty::Unit);
                self.finish(expr, unit, expected)
            }
            ExprKind::Return(inner) => {
                self.check_return(expr, inner.as_deref());
                let never = self.analyzer.model.types.intern(Ty::Never);
                self.record_expr(expr, never);
                self.diverged = true;
                never
            }
            ExprKind::Break(inner) => {
                if self.view_for_depth > 0 {
                    // X-20: a view `for` body is lowered to node
                    // construction, not a statement loop — user control
                    // flow inside it is rejected (E1016).
                    self.emit(
                        codes::E1016,
                        nexa_diag::Stage::Type,
                        expr.span,
                        "`break` is not allowed inside a view `for`",
                        vec![],
                        vec![
                            "the body is lowered to node construction, not a statement loop"
                                .to_string(),
                            "use the iterator adaptors (`filter`, `take`) or a `match`/`if` inside the body"
                                .to_string(),
                        ],
                    );
                    if let Some(value) = inner {
                        self.check_expr(value, None);
                    }
                } else {
                    self.check_break(expr, inner.as_deref());
                }
                let never = self.analyzer.model.types.intern(Ty::Never);
                self.record_expr(expr, never);
                self.diverged = true;
                never
            }
            ExprKind::Continue => {
                if self.view_for_depth > 0 {
                    // X-20 (see `Break` above).
                    self.emit(
                        codes::E1016,
                        nexa_diag::Stage::Type,
                        expr.span,
                        "`continue` is not allowed inside a view `for`",
                        vec![],
                        vec![
                            "the body is lowered to node construction, not a statement loop"
                                .to_string(),
                            "use the iterator adaptors (`filter`, `take`) or a `match`/`if` inside the body"
                                .to_string(),
                        ],
                    );
                } else if self.loop_depth == 0 {
                    self.emit(
                        codes::E0216,
                        nexa_diag::Stage::Type,
                        expr.span,
                        "`continue` outside of a loop",
                        vec![],
                        vec![],
                    );
                }
                let never = self.analyzer.model.types.intern(Ty::Never);
                self.record_expr(expr, never);
                self.diverged = true;
                never
            }
            ExprKind::Closure {
                is_move,
                params,
                body,
            } => {
                let ty = self.check_closure(expr, *is_move, params, body, expected);
                self.finish(expr, ty, expected)
            }
            ExprKind::Async { is_move, block } => {
                let saved_async = self.is_async;
                self.is_async = true;
                let frame = BTreeSet::new();
                self.closure_frames.push(frame);
                self.capture_frames.push(BTreeSet::new());
                let (ty, _, _) = self.check_block(block, None);
                self.closure_frames.pop();
                if let Some(captures) = self.capture_frames.pop() {
                    self.apply_captures(&captures, *is_move, expr.span);
                }
                self.is_async = saved_async;
                let future = self.analyzer.model.types.intern(Ty::Future(ty));
                self.finish(expr, future, expected)
            }
            ExprKind::Unsafe(block) => {
                self.unsafe_depth += 1;
                let (ty, _, _) = self.check_block(block, expected);
                self.unsafe_depth -= 1;
                self.record_expr(expr, ty);
                ty
            }
        }
    }

    /// Whether a generic parameter of the current function is bounded by
    /// `Copy` (reading through a `borrow T` then copies).
    fn type_param_is_copy(&self, ty: TyId) -> bool {
        let form = self.analyzer.model.types.deep_resolved(ty);
        if let Ty::Param(param) = form {
            return self.analysis.sig.bounds.iter().any(|b| {
                matches!(
                    self.analyzer.model.types.deep_resolved(b.subject),
                    Ty::Param(bp) if bp == param
                ) && b.trait_def == crate::builtins::TRAIT_COPY
            });
        }
        false
    }

    fn finish(&mut self, expr: &Expr, ty: TyId, expected: Option<TyId>) -> TyId {
        let Some(exp) = expected else {
            self.record_expr(expr, ty);
            return ty;
        };
        if self.unify_quiet(exp, ty) {
            self.record_expr(expr, exp);
            return exp;
        }
        // Auto-borrow: a place expression may be implicitly borrowed when a
        // view is expected (argument passing, returns, tail expressions).
        if let Some(borrowed) = self.try_auto_borrow(expr, ty, exp) {
            self.record_expr(expr, borrowed);
            return borrowed;
        }
        // Auto-deref copy: a borrowed `Copy` value may be used where the
        // owned value is expected (reading through the borrow copies).
        let derefed = auto_deref_ty(&mut self.analyzer.model.types, ty);
        let copy_ok = derefed != ty
            && (crate::ownership::is_copy(self.analyzer, derefed)
                || self.type_param_is_copy(derefed));
        if copy_ok && self.unify_quiet(exp, derefed) {
            self.record_expr(expr, exp);
            return exp;
        }
        // Report the mismatch (deduplicated by span).
        self.unify(exp, ty, expr.span, "value");
        self.record_expr(expr, ty);
        ty
    }

    /// Attempts to coerce `ty` to an expected view by borrowing `expr`.
    fn try_auto_borrow(&mut self, expr: &Expr, ty: TyId, exp: TyId) -> Option<TyId> {
        let expected_form = self.analyzer.model.types.deep_resolved(exp);
        let (mode, inner) = match &expected_form {
            Ty::Reference(mode, inner) => (*mode, *inner),
            Ty::Str => (RefMode::Borrow, ty), // `str` target: value must already be str
            _ => return None,
        };
        if matches!(expected_form, Ty::Str) {
            return None;
        }
        // `exp` must unify with `borrow inner` where the value is `inner`.
        if self.unify_quiet(inner, ty) {
            // Mutability check for exclusive borrows.
            if mode == RefMode::Mut {
                if let Some(origin) = self.expr_place(expr, AccessKind::BorrowMut) {
                    self.check_mutable_borrow(&origin, expr.span);
                    self.record_borrow(origin.clone(), true, None);
                    self.record_access(origin, AccessKind::BorrowMut, expr.span);
                }
            } else if let Some(origin) = self.expr_place(expr, AccessKind::BorrowShared) {
                self.record_borrow(origin.clone(), false, None);
                self.record_access(origin, AccessKind::BorrowShared, expr.span);
            }
            return Some(exp);
        }
        None
    }

    fn check_mutable_borrow(&mut self, place: &Place, span: Span) {
        // Writing positions require a mutable root binding; a shared view
        // already in place would also conflict, but that is checked by the
        // borrow post-pass.
        let Some(symbol) = self
            .analyzer
            .model
            .symbols
            .symbols()
            .get(place.root.0 as usize)
            .cloned()
        else {
            return;
        };
        match &symbol.kind {
            SymbolKind::Local { mutable } | SymbolKind::Param { mutable } if *mutable => {
                return;
            }
            _ => {}
        }
        // Sig-level param modes (mut/take) allow mutation.
        if let Some(mode) = self.param_mode_of(place.root) {
            if matches!(mode, ParamMode::Mut | ParamMode::Take) {
                return;
            }
        }
        // Mutation through a `mut` reference binding is allowed (the binding
        // itself is immutable but the referent is exclusive).
        if let Some(ty) = self.analysis.local_types.get(&place.root).copied() {
            if matches!(
                self.analyzer.model.types.deep_resolved(ty),
                Ty::Reference(RefMode::Mut, _)
            ) {
                return;
            }
        }
        self.emit(
            codes::E0403,
            nexa_diag::Stage::Borrow,
            span,
            format!(
                "cannot borrow `{}` as mutable, but it is not declared `mut`",
                symbol.name
            ),
            vec![(symbol.span, "binding declared here".to_string())],
            vec![],
        );
    }

    fn param_mode_of(&self, symbol: SymbolId) -> Option<ParamMode> {
        let sig = self.analyzer.model.signatures.get(&self.fn_symbol)?;
        sig.params
            .iter()
            .find(|p| p.symbol == symbol)
            .map(|p| p.mode)
    }

    // -- literals ------------------------------------------------------------

    fn literal_ty(&mut self, literal: &Literal, span: Span) -> TyId {
        match literal {
            Literal::Bool(_) => self.analyzer.model.types.intern(Ty::Bool),
            Literal::Char(_) => self.analyzer.model.types.intern(Ty::Char),
            Literal::String(_) => self.analyzer.model.types.intern(Ty::Str),
            Literal::Bytes(raw) => {
                let len = byte_string_len(raw);
                let u8_ty = self.analyzer.model.types.intern(Ty::U8);
                self.analyzer
                    .model
                    .types
                    .intern(Ty::Array(u8_ty, len as u64))
            }
            Literal::Float(raw) => match crate::types::parse_float_literal(raw) {
                Some((_, Some("f32"))) => self.analyzer.model.types.intern(Ty::F32),
                Some((_, Some("f64"))) => self.analyzer.model.types.intern(Ty::F64),
                Some((_, _)) => {
                    let infer = self.analyzer.model.types.fresh_float_infer();
                    self.float_literals.push(infer);
                    infer
                }
                None => {
                    self.emit(
                        codes::E0001,
                        nexa_diag::Stage::Lex,
                        span,
                        "invalid float literal",
                        vec![],
                        vec![],
                    );
                    self.analyzer.model.types.fresh_float_infer()
                }
            },
            Literal::Int(raw) => {
                let parsed = crate::types::parse_int_literal(raw);
                match &parsed {
                    Some((Ok(value), suffix)) => {
                        let value = *value;
                        match suffix.and_then(crate::types::suffix_ty) {
                            Some(ty) => self.analyzer.model.types.intern(ty),
                            None => {
                                let infer = self.analyzer.model.types.fresh_int_infer();
                                self.int_literals.push((infer, span, Ok(value)));
                                infer
                            }
                        }
                    }
                    Some((Err(value), suffix)) => {
                        let value = *value;
                        match suffix.and_then(crate::types::suffix_ty) {
                            Some(ty) => self.analyzer.model.types.intern(ty),
                            None => {
                                let infer = self.analyzer.model.types.fresh_int_infer();
                                self.int_literals.push((infer, span, Err(value)));
                                infer
                            }
                        }
                    }
                    None => {
                        self.emit(
                            codes::E0001,
                            nexa_diag::Stage::Lex,
                            span,
                            "invalid integer literal",
                            vec![],
                            vec![],
                        );
                        self.analyzer.model.types.fresh_int_infer()
                    }
                }
            }
        }
    }

    // -- paths ---------------------------------------------------------------

    fn resolve_path_res(&mut self, path: &nexa_ast::Path, emit: bool) -> Res {
        let module = self.module;
        let scope = Some(self.scope);
        let span = path.span;
        self.analyzer
            .resolve_value_path(path, module, scope, span, emit)
    }

    fn path_expr_ty(&mut self, res: &Res, path: &nexa_ast::Path, expr: &Expr) -> TyId {
        match res {
            Res::Local(symbol) => {
                // Flow check + access record.
                let place = Place::local(*symbol);
                self.use_place(&place, expr.span);
                if let Some(ty) = self.analysis.local_types.get(symbol).copied() {
                    return ty;
                }
                if let Some(sig) = self.analyzer.model.signatures.get(&self.fn_symbol) {
                    if let Some(p) = sig.params.iter().find(|p| p.symbol == *symbol) {
                        return p.ty;
                    }
                }
                self.analyzer.model.types.fresh_infer()
            }
            Res::Function(symbol) => {
                if let Some(sig) = self.analyzer.model.signatures.get(symbol) {
                    let params: Vec<TyId> = sig.params.iter().map(|p| p.ty).collect();
                    let ret = sig
                        .ret
                        .unwrap_or_else(|| self.analyzer.model.types.fresh_infer());
                    return self.analyzer.model.types.intern(Ty::Function(params, ret));
                }
                self.analyzer.model.types.fresh_infer()
            }
            Res::ExternFunction(symbol) => {
                if let Some(sig) = self.analyzer.model.signatures.get(symbol) {
                    let params: Vec<TyId> = sig.params.iter().map(|p| p.ty).collect();
                    let ret = sig
                        .ret
                        .unwrap_or_else(|| self.analyzer.model.types.fresh_infer());
                    return self.analyzer.model.types.intern(Ty::Function(params, ret));
                }
                self.analyzer.model.types.fresh_infer()
            }
            Res::Const(symbol) => {
                if let Some(ty) = self.analyzer.consts.get(symbol).and_then(|c| c.resolved_ty) {
                    return ty;
                }
                if let Some(ty) = self.analysis.local_types.get(symbol).copied() {
                    return ty;
                }
                self.analyzer.model.types.fresh_infer()
            }
            Res::BuiltinType(_) | Res::AssocConst { .. } => {
                self.emit(
                    codes::E0203,
                    nexa_diag::Stage::Type,
                    expr.span,
                    "expected a value, but this path names a type or associated constant",
                    vec![],
                    vec![],
                );
                self.analyzer.model.types.fresh_infer()
            }
            Res::BuiltinVariant(..) | Res::Variant(..) | Res::AssocFn { .. } => {
                // Constructors are only meaningful in call position; typing a
                // bare constructor yields an inference variable.
                let _ = path;
                self.analyzer.model.types.fresh_infer()
            }
            Res::Struct(_) | Res::Enum(_) | Res::TypeAlias(_) | Res::Module(_) | Res::Trait(_) => {
                self.emit(
                    codes::E0203,
                    nexa_diag::Stage::Type,
                    expr.span,
                    "expected a value, but this path names a type or module",
                    vec![],
                    vec![],
                );
                self.analyzer.model.types.fresh_infer()
            }
            Res::Error => self.analyzer.model.types.fresh_infer(),
        }
    }

    /// Flow-sensitive use: E0401 on moved places; records the access.
    pub(crate) fn use_place(&mut self, place: &Place, span: Span) {
        // A plain read of an outer local inside a closure body is a
        // capture (previously only place-shaped reads via `expr_place`
        // were noted, so borrow-argument reads escaped the capture set).
        self.note_capture(place.root);
        if let Some(blocked) = self.moved_blocker(place) {
            let name = self
                .analyzer
                .model
                .symbols
                .symbols()
                .get(place.root.0 as usize)
                .map(|s| s.name.clone())
                .unwrap_or_else(|| "_".to_string());
            let what = if blocked == *place {
                format!("`{name}`")
            } else {
                format!("`{}` (field moved earlier)", blocked.display())
            };
            self.emit(
                codes::E0401,
                nexa_diag::Stage::Borrow,
                span,
                format!("use of moved value {what}"),
                vec![],
                vec!["the value was moved and can no longer be used".to_string()],
            );
        }
        self.record_access(place.clone(), AccessKind::Read, span);
    }

    // -- operators -----------------------------------------------------------

    fn check_unary(
        &mut self,
        expr: &Expr,
        op: UnaryOp,
        inner: &Expr,
        expected: Option<TyId>,
    ) -> TyId {
        match op {
            UnaryOp::Deref => {
                let inner_ty = self.check_expr(inner, None);
                let resolved = self.analyzer.model.types.deep_resolved(inner_ty);
                match resolved {
                    Ty::Reference(_, pointee) => self.finish(expr, pointee, expected),
                    Ty::Struct(def, args) => match self.container_deref(def, &args) {
                        Some(pointee) => self.finish(expr, pointee, expected),
                        None => {
                            self.emit(
                                codes::E0201,
                                nexa_diag::Stage::Type,
                                expr.span,
                                format!(
                                    "cannot dereference value of type `{}`",
                                    self.analyzer.model.types.display(inner_ty)
                                ),
                                vec![],
                                vec![],
                            );
                            let ty = self.analyzer.model.types.fresh_infer();
                            self.finish(expr, ty, expected)
                        }
                    },
                    Ty::Pointer(_, pointee) => {
                        if self.unsafe_depth == 0 {
                            self.emit(
                                codes::E0501,
                                nexa_diag::Stage::Borrow,
                                expr.span,
                                "raw pointer dereference outside `unsafe`",
                                vec![],
                                vec![
                                    "wrap the dereference in an `unsafe { ... }` block".to_string(),
                                ],
                            );
                        }
                        self.finish(expr, pointee, expected)
                    }
                    _ => {
                        self.emit(
                            codes::E0201,
                            nexa_diag::Stage::Type,
                            expr.span,
                            format!(
                                "cannot dereference value of type `{}`",
                                self.analyzer.model.types.display(inner_ty)
                            ),
                            vec![],
                            vec![],
                        );
                        let ty = self.analyzer.model.types.fresh_infer();
                        self.finish(expr, ty, expected)
                    }
                }
            }
            UnaryOp::Not => {
                let inner_raw = self.check_expr(inner, expected);
                let inner_ty = auto_deref_ty(&mut self.analyzer.model.types, inner_raw);
                let bool_ty = self.analyzer.model.types.intern(Ty::Bool);
                // `!` applies to Bool (and integer bitwise complement).
                if !self.unify_quiet(bool_ty, inner_ty)
                    && !self.analyzer.model.types.is_int(inner_ty)
                {
                    self.emit(
                        codes::E0201,
                        nexa_diag::Stage::Type,
                        expr.span,
                        format!(
                            "operator `!` cannot be applied to `{}`",
                            self.analyzer.model.types.display(inner_ty)
                        ),
                        vec![],
                        vec![],
                    );
                }
                self.finish(expr, inner_ty, expected)
            }
            UnaryOp::Neg => {
                let inner_raw = self.check_expr(inner, expected);
                let inner_ty = auto_deref_ty(&mut self.analyzer.model.types, inner_raw);
                if !self.analyzer.model.types.is_numeric(inner_ty)
                    && !self.analyzer.model.types.is_int_infer(inner_ty)
                    && !self.analyzer.model.types.is_float_infer(inner_ty)
                {
                    // Allow a fresh unconstrained literal.
                    let resolved_is_infer = matches!(
                        self.analyzer.model.types.deep_resolved(inner_ty),
                        Ty::Infer(_)
                    );
                    if !resolved_is_infer {
                        self.emit(
                            codes::E0201,
                            nexa_diag::Stage::Type,
                            expr.span,
                            format!(
                                "unary `-` cannot be applied to `{}`",
                                self.analyzer.model.types.display(inner_ty)
                            ),
                            vec![],
                            vec![],
                        );
                    }
                }
                self.finish(expr, inner_ty, expected)
            }
            UnaryOp::Plus | UnaryOp::BitNot => {
                let inner_ty = self.check_expr(inner, expected);
                self.finish(expr, inner_ty, expected)
            }
            UnaryOp::AddrOf | UnaryOp::AddrOfMut => {
                let mutable = op == UnaryOp::AddrOfMut;
                let access = if mutable {
                    AccessKind::BorrowMut
                } else {
                    AccessKind::BorrowShared
                };
                let inner_ty = self.check_expr(inner, None);
                let pointee = inner_ty;
                if mutable {
                    if let Some(place) = self.expr_place(inner, access) {
                        self.record_access(place, access, expr.span);
                    } else {
                        self.emit(
                            codes::E0201,
                            nexa_diag::Stage::Borrow,
                            expr.span,
                            "`&mut` requires a mutable place expression",
                            vec![],
                            vec![
                                "bind the value to a local or field before taking its address"
                                    .to_string(),
                            ],
                        );
                    }
                } else if let Some(place) = self.expr_place(inner, access) {
                    self.record_access(place, access, expr.span);
                } else {
                    self.emit(
                        codes::E0201,
                        nexa_diag::Stage::Borrow,
                        expr.span,
                        "`&` requires a place expression",
                        vec![],
                        vec!["bind the value to a local before taking its address".to_string()],
                    );
                }
                let ty = self
                    .analyzer
                    .model
                    .types
                    .intern(Ty::Pointer(mutable, pointee));
                self.finish(expr, ty, expected)
            }
        }
    }

    fn check_binary(&mut self, expr: &Expr, op: BinaryOp, left: &Expr, right: &Expr) -> TyId {
        use BinaryOp::*;
        let left_raw = self.check_expr(left, None);
        let left_ty = auto_deref_ty(&mut self.analyzer.model.types, left_raw);
        let right_raw = self.check_expr(right, None);
        let right_ty = auto_deref_ty(&mut self.analyzer.model.types, right_raw);
        let unified = self.unify(left_ty, right_ty, expr.span, "operands");
        let op_name = match op {
            Or => "||",
            And => "&&",
            Eq => "==",
            NotEq => "!=",
            Less => "<",
            LessEq => "<=",
            Greater => ">",
            GreaterEq => ">=",
            BitOr => "|",
            BitXor => "^",
            BitAnd => "&",
            Shl => "<<",
            Shr => ">>",
            Add => "+",
            Sub => "-",
            Mul => "*",
            Div => "/",
            Rem => "%",
        };
        let bool_ty = self.analyzer.model.types.intern(Ty::Bool);
        match op {
            Or | And => {
                if !self.unify_quiet(bool_ty, left_ty) {
                    self.emit(
                        codes::E0201,
                        nexa_diag::Stage::Type,
                        expr.span,
                        format!(
                            "operator `{op_name}` requires `Bool` operands, found `{}`",
                            self.analyzer.model.types.display(left_ty)
                        ),
                        vec![],
                        vec![],
                    );
                }
                bool_ty
            }
            Eq | NotEq | Less | LessEq | Greater | GreaterEq => {
                if !unified {
                    // unify already emitted E0201.
                }
                bool_ty
            }
            Add | Sub | Mul | Div | Rem | BitOr | BitXor | BitAnd | Shl | Shr => {
                let numeric = self.analyzer.model.types.is_numeric(left_ty)
                    || self.analyzer.model.types.is_int_infer(left_ty)
                    || self.analyzer.model.types.is_float_infer(left_ty)
                    || matches!(
                        self.analyzer.model.types.deep_resolved(left_ty),
                        Ty::Infer(_)
                    );
                if !numeric {
                    self.emit(
                        codes::E0201,
                        nexa_diag::Stage::Type,
                        expr.span,
                        format!(
                            "operator `{op_name}` cannot be applied to `{}`",
                            self.analyzer.model.types.display(left_ty)
                        ),
                        vec![],
                        vec![],
                    );
                }
                if matches!(op, Shl | Shr) {
                    // Shifts return the left operand type.
                }
                left_ty
            }
        }
    }

    fn check_assign(&mut self, expr: &Expr, op: AssignOp, target: &Expr, value: &Expr) {
        let target_raw = self.check_expr(target, None);
        let target_ty = auto_deref_ty(&mut self.analyzer.model.types, target_raw);
        let value_raw = self.check_expr(value, Some(target_ty));
        let value_ty = auto_deref_ty(&mut self.analyzer.model.types, value_raw);
        self.unify(target_ty, value_ty, value.span, "assignment");

        // `*temporary() = ...` (e.g. through a lock guard) writes through an
        // exclusive reference with no binding root: allowed.
        let is_deref_temp = matches!(
            &target.kind,
            ExprKind::Unary {
                op: UnaryOp::Deref,
                ..
            }
        );
        let Some(place) = self.expr_place(target, AccessKind::Write) else {
            if is_deref_temp {
                return;
            }
            self.emit(
                codes::E0201,
                nexa_diag::Stage::Type,
                target.span,
                "cannot assign to this expression",
                vec![],
                vec![],
            );
            return;
        };
        // Assignment target must be writable (E0403).
        self.check_assignable(&place, target.span);
        self.record_access(place.clone(), AccessKind::Write, expr.span);

        if matches!(op, AssignOp::Set) {
            // Plain assignment re-initializes the target.
            self.clear_moved(&place);
            // Moving from the value place.
            if !crate::ownership::is_copy(self.analyzer, value_ty) {
                if let Some(src) = self.expr_place(value, AccessKind::Read) {
                    // E0412: storing a view rooted at a local into a place
                    // that is not a plain local binding of this function
                    // (field/index projections or parameter-rooted storage).
                    if self.analyzer.model.types.is_view(value_ty)
                        && src.root != place.root
                        && self.is_local_root(src.root)
                        && (!place.fields.is_empty() || !self.is_local_root(place.root))
                    {
                        self.emit(
                            codes::E0412,
                            nexa_diag::Stage::Borrow,
                            expr.span,
                            "scoped view escapes its owner",
                            vec![],
                            vec![
                                "views may not be stored into fields or longer-lived places"
                                    .to_string(),
                            ],
                        );
                    }
                    self.record_move(src, value.span);
                }
            }
        }
    }

    fn check_assignable(&mut self, place: &Place, span: Span) {
        let Some(symbol) = self
            .analyzer
            .model
            .symbols
            .symbols()
            .get(place.root.0 as usize)
            .cloned()
        else {
            return;
        };
        match &symbol.kind {
            SymbolKind::Local { mutable } | SymbolKind::Param { mutable } if *mutable => {
                return;
            }
            _ => {}
        }
        if let Some(mode) = self.param_mode_of(place.root) {
            if matches!(mode, ParamMode::Mut | ParamMode::Take) {
                return;
            }
        }
        // Writing through a `mut` reference (the binding itself may be
        // immutable: the referent is exclusively held).
        if let Some(ty) = self.analysis.local_types.get(&place.root).copied() {
            let derefed = auto_deref_ty(&mut self.analyzer.model.types.clone(), ty);
            let _ = derefed;
            if matches!(
                self.analyzer.model.types.deep_resolved(ty),
                Ty::Reference(RefMode::Mut, _)
            ) {
                return;
            }
            // `*r` where `r: &mut T` also covers the deref-marker case.
            if place.fields.iter().any(|f| f == "*") {
                if matches!(
                    self.analyzer.model.types.deep_resolved(ty),
                    Ty::Reference(RefMode::Mut, _)
                ) {
                    return;
                }
            }
        }
        // Field writes through an owned value require `mut` too.
        self.emit(
            codes::E0403,
            nexa_diag::Stage::Borrow,
            span,
            format!(
                "cannot assign to `{}`, which is not declared `mut`",
                symbol.name
            ),
            vec![(symbol.span, "binding declared here".to_string())],
            vec![],
        );
    }

    fn is_local_root(&self, root: SymbolId) -> bool {
        matches!(
            self.analyzer
                .model
                .symbols
                .symbols()
                .get(root.0 as usize)
                .map(|s| &s.kind),
            Some(SymbolKind::Local { .. })
        )
    }

    // -- calls ---------------------------------------------------------------

    fn check_call(
        &mut self,
        expr: &Expr,
        callee: &Expr,
        args: &[Expr],
        expected: Option<TyId>,
    ) -> TyId {
        // `receiver.method(args)` and `module.item(args)` parse as a call
        // whose callee is a field expression; dispatch before checking the
        // callee so module/type prefixes never emit spurious diagnostics.
        if let ExprKind::Field { target, field } = &callee.kind {
            let out = self.check_dotted_call(expr, target, field, args, expected);
            return out;
        }
        let callee_ty = self.check_expr(callee, None);
        let res = self
            .analyzer
            .model
            .resolutions
            .get(&(callee.span.file, callee.id))
            .cloned()
            .unwrap_or(Res::Error);

        // UI checks (9A.1.3): components are not callable (E1015) and
        // `ui::spawn` is restricted to non-render contexts (E1016/E0602).
        if let Res::Function(symbol) = &res {
            let symbol = *symbol;
            if let Some(info) = self.analyzer.model.components.get(&symbol) {
                let name = info.name.clone();
                let def_span = self
                    .current_component
                    .as_ref()
                    .filter(|_| info.symbol == self.fn_symbol)
                    .map(|(span, _)| *span)
                    .unwrap_or(expr.span);
                self.emit(
                    codes::E1015,
                    nexa_diag::Stage::Type,
                    expr.span,
                    format!(
                        "component `{name}` is not callable: instantiate it with element syntax `{name}(...)` in a view"
                    ),
                    vec![(def_span, format!("`{name}` is a component, not a function"))],
                    vec![],
                );
                for arg in args {
                    self.check_expr(arg, None);
                }
                return self.analyzer.model.types.fresh_infer();
            }
            if self
                .analyzer
                .builtins
                .fn_paths
                .get(&symbol)
                .copied()
                == Some("ui::spawn")
                && !self.is_async
            {
                if self.render_ctx {
                    self.emit(
                        codes::E1016,
                        nexa_diag::Stage::Type,
                        expr.span,
                        "ui::spawn is not allowed in a view context: renders must not start work (spawn from a hook or handler body instead)",
                        vec![],
                        vec![],
                    );
                } else if !self.component_context {
                    self.emit(
                        codes::E0602,
                        nexa_diag::Stage::Type,
                        expr.span,
                        "ui::spawn outside a task scope",
                        vec![],
                        vec![],
                    );
                }
            }
        }

        match res {
            Res::Function(symbol) => {
                let sig = self.analyzer.model.signatures.get(&symbol).cloned();
                if let Some(sig) = sig {
                    let (out, substs) =
                        self.check_fn_call_with_substs(sig, args, expr.span, "function");
                    self.record_call(expr, CallTarget::Function { symbol, substs });
                    if expected.is_some() {
                        return self.finish(expr, out, expected);
                    }
                    return out;
                }
                self.fresh_after_args(args)
            }
            Res::ExternFunction(symbol) => {
                if self.unsafe_depth == 0 {
                    self.emit(
                        codes::E0501,
                        nexa_diag::Stage::Borrow,
                        expr.span,
                        "call to foreign function outside `unsafe`",
                        vec![],
                        vec!["wrap the call in an `unsafe { ... }` block".to_string()],
                    );
                }
                let sig = self.analyzer.model.signatures.get(&symbol).cloned();
                if let Some(sig) = sig {
                    let out = self.check_fn_call(sig, args, expr.span, "foreign function");
                    self.record_call(expr, CallTarget::ExternFunction { symbol });
                    if expected.is_some() {
                        return self.finish(expr, out, expected);
                    }
                    return out;
                }
                self.fresh_after_args(args)
            }
            Res::AssocFn { impl_id, name } => {
                let owner = self.callee_owner_ty(callee);
                let out = self.check_assoc_call(expr, &name, impl_id, args, owner);
                if expected.is_some() {
                    return self.finish(expr, out, expected);
                }
                out
            }
            Res::Variant(def, index) => {
                let out = self.check_variant_call(def, index, args, expr.span);
                let vargs = match self.analyzer.model.types.deep_resolved(out) {
                    Ty::Enum(_, a) => a,
                    _ => Vec::new(),
                };
                self.record_call(
                    expr,
                    CallTarget::Variant {
                        def,
                        index,
                        args: vargs,
                    },
                );
                if expected.is_some() {
                    return self.finish(expr, out, expected);
                }
                out
            }
            Res::BuiltinVariant(def, index) => {
                let out = self.check_builtin_variant_call(def, index, args, expr.span);
                let vargs = match self.analyzer.model.types.deep_resolved(out) {
                    Ty::Enum(_, a) => a,
                    _ => Vec::new(),
                };
                self.record_call(
                    expr,
                    CallTarget::Variant {
                        def,
                        index,
                        args: vargs,
                    },
                );
                if expected.is_some() {
                    return self.finish(expr, out, expected);
                }
                out
            }
            Res::Error => self.fresh_after_args(args),
            _ => {
                // Type-based dispatch: closures and function pointers.
                match self.analyzer.model.types.deep_resolved(callee_ty) {
                    Ty::Closure(_, params, ret) => {
                        self.check_typed_call(params, ret, args, expr.span, None);
                        self.record_call(expr, CallTarget::Indirect);
                        ret
                    }
                    Ty::Function(params, ret) => {
                        self.check_typed_call(params, ret, args, expr.span, None);
                        self.record_call(expr, CallTarget::Indirect);
                        ret
                    }
                    Ty::Infer(_) => {
                        // Unknown callee: check args leniently.
                        for arg in args {
                            self.check_expr(arg, None);
                        }
                        self.analyzer.model.types.fresh_infer()
                    }
                    other => {
                        let shown = self.analyzer.model.types.display(callee_ty);
                        let _ = other;
                        for arg in args {
                            self.check_expr(arg, None);
                        }
                        self.emit(
                            codes::E0203,
                            nexa_diag::Stage::Type,
                            callee.span,
                            format!("`{shown}` is not callable"),
                            vec![],
                            vec![],
                        );
                        self.analyzer.model.types.fresh_infer()
                    }
                }
            }
        }
    }

    fn fresh_after_args(&mut self, args: &[Expr]) -> TyId {
        for arg in args {
            self.check_expr(arg, None);
        }
        self.analyzer.model.types.fresh_infer()
    }

    /// Checks arguments against a resolved signature, binding generics.
    fn check_fn_call(
        &mut self,
        sig: crate::model::FnSig,
        args: &[Expr],
        span: Span,
        what: &str,
    ) -> TyId {
        self.check_fn_call_with_substs(sig, args, span, what).0
    }

    /// Checks arguments against a resolved signature and returns both the
    /// result type and the fresh generic instantiation map.
    fn check_fn_call_with_substs(
        &mut self,
        sig: crate::model::FnSig,
        args: &[Expr],
        span: Span,
        what: &str,
    ) -> (TyId, BTreeMap<ParamId, TyId>) {
        let arity = sig.params.len();
        if args.len() != arity {
            self.emit(
                codes::E0201,
                nexa_diag::Stage::Type,
                span,
                format!(
                    "{what} expects {arity} argument(s), but {} were provided",
                    args.len()
                ),
                vec![],
                vec![],
            );
        }
        // Fresh inference variables for generics.
        let mut map: BTreeMap<ParamId, TyId> = BTreeMap::new();
        for &param in &sig.generics {
            let fresh = self.analyzer.model.types.fresh_infer();
            map.insert(param, fresh);
        }
        for (arg, param) in args.iter().zip(sig.params.iter()) {
            let base = self.analyzer.model.types.subst(param.ty, &map);
            // Builtin signatures store raw types plus a mode; user signatures
            // already carry the applied view (normalization makes this safe).
            // `take` parameters stay owned.
            let declared = match param.mode {
                ParamMode::Take => base,
                ParamMode::Borrow => crate::types::apply_mode(
                    &mut self.analyzer.model.types,
                    crate::types::RefModeKind::Borrow,
                    base,
                ),
                ParamMode::Mut => crate::types::apply_mode(
                    &mut self.analyzer.model.types,
                    crate::types::RefModeKind::Mut,
                    base,
                ),
            };
            if param.mode == ParamMode::Take {
                // Move position: check the argument as a place after reading.
                let ty = self.check_expr(arg, Some(declared));
                self.unify(declared, ty, arg.span, "argument");
                if !crate::ownership::is_copy(self.analyzer, ty) {
                    if let Some(place) = self.expr_place(arg, AccessKind::Read) {
                        self.record_move(place, arg.span);
                    }
                }
            } else {
                self.check_expr(arg, Some(declared));
            }
        }
        // Extra args still get checked.
        for arg in args.iter().skip(arity) {
            self.check_expr(arg, None);
        }
        // Bounds validation.
        self.check_call_bounds(&sig, &map, span);
        let out = match sig.ret {
            Some(ret) => self.analyzer.model.types.subst(ret, &map),
            None => self.analyzer.model.types.fresh_infer(),
        };
        // Async functions return `Future<T>` to their callers.
        if sig.is_async {
            return (self.analyzer.model.types.intern(Ty::Future(out)), map);
        }
        (out, map)
    }

    fn check_typed_call(
        &mut self,
        params: Vec<TyId>,
        _ret: TyId,
        args: &[Expr],
        span: Span,
        _map: Option<&BTreeMap<ParamId, TyId>>,
    ) {
        if args.len() != params.len() {
            self.emit(
                codes::E0201,
                nexa_diag::Stage::Type,
                span,
                format!(
                    "function expects {} argument(s), but {} were provided",
                    params.len(),
                    args.len()
                ),
                vec![],
                vec![],
            );
        }
        for (arg, param) in args.iter().zip(params.iter()) {
            self.check_expr(arg, Some(*param));
        }
        for arg in args.iter().skip(params.len()) {
            self.check_expr(arg, None);
        }
    }

    fn check_call_bounds(
        &mut self,
        sig: &crate::model::FnSig,
        map: &BTreeMap<ParamId, TyId>,
        span: Span,
    ) {
        let bounds = sig.bounds.clone();
        for bound in bounds {
            let subject = self.analyzer.model.types.subst(bound.subject, map);
            let mut subject = self.analyzer.model.types.resolve(subject);
            if self.analyzer.model.types.contains_infer(subject) {
                // A concrete call whose type came from integer literals:
                // default now so the bound can be validated at the call.
                let resolved = self.analyzer.model.types.resolve(subject);
                if let Ty::Infer(infer) = *self.analyzer.model.types.ty(resolved) {
                    if self.analyzer.model.types.is_int_infer(resolved) {
                        self.bind_default_int(resolved);
                        let _ = infer;
                        subject = self.analyzer.model.types.resolve(subject);
                    }
                }
                if self.analyzer.model.types.contains_infer(subject) {
                    continue; // still unconstrained: deferred to defaulting
                }
            }
            if !crate::ownership::trait_satisfied(self.analyzer, bound.trait_def, subject) {
                let name = self
                    .analyzer
                    .model
                    .traits
                    .get(&bound.trait_def)
                    .map(|t| t.name.clone())
                    .unwrap_or_else(|| "trait".to_string());
                let ty = self.analyzer.model.types.display(subject);
                self.emit(
                    codes::E0210,
                    nexa_diag::Stage::Type,
                    span,
                    format!("`{ty}` does not implement required trait `{name}`"),
                    vec![],
                    vec![],
                );
            }
        }
    }

    fn check_variant_call(&mut self, def: DefId, index: usize, args: &[Expr], span: Span) -> TyId {
        let (payload, enum_args, variant) = {
            let info = self.analyzer.model.defs.get(&def).cloned();
            let Some(info) = info else {
                return self.fresh_after_args(args);
            };
            let enum_args: Vec<TyId> = info
                .generics
                .iter()
                .map(|_| self.analyzer.model.types.fresh_infer())
                .collect();
            let variant = info.variants.get(index).cloned();
            match variant {
                Some(v) => (v.tuple.clone(), enum_args, v),
                None => return self.fresh_after_args(args),
            }
        };
        let _ = &variant;
        let map = param_map_defs(&self.analyzer.model, def, &enum_args);
        if args.len() != payload.len() {
            self.emit(
                codes::E0201,
                nexa_diag::Stage::Type,
                span,
                format!(
                    "variant takes {} argument(s), but {} were provided",
                    payload.len(),
                    args.len()
                ),
                vec![],
                vec![],
            );
        }
        for (arg, pty) in args.iter().zip(payload.iter()) {
            let declared = self.analyzer.model.types.subst(*pty, &map);
            let ty = self.check_expr(arg, Some(declared));
            self.unify(declared, ty, arg.span, "variant argument");
            if !crate::ownership::is_copy(self.analyzer, ty) {
                if let Some(place) = self.expr_place(arg, AccessKind::Read) {
                    self.record_move(place, arg.span);
                }
            }
        }
        for arg in args.iter().skip(payload.len()) {
            self.check_expr(arg, None);
        }
        self.analyzer.model.types.intern(Ty::Enum(def, enum_args))
    }

    fn check_builtin_variant_call(
        &mut self,
        def: DefId,
        index: usize,
        args: &[Expr],
        span: Span,
    ) -> TyId {
        let info = self.analyzer.model.defs.get(&def).cloned();
        let Some(info) = info else {
            return self.fresh_after_args(args);
        };
        let enum_args: Vec<TyId> = info
            .generics
            .iter()
            .map(|_| self.analyzer.model.types.fresh_infer())
            .collect();
        let variant = info.variants.get(index).cloned();
        let Some(variant) = variant else {
            return self.fresh_after_args(args);
        };
        let map = param_map_defs(&self.analyzer.model, def, &enum_args);
        if args.len() != variant.tuple.len() {
            self.emit(
                codes::E0201,
                nexa_diag::Stage::Type,
                span,
                format!(
                    "variant `{}` takes {} argument(s), but {} were provided",
                    variant.name,
                    variant.tuple.len(),
                    args.len()
                ),
                vec![],
                vec![],
            );
        }
        for (arg, pty) in args.iter().zip(variant.tuple.iter()) {
            let declared = self.analyzer.model.types.subst(*pty, &map);
            let ty = self.check_expr(arg, Some(declared));
            self.unify(declared, ty, arg.span, "variant argument");
            if !crate::ownership::is_copy(self.analyzer, ty) {
                if let Some(place) = self.expr_place(arg, AccessKind::Read) {
                    self.record_move(place, arg.span);
                }
            }
        }
        for arg in args.iter().skip(variant.tuple.len()) {
            self.check_expr(arg, None);
        }
        self.analyzer.model.types.intern(Ty::Enum(def, enum_args))
    }

    fn check_assoc_call(
        &mut self,
        expr: &Expr,
        name: &str,
        impl_id: u32,
        args: &[Expr],
        owner: Option<TyId>,
    ) -> TyId {
        if impl_id == u32::MAX {
            // Builtin associated function on an owner type.
            let assoc: Option<AssocFnDef> = owner.as_ref().and_then(|owner| {
                let key = self.analyzer.model.types.deep_resolved(*owner);
                let key = owner_key(&key)?;
                self.analyzer
                    .builtins
                    .assoc_fns
                    .iter()
                    .find(|a| a.owner == key && a.name == name)
                    .cloned()
            });
            if let Some(assoc) = assoc {
                let mut map: BTreeMap<ParamId, TyId> = BTreeMap::new();
                for &param in &assoc.generics {
                    let fresh = self.analyzer.model.types.fresh_infer();
                    map.insert(param, fresh);
                }
                if args.len() != assoc.params.len() {
                    self.emit(
                        codes::E0201,
                        nexa_diag::Stage::Type,
                        expr.span,
                        format!(
                            "associated function expects {} argument(s), but {} were provided",
                            assoc.params.len(),
                            args.len()
                        ),
                        vec![],
                        vec![],
                    );
                }
                for (arg, (mode, declared)) in args.iter().zip(assoc.params.iter()) {
                    let base = self.analyzer.model.types.subst(*declared, &map);
                    let declared = match mode {
                        ParamMode::Take => base,
                        other => crate::types::apply_mode(
                            &mut self.analyzer.model.types,
                            match other {
                                ParamMode::Mut => crate::types::RefModeKind::Mut,
                                _ => crate::types::RefModeKind::Borrow,
                            },
                            base,
                        ),
                    };
                    if assoc.any_int_input {
                        let arg_raw = self.check_expr(arg, None);
                        let arg_ty = auto_deref_ty(&mut self.analyzer.model.types, arg_raw);
                        if !self.analyzer.model.types.is_int(arg_ty)
                            && !self.analyzer.model.types.is_int_infer(arg_ty)
                        {
                            self.emit(
                                codes::E0201,
                                nexa_diag::Stage::Type,
                                arg.span,
                                format!(
                                    "expected an integer argument, found `{}`",
                                    self.analyzer.model.types.display(arg_ty)
                                ),
                                vec![],
                                vec![],
                            );
                        }
                        if *mode == ParamMode::Take {
                            if let Some(place) = self.expr_place(arg, AccessKind::Read) {
                                if !crate::ownership::is_copy(self.analyzer, arg_ty) {
                                    self.record_move(place, arg.span);
                                }
                            }
                        }
                        continue;
                    }
                    if *mode == ParamMode::Take {
                        let ty = self.check_expr(arg, Some(declared));
                        self.unify(declared, ty, arg.span, "argument");
                        if !crate::ownership::is_copy(self.analyzer, ty) {
                            if let Some(place) = self.expr_place(arg, AccessKind::Read) {
                                self.record_move(place, arg.span);
                            }
                        }
                    } else {
                        self.check_expr(arg, Some(declared));
                    }
                }
                for arg in args.iter().skip(assoc.params.len()) {
                    self.check_expr(arg, None);
                }
                self.record_call(
                    expr,
                    CallTarget::BuiltinAssoc {
                        owner: assoc.owner.as_str().to_string(),
                        name: assoc.name.clone(),
                        substs: map.clone(),
                    },
                );
                return self.analyzer.model.types.subst(assoc.ret, &map);
            }
            // Fall through to user-impl-less error.
            self.emit(
                codes::E0212,
                nexa_diag::Stage::Type,
                expr.span,
                format!("no associated function `{name}` found"),
                vec![],
                vec![],
            );
            return self.fresh_after_args(args);
        }
        // User impl method called as an associated function.
        let found = self
            .analyzer
            .model
            .impls
            .get(impl_id as usize)
            .and_then(|imp| {
                imp.methods
                    .get(name)
                    .map(|(sym, sig, _)| (*sym, sig.clone()))
            });
        if let Some((symbol, sig)) = found {
            let (out, substs) =
                self.check_fn_call_with_substs(sig, args, expr.span, "associated function");
            self.record_call(expr, CallTarget::Function { symbol, substs });
            return out;
        }
        self.fresh_after_args(args)
    }

    /// Recovers the owner type of a `Type::assoc` callee path without
    /// generic-arity diagnostics (owners are looked up bare).
    fn callee_owner_ty(&mut self, callee: &Expr) -> Option<TyId> {
        let ExprKind::Path(path) = &callee.kind else {
            return None;
        };
        if path.segments.is_empty() {
            return None;
        }
        let name = &path.segments[0];
        let mut symbol = self
            .analyzer
            .model
            .symbols
            .lookup_in_module_chain(self.module, name)
            .or_else(|| self.analyzer.builtins.prelude.get(name).copied())?;
        // Unwrap `use` aliases so `Box::new` sees the Box type symbol.
        if let crate::symbols::SymbolKind::Import {
            target: crate::symbols::ImportTarget::Symbol(inner),
        } = self.analyzer.model.symbols.symbol(symbol).kind
        {
            symbol = inner;
        }
        if let Some(def) = self.analyzer.type_symbol_defs.get(&symbol).copied() {
            let is_enum = self
                .analyzer
                .model
                .defs
                .get(&def)
                .map(|d| d.kind == crate::model::NominalKind::Enum)
                .unwrap_or(false);
            let ty = if is_enum {
                Ty::Enum(def, Vec::new())
            } else {
                Ty::Struct(def, Vec::new())
            };
            return Some(self.analyzer.model.types.intern(ty));
        }
        if let Some(BuiltinTypeRef::Primitive(ty)) =
            self.analyzer.builtins.type_symbols.get(&symbol)
        {
            let ty = ty.clone();
            return Some(self.analyzer.model.types.intern(ty));
        }
        if let Some(BuiltinTypeRef::Nominal(def)) = self.analyzer.builtins.type_symbols.get(&symbol)
        {
            let def = *def;
            let is_enum = self
                .analyzer
                .model
                .defs
                .get(&def)
                .map(|d| d.kind == crate::model::NominalKind::Enum)
                .unwrap_or(false);
            let ty = if is_enum {
                Ty::Enum(def, Vec::new())
            } else {
                Ty::Struct(def, Vec::new())
            };
            return Some(self.analyzer.model.types.intern(ty));
        }
        None
    }

    /// Dotted calls: module functions, associated functions, and methods.
    fn check_dotted_call(
        &mut self,
        expr: &Expr,
        target: &Expr,
        field: &str,
        args: &[Expr],
        expected: Option<TyId>,
    ) -> TyId {
        let target_res = if let ExprKind::Path(_) = &target.kind {
            self.analyzer
                .model
                .resolutions
                .get(&(target.span.file, target.id))
                .cloned()
        } else {
            None
        };

        // Module prefix → module function (`fs::read_to_string(path)`).
        if let Some(Res::Module(m)) = target_res {
            let sym = self.analyzer.model.symbols.lookup_module_item(m, field);
            if let Some(sym) = sym {
                if let Some(sig) = self.analyzer.model.signatures.get(&sym).cloned() {
                    let (out, substs) =
                        self.check_fn_call_with_substs(sig, args, expr.span, "module function");
                    self.record_call(
                        expr,
                        CallTarget::Function {
                            symbol: sym,
                            substs,
                        },
                    );
                    if let Some(exp) = expected {
                        self.unify(exp, out, expr.span, "call result");
                    }
                    return out;
                }
            }
        }

        // Type prefix → associated function (`String::from(s)`).
        if let Some(owner) = self.callee_owner_ty(target) {
            let is_type_prefix = target_res.is_some_and(|res| {
                matches!(
                    res,
                    Res::Struct(_)
                        | Res::Enum(_)
                        | Res::BuiltinType(_)
                        | Res::Trait(_)
                        | Res::TypeAlias(_)
                )
            }) || {
                // Path targets resolve through imports; callee_owner_ty
                // already unwrapped them, so also treat any path whose first
                // segment names a type as a type prefix.
                matches!(&target.kind, ExprKind::Path(p) if !p.segments.is_empty())
                    && self
                        .analyzer
                        .find_assoc_fn(&self.analyzer.model.types.deep_resolved(owner), field)
                        .is_some()
            };
            if is_type_prefix {
                let owner_deep = self.analyzer.model.types.deep_resolved(owner);
                if self.analyzer.find_assoc_fn(&owner_deep, field).is_some() {
                    let out = self.check_assoc_call(expr, field, u32::MAX, args, Some(owner));
                    if let Some(exp) = expected {
                        self.unify(exp, out, expr.span, "call result");
                    }
                    return out;
                }
                // User `impl` associated function.
                if let Ty::Struct(def, _) | Ty::Enum(def, _) =
                    self.analyzer.model.types.deep_resolved(owner)
                {
                    if let Some((sym, sig)) = self
                        .analyzer
                        .find_user_assoc(def, field, false)
                        .and_then(|res| match res {
                            Res::Function(sym) => self
                                .analyzer
                                .model
                                .signatures
                                .get(&sym)
                                .cloned()
                                .map(|sig| (sym, sig)),
                            _ => None,
                        })
                    {
                        let (out, substs) = self.check_fn_call_with_substs(
                            sig,
                            args,
                            expr.span,
                            "associated function",
                        );
                        self.record_call(
                            expr,
                            CallTarget::Function {
                                symbol: sym,
                                substs,
                            },
                        );
                        if expected.is_some() {
                            return self.finish(expr, out, expected);
                        }
                        return out;
                    }
                }
            }
        }

        // Otherwise: method on `target`.
        self.check_method_dispatch(expr, target, field, args, expected)
    }

    /// Method lookup: builtin tables → inherent impls → trait bounds →
    /// trait impls (each over the receiver's deref chain).
    fn check_method_dispatch(
        &mut self,
        expr: &Expr,
        target: &Expr,
        name: &str,
        args: &[Expr],
        expected: Option<TyId>,
    ) -> TyId {
        let recv_raw = self.check_expr(target, None);
        let recv_ty = auto_deref_ty(&mut self.analyzer.model.types, recv_raw);
        let recv_place = self.expr_place(target, AccessKind::Read);
        let candidates = deref_candidates(self, recv_raw);

        // 1. Builtin method tables by owner key over the deref chain.
        for cand in &candidates {
            let deep = self.analyzer.model.types.deep_resolved(*cand);
            if let Some(key) = owner_key(&deep) {
                if let Some(found) = self
                    .analyzer
                    .builtins
                    .methods
                    .iter()
                    .find(|m| m.owner == key && m.name == name)
                    .cloned()
                {
                    return self
                        .check_builtin_method(expr, recv_ty, recv_place, &found, args, expected);
                }
            }
        }

        // 2. Inherent user impls.
        let impls = self.analyzer.model.impls.clone();
        for imp in &impls {
            if imp.trait_ref.is_some() {
                continue;
            }
            let matched = candidates.iter().any(|c| self.unify_quiet(imp.self_ty, *c));
            if !matched {
                continue;
            }
            if let Some((sym, sig)) = imp.methods.get(name).map(|(s, sig, _)| (*s, sig.clone())) {
                return self.check_user_method(
                    expr, target, recv_ty, recv_place, sym, sig, args, expected,
                );
            }
        }

        // 3. Trait bounds on a generic receiver (the receiver may be a view
        // of the generic parameter).
        let param_candidate = candidates
            .iter()
            .copied()
            .find(|c| matches!(self.analyzer.model.types.deep_resolved(*c), Ty::Param(_)));
        if let Some(candidate) = param_candidate {
            if let Ty::Param(param) = self.analyzer.model.types.deep_resolved(candidate) {
                let subject = self.analyzer.model.types.intern(Ty::Param(param));
                let bounds = self.analysis.sig.bounds.clone();
                for bound in bounds {
                    if bound.subject != subject {
                        continue;
                    }
                    if let Some(trait_info) =
                        self.analyzer.model.traits.get(&bound.trait_def).cloned()
                    {
                        if let Some((_, sig, _)) =
                            trait_info.methods.iter().find(|(n, _, _)| n == name)
                        {
                            let sig = sig.clone();
                            return self.check_trait_method(
                                expr,
                                recv_ty,
                                recv_place,
                                name,
                                sig,
                                bound.trait_def,
                                subject,
                                args,
                                expected,
                            );
                        }
                    }
                }
            }
        }

        // 4. Trait impls that provide the method.
        for imp in &impls {
            if imp.trait_ref.is_none() {
                continue;
            }
            let matched = candidates.iter().any(|c| self.unify_quiet(imp.self_ty, *c));
            if !matched {
                continue;
            }
            if let Some((sym, sig)) = imp.methods.get(name).map(|(s, sig, _)| (*s, sig.clone())) {
                return self.check_user_method(
                    expr, target, recv_ty, recv_place, sym, sig, args, expected,
                );
            }
        }

        // Built-in `.clone()` (9A.1.3): `#[derive(Clone)]`/`Copy` types and
        // the builtin containers expose `.clone()` without a registered
        // method — needed for `State`, `Handler`, and derived structs.
        if name == "clone" && self.clone_available(recv_ty) {
            let clone_ret = match self.analyzer.model.types.deep_resolved(recv_ty) {
                Ty::Reference(_, inner) => inner,
                _ => recv_ty,
            };
            let found = crate::builtins::MethodDef {
                owner: crate::builtins::OwnerKey::Named(String::new()),
                name: "clone".to_string(),
                receiver_mode: ParamMode::Borrow,
                receiver: recv_ty,
                generics: Vec::new(),
                params: Vec::new(),
                ret: clone_ret,
                is_async: false,
                bounds: Vec::new(),
            };
            return self.check_builtin_method(expr, recv_ty, recv_place, &found, args, expected);
        }

        // Not found.
        for arg in args {
            self.check_expr(arg, None);
        }
        self.emit(
            codes::E0212,
            nexa_diag::Stage::Type,
            expr.span,
            format!("no method named `{name}` found"),
            vec![],
            vec![],
        );
        self.analyzer.model.types.fresh_infer()
    }

    /// Whether `.clone()` is available on `ty`: primitives, views, tuples
    /// and arrays of cloneable elements, builtin containers, `derive(Clone)`
    /// types, builtin `Clone` pairs, and user `impl Clone`.
    pub(crate) fn clone_available(&self, ty: TyId) -> bool {
        use crate::builtins::{
            DEF_BOX, DEF_LOCAL_SHARED, DEF_OPTION, DEF_RANGE, DEF_RESULT, DEF_SHARED, DEF_TASK,
            DEF_VEC, DEF_WEAK, TRAIT_CLONE,
        };
        let types = &self.analyzer.model.types;
        match types.deep_resolved(ty) {
            Ty::Param(_)
            | Ty::Reference(_, _)
            | Ty::Str
            | Ty::String
            | Ty::Unit
            | Ty::Never
            | Ty::Bool
            | Ty::I8
            | Ty::I16
            | Ty::I32
            | Ty::I64
            | Ty::I128
            | Ty::Isize
            | Ty::U8
            | Ty::U16
            | Ty::U32
            | Ty::U64
            | Ty::U128
            | Ty::Usize
            | Ty::F32
            | Ty::F64
            | Ty::Char
            | Ty::Function(_, _)
            | Ty::Pointer(_, _) => true,
            Ty::Tuple(elems) => elems.iter().all(|e| self.clone_available(*e)),
            Ty::Array(elem, _) | Ty::Slice(elem) => self.clone_available(elem),
            Ty::Struct(def, args) | Ty::Enum(def, args) => {
                if matches!(
                    def,
                    DEF_OPTION
                        | DEF_RESULT
                        | DEF_VEC
                        | DEF_BOX
                        | DEF_SHARED
                        | DEF_LOCAL_SHARED
                        | DEF_WEAK
                        | DEF_RANGE
                        | DEF_TASK
                ) {
                    return args.iter().all(|a| self.clone_available(*a));
                }
                if let Some(info) = self.analyzer.model.defs.get(&def) {
                    if info.derive_copy || info.derive_clone {
                        return true;
                    }
                }
                // User `impl Clone for X`.
                self.analyzer.model.impls.iter().any(|imp| {
                    matches!(&imp.trait_ref, Some((t, _)) if *t == TRAIT_CLONE)
                        && types.deep_resolved(imp.self_ty) == types.deep_resolved(ty)
                })
            }
            Ty::Closure(_, _, _)
            | Ty::Infer(_)
            | Ty::Future(_)
            | Ty::Foreign(_) => false,
        }
    }

    /// Calls a builtin method with receiver-mode handling.
    fn check_builtin_method(
        &mut self,
        expr: &Expr,
        recv_ty: TyId,
        recv_place: Option<Place>,
        method: &crate::builtins::MethodDef,
        args: &[Expr],
        expected: Option<TyId>,
    ) -> TyId {
        let mut recv_map: BTreeMap<ParamId, TyId> = BTreeMap::new();
        for &param in &method.generics {
            let fresh = self.analyzer.model.types.fresh_infer();
            recv_map.insert(param, fresh);
        }
        let receiver_subst = self.analyzer.model.types.subst(method.receiver, &recv_map);
        let declared_recv = match method.receiver_mode {
            ParamMode::Take => receiver_subst,
            other => crate::types::apply_mode(
                &mut self.analyzer.model.types,
                match other {
                    ParamMode::Mut => crate::types::RefModeKind::Mut,
                    _ => crate::types::RefModeKind::Borrow,
                },
                receiver_subst,
            ),
        };
        if method.receiver_mode == ParamMode::Take {
            self.unify(declared_recv, recv_ty, expr.span, "receiver");
            if !crate::ownership::is_copy(self.analyzer, recv_ty) {
                if let Some(place) = recv_place {
                    self.record_move(place, expr.span);
                }
            }
        } else if !self.coerce_receiver(
            expr,
            recv_ty,
            recv_place,
            declared_recv,
            method.receiver_mode,
        ) {
            self.emit(
                codes::E0201,
                nexa_diag::Stage::Type,
                expr.span,
                format!(
                    "method receiver mismatch: expected `{}`, found `{}`",
                    self.analyzer.model.types.display(declared_recv),
                    self.analyzer.model.types.display(recv_ty)
                ),
                vec![],
                vec![],
            );
        }

        let map = recv_map;
        if args.len() != method.params.len() {
            self.emit(
                codes::E0201,
                nexa_diag::Stage::Type,
                expr.span,
                format!(
                    "method expects {} argument(s), but {} were provided",
                    method.params.len(),
                    args.len()
                ),
                vec![],
                vec![],
            );
        }
        for (arg, (mode, declared)) in args.iter().zip(method.params.iter()) {
            let base = self.analyzer.model.types.subst(*declared, &map);
            let declared = match mode {
                ParamMode::Take => base,
                other => crate::types::apply_mode(
                    &mut self.analyzer.model.types,
                    match other {
                        ParamMode::Mut => crate::types::RefModeKind::Mut,
                        _ => crate::types::RefModeKind::Borrow,
                    },
                    base,
                ),
            };
            if *mode == ParamMode::Take {
                let ty = self.check_expr(arg, Some(declared));
                self.unify(declared, ty, arg.span, "argument");
                if !crate::ownership::is_copy(self.analyzer, ty) {
                    if let Some(place) = self.expr_place(arg, AccessKind::Read) {
                        self.record_move(place, arg.span);
                    }
                }
            } else {
                self.check_expr(arg, Some(declared));
            }
        }
        for arg in args.iter().skip(method.params.len()) {
            self.check_expr(arg, None);
        }
        self.record_call(
            expr,
            CallTarget::BuiltinMethod {
                owner: method.owner.as_str().to_string(),
                name: method.name.clone(),
                receiver_mode: method.receiver_mode,
                substs: map.clone(),
            },
        );
        let mut out = self.analyzer.model.types.subst(method.ret, &map);
        if method.is_async {
            out = self.analyzer.model.types.intern(Ty::Future(out));
        }
        if expected.is_some() {
            return self.finish(expr, out, expected);
        }
        out
    }

    /// Calls a user (inherent or trait-impl) method.
    #[allow(clippy::too_many_arguments)]
    fn check_user_method(
        &mut self,
        expr: &Expr,
        target: &Expr,
        recv_ty: TyId,
        recv_place: Option<Place>,
        method_symbol: SymbolId,
        sig: crate::model::FnSig,
        args: &[Expr],
        expected: Option<TyId>,
    ) -> TyId {
        let Some(recv_decl) = sig.params.first().cloned() else {
            return self.fresh_after_args(args);
        };
        let recv_decl_ty = crate::types::apply_mode(
            &mut self.analyzer.model.types,
            match recv_decl.mode {
                ParamMode::Borrow => crate::types::RefModeKind::Borrow,
                ParamMode::Mut => crate::types::RefModeKind::Mut,
                ParamMode::Take => crate::types::RefModeKind::Borrow,
            },
            recv_decl.ty,
        );
        // Take stays owned; apply_mode above is only a normalization for it.
        let recv_decl_ty = if recv_decl.mode == ParamMode::Take {
            recv_decl.ty
        } else {
            recv_decl_ty
        };
        if recv_decl.mode == ParamMode::Take {
            self.unify(recv_decl_ty, recv_ty, target.span, "receiver");
            if !crate::ownership::is_copy(self.analyzer, recv_ty) {
                if let Some(place) = recv_place {
                    self.record_move(place, expr.span);
                }
            }
        } else if !self.coerce_receiver(expr, recv_ty, recv_place, recv_decl_ty, recv_decl.mode) {
            self.emit(
                codes::E0201,
                nexa_diag::Stage::Type,
                target.span,
                format!(
                    "method receiver mismatch: expected `{}`, found `{}`",
                    self.analyzer.model.types.display(recv_decl_ty),
                    self.analyzer.model.types.display(recv_ty)
                ),
                vec![],
                vec![],
            );
        }

        // Call with the receiver stripped from the signature.
        let mut sig = sig;
        if sig.params.first().map(|p| p.receiver).unwrap_or(false) {
            sig.params.remove(0);
        }
        let (out, substs) = self.check_fn_call_with_substs(sig.clone(), args, expr.span, "method");
        self.record_call(
            expr,
            CallTarget::UserMethod {
                symbol: method_symbol,
                receiver_mode: recv_decl.mode,
                substs,
            },
        );
        if expected.is_some() {
            return self.finish(expr, out, expected);
        }
        out
    }

    /// Calls a trait-declared method through a generic receiver bound.
    #[allow(clippy::too_many_arguments)]
    fn check_trait_method(
        &mut self,
        expr: &Expr,
        recv_ty: TyId,
        recv_place: Option<Place>,
        method_name: &str,
        sig: crate::model::FnSig,
        trait_def: DefId,
        subject: TyId,
        args: &[Expr],
        expected: Option<TyId>,
    ) -> TyId {
        // Substitute the trait's `Self` parameter with the bound subject.
        let mut self_map: BTreeMap<ParamId, TyId> = BTreeMap::new();
        if let Some(trait_info) = self.analyzer.model.traits.get(&trait_def) {
            if let Some(&self_param) = trait_info.generics.first() {
                self_map.insert(self_param, subject);
            }
        }
        let mut sig = sig;
        sig.generics.retain(|g| !self_map.contains_key(g));
        for param in &mut sig.params {
            param.ty = self.analyzer.model.types.subst(param.ty, &self_map);
        }
        if let Some(ret) = sig.ret {
            sig.ret = Some(self.analyzer.model.types.subst(ret, &self_map));
        }
        let Some(recv_decl) = sig.params.first().cloned() else {
            return self.fresh_after_args(args);
        };
        let recv_decl_ty = if recv_decl.mode == ParamMode::Take {
            recv_decl.ty
        } else {
            crate::types::apply_mode(
                &mut self.analyzer.model.types,
                match recv_decl.mode {
                    ParamMode::Borrow => crate::types::RefModeKind::Borrow,
                    ParamMode::Mut => crate::types::RefModeKind::Mut,
                    ParamMode::Take => crate::types::RefModeKind::Borrow,
                },
                recv_decl.ty,
            )
        };
        if recv_decl.mode == ParamMode::Take {
            self.unify(recv_decl_ty, recv_ty, expr.span, "receiver");
            if !crate::ownership::is_copy(self.analyzer, recv_ty) {
                if let Some(place) = recv_place {
                    self.record_move(place, expr.span);
                }
            }
        } else if !self.coerce_receiver(expr, recv_ty, recv_place, recv_decl_ty, recv_decl.mode) {
            self.emit(
                codes::E0201,
                nexa_diag::Stage::Type,
                expr.span,
                format!(
                    "method receiver mismatch: expected `{}`, found `{}`",
                    self.analyzer.model.types.display(recv_decl_ty),
                    self.analyzer.model.types.display(recv_ty)
                ),
                vec![],
                vec![],
            );
        }
        if sig.params.first().map(|p| p.receiver).unwrap_or(false) {
            sig.params.remove(0);
        }
        let (out, substs) =
            self.check_fn_call_with_substs(sig.clone(), args, expr.span, "trait method");
        self.record_call(
            expr,
            CallTarget::TraitMethod {
                trait_def,
                method: method_name.to_string(),
                subject,
                receiver_mode: recv_decl.mode,
                substs,
            },
        );
        if expected.is_some() {
            return self.finish(expr, out, expected);
        }
        out
    }

    /// Coerces the receiver into the declared view, recording borrows/moves.
    fn coerce_receiver(
        &mut self,
        expr: &Expr,
        recv_ty: TyId,
        recv_place: Option<Place>,
        declared: TyId,
        mode: ParamMode,
    ) -> bool {
        if self.unify_quiet(declared, recv_ty) {
            if mode == ParamMode::Take {
                if let Some(place) = recv_place {
                    if !crate::ownership::is_copy(self.analyzer, recv_ty) {
                        self.record_move(place, expr.span);
                    }
                }
            }
            return true;
        }
        // Try views of the declared receiver over the deref chain.
        let declared_form = self.analyzer.model.types.deep_resolved(declared);
        let candidates = deref_candidates(self, recv_ty);
        if let Ty::Reference(_, inner) = declared_form {
            for cand in &candidates {
                if self.unify_quiet(declared, *cand) || self.unify_quiet(inner, *cand) {
                    if mode == ParamMode::Take {
                        if let Some(place) = recv_place {
                            if !crate::ownership::is_copy(self.analyzer, recv_ty) {
                                self.record_move(place, expr.span);
                            }
                        }
                    } else if let Some(place) = recv_place {
                        self.record_borrow(place, mode == ParamMode::Mut, None);
                    }
                    return true;
                }
            }
        }
        false
    }

    // -- await / try ---------------------------------------------------------

    fn check_await(&mut self, expr: &Expr, inner: &Expr, expected: Option<TyId>) -> TyId {
        let inner_ty = self.check_expr(inner, None);
        if !self.is_async {
            self.emit(
                codes::E0601,
                nexa_diag::Stage::Type,
                expr.span,
                "`.await` outside of an `async` function or block",
                vec![],
                vec!["mark the enclosing function `async`".to_string()],
            );
        }
        let record = AwaitRecord {
            function: self.fn_symbol,
            span: expr.span,
            stmt: self.stmt,
            in_async: true,
        };
        self.analysis.awaits.push(record);
        let out = match self.analyzer.model.types.deep_resolved(inner_ty) {
            Ty::Future(t) => t,
            Ty::Struct(def, args) if def == crate::builtins::DEF_TASK => {
                // Task<T> awaits as Result<T, JoinError>.
                let t = args
                    .first()
                    .copied()
                    .unwrap_or_else(|| self.analyzer.model.types.fresh_infer());
                let join_error = self
                    .analyzer
                    .model
                    .types
                    .intern(Ty::Enum(crate::builtins::DEF_JOIN_ERROR, vec![]));
                self.analyzer
                    .model
                    .types
                    .intern(Ty::Enum(crate::builtins::DEF_RESULT, vec![t, join_error]))
            }
            Ty::Infer(_) => self.analyzer.model.types.fresh_infer(),
            _ => {
                self.emit(
                    codes::E0201,
                    nexa_diag::Stage::Type,
                    expr.span,
                    format!(
                        "cannot await a value of type `{}`",
                        self.analyzer.model.types.display(inner_ty)
                    ),
                    vec![],
                    vec!["`.await` requires a `Future<T>` or `Task<T>`".to_string()],
                );
                self.analyzer.model.types.fresh_infer()
            }
        };
        self.finish(expr, out, expected)
    }

    fn check_try(&mut self, expr: &Expr, inner: &Expr, expected: Option<TyId>) -> TyId {
        let inner_ty = self.check_expr(inner, None);
        let ret_ty = self
            .ret_ty
            .unwrap_or_else(|| self.analyzer.model.types.fresh_infer());
        match self.analyzer.model.types.deep_resolved(inner_ty) {
            Ty::Enum(def, args) if def == crate::builtins::DEF_OPTION => {
                let t = args
                    .first()
                    .copied()
                    .unwrap_or_else(|| self.analyzer.model.types.fresh_infer());
                // Enclosing must be Option<U> (or unconstrained).
                match self.analyzer.model.types.deep_resolved(ret_ty) {
                    Ty::Enum(rdef, rargs) if rdef == crate::builtins::DEF_OPTION => {
                        let u = rargs.first().copied().unwrap_or(t);
                        if !self.unify_quiet(u, t) {
                            // Copy payload: `Option<borrow T>` unwraps into
                            // `Option<T>` by copying through the borrow.
                            let td = auto_deref_ty(&mut self.analyzer.model.types, t);
                            if !(crate::ownership::is_copy(self.analyzer, td)
                                && self.unify_quiet(u, td))
                            {
                                self.unify(u, t, expr.span, "`?` operand");
                            }
                        }
                    }
                    Ty::Infer(_) => {
                        // Bind the return to Option<inner ok-type>.
                        self.unify(ret_ty, inner_ty, expr.span, "`?` context");
                    }
                    _ => {
                        self.emit(
                            codes::E0201,
                            nexa_diag::Stage::Type,
                            expr.span,
                            "`?` on `Option<T>` requires the enclosing function to return `Option<_>`",
                            vec![],
                            vec![],
                        );
                    }
                }
                self.finish(expr, t, expected)
            }
            Ty::Enum(def, args) if def == crate::builtins::DEF_RESULT => {
                let t = args
                    .first()
                    .copied()
                    .unwrap_or_else(|| self.analyzer.model.types.fresh_infer());
                let e = args.get(1).copied().unwrap_or(t);
                match self.analyzer.model.types.deep_resolved(ret_ty) {
                    Ty::Enum(rdef, rargs) if rdef == crate::builtins::DEF_RESULT => {
                        let re = rargs.get(1).copied().unwrap_or(e);
                        if !self.unify_quiet(re, e) {
                            let ed = auto_deref_ty(&mut self.analyzer.model.types, e);
                            if crate::ownership::is_copy(self.analyzer, ed)
                                && self.unify_quiet(re, ed)
                            {
                                // copied through the borrow
                            } else if let Some(from_sym) = self.find_unique_from_impl(e, re) {
                                self.analyzer
                                    .model
                                    .try_from_conversions
                                    .insert((expr.span.file, expr.id), from_sym);
                            } else {
                                self.emit(
                                codes::E0210,
                                nexa_diag::Stage::Type,
                                expr.span,
                                format!(
                                    "error type `{}` cannot be converted into `{}` with a unique `From` implementation",
                                    self.analyzer.model.types.display(e),
                                    self.analyzer.model.types.display(re)
                                ),
                                vec![],
                                vec!["implement `From` for the error conversion or make the error types match".to_string()],
                            );
                            }
                        }
                    }
                    Ty::Infer(_) => {
                        self.unify(ret_ty, inner_ty, expr.span, "`?` context");
                    }
                    _ => {
                        self.emit(
                            codes::E0201,
                            nexa_diag::Stage::Type,
                            expr.span,
                            "`?` on `Result<T, E>` requires the enclosing function to return `Result<_, _>`",
                            vec![],
                            vec![],
                        );
                    }
                }
                self.finish(expr, t, expected)
            }
            Ty::Infer(_) => {
                let ty = self.analyzer.model.types.fresh_infer();
                self.finish(expr, ty, expected)
            }
            _ => {
                self.emit(
                    codes::E0201,
                    nexa_diag::Stage::Type,
                    expr.span,
                    format!(
                        "`?` cannot be applied to `{}`",
                        self.analyzer.model.types.display(inner_ty)
                    ),
                    vec![],
                    vec!["`?` works on `Option<T>` and `Result<T, E>`".to_string()],
                );
                let ty = self.analyzer.model.types.fresh_infer();
                self.finish(expr, ty, expected)
            }
        }
    }

    /// Looks up a unique `impl From<src> for dst` returning its `from` method symbol.
    fn find_unique_from_impl(&mut self, src: TyId, dst: TyId) -> Option<SymbolId> {
        let impls = self.analyzer.model.impls.clone();
        let src_form = self.analyzer.model.types.deep_resolved(src);
        let dst_form = self.analyzer.model.types.deep_resolved(dst);
        let mut found = None;
        for imp in &impls {
            let Some((trait_def, trait_args)) = &imp.trait_ref else {
                continue;
            };
            if *trait_def != crate::builtins::TRAIT_FROM {
                continue;
            }
            if self.analyzer.model.types.deep_resolved(imp.self_ty) != dst_form {
                continue;
            }
            let Some(&arg) = trait_args.first() else {
                continue;
            };
            if self.analyzer.model.types.deep_resolved(arg) != src_form {
                continue;
            }
            let Some((sym, _, _)) = imp.methods.get("from") else {
                continue;
            };
            if found.is_some() {
                return None; // ambiguous
            }
            found = Some(*sym);
        }
        found
    }

    // -- control flow --------------------------------------------------------

    fn check_return(&mut self, expr: &Expr, value: Option<&Expr>) {
        let ret_ty = self
            .ret_ty
            .unwrap_or_else(|| self.analyzer.model.types.fresh_infer());
        match value {
            Some(value) => {
                let ty = self.check_expr(value, Some(ret_ty));
                self.unify(ret_ty, ty, value.span, "return value");
                self.check_return_origin(value, ret_ty, expr.span);
            }
            None => {
                let unit = self.analyzer.model.types.intern(Ty::Unit);
                if !self.unify_quiet(ret_ty, unit)
                    && !self.analyzer.model.types.is_unresolved_infer(ret_ty)
                {
                    self.emit(
                        codes::E0201,
                        nexa_diag::Stage::Type,
                        expr.span,
                        format!(
                            "return type `{}` requires a value",
                            self.analyzer.model.types.display(ret_ty)
                        ),
                        vec![],
                        vec![],
                    );
                }
            }
        }
    }

    /// Validates that a returned view does not escape a local (E0410) and
    /// tracks ambiguity across returns (E0411).
    pub(crate) fn check_return_origin(&mut self, value: &Expr, ret_ty: TyId, span: Span) {
        if !self.analyzer.model.types.is_view(ret_ty) {
            return;
        }
        let Some(origin) = self.expr_origin(value) else {
            // Temp/static origin: no ambiguity contribution.
            return;
        };
        if self.is_local_root(origin.root) {
            let name = self
                .analyzer
                .model
                .symbols
                .symbols()
                .get(origin.root.0 as usize)
                .map(|s| s.name.clone())
                .unwrap_or_else(|| "_".to_string());
            self.emit(
                codes::E0410,
                nexa_diag::Stage::Borrow,
                span,
                format!("cannot return a borrow of local `{name}`"),
                vec![],
                vec!["the local does not live long enough; return an owned value or borrow a parameter".to_string()],
            );
            return;
        }
        // Parameter-rooted: record for ambiguity analysis (E0411).
        if let Some((first_root, first_span)) = self.ret_origins.first().copied() {
            if first_root != origin.root {
                let ambiguous = (first_span, span);
                self.analysis.ret_origin = Some(RetOrigin::Ambiguous(ambiguous.0, ambiguous.1));
                self.emit(
                    codes::E0411,
                    nexa_diag::Stage::Borrow,
                    span,
                    "ambiguous return borrow: the result could borrow from multiple parameters",
                    vec![(first_span, "a different borrow returned here".to_string())],
                    vec!["return a borrow of exactly one parameter, or take ownership".to_string()],
                );
            }
        } else {
            self.ret_origins.push((origin.root, span));
            self.analysis.ret_origin = Some(RetOrigin::Place(origin));
        }
    }

    fn check_break(&mut self, expr: &Expr, value: Option<&Expr>) {
        if self.loop_depth == 0 {
            self.emit(
                codes::E0216,
                nexa_diag::Stage::Type,
                expr.span,
                "`break` outside of a loop",
                vec![],
                vec![],
            );
            if let Some(value) = value {
                self.check_expr(value, None);
            }
            return;
        }
        let in_value_loop = self
            .loop_stack
            .last()
            .map(|f| f.is_value_loop)
            .unwrap_or(false);
        match value {
            Some(value) => {
                if !in_value_loop {
                    self.emit(
                        codes::E0216,
                        nexa_diag::Stage::Type,
                        expr.span,
                        "`break` with a value is only allowed in `loop`",
                        vec![],
                        vec![
                            "use `loop { ... break; }` without a value outside value loops"
                                .to_string(),
                        ],
                    );
                }
                let ty = self.check_expr(value, None);
                if in_value_loop {
                    if let Some(frame) = self.loop_stack.last_mut() {
                        frame.break_values.push(ty);
                    }
                }
            }
            None => {
                if in_value_loop {
                    // A plain break produces no value: mark by pushing the
                    // loop's unit type (handled by unifying all markers).
                    let unit = self.analyzer.model.types.intern(Ty::Unit);
                    if let Some(frame) = self.loop_stack.last_mut() {
                        frame.break_values.push(unit);
                    }
                }
            }
        }
    }

    fn check_if(
        &mut self,
        expr: &Expr,
        condition: &Expr,
        then_branch: &Block,
        else_branch: &Option<nexa_ast::ElseBranch>,
        expected: Option<TyId>,
    ) -> TyId {
        let cond_raw = self.check_expr(condition, None);
        let cond_ty = auto_deref_ty(&mut self.analyzer.model.types, cond_raw);
        let bool_ty = self.analyzer.model.types.intern(Ty::Bool);
        self.unify(bool_ty, cond_ty, condition.span, "condition");

        let outer_diverged = self.diverged;
        let state_before = self.moved_state();

        let (then_ty, then_diverged) = {
            let r = self.check_block(then_branch, expected);
            (r.0, r.1)
        };
        let then_state = self.moved_state();

        let (else_ty, else_diverged, else_state) = match else_branch {
            Some(nexa_ast::ElseBranch::Block(block)) => {
                self.set_moved_state(state_before.clone());
                let r = self.check_block(block, expected);
                let state = self.moved_state();
                (Some(r.0), r.1, state)
            }
            Some(nexa_ast::ElseBranch::If(inner)) => {
                self.set_moved_state(state_before.clone());
                let ty = self.check_expr(inner, expected);
                let diverged = self.diverged;
                let state = self.moved_state();
                (Some(ty), diverged, state)
            }
            None => (None, false, state_before.clone()),
        };

        // Join: a place stays moved if any reachable branch leaves it moved.
        let joined = join_moved(&[then_state, else_state]);
        self.set_moved_state(joined);

        self.diverged = outer_diverged;
        match &else_ty {
            Some(else_ty) => {
                if then_diverged && else_diverged {
                    self.diverged = true;
                    return self.analyzer.model.types.intern(Ty::Never);
                }
                if then_diverged {
                    return *else_ty;
                }
                if else_diverged {
                    return then_ty;
                }
                self.unify(then_ty, *else_ty, expr.span, "branches");
                then_ty
            }
            None => {
                // No else branch: the value is unit; the branch may diverge
                // but the join is still reachable when the condition fails.
                self.analyzer.model.types.intern(Ty::Unit)
            }
        }
    }

    fn check_match(
        &mut self,
        expr: &Expr,
        scrutinee: &Expr,
        arms: &[MatchArm],
        expected: Option<TyId>,
    ) -> TyId {
        let outer_diverged = self.diverged;
        let scrut_raw = self.check_expr(scrutinee, None);
        // Keep the value type for pattern compatibility, but retain whether
        // the expression reaches that value through a shared/exclusive view.
        let scrut_ty = auto_deref_ty(&mut self.analyzer.model.types, scrut_raw);
        let borrow_mode = self.match_scrutinee_borrow_mode(scrutinee, scrut_raw);
        let scrut_origin = self.expr_origin(scrutinee);
        let state_before = self.moved_state();

        let mut result: Option<TyId> = None;
        let mut all_diverged = !arms.is_empty();
        let mut saw_irrefutable = false;
        let mut arm_states: Vec<Vec<Place>> = vec![state_before.clone()];

        for arm in arms {
            if saw_irrefutable && arm.guard.is_none() {
                self.emit_warning(
                    codes::W0210,
                    nexa_diag::Stage::Type,
                    arm.span,
                    "this match arm can never match",
                    vec!["an earlier arm already covers every value".to_string()],
                );
            }
            // Each arm starts from the pre-match state.
            self.set_moved_state(state_before.clone());
            self.diverged = false;

            let arm_scope = self
                .analyzer
                .model
                .symbols
                .new_scope(Some(self.scope), ScopeKind::Pattern);
            let saved_scope = self.scope;
            self.scope = arm_scope;
            self.declare_pattern_with_mode(
                &arm.pattern,
                scrut_ty,
                arm_scope,
                false,
                false,
                borrow_mode,
                scrut_origin.clone(),
            );
            if self.pattern_is_irrefutable(&arm.pattern) && arm.guard.is_none() {
                saw_irrefutable = true;
            }
            let binds_owned_value = self
                .pattern_binding_symbols(&arm.pattern)
                .iter()
                .any(|symbol| {
                    self.analysis
                        .local_types
                        .get(symbol)
                        .is_some_and(|ty| !crate::ownership::is_copy(self.analyzer, *ty))
                });
            let consumes_scrutinee = borrow_mode.is_none()
                && (binds_owned_value
                    || self.type_needs_drop(scrut_ty, &mut BTreeSet::new()));
            if let Some(guard) = &arm.guard {
                // Guards inspect an owned match's bindings by borrow. Restore
                // the consuming binding types before checking the arm body;
                // MIR commits the moves only on the guard-success edge.
                let borrowed_guard_bindings = if borrow_mode.is_none() {
                    self.temporarily_borrow_pattern_bindings(
                        &arm.pattern,
                        RefMode::Borrow,
                        scrut_origin.clone(),
                    )
                } else {
                    Vec::new()
                };
                let gty = self.check_expr(guard, None);
                self.restore_pattern_bindings(borrowed_guard_bindings);
                let bool_ty = self.analyzer.model.types.intern(Ty::Bool);
                self.unify(bool_ty, gty, guard.span, "guard");
            }
            if consumes_scrutinee
                && let Some(place) = self.expr_place(scrutinee, AccessKind::Read)
            {
                // Pattern-owned payloads are committed only after a guard
                // succeeds. A drop-free discriminant-only match keeps its
                // owner available; a drop-needing owned scrutinee is consumed
                // so each selected arm can discharge the remaining owner.
                self.record_move(place, scrutinee.span);
            }
            let body_ty = self.check_expr(&arm.body, expected);
            if !self.diverged {
                all_diverged = false;
            }
            arm_states.push(self.moved_state());
            match &result {
                None => result = Some(body_ty),
                Some(prev) => {
                    self.unify(*prev, body_ty, arm.span, "match arms");
                }
            }
            self.scope = saved_scope;
        }

        // Exhaustiveness (E0220).
        self.check_exhaustiveness(scrutinee, arms, scrut_ty, expr.span);

        // Join across arms plus the (defensive) fall-through path.
        let joined = join_moved(&arm_states);
        self.set_moved_state(joined);

        if all_diverged {
            self.diverged = true;
            return self.analyzer.model.types.intern(Ty::Never);
        }
        self.diverged = outer_diverged;
        result.unwrap_or_else(|| {
            self.emit(
                codes::E0220,
                nexa_diag::Stage::Type,
                expr.span,
                "match has no arms",
                vec![],
                vec![],
            );
            self.analyzer.model.types.intern(Ty::Unit)
        })
    }

    /// Whether a concrete type has an owned destructor path in the typed
    /// model. Generic/opaque types fail closed because their fields are not
    /// available at this stage; MIR resolves the instantiated layout later.
    fn type_needs_drop(&mut self, ty: TyId, visiting: &mut BTreeSet<TyId>) -> bool {
        let resolved_id = self.analyzer.model.types.resolve(ty);
        let resolved_ty = self.analyzer.model.types.deep_resolved(resolved_id);
        if !visiting.insert(resolved_id) {
            return true;
        }
        let result = match resolved_ty {
            Ty::String | Ty::Closure(_, _, _) | Ty::Future(_) | Ty::Foreign(_) | Ty::Param(_) => {
                true
            }
            Ty::Tuple(fields) => fields
                .into_iter()
                .any(|field| self.type_needs_drop(field, visiting)),
            Ty::Array(inner, _) => self.type_needs_drop(inner, visiting),
            Ty::Struct(def, args) | Ty::Enum(def, args) => {
                let Some(info) = self.analyzer.model.defs.get(&def).cloned() else {
                    visiting.remove(&resolved_id);
                    return true;
                };
                let has_drop_impl = self.analyzer.model.impls.iter().any(|implementation| {
                    implementation
                        .trait_ref
                        .as_ref()
                        .is_some_and(|(trait_def, _)| *trait_def == crate::builtins::TRAIT_DROP)
                        && matches!(
                            self.analyzer.model.types.deep_resolved(implementation.self_ty),
                            Ty::Struct(impl_def, _) | Ty::Enum(impl_def, _) if impl_def == def
                        )
                });
                if has_drop_impl || info.opaque {
                    true
                } else {
                    let substitutions = param_map(&self.analyzer.model, &info.generics, &args);
                    let mut needs_drop = info.fields.iter().any(|field| {
                        let field_ty = self.analyzer.model.types.subst(field.ty, &substitutions);
                        self.type_needs_drop(field_ty, visiting)
                    });
                    if !needs_drop {
                        needs_drop = info.variants.iter().any(|variant| {
                            variant.tuple.iter().any(|field| {
                                let field_ty =
                                    self.analyzer.model.types.subst(*field, &substitutions);
                                self.type_needs_drop(field_ty, visiting)
                            }) || variant.record.iter().any(|field| {
                                let field_ty =
                                    self.analyzer.model.types.subst(field.ty, &substitutions);
                                self.type_needs_drop(field_ty, visiting)
                            })
                        });
                    }
                    needs_drop
                }
            }
            Ty::Infer(_) => true,
            Ty::Bool
            | Ty::I8
            | Ty::I16
            | Ty::I32
            | Ty::I64
            | Ty::I128
            | Ty::Isize
            | Ty::U8
            | Ty::U16
            | Ty::U32
            | Ty::U64
            | Ty::U128
            | Ty::Usize
            | Ty::F32
            | Ty::F64
            | Ty::Char
            | Ty::Unit
            | Ty::Never
            | Ty::Str
            | Ty::Slice(_)
            | Ty::Reference(_, _)
            | Ty::Pointer(_, _)
            | Ty::Function(_, _) => false,
        };
        visiting.remove(&resolved_id);
        result
    }

    fn match_scrutinee_borrow_mode(&self, expr: &Expr, ty: TyId) -> Option<RefMode> {
        if let Ty::Reference(mode, _) = self.analyzer.model.types.deep_resolved(ty) {
            return Some(mode);
        }
        let base = match &expr.kind {
            ExprKind::Field { target, .. } | ExprKind::Index { target, .. } => Some(&**target),
            ExprKind::Unary {
                op: UnaryOp::Deref,
                expr: inner,
            } => Some(&**inner),
            _ => None,
        }?;
        let base_ty = self
            .analyzer
            .model
            .expr_types
            .get(&(base.span.file, base.id))
            .copied()?;
        self.match_scrutinee_borrow_mode(base, base_ty)
    }

    fn pattern_binding_symbols(&self, pattern: &Pattern) -> Vec<SymbolId> {
        let mut symbols = Vec::new();
        self.collect_pattern_binding_symbols(pattern, &mut symbols);
        symbols.sort();
        symbols.dedup();
        symbols
    }

    fn collect_pattern_binding_symbols(&self, pattern: &Pattern, out: &mut Vec<SymbolId>) {
        let key = (pattern.span.file, pattern.span.start.0, pattern.span.end.0);
        match &pattern.kind {
            PatternKind::Binding { .. } => {
                if let Some(symbol) = self.analyzer.model.pattern_bindings.get(&key) {
                    out.push(*symbol);
                }
            }
            PatternKind::Tuple(patterns) | PatternKind::Or(patterns) => {
                if let Some(first) = patterns.first()
                    && matches!(pattern.kind, PatternKind::Or(_))
                {
                    self.collect_pattern_binding_symbols(first, out);
                } else {
                    for sub in patterns {
                        self.collect_pattern_binding_symbols(sub, out);
                    }
                }
            }
            PatternKind::Path { payload, .. } => {
                for sub in payload {
                    self.collect_pattern_binding_symbols(sub, out);
                }
            }
            PatternKind::Struct { fields, .. } => {
                for field in fields {
                    if let Some(sub) = &field.pattern {
                        self.collect_pattern_binding_symbols(sub, out);
                    } else if let Some(symbol) = self
                        .analyzer
                        .model
                        .pattern_field_bindings
                        .get(&(key.0, key.1, key.2, field.name.clone()))
                    {
                        out.push(*symbol);
                    }
                }
            }
            PatternKind::Wildcard | PatternKind::Literal(_) | PatternKind::Error => {}
        }
    }

    fn temporarily_borrow_pattern_bindings(
        &mut self,
        pattern: &Pattern,
        mode: RefMode,
        origin: Option<Place>,
    ) -> Vec<(SymbolId, TyId, Option<Place>)> {
        let mut saved = Vec::new();
        for symbol in self.pattern_binding_symbols(pattern) {
            let Some(ty) = self.analysis.local_types.get(&symbol).copied() else {
                continue;
            };
            if crate::ownership::is_copy(self.analyzer, ty) {
                continue;
            }
            let borrowed_ty = self
                .analyzer
                .model
                .types
                .intern(Ty::Reference(mode, ty));
            let previous_origin = self.analysis.view_origins.get(&symbol).cloned();
            self.analysis.local_types.insert(symbol, borrowed_ty);
            if let Some(origin) = origin.clone() {
                self.analysis.view_origins.insert(symbol, origin);
            }
            saved.push((symbol, ty, previous_origin));
        }
        saved
    }

    fn restore_pattern_bindings(&mut self, saved: Vec<(SymbolId, TyId, Option<Place>)>) {
        for (symbol, ty, previous_origin) in saved.into_iter().rev() {
            self.analysis.local_types.insert(symbol, ty);
            match previous_origin {
                Some(origin) => {
                    self.analysis.view_origins.insert(symbol, origin);
                }
                None => {
                    self.analysis.view_origins.remove(&symbol);
                }
            }
        }
    }

    fn pattern_is_irrefutable(&self, pattern: &Pattern) -> bool {
        match &pattern.kind {
            PatternKind::Wildcard | PatternKind::Binding { .. } | PatternKind::Error => true,
            PatternKind::Tuple(patterns) => patterns.iter().all(|p| self.pattern_is_irrefutable(p)),
            PatternKind::Or(alternatives) => {
                alternatives.iter().all(|p| self.pattern_is_irrefutable(p))
            }
            _ => false,
        }
    }

    fn check_exhaustiveness(
        &mut self,
        scrutinee: &Expr,
        arms: &[MatchArm],
        scrut_ty: TyId,
        span: Span,
    ) {
        let pats: Vec<(&Pattern, bool)> = arms
            .iter()
            .map(|a| (&a.pattern, a.guard.is_some()))
            .collect();
        self.check_exhaustiveness_pats(scrutinee.span, &pats, scrut_ty, span);
    }

    /// Exhaustiveness core over `(pattern, has_guard)` pairs — shared by
    /// Core `match` and view `match` (9A.1.3), which only differ in how
    /// arms are checked, not in how coverage is computed.
    pub(crate) fn check_exhaustiveness_pats(
        &mut self,
        scrutinee_span: Span,
        pats: &[(&Pattern, bool)],
        scrut_ty: TyId,
        span: Span,
    ) {
        // Irrefutable arm (unguarded) covers everything.
        if pats
            .iter()
            .any(|(p, has_guard)| !*has_guard && self.pattern_is_irrefutable(p))
        {
            return;
        }
        let resolved = self.analyzer.model.types.deep_resolved(scrut_ty);
        match resolved {
            Ty::Enum(def, _) => {
                let info = self.analyzer.model.defs.get(&def).cloned();
                let Some(info) = info else { return };
                if info.variants.is_empty() {
                    return; // uninhabited: needs wildcard, handled below
                }
                let mut covered: BTreeSet<usize> = BTreeSet::new();
                for (pattern, has_guard) in pats {
                    if *has_guard {
                        continue;
                    }
                    if let Some(indices) = self.arm_variants(pattern, def) {
                        for (index, irrefutable) in indices {
                            if irrefutable {
                                covered.insert(index);
                            }
                        }
                    }
                }
                let missing: Vec<&str> = info
                    .variants
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| !covered.contains(i))
                    .map(|(_, v)| v.name.as_str())
                    .collect();
                if !missing.is_empty() {
                    self.emit(
                        codes::E0220,
                        nexa_diag::Stage::Type,
                        span,
                        format!(
                            "non-exhaustive match: missing variant(s) {}",
                            missing
                                .iter()
                                .map(|m| format!("`{m}`"))
                                .collect::<Vec<_>>()
                                .join(", ")
                        ),
                        vec![(scrutinee_span, "scrutinee here".to_string())],
                        vec!["add the missing arms or a `_` wildcard arm".to_string()],
                    );
                }
            }
            Ty::Bool => {
                let mut has_true = false;
                let mut has_false = false;
                for (pattern, has_guard) in pats {
                    if *has_guard {
                        continue;
                    }
                    if let PatternKind::Literal(Literal::Bool(b)) = &pattern.kind {
                        if *b {
                            has_true = true;
                        } else {
                            has_false = true;
                        }
                    }
                }
                if !has_true || !has_false {
                    self.emit(
                        codes::E0220,
                        nexa_diag::Stage::Type,
                        span,
                        "non-exhaustive match: both `true` and `false` arms (or a wildcard) are required",
                        vec![(scrutinee_span, "scrutinee here".to_string())],
                        vec![],
                    );
                }
            }
            Ty::Infer(_) => {
                // Unconstrained: cannot verify; emit E0202-style note later.
            }
            _ => {
                self.emit(
                    codes::E0220,
                    nexa_diag::Stage::Type,
                    span,
                    "non-exhaustive match: a wildcard `_` arm is required for this type",
                    vec![(scrutinee_span, "scrutinee here".to_string())],
                    vec![],
                );
            }
        }
    }

    /// Collects `(variant index, payload irrefutable)` pairs a pattern covers
    /// for the enum `def`.
    fn arm_variants(&self, pattern: &Pattern, def: DefId) -> Option<Vec<(usize, bool)>> {
        match &pattern.kind {
            PatternKind::Path { path, payload } => {
                let index = self.resolve_variant_offline(path, def)?;
                let info = self.analyzer.model.defs.get(&def)?;
                let variant = info.variants.get(index)?;
                let arity_ok = payload.len() == variant.tuple.len() + variant.record.len();
                let irrefutable =
                    arity_ok && payload.iter().all(|p| self.pattern_is_irrefutable(p));
                Some(vec![(index, irrefutable)])
            }
            PatternKind::Or(alternatives) => {
                let mut out = Vec::new();
                for alt in alternatives {
                    if let Some(found) = self.arm_variants(alt, def) {
                        out.extend(found);
                    }
                }
                Some(out)
            }
            _ => None,
        }
    }

    fn resolve_variant_offline(&self, path: &nexa_ast::Path, def: DefId) -> Option<usize> {
        let last = path.segments.last()?;
        if path.segments.len() == 1 {
            // Prelude variant constructors (`None`, `Some`, `Ok`, `Err`).
            let symbol = self
                .analyzer
                .model
                .symbols
                .lookup_in_module_chain(self.module, last)
                .or_else(|| self.analyzer.builtins.prelude.get(last).copied())?;
            let (edef, index) = *self.analyzer.builtins.variant_symbols.get(&symbol)?;
            if edef != def {
                return None;
            }
            return Some(index);
        }
        // Prefix must name the enum type.
        let name = &path.segments[path.segments.len() - 2];
        let symbol = self
            .analyzer
            .model
            .symbols
            .lookup_in_module_chain(self.module, name)
            .or_else(|| self.analyzer.builtins.prelude.get(name).copied())?;
        let enum_def = *self.analyzer.type_symbol_defs.get(&symbol)?;
        if enum_def != def {
            return None;
        }
        let info = self.analyzer.model.defs.get(&def)?;
        info.variant(last).map(|(index, _)| index)
    }

    fn check_while(&mut self, _expr: &Expr, condition: &Expr, body: &Block) {
        let pre = self.moved_state();
        let cond_raw = self.check_expr(condition, None);
        let cond_ty = auto_deref_ty(&mut self.analyzer.model.types, cond_raw);
        let bool_ty = self.analyzer.model.types.intern(Ty::Bool);
        self.unify(bool_ty, cond_ty, condition.span, "condition");

        self.loop_depth += 1;
        self.loop_stack.push(LoopFrame {
            is_value_loop: false,
            break_values: Vec::new(),
            stmt_start: self.stmt,
        });
        let _ = self.check_block(body, None);
        let end_state = self.moved_state();
        let frame = self.loop_stack.pop().expect("loop frame");
        self.loop_depth -= 1;

        // Second-iteration moves: places moved by the body and used in it.
        let new_moved: Vec<Place> = end_state
            .iter()
            .filter(|p| !pre.contains(p))
            .cloned()
            .collect();
        self.check_iteration_moves(&new_moved, frame.stmt_start, self.stmt);

        // After the loop: entry state joined with body-end and break states.
        let mut branches = vec![pre, end_state, self.moved_state()];
        branches.dedup();
        let joined = join_moved(&branches);
        self.set_moved_state(joined);
        let _ = frame;
    }

    fn check_loop(&mut self, expr: &Expr, body: &Block) -> TyId {
        let pre = self.moved_state();
        self.loop_depth += 1;
        self.loop_stack.push(LoopFrame {
            is_value_loop: true,
            break_values: Vec::new(),
            stmt_start: self.stmt,
        });
        let saved_diverged = self.diverged;
        self.diverged = false;
        let (_body_ty, body_diverged, _) = self.check_block(body, None);
        let end_state = self.moved_state();
        let frame = self.loop_stack.pop().expect("loop frame");
        self.loop_depth -= 1;
        self.diverged = saved_diverged;

        let new_moved: Vec<Place> = end_state
            .iter()
            .filter(|p| !pre.contains(p))
            .cloned()
            .collect();
        self.check_iteration_moves(&new_moved, frame.stmt_start, self.stmt);

        // Break states: `break` recorded its flow state at the break site;
        // conservatively join entry + body end + breaks (break states are
        // snapshots taken during the body walk, already included in
        // end_state ordering-wise).
        let branches = vec![pre.clone(), end_state];
        let joined = join_moved(&branches);
        self.set_moved_state(joined);

        if frame.break_values.is_empty() {
            // No value-producing breaks: the loop never produces a value.
            // A loop whose body diverges on every path also never finishes,
            // but `break` may still be reachable — keep Never only when the
            // body diverged and no breaks were seen.
            if body_diverged && self.diverged {
                self.diverged = true;
            }
            return self.analyzer.model.types.intern(Ty::Never);
        }
        // Unify all break values.
        let value = frame.break_values[0];
        for other in frame.break_values.iter().skip(1) {
            self.unify(value, *other, expr.span, "`break` values");
        }
        let _ = body_diverged;
        value
    }

    fn check_for(&mut self, _expr: &Expr, pattern: &Pattern, iterator: &Expr, body: &Block) {
        let pre = self.moved_state();
        let iter_ty = self.check_expr(iterator, None);
        let elem_ty = match self.analyzer.model.types.deep_resolved(iter_ty) {
            Ty::Struct(def, args) if def == crate::builtins::DEF_RANGE => args.first().copied(),
            Ty::Array(elem, _) | Ty::Slice(elem) => Some(elem),
            Ty::Struct(def, args) if def == crate::builtins::DEF_VEC => args.first().copied(),
            // `iter()`/`iter_mut()` adaptors (§4.7) yield views of the
            // element (`iter()` shared, `iter_mut()` exclusive).
            Ty::Struct(def, args)
                if def == crate::builtins::DEF_ITER
                    || def == crate::builtins::DEF_ITER_MUT =>
            {
                let elem = *args.first().unwrap_or(&iter_ty);
                let mode = if def == crate::builtins::DEF_ITER {
                    RefMode::Borrow
                } else {
                    RefMode::Mut
                };
                Some(self.analyzer.model.types.intern(Ty::Reference(mode, elem)))
            }
            Ty::Infer(_) => Some(self.analyzer.model.types.fresh_infer()),
            _ => None,
        };
        let elem_ty = match elem_ty {
            Some(ty) => ty,
            None => {
                self.emit(
                    codes::E0201,
                    nexa_diag::Stage::Type,
                    iterator.span,
                    format!(
                        "`{}` is not iterable",
                        self.analyzer.model.types.display(iter_ty)
                    ),
                    vec![],
                    vec!["`for` loops iterate over ranges, arrays, slices, and `Vec`".to_string()],
                );
                self.analyzer.model.types.fresh_infer()
            }
        };
        self.loop_depth += 1;
        self.loop_stack.push(LoopFrame {
            is_value_loop: false,
            break_values: Vec::new(),
            stmt_start: self.stmt,
        });
        let body_scope = self
            .analyzer
            .model
            .symbols
            .new_scope(Some(self.scope), ScopeKind::Block);
        let saved_scope = self.scope;
        self.scope = body_scope;
        self.declare_pattern(pattern, elem_ty, body_scope, false, false);
        let _ = self.check_block(body, None);
        self.scope = saved_scope;
        let end_state = self.moved_state();
        let frame = self.loop_stack.pop().expect("loop frame");
        self.loop_depth -= 1;

        let new_moved: Vec<Place> = end_state
            .iter()
            .filter(|p| !pre.contains(p))
            .cloned()
            .collect();
        self.check_iteration_moves(&new_moved, frame.stmt_start, self.stmt);

        let branches = vec![pre, end_state];
        let joined = join_moved(&branches);
        self.set_moved_state(joined);
    }

    /// Emits E0401 for uses inside the loop body of places that the body
    /// moves (the move would be live on a subsequent iteration).
    fn check_iteration_moves(&mut self, new_moved: &[Place], stmt_start: u32, stmt_end: u32) {
        if new_moved.is_empty() {
            return;
        }
        let accesses = self.analysis.accesses.clone();
        for access in accesses {
            if access.stmt <= stmt_start || access.stmt > stmt_end {
                continue;
            }
            if !matches!(
                access.kind,
                AccessKind::Read | AccessKind::Write | AccessKind::Move
            ) {
                continue;
            }
            for moved in new_moved {
                if is_prefix(moved, &access.place)
                    || (is_prefix(&access.place, moved) && moved != &access.place)
                {
                    let name = self
                        .analyzer
                        .model
                        .symbols
                        .symbols()
                        .get(access.place.root.0 as usize)
                        .map(|s| s.name.clone())
                        .unwrap_or_else(|| "_".to_string());
                    let _ = name;
                    self.emit(
                        codes::E0401,
                        nexa_diag::Stage::Borrow,
                        access.span,
                        "value moved in a previous iteration of the loop cannot be used again",
                        vec![],
                        vec!["re-initialize the value before reusing it in the loop".to_string()],
                    );
                    break;
                }
            }
        }
    }

    // -- closures ------------------------------------------------------------

    fn check_closure(
        &mut self,
        expr: &Expr,
        is_move: bool,
        params: &[ClosureParam],
        body: &ClosureBody,
        expected: Option<TyId>,
    ) -> TyId {
        // Contextual parameter types (peel a borrow-mode wrapper first:
        // builtin callable params are declared `borrow closure(...)`).
        let expected_form = expected.map(|e| {
            let mut form = self.analyzer.model.types.deep_resolved(e);
            if let Ty::Reference(_, inner) = form {
                form = self.analyzer.model.types.deep_resolved(inner);
            }
            form
        });
        let (expected_params, expected_ret) = match &expected_form {
            Some(Ty::Function(p, r)) => (Some(p.clone()), Some(*r)),
            Some(Ty::Closure(_, p, r)) => (Some(p.clone()), Some(*r)),
            _ => (None, None),
        };

        let closure_scope = self
            .analyzer
            .model
            .symbols
            .new_scope(Some(self.scope), ScopeKind::Closure);
        let saved_scope = self.scope;
        self.scope = closure_scope;
        self.closure_frames.push(BTreeSet::new());
        self.capture_frames.push(BTreeSet::new());
        // This closure is the target of a pending rule-H check (if any);
        // nested closures must not consume it.
        let handler_check = self.pending_handler_check.take();
        let saved_render_ctx = self.render_ctx;
        // Closure bodies are user code, not render context (§7.5/§7.6).
        self.render_ctx = false;

        let mut param_tys = Vec::with_capacity(params.len());
        for (index, param) in params.iter().enumerate() {
            let annotated = param.ty.as_ref().map(|t| {
                let module = self.module;
                self.resolve_type_in(t, module, self.scope, 0)
            });
            let expected_param = expected_params.as_ref().and_then(|p| p.get(index).copied());
            let ty = match annotated.or(expected_param) {
                Some(ty) => ty,
                None => self.analyzer.model.types.fresh_infer(),
            };
            param_tys.push(ty);
            self.declare_pattern(&param.pattern, ty, closure_scope, false, false);
        }

        let (body_ty, body_diverged) = match body {
            ClosureBody::Expression(inner) => {
                let ty = self.check_expr(inner, expected_ret);
                (ty, self.diverged)
            }
            ClosureBody::Block(block) => {
                let (ty, diverged, _) = self.check_block(block, expected_ret);
                (ty, diverged)
            }
        };
        self.diverged = false;

        let _declared = self.closure_frames.pop();
        let captures = self.capture_frames.pop().unwrap_or_default();
        // Rule H (§7.3): capture checks for handler closures — before
        // `apply_captures` takes the ownership of non-`Copy` captures, so
        // only in-body consumption triggers `E1017`.
        if let Some((event_span, _event_ty)) = handler_check {
            self.check_handler_captures(&captures, is_move, event_span);
        }
        self.apply_captures(&captures, is_move, expr.span);
        self.scope = saved_scope;
        self.render_ctx = saved_render_ctx;

        let _ = body_diverged;
        let (cid, closure_ty) = self.analyzer.model.types.new_closure(param_tys, body_ty);
        let _ = cid;
        closure_ty
    }

    /// Rule H capture checks for an escaping handler closure: views cannot
    /// be captured (`E0412`), a `move` capture rooted at a `borrow`
    /// parameter is a move-out (`E0410`), and a capture consumed in the
    /// body makes the handler one-shot (`E1017`).
    fn check_handler_captures(
        &mut self,
        captures: &BTreeSet<SymbolId>,
        is_move: bool,
        event_span: Span,
    ) {
        for &symbol in captures {
            let Some(ty) = self.analysis.local_types.get(&symbol).copied() else {
                continue;
            };
            let name = self
                .analyzer
                .model
                .symbols
                .symbol(symbol)
                .name
                .clone();
            // `State<T>` handles are Copy and are the normal captures —
            // even behind a borrow-mode property (`selected: State<..>`).
            let form = self.analyzer.model.types.deep_resolved(ty);
            let state_handle = match form {
                Ty::Struct(def, _) => def == crate::builtins::DEF_UI_STATE,
                Ty::Reference(_, inner) => matches!(
                    self.analyzer.model.types.deep_resolved(inner),
                    Ty::Struct(def, _) if def == crate::builtins::DEF_UI_STATE
                ),
                _ => false,
            };
            if state_handle {
                continue;
            }
            let borrow_param = self
                .analysis
                .sig
                .params
                .iter()
                .any(|p| p.symbol == symbol && p.mode == ParamMode::Borrow);
            let true_view = self.analyzer.model.types.is_view(ty);
            if is_move && borrow_param && (true_view || !crate::ownership::is_copy(self.analyzer, ty))
            {
                // A move out of a `borrow` parameter (X-08).
                self.emit(
                    codes::E0410,
                    nexa_diag::Stage::Type,
                    event_span,
                    format!(
                        "cannot move `{name}` out of a `borrow` parameter (declare `take {name}` or clone it)"
                    ),
                    vec![],
                    vec![],
                );
                continue;
            }
            if true_view {
                // Views (`str`, `&Vec<_>`, ...) cannot escape into a
                // handler, whatever the capture mode (X-07).
                self.emit(
                    codes::E0412,
                    nexa_diag::Stage::Type,
                    event_span,
                    format!(
                        "closure captures borrowed value `{name}` but escapes into `Handler::new`; capture must be owned (`move`) and `{name}` is a view"
                    ),
                    vec![],
                    vec![],
                );
                continue;
            }
            if is_move && !crate::ownership::is_copy(self.analyzer, ty) {
                // In-body consumption makes the handler one-shot (X-09):
                // the take-self move already recorded a moved blocker.
                let place = Place::local(symbol);
                if self.moved_blocker(&place).is_some() {
                    self.emit(
                        codes::E1017,
                        nexa_diag::Stage::Type,
                        event_span,
                        format!(
                            "event handler consumes its capture `{name}`; handlers must be callable repeatedly"
                        ),
                        vec![],
                        vec![],
                    );
                }
            } else if !is_move && !crate::ownership::is_copy(self.analyzer, ty) {
                // Non-`move` capture of a non-`Copy` value would be borrowed
                // for the handler's whole life (Core ADR-0004 rule 6).
                self.emit(
                    codes::E0412,
                    nexa_diag::Stage::Type,
                    event_span,
                    format!(
                        "closure captures borrowed value `{name}` but escapes into `Handler::new`; capture must be owned (`move`)"
                    ),
                    vec![],
                    vec![],
                );
            }
        }
    }

    /// Applies closure/async captures: `move` captures transfer ownership.
    fn apply_captures(&mut self, captures: &BTreeSet<SymbolId>, is_move: bool, span: Span) {
        for &symbol in captures {
            let Some(ty) = self.analysis.local_types.get(&symbol).copied() else {
                continue;
            };
            let place = Place::local(symbol);
            if is_move && !crate::ownership::is_copy(self.analyzer, ty) {
                if self.moved_blocker(&place).is_none() {
                    self.record_move(place, span);
                }
            } else if !is_move {
                // Shared borrow of the captured place for the closure's life.
                self.record_borrow(place, false, None);
            }
        }
    }

    /// Registers a capture when a local resolved inside a closure body.
    pub(crate) fn note_capture(&mut self, symbol: SymbolId) {
        if let Some(frame) = self.closure_frames.last_mut() {
            if !frame.contains(&symbol) {
                frame.insert(symbol);
                if let Some(captures) = self.capture_frames.last_mut() {
                    captures.insert(symbol);
                }
            }
        }
    }

    // -- struct literals -----------------------------------------------------

    fn check_struct_literal(
        &mut self,
        expr: &Expr,
        path: &nexa_ast::Path,
        fields: &[StructExprField],
        expected: Option<TyId>,
    ) -> TyId {
        let module = self.module;
        let scope = self.scope;
        let ty = self.resolve_type_in(
            &nexa_ast::Type {
                span: path.span,
                kind: TypeKind::Path(path.clone()),
            },
            module,
            scope,
            0,
        );
        // Generic args from expected type.
        let ty = match (expected, self.analyzer.model.types.deep_resolved(ty)) {
            (Some(exp), Ty::Struct(def, args))
                if args
                    .iter()
                    .any(|a| self.analyzer.model.types.is_unresolved_infer(*a)) =>
            {
                // Use the expected type's arguments when available.
                if let Ty::Struct(edef, eargs) = self.analyzer.model.types.deep_resolved(exp) {
                    if edef == def && eargs.len() == args.len() {
                        return self.check_struct_fields(expr, def, eargs, fields, path);
                    }
                }
                ty
            }
            _ => ty,
        };
        match self.analyzer.model.types.deep_resolved(ty) {
            Ty::Struct(def, args) => self.check_struct_fields(expr, def, args, fields, path),
            _ => {
                self.emit(
                    codes::E0201,
                    nexa_diag::Stage::Type,
                    path.span,
                    format!("`{}` is not a struct type", path.display_name()),
                    vec![],
                    vec![],
                );
                for field in fields {
                    self.check_expr(&field.value, None);
                }
                self.analyzer.model.types.fresh_infer()
            }
        }
    }

    fn check_struct_fields(
        &mut self,
        expr: &Expr,
        def: DefId,
        args: Vec<TyId>,
        fields: &[StructExprField],
        path: &nexa_ast::Path,
    ) -> TyId {
        let Some(info) = self.analyzer.model.defs.get(&def).cloned() else {
            for field in fields {
                self.check_expr(&field.value, None);
            }
            return self.analyzer.model.types.fresh_infer();
        };
        // Visibility of the struct: private types are usable only inside
        // their defining module; public types additionally require their
        // module chain to be reachable.
        let visible = if info.visibility == Visibility::Public {
            self.analyzer
                .model
                .symbols
                .module_visible(info.module, self.module)
        } else {
            info.module == self.module
        };
        if !visible {
            self.emit(
                codes::E0112,
                nexa_diag::Stage::Resolve,
                path.span,
                format!("struct `{}` is private", info.name),
                vec![],
                vec![],
            );
        }
        let map = param_map(&self.analyzer.model, &info.generics, &args);
        let mut seen: BTreeSet<String> = BTreeSet::new();
        for field in fields {
            if !seen.insert(field.name.clone()) {
                self.emit(
                    codes::E0102,
                    nexa_diag::Stage::Resolve,
                    field.value.span,
                    format!("field `{}` provided twice", field.name),
                    vec![],
                    vec![],
                );
            }
            match info.field(&field.name) {
                Some(field_info) => {
                    if field_info.visibility != Visibility::Public && info.module != self.module {
                        self.emit(
                            codes::E0112,
                            nexa_diag::Stage::Resolve,
                            field.value.span,
                            format!("field `{}` is private", field.name),
                            vec![],
                            vec![],
                        );
                    }
                    let fty = self.analyzer.model.types.subst(field_info.ty, &map);
                    let vty = self.check_expr(&field.value, Some(fty));
                    self.unify(fty, vty, field.value.span, "field");
                }
                None => {
                    self.emit(
                        codes::E0212,
                        nexa_diag::Stage::Type,
                        field.value.span,
                        format!("struct `{}` has no field `{}`", info.name, field.name),
                        vec![],
                        vec![],
                    );
                    self.check_expr(&field.value, None);
                }
            }
        }
        // Missing fields.
        let missing: Vec<&str> = info
            .fields
            .iter()
            .filter(|f| !seen.contains(&f.name))
            .map(|f| f.name.as_str())
            .collect();
        if !missing.is_empty() {
            self.emit(
                codes::E0212,
                nexa_diag::Stage::Type,
                expr.span,
                format!(
                    "missing field(s) {} in initializer of `{}`",
                    missing
                        .iter()
                        .map(|m| format!("`{m}`"))
                        .collect::<Vec<_>>()
                        .join(", "),
                    info.name
                ),
                vec![],
                vec![],
            );
        }
        ty_of_struct(self, def, args)
    }

    // -- unification ---------------------------------------------------------

    /// Unifies `expected` with `actual`, emitting E0201 on mismatch.
    pub(crate) fn unify(
        &mut self,
        expected: TyId,
        actual: TyId,
        span: Span,
        context: &str,
    ) -> bool {
        if self.unify_quiet(expected, actual) {
            return true;
        }
        let exp = self.analyzer.model.types.display(expected);
        let act = self.analyzer.model.types.display(actual);
        self.emit(
            codes::E0201,
            nexa_diag::Stage::Type,
            span,
            format!("{context}: expected `{exp}`, found `{act}`"),
            vec![],
            vec![],
        );
        false
    }

    /// Unification without diagnostics.
    pub(crate) fn unify_quiet(&mut self, expected: TyId, actual: TyId) -> bool {
        let interner = &mut self.analyzer.model.types;
        unify_inner(interner, expected, actual)
    }

    // -- finalization --------------------------------------------------------

    /// Defaults unconstrained inference variables and emits E0202 for
    /// remaining ambiguities.
    pub(crate) fn finalize_types(&mut self) {
        // Integer literal range checks.
        let literals = std::mem::take(&mut self.int_literals);
        for (ty, span, value) in literals {
            let resolved = self.analyzer.model.types.resolve(ty);
            if self.analyzer.model.types.is_int_infer(resolved) {
                let chosen = self.bind_default_int(resolved).unwrap_or(resolved);
                if !crate::types::int_fits(self.analyzer.model.types.ty(chosen), value) {
                    let name = self.analyzer.model.types.display(chosen);
                    self.emit(
                        codes::E0202,
                        nexa_diag::Stage::Type,
                        span,
                        format!("integer literal does not fit in `{name}`"),
                        vec![],
                        vec![],
                    );
                }
            } else if matches!(self.analyzer.model.types.ty(resolved), Ty::Infer(_)) {
                // Unresolved non-int constraint.
                self.emit(
                    codes::E0202,
                    nexa_diag::Stage::Type,
                    span,
                    "integer literal is too large for any integer type",
                    vec![],
                    vec![],
                );
            } else if self.analyzer.model.types.is_int(resolved) {
                if !crate::types::int_fits(self.analyzer.model.types.ty(resolved), value) {
                    let name = self.analyzer.model.types.display(resolved);
                    self.emit(
                        codes::E0202,
                        nexa_diag::Stage::Type,
                        span,
                        format!("integer literal does not fit in `{name}`"),
                        vec![],
                        vec![],
                    );
                }
            }
        }

        // Default any remaining unconstrained float literals to F64.
        let floats = std::mem::take(&mut self.float_literals);
        for ty in floats {
            let resolved = self.analyzer.model.types.resolve(ty);
            if self.analyzer.model.types.is_float_infer(resolved) {
                if let Ty::Infer(infer) = *self.analyzer.model.types.ty(resolved) {
                    let f64_ty = self.analyzer.model.types.intern(Ty::F64);
                    self.analyzer.model.types.bind_infer(infer, f64_ty);
                }
            }
        }

        // Default or report every local binding type.
        let locals: Vec<(SymbolId, TyId)> = self
            .analysis
            .local_types
            .iter()
            .map(|(k, v)| (*k, *v))
            .collect();
        for (symbol, ty) in locals {
            let span = self.declared_at.get(&symbol).copied().unwrap_or_default();
            let defaulted = self.default_ty_with_name(ty, span, symbol);
            self.analysis.local_types.insert(symbol, defaulted);
        }

        // Closure types embedded in locals: default their parameters/results
        // too.
        let locals: Vec<(SymbolId, TyId)> = self
            .analysis
            .local_types
            .iter()
            .map(|(k, v)| (*k, *v))
            .collect();
        for (symbol, ty) in locals {
            let span = self.declared_at.get(&symbol).copied().unwrap_or_default();
            self.default_nested(ty, span, symbol);
        }
    }

    fn bind_default_int(&mut self, resolved: TyId) -> Option<TyId> {
        if !self.analyzer.model.types.is_int_infer(resolved) {
            return None;
        }
        let candidates = self
            .analyzer
            .model
            .types
            .int_constraints(resolved)
            .map(|c| c.candidates.clone())
            .unwrap_or_default();
        let chosen = pick_default_int(&candidates);
        let chosen_ty = self.analyzer.model.types.intern(chosen);
        if let Ty::Infer(infer) = *self.analyzer.model.types.ty(resolved) {
            self.analyzer.model.types.bind_infer(infer, chosen_ty);
        }
        Some(chosen_ty)
    }

    fn default_ty(&mut self, ty: TyId, span: Span) -> TyId {
        self.default_ty_inner(ty, span, None)
    }

    fn default_ty_with_name(&mut self, ty: TyId, span: Span, symbol: SymbolId) -> TyId {
        self.default_ty_inner(ty, span, Some(symbol))
    }

    fn default_ty_inner(&mut self, ty: TyId, span: Span, symbol: Option<SymbolId>) -> TyId {
        let mut infers = Vec::new();
        self.analyzer.model.types.collect_infers(ty, &mut infers);
        for infer_ty in infers {
            let resolved = self.analyzer.model.types.resolve(infer_ty);
            if !self.analyzer.model.types.is_unresolved_infer(resolved) {
                continue;
            }
            if self.analyzer.model.types.is_int_infer(resolved) {
                self.bind_default_int(resolved);
                continue;
            }
            if self.analyzer.model.types.is_float_infer(resolved) {
                if let Ty::Infer(infer) = *self.analyzer.model.types.ty(resolved) {
                    let f64_ty = self.analyzer.model.types.intern(Ty::F64);
                    self.analyzer.model.types.bind_infer(infer, f64_ty);
                }
                continue;
            }
            if self.analyzer.model.types.is_bytes_infer(resolved) {
                continue;
            }
            // Unconstrained: E0202.
            let name = match symbol {
                Some(symbol) => self
                    .analyzer
                    .model
                    .symbols
                    .symbols()
                    .get(symbol.0 as usize)
                    .map(|s| format!("`{}`", s.name))
                    .unwrap_or_else(|| "value".to_string()),
                None => "value".to_string(),
            };
            self.emit(
                codes::E0202,
                nexa_diag::Stage::Type,
                span,
                format!("cannot infer the type of {name}"),
                vec![],
                vec!["add a type annotation to establish the type".to_string()],
            );
        }
        ty
    }

    /// Defaults inference variables nested inside closures/containers.
    fn default_nested(&mut self, ty: TyId, span: Span, symbol: SymbolId) {
        match self.analyzer.model.types.deep_resolved(ty) {
            Ty::Closure(_, params, ret) => {
                for p in params {
                    self.default_ty_inner(p, span, Some(symbol));
                }
                self.default_ty_inner(ret, span, Some(symbol));
            }
            Ty::Function(params, ret) => {
                for p in params {
                    self.default_ty_inner(p, span, Some(symbol));
                }
                self.default_ty_inner(ret, span, Some(symbol));
            }
            Ty::Struct(_, args) | Ty::Enum(_, args) => {
                for a in args {
                    self.default_ty_inner(a, span, Some(symbol));
                }
            }
            Ty::Tuple(elems) => {
                for e in elems {
                    self.default_ty_inner(e, span, Some(symbol));
                }
            }
            _ => {}
        }
    }

    // -- places --------------------------------------------------------------

    /// Computes the place an expression refers to (without recording).
    pub(crate) fn expr_place(&mut self, expr: &Expr, kind: AccessKind) -> Option<Place> {
        match &expr.kind {
            ExprKind::Path(_) => {
                let res = self
                    .analyzer
                    .model
                    .resolutions
                    .get(&(expr.span.file, expr.id))
                    .cloned()?;
                match res {
                    Res::Local(symbol) => {
                        let is_capture = self
                            .closure_frames
                            .last()
                            .is_some_and(|frame| !frame.contains(&symbol));
                        if is_capture {
                            // Reading an outer local inside a closure:
                            // it is a capture.
                            self.note_capture(symbol);
                        }
                        Some(Place::local(symbol))
                    }
                    _ => None,
                }
            }
            ExprKind::Field { target, field } => {
                let mut place = self.expr_place(target, kind)?;
                place.fields.push(field.clone());
                Some(place)
            }
            ExprKind::Index { target, .. } => {
                let mut place = self.expr_place(target, kind)?;
                place.fields.push("[]".to_string());
                Some(place)
            }
            ExprKind::Unary {
                op: UnaryOp::Deref,
                expr: inner,
            } => {
                let mut place = self.expr_place(inner, kind)?;
                place.fields.push("*".to_string());
                Some(place)
            }
            _ => None,
        }
    }

    /// Origin of a (possibly view-typed) value rooted at a place.
    pub(crate) fn expr_origin(&mut self, expr: &Expr) -> Option<Place> {
        match &expr.kind {
            ExprKind::Path(_) => {
                if let Some(Res::Local(symbol)) = self
                    .analyzer
                    .model
                    .resolutions
                    .get(&(expr.span.file, expr.id))
                    .cloned()
                    && let Some(origin) = self.analysis.view_origins.get(&symbol)
                {
                    return Some(origin.clone());
                }
                self.expr_place(expr, AccessKind::Read)
            }
            ExprKind::Field { target, field } => {
                if let Some(mut origin) = self.expr_origin(target) {
                    origin.fields.push(field.clone());
                    Some(origin)
                } else {
                    self.expr_place(expr, AccessKind::Read)
                }
            }
            ExprKind::Index { target, .. } => {
                if let Some(mut origin) = self.expr_origin(target) {
                    origin.fields.push("[]".to_string());
                    Some(origin)
                } else {
                    self.expr_place(expr, AccessKind::Read)
                }
            }
            ExprKind::Unary {
                op: UnaryOp::Deref,
                expr: inner,
            } => {
                if let Some(mut origin) = self.expr_origin(inner) {
                    origin.fields.push("*".to_string());
                    Some(origin)
                } else {
                    self.expr_place(expr, AccessKind::Read)
                }
            }
            ExprKind::Try(inner) => self.expr_origin(inner),
            ExprKind::Match { arms, .. } => {
                let mut origins = arms
                    .iter()
                    .filter_map(|arm| self.expr_origin(&arm.body));
                let first = origins.next()?;
                origins.all(|origin| origin.root == first.root).then_some(first)
            }
            ExprKind::Call { callee, .. } => match &callee.kind {
                // Method call `x.f(..)`: view-returning methods root the
                // result at the receiver place.
                ExprKind::Field { target, .. } => self.expr_origin(target),
                _ => None,
            },
            _ => None,
        }
    }

    // -- type resolution convenience ----------------------------------------

    pub(crate) fn resolve_type_in(
        &mut self,
        ty: &nexa_ast::Type,
        module: ModuleId,
        scope: ScopeId,
        unit: usize,
    ) -> TyId {
        let _ = scope;
        let generics = self
            .analyzer
            .model
            .signatures
            .get(&self.fn_symbol)
            .map(|s| s.generics.clone())
            .unwrap_or_default();
        let gs = crate::resolve::GenericScope::with_generics(&self.analyzer.model.types, &generics);
        self.analyzer.resolve_type(ty, module, &gs, unit)
    }

    // -- field access --------------------------------------------------------

    fn field_ty(&mut self, target_ty: TyId, field: &str, span: Span) -> Option<TyId> {
        // Auto-deref through references and ownership containers.
        let mut current = target_ty;
        for _ in 0..16 {
            match self.analyzer.model.types.deep_resolved(current) {
                Ty::Reference(_, inner) => current = inner,
                Ty::Infer(_) => {
                    // Constrained later; be lenient.
                    return Some(self.analyzer.model.types.fresh_infer());
                }
                Ty::Struct(def, args) => {
                    let info = self.analyzer.model.defs.get(&def).cloned()?;
                    if let Some(fi) = info.field(field) {
                        let map = param_map(&self.analyzer.model, &info.generics, &args);
                        return Some(self.analyzer.model.types.subst(fi.ty, &map));
                    }
                    if field.parse::<usize>().is_ok() {
                        // Tuple-struct field access is not supported; report.
                        self.emit(
                            codes::E0212,
                            nexa_diag::Stage::Type,
                            span,
                            format!("struct `{}` has no field `{}`", info.name, field),
                            vec![],
                            vec![],
                        );
                        return None;
                    }
                    // Ownership containers deref to their pointee.
                    if let Some(inner) = self.container_deref(def, &args) {
                        current = inner;
                        continue;
                    }
                    self.emit(
                        codes::E0212,
                        nexa_diag::Stage::Type,
                        span,
                        format!("struct `{}` has no field `{}`", info.name, field),
                        vec![],
                        vec![],
                    );
                    return None;
                }
                Ty::Tuple(elems) => {
                    if let Ok(index) = field.parse::<usize>() {
                        if let Some(elem) = elems.get(index) {
                            return Some(*elem);
                        }
                    }
                    self.emit(
                        codes::E0212,
                        nexa_diag::Stage::Type,
                        span,
                        format!("tuple has no field `{field}`"),
                        vec![],
                        vec![],
                    );
                    return None;
                }
                other => {
                    let shown = self.analyzer.model.types.display(current);
                    let _ = other;
                    self.emit(
                        codes::E0212,
                        nexa_diag::Stage::Type,
                        span,
                        format!("type `{shown}` has no field `{field}`"),
                        vec![],
                        vec![],
                    );
                    return None;
                }
            }
        }
        None
    }

    fn container_deref(&self, def: DefId, args: &[TyId]) -> Option<TyId> {
        use crate::builtins::*;
        const CONTAINERS: [DefId; 7] = [
            DEF_BOX,
            DEF_SHARED,
            DEF_LOCAL_SHARED,
            DEF_WEAK,
            DEF_REF_CELL,
            DEF_LOCAL_CELL,
            DEF_LOCK_GUARD,
        ];
        if CONTAINERS.contains(&def) {
            args.first().copied()
        } else {
            None
        }
    }
}

// ---------------------------------------------------------------------------
// Free helpers
// ---------------------------------------------------------------------------

/// Receiver candidates for method lookup: the type itself, then layers
/// peeled through references and ownership containers.
fn deref_candidates(checker: &mut FnChecker<'_, '_>, ty: TyId) -> Vec<TyId> {
    let mut out = vec![ty];
    let mut current = ty;
    for _ in 0..16 {
        match checker.analyzer.model.types.deep_resolved(current) {
            Ty::Reference(_, inner) => {
                current = inner;
                out.push(current);
            }
            Ty::Struct(def, args) => match checker.container_deref(def, &args) {
                Some(inner) => {
                    current = inner;
                    out.push(current);
                }
                None => break,
            },
            Ty::Infer(_) => break,
            _ => break,
        }
    }
    // `String` methods also include `str` methods.
    if matches!(checker.analyzer.model.types.deep_resolved(ty), Ty::String) {
        let str_ty = checker.analyzer.model.types.intern(Ty::Str);
        if !out.contains(&str_ty) {
            out.push(str_ty);
        }
    }
    out
}

/// Auto-deref: peels reference layers for operator operands, indices,
/// assignment values, and match scrutinees.
fn auto_deref_ty(interner: &mut crate::types::TypeInterner, ty: TyId) -> TyId {
    let mut current = ty;
    for _ in 0..8 {
        match interner.deep_resolved(current) {
            Ty::Reference(_, inner) => current = inner,
            _ => break,
        }
    }
    current
}

fn is_prefix(prefix: &Place, other: &Place) -> bool {
    prefix.root == other.root && other.fields.starts_with(&prefix.fields)
}

/// Joins moved sets across branches: a place stays moved if it is moved on
/// any path reaching the join (intersection of initialized sets).
fn join_moved(branches: &[Vec<Place>]) -> Vec<Place> {
    let mut out: Vec<Place> = Vec::new();
    for branch in branches {
        for place in branch {
            if !out.contains(place) {
                out.push(place.clone());
            }
        }
    }
    out.sort();
    out.dedup();
    out
}

fn pick_default_int(candidates: &[Ty]) -> Ty {
    if candidates.is_empty() {
        return Ty::I32;
    }
    for preferred in [Ty::I32, Ty::I64, Ty::U32, Ty::Usize, Ty::Isize] {
        if candidates.contains(&preferred) {
            return preferred;
        }
    }
    candidates[0].clone()
}

fn param_map(
    _model: &crate::model::SemanticModel,
    generics: &[ParamId],
    args: &[TyId],
) -> BTreeMap<ParamId, TyId> {
    let mut map = BTreeMap::new();
    for (param, arg) in generics.iter().zip(args.iter()) {
        map.insert(*param, *arg);
    }
    map
}

fn param_map_defs(
    model: &crate::model::SemanticModel,
    def: DefId,
    args: &[TyId],
) -> BTreeMap<ParamId, TyId> {
    let generics = model
        .defs
        .get(&def)
        .map(|d| d.generics.clone())
        .unwrap_or_default();
    param_map(model, &generics, args)
}

fn ty_of_struct(checker: &mut FnChecker<'_, '_>, def: DefId, args: Vec<TyId>) -> TyId {
    let kind = checker
        .analyzer
        .model
        .defs
        .get(&def)
        .map(|d| d.kind)
        .unwrap_or(crate::model::NominalKind::Struct);
    match kind {
        crate::model::NominalKind::Enum => checker.analyzer.model.types.intern(Ty::Enum(def, args)),
        crate::model::NominalKind::Struct => {
            checker.analyzer.model.types.intern(Ty::Struct(def, args))
        }
    }
}

fn variant_of_res(res: &Res) -> Option<(DefId, usize)> {
    match res {
        Res::Variant(def, index) | Res::BuiltinVariant(def, index) => Some((*def, *index)),
        _ => None,
    }
}

fn byte_string_len(raw: &str) -> usize {
    let inner = raw
        .strip_prefix("b\"")
        .and_then(|s| s.strip_suffix('"'))
        .unwrap_or("");
    // Count escapes conservatively as one byte each.
    let mut count = 0usize;
    let mut chars = inner.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            match chars.next() {
                Some('n') | Some('r') | Some('t') | Some('0') | Some('\\') | Some('"') => {
                    count += 1;
                }
                Some('x') => {
                    let _ = chars.next();
                    let _ = chars.next();
                    count += 1;
                }
                Some('u') => {
                    for _ in 0..4 {
                        chars.next();
                    }
                    count += 4;
                }
                Some(_) => count += 1,
                None => count += 1,
            }
        } else {
            count += ch.len_utf8();
        }
    }
    count
}

/// Structural unification (no diagnostics).
fn unify_inner(interner: &mut crate::types::TypeInterner, expected: TyId, actual: TyId) -> bool {
    if expected == actual {
        return true;
    }
    let a = interner.resolve(expected);
    let b = interner.resolve(actual);
    if a == b {
        return true;
    }
    // Never unifies with everything (divergence).
    if matches!(interner.ty(a), Ty::Never) || matches!(interner.ty(b), Ty::Never) {
        return true;
    }
    let a_form = interner.ty(a).clone();
    let b_form = interner.ty(b).clone();

    // `str` erases with `borrow str` (post-binding forms).
    let str_id = interner.intern(Ty::Str);
    if let Ty::Reference(_, inner) = &b_form {
        if matches!(a_form, Ty::Str) && interner.resolve(*inner) == interner.resolve(str_id) {
            return true;
        }
    }
    if let Ty::Reference(_, inner) = &a_form {
        if matches!(b_form, Ty::Str) && interner.resolve(*inner) == interner.resolve(str_id) {
            return true;
        }
    }

    match (&a_form, &b_form) {
        (Ty::Infer(infer), _) => bind_into(interner, a, b, *infer),
        (_, Ty::Infer(infer)) => bind_into(interner, b, a, *infer),
        (Ty::Closure(_, ap, ar), Ty::Function(bp, br))
        | (Ty::Function(ap, ar), Ty::Closure(_, bp, br)) => {
            ap.len() == bp.len()
                && ap
                    .iter()
                    .zip(bp.iter())
                    .all(|(x, y)| unify_inner(interner, *x, *y))
                && unify_inner(interner, *ar, *br)
        }
        (Ty::Tuple(ae), Ty::Tuple(be)) => {
            ae.len() == be.len()
                && ae
                    .iter()
                    .zip(be.iter())
                    .all(|(x, y)| unify_inner(interner, *x, *y))
        }
        (Ty::Array(ae, al), Ty::Array(be, bl)) => al == bl && unify_inner(interner, *ae, *be),
        (Ty::Slice(ae), Ty::Slice(be)) => unify_inner(interner, *ae, *be),
        (Ty::Reference(am, ai), Ty::Reference(bm, bi)) => {
            am == bm && unify_inner(interner, *ai, *bi)
        }
        // `*mut T` is usable where `*const T` is expected: dropping write
        // permission is safe and is exactly what C's implicit
        // `T * -> const T *` conversion does at the FFI boundary. The reverse
        // is never allowed, and two `*mut`/two `*const` still unify exactly.
        (Ty::Pointer(em, ei), Ty::Pointer(am, ai)) => {
            (!*em || *am) && unify_inner(interner, *ei, *ai)
        }
        (Ty::Function(ap, ar), Ty::Function(bp, br)) => {
            ap.len() == bp.len()
                && ap
                    .iter()
                    .zip(bp.iter())
                    .all(|(x, y)| unify_inner(interner, *x, *y))
                && unify_inner(interner, *ar, *br)
        }
        // Structural closure unification: required by the UI handler rule H
        // (9A.1.3), where an expected `|E| -> ()` shape must accept the
        // closure the checker builds for the argument.
        (Ty::Closure(_, ap, ar), Ty::Closure(_, bp, br)) => {
            ap.len() == bp.len()
                && ap
                    .iter()
                    .zip(bp.iter())
                    .all(|(x, y)| unify_inner(interner, *x, *y))
                && unify_inner(interner, *ar, *br)
        }
        (Ty::Struct(ad, aa), Ty::Struct(bd, ba)) | (Ty::Enum(ad, aa), Ty::Enum(bd, ba)) => {
            ad == bd
                && aa.len() == ba.len()
                && aa
                    .iter()
                    .zip(ba.iter())
                    .all(|(x, y)| unify_inner(interner, *x, *y))
        }
        (Ty::Future(ai), Ty::Future(bi)) => unify_inner(interner, *ai, *bi),
        (Ty::Param(x), Ty::Param(y)) => x == y,
        _ => false,
    }
}

fn bind_into(
    interner: &mut crate::types::TypeInterner,
    infer_id_ty: TyId,
    other: TyId,
    infer: crate::types::InferId,
) -> bool {
    let other_resolved = interner.resolve(other);
    let other_form = interner.ty(other_resolved).clone();
    if other_form == interner.ty(infer_id_ty).clone() {
        return true;
    }
    // Occurs check.
    let mut seen = Vec::new();
    interner.collect_infers(other_resolved, &mut seen);
    if seen.contains(&infer_id_ty) {
        return false;
    }
    // Integer constraint handling.
    if interner.is_int_infer(infer_id_ty) {
        match &other_form {
            Ty::Infer(_) => {
                // union handled by caller path: bind without restriction.
            }
            ty if interner_matches_int(ty) => {
                interner.restrict_int_infer(infer, ty.clone());
            }
            _ => return false,
        }
    } else if interner.is_float_infer(infer_id_ty) {
        if !matches!(other_form, Ty::Infer(_) | Ty::F32 | Ty::F64) {
            return false;
        }
    } else if interner.is_bytes_infer(infer_id_ty) {
        if !matches!(other_form, Ty::Infer(_) | Ty::Array(_, _)) {
            return false;
        }
    }
    if let Ty::Infer(other_infer) = other_form.clone() {
        // Unify two inference variables.
        interner.union_infers(infer, other_infer);
        return true;
    }
    interner.bind_infer(infer, other_resolved);
    true
}

fn interner_matches_int(ty: &Ty) -> bool {
    matches!(
        ty,
        Ty::I8
            | Ty::I16
            | Ty::I32
            | Ty::I64
            | Ty::I128
            | Ty::Isize
            | Ty::U8
            | Ty::U16
            | Ty::U32
            | Ty::U64
            | Ty::U128
            | Ty::Usize
    )
}
