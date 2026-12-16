# Nexa Frontend Design — Phase 03

**Status:** Implemented frontend foundation, Core-2027 syntax scope

## Boundaries and dependency direction

The frontend is a one-way workspace:

```text
nexa-source → nexa-diag
           → nexa-token → nexa-lexer
nexa-ast   → nexa-parser → nexa-format
                         → nexa (CLI)
```

- `nexa-source` owns file identities, original UTF-8 text, byte spans, and line/scalar-column mapping.
- `nexa-token` owns token kinds, exact lexemes, and retained leading trivia.
- `nexa-lexer` owns maximal-munch tokenization and lexical diagnostics.
- `nexa-ast` owns the surface-neutral, span-bearing syntax tree and explicit recovery nodes.
- `nexa-parser` owns Compact/Pro mode checks, recursive-descent declarations, Pratt expressions, and bounded recovery.
- `nexa-diag` owns the stable schema-v1 diagnostic envelope and renderers.
- `nexa-format` owns canonical AST printing; it refuses recovered trees.
- `nexa` is only a small inspection CLI (`tokens`, `parse`, `fmt`). No later semantic or runtime crate is imported by the frontend.

The AST has no runtime or backend dependency. Every expression, statement, block, type, pattern, item, field, and variant has a source span; nodes allocated by the parser have a monotonic `NodeId` local to one parse. The `Lexed` token stream is the lossless syntax boundary before AST lowering: exact token spellings, byte spans, and leading whitespace/comment trivia are retained, and the parser performs no source-to-source preprocessing. A green CST arena and comment-preserving formatter are intentionally deferred; the canonical AST printer rejects recovered trees and is not a lossless rewrite tool.

## Source and diagnostics

Spans are half-open byte ranges in the original file. Line numbers and columns are one-based. Columns count Unicode scalar values, not UTF-8 bytes and not terminal display cells. Byte offsets are the stable machine-facing coordinate; line/scalar-column is only a human-facing projection. CRLF and lone CR line endings retain their original bytes while beginning one new logical line.

Frontend diagnostics use stable E0001/E0002 lexical/syntax codes, schema version 1, source stage, primary span, and optional labels/notes/fixes. Invalid UTF-8 is handled through `lex_bytes`; it produces error tokens and never indexes malformed input as a Rust string.

## Lexer contract

The lexer emits `NEWLINE` tokens, skips ordinary whitespace, and retains comments as leading trivia. Nested block comments are supported. Operators are checked longest-first, including `..=` before `..` and `||` before `|`. Literal tokens retain raw spellings so a later typed phase can interpret suffixes without losing source text. Unicode identifier acceptance uses vendored `unicode-ident` 1.0.12 XID tables generated from Unicode 15.1 plus `_` continuation and explicitly rejects bidi controls. Vendored Unicode 15.1 NFC normalization detects non-normalized spellings and emits an exact T1 replacement fix; confusable/security lint remains semantic-tooling work.

A number, string, character, byte string, escape, comment, and invalid byte sequence is total: malformed input yields a diagnostic and an `ERROR` token or a bounded recovery position. No lexer path assumes a delimiter exists.

## Parser architecture

Declarations use recursive descent. Expressions use a precedence ladder with right-associative assignment and left-associative binary operators. Comparison and range chaining are diagnosed as non-associative. Type/path parsing is shared across both surfaces; the parser splits a lexer `>>` token only while closing nested generic argument lists, so shift expressions retain their normal meaning elsewhere.

`Surface::Compact` enables local annotation omission, expression-bodied functions, and newline statement separators. `Surface::Pro` requires explicit function result types, local binding types, semicolons for non-tail statements, braced bodies, and closure parameter types. Ownership modes remain shared: omitted mode means `borrow`; `borrow` is contextual and therefore remains an identifier token. `Surface::Mixed` accepts the shared grammar plus Compact conveniences.

Recovery synchronizes at declaration/statement/list boundaries (`NEWLINE`, `;`, `,`, `}`, and EOF), always advances when a production makes no progress, and inserts `ItemKind::Error`, `StmtKind::Error`, `ExprKind::Error`, `PatternKind::Error`, or `TypeKind::Error` as appropriate. `Program::recovered` is a hard validity bit. The formatter refuses such trees, and later compilation must refuse artifact emission.

## Normative Phase-03 correction

The Phase 02 EBNF production for `generic_param` was defective:

```ebnf
generic_param = NAME, { "+", path } ;
```

The same Phase 02 documents and all generic examples use `T: Bound`, and the type-system contract describes `T: Copy`. Phase 03 therefore records and applies this explicit correction in both grammar files:

```ebnf
generic_param = NAME, [ ":", path, { "+", path } ] ;
```

This is not a new semantic feature: it restores the already specified generic-bound notation. A colon is required before the first bound; `+` continues the existing conjunctive bound list. The parser also accepts the older colon-less form only where the grammar's `+ path` form is unambiguous, preserving compatibility with the original token production without changing trait semantics.

The Phase 02 async fixture uses `async move { ... }`, although the original EBNF only wrote `async block`. Phase 03 records the explicit syntax correction in both grammar files and preserves the move bit in `ExprKind::Async`; this is the existing ADR-0004 closure-capture distinction, not a new runtime feature.

The Phase 02 positive fixtures also use Compact's expression-oriented one-line form such as `while condition { ... } value` and `if condition { ... } value` without an intervening newline or semicolon. The prose newline rule did not describe that fixture spelling. Phase 03 makes this explicit: after a closed control-flow/block expression, Compact may infer a statement boundary before a token that starts a new expression; ordinary binary, call, field, and postfix continuations are parsed first and are not split. Pro remains semicolon-based. This is a documented grammar clarification for the existing fixtures, not an implicit acceptance of arbitrary adjacent expressions.

Compact's original `impl_decl` production also reused top-level `item`, which would silently suggest nested structs/modules/imports. Phase 03 corrects it to the intended associated `impl_item` set: functions and constants, with member attributes/visibility retained structurally.

## Deliberate scope boundary

This phase parses syntax only. Name resolution, type checking, ownership/borrow checking, exhaustiveness, attribute validation, profile gating, module file resolution, and semantic validation remain later phases. Parsing a syntactically valid `async`, `unsafe`, raw pointer, or FFI construct does not claim Core profile support or safety.
