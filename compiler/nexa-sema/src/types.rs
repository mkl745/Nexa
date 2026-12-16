//! The Nexa type model: primitives, composites, functions, nominal types,
//! generic parameters, inference variables, reference/ownership types,
//! futures, and foreign types.
//!
//! ## Canonicalization and identity
//!
//! Types are hash-consed through [`TypeInterner`]: [`Ty`] values are normalized
//! (see [`TypeInterner::intern`]) and then deduplicated, so type identity is
//! `TyId` equality after interning. Nominal identity is [`DefId`] equality:
//! two declarations are the same type only when their `DefId` matches; equal
//! spelling is never sufficient. Type aliases are transparent and erase to
//! their target at resolution time.

use std::collections::BTreeMap;

/// Interned type identity. Equal ids denote identical types.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct TyId(pub u32);

/// Nominal definition identity: user declarations plus builtin library types.
///
/// Builtin definitions occupy the ids below [`BUILTIN_DEF_COUNT`]; user
/// definitions are allocated afterwards in deterministic collection order.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct DefId(pub u32);

/// Number of builtin nominal definitions reserved at interner creation.
pub const BUILTIN_DEF_COUNT: u32 = 64;

/// Borrow mode of a reference type.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum RefMode {
    /// Shared, non-escaping view (`borrow T`).
    Borrow,
    /// Exclusive mutable view (`mut T`).
    Mut,
}

/// Generic parameter identity: globally unique across all generic contexts.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct ParamId(pub u32);

/// Inference variable identity.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct InferId(pub u32);

/// Closure identity (unique anonymous nominal types).
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct ClosureId(pub u32);

/// A structural or nominal type. See the module docs for identity rules.
#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum Ty {
    /// `Bool`.
    Bool,
    /// `I8`.
    I8,
    /// `I16`.
    I16,
    /// `I32`.
    I32,
    /// `I64`.
    I64,
    /// `I128`.
    I128,
    /// `Isize`.
    Isize,
    /// `U8`.
    U8,
    /// `U16`.
    U16,
    /// `U32`.
    U32,
    /// `U64`.
    U64,
    /// `U128`.
    U128,
    /// `Usize`.
    Usize,
    /// `F32`.
    F32,
    /// `F64`.
    F64,
    /// `Char` (Unicode scalar value).
    Char,
    /// `()` unit.
    Unit,
    /// `!` never.
    Never,
    /// Owned UTF-8 string.
    String,
    /// Borrowed UTF-8 view (`str`); already a view, so `borrow str` erases
    /// to the same type (see [`TypeInterner::intern`] normalization).
    Str,
    /// Tuple type; arity and element types are part of identity.
    Tuple(Vec<TyId>),
    /// Fixed-size array `[T; N]`.
    Array(TyId, u64),
    /// Unsized slice `[T]`.
    Slice(TyId),
    /// Reference type `borrow T` / `mut T` with an inferred region.
    Reference(RefMode, TyId),
    /// Raw pointer `*const T` / `*mut T`.
    Pointer(bool, TyId),
    /// Function pointer type `fn(A, B) -> R`.
    Function(Vec<TyId>, TyId),
    /// Generic parameter.
    Param(ParamId),
    /// Inference variable.
    Infer(InferId),
    /// Closure type (unique nominal identity by [`ClosureId`], structural
    /// signature stored for unification).
    Closure(ClosureId, Vec<TyId>, TyId),
    /// Nominal struct with generic arguments.
    Struct(DefId, Vec<TyId>),
    /// Nominal enum with generic arguments.
    Enum(DefId, Vec<TyId>),
    /// Async future `Future<T>`.
    Future(TyId),
    /// Foreign (extern) opaque type by ABI name.
    Foreign(String),
}

/// Integer candidate constraints on an inference variable.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct IntConstraints {
    /// Remaining concrete integer candidates; empty means "any integer".
    pub candidates: Vec<Ty>,
}

/// Union-find node for inference variables.
#[derive(Clone, Debug, Eq, PartialEq)]
struct InferNode {
    /// Link to another inference variable or a bound concrete type.
    parent: Option<Ty>,
    /// Integer candidate constraints (integer inference variables only).
    int: Option<IntConstraints>,
    /// Float-kind inference variable (unsuffixed float literals).
    is_float: bool,
    /// Byte-string inference variable (`b"..."`).
    is_bytes: bool,
}

/// Hash-consing interner with normalization rules.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct TypeInterner {
    table: Vec<Ty>,
    index: BTreeMap<Ty, TyId>,
    infers: Vec<InferNode>,
    next_param: u32,
    next_closure: u32,
    /// Metadata for generic parameters: (name, context label).
    param_names: BTreeMap<ParamId, (String, u32)>,
}

impl TypeInterner {
    /// Creates an interner with builtin definition ids reserved.
    pub const fn new() -> Self {
        Self {
            table: Vec::new(),
            index: BTreeMap::new(),
            infers: Vec::new(),
            next_param: 0,
            next_closure: 0,
            param_names: BTreeMap::new(),
        }
    }

    /// Interns a type, applying canonical normalization:
    ///
    /// * `borrow str` erases to `str` (a `str` value is already a view);
    /// * `borrow borrow T` collapses to `borrow T`;
    /// * `borrow mut T` and `mut mut T` collapse to `mut T`.
    pub fn intern(&mut self, ty: Ty) -> TyId {
        let normalized = match ty {
            Ty::Reference(mode, inner) => normalize_ref(self, mode, inner),
            other => other,
        };
        if let Some(found) = self.index.get(&normalized) {
            return *found;
        }
        let id = TyId(self.table.len() as u32);
        self.table.push(normalized.clone());
        self.index.insert(normalized, id);
        id
    }

    /// Returns the interned type with the given id.
    pub fn ty(&self, id: TyId) -> &Ty {
        &self.table[id.0 as usize]
    }

    /// Allocates a fresh inference variable.
    pub fn fresh_infer(&mut self) -> TyId {
        let id = self.intern(Ty::Infer(InferId(self.infers.len() as u32)));
        self.infers.push(InferNode {
            parent: None,
            int: None,
            is_float: false,
            is_bytes: false,
        });
        id
    }

    /// Allocates a fresh integer inference variable with open constraints.
    pub fn fresh_int_infer(&mut self) -> TyId {
        let id = self.fresh_infer();
        if let Ty::Infer(infer) = *self.ty(id) {
            self.infers[infer.0 as usize].int = Some(IntConstraints::default());
        }
        id
    }

    /// Allocates a fresh float inference variable.
    pub fn fresh_float_infer(&mut self) -> TyId {
        let id = self.fresh_infer();
        if let Ty::Infer(infer) = *self.ty(id) {
            self.infers[infer.0 as usize].is_float = true;
        }
        id
    }

    /// Allocates a fresh byte-string inference variable.
    pub fn fresh_bytes_infer(&mut self) -> TyId {
        let id = self.fresh_infer();
        if let Ty::Infer(infer) = *self.ty(id) {
            self.infers[infer.0 as usize].is_bytes = true;
        }
        id
    }

    /// Resolves an id to its representative: a concrete type id when bound,
    /// otherwise the root (unresolved) inference id.
    pub fn resolve(&self, id: TyId) -> TyId {
        let mut current = id;
        let mut hops = 0u32;
        loop {
            match self.ty(current) {
                Ty::Infer(infer) => {
                    let node = &self.infers[infer.0 as usize];
                    match &node.parent {
                        Some(Ty::Infer(next)) => match self.index.get(&Ty::Infer(*next)) {
                            Some(next_id) if *next_id != current => {
                                current = *next_id;
                                hops += 1;
                                if hops > self.infers.len() as u32 + 4 {
                                    return current;
                                }
                            }
                            _ => return current,
                        },
                        Some(parent) => match self.index.get(parent) {
                            Some(parent_id) => return *parent_id,
                            None => return current,
                        },
                        None => return current,
                    }
                }
                _ => return current,
            }
        }
    }

    /// Whether the id is still an unresolved inference variable.
    pub fn is_unresolved_infer(&self, id: TyId) -> bool {
        matches!(self.ty(self.resolve(id)), Ty::Infer(_))
    }

    /// Whether the resolved id is an integer-literal inference variable.
    pub fn is_int_infer(&self, id: TyId) -> bool {
        match self.ty(self.resolve(id)) {
            Ty::Infer(infer) => self.infers[infer.0 as usize].int.is_some(),
            _ => false,
        }
    }

    /// Whether the resolved id is a float-literal inference variable.
    pub fn is_float_infer(&self, id: TyId) -> bool {
        match self.ty(self.resolve(id)) {
            Ty::Infer(infer) => self.infers[infer.0 as usize].is_float,
            _ => false,
        }
    }

    /// Whether the resolved id is a byte-string inference variable.
    pub fn is_bytes_infer(&self, id: TyId) -> bool {
        match self.ty(self.resolve(id)) {
            Ty::Infer(infer) => self.infers[infer.0 as usize].is_bytes,
            _ => false,
        }
    }

    /// Reads the integer constraints of an unresolved inference variable.
    pub fn int_constraints(&self, id: TyId) -> Option<&IntConstraints> {
        match self.ty(self.resolve(id)) {
            Ty::Infer(infer) => self.infers[infer.0 as usize].int.as_ref(),
            _ => None,
        }
    }

    /// Unifies two *root* inference variables, merging their constraints.
    /// Links `b`'s root under `a`'s root (deterministic: `a` wins).
    pub fn union_infers(&mut self, a: InferId, b: InferId) {
        if a == b {
            return;
        }
        let a_int = self.infers[a.0 as usize].int.clone();
        let b_int = self.infers[b.0 as usize].int.clone();
        let a_float = self.infers[a.0 as usize].is_float;
        let b_float = self.infers[b.0 as usize].is_float;
        let a_bytes = self.infers[a.0 as usize].is_bytes;
        let b_bytes = self.infers[b.0 as usize].is_bytes;
        self.infers[b.0 as usize].parent = Some(Ty::Infer(a));
        let merged = match (a_int, b_int) {
            (Some(mut x), Some(y)) => {
                if x.candidates.is_empty() {
                    x.candidates = y.candidates;
                } else if !y.candidates.is_empty() {
                    x.candidates.retain(|c| y.candidates.contains(c));
                }
                Some(x)
            }
            (x, None) => x,
            (None, y) => y,
        };
        let node = &mut self.infers[a.0 as usize];
        node.int = merged;
        node.is_float = a_float || b_float;
        node.is_bytes = a_bytes || b_bytes;
    }

    /// Binds a *root* inference variable to a concrete (already interned) type.
    pub fn bind_infer(&mut self, infer: InferId, ty: TyId) {
        let concrete = self.table[ty.0 as usize].clone();
        if let Ty::Infer(existing) = concrete {
            if existing == infer {
                return;
            }
        }
        let node = &mut self.infers[infer.0 as usize];
        if node.parent.is_none() {
            node.parent = Some(concrete);
        }
    }

    /// Adds a concrete integer candidate to a root integer inference variable.
    pub fn add_int_candidate(&mut self, infer: InferId, ty: Ty) {
        if let Some(constraints) = &mut self.infers[infer.0 as usize].int {
            if !constraints.candidates.contains(&ty) {
                constraints.candidates.push(ty);
                constraints.candidates.sort();
            }
        }
    }

    /// Replaces the candidate list of a root integer inference variable with
    /// exactly one concrete type (used when unifying with a concrete int).
    pub fn restrict_int_infer(&mut self, infer: InferId, ty: Ty) {
        if let Some(constraints) = &mut self.infers[infer.0 as usize].int {
            constraints.candidates = vec![ty];
        }
    }

    /// Registers a new generic parameter and returns its identity.
    pub fn new_param(&mut self, name: &str, context: u32) -> ParamId {
        let id = ParamId(self.next_param);
        self.next_param += 1;
        self.param_names.insert(id, (name.to_string(), context));
        id
    }

    /// Name and context label of a generic parameter.
    pub fn param_info(&self, id: ParamId) -> Option<(&str, u32)> {
        self.param_names
            .get(&id)
            .map(|(name, ctx)| (name.as_str(), *ctx))
    }

    /// Registers a fresh closure type.
    pub fn new_closure(&mut self, params: Vec<TyId>, result: TyId) -> (ClosureId, TyId) {
        let id = ClosureId(self.next_closure);
        self.next_closure += 1;
        let ty = self.intern(Ty::Closure(id, params, result));
        (id, ty)
    }

    /// Fully resolves a type to representative form, substituting children.
    pub fn deep_resolved(&self, id: TyId) -> Ty {
        match self.ty(self.resolve(id)) {
            Ty::Infer(infer) => Ty::Infer(*infer),
            Ty::Tuple(elems) => Ty::Tuple(elems.iter().map(|e| self.resolve(*e)).collect()),
            Ty::Array(elem, len) => Ty::Array(self.resolve(*elem), *len),
            Ty::Slice(elem) => Ty::Slice(self.resolve(*elem)),
            Ty::Reference(mode, inner) => Ty::Reference(*mode, self.resolve(*inner)),
            Ty::Pointer(mut_, inner) => Ty::Pointer(*mut_, self.resolve(*inner)),
            Ty::Function(params, ret) => Ty::Function(
                params.iter().map(|p| self.resolve(*p)).collect(),
                self.resolve(*ret),
            ),
            Ty::Closure(cid, params, ret) => Ty::Closure(
                *cid,
                params.iter().map(|p| self.resolve(*p)).collect(),
                self.resolve(*ret),
            ),
            Ty::Struct(def, args) => {
                Ty::Struct(*def, args.iter().map(|a| self.resolve(*a)).collect())
            }
            Ty::Enum(def, args) => Ty::Enum(*def, args.iter().map(|a| self.resolve(*a)).collect()),
            Ty::Future(inner) => Ty::Future(self.resolve(*inner)),
            other => other.clone(),
        }
    }

    /// Whether a type (after resolution) is a reference/view type.
    pub fn is_view(&self, id: TyId) -> bool {
        matches!(self.deep_resolved(id), Ty::Str | Ty::Reference(_, _))
    }

    /// Whether a type contains any inference variable (recursively).
    pub fn contains_infer(&self, id: TyId) -> bool {
        match self.deep_resolved(id) {
            Ty::Infer(_) => true,
            Ty::Tuple(elems) => elems.iter().any(|e| self.contains_infer(*e)),
            Ty::Array(elem, _)
            | Ty::Slice(elem)
            | Ty::Reference(_, elem)
            | Ty::Pointer(_, elem)
            | Ty::Future(elem) => self.contains_infer(elem),
            Ty::Function(params, ret) | Ty::Closure(_, params, ret) => {
                params.iter().any(|p| self.contains_infer(*p)) || self.contains_infer(ret)
            }
            Ty::Struct(_, args) | Ty::Enum(_, args) => args.iter().any(|a| self.contains_infer(*a)),
            _ => false,
        }
    }

    /// Collects unresolved integer inference variables in a type (deep).
    pub fn collect_int_infers(&self, id: TyId, out: &mut Vec<TyId>) {
        let resolved = self.resolve(id);
        if self.is_int_infer(resolved) {
            out.push(resolved);
            return;
        }
        match self.deep_resolved(id) {
            Ty::Tuple(elems) => {
                for e in elems {
                    self.collect_int_infers(e, out);
                }
            }
            Ty::Array(elem, _)
            | Ty::Slice(elem)
            | Ty::Reference(_, elem)
            | Ty::Pointer(_, elem)
            | Ty::Future(elem) => self.collect_int_infers(elem, out),
            Ty::Function(params, ret) | Ty::Closure(_, params, ret) => {
                for p in params {
                    self.collect_int_infers(p, out);
                }
                self.collect_int_infers(ret, out);
            }
            Ty::Struct(_, args) | Ty::Enum(_, args) => {
                for a in args {
                    self.collect_int_infers(a, out);
                }
            }
            _ => {}
        }
    }

    /// Collects *all* unresolved inference variables in a type (deep).
    pub fn collect_infers(&self, id: TyId, out: &mut Vec<TyId>) {
        let resolved = self.resolve(id);
        if self.is_unresolved_infer(resolved) {
            out.push(resolved);
            return;
        }
        match self.deep_resolved(id) {
            Ty::Tuple(elems) => {
                for e in elems {
                    self.collect_infers(e, out);
                }
            }
            Ty::Array(elem, _)
            | Ty::Slice(elem)
            | Ty::Reference(_, elem)
            | Ty::Pointer(_, elem)
            | Ty::Future(elem) => self.collect_infers(elem, out),
            Ty::Function(params, ret) | Ty::Closure(_, params, ret) => {
                for p in params {
                    self.collect_infers(p, out);
                }
                self.collect_infers(ret, out);
            }
            Ty::Struct(_, args) | Ty::Enum(_, args) => {
                for a in args {
                    self.collect_infers(a, out);
                }
            }
            _ => {}
        }
    }

    /// Renders a type deterministically for diagnostics.
    pub fn display(&self, id: TyId) -> String {
        match self.deep_resolved(id) {
            Ty::Bool => "Bool".into(),
            Ty::I8 => "I8".into(),
            Ty::I16 => "I16".into(),
            Ty::I32 => "I32".into(),
            Ty::I64 => "I64".into(),
            Ty::I128 => "I128".into(),
            Ty::Isize => "Isize".into(),
            Ty::U8 => "U8".into(),
            Ty::U16 => "U16".into(),
            Ty::U32 => "U32".into(),
            Ty::U64 => "U64".into(),
            Ty::U128 => "U128".into(),
            Ty::Usize => "Usize".into(),
            Ty::F32 => "F32".into(),
            Ty::F64 => "F64".into(),
            Ty::Char => "Char".into(),
            Ty::Unit => "()".into(),
            Ty::Never => "!".into(),
            Ty::String => "String".into(),
            Ty::Str => "str".into(),
            Ty::Tuple(elems) => format!(
                "({})",
                elems
                    .iter()
                    .map(|e| self.display(*e))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            Ty::Array(elem, len) => format!("[{}; {}]", self.display(elem), len),
            Ty::Slice(elem) => format!("[{}]", self.display(elem)),
            Ty::Reference(RefMode::Borrow, inner) => format!("borrow {}", self.display(inner)),
            Ty::Reference(RefMode::Mut, inner) => format!("mut {}", self.display(inner)),
            Ty::Pointer(true, inner) => format!("*mut {}", self.display(inner)),
            Ty::Pointer(false, inner) => format!("*const {}", self.display(inner)),
            Ty::Function(params, ret) => format!(
                "fn({}) -> {}",
                params
                    .iter()
                    .map(|p| self.display(*p))
                    .collect::<Vec<_>>()
                    .join(", "),
                self.display(ret)
            ),
            Ty::Param(param) => self
                .param_info(param)
                .map(|(name, _)| name.to_string())
                .unwrap_or_else(|| format!("?{}", param.0)),
            Ty::Infer(infer) => format!("?{}", infer.0),
            Ty::Closure(_, params, ret) => format!(
                "closure({}) -> {}",
                params
                    .iter()
                    .map(|p| self.display(*p))
                    .collect::<Vec<_>>()
                    .join(", "),
                self.display(ret)
            ),
            Ty::Struct(def, args) => format!("{}{}", self.def_name(def), display_args(self, &args)),
            Ty::Enum(def, args) => format!("{}{}", self.def_name(def), display_args(self, &args)),
            Ty::Future(inner) => format!("Future<{}>", self.display(inner)),
            Ty::Foreign(name) => name,
        }
    }

    /// Name of a nominal definition (builtin or user).
    pub fn def_name(&self, def: DefId) -> String {
        crate::builtins::def_name(def)
            .map(str::to_string)
            .unwrap_or_else(|| format!("type#{}", def.0))
    }

    /// Whether the type is one of the integer primitives.
    pub fn is_int(&self, id: TyId) -> bool {
        matches!(
            self.deep_resolved(id),
            Ty::I8
                | Ty::I16
                | Ty::I32
                | Ty::I64
                | Ty::I128
                | Ty::Isize
                | Ty::U8
                | Ty::U16
                | Ty::U32
                | Ty::U64
                | Ty::U128
                | Ty::Usize
        )
    }

    /// Whether the type is one of the floating-point primitives.
    pub fn is_float(&self, id: TyId) -> bool {
        matches!(self.deep_resolved(id), Ty::F32 | Ty::F64)
    }

    /// Whether the type is a numeric primitive (integer or float).
    pub fn is_numeric(&self, id: TyId) -> bool {
        self.is_int(id) || self.is_float(id)
    }

    /// Width in bits of a fixed-width integer type, if any.
    pub fn int_width(&self, id: TyId) -> Option<u32> {
        Some(match self.deep_resolved(id) {
            Ty::I8 | Ty::U8 => 8,
            Ty::I16 | Ty::U16 => 16,
            Ty::I32 | Ty::U32 => 32,
            Ty::I64 | Ty::U64 => 64,
            Ty::I128 | Ty::U128 => 128,
            _ => return None,
        })
    }

    /// Whether the type is a signed integer primitive.
    pub fn is_signed_int(&self, id: TyId) -> bool {
        matches!(
            self.deep_resolved(id),
            Ty::I8 | Ty::I16 | Ty::I32 | Ty::I64 | Ty::I128 | Ty::Isize
        )
    }

    /// Substitutes generic parameters through a map, re-interning the result.
    pub fn subst(&mut self, id: TyId, map: &BTreeMap<ParamId, TyId>) -> TyId {
        let resolved = self.resolve(id);
        let replacement = match self.ty(resolved) {
            Ty::Param(param) => map.get(param).copied(),
            _ => None,
        };
        if let Some(replacement) = replacement {
            return replacement;
        }
        match self.ty(resolved).clone() {
            Ty::Tuple(elems) => {
                let elems = elems
                    .iter()
                    .map(|e| self.subst(*e, map))
                    .collect::<Vec<_>>();
                self.intern(Ty::Tuple(elems))
            }
            Ty::Array(elem, len) => {
                let elem = self.subst(elem, map);
                self.intern(Ty::Array(elem, len))
            }
            Ty::Slice(elem) => {
                let elem = self.subst(elem, map);
                self.intern(Ty::Slice(elem))
            }
            Ty::Reference(mode, inner) => {
                let inner = self.subst(inner, map);
                self.intern(Ty::Reference(mode, inner))
            }
            Ty::Pointer(mut_, inner) => {
                let inner = self.subst(inner, map);
                self.intern(Ty::Pointer(mut_, inner))
            }
            Ty::Function(params, ret) => {
                let params = params
                    .iter()
                    .map(|p| self.subst(*p, map))
                    .collect::<Vec<_>>();
                let ret = self.subst(ret, map);
                self.intern(Ty::Function(params, ret))
            }
            Ty::Closure(cid, params, ret) => {
                let params = params
                    .iter()
                    .map(|p| self.subst(*p, map))
                    .collect::<Vec<_>>();
                let ret = self.subst(ret, map);
                self.intern(Ty::Closure(cid, params, ret))
            }
            Ty::Struct(def, args) => {
                let args = args.iter().map(|a| self.subst(*a, map)).collect::<Vec<_>>();
                self.intern(Ty::Struct(def, args))
            }
            Ty::Enum(def, args) => {
                let args = args.iter().map(|a| self.subst(*a, map)).collect::<Vec<_>>();
                self.intern(Ty::Enum(def, args))
            }
            Ty::Future(inner) => {
                let inner = self.subst(inner, map);
                self.intern(Ty::Future(inner))
            }
            _ => resolved,
        }
    }
}

/// Applies an ownership mode to a declared parameter type, producing the
/// type an argument must satisfy:
///
/// * `take` yields the owned type itself;
/// * `borrow` wraps in a shared reference (already-view types stay views via
///   canonical normalization);
/// * `mut` wraps in an exclusive reference.
pub fn apply_mode(interner: &mut TypeInterner, mode: RefModeKind, ty: TyId) -> TyId {
    match mode {
        RefModeKind::Take => ty,
        RefModeKind::Borrow => interner.intern(Ty::Reference(RefMode::Borrow, ty)),
        RefModeKind::Mut => interner.intern(Ty::Reference(RefMode::Mut, ty)),
    }
}

/// Ownership mode used when applying parameter modes (mirrors AST modes).
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum RefModeKind {
    /// Ownership transfer.
    Take,
    /// Shared view.
    Borrow,
    /// Exclusive view.
    Mut,
}

impl From<nexa_ast::ParamMode> for RefModeKind {
    fn from(mode: nexa_ast::ParamMode) -> Self {
        match mode {
            nexa_ast::ParamMode::Borrow => Self::Borrow,
            nexa_ast::ParamMode::Mut => Self::Mut,
            nexa_ast::ParamMode::Take => Self::Take,
        }
    }
}

fn display_args(interner: &TypeInterner, args: &[TyId]) -> String {
    if args.is_empty() {
        String::new()
    } else {
        format!(
            "<{}>",
            args.iter()
                .map(|a| interner.display(*a))
                .collect::<Vec<_>>()
                .join(", ")
        )
    }
}

fn normalize_ref(interner: &TypeInterner, mode: RefMode, inner: TyId) -> Ty {
    match (interner.ty(inner), mode) {
        // `borrow str` erases to `str` (a `str` value is already a view).
        (Ty::Str, RefMode::Borrow) => Ty::Str,
        // `borrow borrow T` -> `borrow T`; `borrow mut T` -> `mut T`.
        (Ty::Reference(_, _), RefMode::Borrow) => interner.ty(inner).clone(),
        // `mut mut T` -> `mut T`.
        (Ty::Reference(RefMode::Mut, _), RefMode::Mut) => interner.ty(inner).clone(),
        _ => Ty::Reference(mode, inner),
    }
}

/// All signed integer primitive types, in canonical constraint order.
pub const SIGNED_INT_TYPES: [Ty; 6] = [Ty::I8, Ty::I16, Ty::I32, Ty::I64, Ty::I128, Ty::Isize];
/// All unsigned integer primitive types, in canonical constraint order.
pub const UNSIGNED_INT_TYPES: [Ty; 6] = [Ty::U8, Ty::U16, Ty::U32, Ty::U64, Ty::U128, Ty::Usize];

/// Whether an integer literal is representable in the given integer type.
///
/// `value` is `Ok(v)` when the literal fits in `i128` and `Err(v)` when it is
/// a large unsigned literal that does not.
pub fn int_fits(ty: &Ty, value: Result<i128, u128>) -> bool {
    let (min, max): (i128, i128) = match ty {
        Ty::I8 => (i8::MIN as i128, i8::MAX as i128),
        Ty::I16 => (i16::MIN as i128, i16::MAX as i128),
        Ty::I32 => (i32::MIN as i128, i32::MAX as i128),
        Ty::I64 => (i64::MIN as i128, i64::MAX as i128),
        Ty::I128 => (i128::MIN, i128::MAX),
        Ty::Isize => (i32::MIN as i128, i32::MAX as i128), // conservative 32-bit
        Ty::U8 => (0, u8::MAX as i128),
        Ty::U16 => (0, u16::MAX as i128),
        Ty::U32 => (0, u32::MAX as i128),
        Ty::U64 => (0, u64::MAX as i128),
        Ty::U128 => (0, i128::MAX),
        Ty::Usize => (0, u64::MAX as i128),
        _ => return false,
    };
    match value {
        Ok(v) => v >= min && v <= max,
        Err(v) => {
            // A `u128` literal above `i128::MAX` only fits `U128`
            // (the value itself is already a `u128`).
            let _ = v;
            matches!(ty, Ty::U128)
        }
    }
}

/// Parses an integer literal spelling (decimal, `0x`, `0o`, `0b`, with
/// optional `_` separators) into a value plus its suffix. Returns `None`
/// when the spelling is malformed.
pub fn parse_int_literal(raw: &str) -> Option<(Result<i128, u128>, Option<&'static str>)> {
    let (digits, suffix) = split_suffix(raw);
    let cleaned: String = digits.chars().filter(|c| *c != '_').collect();
    if cleaned.is_empty() {
        return None;
    }
    let (radix, body) = if let Some(rest) = cleaned
        .strip_prefix("0x")
        .or_else(|| cleaned.strip_prefix("0X"))
    {
        (16, rest)
    } else if let Some(rest) = cleaned
        .strip_prefix("0o")
        .or_else(|| cleaned.strip_prefix("0O"))
    {
        (8, rest)
    } else if let Some(rest) = cleaned
        .strip_prefix("0b")
        .or_else(|| cleaned.strip_prefix("0B"))
    {
        (2, rest)
    } else {
        (10, cleaned.as_str())
    };
    if body.is_empty() {
        return None;
    }
    let value = if let Ok(v) = i128::from_str_radix(body, radix) {
        Ok(v)
    } else if let Ok(v) = u128::from_str_radix(body, radix) {
        Err(v)
    } else {
        return None;
    };
    Some((value, suffix))
}

/// Parses a float literal spelling into its `f64` value and optional suffix (`f32`/`f64`).
pub fn parse_float_literal(raw: &str) -> Option<(f64, Option<&'static str>)> {
    let (digits, suffix) = split_suffix(raw);
    let cleaned: String = digits.chars().filter(|c| *c != '_').collect();
    if cleaned.is_empty() {
        return None;
    }
    let value = cleaned.parse::<f64>().ok()?;
    Some((value, suffix))
}

/// Splits a numeric literal into its digit part and known type suffix.
fn split_suffix(raw: &str) -> (&str, Option<&'static str>) {
    const SUFFIXES: [&str; 14] = [
        "i8", "i16", "i32", "i64", "i128", "isize", "u8", "u16", "u32", "u64", "u128", "usize",
        "f32", "f64",
    ];
    let is_hex = raw.starts_with("0x") || raw.starts_with("0X");
    for suffix in SUFFIXES {
        // In hex literals `f32`/`f64` are valid hex digits, not float suffixes.
        if is_hex && matches!(suffix, "f32" | "f64") {
            continue;
        }
        if raw.len() > suffix.len() && raw.ends_with(suffix) {
            let head = &raw[..raw.len() - suffix.len()];
            let valid_head = if is_hex {
                head.len() > 2 && head[2..].chars().all(|c| c.is_ascii_hexdigit() || c == '_')
            } else if raw.starts_with("0b") || raw.starts_with("0B") {
                head.len() > 2 && head[2..].chars().all(|c| matches!(c, '0' | '1' | '_'))
            } else if raw.starts_with("0o") || raw.starts_with("0O") {
                head.len() > 2 && head[2..].chars().all(|c| matches!(c, '0'..='7' | '_'))
            } else {
                head.chars().all(|c| {
                    c.is_ascii_digit()
                        || c == '_'
                        || c == '.'
                        || c == 'e'
                        || c == 'E'
                        || c == '+'
                        || c == '-'
                })
            };
            if valid_head {
                return (
                    head,
                    Some(match suffix {
                        "i8" => "i8",
                        "i16" => "i16",
                        "i32" => "i32",
                        "i64" => "i64",
                        "i128" => "i128",
                        "isize" => "isize",
                        "u8" => "u8",
                        "u16" => "u16",
                        "u32" => "u32",
                        "u64" => "u64",
                        "u128" => "u128",
                        "usize" => "usize",
                        "f32" => "f32",
                        _ => "f64",
                    }),
                );
            }
        }
    }
    (raw, None)
}

/// Maps a numeric literal suffix to its primitive type.
pub fn suffix_ty(suffix: &str) -> Option<Ty> {
    Some(match suffix {
        "i8" => Ty::I8,
        "i16" => Ty::I16,
        "i32" => Ty::I32,
        "i64" => Ty::I64,
        "i128" => Ty::I128,
        "isize" => Ty::Isize,
        "u8" => Ty::U8,
        "u16" => Ty::U16,
        "u32" => Ty::U32,
        "u64" => Ty::U64,
        "u128" => Ty::U128,
        "usize" => Ty::Usize,
        "f32" => Ty::F32,
        "f64" => Ty::F64,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interning_is_canonical_and_idempotent() {
        let mut interner = TypeInterner::new();
        let i32_ty = interner.intern(Ty::I32);
        let bool_ty = interner.intern(Ty::Bool);
        let a = interner.intern(Ty::Tuple(vec![i32_ty, bool_ty]));
        let i32_again = interner.intern(Ty::I32);
        let bool_again = interner.intern(Ty::Bool);
        let b = interner.intern(Ty::Tuple(vec![i32_again, bool_again]));
        assert_eq!(a, b);
        // Normalization: `borrow str` erases to `str`.
        let str_ty = interner.intern(Ty::Str);
        let borrow_str = interner.intern(Ty::Reference(RefMode::Borrow, str_ty));
        assert_eq!(str_ty, borrow_str);
        // Nested shared borrows collapse.
        let borrow_i32 = interner.intern(Ty::Reference(RefMode::Borrow, i32_ty));
        let borrow_borrow = interner.intern(Ty::Reference(RefMode::Borrow, borrow_i32));
        assert_eq!(borrow_i32, borrow_borrow);
        // Nominal identity differs by def id.
        let s1 = interner.intern(Ty::Struct(DefId(100), vec![]));
        let s2 = interner.intern(Ty::Struct(DefId(101), vec![]));
        assert_ne!(s1, s2);
    }

    #[test]
    fn inference_binding_and_constraints_are_deterministic() {
        let mut interner = TypeInterner::new();
        let var = interner.fresh_int_infer();
        let infer = match interner.ty(interner.resolve(var)) {
            Ty::Infer(infer) => *infer,
            other => panic!("expected infer, got {other:?}"),
        };
        let i64_ty = interner.intern(Ty::I64);
        interner.bind_infer(infer, i64_ty);
        assert!(matches!(interner.deep_resolved(var), Ty::I64));
        assert!(!interner.is_unresolved_infer(var));
        let unresolved = interner.fresh_int_infer();
        assert!(interner.is_int_infer(unresolved));
        assert!(interner.is_unresolved_infer(unresolved));
    }

    #[test]
    fn literal_parsing_handles_suffixes_and_separators() {
        assert_eq!(parse_int_literal("42"), Some((Ok(42), None)),);
        assert_eq!(parse_int_literal("3i64"), Some((Ok(3), Some("i64"))),);
        assert_eq!(parse_int_literal("1_000_000"), Some((Ok(1_000_000), None)),);
        assert!(suffix_ty("f32").is_some());
        assert!(int_fits(&Ty::I32, Ok(7)));
        assert!(!int_fits(&Ty::U8, Ok(-1)));
        assert!(int_fits(&Ty::U128, Err(u128::MAX)));
    }
}
