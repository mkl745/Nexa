//! Monomorphizing HIR → MIR lowering with explicit drop/defer elaboration,
//! coercion insertion, bounds checks, closure lifting, and async state-machine
//! frame metadata.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use nexa_ast::ParamMode;
use nexa_diag::{Diagnostic, Diagnostics, Stage};
use nexa_hir::{
    HirBinaryOp, HirBlock, HirCallKind, HirCapture, HirConstVal, HirCrate, HirDefKind, HirExpr,
    HirExprKind, HirFn, HirLocalId, HirMatchArm, HirParam, HirPattern, HirPatternKind, HirRefMode,
    HirStmtKind, HirTy, HirTyId, HirUnaryOp,
};
use nexa_sema::builtins::{
    DEF_BOX, DEF_DURATION, DEF_IO_ERROR, DEF_LOCK_GUARD, DEF_MUTEX, DEF_OPTION, DEF_RANGE,
    DEF_RESULT, DEF_SHARED, DEF_TRY_FROM_ERROR, DEF_VEC, TRAIT_DROP,
};
use nexa_sema::symbols::SymbolId;
use nexa_sema::types::DefId;
use nexa_source::Span;

use crate::ir::*;
use crate::verify::{E_MIR_UNSUPPORTED, place_ty};

/// Maximum recursive monomorphization depth (`LANGUAGE_SPEC §8`).
pub const MAX_MONO_DEPTH: usize = 64;

/// ADR-0050 Decision 1 — lowerer-only dispatch-site registry. Maps a
/// dispatch-site callee (owner and name, exactly as seen by
/// `lower_builtin_assoc`) to the argument position of the closure argument
/// whose by-value event parameter the dispatch site transfers into the
/// closure. The registered closure's event parameter is recorded as an
/// initialized owned local in the body scope (owned-at-entry, drop flag,
/// onward moves clear the flag); ordinary closure parameters stay `Borrow`.
///
/// The registry contains exactly one entry today: `ui::Handler::new` → its
/// first callback argument. A future by-value erased dispatch site MUST:
///
///   (a) add its entry here,
///   (b) route its lowering arm through `mark_dispatch_site_closure` with the
///       lowered operands,
///   (c) extend the `native_tests.rs` dispatch-site matrix, and
///   (d) update ADR-0050's registry table —
///
/// all in the same PR; missing any of the four is a review-blocking omission
/// (ADR-0050 §Decision 3). Adding a second registry entry without its own
/// ADR is forbidden. The ownership rule itself is unchanged from ADR-0035.
const DISPATCH_SITE_REGISTRY: &[(&str, &str, usize)] = &[
    ("Handler", "new", 0),
    ("Handler", "new_async", 0), // ADR-0056 (13C-pending-future-impl-2)
];

/// Lowers `hir` into a monomorphized [`MirProgram`].
///
/// Callers should pass the returned program through [`crate::verify_mir`]
/// before invoking any backend.
pub fn lower_to_mir(hir: &HirCrate) -> (MirProgram, Diagnostics) {
    let mut mono = MonoCtx::new(hir);
    mono.lower_crate();
    (mono.program, mono.diagnostics)
}

struct MonoCtx<'a> {
    hir: &'a HirCrate,
    program: MirProgram,
    diagnostics: Diagnostics,
    unit_ty: MirTyId,
    bool_ty: MirTyId,
    u32_ty: MirTyId,
    usize_ty: MirTyId,
    str_ty: MirTyId,
    never_ty: MirTyId,
    error_ty: MirTyId,
    fn_map: BTreeMap<(SymbolId, Vec<MirTyId>), MirFnId>,
    adt_map: BTreeMap<(DefId, Vec<MirTyId>), AdtId>,
    extern_map: BTreeMap<SymbolId, ExternId>,
    wrapper_map: BTreeMap<(MirFnId, Vec<MirTyId>, MirTyId), MirFnId>,
    /// Closure functions whose by-value event parameter is transferred in by
    /// a registered dispatch site and therefore needs callee cleanup.
    /// Populated from [`DISPATCH_SITE_REGISTRY`]; the ownership rule is
    /// unchanged from ADR-0035.
    dispatch_site_closures: BTreeSet<ClosureId>,
    used_names: BTreeSet<String>,
    pending: VecDeque<PendingFn>,
}

enum PendingFn {
    Normal {
        id: MirFnId,
        symbol: SymbolId,
        substs: BTreeMap<u32, MirTyId>,
        depth: usize,
    },
    Closure {
        id: MirFnId,
        closure_id: ClosureId,
        params: Vec<HirParam>,
        captures: Vec<(HirCapture, MirTyId)>,
        body: HirExpr,
        substs: BTreeMap<u32, MirTyId>,
        outer_fn_symbol: SymbolId,
        depth: usize,
        /// This closure is the rule-H argument of `ui::Handler::new_async`
        /// (PD-34 vehicle 1): its `Future(_)` body may frame async blocks.
        /// Set when the `Closure` expression is lowered under the elevated
        /// `rule_h_depth` counter of a `new_async` argument.
        rule_h: bool,
    },
    /// An async block framed at its lowering site (13C-pending-future-impl-2,
    /// ADR-0056): an unparametrized `is_async` expr function. The body is a
    /// `HirBlock` (already lowered HIR); captures arrive as by-value
    /// arguments. Built only under the vehicle contexts recorded in PD-34
    /// (a rule-H handler closure body, or a direct `ui::spawn` argument).
    AsyncBlock {
        id: MirFnId,
        output_ty: MirTyId,
        captures: Vec<(HirCapture, MirTyId)>,
        body: HirBlock,
        substs: BTreeMap<u32, MirTyId>,
        outer_fn_symbol: SymbolId,
        depth: usize,
    },
}

impl<'a> MonoCtx<'a> {
    fn new(hir: &'a HirCrate) -> Self {
        let mut types = MirTypeArena::new();
        let unit_ty = types.intern(MirTy::Unit);
        let bool_ty = types.intern(MirTy::Bool);
        let u32_ty = types.intern(MirTy::U32);
        let usize_ty = types.intern(MirTy::Usize);
        let str_ty = types.intern(MirTy::Str);
        let never_ty = types.intern(MirTy::Never);
        let error_ty = types.intern(MirTy::Error);
        let program = MirProgram {
            types,
            ..MirProgram::default()
        };
        Self {
            hir,
            program,
            diagnostics: Diagnostics::new(),
            unit_ty,
            bool_ty,
            u32_ty,
            usize_ty,
            str_ty,
            never_ty,
            error_ty,
            fn_map: BTreeMap::new(),
            adt_map: BTreeMap::new(),
            extern_map: BTreeMap::new(),
            wrapper_map: BTreeMap::new(),
            dispatch_site_closures: BTreeSet::new(),
            used_names: BTreeSet::new(),
            pending: VecDeque::new(),
        }
    }

    fn emit_error(&mut self, span: Span, msg: impl Into<String>) {
        self.diagnostics
            .push(Diagnostic::error(E_MIR_UNSUPPORTED, Stage::Mir, span, msg));
    }

    fn alloc_mangled(&mut self, base: String) -> String {
        if self.used_names.insert(base.clone()) {
            return base;
        }
        let mut n = 1u32;
        loop {
            let cand = format!("{base}_{n}");
            if self.used_names.insert(cand.clone()) {
                return cand;
            }
            n += 1;
        }
    }

    fn lower_crate(&mut self) {
        let empty = BTreeMap::new();
        // Lower entry point first (if any).
        if let Some(entry_sym) = self.hir.entry {
            let fid = self.mono_fn(entry_sym, &empty, 0, Span::default());
            if let Some(f) = self.program.functions.get_mut(fid.0 as usize) {
                f.is_entry = true;
            }
            self.program.entry = Some(fid);
        }

        // Enqueue exported non-generic functions (and all non-generic functions
        // when compiling a library without `main`).
        let has_entry = self.hir.entry.is_some();
        let syms: Vec<SymbolId> = self.hir.functions.keys().copied().collect();
        for sym in syms {
            let hfn = &self.hir.functions[&sym];
            if !hfn.generics.is_empty() {
                continue;
            }
            if has_entry && !hfn.is_pub {
                continue;
            }
            if self.hir.entry == Some(sym) {
                continue;
            }
            let span = hfn.span;
            self.mono_fn(sym, &empty, 0, span);
        }

        // Drain worklist.
        while let Some(task) = self.pending.pop_front() {
            match task {
                PendingFn::Normal {
                    id,
                    symbol,
                    substs,
                    depth,
                } => {
                    let hfn = self.hir.functions[&symbol].clone();
                    let mut builder = FnBuilder::new(self, id, &hfn, substs, depth);
                    builder.lower_fn_body(&hfn);
                    builder.finish();
                }
                PendingFn::Closure {
                    id,
                    closure_id,
                    params,
                    captures,
                    body,
                    substs,
                    outer_fn_symbol,
                    depth,
                    rule_h,
                } => {
                    let outer = self.hir.functions[&outer_fn_symbol].clone();
                    let mut builder = FnBuilder::new(self, id, &outer, substs, depth);
                    builder.rule_h = rule_h;
                    builder.lower_closure_body(closure_id, &params, &captures, &body);
                    builder.finish();
                }
                PendingFn::AsyncBlock {
                    id,
                    output_ty,
                    captures,
                    body,
                    substs,
                    outer_fn_symbol,
                    depth,
                } => {
                    let outer = self.hir.functions[&outer_fn_symbol].clone();
                    let mut builder = FnBuilder::new(self, id, &outer, substs, depth);
                    builder.lower_async_block_body(output_ty, &captures, &body);
                    builder.finish();
                }
            }
        }
    }

    fn mono_extern(&mut self, sym: SymbolId) -> ExternId {
        if let Some(&id) = self.extern_map.get(&sym) {
            return id;
        }
        let ext = &self.hir.extern_fns[&sym];
        let empty = BTreeMap::new();
        let params = ext
            .params
            .iter()
            .map(|(_, t)| self.mono_ty(*t, &empty, ext.span, 0))
            .collect();
        let ret = self.mono_ty(ext.ret, &empty, ext.span, 0);
        let id = ExternId(self.program.externs.len() as u32);
        self.program.externs.push(ExternDecl {
            id,
            name: ext.name.clone(),
            abi: ext.abi.clone(),
            params,
            ret,
            span: ext.span,
        });
        self.extern_map.insert(sym, id);
        id
    }

    fn mono_adt(&mut self, def: DefId, args: Vec<MirTyId>, depth: usize) -> AdtId {
        if let Some(&id) = self.adt_map.get(&(def, args.clone())) {
            return id;
        }
        let Some(info) = self.hir.defs.get(&def) else {
            let id = AdtId(self.program.types.adts.len() as u32);
            self.program.types.adts.push(AdtDef {
                id,
                source_def: Some(def),
                type_args: args.clone(),
                display_name: format!("unknown_{}", def.0),
                c_name: format!("nx_t_unk_{}", id.0),
                kind: AdtKind::Struct,
                role: AdtRole::Opaque,
                fields: Vec::new(),
                variants: Vec::new(),
                is_copy: false,
                repr_c: false,
                drop_fn: None,
                span: Span::default(),
            });
            return id;
        };
        if depth > MAX_MONO_DEPTH {
            self.emit_error(
                info.span,
                format!(
                    "monomorphization depth limit ({MAX_MONO_DEPTH}) exceeded for type `{}`",
                    info.name
                ),
            );
            let id = AdtId(self.program.types.adts.len() as u32);
            self.program.types.adts.push(AdtDef {
                id,
                source_def: Some(def),
                type_args: args.clone(),
                display_name: info.name.clone(),
                c_name: format!("nx_t_ovf_{}", id.0),
                kind: AdtKind::Struct,
                role: AdtRole::Opaque,
                fields: Vec::new(),
                variants: Vec::new(),
                is_copy: false,
                repr_c: false,
                drop_fn: None,
                span: info.span,
            });
            return id;
        }
        let id = AdtId(self.program.types.adts.len() as u32);
        let role = if def == DEF_OPTION {
            AdtRole::Option
        } else if def == DEF_RESULT {
            AdtRole::Result
        } else if def == DEF_IO_ERROR {
            AdtRole::IoError
        } else if def == DEF_TRY_FROM_ERROR {
            AdtRole::TryFromError
        } else if info.opaque {
            AdtRole::Opaque
        } else {
            AdtRole::User
        };
        let display_name = if args.is_empty() {
            info.name.clone()
        } else {
            let inner: Vec<_> = args.iter().map(|a| self.program.types.format(*a)).collect();
            format!("{}<{}>", info.name, inner.join(", "))
        };
        let c_name = if info.repr_c && args.is_empty() && !is_c_keyword(&info.name) {
            sanitize_ident(&info.name)
        } else {
            format!("nx_t_{}_{}", sanitize_ident(&info.name), id.0)
        };
        // Insert placeholder before recursing so self-referential Box/Vec ADTs terminate.
        self.program.types.adts.push(AdtDef {
            id,
            source_def: Some(def),
            type_args: args.clone(),
            display_name,
            c_name,
            kind: match info.kind {
                HirDefKind::Struct => AdtKind::Struct,
                HirDefKind::Enum => AdtKind::Enum,
            },
            role,
            fields: Vec::new(),
            variants: Vec::new(),
            is_copy: false,
            repr_c: info.repr_c,
            drop_fn: None,
            span: info.span,
        });
        self.adt_map.insert((def, args.clone()), id);

        let substs: BTreeMap<u32, MirTyId> = info
            .generics
            .iter()
            .copied()
            .zip(args.iter().copied())
            .collect();
        let fields: Vec<AdtField> = if def == DEF_DURATION {
            // ADR-0055 (13C-pending-future-impl-1): `Duration` is opaque to
            // the language, but the timer-future lowering needs its payload.
            // The ADT carries exactly one `u64` millisecond field; nothing
            // else in the milestone reads it.
            vec![AdtField {
                name: "millis".into(),
                ty: self.program.types.intern(MirTy::U64),
            }]
        } else {
            info.fields
                .iter()
                .map(|f| AdtField {
                    name: f.name.clone(),
                    ty: self.mono_ty(f.ty, &substs, f.span, depth + 1),
                })
                .collect()
        };
        let variants: Vec<AdtVariant> = info
            .variants
            .iter()
            .map(|v| AdtVariant {
                name: v.name.clone(),
                fields: v
                    .fields
                    .iter()
                    .map(|&t| self.mono_ty(t, &substs, v.span, depth + 1))
                    .collect(),
            })
            .collect();

        // Check for a user `impl Drop for Def`.
        let drop_fn = self.find_drop_impl(def, &args, depth + 1);
        let all_fields_copy = fields.iter().all(|f| self.program.types.is_copy(f.ty))
            && variants
                .iter()
                .all(|v| v.fields.iter().all(|&t| self.program.types.is_copy(t)));
        let is_unit_enum =
            info.kind == HirDefKind::Enum && variants.iter().all(|v| v.fields.is_empty());
        // Opaque UI handle adts (docs/ui/UI_LANGUAGE.md §9.3.6/§9.3.7:
        // Context and State are `Copy`; nodes, keys and handlers are value
        // handles into the runtime arenas) copy as plain `uint64_t`s.
        let is_ui_handle = info.opaque
            && matches!(
                info.name.as_str(),
                "Node" | "State" | "Handler" | "Key" | "Context"
            );
        let is_copy = drop_fn.is_none()
            && (!info.opaque || is_ui_handle)
            && (matches!(
                role,
                AdtRole::Option | AdtRole::Result | AdtRole::IoError | AdtRole::TryFromError
            ) && all_fields_copy
                || is_unit_enum
                || (info.derive_copy && all_fields_copy));

        let slot = &mut self.program.types.adts[id.0 as usize];
        slot.fields = fields;
        slot.variants = variants;
        slot.drop_fn = drop_fn;
        slot.is_copy = is_copy;
        id
    }

    fn find_drop_impl(&mut self, def: DefId, args: &[MirTyId], depth: usize) -> Option<MirFnId> {
        let impls = &self.hir.impls;
        for imp in impls {
            if !imp
                .trait_ref
                .as_ref()
                .is_some_and(|(t, _)| *t == TRAIT_DROP)
            {
                continue;
            }
            let (imp_def, imp_args) = match self.hir.types.get(imp.self_ty) {
                HirTy::Struct(d, a) | HirTy::Enum(d, a) if *d == def => (*d, a.clone()),
                _ => continue,
            };
            let _ = imp_def;
            let mut map = BTreeMap::new();
            for (&ia, &ca) in imp_args.iter().zip(args.iter()) {
                if let HirTy::Param(p) = self.hir.types.get(ia) {
                    map.insert(*p, ca);
                }
            }
            if let Some(&sym) = imp.methods.get("drop") {
                return Some(self.mono_fn(sym, &map, depth, imp.span));
            }
        }
        None
    }

    fn mono_ty(
        &mut self,
        ty: HirTyId,
        substs: &BTreeMap<u32, MirTyId>,
        span: Span,
        depth: usize,
    ) -> MirTyId {
        match self.hir.types.get(ty).clone() {
            HirTy::Unit => self.unit_ty,
            HirTy::Never => self.never_ty,
            HirTy::Bool => self.bool_ty,
            HirTy::I8 => self.program.types.intern(MirTy::I8),
            HirTy::I16 => self.program.types.intern(MirTy::I16),
            HirTy::I32 => self.program.types.intern(MirTy::I32),
            HirTy::I64 => self.program.types.intern(MirTy::I64),
            HirTy::I128 => self.program.types.intern(MirTy::I128),
            HirTy::Isize => self.program.types.intern(MirTy::Isize),
            HirTy::U8 => self.program.types.intern(MirTy::U8),
            HirTy::U16 => self.program.types.intern(MirTy::U16),
            HirTy::U32 => self.u32_ty,
            HirTy::U64 => self.program.types.intern(MirTy::U64),
            HirTy::U128 => self.program.types.intern(MirTy::U128),
            HirTy::Usize => self.usize_ty,
            HirTy::F32 => self.program.types.intern(MirTy::F32),
            HirTy::F64 => self.program.types.intern(MirTy::F64),
            HirTy::Char => self.program.types.intern(MirTy::Char),
            HirTy::Str => self.str_ty,
            HirTy::String => self.program.types.intern(MirTy::String),
            HirTy::Tuple(elems) => {
                if elems.is_empty() {
                    self.unit_ty
                } else {
                    let es = elems
                        .into_iter()
                        .map(|e| self.mono_ty(e, substs, span, depth))
                        .collect();
                    self.program.types.intern(MirTy::Tuple(es))
                }
            }
            HirTy::Array(inner, len) => {
                let inner = self.mono_ty(inner, substs, span, depth);
                self.program.types.intern(MirTy::Array(inner, len))
            }
            HirTy::Slice(inner) => {
                let inner = self.mono_ty(inner, substs, span, depth);
                self.program.types.intern(MirTy::UnsizedSlice(inner))
            }
            HirTy::Struct(def, args) if def == DEF_VEC => {
                let elem = args
                    .first()
                    .map(|&a| self.mono_ty(a, substs, span, depth))
                    .unwrap_or(self.error_ty);
                self.program.types.intern(MirTy::Vec(elem))
            }
            HirTy::Struct(def, args) if def == DEF_BOX => {
                let elem = args
                    .first()
                    .map(|&a| self.mono_ty(a, substs, span, depth))
                    .unwrap_or(self.error_ty);
                self.program.types.intern(MirTy::Box(elem))
            }
            HirTy::Struct(def, args) if def == DEF_SHARED => {
                let elem = args
                    .first()
                    .map(|&a| self.mono_ty(a, substs, span, depth))
                    .unwrap_or(self.error_ty);
                self.program.types.intern(MirTy::Shared(elem))
            }
            HirTy::Struct(def, args) if def == DEF_MUTEX => {
                let elem = args
                    .first()
                    .map(|&a| self.mono_ty(a, substs, span, depth))
                    .unwrap_or(self.error_ty);
                self.program.types.intern(MirTy::Mutex(elem))
            }
            HirTy::Struct(def, args) if def == DEF_LOCK_GUARD => {
                let elem = args
                    .first()
                    .map(|&a| self.mono_ty(a, substs, span, depth))
                    .unwrap_or(self.error_ty);
                self.program.types.intern(MirTy::LockGuard(elem))
            }
            HirTy::Struct(def, args) if def == DEF_RANGE => {
                let elem = args
                    .first()
                    .map(|&a| self.mono_ty(a, substs, span, depth))
                    .unwrap_or(self.error_ty);
                self.program.types.intern(MirTy::Range(elem))
            }
            HirTy::Struct(def, args) | HirTy::Enum(def, args) => {
                let margs = args
                    .into_iter()
                    .map(|a| self.mono_ty(a, substs, span, depth))
                    .collect();
                let adt = self.mono_adt(def, margs, depth);
                self.program.types.intern(MirTy::Adt(adt))
            }
            HirTy::Ref(mode, inner) => {
                let inner_form = self.hir.types.get(inner).clone();
                match (mode, inner_form) {
                    (HirRefMode::Borrow, HirTy::Str) => self.str_ty,
                    (HirRefMode::Borrow, HirTy::Slice(e)) => {
                        let e = self.mono_ty(e, substs, span, depth);
                        self.program.types.intern(MirTy::Slice(e))
                    }
                    (HirRefMode::Mut, HirTy::Slice(e)) => {
                        let e = self.mono_ty(e, substs, span, depth);
                        self.program.types.intern(MirTy::MutSlice(e))
                    }
                    _ => {
                        let m = self.mono_ty(inner, substs, span, depth);
                        match (mode, self.program.types.get(m).clone()) {
                            (HirRefMode::Borrow, MirTy::Str) => self.str_ty,
                            (HirRefMode::Borrow, MirTy::Ref(_) | MirTy::Slice(_)) => m,
                            (HirRefMode::Borrow, MirTy::MutRef(x)) => {
                                self.program.types.intern(MirTy::Ref(x))
                            }
                            (HirRefMode::Borrow, MirTy::MutSlice(x)) => {
                                self.program.types.intern(MirTy::Slice(x))
                            }
                            (HirRefMode::Mut, MirTy::MutRef(_) | MirTy::MutSlice(_)) => m,
                            (HirRefMode::Borrow, _) => self.program.types.intern(MirTy::Ref(m)),
                            (HirRefMode::Mut, _) => self.program.types.intern(MirTy::MutRef(m)),
                        }
                    }
                }
            }
            HirTy::RawPtr { mutable, inner } => {
                let inner = self.mono_ty(inner, substs, span, depth);
                self.program.types.intern(MirTy::RawPtr { mutable, inner })
            }
            HirTy::FnPtr { params, ret } => {
                let ps = params
                    .into_iter()
                    .map(|p| self.mono_ty(p, substs, span, depth))
                    .collect();
                let r = self.mono_ty(ret, substs, span, depth);
                self.program
                    .types
                    .intern(MirTy::FnPtr { params: ps, ret: r })
            }
            HirTy::Closure { params, ret, .. } => {
                // Closure locals get their exact `MirTy::Closure(cid)` patched
                // when lowering the closure expression; here return a compatible
                // FnPtr fallback for signature positions.
                let ps = params
                    .into_iter()
                    .map(|p| self.mono_ty(p, substs, span, depth))
                    .collect();
                let r = self.mono_ty(ret, substs, span, depth);
                self.program
                    .types
                    .intern(MirTy::FnPtr { params: ps, ret: r })
            }
            HirTy::Future(inner) => {
                let inner = self.mono_ty(inner, substs, span, depth);
                self.program.types.intern(MirTy::Future(inner))
            }
            HirTy::Param(p) => match substs.get(&p).copied() {
                Some(t) => t,
                None => {
                    self.emit_error(span, format!("unresolved generic parameter T{p} in MIR"));
                    self.error_ty
                }
            },
            HirTy::Error => {
                self.emit_error(span, "error type reached MIR lowering");
                self.error_ty
            }
        }
    }

    fn mono_fn(
        &mut self,
        symbol: SymbolId,
        substs: &BTreeMap<u32, MirTyId>,
        depth: usize,
        span: Span,
    ) -> MirFnId {
        let hfn = self.hir.functions[&symbol].clone();
        let key_args: Vec<MirTyId> = hfn
            .generics
            .iter()
            .map(|g| substs.get(g).copied().unwrap_or(self.error_ty))
            .collect();
        if let Some(&id) = self.fn_map.get(&(symbol, key_args.clone())) {
            return id;
        }
        let exceeded = depth > MAX_MONO_DEPTH;
        if exceeded {
            self.emit_error(
                span,
                format!(
                    "monomorphization depth limit ({MAX_MONO_DEPTH}) exceeded for `{}`",
                    hfn.name
                ),
            );
        }
        let id = MirFnId(self.program.functions.len() as u32);
        let is_entry = hfn.name == "main" && hfn.module_path.is_empty() && hfn.impl_id.is_none();
        let base_name = if is_entry {
            "nx_u_main".to_string()
        } else if hfn.module_path.is_empty() && hfn.impl_id.is_none() && hfn.generics.is_empty() {
            format!("nx_u_{}", sanitize_ident(&hfn.name))
        } else {
            let prefix = if hfn.module_path.is_empty() {
                String::new()
            } else {
                format!("{}_", sanitize_path(&hfn.module_path))
            };
            format!("nx_u_{prefix}{}_{}", sanitize_ident(&hfn.name), id.0)
        };
        let mangled_name = self.alloc_mangled(base_name);
        let linkage = if hfn.is_pub && !is_entry && hfn.generics.is_empty() && hfn.impl_id.is_none()
        {
            Linkage::Exported
        } else {
            Linkage::Internal
        };

        let ret_ty = self.mono_ty(hfn.ret_ty, substs, hfn.span, depth);
        let mut locals = Vec::new();
        locals.push(self.make_local(LocalId(0), ret_ty, None, true, None, true, hfn.span));
        for (i, p) in hfn.params.iter().enumerate() {
            let pty = self.mono_ty(p.ty, substs, p.span, depth);
            let mutable = p.mode == ParamMode::Mut
                || hfn
                    .locals
                    .get(p.local.0 as usize)
                    .is_some_and(|l| l.mutable);
            locals.push(self.make_local(
                LocalId((i + 1) as u32),
                pty,
                Some(p.name.clone()),
                mutable,
                Some(p.mode),
                false,
                p.span,
            ));
        }

        self.program.functions.push(MirFn {
            id,
            source_name: hfn.name.clone(),
            module_path: hfn.module_path.clone(),
            mangled_name,
            linkage,
            is_entry,
            is_async: hfn.is_async,
            async_frame: None,
            arg_count: hfn.params.len(),
            locals,
            blocks: Vec::new(),
            span: hfn.span,
        });
        self.fn_map.insert((symbol, key_args), id);
        let fn_substs: BTreeMap<u32, MirTyId> = hfn
            .generics
            .iter()
            .filter_map(|g| substs.get(g).map(|&t| (*g, t)))
            .collect();
        if !exceeded {
            self.pending.push_back(PendingFn::Normal {
                id,
                symbol,
                substs: fn_substs,
                depth: depth + 1,
            });
        }
        id
    }

    #[allow(clippy::too_many_arguments)]
    fn make_local(
        &self,
        id: LocalId,
        ty: MirTyId,
        name: Option<String>,
        mutable: bool,
        mode: Option<ParamMode>,
        is_temp: bool,
        span: Span,
    ) -> LocalDecl {
        LocalDecl {
            id,
            ty,
            name,
            mutable,
            mode,
            ownership: OwnershipMeta {
                is_copy: self.program.types.is_copy(ty),
                needs_drop: self.program.types.needs_drop(ty),
                is_view: self.program.types.is_view(ty),
                is_temp,
            },
            span,
        }
    }

    fn intern_ref(&mut self, inner: MirTyId, mutable: bool) -> MirTyId {
        if mutable {
            self.program.types.intern(MirTy::MutRef(inner))
        } else {
            self.program.types.intern(MirTy::Ref(inner))
        }
    }

    fn intern_option(&mut self, elem: MirTyId, depth: usize) -> MirTyId {
        let adt = self.mono_adt(DEF_OPTION, vec![elem], depth);
        self.program.types.intern(MirTy::Adt(adt))
    }

    fn intern_result(&mut self, ok: MirTyId, err: MirTyId, depth: usize) -> MirTyId {
        let adt = self.mono_adt(DEF_RESULT, vec![ok, err], depth);
        self.program.types.intern(MirTy::Adt(adt))
    }

    /// Resolves a trait method call `trait_def::method` on concrete `self_ty`.
    fn resolve_trait_impl(
        &mut self,
        trait_def: DefId,
        method: &str,
        self_ty: MirTyId,
    ) -> Option<(SymbolId, BTreeMap<u32, MirTyId>)> {
        // Strip leading refs on receiver when matching impl `Self`.
        let concrete = match self.program.types.get(self_ty) {
            MirTy::Ref(i) | MirTy::MutRef(i) => *i,
            _ => self_ty,
        };
        for imp in &self.hir.impls {
            if !imp.trait_ref.as_ref().is_some_and(|(t, _)| *t == trait_def) {
                continue;
            }
            let Some(&sym) = imp.methods.get(method) else {
                continue;
            };
            let mut map = BTreeMap::new();
            if self.match_hir_to_mir_ty(imp.self_ty, concrete, &mut map) {
                return Some((sym, map));
            }
        }
        None
    }

    fn match_hir_to_mir_ty(
        &self,
        pat: HirTyId,
        concrete: MirTyId,
        out: &mut BTreeMap<u32, MirTyId>,
    ) -> bool {
        match (self.hir.types.get(pat), self.program.types.get(concrete)) {
            (HirTy::Param(p), _) => {
                if let Some(&prev) = out.get(p) {
                    prev == concrete
                } else {
                    out.insert(*p, concrete);
                    true
                }
            }
            (HirTy::Unit, MirTy::Unit)
            | (HirTy::Bool, MirTy::Bool)
            | (HirTy::I8, MirTy::I8)
            | (HirTy::I16, MirTy::I16)
            | (HirTy::I32, MirTy::I32)
            | (HirTy::I64, MirTy::I64)
            | (HirTy::I128, MirTy::I128)
            | (HirTy::Isize, MirTy::Isize)
            | (HirTy::U8, MirTy::U8)
            | (HirTy::U16, MirTy::U16)
            | (HirTy::U32, MirTy::U32)
            | (HirTy::U64, MirTy::U64)
            | (HirTy::U128, MirTy::U128)
            | (HirTy::Usize, MirTy::Usize)
            | (HirTy::F32, MirTy::F32)
            | (HirTy::F64, MirTy::F64)
            | (HirTy::Char, MirTy::Char)
            | (HirTy::Str, MirTy::Str)
            | (HirTy::String, MirTy::String) => true,
            (HirTy::Struct(d, pa), MirTy::Adt(adt_id))
            | (HirTy::Enum(d, pa), MirTy::Adt(adt_id)) => {
                let Some(def_info) = self.hir.defs.get(d) else {
                    return false;
                };
                let Some(((key_def, key_args), _)) =
                    self.adt_map.iter().find(|((_, _), id)| **id == *adt_id)
                else {
                    return false;
                };
                if key_def != d || pa.len() != key_args.len() {
                    let _ = def_info;
                    return false;
                }
                pa.iter()
                    .zip(key_args.iter())
                    .all(|(p, c)| self.match_hir_to_mir_ty(*p, *c, out))
            }
            (HirTy::Tuple(ps), MirTy::Tuple(cs)) if ps.len() == cs.len() => ps
                .iter()
                .zip(cs.iter())
                .all(|(p, c)| self.match_hir_to_mir_ty(*p, *c, out)),
            (HirTy::Array(p, n1), MirTy::Array(c, n2)) if n1 == n2 => {
                self.match_hir_to_mir_ty(*p, *c, out)
            }
            (HirTy::Ref(HirRefMode::Borrow, p), MirTy::Ref(c))
            | (HirTy::Ref(HirRefMode::Mut, p), MirTy::MutRef(c)) => {
                self.match_hir_to_mir_ty(*p, *c, out)
            }
            (HirTy::Ref(HirRefMode::Borrow, p), MirTy::Str)
                if matches!(self.hir.types.get(*p), HirTy::Str) =>
            {
                true
            }
            (HirTy::Ref(HirRefMode::Borrow, p), MirTy::Slice(c))
            | (HirTy::Ref(HirRefMode::Mut, p), MirTy::MutSlice(c)) => {
                match self.hir.types.get(*p) {
                    HirTy::Slice(pe) => self.match_hir_to_mir_ty(*pe, *c, out),
                    _ => false,
                }
            }
            (HirTy::Struct(d, pa), MirTy::Vec(c)) if *d == DEF_VEC && pa.len() == 1 => {
                self.match_hir_to_mir_ty(pa[0], *c, out)
            }
            (HirTy::Struct(d, pa), MirTy::Box(c)) if *d == DEF_BOX && pa.len() == 1 => {
                self.match_hir_to_mir_ty(pa[0], *c, out)
            }
            (HirTy::Struct(d, pa), MirTy::Shared(c)) if *d == DEF_SHARED && pa.len() == 1 => {
                self.match_hir_to_mir_ty(pa[0], *c, out)
            }
            (HirTy::Struct(d, pa), MirTy::Mutex(c)) if *d == DEF_MUTEX && pa.len() == 1 => {
                self.match_hir_to_mir_ty(pa[0], *c, out)
            }
            _ => false,
        }
    }

    /// Generates an ABI-adapting wrapper function if `target`'s signature differs
    /// (e.g. `borrow I32` param vs by-value `I32` fn pointer `fn(I32) -> I32`).
    fn wrap_fn_for_ptr(
        &mut self,
        target: MirFnId,
        expected_params: &[MirTyId],
        expected_ret: MirTyId,
        span: Span,
    ) -> MirFnId {
        let tf = &self.program.functions[target.0 as usize];
        let actual_params: Vec<MirTyId> = (0..tf.arg_count).map(|i| tf.locals[1 + i].ty).collect();
        let actual_ret = tf.locals[0].ty;
        if actual_params == expected_params && actual_ret == expected_ret {
            return target;
        }
        let key = (target, expected_params.to_vec(), expected_ret);
        if let Some(&wid) = self.wrapper_map.get(&key) {
            return wid;
        }
        let wid = MirFnId(self.program.functions.len() as u32);
        let mangled = self.alloc_mangled(format!("nx_fn_wrap_{}", wid.0));
        let mut locals = Vec::new();
        locals.push(self.make_local(LocalId(0), expected_ret, None, true, None, true, span));
        for (i, &pt) in expected_params.iter().enumerate() {
            locals.push(self.make_local(
                LocalId((i + 1) as u32),
                pt,
                None,
                true,
                None,
                false,
                span,
            ));
        }
        let mut stmts = Vec::new();
        let mut call_args = Vec::new();
        for (i, (&ep, &ap)) in expected_params.iter().zip(actual_params.iter()).enumerate() {
            let p_local = LocalId((i + 1) as u32);
            if ep == ap {
                let op = if self.program.types.is_copy(ep) {
                    Operand::Copy(Place::local(p_local))
                } else {
                    Operand::Move(Place::local(p_local))
                };
                call_args.push(op);
            } else if self.program.types.get(ap) == &MirTy::Ref(ep) {
                let tid = LocalId(locals.len() as u32);
                locals.push(self.make_local(tid, ap, None, true, None, true, span));
                stmts.push(Statement {
                    kind: StatementKind::Assign(
                        Place::local(tid),
                        Rvalue::Ref {
                            mutable: false,
                            place: Place::local(p_local),
                        },
                    ),
                    span,
                });
                call_args.push(Operand::Copy(Place::local(tid)));
            } else if self.program.types.get(ep) == &MirTy::Ref(ap) {
                let place = Place::local(p_local).project(Projection::Deref);
                let op = if self.program.types.is_copy(ap) {
                    Operand::Copy(place)
                } else {
                    Operand::Move(place)
                };
                call_args.push(op);
            } else {
                call_args.push(Operand::Copy(Place::local(p_local)));
            }
        }
        let ret_bb = BlockId(1);
        let bb0 = BasicBlock {
            statements: stmts,
            terminator: Some(Terminator {
                kind: TerminatorKind::Call {
                    func: Callee::Direct(target),
                    args: call_args,
                    destination: Place::local(LocalId(0)),
                    target: Some(ret_bb),
                },
                span,
            }),
        };
        let bb1 = BasicBlock {
            statements: Vec::new(),
            terminator: Some(Terminator {
                kind: TerminatorKind::Return,
                span,
            }),
        };
        self.program.functions.push(MirFn {
            id: wid,
            source_name: mangled.clone(),
            module_path: Vec::new(),
            mangled_name: mangled,
            linkage: Linkage::Internal,
            is_entry: false,
            is_async: false,
            async_frame: None,
            arg_count: expected_params.len(),
            locals,
            blocks: vec![bb0, bb1],
            span,
        });
        self.wrapper_map.insert(key, wid);
        wid
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LocalInit {
    Uninit,
    Init,
    MaybeInit,
}

impl LocalInit {
    fn join(self, other: Self) -> Self {
        if self == other { self } else { Self::MaybeInit }
    }
}

#[derive(Clone, Debug)]
struct ScopeFrame {
    locals: Vec<LocalId>,
    drops: Vec<Place>,
    consumed_roots: Vec<LocalId>,
    defers: Vec<HirExpr>,
}

#[derive(Debug)]
enum PatternBindMode<'a> {
    Normal,
    Guard(&'a mut BTreeSet<HirLocalId>),
    Skip(&'a BTreeSet<HirLocalId>),
}

#[derive(Clone, Debug)]
struct LoopContext {
    break_block: BlockId,
    continue_block: BlockId,
    break_dest: Place,
    scope_depth: usize,
    break_reachable: bool,
}

struct FnBuilder<'a, 'b> {
    mono: &'b mut MonoCtx<'a>,
    fn_id: MirFnId,
    hir_fn_symbol: SymbolId,
    hir_locals: Vec<nexa_hir::HirLocal>,
    substs: BTreeMap<u32, MirTyId>,
    depth: usize,
    locals: Vec<LocalDecl>,
    blocks: Vec<BasicBlock>,
    cur_bb: BlockId,
    terminated: bool,
    hir_to_mir: BTreeMap<HirLocalId, Place>,
    closure_map: BTreeMap<LocalId, ClosureId>,
    init_state: Vec<LocalInit>,
    drop_flags: BTreeMap<LocalId, LocalId>,
    scopes: Vec<ScopeFrame>,
    loops: Vec<LoopContext>,
    suspend_counter: u32,
    is_async: bool,
    /// True when this function's return type is `Future(_)` — the rule-H
    /// handler shape. Vehicle context for framing `AsyncBlock` children
    /// (PD-34); the frame itself is built for the *block*, not this fn.
    is_future_ret: bool,
    /// True when this function is the rule-H closure of a
    /// `Handler::new_async` argument (PD-34 vehicle 1). Type-based
    /// `is_future_ret` alone is too wide — a `Future`-returning closure
    /// outside `new_async` / `spawn` stays a non-vehicle (PD-34: async
    /// closures in non-vehicle positions remain E0801).
    rule_h: bool,
    /// Nesting depth inside the argument list of a `ui::Handler::new_async`
    /// call (PD-34 vehicle 1). While > 0, a `Closure` expression lowered
    /// here is recorded as the rule-H handler closure (its `Future(_)` body
    /// may frame async blocks). Saved and restored around argument
    /// lowering rather than inferred at the drain site.
    rule_h_depth: usize,
    /// Nesting depth inside the argument list of a `ui::__spawn` call
    /// (PD-34 vehicle 2). While > 0, an `AsyncBlock` is framed instead of
    /// rejected. Saved and restored around argument lowering rather than
    /// inferred at the drain site.
    /// relying on block structure.
    spawn_arg_depth: u32,
    /// Pending `StorageLive` + drop-flag init statements prepended to `bb0`.
    prologue: Vec<Statement>,
}

impl<'a, 'b> FnBuilder<'a, 'b> {
    fn new(
        mono: &'b mut MonoCtx<'a>,
        fn_id: MirFnId,
        hfn: &HirFn,
        substs: BTreeMap<u32, MirTyId>,
        depth: usize,
    ) -> Self {
        let f = &mono.program.functions[fn_id.0 as usize];
        let locals = f.locals.clone();
        let is_async = f.is_async;
        let is_future_ret = matches!(mono.program.types.get(f.locals[0].ty), MirTy::Future(_));
        let mut init_state = vec![LocalInit::Uninit; locals.len()];
        for slot in init_state.iter_mut().take(f.arg_count + 1).skip(1) {
            *slot = LocalInit::Init;
        }
        Self {
            mono,
            fn_id,
            hir_fn_symbol: hfn.symbol,
            hir_locals: hfn.locals.clone(),
            substs,
            depth,
            locals,
            blocks: vec![BasicBlock {
                statements: Vec::new(),
                terminator: None,
            }],
            cur_bb: BlockId(0),
            terminated: false,
            hir_to_mir: BTreeMap::new(),
            closure_map: BTreeMap::new(),
            init_state,
            drop_flags: BTreeMap::new(),
            scopes: Vec::new(),
            loops: Vec::new(),
            suspend_counter: 0,
            is_async,
            is_future_ret,
            rule_h: false,
            spawn_arg_depth: 0,
            rule_h_depth: 0,
            prologue: Vec::new(),
        }
    }

    fn finish(mut self) {
        if !self.prologue.is_empty() {
            let mut stmts = self.prologue;
            stmts.append(&mut self.blocks[0].statements);
            self.blocks[0].statements = stmts;
        }
        // Any empty trailing block left unterminated gets `Unreachable` (or `Return` for unit bb0).
        for bb in &mut self.blocks {
            if bb.terminator.is_none() {
                bb.terminator = Some(Terminator {
                    kind: TerminatorKind::Unreachable,
                    span: Span::default(),
                });
            }
        }
        let async_frame = if self.is_async {
            let output_ty = self.locals[0].ty;
            let future_ty = self.mono.program.types.intern(MirTy::Future(output_ty));
            let mut drop_flags: Vec<(LocalId, LocalId)> =
                self.drop_flags.iter().map(|(l, f)| (*l, *f)).collect();
            drop_flags.sort_by_key(|(l, _)| l.0);
            Some(AsyncFrameInfo {
                state_count: self.suspend_counter + 2,
                captured_locals: self
                    .locals
                    .iter()
                    .filter(|l| l.id.0 > 0 && !l.ownership.is_temp)
                    .map(|l| l.id)
                    .collect(),
                output_ty,
                future_ty,
                drop_flags,
            })
        } else {
            None
        };
        let f = &mut self.mono.program.functions[self.fn_id.0 as usize];
        f.locals = self.locals;
        f.blocks = self.blocks;
        f.async_frame = async_frame;
    }

    fn new_block(&mut self) -> BlockId {
        let id = BlockId(self.blocks.len() as u32);
        self.blocks.push(BasicBlock {
            statements: Vec::new(),
            terminator: None,
        });
        id
    }

    fn switch_to(&mut self, bb: BlockId) {
        self.cur_bb = bb;
        self.terminated = self.blocks[bb.0 as usize].terminator.is_some();
    }

    fn push_stmt(&mut self, kind: StatementKind, span: Span) {
        if !self.terminated {
            self.blocks[self.cur_bb.0 as usize]
                .statements
                .push(Statement { kind, span });
        }
    }

    fn terminate(&mut self, kind: TerminatorKind, span: Span) {
        if !self.terminated {
            self.blocks[self.cur_bb.0 as usize].terminator = Some(Terminator { kind, span });
            self.terminated = true;
        }
    }

    fn alloc_temp(&mut self, ty: MirTyId, span: Span) -> LocalId {
        let id = LocalId(self.locals.len() as u32);
        let decl = self.mono.make_local(id, ty, None, true, None, true, span);
        self.locals.push(decl);
        self.init_state.push(LocalInit::Uninit);
        self.prologue.push(Statement {
            kind: StatementKind::StorageLive(id),
            span,
        });
        id
    }

    fn alloc_scoped_temp(&mut self, ty: MirTyId, span: Span) -> LocalId {
        if !self.mono.program.types.needs_drop(ty) || self.scopes.is_empty() {
            return self.alloc_temp(ty, span);
        }
        let id = LocalId(self.locals.len() as u32);
        let decl = self.mono.make_local(id, ty, None, true, None, true, span);
        self.locals.push(decl);
        self.init_state.push(LocalInit::Uninit);
        self.push_stmt(StatementKind::StorageLive(id), span);
        let flag = self.alloc_temp(self.mono.bool_ty, span);
        self.prologue.push(Statement {
            kind: StatementKind::Assign(
                Place::local(flag),
                Rvalue::Use(Operand::Constant(MirConst {
                    ty: self.mono.bool_ty,
                    value: MirConstVal::Bool(false),
                })),
            ),
            span,
        });
        self.drop_flags.insert(id, flag);
        if let Some(scope) = self.scopes.last_mut() {
            scope.locals.push(id);
        }
        id
    }

    fn alloc_user_local(
        &mut self,
        name: String,
        ty: MirTyId,
        mutable: bool,
        span: Span,
    ) -> LocalId {
        let id = LocalId(self.locals.len() as u32);
        let decl = self
            .mono
            .make_local(id, ty, Some(name), mutable, None, false, span);
        let needs_drop = decl.ownership.needs_drop;
        self.locals.push(decl);
        self.init_state.push(LocalInit::Uninit);
        self.push_stmt(StatementKind::StorageLive(id), span);
        if needs_drop {
            let flag = self.alloc_temp(self.mono.bool_ty, span);
            self.prologue.push(Statement {
                kind: StatementKind::Assign(
                    Place::local(flag),
                    Rvalue::Use(Operand::Constant(MirConst {
                        ty: self.mono.bool_ty,
                        value: MirConstVal::Bool(false),
                    })),
                ),
                span,
            });
            self.drop_flags.insert(id, flag);
        }
        if let Some(scope) = self.scopes.last_mut() {
            scope.locals.push(id);
        }
        id
    }

    fn restore_init(&mut self, snap: &[LocalInit]) {
        let cur_len = self.locals.len();
        if self.init_state.len() < cur_len {
            self.init_state.resize(cur_len, LocalInit::Uninit);
        }
        let n = snap.len().min(cur_len);
        self.init_state[..n].copy_from_slice(&snap[..n]);
        for s in &mut self.init_state[n..] {
            *s = LocalInit::Uninit;
        }
    }

    fn set_init(&mut self, local: LocalId, state: LocalInit) {
        let i = local.0 as usize;
        if i >= self.init_state.len() {
            self.init_state.resize(i + 1, LocalInit::Uninit);
        }
        self.init_state[i] = state;
    }

    fn mark_init(&mut self, local: LocalId, span: Span) {
        self.set_init(local, LocalInit::Init);
        if let Some(&flag) = self.drop_flags.get(&local) {
            self.push_stmt(
                StatementKind::Assign(
                    Place::local(flag),
                    Rvalue::Use(Operand::Constant(MirConst {
                        ty: self.mono.bool_ty,
                        value: MirConstVal::Bool(true),
                    })),
                ),
                span,
            );
        }
    }

    fn mark_moved(&mut self, local: LocalId, span: Span) {
        let i = local.0 as usize;
        if i < self.init_state.len() {
            self.init_state[i] = LocalInit::Uninit;
        }
        if let Some(&flag) = self.drop_flags.get(&local) {
            self.push_stmt(
                StatementKind::Assign(
                    Place::local(flag),
                    Rvalue::Use(Operand::Constant(MirConst {
                        ty: self.mono.bool_ty,
                        value: MirConstVal::Bool(false),
                    })),
                ),
                span,
            );
        }
    }

    fn emit_assign_local(&mut self, local: LocalId, rv: Rvalue, span: Span) {
        self.push_stmt(StatementKind::Assign(Place::local(local), rv), span);
        self.mark_init(local, span);
    }

    fn push_scope(&mut self) {
        self.scopes.push(ScopeFrame {
            locals: Vec::new(),
            drops: Vec::new(),
            consumed_roots: Vec::new(),
            defers: Vec::new(),
        });
    }

    fn pop_scope(&mut self, span: Span) {
        let Some(frame) = self.scopes.pop() else {
            return;
        };
        if !self.terminated {
            self.emit_frame_cleanup(&frame, span);
        }
    }

    fn emit_cleanup_to_depth(&mut self, target_depth: usize, span: Span) {
        if self.terminated || self.scopes.len() <= target_depth {
            return;
        }
        let frames: Vec<ScopeFrame> = self.scopes[target_depth..].to_vec();
        for frame in frames.iter().rev() {
            self.emit_frame_cleanup(frame, span);
        }
    }

    fn emit_frame_cleanup(&mut self, frame: &ScopeFrame, span: Span) {
        // 1. `defer` actions execute LIFO BEFORE local drops (`MEMORY_MODEL §4`).
        for defer_expr in frame.defers.iter().rev() {
            let _ = self.lower_expr(defer_expr, None);
        }
        // 2. Drop initialized owned locals in reverse declaration order.
        for &local in frame.locals.iter().rev() {
            if self.terminated {
                break;
            }
            let consumed_here = frame.consumed_roots.contains(&local);
            if !consumed_here && self.locals[local.0 as usize].ownership.needs_drop {
                let state = self.init_state[local.0 as usize];
                match state {
                    LocalInit::Init => {
                        self.push_stmt(StatementKind::Drop(Place::local(local)), span);
                        self.mark_moved(local, span);
                    }
                    LocalInit::MaybeInit => {
                        if let Some(&flag) = self.drop_flags.get(&local) {
                            let drop_bb = self.new_block();
                            let cont_bb = self.new_block();
                            self.terminate(
                                TerminatorKind::SwitchInt {
                                    discr: Operand::Copy(Place::local(flag)),
                                    targets: vec![(1, drop_bb)],
                                    otherwise: cont_bb,
                                },
                                span,
                            );
                            self.switch_to(drop_bb);
                            self.push_stmt(StatementKind::Drop(Place::local(local)), span);
                            self.terminate(TerminatorKind::Goto { target: cont_bb }, span);
                            self.switch_to(cont_bb);
                            self.init_state[local.0 as usize] = LocalInit::Uninit;
                        }
                    }
                    LocalInit::Uninit => {}
                }
            }
            let arg_count = self.mono.program.functions[self.fn_id.0 as usize].arg_count;
            if !consumed_here && (local.0 as usize) > arg_count {
                self.push_stmt(StatementKind::StorageDead(local), span);
            }
        }
        if !self.terminated {
            for place in frame.drops.iter().rev() {
                self.push_stmt(StatementKind::Drop(place.clone()), span);
            }
            for &root in &frame.consumed_roots {
                self.mark_moved(root, span);
                let arg_count = self.mono.program.functions[self.fn_id.0 as usize].arg_count;
                if frame.locals.contains(&root) && (root.0 as usize) > arg_count {
                    self.push_stmt(StatementKind::StorageDead(root), span);
                }
            }
        }
    }

    fn lower_fn_body(&mut self, hfn: &HirFn) {
        self.push_scope();
        for (i, p) in hfn.params.iter().enumerate() {
            let pid = LocalId((i + 1) as u32);
            self.hir_to_mir.insert(p.local, Place::local(pid));
            if self.locals[pid.0 as usize].ownership.needs_drop && p.mode == ParamMode::Take {
                // `take` parameters are owned by the callee and dropped on exit.
                let flag = self.alloc_temp(self.mono.bool_ty, p.span);
                self.prologue.push(Statement {
                    kind: StatementKind::Assign(
                        Place::local(flag),
                        Rvalue::Use(Operand::Constant(MirConst {
                            ty: self.mono.bool_ty,
                            value: MirConstVal::Bool(true),
                        })),
                    ),
                    span: p.span,
                });
                self.drop_flags.insert(pid, flag);
                if let Some(scope) = self.scopes.last_mut() {
                    scope.locals.push(pid);
                }
            }
            if let Some(pat) = &p.pattern {
                let pty = self.locals[pid.0 as usize].ty;
                self.bind_irrefutable_pattern(pat, Place::local(pid), pty);
            }
        }
        let ret_ty = self.locals[0].ty;
        let (val, val_ty) = self.lower_expr(&hfn.body, Some(ret_ty));
        if !self.terminated {
            if self.mono.program.types.is_unit(ret_ty) {
                self.emit_assign_local(
                    LocalId(0),
                    Rvalue::Use(Operand::Constant(MirConst {
                        ty: self.mono.unit_ty,
                        value: MirConstVal::Unit,
                    })),
                    hfn.span,
                );
            } else {
                let coerced = self.coerce_operand(val, val_ty, ret_ty, hfn.body.span);
                self.emit_assign_local(LocalId(0), Rvalue::Use(coerced), hfn.body.span);
            }
            self.pop_scope(hfn.span);
            self.terminate(TerminatorKind::Return, hfn.span);
        } else {
            self.scopes.pop();
        }
    }

    fn lower_closure_body(
        &mut self,
        closure_id: ClosureId,
        params: &[HirParam],
        captures: &[(HirCapture, MirTyId)],
        body: &HirExpr,
    ) {
        let dispatch_site_closure = self.mono.dispatch_site_closures.contains(&closure_id);
        self.push_scope();
        let has_env = !captures.is_empty();
        if has_env {
            let env_param = LocalId(1);
            for (i, (cap, cty)) in captures.iter().enumerate() {
                let field_place = Place::local(env_param)
                    .project(Projection::Deref)
                    .project(Projection::Field(i, *cty));
                self.hir_to_mir.insert(cap.local, field_place);
            }
        }
        let param_offset = if has_env { 2 } else { 1 };
        for (i, p) in params.iter().enumerate() {
            let pid = LocalId((param_offset + i) as u32);
            self.hir_to_mir.insert(p.local, Place::local(pid));
            if dispatch_site_closure && i == 0 {
                // Registered dispatch-site callbacks are unary: HIR closure
                // parameters default to Borrow, but the adapter transfers its
                // event by value. Record that MIR-local ownership only for the
                // event parameter; ordinary closures and any non-event
                // parameter remain borrowed. Drop flags suppress cleanup after
                // an onward move.
                self.locals[pid.0 as usize].mode = Some(ParamMode::Take);
                if self.locals[pid.0 as usize].ownership.needs_drop {
                    let flag = self.alloc_temp(self.mono.bool_ty, p.span);
                    self.prologue.push(Statement {
                        kind: StatementKind::Assign(
                            Place::local(flag),
                            Rvalue::Use(Operand::Constant(MirConst {
                                ty: self.mono.bool_ty,
                                value: MirConstVal::Bool(true),
                            })),
                        ),
                        span: p.span,
                    });
                    self.drop_flags.insert(pid, flag);
                    if let Some(scope) = self.scopes.last_mut() {
                        scope.locals.push(pid);
                    }
                }
            }
            if let Some(pat) = &p.pattern {
                let pty = self.locals[pid.0 as usize].ty;
                self.bind_irrefutable_pattern(pat, Place::local(pid), pty);
            }
        }
        let ret_ty = self.locals[0].ty;
        let (val, val_ty) = self.lower_expr(body, Some(ret_ty));
        if !self.terminated {
            let coerced = self.coerce_operand(val, val_ty, ret_ty, body.span);
            self.emit_assign_local(LocalId(0), Rvalue::Use(coerced), body.span);
            self.pop_scope(body.span);
            self.terminate(TerminatorKind::Return, body.span);
        } else {
            self.scopes.pop();
        }
    }

    /// Lowers an `async move { … }` (or non-move) block reached in a PD-34
    /// lowering-vehicle position: builds an unparametrized `is_async` expr
    /// function for the block and returns a direct call to it — the call's
    /// destination is the `Future<output>` value. Capture operands are read
    /// from the current function's places exactly as closure construction
    /// reads them; owned (move) captures are moved into the new frame.
    fn lower_async_block_expr(
        &mut self,
        body: &HirBlock,
        captures: &[HirCapture],
        is_move: bool,
        future_ty: MirTyId,
        _future_hir_ty: HirTyId,
        span: Span,
    ) -> (Operand, MirTyId) {
        let output_ty = match self.mono.program.types.get(future_ty).clone() {
            MirTy::Future(t) => t,
            _ => {
                // A mismatched HIR type should be impossible after sema;
                // keep the gate rather than frame the wrong shape.
                let out = self.emit_rt_call(
                    RuntimeOp::UnsupportedProfile {
                        feature: "nxr-async".into(),
                        symbol: "async block".into(),
                    },
                    Vec::new(),
                    future_ty,
                    span,
                );
                return (out, future_ty);
            }
        };
        // Capture passing: `async move` (or a `move` capture) takes the
        // capture by value; a borrowing capture passes a reference — the
        // same rule the closure-env construction applies.
        let mut cap_ops: Vec<Operand> = Vec::with_capacity(captures.len());
        let mut cap_infos: Vec<(HirCapture, MirTyId)> = Vec::with_capacity(captures.len());
        for cap in captures {
            if let Some(place) = self.hir_to_mir.get(&cap.local).cloned() {
                let outer_ty = self.compute_place_ty(&place);
                if is_move
                    || cap.by_move
                    || (self.mono.program.types.is_copy(outer_ty) && !cap.mutable)
                {
                    cap_ops.push(self.read_place(place, outer_ty, span));
                    cap_infos.push((cap.clone(), outer_ty));
                } else {
                    let ref_ty = self.mono.intern_ref(outer_ty, cap.mutable);
                    let rtmp = self.alloc_temp(ref_ty, span);
                    self.emit_assign_local(
                        rtmp,
                        Rvalue::Ref {
                            mutable: cap.mutable,
                            place: place.clone(),
                        },
                        span,
                    );
                    cap_ops.push(self.read_place(Place::local(rtmp), ref_ty, span));
                    cap_infos.push((cap.clone(), ref_ty));
                }
            } else {
                // A capture that is not a place in the current function
                // cannot be forwarded; keep the conservative gate.
                let out = self.emit_rt_call(
                    RuntimeOp::UnsupportedProfile {
                        feature: "nxr-async".into(),
                        symbol: "async block".into(),
                    },
                    Vec::new(),
                    future_ty,
                    span,
                );
                return (out, future_ty);
            }
        }

        let call_fn = MirFnId(self.mono.program.functions.len() as u32);
        let mangled = self
            .mono
            .alloc_mangled(format!("nx_async_block_{}", call_fn.0));
        let mut fn_locals = Vec::new();
        fn_locals.push(
            self.mono
                .make_local(LocalId(0), output_ty, None, true, None, true, span),
        );
        for (i, (cap, pty)) in cap_infos.iter().enumerate() {
            let pty = *pty;
            let _ = cap;
            let name = self
                .hir_locals
                .get(cap.local.0 as usize)
                .map(|l| l.name.clone());
            fn_locals.push(self.mono.make_local(
                LocalId((i + 1) as u32),
                pty,
                name,
                true,
                Some(ParamMode::Take),
                false,
                span,
            ));
        }
        self.mono.program.functions.push(MirFn {
            id: call_fn,
            source_name: format!("async-block#{}", call_fn.0),
            module_path: Vec::new(),
            mangled_name: mangled,
            linkage: Linkage::Internal,
            is_entry: false,
            is_async: true,
            async_frame: None,
            arg_count: cap_infos.len(),
            locals: fn_locals,
            blocks: Vec::new(),
            span,
        });
        self.mono.pending.push_back(PendingFn::AsyncBlock {
            id: call_fn,
            output_ty,
            captures: cap_infos,
            body: body.clone(),
            substs: self.substs.clone(),
            outer_fn_symbol: self.hir_fn_symbol,
            depth: self.depth + 1,
        });

        // The result travels as a `Future(output_ty)` value produced by a
        // direct call; `emit_direct_operands_call` is the operand-based
        // sibling of `emit_direct_call` (HIR args are already lowered).
        self.emit_direct_operands_call(call_fn, cap_ops, future_ty, span)
    }

    /// Direct call with already-lowered operands (async-block frames are
    /// produced from capture places read in the current function).
    fn emit_direct_operands_call(
        &mut self,
        fid: MirFnId,
        args: Vec<Operand>,
        ret_ty: MirTyId,
        span: Span,
    ) -> (Operand, MirTyId) {
        // `ret_ty` is already the full `Future(output)` type produced by
        // calling this frame constructor; no additional wrapping.
        let call_ret_ty = ret_ty;
        let diverges = self.mono.program.types.is_never(call_ret_ty);
        let dest = self.alloc_temp(call_ret_ty, span);
        let next = (!diverges).then(|| self.new_block());
        self.terminate(
            TerminatorKind::Call {
                func: Callee::Direct(fid),
                args,
                destination: Place::local(dest),
                target: next,
            },
            span,
        );
        if let Some(nb) = next {
            self.switch_to(nb);
            self.mark_init(dest, span);
            (
                self.read_place(Place::local(dest), call_ret_ty, span),
                call_ret_ty,
            )
        } else {
            (
                Operand::Constant(MirConst {
                    ty: self.mono.never_ty,
                    value: MirConstVal::Unit,
                }),
                self.mono.never_ty,
            )
        }
    }

    /// Body lowering for the async-block expr function produced by
    /// [`Self::lower_async_block_expr`]: capture parameters are the block's
    /// captured places, the block lowers to the function body, and the
    /// suspended child machinery is built by `FnBuilder::finish` exactly as
    /// for named async fns.
    fn lower_async_block_body(
        &mut self,
        output_ty: MirTyId,
        captures: &[(HirCapture, MirTyId)],
        body: &HirBlock,
    ) {
        self.push_scope();
        for (i, (cap, _)) in captures.iter().enumerate() {
            let pid = LocalId((i + 1) as u32);
            self.hir_to_mir.insert(cap.local, Place::local(pid));
        }
        let ret_ty = self.locals[0].ty;
        let _ = output_ty;
        let (val, val_ty) = self.lower_block(body, Some(ret_ty));
        if !self.terminated {
            if self.mono.program.types.is_unit(ret_ty) {
                self.emit_assign_local(
                    LocalId(0),
                    Rvalue::Use(Operand::Constant(MirConst {
                        ty: self.mono.unit_ty,
                        value: MirConstVal::Unit,
                    })),
                    body.span,
                );
            } else {
                let coerced = self.coerce_operand(val, val_ty, ret_ty, body.span);
                self.emit_assign_local(LocalId(0), Rvalue::Use(coerced), body.span);
            }
            self.pop_scope(body.span);
            self.terminate(TerminatorKind::Return, body.span);
        } else {
            self.scopes.pop();
        }
    }

    fn mono_ty(&mut self, ty: HirTyId, span: Span) -> MirTyId {
        self.mono.mono_ty(ty, &self.substs, span, self.depth)
    }

    fn unit_op(&self) -> (Operand, MirTyId) {
        (
            Operand::Constant(MirConst {
                ty: self.mono.unit_ty,
                value: MirConstVal::Unit,
            }),
            self.mono.unit_ty,
        )
    }

    fn read_place(&mut self, place: Place, ty: MirTyId, span: Span) -> Operand {
        if self.mono.program.types.is_copy(ty) {
            Operand::Copy(place)
        } else {
            if place.is_local() {
                self.mark_moved(place.local, span);
            }
            Operand::Move(place)
        }
    }

    fn materialize_place(&mut self, op: Operand, ty: MirTyId, span: Span) -> Place {
        match op {
            Operand::Copy(p) if self.mono.program.types.is_copy(ty) => p,
            other => {
                let tmp = self.alloc_scoped_temp(ty, span);
                self.emit_assign_local(tmp, Rvalue::Use(other), span);
                Place::local(tmp)
            }
        }
    }

    fn compute_place_ty(&self, place: &Place) -> MirTyId {
        let probe = MirFn {
            id: self.fn_id,
            source_name: String::new(),
            module_path: Vec::new(),
            mangled_name: String::new(),
            linkage: Linkage::Internal,
            is_entry: false,
            is_async: false,
            async_frame: None,
            arg_count: 0,
            locals: self.locals.clone(),
            blocks: Vec::new(),
            span: Span::default(),
        };
        place_ty(&self.mono.program.types, &probe, place).unwrap_or(self.mono.error_ty)
    }

    /// Lowers a place expression without moving it (so `&mut x` and `x = v`
    /// operate on the actual variable rather than a temporary copy).
    fn lower_place(&mut self, expr: &HirExpr) -> Option<(Place, MirTyId)> {
        match &expr.kind {
            HirExprKind::Local(hid) => {
                let place = self.hir_to_mir.get(hid)?.clone();
                let ty = self.compute_place_ty(&place);
                Some((place, ty))
            }
            HirExprKind::Field { target, index, .. } => {
                let (mut base, mut base_ty) = self.lower_place_or_temp(target);
                while matches!(
                    self.mono.program.types.get(base_ty),
                    MirTy::Ref(_)
                        | MirTy::MutRef(_)
                        | MirTy::Box(_)
                        | MirTy::Shared(_)
                        | MirTy::LockGuard(_)
                ) {
                    base.projections.push(Projection::Deref);
                    base_ty = self.compute_place_ty(&base);
                }
                let fty = match self.mono.program.types.get(base_ty).clone() {
                    MirTy::Tuple(es) => es.get(*index).copied().unwrap_or(self.mono.error_ty),
                    MirTy::Adt(id) => self
                        .mono
                        .program
                        .types
                        .adt(id)
                        .fields
                        .get(*index)
                        .map(|f| f.ty)
                        .unwrap_or(self.mono.error_ty),
                    _ => self.mono.error_ty,
                };
                base.projections.push(Projection::Field(*index, fty));
                Some((base, fty))
            }
            HirExprKind::Index { target, index } => {
                let (mut base, mut base_ty) = self.lower_place_or_temp(target);
                while matches!(
                    self.mono.program.types.get(base_ty),
                    MirTy::Ref(_)
                        | MirTy::MutRef(_)
                        | MirTy::Box(_)
                        | MirTy::Shared(_)
                        | MirTy::LockGuard(_)
                ) {
                    base.projections.push(Projection::Deref);
                    base_ty = self.compute_place_ty(&base);
                }
                let (idx_op, idx_ty) = self.lower_expr(index, Some(self.mono.usize_ty));
                let idx_coerced =
                    self.coerce_operand(idx_op, idx_ty, self.mono.usize_ty, index.span);
                let idx_local = self.alloc_temp(self.mono.usize_ty, index.span);
                self.emit_assign_local(idx_local, Rvalue::Use(idx_coerced), index.span);

                // Emit runtime bounds check `idx < len`.
                let len_local = self.alloc_temp(self.mono.usize_ty, expr.span);
                self.emit_assign_local(len_local, Rvalue::Len(base.clone()), expr.span);
                let cond_local = self.alloc_temp(self.mono.bool_ty, expr.span);
                self.emit_assign_local(
                    cond_local,
                    Rvalue::BinaryOp(
                        MirBinaryOp::Lt,
                        Operand::Copy(Place::local(idx_local)),
                        Operand::Copy(Place::local(len_local)),
                    ),
                    expr.span,
                );
                let ok_bb = self.new_block();
                self.terminate(
                    TerminatorKind::Assert {
                        cond: Operand::Copy(Place::local(cond_local)),
                        expected: true,
                        msg: AssertMessage::BoundsCheck,
                        target: ok_bb,
                    },
                    expr.span,
                );
                self.switch_to(ok_bb);

                let elem_ty = match self.mono.program.types.get(base_ty).clone() {
                    MirTy::Array(e, _) | MirTy::Slice(e) | MirTy::MutSlice(e) | MirTy::Vec(e) => e,
                    _ => self.mono.error_ty,
                };
                base.projections.push(Projection::Index(idx_local));
                Some((base, elem_ty))
            }
            HirExprKind::Unary {
                op: HirUnaryOp::Deref,
                expr: inner,
            } => {
                let (mut base, base_ty) = self.lower_place_or_temp(inner);
                let inner_ty = match self.mono.program.types.get(base_ty).clone() {
                    MirTy::Ref(i)
                    | MirTy::MutRef(i)
                    | MirTy::RawPtr { inner: i, .. }
                    | MirTy::Box(i)
                    | MirTy::Shared(i)
                    | MirTy::LockGuard(i) => i,
                    _ => self.mono.error_ty,
                };
                base.projections.push(Projection::Deref);
                Some((base, inner_ty))
            }
            _ => None,
        }
    }

    fn lower_place_or_temp(&mut self, expr: &HirExpr) -> (Place, MirTyId) {
        if let Some(p) = self.lower_place(expr) {
            p
        } else {
            let (op, ty) = self.lower_expr(expr, None);
            let tmp = self.alloc_scoped_temp(ty, expr.span);
            self.emit_assign_local(tmp, Rvalue::Use(op), expr.span);
            (Place::local(tmp), ty)
        }
    }

    /// P1.2 supports old-value cleanup for a whole safe mutable-reference
    /// pointee or a static Field path through plain struct/tuple containers.
    /// Index, enum, raw/shared/owning-pointer, and nested dereference paths stay
    /// fail-closed in the MIR verifier.
    fn supported_reassignment_target(&self, place: &Place, target_ty: MirTyId) -> bool {
        let Some(root) = self.locals.get(place.local.0 as usize) else {
            return false;
        };
        let types = &self.mono.program.types;
        let mut current = root.ty;
        let mut field_start = 0;
        if matches!(place.projections.first(), Some(Projection::Deref)) {
            let Some(MirTy::MutRef(inner)) = types.try_get(current) else {
                return false;
            };
            current = *inner;
            field_start = 1;
            if place.projections.len() == field_start {
                return current == target_ty;
            }
        } else if place.projections.is_empty() {
            return false;
        }

        for projection in &place.projections[field_start..] {
            let Projection::Field(index, declared_ty) = projection else {
                return false;
            };
            let field_ty = match types.try_get(current) {
                Some(MirTy::Tuple(fields)) => fields.get(*index).copied(),
                Some(MirTy::Adt(adt_id)) => types.try_adt(*adt_id).and_then(|adt| {
                    (adt.kind == AdtKind::Struct && adt.drop_fn.is_none())
                        .then(|| adt.fields.get(*index).map(|field| field.ty))
                        .flatten()
                }),
                _ => None,
            };
            if field_ty != Some(*declared_ty) {
                return false;
            }
            current = *declared_ty;
        }
        current == target_ty
    }

    /// Lowers `expr` specifically to satisfy an expected reference/slice argument
    /// without moving or copying the underlying place.
    fn lower_arg_for_param(&mut self, expr: &HirExpr, expected: MirTyId) -> Operand {
        let exp_form = self.mono.program.types.get(expected).clone();
        match exp_form {
            MirTy::Ref(inner) => {
                if let Some((place, pty)) = self.lower_place(expr) {
                    if pty == expected {
                        return Operand::Copy(place);
                    }
                    if pty == inner {
                        let tmp = self.alloc_temp(expected, expr.span);
                        self.emit_assign_local(
                            tmp,
                            Rvalue::Ref {
                                mutable: false,
                                place,
                            },
                            expr.span,
                        );
                        return Operand::Copy(Place::local(tmp));
                    }
                    if self.mono.program.types.get(pty) == &MirTy::MutRef(inner) {
                        let tmp = self.alloc_temp(expected, expr.span);
                        self.emit_assign_local(
                            tmp,
                            Rvalue::Cast {
                                kind: CastKind::Reborrow,
                                operand: Operand::Move(place),
                                ty: expected,
                            },
                            expr.span,
                        );
                        return Operand::Copy(Place::local(tmp));
                    }
                    // Auto-deref through `Box<T>` / `Shared<T>` / `LockGuard<T>` / nested ref.
                    let mut p = place;
                    let mut cur = pty;
                    for _ in 0..8 {
                        match self.mono.program.types.get(cur).clone() {
                            MirTy::Ref(x) if x == inner => {
                                return Operand::Copy(p);
                            }
                            MirTy::MutRef(x) if x == inner => {
                                let mut dp = p;
                                dp.projections.push(Projection::Deref);
                                let tmp = self.alloc_temp(expected, expr.span);
                                self.emit_assign_local(
                                    tmp,
                                    Rvalue::Ref {
                                        mutable: false,
                                        place: dp,
                                    },
                                    expr.span,
                                );
                                return Operand::Copy(Place::local(tmp));
                            }
                            MirTy::Box(x)
                            | MirTy::Shared(x)
                            | MirTy::LockGuard(x)
                            | MirTy::Ref(x)
                            | MirTy::MutRef(x) => {
                                p.projections.push(Projection::Deref);
                                cur = x;
                                if cur == inner {
                                    let tmp = self.alloc_temp(expected, expr.span);
                                    self.emit_assign_local(
                                        tmp,
                                        Rvalue::Ref {
                                            mutable: false,
                                            place: p,
                                        },
                                        expr.span,
                                    );
                                    return Operand::Copy(Place::local(tmp));
                                }
                            }
                            _ => break,
                        }
                    }
                }
            }
            MirTy::MutRef(inner) => {
                if let Some((mut place, mut pty)) = self.lower_place(expr) {
                    if pty == expected {
                        // Reborrow through `(*place)` so `place` isn't consumed.
                        place.projections.push(Projection::Deref);
                        let tmp = self.alloc_temp(expected, expr.span);
                        self.emit_assign_local(
                            tmp,
                            Rvalue::Ref {
                                mutable: true,
                                place,
                            },
                            expr.span,
                        );
                        return Operand::Move(Place::local(tmp));
                    }
                    if pty == inner {
                        let tmp = self.alloc_temp(expected, expr.span);
                        self.emit_assign_local(
                            tmp,
                            Rvalue::Ref {
                                mutable: true,
                                place,
                            },
                            expr.span,
                        );
                        return Operand::Move(Place::local(tmp));
                    }
                    for _ in 0..8 {
                        match self.mono.program.types.get(pty).clone() {
                            MirTy::MutRef(x) | MirTy::Box(x) | MirTy::LockGuard(x) => {
                                place.projections.push(Projection::Deref);
                                pty = x;
                                if pty == inner {
                                    let tmp = self.alloc_temp(expected, expr.span);
                                    self.emit_assign_local(
                                        tmp,
                                        Rvalue::Ref {
                                            mutable: true,
                                            place,
                                        },
                                        expr.span,
                                    );
                                    return Operand::Move(Place::local(tmp));
                                }
                            }
                            _ => break,
                        }
                    }
                }
            }
            MirTy::Str => {
                // Borrow `String` as `str` via `StringAsStr` without moving.
                if let Some((place, pty)) = self.lower_place(expr) {
                    let is_str_owner = matches!(self.mono.program.types.get(pty), MirTy::String)
                        || matches!(
                            self.mono.program.types.get(pty),
                            MirTy::Ref(i) | MirTy::MutRef(i) if self.mono.program.types.get(*i) == &MirTy::String
                        );
                    if is_str_owner {
                        let s_ty = self.mono.program.types.intern(MirTy::String);
                        let ref_s = self.mono.intern_ref(s_ty, false);
                        let arg_ref = self.borrow_place(place, pty, false, ref_s, expr.span);
                        return self.emit_rt_call(
                            RuntimeOp::StringAsStr,
                            vec![arg_ref],
                            self.mono.str_ty,
                            expr.span,
                        );
                    }
                }
            }
            MirTy::Slice(elem) => {
                if let Some((place, pty)) = self.lower_place(expr)
                    && let Some(op) =
                        self.try_array_or_slice_coerce(place, pty, elem, false, expected, expr.span)
                {
                    return op;
                }
            }
            MirTy::MutSlice(elem) => {
                if let Some((place, pty)) = self.lower_place(expr)
                    && let Some(op) =
                        self.try_array_or_slice_coerce(place, pty, elem, true, expected, expr.span)
                {
                    return op;
                }
            }
            _ => {}
        }
        let (op, actual) = self.lower_expr(expr, Some(expected));
        self.coerce_operand(op, actual, expected, expr.span)
    }

    fn try_array_or_slice_coerce(
        &mut self,
        place: Place,
        pty: MirTyId,
        elem: MirTyId,
        mutable: bool,
        expected: MirTyId,
        span: Span,
    ) -> Option<Operand> {
        match self.mono.program.types.get(pty).clone() {
            MirTy::Array(e, _) if e == elem => {
                let ref_ty = self.mono.intern_ref(pty, mutable);
                let r = self.alloc_temp(ref_ty, span);
                self.emit_assign_local(r, Rvalue::Ref { mutable, place }, span);
                let tmp = self.alloc_temp(expected, span);
                self.emit_assign_local(
                    tmp,
                    Rvalue::Cast {
                        kind: if mutable {
                            CastKind::ArrayToMutSlice
                        } else {
                            CastKind::ArrayToSlice
                        },
                        operand: if mutable {
                            Operand::Move(Place::local(r))
                        } else {
                            Operand::Copy(Place::local(r))
                        },
                        ty: expected,
                    },
                    span,
                );
                Some(if mutable {
                    Operand::Move(Place::local(tmp))
                } else {
                    Operand::Copy(Place::local(tmp))
                })
            }
            MirTy::Ref(arr) | MirTy::MutRef(arr) => {
                let mut dp = place;
                dp.projections.push(Projection::Deref);
                self.try_array_or_slice_coerce(dp, arr, elem, mutable, expected, span)
            }
            MirTy::MutSlice(e) if e == elem && !mutable => {
                let tmp = self.alloc_temp(expected, span);
                self.emit_assign_local(
                    tmp,
                    Rvalue::Cast {
                        kind: CastKind::MutSliceToSlice,
                        operand: Operand::Move(place),
                        ty: expected,
                    },
                    span,
                );
                Some(Operand::Copy(Place::local(tmp)))
            }
            MirTy::Slice(e) if e == elem && !mutable => Some(Operand::Copy(place)),
            MirTy::MutSlice(e) if e == elem && mutable => Some(Operand::Move(place)),
            _ => None,
        }
    }

    fn borrow_place(
        &mut self,
        mut place: Place,
        mut pty: MirTyId,
        mutable: bool,
        expected: MirTyId,
        span: Span,
    ) -> Operand {
        let target_inner = match self.mono.program.types.get(expected).clone() {
            MirTy::Ref(i) | MirTy::MutRef(i) => i,
            _ => expected,
        };
        while pty != target_inner
            && matches!(
                self.mono.program.types.get(pty),
                MirTy::Ref(_)
                    | MirTy::MutRef(_)
                    | MirTy::Box(_)
                    | MirTy::Shared(_)
                    | MirTy::LockGuard(_)
            )
        {
            place.projections.push(Projection::Deref);
            pty = self.compute_place_ty(&place);
        }
        let tmp = self.alloc_temp(expected, span);
        self.emit_assign_local(tmp, Rvalue::Ref { mutable, place }, span);
        if mutable {
            Operand::Move(Place::local(tmp))
        } else {
            Operand::Copy(Place::local(tmp))
        }
    }

    fn emit_rt_call(
        &mut self,
        op: RuntimeOp,
        args: Vec<Operand>,
        ret_ty: MirTyId,
        span: Span,
    ) -> Operand {
        let dest = self.alloc_temp(ret_ty, span);
        let next = self.new_block();
        self.terminate(
            TerminatorKind::Call {
                func: Callee::Runtime(op),
                args,
                destination: Place::local(dest),
                target: Some(next),
            },
            span,
        );
        self.switch_to(next);
        self.mark_init(dest, span);
        self.read_place(Place::local(dest), ret_ty, span)
    }

    fn coerce_operand(
        &mut self,
        op: Operand,
        actual: MirTyId,
        expected: MirTyId,
        span: Span,
    ) -> Operand {
        if self.terminated || actual == expected || self.mono.program.types.is_never(actual) {
            return op;
        }
        // Coerce integer/float constants directly when type differs from default.
        if let Operand::Constant(mut c) = op.clone() {
            if self.mono.program.types.is_int(expected)
                && matches!(c.value, MirConstVal::Int(_) | MirConstVal::Uint(_))
            {
                c.ty = expected;
                return Operand::Constant(c);
            }
            if self.mono.program.types.is_float(expected)
                && matches!(c.value, MirConstVal::Float(_))
            {
                c.ty = expected;
                return Operand::Constant(c);
            }
        }
        let act_form = self.mono.program.types.get(actual).clone();
        let exp_form = self.mono.program.types.get(expected).clone();

        // Ref(T) / MutRef(T) -> T (auto-deref).
        if let MirTy::Ref(inner)
        | MirTy::MutRef(inner)
        | MirTy::Box(inner)
        | MirTy::Shared(inner)
        | MirTy::LockGuard(inner) = act_form
            && (inner == expected || !matches!(exp_form, MirTy::Ref(_) | MirTy::MutRef(_)))
        {
            let mut place = self.materialize_place(op, actual, span);
            place.projections.push(Projection::Deref);
            let tmp = self.alloc_temp(inner, span);
            let read = self.read_place(place, inner, span);
            self.emit_assign_local(tmp, Rvalue::Use(read), span);
            let next_op = self.read_place(Place::local(tmp), inner, span);
            return self.coerce_operand(next_op, inner, expected, span);
        }

        // T -> Ref(T) / MutRef(T) (materialize into temp, take ref).
        if let MirTy::Ref(inner) = exp_form {
            if let MirTy::MutRef(a_inner) = act_form
                && a_inner == inner
            {
                let tmp = self.alloc_temp(expected, span);
                self.emit_assign_local(
                    tmp,
                    Rvalue::Cast {
                        kind: CastKind::Reborrow,
                        operand: op,
                        ty: expected,
                    },
                    span,
                );
                return Operand::Copy(Place::local(tmp));
            }
            let inner_op = self.coerce_operand(op, actual, inner, span);
            let tmp_val = self.alloc_scoped_temp(inner, span);
            self.emit_assign_local(tmp_val, Rvalue::Use(inner_op), span);
            let tmp_ref = self.alloc_temp(expected, span);
            self.emit_assign_local(
                tmp_ref,
                Rvalue::Ref {
                    mutable: false,
                    place: Place::local(tmp_val),
                },
                span,
            );
            return Operand::Copy(Place::local(tmp_ref));
        }
        if let MirTy::MutRef(inner) = exp_form {
            let inner_op = self.coerce_operand(op, actual, inner, span);
            let tmp_val = self.alloc_scoped_temp(inner, span);
            self.emit_assign_local(tmp_val, Rvalue::Use(inner_op), span);
            let tmp_ref = self.alloc_temp(expected, span);
            self.emit_assign_local(
                tmp_ref,
                Rvalue::Ref {
                    mutable: true,
                    place: Place::local(tmp_val),
                },
                span,
            );
            return Operand::Move(Place::local(tmp_ref));
        }

        // String -> str.
        if exp_form == MirTy::Str && act_form == MirTy::String {
            let tmp_s = self.alloc_scoped_temp(actual, span);
            self.emit_assign_local(tmp_s, Rvalue::Use(op), span);
            let ref_s = self.mono.intern_ref(actual, false);
            let tmp_r = self.alloc_temp(ref_s, span);
            self.emit_assign_local(
                tmp_r,
                Rvalue::Ref {
                    mutable: false,
                    place: Place::local(tmp_s),
                },
                span,
            );
            let res = self.emit_rt_call(
                RuntimeOp::StringAsStr,
                vec![Operand::Copy(Place::local(tmp_r))],
                self.mono.str_ty,
                span,
            );
            return res;
        }

        // Closure / FnPtr -> FnPtr.
        if let MirTy::FnPtr { ref params, ret } = exp_form {
            match act_form {
                MirTy::Closure(cid) => {
                    let call_fn = self.mono.program.types.closure(cid).call_fn;
                    let wrapped = self.mono.wrap_fn_for_ptr(call_fn, params, ret, span);
                    return Operand::Constant(MirConst {
                        ty: expected,
                        value: MirConstVal::FnPtr(wrapped),
                    });
                }
                MirTy::FnPtr { .. } => {
                    if let Operand::Constant(MirConst {
                        value: MirConstVal::FnPtr(fid),
                        ..
                    }) = op
                    {
                        let wrapped = self.mono.wrap_fn_for_ptr(fid, params, ret, span);
                        return Operand::Constant(MirConst {
                            ty: expected,
                            value: MirConstVal::FnPtr(wrapped),
                        });
                    }
                }
                _ => {}
            }
        }

        // Array -> Slice / MutSlice.
        if let MirTy::Slice(elem) = exp_form {
            let place = self.materialize_place(op.clone(), actual, span);
            if let Some(res) =
                self.try_array_or_slice_coerce(place, actual, elem, false, expected, span)
            {
                return res;
            }
        }
        if let MirTy::MutSlice(elem) = exp_form {
            let place = self.materialize_place(op.clone(), actual, span);
            if let Some(res) =
                self.try_array_or_slice_coerce(place, actual, elem, true, expected, span)
            {
                return res;
            }
        }

        op
    }

    fn auto_deref_value(
        &mut self,
        mut op: Operand,
        mut ty: MirTyId,
        span: Span,
    ) -> (Operand, MirTyId) {
        while let MirTy::Ref(inner)
        | MirTy::MutRef(inner)
        | MirTy::Box(inner)
        | MirTy::Shared(inner)
        | MirTy::LockGuard(inner) = self.mono.program.types.get(ty).clone()
        {
            let mut place = self.materialize_place(op, ty, span);
            place.projections.push(Projection::Deref);
            let tmp = self.alloc_temp(inner, span);
            let read = self.read_place(place, inner, span);
            self.emit_assign_local(tmp, Rvalue::Use(read), span);
            op = self.read_place(Place::local(tmp), inner, span);
            ty = inner;
        }
        (op, ty)
    }

    fn lower_block(&mut self, block: &HirBlock, expected: Option<MirTyId>) -> (Operand, MirTyId) {
        self.push_scope();
        for stmt in &block.stmts {
            if self.terminated {
                break;
            }
            match &stmt.kind {
                HirStmtKind::Let { pattern, ty, init } => {
                    let declared_ty =
                        if matches!(self.mono.hir.types.get(*ty), HirTy::Closure { .. }) {
                            None
                        } else {
                            Some(self.mono_ty(*ty, stmt.span))
                        };
                    let (val, val_ty) = self.lower_expr(init, declared_ty);
                    if self.terminated {
                        break;
                    }
                    let eff_ty = declared_ty.unwrap_or(val_ty);
                    let coerced = self.coerce_operand(val, val_ty, eff_ty, init.span);
                    // Preserve `ClosureId` mapping when binding a closure directly.
                    let bound_closure = match self.mono.program.types.get(eff_ty) {
                        MirTy::Closure(cid) => Some(*cid),
                        _ => None,
                    };
                    if let HirPatternKind::Binding { local, mutable } = pattern.kind {
                        let name = self
                            .hir_locals
                            .get(local.0 as usize)
                            .map(|l| l.name.clone())
                            .unwrap_or_else(|| format!("v{}", local.0));
                        let ml = self.alloc_user_local(name, eff_ty, mutable, pattern.span);
                        self.hir_to_mir.insert(local, Place::local(ml));
                        if let Some(cid) = bound_closure {
                            self.closure_map.insert(ml, cid);
                        }
                        self.emit_assign_local(ml, Rvalue::Use(coerced), stmt.span);
                    } else if matches!(pattern.kind, HirPatternKind::Wildcard) {
                        let tmp = self.alloc_temp(eff_ty, stmt.span);
                        self.emit_assign_local(tmp, Rvalue::Use(coerced), stmt.span);
                        if self.mono.program.types.needs_drop(eff_ty) {
                            self.push_stmt(StatementKind::Drop(Place::local(tmp)), stmt.span);
                            self.mark_moved(tmp, stmt.span);
                        }
                    } else {
                        let tmp = self.alloc_temp(eff_ty, stmt.span);
                        self.emit_assign_local(tmp, Rvalue::Use(coerced), stmt.span);
                        self.bind_irrefutable_pattern(pattern, Place::local(tmp), eff_ty);
                    }
                }
                HirStmtKind::Defer(e) => {
                    if let Some(scope) = self.scopes.last_mut() {
                        scope.defers.push(e.clone());
                    }
                }
                HirStmtKind::Expr(e) => {
                    // Statement-level temporary scope so temporaries such as
                    // `Mutex::lock()` guards and rvalue `String`s drop at `;`.
                    self.push_scope();
                    let (op, ety) = self.lower_expr(e, None);
                    if !self.terminated && self.mono.program.types.needs_drop(ety) {
                        let tmp = self.alloc_temp(ety, e.span);
                        self.emit_assign_local(tmp, Rvalue::Use(op), e.span);
                        self.push_stmt(StatementKind::Drop(Place::local(tmp)), e.span);
                        self.mark_moved(tmp, e.span);
                    }
                    self.pop_scope(stmt.span);
                }
            }
        }
        let result = if self.terminated {
            (
                Operand::Constant(MirConst {
                    ty: self.mono.never_ty,
                    value: MirConstVal::Unit,
                }),
                self.mono.never_ty,
            )
        } else if let Some(tail) = &block.tail {
            let (op, ty) = self.lower_expr(tail, expected);
            if self.terminated {
                (op, ty)
            } else {
                // Save tail into a function-scoped temp BEFORE running scope
                // defers/drops so returning a local isn't invalidated by cleanup.
                let eff_ty = expected.unwrap_or(ty);
                let coerced = self.coerce_operand(op, ty, eff_ty, tail.span);
                let out = self.alloc_temp(eff_ty, tail.span);
                self.emit_assign_local(out, Rvalue::Use(coerced), tail.span);
                self.pop_scope(block.span);
                let read = self.read_place(Place::local(out), eff_ty, tail.span);
                return (read, eff_ty);
            }
        } else {
            self.unit_op()
        };
        self.pop_scope(block.span);
        result
    }

    fn bind_irrefutable_pattern(&mut self, pat: &HirPattern, src: Place, src_ty: MirTyId) {
        let mut mode = PatternBindMode::Normal;
        self.bind_irrefutable_pattern_mode(pat, src, src_ty, &mut mode);
    }

    fn bind_pattern_vars_for_guard(
        &mut self,
        pat: &HirPattern,
        src: Place,
        src_ty: MirTyId,
        copied: &mut BTreeSet<HirLocalId>,
    ) {
        let mut mode = PatternBindMode::Guard(copied);
        self.bind_irrefutable_pattern_mode(pat, src, src_ty, &mut mode);
    }

    fn bind_pattern_vars_except(
        &mut self,
        pat: &HirPattern,
        src: Place,
        src_ty: MirTyId,
        skipped: &BTreeSet<HirLocalId>,
    ) {
        let mut mode = PatternBindMode::Skip(skipped);
        self.bind_irrefutable_pattern_mode(pat, src, src_ty, &mut mode);
    }

    fn bind_irrefutable_pattern_mode(
        &mut self,
        pat: &HirPattern,
        src: Place,
        src_ty: MirTyId,
        mode: &mut PatternBindMode<'_>,
    ) {
        match &pat.kind {
            HirPatternKind::Wildcard => {}
            HirPatternKind::Binding { local, mutable } => {
                if matches!(&*mode, PatternBindMode::Skip(skipped) if skipped.contains(local)) {
                    return;
                }
                let name = self
                    .hir_locals
                    .get(local.0 as usize)
                    .map(|l| l.name.clone())
                    .unwrap_or_else(|| format!("v{}", local.0));
                let binding_ty = self.mono_ty(pat.ty, pat.span);
                let is_copy = self.mono.program.types.is_copy(src_ty);
                let pattern_borrow = match self.mono.program.types.get(binding_ty) {
                    MirTy::Ref(inner) if *inner == src_ty => Some(false),
                    MirTy::MutRef(inner) if *inner == src_ty => Some(true),
                    _ => None,
                };
                let guard_borrow = pattern_borrow.is_none()
                    && !is_copy
                    && matches!(&*mode, PatternBindMode::Guard(_));
                let borrow_mutable = pattern_borrow.or_else(|| guard_borrow.then_some(false));
                let local_ty = if guard_borrow {
                    self.mono.intern_ref(src_ty, false)
                } else {
                    binding_ty
                };
                let ml = self.alloc_user_local(name, local_ty, *mutable, pat.span);
                self.hir_to_mir.insert(*local, Place::local(ml));
                if let Some(mutable) = borrow_mutable {
                    self.emit_assign_local(
                        ml,
                        Rvalue::Ref {
                            mutable,
                            place: src,
                        },
                        pat.span,
                    );
                } else {
                    let op = self.read_place(src, src_ty, pat.span);
                    self.emit_assign_local(ml, Rvalue::Use(op), pat.span);
                }
                if is_copy && let PatternBindMode::Guard(copied) = mode {
                    copied.insert(*local);
                }
            }
            HirPatternKind::Tuple(subs) => {
                let mut base = src;
                let mut bty = src_ty;
                while matches!(
                    self.mono.program.types.get(bty),
                    MirTy::Ref(_) | MirTy::MutRef(_)
                ) {
                    base.projections.push(Projection::Deref);
                    bty = self.compute_place_ty(&base);
                }
                let elems = match self.mono.program.types.get(bty).clone() {
                    MirTy::Tuple(es) => es,
                    _ => return,
                };
                for (i, sub) in subs.iter().enumerate() {
                    if let Some(&ety) = elems.get(i) {
                        let fp = base.clone().project(Projection::Field(i, ety));
                        self.bind_irrefutable_pattern_mode(sub, fp, ety, mode);
                    }
                }
            }
            HirPatternKind::Struct { fields, .. } => {
                let mut base = src;
                let mut bty = src_ty;
                while matches!(
                    self.mono.program.types.get(bty),
                    MirTy::Ref(_) | MirTy::MutRef(_)
                ) {
                    base.projections.push(Projection::Deref);
                    bty = self.compute_place_ty(&base);
                }
                let adt_fields = match self.mono.program.types.get(bty).clone() {
                    MirTy::Adt(id) => self.mono.program.types.adt(id).fields.clone(),
                    _ => return,
                };
                for (idx, sub) in fields {
                    if let Some(af) = adt_fields.get(*idx) {
                        let fp = base.clone().project(Projection::Field(*idx, af.ty));
                        self.bind_irrefutable_pattern_mode(sub, fp, af.ty, mode);
                    }
                }
            }
            HirPatternKind::Variant {
                variant, payload, ..
            } => {
                let vfields = match self.mono.program.types.get(src_ty).clone() {
                    MirTy::Adt(id) => self
                        .mono
                        .program
                        .types
                        .adt(id)
                        .variants
                        .get(*variant)
                        .map(|v| v.fields.clone())
                        .unwrap_or_default(),
                    _ => return,
                };
                for (i, sub) in payload.iter().enumerate() {
                    if let Some(&vty) = vfields.get(i) {
                        let fp = src.clone().project(Projection::VariantField {
                            variant: *variant,
                            field: i,
                            ty: vty,
                        });
                        self.bind_irrefutable_pattern_mode(sub, fp, vty, mode);
                    }
                }
            }
            HirPatternKind::Or(alts) => {
                if let Some(first) = alts.first() {
                    self.bind_irrefutable_pattern_mode(first, src, src_ty, mode);
                }
            }
            HirPatternKind::Literal(_) => {}
        }
    }

    fn lower_expr(&mut self, expr: &HirExpr, expected: Option<MirTyId>) -> (Operand, MirTyId) {
        if self.terminated {
            return (
                Operand::Constant(MirConst {
                    ty: self.mono.never_ty,
                    value: MirConstVal::Unit,
                }),
                self.mono.never_ty,
            );
        }
        let span = expr.span;
        match &expr.kind {
            HirExprKind::Error => {
                self.mono
                    .emit_error(span, "cannot lower HIR error expression");
                self.unit_op()
            }
            HirExprKind::Const(val) => {
                let mty = self.mono_ty(expr.ty, span);
                let cval = match val {
                    HirConstVal::Unit => MirConstVal::Unit,
                    HirConstVal::Bool(b) => MirConstVal::Bool(*b),
                    HirConstVal::Int(i) => MirConstVal::Int(*i),
                    HirConstVal::Uint(u) => MirConstVal::Uint(*u),
                    HirConstVal::Float(v) => MirConstVal::Float(*v),
                    HirConstVal::Char(c) => MirConstVal::Char(*c),
                    HirConstVal::Str(s) => MirConstVal::Str(s.clone()),
                    HirConstVal::Bytes(b) => MirConstVal::Bytes(b.clone()),
                };
                (
                    Operand::Constant(MirConst {
                        ty: mty,
                        value: cval,
                    }),
                    mty,
                )
            }
            HirExprKind::Local(hid) => {
                let Some(place) = self.hir_to_mir.get(hid).cloned() else {
                    self.mono
                        .emit_error(span, format!("unknown HIR local _{}", hid.0));
                    return self.unit_op();
                };
                let pty = self.compute_place_ty(&place);
                let op = self.read_place(place, pty, span);
                (op, pty)
            }
            HirExprKind::FnItem { symbol } => {
                let empty = BTreeMap::new();
                let fid = self.mono.mono_fn(*symbol, &empty, self.depth, span);
                let mty = self.mono_ty(expr.ty, span);
                let fn_ptr_ty = if matches!(self.mono.program.types.get(mty), MirTy::FnPtr { .. }) {
                    mty
                } else {
                    let f = &self.mono.program.functions[fid.0 as usize];
                    let ps = (0..f.arg_count).map(|i| f.locals[1 + i].ty).collect();
                    let rt = f.locals[0].ty;
                    self.mono.program.types.intern(MirTy::FnPtr {
                        params: ps,
                        ret: rt,
                    })
                };
                (
                    Operand::Constant(MirConst {
                        ty: fn_ptr_ty,
                        value: MirConstVal::FnPtr(fid),
                    }),
                    fn_ptr_ty,
                )
            }
            HirExprKind::Tuple(elems) => {
                let mut ops = Vec::with_capacity(elems.len());
                let mut tys = Vec::with_capacity(elems.len());
                for e in elems {
                    let (op, t) = self.lower_expr(e, None);
                    ops.push(op);
                    tys.push(t);
                }
                let tty = self.mono.program.types.intern(MirTy::Tuple(tys));
                let tmp = self.alloc_temp(tty, span);
                self.emit_assign_local(tmp, Rvalue::Aggregate(AggregateKind::Tuple, ops), span);
                (self.read_place(Place::local(tmp), tty, span), tty)
            }
            HirExprKind::Array(elems) => {
                let mty = self.mono_ty(expr.ty, span);
                let elem_ty = match self.mono.program.types.get(mty).clone() {
                    MirTy::Array(et, _) => et,
                    _ => self.mono.error_ty,
                };
                let mut ops = Vec::with_capacity(elems.len());
                for e in elems {
                    let (op, t) = self.lower_expr(e, Some(elem_ty));
                    ops.push(self.coerce_operand(op, t, elem_ty, e.span));
                }
                let aty = self
                    .mono
                    .program
                    .types
                    .intern(MirTy::Array(elem_ty, elems.len() as u64));
                let tmp = self.alloc_temp(aty, span);
                self.emit_assign_local(
                    tmp,
                    Rvalue::Aggregate(AggregateKind::Array(elem_ty), ops),
                    span,
                );
                (self.read_place(Place::local(tmp), aty, span), aty)
            }
            HirExprKind::Struct {
                def,
                type_args,
                fields,
            } => {
                let margs = type_args.iter().map(|&a| self.mono_ty(a, span)).collect();
                let adt_id = self.mono.mono_adt(*def, margs, self.depth);
                let adt_fields = self.mono.program.types.adt(adt_id).fields.clone();
                let mut slots: Vec<Option<Operand>> = vec![None; adt_fields.len()];
                // Evaluate in source order (LANGUAGE_SPEC §3), then pack in declaration order.
                for (fidx, fexpr) in fields {
                    let fty = adt_fields
                        .get(*fidx)
                        .map(|f| f.ty)
                        .unwrap_or(self.mono.error_ty);
                    let (op, t) = self.lower_expr(fexpr, Some(fty));
                    let coerced = self.coerce_operand(op, t, fty, fexpr.span);
                    if *fidx < slots.len() {
                        slots[*fidx] = Some(coerced);
                    }
                }
                let ops: Vec<Operand> = slots.into_iter().flatten().collect();
                let sty = self.mono.program.types.intern(MirTy::Adt(adt_id));
                let tmp = self.alloc_temp(sty, span);
                self.emit_assign_local(
                    tmp,
                    Rvalue::Aggregate(AggregateKind::Struct(adt_id), ops),
                    span,
                );
                (self.read_place(Place::local(tmp), sty, span), sty)
            }
            HirExprKind::UnitVariant {
                def,
                variant,
                type_args,
            } => {
                let mty = self.mono_ty(expr.ty, span);
                let adt_id = match self.mono.program.types.get(mty) {
                    MirTy::Adt(id) => *id,
                    _ => {
                        let margs = type_args.iter().map(|&a| self.mono_ty(a, span)).collect();
                        self.mono.mono_adt(*def, margs, self.depth)
                    }
                };
                let ety = self.mono.program.types.intern(MirTy::Adt(adt_id));
                let tmp = self.alloc_temp(ety, span);
                self.emit_assign_local(
                    tmp,
                    Rvalue::Aggregate(AggregateKind::EnumVariant(adt_id, *variant), Vec::new()),
                    span,
                );
                (self.read_place(Place::local(tmp), ety, span), ety)
            }
            HirExprKind::Call { kind, args } => self.lower_call(expr, kind, args, expected),
            HirExprKind::Field { .. } | HirExprKind::Index { .. } => {
                let Some((place, pty)) = self.lower_place(expr) else {
                    return self.unit_op();
                };
                let op = self.read_place(place, pty, span);
                (op, pty)
            }
            HirExprKind::Unary { op, expr: inner } => match op {
                HirUnaryOp::Deref => {
                    let Some((place, pty)) = self.lower_place(expr) else {
                        return self.unit_op();
                    };
                    (self.read_place(place, pty, span), pty)
                }
                HirUnaryOp::AddrOf | HirUnaryOp::AddrOfMut => {
                    let Some((place, pty)) = self.lower_place(inner) else {
                        return self.unit_op();
                    };
                    let mutable = matches!(op, HirUnaryOp::AddrOfMut);
                    let ptr_ty = self.mono.program.types.intern(MirTy::RawPtr {
                        mutable,
                        inner: pty,
                    });
                    let tmp = self.alloc_temp(ptr_ty, span);
                    self.emit_assign_local(tmp, Rvalue::AddressOf { mutable, place }, span);
                    (self.read_place(Place::local(tmp), ptr_ty, span), ptr_ty)
                }
                HirUnaryOp::Not | HirUnaryOp::Neg | HirUnaryOp::BitNot => {
                    let (raw_op, raw_ty) = self.lower_expr(inner, None);
                    let (v, vt) = self.auto_deref_value(raw_op, raw_ty, inner.span);
                    let mop = match op {
                        HirUnaryOp::Not => MirUnaryOp::Not,
                        HirUnaryOp::Neg => MirUnaryOp::Neg,
                        HirUnaryOp::BitNot => MirUnaryOp::BitNot,
                        HirUnaryOp::Deref | HirUnaryOp::AddrOf | HirUnaryOp::AddrOfMut => {
                            unreachable!()
                        }
                    };
                    let tmp = self.alloc_temp(vt, span);
                    self.emit_assign_local(tmp, Rvalue::UnaryOp(mop, v), span);
                    (self.read_place(Place::local(tmp), vt, span), vt)
                }
            },
            HirExprKind::Binary { op, left, right } => match op {
                HirBinaryOp::And | HirBinaryOp::Or => {
                    let is_and = *op == HirBinaryOp::And;
                    let (lo, lt) = self.lower_expr(left, Some(self.mono.bool_ty));
                    let lv = self.coerce_operand(lo, lt, self.mono.bool_ty, left.span);
                    let res = self.alloc_temp(self.mono.bool_ty, span);
                    let rhs_bb = self.new_block();
                    let short_bb = self.new_block();
                    let join_bb = self.new_block();
                    self.terminate(
                        TerminatorKind::SwitchInt {
                            discr: lv,
                            targets: vec![(1, if is_and { rhs_bb } else { short_bb })],
                            otherwise: if is_and { short_bb } else { rhs_bb },
                        },
                        span,
                    );
                    let saved = self.init_state.clone();
                    self.switch_to(short_bb);
                    self.emit_assign_local(
                        res,
                        Rvalue::Use(Operand::Constant(MirConst {
                            ty: self.mono.bool_ty,
                            value: MirConstVal::Bool(!is_and),
                        })),
                        span,
                    );
                    self.terminate(TerminatorKind::Goto { target: join_bb }, span);
                    let short_init = self.init_state.clone();

                    self.restore_init(&saved);
                    self.switch_to(rhs_bb);
                    let (ro, rt) = self.lower_expr(right, Some(self.mono.bool_ty));
                    let rhs_term = self.terminated;
                    if !rhs_term {
                        let rv = self.coerce_operand(ro, rt, self.mono.bool_ty, right.span);
                        self.emit_assign_local(res, Rvalue::Use(rv), right.span);
                        self.terminate(TerminatorKind::Goto { target: join_bb }, span);
                    }
                    let merged = if rhs_term {
                        short_init
                    } else {
                        join_init(&short_init, &self.init_state)
                    };
                    self.restore_init(&merged);
                    self.switch_to(join_bb);
                    self.set_init(res, LocalInit::Init);
                    (Operand::Copy(Place::local(res)), self.mono.bool_ty)
                }
                _ => {
                    let (lo, lt) = self.lower_expr(left, None);
                    let (lv, lvt) = self.auto_deref_value(lo, lt, left.span);
                    let (ro, rt) = self.lower_expr(right, Some(lvt));
                    let (rv_raw, rvt) = self.auto_deref_value(ro, rt, right.span);
                    let rv = self.coerce_operand(rv_raw, rvt, lvt, right.span);
                    let mop = match op {
                        HirBinaryOp::Add => MirBinaryOp::Add,
                        HirBinaryOp::Sub => MirBinaryOp::Sub,
                        HirBinaryOp::Mul => MirBinaryOp::Mul,
                        HirBinaryOp::Div => MirBinaryOp::Div,
                        HirBinaryOp::Rem => MirBinaryOp::Rem,
                        HirBinaryOp::BitAnd => MirBinaryOp::BitAnd,
                        HirBinaryOp::BitOr => MirBinaryOp::BitOr,
                        HirBinaryOp::BitXor => MirBinaryOp::BitXor,
                        HirBinaryOp::Shl => MirBinaryOp::Shl,
                        HirBinaryOp::Shr => MirBinaryOp::Shr,
                        HirBinaryOp::Eq => MirBinaryOp::Eq,
                        HirBinaryOp::NotEq => MirBinaryOp::Ne,
                        HirBinaryOp::Less => MirBinaryOp::Lt,
                        HirBinaryOp::LessEq => MirBinaryOp::Le,
                        HirBinaryOp::Greater => MirBinaryOp::Gt,
                        HirBinaryOp::GreaterEq => MirBinaryOp::Ge,
                        HirBinaryOp::And | HirBinaryOp::Or => unreachable!(),
                    };
                    let out_ty = if mop.is_comparison() {
                        self.mono.bool_ty
                    } else {
                        lvt
                    };
                    let tmp = self.alloc_temp(out_ty, span);
                    self.emit_assign_local(tmp, Rvalue::BinaryOp(mop, lv, rv), span);
                    (self.read_place(Place::local(tmp), out_ty, span), out_ty)
                }
            },
            HirExprKind::Assign { target, value, op } => {
                let Some((mut place, mut pty)) = self.lower_place(target) else {
                    self.mono.emit_error(span, "invalid assignment target");
                    return self.unit_op();
                };
                // Writing through a `mut` parameter (`x = 5` where `x: &mut I32`)
                // dereferences the exclusive reference.
                if let MirTy::MutRef(inner) = self.mono.program.types.get(pty).clone() {
                    place.projections.push(Projection::Deref);
                    pty = inner;
                }
                let (vo, vt) = self.lower_expr(value, Some(pty));
                let val_op = self.coerce_operand(vo, vt, pty, value.span);
                match op {
                    None => {
                        // Evaluate the RHS above, then destroy the initialized
                        // old owner before the write (`MEMORY_MODEL §4`). Whole-
                        // local behavior is unchanged; P1.2 adds only the
                        // verified MutRef/static-Field projection shapes.
                        let root_initialized = self
                            .init_state
                            .get(place.local.0 as usize)
                            .is_some_and(|state| *state == LocalInit::Init);
                        let drop_old_local = place.is_local()
                            && self.locals[place.local.0 as usize].ownership.needs_drop
                            && root_initialized;
                        let drop_old_projection = !place.is_local()
                            && self.mono.program.types.needs_drop(pty)
                            && root_initialized
                            && self.supported_reassignment_target(&place, pty);
                        if drop_old_local || drop_old_projection {
                            self.push_stmt(StatementKind::Drop(place.clone()), span);
                        }
                        self.push_stmt(
                            StatementKind::Assign(place.clone(), Rvalue::Use(val_op)),
                            span,
                        );
                        if place.is_local() {
                            self.mark_init(place.local, span);
                        }
                    }
                    Some(bop) => {
                        let old = self.read_place(place.clone(), pty, span);
                        let mop = match bop {
                            HirBinaryOp::Add => MirBinaryOp::Add,
                            HirBinaryOp::Sub => MirBinaryOp::Sub,
                            HirBinaryOp::Mul => MirBinaryOp::Mul,
                            _ => MirBinaryOp::Div,
                        };
                        let tmp = self.alloc_temp(pty, span);
                        self.emit_assign_local(tmp, Rvalue::BinaryOp(mop, old, val_op), span);
                        let read_tmp = self.read_place(Place::local(tmp), pty, span);
                        self.push_stmt(
                            StatementKind::Assign(place.clone(), Rvalue::Use(read_tmp)),
                            span,
                        );
                        if place.is_local() {
                            self.mark_init(place.local, span);
                        }
                    }
                }
                self.unit_op()
            }
            HirExprKind::Cast { expr: inner, to } => {
                let dst = self.mono_ty(*to, span);
                let (raw_op, raw_ty) = self.lower_expr(inner, None);
                let (v, src) = self.auto_deref_value(raw_op, raw_ty, inner.span);
                if src == dst {
                    return (v, dst);
                }
                let kind =
                    if self.mono.program.types.is_int(src) && self.mono.program.types.is_int(dst) {
                        CastKind::IntToInt
                    } else if self.mono.program.types.is_int(src)
                        && self.mono.program.types.is_float(dst)
                    {
                        CastKind::IntToFloat
                    } else if self.mono.program.types.is_float(src)
                        && self.mono.program.types.is_int(dst)
                    {
                        CastKind::FloatToInt
                    } else if self.mono.program.types.is_float(src)
                        && self.mono.program.types.is_float(dst)
                    {
                        CastKind::FloatToFloat
                    } else if self.mono.program.types.get(src) == &MirTy::Char
                        && self.mono.program.types.is_int(dst)
                    {
                        CastKind::CharToU32
                    } else if self.mono.program.types.get(src) == &MirTy::Bool
                        && self.mono.program.types.is_int(dst)
                    {
                        CastKind::BoolToInt
                    } else {
                        CastKind::PtrToPtr
                    };
                let tmp = self.alloc_temp(dst, span);
                self.emit_assign_local(
                    tmp,
                    Rvalue::Cast {
                        kind,
                        operand: v,
                        ty: dst,
                    },
                    span,
                );
                (self.read_place(Place::local(tmp), dst, span), dst)
            }
            HirExprKind::Range {
                start,
                end,
                inclusive,
            } => {
                let (so, st) = self.lower_expr(start, None);
                let (sv, svt) = self.auto_deref_value(so, st, start.span);
                let (eo, et) = self.lower_expr(end, Some(svt));
                let (ev_raw, evt) = self.auto_deref_value(eo, et, end.span);
                let ev = self.coerce_operand(ev_raw, evt, svt, end.span);
                let rty = self.mono.program.types.intern(MirTy::Range(svt));
                let tmp = self.alloc_temp(rty, span);
                self.emit_assign_local(
                    tmp,
                    Rvalue::Aggregate(
                        AggregateKind::Range(svt),
                        vec![
                            sv,
                            ev,
                            Operand::Constant(MirConst {
                                ty: self.mono.bool_ty,
                                value: MirConstVal::Bool(*inclusive),
                            }),
                        ],
                    ),
                    span,
                );
                (self.read_place(Place::local(tmp), rty, span), rty)
            }
            HirExprKind::Block(b) | HirExprKind::Unsafe(b) => self.lower_block(b, expected),
            HirExprKind::If {
                cond,
                then_branch,
                else_branch,
            } => {
                let (co, ct) = self.lower_expr(cond, Some(self.mono.bool_ty));
                let cv = self.coerce_operand(co, ct, self.mono.bool_ty, cond.span);
                let res_ty = expected.unwrap_or_else(|| self.mono_ty(expr.ty, span));
                let has_val = !self.mono.program.types.is_unit(res_ty)
                    && !self.mono.program.types.is_never(res_ty);
                let dest = if has_val {
                    Some(self.alloc_temp(res_ty, span))
                } else {
                    None
                };
                let then_bb = self.new_block();
                let else_bb = self.new_block();
                let join_bb = self.new_block();
                self.terminate(
                    TerminatorKind::SwitchInt {
                        discr: cv,
                        targets: vec![(1, then_bb)],
                        otherwise: else_bb,
                    },
                    span,
                );
                let pre_init = self.init_state.clone();
                self.switch_to(then_bb);
                let (to, tt) = self.lower_block(then_branch, dest.map(|_| res_ty));
                let then_term = self.terminated;
                if !then_term {
                    if let Some(d) = dest {
                        let c = self.coerce_operand(to, tt, res_ty, then_branch.span);
                        self.emit_assign_local(d, Rvalue::Use(c), then_branch.span);
                    }
                    self.terminate(TerminatorKind::Goto { target: join_bb }, span);
                }
                let then_init = self.init_state.clone();

                self.restore_init(&pre_init);
                self.switch_to(else_bb);
                let else_term = if let Some(eb) = else_branch {
                    let (eo, et) = self.lower_expr(eb, dest.map(|_| res_ty));
                    let diverged = self.terminated;
                    if !diverged {
                        if let Some(d) = dest {
                            let c = self.coerce_operand(eo, et, res_ty, eb.span);
                            self.emit_assign_local(d, Rvalue::Use(c), eb.span);
                        }
                        self.terminate(TerminatorKind::Goto { target: join_bb }, span);
                    }
                    diverged
                } else {
                    self.terminate(TerminatorKind::Goto { target: join_bb }, span);
                    false
                };
                let else_init = self.init_state.clone();

                self.switch_to(join_bb);
                if then_term && else_term {
                    self.terminate(TerminatorKind::Unreachable, span);
                    return (
                        Operand::Constant(MirConst {
                            ty: self.mono.never_ty,
                            value: MirConstVal::Unit,
                        }),
                        self.mono.never_ty,
                    );
                }
                let merged = if then_term {
                    else_init
                } else if else_term {
                    then_init
                } else {
                    join_init(&then_init, &else_init)
                };
                self.restore_init(&merged);
                if let Some(d) = dest {
                    self.set_init(d, LocalInit::Init);
                    (self.read_place(Place::local(d), res_ty, span), res_ty)
                } else {
                    self.unit_op()
                }
            }
            HirExprKind::Match { scrutinee, arms } => {
                self.lower_match(scrutinee, arms, expr.ty, expected, span)
            }
            HirExprKind::While { cond, body } => {
                let header_bb = self.new_block();
                let body_bb = self.new_block();
                let exit_bb = self.new_block();
                self.terminate(TerminatorKind::Goto { target: header_bb }, span);
                self.switch_to(header_bb);
                let (co, ct) = self.lower_expr(cond, Some(self.mono.bool_ty));
                let cv = self.coerce_operand(co, ct, self.mono.bool_ty, cond.span);
                self.terminate(
                    TerminatorKind::SwitchInt {
                        discr: cv,
                        targets: vec![(1, body_bb)],
                        otherwise: exit_bb,
                    },
                    span,
                );
                let unit_dest = self.alloc_temp(self.mono.unit_ty, span);
                self.loops.push(LoopContext {
                    break_block: exit_bb,
                    continue_block: header_bb,
                    break_dest: Place::local(unit_dest),
                    scope_depth: self.scopes.len(),
                    break_reachable: false,
                });
                self.switch_to(body_bb);
                let _ = self.lower_block(body, Some(self.mono.unit_ty));
                if !self.terminated {
                    self.terminate(TerminatorKind::Goto { target: header_bb }, span);
                }
                self.loops.pop();
                self.switch_to(exit_bb);
                self.unit_op()
            }
            HirExprKind::Loop { body } => {
                let res_ty = expected.unwrap_or_else(|| self.mono_ty(expr.ty, span));
                let dest = self.alloc_temp(res_ty, span);
                let body_bb = self.new_block();
                let exit_bb = self.new_block();
                self.terminate(TerminatorKind::Goto { target: body_bb }, span);
                self.loops.push(LoopContext {
                    break_block: exit_bb,
                    continue_block: body_bb,
                    break_dest: Place::local(dest),
                    scope_depth: self.scopes.len(),
                    break_reachable: false,
                });
                self.switch_to(body_bb);
                let _ = self.lower_block(body, Some(self.mono.unit_ty));
                if !self.terminated {
                    self.terminate(TerminatorKind::Goto { target: body_bb }, span);
                }
                let ctx = self.loops.pop().expect("loop frame");
                self.switch_to(exit_bb);
                if !ctx.break_reachable && !self.mono.program.types.is_unit(res_ty) {
                    self.terminate(TerminatorKind::Unreachable, span);
                    return (
                        Operand::Constant(MirConst {
                            ty: self.mono.never_ty,
                            value: MirConstVal::Unit,
                        }),
                        self.mono.never_ty,
                    );
                }
                self.init_state[dest.0 as usize] = LocalInit::Init;
                if self.mono.program.types.is_unit(res_ty) {
                    self.unit_op()
                } else {
                    (self.read_place(Place::local(dest), res_ty, span), res_ty)
                }
            }
            HirExprKind::For {
                pattern,
                iter,
                body,
            } => self.lower_for(pattern, iter, body, span),
            HirExprKind::Return(inner) => {
                let ret_ty = self.locals[0].ty;
                if let Some(e) = inner {
                    let (op, ty) = self.lower_expr(e, Some(ret_ty));
                    let coerced = self.coerce_operand(op, ty, ret_ty, e.span);
                    self.emit_assign_local(LocalId(0), Rvalue::Use(coerced), span);
                } else {
                    self.emit_assign_local(
                        LocalId(0),
                        Rvalue::Use(Operand::Constant(MirConst {
                            ty: self.mono.unit_ty,
                            value: MirConstVal::Unit,
                        })),
                        span,
                    );
                }
                self.emit_cleanup_to_depth(0, span);
                self.terminate(TerminatorKind::Return, span);
                (
                    Operand::Constant(MirConst {
                        ty: self.mono.never_ty,
                        value: MirConstVal::Unit,
                    }),
                    self.mono.never_ty,
                )
            }
            HirExprKind::Break(inner) => {
                let Some(ctx) = self.loops.last().cloned() else {
                    self.mono.emit_error(span, "`break` outside loop");
                    return self.unit_op();
                };
                let dest_ty = self.compute_place_ty(&ctx.break_dest);
                if let Some(e) = inner {
                    let (op, ty) = self.lower_expr(e, Some(dest_ty));
                    let coerced = self.coerce_operand(op, ty, dest_ty, e.span);
                    self.push_stmt(
                        StatementKind::Assign(ctx.break_dest.clone(), Rvalue::Use(coerced)),
                        span,
                    );
                } else if self.mono.program.types.is_unit(dest_ty) {
                    self.push_stmt(
                        StatementKind::Assign(
                            ctx.break_dest.clone(),
                            Rvalue::Use(Operand::Constant(MirConst {
                                ty: self.mono.unit_ty,
                                value: MirConstVal::Unit,
                            })),
                        ),
                        span,
                    );
                }
                if let Some(last) = self.loops.last_mut() {
                    last.break_reachable = true;
                }
                self.emit_cleanup_to_depth(ctx.scope_depth, span);
                self.terminate(
                    TerminatorKind::Goto {
                        target: ctx.break_block,
                    },
                    span,
                );
                (
                    Operand::Constant(MirConst {
                        ty: self.mono.never_ty,
                        value: MirConstVal::Unit,
                    }),
                    self.mono.never_ty,
                )
            }
            HirExprKind::Continue => {
                let Some(ctx) = self.loops.last().cloned() else {
                    self.mono.emit_error(span, "`continue` outside loop");
                    return self.unit_op();
                };
                self.emit_cleanup_to_depth(ctx.scope_depth, span);
                self.terminate(
                    TerminatorKind::Goto {
                        target: ctx.continue_block,
                    },
                    span,
                );
                (
                    Operand::Constant(MirConst {
                        ty: self.mono.never_ty,
                        value: MirConstVal::Unit,
                    }),
                    self.mono.never_ty,
                )
            }
            HirExprKind::Closure {
                params,
                captures,
                body,
                ret_ty,
                ..
            } => self.lower_closure_expr(params, captures, body, *ret_ty, span),
            HirExprKind::AsyncBlock {
                body,
                captures,
                is_move,
            } => {
                let mty = self.mono_ty(expr.ty, span);
                let rule_h_vehicle = self.is_future_ret && self.rule_h;
                if rule_h_vehicle || self.spawn_arg_depth > 0 {
                    // ADR-0056 (13C-pending-future-impl-2), PD-34: an async
                    // block in a lowering-vehicle position is framed as an
                    // `is_async` expr function and its `Future<()>` value is
                    // produced by a direct call to that function. Everywhere
                    // else the gate below is preserved verbatim.
                    self.lower_async_block_expr(body, captures, *is_move, mty, expr.ty, span)
                } else {
                    let out = self.emit_rt_call(
                        RuntimeOp::UnsupportedProfile {
                            feature: "nxr-async".into(),
                            symbol: "async block".into(),
                        },
                        Vec::new(),
                        mty,
                        body.span,
                    );
                    (out, mty)
                }
            }
            HirExprKind::Await(inner) => {
                let (fut_op, fut_ty) = self.lower_expr(inner, None);
                let out_ty = match self.mono.program.types.get(fut_ty).clone() {
                    MirTy::Future(t) => t,
                    _ => self.mono_ty(expr.ty, span),
                };
                let state = self.suspend_counter;
                self.suspend_counter += 1;
                let dest = self.alloc_temp(out_ty, span);
                let resume = self.new_block();
                self.terminate(
                    TerminatorKind::Suspend {
                        value: fut_op,
                        state,
                        destination: Place::local(dest),
                        resume,
                    },
                    span,
                );
                self.switch_to(resume);
                self.mark_init(dest, span);
                (self.read_place(Place::local(dest), out_ty, span), out_ty)
            }
        }
    }

    fn lower_closure_expr(
        &mut self,
        params: &[HirParam],
        captures: &[HirCapture],
        body: &HirExpr,
        ret_ty: HirTyId,
        span: Span,
    ) -> (Operand, MirTyId) {
        let mut cap_ops = Vec::new();
        let mut cap_infos = Vec::new();
        let mut env_fields = Vec::new();
        for (i, cap) in captures.iter().enumerate() {
            let Some(outer_place) = self.hir_to_mir.get(&cap.local).cloned() else {
                continue;
            };
            let outer_ty = self.compute_place_ty(&outer_place);
            if cap.by_move {
                let op = self.read_place(outer_place, outer_ty, span);
                cap_ops.push(op);
                cap_infos.push((cap.clone(), outer_ty));
                env_fields.push(ClosureField {
                    name: format!("c{i}"),
                    ty: outer_ty,
                });
            } else {
                // Borrow capture: store `&T` / `&mut T` (or copy value for Copy locals).
                if self.mono.program.types.is_copy(outer_ty) && !cap.mutable {
                    cap_ops.push(Operand::Copy(outer_place));
                    cap_infos.push((cap.clone(), outer_ty));
                    env_fields.push(ClosureField {
                        name: format!("c{i}"),
                        ty: outer_ty,
                    });
                } else {
                    let ref_ty = self.mono.intern_ref(outer_ty, cap.mutable);
                    let rtmp = self.alloc_temp(ref_ty, span);
                    self.emit_assign_local(
                        rtmp,
                        Rvalue::Ref {
                            mutable: cap.mutable,
                            place: outer_place,
                        },
                        span,
                    );
                    cap_ops.push(self.read_place(Place::local(rtmp), ref_ty, span));
                    cap_infos.push((cap.clone(), ref_ty));
                    env_fields.push(ClosureField {
                        name: format!("c{i}"),
                        ty: ref_ty,
                    });
                }
            }
        }
        let param_tys: Vec<MirTyId> = params.iter().map(|p| self.mono_ty(p.ty, p.span)).collect();
        let m_ret = self.mono_ty(ret_ty, span);
        let closure_id = ClosureId(self.mono.program.types.closures.len() as u32);
        let call_fn = MirFnId(self.mono.program.functions.len() as u32);
        let closure_ty = self.mono.program.types.intern(MirTy::Closure(closure_id));
        let has_env = !env_fields.is_empty();

        self.mono.program.types.closures.push(ClosureDef {
            id: closure_id,
            env_fields,
            param_tys: param_tys.clone(),
            ret_ty: m_ret,
            call_fn,
            span,
        });

        let mangled = self
            .mono
            .alloc_mangled(format!("nx_fn_closure_{}", closure_id.0));
        let mut fn_locals = Vec::new();
        fn_locals.push(
            self.mono
                .make_local(LocalId(0), m_ret, None, true, None, true, span),
        );
        if has_env {
            let env_ref = self.mono.intern_ref(closure_ty, true);
            fn_locals.push(self.mono.make_local(
                LocalId(1),
                env_ref,
                Some("_env".into()),
                true,
                Some(ParamMode::Mut),
                false,
                span,
            ));
        }
        let offset = fn_locals.len();
        for (i, (p, &pt)) in params.iter().zip(param_tys.iter()).enumerate() {
            fn_locals.push(self.mono.make_local(
                LocalId((offset + i) as u32),
                pt,
                Some(p.name.clone()),
                true,
                Some(p.mode),
                false,
                p.span,
            ));
        }
        self.mono.program.functions.push(MirFn {
            id: call_fn,
            source_name: mangled.clone(),
            module_path: Vec::new(),
            mangled_name: mangled,
            linkage: Linkage::Internal,
            is_entry: false,
            is_async: false,
            async_frame: None,
            arg_count: param_tys.len() + usize::from(has_env),
            locals: fn_locals,
            blocks: Vec::new(),
            span,
        });
        self.mono.pending.push_back(PendingFn::Closure {
            id: call_fn,
            closure_id,
            params: params.to_vec(),
            captures: cap_infos,
            body: body.clone(),
            substs: self.substs.clone(),
            outer_fn_symbol: self.hir_fn_symbol,
            depth: self.depth + 1,
            rule_h: self.rule_h_depth > 0,
        });

        let tmp = self.alloc_temp(closure_ty, span);
        self.emit_assign_local(
            tmp,
            Rvalue::Aggregate(AggregateKind::Closure(closure_id), cap_ops),
            span,
        );
        self.closure_map.insert(tmp, closure_id);
        (
            self.read_place(Place::local(tmp), closure_ty, span),
            closure_ty,
        )
    }

    fn match_scrutinee_is_borrowed(&self, expr: &HirExpr) -> bool {
        if matches!(self.mono.hir.types.get(expr.ty), HirTy::Ref(_, _)) {
            return true;
        }
        match &expr.kind {
            HirExprKind::Field { target, .. } | HirExprKind::Index { target, .. } => {
                self.match_scrutinee_is_borrowed(target)
            }
            HirExprKind::Unary {
                op: HirUnaryOp::Deref,
                expr: inner,
            } => self.match_scrutinee_is_borrowed(inner),
            _ => false,
        }
    }

    fn lower_match(
        &mut self,
        scrutinee: &HirExpr,
        arms: &[HirMatchArm],
        expr_ty: HirTyId,
        expected: Option<MirTyId>,
        span: Span,
    ) -> (Operand, MirTyId) {
        let borrowed = self.match_scrutinee_is_borrowed(scrutinee);
        let (scrut_place, scrut_ty, scrut_owner, drop_unmoved_scrutinee) = if borrowed {
            if let Some((mut place, mut ty)) = self.lower_place(scrutinee) {
                while matches!(
                    self.mono.program.types.get(ty),
                    MirTy::Ref(_) | MirTy::MutRef(_)
                ) {
                    place.projections.push(Projection::Deref);
                    ty = self.compute_place_ty(&place);
                }
                (place, ty, None, false)
            } else {
                let (operand, ty) = self.lower_expr(scrutinee, None);
                let temp = self.alloc_temp(ty, scrutinee.span);
                self.emit_assign_local(temp, Rvalue::Use(operand), scrutinee.span);
                let mut place = Place::local(temp);
                let mut value_ty = ty;
                while matches!(
                    self.mono.program.types.get(value_ty),
                    MirTy::Ref(_) | MirTy::MutRef(_)
                ) {
                    place.projections.push(Projection::Deref);
                    value_ty = self.compute_place_ty(&place);
                }
                (place, value_ty, None, false)
            }
        } else if matches!(&scrutinee.kind, HirExprKind::Local(_))
            && let Some((place, ty)) = self.lower_place(scrutinee)
            && place.is_local()
        {
            // Inspect a named owned place in situ. Only a non-Copy pattern
            // binding consumes it; discriminant-only and wildcard matches
            // leave it initialized for later use and ordinary scope cleanup.
            let owner = place.local;
            let drop_unmoved = self.mono.program.types.needs_drop(ty);
            (place, ty, Some(owner), drop_unmoved)
        } else {
            // Rvalue scrutinees need a scoped owner so wildcard and partial
            // patterns cannot strand a temporary outside lexical cleanup.
            let (operand, ty) = self.lower_expr(scrutinee, None);
            let temp = self.alloc_scoped_temp(ty, scrutinee.span);
            self.emit_assign_local(temp, Rvalue::Use(operand), scrutinee.span);
            (Place::local(temp), ty, Some(temp), true)
        };

        let res_ty = expected.unwrap_or_else(|| self.mono_ty(expr_ty, span));
        let has_val =
            !self.mono.program.types.is_unit(res_ty) && !self.mono.program.types.is_never(res_ty);
        let dest = if has_val {
            Some(self.alloc_temp(res_ty, span))
        } else {
            None
        };
        let join_bb = self.new_block();
        let mut any_reachable = false;
        let mut joined_init: Option<Vec<LocalInit>> = None;
        let base_init = self.init_state.clone();

        for arm in arms {
            let next_test_bb = self.new_block();
            let arm_body_bb = self.new_block();
            self.restore_init(&base_init);
            self.emit_pattern_match(
                &arm.pattern,
                scrut_place.clone(),
                scrut_ty,
                arm_body_bb,
                next_test_bb,
            );

            self.switch_to(arm_body_bb);
            self.push_scope();
            let mut guard_copy_bindings = BTreeSet::new();
            if arm.guard.is_some() && scrut_owner.is_some() {
                self.bind_pattern_vars_for_guard(
                    &arm.pattern,
                    scrut_place.clone(),
                    scrut_ty,
                    &mut guard_copy_bindings,
                );
            } else {
                self.bind_pattern_vars(&arm.pattern, scrut_place.clone(), scrut_ty);
            }
            if let Some(guard) = &arm.guard {
                let (go, gt) = self.lower_expr(guard, Some(self.mono.bool_ty));
                let gv = self.coerce_operand(go, gt, self.mono.bool_ty, guard.span);
                let guard_ok = self.new_block();
                let guard_fail = self.new_block();
                self.terminate(
                    TerminatorKind::SwitchInt {
                        discr: gv,
                        targets: vec![(1, guard_ok)],
                        otherwise: guard_fail,
                    },
                    guard.span,
                );
                self.switch_to(guard_fail);
                let saved_in_arm = self.init_state.clone();
                let top_frame = self.scopes.last().cloned().expect("arm scope");
                self.emit_frame_cleanup(&top_frame, guard.span);
                self.terminate(
                    TerminatorKind::Goto {
                        target: next_test_bb,
                    },
                    guard.span,
                );
                self.restore_init(&saved_in_arm);
                self.switch_to(guard_ok);
            }
            if let Some(owner) = scrut_owner {
                if arm.guard.is_some() {
                    self.bind_pattern_vars_except(
                        &arm.pattern,
                        scrut_place.clone(),
                        scrut_ty,
                        &guard_copy_bindings,
                    );
                }
                self.schedule_owned_match_cleanup(
                    &arm.pattern,
                    scrut_place.clone(),
                    scrut_ty,
                    owner,
                    drop_unmoved_scrutinee,
                    arm.span,
                );
            }
            let (bo, bt) = self.lower_expr(&arm.body, dest.map(|_| res_ty));
            if !self.terminated {
                if let Some(d) = dest {
                    let c = self.coerce_operand(bo, bt, res_ty, arm.body.span);
                    self.emit_assign_local(d, Rvalue::Use(c), arm.body.span);
                }
                self.pop_scope(arm.span);
                self.terminate(TerminatorKind::Goto { target: join_bb }, arm.span);
                any_reachable = true;
                joined_init = Some(match joined_init {
                    None => self.init_state.clone(),
                    Some(prev) => join_init(&prev, &self.init_state),
                });
            } else {
                self.scopes.pop();
            }
            self.switch_to(next_test_bb);
        }
        // Exhaustive match fallthrough is unreachable (guarded by sema E0220).
        self.terminate(TerminatorKind::Unreachable, span);
        self.switch_to(join_bb);
        if !any_reachable {
            self.terminate(TerminatorKind::Unreachable, span);
            return (
                Operand::Constant(MirConst {
                    ty: self.mono.never_ty,
                    value: MirConstVal::Unit,
                }),
                self.mono.never_ty,
            );
        }
        if let Some(ji) = joined_init {
            self.restore_init(&ji);
        }
        if let Some(d) = dest {
            self.set_init(d, LocalInit::Init);
            (self.read_place(Place::local(d), res_ty, span), res_ty)
        } else {
            self.unit_op()
        }
    }

    /// Emits CFG branches that jump to `yes_bb` iff `src` matches `pat`, else `no_bb`.
    fn emit_pattern_match(
        &mut self,
        pat: &HirPattern,
        src: Place,
        src_ty: MirTyId,
        yes_bb: BlockId,
        no_bb: BlockId,
    ) {
        match &pat.kind {
            HirPatternKind::Wildcard | HirPatternKind::Binding { .. } => {
                self.terminate(TerminatorKind::Goto { target: yes_bb }, pat.span);
            }
            HirPatternKind::Literal(val) => {
                let c = match val {
                    HirConstVal::Bool(b) => MirConst {
                        ty: self.mono.bool_ty,
                        value: MirConstVal::Bool(*b),
                    },
                    HirConstVal::Int(i) => MirConst {
                        ty: src_ty,
                        value: MirConstVal::Int(*i),
                    },
                    HirConstVal::Uint(u) => MirConst {
                        ty: src_ty,
                        value: MirConstVal::Uint(*u),
                    },
                    HirConstVal::Char(ch) => MirConst {
                        ty: self.mono.program.types.intern(MirTy::Char),
                        value: MirConstVal::Char(*ch),
                    },
                    HirConstVal::Str(s) => MirConst {
                        ty: self.mono.str_ty,
                        value: MirConstVal::Str(s.clone()),
                    },
                    HirConstVal::Float(v) => MirConst {
                        ty: src_ty,
                        value: MirConstVal::Float(*v),
                    },
                    _ => {
                        self.terminate(TerminatorKind::Goto { target: yes_bb }, pat.span);
                        return;
                    }
                };
                let lhs = Operand::Copy(src);
                let eq = self.alloc_temp(self.mono.bool_ty, pat.span);
                self.emit_assign_local(
                    eq,
                    Rvalue::BinaryOp(MirBinaryOp::Eq, lhs, Operand::Constant(c)),
                    pat.span,
                );
                self.terminate(
                    TerminatorKind::SwitchInt {
                        discr: Operand::Copy(Place::local(eq)),
                        targets: vec![(1, yes_bb)],
                        otherwise: no_bb,
                    },
                    pat.span,
                );
            }
            HirPatternKind::Variant {
                variant, payload, ..
            } => {
                let discr = self.alloc_temp(self.mono.u32_ty, pat.span);
                self.emit_assign_local(discr, Rvalue::Discriminant(src.clone()), pat.span);
                let payload_bb = if payload.is_empty() {
                    yes_bb
                } else {
                    self.new_block()
                };
                self.terminate(
                    TerminatorKind::SwitchInt {
                        discr: Operand::Copy(Place::local(discr)),
                        targets: vec![(*variant as u128, payload_bb)],
                        otherwise: no_bb,
                    },
                    pat.span,
                );
                if !payload.is_empty() {
                    self.switch_to(payload_bb);
                    let vfields = match self.mono.program.types.get(src_ty).clone() {
                        MirTy::Adt(id) => self
                            .mono
                            .program
                            .types
                            .adt(id)
                            .variants
                            .get(*variant)
                            .map(|v| v.fields.clone())
                            .unwrap_or_default(),
                        _ => Vec::new(),
                    };
                    for (i, sub) in payload.iter().enumerate() {
                        let is_last = i + 1 == payload.len();
                        let cont = if is_last { yes_bb } else { self.new_block() };
                        if let Some(&vty) = vfields.get(i) {
                            let fp = src.clone().project(Projection::VariantField {
                                variant: *variant,
                                field: i,
                                ty: vty,
                            });
                            self.emit_pattern_match(sub, fp, vty, cont, no_bb);
                        } else {
                            self.terminate(TerminatorKind::Goto { target: cont }, sub.span);
                        }
                        if !is_last {
                            self.switch_to(cont);
                        }
                    }
                }
            }
            HirPatternKind::Tuple(subs) => {
                let elems = match self.mono.program.types.get(src_ty).clone() {
                    MirTy::Tuple(es) => es,
                    _ => Vec::new(),
                };
                if subs.is_empty() {
                    self.terminate(TerminatorKind::Goto { target: yes_bb }, pat.span);
                    return;
                }
                for (i, sub) in subs.iter().enumerate() {
                    let is_last = i + 1 == subs.len();
                    let cont = if is_last { yes_bb } else { self.new_block() };
                    if let Some(&ety) = elems.get(i) {
                        let fp = src.clone().project(Projection::Field(i, ety));
                        self.emit_pattern_match(sub, fp, ety, cont, no_bb);
                    } else {
                        self.terminate(TerminatorKind::Goto { target: cont }, sub.span);
                    }
                    if !is_last {
                        self.switch_to(cont);
                    }
                }
            }
            HirPatternKind::Struct { fields, .. } => {
                let afields = match self.mono.program.types.get(src_ty).clone() {
                    MirTy::Adt(id) => self.mono.program.types.adt(id).fields.clone(),
                    _ => Vec::new(),
                };
                if fields.is_empty() {
                    self.terminate(TerminatorKind::Goto { target: yes_bb }, pat.span);
                    return;
                }
                for (i, (idx, sub)) in fields.iter().enumerate() {
                    let is_last = i + 1 == fields.len();
                    let cont = if is_last { yes_bb } else { self.new_block() };
                    if let Some(af) = afields.get(*idx) {
                        let fp = src.clone().project(Projection::Field(*idx, af.ty));
                        self.emit_pattern_match(sub, fp, af.ty, cont, no_bb);
                    } else {
                        self.terminate(TerminatorKind::Goto { target: cont }, sub.span);
                    }
                    if !is_last {
                        self.switch_to(cont);
                    }
                }
            }
            HirPatternKind::Or(alts) => {
                for (i, alt) in alts.iter().enumerate() {
                    let is_last = i + 1 == alts.len();
                    let alt_fail = if is_last { no_bb } else { self.new_block() };
                    self.emit_pattern_match(alt, src.clone(), src_ty, yes_bb, alt_fail);
                    if !is_last {
                        self.switch_to(alt_fail);
                    }
                }
            }
        }
    }

    fn bind_pattern_vars(&mut self, pat: &HirPattern, src: Place, src_ty: MirTyId) {
        match &pat.kind {
            HirPatternKind::Or(alts) => {
                // For or-patterns with bindings, all arms bind the same locals.
                if let Some(first) = alts.first() {
                    self.bind_pattern_vars(first, src, src_ty);
                }
            }
            _ => self.bind_irrefutable_pattern(pat, src, src_ty),
        }
    }

    fn schedule_owned_match_cleanup(
        &mut self,
        pat: &HirPattern,
        place: Place,
        ty: MirTyId,
        owner: LocalId,
        drop_unmoved_scrutinee: bool,
        span: Span,
    ) {
        if !self.mono.program.types.needs_drop(ty) {
            return;
        }
        let mut drops = Vec::new();
        let moved = match self.collect_pattern_remainder(pat, place.clone(), ty, &mut drops) {
            Ok(moved) => moved,
            Err(()) => return,
        };
        if !moved {
            if !drop_unmoved_scrutinee {
                return;
            }
            drops.clear();
            drops.push(place);
        }
        if let Some(scope) = self.scopes.last_mut() {
            scope.drops.extend(drops);
            if !scope.consumed_roots.contains(&owner) {
                scope.consumed_roots.push(owner);
            }
        } else {
            for place in drops.into_iter().rev() {
                self.push_stmt(StatementKind::Drop(place), span);
            }
            self.mark_moved(owner, span);
        }
    }

    /// Returns whether this pattern transfers any non-Copy field. Every field
    /// left behind is added to `drops`; an untouched subtree is dropped as one
    /// aggregate so its own drop implementation remains in the chain.
    fn collect_pattern_remainder(
        &mut self,
        pat: &HirPattern,
        place: Place,
        ty: MirTyId,
        drops: &mut Vec<Place>,
    ) -> Result<bool, ()> {
        match &pat.kind {
            HirPatternKind::Binding { .. } => {
                let binding_ty = self.mono_ty(pat.ty, pat.span);
                if !self.mono.program.types.is_copy(ty) && binding_ty == ty {
                    Ok(true)
                } else {
                    if self.mono.program.types.needs_drop(ty) {
                        drops.push(place);
                    }
                    Ok(false)
                }
            }
            HirPatternKind::Wildcard | HirPatternKind::Literal(_) => {
                if self.mono.program.types.needs_drop(ty) {
                    drops.push(place);
                }
                Ok(false)
            }
            HirPatternKind::Tuple(subs) => {
                let fields = match self.mono.program.types.get(ty).clone() {
                    MirTy::Tuple(fields) if fields.len() == subs.len() => fields,
                    _ => {
                        self.mono
                            .emit_error(pat.span, "unsupported tuple remainder in owned match");
                        return Err(());
                    }
                };
                let start = drops.len();
                let mut moved = false;
                for (index, (sub, field_ty)) in subs.iter().zip(fields).enumerate() {
                    let field_place = place.clone().project(Projection::Field(index, field_ty));
                    moved |= self.collect_pattern_remainder(sub, field_place, field_ty, drops)?;
                }
                self.finish_aggregate_remainder(pat.span, place, ty, start, moved, drops)
            }
            HirPatternKind::Struct { fields, .. } => {
                let adt = match self.mono.program.types.get(ty).clone() {
                    MirTy::Adt(id) => self.mono.program.types.adt(id).clone(),
                    _ => {
                        self.mono
                            .emit_error(pat.span, "unsupported struct remainder in owned match");
                        return Err(());
                    }
                };
                if adt.kind != AdtKind::Struct {
                    self.mono.emit_error(
                        pat.span,
                        "struct pattern does not refer to a struct in owned match",
                    );
                    return Err(());
                }
                let start = drops.len();
                let mut moved = false;
                for (index, field) in adt.fields.iter().enumerate() {
                    let field_place = place.clone().project(Projection::Field(index, field.ty));
                    if let Some((_, sub)) =
                        fields.iter().find(|(field_index, _)| *field_index == index)
                    {
                        moved |=
                            self.collect_pattern_remainder(sub, field_place, field.ty, drops)?;
                    } else if self.mono.program.types.needs_drop(field.ty) {
                        drops.push(field_place);
                    }
                }
                self.finish_aggregate_remainder(pat.span, place, ty, start, moved, drops)
            }
            HirPatternKind::Variant {
                variant, payload, ..
            } => {
                let adt = match self.mono.program.types.get(ty).clone() {
                    MirTy::Adt(id) => self.mono.program.types.adt(id).clone(),
                    _ => {
                        self.mono
                            .emit_error(pat.span, "unsupported enum remainder in owned match");
                        return Err(());
                    }
                };
                let Some(variant_def) = adt.variants.get(*variant) else {
                    self.mono
                        .emit_error(pat.span, "enum variant out of bounds in owned match");
                    return Err(());
                };
                if variant_def.fields.len() != payload.len() {
                    self.mono.emit_error(
                        pat.span,
                        "enum payload arity mismatch in owned match cleanup",
                    );
                    return Err(());
                }
                let field_types = variant_def.fields.clone();
                let start = drops.len();
                let mut moved = false;
                for (index, (sub, field_ty)) in payload.iter().zip(field_types).enumerate() {
                    let field_place = place.clone().project(Projection::VariantField {
                        variant: *variant,
                        field: index,
                        ty: field_ty,
                    });
                    moved |= self.collect_pattern_remainder(sub, field_place, field_ty, drops)?;
                }
                self.finish_aggregate_remainder(pat.span, place, ty, start, moved, drops)
            }
            HirPatternKind::Or(_) => {
                self.mono.emit_error(
                    pat.span,
                    "owned matches with or-patterns are not yet supported for drop-bearing values",
                );
                Err(())
            }
        }
    }

    fn finish_aggregate_remainder(
        &mut self,
        span: Span,
        place: Place,
        ty: MirTyId,
        drop_start: usize,
        moved: bool,
        drops: &mut Vec<Place>,
    ) -> Result<bool, ()> {
        if moved && self.type_has_user_drop(ty) {
            self.mono.emit_error(
                span,
                "cannot partially move fields out of a value with a user-defined Drop implementation",
            );
            return Err(());
        }
        if moved {
            Ok(true)
        } else {
            drops.truncate(drop_start);
            if self.mono.program.types.needs_drop(ty) {
                drops.push(place);
            }
            Ok(false)
        }
    }

    fn type_has_user_drop(&self, ty: MirTyId) -> bool {
        match self.mono.program.types.get(ty) {
            MirTy::Adt(id) => self.mono.program.types.adt(*id).drop_fn.is_some(),
            _ => false,
        }
    }

    fn lower_for(
        &mut self,
        pattern: &HirPattern,
        iter: &HirExpr,
        body: &HirBlock,
        span: Span,
    ) -> (Operand, MirTyId) {
        // Fast path for `for x in start..end` and `start..=end`.
        if let HirExprKind::Range {
            start,
            end,
            inclusive,
        } = &iter.kind
        {
            let (so, st) = self.lower_expr(start, None);
            let (sv, it) = self.auto_deref_value(so, st, start.span);
            let (eo, et) = self.lower_expr(end, Some(it));
            let (ev_raw, evt) = self.auto_deref_value(eo, et, end.span);
            let ev = self.coerce_operand(ev_raw, evt, it, end.span);
            let cur = self.alloc_temp(it, span);
            let end_l = self.alloc_temp(it, span);
            let done_l = self.alloc_temp(self.mono.bool_ty, span);
            self.emit_assign_local(cur, Rvalue::Use(sv), span);
            self.emit_assign_local(end_l, Rvalue::Use(ev), span);
            self.emit_assign_local(
                done_l,
                Rvalue::Use(Operand::Constant(MirConst {
                    ty: self.mono.bool_ty,
                    value: MirConstVal::Bool(false),
                })),
                span,
            );
            let header_bb = self.new_block();
            let body_bb = self.new_block();
            let step_bb = self.new_block();
            let exit_bb = self.new_block();
            self.terminate(TerminatorKind::Goto { target: header_bb }, span);
            self.switch_to(header_bb);
            let cmp_op = if *inclusive {
                MirBinaryOp::Le
            } else {
                MirBinaryOp::Lt
            };
            let in_bounds = self.alloc_temp(self.mono.bool_ty, span);
            self.emit_assign_local(
                in_bounds,
                Rvalue::BinaryOp(
                    cmp_op,
                    Operand::Copy(Place::local(cur)),
                    Operand::Copy(Place::local(end_l)),
                ),
                span,
            );
            let check_bb = self.new_block();
            self.terminate(
                TerminatorKind::SwitchInt {
                    discr: Operand::Copy(Place::local(done_l)),
                    targets: vec![(1, exit_bb)],
                    otherwise: check_bb,
                },
                span,
            );
            self.switch_to(check_bb);
            self.terminate(
                TerminatorKind::SwitchInt {
                    discr: Operand::Copy(Place::local(in_bounds)),
                    targets: vec![(1, body_bb)],
                    otherwise: exit_bb,
                },
                span,
            );
            let unit_dest = self.alloc_temp(self.mono.unit_ty, span);
            self.loops.push(LoopContext {
                break_block: exit_bb,
                continue_block: step_bb,
                break_dest: Place::local(unit_dest),
                scope_depth: self.scopes.len(),
                break_reachable: false,
            });
            self.switch_to(body_bb);
            self.push_scope();
            self.bind_irrefutable_pattern(pattern, Place::local(cur), it);
            let _ = self.lower_block(body, Some(self.mono.unit_ty));
            if !self.terminated {
                self.pop_scope(span);
                self.terminate(TerminatorKind::Goto { target: step_bb }, span);
            } else {
                self.scopes.pop();
            }
            self.switch_to(step_bb);
            if *inclusive {
                // Guard against overflow when `cur == end` (e.g. `0u8..=255u8`).
                let at_end = self.alloc_temp(self.mono.bool_ty, span);
                self.emit_assign_local(
                    at_end,
                    Rvalue::BinaryOp(
                        MirBinaryOp::Eq,
                        Operand::Copy(Place::local(cur)),
                        Operand::Copy(Place::local(end_l)),
                    ),
                    span,
                );
                let inc_bb = self.new_block();
                self.terminate(
                    TerminatorKind::SwitchInt {
                        discr: Operand::Copy(Place::local(at_end)),
                        targets: vec![(1, exit_bb)],
                        otherwise: inc_bb,
                    },
                    span,
                );
                self.switch_to(inc_bb);
            }
            self.emit_assign_local(
                cur,
                Rvalue::BinaryOp(
                    MirBinaryOp::Add,
                    Operand::Copy(Place::local(cur)),
                    Operand::Constant(MirConst {
                        ty: it,
                        value: MirConstVal::Int(1),
                    }),
                ),
                span,
            );
            self.terminate(TerminatorKind::Goto { target: header_bb }, span);
            self.loops.pop();
            self.switch_to(exit_bb);
            return self.unit_op();
        }

        // Array / Slice / MutSlice / Vec iteration by index.
        let (mut place, mut cty) = self.lower_place_or_temp(iter);
        while matches!(
            self.mono.program.types.get(cty),
            MirTy::Ref(_) | MirTy::MutRef(_)
        ) {
            place.projections.push(Projection::Deref);
            cty = self.compute_place_ty(&place);
        }
        let elem_ty = match self.mono.program.types.get(cty).clone() {
            MirTy::Array(e, _) | MirTy::Slice(e) | MirTy::MutSlice(e) | MirTy::Vec(e) => e,
            _ => {
                self.mono
                    .emit_error(iter.span, "unsupported `for` loop iterator type in MIR");
                return self.unit_op();
            }
        };
        let idx = self.alloc_temp(self.mono.usize_ty, span);
        self.emit_assign_local(
            idx,
            Rvalue::Use(Operand::Constant(MirConst {
                ty: self.mono.usize_ty,
                value: MirConstVal::Int(0),
            })),
            span,
        );
        let len = self.alloc_temp(self.mono.usize_ty, span);
        self.emit_assign_local(len, Rvalue::Len(place.clone()), span);
        let header_bb = self.new_block();
        let body_bb = self.new_block();
        let step_bb = self.new_block();
        let exit_bb = self.new_block();
        self.terminate(TerminatorKind::Goto { target: header_bb }, span);
        self.switch_to(header_bb);
        let cond = self.alloc_temp(self.mono.bool_ty, span);
        self.emit_assign_local(
            cond,
            Rvalue::BinaryOp(
                MirBinaryOp::Lt,
                Operand::Copy(Place::local(idx)),
                Operand::Copy(Place::local(len)),
            ),
            span,
        );
        self.terminate(
            TerminatorKind::SwitchInt {
                discr: Operand::Copy(Place::local(cond)),
                targets: vec![(1, body_bb)],
                otherwise: exit_bb,
            },
            span,
        );
        let unit_dest = self.alloc_temp(self.mono.unit_ty, span);
        self.loops.push(LoopContext {
            break_block: exit_bb,
            continue_block: step_bb,
            break_dest: Place::local(unit_dest),
            scope_depth: self.scopes.len(),
            break_reachable: false,
        });
        self.switch_to(body_bb);
        self.push_scope();
        let elem_place = place.clone().project(Projection::Index(idx));
        self.bind_irrefutable_pattern(pattern, elem_place, elem_ty);
        let _ = self.lower_block(body, Some(self.mono.unit_ty));
        if !self.terminated {
            self.pop_scope(span);
            self.terminate(TerminatorKind::Goto { target: step_bb }, span);
        } else {
            self.scopes.pop();
        }
        self.switch_to(step_bb);
        self.emit_assign_local(
            idx,
            Rvalue::BinaryOp(
                MirBinaryOp::Add,
                Operand::Copy(Place::local(idx)),
                Operand::Constant(MirConst {
                    ty: self.mono.usize_ty,
                    value: MirConstVal::Int(1),
                }),
            ),
            span,
        );
        self.terminate(TerminatorKind::Goto { target: header_bb }, span);
        self.loops.pop();
        self.switch_to(exit_bb);
        self.unit_op()
    }

    fn lower_call(
        &mut self,
        expr: &HirExpr,
        kind: &HirCallKind,
        args: &[HirExpr],
        expected: Option<MirTyId>,
    ) -> (Operand, MirTyId) {
        let span = expr.span;
        let _ = expected;
        match kind {
            HirCallKind::Function { symbol, substs } => {
                // Builtin UI elements (`ui::Text`, `ui::Fragment`, …) are
                // semantic component symbols with no HIR function body; their
                // canonical path is published in `builtin_fns` (see HIR
                // lowering). Route them through the builtin path instead of
                // monomorphizing a function that does not exist (X-27: until
                // the UI runtime ops land they lower to the unsupported-profile
                // placeholder, which emission gates on).
                if let Some(path) = self.mono.hir.builtin_fns.get(symbol).cloned() {
                    return self.lower_builtin_fn(&path, args, expr.ty, span);
                }
                let mut map = BTreeMap::new();
                for &(p, t) in substs {
                    map.insert(p, self.mono_ty(t, span));
                }
                let fid = self.mono.mono_fn(*symbol, &map, self.depth, span);
                self.emit_direct_call(fid, None, args, span)
            }
            HirCallKind::UserMethod {
                symbol,
                receiver,
                substs,
                ..
            } => {
                let mut map = BTreeMap::new();
                for &(p, t) in substs {
                    map.insert(p, self.mono_ty(t, span));
                }
                // Fill any impl-level generics from the concrete receiver type.
                let recv_hir_ty = receiver.ty;
                let recv_mir_ty = self.mono_ty(recv_hir_ty, receiver.span);
                let recv_base = match self.mono.program.types.get(recv_mir_ty) {
                    MirTy::Ref(i) | MirTy::MutRef(i) => *i,
                    _ => recv_mir_ty,
                };
                if let Some(hfn) = self.mono.hir.functions.get(symbol)
                    && let Some(imp_id) = hfn.impl_id
                    && let Some(imp) = self.mono.hir.impls.iter().find(|i| i.id == imp_id)
                {
                    self.mono
                        .match_hir_to_mir_ty(imp.self_ty, recv_base, &mut map);
                }
                let fid = self.mono.mono_fn(*symbol, &map, self.depth, span);
                self.emit_direct_call(fid, Some(receiver), args, span)
            }
            HirCallKind::TraitMethod {
                trait_def,
                method,
                subject,
                receiver,
                substs,
                ..
            } => {
                let concrete_subj = self.mono_ty(*subject, span);
                let Some((sym, mut map)) =
                    self.mono
                        .resolve_trait_impl(*trait_def, method, concrete_subj)
                else {
                    self.mono.emit_error(
                        span,
                        format!(
                            "no matching trait impl for `{method}` on `{}` during monomorphization",
                            self.mono.program.types.format(concrete_subj)
                        ),
                    );
                    return self.unit_op();
                };
                for &(p, t) in substs {
                    map.entry(p).or_insert_with(|| self.mono_ty(t, span));
                }
                let fid = self.mono.mono_fn(sym, &map, self.depth, span);
                self.emit_direct_call(fid, Some(receiver), args, span)
            }
            HirCallKind::ExternFn { symbol } => {
                let eid = self.mono.mono_extern(*symbol);
                let (ptys, ret_ty) = {
                    let e = &self.mono.program.externs[eid.0 as usize];
                    (e.params.clone(), e.ret)
                };
                let margs: Vec<Operand> = args
                    .iter()
                    .zip(ptys.iter())
                    .map(|(a, &pt)| self.lower_arg_for_param(a, pt))
                    .collect();
                let dest = self.alloc_temp(ret_ty, span);
                let next = self.new_block();
                self.terminate(
                    TerminatorKind::Call {
                        func: Callee::Extern(eid),
                        args: margs,
                        destination: Place::local(dest),
                        target: Some(next),
                    },
                    span,
                );
                self.switch_to(next);
                self.mark_init(dest, span);
                (self.read_place(Place::local(dest), ret_ty, span), ret_ty)
            }
            HirCallKind::Variant {
                def,
                variant,
                type_args,
            } => {
                let mty = self.mono_ty(expr.ty, span);
                let adt_id = match self.mono.program.types.get(mty) {
                    MirTy::Adt(id) => *id,
                    _ => {
                        let margs = type_args.iter().map(|&a| self.mono_ty(a, span)).collect();
                        self.mono.mono_adt(*def, margs, self.depth)
                    }
                };
                let vfields = self
                    .mono
                    .program
                    .types
                    .adt(adt_id)
                    .variants
                    .get(*variant)
                    .map(|v| v.fields.clone())
                    .unwrap_or_default();
                let mut ops = Vec::with_capacity(args.len());
                for (a, &vty) in args.iter().zip(vfields.iter()) {
                    let (op, t) = self.lower_expr(a, Some(vty));
                    ops.push(self.coerce_operand(op, t, vty, a.span));
                }
                let ety = self.mono.program.types.intern(MirTy::Adt(adt_id));
                let tmp = self.alloc_temp(ety, span);
                self.emit_assign_local(
                    tmp,
                    Rvalue::Aggregate(AggregateKind::EnumVariant(adt_id, *variant), ops),
                    span,
                );
                (self.read_place(Place::local(tmp), ety, span), ety)
            }
            HirCallKind::Indirect { callee } => {
                self.lower_indirect_call(callee, args, expr.ty, span)
            }
            HirCallKind::BuiltinFn { path, .. } => self.lower_builtin_fn(path, args, expr.ty, span),
            HirCallKind::BuiltinAssoc { owner, name, .. } => {
                self.lower_builtin_assoc(owner, name, args, expr.ty, span)
            }
            HirCallKind::BuiltinMethod {
                owner,
                name,
                receiver,
                ..
            } => self.lower_builtin_method(owner, name, receiver, args, expr.ty, span),
        }
    }

    fn emit_direct_call(
        &mut self,
        fid: MirFnId,
        receiver: Option<&HirExpr>,
        args: &[HirExpr],
        span: Span,
    ) -> (Operand, MirTyId) {
        let (ptys, ret_ty, is_async) = {
            let f = &self.mono.program.functions[fid.0 as usize];
            (
                (0..f.arg_count)
                    .map(|i| f.locals[1 + i].ty)
                    .collect::<Vec<_>>(),
                f.locals[0].ty,
                f.is_async,
            )
        };
        let mut all_args: Vec<&HirExpr> =
            Vec::with_capacity(args.len() + usize::from(receiver.is_some()));
        if let Some(r) = receiver {
            all_args.push(r);
        }
        all_args.extend(args.iter());
        let margs: Vec<Operand> = all_args
            .iter()
            .zip(ptys.iter())
            .map(|(a, &pt)| self.lower_arg_for_param(a, pt))
            .collect();
        let call_ret_ty = if is_async {
            self.mono.program.types.intern(MirTy::Future(ret_ty))
        } else {
            ret_ty
        };
        let diverges = self.mono.program.types.is_never(call_ret_ty);
        let dest = self.alloc_temp(call_ret_ty, span);
        let next = (!diverges).then(|| self.new_block());
        self.terminate(
            TerminatorKind::Call {
                func: Callee::Direct(fid),
                args: margs,
                destination: Place::local(dest),
                target: next,
            },
            span,
        );
        if let Some(nb) = next {
            self.switch_to(nb);
            self.mark_init(dest, span);
            (
                self.read_place(Place::local(dest), call_ret_ty, span),
                call_ret_ty,
            )
        } else {
            (
                Operand::Constant(MirConst {
                    ty: self.mono.never_ty,
                    value: MirConstVal::Unit,
                }),
                self.mono.never_ty,
            )
        }
    }

    fn lower_indirect_call(
        &mut self,
        callee: &HirExpr,
        args: &[HirExpr],
        expr_ty: HirTyId,
        span: Span,
    ) -> (Operand, MirTyId) {
        // Check if `callee` is a concrete closure (with or without captures).
        if let Some((place, pty)) = self.lower_place(callee)
            && let MirTy::Closure(cid) = self.mono.program.types.get(pty).clone()
        {
            let cl = self.mono.program.types.closure(cid).clone();
            let mut margs = Vec::new();
            if !cl.env_fields.is_empty() {
                let env_ref_ty = self.mono.intern_ref(pty, true);
                let rtmp = self.alloc_temp(env_ref_ty, callee.span);
                // Ensure closure local can be borrowed mutably when invoked.
                if let Some(decl) = self.locals.get_mut(place.local.0 as usize) {
                    decl.mutable = true;
                }
                self.emit_assign_local(
                    rtmp,
                    Rvalue::Ref {
                        mutable: true,
                        place,
                    },
                    callee.span,
                );
                margs.push(Operand::Move(Place::local(rtmp)));
            }
            for (a, &pt) in args.iter().zip(cl.param_tys.iter()) {
                margs.push(self.lower_arg_for_param(a, pt));
            }
            let dest = self.alloc_temp(cl.ret_ty, span);
            let next = self.new_block();
            self.terminate(
                TerminatorKind::Call {
                    func: Callee::Direct(cl.call_fn),
                    args: margs,
                    destination: Place::local(dest),
                    target: Some(next),
                },
                span,
            );
            self.switch_to(next);
            self.mark_init(dest, span);
            return (
                self.read_place(Place::local(dest), cl.ret_ty, span),
                cl.ret_ty,
            );
        }
        let (cop, cty) = self.lower_expr(callee, None);
        if let MirTy::Closure(cid) = self.mono.program.types.get(cty).clone() {
            let cl = self.mono.program.types.closure(cid).clone();
            let tmp_cl = self.alloc_temp(cty, callee.span);
            self.emit_assign_local(tmp_cl, Rvalue::Use(cop), callee.span);
            let mut margs = Vec::new();
            if !cl.env_fields.is_empty() {
                let env_ref_ty = self.mono.intern_ref(cty, true);
                let rtmp = self.alloc_temp(env_ref_ty, callee.span);
                self.emit_assign_local(
                    rtmp,
                    Rvalue::Ref {
                        mutable: true,
                        place: Place::local(tmp_cl),
                    },
                    callee.span,
                );
                margs.push(Operand::Move(Place::local(rtmp)));
            }
            for (a, &pt) in args.iter().zip(cl.param_tys.iter()) {
                margs.push(self.lower_arg_for_param(a, pt));
            }
            let dest = self.alloc_temp(cl.ret_ty, span);
            let next = self.new_block();
            self.terminate(
                TerminatorKind::Call {
                    func: Callee::Direct(cl.call_fn),
                    args: margs,
                    destination: Place::local(dest),
                    target: Some(next),
                },
                span,
            );
            self.switch_to(next);
            self.mark_init(dest, span);
            return (
                self.read_place(Place::local(dest), cl.ret_ty, span),
                cl.ret_ty,
            );
        }
        let (ptys, ret_ty) = match self.mono.program.types.get(cty).clone() {
            MirTy::FnPtr { params, ret } => (params, ret),
            _ => (Vec::new(), self.mono_ty(expr_ty, span)),
        };
        let margs: Vec<Operand> = args
            .iter()
            .zip(ptys.iter())
            .map(|(a, &pt)| self.lower_arg_for_param(a, pt))
            .collect();
        let dest = self.alloc_temp(ret_ty, span);
        let next = self.new_block();
        self.terminate(
            TerminatorKind::Call {
                func: Callee::Indirect(cop),
                args: margs,
                destination: Place::local(dest),
                target: Some(next),
            },
            span,
        );
        self.switch_to(next);
        self.mark_init(dest, span);
        (self.read_place(Place::local(dest), ret_ty, span), ret_ty)
    }

    /// Lowers one expression into a fresh temporary so UI runtime ops always
    /// receive addressable places (state writes take `&value`, closures are
    /// bound before thunk construction).
    fn lower_ui_operand(&mut self, e: &HirExpr) -> Operand {
        let (op, ty) = self.lower_expr(e, None);
        let tmp = self.alloc_temp(ty, e.span);
        self.emit_assign_local(tmp, Rvalue::Use(op), e.span);
        self.read_place(Place::local(tmp), ty, e.span)
    }

    /// [`Self::lower_ui_operand`] over a whole argument list, in order.
    fn lower_ui_args(&mut self, args: &[HirExpr]) -> Vec<Operand> {
        args.iter().map(|a| self.lower_ui_operand(a)).collect()
    }

    fn lower_builtin_fn(
        &mut self,
        path: &str,
        args: &[HirExpr],
        expr_ty: HirTyId,
        span: Span,
    ) -> (Operand, MirTyId) {
        let ret_ty = self.mono_ty(expr_ty, span);
        match path {
            // `ui::__state_slot::<T>(__ctx, ord, || init)` → `State<T>` (§9.3.1).
            "ui::__state_slot" => {
                let ops = self.lower_ui_args(args);
                (
                    self.emit_rt_call(RuntimeOp::UiStateSlot, ops, ret_ty, span),
                    ret_ty,
                )
            }
            // `ui::__hook_{mount,update,unmount}(__ctx, closure)` (§9.3.1).
            "ui::__hook_mount" | "ui::__hook_update" | "ui::__hook_unmount" => {
                let kind = match path {
                    "ui::__hook_mount" => 0u8,
                    "ui::__hook_update" => 1u8,
                    _ => 2u8,
                };
                let ops = self.lower_ui_args(args);
                (
                    self.emit_rt_call(RuntimeOp::UiHook { kind }, ops, ret_ty, span),
                    ret_ty,
                )
            }
            // `ui::__spawn(__ctx, future)` (9B.5b): `ui::spawn(f)` inside a
            // component body, rewritten by HIR lowering (UI_LANGUAGE §7.4).
            // Vehicle 2 (PD-34): an async-block direct argument is framed.
            "ui::__spawn" => {
                self.spawn_arg_depth += 1;
                let ops = self.lower_ui_args(args);
                self.spawn_arg_depth -= 1;
                (
                    self.emit_rt_call(RuntimeOp::UiSpawn, ops, ret_ty, span),
                    ret_ty,
                )
            }
            // `nxr_async::sleep(duration)` (async fn; ADR-0055,
            // 13C-pending-future-impl-1 scope only): suspending timer child.
            "nxr_async::sleep" => {
                let ops = self.lower_ui_args(args);
                (
                    self.emit_rt_call(RuntimeOp::Timer, ops, ret_ty, span),
                    ret_ty,
                )
            }
            // Builtin element call head `K(__cσ, props…)` (§4.7/§9.3.2).
            p if p.starts_with("ui::") && is_builtin_element(&p["ui::".len()..]) => {
                let ops = self.lower_ui_args(args);
                let name = p["ui::".len()..].to_string();
                (
                    self.emit_rt_call(RuntimeOp::UiElement { name }, ops, ret_ty, span),
                    ret_ty,
                )
            }
            "std::console::print" => {
                let Some(arg) = args.first() else {
                    return self.unit_op();
                };
                // Lower without moving `String` (borrow as `str`).
                let arg_raw_ty = self.mono_ty(arg.ty, arg.span);
                let (op, val_ty) = match self.mono.program.types.get(arg_raw_ty).clone() {
                    MirTy::String => (
                        self.lower_arg_for_param(arg, self.mono.str_ty),
                        self.mono.str_ty,
                    ),
                    MirTy::Ref(i) | MirTy::MutRef(i)
                        if self.mono.program.types.get(i) == &MirTy::String =>
                    {
                        (
                            self.lower_arg_for_param(arg, self.mono.str_ty),
                            self.mono.str_ty,
                        )
                    }
                    _ => {
                        let (o, t) = self.lower_expr(arg, None);
                        self.auto_deref_value(o, t, arg.span)
                    }
                };
                let io_err = self.mono.mono_adt(DEF_IO_ERROR, Vec::new(), self.depth);
                let io_err_ty = self.mono.program.types.intern(MirTy::Adt(io_err));
                let res_ty = self
                    .mono
                    .intern_result(self.mono.unit_ty, io_err_ty, self.depth);
                let out = self.emit_rt_call(RuntimeOp::Print(val_ty), vec![op], res_ty, span);
                (out, res_ty)
            }
            "std::console::write" => {
                let op = self.lower_arg_for_param(&args[0], self.mono.str_ty);
                let io_err = self.mono.mono_adt(DEF_IO_ERROR, Vec::new(), self.depth);
                let io_err_ty = self.mono.program.types.intern(MirTy::Adt(io_err));
                let res_ty = self
                    .mono
                    .intern_result(self.mono.unit_ty, io_err_ty, self.depth);
                let out = self.emit_rt_call(RuntimeOp::WriteStr, vec![op], res_ty, span);
                (out, res_ty)
            }
            "std::panic" => {
                let msg = self.lower_arg_for_param(&args[0], self.mono.str_ty);
                self.terminate(TerminatorKind::Abort { msg }, span);
                (
                    Operand::Constant(MirConst {
                        ty: self.mono.never_ty,
                        value: MirConstVal::Unit,
                    }),
                    self.mono.never_ty,
                )
            }
            "std::assert" => {
                let (co, ct) = self.lower_expr(&args[0], Some(self.mono.bool_ty));
                let cv = self.coerce_operand(co, ct, self.mono.bool_ty, args[0].span);
                let next = self.new_block();
                self.terminate(
                    TerminatorKind::Assert {
                        cond: cv,
                        expected: true,
                        msg: AssertMessage::UserAssert,
                        target: next,
                    },
                    span,
                );
                self.switch_to(next);
                self.unit_op()
            }
            "std::memory::split_at_mut" => {
                let (so, st) = self.lower_expr(&args[0], None);
                let elem = match self.mono.program.types.get(st).clone() {
                    MirTy::MutSlice(e) | MirTy::Slice(e) => e,
                    MirTy::Array(e, _) => e,
                    MirTy::MutRef(a) | MirTy::Ref(a) => match self.mono.program.types.get(a) {
                        MirTy::Array(e, _) => *e,
                        _ => self.mono.error_ty,
                    },
                    _ => self.mono.error_ty,
                };
                let ms_ty = self.mono.program.types.intern(MirTy::MutSlice(elem));
                let slice_op = self.coerce_operand(so, st, ms_ty, args[0].span);
                let at_op = self.lower_arg_for_param(&args[1], self.mono.usize_ty);
                let out = self.emit_rt_call(
                    RuntimeOp::SplitAtMut(elem),
                    vec![slice_op, at_op],
                    ret_ty,
                    span,
                );
                (out, ret_ty)
            }
            _ => {
                let feature =
                    if path.starts_with("nxr_async::") || path.starts_with("std::concurrency::") {
                        "nxr-async"
                    } else {
                        "nxr-sys"
                    };
                let out = self.emit_rt_call(
                    RuntimeOp::UnsupportedProfile {
                        feature: feature.into(),
                        symbol: path.into(),
                    },
                    Vec::new(),
                    ret_ty,
                    span,
                );
                (out, ret_ty)
            }
        }
    }

    /// ADR-0050 Decision 1 — mark the closure argument of a registered
    /// dispatch site so its by-value event parameter is recorded as an
    /// owned-at-entry MIR local by `lower_closure_body`. No-op for an
    /// unregistered callee. Behavior-preserving conversion of the ADR-0035
    /// name-match mechanism.
    fn mark_dispatch_site_closure(&mut self, site: (&str, &str), ops: &[Operand]) {
        let Some(&(_, _, closure_arg)) = DISPATCH_SITE_REGISTRY
            .iter()
            .find(|&&(o, n, _)| (o, n) == site)
        else {
            return;
        };
        if let Some(Operand::Copy(place) | Operand::Move(place)) = ops.get(closure_arg) {
            let closure_ty = self.compute_place_ty(place);
            if let MirTy::Closure(closure_id) = self.mono.program.types.get(closure_ty) {
                self.mono.dispatch_site_closures.insert(*closure_id);
            }
        }
    }

    fn lower_builtin_assoc(
        &mut self,
        owner: &str,
        name: &str,
        args: &[HirExpr],
        expr_ty: HirTyId,
        span: Span,
    ) -> (Operand, MirTyId) {
        let ret_ty = self.mono_ty(expr_ty, span);
        match (owner, name) {
            // `ui::Handler::new(closure)` (rule H) → `Handler<E>` (§9.3.1).
            // Dispatch-site marking goes through the registry; see
            // [`DISPATCH_SITE_REGISTRY`].
            ("Handler", "new") => {
                let ops = self.lower_ui_args(args);
                self.mark_dispatch_site_closure((owner, name), &ops);
                (
                    self.emit_rt_call(RuntimeOp::UiHandlerNew, ops, ret_ty, span),
                    ret_ty,
                )
            }
            // `ui::Handler::new_async(closure)` (rule H, async form;
            // ADR-0056, 13C-pending-future-impl-2): same shape as `new`, but
            // the erased entry spawns the handler frame on the owning
            // instance's task scope instead of calling it inline.
            ("Handler", "new_async") => {
                self.rule_h_depth += 1;
                let ops = self.lower_ui_args(args);
                self.rule_h_depth -= 1;
                self.mark_dispatch_site_closure((owner, name), &ops);
                (
                    self.emit_rt_call(RuntimeOp::UiHandlerNewAsync, ops, ret_ty, span),
                    ret_ty,
                )
            }
            // `ui::Key::none()/index(i)/from(K)` → the key constructors (§9.3.4).
            ("Key", "none") => (
                self.emit_rt_call(RuntimeOp::UiKeyNone, Vec::new(), ret_ty, span),
                ret_ty,
            ),
            ("Key", "index") => {
                let ops = self.lower_ui_args(args);
                (
                    self.emit_rt_call(RuntimeOp::UiKeyIndex, ops, ret_ty, span),
                    ret_ty,
                )
            }
            ("Key", "from") => {
                let arg_ty = self.mono_ty(args[0].ty, args[0].span);
                let base = {
                    let mut t = arg_ty;
                    while let MirTy::Ref(i) | MirTy::MutRef(i) = *self.mono.program.types.get(t) {
                        t = i;
                    }
                    t
                };
                let key_op = match self.mono.program.types.get(base) {
                    MirTy::I8
                    | MirTy::I16
                    | MirTy::I32
                    | MirTy::I64
                    | MirTy::I128
                    | MirTy::Isize
                    | MirTy::U8
                    | MirTy::U16
                    | MirTy::U32
                    | MirTy::U64
                    | MirTy::U128
                    | MirTy::Usize => RuntimeOp::UiKeyFromI64,
                    MirTy::Str | MirTy::String => RuntimeOp::UiKeyFromStr,
                    _ => RuntimeOp::UnsupportedProfile {
                        feature: "nxr-sys".into(),
                        symbol: format!("{owner}::{name}"),
                    },
                };
                let ops = self.lower_ui_args(args);
                (self.emit_rt_call(key_op, ops, ret_ty, span), ret_ty)
            }
            ("String", "new") => {
                let out = self.emit_rt_call(RuntimeOp::StringNew, Vec::new(), ret_ty, span);
                (out, ret_ty)
            }
            ("String", "from") => {
                let s = self.lower_arg_for_param(&args[0], self.mono.str_ty);
                let out = self.emit_rt_call(RuntimeOp::StringFromStr, vec![s], ret_ty, span);
                (out, ret_ty)
            }
            ("Vec", "new") => {
                let elem = match self.mono.program.types.get(ret_ty).clone() {
                    MirTy::Vec(e) => e,
                    _ => self.mono.error_ty,
                };
                let out = self.emit_rt_call(RuntimeOp::VecNew(elem), Vec::new(), ret_ty, span);
                (out, ret_ty)
            }
            ("Box", "new") => {
                let elem = match self.mono.program.types.get(ret_ty).clone() {
                    MirTy::Box(e) => e,
                    _ => self.mono.error_ty,
                };
                let (vo, vt) = self.lower_expr(&args[0], Some(elem));
                let v = self.coerce_operand(vo, vt, elem, args[0].span);
                let out = self.emit_rt_call(RuntimeOp::BoxNew(elem), vec![v], ret_ty, span);
                (out, ret_ty)
            }
            ("Shared", "new") => {
                let elem = match self.mono.program.types.get(ret_ty).clone() {
                    MirTy::Shared(e) => e,
                    _ => self.mono.error_ty,
                };
                let (vo, vt) = self.lower_expr(&args[0], Some(elem));
                let v = self.coerce_operand(vo, vt, elem, args[0].span);
                let out = self.emit_rt_call(RuntimeOp::SharedNew(elem), vec![v], ret_ty, span);
                (out, ret_ty)
            }
            ("Mutex", "new") => {
                let elem = match self.mono.program.types.get(ret_ty).clone() {
                    MirTy::Mutex(e) => e,
                    _ => self.mono.error_ty,
                };
                let (vo, vt) = self.lower_expr(&args[0], Some(elem));
                let v = self.coerce_operand(vo, vt, elem, args[0].span);
                let out = self.emit_rt_call(RuntimeOp::MutexNew(elem), vec![v], ret_ty, span);
                (out, ret_ty)
            }
            (_, "try_from") => {
                let dst = match self.mono.program.types.get(ret_ty).clone() {
                    MirTy::Adt(id) => self
                        .mono
                        .program
                        .types
                        .adt(id)
                        .variants
                        .first()
                        .and_then(|v| v.fields.first().copied())
                        .unwrap_or(self.mono.error_ty),
                    _ => self.mono.error_ty,
                };
                let (vo, vt) = self.lower_expr(&args[0], None);
                let (v, src) = self.auto_deref_value(vo, vt, args[0].span);
                let tfe = self
                    .mono
                    .mono_adt(DEF_TRY_FROM_ERROR, Vec::new(), self.depth);
                let tfe_ty = self.mono.program.types.intern(MirTy::Adt(tfe));
                let res_ty = self.mono.intern_result(dst, tfe_ty, self.depth);
                let out =
                    self.emit_rt_call(RuntimeOp::IntTryFrom { src, dst }, vec![v], res_ty, span);
                (out, res_ty)
            }
            // `Duration::from_millis(u64) -> Duration` (std::time; ADR-0055,
            // 13C-pending-future-impl-1): materializes the `u64` millisecond
            // payload directly — no allocation, no drop glue. When the call
            // appears in argument position of a Borrow parameter, sema
            // auto-borrows the result expression (`expr_ty` becomes
            // `&Duration`); the payload itself is produced by value and the
            // caller's borrow machinery (`coerce_operand`) materializes the
            // reference, so the runtime op always writes a value-typed
            // destination.
            ("Duration", "from_millis") => {
                let ops = self.lower_ui_args(args);
                let val_ty = match self.mono.program.types.get(ret_ty).clone() {
                    MirTy::Ref(inner) | MirTy::MutRef(inner) => inner,
                    _ => ret_ty,
                };
                (
                    self.emit_rt_call(RuntimeOp::DurationFromMillis, ops, val_ty, span),
                    val_ty,
                )
            }
            _ => {
                let out = self.emit_rt_call(
                    RuntimeOp::UnsupportedProfile {
                        feature: "nxr-async".into(),
                        symbol: format!("{owner}::{name}"),
                    },
                    Vec::new(),
                    ret_ty,
                    span,
                );
                (out, ret_ty)
            }
        }
    }

    fn lower_builtin_method(
        &mut self,
        owner: &str,
        name: &str,
        receiver: &HirExpr,
        args: &[HirExpr],
        expr_ty: HirTyId,
        span: Span,
    ) -> (Operand, MirTyId) {
        let ret_ty = self.mono_ty(expr_ty, span);
        match (owner, name) {
            // Handler::call borrows the opaque handle and takes one event value.
            ("Handler", "call") => {
                let handler_ty = self.mono_ty(receiver.ty, receiver.span);
                let handler_ref_ty = self.mono.intern_ref(handler_ty, false);
                let handler = self.lower_arg_for_param(receiver, handler_ref_ty);
                let event_ty = self.mono_ty(args[0].ty, args[0].span);
                let event = self.lower_arg_for_param(&args[0], event_ty);
                let out = self.emit_rt_call(
                    RuntimeOp::UiHandlerCall { event: event_ty },
                    vec![handler, event],
                    ret_ty,
                    span,
                );
                (out, ret_ty)
            }
            // `Handler::clone()` (builtin `.clone()`, owner `""`) → one retained
            // reference to the same erased handle (ADR-0020). Other receivers keep
            // the existing unsupported-profile path below.
            ("", "clone") if self.is_handler_ty(receiver.ty, receiver.span) => {
                let mono_recv = self.mono_ty(receiver.ty, receiver.span);
                let handler_ty = self.unwrap_ref_ty(mono_recv);
                let handler_ref_ty = self.mono.intern_ref(handler_ty, false);
                let handler = self.lower_arg_for_param(receiver, handler_ref_ty);
                let out = self.emit_rt_call(RuntimeOp::UiHandlerClone, vec![handler], ret_ty, span);
                (out, ret_ty)
            }
            // The builtin method metadata names ordinary Clone with an empty
            // owner. Route Shared by concrete receiver type to its existing
            // reference-counted clone operation before the ordinary allowlist.
            ("", "clone") if self.is_shared_ty(receiver.ty, receiver.span) => {
                let (place, pty) = self.lower_place_or_temp(receiver);
                let shared_ty = self.unwrap_ref_ty(pty);
                let elem = match self.mono.program.types.get(shared_ty).clone() {
                    MirTy::Shared(elem) => elem,
                    _ => self.mono.error_ty,
                };
                let shared_ref_ty = self.mono.intern_ref(shared_ty, false);
                let source = self.borrow_place(place, pty, false, shared_ref_ty, receiver.span);
                let out =
                    self.emit_rt_call(RuntimeOp::SharedClone(elem), vec![source], shared_ty, span);
                (out, shared_ty)
            }
            // Ordinary builtin clone borrows its source and initializes a
            // fresh result. Keep this allowlist narrower than sema's Clone
            // recognition; unsupported roots/children retain the existing
            // E0801 UnsupportedProfile path below.
            ("", "clone") => {
                let mono_recv = self.mono_ty(receiver.ty, receiver.span);
                let clone_ty = self.unwrap_ref_ty(mono_recv);
                if self.ordinary_clone_root_supported(clone_ty) {
                    let source_ref_ty = self.mono.intern_ref(clone_ty, false);
                    let source = self.lower_arg_for_param(receiver, source_ref_ty);
                    let out = self.emit_rt_call(
                        RuntimeOp::OrdinaryClone { ty: clone_ty },
                        vec![source],
                        clone_ty,
                        span,
                    );
                    (out, clone_ty)
                } else {
                    let out = self.emit_rt_call(
                        RuntimeOp::UnsupportedProfile {
                            feature: "nxr-async".into(),
                            symbol: format!("{owner}::{name}"),
                        },
                        Vec::new(),
                        ret_ty,
                        span,
                    );
                    (out, ret_ty)
                }
            }
            // `Context::child(slot, key)` / `Context::keyed(key)` → frames (§9.3.3).
            ("Context", "child") => {
                let mut ops = vec![self.lower_ui_operand(receiver)];
                ops.extend(self.lower_ui_args(args));
                (
                    self.emit_rt_call(RuntimeOp::UiContextChild, ops, ret_ty, span),
                    ret_ty,
                )
            }
            ("Context", "keyed") => {
                let mut ops = vec![self.lower_ui_operand(receiver)];
                ops.extend(self.lower_ui_args(args));
                (
                    self.emit_rt_call(RuntimeOp::UiContextKeyed, ops, ret_ty, span),
                    ret_ty,
                )
            }
            // `State::get()` → read; `State::set(v)` → write (§9.3.5).
            // The read produces the payload `T`. When the call is itself a
            // `borrow` argument, sema records the expression as `borrow T`;
            // the read still yields `T`, and the argument is materialized and
            // referenced at the call (9B.6b: this fixes `f(s.get())`).
            ("State", "get") => {
                let value_ty = self.state_value_ty(ret_ty);
                let ops = vec![self.lower_ui_operand(receiver)];
                (
                    self.emit_rt_call(RuntimeOp::UiStateGet, ops, value_ty, span),
                    value_ty,
                )
            }
            // `State::get_clone()` returns the payload type `T`, so the
            // monomorphized return type is both the slot payload and the
            // destination type. Keep both in the op so codegen can check the
            // invariant instead of inferring it from an unrelated argument.
            ("State", "get_clone") => {
                let value_ty = self.state_value_ty(ret_ty);
                let ops = vec![self.lower_ui_operand(receiver)];
                let out = self.emit_rt_call(
                    RuntimeOp::UiStateGetClone {
                        slot: value_ty,
                        dest_type: value_ty,
                    },
                    ops,
                    value_ty,
                    span,
                );
                (out, value_ty)
            }
            ("State", "set") => {
                let mut ops = vec![self.lower_ui_operand(receiver)];
                ops.extend(self.lower_ui_args(args));
                let out = self.emit_rt_call(RuntimeOp::UiStateSet, ops, ret_ty, span);
                (out, ret_ty)
            }
            // `State::replace(v)` → read-then-write (`ret_ty` is the old
            // `T`; the argument is the new owned `T`). Copy-only in 9B.1a
            // (docs/ui/STATE_MODEL.md §3.1–3.2).
            ("State", "replace") => {
                let value_ty = self.state_value_ty(ret_ty);
                let mut ops = vec![self.lower_ui_operand(receiver)];
                ops.extend(self.lower_ui_args(args));
                let out = self.emit_rt_call(RuntimeOp::UiStateReplace, ops, value_ty, span);
                (out, value_ty)
            }
            // `State::with(f)` → a synchronous typed closure adapter.  The
            // closure value is materialized by `lower_ui_operand`, just like
            // handler/hook closures; its `ClosureDef` retains the concrete
            // parameter and result types needed by C codegen.
            ("State", op @ ("with" | "update")) => {
                let mut ops = vec![self.lower_ui_operand(receiver)];
                ops.extend(self.lower_ui_args(args));
                let closure_ty = match ops.get(1) {
                    Some(Operand::Copy(place)) | Some(Operand::Move(place)) => {
                        self.compute_place_ty(place)
                    }
                    Some(Operand::Constant(c)) => c.ty,
                    None => self.mono.error_ty,
                };
                // Frozen sema guarantees the closure shape.  Carry
                // the payload type explicitly in the runtime op so codegen
                // does not confuse it with the result type `R`.
                let slot_ty = match self.mono.program.types.get(closure_ty).clone() {
                    MirTy::Closure(cid) => {
                        let cl = self.mono.program.types.closure(cid).clone();
                        match cl.param_tys.as_slice() {
                            [param] => match self.mono.program.types.get(*param).clone() {
                                MirTy::MutRef(inner) if op == "update" => inner,
                                MirTy::Ref(inner) => inner,
                                _ => self.mono.error_ty,
                            },
                            _ => self.mono.error_ty,
                        }
                    }
                    _ => self.mono.error_ty,
                };
                let out = self.emit_rt_call(
                    if op == "update" {
                        RuntimeOp::UiStateUpdate {
                            slot: slot_ty,
                            closure: closure_ty,
                        }
                    } else {
                        RuntimeOp::UiStateWith {
                            slot: slot_ty,
                            closure: closure_ty,
                            dest_type: ret_ty,
                        }
                    },
                    ops,
                    ret_ty,
                    span,
                );
                (out, ret_ty)
            }
            ("String", "len_bytes") => {
                let st = self.mono.program.types.intern(MirTy::String);
                let rt = self.mono.intern_ref(st, false);
                let r = self.lower_arg_for_param(receiver, rt);
                (
                    self.emit_rt_call(RuntimeOp::StringLenBytes, vec![r], self.mono.usize_ty, span),
                    self.mono.usize_ty,
                )
            }
            ("String", "is_empty") => {
                let st = self.mono.program.types.intern(MirTy::String);
                let rt = self.mono.intern_ref(st, false);
                let r = self.lower_arg_for_param(receiver, rt);
                (
                    self.emit_rt_call(RuntimeOp::StringIsEmpty, vec![r], self.mono.bool_ty, span),
                    self.mono.bool_ty,
                )
            }
            ("String", "as_str") => {
                let st = self.mono.program.types.intern(MirTy::String);
                let rt = self.mono.intern_ref(st, false);
                let r = self.lower_arg_for_param(receiver, rt);
                (
                    self.emit_rt_call(RuntimeOp::StringAsStr, vec![r], self.mono.str_ty, span),
                    self.mono.str_ty,
                )
            }
            ("String", "push_str") => {
                let st = self.mono.program.types.intern(MirTy::String);
                let rt = self.mono.intern_ref(st, true);
                let r = self.lower_arg_for_param(receiver, rt);
                let a = self.lower_arg_for_param(&args[0], self.mono.str_ty);
                let _ = self.emit_rt_call(
                    RuntimeOp::StringPushStr,
                    vec![r, a],
                    self.mono.unit_ty,
                    span,
                );
                self.unit_op()
            }
            ("str", "len_bytes") => {
                let r = self.lower_arg_for_param(receiver, self.mono.str_ty);
                (
                    self.emit_rt_call(RuntimeOp::StrLenBytes, vec![r], self.mono.usize_ty, span),
                    self.mono.usize_ty,
                )
            }
            ("str", "is_empty") => {
                let r = self.lower_arg_for_param(receiver, self.mono.str_ty);
                (
                    self.emit_rt_call(RuntimeOp::StrIsEmpty, vec![r], self.mono.bool_ty, span),
                    self.mono.bool_ty,
                )
            }
            ("str", "contains") => {
                let r = self.lower_arg_for_param(receiver, self.mono.str_ty);
                let a = self.lower_arg_for_param(&args[0], self.mono.str_ty);
                (
                    self.emit_rt_call(RuntimeOp::StrContains, vec![r, a], self.mono.bool_ty, span),
                    self.mono.bool_ty,
                )
            }
            ("str", "starts_with") => {
                let r = self.lower_arg_for_param(receiver, self.mono.str_ty);
                let a = self.lower_arg_for_param(&args[0], self.mono.str_ty);
                (
                    self.emit_rt_call(
                        RuntimeOp::StrStartsWith,
                        vec![r, a],
                        self.mono.bool_ty,
                        span,
                    ),
                    self.mono.bool_ty,
                )
            }
            (_, "to_string") => {
                let st = self.mono.program.types.intern(MirTy::String);
                if owner == "String" {
                    let s = self.lower_arg_for_param(receiver, self.mono.str_ty);
                    return (
                        self.emit_rt_call(RuntimeOp::StringFromStr, vec![s], st, span),
                        st,
                    );
                }
                let (o, t) = self.lower_expr(receiver, None);
                let (v, vt) = self.auto_deref_value(o, t, receiver.span);
                (
                    self.emit_rt_call(RuntimeOp::ToString(vt), vec![v], st, span),
                    st,
                )
            }
            ("Option", "is_some") | ("Option", "is_none") => {
                let (mut place, mut pty) = self.lower_place_or_temp(receiver);
                while matches!(
                    self.mono.program.types.get(pty),
                    MirTy::Ref(_) | MirTy::MutRef(_)
                ) {
                    place.projections.push(Projection::Deref);
                    pty = self.compute_place_ty(&place);
                }
                let discr = self.alloc_temp(self.mono.u32_ty, span);
                self.emit_assign_local(discr, Rvalue::Discriminant(place), span);
                let want = if name == "is_some" { 1i128 } else { 0i128 };
                let out = self.alloc_temp(self.mono.bool_ty, span);
                self.emit_assign_local(
                    out,
                    Rvalue::BinaryOp(
                        MirBinaryOp::Eq,
                        Operand::Copy(Place::local(discr)),
                        Operand::Constant(MirConst {
                            ty: self.mono.u32_ty,
                            value: MirConstVal::Int(want),
                        }),
                    ),
                    span,
                );
                (Operand::Copy(Place::local(out)), self.mono.bool_ty)
            }
            ("Result", "is_ok") | ("Result", "is_err") => {
                let (mut place, mut pty) = self.lower_place_or_temp(receiver);
                while matches!(
                    self.mono.program.types.get(pty),
                    MirTy::Ref(_) | MirTy::MutRef(_)
                ) {
                    place.projections.push(Projection::Deref);
                    pty = self.compute_place_ty(&place);
                }
                let discr = self.alloc_temp(self.mono.u32_ty, span);
                self.emit_assign_local(discr, Rvalue::Discriminant(place), span);
                let want = if name == "is_ok" { 0i128 } else { 1i128 };
                let out = self.alloc_temp(self.mono.bool_ty, span);
                self.emit_assign_local(
                    out,
                    Rvalue::BinaryOp(
                        MirBinaryOp::Eq,
                        Operand::Copy(Place::local(discr)),
                        Operand::Constant(MirConst {
                            ty: self.mono.u32_ty,
                            value: MirConstVal::Int(want),
                        }),
                    ),
                    span,
                );
                (Operand::Copy(Place::local(out)), self.mono.bool_ty)
            }
            ("Result", "ok") | ("Result", "err") => {
                let want_var = if name == "ok" { 0usize } else { 1usize };
                let (mut rplace, mut rt) = self.lower_place_or_temp(receiver);
                while matches!(
                    self.mono.program.types.get(rt),
                    MirTy::Ref(_) | MirTy::MutRef(_)
                ) {
                    rplace.projections.push(Projection::Deref);
                    rt = self.compute_place_ty(&rplace);
                }
                let discr = self.alloc_temp(self.mono.u32_ty, span);
                self.emit_assign_local(discr, Rvalue::Discriminant(rplace.clone()), span);
                let opt_adt = match self.mono.program.types.get(ret_ty) {
                    MirTy::Adt(id) => *id,
                    _ => self
                        .mono
                        .mono_adt(DEF_OPTION, vec![self.mono.unit_ty], self.depth),
                };
                let payload_ty = self
                    .mono
                    .program
                    .types
                    .adt(opt_adt)
                    .variants
                    .get(1)
                    .and_then(|v| v.fields.first().copied())
                    .unwrap_or(self.mono.unit_ty);
                let out = self.alloc_temp(ret_ty, span);
                let some_bb = self.new_block();
                let none_bb = self.new_block();
                let join_bb = self.new_block();
                self.terminate(
                    TerminatorKind::SwitchInt {
                        discr: Operand::Copy(Place::local(discr)),
                        targets: vec![(want_var as u128, some_bb)],
                        otherwise: none_bb,
                    },
                    span,
                );
                self.switch_to(some_bb);
                let fp = rplace.project(Projection::VariantField {
                    variant: want_var,
                    field: 0,
                    ty: payload_ty,
                });
                let pv = self.read_place(fp, payload_ty, span);
                self.emit_assign_local(
                    out,
                    Rvalue::Aggregate(AggregateKind::EnumVariant(opt_adt, 1), vec![pv]),
                    span,
                );
                self.terminate(TerminatorKind::Goto { target: join_bb }, span);
                self.switch_to(none_bb);
                self.emit_assign_local(
                    out,
                    Rvalue::Aggregate(AggregateKind::EnumVariant(opt_adt, 0), Vec::new()),
                    span,
                );
                self.terminate(TerminatorKind::Goto { target: join_bb }, span);
                self.switch_to(join_bb);
                self.init_state[out.0 as usize] = LocalInit::Init;
                (self.read_place(Place::local(out), ret_ty, span), ret_ty)
            }
            ("Vec", "push") => {
                let (place, pty) = self.lower_place_or_temp(receiver);
                let vec_ty = self.unwrap_ref_ty(pty);
                let elem = match self.mono.program.types.get(vec_ty).clone() {
                    MirTy::Vec(e) => e,
                    _ => self.mono.error_ty,
                };
                let ref_v = self.mono.intern_ref(vec_ty, true);
                let r = self.borrow_place(place, pty, true, ref_v, receiver.span);
                let (vo, vt) = self.lower_expr(&args[0], Some(elem));
                let v = self.coerce_operand(vo, vt, elem, args[0].span);
                let _ = self.emit_rt_call(
                    RuntimeOp::VecPush(elem),
                    vec![r, v],
                    self.mono.unit_ty,
                    span,
                );
                self.unit_op()
            }
            ("Vec", "pop") => {
                let (place, pty) = self.lower_place_or_temp(receiver);
                let vec_ty = self.unwrap_ref_ty(pty);
                let elem = match self.mono.program.types.get(vec_ty).clone() {
                    MirTy::Vec(e) => e,
                    _ => self.mono.error_ty,
                };
                let ref_v = self.mono.intern_ref(vec_ty, true);
                let r = self.borrow_place(place, pty, true, ref_v, receiver.span);
                let opt_ty = self.mono.intern_option(elem, self.depth);
                (
                    self.emit_rt_call(RuntimeOp::VecPop(elem), vec![r], opt_ty, span),
                    opt_ty,
                )
            }
            ("Vec", "len") | ("Array", "len") | ("Slice", "len") => {
                let (mut place, mut pty) = self.lower_place_or_temp(receiver);
                while matches!(
                    self.mono.program.types.get(pty),
                    MirTy::Ref(_) | MirTy::MutRef(_)
                ) {
                    place.projections.push(Projection::Deref);
                    pty = self.compute_place_ty(&place);
                }
                let out = self.alloc_temp(self.mono.usize_ty, span);
                self.emit_assign_local(out, Rvalue::Len(place), span);
                (Operand::Copy(Place::local(out)), self.mono.usize_ty)
            }
            ("Vec", "is_empty") | ("Array", "is_empty") | ("Slice", "is_empty") => {
                let (mut place, mut pty) = self.lower_place_or_temp(receiver);
                while matches!(
                    self.mono.program.types.get(pty),
                    MirTy::Ref(_) | MirTy::MutRef(_)
                ) {
                    place.projections.push(Projection::Deref);
                    pty = self.compute_place_ty(&place);
                }
                let len = self.alloc_temp(self.mono.usize_ty, span);
                self.emit_assign_local(len, Rvalue::Len(place), span);
                let out = self.alloc_temp(self.mono.bool_ty, span);
                self.emit_assign_local(
                    out,
                    Rvalue::BinaryOp(
                        MirBinaryOp::Eq,
                        Operand::Copy(Place::local(len)),
                        Operand::Constant(MirConst {
                            ty: self.mono.usize_ty,
                            value: MirConstVal::Int(0),
                        }),
                    ),
                    span,
                );
                (Operand::Copy(Place::local(out)), self.mono.bool_ty)
            }
            ("Vec", "get") | ("Array", "get") | ("Slice", "get") => {
                let (mut place, mut pty) = self.lower_place_or_temp(receiver);
                while matches!(
                    self.mono.program.types.get(pty),
                    MirTy::Ref(_) | MirTy::MutRef(_)
                ) {
                    place.projections.push(Projection::Deref);
                    pty = self.compute_place_ty(&place);
                }
                let elem = match self.mono.program.types.get(pty).clone() {
                    MirTy::Array(e, _) | MirTy::Slice(e) | MirTy::MutSlice(e) | MirTy::Vec(e) => e,
                    _ => self.mono.error_ty,
                };
                let idx_op = self.lower_arg_for_param(&args[0], self.mono.usize_ty);
                let idx_l = self.alloc_temp(self.mono.usize_ty, span);
                self.emit_assign_local(idx_l, Rvalue::Use(idx_op), span);
                let len_l = self.alloc_temp(self.mono.usize_ty, span);
                self.emit_assign_local(len_l, Rvalue::Len(place.clone()), span);
                let in_b = self.alloc_temp(self.mono.bool_ty, span);
                self.emit_assign_local(
                    in_b,
                    Rvalue::BinaryOp(
                        MirBinaryOp::Lt,
                        Operand::Copy(Place::local(idx_l)),
                        Operand::Copy(Place::local(len_l)),
                    ),
                    span,
                );
                let ref_elem = self.mono.intern_ref(elem, false);
                let opt_ty = self.mono.intern_option(ref_elem, self.depth);
                let opt_adt = match self.mono.program.types.get(opt_ty) {
                    MirTy::Adt(id) => *id,
                    _ => unreachable!(),
                };
                let out = self.alloc_temp(opt_ty, span);
                let ok_bb = self.new_block();
                let none_bb = self.new_block();
                let join_bb = self.new_block();
                self.terminate(
                    TerminatorKind::SwitchInt {
                        discr: Operand::Copy(Place::local(in_b)),
                        targets: vec![(1, ok_bb)],
                        otherwise: none_bb,
                    },
                    span,
                );
                self.switch_to(ok_bb);
                let ep = place.project(Projection::Index(idx_l));
                let r = self.alloc_temp(ref_elem, span);
                self.emit_assign_local(
                    r,
                    Rvalue::Ref {
                        mutable: false,
                        place: ep,
                    },
                    span,
                );
                self.emit_assign_local(
                    out,
                    Rvalue::Aggregate(
                        AggregateKind::EnumVariant(opt_adt, 1),
                        vec![Operand::Copy(Place::local(r))],
                    ),
                    span,
                );
                self.terminate(TerminatorKind::Goto { target: join_bb }, span);
                self.switch_to(none_bb);
                self.emit_assign_local(
                    out,
                    Rvalue::Aggregate(AggregateKind::EnumVariant(opt_adt, 0), Vec::new()),
                    span,
                );
                self.terminate(TerminatorKind::Goto { target: join_bb }, span);
                self.switch_to(join_bb);
                self.init_state[out.0 as usize] = LocalInit::Init;
                (Operand::Copy(Place::local(out)), opt_ty)
            }
            ("Array", "first") | ("Slice", "first") => {
                let (mut place, mut pty) = self.lower_place_or_temp(receiver);
                while matches!(
                    self.mono.program.types.get(pty),
                    MirTy::Ref(_) | MirTy::MutRef(_)
                ) {
                    place.projections.push(Projection::Deref);
                    pty = self.compute_place_ty(&place);
                }
                let elem = match self.mono.program.types.get(pty).clone() {
                    MirTy::Array(e, _) | MirTy::Slice(e) | MirTy::MutSlice(e) => e,
                    _ => self.mono.error_ty,
                };
                let len_l = self.alloc_temp(self.mono.usize_ty, span);
                self.emit_assign_local(len_l, Rvalue::Len(place.clone()), span);
                let ok = self.alloc_temp(self.mono.bool_ty, span);
                self.emit_assign_local(
                    ok,
                    Rvalue::BinaryOp(
                        MirBinaryOp::Gt,
                        Operand::Copy(Place::local(len_l)),
                        Operand::Constant(MirConst {
                            ty: self.mono.usize_ty,
                            value: MirConstVal::Int(0),
                        }),
                    ),
                    span,
                );
                let ref_elem = self.mono.intern_ref(elem, false);
                let opt_ty = self.mono.intern_option(ref_elem, self.depth);
                let opt_adt = match self.mono.program.types.get(opt_ty) {
                    MirTy::Adt(id) => *id,
                    _ => unreachable!(),
                };
                let out = self.alloc_temp(opt_ty, span);
                let ok_bb = self.new_block();
                let none_bb = self.new_block();
                let join_bb = self.new_block();
                self.terminate(
                    TerminatorKind::SwitchInt {
                        discr: Operand::Copy(Place::local(ok)),
                        targets: vec![(1, ok_bb)],
                        otherwise: none_bb,
                    },
                    span,
                );
                self.switch_to(ok_bb);
                let z = self.alloc_temp(self.mono.usize_ty, span);
                self.emit_assign_local(
                    z,
                    Rvalue::Use(Operand::Constant(MirConst {
                        ty: self.mono.usize_ty,
                        value: MirConstVal::Int(0),
                    })),
                    span,
                );
                let r = self.alloc_temp(ref_elem, span);
                self.emit_assign_local(
                    r,
                    Rvalue::Ref {
                        mutable: false,
                        place: place.project(Projection::Index(z)),
                    },
                    span,
                );
                self.emit_assign_local(
                    out,
                    Rvalue::Aggregate(
                        AggregateKind::EnumVariant(opt_adt, 1),
                        vec![Operand::Copy(Place::local(r))],
                    ),
                    span,
                );
                self.terminate(TerminatorKind::Goto { target: join_bb }, span);
                self.switch_to(none_bb);
                self.emit_assign_local(
                    out,
                    Rvalue::Aggregate(AggregateKind::EnumVariant(opt_adt, 0), Vec::new()),
                    span,
                );
                self.terminate(TerminatorKind::Goto { target: join_bb }, span);
                self.switch_to(join_bb);
                self.init_state[out.0 as usize] = LocalInit::Init;
                (Operand::Copy(Place::local(out)), opt_ty)
            }
            ("Mutex", "lock") => {
                let (mut place, mut pty) = self.lower_place_or_temp(receiver);
                while matches!(
                    self.mono.program.types.get(pty),
                    MirTy::Ref(_) | MirTy::MutRef(_) | MirTy::Shared(_) | MirTy::Box(_)
                ) {
                    place.projections.push(Projection::Deref);
                    pty = self.compute_place_ty(&place);
                }
                let elem = match self.mono.program.types.get(pty).clone() {
                    MirTy::Mutex(e) => e,
                    _ => self.mono.error_ty,
                };
                let ref_m = self.mono.intern_ref(pty, false);
                let r = self.alloc_temp(ref_m, span);
                self.emit_assign_local(
                    r,
                    Rvalue::Ref {
                        mutable: false,
                        place,
                    },
                    span,
                );
                let guard_ty = self.mono.program.types.intern(MirTy::LockGuard(elem));
                (
                    self.emit_rt_call(
                        RuntimeOp::MutexLock(elem),
                        vec![Operand::Copy(Place::local(r))],
                        guard_ty,
                        span,
                    ),
                    guard_ty,
                )
            }
            ("LockGuard", "get_mut") => {
                let (place, pty) = self.lower_place_or_temp(receiver);
                let g_ty = self.unwrap_ref_ty(pty);
                let elem = match self.mono.program.types.get(g_ty).clone() {
                    MirTy::LockGuard(e) => e,
                    _ => self.mono.error_ty,
                };
                let ref_g = self.mono.intern_ref(g_ty, true);
                let r = self.borrow_place(place, pty, true, ref_g, receiver.span);
                let mr = self.mono.intern_ref(elem, true);
                (
                    self.emit_rt_call(RuntimeOp::LockGuardGetMut(elem), vec![r], mr, span),
                    mr,
                )
            }
            ("Shared", "clone") => {
                let (place, pty) = self.lower_place_or_temp(receiver);
                let s_ty = self.unwrap_ref_ty(pty);
                let elem = match self.mono.program.types.get(s_ty).clone() {
                    MirTy::Shared(e) => e,
                    _ => self.mono.error_ty,
                };
                let ref_s = self.mono.intern_ref(s_ty, false);
                let r = self.borrow_place(place, pty, false, ref_s, receiver.span);
                (
                    self.emit_rt_call(RuntimeOp::SharedClone(elem), vec![r], s_ty, span),
                    s_ty,
                )
            }
            _ => {
                let out = self.emit_rt_call(
                    RuntimeOp::UnsupportedProfile {
                        feature: "nxr-async".into(),
                        symbol: format!("{owner}::{name}"),
                    },
                    Vec::new(),
                    ret_ty,
                    span,
                );
                (out, ret_ty)
            }
        }
    }

    /// Whether an ordinary `.clone()` root is one of the bounded owned
    /// shapes authorized for P2. Children may be resource-free values or
    /// supported clone-glue shapes, but non-Copy enums and unsupported
    /// ownership wrappers stay fail-closed. Shared and Handler roots are
    /// handled by their existing dedicated paths before this predicate.
    fn ordinary_clone_root_supported(&self, ty: MirTyId) -> bool {
        let mut visiting = BTreeSet::new();
        match self.mono.program.types.get(ty).clone() {
            MirTy::String => true,
            MirTy::Vec(elem) | MirTy::Array(elem, _) => {
                self.ordinary_clone_child_supported(elem, &mut visiting)
            }
            MirTy::Tuple(fields) => fields
                .iter()
                .all(|&field| self.ordinary_clone_child_supported(field, &mut visiting)),
            MirTy::Adt(aid) => {
                let adt = self.mono.program.types.adt(aid);
                adt.kind == AdtKind::Struct
                    && adt.role != AdtRole::Opaque
                    && adt
                        .fields
                        .iter()
                        .all(|field| self.ordinary_clone_child_supported(field.ty, &mut visiting))
            }
            _ => false,
        }
    }

    /// Recursive child predicate for an allowlisted root. Copy values need no
    /// glue; owned aggregates recurse structurally. A visited monomorphization
    /// closes recursive Vec/struct shapes co-inductively, matching codegen's
    /// existing clone-glue support rule without broadening it.
    fn ordinary_clone_child_supported(
        &self,
        ty: MirTyId,
        visiting: &mut BTreeSet<MirTyId>,
    ) -> bool {
        let types = &self.mono.program.types;
        if matches!(types.get(ty), MirTy::Closure(_)) {
            return false;
        }
        if types.is_copy(ty) {
            return true;
        }
        if !visiting.insert(ty) {
            return true;
        }
        let supported = match types.get(ty).clone() {
            MirTy::String => true,
            MirTy::Vec(elem) | MirTy::Array(elem, _) => {
                self.ordinary_clone_child_supported(elem, visiting)
            }
            MirTy::Tuple(fields) => fields
                .iter()
                .all(|&field| self.ordinary_clone_child_supported(field, visiting)),
            MirTy::Adt(aid) => {
                let adt = types.adt(aid);
                if adt.role == AdtRole::Opaque
                    && adt.display_name.split('<').next() == Some("Handler")
                {
                    true
                } else {
                    adt.kind == AdtKind::Struct
                        && adt.role != AdtRole::Opaque
                        && adt
                            .fields
                            .iter()
                            .all(|field| self.ordinary_clone_child_supported(field.ty, visiting))
                }
            }
            _ => false,
        };
        visiting.remove(&ty);
        supported
    }

    /// True when `expr_ty` (through references) is the builtin Shared wrapper.
    fn is_shared_ty(&mut self, expr_ty: HirTyId, span: Span) -> bool {
        let mono = self.mono_ty(expr_ty, span);
        let base = self.unwrap_ref_ty(mono);
        matches!(self.mono.program.types.get(base), MirTy::Shared(_))
    }

    /// True when `expr_ty` (through references) is the opaque `ui::Handler<E>`
    /// ADT. Mirrors the codegen predicate `is_ui_handler_adt`.
    fn is_handler_ty(&mut self, expr_ty: HirTyId, span: Span) -> bool {
        let mono = self.mono_ty(expr_ty, span);
        let base = self.unwrap_ref_ty(mono);
        match self.mono.program.types.get(base) {
            MirTy::Adt(aid) => {
                let adt = self.mono.program.types.adt(*aid);
                adt.role == AdtRole::Opaque && adt.display_name.split('<').next() == Some("Handler")
            }
            _ => false,
        }
    }

    /// The payload `T` of a `State<T>` read. A `State` read as a `borrow`
    /// argument carries sema's `borrow T` type; the value itself is `T`.
    fn state_value_ty(&self, ty: MirTyId) -> MirTyId {
        match self.mono.program.types.get(ty) {
            MirTy::Ref(inner) => *inner,
            _ => ty,
        }
    }

    fn unwrap_ref_ty(&self, mut ty: MirTyId) -> MirTyId {
        while let MirTy::Ref(i) | MirTy::MutRef(i) = self.mono.program.types.get(ty) {
            ty = *i;
        }
        ty
    }
}

fn join_init(a: &[LocalInit], b: &[LocalInit]) -> Vec<LocalInit> {
    let len = a.len().max(b.len());
    let mut out = Vec::with_capacity(len);
    for i in 0..len {
        let la = a.get(i).copied().unwrap_or(LocalInit::Uninit);
        let lb = b.get(i).copied().unwrap_or(LocalInit::Uninit);
        out.push(la.join(lb));
    }
    out
}

fn sanitize_ident(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if c.is_ascii_alphanumeric() || c == '_' {
            out.push(c);
        } else {
            let _ = std::fmt::Write::write_fmt(&mut out, format_args!("u{:x}_", c as u32));
        }
    }
    if out.is_empty() || out.as_bytes()[0].is_ascii_digit() || is_c_keyword(&out) {
        out.insert_str(0, "n_");
    }
    out
}

fn sanitize_path(parts: &[String]) -> String {
    parts
        .iter()
        .map(|p| sanitize_ident(p))
        .collect::<Vec<_>>()
        .join("__")
}

fn is_c_keyword(s: &str) -> bool {
    matches!(
        s,
        "auto"
            | "break"
            | "case"
            | "char"
            | "const"
            | "continue"
            | "default"
            | "do"
            | "double"
            | "else"
            | "enum"
            | "extern"
            | "float"
            | "for"
            | "goto"
            | "if"
            | "inline"
            | "int"
            | "long"
            | "register"
            | "restrict"
            | "return"
            | "short"
            | "signed"
            | "sizeof"
            | "static"
            | "struct"
            | "switch"
            | "typedef"
            | "union"
            | "unsigned"
            | "void"
            | "volatile"
            | "while"
            | "_Alignas"
            | "_Alignof"
            | "_Atomic"
            | "_Bool"
            | "_Complex"
            | "_Generic"
            | "_Imaginary"
            | "_Noreturn"
            | "_Static_assert"
            | "_Thread_local"
            | "bool"
            | "true"
            | "false"
            | "NULL"
            | "errno"
            | "linux"
            | "unix"
            | "stdin"
            | "stdout"
            | "stderr"
    )
}

/// Builtin element kinds (docs/ui/UI_LANGUAGE.md §4.7): `ui::*` call heads
/// lowered directly to [`RuntimeOp::UiElement`] (never user components,
/// §9.1/§9.4).
const UI_BUILTIN_ELEMENTS: &[&str] = &[
    "Column",
    "Row",
    "Stack",
    "Scroll",
    "Fragment",
    "Spacer",
    "Text",
    "Button",
    "TextField",
    "Image",
];

/// Whether `name` (without the `ui::` prefix) is a builtin element call head.
fn is_builtin_element(name: &str) -> bool {
    UI_BUILTIN_ELEMENTS.contains(&name)
}
