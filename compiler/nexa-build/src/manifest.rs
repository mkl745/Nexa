//! `nexa.toml` manifest model, parsing, and validation.
//!
//! Schema (Phase 6, `manifest_version = 1`):
//!
//! ```toml
//! manifest_version = 1
//!
//! [package]
//! name = "demo_app"          # [a-z][a-z0-9_-]*
//! version = "0.1.0"          # SemVer
//! edition = "2027"
//! surface = "mixed"          # optional: compact | pro | mixed
//! license = "MIT OR Apache-2.0"
//!
//! [targets]
//! bin = "src/main.nx"        # optional explicit root(s); strings or tables
//! # bin = [{ name = "demo_app", path = "src/main.nx" }]
//! # lib = "src/lib.nx"
//!
//! [runtime]
//! profile = "core"           # core | async | server | mobile | dev
//!
//! [dependencies]
//! math_utils = { path = "../math_utils", features = ["extra"] }
//!
//! [features]
//! default = []
//! extra = []
//!
//! [[nidl]]
//! path = "idl/math.nidl"
//!
//! [[assets]]
//! path = "assets/**/*"
//! ```
//!
//! Workspace root manifests use `[workspace] members = ["crates/*"]` and may
//! carry a shared `[package]` table for the root package.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::{Path, PathBuf};

use crate::codes;
use crate::toml::{self, ByteSpan, Table, Value, ValueKind};

/// Supported manifest schema version.
pub const MANIFEST_VERSION: u32 = 1;
/// Only supported language edition in this release.
pub const SUPPORTED_EDITION: &str = "2027";
/// Maximum canonical package name length (`PACKAGE_MANAGER.md §2.2`).
pub const MAX_PACKAGE_NAME_LEN: usize = 64;
/// Reserved built-in / directory package names (`PACKAGE_MANAGER.md §2.2`).
pub const RESERVED_PACKAGE_NAMES: [&str; 7] =
    ["test", "src", "target", "build", "std", "core", "nexa"];

/// A build-system diagnostic (span optional; manifest path included).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BuildError {
    /// Stable diagnostic code (`E0800–E0899` family plus `E0120`).
    pub code: &'static str,
    /// Human-readable message.
    pub message: String,
    /// Manifest or source path relevant to the error, if any.
    pub path: Option<PathBuf>,
    /// 1-based line within the manifest, when the error maps to a span.
    pub line: Option<u32>,
    /// 1-based column within the manifest line.
    pub column: Option<u32>,
    /// Whether this is a warning (build errors are always errors in Phase 6).
    pub warning: bool,
}

impl BuildError {
    /// Creates an error tied to a manifest span.
    #[must_use]
    pub fn at(
        code: &'static str,
        message: impl Into<String>,
        path: &Path,
        source: &str,
        span: ByteSpan,
    ) -> Self {
        let (line, column) = line_column(source, span.start as usize);
        Self {
            code,
            message: message.into(),
            path: Some(path.to_path_buf()),
            line: Some(line),
            column: Some(column),
            warning: false,
        }
    }

    /// Creates an error without a source span, optionally tied to a path.
    #[must_use]
    pub fn plain(code: &'static str, message: impl Into<String>, path: Option<&Path>) -> Self {
        Self {
            code,
            message: message.into(),
            path: path.map(Path::to_path_buf),
            line: None,
            column: None,
            warning: false,
        }
    }
}

impl fmt::Display for BuildError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "error[{}]: {}", self.code, self.message)?;
        if let Some(path) = &self.path {
            write!(f, "\n  --> {}", path.display())?;
            if let Some(line) = self.line {
                write!(f, ":{line}")?;
                if let Some(col) = self.column {
                    write!(f, ":{col}")?;
                }
            }
        }
        if self.warning {
            f.write_str(" (warning)")?;
        }
        Ok(())
    }
}

/// Computes 1-based `(line, column)` for a byte offset in `source`.
#[must_use]
pub fn line_column(source: &str, offset: usize) -> (u32, u32) {
    let offset = offset.min(source.len());
    let mut line = 1u32;
    let mut column = 1u32;
    for (idx, ch) in source.char_indices() {
        if idx >= offset {
            break;
        }
        if ch == '\n' {
            line += 1;
            column = 1;
        } else {
            column += 1;
        }
    }
    (line, column)
}

/// Build profile for manifest `[profile.*]` sections.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProfileOverrides {
    /// Optimization level override (`0`, `1`, `2`).
    pub opt_level: Option<u8>,
    /// Strip final artifacts.
    pub strip: Option<bool>,
    /// Emit debug info.
    pub debug_info: Option<bool>,
}

/// Advisory enforcement policy in `[security]` (`PACKAGE_MANAGER.md §2.1`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AdvisoryPolicy {
    /// Emit warnings for active advisories without failing resolution.
    Warn,
    /// Fail closed on high/critical advisories (default per `PACKAGE_MANAGER.md §2.1`).
    #[default]
    DenyVulnerable,
}

impl AdvisoryPolicy {
    /// Canonical manifest spelling.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Warn => "warn",
            Self::DenyVulnerable => "deny-vulnerable",
        }
    }

    /// Parses manifest spelling.
    #[must_use]
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "warn" => Some(Self::Warn),
            "deny-vulnerable" => Some(Self::DenyVulnerable),
            _ => None,
        }
    }
}

/// Deprecated-symbol lint level in `[lints]` (`COMPATIBILITY_STRATEGY.md §6.4`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DeprecatedLintLevel {
    /// Emit `W0801` warnings (default).
    #[default]
    Warn,
    /// Treat deprecated symbol usage as a policy error.
    Deny,
}

impl DeprecatedLintLevel {
    /// Canonical manifest spelling.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Warn => "warn",
            Self::Deny => "deny",
        }
    }

    /// Parses manifest spelling.
    #[must_use]
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "warn" => Some(Self::Warn),
            "deny" => Some(Self::Deny),
            _ => None,
        }
    }
}

/// Declared package capabilities (`[permissions]`, `PACKAGE_MANAGER.md §12.1`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PermissionDecl {
    /// Network capability declarations (e.g. `connect:443`).
    pub net: Vec<String>,
    /// Filesystem capability declarations (e.g. `read:./certs`).
    pub fs: Vec<String>,
    /// Environment variable capability declarations.
    pub env: Vec<String>,
}

impl PermissionDecl {
    /// Whether all permission lists are empty (zero ambient permissions).
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.net.is_empty() && self.fs.is_empty() && self.env.is_empty()
    }
}

/// Security policy configuration (`[security]`, `PACKAGE_MANAGER.md §2.1, §11.3, §12`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SecurityPolicyDecl {
    /// Advisory enforcement policy (default `deny-vulnerable`).
    pub advisory_policy: AdvisoryPolicy,
    /// Optional supply-chain cooldown duration (e.g. `"7d"`, `"72h"`, `"0d"`).
    pub min_publish_age: Option<String>,
    /// Optional SPDX license allowlist in `[security] allow-licenses`.
    pub allow_licenses: Vec<String>,
    /// Optional SPDX license denylist in `[security] deny-licenses`.
    pub deny_licenses: Vec<String>,
}

/// Lint policy configuration (`[lints]`, `COMPATIBILITY_STRATEGY.md §6.4`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LintsDecl {
    /// Policy for `#[deprecated]` usage (`warn` or `deny`).
    pub deprecated: DeprecatedLintLevel,
}

/// A declared package dependency (`PACKAGE_MANAGER.md §2.1`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dependency {
    /// Dependency key as written in the manifest (import name; normalized to
    /// underscores for module paths).
    pub name: String,
    /// Optional real package name when renamed via `package = "..."`.
    pub package: Option<String>,
    /// SemVer version range requirement (e.g. `"^1.2.0"`), when registry-backed.
    pub version: Option<String>,
    /// Path relative to the declaring manifest's directory.
    pub path: Option<PathBuf>,
    /// Registry alias or canonical URL when explicitly specified.
    pub registry: Option<String>,
    /// Git source URL.
    pub git: Option<String>,
    /// Mandatory immutable 40-hex commit SHA (`rev`) for git dependencies.
    pub git_rev: Option<String>,
    /// Features requested from the dependency.
    pub features: Vec<String>,
    /// Whether default features of the dependency are enabled (`default-features`, default `true`).
    pub default_features: bool,
    /// Whether this dependency is optional (only enabled by features).
    pub optional: bool,
}

impl Dependency {
    /// Creates a minimal path dependency declaration.
    #[must_use]
    pub fn path_dep(name: impl Into<String>, path: impl Into<PathBuf>) -> Self {
        Self {
            name: name.into(),
            package: None,
            version: None,
            path: Some(path.into()),
            registry: None,
            git: None,
            git_rev: None,
            features: Vec::new(),
            default_features: true,
            optional: false,
        }
    }

    /// Canonical package name targeted by this dependency (`package` rename or `name`).
    #[must_use]
    pub fn package_name(&self) -> &str {
        self.package.as_deref().unwrap_or(&self.name)
    }
}

/// A binary or library target.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TargetDecl {
    /// Target name.
    pub name: String,
    /// Source root path relative to the package directory.
    pub path: PathBuf,
    /// Whether this is the library target.
    pub is_lib: bool,
}

/// Runtime profile choice (`[runtime] profile`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RuntimeProfile {
    /// `nxr-core` minimal runtime (default).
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
}

/// A declarative NIDL interface rule (`[[nidl]]`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NidlRule {
    /// Path to the `.nidl` interface file, relative to the package root.
    pub path: PathBuf,
    /// Optional output name (unused by the Phase 6 C11 backend, validated).
    pub library: Option<String>,
}

/// A declarative asset rule (`[[assets]]`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AssetRule {
    /// Glob pattern relative to the package root (supports `*`, `**`, `?`).
    pub path: String,
    /// Optional logical asset name.
    pub name: Option<String>,
}

/// A declared Wasm build extension (`[[build_extensions]]`, `PLUGIN_SECURITY.md §2.1`).
///
/// Build extensions MUST be sandboxed Wasm components with zero network and
/// zero secret env capabilities (`ADR-0010`, `ADR-0046`, SLSA Build L3).
/// Native `.so`/`.dll`/`.dylib` extensions and non-empty `net`/`env` are rejected.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BuildExtensionRule {
    /// Logical extension identifier (e.g. `org.example.nidl-codegen-extra`).
    pub id: String,
    /// Relative path to the `nexa.plugin.manifest/v1` JSON file inside the package root.
    pub manifest: PathBuf,
    /// Optional relative path to declared output directory (must not escape package root).
    pub output_dir: Option<PathBuf>,
}

/// Parsed package manifest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Manifest {
    /// Path the manifest was loaded from.
    pub manifest_path: PathBuf,
    /// Manifest schema version (`manifest_version` or additive `schema = 1`).
    pub manifest_version: u32,
    /// Package name.
    pub name: String,
    /// SemVer version string (validated, kept verbatim).
    pub version: String,
    /// Language edition (`"2027"`).
    pub edition: String,
    /// Default source surface (`mixed` if unspecified).
    pub surface: Option<String>,
    /// Optional SPDX license expression.
    pub license: Option<String>,
    /// Optional relative path to license file inside package root (`license-file`).
    pub license_file: Option<PathBuf>,
    /// Optional human-readable package description.
    pub description: Option<String>,
    /// Optional repository URL.
    pub repository: Option<String>,
    /// Optional package authors.
    pub authors: Vec<String>,
    /// Compatible Nexa compiler SemVer version range (`[package] nexa`).
    pub nexa: Option<String>,
    /// Binary targets (`[targets] bin` or auto-discovered `src/main.nx`).
    pub bins: Vec<TargetDecl>,
    /// Library target (`[targets] lib` or auto-discovered `src/lib.nx`).
    pub lib: Option<TargetDecl>,
    /// Dependencies keyed by dependency name.
    pub dependencies: BTreeMap<String, Dependency>,
    /// Conditional target dependencies keyed by raw `cfg(...)` predicate string.
    pub target_dependencies: BTreeMap<String, BTreeMap<String, Dependency>>,
    /// Declared features (feature name → list of `feature` / `dep:name` / `dep/feat` / `dep?/feat` items).
    pub features: BTreeMap<String, Vec<String>>,
    /// Configured registry aliases (`[registries]` alias -> URL).
    pub registries: BTreeMap<String, String>,
    /// Local development `[patch]` overrides keyed by source URL/alias -> dep name -> dep.
    pub patches: BTreeMap<String, BTreeMap<String, Dependency>>,
    /// Declared package permissions (`[permissions]`).
    pub permissions: PermissionDecl,
    /// Security policy (`[security]`).
    pub security: SecurityPolicyDecl,
    /// Lint policy (`[lints]`).
    pub lints: LintsDecl,
    /// Runtime profile (`[runtime] profile`).
    pub runtime: RuntimeProfile,
    /// NIDL interface rules.
    pub nidl: Vec<NidlRule>,
    /// Asset rules.
    pub assets: Vec<AssetRule>,
    /// Declared Wasm build extensions (`[[build_extensions]]`, `PLUGIN_SECURITY.md §2.1`).
    pub build_extensions: Vec<BuildExtensionRule>,
    /// Profile overrides (`[profile.dev]` / `[profile.release]`).
    pub profile_dev: ProfileOverrides,
    /// Release profile overrides.
    pub profile_release: ProfileOverrides,
    /// Workspace member globs (`[workspace] members`), if a root manifest.
    pub workspace_members: Vec<String>,
    /// Workspace-wide default features for members (`[workspace] features`).
    pub workspace: bool,
}

impl Manifest {
    /// Directory containing the manifest.
    #[must_use]
    pub fn dir(&self) -> &Path {
        self.manifest_path
            .parent()
            .unwrap_or_else(|| Path::new("."))
    }

    /// Module name used for dependency references: package name verbatim
    /// (hyphens are preserved for identity; import paths use `::` segments
    /// that are valid identifiers, so hyphens normalize to underscores).
    #[must_use]
    pub fn module_name(&self) -> String {
        self.name.replace('-', "_")
    }

    /// Picks the binary target to build/run, either by requested name or by
    /// convention (single binary, package-named binary, or first target).
    #[must_use]
    pub fn select_bin(&self, requested: Option<&str>) -> Option<&TargetDecl> {
        if let Some(name) = requested {
            return self.bins.iter().find(|b| b.name == name);
        }
        if self.bins.len() == 1 {
            return self.bins.first();
        }
        if let Some(exact) = self.bins.iter().find(|b| b.name == self.name) {
            return Some(exact);
        }
        self.bins.first()
    }
}

/// Parses and validates a manifest from TOML text.
///
/// # Errors
/// Returns the first [`BuildError`] (syntax errors keep byte spans and map to
/// line/column positions in the manifest).
pub fn parse_manifest(path: &Path, source: &str) -> Result<Manifest, BuildError> {
    let doc = toml::parse(source)
        .map_err(|err| BuildError::at(codes::E0803, err.message, path, source, err.span))?;
    let dir = path.parent().unwrap_or_else(|| Path::new("."));

    let mut manifest_version = MANIFEST_VERSION;
    if let Some(value) = doc.get("manifest_version") {
        match &value.kind {
            ValueKind::Integer(n) if *n >= 1 => manifest_version = *n as u32,
            ValueKind::Integer(_) => {
                return Err(BuildError::at(
                    codes::E0804,
                    "manifest_version must be a positive integer",
                    path,
                    source,
                    value.span,
                ));
            }
            _ => {
                return Err(BuildError::at(
                    codes::E0803,
                    "manifest_version must be an integer",
                    path,
                    source,
                    value.span,
                ));
            }
        }
    } else if let Some(value) = doc.get("schema") {
        match &value.kind {
            ValueKind::Integer(n) if *n >= 1 => manifest_version = *n as u32,
            ValueKind::Integer(_) => {
                return Err(BuildError::at(
                    codes::E0804,
                    "schema must be a positive integer",
                    path,
                    source,
                    value.span,
                ));
            }
            _ => {
                return Err(BuildError::at(
                    codes::E0803,
                    "schema must be an integer",
                    path,
                    source,
                    value.span,
                ));
            }
        }
    }
    if manifest_version != MANIFEST_VERSION {
        return Err(BuildError::at(
            codes::E0804,
            format!(
                "unsupported manifest_version {manifest_version} (this compiler supports {MANIFEST_VERSION})"
            ),
            path,
            source,
            ByteSpan::new(0, 0),
        ));
    }

    // Reject unknown top-level keys early (typo protection).
    const KNOWN_TOP: [&str; 18] = [
        "manifest_version",
        "schema",
        "package",
        "targets",
        "target",
        "dependencies",
        "features",
        "registries",
        "patch",
        "permissions",
        "security",
        "lints",
        "runtime",
        "nidl",
        "assets",
        "build_extensions",
        "profile",
        "workspace",
    ];
    for key in doc.entries.keys() {
        if !KNOWN_TOP.contains(&key.as_str()) {
            return Err(BuildError::plain(
                codes::E0818,
                format!("unknown manifest key `{key}`"),
                Some(path),
            ));
        }
    }

    let has_package = doc.get("package").is_some();
    let has_workspace = doc.get("workspace").is_some();
    if !has_package && !has_workspace {
        return Err(BuildError::plain(
            codes::E0803,
            "manifest must contain a `[package]` or `[workspace]` table",
            Some(path),
        ));
    }

    let mut name = String::new();
    let mut version = String::new();
    let mut edition = String::new();
    let mut surface = None;
    let mut license = None;
    let mut license_file = None;
    let mut description = None;
    let mut repository = None;
    let mut authors = Vec::new();
    let mut nexa = None;
    if let Some(pkg_value) = doc.get("package") {
        let pkg = expect_table(pkg_value, "package", path, source)?;
        for key in pkg.entries.keys() {
            if ![
                "name",
                "version",
                "edition",
                "surface",
                "license",
                "license-file",
                "description",
                "repository",
                "authors",
                "nexa",
            ]
            .contains(&key.as_str())
            {
                return Err(BuildError::plain(
                    codes::E0818,
                    format!("unknown `[package]` key `{key}`"),
                    Some(path),
                ));
            }
        }
        let Some(name_value) = pkg.get("name") else {
            return Err(BuildError::plain(
                codes::E0803,
                "missing required key `package.name`",
                Some(path),
            ));
        };
        name = expect_string(name_value, "package.name", path, source)?;
        validate_package_name(&name, path, source, name_value.span)?;
        let Some(version_value) = pkg.get("version") else {
            return Err(BuildError::plain(
                codes::E0803,
                "missing required key `package.version`",
                Some(path),
            ));
        };
        version = expect_string(version_value, "package.version", path, source)?;
        validate_semver(&version, path, source, version_value.span)?;
        let Some(edition_value) = pkg.get("edition") else {
            return Err(BuildError::plain(
                codes::E0803,
                "missing required key `package.edition`",
                Some(path),
            ));
        };
        edition = expect_string(edition_value, "package.edition", path, source)?;
        if edition != SUPPORTED_EDITION {
            return Err(BuildError::at(
                codes::E0807,
                format!(
                    "unsupported edition `{edition}` (only `{SUPPORTED_EDITION}` is supported)"
                ),
                path,
                source,
                edition_value.span,
            ));
        }
        if let Some(surface_value) = pkg.get("surface") {
            let parsed = expect_string(surface_value, "package.surface", path, source)?;
            if !matches!(parsed.as_str(), "compact" | "pro" | "mixed") {
                return Err(BuildError::at(
                    codes::E0808,
                    format!("invalid surface `{parsed}` (expected compact|pro|mixed)"),
                    path,
                    source,
                    surface_value.span,
                ));
            }
            surface = Some(parsed);
        }
        if let Some(license_value) = pkg.get("license") {
            license = Some(expect_string(
                license_value,
                "package.license",
                path,
                source,
            )?);
        }
        if let Some(license_file_value) = pkg.get("license-file") {
            let rel = expect_string(license_file_value, "package.license-file", path, source)?;
            let p = PathBuf::from(&rel);
            if p.is_absolute()
                || p.components()
                    .any(|c| matches!(c, std::path::Component::ParentDir))
            {
                return Err(BuildError::at(
                    codes::E0819,
                    "`package.license-file` must be a relative path inside the package root",
                    path,
                    source,
                    license_file_value.span,
                ));
            }
            license_file = Some(p);
        }
        if let Some(desc_value) = pkg.get("description") {
            description = Some(expect_string(
                desc_value,
                "package.description",
                path,
                source,
            )?);
        }
        if let Some(repo_value) = pkg.get("repository") {
            repository = Some(expect_string(
                repo_value,
                "package.repository",
                path,
                source,
            )?);
        }
        if let Some(authors_value) = pkg.get("authors") {
            authors = expect_string_array(authors_value, "package.authors", path, source)?;
        }
        if let Some(nexa_value) = pkg.get("nexa") {
            nexa = Some(expect_string(nexa_value, "package.nexa", path, source)?);
        }
    }

    let mut bins: Vec<TargetDecl> = Vec::new();
    let mut lib: Option<TargetDecl> = None;
    let mut explicit_targets = false;
    if let Some(targets_value) = doc.get("targets") {
        explicit_targets = true;
        let targets = expect_table(targets_value, "targets", path, source)?;
        for key in targets.entries.keys() {
            if !["bin", "lib"].contains(&key.as_str()) {
                return Err(BuildError::plain(
                    codes::E0818,
                    format!("unknown `[targets]` key `{key}`"),
                    Some(path),
                ));
            }
        }
        if let Some(bin_value) = targets.get("bin") {
            parse_bin_targets(bin_value, &name, path, source, &mut bins)?;
        }
        if let Some(lib_value) = targets.get("lib") {
            let (tname, tpath) = parse_single_target(lib_value, &name, path, source)?;
            lib = Some(TargetDecl {
                name: tname,
                path: tpath,
                is_lib: true,
            });
        }
    }

    // Auto-discover conventional roots when `[targets]` didn't declare them.
    if !explicit_targets {
        let main = dir.join("src").join("main.nx");
        if main.is_file() {
            bins.push(TargetDecl {
                name: name.clone(),
                path: PathBuf::from("src/main.nx"),
                is_lib: false,
            });
        }
        let lib_path = dir.join("src").join("lib.nx");
        if lib_path.is_file() {
            lib = Some(TargetDecl {
                name: name.clone(),
                path: PathBuf::from("src/lib.nx"),
                is_lib: true,
            });
        }
    } else {
        // Explicit binary paths without a `name` inherit the package name.
        for bin in &mut bins {
            if bin.name.is_empty() {
                bin.name = name.clone();
            }
        }
        if let Some(lib_decl) = &mut lib
            && lib_decl.name.is_empty()
        {
            lib_decl.name = name.clone();
        }
    }

    // Duplicate target names within a kind (a lib and a bin may share a name,
    // matching Cargo conventions).
    let mut seen_bins = BTreeSet::new();
    for bin in &bins {
        if !seen_bins.insert(bin.name.clone()) {
            return Err(BuildError::plain(
                codes::E0830,
                format!("duplicate binary target name `{}`", bin.name),
                Some(path),
            ));
        }
    }

    let mut dependencies = BTreeMap::new();
    if let Some(deps_value) = doc.get("dependencies") {
        let deps = expect_table(deps_value, "dependencies", path, source)?;
        for (dep_name, value) in &deps.entries {
            let dep = parse_dependency(dep_name, value, path, source)?;
            dependencies.insert(dep_name.clone(), dep);
        }
    }

    let mut features: BTreeMap<String, Vec<String>> = BTreeMap::new();
    if let Some(features_value) = doc.get("features") {
        let table = expect_table(features_value, "features", path, source)?;
        for (feature, value) in &table.entries {
            let items = expect_string_array(value, &format!("features.{feature}"), path, source)?;
            validate_feature_items(feature, &items, path, source, value.span)?;
            features.insert(feature.clone(), items);
        }
        detect_feature_cycles(&features, path)?;
    }

    let mut target_dependencies: BTreeMap<String, BTreeMap<String, Dependency>> = BTreeMap::new();
    if let Some(target_value) = doc.get("target") {
        let table = expect_table(target_value, "target", path, source)?;
        for (cfg_key, cfg_val) in &table.entries {
            if !cfg_key.starts_with("cfg(") || !cfg_key.ends_with(')') {
                return Err(BuildError::at(
                    codes::E0841,
                    format!("invalid target table key `{cfg_key}` (expected `cfg(...)` predicate)"),
                    path,
                    source,
                    cfg_val.span,
                ));
            }
            let cfg_table = expect_table(cfg_val, &format!("target.'{cfg_key}'"), path, source)?;
            for sub_key in cfg_table.entries.keys() {
                if sub_key != "dependencies" {
                    return Err(BuildError::plain(
                        codes::E0841,
                        format!(
                            "unknown key `{sub_key}` in `[target.'{cfg_key}']` (expected `dependencies`)"
                        ),
                        Some(path),
                    ));
                }
            }
            if let Some(deps_val) = cfg_table.get("dependencies") {
                let deps_table = expect_table(
                    deps_val,
                    &format!("target.'{cfg_key}'.dependencies"),
                    path,
                    source,
                )?;
                let mut map = BTreeMap::new();
                for (dep_name, dep_val) in &deps_table.entries {
                    map.insert(
                        dep_name.clone(),
                        parse_dependency(dep_name, dep_val, path, source)?,
                    );
                }
                target_dependencies.insert(cfg_key.clone(), map);
            } else {
                target_dependencies.insert(cfg_key.clone(), BTreeMap::new());
            }
        }
    }

    let mut registries: BTreeMap<String, String> = BTreeMap::new();
    if let Some(regs_value) = doc.get("registries") {
        let table = expect_table(regs_value, "registries", path, source)?;
        for (alias, value) in &table.entries {
            let url = expect_string(value, &format!("registries.{alias}"), path, source)?;
            registries.insert(alias.clone(), url);
        }
    }

    let mut patches: BTreeMap<String, BTreeMap<String, Dependency>> = BTreeMap::new();
    if let Some(patch_value) = doc.get("patch") {
        let table = expect_table(patch_value, "patch", path, source)?;
        for (source_key, val) in &table.entries {
            let sub = expect_table(val, &format!("patch.\"{source_key}\""), path, source)?;
            let mut map = BTreeMap::new();
            for (dep_name, dep_val) in &sub.entries {
                map.insert(
                    dep_name.clone(),
                    parse_dependency(dep_name, dep_val, path, source)?,
                );
            }
            patches.insert(source_key.clone(), map);
        }
    }

    let mut permissions = PermissionDecl::default();
    if let Some(perm_value) = doc.get("permissions") {
        let table = expect_table(perm_value, "permissions", path, source)?;
        for key in table.entries.keys() {
            if !["net", "fs", "env"].contains(&key.as_str()) {
                return Err(BuildError::plain(
                    codes::E0818,
                    format!("unknown `[permissions]` key `{key}` (expected net|fs|env)"),
                    Some(path),
                ));
            }
        }
        if let Some(v) = table.get("net") {
            permissions.net = expect_string_array(v, "permissions.net", path, source)?;
        }
        if let Some(v) = table.get("fs") {
            permissions.fs = expect_string_array(v, "permissions.fs", path, source)?;
        }
        if let Some(v) = table.get("env") {
            permissions.env = expect_string_array(v, "permissions.env", path, source)?;
        }
    }

    let mut security = SecurityPolicyDecl::default();
    if let Some(sec_value) = doc.get("security") {
        let table = expect_table(sec_value, "security", path, source)?;
        for key in table.entries.keys() {
            if ![
                "advisory-policy",
                "min-publish-age",
                "allow-licenses",
                "deny-licenses",
            ]
            .contains(&key.as_str())
            {
                return Err(BuildError::plain(
                    codes::E0818,
                    format!("unknown `[security]` key `{key}`"),
                    Some(path),
                ));
            }
        }
        if let Some(v) = table.get("advisory-policy") {
            let raw = expect_string(v, "security.advisory-policy", path, source)?;
            security.advisory_policy = AdvisoryPolicy::parse(&raw).ok_or_else(|| {
                BuildError::at(
                    codes::E0803,
                    format!(
                        "invalid `security.advisory-policy` `{raw}` (expected warn|deny-vulnerable)"
                    ),
                    path,
                    source,
                    v.span,
                )
            })?;
        }
        if let Some(v) = table.get("min-publish-age") {
            security.min_publish_age =
                Some(expect_string(v, "security.min-publish-age", path, source)?);
        }
        if let Some(v) = table.get("allow-licenses") {
            security.allow_licenses =
                expect_string_array(v, "security.allow-licenses", path, source)?;
        }
        if let Some(v) = table.get("deny-licenses") {
            security.deny_licenses =
                expect_string_array(v, "security.deny-licenses", path, source)?;
        }
    }

    let mut lints = LintsDecl::default();
    if let Some(lints_value) = doc.get("lints") {
        let table = expect_table(lints_value, "lints", path, source)?;
        for key in table.entries.keys() {
            if key != "deprecated" {
                return Err(BuildError::plain(
                    codes::E0818,
                    format!("unknown `[lints]` key `{key}` (expected deprecated)"),
                    Some(path),
                ));
            }
        }
        if let Some(v) = table.get("deprecated") {
            let raw = expect_string(v, "lints.deprecated", path, source)?;
            lints.deprecated = DeprecatedLintLevel::parse(&raw).ok_or_else(|| {
                BuildError::at(
                    codes::E0803,
                    format!("invalid `lints.deprecated` `{raw}` (expected warn|deny)"),
                    path,
                    source,
                    v.span,
                )
            })?;
        }
    }

    let mut runtime = RuntimeProfile::Core;
    if let Some(runtime_value) = doc.get("runtime") {
        let table = expect_table(runtime_value, "runtime", path, source)?;
        for key in table.entries.keys() {
            if key != "profile" {
                return Err(BuildError::plain(
                    codes::E0818,
                    format!("unknown `[runtime]` key `{key}`"),
                    Some(path),
                ));
            }
        }
        if let Some(profile_value) = table.get("profile") {
            let raw = expect_string(profile_value, "runtime.profile", path, source)?;
            runtime = RuntimeProfile::parse(&raw).ok_or_else(|| {
                BuildError::at(
                    codes::E0803,
                    format!(
                        "invalid runtime profile `{raw}` (expected core|async|server|mobile|dev)"
                    ),
                    path,
                    source,
                    profile_value.span,
                )
            })?;
        }
    }

    let mut nidl = Vec::new();
    if let Some(nidl_value) = doc.get("nidl") {
        let ValueKind::Array(items) = &nidl_value.kind else {
            return Err(BuildError::plain(
                codes::E0803,
                "`[[nidl]]` must be an array of tables",
                Some(path),
            ));
        };
        for item in items {
            let table = expect_table(item, "nidl", path, source)?;
            for key in table.entries.keys() {
                if !["path", "library"].contains(&key.as_str()) {
                    return Err(BuildError::plain(
                        codes::E0818,
                        format!("unknown `[[nidl]]` key `{key}`"),
                        Some(path),
                    ));
                }
            }
            let Some(path_value) = table.get("path") else {
                return Err(BuildError::plain(
                    codes::E0803,
                    "`[[nidl]]` entry requires `path`",
                    Some(path),
                ));
            };
            let rel = expect_string(path_value, "nidl.path", path, source)?;
            let library = match table.get("library") {
                Some(v) => Some(expect_string(v, "nidl.library", path, source)?),
                None => None,
            };
            nidl.push(NidlRule {
                path: PathBuf::from(rel),
                library,
            });
        }
    }

    let mut assets = Vec::new();
    if let Some(assets_value) = doc.get("assets") {
        let ValueKind::Array(items) = &assets_value.kind else {
            return Err(BuildError::plain(
                codes::E0803,
                "`[[assets]]` must be an array of tables",
                Some(path),
            ));
        };
        for item in items {
            let table = expect_table(item, "assets", path, source)?;
            for key in table.entries.keys() {
                if !["path", "name"].contains(&key.as_str()) {
                    return Err(BuildError::plain(
                        codes::E0818,
                        format!("unknown `[[assets]]` key `{key}`"),
                        Some(path),
                    ));
                }
            }
            let Some(path_value) = table.get("path") else {
                return Err(BuildError::plain(
                    codes::E0803,
                    "`[[assets]]` entry requires `path`",
                    Some(path),
                ));
            };
            let pattern = expect_string(path_value, "assets.path", path, source)?;
            let name = match table.get("name") {
                Some(v) => Some(expect_string(v, "assets.name", path, source)?),
                None => None,
            };
            assets.push(AssetRule {
                path: pattern,
                name,
            });
        }
    }

    let mut build_extensions = Vec::new();
    if let Some(ext_value) = doc.get("build_extensions") {
        let ValueKind::Array(items) = &ext_value.kind else {
            return Err(BuildError::plain(
                codes::E0803,
                "`[[build_extensions]]` must be an array of tables",
                Some(path),
            ));
        };
        for item in items {
            let table = expect_table(item, "build_extensions", path, source)?;
            for key in table.entries.keys() {
                if !["id", "manifest", "output_dir"].contains(&key.as_str()) {
                    return Err(BuildError::plain(
                        codes::E0818,
                        format!("unknown `[[build_extensions]]` key `{key}`"),
                        Some(path),
                    ));
                }
            }
            let Some(id_val) = table.get("id") else {
                return Err(BuildError::plain(
                    codes::E0803,
                    "`[[build_extensions]]` entry requires `id`",
                    Some(path),
                ));
            };
            let id = expect_string(id_val, "build_extensions.id", path, source)?;
            if id.trim().is_empty() {
                return Err(BuildError::plain(
                    codes::E0846,
                    "`[[build_extensions]]` `id` must not be empty",
                    Some(path),
                ));
            }
            let Some(manifest_val) = table.get("manifest") else {
                return Err(BuildError::plain(
                    codes::E0803,
                    "`[[build_extensions]]` entry requires `manifest`",
                    Some(path),
                ));
            };
            let manifest_rel =
                expect_string(manifest_val, "build_extensions.manifest", path, source)?;
            let mp = Path::new(&manifest_rel);
            if mp.is_absolute()
                || mp
                    .components()
                    .any(|c| matches!(c, std::path::Component::ParentDir))
            {
                return Err(BuildError::plain(
                    codes::E0819,
                    format!(
                        "`[[build_extensions]]` manifest path `{manifest_rel}` escapes package root"
                    ),
                    Some(path),
                ));
            }
            let lower = manifest_rel.to_ascii_lowercase();
            if lower.ends_with(".so")
                || lower.ends_with(".dll")
                || lower.ends_with(".dylib")
                || lower.ends_with(".exe")
            {
                return Err(BuildError::plain(
                    codes::E0846,
                    format!(
                        "`[[build_extensions]]` `{id}` references native binary `{manifest_rel}` — untrusted native in-process plugins are forbidden (`ADR-0007`, `ADR-0046`)"
                    ),
                    Some(path),
                ));
            }
            let output_dir = match table.get("output_dir") {
                Some(v) => {
                    let s = expect_string(v, "build_extensions.output_dir", path, source)?;
                    let op = Path::new(&s);
                    if op.is_absolute()
                        || op
                            .components()
                            .any(|c| matches!(c, std::path::Component::ParentDir))
                    {
                        return Err(BuildError::plain(
                            codes::E0819,
                            format!("`[[build_extensions]]` output_dir `{s}` escapes package root"),
                            Some(path),
                        ));
                    }
                    Some(PathBuf::from(s))
                }
                None => None,
            };
            build_extensions.push(BuildExtensionRule {
                id,
                manifest: PathBuf::from(manifest_rel),
                output_dir,
            });
        }
    }

    let mut profile_dev = ProfileOverrides::default();
    let mut profile_release = ProfileOverrides::default();
    if let Some(profile_value) = doc.get("profile") {
        let table = expect_table(profile_value, "profile", path, source)?;
        for (which, value) in &table.entries {
            let overrides = match which.as_str() {
                "dev" => &mut profile_dev,
                "release" => &mut profile_release,
                other => {
                    return Err(BuildError::plain(
                        codes::E0818,
                        format!("unknown profile `{other}` (expected dev|release)"),
                        Some(path),
                    ));
                }
            };
            let t = expect_table(value, "profile", path, source)?;
            for key in t.entries.keys() {
                if !["opt-level", "strip", "debug"].contains(&key.as_str()) {
                    return Err(BuildError::plain(
                        codes::E0818,
                        format!("unknown profile key `{key}`"),
                        Some(path),
                    ));
                }
            }
            if let Some(v) = t.get("opt-level") {
                let ValueKind::Integer(n) = v.kind else {
                    return Err(BuildError::plain(
                        codes::E0826,
                        "profile `opt-level` must be an integer (0, 1, or 2)",
                        Some(path),
                    ));
                };
                if !(0..=2).contains(&n) {
                    return Err(BuildError::plain(
                        codes::E0803,
                        "profile `opt-level` must be 0, 1, or 2",
                        Some(path),
                    ));
                }
                overrides.opt_level = Some(n as u8);
            }
            if let Some(v) = t.get("strip") {
                let ValueKind::Bool(b) = v.kind else {
                    return Err(BuildError::plain(
                        codes::E0826,
                        "profile `strip` must be a boolean",
                        Some(path),
                    ));
                };
                overrides.strip = Some(b);
            }
            if let Some(v) = t.get("debug") {
                let ValueKind::Bool(b) = v.kind else {
                    return Err(BuildError::plain(
                        codes::E0826,
                        "profile `debug` must be a boolean",
                        Some(path),
                    ));
                };
                overrides.debug_info = Some(b);
            }
        }
    }

    let mut workspace_members = Vec::new();
    let mut workspace = false;
    if let Some(ws_value) = doc.get("workspace") {
        workspace = true;
        let table = expect_table(ws_value, "workspace", path, source)?;
        for key in table.entries.keys() {
            if !["members", "exclude"].contains(&key.as_str()) {
                return Err(BuildError::plain(
                    codes::E0818,
                    format!("unknown `[workspace]` key `{key}`"),
                    Some(path),
                ));
            }
        }
        if let Some(members_value) = table.get("members") {
            workspace_members =
                expect_string_array(members_value, "workspace.members", path, source)?;
        }
    }

    Ok(Manifest {
        manifest_path: path.to_path_buf(),
        manifest_version,
        name,
        version,
        edition,
        surface,
        license,
        license_file,
        description,
        repository,
        authors,
        nexa,
        bins,
        lib,
        dependencies,
        target_dependencies,
        features,
        registries,
        patches,
        permissions,
        security,
        lints,
        runtime,
        nidl,
        assets,
        build_extensions,
        profile_dev,
        profile_release,
        workspace_members,
        workspace,
    })
}

fn expect_table<'a>(
    value: &'a Value,
    key: &str,
    path: &Path,
    source: &str,
) -> Result<&'a Table, BuildError> {
    match &value.kind {
        ValueKind::Table(table) => Ok(table),
        _ => Err(BuildError::at(
            codes::E0803,
            format!("`{key}` must be a table"),
            path,
            source,
            value.span,
        )),
    }
}

fn expect_string(
    value: &Value,
    key: &str,
    path: &Path,
    source: &str,
) -> Result<String, BuildError> {
    match &value.kind {
        ValueKind::String(text) => Ok(text.clone()),
        _ => Err(BuildError::at(
            codes::E0826,
            format!("`{key}` must be a string"),
            path,
            source,
            value.span,
        )),
    }
}

fn expect_string_array(
    value: &Value,
    key: &str,
    path: &Path,
    source: &str,
) -> Result<Vec<String>, BuildError> {
    let ValueKind::Array(items) = &value.kind else {
        return Err(BuildError::at(
            codes::E0826,
            format!("`{key}` must be an array of strings"),
            path,
            source,
            value.span,
        ));
    };
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        let ValueKind::String(text) = &item.kind else {
            return Err(BuildError::at(
                codes::E0826,
                format!("`{key}` entries must be strings"),
                path,
                source,
                item.span,
            ));
        };
        out.push(text.clone());
    }
    Ok(out)
}

fn parse_bin_targets(
    value: &Value,
    package_name: &str,
    path: &Path,
    source: &str,
    out: &mut Vec<TargetDecl>,
) -> Result<(), BuildError> {
    match &value.kind {
        ValueKind::String(rel) => {
            let name = Path::new(rel)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or(package_name);
            let name = if name == "main" {
                package_name.to_string()
            } else {
                name.to_string()
            };
            out.push(TargetDecl {
                name,
                path: PathBuf::from(rel),
                is_lib: false,
            });
            Ok(())
        }
        ValueKind::Array(items) => {
            for item in items {
                match &item.kind {
                    ValueKind::String(rel) => {
                        let name = Path::new(rel)
                            .file_stem()
                            .and_then(|s| s.to_str())
                            .unwrap_or(package_name);
                        let name = if name == "main" {
                            package_name.to_string()
                        } else {
                            name.to_string()
                        };
                        out.push(TargetDecl {
                            name,
                            path: PathBuf::from(rel),
                            is_lib: false,
                        });
                    }
                    ValueKind::Table(table) => {
                        for key in table.entries.keys() {
                            if !["name", "path"].contains(&key.as_str()) {
                                return Err(BuildError::plain(
                                    codes::E0818,
                                    format!("unknown target key `{key}`"),
                                    Some(path),
                                ));
                            }
                        }
                        let Some(path_value) = table.get("path") else {
                            return Err(BuildError::plain(
                                codes::E0803,
                                "binary target requires `path`",
                                Some(path),
                            ));
                        };
                        let rel = expect_string(path_value, "targets.bin.path", path, source)?;
                        let name = match table.get("name") {
                            Some(v) => expect_string(v, "targets.bin.name", path, source)?,
                            None => {
                                let stem = Path::new(&rel)
                                    .file_stem()
                                    .and_then(|s| s.to_str())
                                    .unwrap_or(package_name);
                                if stem == "main" {
                                    package_name.to_string()
                                } else {
                                    stem.to_string()
                                }
                            }
                        };
                        out.push(TargetDecl {
                            name,
                            path: PathBuf::from(rel),
                            is_lib: false,
                        });
                    }
                    _ => {
                        return Err(BuildError::at(
                            codes::E0810,
                            "binary target must be a path string or `{ name, path }` table",
                            path,
                            source,
                            item.span,
                        ));
                    }
                }
            }
            Ok(())
        }
        _ => Err(BuildError::at(
            codes::E0810,
            "`targets.bin` must be a path string or array",
            path,
            source,
            value.span,
        )),
    }
}

fn parse_single_target(
    value: &Value,
    package_name: &str,
    path: &Path,
    source: &str,
) -> Result<(String, PathBuf), BuildError> {
    match &value.kind {
        ValueKind::String(rel) => Ok((package_name.to_string(), PathBuf::from(rel))),
        ValueKind::Table(table) => {
            for key in table.entries.keys() {
                if !["name", "path"].contains(&key.as_str()) {
                    return Err(BuildError::plain(
                        codes::E0818,
                        format!("unknown target key `{key}`"),
                        Some(path),
                    ));
                }
            }
            let Some(path_value) = table.get("path") else {
                return Err(BuildError::plain(
                    codes::E0803,
                    "library target requires `path`",
                    Some(path),
                ));
            };
            let rel = expect_string(path_value, "targets.lib.path", path, source)?;
            let name = match table.get("name") {
                Some(v) => expect_string(v, "targets.lib.name", path, source)?,
                None => package_name.to_string(),
            };
            Ok((name, PathBuf::from(rel)))
        }
        _ => Err(BuildError::at(
            codes::E0810,
            "`targets.lib` must be a path string or `{ name, path }` table",
            path,
            source,
            value.span,
        )),
    }
}

/// Whether a bare string dependency value is a SemVer version range
/// (e.g. `"^1.2.0"`, `">=0.1.0, <0.3.0"`, `"1.2"`) rather than a filesystem path.
#[must_use]
pub fn looks_like_semver_req(raw: &str) -> bool {
    let s = raw.trim();
    if s.is_empty()
        || s.starts_with('.')
        || s.starts_with('/')
        || s.starts_with('\\')
        || s.starts_with('~') && s.len() > 1 && !s.as_bytes()[1].is_ascii_digit()
    {
        return false;
    }
    if s == "*" {
        return true;
    }
    if s.starts_with('^')
        || s.starts_with(">=")
        || s.starts_with("<=")
        || s.starts_with('>')
        || s.starts_with('<')
        || s.starts_with('=')
        || s.starts_with('~')
    {
        return true;
    }
    let first = s.as_bytes()[0];
    if first.is_ascii_digit() && s.contains('.') && !s.contains('/') && !s.contains('\\') {
        return true;
    }
    false
}

/// Validates feature item syntax (`dep:foo`, `dep/feat`, `dep?/feat`, or plain name).
fn validate_feature_items(
    feature: &str,
    items: &[String],
    path: &Path,
    source: &str,
    span: ByteSpan,
) -> Result<(), BuildError> {
    for item in items {
        if let Some(dep_name) = item.strip_prefix("dep:") {
            if dep_name.is_empty() {
                return Err(BuildError::at(
                    codes::E0815,
                    format!("feature `{feature}` has empty `dep:` item"),
                    path,
                    source,
                    span,
                ));
            }
        } else if let Some((dep_part, feat_part)) = item.split_once('/') {
            let dep_clean = dep_part.strip_suffix('?').unwrap_or(dep_part);
            if dep_clean.is_empty() || feat_part.is_empty() || feat_part.contains('/') {
                return Err(BuildError::at(
                    codes::E0815,
                    format!("malformed dependency feature item `{item}` in feature `{feature}`"),
                    path,
                    source,
                    span,
                ));
            }
        } else if item.is_empty() {
            return Err(BuildError::at(
                codes::E0815,
                format!("feature `{feature}` contains an empty item"),
                path,
                source,
                span,
            ));
        }
    }
    Ok(())
}

/// Rejects cyclic feature implications (`a = ["b"]`, `b = ["a"]`) with `E0815`
/// (`PACKAGE_MANAGER.md §8.4`).
fn detect_feature_cycles(
    features: &BTreeMap<String, Vec<String>>,
    path: &Path,
) -> Result<(), BuildError> {
    let mut state: BTreeMap<&str, u8> = BTreeMap::new();
    let mut stack: Vec<&str> = Vec::new();

    fn dfs<'a>(
        node: &'a str,
        features: &'a BTreeMap<String, Vec<String>>,
        state: &mut BTreeMap<&'a str, u8>,
        stack: &mut Vec<&'a str>,
    ) -> Option<Vec<String>> {
        state.insert(node, 1);
        stack.push(node);
        if let Some(items) = features.get(node) {
            for item in items {
                if item.starts_with("dep:") || item.contains('/') {
                    continue;
                }
                if let Some((key_str, _)) = features.get_key_value(item.as_str()) {
                    let key = key_str.as_str();
                    match state.get(key).copied().unwrap_or(0) {
                        1 => {
                            if let Some(pos) = stack.iter().position(|s| *s == key) {
                                let mut cycle: Vec<String> =
                                    stack[pos..].iter().map(|s| (*s).to_string()).collect();
                                cycle.push(key.to_string());
                                return Some(cycle);
                            }
                        }
                        0 => {
                            if let Some(cycle) = dfs(key, features, state, stack) {
                                return Some(cycle);
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
        stack.pop();
        state.insert(node, 2);
        None
    }

    for key in features.keys() {
        if state.get(key.as_str()).copied().unwrap_or(0) == 0
            && let Some(cycle) = dfs(key.as_str(), features, &mut state, &mut stack)
        {
            return Err(BuildError::plain(
                codes::E0815,
                format!("cyclic feature declaration: {}", cycle.join(" -> ")),
                Some(path),
            ));
        }
    }
    Ok(())
}

fn parse_dependency(
    name: &str,
    value: &Value,
    path: &Path,
    source: &str,
) -> Result<Dependency, BuildError> {
    let mut dep = Dependency {
        name: name.to_string(),
        package: None,
        version: None,
        path: None,
        registry: None,
        git: None,
        git_rev: None,
        features: Vec::new(),
        default_features: true,
        optional: false,
    };
    match &value.kind {
        ValueKind::String(raw) => {
            if looks_like_semver_req(raw) {
                dep.version = Some(raw.clone());
            } else {
                dep.path = Some(PathBuf::from(raw));
            }
        }
        ValueKind::Table(table) => {
            for key in table.entries.keys() {
                if ![
                    "path",
                    "version",
                    "features",
                    "default-features",
                    "optional",
                    "git",
                    "rev",
                    "registry",
                    "package",
                ]
                .contains(&key.as_str())
                {
                    return Err(BuildError::plain(
                        codes::E0818,
                        format!("unknown dependency key `{key}` in `{name}`"),
                        Some(path),
                    ));
                }
            }
            if let Some(v) = table.get("package") {
                dep.package = Some(expect_string(v, "dependency.package", path, source)?);
            }
            if let Some(v) = table.get("path") {
                dep.path = Some(PathBuf::from(expect_string(
                    v,
                    "dependency.path",
                    path,
                    source,
                )?));
            }
            if let Some(v) = table.get("version") {
                dep.version = Some(expect_string(v, "dependency.version", path, source)?);
            }
            if let Some(v) = table.get("git") {
                dep.git = Some(expect_string(v, "dependency.git", path, source)?);
            }
            if let Some(v) = table.get("rev") {
                dep.git_rev = Some(expect_string(v, "dependency.rev", path, source)?);
            }
            if let Some(v) = table.get("registry") {
                dep.registry = Some(expect_string(v, "dependency.registry", path, source)?);
            }
            if let Some(v) = table.get("features") {
                dep.features =
                    expect_string_array(v, &format!("dependencies.{name}.features"), path, source)?;
            }
            if let Some(v) = table.get("default-features") {
                match v.kind {
                    ValueKind::Bool(b) => dep.default_features = b,
                    _ => {
                        return Err(BuildError::at(
                            codes::E0826,
                            format!("`dependencies.{name}.default-features` must be a boolean"),
                            path,
                            source,
                            v.span,
                        ));
                    }
                }
            }
            if let Some(v) = table.get("optional") {
                match v.kind {
                    ValueKind::Bool(b) => dep.optional = b,
                    _ => {
                        return Err(BuildError::at(
                            codes::E0826,
                            format!("`dependencies.{name}.optional` must be a boolean"),
                            path,
                            source,
                            v.span,
                        ));
                    }
                }
            }
        }
        _ => {
            return Err(BuildError::at(
                codes::E0809,
                format!(
                    "dependency `{name}` must be a path string, version requirement string, or table"
                ),
                path,
                source,
                value.span,
            ));
        }
    }
    if let Some(git_url) = &dep.git {
        if git_url.trim().is_empty() {
            return Err(BuildError::plain(
                codes::E0836,
                format!("git dependency `{name}` has an empty `git` URL"),
                Some(path),
            ));
        }
        match &dep.git_rev {
            None => {
                return Err(BuildError::plain(
                    codes::E0836,
                    format!(
                        "git dependency `{name}` (`{git_url}`) must pin an immutable 40-hex `rev` commit SHA; floating branches/tags are rejected"
                    ),
                    Some(path),
                ));
            }
            Some(rev) if !is_valid_git_rev(rev) => {
                return Err(BuildError::plain(
                    codes::E0836,
                    format!(
                        "git dependency `{name}` has invalid `rev` `{rev}` (expected 40 hexadecimal characters)"
                    ),
                    Some(path),
                ));
            }
            Some(_) => {}
        }
    }
    if dep.path.is_none() && dep.registry.is_none() && dep.git.is_none() && dep.version.is_none() {
        return Err(BuildError::plain(
            codes::E0809,
            format!(
                "dependency `{name}` must declare `path`, `version`, `registry`, or `git` (with 40-hex `rev`)"
            ),
            Some(path),
        ));
    }
    Ok(dep)
}

/// Whether `rev` is an immutable 40-character ASCII hex commit SHA-1.
#[must_use]
pub fn is_valid_git_rev(rev: &str) -> bool {
    rev.len() == 40 && rev.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Validates package names against `[a-z][a-z0-9_-]*` (max 64 chars, non-reserved).
///
/// # Errors
/// Returns `E0805` with the manifest span on mismatch.
pub fn validate_package_name(
    name: &str,
    path: &Path,
    source: &str,
    span: ByteSpan,
) -> Result<(), BuildError> {
    let mut chars = name.chars();
    let Some(first) = chars.next() else {
        return Err(BuildError::at(
            codes::E0805,
            "package name must not be empty",
            path,
            source,
            span,
        ));
    };
    let valid_first = first.is_ascii_lowercase();
    let valid_rest =
        chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-');
    if !valid_first || !valid_rest || name.len() > MAX_PACKAGE_NAME_LEN {
        return Err(BuildError::at(
            codes::E0805,
            format!(
                "invalid package name `{name}` (must match `[a-z][a-z0-9_-]*`, max {MAX_PACKAGE_NAME_LEN} chars)"
            ),
            path,
            source,
            span,
        ));
    }
    if RESERVED_PACKAGE_NAMES.contains(&name) {
        return Err(BuildError::at(
            codes::E0805,
            format!("package name `{name}` is reserved (`PACKAGE_MANAGER.md §2.2`)"),
            path,
            source,
            span,
        ));
    }
    Ok(())
}

/// Validates a SemVer 2.0 version string (`MAJOR.MINOR.PATCH[-PRE][+BUILD]`).
///
/// # Errors
/// Returns `E0806` with the manifest span on mismatch.
pub fn validate_semver(
    version: &str,
    path: &Path,
    source: &str,
    span: ByteSpan,
) -> Result<(), BuildError> {
    let bad = || {
        BuildError::at(
            codes::E0806,
            format!("invalid version `{version}` (expected SemVer MAJOR.MINOR.PATCH)"),
            path,
            source,
            span,
        )
    };
    let without_build = version.split('+').next().unwrap_or(version);
    // At most one `+` separator allowed and build metadata non-empty.
    if version.matches('+').count() > 1 || version.ends_with('+') {
        return Err(bad());
    }
    let (core, pre) = match without_build.split_once('-') {
        Some((c, p)) => (c, Some(p)),
        None => (without_build, None),
    };
    let parts: Vec<&str> = core.split('.').collect();
    if parts.len() != 3 {
        return Err(bad());
    }
    for part in &parts {
        if part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()) {
            return Err(bad());
        }
        if part.len() > 1 && part.starts_with('0') {
            return Err(bad());
        }
    }
    if let Some(pre) = pre
        && (pre.is_empty()
            || !pre.split('.').all(|id| {
                !id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
            }))
    {
        return Err(bad());
    }
    Ok(())
}

/// Finds the nearest `nexa.toml` at or above `start` (directory or file path).
#[must_use]
pub fn find_manifest(start: &Path) -> Option<PathBuf> {
    let mut dir = if start.is_file() || start.extension().is_some() && !start.is_dir() {
        start.parent()?.to_path_buf()
    } else {
        start.to_path_buf()
    };
    if !dir.exists() {
        // Walk from the nearest existing ancestor.
        let abs = std::path::absolute(&dir).ok()?;
        let mut cursor = abs.as_path();
        while !cursor.exists() {
            cursor = cursor.parent()?;
        }
        dir = cursor.to_path_buf();
    }
    loop {
        let candidate = dir.join("nexa.toml");
        if candidate.is_file() {
            return Some(candidate);
        }
        if !dir.pop() {
            return None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_ok(source: &str) -> Manifest {
        parse_manifest(Path::new("/tmp/demo/nexa.toml"), source).expect("manifest")
    }

    #[test]
    fn parses_minimal_manifest() {
        let m = parse_ok(
            r#"
[package]
name = "demo_app"
version = "0.1.0"
edition = "2027"
"#,
        );
        assert_eq!(m.name, "demo_app");
        assert_eq!(m.version, "0.1.0");
        assert_eq!(m.edition, "2027");
        assert_eq!(m.manifest_version, 1);
        assert_eq!(m.runtime, RuntimeProfile::Core);
    }

    #[test]
    fn rejects_bad_names_and_versions() {
        let source = "[package]\nname = \"BadName\"\nversion = \"0.1.0\"\nedition = \"2027\"\n";
        let err = parse_manifest(Path::new("/tmp/x/nexa.toml"), source).unwrap_err();
        assert_eq!(err.code, codes::E0805);
        let source = "[package]\nname = \"ok\"\nversion = \"1.0\"\nedition = \"2027\"\n";
        let err = parse_manifest(Path::new("/tmp/x/nexa.toml"), source).unwrap_err();
        assert_eq!(err.code, codes::E0806);
        let source = "[package]\nname = \"ok\"\nversion = \"0.1.0\"\nedition = \"2030\"\n";
        let err = parse_manifest(Path::new("/tmp/x/nexa.toml"), source).unwrap_err();
        assert_eq!(err.code, codes::E0807);
    }

    #[test]
    fn parses_dependencies_features_and_rules() {
        let m = parse_ok(
            r#"
[package]
name = "demo-app"
version = "1.2.3-rc.1"
edition = "2027"
surface = "pro"

[dependencies]
math_utils = { path = "../math_utils", features = ["extra"] }
plain = "../plain"

[features]
default = []
extra = ["dep:math_utils"]

[runtime]
profile = "async"

[[nidl]]
path = "idl/math.nidl"

[[assets]]
path = "assets/**/*"
"#,
        );
        assert_eq!(m.module_name(), "demo_app");
        assert_eq!(m.surface.as_deref(), Some("pro"));
        assert_eq!(m.dependencies.len(), 2);
        assert_eq!(
            m.dependencies["math_utils"].path.as_deref(),
            Some(Path::new("../math_utils"))
        );
        assert_eq!(m.dependencies["math_utils"].features, vec!["extra"]);
        assert_eq!(m.runtime, RuntimeProfile::Async);
        assert_eq!(m.nidl.len(), 1);
        assert_eq!(m.assets.len(), 1);
        assert_eq!(m.features["extra"], vec!["dep:math_utils"]);
    }

    #[test]
    fn parses_targets_and_workspace() {
        let m = parse_ok(
            r#"
[package]
name = "app"
version = "0.1.0"
edition = "2027"

[targets]
bin = [{ name = "app", path = "src/main.nx" }, { name = "tool", path = "src/tool.nx" }]
lib = "src/lib.nx"

[workspace]
members = ["crates/*"]
"#,
        );
        assert_eq!(m.bins.len(), 2);
        assert_eq!(m.bins[1].name, "tool");
        assert_eq!(m.lib.as_ref().unwrap().path, PathBuf::from("src/lib.nx"));
        assert!(m.workspace);
        assert_eq!(m.workspace_members, vec!["crates/*"]);
    }

    #[test]
    fn rejects_unknown_keys_and_bad_types() {
        let source =
            "[package]\nname = \"ok\"\nversion = \"0.1.0\"\nedition = \"2027\"\nweird = 1\n";
        let err = parse_manifest(Path::new("/tmp/x/nexa.toml"), source).unwrap_err();
        assert_eq!(err.code, codes::E0818);
        let source = "[package]\nname = 5\n";
        let err = parse_manifest(Path::new("/tmp/x/nexa.toml"), source).unwrap_err();
        assert_eq!(err.code, codes::E0826);
    }

    #[test]
    fn semver_validation() {
        let p = Path::new("nexa.toml");
        assert!(validate_semver("0.1.0", p, "", ByteSpan::default()).is_ok());
        assert!(validate_semver("1.2.3-alpha.1+build.5", p, "", ByteSpan::default()).is_ok());
        assert!(validate_semver("01.2.3", p, "", ByteSpan::default()).is_err());
        assert!(validate_semver("1.2", p, "", ByteSpan::default()).is_err());
        assert!(validate_semver("1.2.3-", p, "", ByteSpan::default()).is_err());
        assert!(validate_semver("1.2.3+", p, "", ByteSpan::default()).is_err());
    }

    #[test]
    fn build_extensions_parse_valid_and_reject_native_or_escape() {
        let m = parse_ok(
            r#"
[package]
name = "ext_app"
version = "0.1.0"
edition = "2027"

[[build_extensions]]
id = "org.example.codegen"
manifest = "plugins/codegen/plugin.json"
output_dir = "target/generated"
"#,
        );
        assert_eq!(m.build_extensions.len(), 1);
        assert_eq!(m.build_extensions[0].id, "org.example.codegen");
        assert_eq!(
            m.build_extensions[0].manifest,
            PathBuf::from("plugins/codegen/plugin.json")
        );
        assert_eq!(
            m.build_extensions[0].output_dir,
            Some(PathBuf::from("target/generated"))
        );

        // Native .so/.dll/.dylib extension MUST fail closed with E0846.
        let native_src = r#"
[package]
name = "bad_native"
version = "0.1.0"
edition = "2027"

[[build_extensions]]
id = "evil"
manifest = "plugins/evil.so"
"#;
        let err = parse_manifest(Path::new("/tmp/x/nexa.toml"), native_src).unwrap_err();
        assert_eq!(err.code, codes::E0846);

        // Path traversal escape MUST fail closed with E0819.
        let escape_src = r#"
[package]
name = "bad_escape"
version = "0.1.0"
edition = "2027"

[[build_extensions]]
id = "evil"
manifest = "../outside/plugin.json"
"#;
        let err2 = parse_manifest(Path::new("/tmp/x/nexa.toml"), escape_src).unwrap_err();
        assert_eq!(err2.code, codes::E0819);
    }
}
