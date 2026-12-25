//! In-memory workspace document store and stateless analysis snapshots for
//! `nexa-lsp` (`LSP_DEBUGGER_PROFILER.md §3.1`).
//!
//! Unsaved editor buffers remain strictly in memory and NEVER write to disk
//! without explicit user-approved edits. Frozen `nexa-parser`, `nexa-sema`,
//! and `nexa-hir` are consumed exclusively through public APIs.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use nexa_ast::{Program, Surface};
use nexa_diag::Diagnostic;
use nexa_lexer::lex;
use nexa_parser::parse;
use nexa_sema::model::SourceUnit;
use nexa_sema::{AnalysisConfig, AnalysisOutput, analyze_full_with_config};
use nexa_source::{FileId, SourceMap};

use crate::position::{LspRange, PositionEncoding, file_uri_to_path, range_to_byte_offsets};

/// Hard cap on workspace `.nx` files scanned under `--root` (bounded resource usage).
pub const MAX_WORKSPACE_FILES: usize = 256;
/// Hard cap on a single `.nx` file loaded from disk (`1 MiB`).
pub const MAX_FILE_BYTES: usize = 1024 * 1024;

/// One document tracked by the LSP server (either open in memory or loaded from disk).
#[derive(Clone, Debug)]
pub struct Document {
    /// Normalized `file://` URI.
    pub uri: String,
    /// Normalized path on disk.
    pub path: PathBuf,
    /// Authoritative UTF-8 source text.
    pub text: String,
    /// LSP document version (monotonically updated by `didOpen`/`didChange`).
    pub version: i64,
    /// LSP language identifier (`"nexa"`).
    pub language_id: String,
    /// True iff currently open in the editor (`didOpen` .. `didClose`).
    pub open: bool,
}

/// One analyzed file inside an [`AnalysisSnapshot`].
#[derive(Clone, Debug)]
pub struct ParsedFile {
    /// Source map file handle.
    pub file_id: FileId,
    /// File path.
    pub path: PathBuf,
    /// Full UTF-8 source text.
    pub text: String,
    /// Parsed AST program.
    pub program: Program,
    /// Lex + parse diagnostics produced for this file.
    pub parse_diagnostics: Vec<Diagnostic>,
}

impl ParsedFile {
    /// Zero-based UTF-8 byte offsets of line starts in `self.text`.
    #[must_use]
    pub fn line_starts(&self) -> Vec<u32> {
        let mut starts = vec![0u32];
        let bytes = self.text.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] == b'\n' {
                starts.push((i + 1) as u32);
            } else if bytes[i] == b'\r' {
                if bytes.get(i + 1) == Some(&b'\n') {
                    i += 1;
                }
                starts.push((i + 1) as u32);
            }
            i += 1;
        }
        starts
    }
}

/// Complete deterministic analysis snapshot covering a target document and its
/// in-memory / workspace sibling `.nx` files.
#[derive(Debug)]
pub struct AnalysisSnapshot {
    /// Shared source map covering every file in this snapshot.
    pub sources: SourceMap,
    /// Files included in this snapshot, keyed by canonicalized/normalized path.
    pub files: Vec<ParsedFile>,
    /// Index of files by path.
    pub by_path: BTreeMap<PathBuf, usize>,
    /// Semantic analysis output (populated whenever no parse errors occurred across units).
    pub analysis: Option<AnalysisOutput>,
    /// Combined lex/parse diagnostics across files.
    pub parse_diagnostics: Vec<Diagnostic>,
}

impl AnalysisSnapshot {
    /// Returns the parsed file entry for `path`.
    #[must_use]
    pub fn file_by_path(&self, path: &Path) -> Option<&ParsedFile> {
        let idx = self.by_path.get(path)?;
        self.files.get(*idx)
    }

    /// Returns the parsed file entry for `file_id`.
    #[must_use]
    pub fn file_by_id(&self, file_id: FileId) -> Option<&ParsedFile> {
        self.files.iter().find(|f| f.file_id == file_id)
    }

    /// Returns all diagnostics across parse and sema passes.
    #[must_use]
    pub fn all_diagnostics(&self) -> Vec<Diagnostic> {
        let mut all = Vec::new();
        all.extend(self.parse_diagnostics.iter().cloned());
        if let Some(a) = &self.analysis {
            all.extend(a.diagnostics.as_slice().iter().cloned());
        }
        all
    }

    /// Returns diagnostics attached to `file_id` (including secondary labels).
    #[must_use]
    pub fn diagnostics_for_file(&self, file_id: FileId) -> Vec<Diagnostic> {
        self.all_diagnostics()
            .into_iter()
            .filter(|d| {
                d.primary_span.is_some_and(|s| s.file == file_id)
                    || d.secondary_labels.iter().any(|l| l.span.file == file_id)
            })
            .collect()
    }
}

/// One `TextDocumentContentChangeEvent` from `textDocument/didChange`.
#[derive(Clone, Debug)]
pub enum ContentChange {
    /// Full document replacement (no `range` field).
    Full(String),
    /// Incremental range edit (`range` + `text`).
    Incremental { range: LspRange, text: String },
}

/// In-memory workspace state owned by [`crate::server::LspServer`].
#[derive(Debug)]
pub struct WorkspaceState {
    /// Workspace root directory.
    pub root_dir: PathBuf,
    /// Optional explicit surface override (otherwise detected from `nexa.toml` / source).
    pub surface_override: Option<Surface>,
    /// Negotiated position encoding (`utf-16` default, or `utf-8`).
    pub position_encoding: PositionEncoding,
    /// Open editor buffers (`didOpen`..`didClose`).
    pub open_docs: BTreeMap<PathBuf, Document>,
    /// Discovered workspace `.nx` files on disk (path -> text).
    pub disk_files: BTreeMap<PathBuf, String>,
}

impl WorkspaceState {
    /// Creates a new workspace state rooted at `root_dir`.
    #[must_use]
    pub fn new(root_dir: PathBuf, surface_override: Option<Surface>) -> Self {
        let root_norm = normalize_path(&root_dir);
        Self {
            root_dir: root_norm,
            surface_override,
            position_encoding: PositionEncoding::Utf16,
            open_docs: BTreeMap::new(),
            disk_files: BTreeMap::new(),
        }
    }

    /// Scans `self.root_dir` for `.nx` source files up to [`MAX_WORKSPACE_FILES`].
    pub fn discover_workspace_files(&mut self) {
        let mut found = Vec::new();
        collect_nx_files(&self.root_dir, &mut found, MAX_WORKSPACE_FILES);
        found.sort();
        for path in found {
            if let Ok(meta) = fs::metadata(&path)
                && meta.len() as usize <= MAX_FILE_BYTES
                && let Ok(text) = fs::read_to_string(&path)
            {
                self.disk_files.insert(normalize_path(&path), text);
            }
        }
    }

    /// Stores or replaces an open document (`textDocument/didOpen`).
    ///
    /// # Errors
    /// Returns an error if `uri` is not a valid `file://` URI.
    pub fn open_document(
        &mut self,
        uri: &str,
        language_id: String,
        version: i64,
        text: String,
    ) -> Result<PathBuf, String> {
        let path = normalize_path(&file_uri_to_path(uri)?);
        let doc = Document {
            uri: uri.to_string(),
            path: path.clone(),
            text,
            version,
            language_id,
            open: true,
        };
        self.open_docs.insert(path.clone(), doc);
        Ok(path)
    }

    /// Applies full or incremental changes (`textDocument/didChange`) strictly in memory.
    ///
    /// # Errors
    /// Returns an error if `uri` is invalid or document is not open.
    pub fn change_document(
        &mut self,
        uri: &str,
        version: i64,
        changes: Vec<ContentChange>,
    ) -> Result<PathBuf, String> {
        let path = normalize_path(&file_uri_to_path(uri)?);
        let enc = self.position_encoding;
        let doc = self
            .open_docs
            .get_mut(&path)
            .ok_or_else(|| format!("document not open: `{uri}`"))?;
        for change in changes {
            match change {
                ContentChange::Full(text) => {
                    doc.text = text;
                }
                ContentChange::Incremental { range, text } => {
                    let (start, end) = range_to_byte_offsets(&doc.text, range, enc);
                    let mut next = String::with_capacity(
                        doc.text.len().saturating_sub(end - start) + text.len(),
                    );
                    next.push_str(&doc.text[..start]);
                    next.push_str(&text);
                    next.push_str(&doc.text[end..]);
                    doc.text = next;
                }
            }
        }
        doc.version = version;
        Ok(path)
    }

    /// Handles `textDocument/didSave` (updates in-memory text if supplied; never writes unrequested disk bytes).
    ///
    /// # Errors
    /// Returns an error if `uri` is not a valid `file://` URI.
    pub fn save_document(&mut self, uri: &str, text: Option<String>) -> Result<PathBuf, String> {
        let path = normalize_path(&file_uri_to_path(uri)?);
        if let Some(new_text) = text {
            if let Some(doc) = self.open_docs.get_mut(&path) {
                doc.text = new_text.clone();
            }
            self.disk_files.insert(path.clone(), new_text);
        } else if let Some(doc) = self.open_docs.get(&path) {
            self.disk_files.insert(path.clone(), doc.text.clone());
        }
        Ok(path)
    }

    /// Closes a document (`textDocument/didClose`), reverting to disk content if present.
    ///
    /// # Errors
    /// Returns an error if `uri` is not a valid `file://` URI.
    pub fn close_document(&mut self, uri: &str) -> Result<PathBuf, String> {
        let path = normalize_path(&file_uri_to_path(uri)?);
        self.open_docs.remove(&path);
        if let Ok(text) = fs::read_to_string(&path) {
            self.disk_files.insert(path.clone(), text);
        } else {
            self.disk_files.remove(&path);
        }
        Ok(path)
    }

    /// Resolves the current text of `path` (preferring unsaved open buffer, then disk cache, then filesystem).
    #[must_use]
    pub fn text_for_path(&self, path: &Path) -> Option<String> {
        let norm = normalize_path(path);
        if let Some(doc) = self.open_docs.get(&norm) {
            return Some(doc.text.clone());
        }
        if let Some(text) = self.disk_files.get(&norm) {
            return Some(text.clone());
        }
        if let Ok(text) = fs::read_to_string(&norm) {
            return Some(text);
        }
        None
    }

    /// Returns all known `.nx` paths (open buffers + discovered workspace files), sorted deterministically.
    #[must_use]
    pub fn all_known_paths(&self) -> Vec<PathBuf> {
        let mut set = std::collections::BTreeSet::new();
        for p in self.open_docs.keys() {
            set.insert(p.clone());
        }
        for p in self.disk_files.keys() {
            set.insert(p.clone());
        }
        let mut list: Vec<PathBuf> = set.into_iter().collect();
        list.sort();
        list
    }

    /// Detects the Nexa surface for `path` from explicit override, `nexa.toml`, or source text.
    #[must_use]
    pub fn detect_surface(&self, path: &Path, source: &str) -> Surface {
        if let Some(s) = self.surface_override {
            return s;
        }
        if let Some(root_surface) = detect_manifest_surface(&self.root_dir) {
            return root_surface;
        }
        if let Some(parent) = path.parent()
            && let Some(dir_surface) = detect_manifest_surface(parent)
        {
            return dir_surface;
        }
        // Heuristic matching Nexa surface defaults: explicit `fn`/`struct` style uses Compact or Mixed.
        let trimmed = source.trim_start();
        if trimmed.starts_with("pro ")
            || source.contains("\npub fn ")
            || source.starts_with("pub fn ")
        {
            Surface::Pro
        } else {
            Surface::Compact
        }
    }

    /// Builds a fresh deterministic [`AnalysisSnapshot`] including `target_path`
    /// plus open/workspace sibling `.nx` files.
    #[must_use]
    pub fn analyze_snapshot(&self, target_path: &Path) -> AnalysisSnapshot {
        let norm_target = normalize_path(target_path);
        let mut paths = Vec::new();
        paths.push(norm_target.clone());
        for p in self.all_known_paths() {
            if p != norm_target && paths.len() < 64 {
                // Include open files and siblings in the same directory / workspace.
                if self.open_docs.contains_key(&p) || self.is_relevant_sibling(&norm_target, &p) {
                    paths.push(p);
                }
            }
        }

        let mut sources = SourceMap::new();
        let mut parsed_files = Vec::new();
        let mut by_path = BTreeMap::new();
        let mut units = Vec::new();
        let mut parse_diagnostics = Vec::new();
        let mut has_parse_errors = false;

        for path in paths {
            let text = self.text_for_path(&path).unwrap_or_default();
            let file_id = sources.add_file(path.clone(), text.clone());
            let surface = self.detect_surface(&path, &text);
            let lex_res = lex(file_id, &text);
            let parse_res = parse(file_id, &text, surface);
            let mut diags = Vec::new();
            diags.extend(lex_res.diagnostics.as_slice().iter().cloned());
            diags.extend(parse_res.diagnostics.as_slice().iter().cloned());
            if diags
                .iter()
                .any(|d| d.severity == nexa_diag::Severity::Error)
                || parse_res.program.recovered
            {
                has_parse_errors = true;
            }
            parse_diagnostics.extend(diags.iter().cloned());

            let module_path = derive_module_path(&self.root_dir, &path);
            by_path.insert(path.clone(), parsed_files.len());
            units.push(SourceUnit {
                file: file_id,
                module_path,
                program: parse_res.program.clone(),
            });
            parsed_files.push(ParsedFile {
                file_id,
                path,
                text,
                program: parse_res.program,
                parse_diagnostics: diags,
            });
        }

        let analysis = if !has_parse_errors && !units.is_empty() {
            let config = AnalysisConfig::default();
            let default_surface = self.surface_override.unwrap_or(Surface::Compact);
            Some(analyze_full_with_config(
                units,
                &mut sources,
                default_surface,
                &config,
            ))
        } else {
            None
        };

        AnalysisSnapshot {
            sources,
            files: parsed_files,
            by_path,
            analysis,
            parse_diagnostics,
        }
    }

    fn is_relevant_sibling(&self, target: &Path, candidate: &Path) -> bool {
        let tdir = target.parent().unwrap_or(&self.root_dir);
        let cdir = candidate.parent().unwrap_or(&self.root_dir);
        cdir == tdir || candidate.starts_with(self.root_dir.join("src"))
    }
}

/// Normalizes `.` / `..` components purely lexically without requiring existence.
#[must_use]
pub fn normalize_path(path: &Path) -> PathBuf {
    use std::path::Component;
    let mut out = PathBuf::new();
    for c in path.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

fn derive_module_path(root_dir: &Path, path: &Path) -> Vec<String> {
    let rel = path.strip_prefix(root_dir).unwrap_or(path);
    let mut segs = Vec::new();
    for comp in rel.components() {
        let s = comp.as_os_str().to_string_lossy();
        let clean = s.strip_suffix(".nx").unwrap_or(&s);
        if clean.is_empty() || clean == "src" || clean == "main" || clean == "lib" {
            continue;
        }
        segs.push(clean.to_string());
    }
    segs
}

fn detect_manifest_surface(dir: &Path) -> Option<Surface> {
    let manifest_path = dir.join("nexa.toml");
    let text = fs::read_to_string(manifest_path).ok()?;
    for line in text.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("surface") {
            let val = rest
                .trim_start()
                .strip_prefix('=')?
                .trim()
                .trim_matches('"');
            return match val {
                "compact" => Some(Surface::Compact),
                "pro" => Some(Surface::Pro),
                "mixed" => Some(Surface::Mixed),
                _ => None,
            };
        }
    }
    None
}

fn collect_nx_files(dir: &Path, out: &mut Vec<PathBuf>, limit: usize) {
    if out.len() >= limit || !dir.is_dir() {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut children: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    children.sort();
    for path in children {
        if out.len() >= limit {
            break;
        }
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if path.is_dir() {
            if matches!(
                name,
                ".git" | "target" | ".nexa" | "node_modules" | "vendor" | "dist" | "build"
            ) {
                continue;
            }
            collect_nx_files(&path, out, limit);
        } else if path.extension().and_then(|e| e.to_str()) == Some("nx") {
            out.push(normalize_path(&path));
        }
    }
}
