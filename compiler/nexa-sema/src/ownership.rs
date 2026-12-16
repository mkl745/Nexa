//! MVP ownership post-pass and copy/trait classification.
//!
//! The flow-sensitive move state is threaded through the body walk in
//! [`crate::check`]; this module runs after a function body has been fully
//! checked and consumes the recorded [`BorrowRecord`]/[`AwaitRecord`] data:
//!
//! - **E0402** conflicting borrows (shared vs. exclusive overlap), using
//!   last-use liveness: a borrow held by a binding is live until that
//!   binding's last access.
//! - **E0420** a live borrow crossing an `.await` point.
//! - **W0201** named `let` bindings whose `Result` value is never used.
//!
//! This is a deliberately scoped MVP (see `docs/compiler/
//! OWNERSHIP_IMPLEMENTATION.md`): no interprocedural analysis, no closure
//! escape analysis, and branch-local borrows are joined conservatively.

use std::collections::BTreeMap;

use crate::Analyzer;
use crate::check::FnChecker;
use crate::diag_codes as codes;
use crate::model::{AccessKind, BorrowRecord, Place, RetOrigin};
use crate::types::{DefId, Ty, TyId};

/// Whether a type is `Copy` (assignment/capture duplicates the value).
///
/// Primitives, references, function pointers, tuples/arrays of copies, and
/// nominal types with a `Copy` derive are copies. `String` and containers
/// are not.
pub(crate) fn is_copy(analyzer: &Analyzer<'_>, ty: TyId) -> bool {
    let types = &analyzer.model.types;
    match types.deep_resolved(ty) {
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
        | Ty::Str => true,
        Ty::Reference(_, _) | Ty::Pointer(_, _) | Ty::Function(_, _) => true,
        Ty::Tuple(elems) => elems.iter().all(|e| is_copy(analyzer, *e)),
        Ty::Array(elem, _) => is_copy(analyzer, elem),
        Ty::Infer(_) if types.is_int_infer(ty) || types.is_float_infer(ty) => true,
        Ty::Closure(_, _, _)
        | Ty::Slice(_)
        | Ty::Infer(_)
        | Ty::Param(_)
        | Ty::Future(_)
        | Ty::String
        | Ty::Foreign(_) => false,
        Ty::Struct(def, _) | Ty::Enum(def, _) => analyzer
            .model
            .defs
            .get(&def)
            .map(|d| d.derive_copy)
            .unwrap_or(false),
    }
}

/// Whether `ty` satisfies `trait_def`: builtin impls, user impls, or a
/// generic parameter bound in the current signature.
pub(crate) fn trait_satisfied(analyzer: &Analyzer<'_>, trait_def: DefId, ty: TyId) -> bool {
    let types = &analyzer.model.types;
    let resolved = types.resolve(ty);
    // Generic parameters are checked against the caller's bounds instead.
    if matches!(types.ty(resolved), Ty::Param(_)) {
        return true;
    }
    // Implicitly satisfied traits in the MVP.
    if trait_def == crate::builtins::TRAIT_SIZED
        || trait_def == crate::builtins::TRAIT_SEND
        || trait_def == crate::builtins::TRAIT_SYNC
        || trait_def == crate::builtins::TRAIT_DROP
    {
        return true;
    }
    if trait_def == crate::builtins::TRAIT_COPY {
        return is_copy(analyzer, resolved);
    }
    let deep = types.deep_resolved(resolved);
    // Builtin impl registry (primitives, String, str).
    if analyzer
        .builtins
        .trait_impls
        .iter()
        .any(|(t, subject)| *t == trait_def && types.deep_resolved(*subject) == deep)
    {
        return true;
    }
    // User impls: `impl Trait for Type`.
    analyzer.model.impls.iter().any(|imp| {
        imp.trait_ref
            .as_ref()
            .map(|(t, _)| *t == trait_def)
            .unwrap_or(false)
            && types.deep_resolved(imp.self_ty) == deep
    })
}

impl FnChecker<'_, '_> {
    /// Runs the post-body ownership checks.
    pub(crate) fn ownership_post_pass(&mut self) {
        self.check_borrow_conflicts();
        self.check_await_borrows();
        self.check_unused_result_lets();
        self.check_ambiguous_return();
    }

    /// E0402: a write/move overlapping a live borrow, or a read overlapping
    /// a live exclusive borrow.
    fn check_borrow_conflicts(&mut self) {
        let borrows = self.analysis.borrows.clone();
        let accesses = self.analysis.accesses.clone();
        let last_use = last_uses(&accesses);

        for access in &accesses {
            for borrow in &borrows {
                // Order: the borrow must be created before the access.
                if borrow.stmt > access.stmt
                    || (borrow.stmt == access.stmt && !borrow_created_before(borrow, access))
                {
                    continue;
                }
                if !places_overlap(&borrow.place, &access.place) {
                    continue;
                }
                // Liveness of the borrow at the access.
                let live = match borrow.holder {
                    Some(holder) => {
                        // Live until the holder's last use; a holder last
                        // used at this statement keeps it live through it.
                        last_use.get(&holder).copied().unwrap_or(borrow.stmt) >= access.stmt
                    }
                    None => {
                        // Temporary: only within the same statement.
                        borrow.stmt == access.stmt
                    }
                };
                if !live {
                    continue;
                }
                // Conflict classification.
                let conflict = match access.kind {
                    AccessKind::Move | AccessKind::Write => true,
                    AccessKind::Read | AccessKind::BorrowShared => borrow.mutable,
                    AccessKind::BorrowMut => true,
                };
                if !conflict {
                    continue;
                }
                // Same-place reborrow through the same holder is fine.
                if borrow.holder.is_some()
                    && borrow.place.root == access.place.root
                    && borrow.place.fields == access.place.fields
                    && matches!(access.kind, AccessKind::Read | AccessKind::BorrowShared)
                {
                    continue;
                }
                let borrow_kind = if borrow.mutable { "mutable" } else { "shared" };
                let access_kind = match access.kind {
                    AccessKind::Move => "moved",
                    AccessKind::Write => "written to",
                    AccessKind::Read => "read",
                    AccessKind::BorrowShared => "borrowed",
                    AccessKind::BorrowMut => "mutably borrowed",
                };
                self.emit(
                    codes::E0402,
                    nexa_diag::Stage::Borrow,
                    access.span,
                    format!(
                        "cannot {access_kind} `{}` while a {borrow_kind} borrow is live",
                        place_name(self.analyzer, &borrow.place)
                    ),
                    vec![(borrow.span, format!("{borrow_kind} borrow created here"))],
                    vec!["the borrow must end before this access (last use rules)".to_string()],
                );
            }
        }
    }

    /// E0420: a borrow held by a binding across an `.await` point.
    fn check_await_borrows(&mut self) {
        let borrows = self.analysis.borrows.clone();
        let accesses = self.analysis.accesses.clone();
        let awaits = self.analysis.awaits.clone();
        let last_use = last_uses(&accesses);

        for aw in &awaits {
            for borrow in &borrows {
                if borrow.stmt > aw.stmt {
                    continue;
                }
                let Some(holder) = borrow.holder else {
                    continue;
                };
                // Holder live at (or past) the await point.
                let holder_live = last_use.get(&holder).copied().unwrap_or(borrow.stmt) >= aw.stmt;
                if !holder_live {
                    continue;
                }
                // Borrow created before the await (same-statement transients
                // do not cross the suspension point).
                if borrow.stmt >= aw.stmt {
                    continue;
                }
                let kind = if borrow.mutable { "mutable" } else { "shared" };
                self.emit(
                    codes::E0420,
                    nexa_diag::Stage::Borrow,
                    aw.span,
                    format!(
                        "a {kind} borrow of `{}` is held across an `.await` point",
                        borrow.place.display()
                    ),
                    vec![(borrow.span, format!("{kind} borrow created here"))],
                    vec!["release or consume the borrowed value before awaiting".to_string()],
                );
            }
        }
    }

    /// W0201: named `let x = <Result>` bindings that are never read.
    fn check_unused_result_lets(&mut self) {
        let locals = self.analysis.local_types.clone();
        let accesses = self.analysis.accesses.clone();
        let declared_at = self.declared_at.clone();
        for (symbol, ty) in locals {
            let is_result = matches!(
                self.analyzer.model.types.deep_resolved(ty),
                Ty::Enum(def, _) if def == crate::builtins::DEF_RESULT
            );
            if !is_result {
                continue;
            }
            let Some(span) = declared_at.get(&symbol).copied() else {
                continue;
            };
            let used = accesses
                .iter()
                .any(|a| a.place.root == symbol && a.kind != AccessKind::Move);
            // A move into another binding still counts as a use of the
            // binding itself only through reads; moves alone mean the value
            // was consumed — that is a use for must-use purposes.
            let moved = accesses
                .iter()
                .any(|a| a.place.root == symbol && a.kind == AccessKind::Move);
            if !used && !moved {
                self.emit_warning(
                    codes::W0201,
                    nexa_diag::Stage::Type,
                    span,
                    "unused `Result` that must be used or explicitly discarded",
                    vec!["bind it with `let _ = ...` to discard intentionally".to_string()],
                );
            }
        }
    }

    /// E0411 (post): ambiguity recorded from return origins.
    fn check_ambiguous_return(&mut self) {
        // E0411 is emitted inline when the second distinct origin appears;
        // this hook exists so the analysis record is finalized.
        if matches!(self.analysis.ret_origin, Some(RetOrigin::Ambiguous(_, _))) {
            // already reported inline
        }
    }
}

/// Whether `borrow` was recorded before `access` in evaluation order
/// (records are pushed in evaluation order within a statement).
fn borrow_created_before(borrow: &BorrowRecord, access: &crate::model::AccessRecord) -> bool {
    // Both are in the same statement; compare span positions as a tie-break.
    // A borrow starting at the same offset as the access was created *by*
    // that access (e.g. the receiver read that triggers a method borrow),
    // so it is not "before" it.
    borrow.span.start.0 < access.span.start.0
}

/// Last statement index each root symbol is accessed in.
fn last_uses(accesses: &[crate::model::AccessRecord]) -> BTreeMap<crate::symbols::SymbolId, u32> {
    let mut out: BTreeMap<crate::symbols::SymbolId, u32> = BTreeMap::new();
    for access in accesses {
        let root = access.place.root;
        let entry = out.entry(root).or_insert(0);
        *entry = (*entry).max(access.stmt);
    }
    out
}

/// Whether two places may overlap in storage.
pub(crate) fn places_overlap(a: &Place, b: &Place) -> bool {
    if a.root != b.root {
        return false;
    }
    // One is a prefix of the other (whole value vs. field).
    a.fields.starts_with(&b.fields) || b.fields.starts_with(&a.fields)
}

/// Convenience for callers that need the display name of a place.
pub(crate) fn place_name(analyzer: &Analyzer<'_>, place: &Place) -> String {
    analyzer
        .model
        .symbols
        .symbols()
        .get(place.root.0 as usize)
        .map(|s| s.name.clone())
        .unwrap_or_else(|| "_".to_string())
}

/// Placeholder to keep `Place` import used in docs tests.
#[allow(dead_code)]
fn _unused(_: &Place) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_overlap_prefixes() {
        let a = Place {
            root: crate::symbols::SymbolId(1),
            fields: vec![],
        };
        let b = Place {
            root: crate::symbols::SymbolId(1),
            fields: vec!["x".to_string()],
        };
        let c = Place {
            root: crate::symbols::SymbolId(2),
            fields: vec![],
        };
        assert!(places_overlap(&a, &b));
        assert!(places_overlap(&b, &a));
        assert!(!places_overlap(&a, &c));
    }
}
