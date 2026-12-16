# Phase 04 Report — Semantic Analysis, Type Checking & Ownership

- **Date:** 2026-12-16
- **Branch:** `arena/96caaa3d-nexa`
- **Base commit:** `e9631dad87a5243a1ad9f1223aae77e635da5ecf`
- **Status:** Complete for MVP scope, with documented boundaries.

## 1. Handoff inputs and repository audit

Read before implementation: `project.md`; Phase 01–03 reports; the master
prompt and phase brief; `docs/specification/` (`LANGUAGE_SPEC`,
`TYPE_SYSTEM`, `MEMORY_MODEL`, `MODULE_SYSTEM`, `CONCURRENCY_MODEL`,
`ERROR_SEMANTICS` §4/§6, `CONFORMANCE_TESTS`, both grammars,
`STANDARD_LIBRARY_SPEC`, `COMPACT_PRO_EQUIVALENCE`,
`EXP_2B_OWNERSHIP_WALKTHROUGH`); ADRs (notably ADR-0004 memory/ownership
v2, ADR-0011 concurrency, ADR-0002 dual surface); `docs/compiler/`
frontend documents; and all `examples/language/*.nx` fixtures.

Audit results: the branch contained the Phase-03 frontend (verified
compiling; baseline `cargo check --workspace` and 53 tests green before
changes). No semantic layer existed. Reported Phase-03 features (parser,
spans, diagnostics, fixtures) were re-verified by building directly on
them; no inherited blocker prevented Phase 04. The sandbox had no Rust
toolchain; an offline Rust 1.99.0 toolchain was rebuilt outside the
repository (the repository's `rust-toolchain.toml` pin is unchanged; CI
remains authoritative for the pinned version).

## 2. Specification reconciliation

No language semantics were redesigned. The following interpretations and
corrections were documented before/while implementing:

1. **Parameter modes (ADR-0004)** — omitted mode = `borrow`; `mut` =
   `mut T` view; `take` = owned. Applied in signature resolution and
   defensively at call sites (builtin signatures store raw type + mode).
2. **Omitted return types** — `fn f() = expr` infers from the body; a
   block body with no `->` is `()`; surfaces that require explicit `->`
   report `E0002` at parse time (e.g. Pro/trait signatures without `=`).
3. **Builtin error types are enums** — `IoError`, `TryFromError`,
   `JoinError`, `ChannelError` are registered as `NominalKind::Enum`
   (their type symbols were already `Enum`; the definition table disagreed,
   which broke `Result<_, IoError>` unification against builtin
   signatures). Implementation corrected to match the symbol declarations.
4. **Fixture corrections** (documented, minimal):
   - `valid_core.nx` ex.32: `let head = *values.first()?; Some(head)` —
     `first()` yields `Option<borrow I32>`; the deref is required for the
     stated `Option<I32>` return (conformance case 32 "accepts").
   - `valid_core.nx` ex.37: added the fixture-local `fn log(text: borrow
     str) -> ()` helper the `defer log(...)` examples require.
   - `valid_core.nx` ex.41 keeps `use math::sum as add;`; the `math`
     module file lives in `examples/language/modules/` (module fixture).
     Standalone analysis therefore yields exactly one `E0105`, pinned by a
     regression test; the Phase-05 conformance runner supplies the module
     context.
   - `ownership.nx`: `**shared.lock().get_mut() += 1` (double deref) per
     `EXP_2B_OWNERSHIP_WALKTHROUGH` (mutex holds a `Box`).
   - `async_examples.nx`: added the imports the fixture assumes
     (`std::filesystem as fs`, `Path`, `IoError`, `Task{,Scope}`,
     `JoinError`, `ChannelError`, `channel`, `Duration`, `sleep`), a
     fixture-local `parse_i32` stub, dropped the invalid `.await` on the
     non-async `fs::read_to_string`, replaced `producer.await?` (no
     `From<JoinError> for ChannelError` exists) with `let _ =
     producer.await;`, and annotated `producer` so the spawn output type
     is determined.
   - `equivalence.nx` EQ-4: added `enum MathError { Overflow }` and
     `fn add_checked(...) -> Result<I32, MathError>` support items, and
     wrapped the `?` results in `Ok(...)` so both surfaces return the
     declared `Result`.
5. **New diagnostic codes** (extensions recorded in `diag_codes.rs` and
   `SEMANTIC_ANALYSIS.md`): **E0403** (assignment to immutable place) and
   **E0216** (break/continue misuse).
6. **Inherited AST/spec divergences** (unchanged, as documented by Phase
   03): enum variants have no visibility, struct fields default private,
   no `&`-expression syntax, method calls parse as `Call{callee: Field}`.

Conformance note: call-arity mistakes report `E0201` and generic-argument
count mistakes report `E0213`; literal overflow reports `E0202`; `?`
requires `Result`/`Option` with `E0210` notes for missing error
conversions — matching `CONFORMANCE_TESTS.md` expectations where the
runner covers them.

## 3. Implemented deliverables

### Workspace/crates

- **`nexa-sema`** (new):
  - `symbols.rs` — stable `SymbolId`s, scopes, module tree, imports,
    visibility, shadowing, duplicate detection, lookup precedence.
  - `types.rs` — `Ty` representation, interner with canonicalization and
    reference normalization, inference variables with int/float/byte
    constraints and defaulting, `apply_mode`, `int_fits`.
  - `model.rs` — `SemanticModel` (symbols, types, defs, traits, impls,
    resolutions, expr/pattern types, function analyses, module order,
    const values).
  - `builtins.rs` — prelude, standard module tree, builtin functions,
    type/variant/trait symbols, method and associated-function tables
    (including `split_at_mut`, `String`, `Vec`, `Box`, `Shared`,
    `Mutex`/`LockGuard`, `Task`/`Sender`/`Receiver`, `Duration`, async
    helpers).
  - `resolve.rs` — item collection, import resolution (aliases, groups,
    module aliases), Kahn module ordering, signature/bound/impl/trait
    resolution, visibility (`E0112`/`E0115`), recursion (`E0214`/
    `E0215`), FFI (`E0502`), const folding inputs.
  - `check.rs` — bidirectional body checking: blocks/statements,
    expressions (calls, methods, closures, awaits, `try`, matches,
    patterns + exhaustiveness), unification/coercions, control-flow
    divergence, `E0201`/`E0202`/`E0210`/`E0212`/`E0213`/`E0215`/
    `E0216`/`E0220`/`E0403`/`E0501`/`E0601`/`W0201`.
  - `ownership.rs` — MVP move/borrow checking (E0401/E0402/E0410/E0411/
    E0412), NLL-style last-use post-pass, `is_copy`, trait satisfaction.
  - `diag_codes.rs` — centralized stable codes.
  - `lib.rs` — `analyze()` pipeline, external `mod` loader
    (`E0103`/`E0105`), `SourceUnit` API.
- **`nexa`** — new `check` subcommand (`nexa check [--surface …]
  <file.nx>`), exit code 1 on any diagnostic error.
- Workspace `Cargo.toml`/`Cargo.lock` — `nexa-sema` member/dependency.

### Documentation (required outputs)

- `docs/compiler/SEMANTIC_ANALYSIS.md`
- `docs/compiler/TYPE_CHECKER.md`
- `docs/compiler/OWNERSHIP_IMPLEMENTATION.md`
- `reports/PHASE_04_REPORT.md` (this document)

### Tests

- `compiler/nexa-sema/tests/semantic.rs` — 36 tests: inference (3),
  mismatch (3), generics (3), traits (2), module resolution (3),
  ownership (6), exhaustiveness (3), async (2), negative (3), fixture
  regressions (7: `valid_core`, `ownership`, `async`, `equivalence`,
  `errors`, `ffi`, both `hello_*`), determinism (1).
- Unit tests: `symbols` (2), `types` (3), `ownership` (1), `lib` (4).

## 4. Verification

Run with the offline sandbox Rust 1.99.0 toolchain:

- `cargo check --workspace` — passed (0 errors).
- `cargo test --workspace --lib --tests` — passed: **98 tests, 0
  failures** (nexa-sema: 10 unit + 36 semantic; frontend suites unchanged
  and green).
- `cargo fmt --all -- --check` — passed.
- `cargo clippy --workspace --all-targets -- -D warnings` — passed
  (0 errors; three style lints allowed crate-wide in `nexa-sema` with
  justifying comments: `collapsible_if`, `only_used_in_recursion`,
  `too_many_arguments`).
- `git diff --check` — passed.
- CLI: `nexa check examples/language/hello_compact.nx` →
  `check passed: 2 function(s) analyzed`, exit 0;
  `nexa check examples/language/valid_core.nx` → renders the documented
  standalone `E0105`, exit 1.
- Fixture survey: `ownership.nx`, `async_examples.nx`, `equivalence.nx`,
  `errors.nx`, `ffi_examples.nx`, `hello_compact.nx`, `hello_pro.nx`
  analyze with zero diagnostics; `valid_core.nx` yields exactly the one
  documented `E0105` (46 functions checked).

## 5. Known scope and risks

- **MVP ownership only.** No `E0405` overlapping projections, `E0421`
  pinning, `E0602`/`E0603` async-send analysis, full `E0412` view-escape
  matrix, `W0420` cycle lint, drop-order inference, or any claim of
  Rust-equivalent soundness (see `OWNERSHIP_IMPLEMENTATION.md`).
- Const evaluation is literal folding only; `E0230` is reserved.
- User nominal types display as `type#N` in diagnostics when the
  interner lacks a name table (cosmetic).
- `defer` is type-checked but execution order is a backend concern.
- The `math` module gap for standalone `valid_core` (Section 2.4) is
  pinned by test and expected to be resolved by the Phase-05 conformance
  runner's module fixture.
- Toolchain qualification is inherited from Phase 03: local validation
  uses an uncommitted offline Rust 1.99.0; CI's pinned version remains
  the release gate.

## 6. Final acceptance and handoff

- **Phase 04 status:** Complete for the MVP semantic-analysis scope
  described above; all listed checks pass.
- **Phase 05 unblocked:** Yes. Semantic diagnostics, the `check` CLI, the
  conformance-relevant code families, and the fixture corrections give the
  Phase-05 conformance runner a stable target; remaining runner work
  (52 valid / 34 invalid cases, module fixture context) belongs to
  Phase 05. Phase 05 was **not** started in this phase.
- **Final commit:** `0ad91751176567bdbb7d4b0609bb000fec5ecb1f` —
  implementation, tests, and docs; this hash line was added by a
  follow-up commit on the same branch.
