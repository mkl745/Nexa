//! UI semantic analysis (9A.1.3): component bodies, elements, state,
//! hooks, and the element-site rules of `docs/ui/UI_LANGUAGE.md` §4.2
//! (rules H/O), §7 (state/handlers), and §9.4 (view constructs).
//!
//! This is a child module of [`super`] so it can drive [`FnChecker`]'s
//! private machinery (scopes, declarations, moves) directly.

use std::collections::BTreeSet;

use nexa_ast::{
    ComponentBody, Element, HookDecl, HookKind, StateDecl, ViewArmBody, ViewBlock,
    ViewElseBranch, ViewEmbed, ViewEntry, ViewFor, ViewIf, ViewMatch, ViewNode,
};

use crate::Analyzer;
use crate::builtins::{
    DEF_ITER, DEF_ITER_MUT, DEF_OPTION, DEF_RANGE, DEF_UI_HANDLER, DEF_UI_KEY, DEF_UI_NODE,
    DEF_VEC, TRAIT_FROM,
};
use crate::diag_codes as codes;
use crate::model::{AccessKind, Place, Res};
use crate::symbols::{ScopeKind, SymbolId};
use crate::types::{Ty, TyId};

use super::FnChecker;

/// Checks every collected component body (9A.1.3) in declaration order —
/// after [`super::check_bodies`] so helper functions already carry their
/// analysis when referenced from views.
pub(crate) fn check_components(analyzer: &mut Analyzer<'_>) {
    let symbols: Vec<SymbolId> = analyzer.model.components.keys().copied().collect();
    for symbol in symbols {
        if analyzer.model.components[&symbol].builtin {
            continue;
        }
        let mut checker = FnChecker::new(analyzer, symbol);
        checker.check_component_body(symbol);
        checker.finalize_types();
        checker.ownership_post_pass();
        let analysis = std::mem::take(&mut checker.analysis);
        checker.analyzer.model.functions.insert(symbol, analysis);
    }
}

impl<'a, 'b> FnChecker<'a, 'b> {
    /// Checks one component: properties, state, member lets, hooks, and
    /// the view (§9.4/§9.6).
    fn check_component_body(&mut self, symbol: SymbolId) {
        let entry = match self.analyzer.fns.get(&symbol) {
            Some(entry) => entry.clone(),
            None => return,
        };
        let component = match self
            .analyzer
            .model
            .components
            .get(&symbol)
            .and_then(|info| info.decl.clone())
        {
            Some(component) => component,
            None => return,
        };
        let name = self.analyzer.model.symbols.symbol(symbol).name.clone();
        self.current_component = Some((entry.span, name.clone()));
        // The component's signature is in scope for capture checks (E0410).
        let sig = self.analyzer.model.signatures.get(&symbol).cloned();
        if let Some(sig) = &sig {
            self.analysis.sig = sig.clone();
        }
        self.render_ctx = true;
        self.component_context = true;

        // Reuse the declaration-phase scope: property parameters were
        // declared there (`declare_params`), and `analysis.sig` carries the
        // same symbols — capture checks (E0410) match on them.
        let scope = entry.scope;
        self.scope = scope;
        if let Some(sig) = &sig {
            for p in &sig.params {
                self.analysis.local_types.insert(p.symbol, p.ty);
                self.analysis.mutable.insert(p.symbol, false);
                self.mutable.insert(p.symbol, false);
                self.declared_at.insert(p.symbol, entry.span);
            }
        }

        // Duplicate hook kind (E1016).
        let mut seen_hooks: Vec<HookKind> = Vec::new();
        let hook_decls: Vec<HookDecl> = match &component.body {
            ComponentBody::Full(full) => full
                .members
                .iter()
                .filter_map(|member| match member {
                    nexa_ast::ComponentMember::Hook(hook) => Some(hook.clone()),
                    _ => None,
                })
                .collect(),
            ComponentBody::Short(_) => Vec::new(),
        };
        for hook in &hook_decls {
            if seen_hooks.contains(&hook.kind) {
                self.emit(
                    codes::E1016,
                    nexa_diag::Stage::Type,
                    hook.span,
                    format!("duplicate `{}` hook", hook_label(hook.kind)),
                    vec![],
                    vec!["each hook kind may appear at most once per component".to_string()],
                );
            } else {
                seen_hooks.push(hook.kind);
            }
        }

        if let ComponentBody::Full(full) = &component.body {
            for member in &full.members {
                match member {
                    nexa_ast::ComponentMember::State(state) => self.check_state_decl(state),
                    nexa_ast::ComponentMember::Let(stmt) => self.check_stmt(stmt),
                    nexa_ast::ComponentMember::Hook(hook) => self.check_hook_body(hook),
                }
            }
            self.check_view_block(&full.view);
        } else if let ComponentBody::Short(node) = &component.body {
            self.check_view_node(node);
        }

        self.current_component = None;
    }

    /// `state name [: T] = init` — type/init check, owned-type rule
    /// (E1018), and the `ui::State<T>` slot binding (§7.1/§9.6).
    fn check_state_decl(&mut self, state: &StateDecl) {
        let expected = state.ty.as_ref().map(|t| {
            let module = self.module;
            self.resolve_type_in(t, module, self.scope, 0)
        });
        let slot_ty = match expected {
            Some(ty) => {
                let init_ty = self.check_expr(&state.initializer, Some(ty));
                self.unify(ty, init_ty, state.initializer.span, "state initializer");
                ty
            }
            None => {
                let init_ty = self.check_expr(&state.initializer, None);
                // Reading through a borrow of a `Copy` value copies it
                // (`state count = start` with `start: borrow I32`).
                let derefed = super::auto_deref_ty(&mut self.analyzer.model.types, init_ty);
                if self.analyzer.model.types.is_view(init_ty)
                    && derefed != init_ty
                    && crate::ownership::is_copy(self.analyzer, derefed)
                {
                    derefed
                } else {
                    self.default_ty(init_ty, state.span)
                }
            }
        };
        // Owned-type rule: views (`borrow str`, `borrow Vec<_>`, ...) cannot
        // be stored in state (E1018).
        let form = self.analyzer.model.types.deep_resolved(slot_ty);
        if matches!(form, Ty::Reference(_, _)) || self.analyzer.model.types.is_view(slot_ty) {
            let shown = self.analyzer.model.types.display(slot_ty);
            self.emit(
                codes::E1018,
                nexa_diag::Stage::Type,
                state.ty.as_ref().map(|t| t.span).unwrap_or(state.span),
                format!(
                    "state type must be an owned type; `{shown}` is a view (hint: `String::from(...)`)"
                ),
                vec![],
                vec![],
            );
        }
        // Bind the slot as an immutable `ui::State<T>` local.
        let state_ty = self
            .analyzer
            .model
            .types
            .intern(Ty::Struct(crate::builtins::DEF_UI_STATE, vec![slot_ty]));
        let pattern = nexa_ast::Pattern {
            span: state.span,
            kind: nexa_ast::PatternKind::Binding {
                name: state.name.clone(),
                mutable: false,
            },
        };
        let scope = self.scope;
        self.declare_pattern(&pattern, state_ty, scope, false, false);
        let symbol = self
            .analyzer
            .model
            .symbols
            .lookup_scope(scope, &state.name);
        if let Some(symbol) = symbol {
            if let Some(info) = self.analyzer.model.components.get_mut(&self.fn_symbol) {
                info.slots.push((state.name.clone(), slot_ty));
            }
            let _ = symbol;
        }
    }

    /// Lifecycle hook body: an ordinary Core block checked as a `move`
    /// closure frame (§8), but not subject to the rule-H handler capture
    /// checks — V-13's `on update` reads borrow properties directly.
    fn check_hook_body(&mut self, hook: &HookDecl) {
        let saved_scope = self.scope;
        let saved_render_ctx = self.render_ctx;
        // Hooks are user code, not render context: `ui::spawn` is legal.
        self.render_ctx = false;
        let hook_scope = self
            .analyzer
            .model
            .symbols
            .new_scope(Some(self.scope), ScopeKind::Closure);
        self.scope = hook_scope;
        self.closure_frames.push(BTreeSet::new());
        self.capture_frames.push(BTreeSet::new());
        let (ty, _, _) = self.check_block(&hook.body, None);
        let unit = self.analyzer.model.types.intern(Ty::Unit);
        self.unify(unit, ty, hook.span, "hook body");
        self.closure_frames.pop();
        let captures = self.capture_frames.pop().unwrap_or_default();
        // Hooks are lowered to `move` closures (§8).
        self.apply_captures(&captures, true, hook.span);
        self.scope = saved_scope;
        self.render_ctx = saved_render_ctx;
    }

    // -- view blocks --------------------------------------------------------

    fn check_view_block(&mut self, block: &ViewBlock) {
        for entry in &block.entries {
            match entry {
                ViewEntry::Let(stmt) => self.check_stmt(stmt),
                ViewEntry::Node(node) => {
                    self.check_view_node(node);
                }
            }
        }
    }

    /// Checks a view node and returns the node type (`ui::Node`).
    fn check_view_node(&mut self, node: &ViewNode) -> TyId {
        match node {
            ViewNode::Element(element) => self.check_element(element),
            ViewNode::If(view_if) => self.check_view_if(view_if),
            ViewNode::For(view_for) => self.check_view_for(view_for),
            ViewNode::Match(view_match) => self.check_view_match(view_match),
            ViewNode::Embed(embed) => self.check_view_embed(embed),
            ViewNode::Error => self.node_ty(),
        }
    }

    fn node_ty(&mut self) -> TyId {
        self.analyzer
            .model
            .types
            .intern(Ty::Struct(DEF_UI_NODE, Vec::new()))
    }

    fn check_view_if(&mut self, view_if: &ViewIf) -> TyId {
        let bool_ty = self.analyzer.model.types.intern(Ty::Bool);
        self.check_expr(&view_if.condition, Some(bool_ty));
        self.check_view_block(&view_if.then_block);
        match &view_if.else_branch {
            Some(ViewElseBranch::Block(block)) => {
                self.check_view_block(block);
            }
            Some(ViewElseBranch::If(inner)) => {
                self.check_view_if(inner);
            }
            None => {}
        }
        self.node_ty()
    }

    fn check_view_for(&mut self, view_for: &ViewFor) -> TyId {
        let pre = self.moved_state();
        let iter_ty = self.check_expr(&view_for.iterator, None);
        let elem_ty = match self.analyzer.model.types.deep_resolved(iter_ty) {
            Ty::Struct(def, args) if def == DEF_RANGE => args.first().copied(),
            Ty::Array(elem, _) | Ty::Slice(elem) => Some(elem),
            Ty::Struct(def, args) if def == DEF_VEC => args.first().copied(),
            Ty::Struct(def, args) if def == DEF_ITER || def == DEF_ITER_MUT => {
                let elem = *args.first().unwrap_or(&iter_ty);
                Some(
                    self.analyzer
                        .model
                        .types
                        .intern(Ty::Reference(crate::types::RefMode::Borrow, elem)),
                )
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
                    view_for.iterator.span,
                    format!(
                        "`{}` is not iterable",
                        self.analyzer.model.types.display(iter_ty)
                    ),
                    vec![],
                    vec![],
                );
                self.analyzer.model.types.fresh_infer()
            }
        };

        let unkeyed = view_for.key.is_none();
        if unkeyed {
            self.unkeyed_for_depth += 1;
        }

        // Pattern scope binds the element for the body (§9.4: the pattern
        // scope spans key and body).
        let arm_scope = self
            .analyzer
            .model
            .symbols
            .new_scope(Some(self.scope), ScopeKind::Pattern);
        let saved_scope = self.scope;
        self.scope = arm_scope;
        self.declare_pattern(&view_for.pattern, elem_ty, arm_scope, false, false);

        if let Some(key) = &view_for.key {
            let key_ty = self.check_expr(key, None);
            if !self.key_conv_ok(key_ty) {
                let name = self.analyzer.model.types.display(key_ty);
                self.emit(
                    codes::E0210,
                    nexa_diag::Stage::Type,
                    key.span,
                    format!("trait `From<{name}>` is not implemented for `ui::Key`"),
                    vec![],
                    vec!["loop keys must convert to `ui::Key` (§7.1)".to_string()],
                );
            }
        }

        // The body (including nested view `if`/`match`/embeds) is node
        // construction: `break`/`continue` inside it are rejected (E1016).
        self.view_for_depth += 1;
        self.check_view_block(&view_for.body);
        self.view_for_depth -= 1;

        self.scope = saved_scope;
        if unkeyed {
            self.unkeyed_for_depth -= 1;
        }
        // The loop is a single statement: join body state with fall-through.
        let joined = super::join_moved(&[pre, self.moved_state()]);
        self.set_moved_state(joined);
        self.node_ty()
    }

    /// Whether `k` converts to `ui::Key` (§7.1): primitives, `str`/
    /// `String`, or a user `impl From<K> for ui::Key`.
    fn key_conv_ok(&mut self, k: TyId) -> bool {
        let mut t = k;
        loop {
            match self.analyzer.model.types.deep_resolved(t) {
                Ty::Reference(_, inner) => t = inner,
                _ => break,
            }
        }
        let form = self.analyzer.model.types.deep_resolved(t);
        if matches!(
            form,
            Ty::Str
                | Ty::String
                | Ty::Bool
                | Ty::Char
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
        ) {
            return true;
        }
        let key_ty = self
            .analyzer
            .model
            .types
            .intern(Ty::Struct(DEF_UI_KEY, Vec::new()));
        let key_form = self.analyzer.model.types.deep_resolved(key_ty);
        let key_def = match key_form {
            Ty::Struct(def, _) => Some(def),
            _ => None,
        };
        self.analyzer.model.impls.iter().any(|imp| {
            let from_for_key = matches!(
                &imp.trait_ref,
                Some((t, args)) if *t == TRAIT_FROM
                    && args
                        .first()
                        .map(|a| self.analyzer.model.types.deep_resolved(*a) == form)
                        .unwrap_or(false)
            );
            from_for_key
                && key_def == Some({
                    match self.analyzer.model.types.deep_resolved(imp.self_ty) {
                        Ty::Struct(def, _) => def,
                        _ => return false,
                    }
                })
        })
    }

    fn check_view_match(&mut self, view_match: &ViewMatch) -> TyId {
        let outer_diverged = self.diverged;
        let state_before = self.moved_state();
        let scrut_raw = self.check_expr(&view_match.scrutinee, None);
        let scrut_ty = super::auto_deref_ty(&mut self.analyzer.model.types, scrut_raw);

        let mut all_diverged = !view_match.arms.is_empty();
        let mut arm_states: Vec<Vec<Place>> = vec![state_before.clone()];

        for arm in &view_match.arms {
            self.set_moved_state(state_before.clone());
            self.diverged = false;

            let arm_scope = self
                .analyzer
                .model
                .symbols
                .new_scope(Some(self.scope), ScopeKind::Pattern);
            let saved_scope = self.scope;
            self.scope = arm_scope;
            self.declare_pattern(&arm.pattern, scrut_ty, arm_scope, false, false);
            if let Some(guard) = &arm.guard {
                let bool_ty = self.analyzer.model.types.intern(Ty::Bool);
                let gty = self.check_expr(guard, None);
                self.unify(bool_ty, gty, guard.span, "guard");
            }
            match &arm.body {
                ViewArmBody::Block(block) => self.check_view_block(block),
                ViewArmBody::Node(node) => {
                    self.check_view_node(node);
                }
            }
            if !self.diverged {
                all_diverged = false;
            }
            arm_states.push(self.moved_state());
            self.scope = saved_scope;
        }

        // Exhaustiveness shares the Core core over (pattern, guard) pairs.
        let pats: Vec<(&nexa_ast::Pattern, bool)> = view_match
            .arms
            .iter()
            .map(|a| (&a.pattern, a.guard.is_some()))
            .collect();
        self.check_exhaustiveness_pats(view_match.scrutinee.span, &pats, scrut_ty, view_match.span);

        let joined = super::join_moved(&arm_states);
        self.set_moved_state(joined);
        self.diverged = if all_diverged {
            true
        } else {
            outer_diverged
        };
        self.node_ty()
    }

    fn check_view_embed(&mut self, embed: &ViewEmbed) -> TyId {
        let ty = self.check_expr(&embed.expr, None);
        let node = self.node_ty();
        let nodes = self
            .analyzer
            .model
            .types
            .intern(Ty::Struct(DEF_VEC, vec![node]));
        if !self.unify_quiet(node, ty) && !self.unify_quiet(nodes, ty) {
            let found = self.analyzer.model.types.display(ty);
            self.emit(
                codes::E0201,
                nexa_diag::Stage::Type,
                embed.expr.span,
                format!("expected `ui::Node` or `Vec<ui::Node>`, found `{found}`"),
                vec![],
                vec![],
            );
        }
        // Ownership: embedding moves a non-`Copy` place; using it twice in
        // one children list is E0401 (X-13).
        if let nexa_ast::ExprKind::Array(elems) = &embed.expr.kind {
            let elem_ty = match self.analyzer.model.types.deep_resolved(ty) {
                Ty::Array(elem, _) | Ty::Slice(elem) => Some(elem),
                _ => None,
            };
            let mut seen: BTreeSet<Place> = BTreeSet::new();
            for elem in elems {
                if let Some(place) = self.expr_place(elem, AccessKind::Read) {
                    let copy = elem_ty
                        .map(|e| crate::ownership::is_copy(self.analyzer, e))
                        .unwrap_or(true);
                    if copy {
                        continue;
                    }
                    if !seen.insert(place.clone()) {
                        self.emit(
                            codes::E0401,
                            nexa_diag::Stage::Type,
                            elem.span,
                            "use of moved value in children list",
                            vec![],
                            vec![],
                        );
                    } else {
                        self.record_move(place, elem.span);
                    }
                }
            }
        } else if let Some(place) = self.expr_place(&embed.expr, AccessKind::Read) {
            if !crate::ownership::is_copy(self.analyzer, ty) {
                self.record_move(place, embed.expr.span);
            }
        }
        node
    }

    // -- elements -----------------------------------------------------------

    /// Checks an element instantiation (§4.1/§4.2) and returns `ui::Node`.
    fn check_element(&mut self, element: &Element) -> TyId {
        let node = self.node_ty();
        // Element heads resolve through the ordinary path machinery (the
        // checker records resolutions as it walks; element heads are never
        // `check_expr`-ed, so resolve them here).
        let res = self.resolve_path_res(&element.path, true);
        self.analyzer
            .model
            .resolutions
            .insert((element.span.file, element.id), res.clone());
        let symbol = match res {
            Res::Function(symbol) if self.analyzer.model.components.contains_key(&symbol) => symbol,
            _ => {
                let name = element.path.display_name();
                self.emit(
                    codes::E1014,
                    nexa_diag::Stage::Type,
                    element.path.span,
                    format!("`{name}` is not a component (no component declaration found)"),
                    vec![],
                    vec![],
                );
                for prop in &element.properties {
                    self.check_expr(&prop.value, None);
                }
                if let Some(children) = &element.children {
                    self.check_view_block(children);
                }
                return node;
            }
        };
        let info = self.analyzer.model.components[&symbol].clone();

        // Instantiate generic parameters with fresh inference variables.
        let mut args: Vec<TyId> = Vec::with_capacity(info.generics.len());
        for _ in &info.generics {
            args.push(self.analyzer.model.types.fresh_infer());
        }
        let map = crate::check::param_map(&self.analyzer.model, &info.generics, &args);

        // W1001: an unkeyed loop rendering a stateful component (§9.4).
        if self.unkeyed_for_depth > 0 && !info.slots.is_empty() {
            let name = info.name.clone();
            self.emit_warning(
                codes::W1001,
                nexa_diag::Stage::Type,
                element.span,
                format!(
                    "unkeyed `for` instantiates stateful component `{name}`; state follows the index"
                ),
                vec![],
            );
        }

        // Property arguments (§4.2).
        let mut seen: BTreeSet<String> = BTreeSet::new();
        for prop in &element.properties {
            if !seen.insert(prop.name.clone()) {
                self.emit(
                    codes::E1012,
                    nexa_diag::Stage::Type,
                    prop.span,
                    format!("property `{}` provided twice", prop.name),
                    vec![],
                    vec![],
                );
            }
            match info.props.iter().find(|p| p.name == prop.name) {
                Some(decl) => {
                    let declared = self.analyzer.model.types.subst(decl.ty, &map);
                    self.check_prop_arg(&prop.value, declared);
                }
                None => {
                    let comp = info.name.clone();
                    let pname = prop.name.clone();
                    self.emit(
                        codes::E1011,
                        nexa_diag::Stage::Type,
                        prop.span,
                        format!("component `{comp}` has no property `{pname}`"),
                        vec![],
                        vec![],
                    );
                    self.check_expr(&prop.value, None);
                }
            }
        }

        // Required properties (not `Option<_>`, not `children`).
        for decl in &info.props {
            if decl.name == "children" || seen.contains(&decl.name) {
                continue;
            }
            let declared = self.analyzer.model.types.subst(decl.ty, &map);
            let mut form = self.analyzer.model.types.deep_resolved(declared);
            if let Ty::Reference(_, inner) = form {
                form = self.analyzer.model.types.deep_resolved(inner);
            }
            let optional = matches!(form, Ty::Enum(def, _) if def == DEF_OPTION);
            if !optional {
                let comp = info.name.clone();
                let pname = decl.name.clone();
                self.emit(
                    codes::E1010,
                    nexa_diag::Stage::Type,
                    element.span,
                    format!("missing required property `{pname}` for `{comp}`"),
                    vec![],
                    vec![],
                );
            }
        }

        // Children block (§4.2).
        if let Some(children) = &element.children {
            if info.children_index.is_none() {
                let comp = info.name.clone();
                self.emit(
                    codes::E1011,
                    nexa_diag::Stage::Type,
                    children.span,
                    format!("`{comp}` does not accept children (no `children` property)"),
                    vec![],
                    vec![],
                );
            }
            self.check_view_block(children);
        }

        // Generic bounds after the arguments (§4.2). Inference variables
        // are deferred (they default at finalize, e.g. int literals → I32),
        // and generic parameters are checked at the component's own element
        // sites once instantiated with concrete arguments (like where-clause
        // bounds, which are also skipped for `Ty::Param` subjects).
        for bound in &info.bounds {
            let subject = self.analyzer.model.types.subst(bound.subject, &map);
            if self.analyzer.model.types.contains_infer(subject)
                || matches!(
                    self.analyzer.model.types.deep_resolved(subject),
                    Ty::Param(_)
                )
            {
                continue;
            }
            if !crate::ownership::trait_satisfied(self.analyzer, bound.trait_def, subject) {
                let trait_name = self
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
                    element.path.span,
                    format!("`{ty}` does not implement required trait `{trait_name}`"),
                    vec![],
                    vec![],
                );
            }
        }

        node
    }

    /// Element-site argument check with rules H and O (§4.2), applied in
    /// order: handler closures first, then the `Option<_>` elaborations,
    /// then the Core check against the declared (mode-normalized) type.
    fn check_prop_arg(&mut self, arg: &nexa_ast::Expr, declared: TyId) {
        // Peel the borrow-mode wrapper so rules H/O see the declared type.
        let mut d = declared;
        let mut form = self.analyzer.model.types.deep_resolved(d);
        if let Ty::Reference(_, inner) = form {
            d = inner;
            form = self.analyzer.model.types.deep_resolved(d);
        }
        match form {
            Ty::Enum(def, oargs) if def == DEF_OPTION => {
                let inner = *oargs.first().unwrap_or(&d);
                // Rule H applies to `Handler<E>` and `Option<Handler<E>>`.
                if let Ty::Struct(hdef, hargs) = self.analyzer.model.types.deep_resolved(inner) {
                    if hdef == DEF_UI_HANDLER {
                        if let Some(event) = hargs.first().copied() {
                            if matches!(arg.kind, nexa_ast::ExprKind::Closure { .. }) {
                                self.check_handler_arg(arg, event);
                                return;
                            }
                        }
                    }
                }
                let actual = self.check_expr(arg, None);
                let float_lit = self.float_literals.contains(&actual);
                let int_lit =
                    !float_lit && self.int_literals.iter().any(|entry| entry.0 == actual);
                if !float_lit && !int_lit {
                    // O2 (with the deref-copy O2' variant).
                    if self.unify_quiet(d, actual) {
                        return;
                    }
                    let derefed =
                        super::auto_deref_ty(&mut self.analyzer.model.types, actual);
                    if crate::ownership::is_copy(self.analyzer, derefed)
                        && self.unify_quiet(d, derefed)
                    {
                        return;
                    }
                }
                // O3: check against `T` (a literal only unifies with a
                // matching scalar, so `role: 3.5` stays an error).
                let t_ok = if float_lit {
                    self.analyzer.model.types.is_float(inner)
                } else if int_lit {
                    self.analyzer.model.types.is_int(inner)
                } else {
                    true
                };
                if t_ok && self.unify_quiet(inner, actual) {
                    return;
                }
                let exp = self.analyzer.model.types.display(d);
                let act = self.analyzer.model.types.display(actual);
                self.emit(
                    codes::E0201,
                    nexa_diag::Stage::Type,
                    arg.span,
                    format!("property: expected `{exp}`, found `{act}`"),
                    vec![],
                    vec![],
                );
            }
            Ty::Struct(hdef, hargs) if hdef == DEF_UI_HANDLER => {
                if matches!(arg.kind, nexa_ast::ExprKind::Closure { .. }) {
                    if let Some(event) = hargs.first().copied() {
                        self.check_handler_arg(arg, event);
                        return;
                    }
                }
                self.check_expr(arg, Some(d));
            }
            _ => {
                self.check_expr(arg, Some(d));
            }
        }
    }

    /// Rule H (§7.3): the handler closure is `|E| -> ()` (or async
    /// `|E| -> Future<()>`), typed against the expected closure shape so
    /// omitted Compact parameter types are inferred from `E`.
    fn check_handler_arg(&mut self, arg: &nexa_ast::Expr, event: TyId) {
        let ret_fresh = self.analyzer.model.types.fresh_infer();
        let (_cid, expected) = self
            .analyzer
            .model
            .types
            .new_closure(vec![event], ret_fresh);
        self.pending_handler_check = Some((arg.span, event));
        self.check_expr(arg, Some(expected));
        // The body must return `()` or `Future<()>` (§7.4).
        let ret = self.analyzer.model.types.deep_resolved(ret_fresh);
        let ok = match ret {
            Ty::Unit => true,
            Ty::Future(inner) => {
                matches!(self.analyzer.model.types.deep_resolved(inner), Ty::Unit)
            }
            _ => false,
        };
        if !ok {
            let act = self.analyzer.model.types.display(ret_fresh);
            self.emit(
                codes::E0201,
                nexa_diag::Stage::Type,
                arg.span,
                format!("handler must return `()` or `Future<()>`, found `{act}`"),
                vec![],
                vec![],
            );
        }
    }
}

fn hook_label(kind: HookKind) -> &'static str {
    match kind {
        HookKind::Mount => "on mount",
        HookKind::Update => "on update",
        HookKind::Unmount => "on unmount",
    }
}
