//! Declaration collection, import resolution, visibility, dependency
//! ordering, and path resolution.
//!
//! Pass order (deterministic):
//!
//! 1. `collect_items` — modules, item symbols, generic parameters, attributes.
//! 2. `collect_imports` — `use` declarations and `mod` dependency edges.
//! 3. `order_modules` — topological module order with deterministic ties.
//! 4. `resolve_signatures` — types, bounds, impls, traits, visibility (E0115),
//!    FFI (E0502), constants.

use std::collections::{BTreeMap, BTreeSet};

use nexa_ast::{
    Attribute, Expr, ExprKind, Item, ItemKind, Literal, ModuleDecl, ParamMode, Pattern,
    PatternKind, Path, Type, TypeKind, UseDecl, Visibility,
};
use nexa_source::Span;

use crate::builtins::BuiltinTypeRef;
use crate::diag_codes as codes;
use crate::model::{
    Bound, ComponentInfo, ComponentPropInfo, ConstValue, DefInfo, FieldInfo, FnSig, ImplInfo,
    NominalKind, ParamDecl, TraitInfo, VariantInfo,
};
use crate::symbols::{
    ImportTarget, ModuleId, ScopeKind, Symbol, SymbolId, SymbolKind, SymbolTable,
};
use crate::types::{DefId, ParamId, RefModeKind, Ty, TyId, apply_mode};

/// A collected function (free, associated, or trait method) awaiting checks.
#[derive(Clone, Debug)]
pub struct FnEntry {
    /// Declared symbol.
    pub symbol: SymbolId,
    /// Defining module.
    pub module: ModuleId,
    /// Visibility.
    pub visibility: Visibility,
    /// Name span.
    pub span: Span,
    /// Generic parameters.
    pub generics: Vec<ParamId>,
    /// Function-level scope holding parameter bindings.
    pub scope: crate::symbols::ScopeId,
    /// AST parameters.
    pub params: Vec<nexa_ast::Param>,
    /// Result type AST (`None` for Compact inference).
    pub return_ast: Option<Type>,
    /// Body (`None` for trait signatures).
    pub body: Option<nexa_ast::FunctionBody>,
    /// Whether the function is async.
    pub is_async: bool,
    /// Resolved signature (params filled during signature resolution).
    pub sig: FnSig,
    /// Resolved return type (filled when known).
    pub ret: Option<TyId>,
    /// Whether the body has been checked.
    pub checked: bool,
    /// Whether a check is in progress (cycle detection).
    pub in_progress: bool,
    /// Unit index the function was declared in.
    pub unit: usize,
    /// Whether the function is an associated item of an impl/trait.
    pub associated: bool,
    /// Owning impl id for associated functions.
    pub impl_id: Option<u32>,
    /// Owning trait def for trait methods.
    pub trait_id: Option<DefId>,
}

/// Attribute names recognized by the compiler (LANGUAGE_SPEC §4.2).
const KNOWN_ATTRIBUTES: [&str; 9] = [
    "derive", "repr", "cfg", "test", "must_use", "unstable", "pin", "serde", "link",
];

/// `#[cfg(...)]` keys accepted from the manifest/target environment.
const KNOWN_CFG_KEYS: [&str; 3] = ["target_os", "target_arch", "feature"];

/// Resolved alias bookkeeping.
#[derive(Clone, Debug)]
pub(crate) struct AliasEntry {
    pub generics: Vec<ParamId>,
    pub target_ast: Type,
    pub resolved: Option<TyId>,
    pub resolving: bool,
    pub module: ModuleId,
    pub unit: usize,
}

/// Resolved constant bookkeeping.
#[derive(Clone, Debug)]
pub(crate) struct ConstEntry {
    pub ty_ast: Option<Type>,
    pub value_ast: Option<Expr>,
    pub module: ModuleId,
    pub unit: usize,
    pub span: Span,
    pub resolved_ty: Option<TyId>,
    pub resolving: bool,
}

/// Extern function bookkeeping.
#[derive(Clone, Debug)]
pub(crate) struct ExternFnEntry {
    pub function: nexa_ast::ExternFunction,
    pub module: ModuleId,
    pub unit: usize,
    pub abi: String,
    pub block_span: Span,
}

/// Pending impl collected before signature resolution.
#[derive(Clone, Debug)]
pub(crate) struct PendingImpl {
    pub generics: Vec<ParamId>,
    pub self_ast: Type,
    pub trait_ast: Option<Type>,
    pub items: Vec<nexa_ast::ImplItem>,
    pub attributes: Vec<Attribute>,
    pub module: ModuleId,
    pub unit: usize,
    pub span: Span,
}

/// Generic scope: maps parameter names to identities for one context.
#[derive(Clone, Debug, Default)]
pub(crate) struct GenericScope {
    pub map: BTreeMap<String, ParamId>,
    pub bounds: BTreeMap<ParamId, Vec<DefId>>,
    pub self_ty: Option<TyId>,
}

impl GenericScope {
    pub(crate) fn with_generics(
        interner: &crate::types::TypeInterner,
        generics: &[ParamId],
    ) -> Self {
        let mut scope = Self::default();
        for &param in generics {
            if let Some((name, _)) = interner.param_info(param) {
                scope.map.insert(name.to_string(), param);
            }
        }
        scope
    }
}

impl crate::Analyzer<'_> {
    // -----------------------------------------------------------------------
    // Pass 1: items
    // -----------------------------------------------------------------------

    /// Creates modules for every unit and declares all top-level items.
    ///
    /// Modules are created in deterministic path order (parents before
    /// children), but `unit_modules` is indexed by **unit declaration order**
    /// so that every pass can pair `units[i]` with `unit_modules[i]`
    /// regardless of how the unit list was assembled.
    pub(crate) fn collect_items(&mut self) {
        let mut unit_order: Vec<usize> = (0..self.units.len()).collect();
        unit_order.sort_by_key(|i| {
            (
                self.units[*i].module_path.len(),
                self.units[*i].module_path.clone(),
            )
        });

        let mut path_to_module: BTreeMap<Vec<String>, ModuleId> = BTreeMap::new();
        let mut unit_to_module: Vec<Option<ModuleId>> = vec![None; self.units.len()];
        for &i in &unit_order {
            let unit = &self.units[i];
            let parent = if unit.module_path.is_empty() {
                None
            } else {
                let mut parent_path = unit.module_path.clone();
                parent_path.pop();
                path_to_module.get(&parent_path).copied()
            };
            let visibility = self
                .mod_declaration_visibility(parent, &unit.module_path)
                .unwrap_or(Visibility::Public);
            let module = self.model.symbols.add_module(
                unit.module_path.clone(),
                unit.file,
                parent,
                false,
                visibility,
                unit.program.span,
            );
            if let Some(parent) = parent {
                if let Some(name) = unit.module_path.last() {
                    self.model.symbols.add_child(parent, name, module);
                    // The parent imports the child: check the child first.
                    self.model.symbols.add_dep(parent, module);
                }
            }
            path_to_module.insert(unit.module_path.clone(), module);
            unit_to_module[i] = Some(module);
        }
        self.unit_modules = unit_to_module
            .into_iter()
            .map(|slot| slot.expect("every unit receives a module"))
            .collect();

        let all_items: Vec<Vec<Item>> = self
            .units
            .iter()
            .map(|unit| unit.program.items.clone())
            .collect();
        for (index, items) in all_items.into_iter().enumerate() {
            let module = self.unit_modules[index];
            self.collect_module_items(module, &items, index);
        }
    }

    fn mod_declaration_visibility(
        &self,
        parent: Option<ModuleId>,
        child_path: &[String],
    ) -> Option<Visibility> {
        let parent = parent?;
        let name = child_path.last()?;
        let parent_module = self.model.symbols.module(parent);
        let unit_index = self
            .units
            .iter()
            .position(|unit| unit.file == parent_module.file)?;
        let unit = &self.units[unit_index];
        find_mod_visibility(&unit.program.items, name)
    }

    fn collect_module_items(&mut self, module: ModuleId, items: &[Item], unit: usize) {
        for item in items {
            if item.is_error() {
                continue;
            }
            self.check_attributes(&item.attributes, &item.kind);
            match &item.kind {
                ItemKind::Function(function) => {
                    let generics = self.new_generic_params(&function.generics);
                    let scope = self.model.symbols.new_scope(None, ScopeKind::Function);
                    declare_params(
                        &mut self.model.symbols,
                        scope,
                        &function.params,
                        item.span,
                        &mut self.duplicate_bindings,
                    );
                    let symbol = self.declare_item_symbol(
                        module,
                        &function.name,
                        SymbolKind::Function,
                        item.visibility,
                        item.span,
                        Some(item.id),
                    );
                    let entry = FnEntry {
                        symbol,
                        module,
                        visibility: item.visibility,
                        span: item.span,
                        generics,
                        scope,
                        params: function.params.clone(),
                        return_ast: function.return_type.clone(),
                        body: function.body.clone(),
                        is_async: function.is_async,
                        sig: FnSig {
                            generics: Vec::new(),
                            bounds: Vec::new(),
                            params: Vec::new(),
                            ret: None,
                            is_async: function.is_async,
                        },
                        ret: None,
                        checked: false,
                        in_progress: false,
                        unit,
                        associated: false,
                        impl_id: None,
                        trait_id: None,
                    };
                    self.fns.insert(symbol, entry);
                }
                ItemKind::Struct(struct_decl) => {
                    let generics = self.new_generic_params(&struct_decl.generics);
                    let def = self.new_def(
                        &struct_decl.name,
                        NominalKind::Struct,
                        module,
                        generics,
                        item.visibility,
                        item.span,
                        &item.attributes,
                    );
                    self.declare_type_item(
                        module,
                        &struct_decl.name,
                        def,
                        item.visibility,
                        item.span,
                        item.id,
                        SymbolKind::Struct,
                    );
                    self.pending_types.push(PendingType {
                        def,
                        kind: PendingTypeKind::Struct(struct_decl.clone()),
                        module,
                        unit,
                    });
                }
                ItemKind::Enum(enum_decl) => {
                    let generics = self.new_generic_params(&enum_decl.generics);
                    let def = self.new_def(
                        &enum_decl.name,
                        NominalKind::Enum,
                        module,
                        generics,
                        item.visibility,
                        item.span,
                        &item.attributes,
                    );
                    self.declare_type_item(
                        module,
                        &enum_decl.name,
                        def,
                        item.visibility,
                        item.span,
                        item.id,
                        SymbolKind::Enum,
                    );
                    self.pending_types.push(PendingType {
                        def,
                        kind: PendingTypeKind::Enum(enum_decl.clone()),
                        module,
                        unit,
                    });
                }
                ItemKind::Trait(trait_decl) => {
                    let context = self.next_param_context;
                    self.next_param_context += 1;
                    let self_param = self.model.types.new_param("Self", context);
                    let mut generics = vec![self_param];
                    generics.extend(
                        trait_decl
                            .generics
                            .iter()
                            .map(|p| self.model.types.new_param(&p.name, context)),
                    );
                    let def = self.next_user_def();
                    let symbol = self.declare_item_symbol(
                        module,
                        &trait_decl.name,
                        SymbolKind::Trait,
                        item.visibility,
                        item.span,
                        Some(item.id),
                    );
                    self.model.traits.insert(
                        def,
                        TraitInfo {
                            def,
                            name: trait_decl.name.clone(),
                            module,
                            generics: generics.clone(),
                            bounds: Vec::new(),
                            methods: Vec::new(),
                            assoc_consts: Vec::new(),
                            span: item.span,
                            visibility: item.visibility,
                        },
                    );
                    self.trait_symbols.insert(symbol, def);
                    self.pending_traits.push(PendingTrait {
                        def,
                        decl: trait_decl.clone(),
                        generics,
                        module,
                        unit,
                        span: item.span,
                    });
                }
                ItemKind::TypeAlias(alias) => {
                    let generics = self.new_generic_params(&alias.generics);
                    let symbol = self.declare_item_symbol(
                        module,
                        &alias.name,
                        SymbolKind::TypeAlias,
                        item.visibility,
                        item.span,
                        Some(item.id),
                    );
                    self.aliases.insert(
                        symbol,
                        AliasEntry {
                            generics,
                            target_ast: alias.target.clone(),
                            resolved: None,
                            resolving: false,
                            module,
                            unit,
                        },
                    );
                }
                ItemKind::Const(const_decl) => {
                    let symbol = self.declare_item_symbol(
                        module,
                        &const_decl.name,
                        SymbolKind::Const,
                        item.visibility,
                        item.span,
                        Some(item.id),
                    );
                    self.consts.insert(
                        symbol,
                        ConstEntry {
                            ty_ast: const_decl.ty.clone(),
                            value_ast: const_decl.value.clone(),
                            module,
                            unit,
                            span: item.span,
                            resolved_ty: None,
                            resolving: false,
                        },
                    );
                }
                ItemKind::Module(module_decl) => {
                    self.collect_nested_module(module, module_decl, item, unit);
                }
                ItemKind::Use(_) => {}
                ItemKind::Extern(extern_block) => {
                    for function in &extern_block.functions {
                        let symbol = self.declare_item_symbol(
                            module,
                            &function.name,
                            SymbolKind::ExternFunction,
                            function.visibility,
                            item.span,
                            Some(item.id),
                        );
                        self.extern_fns.insert(
                            symbol,
                            ExternFnEntry {
                                function: function.clone(),
                                module,
                                unit,
                                abi: extern_block.abi.clone(),
                                block_span: item.span,
                            },
                        );
                    }
                }
                ItemKind::Impl(impl_decl) => {
                    let context = self.next_param_context;
                    self.next_param_context += 1;
                    let generics: Vec<ParamId> = impl_decl
                        .generics
                        .iter()
                        .map(|p| self.model.types.new_param(&p.name, context))
                        .collect();
                    self.pending_impls.push(PendingImpl {
                        generics,
                        self_ast: impl_decl.self_type.clone(),
                        trait_ast: impl_decl.trait_type.clone(),
                        items: impl_decl.items.clone(),
                        attributes: item.attributes.clone(),
                        module,
                        unit,
                        span: item.span,
                    });
                }
                ItemKind::Component(component) => {
                    // 9A.1.3 Step 1: register the component as a function
                    // symbol (§9.1) plus its `ComponentInfo` side table.
                    let generics = self.new_generic_params(&component.generics);
                    let scope = self.model.symbols.new_scope(None, ScopeKind::Function);
                    // Properties become ordinary Core parameters so the
                    // existing signature machinery applies `apply_mode`
                    // normalization identically on both surfaces.
                    let params: Vec<nexa_ast::Param> = component
                        .properties
                        .iter()
                        .map(|prop| nexa_ast::Param {
                            span: prop.span,
                            mode: match prop.mode {
                                nexa_ast::PropMode::Borrow => ParamMode::Borrow,
                                nexa_ast::PropMode::Take => ParamMode::Take,
                            },
                            pattern: Pattern {
                                span: prop.span,
                                kind: PatternKind::Binding {
                                    name: prop.name.clone(),
                                    mutable: false,
                                },
                            },
                            ty: prop.ty.clone(),
                            receiver: false,
                        })
                        .collect();
                    declare_params(
                        &mut self.model.symbols,
                        scope,
                        &params,
                        item.span,
                        &mut self.duplicate_bindings,
                    );
                    let symbol = self.declare_item_symbol(
                        module,
                        &component.name,
                        SymbolKind::Function,
                        item.visibility,
                        item.span,
                        Some(item.id),
                    );
                    let entry = FnEntry {
                        symbol,
                        module,
                        visibility: item.visibility,
                        span: item.span,
                        generics,
                        scope,
                        params,
                        return_ast: Some(nexa_ast::Type {
                            span: item.span,
                            kind: TypeKind::Path(nexa_ast::Path {
                                span: item.span,
                                absolute: false,
                                segments: vec!["ui".to_string(), "Node".to_string()],
                                generic_args: Vec::new(),
                                turbofish: false,
                            }),
                        }),
                        body: None,
                        is_async: false,
                        sig: FnSig {
                            generics: Vec::new(),
                            bounds: Vec::new(),
                            params: Vec::new(),
                            ret: None,
                            is_async: false,
                        },
                        ret: None,
                        checked: false,
                        in_progress: false,
                        unit,
                        associated: false,
                        impl_id: None,
                        trait_id: None,
                    };
                    let generics = entry.generics.clone();
                    self.fns.insert(symbol, entry);
                    let children_index = component
                        .properties
                        .iter()
                        .position(|p| p.name == "children");
                    let hooks = match &component.body {
                        nexa_ast::ComponentBody::Full(full) => full
                            .members
                            .iter()
                            .filter_map(|member| match member {
                                nexa_ast::ComponentMember::Hook(hook) => Some(hook.kind),
                                _ => None,
                            })
                            .collect(),
                        nexa_ast::ComponentBody::Short(_) => Vec::new(),
                    };
                    self.model.components.insert(
                        symbol,
                        ComponentInfo {
                            symbol,
                            module,
                            name: component.name.clone(),
                            visibility: item.visibility,
                            generics,
                            bounds: Vec::new(),
                            // Filled by `resolve_component_signature` after the
                            // AST types resolve (with `apply_mode`).
                            props: Vec::new(),
                            children_index,
                            slots: Vec::new(),
                            hooks,
                            builtin: false,
                            decl: Some(component.clone()),
                        },
                    );
                }
                ItemKind::Error => {}
            }
        }
    }

    fn collect_nested_module(
        &mut self,
        parent: ModuleId,
        module_decl: &ModuleDecl,
        item: &Item,
        unit: usize,
    ) {
        match &module_decl.body {
            Some(body) => {
                let mut path = self.model.symbols.module_path(parent).to_vec();
                path.push(module_decl.name.clone());
                let file = self.model.symbols.module(parent).file;
                let child = self.model.symbols.add_module(
                    path,
                    file,
                    Some(parent),
                    true,
                    item.visibility,
                    item.span,
                );
                self.model
                    .symbols
                    .add_child(parent, &module_decl.name, child);
                self.model.symbols.add_dep(parent, child);
                let body = body.clone();
                self.collect_module_items(child, &body, unit);
            }
            None => {
                let mut path = self.model.symbols.module_path(parent).to_vec();
                path.push(module_decl.name.clone());
                let exists = self.units.iter().any(|u| u.module_path == path);
                if !exists {
                    self.emit(
                        codes::E0105,
                        nexa_diag::Stage::Resolve,
                        item.span,
                        format!("module `{}` has no source file", module_decl.name),
                        vec![],
                        vec!["expected `src/<name>.nx` or `src/<name>/mod.nx`".to_string()],
                    );
                }
            }
        }
    }

    // -----------------------------------------------------------------------
    // Pass 2: imports and dependency edges
    // -----------------------------------------------------------------------

    /// Resolves all `use` declarations and records module dependencies.
    pub(crate) fn collect_imports(&mut self) {
        let mut work: Vec<(ModuleId, UseDecl, Span)> = Vec::new();
        for (index, unit) in self.units.iter().enumerate() {
            let module = self.unit_modules[index];
            self.gather_uses(module, &unit.program.items.clone(), &mut work);
        }
        for (module, use_decl, span) in work {
            self.resolve_use(module, &use_decl, span);
        }
    }

    fn gather_uses(
        &self,
        module: ModuleId,
        items: &[Item],
        out: &mut Vec<(ModuleId, UseDecl, Span)>,
    ) {
        for item in items {
            match &item.kind {
                ItemKind::Use(use_decl) => out.push((module, use_decl.clone(), item.span)),
                ItemKind::Module(module_decl) => {
                    if let Some(body) = &module_decl.body {
                        if let Some(child) = self
                            .model
                            .symbols
                            .module(module)
                            .children
                            .get(&module_decl.name)
                            .copied()
                        {
                            self.gather_uses(child, body, out);
                        }
                    }
                }
                _ => {}
            }
        }
    }

    fn resolve_use(&mut self, module: ModuleId, use_decl: &UseDecl, span: Span) {
        let path = &use_decl.path;
        if path.segments.is_empty() {
            return;
        }
        let (prefix_module, consumed) = match self.resolve_module_prefix(module, path) {
            Ok(found) => found,
            Err(()) => {
                self.emit(
                    codes::E0105,
                    nexa_diag::Stage::Resolve,
                    path.span,
                    "invalid module reference in import",
                    vec![],
                    vec![format!(
                        "cannot resolve `{}` from module `{}`",
                        path.display_name(),
                        self.module_display(module)
                    )],
                );
                return;
            }
        };

        let mut targets: Vec<(String, String)> = Vec::new();
        if !use_decl.group.is_empty() {
            for entry in &use_decl.group {
                let local = entry.alias.clone().unwrap_or_else(|| entry.name.clone());
                targets.push((local, entry.name.clone()));
            }
        } else {
            let name = path.segments.last().cloned().unwrap_or_default();
            // `use a::b as c` binds the local name `c`.
            let local = use_decl.alias.clone().unwrap_or_else(|| name.clone());
            targets.push((local, name));
        }

        let from = module;
        for (local, target_name) in targets {
            let child_module = self
                .model
                .symbols
                .module(prefix_module)
                .children
                .get(&target_name)
                .copied();
            if let Some(child) = child_module {
                if !self.model.symbols.module_visible(child, from) {
                    self.emit(
                        codes::E0112,
                        nexa_diag::Stage::Resolve,
                        span,
                        format!("module `{target_name}` is private"),
                        vec![],
                        vec![],
                    );
                    continue;
                }
                self.declare_import_binding(module, &local, ImportTarget::Module(child), span);
                self.model.symbols.add_dep(module, child);
                continue;
            }
            match self
                .model
                .symbols
                .lookup_module_item(prefix_module, &target_name)
            {
                Some(symbol) => {
                    if !self.model.symbols.is_visible(symbol, from) {
                        let sym = self.model.symbols.symbol(symbol);
                        let owner = self.module_display(sym.module);
                        self.emit(
                            codes::E0112,
                            nexa_diag::Stage::Resolve,
                            span,
                            format!("`{target_name}` is private to module `{owner}`"),
                            vec![],
                            vec![],
                        );
                        continue;
                    }
                    self.declare_import_binding(module, &local, ImportTarget::Symbol(symbol), span);
                    let target_module = self.model.symbols.symbol(symbol).module;
                    if target_module.0 != u32::MAX {
                        self.model.symbols.add_dep(module, target_module);
                    }
                }
                None => {
                    // The whole path resolved to a module: `use std::filesystem
                    // as fs` imports the module itself.
                    if target_name == path.segments.last().cloned().unwrap_or_default()
                        && consumed == path.segments.len()
                    {
                        self.declare_import_binding(
                            module,
                            &local,
                            ImportTarget::Module(prefix_module),
                            span,
                        );
                        self.model.symbols.add_dep(module, prefix_module);
                        continue;
                    }
                    self.emit(
                        codes::E0104,
                        nexa_diag::Stage::Resolve,
                        path.span,
                        format!("unresolved import `{}`", target_name),
                        vec![],
                        vec![],
                    );
                }
            }
        }
    }

    /// Resolves `path` as a module chain starting at `module` (or a builtin
    /// root for the first segment). Returns the module and how many segments
    /// were consumed as modules (the final segment may remain unconsumed).
    fn resolve_module_prefix(
        &mut self,
        module: ModuleId,
        path: &Path,
    ) -> Result<(ModuleId, usize), ()> {
        let segments = &path.segments;
        let mut current;
        let mut consumed;
        if path.absolute {
            current = self.root_module().ok_or(())?;
            consumed = 0;
        } else {
            let first = &segments[0];
            let mut found = None;
            let mut cursor = Some(module);
            while let Some(id) = cursor {
                let info = self.model.symbols.module(id);
                if let Some(child) = info.children.get(first).copied() {
                    found = Some(child);
                    break;
                }
                if let Some(sym) = info.items.get(first).copied() {
                    if let SymbolKind::Module(child) = self.model.symbols.symbol(sym).kind {
                        found = Some(child);
                        break;
                    }
                }
                if let Some(sym) = info.imports.get(first).copied() {
                    if let SymbolKind::Import {
                        target: ImportTarget::Module(child),
                    } = self.model.symbols.symbol(sym).kind
                    {
                        found = Some(child);
                        break;
                    }
                }
                cursor = info.parent;
            }
            if found.is_none() {
                found = self.builtins.modules.get(&vec![first.clone()]).copied();
            }
            current = found.ok_or(())?;
            consumed = 1;
        }
        while consumed < segments.len() {
            let name = &segments[consumed];
            let child = self
                .model
                .symbols
                .module(current)
                .children
                .get(name)
                .copied();
            if let Some(child) = child {
                current = child;
                consumed += 1;
                continue;
            }
            // Builtin subtree (`std::console`).
            let mut candidate: Vec<String> = self.module_path_of(current);
            candidate.push(name.clone());
            if let Some(builtin) = self.builtins.modules.get(&candidate) {
                current = *builtin;
                consumed += 1;
                continue;
            }
            if consumed + 1 == segments.len() {
                // Final segment may be an item inside `current`.
                return Ok((current, consumed));
            }
            return Err(());
        }
        Ok((current, consumed))
    }

    fn declare_import_binding(
        &mut self,
        module: ModuleId,
        local: &str,
        target: ImportTarget,
        span: Span,
    ) {
        let existing = self
            .model
            .symbols
            .module(module)
            .imports
            .get(local)
            .copied();
        if let Some(existing_sym) = existing {
            let same = match (&self.model.symbols.symbol(existing_sym).kind, &target) {
                (
                    SymbolKind::Import {
                        target: ImportTarget::Symbol(a),
                    },
                    ImportTarget::Symbol(b),
                ) => a == b,
                (
                    SymbolKind::Import {
                        target: ImportTarget::Module(a),
                    },
                    ImportTarget::Module(b),
                ) => a == b,
                _ => false,
            };
            if same {
                return;
            }
            self.emit(
                codes::E0102,
                nexa_diag::Stage::Resolve,
                span,
                format!("duplicate import `{local}`"),
                vec![],
                vec![],
            );
            return;
        }
        let symbol = SymbolId(self.model.symbols.symbols().len() as u32);
        let decl = Symbol {
            id: symbol,
            name: local.to_string(),
            kind: SymbolKind::Import { target },
            module,
            visibility: Visibility::Private,
            span,
            node: None,
        };
        let _ = self.model.symbols.declare_import(module, decl);
    }

    // -----------------------------------------------------------------------
    // Pass 3: module ordering
    // -----------------------------------------------------------------------

    /// Computes a deterministic topological order over module dependencies.
    pub(crate) fn order_modules(&mut self) {
        let modules: Vec<_> = self
            .model
            .symbols
            .modules()
            .iter()
            .filter(|m| m.file.0 != u32::MAX)
            .cloned()
            .collect();
        let n = modules.len();
        let index_of: BTreeMap<ModuleId, usize> =
            modules.iter().enumerate().map(|(i, m)| (m.id, i)).collect();
        let mut incoming = vec![0u32; n];
        let mut outgoing: Vec<Vec<usize>> = vec![Vec::new(); n];
        for (i, info) in modules.iter().enumerate() {
            for &dep in &info.deps {
                if let Some(&d) = index_of.get(&dep) {
                    if d != i {
                        outgoing[d].push(i);
                        incoming[i] += 1;
                    }
                }
            }
        }
        let mut order: Vec<ModuleId> = Vec::new();
        let mut ready: Vec<usize> = (0..n).filter(|i| incoming[*i] == 0).collect();
        let mut placed = vec![false; n];
        let mut remaining = n;
        while remaining > 0 {
            if ready.is_empty() {
                // Import cycles within a package are permitted: break them in
                // creation order (documented fallback).
                for i in 0..n {
                    if !placed[i] {
                        ready.push(i);
                        incoming[i] = 0;
                    }
                }
            }
            ready.sort_by_key(|i| modules[*i].path.clone());
            let chosen = ready.remove(0);
            if placed[chosen] {
                continue;
            }
            placed[chosen] = true;
            order.push(modules[chosen].id);
            remaining -= 1;
            for &next in &outgoing[chosen] {
                if incoming[next] > 0 {
                    incoming[next] -= 1;
                    if incoming[next] == 0 && !placed[next] {
                        ready.push(next);
                    }
                }
            }
        }
        self.model.module_order = order;
    }

    // -----------------------------------------------------------------------
    // Pass 4: signatures
    // -----------------------------------------------------------------------

    /// Resolves all signatures, bounds, impls, and constants.
    pub(crate) fn resolve_signatures(&mut self) {
        let pending_types = std::mem::take(&mut self.pending_types);
        for pending in pending_types {
            self.resolve_def_types(pending);
        }

        let alias_symbols: Vec<SymbolId> = self.aliases.keys().copied().collect();
        for symbol in alias_symbols {
            self.resolve_alias(symbol);
        }

        let const_symbols: Vec<SymbolId> = self.consts.keys().copied().collect();
        for symbol in const_symbols {
            self.resolve_const(symbol);
        }

        let pending_traits = std::mem::take(&mut self.pending_traits);
        for pending in pending_traits {
            self.resolve_trait(pending);
        }

        let fn_symbols: Vec<SymbolId> = self.fns.keys().copied().collect();
        for symbol in fn_symbols {
            if !self.fns[&symbol].associated {
                self.resolve_fn_signature(symbol);
            }
        }

        // UI components (9A.1.3): resolve property types with the same
        // `apply_mode` normalization the function signature path applies.
        let component_symbols: Vec<SymbolId> = self
            .model
            .components
            .iter()
            .filter(|(_, info)| !info.builtin)
            .map(|(symbol, _)| *symbol)
            .collect();
        for symbol in component_symbols {
            self.resolve_component_signature(symbol);
        }

        let pending_impls = std::mem::take(&mut self.pending_impls);
        for pending in pending_impls {
            self.resolve_impl(pending);
        }

        let extern_symbols: Vec<SymbolId> = self.extern_fns.keys().copied().collect();
        for symbol in extern_symbols {
            self.resolve_extern_signature(symbol);
        }

        self.check_public_leaks();
    }

    // -- helpers -------------------------------------------------------------

    pub(crate) fn new_generic_params(&mut self, params: &[nexa_ast::GenericParam]) -> Vec<ParamId> {
        let context = self.next_param_context;
        self.next_param_context += 1;
        params
            .iter()
            .map(|p| self.model.types.new_param(&p.name, context))
            .collect()
    }

    pub(crate) fn declare_item_symbol(
        &mut self,
        module: ModuleId,
        name: &str,
        kind: SymbolKind,
        visibility: Visibility,
        span: Span,
        node: Option<nexa_ast::NodeId>,
    ) -> SymbolId {
        let id = SymbolId(self.model.symbols.symbols().len() as u32);
        let symbol = Symbol {
            id,
            name: name.to_string(),
            kind: kind.clone(),
            module,
            visibility,
            span,
            node,
        };
        match self.model.symbols.declare_item(module, symbol) {
            Some(id) => id,
            None => {
                let first = self
                    .model
                    .symbols
                    .module(module)
                    .items
                    .get(name)
                    .copied()
                    .map(|s| self.model.symbols.symbol(s).span);
                let mut labels = Vec::new();
                if let Some(first_span) = first {
                    labels.push((first_span, "first declaration here".to_string()));
                }
                self.emit(
                    codes::E0102,
                    nexa_diag::Stage::Resolve,
                    span,
                    format!("duplicate declaration of `{name}`"),
                    labels,
                    vec![],
                );
                let fallback = SymbolId(self.model.symbols.symbols().len() as u32);
                self.model.symbols.force_symbol(Symbol {
                    id: fallback,
                    name: name.to_string(),
                    kind,
                    module,
                    visibility,
                    span,
                    node,
                });
                fallback
            }
        }
    }

    fn declare_type_item(
        &mut self,
        module: ModuleId,
        name: &str,
        def: DefId,
        visibility: Visibility,
        span: Span,
        node: nexa_ast::NodeId,
        kind: SymbolKind,
    ) {
        let symbol = self.declare_item_symbol(module, name, kind, visibility, span, Some(node));
        self.type_symbol_defs.insert(symbol, def);
        self.def_symbols.insert(def, symbol);
    }

    pub(crate) fn new_def(
        &mut self,
        name: &str,
        kind: NominalKind,
        module: ModuleId,
        generics: Vec<ParamId>,
        visibility: Visibility,
        span: Span,
        attributes: &[Attribute],
    ) -> DefId {
        let def = self.next_user_def();
        let derive_copy = attributes.iter().any(|attr| {
            attr.path.segments.last().map(String::as_str) == Some("derive")
                && attr
                    .arguments
                    .iter()
                    .any(|arg| arg.path.segments.last().map(String::as_str) == Some("Copy"))
        });
        let derive_clone = attributes.iter().any(|attr| {
            attr.path.segments.last().map(String::as_str) == Some("derive")
                && attr
                    .arguments
                    .iter()
                    .any(|arg| arg.path.segments.last().map(String::as_str) == Some("Clone"))
        });
        let repr_c = attributes.iter().any(|attr| {
            attr.path.segments.last().map(String::as_str) == Some("repr")
                && attr
                    .arguments
                    .iter()
                    .any(|arg| arg.path.segments.last().map(String::as_str) == Some("C"))
        });
        self.model.defs.insert(
            def,
            DefInfo {
                def,
                name: name.to_string(),
                module,
                kind,
                generics,
                bounds: Vec::new(),
                fields: Vec::new(),
                variants: Vec::new(),
                derive_copy,
                derive_clone,
                repr_c,
                opaque: false,
                span,
                visibility,
            },
        );
        def
    }

    pub(crate) fn next_user_def(&mut self) -> DefId {
        let def = DefId(self.next_def_id);
        self.next_def_id += 1;
        def
    }

    pub(crate) fn module_display(&self, module: ModuleId) -> String {
        let path = self.model.symbols.module_path(module);
        if path.is_empty() {
            "<root>".to_string()
        } else {
            path.join("::")
        }
    }

    pub(crate) fn module_path_of(&self, module: ModuleId) -> Vec<String> {
        self.model.symbols.module_path(module).to_vec()
    }

    pub(crate) fn root_module(&self) -> Option<ModuleId> {
        self.unit_modules.first().copied()
    }

    pub(crate) fn emit(
        &mut self,
        code: &str,
        stage: nexa_diag::Stage,
        span: Span,
        message: impl Into<String>,
        labels: Vec<(Span, String)>,
        notes: Vec<String>,
    ) {
        let mut diagnostic = nexa_diag::Diagnostic::error(code, stage, span, message);
        for (label_span, label_message) in labels {
            diagnostic = diagnostic.label(label_span, label_message);
        }
        for note in notes {
            diagnostic = diagnostic.note(note);
        }
        self.diagnostics.push(diagnostic);
    }

    pub(crate) fn emit_warning(
        &mut self,
        code: &str,
        stage: nexa_diag::Stage,
        span: Span,
        message: impl Into<String>,
        notes: Vec<String>,
    ) {
        let mut diagnostic = nexa_diag::Diagnostic::warning(code, stage, span, message);
        for note in notes {
            diagnostic = diagnostic.note(note);
        }
        self.diagnostics.push(diagnostic);
    }

    // -- attribute validation (E0701) ---------------------------------------

    pub(crate) fn check_attributes(&mut self, attributes: &[Attribute], kind: &ItemKind) {
        for attribute in attributes {
            let name = attribute.path.segments.last().cloned().unwrap_or_default();
            let namespaced = attribute.path.segments.len() > 1;
            if namespaced && attribute.path.segments[0] == "tool" {
                continue;
            }
            if !KNOWN_ATTRIBUTES.contains(&name.as_str()) {
                self.emit(
                    codes::E0701,
                    nexa_diag::Stage::Type,
                    attribute.span,
                    format!("unknown attribute `#{}`", attribute.path.display_name()),
                    vec![],
                    vec![format!("known attributes: {}", KNOWN_ATTRIBUTES.join(", "))],
                );
                continue;
            }
            match name.as_str() {
                "repr" => {
                    let ok = attribute.arguments.iter().all(|arg| {
                        matches!(
                            arg.path.segments.last().map(String::as_str),
                            Some("C") | Some("packed") | Some("align")
                        )
                    });
                    if !ok {
                        self.emit(
                            codes::E0701,
                            nexa_diag::Stage::Type,
                            attribute.span,
                            "unsupported `repr` argument",
                            vec![],
                            vec!["supported: `#[repr(C)]`".to_string()],
                        );
                    }
                    if !matches!(kind, ItemKind::Struct(_) | ItemKind::Enum(_)) {
                        self.emit(
                            codes::E0701,
                            nexa_diag::Stage::Type,
                            attribute.span,
                            "`repr` applies only to structs and enums",
                            vec![],
                            vec![],
                        );
                    }
                }
                "link" => {
                    // `#[link(name = "…", kind = "static"|"dynamic")]` on an
                    // `extern "C"` block. Declared here, consumed by the driver
                    // through `nexa_ffi::collect_link_directives`.
                    if !matches!(kind, ItemKind::Extern(_)) {
                        self.emit(
                            codes::E0701,
                            nexa_diag::Stage::Type,
                            attribute.span,
                            "`link` applies only to `extern` blocks",
                            vec![],
                            vec![],
                        );
                    }
                    let ok = attribute.arguments.iter().all(|arg| {
                        matches!(
                            arg.path.segments.last().map(String::as_str),
                            Some("name") | Some("kind") | Some("path")
                        )
                    });
                    if !ok {
                        self.emit(
                            codes::E0701,
                            nexa_diag::Stage::Type,
                            attribute.span,
                            "unsupported `link` argument",
                            vec![],
                            vec![
                                "supported: `#[link(name = \"lib\", kind = \"static\")]`"
                                    .to_string(),
                            ],
                        );
                    }
                }
                "derive" => {
                    const KNOWN_DERIVES: [&str; 6] =
                        ["Debug", "Eq", "Clone", "Hash", "JsonCodec", "Copy"];
                    for arg in &attribute.arguments {
                        let derive_name = arg.path.segments.last().cloned().unwrap_or_default();
                        if !KNOWN_DERIVES.contains(&derive_name.as_str()) {
                            self.emit(
                                codes::E0701,
                                nexa_diag::Stage::Type,
                                arg.path.span,
                                format!("unknown derive `{derive_name}`"),
                                vec![],
                                vec![format!("known derives: {}", KNOWN_DERIVES.join(", "))],
                            );
                        }
                    }
                    if !matches!(kind, ItemKind::Struct(_) | ItemKind::Enum(_)) {
                        self.emit(
                            codes::E0701,
                            nexa_diag::Stage::Type,
                            attribute.span,
                            "`derive` applies only to structs and enums",
                            vec![],
                            vec![],
                        );
                    }
                }
                "cfg" => {
                    for arg in &attribute.arguments {
                        let key = arg.path.segments.first().cloned().unwrap_or_default();
                        if !KNOWN_CFG_KEYS.contains(&key.as_str()) {
                            self.emit(
                                codes::E0701,
                                nexa_diag::Stage::Type,
                                arg.path.span,
                                format!("unsupported `cfg` key `{key}`"),
                                vec![],
                                vec![format!("supported keys: {}", KNOWN_CFG_KEYS.join(", "))],
                            );
                        }
                    }
                }
                "unstable" => {
                    let has_feature = attribute
                        .arguments
                        .iter()
                        .any(|arg| arg.path.segments.last().map(String::as_str) == Some("feature"));
                    if !has_feature {
                        self.emit(
                            codes::E0701,
                            nexa_diag::Stage::Type,
                            attribute.span,
                            "`unstable` requires `feature = \"name\"`",
                            vec![],
                            vec![],
                        );
                    }
                }
                _ => {}
            }
        }
    }
}

/// Pending type declaration awaiting field/variant resolution.
#[derive(Clone, Debug)]
pub(crate) struct PendingType {
    pub def: DefId,
    pub kind: PendingTypeKind,
    pub module: ModuleId,
    #[allow(dead_code)]
    pub unit: usize,
}

/// Which declaration form a pending type came from.
#[derive(Clone, Debug)]
pub(crate) enum PendingTypeKind {
    /// Struct declaration.
    Struct(nexa_ast::StructDecl),
    /// Enum declaration.
    Enum(nexa_ast::EnumDecl),
}

/// Pending trait awaiting method signature resolution.
#[derive(Clone, Debug)]
pub(crate) struct PendingTrait {
    pub def: DefId,
    pub decl: nexa_ast::TraitDecl,
    pub generics: Vec<ParamId>,
    pub module: ModuleId,
    #[allow(dead_code)]
    pub unit: usize,
    pub span: Span,
}

/// Visibility of a `mod name;` declaration inside `items`, if present.
fn find_mod_visibility(items: &[Item], name: &str) -> Option<Visibility> {
    for item in items {
        if let ItemKind::Module(module_decl) = &item.kind {
            if module_decl.name == name && module_decl.body.is_none() {
                return Some(item.visibility);
            }
            if let Some(body) = &module_decl.body {
                if let Some(found) = find_mod_visibility(body, name) {
                    return Some(found);
                }
            }
        }
    }
    None
}

/// Declares bindings for one parameter/pattern; duplicate same-scope names
/// are reported through `duplicates`.
pub(crate) fn declare_params(
    table: &mut SymbolTable,
    scope: crate::symbols::ScopeId,
    params: &[nexa_ast::Param],
    span: Span,
    duplicates: &mut Vec<(Span, String)>,
) {
    for param in params {
        declare_pattern_bindings(table, scope, &param.pattern, span, duplicates, true);
    }
}

/// Recursively declares pattern bindings.
fn declare_pattern_bindings(
    table: &mut SymbolTable,
    scope: crate::symbols::ScopeId,
    pattern: &nexa_ast::Pattern,
    span: Span,
    duplicates: &mut Vec<(Span, String)>,
    is_param: bool,
) {
    use nexa_ast::PatternKind;
    match &pattern.kind {
        PatternKind::Wildcard | PatternKind::Error => {}
        PatternKind::Binding { name, mutable } => {
            let id = SymbolId(table.symbols().len() as u32);
            let kind = if is_param {
                SymbolKind::Param { mutable: *mutable }
            } else {
                SymbolKind::Local { mutable: *mutable }
            };
            let symbol = Symbol {
                id,
                name: name.clone(),
                kind,
                module: ModuleId(u32::MAX),
                visibility: Visibility::Private,
                span: pattern.span,
                node: None,
            };
            if table.declare_binding(scope, symbol).is_some() {
                // Recorded by the caller through `out`-style collection below.
                let _ = span;
            } else {
                duplicates.push((pattern.span, name.clone()));
            }
        }
        PatternKind::Literal(_) => {}
        PatternKind::Tuple(patterns) => {
            for sub in patterns {
                declare_pattern_bindings(table, scope, sub, span, duplicates, is_param);
            }
        }
        PatternKind::Path { payload, .. } => {
            for sub in payload {
                declare_pattern_bindings(table, scope, sub, span, duplicates, is_param);
            }
        }
        PatternKind::Struct { fields, .. } => {
            for field in fields {
                if let Some(sub) = &field.pattern {
                    declare_pattern_bindings(table, scope, sub, span, duplicates, is_param);
                } else {
                    let id = SymbolId(table.symbols().len() as u32);
                    let kind = if is_param {
                        SymbolKind::Param { mutable: false }
                    } else {
                        SymbolKind::Local { mutable: false }
                    };
                    let symbol = Symbol {
                        id,
                        name: field.name.clone(),
                        kind,
                        module: ModuleId(u32::MAX),
                        visibility: Visibility::Private,
                        span: pattern.span,
                        node: None,
                    };
                    if table.declare_binding(scope, symbol).is_none() {
                        duplicates.push((pattern.span, field.name.clone()));
                    }
                }
            }
        }
        PatternKind::Or(alternatives) => {
            if let Some(first) = alternatives.first() {
                declare_pattern_bindings(table, scope, first, span, duplicates, is_param);
            }
        }
    }
}

/// Records duplicate bindings collected during declaration.
pub(crate) fn flush_duplicate_bindings(
    analyzer: &mut crate::Analyzer<'_>,
    duplicates: Vec<(Span, String)>,
) {
    for (span, name) in duplicates {
        analyzer.emit(
            codes::E0102,
            nexa_diag::Stage::Resolve,
            span,
            format!("duplicate binding `{name}` in the same scope"),
            vec![],
            vec![],
        );
    }
}

// ---------------------------------------------------------------------------
// Signature and type resolution
// ---------------------------------------------------------------------------

impl crate::Analyzer<'_> {
    /// Resolves struct fields / enum variants for one nominal definition.
    pub(crate) fn resolve_def_types(&mut self, pending: PendingType) {
        let PendingType {
            def,
            kind,
            module,
            unit,
        } = pending;
        let generics = self.model.defs[&def].generics.clone();
        let scope = GenericScope::with_generics(&self.model.types, &generics);
        match kind {
            PendingTypeKind::Struct(struct_decl) => {
                let mut fields = Vec::new();
                for field in &struct_decl.fields {
                    let ty = self.resolve_type(&field.ty, module, &scope, unit);
                    fields.push(FieldInfo {
                        name: field.name.clone(),
                        ty,
                        visibility: field.visibility,
                        span: field.span,
                    });
                }
                if let Some(info) = self.model.defs.get_mut(&def) {
                    info.fields = fields;
                }
            }
            PendingTypeKind::Enum(enum_decl) => {
                let mut variants = Vec::new();
                let mut duplicate = false;
                let mut seen: BTreeSet<String> = BTreeSet::new();
                for variant in &enum_decl.variants {
                    if !seen.insert(variant.name.clone()) {
                        duplicate = true;
                        self.emit(
                            codes::E0102,
                            nexa_diag::Stage::Resolve,
                            variant.span,
                            format!("duplicate variant `{}`", variant.name),
                            vec![],
                            vec![],
                        );
                    }
                    let tuple = variant
                        .tuple_fields
                        .iter()
                        .map(|ty| self.resolve_type(ty, module, &scope, unit))
                        .collect();
                    let record = variant
                        .record_fields
                        .iter()
                        .map(|field| FieldInfo {
                            name: field.name.clone(),
                            ty: self.resolve_type(&field.ty, module, &scope, unit),
                            visibility: field.visibility,
                            span: field.span,
                        })
                        .collect();
                    variants.push(VariantInfo {
                        name: variant.name.clone(),
                        tuple,
                        record,
                        span: variant.span,
                    });
                }
                let _ = duplicate;
                if let Some(info) = self.model.defs.get_mut(&def) {
                    info.variants = variants;
                }
            }
        }
        self.check_recursive_type(def);
    }

    /// Rejects infinitely-sized direct type recursion (E0215).
    fn check_recursive_type(&mut self, start: DefId) {
        // Walk the inline (non-indirect) field graph from `start`; reaching
        // `start` again through only inline edges means infinite size.
        // Indirection: references, pointers, slices, function pointers, and
        // opaque heap types (`Box`, `Shared`, `Weak`, containers) stop the
        // walk.
        let mut seen: BTreeSet<DefId> = BTreeSet::new();
        let mut stack: Vec<TyId> = Vec::new();
        let mut start_fields: Vec<TyId> = Vec::new();
        if let Some(info) = self.model.defs.get(&start) {
            start_fields.extend(info.fields.iter().map(|f| f.ty));
            for variant in &info.variants {
                start_fields.extend(variant.tuple.iter().copied());
                start_fields.extend(variant.record.iter().map(|f| f.ty));
            }
        }
        stack.extend(start_fields);
        let mut recursive = false;
        while let Some(ty) = stack.pop() {
            match self.model.types.deep_resolved(ty) {
                Ty::Struct(def, _) | Ty::Enum(def, _) => {
                    if def == start {
                        recursive = true;
                        break;
                    }
                    if crate::builtins::is_builtin_def(def) {
                        // Builtin containers are indirection or leaf types.
                        continue;
                    }
                    if !seen.insert(def) {
                        continue;
                    }
                    if let Some(info) = self.model.defs.get(&def) {
                        for field in &info.fields {
                            stack.push(field.ty);
                        }
                        for variant in &info.variants {
                            stack.extend(variant.tuple.iter().copied());
                            for field in &variant.record {
                                stack.push(field.ty);
                            }
                        }
                    }
                }
                Ty::Tuple(elems) => stack.extend(elems),
                Ty::Array(elem, _) => stack.push(elem),
                // Indirection and leaves stop the walk.
                _ => {}
            }
        }
        if recursive {
            let name = self
                .model
                .defs
                .get(&start)
                .map(|d| d.name.clone())
                .unwrap_or_default();
            let span = self
                .model
                .defs
                .get(&start)
                .map(|d| d.span)
                .unwrap_or_default();
            self.emit(
                codes::E0215,
                nexa_diag::Stage::Type,
                span,
                format!("recursive type `{name}` has infinite size"),
                vec![],
                vec!["indirect the field through `Box`, `Shared`, or a reference".to_string()],
            );
        }
    }

    /// Resolves a type alias transparently (E0214 on cycles).
    pub(crate) fn resolve_alias(&mut self, symbol: SymbolId) {
        if self.aliases[&symbol].resolved.is_some() {
            return;
        }
        if self.aliases[&symbol].resolving {
            let span = self.model.symbols.symbol(symbol).span;
            self.emit(
                codes::E0214,
                nexa_diag::Stage::Type,
                span,
                format!(
                    "recursive type alias `{}`",
                    self.model.symbols.symbol(symbol).name
                ),
                vec![],
                vec![],
            );
            return;
        }
        let entry = self.aliases[&symbol].clone();
        self.aliases.get_mut(&symbol).unwrap().resolving = true;
        let scope = GenericScope::with_generics(&self.model.types, &entry.generics);
        let ty = self.resolve_type(&entry.target_ast, entry.module, &scope, entry.unit);
        if let Some(slot) = self.aliases.get_mut(&symbol) {
            slot.resolved = Some(ty);
            slot.resolving = false;
        }
    }

    /// Resolves a top-level constant's type and value.
    pub(crate) fn resolve_const(&mut self, symbol: SymbolId) {
        if self.consts[&symbol].resolving {
            return;
        }
        let entry = self.consts[&symbol].clone();
        self.consts.get_mut(&symbol).unwrap().resolving = true;
        let scope = GenericScope::default();
        let ty = if let Some(ast) = &entry.ty_ast {
            self.resolve_type(ast, entry.module, &scope, entry.unit)
        } else {
            // Infer from the value expression shape (literals only).
            let value = entry.value_ast.clone();
            self.infer_const_type(value.as_ref(), entry.module, entry.unit)
        };
        if let Some(slot) = self.consts.get_mut(&symbol) {
            slot.resolved_ty = Some(ty);
        }
        // Fold the value for array lengths and constant propagation.
        if let Some(value) = &entry.value_ast {
            if let Some(folded) = self.fold_const(value, entry.module, entry.unit) {
                let file = self.model.symbols.module(entry.module).file;
                self.model
                    .const_values
                    .insert((file, value.span.start.0), folded);
            }
        }
        // Constants may only be integer/bool/char/string typed.
        if let Some(ty) = self.consts[&symbol].resolved_ty {
            let ok = matches!(
                self.model.types.deep_resolved(ty),
                Ty::Bool | Ty::Char | Ty::String | Ty::Str
            ) || self.model.types.is_int(ty)
                || matches!(self.model.types.deep_resolved(ty), Ty::Array(_, _));
            if !ok {
                self.emit(
                    codes::E0230,
                    nexa_diag::Stage::Type,
                    entry.span,
                    "constant must have an integer, bool, char, or string type",
                    vec![],
                    vec![],
                );
            }
        }
        self.consts.get_mut(&symbol).unwrap().resolving = false;
    }

    /// Resolves a trait declaration's method signatures and bounds.
    pub(crate) fn resolve_trait(&mut self, pending: PendingTrait) {
        let PendingTrait {
            def,
            decl,
            generics,
            module,
            unit: pending_unit,
            span,
            ..
        } = pending;
        let mut scope = GenericScope::with_generics(&self.model.types, &generics);
        // Declared bounds on generic parameters.
        for (param_ast, &param) in decl.generics.iter().zip(generics.iter().skip(1)) {
            for bound_path in &param_ast.bounds {
                if let Some((trait_def, args)) = self.resolve_trait_path(bound_path, module, &scope)
                {
                    scope.bounds.entry(param).or_default().push(trait_def);
                    let _ = args;
                    if let Some(info) = self.model.traits.get_mut(&def) {
                        info.bounds.push(Bound {
                            subject: self.model.types.intern(Ty::Param(param)),
                            trait_def,
                            args: Vec::new(),
                            span: bound_path.span,
                        });
                    }
                } else {
                    self.emit(
                        codes::E0210,
                        nexa_diag::Stage::Type,
                        bound_path.span,
                        format!("unknown trait `{}`", bound_path.display_name()),
                        vec![],
                        vec![],
                    );
                }
            }
        }
        // Where predicates.
        self.apply_where_predicates(&decl.where_clause, module, &mut scope, def, true);

        let mut methods = Vec::new();
        for member in &decl.items {
            match member {
                nexa_ast::TraitItem::Function(function) => {
                    let sig = self.resolve_fn_ast_signature(
                        function, module, &scope, /*allow_omitted_ret=*/ false,
                    );
                    methods.push((function.name.clone(), sig.clone(), function_span(function)));
                    // Register a bodiless function entry for later checks.
                    let context = self.next_param_context;
                    self.next_param_context += 1;
                    let fn_generics = {
                        let mut all = generics.clone();
                        all.extend(
                            function
                                .generics
                                .iter()
                                .map(|p| self.model.types.new_param(&p.name, context)),
                        );
                        all
                    };
                    let _ = fn_generics;
                    let scope_id = self.model.symbols.new_scope(None, ScopeKind::Function);
                    let symbol = SymbolId(self.model.symbols.symbols().len() as u32);
                    self.model.symbols.force_symbol(Symbol {
                        id: symbol,
                        name: function.name.clone(),
                        kind: SymbolKind::Function,
                        module,
                        visibility: function.visibility,
                        span: function_span(function),
                        node: None,
                    });
                    let entry = FnEntry {
                        symbol,
                        module,
                        visibility: function.visibility,
                        span: function_span(function),
                        generics: Vec::new(),
                        scope: scope_id,
                        params: function.params.clone(),
                        return_ast: function.return_type.clone(),
                        body: None,
                        is_async: function.is_async,
                        sig: sig.clone(),
                        ret: sig.ret,
                        checked: true, // bodiless: nothing to check
                        in_progress: false,
                        unit: pending_unit,
                        associated: true,
                        impl_id: None,
                        trait_id: Some(def),
                    };
                    self.model.signatures.insert(symbol, sig.clone());
                    self.fns.insert(symbol, entry);
                    self.patch_param_symbols(symbol, scope_id);
                    if let Some(info) = self.model.traits.get_mut(&def) {
                        let last = info.methods.len();
                        if let Some(slot) = info.methods.get_mut(last.saturating_sub(1)) {
                            slot.1 = sig;
                        }
                    }
                }
                nexa_ast::TraitItem::Const(const_decl) => {
                    let scope_ty = GenericScope::with_generics(&self.model.types, &generics);
                    let ty = const_decl
                        .ty
                        .as_ref()
                        .map(|ty| self.resolve_type(ty, module, &scope_ty, 0));
                    if let (Some(ty), Some(info)) = (ty, self.model.traits.get_mut(&def)) {
                        info.assoc_consts.push((
                            const_decl.name.clone(),
                            ty,
                            const_decl_span(const_decl),
                        ));
                    }
                }
                nexa_ast::TraitItem::Error => {}
            }
        }
        if let Some(info) = self.model.traits.get_mut(&def) {
            info.methods = methods;
        }
        let _ = span;
    }

    /// Resolves one free function's signature.
    pub(crate) fn resolve_fn_signature(&mut self, symbol: SymbolId) {
        let entry = self.fns[&symbol].clone();
        let generics = entry.generics.clone();
        let mut scope = GenericScope::with_generics(&self.model.types, &generics);
        // Declared generic bounds from the AST.
        let function_ast = {
            let node = self.model.symbols.symbol(symbol).node;
            let name = self.model.symbols.symbol(symbol).name.clone();
            let unit = &self.units[entry.unit];
            find_function_decl(&unit.program.items, node, &name)
        };
        if let Some(function) = function_ast {
            for (param_ast, &param) in function.generics.iter().zip(generics.iter()) {
                for bound_path in &param_ast.bounds {
                    if let Some((trait_def, _)) =
                        self.resolve_trait_path(bound_path, entry.module, &scope)
                    {
                        scope.bounds.entry(param).or_default().push(trait_def);
                    } else {
                        self.emit(
                            codes::E0210,
                            nexa_diag::Stage::Type,
                            bound_path.span,
                            format!("unknown trait `{}`", bound_path.display_name()),
                            vec![],
                            vec![],
                        );
                    }
                }
            }
            self.apply_where_predicates(
                &function.where_clause,
                entry.module,
                &mut scope,
                DefId(u32::MAX),
                false,
            );
            let sig = self.resolve_fn_ast_signature(&function, entry.module, &scope, true);
            let ret = sig.ret;
            if let Some(slot) = self.fns.get_mut(&symbol) {
                slot.sig = sig.clone();
                slot.ret = ret;
            }
            self.model.signatures.insert(symbol, sig);
            // After the insert: `apply_bounds_to_sig` mutates the stored sig.
            self.apply_bounds_to_sig(symbol, &scope);
            let scope_id = entry.scope;
            self.patch_param_symbols(symbol, scope_id);
        }
    }

    /// Resolves a UI component's signature (9A.1.3 Step 1): property types
    /// through `resolve_fn_ast_signature` (which applies `apply_mode` so
    /// Compact and Pro normalize identically), generic bounds, and the
    /// reserved `children` declaration (E1013).
    fn resolve_component_signature(&mut self, symbol: SymbolId) {
        let entry = match self.fns.get(&symbol) {
            Some(entry) => entry.clone(),
            None => return,
        };
        let component = match self.model.components.get(&symbol).and_then(|i| i.decl.clone()) {
            Some(component) => component,
            None => return,
        };
        let mut scope = GenericScope::with_generics(&self.model.types, &entry.generics);
        for (param_ast, &param) in component.generics.iter().zip(entry.generics.iter()) {
            for bound_path in &param_ast.bounds {
                if let Some((trait_def, _)) =
                    self.resolve_trait_path(bound_path, entry.module, &scope)
                {
                    scope.bounds.entry(param).or_default().push(trait_def);
                } else {
                    self.emit(
                        codes::E0210,
                        nexa_diag::Stage::Resolve,
                        bound_path.span,
                        format!("unknown trait `{}`", bound_path.display_name()),
                        vec![],
                        vec![],
                    );
                }
            }
        }
        self.apply_where_predicates(
            &component.where_clause,
            entry.module,
            &mut scope,
            DefId(u32::MAX),
            false,
        );
        // Components are functions returning `ui::Node` (§9.1): reuse the
        // ordinary function signature path on a synthetic declaration.
        let function = nexa_ast::Function {
            attributes: Vec::new(),
            visibility: entry.visibility,
            is_async: false,
            name: component.name.clone(),
            generics: component.generics.clone(),
            params: entry.params.clone(),
            return_type: Some(Type {
                span: entry.span,
                kind: TypeKind::Path(Path {
                    span: entry.span,
                    absolute: false,
                    segments: vec!["ui".to_string(), "Node".to_string()],
                    generic_args: Vec::new(),
                    turbofish: false,
                }),
            }),
            where_clause: component.where_clause.clone(),
            body: None,
        };
        let sig = self.resolve_fn_ast_signature(&function, entry.module, &scope, false);
        let ret = sig.ret;
        if let Some(slot) = self.fns.get_mut(&symbol) {
            slot.sig = sig.clone();
            slot.ret = ret;
        }
        self.model.signatures.insert(symbol, sig);
        self.apply_bounds_to_sig(symbol, &scope);
        let scope_id = entry.scope;
        self.patch_param_symbols(symbol, scope_id);

        // Fill ComponentInfo with the normalized property types and check
        // the reserved `children` declaration (E1013).
        let sig = self.model.signatures.get(&symbol).cloned().unwrap_or_default();
        let mut info = match self.model.components.get(&symbol) {
            Some(info) => info.clone(),
            None => return,
        };
        let node_ty = sig
            .ret
            .unwrap_or_else(|| self.model.types.fresh_infer());
        let mut props = Vec::with_capacity(component.properties.len());
        for (index, prop) in component.properties.iter().enumerate() {
            let sig_param = sig.params.get(index);
            let mode = match prop.mode {
                nexa_ast::PropMode::Borrow => ParamMode::Borrow,
                nexa_ast::PropMode::Take => ParamMode::Take,
            };
            if prop.name == "children" {
                let expected_nodes = self
                    .model
                    .types
                    .intern(Ty::Struct(crate::builtins::DEF_VEC, vec![node_ty]));
                let type_ok = sig_param
                    .map(|p| {
                        self.model.types.deep_resolved(p.ty)
                            == self.model.types.deep_resolved(expected_nodes)
                    })
                    .unwrap_or(false);
                if mode != ParamMode::Take || !type_ok {
                    self.emit(
                        codes::E1013,
                        nexa_diag::Stage::Resolve,
                        prop.span,
                        "property `children` must be declared `take children: Vec<ui::Node>`",
                        vec![],
                        vec![format!(
                            "found mode `{}`",
                            match mode {
                                ParamMode::Borrow => "borrow",
                                ParamMode::Mut => "mut",
                                ParamMode::Take => "take",
                            }
                        )],
                    );
                }
            }
            props.push(ComponentPropInfo {
                name: prop.name.clone(),
                mode,
                ty: sig_param.map(|p| p.ty).unwrap_or(node_ty),
                span: prop.span,
            });
        }
        info.props = props;
        info.bounds = sig.bounds.clone();
        self.model.components.insert(symbol, info);
    }

    /// Records the declared parameter symbols on the resolved signature.
    pub(crate) fn patch_param_symbols(&mut self, symbol: SymbolId, scope: crate::symbols::ScopeId) {
        let names: Vec<String> = match self.fns.get(&symbol) {
            Some(entry) => entry
                .params
                .iter()
                .map(|param| match &param.pattern.kind {
                    nexa_ast::PatternKind::Binding { name, .. } => name.clone(),
                    _ => String::new(),
                })
                .collect(),
            None => return,
        };
        let found: Vec<SymbolId> = names
            .iter()
            .map(|name| {
                if name.is_empty() {
                    None
                } else {
                    self.model.symbols.lookup_scope(scope, name)
                }
            })
            .map(|id| id.unwrap_or(SymbolId(u32::MAX)))
            .collect();
        if let Some(sig) = self.model.signatures.get_mut(&symbol) {
            for (param, id) in sig.params.iter_mut().zip(found.iter()) {
                param.symbol = *id;
            }
        }
        if let Some(entry) = self.fns.get_mut(&symbol) {
            for (param, id) in entry.sig.params.iter_mut().zip(found.iter()) {
                param.symbol = *id;
            }
        }
    }

    fn apply_bounds_to_sig(&mut self, symbol: SymbolId, scope: &GenericScope) {
        let mut bounds: Vec<Bound> = Vec::new();
        for (param, traits) in &scope.bounds {
            let subject = self.model.types.intern(Ty::Param(*param));
            for &trait_def in traits {
                bounds.push(Bound {
                    subject,
                    trait_def,
                    args: Vec::new(),
                    span: Span::default(),
                });
            }
        }
        if let Some(sig) = self.model.signatures.get_mut(&symbol) {
            sig.bounds.extend(bounds.clone());
        }
        if let Some(entry) = self.fns.get_mut(&symbol) {
            entry.sig.bounds.extend(bounds);
        }
    }

    /// Resolves parameter and result types of a function AST into a signature.
    pub(crate) fn resolve_fn_ast_signature(
        &mut self,
        function: &nexa_ast::Function,
        module: ModuleId,
        scope: &GenericScope,
        allow_omitted_ret: bool,
    ) -> FnSig {
        let mut sig = FnSig {
            generics: scope.map.values().copied().collect(),
            bounds: Vec::new(),
            params: Vec::new(),
            ret: None,
            is_async: function.is_async,
        };
        sig.generics.sort();
        for param in &function.params {
            let base = self.resolve_type(&param.ty, module, scope, 0);
            // Omitted modes are shared borrows; `take` stays owned.
            let ty = match param.mode {
                ParamMode::Borrow => crate::types::apply_mode(
                    &mut self.model.types,
                    crate::types::RefModeKind::Borrow,
                    base,
                ),
                ParamMode::Mut => crate::types::apply_mode(
                    &mut self.model.types,
                    crate::types::RefModeKind::Mut,
                    base,
                ),
                ParamMode::Take => base,
            };
            let symbol = param_symbol(&self.model.symbols, function, &param.pattern)
                .unwrap_or(SymbolId(u32::MAX));
            sig.params.push(ParamDecl {
                name: param_name(&param.pattern),
                mode: param.mode,
                ty,
                symbol,
                receiver: param.receiver,
            });
        }
        if let Some(ret) = &function.return_type {
            sig.ret = Some(self.resolve_type(ret, module, scope, 0));
        } else if matches!(function.body, Some(nexa_ast::FunctionBody::Expression(_))) {
            // `fn f() = expr` infers its return from the body expression.
            let _ = allow_omitted_ret;
            sig.ret = None;
        } else {
            // An omitted return type on a block body is `()`.
            let _ = allow_omitted_ret;
            sig.ret = Some(self.model.types.intern(Ty::Unit));
        }
        sig
    }

    /// Applies where-predicate bounds into a scope and optionally a trait.
    fn apply_where_predicates(
        &mut self,
        predicates: &[nexa_ast::WherePredicate],
        module: ModuleId,
        scope: &mut GenericScope,
        _trait_def: DefId,
        _is_trait: bool,
    ) {
        let predicates = predicates.to_vec();
        for predicate in &predicates {
            let subject = self.resolve_type(&predicate.ty, module, scope, 0);
            for bound_path in &predicate.bounds {
                match self.resolve_trait_path(bound_path, module, scope) {
                    Some((trait_def, _)) => {
                        if let Ty::Param(param) = self.model.types.deep_resolved(subject) {
                            scope.bounds.entry(param).or_default().push(trait_def);
                        }
                        // Store the bound on the subject type for later
                        // constraint validation at use sites.
                        self.pending_where_bounds.push(Bound {
                            subject,
                            trait_def,
                            args: Vec::new(),
                            span: bound_path.span,
                        });
                    }
                    None => {
                        self.emit(
                            codes::E0210,
                            nexa_diag::Stage::Type,
                            bound_path.span,
                            format!("unknown trait `{}`", bound_path.display_name()),
                            vec![],
                            vec![],
                        );
                    }
                }
            }
        }
    }

    /// Resolves a path used as a trait reference.
    pub(crate) fn resolve_trait_path(
        &mut self,
        path: &Path,
        module: ModuleId,
        scope: &GenericScope,
    ) -> Option<(DefId, Vec<TyId>)> {
        let name = path.segments.last()?.clone();
        // Trait symbol lookup: prelude then module chain.
        let symbol = self
            .model
            .symbols
            .lookup_in_module_chain(module, &name)
            .or_else(|| self.builtins.prelude.get(&name).copied())?;
        let def = *self
            .trait_symbols
            .get(&symbol)
            .or_else(|| self.builtins.trait_symbol_defs.get(&symbol))?;
        let _ = scope;
        let args = path
            .generic_args
            .iter()
            .map(|arg| self.resolve_type(arg, module, scope, 0))
            .collect();
        Some((def, args))
    }

    /// Resolves an impl block: self type, trait ref, methods, coherence.
    pub(crate) fn resolve_impl(&mut self, pending: PendingImpl) {
        let PendingImpl {
            generics,
            self_ast,
            trait_ast,
            items,
            attributes,
            module,
            unit: pending_unit,
            span,
            ..
        } = pending;
        let mut scope = GenericScope::with_generics(&self.model.types, &generics);
        let self_ty = self.resolve_type(&self_ast, module, &scope, 0);
        scope.self_ty = Some(self_ty);
        let trait_ref = trait_ast.as_ref().map(|ast| match &ast.kind {
            TypeKind::Path(path) => self
                .resolve_trait_path(path, module, &scope)
                .unwrap_or((DefId(u32::MAX), Vec::new())),
            _ => (DefId(u32::MAX), Vec::new()),
        });
        if trait_ref == Some((DefId(u32::MAX), Vec::new())) {
            self.emit(
                codes::E0210,
                nexa_diag::Stage::Type,
                trait_ast.as_ref().map(|t| t.span).unwrap_or(span),
                "unknown trait in impl",
                vec![],
                vec![],
            );
            return;
        }

        // Coherence: reject duplicate (trait, self type) impls (E0211).
        if let Some((trait_def, trait_args)) = &trait_ref {
            for existing in &self.model.impls {
                if existing.builtin {
                    continue;
                }
                if let Some((existing_trait, existing_args)) = &existing.trait_ref {
                    if existing_trait == trait_def
                        && existing_args == trait_args
                        && existing.self_ty == self_ty
                        && existing.generics == generics
                    {
                        let labels = vec![(existing.span, "previous impl here".to_string())];
                        self.emit(
                            codes::E0211,
                            nexa_diag::Stage::Type,
                            span,
                            "overlapping trait impls for the same type",
                            labels,
                            vec![],
                        );
                        return;
                    }
                }
            }
        }

        let impl_id = self.next_impl_id;
        self.next_impl_id += 1;
        let mut methods: BTreeMap<String, (SymbolId, FnSig, Span)> = BTreeMap::new();
        let mut assoc_consts: BTreeMap<String, (SymbolId, TyId, Span)> = BTreeMap::new();

        for item in &items {
            match item {
                nexa_ast::ImplItem::Function(function) => {
                    let context = self.next_param_context;
                    self.next_param_context += 1;
                    let mut fn_generics = generics.clone();
                    fn_generics.extend(
                        function
                            .generics
                            .iter()
                            .map(|p| self.model.types.new_param(&p.name, context)),
                    );
                    let mut fn_scope = scope.clone();
                    for &param in &fn_generics {
                        if let Some((name, _)) = self.model.types.param_info(param) {
                            fn_scope.map.insert(name.to_string(), param);
                        }
                    }
                    let sig = self.resolve_fn_ast_signature(function, module, &fn_scope, true);
                    if methods.contains_key(&function.name) {
                        self.emit(
                            codes::E0102,
                            nexa_diag::Stage::Resolve,
                            function_span(function),
                            format!("duplicate method `{}`", function.name),
                            vec![],
                            vec![],
                        );
                        continue;
                    }
                    let scope_id = self.model.symbols.new_scope(None, ScopeKind::Function);
                    declare_params(
                        &mut self.model.symbols,
                        scope_id,
                        &function.params,
                        function_span(function),
                        &mut self.duplicate_bindings,
                    );
                    let symbol = SymbolId(self.model.symbols.symbols().len() as u32);
                    self.model.symbols.force_symbol(Symbol {
                        id: symbol,
                        name: function.name.clone(),
                        kind: SymbolKind::Function,
                        module,
                        visibility: function.visibility,
                        span: function_span(function),
                        node: None,
                    });
                    let entry = FnEntry {
                        symbol,
                        module,
                        visibility: function.visibility,
                        span: function_span(function),
                        generics: fn_generics,
                        scope: scope_id,
                        params: function.params.clone(),
                        return_ast: function.return_type.clone(),
                        body: function.body.clone(),
                        is_async: function.is_async,
                        sig: sig.clone(),
                        ret: sig.ret,
                        checked: false,
                        in_progress: false,
                        unit: pending_unit,
                        associated: true,
                        impl_id: Some(impl_id),
                        trait_id: trait_ref.as_ref().map(|(def, _)| *def),
                    };
                    self.model.signatures.insert(symbol, sig.clone());
                    self.fns.insert(symbol, entry);
                    self.patch_param_symbols(symbol, scope_id);
                    methods.insert(
                        function.name.clone(),
                        (symbol, sig, function_span(function)),
                    );
                }
                nexa_ast::ImplItem::Const(const_decl) => {
                    let scope_ty = scope.clone();
                    let ty = const_decl
                        .ty
                        .as_ref()
                        .map(|ty| self.resolve_type(ty, module, &scope_ty, 0));
                    if let Some(ty) = ty {
                        let symbol = SymbolId(self.model.symbols.symbols().len() as u32);
                        self.model.symbols.force_symbol(Symbol {
                            id: symbol,
                            name: const_decl.name.clone(),
                            kind: SymbolKind::Const,
                            module,
                            visibility: const_decl.visibility,
                            span: const_decl_span(const_decl),
                            node: None,
                        });
                        assoc_consts.insert(
                            const_decl.name.clone(),
                            (symbol, ty, const_decl_span(const_decl)),
                        );
                    }
                }
                nexa_ast::ImplItem::Error => {}
            }
        }

        // Trait impls must provide every required method (E0210).
        if let Some((trait_def, _)) = &trait_ref {
            if let Some(trait_info) = self.model.traits.get(trait_def).cloned() {
                for (name, _, method_span) in &trait_info.methods {
                    if !methods.contains_key(name) {
                        self.emit(
                            codes::E0210,
                            nexa_diag::Stage::Type,
                            span,
                            format!(
                                "impl for `{}` is missing required method `{name}`",
                                self.model.types.display(self_ty)
                            ),
                            vec![(*method_span, "required here".to_string())],
                            vec![],
                        );
                    }
                }
            }
        }

        self.model.impls.push(ImplInfo {
            id: impl_id,
            trait_ref,
            self_ty,
            generics,
            bounds: Vec::new(),
            methods,
            assoc_consts,
            module,
            span,
            builtin: false,
        });
        self.check_attributes(
            &attributes,
            &ItemKind::Impl(nexa_ast::ImplDecl {
                generics: Vec::new(),
                self_type: self_ast.clone(),
                trait_type: trait_ast.clone(),
                where_clause: Vec::new(),
                items: Vec::new(),
            }),
        );
    }

    /// Resolves an extern function signature and validates FFI types (E0502).
    pub(crate) fn resolve_extern_signature(&mut self, symbol: SymbolId) {
        let entry = self.extern_fns[&symbol].clone();
        if entry.abi.trim_matches('"') != "C" {
            self.emit(
                codes::E0502,
                nexa_diag::Stage::Type,
                entry.block_span,
                format!("unsupported FFI ABI `{}`", entry.abi),
                vec![],
                vec!["only `extern \"C\"` is supported".to_string()],
            );
            return;
        }
        let scope = GenericScope::default();
        let mut params = Vec::new();
        for param in &entry.function.params {
            let ty = self.resolve_type(&param.ty, entry.module, &scope, entry.unit);
            if !self.ffi_safe(ty) {
                let display = self.model.types.display(ty);
                self.emit(
                    codes::E0502,
                    nexa_diag::Stage::Type,
                    entry.block_span,
                    format!("type `{display}` is not FFI-safe"),
                    vec![],
                    vec!["String, Vec, references, closures, and Option/Result may not cross the bare C ABI; use NIDL".to_string()],
                );
            }
            params.push(ParamDecl {
                name: param.name.clone(),
                mode: ParamMode::Borrow,
                ty,
                symbol: SymbolId(u32::MAX),
                receiver: false,
            });
        }
        let ret = self.resolve_type(
            &entry.function.return_type,
            entry.module,
            &scope,
            entry.unit,
        );
        if !self.ffi_safe(ret) && !matches!(self.model.types.deep_resolved(ret), Ty::Unit) {
            let display = self.model.types.display(ret);
            self.emit(
                codes::E0502,
                nexa_diag::Stage::Type,
                entry.block_span,
                format!("return type `{display}` is not FFI-safe"),
                vec![],
                vec![],
            );
        }
        let sig = FnSig {
            generics: Vec::new(),
            bounds: Vec::new(),
            params,
            ret: Some(ret),
            is_async: false,
        };
        self.model.signatures.insert(symbol, sig);
    }

    /// Whether a type may cross the bare C ABI (TYPE_SYSTEM §8).
    ///
    /// The bare C boundary accepts only types whose C spelling and layout are
    /// stable: fixed-width integers <= 64 bits, `F32`/`F64`, `Bool`, raw
    /// pointers, `repr(C)` aggregates of FFI-safe fields, fixed-size arrays of
    /// FFI-safe elements, opaque foreign types, and unit.
    ///
    /// Explicitly rejected at this boundary: `String`, `str`, `Char`,
    /// references, closures, function types (C callbacks require the
    /// NIDL-generated callback shim), `Option`/`Result`, and generic
    /// aggregates without `repr(C)`.
    fn ffi_safe(&self, ty: TyId) -> bool {
        match self.model.types.deep_resolved(ty) {
            Ty::Bool
            | Ty::I8
            | Ty::I16
            | Ty::I32
            | Ty::I64
            | Ty::Isize
            | Ty::U8
            | Ty::U16
            | Ty::U32
            | Ty::U64
            | Ty::Usize
            | Ty::F32
            | Ty::F64
            | Ty::Pointer(_, _)
            | Ty::Unit
            | Ty::Foreign(_) => true,
            Ty::Array(elem, _) => self.ffi_safe(elem),
            Ty::Struct(def, _) => {
                if crate::builtins::is_builtin_def(def) {
                    return false;
                }
                match self.model.defs.get(&def) {
                    Some(info) => {
                        info.repr_c && info.fields.iter().all(|field| self.ffi_safe(field.ty))
                    }
                    None => false,
                }
            }
            _ => false,
        }
    }

    /// Public API signatures may not leak private types (E0115).
    pub(crate) fn check_public_leaks(&mut self) {
        let mut leaks: Vec<(Span, String, Vec<DefId>)> = Vec::new();
        for (symbol, sig) in self.model.signatures.clone() {
            let sym = self.model.symbols.symbol(symbol);
            if sym.visibility != Visibility::Public {
                continue;
            }
            for param in &sig.params {
                if let Some(bad) = self.private_in_type(param.ty, sym.module) {
                    leaks.push((
                        sym.span,
                        format!("parameter type `{}`", self.model.types.display(param.ty)),
                        vec![bad],
                    ));
                }
            }
            if let Some(ret) = sig.ret {
                if let Some(bad) = self.private_in_type(ret, sym.module) {
                    leaks.push((
                        sym.span,
                        format!("return type `{}`", self.model.types.display(ret)),
                        vec![bad],
                    ));
                }
            }
        }
        // Public struct fields with private types.
        for (_def, info) in self.model.defs.clone() {
            if info.visibility != Visibility::Public || info.module.0 == u32::MAX {
                continue;
            }
            for field in &info.fields {
                if field.visibility != Visibility::Public {
                    continue;
                }
                if let Some(bad) = self.private_in_type(field.ty, info.module) {
                    leaks.push((
                        field.span,
                        format!("public field `{}`", field.name),
                        vec![bad],
                    ));
                }
            }
        }
        for (span, what, _) in leaks {
            self.emit(
                codes::E0115,
                nexa_diag::Stage::Type,
                span,
                format!("public signature exposes private type: {what}"),
                vec![],
                vec!["make the type `pub` or hide it behind an opaque public handle".to_string()],
            );
        }
    }

    /// Returns the first privately-reachable nominal type inside `ty`.
    fn private_in_type(&self, ty: TyId, _from: ModuleId) -> Option<DefId> {
        match self.model.types.deep_resolved(ty) {
            Ty::Struct(def, args) | Ty::Enum(def, args) => {
                if crate::builtins::is_builtin_def(def) {
                    return args.iter().find_map(|a| self.private_in_type(*a, _from));
                }
                let info = self.model.defs.get(&def)?;
                let chain_public = self.module_chain_public(info.module);
                if info.visibility != Visibility::Public || !chain_public {
                    return Some(def);
                }
                args.iter().find_map(|a| self.private_in_type(*a, _from))
            }
            Ty::Tuple(elems) => elems.iter().find_map(|e| self.private_in_type(*e, _from)),
            Ty::Array(elem, _)
            | Ty::Slice(elem)
            | Ty::Reference(_, elem)
            | Ty::Pointer(_, elem)
            | Ty::Future(elem) => self.private_in_type(elem, _from),
            Ty::Function(params, ret) => params
                .iter()
                .find_map(|p| self.private_in_type(*p, _from))
                .or_else(|| self.private_in_type(ret, _from)),
            _ => None,
        }
    }

    fn module_chain_public(&self, module: ModuleId) -> bool {
        let mut cursor = Some(module);
        while let Some(id) = cursor {
            let info = self.model.symbols.module(id);
            if info.parent.is_some() && info.visibility != Visibility::Public {
                return false;
            }
            cursor = info.parent;
        }
        true
    }

    // -- core type resolution ------------------------------------------------

    /// Resolves an AST type into an interned type under a generic scope.
    pub(crate) fn resolve_type(
        &mut self,
        ty: &Type,
        module: ModuleId,
        scope: &GenericScope,
        unit: usize,
    ) -> TyId {
        match &ty.kind {
            TypeKind::Never => self.model.types.intern(Ty::Never),
            TypeKind::Error => self.model.types.fresh_infer(),
            TypeKind::Reference { mode, inner } => {
                let inner = self.resolve_type(inner, module, scope, unit);
                let mode = match mode {
                    ParamMode::Borrow => RefModeKind::Borrow,
                    ParamMode::Mut => RefModeKind::Mut,
                    ParamMode::Take => RefModeKind::Borrow, // defensive
                };
                apply_mode(&mut self.model.types, mode, inner)
            }
            TypeKind::Pointer { mutable, inner } => {
                let inner = self.resolve_type(inner, module, scope, unit);
                self.model.types.intern(Ty::Pointer(*mutable, inner))
            }
            TypeKind::Function {
                params,
                return_type,
            } => {
                let params = params
                    .iter()
                    .map(|p| self.resolve_type(p, module, scope, unit))
                    .collect();
                let ret = self.resolve_type(return_type, module, scope, unit);
                self.model.types.intern(Ty::Function(params, ret))
            }
            TypeKind::Tuple(elems) => {
                if elems.is_empty() {
                    return self.model.types.intern(Ty::Unit);
                }
                let elems = elems
                    .iter()
                    .map(|e| self.resolve_type(e, module, scope, unit))
                    .collect();
                self.model.types.intern(Ty::Tuple(elems))
            }
            TypeKind::Array { element, length } => {
                let element = self.resolve_type(element, module, scope, unit);
                let len = self.fold_const(length, module, unit).and_then(|v| match v {
                    ConstValue::Int(value) if value >= 0 => Some(value as u64),
                    _ => None,
                });
                let len = match len {
                    Some(len) => len,
                    None => {
                        self.emit(
                            codes::E0230,
                            nexa_diag::Stage::Type,
                            length.span,
                            "array length must be a compile-time constant integer",
                            vec![],
                            vec![],
                        );
                        0
                    }
                };
                self.model.types.intern(Ty::Array(element, len))
            }
            TypeKind::Slice(element) => {
                let element = self.resolve_type(element, module, scope, unit);
                self.model.types.intern(Ty::Slice(element))
            }
            TypeKind::Path(path) => self.resolve_type_path(path, module, scope, unit),
        }
    }

    /// Resolves a nominal/generic path type.
    pub(crate) fn resolve_type_path(
        &mut self,
        path: &Path,
        module: ModuleId,
        scope: &GenericScope,
        unit: usize,
    ) -> TyId {
        let name = path.segments.last().cloned().unwrap_or_default();
        let args: Vec<TyId> = path
            .generic_args
            .iter()
            .map(|arg| self.resolve_type(arg, module, scope, unit))
            .collect();

        // Generic parameter in scope (single-segment).
        if path.segments.len() == 1 {
            if let Some(&param) = scope.map.get(&name) {
                return self.model.types.intern(Ty::Param(param));
            }
            if name == "Self" {
                if let Some(self_ty) = scope.self_ty {
                    return self.verify_generic_args(path, self_ty, args);
                }
            }
        }

        // `::` absolute or relative module/type path.
        let symbol = if path.absolute {
            self.resolve_absolute_symbol(&path.segments)
        } else if path.segments.len() == 1 {
            self.model
                .symbols
                .lookup_in_module_chain(module, &name)
                .or_else(|| self.builtins.prelude.get(&name).copied())
        } else {
            self.resolve_multi_segment_type(path, module)
        };

        let Some(symbol) = symbol else {
            self.emit(
                codes::E0101,
                nexa_diag::Stage::Resolve,
                path.span,
                format!("unknown type `{}`", path.display_name()),
                vec![],
                vec![],
            );
            return self.model.types.fresh_infer();
        };
        if !self.model.symbols.is_visible(symbol, module) {
            self.emit(
                codes::E0112,
                nexa_diag::Stage::Resolve,
                path.span,
                format!("type `{}` is private", path.display_name()),
                vec![],
                vec![],
            );
            return self.model.types.fresh_infer();
        }
        self.type_from_symbol(symbol, path, module, scope, unit, args)
    }

    fn resolve_absolute_symbol(&mut self, segments: &[String]) -> Option<SymbolId> {
        let root = self.root_module()?;
        let mut current = root;
        for (i, segment) in segments.iter().enumerate() {
            let is_last = i + 1 == segments.len();
            if let Some(child) = self
                .model
                .symbols
                .module(current)
                .children
                .get(segment)
                .copied()
            {
                current = child;
                continue;
            }
            if let Some(sym) = self.model.symbols.lookup_module_item(current, segment) {
                if is_last {
                    return Some(sym);
                }
                if let SymbolKind::Module(child) = self.model.symbols.symbol(sym).kind {
                    current = child;
                    continue;
                }
                return None;
            }
            if is_last {
                return self.builtins.prelude.get(segment).copied();
            }
            // Builtin module subtree.
            let mut candidate = self.module_path_of(current);
            candidate.push(segment.clone());
            if let Some(builtin) = self.builtins.modules.get(&candidate) {
                current = *builtin;
                continue;
            }
            return None;
        }
        None
    }

    fn resolve_multi_segment_type(&mut self, path: &Path, module: ModuleId) -> Option<SymbolId> {
        // `Type::Assoc` prefixes: the prefix must be a type, handled by
        // `finish_type_path` for module-qualified paths.
        let (prefix, last) = path.segments.split_at(path.segments.len() - 1);
        let last = &last[0];
        // `Option::Some`-style prefixes are types, not modules.
        if let Some(first) = prefix.first() {
            let prefix_symbol = self
                .model
                .symbols
                .lookup_in_module_chain(module, first)
                .or_else(|| self.builtins.prelude.get(first).copied());
            if prefix.len() == 1 {
                if let Some(sym) = prefix_symbol {
                    if matches!(
                        self.model.symbols.symbol(sym).kind,
                        SymbolKind::Struct | SymbolKind::Enum | SymbolKind::TypeAlias
                    ) || self.builtins.type_symbols.contains_key(&sym)
                    {
                        return Some(sym);
                    }
                }
            }
        }
        let _ = last;
        self.finish_type_path(path, module)
    }

    fn finish_type_path(&mut self, path: &Path, module: ModuleId) -> Option<SymbolId> {
        let first = &path.segments[0];
        // Path like `std::console::IoError`.
        let (prefix, last) = path.segments.split_at(path.segments.len() - 1);
        let last = &last[0];
        if prefix.is_empty() {
            return self
                .model
                .symbols
                .lookup_in_module_chain(module, last)
                .or_else(|| self.builtins.prelude.get(last).copied());
        }
        let prefix_path = Path {
            span: path.span,
            absolute: path.absolute,
            segments: prefix.to_vec(),
            generic_args: Vec::new(),
            turbofish: false,
        };
        let (target_module, consumed) = self.resolve_module_prefix(module, &prefix_path).ok()?;
        if consumed == prefix.len() {
            if let Some(sym) = self.model.symbols.lookup_module_item(target_module, last) {
                return Some(sym);
            }
            if let Some(child) = self
                .model
                .symbols
                .module(target_module)
                .children
                .get(last)
                .copied()
            {
                // Module used as a type — invalid.
                let _ = child;
                return None;
            }
            self.builtins.prelude.get(last).copied()
        } else {
            let _ = first;
            None
        }
    }

    fn type_from_symbol(
        &mut self,
        symbol: SymbolId,
        path: &Path,
        module: ModuleId,
        scope: &GenericScope,
        unit: usize,
        args: Vec<TyId>,
    ) -> TyId {
        let kind = self.model.symbols.symbol(symbol).kind.clone();
        match kind {
            SymbolKind::Struct | SymbolKind::Enum => {
                if let Some(def) = self.type_symbol_defs.get(&symbol).copied() {
                    let expected = self
                        .model
                        .defs
                        .get(&def)
                        .map(|d| d.generics.len())
                        .unwrap_or(0);
                    if args.len() != expected {
                        self.emit(
                            codes::E0213,
                            nexa_diag::Stage::Type,
                            path.span,
                            format!(
                                "type `{}` expects {expected} generic argument(s), found {}",
                                path.display_name(),
                                args.len()
                            ),
                            vec![],
                            vec![],
                        );
                    }
                    let args = if args.len() == expected {
                        args
                    } else {
                        Vec::new()
                    };
                    let ty = if matches!(
                        self.model.defs.get(&def).map(|d| d.kind),
                        Some(NominalKind::Enum)
                    ) {
                        Ty::Enum(def, args)
                    } else {
                        Ty::Struct(def, args)
                    };
                    return self.model.types.intern(ty);
                }
                // Builtin nominal type symbol.
                if let Some(BuiltinTypeRef::Nominal(def)) = self.builtins.type_symbols.get(&symbol)
                {
                    let def = *def;
                    let expected = self
                        .model
                        .defs
                        .get(&def)
                        .map(|d| d.generics.len())
                        .unwrap_or(0);
                    if args.len() != expected {
                        self.emit(
                            codes::E0213,
                            nexa_diag::Stage::Type,
                            path.span,
                            format!(
                                "type `{}` expects {expected} generic argument(s), found {}",
                                path.display_name(),
                                args.len()
                            ),
                            vec![],
                            vec![],
                        );
                    }
                    let is_enum = self
                        .model
                        .defs
                        .get(&def)
                        .map(|d| d.kind == NominalKind::Enum)
                        .unwrap_or(false);
                    let ty = if is_enum {
                        Ty::Enum(def, args)
                    } else {
                        Ty::Struct(def, args)
                    };
                    return self.model.types.intern(ty);
                }
                // Primitive builtin type symbols (`I32`, `String`, `str`, ...).
                if let Some(BuiltinTypeRef::Primitive(ty)) = self.builtins.type_symbols.get(&symbol)
                {
                    let ty = ty.clone();
                    if !args.is_empty() {
                        self.emit(
                            codes::E0213,
                            nexa_diag::Stage::Type,
                            path.span,
                            format!(
                                "type `{}` does not take generic arguments",
                                path.display_name()
                            ),
                            vec![],
                            vec![],
                        );
                    }
                    return self.model.types.intern(ty);
                }
                self.model.types.fresh_infer()
            }
            SymbolKind::TypeAlias => {
                // Transparent: resolve the alias target.
                if let Some(entry) = self.aliases.get(&symbol).cloned() {
                    if entry.generics.len() != args.len() {
                        self.emit(
                            codes::E0213,
                            nexa_diag::Stage::Type,
                            path.span,
                            format!(
                                "type alias `{}` expects {} generic argument(s), found {}",
                                path.display_name(),
                                entry.generics.len(),
                                args.len()
                            ),
                            vec![],
                            vec![],
                        );
                    }
                    if entry.resolved.is_none() && !entry.resolving {
                        self.resolve_alias(symbol);
                    }
                    let target = self
                        .aliases
                        .get(&symbol)
                        .and_then(|e| e.resolved)
                        .unwrap_or_else(|| self.model.types.fresh_infer());
                    let mut map = BTreeMap::new();
                    for (param, arg) in entry.generics.iter().zip(args.iter()) {
                        map.insert(*param, *arg);
                    }
                    return self.model.types.subst(target, &map);
                }
                self.model.types.fresh_infer()
            }
            SymbolKind::Trait => {
                // Traits in type position are invalid.
                self.emit(
                    codes::E0101,
                    nexa_diag::Stage::Resolve,
                    path.span,
                    format!("`{}` is a trait, not a type", path.display_name()),
                    vec![],
                    vec![],
                );
                self.model.types.fresh_infer()
            }
            SymbolKind::Import { target } => match target {
                ImportTarget::Symbol(inner) => {
                    self.type_from_symbol(inner, path, module, scope, unit, args)
                }
                ImportTarget::Module(_) => {
                    self.emit(
                        codes::E0101,
                        nexa_diag::Stage::Resolve,
                        path.span,
                        format!("`{}` is a module, not a type", path.display_name()),
                        vec![],
                        vec![],
                    );
                    self.model.types.fresh_infer()
                }
            },
            _ => {
                if let Some(BuiltinTypeRef::Primitive(ty)) = self.builtins.type_symbols.get(&symbol)
                {
                    let ty = ty.clone();
                    if !args.is_empty() {
                        self.emit(
                            codes::E0213,
                            nexa_diag::Stage::Type,
                            path.span,
                            format!(
                                "type `{}` does not take generic arguments",
                                path.display_name()
                            ),
                            vec![],
                            vec![],
                        );
                    }
                    return self.model.types.intern(ty);
                }
                self.emit(
                    codes::E0101,
                    nexa_diag::Stage::Resolve,
                    path.span,
                    format!("`{}` is not a type", path.display_name()),
                    vec![],
                    vec![],
                );
                self.model.types.fresh_infer()
            }
        }
    }

    fn verify_generic_args(&mut self, path: &Path, ty: TyId, args: Vec<TyId>) -> TyId {
        let _ = (path, args);
        ty
    }

    /// Resolves a value path (expression position) without emitting unless
    /// `emit_errors` is set.
    pub(crate) fn resolve_value_path(
        &mut self,
        path: &Path,
        module: ModuleId,
        scope: Option<crate::symbols::ScopeId>,
        span: Span,
        emit_errors: bool,
    ) -> crate::model::Res {
        use crate::model::Res;
        let name = path.segments.last().cloned().unwrap_or_default();

        // Single-segment: locals first, then items/imports/prelude.
        if path.segments.len() == 1 {
            if let Some(scope) = scope {
                if let Some(sym) = self.model.symbols.lookup_scope(scope, &name) {
                    return Res::Local(sym);
                }
            }
            if let Some(sym) = self
                .model
                .symbols
                .lookup_in_module_chain(module, &name)
                .or_else(|| self.builtins.prelude.get(&name).copied())
            {
                if self.model.symbols.is_visible(sym, module) {
                    return self.value_res_of_symbol(sym, span, emit_errors);
                }
                if emit_errors {
                    self.emit(
                        codes::E0112,
                        nexa_diag::Stage::Resolve,
                        span,
                        format!("`{name}` is private"),
                        vec![],
                        vec![],
                    );
                }
                return Res::Error;
            }
            if emit_errors {
                self.emit(
                    codes::E0101,
                    nexa_diag::Stage::Resolve,
                    span,
                    format!("unknown name `{name}`"),
                    vec![],
                    vec![],
                );
            }
            return Res::Error;
        }

        // Multi-segment: resolve prefix (modules or types), then final item.
        let (prefix, last) = path.segments.split_at(path.segments.len() - 1);
        let last = &last[0];
        let first = &prefix[0];

        // Type prefix: `Enum::Variant`, `Type::assoc_fn`.
        let prefix_symbol = self
            .model
            .symbols
            .lookup_in_module_chain(module, first)
            .or_else(|| self.builtins.prelude.get(first).copied());
        let prefix_is_type = prefix_symbol.is_some_and(|sym| {
            let mut kind = self.model.symbols.symbol(sym).kind.clone();
            if let SymbolKind::Import {
                target: ImportTarget::Symbol(inner),
            } = kind
            {
                kind = self.model.symbols.symbol(inner).kind.clone();
            }
            matches!(
                kind,
                SymbolKind::Struct | SymbolKind::Enum | SymbolKind::TypeAlias
            ) || self.builtins.type_symbols.contains_key(&sym)
                || self.trait_symbols.contains_key(&sym)
        });

        if prefix.len() == 1 && prefix_is_type {
            let sym = prefix_symbol.expect("checked above");
            return self.resolve_assoc_path(sym, last, path, span, emit_errors);
        }

        // `module::Type::assoc` (e.g. `ui::TextRole::Heading`): the prefix
        // itself ends in a type — resolve the module part, then the type,
        // then the associated item.
        if prefix.len() >= 2 {
            let module_part = Path {
                span: path.span,
                absolute: path.absolute,
                segments: prefix[..prefix.len() - 1].to_vec(),
                generic_args: Vec::new(),
                turbofish: false,
            };
            if let Ok((target_module, consumed)) = self.resolve_module_prefix(module, &module_part)
            {
                if consumed == prefix.len() - 1 {
                    let type_name = &prefix[prefix.len() - 1];
                    if let Some(sym) =
                        self.model.symbols.lookup_module_item(target_module, type_name)
                    {
                        let kind = self.model.symbols.symbol(sym).kind.clone();
                        if matches!(
                            kind,
                            SymbolKind::Struct | SymbolKind::Enum | SymbolKind::TypeAlias
                        ) || self.builtins.type_symbols.contains_key(&sym)
                        {
                            return self.resolve_assoc_path(sym, last, path, span, emit_errors);
                        }
                    }
                }
            }
        }

        // Module path.
        let prefix_path = Path {
            span: path.span,
            absolute: path.absolute,
            segments: prefix.to_vec(),
            generic_args: Vec::new(),
            turbofish: false,
        };
        if let Ok((target_module, consumed)) = self.resolve_module_prefix(module, &prefix_path) {
            if consumed == prefix.len() {
                if let Some(sym) = self.model.symbols.lookup_module_item(target_module, last) {
                    if self.model.symbols.is_visible(sym, module) {
                        return self.value_res_of_symbol(sym, span, emit_errors);
                    }
                    if emit_errors {
                        self.emit(
                            codes::E0112,
                            nexa_diag::Stage::Resolve,
                            span,
                            format!("`{last}` is private"),
                            vec![],
                            vec![],
                        );
                    }
                    return Res::Error;
                }
            }
        }

        // Import alias prefix (`use math::sum as add` then `add::x` — rare).
        if emit_errors {
            self.emit(
                codes::E0101,
                nexa_diag::Stage::Resolve,
                span,
                format!("unknown name `{}`", path.display_name()),
                vec![],
                vec![],
            );
        }
        Res::Error
    }

    pub(crate) fn value_res_of_symbol(
        &mut self,
        symbol: SymbolId,
        span: Span,
        emit_errors: bool,
    ) -> crate::model::Res {
        use crate::model::Res;
        if let Some(&(def, index)) = self.builtins.variant_symbols.get(&symbol) {
            return Res::BuiltinVariant(def, index);
        }
        let kind = self.model.symbols.symbol(symbol).kind.clone();
        match kind {
            SymbolKind::Function => Res::Function(symbol),
            SymbolKind::ExternFunction => Res::ExternFunction(symbol),
            SymbolKind::Const => Res::Const(symbol),
            SymbolKind::Struct => {
                if let Some(def) = self.type_symbol_defs.get(&symbol).copied() {
                    Res::Struct(def)
                } else if let Some(BuiltinTypeRef::Nominal(def)) =
                    self.builtins.type_symbols.get(&symbol)
                {
                    Res::BuiltinType(Ty::Struct(*def, Vec::new()))
                } else if let Some(BuiltinTypeRef::Primitive(ty)) =
                    self.builtins.type_symbols.get(&symbol)
                {
                    Res::BuiltinType(ty.clone())
                } else {
                    Res::Error
                }
            }
            SymbolKind::Enum => {
                if let Some(def) = self.type_symbol_defs.get(&symbol).copied() {
                    Res::Enum(def)
                } else if let Some(BuiltinTypeRef::Nominal(def)) =
                    self.builtins.type_symbols.get(&symbol)
                {
                    Res::BuiltinType(Ty::Enum(*def, Vec::new()))
                } else {
                    Res::Error
                }
            }
            SymbolKind::TypeAlias => Res::TypeAlias(symbol),
            SymbolKind::Trait => self
                .trait_symbols
                .get(&symbol)
                .copied()
                .map(Res::Trait)
                .unwrap_or(Res::Error),
            SymbolKind::Module(id) => Res::Module(id),
            SymbolKind::Import { target } => match target {
                ImportTarget::Symbol(inner) => self.value_res_of_symbol(inner, span, emit_errors),
                ImportTarget::Module(id) => Res::Module(id),
            },
            SymbolKind::Param { .. } | SymbolKind::Local { .. } => Res::Local(symbol),
        }
    }

    fn resolve_assoc_path(
        &mut self,
        prefix_symbol: SymbolId,
        last: &str,
        path: &Path,
        span: Span,
        emit_errors: bool,
    ) -> crate::model::Res {
        use crate::model::Res;
        let mut kind = self.model.symbols.symbol(prefix_symbol).kind.clone();
        let mut type_symbol = prefix_symbol;
        if let SymbolKind::Import {
            target: ImportTarget::Symbol(inner),
        } = kind
        {
            type_symbol = inner;
            kind = self.model.symbols.symbol(inner).kind.clone();
        }
        // Enum variant? (User types first, then builtin enums such as
        // `ui::TextRole` — the builtin lookup previously only ran for user
        // defs, so `ui::TextRole::Heading` could not resolve.)
        let enum_def = match &kind {
            SymbolKind::Enum | SymbolKind::Struct => self
                .type_symbol_defs
                .get(&type_symbol)
                .copied()
                .or_else(|| match self.builtins.type_symbols.get(&type_symbol) {
                    Some(BuiltinTypeRef::Nominal(def))
                        if matches!(
                            self.builtins.defs.get(def).map(|d| d.kind),
                            Some(NominalKind::Enum)
                        ) =>
                    {
                        Some(*def)
                    }
                    _ => None,
                }),
            _ => None,
        };
        if let Some(def) = enum_def {
            if let Some(info) = self.model.defs.get(&def) {
                if let Some((index, _)) = info.variant(last) {
                    return Res::Variant(def, index);
                }
            }
            // Builtin enum variants (Option/Result) via `Option::Some`.
            if let Some(info) = self.builtins.defs.get(&def) {
                if let Some((index, _)) = info.variant(last) {
                    return Res::BuiltinVariant(def, index);
                }
            }
        }
        // Builtin type prefix (`String::from`, `Vec::new`, `I32::try_from`).
        if let Some(BuiltinTypeRef::Primitive(ty)) = self.builtins.type_symbols.get(&type_symbol) {
            let ty = ty.clone();
            if self.find_assoc_fn(&ty, last).is_some() {
                return Res::AssocFn {
                    impl_id: u32::MAX,
                    name: last.to_string(),
                };
            }
        }
        if let Some(BuiltinTypeRef::Nominal(def)) = self.builtins.type_symbols.get(&type_symbol) {
            let def = *def;
            let ty = if matches!(
                self.model.defs.get(&def).map(|d| d.kind),
                Some(NominalKind::Enum)
            ) {
                Ty::Enum(def, Vec::new())
            } else {
                Ty::Struct(def, Vec::new())
            };
            if self.find_assoc_fn(&ty, last).is_some() {
                return Res::AssocFn {
                    impl_id: u32::MAX,
                    name: last.to_string(),
                };
            }
        }
        // User impl associated items.
        if let Some(def) = enum_def {
            if let Some(assoc) = self.find_user_assoc(def, last, false) {
                return assoc;
            }
        }
        if emit_errors {
            self.emit(
                codes::E0101,
                nexa_diag::Stage::Resolve,
                span,
                format!("no associated item `{last}` on `{}`", path.display_name()),
                vec![],
                vec![],
            );
        }
        Res::Error
    }

    /// Finds a user impl associated function for a concrete self def/type.
    pub(crate) fn find_user_assoc(
        &self,
        def: DefId,
        name: &str,
        _assoc_const: bool,
    ) -> Option<crate::model::Res> {
        for imp in &self.model.impls {
            if imp.builtin {
                continue;
            }
            let matches_self = match self.model.types.deep_resolved(imp.self_ty) {
                Ty::Struct(d, _) | Ty::Enum(d, _) => d == def,
                _ => false,
            };
            if matches_self && imp.methods.contains_key(name) {
                return Some(crate::model::Res::AssocFn {
                    impl_id: imp.id,
                    name: name.to_string(),
                });
            }
            if matches_self && imp.assoc_consts.contains_key(name) {
                return Some(crate::model::Res::AssocConst {
                    impl_id: imp.id,
                    name: name.to_string(),
                });
            }
        }
        None
    }

    /// Finds a builtin associated function by owner type and name.
    pub(crate) fn find_assoc_fn(&self, owner: &Ty, name: &str) -> Option<usize> {
        let key = crate::builtins::owner_key(owner)?;
        self.builtins
            .assoc_fns
            .iter()
            .position(|a| a.owner == key && a.name == name)
    }

    /// Infers a constant's type from its value expression shape.
    fn infer_const_type(&mut self, value: Option<&Expr>, module: ModuleId, unit: usize) -> TyId {
        let Some(value) = value else {
            return self.model.types.intern(Ty::Unit);
        };
        match &value.kind {
            ExprKind::Literal(literal) => match literal {
                Literal::Bool(_) => self.model.types.intern(Ty::Bool),
                Literal::Int(raw) => {
                    let suffix =
                        crate::types::parse_int_literal(raw).and_then(|(_, suffix)| suffix);
                    match suffix {
                        Some(suffix) => self
                            .model
                            .types
                            .intern(crate::types::suffix_ty(suffix).unwrap_or(Ty::I32)),
                        None => self.model.types.intern(Ty::I32),
                    }
                }
                Literal::Float(_) => self.model.types.intern(Ty::F64),
                Literal::Char(_) => self.model.types.intern(Ty::Char),
                Literal::String(_) => self.model.types.intern(Ty::Str),
                Literal::Bytes(_) => self.model.types.intern(Ty::Str),
            },
            ExprKind::Path(path) => {
                // Another constant.
                let res = self.resolve_value_path(path, module, None, value.span, false);
                if let crate::model::Res::Const(symbol) = res {
                    if let Some(ty) = self.consts.get(&symbol).and_then(|c| c.resolved_ty) {
                        return ty;
                    }
                    if self.consts[&symbol].ty_ast.is_some() {
                        self.resolve_const(symbol);
                        if let Some(ty) = self.consts.get(&symbol).and_then(|c| c.resolved_ty) {
                            return ty;
                        }
                    }
                }
                let _ = unit;
                self.model.types.intern(Ty::I32)
            }
            ExprKind::Unary { expr, .. } => self.infer_const_type(Some(expr), module, unit),
            ExprKind::Binary { left, right, .. } => {
                let l = self.infer_const_type(Some(left), module, unit);
                let r = self.infer_const_type(Some(right), module, unit);
                if self.model.types.is_float(l) {
                    l
                } else if self.model.types.is_float(r) {
                    r
                } else {
                    l
                }
            }
            ExprKind::Cast { ty, .. } => {
                self.resolve_type(ty, module, &GenericScope::default(), unit)
            }
            _ => {
                self.emit(
                    codes::E0230,
                    nexa_diag::Stage::Type,
                    value.span,
                    "unsupported constant expression",
                    vec![],
                    vec![],
                );
                self.model.types.intern(Ty::I32)
            }
        }
    }

    /// Folds a constant expression (literals, const paths, `+ - *`).
    pub(crate) fn fold_const(
        &mut self,
        expr: &Expr,
        module: ModuleId,
        unit: usize,
    ) -> Option<ConstValue> {
        use crate::types::parse_int_literal;
        match &expr.kind {
            ExprKind::Literal(literal) => match literal {
                Literal::Bool(b) => Some(ConstValue::Bool(*b)),
                Literal::Char(raw) => {
                    let unescaped = unescape_char(raw)?;
                    Some(ConstValue::Char(unescaped))
                }
                Literal::String(raw) => Some(ConstValue::String(unescape_string(raw))),
                Literal::Int(raw) => {
                    let (value, _) = parse_int_literal(raw)?;
                    value.ok().map(ConstValue::Int)
                }
                Literal::Float(_) | Literal::Bytes(_) => None,
            },
            ExprKind::Path(path) => {
                let res = self.resolve_value_path(path, module, None, expr.span, false);
                if let crate::model::Res::Const(symbol) = res {
                    let key = (self.model.symbols.symbol(symbol).module, expr.span.start.0);
                    let _ = key;
                    // Ensure folded.
                    if let Some(entry) = self.consts.get(&symbol).cloned() {
                        if entry.resolved_ty.is_none() {
                            self.resolve_const(symbol);
                        }
                        if let Some(value) = &entry.value_ast {
                            if let Some(folded) = self.fold_const(value, entry.module, entry.unit) {
                                return Some(folded);
                            }
                        }
                    }
                }
                None
            }
            ExprKind::Unary { op, expr: inner } => {
                let value = self.fold_const(inner, module, unit)?;
                match op {
                    nexa_ast::UnaryOp::Neg => match value {
                        ConstValue::Int(v) => Some(ConstValue::Int(-v)),
                        _ => None,
                    },
                    nexa_ast::UnaryOp::Plus => Some(value),
                    _ => None,
                }
            }
            ExprKind::Binary { op, left, right } => {
                let l = self.fold_const(left, module, unit)?;
                let r = self.fold_const(right, module, unit)?;
                match (op, l, r) {
                    (nexa_ast::BinaryOp::Add, ConstValue::Int(a), ConstValue::Int(b)) => {
                        a.checked_add(b).map(ConstValue::Int)
                    }
                    (nexa_ast::BinaryOp::Sub, ConstValue::Int(a), ConstValue::Int(b)) => {
                        a.checked_sub(b).map(ConstValue::Int)
                    }
                    (nexa_ast::BinaryOp::Mul, ConstValue::Int(a), ConstValue::Int(b)) => {
                        a.checked_mul(b).map(ConstValue::Int)
                    }
                    (nexa_ast::BinaryOp::Div, ConstValue::Int(a), ConstValue::Int(b)) => {
                        if b == 0 {
                            self.emit(
                                codes::E0230,
                                nexa_diag::Stage::Type,
                                expr.span,
                                "division by zero in constant expression",
                                vec![],
                                vec![],
                            );
                            None
                        } else {
                            a.checked_div(b).map(ConstValue::Int)
                        }
                    }
                    (nexa_ast::BinaryOp::Rem, ConstValue::Int(a), ConstValue::Int(b)) => {
                        if b == 0 {
                            None
                        } else {
                            a.checked_rem(b).map(ConstValue::Int)
                        }
                    }
                    _ => None,
                }
            }
            _ => None,
        }
    }

    /// Resolves every extern/`Fn` signature used later; placeholder.
    pub(crate) fn finish_resolution(&mut self) {
        // Flush duplicate param bindings collected during declaration.
        let duplicates = std::mem::take(&mut self.duplicate_bindings);
        flush_duplicate_bindings(self, duplicates);
    }
}

fn function_span(function: &nexa_ast::Function) -> Span {
    function.params.first().map(|p| p.span).unwrap_or_default()
}

fn const_decl_span(const_decl: &nexa_ast::ConstDecl) -> Span {
    const_decl
        .value
        .as_ref()
        .map(|v| v.span)
        .unwrap_or_default()
}

fn param_name(pattern: &nexa_ast::Pattern) -> String {
    match &pattern.kind {
        nexa_ast::PatternKind::Binding { name, .. } => name.clone(),
        _ => "_".to_string(),
    }
}

fn param_symbol(
    symbols: &SymbolTable,
    function: &nexa_ast::Function,
    pattern: &nexa_ast::Pattern,
) -> Option<SymbolId> {
    let name = param_name(pattern);
    let _ = function;
    // Parameters were declared in the function scope; find by scope later.
    let _ = (symbols, name);
    None
}

fn find_function_decl(
    items: &[Item],
    node: Option<nexa_ast::NodeId>,
    name: &str,
) -> Option<nexa_ast::Function> {
    for item in items {
        if let ItemKind::Function(function) = &item.kind {
            let matches = match node {
                Some(id) => item.id == id,
                None => function.name == name,
            };
            if matches {
                return Some(function.clone());
            }
        }
        if let ItemKind::Module(module_decl) = &item.kind {
            if let Some(body) = &module_decl.body {
                if let Some(found) = find_function_decl(body, node, name) {
                    return Some(found);
                }
            }
        }
    }
    None
}

fn unescape_char(raw: &str) -> Option<char> {
    let inner = raw.strip_prefix('\'')?.strip_suffix('\'')?;
    unescape_inner(inner).chars().next()
}

fn unescape_string(raw: &str) -> String {
    let inner = raw
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .unwrap_or(raw);
    unescape_inner(inner)
}

fn unescape_inner(inner: &str) -> String {
    let mut out = String::new();
    let mut chars = inner.chars();
    while let Some(ch) = chars.next() {
        if ch != '\\' {
            out.push(ch);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            Some('t') => out.push('\t'),
            Some('0') => out.push('\0'),
            Some('\\') => out.push('\\'),
            Some('"') => out.push('"'),
            Some('\'') => out.push('\''),
            Some('u') => {
                let hex: String = chars.by_ref().take(4).collect();
                if let Ok(code) = u32::from_str_radix(&hex, 16) {
                    if let Some(c) = char::from_u32(code) {
                        out.push(c);
                    }
                }
            }
            Some(other) => out.push(other),
            None => {}
        }
    }
    out
}
