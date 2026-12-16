//! Symbol identities, scopes, modules, and name lookup.
//!
//! Every declaration, import, parameter, and local binding receives a stable
//! [`SymbolId`] unique within one analysis run. Name resolution compares
//! symbol identities, never source-name strings, once a lookup has succeeded.
//! Strings are only used as namespace keys while searching a scope.

use std::collections::BTreeMap;

use nexa_ast::{NodeId, Visibility};
use nexa_source::{FileId, Span};

/// Stable identity of a declared symbol (module item, import, param, local).
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct SymbolId(pub u32);

/// Stable identity of a module (one per source file root and per inline `mod`).
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct ModuleId(pub u32);

/// Identity of a lexical scope chain entry.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct ScopeId(pub u32);

/// What a symbol denotes.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SymbolKind {
    /// A module (file root, external `mod`, or inline `mod`).
    Module(ModuleId),
    /// A function or associated function.
    Function,
    /// A struct declaration.
    Struct,
    /// An enum declaration.
    Enum,
    /// A trait declaration.
    Trait,
    /// A type alias declaration.
    TypeAlias,
    /// A `const` declaration (top level, associated, or local).
    Const,
    /// A foreign function declared in an `extern` block.
    ExternFunction,
    /// An `use` import bound to a target symbol or module.
    Import { target: ImportTarget },
    /// A function/impl/trait parameter.
    Param { mutable: bool },
    /// A `let`-bound local (or pattern binding).
    Local { mutable: bool },
}

/// What an import points at.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ImportTarget {
    /// Another symbol.
    Symbol(SymbolId),
    /// A module.
    Module(ModuleId),
}

/// A declared symbol with source attribution.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Symbol {
    /// Identity.
    pub id: SymbolId,
    /// Declared name (namespace key).
    pub name: String,
    /// Symbol kind.
    pub kind: SymbolKind,
    /// Module that owns the declaration.
    pub module: ModuleId,
    /// Visibility of the declaration.
    pub visibility: Visibility,
    /// Span of the declaration (name span where available).
    pub span: Span,
    /// AST node the symbol was declared from, when applicable.
    pub node: Option<NodeId>,
}

/// Kind of a lexical scope.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ScopeKind {
    /// Function body scope (holds parameters).
    Function,
    /// Nested block scope.
    Block,
    /// Pattern-binding scope (arms, `let` patterns).
    Pattern,
    /// Closure body scope.
    Closure,
}

/// One entry in the scope chain.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Scope {
    /// Enclosing scope.
    pub parent: Option<ScopeId>,
    /// Scope kind.
    pub kind: ScopeKind,
    /// Bindings introduced directly in this scope, in declaration order.
    pub bindings: BTreeMap<String, SymbolId>,
}

/// One module: a file root or an inline `mod` body.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ModuleInfo {
    /// Identity.
    pub id: ModuleId,
    /// Module path from the package root (empty for the root module).
    pub path: Vec<String>,
    /// File that declares this module.
    pub file: FileId,
    /// Parent module (None for file roots).
    pub parent: Option<ModuleId>,
    /// Item namespace (functions, types, consts, child modules, extern fns).
    pub items: BTreeMap<String, SymbolId>,
    /// Explicit `use` imports by local name.
    pub imports: BTreeMap<String, SymbolId>,
    /// Child modules by name (inline and external).
    pub children: BTreeMap<String, ModuleId>,
    /// Visibility of the `mod` declaration itself.
    pub visibility: Visibility,
    /// Modules referenced by `use`/`mod` declarations (dependency ordering).
    pub deps: Vec<ModuleId>,
    /// Whether this module was declared inline inside another module.
    pub inline: bool,
    /// Declaration span (for diagnostics).
    pub span: Span,
}

/// All symbols, scopes, and modules created during one analysis.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct SymbolTable {
    symbols: Vec<Symbol>,
    scopes: Vec<Scope>,
    modules: Vec<ModuleInfo>,
}

impl SymbolTable {
    /// Creates an empty table.
    pub const fn new() -> Self {
        Self {
            symbols: Vec::new(),
            scopes: Vec::new(),
            modules: Vec::new(),
        }
    }

    /// Registers a module and returns its identity.
    pub fn add_module(
        &mut self,
        path: Vec<String>,
        file: FileId,
        parent: Option<ModuleId>,
        inline: bool,
        visibility: Visibility,
        span: Span,
    ) -> ModuleId {
        let id = ModuleId(self.modules.len() as u32);
        self.modules.push(ModuleInfo {
            id,
            path,
            file,
            parent,
            items: BTreeMap::new(),
            imports: BTreeMap::new(),
            children: BTreeMap::new(),
            deps: Vec::new(),
            visibility,
            inline,
            span,
        });
        id
    }

    /// Borrows a module.
    pub fn module(&self, id: ModuleId) -> &ModuleInfo {
        &self.modules[id.0 as usize]
    }

    /// Mutably borrows a module.
    pub fn module_mut(&mut self, id: ModuleId) -> &mut ModuleInfo {
        &mut self.modules[id.0 as usize]
    }

    /// All modules in creation order.
    pub fn modules(&self) -> &[ModuleInfo] {
        &self.modules
    }

    /// Declares a symbol in a module's item namespace.
    ///
    /// Returns `false` when the name is already declared in the same module
    /// (duplicate declaration; the caller emits `E0102`).
    pub fn declare_item(&mut self, module: ModuleId, symbol: Symbol) -> Option<SymbolId> {
        let name = symbol.name.clone();
        let slot = &mut self.modules[module.0 as usize];
        if slot.items.contains_key(&name) {
            return None;
        }
        let id = symbol.id;
        slot.items.insert(name, symbol.id);
        self.symbols.push(symbol);
        Some(id)
    }

    /// Declares an import in a module's import namespace.
    ///
    /// Returns `false` when the local name is already imported (duplicate
    /// import; the caller emits `E0102` unless both resolve identically).
    pub fn declare_import(&mut self, module: ModuleId, symbol: Symbol) -> Option<SymbolId> {
        let name = symbol.name.clone();
        let slot = &mut self.modules[module.0 as usize];
        if slot.imports.contains_key(&name) {
            return None;
        }
        let id = symbol.id;
        slot.imports.insert(name, id);
        self.symbols.push(symbol);
        Some(id)
    }

    /// Registers a child module link.
    pub fn add_child(&mut self, parent: ModuleId, name: &str, child: ModuleId) {
        self.modules[parent.0 as usize]
            .children
            .insert(name.to_string(), child);
    }

    /// Records a dependency edge for deterministic ordering.
    pub fn add_dep(&mut self, module: ModuleId, dep: ModuleId) {
        let slot = &mut self.modules[module.0 as usize];
        if !slot.deps.contains(&dep) && dep != module {
            slot.deps.push(dep);
        }
    }

    /// Registers a symbol that failed namespace declaration (duplicate) so
    /// its identity remains usable for downstream analysis without being
    /// reachable through lookup.
    pub fn force_symbol(&mut self, symbol: Symbol) -> SymbolId {
        let id = symbol.id;
        debug_assert_eq!(id, SymbolId(self.symbols.len() as u32));
        self.symbols.push(symbol);
        id
    }

    /// Borrows a symbol by identity.
    pub fn symbol(&self, id: SymbolId) -> &Symbol {
        &self.symbols[id.0 as usize]
    }

    /// All symbols in declaration order.
    pub fn symbols(&self) -> &[Symbol] {
        &self.symbols
    }

    /// Creates a scope; `parent` chains it into the lexical hierarchy.
    pub fn new_scope(&mut self, parent: Option<ScopeId>, kind: ScopeKind) -> ScopeId {
        let id = ScopeId(self.scopes.len() as u32);
        self.scopes.push(Scope {
            parent,
            kind,
            bindings: BTreeMap::new(),
        });
        id
    }

    /// Declares a binding in a scope.
    ///
    /// Returns `None` when the same name is already bound in *this* scope
    /// (same-scope duplicate; caller emits `E0102`). Shadowing an outer
    /// binding is allowed and returns the new identity.
    pub fn declare_binding(&mut self, scope: ScopeId, symbol: Symbol) -> Option<SymbolId> {
        let name = symbol.name.clone();
        let slot = &mut self.scopes[scope.0 as usize];
        if slot.bindings.contains_key(&name) {
            return None;
        }
        let id = symbol.id;
        slot.bindings.insert(name, id);
        self.symbols.push(symbol);
        Some(id)
    }

    /// Looks a name up through the scope chain (innermost first).
    pub fn lookup_scope(&self, scope: ScopeId, name: &str) -> Option<SymbolId> {
        let mut current = Some(scope);
        while let Some(id) = current {
            if let Some(found) = self.scopes[id.0 as usize].bindings.get(name) {
                return Some(*found);
            }
            current = self.scopes[id.0 as usize].parent;
        }
        None
    }

    /// All scopes, for debugging and tooling.
    pub fn scopes(&self) -> &[Scope] {
        &self.scopes
    }

    /// Resolves a name against a module's item namespace, then its imports.
    pub fn lookup_module(&self, module: ModuleId, name: &str) -> Option<SymbolId> {
        let slot = &self.modules[module.0 as usize];
        slot.items
            .get(name)
            .or_else(|| slot.imports.get(name))
            .copied()
    }

    /// Resolves a name against a module's item namespace only.
    pub fn lookup_module_item(&self, module: ModuleId, name: &str) -> Option<SymbolId> {
        self.modules[module.0 as usize].items.get(name).copied()
    }

    /// Resolves a name against a module's imports only.
    pub fn lookup_module_import(&self, module: ModuleId, name: &str) -> Option<SymbolId> {
        self.modules[module.0 as usize].imports.get(name).copied()
    }

    /// Walks up the module chain (current module first, then ancestors),
    /// applying the documented precedence: items before imports at each
    /// level, current module before enclosing modules, before prelude.
    pub fn lookup_in_module_chain(&self, module: ModuleId, name: &str) -> Option<SymbolId> {
        let mut current = Some(module);
        while let Some(id) = current {
            if let Some(found) = self.lookup_module_item(id, name) {
                return Some(found);
            }
            current = self.modules[id.0 as usize].parent;
        }
        let mut current = Some(module);
        while let Some(id) = current {
            if let Some(found) = self.lookup_module_import(id, name) {
                return Some(found);
            }
            current = self.modules[id.0 as usize].parent;
        }
        None
    }

    /// Whether `symbol` is visible from module `from`, per `MODULE_SYSTEM.md`.
    ///
    /// Rules: an item is always visible inside its defining module; a private
    /// item is visible nowhere else; a public item additionally requires every
    /// non-root module on its defining path to be reachable from `from`, where
    /// a private module is reachable exactly from its parent's subtree.
    pub fn is_visible(&self, symbol: SymbolId, from: ModuleId) -> bool {
        let sym = self.symbol(symbol);
        if sym.module == from {
            return true;
        }
        if sym.visibility != Visibility::Public {
            return false;
        }
        let mut chain = Vec::new();
        let mut cursor = Some(sym.module);
        while let Some(id) = cursor {
            chain.push(id);
            cursor = self.module(id).parent;
        }
        chain.reverse(); // root .. defining module
        let from_path = self.module_path(from);
        for id in chain {
            let info = self.module(id);
            let Some(parent) = info.parent else {
                continue; // file root: package-visible
            };
            if info.visibility == Visibility::Public {
                continue;
            }
            // Private module: accessible only inside the parent's subtree.
            let parent_path = self.module_path(parent);
            if from_path.len() < parent_path.len()
                || from_path[..parent_path.len()] != parent_path[..]
            {
                return false;
            }
        }
        true
    }

    /// Whether a module is reachable from `from` (same rules as items, where
    /// the module's own visibility governs its declaration).
    pub fn module_visible(&self, module: ModuleId, from: ModuleId) -> bool {
        if module == from {
            return true;
        }
        let mut chain = Vec::new();
        let mut cursor = Some(module);
        while let Some(id) = cursor {
            chain.push(id);
            cursor = self.module(id).parent;
        }
        chain.reverse();
        let from_path = self.module_path(from);
        for id in chain {
            let info = self.module(id);
            let Some(parent) = info.parent else {
                continue;
            };
            if info.visibility == Visibility::Public {
                continue;
            }
            let parent_path = self.module_path(parent);
            if from_path.len() < parent_path.len()
                || from_path[..parent_path.len()] != parent_path[..]
            {
                return false;
            }
        }
        true
    }

    /// The module path (from package root) of a module.
    pub fn module_path(&self, id: ModuleId) -> &[String] {
        &self.modules[id.0 as usize].path
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nexa_source::Span;

    fn dummy_symbol(name: &str, module: ModuleId, vis: Visibility) -> Symbol {
        Symbol {
            id: SymbolId(0),
            name: name.to_string(),
            kind: SymbolKind::Function,
            module,
            visibility: vis,
            span: Span::point(FileId(0), 0),
            node: None,
        }
    }

    #[test]
    fn shadowing_in_nested_scope_is_allowed_but_same_scope_duplicates_fail() {
        let mut table = SymbolTable::new();
        let module = table.add_module(
            vec![],
            FileId(0),
            None,
            false,
            Visibility::Public,
            Span::point(FileId(0), 0),
        );
        let outer = table.new_scope(None, ScopeKind::Function);
        let mut first = dummy_symbol("x", module, Visibility::Private);
        first.id = SymbolId(0);
        assert!(table.declare_binding(outer, first).is_some());
        let mut duplicate = dummy_symbol("x", module, Visibility::Private);
        duplicate.id = SymbolId(1);
        assert!(table.declare_binding(outer, duplicate).is_none());
        let inner = table.new_scope(Some(outer), ScopeKind::Block);
        let mut shadow = dummy_symbol("x", module, Visibility::Private);
        shadow.id = SymbolId(2);
        assert!(table.declare_binding(inner, shadow).is_some());
        assert_eq!(table.lookup_scope(inner, "x"), Some(SymbolId(2)));
        assert_eq!(table.lookup_scope(outer, "x"), Some(SymbolId(0)));
    }

    #[test]
    fn lookup_precedence_finds_items_before_imports() {
        let mut table = SymbolTable::new();
        let module = table.add_module(
            vec![],
            FileId(0),
            None,
            false,
            Visibility::Public,
            Span::point(FileId(0), 0),
        );
        let item = dummy_symbol("sum", module, Visibility::Public);
        let item_id = table.declare_item(module, item).unwrap();
        // A colliding import may be declared (separate namespaces), but item
        // lookup must keep returning the item: MODULE_SYSTEM precedence.
        let mut import = dummy_symbol("sum", module, Visibility::Private);
        import.id = SymbolId(table.symbols().len() as u32);
        import.kind = SymbolKind::Import {
            target: ImportTarget::Symbol(SymbolId(999)),
        };
        let import_id = table.declare_import(module, import).unwrap();
        assert_ne!(item_id, import_id);
        assert_eq!(table.lookup_module(module, "sum"), Some(item_id));
        assert_eq!(table.lookup_module_import(module, "sum"), Some(import_id));
    }
}
