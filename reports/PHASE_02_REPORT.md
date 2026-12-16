# Phase 02 Report — Formal Nexa Language Specification

**Date:** 2026-12-16
**Branch:** `arena/61934dc0-nexa` (active; base `ab6e763d3927d332e73adeed8bf2ab513224a0e3`)
**Scope:** Nexa Core-2027 / language release 0.1.0 specification.
**Status:** Phase 02 specification deliverables produced. This report is the handoff and stop point; Phase 03 has not been started.

---

## 1. Executive Summary

Created the requested implementation-oriented language specification set, token-level Compact and Pro grammars, type/memory/concurrency/module/error contracts, an initial standard-library API contract, Compact/Pro equivalence rules, a conformance catalog, and language examples. The specification keeps Phase 01's foundational decisions: shared canonical semantics, brace-delimited syntax, native AOT, explicit errors, GC-free ownership, structured async, C ABI/NIDL interop and package DAGs.

The Phase 01 review found underspecified or cross-document tensions. They are explicitly resolved in `docs/specification/LANGUAGE_SPEC.md` and recorded below; no critical choice is silently left to compiler implementers. Notably, omitted default arguments and UI trailing-closure syntax are excluded from Core v0.1 rather than inferred from illustrative architecture snippets. Async is fully specified but belongs to the later Async-2027/runtime profile, not MVP 1.

This repository still has no language compiler/parser, so examples and grammar have **not** been compiled, parsed, or differentially executed. The outputs are specification artifacts, not a claim of implementation or mechanized soundness.

## 2. Phase 01 Inputs and Consistency Review

Reviewed the current repository state; `project.md`; all Phase 01 architecture documents (`MASTER`, compiler, build, runtime, interop, backend, UI, preview, agent); the Phase 01 specification set (product vision, MVPs, roadmap, compatibility, security, NFR/performance, technology evaluation and ownership walkthrough); `reports/PHASE_01_REPORT.md`; and the accepted ADR set, with detailed language impact review of ADR-0002 through ADR-0007, ADR-0009 through ADR-0011 and ADR-0015. ADR-0008 and ADR-0012 were reviewed for UI/API and runtime boundary impact. Current checkout contains project documents and experiments, but no compiler source tree or existing conformance runner.

### 2.1 Consistency findings and resolved corrections

| Phase 01 tension or missing contract | Phase 02 resolution | Rationale / impact |
|---|---|---|
| Compiler architecture sketches HIR desugaring for default arguments; no syntax, typing, or evaluation contract exists. | Default arguments are explicitly excluded from Core v0.1. | Avoids two surface signatures with hidden call-time behavior and preserves predictable generated code. |
| UI architecture example says `mod app.counter`, uses named builder arguments, interpolation, leading-dot enum cases, `||` closures and trailing-closure blocks; ADR-0002 only accepts canonical brace syntax and explicitly rejects fragile preprocessing. | UI sketch is illustrative, not Core grammar. UI must use ordinary modules, function calls and closures; no special parser extension is implied. Zero-arg closure spelling is `| |`, distinct from logical-or `||`. | Keeps UI DSL outside Core and removes unresolved syntax/lexical ambiguities. |
| ADR-0004 v2 says omitted parameter mode means `borrow`; references to Rust-style `&T` occur in informal examples. | Both surfaces use explicit type annotations on parameters and `borrow`/`mut`/`take` ownership modes; omitted mode means `borrow`. No safe `&T` syntax. | One grammar and one ownership contract; Compact inference is local binding and eligible private return inference, not unbounded API inference. |
| Compact inference has no stated result for `None`, empty collections or ambiguous traits/operators. | Such expressions require contextual type; unresolved cases are E0202/E0210 errors. No declaration-order-based overload/trait choice. | Makes inference deterministic and machine-generatable. |
| Architecture describes async only in Phase 8+, while ADR-0004/0011 already commit to futures, structured scopes and cross-await borrow rules. | Async-2027 grammar and semantics are defined; compiler/runtime availability is gated by profile and does not imply MVP 1 support. | Resolves syntax/semantic contract without expanding MVP 1. |
| Architecture mentions const evaluation and simple pure operations, but not a const-function grammar or effects model. | v0.1 const initializers are restricted to literals, constant paths, parentheses and integer arithmetic; const functions/aggregate evaluation are deferred. | Narrows to a bounded grammar and deterministic interpreter contract. |
| ADR-0004 introduces second-class `view(owner)` handles without specifying whether that is source syntax. | `view(owner)` is a model term only; views arise from library methods, are non-escaping and are statically scoped. | Avoids inventing an extra expression form. |
| No consistent contract for associated types, `Future::Output`, or iteration output was selected. | Associated types/GATs are not supported in v0.1. `Future<T>`, `Iterator<T>` and `IntoIterator<T>` use ordinary generic parameters. Associated constants are explicitly supported by trait declaration/impl contract. | No hidden exception for built-in traits; keeps trait resolution uniform. |
| Numeric overflow, match moves, drop order, generic coherence, `Option`/`Result` layout and diagnostic versioning were open. | Specified in `TYPE_SYSTEM.md`, `MEMORY_MODEL.md`, `LANGUAGE_SPEC.md` and `ERROR_SEMANTICS.md`; `Option`/`Result` are tagged semantic sums with unspecified private layout. | Prevents backend/ABI assumptions leaking into language guarantees. |

No Phase 01 accepted architectural decision was replaced. The above are explicit Core v0.1 resolutions or constrained omissions; any later addition requires an edition/ADR migration under the compatibility policy.

## 3. Deliverables Created

### Required specification files

- `docs/specification/LANGUAGE_SPEC.md` — identity, editions, surfaces, conformance levels, lexical contract, reserved words, evaluation, functions, data, control flow, compile-time behavior and exclusions.
- `docs/specification/GRAMMAR_COMPACT.ebnf` — Compact grammar with shared lexical and disambiguation rules.
- `docs/specification/GRAMMAR_PRO.ebnf` — Pro grammar with explicit declarations and statement terminators.
- `docs/specification/TYPE_SYSTEM.md` — primitive/aggregate types, conversions, inference, coercions, traits, generic rules, async and FFI types.
- `docs/specification/MEMORY_MODEL.md` — move/Copy, borrow/exclusivity, lifetime inference, heap/shared/interior mutability, RAII/drop, pinning and unsafe/FFI obligations.
- `docs/specification/CONCURRENCY_MODEL.md` — futures, executor, structured tasks, cancellation, channels/locks, Send/Sync, blocking and platform thread affinity.
- `docs/specification/MODULE_SYSTEM.md` — source layout, manifest/package identity, imports, visibility, cycles, cfg, package resolution and compatibility.
- `docs/specification/ERROR_SEMANTICS.md` — Result/Option/`?`, panic-abort rules, diagnostic schema/spans/stable code families and recovery.
- `docs/specification/STANDARD_LIBRARY_SPEC.md` — initial Core and profile module contracts with implementation/expansion plan.
- `docs/specification/COMPACT_PRO_EQUIVALENCE.md` — equivalence invariant, syntax conversion, formatter behavior and paired examples.
- `docs/specification/CONFORMANCE_TESTS.md` — 52 valid and 34 invalid expected-outcome cases with feature/profile requirements.

### Examples

`examples/language/` now contains Compact and Pro complete programs, core positive examples, explicit Compact/Pro pairs, typed error and ownership examples, module package fixture, Async-2027 example, FFI syntax fixture marked `NOT_EXECUTABLE_YET`, and compile-fail examples with expected diagnostics. FFI and async examples are clearly gated; they are specification fixtures and have not been run.

## 4. Verification Performed

- Confirmed all 11 required specification files exist and are non-empty.
- Confirmed conformance catalog includes **52 valid** and **34 invalid** cases (above the 50/30 minimums).
- Confirmed 13 language example files are present under `examples/language/` (including nested package source/manifest files).
- Ran text-hygiene checks for final newlines and CR bytes; passed.
- Ran `git diff --check`; passed for tracked diff. New files were additionally checked for text hygiene.
- Manually reviewed grammar productions for Compact/Pro alignment, newline handling, operator precedence, closure/`||` ambiguity, block-vs-struct disambiguation, generic arguments, async/unsafe syntax and compile-time restrictions.
- **Not run:** compiler parsing, typechecking, HIR equality, runtime output, ownership checker, FFI linking, or async execution; no implementation exists in this checkout. The finite ADR-0004 v2 Python model (22/22 in Phase 01) remains design evidence only and is not a formal soundness proof.

## 5. Acceptance Checklist

- [x] Language identity, versioning, syntax modes, runtime assumptions, Unicode, encoding, extensions and formatting defined.
- [x] Compact and Pro grammar supplied with precedence, associativity and disambiguation rules.
- [x] Target-independent semantics, scope, functions, patterns, modules, attributes, constants, evaluation, initialization and destruction defined.
- [x] Type and memory rules explicit, including conversions, inference boundaries, ownership modes, scoped borrows, RAII, sharing, unsafe and FFI boundaries.
- [x] Async, task scope, cancellation, executor, concurrency safety and platform thread affinity defined.
- [x] Package/visibility/versioning and diagnostic/error/panic behavior defined.
- [x] First standard-library subset and later expansion plan specified without claiming implementation.
- [x] Compact/Pro equivalence and conversion rules demonstrated with paired examples; compiler HIR equivalence awaits implementation tests.
- [x] More than required positive/negative conformance case counts supplied with expected outcomes.
- [x] Phase 01 conflicts resolved or explicitly excluded, not silently deferred.
- [ ] Runtime/compiler validation remains a later implementation gate; no parser/typechecker exists here to run it.

## 6. Gates, Risks, and Handoff

- **OQ-1 Rust toolchain gate:** Phase 01 reports it is not cleared in the sandbox and blocks Phase 03 binary builds. Phase 02 documentation does not clear it.
- **OQ-2 ownership design gate:** Phase 01 design gate remains cleared under ADR-0004 v2; full CFG-based checker implementation and soundness/adversarial testing remain future work.
- **OQ-3 Android gate:** remains blocked as recorded in Phase 01; not applicable to Phase 02.
- **OQ-4 package resolver gate:** PubGrub / `nexa-index/v1` design remains cleared; implementation remains Phase 11.
- **Specification risk:** EBNF and example fixtures are reviewed text, not machine-checked by a parser. Phase 03 must implement the written grammar and immediately add parser golden tests; it must not silently reinterpret exclusions or ambiguous input.
- **Ownership risk:** `E0410`–`E0421` rules are design contracts. Compiler safety claims require Phase 04 CFG-based checking, MIR validation, fuzzing and backend differential tests.

## 7. Stop Condition

**Phase 02 is complete as a specification/documentation handoff. STOP HERE.** Do not start Phase 03, build a lexer/parser, or implement runtime behavior in this phase. The next phase may begin only as a separate user-authorized phase, with the OQ-1 toolchain gate tracked per the Phase 01 report.
