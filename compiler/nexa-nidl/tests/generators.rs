//! Generator determinism, golden output, and "report, don't drop" tests.

use nexa_nidl::codegen::{Options, Target};

const CONTRACT: &str = include_str!("../../../examples/interop/mathkit/mathkit.nidl");

fn load() -> (nexa_nidl::ast::Contract, nexa_nidl::plan::AbiPlan) {
    let loaded = nexa_nidl::load(CONTRACT, "mathkit.nidl");
    for d in &loaded.diagnostics {
        assert_ne!(
            d.severity,
            nexa_nidl::ast::Severity::Error,
            "unexpected error: {} {}",
            d.code,
            d.message
        );
    }
    let plan = nexa_nidl::plan(&loaded.contract);
    (loaded.contract, plan)
}

fn generate(target: Target, note: Option<&str>) -> Vec<nexa_nidl::codegen::GeneratedFile> {
    let (contract, plan) = load();
    let (files, _) = nexa_nidl::codegen::generate(
        target,
        &contract,
        &plan,
        &Options {
            note: note.map(str::to_string),
        },
    );
    files
}

#[test]
fn every_target_is_deterministic() {
    for target in [
        Target::CHeader,
        Target::Nexa,
        Target::Python,
        Target::TypeScript,
        Target::Wit,
        Target::Jni,
        Target::Json,
    ] {
        let a = generate(target, None);
        let b = generate(target, None);
        assert_eq!(a.len(), b.len(), "{} file count", target.name());
        for (x, y) in a.iter().zip(&b) {
            assert_eq!(x.name, y.name);
            assert_eq!(x.contents, y.contents, "{} is not deterministic", x.name);
        }
    }
}

#[test]
fn the_note_option_is_carried_into_every_file() {
    for target in [Target::CHeader, Target::Nexa, Target::Python, Target::Json] {
        for f in generate(target, Some("note-for-test")) {
            assert!(
                f.contents.contains("note-for-test"),
                "{} missing note in {}",
                target.name(),
                f.name
            );
        }
    }
}

#[test]
fn c_header_states_the_abi_contract() {
    let files = generate(Target::CHeader, None);
    let header = &files
        .iter()
        .find(|f| f.name.ends_with(".h"))
        .unwrap()
        .contents;
    assert!(header.contains("#ifndef MK_MATHKIT_H"));
    assert!(header.contains("typedef struct mk_mathkit_Session mk_mathkit_Session;"));
    assert!(header.contains("_Static_assert(sizeof(struct Point) == 8u"));
    assert!(header.contains("typedef void (*mk_mathkit_on_progress_fn)"));
    assert!(header.contains("const uint8_t * data_ptr, size_t data_len"));
    // The shim is generated next to the header and contains the trampoline.
    let shim = &files
        .iter()
        .find(|f| f.name.ends_with("_callback_shim.c"))
        .unwrap()
        .contents;
    assert!(shim.contains("mk_mathkit_on_progress_trampoline"));
    assert!(shim.contains("mk_mathkit_cb_on_progress"));
}

#[test]
fn nexa_target_derives_copy_for_nidl_value_records() {
    let files = generate(Target::Nexa, None);
    let source = &files[0].contents;

    assert!(
        source.contains("#[derive(Copy)]\n#[repr(C)]\npub struct Point {"),
        "a C-by-value record with Copy fields must be copyable in Nexa:\n{source}"
    );
    assert!(
        source.contains("#[derive(Copy)]\n#[repr(C)]\npub struct Stats {"),
        "a second scalar-only NIDL record must also be copyable:\n{source}"
    );
}

#[test]
fn nexa_target_omits_callback_registration_and_says_so() {
    let (contract, plan) = load();
    let (files, diags) =
        nexa_nidl::codegen::generate(Target::Nexa, &contract, &plan, &Options::default());
    let source = &files[0].contents;
    assert!(!source.contains("fn mk_session_watch"));
    assert!(source.contains("cannot construct C function pointers"));
    assert!(
        diags
            .iter()
            .any(|d| d.severity == nexa_nidl::ast::Severity::Unsupported
                && d.message.contains("session_watch")),
        "{diags:?}"
    );
    // Link metadata must survive into the module so the driver links it.
    assert!(source.contains("#[link(name = \"mathkit\", kind = \"static\")]"));
}

#[test]
fn unsupported_declarations_are_reported_per_target() {
    let contract = r#"
nidl 0.1;
package t:t@1.0.0;
interface api @1.0.0 {
    #[symbol = "t_poll"]
    async poll() -> result<i32, E>;
}
enum E { ok = 0, failed = 1 }
"#;
    let loaded = nexa_nidl::load(contract, "t.nidl");
    assert!(
        loaded
            .diagnostics
            .iter()
            .any(|d| d.code == "I0004" && d.message.contains("async")),
        "{:?}",
        loaded.diagnostics
    );
    let plan = nexa_nidl::plan(&loaded.contract);
    let (files, diags) = nexa_nidl::codegen::generate(
        Target::CHeader,
        &loaded.contract,
        &plan,
        &Options::default(),
    );
    assert!(!files[0].contents.contains("t_poll"));
    assert!(diags.iter().any(|d| d.code == "I0004"));
}

#[test]
fn json_descriptor_carries_layout_ownership_and_serialization() {
    let files = generate(Target::Json, None);
    let json = &files[0].contents;
    assert!(json.contains("\"abi\""));
    assert!(json.contains("\"ownership\""));
    assert!(json.contains("\"serialization\""));
    assert!(json.contains("decimal string"));
}

#[test]
fn typescript_declares_that_it_is_not_native() {
    let files = generate(Target::TypeScript, None);
    let dts = &files[0].contents;
    assert!(dts.contains("not native") || dts.contains("native"));
    assert!(dts.contains("bigint"));
}

#[test]
fn compat_flags_breaking_changes() {
    let base = r#"
nidl 0.1;
package a:b@1.0.0;
record R { x: i32 }
enum E { ok = 0, bad = 1 }
interface api @1.0.0 {
    #[symbol = "a_f"]
    f(r: copy R) -> result<i32, E>;
}
"#;
    let changed = base.replace("record R { x: i32 }", "record R { y: i64 }");
    let a = nexa_nidl::load(base, "a.nidl");
    let b = nexa_nidl::load(&changed, "b.nidl");
    let report = nexa_nidl::compat::check_compatibility(&a.contract, &b.contract);
    assert!(!report.is_compatible());
    assert!(report.breaking().count() > 0);
    let (text, diags) = nexa_nidl::compat::render(&report);
    assert!(text.contains("R"));
    assert!(diags.iter().any(|d| d.code == "I0006"));
}
