//! Nexa interoperability core (Phase 07).
//!
//! This crate is the single source of truth for everything that crosses a
//! foreign boundary:
//!
//! * the **foreign declaration model** ([`ForeignFunction`], [`ForeignDecl`]);
//! * **ABI descriptors** ([`AbiDescriptor`]) with a versioned JSON form;
//! * **C type mapping and layout** ([`CType`], [`Layout`]);
//! * **ownership metadata** ([`Ownership`], [`boundary_rule`]);
//! * **error translation** ([`ErrorTranslation`]);
//! * the **callback model** ([`CallbackModel`]) used by NIDL-generated shims;
//! * **threading constraints** ([`ThreadConstraint`]);
//! * **link and runtime dependency metadata** ([`LinkDependency`],
//!   [`RuntimeDependency`]);
//! * **debug/source mapping** ([`SourceMapping`]).
//!
//! Design rules (see `docs/interop/ABI.md` and
//! `docs/interop/OWNERSHIP_BOUNDARIES.md`):
//!
//! 1. Nothing is guessed. Every non-scalar boundary type carries an explicit
//!    [`Ownership`] qualifier, and every qualifier has a rule that can be
//!    checked.
//! 2. Anything the model cannot represent is reported as an
//!    [`InteropDiagnostic`]; it is never silently dropped.
//! 3. The crate contains no FFI calls of its own: it describes foreign
//!    boundaries, it does not execute them (`unsafe_code = "forbid"`).

// Phase 12D hardening: the FFI *model* crate is pure data + rules and
// contains no `unsafe` at all — freeze that with a crate-level lint.
#![forbid(unsafe_code)]
use std::collections::BTreeSet;
use std::fmt;
use std::path::PathBuf;

use nexa_ast::{Attribute, AttributeValue, ItemKind, Program};
use nexa_source::Span;

/// Version of the ABI descriptor schema emitted by this crate.
pub const ABI_DESCRIPTOR_VERSION: u32 = 1;

/// Version of the interop core data model itself.
pub const INTEROP_MODEL_VERSION: u32 = 1;

/// Code for an invalid interop declaration.
pub const E_INTEROP_DECL: &str = "E0510";
/// Code for an unsupported ABI feature (reported, never dropped).
pub const E_INTEROP_UNSUPPORTED: &str = "E0511";
/// Code for an ownership-qualifier violation.
pub const E_INTEROP_OWNERSHIP: &str = "E0512";
/// Code for an incompatible link/runtime dependency declaration.
pub const E_INTEROP_LINK: &str = "E0513";

/// A structured interop diagnostic. Diagnostics carry a stable code plus the
/// foreign declaration they belong to; the CLI renders them in the same shape
/// as compiler diagnostics.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct InteropDiagnostic {
    /// Stable diagnostic code (`E0510`–`E0519`).
    pub code: &'static str,
    /// Human-readable message.
    pub message: String,
    /// Optional source span (present when the diagnostic comes from Nexa
    /// source such as a `#[link]` attribute).
    pub span: Option<Span>,
    /// Optional item name the diagnostic refers to.
    pub item: Option<String>,
}

impl InteropDiagnostic {
    /// Creates a diagnostic without a span.
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            span: None,
            item: None,
        }
    }

    /// Attaches an item name.
    #[must_use]
    pub fn with_item(mut self, item: impl Into<String>) -> Self {
        self.item = Some(item.into());
        self
    }

    /// Attaches a source span.
    #[must_use]
    pub fn with_span(mut self, span: Span) -> Self {
        self.span = Some(span);
        self
    }
}

impl fmt::Display for InteropDiagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.item {
            Some(item) => write!(f, "{} [{}]: {}", self.code, item, self.message),
            None => write!(f, "{}: {}", self.code, self.message),
        }
    }
}

/// Target ABI families understood by the interop core.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub enum AbiFamily {
    /// System V AMD64 (Linux, BSD, macOS x86_64).
    SysVAmd64,
    /// AAPCS64 (Linux aarch64, Android arm64, Apple arm64).
    Aapcs64,
    /// Windows x64 calling convention.
    Win64,
}

impl AbiFamily {
    /// Returns the layout rules for the host family requested by a target
    /// triple, or `None` for unsupported targets.
    pub fn for_target(triple: &str) -> Option<Self> {
        if triple.contains("x86_64") && !triple.contains("windows") {
            Some(Self::SysVAmd64)
        } else if triple.contains("aarch64") || triple.contains("arm64") {
            Some(Self::Aapcs64)
        } else if triple.contains("windows") && triple.contains("x86_64") {
            Some(Self::Win64)
        } else {
            None
        }
    }

    /// Human-readable name used in generated headers and reports.
    pub fn name(self) -> &'static str {
        match self {
            Self::SysVAmd64 => "System V AMD64",
            Self::Aapcs64 => "AAPCS64",
            Self::Win64 => "Win64",
        }
    }

    /// C type used for `size_t`-shaped integers on this ABI family.
    pub fn size_t(self) -> CType {
        match self {
            Self::SysVAmd64 | Self::Aapcs64 => CType::U64,
            Self::Win64 => CType::U64,
        }
    }
}

/// A C type in the interop model.
///
/// The model is deliberately small: it is the subset of C that Nexa claims to
/// support across the bare C ABI. Types outside the subset (bitfields, unions,
/// `long double`, variadic functions, C++ classes) are rejected by
/// [`CType::from_nexa_spelling`] and by the NIDL validator, never approximated.
#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub enum CType {
    /// `void` (only valid as a function result).
    Void,
    /// `bool` / `_Bool` (one byte, `0`/`1`).
    Bool,
    /// `int8_t`.
    I8,
    /// `int16_t`.
    I16,
    /// `int32_t`.
    I32,
    /// `int64_t`.
    I64,
    /// `intptr_t`.
    Isize,
    /// `uint8_t`.
    U8,
    /// `uint16_t`.
    U16,
    /// `uint32_t`.
    U32,
    /// `uint64_t`.
    U64,
    /// `size_t`.
    Usize,
    /// `float`.
    F32,
    /// `double`.
    F64,
    /// Pointer `T *` / `const T *`.
    Pointer {
        /// Whether the pointer is mutable (`T *`) rather than `const T *`.
        mutable: bool,
        /// Pointee type.
        inner: Box<CType>,
    },
    /// Fixed-size array `T[N]`.
    Array(Box<CType>, u64),
    /// Named `repr(C)` struct, laid out by this crate.
    Struct(Box<StructType>),
    /// Opaque foreign type (`typedef struct sqlite3 sqlite3;`). Never
    /// dereferenced by Nexa; always handled behind a pointer.
    Opaque(String),
    /// C function-pointer typedef generated for a NIDL callback. Carries the
    /// typedef name; Nexa can pass it through as an opaque pointer but cannot
    /// construct one (Nexa function types describe Nexa callables, not C
    /// function pointers).
    Callback(String),
}

impl CType {
    /// Parses a Nexa type spelling into a C type.
    ///
    /// Supported: `Bool`, `I8`..`I64`, `U8`..`U64`, `Isize`, `Usize`,
    /// `F32`, `F64`, `()`, `*const T`, `*mut T`, `[T; N]`, and named
    /// identifiers (resolved as [`CType::Opaque`]).
    pub fn from_nexa_spelling(text: &str) -> Result<Self, InteropDiagnostic> {
        let t = text.trim();
        if t.is_empty() {
            return Err(InteropDiagnostic::new(E_INTEROP_DECL, "empty type"));
        }
        if let Some(rest) = t.strip_prefix("*const ") {
            return Ok(Self::Pointer {
                mutable: false,
                inner: Box::new(Self::from_nexa_spelling(rest)?),
            });
        }
        if let Some(rest) = t.strip_prefix("*mut ") {
            return Ok(Self::Pointer {
                mutable: true,
                inner: Box::new(Self::from_nexa_spelling(rest)?),
            });
        }
        if let Some(body) = t.strip_prefix('[').and_then(|x| x.strip_suffix(']')) {
            let (elem, len) = body.rsplit_once(';').ok_or_else(|| {
                InteropDiagnostic::new(
                    E_INTEROP_UNSUPPORTED,
                    format!(
                        "unsized slice `{t}` has no C ABI representation; use a pointer plus length"
                    ),
                )
            })?;
            let len: u64 = len.trim().parse().map_err(|_| {
                InteropDiagnostic::new(
                    E_INTEROP_DECL,
                    format!("array length in `{t}` is not an integer"),
                )
            })?;
            if len == 0 {
                return Err(InteropDiagnostic::new(
                    E_INTEROP_DECL,
                    "zero-length arrays are not FFI-safe (C forbids them)",
                ));
            }
            return Ok(Self::Array(Box::new(Self::from_nexa_spelling(elem)?), len));
        }
        let ty = match t {
            "()" | "Unit" => Self::Void,
            "Bool" => Self::Bool,
            "I8" => Self::I8,
            "I16" => Self::I16,
            "I32" => Self::I32,
            "I64" => Self::I64,
            "Isize" => Self::Isize,
            "U8" => Self::U8,
            "U16" => Self::U16,
            "U32" => Self::U32,
            "U64" => Self::U64,
            "Usize" => Self::Usize,
            "F32" => Self::F32,
            "F64" => Self::F64,
            "Char" | "String" | "str" | "Vec" => {
                return Err(InteropDiagnostic::new(
                    E_INTEROP_UNSUPPORTED,
                    format!(
                        "`{t}` has no stable C representation; use a NIDL `string`/`list` lowering"
                    ),
                ));
            }
            "I128" | "U128" => {
                return Err(InteropDiagnostic::new(
                    E_INTEROP_UNSUPPORTED,
                    format!("`{t}` has no standard C ABI type; pass two 64-bit halves explicitly"),
                ));
            }
            other => {
                if other
                    .chars()
                    .next()
                    .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
                    && other.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
                {
                    Self::Opaque(other.to_string())
                } else {
                    return Err(InteropDiagnostic::new(
                        E_INTEROP_DECL,
                        format!("cannot parse type `{t}`"),
                    ));
                }
            }
        };
        Ok(ty)
    }

    /// Returns the C spelling of this type (`int32_t`, `const uint8_t *`, …).
    pub fn c_spelling(&self) -> String {
        match self {
            Self::Void => "void".into(),
            Self::Bool => "bool".into(),
            Self::I8 => "int8_t".into(),
            Self::I16 => "int16_t".into(),
            Self::I32 => "int32_t".into(),
            Self::I64 => "int64_t".into(),
            Self::Isize => "intptr_t".into(),
            Self::U8 => "uint8_t".into(),
            Self::U16 => "uint16_t".into(),
            Self::U32 => "uint32_t".into(),
            Self::U64 => "uint64_t".into(),
            Self::Usize => "size_t".into(),
            Self::F32 => "float".into(),
            Self::F64 => "double".into(),
            Self::Pointer { mutable, inner } => {
                if *mutable {
                    format!("{} *", inner.c_spelling())
                } else {
                    format!("const {} *", inner.c_spelling())
                }
            }
            Self::Array(elem, len) => format!("{}[{len}]", elem.c_spelling()),
            Self::Struct(s) => format!("struct {}", s.c_name),
            Self::Opaque(name) => format!("struct {name}"),
            Self::Callback(name) => name.clone(),
        }
    }

    /// Returns the Nexa spelling of this type.
    pub fn nexa_spelling(&self) -> String {
        match self {
            Self::Void => "()".into(),
            Self::Bool => "Bool".into(),
            Self::I8 => "I8".into(),
            Self::I16 => "I16".into(),
            Self::I32 => "I32".into(),
            Self::I64 => "I64".into(),
            Self::Isize => "Isize".into(),
            Self::U8 => "U8".into(),
            Self::U16 => "U16".into(),
            Self::U32 => "U32".into(),
            Self::U64 => "U64".into(),
            Self::Usize => "Usize".into(),
            Self::F32 => "F32".into(),
            Self::F64 => "F64".into(),
            Self::Pointer { mutable, inner } => {
                let kw = if *mutable { "*mut" } else { "*const" };
                format!("{kw} {}", inner.nexa_spelling())
            }
            Self::Array(elem, len) => format!("[{}; {len}]", elem.nexa_spelling()),
            Self::Struct(s) => s.nexa_name.clone(),
            Self::Opaque(name) => name.clone(),
            Self::Callback(_) => "*const ()".into(),
        }
    }

    /// Whether the type may be passed by value across the C ABI.
    ///
    /// Opaque foreign types may not: C callers only ever see pointers to them.
    pub fn is_by_value(&self) -> bool {
        !matches!(self, Self::Void | Self::Opaque(_))
    }

    /// Whether this type owns resources that must be released by an explicit
    /// destructor (used by [`Ownership::Take`] validation).
    pub fn needs_destructor(&self) -> bool {
        match self {
            Self::Struct(s) => s.fields.iter().any(|f| f.ty.needs_destructor()),
            Self::Array(elem, _) => elem.needs_destructor(),
            Self::Pointer { .. } | Self::Opaque(_) | Self::Callback(_) => true,
            _ => false,
        }
    }
}

/// Alignment and size of a C object on a specific ABI family.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Layout {
    /// Size in bytes.
    pub size: u64,
    /// Alignment in bytes (always a power of two).
    pub align: u64,
}

/// A field of a `repr(C)` struct with its computed offset.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StructField {
    /// Field name as written in NIDL / the C header.
    pub name: String,
    /// Field type.
    pub ty: CType,
    /// Byte offset inside the struct.
    pub offset: u64,
}

/// A `repr(C)` struct shared across the boundary.
#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct StructType {
    /// Nexa name of the type.
    pub nexa_name: String,
    /// C tag name (`struct <c_name>`).
    pub c_name: String,
    /// Fields in declaration order.
    pub fields: Vec<FieldSpec>,
}

/// Name/type pair used inside [`StructType`] before layout is computed.
#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct FieldSpec {
    /// Field name.
    pub name: String,
    /// Field type.
    pub ty: CType,
}

impl StructType {
    /// Computes the System V/AAPCS64/Win64-compatible layout of the struct.
    ///
    /// The rules are the C11 rules that all three supported 64-bit ABIs share:
    /// each field is aligned to its own alignment, and the total size is
    /// rounded up to the struct alignment. Bitfields and packed structs are
    /// outside the supported subset.
    pub fn layout(&self) -> Result<StructLayout, InteropDiagnostic> {
        let mut offset = 0u64;
        let mut align = 1u64;
        let mut fields = Vec::new();
        for field in &self.fields {
            if field.ty == CType::Void {
                return Err(InteropDiagnostic::new(
                    E_INTEROP_DECL,
                    format!("struct field `{}` cannot have type void", field.name),
                )
                .with_item(&self.nexa_name));
            }
            let lay = field.ty.layout()?;
            offset = round_up(offset, lay.align)?;
            fields.push(StructField {
                name: field.name.clone(),
                ty: field.ty.clone(),
                offset,
            });
            offset = offset.checked_add(lay.size).ok_or_else(|| {
                InteropDiagnostic::new(E_INTEROP_DECL, "struct layout overflows u64")
            })?;
            align = align.max(lay.align);
        }
        let size = round_up(offset, align)?;
        Ok(StructLayout {
            layout: Layout { size, align },
            fields,
        })
    }
}

impl CType {
    /// Computes size and alignment on the supported 64-bit ABIs.
    pub fn layout(&self) -> Result<Layout, InteropDiagnostic> {
        let l = match self {
            Self::Void => {
                return Err(InteropDiagnostic::new(
                    E_INTEROP_DECL,
                    "`void` has no size; it is only valid as a result type",
                ));
            }
            Self::Bool | Self::I8 | Self::U8 => Layout { size: 1, align: 1 },
            Self::I16 | Self::U16 => Layout { size: 2, align: 2 },
            Self::I32 | Self::U32 | Self::F32 => Layout { size: 4, align: 4 },
            Self::I64 | Self::U64 | Self::F64 | Self::Isize | Self::Usize => {
                Layout { size: 8, align: 8 }
            }
            Self::Pointer { .. } | Self::Callback(_) => Layout { size: 8, align: 8 },
            Self::Array(elem, len) => {
                let e = elem.layout()?;
                let size = e.size.checked_mul(*len).ok_or_else(|| {
                    InteropDiagnostic::new(E_INTEROP_DECL, "array size overflows u64")
                })?;
                Layout {
                    size,
                    align: e.align,
                }
            }
            Self::Struct(s) => s.layout()?.layout,
            Self::Opaque(_) => {
                return Err(InteropDiagnostic::new(
                    E_INTEROP_UNSUPPORTED,
                    "opaque foreign types have no known size; only pointers to them cross the boundary",
                ));
            }
        };
        Ok(l)
    }
}

/// Result of laying out a struct: its own layout plus field offsets.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StructLayout {
    /// Overall layout.
    pub layout: Layout,
    /// Fields with offsets.
    pub fields: Vec<StructField>,
}

fn round_up(value: u64, align: u64) -> Result<u64, InteropDiagnostic> {
    if align == 0 || !align.is_power_of_two() {
        return Err(InteropDiagnostic::new(
            E_INTEROP_DECL,
            "alignment must be a power of two",
        ));
    }
    let rem = value % align;
    if rem == 0 {
        Ok(value)
    } else {
        value
            .checked_add(align - rem)
            .ok_or_else(|| InteropDiagnostic::new(E_INTEROP_DECL, "alignment overflows u64"))
    }
}

/// Ownership qualifier for a value crossing the boundary (ADR-0007 §4).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub enum Ownership {
    /// Copied into the receiver; both sides own independent storage.
    Copy,
    /// Borrowed for the duration of the call only; the callee must not store
    /// or free the value.
    Borrow,
    /// Ownership transfers to the receiver, which must call the matching
    /// creator-side destructor exactly once.
    Take,
    /// Callee writes an initialized value into caller-owned storage.
    Out,
}

impl Ownership {
    /// Parses the NIDL keyword form.
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "copy" => Some(Self::Copy),
            "borrow" => Some(Self::Borrow),
            "take" => Some(Self::Take),
            "out" => Some(Self::Out),
            _ => None,
        }
    }

    /// NIDL spelling.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Copy => "copy",
            Self::Borrow => "borrow",
            Self::Take => "take",
            Self::Out => "out",
        }
    }
}

/// Checks the ownership rule for one boundary position.
///
/// Returns `Ok(())` when the qualifier is legal for the type, or a diagnostic
/// naming the rule that was violated. Rules:
///
/// * Scalars and pointers are `Copy`; a `Take` qualifier on a scalar is
///   rejected because it implies a destructor that does not exist.
/// * `Take` requires [`CType::needs_destructor`] to hold and a documented
///   destructor symbol.
/// * `Borrow` on a value type (non-pointer, non-opaque) is rejected: C cannot
///   express a borrow of a scalar, so the qualifier would be a lie.
/// * `Out` requires a pointer or a struct.
pub fn boundary_rule(
    ty: &CType,
    ownership: Ownership,
    destructor: Option<&str>,
) -> Result<(), InteropDiagnostic> {
    match ownership {
        Ownership::Copy => {
            // `()` is not a value: a void return carries no ownership, so the
            // rule must not reject it.
            if matches!(ty, CType::Void) {
                return Ok(());
            }
            if !ty.is_by_value() {
                return Err(InteropDiagnostic::new(
                    E_INTEROP_OWNERSHIP,
                    "opaque foreign types cannot be copied by value; use `take`, `borrow`, or `out` on a pointer",
                ));
            }
            Ok(())
        }
        Ownership::Take => {
            if !ty.needs_destructor() {
                return Err(InteropDiagnostic::new(
                    E_INTEROP_OWNERSHIP,
                    format!(
                        "`take` on `{}` implies a destructor, but the type owns no resources",
                        ty.nexa_spelling()
                    ),
                ));
            }
            if destructor.is_none_or(str::is_empty) {
                return Err(InteropDiagnostic::new(
                    E_INTEROP_OWNERSHIP,
                    format!(
                        "`take {}` requires a destructor declaration (`destroy = \"...\"`)",
                        ty.nexa_spelling()
                    ),
                ));
            }
            Ok(())
        }
        Ownership::Borrow => {
            if ty.is_by_value() && !matches!(ty, CType::Pointer { .. }) {
                return Err(InteropDiagnostic::new(
                    E_INTEROP_OWNERSHIP,
                    format!(
                        "`borrow` is meaningless for the value type `{}`; use `copy`",
                        ty.nexa_spelling()
                    ),
                ));
            }
            Ok(())
        }
        Ownership::Out => {
            if ty.is_by_value() && !matches!(ty, CType::Pointer { .. } | CType::Struct(_)) {
                return Err(InteropDiagnostic::new(
                    E_INTEROP_OWNERSHIP,
                    "`out` requires a pointer or a struct destination",
                ));
            }
            Ok(())
        }
    }
}

/// How a foreign error is translated into a Nexa `Result`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ErrorTranslation {
    /// The foreign function returns an integer status code; `0` is success.
    StatusCode {
        /// Status type (must be an integer type).
        status: CType,
        /// Value that denotes success.
        success: i64,
        /// Name of the Nexa error enum produced from the status.
        error: String,
    },
    /// The foreign function returns a tagged struct `{ tag, payload }`.
    TaggedStruct {
        /// Struct that carries the tag and payload.
        record: String,
        /// Tag field name.
        tag_field: String,
        /// Success tag value.
        success_tag: i64,
        /// Name of the Nexa error enum.
        error: String,
    },
    /// The foreign function sets `errno`; checked immediately after the call.
    Errno {
        /// Name of the Nexa error enum.
        error: String,
    },
    /// The foreign function reports errors through an out-parameter.
    OutParam {
        /// Parameter name that carries the error.
        param: String,
        /// Name of the Nexa error enum.
        error: String,
    },
}

impl ErrorTranslation {
    /// Nexa error type produced by this translation.
    pub fn nexa_error(&self) -> &str {
        match self {
            Self::StatusCode { error, .. }
            | Self::TaggedStruct { error, .. }
            | Self::Errno { error }
            | Self::OutParam { error, .. } => error,
        }
    }
}

/// Threading constraint of a foreign call or callback.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub enum ThreadConstraint {
    /// Callable from any thread, including concurrently.
    AnyThread,
    /// Must run on the thread that created the handle (JNI, most GUI toolkits).
    CreatorThread,
    /// Must run on the main/UI thread.
    MainThread,
    /// Blocks; must not be called from an event loop thread.
    BlockingCaller,
}

impl ThreadConstraint {
    /// NIDL/descriptor spelling.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::AnyThread => "any",
            Self::CreatorThread => "creator-thread",
            Self::MainThread => "main-thread",
            Self::BlockingCaller => "blocking",
        }
    }

    /// Parses the NIDL spelling.
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "any" | "any-thread" => Some(Self::AnyThread),
            "creator-thread" => Some(Self::CreatorThread),
            "main-thread" => Some(Self::MainThread),
            "blocking" => Some(Self::BlockingCaller),
            _ => None,
        }
    }
}

/// A parameter of a foreign function.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ParamSpec {
    /// Parameter name.
    pub name: String,
    /// Parameter type.
    pub ty: CType,
    /// Ownership qualifier (required for every non-scalar parameter).
    pub ownership: Ownership,
    /// `true` when the parameter is optional (`nullptr` allowed).
    pub nullable: bool,
}

/// A foreign function declaration.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ForeignFunction {
    /// Nexa-visible name.
    pub name: String,
    /// Exact C symbol name.
    pub symbol: String,
    /// Parameters in ABI order.
    pub params: Vec<ParamSpec>,
    /// Result type (`CType::Void` for no result).
    pub ret: CType,
    /// Ownership of the returned value.
    pub ret_ownership: Ownership,
    /// Error translation contract, if the call can fail.
    pub error: Option<ErrorTranslation>,
    /// Threading constraint.
    pub thread: ThreadConstraint,
    /// `true` for `async` NIDL declarations (lowered to a callback/future
    /// bridge outside the bare C ABI).
    pub is_async: bool,
    /// Callback parameters of this function.
    pub callbacks: Vec<CallbackModel>,
    /// Optional destructor symbol for `take` returns.
    pub destructor: Option<String>,
    /// Source mapping of the foreign declaration.
    pub mapping: Option<SourceMapping>,
}

impl ForeignFunction {
    /// Validates the declaration against the boundary rules.
    pub fn validate(&self) -> Vec<InteropDiagnostic> {
        let mut out = Vec::new();
        let mut names = BTreeSet::new();
        for p in &self.params {
            if !names.insert(p.name.as_str()) {
                out.push(
                    InteropDiagnostic::new(
                        E_INTEROP_DECL,
                        format!("duplicate parameter `{}`", p.name),
                    )
                    .with_item(&self.name),
                );
            }
            if let Err(d) = boundary_rule(&p.ty, p.ownership, self.destructor.as_deref()) {
                out.push(d.with_item(format!("{}::{}", self.name, p.name)));
            }
            if p.nullable && !matches!(p.ty, CType::Pointer { .. } | CType::Opaque(_)) {
                out.push(
                    InteropDiagnostic::new(
                        E_INTEROP_DECL,
                        format!(
                            "parameter `{}` is nullable but `{}` is not a pointer",
                            p.name,
                            p.ty.nexa_spelling()
                        ),
                    )
                    .with_item(&self.name),
                );
            }
        }
        if let Err(d) = boundary_rule(&self.ret, self.ret_ownership, self.destructor.as_deref()) {
            out.push(d.with_item(format!("{}::return", self.name)));
        }
        if self.is_async {
            out.push(
                InteropDiagnostic::new(
                    E_INTEROP_UNSUPPORTED,
                    "async foreign functions are not callable through the bare C ABI; the NIDL generator emits a callback/future bridge instead",
                )
                .with_item(&self.name),
            );
        }
        for cb in &self.callbacks {
            out.extend(cb.validate().into_iter().map(|d| d.with_item(&self.name)));
        }
        out
    }
}

/// Model of a C callback that Nexa provides to a foreign library.
///
/// Nexa function *types* describe Nexa callables with borrowed parameters and
/// therefore are not C function pointers. A callback is instead expressed as a
/// C function pointer plus an opaque `user_data` pointer, with a generated
/// dispatcher (`<prefix>_dispatch_<name>`) that converts the C values and calls
/// back into the Nexa export registered for that id. The dispatcher is emitted
/// by the NIDL generator as C source; see `docs/interop/NIDL.md`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CallbackModel {
    /// Nexa-visible callback name.
    pub name: String,
    /// Parameters the foreign library passes to the callback.
    pub params: Vec<ParamSpec>,
    /// Callback result type.
    pub ret: CType,
    /// `true` when the callback receives an opaque `user_data` pointer.
    pub user_data: bool,
    /// Thread on which the foreign library invokes the callback.
    pub invoked_on: ThreadConstraint,
    /// Whether the library may invoke the callback after the registering call
    /// returns (requires an explicit unregister function).
    pub outlives_call: bool,
    /// Name of the foreign function that unregisters the callback, required
    /// when [`CallbackModel::outlives_call`] is `true`.
    pub unregister: Option<String>,
}

impl CallbackModel {
    /// Validates the callback contract.
    pub fn validate(&self) -> Vec<InteropDiagnostic> {
        let mut out = Vec::new();
        for p in &self.params {
            if let Err(d) = boundary_rule(&p.ty, p.ownership, None) {
                out.push(d.with_item(format!("callback {}::{}", self.name, p.name)));
            }
        }
        if let Err(d) = boundary_rule(&self.ret, Ownership::Copy, None) {
            out.push(d.with_item(format!("callback {}::return", self.name)));
        }
        if self.outlives_call && self.unregister.is_none() {
            out.push(
                InteropDiagnostic::new(
                    E_INTEROP_UNSUPPORTED,
                    "a callback that outlives its registering call needs an unregister function; otherwise the foreign library can invoke freed Nexa state",
                )
                .with_item(&self.name),
            );
        }
        if !self.user_data && self.outlives_call {
            out.push(
                InteropDiagnostic::new(
                    E_INTEROP_OWNERSHIP,
                    "callbacks that outlive the call must carry a user_data pointer to identify their Nexa closure",
                )
                .with_item(&self.name),
            );
        }
        out
    }
}

/// How a foreign library is linked.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub enum LinkKind {
    /// Static archive (`.a`).
    Static,
    /// Shared object (`.so`/`.dylib`/`.dll`).
    Dynamic,
    /// Framework (`-framework` on Apple platforms).
    Framework,
}

impl LinkKind {
    /// Parses a `#[link(kind = "...")]` value.
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "static" => Some(Self::Static),
            "dynamic" | "shared" => Some(Self::Dynamic),
            "framework" => Some(Self::Framework),
            _ => None,
        }
    }

    /// Spelling used in descriptors.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Static => "static",
            Self::Dynamic => "dynamic",
            Self::Framework => "framework",
        }
    }
}

/// A link dependency declared by foreign declarations.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LinkDependency {
    /// Library name (`-l<name>`).
    pub name: String,
    /// Link kind.
    pub kind: LinkKind,
    /// Search path (`-L<path>`) or direct object/archive path.
    pub path: Option<PathBuf>,
    /// Span of the attribute that declared the dependency.
    pub span: Option<Span>,
}

impl LinkDependency {
    /// Returns the linker arguments this dependency expands to.
    pub fn linker_args(&self) -> Vec<String> {
        let mut args = Vec::new();
        if let Some(path) = &self.path {
            if path.extension().is_some_and(|e| e == "a" || e == "o") {
                // A direct archive/object path already names the object; adding
                // `-l<name>` on top would make the linker search again and can
                // silently pick a different library.
                return vec![path.display().to_string()];
            }
            args.push(format!("-L{}", path.display()));
        }
        if !self.name.is_empty() {
            args.push(format!("-l{}", self.name));
        }
        args
    }
}

/// A runtime dependency that is not a link-time requirement.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RuntimeDependency {
    /// Runtime name (`node`, `jvm`, `python3`, …).
    pub runtime: String,
    /// Minimum supported version, if known.
    pub min_version: Option<String>,
    /// Why the dependency exists.
    pub reason: String,
    /// Whether the dependency is optional for the minimal runtime.
    pub optional: bool,
}

/// Source mapping from a foreign symbol back to the Nexa declaration.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SourceMapping {
    /// C symbol.
    pub symbol: String,
    /// Nexa diagnostic/source file id.
    pub file: u32,
    /// Byte offset of the declaration start.
    pub start: u32,
    /// Byte offset of the declaration end.
    pub end: u32,
    /// Generated wrapper name, when one is emitted.
    pub wrapper: Option<String>,
}

/// Complete ABI descriptor for one contract.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AbiDescriptor {
    /// Package name (`vendor:name`).
    pub package: String,
    /// Package version.
    pub version: String,
    /// ABI family the descriptor was generated for.
    pub abi: AbiFamily,
    /// Foreign functions.
    pub functions: Vec<ForeignFunction>,
    /// Shared `repr(C)` structs.
    pub structs: Vec<StructType>,
    /// Error enums emitted for Nexa callers.
    pub errors: Vec<(String, Vec<String>)>,
    /// Link dependencies.
    pub links: Vec<LinkDependency>,
    /// Runtime dependencies.
    pub runtime: Vec<RuntimeDependency>,
}

impl AbiDescriptor {
    /// Validates the whole descriptor, including layout consistency.
    pub fn validate(&self) -> Vec<InteropDiagnostic> {
        let mut out = Vec::new();
        let mut struct_names = BTreeSet::new();
        for s in &self.structs {
            if !struct_names.insert(s.nexa_name.as_str()) {
                out.push(
                    InteropDiagnostic::new(
                        E_INTEROP_DECL,
                        format!("duplicate record `{}`", s.nexa_name),
                    )
                    .with_item(&s.nexa_name),
                );
            }
            if let Err(d) = s.layout() {
                out.push(d);
            }
        }
        let mut fns = BTreeSet::new();
        for f in &self.functions {
            if !fns.insert(f.name.as_str()) {
                out.push(
                    InteropDiagnostic::new(
                        E_INTEROP_DECL,
                        format!("duplicate function `{}`", f.name),
                    )
                    .with_item(&f.name),
                );
            }
            out.extend(f.validate());
        }
        for (name, variants) in &self.errors {
            if variants.is_empty() {
                out.push(
                    InteropDiagnostic::new(
                        E_INTEROP_DECL,
                        format!("error enum `{name}` has no variants"),
                    )
                    .with_item(name),
                );
            }
        }
        out
    }

    /// Renders the descriptor as deterministic JSON (schema
    /// [`ABI_DESCRIPTOR_VERSION`]).
    pub fn to_json(&self) -> String {
        let mut out = String::new();
        out.push_str("{\n");
        out.push_str(&format!(
            "  \"schema_version\": {ABI_DESCRIPTOR_VERSION},\n  \"interop_model_version\": {INTEROP_MODEL_VERSION},\n"
        ));
        out.push_str(&format!(
            "  \"package\": \"{}\",\n  \"version\": \"{}\",\n  \"abi\": \"{}\",\n",
            json_escape(&self.package),
            json_escape(&self.version),
            self.abi.name()
        ));
        out.push_str("  \"structs\": [\n");
        for (i, s) in self.structs.iter().enumerate() {
            let layout = s.layout().ok();
            out.push_str("    {\n");
            out.push_str(&format!(
                "      \"name\": \"{}\",\n      \"c_name\": \"{}\",\n",
                json_escape(&s.nexa_name),
                json_escape(&s.c_name)
            ));
            if let Some(l) = &layout {
                out.push_str(&format!(
                    "      \"size\": {},\n      \"align\": {},\n",
                    l.layout.size, l.layout.align
                ));
            }
            out.push_str("      \"fields\": [");
            for (j, f) in s.fields.iter().enumerate() {
                if j > 0 {
                    out.push_str(", ");
                }
                let off = layout
                    .as_ref()
                    .and_then(|l| l.fields.iter().find(|lf| lf.name == f.name))
                    .map(|lf| lf.offset);
                match off {
                    Some(off) => out.push_str(&format!(
                        "{{\"name\": \"{}\", \"type\": \"{}\", \"offset\": {off}}}",
                        json_escape(&f.name),
                        json_escape(&f.ty.c_spelling())
                    )),
                    None => out.push_str(&format!(
                        "{{\"name\": \"{}\", \"type\": \"{}\"}}",
                        json_escape(&f.name),
                        json_escape(&f.ty.c_spelling())
                    )),
                }
            }
            out.push_str("]\n    }");
            if i + 1 < self.structs.len() {
                out.push(',');
            }
            out.push('\n');
        }
        out.push_str("  ],\n  \"errors\": [");
        for (i, (name, variants)) in self.errors.iter().enumerate() {
            if i > 0 {
                out.push_str(", ");
            }
            let vs: Vec<String> = variants
                .iter()
                .map(|v| format!("\"{}\"", json_escape(v)))
                .collect();
            out.push_str(&format!(
                "{{\"name\": \"{}\", \"variants\": [{}]}}",
                json_escape(name),
                vs.join(", ")
            ));
        }
        out.push_str("],\n  \"functions\": [\n");
        for (i, f) in self.functions.iter().enumerate() {
            out.push_str("    {\n");
            out.push_str(&format!(
                "      \"name\": \"{}\",\n      \"symbol\": \"{}\",\n      \"thread\": \"{}\",\n      \"async\": {},\n",
                json_escape(&f.name),
                json_escape(&f.symbol),
                f.thread.as_str(),
                f.is_async
            ));
            out.push_str(&format!(
                "      \"return\": {{\"type\": \"{}\", \"ownership\": \"{}\"}},\n",
                json_escape(&f.ret.c_spelling()),
                f.ret_ownership.as_str()
            ));
            if let Some(err) = &f.error {
                out.push_str(&format!(
                    "      \"error\": \"{}\",\n",
                    json_escape(err.nexa_error())
                ));
            }
            out.push_str("      \"params\": [");
            for (j, p) in f.params.iter().enumerate() {
                if j > 0 {
                    out.push_str(", ");
                }
                out.push_str(&format!(
                    "{{\"name\": \"{}\", \"type\": \"{}\", \"ownership\": \"{}\", \"nullable\": {}}}",
                    json_escape(&p.name),
                    json_escape(&p.ty.c_spelling()),
                    p.ownership.as_str(),
                    p.nullable
                ));
            }
            out.push_str("]\n    }");
            if i + 1 < self.functions.len() {
                out.push(',');
            }
            out.push('\n');
        }
        out.push_str("  ],\n  \"links\": [");
        for (i, l) in self.links.iter().enumerate() {
            if i > 0 {
                out.push_str(", ");
            }
            out.push_str(&format!(
                "{{\"name\": \"{}\", \"kind\": \"{}\"}}",
                json_escape(&l.name),
                l.kind.as_str()
            ));
        }
        out.push_str("],\n  \"runtime\": [");
        for (i, r) in self.runtime.iter().enumerate() {
            if i > 0 {
                out.push_str(", ");
            }
            out.push_str(&format!(
                "{{\"runtime\": \"{}\", \"optional\": {}}}",
                json_escape(&r.runtime),
                r.optional
            ));
        }
        out.push_str("]\n}\n");
        out
    }

    /// Emits compile-time C layout assertions for every struct in the
    /// descriptor. Placing these in a generated header makes layout drift a
    /// compile error on the foreign side instead of memory corruption.
    pub fn c_layout_assertions(&self, prefix: &str) -> String {
        let mut out = String::new();
        for s in &self.structs {
            let Ok(l) = s.layout() else { continue };
            out.push_str(&format!(
                "_Static_assert(sizeof(struct {}) == {}u, \"{prefix}: size of {} drifted\");\n",
                s.c_name, l.layout.size, s.nexa_name
            ));
            out.push_str(&format!(
                "_Static_assert(_Alignof(struct {}) == {}u, \"{prefix}: alignment of {} drifted\");\n",
                s.c_name, l.layout.align, s.nexa_name
            ));
            for f in &l.fields {
                out.push_str(&format!(
                    "_Static_assert(offsetof(struct {}, {}) == {}u, \"{prefix}: offset of {}.{} drifted\");\n",
                    s.c_name, f.name, f.offset, s.nexa_name, f.name
                ));
            }
        }
        out
    }
}

fn json_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Link metadata collected from Nexa source attributes.
// ---------------------------------------------------------------------------

/// Collects `#[link(...)]` metadata from every parsed source unit.
///
/// Recognised forms:
///
/// ```nx
/// #[link(name = "mathkit", kind = "static", path = "build")]
/// extern "C" { ... }
/// ```
///
/// `kind` defaults to `dynamic`. Unknown argument names, missing names, and
/// malformed kinds are reported as [`E_INTEROP_LINK`] diagnostics: the driver
/// never guesses a library name.
pub fn collect_link_directives(
    programs: &[Program],
) -> (Vec<LinkDependency>, Vec<InteropDiagnostic>) {
    let mut links = Vec::new();
    let mut diagnostics = Vec::new();
    for program in programs {
        collect_links_in_items(&program.items, &mut links, &mut diagnostics);
    }
    (links, diagnostics)
}

fn collect_links_in_items(
    items: &[nexa_ast::Item],
    links: &mut Vec<LinkDependency>,
    diagnostics: &mut Vec<InteropDiagnostic>,
) {
    for item in items {
        match &item.kind {
            ItemKind::Extern(_) => {
                for attr in &item.attributes {
                    if attr.path.segments.last().map(String::as_str) != Some("link") {
                        continue;
                    }
                    match parse_link_attribute(attr) {
                        Ok(link) => {
                            if links.iter().any(|l| {
                                l.name == link.name && l.kind == link.kind && l.path == link.path
                            }) {
                                continue;
                            }
                            links.push(link);
                        }
                        Err(d) => diagnostics.push(d.with_span(attr.span)),
                    }
                }
            }
            ItemKind::Module(m) => {
                if let Some(body) = &m.body {
                    collect_links_in_items(body, links, diagnostics);
                }
            }
            _ => {}
        }
    }
}

fn parse_link_attribute(attr: &Attribute) -> Result<LinkDependency, InteropDiagnostic> {
    let mut name: Option<String> = None;
    let mut kind: Option<LinkKind> = None;
    let mut path: Option<PathBuf> = None;
    for arg in &attr.arguments {
        let key = arg.path.segments.last().map(String::as_str).unwrap_or("");
        let value = arg.value.as_ref();
        let text = match value {
            // Attribute string literals may retain their quotes depending on the
            // surface syntax; normalise before interpreting them.
            Some(AttributeValue::String(s)) | Some(AttributeValue::Name(s)) => {
                s.trim_matches('"').to_string()
            }
            Some(other) => {
                return Err(InteropDiagnostic::new(
                    E_INTEROP_LINK,
                    format!("`#[link({key} = ...)]` expects a string, found {other:?}"),
                ));
            }
            None => {
                return Err(InteropDiagnostic::new(
                    E_INTEROP_LINK,
                    format!("`#[link({key})]` is missing a value"),
                ));
            }
        };
        match key {
            "name" => name = Some(text),
            "kind" => kind = Some(LinkKind::parse(&text).ok_or_else(|| {
                InteropDiagnostic::new(
                    E_INTEROP_LINK,
                    format!(
                        "unknown link kind `{text}` (expected `static`, `dynamic`, or `framework`)"
                    ),
                )
            })?),
            "path" => path = Some(PathBuf::from(text)),
            other => {
                return Err(InteropDiagnostic::new(
                    E_INTEROP_LINK,
                    format!(
                        "unknown `#[link]` argument `{other}` (expected `name`, `kind`, `path`)"
                    ),
                ));
            }
        }
    }
    let name = name.ok_or_else(|| {
        InteropDiagnostic::new(E_INTEROP_LINK, "`#[link(...)]` requires a `name` argument")
    })?;
    Ok(LinkDependency {
        name,
        kind: kind.unwrap_or(LinkKind::Dynamic),
        path,
        span: Some(attr.span),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn struct_ty() -> StructType {
        StructType {
            nexa_name: "Point".into(),
            c_name: "Point".into(),
            fields: vec![
                FieldSpec {
                    name: "x".into(),
                    ty: CType::I32,
                },
                FieldSpec {
                    name: "y".into(),
                    ty: CType::I32,
                },
                FieldSpec {
                    name: "z".into(),
                    ty: CType::F64,
                },
            ],
        }
    }

    #[test]
    fn layout_matches_c_rules() {
        let l = struct_ty().layout().unwrap();
        assert_eq!(l.layout.align, 8);
        assert_eq!(l.layout.size, 16);
        assert_eq!(l.fields[0].offset, 0);
        assert_eq!(l.fields[1].offset, 4);
        assert_eq!(l.fields[2].offset, 8);
    }

    #[test]
    fn nested_struct_and_array_layout() {
        let inner = CType::Struct(Box::new(StructType {
            nexa_name: "Pair".into(),
            c_name: "Pair".into(),
            fields: vec![
                FieldSpec {
                    name: "a".into(),
                    ty: CType::U8,
                },
                FieldSpec {
                    name: "b".into(),
                    ty: CType::U8,
                },
            ],
        }));
        let outer = StructType {
            nexa_name: "Wrap".into(),
            c_name: "Wrap".into(),
            fields: vec![
                FieldSpec {
                    name: "tag".into(),
                    ty: CType::U8,
                },
                FieldSpec {
                    name: "pair".into(),
                    ty: inner.clone(),
                },
                FieldSpec {
                    name: "buf".into(),
                    ty: CType::Array(Box::new(CType::I32), 3),
                },
            ],
        };
        let l = outer.layout().unwrap();
        assert_eq!(l.fields[1].offset, 1);
        assert_eq!(l.fields[2].offset, 4);
        assert_eq!(l.layout.size, 16);
        assert_eq!(l.layout.align, 4);
    }

    #[test]
    fn unsupported_types_are_reported() {
        assert!(CType::from_nexa_spelling("String").is_err());
        assert!(CType::from_nexa_spelling("[I32]").is_err());
        assert!(CType::from_nexa_spelling("I128").is_err());
        assert!(CType::from_nexa_spelling("[I32; 0]").is_err());
        assert_eq!(
            CType::from_nexa_spelling("*const U8").unwrap(),
            CType::Pointer {
                mutable: false,
                inner: Box::new(CType::U8)
            }
        );
    }

    #[test]
    fn ownership_rules_enforced() {
        let ptr = CType::Pointer {
            mutable: true,
            inner: Box::new(CType::U8),
        };
        assert!(boundary_rule(&CType::I32, Ownership::Take, Some("free")).is_err());
        assert!(boundary_rule(&CType::I32, Ownership::Borrow, None).is_err());
        assert!(boundary_rule(&ptr, Ownership::Take, None).is_err());
        assert!(boundary_rule(&ptr, Ownership::Take, Some("free")).is_ok());
        assert!(boundary_rule(&CType::I32, Ownership::Copy, None).is_ok());
        assert!(boundary_rule(&CType::I32, Ownership::Out, None).is_err());
    }

    #[test]
    fn descriptor_json_is_deterministic() {
        let desc = AbiDescriptor {
            package: "nexa:mathkit".into(),
            version: "1.2.0".into(),
            abi: AbiFamily::SysVAmd64,
            functions: vec![ForeignFunction {
                name: "add".into(),
                symbol: "mk_add".into(),
                params: vec![
                    ParamSpec {
                        name: "a".into(),
                        ty: CType::I32,
                        ownership: Ownership::Copy,
                        nullable: false,
                    },
                    ParamSpec {
                        name: "b".into(),
                        ty: CType::I32,
                        ownership: Ownership::Copy,
                        nullable: false,
                    },
                ],
                ret: CType::I32,
                ret_ownership: Ownership::Copy,
                error: None,
                thread: ThreadConstraint::AnyThread,
                is_async: false,
                callbacks: Vec::new(),
                destructor: None,
                mapping: None,
            }],
            structs: vec![struct_ty()],
            errors: vec![("MathError".into(), vec!["BadInput".into()])],
            links: vec![LinkDependency {
                name: "mathkit".into(),
                kind: LinkKind::Static,
                path: None,
                span: None,
            }],
            runtime: vec![RuntimeDependency {
                runtime: "python3".into(),
                min_version: Some("3.8".into()),
                reason: "optional ctypes consumer".into(),
                optional: true,
            }],
        };
        let a = desc.to_json();
        let b = desc.to_json();
        assert_eq!(a, b);
        assert!(a.contains("\"schema_version\": 1"));
        assert!(a.contains("\"size\": 16"));
        assert!(a.contains("\"symbol\": \"mk_add\""));
        assert!(desc.validate().is_empty());
        let asserts = desc.c_layout_assertions("mk");
        assert!(asserts.contains("sizeof(struct Point) == 16u"));
        assert!(asserts.contains("offsetof(struct Point, z) == 8u"));
    }

    #[test]
    fn callback_lifetime_rules() {
        let cb = CallbackModel {
            name: "on_event".into(),
            params: vec![ParamSpec {
                name: "code".into(),
                ty: CType::I32,
                ownership: Ownership::Copy,
                nullable: false,
            }],
            ret: CType::Void,
            user_data: false,
            invoked_on: ThreadConstraint::AnyThread,
            outlives_call: true,
            unregister: None,
        };
        let diags = cb.validate();
        assert!(diags.iter().any(|d| d.message.contains("unregister")));
        assert!(diags.iter().any(|d| d.message.contains("user_data")));
    }

    #[test]
    fn error_translation_names_error_type() {
        let e = ErrorTranslation::StatusCode {
            status: CType::I32,
            success: 0,
            error: "MathError".into(),
        };
        assert_eq!(e.nexa_error(), "MathError");
    }
}
