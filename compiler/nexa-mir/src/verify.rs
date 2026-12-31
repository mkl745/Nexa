//! Strict MIR verifier covering all 7 invalid-IR classes (`E0910`..`E0915`).
//!
//! Only this module can construct [`VerifiedMir`], preventing invalid IR from
//! reaching any code generation backend silently.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use nexa_diag::{Diagnostic, Diagnostics, Stage};
use nexa_source::Span;

use crate::VerifiedMir;
use crate::ir::*;

/// Invalid CFG (empty blocks, out-of-bounds target, duplicate switch arm, missing terminator).
pub const E_MIR_CFG: &str = "E0910";
/// Type-inconsistent operation, cast, call, projection, switch, or assert.
pub const E_MIR_TYPE: &str = "E0911";
/// Undefined/uninitialized value or out-of-bounds id/local/return place.
pub const E_MIR_UNDEF: &str = "E0912";
/// Broken ownership invariant (use-after-move, Copy of !Copy, bad StorageLive/Dead, bad Drop).
pub const E_MIR_OWNERSHIP: &str = "E0913";
/// Invalid reference (ref to dead local, &mut of immutable place, write through &, escaping ref).
pub const E_MIR_REF: &str = "E0914";
/// Unsupported lowering state (Error/UnsizedSlice, Suspend in sync fn, non-FFI extern, mono depth).
pub const E_MIR_UNSUPPORTED: &str = "E0915";

/// Whether `actual` may be assigned where `expected` is declared.
///
/// The only subtyping the MIR admits is the safe pointer widening
/// `*mut T -> *const T`, which mirrors C's implicit `T * -> const T *`
/// conversion at an FFI boundary (sema applies the same rule). Everything else
/// must match exactly.
fn assignable(types: &MirTypeArena, expected: MirTyId, actual: MirTyId) -> bool {
    if expected == actual {
        return true;
    }
    match (types.get(expected), types.get(actual)) {
        (
            MirTy::RawPtr {
                mutable: false,
                inner: e,
            },
            MirTy::RawPtr {
                mutable: true,
                inner: a,
            },
        ) => e == a,
        _ => false,
    }
}

/// Verifies `program` and, on success, returns a [`VerifiedMir`] proof token.
pub fn verify_mir(program: MirProgram) -> Result<VerifiedMir, Diagnostics> {
    let mut diags = Diagnostics::new();
    verify_types_and_externs(&program, &mut diags);
    if let Some(entry) = program.entry
        && (entry.0 as usize) >= program.functions.len()
    {
        diags.push(Diagnostic::error_without_span(
            E_MIR_UNDEF,
            Stage::Mir,
            format!("entry function id {} out of bounds", entry.0),
        ));
    }
    for f in &program.functions {
        verify_fn(&program, f, &mut diags);
    }
    if diags.has_errors() {
        Err(diags)
    } else {
        Ok(VerifiedMir { program })
    }
}

fn verify_types_and_externs(program: &MirProgram, diags: &mut Diagnostics) {
    let ty_count = program.types.all_types().len();
    let adt_count = program.types.adts.len();
    let closure_count = program.types.closures.len();
    let fn_count = program.functions.len();

    let check_ty_id = |id: MirTyId, span: Span, what: &str, diags: &mut Diagnostics| {
        if (id.0 as usize) >= ty_count {
            diags.push(Diagnostic::error(
                E_MIR_UNDEF,
                Stage::Mir,
                span,
                format!("type id {} out of bounds in {what}", id.0),
            ));
        }
    };

    for adt in &program.types.adts {
        for f in &adt.fields {
            check_ty_id(
                f.ty,
                adt.span,
                &format!("struct `{}`", adt.display_name),
                diags,
            );
        }
        for v in &adt.variants {
            for &t in &v.fields {
                check_ty_id(
                    t,
                    adt.span,
                    &format!("enum `{}`::`{}`", adt.display_name, v.name),
                    diags,
                );
            }
        }
        if let Some(df) = adt.drop_fn
            && (df.0 as usize) >= fn_count
        {
            diags.push(Diagnostic::error(
                E_MIR_UNDEF,
                Stage::Mir,
                adt.span,
                format!(
                    "drop_fn id {} out of bounds on `{}`",
                    df.0, adt.display_name
                ),
            ));
        }
    }
    for c in &program.types.closures {
        for f in &c.env_fields {
            check_ty_id(f.ty, c.span, "closure env field", diags);
        }
        for &p in &c.param_tys {
            check_ty_id(p, c.span, "closure param", diags);
        }
        check_ty_id(c.ret_ty, c.span, "closure ret", diags);
        if (c.call_fn.0 as usize) >= fn_count {
            diags.push(Diagnostic::error(
                E_MIR_UNDEF,
                Stage::Mir,
                c.span,
                format!("closure call_fn id {} out of bounds", c.call_fn.0),
            ));
        }
    }
    for (idx, ty) in program.types.all_types().iter().enumerate() {
        match ty {
            MirTy::Adt(id) if (id.0 as usize) >= adt_count => {
                diags.push(Diagnostic::error_without_span(
                    E_MIR_UNDEF,
                    Stage::Mir,
                    format!("type {idx} references out-of-bounds ADT {}", id.0),
                ));
            }
            MirTy::Closure(id) if (id.0 as usize) >= closure_count => {
                diags.push(Diagnostic::error_without_span(
                    E_MIR_UNDEF,
                    Stage::Mir,
                    format!("type {idx} references out-of-bounds closure {}", id.0),
                ));
            }
            _ => {}
        }
    }
    for ext in &program.externs {
        for &p in &ext.params {
            check_ty_id(p, ext.span, &format!("extern `{}` param", ext.name), diags);
            if !program.types.is_ffi_safe(p) {
                diags.push(Diagnostic::error(
                    E_MIR_UNSUPPORTED,
                    Stage::Mir,
                    ext.span,
                    format!(
                        "extern `{}` parameter type `{}` is not FFI-safe",
                        ext.name,
                        program.types.format(p)
                    ),
                ));
            }
        }
        check_ty_id(
            ext.ret,
            ext.span,
            &format!("extern `{}` return", ext.name),
            diags,
        );
        if !program.types.is_ffi_safe(ext.ret) {
            diags.push(Diagnostic::error(
                E_MIR_UNSUPPORTED,
                Stage::Mir,
                ext.span,
                format!(
                    "extern `{}` return type `{}` is not FFI-safe",
                    ext.name,
                    program.types.format(ext.ret)
                ),
            ));
        }
    }
}

/// Computes the projected type of `place` inside `f`.
pub fn place_ty(types: &MirTypeArena, f: &MirFn, place: &Place) -> Result<MirTyId, String> {
    let decl = f
        .locals
        .get(place.local.0 as usize)
        .ok_or_else(|| format!("local _{} out of bounds", place.local.0))?;
    let mut cur = decl.ty;
    for proj in &place.projections {
        let Some(form) = types.try_get(cur) else {
            return Err(format!("type id {} out of bounds", cur.0));
        };
        match proj {
            Projection::Deref => match form {
                MirTy::Ref(inner)
                | MirTy::MutRef(inner)
                | MirTy::RawPtr { inner, .. }
                | MirTy::Box(inner)
                | MirTy::Shared(inner)
                | MirTy::LockGuard(inner) => cur = *inner,
                _ => return Err(format!("cannot dereference `{}`", types.format(cur))),
            },
            Projection::Field(idx, declared) => {
                let expected = match form {
                    MirTy::Tuple(elems) => elems
                        .get(*idx)
                        .copied()
                        .ok_or_else(|| format!("tuple field .{idx} out of bounds"))?,
                    MirTy::Adt(adt_id) => {
                        let adt = types
                            .try_adt(*adt_id)
                            .ok_or_else(|| format!("adt {} out of bounds", adt_id.0))?;
                        if adt.kind != AdtKind::Struct {
                            return Err(format!(
                                "cannot project struct field on enum `{}`",
                                adt.display_name
                            ));
                        }
                        adt.fields.get(*idx).map(|f| f.ty).ok_or_else(|| {
                            format!(
                                "field .{idx} out of bounds on struct `{}`",
                                adt.display_name
                            )
                        })?
                    }
                    MirTy::Closure(cid) => {
                        let cl = types
                            .try_closure(*cid)
                            .ok_or_else(|| format!("closure {} out of bounds", cid.0))?;
                        cl.env_fields
                            .get(*idx)
                            .map(|f| f.ty)
                            .ok_or_else(|| format!("closure capture .{idx} out of bounds"))?
                    }
                    MirTy::Range(inner) => match idx {
                        0 | 1 => *inner,
                        _ => *declared,
                    },
                    _ => {
                        return Err(format!(
                            "cannot project field .{idx} on `{}`",
                            types.format(cur)
                        ));
                    }
                };
                if expected != *declared {
                    return Err(format!(
                        "field .{idx} type mismatch: expected `{}`, annotated `{}`",
                        types.format(expected),
                        types.format(*declared)
                    ));
                }
                cur = expected;
            }
            Projection::Index(idx_local) => {
                let Some(idx_decl) = f.locals.get(idx_local.0 as usize) else {
                    return Err(format!("index local _{} out of bounds", idx_local.0));
                };
                if types.try_get(idx_decl.ty) != Some(&MirTy::Usize) {
                    return Err(format!(
                        "index local _{} must have type `Usize`, found `{}`",
                        idx_local.0,
                        types.format(idx_decl.ty)
                    ));
                }
                match form {
                    MirTy::Array(elem, _)
                    | MirTy::Slice(elem)
                    | MirTy::MutSlice(elem)
                    | MirTy::Vec(elem) => cur = *elem,
                    _ => return Err(format!("cannot index `{}`", types.format(cur))),
                }
            }
            Projection::VariantField {
                variant,
                field,
                ty: declared,
            } => {
                let MirTy::Adt(adt_id) = form else {
                    return Err(format!(
                        "cannot project variant field on non-enum `{}`",
                        types.format(cur)
                    ));
                };
                let adt = types
                    .try_adt(*adt_id)
                    .ok_or_else(|| format!("adt {} out of bounds", adt_id.0))?;
                if adt.kind != AdtKind::Enum {
                    return Err(format!(
                        "cannot project variant field on struct `{}`",
                        adt.display_name
                    ));
                }
                let v = adt.variants.get(*variant).ok_or_else(|| {
                    format!("variant {variant} out of bounds on `{}`", adt.display_name)
                })?;
                let expected = v.fields.get(*field).copied().ok_or_else(|| {
                    format!(
                        "variant field {field} out of bounds on `{}::{}`",
                        adt.display_name, v.name
                    )
                })?;
                if expected != *declared {
                    return Err(format!(
                        "variant field type mismatch: expected `{}`, annotated `{}`",
                        types.format(expected),
                        types.format(*declared)
                    ));
                }
                cur = expected;
            }
        }
    }
    Ok(cur)
}

/// Computes the type of an [`Operand`].
pub fn operand_ty(types: &MirTypeArena, f: &MirFn, op: &Operand) -> Result<MirTyId, String> {
    match op {
        Operand::Copy(p) | Operand::Move(p) => place_ty(types, f, p),
        Operand::Constant(c) => {
            if types.try_get(c.ty).is_none() {
                Err(format!("constant type id {} out of bounds", c.ty.0))
            } else {
                Ok(c.ty)
            }
        }
    }
}

/// Checks whether a place is writable (not rooted in an immutable local or
/// dereferencing through a shared `Ref`/`Slice`/`RawPtr { mutable: false }`).
fn check_place_mutable(types: &MirTypeArena, f: &MirFn, place: &Place) -> Result<(), String> {
    let decl = &f.locals[place.local.0 as usize];
    let mut cur = decl.ty;
    let mut writable = decl.mutable || decl.ownership.is_temp;
    for proj in &place.projections {
        let Some(form) = types.try_get(cur) else {
            break;
        };
        match proj {
            Projection::Deref => match form {
                MirTy::Ref(inner) | MirTy::Shared(inner) => {
                    writable = false;
                    cur = *inner;
                }
                MirTy::MutRef(inner) | MirTy::LockGuard(inner) => {
                    writable = true;
                    cur = *inner;
                }
                MirTy::Box(inner) => {
                    cur = *inner;
                }
                MirTy::RawPtr { mutable, inner } => {
                    writable = *mutable;
                    cur = *inner;
                }
                _ => break,
            },
            Projection::Index(_) => match form {
                MirTy::Slice(elem) => {
                    writable = false;
                    cur = *elem;
                }
                MirTy::MutSlice(elem) => {
                    writable = true;
                    cur = *elem;
                }
                MirTy::Array(elem, _) | MirTy::Vec(elem) => {
                    cur = *elem;
                }
                _ => break,
            },
            Projection::Field(_, t) | Projection::VariantField { ty: t, .. } => {
                cur = *t;
            }
        }
    }
    if writable {
        Ok(())
    } else {
        Err(format!(
            "place rooted at `_{}` is not mutable",
            place.local.0
        ))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum StorageState {
    Dead,
    Live,
    MaybeLive,
}

impl StorageState {
    fn join(self, other: Self) -> Self {
        if self == other { self } else { Self::MaybeLive }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum InitState {
    Uninit,
    Init,
    Moved,
    MaybeInit,
}

impl InitState {
    fn join(self, other: Self) -> Self {
        match (self, other) {
            (a, b) if a == b => a,
            (Self::Uninit, Self::Moved) | (Self::Moved, Self::Uninit) => Self::Uninit,
            _ => Self::MaybeInit,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RefOrigin {
    None,
    Local(LocalId),
    ParamOrExternal,
    Mixed,
}

impl RefOrigin {
    fn join(self, other: Self) -> Self {
        match (self, other) {
            (a, b) if a == b => a,
            (Self::Local(l), _) | (_, Self::Local(l)) => Self::Local(l),
            _ => Self::Mixed,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct FlowState {
    storage: Vec<StorageState>,
    init: Vec<InitState>,
    origin: Vec<RefOrigin>,
    discriminant_sources: Vec<Option<Place>>,
    consumed_paths: BTreeSet<Place>,
    /// A non-local initialized place explicitly dropped by the immediately
    /// preceding statement and eligible for one supported P1.2 replacement.
    pending_reassignment_drops: BTreeSet<Place>,
    active_variants: BTreeMap<Place, usize>,
}

impl FlowState {
    fn join(&mut self, other: &Self) -> bool {
        let mut changed = false;
        for i in 0..self.storage.len() {
            let ns = self.storage[i].join(other.storage[i]);
            let ni = self.init[i].join(other.init[i]);
            let no = self.origin[i].join(other.origin[i]);
            let nd = if self.discriminant_sources[i] == other.discriminant_sources[i] {
                self.discriminant_sources[i].clone()
            } else {
                None
            };
            if ns != self.storage[i]
                || ni != self.init[i]
                || no != self.origin[i]
                || nd != self.discriminant_sources[i]
            {
                self.storage[i] = ns;
                self.init[i] = ni;
                self.origin[i] = no;
                self.discriminant_sources[i] = nd;
                changed = true;
            }
        }
        let consumed_before = self.consumed_paths.len();
        self.consumed_paths
            .extend(other.consumed_paths.iter().cloned());
        changed |= self.consumed_paths.len() != consumed_before;

        let pending_before = self.pending_reassignment_drops.clone();
        self.pending_reassignment_drops
            .retain(|place| other.pending_reassignment_drops.contains(place));
        changed |= self.pending_reassignment_drops != pending_before;

        let active_before = self.active_variants.len();
        self.active_variants
            .retain(|place, variant| other.active_variants.get(place) == Some(variant));
        changed |= self.active_variants.len() != active_before;
        changed
    }
}

fn place_has_dynamic_or_deref(place: &Place) -> bool {
    place
        .projections
        .iter()
        .any(|proj| matches!(proj, Projection::Deref | Projection::Index(_)))
}

/// The environment `Deref` is structural for capture-rooted places: it names
/// the hidden environment object, not a memory indirection. Every other
/// dereference, and every dynamic index, remains conservative.
fn place_has_non_structural_dynamic_or_deref(place: &Place) -> bool {
    place
        .projections
        .iter()
        .enumerate()
        .any(|(index, projection)| match projection {
            Projection::Index(_) => true,
            Projection::Deref => !(index == 0 && is_capture_root_shape(place)),
            _ => false,
        })
}

fn place_is_prefix(prefix: &Place, place: &Place) -> bool {
    prefix.local == place.local
        && prefix.projections.len() <= place.projections.len()
        && prefix
            .projections
            .iter()
            .zip(&place.projections)
            .all(|(left, right)| left == right)
}

/// Whether two places may overlap under the path precision supported by P0.1.
/// Dynamic indices and dereferences are deliberately conservative: if either
/// path contains one, every path rooted at the same local may overlap.
/// Syntactic shape of a place rooted at the hidden closure environment
/// parameter: `Deref` of the `Ref`/`MutRef` env parameter followed by `Field`
/// for the captured slot. Projections are compared structurally from the
/// capture index onward — the env `Deref` is structural, not a memory
/// operation — which is what makes the overlap rules below well-defined
/// before capture support is decided.
fn is_capture_root_shape(place: &Place) -> bool {
    matches!(place.projections.first(), Some(Projection::Deref))
        && matches!(place.projections.get(1), Some(Projection::Field(..)))
}

/// The complete-capture path `Deref Field i` for the environment local.
fn is_complete_capture_place(place: &Place) -> bool {
    is_capture_root_shape(place) && place.projections.len() == 2
}

/// Type of the captured slot `place.projections[1]` when `place` is rooted
/// at the closure environment parameter of `f`.
fn closure_capture_field_ty(types: &MirTypeArena, f: &MirFn, place: &Place) -> Option<MirTyId> {
    if !is_closure_capture_place(types, f, place) {
        return None;
    }
    let Projection::Field(index, _) = place.projections.get(1)? else {
        return None;
    };
    let env_local = f.locals.get(place.local.0 as usize)?;
    let closure_ty = match types.try_get(env_local.ty) {
        Some(MirTy::Ref(inner) | MirTy::MutRef(inner)) => *inner,
        _ => return None,
    };
    let MirTy::Closure(closure_id) = types.try_get(closure_ty)? else {
        return None;
    };
    types
        .try_closure(*closure_id)
        .and_then(|closure| closure.env_fields.get(*index))
        .map(|field| field.ty)
}

/// ADR-0049 Decision 3: a capture-rooted place whose projections after
/// `Deref Field capture` are all static struct/tuple `Field`s, and whose
/// strict containers (the captured type through the parent of the final
/// field) lack user-defined `Drop`, is the capture analogue of a supported
/// P1.1 static-field move. Complete capture moves are not moves in this
/// sense — they keep the 10.5d complete-move handling.
fn capture_static_move_is_supported(types: &MirTypeArena, f: &MirFn, place: &Place) -> bool {
    if !is_capture_root_shape(place) || place.projections.len() < 3 {
        return false;
    }
    let Some(capture_ty) = closure_capture_field_ty(types, f, place) else {
        return false;
    };
    static_field_path_ok(types, capture_ty, &place.projections[2..])
}

/// Either a P1.1 local static-field path or a capture-rooted static path.
fn moved_path_is_supported(types: &MirTypeArena, f: &MirFn, moved: &Place) -> bool {
    static_field_move_is_supported(types, f, moved)
        || capture_static_move_is_supported(types, f, moved)
}

/// A write to the complete capture path redefines every moved subtree under
/// that capture — the capture analogue of a whole-local overwrite.
fn capture_root_overwrite_covers(place: &Place, moved: &Place) -> bool {
    is_complete_capture_place(place)
        && is_capture_root_shape(moved)
        && place.projections[1] == moved.projections[1]
}

fn places_may_overlap(left: &Place, right: &Place) -> bool {
    if left.local != right.local {
        return false;
    }
    if is_capture_root_shape(left) && is_capture_root_shape(right) {
        // The `Deref` at projection 0 is structural for closure
        // environments, not a memory operation: overlap is decided from the
        // capture index onward. Any non-`Field` projection in either path
        // is not proven disjoint — conservative overlap.
        for (left_proj, right_proj) in left.projections[1..].iter().zip(&right.projections[1..]) {
            if left_proj == right_proj {
                continue;
            }
            return match (left_proj, right_proj) {
                (Projection::Field(left_index, _), Projection::Field(right_index, _)) => {
                    left_index == right_index
                }
                _ => true,
            };
        }
        return true; // one path is a prefix of the other
    }
    if place_has_dynamic_or_deref(left) || place_has_dynamic_or_deref(right) {
        return true;
    }
    for (a, b) in left.projections.iter().zip(&right.projections) {
        if a == b {
            continue;
        }
        return match (a, b) {
            (Projection::Field(ai, _), Projection::Field(bi, _)) => ai == bi,
            (
                Projection::VariantField {
                    variant: av,
                    field: af,
                    ..
                },
                Projection::VariantField {
                    variant: bv,
                    field: bf,
                    ..
                },
            ) => av == bv && af == bf,
            // Different projection kinds are not proven disjoint here.
            _ => true,
        };
    }
    true // one path is a prefix of the other
}

fn clear_local_path_facts(state: &mut FlowState, local: LocalId) {
    state.consumed_paths.retain(|place| place.local != local);
    state
        .pending_reassignment_drops
        .retain(|place| place.local != local);
    state
        .active_variants
        .retain(|place, _| place.local != local);
    if let Some(source) = state.discriminant_sources.get_mut(local.0 as usize) {
        *source = None;
    }
}

fn clear_variant_facts_at_or_below(state: &mut FlowState, place: &Place) {
    state
        .active_variants
        .retain(|known, _| !place_is_prefix(place, known));
}

fn refine_switch_edge(
    types: &MirTypeArena,
    f: &MirFn,
    term: &Terminator,
    succ: BlockId,
    state: &mut FlowState,
) {
    let TerminatorKind::SwitchInt {
        discr,
        targets,
        otherwise,
    } = &term.kind
    else {
        return;
    };
    let (Operand::Copy(discr_place) | Operand::Move(discr_place)) = discr else {
        return;
    };
    if !discr_place.is_local() {
        return;
    }
    let Some(source) = state
        .discriminant_sources
        .get(discr_place.local.0 as usize)
        .and_then(Clone::clone)
    else {
        return;
    };

    // A fresh discriminant switch refines the source enum but invalidates any
    // stale facts for nested enum payloads from an earlier tag check.
    state
        .active_variants
        .retain(|known, _| known.local != source.local || !place_is_prefix(&source, known));
    if succ == *otherwise {
        return;
    }
    let values: Vec<u128> = targets
        .iter()
        .filter_map(|(value, target)| (*target == succ).then_some(*value))
        .collect();
    if values.len() != 1 {
        return;
    }
    if let Ok(variant) = usize::try_from(values[0])
        && let Ok(source_ty) = place_ty(types, f, &source)
        && let Some(MirTy::Adt(adt_id)) = types.try_get(source_ty)
        && types
            .try_adt(*adt_id)
            .is_some_and(|adt| adt.kind == AdtKind::Enum && variant < adt.variants.len())
    {
        state.active_variants.insert(source, variant);
    }
}

/// Kinds of place access checked against `consumed_paths` (ADR-0048,
/// Decision 2). `Read` is the pre-existing rule, unchanged. `RemainderDrop`
/// is a compiler-generated drop that destroys only the still-owned leaves it
/// covers. `Write` is the assignment target rule, split from reads: a write
/// that *covers* a consumed static path reinitializes it; anything overlapping
/// without covering stays rejected.
#[derive(Clone, Copy, PartialEq, Eq)]
enum AccessKind {
    Read,
    RemainderDrop,
    Write,
}

fn check_place_path_access(
    types: &MirTypeArena,
    f: &MirFn,
    place: &Place,
    span: Span,
    state: &FlowState,
    diags: Option<&mut Diagnostics>,
) -> bool {
    check_place_path_access_impl(types, f, place, span, state, diags, AccessKind::Read)
}

/// A compiler-generated remainder drop is the one operation allowed to
/// cover moved static field descendants: it destroys only the still-owned
/// leaves under the dropped path (per-leaf bits make the moved leaves
/// no-ops). P0.1 enum paths keep their existing, match-specific proof and
/// behavior.
fn check_remainder_drop_access(
    types: &MirTypeArena,
    f: &MirFn,
    place: &Place,
    span: Span,
    state: &FlowState,
    diags: Option<&mut Diagnostics>,
) -> bool {
    check_place_path_access_impl(
        types,
        f,
        place,
        span,
        state,
        diags,
        AccessKind::RemainderDrop,
    )
}

/// The assignment-target rule (ADR-0048, Decision 2): a write whose place
/// covers a consumed static path reinitializes it; the caller removes the
/// covered paths from `consumed_paths`. Partial overlaps stay rejected.
fn check_write_place_access(
    types: &MirTypeArena,
    f: &MirFn,
    place: &Place,
    span: Span,
    state: &FlowState,
    diags: Option<&mut Diagnostics>,
) -> bool {
    check_place_path_access_impl(types, f, place, span, state, diags, AccessKind::Write)
}

/// Whether `place` covers `moved` strongly enough to permit the access for
/// `kind`, mirroring the static-path shape rule of ADR-0037/ADR-0048. Only
/// static `Field` paths whose strict aggregate containers have no user-defined
/// `Drop` are ever covered; dynamic indices, dereferences and `VariantField`
/// projections are never covered.
fn covered_for_access(
    types: &MirTypeArena,
    f: &MirFn,
    moved: &Place,
    place: &Place,
    kind: AccessKind,
) -> bool {
    if !place_is_prefix(place, moved) {
        return false;
    }
    if !moved_path_is_supported(types, f, moved) {
        return false;
    }
    match kind {
        AccessKind::Read => false,
        // Prefix including identical paths: the still-owned leaves under the
        // dropped path are destroyed leaf-wise; the moved leaves are skipped
        // by the per-leaf ownership bits.
        AccessKind::RemainderDrop => true,
        // Full overwrite / redefinition: identical place, or a whole-local
        // root overwrite, or a complete-capture overwrite. A projected
        // strict prefix (e.g. `h.a = …` when only `h.a.x` was moved) does not
        // cover; it is rejected as partial overlap.
        AccessKind::Write => {
            place.is_local()
                || place.projections.len() == moved.projections.len()
                || capture_root_overwrite_covers(place, moved)
        }
    }
}

fn check_place_path_access_impl(
    types: &MirTypeArena,
    f: &MirFn,
    place: &Place,
    span: Span,
    state: &FlowState,
    mut diags: Option<&mut Diagnostics>,
    kind: AccessKind,
) -> bool {
    let mut valid = true;
    let mut prefix = Place::local(place.local);
    for projection in &place.projections {
        if let Projection::VariantField { variant, .. } = projection
            && state.active_variants.get(&prefix) != Some(variant)
        {
            if let Some(d) = diags.as_mut() {
                d.push(Diagnostic::error(
                    E_MIR_OWNERSHIP,
                    Stage::Mir,
                    span,
                    format!(
                        "variant field projection on local _{} is not dominated by a matching discriminant branch",
                        place.local.0
                    ),
                ));
            }
            valid = false;
        }
        prefix.projections.push(projection.clone());
    }

    if let Some(moved) = state.consumed_paths.iter().find(|moved| {
        places_may_overlap(moved, place) && !covered_for_access(types, f, moved, place, kind)
    }) {
        if let Some(d) = diags.as_mut() {
            if place_has_non_structural_dynamic_or_deref(moved)
                || place_has_non_structural_dynamic_or_deref(place)
            {
                d.push(Diagnostic::error(
                    E_MIR_UNSUPPORTED,
                    Stage::Mir,
                    span,
                    format!(
                        "cannot prove that access to `{}` is disjoint from moved path `{}`",
                        format_place_for_diag(place),
                        format_place_for_diag(moved)
                    ),
                ));
            } else {
                d.push(Diagnostic::error(
                    E_MIR_OWNERSHIP,
                    Stage::Mir,
                    span,
                    format!(
                        "use or drop of `{}` overlaps previously moved path `{}`",
                        format_place_for_diag(place),
                        format_place_for_diag(moved)
                    ),
                ));
            }
        }
        valid = false;
    }
    valid
}

fn format_place_for_diag(place: &Place) -> String {
    let mut out = format!("_{}", place.local.0);
    for projection in &place.projections {
        match projection {
            Projection::Deref => out.push_str(".*"),
            Projection::Field(index, _) => out.push_str(&format!(".{index}")),
            Projection::Index(local) => out.push_str(&format!("[_{0}]", local.0)),
            Projection::VariantField { variant, field, .. } => {
                out.push_str(&format!("::variant{variant}.{field}"))
            }
        }
    }
    out
}

fn place_has_variant_field(place: &Place) -> bool {
    place
        .projections
        .iter()
        .any(|projection| matches!(projection, Projection::VariantField { .. }))
}

fn is_static_field_path(place: &Place) -> bool {
    !place.projections.is_empty()
        && place
            .projections
            .iter()
            .all(|projection| matches!(projection, Projection::Field(..)))
}

/// The shared static struct/tuple walk: every projection must be a static
/// `Field` whose declared type matches, and every strict container must be an
/// `Adt` struct without user-defined `Drop` or a tuple. The final field
/// value itself may have any drop-bearing type.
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

/// P1.1 permits moves through static struct/tuple fields only. Every strict
/// container is checked here so a user-defined Drop type is never partially
/// moved; the final field value itself may have any drop-bearing type.
fn static_field_move_is_supported(types: &MirTypeArena, f: &MirFn, place: &Place) -> bool {
    if !is_static_field_path(place) {
        return false;
    }
    let Some(root) = f.locals.get(place.local.0 as usize) else {
        return false;
    };
    static_field_path_ok(types, root.ty, &place.projections)
}

/// P1.2 accepts whole safe MutRef pointees and static field paths through
/// plain struct/tuple containers. A final field value may itself need drop;
/// strict aggregate containers may not have user-defined Drop.
fn p1_2_reassignment_place_is_supported(types: &MirTypeArena, f: &MirFn, place: &Place) -> bool {
    if place.projections.is_empty() {
        return false;
    }
    if is_closure_capture_place(types, f, place) {
        // ADR-0049 Decision 4: a write `(*env).capture.… = v` is the capture
        // analogue of the P1.2 static-field reassignment. The env `Deref` is
        // structural; the capture `Field` is the walk root, and the remainder
        // of the path is the ordinary static struct/tuple walk from the
        // captured type. A whole-capture reassignment is the analogue of a
        // `MutRef` pointee reassignment.
        let Some(capture_ty) = closure_capture_field_ty(types, f, place) else {
            return false;
        };
        if place.projections.len() == 2 {
            return place_ty(types, f, place).ok() == Some(capture_ty);
        }
        return static_field_path_ok(types, capture_ty, &place.projections[2..])
            && place_ty(types, f, place).is_ok();
    }
    let Some(root) = f.locals.get(place.local.0 as usize) else {
        return false;
    };
    let mut current = root.ty;
    let mut field_start = 0;
    if matches!(place.projections.first(), Some(Projection::Deref)) {
        let Some(MirTy::MutRef(inner)) = types.try_get(current) else {
            return false;
        };
        current = *inner;
        field_start = 1;
        if place.projections.len() == field_start {
            return place_ty(types, f, place).ok() == Some(current);
        }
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
    place_ty(types, f, place).ok() == Some(current)
}

/// Closure environments have their own P0.3 complete-capture ownership bits
/// and retained codegen E0920 for unsupported shapes (Index/Deref/
/// VariantField/user-Drop or borrowed roots). Supported static-field
/// sub-moves are not excluded anymore — they flow through the ordinary P1.1
/// moved-path state machine (ADR-0049, Decision 3).
fn is_closure_capture_place(types: &MirTypeArena, f: &MirFn, place: &Place) -> bool {
    if f.locals.get(1).map(|local| local.id) != Some(place.local)
        || !matches!(place.projections.first(), Some(Projection::Deref))
        || !matches!(place.projections.get(1), Some(Projection::Field(..)))
    {
        return false;
    }
    let Some(env_local) = f.locals.get(place.local.0 as usize) else {
        return false;
    };
    let closure_ty = match types.try_get(env_local.ty) {
        Some(MirTy::Ref(inner) | MirTy::MutRef(inner)) => *inner,
        _ => return false,
    };
    let Some(MirTy::Closure(closure_id)) = types.try_get(closure_ty) else {
        return false;
    };
    types
        .try_closure(*closure_id)
        .is_some_and(|closure| closure.call_fn == f.id)
}

fn projected_move_is_supported(place: &Place) -> bool {
    place_has_variant_field(place)
        && place.projections.iter().all(|projection| {
            matches!(
                projection,
                Projection::Field(..) | Projection::VariantField { .. }
            )
        })
}

fn place_moves_out_of_reference(types: &MirTypeArena, f: &MirFn, place: &Place) -> bool {
    for index in 0..place.projections.len() {
        if !matches!(place.projections[index], Projection::Deref) {
            continue;
        }
        let prefix = Place {
            local: place.local,
            projections: place.projections[..index].to_vec(),
        };
        if let Ok(ty) = place_ty(types, f, &prefix)
            && matches!(types.try_get(ty), Some(MirTy::Ref(_) | MirTy::MutRef(_)))
        {
            return true;
        }
    }
    false
}

fn verify_fn(program: &MirProgram, f: &MirFn, diags: &mut Diagnostics) {
    let types = &program.types;
    let fn_label = &f.source_name;

    if f.locals.is_empty() {
        diags.push(Diagnostic::error(
            E_MIR_UNDEF,
            Stage::Mir,
            f.span,
            format!("MIR function `{fn_label}` has no return place _0"),
        ));
        return;
    }
    if 1 + f.arg_count > f.locals.len() {
        diags.push(Diagnostic::error(
            E_MIR_UNDEF,
            Stage::Mir,
            f.span,
            format!(
                "MIR function `{fn_label}` arg_count ({}) exceeds local count ({})",
                f.arg_count,
                f.locals.len()
            ),
        ));
        return;
    }

    // Check every local's type is valid and sized.
    let mut bad_local_type = false;
    for (idx, l) in f.locals.iter().enumerate() {
        if l.id.0 as usize != idx {
            diags.push(Diagnostic::error(
                E_MIR_UNDEF,
                Stage::Mir,
                l.span,
                format!(
                    "local slot index mismatch: expected _{idx}, found _{}",
                    l.id.0
                ),
            ));
        }
        match types.try_get(l.ty) {
            None => {
                diags.push(Diagnostic::error(
                    E_MIR_UNDEF,
                    Stage::Mir,
                    l.span,
                    format!("local _{idx} references out-of-bounds type {}", l.ty.0),
                ));
                bad_local_type = true;
            }
            Some(MirTy::Error) => {
                diags.push(Diagnostic::error(
                    E_MIR_UNSUPPORTED,
                    Stage::Mir,
                    l.span,
                    format!("local _{idx} has error type in `{fn_label}`"),
                ));
                bad_local_type = true;
            }
            Some(MirTy::UnsizedSlice(_)) => {
                diags.push(Diagnostic::error(
                    E_MIR_UNSUPPORTED,
                    Stage::Mir,
                    l.span,
                    format!("local _{idx} has unsized slice type by value in `{fn_label}`"),
                ));
                bad_local_type = true;
            }
            _ => {}
        }
    }

    if f.blocks.is_empty() {
        diags.push(Diagnostic::error(
            E_MIR_CFG,
            Stage::Mir,
            f.span,
            format!("MIR function `{fn_label}` has no basic blocks"),
        ));
        return;
    }

    // 1. Structural CFG & terminator checks across all blocks.
    let nblocks = f.blocks.len();
    let mut cfg_ok = true;
    for (bidx, bb) in f.blocks.iter().enumerate() {
        let Some(term) = &bb.terminator else {
            diags.push(Diagnostic::error(
                E_MIR_CFG,
                Stage::Mir,
                f.span,
                format!("function `{fn_label}` bb{bidx} has no terminator"),
            ));
            cfg_ok = false;
            continue;
        };
        for succ in term.kind.successors() {
            if (succ.0 as usize) >= nblocks {
                diags.push(Diagnostic::error(
                    E_MIR_CFG,
                    Stage::Mir,
                    term.span,
                    format!(
                        "function `{fn_label}` bb{bidx} targets out-of-bounds bb{}",
                        succ.0
                    ),
                ));
                cfg_ok = false;
            }
        }
        if let TerminatorKind::SwitchInt { targets, .. } = &term.kind {
            let mut seen = BTreeSet::new();
            for (val, _) in targets {
                if !seen.insert(*val) {
                    diags.push(Diagnostic::error(
                        E_MIR_CFG,
                        Stage::Mir,
                        term.span,
                        format!(
                            "function `{fn_label}` bb{bidx} has duplicate switchInt target {val}"
                        ),
                    ));
                    cfg_ok = false;
                }
            }
        }
        if matches!(term.kind, TerminatorKind::Suspend { .. }) && !f.is_async {
            diags.push(Diagnostic::error(
                E_MIR_UNSUPPORTED,
                Stage::Mir,
                term.span,
                format!("function `{fn_label}` bb{bidx} contains `suspend` in non-async function"),
            ));
        }
    }

    if bad_local_type || !cfg_ok {
        return;
    }

    // 2. Type checks on every statement and terminator.
    for bb in &f.blocks {
        for stmt in &bb.statements {
            check_stmt_types(program, f, stmt, diags);
        }
        if let Some(term) = &bb.terminator {
            check_term_types(program, f, term, diags);
        }
    }

    // 3. Forward fixed-point dataflow for storage, initialization, moves, and ref escape.
    let nlocals = f.locals.len();
    // Locals that never appear in a `StorageLive` start live (supporting both
    // explicit-lifetime and flat-lifetime synthetic MIR in unit tests).
    let mut has_storage_live = vec![false; nlocals];
    for bb in &f.blocks {
        for stmt in &bb.statements {
            if let StatementKind::StorageLive(l) = stmt.kind
                && (l.0 as usize) < nlocals
            {
                has_storage_live[l.0 as usize] = true;
            }
        }
    }
    let mut entry_state = FlowState {
        storage: vec![StorageState::Live; nlocals],
        init: vec![InitState::Uninit; nlocals],
        origin: vec![RefOrigin::None; nlocals],
        discriminant_sources: vec![None; nlocals],
        consumed_paths: BTreeSet::new(),
        pending_reassignment_drops: BTreeSet::new(),
        active_variants: BTreeMap::new(),
    };
    if types.is_unit(f.locals[0].ty) || types.is_never(f.locals[0].ty) {
        entry_state.init[0] = InitState::Init;
    }
    for i in 1..=f.arg_count {
        entry_state.init[i] = InitState::Init;
        if types.is_ref(f.locals[i].ty) {
            entry_state.origin[i] = RefOrigin::ParamOrExternal;
        }
    }
    for (i, live) in has_storage_live
        .iter()
        .enumerate()
        .take(nlocals)
        .skip(1 + f.arg_count)
    {
        if *live {
            entry_state.storage[i] = StorageState::Dead;
        }
    }

    let mut in_states: Vec<Option<FlowState>> = vec![None; nblocks];
    in_states[0] = Some(entry_state);
    let mut worklist = VecDeque::new();
    let mut in_queue = vec![false; nblocks];
    worklist.push_back(0usize);
    in_queue[0] = true;

    while let Some(bidx) = worklist.pop_front() {
        in_queue[bidx] = false;
        let mut state = in_states[bidx].clone().expect("queued block has state");
        let bb = &f.blocks[bidx];
        for stmt in &bb.statements {
            step_stmt(types, f, stmt, &mut state, None);
        }
        if let Some(term) = &bb.terminator {
            step_term(types, f, term, &mut state, None);
            for succ in reachable_successors(&term.kind) {
                let mut edge_state = state.clone();
                refine_switch_edge(types, f, term, succ, &mut edge_state);
                let s = succ.0 as usize;
                let changed = match &mut in_states[s] {
                    None => {
                        in_states[s] = Some(edge_state.clone());
                        true
                    }
                    Some(prev) => prev.join(&edge_state),
                };
                if changed && !in_queue[s] {
                    in_queue[s] = true;
                    worklist.push_back(s);
                }
            }
        }
    }

    // 4. Emit diagnostics on the converged state for every reachable block.
    for (bidx, bb) in f.blocks.iter().enumerate() {
        let Some(mut state) = in_states[bidx].clone() else {
            continue;
        };
        for stmt in &bb.statements {
            step_stmt(types, f, stmt, &mut state, Some(diags));
        }
        if let Some(term) = &bb.terminator {
            step_term(types, f, term, &mut state, Some(diags));
        }
    }
}

fn reachable_successors(kind: &TerminatorKind) -> Vec<BlockId> {
    if let TerminatorKind::SwitchInt {
        discr: Operand::Constant(c),
        targets,
        otherwise,
    } = kind
    {
        let key = match c.value {
            MirConstVal::Bool(b) => Some(if b { 1u128 } else { 0u128 }),
            MirConstVal::Int(i) if i >= 0 => Some(i as u128),
            MirConstVal::Uint(u) => Some(u),
            MirConstVal::Char(ch) => Some(ch as u128),
            _ => None,
        };
        if let Some(k) = key {
            if let Some((_, tgt)) = targets.iter().find(|(v, _)| *v == k) {
                return vec![*tgt];
            }
            return vec![*otherwise];
        }
    }
    kind.successors()
}

fn check_stmt_types(program: &MirProgram, f: &MirFn, stmt: &Statement, diags: &mut Diagnostics) {
    let types = &program.types;
    match &stmt.kind {
        StatementKind::StorageLive(l) | StatementKind::StorageDead(l) => {
            if (l.0 as usize) >= f.locals.len() {
                diags.push(Diagnostic::error(
                    E_MIR_UNDEF,
                    Stage::Mir,
                    stmt.span,
                    format!("storage marker references out-of-bounds local _{}", l.0),
                ));
            }
        }
        StatementKind::Drop(place) => {
            if let Err(e) = place_ty(types, f, place) {
                diags.push(Diagnostic::error(E_MIR_UNDEF, Stage::Mir, stmt.span, e));
            }
        }
        StatementKind::Nop => {}
        StatementKind::Assign(place, rv) => {
            let lhs_ty = match place_ty(types, f, place) {
                Ok(t) => t,
                Err(e) => {
                    diags.push(Diagnostic::error(E_MIR_TYPE, Stage::Mir, stmt.span, e));
                    return;
                }
            };
            let Some(rhs_ty) = check_rvalue_type(program, f, rv, stmt.span, diags) else {
                return;
            };
            if !assignable(types, lhs_ty, rhs_ty) && !types.is_never(rhs_ty) {
                diags.push(Diagnostic::error(
                    E_MIR_TYPE,
                    Stage::Mir,
                    stmt.span,
                    format!(
                        "assignment type mismatch: place has `{}`, rvalue has `{}`",
                        types.format(lhs_ty),
                        types.format(rhs_ty)
                    ),
                ));
            }
        }
    }
}

fn check_rvalue_type(
    program: &MirProgram,
    f: &MirFn,
    rv: &Rvalue,
    span: Span,
    diags: &mut Diagnostics,
) -> Option<MirTyId> {
    let types = &program.types;
    match rv {
        Rvalue::Use(op) => match operand_ty(types, f, op) {
            Ok(t) => Some(t),
            Err(e) => {
                diags.push(Diagnostic::error(E_MIR_UNDEF, Stage::Mir, span, e));
                None
            }
        },
        Rvalue::Ref { mutable, place } => {
            let inner = match place_ty(types, f, place) {
                Ok(t) => t,
                Err(e) => {
                    diags.push(Diagnostic::error(E_MIR_UNDEF, Stage::Mir, span, e));
                    return None;
                }
            };
            let target = if *mutable {
                MirTy::MutRef(inner)
            } else {
                MirTy::Ref(inner)
            };
            types
                .all_types()
                .iter()
                .position(|t| *t == target)
                .map(|i| MirTyId(i as u32))
                .or_else(|| {
                    diags.push(Diagnostic::error(
                        E_MIR_TYPE,
                        Stage::Mir,
                        span,
                        format!("uninterned reference type for `{}`", types.format(inner)),
                    ));
                    None
                })
        }
        Rvalue::AddressOf { mutable, place } => {
            let inner = match place_ty(types, f, place) {
                Ok(t) => t,
                Err(e) => {
                    diags.push(Diagnostic::error(E_MIR_UNDEF, Stage::Mir, span, e));
                    return None;
                }
            };
            let target = MirTy::RawPtr {
                mutable: *mutable,
                inner,
            };
            types
                .all_types()
                .iter()
                .position(|t| *t == target)
                .map(|i| MirTyId(i as u32))
                .or_else(|| {
                    diags.push(Diagnostic::error(
                        E_MIR_TYPE,
                        Stage::Mir,
                        span,
                        "uninterned raw pointer type",
                    ));
                    None
                })
        }
        Rvalue::UnaryOp(op, x) => {
            let xt = match operand_ty(types, f, x) {
                Ok(t) => t,
                Err(e) => {
                    diags.push(Diagnostic::error(E_MIR_UNDEF, Stage::Mir, span, e));
                    return None;
                }
            };
            let ok = match op {
                MirUnaryOp::Not => types.try_get(xt) == Some(&MirTy::Bool),
                MirUnaryOp::Neg => types.is_signed_int(xt) || types.is_float(xt),
                MirUnaryOp::BitNot => types.is_int(xt),
            };
            if !ok {
                diags.push(Diagnostic::error(
                    E_MIR_TYPE,
                    Stage::Mir,
                    span,
                    format!(
                        "unary op `{op:?}` cannot be applied to `{}`",
                        types.format(xt)
                    ),
                ));
                return None;
            }
            Some(xt)
        }
        Rvalue::BinaryOp(op, l, r) => {
            let lt = match operand_ty(types, f, l) {
                Ok(t) => t,
                Err(e) => {
                    diags.push(Diagnostic::error(E_MIR_UNDEF, Stage::Mir, span, e));
                    return None;
                }
            };
            let rt = match operand_ty(types, f, r) {
                Ok(t) => t,
                Err(e) => {
                    diags.push(Diagnostic::error(E_MIR_UNDEF, Stage::Mir, span, e));
                    return None;
                }
            };
            if lt != rt {
                diags.push(Diagnostic::error(
                    E_MIR_TYPE,
                    Stage::Mir,
                    span,
                    format!(
                        "binary op `{op:?}` operand mismatch: `{}` vs `{}`",
                        types.format(lt),
                        types.format(rt)
                    ),
                ));
                return None;
            }
            let ok = match op {
                MirBinaryOp::Add
                | MirBinaryOp::Sub
                | MirBinaryOp::Mul
                | MirBinaryOp::Div
                | MirBinaryOp::Rem => types.is_numeric(lt),
                MirBinaryOp::BitAnd
                | MirBinaryOp::BitOr
                | MirBinaryOp::BitXor
                | MirBinaryOp::Shl
                | MirBinaryOp::Shr => types.is_int(lt),
                MirBinaryOp::Eq | MirBinaryOp::Ne => {
                    types.is_numeric(lt)
                        || matches!(
                            types.try_get(lt),
                            Some(
                                MirTy::Bool
                                    | MirTy::Char
                                    | MirTy::Str
                                    | MirTy::String
                                    | MirTy::RawPtr { .. }
                                    | MirTy::Unit
                            )
                        )
                        || matches!(types.try_get(lt), Some(MirTy::Adt(id)) if types.try_adt(*id).is_some_and(|a| a.kind == AdtKind::Enum && a.variants.iter().all(|v| v.fields.is_empty())))
                }
                MirBinaryOp::Lt | MirBinaryOp::Le | MirBinaryOp::Gt | MirBinaryOp::Ge => {
                    types.is_numeric(lt)
                        || matches!(
                            types.try_get(lt),
                            Some(MirTy::Char | MirTy::Bool | MirTy::Str | MirTy::String)
                        )
                }
            };
            if !ok {
                diags.push(Diagnostic::error(
                    E_MIR_TYPE,
                    Stage::Mir,
                    span,
                    format!("binary op `{op:?}` invalid for `{}`", types.format(lt)),
                ));
                return None;
            }
            if op.is_comparison() {
                find_prim(types, &MirTy::Bool)
            } else {
                Some(lt)
            }
        }
        Rvalue::Cast { kind, operand, ty } => {
            let src = match operand_ty(types, f, operand) {
                Ok(t) => t,
                Err(e) => {
                    diags.push(Diagnostic::error(E_MIR_UNDEF, Stage::Mir, span, e));
                    return None;
                }
            };
            if types.try_get(*ty).is_none() {
                diags.push(Diagnostic::error(
                    E_MIR_UNDEF,
                    Stage::Mir,
                    span,
                    format!("cast target type {} out of bounds", ty.0),
                ));
                return None;
            }
            let ok = match kind {
                CastKind::IntToInt => types.is_int(src) && types.is_int(*ty),
                CastKind::IntToFloat => types.is_int(src) && types.is_float(*ty),
                CastKind::FloatToInt => types.is_float(src) && types.is_int(*ty),
                CastKind::FloatToFloat => types.is_float(src) && types.is_float(*ty),
                CastKind::CharToU32 => {
                    types.try_get(src) == Some(&MirTy::Char) && types.is_int(*ty)
                }
                CastKind::BoolToInt => {
                    types.try_get(src) == Some(&MirTy::Bool) && types.is_int(*ty)
                }
                CastKind::PtrToPtr => matches!(
                    (types.try_get(src), types.try_get(*ty)),
                    (Some(MirTy::RawPtr { .. }), Some(MirTy::RawPtr { .. }))
                ),
                CastKind::RefToRawPtr => matches!(
                    (types.try_get(src), types.try_get(*ty)),
                    (
                        Some(MirTy::Ref(_) | MirTy::MutRef(_)),
                        Some(MirTy::RawPtr { .. })
                    )
                ),
                CastKind::Reborrow => matches!(
                    (types.try_get(src), types.try_get(*ty)),
                    (Some(MirTy::MutRef(a)), Some(MirTy::Ref(b))) if a == b
                ),
                CastKind::ArrayToSlice => matches!(
                    (types.try_get(src), types.try_get(*ty)),
                    (Some(MirTy::Ref(arr) | MirTy::MutRef(arr)), Some(MirTy::Slice(elem)))
                        if matches!(types.try_get(*arr), Some(MirTy::Array(ae, _)) if ae == elem)
                ),
                CastKind::ArrayToMutSlice => matches!(
                    (types.try_get(src), types.try_get(*ty)),
                    (Some(MirTy::MutRef(arr)), Some(MirTy::MutSlice(elem)))
                        if matches!(types.try_get(*arr), Some(MirTy::Array(ae, _)) if ae == elem)
                ),
                CastKind::MutSliceToSlice => matches!(
                    (types.try_get(src), types.try_get(*ty)),
                    (Some(MirTy::MutSlice(a)), Some(MirTy::Slice(b))) if a == b
                ),
                CastKind::FnToPtr => matches!(types.try_get(*ty), Some(MirTy::FnPtr { .. })),
            };
            if !ok {
                diags.push(Diagnostic::error(
                    E_MIR_TYPE,
                    Stage::Mir,
                    span,
                    format!(
                        "invalid cast `{kind:?}` from `{}` to `{}`",
                        types.format(src),
                        types.format(*ty)
                    ),
                ));
                return None;
            }
            Some(*ty)
        }
        Rvalue::Aggregate(kind, ops) => {
            let mut op_tys = Vec::with_capacity(ops.len());
            for op in ops {
                match operand_ty(types, f, op) {
                    Ok(t) => op_tys.push(t),
                    Err(e) => {
                        diags.push(Diagnostic::error(E_MIR_UNDEF, Stage::Mir, span, e));
                        return None;
                    }
                }
            }
            match kind {
                AggregateKind::Tuple => find_ty(types, &MirTy::Tuple(op_tys)),
                AggregateKind::Array(elem) => {
                    for &t in &op_tys {
                        if t != *elem {
                            diags.push(Diagnostic::error(
                                E_MIR_TYPE,
                                Stage::Mir,
                                span,
                                format!(
                                    "array element mismatch: expected `{}`, found `{}`",
                                    types.format(*elem),
                                    types.format(t)
                                ),
                            ));
                            return None;
                        }
                    }
                    find_ty(types, &MirTy::Array(*elem, op_tys.len() as u64))
                }
                AggregateKind::Struct(adt_id) => {
                    let Some(adt) = types.try_adt(*adt_id) else {
                        diags.push(Diagnostic::error(
                            E_MIR_UNDEF,
                            Stage::Mir,
                            span,
                            format!("adt {} out of bounds", adt_id.0),
                        ));
                        return None;
                    };
                    if adt.kind != AdtKind::Struct || adt.fields.len() != op_tys.len() {
                        diags.push(Diagnostic::error(
                            E_MIR_TYPE,
                            Stage::Mir,
                            span,
                            format!(
                                "struct `{}` aggregate arity mismatch: expected {}, got {}",
                                adt.display_name,
                                adt.fields.len(),
                                op_tys.len()
                            ),
                        ));
                        return None;
                    }
                    for (fi, &t) in adt.fields.iter().zip(op_tys.iter()) {
                        if fi.ty != t {
                            diags.push(Diagnostic::error(
                                E_MIR_TYPE,
                                Stage::Mir,
                                span,
                                format!(
                                    "struct `{}` field `{}` mismatch: expected `{}`, found `{}`",
                                    adt.display_name,
                                    fi.name,
                                    types.format(fi.ty),
                                    types.format(t)
                                ),
                            ));
                            return None;
                        }
                    }
                    find_ty(types, &MirTy::Adt(*adt_id))
                }
                AggregateKind::EnumVariant(adt_id, variant) => {
                    let Some(adt) = types.try_adt(*adt_id) else {
                        diags.push(Diagnostic::error(
                            E_MIR_UNDEF,
                            Stage::Mir,
                            span,
                            format!("adt {} out of bounds", adt_id.0),
                        ));
                        return None;
                    };
                    let Some(v) = (adt.kind == AdtKind::Enum)
                        .then(|| adt.variants.get(*variant))
                        .flatten()
                    else {
                        diags.push(Diagnostic::error(
                            E_MIR_TYPE,
                            Stage::Mir,
                            span,
                            format!("invalid enum variant {variant} on `{}`", adt.display_name),
                        ));
                        return None;
                    };
                    if v.fields.len() != op_tys.len() {
                        diags.push(Diagnostic::error(
                            E_MIR_TYPE,
                            Stage::Mir,
                            span,
                            format!(
                                "variant `{}::{}` expects {} args, got {}",
                                adt.display_name,
                                v.name,
                                v.fields.len(),
                                op_tys.len()
                            ),
                        ));
                        return None;
                    }
                    for (&expected, &actual) in v.fields.iter().zip(op_tys.iter()) {
                        if expected != actual {
                            diags.push(Diagnostic::error(
                                E_MIR_TYPE,
                                Stage::Mir,
                                span,
                                format!(
                                    "variant `{}::{}` payload mismatch: expected `{}`, found `{}`",
                                    adt.display_name,
                                    v.name,
                                    types.format(expected),
                                    types.format(actual)
                                ),
                            ));
                            return None;
                        }
                    }
                    find_ty(types, &MirTy::Adt(*adt_id))
                }
                AggregateKind::Closure(cid) => {
                    let Some(cl) = types.try_closure(*cid) else {
                        diags.push(Diagnostic::error(
                            E_MIR_UNDEF,
                            Stage::Mir,
                            span,
                            format!("closure {} out of bounds", cid.0),
                        ));
                        return None;
                    };
                    if cl.env_fields.len() != op_tys.len() {
                        diags.push(Diagnostic::error(
                            E_MIR_TYPE,
                            Stage::Mir,
                            span,
                            "closure capture count mismatch",
                        ));
                        return None;
                    }
                    for (ef, &actual) in cl.env_fields.iter().zip(op_tys.iter()) {
                        if ef.ty != actual {
                            diags.push(Diagnostic::error(
                                E_MIR_TYPE,
                                Stage::Mir,
                                span,
                                format!(
                                    "closure capture mismatch: expected `{}`, found `{}`",
                                    types.format(ef.ty),
                                    types.format(actual)
                                ),
                            ));
                            return None;
                        }
                    }
                    find_ty(types, &MirTy::Closure(*cid))
                }
                AggregateKind::Range(inner) => {
                    if op_tys.len() != 3 || op_tys[0] != *inner || op_tys[1] != *inner {
                        diags.push(Diagnostic::error(
                            E_MIR_TYPE,
                            Stage::Mir,
                            span,
                            "range aggregate expects (T, T, Bool)",
                        ));
                        return None;
                    }
                    find_ty(types, &MirTy::Range(*inner))
                }
            }
        }
        Rvalue::Discriminant(place) => {
            let pt = match place_ty(types, f, place) {
                Ok(t) => t,
                Err(e) => {
                    diags.push(Diagnostic::error(E_MIR_UNDEF, Stage::Mir, span, e));
                    return None;
                }
            };
            let is_enum = matches!(types.try_get(pt), Some(MirTy::Adt(id)) if types.try_adt(*id).is_some_and(|a| a.kind == AdtKind::Enum));
            if !is_enum {
                diags.push(Diagnostic::error(
                    E_MIR_TYPE,
                    Stage::Mir,
                    span,
                    format!("discriminant requires enum, found `{}`", types.format(pt)),
                ));
                return None;
            }
            find_prim(types, &MirTy::U32)
        }
        Rvalue::Len(place) => {
            let pt = match place_ty(types, f, place) {
                Ok(t) => t,
                Err(e) => {
                    diags.push(Diagnostic::error(E_MIR_UNDEF, Stage::Mir, span, e));
                    return None;
                }
            };
            if !matches!(
                types.try_get(pt),
                Some(MirTy::Array(_, _) | MirTy::Slice(_) | MirTy::MutSlice(_) | MirTy::Vec(_))
            ) {
                diags.push(Diagnostic::error(
                    E_MIR_TYPE,
                    Stage::Mir,
                    span,
                    format!("len requires array/slice/Vec, found `{}`", types.format(pt)),
                ));
                return None;
            }
            find_prim(types, &MirTy::Usize)
        }
    }
}

fn check_term_types(program: &MirProgram, f: &MirFn, term: &Terminator, diags: &mut Diagnostics) {
    let types = &program.types;
    match &term.kind {
        TerminatorKind::Goto { .. } | TerminatorKind::Return | TerminatorKind::Unreachable => {}
        TerminatorKind::SwitchInt { discr, .. } => match operand_ty(types, f, discr) {
            Ok(t) if types.is_scalar_switchable(t) => {}
            Ok(t) => diags.push(Diagnostic::error(
                E_MIR_TYPE,
                Stage::Mir,
                term.span,
                format!(
                    "switchInt discriminant must be int/Bool/Char, found `{}`",
                    types.format(t)
                ),
            )),
            Err(e) => diags.push(Diagnostic::error(E_MIR_UNDEF, Stage::Mir, term.span, e)),
        },
        TerminatorKind::Assert { cond, .. } => match operand_ty(types, f, cond) {
            Ok(t) if types.try_get(t) == Some(&MirTy::Bool) => {}
            Ok(t) => diags.push(Diagnostic::error(
                E_MIR_TYPE,
                Stage::Mir,
                term.span,
                format!(
                    "assert condition must be `Bool`, found `{}`",
                    types.format(t)
                ),
            )),
            Err(e) => diags.push(Diagnostic::error(E_MIR_UNDEF, Stage::Mir, term.span, e)),
        },
        TerminatorKind::Abort { msg } => match operand_ty(types, f, msg) {
            Ok(t) if types.try_get(t) == Some(&MirTy::Str) => {}
            Ok(t) => diags.push(Diagnostic::error(
                E_MIR_TYPE,
                Stage::Mir,
                term.span,
                format!("abort message must be `str`, found `{}`", types.format(t)),
            )),
            Err(e) => diags.push(Diagnostic::error(E_MIR_UNDEF, Stage::Mir, term.span, e)),
        },
        TerminatorKind::Suspend {
            value, destination, ..
        } => {
            if let Err(e) = operand_ty(types, f, value) {
                diags.push(Diagnostic::error(E_MIR_UNDEF, Stage::Mir, term.span, e));
            }
            if let Err(e) = place_ty(types, f, destination) {
                diags.push(Diagnostic::error(E_MIR_UNDEF, Stage::Mir, term.span, e));
            }
        }
        TerminatorKind::Call {
            func,
            args,
            destination,
            ..
        } => {
            let dest_ty = match place_ty(types, f, destination) {
                Ok(t) => t,
                Err(e) => {
                    diags.push(Diagnostic::error(E_MIR_UNDEF, Stage::Mir, term.span, e));
                    return;
                }
            };
            let mut arg_tys = Vec::with_capacity(args.len());
            for a in args {
                match operand_ty(types, f, a) {
                    Ok(t) => arg_tys.push(t),
                    Err(e) => {
                        diags.push(Diagnostic::error(E_MIR_UNDEF, Stage::Mir, term.span, e));
                        return;
                    }
                }
            }
            match func {
                Callee::Direct(fid) => {
                    let Some(callee) = program.functions.get(fid.0 as usize) else {
                        diags.push(Diagnostic::error(
                            E_MIR_UNDEF,
                            Stage::Mir,
                            term.span,
                            format!("direct call to out-of-bounds fn {}", fid.0),
                        ));
                        return;
                    };
                    if callee.arg_count != arg_tys.len() {
                        diags.push(Diagnostic::error(
                            E_MIR_TYPE,
                            Stage::Mir,
                            term.span,
                            format!(
                                "call to `{}` expects {} args, got {}",
                                callee.source_name,
                                callee.arg_count,
                                arg_tys.len()
                            ),
                        ));
                        return;
                    }
                    for (i, &at) in arg_tys.iter().enumerate() {
                        let pt = callee.locals[1 + i].ty;
                        if !assignable(types, pt, at) {
                            diags.push(Diagnostic::error(
                                E_MIR_TYPE,
                                Stage::Mir,
                                term.span,
                                format!(
                                    "call to `{}` arg {i} mismatch: expected `{}`, found `{}`",
                                    callee.source_name,
                                    types.format(pt),
                                    types.format(at)
                                ),
                            ));
                        }
                    }
                    let rt = callee.locals[0].ty;
                    if rt != dest_ty && !types.is_never(rt) && !callee.is_async {
                        diags.push(Diagnostic::error(
                            E_MIR_TYPE,
                            Stage::Mir,
                            term.span,
                            format!(
                                "call to `{}` return mismatch: expected `{}`, found `{}`",
                                callee.source_name,
                                types.format(dest_ty),
                                types.format(rt)
                            ),
                        ));
                    }
                }
                Callee::Extern(eid) => {
                    let Some(ext) = program.externs.get(eid.0 as usize) else {
                        diags.push(Diagnostic::error(
                            E_MIR_UNDEF,
                            Stage::Mir,
                            term.span,
                            format!("extern call to out-of-bounds id {}", eid.0),
                        ));
                        return;
                    };
                    if ext.params.len() != arg_tys.len() {
                        diags.push(Diagnostic::error(
                            E_MIR_TYPE,
                            Stage::Mir,
                            term.span,
                            format!(
                                "extern `{}` expects {} args, got {}",
                                ext.name,
                                ext.params.len(),
                                arg_tys.len()
                            ),
                        ));
                        return;
                    }
                    for (i, (&pt, &at)) in ext.params.iter().zip(arg_tys.iter()).enumerate() {
                        if !assignable(types, pt, at) {
                            diags.push(Diagnostic::error(
                                E_MIR_TYPE,
                                Stage::Mir,
                                term.span,
                                format!(
                                    "extern `{}` arg {i} mismatch: expected `{}`, found `{}`",
                                    ext.name,
                                    types.format(pt),
                                    types.format(at)
                                ),
                            ));
                        }
                    }
                    if ext.ret != dest_ty {
                        diags.push(Diagnostic::error(
                            E_MIR_TYPE,
                            Stage::Mir,
                            term.span,
                            format!(
                                "extern `{}` return mismatch: expected `{}`, found `{}`",
                                ext.name,
                                types.format(dest_ty),
                                types.format(ext.ret)
                            ),
                        ));
                    }
                }
                Callee::Indirect(op) => {
                    let Ok(ct) = operand_ty(types, f, op) else {
                        diags.push(Diagnostic::error(
                            E_MIR_UNDEF,
                            Stage::Mir,
                            term.span,
                            "invalid indirect callee operand",
                        ));
                        return;
                    };
                    let Some(MirTy::FnPtr { params, ret }) = types.try_get(ct) else {
                        diags.push(Diagnostic::error(
                            E_MIR_TYPE,
                            Stage::Mir,
                            term.span,
                            format!(
                                "indirect callee must be fn ptr, found `{}`",
                                types.format(ct)
                            ),
                        ));
                        return;
                    };
                    if params.len() != arg_tys.len() || *ret != dest_ty {
                        diags.push(Diagnostic::error(
                            E_MIR_TYPE,
                            Stage::Mir,
                            term.span,
                            "indirect call signature mismatch",
                        ));
                    }
                }
                Callee::Runtime(_) => {
                    // Runtime ops are type-checked on construction in `lower.rs`
                    // and validate operand types in codegen.
                }
            }
        }
    }
}

fn step_stmt(
    types: &MirTypeArena,
    f: &MirFn,
    stmt: &Statement,
    state: &mut FlowState,
    mut diags: Option<&mut Diagnostics>,
) {
    let is_immediate_replacement = matches!(
        &stmt.kind,
        StatementKind::Assign(place, _) if state.pending_reassignment_drops.contains(place)
    );
    if !is_immediate_replacement {
        state.pending_reassignment_drops.clear();
    }
    match &stmt.kind {
        StatementKind::Nop => {}
        StatementKind::StorageLive(l) => {
            let i = l.0 as usize;
            if i >= f.locals.len() {
                return;
            }
            if state.storage[i] == StorageState::Live
                && let Some(d) = diags.as_mut()
            {
                d.push(Diagnostic::error(
                    E_MIR_OWNERSHIP,
                    Stage::Mir,
                    stmt.span,
                    format!("StorageLive on already-live local _{i}"),
                ));
            }
            state.storage[i] = StorageState::Live;
            state.init[i] = InitState::Uninit;
            state.origin[i] = RefOrigin::None;
            clear_local_path_facts(state, *l);
        }
        StatementKind::StorageDead(l) => {
            let i = l.0 as usize;
            if i >= f.locals.len() {
                return;
            }
            if state.storage[i] == StorageState::Dead
                && let Some(d) = diags.as_mut()
            {
                d.push(Diagnostic::error(
                    E_MIR_OWNERSHIP,
                    Stage::Mir,
                    stmt.span,
                    format!("StorageDead on already-dead local _{i}"),
                ));
            }
            state.storage[i] = StorageState::Dead;
            state.init[i] = InitState::Uninit;
            state.origin[i] = RefOrigin::None;
            clear_local_path_facts(state, *l);
        }
        StatementKind::Drop(place) => {
            let i = place.local.0 as usize;
            if i >= f.locals.len() {
                return;
            }
            if state.storage[i] == StorageState::Dead
                && let Some(d) = diags.as_mut()
            {
                d.push(Diagnostic::error(
                    E_MIR_UNDEF,
                    Stage::Mir,
                    stmt.span,
                    format!("drop of dead local _{i}"),
                ));
            }
            let path_valid = check_remainder_drop_access(
                types,
                f,
                place,
                stmt.span,
                state,
                diags.as_deref_mut(),
            );
            if place_has_variant_field(place)
                && !projected_move_is_supported(place)
                && let Some(d) = diags.as_mut()
            {
                d.push(Diagnostic::error(
                    E_MIR_UNSUPPORTED,
                    Stage::Mir,
                    stmt.span,
                    format!(
                        "drop of unsupported projected place `{}`; P0.1 supports only statically selected enum payload paths",
                        format_place_for_diag(place)
                    ),
                ));
            }
            match state.init[i] {
                InitState::Init => {}
                InitState::Uninit | InitState::Moved => {
                    if let Some(d) = diags.as_mut() {
                        d.push(Diagnostic::error(
                            E_MIR_OWNERSHIP,
                            Stage::Mir,
                            stmt.span,
                            format!("drop of uninitialized or moved local _{i}"),
                        ));
                    }
                }
                InitState::MaybeInit => {}
            }
            if place.is_local() {
                state.init[i] = InitState::Uninit;
                state.origin[i] = RefOrigin::None;
                clear_local_path_facts(state, place.local);
            } else if path_valid {
                state.consumed_paths.insert(place.clone());
                if state.init[i] == InitState::Init
                    && place_ty(types, f, place).is_ok_and(|ty| types.needs_drop(ty))
                {
                    state.pending_reassignment_drops.insert(place.clone());
                }
            }
        }
        StatementKind::Assign(place, rv) => {
            // Check RHS first.
            let mut new_origin = RefOrigin::None;
            let mut new_discriminant_source = None;
            match rv {
                Rvalue::Use(op) => {
                    if let Operand::Copy(p) | Operand::Move(p) = op
                        && p.is_local()
                        && (p.local.0 as usize) < state.origin.len()
                    {
                        new_origin = state.origin[p.local.0 as usize];
                        new_discriminant_source =
                            state.discriminant_sources[p.local.0 as usize].clone();
                    }
                    step_operand(types, f, op, stmt.span, state, diags.as_deref_mut());
                }
                Rvalue::Ref { mutable, place: rp } => {
                    let ri = rp.local.0 as usize;
                    check_place_path_access(types, f, rp, stmt.span, state, diags.as_deref_mut());
                    if ri < f.locals.len() {
                        if state.storage[ri] == StorageState::Dead
                            && let Some(d) = diags.as_mut()
                        {
                            d.push(Diagnostic::error(
                                E_MIR_REF,
                                Stage::Mir,
                                stmt.span,
                                format!("reference taken to dead local _{ri}"),
                            ));
                        }
                        if state.init[ri] != InitState::Init
                            && let Some(d) = diags.as_mut()
                        {
                            d.push(Diagnostic::error(
                                E_MIR_UNDEF,
                                Stage::Mir,
                                stmt.span,
                                format!("reference taken to uninitialized local _{ri}"),
                            ));
                        }
                        if *mutable
                            && let Err(e) = check_place_mutable(types, f, rp)
                            && let Some(d) = diags.as_mut()
                        {
                            d.push(Diagnostic::error(
                                E_MIR_REF,
                                Stage::Mir,
                                stmt.span,
                                format!("mutable reference to immutable place: {e}"),
                            ));
                        }
                        for proj in &rp.projections {
                            if let Projection::Index(idx) = proj {
                                step_operand(
                                    types,
                                    f,
                                    &Operand::Copy(Place::local(*idx)),
                                    stmt.span,
                                    state,
                                    diags.as_deref_mut(),
                                );
                            }
                        }
                        let derefs_param = rp
                            .projections
                            .iter()
                            .any(|p| matches!(p, Projection::Deref))
                            && state.origin[ri] == RefOrigin::ParamOrExternal;
                        new_origin = if derefs_param || (ri >= 1 && ri <= f.arg_count) {
                            RefOrigin::ParamOrExternal
                        } else {
                            RefOrigin::Local(rp.local)
                        };
                    }
                }
                Rvalue::AddressOf { place: rp, .. }
                | Rvalue::Discriminant(rp)
                | Rvalue::Len(rp) => {
                    let ri = rp.local.0 as usize;
                    check_place_path_access(types, f, rp, stmt.span, state, diags.as_deref_mut());
                    if matches!(rv, Rvalue::Discriminant(_)) {
                        new_discriminant_source = Some(rp.clone());
                    }
                    if ri < f.locals.len()
                        && state.storage[ri] == StorageState::Dead
                        && let Some(d) = diags.as_mut()
                    {
                        d.push(Diagnostic::error(
                            E_MIR_UNDEF,
                            Stage::Mir,
                            stmt.span,
                            format!("access to dead local _{ri}"),
                        ));
                    }
                    if matches!(rv, Rvalue::Discriminant(_))
                        && ri < f.locals.len()
                        && matches!(state.init[ri], InitState::Uninit | InitState::Moved)
                        && let Some(d) = diags.as_mut()
                    {
                        d.push(Diagnostic::error(
                            E_MIR_UNDEF,
                            Stage::Mir,
                            stmt.span,
                            format!("discriminant of uninitialized local _{ri}"),
                        ));
                    }
                    for proj in &rp.projections {
                        if let Projection::Index(idx) = proj {
                            step_operand(
                                types,
                                f,
                                &Operand::Copy(Place::local(*idx)),
                                stmt.span,
                                state,
                                diags.as_deref_mut(),
                            );
                        }
                    }
                }
                Rvalue::UnaryOp(_, op) => {
                    step_operand(types, f, op, stmt.span, state, diags.as_deref_mut());
                }
                Rvalue::BinaryOp(_, l, r) => {
                    step_operand(types, f, l, stmt.span, state, diags.as_deref_mut());
                    step_operand(types, f, r, stmt.span, state, diags.as_deref_mut());
                }
                Rvalue::Cast { kind, operand, .. } => {
                    if matches!(kind, CastKind::Reborrow)
                        && let Operand::Copy(p) | Operand::Move(p) = operand
                        && p.is_local()
                        && (p.local.0 as usize) < state.origin.len()
                    {
                        new_origin = state.origin[p.local.0 as usize];
                    }
                    step_operand(types, f, operand, stmt.span, state, diags.as_deref_mut());
                }
                Rvalue::Aggregate(_, ops) => {
                    for op in ops {
                        step_operand(types, f, op, stmt.span, state, diags.as_deref_mut());
                    }
                }
            }

            // P1.2 projected reassignment is valid only as the exact write
            // immediately following a verified Drop of this initialized path.
            // Keep the consumed-path fact until the RHS has been checked, so a
            // replacement cannot read the just-dropped value as its own source.
            let target_index = place.local.0 as usize;
            let target_initialized = state
                .init
                .get(target_index)
                .is_some_and(|init| *init == InitState::Init);
            let target_needs_drop = place_ty(types, f, place).is_ok_and(|ty| types.needs_drop(ty));
            let supported_target = p1_2_reassignment_place_is_supported(types, f, place);
            let had_pending_drop = state.pending_reassignment_drops.remove(place);
            let replacement_is_authorized =
                target_needs_drop && supported_target && had_pending_drop && target_initialized;
            if replacement_is_authorized {
                state.consumed_paths.remove(place);
            }
            if !place.is_local() && target_needs_drop {
                if !supported_target {
                    if let Some(d) = diags.as_mut() {
                        d.push(Diagnostic::error(
                            E_MIR_UNSUPPORTED,
                            Stage::Mir,
                            stmt.span,
                            format!(
                                "reassignment of drop-bearing projected place `{}` is unsupported by P1.2",
                                format_place_for_diag(place)
                            ),
                        ));
                    }
                } else if !replacement_is_authorized && let Some(d) = diags.as_mut() {
                    d.push(Diagnostic::error(
                        E_MIR_OWNERSHIP,
                        Stage::Mir,
                        stmt.span,
                        format!(
                            "reassignment of initialized drop-bearing place `{}` requires an immediately preceding drop",
                            format_place_for_diag(place)
                        ),
                    ));
                }
            }
            state.pending_reassignment_drops.clear();

            // Now apply LHS write.
            step_write_place(types, f, place, stmt.span, new_origin, state, diags);
            if place.is_local()
                && let Some(source) = new_discriminant_source
            {
                state.discriminant_sources[place.local.0 as usize] = Some(source);
            }
        }
    }
}

fn step_write_place(
    types: &MirTypeArena,
    f: &MirFn,
    place: &Place,
    span: Span,
    origin: RefOrigin,
    state: &mut FlowState,
    mut diags: Option<&mut Diagnostics>,
) {
    let i = place.local.0 as usize;
    if i >= f.locals.len() {
        return;
    }
    if state.storage[i] == StorageState::Dead
        && let Some(d) = diags.as_mut()
    {
        d.push(Diagnostic::error(
            E_MIR_UNDEF,
            Stage::Mir,
            span,
            format!("assignment to dead local _{i}"),
        ));
    }
    check_write_place_access(types, f, place, span, state, diags.as_deref_mut());
    for proj in &place.projections {
        if let Projection::Index(idx) = proj {
            step_operand(
                types,
                f,
                &Operand::Copy(Place::local(*idx)),
                span,
                state,
                diags.as_deref_mut(),
            );
        }
    }
    if place.is_local() {
        let decl = &f.locals[i];
        if !decl.mutable
            && !decl.ownership.is_temp
            && i != 0
            && matches!(state.init[i], InitState::Init | InitState::MaybeInit)
            && let Some(d) = diags.as_mut()
        {
            d.push(Diagnostic::error(
                E_MIR_REF,
                Stage::Mir,
                span,
                format!("re-assignment to immutable local _{i}"),
            ));
        }
        clear_local_path_facts(state, place.local);
        state.init[i] = InitState::Init;
        state.origin[i] = origin;
    } else {
        if matches!(state.init[i], InitState::Uninit | InitState::Moved)
            && let Some(d) = diags.as_mut()
        {
            d.push(Diagnostic::error(
                E_MIR_UNDEF,
                Stage::Mir,
                span,
                format!("projected assignment to uninitialized local _{i}"),
            ));
        }
        if let Err(e) = check_place_mutable(types, f, place)
            && let Some(d) = diags.as_mut()
        {
            d.push(Diagnostic::error(
                E_MIR_REF,
                Stage::Mir,
                span,
                format!("invalid projected assignment: {e}"),
            ));
        }
        state
            .consumed_paths
            .retain(|moved| moved.local != place.local || !place_is_prefix(place, moved));
        clear_variant_facts_at_or_below(state, place);
    }
}

/// Preserve the existing consuming `for`-loop lowering for a Vec whose
/// elements do not need drop glue. This recognizes the complete generated
/// induction pattern rather than granting arbitrary dynamic-index moves.
fn drop_free_for_index_move_is_supported(types: &MirTypeArena, f: &MirFn, place: &Place) -> bool {
    let [Projection::Index(index)] = place.projections.as_slice() else {
        return false;
    };
    let Some(index_local) = f.locals.get(index.0 as usize) else {
        return false;
    };
    if types.try_get(index_local.ty) != Some(&MirTy::Usize) {
        return false;
    }
    let Some(root) = f.locals.get(place.local.0 as usize) else {
        return false;
    };
    let Some(MirTy::Vec(element_ty)) = types.try_get(root.ty) else {
        return false;
    };
    let element_ty = *element_ty;
    if types.is_copy(element_ty)
        || types.needs_drop(element_ty)
        || place_ty(types, f, place).ok() != Some(element_ty)
    {
        return false;
    }

    let mut move_blocks = Vec::new();
    for (block_index, block) in f.blocks.iter().enumerate() {
        for statement in &block.statements {
            if let StatementKind::Assign(_, Rvalue::Use(Operand::Move(source))) = &statement.kind
                && source == place
            {
                move_blocks.push(BlockId(block_index as u32));
            }
        }
    }
    let [move_block] = move_blocks.as_slice() else {
        return false;
    };

    for (header_index, header) in f.blocks.iter().enumerate() {
        let Some(Terminator {
            kind:
                TerminatorKind::SwitchInt {
                    discr: Operand::Copy(discr),
                    targets,
                    otherwise,
                },
            ..
        }) = &header.terminator
        else {
            continue;
        };
        if !discr.is_local() || targets.len() != 1 || targets[0].0 != 1 {
            continue;
        }
        let header_id = BlockId(header_index as u32);
        let condition = discr.local;
        let Some(len) = header.statements.iter().find_map(|statement| {
            let StatementKind::Assign(target, Rvalue::BinaryOp(MirBinaryOp::Lt, left, right)) =
                &statement.kind
            else {
                return None;
            };
            (target.is_local()
                && target.local == condition
                && matches!(left, Operand::Copy(place) if place.is_local() && place.local == *index))
            .then(|| match right {
                Operand::Copy(place) if place.is_local() => Some(place.local),
                _ => None,
            })
            .flatten()
        }) else {
            continue;
        };
        let body = BlockId(targets[0].1.0);
        let exit = *otherwise;

        let len_definitions: Vec<_> = f
            .blocks
            .iter()
            .flat_map(|block| &block.statements)
            .filter_map(|statement| match &statement.kind {
                StatementKind::Assign(target, rvalue)
                    if target.is_local() && target.local == len =>
                {
                    Some(rvalue)
                }
                _ => None,
            })
            .collect();
        if !matches!(len_definitions.as_slice(), [Rvalue::Len(source)] if source.is_local() && source.local == place.local)
        {
            continue;
        }

        let index_definitions: Vec<_> = f
            .blocks
            .iter()
            .enumerate()
            .flat_map(|(block_index, block)| {
                block
                    .statements
                    .iter()
                    .filter_map(move |statement| match &statement.kind {
                        StatementKind::Assign(target, rvalue)
                            if target.is_local() && target.local == *index =>
                        {
                            Some((BlockId(block_index as u32), rvalue))
                        }
                        _ => None,
                    })
            })
            .collect();
        if index_definitions.len() != 2
            || !index_definitions.iter().any(|(_, rvalue)| {
                matches!(
                    rvalue,
                    Rvalue::Use(Operand::Constant(MirConst {
                        value: MirConstVal::Int(0),
                        ..
                    }))
                )
            })
        {
            continue;
        }
        let step_blocks: Vec<_> = index_definitions
            .iter()
            .filter_map(|(block_id, rvalue)| {
                if !matches!(
                    rvalue,
                    Rvalue::BinaryOp(
                        MirBinaryOp::Add,
                        Operand::Copy(source),
                        Operand::Constant(MirConst {
                            value: MirConstVal::Int(1),
                            ..
                        })
                    ) if source.is_local() && source.local == *index
                ) {
                    return None;
                }
                let block = f.blocks.get(block_id.0 as usize)?;
                matches!(
                    block.terminator.as_ref().map(|term| &term.kind),
                    Some(TerminatorKind::Goto { target }) if *target == header_id
                )
                .then_some(*block_id)
            })
            .collect();
        let [step] = step_blocks.as_slice() else {
            continue;
        };
        if !block_reachable_before_for_exit(f, body, *move_block, *step, exit, header_id)
            || !block_reachable_before_for_exit(f, body, *step, *step, exit, header_id)
        {
            continue;
        }
        return true;
    }
    false
}

fn block_reachable_before_for_exit(
    f: &MirFn,
    start: BlockId,
    goal: BlockId,
    step: BlockId,
    exit: BlockId,
    header: BlockId,
) -> bool {
    let mut pending = VecDeque::from([start]);
    let mut seen = BTreeSet::new();
    while let Some(block_id) = pending.pop_front() {
        if block_id == goal {
            return true;
        }
        if block_id == step || block_id == exit || block_id == header || !seen.insert(block_id) {
            continue;
        }
        let Some(block) = f.blocks.get(block_id.0 as usize) else {
            continue;
        };
        let Some(terminator) = &block.terminator else {
            continue;
        };
        match &terminator.kind {
            TerminatorKind::Goto { target } => pending.push_back(*target),
            TerminatorKind::SwitchInt {
                targets, otherwise, ..
            } => {
                pending.extend(targets.iter().map(|(_, target)| *target));
                pending.push_back(*otherwise);
            }
            TerminatorKind::Call { target, .. } => {
                if let Some(target) = target {
                    pending.push_back(*target);
                }
            }
            TerminatorKind::Assert { target, .. } => pending.push_back(*target),
            TerminatorKind::Suspend { resume, .. } => pending.push_back(*resume),
            TerminatorKind::Return | TerminatorKind::Abort { .. } | TerminatorKind::Unreachable => {
            }
        }
    }
    false
}

fn step_operand(
    types: &MirTypeArena,
    f: &MirFn,
    op: &Operand,
    span: Span,
    state: &mut FlowState,
    mut diags: Option<&mut Diagnostics>,
) {
    let (is_move, place) = match op {
        Operand::Copy(p) => (false, p),
        Operand::Move(p) => (true, p),
        Operand::Constant(_) => return,
    };
    let i = place.local.0 as usize;
    if i >= f.locals.len() {
        return;
    }
    if state.storage[i] == StorageState::Dead {
        if let Some(d) = diags.as_mut() {
            d.push(Diagnostic::error(
                E_MIR_UNDEF,
                Stage::Mir,
                span,
                format!("use of dead local _{i}"),
            ));
        }
        return;
    }
    check_place_path_access(types, f, place, span, state, diags.as_deref_mut());
    for proj in &place.projections {
        if let Projection::Index(idx) = proj {
            step_operand(
                types,
                f,
                &Operand::Copy(Place::local(*idx)),
                span,
                state,
                diags.as_deref_mut(),
            );
        }
    }
    match state.init[i] {
        InitState::Init => {}
        InitState::Uninit => {
            if let Some(d) = diags.as_mut() {
                d.push(Diagnostic::error(
                    E_MIR_UNDEF,
                    Stage::Mir,
                    span,
                    format!("use of uninitialized local _{i}"),
                ));
            }
        }
        InitState::Moved => {
            if let Some(d) = diags.as_mut() {
                d.push(Diagnostic::error(
                    E_MIR_OWNERSHIP,
                    Stage::Mir,
                    span,
                    format!("use of moved local _{i}"),
                ));
            }
        }
        InitState::MaybeInit => {
            if let Some(d) = diags.as_mut() {
                d.push(Diagnostic::error(
                    E_MIR_UNDEF,
                    Stage::Mir,
                    span,
                    format!("use of possibly uninitialized local _{i}"),
                ));
            }
        }
    }
    if let Ok(pty) = place_ty(types, f, place) {
        if !is_move
            && !types.is_copy(pty)
            && let Some(d) = diags.as_mut()
        {
            d.push(Diagnostic::error(
                E_MIR_OWNERSHIP,
                Stage::Mir,
                span,
                format!("`copy` operand on non-Copy type `{}`", types.format(pty)),
            ));
        }
        if is_move && !types.is_copy(pty) {
            if place.is_local() {
                state.init[i] = InitState::Moved;
                state.origin[i] = RefOrigin::None;
                clear_local_path_facts(state, place.local);
            } else if is_closure_capture_place(types, f, place) {
                // P0.3 capture moves keep their existing emitter bookkeeping
                // for complete capture moves and for unsupported shapes (the
                // emitter reports the unsupported set as E0920). Supported
                // static sub-moves enter the ordinary moved-path state
                // machine, exactly like local static-field moves (ADR-0049,
                // Decision 3).
                if capture_static_move_is_supported(types, f, place) {
                    state.consumed_paths.insert(place.clone());
                }
            } else if place_moves_out_of_reference(types, f, place) {
                if let Some(d) = diags.as_mut() {
                    d.push(Diagnostic::error(
                        E_MIR_OWNERSHIP,
                        Stage::Mir,
                        span,
                        format!(
                            "cannot move non-Copy value `{}` out of borrowed place `{}`",
                            types.format(pty),
                            format_place_for_diag(place)
                        ),
                    ));
                }
            } else if place_has_variant_field(place) {
                if !projected_move_is_supported(place)
                    && let Some(d) = diags.as_mut()
                {
                    d.push(Diagnostic::error(
                        E_MIR_UNSUPPORTED,
                        Stage::Mir,
                        span,
                        format!(
                            "move from unsupported projected enum path `{}`; P0.1 supports only statically selected enum payload paths",
                            format_place_for_diag(place)
                        ),
                    ));
                }
                state.consumed_paths.insert(place.clone());
            } else if static_field_move_is_supported(types, f, place) {
                state.consumed_paths.insert(place.clone());
            } else if drop_free_for_index_move_is_supported(types, f, place) {
                // The canonical Vec for-loop consumes drop-free elements
                // without adding any remainder-cleanup obligation.
            } else if let Some(d) = diags.as_mut() {
                d.push(Diagnostic::error(
                    E_MIR_UNSUPPORTED,
                    Stage::Mir,
                    span,
                    format!(
                        "move from unsupported projected path `{}`; P1.1 supports only static struct/tuple fields",
                        format_place_for_diag(place)
                    ),
                ));
            }
        }
    }
}

fn step_term(
    types: &MirTypeArena,
    f: &MirFn,
    term: &Terminator,
    state: &mut FlowState,
    mut diags: Option<&mut Diagnostics>,
) {
    // P1.2's Drop/Assign pair is deliberately same-block and adjacent.
    state.pending_reassignment_drops.clear();
    match &term.kind {
        TerminatorKind::Goto { .. } | TerminatorKind::Unreachable => {}
        TerminatorKind::SwitchInt { discr, .. } => {
            step_operand(types, f, discr, term.span, state, diags);
        }
        TerminatorKind::Assert { cond, .. } => {
            step_operand(types, f, cond, term.span, state, diags);
        }
        TerminatorKind::Abort { msg } => {
            step_operand(types, f, msg, term.span, state, diags);
        }
        TerminatorKind::Return => {
            if !types.is_unit(f.locals[0].ty)
                && !types.is_never(f.locals[0].ty)
                && state.init[0] != InitState::Init
                && let Some(d) = diags.as_mut()
            {
                d.push(Diagnostic::error(
                    E_MIR_UNDEF,
                    Stage::Mir,
                    term.span,
                    format!(
                        "function `{}` returns with uninitialized return place _0",
                        f.source_name
                    ),
                ));
            }
            if types.is_ref(f.locals[0].ty)
                && let RefOrigin::Local(src) = state.origin[0]
                && (src.0 == 0 || (src.0 as usize) > f.arg_count)
                && let Some(d) = diags.as_mut()
            {
                d.push(Diagnostic::error(
                    E_MIR_REF,
                    Stage::Mir,
                    term.span,
                    format!(
                        "function `{}` returns a reference to local variable _{}",
                        f.source_name, src.0
                    ),
                ));
            }
        }
        TerminatorKind::Call {
            func,
            args,
            destination,
            target,
        } => {
            if let Callee::Indirect(op) = func {
                step_operand(types, f, op, term.span, state, diags.as_deref_mut());
            }
            for a in args {
                step_operand(types, f, a, term.span, state, diags.as_deref_mut());
            }
            if target.is_some() {
                step_write_place(
                    types,
                    f,
                    destination,
                    term.span,
                    RefOrigin::ParamOrExternal,
                    state,
                    diags,
                );
            }
        }
        TerminatorKind::Suspend {
            value, destination, ..
        } => {
            step_operand(types, f, value, term.span, state, diags.as_deref_mut());
            step_write_place(
                types,
                f,
                destination,
                term.span,
                RefOrigin::None,
                state,
                diags,
            );
        }
    }
}

fn find_prim(types: &MirTypeArena, target: &MirTy) -> Option<MirTyId> {
    find_ty(types, target)
}

fn find_ty(types: &MirTypeArena, target: &MirTy) -> Option<MirTyId> {
    types
        .all_types()
        .iter()
        .position(|t| t == target)
        .map(|i| MirTyId(i as u32))
}

#[cfg(test)]
mod ownership_path_tests {
    use super::*;

    fn local(id: u32, ty: MirTyId, is_copy: bool, needs_drop: bool) -> LocalDecl {
        LocalDecl {
            id: LocalId(id),
            ty,
            name: None,
            mutable: true,
            mode: None,
            ownership: OwnershipMeta {
                is_copy,
                needs_drop,
                is_view: false,
                is_temp: id == 0,
            },
            span: Span::default(),
        }
    }

    fn stmt(kind: StatementKind) -> Statement {
        Statement {
            kind,
            span: Span::default(),
        }
    }

    fn term(kind: TerminatorKind) -> Terminator {
        Terminator {
            kind,
            span: Span::default(),
        }
    }

    fn block(statements: Vec<Statement>, terminator: TerminatorKind) -> BasicBlock {
        BasicBlock {
            statements,
            terminator: Some(term(terminator)),
        }
    }

    fn function_program(
        types: MirTypeArena,
        arg_count: usize,
        locals: Vec<LocalDecl>,
        blocks: Vec<BasicBlock>,
    ) -> MirProgram {
        MirProgram {
            types,
            functions: vec![MirFn {
                id: MirFnId(0),
                source_name: "ownership_path_test".into(),
                module_path: Vec::new(),
                mangled_name: "nx_u_ownership_path_test".into(),
                linkage: Linkage::Internal,
                is_entry: false,
                is_async: false,
                async_frame: None,
                arg_count,
                locals,
                blocks,
                span: Span::default(),
            }],
            externs: Vec::new(),
            entry: None,
        }
    }

    fn option_string_types() -> (MirTypeArena, MirTyId, MirTyId, MirTyId, MirTyId, MirTyId) {
        let mut types = MirTypeArena::new();
        let unit_ty = types.intern(MirTy::Unit);
        let string_ty = types.intern(MirTy::String);
        let u32_ty = types.intern(MirTy::U32);
        let bool_ty = types.intern(MirTy::Bool);
        let adt_id = AdtId(0);
        types.adts.push(AdtDef {
            id: adt_id,
            source_def: None,
            type_args: vec![string_ty],
            display_name: "Option<String>".into(),
            c_name: "nx_test_option_string".into(),
            kind: AdtKind::Enum,
            role: AdtRole::Option,
            fields: Vec::new(),
            variants: vec![
                AdtVariant {
                    name: "None".into(),
                    fields: Vec::new(),
                },
                AdtVariant {
                    name: "Some".into(),
                    fields: vec![string_ty],
                },
            ],
            is_copy: false,
            repr_c: false,
            drop_fn: None,
            span: Span::default(),
        });
        let option_ty = types.intern(MirTy::Adt(adt_id));
        (types, unit_ty, string_ty, u32_ty, bool_ty, option_ty)
    }

    fn option_vec_string_types() -> (MirTypeArena, MirTyId, MirTyId, MirTyId, MirTyId, MirTyId) {
        let (mut types, unit_ty, string_ty, _, _, _) = option_string_types();
        let vec_ty = types.intern(MirTy::Vec(string_ty));
        let adt_id = AdtId(types.adts.len() as u32);
        types.adts.push(AdtDef {
            id: adt_id,
            source_def: None,
            type_args: vec![vec_ty],
            display_name: "Option<Vec<String>>".into(),
            c_name: "nx_test_option_vec_string".into(),
            kind: AdtKind::Enum,
            role: AdtRole::Option,
            fields: Vec::new(),
            variants: vec![
                AdtVariant {
                    name: "None".into(),
                    fields: Vec::new(),
                },
                AdtVariant {
                    name: "Some".into(),
                    fields: vec![vec_ty],
                },
            ],
            is_copy: false,
            repr_c: false,
            drop_fn: None,
            span: Span::default(),
        });
        let option_ty = types.intern(MirTy::Adt(adt_id));
        let usize_ty = types.intern(MirTy::Usize);
        (types, unit_ty, string_ty, vec_ty, usize_ty, option_ty)
    }

    fn assert_code(program: MirProgram, code: &str) {
        let diagnostics = verify_mir(program).expect_err("fixture must be rejected");
        assert!(
            diagnostics
                .as_slice()
                .iter()
                .any(|diagnostic| diagnostic.code == code),
            "expected {code}, got: {:?}",
            diagnostics
                .as_slice()
                .iter()
                .map(|diagnostic| (&diagnostic.code, &diagnostic.message))
                .collect::<Vec<_>>()
        );
    }

    fn borrowed_enum_payload_move(mutable: bool) -> MirProgram {
        let (mut types, unit_ty, string_ty, _, _, option_ty) = option_string_types();
        let reference_ty = if mutable {
            types.intern(MirTy::MutRef(option_ty))
        } else {
            types.intern(MirTy::Ref(option_ty))
        };
        let u32_ty = find_prim(&types, &MirTy::U32).expect("U32 type");
        let enum_place = Place::local(LocalId(1)).project(Projection::Deref);
        let payload = enum_place.clone().project(Projection::VariantField {
            variant: 1,
            field: 0,
            ty: string_ty,
        });
        function_program(
            types,
            1,
            vec![
                local(0, unit_ty, true, false),
                local(1, reference_ty, true, false),
                local(2, u32_ty, true, false),
                local(3, string_ty, false, true),
            ],
            vec![
                block(
                    vec![stmt(StatementKind::Assign(
                        Place::local(LocalId(2)),
                        Rvalue::Discriminant(enum_place),
                    ))],
                    TerminatorKind::SwitchInt {
                        discr: Operand::Copy(Place::local(LocalId(2))),
                        targets: vec![(1, BlockId(1))],
                        otherwise: BlockId(2),
                    },
                ),
                block(
                    vec![stmt(StatementKind::Assign(
                        Place::local(LocalId(3)),
                        Rvalue::Use(Operand::Move(payload)),
                    ))],
                    TerminatorKind::Return,
                ),
                block(Vec::new(), TerminatorKind::Unreachable),
            ],
        )
    }

    #[test]
    fn rejects_moves_out_of_shared_borrowed_enum_payloads() {
        assert_code(borrowed_enum_payload_move(false), E_MIR_OWNERSHIP);
    }

    #[test]
    fn rejects_moves_out_of_mutably_borrowed_enum_payloads() {
        assert_code(borrowed_enum_payload_move(true), E_MIR_OWNERSHIP);
    }

    #[test]
    fn rejects_dynamic_index_moves_inside_enum_payload_paths() {
        let (types, unit_ty, string_ty, vec_ty, usize_ty, option_ty) = option_vec_string_types();
        let u32_ty = find_prim(&types, &MirTy::U32).expect("U32 type");
        let indexed = Place::local(LocalId(1))
            .project(Projection::VariantField {
                variant: 1,
                field: 0,
                ty: vec_ty,
            })
            .project(Projection::Index(LocalId(2)));
        let program = function_program(
            types,
            2,
            vec![
                local(0, unit_ty, true, false),
                local(1, option_ty, false, true),
                local(2, usize_ty, true, false),
                local(3, u32_ty, true, false),
                local(4, string_ty, false, true),
            ],
            vec![
                block(
                    vec![stmt(StatementKind::Assign(
                        Place::local(LocalId(3)),
                        Rvalue::Discriminant(Place::local(LocalId(1))),
                    ))],
                    TerminatorKind::SwitchInt {
                        discr: Operand::Copy(Place::local(LocalId(3))),
                        targets: vec![(1, BlockId(1))],
                        otherwise: BlockId(2),
                    },
                ),
                block(
                    vec![stmt(StatementKind::Assign(
                        Place::local(LocalId(4)),
                        Rvalue::Use(Operand::Move(indexed)),
                    ))],
                    TerminatorKind::Return,
                ),
                block(Vec::new(), TerminatorKind::Unreachable),
            ],
        );
        assert_code(program, E_MIR_UNSUPPORTED);
    }

    #[test]
    fn rejects_variant_projection_without_discriminant_proof() {
        let (types, unit_ty, string_ty, _, _, option_ty) = option_string_types();
        let payload = Place::local(LocalId(1)).project(Projection::VariantField {
            variant: 1,
            field: 0,
            ty: string_ty,
        });
        let program = function_program(
            types,
            1,
            vec![
                local(0, unit_ty, true, false),
                local(1, option_ty, false, true),
                local(2, string_ty, false, true),
            ],
            vec![block(
                vec![
                    stmt(StatementKind::Assign(
                        Place::local(LocalId(2)),
                        Rvalue::Use(Operand::Move(payload)),
                    )),
                    stmt(StatementKind::Assign(
                        Place::local(LocalId(0)),
                        Rvalue::Use(Operand::Constant(MirConst {
                            ty: unit_ty,
                            value: MirConstVal::Unit,
                        })),
                    )),
                ],
                TerminatorKind::Return,
            )],
        );
        assert_code(program, E_MIR_OWNERSHIP);
    }

    #[test]
    fn rejects_dropping_parent_after_projected_move() {
        let (types, unit_ty, string_ty, u32_ty, _, option_ty) = option_string_types();
        let payload = Place::local(LocalId(1)).project(Projection::VariantField {
            variant: 1,
            field: 0,
            ty: string_ty,
        });
        let program = function_program(
            types,
            1,
            vec![
                local(0, unit_ty, true, false),
                local(1, option_ty, false, true),
                local(2, u32_ty, true, false),
                local(3, string_ty, false, true),
            ],
            vec![
                block(
                    vec![stmt(StatementKind::Assign(
                        Place::local(LocalId(2)),
                        Rvalue::Discriminant(Place::local(LocalId(1))),
                    ))],
                    TerminatorKind::SwitchInt {
                        discr: Operand::Copy(Place::local(LocalId(2))),
                        targets: vec![(1, BlockId(1))],
                        otherwise: BlockId(2),
                    },
                ),
                block(
                    vec![
                        stmt(StatementKind::Assign(
                            Place::local(LocalId(3)),
                            Rvalue::Use(Operand::Move(payload)),
                        )),
                        stmt(StatementKind::Drop(Place::local(LocalId(1)))),
                    ],
                    TerminatorKind::Return,
                ),
                block(Vec::new(), TerminatorKind::Unreachable),
            ],
        );
        assert_code(program, E_MIR_OWNERSHIP);
    }

    #[test]
    fn rejects_path_moves_when_only_one_branch_consumes_the_path() {
        let (types, unit_ty, string_ty, u32_ty, bool_ty, option_ty) = option_string_types();
        let payload = Place::local(LocalId(1)).project(Projection::VariantField {
            variant: 1,
            field: 0,
            ty: string_ty,
        });
        let program = function_program(
            types,
            2,
            vec![
                local(0, unit_ty, true, false),
                local(1, option_ty, false, true),
                local(2, bool_ty, true, false),
                local(3, u32_ty, true, false),
                local(4, string_ty, false, true),
            ],
            vec![
                block(
                    vec![stmt(StatementKind::Assign(
                        Place::local(LocalId(3)),
                        Rvalue::Discriminant(Place::local(LocalId(1))),
                    ))],
                    TerminatorKind::SwitchInt {
                        discr: Operand::Copy(Place::local(LocalId(3))),
                        targets: vec![(1, BlockId(1))],
                        otherwise: BlockId(4),
                    },
                ),
                block(
                    Vec::new(),
                    TerminatorKind::SwitchInt {
                        discr: Operand::Copy(Place::local(LocalId(2))),
                        targets: vec![(1, BlockId(2))],
                        otherwise: BlockId(3),
                    },
                ),
                block(
                    vec![stmt(StatementKind::Assign(
                        Place::local(LocalId(4)),
                        Rvalue::Use(Operand::Move(payload)),
                    ))],
                    TerminatorKind::Goto { target: BlockId(5) },
                ),
                block(Vec::new(), TerminatorKind::Goto { target: BlockId(5) }),
                block(Vec::new(), TerminatorKind::Goto { target: BlockId(5) }),
                block(
                    vec![
                        stmt(StatementKind::Drop(Place::local(LocalId(1)))),
                        stmt(StatementKind::Assign(
                            Place::local(LocalId(0)),
                            Rvalue::Use(Operand::Constant(MirConst {
                                ty: unit_ty,
                                value: MirConstVal::Unit,
                            })),
                        )),
                    ],
                    TerminatorKind::Return,
                ),
            ],
        );
        assert_code(program, E_MIR_OWNERSHIP);
    }

    fn holder_string_types(
        drop_fn: Option<MirFnId>,
    ) -> (MirTypeArena, MirTyId, MirTyId, MirTyId, AdtId) {
        let mut types = MirTypeArena::new();
        let unit_ty = types.intern(MirTy::Unit);
        let string_ty = types.intern(MirTy::String);
        let holder_id = AdtId(0);
        types.adts.push(AdtDef {
            id: holder_id,
            source_def: None,
            type_args: Vec::new(),
            display_name: "Holder".into(),
            c_name: "nx_test_holder".into(),
            kind: AdtKind::Struct,
            role: AdtRole::User,
            fields: vec![
                AdtField {
                    name: "name".into(),
                    ty: string_ty,
                },
                AdtField {
                    name: "remainder".into(),
                    ty: string_ty,
                },
            ],
            variants: Vec::new(),
            is_copy: false,
            repr_c: false,
            drop_fn,
            span: Span::default(),
        });
        let holder_ty = types.intern(MirTy::Adt(holder_id));
        (types, unit_ty, string_ty, holder_ty, holder_id)
    }

    #[test]
    fn accepts_static_field_moves_and_whole_local_remainder_drop() {
        let (types, unit_ty, string_ty, holder_ty, _) = holder_string_types(None);
        let holder = Place::local(LocalId(1));
        let name = holder.clone().project(Projection::Field(0, string_ty));
        let remainder = holder.clone().project(Projection::Field(1, string_ty));
        let program = function_program(
            types,
            1,
            vec![
                local(0, unit_ty, true, false),
                local(1, holder_ty, false, true),
                local(2, string_ty, false, true),
                local(3, string_ty, false, true),
            ],
            vec![block(
                vec![
                    stmt(StatementKind::Assign(
                        Place::local(LocalId(2)),
                        Rvalue::Use(Operand::Move(name)),
                    )),
                    stmt(StatementKind::Assign(
                        Place::local(LocalId(3)),
                        Rvalue::Use(Operand::Move(remainder)),
                    )),
                    stmt(StatementKind::Drop(holder)),
                ],
                TerminatorKind::Return,
            )],
        );
        verify_mir(program).expect("disjoint static field moves leave a valid remainder drop");
    }

    #[test]
    fn rejects_use_of_a_previously_moved_static_field() {
        let (types, unit_ty, string_ty, holder_ty, _) = holder_string_types(None);
        let name = Place::local(LocalId(1)).project(Projection::Field(0, string_ty));
        let program = function_program(
            types,
            1,
            vec![
                local(0, unit_ty, true, false),
                local(1, holder_ty, false, true),
                local(2, string_ty, false, true),
                local(3, string_ty, false, true),
            ],
            vec![block(
                vec![
                    stmt(StatementKind::Assign(
                        Place::local(LocalId(2)),
                        Rvalue::Use(Operand::Move(name.clone())),
                    )),
                    stmt(StatementKind::Assign(
                        Place::local(LocalId(3)),
                        Rvalue::Use(Operand::Move(name)),
                    )),
                ],
                TerminatorKind::Return,
            )],
        );
        assert_code(program, E_MIR_OWNERSHIP);
    }

    #[test]
    fn branch_join_allows_remainder_drop_but_not_a_maybe_moved_read() {
        let (mut types, unit_ty, string_ty, holder_ty, _) = holder_string_types(None);
        let bool_ty = types.intern(MirTy::Bool);
        let name = Place::local(LocalId(1)).project(Projection::Field(0, string_ty));
        let make_program = |read_after_join: bool| {
            let mut join_statements = Vec::new();
            if read_after_join {
                join_statements.push(stmt(StatementKind::Assign(
                    Place::local(LocalId(3)),
                    Rvalue::Use(Operand::Move(name.clone())),
                )));
            }
            join_statements.push(stmt(StatementKind::Drop(Place::local(LocalId(1)))));
            function_program(
                types.clone(),
                2,
                vec![
                    local(0, unit_ty, true, false),
                    local(1, holder_ty, false, true),
                    local(2, bool_ty, true, false),
                    local(3, string_ty, false, true),
                ],
                vec![
                    block(
                        Vec::new(),
                        TerminatorKind::SwitchInt {
                            discr: Operand::Copy(Place::local(LocalId(2))),
                            targets: vec![(1, BlockId(1))],
                            otherwise: BlockId(2),
                        },
                    ),
                    block(
                        vec![stmt(StatementKind::Assign(
                            Place::local(LocalId(3)),
                            Rvalue::Use(Operand::Move(name.clone())),
                        ))],
                        TerminatorKind::Goto { target: BlockId(3) },
                    ),
                    block(Vec::new(), TerminatorKind::Goto { target: BlockId(3) }),
                    block(join_statements, TerminatorKind::Return),
                ],
            )
        };
        verify_mir(make_program(false))
            .expect("conditional field moves must keep a valid conditional remainder drop");
        assert_code(make_program(true), E_MIR_OWNERSHIP);
    }

    #[test]
    fn rejects_partial_move_through_user_drop_container() {
        let (types, unit_ty, string_ty, holder_ty, _) = holder_string_types(Some(MirFnId(0)));
        let name = Place::local(LocalId(1)).project(Projection::Field(0, string_ty));
        let program = function_program(
            types,
            1,
            vec![
                local(0, unit_ty, true, false),
                local(1, holder_ty, false, true),
                local(2, string_ty, false, true),
            ],
            vec![block(
                vec![stmt(StatementKind::Assign(
                    Place::local(LocalId(2)),
                    Rvalue::Use(Operand::Move(name)),
                ))],
                TerminatorKind::Return,
            )],
        );
        assert_code(program, E_MIR_UNSUPPORTED);
    }

    #[test]
    fn rejects_move_through_dereference() {
        let (mut types, unit_ty, string_ty, holder_ty, _) = holder_string_types(None);
        let ref_holder_ty = types.intern(MirTy::Ref(holder_ty));
        let moved_name = Place::local(LocalId(1))
            .project(Projection::Deref)
            .project(Projection::Field(0, string_ty));
        let program = function_program(
            types,
            1,
            vec![
                local(0, unit_ty, true, false),
                local(1, ref_holder_ty, true, false),
                local(2, string_ty, false, true),
            ],
            vec![block(
                vec![stmt(StatementKind::Assign(
                    Place::local(LocalId(2)),
                    Rvalue::Use(Operand::Move(moved_name)),
                ))],
                TerminatorKind::Return,
            )],
        );
        assert_code(program, E_MIR_OWNERSHIP);
    }

    #[test]
    fn accepts_write_reinitializing_a_moved_static_field() {
        // ADR-0048 Decision 2, full overwrite case: the write place is
        // identical to the consumed path, so the write reinitializes it.
        let (types, unit_ty, string_ty, holder_ty, _) = holder_string_types(None);
        let name = Place::local(LocalId(1)).project(Projection::Field(0, string_ty));
        let replacement = Place::local(LocalId(2));
        let program = function_program(
            types,
            2,
            vec![
                local(0, unit_ty, true, false),
                local(1, holder_ty, false, true),
                local(2, string_ty, false, true),
                local(3, string_ty, false, true),
            ],
            vec![block(
                vec![
                    stmt(StatementKind::Assign(
                        Place::local(LocalId(3)),
                        Rvalue::Use(Operand::Move(name.clone())),
                    )),
                    stmt(StatementKind::Drop(name.clone())),
                    stmt(StatementKind::Assign(
                        name,
                        Rvalue::Use(Operand::Move(replacement)),
                    )),
                ],
                TerminatorKind::Return,
            )],
        );
        verify_mir(program)
            .expect("a static-field write identical to the consumed path reinitializes it");
    }

    #[test]
    fn accepts_immediate_drop_then_reassign_through_mutref() {
        let (mut types, unit_ty, string_ty, _, _) = holder_string_types(None);
        let mut_string_ty = types.intern(MirTy::MutRef(string_ty));
        let target = Place::local(LocalId(1)).project(Projection::Deref);
        let program = function_program(
            types,
            2,
            vec![
                local(0, unit_ty, true, false),
                local(1, mut_string_ty, true, false),
                local(2, string_ty, false, true),
            ],
            vec![block(
                vec![
                    stmt(StatementKind::Drop(target.clone())),
                    stmt(StatementKind::Assign(
                        target,
                        Rvalue::Use(Operand::Move(Place::local(LocalId(2)))),
                    )),
                ],
                TerminatorKind::Return,
            )],
        );
        verify_mir(program).expect("an exact Drop/Assign pair through MutRef is supported");
    }

    #[test]
    fn rejects_projected_reassignment_without_preceding_drop() {
        let (types, unit_ty, string_ty, holder_ty, _) = holder_string_types(None);
        let name = Place::local(LocalId(1)).project(Projection::Field(0, string_ty));
        let program = function_program(
            types,
            2,
            vec![
                local(0, unit_ty, true, false),
                local(1, holder_ty, false, true),
                local(2, string_ty, false, true),
            ],
            vec![block(
                vec![stmt(StatementKind::Assign(
                    name,
                    Rvalue::Use(Operand::Move(Place::local(LocalId(2)))),
                ))],
                TerminatorKind::Return,
            )],
        );
        assert_code(program, E_MIR_OWNERSHIP);
    }

    #[test]
    fn rejects_reassignment_into_uninitialized_projected_root() {
        let (types, unit_ty, string_ty, holder_ty, _) = holder_string_types(None);
        let name = Place::local(LocalId(2)).project(Projection::Field(0, string_ty));
        let program = function_program(
            types,
            1,
            vec![
                local(0, unit_ty, true, false),
                local(1, string_ty, false, true),
                local(2, holder_ty, false, true),
            ],
            vec![block(
                vec![stmt(StatementKind::Assign(
                    name,
                    Rvalue::Use(Operand::Move(Place::local(LocalId(1)))),
                ))],
                TerminatorKind::Return,
            )],
        );
        assert_code(program, E_MIR_OWNERSHIP);
    }

    #[test]
    fn rejects_nonadjacent_drop_before_projected_reassignment() {
        let (types, unit_ty, string_ty, holder_ty, _) = holder_string_types(None);
        let name = Place::local(LocalId(1)).project(Projection::Field(0, string_ty));
        let program = function_program(
            types,
            2,
            vec![
                local(0, unit_ty, true, false),
                local(1, holder_ty, false, true),
                local(2, string_ty, false, true),
            ],
            vec![block(
                vec![
                    stmt(StatementKind::Drop(name.clone())),
                    stmt(StatementKind::Nop),
                    stmt(StatementKind::Assign(
                        name,
                        Rvalue::Use(Operand::Move(Place::local(LocalId(2)))),
                    )),
                ],
                TerminatorKind::Return,
            )],
        );
        assert_code(program, E_MIR_OWNERSHIP);
    }

    #[test]
    fn accepts_drop_and_reassignment_of_a_moved_static_field() {
        // ADR-0048 Decision 2/4: the drop of an identical moved path is a
        // flag-aware remainder drop (no old value is destroyed), and the
        // following write reinitializes the path.
        let (types, unit_ty, string_ty, holder_ty, _) = holder_string_types(None);
        let name = Place::local(LocalId(1)).project(Projection::Field(0, string_ty));
        let program = function_program(
            types,
            3,
            vec![
                local(0, unit_ty, true, false),
                local(1, holder_ty, false, true),
                local(2, string_ty, false, true),
                local(3, string_ty, false, true),
            ],
            vec![block(
                vec![
                    stmt(StatementKind::Assign(
                        Place::local(LocalId(2)),
                        Rvalue::Use(Operand::Move(name.clone())),
                    )),
                    stmt(StatementKind::Drop(name.clone())),
                    stmt(StatementKind::Assign(
                        name,
                        Rvalue::Use(Operand::Move(Place::local(LocalId(3)))),
                    )),
                ],
                TerminatorKind::Return,
            )],
        );
        verify_mir(program)
            .expect("the P1.2 drop/reassign pair is accepted for an identical moved path");
    }

    #[test]
    fn rejects_drop_bearing_dynamic_index_reassignment() {
        let mut types = MirTypeArena::new();
        let unit_ty = types.intern(MirTy::Unit);
        let string_ty = types.intern(MirTy::String);
        let vec_ty = types.intern(MirTy::Vec(string_ty));
        let usize_ty = types.intern(MirTy::Usize);
        let indexed = Place::local(LocalId(1)).project(Projection::Index(LocalId(2)));
        let program = function_program(
            types,
            3,
            vec![
                local(0, unit_ty, true, false),
                local(1, vec_ty, false, true),
                local(2, usize_ty, true, false),
                local(3, string_ty, false, true),
            ],
            vec![block(
                vec![stmt(StatementKind::Assign(
                    indexed,
                    Rvalue::Use(Operand::Move(Place::local(LocalId(3)))),
                ))],
                TerminatorKind::Return,
            )],
        );
        assert_code(program, E_MIR_UNSUPPORTED);
    }

    #[test]
    fn rejects_enum_payload_reassignment() {
        let (types, unit_ty, string_ty, _, _, option_ty) = option_string_types();
        let u32_ty = find_prim(&types, &MirTy::U32).expect("U32 type");
        let payload = Place::local(LocalId(1)).project(Projection::VariantField {
            variant: 1,
            field: 0,
            ty: string_ty,
        });
        let program = function_program(
            types,
            2,
            vec![
                local(0, unit_ty, true, false),
                local(1, option_ty, false, true),
                local(2, string_ty, false, true),
                local(3, u32_ty, true, false),
            ],
            vec![
                block(
                    vec![stmt(StatementKind::Assign(
                        Place::local(LocalId(3)),
                        Rvalue::Discriminant(Place::local(LocalId(1))),
                    ))],
                    TerminatorKind::SwitchInt {
                        discr: Operand::Copy(Place::local(LocalId(3))),
                        targets: vec![(1, BlockId(1))],
                        otherwise: BlockId(2),
                    },
                ),
                block(
                    vec![stmt(StatementKind::Assign(
                        payload,
                        Rvalue::Use(Operand::Move(Place::local(LocalId(2)))),
                    ))],
                    TerminatorKind::Return,
                ),
                block(Vec::new(), TerminatorKind::Return),
            ],
        );
        assert_code(program, E_MIR_UNSUPPORTED);
    }

    #[test]
    fn rejects_box_dereference_reassignment_outside_mutref_scope() {
        let mut types = MirTypeArena::new();
        let unit_ty = types.intern(MirTy::Unit);
        let string_ty = types.intern(MirTy::String);
        let box_ty = types.intern(MirTy::Box(string_ty));
        let pointee = Place::local(LocalId(1)).project(Projection::Deref);
        let program = function_program(
            types,
            2,
            vec![
                local(0, unit_ty, true, false),
                local(1, box_ty, false, true),
                local(2, string_ty, false, true),
            ],
            vec![block(
                vec![stmt(StatementKind::Assign(
                    pointee,
                    Rvalue::Use(Operand::Move(Place::local(LocalId(2)))),
                ))],
                TerminatorKind::Return,
            )],
        );
        assert_code(program, E_MIR_UNSUPPORTED);
    }

    #[test]
    fn accepts_drop_free_vec_for_iteration_index_move() {
        let mut types = MirTypeArena::new();
        let unit_ty = types.intern(MirTy::Unit);
        let usize_ty = types.intern(MirTy::Usize);
        let bool_ty = types.intern(MirTy::Bool);
        let node_id = AdtId(0);
        types.adts.push(AdtDef {
            id: node_id,
            source_def: None,
            type_args: Vec::new(),
            display_name: "Node".into(),
            c_name: "nx_test_node".into(),
            kind: AdtKind::Struct,
            role: AdtRole::Opaque,
            fields: Vec::new(),
            variants: Vec::new(),
            is_copy: false,
            repr_c: false,
            drop_fn: None,
            span: Span::default(),
        });
        let node_ty = types.intern(MirTy::Adt(node_id));
        let vec_ty = types.intern(MirTy::Vec(node_ty));
        let index = LocalId(2);
        let root = Place::local(LocalId(1));
        let indexed_node = root.clone().project(Projection::Index(index));
        let program = function_program(
            types,
            1,
            vec![
                local(0, unit_ty, true, false),
                local(1, vec_ty, false, true),
                local(2, usize_ty, true, false),
                local(3, usize_ty, true, false),
                local(4, bool_ty, true, false),
                local(5, node_ty, false, false),
            ],
            vec![
                block(
                    vec![
                        stmt(StatementKind::Assign(
                            Place::local(index),
                            Rvalue::Use(Operand::Constant(MirConst {
                                ty: usize_ty,
                                value: MirConstVal::Int(0),
                            })),
                        )),
                        stmt(StatementKind::Assign(
                            Place::local(LocalId(3)),
                            Rvalue::Len(root.clone()),
                        )),
                    ],
                    TerminatorKind::Goto { target: BlockId(1) },
                ),
                block(
                    vec![stmt(StatementKind::Assign(
                        Place::local(LocalId(4)),
                        Rvalue::BinaryOp(
                            MirBinaryOp::Lt,
                            Operand::Copy(Place::local(index)),
                            Operand::Copy(Place::local(LocalId(3))),
                        ),
                    ))],
                    TerminatorKind::SwitchInt {
                        discr: Operand::Copy(Place::local(LocalId(4))),
                        targets: vec![(1, BlockId(2))],
                        otherwise: BlockId(3),
                    },
                ),
                block(
                    vec![stmt(StatementKind::Assign(
                        Place::local(LocalId(5)),
                        Rvalue::Use(Operand::Move(indexed_node)),
                    ))],
                    TerminatorKind::Goto { target: BlockId(4) },
                ),
                block(
                    vec![
                        stmt(StatementKind::Drop(root)),
                        stmt(StatementKind::Assign(
                            Place::local(LocalId(0)),
                            Rvalue::Use(Operand::Constant(MirConst {
                                ty: unit_ty,
                                value: MirConstVal::Unit,
                            })),
                        )),
                    ],
                    TerminatorKind::Return,
                ),
                block(
                    vec![stmt(StatementKind::Assign(
                        Place::local(index),
                        Rvalue::BinaryOp(
                            MirBinaryOp::Add,
                            Operand::Copy(Place::local(index)),
                            Operand::Constant(MirConst {
                                ty: usize_ty,
                                value: MirConstVal::Int(1),
                            }),
                        ),
                    ))],
                    TerminatorKind::Goto { target: BlockId(1) },
                ),
            ],
        );
        verify_mir(program)
            .expect("canonical Vec iteration over a drop-free element remains supported");
    }

    #[test]
    fn rejects_partial_move_through_dynamic_index() {
        let mut types = MirTypeArena::new();
        let unit_ty = types.intern(MirTy::Unit);
        let string_ty = types.intern(MirTy::String);
        let vec_ty = types.intern(MirTy::Vec(string_ty));
        let usize_ty = types.intern(MirTy::Usize);
        let place = Place::local(LocalId(1)).project(Projection::Index(LocalId(2)));
        let program = function_program(
            types,
            2,
            vec![
                local(0, unit_ty, true, false),
                local(1, vec_ty, false, true),
                local(2, usize_ty, true, false),
                local(3, string_ty, false, true),
            ],
            vec![block(
                vec![stmt(StatementKind::Assign(
                    Place::local(LocalId(3)),
                    Rvalue::Use(Operand::Move(place)),
                ))],
                TerminatorKind::Return,
            )],
        );
        assert_code(program, E_MIR_UNSUPPORTED);
    }

    fn nested_holder_types() -> (
        MirTypeArena,
        MirTyId,
        MirTyId,
        MirTyId,
        MirTyId,
        AdtId,
        AdtId,
    ) {
        let mut types = MirTypeArena::new();
        let unit_ty = types.intern(MirTy::Unit);
        let string_ty = types.intern(MirTy::String);
        let inner_id = AdtId(0);
        types.adts.push(AdtDef {
            id: inner_id,
            source_def: None,
            type_args: Vec::new(),
            display_name: "Inner".into(),
            c_name: "nx_test_inner".into(),
            kind: AdtKind::Struct,
            role: AdtRole::User,
            fields: vec![
                AdtField {
                    name: "first".into(),
                    ty: string_ty,
                },
                AdtField {
                    name: "second".into(),
                    ty: string_ty,
                },
            ],
            variants: Vec::new(),
            is_copy: false,
            repr_c: false,
            drop_fn: None,
            span: Span::default(),
        });
        let inner_ty = types.intern(MirTy::Adt(inner_id));
        let nested_id = AdtId(1);
        types.adts.push(AdtDef {
            id: nested_id,
            source_def: None,
            type_args: Vec::new(),
            display_name: "Nested".into(),
            c_name: "nx_test_nested".into(),
            kind: AdtKind::Struct,
            role: AdtRole::User,
            fields: vec![
                AdtField {
                    name: "inner".into(),
                    ty: inner_ty,
                },
                AdtField {
                    name: "tail".into(),
                    ty: string_ty,
                },
            ],
            variants: Vec::new(),
            is_copy: false,
            repr_c: false,
            drop_fn: None,
            span: Span::default(),
        });
        let nested_ty = types.intern(MirTy::Adt(nested_id));
        (
            types, unit_ty, string_ty, inner_ty, nested_ty, inner_id, nested_id,
        )
    }

    #[test]
    fn accepts_whole_local_overwrite_after_partial_move() {
        // ADR-0048 Decision 2, full overwrite case: a whole-local root
        // write covers every consumed path of that local.
        let (types, unit_ty, string_ty, holder_ty, holder_id) = holder_string_types(None);
        let holder = Place::local(LocalId(1));
        let name = holder.clone().project(Projection::Field(0, string_ty));
        let program = function_program(
            types,
            4,
            vec![
                local(0, unit_ty, true, false),
                local(1, holder_ty, false, true),
                local(2, string_ty, false, true),
                local(3, string_ty, false, true),
                local(4, string_ty, false, true),
            ],
            vec![block(
                vec![
                    stmt(StatementKind::Assign(
                        Place::local(LocalId(2)),
                        Rvalue::Use(Operand::Move(name)),
                    )),
                    stmt(StatementKind::Drop(holder.clone())),
                    stmt(StatementKind::Assign(
                        holder,
                        Rvalue::Aggregate(
                            AggregateKind::Struct(holder_id),
                            vec![
                                Operand::Move(Place::local(LocalId(3))),
                                Operand::Move(Place::local(LocalId(4))),
                            ],
                        ),
                    )),
                ],
                TerminatorKind::Return,
            )],
        );
        verify_mir(program).expect("a whole-local root write after a partial move is accepted");
    }

    #[test]
    fn accepts_second_move_after_identical_path_reinitialization() {
        // ADR-0048 Decision 2: after the consumed path is reinitialized,
        // the path is initialized again and can be moved out once more.
        let (types, unit_ty, string_ty, holder_ty, _) = holder_string_types(None);
        let name = Place::local(LocalId(1)).project(Projection::Field(0, string_ty));
        let program = function_program(
            types,
            4,
            vec![
                local(0, unit_ty, true, false),
                local(1, holder_ty, false, true),
                local(2, string_ty, false, true),
                local(3, string_ty, false, true),
                local(4, string_ty, false, true),
            ],
            vec![block(
                vec![
                    stmt(StatementKind::Assign(
                        Place::local(LocalId(2)),
                        Rvalue::Use(Operand::Move(name.clone())),
                    )),
                    stmt(StatementKind::Drop(name.clone())),
                    stmt(StatementKind::Assign(
                        name.clone(),
                        Rvalue::Use(Operand::Move(Place::local(LocalId(3)))),
                    )),
                    stmt(StatementKind::Assign(
                        Place::local(LocalId(4)),
                        Rvalue::Use(Operand::Move(name)),
                    )),
                ],
                TerminatorKind::Return,
            )],
        );
        verify_mir(program).expect("a reinitialized path may be moved out again");
    }

    #[test]
    fn accepts_write_to_disjoint_sibling_after_partial_move() {
        // ADR-0048 Decision 2: a write to a sibling that never overlapped
        // the moved path is accepted (the P1.2 pair still applies).
        let (types, unit_ty, string_ty, holder_ty, _) = holder_string_types(None);
        let name = Place::local(LocalId(1)).project(Projection::Field(0, string_ty));
        let remainder = Place::local(LocalId(1)).project(Projection::Field(1, string_ty));
        let program = function_program(
            types,
            3,
            vec![
                local(0, unit_ty, true, false),
                local(1, holder_ty, false, true),
                local(2, string_ty, false, true),
                local(3, string_ty, false, true),
            ],
            vec![block(
                vec![
                    stmt(StatementKind::Assign(
                        Place::local(LocalId(2)),
                        Rvalue::Use(Operand::Move(name)),
                    )),
                    stmt(StatementKind::Drop(remainder.clone())),
                    stmt(StatementKind::Assign(
                        remainder,
                        Rvalue::Use(Operand::Move(Place::local(LocalId(3)))),
                    )),
                ],
                TerminatorKind::Return,
            )],
        );
        verify_mir(program).expect("writes to disjoint siblings of a moved path are accepted");
    }

    #[test]
    fn rejects_write_into_moved_composite_subtree() {
        // ADR-0048 Decision 2, partial overlap case: the write place is
        // strictly inside a consumed path without covering it.
        let (types, unit_ty, string_ty, inner_ty, nested_ty, _, _) = nested_holder_types();
        let root = Place::local(LocalId(1));
        let inner = root.clone().project(Projection::Field(0, inner_ty));
        let inner_first = inner.clone().project(Projection::Field(0, string_ty));
        let program = function_program(
            types,
            3,
            vec![
                local(0, unit_ty, true, false),
                local(1, nested_ty, false, true),
                local(2, inner_ty, false, true),
                local(3, string_ty, false, true),
            ],
            vec![block(
                vec![
                    stmt(StatementKind::Assign(
                        Place::local(LocalId(2)),
                        Rvalue::Use(Operand::Move(inner)),
                    )),
                    stmt(StatementKind::Assign(
                        inner_first,
                        Rvalue::Use(Operand::Move(Place::local(LocalId(3)))),
                    )),
                ],
                TerminatorKind::Return,
            )],
        );
        assert_code(program, E_MIR_OWNERSHIP);
    }

    #[test]
    fn rejects_strict_prefix_projected_write_of_a_moved_leaf() {
        // ADR-0048 Decision 2, partial overlap case: writing a composite
        // value whose leaf was moved is rejected unchanged.
        let (types, unit_ty, string_ty, inner_ty, nested_ty, inner_id, _) = nested_holder_types();
        let root = Place::local(LocalId(1));
        let inner = root.clone().project(Projection::Field(0, inner_ty));
        let inner_first = inner.clone().project(Projection::Field(0, string_ty));
        let program = function_program(
            types,
            4,
            vec![
                local(0, unit_ty, true, false),
                local(1, nested_ty, false, true),
                local(2, string_ty, false, true),
                local(3, string_ty, false, true),
                local(4, string_ty, false, true),
            ],
            vec![block(
                vec![
                    stmt(StatementKind::Assign(
                        Place::local(LocalId(2)),
                        Rvalue::Use(Operand::Move(inner_first)),
                    )),
                    stmt(StatementKind::Drop(inner.clone())),
                    stmt(StatementKind::Assign(
                        inner,
                        Rvalue::Aggregate(
                            AggregateKind::Struct(inner_id),
                            vec![
                                Operand::Move(Place::local(LocalId(3))),
                                Operand::Move(Place::local(LocalId(4))),
                            ],
                        ),
                    )),
                ],
                TerminatorKind::Return,
            )],
        );
        assert_code(program, E_MIR_OWNERSHIP);
    }

    #[test]
    fn rejects_write_overlapping_a_moved_path_through_a_user_drop_container() {
        // ADR-0048 Decision 1: strict aggregate containers with a
        // user-defined `Drop` are outside the reinitialization shape set;
        // the covered-path rule must not accept them.
        let (types, unit_ty, string_ty, holder_ty, _) = holder_string_types(Some(MirFnId(0)));
        let name = Place::local(LocalId(1)).project(Projection::Field(0, string_ty));
        let program = function_program(
            types,
            3,
            vec![
                local(0, unit_ty, true, false),
                local(1, holder_ty, false, true),
                local(2, string_ty, false, true),
                local(3, string_ty, false, true),
            ],
            vec![block(
                vec![
                    stmt(StatementKind::Assign(
                        Place::local(LocalId(2)),
                        Rvalue::Use(Operand::Move(name.clone())),
                    )),
                    stmt(StatementKind::Drop(name.clone())),
                    stmt(StatementKind::Assign(
                        name,
                        Rvalue::Use(Operand::Move(Place::local(LocalId(3)))),
                    )),
                ],
                TerminatorKind::Return,
            )],
        );
        assert_code(program, E_MIR_OWNERSHIP);
    }

    #[test]
    fn rejects_branch_join_when_only_one_edge_reinitializes() {
        // ADR-0048 Decision 5: a path reinitialized on one edge and still
        // consumed on the other remains consumed at the join.
        let (mut types, unit_ty, string_ty, holder_ty, _) = holder_string_types(None);
        let bool_ty = types.intern(MirTy::Bool);
        let name = Place::local(LocalId(1)).project(Projection::Field(0, string_ty));
        let program = function_program(
            types,
            5,
            vec![
                local(0, unit_ty, true, false),
                local(1, holder_ty, false, true),
                local(2, bool_ty, true, false),
                local(3, string_ty, false, true),
                local(4, string_ty, false, true),
                local(5, string_ty, false, true),
            ],
            vec![
                block(
                    vec![stmt(StatementKind::Assign(
                        Place::local(LocalId(3)),
                        Rvalue::Use(Operand::Move(name.clone())),
                    ))],
                    TerminatorKind::SwitchInt {
                        discr: Operand::Copy(Place::local(LocalId(2))),
                        targets: vec![(1, BlockId(1))],
                        otherwise: BlockId(2),
                    },
                ),
                block(
                    vec![
                        stmt(StatementKind::Drop(name.clone())),
                        stmt(StatementKind::Assign(
                            name.clone(),
                            Rvalue::Use(Operand::Move(Place::local(LocalId(4)))),
                        )),
                    ],
                    TerminatorKind::Goto { target: BlockId(3) },
                ),
                block(Vec::new(), TerminatorKind::Goto { target: BlockId(3) }),
                block(
                    vec![stmt(StatementKind::Assign(
                        Place::local(LocalId(5)),
                        Rvalue::Use(Operand::Move(name)),
                    ))],
                    TerminatorKind::Return,
                ),
            ],
        );
        assert_code(program, E_MIR_OWNERSHIP);
    }

    #[test]
    fn accepts_branch_join_when_both_edges_reinitialize() {
        // ADR-0048 Decision 5: when every incoming edge reinitializes the
        // path, the path is initialized at the join.
        let (mut types, unit_ty, string_ty, holder_ty, _) = holder_string_types(None);
        let bool_ty = types.intern(MirTy::Bool);
        let name = Place::local(LocalId(1)).project(Projection::Field(0, string_ty));
        let program = function_program(
            types,
            6,
            vec![
                local(0, unit_ty, true, false),
                local(1, holder_ty, false, true),
                local(2, bool_ty, true, false),
                local(3, string_ty, false, true),
                local(4, string_ty, false, true),
                local(5, string_ty, false, true),
                local(6, string_ty, false, true),
            ],
            vec![
                block(
                    vec![stmt(StatementKind::Assign(
                        Place::local(LocalId(3)),
                        Rvalue::Use(Operand::Move(name.clone())),
                    ))],
                    TerminatorKind::SwitchInt {
                        discr: Operand::Copy(Place::local(LocalId(2))),
                        targets: vec![(1, BlockId(1))],
                        otherwise: BlockId(2),
                    },
                ),
                block(
                    vec![
                        stmt(StatementKind::Drop(name.clone())),
                        stmt(StatementKind::Assign(
                            name.clone(),
                            Rvalue::Use(Operand::Move(Place::local(LocalId(4)))),
                        )),
                    ],
                    TerminatorKind::Goto { target: BlockId(3) },
                ),
                block(
                    vec![
                        stmt(StatementKind::Drop(name.clone())),
                        stmt(StatementKind::Assign(
                            name.clone(),
                            Rvalue::Use(Operand::Move(Place::local(LocalId(5)))),
                        )),
                    ],
                    TerminatorKind::Goto { target: BlockId(3) },
                ),
                block(
                    vec![stmt(StatementKind::Assign(
                        Place::local(LocalId(6)),
                        Rvalue::Use(Operand::Move(name)),
                    ))],
                    TerminatorKind::Return,
                ),
            ],
        );
        verify_mir(program).expect("both edges reinitializing the path initialize it at the join");
    }

    fn closure_capture_holder_types(
        drop_fn: Option<MirFnId>,
    ) -> (MirTypeArena, MirTyId, MirTyId, MirTyId, MirTyId, AdtId) {
        let (mut types, unit_ty, string_ty, holder_ty, holder_id) = holder_string_types(drop_fn);
        let closure_id = ClosureId(0);
        types.closures.push(ClosureDef {
            id: closure_id,
            env_fields: vec![ClosureField {
                name: "c0".into(),
                ty: holder_ty,
            }],
            param_tys: Vec::new(),
            ret_ty: unit_ty,
            call_fn: MirFnId(0),
            span: Span::default(),
        });
        let closure_ty = types.intern(MirTy::Closure(closure_id));
        let env_ty = types.intern(MirTy::MutRef(closure_ty));
        (types, unit_ty, string_ty, holder_ty, env_ty, holder_id)
    }

    fn capture_root(env: &Place, holder_ty: MirTyId) -> Place {
        env.clone()
            .project(Projection::Deref)
            .project(Projection::Field(0, holder_ty))
    }

    #[test]
    fn accepts_capture_sibling_moves_and_complete_capture_remainder_drop() {
        let (types, unit_ty, string_ty, holder_ty, env_ty, _) = closure_capture_holder_types(None);
        let env = Place::local(LocalId(1));
        let capture = capture_root(&env, holder_ty);
        let name = capture.clone().project(Projection::Field(0, string_ty));
        let remainder = capture.clone().project(Projection::Field(1, string_ty));
        let program = function_program(
            types,
            1,
            vec![
                local(0, unit_ty, true, false),
                local(1, env_ty, false, true),
                local(2, string_ty, false, true),
                local(3, string_ty, false, true),
            ],
            vec![block(
                vec![
                    stmt(StatementKind::Assign(
                        Place::local(LocalId(2)),
                        Rvalue::Use(Operand::Move(name)),
                    )),
                    stmt(StatementKind::Assign(
                        Place::local(LocalId(3)),
                        Rvalue::Use(Operand::Move(remainder)),
                    )),
                    stmt(StatementKind::Drop(capture)),
                ],
                TerminatorKind::Return,
            )],
        );
        verify_mir(program).expect("disjoint capture-field moves leave a valid remainder drop");
    }

    #[test]
    fn rejects_capture_read_after_moved_field() {
        let (types, unit_ty, string_ty, holder_ty, env_ty, _) = closure_capture_holder_types(None);
        let env = Place::local(LocalId(1));
        let capture = capture_root(&env, holder_ty);
        let name = capture.project(Projection::Field(0, string_ty));
        let program = function_program(
            types,
            1,
            vec![
                local(0, unit_ty, true, false),
                local(1, env_ty, false, true),
                local(2, string_ty, false, true),
                local(3, string_ty, false, true),
            ],
            vec![block(
                vec![
                    stmt(StatementKind::Assign(
                        Place::local(LocalId(2)),
                        Rvalue::Use(Operand::Move(name.clone())),
                    )),
                    stmt(StatementKind::Assign(
                        Place::local(LocalId(3)),
                        Rvalue::Use(Operand::Copy(name)),
                    )),
                ],
                TerminatorKind::Return,
            )],
        );
        assert_code(program, E_MIR_OWNERSHIP);
    }

    #[test]
    fn accepts_capture_leaf_reinitialization_after_drop() {
        let (types, unit_ty, string_ty, holder_ty, env_ty, _) = closure_capture_holder_types(None);
        let env = Place::local(LocalId(1));
        let capture = capture_root(&env, holder_ty);
        let name = capture.project(Projection::Field(0, string_ty));
        let program = function_program(
            types,
            2,
            vec![
                local(0, unit_ty, true, false),
                local(1, env_ty, false, true),
                local(2, string_ty, false, true),
                local(3, string_ty, false, true),
                local(4, string_ty, false, true),
            ],
            vec![block(
                vec![
                    stmt(StatementKind::Assign(
                        Place::local(LocalId(3)),
                        Rvalue::Use(Operand::Move(name.clone())),
                    )),
                    stmt(StatementKind::Drop(name.clone())),
                    stmt(StatementKind::Assign(
                        name.clone(),
                        Rvalue::Use(Operand::Move(Place::local(LocalId(2)))),
                    )),
                    stmt(StatementKind::Assign(
                        Place::local(LocalId(4)),
                        Rvalue::Use(Operand::Move(name)),
                    )),
                ],
                TerminatorKind::Return,
            )],
        );
        verify_mir(program).expect("ADR-0048 reinitialization covers a capture leaf");
    }

    #[test]
    fn rejects_capture_branch_join_when_only_one_edge_reinitializes() {
        let (mut types, unit_ty, string_ty, holder_ty, env_ty, _) =
            closure_capture_holder_types(None);
        let bool_ty = types.intern(MirTy::Bool);
        let env = Place::local(LocalId(1));
        let capture = capture_root(&env, holder_ty);
        let name = capture.project(Projection::Field(0, string_ty));
        let program = function_program(
            types,
            5,
            vec![
                local(0, unit_ty, true, false),
                local(1, env_ty, false, true),
                local(2, bool_ty, true, false),
                local(3, string_ty, false, true),
                local(4, string_ty, false, true),
                local(5, string_ty, false, true),
                local(6, string_ty, false, true),
            ],
            vec![
                block(
                    vec![stmt(StatementKind::Assign(
                        Place::local(LocalId(3)),
                        Rvalue::Use(Operand::Move(name.clone())),
                    ))],
                    TerminatorKind::SwitchInt {
                        discr: Operand::Copy(Place::local(LocalId(2))),
                        targets: vec![(1, BlockId(1))],
                        otherwise: BlockId(2),
                    },
                ),
                block(
                    vec![
                        stmt(StatementKind::Drop(name.clone())),
                        stmt(StatementKind::Assign(
                            name.clone(),
                            Rvalue::Use(Operand::Move(Place::local(LocalId(4)))),
                        )),
                    ],
                    TerminatorKind::Goto { target: BlockId(3) },
                ),
                block(Vec::new(), TerminatorKind::Goto { target: BlockId(3) }),
                block(
                    vec![stmt(StatementKind::Assign(
                        Place::local(LocalId(6)),
                        Rvalue::Use(Operand::Move(name)),
                    ))],
                    TerminatorKind::Return,
                ),
            ],
        );
        assert_code(program, E_MIR_OWNERSHIP);
    }

    #[test]
    fn accepts_capture_branch_join_when_both_edges_reinitialize() {
        let (mut types, unit_ty, string_ty, holder_ty, env_ty, _) =
            closure_capture_holder_types(None);
        let bool_ty = types.intern(MirTy::Bool);
        let env = Place::local(LocalId(1));
        let capture = capture_root(&env, holder_ty);
        let name = capture.project(Projection::Field(0, string_ty));
        let program = function_program(
            types,
            5,
            vec![
                local(0, unit_ty, true, false),
                local(1, env_ty, false, true),
                local(2, bool_ty, true, false),
                local(3, string_ty, false, true),
                local(4, string_ty, false, true),
                local(5, string_ty, false, true),
                local(6, string_ty, false, true),
            ],
            vec![
                block(
                    vec![stmt(StatementKind::Assign(
                        Place::local(LocalId(3)),
                        Rvalue::Use(Operand::Move(name.clone())),
                    ))],
                    TerminatorKind::SwitchInt {
                        discr: Operand::Copy(Place::local(LocalId(2))),
                        targets: vec![(1, BlockId(1))],
                        otherwise: BlockId(2),
                    },
                ),
                block(
                    vec![
                        stmt(StatementKind::Drop(name.clone())),
                        stmt(StatementKind::Assign(
                            name.clone(),
                            Rvalue::Use(Operand::Move(Place::local(LocalId(4)))),
                        )),
                    ],
                    TerminatorKind::Goto { target: BlockId(3) },
                ),
                block(
                    vec![
                        stmt(StatementKind::Drop(name.clone())),
                        stmt(StatementKind::Assign(
                            name.clone(),
                            Rvalue::Use(Operand::Move(Place::local(LocalId(5)))),
                        )),
                    ],
                    TerminatorKind::Goto { target: BlockId(3) },
                ),
                block(
                    vec![stmt(StatementKind::Assign(
                        Place::local(LocalId(6)),
                        Rvalue::Use(Operand::Move(name)),
                    ))],
                    TerminatorKind::Return,
                ),
            ],
        );
        verify_mir(program)
            .expect("both edges reinitializing a capture leaf initialize it at the join");
    }
}
