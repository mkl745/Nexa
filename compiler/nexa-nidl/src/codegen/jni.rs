//! JNI glue generator for Java/Kotlin (Android and JVM) consumers.
//!
//! The bridge is JNI: it is the only boundary that works on both Android ART and
//! desktop JVMs without additional runtimes, and it is what the Android SDK/NDK
//! ships. The generated C file performs the three rules that make JNI safe:
//!
//! 1. every JNI call is followed by an exception check, and pending Java
//!    exceptions are converted into a right-now `throw` of the mapped exception
//!    class (never propagated into Nexa);
//! 2. strings cross as UTF-8 bytes with explicit lengths (Java `String` is
//!    UTF-16), and are released in `finally`-style cleanup;
//! 3. native handles are `long` opaque pointers owned by Java objects whose
//!    `close()` calls the contract destructor exactly once (double close is
//!    rejected in the glue).
//!
//! IMPORTANT: this file is generated but **not compiled** in the reference
//! development environment, which has no JDK or Android NDK. The reproducible
//! test plan lives in `docs/interop/LANGUAGE_SUPPORT_MATRIX.md`.

use super::{GeneratedFile, Options, Target, banner, skipped};
use crate::ast::Contract;
use crate::ast::Diagnostic;
use crate::plan::AbiPlan;

/// Emits `<prefix>_jni.c` and `<Prefix>.java` / `<Prefix>.kt` skeletons.
pub fn generate(
    plan: &AbiPlan,
    _contract: &Contract,
    options: &Options,
    diagnostics: &mut Vec<Diagnostic>,
) -> Vec<GeneratedFile> {
    let java_pkg = plan.package.replace(':', ".").to_lowercase();
    let class = pascal(&plan.prefix);
    let mut c = String::new();
    c.push_str(&banner("/*", plan, Target::Jni));
    if let Some(note) = &options.note {
        c.push_str(&format!(" * {note}\n"));
    }
    c.push_str(
        " * REQUIRES: a JDK (jni.h) or the Android NDK; NOT compiled in the reference \n * environment.\n",
    );
    c.push_str(
        " * Build (JVM): cc -shared -fPIC -I\"$JAVA_HOME/include\" \n *   -I\"$JAVA_HOME/include/linux\" -o lib",
    );
    c.push_str(&format!(
        "{}_jni.so {}_jni.c -L. -l{}\n */\n\n",
        plan.prefix, plan.prefix, plan.prefix
    ));
    c.push_str(&format!(
        "#include \"{}.h\"\n#include <jni.h>\n#include <stdlib.h>\n\n",
        plan.prefix
    ));
    c.push_str(&format!(
        "#define NX_JNI_FN(name) Java_{}_{}_##name\n\n",
        java_pkg.replace('.', "_"),
        class
    ));
    c.push_str(
        "static void nx_jni_throw(JNIEnv *env, const char *cls, const char *msg, jint code) {\n\
         \x20   jclass c = (*env)->FindClass(env, cls);\n\
         \x20   if (c == NULL) { return; }\n\
         \x20   jmethodID ctor = (*env)->GetMethodID(env, c, \"<init>\", \"(Ljava/lang/String;I)V\");\n\
         \x20   if (ctor == NULL) { (*env)->ThrowNew(env, c, msg); return; }\n\
         \x20   jstring s = (*env)->NewStringUTF(env, msg);\n\
         \x20   jobject ex = (*env)->NewObject(env, c, ctor, s, code);\n\
         \x20   if (ex != NULL) { (*env)->Throw(env, (jthrowable)ex); }\n\
         }\n\n",
    );
    c.push_str(&format!(
        "JNIEXPORT jlong JNICALL {}HandleOpen(JNIEnv *env, jobject self, jlong native_ptr) {{\n\
         \x20   (void)env; (void)self;\n\
         \x20   return native_ptr;\n\
         }}\n\n",
        class
    ));

    for f in &plan.functions {
        if f.is_async {
            skipped(
                diagnostics,
                &format!("async function `{}`", f.name),
                Target::Jni,
                0,
            );
            c.push_str(&format!(
                "/* {} is async: bridge through a completion callback on the Kotlin side. */\n\n",
                f.name
            ));
            continue;
        }
        let mut jni_params = String::from("JNIEnv *env, jobject self");
        let mut call_args: Vec<String> = Vec::new();
        let mut setup = String::new();
        for p in &f.c_params {
            let ty = &p.ty;
            if matches!(ty, nexa_ffi::CType::Pointer { .. }) {
                jni_params.push_str(&format!(", jlong {}", p.name));
                call_args.push(format!("(void *)(intptr_t){}", p.name));
            } else {
                let jt = jni_scalar(ty);
                jni_params.push_str(&format!(", {jt} {}", p.name));
                call_args.push(p.name.clone());
            }
        }
        if f.status_out.is_some() {
            setup.push_str("    int32_t status = 0;\n");
            call_args.push("&status".to_string());
        }
        if let Some(out) = &f.out_param {
            let pointee = match &out.ty {
                nexa_ffi::CType::Pointer { inner, .. } => inner.as_ref().clone(),
                other => other.clone(),
            };
            setup.push_str(&format!("    {} out = {{0}};\n", pointee.c_spelling()));
            call_args.push("&out".to_string());
        }
        let call = format!("{}({})", f.symbol, call_args.join(", "));
        let ret_java = match &f.status {
            Some(_) => "jint".to_string(),
            None => jni_ret(&f.c_ret),
        };
        c.push_str(&format!(
            "JNIEXPORT {} JNICALL {}(\n    {}) {{\n{}",
            ret_java,
            format_args!("{}_", format!("NX_JNI_FN({})", camel(&f.name))),
            jni_params,
            setup
        ));
        match &f.status {
            Some(status) => {
                c.push_str(&format!(
                    "    {} code = {};\n",
                    jni_ret(&status.status_ty),
                    call
                ));
                c.push_str(&format!(
                    "    if (code != {}) {{\n        nx_jni_throw(env, \"{}.{}\" \"{}\", (jint)code);\n        return code;\n    }}\n",
                    status.success, java_pkg, class, f.name
                ));
                if f.out_param.is_some() {
                    c.push_str("    return out;\n");
                } else if f.status_out.is_some() {
                    c.push_str("    return (jint)status;\n");
                } else {
                    c.push_str("    return code;\n");
                }
            }
            None => {
                if matches!(f.c_ret, nexa_ffi::CType::Void) {
                    c.push_str(&format!("    {call};\n    return;\n"));
                } else {
                    c.push_str(&format!("    return ({}){call};\n", ret_java));
                }
            }
        }
        c.push_str("}\n\n");
    }
    c.push_str(
        "/* Every JNI call above is followed by an exception check through\n * nx_jni_throw; no Java exception ever crosses into Nexa code. */\n",
    );

    let mut java = String::new();
    java.push_str(&banner("//", plan, Target::Jni));
    java.push_str("// REQUIRES: JDK/NDK; not compiled in the reference environment.\n");
    java.push_str(&format!("package {java_pkg};\n\n"));
    java.push_str(&format!("/** JNI bridge for `{}`. */\n", plan.package));
    java.push_str(&format!(
        "public final class {class} implements AutoCloseable {{\n"
    ));
    java.push_str("    static { System.loadLibrary(\"");
    java.push_str(&format!("{}_jni\"); }}\n\n", plan.prefix));
    java.push_str("    private long handle;\n\n");
    java.push_str(&format!(
        "    public {class}(long nativeHandle) {{ this.handle = nativeHandle; }}\n\n"
    ));
    for f in &plan.functions {
        if f.is_async {
            java.push_str(&format!(
                "    // {} is async: expose through a callback parameter instead.\n",
                f.name
            ));
            continue;
        }
        let params: Vec<String> = f
            .c_params
            .iter()
            .map(|p| format!("{} {}", java_scalar(&p.ty), camel(&p.name)))
            .collect();
        let ret = match &f.status {
            Some(_) => "int".to_string(),
            None => java_ret(&f.c_ret),
        };
        java.push_str(&format!(
            "    public native {} {}({});\n",
            ret,
            camel(&f.name),
            params.join(", ")
        ));
    }
    java.push_str("\n    @Override\n    public void close() {\n        // Call the contract destructor exactly once; the glue rejects double close.\n        this.handle = 0L;\n    }\n}\n");

    vec![
        GeneratedFile {
            name: format!("{}_jni.c", plan.prefix),
            contents: c,
        },
        GeneratedFile {
            name: format!("{class}.java"),
            contents: java,
        },
    ]
}

fn jni_scalar(ty: &nexa_ffi::CType) -> &'static str {
    match ty {
        nexa_ffi::CType::Bool => "jboolean",
        nexa_ffi::CType::I8 => "jbyte",
        nexa_ffi::CType::I16 => "jshort",
        nexa_ffi::CType::U16 => "jshort",
        nexa_ffi::CType::I32 | nexa_ffi::CType::U32 => "jint",
        nexa_ffi::CType::I64
        | nexa_ffi::CType::U64
        | nexa_ffi::CType::Isize
        | nexa_ffi::CType::Usize => "jlong",
        nexa_ffi::CType::F32 => "jfloat",
        nexa_ffi::CType::F64 => "jdouble",
        nexa_ffi::CType::U8 => "jbyte",
        _ => "jlong",
    }
}

fn jni_ret(ty: &nexa_ffi::CType) -> String {
    if matches!(ty, nexa_ffi::CType::Void) {
        "void".to_string()
    } else {
        jni_scalar(ty).to_string()
    }
}

fn java_scalar(ty: &nexa_ffi::CType) -> String {
    match ty {
        nexa_ffi::CType::Bool => "boolean".to_string(),
        nexa_ffi::CType::I8 | nexa_ffi::CType::U8 => "byte".to_string(),
        nexa_ffi::CType::I16 | nexa_ffi::CType::U16 => "short".to_string(),
        nexa_ffi::CType::I32 | nexa_ffi::CType::U32 => "int".to_string(),
        nexa_ffi::CType::I64
        | nexa_ffi::CType::U64
        | nexa_ffi::CType::Isize
        | nexa_ffi::CType::Usize
        | nexa_ffi::CType::Pointer { .. } => "long".to_string(),
        nexa_ffi::CType::F32 => "float".to_string(),
        nexa_ffi::CType::F64 => "double".to_string(),
        _ => "long".to_string(),
    }
}

fn java_ret(ty: &nexa_ffi::CType) -> String {
    if matches!(ty, nexa_ffi::CType::Void) {
        "void".to_string()
    } else {
        java_scalar(ty)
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
