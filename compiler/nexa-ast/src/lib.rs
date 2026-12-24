//! Surface-neutral abstract syntax tree for Compact and Pro.
//!
//! Every owned syntax node carries a source span and a deterministic `NodeId`.
//! Recovered nodes are explicit `Error` variants; consumers must inspect
//! [`Program::recovered`] before treating a tree as a valid program.

use std::fmt;

use nexa_source::{FileId, Span};

/// Stable per-parse node identity.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct NodeId(pub u32);

/// Syntax surface selected by the parser/formatter.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Surface {
    /// Inference-friendly syntax with optional separators/return annotations.
    Compact,
    /// Explicit syntax with required return and binding annotations.
    Pro,
    /// Accept both surface-specific conveniences.
    Mixed,
}

impl Surface {
    /// Whether omitted semicolons are accepted in statement lists.
    pub const fn compact(self) -> bool {
        matches!(self, Self::Compact | Self::Mixed)
    }

    /// Whether Pro's explicit declaration requirements are enforced.
    pub const fn pro(self) -> bool {
        matches!(self, Self::Pro)
    }
}

/// Visibility modifier.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Visibility {
    /// Private by default.
    Private,
    /// Public API item/field.
    Public,
}

/// Whole source-file AST.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Program {
    /// Span covering all parsed source bytes.
    pub span: Span,
    /// Top-level items in source order.
    pub items: Vec<Item>,
    /// True when one or more error nodes or diagnostics were produced.
    pub recovered: bool,
}

impl Program {
    /// Creates an empty program.
    pub fn empty(file: FileId, end: u32) -> Self {
        Self {
            span: Span::new(file, 0, end),
            items: Vec::new(),
            recovered: false,
        }
    }
}

/// Top-level or nested declaration.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Item {
    /// Node identity.
    pub id: NodeId,
    /// Full source span.
    pub span: Span,
    /// Attributes preceding the declaration.
    pub attributes: Vec<Attribute>,
    /// Visibility.
    pub visibility: Visibility,
    /// Declaration kind.
    pub kind: ItemKind,
}

/// Declaration kinds in the Core grammar.
// Hygiene F-04 (clippy::large_enum_variant): the payload variants (e.g.
// `Component(ComponentDecl)`) dwarf the nullary variants. Boxing them
// (`Component(Box<ComponentDecl>)`) is the preferred long-term fix but requires
// coordinated `Box::new`/pattern edits at every construction and match site —
// which live in the FROZEN nexa-parser / nexa-sema / nexa-hir crates
// (~14 sites in parser, 6 in sema, 14 in hir, plus frozen tests). Under the
// freeze (Rule 1) this documented allow is the sanctioned fallback; it changes
// no AST semantics. Carry-over debt F-04b: box these payloads (ItemKind,
// ComponentBody, ViewEntry, ViewNode) when the freeze lifts.
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ItemKind {
    /// Function declaration.
    Function(Function),
    /// Struct declaration.
    Struct(StructDecl),
    /// Enum declaration.
    Enum(EnumDecl),
    /// Trait declaration.
    Trait(TraitDecl),
    /// Impl block.
    Impl(ImplDecl),
    /// Type alias.
    TypeAlias(TypeAlias),
    /// Constant declaration.
    Const(ConstDecl),
    /// Module declaration.
    Module(ModuleDecl),
    /// Import declaration.
    Use(UseDecl),
    /// Foreign ABI block.
    Extern(ExternBlock),
    /// UI component declaration (Phase 09).
    Component(ComponentDecl),
    /// Explicit parser recovery node.
    Error,
}

/// Attribute syntax retained structurally.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Attribute {
    /// Attribute span.
    pub span: Span,
    /// Qualified attribute name.
    pub path: Path,
    /// Raw, structured arguments. Values are source spellings.
    pub arguments: Vec<AttributeArgument>,
}

/// Attribute argument.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AttributeArgument {
    /// Argument name/path.
    pub path: Path,
    /// Optional value or nested argument list.
    pub value: Option<AttributeValue>,
}

/// Attribute value.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum AttributeValue {
    /// Name/path spelling.
    Name(String),
    /// String literal spelling.
    String(String),
    /// Integer literal spelling.
    Int(String),
    /// Boolean value.
    Bool(bool),
    /// Nested arguments.
    Nested(Vec<AttributeArgument>),
}

/// Function declaration.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Function {
    /// Attributes attached to a trait/impl member; top-level attributes live on [`Item`].
    pub attributes: Vec<Attribute>,
    /// Visibility attached to a trait/impl member; top-level visibility lives on [`Item`].
    pub visibility: Visibility,
    /// Async modifier.
    pub is_async: bool,
    /// Function name.
    pub name: String,
    /// Generic parameters.
    pub generics: Vec<GenericParam>,
    /// Parameters.
    pub params: Vec<Param>,
    /// Optional result type (Compact inference may omit it).
    pub return_type: Option<Type>,
    /// Optional where predicates.
    pub where_clause: Vec<WherePredicate>,
    /// Body; `None` is used for signatures in traits.
    pub body: Option<FunctionBody>,
}

/// Function body notation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum FunctionBody {
    /// Braced block body.
    Block(Block),
    /// Compact expression body after `=`.
    Expression(Expr),
}

/// Parameter declaration.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Param {
    /// Parameter span.
    pub span: Span,
    /// Ownership mode.
    pub mode: ParamMode,
    /// Pattern bound by the parameter.
    pub pattern: Pattern,
    /// Explicit parameter type.
    pub ty: Type,
    /// Whether this is a receiver (`self`).
    pub receiver: bool,
}

/// Ownership mode syntax.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum ParamMode {
    /// Shared borrow; the default mode.
    Borrow,
    /// Exclusive mutable borrow.
    Mut,
    /// Ownership transfer.
    Take,
}

/// Generic type parameter.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GenericParam {
    /// Parameter name.
    pub name: String,
    /// Trait/path bounds.
    pub bounds: Vec<Path>,
}

/// A where-clause predicate.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WherePredicate {
    /// Subject type.
    pub ty: Type,
    /// Required bounds.
    pub bounds: Vec<Path>,
}

/// Struct declaration.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StructDecl {
    /// Name.
    pub name: String,
    /// Generic parameters.
    pub generics: Vec<GenericParam>,
    /// Where predicates.
    pub where_clause: Vec<WherePredicate>,
    /// Fields in declaration order.
    pub fields: Vec<Field>,
}

/// Struct or record field.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Field {
    /// Field span.
    pub span: Span,
    /// Visibility.
    pub visibility: Visibility,
    /// Name.
    pub name: String,
    /// Field type.
    pub ty: Type,
}

/// Enum declaration.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EnumDecl {
    /// Name.
    pub name: String,
    /// Generic parameters.
    pub generics: Vec<GenericParam>,
    /// Where predicates.
    pub where_clause: Vec<WherePredicate>,
    /// Variants in declaration order.
    pub variants: Vec<Variant>,
}

/// Enum variant.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Variant {
    /// Variant span.
    pub span: Span,
    /// Name.
    pub name: String,
    /// Tuple payload types.
    pub tuple_fields: Vec<Type>,
    /// Record payload fields.
    pub record_fields: Vec<Field>,
}

/// Trait declaration.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TraitDecl {
    /// Name.
    pub name: String,
    /// Generic parameters.
    pub generics: Vec<GenericParam>,
    /// Where predicates.
    pub where_clause: Vec<WherePredicate>,
    /// Trait members.
    pub items: Vec<TraitItem>,
}

/// Trait member.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum TraitItem {
    /// Function signature.
    Function(Function),
    /// Associated constant signature.
    Const(ConstDecl),
    /// Recovered member.
    Error,
}

/// Implementation block.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ImplDecl {
    /// Generic parameters.
    pub generics: Vec<GenericParam>,
    /// Implemented type.
    pub self_type: Type,
    /// Optional trait type in `impl Trait for Type`.
    pub trait_type: Option<Type>,
    /// Where predicates.
    pub where_clause: Vec<WherePredicate>,
    /// Associated items.
    pub items: Vec<ImplItem>,
}

/// Impl member.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ImplItem {
    /// Function with a body.
    Function(Function),
    /// Associated constant.
    Const(ConstDecl),
    /// Recovered member.
    Error,
}

/// Type alias declaration.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TypeAlias {
    /// Name.
    pub name: String,
    /// Generic parameters.
    pub generics: Vec<GenericParam>,
    /// Where predicates.
    pub where_clause: Vec<WherePredicate>,
    /// Aliased type.
    pub target: Type,
}

/// Constant declaration/local.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ConstDecl {
    /// Attributes attached to a trait/impl member; top-level attributes live on [`Item`].
    pub attributes: Vec<Attribute>,
    /// Visibility attached to a trait/impl member; top-level visibility lives on [`Item`].
    pub visibility: Visibility,
    /// Name.
    pub name: String,
    /// Optional explicit type.
    pub ty: Option<Type>,
    /// Constant expression, or `None` for an associated-constant signature.
    pub value: Option<Expr>,
}

/// Module declaration.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ModuleDecl {
    /// Module name.
    pub name: String,
    /// `None` for an external `mod name;` declaration.
    pub body: Option<Vec<Item>>,
}

/// Import declaration.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct UseDecl {
    /// Imported path prefix.
    pub path: Path,
    /// Optional alias for a single import.
    pub alias: Option<String>,
    /// Optional explicitly grouped names.
    pub group: Vec<UseName>,
}

/// One member of an explicit import group.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct UseName {
    /// Imported name.
    pub name: String,
    /// Optional local alias.
    pub alias: Option<String>,
}

/// Foreign ABI block.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ExternBlock {
    /// ABI string, normally `"C"`.
    pub abi: String,
    /// Foreign functions.
    pub functions: Vec<ExternFunction>,
}

/// Foreign function signature.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ExternFunction {
    /// Visibility.
    pub visibility: Visibility,
    /// Name.
    pub name: String,
    /// ABI parameters.
    pub params: Vec<AbiParam>,
    /// Return type.
    pub return_type: Type,
}

/// Foreign ABI parameter.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AbiParam {
    /// Name.
    pub name: String,
    /// Type.
    pub ty: Type,
}

/// A path with optional leading `::`, generic arguments, and source span.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Path {
    /// Path span.
    pub span: Span,
    /// Whether it starts with `::`.
    pub absolute: bool,
    /// Name segments.
    pub segments: Vec<String>,
    /// Generic arguments introduced by `::<...>` or type `<...>` syntax.
    pub generic_args: Vec<Type>,
    /// Whether source used the expression turbofish introducer `::<...>`.
    pub turbofish: bool,
}

impl Path {
    /// Returns the final path segment.
    pub fn last(&self) -> Option<&str> {
        self.segments.last().map(String::as_str)
    }

    /// Joins segments using Nexa's canonical separator.
    pub fn display_name(&self) -> String {
        let mut result = if self.absolute {
            String::from("::")
        } else {
            String::new()
        };
        result.push_str(&self.segments.join("::"));
        result
    }
}

/// A type node.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Type {
    /// Type span.
    pub span: Span,
    /// Type kind.
    pub kind: TypeKind,
}

/// Type forms in the grammar.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum TypeKind {
    /// Never type.
    Never,
    /// Nominal/path type.
    Path(Path),
    /// Borrow/reference type.
    Reference { mode: ParamMode, inner: Box<Type> },
    /// Raw pointer type.
    Pointer { mutable: bool, inner: Box<Type> },
    /// Function pointer type.
    Function {
        params: Vec<Type>,
        return_type: Box<Type>,
    },
    /// Tuple or unit type.
    Tuple(Vec<Type>),
    /// Fixed-size array type.
    Array {
        element: Box<Type>,
        length: Box<Expr>,
    },
    /// Unsized slice type.
    Slice(Box<Type>),
    /// Explicit parser recovery type.
    Error,
}

/// A pattern node.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Pattern {
    /// Pattern span.
    pub span: Span,
    /// Pattern kind.
    pub kind: PatternKind,
}

/// Pattern forms.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PatternKind {
    /// Wildcard/discard `_`.
    Wildcard,
    /// Named binding.
    Binding { name: String, mutable: bool },
    /// Literal pattern.
    Literal(Literal),
    /// Tuple pattern.
    Tuple(Vec<Pattern>),
    /// Enum/path pattern with optional payloads.
    Path { path: Path, payload: Vec<Pattern> },
    /// Struct pattern.
    Struct {
        path: Path,
        fields: Vec<PatternField>,
    },
    /// Or-pattern.
    Or(Vec<Pattern>),
    /// Explicit recovery pattern.
    Error,
}

/// One named struct-pattern field.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PatternField {
    /// Field name.
    pub name: String,
    /// Bound pattern, defaulting to a same-name binding.
    pub pattern: Option<Pattern>,
}

/// A statement in a block.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Stmt {
    /// Statement identity.
    pub id: NodeId,
    /// Statement span.
    pub span: Span,
    /// Statement kind.
    pub kind: StmtKind,
}

/// Statement forms.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum StmtKind {
    /// Local let binding.
    Let {
        /// Mutable binding modifier.
        mutable: bool,
        /// Pattern.
        pattern: Pattern,
        /// Optional type annotation.
        ty: Option<Type>,
        /// Initializer.
        initializer: Expr,
    },
    /// Local const binding.
    Const(ConstDecl),
    /// Deferred expression.
    Defer(Expr),
    /// Expression statement.
    Expr { expr: Expr, has_semicolon: bool },
    /// Explicit recovery statement.
    Error,
}

/// A braced statement block.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Block {
    /// Block identity.
    pub id: NodeId,
    /// Braces-inclusive span.
    pub span: Span,
    /// Statements before the optional tail expression.
    pub statements: Vec<Stmt>,
    /// Final expression without a statement separator.
    pub tail: Option<Box<Expr>>,
}

/// An expression node.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Expr {
    /// Expression identity.
    pub id: NodeId,
    /// Expression span.
    pub span: Span,
    /// Expression kind.
    pub kind: ExprKind,
}

/// Expression forms.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ExprKind {
    /// Literal.
    Literal(Literal),
    /// Name/path.
    Path(Path),
    /// Tuple/group expression.
    Tuple(Vec<Expr>),
    /// Array expression.
    Array(Vec<Expr>),
    /// Struct literal.
    Struct {
        path: Path,
        fields: Vec<StructExprField>,
    },
    /// Function/closure call.
    Call { callee: Box<Expr>, args: Vec<Expr> },
    /// Index expression.
    Index { target: Box<Expr>, index: Box<Expr> },
    /// Named or numeric field access.
    Field { target: Box<Expr>, field: String },
    /// `.await` postfix.
    Await(Box<Expr>),
    /// `?` postfix.
    Try(Box<Expr>),
    /// `as` cast.
    Cast { expr: Box<Expr>, ty: Box<Type> },
    /// Unary operator.
    Unary { op: UnaryOp, expr: Box<Expr> },
    /// Binary operator.
    Binary {
        op: BinaryOp,
        left: Box<Expr>,
        right: Box<Expr>,
    },
    /// Assignment.
    Assign {
        op: AssignOp,
        target: Box<Expr>,
        value: Box<Expr>,
    },
    /// Range.
    Range {
        inclusive: bool,
        start: Box<Expr>,
        end: Box<Expr>,
    },
    /// Block expression.
    Block(Block),
    /// Conditional expression.
    If {
        condition: Box<Expr>,
        then_branch: Block,
        else_branch: Option<ElseBranch>,
    },
    /// Match expression.
    Match {
        scrutinee: Box<Expr>,
        arms: Vec<MatchArm>,
    },
    /// While loop.
    While { condition: Box<Expr>, body: Block },
    /// Infinite loop.
    Loop { body: Block },
    /// For loop.
    For {
        pattern: Pattern,
        iterator: Box<Expr>,
        body: Block,
    },
    /// Early return.
    Return(Option<Box<Expr>>),
    /// Break, optionally with a value.
    Break(Option<Box<Expr>>),
    /// Continue.
    Continue,
    /// Closure.
    Closure {
        is_move: bool,
        params: Vec<ClosureParam>,
        body: ClosureBody,
    },
    /// Async block, optionally with explicit move capture.
    Async { is_move: bool, block: Block },
    /// Unsafe block.
    Unsafe(Block),
    /// Explicit parser recovery expression.
    Error,
}

/// Else arm can be another `if` or a block.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ElseBranch {
    /// Else block.
    Block(Block),
    /// Else-if expression.
    If(Box<Expr>),
}

/// Match arm.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MatchArm {
    /// Arm span.
    pub span: Span,
    /// Pattern.
    pub pattern: Pattern,
    /// Optional guard.
    pub guard: Option<Expr>,
    /// Result expression.
    pub body: Expr,
}

/// Closure parameter.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ClosureParam {
    /// Pattern.
    pub pattern: Pattern,
    /// Optional type in Compact.
    pub ty: Option<Type>,
}

/// Closure body.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ClosureBody {
    /// Expression body.
    Expression(Box<Expr>),
    /// Block body.
    Block(Block),
}

/// Struct literal field.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StructExprField {
    /// Name.
    pub name: String,
    /// Value; shorthand is represented as a path expression.
    pub value: Expr,
    /// Whether the source used shorthand.
    pub shorthand: bool,
}

/// Literal source value. Raw spelling is retained for later typed lowering.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Literal {
    /// Boolean.
    Bool(bool),
    /// Integer with exact source spelling.
    Int(String),
    /// Floating-point with exact source spelling.
    Float(String),
    /// Character with exact source spelling.
    Char(String),
    /// UTF-8 string with exact source spelling.
    String(String),
    /// Byte string with exact source spelling.
    Bytes(String),
}

/// Unary operators.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum UnaryOp {
    /// Logical not.
    Not,
    /// Numeric negation.
    Neg,
    /// Numeric plus.
    Plus,
    /// Bitwise complement.
    BitNot,
    /// Dereference.
    Deref,
    /// Address-of a place, yielding `*const T`.
    AddrOf,
    /// Mutable address-of a place, yielding `*mut T`.
    AddrOfMut,
}

/// Binary operators ordered by source spelling, not precedence.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum BinaryOp {
    /// Logical OR.
    Or,
    /// Logical AND.
    And,
    /// Equality.
    Eq,
    /// Inequality.
    NotEq,
    /// Less-than.
    Less,
    /// Less-than/equal.
    LessEq,
    /// Greater-than.
    Greater,
    /// Greater-than/equal.
    GreaterEq,
    /// Bitwise OR.
    BitOr,
    /// Bitwise XOR.
    BitXor,
    /// Bitwise AND.
    BitAnd,
    /// Left shift.
    Shl,
    /// Right shift.
    Shr,
    /// Addition.
    Add,
    /// Subtraction.
    Sub,
    /// Multiplication.
    Mul,
    /// Division.
    Div,
    /// Remainder.
    Rem,
}

/// Assignment operators.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum AssignOp {
    /// `=`.
    Set,
    /// `+=`.
    Add,
    /// `-=`.
    Sub,
    /// `*=`.
    Mul,
    /// `/=`.
    Div,
}

impl Expr {
    /// Returns true for explicit parser recovery expressions.
    pub fn is_error(&self) -> bool {
        matches!(self.kind, ExprKind::Error)
    }
}

impl Item {
    /// Returns whether this item is a recovery node.
    pub fn is_error(&self) -> bool {
        matches!(self.kind, ItemKind::Error)
    }
}

impl fmt::Display for Path {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.display_name())
    }
}

// =====================================================================
// UI component AST nodes (Phase 09)
// =====================================================================

/// UI component declaration.
///
/// `component Name<T: Bound>(props...) { state ...; view { ... } }`
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ComponentDecl {
    /// Component name.
    pub name: String,
    /// Generic parameters.
    pub generics: Vec<GenericParam>,
    /// Property parameters.
    pub properties: Vec<PropParam>,
    /// Where predicates.
    pub where_clause: Vec<WherePredicate>,
    /// Component body (members and view), or a short-form view expression.
    pub body: ComponentBody,
}

/// Body of a component: full braced body or `= view_node` short form.
// Hygiene F-04: see the note on `ItemKind` — `Short(ViewNode)` is the large
// variant; boxing needs frozen-crate edits (F-04b carry-over).
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ComponentBody {
    /// Full body with members and a trailing view.
    Full(ComponentBodyFull),
    /// Short-form `= view_node`.
    Short(ViewNode),
}

/// Full component body with members and a trailing view block.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ComponentBodyFull {
    /// Span of the braced body.
    pub span: Span,
    /// Members before the view (state, let, hooks).
    pub members: Vec<ComponentMember>,
    /// The single required view member.
    pub view: ViewBlock,
}

/// Property parameter in a component signature.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PropParam {
    /// Parameter span.
    pub span: Span,
    /// Property mode (borrow or take; `mut` is rejected at parse time: E1013).
    pub mode: PropMode,
    /// Property name.
    pub name: String,
    /// Property type.
    pub ty: Type,
}

/// Property mode for component parameters.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum PropMode {
    /// Shared borrow (default).
    Borrow,
    /// Ownership transfer.
    Take,
}

/// A member of the component body (before the view).
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ComponentMember {
    /// State declaration.
    State(StateDecl),
    /// Let binding.
    Let(Stmt),
    /// Lifecycle hook.
    Hook(HookDecl),
}

/// State declaration inside a component.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StateDecl {
    /// Node identity.
    pub id: NodeId,
    /// Declaration span.
    pub span: Span,
    /// State slot name.
    pub name: String,
    /// Optional explicit type annotation.
    pub ty: Option<Type>,
    /// Initializer expression.
    pub initializer: Expr,
}

/// Lifecycle hook declaration.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HookDecl {
    /// Node identity.
    pub id: NodeId,
    /// Hook span.
    pub span: Span,
    /// Which lifecycle event.
    pub kind: HookKind,
    /// Hook body.
    pub body: Block,
}

/// Lifecycle hook kind.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum HookKind {
    /// Runs once when the component is first mounted.
    Mount,
    /// Runs after each re-render.
    Update,
    /// Runs when the component is unmounted.
    Unmount,
}

/// View block: the body of a `view { ... }` member or element children.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ViewBlock {
    /// Node identity.
    pub id: NodeId,
    /// Span covering the braces.
    pub span: Span,
    /// View entries in source order.
    pub entries: Vec<ViewEntry>,
}

/// A single entry inside a view block.
// Hygiene F-04: see the note on `ItemKind` — `Node(ViewNode)` is the large
// variant; boxing needs frozen-crate edits (F-04b carry-over).
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ViewEntry {
    /// Let binding inside a view.
    Let(Stmt),
    /// A view node (element, conditional, loop, match, or embed).
    Node(ViewNode),
}

/// A node that can appear inside a view block.
// Hygiene F-04: see the note on `ItemKind` — `For(ViewFor)` is the large
// variant; boxing needs frozen-crate edits (F-04b carry-over).
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ViewNode {
    /// Element instantiation: `Name(props) { children }`.
    Element(Element),
    /// Conditional rendering: `if cond { ... } else { ... }`.
    If(ViewIf),
    /// Iteration: `for pat in expr [key expr] { ... }`.
    For(ViewFor),
    /// Pattern matching: `match expr { ... }`.
    Match(ViewMatch),
    /// Expression embed: `{ expr }`.
    Embed(ViewEmbed),
    /// Explicit parser recovery node.
    Error,
}

/// An element instantiation in a view block.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Element {
    /// Node identity.
    pub id: NodeId,
    /// Element span (from path start to closing `}` or last `)`).
    pub span: Span,
    /// Element path (component name).
    pub path: Path,
    /// Named property arguments.
    pub properties: Vec<PropArg>,
    /// Optional children view block.
    pub children: Option<ViewBlock>,
}

/// A named property argument at an element site.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PropArg {
    /// Argument span.
    pub span: Span,
    /// Property name.
    pub name: String,
    /// Property value expression.
    pub value: Expr,
    /// Whether the source used the shorthand form (`name` ≡ `name: name`).
    pub shorthand: bool,
}

/// Conditional rendering in a view block.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ViewIf {
    /// Node identity.
    pub id: NodeId,
    /// Span from `if` to the end of the else branch (if any).
    pub span: Span,
    /// Condition expression.
    pub condition: Expr,
    /// Then branch.
    pub then_block: ViewBlock,
    /// Optional else branch.
    pub else_branch: Option<ViewElseBranch>,
}

/// Else branch in a view if.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ViewElseBranch {
    /// `else { ... }`
    Block(ViewBlock),
    /// `else if ... { ... }`
    If(Box<ViewIf>),
}

/// View for-loop.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ViewFor {
    /// Node identity.
    pub id: NodeId,
    /// Span.
    pub span: Span,
    /// Iteration pattern.
    pub pattern: Pattern,
    /// Iterator expression.
    pub iterator: Expr,
    /// Optional key expression.
    pub key: Option<Expr>,
    /// Body.
    pub body: ViewBlock,
}

/// View match expression.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ViewMatch {
    /// Node identity.
    pub id: NodeId,
    /// Span.
    pub span: Span,
    /// Scrutinee expression.
    pub scrutinee: Expr,
    /// Match arms.
    pub arms: Vec<ViewMatchArm>,
}

/// One arm of a view match.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ViewMatchArm {
    /// Arm span.
    pub span: Span,
    /// Pattern.
    pub pattern: Pattern,
    /// Optional guard.
    pub guard: Option<Expr>,
    /// Body (a view block or a single view node).
    pub body: ViewArmBody,
}

/// Body of a view match arm.
#[derive(Clone, Debug, Eq, PartialEq)]
// Hygiene F-04: see the note on `ItemKind` — `Node(ViewNode)` is the large
// variant (536 vs 40 bytes); boxing needs frozen-crate edits (F-04b carry-over).
#[allow(clippy::large_enum_variant)]
pub enum ViewArmBody {
    /// Braced view block.
    Block(ViewBlock),
    /// Single view node.
    Node(ViewNode),
}

/// Expression embedded in a view block.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ViewEmbed {
    /// Node identity.
    pub id: NodeId,
    /// Span (including braces).
    pub span: Span,
    /// The embedded expression.
    pub expr: Expr,
}

#[cfg(test)]
mod tests {
    use super::*;
    use nexa_source::{FileId, Span};

    #[test]
    fn recovery_is_explicit_and_not_a_valid_program_marker() {
        let mut program = Program::empty(FileId(0), 0);
        program.recovered = true;
        program.items.push(Item {
            id: NodeId(0),
            span: Span::point(FileId(0), 0),
            attributes: Vec::new(),
            visibility: Visibility::Private,
            kind: ItemKind::Error,
        });
        assert!(program.recovered);
        assert!(program.items[0].is_error());
    }
}
