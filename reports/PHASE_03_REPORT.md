# Phase 03 Report — Lexer, Parser, AST & Compiler Frontend Foundation

- **Date:** 2026-12-16
- **Branch:** `arena/519dbffb-nexa`
- **Base commit:** `39cef886feea84789965d42b86418a69ebcafc54`
- **Status:** Complete with documented validation qualification.

## 1. Handoff inputs and repository audit

Read before implementation: `project.md`; both Phase 01 and Phase 02 reports; the Phase 01 master/compiler/build/agent architecture documents; the Phase 02 language, Compact/Pro, grammar, type, memory, module, error, concurrency, conformance and standard-library specifications; and the accepted ADRs affecting syntax/frontend, ownership, diagnostics, agent recovery, concurrency, and Rust provisioning (`ADR-0001`–`0007`, `ADR-0009`–`0011`, `ADR-0013`, `ADR-0015`).

The branch was clean and contained documentation, examples, experiments and no compiler source, Cargo workspace, lexer, parser, AST, test suite, or conformance runner. The Phase 02 report accurately stated that no implementation existed. The pinned `rust-toolchain.toml` requests Rust 1.100.1; the sandbox initially had no Rust binary. For local validation in this phase, an Arena-provided offline Rust 1.97.0 toolchain package was used from outside the repository; no toolchain artifact is committed. The implementation keeps the repository pin unchanged and CI remains authoritative for Rust 1.100.1.

## 2. Specification reconciliation

One actual Phase 02 grammar defect was found before completing generic parsing. Both EBNF files wrote `generic_param = NAME, { "+", path }`, while the same specification, type-system document, and all generic examples use `T: Copy`. This phase documents the correction in `docs/compiler/FRONTEND_DESIGN.md`, `docs/specification/GRAMMAR_COMPACT.ebnf`, and `docs/specification/GRAMMAR_PRO.ebnf`, and implements `NAME [":" path {"+" path}]`. This restores the already intended notation; it does not add a new semantic feature. The Async-2027 fixture also exposed a small grammar omission: it uses `async move { ... }` while the original production only listed `async block`. The grammar and AST now preserve the optional `move` capture bit, with semantic capture checking deferred to the ownership phase. Finally, Compact's `impl_decl` used `{ item }` even though the intended AST/spec supports only associated functions and constants; it now matches Pro's explicit `impl_item` production.

No other language semantic redesign was made. Async, unsafe, raw pointers, FFI, ownership, traits, and modules are parsed as syntax but are not claimed to be semantically validated or executable by this phase.

## 3. Implemented deliverables

### Workspace/crates

- `nexa-source`: `FileId`, UTF-8 source files, byte spans, CR/LF line indexes, Unicode-scalar columns, and multi-file `SourceMap`.
- `nexa-diag`: schema-v1 diagnostics, stable stage/severity/code fields, labels, notes, repair-tier fixes, deterministic text and JSON rendering.
- `nexa-token`: complete Core token kinds, exact lexemes, and leading whitespace/comment trivia.
- `nexa-lexer`: maximal-munch operators, Unicode 15.1 XID/NFC identifiers, keywords, numeric/string/char/byte literals, nested comments, NEWLINE handling, invalid UTF-8 entry point, and total malformed-input behavior.
- `nexa-ast`: span-bearing surface-neutral AST with explicit node kinds, node IDs, error nodes, traversal-friendly vectors, and validity invariants.
- `nexa-parser`: shared recursive-descent declaration/type/pattern parser plus Pratt expression parser with explicit Compact/Pro checks and recovery.
- `nexa-format`: conservative canonical AST printer which refuses recovered trees.
- `nexa`: token/AST/format inspection CLI.

### Documentation

- `docs/compiler/FRONTEND_DESIGN.md`
- `docs/compiler/AST_SPEC.md`
- `docs/compiler/SOURCE_SPANS.md`

## 4. Verification

The frontend tests cover source UTF-8/CRLF mapping, stable diagnostics, keyword aliases, maximal munch, Unicode literals/identifiers, nested comments, malformed numbers/strings, invalid bytes, arbitrary-byte lexer totality, expression precedence, Compact expression bodies/newline separators, Pro explicit declarations/tail expressions, declarations/structs/enums/traits/impls/modules/imports, generic nested closers, patterns, loops/control flow, parser recovery, and formatter output. Fixture/golden tests are expanded before this report is finalized.

Checks run with the sandbox offline Rust 1.97.0 toolchain:

- `PATH=/tmp/arena-rust-installed/prefix/bin:$PATH cargo check --workspace` — passed.
- `PATH=/tmp/arena-rust-installed/prefix/bin:$PATH cargo test --workspace --lib --tests` — passed: all unit and integration tests passed (source 3, diagnostics 1, formatter 4, lexer 7, parser unit 8, parser integration 7, token 1, AST 1, CLI 0, vendored `tinyvec` 7, Unicode-ident table 0, Unicode-normalization 13).
- `PATH=/tmp/arena-rust-installed/prefix/bin:$PATH cargo fmt --all -- --check` — passed.
- `PATH=/tmp/arena-rust-installed/prefix/bin:$PATH cargo clippy --workspace --all-targets -- -D warnings` — passed.
- `git diff --check` and `git diff --cached --check` — passed.
- CLI mixed-surface parsing — passed for `examples/language/async_examples.nx`, `valid_core.nx`, and both `examples/language/modules/src/{main,math}.nx` fixtures.

Final results and the Rust-version qualification are recorded below. The final workspace rerun also includes the Compact trait-member separator regression.

## 5. Known scope and risks

- This is a syntax frontend, not name resolution, type checking, ownership checking, HIR/MIR lowering, or code generation. Parsing a construct does not claim Core/Async/Interop profile support.
- Rust 1.100.1 could not be installed from the sandbox's permitted network in this session; local validation uses an uncommitted compatible Rust 1.97.0 toolchain. GitHub CI's pinned 1.100.1 gate is required before declaring toolchain conformance.
- Unicode identifier acceptance uses vendored Unicode 15.1 XID tables and rejects bidi controls; vendored Unicode 15.1 NFC normalization emits an exact T1 replacement fix for non-normalized spellings. Confusable/security lint remains later semantic tooling.
- The lossless token/trivia stream is retained before AST parsing, but the current AST printer does not preserve comments and there is no public green-CST arena yet. It is a canonical AST printer, not a lossless formatter.

## 6. Final acceptance and handoff

- **Phase 03 status:** Complete for the implemented syntax-front-end scope; the checks above pass under the available Rust 1.97.0 toolchain.
- **Phase 04 unblocked:** Yes, conditionally. The AST, spans, diagnostics, and parser contracts are ready for semantic consumers. Before relying on the result as a release gate, CI must verify the pinned Rust 1.100.1 toolchain and reviewers should accept the documented Unicode normalization and lossless-formatting boundaries. Phase 04 was not started in this phase.
- **Final commit:** not created in this session; the working tree remains available for review.
