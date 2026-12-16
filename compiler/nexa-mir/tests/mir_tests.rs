use nexa_ast::Surface;
use nexa_hir::lower_to_hir;
use nexa_mir::verify::{
    E_MIR_CFG, E_MIR_OWNERSHIP, E_MIR_REF, E_MIR_TYPE, E_MIR_UNDEF, E_MIR_UNSUPPORTED,
};
use nexa_mir::{
    AggregateKind, BasicBlock, BlockId, Callee, ExternDecl, ExternId, Linkage, LocalDecl, LocalId,
    MirBinaryOp, MirConst, MirConstVal, MirFn, MirFnId, MirProgram, MirTy, MirTyId, MirTypeArena,
    Operand, OptLevel, OwnershipMeta, Place, Rvalue, Statement, StatementKind, Terminator,
    TerminatorKind, compile_hir_to_verified_mir, dump_mir, lower_to_mir, verify_mir,
};
use nexa_parser::parse;
use nexa_sema::analyze_full;
use nexa_sema::model::SourceUnit;
use nexa_source::{SourceMap, Span};

fn compile_src(src: &str, opt: OptLevel) -> (MirProgram, nexa_mir::OptStats) {
    let mut sources = SourceMap::new();
    let file = sources.add_file("test.nx", src);
    let parsed = parse(file, src, Surface::Mixed);
    assert!(!parsed.diagnostics.has_errors(), "{:?}", parsed.diagnostics);
    let analysis = analyze_full(
        vec![SourceUnit {
            file,
            module_path: Vec::new(),
            program: parsed.program,
        }],
        &mut sources,
        Surface::Mixed,
    );
    assert!(
        !analysis.diagnostics.has_errors(),
        "{:?}",
        analysis.diagnostics
    );
    let (hir, hdiags) = lower_to_hir(&analysis);
    assert!(!hdiags.has_errors(), "{:?}", hdiags);
    let (verified, stats) = compile_hir_to_verified_mir(&hir, opt).expect("MIR verify failed");
    (verified.into_inner(), stats)
}

fn minimal_program() -> (MirProgram, MirTyId, MirTyId, MirTyId) {
    let mut types = MirTypeArena::new();
    let unit = types.intern(MirTy::Unit);
    let bool_ty = types.intern(MirTy::Bool);
    let i32_ty = types.intern(MirTy::I32);
    let _u32 = types.intern(MirTy::U32);
    let _usize = types.intern(MirTy::Usize);
    let prog = MirProgram {
        types,
        functions: vec![MirFn {
            id: MirFnId(0),
            source_name: "f".into(),
            module_path: Vec::new(),
            mangled_name: "nx_u_f".into(),
            linkage: Linkage::Internal,
            is_entry: false,
            is_async: false,
            async_frame: None,
            arg_count: 0,
            locals: vec![LocalDecl {
                id: LocalId(0),
                ty: i32_ty,
                name: None,
                mutable: true,
                mode: None,
                ownership: OwnershipMeta {
                    is_copy: true,
                    needs_drop: false,
                    is_view: false,
                    is_temp: true,
                },
                span: Span::default(),
            }],
            blocks: vec![BasicBlock {
                statements: vec![Statement {
                    kind: StatementKind::Assign(
                        Place::local(LocalId(0)),
                        Rvalue::Use(Operand::Constant(MirConst {
                            ty: i32_ty,
                            value: MirConstVal::Int(0),
                        })),
                    ),
                    span: Span::default(),
                }],
                terminator: Some(Terminator {
                    kind: TerminatorKind::Return,
                    span: Span::default(),
                }),
            }],
            span: Span::default(),
        }],
        externs: Vec::new(),
        entry: None,
    };
    (prog, unit, bool_ty, i32_ty)
}

fn assert_rejected(prog: MirProgram, expected_code: &str) {
    let err = verify_mir(prog).expect_err(&format!("expected verifier error {expected_code}"));
    assert!(
        err.as_slice().iter().any(|d| d.code == expected_code),
        "expected {expected_code}, got: {:?}",
        err.as_slice()
            .iter()
            .map(|d| (&d.code, &d.message))
            .collect::<Vec<_>>()
    );
}

#[test]
fn rejects_invalid_cfg_edge_e0910() {
    let (mut p, _, _, _) = minimal_program();
    p.functions[0].blocks[0].terminator = Some(Terminator {
        kind: TerminatorKind::Goto {
            target: BlockId(42),
        },
        span: Span::default(),
    });
    assert_rejected(p, E_MIR_CFG);
}

#[test]
fn rejects_missing_terminator_e0910() {
    let (mut p, _, _, _) = minimal_program();
    p.functions[0].blocks[0].terminator = None;
    assert_rejected(p, E_MIR_CFG);
}

#[test]
fn rejects_type_mismatch_e0911() {
    let (mut p, _, bool_ty, _) = minimal_program();
    p.functions[0].blocks[0].statements[0].kind = StatementKind::Assign(
        Place::local(LocalId(0)),
        Rvalue::Use(Operand::Constant(MirConst {
            ty: bool_ty,
            value: MirConstVal::Bool(true),
        })),
    );
    assert_rejected(p, E_MIR_TYPE);
}

#[test]
fn rejects_uninitialized_read_and_return_e0912() {
    let (mut p, _, _, i32_ty) = minimal_program();
    // Return without initializing `_0: I32`.
    p.functions[0].blocks[0].statements.clear();
    assert_rejected(p, E_MIR_UNDEF);

    // Read a local whose storage is dead.
    let (mut p2, _, _, _) = minimal_program();
    p2.functions[0].locals.push(LocalDecl {
        id: LocalId(1),
        ty: i32_ty,
        name: Some("x".into()),
        mutable: false,
        mode: None,
        ownership: OwnershipMeta {
            is_copy: true,
            needs_drop: false,
            is_view: false,
            is_temp: false,
        },
        span: Span::default(),
    });
    p2.functions[0].blocks[0].statements = vec![
        Statement {
            kind: StatementKind::StorageLive(LocalId(1)),
            span: Span::default(),
        },
        Statement {
            kind: StatementKind::Assign(
                Place::local(LocalId(1)),
                Rvalue::Use(Operand::Constant(MirConst {
                    ty: i32_ty,
                    value: MirConstVal::Int(1),
                })),
            ),
            span: Span::default(),
        },
        Statement {
            kind: StatementKind::StorageDead(LocalId(1)),
            span: Span::default(),
        },
        Statement {
            kind: StatementKind::Assign(
                Place::local(LocalId(0)),
                Rvalue::Use(Operand::Copy(Place::local(LocalId(1)))),
            ),
            span: Span::default(),
        },
    ];
    assert_rejected(p2, E_MIR_UNDEF);
}

#[test]
fn rejects_use_after_move_and_double_drop_e0913() {
    let (mut p, unit, _, _) = minimal_program();
    let str_ty = p.types.intern(MirTy::String);
    p.functions[0].locals[0].ty = unit;
    p.functions[0].arg_count = 1;
    p.functions[0].locals.push(LocalDecl {
        id: LocalId(1),
        ty: str_ty,
        name: Some("s".into()),
        mutable: false,
        mode: None,
        ownership: OwnershipMeta {
            is_copy: false,
            needs_drop: true,
            is_view: false,
            is_temp: false,
        },
        span: Span::default(),
    });
    p.functions[0].blocks[0].statements = vec![
        Statement {
            kind: StatementKind::Drop(Place::local(LocalId(1))),
            span: Span::default(),
        },
        Statement {
            kind: StatementKind::Drop(Place::local(LocalId(1))),
            span: Span::default(),
        },
    ];
    assert_rejected(p, E_MIR_OWNERSHIP);
}

#[test]
fn rejects_invalid_reference_and_oob_ids_e0914() {
    // 1. Out-of-bounds local / callee are rejected.
    let (mut p, _, _, i32_ty) = minimal_program();
    p.functions[0].blocks[0].statements[0].kind = StatementKind::Assign(
        Place::local(LocalId(77)),
        Rvalue::Aggregate(AggregateKind::Tuple, Vec::new()),
    );
    assert!(verify_mir(p).is_err());

    let (mut p2, _, _, _) = minimal_program();
    p2.functions[0].blocks[0].terminator = Some(Terminator {
        kind: TerminatorKind::Call {
            func: Callee::Direct(MirFnId(99)),
            args: Vec::new(),
            destination: Place::local(LocalId(0)),
            target: None,
        },
        span: Span::default(),
    });
    assert!(verify_mir(p2).is_err());

    // 2. Mutable reference to an immutable local -> E0914.
    let (mut p3, _, _, _) = minimal_program();
    let mut_ref_i32 = p3.types.intern(MirTy::MutRef(i32_ty));
    p3.functions[0].locals[0].ty = mut_ref_i32;
    p3.functions[0].arg_count = 1;
    p3.functions[0].locals.push(LocalDecl {
        id: LocalId(1),
        ty: i32_ty,
        name: Some("imm".into()),
        mutable: false,
        mode: None,
        ownership: OwnershipMeta {
            is_copy: true,
            needs_drop: false,
            is_view: false,
            is_temp: false,
        },
        span: Span::default(),
    });
    p3.functions[0].blocks[0].statements[0].kind = StatementKind::Assign(
        Place::local(LocalId(0)),
        Rvalue::Ref {
            mutable: true,
            place: Place::local(LocalId(1)),
        },
    );
    assert_rejected(p3, E_MIR_REF);

    // 3. Returning a reference to a local variable -> E0914.
    let (mut p4, _, _, _) = minimal_program();
    let ref_i32 = p4.types.intern(MirTy::Ref(i32_ty));
    p4.functions[0].locals[0].ty = ref_i32;
    p4.functions[0].locals.push(LocalDecl {
        id: LocalId(1),
        ty: i32_ty,
        name: Some("loc".into()),
        mutable: false,
        mode: None,
        ownership: OwnershipMeta {
            is_copy: true,
            needs_drop: false,
            is_view: false,
            is_temp: false,
        },
        span: Span::default(),
    });
    p4.functions[0].blocks[0].statements = vec![
        Statement {
            kind: StatementKind::Assign(
                Place::local(LocalId(1)),
                Rvalue::Use(Operand::Constant(MirConst {
                    ty: i32_ty,
                    value: MirConstVal::Int(5),
                })),
            ),
            span: Span::default(),
        },
        Statement {
            kind: StatementKind::Assign(
                Place::local(LocalId(0)),
                Rvalue::Ref {
                    mutable: false,
                    place: Place::local(LocalId(1)),
                },
            ),
            span: Span::default(),
        },
    ];
    assert_rejected(p4, E_MIR_REF);
}

#[test]
fn rejects_unsupported_lowering_state_e0915() {
    // Non-FFI-safe `String` in extern "C" declaration.
    let (mut p, _, _, i32_ty) = minimal_program();
    let string_ty = p.types.intern(MirTy::String);
    p.externs.push(ExternDecl {
        id: ExternId(0),
        name: "bad_c_fn".into(),
        abi: "C".into(),
        params: vec![string_ty],
        ret: i32_ty,
        span: Span::default(),
    });
    assert_rejected(p, E_MIR_UNSUPPORTED);

    // `MirTy::Error` left in a local.
    let (mut p2, _, _, _) = minimal_program();
    let err_ty = p2.types.intern(MirTy::Error);
    p2.functions[0].locals[0].ty = err_ty;
    assert_rejected(p2, E_MIR_UNSUPPORTED);
}

#[test]
fn rejects_recursive_monomorphization_depth_limit() {
    let src = "\
struct Wrap<T> { inner: T }
fn boom<T>(take x: T) -> I32 {
    boom(Wrap::<T> { inner: x })
}
pub fn run() -> I32 = boom(1)";
    let mut sources = SourceMap::new();
    let file = sources.add_file("rec.nx", src);
    let parsed = parse(file, src, Surface::Mixed);
    assert!(!parsed.diagnostics.has_errors(), "{:?}", parsed.diagnostics);
    let analysis = analyze_full(
        vec![SourceUnit {
            file,
            module_path: Vec::new(),
            program: parsed.program,
        }],
        &mut sources,
        Surface::Mixed,
    );
    if !analysis.diagnostics.has_errors() {
        let (hir, hdiags) = lower_to_hir(&analysis);
        if !hdiags.has_errors() {
            let (_, mdiags) = lower_to_mir(&hir);
            assert!(
                mdiags
                    .as_slice()
                    .iter()
                    .any(|d| d.code == E_MIR_UNSUPPORTED),
                "expected {E_MIR_UNSUPPORTED} on infinite generic recursion, got {:?}",
                mdiags
            );
        }
    }
}

#[test]
fn optimizations_fold_simplify_dce_and_inline() {
    let src = "\
fn tiny(x: I32) -> I32 = x + 1
pub fn compute(x: I32) -> I32 {
    let c = 2 + 3 * 4
    let s = x + 0
    let unused = 99
    let _ = unused
    let branch = if true { s } else { 777 }
    tiny(branch + c)
}";
    let (_, stats_o0) = compile_src(src, OptLevel::O0);
    assert_eq!(stats_o0.total(), 0);

    let (mir_o1, stats_o1) = compile_src(src, OptLevel::O1);
    assert!(stats_o1.constants_folded > 0, "o1 stats: {stats_o1:?}");
    assert!(stats_o1.ops_simplified > 0, "o1 stats: {stats_o1:?}");
    assert!(stats_o1.dead_stmts_removed > 0, "o1 stats: {stats_o1:?}");
    assert!(
        stats_o1.branches_folded > 0 || stats_o1.blocks_removed > 0,
        "o1 stats: {stats_o1:?}"
    );
    assert_eq!(stats_o1.calls_inlined, 0, "O1 must not inline");
    assert!(!dump_mir(&mir_o1).contains("777"));

    let (_, stats_o2) = compile_src(src, OptLevel::O2);
    assert!(stats_o2.calls_inlined > 0, "o2 stats: {stats_o2:?}");
}

#[test]
fn constant_folding_does_not_fold_overflowing_arithmetic() {
    let (mut p, _, _, i32_ty) = minimal_program();
    p.functions[0].blocks[0].statements[0].kind = StatementKind::Assign(
        Place::local(LocalId(0)),
        Rvalue::BinaryOp(
            MirBinaryOp::Add,
            Operand::Constant(MirConst {
                ty: i32_ty,
                value: MirConstVal::Int(i32::MAX as i128),
            }),
            Operand::Constant(MirConst {
                ty: i32_ty,
                value: MirConstVal::Int(1),
            }),
        ),
    );
    let verified = verify_mir(p).expect("valid mir");
    let (opt, stats) = nexa_mir::optimize_and_verify(verified, OptLevel::O1).unwrap();
    assert_eq!(stats.constants_folded, 0, "must not fold overflowing add");
    assert!(dump_mir(opt.program()).contains("Add("));
}
