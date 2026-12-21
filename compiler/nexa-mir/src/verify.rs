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
fn places_may_overlap(left: &Place, right: &Place) -> bool {
    if left.local != right.local {
        return false;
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
    state.active_variants.retain(|place, _| place.local != local);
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
    state.active_variants.retain(|known, _| {
        known.local != source.local
            || !place_is_prefix(&source, known)
    });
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

fn check_place_path_access(
    place: &Place,
    span: Span,
    state: &FlowState,
    mut diags: Option<&mut Diagnostics>,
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

    if let Some(moved) = state
        .consumed_paths
        .iter()
        .find(|moved| places_may_overlap(moved, place))
    {
        if let Some(d) = diags.as_mut() {
            if place_has_dynamic_or_deref(moved) || place_has_dynamic_or_deref(place) {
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
            Projection::VariantField {
                variant, field, ..
            } => out.push_str(&format!("::variant{variant}.{field}")),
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

fn projected_move_is_supported(place: &Place) -> bool {
    place_has_variant_field(place)
        && place.projections.iter().all(|projection| {
            matches!(projection, Projection::Field(..) | Projection::VariantField { .. })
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
            let path_valid = check_place_path_access(place, stmt.span, state, diags.as_deref_mut());
            if place_has_variant_field(place) && !projected_move_is_supported(place) {
                if let Some(d) = diags.as_mut() {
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
                    check_place_path_access(rp, stmt.span, state, diags.as_deref_mut());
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
                    check_place_path_access(rp, stmt.span, state, diags.as_deref_mut());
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

            // Now apply LHS write.
            step_write_place(types, f, place, stmt.span, new_origin, state, diags.as_deref_mut());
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
    check_place_path_access(place, span, state, diags.as_deref_mut());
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
    check_place_path_access(place, span, state, diags.as_deref_mut());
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
            } else if place_has_variant_field(place) && place_moves_out_of_reference(types, f, place) {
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
            diagnostics.as_slice().iter().any(|diagnostic| diagnostic.code == code),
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
                block(Vec::new(), TerminatorKind::SwitchInt {
                    discr: Operand::Copy(Place::local(LocalId(2))),
                    targets: vec![(1, BlockId(2))],
                    otherwise: BlockId(3),
                }),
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
}
