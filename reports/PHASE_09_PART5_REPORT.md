# Nexa Phase 09 Part 5 Report — UI AST-to-HIR Lowering

**Status: PARTIAL.** This step lowers the §9.3 UI forms whose component root is one element and records the Compact/Pro equivalence fixtures. V-13's conditional root requires an implicit `Fragment`, but §9.3 does not define its `σ_root` ordinal. The lowerer reports E0901 for that case rather than inventing a stable identity. The ambiguity is now recorded in §9.3.4 of `docs/ui/UI_LANGUAGE.md`. No 9A.1.5 work was started.

## 1. Scope

Implemented UI component lowering in `compiler/nexa-hir` only. Existing parsing and semantic analysis were left unchanged. The lowerer consumes `SemanticModel.components`, element resolutions, component signatures and typed expression/pattern side tables produced by 9A.1.3. Generated UI constructs use existing HIR nodes and compiler-known builtin calls; no UI-specific HIR node or runtime implementation was added.

The new fixtures mirror V-01–V-13 from `docs/ui/UI_LANGUAGE.md`, with an explicit `use std::collections::Vec;` in the HIR-test copies because the examples rely on `Vec` being in scope.

## 2. Implementation

- User components are lowered as ordinary HIR functions: hidden by-value `ui::Context` first parameter, source properties in declaration order, and `ui::Node` return type.
- State declarations lower to `ui::__state_slot` calls with declaration-order ordinals and initializer closures. Lifecycle hooks lower to the three `ui::__hook_*` builtins. Synthetic closure IDs occupy a separate high range.
- Elements lower to context-child calls using pre-order element ordinals. Property expressions are materialized in written order, then passed to the component in declaration order. Children blocks build `Vec<ui::Node>` and embeds append either one node or each node in a vector.
- Conditional and match view entries lower to ordinary HIR control flow. Keyed and unkeyed view loops lower to HIR `for` loops, with per-iteration keys, keyed contexts and an index counter for the unkeyed form.
- Iterator-item type recovery uses the checked receiver type for `Vec`, arrays and slices when sema leaves an iterator-pattern inference variable unresolved. It is shared by ordinary and UI `for` lowering; V-03 exercises `iter` and `iter_mut` inside ordinary closures.
- `ui::Context` and `ui::State<T>` are treated as `Copy`, non-dropping handles in HIR type properties. Canonical dumps resolve builtin function symbols through their registered path rather than printing synthetic symbol IDs.

## 3. Coverage

`compiler/nexa-hir/tests/ui_lowering_tests.rs` adds eight tests:

| Coverage | Result |
|---|---|
| V-01–V-06 Compact components lower as ordinary functions and verify | pass |
| V-07–V-10 Pro components lower and verify | pass |
| V-11 Counter Compact/Pro canonical HIR equality | pass |
| V-12 Card Compact/Pro canonical HIR equality | pass |
| Component ABI, state/context handle properties, and builtin paths | pass |
| Verifier descends into generated UI closure bodies | pass |
| V-13 Compact/Pro emit matching E0901 for unspecified `σ_root`, omit `Pager`, and leave verifiable HIR | pass |
| Sole root element with trailing view lets is materialized in source order | pass |

## 4. Documented limitation

§9.3.3 assigns ordinals to element occurrences; §9.3.4 refers to `σ_root` for a synthetic root `Fragment` without defining whether it reserves an ordinal or participates in the element sequence. V-13 is semantically valid but cannot yet lower. The implementation emits the same E0901 diagnostic for Compact and Pro and does not emit a partial `Pager` function. This is an implementation limitation, **not** a new validity rule. The spec note records the ambiguity without resolving it; a later spec decision and regression test are needed before Fragment-root lowering.

Other unimplemented scope: runtime behavior for the emitted UI builtins, profile/link emission behavior such as X-27/E0801, and any 9A.1.5 work. UI builtin calls remain compiler-known HIR call paths; this change does not claim that every such path has a runtime implementation. Explicit `children: expr` forwarding also remains unspecified in §9.3.2 and is rejected by lowering with E0901 rather than guessed.

## 5. Verification

Using the provisioned Rust/Cargo 1.97.0 toolchain and offline Cargo home:

- `cargo test --offline -p nexa-hir --lib --tests` — **13 passed, 0 failed** (5 existing HIR tests and 8 new UI lowering tests).
- `cargo test --quiet --offline --workspace --lib --tests -- --test-threads=1` — **576 passed, 0 failed across 55 test binaries**.
- `cargo fmt -p nexa-hir` and `git diff --check` — passed.

A plain `cargo test --offline -p nexa-hir` ran the unit and integration tests successfully but could not execute doctests because `rustdoc` is absent from the provisioned toolchain. An extra parallel workspace rerun once hit the timing-sensitive `nexa-async::timer::sleep_completes_after_the_deadline` assertion (`timer.fired() >= 1`); the isolated test and the full serialized workspace run passed. The existing `W1002` dead-code warning remains unchanged.

## 6. Commit boundary and handoff

This report belongs with the green HIR-lowering step. The remaining blocker is the §9.3.4 root Fragment ordinal; it is documented, not decided here. Stop before 9A.1.5.
