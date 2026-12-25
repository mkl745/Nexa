//! Phase 11D Step 2 integration tests: semantic editing (`rename_symbol`, `change_type`,
//! `extract_function`, `apply_structured_patch`), ADR-0009 T0–T3 tiering, ADR-0034 Core
//! ownership fence refusal, UTF-8 boundary negative tests, Compact/Pro parity, and atomic
//! `.nexa/agent-tx/` apply + byte-exact rollback with user-edit protection.

use std::fs;
use std::path::PathBuf;

use nexa_edit::{
    Adr0034GateStatus, AppliedEdit, ApplyOptions, BytePatch, ChangeTypeParams,
    ExtractFunctionParams, LineEnding, RemoveDeclarationParams, RenameSymbolParams,
    StructuredFilePatch, StructuredPatchParams, SurfaceTarget, apply_byte_patches,
    apply_edit_plan_to_workspace, change_type, extract_function, format_affected_region,
    plan_structured_patch, remove_declaration, rename_symbol, rollback_workspace_transaction,
};

struct TempWs {
    dir: PathBuf,
}

impl TempWs {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "nexa_edit_step2_{tag}_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("src")).unwrap();
        Self { dir }
    }

    fn write(&self, rel: &str, content: &str) {
        let p = self.dir.join(rel);
        if let Some(parent) = p.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(p, content).unwrap();
    }
}

impl Drop for TempWs {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn apply_single_plan_in_memory(source: &str, plan: &nexa_edit::EditPlan) -> String {
    let patches: Vec<BytePatch> = plan.file_changes[0]
        .edits
        .iter()
        .map(|e| BytePatch {
            start_byte: e.start_byte,
            end_byte: e.end_byte,
            expected_old_text: e.expected_old_text.clone(),
            new_text: e.new_text.clone(),
            reason: e.reason.clone(),
        })
        .collect();
    apply_byte_patches(source, &patches, LineEnding::Lf)
        .unwrap()
        .new_source
}

#[test]
fn rename_symbol_is_scope_aware_preserves_comments_strings_and_expands_shorthands() {
    let src = r#"// File comment mentioning target and x
pub struct Point {
    pub x: I32, // field x comment
}

pub fn sum_first(x: I32) -> I32 {
    // local comment mentioning x
    let msg = "x inside string must never change";
    let m = msg;
    let p = Point { x }
    p.x + x
}

pub fn other_scope() -> I32 {
    let x = 100
    x
}
"#;

    // 1. Rename local/param `sum_first::x` -> `coord` (must NOT touch `other_scope`'s `x`, comments, strings, or `Point.x`!)
    let plan = rename_symbol(&RenameSymbolParams {
        path: "src/main.nx".into(),
        source: src.into(),
        symbol_id: None,
        qualified_name: "sum_first::x".into(),
        scope_hint: None,
        new_name: "coord".into(),
        peer_files: Vec::new(),
        surface: None,
    })
    .expect("local rename must succeed");

    assert_eq!(plan.highest_tier, nexa_edit::EditTier::T2);
    assert!(!plan.auto_applicable);
    assert!(plan.approval_required);
    assert_eq!(
        plan.adr0034_gate_status,
        Adr0034GateStatus::ApprovalRequired
    );
    assert!(plan.file_changes[0].comments_preserved);
    assert!(plan.inverse_patch_available);
    assert!(plan.diagnostics_introduced.is_empty());

    let out = apply_single_plan_in_memory(src, &plan);
    // Comments and string literal untouched!
    assert!(out.contains("// File comment mentioning target and x"));
    assert!(out.contains("// local comment mentioning x"));
    assert!(out.contains("\"x inside string must never change\""));
    assert!(out.contains("pub x: I32, // field x comment"));
    // Shorthand `Point { x }` expanded safely to `Point { x: coord }` while `.x` stays `p.x`!
    assert!(out.contains("let p = Point { x: coord }"), "got:\n{out}");
    assert!(out.contains("p.x + coord"));
    // Unrelated function `other_scope` untouched!
    assert!(out.contains("let x = 100"));
    assert!(out.contains("let x = 100\n    x\n}"));

    // 2. Rename struct field `Point::x` -> `coord_x` (expands `Point { x }` -> `Point { coord_x: x }` and `.x` -> `.coord_x`!)
    let field_plan = rename_symbol(&RenameSymbolParams {
        path: "src/main.nx".into(),
        source: src.into(),
        symbol_id: None,
        qualified_name: "Point::x".into(),
        scope_hint: None,
        new_name: "coord_x".into(),
        peer_files: Vec::new(),
        surface: None,
    })
    .expect("field rename must succeed");

    assert!(field_plan.file_changes[0].comments_preserved);
    let field_out = apply_single_plan_in_memory(src, &field_plan);
    assert!(
        field_out.contains("pub coord_x: I32, // field x comment"),
        "got:\n{field_out}"
    );
    assert!(
        field_out.contains("let p = Point { coord_x: x }"),
        "got:\n{field_out}"
    );
    assert!(field_out.contains("p.coord_x + x"), "got:\n{field_out}");
    assert!(field_out.contains("fn sum_first(x: I32)"));
}

#[test]
fn rename_symbol_handles_unicode_pro_parity_collisions_builtins_and_ffi_blocks() {
    let unicode_src =
        "// comment 🙂 计算\npub fn 计算(x: I32) -> I32 {\n    let λx = x + 1\n    λx\n}\n";
    let u_plan = rename_symbol(&RenameSymbolParams {
        path: "src/u.nx".into(),
        source: unicode_src.into(),
        symbol_id: None,
        qualified_name: "计算".into(),
        scope_hint: None,
        new_name: "求和".into(),
        peer_files: Vec::new(),
        surface: None,
    })
    .expect("unicode function rename must succeed");
    let u_out = apply_single_plan_in_memory(unicode_src, &u_plan);
    assert!(
        u_out.contains("pub fn 求和(x: I32) -> I32"),
        "got:\n{u_out}"
    );
    assert!(u_out.contains("// comment 🙂 计算"));
    assert!(u_out.contains("let λx = x + 1"));

    // Rename Unicode local identifier `λx` -> `δx` inside `计算`!
    let u_local_plan = rename_symbol(&RenameSymbolParams {
        path: "src/u.nx".into(),
        source: unicode_src.into(),
        symbol_id: None,
        qualified_name: "计算::λx".into(),
        scope_hint: None,
        new_name: "δx".into(),
        peer_files: Vec::new(),
        surface: None,
    })
    .expect("unicode local rename must succeed");
    let u_local_out = apply_single_plan_in_memory(unicode_src, &u_local_plan);
    assert!(
        u_local_out.contains("let δx = x + 1"),
        "got:\n{u_local_out}"
    );
    assert!(u_local_out.contains("δx\n}"));

    // Collision check -> rejected!
    let collide_src = "pub fn alpha() -> I32 = 1\npub fn beta() -> I32 = 2\n";
    let err_col = rename_symbol(&RenameSymbolParams {
        path: "src/c.nx".into(),
        source: collide_src.into(),
        symbol_id: None,
        qualified_name: "alpha".into(),
        scope_hint: None,
        new_name: "beta".into(),
        peer_files: Vec::new(),
        surface: None,
    })
    .expect_err("rename collision must be rejected");
    assert_eq!(err_col.code, "AGT_INVALID_REQUEST");

    // Builtin rename -> blocked T3!
    let err_builtin = rename_symbol(&RenameSymbolParams {
        path: "src/c.nx".into(),
        source: collide_src.into(),
        symbol_id: None,
        qualified_name: "String".into(),
        scope_hint: None,
        new_name: "MyStr".into(),
        peer_files: Vec::new(),
        surface: None,
    })
    .expect_err("renaming builtin must be blocked");
    assert_eq!(err_builtin.code, "AGT_TIER3_BLOCKED");

    // FFI `extern "C"` symbol rename -> hard-blocked T3!
    let ffi_src = "extern \"C\" {\n    fn c_add(a: I32, b: I32) -> I32;\n}\n";
    let err_ffi = rename_symbol(&RenameSymbolParams {
        path: "src/ffi.nx".into(),
        source: ffi_src.into(),
        symbol_id: None,
        qualified_name: "c_add".into(),
        scope_hint: None,
        new_name: "c_add2".into(),
        peer_files: Vec::new(),
        surface: None,
    })
    .expect_err("renaming extern C symbol must be hard-blocked T3");
    assert_eq!(err_ffi.code, "AGT_TIER3_BLOCKED");

    // Pro surface parity!
    let pro_src =
        "public fn add_one(borrow x: I32) -> I32 {\n    let y: I32 = x + 1;\n    return y;\n}\n";
    let pro_plan = rename_symbol(&RenameSymbolParams {
        path: "src/pro.nx".into(),
        source: pro_src.into(),
        symbol_id: None,
        qualified_name: "add_one".into(),
        scope_hint: None,
        new_name: "increment".into(),
        peer_files: Vec::new(),
        surface: Some(SurfaceTarget::Pro),
    })
    .expect("Pro rename must succeed");
    let pro_out = apply_single_plan_in_memory(pro_src, &pro_plan);
    assert!(pro_out.contains("public fn increment(borrow x: I32) -> I32"));
}

#[test]
fn change_type_gates_ordinary_vs_core_fence_vs_tier3() {
    // 1. Ordinary compatible local binding type change (`I32 -> I64`) -> T2 approval_required!
    let ok_src = "// keep comment\npub fn compute() {\n    let count: I32 = 1\n}\n";
    let ok_plan = change_type(&ChangeTypeParams {
        path: "src/t.nx".into(),
        source: ok_src.into(),
        target: "compute::count".into(),
        new_type: "I64".into(),
        peer_files: Vec::new(),
        surface: None,
    })
    .expect("ordinary compatible primitive type change should plan as T2");
    assert_eq!(ok_plan.highest_tier, nexa_edit::EditTier::T2);
    assert!(ok_plan.approval_required);
    assert!(!ok_plan.auto_applicable);
    assert!(ok_plan.file_changes[0].comments_preserved);
    let ok_out = apply_single_plan_in_memory(ok_src, &ok_plan);
    assert!(ok_out.contains("let count: I64 = 1"));
    assert!(ok_out.contains("// keep comment"));

    // 2. Caller/body-incompatible type change (`I32 -> I64` on local returned as `I32`) -> rejected by sema!
    let ret_src = "pub fn compute() -> I32 {\n    let count: I32 = 1\n    count\n}\n";
    let err_bad = change_type(&ChangeTypeParams {
        path: "src/t.nx".into(),
        source: ret_src.into(),
        target: "compute::count".into(),
        new_type: "I64".into(),
        peer_files: Vec::new(),
        surface: None,
    })
    .expect_err("incompatible local type change must fail sema re-check");
    assert_eq!(err_bad.code, "AGT_INVALID_REQUEST");

    // 3. ADR-0034 Core ownership fence: `State<I32>` change -> AGT_CORE_WRITE_GATED!
    let state_src = "pub fn bump(s: borrow State<I32>) -> I32 = 1\n";
    let err_state = change_type(&ChangeTypeParams {
        path: "src/state.nx".into(),
        source: state_src.into(),
        target: "bump::s".into(),
        new_type: "borrow State<I64>".into(),
        peer_files: Vec::new(),
        surface: None,
    })
    .expect_err("State type change must fail closed with AGT_CORE_WRITE_GATED");
    assert_eq!(err_state.code, "AGT_CORE_WRITE_GATED");

    // 4. Non-Copy `String` / `Vec` / `borrow` ownership change -> AGT_CORE_WRITE_GATED!
    let str_src = "pub fn take_val(v: borrow I32) -> I32 = 1\n";
    let err_str = change_type(&ChangeTypeParams {
        path: "src/s.nx".into(),
        source: str_src.into(),
        target: "take_val::v".into(),
        new_type: "String".into(),
        peer_files: Vec::new(),
        surface: None,
    })
    .expect_err("non-Copy String type change must fail closed with AGT_CORE_WRITE_GATED");
    assert_eq!(err_str.code, "AGT_CORE_WRITE_GATED");

    // 5. Raw pointer `*const I32` -> hard-blocked AGT_TIER3_BLOCKED!
    let err_ptr = change_type(&ChangeTypeParams {
        path: "src/s.nx".into(),
        source: str_src.into(),
        target: "take_val::v".into(),
        new_type: "*const I32".into(),
        peer_files: Vec::new(),
        surface: None,
    })
    .expect_err("raw pointer type change must be hard-blocked T3");
    assert_eq!(err_ptr.code, "AGT_TIER3_BLOCKED");
}

#[test]
fn extract_function_pure_sync_copy_and_borrow_vs_core_fence_and_tier3_refusals() {
    // 1. Pure sync Compact extraction with Copy inputs + comments inside & outside!
    let compact_src = r#"// header comment
pub fn compute(a: I32, b: I32) -> I32 {
    // keep before call
    let doubled = a * 2 // inline comment inside slice
    let shifted = doubled + b
    shifted
}
"#;
    let start = compact_src.find("let doubled").unwrap();
    let end = compact_src.find("shifted\n}").unwrap();
    let plan = extract_function(&ExtractFunctionParams {
        path: "src/ex.nx".into(),
        source: compact_src.into(),
        start_byte: start,
        end_byte: end,
        new_fn_name: "calc_shifted".into(),
        is_public: false,
        surface: Some(SurfaceTarget::Compact),
    })
    .expect("pure sync Copy slice extraction must succeed");

    assert_eq!(plan.highest_tier, nexa_edit::EditTier::T2);
    assert!(plan.approval_required);
    assert!(!plan.auto_applicable);
    assert!(plan.inverse_patch_available);
    assert!(plan.diagnostics_introduced.is_empty());

    let out = apply_single_plan_in_memory(compact_src, &plan);
    assert!(out.contains("// header comment"));
    assert!(out.contains("// keep before call"));
    assert!(out.contains("// inline comment inside slice"));
    assert!(
        out.contains("fn calc_shifted(a: I32, b: I32) -> I32 {"),
        "got:\n{out}"
    );
    assert!(out.contains("calc_shifted(a, b)"), "got:\n{out}");

    // 2. Pure sync Pro extraction emits explicit `borrow a: I32, borrow b: I32` and semicolons!
    let pro_src = concat!(
        "public fn compute(borrow a: I32, borrow b: I32) -> I32 {\n",
        "    let doubled: I32 = a * 2;\n",
        "    let shifted: I32 = doubled + b;\n",
        "    return shifted;\n",
        "}\n",
    );
    let p_start = pro_src.find("let doubled").unwrap();
    let p_end = pro_src.find("return shifted").unwrap();
    let pro_plan = extract_function(&ExtractFunctionParams {
        path: "src/ex_pro.nx".into(),
        source: pro_src.into(),
        start_byte: p_start,
        end_byte: p_end,
        new_fn_name: "calc_pro".into(),
        is_public: false,
        surface: Some(SurfaceTarget::Pro),
    })
    .expect("Pro pure sync extraction must succeed");
    let pro_out = apply_single_plan_in_memory(pro_src, &pro_plan);
    assert!(
        pro_out.contains("fn calc_pro(borrow a: I32, borrow b: I32) -> I32 {"),
        "got:\n{pro_out}"
    );

    // 3. Core fence refusal: slice containing `defer { ... }` -> AGT_CORE_WRITE_GATED!
    let defer_src = "pub fn run_guarded(x: I32) -> I32 {\n    defer { x }\n    x + 1\n}\n";
    let d_start = defer_src.find("\n    defer").unwrap() + 5;
    let d_end = defer_src.find("x + 1").unwrap();
    let err_defer = extract_function(&ExtractFunctionParams {
        path: "src/d.nx".into(),
        source: defer_src.into(),
        start_byte: d_start,
        end_byte: d_end,
        new_fn_name: "bad_ext".into(),
        is_public: false,
        surface: None,
    })
    .expect_err("extracting defer must fail closed with AGT_CORE_WRITE_GATED");
    assert_eq!(err_defer.code, "AGT_CORE_WRITE_GATED", "err={err_defer:?}");

    // 4. Core fence refusal: slice containing early `return` -> AGT_CORE_WRITE_GATED!
    let ret_src = "pub fn with_ret(x: I32) -> I32 {\n    return x + 1\n}\n";
    let r_start = ret_src.find("return").unwrap();
    let r_end = ret_src.find("\n}").unwrap();
    let err_ret = extract_function(&ExtractFunctionParams {
        path: "src/r.nx".into(),
        source: ret_src.into(),
        start_byte: r_start,
        end_byte: r_end,
        new_fn_name: "bad_ret".into(),
        is_public: false,
        surface: None,
    })
    .expect_err("extracting return must fail closed with AGT_CORE_WRITE_GATED");
    assert_eq!(err_ret.code, "AGT_CORE_WRITE_GATED");

    // 5. Core fence refusal: `async fn` / `.await` -> AGT_CORE_WRITE_GATED!
    let async_src = "pub async fn get_num() -> I32 = 1\npub async fn fetch() -> I32 {\n    let v = get_num().await\n    v\n}\n";
    let a_start = async_src.find("let v").unwrap();
    let a_end = async_src.find("v\n}").unwrap();
    let err_async = extract_function(&ExtractFunctionParams {
        path: "src/a.nx".into(),
        source: async_src.into(),
        start_byte: a_start,
        end_byte: a_end,
        new_fn_name: "bad_async".into(),
        is_public: false,
        surface: None,
    })
    .expect_err("extracting from async fn / await must fail closed with AGT_CORE_WRITE_GATED");
    assert_eq!(err_async.code, "AGT_CORE_WRITE_GATED");

    // 6. Core fence refusal: non-Copy `String` input -> AGT_CORE_WRITE_GATED!
    let non_copy_src = "pub fn use_str(s: String) -> I32 {\n    let n = 1\n    n\n}\n";
    let nc_start = non_copy_src.find("let n").unwrap();
    let nc_end = non_copy_src.find("n\n}").unwrap();
    // Note: `s` isn't used in `let n = 1`, so test where `s` IS used or `State<I32>` is present!
    let state_src = "pub fn use_st(st: borrow State<I32>) -> I32 {\n    let v = st\n    v\n}\n";
    let st_start = state_src.find("let v").unwrap();
    let st_end = state_src.find("v\n}").unwrap();
    let err_st = extract_function(&ExtractFunctionParams {
        path: "src/st.nx".into(),
        source: state_src.into(),
        start_byte: st_start,
        end_byte: st_end,
        new_fn_name: "bad_st".into(),
        is_public: false,
        surface: None,
    })
    .expect_err("extracting from State-bearing fn must fail closed with AGT_CORE_WRITE_GATED");
    assert_eq!(err_st.code, "AGT_CORE_WRITE_GATED");
    let _ = (non_copy_src, nc_start, nc_end);

    // 7. Core fence refusal: UI component state/view -> AGT_CORE_WRITE_GATED!
    let ui_src = "pub component Counter() {\n    state count = 0\n    view {\n        Text(text: \"hi\")\n    }\n}\n";
    let ui_start = ui_src.find("state count").unwrap();
    let err_ui = extract_function(&ExtractFunctionParams {
        path: "src/ui.nx".into(),
        source: ui_src.into(),
        start_byte: ui_start,
        end_byte: ui_start + 13,
        new_fn_name: "bad_ui".into(),
        is_public: false,
        surface: None,
    })
    .expect_err("extracting from UI component must fail closed with AGT_CORE_WRITE_GATED");
    assert_eq!(err_ui.code, "AGT_CORE_WRITE_GATED");

    // 8. Tier 3 refusal: `unsafe` block -> AGT_TIER3_BLOCKED!
    let unsafe_src = "pub fn danger(x: I32) -> I32 {\n    let y = unsafe { x }\n    y\n}\n";
    let u_start = unsafe_src.find("let y").unwrap();
    let u_end = unsafe_src.find("y\n}").unwrap();
    let err_unsafe = extract_function(&ExtractFunctionParams {
        path: "src/u.nx".into(),
        source: unsafe_src.into(),
        start_byte: u_start,
        end_byte: u_end,
        new_fn_name: "bad_unsafe".into(),
        is_public: false,
        surface: None,
    })
    .expect_err("extracting unsafe block must fail hard with AGT_TIER3_BLOCKED");
    assert_eq!(err_unsafe.code, "AGT_TIER3_BLOCKED");
}

#[test]
fn structured_patch_validates_preimage_utf8_comments_draft_only_and_atomic_gates() {
    let src = "// keep me 🙂\npub fn answer() -> I32 {\n    let v = 41\n    v + 1\n}\n";
    let sha = nexa_codegen::sha256::hex(src.as_bytes());

    // 1. Valid T1 localized patch -> auto_applicable=true, inverse_patch_available=true.
    let pos = src.find("41").unwrap();
    let ok_plan = plan_structured_patch(&StructuredPatchParams {
        files: vec![StructuredFilePatch {
            path: "src/main.nx".into(),
            preimage_sha256: sha.clone(),
            edits: vec![AppliedEdit {
                start_byte: pos,
                end_byte: pos + 2,
                expected_old_text: "41".into(),
                new_text: "42".into(),
                reason: "update literal".into(),
            }],
            authorized_comment_removals: Vec::new(),
            source: src.into(),
        }],
        draft_preview_only: false,
        declared_tier: None,
    })
    .expect("valid T1 structured patch should succeed");
    assert!(ok_plan.auto_applicable);
    assert!(ok_plan.inverse_patch_available);
    assert!(ok_plan.file_changes[0].comments_preserved);

    // 2. Preimage SHA-256 mismatch -> AGT_PREIMAGE_MISMATCH.
    let err_sha = plan_structured_patch(&StructuredPatchParams {
        files: vec![StructuredFilePatch {
            path: "src/main.nx".into(),
            preimage_sha256: "0".repeat(64),
            edits: Vec::new(),
            authorized_comment_removals: Vec::new(),
            source: src.into(),
        }],
        draft_preview_only: false,
        declared_tier: None,
    })
    .expect_err("preimage mismatch must fail");
    assert_eq!(err_sha.code, "AGT_PREIMAGE_MISMATCH");

    // 3. Mid-emoji UTF-8 byte offset -> AGT_INVALID_REQUEST.
    let emoji_pos = src.find('🙂').unwrap();
    let err_utf8 = plan_structured_patch(&StructuredPatchParams {
        files: vec![StructuredFilePatch {
            path: "src/main.nx".into(),
            preimage_sha256: sha.clone(),
            edits: vec![AppliedEdit {
                start_byte: emoji_pos + 2,
                end_byte: emoji_pos + 4,
                expected_old_text: String::new(),
                new_text: "x".into(),
                reason: "bad utf8".into(),
            }],
            authorized_comment_removals: Vec::new(),
            source: src.into(),
        }],
        draft_preview_only: false,
        declared_tier: None,
    })
    .expect_err("splitting emoji must fail");
    assert_eq!(err_utf8.code, "AGT_INVALID_REQUEST");

    // 4. Unrelated comment deletion -> rejected by comment-conservation check!
    let err_comment = plan_structured_patch(&StructuredPatchParams {
        files: vec![StructuredFilePatch {
            path: "src/main.nx".into(),
            preimage_sha256: sha.clone(),
            edits: vec![AppliedEdit {
                start_byte: 0,
                end_byte: src.find('\n').unwrap() + 1,
                expected_old_text: "// keep me 🙂\n".into(),
                new_text: String::new(),
                reason: "delete comment".into(),
            }],
            authorized_comment_removals: Vec::new(),
            source: src.into(),
        }],
        draft_preview_only: false,
        declared_tier: None,
    })
    .expect_err("deleting unrelated comment must fail");
    assert_eq!(err_comment.code, "AGT_INVALID_PROPOSAL");

    // 5. Mixed `T1 + T3` patch -> rejected atomically in full with AGT_TIER3_BLOCKED!
    let err_mixed_t3 = plan_structured_patch(&StructuredPatchParams {
        files: vec![StructuredFilePatch {
            path: "src/main.nx".into(),
            preimage_sha256: sha.clone(),
            edits: vec![
                AppliedEdit {
                    start_byte: pos,
                    end_byte: pos + 2,
                    expected_old_text: "41".into(),
                    new_text: "42".into(),
                    reason: "benign T1".into(),
                },
                AppliedEdit {
                    start_byte: src.len(),
                    end_byte: src.len(),
                    expected_old_text: String::new(),
                    new_text: "\nfn authenticate_user() -> I32 = 1\n".into(),
                    reason: "T3 security-sensitive addition".into(),
                },
            ],
            authorized_comment_removals: Vec::new(),
            source: src.into(),
        }],
        draft_preview_only: false,
        declared_tier: None,
    })
    .expect_err("mixed T1+T3 patch must fail atomically with AGT_TIER3_BLOCKED");
    assert_eq!(err_mixed_t3.code, "AGT_TIER3_BLOCKED");

    // 6. Draft preview-only with broken syntax succeeds in memory, NEVER persists to disk!
    let ws = TempWs::new("draft_no_persist");
    ws.write("src/main.nx", src);
    let draft_plan = plan_structured_patch(&StructuredPatchParams {
        files: vec![StructuredFilePatch {
            path: "src/main.nx".into(),
            preimage_sha256: sha.clone(),
            edits: vec![AppliedEdit {
                start_byte: pos,
                end_byte: pos + 2,
                expected_old_text: "41".into(),
                new_text: "BROKEN(((".into(),
                reason: "incomplete draft".into(),
            }],
            authorized_comment_removals: Vec::new(),
            source: src.into(),
        }],
        draft_preview_only: true,
        declared_tier: None,
    })
    .expect("draft_preview_only should allow in-memory inspection of broken draft");
    assert!(draft_plan.draft_preview_only);
    let err_persist = apply_edit_plan_to_workspace(&ws.dir, &draft_plan, &ApplyOptions::default())
        .expect_err("draft_preview_only MUST NEVER persist to disk");
    assert_eq!(err_persist.code, "AGT_INVALID_REQUEST");
    assert_eq!(fs::read_to_string(ws.dir.join("src/main.nx")).unwrap(), src);

    // 7. Retained ADR-0034 Core fence diagnostic (`E0601`) -> AGT_CORE_WRITE_GATED!
    let core_broken = "pub fn bad_async() -> I32 {\n    x.await\n}\n";
    let cb_sha = nexa_codegen::sha256::hex(core_broken.as_bytes());
    let err_core_diag = plan_structured_patch(&StructuredPatchParams {
        files: vec![StructuredFilePatch {
            path: "src/c.nx".into(),
            preimage_sha256: cb_sha,
            edits: vec![AppliedEdit {
                start_byte: 0,
                end_byte: 3,
                expected_old_text: "pub".into(),
                new_text: "pub".into(),
                reason: "touch core-fenced file".into(),
            }],
            authorized_comment_removals: Vec::new(),
            source: core_broken.into(),
        }],
        draft_preview_only: false,
        declared_tier: None,
    })
    .expect_err("retained E0601 Core fence must fail closed with AGT_CORE_WRITE_GATED");
    assert_eq!(err_core_diag.code, "AGT_CORE_WRITE_GATED");
}

#[test]
fn atomic_tx_apply_byte_exact_rollback_approval_gates_and_user_edit_protection() {
    let ws = TempWs::new("tx_rollback");
    let orig = "// header\nfn helper(a: I32) -> I32 {\n      a + 1   \n}\n";
    ws.write("src/main.nx", orig);
    ws.write(".env", "SECRET=live-key\n");

    // 1. Path escape & secret denylist rejections!
    assert_eq!(
        nexa_edit::resolve_workspace_rel_path(&ws.dir, "../outside.nx")
            .unwrap_err()
            .code,
        "AGT_PATH_ESCAPE"
    );
    assert_eq!(
        nexa_edit::resolve_workspace_rel_path(&ws.dir, ".env")
            .unwrap_err()
            .code,
        "AGT_SECRET_REDACTED"
    );

    // 2. T1 format_affected_region -> apply -> verify .nexa/agent-tx/ -> rollback restores 100% byte-exact!
    let fmt_plan = format_affected_region(&nexa_edit::FormatRegionParams {
        path: "src/main.nx".into(),
        source: orig.into(),
        start_byte: 0,
        end_byte: orig.len(),
        surface: None,
    })
    .unwrap();
    assert!(fmt_plan.auto_applicable);
    let applied = apply_edit_plan_to_workspace(&ws.dir, &fmt_plan, &ApplyOptions::default())
        .expect("T1 apply should succeed");
    assert!(applied.applied);
    assert!(applied.rollback_available);
    assert!(applied.tx_id.starts_with("tx-"));
    assert!(ws.dir.join(".nexa/agent-tx/audit.jsonl").exists());
    assert!(!applied.audit_record_json.is_empty());
    let after_fmt = fs::read_to_string(ws.dir.join("src/main.nx")).unwrap();
    assert_ne!(after_fmt, orig);

    // Rollback restores 100% byte-identical original source!
    let rb = rollback_workspace_transaction(&ws.dir, &applied.tx_id, "agent:patch/rollback")
        .expect("rollback should restore exact original bytes");
    assert!(rb.rolled_back);
    assert_eq!(
        fs::read_to_string(ws.dir.join("src/main.nx")).unwrap(),
        orig
    );

    // 3. T2 rename_symbol WITHOUT approval -> AGT_APPROVAL_REQUIRED, ZERO disk writes!
    let rename_plan = rename_symbol(&RenameSymbolParams {
        path: "src/main.nx".into(),
        source: orig.into(),
        symbol_id: None,
        qualified_name: "helper".into(),
        scope_hint: None,
        new_name: "increment".into(),
        peer_files: Vec::new(),
        surface: None,
    })
    .unwrap();
    let err_unapproved =
        apply_edit_plan_to_workspace(&ws.dir, &rename_plan, &ApplyOptions::default())
            .expect_err("T2 without approval must fail with AGT_APPROVAL_REQUIRED");
    assert_eq!(err_unapproved.code, "AGT_APPROVAL_REQUIRED");
    assert_eq!(
        fs::read_to_string(ws.dir.join("src/main.nx")).unwrap(),
        orig
    );

    // 4. T2 rename_symbol WITH explicit approval token -> applies atomically!
    let approved_res = apply_edit_plan_to_workspace(
        &ws.dir,
        &rename_plan,
        &ApplyOptions {
            trigger: "agent:patch/apply".into(),
            approved: false,
            approval_token: Some("user-confirm-11d".into()),
            source_overrides: Default::default(),
        },
    )
    .expect("approved T2 rename should apply atomically");
    assert!(
        fs::read_to_string(ws.dir.join("src/main.nx"))
            .unwrap()
            .contains("fn increment(")
    );

    // 5. User-edit protection on rollback: user edits `src/main.nx` -> rollback MUST fail with AGT_PREIMAGE_MISMATCH + diff_hint!
    let user_edited = "// header\nfn increment(a: I32) -> I32 {\n      a + 999   \n}\n";
    fs::write(ws.dir.join("src/main.nx"), user_edited).unwrap();
    let err_rb =
        rollback_workspace_transaction(&ws.dir, &approved_res.tx_id, "agent:patch/rollback")
            .expect_err("rollback must refuse when user edited file");
    assert_eq!(err_rb.code, "AGT_PREIMAGE_MISMATCH");
    assert!(
        err_rb
            .details_json
            .as_deref()
            .unwrap_or("")
            .contains("diff_hint")
    );
    assert_eq!(
        fs::read_to_string(ws.dir.join("src/main.nx")).unwrap(),
        user_edited
    );

    // 6. T3 edit is blocked BOTH at plan time AND at apply time (even with explicit approval token)!
    let rm_err = remove_declaration(&RemoveDeclarationParams {
        path: "src/main.nx".into(),
        source: "pub fn authenticate_user() -> I32 = 1\n".into(),
        target: "authenticate_user".into(),
        peer_files: Vec::new(),
        surface: None,
    })
    .expect_err("removing security-sensitive T3 declaration must fail at plan time");
    assert_eq!(rm_err.code, "AGT_TIER3_BLOCKED");

    let mut rm_ffi_plan = format_affected_region(&nexa_edit::FormatRegionParams {
        path: "src/main.nx".into(),
        source: "pub fn benign() -> I32 = 1\n".into(),
        start_byte: 0,
        end_byte: 26,
        surface: None,
    })
    .unwrap();
    rm_ffi_plan.highest_tier = nexa_edit::EditTier::T3;
    rm_ffi_plan.auto_applicable = false;
    rm_ffi_plan.adr0034_gate_status = Adr0034GateStatus::BlockedT3;
    let err_t3_approved = apply_edit_plan_to_workspace(
        &ws.dir,
        &rm_ffi_plan,
        &ApplyOptions {
            trigger: "agent:patch/apply".into(),
            approved: true,
            approval_token: Some("even-with-token".into()),
            source_overrides: Default::default(),
        },
    )
    .expect_err("T3 must ALWAYS fail even with explicit approval token");
    assert_eq!(err_t3_approved.code, "AGT_TIER3_BLOCKED");
}

#[test]
fn nested_comments_crlf_pattern_shorthand_non_copy_extract_and_core_fence_codes() {
    // 1. Nested `/* outer /* inner */ outer */` + `///` doc comment + CRLF preserved 100% in rename_symbol!
    let crlf_src = concat!(
        "/// Doc comment for Point\r\n",
        "pub struct Point {\r\n",
        "    /* outer /* nested x */ still outer */\r\n",
        "    pub x: I32, // field x\r\n",
        "}\r\n",
        "pub fn read_x(p: Point) -> I32 {\r\n",
        "    /// pattern doc\r\n",
        "    let Point { x } = p\r\n",
        "    x\r\n",
        "}\r\n",
    );
    let plan = rename_symbol(&RenameSymbolParams {
        path: "src/crlf.nx".into(),
        source: crlf_src.into(),
        symbol_id: None,
        qualified_name: "Point::x".into(),
        scope_hint: None,
        new_name: "coord_x".into(),
        peer_files: Vec::new(),
        surface: None,
    })
    .expect("field rename on CRLF + nested block comment + struct pattern shorthand must succeed");
    assert!(plan.file_changes[0].comments_preserved);
    let out = apply_single_plan_in_memory(crlf_src, &plan);
    assert!(out.contains("/// Doc comment for Point\r\n"));
    assert!(out.contains("/* outer /* nested x */ still outer */\r\n"));
    assert!(out.contains("pub coord_x: I32, // field x\r\n"));
    assert!(
        out.contains("let Point { coord_x: x } = p\r\n"),
        "got:\n{out:?}"
    );
    assert!(out.contains("/// pattern doc\r\n"));
    // CRLF preserved everywhere (no bare LF left behind)!
    assert!(!out.replace("\r\n", "").contains('\n'));

    // 2. Non-Copy `String` captured in extract_function -> AGT_CORE_WRITE_GATED!
    let str_src =
        "pub fn use_non_copy(s: String) -> I32 {\n    let v = s\n    let n = 1\n    n\n}\n";
    let s_start = str_src.find("let v").unwrap();
    let s_end = str_src.find("let n").unwrap();
    let err_str = extract_function(&ExtractFunctionParams {
        path: "src/s.nc".into(),
        source: str_src.into(),
        start_byte: s_start,
        end_byte: s_end,
        new_fn_name: "bad_str".into(),
        is_public: false,
        surface: None,
    })
    .expect_err(
        "extracting slice capturing non-Copy String must fail closed with AGT_CORE_WRITE_GATED",
    );
    assert_eq!(err_str.code, "AGT_CORE_WRITE_GATED");

    // 3. Retained E0603 Core fence (`return` in component handler) & E0601 (`.await` in sync fn) -> AGT_CORE_WRITE_GATED!
    let e0601_src = "pub fn bad_await() -> I32 {\n    get_x().await\n}\n";
    let err_e0601 = plan_structured_patch(&StructuredPatchParams {
        files: vec![StructuredFilePatch {
            path: "src/e601.nx".into(),
            preimage_sha256: nexa_codegen::sha256::hex(e0601_src.as_bytes()),
            edits: vec![AppliedEdit {
                start_byte: 0,
                end_byte: 3,
                expected_old_text: "pub".into(),
                new_text: "pub".into(),
                reason: "probe E0601".into(),
            }],
            authorized_comment_removals: Vec::new(),
            source: e0601_src.into(),
        }],
        draft_preview_only: false,
        declared_tier: None,
    })
    .expect_err("retained E0601 diagnostic must block fail-closed");
    assert_eq!(err_e0601.code, "AGT_CORE_WRITE_GATED");
}
