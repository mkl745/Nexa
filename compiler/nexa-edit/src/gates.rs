//! `ADR-0009` repair-tier classification (T0–T3) and `ADR-0034` Core ownership/safety write gates.
//!
//! Enforces fail-closed safety fences on all Nexa semantic edits without false positives
//! from comments or string literals (`SEMANTIC_EDITING.md` §6, `ADR-0009`, `ADR-0034`, `ADR-0042`).

use nexa_ast::{
    ComponentBody, ComponentMember, ElseBranch, Expr, ExprKind, Function, FunctionBody, ItemKind,
    Program, Stmt, StmtKind, Type, TypeKind,
};
use nexa_lexer::lex;
use nexa_sema::model::{FnAnalysis, RetOrigin, SemanticModel};
use nexa_sema::symbols::SymbolId;
use nexa_source::FileId;
use nexa_token::TokenKind;

use crate::schema::{Adr0034GateStatus, DiagnosticBrief, EditTier};

/// Retained `ADR-0034` Core ownership/codegen fence diagnostic codes (`ADR-0034`, `ADR-0042`, `AGENT_API.md` §6.2).
pub fn is_core_fence_diag_code(code: &str) -> bool {
    matches!(
        code,
        "E0920"
            | "E0601"
            | "E0603"
            | "E0801"
            | "E0411"
            | "E0401"
            | "E0402"
            | "E0403"
            | "E0404"
            | "E0405"
            | "E0406"
            | "E0407"
            | "E0408"
            | "E0409"
            | "E0410"
            | "E0412"
            | "E0413"
            | "E0414"
            | "E0415"
            | "E0416"
            | "E0417"
            | "E0418"
            | "E0419"
            | "E0420"
            | "E0421"
            | "E0501"
            | "E0502"
            | "E0503"
    )
}

/// Hard Tier-3 unsafe/FFI diagnostic codes (`ADR-0009` §2).
pub fn is_tier3_diag_code(code: &str) -> bool {
    matches!(
        code,
        "E0701" | "E0702" | "E0703" | "E0704" | "E0901" | "E0902"
    )
}

/// Evaluated gate verdict combining `ADR-0009` tier and `ADR-0034` Core ownership gate.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GateEvaluation {
    /// Highest applicable repair tier (`T1`, `T2`, or `T3`).
    pub tier: EditTier,
    /// Normative `ADR-0034` gate verdict.
    pub gate_status: Adr0034GateStatus,
    /// Detected `ADR-0034` Core fence flags (sorted, deduplicated).
    pub core_flags: Vec<String>,
    /// Detected `ADR-0009` Tier 3 hard-block reasons (sorted, deduplicated).
    pub tier3_reasons: Vec<String>,
}

/// Security- and behavior-sensitive identifier terms (`ADR-0009` T3 hard-block, Contract §13).
const TIER3_SECURITY_IDENTIFIERS: &[&str] = &[
    "authenticate",
    "authenticate_user",
    "authorize",
    "authorize_request",
    "auth_token",
    "verify_password",
    "hash_password",
    "encrypt_secret",
    "decrypt_secret",
    "hmac_sha256",
    "sign_token",
    "verify_signature",
    "charge_payment",
    "process_payment",
    "transfer_funds",
    "commit_tx",
    "persist_record",
    "spawn_thread",
    "spawn_blocking",
    "thread_spawn",
    "atomic_swap",
    "unsafe_ptr",
];

/// Returns true if `ident` is a security/concurrency behavior-sensitive identifier (`ADR-0009` T3).
pub fn is_tier3_security_identifier(ident: &str) -> bool {
    let lower = ident.to_ascii_lowercase();
    TIER3_SECURITY_IDENTIFIERS.contains(&lower.as_str())
        || lower.starts_with("auth_")
        || lower.ends_with("_auth")
        || lower.starts_with("crypto_")
        || lower.starts_with("encrypt_")
        || lower.starts_with("decrypt_")
        || lower.starts_with("payment_")
        || lower.starts_with("persist_")
}

/// Scans actual code tokens (excluding comments and string/char literals!) for
/// `ADR-0009` Tier 3 behavior-sensitive constructs.
pub fn detect_tier3_in_code(file_id: FileId, source: &str) -> Vec<String> {
    let lexed = lex(file_id, source);
    let mut reasons = Vec::new();
    for tok in &lexed.tokens {
        match tok.kind {
            TokenKind::Unsafe => {
                reasons.push("t3_unsafe_construct".to_string());
            }
            TokenKind::Extern => {
                reasons.push("t3_extern_ffi_boundary".to_string());
            }
            TokenKind::Identifier if tok.text == "repr" => {
                reasons.push("t3_repr_c_ffi".to_string());
            }
            TokenKind::Identifier if is_tier3_security_identifier(&tok.text) => {
                reasons.push(format!("t3_security_sensitive:{}", tok.text));
            }
            _ => {}
        }
    }
    reasons.sort();
    reasons.dedup();
    reasons
}

/// Scans actual code tokens (excluding comments and string literals!) and AST for
/// `ADR-0034` Core ownership/safety fence shapes.
pub fn detect_core_fence_shapes_in_code(file_id: FileId, source: &str) -> Vec<String> {
    let lexed = lex(file_id, source);
    let mut flags = Vec::new();
    for (i, tok) in lexed.tokens.iter().enumerate() {
        match tok.kind {
            TokenKind::Unsafe => {
                flags.push("core_fence:unsafe".to_string());
            }
            TokenKind::Extern => {
                flags.push("core_fence:extern_ffi".to_string());
            }
            TokenKind::Async | TokenKind::Await => {
                flags.push("core_fence:async_await_boundary".to_string());
            }
            TokenKind::Star => {
                if matches!(
                    lexed.tokens.get(i + 1).map(|t| t.kind),
                    Some(TokenKind::Const | TokenKind::Mut)
                ) {
                    flags.push("core_fence:raw_pointer".to_string());
                }
            }
            TokenKind::Less => {
                if i > 0 {
                    let prev = lexed.tokens[i - 1].text.as_str();
                    if matches!(
                        prev,
                        "State" | "Shared" | "Mutex" | "RefCell" | "LocalCell" | "Box" | "Secret"
                    ) {
                        flags.push(format!("core_fence:type_{prev}"));
                    }
                }
            }
            TokenKind::Identifier if tok.text == "new_async" => {
                flags.push("core_fence:handler_new_async".to_string());
            }
            _ => {}
        }
    }

    let parsed = nexa_parser::parse(file_id, source, nexa_ast::Surface::Mixed);
    scan_program_for_core_fence(&parsed.program, &mut flags);

    flags.sort();
    flags.dedup();
    flags
}

/// Scans a parsed AST program for UI `state`/`view`, `defer`, `extern`, `#[repr(C)]`, and `async fn`.
pub fn scan_program_for_core_fence(program: &Program, flags: &mut Vec<String>) {
    for item in &program.items {
        match &item.kind {
            ItemKind::Extern(_) => flags.push("core_fence:extern_block".to_string()),
            ItemKind::Impl(imp) => {
                for m in &imp.items {
                    if let nexa_ast::ImplItem::Function(f) = m {
                        scan_function_for_core_fence(f, flags);
                    }
                }
            }
            ItemKind::Component(comp) => match &comp.body {
                ComponentBody::Full(full) => {
                    for m in &full.members {
                        match m {
                            ComponentMember::State(_) => {
                                flags.push("core_fence:ui_component_state".to_string());
                            }
                            ComponentMember::Let(stmt) => {
                                scan_stmt_for_core_fence(stmt, flags);
                            }
                            ComponentMember::Hook(hook) => {
                                scan_block_for_core_fence(&hook.body, flags);
                            }
                        }
                    }
                    flags.push("core_fence:ui_component_view".to_string());
                }
                ComponentBody::Short(_) => {
                    flags.push("core_fence:ui_component_view".to_string());
                }
            },
            ItemKind::Function(f) => scan_function_for_core_fence(f, flags),
            _ => {}
        }
        for attr in &item.attributes {
            let name = attr.path.display_name();
            if name == "repr" {
                flags.push("core_fence:repr_attribute".to_string());
            }
        }
    }
}

fn scan_function_for_core_fence(f: &Function, flags: &mut Vec<String>) {
    if f.is_async {
        flags.push("core_fence:async_fn".to_string());
    }
    for p in &f.params {
        scan_type_for_core_fence(&p.ty, flags);
    }
    if let Some(ret) = &f.return_type {
        scan_type_for_core_fence(ret, flags);
    }
    if let Some(body) = &f.body {
        match body {
            FunctionBody::Block(b) => scan_block_for_core_fence(b, flags),
            FunctionBody::Expression(e) => scan_expr_for_core_fence(e, flags),
        }
    }
}

pub fn scan_block_for_core_fence(block: &nexa_ast::Block, flags: &mut Vec<String>) {
    for stmt in &block.statements {
        scan_stmt_for_core_fence(stmt, flags);
    }
    if let Some(tail) = &block.tail {
        scan_expr_for_core_fence(tail, flags);
    }
}

fn scan_stmt_for_core_fence(stmt: &Stmt, flags: &mut Vec<String>) {
    match &stmt.kind {
        StmtKind::Let {
            ty, initializer, ..
        } => {
            if let Some(t) = ty {
                scan_type_for_core_fence(t, flags);
            }
            scan_expr_for_core_fence(initializer, flags);
        }
        StmtKind::Const(c) => {
            if let Some(t) = &c.ty {
                scan_type_for_core_fence(t, flags);
            }
            if let Some(v) = &c.value {
                scan_expr_for_core_fence(v, flags);
            }
        }
        StmtKind::Expr { expr, .. } => scan_expr_for_core_fence(expr, flags),
        StmtKind::Defer(e) => {
            flags.push("core_fence:defer_statement".to_string());
            scan_expr_for_core_fence(e, flags);
        }
        StmtKind::Error => {}
    }
}

fn scan_expr_for_core_fence(expr: &Expr, flags: &mut Vec<String>) {
    match &expr.kind {
        ExprKind::Unsafe(b) => {
            flags.push("core_fence:unsafe_block".to_string());
            scan_block_for_core_fence(b, flags);
        }
        ExprKind::Async { block, .. } => {
            flags.push("core_fence:async_block".to_string());
            scan_block_for_core_fence(block, flags);
        }
        ExprKind::Await(inner) => {
            flags.push("core_fence:await_expr".to_string());
            scan_expr_for_core_fence(inner, flags);
        }
        ExprKind::Try(inner) => scan_expr_for_core_fence(inner, flags),
        ExprKind::Block(b) => scan_block_for_core_fence(b, flags),
        ExprKind::If {
            condition,
            then_branch,
            else_branch,
        } => {
            scan_expr_for_core_fence(condition, flags);
            scan_block_for_core_fence(then_branch, flags);
            if let Some(eb) = else_branch {
                match eb {
                    ElseBranch::Block(b) => scan_block_for_core_fence(b, flags),
                    ElseBranch::If(e) => scan_expr_for_core_fence(e, flags),
                }
            }
        }
        ExprKind::Match { scrutinee, arms } => {
            scan_expr_for_core_fence(scrutinee, flags);
            for arm in arms {
                if let Some(g) = &arm.guard {
                    scan_expr_for_core_fence(g, flags);
                }
                scan_expr_for_core_fence(&arm.body, flags);
            }
        }
        ExprKind::While { condition, body } => {
            scan_expr_for_core_fence(condition, flags);
            scan_block_for_core_fence(body, flags);
        }
        ExprKind::Loop { body } => scan_block_for_core_fence(body, flags),
        ExprKind::For { iterator, body, .. } => {
            scan_expr_for_core_fence(iterator, flags);
            scan_block_for_core_fence(body, flags);
        }
        ExprKind::Return(Some(e)) | ExprKind::Break(Some(e)) => scan_expr_for_core_fence(e, flags),
        ExprKind::Closure { params, body, .. } => {
            for p in params {
                if let Some(ty) = &p.ty {
                    scan_type_for_core_fence(ty, flags);
                }
            }
            match body {
                nexa_ast::ClosureBody::Expression(e) => scan_expr_for_core_fence(e, flags),
                nexa_ast::ClosureBody::Block(b) => scan_block_for_core_fence(b, flags),
            }
        }
        ExprKind::Call { callee, args } => {
            scan_expr_for_core_fence(callee, flags);
            for a in args {
                scan_expr_for_core_fence(a, flags);
            }
        }
        ExprKind::Unary { expr: inner, .. } | ExprKind::Field { target: inner, .. } => {
            scan_expr_for_core_fence(inner, flags);
        }
        ExprKind::Binary { left, right, .. }
        | ExprKind::Assign {
            target: left,
            value: right,
            ..
        }
        | ExprKind::Range {
            start: left,
            end: right,
            ..
        } => {
            scan_expr_for_core_fence(left, flags);
            scan_expr_for_core_fence(right, flags);
        }
        ExprKind::Index { target, index } => {
            scan_expr_for_core_fence(target, flags);
            scan_expr_for_core_fence(index, flags);
        }
        ExprKind::Cast { expr: inner, ty } => {
            scan_expr_for_core_fence(inner, flags);
            scan_type_for_core_fence(ty, flags);
        }
        ExprKind::Tuple(items) | ExprKind::Array(items) => {
            for i in items {
                scan_expr_for_core_fence(i, flags);
            }
        }
        ExprKind::Struct { fields, .. } => {
            for f in fields {
                scan_expr_for_core_fence(&f.value, flags);
            }
        }
        _ => {}
    }
}

/// Checks an AST `Type` for Core ownership fence shapes (`State`, `Shared`, `Mutex`, `RefCell`, `LocalCell`, `Box`, raw pointers).
pub fn scan_type_for_core_fence(ty: &Type, flags: &mut Vec<String>) {
    match &ty.kind {
        TypeKind::Pointer { .. } => {
            flags.push("core_fence:raw_pointer_type".to_string());
        }
        TypeKind::Reference { inner, .. } => scan_type_for_core_fence(inner, flags),
        TypeKind::Function {
            params,
            return_type,
        } => {
            for p in params {
                scan_type_for_core_fence(p, flags);
            }
            scan_type_for_core_fence(return_type, flags);
        }
        TypeKind::Tuple(elems) => {
            for e in elems {
                scan_type_for_core_fence(e, flags);
            }
        }
        TypeKind::Array { element, .. } | TypeKind::Slice(element) => {
            scan_type_for_core_fence(element, flags);
        }
        TypeKind::Path(p) => {
            if let Some(last) = p.segments.last() {
                let name = last.as_str();
                if matches!(
                    name,
                    "State" | "Shared" | "Mutex" | "RefCell" | "LocalCell" | "Box" | "Secret"
                ) {
                    flags.push(format!("core_fence:type_{name}"));
                }
            }
            for a in &p.generic_args {
                scan_type_for_core_fence(a, flags);
            }
        }
        TypeKind::Never | TypeKind::Error => {}
    }
}

/// Checks a `nexa-sema` `FnAnalysis` and `SemanticModel` for retained `ADR-0034` Core ownership shapes.
pub fn inspect_fn_analysis_core_fence(
    model: &SemanticModel,
    fn_sym: SymbolId,
    analysis: &FnAnalysis,
) -> Vec<String> {
    let mut flags = Vec::new();
    if !analysis.awaits.is_empty() {
        flags.push("core_fence:sema_awaits_non_empty".to_string());
    }
    if matches!(analysis.ret_origin, Some(RetOrigin::Ambiguous(_, _))) {
        flags.push("core_fence:sema_ambiguous_ret_origin_E0411".to_string());
    }
    for mv in &analysis.moves {
        if !mv.place.fields.is_empty() {
            flags.push("core_fence:sema_partial_move".to_string());
        }
    }
    for &ty_id in analysis.local_types.values() {
        let rendered = model.types.display(ty_id);
        if rendered.contains("State<")
            || rendered.contains("Shared<")
            || rendered.contains("Mutex<")
            || rendered.contains("RefCell<")
            || rendered.contains("LocalCell<")
            || rendered.starts_with("*const ")
            || rendered.starts_with("*mut ")
        {
            flags.push(format!("core_fence:sema_local_ownership_type:{rendered}"));
        }
    }
    for p in &analysis.sig.params {
        let rendered = model.types.display(p.ty);
        if rendered.contains("State<")
            || rendered.contains("Shared<")
            || rendered.contains("Mutex<")
            || rendered.contains("RefCell<")
            || rendered.contains("LocalCell<")
            || rendered.starts_with("*const ")
            || rendered.starts_with("*mut ")
        {
            flags.push(format!("core_fence:sema_param_ownership_type:{rendered}"));
        }
    }
    if let Some(ret_ty) = analysis.sig.ret {
        let rendered = model.types.display(ret_ty);
        if rendered.contains("State<")
            || rendered.contains("Shared<")
            || rendered.contains("Mutex<")
            || rendered.contains("RefCell<")
            || rendered.contains("LocalCell<")
            || rendered.starts_with("*const ")
            || rendered.starts_with("*mut ")
        {
            flags.push(format!("core_fence:sema_return_ownership_type:{rendered}"));
        }
    }
    if let Some(sym) = model.symbols.symbols().iter().find(|s| s.id == fn_sym)
        && is_tier3_security_identifier(&sym.name)
    {
        flags.push(format!("t3_security_sensitive:{}", sym.name));
    }
    flags.sort();
    flags.dedup();
    flags
}

/// Evaluates the combined `ADR-0009` + `ADR-0034` gate status for an edit plan.
pub fn evaluate_gates(
    base_tier: EditTier,
    diagnostics_before: &[DiagnosticBrief],
    diagnostics_introduced: &[DiagnosticBrief],
    extra_core_flags: &[String],
    tier3_reasons: &[String],
) -> GateEvaluation {
    let mut core_flags: Vec<String> = extra_core_flags.to_vec();
    let mut t3_reasons: Vec<String> = tier3_reasons.to_vec();

    for d in diagnostics_before
        .iter()
        .chain(diagnostics_introduced.iter())
    {
        if is_core_fence_diag_code(&d.code) {
            core_flags.push(format!("diag:{}", d.code));
        }
        if is_tier3_diag_code(&d.code) {
            t3_reasons.push(format!("diag:{}", d.code));
        }
    }

    core_flags.sort();
    core_flags.dedup();
    t3_reasons.sort();
    t3_reasons.dedup();

    // Tier 3 ALWAYS dominates (hard-blocked).
    if base_tier == EditTier::T3 || !t3_reasons.is_empty() {
        return GateEvaluation {
            tier: EditTier::T3,
            gate_status: Adr0034GateStatus::BlockedT3,
            core_flags,
            tier3_reasons: t3_reasons,
        };
    }

    // Retained ADR-0034 Core fence diagnostics (`E0920`, `E0601`, `E0603`, `E0801`, `E04xx`, `E05xx`)
    // ALWAYS block writes fail-closed!
    let has_retained_core_diag = core_flags.iter().any(|f| f.starts_with("diag:"));
    if has_retained_core_diag {
        return GateEvaluation {
            tier: EditTier::T2,
            gate_status: Adr0034GateStatus::GatedByCoreFence,
            core_flags,
            tier3_reasons: t3_reasons,
        };
    }

    // For T2 semantic edits, ANY detected Core ownership/async/State/unsafe shape fails closed!
    if base_tier >= EditTier::T2 && !core_flags.is_empty() {
        return GateEvaluation {
            tier: EditTier::T2,
            gate_status: Adr0034GateStatus::GatedByCoreFence,
            core_flags,
            tier3_reasons: t3_reasons,
        };
    }

    match base_tier {
        EditTier::T0 | EditTier::T1 => GateEvaluation {
            tier: base_tier,
            gate_status: Adr0034GateStatus::Allowed,
            core_flags,
            tier3_reasons: t3_reasons,
        },
        EditTier::T2 => GateEvaluation {
            tier: EditTier::T2,
            gate_status: Adr0034GateStatus::ApprovalRequired,
            core_flags,
            tier3_reasons: t3_reasons,
        },
        EditTier::T3 => GateEvaluation {
            tier: EditTier::T3,
            gate_status: Adr0034GateStatus::BlockedT3,
            core_flags,
            tier3_reasons: t3_reasons,
        },
    }
}
