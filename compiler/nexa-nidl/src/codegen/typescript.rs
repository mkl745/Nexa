//! TypeScript declaration generator.
//!
//! The generated `.d.ts` describes the *shape* of the boundary. TypeScript is
//! never claimed to execute natively: these declarations type a JavaScript
//! runtime binding (an N-API addon or a service bridge) generated or supplied by
//! the adapter. Numbers that cannot be represented exactly in IEEE-754 are
//! declared as `bigint`, which mirrors the documented serialization rules.

use super::{GeneratedFile, Options, Target, banner};
use crate::ast::{Contract, Diagnostic};
use crate::plan::{AbiPlan, Lowering};

/// Emits `<prefix>.d.ts`.
pub fn generate(
    plan: &AbiPlan,
    _contract: &Contract,
    options: &Options,
    _diagnostics: &mut Vec<Diagnostic>,
) -> Vec<GeneratedFile> {
    let mut out = String::new();
    out.push_str(&banner("//", plan, Target::TypeScript));
    if let Some(note) = &options.note {
        out.push_str(&format!("// {note}\n"));
    }
    out.push_str(
        "// These declarations describe a JavaScript runtime binding (N-API addon or\n\
         // service bridge). TypeScript does not execute natively; the binding owns\n\
         // the actual call into the Nexa native library.\n\n",
    );
    out.push_str(&format!(
        "export declare const CONTRACT_VERSION: \"{}\";\n\n",
        plan.version
    ));

    for e in &plan.enums {
        out.push_str(&format!("/** Status codes for `{}`. */\n", e.name));
        out.push_str(&format!("export declare enum {} {{\n", e.name));
        for (name, value) in &e.variants {
            out.push_str(&format!("  {} = {},\n", pascal(name), value));
        }
        out.push_str("}\n\n");
    }

    for r in &plan.records {
        if !r.doc.is_empty() {
            out.push_str(&format!("/** {} */\n", r.doc));
        }
        out.push_str(&format!("export interface {} {{\n", r.name));
        for (name, _, nexa_ty) in &r.fields {
            out.push_str(&format!("  readonly {}: {};\n", name, ts_type(nexa_ty)));
        }
        out.push_str("}\n\n");
    }

    for r in &plan.resources {
        out.push_str(&format!(
            "/** Opaque handle for `{}`; release it with the contract's close function. */\n\
             export interface {} {{\n  readonly __handle: unique symbol;\n}}\n\n",
            r.name, r.name
        ));
    }

    for cb in &plan.callbacks {
        let args: Vec<String> = cb
            .c_params
            .iter()
            .map(|p| format!("{}: {}", p.name, ts_type(&p.ty.nexa_spelling())))
            .collect();
        out.push_str(&format!(
            "/** Callback bridge `{}` (invoked from native code). */\n\
             export type {} = ({} ) => {};\n\n",
            cb.name,
            pascal(&cb.name),
            args.join(", "),
            ts_type(&cb.c_ret.nexa_spelling())
        ));
    }

    out.push_str("export declare class InteropError extends Error {\n  readonly code: number;\n  readonly variant?: string;\n}\n\n");
    out.push_str("export interface NativeBindings {\n");
    for f in &plan.functions {
        if f.is_async {
            out.push_str(&format!(
                "  /** `{}` is async: exposed through the bridge, not the bare C ABI. */\n",
                f.name
            ));
        }
        let mut params: Vec<String> = Vec::new();
        for p in &f.nexa_params {
            let name = p.name.clone();
            let ty = match &p.lowering {
                Lowering::CallbackPair { .. } => "(...args: unknown[]) => unknown".to_string(),
                Lowering::PtrLen { .. } => "Uint8Array".to_string(),
                Lowering::OptionalPtr { pointee, .. } => {
                    format!("{} | null", ts_type(&pointee.nexa_spelling()))
                }
                Lowering::Value => ts_type(&p.nexa_ty),
            };
            params.push(format!("{name}: {ty}"));
        }
        let ret = match &f.status {
            Some(_) => format!("Result<{}>", payload_ret(f)),
            None => ts_type(&f.nexa_ret),
        };
        out.push_str(&format!(
            "  /** C symbol `{}`; thread: {}. */\n  {}({}): {};\n",
            f.symbol,
            f.thread.as_str(),
            camel(&f.name),
            params.join(", "),
            ret
        ));
    }
    out.push_str("}\n\n");
    out.push_str(
        "/** Discriminated result union used by every fallible call. */\n\
         export type Result<T> = { ok: true; value: T } | { ok: false; code: number; variant?: string };\n",
    );

    vec![GeneratedFile {
        name: format!("{}.d.ts", plan.prefix),
        contents: out,
    }]
}

fn payload_ret(f: &crate::plan::FunctionPlan) -> String {
    let inner = f
        .nexa_ret
        .strip_prefix("Result<")
        .and_then(|s| s.strip_suffix('>'))
        .unwrap_or("void");
    let mut depth = 0i32;
    for (i, c) in inner.char_indices() {
        match c {
            '<' => depth += 1,
            '>' => depth -= 1,
            ',' if depth == 0 => return ts_type(inner[..i].trim()),
            _ => {}
        }
    }
    ts_type(inner.trim())
}

fn ts_type(nexa: &str) -> String {
    let t = nexa.trim();
    if let Some(rest) = t.strip_prefix("borrow ") {
        return ts_type(rest);
    }
    if let Some(rest) = t.strip_prefix("mut ") {
        return ts_type(rest);
    }
    if let Some(rest) = t.strip_prefix("take ") {
        return ts_type(rest);
    }
    match t {
        "()" => "void".to_string(),
        "Bool" => "boolean".to_string(),
        "I64" | "U64" | "Isize" | "Usize" => "bigint".to_string(),
        "I8" | "I16" | "I32" | "U8" | "U16" | "U32" | "F32" | "F64" => "number".to_string(),
        "String" => "string".to_string(),
        "Vec<U8>" => "Uint8Array".to_string(),
        other if other.starts_with("Vec<") => {
            format!(
                "{}[]",
                ts_type(other.trim_start_matches("Vec<").trim_end_matches('>'))
            )
        }
        other if other.starts_with("Option<") => format!(
            "{} | null",
            ts_type(other.trim_start_matches("Option<").trim_end_matches('>'))
        ),
        other if other.starts_with("Result<") => "Result<unknown>".to_string(),
        other if other.starts_with("*const ") || other.starts_with("*mut ") => "bigint".to_string(),
        other => other.to_string(),
    }
}

fn pascal(name: &str) -> String {
    let mut out = String::new();
    let mut upper = true;
    for c in name.chars() {
        if c == '_' {
            upper = true;
        } else if upper {
            out.push(c.to_ascii_uppercase());
            upper = false;
        } else {
            out.push(c);
        }
    }
    out
}

fn camel(name: &str) -> String {
    let p = pascal(name);
    let mut chars = p.chars();
    match chars.next() {
        Some(first) => first.to_ascii_lowercase().to_string() + chars.as_str(),
        None => p,
    }
}
