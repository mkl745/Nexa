//! Deterministic `nexa.debug.map/v1` generator (`LSP_DEBUGGER_PROFILER.md §4.2, §6.1`).
//!
//! Derived strictly from `VerifiedMir`, `SourceMap`, `CodegenOptions`, and emitted C11 text
//! without modifying frozen `nexa-hir` or `nexa-sema`.
//!
//! Honesty guarantees (`ADR-0045`):
//! - Explicitly records `backend: "c11"` and `debug_info_mode: "c11-line-directives-plus-host-g"`
//!   (or `"c11-line-directives-only"` / `"stripped"` when flags differ).
//! - Explicitly sets `inspectable_in_host_debugger: false` on every Nexa symbol and lists
//!   lowered runtime/drop/clone glue under `unavailable_in_debug_info`.

use std::collections::BTreeSet;
use std::fmt::Write;

use nexa_codegen::CodegenOptions;
use nexa_mir::VerifiedMir;
use nexa_source::SourceMap;

/// Canonical schema identifier for Nexa debug source/symbol maps.
pub const DEBUG_MAP_SCHEMA_V1: &str = "nexa.debug.map/v1";

/// One source `.nx` line ↔ generated C11 line mapping derived from `#line` directives.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SourceToCLine {
    /// Source path as written into the C11 `#line` directive.
    pub nx_path: String,
    /// 1-based Nexa source line.
    pub nx_line: u32,
    /// 1-based generated C11 line where the directive took effect.
    pub c_line: u32,
}

/// One Nexa symbol ↔ emitted C11 symbol mapping in `nexa.debug.map/v1`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DebugSymbolEntry {
    /// Qualified Nexa function symbol name.
    pub qualified_name: String,
    /// Emitted C11 identifier (`nx_u_<name>` or mangled internal name).
    pub c_symbol: String,
    /// Rendered Nexa signature summary (honestly noting C11 ABI lowering).
    pub nx_type: String,
    /// Source file path defining this function.
    pub nx_path: String,
    /// 1-based Nexa source line of the function.
    pub nx_line: u32,
    /// Always `false` in Stage D1: generated C11 variables do not map to native Nexa DWARF inspection.
    pub inspectable_in_host_debugger: bool,
    /// Explicit availability status (`"line_mapped_c11"` or `"unavailable_in_debug_info"`).
    pub status: String,
}

/// Deterministic `nexa.debug.map/v1` document (`LSP_DEBUGGER_PROFILER.md §6.1`).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DebugMapManifest {
    /// Always `"nexa.debug.map/v1"`.
    pub schema: String,
    /// Compiler crate version.
    pub compiler_version: String,
    /// Codegen backend (`"c11"`).
    pub backend: String,
    /// Honest debug-info mode descriptor.
    pub debug_info_mode: String,
    /// Active build profile (`"debug"` or `"release"`).
    pub profile: String,
    /// Whether `#line` directives were emitted into C11.
    pub line_directives: bool,
    /// Whether host `-g` debug symbols were compiled and not stripped.
    pub host_debug_symbols: bool,
    /// Explicit honesty limitations (never omitted or softened).
    pub limitations: Vec<String>,
    /// Deterministic `#line`-derived source↔C line table.
    pub source_to_c_lines: Vec<SourceToCLine>,
    /// Deterministic Nexa symbol ↔ C11 symbol table.
    pub symbols: Vec<DebugSymbolEntry>,
    /// Lowered temporaries / runtime glue unavailable in debug info.
    pub unavailable_in_debug_info: Vec<String>,
}

impl DebugMapManifest {
    /// Serializes this debug map to deterministic pretty-printed JSON (`nexa.debug.map/v1`).
    #[must_use]
    pub fn to_json(&self) -> String {
        let mut out = String::new();
        out.push_str("{\n");
        let _ = writeln!(out, "  \"schema\": \"{}\",", json_esc(&self.schema));
        let _ = writeln!(
            out,
            "  \"compiler_version\": \"{}\",",
            json_esc(&self.compiler_version)
        );
        let _ = writeln!(out, "  \"backend\": \"{}\",", json_esc(&self.backend));
        let _ = writeln!(
            out,
            "  \"debug_info_mode\": \"{}\",",
            json_esc(&self.debug_info_mode)
        );
        let _ = writeln!(out, "  \"profile\": \"{}\",", json_esc(&self.profile));
        let _ = writeln!(out, "  \"line_directives\": {},", self.line_directives);
        let _ = writeln!(
            out,
            "  \"host_debug_symbols\": {},",
            self.host_debug_symbols
        );
        out.push_str("  \"limitations\": [");
        for (i, lim) in self.limitations.iter().enumerate() {
            if i > 0 {
                out.push_str(", ");
            }
            let _ = write!(out, "\"{}\"", json_esc(lim));
        }
        out.push_str("],\n");

        if self.source_to_c_lines.is_empty() {
            out.push_str("  \"source_to_c_lines\": [],\n");
        } else {
            out.push_str("  \"source_to_c_lines\": [\n");
            for (i, entry) in self.source_to_c_lines.iter().enumerate() {
                let _ = write!(
                    out,
                    "    {{\"nx_path\": \"{}\", \"nx_line\": {}, \"c_line\": {}}}",
                    json_esc(&entry.nx_path),
                    entry.nx_line,
                    entry.c_line
                );
                if i + 1 < self.source_to_c_lines.len() {
                    out.push(',');
                }
                out.push('\n');
            }
            out.push_str("  ],\n");
        }

        if self.symbols.is_empty() {
            out.push_str("  \"symbols\": [],\n");
        } else {
            out.push_str("  \"symbols\": [\n");
            for (i, sym) in self.symbols.iter().enumerate() {
                let _ = write!(
                    out,
                    "    {{\"qualified_name\": \"{}\", \"c_symbol\": \"{}\", \"nx_type\": \"{}\", \"nx_path\": \"{}\", \"nx_line\": {}, \"inspectable_in_host_debugger\": {}, \"status\": \"{}\"}}",
                    json_esc(&sym.qualified_name),
                    json_esc(&sym.c_symbol),
                    json_esc(&sym.nx_type),
                    json_esc(&sym.nx_path),
                    sym.nx_line,
                    sym.inspectable_in_host_debugger,
                    json_esc(&sym.status)
                );
                if i + 1 < self.symbols.len() {
                    out.push(',');
                }
                out.push('\n');
            }
            out.push_str("  ],\n");
        }

        out.push_str("  \"unavailable_in_debug_info\": [");
        for (i, item) in self.unavailable_in_debug_info.iter().enumerate() {
            if i > 0 {
                out.push_str(", ");
            }
            let _ = write!(out, "\"{}\"", json_esc(item));
        }
        out.push_str("]\n");
        out.push_str("}\n");
        out
    }
}

/// Builds a deterministic `nexa.debug.map/v1` manifest from `verified`, `sources`,
/// the emitted C11 translation unit `c_src`, and `options`.
#[must_use]
pub fn build_debug_map(
    verified: &VerifiedMir,
    sources: &SourceMap,
    c_src: &str,
    options: &CodegenOptions,
) -> DebugMapManifest {
    let line_directives = options.line_directives;
    let host_debug_symbols = options.debug_info && !options.strip;
    let debug_info_mode = match (line_directives, host_debug_symbols) {
        (true, true) => "c11-line-directives-plus-host-g",
        (true, false) => "c11-line-directives-only",
        (false, true) => "host-g-without-line-directives",
        (false, false) => "disabled",
    }
    .to_string();

    // Scan emitted C11 text for `#line <N> "<path>"` directives (1-based C line).
    let mut line_entries = Vec::new();
    let mut seen_lines: BTreeSet<(String, u32, u32)> = BTreeSet::new();
    for (idx, line) in c_src.lines().enumerate() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("#line ") {
            let rest = rest.trim();
            if let Some((num_part, path_part)) = rest.split_once(char::is_whitespace)
                && let Ok(nx_line) = num_part.trim().parse::<u32>()
            {
                let path_raw = path_part.trim();
                let unquoted = path_raw
                    .strip_prefix('"')
                    .and_then(|s| s.strip_suffix('"'))
                    .unwrap_or(path_raw)
                    .replace("\\\"", "\"")
                    .replace("\\\\", "\\");
                let c_line = (idx as u32) + 2; // next C line is governed by #line
                if seen_lines.insert((unquoted.clone(), nx_line, c_line)) {
                    line_entries.push(SourceToCLine {
                        nx_path: unquoted,
                        nx_line,
                        c_line,
                    });
                }
            }
        }
    }

    // Walk VerifiedMir functions deterministically to build symbol table.
    let program = verified.program();
    let mut symbols = Vec::new();
    let mut unavailable = BTreeSet::new();
    unavailable.insert("nxr-core embedded C runtime helpers".to_string());
    unavailable.insert("nexa-ui embedded C runtime helpers (when linked)".to_string());
    unavailable.insert("drop/clone glue helpers (nx_drop_* / nx_clone_*)".to_string());
    unavailable.insert("lowered MIR temporaries and ownership tracking locals".to_string());

    for func in &program.functions {
        let (nx_path, nx_line) = if let Some(sf) = sources.get(func.span.file) {
            let lc = sf.line_column(func.span.start.0);
            (sf.path().display().to_string(), lc.line)
        } else {
            ("<generated>".to_string(), 0)
        };
        let qualified = if func.source_name.is_empty() {
            func.mangled_name.clone()
        } else if func.module_path.is_empty() {
            func.source_name.clone()
        } else {
            format!("{}::{}", func.module_path.join("::"), func.source_name)
        };
        let c_symbol = func.mangled_name.clone();
        let param_count = func.arg_count;
        let nx_type = format!("fn/{} params -> MIR C11 lowered", param_count);
        let status = if line_directives && host_debug_symbols {
            "line_mapped_c11".to_string()
        } else {
            "unavailable_in_debug_info".to_string()
        };
        symbols.push(DebugSymbolEntry {
            qualified_name: qualified,
            c_symbol,
            nx_type,
            nx_path,
            nx_line,
            // Honest ADR-0045 rule: generated C11 variable layout is NOT native Nexa DWARF inspection.
            inspectable_in_host_debugger: false,
            status,
        });
    }
    symbols.sort_by(|a, b| {
        (&a.nx_path, a.nx_line, &a.qualified_name, &a.c_symbol).cmp(&(
            &b.nx_path,
            b.nx_line,
            &b.qualified_name,
            &b.c_symbol,
        ))
    });

    DebugMapManifest {
        schema: DEBUG_MAP_SCHEMA_V1.to_string(),
        compiler_version: env!("CARGO_PKG_VERSION").to_string(),
        backend: "c11".to_string(),
        debug_info_mode,
        profile: options.profile.as_str().to_string(),
        line_directives,
        host_debug_symbols,
        limitations: vec![
            "generated-c-variable-layout-not-native-nexa-dwarf".to_string(),
            "no-dap-adapter".to_string(),
            "no-ownership-state-inspection".to_string(),
        ],
        source_to_c_lines: line_entries,
        symbols,
        unavailable_in_debug_info: unavailable.into_iter().collect(),
    }
}

fn json_esc(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use nexa_codegen::{ArtifactKind, BuildProfile, CodegenOptions};
    use nexa_hir::{lower_to_hir, verify_hir};
    use nexa_mir::{OptLevel, compile_hir_to_verified_mir};
    use nexa_sema::model::SourceUnit;
    use nexa_sema::{AnalysisConfig, analyze_full_with_config};
    use nexa_source::SourceMap;

    fn sample_verified_mir() -> (VerifiedMir, SourceMap) {
        let src = "pub fn helper(x: I32) -> I32 { x + 1 }\nfn main() -> I32 { helper(41) }\n";
        let mut sources = SourceMap::new();
        let fid = sources.add_file("hello.nx", src.to_string());
        let parsed = nexa_parser::parse(fid, src, nexa_ast::Surface::Compact);
        assert!(!parsed.diagnostics.has_errors());
        let unit = SourceUnit {
            file: fid,
            module_path: Vec::new(),
            program: parsed.program,
        };
        let mut analysis = analyze_full_with_config(
            vec![unit],
            &mut sources,
            nexa_ast::Surface::Compact,
            &AnalysisConfig::default(),
        );
        assert!(!analysis.diagnostics.has_errors());
        let (hir, hd) = lower_to_hir(&analysis);
        assert!(!hd.has_errors());
        assert!(!verify_hir(&hir).has_errors());
        let (verified, _) = compile_hir_to_verified_mir(&hir, OptLevel::O0).unwrap();
        analysis.units.clear();
        (verified, sources)
    }

    #[test]
    fn debug_map_parses_line_directives_and_marks_honest_limitations() {
        let (verified, sources) = sample_verified_mir();
        let opts = CodegenOptions::for_host("out.bin".into(), BuildProfile::Debug);
        let (c_src, exported, manifest) =
            crate::emit_c11_with_debug_map(&verified, &sources, &opts).unwrap();
        assert!(!exported.is_empty());
        assert!(c_src.contains("#line "));
        assert_eq!(manifest.schema, DEBUG_MAP_SCHEMA_V1);
        assert_eq!(manifest.backend, "c11");
        assert_eq!(manifest.profile, "debug");
        assert!(manifest.line_directives);
        assert!(manifest.host_debug_symbols);
        assert_eq!(manifest.debug_info_mode, "c11-line-directives-plus-host-g");
        assert!(!manifest.source_to_c_lines.is_empty());
        assert!(
            manifest
                .source_to_c_lines
                .iter()
                .any(|e| e.nx_path.contains("hello.nx"))
        );
        assert!(!manifest.symbols.is_empty());
        assert!(
            manifest
                .symbols
                .iter()
                .all(|s| !s.inspectable_in_host_debugger)
        );
        assert!(
            manifest
                .limitations
                .iter()
                .any(|l| l == "generated-c-variable-layout-not-native-nexa-dwarf")
        );
        assert!(!manifest.unavailable_in_debug_info.is_empty());
        let json = manifest.to_json();
        assert!(json.contains("\"schema\": \"nexa.debug.map/v1\""));
        assert!(json.contains("\"inspectable_in_host_debugger\": false"));
        assert_eq!(json, manifest.to_json());
    }

    #[test]
    fn debug_map_marks_stripped_release_build_honestly() {
        let (verified, sources) = sample_verified_mir();
        let mut opts = CodegenOptions::for_host("out.bin".into(), BuildProfile::Release);
        opts.artifact_kind = ArtifactKind::Executable;
        opts.debug_info = false;
        opts.strip = true;
        opts.line_directives = true;
        let manifest = build_debug_map(
            &verified,
            &sources,
            "#line 1 \"hello.nx\"\nint main(void){return 0;}\n",
            &opts,
        );
        assert!(!manifest.host_debug_symbols);
        assert_eq!(manifest.debug_info_mode, "c11-line-directives-only");
        assert!(
            manifest
                .symbols
                .iter()
                .all(|s| s.status == "unavailable_in_debug_info")
        );
    }
}
