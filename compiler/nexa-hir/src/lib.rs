//! Typed, surface-neutral High-level Intermediate Representation (HIR) for Nexa.
//!
//! Compact and Pro surfaces lower to the same canonical HIR representation:
//! - expression-bodied functions (`fn f() = e`) and block-bodied functions unify;
//! - struct field shorthand and parameter mode defaults are made explicit;
//! - postfix `?` is desugared into explicit `match` + early `return`;
//! - every expression, pattern, and local carries a resolved [`HirTyId`] (no
//!   unresolved inference variables remain in verified HIR) plus a source [`Span`];
//! - canonical formatting ([`dump_crate_canonical`]) strips spans and incidental
//!   symbol ids so Compact↔Pro equivalence can be checked byte-for-byte.

pub mod dump;
pub mod ir;
pub mod lower;
pub mod verify;

pub use dump::{dump_crate, dump_crate_canonical, dump_fn_canonical};
pub use ir::*;
pub use lower::lower_to_hir;
pub use verify::verify_hir;
