//! Core HIR data structures and interned type arena.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use nexa_ast::ParamMode;
use nexa_sema::builtins::{
    DEF_BOX, DEF_MUTEX, DEF_SHARED, DEF_UI_CONTEXT, DEF_UI_STATE, DEF_VEC, TRAIT_DROP,
};
use nexa_sema::symbols::{ModuleId, SymbolId};
use nexa_sema::types::DefId;
use nexa_source::Span;

/// Interned HIR type handle.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct HirTyId(pub u32);

/// Per-function canonical local slot index (`0..param_count` are parameters).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct HirLocalId(pub u32);

/// Reference mutability in HIR.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum HirRefMode {
    Borrow,
    Mut,
}

/// Fully resolved HIR type (no inference variables).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum HirTy {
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
    String,
    Str,
    Tuple(Vec<HirTyId>),
    Array(HirTyId, u64),
    Slice(HirTyId),
    Struct(DefId, Vec<HirTyId>),
    Enum(DefId, Vec<HirTyId>),
    Ref(HirRefMode, HirTyId),
    RawPtr {
        mutable: bool,
        inner: HirTyId,
    },
    FnPtr {
        params: Vec<HirTyId>,
        ret: HirTyId,
    },
    Closure {
        id: u32,
        params: Vec<HirTyId>,
        ret: HirTyId,
    },
    Future(HirTyId),
    Param(u32),
    Error,
}

/// Canonical HIR type interner.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HirTypeArena {
    types: Vec<HirTy>,
    index: BTreeMap<HirTy, HirTyId>,
}

impl HirTypeArena {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn intern(&mut self, ty: HirTy) -> HirTyId {
        if let Some(&id) = self.index.get(&ty) {
            return id;
        }
        let id = HirTyId(self.types.len() as u32);
        self.types.push(ty.clone());
        self.index.insert(ty, id);
        id
    }

    pub fn get(&self, id: HirTyId) -> &HirTy {
        &self.types[id.0 as usize]
    }

    pub fn try_get(&self, id: HirTyId) -> Option<&HirTy> {
        self.types.get(id.0 as usize)
    }

    pub fn len(&self) -> usize {
        self.types.len()
    }

    pub fn is_empty(&self) -> bool {
        self.types.is_empty()
    }

    pub fn is_int(&self, id: HirTyId) -> bool {
        matches!(
            self.get(id),
            HirTy::I8
                | HirTy::I16
                | HirTy::I32
                | HirTy::I64
                | HirTy::I128
                | HirTy::Isize
                | HirTy::U8
                | HirTy::U16
                | HirTy::U32
                | HirTy::U64
                | HirTy::U128
                | HirTy::Usize
        )
    }

    pub fn is_signed_int(&self, id: HirTyId) -> bool {
        matches!(
            self.get(id),
            HirTy::I8 | HirTy::I16 | HirTy::I32 | HirTy::I64 | HirTy::I128 | HirTy::Isize
        )
    }

    pub fn is_float(&self, id: HirTyId) -> bool {
        matches!(self.get(id), HirTy::F32 | HirTy::F64)
    }

    pub fn is_numeric(&self, id: HirTyId) -> bool {
        self.is_int(id) || self.is_float(id)
    }

    /// Strips any leading `Ref` wrappers.
    pub fn strip_refs(&self, mut id: HirTyId) -> HirTyId {
        let mut guard = 0;
        while guard < 16 {
            match self.get(id) {
                HirTy::Ref(_, inner) => {
                    id = *inner;
                    guard += 1;
                }
                _ => break,
            }
        }
        id
    }

    /// Returns whether `ty` contains any unresolved `Error` or generic `Param`.
    pub fn contains_param(&self, id: HirTyId) -> bool {
        match self.get(id) {
            HirTy::Param(_) => true,
            HirTy::Tuple(elems) | HirTy::Struct(_, elems) | HirTy::Enum(_, elems) => {
                elems.iter().any(|e| self.contains_param(*e))
            }
            HirTy::Array(inner, _)
            | HirTy::Slice(inner)
            | HirTy::Ref(_, inner)
            | HirTy::RawPtr { inner, .. }
            | HirTy::Future(inner) => self.contains_param(*inner),
            HirTy::FnPtr { params, ret } | HirTy::Closure { params, ret, .. } => {
                params.iter().any(|p| self.contains_param(*p)) || self.contains_param(*ret)
            }
            _ => false,
        }
    }

    pub fn contains_error(&self, id: HirTyId) -> bool {
        match self.get(id) {
            HirTy::Error => true,
            HirTy::Tuple(elems) | HirTy::Struct(_, elems) | HirTy::Enum(_, elems) => {
                elems.iter().any(|e| self.contains_error(*e))
            }
            HirTy::Array(inner, _)
            | HirTy::Slice(inner)
            | HirTy::Ref(_, inner)
            | HirTy::RawPtr { inner, .. }
            | HirTy::Future(inner) => self.contains_error(*inner),
            HirTy::FnPtr { params, ret } | HirTy::Closure { params, ret, .. } => {
                params.iter().any(|p| self.contains_error(*p)) || self.contains_error(*ret)
            }
            _ => false,
        }
    }

    /// Substitutes generic parameters according to `map`.
    pub fn subst(&mut self, id: HirTyId, map: &BTreeMap<u32, HirTyId>) -> HirTyId {
        if map.is_empty() {
            return id;
        }
        match self.get(id).clone() {
            HirTy::Param(p) => map.get(&p).copied().unwrap_or(id),
            HirTy::Tuple(elems) => {
                let next = elems.into_iter().map(|e| self.subst(e, map)).collect();
                self.intern(HirTy::Tuple(next))
            }
            HirTy::Array(inner, len) => {
                let inner = self.subst(inner, map);
                self.intern(HirTy::Array(inner, len))
            }
            HirTy::Slice(inner) => {
                let inner = self.subst(inner, map);
                self.intern(HirTy::Slice(inner))
            }
            HirTy::Struct(def, args) => {
                let args = args.into_iter().map(|a| self.subst(a, map)).collect();
                self.intern(HirTy::Struct(def, args))
            }
            HirTy::Enum(def, args) => {
                let args = args.into_iter().map(|a| self.subst(a, map)).collect();
                self.intern(HirTy::Enum(def, args))
            }
            HirTy::Ref(mode, inner) => {
                let inner = self.subst(inner, map);
                self.intern(HirTy::Ref(mode, inner))
            }
            HirTy::RawPtr { mutable, inner } => {
                let inner = self.subst(inner, map);
                self.intern(HirTy::RawPtr { mutable, inner })
            }
            HirTy::FnPtr { params, ret } => {
                let params = params.into_iter().map(|p| self.subst(p, map)).collect();
                let ret = self.subst(ret, map);
                self.intern(HirTy::FnPtr { params, ret })
            }
            HirTy::Closure {
                id: cid,
                params,
                ret,
            } => {
                let params = params.into_iter().map(|p| self.subst(p, map)).collect();
                let ret = self.subst(ret, map);
                self.intern(HirTy::Closure {
                    id: cid,
                    params,
                    ret,
                })
            }
            HirTy::Future(inner) => {
                let inner = self.subst(inner, map);
                self.intern(HirTy::Future(inner))
            }
            _ => id,
        }
    }

    /// Whether `id` is `Copy` (trivial bitwise duplication, no owned resource).
    pub fn is_copy(&self, id: HirTyId, defs: &BTreeMap<DefId, HirDef>, impls: &[HirImpl]) -> bool {
        let mut seen = BTreeSet::new();
        self.is_copy_inner(id, defs, impls, &mut seen)
    }

    fn is_copy_inner(
        &self,
        id: HirTyId,
        defs: &BTreeMap<DefId, HirDef>,
        impls: &[HirImpl],
        seen: &mut BTreeSet<HirTyId>,
    ) -> bool {
        if !seen.insert(id) {
            return false;
        }
        let result = match self.get(id) {
            HirTy::Unit
            | HirTy::Never
            | HirTy::Bool
            | HirTy::I8
            | HirTy::I16
            | HirTy::I32
            | HirTy::I64
            | HirTy::I128
            | HirTy::Isize
            | HirTy::U8
            | HirTy::U16
            | HirTy::U32
            | HirTy::U64
            | HirTy::U128
            | HirTy::Usize
            | HirTy::F32
            | HirTy::F64
            | HirTy::Char
            | HirTy::Str
            | HirTy::Ref(HirRefMode::Borrow, _)
            | HirTy::RawPtr { .. }
            | HirTy::FnPtr { .. } => true,
            HirTy::Ref(HirRefMode::Mut, _)
            | HirTy::String
            | HirTy::Slice(_)
            | HirTy::Closure { .. }
            | HirTy::Future(_)
            | HirTy::Param(_)
            | HirTy::Error => false,
            HirTy::Tuple(elems) => elems
                .iter()
                .all(|e| self.is_copy_inner(*e, defs, impls, seen)),
            HirTy::Array(inner, _) => self.is_copy_inner(*inner, defs, impls, seen),
            HirTy::Struct(def, args) | HirTy::Enum(def, args) => {
                if matches!(*def, DEF_UI_STATE | DEF_UI_CONTEXT) {
                    // These are opaque handles, not owners of their type
                    // parameter or referenced component instance (§4.7/§9.1).
                    true
                } else if matches!(*def, DEF_VEC | DEF_BOX | DEF_SHARED | DEF_MUTEX)
                    || has_drop_impl(*def, impls, self)
                {
                    false
                } else if let Some(info) = defs.get(def) {
                    if info.opaque {
                        return false;
                    }
                    // Builtin/derived Copy or all-Copy fields (no Drop impl).
                    // Note: Option/Result of Copy types behave as Copy when no
                    // Drop payload is present; user structs/enums with all-Copy
                    // fields and explicit `#[derive(Copy)]` are Copy.
                    let all_args_copy = args
                        .iter()
                        .all(|a| self.is_copy_inner(*a, defs, impls, seen));
                    let is_opt_res = *def == nexa_sema::builtins::DEF_OPTION
                        || *def == nexa_sema::builtins::DEF_RESULT;
                    let is_unit_enum = info.kind == HirDefKind::Enum
                        && info.variants.iter().all(|v| v.fields.is_empty());
                    if is_opt_res || is_unit_enum {
                        all_args_copy
                    } else if info.derive_copy {
                        all_args_copy
                            && info
                                .fields
                                .iter()
                                .all(|f| self.is_copy_inner(f.ty, defs, impls, seen))
                            && info.variants.iter().all(|v| {
                                v.fields
                                    .iter()
                                    .all(|t| self.is_copy_inner(*t, defs, impls, seen))
                            })
                    } else {
                        false
                    }
                } else {
                    false
                }
            }
        };
        seen.remove(&id);
        result
    }

    /// Whether dropping a value of type `id` performs any runtime work
    /// (freeing owned heap memory or calling a `Drop::drop` destructor).
    pub fn needs_drop(
        &self,
        id: HirTyId,
        defs: &BTreeMap<DefId, HirDef>,
        impls: &[HirImpl],
    ) -> bool {
        let mut seen = BTreeSet::new();
        self.needs_drop_inner(id, defs, impls, &mut seen)
    }

    fn needs_drop_inner(
        &self,
        id: HirTyId,
        defs: &BTreeMap<DefId, HirDef>,
        impls: &[HirImpl],
        seen: &mut BTreeSet<HirTyId>,
    ) -> bool {
        if !seen.insert(id) {
            return false;
        }
        let result = match self.get(id) {
            HirTy::String => true,
            HirTy::Tuple(elems) => elems
                .iter()
                .any(|e| self.needs_drop_inner(*e, defs, impls, seen)),
            HirTy::Array(inner, len) => {
                *len > 0 && self.needs_drop_inner(*inner, defs, impls, seen)
            }
            HirTy::Struct(def, args) | HirTy::Enum(def, args) => {
                if matches!(*def, DEF_UI_STATE | DEF_UI_CONTEXT) {
                    false
                } else if matches!(*def, DEF_VEC | DEF_BOX | DEF_SHARED) {
                    true
                } else if *def == DEF_MUTEX {
                    args.iter()
                        .any(|a| self.needs_drop_inner(*a, defs, impls, seen))
                } else if has_drop_impl(*def, impls, self) {
                    true
                } else if let Some(info) = defs.get(def) {
                    let arg_drop = args
                        .iter()
                        .any(|a| self.needs_drop_inner(*a, defs, impls, seen));
                    let field_drop = info
                        .fields
                        .iter()
                        .any(|f| self.needs_drop_inner(f.ty, defs, impls, seen));
                    let var_drop = info.variants.iter().any(|v| {
                        v.fields
                            .iter()
                            .any(|t| self.needs_drop_inner(*t, defs, impls, seen))
                    });
                    arg_drop || field_drop || var_drop
                } else {
                    false
                }
            }
            _ => false,
        };
        seen.remove(&id);
        result
    }

    /// Formats a type using human-readable / canonical syntax.
    pub fn format(&self, id: HirTyId, defs: &BTreeMap<DefId, HirDef>) -> String {
        match self.try_get(id) {
            None => format!("<bad-ty:{}>", id.0),
            Some(HirTy::Unit) => "()".into(),
            Some(HirTy::Never) => "!".into(),
            Some(HirTy::Bool) => "Bool".into(),
            Some(HirTy::I8) => "I8".into(),
            Some(HirTy::I16) => "I16".into(),
            Some(HirTy::I32) => "I32".into(),
            Some(HirTy::I64) => "I64".into(),
            Some(HirTy::I128) => "I128".into(),
            Some(HirTy::Isize) => "Isize".into(),
            Some(HirTy::U8) => "U8".into(),
            Some(HirTy::U16) => "U16".into(),
            Some(HirTy::U32) => "U32".into(),
            Some(HirTy::U64) => "U64".into(),
            Some(HirTy::U128) => "U128".into(),
            Some(HirTy::Usize) => "Usize".into(),
            Some(HirTy::F32) => "F32".into(),
            Some(HirTy::F64) => "F64".into(),
            Some(HirTy::Char) => "Char".into(),
            Some(HirTy::String) => "String".into(),
            Some(HirTy::Str) => "str".into(),
            Some(HirTy::Tuple(elems)) => {
                let inner: Vec<String> = elems.iter().map(|e| self.format(*e, defs)).collect();
                format!("({})", inner.join(", "))
            }
            Some(HirTy::Array(inner, len)) => format!("[{}; {}]", self.format(*inner, defs), len),
            Some(HirTy::Slice(inner)) => format!("[{}]", self.format(*inner, defs)),
            Some(HirTy::Struct(def, args)) | Some(HirTy::Enum(def, args)) => {
                let name = defs
                    .get(def)
                    .map(|d| d.name.as_str())
                    .unwrap_or("<unknown>");
                if args.is_empty() {
                    name.to_string()
                } else {
                    let inner: Vec<String> = args.iter().map(|a| self.format(*a, defs)).collect();
                    format!("{name}<{}>", inner.join(", "))
                }
            }
            Some(HirTy::Ref(HirRefMode::Borrow, inner)) => {
                format!("borrow {}", self.format(*inner, defs))
            }
            Some(HirTy::Ref(HirRefMode::Mut, inner)) => {
                format!("mut {}", self.format(*inner, defs))
            }
            Some(HirTy::RawPtr { mutable, inner }) => {
                if *mutable {
                    format!("*mut {}", self.format(*inner, defs))
                } else {
                    format!("*const {}", self.format(*inner, defs))
                }
            }
            Some(HirTy::FnPtr { params, ret }) => {
                let ps: Vec<String> = params.iter().map(|p| self.format(*p, defs)).collect();
                format!("fn({}) -> {}", ps.join(", "), self.format(*ret, defs))
            }
            Some(HirTy::Closure { id, params, ret }) => {
                let ps: Vec<String> = params.iter().map(|p| self.format(*p, defs)).collect();
                format!(
                    "closure#{id}({}) -> {}",
                    ps.join(", "),
                    self.format(*ret, defs)
                )
            }
            Some(HirTy::Future(inner)) => format!("Future<{}>", self.format(*inner, defs)),
            Some(HirTy::Param(p)) => format!("T{p}"),
            Some(HirTy::Error) => "<error>".into(),
        }
    }
}

fn has_drop_impl(def: DefId, impls: &[HirImpl], types: &HirTypeArena) -> bool {
    impls.iter().any(|imp| {
        imp.trait_ref
            .as_ref()
            .is_some_and(|(t, _)| *t == TRAIT_DROP)
            && matches!(
                types.try_get(imp.self_ty),
                Some(HirTy::Struct(d, _) | HirTy::Enum(d, _)) if *d == def
            )
    })
}

/// A constant literal value in HIR.
#[derive(Clone, Debug, PartialEq)]
pub enum HirConstVal {
    Unit,
    Bool(bool),
    Int(i128),
    Uint(u128),
    Float(f64),
    Char(char),
    Str(String),
    Bytes(Vec<u8>),
}

impl fmt::Display for HirConstVal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unit => write!(f, "()"),
            Self::Bool(b) => write!(f, "{b}"),
            Self::Int(v) => write!(f, "{v}"),
            Self::Uint(v) => write!(f, "{v}u"),
            Self::Float(v) => {
                if v.fract() == 0.0 && v.is_finite() {
                    write!(f, "{v:.1}")
                } else {
                    write!(f, "{v}")
                }
            }
            Self::Char(c) => write!(f, "{c:?}"),
            Self::Str(s) => write!(f, "{s:?}"),
            Self::Bytes(b) => write!(f, "b{b:?}"),
        }
    }
}

/// Complete lowered HIR crate.
#[derive(Clone, Debug, Default)]
pub struct HirCrate {
    /// Interned HIR type arena.
    pub types: HirTypeArena,
    /// Nominal definitions (builtin and user).
    pub defs: BTreeMap<DefId, HirDef>,
    /// Trait declarations.
    pub traits: BTreeMap<DefId, HirTrait>,
    /// Impl blocks.
    pub impls: Vec<HirImpl>,
    /// Lowered functions (with bodies) keyed by `SymbolId`.
    pub functions: BTreeMap<SymbolId, HirFn>,
    /// Top-level folded constants.
    pub consts: BTreeMap<SymbolId, HirConst>,
    /// Foreign `extern` function declarations.
    pub extern_fns: BTreeMap<SymbolId, HirExternFn>,
    /// Canonical builtin function paths (`"std::console::print"`).
    pub builtin_fns: BTreeMap<SymbolId, String>,
    /// Entry-point function (`fn main`), if present in the root module.
    pub entry: Option<SymbolId>,
}

/// Nominal definition kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HirDefKind {
    Struct,
    Enum,
}

/// Nominal struct field in HIR.
#[derive(Clone, Debug)]
pub struct HirField {
    pub name: String,
    pub ty: HirTyId,
    pub is_pub: bool,
    pub span: Span,
}

/// Nominal enum variant in HIR.
#[derive(Clone, Debug)]
pub struct HirVariant {
    pub name: String,
    pub fields: Vec<HirTyId>,
    pub span: Span,
}

/// Lowered struct or enum definition.
#[derive(Clone, Debug)]
pub struct HirDef {
    pub def: DefId,
    pub name: String,
    pub module_path: Vec<String>,
    pub kind: HirDefKind,
    pub generics: Vec<u32>,
    pub fields: Vec<HirField>,
    pub variants: Vec<HirVariant>,
    pub derive_copy: bool,
    pub repr_c: bool,
    pub opaque: bool,
    pub is_pub: bool,
    pub span: Span,
}

/// Lowered trait declaration.
#[derive(Clone, Debug)]
pub struct HirTrait {
    pub def: DefId,
    pub name: String,
    pub generics: Vec<u32>,
}

/// Lowered `impl` block.
#[derive(Clone, Debug)]
pub struct HirImpl {
    pub id: u32,
    pub generics: Vec<u32>,
    pub trait_ref: Option<(DefId, Vec<HirTyId>)>,
    pub self_ty: HirTyId,
    pub methods: BTreeMap<String, SymbolId>,
    pub span: Span,
}

/// Top-level or associated constant.
#[derive(Clone, Debug)]
pub struct HirConst {
    pub symbol: SymbolId,
    pub name: String,
    pub ty: HirTyId,
    pub value: HirConstVal,
    pub span: Span,
}

/// Foreign `extern` function declaration.
#[derive(Clone, Debug)]
pub struct HirExternFn {
    pub symbol: SymbolId,
    pub name: String,
    pub abi: String,
    pub params: Vec<(String, HirTyId)>,
    pub ret: HirTyId,
    pub span: Span,
}

/// One local binding inside a function.
#[derive(Clone, Debug)]
pub struct HirLocal {
    pub id: HirLocalId,
    pub name: String,
    pub ty: HirTyId,
    pub mutable: bool,
    pub mode: Option<ParamMode>,
    pub is_copy: bool,
    pub needs_drop: bool,
    pub span: Span,
}

/// Function parameter descriptor.
#[derive(Clone, Debug)]
pub struct HirParam {
    pub local: HirLocalId,
    pub name: String,
    pub mode: ParamMode,
    pub ty: HirTyId,
    pub receiver: bool,
    pub pattern: Option<HirPattern>,
    pub span: Span,
}

/// One captured variable of a closure or async block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HirCapture {
    pub local: HirLocalId,
    pub ty: HirTyId,
    pub by_move: bool,
    pub mutable: bool,
}

/// Lowered function with a body.
#[derive(Clone, Debug)]
pub struct HirFn {
    pub symbol: SymbolId,
    pub module: ModuleId,
    pub module_path: Vec<String>,
    pub name: String,
    pub is_pub: bool,
    pub is_async: bool,
    pub generics: Vec<u32>,
    pub params: Vec<HirParam>,
    pub ret_ty: HirTyId,
    pub locals: Vec<HirLocal>,
    pub body: HirExpr,
    pub impl_id: Option<u32>,
    pub trait_id: Option<DefId>,
    pub span: Span,
}

/// Typed HIR block.
#[derive(Clone, Debug)]
pub struct HirBlock {
    pub stmts: Vec<HirStmt>,
    pub tail: Option<Box<HirExpr>>,
    pub ty: HirTyId,
    pub span: Span,
}

/// Typed HIR statement.
#[derive(Clone, Debug)]
pub struct HirStmt {
    pub kind: HirStmtKind,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub enum HirStmtKind {
    Let {
        pattern: HirPattern,
        ty: HirTyId,
        init: HirExpr,
    },
    Defer(HirExpr),
    Expr(HirExpr),
}

/// Typed HIR pattern.
#[derive(Clone, Debug)]
pub struct HirPattern {
    pub kind: HirPatternKind,
    pub ty: HirTyId,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub enum HirPatternKind {
    Wildcard,
    Binding {
        local: HirLocalId,
        mutable: bool,
    },
    Literal(HirConstVal),
    Tuple(Vec<HirPattern>),
    Struct {
        def: DefId,
        fields: Vec<(usize, HirPattern)>,
    },
    Variant {
        def: DefId,
        variant: usize,
        payload: Vec<HirPattern>,
    },
    Or(Vec<HirPattern>),
}

/// Typed HIR match arm.
#[derive(Clone, Debug)]
pub struct HirMatchArm {
    pub pattern: HirPattern,
    pub guard: Option<HirExpr>,
    pub body: HirExpr,
    pub span: Span,
}

/// Resolved unary operator in HIR (unary `+` is desugared away).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum HirUnaryOp {
    Not,
    Neg,
    BitNot,
    Deref,
    /// Address of a place (`&place`), yields a `*const T`.
    AddrOf,
    /// Mutable address of a place (`&mut place`), yields a `*mut T`.
    AddrOfMut,
}

/// Resolved binary operator in HIR.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum HirBinaryOp {
    Or,
    And,
    Eq,
    NotEq,
    Less,
    LessEq,
    Greater,
    GreaterEq,
    BitOr,
    BitXor,
    BitAnd,
    Shl,
    Shr,
    Add,
    Sub,
    Mul,
    Div,
    Rem,
}

/// Resolved call dispatch target in HIR.
#[derive(Clone, Debug)]
pub enum HirCallKind {
    Function {
        symbol: SymbolId,
        substs: Vec<(u32, HirTyId)>,
    },
    BuiltinFn {
        path: String,
        substs: Vec<(u32, HirTyId)>,
    },
    ExternFn {
        symbol: SymbolId,
    },
    BuiltinAssoc {
        owner: String,
        name: String,
        substs: Vec<(u32, HirTyId)>,
    },
    BuiltinMethod {
        owner: String,
        name: String,
        receiver: Box<HirExpr>,
        receiver_mode: ParamMode,
        substs: Vec<(u32, HirTyId)>,
    },
    UserMethod {
        symbol: SymbolId,
        receiver: Box<HirExpr>,
        receiver_mode: ParamMode,
        substs: Vec<(u32, HirTyId)>,
    },
    TraitMethod {
        trait_def: DefId,
        method: String,
        subject: HirTyId,
        receiver: Box<HirExpr>,
        receiver_mode: ParamMode,
        substs: Vec<(u32, HirTyId)>,
    },
    Variant {
        def: DefId,
        variant: usize,
        type_args: Vec<HirTyId>,
    },
    Indirect {
        callee: Box<HirExpr>,
    },
}

/// Typed HIR expression.
#[derive(Clone, Debug)]
pub struct HirExpr {
    pub kind: HirExprKind,
    pub ty: HirTyId,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub enum HirExprKind {
    Const(HirConstVal),
    Local(HirLocalId),
    FnItem {
        symbol: SymbolId,
    },
    Tuple(Vec<HirExpr>),
    Array(Vec<HirExpr>),
    Struct {
        def: DefId,
        type_args: Vec<HirTyId>,
        fields: Vec<(usize, HirExpr)>,
    },
    UnitVariant {
        def: DefId,
        variant: usize,
        type_args: Vec<HirTyId>,
    },
    Call {
        kind: HirCallKind,
        args: Vec<HirExpr>,
    },
    Field {
        target: Box<HirExpr>,
        index: usize,
        name: String,
    },
    Index {
        target: Box<HirExpr>,
        index: Box<HirExpr>,
    },
    Unary {
        op: HirUnaryOp,
        expr: Box<HirExpr>,
    },
    Binary {
        op: HirBinaryOp,
        left: Box<HirExpr>,
        right: Box<HirExpr>,
    },
    Assign {
        target: Box<HirExpr>,
        value: Box<HirExpr>,
        op: Option<HirBinaryOp>,
    },
    Cast {
        expr: Box<HirExpr>,
        to: HirTyId,
    },
    Range {
        start: Box<HirExpr>,
        end: Box<HirExpr>,
        inclusive: bool,
    },
    Block(HirBlock),
    If {
        cond: Box<HirExpr>,
        then_branch: HirBlock,
        else_branch: Option<Box<HirExpr>>,
    },
    Match {
        scrutinee: Box<HirExpr>,
        arms: Vec<HirMatchArm>,
    },
    While {
        cond: Box<HirExpr>,
        body: HirBlock,
    },
    Loop {
        body: HirBlock,
    },
    For {
        pattern: HirPattern,
        iter: Box<HirExpr>,
        body: HirBlock,
    },
    Return(Option<Box<HirExpr>>),
    Break(Option<Box<HirExpr>>),
    Continue,
    Closure {
        id: u32,
        is_move: bool,
        params: Vec<HirParam>,
        captures: Vec<HirCapture>,
        body: Box<HirExpr>,
        ret_ty: HirTyId,
    },
    AsyncBlock {
        is_move: bool,
        captures: Vec<HirCapture>,
        body: HirBlock,
    },
    Await(Box<HirExpr>),
    Unsafe(HirBlock),
    Error,
}
