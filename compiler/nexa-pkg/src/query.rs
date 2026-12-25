//! Deterministic package & workspace introspection (`nexa query deps|targets|symbols`,
//! `PACKAGE_MANAGER.md §6`, `CLI.md`).
//!
//! - `query deps`: deterministic resolved DAG + versions + sources + SHA-256 digests + patches (`nexa.query.deps/v1`).
//! - `query targets`: buildable `bin`/`lib`/`test` targets + feature/platform `cfg(...)` conditions (`nexa.query.targets/v1`).
//! - `query symbols`: read-only symbol outline of `.nx` source files using frozen `nexa-parser` (`nexa.query.symbols/v1`).

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use nexa_ast::{Item, ItemKind, Surface, Visibility};
use nexa_build::{Manifest, parse_manifest};
use nexa_source::SourceMap;

use crate::codes::{E0848, PkgError};
use crate::lockfile_v2::{ResolveProjectOptions, resolve_project};
use crate::registry::{json_escape, json_str_array};

/// Wire schema identifiers for `nexa query`.
pub const QUERY_DEPS_SCHEMA_V1: &str = "nexa.query.deps/v1";
/// Target query JSON schema.
pub const QUERY_TARGETS_SCHEMA_V1: &str = "nexa.query.targets/v1";
/// Symbol outline query JSON schema.
pub const QUERY_SYMBOLS_SCHEMA_V1: &str = "nexa.query.symbols/v1";

/// Options shared by `nexa query` subcommands.
#[derive(Clone, Debug, Default)]
pub struct QueryOptions {
    /// Resolution / feature / target / offline / registry options.
    pub resolve: ResolveProjectOptions,
    /// Explicit file path for `nexa query symbols --path <file>`.
    pub symbol_path: Option<PathBuf>,
}

/// Single node in `nexa query deps`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DepGraphNode {
    /// Package name.
    pub name: String,
    /// Resolved SemVer version.
    pub version: String,
    /// Canonical source string (`path+...`, `registry+...`, `git+...`).
    pub source: String,
    /// Optional SHA-256 digest (`sha256:<hex>`).
    pub sha256: Option<String>,
    /// Active features (sorted).
    pub features: Vec<String>,
    /// Direct dependencies (`name@version`, sorted).
    pub dependencies: Vec<String>,
    /// Optional `[patch]` provenance note.
    pub patched_from: Option<String>,
}

/// Deterministic result of `nexa query deps`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DepsQueryResult {
    /// Schema (`nexa.query.deps/v1`).
    pub schema: String,
    /// Root package name.
    pub root: String,
    /// Root package version.
    pub root_version: String,
    /// Target triple evaluated for `cfg(...)` deps.
    pub target_triple: String,
    /// Whether lockfile v2 matches current resolution.
    pub lockfile_in_sync: bool,
    /// Resolved dependency nodes sorted canonically.
    pub nodes: Vec<DepGraphNode>,
}

impl DepsQueryResult {
    /// Serializes to deterministic `nexa.query.deps/v1` JSON.
    #[must_use]
    pub fn to_json(&self) -> String {
        let mut out = String::from("{");
        let _ = write!(
            out,
            "\"lockfile_in_sync\":{},\"nodes\":[",
            self.lockfile_in_sync
        );
        for (i, n) in self.nodes.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            let sha = match &n.sha256 {
                Some(s) => format!("\"{}\"", json_escape(s)),
                None => "null".to_string(),
            };
            let pf = match &n.patched_from {
                Some(s) => format!("\"{}\"", json_escape(s)),
                None => "null".to_string(),
            };
            let _ = write!(
                out,
                "{{\"dependencies\":{},\"features\":{},\"name\":\"{}\",\"patched_from\":{},\"sha256\":{},\"source\":\"{}\",\"version\":\"{}\"}}",
                json_str_array(&n.dependencies),
                json_str_array(&n.features),
                json_escape(&n.name),
                pf,
                sha,
                json_escape(&n.source),
                json_escape(&n.version),
            );
        }
        let _ = write!(
            out,
            "],\"root\":\"{}\",\"root_version\":\"{}\",\"schema\":\"{}\",\"target_triple\":\"{}\"}}",
            json_escape(&self.root),
            json_escape(&self.root_version),
            json_escape(&self.schema),
            json_escape(&self.target_triple),
        );
        out
    }

    /// Renders a deterministic human-readable dependency DAG summary.
    #[must_use]
    pub fn format_text(&self) -> String {
        let mut out = format!(
            "{} {} (target: {}, lockfile_in_sync: {})\n",
            self.root, self.root_version, self.target_triple, self.lockfile_in_sync
        );
        for n in &self.nodes {
            let sha_short = n
                .sha256
                .as_deref()
                .map(|s| &s[..s.len().min(15)])
                .unwrap_or("-");
            let patch_note = n
                .patched_from
                .as_deref()
                .map(|p| format!(" [PATCHED: {p}]"))
                .unwrap_or_default();
            let _ = writeln!(
                out,
                "  {} {} ({}, sha256={}) deps={:?} features={:?}{patch_note}",
                n.name, n.version, n.source, sha_short, n.dependencies, n.features
            );
        }
        out
    }
}

/// Target descriptor returned by `nexa query targets`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TargetInfo {
    /// Package owning this target.
    pub package: String,
    /// Target name.
    pub name: String,
    /// Target kind (`bin | lib | test`).
    pub kind: String,
    /// Source entry path relative to package root.
    pub path: String,
    /// Declared runtime profile (`core|async|server|mobile|dev`).
    pub runtime_profile: String,
    /// Language edition.
    pub edition: String,
    /// Available features on the package.
    pub features: Vec<String>,
    /// Declared `[target.'cfg(...)'.dependencies]` predicates.
    pub cfg_conditions: Vec<String>,
}

/// Deterministic result of `nexa query targets`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TargetsQueryResult {
    /// Schema (`nexa.query.targets/v1`).
    pub schema: String,
    /// Root package name.
    pub root: String,
    /// Buildable targets sorted canonically.
    pub targets: Vec<TargetInfo>,
}

impl TargetsQueryResult {
    /// Serializes to deterministic `nexa.query.targets/v1` JSON.
    #[must_use]
    pub fn to_json(&self) -> String {
        let mut out = String::from("{\"root\":\"");
        out.push_str(&json_escape(&self.root));
        out.push_str("\",\"schema\":\"");
        out.push_str(&json_escape(&self.schema));
        out.push_str("\",\"targets\":[");
        for (i, t) in self.targets.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            let _ = write!(
                out,
                "{{\"cfg_conditions\":{},\"edition\":\"{}\",\"features\":{},\"kind\":\"{}\",\"name\":\"{}\",\"package\":\"{}\",\"path\":\"{}\",\"runtime_profile\":\"{}\"}}",
                json_str_array(&t.cfg_conditions),
                json_escape(&t.edition),
                json_str_array(&t.features),
                json_escape(&t.kind),
                json_escape(&t.name),
                json_escape(&t.package),
                json_escape(&t.path),
                json_escape(&t.runtime_profile),
            );
        }
        out.push_str("]}");
        out
    }

    /// Renders deterministic human-readable target list.
    #[must_use]
    pub fn format_text(&self) -> String {
        let mut out = String::new();
        for t in &self.targets {
            let _ = writeln!(
                out,
                "{:<8} {:<20} ({}::{}, profile={}, path={})",
                t.kind, t.name, t.package, t.edition, t.runtime_profile, t.path
            );
        }
        out
    }
}

/// Symbol outline entry returned by `nexa query symbols`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SymbolInfo {
    /// Symbol identifier.
    pub name: String,
    /// Declaration kind (`fn|struct|enum|trait|impl|type|const|module|use|extern|component`).
    pub kind: String,
    /// Visibility (`public | private`).
    pub visibility: String,
    /// 1-based source line.
    pub line: u32,
    /// 1-based source column.
    pub column: u32,
}

/// Deterministic result of `nexa query symbols`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SymbolsQueryResult {
    /// Schema (`nexa.query.symbols/v1`).
    pub schema: String,
    /// Relative path of scanned `.nx` file.
    pub file: String,
    /// Whether parser recovered syntax errors.
    pub recovered: bool,
    /// Top-level declared symbols in source order.
    pub symbols: Vec<SymbolInfo>,
}

impl SymbolsQueryResult {
    /// Serializes to deterministic `nexa.query.symbols/v1` JSON.
    #[must_use]
    pub fn to_json(&self) -> String {
        let mut out = String::from("{\"file\":\"");
        out.push_str(&json_escape(&self.file));
        out.push_str("\",\"recovered\":");
        out.push_str(if self.recovered { "true" } else { "false" });
        out.push_str(",\"schema\":\"");
        out.push_str(&json_escape(&self.schema));
        out.push_str("\",\"symbols\":[");
        for (i, s) in self.symbols.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            let _ = write!(
                out,
                "{{\"column\":{},\"kind\":\"{}\",\"line\":{},\"name\":\"{}\",\"visibility\":\"{}\"}}",
                s.column,
                json_escape(&s.kind),
                s.line,
                json_escape(&s.name),
                json_escape(&s.visibility),
            );
        }
        out.push_str("]}");
        out
    }

    /// Renders a deterministic human-readable symbol outline.
    #[must_use]
    pub fn format_text(&self) -> String {
        let mut out = format!("{} ({} symbol(s)):\n", self.file, self.symbols.len());
        for s in &self.symbols {
            let _ = writeln!(
                out,
                "  {:>3}:{:<3} {:<8} {:<10} {}",
                s.line, s.column, s.visibility, s.kind, s.name
            );
        }
        out
    }
}

/// Executes `nexa query deps` (`PACKAGE_MANAGER.md §6.3`).
///
/// # Errors
/// Returns [`PkgError`] if manifest parsing or resolution fails.
pub fn query_deps(project_dir: &Path, options: &QueryOptions) -> Result<DepsQueryResult, PkgError> {
    let resolved = resolve_project(project_dir, &options.resolve)?;
    let target_triple = options.resolve.target_triple.clone().unwrap_or_else(|| {
        let ctx = crate::cfg::TargetContext::host_default();
        format!("{}-{}-{}", ctx.target_arch, ctx.target_os, ctx.target_env)
    });
    let mut nodes = Vec::new();
    for pkg in &resolved.resolution.packages {
        let sha256 = pkg.archive_sha256.as_ref().map(|h| {
            if h.starts_with("sha256:") {
                h.clone()
            } else {
                format!("sha256:{h}")
            }
        });
        nodes.push(DepGraphNode {
            name: pkg.name.clone(),
            version: pkg.version.to_string(),
            source: pkg.origin.lockfile_source(),
            sha256,
            features: pkg.features.iter().cloned().collect(),
            dependencies: pkg.dependencies.clone(),
            patched_from: pkg.patched_from.clone(),
        });
    }
    Ok(DepsQueryResult {
        schema: QUERY_DEPS_SCHEMA_V1.to_string(),
        root: resolved.manifest.name,
        root_version: resolved.manifest.version,
        target_triple,
        lockfile_in_sync: !resolved.lockfile_changed,
        nodes,
    })
}

/// Executes `nexa query targets` (`PACKAGE_MANAGER.md §6.3`).
///
/// # Errors
/// Returns [`PkgError`] if `nexa.toml` cannot be read or parsed.
pub fn query_targets(
    project_dir: &Path,
    _options: &QueryOptions,
) -> Result<TargetsQueryResult, PkgError> {
    let manifest_path = project_dir.join("nexa.toml");
    let src = std::fs::read_to_string(&manifest_path).map_err(|e| {
        PkgError::new(
            E0848,
            format!("cannot read manifest `{}`: {e}", manifest_path.display()),
        )
        .with_path(&manifest_path)
    })?;
    let manifest = parse_manifest(&manifest_path, &src)?;
    let mut targets = Vec::new();
    collect_manifest_targets(&manifest, &mut targets);
    targets.sort_by(|a, b| (&a.package, &a.kind, &a.name).cmp(&(&b.package, &b.kind, &b.name)));
    Ok(TargetsQueryResult {
        schema: QUERY_TARGETS_SCHEMA_V1.to_string(),
        root: manifest.name.clone(),
        targets,
    })
}

fn collect_manifest_targets(manifest: &Manifest, out: &mut Vec<TargetInfo>) {
    let features: Vec<String> = manifest.features.keys().cloned().collect();
    let cfg_conditions: Vec<String> = manifest.target_dependencies.keys().cloned().collect();
    let profile = manifest.runtime.as_str().to_string();

    if let Some(lib) = &manifest.lib {
        out.push(TargetInfo {
            package: manifest.name.clone(),
            name: lib.name.clone(),
            kind: "lib".to_string(),
            path: lib.path.to_string_lossy().to_string(),
            runtime_profile: profile.clone(),
            edition: manifest.edition.clone(),
            features: features.clone(),
            cfg_conditions: cfg_conditions.clone(),
        });
    }
    for bin in &manifest.bins {
        out.push(TargetInfo {
            package: manifest.name.clone(),
            name: bin.name.clone(),
            kind: "bin".to_string(),
            path: bin.path.to_string_lossy().to_string(),
            runtime_profile: profile.clone(),
            edition: manifest.edition.clone(),
            features: features.clone(),
            cfg_conditions: cfg_conditions.clone(),
        });
    }
    // Library targets automatically expose a `test` target in package mode.
    if let Some(lib) = &manifest.lib {
        out.push(TargetInfo {
            package: manifest.name.clone(),
            name: format!("{}_tests", lib.name),
            kind: "test".to_string(),
            path: lib.path.to_string_lossy().to_string(),
            runtime_profile: profile,
            edition: manifest.edition.clone(),
            features,
            cfg_conditions,
        });
    }
}

/// Executes `nexa query symbols [--path <file>]` (`PACKAGE_MANAGER.md §6.3`).
///
/// Enforces workspace containment when `project_dir/nexa.toml` exists (rejects path escape via `..`).
///
/// # Errors
/// Returns [`PkgError`] if no target file exists, path escapes workspace root, or file cannot be read.
pub fn query_symbols(
    project_dir: &Path,
    options: &QueryOptions,
) -> Result<SymbolsQueryResult, PkgError> {
    let root_canon = project_dir
        .canonicalize()
        .unwrap_or_else(|_| project_dir.to_path_buf());

    let chosen: PathBuf = if let Some(rel) = &options.symbol_path {
        let candidate = if rel.is_absolute() {
            rel.clone()
        } else {
            project_dir.join(rel)
        };
        if root_canon.join("nexa.toml").is_file() {
            let cand_canon = candidate.canonicalize().map_err(|e| {
                PkgError::new(
                    E0848,
                    format!("cannot read source file `{}`: {e}", candidate.display()),
                )
                .with_path(&candidate)
            })?;
            if !cand_canon.starts_with(&root_canon) {
                return Err(PkgError::new(
                    E0848,
                    format!(
                        "symbol query path `{}` escapes workspace root `{}`",
                        rel.display(),
                        root_canon.display()
                    ),
                )
                .with_path(rel));
            }
            cand_canon
        } else {
            candidate
        }
    } else {
        // Default to src/lib.nx or src/main.nx inside project_dir.
        let lib = project_dir.join("src").join("lib.nx");
        let main = project_dir.join("src").join("main.nx");
        if lib.is_file() {
            lib
        } else if main.is_file() {
            main
        } else {
            return Err(PkgError::new(
                E0848,
                format!(
                    "no source file specified and neither `src/lib.nx` nor `src/main.nx` exists in `{}`",
                    project_dir.display()
                ),
            ));
        }
    };

    let src = std::fs::read_to_string(&chosen).map_err(|e| {
        PkgError::new(
            E0848,
            format!("cannot read source file `{}`: {e}", chosen.display()),
        )
        .with_path(&chosen)
    })?;
    let mut sm = SourceMap::new();
    let fid = sm.add_file(chosen.clone(), src.clone());
    let parsed = nexa_parser::parse(fid, &src, Surface::Mixed);

    let rel_display = chosen
        .strip_prefix(&root_canon)
        .unwrap_or(&chosen)
        .to_string_lossy()
        .replace('\\', "/");

    let mut symbols = Vec::new();
    for item in &parsed.program.items {
        if let Some(sym) = symbol_from_item(item, &src) {
            symbols.push(sym);
        }
    }

    Ok(SymbolsQueryResult {
        schema: QUERY_SYMBOLS_SCHEMA_V1.to_string(),
        file: rel_display,
        recovered: parsed.program.recovered,
        symbols,
    })
}

fn line_col(src: &str, offset: nexa_source::ByteOffset) -> (u32, u32) {
    let mut line = 1u32;
    let mut col = 1u32;
    for (idx, ch) in src.char_indices() {
        if idx >= offset.0 as usize {
            break;
        }
        if ch == '\n' {
            line += 1;
            col = 1;
        } else {
            col += 1;
        }
    }
    (line, col)
}

fn type_brief(ty: &nexa_ast::Type) -> String {
    match &ty.kind {
        nexa_ast::TypeKind::Never => "!".to_string(),
        nexa_ast::TypeKind::Path(p) => p.display_name(),
        nexa_ast::TypeKind::Reference { inner, .. } => format!("&{}", type_brief(inner)),
        nexa_ast::TypeKind::Pointer { mutable, inner } => {
            if *mutable {
                format!("*mut {}", type_brief(inner))
            } else {
                format!("*const {}", type_brief(inner))
            }
        }
        nexa_ast::TypeKind::Tuple(ts) => {
            let parts: Vec<String> = ts.iter().map(type_brief).collect();
            format!("({})", parts.join(", "))
        }
        nexa_ast::TypeKind::Error => "<error>".to_string(),
        _ => "<type>".to_string(),
    }
}

fn symbol_from_item(item: &Item, src: &str) -> Option<SymbolInfo> {
    let (line, column) = line_col(src, item.span.start);
    let visibility = match item.visibility {
        Visibility::Public => "public".to_string(),
        Visibility::Private => "private".to_string(),
    };
    let (kind, name) = match &item.kind {
        ItemKind::Function(f) => (
            if f.is_async { "async fn" } else { "fn" }.to_string(),
            f.name.clone(),
        ),
        ItemKind::Struct(s) => ("struct".to_string(), s.name.clone()),
        ItemKind::Enum(e) => ("enum".to_string(), e.name.clone()),
        ItemKind::Trait(t) => ("trait".to_string(), t.name.clone()),
        ItemKind::Impl(i) => ("impl".to_string(), type_brief(&i.self_type)),
        ItemKind::TypeAlias(t) => ("type".to_string(), t.name.clone()),
        ItemKind::Const(c) => ("const".to_string(), c.name.clone()),
        ItemKind::Module(m) => ("module".to_string(), m.name.clone()),
        ItemKind::Use(u) => ("use".to_string(), u.path.segments.join("::")),
        ItemKind::Extern(_) => ("extern".to_string(), "extern".to_string()),
        ItemKind::Component(c) => ("component".to_string(), c.name.clone()),
        ItemKind::Error => return None,
    };
    Some(SymbolInfo {
        name,
        kind,
        visibility,
        line,
        column,
    })
}

const _: fn(BTreeSet<String>) -> usize = |s| s.len();
