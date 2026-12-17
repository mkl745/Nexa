//! Boundary rules: ownership, nullability, error translation, callbacks, links.
//!
//! These are the rules every generator relies on. Each test states the rule and
//! the diagnostic code that enforces it, so a regression shows up as a change
//! in what the tooling promises, not as a silent ABI bug.

use nexa_ffi::{
    AbiDescriptor, AbiFamily, CType, CallbackModel, E_INTEROP_DECL, E_INTEROP_LINK,
    E_INTEROP_OWNERSHIP, E_INTEROP_UNSUPPORTED, ErrorTranslation, FieldSpec, ForeignFunction,
    LinkDependency, LinkKind, Ownership, ParamSpec, SourceMapping, StructType, ThreadConstraint,
    boundary_rule,
};

fn param(name: &str, ty: CType, ownership: Ownership) -> ParamSpec {
    ParamSpec {
        name: name.into(),
        ty,
        ownership,
        nullable: false,
    }
}

fn function(name: &str, params: Vec<ParamSpec>, ret: CType) -> ForeignFunction {
    ForeignFunction {
        name: name.into(),
        symbol: format!("mk_{name}"),
        params,
        ret,
        ret_ownership: Ownership::Copy,
        error: None,
        thread: ThreadConstraint::AnyThread,
        is_async: false,
        callbacks: Vec::new(),
        destructor: None,
        mapping: None,
    }
}

fn pair_struct() -> Box<StructType> {
    Box::new(StructType {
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
        ],
    })
}

fn opaque() -> CType {
    CType::Pointer {
        mutable: false,
        inner: Box::new(CType::Opaque("Session".into())),
    }
}

#[test]
fn type_spellings_reject_what_c_cannot_represent() {
    for bad in ["String", "str", "Vec", "I128", "U128", "Char"] {
        let err = CType::from_nexa_spelling(bad).unwrap_err();
        assert_eq!(err.code, E_INTEROP_UNSUPPORTED, "{bad} must be rejected");
    }
    // Unsized and zero-length arrays have no C ABI.
    assert_eq!(
        CType::from_nexa_spelling("[U8]").unwrap_err().code,
        E_INTEROP_UNSUPPORTED
    );
    assert_eq!(
        CType::from_nexa_spelling("[U8; 0]").unwrap_err().code,
        E_INTEROP_DECL
    );
    // Nested pointers keep their spelli.
    let ty = CType::from_nexa_spelling("*const *mut U8").unwrap();
    assert_eq!(ty.c_spelling(), "const uint8_t * *");
    assert_eq!(ty.layout().unwrap().size, 8);
    // Unknown names become opaque handles, not silent integers.
    assert_eq!(
        CType::from_nexa_spelling("Session").unwrap(),
        CType::Opaque("Session".into())
    );
}

#[test]
fn take_requires_a_destructor_and_a_resource() {
    // A scalar has no destructor, so `take` is a lie.
    assert_eq!(
        boundary_rule(&CType::I32, Ownership::Take, Some("mk_free"))
            .unwrap_err()
            .code,
        E_INTEROP_OWNERSHIP
    );
    // A pointer without a declared destructor leaks.
    assert_eq!(
        boundary_rule(&opaque(), Ownership::Take, None)
            .unwrap_err()
            .code,
        E_INTEROP_OWNERSHIP
    );
    boundary_rule(&opaque(), Ownership::Take, Some("mk_session_close")).unwrap();
}

#[test]
fn borrow_and_copy_are_not_interchangeable() {
    // `borrow` on a value type is meaningless.
    assert_eq!(
        boundary_rule(&CType::I32, Ownership::Borrow, None)
            .unwrap_err()
            .code,
        E_INTEROP_OWNERSHIP
    );
    // An opaque handle cannot be copied by value.
    assert_eq!(
        boundary_rule(&CType::Opaque("Session".into()), Ownership::Copy, None)
            .unwrap_err()
            .code,
        E_INTEROP_OWNERSHIP
    );
    // `out` needs a destination.
    assert_eq!(
        boundary_rule(&CType::F64, Ownership::Out, None)
            .unwrap_err()
            .code,
        E_INTEROP_OWNERSHIP
    );
    boundary_rule(
        &CType::Pointer {
            mutable: true,
            inner: Box::new(CType::F64),
        },
        Ownership::Out,
        None,
    )
    .unwrap();
    boundary_rule(&CType::Struct(pair_struct()), Ownership::Out, None).unwrap();
}

#[test]
fn function_validation_collects_every_problem() {
    let mut f = function(
        "mk_add",
        vec![
            param("a", CType::I32, Ownership::Copy),
            param("a", CType::I32, Ownership::Copy),
            param(
                "out",
                CType::Pointer {
                    mutable: true,
                    inner: Box::new(CType::I32),
                },
                Ownership::Out,
            ),
            param("flag", CType::I32, Ownership::Copy),
        ],
        CType::Void,
    );
    // A scalar cannot be nullable: there is no null to represent.
    f.params[3].nullable = true;
    f.is_async = true;
    let diags = f.validate();
    assert!(
        diags
            .iter()
            .any(|d| d.message.contains("duplicate parameter"))
    );
    assert!(diags.iter().any(|d| d.message.contains("nullable")));
    assert!(diags.iter().any(|d| d.code == E_INTEROP_UNSUPPORTED));
    // A well-formed declaration produces nothing.
    let ok = function(
        "mk_add",
        vec![
            param("a", CType::I32, Ownership::Copy),
            param("b", CType::I32, Ownership::Copy),
        ],
        CType::I32,
    );
    assert!(ok.validate().is_empty(), "{:?}", ok.validate());
}

#[test]
fn callbacks_must_say_who_unregisters_them() {
    let mut cb = CallbackModel {
        name: "on_progress".into(),
        params: vec![param("done", CType::U32, Ownership::Copy)],
        ret: CType::Void,
        user_data: true,
        invoked_on: ThreadConstraint::AnyThread,
        outlives_call: true,
        unregister: None,
    };
    let diags = cb.validate();
    assert!(diags.iter().any(|d| d.code == E_INTEROP_UNSUPPORTED));
    cb.unregister = Some("mk_session_unwatch".into());
    assert!(cb.validate().is_empty(), "{:?}", cb.validate());

    // Without user_data there is no way to identify the Nexa closure.
    let no_data = CallbackModel {
        name: "on_done".into(),
        params: vec![],
        ret: CType::Void,
        user_data: false,
        invoked_on: ThreadConstraint::CreatorThread,
        outlives_call: true,
        unregister: Some("mk_unwatch".into()),
    };
    assert_eq!(
        no_data
            .validate()
            .iter()
            .map(|d| d.code)
            .collect::<Vec<_>>(),
        vec![E_INTEROP_OWNERSHIP]
    );
}

#[test]
fn error_translation_names_the_nexa_error() {
    let status = ErrorTranslation::StatusCode {
        status: CType::I32,
        success: 0,
        error: "Status".into(),
    };
    assert_eq!(status.nexa_error(), "Status");
    let tagged = ErrorTranslation::TaggedStruct {
        record: "Outcome".into(),
        tag_field: "tag".into(),
        success_tag: 0,
        error: "Status".into(),
    };
    assert_eq!(tagged.nexa_error(), "Status");
}

#[test]
fn link_dependencies_expand_like_a_linker_would() {
    let archive = LinkDependency {
        name: "mathkit".into(),
        kind: LinkKind::Static,
        path: Some("/tmp/build/libmathkit.a".into()),
        span: None,
    };
    assert_eq!(
        archive.linker_args(),
        vec!["/tmp/build/libmathkit.a".to_string()]
    );
    let search_dir = LinkDependency {
        name: "mathkit".into(),
        kind: LinkKind::Static,
        path: Some("/tmp/build".into()),
        span: None,
    };
    assert_eq!(
        search_dir.linker_args(),
        vec!["-L/tmp/build".to_string(), "-lmathkit".to_string()]
    );
    assert!(LinkKind::parse("shared") == Some(LinkKind::Dynamic));
    assert!(LinkKind::parse("framework") == Some(LinkKind::Framework));
    assert!(LinkKind::parse("telepathy").is_none());
}

#[test]
fn struct_layout_pads_and_rejects_impossible_fields() {
    let s = StructType {
        nexa_name: "Wrap".into(),
        c_name: "Wrap".into(),
        fields: vec![
            FieldSpec {
                name: "tag".into(),
                ty: CType::U8,
            },
            FieldSpec {
                name: "pair".into(),
                ty: CType::Struct(pair_struct()),
            },
        ],
    };
    let layout = s.layout().unwrap();
    assert_eq!(layout.layout.align, 1);
    assert_eq!(layout.fields[1].offset, 1);

    let void_field = StructType {
        nexa_name: "Bad".into(),
        c_name: "Bad".into(),
        fields: vec![FieldSpec {
            name: "nothing".into(),
            ty: CType::Void,
        }],
    };
    assert_eq!(void_field.layout().unwrap_err().code, E_INTEROP_DECL);
}

#[test]
fn descriptor_validation_catches_duplicates_and_bad_layouts() {
    let point = StructType {
        nexa_name: "Point".into(),
        c_name: "Point".into(),
        fields: vec![
            FieldSpec {
                name: "x".into(),
                ty: CType::F32,
            },
            FieldSpec {
                name: "y".into(),
                ty: CType::F32,
            },
        ],
    };
    let mut desc = AbiDescriptor {
        package: "mk:mathkit".into(),
        version: "1.0.0".into(),
        abi: AbiFamily::SysVAmd64,
        functions: vec![function("mk_add", vec![], CType::I32)],
        structs: vec![point.clone(), point],
        errors: vec![("Status".into(), vec!["ok".into(), "bad_input".into()])],
        links: vec![LinkDependency {
            name: "mathkit".into(),
            kind: LinkKind::Static,
            path: None,
            span: None,
        }],
        runtime: vec![],
    };
    let diags = desc.validate();
    assert_eq!(diags.len(), 1, "{diags:?}");
    assert!(diags[0].message.contains("duplicate record"));

    desc.structs.pop();
    assert!(desc.validate().is_empty(), "{:?}", desc.validate());

    let json = desc.to_json();
    assert!(json.starts_with('{'));
    assert!(json.trim_end().ends_with('}'));
    assert!(json.contains("\"abi\": \"System V AMD64\""));
    assert!(json.contains("\"links\""));

    // Layout assertions are part of the emitted C header contract.
    let asserts = desc.c_layout_assertions("mk_mathkit");
    assert!(asserts.contains("sizeof(struct Point) == 8"));
    assert!(asserts.contains("offsetof(struct Point, y) == 4"));
}

#[test]
fn foreign_function_mapping_is_optional_and_carried() {
    let mut f = function("mk_add", vec![], CType::I32);
    f.mapping = Some(SourceMapping {
        symbol: "mk_add".into(),
        file: 7,
        start: 10,
        end: 20,
        wrapper: Some("add".into()),
    });
    assert!(f.validate().is_empty());
    assert_eq!(f.mapping.as_ref().unwrap().file, 7);
}

#[test]
fn abi_families_are_explicit_and_unknown_targets_are_errors() {
    assert_eq!(
        AbiFamily::for_target("x86_64-unknown-linux-gnu"),
        Some(AbiFamily::SysVAmd64)
    );
    assert_eq!(
        AbiFamily::for_target("aarch64-unknown-linux-gnu"),
        Some(AbiFamily::Aapcs64)
    );
    assert_eq!(
        AbiFamily::for_target("x86_64-pc-windows-msvc"),
        Some(AbiFamily::Win64)
    );
    assert!(AbiFamily::for_target("mips-unknown-linux").is_none());
    // size_t is 64-bit on every family we claim.
    for family in [AbiFamily::SysVAmd64, AbiFamily::Aapcs64, AbiFamily::Win64] {
        assert_eq!(family.size_t().layout().unwrap().size, 8);
    }
}

#[test]
fn link_attribute_errors_are_reported_with_the_right_code() {
    // Errors carry the code the driver maps to a diagnostic.
    let diag = nexa_ffi::InteropDiagnostic::new(E_INTEROP_LINK, "missing `name`")
        .with_item("extern block");
    assert_eq!(diag.code, E_INTEROP_LINK);
    assert_eq!(diag.item.as_deref(), Some("extern block"));
}
