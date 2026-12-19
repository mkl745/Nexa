//! Validated MIR optimization passes (`O0`, `O1`, `O2`).
//!
//! Every pass strictly preserves observable Nexa semantics (including checked
//! integer overflow/division/shift panics and IEEE-754 floating-point NaN and
//! signed-zero behavior). Callers should invoke [`crate::optimize_and_verify`]
//! so the MIR verifier runs after optimization.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use crate::ir::*;
use crate::verify::operand_ty;

/// MIR optimization level.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum OptLevel {
    /// No MIR optimizations (still verified).
    #[default]
    O0,
    /// Constant folding, algebraic simplification, copy/const propagation,
    /// local CSE, CFG simplification, and dead-code elimination.
    O1,
    /// `O1` plus conservative small-function inlining followed by cleanup passes.
    O2,
}

/// Counts of transformations applied by [`optimize_mir`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OptStats {
    pub constants_folded: usize,
    pub ops_simplified: usize,
    pub copies_propagated: usize,
    pub cse_eliminated: usize,
    pub branches_folded: usize,
    pub blocks_merged: usize,
    pub blocks_removed: usize,
    pub dead_stmts_removed: usize,
    pub calls_inlined: usize,
}

impl OptStats {
    pub fn total(&self) -> usize {
        self.constants_folded
            + self.ops_simplified
            + self.copies_propagated
            + self.cse_eliminated
            + self.branches_folded
            + self.blocks_merged
            + self.blocks_removed
            + self.dead_stmts_removed
            + self.calls_inlined
    }
}

/// Runs the optimization pipeline for `level` in-place.
pub fn optimize_mir(program: &mut MirProgram, level: OptLevel) -> OptStats {
    let mut stats = OptStats::default();
    if level == OptLevel::O0 {
        return stats;
    }
    let bool_ty = program.types.intern(MirTy::Bool);

    run_intra_passes(program, bool_ty, &mut stats);
    if level >= OptLevel::O2 {
        let inlined = inline_small_functions(program);
        stats.calls_inlined += inlined;
        if inlined > 0 {
            run_intra_passes(program, bool_ty, &mut stats);
        }
    }
    stats
}

fn run_intra_passes(program: &mut MirProgram, bool_ty: MirTyId, stats: &mut OptStats) {
    let fn_count = program.functions.len();
    for fi in 0..fn_count {
        for _iter in 0..4 {
            let before = stats.total();
            let types = &program.types;
            let f = &mut program.functions[fi];
            stats.constants_folded += const_fold_fn(types, f, bool_ty);
            stats.ops_simplified += simplify_ops_fn(types, f, bool_ty);
            stats.copies_propagated += copy_prop_fn(types, f);
            stats.cse_eliminated += local_cse_fn(types, f);
            simplify_cfg_fn(f, stats);
            stats.dead_stmts_removed += dce_fn(types, f);
            if stats.total() == before {
                break;
            }
        }
    }
}

/// Collects all locals whose address is ever taken (`Ref` / `AddressOf`).
fn address_taken_locals(f: &MirFn) -> BTreeSet<LocalId> {
    let mut out = BTreeSet::new();
    for bb in &f.blocks {
        for stmt in &bb.statements {
            if let StatementKind::Assign(
                _,
                Rvalue::Ref { place, .. } | Rvalue::AddressOf { place, .. },
            ) = &stmt.kind
            {
                out.insert(place.local);
            }
        }
    }
    out
}

/// Integer bit width and signedness (returns `None` for non-integers).
fn int_info(ty: &MirTy) -> Option<(u32, bool)> {
    Some(match ty {
        MirTy::I8 => (8, true),
        MirTy::I16 => (16, true),
        MirTy::I32 => (32, true),
        MirTy::I64 | MirTy::Isize => (64, true),
        MirTy::I128 => (128, true),
        MirTy::U8 => (8, false),
        MirTy::U16 => (16, false),
        MirTy::U32 => (32, false),
        MirTy::U64 | MirTy::Usize => (64, false),
        MirTy::U128 => (128, false),
        _ => return None,
    })
}

fn int_bounds(bits: u32, signed: bool) -> (i128, u128) {
    if signed {
        let min = if bits == 128 {
            i128::MIN
        } else {
            -(1i128 << (bits - 1))
        };
        let max = ((1u128) << (bits - 1)) - 1;
        (min, max)
    } else {
        let max = if bits == 128 {
            u128::MAX
        } else {
            (1u128 << bits) - 1
        };
        (0, max)
    }
}

fn as_i128(v: &MirConstVal) -> Option<i128> {
    match *v {
        MirConstVal::Int(i) => Some(i),
        MirConstVal::Uint(u) => i128::try_from(u).ok(),
        _ => None,
    }
}

fn as_u128(v: &MirConstVal) -> Option<u128> {
    match *v {
        MirConstVal::Uint(u) => Some(u),
        MirConstVal::Int(i) => u128::try_from(i).ok(),
        _ => None,
    }
}

fn make_int_const(ty: MirTyId, ty_form: &MirTy, val: Result<i128, u128>) -> Option<MirConst> {
    let (bits, signed) = int_info(ty_form)?;
    let (min, max) = int_bounds(bits, signed);
    if signed {
        let i = match val {
            Ok(i) => i,
            Err(u) => i128::try_from(u).ok()?,
        };
        if i >= min && (i < 0 || (i as u128) <= max) {
            Some(MirConst {
                ty,
                value: MirConstVal::Int(i),
            })
        } else {
            None
        }
    } else {
        let u = match val {
            Err(u) => u,
            Ok(i) => u128::try_from(i).ok()?,
        };
        if u <= max {
            Some(MirConst {
                ty,
                value: if u <= i128::MAX as u128 {
                    MirConstVal::Int(u as i128)
                } else {
                    MirConstVal::Uint(u)
                },
            })
        } else {
            None
        }
    }
}

/// Pass 1: Constant folding (overflow-checked; traps are NEVER folded away).
fn const_fold_fn(types: &MirTypeArena, f: &mut MirFn, bool_ty: MirTyId) -> usize {
    let mut folded = 0;
    for bb in &mut f.blocks {
        for stmt in &mut bb.statements {
            let StatementKind::Assign(_, rv) = &mut stmt.kind else {
                continue;
            };
            let replacement = match rv {
                Rvalue::UnaryOp(op, Operand::Constant(c)) => fold_unary(types, *op, c),
                Rvalue::BinaryOp(op, Operand::Constant(l), Operand::Constant(r)) => {
                    fold_binary(types, *op, l, r, bool_ty)
                }
                Rvalue::Cast {
                    kind: CastKind::IntToInt,
                    operand: Operand::Constant(c),
                    ty,
                } => fold_int_cast(types, c, *ty),
                _ => None,
            };
            if let Some(new_c) = replacement {
                *rv = Rvalue::Use(Operand::Constant(new_c));
                folded += 1;
            }
        }
    }
    folded
}

fn fold_unary(types: &MirTypeArena, op: MirUnaryOp, c: &MirConst) -> Option<MirConst> {
    let tf = types.try_get(c.ty)?;
    match (op, &c.value) {
        (MirUnaryOp::Not, MirConstVal::Bool(b)) => Some(MirConst {
            ty: c.ty,
            value: MirConstVal::Bool(!b),
        }),
        (MirUnaryOp::Neg, MirConstVal::Float(v)) => Some(MirConst {
            ty: c.ty,
            value: MirConstVal::Float(-v),
        }),
        (MirUnaryOp::Neg, _) => {
            let i = as_i128(&c.value)?;
            let neg = i.checked_neg()?;
            make_int_const(c.ty, tf, Ok(neg))
        }
        (MirUnaryOp::BitNot, _) => {
            let (bits, signed) = int_info(tf)?;
            if signed {
                let i = as_i128(&c.value)?;
                make_int_const(c.ty, tf, Ok(!i))
            } else {
                let u = as_u128(&c.value)?;
                let mask = if bits == 128 {
                    u128::MAX
                } else {
                    (1u128 << bits) - 1
                };
                make_int_const(c.ty, tf, Err((!u) & mask))
            }
        }
        _ => None,
    }
}

fn fold_binary(
    types: &MirTypeArena,
    op: MirBinaryOp,
    l: &MirConst,
    r: &MirConst,
    bool_ty: MirTyId,
) -> Option<MirConst> {
    let tf = types.try_get(l.ty)?;
    if let (MirConstVal::Bool(a), MirConstVal::Bool(b)) = (&l.value, &r.value) {
        let res = match op {
            MirBinaryOp::Eq => a == b,
            MirBinaryOp::Ne => a != b,
            MirBinaryOp::Lt => a < b,
            MirBinaryOp::Le => a <= b,
            MirBinaryOp::Gt => a > b,
            MirBinaryOp::Ge => a >= b,
            _ => return None,
        };
        return Some(MirConst {
            ty: bool_ty,
            value: MirConstVal::Bool(res),
        });
    }
    if let (MirConstVal::Float(a), MirConstVal::Float(b)) = (&l.value, &r.value) {
        // Only fold finite results; skip NaN comparisons to preserve IEEE-754 cleanly.
        if a.is_nan() || b.is_nan() {
            return None;
        }
        return match op {
            MirBinaryOp::Eq => Some(MirConst {
                ty: bool_ty,
                value: MirConstVal::Bool(a == b),
            }),
            MirBinaryOp::Ne => Some(MirConst {
                ty: bool_ty,
                value: MirConstVal::Bool(a != b),
            }),
            MirBinaryOp::Lt => Some(MirConst {
                ty: bool_ty,
                value: MirConstVal::Bool(a < b),
            }),
            MirBinaryOp::Le => Some(MirConst {
                ty: bool_ty,
                value: MirConstVal::Bool(a <= b),
            }),
            MirBinaryOp::Gt => Some(MirConst {
                ty: bool_ty,
                value: MirConstVal::Bool(a > b),
            }),
            MirBinaryOp::Ge => Some(MirConst {
                ty: bool_ty,
                value: MirConstVal::Bool(a >= b),
            }),
            _ => None,
        };
    }
    let (bits, signed) = int_info(tf)?;
    if signed {
        let a = as_i128(&l.value)?;
        let b = as_i128(&r.value)?;
        return match op {
            MirBinaryOp::Add => make_int_const(l.ty, tf, Ok(a.checked_add(b)?)),
            MirBinaryOp::Sub => make_int_const(l.ty, tf, Ok(a.checked_sub(b)?)),
            MirBinaryOp::Mul => make_int_const(l.ty, tf, Ok(a.checked_mul(b)?)),
            MirBinaryOp::Div => {
                if b == 0 {
                    return None;
                }
                make_int_const(l.ty, tf, Ok(a.checked_div(b)?))
            }
            MirBinaryOp::Rem => {
                if b == 0 {
                    return None;
                }
                let (min, _) = int_bounds(bits, true);
                if a == min && b == -1 {
                    return None;
                }
                make_int_const(l.ty, tf, Ok(a.checked_rem(b)?))
            }
            MirBinaryOp::BitAnd => make_int_const(l.ty, tf, Ok(a & b)),
            MirBinaryOp::BitOr => make_int_const(l.ty, tf, Ok(a | b)),
            MirBinaryOp::BitXor => make_int_const(l.ty, tf, Ok(a ^ b)),
            MirBinaryOp::Shl => {
                if b < 0 || (b as u32) >= bits {
                    return None;
                }
                let mask = if bits == 128 {
                    u128::MAX
                } else {
                    (1u128 << bits) - 1
                };
                let shifted = ((a as u128) << (b as u32)) & mask;
                let sign_bit = 1u128 << (bits - 1);
                let signed_val = if (shifted & sign_bit) != 0 && bits < 128 {
                    (shifted | !mask) as i128
                } else {
                    shifted as i128
                };
                make_int_const(l.ty, tf, Ok(signed_val))
            }
            MirBinaryOp::Shr => {
                if b < 0 || (b as u32) >= bits {
                    return None;
                }
                make_int_const(l.ty, tf, Ok(a >> (b as u32)))
            }
            MirBinaryOp::Eq => Some(MirConst {
                ty: bool_ty,
                value: MirConstVal::Bool(a == b),
            }),
            MirBinaryOp::Ne => Some(MirConst {
                ty: bool_ty,
                value: MirConstVal::Bool(a != b),
            }),
            MirBinaryOp::Lt => Some(MirConst {
                ty: bool_ty,
                value: MirConstVal::Bool(a < b),
            }),
            MirBinaryOp::Le => Some(MirConst {
                ty: bool_ty,
                value: MirConstVal::Bool(a <= b),
            }),
            MirBinaryOp::Gt => Some(MirConst {
                ty: bool_ty,
                value: MirConstVal::Bool(a > b),
            }),
            MirBinaryOp::Ge => Some(MirConst {
                ty: bool_ty,
                value: MirConstVal::Bool(a >= b),
            }),
        };
    }
    let a = as_u128(&l.value)?;
    let b = as_u128(&r.value)?;
    let mask = if bits == 128 {
        u128::MAX
    } else {
        (1u128 << bits) - 1
    };
    match op {
        MirBinaryOp::Add => make_int_const(l.ty, tf, Err(a.checked_add(b)?)),
        MirBinaryOp::Sub => make_int_const(l.ty, tf, Err(a.checked_sub(b)?)),
        MirBinaryOp::Mul => make_int_const(l.ty, tf, Err(a.checked_mul(b)?)),
        MirBinaryOp::Div => make_int_const(l.ty, tf, Err(a.checked_div(b)?)),
        MirBinaryOp::Rem => make_int_const(l.ty, tf, Err(a.checked_rem(b)?)),
        MirBinaryOp::BitAnd => make_int_const(l.ty, tf, Err(a & b)),
        MirBinaryOp::BitOr => make_int_const(l.ty, tf, Err(a | b)),
        MirBinaryOp::BitXor => make_int_const(l.ty, tf, Err(a ^ b)),
        MirBinaryOp::Shl => {
            if b >= bits as u128 {
                return None;
            }
            make_int_const(l.ty, tf, Err((a << (b as u32)) & mask))
        }
        MirBinaryOp::Shr => {
            if b >= bits as u128 {
                return None;
            }
            make_int_const(l.ty, tf, Err(a >> (b as u32)))
        }
        MirBinaryOp::Eq => Some(MirConst {
            ty: bool_ty,
            value: MirConstVal::Bool(a == b),
        }),
        MirBinaryOp::Ne => Some(MirConst {
            ty: bool_ty,
            value: MirConstVal::Bool(a != b),
        }),
        MirBinaryOp::Lt => Some(MirConst {
            ty: bool_ty,
            value: MirConstVal::Bool(a < b),
        }),
        MirBinaryOp::Le => Some(MirConst {
            ty: bool_ty,
            value: MirConstVal::Bool(a <= b),
        }),
        MirBinaryOp::Gt => Some(MirConst {
            ty: bool_ty,
            value: MirConstVal::Bool(a > b),
        }),
        MirBinaryOp::Ge => Some(MirConst {
            ty: bool_ty,
            value: MirConstVal::Bool(a >= b),
        }),
    }
}

fn fold_int_cast(types: &MirTypeArena, c: &MirConst, dst: MirTyId) -> Option<MirConst> {
    let dst_form = types.try_get(dst)?;
    let (bits, signed) = int_info(dst_form)?;
    let mask = if bits == 128 {
        u128::MAX
    } else {
        (1u128 << bits) - 1
    };
    let raw = match c.value {
        MirConstVal::Int(i) => (i as u128) & mask,
        MirConstVal::Uint(u) => u & mask,
        _ => return None,
    };
    if signed {
        let sign_bit = 1u128 << (bits - 1);
        let sv = if (raw & sign_bit) != 0 && bits < 128 {
            (raw | !mask) as i128
        } else {
            raw as i128
        };
        make_int_const(dst, dst_form, Ok(sv))
    } else {
        make_int_const(dst, dst_form, Err(raw))
    }
}

fn is_zero_int(op: &Operand) -> Option<MirTyId> {
    match op {
        Operand::Constant(c) if matches!(c.value, MirConstVal::Int(0) | MirConstVal::Uint(0)) => {
            Some(c.ty)
        }
        _ => None,
    }
}

fn is_one_int(op: &Operand) -> bool {
    matches!(
        op,
        Operand::Constant(c) if matches!(c.value, MirConstVal::Int(1) | MirConstVal::Uint(1))
    )
}

/// Pass 2: Algebraic identities (integers & booleans only; floats untouched).
fn simplify_ops_fn(types: &MirTypeArena, f: &mut MirFn, bool_ty: MirTyId) -> usize {
    let mut count = 0;
    for bb in &mut f.blocks {
        for stmt in &mut bb.statements {
            let StatementKind::Assign(_, rv) = &mut stmt.kind else {
                continue;
            };
            let new_rv = match rv {
                Rvalue::BinaryOp(op, l, r) => {
                    let is_copy_int = matches!(l, Operand::Copy(_) | Operand::Constant(_))
                        && matches!(r, Operand::Copy(_) | Operand::Constant(_));
                    match op {
                        MirBinaryOp::Add if is_zero_int(r).is_some() => {
                            Some(Rvalue::Use(l.clone()))
                        }
                        MirBinaryOp::Add if is_zero_int(l).is_some() => {
                            Some(Rvalue::Use(r.clone()))
                        }
                        MirBinaryOp::Sub if is_zero_int(r).is_some() => {
                            Some(Rvalue::Use(l.clone()))
                        }
                        MirBinaryOp::Mul if is_one_int(r) => Some(Rvalue::Use(l.clone())),
                        MirBinaryOp::Mul if is_one_int(l) => Some(Rvalue::Use(r.clone())),
                        MirBinaryOp::Mul => {
                            if let Some(zt) = is_zero_int(r).or_else(|| is_zero_int(l)) {
                                if is_copy_int && types.is_int(zt) {
                                    Some(Rvalue::Use(Operand::Constant(MirConst {
                                        ty: zt,
                                        value: MirConstVal::Int(0),
                                    })))
                                } else {
                                    None
                                }
                            } else {
                                None
                            }
                        }
                        MirBinaryOp::Div if is_one_int(r) => Some(Rvalue::Use(l.clone())),
                        MirBinaryOp::BitOr | MirBinaryOp::BitXor if is_zero_int(r).is_some() => {
                            Some(Rvalue::Use(l.clone()))
                        }
                        MirBinaryOp::BitOr | MirBinaryOp::BitXor if is_zero_int(l).is_some() => {
                            Some(Rvalue::Use(r.clone()))
                        }
                        MirBinaryOp::BitAnd => {
                            if let Some(zt) = is_zero_int(r).or_else(|| is_zero_int(l)) {
                                if is_copy_int {
                                    Some(Rvalue::Use(Operand::Constant(MirConst {
                                        ty: zt,
                                        value: MirConstVal::Int(0),
                                    })))
                                } else {
                                    None
                                }
                            } else {
                                None
                            }
                        }
                        MirBinaryOp::Shl | MirBinaryOp::Shr if is_zero_int(r).is_some() => {
                            Some(Rvalue::Use(l.clone()))
                        }
                        MirBinaryOp::Eq => match (l.clone(), r.clone()) {
                            (
                                x,
                                Operand::Constant(MirConst {
                                    value: MirConstVal::Bool(true),
                                    ..
                                }),
                            )
                            | (
                                Operand::Constant(MirConst {
                                    value: MirConstVal::Bool(true),
                                    ..
                                }),
                                x,
                            ) => Some(Rvalue::Use(x)),
                            (
                                x,
                                Operand::Constant(MirConst {
                                    value: MirConstVal::Bool(false),
                                    ..
                                }),
                            )
                            | (
                                Operand::Constant(MirConst {
                                    value: MirConstVal::Bool(false),
                                    ..
                                }),
                                x,
                            ) => Some(Rvalue::UnaryOp(MirUnaryOp::Not, x)),
                            _ => None,
                        },
                        _ => None,
                    }
                }
                Rvalue::Cast {
                    kind: CastKind::IntToInt,
                    operand,
                    ty,
                } => {
                    if let Operand::Constant(c) = operand {
                        if c.ty == *ty {
                            Some(Rvalue::Use(Operand::Constant(c.clone())))
                        } else {
                            None
                        }
                    } else {
                        None
                    }
                }
                _ => None,
            };
            if let Some(n) = new_rv {
                *rv = n;
                count += 1;
            }
        }
        // Simplify `assert(const b == expected)` when guaranteed true.
        if let Some(term) = &mut bb.terminator
            && let TerminatorKind::Assert {
                cond:
                    Operand::Constant(MirConst {
                        value: MirConstVal::Bool(b),
                        ..
                    }),
                expected,
                target,
                ..
            } = term.kind
            && b == expected
        {
            term.kind = TerminatorKind::Goto { target };
            count += 1;
        }
    }
    // Same-local integer identities (`x - x -> 0`, `x ^ x -> 0`, `x == x -> true`, `x != x -> false`).
    let addr = address_taken_locals(f);
    let local_tys: Vec<MirTyId> = f.locals.iter().map(|l| l.ty).collect();
    for bb in &mut f.blocks {
        for stmt in &mut bb.statements {
            let StatementKind::Assign(_, rv) = &mut stmt.kind else {
                continue;
            };
            let Rvalue::BinaryOp(op, Operand::Copy(lp), Operand::Copy(rp)) = rv else {
                continue;
            };
            if !lp.is_local() || lp != rp || addr.contains(&lp.local) {
                continue;
            }
            let lt = local_tys[lp.local.0 as usize];
            if !types.is_int(lt) && types.try_get(lt) != Some(&MirTy::Bool) {
                continue;
            }
            match op {
                MirBinaryOp::Sub | MirBinaryOp::BitXor if types.is_int(lt) => {
                    *rv = Rvalue::Use(Operand::Constant(MirConst {
                        ty: lt,
                        value: MirConstVal::Int(0),
                    }));
                    count += 1;
                }
                MirBinaryOp::Eq => {
                    *rv = Rvalue::Use(Operand::Constant(MirConst {
                        ty: bool_ty,
                        value: MirConstVal::Bool(true),
                    }));
                    count += 1;
                }
                MirBinaryOp::Ne => {
                    *rv = Rvalue::Use(Operand::Constant(MirConst {
                        ty: bool_ty,
                        value: MirConstVal::Bool(false),
                    }));
                    count += 1;
                }
                _ => {}
            }
        }
    }
    count
}

#[derive(Clone, Debug)]
enum KnownVal {
    Const(MirConst),
    CopyLocal(LocalId),
}

/// Pass 3: Intra-block copy and constant propagation for non-address-taken `Copy` locals.
fn copy_prop_fn(types: &MirTypeArena, f: &mut MirFn) -> usize {
    let addr = address_taken_locals(f);
    let local_copy: Vec<bool> = f.locals.iter().map(|l| types.is_copy(l.ty)).collect();
    let mut count = 0;

    for bb in &mut f.blocks {
        let mut env: BTreeMap<LocalId, KnownVal> = BTreeMap::new();
        for stmt in &mut bb.statements {
            match &mut stmt.kind {
                StatementKind::Assign(place, rv) => {
                    count += subst_rvalue(rv, &env);
                    let killed = place.local;
                    kill_local(&mut env, killed);
                    if place.is_local() && !addr.contains(&killed) && local_copy[killed.0 as usize]
                    {
                        match rv {
                            Rvalue::Use(Operand::Constant(c)) => {
                                env.insert(killed, KnownVal::Const(c.clone()));
                            }
                            Rvalue::Use(Operand::Copy(src) | Operand::Move(src))
                                if src.is_local()
                                    && src.local != killed
                                    && !addr.contains(&src.local)
                                    && local_copy[src.local.0 as usize] =>
                            {
                                env.insert(killed, KnownVal::CopyLocal(src.local));
                            }
                            _ => {}
                        }
                    }
                }
                StatementKind::StorageLive(l) | StatementKind::StorageDead(l) => {
                    kill_local(&mut env, *l);
                }
                StatementKind::Drop(p) => kill_local(&mut env, p.local),
                StatementKind::Nop => {}
            }
        }
        if let Some(term) = &mut bb.terminator {
            count += subst_term(&mut term.kind, &env);
        }
    }
    count
}

fn kill_local(env: &mut BTreeMap<LocalId, KnownVal>, killed: LocalId) {
    env.remove(&killed);
    env.retain(|_, v| !matches!(v, KnownVal::CopyLocal(src) if *src == killed));
}

fn subst_operand(op: &mut Operand, env: &BTreeMap<LocalId, KnownVal>) -> usize {
    let Operand::Copy(p) = op else {
        return 0;
    };
    if !p.is_local() {
        return 0;
    }
    match env.get(&p.local) {
        Some(KnownVal::Const(c)) => {
            *op = Operand::Constant(c.clone());
            1
        }
        Some(KnownVal::CopyLocal(src)) => {
            *op = Operand::Copy(Place::local(*src));
            1
        }
        None => 0,
    }
}

fn subst_rvalue(rv: &mut Rvalue, env: &BTreeMap<LocalId, KnownVal>) -> usize {
    match rv {
        Rvalue::Use(op) | Rvalue::UnaryOp(_, op) | Rvalue::Cast { operand: op, .. } => {
            subst_operand(op, env)
        }
        Rvalue::BinaryOp(_, l, r) => subst_operand(l, env) + subst_operand(r, env),
        Rvalue::Aggregate(_, ops) => ops.iter_mut().map(|o| subst_operand(o, env)).sum(),
        _ => 0,
    }
}

fn subst_term(kind: &mut TerminatorKind, env: &BTreeMap<LocalId, KnownVal>) -> usize {
    match kind {
        TerminatorKind::SwitchInt { discr, .. } => subst_operand(discr, env),
        TerminatorKind::Assert { cond, .. } => subst_operand(cond, env),
        TerminatorKind::Abort { msg } => subst_operand(msg, env),
        TerminatorKind::Call { func, args, .. } => {
            let mut n = 0;
            if let Callee::Indirect(op) = func {
                n += subst_operand(op, env);
            }
            for a in args {
                n += subst_operand(a, env);
            }
            n
        }
        TerminatorKind::Suspend { value, .. } => subst_operand(value, env),
        TerminatorKind::Goto { .. } | TerminatorKind::Return | TerminatorKind::Unreachable => 0,
    }
}

/// Pass 4: Local Common Subexpression Elimination (CSE) for pure `Copy` expressions.
fn local_cse_fn(types: &MirTypeArena, f: &mut MirFn) -> usize {
    let addr = address_taken_locals(f);
    let local_copy: Vec<bool> = f.locals.iter().map(|l| types.is_copy(l.ty)).collect();
    let mut count = 0;

    for bb in &mut f.blocks {
        // Keyed by formatted expression string for Eq/Ord on floats-free ops.
        let mut exprs: Vec<(CseKey, LocalId)> = Vec::new();
        for stmt in &mut bb.statements {
            match &mut stmt.kind {
                StatementKind::Assign(place, rv) => {
                    if place.is_local()
                        && !addr.contains(&place.local)
                        && local_copy[place.local.0 as usize]
                        && let Some(key) = cse_key(rv, &addr, &local_copy)
                    {
                        if let Some((_, existing)) = exprs.iter().find(|(k, _)| k == &key) {
                            *rv = Rvalue::Use(Operand::Copy(Place::local(*existing)));
                            count += 1;
                            // Still kill entries overwritten by `place.local`.
                            let dst = place.local;
                            exprs.retain(|(k, l)| *l != dst && !k.uses(dst));
                            continue;
                        }
                        let dst = place.local;
                        exprs.retain(|(k, l)| *l != dst && !k.uses(dst));
                        if !key.uses(dst) {
                            exprs.push((key, dst));
                        }
                        continue;
                    }
                    let dst = place.local;
                    exprs.retain(|(k, l)| *l != dst && !k.uses(dst));
                }
                StatementKind::StorageLive(l) | StatementKind::StorageDead(l) => {
                    exprs.retain(|(k, id)| *id != *l && !k.uses(*l));
                }
                StatementKind::Drop(p) => {
                    exprs.retain(|(k, id)| *id != p.local && !k.uses(p.local));
                }
                StatementKind::Nop => {}
            }
        }
    }
    count
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum CseAtom {
    Local(LocalId),
    Bool(bool),
    Int(i128, MirTyId),
    Uint(u128, MirTyId),
    Char(char),
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum CseKey {
    Unary(MirUnaryOp, CseAtom),
    Binary(MirBinaryOp, CseAtom, CseAtom),
    Cast(CastKind, CseAtom, MirTyId),
}

impl CseKey {
    fn uses(&self, l: LocalId) -> bool {
        let hit = |a: &CseAtom| matches!(a, CseAtom::Local(x) if *x == l);
        match self {
            Self::Unary(_, a) | Self::Cast(_, a, _) => hit(a),
            Self::Binary(_, a, b) => hit(a) || hit(b),
        }
    }
}

fn cse_atom(op: &Operand, addr: &BTreeSet<LocalId>, local_copy: &[bool]) -> Option<CseAtom> {
    match op {
        Operand::Copy(p)
            if p.is_local() && !addr.contains(&p.local) && local_copy[p.local.0 as usize] =>
        {
            Some(CseAtom::Local(p.local))
        }
        Operand::Constant(c) => match c.value {
            MirConstVal::Bool(b) => Some(CseAtom::Bool(b)),
            MirConstVal::Int(i) => Some(CseAtom::Int(i, c.ty)),
            MirConstVal::Uint(u) => Some(CseAtom::Uint(u, c.ty)),
            MirConstVal::Char(ch) => Some(CseAtom::Char(ch)),
            _ => None,
        },
        _ => None,
    }
}

fn cse_key(rv: &Rvalue, addr: &BTreeSet<LocalId>, local_copy: &[bool]) -> Option<CseKey> {
    match rv {
        Rvalue::UnaryOp(op, x) => Some(CseKey::Unary(*op, cse_atom(x, addr, local_copy)?)),
        Rvalue::BinaryOp(op, l, r) => Some(CseKey::Binary(
            *op,
            cse_atom(l, addr, local_copy)?,
            cse_atom(r, addr, local_copy)?,
        )),
        Rvalue::Cast { kind, operand, ty }
            if matches!(
                kind,
                CastKind::IntToInt | CastKind::CharToU32 | CastKind::BoolToInt
            ) =>
        {
            Some(CseKey::Cast(
                *kind,
                cse_atom(operand, addr, local_copy)?,
                *ty,
            ))
        }
        _ => None,
    }
}

/// Pass 5: CFG simplification (constant switch folding, uniform switch collapse,
/// jump threading, linear block merging, unreachable block pruning).
fn simplify_cfg_fn(f: &mut MirFn, stats: &mut OptStats) {
    // 1. Fold constant SwitchInt and collapse identical targets.
    for bb in &mut f.blocks {
        let Some(term) = &mut bb.terminator else {
            continue;
        };
        if let TerminatorKind::SwitchInt {
            discr,
            targets,
            otherwise,
        } = &term.kind
        {
            let mut folded_target = None;
            if let Operand::Constant(c) = discr {
                let key = match c.value {
                    MirConstVal::Bool(b) => Some(if b { 1u128 } else { 0u128 }),
                    MirConstVal::Int(i) if i >= 0 => Some(i as u128),
                    MirConstVal::Uint(u) => Some(u),
                    MirConstVal::Char(ch) => Some(ch as u128),
                    _ => None,
                };
                if let Some(k) = key {
                    folded_target = Some(
                        targets
                            .iter()
                            .find(|(v, _)| *v == k)
                            .map(|(_, b)| *b)
                            .unwrap_or(*otherwise),
                    );
                }
            }
            if folded_target.is_none() && targets.iter().all(|(_, b)| *b == *otherwise) {
                folded_target = Some(*otherwise);
            }
            if let Some(target) = folded_target {
                term.kind = TerminatorKind::Goto { target };
                stats.branches_folded += 1;
            }
        }
    }

    // 2. Thread jumps through empty trampoline blocks.
    let trampolines: Vec<Option<BlockId>> = f
        .blocks
        .iter()
        .enumerate()
        .map(|(i, bb)| {
            if i != 0
                && bb
                    .statements
                    .iter()
                    .all(|s| matches!(s.kind, StatementKind::Nop))
                && matches!(
                    bb.terminator.as_ref().map(|t| &t.kind),
                    Some(TerminatorKind::Goto { target }) if target.0 as usize != i
                )
                && let Some(TerminatorKind::Goto { target }) =
                    bb.terminator.as_ref().map(|t| &t.kind)
            {
                return Some(*target);
            }
            None
        })
        .collect();
    let resolve_tramp = |mut b: BlockId| -> BlockId {
        for _ in 0..trampolines.len() {
            if let Some(next) = trampolines.get(b.0 as usize).copied().flatten() {
                b = next;
            } else {
                break;
            }
        }
        b
    };
    for bb in &mut f.blocks {
        if let Some(term) = &mut bb.terminator {
            rewrite_term_targets(&mut term.kind, &resolve_tramp);
        }
    }

    // 3. Remove unreachable blocks from bb0 and renumber.
    prune_unreachable(f, stats);

    // 4. Merge linear chains `a -> b` when `b` has sole predecessor `a` and `b != 0`.
    loop {
        let mut preds = vec![0usize; f.blocks.len()];
        for bb in &f.blocks {
            if let Some(term) = &bb.terminator {
                for s in term.kind.successors() {
                    preds[s.0 as usize] += 1;
                }
            }
        }
        let mut merged = false;
        for a in 0..f.blocks.len() {
            let Some(TerminatorKind::Goto { target }) =
                f.blocks[a].terminator.as_ref().map(|t| &t.kind)
            else {
                continue;
            };
            let b = target.0 as usize;
            if b != 0 && b != a && preds[b] == 1 {
                let mut b_stmts = std::mem::take(&mut f.blocks[b].statements);
                let b_term = f.blocks[b].terminator.take();
                f.blocks[a].statements.append(&mut b_stmts);
                f.blocks[a].terminator = b_term;
                stats.blocks_merged += 1;
                merged = true;
                break;
            }
        }
        if merged {
            prune_unreachable(f, stats);
        } else {
            break;
        }
    }
}

fn prune_unreachable(f: &mut MirFn, stats: &mut OptStats) {
    if f.blocks.is_empty() {
        return;
    }
    let mut visited = vec![false; f.blocks.len()];
    let mut queue = VecDeque::new();
    visited[0] = true;
    queue.push_back(0usize);
    while let Some(b) = queue.pop_front() {
        if let Some(term) = &f.blocks[b].terminator {
            for s in term.kind.successors() {
                let si = s.0 as usize;
                if si < f.blocks.len() && !visited[si] {
                    visited[si] = true;
                    queue.push_back(si);
                }
            }
        }
    }
    let reachable_count = visited.iter().filter(|&&v| v).count();
    if reachable_count == f.blocks.len() {
        return;
    }
    stats.blocks_removed += f.blocks.len() - reachable_count;
    let mut remap = vec![BlockId(0); f.blocks.len()];
    let mut next = 0u32;
    let mut new_blocks = Vec::with_capacity(reachable_count);
    for (i, bb) in std::mem::take(&mut f.blocks).into_iter().enumerate() {
        if visited[i] {
            remap[i] = BlockId(next);
            next += 1;
            new_blocks.push(bb);
        }
    }
    for bb in &mut new_blocks {
        if let Some(term) = &mut bb.terminator {
            rewrite_term_targets(&mut term.kind, &|b| remap[b.0 as usize]);
        }
    }
    f.blocks = new_blocks;
}

fn rewrite_term_targets(kind: &mut TerminatorKind, map: &impl Fn(BlockId) -> BlockId) {
    match kind {
        TerminatorKind::Goto { target } | TerminatorKind::Assert { target, .. } => {
            *target = map(*target);
        }
        TerminatorKind::SwitchInt {
            targets, otherwise, ..
        } => {
            for (_, b) in targets {
                *b = map(*b);
            }
            *otherwise = map(*otherwise);
        }
        TerminatorKind::Call { target, .. } => {
            if let Some(t) = target {
                *t = map(*t);
            }
        }
        TerminatorKind::Suspend { resume, .. } => {
            *resume = map(*resume);
        }
        TerminatorKind::Return | TerminatorKind::Unreachable | TerminatorKind::Abort { .. } => {}
    }
}

/// Pass 6: Dead code elimination for pure writes to unused, non-address-taken locals.
fn dce_fn(types: &MirTypeArena, f: &mut MirFn) -> usize {
    let mut used = BTreeSet::new();
    used.insert(LocalId(0)); // return place is observable
    if f.async_frame.is_some() {
        // The generated C frame reads drop flags and locals in its cancel-drop
        // path (9B.5b), outside MIR uses. Keep every async assignment alive.
        used.extend(f.locals.iter().map(|l| l.id));
    }
    for bb in &f.blocks {
        for stmt in &bb.statements {
            match &stmt.kind {
                StatementKind::Assign(place, rv) => {
                    if !place.is_local() {
                        used.insert(place.local);
                        for proj in &place.projections {
                            if let Projection::Index(idx) = proj {
                                used.insert(*idx);
                            }
                        }
                    }
                    collect_rvalue_uses(rv, &mut used);
                }
                StatementKind::Drop(p) => {
                    used.insert(p.local);
                }
                StatementKind::StorageLive(_)
                | StatementKind::StorageDead(_)
                | StatementKind::Nop => {}
            }
        }
        if let Some(term) = &bb.terminator {
            match &term.kind {
                TerminatorKind::SwitchInt { discr, .. } => collect_op_uses(discr, &mut used),
                TerminatorKind::Assert { cond, .. } => collect_op_uses(cond, &mut used),
                TerminatorKind::Abort { msg } => collect_op_uses(msg, &mut used),
                TerminatorKind::Call {
                    func,
                    args,
                    destination,
                    ..
                } => {
                    if let Callee::Indirect(op) = func {
                        collect_op_uses(op, &mut used);
                    }
                    for a in args {
                        collect_op_uses(a, &mut used);
                    }
                    if !destination.is_local() {
                        used.insert(destination.local);
                    }
                }
                TerminatorKind::Suspend { value, .. } => collect_op_uses(value, &mut used),
                TerminatorKind::Goto { .. }
                | TerminatorKind::Return
                | TerminatorKind::Unreachable => {}
            }
        }
    }

    let mut removed = 0;
    let locals_snapshot = f.locals.clone();
    let probe_fn = MirFn {
        id: f.id,
        source_name: String::new(),
        module_path: Vec::new(),
        mangled_name: String::new(),
        linkage: f.linkage,
        is_entry: false,
        is_async: false,
        async_frame: None,
        arg_count: f.arg_count,
        locals: locals_snapshot,
        blocks: Vec::new(),
        span: f.span,
    };
    for bb in &mut f.blocks {
        let before = bb.statements.len();
        bb.statements.retain(|stmt| match &stmt.kind {
            StatementKind::Nop => false,
            StatementKind::Assign(place, rv)
                if place.is_local()
                    && !used.contains(&place.local)
                    && !probe_fn.locals[place.local.0 as usize].ownership.needs_drop
                    && rvalue_is_pure(types, &probe_fn, rv) =>
            {
                false
            }
            _ => true,
        });
        removed += before - bb.statements.len();
    }
    removed
}

fn rvalue_is_pure(types: &MirTypeArena, f: &MirFn, rv: &Rvalue) -> bool {
    match rv {
        Rvalue::Use(_)
        | Rvalue::Ref { .. }
        | Rvalue::AddressOf { .. }
        | Rvalue::Aggregate(_, _)
        | Rvalue::Discriminant(_)
        | Rvalue::Len(_) => true,
        Rvalue::UnaryOp(MirUnaryOp::Not | MirUnaryOp::BitNot, _) => true,
        Rvalue::UnaryOp(MirUnaryOp::Neg, op) => {
            operand_ty(types, f, op).is_ok_and(|t| types.is_float(t))
        }
        Rvalue::BinaryOp(op, l, _) => {
            if op.is_comparison() || !op.can_trap_int() {
                true
            } else {
                operand_ty(types, f, l).is_ok_and(|t| types.is_float(t))
            }
        }
        Rvalue::Cast { kind, .. } => !matches!(kind, CastKind::FloatToInt),
    }
}

fn collect_op_uses(op: &Operand, used: &mut BTreeSet<LocalId>) {
    match op {
        Operand::Copy(p) | Operand::Move(p) => {
            used.insert(p.local);
            for proj in &p.projections {
                if let Projection::Index(idx) = proj {
                    used.insert(*idx);
                }
            }
        }
        Operand::Constant(_) => {}
    }
}

fn collect_rvalue_uses(rv: &Rvalue, used: &mut BTreeSet<LocalId>) {
    match rv {
        Rvalue::Use(op) | Rvalue::UnaryOp(_, op) | Rvalue::Cast { operand: op, .. } => {
            collect_op_uses(op, used);
        }
        Rvalue::BinaryOp(_, l, r) => {
            collect_op_uses(l, used);
            collect_op_uses(r, used);
        }
        Rvalue::Ref { place, .. }
        | Rvalue::AddressOf { place, .. }
        | Rvalue::Discriminant(place)
        | Rvalue::Len(place) => {
            used.insert(place.local);
            for proj in &place.projections {
                if let Projection::Index(idx) = proj {
                    used.insert(*idx);
                }
            }
        }
        Rvalue::Aggregate(_, ops) => {
            for o in ops {
                collect_op_uses(o, used);
            }
        }
    }
}

/// Pass 7 (`O2`): Inline tiny non-recursive, non-async functions.
fn inline_small_functions(program: &mut MirProgram) -> usize {
    const MAX_CALLEE_BLOCKS: usize = 3;
    const MAX_CALLEE_STMTS: usize = 16;
    const MAX_CALLER_INLINES: usize = 4;

    let fn_count = program.functions.len();
    let eligible: Vec<bool> = program
        .functions
        .iter()
        .map(|f| {
            if f.is_async || f.is_entry || f.blocks.len() > MAX_CALLEE_BLOCKS {
                return false;
            }
            let stmts: usize = f.blocks.iter().map(|b| b.statements.len()).sum();
            if stmts > MAX_CALLEE_STMTS {
                return false;
            }
            // Skip direct self-recursion and functions returning references.
            if program.types.is_ref(f.locals[0].ty) {
                return false;
            }
            // Skip callees that contain any `Call` (keeps inlining strictly
            // acyclic without needing a full call-graph SCC pass).
            !f.blocks.iter().any(|b| {
                matches!(
                    b.terminator.as_ref().map(|t| &t.kind),
                    Some(TerminatorKind::Call { .. } | TerminatorKind::Suspend { .. })
                )
            })
        })
        .collect();

    let mut total = 0;
    for caller_idx in 0..fn_count {
        if program.functions[caller_idx].is_async {
            continue;
        }
        let mut inlined_here = 0;
        let mut bidx = 0;
        while bidx < program.functions[caller_idx].blocks.len() && inlined_here < MAX_CALLER_INLINES
        {
            let call_info = match program.functions[caller_idx].blocks[bidx]
                .terminator
                .as_ref()
                .map(|t| (&t.kind, t.span))
            {
                Some((
                    TerminatorKind::Call {
                        func: Callee::Direct(cid),
                        args,
                        destination,
                        target: Some(ret_bb),
                    },
                    span,
                )) if (cid.0 as usize) != caller_idx && eligible[cid.0 as usize] => Some((
                    cid.0 as usize,
                    args.clone(),
                    destination.clone(),
                    *ret_bb,
                    span,
                )),
                _ => None,
            };
            let Some((callee_idx, args, dest, ret_bb, call_span)) = call_info else {
                bidx += 1;
                continue;
            };
            let callee = program.functions[callee_idx].clone();
            let caller = &mut program.functions[caller_idx];

            // Remap callee locals: `_0` -> fresh temp assigned to `dest` on return;
            // `1..=arg_count` -> fresh temps initialized from `args`;
            // rest -> fresh temps/locals.
            let local_base = caller.locals.len() as u32;
            let callee_local_count = callee.locals.len();
            for (ci, cl) in callee.locals.iter().enumerate() {
                let new_id = LocalId(local_base + ci as u32);
                let mut decl = cl.clone();
                decl.id = new_id;
                decl.mode = None;
                decl.ownership.is_temp = true;
                decl.mutable = true;
                caller.locals.push(decl);
            }
            let map_local = |l: LocalId| LocalId(local_base + l.0);
            let block_base = caller.blocks.len() as u32;
            let map_block = |b: BlockId| BlockId(block_base + b.0);

            // Bracket the entire inlined call with StorageLive/StorageDead for
            // every callee local (and strip inner StorageLive/StorageDead below)
            // so inlining inside loops cannot cause double-StorageLive/Dead.
            let caller_bb = &mut caller.blocks[bidx];
            for ci in 0..callee_local_count {
                caller_bb.statements.push(Statement {
                    kind: StatementKind::StorageLive(LocalId(local_base + ci as u32)),
                    span: call_span,
                });
            }
            for (i, arg) in args.into_iter().enumerate() {
                caller_bb.statements.push(Statement {
                    kind: StatementKind::Assign(
                        Place::local(LocalId(local_base + 1 + i as u32)),
                        Rvalue::Use(arg),
                    ),
                    span: call_span,
                });
            }
            caller_bb.terminator = Some(Terminator {
                kind: TerminatorKind::Goto {
                    target: BlockId(block_base),
                },
                span: call_span,
            });

            // Clone callee blocks with remapped locals and blocks.
            let ret_local = LocalId(local_base);
            let ret_is_copy = program.types.is_copy(callee.locals[0].ty);
            for mut cbb in callee.blocks {
                cbb.statements.retain(|s| {
                    !matches!(
                        s.kind,
                        StatementKind::StorageLive(_) | StatementKind::StorageDead(_)
                    )
                });
                for s in &mut cbb.statements {
                    remap_stmt(s, &map_local);
                }
                if let Some(term) = &mut cbb.terminator {
                    if matches!(term.kind, TerminatorKind::Return) {
                        let op = if ret_is_copy {
                            Operand::Copy(Place::local(ret_local))
                        } else {
                            Operand::Move(Place::local(ret_local))
                        };
                        if !program.types.is_unit(callee.locals[0].ty) {
                            cbb.statements.push(Statement {
                                kind: StatementKind::Assign(dest.clone(), Rvalue::Use(op)),
                                span: call_span,
                            });
                        } else {
                            cbb.statements.push(Statement {
                                kind: StatementKind::Assign(
                                    dest.clone(),
                                    Rvalue::Use(Operand::Constant(MirConst {
                                        ty: callee.locals[0].ty,
                                        value: MirConstVal::Unit,
                                    })),
                                ),
                                span: call_span,
                            });
                        }
                        for ci in 0..callee_local_count {
                            cbb.statements.push(Statement {
                                kind: StatementKind::StorageDead(LocalId(local_base + ci as u32)),
                                span: call_span,
                            });
                        }
                        term.kind = TerminatorKind::Goto { target: ret_bb };
                    } else {
                        remap_term(term, &map_local, &map_block);
                    }
                }
                caller.blocks.push(cbb);
            }
            inlined_here += 1;
            total += 1;
            bidx += 1;
        }
    }
    total
}

fn remap_place(p: &mut Place, ml: &impl Fn(LocalId) -> LocalId) {
    p.local = ml(p.local);
    for proj in &mut p.projections {
        if let Projection::Index(idx) = proj {
            *idx = ml(*idx);
        }
    }
}

fn remap_op(op: &mut Operand, ml: &impl Fn(LocalId) -> LocalId) {
    match op {
        Operand::Copy(p) | Operand::Move(p) => remap_place(p, ml),
        Operand::Constant(_) => {}
    }
}

fn remap_stmt(stmt: &mut Statement, ml: &impl Fn(LocalId) -> LocalId) {
    match &mut stmt.kind {
        StatementKind::Assign(p, rv) => {
            remap_place(p, ml);
            match rv {
                Rvalue::Use(o) | Rvalue::UnaryOp(_, o) | Rvalue::Cast { operand: o, .. } => {
                    remap_op(o, ml);
                }
                Rvalue::BinaryOp(_, l, r) => {
                    remap_op(l, ml);
                    remap_op(r, ml);
                }
                Rvalue::Ref { place, .. }
                | Rvalue::AddressOf { place, .. }
                | Rvalue::Discriminant(place)
                | Rvalue::Len(place) => remap_place(place, ml),
                Rvalue::Aggregate(_, ops) => {
                    for o in ops {
                        remap_op(o, ml);
                    }
                }
            }
        }
        StatementKind::StorageLive(l) | StatementKind::StorageDead(l) => *l = ml(*l),
        StatementKind::Drop(p) => remap_place(p, ml),
        StatementKind::Nop => {}
    }
}

fn remap_term(
    term: &mut Terminator,
    ml: &impl Fn(LocalId) -> LocalId,
    mb: &impl Fn(BlockId) -> BlockId,
) {
    match &mut term.kind {
        TerminatorKind::Goto { target } => *target = mb(*target),
        TerminatorKind::SwitchInt {
            discr,
            targets,
            otherwise,
        } => {
            remap_op(discr, ml);
            for (_, b) in targets {
                *b = mb(*b);
            }
            *otherwise = mb(*otherwise);
        }
        TerminatorKind::Assert { cond, target, .. } => {
            remap_op(cond, ml);
            *target = mb(*target);
        }
        TerminatorKind::Abort { msg } => remap_op(msg, ml),
        TerminatorKind::Call {
            func,
            args,
            destination,
            target,
        } => {
            if let Callee::Indirect(o) = func {
                remap_op(o, ml);
            }
            for a in args {
                remap_op(a, ml);
            }
            remap_place(destination, ml);
            if let Some(t) = target {
                *t = mb(*t);
            }
        }
        TerminatorKind::Suspend {
            value,
            destination,
            resume,
            ..
        } => {
            remap_op(value, ml);
            remap_place(destination, ml);
            *resume = mb(*resume);
        }
        TerminatorKind::Return | TerminatorKind::Unreachable => {}
    }
}
