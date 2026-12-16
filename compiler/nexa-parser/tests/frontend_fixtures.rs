use std::fs;
use std::path::Path;

use nexa_ast::{ExprKind, FunctionBody, ItemKind, Surface, TypeKind};
use nexa_lexer::{lex, lex_bytes};
use nexa_parser::{parse, parse_lexed};
use nexa_source::{FileId, SourceMap};
use nexa_token::TokenKind;

#[test]
fn phase_two_positive_fixtures_are_syntactically_valid() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/language");
    let files = [
        "async_examples.nx",
        "equivalence.nx",
        "errors.nx",
        "ffi_examples.nx",
        "hello_compact.nx",
        "hello_pro.nx",
        "ownership.nx",
        "valid_core.nx",
        "modules/src/main.nx",
        "modules/src/math.nx",
    ];
    for relative in files {
        let path = root.join(relative);
        let source = fs::read_to_string(&path).expect("fixture");
        let result = parse(FileId(0), &source, Surface::Mixed);
        assert!(
            !result.diagnostics.has_errors(),
            "{relative}: {:?}",
            result.diagnostics.as_slice()
        );
        assert!(!result.program.recovered, "{relative}: recovered AST");
    }
}

#[test]
fn token_golden_preserves_kinds_spans_and_spelling() {
    let source = include_str!("fixtures/token_golden.nx");
    let result = lex(FileId(0), source);
    assert!(
        result.diagnostics.is_empty(),
        "{:?}",
        result.diagnostics.as_slice()
    );
    let golden = result
        .tokens
        .iter()
        .map(|token| {
            format!(
                "{} {}..{} {:?}",
                token.kind.name(),
                token.span.start.0,
                token.span.end.0,
                token.text
            )
        })
        .collect::<Vec<_>>();
    assert_eq!(
        golden,
        vec![
            "NEWLINE 18..19 \"\\n\"",
            "fn 19..21 \"fn\"",
            "NAME 22..24 \"λ\"",
            "( 24..25 \"(\"",
            "NAME 25..26 \"x\"",
            ": 26..27 \":\"",
            "NAME 28..31 \"I32\"",
            ") 31..32 \")\"",
            "-> 33..35 \"->\"",
            "NAME 36..39 \"I32\"",
            "{ 40..41 \"{\"",
            "NAME 42..43 \"x\"",
            "+ 44..45 \"+\"",
            "INT 46..47 \"1\"",
            "..= 47..50 \"..=\"",
            "INT 50..51 \"2\"",
            "} 52..53 \"}\"",
            "NEWLINE 53..54 \"\\n\"",
            "EOF 54..54 \"\"",
        ]
    );
}

#[test]
fn parser_golden_covers_declarations_precedence_and_recovery_shape() {
    let source = "struct Pair<T> { left: T, right: T }\nfn value<T: Copy>(borrow pair: Pair<T>) -> T { pair.left }";
    let result = parse(FileId(7), source, Surface::Pro);
    assert!(
        !result.diagnostics.has_errors(),
        "{:?}",
        result.diagnostics.as_slice()
    );
    assert_eq!(result.program.items.len(), 2);
    let ItemKind::Function(function) = &result.program.items[1].kind else {
        panic!("function")
    };
    assert_eq!(function.params[0].mode, nexa_ast::ParamMode::Borrow);
    let FunctionBody::Block(block) = function.body.as_ref().expect("body") else {
        panic!("block")
    };
    let tail = block.tail.as_ref().expect("tail");
    assert!(matches!(tail.kind, ExprKind::Field { .. }));
    assert!(matches!(function.params[0].ty.kind, TypeKind::Path(_)));
    assert!(tail.span.start.0 >= result.program.items[1].span.start.0);
    assert!(tail.span.end.0 <= result.program.items[1].span.end.0);

    let broken = parse(
        FileId(7),
        "fn broken(a: I32 { let x = ; if x {",
        Surface::Compact,
    );
    assert!(broken.program.recovered);
    assert!(broken.diagnostics.has_errors());
    assert!(
        broken
            .diagnostics
            .iter()
            .all(|diagnostic| diagnostic.primary_span.is_some())
    );
}

#[test]
fn unicode_source_location_is_stable_for_diagnostics() {
    let mut sources = SourceMap::new();
    let file = sources.add_file("unicode.nx", "fn λ() {\n  let 🙂 = 1\n}");
    let result = parse(
        file,
        sources.get(file).expect("file").text(),
        Surface::Compact,
    );
    assert!(!result.diagnostics.is_empty());
    for diagnostic in result.diagnostics.as_slice() {
        let span = diagnostic.primary_span.expect("frontend span");
        let position = sources.line_column(span).expect("location");
        assert!(position.line >= 1);
        assert!(position.column >= 1);
    }
}

#[test]
fn lexer_and_parser_are_total_for_deterministic_fuzz_inputs() {
    for seed in 0u32..512 {
        let mut bytes = Vec::with_capacity(12);
        let mut value = seed.wrapping_mul(747796405).wrapping_add(2891336453);
        for _ in 0..12 {
            value ^= value >> 16;
            value = value.wrapping_mul(2246822519);
            bytes.push((value >> 24) as u8);
        }
        let lexed = lex_bytes(FileId(seed), &bytes);
        let _parsed = parse_lexed(FileId(seed), bytes.len() as u32, Surface::Mixed, lexed);
    }
}

#[test]
fn reserved_and_malformed_syntax_is_not_silently_accepted() {
    for source in [
        "fn f() { let x = 1",
        "fn f() -> I32 { return @ }
",
        "fn f<T:>(x: T) -> T { x }",
        "/* unterminated",
        "fn f() -> I32 { x < 2 < 3 }",
    ] {
        let result = parse(FileId(0), source, Surface::Mixed);
        assert!(
            result.diagnostics.has_errors(),
            "accepted malformed source: {source:?}"
        );
    }
}

#[test]
fn operator_tokens_remain_distinct_from_zero_parameter_closure() {
    let closure = lex(FileId(0), "| | 1");
    assert_eq!(closure.tokens[0].kind, TokenKind::Pipe);
    assert_eq!(closure.tokens[1].kind, TokenKind::Pipe);
    let logical = lex(FileId(0), "a || b");
    assert!(logical.diagnostics.is_empty());
    assert_eq!(logical.tokens[1].kind, TokenKind::OrOr);
}
