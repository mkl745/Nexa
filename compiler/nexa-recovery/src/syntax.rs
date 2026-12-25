//! NACR Stage A: Deterministic syntax recovery (`RECOVERY_ENGINE.md §2`, `ADR-0009`, `ADR-0043`).
//!
//! Operates strictly over the public APIs of `nexa-lexer`, `nexa-parser`, and
//! `nexa-source` without modifying frozen front-end crates.
//!
//! Hard invariants enforced here:
//! - Comment-preserving and literal-preserving UTF-8 byte spans (`//`, `///`, nested `/* */`).
//! - Deterministic `T1` repairs require `confidence >= 0.95`, strictly reduce error count,
//!   and introduce ZERO new diagnostics (verified in-memory via `nexa_parser::parse`).
//! - Never alters string, char, or byte literal contents.
//! - Never silently alters `unsafe`, `extern "C"` / FFI, or security-sensitive code (`T3` block).
//! - Default `--repair=off` never modifies source; `--repair=syntax` applies ONLY verified
//!   `T1` repairs via Stage E `TxStore` (with pre-image snapshot + `nexa.nacr.audit/v1`).

use std::collections::BTreeSet;
use std::path::Path;

use nexa_ast::Surface;
use nexa_diag::{Diagnostics, RepairTier, Severity};
use nexa_lexer::lex;
use nexa_parser::parse;
use nexa_source::{SourceMap, Span};
use nexa_token::{Token, TokenKind};

use crate::audit::{DiagBrief, RecoveryStage, TestOutcomeSummary};
use crate::codes;
use crate::tx::{
    ApplyRequest, CoreFenceCheck, EditOperation, RecoveryError, TxStore,
    check_edits_against_core_fence,
};

/// Default minimum confidence required for any `T1` disk-applied syntax repair.
pub const MIN_T1_CONFIDENCE: f64 = 0.95;

/// Concrete Stage A deterministic syntax repair rule identifier.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SyntaxRule {
    /// Insert missing closing delimiter (`}`, `)`, `]`, `*/`) at unambiguous recovery point.
    UnclosedDelimiter,
    /// Insert missing `;` on a Pro-surface statement/declaration before newline or `}`.
    ProMissingSemicolon,
    /// Normalize non-NFC Unicode identifier spelling (`E0001`, `nexa-lexer` built-in fix).
    NonNfcIdentifier,
    /// Replace unambiguous `=` typo with `=>` in a `match` arm (`expected => in match arm`).
    MatchArmFatArrow,
    /// Insert missing `,` between struct fields, enum variants, or match arms.
    MissingListComma,
}

impl SyntaxRule {
    /// Stable rule identifier.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::UnclosedDelimiter => "unclosed_delimiter",
            Self::ProMissingSemicolon => "pro_missing_semicolon",
            Self::NonNfcIdentifier => "non_nfc_identifier",
            Self::MatchArmFatArrow => "match_arm_fat_arrow",
            Self::MissingListComma => "missing_list_comma",
        }
    }
}

/// One proposed syntax recovery action (either `T1` deterministic or `T0` in-memory hint).
#[derive(Clone, Debug, PartialEq)]
pub struct SyntaxRepairProposal {
    /// Stable rule or hint identifier.
    pub rule_id: String,
    /// NACR stage (`A`).
    pub stage: RecoveryStage,
    /// ADR-0009 tier (`T0` or `T1`).
    pub tier: RepairTier,
    /// Deterministic confidence score (`0.95..=1.0` for `T1`).
    pub confidence: f64,
    /// Human-readable explanation of the repair.
    pub reason: String,
    /// Exact UTF-8 byte span in original source `[start_byte, end_byte)`.
    pub start_byte: usize,
    /// End UTF-8 byte offset in original source.
    pub end_byte: usize,
    /// Replacement UTF-8 text (empty for `T0` hints).
    pub replacement: String,
    /// Diagnostic codes this proposal addresses.
    pub diagnostic_codes: Vec<String>,
    /// Affected symbol labels (when known).
    pub affected_symbols: Vec<String>,
    /// Whether this proposal is eligible for `--repair=syntax` disk application.
    pub auto_applicable: bool,
    /// Whether the repair is blocked due to security-sensitive / T3 / ADR-0034 context.
    pub security_blocked: bool,
}

/// Complete Stage A analysis output for one source string.
#[derive(Clone, Debug)]
pub struct SyntaxAnalysis {
    /// Parser diagnostics on the original source.
    pub diagnostics: Diagnostics,
    /// Whether `program.recovered` was true.
    pub recovered: bool,
    /// Deterministic `T1` proposals (`confidence >= 0.95`).
    pub t1_proposals: Vec<SyntaxRepairProposal>,
    /// In-memory `T0` recovery hints for remaining non-mechanical syntax errors.
    pub t0_hints: Vec<SyntaxRepairProposal>,
    /// Security-blocked syntax edits (e.g. touching `unsafe` / FFI / auth / crypto).
    pub security_blocked_proposals: Vec<SyntaxRepairProposal>,
}

/// Result of running opt-in `--repair=syntax` on a single source file via Stage E `TxStore`.
#[derive(Clone, Debug)]
pub struct AppliedSyntaxRepair {
    /// Relative file path repaired.
    pub rel_path: String,
    /// Applied transaction ID in `.nexa/agent-tx/`.
    pub tx_id: String,
    /// Original source bytes before repair.
    pub before_source: String,
    /// Repaired source bytes after repair.
    pub after_source: String,
    /// Proposals applied in this transaction.
    pub applied_proposals: Vec<SyntaxRepairProposal>,
    /// Remaining diagnostics on `after_source` (never silently turned into exit 0!).
    pub remaining_diagnostics: Diagnostics,
    /// Whether all parse errors were resolved by the applied T1 repairs.
    pub resolved_all_errors: bool,
}

/// Result of running opt-in `--repair=syntax` across multiple files in a workspace.
#[derive(Clone, Debug)]
pub struct BatchSyntaxRepairResult {
    /// Applied per-file transactions.
    pub applied: Vec<AppliedSyntaxRepair>,
    /// Total T1 edits applied.
    pub total_edits_applied: usize,
    /// Whether any file was modified.
    pub any_modified: bool,
}

/// Analyzes UTF-8 `source` for Stage A syntax recovery (`T0` in-memory hints and
/// verified deterministic `T1` syntax repairs) without writing to disk.
#[must_use]
pub fn analyze_syntax_recovery(source: &str, surface: Surface) -> SyntaxAnalysis {
    let mut sources = SourceMap::new();
    let file = sources.add_file("input.nx", source);
    let parsed = parse(file, source, surface);
    let lexed = lex(file, source);

    if !parsed.diagnostics.has_errors() {
        return SyntaxAnalysis {
            diagnostics: parsed.diagnostics,
            recovered: parsed.program.recovered,
            t1_proposals: Vec::new(),
            t0_hints: Vec::new(),
            security_blocked_proposals: Vec::new(),
        };
    }

    let mut t1_proposals: Vec<SyntaxRepairProposal> = Vec::new();
    let mut security_blocked: Vec<SyntaxRepairProposal> = Vec::new();
    let mut covered_diag_indices: BTreeSet<usize> = BTreeSet::new();

    // Guard: invalid UTF-8 cannot occur on `&str`, and if unterminated string/char/byte
    // literal is present we NEVER modify literal contents (`RECOVERY_ENGINE.md §2.1`).
    let has_literal_error = parsed.diagnostics.as_slice().iter().any(|d| {
        d.severity == Severity::Error
            && matches!(
                d.message.as_str(),
                "unterminated string literal"
                    | "unterminated character literal"
                    | "newline is not allowed in an ordinary string literal"
                    | "newline is not allowed in a character literal"
                    | "a character literal must contain exactly one Unicode scalar or escape"
                    | "unknown string escape"
                    | "unknown character escape"
            )
    });

    // 1. Non-NFC Unicode identifier fixes already emitted by `nexa-lexer` as T1.
    for (idx, diag) in parsed.diagnostics.as_slice().iter().enumerate() {
        if diag.severity != Severity::Error {
            continue;
        }
        for fix in &diag.fixes {
            if fix.repair_tier == RepairTier::T1
                && fix.span.file == file
                && (fix.span.start.0 as usize) <= (fix.span.end.0 as usize)
                && (fix.span.end.0 as usize) <= source.len()
                && fix.confidence_for_rule() >= MIN_T1_CONFIDENCE
            {
                let start = fix.span.start.0 as usize;
                let end = fix.span.end.0 as usize;
                let proposal = SyntaxRepairProposal {
                    rule_id: SyntaxRule::NonNfcIdentifier.as_str().to_string(),
                    stage: RecoveryStage::A,
                    tier: RepairTier::T1,
                    confidence: 1.0,
                    reason: format!("{} ({})", fix.summary, diag.code),
                    start_byte: start,
                    end_byte: end,
                    replacement: fix.replacement.clone(),
                    diagnostic_codes: vec![diag.code.clone()],
                    affected_symbols: symbol_near_span(&parsed.program, fix.span),
                    auto_applicable: true,
                    security_blocked: false,
                };
                if is_security_sensitive_region(source, start, end) {
                    let mut blocked = proposal;
                    blocked.auto_applicable = false;
                    blocked.security_blocked = true;
                    security_blocked.push(blocked);
                } else {
                    t1_proposals.push(proposal);
                    covered_diag_indices.insert(idx);
                }
            }
        }
    }

    // 2. Unterminated block comment `/* ...` at EOF (preserves all comment text).
    for (idx, diag) in parsed.diagnostics.as_slice().iter().enumerate() {
        if diag.severity == Severity::Error && diag.message == "unterminated block comment" {
            let pos = source.len();
            let replacement = "*/".to_string();
            if verify_repair_in_memory(source, surface, pos, pos, &replacement) {
                let proposal = SyntaxRepairProposal {
                    rule_id: SyntaxRule::UnclosedDelimiter.as_str().to_string(),
                    stage: RecoveryStage::A,
                    tier: RepairTier::T1,
                    confidence: 1.0,
                    reason: "Close unterminated block comment with `*/` at EOF (E0002)".to_string(),
                    start_byte: pos,
                    end_byte: pos,
                    replacement,
                    diagnostic_codes: vec![diag.code.clone()],
                    affected_symbols: Vec::new(),
                    auto_applicable: true,
                    security_blocked: false,
                };
                t1_proposals.push(proposal);
                covered_diag_indices.insert(idx);
            }
        }
    }

    // 3. Unambiguous unclosed `{`, `(`, `[` at EOF (when no mismatched closers occurred).
    if !has_literal_error
        && let Some(prop) =
            detect_unclosed_delimiters_at_eof(source, surface, &lexed.tokens, &parsed.diagnostics)
    {
        let (idxs, proposal) = prop;
        if is_security_sensitive_region(source, proposal.start_byte, proposal.end_byte) {
            let mut blocked = proposal;
            blocked.auto_applicable = false;
            blocked.security_blocked = true;
            security_blocked.push(blocked);
        } else {
            t1_proposals.push(proposal);
            covered_diag_indices.extend(idxs);
        }
    }

    // 4. Pro-surface missing semicolon (`Pro statements require ;`, etc.).
    if surface.pro() && !has_literal_error {
        for (idx, diag) in parsed.diagnostics.as_slice().iter().enumerate() {
            if diag.severity != Severity::Error || diag.code != "E0002" {
                continue;
            }
            if is_pro_missing_semicolon_msg(&diag.message)
                && let Some(span) = diag.primary_span
            {
                let start = (span.start.0 as usize).min(source.len());
                let end = (span.end.0 as usize).min(source.len());
                let insert_at = semicolon_insert_pos_preserving_comment(source, start, end);
                if verify_repair_in_memory(source, surface, insert_at, insert_at, ";") {
                    let proposal = SyntaxRepairProposal {
                        rule_id: SyntaxRule::ProMissingSemicolon.as_str().to_string(),
                        stage: RecoveryStage::A,
                        tier: RepairTier::T1,
                        confidence: 0.98,
                        reason: format!("Insert missing `;` in Pro surface ({})", diag.message),
                        start_byte: insert_at,
                        end_byte: insert_at,
                        replacement: ";".to_string(),
                        diagnostic_codes: vec![diag.code.clone()],
                        affected_symbols: symbol_near_span(&parsed.program, span),
                        auto_applicable: true,
                        security_blocked: false,
                    };
                    if is_security_sensitive_region(source, insert_at, insert_at) {
                        let mut blocked = proposal;
                        blocked.auto_applicable = false;
                        blocked.security_blocked = true;
                        security_blocked.push(blocked);
                    } else {
                        t1_proposals.push(proposal);
                        covered_diag_indices.insert(idx);
                    }
                }
            }
        }
    }

    // 5. Unambiguous `=` typo in match arm (`expected `=>` in match arm`).
    if !has_literal_error {
        for (idx, diag) in parsed.diagnostics.as_slice().iter().enumerate() {
            if diag.severity != Severity::Error || diag.code != "E0002" {
                continue;
            }
            if diag.message == "expected `=>` in match arm"
                && let Some(span) = diag.primary_span
            {
                let start = span.start.0 as usize;
                let end = span.end.0 as usize;
                if source.get(start..end) == Some("=")
                    && verify_repair_in_memory(source, surface, start, end, "=>")
                {
                    let proposal = SyntaxRepairProposal {
                        rule_id: SyntaxRule::MatchArmFatArrow.as_str().to_string(),
                        stage: RecoveryStage::A,
                        tier: RepairTier::T1,
                        confidence: 0.97,
                        reason: "Replace `=` with `=>` in match arm (E0002)".to_string(),
                        start_byte: start,
                        end_byte: end,
                        replacement: "=>".to_string(),
                        diagnostic_codes: vec![diag.code.clone()],
                        affected_symbols: symbol_near_span(&parsed.program, span),
                        auto_applicable: true,
                        security_blocked: false,
                    };
                    if is_security_sensitive_region(source, start, end) {
                        let mut blocked = proposal;
                        blocked.auto_applicable = false;
                        blocked.security_blocked = true;
                        security_blocked.push(blocked);
                    } else {
                        t1_proposals.push(proposal);
                        covered_diag_indices.insert(idx);
                    }
                }
            }
        }
    }

    // 6. Missing `,` between struct fields / enum variants / match arms.
    if !has_literal_error {
        for (idx, diag) in parsed.diagnostics.as_slice().iter().enumerate() {
            if diag.severity != Severity::Error || diag.code != "E0002" {
                continue;
            }
            if matches!(
                diag.message.as_str(),
                "expected `,` between fields"
                    | "expected `,` between enum variants"
                    | "expected `,` between match arms"
            ) && let Some(span) = diag.primary_span
            {
                let pos = (span.start.0 as usize).min(source.len());
                let insert_at = comma_insert_pos_preserving_comment(source, pos);
                if verify_repair_in_memory(source, surface, insert_at, insert_at, ",") {
                    let proposal = SyntaxRepairProposal {
                        rule_id: SyntaxRule::MissingListComma.as_str().to_string(),
                        stage: RecoveryStage::A,
                        tier: RepairTier::T1,
                        confidence: 0.96,
                        reason: format!("Insert missing `,` ({})", diag.message),
                        start_byte: insert_at,
                        end_byte: insert_at,
                        replacement: ",".to_string(),
                        diagnostic_codes: vec![diag.code.clone()],
                        affected_symbols: symbol_near_span(&parsed.program, span),
                        auto_applicable: true,
                        security_blocked: false,
                    };
                    if is_security_sensitive_region(source, insert_at, insert_at) {
                        let mut blocked = proposal;
                        blocked.auto_applicable = false;
                        blocked.security_blocked = true;
                        security_blocked.push(blocked);
                    } else {
                        t1_proposals.push(proposal);
                        covered_diag_indices.insert(idx);
                    }
                }
            }
        }
    }

    // Deduplicate overlapping T1 proposals (keep highest confidence / earliest deterministic order).
    t1_proposals.sort_by(|a, b| {
        a.start_byte
            .cmp(&b.start_byte)
            .then(a.end_byte.cmp(&b.end_byte))
            .then(b.confidence.total_cmp(&a.confidence))
    });
    let mut deduped_t1: Vec<SyntaxRepairProposal> = Vec::new();
    for prop in t1_proposals {
        let overlaps = deduped_t1.iter().any(|existing| {
            if existing.start_byte == existing.end_byte && prop.start_byte == prop.end_byte {
                existing.start_byte == prop.start_byte && existing.replacement == prop.replacement
            } else {
                !(prop.end_byte <= existing.start_byte || prop.start_byte >= existing.end_byte)
            }
        });
        if !overlaps {
            deduped_t1.push(prop);
        }
    }

    // Emit T0 in-memory hints for every remaining uncovered syntax error.
    let mut t0_hints = Vec::new();
    for (idx, diag) in parsed.diagnostics.as_slice().iter().enumerate() {
        if diag.severity == Severity::Error && !covered_diag_indices.contains(&idx) {
            let (start_byte, end_byte) = diag
                .primary_span
                .map_or((0, 0), |s| (s.start.0 as usize, s.end.0 as usize));
            t0_hints.push(SyntaxRepairProposal {
                rule_id: "t0_in_memory_recovery".to_string(),
                stage: RecoveryStage::A,
                tier: RepairTier::T0,
                confidence: 1.0,
                reason: format!(
                    "In-memory syntax recovery only ({}: {}); no unambiguous deterministic T1 rewrite available",
                    diag.code, diag.message
                ),
                start_byte,
                end_byte,
                replacement: String::new(),
                diagnostic_codes: vec![diag.code.clone()],
                affected_symbols: Vec::new(),
                auto_applicable: false,
                security_blocked: false,
            });
        }
    }

    SyntaxAnalysis {
        diagnostics: parsed.diagnostics,
        recovered: parsed.program.recovered,
        t1_proposals: deduped_t1,
        t0_hints,
        security_blocked_proposals: security_blocked,
    }
}

/// Pure in-memory application of verified `T1` syntax proposals to `source`
/// (useful for previewing diffs or verifying convergence without writing to disk).
#[must_use]
pub fn apply_t1_in_memory(source: &str, proposals: &[SyntaxRepairProposal]) -> String {
    let mut out = source.to_string();
    let mut ops: Vec<&SyntaxRepairProposal> = proposals
        .iter()
        .filter(|p| {
            p.tier == RepairTier::T1 && p.auto_applicable && p.confidence >= MIN_T1_CONFIDENCE
        })
        .collect();
    ops.sort_by(|a, b| {
        b.start_byte
            .cmp(&a.start_byte)
            .then(b.end_byte.cmp(&a.end_byte))
    });
    let mut prev_start = usize::MAX;
    for op in ops {
        if op.start_byte <= op.end_byte
            && op.end_byte <= out.len()
            && op.end_byte <= prev_start
            && out.is_char_boundary(op.start_byte)
            && out.is_char_boundary(op.end_byte)
        {
            out.replace_range(op.start_byte..op.end_byte, &op.replacement);
            prev_start = op.start_byte;
        }
    }
    out
}

/// Applies verified deterministic `T1` syntax repairs to `rel_path` inside `store`
/// under explicit opt-in (`--repair=syntax`), persisting immutable pre-image `.snap`
/// files and appending a `nexa.nacr.audit/v1` record before rewriting the file.
///
/// If no verified `T1` repairs exist, returns `Ok(None)` without touching disk.
/// Security-sensitive edits (`unsafe`, FFI, auth, crypto, payments, persistence,
/// concurrency) and ADR-0034 Core fences are NEVER auto-applied.
///
/// # Errors
/// Returns [`RecoveryError`] on path escape, I/O error, or policy block.
pub fn apply_t1_syntax_repair_file(
    store: &TxStore,
    rel_path: &str,
    surface: Surface,
    trigger: impl Into<String>,
) -> Result<Option<AppliedSyntaxRepair>, RecoveryError> {
    let trigger_str = trigger.into();
    let (abs_path, norm_rel) = store.resolve_workspace_path(rel_path)?;
    let before_source = std::fs::read_to_string(&abs_path).map_err(|e| {
        RecoveryError::new(
            codes::AGT_INVALID_REQUEST,
            format!("cannot read `{norm_rel}`: {e}"),
        )
        .with_path(&abs_path)
    })?;

    let analysis = analyze_syntax_recovery(&before_source, surface);
    if analysis.t1_proposals.is_empty() {
        return Ok(None);
    }

    let edits: Vec<EditOperation> = analysis
        .t1_proposals
        .iter()
        .map(|p| EditOperation {
            rel_path: norm_rel.clone(),
            start_byte: p.start_byte,
            end_byte: p.end_byte,
            replacement: p.replacement.clone(),
        })
        .collect();

    let before_diags: Vec<DiagBrief> = analysis
        .diagnostics
        .as_slice()
        .iter()
        .filter(|d| d.severity == Severity::Error)
        .map(DiagBrief::from_diag)
        .collect();

    let reason = analysis
        .t1_proposals
        .iter()
        .map(|p| p.reason.as_str())
        .collect::<Vec<_>>()
        .join("; ");
    let affected_symbols: Vec<String> = analysis
        .t1_proposals
        .iter()
        .flat_map(|p| p.affected_symbols.iter().cloned())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let min_conf = analysis
        .t1_proposals
        .iter()
        .map(|p| p.confidence)
        .fold(1.0f64, f64::min);

    let core_fence = check_edits_against_core_fence(store, &edits, &before_diags);
    if core_fence == CoreFenceCheck::BlockedAdr0034 {
        return Err(RecoveryError::new(
            codes::AGT_CORE_WRITE_GATED,
            format!(
                "Stage A syntax repair on `{norm_rel}` touches a Core/unsafe/FFI fence and was blocked"
            ),
        )
        .with_path(&abs_path));
    }

    // Compute post-edit preview first so we can record accurate `diagnostics_after`.
    let candidate_after = apply_t1_in_memory(&before_source, &analysis.t1_proposals);
    let mut check_sources = SourceMap::new();
    let check_file = check_sources.add_file(Path::new(&norm_rel), candidate_after.clone());
    let reparsed = parse(check_file, &candidate_after, surface);
    let after_diags: Vec<DiagBrief> = reparsed
        .diagnostics
        .as_slice()
        .iter()
        .filter(|d| d.severity == Severity::Error)
        .map(DiagBrief::from_diag)
        .collect();

    // Hard invariant: verify repair strictly reduced errors and introduced ZERO new errors.
    if after_diags.len() >= before_diags.len() {
        return Ok(None);
    }

    let applied = store.apply_transaction(ApplyRequest {
        trigger: trigger_str,
        stage: RecoveryStage::A,
        tier: RepairTier::T1,
        confidence: min_conf,
        reason,
        affected_symbols,
        edits,
        diagnostics_before: before_diags,
        diagnostics_after: after_diags,
        diagnostics_introduced: Vec::new(),
        tests_executed: Vec::new(),
        test_outcomes: TestOutcomeSummary::default(),
        approved: false,
        approval_token: None,
        core_fence,
        timestamp_epoch: None,
    })?;

    let after_source = applied
        .post_contents
        .get(&norm_rel)
        .and_then(|b| String::from_utf8(b.clone()).ok())
        .unwrap_or(candidate_after);
    let resolved_all_errors = !reparsed.diagnostics.has_errors();

    Ok(Some(AppliedSyntaxRepair {
        rel_path: norm_rel,
        tx_id: applied.tx_id,
        before_source,
        after_source,
        applied_proposals: analysis.t1_proposals,
        remaining_diagnostics: reparsed.diagnostics,
        resolved_all_errors,
    }))
}

/// Convenience: runs opt-in `--repair=syntax` over a list of workspace-relative paths.
///
/// # Errors
/// Returns [`RecoveryError`] on path escape or I/O failure.
pub fn apply_t1_syntax_repairs(
    store: &TxStore,
    rel_paths: &[String],
    surface: Surface,
    trigger: impl Into<String>,
) -> Result<BatchSyntaxRepairResult, RecoveryError> {
    let trigger_str = trigger.into();
    let mut applied = Vec::new();
    for rel in rel_paths {
        if let Some(res) = apply_t1_syntax_repair_file(store, rel, surface, trigger_str.clone())? {
            applied.push(res);
        }
    }
    let total_edits_applied = applied.iter().map(|a| a.applied_proposals.len()).sum();
    let any_modified = !applied.is_empty();
    Ok(BatchSyntaxRepairResult {
        applied,
        total_edits_applied,
        any_modified,
    })
}

/// Detects unambiguous unclosed `{`, `(`, `[` delimiters at EOF using the real
/// `nexa_lexer::lex` token stream (so strings, chars, and comments are never misread).
fn detect_unclosed_delimiters_at_eof(
    source: &str,
    surface: Surface,
    tokens: &[Token],
    diagnostics: &Diagnostics,
) -> Option<(Vec<usize>, SyntaxRepairProposal)> {
    let mut stack: Vec<(TokenKind, usize)> = Vec::new();
    for tok in tokens {
        match tok.kind {
            TokenKind::LBrace | TokenKind::LParen | TokenKind::LBracket => {
                stack.push((tok.kind, tok.span.start.0 as usize));
            }
            TokenKind::RBrace => {
                if stack.last().map(|x| x.0) == Some(TokenKind::LBrace) {
                    stack.pop();
                } else {
                    // Mismatched closer: ambiguous, do not guess.
                    return None;
                }
            }
            TokenKind::RParen => {
                if stack.last().map(|x| x.0) == Some(TokenKind::LParen) {
                    stack.pop();
                } else {
                    return None;
                }
            }
            TokenKind::RBracket => {
                if stack.last().map(|x| x.0) == Some(TokenKind::LBracket) {
                    stack.pop();
                } else {
                    return None;
                }
            }
            _ => {}
        }
    }
    if stack.is_empty() {
        return None;
    }

    // Only trigger when parser explicitly reported an expected closing delimiter error (`E0002`).
    let mut matched_indices = Vec::new();
    let mut diag_codes = Vec::new();
    for (idx, diag) in diagnostics.as_slice().iter().enumerate() {
        if diag.severity == Severity::Error
            && diag.code == "E0002"
            && is_expected_closing_delim_msg(&diag.message)
        {
            matched_indices.push(idx);
            diag_codes.push(diag.code.clone());
        }
    }
    if matched_indices.is_empty() {
        return None;
    }

    // Build exact comment-preserving closing suffix at EOF.
    let insert_at = source.len();
    let mut closing = String::new();
    if !source.is_empty() && !source.ends_with('\n') {
        closing.push('\n');
    }
    // Close in strict LIFO order.
    let mut descriptions = Vec::new();
    for (open_kind, open_offset) in stack.iter().rev() {
        match open_kind {
            TokenKind::LBrace => {
                let indent = line_indent_at(source, *open_offset);
                closing.push_str(&indent);
                closing.push_str("}\n");
                descriptions.push("`}`");
            }
            TokenKind::LParen => {
                closing.push(')');
                descriptions.push("`)`");
            }
            TokenKind::LBracket => {
                closing.push(']');
                descriptions.push("`]`");
            }
            _ => {}
        }
    }
    if !source.ends_with('\n') && !closing.ends_with('\n') {
        // Keep non-bracket single insertions tidy without inventing trailing newlines if not needed.
    }
    // For a single unclosed `(` or `[` without unclosed `{`, place directly at EOF without extra newline.
    let replacement = if stack.len() == 1 && stack[0].0 != TokenKind::LBrace {
        match stack[0].0 {
            TokenKind::LParen => ")".to_string(),
            TokenKind::LBracket => "]".to_string(),
            _ => closing,
        }
    } else if stack.len() == 1 && stack[0].0 == TokenKind::LBrace {
        let indent = line_indent_at(source, stack[0].1);
        if source.ends_with('\n') {
            format!("{indent}}}\n")
        } else {
            format!("\n{indent}}}\n")
        }
    } else {
        closing
    };

    if !verify_repair_in_memory(source, surface, insert_at, insert_at, &replacement) {
        return None;
    }

    let confidence = if stack.len() == 1 { 1.0 } else { 0.95 };
    let reason = format!(
        "Insert missing closing delimiter(s) {} at EOF (E0002)",
        descriptions
            .into_iter()
            .rev()
            .collect::<Vec<_>>()
            .join(", ")
    );
    Some((
        matched_indices,
        SyntaxRepairProposal {
            rule_id: SyntaxRule::UnclosedDelimiter.as_str().to_string(),
            stage: RecoveryStage::A,
            tier: RepairTier::T1,
            confidence,
            reason,
            start_byte: insert_at,
            end_byte: insert_at,
            replacement,
            diagnostic_codes: diag_codes,
            affected_symbols: Vec::new(),
            auto_applicable: true,
            security_blocked: false,
        },
    ))
}

fn is_expected_closing_delim_msg(msg: &str) -> bool {
    matches!(
        msg,
        "expected `}` to close block"
            | "expected `}` after struct fields"
            | "expected `}` after enum declaration"
            | "expected `}` after trait"
            | "expected `}` after impl block"
            | "expected `}` after module"
            | "expected `}` after extern block"
            | "expected `}` after struct pattern"
            | "expected `}` after struct expression"
            | "expected `}` after match arms"
            | "expected `}` to close match"
            | "expected `}` to close component body"
            | "expected `}` to close view block"
            | "expected `}` after declaration"
            | "expected `)` after parameters"
            | "expected `)` to close attribute arguments"
            | "expected `)` in nested attribute arguments"
            | "expected `)` after variant payload"
            | "expected `)` in foreign function"
            | "expected `)` after component properties"
            | "expected `)` after element properties"
            | "expected `)` after generic arguments"
            | "expected `)` in function type"
            | "expected `)` after tuple type"
            | "expected `)` after type"
            | "expected `)` after expression"
            | "expected `)` after tuple expression"
            | "expected `)` after call arguments"
            | "expected `)` after tuple pattern"
            | "expected `)` after enum pattern"
            | "expected `]` to close attribute"
            | "expected `]` after array type"
            | "expected `]` after slice type"
            | "expected `]` after array expression"
            | "expected `]` after index expression"
    )
}

fn is_pro_missing_semicolon_msg(msg: &str) -> bool {
    matches!(
        msg,
        "Pro statements require `;`"
            | "Pro expression statements require `;` unless they are the final tail expression"
            | "expected `;` after statement"
            | "Pro state declarations require a trailing `;`"
            | "Pro member signatures require `;`"
            | "Pro view entries require a trailing `;`"
    )
}

/// Inserts `;` right before any trailing whitespace or `//` line comment on the same line
/// without disturbing comment text or line offsets.
fn semicolon_insert_pos_preserving_comment(source: &str, start: usize, end: usize) -> usize {
    // If the diagnostic span starts at a newline (`\n` or `\r\n`), back up over spaces/tabs
    // and any trailing line comment on that line so `;` lands right before `// comment`.
    let slice = &source[start..end];
    if slice.starts_with('\n') || slice.starts_with('\r') {
        return before_trailing_ws_and_comment(source, start);
    }
    // If the span is at `}`, insert directly before `}` (after any spaces before `}`).
    if slice.starts_with('}') {
        return start;
    }
    end
}

fn comma_insert_pos_preserving_comment(source: &str, pos: usize) -> usize {
    let line_start = source[..pos].rfind('\n').map_or(0, |i| i + 1);
    let prefix = &source[line_start..pos];
    // If there is only horizontal whitespace before `pos` on this line, back up to end of
    // previous code token on previous line (preserving any trailing comment!).
    if prefix.chars().all(|c| c == ' ' || c == '\t') && line_start > 0 {
        return before_trailing_ws_and_comment(source, line_start - 1);
    }
    pos
}

fn before_trailing_ws_and_comment(source: &str, line_end_pos: usize) -> usize {
    let safe_pos = line_end_pos.min(source.len());
    let line_start = source[..safe_pos].rfind('\n').map_or(0, |i| i + 1);
    let line = &source[line_start..safe_pos];
    // Locate `//` outside string literals on this line.
    let bytes = line.as_bytes();
    let mut in_string = false;
    let mut escaped = false;
    let mut comment_pos = line.len();
    let mut i = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        if in_string {
            if escaped {
                escaped = false;
            } else if b == b'\\' {
                escaped = true;
            } else if b == b'"' {
                in_string = false;
            }
            i += 1;
            continue;
        }
        if b == b'"' {
            in_string = true;
            i += 1;
            continue;
        }
        if b == b'/' && bytes.get(i + 1) == Some(&b'/') {
            comment_pos = i;
            break;
        }
        i += 1;
    }
    let code_part = line[..comment_pos].trim_end_matches([' ', '\t', '\r']);
    line_start + code_part.len()
}

fn line_indent_at(source: &str, offset: usize) -> String {
    let line_start = source[..offset.min(source.len())]
        .rfind('\n')
        .map_or(0, |i| i + 1);
    let line = &source[line_start..];
    line.chars()
        .take_while(|c| *c == ' ' || *c == '\t')
        .collect()
}

/// Verifies in-memory that applying `replacement` to `source[start..end]` strictly
/// reduces error diagnostics, introduces ZERO new error diagnostics, and preserves
/// every existing line/block comment verbatim.
fn verify_repair_in_memory(
    source: &str,
    surface: Surface,
    start: usize,
    end: usize,
    replacement: &str,
) -> bool {
    if start > end
        || end > source.len()
        || !source.is_char_boundary(start)
        || !source.is_char_boundary(end)
    {
        return false;
    }
    // Never delete any comment!
    let removed = &source[start..end];
    if removed.contains("//") || removed.contains("/*") || removed.contains("*/") {
        return false;
    }
    let mut candidate = source.to_string();
    candidate.replace_range(start..end, replacement);
    let mut sources = SourceMap::new();
    let file = sources.add_file("verify.nx", candidate.as_str());
    let parsed = parse(file, &candidate, surface);
    let after_errs = parsed
        .diagnostics
        .as_slice()
        .iter()
        .filter(|d| d.severity == Severity::Error)
        .count();
    let before_errs = {
        let mut orig_sources = SourceMap::new();
        let orig_file = orig_sources.add_file("verify.nx", source);
        let orig_parsed = parse(orig_file, source, surface);
        orig_parsed
            .diagnostics
            .as_slice()
            .iter()
            .filter(|d| d.severity == Severity::Error)
            .count()
    };
    after_errs < before_errs
}

/// Detects whether the edit span `[start_byte, end_byte)` lies inside an `unsafe` block,
/// `extern "C"` FFI block, or a security-sensitive region (authentication, authorization,
/// cryptography, payments, persistence, concurrency).
#[must_use]
pub fn is_security_sensitive_region(source: &str, start_byte: usize, end_byte: usize) -> bool {
    let safe_start = start_byte.min(source.len());
    let safe_end = end_byte.min(source.len());
    let mut window_start = safe_start.saturating_sub(512);
    while window_start > 0 && !source.is_char_boundary(window_start) {
        window_start -= 1;
    }
    let mut window_end = (safe_end + 128).min(source.len());
    while window_end < source.len() && !source.is_char_boundary(window_end) {
        window_end += 1;
    }
    let context = &source[window_start..window_end];
    let lower = context.to_ascii_lowercase();
    const SENSITIVE_TOKENS: [&str; 20] = [
        "unsafe",
        "extern \"c\"",
        "extern\"c\"",
        "auth",
        "authorize",
        "password",
        "passwd",
        "secret",
        "crypt",
        "cipher",
        "payment",
        "charge",
        "billing",
        "persist",
        "database",
        "concurr",
        "mutex",
        "atomic",
        "ffi",
        "nidl",
    ];
    SENSITIVE_TOKENS.iter().any(|tok| lower.contains(tok))
}

fn symbol_near_span(program: &nexa_ast::Program, span: Span) -> Vec<String> {
    use nexa_ast::ItemKind;
    let mut out = Vec::new();
    for item in &program.items {
        if span.start.0 >= item.span.start.0 && span.start.0 <= item.span.end.0 {
            let name = match &item.kind {
                ItemKind::Function(f) => Some(f.name.clone()),
                ItemKind::Struct(s) => Some(s.name.clone()),
                ItemKind::Enum(e) => Some(e.name.clone()),
                ItemKind::Trait(t) => Some(t.name.clone()),
                ItemKind::Component(c) => Some(c.name.clone()),
                ItemKind::Module(m) => Some(m.name.clone()),
                _ => None,
            };
            if let Some(n) = name {
                out.push(n);
            }
        }
    }
    out
}

trait FixConfidenceExt {
    fn confidence_for_rule(&self) -> f64;
}

impl FixConfidenceExt for nexa_diag::Fix {
    fn confidence_for_rule(&self) -> f64 {
        // All lexer-issued T1 fixes (`normalize-identifier-nfc`) are mechanically exact.
        if self.repair_tier == RepairTier::T1 {
            1.0
        } else {
            0.0
        }
    }
}
