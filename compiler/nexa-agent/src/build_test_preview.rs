//! Read-only build/check, test execution, and deterministic preview handlers
//! (`AGENT_API.md` §4.7–§4.9; `RECOVERY_ENGINE.md` §4; `ADR-0031`..`ADR-0033`;
//! `STATE_MODEL.md` §15).
//! - `build/incremental` (`nexa.agent.check_build/v1`)
//! - `test/run` (`nexa.agent.test/v1`)
//! - `preview/request` (`nexa.agent.preview/v1`)

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use nexa_build::pipeline::{CompileFailure, EmitRequest};
use nexa_build::system::{CacheStatus, Project, System, SystemOptions};
use nexa_build::units::TargetSelect;
use nexa_codegen::{ArtifactKind, BuildProfile, TargetSpec};
use nexa_preview::engine::{PreviewConfig, PreviewSession};
use nexa_preview::fixtures::StateFixture;
use nexa_preview::mocks::{MockManifest, MockRegistry};
use nexa_preview::provenance::{Mode as PreviewMode, Provenance};
use nexa_preview::svg::{self, SvgPipelineConfig};
use nexa_preview::web::sanitize_svg;
use nexa_ui::{Context as UiContext, Key as UiKey};

use crate::budget::{ArrayBudgetSpec, Budget, TruncationMeta, truncate_json_array};
use crate::diagnostics::{
    collect_snapshot_diagnostics, collected_diag_to_json, normalize_diag, span_to_dto,
};
use crate::error::{AgentError, ErrorCode};
use crate::json::Json;
use crate::security::{WorkspaceBoundary, is_secret_path};
use crate::server::{MethodOutput, ServerConfig};
use crate::workspace::{
    LoadOptions, WorkspaceSnapshot, load_workspace_snapshot, parse_changed_files_param,
};

/// Schema constants for Step 4 build, test, and preview operations.
pub const CHECK_BUILD_SCHEMA_V1: &str = "nexa.agent.check_build/v1";
pub const TEST_RUN_SCHEMA_V1: &str = "nexa.agent.test/v1";
pub const PREVIEW_SCHEMA_V1: &str = "nexa.agent.preview/v1";

/// Default & hard maximum timeouts for `test/run` (`AGENT_API.md` §4.8).
pub const DEFAULT_TEST_TIMEOUT_MS: u32 = 60_000;
pub const MAX_TEST_TIMEOUT_MS: u32 = 600_000;

/// RAII temporary directory guard that ALWAYS removes its directory on drop,
/// ensuring zero stray files in the workspace or temp directory.
struct TempWorkDir {
    path: PathBuf,
}

impl TempWorkDir {
    fn new(tag: &str) -> Result<Self, AgentError> {
        let path = std::env::temp_dir().join(format!(
            "nexa_agent_{tag}_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).map_err(|e| {
            AgentError::new(
                ErrorCode::BuildFailed,
                format!("cannot create isolated temporary build directory: {e}"),
            )
        })?;
        Ok(Self { path })
    }
}

impl Drop for TempWorkDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

/// `build/incremental` (`nexa.agent.check_build/v1`, `AGENT_API.md` §4.7).
#[allow(clippy::too_many_lines)]
pub fn handle_build_incremental(
    boundary: &WorkspaceBoundary,
    config: &ServerConfig,
    params: &BTreeMap<String, Json>,
    budget: Budget,
) -> Result<MethodOutput, AgentError> {
    let started = Instant::now();
    let operation = opt_str(params, "operation")?.unwrap_or_else(|| "check".to_string());
    if !matches!(operation.as_str(), "check" | "build") {
        return Err(AgentError::invalid_params(format!(
            "invalid `operation` `{operation}` (expected `check` or `build`)"
        )));
    }
    let repair = opt_str(params, "repair")?.unwrap_or_else(|| "off".to_string());
    if !matches!(repair.as_str(), "off" | "syntax" | "suggest") {
        return Err(AgentError::invalid_params(format!(
            "invalid `repair` `{repair}` (expected `off`, `syntax`, or `suggest`)"
        )));
    }
    // `repair: "syntax"` is a write-capable repair path — MUST fail closed
    // with `AGT_WRITES_DISABLED` in read-only mode (`AGENT_API.md` §2.4, §4.7).
    if repair == "syntax" && !config.allow_writes {
        return Err(AgentError::writes_disabled("build/incremental(repair=\"syntax\")")
            .with_details(Json::object([
                ("method", Json::str("build/incremental")),
                ("repair", Json::str("syntax")),
                ("session_mode", Json::str("read_only")),
            ]))
            .with_hint(
                "repair=\"syntax\" mutates files and is disabled in read-only mode; restart with --allow-writes or use repair=\"suggest\"",
            ));
    }

    let release = opt_bool(params, "release", false)?;
    let offline = opt_bool(params, "offline", true)?;
    let target_param = opt_str(params, "target")?;
    let emit_param = opt_str(params, "emit")?;
    let changed_files = parse_changed_files_param(boundary, params.get("changed_files"))?;
    if repair == "syntax" && !changed_files.is_empty() {
        return Err(AgentError::invalid_params(
            "repair=\"syntax\" cannot be combined with in-memory `changed_files` overlay",
        ));
    }
    let features = opt_str_vec(params, "features")?;
    let surface_str = opt_str(params, "surface")?;

    // First load an authoritative read-only in-memory snapshot (always disk-clean).
    let load_opts = LoadOptions {
        path: opt_str(params, "path")?,
        target: target_param.clone(),
        features: features.clone(),
        changed_files: changed_files.clone(),
        run_sema: true,
        surface: surface_str.clone(),
    };
    let mut snap = load_workspace_snapshot(boundary, &load_opts)?;

    // Opt-in `--allow-writes` + `repair: "syntax"`: execute NACR Stage A bounded
    // deterministic `T1` syntax recovery via `.nexa/agent-tx/` (`TxStore`), then
    // reload the snapshot so post-repair diagnostics and `audit_tx_id` are exact.
    let mut audit_tx_id: Option<String> = None;
    if repair == "syntax" && config.allow_writes && !snap.parse_diagnostics.is_empty() {
        let ast_surface =
            parse_surface(surface_str.as_deref())?.unwrap_or(nexa_ast::Surface::Mixed);
        let mut err_paths = Vec::new();
        for f in &snap.files {
            let has_parse_err = snap
                .parse_diagnostics
                .as_slice()
                .iter()
                .any(|d| d.primary_span.is_some_and(|sp| sp.file == f.file_id))
                || snap.programs.get(&f.file_id).is_some_and(|p| p.recovered);
            if has_parse_err && !is_secret_path(&f.rel_path) {
                err_paths.push(f.rel_path.clone());
            }
        }
        if !err_paths.is_empty()
            && let Ok(store) = nexa_recovery::TxStore::open(boundary.root())
            && let Ok(batch) = nexa_recovery::apply_t1_syntax_repairs(
                &store,
                &err_paths,
                ast_surface,
                "agent:build/incremental(repair=syntax)",
            )
            && batch.any_modified
        {
            audit_tx_id = batch.applied.first().map(|a| a.tx_id.clone());
            snap = load_workspace_snapshot(boundary, &load_opts)?;
        }
    }

    // In-memory diagnostics check first (works identically for package, single-file,
    // and `changed_files` overlays without ever touching disk).
    let in_mem_diags = collect_snapshot_diagnostics(&snap);
    let error_count = in_mem_diags
        .iter()
        .filter(|d| d.diag.severity == nexa_diag::Severity::Error)
        .count() as u32;

    // Opt-in read-only `repair: "suggest"` (Stage A T0/T1 hints + Stage B advisory T2/T3).
    let repair_suggestions: Vec<Json> = if repair == "suggest" {
        collect_repair_suggestions(&snap, parse_surface(surface_str.as_deref())?, &budget)
    } else {
        Vec::new()
    };
    let audit_tx_json = audit_tx_id.as_deref().map_or(Json::Null, Json::str);

    // If not in package mode (single-file mode) OR overlay was supplied OR operation == "check":
    if operation == "check" || snap.manifest.is_none() {
        let mut target_results: Vec<Json> = Vec::new();
        if snap.manifest.is_some() {
            for t in &snap.targets {
                let status = if error_count == 0 { "built" } else { "failed" };
                target_results.push(Json::object([
                    ("artifact_kind", Json::str("check")),
                    ("artifact_path", Json::Null),
                    ("sha256", Json::Null),
                    ("status", Json::str(status)),
                    ("target", Json::str(t.name.as_str())),
                ]));
            }
        }
        if target_results.is_empty() {
            let status = if error_count == 0 { "built" } else { "failed" };
            target_results.push(Json::object([
                ("artifact_kind", Json::str("check")),
                ("artifact_path", Json::Null),
                ("sha256", Json::Null),
                ("status", Json::str(status)),
                ("target", Json::str("default")),
            ]));
        }

        let build_state = if error_count == 0 {
            "COMPLETE"
        } else if !snap.files.is_empty() {
            "DEGRADED"
        } else {
            "FAILED"
        };
        // `RECOVERY_ENGINE.md §4`: release_eligible MUST be true ONLY when COMPLETE && error_count == 0.
        let release_eligible = build_state == "COMPLETE" && error_count == 0;
        let scope_key = format!("build/incremental:check:{}", snap.workspace_digest);
        let (kept_diags, trunc) = bound_collected_diags(&in_mem_diags, &snap, &scope_key, &budget);

        let data = Json::object([
            ("audit_tx_id", audit_tx_json),
            ("build_state", Json::str(build_state)),
            ("cache_hits", Json::uint(0)),
            ("cache_misses", Json::uint(0)),
            ("diagnostics", Json::Array(kept_diags)),
            (
                "elapsed_ms",
                Json::uint(started.elapsed().as_millis() as u64),
            ),
            ("error_count", Json::uint(error_count as u64)),
            ("offline", Json::bool(offline)),
            ("operation", Json::str(operation)),
            ("release_eligible", Json::bool(release_eligible)),
            ("repair", Json::str(repair)),
            ("repair_suggestions", Json::Array(repair_suggestions)),
            ("returned_count", Json::uint(trunc.returned_count as u64)),
            ("targets", Json::Array(target_results)),
            ("truncated", Json::bool(trunc.truncated)),
        ]);
        return Ok(MethodOutput {
            schema: CHECK_BUILD_SCHEMA_V1,
            data,
            snapshot: snap.snapshot_meta(&scope_key),
            truncation: Some(trunc),
        });
    }

    // operation == "build" in package mode:
    // If in-memory check already failed (e.g. overlay error or syntax/type error), fail honestly
    // without writing anything to disk.
    if error_count > 0 {
        let build_state = "FAILED";
        let scope_key = format!("build/incremental:build:{}", snap.workspace_digest);
        let (kept_diags, trunc) = bound_collected_diags(&in_mem_diags, &snap, &scope_key, &budget);
        let data = Json::object([
            ("audit_tx_id", audit_tx_json),
            ("build_state", Json::str(build_state)),
            ("cache_hits", Json::uint(0)),
            ("cache_misses", Json::uint(0)),
            ("diagnostics", Json::Array(kept_diags)),
            (
                "elapsed_ms",
                Json::uint(started.elapsed().as_millis() as u64),
            ),
            ("error_count", Json::uint(error_count as u64)),
            ("offline", Json::bool(offline)),
            ("operation", Json::str("build")),
            ("release_eligible", Json::bool(false)),
            ("repair", Json::str(repair)),
            ("repair_suggestions", Json::Array(repair_suggestions)),
            ("returned_count", Json::uint(trunc.returned_count as u64)),
            ("targets", Json::Array(vec![])),
            ("truncated", Json::bool(trunc.truncated)),
        ]);
        return Ok(MethodOutput {
            schema: CHECK_BUILD_SCHEMA_V1,
            data,
            snapshot: snap.snapshot_meta(&scope_key),
            truncation: Some(trunc),
        });
    }

    // Materialize into an isolated temporary directory OUTSIDE the workspace root so
    // read-only agent sessions NEVER create `target/` or modify `nexa.lock` on disk.
    let workdir = TempWorkDir::new("build")?;
    let mirror_root = workdir.path.join("ws");
    let out_dir = workdir.path.join("out");
    fs::create_dir_all(&mirror_root).map_err(|e| {
        AgentError::new(
            ErrorCode::BuildFailed,
            format!("cannot prepare isolated build mirror: {e}"),
        )
    })?;
    fs::create_dir_all(&out_dir).map_err(|e| {
        AgentError::new(
            ErrorCode::BuildFailed,
            format!("cannot prepare isolated output dir: {e}"),
        )
    })?;

    materialize_clean_mirror(&snap, &changed_files, &mirror_root)?;
    let manifest_path = mirror_root.join(
        snap.manifest
            .as_ref()
            .map_or("nexa.toml".to_string(), |m| m.path.clone()),
    );

    let project = Project::load(&manifest_path, &features, false)
        .map_err(|e| AgentError::new(ErrorCode::BuildFailed, e.message))?;
    let target_spec = TargetSpec::host();
    let mut sys_opts = SystemOptions::for_target(target_spec);
    sys_opts.profile = if release {
        BuildProfile::Release
    } else {
        BuildProfile::Debug
    };
    sys_opts.features = features;
    sys_opts.surface = parse_surface(surface_str.as_deref())?;
    sys_opts.locked = true; // NEVER writes nexa.lock!
    sys_opts.offline = true; // ALWAYS offline-safe in agent sessions!
    sys_opts.no_cache = true; // NEVER pollutes workspace CAS cache!

    let system = System::new(project, sys_opts);
    let select = parse_target_select(target_param.as_deref());
    let emit_req = parse_emit_request(emit_param.as_deref())?;

    let outcomes_res = if operation == "check" {
        unreachable!("handled above")
    } else {
        // Build each resolved target into `out_dir` so workspace stays 100% untouched.
        let resolved_targets = resolve_targets_readonly(&system, &select)?;
        let mut built = Vec::new();
        for t in &resolved_targets {
            let ext = match &emit_req {
                EmitRequest::Artifact(ArtifactKind::StaticLib) => "a",
                EmitRequest::Artifact(ArtifactKind::SharedLib) => "so",
                EmitRequest::Artifact(ArtifactKind::Object) => "o",
                EmitRequest::Artifact(ArtifactKind::Executable) => "bin",
                _ => "out",
            };
            let out_file = out_dir.join(format!("{}.{ext}", t.name));
            built.extend(
                system
                    .build(&select_for_target(t), &emit_req, Some(&out_file))
                    .map_err(|f| compile_failure_to_error(f, &snap, budget))?,
            );
        }
        built
    };

    let mut target_dtos = Vec::new();
    let mut cache_hits: u32 = 0;
    let mut cache_misses: u32 = 0;
    let mut diag_jsons: Vec<Json> = Vec::new();
    let mut build_err_count: u32 = 0;
    let mut any_failed = false;

    for outcome in &outcomes_res {
        for w in &outcome.warnings {
            diag_jsons.push(Json::object([
                ("code", Json::str("W_BUILD")),
                ("message", Json::str(w.as_str())),
                ("repair_tier", Json::str("T0")),
                ("schema_version", Json::uint(1)),
                ("severity", Json::str("warning")),
                ("stage", Json::str("build")),
                ("span", Json::Null),
            ]));
        }
        for d in outcome.diagnostics.as_slice() {
            if d.severity == nexa_diag::Severity::Error {
                build_err_count += 1;
            }
            let dto = d
                .primary_span
                .map(|sp| span_to_dto(sp.file, sp.start.0, sp.end.0, &outcome.sources, &snap));
            let collected = crate::diagnostics::CollectedDiag {
                diag: d.clone(),
                file_path: dto.as_ref().map(|s| s.path.clone()),
                span_dto: dto,
                repair_tier: "T1",
                auto_applicable: false,
            };
            diag_jsons.push(collected_diag_to_json(&collected, &outcome.sources));
        }
        if let Some(art) = &outcome.artifact {
            let status_s = match art.status {
                CacheStatus::Restored => {
                    cache_hits += 1;
                    "restored"
                }
                CacheStatus::Compiled => {
                    cache_misses += 1;
                    "built"
                }
            };
            target_dtos.push(Json::object([
                ("artifact_kind", Json::str(artifact_kind_str(&emit_req))),
                ("artifact_path", Json::Null), // temp dir is deleted on drop (disk-clean)
                ("sha256", Json::str(format!("sha256:{}", art.sha256))),
                ("status", Json::str(status_s)),
                ("target", Json::str(outcome.target.name.as_str())),
            ]));
        } else {
            any_failed = true;
            target_dtos.push(Json::object([
                ("artifact_kind", Json::str(artifact_kind_str(&emit_req))),
                ("artifact_path", Json::Null),
                ("sha256", Json::Null),
                ("status", Json::str("failed")),
                ("target", Json::str(outcome.target.name.as_str())),
            ]));
        }
    }

    if any_failed {
        cache_misses += 1;
    }

    let build_state = if build_err_count == 0 && !any_failed {
        "COMPLETE"
    } else {
        "FAILED"
    };
    let release_eligible = build_state == "COMPLETE" && build_err_count == 0;
    let scope_key = format!("build/incremental:build:{}", snap.workspace_digest);
    let (kept_diags, trunc) = truncate_json_array(
        diag_jsons,
        ArrayBudgetSpec {
            item_limit: budget.effective_item_limit(100, 256),
            cursor_offset: 0,
            cursor_scope: &scope_key,
            max_bytes: budget.effective_max_bytes(),
            envelope_overhead_bytes: 512,
            base_data_overhead_bytes: 512,
            refinement_hint: "pass target or scope to narrow build output",
        },
    );

    let data = Json::object([
        ("audit_tx_id", audit_tx_json),
        ("build_state", Json::str(build_state)),
        ("cache_hits", Json::uint(cache_hits as u64)),
        ("cache_misses", Json::uint(cache_misses as u64)),
        ("diagnostics", Json::Array(kept_diags)),
        (
            "elapsed_ms",
            Json::uint(started.elapsed().as_millis() as u64),
        ),
        ("error_count", Json::uint(build_err_count as u64)),
        ("offline", Json::bool(true)),
        ("operation", Json::str("build")),
        ("release_eligible", Json::bool(release_eligible)),
        ("repair", Json::str(repair)),
        ("repair_suggestions", Json::Array(repair_suggestions)),
        ("returned_count", Json::uint(trunc.returned_count as u64)),
        ("targets", Json::Array(target_dtos)),
        ("truncated", Json::bool(trunc.truncated)),
    ]);
    Ok(MethodOutput {
        schema: CHECK_BUILD_SCHEMA_V1,
        data,
        snapshot: snap.snapshot_meta(&scope_key),
        truncation: Some(trunc),
    })
}

/// `test/run` (`nexa.agent.test/v1`, `AGENT_API.md` §4.8).
#[allow(clippy::too_many_lines)]
pub fn handle_test_run(
    boundary: &WorkspaceBoundary,
    config: &ServerConfig,
    params: &BTreeMap<String, Json>,
    budget: Budget,
) -> Result<MethodOutput, AgentError> {
    let target_param = opt_str(params, "target")?;
    let filter = opt_str(params, "filter")?;
    let features = opt_str_vec(params, "features")?;
    let timeout_ms = opt_u32(params, "timeout_ms")?
        .unwrap_or(DEFAULT_TEST_TIMEOUT_MS)
        .clamp(1, MAX_TEST_TIMEOUT_MS);
    let surface_str = opt_str(params, "surface")?;
    let changed_files = parse_changed_files_param(boundary, params.get("changed_files"))?;

    let load_opts = LoadOptions {
        path: opt_str(params, "path")?,
        target: target_param.clone(),
        features: features.clone(),
        changed_files: changed_files.clone(),
        run_sema: true,
        surface: surface_str.clone(),
    };
    let snap = load_workspace_snapshot(boundary, &load_opts)?;
    let in_mem_diags = collect_snapshot_diagnostics(&snap);
    let error_count = in_mem_diags
        .iter()
        .filter(|d| d.diag.severity == nexa_diag::Severity::Error)
        .count() as u32;
    let scope_key = format!("test/run:{}", snap.workspace_digest);

    // Tests NEVER run on DEGRADED or error builds (`AGENT_API.md` §4.8).
    if error_count > 0 {
        let (kept_diags, trunc) = bound_collected_diags(&in_mem_diags, &snap, &scope_key, &budget);
        let data = Json::object([
            ("build_state", Json::str("FAILED")),
            ("cases", Json::Array(vec![])),
            ("diagnostics", Json::Array(kept_diags)),
            ("failed_count", Json::uint(0)),
            ("passed_count", Json::uint(0)),
            ("returned_count", Json::uint(trunc.returned_count as u64)),
            ("status", Json::str("build_error")),
            ("timeout_ms", Json::uint(timeout_ms as u64)),
            ("total_count", Json::uint(0)),
            ("truncated", Json::bool(trunc.truncated)),
        ]);
        return Ok(MethodOutput {
            schema: TEST_RUN_SCHEMA_V1,
            data,
            snapshot: snap.snapshot_meta(&scope_key),
            truncation: Some(trunc),
        });
    }

    // Mirror workspace cleanly into isolated temp dir so workspace stays 100% untouched.
    let workdir = TempWorkDir::new("test")?;
    let mirror_root = workdir.path.join("ws");
    let out_dir = workdir.path.join("bin");
    fs::create_dir_all(&mirror_root).map_err(|e| {
        AgentError::new(
            ErrorCode::BuildFailed,
            format!("cannot prepare isolated test mirror: {e}"),
        )
    })?;
    fs::create_dir_all(&out_dir).map_err(|e| {
        AgentError::new(
            ErrorCode::BuildFailed,
            format!("cannot prepare isolated test binary dir: {e}"),
        )
    })?;

    materialize_clean_mirror(&snap, &changed_files, &mirror_root)?;
    let manifest_path = mirror_root.join(
        snap.manifest
            .as_ref()
            .map_or("nexa.toml".to_string(), |m| m.path.clone()),
    );

    let project = Project::load(&manifest_path, &features, false)
        .map_err(|e| AgentError::new(ErrorCode::BuildFailed, e.message))?;
    let mut sys_opts = SystemOptions::for_target(TargetSpec::host());
    sys_opts.features = features;
    sys_opts.surface = parse_surface(surface_str.as_deref())?;
    sys_opts.locked = true; // NEVER modifies nexa.lock!
    sys_opts.offline = config.offline;
    sys_opts.no_cache = true; // NEVER writes workspace CAS!
    sys_opts.test_filter = filter;

    let system = System::new(project, sys_opts);
    let select = parse_target_select(target_param.as_deref());
    let resolved_targets = resolve_targets_readonly(&system, &select)?;

    let mut all_cases: Vec<Json> = Vec::new();
    let mut total_passed: u32 = 0;
    let mut total_failed: u32 = 0;
    let mut any_timeout = false;
    let mut any_build_err = false;
    let mut diag_jsons: Vec<Json> = Vec::new();

    for t in &resolved_targets {
        let bin_path = out_dir.join(format!("test_{}", t.name));
        let built = match system.build_tests(
            &select_for_target(t),
            &EmitRequest::Artifact(ArtifactKind::Executable),
            Some(&bin_path),
        ) {
            Ok(o) => o,
            Err(f) => {
                any_build_err = true;
                collect_compile_failure_diags(f, &snap, &mut diag_jsons);
                continue;
            }
        };
        for outcome in built {
            let expected_tests = outcome.tests.clone();
            for d in outcome.diagnostics.as_slice() {
                let dto = d
                    .primary_span
                    .map(|sp| span_to_dto(sp.file, sp.start.0, sp.end.0, &outcome.sources, &snap));
                diag_jsons.push(collected_diag_to_json(
                    &crate::diagnostics::CollectedDiag {
                        diag: d.clone(),
                        file_path: dto.as_ref().map(|s| s.path.clone()),
                        span_dto: dto,
                        repair_tier: "T2",
                        auto_applicable: false,
                    },
                    &outcome.sources,
                ));
            }
            let Some(artifact) = &outcome.artifact else {
                any_build_err = true;
                continue;
            };

            // Execute compiled test harness with strict bounded timeout!
            let mut child = match Command::new(&artifact.path)
                .current_dir(&mirror_root)
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
            {
                Ok(c) => c,
                Err(e) => {
                    any_build_err = true;
                    diag_jsons.push(Json::object([
                        ("code", Json::str("E_TEST_SPAWN")),
                        (
                            "message",
                            Json::str(format!("cannot execute test harness: {e}")),
                        ),
                        ("repair_tier", Json::str("T0")),
                        ("schema_version", Json::uint(1)),
                        ("severity", Json::str("error")),
                        ("stage", Json::str("test")),
                        ("span", Json::Null),
                    ]));
                    continue;
                }
            };

            let deadline = Instant::now() + Duration::from_millis(u64::from(timeout_ms));
            let mut timed_out = false;
            loop {
                match child.try_wait() {
                    Ok(Some(_)) => break,
                    Ok(None) => {
                        if Instant::now() >= deadline {
                            timed_out = true;
                            let _ = child.kill();
                            let _ = child.wait();
                            break;
                        }
                        std::thread::sleep(Duration::from_millis(10));
                    }
                    Err(_) => break,
                }
            }

            let output = match child.wait_with_output() {
                Ok(o) => o,
                Err(_) => continue,
            };
            let stdout = String::from_utf8_lossy(&output.stdout);
            let stderr = String::from_utf8_lossy(&output.stderr);

            if timed_out {
                any_timeout = true;
                for tc in &expected_tests {
                    all_cases.push(Json::object([
                        ("duration_ms", Json::Null),
                        (
                            "failure_excerpt",
                            Json::str(format!("test timed out after {timeout_ms}ms")),
                        ),
                        ("module_path", Json::str(tc.module_path.join("::"))),
                        ("name", Json::str(tc.qualified_name())),
                        ("status", Json::str("aborted")),
                    ]));
                }
                total_failed += expected_tests.len().max(1) as u32;
            } else {
                let parsed_cases = parse_harness_output(
                    &stdout,
                    &stderr,
                    output.status.success(),
                    &expected_tests,
                );
                for c in parsed_cases {
                    match c.get("status").and_then(Json::as_str) {
                        Some("ok") => total_passed += 1,
                        _ => total_failed += 1,
                    }
                    all_cases.push(c);
                }
            }
        }
    }

    let build_state = if any_build_err { "FAILED" } else { "COMPLETE" };
    let status = if any_build_err {
        "build_error"
    } else if any_timeout {
        "timeout"
    } else if total_failed == 0 {
        "passed"
    } else {
        "failed"
    };

    let total_count = all_cases.len() as u32;
    let item_limit = budget.effective_item_limit(256, 512);
    let (kept_cases, trunc) = truncate_json_array(
        all_cases,
        ArrayBudgetSpec {
            item_limit,
            cursor_offset: 0,
            cursor_scope: &scope_key,
            max_bytes: budget.effective_max_bytes(),
            envelope_overhead_bytes: 512,
            base_data_overhead_bytes: 512,
            refinement_hint: "pass filter to narrow executed tests",
        },
    );
    let (kept_diags, _) = truncate_json_array(
        diag_jsons,
        ArrayBudgetSpec {
            item_limit: budget.effective_item_limit(100, 256),
            cursor_offset: 0,
            cursor_scope: &format!("{scope_key}:diag"),
            max_bytes: budget.effective_max_bytes(),
            envelope_overhead_bytes: 512,
            base_data_overhead_bytes: 256,
            refinement_hint: "narrow failing target or file",
        },
    );

    let data = Json::object([
        ("build_state", Json::str(build_state)),
        ("cases", Json::Array(kept_cases)),
        ("diagnostics", Json::Array(kept_diags)),
        ("failed_count", Json::uint(total_failed as u64)),
        ("passed_count", Json::uint(total_passed as u64)),
        ("returned_count", Json::uint(trunc.returned_count as u64)),
        ("status", Json::str(status)),
        ("timeout_ms", Json::uint(timeout_ms as u64)),
        ("total_available", Json::uint(trunc.total_available as u64)),
        ("total_count", Json::uint(total_count as u64)),
        ("truncated", Json::bool(trunc.truncated)),
    ]);
    Ok(MethodOutput {
        schema: TEST_RUN_SCHEMA_V1,
        data,
        snapshot: snap.snapshot_meta(&scope_key),
        truncation: Some(trunc),
    })
}

/// `preview/request` (`nexa.agent.preview/v1`, `AGENT_API.md` §4.9, `ADR-0031`..`ADR-0033`,
/// `STATE_MODEL.md` §15).
#[allow(clippy::too_many_lines)]
pub fn handle_preview_request(
    boundary: &WorkspaceBoundary,
    params: &BTreeMap<String, Json>,
    budget: Budget,
) -> Result<MethodOutput, AgentError> {
    let component = opt_str(params, "component")?.ok_or_else(|| {
        AgentError::invalid_params("preview/request requires `component: string`")
    })?;
    if component.trim().is_empty() {
        return Err(AgentError::invalid_params(
            "`component` must be a non-empty component name",
        ));
    }
    let mode_str = opt_str(params, "mode")?.unwrap_or_else(|| "mocked".to_string());
    let allow_partial = opt_bool(params, "allow_partial", false)?;
    let ticks = opt_u64(params, "ticks")?.unwrap_or(1).min(64);
    let changed_files = parse_changed_files_param(boundary, params.get("changed_files"))?;

    let viewport = parse_viewport_param(params)?;
    let theme = opt_str(params, "theme")?.unwrap_or_else(|| "nexa-light".to_string());
    if !svg::theme_exists(&theme) {
        return Err(AgentError::invalid_params(format!(
            "unknown preview theme `{theme}`"
        )));
    }

    // Load target source path through workspace boundary + secret denylist.
    let mut opts = LoadOptions::standard();
    opts.path = opt_str(params, "path")?;
    opts.changed_files = changed_files;
    opts.run_sema = true;
    let snap = load_workspace_snapshot(boundary, &opts)?;
    let scope_key = format!(
        "preview/request:{}:{component}:{mode_str}",
        snap.workspace_digest
    );

    // Resolve the source text for preview compilation.
    let (source_rel, source_text) = resolve_preview_source(boundary, &snap, params)?;

    // Parse optional props JSON object.
    let root_props = parse_props_param(params.get("props"))?;

    // Parse optional state fixture (strictly boundary-contained + secret-denied).
    let fixture = if let Some(fp) = opt_str(params, "fixture_path")? {
        let (abs, rel) = boundary.resolve_non_secret_path(&fp)?;
        let text = fs::read_to_string(&abs)
            .map_err(|e| AgentError::invalid_params(format!("cannot read fixture `{rel}`: {e}")))?;
        let parsed = StateFixture::parse(rel.clone(), &text).map_err(|d| {
            AgentError::invalid_params(format!("invalid fixture `{rel}`: {}", d.message))
        })?;
        Some(parsed)
    } else {
        None
    };

    // Parse optional mocks manifest (strictly boundary-contained + secret-denied).
    let mocks = if let Some(mp) = opt_str(params, "mocks_path")? {
        let (abs, rel) = boundary.resolve_non_secret_path(&mp)?;
        let text = fs::read_to_string(&abs)
            .map_err(|e| AgentError::invalid_params(format!("cannot read mocks `{rel}`: {e}")))?;
        let manifest = MockManifest::parse(rel.clone(), &text).map_err(|d| {
            AgentError::invalid_params(format!("invalid mocks `{rel}`: {}", d.message))
        })?;
        MockRegistry::from_manifest(&manifest)
    } else {
        MockRegistry::deny_all()
    };

    // Static-analysis mode: honest `STATIC ANALYSIS` provenance without behavioral claim!
    if mode_str == "static-analysis" {
        let all_diags = collect_snapshot_diagnostics(&snap);
        let err_count = all_diags
            .iter()
            .filter(|d| d.diag.severity == nexa_diag::Severity::Error)
            .count();
        let has_comp = snap.symbols.iter().any(|s| {
            s.kind == "component"
                && (s.name == component || s.qualified_name.ends_with(&format!("::{component}")))
        });
        let mut provenance = Provenance::new(PreviewMode::StaticAnalysis);
        provenance.viewport_width = viewport.width_dp as u32;
        provenance.viewport_height = viewport.height_dp as u32;
        provenance.dir = "ltr".to_string();
        provenance.engine_versions.push((
            "svg_schema".to_string(),
            svg::SVG_PREVIEW_SCHEMA.to_string(),
        ));
        provenance.determinism_key = format!(
            "sha256:{}",
            nexa_codegen::sha256::hex(
                format!(
                    "static-analysis:{}:{}:{}:{}x{}",
                    source_rel, component, theme, viewport.width_dp, viewport.height_dp
                )
                .as_bytes()
            )
        );
        let prov_json = http_value_to_json(&provenance.to_value());
        let (kept_diags, trunc) = bound_collected_diags(&all_diags, &snap, &scope_key, &budget);
        let build_state = if err_count > 0 {
            if allow_partial {
                "PREVIEW_ONLY"
            } else {
                "FAILED"
            }
        } else {
            "PREVIEW_ONLY"
        };
        let (svg_doc, svg_trunc) = bound_text_to_lines(
            &svg::error_document(
                "STATIC ANALYSIS mode — no behavioral execution performed",
                &provenance,
                viewport.width_dp,
                viewport.height_dp,
            ),
            budget.effective_max_bytes(),
        );
        let data = Json::object([
            ("build_state", Json::str(build_state)),
            ("component", Json::str(component.as_str())),
            ("diagnostics", Json::Array(kept_diags)),
            ("inspector", build_redacted_inspector_json(&component, &[])),
            ("mode", Json::str("static-analysis")),
            ("open_questions", open_questions_json()),
            ("placeholders", Json::Array(vec![])),
            ("provenance", prov_json),
            ("returned_count", Json::uint(trunc.returned_count as u64)),
            ("subset_manifest", Json::str("nexa.preview.subset/v1")),
            ("svg_document", Json::str(svg_doc)),
            ("truncated", Json::bool(trunc.truncated || svg_trunc)),
            (
                "tui_frame_excerpt",
                Json::str(format!(
                    "[STATIC ANALYSIS] component={component} found={has_comp} errors={err_count}"
                )),
            ),
        ]);
        return Ok(MethodOutput {
            schema: PREVIEW_SCHEMA_V1,
            data,
            snapshot: snap.snapshot_meta(&scope_key),
            truncation: Some(trunc),
        });
    }

    if !matches!(mode_str.as_str(), "interpreted" | "mocked") {
        return Err(AgentError::invalid_params(format!(
            "invalid `mode` `{mode_str}` (expected `interpreted`, `mocked`, or `static-analysis`)"
        )));
    }

    // Parse optional events (`["click@0:1", ...]`).
    let events = parse_events_param(params.get("events"))?;

    let config = PreviewConfig {
        root_component: component.clone(),
        root_props,
        fixture,
        mocks,
        // Cap TUI text-frame grid to terminal cell bounds while SVG uses full dp viewport.
        viewport: (
            viewport.width_dp.clamp(16, 120) as u32,
            viewport.height_dp.clamp(8, 40) as u32,
        ),
        dir: "ltr".to_string(),
        ..PreviewConfig::default()
    };

    let mut used_component_isolation = false;
    let mut isolated_partial_report: Option<nexa_recovery::ComponentIsolationReport> = None;
    let mut session = match PreviewSession::compile(&source_text, config.clone()) {
        Ok(s) => s,
        Err(diags) => {
            // Stage C/D NACR component isolation when `allow_partial == true`:
            // if the requested component itself is previewable while an unrelated sibling
            // component fails, render the clean closure as labeled `PREVIEW_ONLY` with
            // `provenance.incomplete = true` (`ADR-0031`, `RECOVERY_ENGINE.md §5.1`).
            let mut recovered_session: Option<PreviewSession> = None;
            let mut iso_report_opt: Option<nexa_recovery::ComponentIsolationReport> = None;
            if allow_partial {
                let iso = nexa_recovery::isolate_ui_components(
                    &source_rel,
                    &source_text,
                    nexa_ast::Surface::Mixed,
                    Some(&component),
                );
                if iso.root_preview_usable
                    && let Some(clean_src) = nexa_recovery::extract_previewable_component_source(
                        &source_text,
                        nexa_ast::Surface::Mixed,
                        &iso,
                        &component,
                    )
                    && let Ok(s) = PreviewSession::compile(&clean_src, config)
                {
                    recovered_session = Some(s);
                    iso_report_opt = Some(iso);
                }
            }
            if let Some(s) = recovered_session {
                used_component_isolation = true;
                isolated_partial_report = iso_report_opt;
                s
            } else {
                let diag_jsons: Vec<Json> = diags
                    .iter()
                    .map(|d| {
                        Json::object([
                            ("code", Json::str(d.kind.code())),
                            ("message", Json::str(d.message.as_str())),
                            ("severity", Json::str("error")),
                            ("stage", Json::str("preview_compile")),
                        ])
                    })
                    .collect();
                let mut provenance = Provenance::new(if mode_str == "interpreted" {
                    PreviewMode::Interpreted
                } else {
                    PreviewMode::Mocked
                });
                provenance.viewport_width = viewport.width_dp as u32;
                provenance.viewport_height = viewport.height_dp as u32;
                provenance.incomplete = true;
                provenance.engine_versions.push((
                    "svg_schema".to_string(),
                    svg::SVG_PREVIEW_SCHEMA.to_string(),
                ));
                provenance.determinism_key = format!(
                    "sha256:{}",
                    nexa_codegen::sha256::hex(
                        format!("compile-fail:{source_rel}:{component}:{mode_str}").as_bytes()
                    )
                );
                let prov_json = http_value_to_json(&provenance.to_value());
                let build_state = if allow_partial {
                    "PREVIEW_ONLY"
                } else {
                    "FAILED"
                };
                let iso_fallback = nexa_recovery::isolate_ui_components(
                    &source_rel,
                    &source_text,
                    nexa_ast::Surface::Mixed,
                    Some(&component),
                );
                let failed_comps: Vec<Json> = iso_fallback
                    .outcomes
                    .iter()
                    .filter(|o| !o.previewable)
                    .map(|o| Json::str(o.component.as_str()))
                    .collect();
                let unaffected_comps: Vec<Json> = iso_fallback
                    .outcomes
                    .iter()
                    .filter(|o| o.previewable)
                    .map(|o| Json::str(o.component.as_str()))
                    .collect();
                let skipped_comps: Vec<Json> = iso_fallback
                    .outcomes
                    .iter()
                    .filter(|o| !o.skipped_due_to.is_empty())
                    .map(|o| {
                        Json::object([
                            ("component", Json::str(o.component.as_str())),
                            (
                                "skipped_due_to",
                                Json::Array(
                                    o.skipped_due_to
                                        .iter()
                                        .map(|d| Json::str(d.as_str()))
                                        .collect(),
                                ),
                            ),
                        ])
                    })
                    .collect();
                let partial_note = Json::object([
                    ("build_state", Json::str(build_state)),
                    ("release_eligible", Json::bool(false)),
                    ("failed_components", Json::Array(failed_comps)),
                    ("unaffected_components", Json::Array(unaffected_comps)),
                    ("skipped_due_to", Json::Array(skipped_comps)),
                ]);
                let item_limit = budget.effective_item_limit(100, 256);
                let (kept_diags, trunc) = truncate_json_array(
                    diag_jsons,
                    ArrayBudgetSpec {
                        item_limit,
                        cursor_offset: 0,
                        cursor_scope: &scope_key,
                        max_bytes: budget.effective_max_bytes(),
                        envelope_overhead_bytes: 512,
                        base_data_overhead_bytes: 512,
                        refinement_hint: "fix component compile errors or pass allow_partial=true",
                    },
                );
                let data = Json::object([
                    ("build_state", Json::str(build_state)),
                    ("component", Json::str(component.as_str())),
                    ("diagnostics", Json::Array(kept_diags)),
                    ("inspector", build_redacted_inspector_json(&component, &[])),
                    ("mode", Json::str(mode_str.as_str())),
                    ("open_questions", open_questions_json()),
                    ("partial_report", partial_note),
                    ("placeholders", Json::Array(vec![])),
                    ("provenance", prov_json),
                    ("returned_count", Json::uint(trunc.returned_count as u64)),
                    ("subset_manifest", Json::str("nexa.preview.subset/v1")),
                    ("svg_document", Json::str(String::new())),
                    ("truncated", Json::bool(trunc.truncated)),
                    ("tui_frame_excerpt", Json::str(String::new())),
                ]);
                return Ok(MethodOutput {
                    schema: PREVIEW_SCHEMA_V1,
                    data,
                    snapshot: snap.snapshot_meta(&scope_key),
                    truncation: Some(trunc),
                });
            }
        }
    };

    let mut artifact = session.render(ticks);
    for (event_name, target) in &events {
        artifact = session.dispatch_event(target.clone(), event_name, "null");
    }

    // Render SVG with verbatim provenance + mandatory SIMULATED PREVIEW badge.
    let mut provenance = artifact.provenance.clone();
    provenance.viewport_width = viewport.width_dp as u32;
    provenance.viewport_height = viewport.height_dp as u32;
    provenance.dir = "ltr".to_string();
    provenance.engine_versions.push((
        "svg_schema".to_string(),
        svg::SVG_PREVIEW_SCHEMA.to_string(),
    ));
    provenance
        .engine_versions
        .push(("text_metrics".to_string(), svg::preview_metrics_id()));
    provenance
        .engine_versions
        .push(("svg_theme".to_string(), theme.clone()));
    provenance
        .engine_versions
        .push(("svg_bounds".to_string(), "false".to_string()));
    provenance.simulated_aspects.push(
        "svg-text-approximation: viewer-font substitution at 9E shaped positions; no glyph outlines"
            .to_string(),
    );
    if used_component_isolation {
        provenance.incomplete = true;
        provenance.simulated_aspects.push(
            "partial-preview: unrelated broken components isolated via Stage C; non-production PREVIEW_ONLY"
                .to_string(),
        );
    }

    let svg_cfg = SvgPipelineConfig {
        viewport,
        theme: theme.clone(),
        bounds: false,
        badge: true,
    };
    let raw_svg = match &artifact.root {
        Some(root) => svg::render_svg(root, &svg_cfg, None, &provenance).unwrap_or_else(|e| {
            svg::error_document(
                &e.to_string(),
                &provenance,
                viewport.width_dp,
                viewport.height_dp,
            )
        }),
        None => svg::error_document(
            "no committed UI tree (evaluation produced no root)",
            &provenance,
            viewport.width_dp,
            viewport.height_dp,
        ),
    };
    let clean_svg = sanitize_svg(&raw_svg);

    let tui_raw = redact_secrets_text(&artifact.frame);
    let max_b = budget.effective_max_bytes();
    let half_budget = (max_b / 2).max(512);
    let (tui_excerpt, tui_trunc) = bound_text_to_lines(&tui_raw, half_budget);
    let (svg_document, svg_trunc) = bound_text_to_lines(&clean_svg, max_b);

    let diag_jsons: Vec<Json> = artifact
        .diagnostics
        .iter()
        .map(|d| http_value_to_json(&d.to_value()))
        .collect();
    let placeholders_json: Vec<Json> = artifact
        .placeholders
        .iter()
        .map(|p| http_value_to_json(&p.to_value()))
        .collect();
    let (kept_diags, trunc) = truncate_json_array(
        diag_jsons,
        ArrayBudgetSpec {
            item_limit: budget.effective_item_limit(100, 256),
            cursor_offset: 0,
            cursor_scope: &scope_key,
            max_bytes: max_b,
            envelope_overhead_bytes: 512,
            base_data_overhead_bytes: 512,
            refinement_hint: "reduce events/ticks or narrow component",
        },
    );

    let build_state = if used_component_isolation {
        "PREVIEW_ONLY"
    } else if artifact
        .diagnostics
        .iter()
        .any(|d| d.kind == nexa_preview::errors::DiagnosticKind::Compile)
    {
        if allow_partial {
            "PREVIEW_ONLY"
        } else {
            "FAILED"
        }
    } else {
        "COMPLETE"
    };

    // Read-only redacted `nexa.ui.state-inspector/v1` (`STATE_MODEL.md §15`).
    let inspector_json = redact_inspector_json(http_value_to_json(&artifact.inspector), &component);

    let mut fields: Vec<(&'static str, Json)> = vec![
        ("build_state", Json::str(build_state)),
        ("component", Json::str(component.as_str())),
        ("diagnostics", Json::Array(kept_diags)),
        ("inspector", inspector_json),
        ("mode", Json::str(provenance.mode.as_str())),
        ("open_questions", open_questions_json()),
        ("placeholders", Json::Array(placeholders_json)),
        ("provenance", http_value_to_json(&provenance.to_value())),
        ("returned_count", Json::uint(trunc.returned_count as u64)),
        ("subset_manifest", Json::str("nexa.preview.subset/v1")),
        ("svg_document", Json::str(svg_document)),
        (
            "truncated",
            Json::bool(trunc.truncated || tui_trunc || svg_trunc),
        ),
        ("tui_frame_excerpt", Json::str(tui_excerpt)),
    ];
    if let Some(iso) = isolated_partial_report {
        let failed_comps: Vec<Json> = iso
            .outcomes
            .iter()
            .filter(|o| !o.previewable)
            .map(|o| Json::str(o.component.as_str()))
            .collect();
        let unaffected_comps: Vec<Json> = iso
            .outcomes
            .iter()
            .filter(|o| o.previewable)
            .map(|o| Json::str(o.component.as_str()))
            .collect();
        let skipped_comps: Vec<Json> = iso
            .outcomes
            .iter()
            .filter(|o| !o.skipped_due_to.is_empty())
            .map(|o| {
                Json::object([
                    ("component", Json::str(o.component.as_str())),
                    (
                        "skipped_due_to",
                        Json::Array(
                            o.skipped_due_to
                                .iter()
                                .map(|d| Json::str(d.as_str()))
                                .collect(),
                        ),
                    ),
                ])
            })
            .collect();
        fields.push((
            "partial_report",
            Json::object([
                ("build_state", Json::str("PREVIEW_ONLY")),
                ("release_eligible", Json::bool(false)),
                ("failed_components", Json::Array(failed_comps)),
                ("unaffected_components", Json::Array(unaffected_comps)),
                ("skipped_due_to", Json::Array(skipped_comps)),
            ]),
        ));
    }
    let data = Json::object(fields);

    let any_trunc = trunc.truncated || tui_trunc || svg_trunc;
    let final_trunc = TruncationMeta {
        truncated: any_trunc,
        reason: trunc
            .reason
            .or(if any_trunc { Some("max_bytes") } else { None }),
        ..trunc
    };
    Ok(MethodOutput {
        schema: PREVIEW_SCHEMA_V1,
        data,
        snapshot: snap.snapshot_meta(&scope_key),
        truncation: Some(final_trunc),
    })
}

/// Materializes a secret-filtered, clean copy of `snap` (+ optional `changed_files`
/// overlay) into `dest_root` without touching the real workspace directory on disk.
fn materialize_clean_mirror(
    snap: &WorkspaceSnapshot,
    changed_files: &BTreeMap<String, Option<String>>,
    dest_root: &Path,
) -> Result<(), AgentError> {
    if let Some(m) = &snap.manifest {
        let mp = dest_root.join(&m.path);
        if let Some(parent) = mp.parent() {
            fs::create_dir_all(parent).map_err(|e| {
                AgentError::new(ErrorCode::BuildFailed, format!("mirror mkdir failed: {e}"))
            })?;
        }
        if let Ok(orig_text) = fs::read_to_string(m.root_dir.join(&m.path)) {
            fs::write(&mp, orig_text).map_err(|e| {
                AgentError::new(
                    ErrorCode::BuildFailed,
                    format!("mirror manifest write failed: {e}"),
                )
            })?;
        }
    }

    let mut written: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    for f in &snap.files {
        if is_secret_path(&f.rel_path) {
            continue;
        }
        let dest = dest_root.join(&f.rel_path);
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent).map_err(|e| {
                AgentError::new(
                    ErrorCode::BuildFailed,
                    format!("mirror src mkdir failed: {e}"),
                )
            })?;
        }
        fs::write(&dest, &f.content).map_err(|e| {
            AgentError::new(
                ErrorCode::BuildFailed,
                format!("mirror src write failed: {e}"),
            )
        })?;
        written.insert(f.rel_path.clone());
    }
    for (rel, ov) in changed_files {
        if is_secret_path(rel) || written.contains(rel) {
            continue;
        }
        if let Some(content) = ov {
            let dest = dest_root.join(rel);
            if let Some(parent) = dest.parent() {
                let _ = fs::create_dir_all(parent);
            }
            let _ = fs::write(&dest, content);
        }
    }
    Ok(())
}

fn resolve_targets_readonly(
    system: &System,
    select: &TargetSelect,
) -> Result<Vec<nexa_build::units::BuildTarget>, AgentError> {
    let graph = &system.project.graph;
    let root_pkg = &graph.packages[graph.root];
    let mut list = Vec::new();
    let has_lib = root_pkg.manifest.lib.is_some();
    let has_bins = !root_pkg.manifest.bins.is_empty();

    if let Some(lib) = &root_pkg.manifest.lib {
        let abs = root_pkg.root.join(&lib.path);
        list.push(nexa_build::units::BuildTarget {
            kind: nexa_build::units::TargetKind::Lib,
            name: lib.name.clone(),
            root_file: abs,
            decl: lib.clone(),
        });
    }
    for bin in &root_pkg.manifest.bins {
        let abs = root_pkg.root.join(&bin.path);
        list.push(nexa_build::units::BuildTarget {
            kind: nexa_build::units::TargetKind::Bin,
            name: bin.name.clone(),
            root_file: abs,
            decl: bin.clone(),
        });
    }
    if !has_lib && !has_bins {
        return Err(AgentError::new(
            ErrorCode::BuildFailed,
            "manifest declares no library or binary targets",
        ));
    }
    let selected: Vec<_> = match select {
        TargetSelect::Default => list,
        TargetSelect::Lib => list
            .into_iter()
            .filter(|t| t.kind == nexa_build::units::TargetKind::Lib)
            .collect(),
        TargetSelect::Bin(name) => list
            .into_iter()
            .filter(|t| t.kind == nexa_build::units::TargetKind::Bin && &t.name == name)
            .collect(),
    };
    if selected.is_empty() {
        return Err(AgentError::invalid_params(format!(
            "no matching target found for `{select:?}`"
        )));
    }
    Ok(selected)
}

fn select_for_target(t: &nexa_build::units::BuildTarget) -> TargetSelect {
    match t.kind {
        nexa_build::units::TargetKind::Lib => TargetSelect::Lib,
        nexa_build::units::TargetKind::Bin => TargetSelect::Bin(t.name.clone()),
    }
}

fn parse_target_select(raw: Option<&str>) -> TargetSelect {
    match raw {
        None | Some("") => TargetSelect::Default,
        Some("lib") => TargetSelect::Lib,
        Some(s) => {
            if let Some(name) = s.strip_prefix("bin:") {
                TargetSelect::Bin(name.to_string())
            } else if let Some(name) = s.strip_prefix("lib:") {
                let _ = name;
                TargetSelect::Lib
            } else {
                TargetSelect::Bin(s.to_string())
            }
        }
    }
}

fn parse_emit_request(raw: Option<&str>) -> Result<EmitRequest, AgentError> {
    match raw {
        None | Some("bin" | "executable") => Ok(EmitRequest::Artifact(ArtifactKind::Executable)),
        Some("staticlib") => Ok(EmitRequest::Artifact(ArtifactKind::StaticLib)),
        Some("dylib") => Ok(EmitRequest::Artifact(ArtifactKind::SharedLib)),
        Some("obj") => Ok(EmitRequest::Artifact(ArtifactKind::Object)),
        Some("c") => Ok(EmitRequest::C),
        Some("hir") => Ok(EmitRequest::Hir),
        Some("mir") => Ok(EmitRequest::Mir),
        Some(other) => Err(AgentError::invalid_params(format!(
            "invalid `emit` `{other}` (expected `bin`, `obj`, `staticlib`, or `dylib`)"
        ))),
    }
}

fn artifact_kind_str(emit: &EmitRequest) -> &'static str {
    match emit {
        EmitRequest::Artifact(ArtifactKind::Executable) => "executable",
        EmitRequest::Artifact(ArtifactKind::StaticLib) => "staticlib",
        EmitRequest::Artifact(ArtifactKind::SharedLib) => "dylib",
        EmitRequest::Artifact(ArtifactKind::Object) => "object",
        EmitRequest::C => "c",
        EmitRequest::Hir => "hir",
        EmitRequest::Mir => "mir",
        EmitRequest::Check => "check",
    }
}

fn parse_surface(raw: Option<&str>) -> Result<Option<nexa_ast::Surface>, AgentError> {
    match raw {
        None => Ok(None),
        Some("compact") => Ok(Some(nexa_ast::Surface::Compact)),
        Some("pro") => Ok(Some(nexa_ast::Surface::Pro)),
        Some("mixed") => Ok(Some(nexa_ast::Surface::Mixed)),
        Some(other) => Err(AgentError::invalid_params(format!(
            "invalid `surface` `{other}` (expected `compact`, `pro`, or `mixed`)"
        ))),
    }
}

fn compile_failure_to_error(
    failure: CompileFailure,
    snap: &WorkspaceSnapshot,
    budget: Budget,
) -> AgentError {
    let mut diag_jsons = Vec::new();
    collect_compile_failure_diags(failure, snap, &mut diag_jsons);
    let scope = format!("build/incremental:fail:{}", snap.workspace_digest);
    let (kept, _) = truncate_json_array(
        diag_jsons,
        ArrayBudgetSpec {
            item_limit: budget.effective_item_limit(100, 256),
            cursor_offset: 0,
            cursor_scope: &scope,
            max_bytes: budget.effective_max_bytes(),
            envelope_overhead_bytes: 512,
            base_data_overhead_bytes: 256,
            refinement_hint: "check reported build diagnostics",
        },
    );
    AgentError::build_failed("compilation failed during build/incremental")
        .with_details(Json::object([("diagnostics", Json::Array(kept))]))
}

fn collect_compile_failure_diags(
    failure: CompileFailure,
    snap: &WorkspaceSnapshot,
    out: &mut Vec<Json>,
) {
    match failure {
        CompileFailure::Build(errs) => {
            for e in errs {
                out.push(Json::object([
                    ("code", Json::str(e.code)),
                    ("message", Json::str(e.message.as_str())),
                    ("repair_tier", Json::str("T0")),
                    ("schema_version", Json::uint(1)),
                    ("severity", Json::str("error")),
                    ("stage", Json::str("build")),
                    ("span", Json::Null),
                ]));
            }
        }
        CompileFailure::Diagnostics {
            diagnostics,
            sources,
        } => {
            for d in diagnostics.as_slice() {
                let collected = normalize_diag(d, &sources, snap);
                out.push(collected_diag_to_json(&collected, &sources));
            }
        }
    }
}

/// Collects strictly read-only bounded NACR Stage A/B repair suggestions for
/// `build/incremental(repair="suggest")` (`AGENT_API.md` §4.7, `RECOVERY_ENGINE.md` §2–§3).
fn collect_repair_suggestions(
    snap: &WorkspaceSnapshot,
    surface_override: Option<nexa_ast::Surface>,
    budget: &Budget,
) -> Vec<Json> {
    let limit = budget.effective_item_limit(32, 128);
    let surface = surface_override.unwrap_or(nexa_ast::Surface::Mixed);
    let mut out = Vec::new();

    for f in &snap.files {
        if out.len() >= limit || is_secret_path(&f.rel_path) {
            break;
        }
        let has_parse = snap.programs.get(&f.file_id).is_some_and(|p| p.recovered);
        if has_parse {
            let sa = nexa_recovery::analyze_syntax_recovery(&f.content, surface);
            for prop in sa
                .t1_proposals
                .iter()
                .chain(sa.t0_hints.iter())
                .chain(sa.security_blocked_proposals.iter())
            {
                if out.len() >= limit {
                    break;
                }
                out.push(Json::object([
                    (
                        "auto_applicable",
                        Json::bool(prop.auto_applicable && !prop.security_blocked),
                    ),
                    ("confidence", Json::int((prop.confidence * 100.0) as i64)),
                    (
                        "diagnostic_codes",
                        Json::Array(
                            prop.diagnostic_codes
                                .iter()
                                .map(|c| Json::str(c.as_str()))
                                .collect(),
                        ),
                    ),
                    ("path", Json::str(f.rel_path.as_str())),
                    ("range_end_byte", Json::uint(prop.end_byte as u64)),
                    ("range_start_byte", Json::uint(prop.start_byte as u64)),
                    ("reason", Json::str(prop.reason.as_str())),
                    ("rule_id", Json::str(prop.rule_id.as_str())),
                    ("security_blocked", Json::bool(prop.security_blocked)),
                    ("stage", Json::str(prop.stage.as_str())),
                    ("tier", Json::str(prop.tier.as_str())),
                ]));
            }
        }
        if let Some(analysis) = &snap.analysis {
            let file_diags: Vec<nexa_diag::Diagnostic> = analysis
                .diagnostics
                .as_slice()
                .iter()
                .filter(|d| d.primary_span.is_some_and(|sp| sp.file == f.file_id))
                .cloned()
                .collect();
            if !file_diags.is_empty() {
                let mut diag_bag = nexa_diag::Diagnostics::new();
                for d in file_diags {
                    diag_bag.push(d);
                }
                let sema_an =
                    nexa_recovery::suggest_from_diagnostics(&f.rel_path, &f.content, &diag_bag);
                for sug in sema_an
                    .t2_suggestions
                    .iter()
                    .chain(sema_an.t3_blocked.iter())
                {
                    if out.len() >= limit {
                        break;
                    }
                    out.push(Json::object([
                        ("apply_blocked", Json::bool(sug.apply_blocked)),
                        ("auto_applicable", Json::bool(false)),
                        (
                            ("blocked_code"),
                            sug.blocked_code.as_deref().map_or(Json::Null, Json::str),
                        ),
                        ("diagnostic_code", Json::str(sug.diagnostic_code.as_str())),
                        ("path", Json::str(f.rel_path.as_str())),
                        ("reason", Json::str(sug.reason.as_str())),
                        ("rule_id", Json::str(sug.rule_id.as_str())),
                        ("stage", Json::str(sug.stage.as_str())),
                        ("tier", Json::str(sug.tier.as_str())),
                    ]));
                }
            }
        }
    }
    out
}

fn bound_collected_diags(
    diags: &[crate::diagnostics::CollectedDiag],
    snap: &WorkspaceSnapshot,
    scope_key: &str,
    budget: &Budget,
) -> (Vec<Json>, TruncationMeta) {
    let all_jsons: Vec<Json> = diags
        .iter()
        .map(|d| collected_diag_to_json(d, &snap.source_map))
        .collect();
    let item_limit = budget.effective_item_limit(100, 512);
    truncate_json_array(
        all_jsons,
        ArrayBudgetSpec {
            item_limit,
            cursor_offset: 0,
            cursor_scope: scope_key,
            max_bytes: budget.effective_max_bytes(),
            envelope_overhead_bytes: 512,
            base_data_overhead_bytes: 256,
            refinement_hint: "use diag/summary to aggregate diagnostics by code",
        },
    )
}

fn parse_harness_output(
    stdout: &str,
    stderr: &str,
    status_ok: bool,
    expected: &[nexa_build::harness::TestCase],
) -> Vec<Json> {
    let mut seen_names: BTreeMap<String, (bool, Option<String>)> = BTreeMap::new();
    let mut failed_lines: Vec<String> = Vec::new();
    for line in stdout.lines() {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix("test ") {
            if let Some((name, outcome)) = rest.rsplit_once(" ... ") {
                let name = name.trim().to_string();
                let out = outcome.trim();
                if out == "ok" {
                    seen_names.insert(name, (true, None));
                } else if out.starts_with("FAILED") {
                    seen_names.insert(name, (false, Some(out.to_string())));
                }
            }
        } else if t.contains("FAILED") || t.contains("panicked") {
            failed_lines.push(redact_secrets_text(t));
        }
    }

    let mut cases = Vec::new();
    let mut matched_any = false;
    for tc in expected {
        let qname = tc.qualified_name();
        let short = &tc.name;
        let matched = seen_names
            .get(&qname)
            .or_else(|| seen_names.get(short.as_str()))
            .or_else(|| {
                seen_names
                    .iter()
                    .find(|(k, _)| k.ends_with(&qname) || qname.ends_with(k.as_str()))
                    .map(|(_, v)| v)
            });
        let (status_s, excerpt) = match matched {
            Some((true, _)) => {
                matched_any = true;
                ("ok", None)
            }
            Some((false, msg)) => {
                matched_any = true;
                ("failed", msg.clone())
            }
            None => {
                if !status_ok {
                    let err_excerpt = if !stderr.trim().is_empty() {
                        Some(bound_str(&redact_secrets_text(stderr.trim()), 512))
                    } else if !failed_lines.is_empty() {
                        Some(bound_str(&failed_lines.join("\n"), 512))
                    } else {
                        Some("test harness exited with non-zero status".to_string())
                    };
                    ("failed", err_excerpt)
                } else {
                    ("not_run", None)
                }
            }
        };
        cases.push(Json::object([
            ("duration_ms", Json::Null),
            ("failure_excerpt", excerpt.map_or(Json::Null, Json::str)),
            ("module_path", Json::str(tc.module_path.join("::"))),
            ("name", Json::str(qname)),
            ("status", Json::str(status_s)),
        ]));
    }

    if !matched_any && cases.is_empty() {
        // Fallback if stdout had direct `test <name> ... ok` lines without TestCase metadata.
        for (name, (ok, err)) in seen_names {
            cases.push(Json::object([
                ("duration_ms", Json::Null),
                ("failure_excerpt", err.map_or(Json::Null, Json::str)),
                ("module_path", Json::str("")),
                ("name", Json::str(name)),
                ("status", Json::str(if ok { "ok" } else { "failed" })),
            ]));
        }
    }
    cases
}

fn resolve_preview_source(
    boundary: &WorkspaceBoundary,
    snap: &WorkspaceSnapshot,
    params: &BTreeMap<String, Json>,
) -> Result<(String, String), AgentError> {
    if let Some(Json::Str(p)) = params.get("path") {
        let (abs, rel) = boundary.resolve_non_secret_path(p)?;
        if let Some(f) = snap.file_by_path(&rel) {
            return Ok((rel, f.content.clone()));
        }
        let text = fs::read_to_string(&abs).map_err(|e| {
            AgentError::invalid_params(format!("cannot read preview source `{rel}`: {e}"))
        })?;
        return Ok((rel, text));
    }
    // Auto-pick first `.nx` file containing a `component` declaration.
    for f in &snap.files {
        if f.content.contains("component ") {
            return Ok((f.rel_path.clone(), f.content.clone()));
        }
    }
    if let Some(first) = snap.files.first() {
        return Ok((first.rel_path.clone(), first.content.clone()));
    }
    Err(AgentError::invalid_params(
        "preview/request requires a `.nx` source file (`path` or `changed_files`)",
    ))
}

fn parse_viewport_param(params: &BTreeMap<String, Json>) -> Result<svg::ViewportSpec, AgentError> {
    if let Some(Json::Str(dev)) = params.get("device") {
        return svg::parse_viewport(dev)
            .map_err(|e| AgentError::invalid_params(format!("invalid `device` `{dev}`: {e}")));
    }
    if let Some(Json::Object(obj)) = params.get("viewport") {
        let w = obj
            .get("width")
            .and_then(Json::as_u64)
            .ok_or_else(|| AgentError::invalid_params("`viewport.width` must be an integer"))?;
        let h = obj
            .get("height")
            .and_then(Json::as_u64)
            .ok_or_else(|| AgentError::invalid_params("`viewport.height` must be an integer"))?;
        let spec = format!("{w}x{h}");
        return svg::parse_viewport(&spec)
            .map_err(|e| AgentError::invalid_params(format!("invalid `viewport`: {e}")));
    }
    Ok(svg::ViewportSpec {
        width_dp: 360,
        height_dp: 640,
    })
}

fn parse_props_param(raw: Option<&Json>) -> Result<Vec<(String, nexa_http::Value)>, AgentError> {
    let Some(val) = raw else {
        return Ok(Vec::new());
    };
    if val.is_null() {
        return Ok(Vec::new());
    }
    let Json::Object(map) = val else {
        return Err(AgentError::invalid_params("`props` must be a JSON object"));
    };
    let mut out = Vec::with_capacity(map.len());
    for (k, v) in map {
        out.push((k.clone(), json_to_http_value(v)?));
    }
    Ok(out)
}

fn parse_events_param(raw: Option<&Json>) -> Result<Vec<(String, UiContext)>, AgentError> {
    let Some(val) = raw else {
        return Ok(Vec::new());
    };
    if val.is_null() {
        return Ok(Vec::new());
    }
    let Json::Array(arr) = val else {
        return Err(AgentError::invalid_params(
            "`events` must be an array of strings",
        ));
    };
    let mut out = Vec::new();
    for item in arr {
        let s = item
            .as_str()
            .ok_or_else(|| AgentError::invalid_params("`events` entries must be strings"))?;
        let (kind, path) = s.split_once('@').unwrap_or((s, ""));
        let mut target = UiContext::root();
        for seg in path.split(',').filter(|x| !x.is_empty()) {
            let (slot_s, key_s) = seg.split_once(':').unwrap_or((seg, "-"));
            let slot: u64 = slot_s.parse().map_err(|_| {
                AgentError::invalid_params(format!("invalid event slot `{slot_s}` in `{s}`"))
            })?;
            let key = if key_s == "-" {
                UiKey::none()
            } else if let Some(idx) = key_s.strip_prefix('i') {
                UiKey::index(idx.parse::<u64>().map_err(|_| {
                    AgentError::invalid_params(format!("invalid event key `{key_s}` in `{s}`"))
                })?)
            } else if let Some(n) = key_s.strip_prefix('n') {
                UiKey::from_i64(n.parse::<i64>().map_err(|_| {
                    AgentError::invalid_params(format!("invalid event key `{key_s}` in `{s}`"))
                })?)
            } else if let Some(text) = key_s.strip_prefix('s') {
                UiKey::from_str(text)
            } else {
                return Err(AgentError::invalid_params(format!(
                    "invalid event key `{key_s}` in `{s}`"
                )));
            };
            target = target.child(slot, key);
        }
        out.push((kind.to_string(), target));
    }
    Ok(out)
}

fn json_to_http_value(v: &Json) -> Result<nexa_http::Value, AgentError> {
    let s = v.to_canonical_string();
    nexa_http::Value::parse(&s)
        .map_err(|e| AgentError::invalid_params(format!("invalid prop value: {e}")))
}

fn http_value_to_json(v: &nexa_http::Value) -> Json {
    let s = v.to_json_string();
    Json::parse_str(&s).unwrap_or(Json::Null)
}

fn build_redacted_inspector_json(component: &str, slots: &[(String, String)]) -> Json {
    Json::object([
        ("component", Json::str(component)),
        ("redacted", Json::bool(true)),
        ("schema", Json::str("nexa.ui.state-inspector/v1")),
        (
            ("state_slots"),
            Json::Array(
                slots
                    .iter()
                    .map(|(n, t)| {
                        Json::object([
                            ("name", Json::str(n.as_str())),
                            ("redacted", Json::bool(true)),
                            ("type", Json::str(t.as_str())),
                        ])
                    })
                    .collect(),
            ),
        ),
    ])
}

fn redact_inspector_json(raw: Json, component: &str) -> Json {
    match raw {
        Json::Object(mut map) => {
            map.insert("redacted".to_string(), Json::Bool(true));
            map.entry("schema".to_string())
                .or_insert_with(|| Json::str("nexa.ui.state-inspector/v1"));
            map.entry("component".to_string())
                .or_insert_with(|| Json::str(component));
            // Redact secret-named state slot values per `STATE_MODEL.md §15`.
            if let Some(Json::Array(nodes)) = map.get_mut("nodes") {
                for node in nodes {
                    if let Json::Object(nobj) = node
                        && let Some(Json::Array(slots)) = nobj.get_mut("state")
                    {
                        for slot in slots {
                            if let Json::Object(sobj) = slot {
                                let name_is_secret = sobj
                                    .get("name")
                                    .and_then(Json::as_str)
                                    .is_some_and(is_secret_identifier);
                                if name_is_secret {
                                    sobj.insert("value".to_string(), Json::str("[REDACTED]"));
                                    sobj.insert("redacted".to_string(), Json::Bool(true));
                                }
                            }
                        }
                    }
                }
            }
            Json::Object(map)
        }
        other => other,
    }
}

fn is_secret_identifier(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    [
        "secret",
        "token",
        "password",
        "passwd",
        "apikey",
        "api_key",
        "private_key",
    ]
    .iter()
    .any(|k| lower.contains(k))
}

fn redact_secrets_text(text: &str) -> String {
    crate::security::redact_secrets_text(text)
}

fn open_questions_json() -> Json {
    Json::Array(vec![
        Json::str("OQ-UI-22"),
        Json::str("OQ-UI-23"),
        Json::str("OQ-PRV-01"),
        Json::str("OQ-PRV-02"),
        Json::str("OQ-PRV-03"),
        Json::str("OQ-PRV-04"),
    ])
}

fn bound_text_to_lines(text: &str, max_bytes: usize) -> (String, bool) {
    if text.len() <= max_bytes {
        return (text.to_string(), false);
    }
    let mut out = String::new();
    for line in text.lines() {
        let needed = line.len() + usize::from(!out.is_empty());
        if out.len() + needed > max_bytes {
            break;
        }
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(line);
    }
    (out, true)
}

fn bound_str(s: &str, max_bytes: usize) -> String {
    if s.len() <= max_bytes {
        return s.to_string();
    }
    let mut end = max_bytes;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    s[..end].to_string()
}

fn opt_str(params: &BTreeMap<String, Json>, key: &str) -> Result<Option<String>, AgentError> {
    match params.get(key) {
        None | Some(Json::Null) => Ok(None),
        Some(Json::Str(s)) => Ok(Some(s.clone())),
        Some(_) => Err(AgentError::invalid_params(format!(
            "`{key}` must be a string when present"
        ))),
    }
}

fn opt_bool(params: &BTreeMap<String, Json>, key: &str, default: bool) -> Result<bool, AgentError> {
    match params.get(key) {
        None | Some(Json::Null) => Ok(default),
        Some(Json::Bool(b)) => Ok(*b),
        Some(_) => Err(AgentError::invalid_params(format!(
            "`{key}` must be a boolean when present"
        ))),
    }
}

fn opt_u32(params: &BTreeMap<String, Json>, key: &str) -> Result<Option<u32>, AgentError> {
    match params.get(key) {
        None | Some(Json::Null) => Ok(None),
        Some(v) => {
            let n = v.as_u64().ok_or_else(|| {
                AgentError::invalid_params(format!("`{key}` must be a non-negative integer"))
            })?;
            u32::try_from(n)
                .map(Some)
                .map_err(|_| AgentError::invalid_params(format!("`{key}` exceeds u32 range")))
        }
    }
}

fn opt_u64(params: &BTreeMap<String, Json>, key: &str) -> Result<Option<u64>, AgentError> {
    match params.get(key) {
        None | Some(Json::Null) => Ok(None),
        Some(v) => v.as_u64().map(Some).ok_or_else(|| {
            AgentError::invalid_params(format!("`{key}` must be a non-negative integer"))
        }),
    }
}

fn opt_str_vec(params: &BTreeMap<String, Json>, key: &str) -> Result<Vec<String>, AgentError> {
    match params.get(key) {
        None | Some(Json::Null) => Ok(Vec::new()),
        Some(Json::Array(arr)) => {
            let mut out = Vec::with_capacity(arr.len());
            for v in arr {
                let s = v.as_str().ok_or_else(|| {
                    AgentError::invalid_params(format!("`{key}` elements must be strings"))
                })?;
                out.push(s.to_string());
            }
            Ok(out)
        }
        Some(Json::Str(s)) => Ok(vec![s.clone()]),
        Some(_) => Err(AgentError::invalid_params(format!(
            "`{key}` must be a string or array of strings"
        ))),
    }
}
