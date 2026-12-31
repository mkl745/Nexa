//! Core MIR data structures (monomorphized types, CFG, places, statements, terminators).

use std::collections::{BTreeMap, BTreeSet};

use nexa_ast::ParamMode;
use nexa_sema::types::DefId;
use nexa_source::Span;

/// Interned monomorphized MIR type handle.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct MirTyId(pub u32);

/// Concrete (monomorphized) algebraic data type (struct or enum) handle.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AdtId(pub u32);

/// Monomorphized MIR function handle.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct MirFnId(pub u32);

/// Foreign `extern` function handle.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ExternId(pub u32);

/// Closure environment descriptor handle.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ClosureId(pub u32);

/// Function-local slot index (`_0` is always the return place; `1..=arg_count`
/// are parameters; higher slots are user bindings and temporaries).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct LocalId(pub u32);

/// Basic block index within a [`MirFn`] (`bb0` is the entry block).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BlockId(pub u32);

/// Monomorphized MIR type (no inference variables, no generic parameters).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum MirTy {
    Unit,
    Never,
    Bool,
    I8,
    I16,
    I32,
    I64,
    I128,
    Isize,
    U8,
    U16,
    U32,
    U64,
    U128,
    Usize,
    F32,
    F64,
    Char,
    /// Borrowed UTF-8 byte slice `{ const uint8_t *ptr; size_t len; }`.
    Str,
    /// Owned growable UTF-8 string `{ uint8_t *ptr; size_t len; size_t cap; }`.
    String,
    /// Fixed-size inline array `[T; N]`.
    Array(MirTyId, u64),
    /// Shared borrowed slice view `borrow [T]`.
    Slice(MirTyId),
    /// Exclusive mutable slice view `mut [T]`.
    MutSlice(MirTyId),
    /// Owned growable typed vector `Vec<T>`.
    Vec(MirTyId),
    /// Unique heap allocation `Box<T>`.
    Box(MirTyId),
    /// Atomic reference-counted pointer `Shared<T>`.
    Shared(MirTyId),
    /// Interior-mutable mutex wrapper `Mutex<T>`.
    Mutex(MirTyId),
    /// Scoped mutable lock guard `LockGuard<T>`.
    LockGuard(MirTyId),
    /// Integer range `{ start: T, end: T, inclusive: Bool }`.
    Range(MirTyId),
    /// Tuple `(T0, T1, ...)`.
    Tuple(Vec<MirTyId>),
    /// Concrete monomorphized struct or enum (including `Option<T>`, `Result<T, E>`).
    Adt(AdtId),
    /// Shared reference `borrow T` (for sized `T`).
    Ref(MirTyId),
    /// Exclusive reference `mut T` (for sized `T`).
    MutRef(MirTyId),
    /// Raw FFI pointer `*const T` / `*mut T`.
    RawPtr {
        mutable: bool,
        inner: MirTyId,
    },
    /// Function pointer `fn(A, B) -> R`.
    FnPtr {
        params: Vec<MirTyId>,
        ret: MirTyId,
    },
    /// Concrete closure environment struct.
    Closure(ClosureId),
    /// Opaque async state-machine handle (Phase 8 `nxr-async`).
    Future(MirTyId),
    /// Unsized bare slice (illegal as a by-value local; caught by verifier).
    UnsizedSlice(MirTyId),
    /// Poison/error type (always rejected by verifier).
    Error,
}

/// Interned arena of monomorphized MIR types and ADTs.
#[derive(Clone, Debug, Default)]
pub struct MirTypeArena {
    types: Vec<MirTy>,
    index: BTreeMap<MirTy, MirTyId>,
    pub adts: Vec<AdtDef>,
    pub closures: Vec<ClosureDef>,
}

impl MirTypeArena {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn intern(&mut self, ty: MirTy) -> MirTyId {
        if let Some(&id) = self.index.get(&ty) {
            return id;
        }
        let id = MirTyId(self.types.len() as u32);
        self.types.push(ty.clone());
        self.index.insert(ty, id);
        id
    }

    pub fn get(&self, id: MirTyId) -> &MirTy {
        &self.types[id.0 as usize]
    }

    pub fn try_get(&self, id: MirTyId) -> Option<&MirTy> {
        self.types.get(id.0 as usize)
    }

    pub fn all_types(&self) -> &[MirTy] {
        &self.types
    }

    pub fn len(&self) -> usize {
        self.types.len()
    }

    pub fn is_empty(&self) -> bool {
        self.types.is_empty()
    }

    pub fn find_ty(&self, ty: &MirTy) -> Option<MirTyId> {
        self.index.get(ty).copied()
    }

    pub fn adt(&self, id: AdtId) -> &AdtDef {
        &self.adts[id.0 as usize]
    }

    pub fn try_adt(&self, id: AdtId) -> Option<&AdtDef> {
        self.adts.get(id.0 as usize)
    }

    pub fn closure(&self, id: ClosureId) -> &ClosureDef {
        &self.closures[id.0 as usize]
    }

    pub fn try_closure(&self, id: ClosureId) -> Option<&ClosureDef> {
        self.closures.get(id.0 as usize)
    }

    pub fn is_int(&self, id: MirTyId) -> bool {
        matches!(
            self.try_get(id),
            Some(
                MirTy::I8
                    | MirTy::I16
                    | MirTy::I32
                    | MirTy::I64
                    | MirTy::I128
                    | MirTy::Isize
                    | MirTy::U8
                    | MirTy::U16
                    | MirTy::U32
                    | MirTy::U64
                    | MirTy::U128
                    | MirTy::Usize
            )
        )
    }

    pub fn is_signed_int(&self, id: MirTyId) -> bool {
        matches!(
            self.try_get(id),
            Some(MirTy::I8 | MirTy::I16 | MirTy::I32 | MirTy::I64 | MirTy::I128 | MirTy::Isize)
        )
    }

    pub fn is_float(&self, id: MirTyId) -> bool {
        matches!(self.try_get(id), Some(MirTy::F32 | MirTy::F64))
    }

    pub fn is_numeric(&self, id: MirTyId) -> bool {
        self.is_int(id) || self.is_float(id)
    }

    pub fn is_scalar_switchable(&self, id: MirTyId) -> bool {
        self.is_int(id) || matches!(self.try_get(id), Some(MirTy::Bool | MirTy::Char))
    }

    pub fn is_unit(&self, id: MirTyId) -> bool {
        matches!(self.try_get(id), Some(MirTy::Unit))
    }

    pub fn is_never(&self, id: MirTyId) -> bool {
        matches!(self.try_get(id), Some(MirTy::Never))
    }

    pub fn is_ref(&self, id: MirTyId) -> bool {
        matches!(self.try_get(id), Some(MirTy::Ref(_) | MirTy::MutRef(_)))
    }

    pub fn is_mut_ref(&self, id: MirTyId) -> bool {
        matches!(self.try_get(id), Some(MirTy::MutRef(_)))
    }

    pub fn is_view(&self, id: MirTyId) -> bool {
        matches!(
            self.try_get(id),
            Some(
                MirTy::Str
                    | MirTy::Slice(_)
                    | MirTy::MutSlice(_)
                    | MirTy::Ref(_)
                    | MirTy::MutRef(_)
                    | MirTy::LockGuard(_)
            )
        )
    }

    /// Whether a type is `Copy` in MIR (safe to pass via [`Operand::Copy`]).
    ///
    /// Note: non-dropping structs/enums are treated as `Copy` in MIR when they
    /// carry `is_copy` (derived `Copy` or `Option`/`Result` of `Copy` or unit
    /// enums), while owned heap types (`String`, `Vec`, `Box`, `Shared`) and
    /// `Drop`-implementing types are strictly `!Copy`.
    pub fn is_copy(&self, id: MirTyId) -> bool {
        let mut seen = BTreeSet::new();
        self.is_copy_inner(id, &mut seen)
    }

    fn is_copy_inner(&self, id: MirTyId, seen: &mut BTreeSet<MirTyId>) -> bool {
        if !seen.insert(id) {
            return false;
        }
        let res = match self.try_get(id) {
            Some(
                MirTy::Unit
                | MirTy::Never
                | MirTy::Bool
                | MirTy::I8
                | MirTy::I16
                | MirTy::I32
                | MirTy::I64
                | MirTy::I128
                | MirTy::Isize
                | MirTy::U8
                | MirTy::U16
                | MirTy::U32
                | MirTy::U64
                | MirTy::U128
                | MirTy::Usize
                | MirTy::F32
                | MirTy::F64
                | MirTy::Char
                | MirTy::Str
                | MirTy::Slice(_)
                | MirTy::Ref(_)
                | MirTy::RawPtr { .. }
                | MirTy::FnPtr { .. },
            ) => true,
            Some(MirTy::Range(inner)) | Some(MirTy::Array(inner, _)) => {
                self.is_copy_inner(*inner, seen)
            }
            Some(MirTy::Tuple(elems)) => elems.iter().all(|e| self.is_copy_inner(*e, seen)),
            Some(MirTy::Adt(adt_id)) => self
                .try_adt(*adt_id)
                .is_some_and(|a| a.is_copy && a.drop_fn.is_none()),
            Some(MirTy::Closure(cid)) => self
                .try_closure(*cid)
                .is_some_and(|c| c.env_fields.is_empty()),
            _ => false,
        };
        seen.remove(&id);
        res
    }

    /// Whether dropping a value of type `id` runs runtime cleanup.
    pub fn needs_drop(&self, id: MirTyId) -> bool {
        let mut seen = BTreeSet::new();
        self.needs_drop_inner(id, &mut seen)
    }

    fn needs_drop_inner(&self, id: MirTyId, seen: &mut BTreeSet<MirTyId>) -> bool {
        if !seen.insert(id) {
            return false;
        }
        let res = match self.try_get(id) {
            Some(
                MirTy::String
                | MirTy::Vec(_)
                | MirTy::Box(_)
                | MirTy::Shared(_)
                | MirTy::LockGuard(_)
                // A future owns its heap frame and must be dropped or spawned.
                | MirTy::Future(_),
            ) => true,
            Some(MirTy::Mutex(inner)) => self.needs_drop_inner(*inner, seen),
            Some(MirTy::Array(inner, len)) => *len > 0 && self.needs_drop_inner(*inner, seen),
            Some(MirTy::Tuple(elems)) => elems.iter().any(|e| self.needs_drop_inner(*e, seen)),
            Some(MirTy::Closure(cid)) => self.try_closure(*cid).is_some_and(|c| {
                c.env_fields
                    .iter()
                    .any(|f| self.needs_drop_inner(f.ty, seen))
            }),
            Some(MirTy::Adt(adt_id)) => self.try_adt(*adt_id).is_some_and(|a| {
                // Handler is an opaque uint64_t in C but an owning language
                // value: scope cleanup must release its runtime table ref.
                let is_handler = a.display_name.split('<').next() == Some("Handler");
                is_handler
                    || a.drop_fn.is_some()
                    || a.fields.iter().any(|f| self.needs_drop_inner(f.ty, seen))
                    || a.variants
                        .iter()
                        .any(|v| v.fields.iter().any(|t| self.needs_drop_inner(*t, seen)))
            }),
            _ => false,
        };
        seen.remove(&id);
        res
    }

    /// Whether `id` is permitted directly across an `extern "C"` ABI boundary.
    pub fn is_ffi_safe(&self, id: MirTyId) -> bool {
        match self.try_get(id) {
            Some(
                MirTy::Unit
                | MirTy::Bool
                | MirTy::I8
                | MirTy::I16
                | MirTy::I32
                | MirTy::I64
                | MirTy::Isize
                | MirTy::U8
                | MirTy::U16
                | MirTy::U32
                | MirTy::U64
                | MirTy::Usize
                | MirTy::F32
                | MirTy::F64
                | MirTy::RawPtr { .. },
            ) => true,
            Some(MirTy::FnPtr { params, ret }) => {
                params.iter().all(|p| self.is_ffi_safe(*p)) && self.is_ffi_safe(*ret)
            }
            Some(MirTy::Adt(adt_id)) => self.try_adt(*adt_id).is_some_and(|a| {
                a.repr_c
                    && a.kind == AdtKind::Struct
                    && a.fields.iter().all(|f| self.is_ffi_safe(f.ty))
            }),
            _ => false,
        }
    }

    pub fn format(&self, id: MirTyId) -> String {
        match self.try_get(id) {
            None => format!("<bad-ty:{}>", id.0),
            Some(MirTy::Unit) => "()".into(),
            Some(MirTy::Never) => "!".into(),
            Some(MirTy::Bool) => "Bool".into(),
            Some(MirTy::I8) => "I8".into(),
            Some(MirTy::I16) => "I16".into(),
            Some(MirTy::I32) => "I32".into(),
            Some(MirTy::I64) => "I64".into(),
            Some(MirTy::I128) => "I128".into(),
            Some(MirTy::Isize) => "Isize".into(),
            Some(MirTy::U8) => "U8".into(),
            Some(MirTy::U16) => "U16".into(),
            Some(MirTy::U32) => "U32".into(),
            Some(MirTy::U64) => "U64".into(),
            Some(MirTy::U128) => "U128".into(),
            Some(MirTy::Usize) => "Usize".into(),
            Some(MirTy::F32) => "F32".into(),
            Some(MirTy::F64) => "F64".into(),
            Some(MirTy::Char) => "Char".into(),
            Some(MirTy::Str) => "str".into(),
            Some(MirTy::String) => "String".into(),
            Some(MirTy::Array(t, n)) => format!("[{}; {n}]", self.format(*t)),
            Some(MirTy::Slice(t)) => format!("borrow [{}]", self.format(*t)),
            Some(MirTy::MutSlice(t)) => format!("mut [{}]", self.format(*t)),
            Some(MirTy::Vec(t)) => format!("Vec<{}>", self.format(*t)),
            Some(MirTy::Box(t)) => format!("Box<{}>", self.format(*t)),
            Some(MirTy::Shared(t)) => format!("Shared<{}>", self.format(*t)),
            Some(MirTy::Mutex(t)) => format!("Mutex<{}>", self.format(*t)),
            Some(MirTy::LockGuard(t)) => format!("LockGuard<{}>", self.format(*t)),
            Some(MirTy::Range(t)) => format!("Range<{}>", self.format(*t)),
            Some(MirTy::Tuple(es)) => {
                let s: Vec<_> = es.iter().map(|e| self.format(*e)).collect();
                format!("({})", s.join(", "))
            }
            Some(MirTy::Adt(id)) => self
                .try_adt(*id)
                .map(|a| a.display_name.clone())
                .unwrap_or_else(|| format!("<bad-adt:{}>", id.0)),
            Some(MirTy::Ref(t)) => format!("&{}", self.format(*t)),
            Some(MirTy::MutRef(t)) => format!("&mut {}", self.format(*t)),
            Some(MirTy::RawPtr { mutable, inner }) => {
                format!(
                    "*{} {}",
                    if *mutable { "mut" } else { "const" },
                    self.format(*inner)
                )
            }
            Some(MirTy::FnPtr { params, ret }) => {
                let ps: Vec<_> = params.iter().map(|p| self.format(*p)).collect();
                format!("fn({}) -> {}", ps.join(", "), self.format(*ret))
            }
            Some(MirTy::Closure(cid)) => format!("closure#{}", cid.0),
            Some(MirTy::Future(t)) => format!("Future<{}>", self.format(*t)),
            Some(MirTy::UnsizedSlice(t)) => format!("unsized [{}]", self.format(*t)),
            Some(MirTy::Error) => "<error>".into(),
        }
    }
}

/// Struct or enum discriminator.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AdtKind {
    Struct,
    Enum,
}

/// Special semantic role of builtin nominal ADTs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AdtRole {
    User,
    Option,
    Result,
    IoError,
    TryFromError,
    Opaque,
}

#[derive(Clone, Debug)]
pub struct AdtField {
    pub name: String,
    pub ty: MirTyId,
}

#[derive(Clone, Debug)]
pub struct AdtVariant {
    pub name: String,
    pub fields: Vec<MirTyId>,
}

/// Monomorphized struct or tagged enum definition.
#[derive(Clone, Debug)]
pub struct AdtDef {
    pub id: AdtId,
    /// Original nominal definition identity, retained for builtin policies.
    pub source_def: Option<DefId>,
    /// Monomorphized arguments retained even for opaque or fieldless ADTs.
    pub type_args: Vec<MirTyId>,
    pub display_name: String,
    pub c_name: String,
    pub kind: AdtKind,
    pub role: AdtRole,
    pub fields: Vec<AdtField>,
    pub variants: Vec<AdtVariant>,
    pub is_copy: bool,
    pub repr_c: bool,
    pub drop_fn: Option<MirFnId>,
    pub span: Span,
}

/// One captured slot inside a closure environment struct.
#[derive(Clone, Debug)]
pub struct ClosureField {
    pub name: String,
    pub ty: MirTyId,
}

/// Concrete closure definition.
#[derive(Clone, Debug)]
pub struct ClosureDef {
    pub id: ClosureId,
    pub env_fields: Vec<ClosureField>,
    pub param_tys: Vec<MirTyId>,
    pub ret_ty: MirTyId,
    pub call_fn: MirFnId,
    pub span: Span,
}

/// Foreign `extern` function declaration.
#[derive(Clone, Debug)]
pub struct ExternDecl {
    pub id: ExternId,
    pub name: String,
    pub abi: String,
    pub params: Vec<MirTyId>,
    pub ret: MirTyId,
    pub span: Span,
}

/// Linkage / symbol visibility of a MIR function.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Linkage {
    Internal,
    Exported,
}

/// State-machine analysis summary for an `async fn` (ADR-0011).
///
/// Generated C lowers an `async fn` to a heap frame plus a poll/drop pair
/// (9B.5b; `docs/runtime/RUNTIME_API.md` "Async function lowering"). The frame
/// holds every MIR local, so the summary below describes the shape the C
/// backend uses. Profiles without UI and async support (`core`) still reject
/// `Suspend` with `E0801`.
#[derive(Clone, Debug)]
pub struct AsyncFrameInfo {
    /// Total state count: `0` = unstarted, `1..=suspend_count` = suspended at
    /// that `Suspend`, `suspend_count + 1` = returned (output valid),
    /// `suspend_count + 2` = output taken by an awaiting caller.
    pub state_count: u32,
    /// Locals live across at least one `.await` suspension point.
    pub captured_locals: Vec<LocalId>,
    /// Output type of the future (`T` in `Future<T>`).
    pub output_ty: MirTyId,
    /// The `Future<T>` type this function's call returns.
    pub future_ty: MirTyId,
    /// `(local, flag)` pairs for locals with a runtime drop flag. The flag is
    /// `true` while the local is initialized; cancellation drops exactly the
    /// flagged locals that are initialized at the suspension point.
    pub drop_flags: Vec<(LocalId, LocalId)>,
}

/// Complete monomorphized MIR program ready for verification and codegen.
#[derive(Clone, Debug, Default)]
pub struct MirProgram {
    pub types: MirTypeArena,
    pub externs: Vec<ExternDecl>,
    pub functions: Vec<MirFn>,
    pub entry: Option<MirFnId>,
}

/// One monomorphized MIR function.
#[derive(Clone, Debug)]
pub struct MirFn {
    pub id: MirFnId,
    pub source_name: String,
    pub module_path: Vec<String>,
    pub mangled_name: String,
    pub linkage: Linkage,
    pub is_entry: bool,
    pub is_async: bool,
    pub async_frame: Option<AsyncFrameInfo>,
    pub arg_count: usize,
    pub locals: Vec<LocalDecl>,
    pub blocks: Vec<BasicBlock>,
    pub span: Span,
}

/// Ownership metadata attached to every MIR local.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OwnershipMeta {
    pub is_copy: bool,
    pub needs_drop: bool,
    pub is_view: bool,
    pub is_temp: bool,
}

/// Declaration of one local slot inside a [`MirFn`].
#[derive(Clone, Debug)]
pub struct LocalDecl {
    pub id: LocalId,
    pub ty: MirTyId,
    pub name: Option<String>,
    pub mutable: bool,
    pub mode: Option<ParamMode>,
    pub ownership: OwnershipMeta,
    pub span: Span,
}

/// One basic block in a function's CFG.
#[derive(Clone, Debug)]
pub struct BasicBlock {
    pub statements: Vec<Statement>,
    pub terminator: Option<Terminator>,
}

/// Memory location rooted at a local.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Place {
    pub local: LocalId,
    pub projections: Vec<Projection>,
}

impl Place {
    pub fn local(local: LocalId) -> Self {
        Self {
            local,
            projections: Vec::new(),
        }
    }

    pub fn is_local(&self) -> bool {
        self.projections.is_empty()
    }

    pub fn project(mut self, proj: Projection) -> Self {
        self.projections.push(proj);
        self
    }
}

/// One projection step on a [`Place`].
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Projection {
    Deref,
    Field(usize, MirTyId),
    Index(LocalId),
    /// Accesses variant payload `variant` field `field` of an enum place.
    VariantField {
        variant: usize,
        field: usize,
        ty: MirTyId,
    },
}

/// Typed compile-time constant in MIR.
#[derive(Clone, Debug, PartialEq)]
pub struct MirConst {
    pub ty: MirTyId,
    pub value: MirConstVal,
}

#[derive(Clone, Debug, PartialEq)]
pub enum MirConstVal {
    Unit,
    Bool(bool),
    Int(i128),
    Uint(u128),
    Float(f64),
    Char(char),
    Str(String),
    Bytes(Vec<u8>),
    FnPtr(MirFnId),
}

/// Value operand consumed by a statement or terminator.
#[derive(Clone, Debug, PartialEq)]
pub enum Operand {
    Copy(Place),
    Move(Place),
    Constant(MirConst),
}

/// Unary operator in MIR.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum MirUnaryOp {
    Not,
    Neg,
    BitNot,
}

/// Binary operator in MIR (short-circuit `&&`/`||` are lowered to CFG branches).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum MirBinaryOp {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    BitAnd,
    BitOr,
    BitXor,
    Shl,
    Shr,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

impl MirBinaryOp {
    /// Whether this operation returns `Bool`.
    pub fn is_comparison(self) -> bool {
        matches!(
            self,
            Self::Eq | Self::Ne | Self::Lt | Self::Le | Self::Gt | Self::Ge
        )
    }

    /// Whether this operation can trap (overflow / div-by-zero / shift-oob) on
    /// integers under default checked semantics.
    pub fn can_trap_int(self) -> bool {
        matches!(
            self,
            Self::Add | Self::Sub | Self::Mul | Self::Div | Self::Rem | Self::Shl | Self::Shr
        )
    }
}

/// Explicit cast kind in MIR.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CastKind {
    IntToInt,
    IntToFloat,
    FloatToInt,
    FloatToFloat,
    CharToU32,
    BoolToInt,
    PtrToPtr,
    RefToRawPtr,
    Reborrow,
    ArrayToSlice,
    ArrayToMutSlice,
    MutSliceToSlice,
    FnToPtr,
}

/// Aggregate construction kind.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum AggregateKind {
    Tuple,
    Array(MirTyId),
    Struct(AdtId),
    EnumVariant(AdtId, usize),
    Closure(ClosureId),
    Range(MirTyId),
}

/// Right-hand side of a MIR [`StatementKind::Assign`].
#[derive(Clone, Debug, PartialEq)]
pub enum Rvalue {
    Use(Operand),
    Ref {
        mutable: bool,
        place: Place,
    },
    AddressOf {
        mutable: bool,
        place: Place,
    },
    UnaryOp(MirUnaryOp, Operand),
    BinaryOp(MirBinaryOp, Operand, Operand),
    Cast {
        kind: CastKind,
        operand: Operand,
        ty: MirTyId,
    },
    Aggregate(AggregateKind, Vec<Operand>),
    Discriminant(Place),
    Len(Place),
}

/// MIR statement with attached source span.
#[derive(Clone, Debug, PartialEq)]
pub struct Statement {
    pub kind: StatementKind,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq)]
pub enum StatementKind {
    Assign(Place, Rvalue),
    StorageLive(LocalId),
    StorageDead(LocalId),
    Drop(Place),
    Nop,
}

/// Runtime failure assertion category.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AssertMessage {
    BoundsCheck,
    DivisionByZero,
    Overflow,
    ShiftOverflow,
    UserAssert,
    Custom(String),
}

/// Builtin runtime operation invoked via [`TerminatorKind::Call`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RuntimeOp {
    /// `std::console::print<T>` returning `Result<(), IoError>`.
    Print(MirTyId),
    /// `std::console::write(str)` returning `Result<(), IoError>`.
    WriteStr,
    /// `String::new() -> String`.
    StringNew,
    /// `String::from(str) -> String`.
    StringFromStr,
    /// `String::len_bytes(&String) -> Usize`.
    StringLenBytes,
    /// `String::is_empty(&String) -> Bool`.
    StringIsEmpty,
    /// `String::as_str(&String) -> str`.
    StringAsStr,
    /// `String::push_str(&mut String, str) -> ()`.
    StringPushStr,
    /// `str::len_bytes(str) -> Usize`.
    StrLenBytes,
    /// `str::is_empty(str) -> Bool`.
    StrIsEmpty,
    /// `str::contains(str, str) -> Bool`.
    StrContains,
    /// `str::starts_with(str, str) -> Bool`.
    StrStartsWith,
    /// `T::to_string(T) -> String`.
    ToString(MirTyId),
    /// `Dst::try_from(Src) -> Result<Dst, TryFromError>`.
    IntTryFrom { src: MirTyId, dst: MirTyId },
    /// `Vec::new() -> Vec<T>`.
    VecNew(MirTyId),
    /// `Vec::push(&mut Vec<T>, T) -> ()`.
    VecPush(MirTyId),
    /// `Vec::pop(&mut Vec<T>) -> Option<T>`.
    VecPop(MirTyId),
    /// `Vec::len(&Vec<T>) -> Usize`.
    VecLen(MirTyId),
    /// `Vec::is_empty(&Vec<T>) -> Bool`.
    VecIsEmpty(MirTyId),
    /// `Vec::get(&Vec<T>, Usize) -> Option<&T>`.
    VecGet(MirTyId),
    /// `Vec` indexing `&mut`/`&` returning `T` (copy) or `*mut T` (raw ptr).
    VecIndexPtr(MirTyId),
    /// `Box::new(T) -> Box<T>`.
    BoxNew(MirTyId),
    /// `Shared::new(T) -> Shared<T>`.
    SharedNew(MirTyId),
    /// `Shared::clone(&Shared<T>) -> Shared<T>`.
    SharedClone(MirTyId),
    /// Ordinary owned `value.clone()` for a supported type `T`; args = `[&T]`
    /// and the fresh destination is the same monomorphized `T`. This is not
    /// trait dispatch and does not change the special Shared/Handler paths.
    OrdinaryClone { ty: MirTyId },
    /// `Mutex::new(T) -> Mutex<T>`.
    MutexNew(MirTyId),
    /// `Mutex::lock(&Mutex<T>) -> LockGuard<T>`.
    MutexLock(MirTyId),
    /// `LockGuard::get_mut(&mut LockGuard<T>) -> &mut T`.
    LockGuardGetMut(MirTyId),
    /// `split_at_mut(mut [T], Usize) -> (mut [T], mut [T])`.
    SplitAtMut(MirTyId),
    /// Unsupported profile runtime feature (e.g. `nxr-async`, `nxr-sys`).
    /// Retained in MIR for inspection; rejected in `core` codegen with `E0801`.
    UnsupportedProfile { feature: String, symbol: String },
    /// `Duration::from_millis(U64) -> Duration` (std::time). ADR-0055
    /// (13C-pending-future-impl-1): the opaque `Duration` ADT carries its
    /// millisecond payload in its single `u64` field (see
    /// `lower::mono_adt`); the value is copied, never dropped.
    DurationFromMillis,
    /// `nxr_async::sleep(Duration) -> Future<()>` — ADR-0055. Suspending
    /// await child: a timer future driven by the pump deadline; the call
    /// site stores a `{ poll, drop, frame, out, size }` shell whose `frame`
    /// is runtime-allocated by `nx_ui_timer_frame_create`.
    Timer,

    // -- UI runtime ops (docs/ui/UI_LANGUAGE.md §9.3; C ABI in
    //    runtime/nexa-ui/nxr_ui.h) ----------------------------------------
    /// Element call head `K(__cσ, props…)` for builtin elements (§9.3.2):
    /// args = `[ctx, prop…]` in declaration order, including `children`.
    UiElement { name: String },
    /// `__ctx.child(slot, key)` → `nx_ui_context_child`.
    UiContextChild,
    /// `__ctx.keyed(key)` → `nx_ui_context_keyed`.
    UiContextKeyed,
    /// `ui::Key::none()` → `nx_ui_key_none`.
    UiKeyNone,
    /// `ui::Key::index(i)` → `nx_ui_key_index`.
    UiKeyIndex,
    /// `ui::Key::from(int)` → `nx_ui_key_from_i64`.
    UiKeyFromI64,
    /// `ui::Key::from(str|String)` → `nx_ui_key_from_str`.
    UiKeyFromStr,
    /// `ui::__state_slot::<T>(ctx, ordinal, thunk)` → `nx_ui_state_slot`
    /// plus a fresh-guarded initializer call; args = `[ctx, ordinal, closure]`,
    /// `T` is the closure's return type.
    UiStateSlot,
    /// `state.get()` → `nx_ui_state_read`; args = `[state]`, dest = `T`.
    UiStateGet,
    /// `state.get_clone()` → read the slot and produce an owned clone.
    /// args = `[state]`; `slot` is the payload `T`, and `dest_type` is the
    /// cloned result type. The lowering invariant is `dest_type == slot`.
    UiStateGetClone { slot: MirTyId, dest_type: MirTyId },
    /// `state.set(v)` → `nx_ui_state_write`; args = `[state, value]`.
    UiStateSet,
    /// `state.replace(v)` → read-then-write: `nx_ui_state_read` into the
    /// destination, then `nx_ui_state_write` of the new value; args =
    /// `[state, value]`, dest = the previous `T` (docs/ui/STATE_MODEL.md
    /// §3.1–3.2). Copy-only in 9B.1a: the destination and the stored value
    /// are independent value copies, so no drop/clone glue is emitted.
    UiStateReplace,
    /// `state.with(f)` → a synchronous typed closure adapter;
    /// args = `[state, closure]`, dest = `R` (docs/ui/STATE_MODEL.md §3).
    /// `slot` is the payload `T`, `closure` is the closure value type, and
    /// `dest_type` is the closure result `R` (not the payload type).
    UiStateWith {
        slot: MirTyId,
        closure: MirTyId,
        dest_type: MirTyId,
    },
    /// Synchronous exclusive slot access; operands [state, closure], result ().
    UiStateUpdate { slot: MirTyId, closure: MirTyId },
    /// `ui::Handler::new(closure)` (rule H) → `nx_ui_handler_new_erased`;
    /// args = `[closure]`, dest = `Handler<E>`.
    UiHandlerNew,
    /// `ui::Handler::new_async(closure)` (rule H, async form; ADR-0056,
    /// 13C-pending-future-impl-2) → `nx_ui_handler_new_erased_async`;
    /// args = `[closure]`, dest = `Handler<E>`. The closure must return
    /// `Future<()>`; on event fire the erased entry spawns the frame on
    /// the owning instance's task scope instead of calling inline.
    UiHandlerNewAsync,
    /// `handler.call(event)` invokes the erased adapter synchronously;
    /// args = `[&handler, event]`, with `event` identifying its concrete ABI type.
    UiHandlerCall { event: MirTyId },
    /// `handler.clone()` adds one reference and yields the same handle (ADR-0020,
    /// `nx_ui_handler_retain`); args = `[&handler]`, dest = `Handler<E>`.
    UiHandlerClone,
    /// `ui::__hook_mount/update/unmount(ctx, closure)` → `nx_ui_hook_set_erased`;
    /// args = `[ctx, closure]`, `kind` is `NX_UI_HOOK_*`.
    UiHook { kind: u8 },
    /// `ui::__spawn(ctx, future)` → `nx_ui_spawn` (9B.5b); args = `[ctx,
    /// future]`, where `future` is a `Future<()>` consumed by the spawn.
    UiSpawn,
}

/// Target of a [`TerminatorKind::Call`].
#[derive(Clone, Debug, PartialEq)]
pub enum Callee {
    Direct(MirFnId),
    Extern(ExternId),
    Indirect(Operand),
    Runtime(RuntimeOp),
}

/// Basic block terminator with attached source span.
#[derive(Clone, Debug, PartialEq)]
pub struct Terminator {
    pub kind: TerminatorKind,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq)]
pub enum TerminatorKind {
    Goto {
        target: BlockId,
    },
    SwitchInt {
        discr: Operand,
        targets: Vec<(u128, BlockId)>,
        otherwise: BlockId,
    },
    Return,
    Unreachable,
    Call {
        func: Callee,
        args: Vec<Operand>,
        destination: Place,
        target: Option<BlockId>,
    },
    Assert {
        cond: Operand,
        expected: bool,
        msg: AssertMessage,
        target: BlockId,
    },
    Abort {
        msg: Operand,
    },
    /// Async suspension point (`.await`). Valid only in `async` functions.
    Suspend {
        value: Operand,
        state: u32,
        destination: Place,
        resume: BlockId,
    },
}

impl TerminatorKind {
    /// Returns all outgoing successor block IDs.
    pub fn successors(&self) -> Vec<BlockId> {
        match self {
            Self::Goto { target } | Self::Assert { target, .. } => vec![*target],
            Self::SwitchInt {
                targets, otherwise, ..
            } => {
                let mut out: Vec<BlockId> = targets.iter().map(|(_, b)| *b).collect();
                out.push(*otherwise);
                out
            }
            Self::Call { target, .. } => target.iter().copied().collect(),
            Self::Suspend { resume, .. } => vec![*resume],
            Self::Return | Self::Unreachable | Self::Abort { .. } => Vec::new(),
        }
    }
}
