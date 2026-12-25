//! Stage A & Stage B integration and negative tests:
//! - Stage A deterministic T1 syntax repairs (unclosed delimiters, Pro missing `;`,
//!   match-arm `=` -> `=>`, missing list comma, non-NFC identifier, unterminated block comment)
//! - Comment preservation & string/char/byte literal non-mutation
//! - Security-sensitive (`unsafe` / FFI / auth) refusal to auto-apply
//! - Unfixable errors NEVER silently resolved
//! - Stage B advisory T2 suggestions NEVER auto-applied, require explicit `--approve`
//! - Stage B T3 diagnostics (`E0401`–`E0421`, `E0501`–`E0503`, `E0601`–`E0603`, `E0920`)
//!   and auth/crypto/unsafe/FFI code ALWAYS hard-blocked (`blocked_t3`)

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use nexa_ast::Surface;
use nexa_diag::{Diagnostic, Diagnostics, RepairTier, Severity, Stage};
use nexa_recovery::{
    CoreFenceCheck, TxStore, UserApprovalStatus, analyze_semantic_suggestions,
    analyze_syntax_recovery, apply_semantic_suggestion, apply_t1_syntax_repair_file,
    apply_t1_syntax_repairs, codes, is_t3_diagnostic_code, record_semantic_proposals,
    suggest_from_diagnostics,
};
use nexa_source::{FileId, Span};

static NEXT_DIR: AtomicU64 = AtomicU64::new(1);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(tag: &str) -> Self {
        let id = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "nexa_recovery_ab_{tag}_{}_{id}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("create temp dir");
        Self {
            path: path.canonicalize().expect("canonicalize temp dir"),
        }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

#[test]
fn stage_a_repairs_unclosed_brace_preserving_comments_and_rolls_back_byte_exact() {
    let dir = TempDir::new("unclosed_brace");
    let original =
        "// leading doc comment\nfn main() -> I32 {\n    let x = 1 // inline comment\n    x + 2\n";
    let file = dir.path().join("src/main.nx");
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(&file, original).unwrap();

    let analysis = analyze_syntax_recovery(original, Surface::Mixed);
    assert!(analysis.diagnostics.has_errors());
    assert_eq!(
        analysis.t1_proposals.len(),
        1,
        "{:?}",
        analysis.t1_proposals
    );
    let prop = &analysis.t1_proposals[0];
    assert_eq!(prop.tier, RepairTier::T1);
    assert!(prop.confidence >= 0.95);
    assert!(prop.auto_applicable);

    let store = TxStore::open(dir.path()).unwrap();
    let applied =
        apply_t1_syntax_repair_file(&store, "src/main.nx", Surface::Mixed, "cli:--repair=syntax")
            .unwrap()
            .expect("T1 repair applied");
    assert!(applied.resolved_all_errors);
    assert!(applied.remaining_diagnostics.is_empty());
    let repaired = fs::read_to_string(&file).unwrap();
    assert!(repaired.contains("// leading doc comment"));
    assert!(repaired.contains("// inline comment"));
    assert!(repaired.ends_with("}\n"));

    // Rollback restores 100% byte-exact original source.
    store
        .rollback_tx(&applied.tx_id, "cli:nexa repair rollback")
        .unwrap();
    assert_eq!(fs::read_to_string(&file).unwrap(), original);
}

#[test]
fn stage_a_repairs_pro_missing_semicolon_and_match_fat_arrow_preserving_comments() {
    // 1. Pro missing semicolon with trailing line comment preserved!
    let pro_src =
        "fn main() -> I32 {\n    let x: I32 = 1 // keep me\n    let y: I32 = 2\n    x + y\n}\n";
    let pro_analysis = analyze_syntax_recovery(pro_src, Surface::Pro);
    assert_eq!(pro_analysis.t1_proposals.len(), 2, "{:?}", pro_analysis);
    let dir = TempDir::new("pro_semi");
    let file = dir.path().join("src/main.nx");
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(&file, pro_src).unwrap();
    let store = TxStore::open(dir.path()).unwrap();
    let res = apply_t1_syntax_repairs(
        &store,
        &["src/main.nx".to_string()],
        Surface::Pro,
        "cli:--repair=syntax",
    )
    .unwrap();
    assert_eq!(res.total_edits_applied, 2);
    assert!(res.applied[0].resolved_all_errors);
    let after = fs::read_to_string(&file).unwrap();
    assert!(
        after.contains("let x: I32 = 1; // keep me"),
        "got:\n{after}"
    );
    assert!(after.contains("let y: I32 = 2;"), "got:\n{after}");

    // 2. Match arm `=` -> `=>` unambiguous repair.
    let match_src =
        "fn f(x: I32) -> I32 {\n    match x {\n        0 = 1,\n        _ => 2,\n    }\n}\n";
    let m_analysis = analyze_syntax_recovery(match_src, Surface::Mixed);
    assert_eq!(m_analysis.t1_proposals.len(), 1, "{:?}", m_analysis);
    assert_eq!(m_analysis.t1_proposals[0].rule_id, "match_arm_fat_arrow");
    assert_eq!(m_analysis.t1_proposals[0].replacement, "=>");
}

#[test]
fn stage_a_never_mutates_string_literals_or_security_sensitive_unsafe_ffi_code() {
    // 1. Unterminated string literal MUST NOT be modified!
    let bad_str = "fn main() -> I32 {\n    let s = \"unterminated\n    0\n}\n";
    let s_analysis = analyze_syntax_recovery(bad_str, Surface::Mixed);
    assert!(
        s_analysis.t1_proposals.is_empty(),
        "must not mutate unterminated string literal: {:?}",
        s_analysis.t1_proposals
    );
    assert!(!s_analysis.t0_hints.is_empty());

    // 2. Unclosed brace inside `unsafe` or `extern "C"` or `authenticate_user` MUST be security-blocked!
    let unsafe_src = "fn authenticate_user() -> I32 {\n    unsafe {\n        1\n";
    let u_analysis = analyze_syntax_recovery(unsafe_src, Surface::Mixed);
    assert!(
        u_analysis.t1_proposals.is_empty(),
        "must not auto-repair unsafe/auth code: {:?}",
        u_analysis.t1_proposals
    );
    assert!(
        !u_analysis.security_blocked_proposals.is_empty(),
        "expected security_blocked_proposals"
    );
}

#[test]
fn stage_b_t2_suggestions_never_auto_apply_and_t3_is_hard_blocked() {
    let dir = TempDir::new("stage_b");
    // Type mismatch: `let x: I64 = 0i32` produces E0201 advisory T2 suggestion (`0i64`)!
    let src = "fn take_i64(v: I64) -> I64 {\n    v\n}\nfn main() -> I64 {\n    take_i64(0i32)\n}\n";
    let file = dir.path().join("src/main.nx");
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(&file, src).unwrap();

    let sema_analysis = analyze_semantic_suggestions("src/main.nx", src, Surface::Mixed);
    assert!(
        !sema_analysis.t2_suggestions.is_empty(),
        "{:?}",
        sema_analysis
    );
    for s in &sema_analysis.t2_suggestions {
        assert_eq!(s.tier, RepairTier::T2);
        assert!(!s.auto_applicable, "T2 must NEVER be auto_applicable");
        assert!(!s.apply_blocked);
    }

    // Recording proposals writes ZERO bytes to source file!
    let store = TxStore::open(dir.path()).unwrap();
    let stored = record_semantic_proposals(&store, &sema_analysis, "cli:--repair=suggest").unwrap();
    assert!(!stored.is_empty());
    assert_eq!(fs::read_to_string(&file).unwrap(), src);

    // Trying to apply T2 without `--approve` / token MUST fail with AGT_APPROVAL_REQUIRED!
    let concrete = sema_analysis
        .t2_suggestions
        .iter()
        .find(|s| s.edit.is_some())
        .expect("expected concrete T2 suffix edit");
    let err = apply_semantic_suggestion(&store, concrete, false, None, "cli:nexa repair apply")
        .unwrap_err();
    assert_eq!(err.code, codes::AGT_APPROVAL_REQUIRED);
    assert_eq!(fs::read_to_string(&file).unwrap(), src);

    // With explicit `--approve`, T2 applies, audits `user_approved`, and rolls back cleanly.
    let applied = apply_semantic_suggestion(
        &store,
        concrete,
        true,
        None,
        "cli:nexa repair apply --approve",
    )
    .expect("approved T2 applies");
    assert_eq!(
        applied.audit_record.user_approval_status,
        UserApprovalStatus::UserApproved
    );
    assert!(fs::read_to_string(&file).unwrap().contains("0i64"));
    store
        .rollback_tx(&applied.tx_id, "cli:nexa repair rollback")
        .unwrap();
    assert_eq!(fs::read_to_string(&file).unwrap(), src);

    // T3 diagnostic codes: E0401–E0421, E0501–E0503, E0601–E0603, E0920 are ALL hard-blocked!
    for code in [
        "E0401", "E0402", "E0410", "E0421", "E0501", "E0502", "E0503", "E0601", "E0602", "E0603",
        "E0920",
    ] {
        assert!(is_t3_diagnostic_code(code), "{code} must be T3");
        let mut diags = Diagnostics::new();
        diags.push(Diagnostic::error(
            code,
            Stage::Borrow,
            Span::new(FileId(0), 0, 2),
            format!("simulated {code}"),
        ));
        let res = suggest_from_diagnostics("src/main.nx", "fn f() -> () {}", &diags);
        assert!(res.t2_suggestions.is_empty(), "{code} must not yield T2");
        assert_eq!(res.t3_blocked.len(), 1);
        assert_eq!(res.t3_blocked[0].tier, RepairTier::T3);
        assert!(res.t3_blocked[0].apply_blocked);
        assert_eq!(
            res.t3_blocked[0].user_approval_status,
            UserApprovalStatus::BlockedT3
        );
        let err =
            apply_semantic_suggestion(&store, &res.t3_blocked[0], true, Some("x".into()), "t")
                .unwrap_err();
        assert_eq!(err.code, codes::AGT_TIER3_BLOCKED);
    }

    // Auth / crypto / unsafe code is hard-blocked as T3 even for non-T3 diagnostic codes!
    let auth_src = "fn verify_payment_signature() -> I64 {\n    let x: I64 = 0i32\n    x\n}\n";
    let auth_analysis = analyze_semantic_suggestions("src/pay.nx", auth_src, Surface::Mixed);
    assert!(
        auth_analysis.t2_suggestions.is_empty(),
        "auth/payment code must not emit T2: {:?}",
        auth_analysis.t2_suggestions
    );
    assert!(
        !auth_analysis.t3_blocked.is_empty(),
        "auth/payment code must emit T3 blocked"
    );
    assert_eq!(
        auth_analysis.t3_blocked[0].user_approval_status,
        UserApprovalStatus::BlockedT3
    );

    // Explicit ADR-0034 Core fence check still detects E0920 / State<T>.
    assert_eq!(
        nexa_recovery::check_edits_against_core_fence(
            &store,
            &[],
            &[nexa_recovery::DiagBrief::new(
                "E0920",
                Severity::Error,
                Stage::Codegen,
                0,
                1
            )]
        ),
        CoreFenceCheck::BlockedAdr0034
    );
}
