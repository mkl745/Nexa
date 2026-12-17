//! Machine-readable contract descriptor with serialization rules.
//!
//! This is the artifact a service/process bridge consumes: it states the ABI,
//! the layout, the ownership qualifiers, and the exact JSON encoding used when a
//! value crosses a process boundary.

use super::{GeneratedFile, Options};
use crate::ast::{Contract, Diagnostic, TypeKind};
use crate::plan::{AbiPlan, descriptor};

/// Emits `<prefix>.contract.json`.
pub fn generate(
    plan: &AbiPlan,
    contract: &Contract,
    options: &Options,
    _diagnostics: &mut Vec<Diagnostic>,
) -> Vec<GeneratedFile> {
    // A JSON artifact must be *pure* JSON: no comment banner, no trailing
    // commas. Provenance is carried by `generated_by` inside the object.
    let mut out = String::new();
    let desc = descriptor(plan);
    let abi_json = desc.to_json();
    out.push_str(&abi_json);

    // Serialization appendix: valid JSON is not the same as a defined encoding,
    // so the rules are stated explicitly and reused by every bridge.
    let mut body = String::new();
    body.push_str("  \"serialization\": {\n");
    body.push_str("    \"version\": 1,\n");
    body.push_str("    \"encoding\": \"json\",\n");
    body.push_str("    \"rules\": {\n");
    body.push_str(
        "      \"i64\": \"decimal string (JavaScript numbers cannot hold 64-bit integers)\",\n",
    );
    body.push_str("      \"u64\": \"decimal string\",\n");
    body.push_str("      \"bytes\": \"base64 string\",\n");
    body.push_str("      \"string\": \"UTF-8 JSON string; no NUL terminator implied\",\n");
    body.push_str(
        "      \"record\": \"JSON object with every field present in declaration order\",\n",
    );
    body.push_str("      \"enum\": \"lower-case variant name as a JSON string\",\n");
    body.push_str("      \"result\": \"{\\\"ok\\\": value} or {\\\"err\\\": variant}\",\n");
    body.push_str(
        "      \"resource\": \"not serializable; service bridges pass an integer handle\",\n",
    );
    body.push_str("      \"ownership\": \"borrow/take/copy/out do not change the encoding; they decide who frees memory\"\n");
    body.push_str("    },\n");
    body.push_str("    \"services\": [");
    let services: Vec<String> = contract
        .interfaces
        .iter()
        .map(|i| {
            let fns: Vec<String> = i
                .functions
                .iter()
                .map(|f| {
                    format!(
                        "{{\"name\": \"{}\", \"encoding\": \"{}\", \"error\": \"{}\"}}",
                        f.name,
                        if f.is_async {
                            "request-response (async)"
                        } else {
                            "request-response (sync)"
                        },
                        match &f.ret.kind {
                            TypeKind::Result(_, e) => e.clone(),
                            _ => String::from("none"),
                        }
                    )
                })
                .collect();
            format!(
                "{{\"interface\": \"{}\", \"version\": \"{}\", \"functions\": [{}]}}",
                i.name,
                i.version,
                fns.join(", ")
            )
        })
        .collect();
    body.push_str(&services.join(", "));
    body.push_str("]\n  }\n}\n");

    // Splice the appendix into the descriptor object: drop its closing brace,
    // add a comma, optionally a note, then the appendix (which closes the
    // object itself).
    if let Some(pos) = out.rfind('}') {
        out.truncate(pos);
    }
    while out.ends_with('\n') || out.ends_with(' ') {
        out.pop();
    }
    out.push_str(",\n  \"generated_by\": \"nexa nidl 0.1\",\n");
    if let Some(note) = &options.note {
        out.push_str(&format!("  \"note\": {},\n", json_string(note)));
    }
    out.push_str(&body);

    vec![GeneratedFile {
        name: format!("{}.contract.json", plan.prefix),
        contents: out,
    }]
}

/// Minimal JSON string escaping for the note field.
fn json_string(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}
