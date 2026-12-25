//! NACR Stage B: Type and semantic suggestions (`RECOVERY_ENGINE.md §3`, `ADR-0009`,
//! `ADR-0034`, `ADR-0043`).
//!
//! Core guarantees:
//! - **Advisory only (`T2`):** Uncertain semantic edits (`E0101`, `E0201`, `E0210`,
//!   `E0220`, `E0212`, argument/ownership hints) are NEVER auto-applied; they are
//!   emitted as structured proposals (`auto_applicable: false`) and require explicit
//!   user approval (`--approve` / `approval_token`) to apply.
//! - **Hard-blocked `T3` (`blocked_t3`):** Any edit or diagnostic touching authentication,
//!   authorization, cryptography, payments, persistence, concurrency, `unsafe`/FFI
//!   boundaries, or ownership/lifetime/Core fences (`E0401`–`E0421`, `E0501`–`E0503`,
//!   `E0601`–`E0603`, `E0920`, `E0913`) is ALWAYS classified `T3` with `blocked_t3`
//!   and refused from automated apply (`AGT_TIER3_BLOCKED`).
//! - **Read-only:** Zero disk writes during suggestion analysis.

use std::collections::BTreeSet;

use nexa_ast::Surface;
use nexa_diag::{Diagnostic, Diagnostics, RepairTier, Severity, Stage};
use nexa_parser::parse;
use nexa_sema::model::{NominalKind, SemanticModel};
use nexa_sema::{AnalysisConfig, analyze_full_with_config};
use nexa_source::{FileId, SourceMap, Span};

use crate::audit::{DiagBrief, RecoveryStage, UserApprovalStatus};
use crate::syntax::is_security_sensitive_region;
use crate::tx::{
    EditOperation, ProposalRequest, RecoveryError, StoredProposal, TxStore,
    check_edits_against_core_fence,
};

/// Structured Stage B semantic repair proposal (`T2` advisory or `T3` hard-blocked).
#[derive(Clone, Debug, PartialEq)]
pub struct SemanticSuggestion {
    /// Stable rule identifier.
    pub rule_id: String,
    /// NACR stage (`B`).
    pub stage: RecoveryStage,
    /// ADR-0009 tier (`T2` or `T3`).
    pub tier: RepairTier,
    /// Confidence score (`0.50..=0.94` for `T2`; `0.0` for hard-blocked `T3`).
    pub confidence: f64,
    /// Human-readable explanation and guidance.
    pub reason: String,
    /// Diagnostic code that triggered this suggestion.
    pub diagnostic_code: String,
    /// Primary span in the source file.
    pub span: Option<Span>,
    /// Optional concrete edit (present for literal suffix / import / spelling proposals).
    pub edit: Option<EditOperation>,
    /// Affected symbols.
    pub affected_symbols: Vec<String>,
    /// Whether auto-apply is permitted (ALWAYS `false` for Stage B `T2` & `T3`).
    pub auto_applicable: bool,
    /// Whether applying this edit is hard-blocked (`true` for `T3` / ADR-0034).
    pub apply_blocked: bool,
    /// Closed approval status (`proposal_only`, `blocked_t3`, or `blocked_adr0034`).
    pub user_approval_status: UserApprovalStatus,
    /// Machine error code if blocked (`AGT_TIER3_BLOCKED` or `AGT_CORE_WRITE_GATED`).
    pub blocked_code: Option<String>,
}

/// Complete Stage B advisory analysis output for one source unit or workspace snapshot.
#[derive(Clone, Debug)]
pub struct SemanticAnalysis {
    /// All diagnostics produced by semantic analysis.
    pub diagnostics: Diagnostics,
    /// Advisory `T2` suggestions (`auto_applicable: false`, require explicit `--approve`).
    pub t2_suggestions: Vec<SemanticSuggestion>,
    /// Hard-blocked `T3` items (`blocked_t3`, `apply_blocked: true`).
    pub t3_blocked: Vec<SemanticSuggestion>,
}

/// Classifies whether a diagnostic code is strictly hard-blocked under ADR-0009 Tier 3
/// (`RECOVERY_ENGINE.md §3.2`: `E0401`–`E0421`, `E0501`–`E0503`, `E0601`–`E0603`, `E0920`,
/// plus MIR ownership `E0913` and unsupported profile `E0801`).
#[must_use]
pub fn is_t3_diagnostic_code(code: &str) -> bool {
    let Some(rest) = code.strip_prefix('E') else {
        return false;
    };
    let Ok(num) = rest.parse::<u32>() else {
        return false;
    };
    matches!(num, 400..=499 | 500..=599 | 600..=699 | 801 | 913 | 920)
}

/// Classifies whether a proposed edit touches Tier 3 security/ownership boundaries
/// (either by diagnostic code, edit text, or security-sensitive source context).
#[must_use]
pub fn classify_semantic_edit_policy(
    code: &str,
    source: &str,
    start_byte: usize,
    end_byte: usize,
    replacement: &str,
) -> (RepairTier, UserApprovalStatus, Option<String>) {
    if is_t3_diagnostic_code(code) {
        return (
            RepairTier::T3,
            UserApprovalStatus::BlockedT3,
            Some(crate::codes::AGT_TIER3_BLOCKED.to_string()),
        );
    }
    if is_security_sensitive_region(source, start_byte, end_byte)
        || is_security_sensitive_region(replacement, 0, replacement.len())
    {
        return (
            RepairTier::T3,
            UserApprovalStatus::BlockedT3,
            Some(crate::codes::AGT_TIER3_BLOCKED.to_string()),
        );
    }
    (RepairTier::T2, UserApprovalStatus::ProposalOnly, None)
}

/// Analyzes a single UTF-8 source file with frozen `nexa-parser` + `nexa-sema`
/// (read-only!) and produces Stage B advisory `T2` suggestions and hard-blocked `T3`
/// classifications.
#[must_use]
pub fn analyze_semantic_suggestions(
    rel_path: &str,
    source: &str,
    surface: Surface,
) -> SemanticAnalysis {
    let mut sources = SourceMap::new();
    let file = sources.add_file(rel_path, source);
    let parsed = parse(file, source, surface);
    let mut diagnostics = Diagnostics::new();
    diagnostics.extend(parsed.diagnostics.as_slice().iter().cloned());
    if parsed.diagnostics.has_errors() {
        return classify_diagnostics_advisory(rel_path, source, &diagnostics, None);
    }
    let unit = nexa_sema::model::SourceUnit {
        file,
        module_path: Vec::new(),
        program: parsed.program,
    };
    let config = AnalysisConfig::default();
    let analysis = analyze_full_with_config(vec![unit], &mut sources, surface, &config);
    diagnostics.extend(analysis.diagnostics.as_slice().iter().cloned());
    classify_diagnostics_advisory(rel_path, source, &diagnostics, Some(&analysis.model))
}

/// Classifies an existing set of semantic diagnostics against `source` and optional
/// [`SemanticModel`] to produce Stage B `T2` advisory suggestions and `T3` blocks.
#[must_use]
pub fn classify_diagnostics_advisory(
    rel_path: &str,
    source: &str,
    diagnostics: &Diagnostics,
    model: Option<&SemanticModel>,
) -> SemanticAnalysis {
    let mut t2_suggestions = Vec::new();
    let mut t3_blocked = Vec::new();

    for diag in diagnostics.as_slice() {
        if diag.severity != Severity::Error && diag.severity != Severity::Warning {
            continue;
        }
        let (start_byte, end_byte) = diag
            .primary_span
            .map_or((0, 0), |s| (s.start.0 as usize, s.end.0 as usize));

        // 1. Hard-block T3 ownership / unsafe / FFI / async / concurrency / E0920.
        if is_t3_diagnostic_code(&diag.code)
            || is_security_sensitive_region(source, start_byte, end_byte)
        {
            let code_reason = if is_t3_diagnostic_code(&diag.code) {
                format!(
                    "Hard-blocked Tier 3 diagnostic `{}` ({}); ownership, unsafe/FFI, concurrency, and codegen contract errors are never auto-repaired (ADR-0009 / ADR-0034)",
                    diag.code, diag.message
                )
            } else {
                format!(
                    "Hard-blocked Tier 3 security-sensitive context for `{}` ({}); authentication/authorization/crypto/payments/persistence/concurrency/unsafe/FFI code is never auto-modified (ADR-0009)",
                    diag.code, diag.message
                )
            };
            t3_blocked.push(SemanticSuggestion {
                rule_id: "t3_hard_block".to_string(),
                stage: RecoveryStage::B,
                tier: RepairTier::T3,
                confidence: 0.0,
                reason: code_reason,
                diagnostic_code: diag.code.clone(),
                span: diag.primary_span,
                edit: None,
                affected_symbols: Vec::new(),
                auto_applicable: false,
                apply_blocked: true,
                user_approval_status: UserApprovalStatus::BlockedT3,
                blocked_code: Some(crate::codes::AGT_TIER3_BLOCKED.to_string()),
            });
            continue;
        }

        // 2. Non-T3 semantic errors/warnings -> strictly advisory T2 suggestions!
        match diag.code.as_str() {
            "E0101" => {
                if let Some(sugg) = suggest_for_unresolved_name(rel_path, source, diag, model) {
                    t2_suggestions.push(sugg);
                }
            }
            "E0201" => {
                if let Some(sugg) = suggest_for_type_mismatch(rel_path, source, diag) {
                    t2_suggestions.push(sugg);
                } else {
                    t2_suggestions.push(generic_t2_guidance(
                        "type_mismatch_guidance",
                        rel_path,
                        diag,
                        0.72,
                        format!(
                            "Advisory type-mismatch review (E0201): {} (requires explicit approval to edit)",
                            diag.message
                        ),
                    ));
                }
            }
            "E0203" => {
                t2_suggestions.push(suggest_for_invalid_call(rel_path, diag, model));
            }
            "E0210" => {
                t2_suggestions.push(suggest_for_trait_issue(rel_path, diag, model));
            }
            "E0220" => {
                t2_suggestions.push(suggest_for_non_exhaustive_match(rel_path, diag, model));
            }
            "E0212" => {
                t2_suggestions.push(suggest_for_missing_member(rel_path, diag, model));
            }
            "W0201" => {
                t2_suggestions.push(generic_t2_guidance(
                    "must_use_result_warning",
                    rel_path,
                    diag,
                    0.85,
                    "Ignored `Result<T, E>` (W0201): handle with `match`, `?`, or explicit error propagation (advisory T2; never auto-applied)".to_string(),
                ));
            }
            code if code.starts_with('E') => {
                // Any other semantic error in E0100–E0799 or E1000–E1099: advisory T2 guidance.
                t2_suggestions.push(generic_t2_guidance(
                    "semantic_advisory_guidance",
                    rel_path,
                    diag,
                    0.65,
                    format!(
                        "Advisory semantic guidance ({code}): {} (T2 proposal only; requires explicit approval)",
                        diag.message
                    ),
                ));
            }
            _ => {}
        }
    }

    SemanticAnalysis {
        diagnostics: diagnostics.clone(),
        t2_suggestions,
        t3_blocked,
    }
}

/// Records all Stage B suggestions (`T2` and `T3`) as proposals in `.nexa/agent-tx/`
/// WITHOUT modifying any workspace file on disk.
///
/// # Errors
/// Returns [`RecoveryError`] on path escape or I/O failure.
pub fn record_semantic_proposals(
    store: &TxStore,
    analysis: &SemanticAnalysis,
    trigger: impl Into<String>,
) -> Result<Vec<StoredProposal>, RecoveryError> {
    let trigger_str = trigger.into();
    let mut stored = Vec::new();
    for sugg in analysis
        .t2_suggestions
        .iter()
        .chain(analysis.t3_blocked.iter())
    {
        let edits: Vec<EditOperation> = sugg.edit.iter().cloned().collect();
        let diags = analysis
            .diagnostics
            .as_slice()
            .iter()
            .filter(|d| d.code == sugg.diagnostic_code)
            .map(DiagBrief::from_diag)
            .collect();
        let prop = store.record_proposal(ProposalRequest {
            trigger: trigger_str.clone(),
            stage: RecoveryStage::B,
            tier: sugg.tier,
            confidence: sugg.confidence,
            reason: sugg.reason.clone(),
            affected_symbols: sugg.affected_symbols.clone(),
            edits,
            diagnostics_before: diags,
            timestamp_epoch: None,
        })?;
        stored.push(prop);
    }
    Ok(stored)
}

/// Helper: converts a list of `Diagnostic`s from a workspace/package check into
/// Stage B advisory `T2` & `T3` suggestions without requiring a full `SemanticModel`.
#[must_use]
pub fn suggest_from_diagnostics(
    rel_path: &str,
    source: &str,
    diagnostics: &Diagnostics,
) -> SemanticAnalysis {
    classify_diagnostics_advisory(rel_path, source, diagnostics, None)
}

fn suggest_for_unresolved_name(
    rel_path: &str,
    source: &str,
    diag: &Diagnostic,
    model: Option<&SemanticModel>,
) -> Option<SemanticSuggestion> {
    let span = diag.primary_span?;
    let start = span.start.0 as usize;
    let end = span.end.0 as usize;
    let raw_slice = source.get(start..end).unwrap_or("").trim();
    let ident = if !raw_slice.is_empty()
        && raw_slice
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_')
    {
        raw_slice.to_string()
    } else {
        extract_backtick_ident(&diag.message).unwrap_or_default()
    };
    if ident.is_empty() {
        return Some(generic_t2_guidance(
            "unresolved_name_guidance",
            rel_path,
            diag,
            0.70,
            format!("Unresolved name (E0101): {}", diag.message),
        ));
    }

    // Search `SemanticModel::symbols` for exact symbol in another module or close Levenshtein match.
    if let Some(model) = model {
        let mut exact_other_module: Vec<(String, String)> = Vec::new();
        let mut near_matches: Vec<(usize, String, String)> = Vec::new();
        for sym in model.symbols.symbols() {
            let mod_info = model.symbols.module(sym.module);
            let qual = if mod_info.path.is_empty() {
                sym.name.clone()
            } else {
                format!("{}::{}", mod_info.path.join("::"), sym.name)
            };
            if sym.name == ident {
                exact_other_module.push((qual, sym.name.clone()));
            } else {
                let dist = bounded_levenshtein(&ident, &sym.name, 3);
                if dist > 0 && dist <= 2 && ident.len() >= 3 {
                    near_matches.push((dist, sym.name.clone(), qual));
                }
            }
        }
        exact_other_module.sort();
        near_matches.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)));

        if let Some((qual, _)) = exact_other_module.first()
            && let Some((mod_path, _)) = qual.rsplit_once("::")
        {
            let insert_pos = import_insert_position(source);
            let use_stmt = format!("use {mod_path}::{ident};\n");
            return Some(SemanticSuggestion {
                rule_id: "missing_import_suggestion".to_string(),
                stage: RecoveryStage::B,
                tier: RepairTier::T2,
                confidence: 0.90,
                reason: format!(
                    "Unresolved name `{ident}` (E0101): candidate import `use {mod_path}::{ident};` (advisory T2; never auto-applied without approval)"
                ),
                diagnostic_code: diag.code.clone(),
                span: Some(span),
                edit: Some(EditOperation {
                    rel_path: rel_path.to_string(),
                    start_byte: insert_pos,
                    end_byte: insert_pos,
                    replacement: use_stmt,
                }),
                affected_symbols: vec![qual.clone()],
                auto_applicable: false,
                apply_blocked: false,
                user_approval_status: UserApprovalStatus::ProposalOnly,
                blocked_code: None,
            });
        }

        if let Some((dist, best_name, best_qual)) = near_matches.first() {
            let conf = if *dist == 1 { 0.78 } else { 0.68 };
            let edit = if start < end && end <= source.len() {
                Some(EditOperation {
                    rel_path: rel_path.to_string(),
                    start_byte: start,
                    end_byte: end,
                    replacement: best_name.clone(),
                })
            } else {
                None
            };
            return Some(SemanticSuggestion {
                rule_id: "unresolved_name_spelling_suggestion".to_string(),
                stage: RecoveryStage::B,
                tier: RepairTier::T2,
                confidence: conf,
                reason: format!(
                    "Unresolved name `{ident}` (E0101): did you mean `{best_name}` (`{best_qual}`, edit distance {dist})? (advisory T2; requires explicit approval)"
                ),
                diagnostic_code: diag.code.clone(),
                span: Some(span),
                edit,
                affected_symbols: vec![best_qual.clone()],
                auto_applicable: false,
                apply_blocked: false,
                user_approval_status: UserApprovalStatus::ProposalOnly,
                blocked_code: None,
            });
        }
    }

    Some(generic_t2_guidance(
        "unresolved_name_guidance",
        rel_path,
        diag,
        0.65,
        format!("Unresolved name `{ident}` (E0101): {}", diag.message),
    ))
}

fn suggest_for_type_mismatch(
    rel_path: &str,
    source: &str,
    diag: &Diagnostic,
) -> Option<SemanticSuggestion> {
    let span = diag.primary_span?;
    let start = span.start.0 as usize;
    let end = span.end.0 as usize;
    let token_text = source.get(start..end)?.trim();
    let msg = &diag.message;

    // Check unambiguous integer literal suffix suggestion (`0` -> `0i64`, `0i32` -> `0i64`, etc.).
    if !token_text.is_empty()
        && let Some(expected_ty) = extract_expected_primitive_int(msg)
    {
        let digits_end = token_text.bytes().take_while(u8::is_ascii_digit).count();
        let suffix_part = &token_text[digits_end..];
        let is_int_suffix = matches!(
            suffix_part,
            "" | "i8"
                | "i16"
                | "i32"
                | "i64"
                | "i128"
                | "isize"
                | "u8"
                | "u16"
                | "u32"
                | "u64"
                | "u128"
                | "usize"
        );
        if digits_end > 0 && is_int_suffix {
            let replacement = format!("{}{expected_ty}", &token_text[..digits_end]);
            if replacement != token_text {
                return Some(SemanticSuggestion {
                    rule_id: "integer_literal_suffix_suggestion".to_string(),
                    stage: RecoveryStage::B,
                    tier: RepairTier::T2,
                    confidence: 0.88,
                    reason: format!(
                        "Type mismatch (E0201): adjust literal `{token_text}` to `{replacement}` to match expected `{expected_ty}` (advisory T2; never auto-applied)"
                    ),
                    diagnostic_code: diag.code.clone(),
                    span: Some(span),
                    edit: Some(EditOperation {
                        rel_path: rel_path.to_string(),
                        start_byte: start,
                        end_byte: end,
                        replacement,
                    }),
                    affected_symbols: Vec::new(),
                    auto_applicable: false,
                    apply_blocked: false,
                    user_approval_status: UserApprovalStatus::ProposalOnly,
                    blocked_code: None,
                });
            }
        }
    }

    // Check missing `?` propagation when expected type is Result/Option and found is Result/Option.
    if (msg.contains("Result<") || msg.contains("Option<"))
        && end <= source.len()
        && !source[end..].trim_start().starts_with('?')
    {
        return Some(SemanticSuggestion {
            rule_id: "try_operator_suggestion".to_string(),
            stage: RecoveryStage::B,
            tier: RepairTier::T2,
            confidence: 0.78,
            reason: format!(
                "Type mismatch (E0201): consider `?` propagation if enclosing function return type is compatible ({msg}) (advisory T2; never auto-applied)"
            ),
            diagnostic_code: diag.code.clone(),
            span: Some(span),
            edit: Some(EditOperation {
                rel_path: rel_path.to_string(),
                start_byte: end,
                end_byte: end,
                replacement: "?".to_string(),
            }),
            affected_symbols: Vec::new(),
            auto_applicable: false,
            apply_blocked: false,
            user_approval_status: UserApprovalStatus::ProposalOnly,
            blocked_code: None,
        });
    }
    None
}

fn suggest_for_invalid_call(
    rel_path: &str,
    diag: &Diagnostic,
    model: Option<&SemanticModel>,
) -> SemanticSuggestion {
    let sig_hint = model
        .map(|m| {
            let names: Vec<&str> = m
                .signatures
                .keys()
                .take(8)
                .map(|id| m.symbols.symbol(*id).name.as_str())
                .collect();
            if names.is_empty() {
                String::new()
            } else {
                format!("; known callable signatures: {}", names.join(", "))
            }
        })
        .unwrap_or_default();
    generic_t2_guidance(
        "invalid_call_signature_guidance",
        rel_path,
        diag,
        0.75,
        format!(
            "Invalid call (E0203): {}{sig_hint} (check parameter count and `borrow`/`mut`/`take` modes; advisory T2)",
            diag.message
        ),
    )
}

fn suggest_for_trait_issue(
    rel_path: &str,
    diag: &Diagnostic,
    model: Option<&SemanticModel>,
) -> SemanticSuggestion {
    let trait_list = model
        .map(|m| {
            let names: Vec<&str> = m.traits.values().map(|t| t.name.as_str()).take(8).collect();
            if names.is_empty() {
                String::new()
            } else {
                format!("; declared traits: {}", names.join(", "))
            }
        })
        .unwrap_or_default();
    generic_t2_guidance(
        "trait_constraint_guidance",
        rel_path,
        diag,
        0.80,
        format!(
            "Trait constraint guidance (E0210): {}{trait_list} (advisory T2)",
            diag.message
        ),
    )
}

fn suggest_for_non_exhaustive_match(
    rel_path: &str,
    diag: &Diagnostic,
    model: Option<&SemanticModel>,
) -> SemanticSuggestion {
    let enum_hint = model
        .map(|m| {
            let enums: Vec<String> = m
                .defs
                .values()
                .filter(|d| d.kind == NominalKind::Enum)
                .take(4)
                .map(|d| {
                    let vs: Vec<&str> = d.variants.iter().map(|v| v.name.as_str()).collect();
                    format!("{}::{{{}}}", d.name, vs.join(", "))
                })
                .collect();
            if enums.is_empty() {
                String::new()
            } else {
                format!("; declared enum variants: {}", enums.join("; "))
            }
        })
        .unwrap_or_default();
    generic_t2_guidance(
        "non_exhaustive_match_guidance",
        rel_path,
        diag,
        0.84,
        format!(
            "Non-exhaustive match guidance (E0220): {}{enum_hint} (add missing arms explicitly; advisory T2, never auto-inserted)",
            diag.message
        ),
    )
}

fn suggest_for_missing_member(
    rel_path: &str,
    diag: &Diagnostic,
    model: Option<&SemanticModel>,
) -> SemanticSuggestion {
    let struct_hint = model
        .map(|m| {
            let structs: Vec<String> = m
                .defs
                .values()
                .filter(|d| d.kind == NominalKind::Struct)
                .take(4)
                .map(|d| {
                    let fs: Vec<&str> = d.fields.iter().map(|f| f.name.as_str()).collect();
                    format!("{} {{{}}}", d.name, fs.join(", "))
                })
                .collect();
            if structs.is_empty() {
                String::new()
            } else {
                format!("; declared struct layouts: {}", structs.join("; "))
            }
        })
        .unwrap_or_default();
    generic_t2_guidance(
        "missing_member_guidance",
        rel_path,
        diag,
        0.80,
        format!(
            "Missing member/field guidance (E0212): {}{struct_hint} (advisory T2)",
            diag.message
        ),
    )
}

fn generic_t2_guidance(
    rule_id: &str,
    _rel_path: &str,
    diag: &Diagnostic,
    confidence: f64,
    reason: String,
) -> SemanticSuggestion {
    let _ = Stage::Type;
    let _ = FileId(0);
    generic_t2_guidance_inner(rule_id, diag, confidence, reason)
}

fn generic_t2_guidance_inner(
    rule_id: &str,
    diag: &Diagnostic,
    confidence: f64,
    reason: String,
) -> SemanticSuggestion {
    SemanticSuggestion {
        rule_id: rule_id.to_string(),
        stage: RecoveryStage::B,
        tier: RepairTier::T2,
        confidence: confidence.clamp(0.50, 0.94),
        reason,
        diagnostic_code: diag.code.clone(),
        span: diag.primary_span,
        edit: None,
        affected_symbols: Vec::new(),
        auto_applicable: false,
        apply_blocked: false,
        user_approval_status: UserApprovalStatus::ProposalOnly,
        blocked_code: None,
    }
}

fn extract_backtick_ident(msg: &str) -> Option<String> {
    let start = msg.find('`')? + 1;
    let rest = &msg[start..];
    let end = rest.find('`')?;
    let ident = rest[..end].trim();
    if !ident.is_empty() && ident.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        Some(ident.to_string())
    } else {
        None
    }
}

fn extract_expected_primitive_int(msg: &str) -> Option<&'static str> {
    const PAIRS: [(&str, &str); 24] = [
        ("i128", "i128"),
        ("i64", "i64"),
        ("isize", "isize"),
        ("i32", "i32"),
        ("i16", "i16"),
        ("i8", "i8"),
        ("u128", "u128"),
        ("u64", "u64"),
        ("usize", "usize"),
        ("u32", "u32"),
        ("u16", "u16"),
        ("u8", "u8"),
        ("I128", "i128"),
        ("I64", "i64"),
        ("Isize", "isize"),
        ("I32", "i32"),
        ("I16", "i16"),
        ("I8", "i8"),
        ("U128", "u128"),
        ("U64", "u64"),
        ("Usize", "usize"),
        ("U32", "u32"),
        ("U16", "u16"),
        ("U8", "u8"),
    ];
    let lower = msg.to_ascii_lowercase();
    let expected_idx = lower.find("expected")?;
    let after_expected = &msg[expected_idx..];
    // Restrict search strictly to the expected clause (stop before `found`) so we never
    // confuse the found type for the expected type.
    let clause = if let Some(found_rel) = after_expected.to_ascii_lowercase().find("found") {
        &after_expected[..found_rel]
    } else {
        after_expected
    };
    for (needle, suffix) in PAIRS {
        if clause.contains(needle) {
            return Some(suffix);
        }
    }
    None
}

fn import_insert_position(source: &str) -> usize {
    // Insert after existing leading `use ...;` lines (preserving leading header comments).
    let mut pos = 0usize;
    for line in source.split_inclusive('\n') {
        let trimmed = line.trim_start();
        if trimmed.starts_with("use ") || trimmed.is_empty() || trimmed.starts_with("//") {
            pos += line.len();
        } else {
            break;
        }
    }
    pos
}

/// Bounded Levenshtein distance (returns `max_dist + 1` if exceeded).
#[must_use]
pub fn bounded_levenshtein(a: &str, b: &str, max_dist: usize) -> usize {
    let a_bytes = a.as_bytes();
    let b_bytes = b.as_bytes();
    if a_bytes.len().abs_diff(b_bytes.len()) > max_dist {
        return max_dist + 1;
    }
    let mut prev: Vec<usize> = (0..=b_bytes.len()).collect();
    let mut curr = vec![0usize; b_bytes.len() + 1];
    for (i, &ca) in a_bytes.iter().enumerate() {
        curr[0] = i + 1;
        let mut row_min = curr[0];
        for (j, &cb) in b_bytes.iter().enumerate() {
            let cost = usize::from(ca != cb);
            let val = (prev[j + 1] + 1).min(curr[j] + 1).min(prev[j] + cost);
            curr[j + 1] = val;
            if val < row_min {
                row_min = val;
            }
        }
        if row_min > max_dist {
            return max_dist + 1;
        }
        std::mem::swap(&mut prev, &mut curr);
    }
    prev[b_bytes.len()]
}

/// Convenience: applies an approved `T2` suggestion through Stage E `TxStore`,
/// enforcing explicit approval, T3 hard-block, and ADR-0034 Core fence.
///
/// # Errors
/// Returns `AGT_APPROVAL_REQUIRED`, `AGT_TIER3_BLOCKED`, `AGT_CORE_WRITE_GATED`,
/// or `AGT_INVALID_PROPOSAL` if the suggestion has no concrete edit.
pub fn apply_semantic_suggestion(
    store: &TxStore,
    suggestion: &SemanticSuggestion,
    approved: bool,
    approval_token: Option<String>,
    trigger: impl Into<String>,
) -> Result<crate::tx::AppliedTx, RecoveryError> {
    if suggestion.apply_blocked || suggestion.tier == RepairTier::T3 {
        return Err(RecoveryError::new(
            crate::codes::AGT_TIER3_BLOCKED,
            format!(
                "Tier 3 diagnostic `{}` is hard-blocked from apply",
                suggestion.diagnostic_code
            ),
        ));
    }
    let Some(edit) = suggestion.edit.clone() else {
        return Err(RecoveryError::new(
            crate::codes::AGT_INVALID_PROPOSAL,
            format!(
                "suggestion `{}` is advisory guidance only (no mechanical edit to apply)",
                suggestion.rule_id
            ),
        ));
    };
    let core_fence = check_edits_against_core_fence(store, std::slice::from_ref(&edit), &[]);
    store.apply_transaction(crate::tx::ApplyRequest {
        trigger: trigger.into(),
        stage: RecoveryStage::B,
        tier: suggestion.tier,
        confidence: suggestion.confidence,
        reason: suggestion.reason.clone(),
        affected_symbols: suggestion.affected_symbols.clone(),
        edits: vec![edit],
        diagnostics_before: vec![DiagBrief::new(
            suggestion.diagnostic_code.clone(),
            Severity::Error,
            Stage::Type,
            suggestion.span.map_or(0, |s| s.start.0),
            suggestion.span.map_or(0, |s| s.end.0),
        )],
        diagnostics_after: Vec::new(),
        diagnostics_introduced: Vec::new(),
        tests_executed: Vec::new(),
        test_outcomes: crate::audit::TestOutcomeSummary::default(),
        approved,
        approval_token,
        core_fence,
        timestamp_epoch: None,
    })
}

/// Checks whether a source string contains a component/symbol name (helper for Stage C/B).
#[must_use]
pub fn defined_symbol_names(source: &str, surface: Surface) -> BTreeSet<String> {
    let mut sources = SourceMap::new();
    let file = sources.add_file("symbols.nx", source);
    let parsed = parse(file, source, surface);
    let mut out = BTreeSet::new();
    for item in &parsed.program.items {
        let name = match &item.kind {
            nexa_ast::ItemKind::Function(f) => Some(f.name.clone()),
            nexa_ast::ItemKind::Struct(s) => Some(s.name.clone()),
            nexa_ast::ItemKind::Enum(e) => Some(e.name.clone()),
            nexa_ast::ItemKind::Trait(t) => Some(t.name.clone()),
            nexa_ast::ItemKind::Component(c) => Some(c.name.clone()),
            nexa_ast::ItemKind::Module(m) => Some(m.name.clone()),
            nexa_ast::ItemKind::Const(c) => Some(c.name.clone()),
            nexa_ast::ItemKind::TypeAlias(t) => Some(t.name.clone()),
            _ => None,
        };
        if let Some(n) = name {
            out.insert(n);
        }
    }
    out
}
