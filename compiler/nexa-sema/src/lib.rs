//! Semantic analysis for Nexa: symbol infrastructure, type representation,
//! type checking and inference, semantic validation, and MVP ownership
//! checking.
//!
//! The entry point is [`analyze`], which consumes parsed source units,
//! loads external `mod` files as needed, runs the deterministic pass pipeline
//! described in [`resolve`] (module docs), checks every function body, and
//! returns a [`SemanticModel`] plus stable [`nexa_diag::Diagnostics`].
//!
//! Pass order:
//!
//! 1. External module loading (`mod x;` → `x.nx` / `x/mod.nx`).
//! 2. Item collection, import resolution, dependency ordering, signatures.
//! 3. Body type checking ([`check`]) with integrated MVP ownership checks
//!    ([`ownership`]).

// Style lints the checker intentionally keeps: nested conditionals read
// better un-collapsed in the pass code, several resolution helpers thread
// parameters through legitimate recursion, and pass entry points take many
// context arguments.
#![allow(clippy::collapsible_if)]
#![allow(clippy::only_used_in_recursion)]
#![allow(clippy::too_many_arguments)]

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use nexa_ast::{ItemKind, Surface};
use nexa_diag::{Diagnostic, Diagnostics, Stage};
use nexa_source::{FileId, SourceMap, Span};

use crate::builtins::Builtins;
use crate::model::{Bound, SemanticModel, SourceUnit};
use crate::resolve::{
    AliasEntry, ConstEntry, ExternFnEntry, FnEntry, PendingImpl, PendingTrait, PendingType,
};
use crate::symbols::{ModuleId, SymbolId};
use crate::types::{BUILTIN_DEF_COUNT, DefId};

pub mod builtins;
pub mod cfg;
mod check;
mod diag_codes;
pub mod model;
mod ownership;
pub mod resolve;
pub mod symbols;
pub mod types;

/// The semantic analyzer for one package run.
///
/// Owns the evolving [`SemanticModel`], the builtin registry, collected
/// source units, and pending work lists consumed by the resolve passes.
#[derive(Debug)]
pub struct Analyzer<'a> {
    /// Source store (for spans and module file paths).
    #[allow(dead_code)] // retained for future span-aware queries
    pub(crate) sources: &'a SourceMap,
    /// The semantic model under construction.
    pub(crate) model: SemanticModel,
    /// Builtin prelude/std registry.
    pub(crate) builtins: Builtins,
    /// Semantic diagnostics in emission order.
    pub(crate) diagnostics: Diagnostics,
    /// Parsed source units (root plus loaded external modules).
    pub(crate) units: Vec<SourceUnit>,
    /// Module id for each unit (parallel to `units`).
    pub(crate) unit_modules: Vec<ModuleId>,
    /// Collected functions awaiting body checks.
    pub(crate) fns: BTreeMap<SymbolId, FnEntry>,
    /// Type item symbols to nominal definitions.
    pub(crate) type_symbol_defs: BTreeMap<SymbolId, DefId>,
    /// Nominal definitions to their declaring symbols.
    pub(crate) def_symbols: BTreeMap<DefId, SymbolId>,
    /// Trait declaration symbols to trait definitions.
    pub(crate) trait_symbols: BTreeMap<SymbolId, DefId>,
    /// Type alias bookkeeping by symbol.
    pub(crate) aliases: BTreeMap<SymbolId, AliasEntry>,
    /// Top-level constants by symbol.
    pub(crate) consts: BTreeMap<SymbolId, ConstEntry>,
    /// Extern functions by symbol.
    pub(crate) extern_fns: BTreeMap<SymbolId, ExternFnEntry>,
    /// Impl blocks awaiting signature resolution.
    pub(crate) pending_impls: Vec<PendingImpl>,
    /// Nominal types awaiting field/variant resolution.
    pub(crate) pending_types: Vec<PendingType>,
    /// Traits awaiting method resolution.
    pub(crate) pending_traits: Vec<PendingTrait>,
    /// Where-clause bounds collected for later constraint validation.
    pub(crate) pending_where_bounds: Vec<Bound>,
    /// Duplicate bindings discovered during declaration.
    pub(crate) duplicate_bindings: Vec<(Span, String)>,
    /// Next user nominal definition id.
    pub(crate) next_def_id: u32,
    /// Next impl id.
    pub(crate) next_impl_id: u32,
    /// Next generic-parameter context label.
    pub(crate) next_param_context: u32,
}

/// A collected function (free, inherent, or trait-impl) preserved for lowering.
#[derive(Clone, Debug)]
pub struct AnalyzedFn {
    /// Symbol id in [`SemanticModel::symbols`].
    pub symbol: SymbolId,
    /// Declaring module id.
    pub module: ModuleId,
    /// Source file id containing the declaration.
    pub file: FileId,
    /// Visibility (`pub` or private).
    pub visibility: nexa_ast::Visibility,
    /// Source span.
    pub span: Span,
    /// Declared function name (unmangled).
    pub name: String,
    /// Generic parameters (including enclosing impl generics for methods).
    pub generics: Vec<types::ParamId>,
    /// Parameter AST patterns/modes.
    pub params: Vec<nexa_ast::Param>,
    /// Function body (`None` for bodiless trait method declarations).
    pub body: Option<nexa_ast::FunctionBody>,
    /// Whether declared `async fn`.
    pub is_async: bool,
    /// Enclosing `impl` index, if an associated item.
    pub impl_id: Option<u32>,
    /// Enclosing `trait` def id, if a trait declaration/impl method.
    pub trait_id: Option<DefId>,
}

/// A top-level constant preserved for lowering.
#[derive(Clone, Debug)]
pub struct AnalyzedConst {
    /// Symbol id.
    pub symbol: SymbolId,
    /// Declaring module id.
    pub module: ModuleId,
    /// Source span.
    pub span: Span,
    /// Constant name.
    pub name: String,
    /// Resolved constant type.
    pub ty: Option<types::TyId>,
    /// Folded value (when const evaluation succeeded).
    pub value: Option<model::ConstValue>,
}

/// A foreign `extern` function declaration preserved for lowering.
#[derive(Clone, Debug)]
pub struct AnalyzedExternFn {
    /// Symbol id.
    pub symbol: SymbolId,
    /// Declaring module id.
    pub module: ModuleId,
    /// Source span.
    pub span: Span,
    /// Foreign link name (unmangled).
    pub name: String,
    /// ABI string (e.g. `"C"`).
    pub abi: String,
}

/// Complete output of semantic analysis including loaded source units and
/// collected item tables required by HIR lowering.
#[derive(Clone, Debug, Default)]
pub struct AnalysisOutput {
    /// Typed semantic model.
    pub model: SemanticModel,
    /// Semantic and external-module parse diagnostics.
    pub diagnostics: Diagnostics,
    /// All parsed source units (roots plus loaded external `mod` files).
    pub units: Vec<SourceUnit>,
    /// Module id corresponding to each unit in `units`.
    pub unit_modules: Vec<ModuleId>,
    /// Collected functions keyed by `SymbolId`.
    pub functions: BTreeMap<SymbolId, AnalyzedFn>,
    /// Top-level constants keyed by `SymbolId`.
    pub consts: BTreeMap<SymbolId, AnalyzedConst>,
    /// Foreign `extern` functions keyed by `SymbolId`.
    pub extern_fns: BTreeMap<SymbolId, AnalyzedExternFn>,
    /// Canonical builtin function paths (`"std::console::print"`) by symbol.
    pub builtin_fn_paths: BTreeMap<SymbolId, &'static str>,
}

/// Configuration controlling conditional compilation and test handling.
#[derive(Clone, Debug, Default)]
pub struct AnalysisConfig {
    /// Compile-time `#[cfg(...)]` environment for the root package
    /// (target + enabled manifest features).
    pub cfg: cfg::CfgEnv,
    /// Strip `#[test]` functions from the root package (non-test builds).
    pub strip_tests: bool,
    /// Per-package overrides keyed by the package's root directory (longest
    /// matching prefix wins for files beneath it). Files not under any listed
    /// package root use the root defaults above.
    pub packages: BTreeMap<PathBuf, PackageAnalysisConfig>,
}

/// Per-package conditional-compilation and test settings.
#[derive(Clone, Debug, Default)]
pub struct PackageAnalysisConfig {
    /// Compile-time cfg environment for this package.
    pub cfg: cfg::CfgEnv,
    /// Strip `#[test]` functions from this package's units.
    pub strip_tests: bool,
}

impl AnalysisConfig {
    /// Configuration for the host target with no features and tests retained.
    #[must_use]
    pub fn host() -> Self {
        Self::default()
    }

    /// Selects the cfg environment and test-stripping flag for a source file
    /// by matching its path against the configured package roots. The longest
    /// matching root wins; unmatched files use the root defaults.
    fn for_source_path<'a>(&'a self, path: &Path) -> (&'a cfg::CfgEnv, bool) {
        let mut best: Option<(&Path, &PackageAnalysisConfig)> = None;
        for (root, over) in &self.packages {
            if path.starts_with(root)
                && best
                    .is_none_or(|(current, _)| root.as_os_str().len() > current.as_os_str().len())
            {
                best = Some((root.as_path(), over));
            }
        }
        match best {
            Some((_, over)) => (&over.cfg, over.strip_tests),
            None => (&self.cfg, self.strip_tests),
        }
    }
}

/// Runs semantic analysis over the given parsed units.
///
/// External `mod` declarations are loaded from disk relative to their
/// declaring file (`x.nx` or `x/mod.nx`); parse diagnostics for loaded files
/// are included in the output. The result is deterministic for a fixed input.
pub fn analyze(
    units: Vec<SourceUnit>,
    sources: &mut SourceMap,
    surface: Surface,
) -> (SemanticModel, Diagnostics) {
    let out = analyze_full(units, sources, surface);
    (out.model, out.diagnostics)
}

/// Runs semantic analysis and retains loaded units and item tables for IR lowering.
pub fn analyze_full(
    units: Vec<SourceUnit>,
    sources: &mut SourceMap,
    surface: Surface,
) -> AnalysisOutput {
    analyze_full_with_config(units, sources, surface, &AnalysisConfig::default())
}

/// Runs semantic analysis with an explicit [`AnalysisConfig`].
///
/// Conditional-compilation predicates are evaluated before name resolution;
/// items disabled by `#[cfg]` are removed and report `E0701` when malformed.
/// When `config.strip_tests` is set, `#[test]` functions are removed.
pub fn analyze_full_with_config(
    units: Vec<SourceUnit>,
    sources: &mut SourceMap,
    surface: Surface,
    config: &AnalysisConfig,
) -> AnalysisOutput {
    let mut diagnostics = Diagnostics::new();
    let mut units = units;
    for unit in &mut units {
        let path = sources
            .get(unit.file)
            .map(|f| f.path().to_path_buf())
            .unwrap_or_default();
        let (env, strip_tests) = config.for_source_path(&path);
        cfg::filter_program(&mut unit.program, env, strip_tests, &mut diagnostics);
    }
    load_external_modules(&mut units, sources, surface, config, &mut diagnostics);
    if units.is_empty() {
        return AnalysisOutput {
            diagnostics,
            ..AnalysisOutput::default()
        };
    }

    let mut model = SemanticModel::default();
    let builtins = Builtins::new(&mut model.types, &mut model.symbols);
    // Builtin nominal/trait definitions live in the shared model so that
    // exhaustiveness, field lookup, and trait checks see them.
    model.defs.extend(builtins.defs.clone());
    model.traits.extend(builtins.traits.clone());
    // Builtin function signatures (`print`, `split_at_mut`, ...) are called
    // through `model.signatures` like user functions.
    model.signatures.extend(builtins.fn_sigs.clone());
    // Builtin UI elements (§4.7): surface them in the component side table
    // with property types already normalized through `apply_mode`.
    {
        let ui_module = builtins
            .modules
            .get(&vec!["ui".to_string()])
            .copied()
            .unwrap_or(ModuleId(u32::MAX));
        for builtin in &builtins.components {
            let props: Vec<crate::model::ComponentPropInfo> = builtin
                .props
                .iter()
                .map(|(name, mode, ty)| crate::model::ComponentPropInfo {
                    name: name.clone(),
                    mode: *mode,
                    ty: *ty,
                    span: Span::default(),
                })
                .collect();
            let children_index = props.iter().position(|p| p.name == "children");
            model.components.insert(
                builtin.symbol,
                crate::model::ComponentInfo {
                    symbol: builtin.symbol,
                    module: ui_module,
                    name: builtin.name.clone(),
                    visibility: nexa_ast::Visibility::Private,
                    generics: builtin.generics.clone(),
                    bounds: builtin.bounds.clone(),
                    props,
                    children_index,
                    slots: Vec::new(),
                    hooks: Vec::new(),
                    builtin: true,
                    decl: None,
                },
            );
        }
    }
    let mut analyzer = Analyzer {
        sources: &*sources,
        model,
        builtins,
        diagnostics,
        units,
        unit_modules: Vec::new(),
        fns: BTreeMap::new(),
        type_symbol_defs: BTreeMap::new(),
        def_symbols: BTreeMap::new(),
        trait_symbols: BTreeMap::new(),
        aliases: BTreeMap::new(),
        consts: BTreeMap::new(),
        extern_fns: BTreeMap::new(),
        pending_impls: Vec::new(),
        pending_types: Vec::new(),
        pending_traits: Vec::new(),
        pending_where_bounds: Vec::new(),
        duplicate_bindings: Vec::new(),
        next_def_id: BUILTIN_DEF_COUNT,
        next_impl_id: 0,
        next_param_context: 1_000_000,
    };

    // Declaration and signature passes (deterministic order).
    analyzer.collect_items();
    analyzer.collect_imports();
    analyzer.order_modules();
    analyzer.resolve_signatures();
    analyzer.finish_resolution();

    // Body checking (includes MVP ownership checks).
    check::check_bodies(&mut analyzer);

    // UI component checking (9A.1.3): elements, state, hooks, handlers.
    check::ui::check_components(&mut analyzer);

    let Analyzer {
        model,
        diagnostics,
        units,
        unit_modules,
        fns,
        consts,
        extern_fns,
        builtins,
        ..
    } = analyzer;

    let functions = fns
        .into_iter()
        .map(|(symbol, entry)| {
            let file = units
                .get(entry.unit)
                .map(|u| u.file)
                .unwrap_or_else(|| model.symbols.module(entry.module).file);
            let name = model.symbols.symbol(symbol).name.clone();
            (
                symbol,
                AnalyzedFn {
                    symbol,
                    module: entry.module,
                    file,
                    visibility: entry.visibility,
                    span: entry.span,
                    name,
                    generics: entry.generics,
                    params: entry.params,
                    body: entry.body,
                    is_async: entry.is_async,
                    impl_id: entry.impl_id,
                    trait_id: entry.trait_id,
                },
            )
        })
        .collect();

    let analyzed_consts = consts
        .into_iter()
        .map(|(symbol, entry)| {
            let file = model.symbols.module(entry.module).file;
            let value = entry
                .value_ast
                .as_ref()
                .and_then(|v| model.const_values.get(&(file, v.span.start.0)).cloned());
            let name = model.symbols.symbol(symbol).name.clone();
            (
                symbol,
                AnalyzedConst {
                    symbol,
                    module: entry.module,
                    span: entry.span,
                    name,
                    ty: entry.resolved_ty,
                    value,
                },
            )
        })
        .collect();

    let analyzed_externs = extern_fns
        .into_iter()
        .map(|(symbol, entry)| {
            (
                symbol,
                AnalyzedExternFn {
                    symbol,
                    module: entry.module,
                    span: entry.block_span,
                    name: entry.function.name,
                    abi: entry.abi,
                },
            )
        })
        .collect();

    AnalysisOutput {
        model,
        diagnostics,
        units,
        unit_modules,
        functions,
        consts: analyzed_consts,
        extern_fns: analyzed_externs,
        builtin_fn_paths: builtins.fn_paths,
    }
}

/// Loads external `mod` files recursively.
///
/// For `mod name;` (no inline body) declared in file `F`, looks for
/// `<dir>/name.nx` and `<dir>/name/mod.nx` beside `F`. When both layouts
/// exist, emits `E0103` (ambiguous module source). When neither exists, the
/// declaration is left for `resolve::collect_items`, which emits `E0105`.
fn load_external_modules(
    units: &mut Vec<SourceUnit>,
    sources: &mut SourceMap,
    surface: Surface,
    config: &AnalysisConfig,
    diagnostics: &mut Diagnostics,
) {
    let mut index = 0usize;
    let mut seen: BTreeSet<Vec<String>> = units.iter().map(|u| u.module_path.clone()).collect();
    while index < units.len() {
        let (file, module_path, items) = {
            let unit = &units[index];
            (
                unit.file,
                unit.module_path.clone(),
                unit.program.items.clone(),
            )
        };
        index += 1;
        for item in &items {
            let ItemKind::Module(module_decl) = &item.kind else {
                continue;
            };
            if module_decl.body.is_some() {
                continue;
            }
            let mut path = module_path.clone();
            path.push(module_decl.name.clone());
            if !seen.insert(path.clone()) {
                continue;
            }
            let Some(parent_dir) = sources
                .get(file)
                .and_then(|f| f.path().parent().map(std::path::Path::to_path_buf))
            else {
                continue;
            };
            let single = parent_dir.join(format!("{}.nx", module_decl.name));
            let nested = parent_dir.join(&module_decl.name).join("mod.nx");
            let single_exists = single.is_file();
            let nested_exists = nested.is_file();
            if single_exists && nested_exists {
                diagnostics.push(Diagnostic::error(
                    crate::diag_codes::E0103,
                    Stage::Resolve,
                    item.span,
                    format!(
                        "module `{}` has two source layouts: `{}` and `{}`",
                        module_decl.name,
                        single.display(),
                        nested.display()
                    ),
                ));
                continue;
            }
            let target = if single_exists {
                single
            } else if nested_exists {
                nested
            } else {
                // No file found: `collect_items` reports E0105.
                continue;
            };
            let Ok(text) = std::fs::read_to_string(&target) else {
                continue;
            };
            let display = target.display().to_string();
            let loaded = sources.add_file(display, text.clone());
            let parsed = nexa_parser::parse(loaded, &text, surface);
            diagnostics.extend(parsed.diagnostics);
            let mut program = parsed.program;
            let (env, strip_tests) = config.for_source_path(&target);
            cfg::filter_program(&mut program, env, strip_tests, diagnostics);
            units.push(SourceUnit {
                file: loaded,
                module_path: path,
                program,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nexa_source::{FileId, SourceMap};

    fn analyze_str(source: &str) -> (SemanticModel, Diagnostics) {
        let mut sources = SourceMap::new();
        let file = sources.add_file("main.nx", source);
        let parsed = nexa_parser::parse(file, source, Surface::Mixed);
        assert!(
            parsed.diagnostics.is_empty(),
            "fixture must parse cleanly: {:?}",
            parsed.diagnostics
        );
        analyze(
            vec![SourceUnit {
                file,
                module_path: Vec::new(),
                program: parsed.program,
            }],
            &mut sources,
            Surface::Mixed,
        )
    }

    #[test]
    fn empty_input_returns_empty_model() {
        let mut sources = SourceMap::new();
        let (model, diagnostics) = analyze(Vec::new(), &mut sources, Surface::Mixed);
        assert!(diagnostics.is_empty());
        assert!(model.functions.is_empty());
        let _ = FileId(0);
    }

    #[test]
    fn simple_function_checks_cleanly() {
        let (model, diagnostics) = analyze_str("fn add(a: I32, b: I32) -> I32 { a + b }");
        assert!(!diagnostics.has_errors(), "{:?}", diagnostics);
        assert_eq!(model.functions.len(), 1);
    }

    #[test]
    fn unresolved_name_reports_e0101() {
        let (_model, diagnostics) = analyze_str("fn main() -> I32 { mystery }");
        assert!(diagnostics.has_errors());
        assert!(diagnostics.iter().any(|d| d.code == "E0101"));
    }

    #[test]
    fn type_mismatch_reports_e0201() {
        let (_model, diagnostics) = analyze_str("fn main() -> I32 { \"text\" }");
        assert!(diagnostics.iter().any(|d| d.code == "E0201"));
    }
}
