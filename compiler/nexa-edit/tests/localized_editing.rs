//! Phase 11D Step 1 integration tests: lossless token-trivia overlay, comment conservation,
//! LF/CRLF preservation, UTF-8 boundary guards, Compact/Pro parity, and localized editing
//! (`add_declaration`, `remove_declaration`, `update_import`, `format_affected_region`).

use nexa_edit::operations::localized::{
    AddDeclarationParams, DeclAnchor, FormatRegionParams, ImportAction, RemoveDeclarationParams,
    UpdateImportParams, add_declaration, format_affected_region, remove_declaration, update_import,
};
use nexa_edit::{
    Adr0034GateStatus, BytePatch, EditTier, LineEnding, LosslessSourceIndex, SurfaceStyle,
    SurfaceTarget, apply_byte_patches, block_comment_nesting_depth, validate_identifier,
};

const RICH_COMPACT_SOURCE: &str = r#"// File header license comment — must survive every edit!
/* Outer block comment
   /* Nested inner block comment */
   Still outer block comment!
*/

use std::console::print; // trailing import note

/// Point struct doc comment.
pub struct Point {
    pub x: I32, // x coordinate
    pub y: I32, // y coordinate
}

// Comment belonging to previous item (Point) — NOT attached to old_helper!

/// Attached doc comment of old_helper (removed ONLY when old_helper is removed).
fn old_helper(v: I32) -> I32 {
    /* nested /* inside body */ keep? */
    v + 1
}

// Orphan comment separated by blank line — MUST be preserved when old_helper is removed!

pub fn keep_me(p: borrow Point) -> I32 {
    // inner line comment
    p.x + p.y
}
"#;

#[test]
fn lossless_index_extracts_all_line_doc_and_nested_block_comments() {
    let idx = LosslessSourceIndex::build(nexa_source::FileId(0), RICH_COMPACT_SOURCE, None);
    assert!(idx.is_clean_parse());
    assert_eq!(idx.line_ending, LineEnding::Lf);
    assert_eq!(idx.detected_surface, SurfaceStyle::Compact);

    let texts: Vec<&str> = idx.comments.iter().map(|c| c.text.as_str()).collect();
    assert!(
        texts
            .iter()
            .any(|t| t.contains("File header license comment"))
    );
    assert!(
        texts
            .iter()
            .any(|t| t.starts_with("/* Outer block comment"))
    );
    assert!(
        texts
            .iter()
            .any(|t| t.starts_with("/// Point struct doc comment."))
    );
    assert!(
        texts
            .iter()
            .any(|t| t.starts_with("/// Attached doc comment of old_helper"))
    );
    assert!(
        texts
            .iter()
            .any(|t| t.contains("Orphan comment separated by blank line"))
    );

    let nested = texts
        .iter()
        .find(|t| t.starts_with("/* nested"))
        .expect("nested block comment extracted");
    assert_eq!(block_comment_nesting_depth(nested), 2);
}

#[test]
fn add_declaration_preserves_100_percent_comments_lf_and_minimal_diff() {
    let plan = add_declaration(&AddDeclarationParams {
        path: "src/geom.nx".into(),
        source: RICH_COMPACT_SOURCE.into(),
        anchor: DeclAnchor::AfterSymbol("keep_me".into()),
        source_text: "fn origin_sum() -> I32 = 0\n".into(),
        surface: None,
    })
    .expect("add_declaration should succeed");

    assert_eq!(plan.schema, "nexa.semantic_edit.plan/v1");
    assert_eq!(plan.operation, "add_declaration");
    assert_eq!(plan.highest_tier, EditTier::T1);
    assert!(plan.auto_applicable);
    assert!(!plan.approval_required);
    assert_eq!(plan.adr0034_gate_status, Adr0034GateStatus::Allowed);
    assert!(plan.inverse_patch_available);
    assert!(plan.diagnostics_introduced.is_empty());
    assert!(plan.file_changes[0].comments_preserved);
    assert_eq!(
        plan.file_changes[0].comment_count_before,
        plan.file_changes[0].comment_count_after
    );

    // Apply edits in memory and verify exact post-edit source preserves 100% of original lines byte-for-byte!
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
    let patched = apply_byte_patches(RICH_COMPACT_SOURCE, &patches, LineEnding::Lf).unwrap();
    assert!(patched.new_source.starts_with(RICH_COMPACT_SOURCE));
    assert!(
        patched
            .new_source
            .ends_with("\n\nfn origin_sum() -> I32 = 0\n"),
        "actual tail: {:?}",
        &patched.new_source[patched.new_source.len().saturating_sub(60)..]
    );
    assert!(plan.unified_diff.contains("+fn origin_sum() -> I32 = 0"));
    assert!(!plan.unified_diff.contains("\n-// File header"));
    assert!(
        !plan
            .unified_diff
            .contains("\n-/// Point struct doc comment.")
    );
    assert!(!plan.unified_diff.contains("\n-/* Outer block comment"));
}

#[test]
fn add_declaration_start_of_file_preserves_file_header_comments_and_rejects_collision() {
    let plan = add_declaration(&AddDeclarationParams {
        path: "src/geom.nx".into(),
        source: RICH_COMPACT_SOURCE.into(),
        anchor: DeclAnchor::StartOfFile,
        source_text: "fn brand_new() -> I32 = 42\n".into(),
        surface: None,
    })
    .expect("start_of_file should preserve file header comments");

    let edit = &plan.file_changes[0].edits[0];
    assert!(
        edit.start_byte > 0,
        "must insert AFTER file header comments, not at byte 0"
    );
    assert!(plan.file_changes[0].comments_preserved);
    assert_eq!(
        plan.file_changes[0].comment_count_before,
        plan.file_changes[0].comment_count_after
    );

    // Duplicate symbol collision must be rejected cleanly.
    let err = add_declaration(&AddDeclarationParams {
        path: "src/geom.nx".into(),
        source: RICH_COMPACT_SOURCE.into(),
        anchor: DeclAnchor::EndOfFile,
        source_text: "fn keep_me(p: borrow Point) -> I32 = p.x\n".into(),
        surface: None,
    })
    .expect_err("duplicate symbol must fail");
    assert_eq!(err.code, "AGT_INVALID_REQUEST");
}

#[test]
fn remove_declaration_removes_only_attached_doc_and_preserves_orphan_and_prev_comments() {
    let plan = remove_declaration(&RemoveDeclarationParams {
        path: "src/geom.nx".into(),
        source: RICH_COMPACT_SOURCE.into(),
        target: "old_helper".into(),
        peer_files: Vec::new(),
        surface: None,
    })
    .expect("remove_declaration should succeed");

    assert_eq!(plan.highest_tier, EditTier::T1);
    assert!(plan.auto_applicable);
    assert!(plan.file_changes[0].comments_preserved);
    // Apply edits in memory and verify exact post-edit source directly!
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
    let patched = apply_byte_patches(RICH_COMPACT_SOURCE, &patches, LineEnding::Lf).unwrap();
    assert!(!patched.new_source.contains("fn old_helper"));
    assert!(
        !patched
            .new_source
            .contains("/// Attached doc comment of old_helper")
    );
    // ALL unrelated and orphan comments MUST survive verbatim in resulting source!
    assert!(
        patched
            .new_source
            .contains("// File header license comment — must survive every edit!")
    );
    assert!(patched.new_source.contains("/* Outer block comment\n   /* Nested inner block comment */\n   Still outer block comment!\n*/"));
    assert!(patched.new_source.contains("// trailing import note"));
    assert!(patched.new_source.contains("/// Point struct doc comment."));
    assert!(
        patched.new_source.contains(
            "// Comment belonging to previous item (Point) — NOT attached to old_helper!"
        )
    );
    assert!(patched.new_source.contains(
        "// Orphan comment separated by blank line — MUST be preserved when old_helper is removed!"
    ));
    assert!(patched.new_source.contains("// inner line comment"));
    assert!(
        !plan
            .unified_diff
            .lines()
            .any(|l| l.starts_with("-// Comment belonging to previous item"))
    );
    assert!(
        !plan
            .unified_diff
            .lines()
            .any(|l| l.starts_with("-// Orphan comment separated by blank line"))
    );
}

#[test]
fn update_import_add_remove_replace_preserves_comments_and_rejects_wildcard_and_active_ref() {
    let src = r#"// Header comment
use std::console::print; // keep trailing note

pub fn run() -> I32 {
    print("hi");
    1
}

pub fn ok_add(a: I32, b: I32) -> I32 = a + b
"#;

    // 1. Add new resolved std import -> T1, preserves header and trailing comment.
    let add_plan = update_import(&UpdateImportParams {
        path: "src/main.nx".into(),
        source: src.into(),
        action: ImportAction::Add,
        import_path: "std::console::write".into(),
        alias: None,
        group_item: None,
        replace_with: None,
        surface: None,
    })
    .expect("add import should succeed");
    assert_eq!(add_plan.highest_tier, EditTier::T1);
    assert!(add_plan.auto_applicable);
    assert!(add_plan.file_changes[0].comments_preserved);
    assert!(add_plan.unified_diff.contains("+use std::console::write;"));
    assert!(
        !add_plan
            .unified_diff
            .lines()
            .any(|l| l.starts_with("-// Header comment"))
    );
    assert!(
        !add_plan
            .unified_diff
            .lines()
            .any(|l| l.starts_with("-use std::console::print;"))
    );

    // 1b. Adding an unresolved external import elevates to T2 (not auto-applicable!).
    let unresolved_plan = update_import(&UpdateImportParams {
        path: "src/main.nx".into(),
        source: src.into(),
        action: ImportAction::Add,
        import_path: "unresolved_pkg::thing".into(),
        alias: None,
        group_item: None,
        replace_with: None,
        surface: None,
    })
    .expect("unresolved import plans as T2 for approval review");
    assert_eq!(unresolved_plan.highest_tier, EditTier::T2);
    assert!(!unresolved_plan.auto_applicable);
    assert!(unresolved_plan.approval_required);

    // 2. Duplicate add -> deterministic no-op (0 edits).
    let noop_plan = update_import(&UpdateImportParams {
        path: "src/main.nx".into(),
        source: src.into(),
        action: ImportAction::Add,
        import_path: "std::console::print".into(),
        alias: None,
        group_item: None,
        replace_with: None,
        surface: None,
    })
    .expect("duplicate add should be clean no-op");
    assert!(noop_plan.file_changes[0].edits.is_empty());
    assert!(noop_plan.unified_diff.is_empty());

    // 3. Remove active referenced import `print` -> MUST fail!
    let err_ref = update_import(&UpdateImportParams {
        path: "src/main.nx".into(),
        source: src.into(),
        action: ImportAction::Remove,
        import_path: "std::console::print".into(),
        alias: None,
        group_item: None,
        replace_with: None,
        surface: None,
    })
    .expect_err("removing active import must fail");
    assert_eq!(err_ref.code, "AGT_INVALID_REQUEST");

    // 4. Remove unused import -> succeeds & preserves header and unrelated comments on adjacent lines!
    let unused_src = "// Header\nuse std::console::write; // note on write\n// keep unrelated note\nuse std::console::print;\npub fn f() -> I32 = 1\n";
    let rem_plan = update_import(&UpdateImportParams {
        path: "src/main.nx".into(),
        source: unused_src.into(),
        action: ImportAction::Remove,
        import_path: "std::console::write".into(),
        alias: None,
        group_item: None,
        replace_with: None,
        surface: None,
    })
    .expect("removing unused import should succeed");
    assert!(rem_plan.file_changes[0].comments_preserved);
    assert!(rem_plan.unified_diff.contains("-use std::console::write;"));
    assert!(
        !rem_plan
            .unified_diff
            .lines()
            .any(|l| l.starts_with("-// keep unrelated note"))
    );
    assert!(
        !rem_plan
            .unified_diff
            .lines()
            .any(|l| l.starts_with("-// Header"))
    );

    // 5. Replace import preserves trailing inline comment on the replaced line!
    let rep_plan = update_import(&UpdateImportParams {
        path: "src/main.nx".into(),
        source: unused_src.into(),
        action: ImportAction::Replace,
        import_path: "std::console::write".into(),
        alias: None,
        group_item: None,
        replace_with: Some("std::panic".into()),
        surface: None,
    })
    .expect("replace import should succeed");
    assert!(rep_plan.file_changes[0].comments_preserved);
    assert!(rep_plan.unified_diff.contains("+use std::panic;"));
    assert!(
        !rep_plan
            .unified_diff
            .lines()
            .any(|l| l.starts_with("-// keep unrelated note"))
    );

    // 6. Wildcard import MUST be rejected (`MODULE_SYSTEM.md` §1`).
    let err_wc = update_import(&UpdateImportParams {
        path: "src/main.nx".into(),
        source: unused_src.into(),
        action: ImportAction::Add,
        import_path: "std::math::*".into(),
        alias: None,
        group_item: None,
        replace_with: None,
        surface: None,
    })
    .expect_err("wildcard import must fail");
    assert_eq!(err_wc.code, "AGT_INVALID_REQUEST");
}

#[test]
fn format_affected_region_preserves_nested_comments_literals_outside_bytes_and_crlf() {
    let crlf_src = concat!(
        "// top comment\r\n",
        "pub fn messy() -> I32 {\r\n",
        "  /* keep\r\n",
        "     /* nested */\r\n",
        "  */\r\n",
        "    let s = \"keep   spaces   inside\"   \r\n",
        "      let x = 1   \r\n",
        "    x\r\n",
        "}\r\n",
        "\r\n",
        "pub fn outside_unformatted() -> I32 {\r\n",
        "      42   \r\n",
        "}\r\n",
    );

    let end_of_messy = crlf_src.find("\r\n\r\npub fn outside_unformatted").unwrap();
    let plan = format_affected_region(&FormatRegionParams {
        path: "src/crlf.nx".into(),
        source: crlf_src.into(),
        start_byte: 0,
        end_byte: end_of_messy,
        surface: Some(SurfaceTarget::Compact),
    })
    .expect("format_affected_region should succeed on CRLF source");

    assert_eq!(plan.highest_tier, EditTier::T1);
    assert!(plan.auto_applicable);
    assert!(plan.file_changes[0].comments_preserved);
    assert!(plan.inverse_patch_available);
    let new_text = &plan.file_changes[0].edits[0].new_text;
    // Must preserve CRLF everywhere!
    assert!(!new_text.replace("\r\n", "").contains('\n'));
    // Must preserve nested block comment & exact literal `"keep   spaces   inside"`!
    assert!(new_text.contains("/* keep\r\n     /* nested */\r\n  */"));
    assert!(new_text.contains("\"keep   spaces   inside\""));
    // Must normalize indentation of `let x = 1   ` -> `        let x = 1`
    assert!(new_text.contains("        let x = 1\r\n"));
    // Must NOT touch `outside_unformatted` at all!
    assert!(!plan.unified_diff.contains("outside_unformatted"));
}

#[test]
fn format_affected_region_rejects_recovered_tree_and_mid_comment_split() {
    let broken = "pub fn bad( -> I32 {\n  1\n}\n";
    let err_broken = format_affected_region(&FormatRegionParams {
        path: "src/bad.nx".into(),
        source: broken.into(),
        start_byte: 0,
        end_byte: broken.len(),
        surface: None,
    })
    .expect_err("recovered tree must be refused");
    assert_eq!(err_broken.code, "AGT_INVALID_REQUEST");

    let with_comment = "/* hello world */\npub fn f() -> I32 = 1\n";
    let err_split = format_affected_region(&FormatRegionParams {
        path: "src/c.nx".into(),
        source: with_comment.into(),
        start_byte: 3, // strictly inside `/* hello world */`
        end_byte: 10,
        surface: None,
    })
    .expect_err("splitting inside comment must be refused");
    assert_eq!(err_split.code, "AGT_INVALID_REQUEST");
}

#[test]
fn utf8_boundary_negative_tests_multibyte_identifiers_and_emoji() {
    let src =
        "// emoji 🙂 comment\npub fn 计算(变量: I32) -> I32 {\n    let λx = 变量 + 1\n    λx\n}\n";
    let idx = LosslessSourceIndex::build(nexa_source::FileId(0), src, None);
    assert!(
        idx.is_clean_parse(),
        "Unicode XID NFC source must parse cleanly"
    );

    let emoji_byte = src.find('🙂').expect("emoji present");
    assert!(!src.is_char_boundary(emoji_byte + 1));
    assert!(!src.is_char_boundary(emoji_byte + 2));
    assert!(!src.is_char_boundary(emoji_byte + 3));

    // Splitting inside 🙂 MUST fail deterministically with AGT_INVALID_REQUEST.
    let err_emoji = format_affected_region(&FormatRegionParams {
        path: "src/u.nx".into(),
        source: src.into(),
        start_byte: emoji_byte + 2,
        end_byte: emoji_byte + 5,
        surface: None,
    })
    .expect_err("splitting emoji must fail");
    assert_eq!(err_emoji.code, "AGT_INVALID_REQUEST");

    // Splitting inside multi-byte identifier `变量` MUST fail cleanly.
    let var_byte = src.find("变量").unwrap();
    assert!(!src.is_char_boundary(var_byte + 1));
    let err_var = apply_byte_patches(
        src,
        &[BytePatch {
            start_byte: var_byte + 1,
            end_byte: var_byte + 4,
            expected_old_text: String::new(),
            new_text: "x".into(),
            reason: "invalid mid-char splice".into(),
        }],
        LineEnding::Lf,
    )
    .expect_err("splitting multi-byte identifier must fail");
    assert_eq!(err_var.code, "AGT_INVALID_REQUEST");

    // Valid UTF-8 boundary patch right on `变量` succeeds and verifies inverse!
    let var_end = var_byte + "变量".len();
    let ok_patch = apply_byte_patches(
        src,
        &[BytePatch {
            start_byte: var_byte,
            end_byte: var_end,
            expected_old_text: "变量".into(),
            new_text: "数值".into(),
            reason: "valid unicode splice".into(),
        }],
        LineEnding::Lf,
    )
    .expect("valid unicode boundary patch should succeed");
    assert!(ok_patch.inverse_verified);
    assert!(ok_patch.new_source.contains("pub fn 计算(数值: I32)"));
    assert!(ok_patch.new_source.contains("// emoji 🙂 comment"));
}

#[test]
fn identifier_validation_enforces_language_spec_2_4_rules() {
    assert!(validate_identifier("foo").is_ok());
    assert!(validate_identifier("λx").is_ok());
    assert!(validate_identifier("变量_2").is_ok());

    assert!(validate_identifier("").is_err());
    assert!(validate_identifier("_").is_err());
    assert!(validate_identifier("_leading_underscore").is_err());
    assert!(validate_identifier("fn").is_err());
    assert!(validate_identifier("struct").is_err());
    // Bidi control char rejected.
    assert!(validate_identifier("foo\u{202e}bar").is_err());
    // Non-NFC decomposed `e\u{0301}` rejected (NFC is `\u{00e9}`).
    assert!(validate_identifier("cafe\u{0301}").is_err());
    assert!(validate_identifier("caf\u{00e9}").is_ok());
}

#[test]
fn compact_and_pro_surface_parity_for_add_declaration_and_format() {
    let pro_src = concat!(
        "// Pro module header\n",
        "public fn add_one(borrow x: I32) -> I32 {\n",
        "    let y: I32 = x + 1;\n",
        "    return y;\n",
        "}\n",
    );

    let add_pro = add_declaration(&AddDeclarationParams {
        path: "src/pro_mod.nx".into(),
        source: pro_src.into(),
        anchor: DeclAnchor::EndOfFile,
        source_text:
            "public fn add_two(borrow x: I32) -> I32 {\n    let y: I32 = x + 2;\n    return y;\n}\n"
                .into(),
        surface: Some(SurfaceTarget::Pro),
    })
    .expect("Pro add_declaration must parse cleanly");
    assert_eq!(add_pro.surface, SurfaceStyle::Pro);
    assert!(add_pro.file_changes[0].comments_preserved);
    assert!(
        add_pro
            .unified_diff
            .contains("+public fn add_two(borrow x: I32) -> I32 {")
    );

    let fmt_pro = format_affected_region(&FormatRegionParams {
        path: "src/pro_mod.nx".into(),
        source:
            "public fn f(borrow x: I32) -> I32 {\n      let y: I32 = x + 1;   \n    return y;\n}\n"
                .into(),
        start_byte: 0,
        end_byte: 76,
        surface: Some(SurfaceTarget::Pro),
    })
    .expect("Pro format_affected_region must succeed");
    assert!(fmt_pro.inverse_patch_available);
}
