//! Test harness generation for `nexa test`.
//!
//! Harness injection happens **after** semantic analysis succeeds with test
//! functions retained (`strip_tests = false` for the root package), so the
//! generator can rely on resolved types (unit vs. `Result<(), E>`) and known
//! module paths.
//!
//! For every module that directly contains tests or has a child module with
//! tests, one aggregator function is synthesized:
//!
//! ```text
//! pub fn nexa_test_harness_<n>() -> Result<(), str> {
//!     let mut failed: I32 = 0;
//!     match std::console::write("test math::adds ... ") {
//!         Ok(_) => { () },
//!         Err(_) => { () },
//!     };
//!     adds();
//!     match std::console::print("ok") { Ok(_) => { () }, Err(_) => { () }, };
//!     match failed_style_test() {
//!         Ok(_) => { ... print("ok") ... },
//!         Err(_) => { failed = failed + 1; ... print("FAILED") ... },
//!     };
//!     if failed > 0 { Err("tests failed") } else { Ok(()) }
//! }
//! ```
//!
//! The root module's aggregator is named `main` and replaces any user `main`
//! in test builds. `()`-returning tests pass by returning; a panic aborts the
//! test binary (panic = abort) and the CLI reports the crashed run. Test
//! names printed by the harness are module-qualified
//! (`test <mod::path::name> ... ok`).

use std::collections::BTreeMap;

use nexa_ast::{Item, ItemKind, Program};
use nexa_diag::{Diagnostic, Diagnostics, Stage};
use nexa_parser::parse;
use nexa_sema::AnalysisOutput;
use nexa_sema::builtins::DEF_RESULT;
use nexa_sema::model::SourceUnit;
use nexa_sema::types::Ty;
use nexa_source::{SourceMap, Span};

use crate::codes;
use crate::manifest::BuildError;

/// Diagnostic code for unsupported test signatures.
pub const E_TEST_SIGNATURE: &str = codes::E0831;

/// How a test function returns.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TestReturn {
    /// `()` (or `!`, or omitted return type).
    Unit,
    /// `Result<(), E>`.
    Result,
}

/// One discovered test function.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TestCase {
    /// Function name as declared.
    pub name: String,
    /// Module path (empty for the root module).
    pub module_path: Vec<String>,
    /// Return shape.
    pub returns: TestReturn,
}

impl TestCase {
    /// Qualified display name (`mod::path::name` or `name`).
    #[must_use]
    pub fn qualified_name(&self) -> String {
        if self.module_path.is_empty() {
            self.name.clone()
        } else {
            format!("{}::{}", self.module_path.join("::"), self.name)
        }
    }
}

/// Result of harness injection.
#[derive(Clone, Debug, Default)]
pub struct HarnessReport {
    /// Discovered tests in deterministic order (module pre-order, then source
    /// order within each module).
    pub tests: Vec<TestCase>,
    /// Diagnostics produced while validating test signatures.
    pub diagnostics: Diagnostics,
}

/// Discovers and validates test functions in the root package's units.
///
/// # Errors
/// None directly; signature violations are returned as `E0831` diagnostics
/// in the [`HarnessReport`].
#[must_use]
pub fn discover_tests(
    analysis: &AnalysisOutput,
    units: &[SourceUnit],
    package_of_unit: &[usize],
    root_index: usize,
    root_module_path: &[String],
) -> HarnessReport {
    let tree = ModuleTree::build(units, package_of_unit, root_index);
    let mut report = HarnessReport::default();
    let ordered = tree.ordered_paths(root_module_path);
    for path in ordered {
        let node = &tree.nodes[&path];
        for test in &node.tests {
            match classify_test_in_module(&test.function, test.span, &path, analysis) {
                TestKind::Valid(returns) => report.tests.push(TestCase {
                    name: test.name.clone(),
                    module_path: path.clone(),
                    returns,
                }),
                TestKind::Invalid(message) => {
                    report.diagnostics.push(Diagnostic::error(
                        E_TEST_SIGNATURE,
                        Stage::Type,
                        test.span,
                        message,
                    ));
                }
            }
        }
    }
    report
}

/// Injects harness aggregators into `units` (mutating their ASTs) and returns
/// the discovered tests plus any validation diagnostics.
///
/// Splice rules:
/// * root module: the user's `main` is removed and `fn main() -> Result<(),
///   str>` (the root aggregator) is appended to the root unit;
/// * other unit-backed modules: the aggregator is appended to that unit;
/// * inline modules: the aggregator is inserted into the inline module body
///   inside its owning unit.
///
/// # Errors
/// Returns `E0831` when generated harness text fails to parse (an internal
/// invariant violation) or when a unit cannot be located.
#[allow(clippy::too_many_arguments)]
pub fn inject_harness(
    analysis: &AnalysisOutput,
    units: &mut [SourceUnit],
    sources: &mut SourceMap,
    package_of_unit: &[usize],
    root_index: usize,
    root_module_path: &[String],
    excluded_namespaces: &[Vec<String>],
    filter: Option<&str>,
) -> Result<HarnessReport, BuildError> {
    let tree = ModuleTree::build(units, package_of_unit, root_index);
    // Drop excluded subtrees (e.g. a mounted self-library during a binary
    // test build) so their tests are not aggregated twice.
    let tree = tree.without_subtrees(excluded_namespaces);
    let ordered = tree.ordered_paths(root_module_path);

    // 1. Validate signatures and collect per-module data.
    let mut report = HarnessReport::default();
    let mut tests_by_module: BTreeMap<Vec<String>, Vec<(String, TestReturn)>> = BTreeMap::new();
    for path in &ordered {
        let node = &tree.nodes[path];
        for test in &node.tests {
            let qualified = if path.is_empty() {
                test.name.clone()
            } else {
                format!("{}::{}", path.join("::"), test.name)
            };
            if let Some(needle) = filter
                && !qualified.contains(needle)
            {
                continue;
            }
            match classify_test_in_module(&test.function, test.span, path, analysis) {
                TestKind::Valid(returns) => {
                    report.tests.push(TestCase {
                        name: test.name.clone(),
                        module_path: path.clone(),
                        returns,
                    });
                    tests_by_module
                        .entry(path.clone())
                        .or_default()
                        .push((test.name.clone(), returns));
                }
                TestKind::Invalid(message) => {
                    report.diagnostics.push(Diagnostic::error(
                        E_TEST_SIGNATURE,
                        Stage::Type,
                        test.span,
                        message,
                    ));
                }
            }
        }
    }

    // 2. Allocate aggregator names for modules that need one (bottom-up
    //    necessity, top-down naming for determinism).
    let mut aggregator_names: BTreeMap<Vec<String>, String> = BTreeMap::new();
    let mut next_index: u32 = 0;
    for path in &ordered {
        let has_tests = tests_by_module.get(path).is_some_and(|t| !t.is_empty());
        let has_child_agg = child_paths(&tree, path)
            .iter()
            .any(|child| aggregator_names.contains_key(child));
        // The root module always gets a harness `main` so a test binary never
        // executes the user's `main` when no tests were discovered.
        let is_root = path.as_slice() == root_module_path;
        if !has_tests && !has_child_agg && !is_root {
            continue;
        }
        let node = &tree.nodes[path];
        let mut name = format!("nexa_test_harness_{next_index}");
        while node.function_names.contains(&name) {
            next_index += 1;
            name = format!("nexa_test_harness_{next_index}");
        }
        next_index += 1;
        aggregator_names.insert(path.clone(), name);
    }

    // 3. Generate and splice in path order.
    for path in &ordered {
        let Some(fn_name) = aggregator_names.get(path) else {
            continue;
        };
        let node = &tree.nodes[path];
        let is_root = path.as_slice() == root_module_path;
        let tests = tests_by_module.get(path).cloned().unwrap_or_default();
        let children: Vec<Vec<String>> = child_paths(&tree, path)
            .into_iter()
            .filter(|child| aggregator_names.contains_key(child))
            .collect();
        let mut text = String::new();
        let emit_name = if is_root { "main" } else { fn_name.as_str() };
        if is_root {
            text.push_str(&format!(
                "fn {emit_name}() -> Result<(), str> {{\n    let mut failed: I32 = 0;\n"
            ));
        } else {
            text.push_str(&format!(
                "pub fn {emit_name}() -> Result<(), str> {{\n    let mut failed: I32 = 0;\n"
            ));
        }
        for (test_name, returns) in tests.iter().filter(|(test_name, _)| {
            let qualified = if path.is_empty() {
                test_name.clone()
            } else {
                format!("{}::{test_name}", path.join("::"))
            };
            filter.is_none_or(|needle| qualified.contains(needle))
        }) {
            let qualified = if path.is_empty() {
                test_name.clone()
            } else {
                format!("{}::{test_name}", path.join("::"))
            };
            let literal = escape_string(&format!("test {qualified} ... "));
            text.push_str(&format!(
                "    match std::console::write(\"{literal}\") {{\n        Ok(_) => {{ () }},\n        Err(_) => {{ () }},\n    }};\n"
            ));
            match returns {
                TestReturn::Unit => {
                    text.push_str(&format!("    {test_name}();\n"));
                    text.push_str(
                        "    match std::console::print(\"ok\") {\n        Ok(_) => { () },\n        Err(_) => { () },\n    };\n",
                    );
                }
                TestReturn::Result => {
                    text.push_str(&format!(
                        "    match {test_name}() {{\n        Ok(_) => {{\n            match std::console::print(\"ok\") {{\n                Ok(_) => {{ () }},\n                Err(_) => {{ () }},\n            }};\n        }},\n        Err(_) => {{\n            failed = failed + 1;\n            match std::console::print(\"FAILED\") {{\n                Ok(_) => {{ () }},\n                Err(_) => {{ () }},\n            }};\n        }},\n    }};\n"
                    ));
                }
            }
        }
        for child in &children {
            let child_name = child.last().cloned().unwrap_or_default();
            let child_fn = &aggregator_names[child];
            text.push_str(&format!(
                "    match {child_name}::{child_fn}() {{\n        Ok(_) => {{ () }},\n        Err(_) => {{ failed = failed + 1; () }},\n    }};\n"
            ));
        }
        text.push_str("    if failed > 0 { Err(\"tests failed\") } else { Ok(()) }\n}\n");

        // Parse the generated text in a synthetic source file.
        let synthetic_name = if path.is_empty() {
            "<root>.test-harness.nx".to_string()
        } else {
            format!("{}.test-harness.nx", path.join("_"))
        };
        let harness_file = sources.add_file(synthetic_name, text.clone());
        let parsed = parse(harness_file, &text, nexa_ast::Surface::Mixed);
        if parsed.diagnostics.has_errors() {
            let mut diags = parsed.diagnostics;
            diags.push(Diagnostic::error(
                E_TEST_SIGNATURE,
                Stage::Type,
                Span::default(),
                "internal error: generated test harness failed to parse",
            ));
            report.diagnostics.extend(diags);
            continue;
        }
        let Some(item) = parsed
            .program
            .items
            .into_iter()
            .find(|i| matches!(i.kind, ItemKind::Function(_)))
        else {
            return Err(BuildError::plain(
                E_TEST_SIGNATURE,
                "internal error: generated test harness contained no function",
                None,
            ));
        };

        // Splice into the owning module.
        if let Some(unit_idx) = node.unit_index {
            if is_root {
                remove_user_main(&mut units[unit_idx].program);
            }
            units[unit_idx].program.items.push(item);
        } else if let Some((owner_unit, relative)) = &node.inline_location {
            let program = &mut units[*owner_unit].program;
            if !insert_into_inline_module(program, relative, item.clone()) {
                return Err(BuildError::plain(
                    E_TEST_SIGNATURE,
                    format!(
                        "internal error: cannot locate inline module `{}` for test harness injection",
                        path.join("::")
                    ),
                    None,
                ));
            }
        }
    }

    Ok(report)
}

enum TestKind {
    Valid(TestReturn),
    Invalid(String),
}

struct TestFn {
    name: String,
    span: Span,
    function: nexa_ast::Function,
}

struct ModuleNode {
    unit_index: Option<usize>,
    /// For inline modules: `(owner unit index, relative inline path)`.
    inline_location: Option<(usize, Vec<String>)>,
    tests: Vec<TestFn>,
    function_names: Vec<String>,
    children: Vec<String>,
}

struct ModuleTree {
    nodes: BTreeMap<Vec<String>, ModuleNode>,
}

impl ModuleTree {
    fn build(units: &[SourceUnit], package_of_unit: &[usize], root_index: usize) -> Self {
        let mut nodes: BTreeMap<Vec<String>, ModuleNode> = BTreeMap::new();
        for (unit_idx, unit) in units.iter().enumerate() {
            if package_of_unit.get(unit_idx).copied().unwrap_or(0) != root_index {
                continue;
            }
            let entry = nodes
                .entry(unit.module_path.clone())
                .or_insert_with(|| ModuleNode {
                    unit_index: None,
                    inline_location: None,
                    tests: Vec::new(),
                    function_names: Vec::new(),
                    children: Vec::new(),
                });
            entry.unit_index = Some(unit_idx);
            let mut pending = Vec::new();
            collect_items(
                &unit.program.items,
                &unit.module_path,
                None,
                unit_idx,
                &mut nodes,
                &mut pending,
            );
        }
        Self { nodes }
    }

    fn without_subtrees(self, excluded: &[Vec<String>]) -> Self {
        if excluded.is_empty() {
            return self;
        }
        let nodes = self
            .nodes
            .into_iter()
            .filter(|(path, _)| {
                !excluded.iter().any(|prefix| {
                    path.len() >= prefix.len() && &path[..prefix.len()] == prefix.as_slice()
                })
            })
            .map(|(path, mut node)| {
                if let Some((_, parent)) = path.split_last() {
                    node.children.retain(|child_name| {
                        let mut child = parent.to_vec();
                        child.push(child_name.clone());
                        !excluded.iter().any(|prefix| {
                            child.len() >= prefix.len()
                                && &child[..prefix.len()] == prefix.as_slice()
                        })
                    });
                }
                (path, node)
            })
            .collect();
        Self { nodes }
    }

    fn ordered_paths(&self, root_path: &[String]) -> Vec<Vec<String>> {
        let mut out = Vec::new();
        fn visit(
            path: &[String],
            nodes: &BTreeMap<Vec<String>, ModuleNode>,
            out: &mut Vec<Vec<String>>,
        ) {
            let Some(node) = nodes.get(path) else {
                return;
            };
            out.push(path.to_vec());
            let mut children = node.children.clone();
            children.sort();
            children.dedup();
            for child in children {
                let mut next = path.to_vec();
                next.push(child);
                visit(&next, nodes, out);
            }
        }
        visit(root_path, &self.nodes, &mut out);
        out
    }
}

fn child_paths(tree: &ModuleTree, path: &[String]) -> Vec<Vec<String>> {
    let Some(node) = tree.nodes.get(path) else {
        return Vec::new();
    };
    let mut children: Vec<Vec<String>> = node
        .children
        .iter()
        .map(|name| {
            let mut child = path.to_vec();
            child.push(name.clone());
            child
        })
        .filter(|child| tree.nodes.contains_key(child))
        .collect();
    children.sort();
    children.dedup();
    children
}

fn collect_items(
    items: &[Item],
    module_path: &[String],
    inline_location: Option<(usize, Vec<String>)>,
    unit_idx: usize,
    nodes: &mut BTreeMap<Vec<String>, ModuleNode>,
    pending: &mut Vec<String>,
) {
    for item in items {
        match &item.kind {
            ItemKind::Function(function) => {
                let node = nodes
                    .entry(module_path.to_vec())
                    .or_insert_with(|| ModuleNode {
                        unit_index: Some(unit_idx),
                        inline_location: inline_location.clone(),
                        tests: Vec::new(),
                        function_names: Vec::new(),
                        children: Vec::new(),
                    });
                node.function_names.push(function.name.clone());
                let is_test = item
                    .attributes
                    .iter()
                    .any(|a| a.path.segments.as_slice() == ["test"]);
                if is_test {
                    node.tests.push(TestFn {
                        name: function.name.clone(),
                        span: item.span,
                        function: function.clone(),
                    });
                }
            }
            ItemKind::Module(decl) => {
                let mut child_path = module_path.to_vec();
                child_path.push(decl.name.clone());
                let parent = nodes
                    .entry(module_path.to_vec())
                    .or_insert_with(|| ModuleNode {
                        unit_index: Some(unit_idx),
                        inline_location: inline_location.clone(),
                        tests: Vec::new(),
                        function_names: Vec::new(),
                        children: Vec::new(),
                    });
                if !parent.children.contains(&decl.name) {
                    parent.children.push(decl.name.clone());
                }
                match &decl.body {
                    Some(body) => {
                        let mut relative = inline_location
                            .as_ref()
                            .map(|(_, rel)| rel.clone())
                            .unwrap_or_default();
                        relative.push(decl.name.clone());
                        let child = nodes
                            .entry(child_path.clone())
                            .or_insert_with(|| ModuleNode {
                                unit_index: None,
                                inline_location: Some((unit_idx, relative.clone())),
                                tests: Vec::new(),
                                function_names: Vec::new(),
                                children: Vec::new(),
                            });
                        if child.inline_location.is_none() {
                            child.inline_location = Some((unit_idx, relative.clone()));
                        }
                        collect_items(
                            body,
                            &child_path,
                            Some((unit_idx, relative)),
                            unit_idx,
                            nodes,
                            pending,
                        );
                    }
                    None => {
                        // External module: node is created when/if its unit is
                        // processed; ensure one exists so child relations are
                        // still visible.
                        nodes.entry(child_path).or_insert_with(|| ModuleNode {
                            unit_index: None,
                            inline_location: None,
                            tests: Vec::new(),
                            function_names: Vec::new(),
                            children: Vec::new(),
                        });
                    }
                }
            }
            _ => {}
        }
    }
    pending.clear();
}

/// Classifies a test function's signature using resolved semantic information.
fn classify_test_in_module(
    function: &nexa_ast::Function,
    _span: Span,
    module_path: &[String],
    analysis: &AnalysisOutput,
) -> TestKind {
    if !function.params.is_empty() {
        return TestKind::Invalid(format!(
            "test function `{}` must not take parameters",
            function.name
        ));
    }
    if !function.generics.is_empty() {
        return TestKind::Invalid(format!(
            "test function `{}` must not declare generic parameters",
            function.name
        ));
    }
    let analyzed = analysis.functions.values().find(|f| {
        f.name == function.name
            && analysis.model.symbols.module(f.module).path.as_slice() == module_path
    });
    let Some(analyzed) = analyzed else {
        return TestKind::Invalid(format!(
            "test function `{}` could not be resolved for harness generation",
            function.name
        ));
    };
    let sig_ret = analysis
        .model
        .signatures
        .get(&analyzed.symbol)
        .and_then(|s| s.ret);
    let Some(ret_ty) = sig_ret else {
        // Omitted / inferred return type: treat as unit-returning.
        return TestKind::Valid(TestReturn::Unit);
    };
    let resolved = analysis.model.types.deep_resolved(ret_ty);
    match resolved {
        Ty::Unit | Ty::Never => TestKind::Valid(TestReturn::Unit),
        Ty::Enum(def, ref args) if def == DEF_RESULT => {
            let ok_unit = args
                .first()
                .is_some_and(|a| matches!(analysis.model.types.deep_resolved(*a), Ty::Unit));
            if ok_unit {
                TestKind::Valid(TestReturn::Result)
            } else {
                TestKind::Invalid(format!(
                    "test function `{}` must return `Result<(), E>` (found `{}`)",
                    function.name,
                    analysis.model.types.display(ret_ty)
                ))
            }
        }
        _ => TestKind::Invalid(format!(
            "test function `{}` must return `()` or `Result<(), E>` (found `{}`)",
            function.name,
            analysis.model.types.display(ret_ty)
        )),
    }
}

/// Removes the user's parameterless `fn main` from the root program.
pub fn remove_user_main(program: &mut Program) {
    program.items.retain(|item| {
        if let ItemKind::Function(f) = &item.kind {
            !(f.name == "main" && f.generics.is_empty() && f.params.is_empty())
        } else {
            true
        }
    });
}

/// Inserts `item` into the inline module at `relative` below `program`'s root.
fn insert_into_inline_module(program: &mut Program, relative: &[String], item: Item) -> bool {
    let Some((first, rest)) = relative.split_first() else {
        program.items.push(item);
        return true;
    };
    let mut pending = Some(item);
    for candidate in &mut program.items {
        if let ItemKind::Module(decl) = &mut candidate.kind
            && decl.name == *first
            && let Some(body) = &mut decl.body
        {
            if rest.is_empty() {
                if let Some(item) = pending.take() {
                    body.push(item);
                    return true;
                }
                return false;
            }
            let Some(item) = pending.take() else {
                return false;
            };
            let mut nested = Program {
                span: Default::default(),
                items: body.clone(),
                recovered: false,
            };
            if insert_into_inline_module(&mut nested, rest, item.clone()) {
                *body = nested.items;
                return true;
            }
            pending = Some(item);
        }
    }
    false
}

fn escape_string(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            other => out.push(other),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn qualified_names_join_module_paths() {
        let case = TestCase {
            name: "adds".into(),
            module_path: vec!["math".into(), "deep".into()],
            returns: TestReturn::Unit,
        };
        assert_eq!(case.qualified_name(), "math::deep::adds");
        let root = TestCase {
            name: "works".into(),
            module_path: vec![],
            returns: TestReturn::Result,
        };
        assert_eq!(root.qualified_name(), "works");
    }

    #[test]
    fn escape_string_handles_quotes_and_newlines() {
        assert_eq!(escape_string("a\"b\nc"), "a\\\"b\\nc");
    }

    #[test]
    fn remove_user_main_drops_only_main() {
        let mut sources = SourceMap::new();
        let source = "fn main() -> () { () }\nfn helper() -> () { () }\n";
        let file = sources.add_file("main.nx", source);
        let parsed = parse(file, source, nexa_ast::Surface::Mixed);
        let mut program = parsed.program;
        remove_user_main(&mut program);
        assert_eq!(program.items.len(), 1);
        assert!(matches!(&program.items[0].kind, ItemKind::Function(f) if f.name == "helper"));
    }

    #[test]
    fn insert_into_inline_module_reaches_nested_modules() {
        let mut sources = SourceMap::new();
        let source = "mod a {\n    mod b {\n        fn inner() -> () { () }\n    }\n}\n";
        let file = sources.add_file("main.nx", source);
        let parsed = parse(file, source, nexa_ast::Surface::Mixed);
        assert!(!parsed.diagnostics.has_errors());
        let mut program = parsed.program;
        let harness_source = "pub fn nexa_test_harness_0() -> Result<(), str> { Ok(()) }\n";
        let hf = sources.add_file("<h>", harness_source);
        let hp = parse(hf, harness_source, nexa_ast::Surface::Mixed);
        assert!(!hp.diagnostics.has_errors());
        let item = hp.program.items[0].clone();
        assert!(insert_into_inline_module(
            &mut program,
            &["a".to_string(), "b".to_string()],
            item
        ));
    }
}
