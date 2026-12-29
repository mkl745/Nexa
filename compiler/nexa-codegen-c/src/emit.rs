//! Strict ISO C11 emitter (Backend 0) lowering a [`VerifiedMir`] program into a
//! single self-contained, warning-free (`-std=c11 -Wall -Wextra -Werror`),
//! zero-UB C11 translation unit embedding `runtime/nxr-core`.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;

use nexa_ast::ParamMode;
use nexa_codegen::{
    ArtifactKind, CodegenOptions, E_CODEGEN, E_UNSUPPORTED_PROFILE, OverflowMode,
    module_unavailable_message,
};
use nexa_diag::{Diagnostic, Diagnostics, Stage};
use nexa_mir::{
    AdtId, AdtKind, AdtRole, AggregateKind, AssertMessage, BlockId, Callee, CastKind, ClosureId,
    ExternId, Linkage, LocalId, MirBinaryOp, MirConst, MirConstVal, MirFn, MirFnId, MirProgram,
    MirTy, MirTyId, MirTypeArena, MirUnaryOp, Operand, Place, Projection, RuntimeOp, Rvalue,
    StatementKind, TerminatorKind, VerifiedMir, operand_ty, place_ty,
};
use nexa_sema::builtins::{
    DEF_LOCAL_CELL, DEF_LOCAL_SHARED, DEF_REF_CELL, DEF_UI_CONTEXT, DEF_UI_STATE, DEF_WEAK,
};
use nexa_source::{SourceMap, Span};

const NXR_CORE_H: &str = include_str!("../../../runtime/nxr-core/nxr_core.h");
const NXR_CORE_C: &str = include_str!("../../../runtime/nxr-core/nxr_core.c");
const NXR_UI_H: &str = include_str!("../../../runtime/nexa-ui/nxr_ui.h");
const NXR_UI_C: &str = include_str!("../../../runtime/nexa-ui/nxr_ui.c");

/// Emits C11 source for `mir` together with the list of exported symbol names.
///
/// # Errors
/// Returns [`Diagnostics`] when the program contains an unsupported runtime
/// profile feature (`E0801`, e.g. `async`/`await` or `nxr-sys` calls) or an
/// unlowerable construct (`E0920`).
pub fn emit_c11(
    verified: &VerifiedMir,
    sources: &SourceMap,
    options: &CodegenOptions,
) -> Result<(String, Vec<String>), Diagnostics> {
    let program = verified.program();
    let mut emitter = CEmitter {
        program,
        sources,
        options,
        out: String::with_capacity(32 * 1024),
        helpers: String::new(),
        emitted_helpers: BTreeSet::new(),
        ty_names: BTreeMap::new(),
        emitted_defs: BTreeSet::new(),
        visiting_defs: BTreeSet::new(),
        drop_helpers: BTreeSet::new(),
        last_line: None,
        diagnostics: Diagnostics::new(),
        tmp_counter: 0,
        state_interior_diagnostics: BTreeSet::new(),
        composed: BTreeMap::new(),
        partial_drop_roots: BTreeMap::new(),
    };
    emitter.check_supported();
    if emitter.diagnostics.has_errors() {
        return Err(emitter.diagnostics);
    }
    emitter.check_composed_borrow_args();
    if emitter.diagnostics.has_errors() {
        return Err(emitter.diagnostics);
    }
    emitter.collect_partial_drop_roots();
    emitter.emit_program();
    emitter.check_state_handle_types();
    if emitter.diagnostics.has_errors() {
        return Err(emitter.diagnostics);
    }
    let exported: Vec<String> = program
        .functions
        .iter()
        .filter(|f| f.linkage == Linkage::Exported)
        .map(|f| f.mangled_name.clone())
        .collect();
    Ok((emitter.out, exported))
}

struct CEmitter<'a> {
    program: &'a MirProgram,
    sources: &'a SourceMap,
    options: &'a CodegenOptions,
    out: String,
    helpers: String,
    emitted_helpers: BTreeSet<String>,
    ty_names: BTreeMap<MirTyId, String>,
    emitted_defs: BTreeSet<String>,
    visiting_defs: BTreeSet<String>,
    drop_helpers: BTreeSet<MirTyId>,
    last_line: Option<(String, u32)>,
    diagnostics: Diagnostics,
    tmp_counter: u32,
    state_interior_diagnostics: BTreeSet<MirTyId>,
    /// Composed component functions called from a component body whose
    /// properties can be re-delivered by the runtime (see `composed_shape`).
    composed: BTreeMap<u32, ComposedShape>,
    /// Per-function ownership bits used only by P1.1 static aggregate moves.
    partial_drop_roots: BTreeMap<MirFnId, BTreeMap<LocalId, Vec<PartialDropLeaf>>>,
}

/// How a composed component's property reaches its render function.
#[derive(Clone, Copy, PartialEq, Eq)]
enum PropPass {
    /// `borrow` of a scalar: the env stores the value; the render gets a
    /// pointer into the env (runtime-owned, stable until re-registration).
    Pointer,
    /// Scalar taken by value (`Copy`).
    Value,
    /// `take Handler<E>`: the env owns one reference; each render retains.
    Handler,
    /// `take Vec<ui::Node>` (`children`, 9B.6a Q2): the env owns the buffer and
    /// pins each handle; each render receives a clone of the handle list.
    NodeVec(MirTyId),
    /// Other non-Copy owned value with clone and drop glue and no ui handle
    /// inside (`take String`, `take Vec<I32>`, ...): the env owns it; each
    /// render receives a clone.
    Owned(MirTyId),
}

#[derive(Clone)]
struct ComposedShape {
    /// Property passing mode and the C type of the stored field, in
    /// declaration order (the hidden `__ctx` is excluded).
    props: Vec<(PropPass, String)>,
}

#[derive(Clone, Debug)]
struct PartialDropLeaf {
    /// Static field projections from the local root to this drop unit.
    path: Vec<(usize, MirTyId)>,
    ty: MirTyId,
}

impl<'a> CEmitter<'a> {
    fn types(&self) -> &'a MirTypeArena {
        &self.program.types
    }

    fn err(&mut self, code: &'static str, span: Span, msg: impl Into<String>) {
        self.diagnostics
            .push(Diagnostic::error(code, Stage::Codegen, span, msg));
    }

    fn check_supported(&mut self) {
        // X-27 (docs/ui/UI_LANGUAGE.md §1.5 / §11.2): emission in a profile
        // that does not provide `ui` reports E0801 at the first function that
        // references the module. This is the codegen-level backstop for
        // callers that do not go through the package build pipeline (which
        // gates on HIR before MIR). When it fires, no other emission check
        // runs so the diagnostic names the profile and the module only.
        if !self.options.runtime_profile.provides_ui()
            && let Some(f) = self
                .program
                .functions
                .iter()
                .find(|f| self.fn_references_ui(f))
        {
            self.err(
                E_UNSUPPORTED_PROFILE,
                f.span,
                module_unavailable_message("ui", self.options.runtime_profile),
            );
            return;
        }
        // 9B.5b: async fns and `await` lower to generated frames when the
        // profile provides `ui` (every non-core profile). The `core` profile
        // keeps the E0801 rejection.
        let async_supported = self.options.runtime_profile.provides_ui();
        for f in &self.program.functions {
            if f.is_async && !async_supported {
                self.err(
                    E_UNSUPPORTED_PROFILE,
                    f.span,
                    format!(
                        "async function `{}` requires runtime profile `nxr-async`, which is not available in Phase 05 (`nxr-core` only)",
                        f.source_name
                    ),
                );
            }
            for bb in &f.blocks {
                let Some(term) = &bb.terminator else {
                    continue;
                };
                match &term.kind {
                    TerminatorKind::Suspend { .. } if !async_supported => {
                        self.err(
                            E_UNSUPPORTED_PROFILE,
                            term.span,
                            "`await` / async suspension requires runtime profile `nxr-async` (not available in Phase 05 `nxr-core`)",
                        );
                    }
                    TerminatorKind::Call {
                        func: Callee::Runtime(RuntimeOp::UnsupportedProfile { feature, symbol }),
                        ..
                    } => {
                        self.err(
                            E_UNSUPPORTED_PROFILE,
                            term.span,
                            format!(
                                "`{symbol}` requires runtime profile `{feature}`, which is not available in Phase 05 (`nxr-core` only)"
                            ),
                        );
                    }
                    // ADR-0055 (13C-pending-future-impl-1): the timer-sleep
                    // path must never lower to core artifacts — core keeps
                    // rejecting `nxr_async::sleep` with E0801.
                    TerminatorKind::Call {
                        func: Callee::Runtime(RuntimeOp::Timer),
                        ..
                    } if !async_supported => {
                        self.err(
                            E_UNSUPPORTED_PROFILE,
                            term.span,
                            "`nxr_async::sleep` requires runtime profile `nxr-async`, which is not available in Phase 05 (`nxr-core` only)",
                        );
                    }
                    // ADR-0056 (13C-pending-future-impl-2): the async
                    // handler path must never lower to core artifacts —
                    // core keeps rejecting `Handler::new_async` with E0801.
                    TerminatorKind::Call {
                        func: Callee::Runtime(RuntimeOp::UiHandlerNewAsync),
                        ..
                    } if !async_supported => {
                        self.err(
                            E_UNSUPPORTED_PROFILE,
                            term.span,
                            "`Handler::new_async` requires runtime profile `nxr-async`, which is not available in Phase 05 (`nxr-core` only)",
                        );
                    }
                    _ => {}
                }
            }
        }
        // Validate `entry` exists when building an executable.
        if self.options.artifact_kind == ArtifactKind::Executable && self.program.entry.is_none() {
            self.err(
                E_CODEGEN,
                Span::default(),
                "cannot build executable artifact: no `main` entry function found",
            );
        }
    }

    /// Whether an owned State payload structurally contains an enum that is
    /// not Copy. This State-operation fence is deliberately separate from
    /// ordinary enum-match support: P0.1 removes the blanket user-enum
    /// declaration gate, but does not expand State operations to these payloads.
    fn state_payload_contains_non_copy_enum(
        &self,
        ty: MirTyId,
        visiting: &mut BTreeSet<MirTyId>,
    ) -> bool {
        if !visiting.insert(ty) {
            return false;
        }
        let result = match self.types().get(ty).clone() {
            MirTy::Adt(id) => {
                let adt = self.types().adt(id).clone();
                if adt.kind == AdtKind::Enum {
                    !self.types().is_copy(ty)
                } else {
                    adt.fields
                        .iter()
                        .any(|field| self.state_payload_contains_non_copy_enum(field.ty, visiting))
                }
            }
            MirTy::Array(inner, _)
            | MirTy::Vec(inner)
            | MirTy::Box(inner)
            | MirTy::Shared(inner)
            | MirTy::Mutex(inner)
            | MirTy::Range(inner)
            | MirTy::Future(inner) => self.state_payload_contains_non_copy_enum(inner, visiting),
            MirTy::Tuple(fields) => fields
                .iter()
                .any(|&field| self.state_payload_contains_non_copy_enum(field, visiting)),
            MirTy::Closure(cid) => self
                .types()
                .closure(cid)
                .env_fields
                .iter()
                .any(|field| self.state_payload_contains_non_copy_enum(field.ty, visiting)),
            // Borrows, slices, raw pointers, and function signatures do not
            // own an enum value in the State payload.
            _ => false,
        };
        visiting.remove(&ty);
        result
    }

    /// State payload policy: reject mutation primitives and sharing handles,
    /// including owned aggregates and closure environments containing them.
    /// Use nominal DefId identity, never a user-spoofable display name.
    fn state_payload_contains_interior_mutability(
        &self,
        ty: MirTyId,
        visiting: &mut BTreeSet<MirTyId>,
    ) -> bool {
        if !visiting.insert(ty) {
            return false;
        }
        let result =
            match self.types().get(ty).clone() {
                MirTy::Mutex(_) | MirTy::Shared(_) => true,
                MirTy::Adt(id) => {
                    let adt = self.types().adt(id).clone();
                    matches!(
                        adt.source_def,
                        Some(DEF_REF_CELL | DEF_LOCAL_CELL | DEF_LOCAL_SHARED | DEF_WEAK)
                    ) || adt
                        .type_args
                        .iter()
                        .any(|&arg| self.state_payload_contains_interior_mutability(arg, visiting))
                        || adt.fields.iter().any(|field| {
                            self.state_payload_contains_interior_mutability(field.ty, visiting)
                        })
                        || adt.variants.iter().any(|variant| {
                            variant.fields.iter().any(|&field| {
                                self.state_payload_contains_interior_mutability(field, visiting)
                            })
                        })
                }
                MirTy::Array(inner, _)
                | MirTy::Vec(inner)
                | MirTy::Box(inner)
                | MirTy::Range(inner)
                | MirTy::Future(inner) => {
                    self.state_payload_contains_interior_mutability(inner, visiting)
                }
                MirTy::Tuple(fields) => fields
                    .iter()
                    .any(|&field| self.state_payload_contains_interior_mutability(field, visiting)),
                MirTy::Closure(cid) => self.types().closure(cid).env_fields.iter().any(|field| {
                    self.state_payload_contains_interior_mutability(field.ty, visiting)
                }),
                _ => false,
            };
        visiting.remove(&ty);
        result
    }

    fn check_state_interior_payload(&mut self, payload_ty: MirTyId, span: Span) -> bool {
        if !self.state_payload_contains_interior_mutability(payload_ty, &mut BTreeSet::new()) {
            return true;
        }
        // A source component may contain both a slot and several operations.
        // Diagnose each payload type once while rejecting all its uses, including
        // operations in functions receiving an existing State handle.
        if self.state_interior_diagnostics.insert(payload_ty) {
            let payload = self.types().format(payload_ty);
            self.err(
                E_CODEGEN,
                span,
                format!("interior-mutable type cannot be a State payload; mutation would bypass state tracking (OQ-UI-18); T = {payload}"),
            );
        }
        false
    }

    /// A State handle can occur in a signature without any slot or operation.
    /// Check retained State instantiations as a final backstop as well.
    fn check_state_handle_types(&mut self) {
        let handles: Vec<_> = self
            .program
            .types
            .adts
            .iter()
            .filter(|adt| adt.source_def == Some(DEF_UI_STATE))
            .filter_map(|adt| {
                adt.type_args
                    .first()
                    .copied()
                    .map(|payload| (adt.id, payload, adt.span))
            })
            .collect();
        for (id, payload, fallback) in handles {
            let span = self
                .program
                .functions
                .iter()
                .flat_map(|f| f.locals.iter())
                .find(|local| matches!(self.types().get(local.ty), MirTy::Adt(aid) if *aid == id))
                .map_or(fallback, |local| local.span);
            self.check_state_interior_payload(payload, span);
        }
    }

    /// Reject a non-Copy enum anywhere in an owned State payload before the
    /// operation's existing Copy guard. Returns true when emission may proceed.
    fn check_state_enum_payload(&mut self, method: &str, payload_ty: MirTyId, span: Span) -> bool {
        if !self.state_payload_contains_non_copy_enum(payload_ty, &mut BTreeSet::new()) {
            return true;
        }
        let payload = self.types().format(payload_ty);
        self.err(
            E_CODEGEN,
            span,
            format!(
                "State<T>::{method} does not support payloads structurally containing non-Copy enums; T = {payload} (Core enum bug; see PHASE_09_9B1D_CLEANUP_REPORT.md)"
            ),
        );
        false
    }

    /// Whether a MIR function references a `ui`-module type or builtin.
    ///
    /// A reference is any local/parameter/return type that resolves to one of
    /// the opaque `ui` ADTs (`Node`, `State`, `Handler`, `Key`, `Context`), or
    /// an unsupported-profile placeholder whose symbol is a `ui::…` path
    /// (produced by MIR lowering for UI builtins that have no runtime op yet).
    fn fn_references_ui(&self, f: &MirFn) -> bool {
        let mut seen = BTreeSet::new();
        f.locals
            .iter()
            .any(|l| self.ty_references_ui(l.ty, &mut seen))
            || f.blocks.iter().any(|bb| {
                bb.terminator.as_ref().is_some_and(|t| {
                    matches!(
                        &t.kind,
                        TerminatorKind::Call {
                            func: Callee::Runtime(RuntimeOp::UnsupportedProfile { symbol, .. }),
                            ..
                        } if symbol.starts_with("ui::")
                    )
                })
            })
    }

    fn ty_references_ui(&self, tid: MirTyId, seen: &mut BTreeSet<MirTyId>) -> bool {
        if !seen.insert(tid) {
            return false;
        }
        match self.types().get(tid).clone() {
            MirTy::Ref(inner) | MirTy::MutRef(inner) | MirTy::Array(inner, _) => {
                self.ty_references_ui(inner, seen)
            }
            MirTy::Slice(inner) | MirTy::UnsizedSlice(inner) | MirTy::Future(inner) => {
                self.ty_references_ui(inner, seen)
            }
            MirTy::Vec(inner) => self.ty_references_ui(inner, seen),
            MirTy::Tuple(items) => items.iter().any(|&i| self.ty_references_ui(i, seen)),
            MirTy::Adt(aid) => {
                if self.is_ui_handle_adt(aid) {
                    return true;
                }
                let adt = self.types().adt(aid);
                adt.fields.iter().any(|f| self.ty_references_ui(f.ty, seen))
                    || adt
                        .variants
                        .iter()
                        .any(|v| v.fields.iter().any(|&t| self.ty_references_ui(t, seen)))
            }
            _ => false,
        }
    }

    /// The opaque UI handle adts (`Node`, `State`, `Handler`, `Key`,
    /// `Context`) cross the `nxr_ui` C ABI as plain `uint64_t`, so generated
    /// code never names the generated struct for them.
    fn is_ui_handle_adt(&self, aid: AdtId) -> bool {
        let adt = self.types().adt(aid);
        // `display_name` carries generics (`Handler<ClickEvent>`).
        let base = adt
            .display_name
            .split('<')
            .next()
            .unwrap_or(&adt.display_name);
        adt.role == AdtRole::Opaque
            && matches!(base, "Node" | "State" | "Handler" | "Key" | "Context")
    }

    /// The opaque `ui::Node` handle type (not `Handler`, `State`, ...).
    fn is_ui_node_ty(&self, tid: MirTyId) -> bool {
        match self.types().get(tid) {
            MirTy::Adt(aid) => {
                let adt = self.types().adt(*aid);
                adt.role == AdtRole::Opaque && adt.display_name.split('<').next() == Some("Node")
            }
            _ => false,
        }
    }

    /// A non-Copy `take` value the composed env can own and clone per render
    /// (9B.6a Q2): it needs drop glue, clone glue is supported, and it holds no
    /// ui handle other than `Handler` (node handles need pins, see `NodeVec`).
    fn owned_prop_supported(&self, ty: MirTyId) -> bool {
        self.types().needs_drop(ty)
            && self.clone_needs_glue(ty, &mut BTreeSet::new())
            && self.clone_supported(ty, &mut BTreeSet::new())
            && !self.contains_ui_handle(ty, &mut BTreeSet::new())
    }

    fn contains_ui_handle(&self, ty: MirTyId, seen: &mut BTreeSet<MirTyId>) -> bool {
        if !seen.insert(ty) {
            return false;
        }
        match self.types().get(ty).clone() {
            MirTy::Vec(e) | MirTy::Array(e, _) => self.contains_ui_handle(e, seen),
            MirTy::Tuple(fields) => fields.iter().any(|&f| self.contains_ui_handle(f, seen)),
            MirTy::Closure(_) => true,
            MirTy::Adt(aid) if self.is_ui_handler_adt(aid) => false,
            MirTy::Adt(aid) if self.is_ui_handle_adt(aid) => true,
            MirTy::Adt(aid) => {
                let adt = self.types().adt(aid).clone();
                adt.fields
                    .iter()
                    .any(|f| self.contains_ui_handle(f.ty, seen))
                    || adt
                        .variants
                        .iter()
                        .any(|v| v.fields.iter().any(|&f| self.contains_ui_handle(f, seen)))
            }
            _ => false,
        }
    }

    fn is_ui_handler_adt(&self, aid: AdtId) -> bool {
        let adt = self.types().adt(aid);
        adt.role == AdtRole::Opaque && adt.display_name.split('<').next() == Some("Handler")
    }

    /// [`Self::is_ui_handle_adt`] for a type id.
    fn is_ui_handle_ty(&self, tid: MirTyId) -> bool {
        matches!(self.types().get(tid), MirTy::Adt(aid) if self.is_ui_handle_adt(*aid))
    }

    /// Prop names of a builtin element in declaration order
    /// (docs/ui/UI_LANGUAGE.md §4.7 — position 0 is the context operand and
    /// is not part of this list).
    fn ui_element_prop_names(name: &str) -> Option<&'static [&'static str]> {
        match name {
            "Column" | "Row" => Some(&["gap", "padding", "align", "children"]),
            "Stack" => Some(&["padding", "children"]),
            "Scroll" => Some(&["axis", "children"]),
            "Fragment" => Some(&["children"]),
            "Spacer" => Some(&["size"]),
            "Text" => Some(&["text", "role"]),
            "Button" => Some(&["label", "on_click", "enabled", "a11y_label"]),
            "TextField" => Some(&["value", "placeholder", "on_input", "on_submit", "on_focus"]),
            "Image" => Some(&["source", "a11y_label"]),
            _ => None,
        }
    }

    /// Strips `Ref`/`MutRef` layers, reporting whether a deref is needed to
    /// get at the value.
    fn strip_ref_ty(&self, tid: MirTyId) -> (MirTyId, bool) {
        let mut cur = tid;
        let mut deref = false;
        while let MirTy::Ref(i) | MirTy::MutRef(i) = *self.types().get(cur) {
            cur = i;
            deref = true;
        }
        (cur, deref)
    }

    /// Builds the `nx_ui_val_kind` + union-initialiser pair for one prop
    /// value. `expr` evaluates to the value (or, when `ty` is a reference, to
    /// a pointer to it).
    fn ui_val_init(&mut self, expr: &str, ty: MirTyId, span: Span) -> Option<(String, String)> {
        let (base, deref) = self.strip_ref_ty(ty);
        let ve = if deref {
            format!("*({expr})")
        } else {
            expr.to_string()
        };
        let some = |kind: &str, init: String| Some((kind.to_string(), init));
        match *self.types().get(base) {
            MirTy::Str => some(
                "NX_UIV_STR",
                format!(
                    ".s = {}",
                    if deref {
                        format!("*({expr})")
                    } else {
                        expr.to_string()
                    }
                ),
            ),
            MirTy::String => some(
                "NX_UIV_STR",
                format!(
                    ".s = nx_string_as_str({})",
                    if deref {
                        expr.to_string()
                    } else {
                        format!("&({expr})")
                    }
                ),
            ),
            MirTy::F32 => some("NX_UIV_F32", format!(".f32 = (float)({ve})")),
            MirTy::F64 => some("NX_UIV_F64", format!(".f64 = ({ve})")),
            MirTy::Bool => some("NX_UIV_BOOL", format!(".b = ({ve})")),
            MirTy::I8 | MirTy::I16 | MirTy::I32 | MirTy::I64 | MirTy::I128 | MirTy::Isize => {
                some("NX_UIV_I64", format!(".i64 = (int64_t)({ve})"))
            }
            MirTy::U8
            | MirTy::U16
            | MirTy::U32
            | MirTy::U64
            | MirTy::U128
            | MirTy::Usize
            | MirTy::Char => some("NX_UIV_U64", format!(".u64 = (uint64_t)({ve})")),
            MirTy::Adt(aid) => {
                let adt = self.types().adt(aid).clone();
                if adt.role == AdtRole::Option {
                    // `Option` props are packed by `ui_prop_expr`, which emits
                    // the runtime tag test; a bare Option value here means the
                    // caller should have routed through it.
                    self.err(
                        E_CODEGEN,
                        span,
                        "option value must be packed via ui_prop_expr".to_string(),
                    );
                    return None;
                }
                if adt.kind == AdtKind::Enum && adt.variants.iter().all(|v| v.fields.is_empty()) {
                    // Fieldless enums (Align/Axis/TextRole) cross as their tag.
                    return some("NX_UIV_U64", format!(".u64 = (uint64_t)({ve}).tag"));
                }
                if self.is_ui_handle_adt(aid) {
                    let base = adt
                        .display_name
                        .split('<')
                        .next()
                        .unwrap_or(&adt.display_name)
                        .to_string();
                    return match base.as_str() {
                        "State" => some("NX_UIV_STATE", format!(".handle = ({ve})")),
                        "Handler" => some("NX_UIV_HANDLER", format!(".handle = ({ve})")),
                        _ => {
                            self.err(
                                E_CODEGEN,
                                span,
                                format!(
                                    "ui property type `{}` is not a supported prop value",
                                    adt.display_name
                                ),
                            );
                            None
                        }
                    };
                }
                self.err(
                    E_CODEGEN,
                    span,
                    format!(
                        "unsupported ui property type `{}`",
                        self.types().format(base)
                    ),
                );
                None
            }
            MirTy::Vec(elem) if self.is_ui_handle_ty(elem) => some(
                "NX_UIV_NODES",
                format!(".nodes = {{ ({ve}).ptr, ({ve}).len, ({ve}).cap }}"),
            ),
            _ => {
                self.err(
                    E_CODEGEN,
                    span,
                    format!(
                        "unsupported ui property type `{}`",
                        self.types().format(base)
                    ),
                );
                None
            }
        }
    }

    /// Full `(nx_ui_prop){ "name", … }` expression for one prop, including
    /// the runtime tag test for `Option` props (§4.7: omitted props are
    /// `None`, written props are `Some(v)`).
    fn ui_prop_expr(&mut self, pname: &str, expr: &str, ty: MirTyId, span: Span) -> Option<String> {
        let (base, deref) = self.strip_ref_ty(ty);
        let ve = if deref {
            format!("*({expr})")
        } else {
            expr.to_string()
        };
        if let MirTy::Adt(aid) = *self.types().get(base)
            && self.types().adt(aid).role == AdtRole::Option
        {
            let Some(payload_ty) = self
                .types()
                .adt(aid)
                .variants
                .get(1)
                .and_then(|v| v.fields.first().copied())
            else {
                self.err(
                    E_CODEGEN,
                    span,
                    "option prop has no payload type".to_string(),
                );
                return None;
            };
            let payload_expr = format!("({ve}).data.v1.f0");
            let (kind, init) = self.ui_val_init(&payload_expr, payload_ty, span)?;
            return Some(format!(
                "(({ve}).tag != 0u ? (nx_ui_prop){{ \"{pname}\", {kind}, {{ {init} }} }} : (nx_ui_prop){{ \"{pname}\", NX_UIV_NONE, {{ {{0}} }} }})"
            ));
        }
        let (kind, init) = self.ui_val_init(expr, ty, span)?;
        Some(format!(
            "(nx_ui_prop){{ \"{pname}\", {kind}, {{ {init} }} }}"
        ))
    }

    /// Emits an escaping handler's per-closure erase adapter and returns the
    /// adapter name plus optional generated env-drop callback. The runtime
    /// copies the stack-local env passed at the create site.
    fn ui_handler_glue(&mut self, closure_ty: MirTyId, span: Span) -> Option<(String, String)> {
        let cid = match *self.types().get(closure_ty) {
            MirTy::Closure(cid) => cid,
            _ => {
                self.err(E_CODEGEN, span, "expected a closure value for Handler::new");
                return None;
            }
        };
        let cl = self.types().closure(cid).clone();
        if cl.param_tys.len() != 1 || !self.types().is_unit(cl.ret_ty) {
            self.err(
                E_CODEGEN,
                span,
                "Handler::new closure must have one event parameter and return ()",
            );
            return None;
        }
        let event_ty = cl.param_tys[0];
        let event_c_ty = self.c_ty(event_ty);
        let fname = self.program.functions[cl.call_fn.0 as usize]
            .mangled_name
            .clone();
        let adapter = format!("_nx_handler_adapter_{}", cid.0);
        if self.emitted_helpers.insert(adapter.clone()) {
            let mut body = String::new();
            let _ = writeln!(
                body,
                "static void {adapter}(void *env, void *event_ptr, size_t event_size) {{"
            );
            let _ = writeln!(body, "    (void)event_size;");
            let call = if cl.env_fields.is_empty() {
                let _ = writeln!(body, "    (void)env;");
                format!("{fname}(*({event_c_ty} *)event_ptr)")
            } else {
                format!(
                    "{fname}((nx_cl_{} *)env, *({event_c_ty} *)event_ptr)",
                    cid.0
                )
            };
            let _ = writeln!(body, "    (void){call};");
            let _ = writeln!(body, "}}");
            self.helpers.push_str(&body);
        }
        let drop = if self.types().needs_drop(closure_ty) {
            self.drop_fn_name(closure_ty)
        } else {
            "NULL".to_string()
        };
        Some((adapter, drop))
    }

    /// Emits the erased spawn adapter for one async rule-H handler closure
    /// and returns its adapter name plus the optional environment dropper.
    /// The adapter is invoked at event time with the runtime-owned
    /// environment copy, the event payload pointer and the owning component
    /// instance's context; it constructs the handler's future (call the
    /// rule-H closure with the event by value) and spawns it on the
    /// instance's task scope — never inline (ADR-0056, PD-33).
    fn ui_async_handler_glue(
        &mut self,
        closure_ty: MirTyId,
        span: Span,
    ) -> Option<(String, String)> {
        let cid = match *self.types().get(closure_ty) {
            MirTy::Closure(cid) => cid,
            _ => {
                self.err(
                    E_CODEGEN,
                    span,
                    "expected a closure value for Handler::new_async",
                );
                return None;
            }
        };
        let cl = self.types().closure(cid).clone();
        if cl.param_tys.len() != 1 || !matches!(self.types().get(cl.ret_ty), MirTy::Future(_)) {
            self.err(
                E_CODEGEN,
                span,
                "Handler::new_async closure must have one event parameter and return a future",
            );
            return None;
        }
        let event_ty = cl.param_tys[0];
        let event_c_ty = self.c_ty(event_ty);
        let fut_c = self.c_ty(cl.ret_ty);
        let fname = self.program.functions[cl.call_fn.0 as usize]
            .mangled_name
            .clone();
        let adapter = format!("_nx_handler_spawn_async_{}", cid.0);
        if self.emitted_helpers.insert(adapter.clone()) {
            let mut body = String::new();
            let _ = writeln!(
                body,
                "static void {adapter}(void *env, void *event_ptr, size_t event_size, uint64_t instance_ctx) {{"
            );
            let _ = writeln!(body, "    (void)event_size;");
            let call = if cl.env_fields.is_empty() {
                let _ = writeln!(body, "    (void)env;");
                format!("{fname}(*({event_c_ty} *)event_ptr)")
            } else {
                format!(
                    "{fname}((nx_cl_{} *)env, *({event_c_ty} *)event_ptr)",
                    cid.0
                )
            };
            let _ = writeln!(body, "    {fut_c} _fut = {call};");
            let _ = writeln!(
                body,
                "    nx_ui_spawn(instance_ctx, _fut.poll, _fut.drop, _fut.frame, _fut.size);"
            );
            let _ = writeln!(body, "    nx_free(_fut.frame);");
            let _ = writeln!(body, "}}");
            self.helpers.push_str(&body);
        }
        let drop = if self.types().needs_drop(closure_ty) {
            self.drop_fn_name(closure_ty)
        } else {
            "NULL".to_string()
        };
        Some((adapter, drop))
    }

    /// Emits the erased adapter for one zero-argument lifecycle hook and
    /// returns its adapter name plus optional generated environment dropper.
    /// The runtime copies the stack-local closure env passed at registration.
    fn ui_hook_glue(&mut self, closure_ty: MirTyId, span: Span) -> Option<(String, String)> {
        let cid = match *self.types().get(closure_ty) {
            MirTy::Closure(cid) => cid,
            _ => {
                self.err(E_CODEGEN, span, "expected a closure value for a ui hook");
                return None;
            }
        };
        let cl = self.types().closure(cid).clone();
        if !cl.param_tys.is_empty() || !self.types().is_unit(cl.ret_ty) {
            self.err(
                E_CODEGEN,
                span,
                "lifecycle hook closure must take no arguments and return ()",
            );
            return None;
        }
        let fname = self.program.functions[cl.call_fn.0 as usize]
            .mangled_name
            .clone();
        let adapter = format!("_nx_hook_adapter_{}", cid.0);
        if self.emitted_helpers.insert(adapter.clone()) {
            let mut body = String::new();
            let _ = writeln!(body, "static void {adapter}(void *env) {{");
            let call = if cl.env_fields.is_empty() {
                let _ = writeln!(body, "    (void)env;");
                format!("{fname}()")
            } else {
                format!("{fname}((nx_cl_{} *)env)", cid.0)
            };
            let _ = writeln!(body, "    (void){call};");
            let _ = writeln!(body, "}}");
            self.helpers.push_str(&body);
        }
        let drop = if self.types().needs_drop(closure_ty) {
            self.drop_fn_name(closure_ty)
        } else {
            "NULL".to_string()
        };
        Some((adapter, drop))
    }

    /// Whether `id` can contain a view/reference.  Frozen sema does not
    /// enforce STATE_MODEL's `R does not borrow from T` rule for `with`, so
    /// codegen uses this conservative check instead of emitting a result that
    /// could point into the slot after the synchronous call returns.
    fn type_contains_view(&self, id: MirTyId, seen: &mut BTreeSet<MirTyId>) -> bool {
        if !seen.insert(id) {
            return false;
        }
        let result = match self.types().get(id).clone() {
            MirTy::Str
            | MirTy::Ref(_)
            | MirTy::MutRef(_)
            | MirTy::Slice(_)
            | MirTy::MutSlice(_)
            | MirTy::UnsizedSlice(_)
            | MirTy::LockGuard(_)
            // A raw pointer has no provenance in MIR.  Refuse it here rather
            // than risk returning a pointer into the borrowed slot.
            | MirTy::RawPtr { .. } => true,
            MirTy::Array(inner, _)
            | MirTy::Vec(inner)
            | MirTy::Box(inner)
            | MirTy::Shared(inner)
            | MirTy::Mutex(inner)
            | MirTy::Future(inner) => self.type_contains_view(inner, seen),
            MirTy::Tuple(items) => items
                .iter()
                .any(|&item| self.type_contains_view(item, seen)),
            MirTy::Adt(aid) => {
                let adt = self.types().adt(aid).clone();
                adt.fields
                    .iter()
                    .any(|field| self.type_contains_view(field.ty, seen))
                    || adt.variants.iter().any(|variant| {
                        variant
                            .fields
                            .iter()
                            .any(|&field| self.type_contains_view(field, seen))
                    })
            }
            MirTy::Closure(cid) => {
                let cl = self.types().closure(cid).clone();
                cl.env_fields
                    .iter()
                    .any(|field| self.type_contains_view(field.ty, seen))
            }
            _ => false,
        };
        seen.remove(&id);
        result
    }

    /// Emit the typed, non-escaping adapter for one `State::with` closure.
    /// The runtime receives only this small C callback ABI; it never sees or
    /// stores the general escaping `nx_ui_thunk` representation.
    fn ui_state_adapter(
        &mut self,
        slot_ty: MirTyId,
        closure_ty: MirTyId,
        dest_ty: MirTyId,
        update: bool,
        span: Span,
    ) -> Option<String> {
        let method = if update { "update" } else { "with" };
        let cid = match *self.types().get(closure_ty) {
            MirTy::Closure(cid) => cid,
            _ => {
                self.err(
                    E_CODEGEN,
                    span,
                    format!("State::{method} argument must be a closure value"),
                );
                return None;
            }
        };
        let cl = self.types().closure(cid).clone();
        if cl.ret_ty != dest_ty {
            self.err(
                E_CODEGEN,
                span,
                format!("State::{method} closure result type does not match its destination"),
            );
            return None;
        }
        let param_ty = match cl.param_tys.as_slice() {
            [param] => *param,
            _ => {
                self.err(
                    E_CODEGEN,
                    span,
                    format!("State::{method} closure must have exactly one parameter"),
                );
                return None;
            }
        };
        let param_inner = match *self.types().get(param_ty) {
            MirTy::Ref(inner) if !update => inner,
            MirTy::MutRef(inner) if update => inner,
            _ => {
                self.err(
                    E_CODEGEN,
                    span,
                    format!("State::{method} closure parameter has incorrect borrow mode"),
                );
                return None;
            }
        };
        if param_inner != slot_ty {
            self.err(
                E_CODEGEN,
                span,
                format!("State::{method} closure parameter and slot payload types differ"),
            );
            return None;
        }
        // This is deliberately the payload T, not dest_ty (R). `with` and
        // `update` lend the slot through synchronous pointers and do not
        // memcpy the payload. Keep the recursive State enum gate on both
        // operations; non-Copy update reassignment is separately bounded by
        // the committed 10.5f Core/MIR Drop-before-write proof.
        if !self.check_state_enum_payload(method, slot_ty, span) {
            return None;
        }
        let mut seen = BTreeSet::new();
        if self.type_contains_view(dest_ty, &mut seen) {
            let result = self.types().format(dest_ty);
            self.err(
                E_CODEGEN,
                span,
                format!(
                    "State<T>::{method} result must not borrow from the slot; R = {result} contains a view"
                ),
            );
            return None;
        }

        let fname = self.program.functions[cl.call_fn.0 as usize]
            .mangled_name
            .clone();
        let adapter_name = format!("_ui_{method}_adapter_{}_{}_{}", cid.0, slot_ty.0, dest_ty.0);
        if self.emitted_helpers.insert(adapter_name.clone()) {
            let tc = self.c_ty(slot_ty);
            let rc = self.c_ty(dest_ty);
            let qualifier = if update { "" } else { "const " };
            let output = if update { "" } else { ", void *out" };
            let call = if cl.env_fields.is_empty() {
                format!("{fname}(({qualifier}{tc} *)slot)")
            } else {
                format!("{fname}((nx_cl_{} *)env, ({qualifier}{tc} *)slot)", cid.0)
            };
            let mut body = String::new();
            let _ = writeln!(
                body,
                "static void {adapter_name}(void *env, void *slot{output}) {{"
            );
            let _ = writeln!(body, "    (void)env;");
            if update {
                let _ = writeln!(body, "    (void){call};");
            } else {
                let _ = writeln!(body, "    *({rc} *)out = {call};");
            }
            let _ = writeln!(body, "}}");
            self.helpers.push_str(&body);
        }
        Some(adapter_name)
    }

    fn span_loc(&self, span: Span) -> (String, u32) {
        if let Some(file) = self.sources.get(span.file) {
            let lc = file.line_column(span.start.0);
            (file.path().display().to_string(), lc.line)
        } else {
            ("<nexa>".into(), 1)
        }
    }

    fn emit_line_directive(&mut self, span: Span) {
        if !self.options.line_directives {
            return;
        }
        let Some(file) = self.sources.get(span.file) else {
            return;
        };
        let lc = file.line_column(span.start.0);
        let name = file.path().display().to_string();
        let key = (name.clone(), lc.line);
        if self.last_line.as_ref() == Some(&key) {
            return;
        }
        self.last_line = Some(key);
        let _ = writeln!(self.out, "#line {} \"{}\"", lc.line, escape_c_path(&name));
    }

    fn reset_line_directive(&mut self) {
        self.last_line = None;
    }

    fn emit_program(&mut self) {
        self.out
            .push_str("/* Generated by nexa-codegen-c (Backend 0, strict ISO C11). */\n");
        self.out.push_str("#define NXR_CORE_EMBEDDED 1\n");
        self.out.push_str("#define NXR_API static\n");
        self.out.push_str(NXR_CORE_H);
        self.out.push('\n');
        self.out.push_str(NXR_CORE_C);
        // UI runtime (docs/ui/UI_LANGUAGE.md §9.3) — same single-TU shape as
        // nxr-core; unused builtins are covered by -Wno-unused-function.
        self.out
            .push_str("\n/* --- UI runtime (runtime/nexa-ui, embedded) --- */\n");
        self.out.push_str("#define NXR_UI_EMBEDDED 1\n");
        self.out.push_str(NXR_UI_H);
        self.out.push('\n');
        self.out.push_str(NXR_UI_C);
        self.out
            .push_str("\n/* === Forward declarations for aggregate types === */\n");
        self.emit_all_type_decls();

        self.out.push_str("\n/* === Extern declarations === */\n");
        for ext in &self.program.externs {
            self.emit_extern_decl(ext.id);
        }

        self.out
            .push_str("\n/* === Function forward declarations === */\n");
        for f in &self.program.functions {
            self.emit_fn_sig(f, false);
            self.out.push_str(";\n");
        }

        self.out
            .push_str("\n/* === Drop helper forward declarations === */\n");
        let drop_tys: Vec<MirTyId> = self.collect_drop_types();
        for &tid in &drop_tys {
            let ct = self.c_ty(tid);
            let _ = writeln!(self.out, "static void nx_drop_{}({ct} *p);", tid.0);
            let _ = writeln!(self.out, "static void {}(void *v);", self.drop_fn_name(tid));
        }

        // Clone glue (Phase 09 9B.1f-impl-a): one `void *`-erased clone fn per
        // monomorphized type that needs and supports clone. Declared up front
        // so clone bodies may call each other in any order.
        let clone_tys: Vec<MirTyId> = self.collect_clone_types();
        if !clone_tys.is_empty() {
            self.out
                .push_str("\n/* === Clone helper forward declarations === */\n");
        }
        for &tid in &clone_tys {
            let _ = writeln!(
                self.out,
                "static void {}(void *src, void *dst);",
                self.clone_fn_name(tid)
            );
        }

        // Composed env, thunks, and drop glue call the drop and clone helpers
        // declared above, so they are emitted after those declarations.
        self.emit_composed_glue();

        // Pre-render all function bodies into a temporary buffer so any lazy
        // runtime helper functions they require are emitted BEFORE them.
        let mut bodies = String::new();
        std::mem::swap(&mut self.out, &mut bodies);
        for f in &self.program.functions {
            self.emit_fn_def(f);
        }
        std::mem::swap(&mut self.out, &mut bodies);

        self.out
            .push_str("\n/* === Drop helper definitions === */\n");
        for &tid in &drop_tys {
            self.emit_drop_helper(tid);
            self.emit_drop_fn(tid);
        }

        if !clone_tys.is_empty() {
            self.out
                .push_str("\n/* === Clone helper definitions === */\n");
        }
        for &tid in &clone_tys {
            self.emit_clone_fn(tid);
        }

        if !self.helpers.is_empty() {
            self.out
                .push_str("\n/* === Specialized runtime helpers === */\n");
            let h = std::mem::take(&mut self.helpers);
            self.out.push_str(&h);
        }

        self.out.push_str("\n/* === Function definitions === */\n");
        self.out.push_str(&bodies);

        if self.options.artifact_kind == ArtifactKind::Executable
            && let Some(entry_id) = self.program.entry
        {
            self.emit_c_main(entry_id);
        }
    }

    fn collect_drop_types(&mut self) -> Vec<MirTyId> {
        let mut set = BTreeSet::new();
        for i in 0..self.types().len() {
            let tid = MirTyId(i as u32);
            if self.types().needs_drop(tid) {
                set.insert(tid);
            }
        }
        self.drop_helpers = set.clone();
        set.into_iter().collect()
    }

    /// Erased drop-function name for a monomorphized MIR type.
    ///
    /// This is the per-type `void *` adapter that `DROP_GLUE_DESIGN.md` Q4
    /// specifies as the shape stored in a state slot's `drop_fn` callback
    /// (`void (*)(void *)`). The unique monomorphized `MirTyId` is embedded in
    /// the name so two instantiations with the same base name (e.g.
    /// `Vec<I32>` vs `Vec<String>`) can never collide; see `DROP_GLUE_DESIGN.md`
    /// Q6 concern 3 (generated adapters must be unique per type).
    fn drop_fn_name(&self, tid: MirTyId) -> String {
        format!("nx_drop_{}_void", tid.0)
    }

    /// Emits the erased `void *` adapter for one monomorphized drop-bearing
    /// type alongside its typed `nx_drop_<id>` helper. Only types selected by
    /// `needs_drop` (via `collect_drop_types`) get an adapter.
    fn emit_drop_fn(&mut self, tid: MirTyId) {
        let ct = self.c_ty(tid);
        let name = self.drop_fn_name(tid);
        let _ = writeln!(self.out, "static void {name}(void *v) {{");
        self.out.push_str("    if (v == NULL) return;\n");
        let _ = writeln!(self.out, "    nx_drop_{}(({ct} *)v);", tid.0);
        self.out.push_str("}\n");
    }

    /// Whether a bytewise copy of `ty` would alias an owned runtime resource,
    /// so that a real clone is required (Phase 09 9B.1f-impl-a; see
    /// `reports/PHASE_09_9B1F_IMPL_A_REPORT.md` §4.4). Structural and
    /// monomorphization-specific: unlike `is_copy` it does not depend on a
    /// nominal `derive(Copy)` flag, and unlike `needs_drop` it is false for
    /// opaque UI handles. Conservatively true for any ADT with a `drop_fn`.
    fn clone_needs_glue(&self, ty: MirTyId, visiting: &mut BTreeSet<MirTyId>) -> bool {
        if !visiting.insert(ty) {
            return false;
        }
        let result = match self.types().get(ty).clone() {
            MirTy::String
            | MirTy::Vec(_)
            | MirTy::Box(_)
            | MirTy::Shared(_)
            | MirTy::Mutex(_)
            | MirTy::LockGuard(_) => true,
            MirTy::Array(inner, len) => len > 0 && self.clone_needs_glue(inner, visiting),
            MirTy::Tuple(fields) => fields.iter().any(|&f| self.clone_needs_glue(f, visiting)),
            MirTy::Closure(cid) => self
                .types()
                .closure(cid)
                .env_fields
                .iter()
                .any(|f| self.clone_needs_glue(f.ty, visiting)),
            MirTy::Adt(aid) if self.is_ui_handler_adt(aid) => true,
            MirTy::Adt(aid) if self.is_ui_handle_adt(aid) => false,
            MirTy::Adt(aid) => {
                let adt = self.types().adt(aid).clone();
                adt.drop_fn.is_some()
                    || adt
                        .fields
                        .iter()
                        .any(|f| self.clone_needs_glue(f.ty, visiting))
                    || adt
                        .variants
                        .iter()
                        .any(|v| v.fields.iter().any(|&f| self.clone_needs_glue(f, visiting)))
            }
            _ => false,
        };
        visiting.remove(&ty);
        result
    }

    /// Whether this session's clone glue can soundly clone `ty`. A type that
    /// needs no glue is trivially supported (bytewise copy). Supported
    /// non-trivial types are `String`, `Vec<U>`/`[U; N]`/tuples/structs whose
    /// children are supported. Non-Copy enums have no generated clone glue;
    /// `Box`/`Shared`/`Mutex`/`LockGuard`, and closures are also unsupported.
    /// Recursive containers are resolved co-inductively via `visiting`.
    fn clone_supported(&self, ty: MirTyId, visiting: &mut BTreeSet<MirTyId>) -> bool {
        if !self.clone_needs_glue(ty, &mut BTreeSet::new()) {
            return true;
        }
        if !visiting.insert(ty) {
            return true;
        }
        let result = match self.types().get(ty).clone() {
            MirTy::String => true,
            MirTy::Vec(elem) | MirTy::Array(elem, _) => self.clone_supported(elem, visiting),
            MirTy::Tuple(fields) => fields.iter().all(|&f| self.clone_supported(f, visiting)),
            MirTy::Adt(aid) if self.is_ui_handler_adt(aid) => true,
            MirTy::Adt(aid) if !self.is_ui_handle_adt(aid) => {
                let adt = self.types().adt(aid).clone();
                adt.kind == AdtKind::Struct
                    && adt
                        .fields
                        .iter()
                        .all(|f| self.clone_supported(f.ty, visiting))
            }
            _ => false,
        };
        visiting.remove(&ty);
        result
    }

    /// Root allowlist for ordinary builtin `.clone()`. Keep it narrower than
    /// the helper generator's structural predicate: only String, Vec, fixed
    /// arrays, tuples, and non-opaque structs are roots. Copy-only children
    /// use the ordinary value-copy path. Non-Copy enums and unsupported child
    /// shapes remain E0801-gated, even where no glue would otherwise be needed.
    fn ordinary_clone_root_supported(&self, ty: MirTyId) -> bool {
        let mut visiting = BTreeSet::new();
        match self.types().get(ty).clone() {
            MirTy::String => true,
            MirTy::Vec(elem) | MirTy::Array(elem, _) => {
                self.ordinary_clone_child_supported(elem, &mut visiting)
            }
            MirTy::Tuple(fields) => fields
                .iter()
                .all(|&field| self.ordinary_clone_child_supported(field, &mut visiting)),
            MirTy::Adt(aid) => {
                let adt = self.types().adt(aid);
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

    /// Child predicate for ordinary clone roots. Do not treat an empty closure
    /// as a Clone child: closures remain outside this ordinary-owned allowlist.
    fn ordinary_clone_child_supported(
        &self,
        ty: MirTyId,
        visiting: &mut BTreeSet<MirTyId>,
    ) -> bool {
        if matches!(self.types().get(ty), MirTy::Closure(_)) {
            return false;
        }
        if self.types().is_copy(ty) {
            return true;
        }
        if !visiting.insert(ty) {
            return true;
        }
        let supported = match self.types().get(ty).clone() {
            MirTy::String => true,
            MirTy::Vec(elem) | MirTy::Array(elem, _) => {
                self.ordinary_clone_child_supported(elem, visiting)
            }
            MirTy::Tuple(fields) => fields
                .iter()
                .all(|&field| self.ordinary_clone_child_supported(field, visiting)),
            MirTy::Adt(aid) if self.is_ui_handler_adt(aid) => true,
            MirTy::Adt(aid) if !self.is_ui_handle_adt(aid) => {
                let adt = self.types().adt(aid);
                adt.kind == AdtKind::Struct
                    && adt.role != AdtRole::Opaque
                    && adt
                        .fields
                        .iter()
                        .all(|field| self.ordinary_clone_child_supported(field.ty, visiting))
            }
            _ => false,
        };
        visiting.remove(&ty);
        supported
    }

    /// Monomorphized types that receive a clone fn: those that need glue and
    /// are supported. Deterministic `MirTyId` order, one entry per type.
    fn collect_clone_types(&self) -> Vec<MirTyId> {
        (0..self.types().len())
            .map(|i| MirTyId(i as u32))
            .filter(|&tid| {
                self.clone_needs_glue(tid, &mut BTreeSet::new())
                    && self.clone_supported(tid, &mut BTreeSet::new())
            })
            .collect()
    }

    /// Clone-fn name for a monomorphized MIR type: `nx_clone_<id>`. Unlike the
    /// drop adapter there is no typed sibling, so no `_void` suffix is needed;
    /// the function is already `void *`-erased (see report §4.5).
    fn clone_fn_name(&self, tid: MirTyId) -> String {
        format!("nx_clone_{}", tid.0)
    }

    /// Emits a clone of one child value. Children that need glue are cloned
    /// through their own clone fn; plain children are copied by assignment.
    /// `src` and `dst` are C lvalues of the child's type.
    fn emit_clone_child(&mut self, child: MirTyId, src: &str, dst: &str, indent: &str) {
        if self.clone_needs_glue(child, &mut BTreeSet::new()) {
            let name = self.clone_fn_name(child);
            let _ = writeln!(self.out, "{indent}{name}(&({src}), &({dst}));");
        } else {
            let _ = writeln!(self.out, "{indent}{dst} = {src};");
        }
    }

    /// Emits the clone fn for one supported monomorphized type. The fn
    /// initializes `*dst` as an independent owned clone of `*src`; prior
    /// contents of `dst` are never read or dropped (write-only contract).
    fn emit_clone_fn(&mut self, tid: MirTyId) {
        let ct = self.c_ty(tid);
        let name = self.clone_fn_name(tid);
        let _ = writeln!(self.out, "static void {name}(void *src, void *dst) {{");
        let _ = writeln!(self.out, "    {ct} *s = ({ct} *)src;");
        let _ = writeln!(self.out, "    {ct} *d = ({ct} *)dst;");
        self.out.push_str("    (void)s; (void)d;\n");
        match self.types().get(tid).clone() {
            MirTy::String => {
                // Exact-capacity copy; nx_alloc(0) yields NULL, matching an
                // empty owned String (`ptr == NULL`).
                self.out
                    .push_str("    d->ptr = (uint8_t *)nx_alloc(s->len);\n");
                self.out
                    .push_str("    if (s->len != 0) { memcpy(d->ptr, s->ptr, s->len); }\n");
                self.out.push_str("    d->len = s->len;\n");
                self.out.push_str("    d->cap = s->len;\n");
            }
            MirTy::Vec(elem) => {
                let et = self.c_ty(elem);
                let _ = writeln!(
                    self.out,
                    "    d->ptr = ({et} *)nx_alloc(s->len * sizeof({et}));"
                );
                self.out.push_str("    d->len = s->len;\n");
                self.out.push_str("    d->cap = s->len;\n");
                self.out
                    .push_str("    for (size_t i = 0; i < s->len; i++) {\n");
                self.emit_clone_child(elem, "s->ptr[i]", "d->ptr[i]", "        ");
                self.out.push_str("    }\n");
            }
            MirTy::Array(elem, len) => {
                if len > 0 {
                    let _ = writeln!(self.out, "    for (size_t i = 0; i < {len}; i++) {{");
                    self.emit_clone_child(elem, "s->data[i]", "d->data[i]", "        ");
                    self.out.push_str("    }\n");
                }
            }
            MirTy::Tuple(fields) => {
                for (i, &f) in fields.iter().enumerate() {
                    let src = format!("s->f{i}");
                    let dst = format!("d->f{i}");
                    self.emit_clone_child(f, &src, &dst, "    ");
                }
            }
            MirTy::Adt(aid) if self.is_ui_handler_adt(aid) => {
                self.out.push_str("    *d = nx_ui_handler_retain(*s);\n");
            }
            MirTy::Adt(aid) => {
                let adt = self.types().adt(aid).clone();
                for (i, f) in adt.fields.iter().enumerate() {
                    let src = format!("s->f{i}");
                    let dst = format!("d->f{i}");
                    self.emit_clone_child(f.ty, &src, &dst, "    ");
                }
            }
            _ => {}
        }
        self.out.push_str("}\n");
    }

    fn c_ty(&mut self, id: MirTyId) -> String {
        if let Some(s) = self.ty_names.get(&id) {
            return s.clone();
        }
        let s = match self.types().get(id).clone() {
            MirTy::Unit | MirTy::Never | MirTy::Error => "nx_unit".into(),
            MirTy::Bool => "bool".into(),
            MirTy::I8 => "int8_t".into(),
            MirTy::I16 => "int16_t".into(),
            MirTy::I32 => "int32_t".into(),
            MirTy::I64 => "int64_t".into(),
            MirTy::I128 => "nx_i128".into(),
            MirTy::Isize => "ptrdiff_t".into(),
            MirTy::U8 => "uint8_t".into(),
            MirTy::U16 => "uint16_t".into(),
            MirTy::U32 => "uint32_t".into(),
            MirTy::U64 => "uint64_t".into(),
            MirTy::U128 => "nx_u128".into(),
            MirTy::Usize => "size_t".into(),
            MirTy::F32 => "float".into(),
            MirTy::F64 => "double".into(),
            MirTy::Char => "uint32_t".into(),
            MirTy::Str => "nx_str".into(),
            MirTy::String => "nx_string".into(),
            MirTy::Ref(inner) => {
                let inner_ty = self.c_ty(inner);
                if inner_ty.starts_with("const ") {
                    format!("{inner_ty} *")
                } else {
                    format!("const {inner_ty} *")
                }
            }
            MirTy::MutRef(inner) => format!("{} *", self.c_ty(inner)),
            MirTy::RawPtr { mutable, inner } => {
                if self.types().is_unit(inner) {
                    if mutable {
                        "void *".into()
                    } else {
                        "const void *".into()
                    }
                } else if mutable {
                    format!("{} *", self.c_ty(inner))
                } else {
                    // `*const (*const T)` must not become `const const T * *`;
                    // only add the qualifier when the pointee is not already
                    // const-qualified at the outer level.
                    let inner_ty = self.c_ty(inner);
                    if inner_ty.starts_with("const ") {
                        format!("{inner_ty} *")
                    } else {
                        format!("const {inner_ty} *")
                    }
                }
            }
            MirTy::Box(inner) => format!("{} *", self.c_ty(inner)),
            MirTy::Shared(_) => format!("nx_sh_{}", id.0),
            MirTy::Mutex(_) => format!("nx_mx_{}", id.0),
            MirTy::LockGuard(_) => format!("nx_lg_{}", id.0),
            MirTy::Array(_, _) => format!("nx_arr_{}", id.0),
            MirTy::Slice(_) => format!("nx_sl_{}", id.0),
            MirTy::MutSlice(_) => format!("nx_msl_{}", id.0),
            MirTy::Vec(_) => format!("nx_vec_{}", id.0),
            MirTy::Range(_) => format!("nx_rng_{}", id.0),
            MirTy::Tuple(es) if es.is_empty() => "nx_unit".into(),
            MirTy::Tuple(_) => format!("nx_tup_{}", id.0),
            MirTy::UnsizedSlice(_) => format!("nx_sl_{}", id.0),
            MirTy::FnPtr { .. } => format!("nx_fn_{}", id.0),
            MirTy::Closure(cid) => format!("nx_cl_{}", cid.0),
            // UI handle adts cross the nxr_ui boundary as plain handles.
            MirTy::Adt(aid) if self.is_ui_handle_adt(aid) => "uint64_t".into(),
            MirTy::Adt(aid) => self.types().adt(aid).c_name.clone(),
            MirTy::Future(_) => format!("nx_fut_{}", id.0),
        };
        self.ty_names.insert(id, s.clone());
        s
    }

    fn emit_all_type_decls(&mut self) {
        // 1. Forward-declare every named struct so pointers resolve regardless of order.
        for adt in &self.types().adts {
            let _ = writeln!(self.out, "typedef struct {} {};", adt.c_name, adt.c_name);
        }
        for cl in &self.types().closures {
            let _ = writeln!(self.out, "typedef struct nx_cl_{0} nx_cl_{0};", cl.id.0);
        }
        let n = self.types().len();
        for i in 0..n {
            let id = MirTyId(i as u32);
            match self.types().get(id) {
                MirTy::Array(_, _) => {
                    let _ = writeln!(self.out, "typedef struct nx_arr_{0} nx_arr_{0};", i);
                }
                MirTy::Slice(_) | MirTy::UnsizedSlice(_) => {
                    let _ = writeln!(self.out, "typedef struct nx_sl_{0} nx_sl_{0};", i);
                }
                MirTy::MutSlice(_) => {
                    let _ = writeln!(self.out, "typedef struct nx_msl_{0} nx_msl_{0};", i);
                }
                MirTy::Vec(_) => {
                    let _ = writeln!(self.out, "typedef struct nx_vec_{0} nx_vec_{0};", i);
                }
                MirTy::Range(_) => {
                    let _ = writeln!(self.out, "typedef struct nx_rng_{0} nx_rng_{0};", i);
                }
                MirTy::Tuple(es) if !es.is_empty() => {
                    let _ = writeln!(self.out, "typedef struct nx_tup_{0} nx_tup_{0};", i);
                }
                MirTy::Shared(_) => {
                    let _ = writeln!(self.out, "typedef struct nx_sh_{0} nx_sh_{0};", i);
                }
                MirTy::Mutex(_) => {
                    let _ = writeln!(self.out, "typedef struct nx_mx_{0} nx_mx_{0};", i);
                }
                MirTy::LockGuard(_) => {
                    let _ = writeln!(self.out, "typedef struct nx_lg_{0} nx_lg_{0};", i);
                }
                MirTy::Future(_) => {
                    let _ = writeln!(self.out, "typedef struct nx_fut_{0} nx_fut_{0};", i);
                }
                _ => {}
            }
        }
        // Emit function-pointer typedefs (only need forward-declared struct names?
        // Actually in C11 parameters/returns can be incomplete in typedefs, and
        // we emit full bodies right below).
        self.out
            .push_str("\n/* === Function pointer typedefs === */\n");
        for i in 0..n {
            let id = MirTyId(i as u32);
            if let MirTy::FnPtr { params, ret } = self.types().get(id).clone() {
                let r = self.c_ty(ret);
                let ps = if params.is_empty() {
                    "void".into()
                } else {
                    params
                        .iter()
                        .map(|&p| self.c_ty(p))
                        .collect::<Vec<_>>()
                        .join(", ")
                };
                let _ = writeln!(self.out, "typedef {r} (*nx_fn_{i})({ps});");
            }
        }

        // 2. Emit struct definitions in topological order of by-value fields.
        self.out
            .push_str("\n/* === Aggregate type definitions === */\n");
        for i in 0..n {
            self.define_ty(MirTyId(i as u32));
        }
        for i in 0..self.types().adts.len() {
            self.define_adt(AdtId(i as u32));
        }
        for i in 0..self.types().closures.len() {
            self.define_closure(ClosureId(i as u32));
        }
    }

    fn define_ty(&mut self, id: MirTyId) {
        match self.types().get(id).clone() {
            // UI handle adts are `uint64_t` in generated code; no struct.
            MirTy::Adt(aid) if self.is_ui_handle_adt(aid) => {}
            MirTy::Adt(aid) => self.define_adt(aid),
            MirTy::Closure(cid) => self.define_closure(cid),
            MirTy::Array(elem, len) => {
                let key = format!("nx_arr_{}", id.0);
                if !self.enter_def(&key) {
                    return;
                }
                self.define_ty(elem);
                let et = self.c_ty(elem);
                if len == 0 {
                    let _ = writeln!(self.out, "struct {key} {{ uint8_t _zst; }};");
                } else {
                    let _ = writeln!(self.out, "struct {key} {{ {et} data[{len}]; }};");
                }
                self.leave_def(&key);
            }
            MirTy::Slice(elem) | MirTy::UnsizedSlice(elem) => {
                let key = format!("nx_sl_{}", id.0);
                if !self.enter_def(&key) {
                    return;
                }
                let et = self.c_ty(elem);
                let _ = writeln!(self.out, "struct {key} {{ const {et} *ptr; size_t len; }};");
                self.leave_def(&key);
            }
            MirTy::MutSlice(elem) => {
                let key = format!("nx_msl_{}", id.0);
                if !self.enter_def(&key) {
                    return;
                }
                let et = self.c_ty(elem);
                let _ = writeln!(self.out, "struct {key} {{ {et} *ptr; size_t len; }};");
                self.leave_def(&key);
            }
            MirTy::Vec(elem) => {
                let key = format!("nx_vec_{}", id.0);
                if !self.enter_def(&key) {
                    return;
                }
                let et = self.c_ty(elem);
                let _ = writeln!(
                    self.out,
                    "struct {key} {{ {et} *ptr; size_t len; size_t cap; }};"
                );
                self.leave_def(&key);
            }
            MirTy::Range(elem) => {
                let key = format!("nx_rng_{}", id.0);
                if !self.enter_def(&key) {
                    return;
                }
                self.define_ty(elem);
                let et = self.c_ty(elem);
                let _ = writeln!(
                    self.out,
                    "struct {key} {{ {et} start; {et} end; bool inclusive; }};"
                );
                self.leave_def(&key);
            }
            MirTy::Tuple(es) if !es.is_empty() => {
                let key = format!("nx_tup_{}", id.0);
                if !self.enter_def(&key) {
                    return;
                }
                for &e in &es {
                    self.define_ty(e);
                }
                let _ = write!(self.out, "struct {key} {{ ");
                for (i, &e) in es.iter().enumerate() {
                    let et = self.c_ty(e);
                    let _ = write!(self.out, "{et} f{i}; ");
                }
                self.out.push_str("};\n");
                self.leave_def(&key);
            }
            MirTy::Shared(_) => {
                let key = format!("nx_sh_{}", id.0);
                if !self.enter_def(&key) {
                    return;
                }
                let _ = writeln!(self.out, "struct {key} {{ nx_shared_hdr *hdr; }};");
                self.leave_def(&key);
            }
            MirTy::Mutex(_) => {
                let key = format!("nx_mx_{}", id.0);
                if !self.enter_def(&key) {
                    return;
                }
                let _ = writeln!(self.out, "struct {key} {{ nx_mutex_hdr *hdr; }};");
                self.leave_def(&key);
            }
            MirTy::LockGuard(_) => {
                let key = format!("nx_lg_{}", id.0);
                if !self.enter_def(&key) {
                    return;
                }
                let _ = writeln!(self.out, "struct {key} {{ nx_mutex_hdr *hdr; }};");
                self.leave_def(&key);
            }
            MirTy::Future(_) => {
                let key = format!("nx_fut_{}", id.0);
                if !self.enter_def(&key) {
                    return;
                }
                // Type-erased handle to a heap frame (9B.5b): `poll`/`drop`
                // are the async fn's generated functions, `out` points at the
                // frame's output slot, and `size` is the frame size in bytes.
                let _ = writeln!(
                    self.out,
                    "struct {key} {{ nx_ui_task_poll_fn poll; nx_ui_erased_drop drop; void *frame; void *out; size_t size; }};"
                );
                self.leave_def(&key);
            }
            _ => {}
        }
    }

    fn define_adt(&mut self, id: AdtId) {
        let adt = self.types().adt(id).clone();
        if !self.enter_def(&adt.c_name) {
            return;
        }
        match adt.kind {
            AdtKind::Struct => {
                for f in &adt.fields {
                    self.define_ty(f.ty);
                }
                let _ = writeln!(self.out, "struct {} {{", adt.c_name);
                if adt.fields.is_empty() {
                    self.out.push_str("    uint8_t _zst;\n");
                } else {
                    for (i, f) in adt.fields.iter().enumerate() {
                        let ft = self.c_ty(f.ty);
                        let _ = writeln!(self.out, "    {ft} f{i};");
                    }
                }
                self.out.push_str("};\n");
            }
            AdtKind::Enum => {
                for v in &adt.variants {
                    for &t in &v.fields {
                        self.define_ty(t);
                    }
                }
                let has_payload = adt.variants.iter().any(|v| !v.fields.is_empty());
                let _ = writeln!(self.out, "struct {} {{", adt.c_name);
                self.out.push_str("    uint32_t tag;\n");
                if has_payload {
                    self.out.push_str("    union {\n");
                    for (vi, v) in adt.variants.iter().enumerate() {
                        if v.fields.is_empty() {
                            let _ = writeln!(self.out, "        uint8_t v{vi}_zst;");
                        } else {
                            self.out.push_str("        struct { ");
                            for (fi, &t) in v.fields.iter().enumerate() {
                                let ft = self.c_ty(t);
                                let _ = write!(self.out, "{ft} f{fi}; ");
                            }
                            let _ = writeln!(self.out, "}} v{vi};");
                        }
                    }
                    self.out.push_str("    } data;\n");
                }
                self.out.push_str("};\n");
            }
        }
        self.leave_def(&adt.c_name);
    }

    fn define_closure(&mut self, id: ClosureId) {
        let cl = self.types().closure(id).clone();
        let key = format!("nx_cl_{}", id.0);
        if !self.enter_def(&key) {
            return;
        }
        for f in &cl.env_fields {
            self.define_ty(f.ty);
        }
        let _ = writeln!(self.out, "struct {key} {{");
        if cl.env_fields.is_empty() {
            self.out.push_str("    uint8_t _zst;\n");
        } else {
            for (i, f) in cl.env_fields.iter().enumerate() {
                let ft = self.c_ty(f.ty);
                let _ = writeln!(self.out, "    {ft} f{i};");
            }
            for (i, f) in cl.env_fields.iter().enumerate() {
                if self.types().needs_drop(f.ty) {
                    if let Some(leaves) = self.capture_decomposable_leaves(f.ty) {
                        for leaf in &leaves {
                            let name = Self::capture_leaf_flag_name(i, leaf);
                            let _ = writeln!(self.out, "    bool {name};");
                        }
                    } else {
                        let _ = writeln!(self.out, "    bool _owned{i};");
                    }
                }
            }
        }
        self.out.push_str("};\n");
        self.leave_def(&key);
    }

    fn enter_def(&mut self, key: &str) -> bool {
        if self.emitted_defs.contains(key) || self.visiting_defs.contains(key) {
            return false;
        }
        self.visiting_defs.insert(key.to_string());
        true
    }

    fn leave_def(&mut self, key: &str) {
        self.visiting_defs.remove(key);
        self.emitted_defs.insert(key.to_string());
    }

    fn emit_extern_decl(&mut self, id: ExternId) {
        let ext = &self.program.externs[id.0 as usize];
        // Note: avoid colliding with standard `<stdlib.h>` / `<stdio.h>` / `<math.h>`
        // / `<string.h>` declarations only if signatures match; emitting the exact
        // `extern` C prototype works when types match C11 headers.
        let ret = if self.types().is_unit(ext.ret) || self.types().is_never(ext.ret) {
            "void".into()
        } else {
            self.c_ty(ext.ret)
        };
        let params = if ext.params.is_empty() {
            "void".into()
        } else {
            ext.params
                .iter()
                .map(|&p| self.c_ty(p))
                .collect::<Vec<_>>()
                .join(", ")
        };
        let _ = writeln!(self.out, "extern {ret} {}({params});", ext.name);
    }

    fn emit_drop_helper(&mut self, tid: MirTyId) {
        let ct = self.c_ty(tid);
        let _ = writeln!(self.out, "static void nx_drop_{}({ct} *p) {{", tid.0);
        self.out.push_str("    if (p == NULL) return;\n");
        match self.types().get(tid).clone() {
            MirTy::String => {
                self.out.push_str("    nx_string_drop(p);\n");
            }
            MirTy::Future(_) => {
                self.out.push_str("    if (p->frame != NULL) {\n");
                self.out.push_str("        p->drop(p->frame);\n");
                self.out.push_str("        nx_free(p->frame);\n");
                self.out.push_str("        p->frame = NULL;\n");
                self.out.push_str("    }\n");
            }
            MirTy::Adt(aid) if self.is_ui_handler_adt(aid) => {
                self.out.push_str("    nx_ui_handler_drop(*p);\n");
            }
            MirTy::Box(elem) => {
                self.out.push_str("    if (*p != NULL) {\n");
                if self.types().needs_drop(elem) {
                    let _ = writeln!(self.out, "        nx_drop_{}(*p);", elem.0);
                }
                self.out.push_str("        nx_free(*p);\n");
                self.out.push_str("        *p = NULL;\n");
                self.out.push_str("    }\n");
            }
            MirTy::Vec(elem) => {
                if self.types().needs_drop(elem) {
                    self.out
                        .push_str("    for (size_t i = 0; i < p->len; i++) {\n");
                    let _ = writeln!(self.out, "        nx_drop_{}(&p->ptr[i]);", elem.0);
                    self.out.push_str("    }\n");
                }
                self.out.push_str("    nx_free(p->ptr);\n");
                self.out
                    .push_str("    p->ptr = NULL; p->len = 0; p->cap = 0;\n");
            }
            MirTy::Shared(elem) => {
                let et = self.c_ty(elem);
                self.out.push_str(
                    "    if (p->hdr != NULL && atomic_fetch_sub(&p->hdr->count, 1) == 1) {\n",
                );
                if self.types().needs_drop(elem) {
                    let _ = writeln!(
                        self.out,
                        "        {et} *val = ({et} *)((uint8_t *)p->hdr + sizeof(nx_shared_hdr));"
                    );
                    let _ = writeln!(self.out, "        nx_drop_{}(val);", elem.0);
                }
                self.out.push_str("        nx_free(p->hdr);\n");
                self.out.push_str("    }\n");
                self.out.push_str("    p->hdr = NULL;\n");
            }
            MirTy::Mutex(elem) => {
                let et = self.c_ty(elem);
                self.out.push_str("    if (p->hdr != NULL) {\n");
                if self.types().needs_drop(elem) {
                    let _ = writeln!(
                        self.out,
                        "        {et} *val = ({et} *)((uint8_t *)p->hdr + sizeof(nx_mutex_hdr));"
                    );
                    let _ = writeln!(self.out, "        nx_drop_{}(val);", elem.0);
                }
                self.out.push_str("        nx_free(p->hdr);\n");
                self.out.push_str("        p->hdr = NULL;\n");
                self.out.push_str("    }\n");
            }
            MirTy::LockGuard(_) => {
                self.out.push_str("    if (p->hdr != NULL) {\n");
                self.out
                    .push_str("        atomic_store(&p->hdr->locked, false);\n");
                self.out.push_str("        p->hdr = NULL;\n");
                self.out.push_str("    }\n");
            }
            MirTy::Array(elem, len) => {
                if self.types().needs_drop(elem) && len > 0 {
                    let _ = writeln!(self.out, "    for (size_t i = 0; i < {len}; i++) {{");
                    let _ = writeln!(self.out, "        nx_drop_{}(&p->data[i]);", elem.0);
                    self.out.push_str("    }\n");
                }
            }
            MirTy::Tuple(es) => {
                for (i, &e) in es.iter().enumerate() {
                    if self.types().needs_drop(e) {
                        let _ = writeln!(self.out, "    nx_drop_{}(&p->f{i});", e.0);
                    }
                }
            }
            MirTy::Closure(cid) => {
                let cl = self.types().closure(cid).clone();
                for (i, f) in cl.env_fields.iter().enumerate() {
                    if !self.types().needs_drop(f.ty) {
                        continue;
                    }
                    if let Some(leaves) = self.capture_decomposable_leaves(f.ty) {
                        // Declaration order; only still-owned leaves are
                        // destroyed — the per-leaf bits stay exact.
                        for leaf in &leaves {
                            let flag = Self::capture_leaf_flag_name(i, leaf);
                            let env = "(*p)";
                            let access = Self::capture_leaf_access(env, i, &leaf.path);
                            let _ = writeln!(self.out, "    if (p->{flag}) {{");
                            let _ = writeln!(self.out, "        p->{flag} = false;");
                            let _ =
                                writeln!(self.out, "        nx_drop_{}(&({access}));", leaf.ty.0);
                            let _ = writeln!(self.out, "    }}");
                        }
                    } else {
                        let _ = writeln!(self.out, "    if (p->_owned{i}) {{");
                        let _ = writeln!(self.out, "        p->_owned{i} = false;");
                        let _ = writeln!(self.out, "        nx_drop_{}(&p->f{i});", f.ty.0);
                        let _ = writeln!(self.out, "    }}");
                    }
                }
            }
            MirTy::Adt(aid) => {
                let adt = self.types().adt(aid).clone();
                if let Some(dfn) = adt.drop_fn {
                    let mangled = &self.program.functions[dfn.0 as usize].mangled_name;
                    let _ = writeln!(self.out, "    (void){mangled}(p);");
                }
                match adt.kind {
                    AdtKind::Struct => {
                        for (i, f) in adt.fields.iter().enumerate() {
                            if self.types().needs_drop(f.ty) {
                                let _ = writeln!(self.out, "    nx_drop_{}(&p->f{i});", f.ty.0);
                            }
                        }
                    }
                    AdtKind::Enum => {
                        if adt.variants.iter().any(|v| !v.fields.is_empty()) {
                            self.out.push_str("    switch (p->tag) {\n");
                            for (vi, v) in adt.variants.iter().enumerate() {
                                let has_drop = v.fields.iter().any(|&t| self.types().needs_drop(t));
                                if has_drop {
                                    let _ = writeln!(self.out, "        case {vi}u:");
                                    for (fi, &t) in v.fields.iter().enumerate() {
                                        if self.types().needs_drop(t) {
                                            let _ = writeln!(
                                                self.out,
                                                "            nx_drop_{}(&p->data.v{vi}.f{fi});",
                                                t.0
                                            );
                                        }
                                    }
                                    self.out.push_str("            break;\n");
                                }
                            }
                            self.out.push_str("        default: break;\n    }\n");
                        }
                    }
                }
            }
            _ => {}
        }
        self.out.push_str("}\n");
    }

    fn emit_fn_sig(&mut self, f: &MirFn, with_param_names: bool) {
        let vis = match f.linkage {
            Linkage::Exported => "NX_EXPORT ",
            Linkage::Internal => "static ",
        };
        let ret_ty = match &f.async_frame {
            Some(af) => af.future_ty,
            None => f.locals[0].ty,
        };
        let ret = self.c_ty(ret_ty);
        let _ = write!(self.out, "{vis}{ret} {}(", f.mangled_name);
        if f.arg_count == 0 {
            self.out.push_str("void");
        } else {
            for i in 0..f.arg_count {
                if i > 0 {
                    self.out.push_str(", ");
                }
                let pt = self.c_ty(f.locals[1 + i].ty);
                if with_param_names {
                    let _ = write!(self.out, "{pt} _l{}", 1 + i);
                } else {
                    self.out.push_str(&pt);
                }
            }
        }
        self.out.push(')');
    }

    /// Scalar types that a composed component property may carry.
    fn is_scalar_ty(&self, tid: MirTyId) -> bool {
        matches!(
            self.types().get(tid),
            MirTy::Bool
                | MirTy::I8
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
                | MirTy::Usize
                | MirTy::F32
                | MirTy::F64
                | MirTy::Char
        )
    }

    /// Shape of a component function that can be registered as a composed
    /// child: every property is a scalar (by value or `borrow`) or a
    /// `take Handler<E>`. Other property kinds keep the direct call and are
    /// not re-renderable by the runtime (documented limitation).
    /// STATE_MODEL §5.4 (Q1): a `borrow` property of a component called at an
    /// element site is stored in child-owned storage only when its referent
    /// is a scalar or a `Copy` value (bytewise copy into the env).
    fn borrow_prop_storable(&self, inner: MirTyId) -> bool {
        if self.is_scalar_ty(inner) {
            return true;
        }
        let copy_value = self.types().is_copy(inner)
            && !matches!(self.types().get(inner), MirTy::Ref(_) | MirTy::Str);
        copy_value
            && !matches!(self.types().get(inner), MirTy::Adt(aid) if self.is_ui_handler_adt(*aid))
    }

    /// STATE_MODEL §5.4 (Q1): a `str` view whose value is a string literal.
    /// A `borrow str` parameter reaches the callee as a `str` value (the view
    /// itself), so the argument is literal when it is a `str` constant, or a
    /// local assigned exactly once from one (through `Use` copies). The bytes
    /// are static, so storing the `nx_str` value is safe. A parameter, a call
    /// result, or a local with several definitions is not a literal.
    fn is_str_literal_arg(caller: &MirFn, arg: &Operand) -> bool {
        let mut defs: BTreeMap<LocalId, Vec<Option<&Rvalue>>> = BTreeMap::new();
        for bb in &caller.blocks {
            for st in &bb.statements {
                if let StatementKind::Assign(place, rv) = &st.kind {
                    let entry = if place.projections.is_empty() {
                        Some(rv)
                    } else {
                        None
                    };
                    defs.entry(place.local).or_default().push(entry);
                }
            }
            if let Some(term) = &bb.terminator
                && let TerminatorKind::Call { destination, .. } = &term.kind
            {
                defs.entry(destination.local).or_default().push(None);
            }
        }
        let single = |l: LocalId| -> Option<&Rvalue> {
            match defs.get(&l) {
                Some(v) if v.len() == 1 => v[0],
                _ => None,
            }
        };
        let mut cur: Operand = arg.clone();
        // Bounded walk: MIR copy chains are short; a cycle or a long chain is
        // conservatively not a literal.
        for _ in 0..16 {
            match &cur {
                Operand::Constant(MirConst {
                    value: MirConstVal::Str(_),
                    ..
                }) => return true,
                Operand::Copy(p) | Operand::Move(p) if p.projections.is_empty() => {
                    match single(p.local) {
                        Some(Rvalue::Use(next)) => cur = next.clone(),
                        _ => return false,
                    }
                }
                _ => return false,
            }
        }
        false
    }

    /// Q1 enforcement (UI_LANGUAGE §4.2, §9.6): every element site that
    /// passes a `borrow` property to a user component must pass a storable
    /// value (see [`Self::borrow_prop_storable`]) or a direct string literal.
    /// Any other view would be read after the caller's frame returns. The
    /// sema check is the proper home (frozen stage; follow-up), so this gate
    /// reports E0412 at the element call.
    fn check_composed_borrow_args(&mut self) {
        let program = self.program;
        let mut errors: Vec<(Span, String)> = Vec::new();
        for caller in &program.functions {
            for bb in &caller.blocks {
                let Some(term) = &bb.terminator else { continue };
                let TerminatorKind::Call {
                    func: Callee::Direct(fid),
                    args,
                    ..
                } = &term.kind
                else {
                    continue;
                };
                let Some(callee) = program.functions.get(fid.0 as usize) else {
                    continue;
                };
                if self.component_context(callee).is_none() {
                    continue;
                }
                for (k, arg) in args.iter().skip(1).enumerate() {
                    let Some(decl) = callee.locals.get(2 + k) else {
                        continue;
                    };
                    let ok = match self.types().get(decl.ty).clone() {
                        // `borrow` of a sized value: a scalar or Copy value
                        // is stored by value in the child's env.
                        MirTy::Ref(inner) => self.borrow_prop_storable(inner),
                        // `borrow str` is a `str` view by value: literal only.
                        MirTy::Str => Self::is_str_literal_arg(caller, arg),
                        _ => continue,
                    };
                    if ok {
                        continue;
                    }
                    let prop = decl.name.clone().unwrap_or_else(|| format!("#{k}"));
                    errors.push((
                        term.span,
                        format!(
                            "E0412: `borrow` property `{prop}` of component `{}` receives a view \
                             that is not stored by value or a direct string literal; a non-Copy \
                             borrow cannot live in child storage across an element boundary \
                             (UI_LANGUAGE §4.2, STATE_MODEL §5.4). Pass a `take` value or a literal.",
                            callee.source_name
                        ),
                    ));
                }
            }
        }
        for (span, msg) in errors {
            self.err("E0412", span, msg);
        }
    }

    fn composed_shape(&mut self, fid: u32) -> Option<ComposedShape> {
        let f = self.program.functions.get(fid as usize)?;
        self.component_context(f)?;
        if f.arg_count == 0 {
            return None;
        }
        let ret_ty = f.locals[0].ty;
        if self.c_ty(ret_ty) != "uint64_t" {
            return None;
        }
        let prop_tys: Vec<MirTyId> = (1..f.arg_count).map(|i| f.locals[1 + i].ty).collect();
        let mut props = Vec::with_capacity(prop_tys.len());
        for ty in prop_tys {
            let mirty = self.types().get(ty).clone();
            let entry = match mirty {
                MirTy::Ref(inner) if self.borrow_prop_storable(inner) => {
                    (PropPass::Pointer, self.c_ty(inner))
                }
                // A `borrow str` view is stored by value. Non-literal views
                // are rejected by `check_composed_borrow_args` before this
                // runs, so the stored bytes are always static.
                MirTy::Str => (PropPass::Value, self.c_ty(ty)),
                MirTy::Adt(aid) if self.is_ui_handler_adt(aid) => {
                    (PropPass::Handler, "uint64_t".to_string())
                }
                MirTy::Vec(elem) if self.is_ui_node_ty(elem) => {
                    (PropPass::NodeVec(ty), self.c_ty(ty))
                }
                _ if self.is_scalar_ty(ty) => (PropPass::Value, self.c_ty(ty)),
                _ if self.owned_prop_supported(ty) => (PropPass::Owned(ty), self.c_ty(ty)),
                _ => return None,
            };
            props.push(entry);
        }
        Some(ComposedShape { props })
    }

    /// Find every composed component reached by a direct call, once.
    fn collect_composed(&mut self) {
        let mut found: BTreeMap<u32, ComposedShape> = BTreeMap::new();
        for f in &self.program.functions {
            for bb in &f.blocks {
                let Some(term) = &bb.terminator else { continue };
                let TerminatorKind::Call {
                    func: Callee::Direct(fid),
                    args,
                    ..
                } = &term.kind
                else {
                    continue;
                };
                if found.contains_key(&fid.0) {
                    continue;
                }
                let Some(shape) = self.composed_shape(fid.0) else {
                    continue;
                };
                if args.len() == 1 + shape.props.len() {
                    found.insert(fid.0, shape);
                }
            }
        }
        self.composed = found;
    }

    /// Env struct, render thunk, and drop glue for each composed component.
    /// The thunk unpacks the env and calls the component function; a
    /// `take Handler` field is retained per call so the env keeps its own
    /// reference.
    fn emit_composed_glue(&mut self) {
        self.collect_composed();
        if self.composed.is_empty() {
            return;
        }
        self.out
            .push_str("\n/* === Composed component env, render thunks, drop glue === */\n");
        let entries: Vec<(u32, ComposedShape)> =
            self.composed.iter().map(|(k, v)| (*k, v.clone())).collect();
        for (fid, shape) in entries {
            let mangled = self.program.functions[fid as usize].mangled_name.clone();
            let _ = writeln!(self.out, "typedef struct nx_cenv_{fid} {{");
            if shape.props.is_empty() {
                // A C struct needs a member; the 1-byte pad keeps the env
                // non-null so `nx_ui_component_env` is always valid.
                self.out.push_str("    uint8_t _unused;\n");
            }
            for (i, (_, ct)) in shape.props.iter().enumerate() {
                let _ = writeln!(self.out, "    {ct} f{i};");
            }
            let _ = writeln!(self.out, "}} nx_cenv_{fid};");
            let _ = writeln!(
                self.out,
                "static uint64_t nx_cr_{fid}(nx_ui_component_id _c, void *_env);"
            );
            let _ = writeln!(self.out, "static void nx_cd_{fid}(void *_env);");

            // The body consumes its by-value arguments, so an owned argument is
            // cloned from the env for each render; the env keeps its copy.
            let mut call_args = vec!["_c".to_string()];
            let mut copies = String::new();
            for (i, (pass, ct)) in shape.props.iter().enumerate() {
                call_args.push(match pass {
                    PropPass::Pointer => format!("&_e->f{i}"),
                    PropPass::Value => format!("_e->f{i}"),
                    PropPass::Handler => format!("nx_ui_handler_retain(_e->f{i})"),
                    PropPass::NodeVec(tid) | PropPass::Owned(tid) => {
                        let _ = writeln!(
                            copies,
                            "    {ct} _k{i};\n    nx_clone_{}(&_e->f{i}, &_k{i});",
                            tid.0
                        );
                        format!("_k{i}")
                    }
                });
            }
            let _ = writeln!(
                self.out,
                "static uint64_t nx_cr_{fid}(nx_ui_component_id _c, void *_env) {{\n    nx_cenv_{fid} *_e = (nx_cenv_{fid} *)_env;\n    (void)_e;\n{copies}    return {mangled}({});\n}}",
                call_args.join(", ")
            );
            let mut drops = String::new();
            for (i, (pass, _)) in shape.props.iter().enumerate() {
                match pass {
                    PropPass::Handler => {
                        let _ = writeln!(drops, "    nx_ui_handler_drop(_e->f{i});");
                    }
                    PropPass::NodeVec(tid) => {
                        let _ = writeln!(
                            drops,
                            "    nx_ui_node_unpin_many(_e->f{i}.ptr, _e->f{i}.len);\n    nx_drop_{}(&_e->f{i});",
                            tid.0
                        );
                    }
                    PropPass::Owned(tid) => {
                        let _ = writeln!(drops, "    nx_drop_{}(&_e->f{i});", tid.0);
                    }
                    PropPass::Pointer | PropPass::Value => {}
                }
            }
            let _ = writeln!(
                self.out,
                "static void nx_cd_{fid}(void *_env) {{\n    nx_cenv_{fid} *_e = (nx_cenv_{fid} *)_env;\n    (void)_e;\n{drops}}}"
            );
        }
    }

    /// Component functions are lowered as ordinary MIR functions with a
    /// hidden, first `__ctx: ui::Context` parameter.  Recognize that exact
    /// hidden parameter rather than changing the frozen HIR/MIR schemas.
    fn component_context(&self, f: &MirFn) -> Option<LocalId> {
        if f.arg_count == 0 {
            return None;
        }
        let param = f.locals.get(1)?;
        if param.name.as_deref() != Some("__ctx") {
            return None;
        }
        let MirTy::Adt(aid) = self.types().get(param.ty) else {
            return None;
        };
        if self.types().adt(*aid).source_def == Some(DEF_UI_CONTEXT) {
            Some(param.id)
        } else {
            None
        }
    }

    fn collect_partial_drop_roots(&mut self) {
        let mut functions = BTreeMap::new();
        for f in &self.program.functions {
            let mut candidate_roots = BTreeSet::new();
            for block in &f.blocks {
                for statement in &block.statements {
                    if let StatementKind::Assign(_, rvalue) = &statement.kind {
                        self.collect_partial_move_roots_in_rvalue(f, rvalue, &mut candidate_roots);
                    }
                }
                if let Some(terminator) = &block.terminator {
                    self.collect_partial_move_roots_in_terminator(
                        f,
                        &terminator.kind,
                        &mut candidate_roots,
                    );
                }
            }

            let mut roots = BTreeMap::new();
            for local in candidate_roots {
                let Some(decl) = f.locals.get(local.0 as usize) else {
                    continue;
                };
                let leaves = self.partial_drop_leaves(decl.ty);
                if !leaves.is_empty() {
                    roots.insert(local, leaves);
                }
            }
            functions.insert(f.id, roots);
        }
        self.partial_drop_roots = functions;
    }

    fn collect_partial_move_roots_in_rvalue(
        &self,
        f: &MirFn,
        rvalue: &Rvalue,
        roots: &mut BTreeSet<LocalId>,
    ) {
        let mut record = |operand: &Operand| self.record_partial_move_root(f, operand, roots);
        match rvalue {
            Rvalue::Use(operand) | Rvalue::UnaryOp(_, operand) => record(operand),
            Rvalue::BinaryOp(_, left, right) => {
                record(left);
                record(right);
            }
            Rvalue::Cast { operand, .. } => record(operand),
            Rvalue::Aggregate(_, operands) => {
                for operand in operands {
                    record(operand);
                }
            }
            Rvalue::Ref { .. }
            | Rvalue::AddressOf { .. }
            | Rvalue::Discriminant(_)
            | Rvalue::Len(_) => {}
        }
    }

    fn collect_partial_move_roots_in_terminator(
        &self,
        f: &MirFn,
        terminator: &TerminatorKind,
        roots: &mut BTreeSet<LocalId>,
    ) {
        let mut record = |operand: &Operand| self.record_partial_move_root(f, operand, roots);
        match terminator {
            TerminatorKind::SwitchInt { discr, .. } => record(discr),
            TerminatorKind::Call { func, args, .. } => {
                if let Callee::Indirect(operand) = func {
                    record(operand);
                }
                for operand in args {
                    record(operand);
                }
            }
            TerminatorKind::Assert { cond, .. } => record(cond),
            TerminatorKind::Abort { msg } => record(msg),
            TerminatorKind::Suspend { value, .. } => record(value),
            TerminatorKind::Goto { .. } | TerminatorKind::Return | TerminatorKind::Unreachable => {}
        }
    }

    fn record_partial_move_root(
        &self,
        f: &MirFn,
        operand: &Operand,
        roots: &mut BTreeSet<LocalId>,
    ) {
        let Operand::Move(place) = operand else {
            return;
        };
        if place.projections.is_empty()
            || !place
                .projections
                .iter()
                .all(|projection| matches!(projection, Projection::Field(..)))
        {
            return;
        }
        if place_ty(self.types(), f, place).is_ok_and(|ty| !self.types().is_copy(ty)) {
            roots.insert(place.local);
        }
    }

    fn partial_drop_leaves(&self, root_ty: MirTyId) -> Vec<PartialDropLeaf> {
        let root_is_decomposable = match self.types().get(root_ty) {
            MirTy::Tuple(_) => true,
            MirTy::Adt(adt_id) => {
                let adt = self.types().adt(*adt_id);
                adt.kind == AdtKind::Struct && adt.drop_fn.is_none()
            }
            _ => false,
        };
        if !root_is_decomposable {
            return Vec::new();
        }
        let mut leaves = Vec::new();
        self.collect_partial_drop_leaves(root_ty, &mut Vec::new(), &mut leaves);
        leaves
    }

    fn collect_partial_drop_leaves(
        &self,
        ty: MirTyId,
        path: &mut Vec<(usize, MirTyId)>,
        leaves: &mut Vec<PartialDropLeaf>,
    ) {
        if !self.types().needs_drop(ty) {
            return;
        }
        match self.types().get(ty).clone() {
            MirTy::Tuple(fields) => {
                for (index, field_ty) in fields.into_iter().enumerate() {
                    path.push((index, field_ty));
                    self.collect_partial_drop_leaves(field_ty, path, leaves);
                    path.pop();
                }
            }
            MirTy::Adt(adt_id) => {
                let adt = self.types().adt(adt_id).clone();
                if adt.kind == AdtKind::Struct && adt.drop_fn.is_none() {
                    for (index, field) in adt.fields.iter().enumerate() {
                        path.push((index, field.ty));
                        self.collect_partial_drop_leaves(field.ty, path, leaves);
                        path.pop();
                    }
                } else {
                    leaves.push(PartialDropLeaf {
                        path: path.clone(),
                        ty,
                    });
                }
            }
            _ => leaves.push(PartialDropLeaf {
                path: path.clone(),
                ty,
            }),
        }
    }

    fn partial_drop_flag_name(local: LocalId, leaf: &PartialDropLeaf) -> String {
        let suffix = if leaf.path.is_empty() {
            "root".to_string()
        } else {
            leaf.path
                .iter()
                .map(|(index, _)| format!("f{index}"))
                .collect::<Vec<_>>()
                .join("_")
        };
        format!("_nx_pmdrop_l{}_{}", local.0, suffix)
    }

    fn partial_drop_flag_expr(&self, f: &MirFn, local: LocalId, leaf: &PartialDropLeaf) -> String {
        let name = Self::partial_drop_flag_name(local, leaf);
        if f.async_frame.is_some() {
            format!("fr->{name}")
        } else {
            name
        }
    }

    fn partial_drop_leaf_place(local: LocalId, leaf: &PartialDropLeaf) -> Place {
        let mut place = Place::local(local);
        for &(index, ty) in &leaf.path {
            place.projections.push(Projection::Field(index, ty));
        }
        place
    }

    /// ADR-0049: a captured field whose type is a decomposable aggregate
    /// (tuple or struct without user-defined `Drop`) gets one ownership bit
    /// per drop-bearing leaf, instead of a single `._owned{i}` bit. Returns
    /// the leaves (in declaration order) for such captures, or `None` for
    /// captures that keep the single whole-capture bit.
    fn capture_decomposable_leaves(&self, ty: MirTyId) -> Option<Vec<PartialDropLeaf>> {
        let decomposable = match self.types().get(ty) {
            MirTy::Tuple(_) => true,
            MirTy::Adt(adt_id) => {
                let adt = self.types().adt(*adt_id);
                adt.kind == AdtKind::Struct && adt.drop_fn.is_none()
            }
            _ => false,
        };
        if !decomposable {
            return None;
        }
        let leaves = self.partial_drop_leaves(ty);
        (!leaves.is_empty()).then_some(leaves)
    }

    fn capture_leaf_flag_name(capture: usize, leaf: &PartialDropLeaf) -> String {
        let suffix = leaf
            .path
            .iter()
            .map(|(index, _)| format!("f{index}"))
            .collect::<Vec<_>>()
            .join("_");
        format!("_owned{capture}_{suffix}")
    }

    fn capture_leaf_access(
        env_expr: &str,
        capture: usize,
        leaf_path: &[(usize, MirTyId)],
    ) -> String {
        let mut access = format!("({env_expr}).f{capture}");
        for &(index, _) in leaf_path {
            access = format!("({access}).f{index}");
        }
        access
    }

    /// The shared static struct/tuple walk (mirrors the MIR verifier's
    /// `static_field_path_ok`): every projection must be a static `Field`
    /// whose declared type matches, and every strict container must be a
    /// tuple or a struct without user-defined `Drop`.
    fn static_field_path_ok(
        types: &MirTypeArena,
        start_ty: MirTyId,
        projections: &[Projection],
    ) -> bool {
        let mut current = start_ty;
        for projection in projections {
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
        true
    }

    /// ADR-0049 (mirrors the verifier's `capture_static_move_is_supported`):
    /// whether a capture-rooted place's projections after
    /// `Deref Field capture` are all static struct/tuple `Field`s with no
    /// user-defined `Drop` in any strict container.
    fn capture_static_submove_supported(
        &self,
        cid: ClosureId,
        field: usize,
        place: &Place,
    ) -> bool {
        if place.projections.len() < 3 {
            return false;
        }
        let Some(capture_ty) = self
            .types()
            .closure(cid)
            .env_fields
            .get(field)
            .map(|env_field| env_field.ty)
        else {
            return false;
        };
        Self::static_field_path_ok(self.types(), capture_ty, &place.projections[2..])
    }

    /// The static `Field` projection indices of `projections`, or `None` if
    /// any projection is dynamic, a dereference or a `VariantField`.
    fn capture_static_sub_path(projections: &[Projection]) -> Option<Vec<usize>> {
        projections
            .iter()
            .map(|projection| match projection {
                Projection::Field(index, _) => Some(*index),
                _ => None,
            })
            .collect()
    }

    /// Emit leaf-bit clears for `leaves` of capture `field` whose leaf path
    /// starts with `prefix`, in declaration order, rooted at the environment
    /// expression `env`. `prefix` is empty for a complete-capture move.
    fn emit_capture_leaf_flags_cleared_for(
        &mut self,
        env: &str,
        cid: ClosureId,
        field: usize,
        prefix: &[usize],
    ) {
        let capture_ty = match self
            .types()
            .closure(cid)
            .env_fields
            .get(field)
            .map(|env_field| env_field.ty)
        {
            Some(capture_ty) => capture_ty,
            None => return,
        };
        if let Some(leaves) = self.capture_decomposable_leaves(capture_ty) {
            for leaf in &leaves {
                let leaf_path: Vec<usize> = leaf.path.iter().map(|(index, _)| *index).collect();
                if !leaf_path.starts_with(prefix) {
                    continue;
                }
                let name = Self::capture_leaf_flag_name(field, leaf);
                let _ = writeln!(self.out, "    ({env}).{name} = false;");
            }
        } else if prefix.is_empty() {
            let _ = writeln!(self.out, "    ({env})._owned{field} = false;");
        }
    }

    /// Emit leaf-bit sets for `leaves` of capture `field` whose leaf path
    /// starts with `prefix`, in declaration order, rooted at the environment
    /// expression `env`.
    fn emit_capture_leaf_flags_initialized_for_write(
        &mut self,
        env: &str,
        cid: ClosureId,
        field: usize,
        prefix: &[usize],
    ) {
        let capture_ty = match self
            .types()
            .closure(cid)
            .env_fields
            .get(field)
            .map(|env_field| env_field.ty)
        {
            Some(capture_ty) => capture_ty,
            None => return,
        };
        if let Some(leaves) = self.capture_decomposable_leaves(capture_ty) {
            for leaf in &leaves {
                let leaf_path: Vec<usize> = leaf.path.iter().map(|(index, _)| *index).collect();
                if !leaf_path.starts_with(prefix) {
                    continue;
                }
                let name = Self::capture_leaf_flag_name(field, leaf);
                let _ = writeln!(self.out, "    ({env}).{name} = true;");
            }
        } else if prefix.is_empty() {
            let _ = writeln!(self.out, "    ({env})._owned{field} = true;");
        }
    }

    /// Emit the still-owned-leaf drops for capture `field` under `prefix`,
    /// flag-guarded, in declaration order, rooted at the environment
    /// expression `env`. ADR-0048 Decision 4(a) analogue for capture leaves.
    fn emit_capture_drop_leaves_prefix(
        &mut self,
        env: &str,
        cid: ClosureId,
        field: usize,
        prefix: &[usize],
        indent: &str,
    ) {
        let capture_ty = match self
            .types()
            .closure(cid)
            .env_fields
            .get(field)
            .map(|env_field| env_field.ty)
        {
            Some(capture_ty) => capture_ty,
            None => return,
        };
        if let Some(leaves) = self.capture_decomposable_leaves(capture_ty) {
            for leaf in &leaves {
                let leaf_path: Vec<usize> = leaf.path.iter().map(|(index, _)| *index).collect();
                if !leaf_path.starts_with(prefix) {
                    continue;
                }
                let flag = Self::capture_leaf_flag_name(field, leaf);
                let access = Self::capture_leaf_access(env, field, &leaf.path);
                let _ = writeln!(self.out, "{indent}if (({env}).{flag}) {{");
                let _ = writeln!(self.out, "{indent}    ({env}).{flag} = false;");
                let _ = writeln!(self.out, "{indent}    nx_drop_{}(&({access}));", leaf.ty.0);
                let _ = writeln!(self.out, "{indent}}}");
            }
        } else if prefix.is_empty() {
            let _ = writeln!(self.out, "{indent}if (({env})._owned{field}) {{");
            let _ = writeln!(self.out, "{indent}    ({env})._owned{field} = false;");
            let _ = writeln!(
                self.out,
                "{indent}    nx_drop_{}(&(({env}).f{field}));",
                capture_ty.0
            );
            let _ = writeln!(self.out, "{indent}}}");
        }
    }

    fn is_take_parameter(f: &MirFn, local: LocalId) -> bool {
        let index = local.0 as usize;
        index > 0
            && index <= f.arg_count
            && f.locals
                .get(index)
                .is_some_and(|decl| decl.mode == Some(ParamMode::Take))
    }

    fn emit_partial_drop_flag_declarations(&mut self, f: &MirFn, in_frame: bool) {
        let roots = self
            .partial_drop_roots
            .get(&f.id)
            .cloned()
            .unwrap_or_default();
        for (local, leaves) in roots {
            for leaf in leaves {
                let name = Self::partial_drop_flag_name(local, &leaf);
                if in_frame {
                    let _ = writeln!(self.out, "    bool {name};");
                } else {
                    let _ = writeln!(self.out, "    bool {name} = false;");
                }
            }
        }
    }

    fn emit_partial_drop_flags_for_take_params(&mut self, f: &MirFn) {
        let roots = self
            .partial_drop_roots
            .get(&f.id)
            .cloned()
            .unwrap_or_default();
        for (local, leaves) in roots {
            if Self::is_take_parameter(f, local) {
                for leaf in leaves {
                    let flag = self.partial_drop_flag_expr(f, local, &leaf);
                    let _ = writeln!(self.out, "    {flag} = true;");
                }
            }
        }
    }

    fn emit_partial_drop_flags_initialized(&mut self, f: &MirFn, local: LocalId) {
        let Some(leaves) = self
            .partial_drop_roots
            .get(&f.id)
            .and_then(|roots| roots.get(&local))
            .cloned()
        else {
            return;
        };
        for leaf in leaves {
            let flag = self.partial_drop_flag_expr(f, local, &leaf);
            let _ = writeln!(self.out, "    {flag} = true;");
        }
    }

    fn emit_partial_drop_flags_initialized_for_write(&mut self, f: &MirFn, place: &Place) {
        if place.is_local() {
            self.emit_partial_drop_flags_initialized(f, place.local);
            return;
        }
        let Some(leaves) = self
            .partial_drop_roots
            .get(&f.id)
            .and_then(|roots| roots.get(&place.local))
            .cloned()
        else {
            return;
        };
        if !place
            .projections
            .iter()
            .all(|projection| matches!(projection, Projection::Field(..)))
        {
            return;
        }
        let assigned_path: Vec<usize> = place
            .projections
            .iter()
            .filter_map(|projection| match projection {
                Projection::Field(index, _) => Some(*index),
                _ => None,
            })
            .collect();
        for leaf in leaves {
            let leaf_path: Vec<usize> = leaf.path.iter().map(|(index, _)| *index).collect();
            if leaf_path.starts_with(&assigned_path) {
                let flag = self.partial_drop_flag_expr(f, place.local, &leaf);
                let _ = writeln!(self.out, "    {flag} = true;");
            }
        }
    }

    fn emit_partial_drop_flags_cleared_for_move(&mut self, f: &MirFn, place: &Place) {
        let Some(leaves) = self
            .partial_drop_roots
            .get(&f.id)
            .and_then(|roots| roots.get(&place.local))
            .cloned()
        else {
            return;
        };
        if place.is_local() {
            for leaf in leaves {
                let flag = self.partial_drop_flag_expr(f, place.local, &leaf);
                let _ = writeln!(self.out, "    {flag} = false;");
            }
            return;
        }
        if !place
            .projections
            .iter()
            .all(|projection| matches!(projection, Projection::Field(..)))
        {
            return;
        }
        let moved_path: Vec<usize> = place
            .projections
            .iter()
            .filter_map(|projection| match projection {
                Projection::Field(index, _) => Some(*index),
                _ => None,
            })
            .collect();
        for leaf in leaves {
            let leaf_path: Vec<usize> = leaf.path.iter().map(|(index, _)| *index).collect();
            if leaf_path.starts_with(&moved_path) {
                let flag = self.partial_drop_flag_expr(f, place.local, &leaf);
                let _ = writeln!(self.out, "    {flag} = false;");
            }
        }
    }

    /// Static `Field` projection indices of a place, or `None` when any
    /// projection is dynamic, a dereference or a `VariantField`. A local
    /// place yields the empty prefix.
    fn static_field_prefix(place: &Place) -> Option<Vec<usize>> {
        let mut prefix = Vec::with_capacity(place.projections.len());
        for projection in &place.projections {
            match projection {
                Projection::Field(index, _) => prefix.push(*index),
                _ => return None,
            }
        }
        Some(prefix)
    }

    fn emit_partial_drop_leaves_prefix(
        &mut self,
        f: &MirFn,
        local: LocalId,
        leaves: &[PartialDropLeaf],
        indent: &str,
        prefix: &[usize],
    ) {
        for leaf in leaves {
            let leaf_path: Vec<usize> = leaf.path.iter().map(|(index, _)| *index).collect();
            if !leaf_path.starts_with(prefix) {
                continue;
            }
            let flag = self.partial_drop_flag_expr(f, local, leaf);
            let place = Self::partial_drop_leaf_place(local, leaf);
            let value = self.emit_place(f, &place);
            let _ = writeln!(self.out, "{indent}if ({flag}) {{");
            let _ = writeln!(self.out, "{indent}    nx_drop_{}(&({value}));", leaf.ty.0);
            let _ = writeln!(self.out, "{indent}    {flag} = false;");
            let _ = writeln!(self.out, "{indent}}}");
        }
    }

    fn emit_partial_drop_leaves(
        &mut self,
        f: &MirFn,
        local: LocalId,
        leaves: &[PartialDropLeaf],
        indent: &str,
    ) {
        self.emit_partial_drop_leaves_prefix(f, local, leaves, indent, &[]);
    }

    fn emit_fn_def(&mut self, f: &MirFn) {
        self.reset_line_directive();
        self.emit_line_directive(f.span);
        if f.async_frame.is_some() {
            self.emit_async_fn(f);
            return;
        }
        self.emit_fn_sig(f, true);
        self.out.push_str(" {\n");
        let r_ty = self.c_ty(f.locals[0].ty);
        let _ = writeln!(self.out, "    {r_ty} _l0 = {{0}};");
        for l in f.locals.iter().skip(1 + f.arg_count) {
            let lt = self.c_ty(l.ty);
            let _ = writeln!(self.out, "    {lt} _l{} = {{0}};", l.id.0);
        }
        self.emit_partial_drop_flag_declarations(f, false);
        self.emit_partial_drop_flags_for_take_params(f);
        if let Some(ctx) = self.component_context(f) {
            // Local initialization is emitter bookkeeping; this is the first
            // executable component operation and precedes slots/view reads.
            let _ = writeln!(self.out, "    nx_ui_render_begin(_l{});", ctx.0);
        }
        for (bi, bb) in f.blocks.iter().enumerate() {
            let _ = writeln!(self.out, "bb{bi}:;");
            for stmt in &bb.statements {
                self.emit_stmt(f, stmt);
            }
            if let Some(term) = &bb.terminator {
                self.emit_term(f, term);
            }
        }
        self.out.push_str("}\n");
    }

    fn emit_stmt(&mut self, f: &MirFn, stmt: &nexa_mir::Statement) {
        self.emit_line_directive(stmt.span);
        match &stmt.kind {
            StatementKind::Nop | StatementKind::StorageLive(_) | StatementKind::StorageDead(_) => {}
            StatementKind::Drop(place) => {
                let roots = self
                    .partial_drop_roots
                    .get(&f.id)
                    .and_then(|roots| roots.get(&place.local))
                    .cloned();
                if let Some(leaves) = roots
                    && let Some(prefix) = Self::static_field_prefix(place)
                {
                    // Flag-aware: only the still-owned leaves under the path
                    // are destroyed, in declaration order. A moved leaf (or a
                    // path already cleared by the P1.2 drop) is a no-op.
                    self.emit_partial_drop_leaves_prefix(f, place.local, &leaves, "    ", &prefix);
                } else if let Some((cid, field, _, env_place)) =
                    self.closure_capture_move_target(f, place)
                    && let Some(prefix) = place
                        .projections
                        .get(2..)
                        .and_then(Self::capture_static_sub_path)
                {
                    // ADR-0049: a capture-rooted Drop destroys only the
                    // still-owned leaves under the path, in declaration
                    // order; moved leaves are skipped by the leaf bits.
                    let env = self.emit_place(f, &env_place);
                    self.emit_capture_drop_leaves_prefix(&env, cid, field, &prefix, "    ");
                } else if self.closure_capture_move_target(f, place).is_some() {
                    // Unsupported capture-root path (Index/Deref/VariantField
                    // below the capture): keep the fail-closed diagnostic
                    // instead of a wholesale aggregate drop.
                    self.err(
                        E_CODEGEN,
                        f.span,
                        "E0920: partial moves from a closure-environment capture remain unsupported; move the complete captured value instead (Core drop-flag limitation)".to_string(),
                    );
                } else if let Ok(pty) = place_ty(self.types(), f, place)
                    && self.types().needs_drop(pty)
                {
                    let p = self.emit_place(f, place);
                    let _ = writeln!(self.out, "    nx_drop_{}(&({p}));", pty.0);
                    self.emit_partial_drop_flags_cleared_for_move(f, place);
                }
            }
            StatementKind::Assign(place, rv) => {
                let lhs = self.emit_place(f, place);
                let rhs = self.emit_rvalue(f, rv, stmt.span);
                // ADR-0048 Decision 4(a): drop the still-owned leaves of the
                // written path before the store, in declaration (§4) order.
                // The P1.2 old-value `Drop` immediately before the write has
                // already cleared those bits in the common case; bits are
                // re-checked here so the compound case stays exact.
                if let Some(leaves) = self
                    .partial_drop_roots
                    .get(&f.id)
                    .and_then(|roots| roots.get(&place.local))
                    .cloned()
                    && let Some(prefix) = Self::static_field_prefix(place)
                {
                    self.emit_partial_drop_leaves_prefix(f, place.local, &leaves, "    ", &prefix);
                }
                // ADR-0049 Decision 4 (ADR-0048 analogue): a capture-rooted
                // static write drops the still-owned capture leaves of the
                // written path before the store, in declaration order.
                let capture_target = self
                    .closure_capture_move_target(f, place)
                    .map(|(cid, field, _, env_place)| (cid, field, self.emit_place(f, &env_place)));
                if let Some((cid, field, env)) = &capture_target
                    && let Some(prefix) = Self::capture_static_sub_path(&place.projections[2..])
                {
                    self.emit_capture_drop_leaves_prefix(env, *cid, *field, &prefix, "    ");
                }
                let _ = writeln!(self.out, "    {lhs} = {rhs};");
                self.emit_partial_drop_flags_initialized_for_write(f, place);
                // ADR-0049 Decision 4: re-arm the leaf ownership bits of the
                // written path after the store.
                if let Some((cid, field, env)) = &capture_target
                    && let Some(prefix) = Self::capture_static_sub_path(&place.projections[2..])
                {
                    self.emit_capture_leaf_flags_initialized_for_write(env, *cid, *field, &prefix);
                }
            }
        }
    }

    fn emit_term(&mut self, f: &MirFn, term: &nexa_mir::Terminator) {
        self.emit_line_directive(term.span);
        match &term.kind {
            TerminatorKind::Goto { target } => {
                let _ = writeln!(self.out, "    goto bb{};", target.0);
            }
            TerminatorKind::Return => {
                if let Some(af) = &f.async_frame {
                    // Normal completion: the output stays in the frame for the
                    // awaiting caller or the spawn drop (`RETURNED` state).
                    let _ = writeln!(
                        self.out,
                        "    fr->state = {}u; return NX_UI_TASK_READY;",
                        af.state_count - 1
                    );
                    return;
                }
                if let Some(ctx) = self.component_context(f) {
                    // Component render has no recoverable error return: every
                    // ordinary MIR return is a successful render/commit.
                    let _ = writeln!(self.out, "    nx_ui_render_commit(_l{});", ctx.0);
                }
                self.out.push_str("    return _l0;\n");
            }
            TerminatorKind::Unreachable => {
                self.out.push_str("    NX_UNREACHABLE();\n");
            }
            TerminatorKind::Abort { msg } => {
                let m = self.emit_operand(f, msg);
                if let Some(ctx) = self.component_context(f) {
                    // Panic/abort is the component render's failure path.  It
                    // discards the temporary set rather than committing it.
                    let _ = writeln!(self.out, "    nx_ui_render_abort(_l{});", ctx.0);
                }
                let (file, line) = self.span_loc(term.span);
                let id = self.next_tmp();
                let _ = writeln!(self.out, "    nx_str _pm{id} = {m};");
                let _ = writeln!(
                    self.out,
                    "    nx_panic((const char *)_pm{id}.ptr, _pm{id}.len, \"{}\", {line}u);",
                    escape_c_path(&file)
                );
            }
            TerminatorKind::Assert {
                cond,
                expected,
                msg,
                target,
            } => {
                let c = self.emit_operand(f, cond);
                let (file, line) = self.span_loc(term.span);
                let text: String = match msg {
                    AssertMessage::Overflow => "integer arithmetic overflow".to_string(),
                    AssertMessage::DivisionByZero => "attempt to divide by zero".to_string(),
                    AssertMessage::BoundsCheck => "index out of bounds".to_string(),
                    AssertMessage::ShiftOverflow => "shift count out of range".to_string(),
                    AssertMessage::UserAssert => "assertion failed".to_string(),
                    AssertMessage::Custom(s) => escape_c_bytes(s.as_bytes()),
                };
                let cond_expr = if *expected {
                    format!("!({c})")
                } else {
                    format!("({c})")
                };
                let _ = writeln!(
                    self.out,
                    "    if ({cond_expr}) nx_panic_cstr(\"{text}\", \"{}\", {line}u);",
                    escape_c_path(&file)
                );
                let _ = writeln!(self.out, "    goto bb{};", target.0);
            }
            TerminatorKind::SwitchInt {
                discr,
                targets,
                otherwise,
            } => {
                let dty = operand_ty(self.types(), f, discr).unwrap_or(MirTyId(0));
                let dt = self.c_ty(dty);
                let dv = self.emit_operand(f, discr);
                let id = self.next_tmp();
                let _ = writeln!(self.out, "    {dt} _sw{id} = {dv};");
                let use_if = targets.len() <= 2
                    || matches!(
                        self.types().get(dty),
                        MirTy::Bool | MirTy::I128 | MirTy::U128
                    );
                if use_if {
                    for (i, (val, bb)) in targets.iter().enumerate() {
                        let kw = if i == 0 { "if" } else { "else if" };
                        let lit = self.format_switch_val(dty, *val);
                        let _ = writeln!(self.out, "    {kw} (_sw{id} == {lit}) goto bb{};", bb.0);
                    }
                    let _ = writeln!(self.out, "    else goto bb{};", otherwise.0);
                } else {
                    let _ = writeln!(self.out, "    switch (_sw{id}) {{");
                    for (val, bb) in targets {
                        let lit = self.format_switch_val(dty, *val);
                        let _ = writeln!(self.out, "        case {lit}: goto bb{};", bb.0);
                    }
                    let _ = writeln!(self.out, "        default: goto bb{};", otherwise.0);
                    self.out.push_str("    }\n");
                }
            }
            TerminatorKind::Call {
                func,
                args,
                destination,
                target,
            } => {
                self.emit_call(f, func, args, destination, *target, term.span);
            }
            TerminatorKind::Suspend {
                value,
                state,
                destination,
                resume,
            } => {
                // Store the awaited future in its frame slot, record the resume
                // state, then poll it. Re-entry (`goto sus_N`) skips the store.
                let fut_ty = operand_ty(self.types(), f, value).unwrap_or(MirTyId(0));
                let out_ty = match self.types().get(fut_ty).clone() {
                    MirTy::Future(t) => t,
                    _ => {
                        self.err(
                            E_CODEGEN,
                            term.span,
                            "`await` operand is not a Future".to_string(),
                        );
                        return;
                    }
                };
                let out_c = self.c_ty(out_ty);
                let Some(af) = f.async_frame.as_ref() else {
                    self.err(
                        E_CODEGEN,
                        term.span,
                        "`await` outside an async fn".to_string(),
                    );
                    return;
                };
                let taken = af.state_count;
                let v = self.emit_operand(f, value);
                let dst = self.emit_place(f, destination);
                let _ = writeln!(self.out, "    fr->await_{state} = {v};");
                let _ = writeln!(self.out, "    fr->state = {}u;", state + 1);
                let _ = writeln!(self.out, "  sus_{state}:;");
                let _ = writeln!(
                    self.out,
                    "    if (fr->await_{state}.poll(fr->await_{state}.frame, false) == NX_UI_TASK_PENDING) return NX_UI_TASK_PENDING;"
                );
                let _ = writeln!(self.out, "    {dst} = *({out_c} *)fr->await_{state}.out;");
                if destination.is_local() {
                    self.emit_partial_drop_flags_initialized(f, destination.local);
                }
                // The output is moved out; mark the callee frame TAKEN so its
                // drop glue frees the frame without dropping the output again.
                let _ = writeln!(
                    self.out,
                    "    *(uint32_t *)fr->await_{state}.frame = {taken}u;"
                );
                let _ = writeln!(self.out, "    nx_drop_{}(&fr->await_{state});", fut_ty.0);
                let _ = writeln!(self.out, "    goto bb{};", resume.0);
            }
        }
    }

    /// C name of local `id` in the body of `f`: a plain C local for ordinary
    /// functions, a field of the heap frame `fr` for async functions.
    fn lref(&self, f: &MirFn, id: u32) -> String {
        if f.async_frame.is_some() {
            format!("fr->_l{id}")
        } else {
            format!("_l{id}")
        }
    }

    /// Lowers one `async fn` (9B.5b). Emits, in order: the heap frame struct
    /// (state word, every MIR local, one await slot per `Suspend`), the poll and
    /// drop functions, and the constructor that the callers use (it keeps the
    /// MIR function's name and returns the `Future<T>` handle).
    ///
    /// Protocol (`nxr_ui.h`, NX_UI_TASK_*): `poll(env, cancelled)` returns
    /// `READY` once the frame is returned or cancelled. A cancelled poll does
    /// no further work, so cancellation is observed at the entry check. `drop`
    /// runs exactly once when the handle or task completes. It frees the state
    /// that is still live: the output of a returned, not-yet-taken frame; or
    /// the drop-flagged locals and the await slot of a frame that never
    /// finished. Freeing the frame block itself is left to the caller.
    fn emit_async_fn(&mut self, f: &MirFn) {
        let af = f.async_frame.clone().expect("async frame");
        let frame = format!("nx_afr_{}", f.id.0);
        let poll = format!("{}__poll", f.mangled_name);
        let drop_name = format!("{}__drop", f.mangled_name);
        let fut_ty = af.future_ty;
        let fut_c = self.c_ty(fut_ty);
        let out_ty = af.output_ty;
        let returned = af.state_count - 1;
        let taken = af.state_count;

        // Parameters. HIR lowers a `Copy` parameter to a shared borrow of the
        // caller's storage. A task outlives that storage, so such a parameter
        // is copied into the frame (`_vN`), and its pointer is re-pointed at
        // the frame on every poll. Any other borrow parameter is rejected.
        let mut value_params: Vec<(u32, MirTyId)> = Vec::new();
        let mut params_ok = true;
        for i in 1..=f.arg_count {
            let pty = f.locals[i].ty;
            match self.types().get(pty).clone() {
                MirTy::Ref(inner) if self.types().is_copy(inner) => {
                    value_params.push((i as u32, inner));
                }
                MirTy::Ref(_) | MirTy::MutRef(_) => {
                    params_ok = false;
                    self.err(
                        E_CODEGEN,
                        f.span,
                        format!(
                            "async fn `{}` parameter `{}` is a borrow of a non-Copy type; async parameters must be owned or Copy (9B.5b)",
                            f.source_name,
                            f.locals[i].name.clone().unwrap_or_default()
                        ),
                    );
                }
                _ => {}
            }
        }
        if !params_ok {
            return;
        }

        // Every suspension point in block order: (state, future type, resume).
        let mut suspends: Vec<(u32, MirTyId, BlockId)> = Vec::new();
        for bb in &f.blocks {
            if let Some(nexa_mir::Terminator {
                kind:
                    TerminatorKind::Suspend {
                        value,
                        state,
                        resume,
                        ..
                    },
                ..
            }) = &bb.terminator
            {
                let ty = operand_ty(self.types(), f, value).unwrap_or(MirTyId(0));
                suspends.push((*state, ty, *resume));
            }
        }

        // Frame struct.
        let _ = writeln!(self.out, "struct {frame} {{");
        self.out.push_str("    uint32_t state;\n");
        for l in &f.locals {
            let lt = self.c_ty(l.ty);
            let _ = writeln!(self.out, "    {lt} _l{};", l.id.0);
        }
        self.emit_partial_drop_flag_declarations(f, true);
        for &(i, inner) in &value_params {
            let vt = self.c_ty(inner);
            let _ = writeln!(self.out, "    {vt} _v{i};");
        }
        for &(state, ty, _) in &suspends {
            let tc = self.c_ty(ty);
            let _ = writeln!(self.out, "    {tc} await_{state};");
        }
        self.out.push_str("};\n");

        let _ = writeln!(self.out, "static int {poll}(void *env, bool cancelled);");
        let _ = writeln!(self.out, "static void {drop_name}(void *env);");

        // Poll: entry dispatch on the saved state.
        let _ = writeln!(self.out, "static int {poll}(void *env, bool cancelled) {{");
        let _ = writeln!(self.out, "    struct {frame} *fr = (struct {frame} *)env;");
        self.out
            .push_str("    if (cancelled) return NX_UI_TASK_READY;\n");
        for &(i, _) in &value_params {
            let _ = writeln!(self.out, "    fr->_l{i} = &fr->_v{i};");
        }
        self.out
            .push_str("    switch (fr->state) {\n        case 0: goto bb0;\n");
        for &(state, _, _) in &suspends {
            let _ = writeln!(self.out, "        case {}u: goto sus_{state};", state + 1);
        }
        self.out
            .push_str("        default: return NX_UI_TASK_READY;\n    }\n");
        for (bi, bb) in f.blocks.iter().enumerate() {
            let _ = writeln!(self.out, "bb{bi}:;");
            for stmt in &bb.statements {
                self.emit_stmt(f, stmt);
            }
            if let Some(term) = &bb.terminator {
                self.emit_term(f, term);
            }
        }
        self.out.push_str("}\n");

        // Drop: output of a returned frame, or the live state of an unfinished one.
        let _ = writeln!(self.out, "static void {drop_name}(void *env) {{");
        let _ = writeln!(self.out, "    struct {frame} *fr = (struct {frame} *)env;");
        let _ = writeln!(self.out, "    if (fr->state == {returned}u) {{");
        if self.types().needs_drop(out_ty) {
            let _ = writeln!(self.out, "        nx_drop_{}(&fr->_l0);", out_ty.0);
        }
        self.out.push_str("        return;\n    }\n");
        let _ = writeln!(self.out, "    if (fr->state == {taken}u) return;");
        self.out.push_str("    switch (fr->state) {\n");
        for &(state, ty, _) in &suspends {
            let _ = writeln!(
                self.out,
                "        case {}u: nx_drop_{}(&fr->await_{state}); break;",
                state + 1,
                ty.0
            );
        }
        self.out.push_str("        default: break;\n    }\n");
        let flags: Vec<(LocalId, LocalId)> = af.drop_flags.clone();
        for &(local, flag) in flags.iter().rev() {
            let lty = f.locals[local.0 as usize].ty;
            if !self.types().needs_drop(lty) {
                continue;
            }
            if let Some(leaves) = self
                .partial_drop_roots
                .get(&f.id)
                .and_then(|roots| roots.get(&local))
                .cloned()
            {
                let _ = writeln!(self.out, "    if (fr->_l{}) {{", flag.0);
                self.emit_partial_drop_leaves(f, local, &leaves, "        ");
                self.out.push_str("    }\n");
            } else {
                let _ = writeln!(
                    self.out,
                    "    if (fr->_l{}) nx_drop_{}(&fr->_l{});",
                    flag.0, lty.0, local.0
                );
            }
        }
        self.out.push_str("}\n");

        // Constructor: the user-visible call. Arguments move into the frame,
        // and each owned (`take`) argument is marked initialized.
        let vis = match f.linkage {
            Linkage::Exported => "NX_EXPORT ",
            Linkage::Internal => "static ",
        };
        let _ = write!(self.out, "{vis}{fut_c} {}(", f.mangled_name);
        if f.arg_count == 0 {
            self.out.push_str("void");
        } else {
            for i in 0..f.arg_count {
                if i > 0 {
                    self.out.push_str(", ");
                }
                let pt = self.c_ty(f.locals[1 + i].ty);
                let _ = write!(self.out, "{pt} _l{}", 1 + i);
            }
        }
        self.out.push_str(") {\n");
        let _ = writeln!(
            self.out,
            "    struct {frame} *fr = (struct {frame} *)nx_alloc(sizeof(struct {frame}));"
        );
        let _ = writeln!(self.out, "    *fr = (struct {frame}){{0}};");
        for i in 0..f.arg_count {
            let idx = (1 + i) as u32;
            if let Some(&(_, _)) = value_params.iter().find(|(v, _)| *v == idx) {
                let _ = writeln!(self.out, "    fr->_v{idx} = *_l{idx};");
                let _ = writeln!(self.out, "    fr->_l{idx} = &fr->_v{idx};");
            } else {
                let _ = writeln!(self.out, "    fr->_l{idx} = _l{idx};");
            }
        }
        for &(local, flag) in &flags {
            if (local.0 as usize) >= 1 && (local.0 as usize) <= f.arg_count {
                let _ = writeln!(self.out, "    fr->_l{} = 1;", flag.0);
            }
        }
        self.emit_partial_drop_flags_for_take_params(f);
        let _ = writeln!(
            self.out,
            "    {fut_c} r = {{ {poll}, {drop_name}, fr, (void *)&fr->_l0, sizeof(struct {frame}) }};"
        );
        self.out.push_str("    return r;\n}\n");
    }

    fn format_switch_val(&self, ty: MirTyId, val: u128) -> String {
        match self.types().get(ty) {
            MirTy::Bool => {
                if val != 0 {
                    "true".into()
                } else {
                    "false".into()
                }
            }
            MirTy::I8 => format!("((int8_t)(uint8_t){:#x}u)", val as u8),
            MirTy::I16 => format!("((int16_t)(uint16_t){:#x}u)", val as u16),
            MirTy::I32 => format!("((int32_t)(uint32_t){:#x}u)", val as u32),
            MirTy::I64 => format!("((int64_t)(uint64_t){:#x}ULL)", val as u64),
            MirTy::Isize => format!("((ptrdiff_t)(size_t){:#x}ULL)", val as u64),
            MirTy::U8 | MirTy::U16 | MirTy::U32 | MirTy::Char => format!("{:#x}u", val as u32),
            MirTy::U64 | MirTy::Usize => format!("{:#x}ULL", val as u64),
            MirTy::I128 => {
                let hi = (val >> 64) as u64;
                let lo = val as u64;
                format!("((nx_i128)((((nx_u128){hi:#x}ULL) << 64) | (nx_u128){lo:#x}ULL))")
            }
            MirTy::U128 => {
                let hi = (val >> 64) as u64;
                let lo = val as u64;
                format!("((((nx_u128){hi:#x}ULL) << 64) | (nx_u128){lo:#x}ULL)")
            }
            _ => format!("{val}ULL"),
        }
    }

    /// Conservatively detect an owned operand originating in a partial move
    /// that is still outside P1.1's static-Field support. The lowerer
    /// materializes call operands in fresh locals, so inspect its
    /// `Use(Move(place))` definitions transitively, not just the final operand.
    fn is_unsupported_partial_move_operand(&self, f: &MirFn, operand: &Operand) -> bool {
        fn has_unsupported_projection(place: &Place) -> bool {
            place.projections.iter().any(|projection| {
                matches!(
                    projection,
                    Projection::Deref | Projection::VariantField { .. } | Projection::Index(..)
                )
            })
        }

        let Operand::Move(place) = operand else {
            return false;
        };
        if has_unsupported_projection(place) {
            return true;
        }
        if !place.projections.is_empty() {
            return false;
        }

        let mut unsupported_locals = BTreeSet::new();
        let mut changed = true;
        while changed {
            changed = false;
            for statement in f.blocks.iter().flat_map(|block| &block.statements) {
                let StatementKind::Assign(target, Rvalue::Use(Operand::Move(source))) =
                    &statement.kind
                else {
                    continue;
                };
                if !target.projections.is_empty() {
                    continue;
                }
                let source_is_unsupported = has_unsupported_projection(source)
                    || (source.projections.is_empty()
                        && unsupported_locals.contains(&source.local));
                if source_is_unsupported && unsupported_locals.insert(target.local) {
                    changed = true;
                }
            }
        }
        unsupported_locals.contains(&place.local)
    }

    fn emit_call(
        &mut self,
        f: &MirFn,
        func: &Callee,
        args: &[Operand],
        dest: &Place,
        target: Option<BlockId>,
        span: Span,
    ) {
        if let Callee::Runtime(RuntimeOp::OrdinaryClone { ty }) = func {
            let result_ty = place_ty(self.types(), f, dest).unwrap_or(MirTyId(u32::MAX));
            let source_ty = args
                .first()
                .and_then(|source| operand_ty(self.types(), f, source).ok());
            let source_is_shared_ref = matches!(args.first(), Some(Operand::Copy(_)))
                && source_ty.is_some_and(
                    |source_ty| matches!(self.types().get(source_ty), MirTy::Ref(inner) if inner == ty),
                );
            let fresh_local = dest.is_local()
                && f.locals
                    .get(dest.local.0 as usize)
                    .is_some_and(|local| local.ownership.is_temp);
            if !fresh_local {
                self.err(
                    E_CODEGEN,
                    span,
                    "ordinary clone result must target a fresh MIR temporary",
                );
                return;
            }
            if result_ty != *ty {
                self.err(
                    E_CODEGEN,
                    span,
                    "ordinary clone MIR result and destination types differ",
                );
                return;
            }
            if args.len() != 1 || !source_is_shared_ref {
                self.err(
                    E_CODEGEN,
                    span,
                    "ordinary clone expects exactly one shared-reference source of its result type",
                );
                return;
            }
            if !self.ordinary_clone_root_supported(*ty)
                || (self.clone_needs_glue(*ty, &mut BTreeSet::new())
                    && !self.clone_supported(*ty, &mut BTreeSet::new()))
            {
                let clone_ty = self.types().format(*ty);
                self.err(
                    E_UNSUPPORTED_PROFILE,
                    span,
                    format!("ordinary `.clone()` does not support type `{clone_ty}`"),
                );
                return;
            }
        }
        if matches!(
            func,
            Callee::Runtime(RuntimeOp::UiStateSet | RuntimeOp::UiStateReplace)
        ) && args
            .get(1)
            .is_some_and(|value| self.is_unsupported_partial_move_operand(f, value))
        {
            self.err(
                E_CODEGEN,
                span,
                "E0920: State::set/replace cannot consume an unsupported partial move through an enum, index, or dereference path; use a supported static Field move or move a whole owned value instead (Core drop-flag limitation)".to_string(),
            );
            return;
        }
        let dest_ty = place_ty(self.types(), f, dest).unwrap_or(MirTyId(0));
        let dst = self.emit_place(f, dest);
        // Evaluate arguments left-to-right into temporaries (`LANGUAGE_SPEC §3`).
        let mut arg_vars = Vec::with_capacity(args.len());
        for a in args {
            let aty = operand_ty(self.types(), f, a).unwrap_or(MirTyId(0));
            let act = self.c_ty(aty);
            let av = self.emit_operand(f, a);
            let tid = self.next_tmp();
            let _ = writeln!(self.out, "    {act} _a{tid} = {av};");
            arg_vars.push((format!("_a{tid}"), aty));
        }
        // A `State<T>` handle parameter is lowered as a borrow (HIR passes Copy
        // parameters by reference). The runtime state ABI takes the handle by
        // value, so the receiver is read through the borrow (9B.5b; this also
        // fixes sync helpers that take a `State<T>` parameter).
        if let Callee::Runtime(
            RuntimeOp::UiStateGet
            | RuntimeOp::UiStateGetClone { .. }
            | RuntimeOp::UiStateSet
            | RuntimeOp::UiStateReplace
            | RuntimeOp::UiStateWith { .. }
            | RuntimeOp::UiStateUpdate { .. },
        ) = func
            && let Some((recv, recv_ty)) = arg_vars.first_mut()
            && let MirTy::Ref(inner) | MirTy::MutRef(inner) = self.types().get(*recv_ty).clone()
        {
            *recv = format!("(*{recv})");
            *recv_ty = inner;
        }
        let arg_list: Vec<String> = arg_vars.iter().map(|(n, _)| n.clone()).collect();
        match func {
            Callee::Direct(fid) if self.composed.contains_key(&fid.0) => {
                let shape = self.composed[&fid.0].clone();
                let tid = self.next_tmp();
                let fid = fid.0;
                let ctx = arg_vars[0].0.clone();
                let inits: Vec<String> = if shape.props.is_empty() {
                    vec!["0".to_string()]
                } else {
                    shape
                        .props
                        .iter()
                        .enumerate()
                        .map(|(i, (pass, _))| {
                            let av = &arg_vars[1 + i].0;
                            match pass {
                                PropPass::Pointer => format!("*({av})"),
                                _ => av.clone(),
                            }
                        })
                        .collect()
                };
                // The env takes ownership of moved (`take`) operands; the
                // thunk retains handles per render. The child renders through
                // its stored env, so `borrow` props point at runtime storage.
                let _ = writeln!(
                    self.out,
                    "    {{ nx_cenv_{fid} _ce{tid} = {{ {} }};",
                    inits.join(", ")
                );
                // The env pins every retained node before registration can
                // release the previous env's pins (9B.6a Q2).
                for (i, (pass, _)) in shape.props.iter().enumerate() {
                    if matches!(pass, PropPass::NodeVec(_)) {
                        let _ = writeln!(
                            self.out,
                            "      nx_ui_node_pin_many(_ce{tid}.f{i}.ptr, _ce{tid}.f{i}.len);"
                        );
                    }
                }
                let _ = writeln!(
                    self.out,
                    "      nx_ui_component_register({ctx}, nx_cr_{fid}, nx_cd_{fid}, &_ce{tid}, sizeof _ce{tid});"
                );
                let _ = writeln!(
                    self.out,
                    "      {dst} = nx_cr_{fid}({ctx}, nx_ui_component_env({ctx})); }}"
                );
            }
            Callee::Direct(fid) => {
                let callee_name = self.program.functions[fid.0 as usize].mangled_name.clone();
                let _ = writeln!(
                    self.out,
                    "    {dst} = {callee_name}({});",
                    arg_list.join(", ")
                );
            }
            Callee::Extern(eid) => {
                let ext = &self.program.externs[eid.0 as usize];
                let name = ext.name.clone();
                if self.types().is_unit(ext.ret) || self.types().is_never(ext.ret) {
                    let _ = writeln!(self.out, "    {name}({});", arg_list.join(", "));
                    let _ = writeln!(self.out, "    {dst} = ((nx_unit){{0}});");
                } else {
                    let _ = writeln!(self.out, "    {dst} = {name}({});", arg_list.join(", "));
                }
            }
            Callee::Indirect(op) => {
                let cv = self.emit_operand(f, op);
                let _ = writeln!(self.out, "    {dst} = ({cv})({});", arg_list.join(", "));
            }
            Callee::Runtime(op) => {
                self.emit_runtime_call(op, &arg_vars, &dst, dest_ty, span);
            }
        }
        if dest.is_local() {
            self.emit_partial_drop_flags_initialized(f, dest.local);
        }
        if let Some(bb) = target {
            let _ = writeln!(self.out, "    goto bb{};", bb.0);
        } else {
            self.out.push_str("    NX_UNREACHABLE();\n");
        }
    }

    fn emit_runtime_call(
        &mut self,
        op: &RuntimeOp,
        args: &[(String, MirTyId)],
        dst: &str,
        dest_ty: MirTyId,
        span: Span,
    ) {
        let (file, line) = self.span_loc(span);
        match op {
            RuntimeOp::Print(vty) => {
                let v = &args[0].0;
                let ok_expr = match self.types().get(*vty) {
                    MirTy::Str => format!("nx_print_str({v})"),
                    MirTy::String => format!("nx_print_str(nx_string_as_str(&{v}))"),
                    MirTy::Bool => format!("nx_print_bool({v})"),
                    MirTy::I8 | MirTy::I16 | MirTy::I32 | MirTy::I64 | MirTy::Isize => {
                        format!("nx_print_i64((int64_t){v})")
                    }
                    MirTy::U8 | MirTy::U16 | MirTy::U32 | MirTy::U64 | MirTy::Usize => {
                        format!("nx_print_u64((uint64_t){v})")
                    }
                    MirTy::I128 => format!("nx_print_i128({v})"),
                    MirTy::U128 => format!("nx_print_u128({v})"),
                    MirTy::F32 => format!("nx_print_f32({v})"),
                    MirTy::F64 => format!("nx_print_f64({v})"),
                    MirTy::Char => format!("nx_print_char({v})"),
                    MirTy::Adt(aid) if self.types().adt(*aid).role == AdtRole::IoError => {
                        "nx_print_str((nx_str){ (const uint8_t *)\"IoError\", 7 })".into()
                    }
                    MirTy::Adt(aid) if self.types().adt(*aid).role == AdtRole::TryFromError => {
                        "nx_print_str((nx_str){ (const uint8_t *)\"TryFromError\", 12 })".into()
                    }
                    _ => "nx_print_str((nx_str){ (const uint8_t *)\"<value>\", 7 })".into(),
                };
                let rct = self.c_ty(dest_ty);
                let _ = writeln!(
                    self.out,
                    "    if ({ok_expr}) {{ {dst} = (({rct}){{ .tag = 0u }}); }} else {{ {dst} = (({rct}){{ .tag = 1u }}); }}"
                );
            }
            RuntimeOp::WriteStr => {
                let rct = self.c_ty(dest_ty);
                let _ = writeln!(
                    self.out,
                    "    if (nx_write_str({})) {{ {dst} = (({rct}){{ .tag = 0u }}); }} else {{ {dst} = (({rct}){{ .tag = 1u }}); }}",
                    args[0].0
                );
            }
            RuntimeOp::StringNew => {
                let _ = writeln!(self.out, "    {dst} = nx_string_new();");
            }
            RuntimeOp::StringFromStr => {
                let _ = writeln!(self.out, "    {dst} = nx_string_from_str({});", args[0].0);
            }
            RuntimeOp::StringLenBytes => {
                let _ = writeln!(self.out, "    {dst} = ({})->len;", args[0].0);
            }
            RuntimeOp::StringIsEmpty => {
                let _ = writeln!(self.out, "    {dst} = (({})->len == 0);", args[0].0);
            }
            RuntimeOp::StringAsStr => {
                let _ = writeln!(self.out, "    {dst} = nx_string_as_str({});", args[0].0);
            }
            RuntimeOp::StringPushStr => {
                let _ = writeln!(
                    self.out,
                    "    nx_string_push_str({}, {}); {dst} = ((nx_unit){{0}});",
                    args[0].0, args[1].0
                );
            }
            RuntimeOp::StrLenBytes => {
                let _ = writeln!(self.out, "    {dst} = ({}).len;", args[0].0);
            }
            RuntimeOp::StrIsEmpty => {
                let _ = writeln!(self.out, "    {dst} = (({}).len == 0);", args[0].0);
            }
            RuntimeOp::StrContains => {
                let _ = writeln!(
                    self.out,
                    "    {dst} = nx_str_contains({}, {});",
                    args[0].0, args[1].0
                );
            }
            RuntimeOp::StrStartsWith => {
                let _ = writeln!(
                    self.out,
                    "    {dst} = nx_str_starts_with({}, {});",
                    args[0].0, args[1].0
                );
            }
            RuntimeOp::ToString(vty) => {
                let v = &args[0].0;
                let expr = match self.types().get(*vty) {
                    MirTy::Str => format!("nx_string_from_str({v})"),
                    MirTy::Bool => format!("nx_to_string_bool({v})"),
                    MirTy::I8 | MirTy::I16 | MirTy::I32 | MirTy::I64 | MirTy::Isize => {
                        format!("nx_to_string_i64((int64_t){v})")
                    }
                    MirTy::U8 | MirTy::U16 | MirTy::U32 | MirTy::U64 | MirTy::Usize => {
                        format!("nx_to_string_u64((uint64_t){v})")
                    }
                    MirTy::I128 => format!("nx_to_string_i128({v})"),
                    MirTy::U128 => format!("nx_to_string_u128({v})"),
                    MirTy::F32 => format!("nx_to_string_f32({v})"),
                    MirTy::F64 => format!("nx_to_string_f64({v})"),
                    MirTy::Char => format!("nx_to_string_char({v})"),
                    _ => "nx_string_from_str((nx_str){ (const uint8_t *)\"<value>\", 7 })".into(),
                };
                let _ = writeln!(self.out, "    {dst} = {expr};");
            }
            RuntimeOp::VecNew(_) => {
                let vct = self.c_ty(dest_ty);
                let _ = writeln!(self.out, "    {dst} = (({vct}){{ NULL, 0, 0 }});");
            }
            RuntimeOp::VecPush(elem) => {
                let et = self.c_ty(*elem);
                let v = &args[0].0;
                let item = &args[1].0;
                let h = self.next_tmp();
                let _ = writeln!(
                    self.out,
                    "    {{ nx_vec_raw _vr{h} = {{ ({v})->ptr, ({v})->len, ({v})->cap }}; nx_vec_reserve_one(&_vr{h}, sizeof({et})); ({v})->ptr = ({et} *)_vr{h}.ptr; ({v})->cap = _vr{h}.cap; ({v})->ptr[({v})->len++] = {item}; }}"
                );
                let _ = writeln!(self.out, "    {dst} = ((nx_unit){{0}});");
            }
            RuntimeOp::VecPop(_) => {
                let oct = self.c_ty(dest_ty);
                let v = &args[0].0;
                let _ = writeln!(
                    self.out,
                    "    if (({v})->len == 0) {{ {dst} = (({oct}){{ .tag = 0u }}); }} else {{ ({v})->len--; {dst} = (({oct}){{ .tag = 1u, .data = {{ .v1 = {{ .f0 = ({v})->ptr[({v})->len] }} }} }}); }}"
                );
            }
            RuntimeOp::VecLen(_) => {
                let v = &args[0].0;
                let _ = writeln!(self.out, "    {dst} = ({v})->len;");
            }
            RuntimeOp::VecIsEmpty(_) => {
                let v = &args[0].0;
                let _ = writeln!(self.out, "    {dst} = (({v})->len == 0u);");
            }
            RuntimeOp::VecGet(_) => {
                let oct = self.c_ty(dest_ty);
                let v = &args[0].0;
                let idx = &args[1].0;
                let _ = writeln!(
                    self.out,
                    "    if ((size_t)({idx}) >= ({v})->len) {{ {dst} = (({oct}){{ .tag = 0u }}); }} else {{ {dst} = (({oct}){{ .tag = 1u, .data = {{ .v1 = {{ .f0 = &({v})->ptr[(size_t)({idx})] }} }} }}); }}"
                );
            }
            RuntimeOp::VecIndexPtr(_) => {
                let v = &args[0].0;
                let idx = &args[1].0;
                let _ = writeln!(self.out, "    {dst} = &({v})->ptr[(size_t)({idx})];");
            }
            RuntimeOp::BoxNew(elem) => {
                let et = self.c_ty(*elem);
                let id = self.next_tmp();
                let _ = writeln!(
                    self.out,
                    "    {et} *_bx{id} = ({et} *)nx_alloc(sizeof({et})); *_bx{id} = {}; {dst} = _bx{id};",
                    args[0].0
                );
            }
            RuntimeOp::SharedNew(elem) => {
                let et = self.c_ty(*elem);
                let sct = self.c_ty(dest_ty);
                let id = self.next_tmp();
                let _ = writeln!(
                    self.out,
                    "    nx_shared_hdr *_sh{id} = (nx_shared_hdr *)nx_alloc(sizeof(nx_shared_hdr) + sizeof({et})); atomic_init(&_sh{id}->count, 1); *({et} *)((uint8_t *)_sh{id} + sizeof(nx_shared_hdr)) = {}; {dst} = (({sct}){{ _sh{id} }});",
                    args[0].0
                );
            }
            RuntimeOp::SharedClone(_) => {
                let sct = self.c_ty(dest_ty);
                let r = &args[0].0;
                let _ = writeln!(
                    self.out,
                    "    (void)atomic_fetch_add(&({r})->hdr->count, 1); {dst} = (({sct}){{ ({r})->hdr }});"
                );
            }
            RuntimeOp::OrdinaryClone { ty } => {
                let source = &args[0].0;
                if self.clone_needs_glue(*ty, &mut BTreeSet::new()) {
                    let clone = self.clone_fn_name(*ty);
                    let _ = writeln!(
                        self.out,
                        "    {clone}((void *)({source}), (void *)&({dst}));"
                    );
                } else {
                    let _ = writeln!(self.out, "    {dst} = *({source});");
                }
            }
            RuntimeOp::MutexNew(elem) => {
                let et = self.c_ty(*elem);
                let mct = self.c_ty(dest_ty);
                let id = self.next_tmp();
                let _ = writeln!(
                    self.out,
                    "    nx_mutex_hdr *_mx{id} = (nx_mutex_hdr *)nx_alloc(sizeof(nx_mutex_hdr) + sizeof({et})); atomic_init(&_mx{id}->locked, false); *({et} *)((uint8_t *)_mx{id} + sizeof(nx_mutex_hdr)) = {}; {dst} = (({mct}){{ _mx{id} }});",
                    args[0].0
                );
            }
            RuntimeOp::MutexLock(_) => {
                let gct = self.c_ty(dest_ty);
                let r = &args[0].0;
                let _ = writeln!(
                    self.out,
                    "    if (atomic_exchange(&({r})->hdr->locked, true)) nx_panic_cstr(\"deadlock: recursive Mutex::lock\", \"{}\", {line}u);",
                    escape_c_path(&file)
                );
                let _ = writeln!(self.out, "    {dst} = (({gct}){{ ({r})->hdr }});");
            }
            RuntimeOp::LockGuardGetMut(elem) => {
                let et = self.c_ty(*elem);
                let r = &args[0].0;
                let _ = writeln!(
                    self.out,
                    "    {dst} = ({et} *)((uint8_t *)({r})->hdr + sizeof(nx_mutex_hdr));"
                );
            }
            RuntimeOp::SplitAtMut(elem) => {
                let et = self.c_ty(*elem);
                let tct = self.c_ty(dest_ty);
                let sl = &args[0].0;
                let mid = &args[1].0;
                let _ = writeln!(
                    self.out,
                    "    if ({mid} > ({sl}).len) nx_panic_cstr(\"split_at_mut index out of bounds\", \"{}\", {line}u);",
                    escape_c_path(&file)
                );
                let msl_ty = match self.types().get(dest_ty) {
                    MirTy::Tuple(es) => self.c_ty(es[0]),
                    _ => format!("nx_msl_{}", elem.0),
                };
                let _ = writeln!(
                    self.out,
                    "    {dst} = (({tct}){{ .f0 = (({msl_ty}){{ ({sl}).ptr, {mid} }}), .f1 = (({msl_ty}){{ ({sl}).ptr != NULL ? (({et} *)({sl}).ptr + {mid}) : NULL, ({sl}).len - {mid} }}) }});"
                );
            }
            RuntimeOp::IntTryFrom { src, dst: dst_int } => {
                let helper = self.ensure_try_from_helper(*src, *dst_int, dest_ty);
                let _ = writeln!(self.out, "    {dst} = {helper}({});", args[0].0);
            }
            // ---- UI runtime (docs/ui/UI_LANGUAGE.md §9.3) ---------------
            RuntimeOp::UiElement { name } => {
                let Some(prop_names) = Self::ui_element_prop_names(name) else {
                    self.err(E_CODEGEN, span, format!("unsupported ui element `{name}`"));
                    return;
                };
                if args.len() - 1 != prop_names.len() {
                    self.err(
                        E_CODEGEN,
                        span,
                        format!(
                            "ui element `{name}` expects {} props, got {}",
                            prop_names.len(),
                            args.len() - 1
                        ),
                    );
                    return;
                }
                let ctx = &args[0].0;
                let h = self.next_tmp();
                let n = prop_names.len();
                if n == 0 {
                    let _ = writeln!(
                        self.out,
                        "    {dst} = nx_ui_element({ctx}, \"{name}\", 0, NULL);"
                    );
                } else {
                    let mut moved_cleanup: Vec<String> = Vec::new();
                    let _ = writeln!(self.out, "    {{ nx_ui_prop _up{h}[{n}];");
                    for (i, (pname, (expr, ty))) in
                        prop_names.iter().zip(args[1..].iter()).enumerate()
                    {
                        let Some(init) = self.ui_prop_expr(pname, expr, *ty, span) else {
                            return;
                        };
                        let _ = writeln!(self.out, "        _up{h}[{i}] = {init};");
                        // `lower_ui_operand` moves by-value operands into an
                        // untracked temp; release moved Handler/Nodes buffers
                        // after `nx_ui_element` retains/copies them (9B.3c-2).
                        let (base, deref) = self.strip_ref_ty(*ty);
                        if !deref {
                            let inner_ty = match *self.types().get(base) {
                                MirTy::Adt(aid)
                                    if self.types().adt(aid).role == AdtRole::Option =>
                                {
                                    self.types()
                                        .adt(aid)
                                        .variants
                                        .iter()
                                        .find(|v| !v.fields.is_empty())
                                        .map(|v| v.fields[0])
                                }
                                _ => Some(base),
                            };
                            if let Some(it) = inner_ty {
                                match *self.types().get(it) {
                                    MirTy::Adt(aid)
                                        if self.is_ui_handle_adt(aid)
                                            && self
                                                .types()
                                                .adt(aid)
                                                .display_name
                                                .split('<')
                                                .next()
                                                == Some("Handler") =>
                                    {
                                        moved_cleanup.push(format!(
                                            "if (_up{h}[{i}].kind == NX_UIV_HANDLER) nx_ui_handler_drop(_up{h}[{i}].v.handle);"
                                        ));
                                    }
                                    MirTy::Vec(elem) if self.is_ui_handle_ty(elem) => {
                                        moved_cleanup.push(format!(
                                            "if (_up{h}[{i}].kind == NX_UIV_NODES) nx_free(_up{h}[{i}].v.nodes.ptr);"
                                        ));
                                    }
                                    _ => {}
                                }
                            }
                        }
                    }
                    let _ = writeln!(
                        self.out,
                        "        {dst} = nx_ui_element({ctx}, \"{name}\", {n}, _up{h});"
                    );
                    for stmt in moved_cleanup {
                        let _ = writeln!(self.out, "        {stmt}");
                    }
                    let _ = writeln!(self.out, "    }}");
                }
            }
            RuntimeOp::UiContextChild => {
                let (c, s, k) = (&args[0].0, &args[1].0, &args[2].0);
                let _ = writeln!(
                    self.out,
                    "    {dst} = nx_ui_context_child({c}, (uint64_t)({s}), (uint64_t)({k}));"
                );
            }
            RuntimeOp::UiContextKeyed => {
                let (c, k) = (&args[0].0, &args[1].0);
                let _ = writeln!(
                    self.out,
                    "    {dst} = nx_ui_context_keyed({c}, (uint64_t)({k}));"
                );
            }
            RuntimeOp::UiKeyNone => {
                let _ = writeln!(self.out, "    {dst} = nx_ui_key_none();");
            }
            RuntimeOp::UiKeyIndex => {
                let v = &args[0].0;
                let _ = writeln!(self.out, "    {dst} = nx_ui_key_index((uint64_t)({v}));");
            }
            RuntimeOp::UiKeyFromI64 => {
                let v = &args[0].0;
                let _ = writeln!(self.out, "    {dst} = nx_ui_key_from_i64((int64_t)({v}));");
            }
            RuntimeOp::UiKeyFromStr => {
                let v = &args[0].0;
                let s = match *self.types().get(self.strip_ref_ty(args[0].1).0) {
                    MirTy::String => {
                        if self.strip_ref_ty(args[0].1).1 {
                            format!("nx_string_as_str({v})")
                        } else {
                            format!("nx_string_as_str(&({v}))")
                        }
                    }
                    _ => {
                        if self.strip_ref_ty(args[0].1).1 {
                            format!("*({v})")
                        } else {
                            v.to_string()
                        }
                    }
                };
                let _ = writeln!(self.out, "    {dst} = nx_ui_key_from_str({s});");
            }
            RuntimeOp::UiStateSlot => {
                // args: [ctx, ordinal, init closure]; `T` is the closure's
                // return type. Freshness is consumed once, so the thunk runs
                // exactly once per (instance, ordinal) (§9.3.1).
                let (c, ord) = (&args[0].0, &args[1].0);
                let clo = &args[2].0;
                let closure_ty = args[2].1;
                let cid = match *self.types().get(closure_ty) {
                    MirTy::Closure(cid) => cid,
                    _ => {
                        self.err(
                            E_CODEGEN,
                            span,
                            "state slot init must be a closure".to_string(),
                        );
                        return;
                    }
                };
                let cl = self.types().closure(cid).clone();
                if !self.check_state_interior_payload(cl.ret_ty, span) {
                    return;
                }
                let retc = self.c_ty(cl.ret_ty);
                let fname = self.program.functions[cl.call_fn.0 as usize]
                    .mangled_name
                    .clone();
                let call = if cl.env_fields.is_empty() {
                    format!("{fname}()")
                } else {
                    format!("{fname}(&({clo}))")
                };
                let h = self.next_tmp();
                let drop_aware = self.types().needs_drop(cl.ret_ty);
                let slot_call = if drop_aware {
                    format!(
                        "nx_ui_state_slot_with_drop({c}, (uint64_t)({ord}), sizeof({retc}), {})",
                        self.drop_fn_name(cl.ret_ty)
                    )
                } else {
                    format!("nx_ui_state_slot({c}, (uint64_t)({ord}), sizeof({retc}))")
                };
                let _ = writeln!(self.out, "    {{ uint64_t _ss{h} = {slot_call};");
                let _ = writeln!(
                    self.out,
                    "      if (nx_ui_state_is_fresh(_ss{h})) {{ {retc} _sv{h} = {call}; nx_ui_state_initialize(_ss{h}, &_sv{h}, sizeof({retc})); }}"
                );
                if self.types().needs_drop(closure_ty) {
                    let _ = writeln!(self.out, "      nx_drop_{}(&({clo}));", closure_ty.0);
                }
                let _ = writeln!(self.out, "      {dst} = _ss{h}; }}");
            }
            RuntimeOp::UiStateGet => {
                if !self.check_state_interior_payload(dest_ty, span) {
                    return;
                }
                // `get` returns the payload by value.  A bytewise read is
                // sound only for Copy payloads; frozen sema does not encode
                // that bound, so enforce it here before emitting the read.
                if !self.types().is_copy(dest_ty) {
                    let payload = self.types().format(dest_ty);
                    self.err(
                        E_CODEGEN,
                        span,
                        format!("State<T>::get requires a Copy payload; T = {payload} is not Copy"),
                    );
                    return;
                }
                let st = &args[0].0;
                let tc = self.c_ty(dest_ty);
                let h = self.next_tmp();
                let _ = writeln!(self.out, "    {{ {tc} _sv{h} = ({tc}){{0}};");
                let _ = writeln!(
                    self.out,
                    "      nx_ui_state_read({st}, &_sv{h}, sizeof({tc}));"
                );
                let _ = writeln!(self.out, "      {dst} = _sv{h}; }}");
            }
            RuntimeOp::UiStateGetClone { slot, dest_type } => {
                // `get_clone` returns a new owner, not a borrow or a move out
                // of the slot. The lowerer records both the payload and result
                // types; check them before using the payload to select glue.
                let slot = *slot;
                let dest_type = *dest_type;
                if slot != dest_type || dest_ty != dest_type {
                    self.err(
                        E_CODEGEN,
                        span,
                        "State::get_clone MIR slot, result, and destination types differ",
                    );
                    return;
                }
                if args.len() != 1 {
                    self.err(
                        E_CODEGEN,
                        span,
                        "State::get_clone expects one State operand",
                    );
                    return;
                }
                if !self.check_state_interior_payload(slot, span) {
                    return;
                }
                // Keep the existing recursive State payload boundaries. In
                // particular, Option/Result/user enums never reach the
                // clone_fn call, even though sema has no Clone bound.
                if !self.check_state_enum_payload("get_clone", slot, span) {
                    return;
                }
                let needs_glue = self.clone_needs_glue(slot, &mut BTreeSet::new());
                if needs_glue && !self.clone_supported(slot, &mut BTreeSet::new()) {
                    let payload = self.types().format(slot);
                    self.err(
                        E_CODEGEN,
                        span,
                        format!(
                            "State<T>::get_clone does not support payload T = {payload}; no sound nx_clone_<MirTyId> glue is available"
                        ),
                    );
                    return;
                }

                let st = &args[0].0;
                let tc = self.c_ty(slot);
                let h = self.next_tmp();
                // nx_ui_state_read is the existing size-checked memcpy ABI;
                // there is no read_ptr ABI. `_sc` is a C-only bitwise staging
                // temporary, not a MIR-owned local, so it is never dropped.
                // This is essential for non-Copy values: its bytes alias the
                // slot until the clone fn has made an independent destination.
                let _ = writeln!(self.out, "    {{ {tc} _sc{h} = ({tc}){{0}};");
                let _ = writeln!(
                    self.out,
                    "      nx_ui_state_read({st}, &_sc{h}, sizeof({tc}));"
                );
                if self.types().is_copy(slot) || !needs_glue {
                    // Copy values (and non-Copy but resource-free values) need
                    // no allocation or clone helper. The assignment transfers
                    // the staged value into the MIR destination.
                    let _ = writeln!(self.out, "      {dst} = _sc{h}; }}");
                } else {
                    // The clone fn writes an independent value directly into
                    // the already-zeroed MIR destination. Neither `_sc` nor a
                    // second C result temporary is registered for cleanup;
                    // only `dst` owns the returned deep clone.
                    let clone = self.clone_fn_name(slot);
                    let _ = writeln!(self.out, "      {clone}(&_sc{h}, &({dst})); }}");
                }
            }
            RuntimeOp::UiStateSet => {
                // The destination is `()`, so recover the payload type from
                // the value argument. Keep the recursive Core-enum E0920 gate
                // before selecting either the Copy or drop-aware path.
                let payload_ty = self.strip_ref_ty(args[1].1).0;
                if !self.check_state_interior_payload(payload_ty, span) {
                    return;
                }
                if !self.check_state_enum_payload("set", payload_ty, span) {
                    return;
                }
                let st = &args[0].0;
                let v = &args[1].0;
                let vc = self.c_ty(payload_ty);
                if self.types().is_copy(payload_ty) {
                    let _ = writeln!(
                        self.out,
                        "    nx_ui_state_write({st}, &({v}), sizeof({vc}));"
                    );
                } else if self.types().needs_drop(payload_ty) {
                    let _ = writeln!(
                        self.out,
                        "    nx_ui_state_write_drop({st}, &({v}), sizeof({vc}));"
                    );
                } else {
                    // Non-Copy but drop-free values still transfer their
                    // representation. There is no old-value cleanup to run.
                    let _ = writeln!(
                        self.out,
                        "    nx_ui_state_write({st}, &({v}), sizeof({vc}));"
                    );
                }
                let _ = writeln!(self.out, "    {dst} = ((nx_unit){{0}});");
            }
            RuntimeOp::UiStateReplace => {
                // Read-then-write using the existing size-checked ABI
                // (docs/ui/STATE_MODEL.md §3.1–3.2). The old payload is read
                // into a distinct temporary before the new one is stored, and
                // that temporary becomes the destination. For supported
                // non-Copy non-enum payloads this transfers the old ownership
                // rather than cloning it; no drop/clone glue is added here.
                // The additive structural enum gate remains mandatory so the
                // builtin Option/Result ownership bug is never exposed.
                if !self.check_state_interior_payload(dest_ty, span) {
                    return;
                }
                if !self.check_state_enum_payload("replace", dest_ty, span) {
                    return;
                }
                let st = &args[0].0;
                let v = &args[1].0;
                let tc = self.c_ty(dest_ty);
                let vc = self.c_ty(self.strip_ref_ty(args[1].1).0);
                let h = self.next_tmp();
                let _ = writeln!(self.out, "    {{ {tc} _sr{h} = ({tc}){{0}};");
                let _ = writeln!(
                    self.out,
                    "      nx_ui_state_read_untracked({st}, &_sr{h}, sizeof({tc}));"
                );
                let _ = writeln!(
                    self.out,
                    "      nx_ui_state_write({st}, &({v}), sizeof({vc}));"
                );
                let _ = writeln!(self.out, "      {dst} = _sr{h}; }}");
            }
            RuntimeOp::UiStateUpdate { slot, closure }
            | RuntimeOp::UiStateWith { slot, closure, .. } => {
                let slot = *slot;
                let closure = *closure;
                if !self.check_state_interior_payload(slot, span) {
                    return;
                }
                let update = matches!(op, RuntimeOp::UiStateUpdate { .. });
                let dest_type = match op {
                    RuntimeOp::UiStateWith { dest_type, .. } => *dest_type,
                    _ => dest_ty,
                };
                if update && !matches!(self.types().get(dest_ty), MirTy::Unit) {
                    self.err(E_CODEGEN, span, "State::update must return unit");
                    return;
                }
                if dest_ty != dest_type {
                    self.err(
                        E_CODEGEN,
                        span,
                        "State::with MIR destination and result types differ".to_string(),
                    );
                    return;
                }
                let Some(adapter) = self.ui_state_adapter(slot, closure, dest_type, update, span)
                else {
                    return;
                };
                let st = &args[0].0;
                let clo = &args[1].0;
                let env = match *self.types().get(closure) {
                    MirTy::Closure(cid) if self.types().closure(cid).env_fields.is_empty() => {
                        "NULL".to_string()
                    }
                    _ => format!("(void *)&({clo})"),
                };
                let tc = self.c_ty(slot);
                let rc = self.c_ty(dest_type);
                let h = self.next_tmp();
                let (file, line) = self.span_loc(span);
                // Both adapters run inline; captured stack storage cannot escape.
                if update {
                    let _ = writeln!(
                        self.out,
                        "    if (nx_ui_state_update({st}, sizeof({tc}), {adapter}, {env}) != 0) nx_panic_cstr(\"ui state update failed\", \"{}\", {line}u);",
                        escape_c_path(&file)
                    );
                    if self.types().needs_drop(closure) {
                        let _ = writeln!(self.out, "    nx_drop_{}(&({clo}));", closure.0);
                    }
                    let _ = writeln!(self.out, "    {dst} = ((nx_unit){{0}});");
                    return;
                }
                // The adapter is invoked synchronously by nx_ui_state_with.
                // It is never stored, so no escaping closure/OQ-UI-16 path is
                // introduced.  A validation error is a programmer-contract
                // violation and follows the existing panic/abort policy.
                let _ = writeln!(self.out, "    {{ {rc} _wo{h} = ({rc}){{0}};");
                let _ = writeln!(
                    self.out,
                    "      int64_t _ws{h} = nx_ui_state_with({st}, sizeof({tc}), {adapter}, {env}, &_wo{h});"
                );
                let _ = writeln!(
                    self.out,
                    "      if (_ws{h} != 0) nx_panic_cstr(\"ui state with failed\", \"{}\", {}u);",
                    escape_c_path(&file),
                    line
                );
                if self.types().needs_drop(closure) {
                    let _ = writeln!(self.out, "      nx_drop_{}(&({clo}));", closure.0);
                }
                let _ = writeln!(self.out, "      {dst} = _wo{h}; }}");
            }
            RuntimeOp::UiHandlerNew => {
                let Some((adapter, env_drop)) = self.ui_handler_glue(args[0].1, span) else {
                    return;
                };
                let closure_ty = self.c_ty(args[0].1);
                let (env, env_size) = match *self.types().get(args[0].1) {
                    MirTy::Closure(cid) if self.types().closure(cid).env_fields.is_empty() => {
                        ("NULL".to_string(), "0u".to_string())
                    }
                    MirTy::Closure(_) => (
                        format!("(const void *)&({})", args[0].0),
                        format!("sizeof({closure_ty})"),
                    ),
                    _ => return,
                };
                let _ = writeln!(
                    self.out,
                    "    {dst} = nx_ui_handler_new_erased({adapter}, {env_drop}, {env}, {env_size});"
                );
            }
            RuntimeOp::UiHandlerNewAsync => {
                let Some((adapter, env_drop)) =
                    self.ui_async_handler_glue(args[0].1, span)
                else {
                    return;
                };
                let closure_ty = self.c_ty(args[0].1);
                let (env, env_size) = match *self.types().get(args[0].1) {
                    MirTy::Closure(cid) if self.types().closure(cid).env_fields.is_empty() => {
                        ("NULL".to_string(), "0u".to_string())
                    }
                    MirTy::Closure(_) => (
                        format!("(const void *)&({})", args[0].0),
                        format!("sizeof({closure_ty})"),
                    ),
                    _ => return,
                };
                let _ = writeln!(
                    self.out,
                    "    {dst} = nx_ui_handler_new_erased_async({adapter}, {env_drop}, {env}, {env_size});"
                );
            }
            RuntimeOp::UiHandlerClone => {
                let handle = format!("*({})", args[0].0);
                let _ = writeln!(self.out, "    {dst} = nx_ui_handler_retain({handle});");
            }
            RuntimeOp::UiHandlerCall { event } => {
                let handle = format!("*({})", args[0].0);
                let event_value = &args[1].0;
                let event_c_ty = self.c_ty(*event);
                if self.types().needs_drop(*event) {
                    let event_drop = self.drop_fn_name(*event);
                    let _ = writeln!(
                        self.out,
                        "    nx_ui_handler_call_with_drop({handle}, (void *)&({event_value}), sizeof({event_c_ty}), {event_drop});"
                    );
                } else {
                    let _ = writeln!(
                        self.out,
                        "    nx_ui_handler_call({handle}, (void *)&({event_value}), sizeof({event_c_ty}));"
                    );
                }
                let _ = writeln!(self.out, "    {dst} = ((nx_unit){{0}});");
            }
            RuntimeOp::UiSpawn => {
                // The runtime copies the frame (`size` bytes) at spawn, so the
                // heap block is freed here. Frame ownership moves to the task.
                let c = &args[0].0;
                let fut = &args[1].0;
                let fut_c = self.c_ty(args[1].1);
                let tid = self.next_tmp();
                let _ = writeln!(self.out, "    {fut_c} _fs{tid} = {fut};");
                let _ = writeln!(
                    self.out,
                    "    nx_ui_spawn({c}, _fs{tid}.poll, _fs{tid}.drop, _fs{tid}.frame, _fs{tid}.size);"
                );
                let _ = writeln!(self.out, "    nx_free(_fs{tid}.frame);");
                let _ = writeln!(self.out, "    {dst} = ((nx_unit){{0}});");
            }
            RuntimeOp::UiHook { kind } => {
                let c = &args[0].0;
                let closure = &args[1].0;
                let closure_ty = args[1].1;
                let Some((adapter, env_drop)) = self.ui_hook_glue(closure_ty, span) else {
                    return;
                };
                let c_closure_ty = self.c_ty(closure_ty);
                let (env, env_size) = match *self.types().get(closure_ty) {
                    MirTy::Closure(cid) if self.types().closure(cid).env_fields.is_empty() => {
                        ("NULL".to_string(), "0u".to_string())
                    }
                    MirTy::Closure(_) => (
                        format!("(const void *)&({closure})"),
                        format!("sizeof({c_closure_ty})"),
                    ),
                    _ => return,
                };
                let _ = writeln!(
                    self.out,
                    "    nx_ui_hook_set_erased({c}, {kind}, {adapter}, {env_drop}, {env}, {env_size});"
                );
                let _ = writeln!(self.out, "    {dst} = ((nx_unit){{0}});");
            }
            RuntimeOp::DurationFromMillis => {
                if let Some((v, _)) = args.first() {
                    let rct = self.c_ty(dest_ty);
                    let _ = writeln!(self.out, "    {dst} = (({rct}){{ .f0 = (uint64_t){v} }});");
                } else {
                    self.err(
                        E_CODEGEN,
                        span,
                        "Duration::from_millis expects one u64 argument",
                    );
                }
            }
            RuntimeOp::Timer => {
                // ADR-0055 (13C-pending-future-impl-1): suspending timer child.
                // The frame is runtime-private; `nx_ui_timer_frame_create`
                // fills in frame/out. The cast to task_poll_fn is an ABI cast:
                // both are `int (*)(void *, bool)` in the C ABI.
                if args.len() != 1 {
                    self.err(
                        E_CODEGEN,
                        span,
                        "timer await child expects exactly one Duration argument",
                    );
                } else {
                    let d = &args[0].0;
                    let _ = writeln!(
                        self.out,
                        "    {dst}.poll = (nx_ui_task_poll_fn)nx_ui_timer_poll;"
                    );
                    let _ = writeln!(
                        self.out,
                        "    {dst}.drop = (nx_ui_erased_drop)nx_ui_timer_drop;"
                    );
                    let _ = writeln!(self.out, "    {dst}.frame = NULL;");
                    let _ = writeln!(self.out, "    {dst}.out = NULL;");
                    let _ = writeln!(
                        self.out,
                        "    nx_ui_timer_frame_create((uint64_t){d}.f0, &{dst}.frame, &{dst}.out);"
                    );
                    let _ = writeln!(self.out, "    {dst}.size = 0;");
                }
            }
            RuntimeOp::UnsupportedProfile { .. } => {
                self.out.push_str("    NX_UNREACHABLE();\n");
            }
        }
    }

    fn ensure_try_from_helper(&mut self, src: MirTyId, dst: MirTyId, res_ty: MirTyId) -> String {
        let name = format!("nx_try_from_{}_{}_{}", src.0, dst.0, res_ty.0);
        if self.emitted_helpers.insert(name.clone()) {
            let sct = self.c_ty(src);
            let dct = self.c_ty(dst);
            let rct = self.c_ty(res_ty);
            let (s_signed, s_bits) = int_props(self.types().get(src));
            let (d_signed, d_bits) = int_props(self.types().get(dst));
            let mut body = String::new();
            let _ = writeln!(body, "static {rct} {name}({sct} v) {{");
            let cond = if !d_signed && s_signed {
                let d_max = u128::MAX >> (128 - d_bits);
                if s_bits > d_bits {
                    format!("v >= 0 && (nx_u128)v <= (nx_u128){d_max}ULL")
                } else {
                    "v >= 0".into()
                }
            } else if d_signed && !s_signed {
                let d_max = (1u128 << (d_bits - 1)) - 1;
                if s_bits >= d_bits {
                    format!("(nx_u128)v <= (nx_u128){d_max}ULL")
                } else {
                    "true".into()
                }
            } else if d_signed && s_signed {
                if s_bits > d_bits {
                    let d_min = -(1i128 << (d_bits - 1));
                    let d_max = (1i128 << (d_bits - 1)) - 1;
                    format!("(nx_i128)v >= (nx_i128){d_min}LL && (nx_i128)v <= (nx_i128){d_max}LL")
                } else {
                    "true".into()
                }
            } else if s_bits > d_bits {
                let d_max = u128::MAX >> (128 - d_bits);
                format!("(nx_u128)v <= (nx_u128){d_max}ULL")
            } else {
                "true".into()
            };
            let _ = writeln!(
                body,
                "    if ({cond}) return (({rct}){{ .tag = 0u, .data = {{ .v0 = {{ .f0 = ({dct})v }} }} }});"
            );
            let _ = writeln!(body, "    return (({rct}){{ .tag = 1u }});");
            body.push_str("}\n");
            self.helpers.push_str(&body);
        }
        name
    }

    fn emit_rvalue(&mut self, f: &MirFn, rv: &Rvalue, span: Span) -> String {
        let (file, line) = self.span_loc(span);
        match rv {
            Rvalue::Use(op) => self.emit_operand(f, op),
            Rvalue::Ref { mutable: _, place } | Rvalue::AddressOf { mutable: _, place } => {
                format!("(&({}))", self.emit_place(f, place))
            }
            Rvalue::UnaryOp(op, x) => {
                let ty = operand_ty(self.types(), f, x).unwrap_or(MirTyId(0));
                let xv = self.emit_operand(f, x);
                match op {
                    MirUnaryOp::Not => format!("(!({xv}))"),
                    MirUnaryOp::BitNot => {
                        let ct = self.c_ty(ty);
                        format!("(({ct})(~({xv})))")
                    }
                    MirUnaryOp::Neg => {
                        if self.types().is_float(ty) {
                            format!("(-({xv}))")
                        } else if let Some(sfx) = int_suffix(self.types().get(ty)) {
                            if self.options.overflow == OverflowMode::Wrap {
                                format!("nx_wneg_{sfx}({xv})")
                            } else {
                                format!("nx_neg_{sfx}({xv}, \"{}\", {line}u)", escape_c_path(&file))
                            }
                        } else {
                            format!("(-({xv}))")
                        }
                    }
                }
            }
            Rvalue::BinaryOp(op, l, r) => {
                let lty = operand_ty(self.types(), f, l).unwrap_or(MirTyId(0));
                let lv = self.emit_operand(f, l);
                let rv = self.emit_operand(f, r);
                match self.types().get(lty) {
                    MirTy::Str => match op {
                        MirBinaryOp::Eq => format!("nx_str_eq({lv}, {rv})"),
                        MirBinaryOp::Ne => format!("(!nx_str_eq({lv}, {rv}))"),
                        MirBinaryOp::Lt => format!("(nx_str_cmp({lv}, {rv}) < 0)"),
                        MirBinaryOp::Le => format!("(nx_str_cmp({lv}, {rv}) <= 0)"),
                        MirBinaryOp::Gt => format!("(nx_str_cmp({lv}, {rv}) > 0)"),
                        MirBinaryOp::Ge => format!("(nx_str_cmp({lv}, {rv}) >= 0)"),
                        _ => "false".into(),
                    },
                    MirTy::String => {
                        let id = self.next_tmp();
                        let _ = writeln!(
                            self.out,
                            "    nx_string _sl{id} = {lv}; nx_string _sr{id} = {rv};"
                        );
                        let a = format!("nx_string_as_str(&_sl{id})");
                        let b = format!("nx_string_as_str(&_sr{id})");
                        match op {
                            MirBinaryOp::Eq => format!("nx_str_eq({a}, {b})"),
                            MirBinaryOp::Ne => format!("(!nx_str_eq({a}, {b}))"),
                            MirBinaryOp::Lt => format!("(nx_str_cmp({a}, {b}) < 0)"),
                            MirBinaryOp::Le => format!("(nx_str_cmp({a}, {b}) <= 0)"),
                            MirBinaryOp::Gt => format!("(nx_str_cmp({a}, {b}) > 0)"),
                            MirBinaryOp::Ge => format!("(nx_str_cmp({a}, {b}) >= 0)"),
                            _ => "false".into(),
                        }
                    }
                    _ if op.is_comparison() => {
                        let sym = match op {
                            MirBinaryOp::Eq => "==",
                            MirBinaryOp::Ne => "!=",
                            MirBinaryOp::Lt => "<",
                            MirBinaryOp::Le => "<=",
                            MirBinaryOp::Gt => ">",
                            MirBinaryOp::Ge => ">=",
                            _ => unreachable!(),
                        };
                        format!("(({lv}) {sym} ({rv}))")
                    }
                    _ if self.types().is_float(lty) => {
                        let sym = match op {
                            MirBinaryOp::Add => "+",
                            MirBinaryOp::Sub => "-",
                            MirBinaryOp::Mul => "*",
                            MirBinaryOp::Div => "/",
                            MirBinaryOp::Rem => {
                                return if self.types().get(lty) == &MirTy::F32 {
                                    format!("fmodf({lv}, {rv})")
                                } else {
                                    format!("fmod({lv}, {rv})")
                                };
                            }
                            _ => "+",
                        };
                        format!("(({lv}) {sym} ({rv}))")
                    }
                    _ => {
                        let sfx = int_suffix(self.types().get(lty)).unwrap_or("i32");
                        let wrap = self.options.overflow == OverflowMode::Wrap;
                        let ef = escape_c_path(&file);
                        let ct = self.c_ty(lty);
                        match op {
                            MirBinaryOp::Add => {
                                if wrap {
                                    format!("nx_wadd_{sfx}({lv}, {rv})")
                                } else {
                                    format!("nx_add_{sfx}({lv}, {rv}, \"{ef}\", {line}u)")
                                }
                            }
                            MirBinaryOp::Sub => {
                                if wrap {
                                    format!("nx_wsub_{sfx}({lv}, {rv})")
                                } else {
                                    format!("nx_sub_{sfx}({lv}, {rv}, \"{ef}\", {line}u)")
                                }
                            }
                            MirBinaryOp::Mul => {
                                if wrap {
                                    format!("nx_wmul_{sfx}({lv}, {rv})")
                                } else {
                                    format!("nx_mul_{sfx}({lv}, {rv}, \"{ef}\", {line}u)")
                                }
                            }
                            MirBinaryOp::Div => {
                                format!("nx_div_{sfx}({lv}, {rv}, \"{ef}\", {line}u)")
                            }
                            MirBinaryOp::Rem => {
                                format!("nx_rem_{sfx}({lv}, {rv}, \"{ef}\", {line}u)")
                            }
                            MirBinaryOp::Shl => {
                                format!("nx_shl_{sfx}({lv}, {rv}, \"{ef}\", {line}u)")
                            }
                            MirBinaryOp::Shr => {
                                format!("nx_shr_{sfx}({lv}, {rv}, \"{ef}\", {line}u)")
                            }
                            MirBinaryOp::BitAnd => format!("(({ct})(({lv}) & ({rv})))"),
                            MirBinaryOp::BitOr => format!("(({ct})(({lv}) | ({rv})))"),
                            MirBinaryOp::BitXor => format!("(({ct})(({lv}) ^ ({rv})))"),
                            _ => unreachable!(),
                        }
                    }
                }
            }
            Rvalue::Cast { kind, operand, ty } => {
                let src_ty = operand_ty(self.types(), f, operand).unwrap_or(MirTyId(0));
                let v = self.emit_operand(f, operand);
                let dct = self.c_ty(*ty);
                match kind {
                    CastKind::IntToInt
                    | CastKind::IntToFloat
                    | CastKind::FloatToFloat
                    | CastKind::CharToU32
                    | CastKind::BoolToInt
                    | CastKind::PtrToPtr
                    | CastKind::RefToRawPtr
                    | CastKind::FnToPtr
                    | CastKind::Reborrow => format!("(({dct})({v}))"),
                    CastKind::FloatToInt => {
                        let fs = if self.types().get(src_ty) == &MirTy::F32 {
                            "f32"
                        } else {
                            "f64"
                        };
                        let is = int_suffix(self.types().get(*ty)).unwrap_or("i32");
                        if is == "i128" || is == "u128" {
                            format!("(({dct})({v}))")
                        } else {
                            format!(
                                "nx_f2i_{fs}_{is}({v}, \"{}\", {line}u)",
                                escape_c_path(&file)
                            )
                        }
                    }
                    CastKind::ArrayToSlice => {
                        let len = match self.types().get(src_ty) {
                            MirTy::Ref(a) | MirTy::MutRef(a) => match self.types().get(*a) {
                                MirTy::Array(_, n) => *n,
                                _ => 0,
                            },
                            _ => 0,
                        };
                        if len == 0 {
                            format!("(({dct}){{ NULL, 0 }})")
                        } else {
                            format!("(({dct}){{ ({v})->data, {len}u }})")
                        }
                    }
                    CastKind::ArrayToMutSlice => {
                        let len = match self.types().get(src_ty) {
                            MirTy::MutRef(a) => match self.types().get(*a) {
                                MirTy::Array(_, n) => *n,
                                _ => 0,
                            },
                            _ => 0,
                        };
                        if len == 0 {
                            format!("(({dct}){{ NULL, 0 }})")
                        } else {
                            format!("(({dct}){{ ({v})->data, {len}u }})")
                        }
                    }
                    CastKind::MutSliceToSlice => {
                        let id = self.next_tmp();
                        let sct = self.c_ty(src_ty);
                        let _ = writeln!(self.out, "    {sct} _ms{id} = {v};");
                        format!("(({dct}){{ _ms{id}.ptr, _ms{id}.len }})")
                    }
                }
            }
            Rvalue::Aggregate(kind, ops) => self.emit_aggregate(f, kind, ops),
            Rvalue::Discriminant(place) => format!("(({}).tag)", self.emit_place(f, place)),
            Rvalue::Len(place) => {
                let pty = place_ty(self.types(), f, place).unwrap_or(MirTyId(0));
                let p = self.emit_place(f, place);
                match self.types().get(pty) {
                    MirTy::Array(_, n) => format!("((size_t){n}ULL)"),
                    MirTy::Slice(_) | MirTy::MutSlice(_) | MirTy::Vec(_) => {
                        format!("(({p}).len)")
                    }
                    _ => "((size_t)0)".into(),
                }
            }
        }
    }

    fn emit_aggregate(&mut self, f: &MirFn, kind: &AggregateKind, ops: &[Operand]) -> String {
        let vals: Vec<String> = ops.iter().map(|o| self.emit_operand(f, o)).collect();
        match kind {
            AggregateKind::Tuple => {
                if vals.is_empty() {
                    return "((nx_unit){0})".into();
                }
                let tys: Vec<MirTyId> = ops
                    .iter()
                    .map(|o| operand_ty(self.types(), f, o).unwrap_or(MirTyId(0)))
                    .collect();
                let tid = self
                    .types()
                    .find_ty(&MirTy::Tuple(tys))
                    .unwrap_or(MirTyId(0));
                let ct = self.c_ty(tid);
                let fields: Vec<String> = vals
                    .iter()
                    .enumerate()
                    .map(|(i, v)| format!(".f{i} = {v}"))
                    .collect();
                format!("(({ct}){{ {} }})", fields.join(", "))
            }
            AggregateKind::Array(elem) => {
                let tid = self
                    .types()
                    .find_ty(&MirTy::Array(*elem, ops.len() as u64))
                    .unwrap_or(MirTyId(0));
                let ct = self.c_ty(tid);
                if vals.is_empty() {
                    format!("(({ct}){{0}})")
                } else {
                    format!("(({ct}){{ .data = {{ {} }} }})", vals.join(", "))
                }
            }
            AggregateKind::Struct(aid) => {
                let ct = self.types().adt(*aid).c_name.clone();
                if vals.is_empty() {
                    format!("(({ct}){{0}})")
                } else {
                    let fields: Vec<String> = vals
                        .iter()
                        .enumerate()
                        .map(|(i, v)| format!(".f{i} = {v}"))
                        .collect();
                    format!("(({ct}){{ {} }})", fields.join(", "))
                }
            }
            AggregateKind::EnumVariant(aid, vi) => {
                let ct = self.types().adt(*aid).c_name.clone();
                if vals.is_empty() {
                    format!("(({ct}){{ .tag = {vi}u }})")
                } else {
                    let fields: Vec<String> = vals
                        .iter()
                        .enumerate()
                        .map(|(i, v)| format!(".f{i} = {v}"))
                        .collect();
                    format!(
                        "(({ct}){{ .tag = {vi}u, .data = {{ .v{vi} = {{ {} }} }} }})",
                        fields.join(", ")
                    )
                }
            }
            AggregateKind::Closure(cid) => {
                let ct = format!("nx_cl_{}", cid.0);
                if vals.is_empty() {
                    format!("(({ct}){{0}})")
                } else {
                    let mut fields: Vec<String> = vals
                        .iter()
                        .enumerate()
                        .map(|(i, v)| format!(".f{i} = {v}"))
                        .collect();
                    let closure = self.types().closure(*cid).clone();
                    for (i, field) in closure.env_fields.iter().enumerate() {
                        if !self.types().needs_drop(field.ty) {
                            continue;
                        }
                        if let Some(leaves) = self.capture_decomposable_leaves(field.ty) {
                            fields.extend(leaves.iter().map(|leaf| {
                                format!(".{} = true", Self::capture_leaf_flag_name(i, leaf))
                            }));
                        } else {
                            fields.push(format!("._owned{i} = true"));
                        }
                    }
                    format!("(({ct}){{ {} }})", fields.join(", "))
                }
            }
            AggregateKind::Range(elem) => {
                let tid = self
                    .types()
                    .find_ty(&MirTy::Range(*elem))
                    .unwrap_or(MirTyId(0));
                let ct = self.c_ty(tid);
                format!(
                    "(({ct}){{ .start = {}, .end = {}, .inclusive = {} }})",
                    vals[0], vals[1], vals[2]
                )
            }
        }
    }

    fn emit_place(&mut self, f: &MirFn, place: &Place) -> String {
        let mut expr = self.lref(f, place.local.0);
        let mut cur_ty = f.locals[place.local.0 as usize].ty;
        for proj in &place.projections {
            match proj {
                Projection::Deref => match self.types().get(cur_ty).clone() {
                    MirTy::Ref(inner)
                    | MirTy::MutRef(inner)
                    | MirTy::RawPtr { inner, .. }
                    | MirTy::Box(inner) => {
                        expr = format!("(*({expr}))");
                        cur_ty = inner;
                    }
                    MirTy::Shared(inner) => {
                        let it = self.c_ty(inner);
                        expr = format!(
                            "(*(const {it} *)((const uint8_t *)({expr}).hdr + sizeof(nx_shared_hdr)))"
                        );
                        cur_ty = inner;
                    }
                    MirTy::Mutex(inner) | MirTy::LockGuard(inner) => {
                        let it = self.c_ty(inner);
                        expr =
                            format!("(*({it} *)((uint8_t *)({expr}).hdr + sizeof(nx_mutex_hdr)))");
                        cur_ty = inner;
                    }
                    _ => {
                        expr = format!("(*({expr}))");
                    }
                },
                Projection::Field(idx, fty) => {
                    expr = format!("({expr}).f{idx}");
                    cur_ty = *fty;
                }
                Projection::VariantField { variant, field, ty } => {
                    expr = format!("({expr}).data.v{variant}.f{field}");
                    cur_ty = *ty;
                }
                Projection::Index(idx_local) => match self.types().get(cur_ty).clone() {
                    MirTy::Array(elem, _) => {
                        expr = format!("({expr}).data[{}]", self.lref(f, idx_local.0));
                        cur_ty = elem;
                    }
                    MirTy::Slice(elem) | MirTy::MutSlice(elem) | MirTy::Vec(elem) => {
                        expr = format!("({expr}).ptr[{}]", self.lref(f, idx_local.0));
                        cur_ty = elem;
                    }
                    _ => {}
                },
            }
        }
        expr
    }

    /// Identify a move rooted at one complete closure-environment field. The
    /// returned place addresses the environment object itself so its per-field
    /// ownership bit can be cleared before the moved value is read.
    fn closure_capture_move_target(
        &self,
        f: &MirFn,
        place: &Place,
    ) -> Option<(ClosureId, usize, bool, Place)> {
        if f.locals.get(1).map(|param| param.id) != Some(place.local) {
            return None;
        }
        let root_ty = f.locals.get(place.local.0 as usize)?.ty;
        let (MirTy::Ref(closure_ty) | MirTy::MutRef(closure_ty)) = self.types().get(root_ty) else {
            return None;
        };
        let MirTy::Closure(cid) = self.types().get(*closure_ty) else {
            return None;
        };
        if self.types().closure(*cid).call_fn != f.id {
            return None;
        }
        let deref_prefix = 1usize;
        if deref_prefix == 1 && !matches!(place.projections.first(), Some(Projection::Deref)) {
            return None;
        }
        let Some(Projection::Field(field, _)) = place.projections.get(deref_prefix) else {
            return None;
        };
        let env = Place {
            local: place.local,
            projections: place.projections[..deref_prefix].to_vec(),
        };
        Some((
            *cid,
            *field,
            place.projections.len() == deref_prefix + 1,
            env,
        ))
    }

    fn emit_operand(&mut self, f: &MirFn, op: &Operand) -> String {
        match op {
            Operand::Copy(place) => self.emit_place(f, place),
            Operand::Move(place) => {
                let value = self.emit_place(f, place);
                if let Some((closure, field, complete, env_place)) =
                    self.closure_capture_move_target(f, place)
                    && let Some(captured) = self.types().closure(closure).env_fields.get(field)
                    && self.types().needs_drop(captured.ty)
                {
                    let env = self.emit_place(f, &env_place);
                    if complete {
                        self.emit_capture_leaf_flags_cleared_for(&env, closure, field, &[]);
                    } else if self.capture_static_submove_supported(closure, field, place) {
                        // ADR-0049 Decision 2: a supported static-field
                        // sub-move clears exactly the moved subtree's leaf
                        // bits; the still-owned leaves stay exact.
                        let prefix = Self::capture_static_sub_path(&place.projections[2..])
                            .expect("supported sub-move path is all static fields");
                        self.emit_capture_leaf_flags_cleared_for(&env, closure, field, &prefix);
                    } else if place_ty(self.types(), f, place)
                        .is_ok_and(|ty| self.types().needs_drop(ty))
                    {
                        self.err(
                            E_CODEGEN,
                            f.span,
                            "E0920: partial moves from a closure-environment capture remain unsupported; move the complete captured value instead (Core drop-flag limitation)".to_string(),
                        );
                    }
                }
                self.emit_partial_drop_flags_cleared_for_move(f, place);
                value
            }
            Operand::Constant(c) => self.emit_const(c),
        }
    }

    fn emit_const(&mut self, c: &MirConst) -> String {
        match &c.value {
            MirConstVal::Unit => "((nx_unit){0})".into(),
            MirConstVal::Bool(b) => if *b { "true" } else { "false" }.into(),
            MirConstVal::Int(i) => self.format_int_bits(c.ty, *i as u128),
            MirConstVal::Uint(u) => self.format_int_bits(c.ty, *u),
            MirConstVal::Char(ch) => format!("((uint32_t){:#x}u)", *ch as u32),
            MirConstVal::Float(v) => {
                let is_f32 = self.types().get(c.ty) == &MirTy::F32;
                if v.is_nan() {
                    if is_f32 {
                        "((float)NAN)".into()
                    } else {
                        "((double)NAN)".into()
                    }
                } else if v.is_infinite() {
                    let sign = if v.is_sign_negative() { "-" } else { "" };
                    if is_f32 {
                        format!("((float)({sign}INFINITY))")
                    } else {
                        format!("((double)({sign}INFINITY))")
                    }
                } else {
                    let mut s = format!("{v:?}");
                    if !s.contains('.') && !s.contains('e') && !s.contains('E') {
                        s.push_str(".0");
                    }
                    if is_f32 {
                        format!("((float){s}f)")
                    } else {
                        format!("((double){s})")
                    }
                }
            }
            MirConstVal::Str(s) => {
                if s.is_empty() {
                    "((nx_str){ NULL, 0 })".into()
                } else {
                    format!(
                        "((nx_str){{ (const uint8_t *)\"{}\", {}u }})",
                        escape_c_bytes(s.as_bytes()),
                        s.len()
                    )
                }
            }
            MirConstVal::Bytes(b) => {
                if b.is_empty() {
                    let ct = self.c_ty(c.ty);
                    format!("(({ct}){{0}})")
                } else {
                    let ct = self.c_ty(c.ty);
                    let list = b
                        .iter()
                        .map(|x| format!("{x}u"))
                        .collect::<Vec<_>>()
                        .join(", ");
                    format!("(({ct}){{ .data = {{ {list} }} }})")
                }
            }
            MirConstVal::FnPtr(fid) => self.program.functions[fid.0 as usize].mangled_name.clone(),
        }
    }

    fn format_int_bits(&self, ty: MirTyId, bits: u128) -> String {
        match self.types().get(ty) {
            MirTy::I8 => format!("((int8_t)(uint8_t){:#x}u)", bits as u8),
            MirTy::I16 => format!("((int16_t)(uint16_t){:#x}u)", bits as u16),
            MirTy::I32 => format!("((int32_t)(uint32_t){:#x}u)", bits as u32),
            MirTy::I64 => format!("((int64_t)(uint64_t){:#x}ULL)", bits as u64),
            MirTy::Isize => format!("((ptrdiff_t)(size_t){:#x}ULL)", bits as u64),
            MirTy::U8 => format!("((uint8_t){:#x}u)", bits as u8),
            MirTy::U16 => format!("((uint16_t){:#x}u)", bits as u16),
            MirTy::U32 | MirTy::Char => format!("((uint32_t){:#x}u)", bits as u32),
            MirTy::U64 => format!("((uint64_t){:#x}ULL)", bits as u64),
            MirTy::Usize => format!("((size_t){:#x}ULL)", bits as u64),
            MirTy::I128 => {
                let hi = (bits >> 64) as u64;
                let lo = bits as u64;
                format!("((nx_i128)((((nx_u128){hi:#x}ULL) << 64) | (nx_u128){lo:#x}ULL))")
            }
            MirTy::U128 => {
                let hi = (bits >> 64) as u64;
                let lo = bits as u64;
                format!("((((nx_u128){hi:#x}ULL) << 64) | (nx_u128){lo:#x}ULL)")
            }
            _ => format!("((int32_t)(uint32_t){:#x}u)", bits as u32),
        }
    }

    fn emit_c_main(&mut self, entry_id: MirFnId) {
        self.reset_line_directive();
        let entry = &self.program.functions[entry_id.0 as usize];
        let ret_ty = entry.locals[0].ty;
        let mangled = entry.mangled_name.clone();
        self.out.push_str("\n/* === Native C entrypoint === */\n");
        self.out.push_str("NX_EXPORT int main(void) {\n");
        match self.types().get(ret_ty).clone() {
            MirTy::Unit | MirTy::Never => {
                let _ = writeln!(self.out, "    (void){mangled}();");
                self.out.push_str("    return 0;\n");
            }
            MirTy::Adt(aid) if self.types().adt(aid).role == AdtRole::Result => {
                let rct = self.c_ty(ret_ty);
                let _ = writeln!(self.out, "    {rct} _res = {mangled}();");
                self.out.push_str("    if (_res.tag == 0u) {\n");
                if self.types().needs_drop(ret_ty) {
                    let _ = writeln!(self.out, "        nx_drop_{}(&_res);", ret_ty.0);
                }
                self.out.push_str("        return 0;\n    }\n");
                let err_ty = self
                    .types()
                    .adt(aid)
                    .variants
                    .get(1)
                    .and_then(|v| v.fields.first().copied());
                self.out
                    .push_str("    (void)fprintf(stderr, \"error: \");\n");
                match err_ty.map(|t| self.types().get(t).clone()) {
                    Some(MirTy::String) => {
                        self.out.push_str("    if (_res.data.v1.f0.len > 0) (void)fwrite(_res.data.v1.f0.ptr, 1, _res.data.v1.f0.len, stderr);\n");
                    }
                    Some(MirTy::Str) => {
                        self.out.push_str("    if (_res.data.v1.f0.len > 0) (void)fwrite(_res.data.v1.f0.ptr, 1, _res.data.v1.f0.len, stderr);\n");
                    }
                    Some(MirTy::I8 | MirTy::I16 | MirTy::I32 | MirTy::I64 | MirTy::Isize) => {
                        self.out.push_str(
                            "    (void)fprintf(stderr, \"%\" PRId64, (int64_t)_res.data.v1.f0);\n",
                        );
                    }
                    Some(MirTy::U8 | MirTy::U16 | MirTy::U32 | MirTy::U64 | MirTy::Usize) => {
                        self.out.push_str(
                            "    (void)fprintf(stderr, \"%\" PRIu64, (uint64_t)_res.data.v1.f0);\n",
                        );
                    }
                    Some(MirTy::Adt(ea)) => {
                        let eadt = self.types().adt(ea).clone();
                        let _ = writeln!(
                            self.out,
                            "    (void)fprintf(stderr, \"{}\");",
                            escape_c_path(&eadt.display_name)
                        );
                        if eadt.kind == AdtKind::Enum && !eadt.variants.is_empty() {
                            self.out.push_str("    switch (_res.data.v1.f0.tag) {\n");
                            for (vi, v) in eadt.variants.iter().enumerate() {
                                let _ = writeln!(
                                    self.out,
                                    "        case {vi}u: (void)fprintf(stderr, \"::{}\"); break;",
                                    escape_c_path(&v.name)
                                );
                            }
                            self.out.push_str("        default: break;\n    }\n");
                        }
                    }
                    _ => {
                        self.out.push_str("    (void)fprintf(stderr, \"Err\");\n");
                    }
                }
                self.out.push_str("    (void)fputc('\\n', stderr);\n");
                self.out.push_str("    (void)fflush(stderr);\n");
                if self.types().needs_drop(ret_ty) {
                    let _ = writeln!(self.out, "    nx_drop_{}(&_res);", ret_ty.0);
                }
                self.out.push_str("    return 1;\n");
            }
            _ => {
                let _ = writeln!(self.out, "    (void){mangled}();");
                self.out.push_str("    return 0;\n");
            }
        }
        self.out.push_str("}\n");
    }

    fn next_tmp(&mut self) -> u32 {
        let id = self.tmp_counter;
        self.tmp_counter += 1;
        id
    }
}

fn int_suffix(ty: &MirTy) -> Option<&'static str> {
    match ty {
        MirTy::I8 => Some("i8"),
        MirTy::I16 => Some("i16"),
        MirTy::I32 => Some("i32"),
        MirTy::I64 => Some("i64"),
        MirTy::I128 => Some("i128"),
        MirTy::Isize => Some("isize"),
        MirTy::U8 => Some("u8"),
        MirTy::U16 => Some("u16"),
        MirTy::U32 => Some("u32"),
        MirTy::U64 => Some("u64"),
        MirTy::U128 => Some("u128"),
        MirTy::Usize => Some("usize"),
        _ => None,
    }
}

fn int_props(ty: &MirTy) -> (bool, u32) {
    match ty {
        MirTy::I8 => (true, 8),
        MirTy::I16 => (true, 16),
        MirTy::I32 => (true, 32),
        MirTy::I64 | MirTy::Isize => (true, 64),
        MirTy::I128 => (true, 128),
        MirTy::U8 => (false, 8),
        MirTy::U16 => (false, 16),
        MirTy::U32 => (false, 32),
        MirTy::U64 | MirTy::Usize => (false, 64),
        MirTy::U128 => (false, 128),
        _ => (true, 32),
    }
}

fn escape_c_bytes(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len());
    for &b in bytes {
        match b {
            b'\\' => out.push_str("\\\\"),
            b'"' => out.push_str("\\\""),
            b'\n' => out.push_str("\\n"),
            b'\r' => out.push_str("\\r"),
            b'\t' => out.push_str("\\t"),
            b'?' => out.push_str("\\?"), // prevent C trigraphs
            0x20..=0x7e => out.push(b as char),
            other => {
                // Always 3-digit octal so following hex digits are never consumed.
                let _ = write!(out, "\\{other:03o}");
            }
        }
    }
    out
}

fn escape_c_path(s: &str) -> String {
    escape_c_bytes(s.as_bytes())
}

#[allow(dead_code)]
fn _local_unused(_l: LocalId) {}
