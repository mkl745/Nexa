//! WIT (WebAssembly Component Model) text generator.
//!
//! WIT has no ownership qualifiers, so NIDL ownership is preserved as comments
//! next to each parameter. This keeps the mapping honest: a WIT consumer sees
//! the data shape, and the ownership contract remains in the `.nidl` source of
//! truth.

use super::{GeneratedFile, Options, Target, banner};
use crate::ast::{Contract, Diagnostic, TypeKind};
use crate::plan::AbiPlan;

/// Emits `<prefix>.wit`.
pub fn generate(
    plan: &AbiPlan,
    contract: &Contract,
    options: &Options,
    _diagnostics: &mut Vec<Diagnostic>,
) -> Vec<GeneratedFile> {
    let mut out = String::new();
    out.push_str(&banner("//", plan, Target::Wit));
    if let Some(note) = &options.note {
        out.push_str(&format!("// {note}\n"));
    }
    out.push('\n');
    out.push_str(&format!(
        "package {}:{}@{};\n\n",
        plan.package.split(':').next().unwrap_or("nexa"),
        plan.package.split(':').nth(1).unwrap_or("contract"),
        plan.version
    ));

    for iface in &contract.interfaces {
        out.push_str(&format!("interface {} {{\n", kebab(&iface.name)));
        for r in &contract.records {
            out.push_str(&format!("  record {} {{\n", kebab(&r.name)));
            for f in &r.fields {
                out.push_str(&format!(
                    "    {}: {},\n",
                    kebab(&f.name),
                    wit_type(&f.ty.kind)
                ));
            }
            out.push_str("  }\n\n");
        }
        for e in &contract.enums {
            out.push_str(&format!("  enum {} {{\n", kebab(&e.name)));
            for v in &e.variants {
                out.push_str(&format!("    {},\n", kebab(&v.name)));
            }
            out.push_str("  }\n\n");
        }
        for r in &plan.resources {
            out.push_str(&format!(
                "  /// opaque handle ({})\n  resource {};\n\n",
                r.name,
                kebab(&r.name)
            ));
        }
        for cb in &plan.callbacks {
            out.push_str(&format!(
                "  /// callback bridge; trampoline `{}`\n  type {} = func({});\n\n",
                cb.trampoline,
                kebab(&cb.name),
                cb.c_params
                    .iter()
                    .map(|p| format!(
                        "{}: {}",
                        kebab(&p.name),
                        wit_type(&crate::ast::TypeKind::Named(p.ty.nexa_spelling()))
                    ))
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
        for f in &iface.functions {
            let params: Vec<String> = f
                .params
                .iter()
                .map(|p| {
                    let own =
                        p.ty.ownership
                            .map(|o| format!("/* {} */ ", o.as_str()))
                            .unwrap_or_default();
                    format!("{}{}: {}", own, kebab(&p.name), wit_type(&p.ty.kind))
                })
                .collect();
            let prefix = if f.is_async { "async " } else { "" };
            out.push_str(&format!(
                "  {}: {}func({}) -> {};\n",
                kebab(&f.name),
                prefix,
                params.join(", "),
                wit_type(&f.ret.kind)
            ));
        }
        out.push_str("}\n");
    }
    out.push_str("\n// NOTE: WIT cannot express ownership transfer; the `.nidl` contract is authoritative.\n");
    out.push_str(
        "// NOTE: `async` functions map onto WASI 0.3 async imports when a Wasm backend exists.\n",
    );

    vec![GeneratedFile {
        name: format!("{}.wit", plan.prefix),
        contents: out,
    }]
}

fn wit_type(kind: &TypeKind) -> String {
    match kind {
        TypeKind::Unit => "()".into(),
        TypeKind::Bool => "bool".into(),
        TypeKind::I8 => "s8".into(),
        TypeKind::I16 => "s16".into(),
        TypeKind::I32 => "s32".into(),
        TypeKind::I64 => "s64".into(),
        TypeKind::Isize => "s64".into(),
        TypeKind::U8 => "u8".into(),
        TypeKind::U16 => "u16".into(),
        TypeKind::U32 => "u32".into(),
        TypeKind::U64 => "u64".into(),
        TypeKind::Usize => "u64".into(),
        TypeKind::F32 => "f32".into(),
        TypeKind::F64 => "f64".into(),
        TypeKind::String => "string".into(),
        TypeKind::Bytes => "list<u8>".into(),
        TypeKind::List(inner) => format!("list<{}>", wit_type(&inner.kind)),
        TypeKind::Option(inner) => format!("option<{}>", wit_type(&inner.kind)),
        TypeKind::Result(payload, err) => {
            format!("result<{}, {}>", wit_type(&payload.kind), kebab(err))
        }
        TypeKind::Named(n) => kebab(n),
        TypeKind::Opaque(n) => kebab(n),
    }
}

fn kebab(name: &str) -> String {
    let mut out = String::new();
    for (i, c) in name.chars().enumerate() {
        if c.is_ascii_uppercase() {
            if i > 0 {
                out.push('-');
            }
            out.push(c.to_ascii_lowercase());
        } else if c == '_' {
            out.push('-');
        } else {
            out.push(c.to_ascii_lowercase());
        }
    }
    out
}
