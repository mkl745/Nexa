//! Read-only workspace loader, in-memory `changed_files` overlay, authoritative
//! UTF-8 span projection, and unified AST + semantic symbol index
//! (`AGENT_API.md` §4.1–§4.5, §5.1).
//!
//! Strictly read-only: NEVER writes `nexa.lock`, NEVER modifies user source
//! files on disk, and NEVER mutates frozen compiler crates.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use nexa_ast::{
    Attribute, AttributeArgument, AttributeValue, ComponentBody, ComponentMember, EnumDecl,
    ExternBlock, Function, GenericParam, ImplDecl, ImplItem, Item, ItemKind, ParamMode, Pattern,
    Program, PropMode, StructDecl, Surface, TraitDecl, TraitItem, Type, TypeKind, UseDecl,
    ViewBlock, ViewEntry, ViewNode, Visibility,
};
use nexa_build::manifest::{Manifest, TargetDecl, parse_manifest};
use nexa_build::units::{BuildTarget, TargetKind};
use nexa_build::{LockDrift, check_drift};
use nexa_diag::{Diagnostic, Diagnostics};
use nexa_nidl::{Loaded as NidlFile, load as load_nidl};
use nexa_parser::parse as parse_program;
use nexa_sema::cfg::CfgEnv;
use nexa_sema::model::{
    DefInfo, FnSig, ImplInfo, NominalKind, SemanticModel, SourceUnit, TraitInfo,
};
use nexa_sema::symbols::{SymbolId, SymbolKind};
use nexa_sema::types::{DefId, RefMode, Ty, TyId, TypeInterner};
use nexa_sema::{AnalysisConfig, AnalysisOutput, analyze_full_with_config};
use nexa_source::{FileId, SourceFile, SourceMap, Span};

use crate::error::AgentError;
use crate::json::Json;
use crate::protocol::SnapshotMeta;
use crate::security::{
    REDACTED_PLACEHOLDER, WorkspaceBoundary, is_secret_path, normalize_rel_posix,
    redact_secrets_text,
};

/// Authoritative UTF-8 source span DTO (`AGENT_API.md` §3.1).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SpanDto {
    /// `SourceMap` file identifier.
    pub file_id: u32,
    /// Workspace-relative POSIX path.
    pub path: String,
    /// Inclusive UTF-8 start byte offset.
    pub start_byte: u32,
    /// Exclusive UTF-8 end byte offset.
    pub end_byte: u32,
    /// 1-based start line.
    pub line: u32,
    /// 1-based start Unicode scalar column.
    pub column: u32,
    /// 1-based end line.
    pub end_line: u32,
    /// 1-based end Unicode scalar column.
    pub end_column: u32,
}

impl SpanDto {
    /// Serializes to the normative JSON `Span` structure.
    #[must_use]
    pub fn to_json(&self) -> Json {
        Json::object([
            ("column", Json::uint(self.column as u64)),
            ("end_byte", Json::uint(self.end_byte as u64)),
            ("end_column", Json::uint(self.end_column as u64)),
            ("end_line", Json::uint(self.end_line as u64)),
            ("file_id", Json::uint(self.file_id as u64)),
            ("line", Json::uint(self.line as u64)),
            ("path", Json::str(self.path.as_str())),
            ("start_byte", Json::uint(self.start_byte as u64)),
        ])
    }
}

/// One loaded source file in the workspace snapshot.
#[derive(Clone, Debug)]
pub struct LoadedSourceFile {
    /// `SourceMap` file identifier.
    pub file_id: FileId,
    /// Workspace-relative POSIX path.
    pub rel_path: String,
    /// Raw UTF-8 source text (from disk or in-memory overlay).
    pub content: String,
    /// Whether this content came from an in-memory `changed_files` overlay.
    pub from_overlay: bool,
    /// SHA-256 hex of `content`.
    pub sha256: String,
    /// Detected surface hint (`"pro"`, `"compact"`, or `"mixed"`).
    pub surface_hint: String,
    /// Module path prefix (e.g. `["app"]` or `["src"]`).
    pub module_path: String,
}

/// Manifest summary extracted read-only from `nexa.toml`.
#[derive(Clone, Debug)]
pub struct ManifestSummary {
    /// Workspace-relative path to manifest (`"nexa.toml"`).
    pub path: String,
    /// Package name.
    pub package: String,
    /// Package version.
    pub version: String,
    /// Language edition.
    pub edition: String,
    /// Runtime profile (`"core"` | `"server"` | ...).
    pub runtime_profile: String,
    /// Declared surfaces.
    pub surfaces: Vec<String>,
    /// Manifest root directory (canonical).
    pub root_dir: std::path::PathBuf,
    /// Parsed `nexa-build` manifest (kept for `deps/graph`, `compat/check`, `build/incremental`).
    pub manifest: Manifest,
}

/// One declared parameter or field entry in a symbol's structured signature.
#[derive(Clone, Debug)]
pub struct ParamSummary {
    pub name: String,
    pub mode: Option<String>,
    pub ty: String,
    pub is_receiver: bool,
}

/// One struct field DTO.
#[derive(Clone, Debug)]
pub struct FieldSummary {
    pub name: String,
    pub ty: String,
    pub visibility: String,
    pub span: SpanDto,
}

/// One enum variant DTO.
#[derive(Clone, Debug)]
pub struct VariantSummary {
    pub name: String,
    pub tuple_fields: Vec<String>,
    pub record_fields: Vec<FieldSummary>,
    pub span: SpanDto,
}

/// One trait or inherent method DTO.
#[derive(Clone, Debug)]
pub struct MethodSummary {
    pub name: String,
    pub signature_pro: String,
    pub span: SpanDto,
}

/// One component prop DTO.
#[derive(Clone, Debug)]
pub struct ComponentPropSummary {
    pub name: String,
    pub mode: String,
    pub ty: String,
    pub span: SpanDto,
}

/// One UI state slot DTO.
#[derive(Clone, Debug)]
pub struct StateSlotSummary {
    pub name: String,
    pub ty: String,
}

/// Unified indexed declaration across AST + `SemanticModel`.
#[derive(Clone, Debug)]
pub struct SymbolEntry {
    /// Deterministic ID `sym:<qualified_name>@<path>:<start_byte>`.
    pub symbol_id: String,
    /// Simple declared identifier.
    pub name: String,
    /// Canonical qualified name (`module::name` or `Type::method`).
    pub qualified_name: String,
    /// Module path string (e.g. `"math"` or `""`).
    pub module_path: String,
    /// Workspace-relative POSIX path.
    pub file_path: String,
    /// Declaration kind (`function`, `struct`, `enum`, `trait`, `impl`, `method`,
    /// `type_alias`, `const`, `module`, `extern_fn`, `component`).
    pub kind: String,
    /// `"pub"` or `"private"`.
    pub visibility: String,
    /// Full declaration span.
    pub span: SpanDto,
    /// Best name-level span (falls back to start of declaration).
    pub name_span: SpanDto,
    /// Canonical Pro-notation signature (with explicit ownership modes).
    pub signature_pro: String,
    /// Structured AST/semantic signature JSON.
    pub signature_ast: Json,
    /// Rendered attributes (`#[derive(Copy)]`, etc.).
    pub attributes: Vec<String>,
    /// Extracted preceding doc comment text, if present.
    pub doc_comment: Option<String>,
    /// SHA-256 of canonical signature + visibility + attributes.
    pub signature_sha256: String,
    /// SHA-256 of full declaration source slice.
    pub body_sha256: String,
    /// Redacted source slice of this symbol's declaration (used only when
    /// `include_body: true` on `symbol/inspect`).
    pub source_slice: String,
    /// Direct identifiers / callee names referenced inside this symbol's body.
    pub callees: Vec<String>,
    /// Type names referenced in this symbol's signature/fields/params/return.
    pub related_types: Vec<String>,
    /// Child member names (fields, variants, methods, props, state slots).
    pub child_names: Vec<String>,
    /// Struct fields (when `kind == "struct"`).
    pub struct_fields: Vec<FieldSummary>,
    /// Enum variants (when `kind == "enum"`).
    pub enum_variants: Vec<VariantSummary>,
    /// Generic parameter spellings.
    pub generic_params: Vec<String>,
    /// Trait methods (when `kind == "trait"`).
    pub trait_methods: Vec<MethodSummary>,
    /// Component props (when `kind == "component"`).
    pub component_props: Vec<ComponentPropSummary>,
    /// Component state slots (when `kind == "component"`).
    pub component_state_slots: Vec<StateSlotSummary>,
    /// Frozen compiler-core gate flags relevant to this symbol.
    pub core_gate_flags: Vec<String>,
    /// True if `extern "C"` / FFI declaration.
    pub is_extern_c: bool,
    /// Semantic symbol ID when linked in `SemanticModel`.
    pub sema_symbol_id: Option<SymbolId>,
    /// Semantic nominal definition ID when struct/enum/trait.
    pub sema_def_id: Option<DefId>,
}

/// Parsed `use` import edge in a source file.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ImportEdge {
    pub file_path: String,
    pub module_path: String,
    pub target_path: String,
}

/// Complete read-only snapshot of a workspace (or virtual overlay).
#[derive(Clone, Debug)]
pub struct WorkspaceSnapshot {
    /// `"package"` or `"single_file"`.
    pub mode: String,
    /// Canonical boundary.
    pub workspace_root: String,
    /// Deterministic `sha256:<hex>` workspace digest (including overlays).
    pub workspace_digest: String,
    /// Optional manifest summary when in package mode.
    pub manifest: Option<ManifestSummary>,
    /// Resolved build targets (empty in single-file mode).
    pub targets: Vec<BuildTarget>,
    /// Declared and enabled features.
    pub declared_features: Vec<String>,
    pub enabled_features: Vec<String>,
    /// Lockfile presence & drift status (read-only, NEVER modifies `nexa.lock`).
    pub lockfile_present: bool,
    pub lockfile_in_sync: bool,
    pub lockfile_drift: Vec<String>,
    /// Source map containing every loaded file.
    pub source_map: SourceMap,
    /// Loaded source file metadata indexed by `FileId`.
    pub files: Vec<LoadedSourceFile>,
    /// Parsed AST programs by `FileId`.
    pub programs: BTreeMap<FileId, Program>,
    /// Parse diagnostics (from `nexa-parser`).
    pub parse_diagnostics: Diagnostics,
    /// Semantic analysis output (if analysis ran).
    pub analysis: Option<AnalysisOutput>,
    /// Unified symbol index, deterministically sorted by `(file_path, span.start_byte, name)`.
    pub symbols: Vec<SymbolEntry>,
    /// Module import edges extracted from AST `UseDecl` and external `mod`.
    pub imports: Vec<ImportEdge>,
    /// Parsed NIDL files discovered in workspace (`.nidl`).
    pub nidl_files: Vec<(String, NidlFile)>,
    /// Raw source texts of discovered `.nidl` files keyed by workspace-relative path.
    pub nidl_texts: BTreeMap<String, String>,
    /// Whether any in-memory `changed_files` overlay was applied.
    pub has_overlay: bool,
}

impl WorkspaceSnapshot {
    /// Computes the `SnapshotMeta` envelope block for a specific query key.
    #[must_use]
    pub fn snapshot_meta(&self, query_key: &str) -> SnapshotMeta {
        let fp =
            nexa_codegen::sha256::hex(format!("{}:{query_key}", self.workspace_digest).as_bytes());
        SnapshotMeta {
            workspace_digest: self.workspace_digest.clone(),
            input_fingerprint: format!("sha256:{fp}"),
        }
    }

    /// Looks up a loaded file by its workspace-relative POSIX path.
    #[must_use]
    pub fn file_by_path(&self, rel_path: &str) -> Option<&LoadedSourceFile> {
        let norm = normalize_rel_posix(rel_path);
        self.files.iter().find(|f| f.rel_path == norm)
    }

    /// Looks up a loaded file by its `FileId`.
    #[must_use]
    pub fn file_by_id(&self, file_id: FileId) -> Option<&LoadedSourceFile> {
        self.files.iter().find(|f| f.file_id == file_id)
    }

    /// Creates a [`SpanDto`] for a `Span` using this snapshot's `SourceMap`.
    #[must_use]
    pub fn span_dto(&self, span: Span) -> SpanDto {
        let file = self
            .source_map
            .get(span.file)
            .expect("span file present in SourceMap");
        let rel_path = self
            .file_by_id(span.file)
            .map(|f| f.rel_path.clone())
            .unwrap_or_else(|| file.path().to_string_lossy().replace('\\', "/"));
        let lc = file.line_column(span.start.0);
        let end_lc = file.line_column(span.end.0);
        SpanDto {
            file_id: span.file.0,
            path: rel_path,
            start_byte: span.start.0,
            end_byte: span.end.0,
            line: lc.line,
            column: lc.column,
            end_line: end_lc.line,
            end_column: end_lc.column,
        }
    }

    /// Computes a compact deterministic fingerprint of every symbol in this
    /// snapshot (used by `symbols/changed` session cache).
    #[must_use]
    pub fn symbol_fingerprint_json(&self) -> Json {
        let syms: Vec<Json> = self
            .symbols
            .iter()
            .map(|s| {
                Json::object([
                    ("body_sha256", Json::str(s.body_sha256.as_str())),
                    ("kind", Json::str(s.kind.as_str())),
                    ("name", Json::str(s.name.as_str())),
                    ("qualified_name", Json::str(s.qualified_name.as_str())),
                    ("signature_pro", Json::str(s.signature_pro.as_str())),
                    ("signature_sha256", Json::str(s.signature_sha256.as_str())),
                    ("visibility", Json::str(s.visibility.as_str())),
                ])
            })
            .collect();
        Json::Array(syms)
    }
}

/// Options controlling read-only workspace loading.
#[derive(Clone, Debug, Default)]
pub struct LoadOptions {
    /// Optional path relative to workspace root (file or package dir).
    pub path: Option<String>,
    /// Optional target filter (e.g. `"bin:app"` or `"lib"`).
    pub target: Option<String>,
    /// Enabled feature names.
    pub features: Vec<String>,
    /// In-memory virtual file overlay: `Some(text)` replaces/adds, `None` deletes.
    pub changed_files: BTreeMap<String, Option<String>>,
    /// Whether to run `nexa-sema` semantic analysis (default `true`).
    pub run_sema: bool,
    /// Optional explicit surface override (`"compact" | "pro" | "mixed"`).
    pub surface: Option<String>,
}

impl LoadOptions {
    /// Creates default options (run sema enabled, no overlay).
    #[must_use]
    pub fn standard() -> Self {
        Self {
            path: None,
            target: None,
            features: Vec::new(),
            changed_files: BTreeMap::new(),
            run_sema: true,
            surface: None,
        }
    }
}

/// Parses `params.changed_files` (`[{ "path": "...", "content": "..." | null }]`
/// OR `{ "path": "..." | null }`) into a validated, boundary-checked overlay map.
pub fn parse_changed_files_param(
    boundary: &WorkspaceBoundary,
    raw: Option<&Json>,
) -> Result<BTreeMap<String, Option<String>>, AgentError> {
    let mut map = BTreeMap::new();
    let Some(val) = raw else {
        return Ok(map);
    };
    if val.is_null() {
        return Ok(map);
    }
    match val {
        Json::Object(obj) => {
            for (k, v) in obj {
                let (_, rel) = boundary.resolve_non_secret_path(k)?;
                match v {
                    Json::Null => {
                        map.insert(rel, None);
                    }
                    Json::Str(s) => {
                        map.insert(rel, Some(s.clone()));
                    }
                    _ => {
                        return Err(AgentError::invalid_params(format!(
                            "changed_files entry for `{k}` must be a string or null"
                        )));
                    }
                }
            }
        }
        Json::Array(arr) => {
            for item in arr {
                let obj = item.as_object().ok_or_else(|| {
                    AgentError::invalid_params(
                        "`changed_files` array elements must be objects with `path` and `content`",
                    )
                })?;
                let path_str = obj.get("path").and_then(Json::as_str).ok_or_else(|| {
                    AgentError::invalid_params("`changed_files` element missing string `path`")
                })?;
                let (_, rel) = boundary.resolve_non_secret_path(path_str)?;
                let content = match obj.get("content") {
                    None | Some(Json::Null) => None,
                    Some(Json::Str(s)) => Some(s.clone()),
                    Some(_) => {
                        return Err(AgentError::invalid_params(format!(
                            "`changed_files` entry `{path_str}` `content` must be a string or null"
                        )));
                    }
                };
                map.insert(rel, content);
            }
        }
        _ => {
            return Err(AgentError::invalid_params(
                "`changed_files` must be an array of {path, content} objects or a path->content/null map",
            ));
        }
    }
    Ok(map)
}

/// Computes a fast deterministic workspace digest for `agent/capabilities`.
#[must_use]
pub fn compute_lightweight_workspace_digest(boundary: &WorkspaceBoundary) -> String {
    let mut files: Vec<(String, Vec<u8>)> = Vec::new();
    collect_dir_files(boundary, boundary.root(), &mut files, 256, 256 * 1024);
    files.sort_by(|a, b| a.0.cmp(&b.0));
    let mut acc = nexa_codegen::sha256::Sha256::new();
    for (rel, bytes) in files {
        acc.update(rel.as_bytes());
        acc.update(&[0]);
        acc.update(nexa_codegen::sha256::hex(&bytes).as_bytes());
        acc.update(b"\n");
    }
    acc.finalize_hex()
}

fn collect_dir_files(
    boundary: &WorkspaceBoundary,
    dir: &Path,
    out: &mut Vec<(String, Vec<u8>)>,
    max_files: usize,
    max_file_bytes: usize,
) {
    if out.len() >= max_files {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<_> = entries.filter_map(Result::ok).map(|e| e.path()).collect();
    paths.sort();
    for path in paths {
        if out.len() >= max_files {
            return;
        }
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            continue;
        }
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if meta.is_dir() {
            if matches!(name, ".git" | "target" | ".nexa" | "node_modules") {
                continue;
            }
            collect_dir_files(boundary, &path, out, max_files, max_file_bytes);
        } else if meta.is_file() && meta.len() as usize <= max_file_bytes {
            let rel = boundary.rel_posix(&path);
            if is_secret_path(&rel) {
                continue;
            }
            if let Ok(bytes) = fs::read(&path) {
                out.push((rel, bytes));
            }
        }
    }
}

/// Loads a complete, strictly read-only workspace snapshot from `boundary`
/// honoring `opts.changed_files` in memory without touching disk.
pub fn load_workspace_snapshot(
    boundary: &WorkspaceBoundary,
    opts: &LoadOptions,
) -> Result<WorkspaceSnapshot, AgentError> {
    // Validate overlay paths against workspace boundary and secret denylist.
    let mut overlay: BTreeMap<String, Option<String>> = BTreeMap::new();
    for (raw_path, content) in &opts.changed_files {
        let (_, rel) = boundary.resolve_non_secret_path(raw_path)?;
        overlay.insert(rel, content.clone());
    }
    let has_overlay = !overlay.is_empty();

    // Resolve optional scope path (`opts.path`).
    let (scope_abs, scope_rel) = match opts.path.as_deref() {
        None | Some("") | Some(".") => (boundary.root().to_path_buf(), ".".to_string()),
        Some(p) => {
            let (abs, rel) = boundary.resolve_non_secret_path(p)?;
            (abs, rel)
        }
    };

    // Decide package mode vs single-file mode.
    let scope_is_file = scope_abs.is_file()
        || scope_rel.ends_with(".nx")
        || overlay.get(&scope_rel).is_some_and(Option::is_some);

    let (
        manifest_summary,
        targets,
        declared_features,
        enabled_features,
        lockfile_present,
        lockfile_in_sync,
        lockfile_drift,
        raw_sources,
        mode,
    ) = if !scope_is_file {
        let manifest_candidate = scope_abs.join("nexa.toml");
        let manifest_rel = boundary.rel_posix(&manifest_candidate);
        let manifest_text_opt: Option<String> = if let Some(ov) = overlay.get(&manifest_rel) {
            ov.clone()
        } else if manifest_candidate.is_file() {
            Some(fs::read_to_string(&manifest_candidate).map_err(|e| {
                AgentError::invalid_request(format!("cannot read `{manifest_rel}`: {e}"))
            })?)
        } else {
            None
        };

        if let Some(manifest_text) = manifest_text_opt {
            load_package_inputs(
                boundary,
                &scope_abs,
                &manifest_rel,
                &manifest_text,
                opts,
                &overlay,
            )?
        } else {
            let sources = load_directory_sources(boundary, &scope_abs, &overlay)?;
            (
                None,
                Vec::new(),
                Vec::new(),
                opts.features.clone(),
                false,
                true,
                Vec::new(),
                sources,
                "single_file".to_string(),
            )
        }
    } else {
        let sources = load_single_file_source(boundary, &scope_rel, &overlay)?;
        (
            None,
            Vec::new(),
            Vec::new(),
            opts.features.clone(),
            false,
            true,
            Vec::new(),
            sources,
            "single_file".to_string(),
        )
    };

    // Deterministically sort source files by workspace-relative POSIX path.
    let mut raw_sources = raw_sources;
    raw_sources.sort_by(|a, b| a.0.cmp(&b.0));
    raw_sources.dedup_by(|a, b| a.0 == b.0);

    // Compute deterministic workspace digest over manifest + all source files + NIDL files.
    let (nidl_files, nidl_texts) =
        discover_nidl_files(boundary, &scope_abs, scope_is_file, &overlay);
    let workspace_digest = compute_snapshot_digest(
        manifest_summary.as_ref(),
        &raw_sources,
        &nidl_files,
        &enabled_features,
        opts.surface.as_deref(),
    );

    // Populate SourceMap, lex, parse, and run semantic analysis in memory.
    let mut source_map = SourceMap::new();
    let mut files = Vec::new();
    let mut programs = BTreeMap::new();
    let mut parse_diagnostics = Diagnostics::new();
    let mut source_units_for_sema = Vec::new();

    let surface_override = parse_surface_opt(opts.surface.as_deref());
    let effective_surface = surface_override.unwrap_or(Surface::Mixed);

    for (rel_path, content, from_overlay, mod_segments) in &raw_sources {
        let file_id = source_map.add_file(rel_path.clone(), content.as_str());
        let sha256 = nexa_codegen::sha256::hex(content.as_bytes());
        let surface_hint = detect_surface_hint(content);
        let surface = effective_surface;

        let parsed = parse_program(file_id, content, surface);
        for d in parsed.diagnostics.as_slice() {
            parse_diagnostics.push(d.clone());
        }
        programs.insert(file_id, parsed.program.clone());
        source_units_for_sema.push(SourceUnit {
            module_path: mod_segments.clone(),
            file: file_id,
            program: parsed.program.clone(),
        });

        files.push(LoadedSourceFile {
            file_id,
            rel_path: rel_path.clone(),
            content: content.clone(),
            from_overlay: *from_overlay,
            sha256,
            surface_hint,
            module_path: mod_segments.join("::"),
        });
    }

    // Pre-load any overlaid external `mod foo;` targets in-memory so frozen
    // `nexa-sema::analyze_full_with_config` never reads stale disk content when
    // `changed_files` overrides a module file.
    if has_overlay {
        let known_paths: BTreeSet<Vec<String>> = source_units_for_sema
            .iter()
            .map(|u| u.module_path.clone())
            .collect();
        let mut extra_units = Vec::new();
        let unit_meta: Vec<(Vec<String>, PathBuf, Vec<Item>)> = source_units_for_sema
            .iter()
            .map(|u| {
                let dir = source_map
                    .get(u.file)
                    .and_then(|f| f.path().parent().map(Path::to_path_buf))
                    .unwrap_or_default();
                (u.module_path.clone(), dir, u.program.items.clone())
            })
            .collect();
        for (mod_path, dir, items) in &unit_meta {
            collect_overlay_external_mods(
                boundary,
                mod_path,
                dir,
                items,
                &overlay,
                &known_paths,
                &mut source_map,
                &mut files,
                &mut programs,
                &mut parse_diagnostics,
                &mut extra_units,
            );
        }
        source_units_for_sema.extend(extra_units);
    }

    // Run `nexa-sema` in memory if requested.
    let analysis = if opts.run_sema && !source_units_for_sema.is_empty() {
        let cfg = AnalysisConfig {
            cfg: CfgEnv::new("linux", "x86_64", enabled_features.clone()),
            strip_tests: false,
            packages: BTreeMap::new(),
        };
        let mut sema_sources = source_map.clone();
        Some(analyze_full_with_config(
            source_units_for_sema,
            &mut sema_sources,
            effective_surface,
            &cfg,
        ))
    } else {
        None
    };

    // Extract import edges from parsed programs.
    let imports = collect_import_edges(&files, &programs);

    // Build unified symbol index across all parsed programs (+ semantic model when present).
    let mut snapshot = WorkspaceSnapshot {
        mode,
        workspace_root: ".".to_string(),
        workspace_digest: format!("sha256:{workspace_digest}"),
        manifest: manifest_summary,
        targets,
        declared_features,
        enabled_features,
        lockfile_present,
        lockfile_in_sync,
        lockfile_drift,
        source_map,
        files,
        programs,
        parse_diagnostics,
        analysis,
        symbols: Vec::new(),
        imports,
        nidl_files,
        nidl_texts,
        has_overlay,
    };
    snapshot.symbols = build_symbol_index(&snapshot);
    Ok(snapshot)
}

fn parse_surface_opt(s: Option<&str>) -> Option<Surface> {
    match s {
        Some("compact") => Some(Surface::Compact),
        Some("pro") => Some(Surface::Pro),
        Some("mixed") => Some(Surface::Mixed),
        _ => None,
    }
}

fn detect_surface_hint(content: &str) -> String {
    // Heuristic surface hint purely for informational `project/discover` metadata.
    let has_pro = content.contains(": I32")
        || content.contains(": I64")
        || content.contains(": Bool")
        || content.contains(": String")
        || content.contains(": U32")
        || content.contains("borrow ")
        || content.contains("take ");
    let has_compact = content.contains("fn main() {") || content.contains("fn main() -> ");
    if has_pro && has_compact {
        "mixed".to_string()
    } else if has_pro {
        "pro".to_string()
    } else {
        "compact".to_string()
    }
}

type RawSourceEntry = (String, String, bool, Vec<String>);

#[allow(clippy::type_complexity)]
fn load_package_inputs(
    boundary: &WorkspaceBoundary,
    pkg_dir: &Path,
    manifest_rel: &str,
    manifest_text: &str,
    opts: &LoadOptions,
    overlay: &BTreeMap<String, Option<String>>,
) -> Result<
    (
        Option<ManifestSummary>,
        Vec<BuildTarget>,
        Vec<String>,
        Vec<String>,
        bool,
        bool,
        Vec<String>,
        Vec<RawSourceEntry>,
        String,
    ),
    AgentError,
> {
    let manifest = parse_manifest(Path::new(manifest_rel), manifest_text).map_err(|e| {
        AgentError::invalid_request(format!("invalid manifest `{manifest_rel}`: {}", e.message))
    })?;
    let declared_features: Vec<String> = manifest.features.keys().cloned().collect();
    let mut enabled_features = opts.features.clone();
    if enabled_features.is_empty() && manifest.features.contains_key("default") {
        enabled_features.push("default".to_string());
    }
    enabled_features.sort();
    enabled_features.dedup();

    let runtime_profile = manifest.runtime.as_str().to_string();
    let surfaces = match &manifest.surface {
        Some(s) => vec![s.clone()],
        None => vec!["mixed".to_string()],
    };

    let summary = ManifestSummary {
        path: manifest_rel.to_string(),
        package: manifest.name.clone(),
        version: manifest.version.clone(),
        edition: manifest.edition.clone(),
        runtime_profile,
        surfaces,
        root_dir: pkg_dir.to_path_buf(),
        manifest: manifest.clone(),
    };

    // Check lockfile strictly read-only (NEVER writes nexa.lock!).
    let lock_path = pkg_dir.join("nexa.lock");
    let lock_present = lock_path.is_file();
    let mut lock_in_sync = true;
    let mut lock_drift = Vec::new();
    if lock_present && let Ok(text) = fs::read_to_string(&lock_path) {
        match nexa_build::lockfile::parse_lockfile(&lock_path, &text) {
            Ok(lf) => {
                if let Ok(graph) = nexa_build::resolve_graph(
                    &pkg_dir.join("nexa.toml"),
                    &nexa_build::ResolveOptions::default(),
                ) {
                    let resolved = graph.to_lockfile();
                    match check_drift(Some(&lf), &resolved) {
                        LockDrift::InSync => {}
                        LockDrift::Missing => {
                            lock_in_sync = false;
                            lock_drift.push("nexa.lock is missing".to_string());
                        }
                        LockDrift::OutOfDate { differences } => {
                            lock_in_sync = false;
                            lock_drift = differences;
                        }
                    }
                }
            }
            Err(e) => {
                lock_in_sync = false;
                lock_drift.push(format!("malformed nexa.lock: {}", e.message));
            }
        }
    }

    let pkg_root_rel = boundary.rel_posix(pkg_dir);
    let pkg_root_rel = if pkg_root_rel == "." {
        String::new()
    } else {
        pkg_root_rel
    };

    let mut targets = Vec::new();
    let mut raw_sources: Vec<RawSourceEntry> = Vec::new();
    let mut seen_rel: BTreeSet<String> = BTreeSet::new();

    // Resolve declared targets directly from manifest (read-only, no lockfile write!).
    let mut target_decls: Vec<(String, TargetKind, PathBuf, TargetDecl)> = Vec::new();
    if let Some(lib) = &manifest.lib {
        target_decls.push((
            lib.name.clone(),
            TargetKind::Lib,
            pkg_dir.join(&lib.path),
            lib.clone(),
        ));
    }
    for bin in &manifest.bins {
        target_decls.push((
            bin.name.clone(),
            TargetKind::Bin,
            pkg_dir.join(&bin.path),
            bin.clone(),
        ));
    }
    if target_decls.is_empty() {
        // Conventional default src/main.nx if present.
        let default_rel = if pkg_root_rel.is_empty() {
            "src/main.nx".to_string()
        } else {
            format!("{pkg_root_rel}/src/main.nx")
        };
        if pkg_dir.join("src/main.nx").is_file() || overlay.contains_key(&default_rel) {
            let decl = TargetDecl {
                name: manifest.name.clone(),
                path: PathBuf::from("src/main.nx"),
                is_lib: false,
            };
            target_decls.push((
                manifest.name.clone(),
                TargetKind::Bin,
                pkg_dir.join(&decl.path),
                decl,
            ));
        }
    }

    let has_bin = target_decls
        .iter()
        .any(|(_, k, _, _)| *k == TargetKind::Bin);
    let lib_count = target_decls
        .iter()
        .filter(|(_, k, _, _)| *k == TargetKind::Lib)
        .count();
    let pkg_mod_name = manifest.module_name();

    for (name, kind, abs_entry, decl) in target_decls {
        let rel_entry = decl.path.to_string_lossy().replace('\\', "/");
        let entry_rel = if pkg_root_rel.is_empty() {
            normalize_rel_posix(&rel_entry)
        } else {
            normalize_rel_posix(&format!("{pkg_root_rel}/{rel_entry}"))
        };
        let target_matches = match opts.target.as_deref() {
            None => true,
            Some("lib") => kind == TargetKind::Lib,
            Some(other) => {
                other == name
                    || other == format!("bin:{name}")
                    || other == format!("lib:{name}")
                    || other == entry_rel
            }
        };
        targets.push(BuildTarget {
            kind,
            name: name.clone(),
            root_file: abs_entry,
            decl,
        });
        if !target_matches {
            continue;
        }
        if let Some((p, c, ov, _)) = read_source_entry(boundary, &pkg_root_rel, &entry_rel, overlay)
            && seen_rel.insert(p.clone())
        {
            // Match `nexa-build/src/units.rs` canonical root module paths:
            // - bin target root (`src/main.nx`) has module_path `[]`
            // - lib target root alongside a bin target has `[pkg_mod_name]` (or `[]` if sole root)
            let mods = match kind {
                TargetKind::Bin => Vec::new(),
                TargetKind::Lib => {
                    if has_bin || lib_count > 1 {
                        vec![pkg_mod_name.clone()]
                    } else {
                        Vec::new()
                    }
                }
            };
            raw_sources.push((p, c, ov, mods));
        }
    }

    // Also include any additional `.nx` files under `src/` (and any overlay `.nx` files).
    let src_dir = pkg_dir.join("src");
    if src_dir.is_dir() {
        let mut extra = Vec::new();
        collect_nx_files(boundary, &src_dir, &mut extra, 512, 1024 * 1024);
        for rel in extra {
            if seen_rel.insert(rel.clone())
                && let Some((p, c, ov, mods)) =
                    read_source_entry(boundary, &pkg_root_rel, &rel, overlay)
            {
                raw_sources.push((p, c, ov, mods));
            }
        }
    }
    for (rel, ov_content) in overlay {
        if rel.ends_with(".nx")
            && seen_rel.insert(rel.clone())
            && let Some(content) = ov_content
        {
            let mods = infer_module_segments(&pkg_root_rel, rel);
            raw_sources.push((rel.clone(), content.clone(), true, mods));
        }
    }

    Ok((
        Some(summary),
        targets,
        declared_features,
        enabled_features,
        lock_present,
        lock_in_sync,
        lock_drift,
        raw_sources,
        "package".to_string(),
    ))
}

fn load_directory_sources(
    boundary: &WorkspaceBoundary,
    dir: &Path,
    overlay: &BTreeMap<String, Option<String>>,
) -> Result<Vec<RawSourceEntry>, AgentError> {
    let dir_rel = boundary.rel_posix(dir);
    let dir_prefix = if dir_rel == "." {
        String::new()
    } else {
        format!("{dir_rel}/")
    };
    let pkg_prefix = if dir_rel == "." {
        String::new()
    } else {
        dir_rel.clone()
    };
    let mut paths = Vec::new();
    if dir.is_dir() {
        collect_nx_files(boundary, dir, &mut paths, 512, 1024 * 1024);
    }
    let mut set: BTreeSet<String> = paths.into_iter().collect();
    for (rel, content) in overlay {
        if rel.ends_with(".nx")
            && (dir_prefix.is_empty() || rel.starts_with(&dir_prefix))
            && content.is_some()
        {
            set.insert(rel.clone());
        }
    }
    let mut out = Vec::new();
    for rel in set {
        if let Some((p, c, ov, mods)) = read_source_entry(boundary, &pkg_prefix, &rel, overlay) {
            out.push((p, c, ov, mods));
        }
    }
    Ok(out)
}

fn load_single_file_source(
    boundary: &WorkspaceBoundary,
    rel: &str,
    overlay: &BTreeMap<String, Option<String>>,
) -> Result<Vec<RawSourceEntry>, AgentError> {
    if let Some(ov) = overlay.get(rel) {
        let Some(content) = ov else {
            return Err(AgentError::invalid_params(format!(
                "requested file `{rel}` is deleted by changed_files overlay"
            )));
        };
        let mods = infer_module_segments("", rel);
        return Ok(vec![(rel.to_string(), content.clone(), true, mods)]);
    }
    let abs = boundary.resolve_non_secret_path(rel)?.0;
    let content = fs::read_to_string(&abs)
        .map_err(|e| AgentError::invalid_params(format!("cannot read source file `{rel}`: {e}")))?;
    let mods = infer_module_segments("", rel);
    Ok(vec![(rel.to_string(), content, false, mods)])
}

fn read_source_entry(
    boundary: &WorkspaceBoundary,
    pkg_root_rel: &str,
    rel: &str,
    overlay: &BTreeMap<String, Option<String>>,
) -> Option<RawSourceEntry> {
    if is_secret_path(rel) {
        return None;
    }
    if let Some(ov) = overlay.get(rel) {
        let content = ov.as_ref()?.clone();
        return Some((
            rel.to_string(),
            content,
            true,
            infer_module_segments(pkg_root_rel, rel),
        ));
    }
    let abs = boundary.root().join(rel);
    if !abs.is_file() {
        return None;
    }
    let content = fs::read_to_string(&abs).ok()?;
    Some((
        rel.to_string(),
        content,
        false,
        infer_module_segments(pkg_root_rel, rel),
    ))
}

fn collect_nx_files(
    boundary: &WorkspaceBoundary,
    dir: &Path,
    out: &mut Vec<String>,
    max_files: usize,
    max_file_bytes: usize,
) {
    if out.len() >= max_files {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<_> = entries.filter_map(Result::ok).map(|e| e.path()).collect();
    paths.sort();
    for path in paths {
        if out.len() >= max_files {
            return;
        }
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            continue;
        }
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if meta.is_dir() {
            if matches!(name, ".git" | "target" | ".nexa" | "node_modules") {
                continue;
            }
            collect_nx_files(boundary, &path, out, max_files, max_file_bytes);
        } else if meta.is_file() && name.ends_with(".nx") && meta.len() as usize <= max_file_bytes {
            let rel = boundary.rel_posix(&path);
            if !is_secret_path(&rel) {
                out.push(rel);
            }
        }
    }
}

fn discover_nidl_files(
    boundary: &WorkspaceBoundary,
    scope_abs: &Path,
    scope_is_file: bool,
    overlay: &BTreeMap<String, Option<String>>,
) -> (Vec<(String, NidlFile)>, BTreeMap<String, String>) {
    let mut out = BTreeMap::new();
    let mut texts = BTreeMap::new();
    if !scope_is_file && scope_abs.is_dir() {
        let mut paths = Vec::new();
        collect_ext_files(boundary, scope_abs, ".nidl", &mut paths, 128);
        for rel in paths {
            let abs = boundary.root().join(&rel);
            if let Ok(text) = fs::read_to_string(&abs) {
                let file = load_nidl(&text, &rel);
                texts.insert(rel.clone(), text);
                out.insert(rel, file);
            }
        }
    }
    for (rel, ov) in overlay {
        if rel.ends_with(".nidl") {
            if let Some(text) = ov {
                let file = load_nidl(text, rel);
                texts.insert(rel.clone(), text.clone());
                out.insert(rel.clone(), file);
            } else if ov.is_none() {
                out.remove(rel);
                texts.remove(rel);
            }
        }
    }
    (out.into_iter().collect(), texts)
}

fn collect_ext_files(
    boundary: &WorkspaceBoundary,
    dir: &Path,
    ext: &str,
    out: &mut Vec<String>,
    max_files: usize,
) {
    if out.len() >= max_files {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<_> = entries.filter_map(Result::ok).map(|e| e.path()).collect();
    paths.sort();
    for path in paths {
        if out.len() >= max_files {
            return;
        }
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            continue;
        }
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if meta.is_dir() {
            if !matches!(name, ".git" | "target" | ".nexa" | "node_modules") {
                collect_ext_files(boundary, &path, ext, out, max_files);
            }
        } else if meta.is_file() && name.ends_with(ext) {
            let rel = boundary.rel_posix(&path);
            if !is_secret_path(&rel) {
                out.push(rel);
            }
        }
    }
}

fn infer_module_segments(pkg_root_rel: &str, rel_path: &str) -> Vec<String> {
    let trimmed = if !pkg_root_rel.is_empty()
        && let Some(rest) = rel_path.strip_prefix(&format!("{pkg_root_rel}/"))
    {
        rest
    } else {
        rel_path
    };
    let no_ext = trimmed.strip_suffix(".nx").unwrap_or(trimmed);
    let parts: Vec<&str> = no_ext.split('/').filter(|s| !s.is_empty()).collect();
    if parts.is_empty() {
        return vec!["main".to_string()];
    }
    // Strip leading `src/` conventional directory when present.
    let effective = if parts.len() > 1 && parts[0] == "src" {
        &parts[1..]
    } else {
        &parts[..]
    };
    if effective.len() == 2 && effective[1] == "mod" {
        return vec![effective[0].to_string()];
    }
    effective.iter().map(|s| (*s).to_string()).collect()
}

#[allow(clippy::too_many_arguments)]
fn collect_overlay_external_mods(
    boundary: &WorkspaceBoundary,
    parent_mod_path: &[String],
    parent_dir: &Path,
    items: &[Item],
    overlay: &BTreeMap<String, Option<String>>,
    known_paths: &BTreeSet<Vec<String>>,
    source_map: &mut SourceMap,
    files: &mut Vec<LoadedSourceFile>,
    programs: &mut BTreeMap<FileId, Program>,
    parse_diagnostics: &mut Diagnostics,
    extra_units: &mut Vec<SourceUnit>,
) {
    for item in items {
        if let ItemKind::Module(m) = &item.kind
            && m.body.is_none()
        {
            let mut mod_path = parent_mod_path.to_vec();
            mod_path.push(m.name.clone());
            if known_paths.contains(&mod_path)
                || extra_units.iter().any(|u| u.module_path == mod_path)
            {
                continue;
            }
            let base = if parent_dir.as_os_str().is_empty() {
                String::new()
            } else {
                let s = parent_dir.to_string_lossy().replace('\\', "/");
                format!("{}/", normalize_rel_posix(&s))
            };
            let c1 = format!("{base}{}.nx", m.name);
            let c2 = format!("{base}{}/mod.nx", m.name);
            let target = if overlay.contains_key(&c1) {
                Some((c1, true))
            } else if overlay.contains_key(&c2) {
                Some((c2, true))
            } else if boundary.root().join(&c1).is_file() {
                Some((c1, false))
            } else if boundary.root().join(&c2).is_file() {
                Some((c2, false))
            } else {
                None
            };
            if let Some((rel, from_ov)) = target
                && let Some((_, content, _, _)) = read_source_entry(boundary, "", &rel, overlay)
            {
                let file_id = source_map.add_file(rel.clone(), content.as_str());
                let sha256 = nexa_codegen::sha256::hex(content.as_bytes());
                let surface_hint = detect_surface_hint(&content);
                let parsed = parse_program(file_id, &content, Surface::Mixed);
                for d in parsed.diagnostics.as_slice() {
                    parse_diagnostics.push(d.clone());
                }
                programs.insert(file_id, parsed.program.clone());
                let _child_dir = Path::new(&rel)
                    .parent()
                    .map(Path::to_path_buf)
                    .unwrap_or_default();
                files.push(LoadedSourceFile {
                    file_id,
                    rel_path: rel,
                    content,
                    from_overlay: from_ov,
                    sha256,
                    surface_hint,
                    module_path: mod_path.join("::"),
                });
                extra_units.push(SourceUnit {
                    module_path: mod_path,
                    file: file_id,
                    program: parsed.program,
                });
            }
        }
    }
}

fn compute_snapshot_digest(
    manifest: Option<&ManifestSummary>,
    sources: &[RawSourceEntry],
    nidl_files: &[(String, NidlFile)],
    enabled_features: &[String],
    surface: Option<&str>,
) -> String {
    let mut acc = nexa_codegen::sha256::Sha256::new();
    if let Some(m) = manifest {
        acc.update(b"manifest:");
        acc.update(m.path.as_bytes());
        acc.update(b":");
        acc.update(m.package.as_bytes());
        acc.update(b":");
        acc.update(m.version.as_bytes());
        acc.update(b":");
        acc.update(m.edition.as_bytes());
        acc.update(b"\n");
    }
    for f in enabled_features {
        acc.update(b"feature:");
        acc.update(f.as_bytes());
        acc.update(b"\n");
    }
    if let Some(s) = surface {
        acc.update(b"surface:");
        acc.update(s.as_bytes());
        acc.update(b"\n");
    }
    for (rel, content, _, _) in sources {
        acc.update(b"file:");
        acc.update(rel.as_bytes());
        acc.update(b":");
        acc.update(nexa_codegen::sha256::hex(content.as_bytes()).as_bytes());
        acc.update(b"\n");
    }
    for (rel, nidl) in nidl_files {
        acc.update(b"nidl:");
        acc.update(rel.as_bytes());
        acc.update(b":");
        acc.update(nidl.contract.package.name.as_bytes());
        acc.update(b"\n");
    }
    acc.finalize_hex()
}

fn collect_import_edges(
    files: &[LoadedSourceFile],
    programs: &BTreeMap<FileId, Program>,
) -> Vec<ImportEdge> {
    let mut edges = Vec::new();
    for f in files {
        let Some(prog) = programs.get(&f.file_id) else {
            continue;
        };
        collect_import_edges_in_items(&f.rel_path, &f.module_path, &prog.items, &mut edges);
    }
    edges.sort_by(|a, b| (&a.file_path, &a.target_path).cmp(&(&b.file_path, &b.target_path)));
    edges.dedup();
    edges
}

fn collect_import_edges_in_items(
    file_path: &str,
    module_path: &str,
    items: &[Item],
    edges: &mut Vec<ImportEdge>,
) {
    for item in items {
        match &item.kind {
            ItemKind::Use(UseDecl { path, .. }) => {
                edges.push(ImportEdge {
                    file_path: file_path.to_string(),
                    module_path: module_path.to_string(),
                    target_path: path.display_name(),
                });
            }
            ItemKind::Module(m) => {
                if m.body.is_none() {
                    edges.push(ImportEdge {
                        file_path: file_path.to_string(),
                        module_path: module_path.to_string(),
                        target_path: m.name.clone(),
                    });
                } else if let Some(body) = &m.body {
                    let sub_mod = if module_path.is_empty() {
                        m.name.clone()
                    } else {
                        format!("{module_path}::{}", m.name)
                    };
                    collect_import_edges_in_items(file_path, &sub_mod, body, edges);
                }
            }
            _ => {}
        }
    }
}

/// Formats a `Visibility` as `"pub"` or `"private"`.
#[must_use]
pub const fn vis_str(v: Visibility) -> &'static str {
    match v {
        Visibility::Public => "pub",
        Visibility::Private => "private",
    }
}

/// Formats a `ParamMode` as `"borrow"`, `"mut"`, or `"take"`.
#[must_use]
pub const fn param_mode_str(m: ParamMode) -> &'static str {
    match m {
        ParamMode::Borrow => "borrow",
        ParamMode::Mut => "mut",
        ParamMode::Take => "take",
    }
}

/// Renders an AST `Type` into canonical Pro surface notation.
#[must_use]
pub fn render_ast_type(ty: &Type) -> String {
    match &ty.kind {
        TypeKind::Never => "!".to_string(),
        TypeKind::Path(p) => {
            let base = p.display_name();
            if p.generic_args.is_empty() {
                base
            } else {
                let args: Vec<String> = p.generic_args.iter().map(render_ast_type).collect();
                format!("{base}<{}>", args.join(", "))
            }
        }
        TypeKind::Reference { mode, inner } => {
            format!("{} {}", param_mode_str(*mode), render_ast_type(inner))
        }
        TypeKind::Pointer { mutable, inner } => {
            let qual = if *mutable { "*mut" } else { "*const" };
            format!("{qual} {}", render_ast_type(inner))
        }
        TypeKind::Function {
            params,
            return_type,
        } => {
            let ps: Vec<String> = params.iter().map(render_ast_type).collect();
            format!("fn({}) -> {}", ps.join(", "), render_ast_type(return_type))
        }
        TypeKind::Tuple(elems) => {
            if elems.is_empty() {
                "()".to_string()
            } else {
                let es: Vec<String> = elems.iter().map(render_ast_type).collect();
                format!("({})", es.join(", "))
            }
        }
        TypeKind::Slice(elem) => format!("[{}]", render_ast_type(elem)),
        TypeKind::Array { element, .. } => format!("[{}; N]", render_ast_type(element)),
        TypeKind::Error => "<error>".to_string(),
    }
}

/// Renders a semantic `TyId` into canonical Pro notation using `model.types`
/// and `model.defs`.
#[must_use]
pub fn render_sema_ty(types: &TypeInterner, model: &SemanticModel, id: TyId) -> String {
    let resolved = types.resolve(id);
    match types.ty(resolved) {
        Ty::Bool => "Bool".to_string(),
        Ty::I8 => "I8".to_string(),
        Ty::I16 => "I16".to_string(),
        Ty::I32 => "I32".to_string(),
        Ty::I64 => "I64".to_string(),
        Ty::I128 => "I128".to_string(),
        Ty::Isize => "Isize".to_string(),
        Ty::U8 => "U8".to_string(),
        Ty::U16 => "U16".to_string(),
        Ty::U32 => "U32".to_string(),
        Ty::U64 => "U64".to_string(),
        Ty::U128 => "U128".to_string(),
        Ty::Usize => "Usize".to_string(),
        Ty::F32 => "F32".to_string(),
        Ty::F64 => "F64".to_string(),
        Ty::Char => "Char".to_string(),
        Ty::Unit => "()".to_string(),
        Ty::Never => "!".to_string(),
        Ty::String => "String".to_string(),
        Ty::Str => "str".to_string(),
        Ty::Tuple(elems) => {
            if elems.is_empty() {
                "()".to_string()
            } else {
                let es: Vec<String> = elems
                    .iter()
                    .map(|e| render_sema_ty(types, model, *e))
                    .collect();
                format!("({})", es.join(", "))
            }
        }
        Ty::Array(elem, n) => format!("[{}; {n}]", render_sema_ty(types, model, *elem)),
        Ty::Slice(elem) => format!("[{}]", render_sema_ty(types, model, *elem)),
        Ty::Reference(mode, inner) => {
            let m = match mode {
                RefMode::Borrow => "borrow",
                RefMode::Mut => "mut",
            };
            format!("{m} {}", render_sema_ty(types, model, *inner))
        }
        Ty::Pointer(mutable, inner) => {
            let q = if *mutable { "*mut" } else { "*const" };
            format!("{q} {}", render_sema_ty(types, model, *inner))
        }
        Ty::Function(params, ret) => {
            let ps: Vec<String> = params
                .iter()
                .map(|p| render_sema_ty(types, model, *p))
                .collect();
            format!(
                "fn({}) -> {}",
                ps.join(", "),
                render_sema_ty(types, model, *ret)
            )
        }
        Ty::Param(pid) => types
            .param_info(*pid)
            .map(|(n, _)| n.to_string())
            .unwrap_or_else(|| format!("T{}", pid.0)),
        Ty::Infer(i) => format!("?{}", i.0),
        Ty::Closure(_, params, ret) => {
            let ps: Vec<String> = params
                .iter()
                .map(|p| render_sema_ty(types, model, *p))
                .collect();
            format!(
                "fn({}) -> {}",
                ps.join(", "),
                render_sema_ty(types, model, *ret)
            )
        }
        Ty::Struct(def, args) | Ty::Enum(def, args) => {
            let name = model
                .defs
                .get(def)
                .map(|d| {
                    if d.module == nexa_sema::symbols::ModuleId(0)
                        && def.0 >= nexa_sema::types::BUILTIN_DEF_COUNT
                    {
                        d.name.clone()
                    } else if d.name == "State"
                        || d.name == "Handler"
                        || d.name == "Node"
                        || d.name == "Key"
                        || d.name == "Context"
                    {
                        format!("ui::{}", d.name)
                    } else {
                        d.name.clone()
                    }
                })
                .or_else(|| model.traits.get(def).map(|t| t.name.clone()))
                .unwrap_or_else(|| format!("Def{}", def.0));
            if args.is_empty() {
                name
            } else {
                let rendered: Vec<String> = args
                    .iter()
                    .map(|a| render_sema_ty(types, model, *a))
                    .collect();
                format!("{name}<{}>", rendered.join(", "))
            }
        }
        Ty::Future(inner) => format!("Future<{}>", render_sema_ty(types, model, *inner)),
        Ty::Foreign(name) => format!("extern {name}"),
    }
}

/// Formats an `FnSig` into canonical Pro notation without duplicating ownership modifiers.
#[must_use]
pub fn render_fn_sig_pro(
    vis: &str,
    name: &str,
    sig: &FnSig,
    types: &TypeInterner,
    model: &SemanticModel,
) -> String {
    let vis_prefix = if vis == "pub" { "pub " } else { "" };
    let async_kw = if sig.is_async { "async " } else { "" };
    let ps: Vec<String> = sig
        .params
        .iter()
        .map(|p| {
            let raw_ty = render_sema_ty(types, model, p.ty);
            let mode_s = param_mode_str(p.mode);
            let stripped_ty = raw_ty
                .strip_prefix("borrow ")
                .or_else(|| raw_ty.strip_prefix("mut "))
                .unwrap_or(&raw_ty);
            if p.receiver {
                if mode_s == "take" {
                    format!("self: {stripped_ty}")
                } else {
                    format!("{mode_s} self: {stripped_ty}")
                }
            } else {
                format!("{mode_s} {}: {stripped_ty}", p.name)
            }
        })
        .collect();
    let ret_s = sig
        .ret
        .map(|r| render_sema_ty(types, model, r))
        .unwrap_or_else(|| "()".to_string());
    format!(
        "{vis_prefix}{async_kw}fn {name}({}) -> {ret_s}",
        ps.join(", ")
    )
}

fn render_generics(generics: &[GenericParam]) -> String {
    if generics.is_empty() {
        return String::new();
    }
    let gs: Vec<String> = generics
        .iter()
        .map(|g| {
            if g.bounds.is_empty() {
                g.name.clone()
            } else {
                let bs: Vec<String> = g.bounds.iter().map(|b| b.display_name()).collect();
                format!("{}: {}", g.name, bs.join(" + "))
            }
        })
        .collect();
    format!("<{}>", gs.join(", "))
}

fn render_attributes(attrs: &[Attribute]) -> Vec<String> {
    attrs
        .iter()
        .map(|a| {
            let name = a.path.display_name();
            if a.arguments.is_empty() {
                format!("#[{name}]")
            } else {
                let args: Vec<String> = a.arguments.iter().map(render_attr_arg).collect();
                format!("#[{name}({})]", args.join(", "))
            }
        })
        .collect()
}

fn render_attr_arg(arg: &AttributeArgument) -> String {
    let p = arg.path.display_name();
    match &arg.value {
        None => p,
        Some(AttributeValue::Name(v)) => format!("{p} = {v}"),
        Some(AttributeValue::String(v)) => format!("{p} = {v}"),
        Some(AttributeValue::Int(v)) => format!("{p} = {v}"),
        Some(AttributeValue::Bool(b)) => format!("{p} = {b}"),
        Some(AttributeValue::Nested(inner)) => {
            let parts: Vec<String> = inner.iter().map(render_attr_arg).collect();
            format!("{p}({})", parts.join(", "))
        }
    }
}

fn pattern_label(pat: &Pattern) -> String {
    match &pat.kind {
        nexa_ast::PatternKind::Wildcard => "_".to_string(),
        nexa_ast::PatternKind::Binding { name, mutable } => {
            if *mutable {
                format!("mut {name}")
            } else {
                name.clone()
            }
        }
        nexa_ast::PatternKind::Path { path, .. } => path.display_name(),
        nexa_ast::PatternKind::Literal(lit) => format!("{lit:?}"),
        nexa_ast::PatternKind::Tuple(ps) => {
            let s: Vec<String> = ps.iter().map(pattern_label).collect();
            format!("({})", s.join(", "))
        }
        nexa_ast::PatternKind::Or(ps) => {
            let s: Vec<String> = ps.iter().map(pattern_label).collect();
            s.join(" | ")
        }
        _ => "_".to_string(),
    }
}

fn extract_doc_comment_before(source: &str, start_byte: u32) -> Option<String> {
    let clamped = (start_byte as usize).min(source.len());
    let prefix = &source[..clamped];
    let lines: Vec<&str> = prefix.lines().collect();
    let mut docs_rev: Vec<String> = Vec::new();
    for line in lines.iter().rev() {
        let t = line.trim();
        if t.starts_with("///") {
            let cleaned = t.trim_start_matches("///").trim();
            docs_rev.push(cleaned.to_string());
        } else if t.starts_with("#[") && docs_rev.is_empty() {
            // Skip attributes between doc comment and item.
            continue;
        } else {
            break;
        }
    }
    if docs_rev.is_empty() {
        None
    } else {
        docs_rev.reverse();
        Some(docs_rev.join("\n"))
    }
}

fn extract_callees_in_fn(func: &Function) -> Vec<String> {
    let mut out = BTreeSet::new();
    if let Some(body) = &func.body {
        match body {
            nexa_ast::FunctionBody::Block(blk) => collect_block_callees(blk, &mut out),
            nexa_ast::FunctionBody::Expression(expr) => collect_expr_callees(expr, &mut out),
        }
    }
    out.into_iter().collect()
}

fn collect_block_callees(blk: &nexa_ast::Block, out: &mut BTreeSet<String>) {
    for stmt in &blk.statements {
        match &stmt.kind {
            nexa_ast::StmtKind::Let { initializer, .. } => collect_expr_callees(initializer, out),
            nexa_ast::StmtKind::Const(c) => {
                if let Some(v) = &c.value {
                    collect_expr_callees(v, out);
                }
            }
            nexa_ast::StmtKind::Defer(e) => collect_expr_callees(e, out),
            nexa_ast::StmtKind::Expr { expr, .. } => collect_expr_callees(expr, out),
            nexa_ast::StmtKind::Error => {}
        }
    }
    if let Some(tail) = &blk.tail {
        collect_expr_callees(tail, out);
    }
}

fn collect_expr_callees(expr: &nexa_ast::Expr, out: &mut BTreeSet<String>) {
    use nexa_ast::ExprKind;
    match &expr.kind {
        ExprKind::Call { callee, args } => {
            if let ExprKind::Path(p) = &callee.kind {
                out.insert(p.display_name());
            }
            collect_expr_callees(callee, out);
            for a in args {
                collect_expr_callees(a, out);
            }
        }
        ExprKind::Tuple(es) | ExprKind::Array(es) => {
            for e in es {
                collect_expr_callees(e, out);
            }
        }
        ExprKind::Struct { fields, .. } => {
            for f in fields {
                collect_expr_callees(&f.value, out);
            }
        }
        ExprKind::Index { target, index } => {
            collect_expr_callees(target, out);
            collect_expr_callees(index, out);
        }
        ExprKind::Field { target, .. }
        | ExprKind::Await(target)
        | ExprKind::Try(target)
        | ExprKind::Unary { expr: target, .. }
        | ExprKind::Cast { expr: target, .. } => collect_expr_callees(target, out),
        ExprKind::Binary { left, right, .. } => {
            collect_expr_callees(left, out);
            collect_expr_callees(right, out);
        }
        ExprKind::Assign { target, value, .. } => {
            collect_expr_callees(target, out);
            collect_expr_callees(value, out);
        }
        ExprKind::Range { start, end, .. } => {
            collect_expr_callees(start, out);
            collect_expr_callees(end, out);
        }
        ExprKind::Block(b) | ExprKind::Unsafe(b) | ExprKind::Async { block: b, .. } => {
            collect_block_callees(b, out);
        }
        ExprKind::If {
            condition,
            then_branch,
            else_branch,
        } => {
            collect_expr_callees(condition, out);
            collect_block_callees(then_branch, out);
            if let Some(eb) = else_branch {
                match eb {
                    nexa_ast::ElseBranch::Block(b) => collect_block_callees(b, out),
                    nexa_ast::ElseBranch::If(e) => collect_expr_callees(e, out),
                }
            }
        }
        ExprKind::Match { scrutinee, arms } => {
            collect_expr_callees(scrutinee, out);
            for arm in arms {
                if let Some(g) = &arm.guard {
                    collect_expr_callees(g, out);
                }
                collect_expr_callees(&arm.body, out);
            }
        }
        ExprKind::While { condition, body } => {
            collect_expr_callees(condition, out);
            collect_block_callees(body, out);
        }
        ExprKind::Loop { body } | ExprKind::For { body, .. } => collect_block_callees(body, out),
        ExprKind::Return(Some(e)) | ExprKind::Break(Some(e)) => collect_expr_callees(e, out),
        ExprKind::Closure { body, .. } => match body {
            nexa_ast::ClosureBody::Expression(e) => collect_expr_callees(e, out),
            nexa_ast::ClosureBody::Block(b) => collect_block_callees(b, out),
        },
        ExprKind::Literal(_)
        | ExprKind::Path(_)
        | ExprKind::Return(None)
        | ExprKind::Break(None)
        | ExprKind::Continue
        | ExprKind::Error => {}
    }
}

fn collect_view_callees(blk: &ViewBlock, out: &mut BTreeSet<String>) {
    for entry in &blk.entries {
        match entry {
            ViewEntry::Let(s) => {
                if let nexa_ast::StmtKind::Let { initializer, .. } = &s.kind {
                    collect_expr_callees(initializer, out);
                }
            }
            ViewEntry::Node(node) => collect_view_node_callees(node, out),
        }
    }
}

fn collect_view_if_callees(vif: &nexa_ast::ViewIf, out: &mut BTreeSet<String>) {
    collect_expr_callees(&vif.condition, out);
    collect_view_callees(&vif.then_block, out);
    if let Some(eb) = &vif.else_branch {
        match eb {
            nexa_ast::ViewElseBranch::Block(b) => collect_view_callees(b, out),
            nexa_ast::ViewElseBranch::If(n) => collect_view_if_callees(n, out),
        }
    }
}

fn collect_view_node_callees(node: &ViewNode, out: &mut BTreeSet<String>) {
    match node {
        ViewNode::Element(el) => {
            out.insert(el.path.display_name());
            for prop in &el.properties {
                collect_expr_callees(&prop.value, out);
            }
            if let Some(ch) = &el.children {
                collect_view_callees(ch, out);
            }
        }
        ViewNode::If(vif) => collect_view_if_callees(vif, out),
        ViewNode::For(vfor) => {
            collect_expr_callees(&vfor.iterator, out);
            if let Some(k) = &vfor.key {
                collect_expr_callees(k, out);
            }
            collect_view_callees(&vfor.body, out);
        }
        ViewNode::Match(vm) => {
            collect_expr_callees(&vm.scrutinee, out);
            for arm in &vm.arms {
                if let Some(g) = &arm.guard {
                    collect_expr_callees(g, out);
                }
                match &arm.body {
                    nexa_ast::ViewArmBody::Block(b) => collect_view_callees(b, out),
                    nexa_ast::ViewArmBody::Node(n) => collect_view_node_callees(n, out),
                }
            }
        }
        ViewNode::Embed(emb) => collect_expr_callees(&emb.expr, out),
        ViewNode::Error => {}
    }
}

/// Builds the complete, deterministically sorted symbol index for `snapshot`.
#[must_use]
pub fn build_symbol_index(snapshot: &WorkspaceSnapshot) -> Vec<SymbolEntry> {
    let mut entries: Vec<SymbolEntry> = Vec::new();

    for file in &snapshot.files {
        let Some(program) = snapshot.programs.get(&file.file_id) else {
            continue;
        };
        collect_items_symbols(
            snapshot,
            file,
            &file.module_path,
            &program.items,
            &mut entries,
        );
    }

    // Also synthesize extern_fn entries from discovered `.nidl` files when not
    // duplicated in `.nx` AST.
    for (rel_path, nidl) in &snapshot.nidl_files {
        let mod_prefix = nidl.contract.package.name.replace('.', "::");
        for iface in &nidl.contract.interfaces {
            for func in &iface.functions {
                let qname = if mod_prefix.is_empty() {
                    func.name.clone()
                } else {
                    format!("{mod_prefix}::{}", func.name)
                };
                if entries.iter().any(|e| e.qualified_name == qname) {
                    continue;
                }
                let params_s: Vec<String> = func
                    .params
                    .iter()
                    .map(|p| format!("{}: {}", p.name, p.ty.spelling()))
                    .collect();
                let ret_s = func.ret.spelling();
                let sig_pro = format!(
                    "pub extern \"C\" fn {}({}) -> {ret_s}",
                    func.name,
                    params_s.join(", ")
                );
                let dummy_span = SpanDto {
                    file_id: 0,
                    path: rel_path.clone(),
                    start_byte: 0,
                    end_byte: 0,
                    line: 1,
                    column: 1,
                    end_line: 1,
                    end_column: 1,
                };
                let sym_id = format!("sym:{qname}@{rel_path}:0");
                let sig_hash = nexa_codegen::sha256::hex(sig_pro.as_bytes());
                entries.push(SymbolEntry {
                    symbol_id: sym_id,
                    name: func.name.clone(),
                    qualified_name: qname.clone(),
                    module_path: mod_prefix.clone(),
                    file_path: rel_path.clone(),
                    kind: "extern_fn".to_string(),
                    visibility: "pub".to_string(),
                    span: dummy_span.clone(),
                    name_span: dummy_span,
                    signature_pro: sig_pro.clone(),
                    signature_ast: Json::object([
                        ("abi", Json::str("C")),
                        ("extern_c", Json::bool(true)),
                        ("is_async", Json::bool(false)),
                        ("name", Json::str(func.name.as_str())),
                        ("params", Json::Array(vec![])),
                        ("signature_pro", Json::str(sig_pro.as_str())),
                    ]),
                    attributes: vec![],
                    doc_comment: None,
                    signature_sha256: sig_hash.clone(),
                    body_sha256: sig_hash,
                    source_slice: String::new(),
                    callees: vec![],
                    related_types: vec![],
                    child_names: vec![],
                    struct_fields: vec![],
                    enum_variants: vec![],
                    generic_params: vec![],
                    trait_methods: vec![],
                    component_props: vec![],
                    component_state_slots: vec![],
                    core_gate_flags: vec!["unsafe_ffi_gate".to_string()],
                    is_extern_c: true,
                    sema_symbol_id: None,
                    sema_def_id: None,
                });
            }
        }
    }

    entries.sort_by(|a, b| {
        (
            &a.file_path,
            a.span.start_byte,
            &a.qualified_name,
            &a.symbol_id,
        )
            .cmp(&(
                &b.file_path,
                b.span.start_byte,
                &b.qualified_name,
                &b.symbol_id,
            ))
    });
    entries
}

fn qualify(module_path: &str, name: &str) -> String {
    if module_path.is_empty() {
        name.to_string()
    } else {
        format!("{module_path}::{name}")
    }
}

#[allow(clippy::too_many_lines)]
fn collect_items_symbols(
    snapshot: &WorkspaceSnapshot,
    file: &LoadedSourceFile,
    module_path: &str,
    items: &[Item],
    out: &mut Vec<SymbolEntry>,
) {
    let src_file: &SourceFile = snapshot
        .source_map
        .get(file.file_id)
        .expect("loaded file present in SourceMap");
    let full_text = file.content.as_str();
    let is_secret = is_secret_path(&file.rel_path);

    let make_span = |sp: Span| -> SpanDto {
        let lc = src_file.line_column(sp.start.0);
        let end_lc = src_file.line_column(sp.end.0);
        SpanDto {
            file_id: file.file_id.0,
            path: file.rel_path.clone(),
            start_byte: sp.start.0,
            end_byte: sp.end.0,
            line: lc.line,
            column: lc.column,
            end_line: end_lc.line,
            end_column: end_lc.column,
        }
    };
    let slice_span = |sp: Span| -> String {
        if is_secret {
            return REDACTED_PLACEHOLDER.to_string();
        }
        let raw = src_file.span_text(sp).unwrap_or("");
        redact_secrets_text(raw)
    };

    for item in items {
        let span = make_span(item.span);
        let vis = vis_str(item.visibility).to_string();
        let attrs = render_attributes(&item.attributes);
        let doc = extract_doc_comment_before(full_text, item.span.start.0);
        let source_slice = slice_span(item.span);
        let body_sha = nexa_codegen::sha256::hex(source_slice.as_bytes());

        match &item.kind {
            ItemKind::Function(func) => {
                let qname = qualify(module_path, &func.name);
                let sig_pro = render_ast_fn_pro(&vis, func);
                let (sig_ast, related_types) = build_fn_sig_ast(func);
                let callees = extract_callees_in_fn(func);
                let (sema_sym, sema_sig_pro) =
                    lookup_sema_fn(snapshot, &vis, &func.name, item.span);
                let final_sig_pro = sema_sig_pro.unwrap_or(sig_pro);
                let mut gates = Vec::new();
                if func.is_async {
                    gates.push("async_codegen_gate".to_string());
                }
                if related_types.iter().any(|t| t.starts_with("Shared<")) {
                    gates.push("e0603_send_gate".to_string());
                }
                if source_slice.contains("unsafe ") || source_slice.contains("unsafe{") {
                    gates.push("unsafe_ffi_gate".to_string());
                }
                let sig_sha = nexa_codegen::sha256::hex(
                    format!("{vis}|{final_sig_pro}|{}", attrs.join(";")).as_bytes(),
                );
                let sym_id = format!(
                    "sym:{qname}@{}:{span}",
                    file.rel_path,
                    span = span.start_byte
                );
                out.push(SymbolEntry {
                    symbol_id: sym_id,
                    name: func.name.clone(),
                    qualified_name: qname,
                    module_path: module_path.to_string(),
                    file_path: file.rel_path.clone(),
                    kind: "function".to_string(),
                    visibility: vis,
                    name_span: span.clone(),
                    span,
                    signature_pro: final_sig_pro,
                    signature_ast: sig_ast,
                    attributes: attrs,
                    doc_comment: doc,
                    signature_sha256: sig_sha,
                    body_sha256: body_sha,
                    source_slice,
                    callees,
                    related_types,
                    child_names: vec![],
                    struct_fields: vec![],
                    enum_variants: vec![],
                    generic_params: func.generics.iter().map(|g| g.name.clone()).collect(),
                    trait_methods: vec![],
                    component_props: vec![],
                    component_state_slots: vec![],
                    core_gate_flags: gates,
                    is_extern_c: false,
                    sema_symbol_id: sema_sym,
                    sema_def_id: None,
                });
            }
            ItemKind::Struct(st) => {
                let qname = qualify(module_path, &st.name);
                let (sig_pro, fields, related_types, sig_ast) =
                    build_struct_sig(&vis, st, &make_span);
                let mut child_names: Vec<String> = fields.iter().map(|f| f.name.clone()).collect();
                child_names.sort();
                let mut gates = Vec::new();
                if !attrs.iter().any(|a| a.contains("Clone")) {
                    gates.push("noncopy_clone_gate".to_string());
                }
                if attrs
                    .iter()
                    .any(|a| a.contains("Copy") || a.contains("Clone"))
                {
                    // Explicit derive present.
                }
                if attrs
                    .iter()
                    .any(|a| a.contains("repr(C)") || a.contains("repr(c)"))
                {
                    gates.push("unsafe_ffi_gate".to_string());
                }
                let sema_def = lookup_sema_def(snapshot, &st.name);
                let sig_sha = nexa_codegen::sha256::hex(
                    format!("{vis}|{sig_pro}|{}", attrs.join(";")).as_bytes(),
                );
                let sym_id = format!("sym:{qname}@{}:{}", file.rel_path, span.start_byte);
                out.push(SymbolEntry {
                    symbol_id: sym_id,
                    name: st.name.clone(),
                    qualified_name: qname,
                    module_path: module_path.to_string(),
                    file_path: file.rel_path.clone(),
                    kind: "struct".to_string(),
                    visibility: vis,
                    name_span: span.clone(),
                    span,
                    signature_pro: sig_pro,
                    signature_ast: sig_ast,
                    attributes: attrs,
                    doc_comment: doc,
                    signature_sha256: sig_sha,
                    body_sha256: body_sha,
                    source_slice,
                    callees: vec![],
                    related_types,
                    child_names,
                    struct_fields: fields,
                    enum_variants: vec![],
                    generic_params: st.generics.iter().map(|g| g.name.clone()).collect(),
                    trait_methods: vec![],
                    component_props: vec![],
                    component_state_slots: vec![],
                    core_gate_flags: gates,
                    is_extern_c: false,
                    sema_symbol_id: None,
                    sema_def_id: sema_def,
                });
            }
            ItemKind::Enum(en) => {
                let qname = qualify(module_path, &en.name);
                let (sig_pro, variants, related_types, sig_ast) =
                    build_enum_sig(&vis, en, &make_span);
                let mut child_names: Vec<String> =
                    variants.iter().map(|v| v.name.clone()).collect();
                child_names.sort();
                let sema_def = lookup_sema_def(snapshot, &en.name);
                let sig_sha = nexa_codegen::sha256::hex(
                    format!("{vis}|{sig_pro}|{}", attrs.join(";")).as_bytes(),
                );
                let sym_id = format!("sym:{qname}@{}:{}", file.rel_path, span.start_byte);
                out.push(SymbolEntry {
                    symbol_id: sym_id,
                    name: en.name.clone(),
                    qualified_name: qname,
                    module_path: module_path.to_string(),
                    file_path: file.rel_path.clone(),
                    kind: "enum".to_string(),
                    visibility: vis,
                    name_span: span.clone(),
                    span,
                    signature_pro: sig_pro,
                    signature_ast: sig_ast,
                    attributes: attrs,
                    doc_comment: doc,
                    signature_sha256: sig_sha,
                    body_sha256: body_sha,
                    source_slice,
                    callees: vec![],
                    related_types,
                    child_names,
                    struct_fields: vec![],
                    enum_variants: variants,
                    generic_params: en.generics.iter().map(|g| g.name.clone()).collect(),
                    trait_methods: vec![],
                    component_props: vec![],
                    component_state_slots: vec![],
                    core_gate_flags: vec![],
                    is_extern_c: false,
                    sema_symbol_id: None,
                    sema_def_id: sema_def,
                });
            }
            ItemKind::Trait(tr) => {
                let qname = qualify(module_path, &tr.name);
                let (sig_pro, methods, related_types, sig_ast) =
                    build_trait_sig(&vis, tr, &make_span);
                let mut child_names: Vec<String> = methods.iter().map(|m| m.name.clone()).collect();
                child_names.sort();
                let sema_def = lookup_sema_trait(snapshot, &tr.name);
                let sig_sha = nexa_codegen::sha256::hex(
                    format!("{vis}|{sig_pro}|{}", attrs.join(";")).as_bytes(),
                );
                let sym_id = format!("sym:{qname}@{}:{}", file.rel_path, span.start_byte);
                out.push(SymbolEntry {
                    symbol_id: sym_id,
                    name: tr.name.clone(),
                    qualified_name: qname,
                    module_path: module_path.to_string(),
                    file_path: file.rel_path.clone(),
                    kind: "trait".to_string(),
                    visibility: vis,
                    name_span: span.clone(),
                    span,
                    signature_pro: sig_pro,
                    signature_ast: sig_ast,
                    attributes: attrs,
                    doc_comment: doc,
                    signature_sha256: sig_sha,
                    body_sha256: body_sha,
                    source_slice,
                    callees: vec![],
                    related_types,
                    child_names,
                    struct_fields: vec![],
                    enum_variants: vec![],
                    generic_params: tr.generics.iter().map(|g| g.name.clone()).collect(),
                    trait_methods: methods,
                    component_props: vec![],
                    component_state_slots: vec![],
                    core_gate_flags: vec![],
                    is_extern_c: false,
                    sema_symbol_id: None,
                    sema_def_id: sema_def,
                });
            }
            ItemKind::Impl(imp) => {
                collect_impl_symbols(
                    file,
                    module_path,
                    imp,
                    item.span,
                    &attrs,
                    &doc,
                    &make_span,
                    &slice_span,
                    snapshot,
                    out,
                );
            }
            ItemKind::TypeAlias(ta) => {
                let qname = qualify(module_path, &ta.name);
                let target_s = render_ast_type(&ta.target);
                let sig_pro = format!(
                    "type {}{} = {target_s}",
                    ta.name,
                    render_generics(&ta.generics)
                );
                let sig_ast = Json::object([
                    (
                        "generic_params",
                        Json::Array(
                            ta.generics
                                .iter()
                                .map(|g| Json::str(g.name.as_str()))
                                .collect(),
                        ),
                    ),
                    ("kind", Json::str("type_alias")),
                    ("name", Json::str(ta.name.as_str())),
                    ("signature_pro", Json::str(sig_pro.as_str())),
                    ("target", Json::str(target_s.as_str())),
                ]);
                let sig_sha = nexa_codegen::sha256::hex(
                    format!("{vis}|{sig_pro}|{}", attrs.join(";")).as_bytes(),
                );
                let sym_id = format!("sym:{qname}@{}:{}", file.rel_path, span.start_byte);
                out.push(SymbolEntry {
                    symbol_id: sym_id,
                    name: ta.name.clone(),
                    qualified_name: qname,
                    module_path: module_path.to_string(),
                    file_path: file.rel_path.clone(),
                    kind: "type_alias".to_string(),
                    visibility: vis,
                    name_span: span.clone(),
                    span,
                    signature_pro: sig_pro,
                    signature_ast: sig_ast,
                    attributes: attrs,
                    doc_comment: doc,
                    signature_sha256: sig_sha,
                    body_sha256: body_sha,
                    source_slice,
                    callees: vec![],
                    related_types: vec![target_s],
                    child_names: vec![],
                    struct_fields: vec![],
                    enum_variants: vec![],
                    generic_params: ta.generics.iter().map(|g| g.name.clone()).collect(),
                    trait_methods: vec![],
                    component_props: vec![],
                    component_state_slots: vec![],
                    core_gate_flags: vec![],
                    is_extern_c: false,
                    sema_symbol_id: None,
                    sema_def_id: None,
                });
            }
            ItemKind::Const(c) => {
                let qname = qualify(module_path, &c.name);
                let ty_s =
                    c.ty.as_ref()
                        .map(render_ast_type)
                        .unwrap_or_else(|| "<inferred>".to_string());
                let sig_pro = format!("const {}: {ty_s}", c.name);
                let sig_ast = Json::object([
                    ("kind", Json::str("const")),
                    ("name", Json::str(c.name.as_str())),
                    ("signature_pro", Json::str(sig_pro.as_str())),
                    ("ty", Json::str(ty_s.as_str())),
                ]);
                let mut callees = Vec::new();
                if let Some(v) = &c.value {
                    let mut set = BTreeSet::new();
                    collect_expr_callees(v, &mut set);
                    callees = set.into_iter().collect();
                }
                let sig_sha = nexa_codegen::sha256::hex(
                    format!("{vis}|{sig_pro}|{}", attrs.join(";")).as_bytes(),
                );
                let sym_id = format!("sym:{qname}@{}:{}", file.rel_path, span.start_byte);
                out.push(SymbolEntry {
                    symbol_id: sym_id,
                    name: c.name.clone(),
                    qualified_name: qname,
                    module_path: module_path.to_string(),
                    file_path: file.rel_path.clone(),
                    kind: "const".to_string(),
                    visibility: vis,
                    name_span: span.clone(),
                    span,
                    signature_pro: sig_pro,
                    signature_ast: sig_ast,
                    attributes: attrs,
                    doc_comment: doc,
                    signature_sha256: sig_sha,
                    body_sha256: body_sha,
                    source_slice,
                    callees,
                    related_types: vec![ty_s],
                    child_names: vec![],
                    struct_fields: vec![],
                    enum_variants: vec![],
                    generic_params: vec![],
                    trait_methods: vec![],
                    component_props: vec![],
                    component_state_slots: vec![],
                    core_gate_flags: vec![],
                    is_extern_c: false,
                    sema_symbol_id: None,
                    sema_def_id: None,
                });
            }
            ItemKind::Module(m) => {
                let qname = qualify(module_path, &m.name);
                let sig_pro = format!("mod {}", m.name);
                let sig_sha = nexa_codegen::sha256::hex(format!("{vis}|{sig_pro}").as_bytes());
                let sym_id = format!("sym:{qname}@{}:{}", file.rel_path, span.start_byte);
                out.push(SymbolEntry {
                    symbol_id: sym_id,
                    name: m.name.clone(),
                    qualified_name: qname.clone(),
                    module_path: module_path.to_string(),
                    file_path: file.rel_path.clone(),
                    kind: "module".to_string(),
                    visibility: vis,
                    name_span: span.clone(),
                    span,
                    signature_pro: sig_pro.clone(),
                    signature_ast: Json::object([
                        ("has_inline_body", Json::bool(m.body.is_some())),
                        ("kind", Json::str("module")),
                        ("name", Json::str(m.name.as_str())),
                        ("signature_pro", Json::str(sig_pro.as_str())),
                    ]),
                    attributes: attrs.clone(),
                    doc_comment: doc.clone(),
                    signature_sha256: sig_sha,
                    body_sha256: body_sha,
                    source_slice,
                    callees: vec![],
                    related_types: vec![],
                    child_names: vec![],
                    struct_fields: vec![],
                    enum_variants: vec![],
                    generic_params: vec![],
                    trait_methods: vec![],
                    component_props: vec![],
                    component_state_slots: vec![],
                    core_gate_flags: vec![],
                    is_extern_c: false,
                    sema_symbol_id: None,
                    sema_def_id: None,
                });
                if let Some(body) = &m.body {
                    collect_items_symbols(snapshot, file, &qname, body, out);
                }
            }
            ItemKind::Extern(ext) => {
                collect_extern_symbols(
                    file,
                    module_path,
                    item.visibility,
                    ext,
                    item.span,
                    &doc,
                    &make_span,
                    &slice_span,
                    out,
                );
            }
            ItemKind::Component(comp) => {
                let qname = qualify(module_path, &comp.name);
                let (sig_pro, props, state_slots, related_types, callees, sig_ast) =
                    build_component_sig(comp, &make_span, snapshot);
                let mut child_names: Vec<String> = props.iter().map(|p| p.name.clone()).collect();
                for st in &state_slots {
                    child_names.push(format!("state:{}", st.name));
                }
                child_names.sort();
                let mut gates = vec!["state_enum_gate".to_string()];
                if callees.iter().any(|c| c == "nav") {
                    gates.push("preview_subset_boundary".to_string());
                }
                let sig_sha = nexa_codegen::sha256::hex(
                    format!("{vis}|{sig_pro}|{}", attrs.join(";")).as_bytes(),
                );
                let sym_id = format!("sym:{qname}@{}:{}", file.rel_path, span.start_byte);
                out.push(SymbolEntry {
                    symbol_id: sym_id,
                    name: comp.name.clone(),
                    qualified_name: qname,
                    module_path: module_path.to_string(),
                    file_path: file.rel_path.clone(),
                    kind: "component".to_string(),
                    visibility: vis,
                    name_span: span.clone(),
                    span,
                    signature_pro: sig_pro,
                    signature_ast: sig_ast,
                    attributes: attrs,
                    doc_comment: doc,
                    signature_sha256: sig_sha,
                    body_sha256: body_sha,
                    source_slice,
                    callees,
                    related_types,
                    child_names,
                    struct_fields: vec![],
                    enum_variants: vec![],
                    generic_params: comp.generics.iter().map(|g| g.name.clone()).collect(),
                    trait_methods: vec![],
                    component_props: props,
                    component_state_slots: state_slots,
                    core_gate_flags: gates,
                    is_extern_c: false,
                    sema_symbol_id: None,
                    sema_def_id: None,
                });
            }
            ItemKind::Use(_) | ItemKind::Error => {}
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn collect_impl_symbols(
    file: &LoadedSourceFile,
    module_path: &str,
    imp: &ImplDecl,
    item_span: Span,
    attrs: &[String],
    doc: &Option<String>,
    make_span: &impl Fn(Span) -> SpanDto,
    slice_span: &impl Fn(Span) -> String,
    snapshot: &WorkspaceSnapshot,
    out: &mut Vec<SymbolEntry>,
) {
    let self_ty_s = render_ast_type(&imp.self_type);
    let trait_ty_s = imp.trait_type.as_ref().map(render_ast_type);
    let span = make_span(item_span);
    let vis = "private".to_string();
    let sig_pro = match &trait_ty_s {
        Some(tr) => format!(
            "impl{} {tr} for {self_ty_s}",
            render_generics(&imp.generics)
        ),
        None => format!("impl{} {self_ty_s}", render_generics(&imp.generics)),
    };
    let mut child_names = Vec::new();
    let mut related_types = vec![self_ty_s.clone()];
    if let Some(tr) = &trait_ty_s {
        related_types.push(tr.clone());
    }

    let base_qual = if module_path.is_empty() {
        self_ty_s.clone()
    } else {
        format!("{module_path}::{self_ty_s}")
    };

    // Index each impl method as its own `method` symbol so agents can query
    // `Type::method` cleanly.
    for impl_item in &imp.items {
        match impl_item {
            ImplItem::Function(func) => {
                let m_qname = format!("{base_qual}::{}", func.name);
                let m_vis = vis_str(func.visibility).to_string();
                let m_sig_pro = render_ast_fn_pro(&m_vis, func);
                let (sig_ast, m_rel) = build_fn_sig_ast(func);
                let m_span = make_span(find_subspan(file, item_span, &func.name));
                let m_slice = slice_span(m_span_to_raw(&m_span, file.file_id));
                let m_body_sha = nexa_codegen::sha256::hex(m_slice.as_bytes());
                let m_sig_sha = nexa_codegen::sha256::hex(
                    format!("{m_vis}|{m_sig_pro}|{}", attrs.join(";")).as_bytes(),
                );
                let (sema_sym, sema_sig_pro) = lookup_sema_fn(
                    snapshot,
                    &m_vis,
                    &func.name,
                    m_span_to_raw(&m_span, file.file_id),
                );
                let callees = extract_callees_in_fn(func);
                let mut gates = Vec::new();
                if func.is_async {
                    gates.push("async_codegen_gate".to_string());
                }
                child_names.push(func.name.clone());
                out.push(SymbolEntry {
                    symbol_id: format!("sym:{m_qname}@{}:{}", file.rel_path, m_span.start_byte),
                    name: func.name.clone(),
                    qualified_name: m_qname,
                    module_path: module_path.to_string(),
                    file_path: file.rel_path.clone(),
                    kind: "method".to_string(),
                    visibility: m_vis,
                    name_span: m_span.clone(),
                    span: m_span,
                    signature_pro: sema_sig_pro.unwrap_or(m_sig_pro),
                    signature_ast: sig_ast,
                    attributes: render_attributes(&func.attributes),
                    doc_comment: doc.clone(),
                    signature_sha256: m_sig_sha,
                    body_sha256: m_body_sha,
                    source_slice: m_slice,
                    callees,
                    related_types: m_rel,
                    child_names: vec![],
                    struct_fields: vec![],
                    enum_variants: vec![],
                    generic_params: func.generics.iter().map(|g| g.name.clone()).collect(),
                    trait_methods: vec![],
                    component_props: vec![],
                    component_state_slots: vec![],
                    core_gate_flags: gates,
                    is_extern_c: false,
                    sema_symbol_id: sema_sym,
                    sema_def_id: None,
                });
            }
            ImplItem::Const(c) => {
                child_names.push(c.name.clone());
            }
            ImplItem::Error => {}
        }
    }

    child_names.sort();
    let source_slice = slice_span(item_span);
    let body_sha = nexa_codegen::sha256::hex(source_slice.as_bytes());
    let sig_sha = nexa_codegen::sha256::hex(sig_pro.as_bytes());
    let impl_name = match &trait_ty_s {
        Some(tr) => format!("{tr} for {self_ty_s}"),
        None => self_ty_s.clone(),
    };
    let qname = qualify(module_path, &format!("impl {impl_name}"));
    out.push(SymbolEntry {
        symbol_id: format!("sym:{qname}@{}:{}", file.rel_path, span.start_byte),
        name: impl_name,
        qualified_name: qname,
        module_path: module_path.to_string(),
        file_path: file.rel_path.clone(),
        kind: "impl".to_string(),
        visibility: vis,
        name_span: span.clone(),
        span,
        signature_pro: sig_pro.clone(),
        signature_ast: Json::object([
            ("kind", Json::str("impl")),
            ("self_type", Json::str(self_ty_s.as_str())),
            ("signature_pro", Json::str(sig_pro.as_str())),
            (
                ("trait_type"),
                trait_ty_s.as_deref().map_or(Json::Null, Json::str),
            ),
        ]),
        attributes: attrs.to_vec(),
        doc_comment: doc.clone(),
        signature_sha256: sig_sha,
        body_sha256: body_sha,
        source_slice,
        callees: vec![],
        related_types,
        child_names,
        struct_fields: vec![],
        enum_variants: vec![],
        generic_params: imp.generics.iter().map(|g| g.name.clone()).collect(),
        trait_methods: vec![],
        component_props: vec![],
        component_state_slots: vec![],
        core_gate_flags: vec![],
        is_extern_c: false,
        sema_symbol_id: None,
        sema_def_id: None,
    });
}

fn find_subspan(file: &LoadedSourceFile, container: Span, ident: &str) -> Span {
    let src = file.content.as_bytes();
    let start = container.start.as_usize().min(src.len());
    let end = container.end.as_usize().min(src.len());
    let slice = &file.content[start..end];
    let needle = format!("fn {ident}");
    if let Some(rel_pos) = slice.find(&needle) {
        let abs_start = (start + rel_pos) as u32;
        let abs_end = ((start + rel_pos + needle.len()).min(src.len())) as u32;
        return Span::new(file.file_id, abs_start, abs_end);
    }
    container
}

fn m_span_to_raw(dto: &SpanDto, file_id: FileId) -> Span {
    Span::new(file_id, dto.start_byte, dto.end_byte)
}

#[allow(clippy::too_many_arguments)]
fn collect_extern_symbols(
    file: &LoadedSourceFile,
    module_path: &str,
    block_vis: Visibility,
    ext: &ExternBlock,
    item_span: Span,
    doc: &Option<String>,
    make_span: &impl Fn(Span) -> SpanDto,
    slice_span: &impl Fn(Span) -> String,
    out: &mut Vec<SymbolEntry>,
) {
    let _outer = (make_span(item_span), slice_span(item_span));
    for func in &ext.functions {
        let qname = qualify(module_path, &func.name);
        let eff_vis = if block_vis == Visibility::Public || func.visibility == Visibility::Public {
            Visibility::Public
        } else {
            Visibility::Private
        };
        let vis = vis_str(eff_vis).to_string();
        let params_s: Vec<String> = func
            .params
            .iter()
            .map(|p| format!("{}: {}", p.name, render_ast_type(&p.ty)))
            .collect();
        let ret_s = render_ast_type(&func.return_type);
        let abi_clean = ext.abi.trim_matches('"');
        let is_extern_c = abi_clean == "C";
        let sig_pro = format!(
            "{vis} extern \"{abi_clean}\" fn {}({}) -> {ret_s}",
            func.name,
            params_s.join(", ")
        );
        let fn_span = make_span(find_subspan(file, item_span, &func.name));
        let sig_ast = Json::object([
            ("abi", Json::str(abi_clean)),
            ("extern_c", Json::bool(is_extern_c)),
            ("is_async", Json::bool(false)),
            ("name", Json::str(func.name.as_str())),
            (
                "params",
                Json::Array(
                    func.params
                        .iter()
                        .map(|p| {
                            Json::object([
                                ("mode", Json::str("take")),
                                ("name", Json::str(p.name.as_str())),
                                ("ty", Json::str(render_ast_type(&p.ty))),
                            ])
                        })
                        .collect(),
                ),
            ),
            ("return_type", Json::str(ret_s.as_str())),
            ("signature_pro", Json::str(sig_pro.as_str())),
        ]);
        let mut related_types: Vec<String> =
            func.params.iter().map(|p| render_ast_type(&p.ty)).collect();
        related_types.push(ret_s);
        let sig_sha = nexa_codegen::sha256::hex(format!("{vis}|{sig_pro}").as_bytes());
        let sym_id = format!("sym:{qname}@{}:{}", file.rel_path, fn_span.start_byte);
        out.push(SymbolEntry {
            symbol_id: sym_id,
            name: func.name.clone(),
            qualified_name: qname,
            module_path: module_path.to_string(),
            file_path: file.rel_path.clone(),
            kind: "extern_fn".to_string(),
            visibility: vis,
            name_span: fn_span.clone(),
            span: fn_span,
            signature_pro: sig_pro,
            signature_ast: sig_ast,
            attributes: vec![],
            doc_comment: doc.clone(),
            signature_sha256: sig_sha.clone(),
            body_sha256: sig_sha,
            source_slice: String::new(),
            callees: vec![],
            related_types,
            child_names: vec![],
            struct_fields: vec![],
            enum_variants: vec![],
            generic_params: vec![],
            trait_methods: vec![],
            component_props: vec![],
            component_state_slots: vec![],
            core_gate_flags: vec!["unsafe_ffi_gate".to_string()],
            is_extern_c,
            sema_symbol_id: None,
            sema_def_id: None,
        });
    }
}

fn render_ast_fn_pro(vis: &str, func: &Function) -> String {
    let async_kw = if func.is_async { "async " } else { "" };
    let gen_s = render_generics(&func.generics);
    let ps: Vec<String> = func
        .params
        .iter()
        .map(|p| {
            let name = if p.receiver {
                "self".to_string()
            } else {
                pattern_label(&p.pattern)
            };
            let mode = param_mode_str(p.mode);
            let ty_s = render_ast_type(&p.ty);
            if p.receiver {
                format!("{mode} self: {ty_s}")
            } else {
                format!("{mode} {name}: {ty_s}")
            }
        })
        .collect();
    let ret_s = func
        .return_type
        .as_ref()
        .map(render_ast_type)
        .unwrap_or_else(|| "()".to_string());
    format!(
        "{vis} {async_kw}fn {}{gen_s}({}) -> {ret_s}",
        func.name,
        ps.join(", ")
    )
}

fn build_fn_sig_ast(func: &Function) -> (Json, Vec<String>) {
    let mut related = Vec::new();
    let params: Vec<Json> = func
        .params
        .iter()
        .map(|p| {
            let ty_s = render_ast_type(&p.ty);
            related.push(ty_s.clone());
            let name = if p.receiver {
                "self".to_string()
            } else {
                pattern_label(&p.pattern)
            };
            Json::object([
                ("is_receiver", Json::bool(p.receiver)),
                ("mode", Json::str(param_mode_str(p.mode))),
                ("name", Json::str(name)),
                ("ty", Json::str(ty_s)),
            ])
        })
        .collect();
    let ret_s = func.return_type.as_ref().map(render_ast_type);
    if let Some(r) = &ret_s {
        related.push(r.clone());
    }
    related.sort();
    related.dedup();
    let obj = Json::object([
        (
            "generic_params",
            Json::Array(
                func.generics
                    .iter()
                    .map(|g| Json::str(g.name.as_str()))
                    .collect(),
            ),
        ),
        ("is_async", Json::bool(func.is_async)),
        ("name", Json::str(func.name.as_str())),
        ("params", Json::Array(params)),
        ("return_type", Json::from_opt_str(ret_s.as_deref())),
    ]);
    (obj, related)
}

fn build_struct_sig(
    vis: &str,
    st: &StructDecl,
    make_span: &impl Fn(Span) -> SpanDto,
) -> (String, Vec<FieldSummary>, Vec<String>, Json) {
    let gen_s = render_generics(&st.generics);
    let mut fields = Vec::new();
    let mut related = Vec::new();
    let mut parts = Vec::new();
    for f in &st.fields {
        let ty_s = render_ast_type(&f.ty);
        let fvis = vis_str(f.visibility).to_string();
        related.push(ty_s.clone());
        parts.push(format!("{fvis} {}: {ty_s}", f.name));
        fields.push(FieldSummary {
            name: f.name.clone(),
            ty: ty_s,
            visibility: fvis,
            span: make_span(f.span),
        });
    }
    related.sort();
    related.dedup();
    let sig_pro = if parts.is_empty() {
        format!("{vis} struct {}{gen_s} {{}}", st.name)
    } else {
        format!("{vis} struct {}{gen_s} {{ {} }}", st.name, parts.join(", "))
    };
    let sig_ast = Json::object([
        (
            "fields",
            Json::Array(
                fields
                    .iter()
                    .map(|f| {
                        Json::object([
                            ("name", Json::str(f.name.as_str())),
                            ("ty", Json::str(f.ty.as_str())),
                            ("visibility", Json::str(f.visibility.as_str())),
                        ])
                    })
                    .collect(),
            ),
        ),
        (
            "generic_params",
            Json::Array(
                st.generics
                    .iter()
                    .map(|g| Json::str(g.name.as_str()))
                    .collect(),
            ),
        ),
        ("kind", Json::str("struct")),
        ("name", Json::str(st.name.as_str())),
        ("signature_pro", Json::str(sig_pro.as_str())),
    ]);
    (sig_pro, fields, related, sig_ast)
}

fn build_enum_sig(
    vis: &str,
    en: &EnumDecl,
    make_span: &impl Fn(Span) -> SpanDto,
) -> (String, Vec<VariantSummary>, Vec<String>, Json) {
    let gen_s = render_generics(&en.generics);
    let mut variants = Vec::new();
    let mut related = Vec::new();
    let mut parts = Vec::new();
    for v in &en.variants {
        let tuple_fields: Vec<String> = v.tuple_fields.iter().map(render_ast_type).collect();
        let record_fields: Vec<FieldSummary> = v
            .record_fields
            .iter()
            .map(|f| {
                let ty_s = render_ast_type(&f.ty);
                related.push(ty_s.clone());
                FieldSummary {
                    name: f.name.clone(),
                    ty: ty_s,
                    visibility: vis_str(f.visibility).to_string(),
                    span: make_span(f.span),
                }
            })
            .collect();
        for tf in &tuple_fields {
            related.push(tf.clone());
        }
        if !tuple_fields.is_empty() {
            parts.push(format!("{}({})", v.name, tuple_fields.join(", ")));
        } else if !record_fields.is_empty() {
            let rfs: Vec<String> = record_fields
                .iter()
                .map(|f| format!("{}: {}", f.name, f.ty))
                .collect();
            parts.push(format!("{} {{ {} }}", v.name, rfs.join(", ")));
        } else {
            parts.push(v.name.clone());
        }
        variants.push(VariantSummary {
            name: v.name.clone(),
            tuple_fields,
            record_fields,
            span: make_span(v.span),
        });
    }
    related.sort();
    related.dedup();
    let sig_pro = format!("{vis} enum {}{gen_s} {{ {} }}", en.name, parts.join(", "));
    let sig_ast = Json::object([
        (
            "generic_params",
            Json::Array(
                en.generics
                    .iter()
                    .map(|g| Json::str(g.name.as_str()))
                    .collect(),
            ),
        ),
        ("kind", Json::str("enum")),
        ("name", Json::str(en.name.as_str())),
        ("signature_pro", Json::str(sig_pro.as_str())),
        (
            "variants",
            Json::Array(
                variants
                    .iter()
                    .map(|v| Json::str(v.name.as_str()))
                    .collect(),
            ),
        ),
    ]);
    (sig_pro, variants, related, sig_ast)
}

fn build_trait_sig(
    vis: &str,
    tr: &TraitDecl,
    make_span: &impl Fn(Span) -> SpanDto,
) -> (String, Vec<MethodSummary>, Vec<String>, Json) {
    let gen_s = render_generics(&tr.generics);
    let mut methods = Vec::new();
    let mut related = Vec::new();
    let mut parts = Vec::new();
    for item in &tr.items {
        match item {
            TraitItem::Function(f) => {
                let s = render_ast_fn_pro("pub", f);
                let (_, rel) = build_fn_sig_ast(f);
                related.extend(rel);
                parts.push(s.clone());
                methods.push(MethodSummary {
                    name: f.name.clone(),
                    signature_pro: s,
                    span: make_span(
                        f.params
                            .first()
                            .map_or(Span::point(FileId(0), 0), |p| p.span),
                    ),
                });
            }
            TraitItem::Const(c) => {
                let ty_s =
                    c.ty.as_ref()
                        .map(render_ast_type)
                        .unwrap_or_else(|| "()".to_string());
                related.push(ty_s.clone());
                parts.push(format!("const {}: {ty_s}", c.name));
            }
            TraitItem::Error => {}
        }
    }
    related.sort();
    related.dedup();
    let sig_pro = format!("{vis} trait {}{gen_s} {{ {} }}", tr.name, parts.join("; "));
    let sig_ast = Json::object([
        (
            "generic_params",
            Json::Array(
                tr.generics
                    .iter()
                    .map(|g| Json::str(g.name.as_str()))
                    .collect(),
            ),
        ),
        ("kind", Json::str("trait")),
        (
            "methods",
            Json::Array(
                methods
                    .iter()
                    .map(|m| Json::str(m.signature_pro.as_str()))
                    .collect(),
            ),
        ),
        ("name", Json::str(tr.name.as_str())),
        ("signature_pro", Json::str(sig_pro.as_str())),
    ]);
    (sig_pro, methods, related, sig_ast)
}

fn build_component_sig(
    comp: &nexa_ast::ComponentDecl,
    make_span: &impl Fn(Span) -> SpanDto,
    snapshot: &WorkspaceSnapshot,
) -> (
    String,
    Vec<ComponentPropSummary>,
    Vec<StateSlotSummary>,
    Vec<String>,
    Vec<String>,
    Json,
) {
    let gen_s = render_generics(&comp.generics);
    let mut props = Vec::new();
    let mut related = Vec::new();
    let mut prop_strs = Vec::new();
    for p in &comp.properties {
        let ty_s = render_ast_type(&p.ty);
        let mode_s = match p.mode {
            PropMode::Borrow => "borrow",
            PropMode::Take => "take",
        };
        related.push(ty_s.clone());
        prop_strs.push(format!("{mode_s} {}: {ty_s}", p.name));
        props.push(ComponentPropSummary {
            name: p.name.clone(),
            mode: mode_s.to_string(),
            ty: ty_s,
            span: make_span(p.span),
        });
    }

    let mut state_slots = Vec::new();
    let mut callees = BTreeSet::new();
    if let Some(model) = snapshot.analysis.as_ref().map(|a| &a.model) {
        for ci in model.components.values() {
            if !ci.builtin && ci.name == comp.name {
                for (sname, sty) in &ci.slots {
                    let rendered = render_sema_ty(&model.types, model, *sty);
                    related.push(rendered.clone());
                    state_slots.push(StateSlotSummary {
                        name: sname.clone(),
                        ty: rendered,
                    });
                }
            }
        }
    }
    if let ComponentBody::Full(full) = &comp.body {
        for m in &full.members {
            if let ComponentMember::State(st) = m
                && !state_slots.iter().any(|s| s.name == st.name)
            {
                let ty_s = st
                    .ty
                    .as_ref()
                    .map(render_ast_type)
                    .unwrap_or_else(|| "<inferred>".to_string());
                related.push(ty_s.clone());
                state_slots.push(StateSlotSummary {
                    name: st.name.clone(),
                    ty: ty_s,
                });
            }
        }
        collect_view_callees(&full.view, &mut callees);
    } else if let ComponentBody::Short(vn) = &comp.body {
        collect_view_node_callees(vn, &mut callees);
    }

    related.sort();
    related.dedup();
    let sig_pro = format!(
        "pub component {}{gen_s}({})",
        comp.name,
        prop_strs.join(", ")
    );
    let sig_ast = Json::object([
        (
            "generic_params",
            Json::Array(
                comp.generics
                    .iter()
                    .map(|g| Json::str(g.name.as_str()))
                    .collect(),
            ),
        ),
        ("kind", Json::str("component")),
        ("name", Json::str(comp.name.as_str())),
        (
            "props",
            Json::Array(
                props
                    .iter()
                    .map(|p| {
                        Json::object([
                            ("mode", Json::str(p.mode.as_str())),
                            ("name", Json::str(p.name.as_str())),
                            ("ty", Json::str(p.ty.as_str())),
                        ])
                    })
                    .collect(),
            ),
        ),
        ("signature_pro", Json::str(sig_pro.as_str())),
        (
            "state_slots",
            Json::Array(
                state_slots
                    .iter()
                    .map(|s| {
                        Json::object([
                            ("name", Json::str(s.name.as_str())),
                            ("ty", Json::str(s.ty.as_str())),
                        ])
                    })
                    .collect(),
            ),
        ),
    ]);
    (
        sig_pro,
        props,
        state_slots,
        related,
        callees.into_iter().collect(),
        sig_ast,
    )
}

fn lookup_sema_fn(
    snapshot: &WorkspaceSnapshot,
    vis: &str,
    name: &str,
    span: Span,
) -> (Option<SymbolId>, Option<String>) {
    let Some(model) = snapshot.analysis.as_ref().map(|a| &a.model) else {
        return (None, None);
    };
    for sym in model.symbols.symbols() {
        if sym.name == name
            && sym.span.file == span.file
            && sym.span.start == span.start
            && let Some(sig) = model.signatures.get(&sym.id)
        {
            return (
                Some(sym.id),
                Some(render_fn_sig_pro(vis, name, sig, &model.types, model)),
            );
        }
    }
    for sym in model.symbols.symbols() {
        if sym.name == name
            && sym.span.file == span.file
            && matches!(sym.kind, SymbolKind::Function | SymbolKind::ExternFunction)
            && let Some(sig) = model.signatures.get(&sym.id)
        {
            return (
                Some(sym.id),
                Some(render_fn_sig_pro(vis, name, sig, &model.types, model)),
            );
        }
    }
    (None, None)
}

fn lookup_sema_def(snapshot: &WorkspaceSnapshot, name: &str) -> Option<DefId> {
    let model = snapshot.analysis.as_ref().map(|a| &a.model)?;
    model.defs.values().find(|d| d.name == name).map(|d| d.def)
}

fn lookup_sema_trait(snapshot: &WorkspaceSnapshot, name: &str) -> Option<DefId> {
    let model = snapshot.analysis.as_ref().map(|a| &a.model)?;
    model
        .traits
        .values()
        .find(|t| t.name == name)
        .map(|t| t.def)
}

/// Looks up a user or builtin `DefInfo` by name in `SemanticModel`.
#[must_use]
pub fn find_def_info<'a>(model: &'a SemanticModel, name: &str) -> Option<&'a DefInfo> {
    model
        .defs
        .values()
        .find(|d| d.name == name || format!("ui::{}", d.name) == name)
}

/// Looks up a user `TraitInfo` by name in `SemanticModel`.
#[must_use]
pub fn find_trait_info<'a>(model: &'a SemanticModel, name: &str) -> Option<&'a TraitInfo> {
    model.traits.values().find(|t| t.name == name)
}

/// Looks up `ImplInfo` blocks matching a type name in `SemanticModel`.
#[must_use]
pub fn matching_impls<'a>(model: &'a SemanticModel, type_name: &str) -> Vec<&'a ImplInfo> {
    model
        .impls
        .iter()
        .filter(|imp| !imp.builtin && render_sema_ty(&model.types, model, imp.self_ty) == type_name)
        .collect()
}

/// Formats `NominalKind` as a lowercase string.
#[must_use]
pub const fn nominal_kind_str(k: NominalKind) -> &'static str {
    match k {
        NominalKind::Struct => "struct",
        NominalKind::Enum => "enum",
    }
}

/// Placeholder silence for Diagnostic import used in Step 4.
#[allow(dead_code)]
const _: Option<Diagnostic> = None;
