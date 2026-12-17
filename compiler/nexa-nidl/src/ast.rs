//! NIDL contract model.
//!
//! The model is intentionally small. Each construct either has an exact C ABI
//! lowering documented in `docs/interop/NIDL.md`, or it is rejected/flagged by
//! [`crate::plan::validate`].

/// Severity of a NIDL diagnostic.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub enum Severity {
    /// The contract cannot be used.
    Error,
    /// The contract is valid, but a construct cannot be represented on the
    /// requested boundary (reported, never silently dropped).
    Unsupported,
    /// Non-fatal observation.
    Note,
}

/// One NIDL diagnostic with an optional source location.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Diagnostic {
    /// Stable code (`I0001`–`I0006`).
    pub code: &'static str,
    /// Severity.
    pub severity: Severity,
    /// Message.
    pub message: String,
    /// Source path.
    pub path: String,
    /// 1-based line.
    pub line: u32,
    /// 1-based column.
    pub column: u32,
}

impl Diagnostic {
    /// Creates a diagnostic.
    pub fn new(
        code: &'static str,
        severity: Severity,
        message: impl Into<String>,
        path: &str,
        line: u32,
        column: u32,
    ) -> Self {
        Self {
            code,
            severity,
            message: message.into(),
            path: path.to_string(),
            line,
            column,
        }
    }
}

/// `namespace:name@version` contract identity.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Package {
    /// Namespace (for example `mk`).
    pub namespace: String,
    /// Package name (for example `mathkit`).
    pub name: String,
    /// SemVer version (`1.2.3`; pre-release/build metadata is rejected, so the
    /// numeric part is always present for compatibility checks).
    pub version: String,
}

impl Package {
    /// C symbol prefix, e.g. `mk_mathkit`.
    pub fn prefix(&self) -> String {
        format!("{}_{}", sanitize(&self.namespace), sanitize(&self.name))
    }
}

/// Ownership qualifier written before a type.
pub use nexa_ffi::Ownership;

/// A type reference in a contract.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TypeRef {
    /// Explicit ownership qualifier (`borrow`, `take`, `copy`, `out`).
    pub ownership: Option<Ownership>,
    /// The type itself.
    pub kind: TypeKind,
}

impl TypeRef {
    /// Creates a scalar type reference without ownership.
    pub fn scalar(kind: TypeKind) -> Self {
        Self {
            ownership: None,
            kind,
        }
    }

    /// Whether the type is a scalar that may omit an ownership qualifier.
    pub fn is_scalar(&self) -> bool {
        matches!(
            self.kind,
            TypeKind::Bool
                | TypeKind::I8
                | TypeKind::I16
                | TypeKind::I32
                | TypeKind::I64
                | TypeKind::Isize
                | TypeKind::U8
                | TypeKind::U16
                | TypeKind::U32
                | TypeKind::U64
                | TypeKind::Usize
                | TypeKind::F32
                | TypeKind::F64
                | TypeKind::Unit
        )
    }

    /// Renders the type back to NIDL spelling (without ownership).
    pub fn spelling(&self) -> String {
        self.kind.spelling()
    }
}

/// The type grammar accepted by NIDL 0.1.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum TypeKind {
    /// `()`.
    Unit,
    /// `bool`.
    Bool,
    /// `i8`.
    I8,
    /// `i16`.
    I16,
    /// `i32`.
    I32,
    /// `i64`.
    I64,
    /// `isize`.
    Isize,
    /// `u8`.
    U8,
    /// `u16`.
    U16,
    /// `u32`.
    U32,
    /// `u64`.
    U64,
    /// `usize`.
    Usize,
    /// `f32`.
    F32,
    /// `f64`.
    F64,
    /// UTF-8 text; lowered to pointer + byte length.
    String,
    /// Byte buffer; lowered to pointer + length.
    Bytes,
    /// `list<T>`; lowered to pointer + length.
    List(Box<TypeRef>),
    /// `option<T>`; only representable on parameters / returns with a
    /// documented lowering.
    Option(Box<TypeRef>),
    /// `result<T, E>`; lowered to a status return plus an out parameter.
    Result(Box<TypeRef>, String),
    /// Name of a record, enum, or resource in this contract.
    Named(String),
    /// Foreign opaque type not described by the contract
    /// (`opaque sqlite3`).
    Opaque(String),
}

impl TypeKind {
    /// NIDL spelling.
    pub fn spelling(&self) -> String {
        match self {
            Self::Unit => "()".into(),
            Self::Bool => "bool".into(),
            Self::I8 => "i8".into(),
            Self::I16 => "i16".into(),
            Self::I32 => "i32".into(),
            Self::I64 => "i64".into(),
            Self::Isize => "isize".into(),
            Self::U8 => "u8".into(),
            Self::U16 => "u16".into(),
            Self::U32 => "u32".into(),
            Self::U64 => "u64".into(),
            Self::Usize => "usize".into(),
            Self::F32 => "f32".into(),
            Self::F64 => "f64".into(),
            Self::String => "string".into(),
            Self::Bytes => "bytes".into(),
            Self::List(t) => format!("list<{}>", t.spelling()),
            Self::Option(t) => format!("option<{}>", t.spelling()),
            Self::Result(t, e) => format!("result<{}, {}>", t.spelling(), e),
            Self::Named(n) => n.clone(),
            Self::Opaque(n) => format!("opaque {n}"),
        }
    }
}

/// A record field.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Field {
    /// Field name.
    pub name: String,
    /// Field type (owned by value; records cannot borrow).
    pub ty: TypeRef,
    /// Documentation comment.
    pub doc: String,
    /// Source line.
    pub line: u32,
}

/// A `record` declaration.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Record {
    /// Nexa-visible name.
    pub name: String,
    /// C struct tag (defaults to `name`).
    pub c_name: String,
    /// Fields in ABI order.
    pub fields: Vec<Field>,
    /// Documentation.
    pub doc: String,
    /// Source line.
    pub line: u32,
}

/// One enum variant with its explicit numeric status value.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EnumVariant {
    /// Variant name.
    pub name: String,
    /// Explicit numeric value (used for status-code translation).
    pub value: i64,
    /// Documentation.
    pub doc: String,
}

/// An `enum` declaration. NIDL enums are C-compatible status enums.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Enum {
    /// Name.
    pub name: String,
    /// Variants with explicit values.
    pub variants: Vec<EnumVariant>,
    /// Documentation.
    pub doc: String,
    /// Source line.
    pub line: u32,
}

/// An opaque `resource` handle declared by a contract.
///
/// The handle is always passed as `struct <prefix>_<name> *`. Construction and
/// destruction are ordinary interface functions returning/taking the handle, so
/// the ownership rule `take` is visible in the signature instead of hidden in a
/// compiler-generated destructor.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Resource {
    /// Name.
    pub name: String,
    /// Documentation.
    pub doc: String,
    /// Source line.
    pub line: u32,
}

/// A callback declaration.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Callback {
    /// Name.
    pub name: String,
    /// Parameters passed by the foreign library.
    pub params: Vec<Param>,
    /// Callback result.
    pub ret: TypeRef,
    /// Whether the foreign library may invoke the callback after registration
    /// returns.
    pub outlives_call: bool,
    /// Name of the interface function that unregisters the callback.
    pub unregister: Option<String>,
    /// Documentation.
    pub doc: String,
    /// Source line.
    pub line: u32,
}

/// A function parameter.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Param {
    /// Name.
    pub name: String,
    /// Type.
    pub ty: TypeRef,
    /// `true` when `null`/`None` is allowed (pointers only).
    pub nullable: bool,
}

/// An interface function.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Function {
    /// Nexa-visible name.
    pub name: String,
    /// Exact C symbol; defaults to `<prefix>_<name>`.
    pub symbol: Option<String>,
    /// Parameters.
    pub params: Vec<Param>,
    /// Result type.
    pub ret: TypeRef,
    /// Whether declared `async`.
    pub is_async: bool,
    /// Threading constraint (`any`, `creator-thread`, `main-thread`,
    /// `blocking`).
    pub thread: nexa_ffi::ThreadConstraint,
    /// Documentation.
    pub doc: String,
    /// Source line.
    pub line: u32,
}

/// A versioned interface.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Interface {
    /// Interface name.
    pub name: String,
    /// Interface version (independent of the package version).
    pub version: String,
    /// Functions.
    pub functions: Vec<Function>,
    /// Documentation.
    pub doc: String,
    /// Source line.
    pub line: u32,
}

/// A complete contract.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Contract {
    /// Declared NIDL language version.
    pub nidl_version: String,
    /// Package identity.
    pub package: Package,
    /// Records.
    pub records: Vec<Record>,
    /// Enums.
    pub enums: Vec<Enum>,
    /// Resources.
    pub resources: Vec<Resource>,
    /// Callbacks.
    pub callbacks: Vec<Callback>,
    /// Interfaces.
    pub interfaces: Vec<Interface>,
    /// Link dependencies declared with `link "name" (kind = "static");`.
    pub links: Vec<nexa_ffi::LinkDependency>,
    /// Documentation.
    pub doc: String,
}

impl Contract {
    /// Empty contract used when parsing fails.
    pub fn empty() -> Self {
        Self {
            nidl_version: String::new(),
            package: Package {
                namespace: String::new(),
                name: String::new(),
                version: "0.0.0".into(),
            },
            records: Vec::new(),
            enums: Vec::new(),
            resources: Vec::new(),
            callbacks: Vec::new(),
            interfaces: Vec::new(),
            links: Vec::new(),
            doc: String::new(),
        }
    }

    /// Looks up an enum by name.
    pub fn enum_named(&self, name: &str) -> Option<&Enum> {
        self.enums.iter().find(|e| e.name == name)
    }

    /// Looks up a record by name.
    pub fn record_named(&self, name: &str) -> Option<&Record> {
        self.records.iter().find(|r| r.name == name)
    }

    /// Looks up a resource by name.
    pub fn resource_named(&self, name: &str) -> Option<&Resource> {
        self.resources.iter().find(|r| r.name == name)
    }

    /// Every interface function across all interfaces.
    pub fn all_functions(&self) -> Vec<(&Interface, &Function)> {
        self.interfaces
            .iter()
            .flat_map(|i| i.functions.iter().map(move |f| (i, f)))
            .collect()
    }
}

/// Replaces every non-alphanumeric character with `_`, so a package name can
/// become a stable C symbol prefix.
pub fn sanitize(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else {
            out.push('_');
        }
    }
    out
}
