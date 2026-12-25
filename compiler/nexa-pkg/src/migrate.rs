//! Deterministic, byte-reversible, comment-preserving `T1` automated migration
//! (`nexa migrate`, `COMPATIBILITY_STRATEGY.md §6.6`, `ADR-0009`, `ADR-0034`, `ADR-0042`, `ADR-0043`).
//!
//! Eligibility contract (`COMPATIBILITY_STRATEGY.md §6.6.1`):
//! 1. Mechanically deterministic (`T1`, `confidence >= 0.95`).
//! 2. Byte-reversible via `.nexa/agent-tx/` pre-image snapshot + verified inverse patch (`nexa repair rollback`).
//! 3. Comment-preserving via `nexa-edit` `LosslessSourceIndex` + `verify_comment_conservation`.
//! 4. Semantically verified (re-parses via frozen `nexa-parser` with zero new errors);
//!    `T3` (`unsafe`, `extern`, FFI/ABI, crypto/auth/payments/persistence/concurrency) and
//!    `ADR-0034` Core fences are ALWAYS hard-blocked.
//! 5. Audited to `.nexa/agent-tx/audit.jsonl` (`nexa.nacr.audit/v1`).

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::fs;
use std::path::Path;

use nexa_ast::{
    Block, ElseBranch, Expr, ExprKind, Function, FunctionBody, Item, ItemKind, StmtKind, Surface,
};
use nexa_build::read_lockfile;
use nexa_edit::{
    Adr0034GateStatus, AppliedEdit, ApplyOptions, EditPlan, EditTier, FileChange, LineEnding,
    LosslessSourceIndex, SurfaceStyle, apply_byte_patches, apply_edit_plan_to_workspace,
    rollback_workspace_transaction, validate_identifier, verify_comment_conservation,
};
use nexa_source::{ByteOffset, FileId, SourceMap};

use crate::codes::{E0848, PkgError};
use crate::compat::{
    CompatCheckOptions, CompatCheckReportV1, I0801, W0801, check_project_compat, esc, opt_str_json,
};
use nexa_codegen::sha256::hex as sha256_hex;

/// Wire schema identifier for `nexa migrate` reports.
pub const MIGRATE_REPORT_SCHEMA_V1: &str = "nexa.migrate.report/v1";

/// Execution mode for `nexa migrate`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MigrateMode {
    /// Read-only compatibility & migration check (`nexa migrate --check`).
    Check,
    /// Read-only preview of reversible `T1` plan & unified diff (`nexa migrate --dry-run`).
    DryRun,
    /// Apply eligible deterministic reversible `T1` migrations atomically via `.nexa/agent-tx/`.
    Apply,
}

/// Options controlling `nexa migrate`.
#[derive(Clone, Debug)]
pub struct MigrateOptions {
    /// Execution mode (`--check`, `--dry-run`, or `--apply`).
    pub mode: MigrateMode,
    /// Explicit approval flag (`--approve`, required if any edit exceeds pure T1).
    pub approved: bool,
    /// Optional target edition (`--to-edition <ed>`).
    pub to_edition: Option<String>,
    /// Optional target triple.
    pub target_triple: Option<String>,
}

impl Default for MigrateOptions {
    fn default() -> Self {
        Self {
            mode: MigrateMode::Check,
            approved: false,
            to_edition: None,
            target_triple: None,
        }
    }
}

/// One proposed deterministic `T1` migration step.
#[derive(Clone, Debug, PartialEq)]
pub struct MigrationAction {
    /// Rule identifier (e.g. `t1-deprecated-rename`, `t1-lockfile-v1-to-v2`).
    pub rule: String,
    /// Workspace-relative file path.
    pub path: String,
    /// Source description.
    pub from_desc: String,
    /// Replacement description.
    pub to_desc: String,
    /// Confidence (`0.95..=1.00` for T1).
    pub confidence: f32,
    /// Exact 1-based line of edit.
    pub line: u32,
}

/// One migration candidate refused by `T2` review gate or `T3` / `ADR-0034` hard block (`§6.6.2`).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BlockedMigration {
    /// Diagnostic code (`W0801` for advisory `T2`, `E0848` for hard-blocked `T3`/ABI/Core fence).
    pub code: &'static str,
    /// Gate tier (`T2-review-required | T3-blocked | adr0034-core-fence`).
    pub gate: String,
    /// Workspace-relative file path.
    pub path: String,
    /// 1-based source line.
    pub line: u32,
    /// Explanation.
    pub reason: String,
}

/// Complete deterministic report returned by `nexa migrate` (`nexa.migrate.report/v1`).
#[derive(Clone, Debug)]
pub struct MigrateReportV1 {
    /// Schema (`nexa.migrate.report/v1`).
    pub schema: String,
    /// Mode executed (`check | dry_run | apply`).
    pub mode: String,
    /// Root package name.
    pub root_package: String,
    /// Whether breaking incompatibilities prevent migration.
    pub has_breaking_incompatibilities: bool,
    /// Compatible check report backing this migration run.
    pub compat_report: CompatCheckReportV1,
    /// Eligible deterministic byte-reversible `T1` actions discovered.
    pub eligible_actions: Vec<MigrationAction>,
    /// Blocked or manual-review items (`T2` advisory, `T3` / ABI / `ADR-0034` hard-blocked).
    pub blocked_items: Vec<BlockedMigration>,
    /// Unified diff preview of all eligible `T1` edits (deterministic).
    pub unified_diff: String,
    /// Whether `--apply` modified disk.
    pub applied: bool,
    /// Transaction ID in `.nexa/agent-tx/` (when `--apply` committed changes).
    pub tx_id: Option<String>,
    /// Whether 100% comment conservation was verified across every modified file.
    pub comments_preserved: bool,
}

impl MigrateReportV1 {
    /// Serializes to deterministic `nexa.migrate.report/v1` JSON.
    #[must_use]
    pub fn to_json(&self) -> String {
        let mut out = String::from("{");
        let _ = write!(out, "\"applied\":{},\"blocked\":[", self.applied);
        for (i, b) in self.blocked_items.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            let _ = write!(
                out,
                "{{\"code\":\"{}\",\"gate\":\"{}\",\"line\":{},\"path\":\"{}\",\"reason\":\"{}\"}}",
                b.code,
                esc(&b.gate),
                b.line,
                esc(&b.path),
                esc(&b.reason),
            );
        }
        let _ = write!(
            out,
            "],\"comments_preserved\":{},\"eligible_actions\":[",
            self.comments_preserved
        );
        for (i, a) in self.eligible_actions.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            let _ = write!(
                out,
                "{{\"confidence\":{:.2},\"from\":\"{}\",\"line\":{},\"path\":\"{}\",\"rule\":\"{}\",\"to\":\"{}\"}}",
                a.confidence,
                esc(&a.from_desc),
                a.line,
                esc(&a.path),
                esc(&a.rule),
                esc(&a.to_desc),
            );
        }
        let _ = write!(
            out,
            "],\"has_breaking_incompatibilities\":{},\"mode\":\"{}\",\"root_package\":\"{}\",\"schema\":\"{}\",\"tx_id\":{},\"unified_diff\":\"{}\"}}",
            self.has_breaking_incompatibilities,
            esc(&self.mode),
            esc(&self.root_package),
            esc(&self.schema),
            opt_str_json(self.tx_id.as_deref()),
            esc(&self.unified_diff),
        );
        out
    }

    /// Renders a deterministic human-readable migration report.
    #[must_use]
    pub fn format_text(&self) -> String {
        let mut out = format!(
            "migrate ({}) for `{}`: breaking={}, eligible_t1={}, blocked={}, applied={}\n",
            self.mode,
            self.root_package,
            self.has_breaking_incompatibilities,
            self.eligible_actions.len(),
            self.blocked_items.len(),
            self.applied,
        );
        if let Some(tx) = &self.tx_id {
            let _ = writeln!(
                out,
                "  tx_id: {tx} (rollback with `nexa repair rollback {tx}`)"
            );
        }
        for a in &self.eligible_actions {
            let _ = writeln!(
                out,
                "  [T1 {:.2}] {}:{} {}: {} -> {}",
                a.confidence, a.path, a.line, a.rule, a.from_desc, a.to_desc
            );
        }
        for b in &self.blocked_items {
            let _ = writeln!(
                out,
                "  [BLOCKED {} {}] {}:{}: {}",
                b.code, b.gate, b.path, b.line, b.reason
            );
        }
        if !self.unified_diff.is_empty() && self.mode != "check" {
            let _ = writeln!(out, "\n{}", self.unified_diff);
        }
        out
    }
}

/// Executes `nexa migrate --check | --dry-run | --apply [--approve]`
/// (`COMPATIBILITY_STRATEGY.md §6.6`).
///
/// # Errors
/// Returns [`PkgError`] on manifest read failure, workspace path escape, or `nexa-edit` apply failure (`E0848`).
#[allow(clippy::too_many_lines)]
pub fn run_migrate(
    project_dir: &Path,
    options: &MigrateOptions,
) -> Result<MigrateReportV1, PkgError> {
    let compat_opts = CompatCheckOptions {
        target_edition: options.to_edition.clone(),
        target_compiler_version: None,
        target_triple: options.target_triple.clone(),
        adapters_dir: None,
        registry_overrides: BTreeMap::new(),
    };
    let compat_report = check_project_compat(project_dir, &compat_opts)?;
    let has_breaking = !compat_report.is_compatible();

    let manifest_path = project_dir.join("nexa.toml");
    let manifest_src = fs::read_to_string(&manifest_path).map_err(|e| {
        PkgError::new(
            E0848,
            format!("cannot read `{}`: {e}", manifest_path.display()),
        )
    })?;
    let manifest = nexa_build::parse_manifest(&manifest_path, &manifest_src)?;

    let nx_files = crate::compat::discover_project_nx_files(project_dir, &manifest);
    let mut parsed_files: Vec<(String, String, nexa_ast::Program)> = Vec::new();
    for (rel, abs) in &nx_files {
        let Ok(src) = fs::read_to_string(abs) else {
            continue;
        };
        let mut sm = SourceMap::new();
        let fid = sm.add_file(abs.clone(), src.clone());
        let parsed = nexa_parser::parse(fid, &src, Surface::Mixed);
        parsed_files.push((rel.clone(), src, parsed.program));
    }

    let decl_counts = crate::compat::count_symbol_names(&parsed_files);
    let deprecated_decls = &compat_report.compat_manifest.deprecated_apis;
    let deprecated_names: BTreeSet<String> =
        deprecated_decls.iter().map(|d| d.name.clone()).collect();

    let mut eligible_actions: Vec<MigrationAction> = Vec::new();
    let mut blocked_items: Vec<BlockedMigration> = Vec::new();
    let mut per_file_edits: BTreeMap<
        String,
        (String, Vec<AppliedEdit>, Vec<String>, SurfaceStyle),
    > = BTreeMap::new();

    // 1. Inspect deprecated declarations & call sites for eligible T1 renames vs blocked T2/T3.
    for decl in deprecated_decls {
        let (decl_src, decl_prog) = parsed_files
            .iter()
            .find(|(rel, _, _)| rel == &decl.file)
            .map(|(_, s, p)| (s.as_str(), p))
            .ok_or_else(|| PkgError::new(E0848, format!("cannot locate `{}`", decl.file)))?;

        // Determine if declaration itself is inside an ADR-0034 Core ownership fence or T3 fence.
        if is_adr0034_core_fence_item(decl_prog, &decl.name, decl_src) {
            blocked_items.push(BlockedMigration {
                code: E0848,
                gate: "adr0034-core-fence".to_string(),
                path: decl.file.clone(),
                line: decl.line,
                reason: format!(
                    "deprecated `{}` touches retained ADR-0034 Core ownership fence (`State` / `E0920` / `E0601` / `E0603`; hard-blocked)",
                    decl.name
                ),
            });
            continue;
        }
        let is_t3_decl = is_t3_sensitive_item(decl_prog, &decl.name, decl_src);
        if is_t3_decl {
            blocked_items.push(BlockedMigration {
                code: E0848,
                gate: "T3-blocked".to_string(),
                path: decl.file.clone(),
                line: decl.line,
                reason: format!(
                    "deprecated `{}` touches C ABI / FFI / `unsafe` / security-sensitive surface (T3 hard-blocked, ADR-0009/ADR-0034)",
                    decl.name
                ),
            });
            continue;
        }

        // Verify unambiguous replacement exists and is not itself deprecated.
        let Some(repl) = decl.replacement.as_deref() else {
            // T2 heuristic migration without deterministic replacement -> advisory ONLY (`W0801`).
            for (rel, src, prog) in &parsed_files {
                let mut spans = Vec::new();
                collect_identifier_spans(&prog.items, &decl.name, src, &mut spans);
                for (_start, _end, line, inside_t3) in spans {
                    if rel == &decl.file && line == decl.line {
                        continue;
                    }
                    if inside_t3 {
                        blocked_items.push(BlockedMigration {
                            code: E0848,
                            gate: "T3-blocked".to_string(),
                            path: rel.clone(),
                            line,
                            reason: format!(
                                "call to deprecated `{}` inside `unsafe` / FFI / security-sensitive code is T3 hard-blocked",
                                decl.name
                            ),
                        });
                        continue;
                    }
                    blocked_items.push(BlockedMigration {
                        code: W0801,
                        gate: "T2-review-required".to_string(),
                        path: rel.clone(),
                        line,
                        reason: format!(
                            "deprecated `{}` has no unambiguous `replacement`; manual review required",
                            decl.name
                        ),
                    });
                }
            }
            continue;
        };

        let valid_repl = validate_identifier(repl).is_ok()
            && repl != decl.name
            && !deprecated_names.contains(repl)
            && decl_counts.get(repl).copied().unwrap_or(0) == 1;
        if !valid_repl {
            blocked_items.push(BlockedMigration {
                code: W0801,
                gate: "T2-review-required".to_string(),
                path: decl.file.clone(),
                line: decl.line,
                reason: format!(
                    "deprecated `{}` replacement `{repl}` is ambiguous, invalid, or itself deprecated",
                    decl.name
                ),
            });
            continue;
        }

        // Scan every workspace `.nx` file for call/reference sites of `decl.name`.
        for (rel, src, prog) in &parsed_files {
            let surface_style = infer_surface_style(&prog.items);
            let mut spans = Vec::new();
            collect_identifier_spans(&prog.items, &decl.name, src, &mut spans);
            for (start_byte, end_byte, line, inside_t3) in spans {
                if rel == &decl.file && line == decl.line {
                    continue;
                }
                if inside_t3 {
                    blocked_items.push(BlockedMigration {
                        code: E0848,
                        gate: "T3-blocked".to_string(),
                        path: rel.clone(),
                        line,
                        reason: format!(
                            "call to deprecated `{}` inside `unsafe` / FFI / security-sensitive code is T3 hard-blocked",
                            decl.name
                        ),
                    });
                    continue;
                }
                let entry = per_file_edits
                    .entry(rel.clone())
                    .or_insert_with(|| (src.clone(), Vec::new(), Vec::new(), surface_style));
                entry.1.push(AppliedEdit {
                    start_byte,
                    end_byte,
                    expected_old_text: decl.name.clone(),
                    new_text: repl.to_string(),
                    reason: format!(
                        "deterministic T1 rename of deprecated `{}` -> `{repl}`",
                        decl.name
                    ),
                });
                entry.2.push(decl.name.clone());
                eligible_actions.push(MigrationAction {
                    rule: "t1-deprecated-rename".to_string(),
                    path: rel.clone(),
                    from_desc: decl.name.clone(),
                    to_desc: repl.to_string(),
                    confidence: 0.99,
                    line,
                });
            }
        }
    }

    // 2. Check deterministic non-breaking `nexa.lock` v1 -> v2 upgrade (`§6.6.1 #1`).
    let lock_path = project_dir.join("nexa.lock");
    let mut lockfile_v1_upgrade_plan: Option<(String, String, String)> = None;
    if lock_path.is_file()
        && let Ok(lf) = read_lockfile(&lock_path)
        && lf.version == 1
    {
        let old_lock_src = fs::read_to_string(&lock_path)
            .map_err(|e| PkgError::new(E0848, format!("cannot read `nexa.lock`: {e}")))?;
        let mut upgraded = lf;
        upgraded.version = nexa_build::LOCKFILE_VERSION_V2;
        let new_lock_src = upgraded.to_toml();
        if new_lock_src != old_lock_src {
            let pre_sha = sha256_hex(old_lock_src.as_bytes());
            let post_sha = sha256_hex(new_lock_src.as_bytes());
            eligible_actions.push(MigrationAction {
                rule: "t1-lockfile-v1-to-v2".to_string(),
                path: "nexa.lock".to_string(),
                from_desc: "nexa.lock version = 1".to_string(),
                to_desc: "nexa.lock version = 2 (non-breaking upgrade)".to_string(),
                confidence: 1.00,
                line: 1,
            });
            lockfile_v1_upgrade_plan =
                Some((old_lock_src, new_lock_src, format!("{pre_sha}:{post_sha}")));
        }
    }

    // Deduplicate & sort actions and blocked items deterministically.
    eligible_actions.sort_by(|a, b| (&a.path, a.line, &a.rule).cmp(&(&b.path, b.line, &b.rule)));
    blocked_items.sort_by(|a, b| (&a.path, a.line, a.code).cmp(&(&b.path, b.line, b.code)));

    // 3. Build localized, comment-preserving, byte-reversible `EditPlan` across all eligible `.nx` edits.
    let mut file_changes: Vec<FileChange> = Vec::new();
    let mut unified_diff = String::new();
    let all_comments_preserved = true;

    for (idx, (rel_path, (orig_src, mut edits, affected_syms, surf_style))) in
        per_file_edits.into_iter().enumerate()
    {
        edits.sort_by_key(|e| (e.start_byte, e.end_byte));
        // Ensure non-overlapping edits deterministically.
        let mut deduped: Vec<AppliedEdit> = Vec::new();
        for e in edits {
            if let Some(last) = deduped.last()
                && e.start_byte < last.end_byte
            {
                continue;
            }
            deduped.push(e);
        }
        let eol = LineEnding::detect(&orig_src);
        let byte_patches: Vec<nexa_edit::BytePatch> = deduped
            .iter()
            .map(|e| nexa_edit::BytePatch {
                start_byte: e.start_byte,
                end_byte: e.end_byte,
                expected_old_text: e.expected_old_text.clone(),
                new_text: e.new_text.clone(),
                reason: e.reason.clone(),
            })
            .collect();
        let patched = apply_byte_patches(&orig_src, &byte_patches, eol).map_err(|e| {
            PkgError::new(
                E0848,
                format!("failed to build T1 patch for `{rel_path}`: {}", e.message),
            )
        })?;

        // Verify 100% comment conservation (`COMPATIBILITY_STRATEGY.md §6.6.1 #3`).
        let fid = FileId(idx as u32);
        let before_idx = LosslessSourceIndex::build(fid, &orig_src, Some(surf_style));
        let comment_rep = verify_comment_conservation(&before_idx, &patched.new_source, fid, &[]);
        if !comment_rep.preserved {
            return Err(PkgError::new(
                E0848,
                format!(
                    "migration refused on `{rel_path}`: comment conservation failed ({:?})",
                    comment_rep.missing_comments
                ),
            ));
        }

        // Verify exact byte-level inverse restores 100% original bytes (`§6.6.1 #2`).
        let inv_edits: Vec<nexa_edit::BytePatch> = patched
            .applied_edits
            .iter()
            .map(|e| nexa_edit::BytePatch {
                start_byte: e.start_byte,
                end_byte: e.start_byte + e.new_text.len(),
                expected_old_text: e.new_text.clone(),
                new_text: e.expected_old_text.clone(),
                reason: format!("inverse of {}", e.reason),
            })
            .collect();
        let inv_applied =
            apply_byte_patches(&patched.new_source, &inv_edits, eol).map_err(|e| {
                PkgError::new(E0848, format!("inverse verification failed: {}", e.message))
            })?;
        if inv_applied.new_source != orig_src {
            return Err(PkgError::new(
                E0848,
                format!(
                    "migration refused on `{rel_path}`: byte-exact inverse verification failed"
                ),
            ));
        }

        // Re-parse patched source via frozen `nexa-parser` (`§6.6.1 #4`).
        let mut sm_after = SourceMap::new();
        let fid_after = sm_after.add_file(project_dir.join(&rel_path), patched.new_source.clone());
        let parsed_after = nexa_parser::parse(fid_after, &patched.new_source, Surface::Mixed);
        if parsed_after.program.recovered {
            return Err(PkgError::new(
                E0848,
                format!("migration refused on `{rel_path}`: re-parsing migrated source failed"),
            ));
        }

        let mut syms = affected_syms;
        syms.sort();
        syms.dedup();
        let before_count = before_idx.comments.len();
        let after_idx = LosslessSourceIndex::build(fid, &patched.new_source, Some(surf_style));
        let after_count = after_idx.comments.len();

        let file_diff = render_simple_diff(&rel_path, &orig_src, &patched.new_source);
        unified_diff.push_str(&file_diff);

        file_changes.push(FileChange {
            path: rel_path,
            preimage_sha256: patched.preimage_sha256,
            postimage_sha256: patched.postimage_sha256,
            comment_count_before: before_count,
            comment_count_after: after_count,
            comments_preserved: true,
            edits: patched.applied_edits,
        });
    }

    if let Some((old_lock, new_lock, _)) = lockfile_v1_upgrade_plan {
        let pre_sha = sha256_hex(old_lock.as_bytes());
        let post_sha = sha256_hex(new_lock.as_bytes());
        unified_diff.push_str(&render_simple_diff("nexa.lock", &old_lock, &new_lock));
        file_changes.push(FileChange {
            path: "nexa.lock".to_string(),
            preimage_sha256: pre_sha,
            postimage_sha256: post_sha,
            comment_count_before: 0,
            comment_count_after: 0,
            comments_preserved: true,
            edits: vec![AppliedEdit {
                start_byte: 0,
                end_byte: old_lock.len(),
                expected_old_text: old_lock,
                new_text: new_lock,
                reason: "non-breaking deterministic T1 nexa.lock v1 -> v2 upgrade".to_string(),
            }],
        });
    }

    // 4. Apply or dry-run preview (`COMPATIBILITY_STRATEGY.md §6.6.3`).
    let mut applied = false;
    let mut tx_id: Option<String> = None;

    if !has_breaking && !file_changes.is_empty() {
        let plan_id = EditPlan::derive_plan_id("migrate_t1", &file_changes);
        let mut affected_symbols: Vec<String> = Vec::new();
        for act in &eligible_actions {
            affected_symbols.push(format!("{}::{}", act.path, act.from_desc));
        }
        affected_symbols.sort();
        affected_symbols.dedup();

        let plan = EditPlan {
            schema: nexa_edit::SEMANTIC_EDIT_PLAN_SCHEMA_V1.to_string(),
            plan_id,
            operation: "apply_structured_patch".to_string(),
            highest_tier: EditTier::T1,
            auto_applicable: true,
            approval_required: false,
            adr0034_gate_status: Adr0034GateStatus::Allowed,
            affected_symbols,
            file_changes,
            unified_diff: unified_diff.clone(),
            inverse_patch_available: true,
            diagnostics_before: Vec::new(),
            diagnostics_after: Vec::new(),
            diagnostics_introduced: Vec::new(),
            core_gate_flags: Vec::new(),
            surface: SurfaceStyle::Mixed,
            reason:
                "deterministic reversible T1 automated migration (COMPATIBILITY_STRATEGY.md §6.6)"
                    .to_string(),
            draft_preview_only: options.mode != MigrateMode::Apply,
        };

        if options.mode == MigrateMode::Apply {
            let apply_opts = ApplyOptions {
                trigger: "cli:migrate".to_string(),
                approved: options.approved,
                approval_token: None,
                source_overrides: BTreeMap::new(),
            };
            let apply_res =
                apply_edit_plan_to_workspace(project_dir, &plan, &apply_opts).map_err(|e| {
                    PkgError::new(
                        E0848,
                        format!("failed to apply migration plan: {}", e.message),
                    )
                })?;
            applied = true;
            tx_id = Some(apply_res.tx_id);
        }
    }

    let mode_str = match options.mode {
        MigrateMode::Check => "check",
        MigrateMode::DryRun => "dry_run",
        MigrateMode::Apply => "apply",
    };

    Ok(MigrateReportV1 {
        schema: MIGRATE_REPORT_SCHEMA_V1.to_string(),
        mode: mode_str.to_string(),
        root_package: compat_report.root_package.clone(),
        has_breaking_incompatibilities: has_breaking,
        compat_report,
        eligible_actions,
        blocked_items,
        unified_diff,
        applied,
        tx_id,
        comments_preserved: all_comments_preserved,
    })
}

/// Convenience helper to verify rollback of a migration transaction via `nexa-edit`.
///
/// # Errors
/// Returns [`PkgError`] with `E0848` if pre-image SHA-256 verification fails (`AGT_PREIMAGE_MISMATCH`).
pub fn rollback_migration_tx(project_dir: &Path, tx_id: &str) -> Result<(), PkgError> {
    rollback_workspace_transaction(project_dir, tx_id, "cli:migrate-rollback")
        .map(|_| ())
        .map_err(|e| PkgError::new(E0848, format!("migration rollback failed: {}", e.message)))
}

fn infer_surface_style(items: &[Item]) -> SurfaceStyle {
    let mut pro = 0usize;
    let mut compact = 0usize;
    for item in items {
        if let ItemKind::Function(f) = &item.kind {
            if matches!(f.body, Some(FunctionBody::Expression(_))) {
                compact += 1;
            } else if f.return_type.is_some() {
                pro += 1;
            } else {
                compact += 1;
            }
        }
    }
    match (pro > 0, compact > 0) {
        (true, true) => SurfaceStyle::Mixed,
        (true, false) => SurfaceStyle::Pro,
        (false, true) => SurfaceStyle::Compact,
        (false, false) => SurfaceStyle::Mixed,
    }
}

fn is_adr0034_core_fence_item(prog: &nexa_ast::Program, target_name: &str, src: &str) -> bool {
    let lower = target_name.to_ascii_lowercase();
    if lower.contains("state_owner") || lower.contains("non_copy_state") {
        return true;
    }
    for item in &prog.items {
        let (is_comp, item_name) = match &item.kind {
            ItemKind::Function(f) => (false, Some(f.name.as_str())),
            ItemKind::Component(c) => (true, Some(c.name.as_str())),
            ItemKind::Struct(s) => (false, Some(s.name.as_str())),
            _ => (false, None),
        };
        if item_name == Some(target_name) {
            if is_comp {
                return true;
            }
            let start = (item.span.start.0 as usize).min(src.len());
            let end = (item.span.end.0 as usize).min(src.len());
            let span_text = &src[start..end];
            if span_text.contains("State<") || span_text.contains("@component") {
                return true;
            }
        }
    }
    false
}

fn is_t3_sensitive_item(prog: &nexa_ast::Program, target_name: &str, src: &str) -> bool {
    let lower_name = target_name.to_ascii_lowercase();
    if is_security_sensitive_name(&lower_name) {
        return true;
    }
    for item in &prog.items {
        let has_unsafe_abi_attr = item.attributes.iter().any(|a| {
            let p = a.path.segments.join("::");
            p == "repr" || p == "link" || p == "export" || p == "no_mangle"
        });
        let item_name = match &item.kind {
            ItemKind::Function(f) => Some(f.name.as_str()),
            ItemKind::Struct(s) => Some(s.name.as_str()),
            ItemKind::Enum(e) => Some(e.name.as_str()),
            ItemKind::Const(c) => Some(c.name.as_str()),
            _ => None,
        };
        if item_name == Some(target_name) {
            if has_unsafe_abi_attr || matches!(item.kind, ItemKind::Extern(_)) {
                return true;
            }
            let span_text = &src[item.span.start.0 as usize..item.span.end.0 as usize];
            if span_text.contains("unsafe") || span_text.contains("extern") {
                return true;
            }
        }
    }
    false
}

fn is_security_sensitive_name(lower: &str) -> bool {
    const SENSITIVE: &[&str] = &[
        "auth",
        "authorize",
        "crypto",
        "cipher",
        "sign_",
        "verify_sig",
        "payment",
        "checkout",
        "persist",
        "sql",
        "mutex",
        "lock",
        "unsafe",
        "ffi",
        "abi",
        "extern",
        "secret",
        "token",
    ];
    SENSITIVE.iter().any(|k| lower.contains(k))
}

fn line_of(src: &str, offset: ByteOffset) -> u32 {
    let end = (offset.0 as usize).min(src.len());
    1 + src.as_bytes()[..end]
        .iter()
        .filter(|&&b| b == b'\n')
        .count() as u32
}

/// Collects exact UTF-8 byte spans of every call/reference to `target` inside executable code
/// (skipping declarations, comments, and string literals; flagging `inside_t3` for `unsafe`/sensitive functions).
fn collect_identifier_spans(
    items: &[Item],
    target: &str,
    src: &str,
    out: &mut Vec<(usize, usize, u32, bool)>,
) {
    for item in items {
        let has_abi_attr = item.attributes.iter().any(|a| {
            let p = a.path.segments.join("::");
            p == "repr" || p == "link" || p == "export"
        });
        match &item.kind {
            ItemKind::Function(f) => {
                let fn_t3 =
                    has_abi_attr || is_security_sensitive_name(&f.name.to_ascii_lowercase());
                collect_in_function(f, target, src, fn_t3, out);
            }
            ItemKind::Module(m) => {
                if let Some(body) = &m.body {
                    collect_identifier_spans(body, target, src, out);
                }
            }
            ItemKind::Impl(imp) => {
                for m in &imp.items {
                    if let nexa_ast::ImplItem::Function(f) = m {
                        let fn_t3 = has_abi_attr
                            || is_security_sensitive_name(&f.name.to_ascii_lowercase());
                        collect_in_function(f, target, src, fn_t3, out);
                    }
                }
            }
            _ => {}
        }
    }
}

fn collect_in_function(
    f: &Function,
    target: &str,
    src: &str,
    in_t3: bool,
    out: &mut Vec<(usize, usize, u32, bool)>,
) {
    if let Some(body) = &f.body {
        match body {
            FunctionBody::Block(b) => collect_in_block(b, target, src, in_t3, out),
            FunctionBody::Expression(e) => collect_in_expr(e, target, src, in_t3, out),
        }
    }
}

fn collect_in_block(
    b: &Block,
    target: &str,
    src: &str,
    in_t3: bool,
    out: &mut Vec<(usize, usize, u32, bool)>,
) {
    for s in &b.statements {
        match &s.kind {
            StmtKind::Let { initializer, .. } => {
                collect_in_expr(initializer, target, src, in_t3, out)
            }
            StmtKind::Defer(e) | StmtKind::Expr { expr: e, .. } => {
                collect_in_expr(e, target, src, in_t3, out);
            }
            StmtKind::Const(c) => {
                if let Some(v) = &c.value {
                    collect_in_expr(v, target, src, in_t3, out);
                }
            }
            StmtKind::Error => {}
        }
    }
    if let Some(t) = &b.tail {
        collect_in_expr(t, target, src, in_t3, out);
    }
}

fn collect_in_expr(
    e: &Expr,
    target: &str,
    src: &str,
    in_t3: bool,
    out: &mut Vec<(usize, usize, u32, bool)>,
) {
    match &e.kind {
        ExprKind::Path(p) => {
            if p.segments.last().map(String::as_str) == Some(target) {
                let start = e.span.start.0 as usize;
                let end = e.span.end.0 as usize;
                let span_text = src.get(start..end).unwrap_or("");
                if let Some(pos) = span_text.rfind(target) {
                    let s = start + pos;
                    let e_byte = s + target.len();
                    if is_whole_ident(src, s, e_byte, target) {
                        out.push((s, e_byte, line_of(src, ByteOffset(s as u32)), in_t3));
                    }
                }
            }
        }
        ExprKind::Call { callee, args } => {
            collect_in_expr(callee, target, src, in_t3, out);
            for a in args {
                collect_in_expr(a, target, src, in_t3, out);
            }
        }
        ExprKind::Unsafe(b) => collect_in_block(b, target, src, true, out),
        ExprKind::Block(b) | ExprKind::Async { block: b, .. } | ExprKind::Loop { body: b } => {
            collect_in_block(b, target, src, in_t3, out);
        }
        ExprKind::If {
            condition,
            then_branch,
            else_branch,
        } => {
            collect_in_expr(condition, target, src, in_t3, out);
            collect_in_block(then_branch, target, src, in_t3, out);
            if let Some(eb) = else_branch {
                match eb {
                    ElseBranch::Block(b) => collect_in_block(b, target, src, in_t3, out),
                    ElseBranch::If(e2) => collect_in_expr(e2, target, src, in_t3, out),
                }
            }
        }
        ExprKind::While { condition, body } => {
            collect_in_expr(condition, target, src, in_t3, out);
            collect_in_block(body, target, src, in_t3, out);
        }
        ExprKind::For { iterator, body, .. } => {
            collect_in_expr(iterator, target, src, in_t3, out);
            collect_in_block(body, target, src, in_t3, out);
        }
        ExprKind::Tuple(es) | ExprKind::Array(es) => {
            for x in es {
                collect_in_expr(x, target, src, in_t3, out);
            }
        }
        ExprKind::Struct { path, fields } => {
            if path.segments.last().map(String::as_str) == Some(target) {
                let start = e.span.start.0 as usize;
                let end = e.span.end.0 as usize;
                let span_text = src.get(start..end).unwrap_or("");
                if let Some(pos) = span_text.find(target) {
                    let s = start + pos;
                    let e_byte = s + target.len();
                    if is_whole_ident(src, s, e_byte, target) {
                        out.push((s, e_byte, line_of(src, ByteOffset(s as u32)), in_t3));
                    }
                }
            }
            for f in fields {
                collect_in_expr(&f.value, target, src, in_t3, out);
            }
        }
        ExprKind::Index { target: t, index } => {
            collect_in_expr(t, target, src, in_t3, out);
            collect_in_expr(index, target, src, in_t3, out);
        }
        ExprKind::Field { target: t, .. }
        | ExprKind::Await(t)
        | ExprKind::Try(t)
        | ExprKind::Unary { expr: t, .. }
        | ExprKind::Cast { expr: t, .. } => collect_in_expr(t, target, src, in_t3, out),
        ExprKind::Binary { left, right, .. }
        | ExprKind::Assign {
            target: left,
            value: right,
            ..
        } => {
            collect_in_expr(left, target, src, in_t3, out);
            collect_in_expr(right, target, src, in_t3, out);
        }
        ExprKind::Range { start, end, .. } => {
            collect_in_expr(start, target, src, in_t3, out);
            collect_in_expr(end, target, src, in_t3, out);
        }
        ExprKind::Match {
            scrutinee, arms, ..
        } => {
            collect_in_expr(scrutinee, target, src, in_t3, out);
            for arm in arms {
                if let Some(g) = &arm.guard {
                    collect_in_expr(g, target, src, in_t3, out);
                }
                collect_in_expr(&arm.body, target, src, in_t3, out);
            }
        }
        ExprKind::Return(opt) | ExprKind::Break(opt) => {
            if let Some(x) = opt {
                collect_in_expr(x, target, src, in_t3, out);
            }
        }
        ExprKind::Closure { body, .. } => match body {
            nexa_ast::ClosureBody::Expression(x) => collect_in_expr(x, target, src, in_t3, out),
            nexa_ast::ClosureBody::Block(b) => collect_in_block(b, target, src, in_t3, out),
        },
        ExprKind::Literal(_) | ExprKind::Continue | ExprKind::Error => {}
    }
}

fn is_whole_ident(src: &str, start: usize, end: usize, target: &str) -> bool {
    if src.get(start..end) != Some(target) {
        return false;
    }
    let bytes = src.as_bytes();
    let left_ok = start == 0 || !is_ident_byte(bytes[start - 1]);
    let right_ok = end >= bytes.len() || !is_ident_byte(bytes[end]);
    left_ok && right_ok
}

fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn render_simple_diff(rel_path: &str, before: &str, after: &str) -> String {
    let mut out = format!("--- a/{rel_path}\n+++ b/{rel_path}\n");
    let old_lines: Vec<&str> = before.lines().collect();
    let new_lines: Vec<&str> = after.lines().collect();
    let max_len = old_lines.len().max(new_lines.len());
    for i in 0..max_len {
        let o = old_lines.get(i).copied();
        let n = new_lines.get(i).copied();
        if o == n {
            if let Some(line) = o {
                let _ = writeln!(out, " {line}");
            }
        } else {
            if let Some(line) = o {
                let _ = writeln!(out, "-{line}");
            }
            if let Some(line) = n {
                let _ = writeln!(out, "+{line}");
            }
        }
    }
    out
}

const _: fn(&str) -> bool = |s| s.contains(I0801);
