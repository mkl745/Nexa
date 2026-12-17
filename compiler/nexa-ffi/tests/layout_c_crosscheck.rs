//! Cross-checks `nexa-ffi` layout numbers against the host C compiler.
//!
//! If a C compiler is unavailable the test reports that explicitly and passes,
//! because layout truth is defined by the C ABI, not by this crate's model:
//! the test's job is to catch drift between the two.

use std::fs;
use std::process::Command;

use nexa_ffi::{CType, FieldSpec, StructLayout, StructType};

fn cc() -> Option<String> {
    for candidate in ["cc", "gcc", "clang"] {
        if Command::new(candidate)
            .arg("--version")
            .output()
            .is_ok_and(|o| o.status.success())
        {
            return Some(candidate.to_string());
        }
    }
    None
}

fn structs() -> Vec<StructType> {
    let pair = StructType {
        nexa_name: "Pair".into(),
        c_name: "Pair".into(),
        fields: vec![
            FieldSpec {
                name: "a".into(),
                ty: CType::U8,
            },
            FieldSpec {
                name: "b".into(),
                ty: CType::U8,
            },
            FieldSpec {
                name: "c".into(),
                ty: CType::U16,
            },
            FieldSpec {
                name: "d".into(),
                ty: CType::U32,
            },
        ],
    };
    let wide = StructType {
        nexa_name: "Wide".into(),
        c_name: "Wide".into(),
        fields: vec![
            FieldSpec {
                name: "flag".into(),
                ty: CType::Bool,
            },
            FieldSpec {
                name: "pair".into(),
                ty: CType::Struct(Box::new(pair)),
            },
            FieldSpec {
                name: "name".into(),
                ty: CType::Pointer {
                    mutable: false,
                    inner: Box::new(CType::U8),
                },
            },
            FieldSpec {
                name: "values".into(),
                ty: CType::Array(Box::new(CType::I64), 3),
            },
            FieldSpec {
                name: "ratio".into(),
                ty: CType::F64,
            },
        ],
    };
    let opaque_holder = StructType {
        nexa_name: "Holder".into(),
        c_name: "Holder".into(),
        fields: vec![
            FieldSpec {
                name: "ctx".into(),
                ty: CType::Pointer {
                    mutable: true,
                    inner: Box::new(CType::Opaque("fk_context".into())),
                },
            },
            FieldSpec {
                name: "count".into(),
                ty: CType::Usize,
            },
        ],
    };
    vec![wide, opaque_holder]
}

fn c_source(structs: &[StructType]) -> String {
    let mut out = String::new();
    out.push_str(
        "#include <stdbool.h>\n#include <stddef.h>\n#include <stdint.h>\n#include <stdio.h>\n",
    );
    out.push_str("struct fk_context;\n");
    out.push_str("struct Pair { uint8_t a; uint8_t b; uint16_t c; uint32_t d; };\n");
    out.push_str("struct Wide { bool flag; struct Pair pair; const uint8_t *name; int64_t values[3]; double ratio; };\n");
    out.push_str("struct Holder { struct fk_context *ctx; size_t count; };\n");
    out.push_str("int main(void) {\n");
    for s in structs {
        let StructLayout { layout, fields } = s.layout().expect("layout");
        out.push_str(&format!(
            "  printf(\"{}\\t%zu\\t%zu\", sizeof(struct {})  , _Alignof(struct {}) );\n",
            s.c_name, s.c_name, s.c_name
        ));
        for f in fields {
            out.push_str(&format!(
                "  printf(\"\\t%zu\", offsetof(struct {}, {}));\n",
                s.c_name, f.name
            ));
        }
        out.push_str("  printf(\"\\n\");\n");
        // The model must agree with itself: keep variables used to silence
        // unused warnings under -Werror in future revisions.
        let _ = (layout.size, layout.align);
    }
    out.push_str("  return 0;\n}\n");
    out
}

#[test]
fn layout_matches_host_c_compiler() {
    let Some(cc) = cc() else {
        eprintln!("SKIP: no C compiler available; C ABI layout cross-check not executed");
        return;
    };
    let structs = structs();
    let dir = std::env::temp_dir().join(format!("nexa_ffi_layout_{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let src = dir.join("layout.c");
    let bin = dir.join("layout");
    fs::write(&src, c_source(&structs)).unwrap();
    let status = Command::new(&cc)
        .args(["-std=c11", "-Wall", "-Wextra", "-Werror"])
        .arg(&src)
        .arg("-o")
        .arg(&bin)
        .status()
        .unwrap();
    assert!(status.success(), "C layout probe failed to compile");
    let run = Command::new(&bin).output().unwrap();
    assert!(run.status.success());
    let text = String::from_utf8_lossy(&run.stdout);
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), structs.len());
    for (line, s) in lines.iter().zip(structs.iter()) {
        let cols: Vec<&str> = line.split('\t').collect();
        let l = s.layout().unwrap();
        assert_eq!(cols[0], s.c_name);
        assert_eq!(
            cols[1].parse::<u64>().unwrap(),
            l.layout.size,
            "{} size",
            s.c_name
        );
        assert_eq!(
            cols[2].parse::<u64>().unwrap(),
            l.layout.align,
            "{} align",
            s.c_name
        );
        for (i, f) in l.fields.iter().enumerate() {
            assert_eq!(
                cols[3 + i].parse::<u64>().unwrap(),
                f.offset,
                "{}::{} offset",
                s.c_name,
                f.name
            );
        }
    }
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn generated_static_assertions_compile() {
    let Some(cc) = cc() else {
        eprintln!("SKIP: no C compiler available; static-assert header check not executed");
        return;
    };
    let structs = structs();
    let desc = nexa_ffi::AbiDescriptor {
        package: "nexa:probe".into(),
        version: "0.1.0".into(),
        abi: nexa_ffi::AbiFamily::SysVAmd64,
        functions: Vec::new(),
        structs: structs.clone(),
        errors: Vec::new(),
        links: Vec::new(),
        runtime: Vec::new(),
    };
    let header = format!(
        "#include <stdbool.h>\n#include <stddef.h>\n#include <stdint.h>\nstruct fk_context;\nstruct Pair {{ uint8_t a; uint8_t b; uint16_t c; uint32_t d; }};\nstruct Wide {{ bool flag; struct Pair pair; const uint8_t *name; int64_t values[3]; double ratio; }};\nstruct Holder {{ struct fk_context *ctx; size_t count; }};\n{}\nint main(void) {{ return 0; }}\n",
        desc.c_layout_assertions("probe")
    );
    assert!(header.contains("_Static_assert(sizeof(struct Wide)"));
    let dir = std::env::temp_dir().join(format!("nexa_ffi_assert_{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let src = dir.join("probe.c");
    let bin = dir.join("probe");
    fs::write(&src, header).unwrap();
    let out = Command::new(&cc)
        .args(["-std=c11", "-Wall", "-Wextra", "-Werror"])
        .arg(&src)
        .arg("-o")
        .arg(&bin)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "static assertions failed:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn string_types_are_rejected_not_approximated() {
    for bad in [
        "String",
        "str",
        "Vec<U8>",
        "I128",
        "U128",
        "Option<I32>",
        "borrow str",
    ] {
        assert!(
            CType::from_nexa_spelling(bad).is_err(),
            "{bad} must not silently map"
        );
    }
}
