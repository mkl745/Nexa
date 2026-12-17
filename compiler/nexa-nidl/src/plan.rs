//! Contract validation and ABI planning.
//!
//! The plan is the single lowering decision shared by every generator, so the C
//! header, the Nexa wrapper module, the Python module and the TypeScript
//! declarations cannot drift apart.

use crate::ast::*;
use crate::codes;
use nexa_ffi::{
    AbiDescriptor, AbiFamily, CType, CallbackModel, ErrorTranslation, FieldSpec, ForeignFunction,
    LinkDependency, Ownership, ParamSpec, RuntimeDependency, StructType, ThreadConstraint,
};

/// How a NIDL parameter is lowered onto the C ABI.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Lowering {
    /// Passed directly as a C value.
    Value,
    /// Passed as two parameters: `const T *name_ptr, size_t name_len`.
    PtrLen {
        /// Pointer parameter C type.
        ptr_ty: CType,
        /// Length parameter C type.
        len_ty: CType,
        /// Whether the pointer is mutable.
        mutable: bool,
    },
    /// Callback registration: a C function pointer plus an opaque
    /// `void *<name>_user_data`.
    CallbackPair {
        /// Generated callback typedef name.
        typedef: String,
    },
    /// Optional pointer (`T *` / `const T *`), `NULL` meaning absent.
    OptionalPtr {
        /// Pointee C type.
        pointee: CType,
        /// Whether the pointer is mutable.
        mutable: bool,
    },
}

/// One parameter in the C ABI (a NIDL parameter may expand to several).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CParam {
    /// C parameter name.
    pub name: String,
    /// C type.
    pub ty: CType,
}

/// One parameter as seen by Nexa callers.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NexaParam {
    /// Nexa-visible name.
    pub name: String,
    /// Nexa type spelling.
    pub nexa_ty: String,
    /// Ownership qualifier.
    pub ownership: Ownership,
    /// Whether `null` is allowed.
    pub nullable: bool,
    /// Lowering used for this parameter.
    pub lowering: Lowering,
}

/// Error translation plan for a function.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StatusPlan {
    /// Error enum name.
    pub error: String,
    /// C status type.
    pub status_ty: CType,
    /// Success value.
    pub success: i64,
}

/// A planned foreign function.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FunctionPlan {
    /// Nexa-visible name.
    pub name: String,
    /// Exact C symbol.
    pub symbol: String,
    /// Nexa parameters.
    pub nexa_params: Vec<NexaParam>,
    /// C parameters (after lowering and out-param expansion).
    pub c_params: Vec<CParam>,
    /// C result type (`void` when there is no payload and no status).
    pub c_ret: CType,
    /// Out parameter carrying the payload of a `result<T, E>`.
    pub out_param: Option<CParam>,
    /// Out parameter carrying the status when the payload is a pointer
    /// (resource/opaque returns): the pointer itself is the C return value.
    pub status_out: Option<CParam>,
    /// Status translation when the function returns `result<_, E>`.
    pub status: Option<StatusPlan>,
    /// Nexa return type spelling.
    pub nexa_ret: String,
    /// Ownership of the returned value.
    pub ret_ownership: Ownership,
    /// Threading constraint.
    pub thread: ThreadConstraint,
    /// `async` declaration (reported unsupported for the bare C ABI).
    pub is_async: bool,
    /// `true` when the function takes a callback registration parameter.
    pub has_callbacks: bool,
    /// Documentation.
    pub doc: String,
    /// Interface this function belongs to.
    pub interface: String,
}

/// A planned record.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RecordPlan {
    /// Nexa name.
    pub name: String,
    /// C struct tag.
    pub c_name: String,
    /// Fields with C types and Nexa spellings.
    pub fields: Vec<(String, CType, String)>,
    /// Layout.
    pub layout: nexa_ffi::StructLayout,
    /// Documentation.
    pub doc: String,
}

/// A planned enum.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EnumPlan {
    /// Nexa name.
    pub name: String,
    /// Variants (name, value).
    pub variants: Vec<(String, i64)>,
    /// Documentation.
    pub doc: String,
}

/// A planned resource handle.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ResourcePlan {
    /// Nexa name.
    pub name: String,
    /// Opaque C struct tag.
    pub c_name: String,
    /// Documentation.
    pub doc: String,
}

/// A planned callback bridge.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CallbackPlan {
    /// Nexa name.
    pub name: String,
    /// C typedef name for the function pointer.
    pub c_fn_type: String,
    /// C trampoline symbol emitted in the generated shim.
    pub trampoline: String,
    /// Nexa-exported dispatcher symbol the trampoline calls.
    pub dispatcher: String,
    /// Callback C parameters (excluding `user_data`).
    pub c_params: Vec<CParam>,
    /// C result type.
    pub c_ret: CType,
    /// Whether the callback outlives registration.
    pub outlives_call: bool,
    /// Documentation.
    pub doc: String,
}

/// Complete ABI plan for a contract.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AbiPlan {
    /// Package name.
    pub package: String,
    /// Package version.
    pub version: String,
    /// C symbol prefix.
    pub prefix: String,
    /// Records.
    pub records: Vec<RecordPlan>,
    /// Enums.
    pub enums: Vec<EnumPlan>,
    /// Resources.
    pub resources: Vec<ResourcePlan>,
    /// Callbacks.
    pub callbacks: Vec<CallbackPlan>,
    /// Functions.
    pub functions: Vec<FunctionPlan>,
    /// Link dependencies.
    pub links: Vec<LinkDependency>,
    /// Runtime dependencies (populated per generator, e.g. Python).
    pub runtime: Vec<RuntimeDependency>,
    /// ABI family used for layout.
    pub abi: AbiFamily,
    /// Constructs that could not be represented on the C ABI.
    pub unsupported: Vec<Diagnostic>,
}

/// Validates a contract against NIDL 0.1 rules.
pub fn validate(contract: &Contract) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    let path = "<contract>";
    let mut names: Vec<&str> = Vec::new();
    for r in &contract.records {
        if names.contains(&r.name.as_str()) {
            out.push(Diagnostic::new(
                codes::I0002,
                Severity::Error,
                format!("duplicate declaration `{}`", r.name),
                path,
                r.line,
                1,
            ));
        }
        names.push(&r.name);
        if r.fields.is_empty() {
            out.push(Diagnostic::new(
                codes::I0003,
                Severity::Error,
                format!(
                    "record `{}` has no fields (empty C structs are not portable)",
                    r.name
                ),
                path,
                r.line,
                1,
            ));
        }
        let mut field_names = Vec::new();
        for f in &r.fields {
            if field_names.contains(&f.name.as_str()) {
                out.push(Diagnostic::new(
                    codes::I0002,
                    Severity::Error,
                    format!("record `{}` has duplicate field `{}`", r.name, f.name),
                    path,
                    f.line,
                    1,
                ));
            }
            field_names.push(&f.name);
            if f.ty.ownership.is_some() {
                out.push(Diagnostic::new(
                    codes::I0003,
                    Severity::Error,
                    format!(
                        "record field `{}.{}` cannot carry an ownership qualifier; records are passed by value",
                        r.name, f.name
                    ),
                    path,
                    f.line,
                    1,
                ));
            }
            validate_type(&f.ty, contract, path, f.line, &mut out);
            if matches!(
                f.ty.kind,
                TypeKind::String | TypeKind::Bytes | TypeKind::List(_) | TypeKind::Option(_)
            ) {
                out.push(Diagnostic::new(
                    codes::I0003,
                    Severity::Error,
                    format!(
                        "record field `{}.{}` uses `{}`, which needs a length/nullable companion; use a separate parameter or a pointer+length record",
                        r.name,
                        f.name,
                        f.ty.spelling()
                    ),
                    path,
                    f.line,
                    1,
                ));
            }
            if let TypeKind::Named(n) = &f.ty.kind
                && contract.enum_named(n).is_some()
            {
                out.push(Diagnostic::new(
                        codes::I0003,
                        Severity::Error,
                        format!(
                            "record field `{}.{}` uses enum `{n}`; enums are status codes, not field types (use `i32` plus a documented mapping)",
                            r.name, f.name
                        ),
                        path,
                        f.line,
                        1,
                    ));
            }
        }
    }
    for e in &contract.enums {
        if names.contains(&e.name.as_str()) {
            out.push(Diagnostic::new(
                codes::I0002,
                Severity::Error,
                format!("duplicate declaration `{}`", e.name),
                path,
                e.line,
                1,
            ));
        }
        names.push(&e.name);
        if e.variants.is_empty() {
            out.push(Diagnostic::new(
                codes::I0003,
                Severity::Error,
                format!("enum `{}` has no variants", e.name),
                path,
                e.line,
                1,
            ));
        }
        let mut seen = Vec::new();
        for v in &e.variants {
            if seen.contains(&v.value) {
                out.push(Diagnostic::new(
                    codes::I0003,
                    Severity::Error,
                    format!(
                        "enum `{}` reuses status value {} (values must be unique)",
                        e.name, v.value
                    ),
                    path,
                    e.line,
                    1,
                ));
            }
            seen.push(v.value);
            if v.value < i32::MIN as i64 || v.value > i32::MAX as i64 {
                out.push(Diagnostic::new(
                    codes::I0003,
                    Severity::Error,
                    format!(
                        "enum `{}` value {} does not fit the C status type int32_t",
                        e.name, v.value
                    ),
                    path,
                    e.line,
                    1,
                ));
            }
        }
    }
    for r in &contract.resources {
        if names.contains(&r.name.as_str()) {
            out.push(Diagnostic::new(
                codes::I0002,
                Severity::Error,
                format!("duplicate declaration `{}`", r.name),
                path,
                r.line,
                1,
            ));
        }
        names.push(&r.name);
    }
    for c in &contract.callbacks {
        if names.contains(&c.name.as_str()) {
            out.push(Diagnostic::new(
                codes::I0002,
                Severity::Error,
                format!("duplicate declaration `{}`", c.name),
                path,
                c.line,
                1,
            ));
        }
        names.push(&c.name);
        if c.outlives_call && c.unregister.is_none() {
            out.push(Diagnostic::new(
                codes::I0003,
                Severity::Error,
                format!(
                    "callback `{}` outlives registration but no `unregister` function is declared",
                    c.name
                ),
                path,
                c.line,
                1,
            ));
        }
        for p in &c.params {
            validate_type(&p.ty, contract, path, c.line, &mut out);
        }
        validate_type(&c.ret, contract, path, c.line, &mut out);
    }
    let mut fn_names = Vec::new();
    for (iface, f) in contract.all_functions() {
        if fn_names.contains(&f.name.as_str()) {
            out.push(Diagnostic::new(
                codes::I0002,
                Severity::Error,
                format!("duplicate function `{}` across interfaces", f.name),
                path,
                f.line,
                1,
            ));
        }
        fn_names.push(&f.name);
        if !crate::parse::is_semver(&iface.version) {
            out.push(Diagnostic::new(
                codes::I0002,
                Severity::Error,
                format!(
                    "interface `{}` has invalid version `{}`",
                    iface.name, iface.version
                ),
                path,
                iface.line,
                1,
            ));
        }
        let mut param_names = Vec::new();
        for p in &f.params {
            if param_names.contains(&p.name.as_str()) {
                out.push(Diagnostic::new(
                    codes::I0002,
                    Severity::Error,
                    format!("function `{}` has duplicate parameter `{}`", f.name, p.name),
                    path,
                    f.line,
                    1,
                ));
            }
            param_names.push(&p.name);
            validate_type(&p.ty, contract, path, f.line, &mut out);
            let is_callback = matches!(&p.ty.kind, TypeKind::Named(n) if contract.callbacks.iter().any(|c| &c.name == n));
            if !p.ty.is_scalar() && p.ty.ownership.is_none() && !is_callback {
                out.push(Diagnostic::new(
                    codes::I0003,
                    Severity::Error,
                    format!(
                        "parameter `{}: {}` requires an explicit ownership qualifier (`borrow`, `take`, `copy`, or `out`)",
                        p.name,
                        p.ty.spelling()
                    ),
                    path,
                    f.line,
                    1,
                ));
            }
            if is_callback && p.ty.ownership.is_some() {
                out.push(Diagnostic::new(
                    codes::I0003,
                    Severity::Error,
                    format!(
                        "callback parameter `{}` is passed as a function pointer plus user_data; ownership qualifiers do not apply",
                        p.name
                    ),
                    path,
                    f.line,
                    1,
                ));
            }
            if matches!(p.ty.kind, TypeKind::Result(_, _)) {
                out.push(Diagnostic::new(
                    codes::I0003,
                    Severity::Error,
                    format!(
                        "parameter `{}` cannot be a `result`; return it instead",
                        p.name
                    ),
                    path,
                    f.line,
                    1,
                ));
            }
            if let TypeKind::Named(n) = &p.ty.kind
                && contract.enum_named(n).is_some()
            {
                out.push(Diagnostic::new(
                    codes::I0003,
                    Severity::Error,
                    format!(
                        "parameter `{}` uses enum `{n}`; pass `i32` and map the values explicitly",
                        p.name
                    ),
                    path,
                    f.line,
                    1,
                ));
            }
        }
        validate_type(&f.ret, contract, path, f.line, &mut out);
        if !f.ret.is_scalar()
            && f.ret.ownership.is_none()
            && !matches!(f.ret.kind, TypeKind::Result(_, _))
        {
            out.push(Diagnostic::new(
                codes::I0003,
                Severity::Error,
                format!(
                    "return of `{}` requires an explicit ownership qualifier (`borrow`, `take`, or `copy`)",
                    f.name
                ),
                path,
                f.line,
                1,
            ));
        }
        if let TypeKind::Result(payload, err) = &f.ret.kind {
            match contract.enum_named(err) {
                None => out.push(Diagnostic::new(
                    codes::I0002,
                    Severity::Error,
                    format!("result error type `{err}` is not an enum in this contract"),
                    path,
                    f.line,
                    1,
                )),
                Some(e) if !e.variants.iter().any(|v| v.value == 0) => out.push(
                    Diagnostic::new(
                        codes::I0003,
                        Severity::Error,
                        format!(
                            "error enum `{err}` must declare a success variant with value 0 for `result` lowering"
                        ),
                        path,
                        f.line,
                        1,
                    ),
                ),
                Some(_) => {}
            }
            if !payload.is_scalar() && payload.ownership.is_none() {
                out.push(Diagnostic::new(
                    codes::I0003,
                    Severity::Error,
                    format!(
                        "result payload of `{}` requires an ownership qualifier",
                        f.name
                    ),
                    path,
                    f.line,
                    1,
                ));
            }
            if matches!(
                payload.kind,
                TypeKind::String | TypeKind::Bytes | TypeKind::List(_)
            ) {
                out.push(Diagnostic::new(
                    codes::I0004,
                    Severity::Error,
                    format!(
                        "`result` payload of `{}` uses `{}`; variable-length results need a caller-allocated buffer (out of the NIDL 0.1 C subset)",
                        f.name,
                        payload.spelling()
                    ),
                    path,
                    f.line,
                    1,
                ));
            }
        }
        if f.is_async {
            out.push(Diagnostic::new(
                codes::I0004,
                Severity::Unsupported,
                format!(
                    "`{}` is `async`: not representable on the bare C ABI; generators emit a callback/future bridge and the C header omits it",
                    f.name
                ),
                path,
                f.line,
                1,
            ));
        }
        if f.thread == ThreadConstraint::MainThread && f.is_async {
            out.push(Diagnostic::new(
                codes::I0003,
                Severity::Error,
                format!("`{}` cannot be both `async` and `main-thread`-only", f.name),
                path,
                f.line,
                1,
            ));
        }
    }
    out
}

fn validate_type(
    ty: &TypeRef,
    contract: &Contract,
    path: &str,
    line: u32,
    out: &mut Vec<Diagnostic>,
) {
    match &ty.kind {
        TypeKind::Named(n) => {
            let known = contract.record_named(n).is_some()
                || contract.enum_named(n).is_some()
                || contract.resource_named(n).is_some()
                || contract.callbacks.iter().any(|c| &c.name == n);
            if !known {
                out.push(Diagnostic::new(
                    codes::I0002,
                    Severity::Error,
                    format!(
                        "unknown type `{n}` (not a record, enum, or resource in this contract)"
                    ),
                    path,
                    line,
                    1,
                ));
            }
        }
        TypeKind::List(inner) | TypeKind::Option(inner) => {
            validate_type(inner, contract, path, line, out);
            if matches!(inner.kind, TypeKind::List(_)) {
                out.push(Diagnostic::new(
                    codes::I0004,
                    Severity::Error,
                    "nested lists are not supported on the C ABI (use a flat buffer plus a descriptor)",
                    path,
                    line,
                    1,
                ));
            }
            if inner.ownership.is_some() && !matches!(ty.kind, TypeKind::List(_)) {
                out.push(Diagnostic::new(
                    codes::I0003,
                    Severity::Error,
                    "ownership qualifiers belong on the outermost boundary type",
                    path,
                    line,
                    1,
                ));
            }
        }
        TypeKind::Result(payload, err) => {
            validate_type(payload, contract, path, line, out);
            if contract.enum_named(err).is_none() {
                out.push(Diagnostic::new(
                    codes::I0002,
                    Severity::Error,
                    format!("unknown error enum `{err}`"),
                    path,
                    line,
                    1,
                ));
            }
        }
        TypeKind::Opaque(_) | TypeKind::Unit => {}
        _ => {}
    }
}

/// Builds the ABI plan for a validated contract.
pub fn build(contract: &Contract) -> AbiPlan {
    let prefix = contract.package.prefix();
    let abi = AbiFamily::SysVAmd64;
    let mut unsupported = Vec::new();

    let mut records = Vec::new();
    for r in &contract.records {
        let fields: Vec<(String, CType, String)> = r
            .fields
            .iter()
            .map(|f| {
                let c = lower_type(&f.ty, contract, &prefix, &mut Vec::new(), FieldCtx::Record)
                    .unwrap_or(CType::U8);
                (f.name.clone(), c, nexa_type(&f.ty))
            })
            .collect();
        let struct_ty = StructType {
            nexa_name: r.name.clone(),
            c_name: r.c_name.clone(),
            fields: fields
                .iter()
                .map(|(name, ty, _)| FieldSpec {
                    name: name.clone(),
                    ty: ty.clone(),
                })
                .collect(),
        };
        match struct_ty.layout() {
            Ok(layout) => records.push(RecordPlan {
                name: r.name.clone(),
                c_name: r.c_name.clone(),
                fields,
                layout,
                doc: r.doc.clone(),
            }),
            Err(e) => {
                unsupported.push(Diagnostic::new(
                    codes::I0003,
                    Severity::Error,
                    format!("record `{}`: {}", r.name, e.message),
                    "<contract>",
                    r.line,
                    1,
                ));
                records.push(RecordPlan {
                    name: r.name.clone(),
                    c_name: r.c_name.clone(),
                    fields,
                    layout: nexa_ffi::StructLayout {
                        layout: nexa_ffi::Layout { size: 0, align: 1 },
                        fields: Vec::new(),
                    },
                    doc: r.doc.clone(),
                });
            }
        }
    }

    let enums: Vec<EnumPlan> = contract
        .enums
        .iter()
        .map(|e| EnumPlan {
            name: e.name.clone(),
            variants: e
                .variants
                .iter()
                .map(|v| (v.name.clone(), v.value))
                .collect(),
            doc: e.doc.clone(),
        })
        .collect();

    let resources: Vec<ResourcePlan> = contract
        .resources
        .iter()
        .map(|r| ResourcePlan {
            name: r.name.clone(),
            c_name: format!("{prefix}_{}", r.name),
            doc: r.doc.clone(),
        })
        .collect();

    let callbacks: Vec<CallbackPlan> = contract
        .callbacks
        .iter()
        .map(|c| {
            let mut c_params = Vec::new();
            for p in &c.params {
                lower_param(
                    &p.name,
                    &p.ty,
                    contract,
                    &prefix,
                    &mut c_params,
                    &mut unsupported,
                    c.line,
                );
            }
            let c_ret = lower_type(
                &c.ret,
                contract,
                &prefix,
                &mut unsupported,
                FieldCtx::Return,
            )
            .unwrap_or(CType::Void);
            CallbackPlan {
                name: c.name.clone(),
                c_fn_type: format!("{prefix}_{}_fn", snake(&c.name)),
                trampoline: format!("{prefix}_{}_trampoline", snake(&c.name)),
                dispatcher: format!("{prefix}_cb_{}", snake(&c.name)),
                c_params,
                c_ret,
                outlives_call: c.outlives_call,
                doc: c.doc.clone(),
            }
        })
        .collect();

    let mut functions = Vec::new();
    for (iface, f) in contract.all_functions() {
        let mut nexa_params = Vec::new();
        let mut c_params = Vec::new();
        let mut has_callbacks = false;
        for p in &f.params {
            let ownership = p.ty.ownership.unwrap_or(Ownership::Copy);
            let lowering = match &p.ty.kind {
                TypeKind::String => Lowering::PtrLen {
                    ptr_ty: CType::U8,
                    len_ty: CType::Usize,
                    mutable: false,
                },
                TypeKind::Bytes => Lowering::PtrLen {
                    ptr_ty: CType::U8,
                    len_ty: CType::Usize,
                    mutable: p.ty.ownership == Some(Ownership::Out),
                },
                TypeKind::List(inner) => {
                    let elem =
                        lower_type(inner, contract, &prefix, &mut unsupported, FieldCtx::Param)
                            .unwrap_or(CType::U8);
                    Lowering::PtrLen {
                        ptr_ty: elem,
                        len_ty: CType::Usize,
                        mutable: p.ty.ownership == Some(Ownership::Out),
                    }
                }
                TypeKind::Option(inner) => {
                    let pointee =
                        lower_type(inner, contract, &prefix, &mut unsupported, FieldCtx::Param)
                            .unwrap_or(CType::U8);
                    Lowering::OptionalPtr {
                        pointee,
                        mutable: p.ty.ownership == Some(Ownership::Out)
                            || p.ty.ownership == Some(Ownership::Take),
                    }
                }
                TypeKind::Named(n) if contract.callbacks.iter().any(|c| &c.name == n) => {
                    Lowering::CallbackPair {
                        typedef: format!("{prefix}_{}_fn", snake(n)),
                    }
                }
                _ => Lowering::Value,
            };
            match &lowering {
                Lowering::PtrLen {
                    ptr_ty,
                    len_ty,
                    mutable,
                } => {
                    c_params.push(CParam {
                        name: format!("{}_ptr", p.name),
                        ty: CType::Pointer {
                            mutable: *mutable,
                            inner: Box::new(ptr_ty.clone()),
                        },
                    });
                    c_params.push(CParam {
                        name: format!("{}_len", p.name),
                        ty: len_ty.clone(),
                    });
                }
                Lowering::OptionalPtr { pointee, mutable } => {
                    c_params.push(CParam {
                        name: p.name.clone(),
                        ty: CType::Pointer {
                            mutable: *mutable,
                            inner: Box::new(pointee.clone()),
                        },
                    });
                }
                Lowering::CallbackPair { typedef } => {
                    has_callbacks = true;
                    c_params.push(CParam {
                        name: p.name.clone(),
                        ty: CType::Callback(typedef.clone()),
                    });
                    c_params.push(CParam {
                        name: format!("{}_user_data", p.name),
                        ty: CType::Pointer {
                            mutable: true,
                            inner: Box::new(CType::Void),
                        },
                    });
                }
                Lowering::Value => {
                    lower_param(
                        &p.name,
                        &p.ty,
                        contract,
                        &prefix,
                        &mut c_params,
                        &mut unsupported,
                        f.line,
                    );
                }
            }
            nexa_params.push(NexaParam {
                name: p.name.clone(),
                nexa_ty: nexa_type(&p.ty),
                ownership,
                nullable: p.nullable,
                lowering,
            });
        }

        let mut status = None;
        let mut out_param = None;
        let mut status_out: Option<CParam> = None;
        let mut nexa_ret = nexa_type(&f.ret);
        let mut ret_ownership = f.ret.ownership.unwrap_or(Ownership::Copy);
        #[allow(unused_assignments)]
        let mut c_ret = CType::Void;
        match &f.ret.kind {
            TypeKind::Unit => {
                c_ret = CType::Void;
                ret_ownership = Ownership::Copy;
            }
            TypeKind::Result(payload, err) => {
                let success = contract
                    .enum_named(err)
                    .and_then(|e| e.variants.iter().find(|v| v.value == 0))
                    .map(|v| v.value)
                    .unwrap_or(0);
                status = Some(StatusPlan {
                    error: err.clone(),
                    status_ty: CType::I32,
                    success,
                });
                c_ret = CType::I32;
                ret_ownership = payload.ownership.unwrap_or(Ownership::Copy);
                nexa_ret = format!("Result<{}, {}>", nexa_type(payload), err);
                if !matches!(payload.kind, TypeKind::Unit) {
                    let payload_ty = lower_type(
                        payload,
                        contract,
                        &prefix,
                        &mut unsupported,
                        FieldCtx::Return,
                    )
                    .unwrap_or(CType::U8);
                    if let CType::Pointer { .. } = payload_ty {
                        // Pointer payloads are returned directly and the status
                        // travels through an out parameter, so no
                        // pointer-to-pointer out-initialisation is needed on
                        // the Nexa side (Nexa 0.1 has no null literal).
                        c_ret = payload_ty;
                        status_out = Some(CParam {
                            name: "status".into(),
                            ty: CType::Pointer {
                                mutable: true,
                                inner: Box::new(CType::I32),
                            },
                        });
                    } else {
                        c_ret = CType::I32;
                        out_param = Some(CParam {
                            name: "out".into(),
                            ty: CType::Pointer {
                                mutable: true,
                                inner: Box::new(payload_ty),
                            },
                        });
                    }
                }
            }
            _ => {
                c_ret = lower_type(
                    &f.ret,
                    contract,
                    &prefix,
                    &mut unsupported,
                    FieldCtx::Return,
                )
                .unwrap_or(CType::Void);
            }
        }
        let symbol = f
            .symbol
            .clone()
            .unwrap_or_else(|| format!("{prefix}_{}", snake(&f.name)));
        functions.push(FunctionPlan {
            name: f.name.clone(),
            symbol,
            nexa_params,
            c_params,
            c_ret,
            out_param,
            status_out,
            status,
            nexa_ret,
            ret_ownership,
            thread: f.thread,
            is_async: f.is_async,
            has_callbacks,
            doc: f.doc.clone(),
            interface: iface.name.clone(),
        });
    }

    AbiPlan {
        package: format!("{}:{}", contract.package.namespace, contract.package.name),
        version: contract.package.version.clone(),
        prefix,
        records,
        enums,
        resources,
        callbacks,
        functions,
        links: contract.links.clone(),
        runtime: Vec::new(),
        abi,
        unsupported,
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum FieldCtx {
    Record,
    Param,
    Return,
}

fn lower_param(
    name: &str,
    ty: &TypeRef,
    contract: &Contract,
    prefix: &str,
    out: &mut Vec<CParam>,
    unsupported: &mut Vec<Diagnostic>,
    line: u32,
) {
    match lower_type(ty, contract, prefix, unsupported, FieldCtx::Param) {
        Some(mut c) => {
            // `out` scalars are written through a pointer; records and
            // resources already lower to pointers via `lower_type`.
            if ty.ownership == Some(Ownership::Out)
                && c.is_by_value()
                && !matches!(c, CType::Pointer { .. })
            {
                c = CType::Pointer {
                    mutable: true,
                    inner: Box::new(c),
                };
            }
            out.push(CParam {
                name: name.to_string(),
                ty: c,
            })
        }
        None => unsupported.push(Diagnostic::new(
            codes::I0004,
            Severity::Error,
            format!(
                "parameter `{name}` of type `{}` cannot be lowered to C",
                ty.spelling()
            ),
            "<contract>",
            line,
            1,
        )),
    }
}

/// Lowers one NIDL type to its C spelling.
///
/// `unsupported`/`ctx` are threaded through every call site (and every
/// recursive call) so the lowering has one signature; today only the outermost
/// caller uses them. Keeping them here is deliberate: target-specific
/// diagnostics need them, and forking the signature would duplicate the match.
#[allow(clippy::only_used_in_recursion)]
fn lower_type(
    ty: &TypeRef,
    contract: &Contract,
    prefix: &str,
    unsupported: &mut Vec<Diagnostic>,
    ctx: FieldCtx,
) -> Option<CType> {
    let via_ownership = match (&ty.kind, ty.ownership) {
        (TypeKind::Named(n), Some(Ownership::Borrow | Ownership::Out)) => {
            return Some(match contract.resource_named(n) {
                Some(r) => CType::Pointer {
                    mutable: ty.ownership == Some(Ownership::Out),
                    inner: Box::new(CType::Opaque(format!("{prefix}_{}", r.name))),
                },
                None => match contract.record_named(n) {
                    Some(r) => CType::Pointer {
                        mutable: ty.ownership == Some(Ownership::Out),
                        inner: Box::new(CType::Struct(Box::new(StructType {
                            nexa_name: r.name.clone(),
                            c_name: r.c_name.clone(),
                            fields: Vec::new(),
                        }))),
                    },
                    None => CType::Pointer {
                        mutable: false,
                        inner: Box::new(CType::U8),
                    },
                },
            });
        }
        _ => None,
    };
    if let Some(c) = via_ownership {
        return Some(c);
    }
    match &ty.kind {
        TypeKind::Unit => Some(CType::Void),
        TypeKind::Bool => Some(CType::Bool),
        TypeKind::I8 => Some(CType::I8),
        TypeKind::I16 => Some(CType::I16),
        TypeKind::I32 => Some(CType::I32),
        TypeKind::I64 => Some(CType::I64),
        TypeKind::Isize => Some(CType::Isize),
        TypeKind::U8 => Some(CType::U8),
        TypeKind::U16 => Some(CType::U16),
        TypeKind::U32 => Some(CType::U32),
        TypeKind::U64 => Some(CType::U64),
        TypeKind::Usize => Some(CType::Usize),
        TypeKind::F32 => Some(CType::F32),
        TypeKind::F64 => Some(CType::F64),
        TypeKind::String | TypeKind::Bytes => Some(CType::Pointer {
            mutable: false,
            inner: Box::new(CType::U8),
        }),
        TypeKind::List(inner) => lower_type(inner, contract, prefix, unsupported, ctx),
        TypeKind::Option(inner) => {
            let pointee = lower_type(inner, contract, prefix, unsupported, ctx)?;
            Some(CType::Pointer {
                mutable: ty.ownership == Some(Ownership::Out),
                inner: Box::new(pointee),
            })
        }
        TypeKind::Result(_, _) => None,
        TypeKind::Named(n) => {
            if let Some(r) = contract.record_named(n) {
                Some(CType::Struct(Box::new(StructType {
                    nexa_name: r.name.clone(),
                    c_name: r.c_name.clone(),
                    fields: Vec::new(),
                })))
            } else if let Some(r) = contract.resource_named(n) {
                Some(CType::Pointer {
                    mutable: true,
                    inner: Box::new(CType::Opaque(format!("{prefix}_{}", r.name))),
                })
            } else if contract.callbacks.iter().any(|c| &c.name == n) {
                Some(CType::Callback(format!("{prefix}_{}_fn", snake(n))))
            } else {
                None
            }
        }
        TypeKind::Opaque(n) => Some(CType::Pointer {
            mutable: true,
            inner: Box::new(CType::Opaque(n.clone())),
        }),
    }
}

/// Nexa spelling of a lowered C type, using the contract's own type names.
///
/// The C ABI names resources `struct <prefix>_<Name>`; Nexa names them `<Name>`,
/// so this is the only place where the two naming schemes meet.
pub fn nexa_ctype(plan: &AbiPlan, ty: &CType) -> String {
    match ty {
        CType::Void => "()".into(),
        CType::Bool => "Bool".into(),
        CType::I8 => "I8".into(),
        CType::I16 => "I16".into(),
        CType::I32 => "I32".into(),
        CType::I64 => "I64".into(),
        CType::Isize => "Isize".into(),
        CType::U8 => "U8".into(),
        CType::U16 => "U16".into(),
        CType::U32 => "U32".into(),
        CType::U64 => "U64".into(),
        CType::Usize => "Usize".into(),
        CType::F32 => "F32".into(),
        CType::F64 => "F64".into(),
        CType::Pointer { mutable, inner } => {
            let kw = if *mutable { "*mut" } else { "*const" };
            format!("{kw} {}", nexa_ctype(plan, inner))
        }
        CType::Array(inner, len) => format!("[{}; {len}]", nexa_ctype(plan, inner)),
        CType::Struct(s) => s.nexa_name.clone(),
        CType::Opaque(name) => name
            .strip_prefix(&format!("{}_", plan.prefix))
            .unwrap_or(name)
            .to_string(),
        CType::Callback(_) => "*const ()".into(),
    }
}

/// Nexa type spelling for a NIDL type.
pub fn nexa_type(ty: &TypeRef) -> String {
    let base = match &ty.kind {
        TypeKind::Unit => "()".to_string(),
        TypeKind::Bool => "Bool".into(),
        TypeKind::I8 => "I8".into(),
        TypeKind::I16 => "I16".into(),
        TypeKind::I32 => "I32".into(),
        TypeKind::I64 => "I64".into(),
        TypeKind::Isize => "Isize".into(),
        TypeKind::U8 => "U8".into(),
        TypeKind::U16 => "U16".into(),
        TypeKind::U32 => "U32".into(),
        TypeKind::U64 => "U64".into(),
        TypeKind::Usize => "Usize".into(),
        TypeKind::F32 => "F32".into(),
        TypeKind::F64 => "F64".into(),
        TypeKind::String => "String".into(),
        TypeKind::Bytes => "Vec<U8>".into(),
        TypeKind::List(inner) => format!("Vec<{}>", nexa_type(inner)),
        TypeKind::Option(inner) => format!("Option<{}>", nexa_type(inner)),
        TypeKind::Result(payload, err) => format!("Result<{}, {}>", nexa_type(payload), err),
        TypeKind::Named(n) => n.clone(),
        TypeKind::Opaque(n) => format!("*mut {n}"),
    };
    match ty.ownership {
        Some(Ownership::Borrow) => format!("borrow {base}"),
        Some(Ownership::Take) => format!("take {base}"),
        Some(Ownership::Out) => format!("mut {base}"),
        Some(Ownership::Copy) | None => base,
    }
}

/// Nexa parameter spelling used in generated wrapper modules.
///
/// Borrowed text becomes `borrow str`, borrowed byte buffers become
/// `borrow [U8]`, and borrowed records become `borrow T` so callers cannot
/// accidentally rely on ownership transfer.
pub fn nexa_param_type(p: &NexaParam) -> String {
    match &p.lowering {
        Lowering::CallbackPair { .. } => "*const ()".to_string(),
        Lowering::PtrLen { ptr_ty, .. } => {
            if p.nexa_ty == "String" {
                "borrow str".to_string()
            } else if *ptr_ty == CType::U8 {
                if p.ownership == Ownership::Out {
                    "mut [U8]".to_string()
                } else {
                    "borrow [U8]".to_string()
                }
            } else {
                format!("borrow [{}]", ptr_ty.nexa_spelling())
            }
        }
        Lowering::OptionalPtr { pointee, .. } => {
            format!("Option<borrow {}>", pointee.nexa_spelling())
        }
        Lowering::Value => {
            if p.ownership == Ownership::Borrow {
                format!("borrow {}", p.nexa_ty)
            } else if p.ownership == Ownership::Out {
                format!("mut {}", p.nexa_ty)
            } else {
                p.nexa_ty.clone()
            }
        }
    }
}

fn snake(name: &str) -> String {
    let mut out = String::new();
    for (i, c) in name.chars().enumerate() {
        if c.is_ascii_uppercase() {
            if i > 0 {
                out.push('_');
            }
            out.push(c.to_ascii_lowercase());
        } else if c.is_ascii_alphanumeric() || c == '_' {
            out.push(c);
        } else {
            out.push('_');
        }
    }
    out
}

/// Builds the interop-core descriptor for a plan.
pub fn descriptor(plan: &AbiPlan) -> AbiDescriptor {
    let mut structs = Vec::new();
    for r in &plan.records {
        structs.push(StructType {
            nexa_name: r.name.clone(),
            c_name: r.c_name.clone(),
            fields: r
                .fields
                .iter()
                .map(|(n, t, _)| FieldSpec {
                    name: n.clone(),
                    ty: t.clone(),
                })
                .collect(),
        });
    }
    let mut functions = Vec::new();
    for f in &plan.functions {
        if f.is_async {
            continue;
        }
        let params = f
            .c_params
            .iter()
            .map(|p| ParamSpec {
                name: p.name.clone(),
                ty: p.ty.clone(),
                ownership: if matches!(p.ty, CType::Pointer { mutable: true, .. }) {
                    Ownership::Out
                } else if matches!(p.ty, CType::Pointer { .. }) {
                    Ownership::Borrow
                } else {
                    Ownership::Copy
                },
                nullable: matches!(p.ty, CType::Pointer { .. }),
            })
            .collect();
        functions.push(ForeignFunction {
            name: f.name.clone(),
            symbol: f.symbol.clone(),
            params,
            ret: f.c_ret.clone(),
            ret_ownership: f.ret_ownership,
            error: f.status.as_ref().map(|s| ErrorTranslation::StatusCode {
                status: s.status_ty.clone(),
                success: s.success,
                error: s.error.clone(),
            }),
            thread: f.thread,
            is_async: f.is_async,
            callbacks: plan
                .callbacks
                .iter()
                .map(|c| CallbackModel {
                    name: c.name.clone(),
                    params: c
                        .c_params
                        .iter()
                        .map(|p| ParamSpec {
                            name: p.name.clone(),
                            ty: p.ty.clone(),
                            ownership: Ownership::Copy,
                            nullable: false,
                        })
                        .collect(),
                    ret: c.c_ret.clone(),
                    user_data: true,
                    invoked_on: ThreadConstraint::AnyThread,
                    outlives_call: c.outlives_call,
                    unregister: None,
                })
                .collect(),
            destructor: None,
            mapping: None,
        });
    }
    AbiDescriptor {
        package: plan.package.clone(),
        version: plan.version.clone(),
        abi: plan.abi,
        functions,
        structs,
        errors: plan
            .enums
            .iter()
            .map(|e| {
                (
                    e.name.clone(),
                    e.variants.iter().map(|(n, _)| n.clone()).collect(),
                )
            })
            .collect(),
        links: plan.links.clone(),
        runtime: plan.runtime.clone(),
    }
}
