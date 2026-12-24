//! Nexa wrapper module generator.
//!
//! The generated module is ordinary Nexa source: `#[repr(C)]` records, an
//! `extern "C"` block with the exact C prototypes, a status-code → error-enum
//! mapping, and safe wrappers that return `Result`.
//!
//! Borrowed buffers are exposed as raw pointer + length parameters. Nexa 0.1
//! has no general "borrow a `str`/slice as pointer" intrinsic yet, so the
//! generator does not pretend otherwise: the wrapper takes the buffer pointer,
//! and `docs/interop/NIDL.md` records this as the one ergonomic gap.

use super::{GeneratedFile, Options, Target, banner, skipped};
use crate::ast::{Contract, Diagnostic};
use crate::plan::{AbiPlan, FunctionPlan, Lowering, descriptor};

/// Emits `<prefix>.nx`.
pub fn generate(
    plan: &AbiPlan,
    _contract: &Contract,
    options: &Options,
    diagnostics: &mut Vec<Diagnostic>,
) -> Vec<GeneratedFile> {
    let mut out = String::new();
    out.push_str(&banner("//", plan, Target::Nexa));
    if let Some(note) = &options.note {
        out.push_str(&format!("// {note}\n"));
    }
    out.push_str(&format!(
        "// Safe wrappers over the `{}` C boundary.\n// Link requirement: {}.\n\n",
        plan.package,
        if plan.links.is_empty() {
            "none declared".to_string()
        } else {
            plan.links
                .iter()
                .map(|l| format!("{} ({})", l.name, l.kind.as_str()))
                .collect::<Vec<_>>()
                .join(", ")
        }
    ));

    // Enums.
    for e in &plan.enums {
        if !e.doc.is_empty() {
            out.push_str(&format!("/// {}\n", e.doc));
        }
        out.push_str(&format!("pub enum {} {{\n", e.name));
        for (name, _) in &e.variants {
            out.push_str(&format!("    {name},\n"));
        }
        out.push_str("}\n\n");
        out.push_str(&format!(
            "fn decode_{}(code: I32) -> {} {{\n",
            snake(&e.name),
            e.name
        ));
        for (i, (name, value)) in e.variants.iter().enumerate() {
            if i + 1 < e.variants.len() {
                out.push_str(&format!(
                    "    if code == {value} {{ return {}::{name} }}\n",
                    e.name
                ));
            } else {
                out.push_str(&format!("    {}::{name}\n", e.name));
            }
        }
        out.push_str("}\n\n");
    }

    // Records.
    let copyable_records = copyable_records(plan);
    for r in &plan.records {
        if !r.doc.is_empty() {
            out.push_str(&format!("/// {}\n", r.doc));
        }
        // NIDL records have value semantics. Mark only structurally trivial
        // records as Copy so `copy Record` wrappers can pass borrowed inputs
        // without moving them; pointer/opaque/resource-containing shapes stay
        // non-Copy even if a malformed contract reaches code generation.
        if copyable_records.iter().any(|name| name == &r.name) {
            out.push_str("#[derive(Copy)]\n");
        }
        out.push_str("#[repr(C)]\n");
        out.push_str(&format!("pub struct {} {{\n", r.name));
        for (name, ty, nexa_ty) in &r.fields {
            let _ = ty;
            out.push_str(&format!("    pub {name}: {nexa_ty},\n"));
        }
        out.push_str("}\n\n");
    }

    // Opaque resource handles: zero-sized, only ever used behind pointers.
    for r in &plan.resources {
        if !r.doc.is_empty() {
            out.push_str(&format!("/// {}\n", r.doc));
        }
        out.push_str(&format!(
            "/// Opaque C handle `{}`; never constructed by Nexa.\n#[repr(C)]\npub struct {} {{\n    pub reserved: [U8; 0],\n}}\n\n",
            r.c_name, r.name
        ));
    }

    // Extern declarations.
    // Link dependencies from the contract become `#[link]` attributes, which the
    // driver collects and forwards to the linker (see `nexa_ffi::collect_link_directives`).
    for link in &plan.links {
        out.push_str(&format!(
            "#[link(name = \"{}\", kind = \"{}\")]\n",
            link.name,
            link.kind.as_str()
        ));
    }
    out.push_str("extern \"C\" {\n");
    for f in &plan.functions {
        if f.is_async {
            out.push_str(&format!(
                "    // `{}` is async: no bare C ABI symbol (see docs/interop/NIDL.md).\n",
                f.name
            ));
            skipped(
                diagnostics,
                &format!("async function `{}`", f.name),
                Target::Nexa,
                0,
            );
            continue;
        }
        if f.has_callbacks {
            out.push_str(&format!(
                "    // `{}` registers a callback: Nexa 0.1 cannot construct C function pointers.\n",
                f.name
            ));
            skipped(
                diagnostics,
                &format!("callback-registering function `{}`", f.name),
                Target::Nexa,
                0,
            );
            continue;
        }
        out.push_str(&format!(
            "    /// {} (thread: {})\n",
            if f.doc.is_empty() { &f.name } else { &f.doc },
            f.thread.as_str()
        ));
        let mut params: Vec<String> = f
            .c_params
            .iter()
            .map(|p| format!("{}: {}", p.name, crate::plan::nexa_ctype(plan, &p.ty)))
            .collect();
        for o in [&f.out_param, &f.status_out].into_iter().flatten() {
            params.push(format!(
                "{}: {}",
                o.name,
                crate::plan::nexa_ctype(plan, &o.ty)
            ));
        }
        let ret = match (&f.status, &f.status_out) {
            (Some(_), Some(_)) => crate::plan::nexa_ctype(plan, &f.c_ret),
            (Some(_), None) => "I32".to_string(),
            (None, _) => crate::plan::nexa_ctype(plan, &f.c_ret),
        };
        out.push_str(&format!(
            "    fn {}({}) -> {};\n",
            f.symbol,
            params.join(", "),
            ret
        ));
    }
    out.push_str("}\n\n");

    // Safe wrappers.
    for f in &plan.functions {
        if f.is_async || f.has_callbacks {
            continue;
        }
        out.push_str(&wrapper(plan, f));
    }

    vec![GeneratedFile {
        name: format!("{}.nx", plan.prefix),
        contents: out,
    }]
}

fn copyable_records(plan: &AbiPlan) -> Vec<String> {
    let mut copyable = Vec::new();
    loop {
        let mut changed = false;
        for record in &plan.records {
            if record.fields.is_empty() || copyable.contains(&record.name) {
                continue;
            }
            if record
                .fields
                .iter()
                .all(|(_, ty, _)| c_type_is_copy(ty, &copyable))
            {
                copyable.push(record.name.clone());
                changed = true;
            }
        }
        if !changed {
            return copyable;
        }
    }
}

fn c_type_is_copy(ty: &nexa_ffi::CType, copyable_records: &[String]) -> bool {
    use nexa_ffi::CType;

    match ty {
        CType::Bool
        | CType::I8
        | CType::I16
        | CType::I32
        | CType::I64
        | CType::Isize
        | CType::U8
        | CType::U16
        | CType::U32
        | CType::U64
        | CType::Usize
        | CType::F32
        | CType::F64 => true,
        CType::Array(element, _) => c_type_is_copy(element, copyable_records),
        CType::Struct(record) => copyable_records.contains(&record.nexa_name),
        CType::Void | CType::Pointer { .. } | CType::Opaque(_) | CType::Callback(_) => false,
    }
}

fn wrapper(plan: &AbiPlan, f: &FunctionPlan) -> String {
    let mut out = String::new();
    out.push_str(&format!(
        "/// Calls `{}` (C symbol `{}`).\n",
        f.name, f.symbol
    ));
    for p in &f.nexa_params {
        match &p.lowering {
            Lowering::CallbackPair { .. } => {}
            Lowering::PtrLen { .. } => out.push_str(&format!(
                "/// `{}`: buffer + length are passed explicitly (NIDL string/list lowering).\n",
                p.name
            )),
            Lowering::OptionalPtr { .. } => out.push_str(&format!(
                "/// `{}`: optional pointer; `null` is not constructible in Nexa 0.1.\n",
                p.name
            )),
            Lowering::Value => {}
        }
    }
    let params: Vec<String> = f
        .c_params
        .iter()
        .map(|p| {
            // Raw pointers are values: an implicit `borrow` would declare a
            // pointer-to-pointer in the C backend. `take` passes them by value,
            // which is exactly the C ABI rule.
            let mode = match p.ty {
                nexa_ffi::CType::Pointer { .. } | nexa_ffi::CType::Callback(_) => "take ",
                _ => "",
            };
            format!("{mode}{}: {}", p.name, crate::plan::nexa_ctype(plan, &p.ty))
        })
        .collect();

    let error_ty = f
        .status
        .as_ref()
        .map(|s| s.error.clone())
        .unwrap_or_default();
    let safe_ret = match (&f.status, &f.out_param, &f.status_out) {
        (Some(_), Some(out), _) => {
            let pointee = match &out.ty {
                nexa_ffi::CType::Pointer { inner, .. } => inner.as_ref().clone(),
                other => other.clone(),
            };
            format!(
                "Result<{}, {}>",
                crate::plan::nexa_ctype(plan, &pointee),
                error_ty
            )
        }
        (Some(_), None, Some(_)) => {
            format!(
                "Result<{}, {}>",
                crate::plan::nexa_ctype(plan, &f.c_ret),
                error_ty
            )
        }
        (Some(_), None, None) => format!("Result<(), {error_ty}>"),
        (None, _, _) => crate::plan::nexa_ctype(plan, &f.c_ret),
    };
    out.push_str(&format!(
        "pub fn {}({}) -> {} {{\n",
        snake(&f.name),
        params.join(", "),
        safe_ret
    ));
    match &f.status {
        Some(status) => {
            let mut args: Vec<String> = f.c_params.iter().map(|p| p.name.clone()).collect();
            if f.out_param.is_some() {
                out.push_str(&format!(
                    "    let mut out: {} = {}\n",
                    payload_ty(plan, f),
                    zero_value(plan, f)
                ));
                args.push("&mut out".to_string());
            }
            if f.status_out.is_some() {
                out.push_str("    let mut code: I32 = 0\n");
                args.push("&mut code".to_string());
            }
            let call = format!("{}({})", f.symbol, args.join(", "));
            if f.status_out.is_some() {
                out.push_str(&format!("    let value = unsafe {{ {call} }}\n"));
            } else {
                out.push_str(&format!("    let code = unsafe {{ {call} }}\n"));
            }
            out.push_str(&format!("    if code == {} {{\n", status.success));
            if f.status_out.is_some() {
                out.push_str("        Ok(value)\n");
            } else if f.out_param.is_some() {
                out.push_str("        Ok(out)\n");
            } else {
                out.push_str("        Ok(())\n");
            }
            out.push_str("    } else {\n");
            out.push_str(&format!(
                "        Err(decode_{}(code))\n",
                snake(&status.error)
            ));
            out.push_str("    }\n}\n\n");
        }
        None => {
            let mut args: Vec<String> = f.c_params.iter().map(|p| p.name.clone()).collect();
            if let Some(o) = &f.out_param {
                args.push(format!("&mut {}", o.name));
            }
            if matches!(f.c_ret, nexa_ffi::CType::Void) {
                let call = format!("{}({})", f.symbol, args.join(", "));
                out.push_str(&format!("    unsafe {{ {call} }};\n"));
                out.push_str("    let _ = ();\n}\n\n");
            } else {
                out.push_str(&format!(
                    "    unsafe {{ {}({}) }}\n}}\n\n",
                    f.symbol,
                    args.join(", ")
                ));
            }
        }
    }
    let _ = plan;
    out
}

fn payload_ty(plan: &AbiPlan, f: &FunctionPlan) -> String {
    match (&f.out_param, &f.status_out) {
        (Some(out), _) => match &out.ty {
            nexa_ffi::CType::Pointer { inner, .. } => crate::plan::nexa_ctype(plan, inner),
            other => crate::plan::nexa_ctype(plan, other),
        },
        (None, Some(_)) => crate::plan::nexa_ctype(plan, &f.c_ret),
        (None, None) => "()".to_string(),
    }
}

fn zero_value(plan: &AbiPlan, f: &FunctionPlan) -> String {
    let ty = payload_ty(plan, f);
    if let Some(record) = plan.records.iter().find(|r| r.name == ty) {
        let fields: Vec<String> = record
            .fields
            .iter()
            .map(|(name, _, nexa_ty)| format!("{name}: {}", zero_scalar(nexa_ty)))
            .collect();
        return format!("{} {{ {} }}", record.name, fields.join(", "));
    }
    zero_scalar(&ty)
}

fn zero_scalar(ty: &str) -> String {
    match ty {
        "F32" | "F64" => "0.0".to_string(),
        "Bool" => "false".to_string(),
        _ => "0".to_string(),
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

#[allow(dead_code)]
fn describe(plan: &AbiPlan) -> String {
    descriptor(plan).to_json()
}
