//! Place-based, CFG-structured Mid-level Intermediate Representation (MIR)
//! for Nexa, together with its verifier, monomorphizing lowerer, and validated
//! optimization passes.
//!
//! # Soundness Gate
//! Code generation accepts only [`VerifiedMir`], an opaque wrapper constructed
//! exclusively by [`verify_mir`] (or [`optimize_and_verify`], which runs
//! [`verify_mir`] both before and after optimization). Invalid IR cannot reach
//! a backend silently.

pub mod dump;
pub mod ir;
pub mod lower;
pub mod opt;
pub mod verify;

use nexa_diag::Diagnostics;

pub use dump::{dump_program, dump_program as dump_mir};
pub use ir::*;
pub use lower::lower_to_mir;
pub use opt::{OptLevel, OptStats, optimize_mir};
pub use verify::{operand_ty, place_ty, verify_mir};

/// Proof-carrying wrapper around a [`MirProgram`] that has passed [`verify_mir`].
///
/// The inner field is private to this crate so downstream backends cannot
/// fabricate a `VerifiedMir` without passing verification.
#[derive(Clone, Debug)]
pub struct VerifiedMir {
    pub(crate) program: MirProgram,
}

impl VerifiedMir {
    /// Borrows the verified MIR program (read-only).
    pub fn program(&self) -> &MirProgram {
        &self.program
    }

    /// Consumes the proof wrapper and returns the underlying mutable program
    /// (any subsequent backend call must re-verify it).
    pub fn into_inner(self) -> MirProgram {
        self.program
    }
}

/// Lowers `hir` to MIR, verifies the unoptimized MIR, runs optimization passes
/// for `level`, and re-verifies the optimized MIR before returning it.
pub fn compile_hir_to_verified_mir(
    hir: &nexa_hir::HirCrate,
    level: OptLevel,
) -> Result<(VerifiedMir, OptStats), Diagnostics> {
    let (program, diags) = lower_to_mir(hir);
    if diags.has_errors() {
        return Err(diags);
    }
    let verified = verify_mir(program)?;
    optimize_and_verify(verified, level)
}

/// Runs `level` optimizations on a previously verified MIR program and
/// re-verifies the result.
pub fn optimize_and_verify(
    verified: VerifiedMir,
    level: OptLevel,
) -> Result<(VerifiedMir, OptStats), Diagnostics> {
    if level == OptLevel::O0 {
        return Ok((verified, OptStats::default()));
    }
    let mut program = verified.into_inner();
    let stats = optimize_mir(&mut program, level);
    let re_verified = verify_mir(program)?;
    Ok((re_verified, stats))
}
