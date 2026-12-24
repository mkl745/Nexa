//! Lowering from `nexa-sema` [`AnalysisOutput`] into typed, canonical HIR.

use std::collections::{BTreeMap, BTreeSet};

use nexa_ast::{
    AssignOp, BinaryOp, Block, ClosureBody, ComponentBody, ComponentMember, Element, Expr,
    ExprKind, FunctionBody, HookDecl, HookKind, Literal, ParamMode, Pattern, PatternKind,
    StateDecl, Stmt, StmtKind, UnaryOp, ViewArmBody, ViewBlock, ViewElseBranch, ViewEntry, ViewFor,
    ViewIf, ViewMatch, ViewNode, Visibility,
};
use nexa_diag::{Diagnostic, Diagnostics, Stage};
use nexa_sema::builtins::{
    DEF_ITER, DEF_ITER_MUT, DEF_OPTION, DEF_RANGE, DEF_RESULT, DEF_UI_ALIGN, DEF_UI_AXIS,
    DEF_UI_CLICK_EVENT, DEF_UI_CONTEXT, DEF_UI_FOCUS_EVENT, DEF_UI_HANDLER, DEF_UI_INPUT_EVENT,
    DEF_UI_KEY, DEF_UI_NODE, DEF_UI_STATE, DEF_UI_SUBMIT_EVENT, DEF_UI_TEXT_ROLE, DEF_VEC,
    is_builtin_def,
};
use nexa_sema::model::{CallTarget, ComponentInfo, ConstValue, NominalKind, Res};
use nexa_sema::symbols::{ModuleId, SymbolId};
use nexa_sema::types::{DefId, RefMode, Ty, TyId};
use nexa_sema::{AnalysisOutput, AnalyzedFn};
use nexa_source::Span;

use crate::ir::*;

/// Diagnostic code emitted on HIR lowering failures.
pub const E_HIR_LOWER: &str = "E0901";

/// Lowers a semantically analyzed package into typed HIR.
///
/// If `analysis.diagnostics` already has errors, callers should generally stop
/// before calling this function; lowering still operates defensively and emits
/// `E0901` diagnostics instead of panicking on incomplete semantic tables.
pub fn lower_to_hir(analysis: &AnalysisOutput) -> (HirCrate, Diagnostics) {
    let mut ctx = LowerCtx::new(analysis);
    ctx.lower_all();
    (ctx.hir, ctx.diagnostics)
}

struct LowerCtx<'a> {
    analysis: &'a AnalysisOutput,
    hir: HirCrate,
    diagnostics: Diagnostics,
    unit_ty: HirTyId,
    bool_ty: HirTyId,
    never_ty: HirTyId,
    error_ty: HirTyId,
    ty_cache: BTreeMap<TyId, HirTyId>,
    /// Tracks local symbols per function while lowering.
    local_map: BTreeMap<SymbolId, HirLocalId>,
    /// Semantic function whose local-type table is being lowered.
    current_fn_symbol: Option<SymbolId>,
    locals: Vec<HirLocal>,
    current_ret_ty: HirTyId,
    /// Pending local const expressions (fallback if a local const wasn't folded).
    local_const_exprs: BTreeMap<SymbolId, HirExpr>,
    /// Name lookup for current module when resolving module paths.
    module_paths: BTreeMap<ModuleId, Vec<String>>,
    /// High-range ids reserved for closures synthesized by UI lowering.
    next_synthetic_closure: u32,
    /// The hidden `__ctx` local of the component whose body is being lowered.
    /// A resolved `ui::spawn(f)` inside that body lowers to
    /// `ui::__spawn(__ctx, f)` (UI_LANGUAGE §7.4; 9B.5b approved exception).
    /// `None` outside component bodies. Set and cleared around each component.
    ui_component_ctx: Option<HirLocalId>,
    /// Generic parameter remap? Preserved as `ParamId.0` for monomorphization.
    _marker: std::marker::PhantomData<&'a ()>,
}

impl<'a> LowerCtx<'a> {
    fn new(analysis: &'a AnalysisOutput) -> Self {
        let mut types = HirTypeArena::new();
        let unit_ty = types.intern(HirTy::Unit);
        let bool_ty = types.intern(HirTy::Bool);
        let never_ty = types.intern(HirTy::Never);
        let error_ty = types.intern(HirTy::Error);
        let hir = HirCrate {
            types,
            ..HirCrate::default()
        };
        let mut module_paths = BTreeMap::new();
        for &mid in &analysis.model.module_order {
            module_paths.insert(mid, analysis.model.symbols.module(mid).path.clone());
        }
        Self {
            analysis,
            hir,
            diagnostics: Diagnostics::new(),
            unit_ty,
            bool_ty,
            never_ty,
            error_ty,
            ty_cache: BTreeMap::new(),
            local_map: BTreeMap::new(),
            current_fn_symbol: None,
            locals: Vec::new(),
            current_ret_ty: unit_ty,
            local_const_exprs: BTreeMap::new(),
            module_paths,
            next_synthetic_closure: 0x8000_0000,
            ui_component_ctx: None,
            _marker: std::marker::PhantomData,
        }
    }

    fn emit_error(&mut self, span: Span, msg: impl Into<String>) {
        self.diagnostics
            .push(Diagnostic::error(E_HIR_LOWER, Stage::Hir, span, msg));
    }

    fn lower_all(&mut self) {
        // Builtin function canonical paths.
        for (&sym, &path) in &self.analysis.builtin_fn_paths {
            self.hir.builtin_fns.insert(sym, path.to_string());
        }
        // Builtin UI elements are semantic component symbols rather than
        // ordinary builtin functions, but their lowered call nodes are direct
        // function calls. Publish their canonical names for verification and
        // diagnostics without creating runtime implementations here.
        for component in self
            .analysis
            .model
            .components
            .values()
            .filter(|component| component.builtin)
        {
            self.hir
                .builtin_fns
                .insert(component.symbol, format!("ui::{}", component.name));
        }

        // Nominal definitions.
        let defs: Vec<_> = self.analysis.model.defs.keys().copied().collect();
        for def_id in defs {
            let info = self.analysis.model.defs[&def_id].clone();
            let module_path = if matches!(
                def_id,
                DEF_UI_NODE
                    | DEF_UI_STATE
                    | DEF_UI_HANDLER
                    | DEF_UI_KEY
                    | DEF_UI_CONTEXT
                    | DEF_UI_CLICK_EVENT
                    | DEF_UI_INPUT_EVENT
                    | DEF_UI_FOCUS_EVENT
                    | DEF_UI_SUBMIT_EVENT
                    | DEF_UI_ALIGN
                    | DEF_UI_AXIS
                    | DEF_UI_TEXT_ROLE
            ) {
                vec!["ui".to_string()]
            } else if info.module.0 == u32::MAX || is_builtin_def(def_id) {
                vec!["std".to_string()]
            } else {
                self.analysis.model.symbols.module(info.module).path.clone()
            };
            self.module_paths
                .entry(info.module)
                .or_insert_with(|| module_path.clone());
            let fields = info
                .fields
                .iter()
                .map(|f| HirField {
                    name: f.name.clone(),
                    ty: self.lower_ty(f.ty, f.span),
                    is_pub: f.visibility == Visibility::Public,
                    span: f.span,
                })
                .collect();
            let variants = info
                .variants
                .iter()
                .map(|v| {
                    let fields = v.tuple.iter().map(|&t| self.lower_ty(t, v.span)).collect();
                    HirVariant {
                        name: v.name.clone(),
                        fields,
                        span: v.span,
                    }
                })
                .collect();
            self.hir.defs.insert(
                def_id,
                HirDef {
                    def: def_id,
                    name: info.name,
                    module_path,
                    kind: match info.kind {
                        NominalKind::Struct => HirDefKind::Struct,
                        NominalKind::Enum => HirDefKind::Enum,
                    },
                    generics: info.generics.iter().map(|p| p.0).collect(),
                    fields,
                    variants,
                    // UI::Context is specified as a Copy instance handle (§9.1),
                    // even though the semantic builtin registry does not expose
                    // a source-level Copy implementation for this compiler-only
                    // type.
                    derive_copy: info.derive_copy || def_id == DEF_UI_CONTEXT,
                    repr_c: info.repr_c,
                    opaque: info.opaque,
                    is_pub: info.visibility == Visibility::Public,
                    span: info.span,
                },
            );
        }

        // Traits.
        let traits: Vec<_> = self.analysis.model.traits.keys().copied().collect();
        for tid in traits {
            let info = &self.analysis.model.traits[&tid];
            self.hir.traits.insert(
                tid,
                HirTrait {
                    def: tid,
                    name: info.name.clone(),
                    generics: info.generics.iter().map(|p| p.0).collect(),
                },
            );
        }

        // Impls (user impls only).
        let impl_count = self.analysis.model.impls.len();
        for i in 0..impl_count {
            let imp = self.analysis.model.impls[i].clone();
            if imp.builtin {
                continue;
            }
            let trait_ref = imp.trait_ref.map(|(td, args)| {
                let lowered_args = args.iter().map(|&a| self.lower_ty(a, imp.span)).collect();
                (td, lowered_args)
            });
            let self_ty = self.lower_ty(imp.self_ty, imp.span);
            let methods = imp
                .methods
                .into_iter()
                .map(|(name, (sym, _, _))| (name, sym))
                .collect();
            self.hir.impls.push(HirImpl {
                id: imp.id,
                generics: imp.generics.iter().map(|p| p.0).collect(),
                trait_ref,
                self_ty,
                methods,
                span: imp.span,
            });
        }

        // Top-level constants.
        let const_syms: Vec<_> = self.analysis.consts.keys().copied().collect();
        for sym in const_syms {
            let c = self.analysis.consts[&sym].clone();
            let ty =
                c.ty.map(|t| self.lower_ty(t, c.span))
                    .unwrap_or(self.error_ty);
            let value = match c.value {
                Some(v) => lower_const_val(&v),
                None => {
                    self.emit_error(
                        c.span,
                        format!("constant `{}` does not have a folded value", c.name),
                    );
                    HirConstVal::Unit
                }
            };
            self.hir.consts.insert(
                sym,
                HirConst {
                    symbol: sym,
                    name: c.name,
                    ty,
                    value,
                    span: c.span,
                },
            );
        }

        // Extern functions.
        let ext_syms: Vec<_> = self.analysis.extern_fns.keys().copied().collect();
        for sym in ext_syms {
            let e = self.analysis.extern_fns[&sym].clone();
            let sig = self.analysis.model.signatures.get(&sym).cloned();
            let (params, ret) = match sig {
                Some(sig) => {
                    let ps = sig
                        .params
                        .iter()
                        .map(|p| {
                            let raw = self.lower_ty(p.ty, e.span);
                            // Strip implicit borrow on primitive/pointer extern params.
                            let ty = match self.hir.types.get(raw) {
                                HirTy::Ref(HirRefMode::Borrow, inner)
                                    if matches!(
                                        self.hir.types.get(*inner),
                                        HirTy::Bool
                                            | HirTy::I8
                                            | HirTy::I16
                                            | HirTy::I32
                                            | HirTy::I64
                                            | HirTy::I128
                                            | HirTy::Isize
                                            | HirTy::U8
                                            | HirTy::U16
                                            | HirTy::U32
                                            | HirTy::U64
                                            | HirTy::U128
                                            | HirTy::Usize
                                            | HirTy::F32
                                            | HirTy::F64
                                            | HirTy::Char
                                            | HirTy::RawPtr { .. }
                                            | HirTy::Unit
                                            | HirTy::Struct(_, _)
                                    ) =>
                                {
                                    *inner
                                }
                                _ => raw,
                            };
                            (p.name.clone(), ty)
                        })
                        .collect();
                    let ret = sig
                        .ret
                        .map(|r| self.lower_ty(r, e.span))
                        .unwrap_or(self.unit_ty);
                    (ps, ret)
                }
                None => (Vec::new(), self.unit_ty),
            };
            self.hir.extern_fns.insert(
                sym,
                HirExternFn {
                    symbol: sym,
                    name: e.name,
                    abi: e.abi,
                    params,
                    ret,
                    span: e.span,
                },
            );
        }

        // Functions (in deterministic symbol order).
        let fn_syms: Vec<_> = self.analysis.functions.keys().copied().collect();
        for sym in fn_syms {
            let entry = self.analysis.functions[&sym].clone();
            let lowered = if let Some(component) = self.analysis.model.components.get(&sym) {
                if component.builtin {
                    None
                } else {
                    let lowered_component = self.lower_component(&entry, component.clone());
                    self.ui_component_ctx = None;
                    lowered_component
                }
            } else if entry.body.is_some() {
                self.lower_function(&entry)
            } else {
                None // bodiless trait method declaration
            };
            if let Some(hfn) = lowered {
                if hfn.name == "main" && hfn.module_path.is_empty() && hfn.impl_id.is_none() {
                    self.hir.entry = Some(sym);
                }
                self.hir.functions.insert(sym, hfn);
            }
        }
    }

    /// Lowers a component item to its ordinary function representation. UI
    /// syntax is erased here; the generated body uses only existing HIR nodes
    /// and compiler-known builtin call paths, as required by UI_LANGUAGE §9.3.
    fn lower_component(
        &mut self,
        entry: &AnalyzedFn,
        component_info: ComponentInfo,
    ) -> Option<HirFn> {
        let Some(component) = component_info.decl.clone() else {
            self.emit_error(
                entry.span,
                "user component is missing its retained AST declaration during HIR lowering",
            );
            return None;
        };

        // §9.3.4 uses the component root element directly only when the view
        // has exactly one element entry. Every other shape is wrapped in the
        // specified implicit Fragment; its frame is ordinal 0, while the
        // first source element in its children keeps element ordinal 0.
        let (component_span, root_element, root_has_trailing_lets) = match &component.body {
            ComponentBody::Full(full) => {
                let node_indices: Vec<usize> = full
                    .view
                    .entries
                    .iter()
                    .enumerate()
                    .filter_map(|(i, e)| matches!(e, ViewEntry::Node(_)).then_some(i))
                    .collect();
                let direct_root = if node_indices.len() == 1 {
                    let root_index = node_indices[0];
                    match &full.view.entries[root_index] {
                        ViewEntry::Node(ViewNode::Element(element)) => {
                            let has_trailing_lets = full.view.entries[root_index + 1..]
                                .iter()
                                .any(|entry| matches!(entry, ViewEntry::Let(_)));
                            Some((element, has_trailing_lets))
                        }
                        _ => None,
                    }
                } else {
                    None
                };
                match direct_root {
                    Some((element, trailing_lets)) => (full.span, Some(element), trailing_lets),
                    None => (full.span, None, false),
                }
            }
            ComponentBody::Short(ViewNode::Element(element)) => (entry.span, Some(element), false),
            ComponentBody::Short(_) => (entry.span, None, false),
        };

        self.current_fn_symbol = Some(entry.symbol);
        self.local_map.clear();
        self.locals.clear();
        self.local_const_exprs.clear();
        let sig = self
            .analysis
            .model
            .signatures
            .get(&entry.symbol)
            .cloned()
            .unwrap_or_default();
        let ret_ty = sig
            .ret
            .map(|r| self.lower_ty(r, entry.span))
            .unwrap_or(self.error_ty);
        self.current_ret_ty = ret_ty;

        // The hidden context is a compiler-generated, by-value Copy handle
        // (§9.1 and §9.3.1). It has no source SymbolId.
        let context_ty = self
            .hir
            .types
            .intern(HirTy::Struct(DEF_UI_CONTEXT, Vec::new()));
        let context_local = self.alloc_local(
            "__ctx".into(),
            context_ty,
            false,
            Some(ParamMode::Take),
            entry.span,
        );
        self.ui_component_ctx = Some(context_local);
        let mut params = vec![HirParam {
            local: context_local,
            name: "__ctx".into(),
            mode: ParamMode::Take,
            ty: context_ty,
            receiver: false,
            pattern: None,
            span: entry.span,
        }];

        // Component properties are the ordinary source parameters, in
        // declaration order; the hidden context is prepended above.
        for (idx, param) in entry.params.iter().enumerate() {
            let pdecl = sig.params.get(idx);
            let pty = pdecl
                .map(|p| self.lower_ty(p.ty, param.span))
                .unwrap_or(self.error_ty);
            let (name, mutable, extra_pat) = match &param.pattern.kind {
                PatternKind::Binding { name, mutable } => {
                    (name.clone(), *mutable || param.mode == ParamMode::Mut, None)
                }
                PatternKind::Wildcard => (format!("_arg{idx}"), false, None),
                _ => (format!("_arg{idx}"), false, Some(param.pattern.clone())),
            };
            let local = self.alloc_local(name.clone(), pty, mutable, Some(param.mode), param.span);
            if let Some(sym) = self
                .find_pattern_binding(&param.pattern)
                .or_else(|| pdecl.and_then(|p| (p.symbol.0 != u32::MAX).then_some(p.symbol)))
            {
                self.local_map.insert(sym, local);
            }
            let lowered_pat = extra_pat.map(|p| self.lower_pattern(&p, pty, false));
            params.push(HirParam {
                local,
                name,
                mode: param.mode,
                ty: pty,
                receiver: param.receiver,
                pattern: lowered_pat,
                span: param.span,
            });
        }

        let mut stmts = Vec::new();
        let mut state_slot = 0usize;
        if let ComponentBody::Full(full) = &component.body {
            for member in &full.members {
                match member {
                    ComponentMember::State(state) => {
                        if let Some(stmt) = self.lower_ui_state_decl(
                            state,
                            &component_info,
                            state_slot,
                            context_local,
                            entry.symbol,
                        ) {
                            stmts.push(stmt);
                        }
                        state_slot += 1;
                    }
                    ComponentMember::Let(stmt) => {
                        if let Some(stmt) = self.lower_stmt(stmt) {
                            stmts.push(stmt);
                        }
                    }
                    ComponentMember::Hook(hook) => {
                        stmts.push(self.lower_ui_hook(hook, context_local));
                    }
                }
            }
        }

        // A sole element is the root tail. If later view lets follow it,
        // materialize the element at its source position. All other view
        // shapes use the specified implicit Fragment root.
        let mut next_ui_slot = 0u32;
        let root = if let Some(root_element) = root_element {
            let mut root_temp = None;
            if let ComponentBody::Full(full) = &component.body {
                for view_entry in &full.view.entries {
                    match view_entry {
                        ViewEntry::Let(stmt) => {
                            if let Some(stmt) = self.lower_stmt(stmt) {
                                stmts.push(stmt);
                            }
                        }
                        ViewEntry::Node(ViewNode::Element(element)) => {
                            debug_assert_eq!(element.id, root_element.id);
                            if root_has_trailing_lets {
                                let root = self.lower_ui_element(
                                    element,
                                    context_local,
                                    None,
                                    &mut next_ui_slot,
                                );
                                let local = self.alloc_local(
                                    "__root".into(),
                                    root.ty,
                                    false,
                                    None,
                                    element.span,
                                );
                                stmts.push(self.hir_let_stmt(local, root, false, element.span));
                                root_temp = Some(local);
                            }
                        }
                        ViewEntry::Node(_) => unreachable!("direct root is one element"),
                    }
                }
            }
            root_temp
                .map(|local| self.local_expr(local, root_element.span))
                .unwrap_or_else(|| {
                    self.lower_ui_element(root_element, context_local, None, &mut next_ui_slot)
                })
        } else {
            let fragment_symbol = self
                .analysis
                .model
                .components
                .values()
                .find(|candidate| candidate.builtin && candidate.name == "Fragment")
                .map(|fragment| fragment.symbol);
            let Some(fragment_symbol) = fragment_symbol else {
                self.emit_error(
                    component_span,
                    "builtin `ui::Fragment` is missing from semantic component metadata during implicit-root lowering",
                );
                return None;
            };

            let node_ty = self
                .hir
                .types
                .intern(HirTy::Struct(DEF_UI_NODE, Vec::new()));
            let context_ty = self
                .hir
                .types
                .intern(HirTy::Struct(DEF_UI_CONTEXT, Vec::new()));
            let kids_ty = self.hir.types.intern(HirTy::Struct(DEF_VEC, vec![node_ty]));
            let kids_init = self.ui_vec_new(node_ty, component_span);
            let kids = self.alloc_local("__kids".into(), kids_ty, true, None, component_span);
            stmts.push(self.hir_let_stmt(kids, kids_init, true, component_span));

            // The synthetic root frame is ordinal 0, but is not an element
            // occurrence: the first child element still starts at ordinal 0.
            let root_slot = HirExpr {
                kind: HirExprKind::Const(HirConstVal::Uint(0)),
                ty: self.hir.types.intern(HirTy::Usize),
                span: component_span,
            };
            let root_key = self.ui_key_none(component_span);
            let root_context_init = Self::builtin_method_call(
                "Context",
                "child",
                (
                    self.local_expr(context_local, component_span),
                    ParamMode::Borrow,
                ),
                Vec::new(),
                vec![root_slot, root_key],
                context_ty,
                component_span,
            );
            let root_context = self.alloc_local(
                "__fragment_ctx".into(),
                context_ty,
                false,
                None,
                component_span,
            );
            stmts.push(self.hir_let_stmt(root_context, root_context_init, false, component_span));

            match &component.body {
                ComponentBody::Full(full) => {
                    let lowered = self.lower_ui_view_block(
                        &full.view,
                        root_context,
                        None,
                        kids,
                        &mut next_ui_slot,
                    );
                    stmts.extend(lowered.stmts);
                }
                ComponentBody::Short(node) => {
                    stmts.extend(self.lower_ui_view_node_stmts(
                        node,
                        root_context,
                        None,
                        kids,
                        &mut next_ui_slot,
                    ));
                }
            }

            HirExpr {
                kind: HirExprKind::Call {
                    kind: HirCallKind::Function {
                        symbol: fragment_symbol,
                        substs: Vec::new(),
                    },
                    args: vec![
                        self.local_expr(root_context, component_span),
                        self.local_expr(kids, component_span),
                    ],
                },
                ty: node_ty,
                span: component_span,
            }
        };
        let body = canonicalize_fn_body(
            HirBlock {
                stmts,
                tail: Some(Box::new(root)),
                ty: ret_ty,
                span: component_span,
            },
            ret_ty,
        );

        let module_path = self
            .module_paths
            .get(&entry.module)
            .cloned()
            .unwrap_or_else(|| {
                self.analysis
                    .model
                    .symbols
                    .module(entry.module)
                    .path
                    .clone()
            });
        let mut generics = entry.generics.iter().map(|p| p.0).collect::<Vec<_>>();
        if generics.is_empty() && !sig.generics.is_empty() {
            generics = sig.generics.iter().map(|p| p.0).collect();
        }
        generics.sort_unstable();
        generics.dedup();

        Some(HirFn {
            symbol: entry.symbol,
            module: entry.module,
            module_path,
            name: component.name.clone(),
            is_pub: entry.visibility == Visibility::Public,
            is_async: false,
            generics,
            params,
            ret_ty,
            locals: std::mem::take(&mut self.locals),
            body,
            impl_id: entry.impl_id,
            trait_id: entry.trait_id,
            span: entry.span,
        })
    }

    fn lower_ui_state_decl(
        &mut self,
        state: &StateDecl,
        component: &ComponentInfo,
        slot_index: usize,
        context_local: HirLocalId,
        component_symbol: SymbolId,
    ) -> Option<HirStmt> {
        let Some((slot_name, slot_semantic_ty)) = component.slots.get(slot_index) else {
            self.emit_error(
                state.span,
                format!(
                    "semantic component metadata has no state slot {} for `{}`",
                    slot_index, state.name
                ),
            );
            return None;
        };
        if slot_name != &state.name {
            self.emit_error(
                state.span,
                format!(
                    "component slot order mismatch: semantic slot `{slot_name}` does not match state `{}`",
                    state.name
                ),
            );
            return None;
        }
        let inner_ty = self.lower_ty(*slot_semantic_ty, state.span);
        let state_ty = self
            .hir
            .types
            .intern(HirTy::Struct(DEF_UI_STATE, vec![inner_ty]));

        // Resolve the synthetic state binding created by sema using its name
        // and exact declaration span, then map it to the generated HIR local.
        let state_symbol = self
            .analysis
            .model
            .functions
            .get(&component_symbol)
            .and_then(|analysis| {
                analysis.local_types.keys().copied().find(|symbol| {
                    let info = self.analysis.model.symbols.symbol(*symbol);
                    info.name == state.name
                        && info.span == state.span
                        && matches!(info.kind, nexa_sema::symbols::SymbolKind::Local { .. })
                })
            });
        let Some(state_symbol) = state_symbol else {
            self.emit_error(
                state.span,
                format!(
                    "semantic state binding `{}` has no resolved local symbol",
                    state.name
                ),
            );
            return None;
        };

        // The slot thunk runs at most once; initialize its closure before the
        // state binding becomes visible, matching source scope rules.
        let capture_base = self.locals.len() as u32;
        let mut initializer = self.lower_expr(&state.initializer);
        // Sema permits copying a Copy value through a borrow when inferring a
        // state type (e.g. `state count = start`, where `start: borrow I32`).
        // Materialize that copy explicitly in HIR.
        if let HirTy::Ref(HirRefMode::Borrow, referent) = self.hir.types.get(initializer.ty).clone()
            && referent == inner_ty
            && self
                .hir
                .types
                .is_copy(inner_ty, &self.hir.defs, &self.hir.impls)
        {
            initializer = HirExpr {
                kind: HirExprKind::Unary {
                    op: HirUnaryOp::Deref,
                    expr: Box::new(initializer.clone()),
                },
                ty: inner_ty,
                span: initializer.span,
            };
        }
        let init_closure = self.make_ui_closure(
            capture_base,
            false,
            Vec::new(),
            initializer,
            inner_ty,
            state.span,
        );
        let usize_ty = self.hir.types.intern(HirTy::Usize);
        let ordinal = HirExpr {
            kind: HirExprKind::Const(HirConstVal::Uint(slot_index as u128)),
            ty: usize_ty,
            span: state.span,
        };
        let slot_init = self.builtin_fn_call(
            "ui::__state_slot",
            Vec::new(),
            vec![
                self.local_expr(context_local, state.span),
                ordinal,
                init_closure,
            ],
            state_ty,
            state.span,
        );
        let local = self.alloc_local(state.name.clone(), state_ty, false, None, state.span);
        self.local_map.insert(state_symbol, local);
        Some(HirStmt {
            kind: HirStmtKind::Let {
                pattern: HirPattern {
                    kind: HirPatternKind::Binding {
                        local,
                        mutable: false,
                    },
                    ty: state_ty,
                    span: state.span,
                },
                ty: state_ty,
                init: slot_init,
            },
            span: state.span,
        })
    }

    fn lower_ui_hook(&mut self, hook: &HookDecl, context_local: HirLocalId) -> HirStmt {
        let capture_base = self.locals.len() as u32;
        let block = self.lower_block(&hook.body, Some(self.unit_ty));
        let body = canonicalize_fn_body(block, self.unit_ty);
        let closure = self.make_ui_closure(
            capture_base,
            true,
            Vec::new(),
            body,
            self.unit_ty,
            hook.span,
        );
        let path = match hook.kind {
            HookKind::Mount => "ui::__hook_mount",
            HookKind::Update => "ui::__hook_update",
            HookKind::Unmount => "ui::__hook_unmount",
        };
        let call = self.builtin_fn_call(
            path,
            Vec::new(),
            vec![self.local_expr(context_local, hook.span), closure],
            self.unit_ty,
            hook.span,
        );
        HirStmt {
            kind: HirStmtKind::Expr(call),
            span: hook.span,
        }
    }

    fn make_ui_closure(
        &mut self,
        capture_base: u32,
        is_move: bool,
        params: Vec<HirParam>,
        body: HirExpr,
        ret_ty: HirTyId,
        span: Span,
    ) -> HirExpr {
        let id = self.next_synthetic_closure;
        self.next_synthetic_closure = self.next_synthetic_closure.wrapping_add(1);
        let param_tys = params.iter().map(|p| p.ty).collect();
        let closure_ty = self.hir.types.intern(HirTy::Closure {
            id,
            params: param_tys,
            ret: ret_ty,
        });
        let captures = collect_captures(&body, capture_base, is_move, &self.locals);
        HirExpr {
            kind: HirExprKind::Closure {
                id,
                is_move,
                params,
                captures,
                body: Box::new(body),
                ret_ty,
            },
            ty: closure_ty,
            span,
        }
    }

    fn local_expr(&self, local: HirLocalId, span: Span) -> HirExpr {
        let ty = self
            .locals
            .get(local.0 as usize)
            .map(|local| local.ty)
            .unwrap_or(self.error_ty);
        HirExpr {
            kind: HirExprKind::Local(local),
            ty,
            span,
        }
    }

    fn builtin_fn_call(
        &self,
        path: &str,
        substs: Vec<(u32, HirTyId)>,
        args: Vec<HirExpr>,
        ty: HirTyId,
        span: Span,
    ) -> HirExpr {
        HirExpr {
            kind: HirExprKind::Call {
                kind: HirCallKind::BuiltinFn {
                    path: path.to_string(),
                    substs,
                },
                args,
            },
            ty,
            span,
        }
    }

    fn builtin_assoc_call(
        &self,
        owner: &str,
        name: &str,
        substs: Vec<(u32, HirTyId)>,
        args: Vec<HirExpr>,
        ty: HirTyId,
        span: Span,
    ) -> HirExpr {
        HirExpr {
            kind: HirExprKind::Call {
                kind: HirCallKind::BuiltinAssoc {
                    owner: owner.to_string(),
                    name: name.to_string(),
                    substs,
                },
                args,
            },
            ty,
            span,
        }
    }

    /// Builds a builtin-method call. `receiver` pairs the receiver expression
    /// with its parameter mode (Hygiene-2 lint fix: the pair is grouped and the
    /// unused `&self` dropped to stay within clippy's argument limit; the
    /// constructed HIR is unchanged).
    fn builtin_method_call(
        owner: &str,
        name: &str,
        receiver: (HirExpr, ParamMode),
        substs: Vec<(u32, HirTyId)>,
        args: Vec<HirExpr>,
        ty: HirTyId,
        span: Span,
    ) -> HirExpr {
        let (receiver, receiver_mode) = receiver;
        HirExpr {
            kind: HirExprKind::Call {
                kind: HirCallKind::BuiltinMethod {
                    owner: owner.to_string(),
                    name: name.to_string(),
                    receiver: Box::new(receiver),
                    receiver_mode,
                    substs,
                },
                args,
            },
            ty,
            span,
        }
    }

    fn ui_key_none(&mut self, span: Span) -> HirExpr {
        let key_ty = self.hir.types.intern(HirTy::Struct(DEF_UI_KEY, Vec::new()));
        self.builtin_assoc_call("Key", "none", Vec::new(), Vec::new(), key_ty, span)
    }

    fn hir_let_stmt(&self, local: HirLocalId, init: HirExpr, mutable: bool, span: Span) -> HirStmt {
        let ty = self
            .locals
            .get(local.0 as usize)
            .map(|local| local.ty)
            .unwrap_or(self.error_ty);
        HirStmt {
            kind: HirStmtKind::Let {
                pattern: HirPattern {
                    kind: HirPatternKind::Binding { local, mutable },
                    ty,
                    span,
                },
                ty,
                init,
            },
            span,
        }
    }

    fn ui_vec_new(&mut self, elem_ty: HirTyId, span: Span) -> HirExpr {
        let vec_ty = self.hir.types.intern(HirTy::Struct(DEF_VEC, vec![elem_ty]));
        self.builtin_assoc_call("Vec", "new", Vec::new(), Vec::new(), vec_ty, span)
    }

    fn ui_vec_push(&self, vec_local: HirLocalId, value: HirExpr, span: Span) -> HirExpr {
        Self::builtin_method_call(
            "Vec",
            "push",
            (self.local_expr(vec_local, span), ParamMode::Mut),
            Vec::new(),
            vec![value],
            self.unit_ty,
            span,
        )
    }

    fn lower_ui_element(
        &mut self,
        element: &Element,
        current_context: HirLocalId,
        current_key: Option<HirLocalId>,
        next_slot: &mut u32,
    ) -> HirExpr {
        let node_ty = self
            .hir
            .types
            .intern(HirTy::Struct(DEF_UI_NODE, Vec::new()));
        let context_ty = self
            .hir
            .types
            .intern(HirTy::Struct(DEF_UI_CONTEXT, Vec::new()));
        let slot = *next_slot;
        *next_slot += 1;

        let symbol = match self
            .analysis
            .model
            .resolutions
            .get(&(element.span.file, element.id))
        {
            Some(Res::Function(symbol)) => *symbol,
            _ => {
                self.emit_error(
                    element.span,
                    format!(
                        "element `{}` has no resolved component symbol",
                        element.path.display_name()
                    ),
                );
                return HirExpr {
                    kind: HirExprKind::Error,
                    ty: node_ty,
                    span: element.span,
                };
            }
        };
        let Some(component) = self.analysis.model.components.get(&symbol).cloned() else {
            self.emit_error(
                element.span,
                format!(
                    "resolved element symbol {} is not registered as a component",
                    symbol.0
                ),
            );
            return HirExpr {
                kind: HirExprKind::Error,
                ty: node_ty,
                span: element.span,
            };
        };

        let semantic_substs = self.infer_component_type_args(&component, element);
        let mut hir_substs = Vec::new();
        let mut hir_subst_map = BTreeMap::new();
        for param in &component.generics {
            let ty = semantic_substs
                .get(param)
                .copied()
                .map(|ty| self.lower_ty(ty, element.span))
                .unwrap_or_else(|| self.hir.types.intern(HirTy::Param(param.0)));
            hir_substs.push((param.0, ty));
            hir_subst_map.insert(param.0, ty);
        }

        let mut stmts = Vec::new();
        let key = current_key
            .map(|local| self.local_expr(local, element.span))
            .unwrap_or_else(|| self.ui_key_none(element.span));
        let usize_ty = self.hir.types.intern(HirTy::Usize);
        let slot_expr = HirExpr {
            kind: HirExprKind::Const(HirConstVal::Uint(slot as u128)),
            ty: usize_ty,
            span: element.span,
        };
        let child_context_init = Self::builtin_method_call(
            "Context",
            "child",
            (
                self.local_expr(current_context, element.span),
                ParamMode::Borrow,
            ),
            Vec::new(),
            vec![slot_expr, key],
            context_ty,
            element.span,
        );
        let child_context =
            self.alloc_local(format!("__c{slot}"), context_ty, false, None, element.span);
        stmts.push(self.hir_let_stmt(child_context, child_context_init, false, element.span));

        // Property expressions are first evaluated into temporaries in written
        // order (§9.3.2), then rearranged into declaration order at the call.
        let mut property_temps = BTreeMap::<String, HirLocalId>::new();
        for (arg_index, arg) in element.properties.iter().enumerate() {
            let Some(decl) = component
                .props
                .iter()
                .find(|decl| decl.name == arg.name)
                .cloned()
            else {
                self.emit_error(
                    arg.span,
                    format!("cannot lower unknown component property `{}`", arg.name),
                );
                let value = self.lower_expr(&arg.value);
                let local =
                    self.alloc_local(format!("__t{arg_index}"), value.ty, false, None, arg.span);
                stmts.push(self.hir_let_stmt(local, value, false, arg.span));
                property_temps.insert(arg.name.clone(), local);
                continue;
            };
            if arg.name == "children" {
                self.emit_error(
                    arg.span,
                    "§9.3.2 specifies `__kids` as the `children` argument; explicit `children: expr` forwarding has no separate lowering rule",
                );
            }
            let value = self.lower_ui_prop_value(&arg.value, &decl, &hir_subst_map);
            let local =
                self.alloc_local(format!("__t{arg_index}"), value.ty, false, None, arg.span);
            stmts.push(self.hir_let_stmt(local, value, false, arg.span));
            property_temps.insert(arg.name.clone(), local);
        }

        let children_local = if component.children_index.is_some() {
            if element
                .properties
                .iter()
                .any(|property| property.name == "children")
            {
                self.emit_error(
                    element.span,
                    "§9.3.2 lowers the declared `children` property from a children block into `__kids`; explicit `children` property arguments are not specified",
                );
            }
            let kids_ty = self.hir.types.intern(HirTy::Struct(DEF_VEC, vec![node_ty]));
            let init = self.ui_vec_new(node_ty, element.span);
            let kids = self.alloc_local("__kids".into(), kids_ty, true, None, element.span);
            stmts.push(self.hir_let_stmt(kids, init, true, element.span));
            if let Some(children) = &element.children {
                let child_block =
                    self.lower_ui_view_block(children, child_context, current_key, kids, next_slot);
                stmts.extend(child_block.stmts);
            }
            Some(kids)
        } else {
            if element.children.is_some() {
                self.emit_error(
                    element.span,
                    "element has a children block but its semantic component signature has no `children` property",
                );
            }
            None
        };

        let mut call_args = vec![self.local_expr(child_context, element.span)];
        for (prop_index, prop) in component.props.iter().enumerate() {
            if component.children_index == Some(prop_index) {
                if let Some(kids) = children_local {
                    call_args.push(self.local_expr(kids, element.span));
                } else {
                    self.emit_error(
                        element.span,
                        "component declares `children` but no children vector was constructed",
                    );
                    call_args.push(HirExpr {
                        kind: HirExprKind::Error,
                        ty: self.error_ty,
                        span: element.span,
                    });
                }
            } else if let Some(&local) = property_temps.get(&prop.name) {
                call_args.push(self.local_expr(local, element.span));
            } else {
                let declared = self.lower_ty(prop.ty, element.span);
                let declared = self.hir.types.subst(declared, &hir_subst_map);
                let base = self.strip_hir_ref(declared);
                match self.hir.types.get(base).clone() {
                    HirTy::Enum(def, args) if def == DEF_OPTION => {
                        let inner = args.first().copied().unwrap_or(self.error_ty);
                        call_args.push(HirExpr {
                            kind: HirExprKind::UnitVariant {
                                def: DEF_OPTION,
                                variant: 0,
                                type_args: vec![inner],
                            },
                            ty: base,
                            span: element.span,
                        });
                    }
                    _ => {
                        self.emit_error(
                            element.span,
                            format!(
                                "missing required property `{}` reached HIR lowering",
                                prop.name
                            ),
                        );
                        call_args.push(HirExpr {
                            kind: HirExprKind::Error,
                            ty: self.error_ty,
                            span: element.span,
                        });
                    }
                }
            }
        }

        let call = HirExpr {
            kind: HirExprKind::Call {
                kind: HirCallKind::Function {
                    symbol,
                    substs: hir_substs,
                },
                args: call_args,
            },
            ty: node_ty,
            span: element.span,
        };
        HirExpr {
            kind: HirExprKind::Block(HirBlock {
                stmts,
                tail: Some(Box::new(call)),
                ty: node_ty,
                span: element.span,
            }),
            ty: node_ty,
            span: element.span,
        }
    }

    fn strip_hir_ref(&self, mut ty: HirTyId) -> HirTyId {
        for _ in 0..16 {
            match self.hir.types.try_get(ty) {
                Some(HirTy::Ref(_, inner)) => ty = *inner,
                _ => break,
            }
        }
        ty
    }

    fn infer_component_type_args(
        &self,
        component: &ComponentInfo,
        element: &Element,
    ) -> BTreeMap<nexa_sema::types::ParamId, TyId> {
        let generics: BTreeSet<_> = component.generics.iter().copied().collect();
        let mut substitutions = BTreeMap::new();
        for arg in &element.properties {
            let Some(prop) = component.props.iter().find(|prop| prop.name == arg.name) else {
                continue;
            };
            let Some(&actual_ty) = self
                .analysis
                .model
                .expr_types
                .get(&(arg.value.span.file, arg.value.id))
            else {
                continue;
            };
            self.infer_component_type(prop.ty, actual_ty, &generics, &mut substitutions);
        }
        substitutions
    }

    fn infer_component_type(
        &self,
        expected: TyId,
        actual: TyId,
        generics: &BTreeSet<nexa_sema::types::ParamId>,
        substitutions: &mut BTreeMap<nexa_sema::types::ParamId, TyId>,
    ) {
        let expected = self.analysis.model.types.resolve(expected);
        let actual = self.analysis.model.types.resolve(actual);
        let expected_form = self.analysis.model.types.ty(expected).clone();
        let actual_form = self.analysis.model.types.ty(actual).clone();
        if let Ty::Reference(_, inner) = expected_form {
            self.infer_component_type(inner, actual, generics, substitutions);
            return;
        }
        if let Ty::Reference(_, inner) = actual_form {
            self.infer_component_type(expected, inner, generics, substitutions);
            return;
        }
        match (expected_form, actual_form) {
            (Ty::Param(param), _) if generics.contains(&param) => {
                substitutions.entry(param).or_insert(actual);
            }
            (Ty::Struct(def, expected_args), Ty::Closure(_, params, _))
                if def == DEF_UI_HANDLER =>
            {
                if let (Some(expected_event), Some(actual_event)) =
                    (expected_args.first(), params.first())
                {
                    self.infer_component_type(
                        *expected_event,
                        *actual_event,
                        generics,
                        substitutions,
                    );
                }
            }
            (Ty::Struct(def, expected_args), Ty::Function(params, _)) if def == DEF_UI_HANDLER => {
                if let (Some(expected_event), Some(actual_event)) =
                    (expected_args.first(), params.first())
                {
                    self.infer_component_type(
                        *expected_event,
                        *actual_event,
                        generics,
                        substitutions,
                    );
                }
            }
            (Ty::Enum(def, expected_args), actual_form) if def == DEF_OPTION => {
                let Some(expected_inner) = expected_args.first().copied() else {
                    return;
                };
                if let Ty::Enum(actual_def, actual_args) = actual_form
                    && actual_def == DEF_OPTION
                {
                    if let Some(actual_inner) = actual_args.first().copied() {
                        self.infer_component_type(
                            expected_inner,
                            actual_inner,
                            generics,
                            substitutions,
                        );
                    }
                } else {
                    // O1/O2 permit a property declared Option<T> to receive
                    // either an Option<T> or a bare T wrapped by lowering.
                    self.infer_component_type(expected_inner, actual, generics, substitutions);
                }
            }
            (Ty::Struct(def, expected_args), Ty::Struct(actual_def, actual_args))
                if def == actual_def =>
            {
                for (expected_arg, actual_arg) in expected_args.into_iter().zip(actual_args) {
                    self.infer_component_type(expected_arg, actual_arg, generics, substitutions);
                }
            }
            (Ty::Enum(def, expected_args), Ty::Enum(actual_def, actual_args))
                if def == actual_def =>
            {
                for (expected_arg, actual_arg) in expected_args.into_iter().zip(actual_args) {
                    self.infer_component_type(expected_arg, actual_arg, generics, substitutions);
                }
            }
            (Ty::Tuple(expected_args), Ty::Tuple(actual_args)) => {
                for (expected_arg, actual_arg) in expected_args.into_iter().zip(actual_args) {
                    self.infer_component_type(expected_arg, actual_arg, generics, substitutions);
                }
            }
            (Ty::Array(expected, _), Ty::Array(actual, _))
            | (Ty::Slice(expected), Ty::Slice(actual))
            | (Ty::Future(expected), Ty::Future(actual)) => {
                self.infer_component_type(expected, actual, generics, substitutions);
            }
            (
                Ty::Closure(_, expected_params, expected_ret),
                Ty::Closure(_, actual_params, actual_ret),
            )
            | (
                Ty::Function(expected_params, expected_ret),
                Ty::Function(actual_params, actual_ret),
            ) => {
                for (expected, actual) in expected_params.into_iter().zip(actual_params) {
                    self.infer_component_type(expected, actual, generics, substitutions);
                }
                self.infer_component_type(expected_ret, actual_ret, generics, substitutions);
            }
            _ => {}
        }
    }

    fn lower_ui_prop_value(
        &mut self,
        expr: &Expr,
        prop: &nexa_sema::model::ComponentPropInfo,
        substitutions: &BTreeMap<u32, HirTyId>,
    ) -> HirExpr {
        let declared_hir = self.lower_ty(prop.ty, expr.span);
        let declared_hir = self.hir.types.subst(declared_hir, substitutions);
        let declared_base = self.strip_hir_ref(declared_hir);
        let semantic_base = match self.analysis.model.types.deep_resolved(prop.ty) {
            Ty::Reference(_, inner) => inner,
            _ => prop.ty,
        };
        let semantic_form = self.analysis.model.types.deep_resolved(semantic_base);
        let actual_semantic = self
            .analysis
            .model
            .expr_types
            .get(&(expr.span.file, expr.id))
            .copied();

        let (option_inner_hir, option_inner_semantic) = match self.hir.types.get(declared_base) {
            HirTy::Enum(def, args) if *def == DEF_OPTION => (
                args.first().copied(),
                match &semantic_form {
                    Ty::Enum(sem_def, args) if *sem_def == DEF_OPTION => args.first().copied(),
                    _ => None,
                },
            ),
            _ => (None, None),
        };
        if let (Some(inner_hir), Some(inner_semantic)) = (option_inner_hir, option_inner_semantic) {
            let handler_inner = matches!(
                self.hir.types.get(self.strip_hir_ref(inner_hir)),
                HirTy::Struct(def, _) if *def == DEF_UI_HANDLER
            );
            let is_closure_or_fn = actual_semantic
                .map(|ty| self.semantic_is_callable(ty))
                .unwrap_or(false);
            if handler_inner && is_closure_or_fn {
                let wrapped = self.lower_ui_handler_value(expr, inner_hir, inner_semantic);
                return self.option_some(wrapped, inner_hir, declared_base, expr.span);
            }
            let is_already_option = actual_semantic
                .map(|ty| self.semantic_is_option(ty))
                .unwrap_or(false);
            if is_already_option {
                return self.lower_expr(expr);
            }
            let value = self.lower_expr(expr);
            return self.option_some(value, inner_hir, declared_base, expr.span);
        }

        let is_handler = matches!(
            self.hir.types.get(declared_base),
            HirTy::Struct(def, _) if *def == DEF_UI_HANDLER
        );
        if is_handler
            && actual_semantic
                .map(|ty| self.semantic_is_callable(ty))
                .unwrap_or(false)
        {
            let semantic_event = match &semantic_form {
                Ty::Struct(def, args) if *def == DEF_UI_HANDLER => args.first().copied(),
                _ => None,
            };
            if let Some(event) = semantic_event {
                return self.lower_ui_handler_value(expr, declared_base, event);
            }
        }
        self.lower_expr(expr)
    }

    fn semantic_is_callable(&self, ty: TyId) -> bool {
        match self.analysis.model.types.deep_resolved(ty) {
            Ty::Closure(_, _, _) | Ty::Function(_, _) => true,
            Ty::Reference(_, inner) => self.semantic_is_callable(inner),
            _ => false,
        }
    }

    fn semantic_is_option(&self, ty: TyId) -> bool {
        match self.analysis.model.types.deep_resolved(ty) {
            Ty::Enum(def, _) if def == DEF_OPTION => true,
            Ty::Reference(_, inner) => self.semantic_is_option(inner),
            _ => false,
        }
    }

    fn lower_ui_handler_value(
        &mut self,
        expr: &Expr,
        handler_ty: HirTyId,
        semantic_handler_ty: TyId,
    ) -> HirExpr {
        let async_handler = self.semantic_callable_returns_future(expr);
        let name = if async_handler { "new_async" } else { "new" };
        let closure = self.lower_expr(expr);
        let _ = semantic_handler_ty; // retained at the call site for type matching/debugging
        self.builtin_assoc_call(
            "Handler",
            name,
            Vec::new(),
            vec![closure],
            self.strip_hir_ref(handler_ty),
            expr.span,
        )
    }

    fn semantic_callable_returns_future(&self, expr: &Expr) -> bool {
        let Some(&ty) = self
            .analysis
            .model
            .expr_types
            .get(&(expr.span.file, expr.id))
        else {
            return false;
        };
        let ret = match self.analysis.model.types.deep_resolved(ty) {
            Ty::Closure(_, _, ret) | Ty::Function(_, ret) => Some(ret),
            Ty::Reference(_, inner) => match self.analysis.model.types.deep_resolved(inner) {
                Ty::Closure(_, _, ret) | Ty::Function(_, ret) => Some(ret),
                _ => None,
            },
            _ => None,
        };
        ret.is_some_and(|ret| matches!(self.analysis.model.types.deep_resolved(ret), Ty::Future(_)))
    }

    fn option_some(
        &mut self,
        value: HirExpr,
        inner_ty: HirTyId,
        option_ty: HirTyId,
        span: Span,
    ) -> HirExpr {
        self.builtin_variant_call(DEF_OPTION, 1, vec![inner_ty], vec![value], option_ty, span)
    }

    fn builtin_variant_call(
        &self,
        def: DefId,
        variant: usize,
        type_args: Vec<HirTyId>,
        args: Vec<HirExpr>,
        ty: HirTyId,
        span: Span,
    ) -> HirExpr {
        HirExpr {
            kind: HirExprKind::Call {
                kind: HirCallKind::Variant {
                    def,
                    variant,
                    type_args,
                },
                args,
            },
            ty,
            span,
        }
    }

    fn lower_ui_view_block(
        &mut self,
        view: &ViewBlock,
        context: HirLocalId,
        key: Option<HirLocalId>,
        kids: HirLocalId,
        next_slot: &mut u32,
    ) -> HirBlock {
        let mut stmts = Vec::new();
        for entry in &view.entries {
            match entry {
                ViewEntry::Let(stmt) => {
                    if let Some(stmt) = self.lower_stmt(stmt) {
                        stmts.push(stmt);
                    }
                }
                ViewEntry::Node(node) => {
                    stmts
                        .extend(self.lower_ui_view_node_stmts(node, context, key, kids, next_slot));
                }
            }
        }
        HirBlock {
            stmts,
            tail: None,
            ty: self.unit_ty,
            span: view.span,
        }
    }

    fn lower_ui_view_node_stmts(
        &mut self,
        node: &ViewNode,
        context: HirLocalId,
        key: Option<HirLocalId>,
        kids: HirLocalId,
        next_slot: &mut u32,
    ) -> Vec<HirStmt> {
        match node {
            ViewNode::Element(element) => {
                let value = self.lower_ui_element(element, context, key, next_slot);
                vec![HirStmt {
                    kind: HirStmtKind::Expr(self.ui_vec_push(kids, value, element.span)),
                    span: element.span,
                }]
            }
            ViewNode::If(view_if) => vec![HirStmt {
                kind: HirStmtKind::Expr(self.lower_ui_if(view_if, context, key, kids, next_slot)),
                span: view_if.span,
            }],
            ViewNode::For(view_for) => self.lower_ui_for(view_for, context, kids, next_slot),
            ViewNode::Match(view_match) => vec![HirStmt {
                kind: HirStmtKind::Expr(
                    self.lower_ui_match(view_match, context, key, kids, next_slot),
                ),
                span: view_match.span,
            }],
            ViewNode::Embed(embed) => {
                let value = self.lower_ui_embed(embed, kids);
                vec![HirStmt {
                    kind: HirStmtKind::Expr(value),
                    span: embed.span,
                }]
            }
            ViewNode::Error => {
                self.emit_error(view_node_span(node), "cannot lower recovered UI view node");
                vec![HirStmt {
                    kind: HirStmtKind::Expr(HirExpr {
                        kind: HirExprKind::Error,
                        ty: self.error_ty,
                        span: view_node_span(node),
                    }),
                    span: view_node_span(node),
                }]
            }
        }
    }

    fn lower_ui_if(
        &mut self,
        view_if: &ViewIf,
        context: HirLocalId,
        key: Option<HirLocalId>,
        kids: HirLocalId,
        next_slot: &mut u32,
    ) -> HirExpr {
        let condition = self.lower_expr(&view_if.condition);
        let then_branch =
            self.lower_ui_view_block(&view_if.then_block, context, key, kids, next_slot);
        let else_branch = view_if.else_branch.as_ref().map(|branch| match branch {
            ViewElseBranch::Block(block) => {
                let lowered = self.lower_ui_view_block(block, context, key, kids, next_slot);
                Box::new(HirExpr {
                    kind: HirExprKind::Block(lowered),
                    ty: self.unit_ty,
                    span: block.span,
                })
            }
            ViewElseBranch::If(inner) => {
                Box::new(self.lower_ui_if(inner, context, key, kids, next_slot))
            }
        });
        HirExpr {
            kind: HirExprKind::If {
                cond: Box::new(condition),
                then_branch,
                else_branch,
            },
            ty: self.unit_ty,
            span: view_if.span,
        }
    }

    fn lower_ui_match(
        &mut self,
        view_match: &ViewMatch,
        context: HirLocalId,
        key: Option<HirLocalId>,
        kids: HirLocalId,
        next_slot: &mut u32,
    ) -> HirExpr {
        let scrutinee = self.lower_expr(&view_match.scrutinee);
        let fallback_pattern_ty = self.hir.types.strip_refs(scrutinee.ty);
        let mut arms = Vec::with_capacity(view_match.arms.len());
        for arm in &view_match.arms {
            let pattern_ty = self
                .analysis
                .model
                .pattern_types
                .get(&(
                    arm.pattern.span.file,
                    arm.pattern.span.start.0,
                    arm.pattern.span.end.0,
                ))
                .copied()
                .map(|ty| self.lower_ty(ty, arm.pattern.span))
                .unwrap_or(fallback_pattern_ty);
            let pattern = self.lower_pattern(&arm.pattern, pattern_ty, false);
            let guard = arm.guard.as_ref().map(|guard| self.lower_expr(guard));
            let body = match &arm.body {
                ViewArmBody::Block(block) => {
                    let lowered = self.lower_ui_view_block(block, context, key, kids, next_slot);
                    HirExpr {
                        kind: HirExprKind::Block(lowered),
                        ty: self.unit_ty,
                        span: block.span,
                    }
                }
                ViewArmBody::Node(node) => {
                    let stmts = self.lower_ui_view_node_stmts(node, context, key, kids, next_slot);
                    HirExpr {
                        kind: HirExprKind::Block(HirBlock {
                            stmts,
                            tail: None,
                            ty: self.unit_ty,
                            span: view_node_span(node),
                        }),
                        ty: self.unit_ty,
                        span: view_node_span(node),
                    }
                }
            };
            arms.push(HirMatchArm {
                pattern,
                guard,
                body,
                span: arm.span,
            });
        }
        HirExpr {
            kind: HirExprKind::Match {
                scrutinee: Box::new(scrutinee),
                arms,
            },
            ty: self.unit_ty,
            span: view_match.span,
        }
    }

    fn lower_ui_for(
        &mut self,
        view_for: &ViewFor,
        parent_context: HirLocalId,
        kids: HirLocalId,
        next_slot: &mut u32,
    ) -> Vec<HirStmt> {
        let iter = self.lower_expr(&view_for.iterator);
        let pattern_ty = self.lower_for_pattern_ty(
            &view_for.pattern,
            &view_for.iterator,
            iter.ty,
            view_for.span,
        );
        let mut prefix = Vec::new();
        let counter = if view_for.key.is_none() {
            let usize_ty = self.hir.types.intern(HirTy::Usize);
            let counter = self.alloc_local("__i".into(), usize_ty, true, None, view_for.span);
            prefix.push(self.hir_let_stmt(
                counter,
                HirExpr {
                    kind: HirExprKind::Const(HirConstVal::Uint(0)),
                    ty: usize_ty,
                    span: view_for.span,
                },
                true,
                view_for.span,
            ));
            Some(counter)
        } else {
            None
        };
        // The key is evaluated per iteration and may refer to bindings
        // introduced by this pattern.
        let pattern = self.lower_pattern(&view_for.pattern, pattern_ty, false);

        // `key`, its keyed context, and every view entry are inside the loop
        // body so a keyed expression is evaluated once for each bound pattern.
        let key_ty = self.hir.types.intern(HirTy::Struct(DEF_UI_KEY, Vec::new()));
        let key_local = self.alloc_local("__k".into(), key_ty, false, None, view_for.span);
        let key_value = if let Some(key_expr) = &view_for.key {
            let value = self.lower_expr(key_expr);
            self.builtin_assoc_call(
                "Key",
                "from",
                Vec::new(),
                vec![value],
                key_ty,
                key_expr.span,
            )
        } else {
            let counter = counter.expect("unkeyed loop counter is allocated above");
            self.builtin_assoc_call(
                "Key",
                "index",
                Vec::new(),
                vec![self.local_expr(counter, view_for.span)],
                key_ty,
                view_for.span,
            )
        };
        let mut body_stmts = vec![self.hir_let_stmt(key_local, key_value, false, view_for.span)];

        let context_ty = self
            .hir
            .types
            .intern(HirTy::Struct(DEF_UI_CONTEXT, Vec::new()));
        let context_init = Self::builtin_method_call(
            "Context",
            "keyed",
            (
                self.local_expr(parent_context, view_for.span),
                ParamMode::Borrow,
            ),
            Vec::new(),
            vec![self.local_expr(key_local, view_for.span)],
            context_ty,
            view_for.span,
        );
        let child_context = self.alloc_local("__cf".into(), context_ty, false, None, view_for.span);
        body_stmts.push(self.hir_let_stmt(child_context, context_init, false, view_for.span));

        let view_body = self.lower_ui_view_block(
            &view_for.body,
            child_context,
            Some(key_local),
            kids,
            next_slot,
        );
        body_stmts.extend(view_body.stmts);
        if let Some(counter) = counter {
            let one = HirExpr {
                kind: HirExprKind::Const(HirConstVal::Uint(1)),
                ty: self.hir.types.intern(HirTy::Usize),
                span: view_for.span,
            };
            let increment = HirExpr {
                kind: HirExprKind::Assign {
                    target: Box::new(self.local_expr(counter, view_for.span)),
                    value: Box::new(one),
                    op: Some(HirBinaryOp::Add),
                },
                ty: self.unit_ty,
                span: view_for.span,
            };
            body_stmts.push(HirStmt {
                kind: HirStmtKind::Expr(increment),
                span: view_for.span,
            });
        }

        let loop_expr = HirExpr {
            kind: HirExprKind::For {
                pattern,
                iter: Box::new(iter),
                body: HirBlock {
                    stmts: body_stmts,
                    tail: None,
                    ty: self.unit_ty,
                    span: view_for.body.span,
                },
            },
            ty: self.unit_ty,
            span: view_for.span,
        };
        prefix.push(HirStmt {
            kind: HirStmtKind::Expr(loop_expr),
            span: view_for.span,
        });
        prefix
    }

    fn lower_for_pattern_ty(
        &mut self,
        pattern: &Pattern,
        iterator: &Expr,
        iter_ty: HirTyId,
        span: Span,
    ) -> HirTyId {
        let pattern_key = (pattern.span.file, pattern.span.start.0, pattern.span.end.0);
        if let Some(&semantic_ty) = self.analysis.model.pattern_types.get(&pattern_key)
            && !self.analysis.model.types.contains_infer(semantic_ty)
        {
            return self.lower_ty(semantic_ty, pattern.span);
        }

        // The sema pattern side table can retain an inference variable for an
        // iterator binding (notably through generic closure parameters). The
        // iterator receiver still carries the concrete collection element
        // type, so recover the already-checked IntoIterator item type from it
        // rather than emitting `HirTy::Error`.
        if let ExprKind::Call { callee, .. } = &iterator.kind
            && let ExprKind::Field { target, field } = &callee.kind
            && matches!(field.as_str(), "iter" | "iter_mut")
            && let Some(&receiver_ty) = self
                .analysis
                .model
                .expr_types
                .get(&(target.span.file, target.id))
        {
            let mut semantic_ty = self.analysis.model.types.resolve(receiver_ty);
            while let Ty::Reference(_, inner) = self.analysis.model.types.ty(semantic_ty) {
                semantic_ty = *inner;
            }
            let semantic_item = match self.analysis.model.types.ty(semantic_ty) {
                Ty::Struct(def, args) if *def == DEF_VEC => args.first().copied(),
                Ty::Array(item, _) | Ty::Slice(item) => Some(*item),
                _ => None,
            };
            if let Some(item_ty) = semantic_item {
                let item_ty = self.lower_ty(item_ty, pattern.span);
                let mode = if field == "iter_mut" {
                    HirRefMode::Mut
                } else {
                    HirRefMode::Borrow
                };
                return self.hir.types.intern(HirTy::Ref(mode, item_ty));
            }
        }

        self.ui_iter_element_ty(iter_ty, span)
    }

    fn ui_iter_element_ty(&mut self, iter_ty: HirTyId, span: Span) -> HirTyId {
        let base = self.hir.types.strip_refs(iter_ty);
        match self.hir.types.get(base).clone() {
            HirTy::Struct(def, args) if def == DEF_ITER => args
                .first()
                .copied()
                .map(|inner| self.hir.types.intern(HirTy::Ref(HirRefMode::Borrow, inner)))
                .unwrap_or(self.error_ty),
            HirTy::Struct(def, args) if def == DEF_ITER_MUT => args
                .first()
                .copied()
                .map(|inner| self.hir.types.intern(HirTy::Ref(HirRefMode::Mut, inner)))
                .unwrap_or(self.error_ty),
            HirTy::Struct(def, args) if def == DEF_RANGE || def == DEF_VEC => {
                args.first().copied().unwrap_or(self.error_ty)
            }
            HirTy::Array(inner, _) | HirTy::Slice(inner) => inner,
            _ => {
                self.emit_error(
                    span,
                    "cannot determine `for` pattern type from its iterable",
                );
                self.error_ty
            }
        }
    }

    fn lower_ui_embed(&mut self, embed: &nexa_ast::ViewEmbed, kids: HirLocalId) -> HirExpr {
        let value = self.lower_expr(&embed.expr);
        let base_ty = self.hir.types.strip_refs(value.ty);
        match self.hir.types.get(base_ty).clone() {
            HirTy::Struct(def, _) if def == DEF_UI_NODE => {
                self.ui_vec_push(kids, value, embed.span)
            }
            HirTy::Struct(def, args) if def == DEF_VEC => {
                let node_ty = self
                    .hir
                    .types
                    .intern(HirTy::Struct(DEF_UI_NODE, Vec::new()));
                if args.first().copied() != Some(node_ty) {
                    self.emit_error(
                        embed.span,
                        "embedded vector does not have element type `ui::Node`",
                    );
                    return HirExpr {
                        kind: HirExprKind::Error,
                        ty: self.error_ty,
                        span: embed.span,
                    };
                }
                let local = self.alloc_local("__n".into(), node_ty, false, None, embed.span);
                let pattern = HirPattern {
                    kind: HirPatternKind::Binding {
                        local,
                        mutable: false,
                    },
                    ty: node_ty,
                    span: embed.span,
                };
                let push = self.ui_vec_push(kids, self.local_expr(local, embed.span), embed.span);
                HirExpr {
                    kind: HirExprKind::For {
                        pattern,
                        iter: Box::new(value),
                        body: HirBlock {
                            stmts: vec![HirStmt {
                                kind: HirStmtKind::Expr(push),
                                span: embed.span,
                            }],
                            tail: None,
                            ty: self.unit_ty,
                            span: embed.span,
                        },
                    },
                    ty: self.unit_ty,
                    span: embed.span,
                }
            }
            _ => {
                self.emit_error(
                    embed.span,
                    "embed must lower from `ui::Node` or `Vec<ui::Node>`",
                );
                HirExpr {
                    kind: HirExprKind::Error,
                    ty: self.error_ty,
                    span: embed.span,
                }
            }
        }
    }

    fn lower_ty(&mut self, id: TyId, span: Span) -> HirTyId {
        if let Some(&cached) = self.ty_cache.get(&id) {
            return cached;
        }
        let mut visiting = BTreeSet::new();
        let res = self.lower_ty_inner(id, span, &mut visiting);
        self.ty_cache.insert(id, res);
        res
    }

    fn lower_ty_inner(&mut self, id: TyId, span: Span, visiting: &mut BTreeSet<TyId>) -> HirTyId {
        let resolved_id = self.analysis.model.types.resolve(id);
        if !visiting.insert(resolved_id) {
            return self.error_ty;
        }
        let form = self.analysis.model.types.ty(resolved_id).clone();
        let out = match form {
            Ty::Unit => HirTy::Unit,
            Ty::Never => HirTy::Never,
            Ty::Bool => HirTy::Bool,
            Ty::I8 => HirTy::I8,
            Ty::I16 => HirTy::I16,
            Ty::I32 => HirTy::I32,
            Ty::I64 => HirTy::I64,
            Ty::I128 => HirTy::I128,
            Ty::Isize => HirTy::Isize,
            Ty::U8 => HirTy::U8,
            Ty::U16 => HirTy::U16,
            Ty::U32 => HirTy::U32,
            Ty::U64 => HirTy::U64,
            Ty::U128 => HirTy::U128,
            Ty::Usize => HirTy::Usize,
            Ty::F32 => HirTy::F32,
            Ty::F64 => HirTy::F64,
            Ty::Char => HirTy::Char,
            Ty::String => HirTy::String,
            Ty::Str => HirTy::Str,
            Ty::Tuple(elems) => {
                if elems.is_empty() {
                    HirTy::Unit
                } else {
                    HirTy::Tuple(
                        elems
                            .into_iter()
                            .map(|e| self.lower_ty_inner(e, span, visiting))
                            .collect(),
                    )
                }
            }
            Ty::Array(inner, len) => {
                let inner = self.lower_ty_inner(inner, span, visiting);
                HirTy::Array(inner, len)
            }
            Ty::Slice(inner) => {
                let inner = self.lower_ty_inner(inner, span, visiting);
                HirTy::Slice(inner)
            }
            Ty::Struct(def, args) => {
                let args = args
                    .into_iter()
                    .map(|a| self.lower_ty_inner(a, span, visiting))
                    .collect();
                HirTy::Struct(def, args)
            }
            Ty::Enum(def, args) => {
                let args = args
                    .into_iter()
                    .map(|a| self.lower_ty_inner(a, span, visiting))
                    .collect();
                HirTy::Enum(def, args)
            }
            Ty::Reference(mode, inner) => {
                let inner = self.lower_ty_inner(inner, span, visiting);
                let hmode = match mode {
                    RefMode::Borrow => HirRefMode::Borrow,
                    RefMode::Mut => HirRefMode::Mut,
                };
                // Normalize `borrow str` -> `str`? Keep explicit `Ref` so
                // borrow/value semantics match sema; MIR handles fat-pointer ABI.
                HirTy::Ref(hmode, inner)
            }
            Ty::Pointer(mutable, inner) => {
                let inner = self.lower_ty_inner(inner, span, visiting);
                HirTy::RawPtr { mutable, inner }
            }
            Ty::Function(params, ret) => {
                let params = params
                    .into_iter()
                    .map(|p| self.lower_ty_inner(p, span, visiting))
                    .collect();
                let ret = self.lower_ty_inner(ret, span, visiting);
                HirTy::FnPtr { params, ret }
            }
            Ty::Closure(cid, params, ret) => {
                let params = params
                    .into_iter()
                    .map(|p| self.lower_ty_inner(p, span, visiting))
                    .collect();
                let ret = self.lower_ty_inner(ret, span, visiting);
                HirTy::Closure {
                    id: cid.0,
                    params,
                    ret,
                }
            }
            Ty::Future(inner) => {
                let inner = self.lower_ty_inner(inner, span, visiting);
                HirTy::Future(inner)
            }
            Ty::Param(p) => HirTy::Param(p.0),
            Ty::Infer(_) => {
                if self.analysis.model.types.is_int_infer(resolved_id) {
                    HirTy::I32
                } else if self.analysis.model.types.is_float_infer(resolved_id) {
                    HirTy::F64
                } else {
                    self.emit_error(span, "unresolved inference variable during HIR lowering");
                    HirTy::Error
                }
            }
            Ty::Foreign(_) => HirTy::Unit,
        };
        visiting.remove(&resolved_id);
        self.hir.types.intern(out)
    }

    fn alloc_local(
        &mut self,
        name: String,
        ty: HirTyId,
        mutable: bool,
        mode: Option<ParamMode>,
        span: Span,
    ) -> HirLocalId {
        let id = HirLocalId(self.locals.len() as u32);
        let is_copy = self.hir.types.is_copy(ty, &self.hir.defs, &self.hir.impls);
        let needs_drop = self
            .hir
            .types
            .needs_drop(ty, &self.hir.defs, &self.hir.impls);
        self.locals.push(HirLocal {
            id,
            name,
            ty,
            mutable,
            mode,
            is_copy,
            needs_drop,
            span,
        });
        id
    }

    fn lower_function(&mut self, entry: &AnalyzedFn) -> Option<HirFn> {
        let body_ast = entry.body.as_ref()?;
        self.current_fn_symbol = Some(entry.symbol);
        self.local_map.clear();
        self.locals.clear();
        self.local_const_exprs.clear();

        let sig = self
            .analysis
            .model
            .signatures
            .get(&entry.symbol)
            .cloned()
            .unwrap_or_default();
        let ret_ty = sig
            .ret
            .map(|r| self.lower_ty(r, entry.span))
            .unwrap_or(self.unit_ty);
        self.current_ret_ty = ret_ty;

        let mut params = Vec::with_capacity(entry.params.len());
        for (idx, param) in entry.params.iter().enumerate() {
            let pdecl = sig.params.get(idx);
            let pty = pdecl
                .map(|p| self.lower_ty(p.ty, param.span))
                .unwrap_or(self.error_ty);
            let (name, mutable, extra_pat) = match &param.pattern.kind {
                PatternKind::Binding { name, mutable } => {
                    (name.clone(), *mutable || param.mode == ParamMode::Mut, None)
                }
                PatternKind::Wildcard => (format!("_arg{idx}"), false, None),
                _ => (format!("_arg{idx}"), false, Some(param.pattern.clone())),
            };
            let local = self.alloc_local(name.clone(), pty, mutable, Some(param.mode), param.span);
            if let Some(sym) = self.find_pattern_binding(&param.pattern).or_else(|| {
                pdecl.and_then(|p| {
                    if p.symbol.0 != u32::MAX {
                        Some(p.symbol)
                    } else {
                        None
                    }
                })
            }) {
                self.local_map.insert(sym, local);
            }
            let lowered_pat = extra_pat.map(|p| self.lower_pattern(&p, pty, false));
            params.push(HirParam {
                local,
                name,
                mode: param.mode,
                ty: pty,
                receiver: param.receiver,
                pattern: lowered_pat,
                span: param.span,
            });
        }

        let mut body = match body_ast {
            FunctionBody::Expression(expr) => self.lower_expr(expr),
            FunctionBody::Block(block) => {
                let b = self.lower_block(block, Some(ret_ty));
                canonicalize_fn_body(b, ret_ty)
            }
        };

        // If `body` is a block with trailing `return e`, canonicalize once more.
        if let HirExprKind::Block(b) = body.kind {
            body = canonicalize_fn_body(b, ret_ty);
        }

        let module_path = self
            .module_paths
            .get(&entry.module)
            .cloned()
            .unwrap_or_else(|| {
                self.analysis
                    .model
                    .symbols
                    .module(entry.module)
                    .path
                    .clone()
            });

        let mut generics = entry.generics.iter().map(|p| p.0).collect::<Vec<_>>();
        if generics.is_empty() && !sig.generics.is_empty() {
            generics = sig.generics.iter().map(|p| p.0).collect();
        }
        generics.sort_unstable();
        generics.dedup();

        Some(HirFn {
            symbol: entry.symbol,
            module: entry.module,
            module_path,
            name: entry.name.clone(),
            is_pub: entry.visibility == Visibility::Public,
            is_async: entry.is_async,
            generics,
            params,
            ret_ty,
            locals: std::mem::take(&mut self.locals),
            body,
            impl_id: entry.impl_id,
            trait_id: entry.trait_id,
            span: entry.span,
        })
    }

    fn find_pattern_binding(&self, pat: &Pattern) -> Option<SymbolId> {
        self.analysis
            .model
            .pattern_bindings
            .get(&(pat.span.file, pat.span.start.0, pat.span.end.0))
            .copied()
    }

    fn expr_ty(&mut self, expr: &Expr) -> HirTyId {
        match self
            .analysis
            .model
            .expr_types
            .get(&(expr.span.file, expr.id))
            .copied()
        {
            Some(tid) => self.lower_ty(tid, expr.span),
            None => self.error_ty,
        }
    }

    fn lower_block(&mut self, block: &Block, _expected: Option<HirTyId>) -> HirBlock {
        let mut stmts = Vec::new();
        for stmt in &block.statements {
            if let Some(s) = self.lower_stmt(stmt) {
                stmts.push(s);
            }
        }
        let tail = block.tail.as_deref().map(|e| Box::new(self.lower_expr(e)));
        let ty = if let Some(t) = &tail {
            t.ty
        } else if stmts
            .iter()
            .any(|s| matches!(&s.kind, HirStmtKind::Expr(e) if e.ty == self.never_ty))
        {
            self.never_ty
        } else {
            self.unit_ty
        };
        let mut lowered = HirBlock {
            stmts,
            tail,
            ty,
            span: block.span,
        };
        // Compact permits a final unit expression without a terminator while
        // Pro spells the same expression with `;`. Canonicalize either form
        // to the block tail whenever the expression has the block's result
        // type (including `()`), preserving preceding statements.
        if lowered.tail.is_none()
            && lowered.ty == self.unit_ty
            && let Some(HirStmt {
                kind: HirStmtKind::Expr(expr),
                ..
            }) = lowered.stmts.last()
            && expr.ty == self.unit_ty
        {
            let HirStmt {
                kind: HirStmtKind::Expr(expr),
                ..
            } = lowered.stmts.pop().expect("last statement checked above")
            else {
                unreachable!("last statement checked above");
            };
            lowered.tail = Some(Box::new(expr));
        }
        lowered
    }

    fn lower_stmt(&mut self, stmt: &Stmt) -> Option<HirStmt> {
        match &stmt.kind {
            StmtKind::Error => {
                self.emit_error(stmt.span, "cannot lower syntax error statement");
                None
            }
            StmtKind::Let {
                mutable,
                pattern,
                initializer,
                ..
            } => {
                let init = self.lower_expr(initializer);
                let pat_ty = self
                    .analysis
                    .model
                    .pattern_types
                    .get(&(pattern.span.file, pattern.span.start.0, pattern.span.end.0))
                    .copied()
                    .map(|t| self.lower_ty(t, pattern.span))
                    .unwrap_or(init.ty);
                // Struct/tuple binding patterns can have a field's type recorded
                // when shorthand fired; prefer `init.ty` for composite patterns.
                let bound_ty = match &pattern.kind {
                    PatternKind::Binding { .. } | PatternKind::Wildcard => pat_ty,
                    _ => init.ty,
                };
                let pat = self.lower_pattern(pattern, bound_ty, *mutable);
                Some(HirStmt {
                    kind: HirStmtKind::Let {
                        pattern: pat,
                        ty: bound_ty,
                        init,
                    },
                    span: stmt.span,
                })
            }
            StmtKind::Const(cdecl) => {
                // Local constants are folded in `local_const_values`; if we have
                // a symbol without a folded value, store its lowered expr.
                if let Some(val_ast) = &cdecl.value {
                    let span = val_ast.span;
                    if let Some((&sym, _)) = self
                        .analysis
                        .model
                        .symbols
                        .symbols()
                        .iter()
                        .enumerate()
                        .find(|(_, s)| {
                            s.name == cdecl.name
                                && s.span == span
                                && matches!(s.kind, nexa_sema::symbols::SymbolKind::Const)
                        })
                        .map(|(i, s)| (&s.id, i))
                        && !self.analysis.model.local_const_values.contains_key(&sym)
                    {
                        let lowered = self.lower_expr(val_ast);
                        self.local_const_exprs.insert(sym, lowered);
                    }
                }
                None
            }
            StmtKind::Defer(expr) => {
                let lowered = self.lower_expr(expr);
                Some(HirStmt {
                    kind: HirStmtKind::Defer(lowered),
                    span: stmt.span,
                })
            }
            StmtKind::Expr { expr, .. } => {
                let lowered = self.lower_expr(expr);
                Some(HirStmt {
                    kind: HirStmtKind::Expr(lowered),
                    span: stmt.span,
                })
            }
        }
    }

    fn semantic_local_ty(&mut self, symbol: SymbolId, span: Span) -> Option<HirTyId> {
        let ty = self
            .current_fn_symbol
            .and_then(|function| self.analysis.model.functions.get(&function))
            .and_then(|analysis| analysis.local_types.get(&symbol))
            .copied()?;
        Some(self.lower_ty(ty, span))
    }

    fn semantic_pattern_ty(&mut self, pattern: &Pattern, fallback: HirTyId) -> HirTyId {
        if matches!(&pattern.kind, PatternKind::Binding { .. })
            && let Some(symbol) = self.find_pattern_binding(pattern)
            && let Some(ty) = self.semantic_local_ty(symbol, pattern.span)
        {
            return ty;
        }
        self.analysis
            .model
            .pattern_types
            .get(&(pattern.span.file, pattern.span.start.0, pattern.span.end.0))
            .copied()
            .map(|ty| self.lower_ty(ty, pattern.span))
            .unwrap_or(fallback)
    }

    fn lower_pattern(&mut self, pattern: &Pattern, ty: HirTyId, outer_mut: bool) -> HirPattern {
        let mut or_bindings: Option<BTreeMap<String, HirLocalId>> = None;
        self.lower_pattern_inner(pattern, ty, outer_mut, &mut or_bindings, false)
    }

    fn lower_pattern_inner(
        &mut self,
        pattern: &Pattern,
        ty: HirTyId,
        outer_mut: bool,
        or_bindings: &mut Option<BTreeMap<String, HirLocalId>>,
        reuse_or: bool,
    ) -> HirPattern {
        let span = pattern.span;
        let ty = self.semantic_pattern_ty(pattern, ty);
        let kind = match &pattern.kind {
            PatternKind::Wildcard | PatternKind::Error => HirPatternKind::Wildcard,
            PatternKind::Binding { name, mutable } => {
                let is_mut = *mutable || outer_mut;
                let sym = self.find_pattern_binding(pattern);
                let local = if reuse_or {
                    or_bindings
                        .as_ref()
                        .and_then(|m| m.get(name).copied())
                        .or_else(|| sym.and_then(|s| self.local_map.get(&s).copied()))
                        .unwrap_or_else(|| self.alloc_local(name.clone(), ty, is_mut, None, span))
                } else if let Some(s) = sym {
                    if let Some(&existing) = self.local_map.get(&s) {
                        existing
                    } else {
                        let l = self.alloc_local(name.clone(), ty, is_mut, None, span);
                        self.local_map.insert(s, l);
                        l
                    }
                } else {
                    self.alloc_local(name.clone(), ty, is_mut, None, span)
                };
                if let Some(map) = or_bindings.as_mut() {
                    map.entry(name.clone()).or_insert(local);
                }
                HirPatternKind::Binding {
                    local,
                    mutable: is_mut,
                }
            }
            PatternKind::Literal(lit) => {
                let (val, _) = self.lower_literal(lit, ty, span);
                HirPatternKind::Literal(val)
            }
            PatternKind::Tuple(subs) => {
                let stripped = self.hir.types.strip_refs(ty);
                let elem_tys = match self.hir.types.get(stripped).clone() {
                    HirTy::Tuple(ts) => ts,
                    _ => vec![self.error_ty; subs.len()],
                };
                let lowered = subs
                    .iter()
                    .enumerate()
                    .map(|(i, sub)| {
                        let ety = elem_tys.get(i).copied().unwrap_or(self.error_ty);
                        self.lower_pattern_inner(sub, ety, outer_mut, or_bindings, reuse_or)
                    })
                    .collect();
                HirPatternKind::Tuple(lowered)
            }
            PatternKind::Struct { fields, .. } => {
                let stripped = self.hir.types.strip_refs(ty);
                let (def, type_args) = match self.hir.types.get(stripped).clone() {
                    HirTy::Struct(d, a) => (d, a),
                    _ => {
                        let resolved = self
                            .analysis
                            .model
                            .pattern_resolutions
                            .get(&(span.file, span.start.0, span.end.0))
                            .copied();
                        match resolved {
                            Some((d, _)) => (d, Vec::new()),
                            None => (DefId(u32::MAX), Vec::new()),
                        }
                    }
                };
                let (def_generics, def_fields) = match self.hir.defs.get(&def) {
                    Some(info) => (info.generics.clone(), info.fields.clone()),
                    None => (Vec::new(), Vec::new()),
                };
                let subst_map: BTreeMap<u32, HirTyId> =
                    def_generics.into_iter().zip(type_args).collect();
                let mut out_fields = Vec::new();
                for f in fields {
                    let Some(fidx) = def_fields.iter().position(|df| df.name == f.name) else {
                        self.emit_error(span, format!("unknown struct pattern field `{}`", f.name));
                        continue;
                    };
                    let fty = self.hir.types.subst(def_fields[fidx].ty, &subst_map);
                    let sub_pat = match &f.pattern {
                        Some(sub) => {
                            self.lower_pattern_inner(sub, fty, outer_mut, or_bindings, reuse_or)
                        }
                        None => {
                            let sym = self
                                .analysis
                                .model
                                .pattern_field_bindings
                                .get(&(span.file, span.start.0, span.end.0, f.name.clone()))
                                .copied();
                            let binding_ty = sym
                                .and_then(|symbol| self.semantic_local_ty(symbol, span))
                                .unwrap_or(fty);
                            let local = if reuse_or {
                                or_bindings
                                    .as_ref()
                                    .and_then(|m| m.get(&f.name).copied())
                                    .unwrap_or_else(|| {
                                        self.alloc_local(
                                            f.name.clone(),
                                            binding_ty,
                                            outer_mut,
                                            None,
                                            span,
                                        )
                                    })
                            } else if let Some(s) = sym {
                                if let Some(&existing) = self.local_map.get(&s) {
                                    existing
                                } else {
                                    let l = self.alloc_local(
                                        f.name.clone(),
                                        binding_ty,
                                        outer_mut,
                                        None,
                                        span,
                                    );
                                    self.local_map.insert(s, l);
                                    l
                                }
                            } else {
                                self.alloc_local(
                                    f.name.clone(),
                                    binding_ty,
                                    outer_mut,
                                    None,
                                    span,
                                )
                            };
                            if let Some(map) = or_bindings.as_mut() {
                                map.entry(f.name.clone()).or_insert(local);
                            }
                            HirPattern {
                                kind: HirPatternKind::Binding {
                                    local,
                                    mutable: outer_mut,
                                },
                                ty: binding_ty,
                                span,
                            }
                        }
                    };
                    out_fields.push((fidx, sub_pat));
                }
                out_fields.sort_by_key(|(idx, _)| *idx);
                HirPatternKind::Struct {
                    def,
                    fields: out_fields,
                }
            }
            PatternKind::Path { path, payload } => {
                let stripped = self.hir.types.strip_refs(ty);
                let (def_from_ty, type_args) = match self.hir.types.get(stripped).clone() {
                    HirTy::Enum(d, a) => (Some(d), a),
                    _ => (None, Vec::new()),
                };
                let resolved = self
                    .analysis
                    .model
                    .pattern_resolutions
                    .get(&(span.file, span.start.0, span.end.0))
                    .copied();
                let (def, variant) = match resolved {
                    Some((d, Some(v))) => (d, v),
                    _ => {
                        // Fallback: match last segment against enum definition variants.
                        let seg = path.segments.last().map(String::as_str).unwrap_or("");
                        if let Some(d) = def_from_ty {
                            let v = self
                                .hir
                                .defs
                                .get(&d)
                                .and_then(|info| info.variants.iter().position(|v| v.name == seg))
                                .unwrap_or(0);
                            (d, v)
                        } else {
                            self.emit_error(
                                span,
                                format!("unresolved variant pattern `{}`", path.display_name()),
                            );
                            (DefId(u32::MAX), 0)
                        }
                    }
                };
                let (def_generics, var_fields) = match self.hir.defs.get(&def) {
                    Some(info) => (
                        info.generics.clone(),
                        info.variants
                            .get(variant)
                            .map(|v| v.fields.clone())
                            .unwrap_or_default(),
                    ),
                    None => (Vec::new(), Vec::new()),
                };
                let subst_map: BTreeMap<u32, HirTyId> =
                    def_generics.into_iter().zip(type_args).collect();
                let lowered_payload = payload
                    .iter()
                    .enumerate()
                    .map(|(i, sub)| {
                        let raw_pty = var_fields.get(i).copied().unwrap_or(self.error_ty);
                        let pty = self.hir.types.subst(raw_pty, &subst_map);
                        self.lower_pattern_inner(sub, pty, outer_mut, or_bindings, reuse_or)
                    })
                    .collect();
                HirPatternKind::Variant {
                    def,
                    variant,
                    payload: lowered_payload,
                }
            }
            PatternKind::Or(alts) => {
                let mut map = or_bindings.clone().unwrap_or_default();
                let mut lowered = Vec::with_capacity(alts.len());
                for (i, alt) in alts.iter().enumerate() {
                    let mut opt = Some(map);
                    let p =
                        self.lower_pattern_inner(alt, ty, outer_mut, &mut opt, reuse_or || i > 0);
                    map = opt.unwrap_or_default();
                    lowered.push(p);
                }
                if let Some(outer) = or_bindings.as_mut() {
                    outer.extend(map);
                }
                HirPatternKind::Or(lowered)
            }
        };
        HirPattern { kind, ty, span }
    }

    fn lower_literal(&mut self, lit: &Literal, ty: HirTyId, span: Span) -> (HirConstVal, HirTyId) {
        match lit {
            Literal::Bool(b) => (HirConstVal::Bool(*b), self.bool_ty),
            Literal::Int(raw) => match nexa_sema::types::parse_int_literal(raw) {
                Some((Ok(v), _)) => {
                    let eff_ty = self.hir.types.strip_refs(ty);
                    let eff_ty = if self.hir.types.is_int(eff_ty) {
                        eff_ty
                    } else {
                        self.hir.types.intern(HirTy::I32)
                    };
                    (HirConstVal::Int(v), eff_ty)
                }
                Some((Err(u), _)) => {
                    let eff_ty = self.hir.types.strip_refs(ty);
                    let eff_ty = if self.hir.types.is_int(eff_ty) {
                        eff_ty
                    } else {
                        self.hir.types.intern(HirTy::U128)
                    };
                    (HirConstVal::Uint(u), eff_ty)
                }
                None => {
                    self.emit_error(span, format!("invalid integer literal `{raw}`"));
                    (HirConstVal::Int(0), ty)
                }
            },
            Literal::Float(raw) => match nexa_sema::types::parse_float_literal(raw) {
                Some((v, _)) => {
                    let eff_ty = self.hir.types.strip_refs(ty);
                    let eff_ty = if self.hir.types.is_float(eff_ty) {
                        eff_ty
                    } else {
                        self.hir.types.intern(HirTy::F64)
                    };
                    (HirConstVal::Float(v), eff_ty)
                }
                None => {
                    self.emit_error(span, format!("invalid float literal `{raw}`"));
                    (HirConstVal::Float(0.0), ty)
                }
            },
            Literal::Char(raw) => {
                let c = unescape_char(raw).unwrap_or_else(|| {
                    self.emit_error(span, format!("invalid char literal `{raw}`"));
                    '\0'
                });
                (HirConstVal::Char(c), self.hir.types.intern(HirTy::Char))
            }
            Literal::String(raw) => {
                let s = unescape_string(raw);
                (HirConstVal::Str(s), self.hir.types.intern(HirTy::Str))
            }
            Literal::Bytes(raw) => {
                let b = unescape_bytes(raw);
                let len = b.len() as u64;
                let u8_ty = self.hir.types.intern(HirTy::U8);
                let arr_ty = self.hir.types.intern(HirTy::Array(u8_ty, len));
                (HirConstVal::Bytes(b), arr_ty)
            }
        }
    }

    fn lower_expr(&mut self, expr: &Expr) -> HirExpr {
        let span = expr.span;
        let ty = self.expr_ty(expr);
        match &expr.kind {
            ExprKind::Error => {
                self.emit_error(span, "cannot lower syntax error expression");
                HirExpr {
                    kind: HirExprKind::Error,
                    ty: self.error_ty,
                    span,
                }
            }
            ExprKind::Literal(lit) => {
                let (val, lit_ty) = self.lower_literal(lit, ty, span);
                HirExpr {
                    kind: HirExprKind::Const(val),
                    ty: lit_ty,
                    span,
                }
            }
            ExprKind::Path(path) => {
                let res = self
                    .analysis
                    .model
                    .resolutions
                    .get(&(span.file, expr.id))
                    .cloned();
                match res {
                    Some(Res::Local(sym)) => {
                        if let Some(&local) = self.local_map.get(&sym) {
                            let lty = self.locals[local.0 as usize].ty;
                            HirExpr {
                                kind: HirExprKind::Local(local),
                                ty: if ty == self.error_ty { lty } else { ty },
                                span,
                            }
                        } else if let Some(val) = self.analysis.model.local_const_values.get(&sym) {
                            HirExpr {
                                kind: HirExprKind::Const(lower_const_val(val)),
                                ty,
                                span,
                            }
                        } else if let Some(cached) = self.local_const_exprs.get(&sym).cloned() {
                            cached
                        } else {
                            self.emit_error(
                                span,
                                format!("unresolved local binding `{}`", path.display_name()),
                            );
                            HirExpr {
                                kind: HirExprKind::Error,
                                ty: self.error_ty,
                                span,
                            }
                        }
                    }
                    Some(Res::Const(sym)) => {
                        if let Some(c) = self.hir.consts.get(&sym).cloned() {
                            HirExpr {
                                kind: HirExprKind::Const(c.value),
                                ty: c.ty,
                                span,
                            }
                        } else if let Some(val) = self.analysis.model.local_const_values.get(&sym) {
                            HirExpr {
                                kind: HirExprKind::Const(lower_const_val(val)),
                                ty,
                                span,
                            }
                        } else if let Some(cached) = self.local_const_exprs.get(&sym).cloned() {
                            cached
                        } else {
                            self.emit_error(
                                span,
                                format!("unresolved constant `{}`", path.display_name()),
                            );
                            HirExpr {
                                kind: HirExprKind::Error,
                                ty: self.error_ty,
                                span,
                            }
                        }
                    }
                    Some(Res::Variant(def, variant)) | Some(Res::BuiltinVariant(def, variant)) => {
                        let stripped = self.hir.types.strip_refs(ty);
                        let type_args = match self.hir.types.get(stripped).clone() {
                            HirTy::Enum(_, args) => args,
                            _ => Vec::new(),
                        };
                        HirExpr {
                            kind: HirExprKind::UnitVariant {
                                def,
                                variant,
                                type_args,
                            },
                            ty: stripped,
                            span,
                        }
                    }
                    Some(Res::Function(sym)) => HirExpr {
                        kind: HirExprKind::FnItem { symbol: sym },
                        ty,
                        span,
                    },
                    _ => {
                        self.emit_error(
                            span,
                            format!("unresolved path `{}` in HIR lowering", path.display_name()),
                        );
                        HirExpr {
                            kind: HirExprKind::Error,
                            ty: self.error_ty,
                            span,
                        }
                    }
                }
            }
            ExprKind::Tuple(elems) => {
                if elems.is_empty() {
                    HirExpr {
                        kind: HirExprKind::Const(HirConstVal::Unit),
                        ty: self.unit_ty,
                        span,
                    }
                } else {
                    let lowered: Vec<HirExpr> = elems.iter().map(|e| self.lower_expr(e)).collect();
                    let tuple_ty = self
                        .hir
                        .types
                        .intern(HirTy::Tuple(lowered.iter().map(|e| e.ty).collect()));
                    HirExpr {
                        kind: HirExprKind::Tuple(lowered),
                        ty: tuple_ty,
                        span,
                    }
                }
            }
            ExprKind::Array(elems) => {
                let lowered: Vec<HirExpr> = elems.iter().map(|e| self.lower_expr(e)).collect();
                let elem_ty = match self.hir.types.get(self.hir.types.strip_refs(ty)).clone() {
                    HirTy::Array(et, _) => et,
                    _ => lowered.first().map(|e| e.ty).unwrap_or(self.error_ty),
                };
                let arr_ty = self
                    .hir
                    .types
                    .intern(HirTy::Array(elem_ty, lowered.len() as u64));
                HirExpr {
                    kind: HirExprKind::Array(lowered),
                    ty: arr_ty,
                    span,
                }
            }
            ExprKind::Struct { path, fields } => {
                let stripped = self.hir.types.strip_refs(ty);
                let (def, type_args) = match self.hir.types.get(stripped).clone() {
                    HirTy::Struct(d, a) => (d, a),
                    _ => {
                        self.emit_error(
                            span,
                            format!("unresolved struct literal `{}`", path.display_name()),
                        );
                        return HirExpr {
                            kind: HirExprKind::Error,
                            ty: self.error_ty,
                            span,
                        };
                    }
                };
                let def_fields = self
                    .hir
                    .defs
                    .get(&def)
                    .map(|d| d.fields.clone())
                    .unwrap_or_default();
                let mut lowered_fields = Vec::with_capacity(fields.len());
                for f in fields {
                    let Some(idx) = def_fields.iter().position(|df| df.name == f.name) else {
                        self.emit_error(
                            f.value.span,
                            format!("unknown field `{}` in struct literal", f.name),
                        );
                        continue;
                    };
                    lowered_fields.push((idx, self.lower_expr(&f.value)));
                }
                HirExpr {
                    kind: HirExprKind::Struct {
                        def,
                        type_args,
                        fields: lowered_fields,
                    },
                    ty: stripped,
                    span,
                }
            }
            ExprKind::Call { callee, args } => self.lower_call(expr, callee, args, ty),
            ExprKind::Field { target, field } => {
                let recv = self.lower_expr(target);
                let base_ty = self.hir.types.strip_refs(recv.ty);
                let (index, fty) = match self.hir.types.get(base_ty).clone() {
                    HirTy::Tuple(elems) => {
                        let idx = field.parse::<usize>().unwrap_or(usize::MAX);
                        let ft = elems.get(idx).copied().unwrap_or(self.error_ty);
                        (idx, ft)
                    }
                    HirTy::Struct(def, type_args) => {
                        let (idx, ft) = self
                            .hir
                            .defs
                            .get(&def)
                            .and_then(|info| {
                                let i = info.fields.iter().position(|f| f.name == *field)?;
                                let map: BTreeMap<u32, HirTyId> = info
                                    .generics
                                    .iter()
                                    .copied()
                                    .zip(type_args.iter().copied())
                                    .collect();
                                let raw = info.fields[i].ty;
                                Some((i, map, raw))
                            })
                            .map(|(i, map, raw)| (i, self.hir.types.subst(raw, &map)))
                            .unwrap_or((usize::MAX, self.error_ty));
                        (idx, ft)
                    }
                    _ => (usize::MAX, ty),
                };
                if index == usize::MAX {
                    self.emit_error(span, format!("unknown field `{field}`"));
                }
                HirExpr {
                    kind: HirExprKind::Field {
                        target: Box::new(recv),
                        index,
                        name: field.clone(),
                    },
                    ty: if fty != self.error_ty { fty } else { ty },
                    span,
                }
            }
            ExprKind::Index { target, index } => {
                let recv = self.lower_expr(target);
                let idx = self.lower_expr(index);
                HirExpr {
                    kind: HirExprKind::Index {
                        target: Box::new(recv),
                        index: Box::new(idx),
                    },
                    ty,
                    span,
                }
            }
            ExprKind::Unary { op, expr: inner } => {
                let operand = self.lower_expr(inner);
                match op {
                    UnaryOp::Plus => operand, // identity desugared in HIR
                    UnaryOp::Not => HirExpr {
                        kind: HirExprKind::Unary {
                            op: HirUnaryOp::Not,
                            expr: Box::new(operand),
                        },
                        ty: self.bool_ty,
                        span,
                    },
                    UnaryOp::Neg => {
                        let op_ty = self.hir.types.strip_refs(operand.ty);
                        HirExpr {
                            kind: HirExprKind::Unary {
                                op: HirUnaryOp::Neg,
                                expr: Box::new(operand),
                            },
                            ty: op_ty,
                            span,
                        }
                    }
                    UnaryOp::BitNot => {
                        let op_ty = self.hir.types.strip_refs(operand.ty);
                        HirExpr {
                            kind: HirExprKind::Unary {
                                op: HirUnaryOp::BitNot,
                                expr: Box::new(operand),
                            },
                            ty: op_ty,
                            span,
                        }
                    }
                    UnaryOp::Deref => HirExpr {
                        kind: HirExprKind::Unary {
                            op: HirUnaryOp::Deref,
                            expr: Box::new(operand),
                        },
                        ty,
                        span,
                    },
                    UnaryOp::AddrOf | UnaryOp::AddrOfMut => HirExpr {
                        kind: HirExprKind::Unary {
                            op: if *op == UnaryOp::AddrOfMut {
                                HirUnaryOp::AddrOfMut
                            } else {
                                HirUnaryOp::AddrOf
                            },
                            expr: Box::new(operand),
                        },
                        ty,
                        span,
                    },
                }
            }
            ExprKind::Binary { op, left, right } => {
                let l = self.lower_expr(left);
                let r = self.lower_expr(right);
                let hop = lower_binop(*op);
                let out_ty = match hop {
                    HirBinaryOp::Or
                    | HirBinaryOp::And
                    | HirBinaryOp::Eq
                    | HirBinaryOp::NotEq
                    | HirBinaryOp::Less
                    | HirBinaryOp::LessEq
                    | HirBinaryOp::Greater
                    | HirBinaryOp::GreaterEq => self.bool_ty,
                    _ => self.hir.types.strip_refs(l.ty),
                };
                HirExpr {
                    kind: HirExprKind::Binary {
                        op: hop,
                        left: Box::new(l),
                        right: Box::new(r),
                    },
                    ty: out_ty,
                    span,
                }
            }
            ExprKind::Assign { op, target, value } => {
                let t = self.lower_expr(target);
                let v = self.lower_expr(value);
                let aop = match op {
                    AssignOp::Set => None,
                    AssignOp::Add => Some(HirBinaryOp::Add),
                    AssignOp::Sub => Some(HirBinaryOp::Sub),
                    AssignOp::Mul => Some(HirBinaryOp::Mul),
                    AssignOp::Div => Some(HirBinaryOp::Div),
                };
                HirExpr {
                    kind: HirExprKind::Assign {
                        target: Box::new(t),
                        value: Box::new(v),
                        op: aop,
                    },
                    ty: self.unit_ty,
                    span,
                }
            }
            ExprKind::Cast { expr: inner, .. } => {
                let operand = self.lower_expr(inner);
                HirExpr {
                    kind: HirExprKind::Cast {
                        expr: Box::new(operand),
                        to: ty,
                    },
                    ty,
                    span,
                }
            }
            ExprKind::Range {
                inclusive,
                start,
                end,
            } => {
                let s = self.lower_expr(start);
                let e = self.lower_expr(end);
                HirExpr {
                    kind: HirExprKind::Range {
                        start: Box::new(s),
                        end: Box::new(e),
                        inclusive: *inclusive,
                    },
                    ty,
                    span,
                }
            }
            ExprKind::Block(block) => {
                let b = self.lower_block(block, Some(ty));
                let bty = b.ty;
                HirExpr {
                    kind: HirExprKind::Block(b),
                    ty: bty,
                    span,
                }
            }
            ExprKind::If {
                condition,
                then_branch,
                else_branch,
            } => {
                let cond = self.lower_expr(condition);
                let then_b = self.lower_block(then_branch, Some(ty));
                let else_b = else_branch.as_ref().map(|eb| match eb {
                    nexa_ast::ElseBranch::Block(b) => {
                        let hb = self.lower_block(b, Some(ty));
                        let bty = hb.ty;
                        Box::new(HirExpr {
                            kind: HirExprKind::Block(hb),
                            ty: bty,
                            span: b.span,
                        })
                    }
                    nexa_ast::ElseBranch::If(e) => Box::new(self.lower_expr(e)),
                });
                let res_ty = if let Some(eb) = &else_b {
                    if then_b.ty == self.never_ty {
                        eb.ty
                    } else {
                        then_b.ty
                    }
                } else {
                    self.unit_ty
                };
                HirExpr {
                    kind: HirExprKind::If {
                        cond: Box::new(cond),
                        then_branch: then_b,
                        else_branch: else_b,
                    },
                    ty: res_ty,
                    span,
                }
            }
            ExprKind::Match { scrutinee, arms } => {
                let scrut = self.lower_expr(scrutinee);
                let scrut_ty = self.hir.types.strip_refs(scrut.ty);
                let mut lowered_arms = Vec::with_capacity(arms.len());
                for arm in arms {
                    let pat = self.lower_pattern(&arm.pattern, scrut_ty, false);
                    let guard = arm.guard.as_ref().map(|g| self.lower_expr(g));
                    let body = self.lower_expr(&arm.body);
                    lowered_arms.push(HirMatchArm {
                        pattern: pat,
                        guard,
                        body,
                        span: arm.span,
                    });
                }
                let res_ty = lowered_arms
                    .iter()
                    .find(|a| a.body.ty != self.never_ty)
                    .map(|a| a.body.ty)
                    .unwrap_or(self.never_ty);
                HirExpr {
                    kind: HirExprKind::Match {
                        scrutinee: Box::new(scrut),
                        arms: lowered_arms,
                    },
                    ty: res_ty,
                    span,
                }
            }
            ExprKind::While { condition, body } => {
                let cond = self.lower_expr(condition);
                let b = self.lower_block(body, Some(self.unit_ty));
                HirExpr {
                    kind: HirExprKind::While {
                        cond: Box::new(cond),
                        body: b,
                    },
                    ty: self.unit_ty,
                    span,
                }
            }
            ExprKind::Loop { body } => {
                let b = self.lower_block(body, Some(self.unit_ty));
                HirExpr {
                    kind: HirExprKind::Loop { body: b },
                    ty,
                    span,
                }
            }
            ExprKind::For {
                pattern,
                iterator,
                body,
            } => {
                let iter = self.lower_expr(iterator);
                let elem_ty = self.lower_for_pattern_ty(pattern, iterator, iter.ty, span);
                let pat = self.lower_pattern(pattern, elem_ty, false);
                let b = self.lower_block(body, Some(self.unit_ty));
                HirExpr {
                    kind: HirExprKind::For {
                        pattern: pat,
                        iter: Box::new(iter),
                        body: b,
                    },
                    ty: self.unit_ty,
                    span,
                }
            }
            ExprKind::Return(inner) => {
                let val = inner.as_deref().map(|e| Box::new(self.lower_expr(e)));
                HirExpr {
                    kind: HirExprKind::Return(val),
                    ty: self.never_ty,
                    span,
                }
            }
            ExprKind::Break(inner) => {
                let val = inner.as_deref().map(|e| Box::new(self.lower_expr(e)));
                HirExpr {
                    kind: HirExprKind::Break(val),
                    ty: self.never_ty,
                    span,
                }
            }
            ExprKind::Continue => HirExpr {
                kind: HirExprKind::Continue,
                ty: self.never_ty,
                span,
            },
            ExprKind::Try(inner) => self.desugar_try(expr, inner, ty),
            ExprKind::Closure {
                is_move,
                params,
                body,
            } => {
                let base_local = self.locals.len() as u32;
                let (cid, param_tys, ret_ty) = match self.hir.types.get(ty).clone() {
                    HirTy::Closure { id, params, ret } => (id, params, ret),
                    HirTy::FnPtr { params, ret } => (expr.id.0, params, ret),
                    _ => (expr.id.0, Vec::new(), self.error_ty),
                };
                let mut hparams = Vec::with_capacity(params.len());
                for (i, cp) in params.iter().enumerate() {
                    let pty = param_tys
                        .get(i)
                        .copied()
                        .or_else(|| {
                            self.analysis
                                .model
                                .pattern_types
                                .get(&(
                                    cp.pattern.span.file,
                                    cp.pattern.span.start.0,
                                    cp.pattern.span.end.0,
                                ))
                                .copied()
                                .map(|t| self.lower_ty(t, cp.pattern.span))
                        })
                        .unwrap_or(self.error_ty);
                    let (name, mutable, extra) = match &cp.pattern.kind {
                        PatternKind::Binding { name, mutable } => (name.clone(), *mutable, None),
                        PatternKind::Wildcard => (format!("_cp{i}"), false, None),
                        _ => (format!("_cp{i}"), false, Some(cp.pattern.clone())),
                    };
                    let local = self.alloc_local(
                        name.clone(),
                        pty,
                        mutable,
                        Some(ParamMode::Borrow),
                        cp.pattern.span,
                    );
                    if let Some(sym) = self.find_pattern_binding(&cp.pattern) {
                        self.local_map.insert(sym, local);
                    }
                    let pat = extra.map(|p| self.lower_pattern(&p, pty, false));
                    hparams.push(HirParam {
                        local,
                        name,
                        mode: ParamMode::Borrow,
                        ty: pty,
                        receiver: false,
                        pattern: pat,
                        span: cp.pattern.span,
                    });
                }
                let lowered_body = match body {
                    ClosureBody::Expression(e) => self.lower_expr(e),
                    ClosureBody::Block(b) => {
                        canonicalize_fn_body(self.lower_block(b, Some(ret_ty)), ret_ty)
                    }
                };
                let body_ret = if ret_ty == self.error_ty {
                    lowered_body.ty
                } else {
                    ret_ty
                };
                let captures = collect_captures(&lowered_body, base_local, *is_move, &self.locals);
                HirExpr {
                    kind: HirExprKind::Closure {
                        id: cid,
                        is_move: *is_move,
                        params: hparams,
                        captures,
                        body: Box::new(lowered_body),
                        ret_ty: body_ret,
                    },
                    ty,
                    span,
                }
            }
            ExprKind::Async { is_move, block } => {
                let base_local = self.locals.len() as u32;
                let hb = self.lower_block(block, None);
                let wrapper = HirExpr {
                    kind: HirExprKind::Block(hb.clone()),
                    ty: hb.ty,
                    span: hb.span,
                };
                let captures = collect_captures(&wrapper, base_local, *is_move, &self.locals);
                HirExpr {
                    kind: HirExprKind::AsyncBlock {
                        is_move: *is_move,
                        captures,
                        body: hb,
                    },
                    ty,
                    span,
                }
            }
            ExprKind::Await(inner) => {
                let operand = self.lower_expr(inner);
                HirExpr {
                    kind: HirExprKind::Await(Box::new(operand)),
                    ty,
                    span,
                }
            }
            ExprKind::Unsafe(block) => {
                let hb = self.lower_block(block, Some(ty));
                let bty = hb.ty;
                HirExpr {
                    kind: HirExprKind::Unsafe(hb),
                    ty: bty,
                    span,
                }
            }
        }
    }

    /// Desugars postfix `?` into an explicit `match` + early `return`
    /// (`ERROR_SEMANTICS.md §2`).
    fn desugar_try(&mut self, expr: &Expr, inner: &Expr, out_ty: HirTyId) -> HirExpr {
        let span = expr.span;
        let scrut = self.lower_expr(inner);
        let scrut_base = self.hir.types.strip_refs(scrut.ty);
        match self.hir.types.get(scrut_base).clone() {
            HirTy::Enum(def, args) if def == DEF_OPTION => {
                let ok_ty = args.first().copied().unwrap_or(out_ty);
                let ret_args = match self.hir.types.get(self.current_ret_ty).clone() {
                    HirTy::Enum(_, ra) => ra,
                    _ => args,
                };
                let ok_local = self.alloc_local("_try_ok".into(), ok_ty, false, None, span);
                let some_arm = HirMatchArm {
                    pattern: HirPattern {
                        kind: HirPatternKind::Variant {
                            def: DEF_OPTION,
                            variant: 1,
                            payload: vec![HirPattern {
                                kind: HirPatternKind::Binding {
                                    local: ok_local,
                                    mutable: false,
                                },
                                ty: ok_ty,
                                span,
                            }],
                        },
                        ty: scrut_base,
                        span,
                    },
                    guard: None,
                    body: HirExpr {
                        kind: HirExprKind::Local(ok_local),
                        ty: ok_ty,
                        span,
                    },
                    span,
                };
                let none_arm = HirMatchArm {
                    pattern: HirPattern {
                        kind: HirPatternKind::Variant {
                            def: DEF_OPTION,
                            variant: 0,
                            payload: Vec::new(),
                        },
                        ty: scrut_base,
                        span,
                    },
                    guard: None,
                    body: HirExpr {
                        kind: HirExprKind::Return(Some(Box::new(HirExpr {
                            kind: HirExprKind::UnitVariant {
                                def: DEF_OPTION,
                                variant: 0,
                                type_args: ret_args,
                            },
                            ty: self.current_ret_ty,
                            span,
                        }))),
                        ty: self.never_ty,
                        span,
                    },
                    span,
                };
                HirExpr {
                    kind: HirExprKind::Match {
                        scrutinee: Box::new(scrut),
                        arms: vec![some_arm, none_arm],
                    },
                    ty: ok_ty,
                    span,
                }
            }
            HirTy::Enum(def, args) if def == DEF_RESULT => {
                let ok_ty = args.first().copied().unwrap_or(out_ty);
                let err_ty = args.get(1).copied().unwrap_or(self.error_ty);
                let ret_args = match self.hir.types.get(self.current_ret_ty).clone() {
                    HirTy::Enum(_, ra) => ra,
                    _ => args,
                };
                let ok_local = self.alloc_local("_try_ok".into(), ok_ty, false, None, span);
                let err_local = self.alloc_local("_try_err".into(), err_ty, false, None, span);
                let err_val = HirExpr {
                    kind: HirExprKind::Local(err_local),
                    ty: err_ty,
                    span,
                };
                let converted_err = if let Some(&from_sym) = self
                    .analysis
                    .model
                    .try_from_conversions
                    .get(&(span.file, expr.id))
                {
                    let dst_err_ty = ret_args.get(1).copied().unwrap_or(err_ty);
                    HirExpr {
                        kind: HirExprKind::Call {
                            kind: HirCallKind::Function {
                                symbol: from_sym,
                                substs: Vec::new(),
                            },
                            args: vec![err_val],
                        },
                        ty: dst_err_ty,
                        span,
                    }
                } else {
                    err_val
                };
                let ok_arm = HirMatchArm {
                    pattern: HirPattern {
                        kind: HirPatternKind::Variant {
                            def: DEF_RESULT,
                            variant: 0,
                            payload: vec![HirPattern {
                                kind: HirPatternKind::Binding {
                                    local: ok_local,
                                    mutable: false,
                                },
                                ty: ok_ty,
                                span,
                            }],
                        },
                        ty: scrut_base,
                        span,
                    },
                    guard: None,
                    body: HirExpr {
                        kind: HirExprKind::Local(ok_local),
                        ty: ok_ty,
                        span,
                    },
                    span,
                };
                let err_arm = HirMatchArm {
                    pattern: HirPattern {
                        kind: HirPatternKind::Variant {
                            def: DEF_RESULT,
                            variant: 1,
                            payload: vec![HirPattern {
                                kind: HirPatternKind::Binding {
                                    local: err_local,
                                    mutable: false,
                                },
                                ty: err_ty,
                                span,
                            }],
                        },
                        ty: scrut_base,
                        span,
                    },
                    guard: None,
                    body: HirExpr {
                        kind: HirExprKind::Return(Some(Box::new(HirExpr {
                            kind: HirExprKind::Call {
                                kind: HirCallKind::Variant {
                                    def: DEF_RESULT,
                                    variant: 1,
                                    type_args: ret_args,
                                },
                                args: vec![converted_err],
                            },
                            ty: self.current_ret_ty,
                            span,
                        }))),
                        ty: self.never_ty,
                        span,
                    },
                    span,
                };
                HirExpr {
                    kind: HirExprKind::Match {
                        scrutinee: Box::new(scrut),
                        arms: vec![ok_arm, err_arm],
                    },
                    ty: ok_ty,
                    span,
                }
            }
            _ => {
                self.emit_error(span, "`?` requires `Option` or `Result` operand");
                HirExpr {
                    kind: HirExprKind::Error,
                    ty: self.error_ty,
                    span,
                }
            }
        }
    }

    fn lower_call(&mut self, expr: &Expr, callee: &Expr, args: &[Expr], ty: HirTyId) -> HirExpr {
        let span = expr.span;
        let target = self
            .analysis
            .model
            .call_resolutions
            .get(&(span.file, expr.id))
            .cloned();
        let lowered_args = |ctx: &mut Self| args.iter().map(|a| ctx.lower_expr(a)).collect();
        let lower_substs = |ctx: &mut Self,
                            map: &BTreeMap<nexa_sema::types::ParamId, TyId>|
         -> Vec<(u32, HirTyId)> {
            map.iter()
                .map(|(p, t)| (p.0, ctx.lower_ty(*t, span)))
                .collect()
        };

        match target {
            Some(CallTarget::Function { symbol, substs }) => {
                let s = lower_substs(self, &substs);
                let mut a: Vec<HirExpr> = lowered_args(self);
                let kind = if let Some(path) = self.hir.builtin_fns.get(&symbol).cloned() {
                    // `ui::spawn(f)` in a component body passes the hidden
                    // context as the first argument (`ui::__spawn(__ctx, f)`).
                    // Referencing `__ctx` here makes the enclosing hook or
                    // handler closure capture it through `collect_captures`.
                    let path = match (path.as_str(), self.ui_component_ctx) {
                        ("ui::spawn", Some(ctx)) => {
                            a.insert(0, self.local_expr(ctx, span));
                            "ui::__spawn".to_string()
                        }
                        _ => path,
                    };
                    HirCallKind::BuiltinFn { path, substs: s }
                } else {
                    HirCallKind::Function { symbol, substs: s }
                };
                HirExpr {
                    kind: HirExprKind::Call { kind, args: a },
                    ty,
                    span,
                }
            }
            Some(CallTarget::ExternFunction { symbol }) => {
                let a = lowered_args(self);
                HirExpr {
                    kind: HirExprKind::Call {
                        kind: HirCallKind::ExternFn { symbol },
                        args: a,
                    },
                    ty,
                    span,
                }
            }
            Some(CallTarget::BuiltinAssoc {
                owner,
                name,
                substs,
            }) => {
                let s = lower_substs(self, &substs);
                let a = lowered_args(self);
                HirExpr {
                    kind: HirExprKind::Call {
                        kind: HirCallKind::BuiltinAssoc {
                            owner,
                            name,
                            substs: s,
                        },
                        args: a,
                    },
                    ty,
                    span,
                }
            }
            Some(CallTarget::BuiltinMethod {
                owner,
                name,
                receiver_mode,
                substs,
            }) => {
                let recv = match &callee.kind {
                    ExprKind::Field { target, .. } => self.lower_expr(target),
                    _ => self.lower_expr(callee),
                };
                let s = lower_substs(self, &substs);
                let a = lowered_args(self);
                HirExpr {
                    kind: HirExprKind::Call {
                        kind: HirCallKind::BuiltinMethod {
                            owner,
                            name,
                            receiver: Box::new(recv),
                            receiver_mode,
                            substs: s,
                        },
                        args: a,
                    },
                    ty,
                    span,
                }
            }
            Some(CallTarget::UserMethod {
                symbol,
                receiver_mode,
                substs,
            }) => {
                let recv = match &callee.kind {
                    ExprKind::Field { target, .. } => self.lower_expr(target),
                    _ => self.lower_expr(callee),
                };
                let s = lower_substs(self, &substs);
                let a = lowered_args(self);
                HirExpr {
                    kind: HirExprKind::Call {
                        kind: HirCallKind::UserMethod {
                            symbol,
                            receiver: Box::new(recv),
                            receiver_mode,
                            substs: s,
                        },
                        args: a,
                    },
                    ty,
                    span,
                }
            }
            Some(CallTarget::TraitMethod {
                trait_def,
                method,
                subject,
                receiver_mode,
                substs,
            }) => {
                let recv = match &callee.kind {
                    ExprKind::Field { target, .. } => self.lower_expr(target),
                    _ => self.lower_expr(callee),
                };
                let subj = self.lower_ty(subject, span);
                let s = lower_substs(self, &substs);
                let a = lowered_args(self);
                HirExpr {
                    kind: HirExprKind::Call {
                        kind: HirCallKind::TraitMethod {
                            trait_def,
                            method,
                            subject: subj,
                            receiver: Box::new(recv),
                            receiver_mode,
                            substs: s,
                        },
                        args: a,
                    },
                    ty,
                    span,
                }
            }
            Some(CallTarget::Variant {
                def,
                index,
                args: vargs,
            }) => {
                let type_args = vargs.iter().map(|&t| self.lower_ty(t, span)).collect();
                let a = lowered_args(self);
                HirExpr {
                    kind: HirExprKind::Call {
                        kind: HirCallKind::Variant {
                            def,
                            variant: index,
                            type_args,
                        },
                        args: a,
                    },
                    ty: self.hir.types.strip_refs(ty),
                    span,
                }
            }
            Some(CallTarget::Indirect) => {
                let c = self.lower_expr(callee);
                let a = lowered_args(self);
                HirExpr {
                    kind: HirExprKind::Call {
                        kind: HirCallKind::Indirect {
                            callee: Box::new(c),
                        },
                        args: a,
                    },
                    ty,
                    span,
                }
            }
            None => {
                // Fallback to callee expression (e.g. indirect call).
                let c = self.lower_expr(callee);
                if matches!(c.kind, HirExprKind::Error) {
                    return c;
                }
                let a = lowered_args(self);
                HirExpr {
                    kind: HirExprKind::Call {
                        kind: HirCallKind::Indirect {
                            callee: Box::new(c),
                        },
                        args: a,
                    },
                    ty,
                    span,
                }
            }
        }
    }
}

fn canonicalize_fn_body(mut block: HirBlock, ret_ty: HirTyId) -> HirExpr {
    // Normalize trailing `return expr;` at top level into an explicit tail expr
    // so Compact (`= expr` / `{ expr }`) and Pro (`{ return expr; }`) share HIR.
    if block.tail.is_none() {
        let is_trailing_ret = matches!(
            block.stmts.last().map(|s| &s.kind),
            Some(HirStmtKind::Expr(HirExpr {
                kind: HirExprKind::Return(_),
                ..
            }))
        );
        if is_trailing_ret
            && let Some(HirStmt {
                kind:
                    HirStmtKind::Expr(HirExpr {
                        kind: HirExprKind::Return(Some(inner)),
                        ..
                    }),
                ..
            }) = block.stmts.pop()
        {
            block.ty = inner.ty;
            block.tail = Some(inner);
        }
    }
    if block.stmts.is_empty()
        && let Some(tail) = block.tail
    {
        return *tail;
    }
    // Single expression statements of the function's result type match an
    // expression body; `lower_block` canonicalizes the same terminator choice
    // when earlier unit statements precede the final expression.
    if block.tail.is_none() && block.stmts.len() == 1 {
        let matches_ret = matches!(
            &block.stmts[0].kind,
            HirStmtKind::Expr(e) if e.ty == ret_ty
        );
        if matches_ret
            && let HirStmt {
                kind: HirStmtKind::Expr(e),
                ..
            } = block.stmts.remove(0)
        {
            return e;
        }
    }
    let span = block.span;
    let ty = block.ty;
    HirExpr {
        kind: HirExprKind::Block(block),
        ty,
        span,
    }
}

fn lower_const_val(v: &ConstValue) -> HirConstVal {
    match v {
        ConstValue::Int(i) => HirConstVal::Int(*i),
        ConstValue::Bool(b) => HirConstVal::Bool(*b),
        ConstValue::Char(c) => HirConstVal::Char(*c),
        ConstValue::String(s) => HirConstVal::Str(s.clone()),
    }
}

fn lower_binop(op: BinaryOp) -> HirBinaryOp {
    match op {
        BinaryOp::Or => HirBinaryOp::Or,
        BinaryOp::And => HirBinaryOp::And,
        BinaryOp::Eq => HirBinaryOp::Eq,
        BinaryOp::NotEq => HirBinaryOp::NotEq,
        BinaryOp::Less => HirBinaryOp::Less,
        BinaryOp::LessEq => HirBinaryOp::LessEq,
        BinaryOp::Greater => HirBinaryOp::Greater,
        BinaryOp::GreaterEq => HirBinaryOp::GreaterEq,
        BinaryOp::BitOr => HirBinaryOp::BitOr,
        BinaryOp::BitXor => HirBinaryOp::BitXor,
        BinaryOp::BitAnd => HirBinaryOp::BitAnd,
        BinaryOp::Shl => HirBinaryOp::Shl,
        BinaryOp::Shr => HirBinaryOp::Shr,
        BinaryOp::Add => HirBinaryOp::Add,
        BinaryOp::Sub => HirBinaryOp::Sub,
        BinaryOp::Mul => HirBinaryOp::Mul,
        BinaryOp::Div => HirBinaryOp::Div,
        BinaryOp::Rem => HirBinaryOp::Rem,
    }
}

fn collect_captures(
    expr: &HirExpr,
    base_local: u32,
    is_move: bool,
    locals: &[HirLocal],
) -> Vec<HirCapture> {
    let mut used = BTreeSet::new();
    let mut mutated = BTreeSet::new();
    visit_expr_locals(expr, base_local, &mut used, &mut mutated);
    used.into_iter()
        .filter_map(|id| {
            let l = locals.get(id.0 as usize)?;
            Some(HirCapture {
                local: id,
                ty: l.ty,
                by_move: is_move || !l.is_copy,
                mutable: mutated.contains(&id),
            })
        })
        .collect()
}

fn visit_expr_locals(
    expr: &HirExpr,
    base: u32,
    used: &mut BTreeSet<HirLocalId>,
    mutated: &mut BTreeSet<HirLocalId>,
) {
    match &expr.kind {
        HirExprKind::Local(id) => {
            if id.0 < base {
                used.insert(*id);
            }
        }
        HirExprKind::Tuple(es) | HirExprKind::Array(es) => {
            for e in es {
                visit_expr_locals(e, base, used, mutated);
            }
        }
        HirExprKind::Struct { fields, .. } => {
            for (_, e) in fields {
                visit_expr_locals(e, base, used, mutated);
            }
        }
        HirExprKind::Call { kind, args } => {
            match kind {
                HirCallKind::BuiltinMethod {
                    receiver,
                    receiver_mode,
                    ..
                }
                | HirCallKind::UserMethod {
                    receiver,
                    receiver_mode,
                    ..
                }
                | HirCallKind::TraitMethod {
                    receiver,
                    receiver_mode,
                    ..
                } => {
                    if *receiver_mode == ParamMode::Mut
                        && let Some(root) = place_root_local(receiver)
                        && root.0 < base
                    {
                        mutated.insert(root);
                    }
                    visit_expr_locals(receiver, base, used, mutated);
                }
                HirCallKind::Indirect { callee } => {
                    visit_expr_locals(callee, base, used, mutated);
                }
                _ => {}
            }
            for a in args {
                visit_expr_locals(a, base, used, mutated);
            }
        }
        HirExprKind::Field { target, .. } => visit_expr_locals(target, base, used, mutated),
        HirExprKind::Index { target, index } => {
            visit_expr_locals(target, base, used, mutated);
            visit_expr_locals(index, base, used, mutated);
        }
        HirExprKind::Unary { expr: e, .. }
        | HirExprKind::Cast { expr: e, .. }
        | HirExprKind::Await(e) => visit_expr_locals(e, base, used, mutated),
        HirExprKind::Binary { left, right, .. }
        | HirExprKind::Range {
            start: left,
            end: right,
            ..
        } => {
            visit_expr_locals(left, base, used, mutated);
            visit_expr_locals(right, base, used, mutated);
        }
        HirExprKind::Assign { target, value, .. } => {
            if let Some(root) = place_root_local(target)
                && root.0 < base
            {
                mutated.insert(root);
            }
            visit_expr_locals(target, base, used, mutated);
            visit_expr_locals(value, base, used, mutated);
        }
        HirExprKind::Block(b) | HirExprKind::Unsafe(b) | HirExprKind::Loop { body: b } => {
            visit_block_locals(b, base, used, mutated);
        }
        HirExprKind::If {
            cond,
            then_branch,
            else_branch,
        } => {
            visit_expr_locals(cond, base, used, mutated);
            visit_block_locals(then_branch, base, used, mutated);
            if let Some(eb) = else_branch {
                visit_expr_locals(eb, base, used, mutated);
            }
        }
        HirExprKind::Match { scrutinee, arms } => {
            visit_expr_locals(scrutinee, base, used, mutated);
            for arm in arms {
                if let Some(g) = &arm.guard {
                    visit_expr_locals(g, base, used, mutated);
                }
                visit_expr_locals(&arm.body, base, used, mutated);
            }
        }
        HirExprKind::While { cond, body } => {
            visit_expr_locals(cond, base, used, mutated);
            visit_block_locals(body, base, used, mutated);
        }
        HirExprKind::For { iter, body, .. } => {
            visit_expr_locals(iter, base, used, mutated);
            visit_block_locals(body, base, used, mutated);
        }
        HirExprKind::Return(Some(e)) | HirExprKind::Break(Some(e)) => {
            visit_expr_locals(e, base, used, mutated);
        }
        HirExprKind::Closure { captures, .. } | HirExprKind::AsyncBlock { captures, .. } => {
            for c in captures {
                if c.local.0 < base {
                    used.insert(c.local);
                    if c.mutable {
                        mutated.insert(c.local);
                    }
                }
            }
        }
        _ => {}
    }
}

fn visit_block_locals(
    block: &HirBlock,
    base: u32,
    used: &mut BTreeSet<HirLocalId>,
    mutated: &mut BTreeSet<HirLocalId>,
) {
    for s in &block.stmts {
        match &s.kind {
            HirStmtKind::Let { init, .. } => visit_expr_locals(init, base, used, mutated),
            HirStmtKind::Defer(e) | HirStmtKind::Expr(e) => {
                visit_expr_locals(e, base, used, mutated)
            }
        }
    }
    if let Some(t) = &block.tail {
        visit_expr_locals(t, base, used, mutated);
    }
}

fn place_root_local(expr: &HirExpr) -> Option<HirLocalId> {
    match &expr.kind {
        HirExprKind::Local(id) => Some(*id),
        HirExprKind::Field { target, .. } | HirExprKind::Index { target, .. } => {
            place_root_local(target)
        }
        HirExprKind::Unary {
            op: HirUnaryOp::Deref,
            expr,
        } => place_root_local(expr),
        _ => None,
    }
}

fn unescape_char(raw: &str) -> Option<char> {
    let inner = raw.strip_prefix('\'')?.strip_suffix('\'')?;
    unescape_inner(inner).chars().next()
}

fn unescape_string(raw: &str) -> String {
    let inner = raw
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .unwrap_or(raw);
    unescape_inner(inner)
}

fn unescape_inner(inner: &str) -> String {
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            Some('t') => out.push('\t'),
            Some('\\') => out.push('\\'),
            Some('"') => out.push('"'),
            Some('\'') => out.push('\''),
            Some('0') => out.push('\0'),
            Some('x') => {
                let hi = chars.next().unwrap_or('0');
                let lo = chars.next().unwrap_or('0');
                let hex = format!("{hi}{lo}");
                if let Ok(byte) = u8::from_str_radix(&hex, 16) {
                    out.push(byte as char);
                }
            }
            Some('u') => {
                if chars.next() == Some('{') {
                    let mut hex = String::new();
                    for ch in chars.by_ref() {
                        if ch == '}' {
                            break;
                        }
                        hex.push(ch);
                    }
                    if let Ok(code) = u32::from_str_radix(&hex, 16)
                        && let Some(scalar) = char::from_u32(code)
                    {
                        out.push(scalar);
                    }
                }
            }
            Some(other) => out.push(other),
            None => break,
        }
    }
    out
}

fn view_node_span(node: &ViewNode) -> Span {
    match node {
        ViewNode::Element(element) => element.span,
        ViewNode::If(view_if) => view_if.span,
        ViewNode::For(view_for) => view_for.span,
        ViewNode::Match(view_match) => view_match.span,
        ViewNode::Embed(embed) => embed.span,
        ViewNode::Error => Span::default(),
    }
}

fn unescape_bytes(raw: &str) -> Vec<u8> {
    let inner = raw
        .strip_prefix("b\"")
        .and_then(|s| s.strip_suffix('"'))
        .unwrap_or(raw);
    let mut out = Vec::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            let mut buf = [0u8; 4];
            let s = c.encode_utf8(&mut buf);
            out.extend_from_slice(s.as_bytes());
            continue;
        }
        match chars.next() {
            Some('n') => out.push(b'\n'),
            Some('r') => out.push(b'\r'),
            Some('t') => out.push(b'\t'),
            Some('\\') => out.push(b'\\'),
            Some('"') => out.push(b'"'),
            Some('\'') => out.push(b'\''),
            Some('0') => out.push(0),
            Some('x') => {
                let hi = chars.next().unwrap_or('0');
                let lo = chars.next().unwrap_or('0');
                let hex = format!("{hi}{lo}");
                if let Ok(byte) = u8::from_str_radix(&hex, 16) {
                    out.push(byte);
                }
            }
            Some(other) => out.push(other as u8),
            None => break,
        }
    }
    out
}
