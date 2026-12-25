//! Backend 0 (`ADR-0003`): strict ISO C11 native code generator implementing
//! [`nexa_codegen::CodegenBackend`].

#![forbid(unsafe_code)]
#![warn(missing_debug_implementations)]

mod debug_map;
mod emit;

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use nexa_codegen::{
    ArtifactMetadata, CodegenBackend, CodegenOptions, CodegenOutput, E_LINK, TargetSpec,
    compile_c_artifact, discover_toolchain, sha256,
};
use nexa_diag::{Diagnostic, Diagnostics, Stage};
use nexa_mir::VerifiedMir;
use nexa_source::SourceMap;

pub use debug_map::{
    DEBUG_MAP_SCHEMA_V1, DebugMapManifest, DebugSymbolEntry, SourceToCLine, build_debug_map,
};
pub use emit::emit_c11;

/// Emits strict ISO C11 source together with a deterministic [`DebugMapManifest`].
///
/// # Errors
/// Returns [`Diagnostics`] if C11 emission fails.
pub fn emit_c11_with_debug_map(
    mir: &VerifiedMir,
    sources: &SourceMap,
    options: &CodegenOptions,
) -> Result<(String, Vec<String>, DebugMapManifest), Diagnostics> {
    let (c_src, exported_symbols) = emit_c11(mir, sources, options)?;
    let map = build_debug_map(mir, sources, &c_src, options);
    Ok((c_src, exported_symbols, map))
}

static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

/// Strict ISO C11 backend (`ADR-0003` Backend 0).
#[derive(Clone, Copy, Debug, Default)]
pub struct C11Backend;

impl CodegenBackend for C11Backend {
    fn name(&self) -> &'static str {
        "c11"
    }

    fn supports_target(&self, _target: &TargetSpec) -> bool {
        // C11 can target any architecture/OS with an available C11 toolchain;
        // only `x86_64-unknown-linux-gnu` is verified end-to-end in Phase 05.
        true
    }

    fn emit_and_link(
        &self,
        mir: &VerifiedMir,
        sources: &SourceMap,
        options: &CodegenOptions,
    ) -> Result<CodegenOutput, Diagnostics> {
        let t_cg = Instant::now();
        let (c_src, exported_symbols) = emit_c11(mir, sources, options)?;
        let codegen_c_ms = t_cg.elapsed().as_secs_f64() * 1000.0;

        let should_build_debug_map = options.emit_debug_map
            || (options.profile == nexa_codegen::BuildProfile::Debug
                && options.line_directives
                && !options.strip);
        let debug_map_json = if should_build_debug_map {
            Some(build_debug_map(mir, sources, &c_src, options).to_json())
        } else {
            None
        };

        if let Some(c_out) = &options.emit_c_path {
            if let Some(parent) = c_out.parent().filter(|p| !p.as_os_str().is_empty()) {
                fs::create_dir_all(parent).map_err(|e| {
                    link_err(format!(
                        "failed to create directory `{}`: {e}",
                        parent.display()
                    ))
                })?;
            }
            fs::write(c_out, &c_src).map_err(|e| {
                link_err(format!(
                    "failed to write emitted C source `{}`: {e}",
                    c_out.display()
                ))
            })?;
        }

        let toolchain =
            discover_toolchain(options.cc.as_deref(), &options.target).map_err(link_err)?;

        // Reproducible builds use a fixed C file name inside a per-invocation
        // scratch directory whose path is prefix-mapped away by the linker
        // driver, so no PID or temp path can leak into the artifact.
        let mut scratch_dir: Option<PathBuf> = None;
        let temp_c: PathBuf = if let Some(c_out) = &options.emit_c_path {
            c_out.clone()
        } else if options.reproducible {
            let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir().join(format!("nexa-build-{}-{seq}", std::process::id()));
            fs::create_dir_all(&dir).map_err(|e| {
                link_err(format!(
                    "failed to create build scratch directory `{}`: {e}",
                    dir.display()
                ))
            })?;
            scratch_dir = Some(dir.clone());
            dir.join("nexa_build.c")
        } else {
            let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
            std::env::temp_dir().join(format!("nexa_{}_{}.c", std::process::id(), seq))
        };
        if options.emit_c_path.is_none() {
            fs::write(&temp_c, &c_src).map_err(|e| {
                link_err(format!(
                    "failed to write temporary C source `{}`: {e}",
                    temp_c.display()
                ))
            })?;
        }

        let t_link = Instant::now();
        let link_res = compile_c_artifact(&toolchain, &temp_c, options);
        let cc_link_ms = t_link.elapsed().as_secs_f64() * 1000.0;
        if options.emit_c_path.is_none() && !options.keep_temps {
            let _ = fs::remove_file(&temp_c);
            if let Some(dir) = &scratch_dir {
                let _ = fs::remove_dir_all(dir);
            }
        }
        let link = link_res.map_err(link_err)?;

        let bytes = fs::read(&options.output_path).map_err(|e| {
            link_err(format!(
                "failed to read emitted artifact `{}`: {e}",
                options.output_path.display()
            ))
        })?;
        let digest = sha256::hex(&bytes);
        let size_bytes = bytes.len() as u64;
        let file_name = options
            .output_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("artifact")
            .to_string();

        let metadata = ArtifactMetadata {
            schema_version: 1,
            compiler_version: env!("CARGO_PKG_VERSION").into(),
            backend: self.name().into(),
            toolchain_version: toolchain.version_line,
            target: options.target.triple.raw.clone(),
            target_tier: options.target.support_tier.as_str().into(),
            profile: options.profile.as_str().into(),
            opt_level: format!("{:?}", options.opt_level),
            overflow: options.overflow.as_str().into(),
            artifact_kind: options.artifact_kind.as_str().into(),
            file_name,
            size_bytes,
            sha256: digest.clone(),
            exported_symbols,
            mir_functions: mir.program().functions.len(),
            runtime_profile: options.runtime_profile.as_str().into(),
            opt_stats: options.opt_stats.clone(),
        };

        let warnings = if link.stderr.trim().is_empty() {
            Vec::new()
        } else {
            vec![link.stderr.trim().to_string()]
        };

        Ok(CodegenOutput {
            artifact_path: options.output_path.clone(),
            artifact_kind: options.artifact_kind,
            backend_name: self.name(),
            target: options.target.triple.clone(),
            sha256: digest,
            size_bytes,
            emitted_c: Some(c_src),
            metadata,
            warnings,
            debug_map_json,
            codegen_c_ms,
            cc_link_ms,
        })
    }
}

fn link_err(msg: String) -> Diagnostics {
    let mut d = Diagnostics::new();
    d.push(Diagnostic::error_without_span(E_LINK, Stage::Link, msg));
    d
}
