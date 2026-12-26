//! NFR-MNT-03 diagnostic-contract gate (Phase 12E, `PHASE_12_PLAN.md` §5.4 item 3).
//!
//! The plan requires 12E-1 to produce evidence that the diagnostics format
//! meets NFR-MNT-03. Before this file there was no mechanical check: individual
//! suites assert *which* code fires, but nothing asserted that every emitted
//! diagnostic carries the fields the contract requires
//! (`docs/specification/ERROR_SEMANTICS.md` and
//! `docs/specification/NON_FUNCTIONAL_REQUIREMENTS.md` NFR-MNT-03):
//!
//! * a stable `E####` code;
//! * a primary source span that resolves in the `SourceMap`, stays inside the
//!   file, sits on UTF-8 scalar boundaries, and projects to 1-based
//!   line/column (`docs/compiler/SOURCE_SPANS.md`);
//! * a non-empty plain-language summary with no control characters;
//! * well-formed optional secondary labels, notes and typed fixes;
//! * a machine-readable envelope (`to_json`) that carries `file`,
//!   `start_byte`, `end_byte`, `line` and `column` — the "file, byte offset,
//!   1-based line/col" triple NFR-MNT-03 asks for. The human-readable `render`
//!   projects `line:col` only; the JSON envelope is the authoritative form.
//!
//! Each corpus entry also pins the code it is expected to produce, so the
//! corpus cannot silently stop exercising the stage it was written for.

use nexa_ast::Surface;
use nexa_diag::{Diagnostic, Diagnostics, Severity};
use nexa_parser::parse;
use nexa_sema::analyze_full;
use nexa_sema::model::SourceUnit;
use nexa_source::SourceMap;

/// `(label, source, expected code)` — one entry per diagnostic-producing stage
/// that a user can reach from source text.
const CORPUS: &[(&str, &str, &str)] = &[
    (
        "lexer: newline inside a string literal",
        "fn f() -> () { let s = \"broken\nline\" }\n",
        "E0001",
    ),
    (
        "lexer: unterminated string literal",
        "fn f() -> () { let s = \"unterminated }\n",
        "E0002",
    ),
    (
        "parser: malformed parameter list",
        "fn f( -> I32 { 1 }\n",
        "E0002",
    ),
    (
        "sema: unknown name",
        "fn g() -> I32 { unknown_name() }\n",
        "E0101",
    ),
    (
        "sema: type mismatch",
        "fn f() -> I32 { \"text\" }\n",
        "E0201",
    ),
    (
        "sema: non-exhaustive match",
        "fn f(x: Option<I32>) -> I32 { match x { Some(n) => n } }\n",
        "E0220",
    ),
    (
        "sema: borrowed payload materialized as owned",
        "fn f(borrow x: String) -> () { let y: String = x; }\n",
        "E0201",
    ),
    (
        "sema: multiple independent errors in one unit",
        "fn g() -> I32 { unknown_one() }\nfn h() -> I32 { unknown_two() }\n",
        "E0101",
    ),
];

fn codes_of(diagnostics: &Diagnostics) -> Vec<String> {
    diagnostics
        .as_slice()
        .iter()
        .map(|diagnostic| diagnostic.code.clone())
        .collect()
}

/// Collects every diagnostic a single source unit produces. Parsing stops the
/// pipeline for that unit when the parser reports errors, exactly as `nexa
/// check` does, so sema is only consulted on a clean parse.
fn diagnostics_for(source: &str, label: &str) -> (Diagnostics, SourceMap) {
    let mut sources = SourceMap::new();
    let file = sources.add_file(
        format!("diagnostic_contract_{label}.nx"),
        source.to_string(),
    );
    let parsed = parse(file, source, Surface::Mixed);
    if parsed.diagnostics.has_errors() {
        return (parsed.diagnostics, sources);
    }
    let analysis = analyze_full(
        vec![SourceUnit {
            file,
            module_path: Vec::new(),
            program: parsed.program,
        }],
        &mut sources,
        Surface::Mixed,
    );
    (analysis.diagnostics, sources)
}

/// NFR-MNT-03: `E` followed by exactly four ASCII digits.
fn assert_stable_code(diagnostic: &Diagnostic, label: &str) {
    let code = diagnostic.code.as_str();
    let digits = code.strip_prefix('E').unwrap_or("");
    assert_eq!(
        code.len(),
        5,
        "{label}: code {code:?} must be `E` plus four digits"
    );
    assert!(
        digits.len() == 4 && digits.bytes().all(|byte| byte.is_ascii_digit()),
        "{label}: code {code:?} must be `E` plus four digits"
    );
}

/// NFR-MNT-03: plain-language summary present, single-line, no control bytes.
fn assert_summary(diagnostic: &Diagnostic, label: &str) {
    let message = diagnostic.message.as_str();
    assert!(
        !message.trim().is_empty(),
        "{label}: {} has an empty summary",
        diagnostic.code
    );
    assert_eq!(
        message.trim(),
        message,
        "{label}: {} summary has leading/trailing whitespace: {message:?}",
        diagnostic.code
    );
    assert!(
        !message.chars().any(char::is_control),
        "{label}: {} summary contains a control character: {message:?}",
        diagnostic.code
    );
}

/// NFR-MNT-03 + `SOURCE_SPANS.md`: the primary span must resolve, stay inside
/// the file, land on UTF-8 scalar boundaries and project to 1-based line/column.
fn assert_primary_span(diagnostic: &Diagnostic, sources: &SourceMap, label: &str) {
    let span = diagnostic.primary_span.unwrap_or_else(|| {
        panic!(
            "{label}: {} from stage {:?} has no primary span; source-level diagnostics must carry one",
            diagnostic.code, diagnostic.stage
        )
    });
    let file = sources.get(span.file).unwrap_or_else(|| {
        panic!(
            "{label}: {} points at FileId {:?}, which is not in the SourceMap",
            diagnostic.code, span.file
        )
    });
    assert!(
        span.start.0 <= span.end.0,
        "{label}: {} span start {} is after end {}",
        diagnostic.code,
        span.start.0,
        span.end.0
    );
    assert!(
        span.end.0 <= file.len(),
        "{label}: {} span end {} is past the end of the file ({})",
        diagnostic.code,
        span.end.0,
        file.len()
    );
    let text = file.text();
    for offset in [span.start.0, span.end.0] {
        assert!(
            text.is_char_boundary(offset as usize),
            "{label}: {} span offset {offset} is not a UTF-8 scalar boundary",
            diagnostic.code
        );
    }
    let position = sources.line_column(span).unwrap_or_else(|| {
        panic!(
            "{label}: {} span failed to project to line/column",
            diagnostic.code
        )
    });
    assert!(
        position.line >= 1 && position.column >= 1,
        "{label}: {} project to non-1-based position {}:{}",
        diagnostic.code,
        position.line,
        position.column
    );
}

/// Secondary labels and typed fixes are optional, but when present they must be
/// as well-formed as the primary span.
fn assert_labels_notes_and_fixes(diagnostic: &Diagnostic, sources: &SourceMap, label: &str) {
    for secondary in &diagnostic.secondary_labels {
        assert!(
            sources.get(secondary.span.file).is_some(),
            "{label}: {} secondary label points at an unknown file",
            diagnostic.code
        );
        assert!(
            !secondary.message.trim().is_empty(),
            "{label}: {} secondary label has an empty message",
            diagnostic.code
        );
        assert!(
            sources.line_column(secondary.span).is_some(),
            "{label}: {} secondary label span failed to project",
            diagnostic.code
        );
    }
    for note in &diagnostic.notes {
        assert!(
            !note.trim().is_empty(),
            "{label}: {} carries an empty note",
            diagnostic.code
        );
        assert!(
            !note.chars().any(char::is_control),
            "{label}: {} note contains a control character",
            diagnostic.code
        );
    }
    for fix in &diagnostic.fixes {
        assert!(
            !fix.id.trim().is_empty() && !fix.summary.trim().is_empty(),
            "{label}: {} fix is missing an id or summary",
            diagnostic.code
        );
        assert!(
            sources.get(fix.span.file).is_some(),
            "{label}: {} fix span points at an unknown file",
            diagnostic.code
        );
        assert!(
            fix.span.start.0 <= fix.span.end.0,
            "{label}: {} fix span is inverted",
            diagnostic.code
        );
    }
}

/// NFR-MNT-03: the machine envelope carries file + byte offsets + line/column,
/// and the human render carries the stable code and a `line:column` projection.
fn assert_rendered_and_json_envelopes(diagnostic: &Diagnostic, sources: &SourceMap, label: &str) {
    let rendered = diagnostic.render(sources);
    assert!(
        rendered.contains(&diagnostic.code),
        "{label}: rendered form omits the stable code: {rendered}"
    );
    assert!(
        rendered.contains(&diagnostic.message),
        "{label}: rendered form omits the summary: {rendered}"
    );
    let span = diagnostic
        .primary_span
        .expect("primary span checked before envelope assertions");
    let position = sources
        .line_column(span)
        .expect("line/column projection checked before envelope assertions");
    assert!(
        rendered.contains(&format!("{}:{}", position.line, position.column)),
        "{label}: rendered form omits the 1-based line:column projection: {rendered}"
    );

    let json = diagnostic.to_json(sources);
    for field in [
        "\"file\":",
        "\"start_byte\":",
        "\"end_byte\":",
        "\"line\":",
        "\"column\":",
    ] {
        assert!(
            json.contains(field),
            "{label}: JSON envelope omits {field}: {json}"
        );
    }
    assert!(
        json.contains(&format!("\"start_byte\":{}", span.start.0)),
        "{label}: JSON envelope byte offset does not match the span: {json}"
    );
}

#[test]
fn every_corpus_diagnostic_satisfies_the_nfr_mnt_03_contract() {
    let mut checked = 0usize;
    for (label, source, expected_code) in CORPUS {
        let (diagnostics, sources) = diagnostics_for(source, label);
        assert!(
            !diagnostics.as_slice().is_empty(),
            "{label}: corpus entry produced no diagnostics; the corpus entry is stale"
        );
        assert!(
            codes_of(&diagnostics)
                .iter()
                .any(|code| code == expected_code),
            "{label}: expected {expected_code}, got {:?}",
            codes_of(&diagnostics)
        );
        for diagnostic in diagnostics.as_slice() {
            assert_stable_code(diagnostic, label);
            assert_summary(diagnostic, label);
            assert_primary_span(diagnostic, &sources, label);
            assert_labels_notes_and_fixes(diagnostic, &sources, label);
            assert_rendered_and_json_envelopes(diagnostic, &sources, label);
            if diagnostic.severity == Severity::Error {
                checked += 1;
            }
        }
    }
    assert!(
        checked >= CORPUS.len(),
        "expected at least one error diagnostic per corpus entry, checked {checked}"
    );
}

/// `ERROR_SEMANTICS.md`: diagnostics are deterministic for identical input, so
/// the contract above cannot be satisfied by luck on a single run.
#[test]
fn diagnostic_contract_evidence_is_deterministic_across_runs() {
    for (label, source, _) in CORPUS {
        let (first, first_sources) = diagnostics_for(source, label);
        let (second, _) = diagnostics_for(source, label);
        assert_eq!(
            codes_of(&first),
            codes_of(&second),
            "{label}: diagnostic codes are not deterministic"
        );
        assert_eq!(
            first
                .as_slice()
                .iter()
                .map(|diagnostic| diagnostic.to_json(&first_sources))
                .collect::<Vec<_>>(),
            second
                .as_slice()
                .iter()
                .map(|diagnostic| diagnostic.to_json(&first_sources))
                .collect::<Vec<_>>(),
            "{label}: diagnostic envelopes are not deterministic"
        );
    }
}
