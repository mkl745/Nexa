//! Shared semantic model: signatures, definitions, impls, and the typed
//! representation produced by analysis ([`SemanticModel`]).

use std::collections::BTreeMap;

use nexa_ast::{NodeId, ParamMode, Visibility};
use nexa_source::{FileId, Span};

use crate::symbols::{ModuleId, SymbolId, SymbolTable};
use crate::types::{DefId, InferId, ParamId, Ty, TyId, TypeInterner};

/// A declared parameter with its ownership mode and type.
#[derive(Clone, Debug, PartialEq)]
pub struct ParamDecl {
    /// Parameter name (or `self`).
    pub name: String,
    /// Ownership mode (`borrow`, `mut`, `take`).
    pub mode: ParamMode,
    /// Declared type (before mode application).
    pub ty: TyId,
    /// Symbol bound for the parameter.
    pub symbol: SymbolId,
    /// Whether this is the method receiver.
    pub receiver: bool,
}

/// A trait bound on a type (`T: Copy`, `where T: Show`).
#[derive(Clone, Debug, PartialEq)]
pub struct Bound {
    /// The constrained type (usually a generic parameter).
    pub subject: TyId,
    /// The required trait.
    pub trait_def: DefId,
    /// Additional trait generic arguments (excluding the subject).
    pub args: Vec<TyId>,
    /// Span for diagnostics.
    pub span: Span,
}

/// A function signature (free function, method, or builtin function).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FnSig {
    /// Generic parameters in declaration order.
    pub generics: Vec<ParamId>,
    /// Bounds declared on generics and where-clauses.
    pub bounds: Vec<Bound>,
    /// Parameters (receiver first when present).
    pub params: Vec<ParamDecl>,
    /// Result type; `None` means Compact inference (must be resolved before
    /// the function is called).
    pub ret: Option<TyId>,
    /// Whether the function is `async` (returns `Future<T>` to callers).
    pub is_async: bool,
}

/// Field of a struct or record variant.
#[derive(Clone, Debug, PartialEq)]
pub struct FieldInfo {
    /// Field name.
    pub name: String,
    /// Field type.
    pub ty: TyId,
    /// Visibility (private by default).
    pub visibility: Visibility,
    /// Declaration span.
    pub span: Span,
}

/// Enum variant definition.
#[derive(Clone, Debug, PartialEq)]
pub struct VariantInfo {
    /// Variant name.
    pub name: String,
    /// Tuple payload types.
    pub tuple: Vec<TyId>,
    /// Record payload fields.
    pub record: Vec<FieldInfo>,
    /// Declaration span.
    pub span: Span,
}

/// Kind of a nominal definition.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NominalKind {
    /// Struct.
    Struct,
    /// Enum.
    Enum,
}

/// Full definition of a nominal type (user or builtin).
#[derive(Clone, Debug, PartialEq)]
pub struct DefInfo {
    /// Nominal identity.
    pub def: DefId,
    /// Declared name.
    pub name: String,
    /// Defining module (builtin types use a dedicated pseudo-module).
    pub module: ModuleId,
    /// Kind.
    pub kind: NominalKind,
    /// Generic parameters.
    pub generics: Vec<ParamId>,
    /// Bounds from generics/where-clauses.
    pub bounds: Vec<Bound>,
    /// Struct fields (empty for enums).
    pub fields: Vec<FieldInfo>,
    /// Enum variants (empty for structs).
    pub variants: Vec<VariantInfo>,
    /// `#[derive(Copy)]` present (user types only).
    pub derive_copy: bool,
    /// `#[derive(Clone)]` present (user types only).
    pub derive_clone: bool,
    /// `#[repr(C)]` present.
    pub repr_c: bool,
    /// Builtin opaque library type (no visible variants/fields).
    pub opaque: bool,
    /// Declaration span.
    pub span: Span,
    /// Visibility of the declaration.
    pub visibility: Visibility,
}

impl DefInfo {
    /// Looks up a field by name.
    pub fn field(&self, name: &str) -> Option<&FieldInfo> {
        self.fields.iter().find(|f| f.name == name)
    }

    /// Looks up a variant by name.
    pub fn variant(&self, name: &str) -> Option<(usize, &VariantInfo)> {
        self.variants
            .iter()
            .enumerate()
            .find(|(_, v)| v.name == name)
    }
}

/// A trait declaration.
#[derive(Clone, Debug, PartialEq)]
pub struct TraitInfo {
    /// Trait identity.
    pub def: DefId,
    /// Declared name.
    pub name: String,
    /// Defining module.
    pub module: ModuleId,
    /// Generic parameters.
    pub generics: Vec<ParamId>,
    /// Bounds.
    pub bounds: Vec<Bound>,
    /// Required methods in declaration order (name, signature).
    pub methods: Vec<(String, FnSig, Span)>,
    /// Associated constants in declaration order (name, type).
    pub assoc_consts: Vec<(String, TyId, Span)>,
    /// Declaration span.
    pub span: Span,
    /// Visibility.
    pub visibility: Visibility,
}

/// An `impl` block (inherent or trait).
#[derive(Clone, Debug, PartialEq)]
pub struct ImplInfo {
    /// Sequential identity.
    pub id: u32,
    /// Implemented trait and its generic arguments, when present.
    pub trait_ref: Option<(DefId, Vec<TyId>)>,
    /// The self type.
    pub self_ty: TyId,
    /// Impl-level generics.
    pub generics: Vec<ParamId>,
    /// Impl-level bounds.
    pub bounds: Vec<Bound>,
    /// Methods by name (symbol, signature).
    pub methods: BTreeMap<String, (SymbolId, FnSig, Span)>,
    /// Associated constants by name (symbol, type).
    pub assoc_consts: BTreeMap<String, (SymbolId, TyId, Span)>,
    /// Module the impl is declared in.
    pub module: ModuleId,
    /// Declaration span.
    pub span: Span,
    /// Whether this is a builtin library impl.
    pub builtin: bool,
}

/// Resolution of one expression path (keyed by `(FileId, NodeId)`).
#[derive(Clone, Debug, PartialEq)]
pub enum Res {
    /// A local binding, parameter, or pattern binding.
    Local(SymbolId),
    /// A free function.
    Function(SymbolId),
    /// A foreign function.
    ExternFunction(SymbolId),
    /// A constant.
    Const(SymbolId),
    /// A struct type used as a value constructor is not supported; structs in
    /// expression paths resolve here only for `Type::assoc` paths.
    Struct(DefId),
    /// An enum type (path prefix for variants / assoc items).
    Enum(DefId),
    /// A type alias.
    TypeAlias(SymbolId),
    /// A trait (path prefix for associated items).
    Trait(DefId),
    /// A module (path prefix).
    Module(ModuleId),
    /// A user enum variant: `(enum def, variant index)`.
    Variant(DefId, usize),
    /// A builtin enum variant (`Some`, `None`, `Ok`, `Err`).
    BuiltinVariant(DefId, usize),
    /// A builtin type used as a path prefix (`String`, `Vec`, ...).
    BuiltinType(Ty),
    /// An associated function resolved through an impl.
    AssocFn {
        /// The impl providing the method.
        impl_id: u32,
        /// Method name.
        name: String,
    },
    /// An associated constant resolved through an impl.
    AssocConst {
        /// The impl providing the constant.
        impl_id: u32,
        /// Constant name.
        name: String,
    },
    /// An unresolved path (diagnostic already emitted).
    Error,
}

/// A place: a root binding plus a chain of field projections.
#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct Place {
    /// Root binding.
    pub root: SymbolId,
    /// Field projections (index projections are folded into the root with a
    /// marker field name of `[]`).
    pub fields: Vec<String>,
}

impl Place {
    /// A bare local place.
    pub fn local(root: SymbolId) -> Self {
        Self {
            root,
            fields: Vec::new(),
        }
    }

    /// Whether `self` is a prefix of (or equal to) `other`.
    pub fn is_prefix_of(&self, other: &Place) -> bool {
        self.root == other.root && other.fields.starts_with(&self.fields)
    }

    /// Whether two places may overlap (prefix relation or index marker).
    pub fn overlaps(&self, other: &Place) -> bool {
        if self.root != other.root {
            return false;
        }
        if self.is_prefix_of(other) || other.is_prefix_of(self) {
            return true;
        }
        // Index projections are conservatively overlapping (MEMORY_MODEL §2).
        let self_index = self.fields.contains(&"[]".to_string());
        let other_index = other.fields.contains(&"[]".to_string());
        self_index || other_index
    }

    /// Renders the place for diagnostics.
    pub fn display(&self) -> String {
        let mut out = String::new();
        for (i, field) in self.fields.iter().enumerate() {
            if i == 0 {
                out.push_str(&format!("{}.{}", symbols_name_placeholder(), field));
            } else {
                out.push_str(&format!(".{field}"));
            }
        }
        out
    }
}

// Small indirection so `Place::display` stays testable without the symbol
// table; the checker overrides rendering with real names when available.
fn symbols_name_placeholder() -> &'static str {
    "_"
}

/// Recorded move of a place during type checking.
#[derive(Clone, Debug, PartialEq)]
pub struct MoveRecord {
    /// Owning function.
    pub function: SymbolId,
    /// Source span of the move.
    pub span: Span,
    /// The moved place.
    pub place: Place,
}

/// Recorded borrow of a place during type checking.
#[derive(Clone, Debug, PartialEq)]
pub struct BorrowRecord {
    /// Owning function.
    pub function: SymbolId,
    /// Source span of the borrow.
    pub span: Span,
    /// The borrowed place.
    pub place: Place,
    /// Whether the borrow is exclusive (`mut`).
    pub mutable: bool,
    /// Binding that holds the borrow beyond the statement, if any.
    pub holder: Option<SymbolId>,
    /// Statement index where the borrow is created.
    pub stmt: u32,
}

/// Recorded access (read or write) of a place.
#[derive(Clone, Debug, PartialEq)]
pub struct AccessRecord {
    /// Owning function.
    pub function: SymbolId,
    /// Source span.
    pub span: Span,
    /// The accessed place.
    pub place: Place,
    /// Access kind.
    pub kind: AccessKind,
    /// Statement index.
    pub stmt: u32,
}

/// Kind of place access.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AccessKind {
    /// Read of the value (use).
    Read,
    /// Write through assignment or compound assignment.
    Write,
    /// Shared borrow creation.
    BorrowShared,
    /// Exclusive borrow creation.
    BorrowMut,
    /// Move of the value.
    Move,
}

/// Recorded `.await` expression.
#[derive(Clone, Debug, PartialEq)]
pub struct AwaitRecord {
    /// Owning function.
    pub function: SymbolId,
    /// Source span.
    pub span: Span,
    /// Statement index.
    pub stmt: u32,
    /// Whether the await occurs in an async context (always true when
    /// recorded; `E0601` is emitted at type-check time instead).
    pub in_async: bool,
}

/// Per-function analysis output.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FnAnalysis {
    /// The resolved signature.
    pub sig: FnSig,
    /// Statement-scoped records, in evaluation order.
    pub moves: Vec<MoveRecord>,
    /// Borrow records.
    pub borrows: Vec<BorrowRecord>,
    /// Access records.
    pub accesses: Vec<AccessRecord>,
    /// Await records.
    pub awaits: Vec<AwaitRecord>,
    /// View-typed locals and their borrow origins.
    pub view_origins: BTreeMap<SymbolId, Place>,
    /// Local binding types (params and let bindings).
    pub local_types: BTreeMap<SymbolId, TyId>,
    /// Locals declared mutable.
    pub mutable: BTreeMap<SymbolId, bool>,
    /// Return expression origins for view-returning functions:
    /// `None` = not recorded, `Some(None)` = temp/static, `Some(Some(p))` =
    /// rooted at place `p`, `Some(Some(None))`-style ambiguity encoded as
    /// `ret_origin: Option<RetOrigin>`.
    pub ret_origin: Option<RetOrigin>,
}

/// Origin of a returned view (for elision checks).
#[derive(Clone, Debug, PartialEq)]
pub enum RetOrigin {
    /// No borrow root (constructed/static value).
    None,
    /// Rooted at a single place.
    Place(Place),
    /// Ambiguous: two different roots (E0411).
    Ambiguous(Span, Span),
}

/// One declared property of a UI component, with its normalized semantic
/// type (9A.1.3 Step 1: `apply_mode(mode, ty)` — never compare `PropParam.ty`
/// structurally between Compact and Pro).
#[derive(Clone, Debug, PartialEq)]
pub struct ComponentPropInfo {
    /// Property name.
    pub name: String,
    /// Ownership mode (`borrow` or `take`).
    pub mode: ParamMode,
    /// Semantic property type: `apply_mode(mode, resolved ty)` with
    /// reference normalization applied by interning.
    pub ty: TyId,
    /// Declaration span.
    pub span: Span,
}

/// Registered UI component (user or builtin): the side table of §9.1/§9.6
/// (`ComponentInfo`) keyed by its function symbol.
#[derive(Clone, Debug, PartialEq)]
pub struct ComponentInfo {
    /// Declaring symbol (a function symbol flagged as a component).
    pub symbol: SymbolId,
    /// Declaring module.
    pub module: ModuleId,
    /// Component name.
    pub name: String,
    /// Visibility from `Item.visibility`.
    pub visibility: Visibility,
    /// Generic parameters.
    pub generics: Vec<ParamId>,
    /// Trait bounds on the generic parameters (checked at element sites).
    pub bounds: Vec<Bound>,
    /// Properties with normalized semantic types (empty for builtins until
    /// signature resolution fills them).
    pub props: Vec<ComponentPropInfo>,
    /// Index of the `children` property, if declared (`take children:
    /// Vec<ui::Node>` — validated by E1013 at declaration).
    pub children_index: Option<usize>,
    /// State slots `(name, owned type)` filled during the type pass.
    pub slots: Vec<(String, TyId)>,
    /// Lifecycle hooks declared (kinds, source order; duplicates rejected
    /// with E1016).
    pub hooks: Vec<nexa_ast::HookKind>,
    /// Whether this is a compiler builtin element (§4.7).
    pub builtin: bool,
    /// AST declaration (`None` for builtins).
    pub decl: Option<nexa_ast::ComponentDecl>,
}

/// The typed semantic representation of one analyzed package.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SemanticModel {
    /// Symbols, scopes, and modules.
    pub symbols: SymbolTable,
    /// Interned types.
    pub types: TypeInterner,
    /// Nominal definitions (user and builtin).
    pub defs: BTreeMap<DefId, DefInfo>,
    /// Trait definitions.
    pub traits: BTreeMap<DefId, TraitInfo>,
    /// Impl blocks (user and builtin).
    pub impls: Vec<ImplInfo>,
    /// Expression/path resolutions keyed by `(FileId, NodeId)`.
    pub resolutions: BTreeMap<(FileId, NodeId), Res>,
    /// Expression types keyed by `(FileId, NodeId)`.
    pub expr_types: BTreeMap<(FileId, NodeId), TyId>,
    /// Pattern types keyed by `(FileId, start, end)`.
    pub pattern_types: BTreeMap<(FileId, u32, u32), TyId>,
    /// Per-function analysis output.
    pub functions: BTreeMap<SymbolId, FnAnalysis>,
    /// Function signatures by symbol (including bodiless trait methods).
    pub signatures: BTreeMap<SymbolId, FnSig>,
    /// Deterministic module checking order (topological by imports).
    pub module_order: Vec<ModuleId>,
    /// Constant values folded at compile time (`(FileId, start)` key).
    pub const_values: BTreeMap<(FileId, u32), ConstValue>,
    /// Ids of functions whose return type was inferred (Compact omission).
    pub inferred_returns: Vec<SymbolId>,
    /// Resolved target of every call expression (keyed by `(FileId, NodeId)`).
    pub call_resolutions: BTreeMap<(FileId, NodeId), CallTarget>,
    /// Resolved `From::from` symbol for `Result` `?` error conversions (keyed by `(FileId, NodeId)`).
    pub try_from_conversions: BTreeMap<(FileId, NodeId), SymbolId>,
    /// Binding symbol created/assigned for a pattern (`(FileId, start, end)`).
    pub pattern_bindings: BTreeMap<(FileId, u32, u32), SymbolId>,
    /// Binding symbol created for shorthand struct pattern fields (`(FileId, start, end, field)`).
    pub pattern_field_bindings: BTreeMap<(FileId, u32, u32, String), SymbolId>,
    /// Nominal definition (and optional variant index) resolved for a pattern (`(FileId, start, end)`).
    pub pattern_resolutions: BTreeMap<(FileId, u32, u32), (DefId, Option<usize>)>,
    /// Folded values of local constants keyed by `SymbolId`.
    pub local_const_values: BTreeMap<SymbolId, ConstValue>,
    /// UI components (9A.1.3) keyed by their function symbol.
    pub components: BTreeMap<SymbolId, ComponentInfo>,
}

/// The resolved callee of an `ExprKind::Call` expression.
#[derive(Clone, Debug, PartialEq)]
pub enum CallTarget {
    /// Direct user or builtin function symbol with instantiated generic arguments.
    Function {
        symbol: SymbolId,
        substs: BTreeMap<ParamId, TyId>,
    },
    /// Foreign `extern` function call.
    ExternFunction { symbol: SymbolId },
    /// Builtin associated function (`String::from`, `Vec::new`, `I32::try_from`).
    BuiltinAssoc {
        owner: String,
        name: String,
        substs: BTreeMap<ParamId, TyId>,
    },
    /// Builtin method on a receiver (`String::push_str`, `Vec::push`, `Option::is_some`).
    BuiltinMethod {
        owner: String,
        name: String,
        receiver_mode: ParamMode,
        substs: BTreeMap<ParamId, TyId>,
    },
    /// User inherent or concrete trait-impl method.
    UserMethod {
        symbol: SymbolId,
        receiver_mode: ParamMode,
        substs: BTreeMap<ParamId, TyId>,
    },
    /// Trait method invoked on a generic type parameter (`T: Show`).
    TraitMethod {
        trait_def: DefId,
        method: String,
        subject: TyId,
        receiver_mode: ParamMode,
        substs: BTreeMap<ParamId, TyId>,
    },
    /// Enum tuple variant constructor (`Some(x)`, `Color::Rgb(r, g, b)`).
    Variant {
        def: DefId,
        index: usize,
        args: Vec<TyId>,
    },
    /// Indirect call through a closure or function pointer value.
    Indirect,
}

/// A folded compile-time constant.
#[derive(Clone, Debug, PartialEq)]
pub enum ConstValue {
    /// Integer value (i128; unsigned literals above i128 stored via u128).
    Int(i128),
    /// Boolean value.
    Bool(bool),
    /// Character value.
    Char(char),
    /// String value.
    String(String),
}

impl SemanticModel {
    /// Resolves an expression path recorded during checking.
    pub fn resolution(&self, file: FileId, node: NodeId) -> Option<&Res> {
        self.resolutions.get(&(file, node))
    }

    /// Returns the interned type of an expression.
    pub fn expr_type(&self, file: FileId, node: NodeId) -> Option<TyId> {
        self.expr_types.get(&(file, node)).copied()
    }
}

/// Input unit for analysis: one parsed file with its module path.
#[derive(Clone, Debug)]
pub struct SourceUnit {
    /// File identity in the [`nexa_source::SourceMap`].
    pub file: FileId,
    /// Module path from the package root (empty for the root module).
    pub module_path: Vec<String>,
    /// Parsed program.
    pub program: nexa_ast::Program,
}

/// Helper: fresh inference variable used by checking (kept here so the
/// checker can name it uniformly).
pub fn fresh(interner: &mut TypeInterner) -> TyId {
    interner.fresh_infer()
}

/// Helper: integer inference variable.
pub fn fresh_int(interner: &mut TypeInterner) -> TyId {
    interner.fresh_int_infer()
}

/// Helper: float inference variable.
pub fn fresh_float(interner: &mut TypeInterner) -> TyId {
    interner.fresh_float_infer()
}

/// Unused-but-typechecked placeholder to keep `InferId` imported.
#[allow(dead_code)]
fn _infer_id(_: InferId) {}

/// Unused-but-typechecked placeholder to keep `Ty` imported.
#[allow(dead_code)]
fn _ty(_: &Ty) {}
