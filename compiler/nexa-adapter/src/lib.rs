//! Framework adapter manifests and registry.
//!
//! An **adapter** is the machine-checkable description of how a Nexa package is
//! exposed to (or consumes) a foreign framework: which framework versions, which
//! platforms, which strategy, which runtime dependencies and permissions, which
//! APIs are supported, which are deliberately unsupported, what the semantics
//! differences are, and how the claim was verified.
//!
//! The manifest is TOML. It is validated against the rules in [`Manifest::validate`];
//! every rule exists to stop a claim from being made without evidence:
//!
//! * `strategy = "source-transformer"` must name a real parser (`parser = "…"`);
//!   "regex over source text" is not an accepted parser name.
//! * `strategy = "runtime-bridge"` must declare its [`Boundary`] and at least one
//!   runtime dependency.
//! * `strategy = "wasm-component"` must declare `sandboxed = true` — untrusted
//!   third-party code never runs in-process (ADR-0007).
//! * `verification = "verified"` requires at least one test with `verified = true`
//!   and an existing path ([`Registry::verify`]).
//! * every adapter must list `unsupported_apis` explicitly (an empty array is a
//!   claim of full coverage and is accepted, a missing key is an error).
//!
//! See `docs/interop/ADAPTERS.md`.

#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

pub mod compat;

pub use nexa_diag::{Diagnostic, Diagnostics, Stage};
pub use nexa_source::Span;

fn neo_file() -> nexa_source::FileId {
    nexa_source::FileId(0)
}

/// Stable diagnostic codes used by the adapter toolchain.
pub mod codes {
    /// Manifest is not valid TOML or is missing a required key.
    pub const A0001: &str = "A0001";
    /// Manifest declares a strategy without its required evidence.
    pub const A0002: &str = "A0002";
    /// Two manifests claim the same framework/platform/version range.
    pub const A0003: &str = "A0003";
    /// A `verified` claim has no reproducible test.
    pub const A0004: &str = "A0004";
    /// Manifest references a file that does not exist.
    pub const A0005: &str = "A0005";
}

/// How an adapter crosses the language boundary.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub enum Strategy {
    /// Nexa compiles the foreign source directly (no translation layer).
    Direct,
    /// A bindings generator produces idiomatic wrappers from NIDL.
    BindingGenerator,
    /// A real parser/AST transforms foreign source into Nexa.
    SourceTransformer,
    /// A separate runtime hosts one side; calls cross a process/service boundary.
    RuntimeBridge,
    /// The component is compiled to WASM and hosted in a sandbox.
    WasmComponent,
}

impl Strategy {
    /// Manifest spelling.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Direct => "direct",
            Self::BindingGenerator => "binding-generator",
            Self::SourceTransformer => "source-transformer",
            Self::RuntimeBridge => "runtime-bridge",
            Self::WasmComponent => "wasm-component",
        }
    }

    /// Parses the manifest spelling.
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "direct" => Self::Direct,
            "binding-generator" => Self::BindingGenerator,
            "source-transformer" => Self::SourceTransformer,
            "runtime-bridge" => Self::RuntimeBridge,
            "wasm-component" => Self::WasmComponent,
            _ => return None,
        })
    }

    /// What the strategy promises and what it may never claim.
    pub fn description(self) -> &'static str {
        match self {
            Self::Direct => "Nexa emits the framework's own artifact directly; no translation.",
            Self::BindingGenerator => {
                "NIDL generates typed bindings for the foreign runtime; the user writes the glue."
            }
            Self::SourceTransformer => {
                "A real parser/AST rewrites foreign source into Nexa with source maps."
            }
            Self::RuntimeBridge => {
                "Each side keeps its runtime; calls cross an explicit in-process or service boundary."
            }
            Self::WasmComponent => {
                "Nexa code is compiled to a WASM component and loaded by a sandboxed host."
            }
        }
    }
}

/// Where a runtime bridge runs.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Boundary {
    /// One process, two runtimes (for example an embedded Python interpreter).
    InProcess,
    /// Separate processes talking over a documented protocol.
    Service,
}

impl Boundary {
    /// Manifest spelling.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::InProcess => "in-process",
            Self::Service => "service",
        }
    }

    /// Parses the manifest spelling.
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "in-process" => Self::InProcess,
            "service" => Self::Service,
            _ => return None,
        })
    }
}

/// Verification status of an adapter claim.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub enum Verification {
    /// At least one reproducible test passes in this repository.
    Verified,
    /// Implemented and documented, tests exist but are not wired into CI yet.
    Experimental,
    /// Designed only; nothing may claim support.
    Designed,
}

impl Verification {
    /// Manifest spelling.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Verified => "verified",
            Self::Experimental => "experimental",
            Self::Designed => "designed",
        }
    }

    /// Parses the manifest spelling.
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "verified" => Self::Verified,
            "experimental" => Self::Experimental,
            "designed" => Self::Designed,
            _ => return None,
        })
    }
}

/// One framework API the adapter maps (or refuses to map).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ApiMapping {
    /// Framework API name, e.g. `View` or `Activity`.
    pub name: String,
    /// Nexa-side mapping, e.g. `nexa:ui/view`.
    pub mapping: String,
    /// Optional note about semantic differences.
    pub note: String,
}

/// One reproducible test proving part of the adapter.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AdapterTest {
    /// Test name.
    pub name: String,
    /// Repository-relative path to the test source or script.
    pub path: String,
    /// Whether the test ran green in this repository.
    pub verified: bool,
}

/// A parsed, validated adapter manifest.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Manifest {
    /// Stable adapter id (`react-native`, `flutter`, …).
    pub id: String,
    /// Framework name.
    pub framework: String,
    /// Framework version range, e.g. `>=0.72, <0.78`.
    pub framework_version: String,
    /// Nexa version range the adapter targets.
    pub nexa_version: String,
    /// Supported platforms.
    pub platforms: Vec<String>,
    /// Adapter strategy.
    pub strategy: Strategy,
    /// Host language of the framework (`typescript`, `kotlin`, `dart`, …).
    pub language: String,
    /// Parser used by a source transformer (`swc`, `javac`, `dart-analyzer`, …).
    pub parser: Option<String>,
    /// Runtime boundary for `runtime-bridge` adapters.
    pub boundary: Option<Boundary>,
    /// Entry points of the adapter package.
    pub entry_points: Vec<String>,
    /// Runtime dependencies (native libraries, interpreters, SDKs).
    pub dependencies: Vec<String>,
    /// Permissions the adapter needs (Android/iOS/browser).
    pub permissions: Vec<String>,
    /// Known semantic differences from the framework.
    pub semantic_differences: Vec<String>,
    /// APIs the adapter deliberately does not support.
    pub unsupported_apis: Vec<String>,
    /// API mappings.
    pub apis: Vec<ApiMapping>,
    /// Tests.
    pub tests: Vec<AdapterTest>,
    /// Whether a WASM component runs sandboxed.
    pub sandboxed: bool,
    /// Verification status.
    pub verification: Verification,
    /// Directory the manifest was loaded from (for path checks).
    pub root: PathBuf,
    /// Non-fatal notes produced by validation.
    pub warnings: Vec<String>,
}

impl Manifest {
    /// Parses and validates a manifest.
    pub fn parse(source: &str, origin: &str) -> Result<Self, Diagnostics> {
        let value = match parse_toml(source) {
            Ok(v) => v,
            Err(msg) => {
                let mut d = Diagnostics::new();
                d.push(Diagnostic::error(
                    codes::A0001,
                    Stage::Other,
                    Span::new(neo_file(), 0, 0),
                    format!("{origin}: {msg}"),
                ));
                return Err(d);
            }
        };
        let root = Path::new(origin)
            .parent()
            .map_or_else(PathBuf::new, Path::to_path_buf);
        let mut m = Manifest::from_value(&value, root)?;
        m.warnings.extend(m.validate());
        Ok(m)
    }

    fn from_value(v: &Table, root: PathBuf) -> Result<Self, Diagnostics> {
        let mut errs = Diagnostics::new();
        let mut required = Vec::new();
        let get_str = |key: &str, required: &mut Vec<String>| -> String {
            match v.get(key) {
                Some(Value::Str(s)) => s.clone(),
                _ => {
                    required.push(key.to_string());
                    String::new()
                }
            }
        };
        let opt_str = |key: &str| -> Option<String> {
            v.get(key).and_then(Value::as_str).map(str::to_string)
        };
        let str_list = |key: &str| -> Vec<String> {
            match v.get(key) {
                Some(Value::Array(items)) => items
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect(),
                Some(Value::Str(s)) => vec![s.clone()],
                _ => Vec::new(),
            }
        };
        let id = get_str("id", &mut required);
        let framework = get_str("framework", &mut required);
        let framework_version = get_str("framework_versions", &mut required);
        let nexa_version = get_str("nexa_version", &mut required);
        let language = get_str("language", &mut required);
        let strategy = match opt_str("strategy").as_deref().and_then(Strategy::parse) {
            Some(s) => s,
            None => {
                errs.push(Diagnostic::error(
                    codes::A0002,
                    Stage::Other,
                    Span::new(neo_file(), 0, 0),
                    "manifest `strategy` must be one of direct, binding-generator, \
                     source-transformer, runtime-bridge, wasm-component",
                ));
                Strategy::RuntimeBridge
            }
        };
        let verification = opt_str("verification")
            .as_deref()
            .and_then(Verification::parse)
            .unwrap_or(Verification::Designed);
        let boundary = opt_str("boundary").as_deref().and_then(Boundary::parse);
        let apis = v
            .get("apis")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| {
                        Some(ApiMapping {
                            name: item.get("name")?.as_str()?.to_string(),
                            mapping: item.get("mapping")?.as_str()?.to_string(),
                            note: item
                                .get("note")
                                .and_then(Value::as_str)
                                .unwrap_or_default()
                                .to_string(),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        let tests = v
            .get("tests")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| {
                        Some(AdapterTest {
                            name: item.get("name")?.as_str()?.to_string(),
                            path: item.get("path")?.as_str()?.to_string(),
                            verified: item
                                .get("verified")
                                .and_then(Value::as_bool)
                                .unwrap_or(false),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        let platforms = str_list("platforms");
        if platforms.is_empty() {
            errs.push(Diagnostic::error(
                codes::A0001,
                Stage::Other,
                Span::new(neo_file(), 0, 0),
                "manifest must list at least one platform",
            ));
        }
        for key in &required {
            errs.push(Diagnostic::error(
                codes::A0001,
                Stage::Other,
                Span::new(neo_file(), 0, 0),
                format!("manifest is missing required string key `{key}`"),
            ));
        }
        if v.get("unsupported_apis").is_none() {
            errs.push(Diagnostic::error(
                codes::A0001,
                Stage::Other,
                Span::new(neo_file(), 0, 0),
                "manifest must declare `unsupported_apis` (use `[]` to claim full coverage)",
            ));
        }
        if !errs.is_empty() {
            return Err(errs);
        }
        Ok(Self {
            id,
            framework,
            framework_version,
            nexa_version,
            platforms,
            strategy,
            language,
            parser: opt_str("parser"),
            boundary,
            entry_points: str_list("entry_points"),
            dependencies: str_list("dependencies"),
            permissions: str_list("permissions"),
            semantic_differences: str_list("semantic_differences"),
            unsupported_apis: str_list("unsupported_apis"),
            apis,
            tests,
            sandboxed: v.get("sandboxed").and_then(Value::as_bool).unwrap_or(false),
            verification,
            root,
            warnings: Vec::new(),
        })
    }

    /// Strategy-specific rules. Returns warnings (non-fatal notes).
    fn validate(&self) -> Vec<String> {
        let mut warnings = Vec::new();
        match self.strategy {
            Strategy::SourceTransformer => match &self.parser {
                None => warnings.push(format!(
                    "{}: `source-transformer` requires `parser = \"<real parser>\"`; without \
                         it the adapter may not claim AST-level transformation",
                    self.id
                )),
                Some(p) if p.contains("regex") || p.contains("regexp") => warnings.push(format!(
                    "{}: `{p}` is a pattern matcher, not a parser; source transformation must \
                         use a real AST (ADR-0007)",
                    self.id
                )),
                Some(_) => {}
            },
            Strategy::RuntimeBridge => {
                if self.boundary.is_none() {
                    warnings.push(format!(
                        "{}: `runtime-bridge` must declare `boundary = \"in-process\"|\"service\"`",
                        self.id
                    ));
                }
                if self.dependencies.is_empty() {
                    warnings.push(format!(
                        "{}: `runtime-bridge` must list its runtime dependencies (interpreter, \
                         SDK, or shared library)",
                        self.id
                    ));
                }
                if self.boundary == Some(Boundary::Service) && self.permissions.is_empty() {
                    warnings.push(format!(
                        "{}: a service boundary must declare the permissions it needs \
                         (network, filesystem, …)",
                        self.id
                    ));
                }
            }
            Strategy::WasmComponent => {
                if !self.sandboxed {
                    warnings.push(format!(
                        "{}: `wasm-component` must set `sandboxed = true`; untrusted plugin code \
                         never runs in-process",
                        self.id
                    ));
                }
            }
            Strategy::Direct | Strategy::BindingGenerator => {}
        }
        if self.verification == Verification::Verified && !self.tests.iter().any(|t| t.verified) {
            warnings.push(format!(
                "{}: `verification = \"verified\"` requires at least one `verified = true` test",
                self.id
            ));
        }
        if self.semantic_differences.is_empty() {
            warnings.push(format!(
                "{}: no `semantic_differences` declared; every non-trivial adapter has at least \
                 one (event loop, threading, GC, error model)",
                self.id
            ));
        }
        warnings
    }

    /// Errors that make the manifest unusable (as opposed to warnings).
    pub fn errors(&self) -> Vec<String> {
        let mut errors = Vec::new();
        match self.strategy {
            Strategy::SourceTransformer if self.parser.is_none() => errors.push(
                "source-transformer without a declared parser cannot guarantee AST-level \
                 semantics"
                    .to_string(),
            ),
            Strategy::WasmComponent if !self.sandboxed => {
                errors.push("wasm-component must be sandboxed".to_string())
            }
            Strategy::RuntimeBridge if self.boundary.is_none() => {
                errors.push("runtime-bridge must declare a boundary".to_string())
            }
            _ => {}
        }
        errors
    }

    /// Whether the adapter may be advertised as supported.
    pub fn is_supported(&self) -> bool {
        self.verification == Verification::Verified && self.errors().is_empty()
    }

    /// One-line summary used by `nexa adapter list`.
    pub fn summary(&self) -> String {
        format!(
            "{} ({}) {} {} platform(s), strategy {}, verification {}",
            self.id,
            self.framework,
            self.framework_version,
            self.platforms.len(),
            self.strategy.as_str(),
            self.verification.as_str()
        )
    }
}

/// A registry of adapter manifests discovered in a directory tree.
#[derive(Clone, Debug, Default)]
pub struct Registry {
    manifests: Vec<Manifest>,
}

/// Result of verifying every manifest in a registry.
#[derive(Clone, Debug, Default)]
pub struct VerifyReport {
    /// Human-readable lines (one per manifest).
    pub lines: Vec<String>,
    /// Number of manifests that failed verification.
    pub failures: usize,
    /// Number of manifests that produced warnings.
    pub warnings: usize,
}

impl VerifyReport {
    /// Whether any manifest failed.
    pub fn failed(&self) -> bool {
        self.failures > 0
    }
}

impl Registry {
    /// Loads every `*.toml` manifest in `dir`, recursively.
    pub fn load_dir(dir: &Path) -> Result<Self, String> {
        let mut manifests = Vec::new();
        let mut stack = vec![dir.to_path_buf()];
        while let Some(current) = stack.pop() {
            let entries =
                std::fs::read_dir(&current).map_err(|e| format!("{}: {e}", current.display()))?;
            for entry in entries {
                let entry = entry.map_err(|e| format!("{}: {e}", current.display()))?;
                let path = entry.path();
                if path.is_dir() {
                    stack.push(path);
                } else if path.extension().is_some_and(|e| e == "toml") {
                    let source = std::fs::read_to_string(&path)
                        .map_err(|e| format!("{}: {e}", path.display()))?;
                    if !source.contains("id =") {
                        continue;
                    }
                    match Manifest::parse(&source, &path.display().to_string()) {
                        Ok(m) => manifests.push(m),
                        Err(diags) => {
                            let mut msg = String::new();
                            for d in diags.iter() {
                                let _ = writeln!(msg, "{}: {}", d.code, d.message);
                            }
                            return Err(msg);
                        }
                    }
                }
            }
        }
        manifests.sort_by(|a, b| a.id.cmp(&b.id));
        Ok(Self { manifests })
    }

    /// Manifests in id order.
    pub fn manifests(&self) -> &[Manifest] {
        &self.manifests
    }

    /// Detects duplicate ids and overlapping framework/platform claims.
    pub fn conflicts(&self) -> Vec<String> {
        let mut out = Vec::new();
        for (i, a) in self.manifests.iter().enumerate() {
            for b in &self.manifests[i + 1..] {
                if a.id == b.id {
                    out.push(format!("duplicate adapter id `{}`", a.id));
                }
                if a.framework == b.framework
                    && a.platforms.iter().any(|p| b.platforms.contains(p))
                    && a.framework_version == b.framework_version
                {
                    out.push(format!(
                        "`{}` and `{}` claim the same framework/platform/version range \
                         ({} {} {:?})",
                        a.id, b.id, a.framework, a.framework_version, a.platforms
                    ));
                }
            }
        }
        out
    }

    /// Checks that every declared test path exists and that `verified` claims are
    /// backed by at least one test.
    pub fn verify(&self) -> VerifyReport {
        let mut report = VerifyReport::default();
        for m in &self.manifests {
            let mut problems = Vec::new();
            problems.extend(m.errors());
            for t in &m.tests {
                let path = m.root.join(&t.path);
                if !path.exists() {
                    problems.push(format!(
                        "test `{}` path `{}` does not exist",
                        t.name, t.path
                    ));
                }
                if t.verified && !path.exists() {
                    problems.push(format!(
                        "test `{}` is marked verified but is missing",
                        t.name
                    ));
                }
            }
            if m.verification == Verification::Verified && !m.tests.iter().any(|t| t.verified) {
                problems.push("verification is `verified` but no tested entry is verified".into());
            }
            if problems.is_empty() {
                report.lines.push(format!(
                    "ok   {} ({}) {} — {} test(s)",
                    m.id,
                    m.strategy.as_str(),
                    m.verification.as_str(),
                    m.tests.iter().filter(|t| t.verified).count()
                ));
            } else {
                report.failures += 1;
                for p in problems {
                    report.lines.push(format!("FAIL {}: {p}", m.id));
                }
            }
            if !m.warnings.is_empty() {
                report.warnings += 1;
                for w in &m.warnings {
                    report.lines.push(format!("warn {}: {w}", m.id));
                }
            }
        }
        for conflict in self.conflicts() {
            report.failures += 1;
            report.lines.push(format!("FAIL {conflict}"));
        }
        report
    }

    /// Renders the capability matrix as a Markdown table.
    pub fn language_support_matrix(&self) -> String {
        let mut out = String::new();
        out.push_str(
            "| Adapter | Framework | Versions | Platform(s) | Strategy | Verification |\n",
        );
        out.push_str("|---|---|---|---|---|---|\n");
        for m in &self.manifests {
            let _ = writeln!(
                out,
                "| `{}` | {} | `{}` | {} | {} | {} |",
                m.id,
                m.framework,
                m.framework_version,
                m.platforms.join(", "),
                m.strategy.as_str(),
                m.verification.as_str()
            );
        }
        out
    }
}

// ---------------------------------------------------------------------------
// Minimal TOML reader
// ---------------------------------------------------------------------------

/// TOML subset: tables, arrays of tables, strings, integers, booleans, arrays.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Value {
    /// String value.
    Str(String),
    /// Integer value.
    Int(i64),
    /// Boolean value.
    Bool(bool),
    /// Array value.
    Array(Vec<Value>),
    /// Table value.
    Table(Table),
}

/// A TOML table.
pub type Table = BTreeMap<String, Value>;

impl Value {
    fn get(&self, key: &str) -> Option<&Value> {
        self.as_table().and_then(|t| t.get(key))
    }
    fn as_str(&self) -> Option<&str> {
        match self {
            Self::Str(s) => Some(s),
            _ => None,
        }
    }
    fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(b) => Some(*b),
            _ => None,
        }
    }
    fn as_array(&self) -> Option<&[Value]> {
        match self {
            Self::Array(a) => Some(a),
            _ => None,
        }
    }
    fn as_table(&self) -> Option<&Table> {
        match self {
            Self::Table(t) => Some(t),
            _ => None,
        }
    }
}

/// Parses the TOML subset used by adapter manifests.
pub fn parse_toml(source: &str) -> Result<Table, String> {
    let mut root = Table::new();
    let mut current: Vec<String> = Vec::new();
    // Multi-line arrays: `key = [` … `]`, one element per line.
    let mut pending: Option<(String, String)> = None;
    for (lineno, raw) in source.lines().enumerate() {
        let stripped = strip_comment(raw);
        let line = stripped.trim();
        if let Some((key, mut buffer)) = pending.take() {
            buffer.push(' ');
            buffer.push_str(line);
            if bracket_balanced(&buffer) {
                let value =
                    parse_value(buffer.trim()).map_err(|e| format!("line {}: {e}", lineno + 1))?;
                set_path(&mut root, &current, &key, value)
                    .map_err(|e| format!("line {}: {e}", lineno + 1))?;
            } else {
                pending = Some((key, buffer));
            }
            continue;
        }
        let stripped = strip_comment(raw);
        let line = stripped.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(rest) = line.strip_prefix("[[") {
            let name = rest
                .strip_suffix("]]")
                .ok_or_else(|| format!("line {}: unclosed array-of-tables header", lineno + 1))?
                .trim();
            let count = match root.get(name) {
                Some(Value::Array(items)) => items.len(),
                _ => 0,
            };
            let key = format!("{name}\u{0}{count}");
            insert_path(&mut root, &key, &mut current);
            continue;
        }
        if let Some(rest) = line.strip_prefix('[') {
            let name = rest
                .strip_suffix(']')
                .ok_or_else(|| format!("line {}: unclosed table header", lineno + 1))?
                .trim();
            let key = name.to_string();
            insert_path(&mut root, &key, &mut current);
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            return Err(format!("line {}: expected `key = value`", lineno + 1));
        };
        let raw_value = value.trim();
        if raw_value.starts_with('[') && !bracket_balanced(raw_value) {
            pending = Some((key.trim().to_string(), raw_value.to_string()));
            continue;
        }
        let value = parse_value(raw_value).map_err(|e| format!("line {}: {e}", lineno + 1))?;
        set_path(&mut root, &current, key.trim(), value)
            .map_err(|e| format!("line {}: {e}", lineno + 1))?;
    }
    if pending.is_some() {
        return Err("unterminated array".to_string());
    }
    Ok(root)
}

/// Whether `[`/`]` are balanced outside string literals.
fn bracket_balanced(text: &str) -> bool {
    let mut depth = 0i32;
    let mut in_string = false;
    let mut escaped = false;
    for c in text.chars() {
        if in_string {
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == '"' {
                in_string = false;
            }
            continue;
        }
        match c {
            '"' => in_string = true,
            '[' => depth += 1,
            ']' => depth -= 1,
            _ => {}
        }
    }
    depth <= 0 && !in_string
}

fn strip_comment(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut in_string = false;
    let mut escaped = false;
    for c in line.chars() {
        if in_string {
            out.push(c);
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == '"' {
                in_string = false;
            }
            continue;
        }
        if c == '"' {
            in_string = true;
            out.push(c);
        } else if c == '#' {
            break;
        } else {
            out.push(c);
        }
    }
    out
}

fn insert_path(root: &mut Table, key: &str, current: &mut Vec<String>) {
    let mut parts = key.split('\u{0}');
    let name = parts.next().unwrap_or_default().to_string();
    let index = parts.next().and_then(|s| s.parse::<usize>().ok());
    match index {
        Some(index) => {
            let entry = root
                .entry(name.clone())
                .or_insert_with(|| Value::Array(Vec::new()));
            if let Value::Array(items) = entry {
                while items.len() <= index {
                    items.push(Value::Table(Table::new()));
                }
            }
        }
        None => {
            root.insert(name.clone(), Value::Table(Table::new()));
        }
    }
    *current = vec![name];
}

fn set_path(root: &mut Table, current: &[String], key: &str, value: Value) -> Result<(), String> {
    let Some(name) = current.first() else {
        root.insert(key.to_string(), value);
        return Ok(());
    };
    let entry = root
        .entry(name.clone())
        .or_insert_with(|| Value::Table(Table::new()));
    let table = match entry {
        Value::Table(t) => t,
        Value::Array(items) => match items.last_mut() {
            Some(Value::Table(t)) => t,
            _ => return Err("array-of-tables entry is not a table".into()),
        },
        _ => return Err("table path does not resolve".into()),
    };
    table.insert(key.to_string(), value);
    Ok(())
}

fn parse_value(text: &str) -> Result<Value, String> {
    let t = text.trim();
    if t.starts_with('"') {
        if !t.ends_with('"') || t.len() < 2 {
            return Err("unterminated string".into());
        }
        return Ok(Value::Str(unescape(&t[1..t.len() - 1])));
    }
    if t.starts_with('[') {
        if !t.ends_with(']') {
            return Err("unterminated array".into());
        }
        let inner = &t[1..t.len() - 1];
        let mut items = Vec::new();
        for part in split_array(inner) {
            if part.trim().is_empty() {
                continue;
            }
            items.push(parse_value(part.trim())?);
        }
        return Ok(Value::Array(items));
    }
    match t {
        "true" => return Ok(Value::Bool(true)),
        "false" => return Ok(Value::Bool(false)),
        _ => {}
    }
    t.replace('_', "")
        .parse::<i64>()
        .map(Value::Int)
        .map_err(|_| format!("invalid value `{t}`"))
}

fn split_array(inner: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_string = false;
    for c in inner.chars() {
        match c {
            '"' => {
                in_string = !in_string;
                cur.push(c);
            }
            ',' if !in_string => out.push(std::mem::take(&mut cur)),
            _ => cur.push(c),
        }
    }
    if !cur.trim().is_empty() {
        out.push(cur);
    }
    out
}

fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some('"') => out.push('"'),
                Some('\\') => out.push('\\'),
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
                None => out.push('\\'),
            }
        } else {
            out.push(c);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const MANIFEST: &str = r#"
schema = 1
id = "flutter"
framework = "Flutter"
framework_versions = ">=3.10, <4.0"
nexa_version = ">=0.1, <0.2"
platforms = ["android", "ios", "linux"]
language = "dart"
strategy = "runtime-bridge"
boundary = "in-process"
entry_points = ["lib/src/nexa_bridge.dart"]
dependencies = ["libflutter.so", "libnexa_flutter_bridge.so"]
permissions = []
semantic_differences = ["Widget rebuilds are synchronous; Nexa calls are not"]
unsupported_apis = ["PlatformView"]
verification = "experimental"

[[apis]]
name = "MethodChannel"
mapping = "nexa:interop/channel"
note = "Only string and byte payloads in 0.1"

[[tests]]
name = "bridge_smoke"
path = "tests/flutter_bridge.sh"
verified = false
"#;

    #[test]
    fn parses_manifest_with_apis_and_tests() {
        let m = Manifest::parse(MANIFEST, "adapters/flutter/adapter.toml").unwrap();
        assert_eq!(m.id, "flutter");
        assert_eq!(m.strategy, Strategy::RuntimeBridge);
        assert_eq!(m.boundary, Some(Boundary::InProcess));
        assert_eq!(m.apis.len(), 1);
        assert_eq!(m.tests.len(), 1);
        assert_eq!(m.unsupported_apis, vec!["PlatformView"]);
        assert_eq!(m.verification, Verification::Experimental);
    }

    #[test]
    fn source_transformer_requires_a_real_parser() {
        let mut text = MANIFEST.replace("runtime-bridge", "source-transformer");
        text = text.replace("boundary = \"in-process\"\n", "");
        let m = Manifest::parse(&text, "adapters/x/adapter.toml").unwrap();
        assert!(!m.errors().is_empty());
        assert!(m.warnings.iter().any(|w| w.contains("parser")));
    }

    #[test]
    fn missing_unsupported_apis_is_an_error() {
        let text = MANIFEST.replace("unsupported_apis = [\"PlatformView\"]\n", "");
        let err = Manifest::parse(&text, "x.toml").unwrap_err();
        assert!(err.iter().any(|d| d.message.contains("unsupported_apis")));
    }

    #[test]
    fn wasm_requires_sandbox() {
        let text = MANIFEST
            .replace("runtime-bridge", "wasm-component")
            .replace("boundary = \"in-process\"\n", "");
        let m = Manifest::parse(&text, "x.toml").unwrap();
        assert!(m.errors().iter().any(|e| e.contains("sandboxed")));
    }

    #[test]
    fn verified_requires_a_verified_test() {
        let text = MANIFEST.replace(
            "verification = \"experimental\"",
            "verification = \"verified\"",
        );
        let m = Manifest::parse(&text, "x.toml").unwrap();
        assert!(m.warnings.iter().any(|w| w.contains("verified")));
    }

    #[test]
    fn registry_detects_duplicate_ids_and_missing_tests() {
        let dir = std::env::temp_dir().join(format!("nexa-adapter-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.toml"), MANIFEST).unwrap();
        std::fs::write(dir.join("b.toml"), MANIFEST).unwrap();
        let reg = Registry::load_dir(&dir).unwrap();
        assert_eq!(reg.manifests().len(), 2);
        assert!(reg.conflicts().iter().any(|c| c.contains("duplicate")));
        let report = reg.verify();
        assert!(report.failed());
        assert!(report.lines.iter().any(|l| l.contains("does not exist")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn toml_comments_and_escapes() {
        let v = parse_toml("a = \"x\\ny\" # trailing\nb = [\"p\", \"q\"]\nc = true\n").unwrap();
        assert_eq!(v.get("a").unwrap().as_str(), Some("x\ny"));
        assert_eq!(v.get("b").unwrap().as_array().unwrap().len(), 2);
        assert_eq!(v.get("c").unwrap().as_bool(), Some(true));
    }
}
