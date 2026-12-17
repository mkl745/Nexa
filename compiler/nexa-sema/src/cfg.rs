//! Conditional compilation (`#[cfg(...)]`) evaluation and item filtering.
//!
//! `MODULE_SYSTEM.md` §5 defines a finite cfg vocabulary:
//!
//! * keys: `target_os`, `target_arch`, `feature` (string-valued predicates);
//! * combinators: `all(...)`, `any(...)`, `not(...)`;
//! * several top-level arguments to `#[cfg(...)]` are an implicit `all`.
//!
//! Values are taken from the build environment (target triple + manifest
//! feature set), never from ambient source-level environment reads. Invalid
//! keys, malformed predicates, and missing string values report `E0701`.
//!
//! Filtering removes non-selected items before name resolution, removes the
//! `cfg` attribute from selected items, and optionally strips `#[test]`
//! functions for non-test builds. Inline module bodies are filtered
//! recursively.

use std::collections::BTreeSet;

use nexa_ast::{Attribute, AttributeArgument, AttributeValue, Item, ItemKind, Program};
use nexa_diag::{Diagnostic, Diagnostics, Stage};

/// Diagnostic code for invalid attributes (including malformed `cfg`).
const E0701: &str = "E0701";

/// Compile-time configuration environment used for `#[cfg]` evaluation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CfgEnv {
    /// Target operating system name (`linux`, `windows`, `darwin`).
    pub target_os: String,
    /// Target CPU architecture (`x86_64`, `aarch64`).
    pub target_arch: String,
    /// Enabled manifest features for the package being compiled.
    pub features: BTreeSet<String>,
}

impl Default for CfgEnv {
    fn default() -> Self {
        Self::host()
    }
}

impl CfgEnv {
    /// The host target's cfg environment with no enabled features.
    #[must_use]
    pub fn host() -> Self {
        let target_os = match std::env::consts::OS {
            "macos" => "darwin",
            other => other,
        };
        let target_arch = std::env::consts::ARCH;
        Self {
            target_os: target_os.to_string(),
            target_arch: target_arch.to_string(),
            features: BTreeSet::new(),
        }
    }

    /// Builds a cfg environment from explicit target names and features.
    #[must_use]
    pub fn new(
        target_os: impl Into<String>,
        target_arch: impl Into<String>,
        features: impl IntoIterator<Item = String>,
    ) -> Self {
        Self {
            target_os: target_os.into(),
            target_arch: target_arch.into(),
            features: features.into_iter().collect(),
        }
    }

    /// Evaluates one predicate argument, returning `None` when malformed.
    fn eval_arg(&self, arg: &AttributeArgument, diagnostics: &mut Diagnostics) -> Option<bool> {
        let names: Vec<&str> = arg.path.segments.iter().map(String::as_str).collect();
        if names.len() == 1 && matches!(names[0], "all" | "any" | "not") {
            let combinator = names[0];
            let AttributeValue::Nested(inner) = arg.value.as_ref()? else {
                diagnostics.push(Diagnostic::error(
                    E0701,
                    Stage::Type,
                    arg.path.span,
                    format!("`cfg({combinator}(...))` requires nested predicates"),
                ));
                return None;
            };
            if combinator == "not" && inner.len() != 1 {
                diagnostics.push(Diagnostic::error(
                    E0701,
                    Stage::Type,
                    arg.path.span,
                    "`cfg(not(...))` takes exactly one predicate",
                ));
                return None;
            }
            let mut values = Vec::with_capacity(inner.len());
            for nested in inner {
                values.push(self.eval_arg(nested, diagnostics)?);
            }
            return Some(match combinator {
                "all" => values.iter().all(|v| *v),
                "any" => values.iter().any(|v| *v),
                _ => !values[0],
            });
        }
        if names.len() == 1 && matches!(names[0], "target_os" | "target_arch" | "feature") {
            let key = names[0];
            let raw = match arg.value.as_ref() {
                Some(AttributeValue::String(raw)) => raw.clone(),
                Some(AttributeValue::Name(name)) => name.clone(),
                _ => {
                    diagnostics.push(Diagnostic::error(
                        E0701,
                        Stage::Type,
                        arg.path.span,
                        format!("`cfg({key} = ...)` requires a string value"),
                    ));
                    return None;
                }
            };
            let value = unquote(&raw);
            return Some(match key {
                "target_os" => self.target_os == value,
                "target_arch" => self.target_arch == value,
                _ => self.features.contains(&value),
            });
        }
        diagnostics.push(Diagnostic::error(
            E0701,
            Stage::Type,
            arg.path.span,
            format!("unsupported `cfg` key `{}`", arg.path.display_name()),
        ));
        None
    }

    /// Evaluates a `#[cfg(...)]` attribute.
    ///
    /// Returns `None` when the predicate is malformed (a diagnostic is
    /// emitted); several arguments are an implicit conjunction.
    fn eval_attribute(&self, attribute: &Attribute, diagnostics: &mut Diagnostics) -> Option<bool> {
        let mut result = true;
        for arg in &attribute.arguments {
            let value = self.eval_arg(arg, diagnostics)?;
            result = result && value;
        }
        Some(result)
    }
}

/// Strips surrounding quotes and simple escapes from an attribute string
/// token spelling (the parser stores raw source spellings including quotes).
fn unquote(raw: &str) -> String {
    let trimmed = raw.strip_prefix('"').and_then(|s| s.strip_suffix('"'));
    let Some(inner) = trimmed else {
        return raw.to_string();
    };
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(ch) = chars.next() {
        if ch != '\\' {
            out.push(ch);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') => out.push('\r'),
            Some('0') => out.push('\0'),
            Some('"') => out.push('"'),
            Some('\\') => out.push('\\'),
            Some(other) => {
                out.push('\\');
                out.push(other);
            }
            None => out.push('\\'),
        }
    }
    out
}

/// Whether `attributes` contains a `test` attribute (path last segment).
#[must_use]
pub fn has_test_attribute(attributes: &[Attribute]) -> bool {
    attributes
        .iter()
        .any(|a| a.path.segments.last().map(String::as_str) == Some("test"))
}

/// Whether `attributes` contains a `cfg` attribute.
#[must_use]
pub fn has_cfg_attribute(attributes: &[Attribute]) -> bool {
    attributes
        .iter()
        .any(|a| a.path.segments.as_slice() == ["cfg"])
}

/// Filters a program's items for the given cfg environment.
///
/// * Items whose `#[cfg]` evaluates false (or is malformed, with `E0701`) are
///   removed.
/// * `cfg` attributes are stripped from surviving items.
/// * When `strip_tests` is true, top-level/inline `#[test]` functions are
///   removed (used for non-test builds).
/// * Inline module bodies are filtered recursively.
///
/// Returns the number of removed items.
pub fn filter_program(
    program: &mut Program,
    env: &CfgEnv,
    strip_tests: bool,
    diagnostics: &mut Diagnostics,
) -> usize {
    filter_items(&mut program.items, env, strip_tests, diagnostics)
}

fn filter_items(
    items: &mut Vec<Item>,
    env: &CfgEnv,
    strip_tests: bool,
    diagnostics: &mut Diagnostics,
) -> usize {
    let mut removed = 0;
    let mut kept = Vec::with_capacity(items.len());
    for mut item in items.drain(..) {
        let mut selected = true;
        let mut had_cfg = false;
        let mut remaining_attrs = Vec::with_capacity(item.attributes.len());
        for attribute in item.attributes.drain(..) {
            if attribute.path.segments.as_slice() == ["cfg"] {
                had_cfg = true;
                match env.eval_attribute(&attribute, diagnostics) {
                    Some(true) => {}
                    Some(false) | None => selected = false,
                }
            } else {
                remaining_attrs.push(attribute);
            }
        }
        if !selected {
            removed += 1;
            continue;
        }
        item.attributes = remaining_attrs;
        let _ = had_cfg;
        if strip_tests
            && matches!(item.kind, ItemKind::Function(_))
            && has_test_attribute(&item.attributes)
        {
            removed += 1;
            continue;
        }
        if let ItemKind::Module(module) = &mut item.kind
            && let Some(body) = &mut module.body
        {
            removed += filter_items(body, env, strip_tests, diagnostics);
        }
        kept.push(item);
    }
    *items = kept;
    removed
}

#[cfg(test)]
mod tests {
    use super::*;
    use nexa_ast::Surface;
    use nexa_source::{FileId, SourceMap};

    fn env(features: &[&str]) -> CfgEnv {
        CfgEnv::new("linux", "x86_64", features.iter().map(|s| (*s).to_string()))
    }

    #[test]
    fn unquote_handles_escapes() {
        assert_eq!(unquote("\"linux\""), "linux");
        assert_eq!(unquote("\"a\\nb\""), "a\nb");
        assert_eq!(unquote("unquoted"), "unquoted");
    }

    #[test]
    fn filters_items_by_target_and_feature() {
        let source = "\
#[cfg(target_os = \"windows\")]
fn win_only() -> I32 = 1
#[cfg(target_os = \"linux\", target_arch = \"x86_64\")]
fn linux_only() -> I32 = 2
#[cfg(any(feature = \"extra\", feature = \"missing\"))]
fn extra_only() -> I32 = 3
#[cfg(not(feature = \"extra\"))]
fn no_extra() -> I32 = 4
fn always() -> I32 = 5
";
        let mut sources = SourceMap::new();
        let file = sources.add_file("cfg.nx", source);
        let parsed = nexa_parser::parse(file, source, Surface::Mixed);
        assert!(!parsed.diagnostics.has_errors());
        let mut program = parsed.program;
        let mut diags = Diagnostics::new();
        let removed = filter_program(&mut program, &env(&["extra"]), false, &mut diags);
        assert!(diags.is_empty(), "{:?}", diags.as_slice());
        assert_eq!(removed, 2);
        let names: Vec<String> = program
            .items
            .iter()
            .filter_map(|item| match &item.kind {
                ItemKind::Function(f) => Some(f.name.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(names, vec!["linux_only", "extra_only", "always"]);
        for item in &program.items {
            assert!(!has_cfg_attribute(&item.attributes));
        }
    }

    #[test]
    fn malformed_cfg_reports_e0701() {
        let source =
            "#[cfg(unix)]\nfn f() -> I32 = 1\n#[cfg(target_os = \"linux\")]\nfn g() -> I32 = 2\n";
        let mut sources = SourceMap::new();
        let file = sources.add_file("bad_cfg.nx", source);
        let parsed = nexa_parser::parse(file, source, Surface::Mixed);
        let mut program = parsed.program;
        let mut diags = Diagnostics::new();
        filter_program(&mut program, &env(&[]), false, &mut diags);
        assert!(diags.has_errors());
        assert!(diags.as_slice().iter().any(|d| d.code == "E0701"));
        assert_eq!(program.items.len(), 1);
    }

    #[test]
    fn strip_tests_removes_test_functions_only() {
        let source = "#[test]\nfn t() -> () { () }\nfn helper() -> () { () }\n#[test]\nfn keep_non_fn() -> () { () }\n";
        let mut sources = SourceMap::new();
        let file = sources.add_file("tests.nx", source);
        let parsed = nexa_parser::parse(file, source, Surface::Mixed);
        let mut program = parsed.program;
        let mut diags = Diagnostics::new();
        filter_program(&mut program, &env(&[]), true, &mut diags);
        let names: Vec<String> = program
            .items
            .iter()
            .filter_map(|item| match &item.kind {
                ItemKind::Function(f) => Some(f.name.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(names, vec!["helper"]);
        let _ = FileId(0);
    }
}
