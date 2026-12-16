//! Deterministic human-readable MIR pretty-printer.

use std::fmt::Write as _;

use crate::ir::*;

/// Formats the entire [`MirProgram`] deterministically.
pub fn dump_program(program: &MirProgram) -> String {
    let mut out = String::new();
    for adt in &program.types.adts {
        let kind = match adt.kind {
            AdtKind::Struct => "struct",
            AdtKind::Enum => "enum",
        };
        let repr = if adt.repr_c { "#[repr(C)] " } else { "" };
        let _ = writeln!(out, "{repr}{kind} {} // {}", adt.display_name, adt.c_name);
        for (i, f) in adt.fields.iter().enumerate() {
            let _ = writeln!(out, "    .{i} ({}): {}", f.name, program.types.format(f.ty));
        }
        for (i, v) in adt.variants.iter().enumerate() {
            let fs: Vec<_> = v.fields.iter().map(|t| program.types.format(*t)).collect();
            let _ = writeln!(out, "    tag {i}: {}({})", v.name, fs.join(", "));
        }
    }
    for ext in &program.externs {
        let ps: Vec<_> = ext
            .params
            .iter()
            .map(|t| program.types.format(*t))
            .collect();
        let _ = writeln!(
            out,
            "extern {:?} fn {}({}) -> {};",
            ext.abi,
            ext.name,
            ps.join(", "),
            program.types.format(ext.ret)
        );
    }
    for f in &program.functions {
        let _ = writeln!(out);
        dump_fn(program, f, &mut out);
    }
    out
}

fn dump_fn(program: &MirProgram, f: &MirFn, out: &mut String) {
    let vis = match f.linkage {
        Linkage::Internal => "",
        Linkage::Exported => "pub ",
    };
    let asyn = if f.is_async { "async " } else { "" };
    let entry = if f.is_entry { " /* entry */" } else { "" };
    let _ = writeln!(
        out,
        "{vis}{asyn}fn {}() -> {} {{{entry}",
        f.mangled_name,
        program.types.format(f.locals[0].ty)
    );
    if let Some(af) = &f.async_frame {
        let caps: Vec<_> = af
            .captured_locals
            .iter()
            .map(|l| format!("_{}", l.0))
            .collect();
        let _ = writeln!(
            out,
            "    // async_frame: states={}, output={}, captured=[{}]",
            af.state_count,
            program.types.format(af.output_ty),
            caps.join(", ")
        );
    }
    for local in &f.locals {
        let mut_kw = if local.mutable { "mut " } else { "" };
        let name = local
            .name
            .as_deref()
            .map(|n| format!(" // {n}"))
            .unwrap_or_default();
        let flags = format!(
            " [copy={}, drop={}]",
            local.ownership.is_copy, local.ownership.needs_drop
        );
        let _ = writeln!(
            out,
            "    let {mut_kw}_{}: {};{flags}{name}",
            local.id.0,
            program.types.format(local.ty)
        );
    }
    for (idx, bb) in f.blocks.iter().enumerate() {
        let _ = writeln!(out, "  bb{idx}: {{");
        for stmt in &bb.statements {
            match &stmt.kind {
                StatementKind::Assign(place, rv) => {
                    let _ = writeln!(
                        out,
                        "        {} = {};",
                        fmt_place(place),
                        fmt_rvalue(program, rv)
                    );
                }
                StatementKind::StorageLive(l) => {
                    let _ = writeln!(out, "        StorageLive(_{});", l.0);
                }
                StatementKind::StorageDead(l) => {
                    let _ = writeln!(out, "        StorageDead(_{});", l.0);
                }
                StatementKind::Drop(place) => {
                    let _ = writeln!(out, "        drop({});", fmt_place(place));
                }
                StatementKind::Nop => {
                    let _ = writeln!(out, "        nop;");
                }
            }
        }
        match &bb.terminator {
            None => {
                let _ = writeln!(out, "        <MISSING TERMINATOR>");
            }
            Some(term) => match &term.kind {
                TerminatorKind::Goto { target } => {
                    let _ = writeln!(out, "        goto -> bb{};", target.0);
                }
                TerminatorKind::SwitchInt {
                    discr,
                    targets,
                    otherwise,
                } => {
                    let arms: Vec<_> = targets
                        .iter()
                        .map(|(v, b)| format!("{v}: bb{}", b.0))
                        .collect();
                    let _ = writeln!(
                        out,
                        "        switchInt({}) -> [{}, otherwise: bb{}];",
                        fmt_op(program, discr),
                        arms.join(", "),
                        otherwise.0
                    );
                }
                TerminatorKind::Return => {
                    let _ = writeln!(out, "        return;");
                }
                TerminatorKind::Unreachable => {
                    let _ = writeln!(out, "        unreachable;");
                }
                TerminatorKind::Call {
                    func,
                    args,
                    destination,
                    target,
                } => {
                    let a: Vec<_> = args.iter().map(|x| fmt_op(program, x)).collect();
                    let tgt = target
                        .map(|b| format!("bb{}", b.0))
                        .unwrap_or_else(|| "diverge".into());
                    let _ = writeln!(
                        out,
                        "        {} = {}({}) -> {tgt};",
                        fmt_place(destination),
                        fmt_callee(program, func),
                        a.join(", ")
                    );
                }
                TerminatorKind::Assert {
                    cond,
                    expected,
                    msg,
                    target,
                } => {
                    let _ = writeln!(
                        out,
                        "        assert({} == {expected}, {msg:?}) -> bb{};",
                        fmt_op(program, cond),
                        target.0
                    );
                }
                TerminatorKind::Abort { msg } => {
                    let _ = writeln!(out, "        abort({});", fmt_op(program, msg));
                }
                TerminatorKind::Suspend {
                    value,
                    state,
                    destination,
                    resume,
                } => {
                    let _ = writeln!(
                        out,
                        "        {} = suspend#{}({}) -> bb{};",
                        fmt_place(destination),
                        state,
                        fmt_op(program, value),
                        resume.0
                    );
                }
            },
        }
        let _ = writeln!(out, "  }}");
    }
    let _ = writeln!(out, "}}");
}

fn fmt_place(place: &Place) -> String {
    let mut s = format!("_{}", place.local.0);
    for proj in &place.projections {
        match proj {
            Projection::Deref => s = format!("(*{s})"),
            Projection::Field(i, _) => {
                let _ = write!(s, ".{i}");
            }
            Projection::Index(idx) => {
                let _ = write!(s, "[_{}]", idx.0);
            }
            Projection::VariantField { variant, field, .. } => {
                let _ = write!(s, "@v{variant}.{field}");
            }
        }
    }
    s
}

fn fmt_op(program: &MirProgram, op: &Operand) -> String {
    match op {
        Operand::Copy(p) => format!("copy {}", fmt_place(p)),
        Operand::Move(p) => format!("move {}", fmt_place(p)),
        Operand::Constant(c) => match &c.value {
            MirConstVal::Unit => "const ()".into(),
            MirConstVal::Bool(b) => format!("const {b}"),
            MirConstVal::Int(i) => format!("const {i}: {}", program.types.format(c.ty)),
            MirConstVal::Uint(u) => format!("const {u}: {}", program.types.format(c.ty)),
            MirConstVal::Float(v) => format!("const {v}: {}", program.types.format(c.ty)),
            MirConstVal::Char(ch) => format!("const {ch:?}"),
            MirConstVal::Str(s) => format!("const {s:?}"),
            MirConstVal::Bytes(b) => format!("const b{b:?}"),
            MirConstVal::FnPtr(fid) => {
                let name = program
                    .functions
                    .get(fid.0 as usize)
                    .map(|f| f.mangled_name.as_str())
                    .unwrap_or("?");
                format!("const fn {name}")
            }
        },
    }
}

fn fmt_rvalue(program: &MirProgram, rv: &Rvalue) -> String {
    match rv {
        Rvalue::Use(op) => fmt_op(program, op),
        Rvalue::Ref { mutable, place } => {
            if *mutable {
                format!("&mut {}", fmt_place(place))
            } else {
                format!("&{}", fmt_place(place))
            }
        }
        Rvalue::AddressOf { mutable, place } => {
            if *mutable {
                format!("&raw mut {}", fmt_place(place))
            } else {
                format!("&raw const {}", fmt_place(place))
            }
        }
        Rvalue::UnaryOp(op, x) => format!("{op:?}({})", fmt_op(program, x)),
        Rvalue::BinaryOp(op, l, r) => {
            format!("{op:?}({}, {})", fmt_op(program, l), fmt_op(program, r))
        }
        Rvalue::Cast { kind, operand, ty } => {
            format!(
                "{} as {} ({kind:?})",
                fmt_op(program, operand),
                program.types.format(*ty)
            )
        }
        Rvalue::Aggregate(kind, ops) => {
            let inner: Vec<_> = ops.iter().map(|o| fmt_op(program, o)).collect();
            format!("{kind:?}({})", inner.join(", "))
        }
        Rvalue::Discriminant(p) => format!("discriminant({})", fmt_place(p)),
        Rvalue::Len(p) => format!("len({})", fmt_place(p)),
    }
}

fn fmt_callee(program: &MirProgram, c: &Callee) -> String {
    match c {
        Callee::Direct(id) => program
            .functions
            .get(id.0 as usize)
            .map(|f| f.mangled_name.clone())
            .unwrap_or_else(|| format!("fn#{}", id.0)),
        Callee::Extern(id) => program
            .externs
            .get(id.0 as usize)
            .map(|e| format!("extern {}", e.name))
            .unwrap_or_else(|| format!("extern#{}", id.0)),
        Callee::Indirect(op) => format!("indirect({})", fmt_op(program, op)),
        Callee::Runtime(op) => format!("rt::{op:?}"),
    }
}
