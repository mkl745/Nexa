//! C header + callback shim generator.
//!
//! The header is the authoritative native boundary: it declares the exact
//! prototypes the foreign library exports and the Nexa `extern "C"` block must
//! match, then closes with `_Static_assert` layout checks so struct drift is a
//! compile error rather than memory corruption.

use super::{GeneratedFile, Options, Target, banner, skipped};
use crate::ast::{Contract, Diagnostic};
use crate::plan::{AbiPlan, descriptor};

/// Emits `<prefix>.h` and `<prefix>_callback_shim.c`.
pub fn generate(
    plan: &AbiPlan,
    _contract: &Contract,
    options: &Options,
    diagnostics: &mut Vec<Diagnostic>,
) -> Vec<GeneratedFile> {
    let guard = format!("{}_H", plan.prefix.to_uppercase());
    let mut h = String::new();
    h.push_str(&banner("/*", plan, Target::CHeader));
    if let Some(note) = &options.note {
        h.push_str(&format!(" * {note}\n */\n"));
    }
    h.push('\n');
    h.push_str(&format!("#ifndef {guard}\n#define {guard}\n\n"));
    h.push_str("#include <stdbool.h>\n#include <stddef.h>\n#include <stdint.h>\n\n");
    h.push_str("#ifdef __cplusplus\nextern \"C\" {\n#endif\n\n");

    h.push_str(&format!(
        "/* Link: {} (ABI {}) */\n",
        if plan.links.is_empty() {
            "no declared libraries".to_string()
        } else {
            plan.links
                .iter()
                .map(|l| format!("{} ({})", l.name, l.kind.as_str()))
                .collect::<Vec<_>>()
                .join(", ")
        },
        plan.abi.name()
    ));
    h.push_str(&format!(
        "#define {}_NIDL_VERSION \"{}\"\n#define {}_CONTRACT_VERSION \"{}\"\n\n",
        plan.prefix.to_uppercase(),
        crate::NIDL_VERSION,
        plan.prefix.to_uppercase(),
        plan.version
    ));

    // Opaque resources.
    if !plan.resources.is_empty() {
        h.push_str("/* === Opaque resource handles === */\n");
        for r in &plan.resources {
            h.push_str(&format!("typedef struct {} {};\n", r.c_name, r.c_name));
        }
        h.push('\n');
    }

    // Status enums.
    if !plan.enums.is_empty() {
        h.push_str("/* === Status codes === */\n");
        for e in &plan.enums {
            h.push_str("typedef enum {\n");
            for (name, value) in &e.variants {
                h.push_str(&format!("    {}_{} = {value},\n", e.name, name));
            }
            h.push_str(&format!("}} {};\n\n", enum_ty(&plan.prefix, &e.name)));
        }
    }

    // Records.
    if !plan.records.is_empty() {
        h.push_str("/* === Shared records (repr(C) layout) === */\n");
        for r in &plan.records {
            h.push_str(&format!(
                "/* {}: size {}, align {} */\n",
                r.name, r.layout.layout.size, r.layout.layout.align
            ));
            h.push_str(&format!("typedef struct {} {};\n", r.c_name, r.c_name));
            h.push_str(&format!("struct {} {{\n", r.c_name));
            for (name, ty, _) in &r.fields {
                let decl = if let nexa_ffi::CType::Array(_, _) = ty {
                    format!("    {} {}[{}];\n", elem_spelling(ty), name, array_len(ty))
                } else {
                    format!("    {} {};\n", ty.c_spelling(), name)
                };
                h.push_str(&decl);
            }
            h.push_str("};\n\n");
        }
    }

    // Callbacks.
    if !plan.callbacks.is_empty() {
        h.push_str("/* === Callback bridges === */\n");
        h.push_str(
            "/* A callback is a C function pointer plus an opaque `user_data` id.\n"
                .to_string()
                .as_str(),
        );
        h.push_str(
            " * The generated trampoline forwards to the Nexa-exported dispatcher,\n * so Nexa never hands raw Nexa closures to foreign code. */\n",
        );
        for cb in &plan.callbacks {
            let params = c_param_list(&cb.c_params, true);
            h.push_str(&format!(
                "typedef {} (*{})({params});\n",
                cb.c_ret.c_spelling(),
                cb.c_fn_type
            ));
            h.push_str(&format!(
                "/* Nexa export required: {} (intptr_t id, <params...>) */\n",
                cb.dispatcher
            ));
            h.push_str(&format!(
                "{} {}({});\n\n",
                cb.c_ret.c_spelling(),
                cb.trampoline,
                params
            ));
        }
    }

    // Functions.
    h.push_str("/* === Foreign functions === */\n");
    for f in &plan.functions {
        if f.is_async {
            h.push_str(&format!(
                "/* {} is `async`: no bare C ABI lowering; see docs/interop/NIDL.md */\n",
                f.name
            ));
            skipped(
                diagnostics,
                &format!("async function `{}`", f.name),
                Target::CHeader,
                0,
            );
            continue;
        }
        h.push_str(&format!(
            "/* thread: {}; params: {} */\n",
            f.thread.as_str(),
            f.nexa_params.len()
        ));
        let mut params = c_param_list(&f.c_params, false);
        for out in [&f.out_param, &f.status_out].into_iter().flatten() {
            if !params.is_empty() {
                params.push_str(", ");
            }
            params.push_str(&format!("{} {}", out.ty.c_spelling(), out.name));
        }
        if params.is_empty() {
            params.push_str("void");
        }
        let ret = match (&f.status, &f.status_out) {
            // Pointer payloads: the pointer is the result, the status is an out
            // parameter documented above.
            (Some(_), Some(_)) => f.c_ret.c_spelling(),
            (Some(s), None) => enum_ty(&plan.prefix, &s.error),
            (None, _) => f.c_ret.c_spelling(),
        };
        h.push_str(&format!("{ret} {}({params});\n\n", f.symbol));
    }

    // Layout assertions.
    let desc = descriptor(plan);
    let asserts = desc.c_layout_assertions(&plan.prefix);
    if !asserts.is_empty() {
        h.push_str("/* === ABI layout checks (compile-time) === */\n");
        h.push_str(&asserts);
        h.push('\n');
    }
    h.push_str("#ifdef __cplusplus\n}\n#endif\n\n");
    h.push_str(&format!("#endif /* {guard} */\n"));

    let mut shim = String::new();
    if !plan.callbacks.is_empty() {
        shim.push_str(&banner("/*", plan, Target::CHeader));
        if let Some(note) = &options.note {
            shim.push_str(&format!(" * {note}\n"));
        }
        shim.push_str(" */\n");
        shim.push_str(&format!("#include \"{}.h\"\n\n", plan.prefix));
        shim.push_str(
            "/* Callback trampolines. `user_data` carries the registration id.\n * Build this file into the same shared object as the Nexa exports. */\n\n",
        );
        for cb in &plan.callbacks {
            let params = c_param_list(&cb.c_params, true);
            let args: Vec<String> = cb.c_params.iter().map(|p| p.name.clone()).collect();
            let call_args = if args.is_empty() {
                "(intptr_t)user_data".to_string()
            } else {
                format!("(intptr_t)user_data, {}", args.join(", "))
            };
            shim.push_str(&format!(
                "{} {}({params}) {{\n    return {}({call_args});\n}}\n\n",
                cb.c_ret.c_spelling(),
                cb.trampoline,
                cb.dispatcher
            ));
            if cb.outlives_call {
                shim.push_str(
                    "/* NOTE: this callback outlives registration; the contract declares an unregister function. */\n",
                );
            }
        }
    }

    let mut files = vec![GeneratedFile {
        name: format!("{}.h", plan.prefix),
        contents: h,
    }];
    if !shim.is_empty() {
        files.push(GeneratedFile {
            name: format!("{}_callback_shim.c", plan.prefix),
            contents: shim,
        });
    }
    files
}

fn enum_ty(prefix: &str, name: &str) -> String {
    format!("{prefix}_{}", crate::ast::sanitize(name))
}

fn c_param_list(params: &[crate::plan::CParam], with_user_data: bool) -> String {
    let mut out: Vec<String> = params
        .iter()
        .map(|p| {
            let mut ty = p.ty.c_spelling();
            if matches!(p.ty, nexa_ffi::CType::Array(_, _)) {
                ty = format!("{} {}", elem_spelling(&p.ty), p.name);
                return format!("{}[{}]", ty, array_len(&p.ty));
            }
            format!("{ty} {}", p.name)
        })
        .collect();
    if with_user_data {
        out.push("void *user_data".to_string());
    }
    out.join(", ")
}

fn elem_spelling(ty: &nexa_ffi::CType) -> String {
    match ty {
        nexa_ffi::CType::Array(inner, _) => inner.c_spelling(),
        other => other.c_spelling(),
    }
}

fn array_len(ty: &nexa_ffi::CType) -> u64 {
    match ty {
        nexa_ffi::CType::Array(_, len) => *len,
        _ => 0,
    }
}
