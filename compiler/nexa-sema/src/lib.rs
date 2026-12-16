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

use nexa_ast::{ItemKind, Surface};
use nexa_diag::{Diagnostic, Diagnostics, Stage};
use nexa_source::{SourceMap, Span};

use crate::builtins::Builtins;
use crate::model::{Bound, SemanticModel, SourceUnit};
use crate::resolve::{
    AliasEntry, ConstEntry, ExternFnEntry, FnEntry, PendingImpl, PendingTrait, PendingType,
};
use crate::symbols::{ModuleId, SymbolId};
use crate::types::{BUILTIN_DEF_COUNT, DefId};

pub mod builtins;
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
    let mut diagnostics = Diagnostics::new();
    let mut units = units;
    load_external_modules(&mut units, sources, surface, &mut diagnostics);
    if units.is_empty() {
        return (SemanticModel::default(), diagnostics);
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

    let Analyzer {
        model, diagnostics, ..
    } = analyzer;
    (model, diagnostics)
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
            if parsed.program.recovered {
                // Parse errors in loaded modules still block emission, but
                // analysis continues so unrelated items keep their results.
            }
            units.push(SourceUnit {
                file: loaded,
                module_path: path,
                program: parsed.program,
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
