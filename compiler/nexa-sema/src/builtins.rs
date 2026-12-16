//! Builtin prelude, standard-library module surface, traits, impls, methods,
//! and associated functions.
//!
//! The registry is derived from `STANDARD_LIBRARY_SPEC.md`,
//! `TYPE_SYSTEM.md`, `CONCURRENCY_MODEL.md`, and `MODULE_SYSTEM.md`. Where
//! those documents leave a signature unspecified but fixtures require one
//! (lock guards, iterator handles), the simplification is recorded in
//! `docs/compiler/TYPE_CHECKER.md` and flagged with `// MVP-SIMPLIFICATION`.

use std::collections::BTreeMap;

use nexa_ast::{ParamMode, Visibility};
use nexa_source::{FileId, Span};

use crate::model::{Bound, DefInfo, FnSig, NominalKind, ParamDecl, TraitInfo, VariantInfo};
use crate::symbols::{ModuleId, Symbol, SymbolId, SymbolTable};
use crate::types::{DefId, ParamId, RefMode, Ty, TyId, TypeInterner};

/// Sentinel span for builtin declarations (never rendered as a location).
pub fn builtin_span() -> Span {
    Span::point(FileId(u32::MAX), 0)
}

// ---------------------------------------------------------------------------
// Builtin definition ids
// ---------------------------------------------------------------------------

/// `Option<T>`.
pub const DEF_OPTION: DefId = DefId(0);
/// `Result<T, E>`.
pub const DEF_RESULT: DefId = DefId(1);
/// `Vec<T>`.
pub const DEF_VEC: DefId = DefId(2);
/// `Box<T>`.
pub const DEF_BOX: DefId = DefId(3);
/// `Shared<T>`.
pub const DEF_SHARED: DefId = DefId(4);
/// `LocalShared<T>`.
pub const DEF_LOCAL_SHARED: DefId = DefId(5);
/// `Weak<T>`.
pub const DEF_WEAK: DefId = DefId(6);
/// `Mutex<T>`.
pub const DEF_MUTEX: DefId = DefId(7);
/// `LockGuard<T>` (MVP-SIMPLIFICATION: lock handle returned by `Mutex::lock`).
pub const DEF_LOCK_GUARD: DefId = DefId(8);
/// `Range<T>`.
pub const DEF_RANGE: DefId = DefId(9);
/// `TryFromError`.
pub const DEF_TRY_FROM_ERROR: DefId = DefId(10);
/// `IoError`.
pub const DEF_IO_ERROR: DefId = DefId(11);
/// `Path`.
pub const DEF_PATH: DefId = DefId(12);
/// `File`.
pub const DEF_FILE: DefId = DefId(13);
/// `Duration`.
pub const DEF_DURATION: DefId = DefId(14);
/// `Instant`.
pub const DEF_INSTANT: DefId = DefId(15);
/// `TaskScope`.
pub const DEF_TASK_SCOPE: DefId = DefId(16);
/// `Task<T>`.
pub const DEF_TASK: DefId = DefId(17);
/// `JoinError`.
pub const DEF_JOIN_ERROR: DefId = DefId(18);
/// `ChannelError`.
pub const DEF_CHANNEL_ERROR: DefId = DefId(19);
/// `Sender<T>`.
pub const DEF_SENDER: DefId = DefId(20);
/// `Receiver<T>`.
pub const DEF_RECEIVER: DefId = DefId(21);
/// `Iter<T>` (MVP-SIMPLIFICATION: opaque iterator handle).
pub const DEF_ITER: DefId = DefId(22);
/// `HashMap<K, V>`.
pub const DEF_HASH_MAP: DefId = DefId(23);
/// `HashSet<T>`.
pub const DEF_HASH_SET: DefId = DefId(24);
/// `RefCell<T>`.
pub const DEF_REF_CELL: DefId = DefId(25);
/// `LocalCell<T>`.
pub const DEF_LOCAL_CELL: DefId = DefId(26);
/// `CancellationToken`.
pub const DEF_CANCELLATION_TOKEN: DefId = DefId(27);
/// `SystemTime`.
pub const DEF_SYSTEM_TIME: DefId = DefId(28);

/// `trait Copy`.
pub const TRAIT_COPY: DefId = DefId(32);
/// `trait Clone`.
pub const TRAIT_CLONE: DefId = DefId(33);
/// `trait Send`.
pub const TRAIT_SEND: DefId = DefId(34);
/// `trait Sync`.
pub const TRAIT_SYNC: DefId = DefId(35);
/// `trait Sized`.
pub const TRAIT_SIZED: DefId = DefId(36);
/// `trait Drop`.
pub const TRAIT_DROP: DefId = DefId(37);
/// `trait Display`.
pub const TRAIT_DISPLAY: DefId = DefId(38);
/// `trait Debug`.
pub const TRAIT_DEBUG: DefId = DefId(39);
/// `trait Eq`.
pub const TRAIT_EQ: DefId = DefId(40);
/// `trait Ord`.
pub const TRAIT_ORD: DefId = DefId(41);
/// `trait Hash`.
pub const TRAIT_HASH: DefId = DefId(42);
/// `trait From<E>`.
pub const TRAIT_FROM: DefId = DefId(43);
/// `trait Iterator<T>`.
pub const TRAIT_ITERATOR: DefId = DefId(45);
/// `trait IntoIterator<T>`.
pub const TRAIT_INTO_ITERATOR: DefId = DefId(46);
/// `trait Future<T>`.
pub const TRAIT_FUTURE: DefId = DefId(47);
/// `trait TryFrom`.
pub const TRAIT_TRY_FROM: DefId = DefId(48);

/// Display name of a builtin definition, if any.
pub fn def_name(def: DefId) -> Option<&'static str> {
    Some(match def.0 {
        0 => "Option",
        1 => "Result",
        2 => "Vec",
        3 => "Box",
        4 => "Shared",
        5 => "LocalShared",
        6 => "Weak",
        7 => "Mutex",
        8 => "LockGuard",
        9 => "Range",
        10 => "TryFromError",
        11 => "IoError",
        12 => "Path",
        13 => "File",
        14 => "Duration",
        15 => "Instant",
        16 => "TaskScope",
        17 => "Task",
        18 => "JoinError",
        19 => "ChannelError",
        20 => "Sender",
        21 => "Receiver",
        22 => "Iter",
        23 => "HashMap",
        24 => "HashSet",
        25 => "RefCell",
        26 => "LocalCell",
        27 => "CancellationToken",
        28 => "SystemTime",
        32 => "Copy",
        33 => "Clone",
        34 => "Send",
        35 => "Sync",
        36 => "Sized",
        37 => "Drop",
        38 => "Display",
        39 => "Debug",
        40 => "Eq",
        41 => "Ord",
        42 => "Hash",
        43 => "From",
        45 => "Iterator",
        46 => "IntoIterator",
        47 => "Future",
        48 => "TryFrom",
        _ => return None,
    })
}

/// Whether a definition id belongs to the builtin range.
pub const fn is_builtin_def(def: DefId) -> bool {
    def.0 < crate::types::BUILTIN_DEF_COUNT
}

// ---------------------------------------------------------------------------
// Method / associated-function tables
// ---------------------------------------------------------------------------

/// Canonical owner key of a builtin method table entry.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum OwnerKey {
    /// Primitive or named builtin type by canonical spelling.
    Named(String),
    /// Slice type `[T]`.
    Slice,
    /// Array type `[T; N]`.
    Array,
}

impl OwnerKey {
    /// Returns a canonical string key used in call resolutions.
    pub fn as_str(&self) -> &str {
        match self {
            Self::Named(name) => name.as_str(),
            Self::Slice => "Slice",
            Self::Array => "Array",
        }
    }
}

/// A builtin method definition.
#[derive(Clone, Debug)]
pub struct MethodDef {
    /// Owner type key.
    pub owner: OwnerKey,
    /// Method name.
    pub name: String,
    /// Receiver ownership mode.
    pub receiver_mode: ParamMode,
    /// Declared receiver type (may mention `generics`).
    pub receiver: TyId,
    /// Method-level generic parameters.
    pub generics: Vec<ParamId>,
    /// Non-receiver parameters: (mode, declared type).
    pub params: Vec<(ParamMode, TyId)>,
    /// Declared result type.
    pub ret: TyId,
    /// Whether calling the method returns `Future<ret>`.
    pub is_async: bool,
    /// Bounds on method generics.
    pub bounds: Vec<Bound>,
}

/// A builtin associated function (`String::new`, `Box::new`, ...).
#[derive(Clone, Debug)]
pub struct AssocFnDef {
    /// Owner type key.
    pub owner: OwnerKey,
    /// Function name.
    pub name: String,
    /// Generic parameters.
    pub generics: Vec<ParamId>,
    /// Parameters: (mode, declared type).
    pub params: Vec<(ParamMode, TyId)>,
    /// Declared result type.
    pub ret: TyId,
    /// When true, the first parameter accepts any integer type (used by
    /// `TryFrom`-style conversions; MVP-SIMPLIFICATION).
    pub any_int_input: bool,
}

/// How a builtin symbol maps to a type.
#[derive(Clone, Debug)]
pub enum BuiltinTypeRef {
    /// A primitive type spelling.
    Primitive(Ty),
    /// A builtin nominal definition.
    Nominal(DefId),
}

/// The complete builtin registry for one analysis run.
#[derive(Clone, Debug, Default)]
pub struct Builtins {
    /// Prelude names (`Bool`, `Option`, `Some`, ...).
    pub prelude: BTreeMap<String, SymbolId>,
    /// Builtin root/child modules by path (`["std"]`, `["std", "console"]`).
    pub modules: BTreeMap<Vec<String>, ModuleId>,
    /// Type symbols to their type reference.
    pub type_symbols: BTreeMap<SymbolId, BuiltinTypeRef>,
    /// Function symbols to their signatures.
    pub fn_sigs: BTreeMap<SymbolId, FnSig>,
    /// Function symbols to their canonical builtin paths (`"std::console::print"`).
    pub fn_paths: BTreeMap<SymbolId, &'static str>,
    /// Variant constructor symbols (`Some`, `None`, `Ok`, `Err`).
    pub variant_symbols: BTreeMap<SymbolId, (DefId, usize)>,
    /// Builtin methods.
    pub methods: Vec<MethodDef>,
    /// Builtin associated functions.
    pub assoc_fns: Vec<AssocFnDef>,
    /// `(trait, subject)` pairs satisfied without an explicit impl.
    pub trait_impls: Vec<(DefId, TyId)>,
    /// Builtin trait declaration symbols (`Copy`, `Display`, ...).
    pub trait_symbol_defs: BTreeMap<SymbolId, DefId>,
    /// Builtin trait definitions.
    pub traits: BTreeMap<DefId, TraitInfo>,
    /// Builtin nominal definitions.
    pub defs: BTreeMap<DefId, DefInfo>,
}

impl Builtins {
    /// Builds the builtin registry, declaring symbols into `table`.
    pub fn new(interner: &mut TypeInterner, table: &mut SymbolTable) -> Self {
        let mut builtins = Builtins::default();
        let span = builtin_span();

        // -- nominal definitions ------------------------------------------------
        let mut defs: BTreeMap<DefId, DefInfo> = BTreeMap::new();
        let mut def_generics: BTreeMap<DefId, Vec<ParamId>> = BTreeMap::new();

        let register_def = |defs: &mut BTreeMap<DefId, DefInfo>,
                            def_generics: &mut BTreeMap<DefId, Vec<ParamId>>,
                            interner: &mut TypeInterner,
                            def: DefId,
                            name: &str,
                            kind: NominalKind,
                            arity: u32,
                            opaque: bool,
                            variants: Vec<(&str, usize)>| {
            let generics: Vec<ParamId> = (0..arity)
                .map(|i| interner.new_param("T", def.0 * 100 + i))
                .collect();
            let variant_infos = variants
                .into_iter()
                .map(|(vname, arity)| VariantInfo {
                    name: vname.to_string(),
                    tuple: (0..arity)
                        .map(|i| {
                            interner.intern(Ty::Param(*generics.get(i).expect("variant arity")))
                        })
                        .collect(),
                    record: Vec::new(),
                    span,
                })
                .collect();
            def_generics.insert(def, generics.clone());
            defs.insert(
                def,
                DefInfo {
                    def,
                    name: name.to_string(),
                    module: ModuleId(u32::MAX),
                    kind,
                    generics,
                    bounds: Vec::new(),
                    fields: Vec::new(),
                    variants: variant_infos,
                    derive_copy: false,
                    repr_c: false,
                    opaque,
                    span,
                    visibility: Visibility::Public,
                },
            );
        };

        let opaque_structs: [(DefId, &str, u32); 9] = [
            (DEF_PATH, "Path", 0),
            (DEF_FILE, "File", 0),
            (DEF_DURATION, "Duration", 0),
            (DEF_INSTANT, "Instant", 0),
            (DEF_TASK_SCOPE, "TaskScope", 0),
            (DEF_SYSTEM_TIME, "SystemTime", 0),
            (DEF_CANCELLATION_TOKEN, "CancellationToken", 0),
            (DEF_LOCK_GUARD, "LockGuard", 1),
            (DEF_ITER, "Iter", 1),
        ];
        for (def, name, arity) in opaque_structs {
            register_def(
                &mut defs,
                &mut def_generics,
                interner,
                def,
                name,
                NominalKind::Struct,
                arity,
                true,
                Vec::new(),
            );
        }
        let generic_structs: [(DefId, &str); 10] = [
            (DEF_VEC, "Vec"),
            (DEF_BOX, "Box"),
            (DEF_SHARED, "Shared"),
            (DEF_LOCAL_SHARED, "LocalShared"),
            (DEF_WEAK, "Weak"),
            (DEF_MUTEX, "Mutex"),
            (DEF_RANGE, "Range"),
            (DEF_TASK, "Task"),
            (DEF_SENDER, "Sender"),
            (DEF_RECEIVER, "Receiver"),
        ];
        for (def, name) in generic_structs {
            register_def(
                &mut defs,
                &mut def_generics,
                interner,
                def,
                name,
                NominalKind::Struct,
                1,
                true,
                Vec::new(),
            );
        }
        for (def, name) in [(DEF_REF_CELL, "RefCell"), (DEF_LOCAL_CELL, "LocalCell")] {
            register_def(
                &mut defs,
                &mut def_generics,
                interner,
                def,
                name,
                NominalKind::Struct,
                1,
                true,
                Vec::new(),
            );
        }
        // Option and Result carry visible variants.
        register_def(
            &mut defs,
            &mut def_generics,
            interner,
            DEF_OPTION,
            "Option",
            NominalKind::Enum,
            1,
            false,
            vec![("None", 0), ("Some", 1)],
        );
        register_def(
            &mut defs,
            &mut def_generics,
            interner,
            DEF_RESULT,
            "Result",
            NominalKind::Enum,
            2,
            false,
            vec![("Ok", 1), ("Err", 1)],
        );
        // `Result::Err` carries the second type parameter (`E`), not `T`.
        if let Some(res_def) = defs.get_mut(&DEF_RESULT) {
            if res_def.generics.len() >= 2 && res_def.variants.len() >= 2 {
                let err_param = res_def.generics[1];
                res_def.variants[1].tuple = vec![interner.intern(Ty::Param(err_param))];
            }
        }
        for (def, name) in [
            (DEF_TRY_FROM_ERROR, "TryFromError"),
            (DEF_IO_ERROR, "IoError"),
            (DEF_JOIN_ERROR, "JoinError"),
            (DEF_CHANNEL_ERROR, "ChannelError"),
        ] {
            register_def(
                &mut defs,
                &mut def_generics,
                interner,
                def,
                name,
                NominalKind::Enum,
                0,
                false,
                Vec::new(),
            );
        }
        register_def(
            &mut defs,
            &mut def_generics,
            interner,
            DEF_HASH_MAP,
            "HashMap",
            NominalKind::Struct,
            2,
            true,
            Vec::new(),
        );
        register_def(
            &mut defs,
            &mut def_generics,
            interner,
            DEF_HASH_SET,
            "HashSet",
            NominalKind::Struct,
            1,
            true,
            Vec::new(),
        );

        // -- module tree --------------------------------------------------------
        fn module_for(def: DefId, modules: &BTreeMap<Vec<String>, ModuleId>) -> ModuleId {
            let m = |path: &[&str]| -> ModuleId {
                let ids: Vec<String> = path.iter().map(|s| s.to_string()).collect();
                modules[&ids]
            };
            match def {
                DEF_IO_ERROR => m(&["std", "console"]),
                DEF_PATH | DEF_FILE => m(&["std", "filesystem"]),
                DEF_TASK_SCOPE
                | DEF_TASK
                | DEF_JOIN_ERROR
                | DEF_CHANNEL_ERROR
                | DEF_SENDER
                | DEF_RECEIVER
                | DEF_CANCELLATION_TOKEN => m(&["std", "concurrency"]),
                DEF_DURATION | DEF_INSTANT | DEF_SYSTEM_TIME => m(&["std", "time"]),
                DEF_MUTEX | DEF_LOCK_GUARD | DEF_REF_CELL | DEF_LOCAL_CELL => m(&["std", "sync"]),
                DEF_VEC | DEF_HASH_MAP | DEF_HASH_SET => m(&["std", "collections"]),
                DEF_BOX | DEF_SHARED | DEF_LOCAL_SHARED | DEF_WEAK => m(&["std", "memory"]),
                DEF_TRY_FROM_ERROR => m(&["std", "numeric"]),
                _ => m(&["std"]),
            }
        }

        let module_paths: [&[&str]; 11] = [
            &["std"],
            &["std", "console"],
            &["std", "string"],
            &["std", "memory"],
            &["std", "sync"],
            &["std", "collections"],
            &["std", "filesystem"],
            &["std", "concurrency"],
            &["std", "time"],
            &["std", "numeric"],
            &["nxr_async"],
        ];
        for path in module_paths {
            let ids: Vec<String> = path.iter().map(|s| s.to_string()).collect();
            let id = table.add_module(
                ids.clone(),
                FileId(u32::MAX),
                None,
                false,
                Visibility::Public,
                span,
            );
            builtins.modules.insert(ids, id);
        }
        let std = builtins.modules[&vec!["std".to_string()]];
        for child in [
            "console",
            "string",
            "memory",
            "sync",
            "collections",
            "filesystem",
            "concurrency",
            "time",
            "numeric",
        ] {
            let child_id = builtins.modules[&vec!["std".to_string(), child.to_string()]];
            table.add_child(std, child, child_id);
        }

        // -- helper closures ----------------------------------------------------
        fn declare_symbol(
            table: &mut SymbolTable,
            module: ModuleId,
            name: &str,
            kind: crate::symbols::SymbolKind,
            span: Span,
        ) -> SymbolId {
            let id = SymbolId(table.symbols().len() as u32);
            let symbol = Symbol {
                id,
                name: name.to_string(),
                kind,
                module,
                visibility: Visibility::Public,
                span,
                node: None,
            };
            let _ = table.declare_item(module, symbol);
            id
        }

        // -- primitive types ----------------------------------------------------
        let primitives: [(&str, Ty); 19] = [
            ("Bool", Ty::Bool),
            ("I8", Ty::I8),
            ("I16", Ty::I16),
            ("I32", Ty::I32),
            ("I64", Ty::I64),
            ("I128", Ty::I128),
            ("Isize", Ty::Isize),
            ("U8", Ty::U8),
            ("U16", Ty::U16),
            ("U32", Ty::U32),
            ("U64", Ty::U64),
            ("U128", Ty::U128),
            ("Usize", Ty::Usize),
            ("F32", Ty::F32),
            ("F64", Ty::F64),
            ("Char", Ty::Char),
            ("String", Ty::String),
            ("str", Ty::Str),
            ("Never", Ty::Never),
        ];
        let string_mod = builtins.modules[&vec!["std".to_string(), "string".to_string()]];
        for (name, ty) in primitives {
            let module = if name == "String" { string_mod } else { std };
            let id = declare_symbol(
                table,
                module,
                name,
                crate::symbols::SymbolKind::Struct,
                span,
            );
            builtins
                .type_symbols
                .insert(id, BuiltinTypeRef::Primitive(ty));
            builtins.prelude.insert(name.to_string(), id);
        }
        // `str` is also reachable through `std::string`.
        {
            let id = declare_symbol(
                table,
                string_mod,
                "str",
                crate::symbols::SymbolKind::Struct,
                span,
            );
            builtins
                .type_symbols
                .insert(id, BuiltinTypeRef::Primitive(Ty::Str));
        }

        // -- nominal builtin type symbols ---------------------------------------
        let nominal: [(DefId, &str, NominalKind, bool); 26] = [
            (DEF_OPTION, "Option", NominalKind::Enum, true),
            (DEF_RESULT, "Result", NominalKind::Enum, true),
            (DEF_VEC, "Vec", NominalKind::Struct, false),
            (DEF_BOX, "Box", NominalKind::Struct, false),
            (DEF_SHARED, "Shared", NominalKind::Struct, false),
            (DEF_LOCAL_SHARED, "LocalShared", NominalKind::Struct, false),
            (DEF_WEAK, "Weak", NominalKind::Struct, false),
            (DEF_MUTEX, "Mutex", NominalKind::Struct, false),
            (DEF_LOCK_GUARD, "LockGuard", NominalKind::Struct, false),
            (DEF_RANGE, "Range", NominalKind::Struct, false),
            (DEF_TRY_FROM_ERROR, "TryFromError", NominalKind::Enum, false),
            (DEF_IO_ERROR, "IoError", NominalKind::Enum, false),
            (DEF_PATH, "Path", NominalKind::Struct, false),
            (DEF_FILE, "File", NominalKind::Struct, false),
            (DEF_DURATION, "Duration", NominalKind::Struct, false),
            (DEF_INSTANT, "Instant", NominalKind::Struct, false),
            (DEF_TASK_SCOPE, "TaskScope", NominalKind::Struct, false),
            (DEF_TASK, "Task", NominalKind::Struct, false),
            (DEF_JOIN_ERROR, "JoinError", NominalKind::Enum, false),
            (DEF_CHANNEL_ERROR, "ChannelError", NominalKind::Enum, false),
            (DEF_SENDER, "Sender", NominalKind::Struct, false),
            (DEF_RECEIVER, "Receiver", NominalKind::Struct, false),
            (DEF_ITER, "Iter", NominalKind::Struct, false),
            (DEF_HASH_MAP, "HashMap", NominalKind::Struct, false),
            (DEF_HASH_SET, "HashSet", NominalKind::Struct, false),
            (DEF_REF_CELL, "RefCell", NominalKind::Struct, false),
        ];
        for (def, name, kind, prelude) in nominal {
            let module = module_for(def, &builtins.modules);
            let id = declare_symbol(
                table,
                module,
                name,
                match kind {
                    NominalKind::Struct => crate::symbols::SymbolKind::Struct,
                    NominalKind::Enum => crate::symbols::SymbolKind::Enum,
                },
                span,
            );
            builtins
                .type_symbols
                .insert(id, BuiltinTypeRef::Nominal(def));
            if prelude {
                builtins.prelude.insert(name.to_string(), id);
            }
        }

        // -- prelude variant constructors ---------------------------------------
        for (name, def, index) in [
            ("None", DEF_OPTION, 0usize),
            ("Some", DEF_OPTION, 1),
            ("Ok", DEF_RESULT, 0),
            ("Err", DEF_RESULT, 1),
        ] {
            let id = declare_symbol(table, std, name, crate::symbols::SymbolKind::Enum, span);
            builtins.variant_symbols.insert(id, (def, index));
            builtins.prelude.insert(name.to_string(), id);
        }

        // -- builtin functions ---------------------------------------------------
        let console = builtins.modules[&vec!["std".to_string(), "console".to_string()]];
        let memory = builtins.modules[&vec!["std".to_string(), "memory".to_string()]];
        let filesystem = builtins.modules[&vec!["std".to_string(), "filesystem".to_string()]];
        let concurrency = builtins.modules[&vec!["std".to_string(), "concurrency".to_string()]];
        let nxr_async = builtins.modules[&vec!["nxr_async".to_string()]];

        let result_ty = |interner: &mut TypeInterner, ok: TyId, err: TyId| {
            interner.intern(Ty::Enum(DEF_RESULT, vec![ok, err]))
        };
        let unit = |interner: &mut TypeInterner| interner.intern(Ty::Unit);

        // print<T: Display>(borrow value: T) -> Result<(), IoError>
        let print_sig = {
            let t = interner.new_param("T", 900_000);
            let t_ty = interner.intern(Ty::Param(t));
            let unit_ty = unit(interner);
            let io_error_ty = interner.intern(Ty::Enum(DEF_IO_ERROR, vec![]));
            let ret = result_ty(interner, unit_ty, io_error_ty);
            FnSig {
                generics: vec![t],
                bounds: vec![Bound {
                    subject: t_ty,
                    trait_def: TRAIT_DISPLAY,
                    args: Vec::new(),
                    span,
                }],
                params: vec![ParamDecl {
                    name: "value".into(),
                    mode: ParamMode::Borrow,
                    ty: t_ty,
                    symbol: SymbolId(u32::MAX),
                    receiver: false,
                }],
                ret: Some(ret),
                is_async: false,
            }
        };
        let id = declare_symbol(
            table,
            console,
            "print",
            crate::symbols::SymbolKind::Function,
            span,
        );
        builtins.fn_sigs.insert(id, print_sig);
        builtins.fn_paths.insert(id, "std::console::print");

        // write(borrow text: str) -> Result<(), IoError>
        let write_sig = {
            let unit_ty = unit(interner);
            let io_error_ty = interner.intern(Ty::Enum(DEF_IO_ERROR, vec![]));
            let ret = result_ty(interner, unit_ty, io_error_ty);
            FnSig {
                generics: Vec::new(),
                bounds: Vec::new(),
                params: vec![ParamDecl {
                    name: "text".into(),
                    mode: ParamMode::Borrow,
                    ty: interner.intern(Ty::Str),
                    symbol: SymbolId(u32::MAX),
                    receiver: false,
                }],
                ret: Some(ret),
                is_async: false,
            }
        };
        let id = declare_symbol(
            table,
            console,
            "write",
            crate::symbols::SymbolKind::Function,
            span,
        );
        builtins.fn_sigs.insert(id, write_sig);
        builtins.fn_paths.insert(id, "std::console::write");

        // panic(message: str) -> !
        let panic_sig = FnSig {
            generics: Vec::new(),
            bounds: Vec::new(),
            params: vec![ParamDecl {
                name: "message".into(),
                mode: ParamMode::Borrow,
                ty: interner.intern(Ty::Str),
                symbol: SymbolId(u32::MAX),
                receiver: false,
            }],
            ret: Some(interner.intern(Ty::Never)),
            is_async: false,
        };
        let id = declare_symbol(
            table,
            std,
            "panic",
            crate::symbols::SymbolKind::Function,
            span,
        );
        builtins.fn_sigs.insert(id, panic_sig);
        builtins.fn_paths.insert(id, "std::panic");

        // assert(condition: Bool) -> ()
        let assert_sig = FnSig {
            generics: Vec::new(),
            bounds: Vec::new(),
            params: vec![ParamDecl {
                name: "condition".into(),
                mode: ParamMode::Borrow,
                ty: interner.intern(Ty::Bool),
                symbol: SymbolId(u32::MAX),
                receiver: false,
            }],
            ret: Some(unit(interner)),
            is_async: false,
        };
        let id = declare_symbol(
            table,
            std,
            "assert",
            crate::symbols::SymbolKind::Function,
            span,
        );
        builtins.fn_sigs.insert(id, assert_sig);
        builtins.fn_paths.insert(id, "std::assert");
        builtins.prelude.insert("assert".to_string(), id);

        // split_at_mut<T>(mut values: [T], at: Usize) -> (mut [T], mut [T])
        let split_sig = {
            let t = interner.new_param("T", 900_001);
            let t_ty = interner.intern(Ty::Param(t));
            let slice = interner.intern(Ty::Slice(t_ty));
            let mut_slice = interner.intern(Ty::Reference(RefMode::Mut, slice));
            let ret = interner.intern(Ty::Tuple(vec![mut_slice, mut_slice]));
            FnSig {
                generics: vec![t],
                bounds: Vec::new(),
                params: vec![
                    ParamDecl {
                        name: "values".into(),
                        mode: ParamMode::Mut,
                        ty: slice,
                        symbol: SymbolId(u32::MAX),
                        receiver: false,
                    },
                    ParamDecl {
                        name: "at".into(),
                        mode: ParamMode::Borrow,
                        ty: interner.intern(Ty::Usize),
                        symbol: SymbolId(u32::MAX),
                        receiver: false,
                    },
                ],
                ret: Some(ret),
                is_async: false,
            }
        };
        let id = declare_symbol(
            table,
            memory,
            "split_at_mut",
            crate::symbols::SymbolKind::Function,
            span,
        );
        builtins.fn_sigs.insert(id, split_sig);
        builtins.fn_paths.insert(id, "std::memory::split_at_mut");

        // std::filesystem::read_to_string(take path: Path) -> Result<String, IoError>
        let read_sig = {
            let io_error_ty = interner.intern(Ty::Enum(DEF_IO_ERROR, vec![]));
            let string_ty = interner.intern(Ty::String);
            let path_ty = interner.intern(Ty::Struct(DEF_PATH, vec![]));
            let ret = result_ty(interner, string_ty, io_error_ty);
            FnSig {
                generics: Vec::new(),
                bounds: Vec::new(),
                params: vec![ParamDecl {
                    name: "path".into(),
                    mode: ParamMode::Take,
                    ty: path_ty,
                    symbol: SymbolId(u32::MAX),
                    receiver: false,
                }],
                ret: Some(ret),
                is_async: false,
            }
        };
        let id = declare_symbol(
            table,
            filesystem,
            "read_to_string",
            crate::symbols::SymbolKind::Function,
            span,
        );
        builtins.fn_sigs.insert(id, read_sig);
        builtins
            .fn_paths
            .insert(id, "std::filesystem::read_to_string");

        // std::concurrency::channel<T>(capacity: Usize) -> (Sender<T>, Receiver<T>)
        let channel_sig = {
            let t = interner.new_param("T", 900_002);
            let t_ty = interner.intern(Ty::Param(t));
            let sender_ty = interner.intern(Ty::Struct(DEF_SENDER, vec![t_ty]));
            let receiver_ty = interner.intern(Ty::Struct(DEF_RECEIVER, vec![t_ty]));
            let ret = interner.intern(Ty::Tuple(vec![sender_ty, receiver_ty]));
            FnSig {
                generics: vec![t],
                bounds: Vec::new(),
                params: vec![ParamDecl {
                    name: "capacity".into(),
                    mode: ParamMode::Borrow,
                    ty: interner.intern(Ty::Usize),
                    symbol: SymbolId(u32::MAX),
                    receiver: false,
                }],
                ret: Some(ret),
                is_async: false,
            }
        };
        let id = declare_symbol(
            table,
            concurrency,
            "channel",
            crate::symbols::SymbolKind::Function,
            span,
        );
        builtins.fn_sigs.insert(id, channel_sig);
        builtins.fn_paths.insert(id, "std::concurrency::channel");

        // nxr_async::sleep(duration: Duration) -> Future<()> (async fn)
        let sleep_sig = FnSig {
            generics: Vec::new(),
            bounds: Vec::new(),
            params: vec![ParamDecl {
                name: "duration".into(),
                mode: ParamMode::Borrow,
                ty: interner.intern(Ty::Struct(DEF_DURATION, vec![])),
                symbol: SymbolId(u32::MAX),
                receiver: false,
            }],
            ret: Some(unit(interner)),
            is_async: true,
        };
        let id = declare_symbol(
            table,
            nxr_async,
            "sleep",
            crate::symbols::SymbolKind::Function,
            span,
        );
        builtins.fn_sigs.insert(id, sleep_sig);
        builtins.fn_paths.insert(id, "nxr_async::sleep");

        // -- traits --------------------------------------------------------------
        let mut traits: BTreeMap<DefId, TraitInfo> = BTreeMap::new();
        fn declare_trait(
            traits: &mut BTreeMap<DefId, TraitInfo>,
            interner: &mut TypeInterner,
            def: DefId,
            name: &str,
            extra_generics: Vec<ParamId>,
            methods: Vec<(&str, FnSig)>,
            span: Span,
        ) -> (ParamId, TyId) {
            let self_param = interner.new_param("Self", def.0 * 1000 + 999);
            let self_ty = interner.intern(Ty::Param(self_param));
            let methods = methods
                .into_iter()
                .map(|(mname, mut sig)| {
                    // Trait methods declared with a receiver take `Self`.
                    if let Some(receiver) = sig.params.first_mut() {
                        if receiver.receiver {
                            receiver.ty = self_ty;
                        }
                    }
                    (mname.to_string(), sig, span)
                })
                .collect();
            let mut generics = vec![self_param];
            generics.extend(extra_generics);
            traits.insert(
                def,
                TraitInfo {
                    def,
                    name: name.to_string(),
                    module: ModuleId(u32::MAX),
                    generics,
                    bounds: Vec::new(),
                    methods,
                    assoc_consts: Vec::new(),
                    span,
                    visibility: Visibility::Public,
                },
            );
            (self_param, self_ty)
        }

        declare_trait(
            &mut traits,
            interner,
            TRAIT_COPY,
            "Copy",
            Vec::new(),
            Vec::new(),
            span,
        );
        declare_trait(
            &mut traits,
            interner,
            TRAIT_CLONE,
            "Clone",
            Vec::new(),
            Vec::new(),
            span,
        );
        declare_trait(
            &mut traits,
            interner,
            TRAIT_SEND,
            "Send",
            Vec::new(),
            Vec::new(),
            span,
        );
        declare_trait(
            &mut traits,
            interner,
            TRAIT_SYNC,
            "Sync",
            Vec::new(),
            Vec::new(),
            span,
        );
        declare_trait(
            &mut traits,
            interner,
            TRAIT_SIZED,
            "Sized",
            Vec::new(),
            Vec::new(),
            span,
        );
        declare_trait(
            &mut traits,
            interner,
            TRAIT_DISPLAY,
            "Display",
            Vec::new(),
            Vec::new(),
            span,
        );
        declare_trait(
            &mut traits,
            interner,
            TRAIT_DEBUG,
            "Debug",
            Vec::new(),
            Vec::new(),
            span,
        );
        declare_trait(
            &mut traits,
            interner,
            TRAIT_EQ,
            "Eq",
            Vec::new(),
            Vec::new(),
            span,
        );
        declare_trait(
            &mut traits,
            interner,
            TRAIT_ORD,
            "Ord",
            Vec::new(),
            Vec::new(),
            span,
        );
        declare_trait(
            &mut traits,
            interner,
            TRAIT_HASH,
            "Hash",
            Vec::new(),
            Vec::new(),
            span,
        );
        let drop_unit_ty = interner.intern(Ty::Unit);
        declare_trait(
            &mut traits,
            interner,
            TRAIT_DROP,
            "Drop",
            Vec::new(),
            vec![(
                "drop",
                FnSig {
                    generics: Vec::new(),
                    bounds: Vec::new(),
                    params: vec![ParamDecl {
                        name: "self".into(),
                        mode: ParamMode::Mut,
                        ty: drop_unit_ty, // replaced with Self below
                        symbol: SymbolId(u32::MAX),
                        receiver: true,
                    }],
                    ret: Some(drop_unit_ty),
                    is_async: false,
                },
            )],
            span,
        );
        {
            let e = interner.new_param("E", 910_000);
            let e_ty = interner.intern(Ty::Param(e));
            let (_from_self, from_self_ty) = declare_trait(
                &mut traits,
                interner,
                TRAIT_FROM,
                "From",
                vec![e],
                vec![(
                    "from",
                    FnSig {
                        generics: Vec::new(),
                        bounds: Vec::new(),
                        params: vec![ParamDecl {
                            name: "value".into(),
                            mode: ParamMode::Borrow,
                            ty: e_ty, // the source type E
                            symbol: SymbolId(u32::MAX),
                            receiver: false,
                        }],
                        // Result is `Self`; patched below.
                        ret: Some(e_ty),
                        is_async: false,
                    },
                )],
                span,
            );
            // `From<E>` converts *to* Self: `fn from(value: E) -> Self`.
            if let Some(info) = traits.get_mut(&TRAIT_FROM) {
                if let Some((_, sig, _)) = info.methods.first_mut() {
                    sig.ret = Some(from_self_ty);
                }
            }
        }
        {
            let t = interner.new_param("T", 910_001);
            let t_ty = interner.intern(Ty::Param(t));
            let option_t = interner.intern(Ty::Enum(DEF_OPTION, vec![t_ty]));
            declare_trait(
                &mut traits,
                interner,
                TRAIT_ITERATOR,
                "Iterator",
                vec![t],
                vec![(
                    "next",
                    FnSig {
                        generics: Vec::new(),
                        bounds: Vec::new(),
                        params: vec![ParamDecl {
                            name: "self".into(),
                            mode: ParamMode::Mut,
                            ty: t_ty, // receiver replaced with Self
                            symbol: SymbolId(u32::MAX),
                            receiver: true,
                        }],
                        ret: Some(option_t),
                        is_async: false,
                    },
                )],
                span,
            );
            declare_trait(
                &mut traits,
                interner,
                TRAIT_INTO_ITERATOR,
                "IntoIterator",
                vec![t],
                Vec::new(),
                span,
            );
            declare_trait(
                &mut traits,
                interner,
                TRAIT_FUTURE,
                "Future",
                vec![t],
                Vec::new(),
                span,
            );
            declare_trait(
                &mut traits,
                interner,
                TRAIT_TRY_FROM,
                "TryFrom",
                vec![t],
                Vec::new(),
                span,
            );
        }
        // Declare trait symbols in `std` for path resolution.
        for (def, info) in &traits {
            let id = declare_symbol(
                table,
                std,
                &info.name,
                crate::symbols::SymbolKind::Trait,
                span,
            );
            builtins.trait_symbol_defs.insert(id, *def);
            builtins.prelude.insert(info.name.clone(), id);
        }

        // -- builtin (trait, subject) impls --------------------------------------
        let mut trait_impls = Vec::new();
        for subject in [
            Ty::Bool,
            Ty::I8,
            Ty::I16,
            Ty::I32,
            Ty::I64,
            Ty::I128,
            Ty::Isize,
            Ty::U8,
            Ty::U16,
            Ty::U32,
            Ty::U64,
            Ty::U128,
            Ty::Usize,
            Ty::F32,
            Ty::F64,
            Ty::Char,
            Ty::String,
            Ty::Str,
        ] {
            let subject_ty = interner.intern(subject);
            for trait_def in [
                TRAIT_DISPLAY,
                TRAIT_DEBUG,
                TRAIT_EQ,
                TRAIT_ORD,
                TRAIT_HASH,
                TRAIT_CLONE,
            ] {
                trait_impls.push((trait_def, subject_ty));
            }
        }

        // -- methods -------------------------------------------------------------
        let mut methods: Vec<MethodDef> = Vec::new();
        let mut assoc_fns: Vec<AssocFnDef> = Vec::new();

        let named = |name: &str| OwnerKey::Named(name.to_string());

        // Helper to intern a list of types after building params.
        macro_rules! method {
            ($owner:expr, $name:expr, $rmode:expr, $rty:expr, [$($g:expr),*], [$(($pm:expr, $pt:expr)),*], $ret:expr, $async:expr) => {{
                let receiver = $rty;
                let params: Vec<(ParamMode, TyId)> = vec![$(($pm, $pt)),*];
                methods.push(MethodDef {
                    owner: $owner,
                    name: $name.to_string(),
                    receiver_mode: $rmode,
                    receiver,
                    generics: vec![$($g),*],
                    params,
                    ret: $ret,
                    is_async: $async,
                    bounds: Vec::new(),
                });
            }};
        }

        // String methods.
        {
            let string_ty = interner.intern(Ty::String);
            let str_ty = interner.intern(Ty::Str);
            let usize_ty = interner.intern(Ty::Usize);
            let unit_ty = unit(interner);
            method!(
                named("String"),
                "len_bytes",
                ParamMode::Borrow,
                string_ty,
                [],
                [],
                usize_ty,
                false
            );
            method!(
                named("String"),
                "is_empty",
                ParamMode::Borrow,
                string_ty,
                [],
                [],
                interner.intern(Ty::Bool),
                false
            );
            method!(
                named("String"),
                "as_str",
                ParamMode::Borrow,
                string_ty,
                [],
                [],
                str_ty,
                false
            );
            method!(
                named("String"),
                "push_str",
                ParamMode::Mut,
                string_ty,
                [],
                [(ParamMode::Borrow, str_ty)],
                unit_ty,
                false
            );
        }
        // str methods.
        {
            let str_ty = interner.intern(Ty::Str);
            let usize_ty = interner.intern(Ty::Usize);
            let bool_ty = interner.intern(Ty::Bool);
            method!(
                named("str"),
                "len_bytes",
                ParamMode::Borrow,
                str_ty,
                [],
                [],
                usize_ty,
                false
            );
            method!(
                named("str"),
                "is_empty",
                ParamMode::Borrow,
                str_ty,
                [],
                [],
                bool_ty,
                false
            );
            method!(
                named("str"),
                "contains",
                ParamMode::Borrow,
                str_ty,
                [],
                [(ParamMode::Borrow, str_ty)],
                bool_ty,
                false
            );
            method!(
                named("str"),
                "starts_with",
                ParamMode::Borrow,
                str_ty,
                [],
                [(ParamMode::Borrow, str_ty)],
                bool_ty,
                false
            );
        }
        // to_string on Display-able primitives.
        for owner in [
            "Bool", "I8", "I16", "I32", "I64", "I128", "Isize", "U8", "U16", "U32", "U64", "U128",
            "Usize", "F32", "F64", "Char",
        ] {
            let owner_ty = match owner {
                "Bool" => Ty::Bool,
                "I8" => Ty::I8,
                "I16" => Ty::I16,
                "I32" => Ty::I32,
                "I64" => Ty::I64,
                "I128" => Ty::I128,
                "Isize" => Ty::Isize,
                "U8" => Ty::U8,
                "U16" => Ty::U16,
                "U32" => Ty::U32,
                "U64" => Ty::U64,
                "U128" => Ty::U128,
                "Usize" => Ty::Usize,
                "F32" => Ty::F32,
                "F64" => Ty::F64,
                _ => Ty::Char,
            };
            let owner_ty = interner.intern(owner_ty);
            let string_ty = interner.intern(Ty::String);
            method!(
                named(owner),
                "to_string",
                ParamMode::Borrow,
                owner_ty,
                [],
                [],
                string_ty,
                false
            );
        }
        // Option / Result methods.
        {
            let t = interner.new_param("T", 901_000);
            let t_ty = interner.intern(Ty::Param(t));
            let e = interner.new_param("E", 901_001);
            let e_ty = interner.intern(Ty::Param(e));
            let option_t = interner.intern(Ty::Enum(DEF_OPTION, vec![t_ty]));
            let option_e = interner.intern(Ty::Enum(DEF_OPTION, vec![e_ty]));
            let result_te = interner.intern(Ty::Enum(DEF_RESULT, vec![t_ty, e_ty]));
            let bool_ty = interner.intern(Ty::Bool);
            method!(
                named("Option"),
                "is_some",
                ParamMode::Borrow,
                option_t,
                [t],
                [],
                bool_ty,
                false
            );
            method!(
                named("Option"),
                "is_none",
                ParamMode::Borrow,
                option_t,
                [t],
                [],
                bool_ty,
                false
            );
            method!(
                named("Result"),
                "ok",
                ParamMode::Borrow,
                result_te,
                [t, e],
                [],
                option_t,
                false
            );
            method!(
                named("Result"),
                "err",
                ParamMode::Borrow,
                result_te,
                [t, e],
                [],
                option_e,
                false
            );
        }
        // Slice and array methods.
        for owner in [OwnerKey::Slice, OwnerKey::Array] {
            let t = interner.new_param("T", 902_000);
            let t_ty = interner.intern(Ty::Param(t));
            let elem = match owner {
                OwnerKey::Slice => interner.intern(Ty::Slice(t_ty)),
                _ => interner.intern(Ty::Array(t_ty, 0)),
            };
            let borrow_elem = interner.intern(Ty::Reference(RefMode::Borrow, t_ty));
            let option_borrow = interner.intern(Ty::Enum(DEF_OPTION, vec![borrow_elem]));
            let usize_ty = interner.intern(Ty::Usize);
            let bool_ty = interner.intern(Ty::Bool);
            method!(
                owner.clone(),
                "first",
                ParamMode::Borrow,
                elem,
                [t],
                [],
                option_borrow,
                false
            );
            method!(
                owner.clone(),
                "last",
                ParamMode::Borrow,
                elem,
                [t],
                [],
                option_borrow,
                false
            );
            method!(
                owner.clone(),
                "len",
                ParamMode::Borrow,
                elem,
                [t],
                [],
                usize_ty,
                false
            );
            method!(
                owner.clone(),
                "is_empty",
                ParamMode::Borrow,
                elem,
                [t],
                [],
                bool_ty,
                false
            );
            method!(
                owner.clone(),
                "get",
                ParamMode::Borrow,
                elem,
                [t],
                [(ParamMode::Borrow, usize_ty)],
                option_borrow,
                false
            );
        }
        // Vec methods.
        {
            let t = interner.new_param("T", 903_000);
            let t_ty = interner.intern(Ty::Param(t));
            let vec_t = interner.intern(Ty::Struct(DEF_VEC, vec![t_ty]));
            let usize_ty = interner.intern(Ty::Usize);
            let unit_ty = unit(interner);
            let option_t = interner.intern(Ty::Enum(DEF_OPTION, vec![t_ty]));
            let borrow_t = interner.intern(Ty::Reference(RefMode::Borrow, t_ty));
            let option_borrow = interner.intern(Ty::Enum(DEF_OPTION, vec![borrow_t]));
            let bool_ty = interner.intern(Ty::Bool);
            method!(
                named("Vec"),
                "push",
                ParamMode::Mut,
                vec_t,
                [t],
                [(ParamMode::Take, t_ty)],
                unit_ty,
                false
            );
            method!(
                named("Vec"),
                "pop",
                ParamMode::Mut,
                vec_t,
                [t],
                [],
                option_t,
                false
            );
            method!(
                named("Vec"),
                "len",
                ParamMode::Borrow,
                vec_t,
                [t],
                [],
                usize_ty,
                false
            );
            method!(
                named("Vec"),
                "is_empty",
                ParamMode::Borrow,
                vec_t,
                [t],
                [],
                bool_ty,
                false
            );
            method!(
                named("Vec"),
                "get",
                ParamMode::Borrow,
                vec_t,
                [t],
                [(ParamMode::Borrow, usize_ty)],
                option_borrow,
                false
            );
        }
        // Mutex / LockGuard.
        {
            let t = interner.new_param("T", 904_000);
            let t_ty = interner.intern(Ty::Param(t));
            let mutex_t = interner.intern(Ty::Struct(DEF_MUTEX, vec![t_ty]));
            let guard_t = interner.intern(Ty::Struct(DEF_LOCK_GUARD, vec![t_ty]));
            let mut_t = interner.intern(Ty::Reference(RefMode::Mut, t_ty));
            method!(
                named("Mutex"),
                "lock",
                ParamMode::Borrow,
                mutex_t,
                [t],
                [],
                guard_t,
                false
            );
            method!(
                named("LockGuard"),
                "get_mut",
                ParamMode::Take,
                guard_t,
                [t],
                [],
                mut_t,
                false
            );
        }
        // TaskScope::spawn.
        {
            let t = interner.new_param("T", 905_000);
            let t_ty = interner.intern(Ty::Param(t));
            let scope_ty = interner.intern(Ty::Struct(DEF_TASK_SCOPE, vec![]));
            let future_t = interner.intern(Ty::Future(t_ty));
            let task_t = interner.intern(Ty::Struct(DEF_TASK, vec![t_ty]));
            method!(
                named("TaskScope"),
                "spawn",
                ParamMode::Borrow,
                scope_ty,
                [t],
                [(ParamMode::Take, future_t)],
                task_t,
                false
            );
        }
        // Channel send/recv (async).
        {
            let t = interner.new_param("T", 906_000);
            let t_ty = interner.intern(Ty::Param(t));
            let sender_t = interner.intern(Ty::Struct(DEF_SENDER, vec![t_ty]));
            let receiver_t = interner.intern(Ty::Struct(DEF_RECEIVER, vec![t_ty]));
            let unit_ty = unit(interner);
            let channel_error_ty = interner.intern(Ty::Enum(DEF_CHANNEL_ERROR, vec![]));
            let channel_result =
                interner.intern(Ty::Enum(DEF_RESULT, vec![unit_ty, channel_error_ty]));
            let recv_result = interner.intern(Ty::Enum(DEF_RESULT, vec![t_ty, channel_error_ty]));
            method!(
                named("Sender"),
                "send",
                ParamMode::Mut,
                sender_t,
                [t],
                [(ParamMode::Take, t_ty)],
                channel_result,
                true
            );
            method!(
                named("Receiver"),
                "recv",
                ParamMode::Borrow,
                receiver_t,
                [t],
                [],
                recv_result,
                true
            );
        }

        // -- associated functions -------------------------------------------------
        macro_rules! assoc {
            ($owner:expr, $name:expr, [$($g:expr),*], [$(($pm:expr, $pt:expr)),*], $ret:expr) => {{
                assoc_fns.push(AssocFnDef {
                    owner: $owner,
                    name: $name.to_string(),
                    generics: vec![$($g),*],
                    params: vec![$(($pm, $pt)),*],
                    ret: $ret,
                    any_int_input: false,
                });
            }};
        }
        {
            let string_ty = interner.intern(Ty::String);
            let str_ty = interner.intern(Ty::Str);
            assoc!(named("String"), "new", [], [], string_ty);
            assoc!(
                named("String"),
                "from",
                [],
                [(ParamMode::Borrow, str_ty)],
                string_ty
            );
        }
        {
            let t = interner.new_param("T", 907_000);
            let t_ty = interner.intern(Ty::Param(t));
            let vec_t = interner.intern(Ty::Struct(DEF_VEC, vec![t_ty]));
            assoc!(named("Vec"), "new", [t], [], vec_t);
        }
        for (owner, def) in [
            (named("Box"), DEF_BOX),
            (named("Shared"), DEF_SHARED),
            (named("LocalShared"), DEF_LOCAL_SHARED),
            (named("Mutex"), DEF_MUTEX),
            (named("RefCell"), DEF_REF_CELL),
        ] {
            let t = interner.new_param("T", 908_000);
            let t_ty = interner.intern(Ty::Param(t));
            let ret = interner.intern(Ty::Struct(def, vec![t_ty]));
            assoc!(owner, "new", [t], [(ParamMode::Take, t_ty)], ret);
        }
        {
            let duration = interner.intern(Ty::Struct(DEF_DURATION, vec![]));
            assoc!(
                named("Duration"),
                "from_millis",
                [],
                [(ParamMode::Borrow, interner.intern(Ty::U64))],
                duration
            );
        }
        // Integer TryFrom conversions: `I32::try_from(x: <any int>) -> Result<I32, TryFromError>`.
        for owner in [
            "I8", "I16", "I32", "I64", "I128", "Isize", "U8", "U16", "U32", "U64", "U128", "Usize",
        ] {
            let owner_ty = interner.intern(special_int_ty(owner));
            let try_from_error_ty = interner.intern(Ty::Enum(DEF_TRY_FROM_ERROR, vec![]));
            let ret = interner.intern(Ty::Enum(DEF_RESULT, vec![owner_ty, try_from_error_ty]));
            let placeholder = interner.intern(Ty::I32);
            assoc_fns.push(AssocFnDef {
                owner: named(owner),
                name: "try_from".to_string(),
                generics: Vec::new(),
                params: vec![(ParamMode::Borrow, placeholder)],
                ret,
                any_int_input: true,
            });
        }

        builtins.methods = methods;
        builtins.assoc_fns = assoc_fns;
        builtins.trait_impls = trait_impls;
        builtins.traits = traits;
        builtins.defs = defs;
        builtins
    }
}

fn special_int_ty(name: &str) -> Ty {
    match name {
        "I8" => Ty::I8,
        "I16" => Ty::I16,
        "I32" => Ty::I32,
        "I64" => Ty::I64,
        "I128" => Ty::I128,
        "Isize" => Ty::Isize,
        "U8" => Ty::U8,
        "U16" => Ty::U16,
        "U32" => Ty::U32,
        "U64" => Ty::U64,
        "U128" => Ty::U128,
        _ => Ty::Usize,
    }
}

/// Owner key for a builtin method lookup on a fully resolved type.
pub fn owner_key(ty: &Ty) -> Option<OwnerKey> {
    Some(match ty {
        Ty::Bool => OwnerKey::Named("Bool".into()),
        Ty::I8 => OwnerKey::Named("I8".into()),
        Ty::I16 => OwnerKey::Named("I16".into()),
        Ty::I32 => OwnerKey::Named("I32".into()),
        Ty::I64 => OwnerKey::Named("I64".into()),
        Ty::I128 => OwnerKey::Named("I128".into()),
        Ty::Isize => OwnerKey::Named("Isize".into()),
        Ty::U8 => OwnerKey::Named("U8".into()),
        Ty::U16 => OwnerKey::Named("U16".into()),
        Ty::U32 => OwnerKey::Named("U32".into()),
        Ty::U64 => OwnerKey::Named("U64".into()),
        Ty::U128 => OwnerKey::Named("U128".into()),
        Ty::Usize => OwnerKey::Named("Usize".into()),
        Ty::F32 => OwnerKey::Named("F32".into()),
        Ty::F64 => OwnerKey::Named("F64".into()),
        Ty::Char => OwnerKey::Named("Char".into()),
        Ty::String => OwnerKey::Named("String".into()),
        Ty::Str => OwnerKey::Named("str".into()),
        Ty::Slice(_) => OwnerKey::Slice,
        Ty::Array(_, _) => OwnerKey::Array,
        Ty::Struct(def, _) if is_builtin_def(*def) => OwnerKey::Named(def_name(*def)?.to_string()),
        Ty::Enum(def, _) if is_builtin_def(*def) => OwnerKey::Named(def_name(*def)?.to_string()),
        _ => return None,
    })
}
