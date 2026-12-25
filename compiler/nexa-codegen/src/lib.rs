//! Frozen codegen backend interface, target descriptions, toolchain discovery,
//! linking driver, and deterministic artifact metadata for Nexa (`ADR-0003`).
//!
//! Backends accept **only** [`nexa_mir::VerifiedMir`], enforcing at the Rust
//! type level that invalid MIR cannot enter code generation silently.

#![forbid(unsafe_code)]
#![warn(missing_debug_implementations)]

pub mod linker;
pub mod sha256;
pub mod target;

use std::fmt;
use std::path::PathBuf;

use nexa_diag::Diagnostics;
use nexa_mir::{OptLevel, OptStats, VerifiedMir};
use nexa_source::SourceMap;

pub use linker::{CompilerKind, LinkResult, Toolchain, compile_c_artifact, discover_toolchain};
pub use target::{
    Endianness, SupportTier, TargetArch, TargetEnv, TargetOs, TargetSpec, TargetTriple,
    known_targets,
};

/// Frozen backend trait ABI version (`ADR-0003`).
pub const CODEGEN_ABI_VERSION: u32 = 1;

/// Codegen error code: lowering/emission failure.
pub const E_CODEGEN: &str = "E0920";
/// Codegen/link error code: toolchain discovery or linker invocation failure.
pub const E_LINK: &str = "E0921";
/// Diagnostic code: feature requires a runtime profile not active in this build (`ADR-0006`).
pub const E_UNSUPPORTED_PROFILE: &str = "E0801";

/// Manifest runtime profile (`[runtime] profile`), carried through the
/// compile pipeline into codegen so availability checks (X-27) and artifact
/// metadata reflect the package's declared profile.
///
/// The mapping to available library modules follows `docs/ui/UI_LANGUAGE.md`
/// §1.5: the `ui` module follows the ordinary library-availability rule, so
/// `core` (which promises no allocator) cannot provide it. Which profiles
/// provide `ui` beyond that floor is a `STANDARD_LIBRARY_SPEC` §2 matter owned
/// by 9B/9G; the set below is the minimal implementation needed for X-27.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RuntimeProfile {
    /// `nxr-core` minimal runtime (manifest default).
    #[default]
    Core,
    /// Async runtime profile.
    Async,
    /// Server runtime profile.
    Server,
    /// Mobile runtime profile.
    Mobile,
    /// Development/test runtime profile.
    Dev,
}

impl RuntimeProfile {
    /// Lowercase name used in manifests and metadata.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Core => "core",
            Self::Async => "async",
            Self::Server => "server",
            Self::Mobile => "mobile",
            Self::Dev => "dev",
        }
    }

    /// Parses a manifest runtime profile name.
    #[must_use]
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "core" => Some(Self::Core),
            "async" => Some(Self::Async),
            "server" => Some(Self::Server),
            "mobile" => Some(Self::Mobile),
            "dev" => Some(Self::Dev),
            _ => None,
        }
    }

    /// Whether this profile provides the `ui` library module (X-27).
    ///
    /// `core` cannot: it promises no allocator and `ui::Node` trees allocate
    /// (`docs/ui/UI_LANGUAGE.md` §1.5). Every other profile does for the
    /// purposes of this Phase 09 check.
    #[must_use]
    pub const fn provides_ui(self) -> bool {
        !matches!(self, Self::Core)
    }
}

/// Emission-time message for a module that the active runtime profile does
/// not provide (`E0801`, X-27 wording from `docs/ui/UI_LANGUAGE.md` §11.2).
#[must_use]
pub fn module_unavailable_message(module: &str, profile: RuntimeProfile) -> String {
    format!(
        "module `{module}` is not available in profile `{}` (allocator-capable profile required)",
        profile.as_str()
    )
}

/// Build profile controlling default optimization, debug info, and stripping.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BuildProfile {
    /// Fast compilation, `-O0`, debug info on, unstripped.
    #[default]
    Debug,
    /// Optimized compilation, `-O2`, debug info off, optional strip.
    Release,
}

impl BuildProfile {
    /// Lowercase name for metadata and diagnostics.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Debug => "debug",
            Self::Release => "release",
        }
    }
}

/// Kind of native artifact to emit.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ArtifactKind {
    /// Standalone executable binary.
    #[default]
    Executable,
    /// Relocatable object file (`.o` / `.obj`).
    Object,
    /// Static archive (`.a` / `.lib`).
    StaticLib,
    /// Dynamic / shared library (`.so` / `.dylib` / `.dll`).
    SharedLib,
}

impl ArtifactKind {
    /// Lowercase name for CLI flags and metadata JSON.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Executable => "bin",
            Self::Object => "obj",
            Self::StaticLib => "staticlib",
            Self::SharedLib => "dylib",
        }
    }
}

/// Integer overflow semantics (`LANGUAGE_SPEC §5`: `Checked` is the default in
/// **all** profiles including release; `Wrap` is explicit opt-in).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OverflowMode {
    /// Panic/abort on signed or unsigned integer overflow (default).
    #[default]
    Checked,
    /// Two's-complement wrapping arithmetic (explicit opt-in).
    Wrap,
}

impl OverflowMode {
    /// Lowercase name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Checked => "checked",
            Self::Wrap => "wrap",
        }
    }
}

/// Runtime sanitizer enabled during native C compilation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sanitizer {
    /// AddressSanitizer (`-fsanitize=address`).
    Address,
    /// UndefinedBehaviorSanitizer (`-fsanitize=undefined`).
    Undefined,
}

impl Sanitizer {
    /// Lowercase name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Address => "address",
            Self::Undefined => "undefined",
        }
    }
}

/// Complete configuration passed to a [`CodegenBackend`].
#[derive(Clone, Debug)]
pub struct CodegenOptions {
    /// Target specification.
    pub target: TargetSpec,
    /// Build profile.
    pub profile: BuildProfile,
    /// Output artifact kind.
    pub artifact_kind: ArtifactKind,
    /// Optimization level applied to MIR and the backend compiler.
    pub opt_level: OptLevel,
    /// Integer overflow mode (`Checked` by default in all profiles).
    pub overflow: OverflowMode,
    /// Emit debug symbols (`-g`).
    pub debug_info: bool,
    /// Emit `#line` directives mapping back to `.nx` files.
    pub line_directives: bool,
    /// Strip symbols from executables / shared libraries after linking.
    pub strip: bool,
    /// Emit deterministic `nexa.debug.map/v1` JSON in [`CodegenOutput::debug_map_json`].
    pub emit_debug_map: bool,
    /// Sanitizers to enable.
    pub sanitizers: Vec<Sanitizer>,
    /// Final output artifact path.
    pub output_path: PathBuf,
    /// Optional explicit C compiler path (`--cc`).
    pub cc: Option<PathBuf>,
    /// Extra linker arguments forwarded to the linker.
    pub link_args: Vec<String>,
    /// If set, also write the generated C11 source to this path.
    pub emit_c_path: Option<PathBuf>,
    /// Keep temporary intermediate files for inspection.
    pub keep_temps: bool,
    /// Reproducible-build mode: when set, every path that can leak into the
    /// artifact (temporary C file name, build directory, absolute source
    /// paths) is normalized via `-ffile-prefix-map`, and the C compiler runs
    /// with a normalized environment (`LC_ALL=C`, `SOURCE_DATE_EPOCH`). Two
    /// builds of identical inputs from different working directories then
    /// produce byte-identical artifacts.
    pub reproducible: bool,
    /// Value exported as `SOURCE_DATE_EPOCH` to the C compiler when
    /// `reproducible` is set; defaults to `0` when `None`.
    pub source_date_epoch: Option<u64>,
    /// MIR optimization statistics to embed in artifact metadata.
    pub opt_stats: OptStats,
    /// Runtime profile declared by the package manifest (`[runtime] profile`).
    /// Controls library-availability checks at emission (X-27) and is recorded
    /// in artifact metadata. Defaults to [`RuntimeProfile::Core`], matching the
    /// manifest default.
    pub runtime_profile: RuntimeProfile,
}

impl CodegenOptions {
    /// Constructs default options for `output_path` targeting the host with the
    /// requested `profile`.
    #[must_use]
    pub fn for_host(output_path: PathBuf, profile: BuildProfile) -> Self {
        let (opt_level, debug_info, strip) = match profile {
            BuildProfile::Debug => (OptLevel::O0, true, false),
            BuildProfile::Release => (OptLevel::O2, false, false),
        };
        Self {
            target: TargetSpec::host(),
            profile,
            artifact_kind: ArtifactKind::Executable,
            opt_level,
            overflow: OverflowMode::Checked,
            debug_info,
            line_directives: true,
            strip,
            emit_debug_map: false,
            sanitizers: Vec::new(),
            output_path,
            cc: None,
            link_args: Vec::new(),
            emit_c_path: None,
            keep_temps: false,
            reproducible: true,
            source_date_epoch: None,
            opt_stats: OptStats::default(),
            runtime_profile: RuntimeProfile::default(),
        }
    }
}

/// Deterministic artifact metadata (`schema_version = 1`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArtifactMetadata {
    /// Schema version (currently `1`).
    pub schema_version: u32,
    /// Compiler crate version.
    pub compiler_version: String,
    /// Backend identifier (e.g. `"c11"`).
    pub backend: String,
    /// Backend toolchain version string.
    pub toolchain_version: String,
    /// Target triple.
    pub target: String,
    /// Target verification tier.
    pub target_tier: String,
    /// Build profile (`debug` / `release`).
    pub profile: String,
    /// Optimization level (`O0` / `O1` / `O2`).
    pub opt_level: String,
    /// Overflow mode (`checked` / `wrap`).
    pub overflow: String,
    /// Artifact kind (`bin` / `obj` / `staticlib` / `dylib`).
    pub artifact_kind: String,
    /// Output filename (basename only — never leaks local absolute paths).
    pub file_name: String,
    /// Size of the emitted artifact in bytes.
    pub size_bytes: u64,
    /// Lowercase hex SHA-256 of the emitted artifact.
    pub sha256: String,
    /// Exported symbol names.
    pub exported_symbols: Vec<String>,
    /// Number of monomorphized MIR functions compiled.
    pub mir_functions: usize,
    /// Runtime profile active during compilation (manifest `[runtime] profile`,
    /// e.g. `core` / `server`).
    pub runtime_profile: String,
    /// MIR optimization statistics.
    pub opt_stats: OptStats,
}

impl ArtifactMetadata {
    /// Serializes this metadata record to deterministic, pretty-printed JSON.
    #[must_use]
    pub fn to_json(&self) -> String {
        let mut s = String::new();
        s.push_str("{\n");
        let _ = fmt::Write::write_fmt(
            &mut s,
            format_args!(
                "  \"schema_version\": {},\n  \"compiler_version\": \"{}\",\n  \"backend\": \"{}\",\n  \"toolchain_version\": \"{}\",\n  \"target\": \"{}\",\n  \"target_tier\": \"{}\",\n  \"profile\": \"{}\",\n  \"opt_level\": \"{}\",\n  \"overflow\": \"{}\",\n  \"artifact_kind\": \"{}\",\n  \"file_name\": \"{}\",\n  \"size_bytes\": {},\n  \"sha256\": \"{}\",\n  \"runtime_profile\": \"{}\",\n  \"mir_functions\": {},\n",
                self.schema_version,
                json_escape(&self.compiler_version),
                json_escape(&self.backend),
                json_escape(&self.toolchain_version),
                json_escape(&self.target),
                json_escape(&self.target_tier),
                json_escape(&self.profile),
                json_escape(&self.opt_level),
                json_escape(&self.overflow),
                json_escape(&self.artifact_kind),
                json_escape(&self.file_name),
                self.size_bytes,
                json_escape(&self.sha256),
                json_escape(&self.runtime_profile),
                self.mir_functions,
            ),
        );
        s.push_str("  \"exported_symbols\": [");
        for (i, sym) in self.exported_symbols.iter().enumerate() {
            if i > 0 {
                s.push_str(", ");
            }
            s.push('"');
            s.push_str(&json_escape(sym));
            s.push('"');
        }
        s.push_str("],\n");
        let _ = fmt::Write::write_fmt(
            &mut s,
            format_args!(
                "  \"opt_stats\": {{\n    \"constants_folded\": {},\n    \"ops_simplified\": {},\n    \"copies_propagated\": {},\n    \"cse_eliminated\": {},\n    \"branches_folded\": {},\n    \"blocks_merged\": {},\n    \"blocks_removed\": {},\n    \"dead_stmts_removed\": {},\n    \"calls_inlined\": {}\n  }}\n",
                self.opt_stats.constants_folded,
                self.opt_stats.ops_simplified,
                self.opt_stats.copies_propagated,
                self.opt_stats.cse_eliminated,
                self.opt_stats.branches_folded,
                self.opt_stats.blocks_merged,
                self.opt_stats.blocks_removed,
                self.opt_stats.dead_stmts_removed,
                self.opt_stats.calls_inlined,
            ),
        );
        s.push_str("}\n");
        s
    }
}

fn json_escape(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for c in input.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = fmt::Write::write_fmt(&mut out, format_args!("\\u{:04x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out
}

/// Output returned by [`CodegenBackend::emit_and_link`].
#[derive(Clone, Debug)]
pub struct CodegenOutput {
    /// Path to the produced artifact.
    pub artifact_path: PathBuf,
    /// Artifact kind.
    pub artifact_kind: ArtifactKind,
    /// Backend name.
    pub backend_name: &'static str,
    /// Target triple.
    pub target: TargetTriple,
    /// SHA-256 hex digest of the artifact.
    pub sha256: String,
    /// Size in bytes.
    pub size_bytes: u64,
    /// Generated C source (populated by the C11 backend).
    pub emitted_c: Option<String>,
    /// Deterministic artifact metadata.
    pub metadata: ArtifactMetadata,
    /// Any warnings produced during compilation/linking.
    pub warnings: Vec<String>,
    /// Deterministic `nexa.debug.map/v1` JSON manifest (when generated).
    pub debug_map_json: Option<String>,
    /// Wall-clock milliseconds spent in C11 emission (host-specific telemetry).
    pub codegen_c_ms: f64,
    /// Wall-clock milliseconds spent in host C compiler & linker (host-specific telemetry).
    pub cc_link_ms: f64,
}

/// Stable internal contract implemented by every Nexa native backend (`ADR-0003`).
///
/// Phase 05 ships Backend 0 (`nexa-codegen-c`, strict C11). Future backends
/// (Tier 1 Cranelift, Tier 2 LLVM) plug into this exact trait without altering
/// `nexa-hir`, `nexa-mir`, or the CLI.
pub trait CodegenBackend: fmt::Debug {
    /// Short backend name (e.g. `"c11"`).
    fn name(&self) -> &'static str;

    /// ABI version of the [`CodegenBackend`] contract.
    fn abi_version(&self) -> u32 {
        CODEGEN_ABI_VERSION
    }

    /// Returns `true` if this backend can attempt code generation for `target`.
    fn supports_target(&self, target: &TargetSpec) -> bool;

    /// Emits and links a native artifact from a verified MIR program.
    ///
    /// # Errors
    /// Returns [`Diagnostics`] when emission, feature gating, toolchain
    /// discovery, or linking fails.
    fn emit_and_link(
        &self,
        mir: &VerifiedMir,
        sources: &SourceMap,
        options: &CodegenOptions,
    ) -> Result<CodegenOutput, Diagnostics>;
}
