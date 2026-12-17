//! Round-trip: NIDL → C header → NIDL.
//!
//! The generated header is the *only* input to the importer, so this test
//! proves the C ABI carries enough information to reconstruct the contract's
//! function shapes. Names are expected to change (the C ABI lowercases and
//! prefixes them); symbols, parameter lists, ownership classes, and status
//! codes must survive.

use nexa_cbind::PackageHint;
use nexa_nidl::ast::TypeKind;
use nexa_nidl::codegen::{Options, Target};

const CONTRACT: &str = include_str!("../../../examples/interop/mathkit/mathkit.nidl");

fn header() -> String {
    let loaded = nexa_nidl::load(CONTRACT, "mathkit.nidl");
    assert!(
        loaded
            .diagnostics
            .iter()
            .all(|d| d.severity != nexa_nidl::ast::Severity::Error),
        "contract has errors: {:?}",
        loaded.diagnostics
    );
    let plan = nexa_nidl::plan(&loaded.contract);
    let (files, _) = nexa_nidl::codegen::generate(
        Target::CHeader,
        &loaded.contract,
        &plan,
        &Options::default(),
    );
    files
        .iter()
        .find(|f| f.name.ends_with(".h"))
        .expect("header generated")
        .contents
        .clone()
}

#[test]
fn header_imports_back_to_equivalent_function_shapes() {
    let original = nexa_nidl::load(CONTRACT, "mathkit.nidl");
    let header = header();
    let hint = PackageHint {
        namespace: "mk".into(),
        name: "mathkit".into(),
        version: "1.0.0".into(),
        link: None,
    };
    let imported = nexa_cbind::import_header(&header, &hint);
    assert!(
        imported.is_ok(),
        "imported contract does not validate: {:?}\n{}",
        imported.diagnostics,
        imported.source
    );

    let orig_plan = nexa_nidl::plan(&original.contract);
    let imp_plan = nexa_nidl::plan(&imported.contract);

    // Symbols are the stable identity across the C boundary.
    let orig_symbols: Vec<&str> = orig_plan
        .functions
        .iter()
        .filter(|f| !f.is_async && !f.has_callbacks)
        .map(|f| f.symbol.as_str())
        .collect();
    for symbol in orig_symbols {
        let f = imp_plan
            .functions
            .iter()
            .find(|f| f.symbol == symbol)
            .unwrap_or_else(|| panic!("symbol `{symbol}` missing after round-trip"));

        // Parameter C types must match, including the `status_out` splitting.
        let o = orig_plan
            .functions
            .iter()
            .find(|x| x.symbol == symbol)
            .unwrap();
        let oc: Vec<String> = o.c_params.iter().map(|p| p.ty.c_spelling()).collect();
        let ic: Vec<String> = f.c_params.iter().map(|p| p.ty.c_spelling()).collect();
        assert_eq!(oc, ic, "C parameter list changed for `{symbol}`");
        assert_eq!(
            o.c_ret.c_spelling(),
            f.c_ret.c_spelling(),
            "C return type changed for `{symbol}`"
        );
        assert_eq!(
            o.status.is_some(),
            f.status.is_some(),
            "status lowering changed for `{symbol}`"
        );
        assert_eq!(
            o.status_out.is_some(),
            f.status_out.is_some(),
            "status_out lowering changed for `{symbol}`"
        );
    }

    // Records and their C layout must survive.
    for rec in &orig_plan.records {
        let back = imp_plan
            .records
            .iter()
            .find(|r| r.c_name == rec.c_name)
            .unwrap_or_else(|| panic!("record `{}` missing", rec.c_name));
        assert_eq!(back.layout, rec.layout, "layout drifted for `{}`", rec.name);
    }

    // Error enums survive with their numeric values.
    for e in &orig_plan.enums {
        let back = imp_plan
            .enums
            .iter()
            .find(|x| x.variants.len() == e.variants.len())
            .expect("enum imported");
        let orig: Vec<i64> = e.variants.iter().map(|v| v.1).collect();
        let got: Vec<i64> = back.variants.iter().map(|v| v.1).collect();
        assert_eq!(orig, got, "enum values drifted for `{}`", e.name);
    }

    // The importer must report at least one skip (the trampoline) rather than
    // silently dropping it.
    assert!(
        imported
            .skipped
            .iter()
            .any(|s| s.declaration.contains("trampoline")),
        "trampoline should be reported as skipped"
    );
    assert!(matches!(
        imported.contract.interfaces[0].functions[0].ret.kind,
        TypeKind::Result(_, _)
    ));
}
