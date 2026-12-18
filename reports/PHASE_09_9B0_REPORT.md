# Nexa Phase 09 9B.0 Report — Reactive State Specification

**Date:** 2026-12-18  
**Branch:** `arena/8cae26ad-nexa` (active; base `aad3c914ae96065bda301ddc75191c016c1ecfb0`)  
**Nature:** Design/specification only. No runtime, codegen, parser, sema, HIR lowering, or test code was changed or added.

## 1. Executive Summary

Created `docs/ui/STATE_MODEL.md` with all 20 requested sections and added an additive §13 companion to `docs/ui/UI_LANGUAGE.md`. The documents define the current state ownership/operation contract, dynamic render dependency graph, scheduling and prevention rules, lifecycle/event invocation, enum-backed async/error state patterns, test requirements, and agent/preview state contracts. Where the required contract cannot be safely decided from the existing language/ADR/runtime evidence, the document records concrete OPEN questions instead of inventing syntax or ABI.

OQ-UI-16 remains OPEN. The C runtime stores a `{fn, env, env_size}` thunk but does not dispatch it; the Rust host mirror uses `Rc<dyn Fn>` in test-facing APIs. `STATE_MODEL.md` compares four realistic representation options and assigns a concrete comparative prototype to 9B.2. No ADR was created and no prior UI_LANGUAGE OQ was resolved.

The runtime status is stated honestly: current `nexa-ui` is construction/inspection-only. In particular, the current C `memcpy` state path cannot safely implement non-`Copy` ownership, deep clone, drop, or mutable closure operations. The new semantics are requirements for future 9B implementation, not claims about current behavior.

## 2. Session Status

**PASSED_WITH_DOCUMENTED_LIMITATIONS**

- Both required document deliverables and this report are prepared for commit.
- All requested topical sections are covered; unresolved design points are explicitly identified in §19 of STATE_MODEL.md and §8 below.
- No runtime/codegen/compiler implementation or tests were touched.
- No language diagnostic code, Core spec, grammar file, or existing UI_LANGUAGE section was modified. The UI_LANGUAGE update is append-only.

## 3. Repository Baseline

- Starting commit: `aad3c914ae96065bda301ddc75191c016c1ecfb0` (`git log -1`); current branch `arena/8cae26ad-nexa`.
- Starting worktree: clean (`git status --short` produced no entries before edits).
- `docs/ui/STATE_MODEL.md`: absent at baseline (confirmed by listing `docs/ui`; only `UI_LANGUAGE.md` existed).
- Prior 9A.1.5 state, **595 passed / 0 failed**: **verified by file content, not rerun**. `reports/PHASE_09_PART6_REPORT.md` §§1–3 and §8 state final 595/0 across 57 test binaries, and §13 repeats the completed handoff. This checkout is shallow and this documentation-only task did not reprovision the toolchain or rerun the suite.
- `docs/ui/UI_LANGUAGE.md` identifies itself as specification, not implementation; Part 6 separately documents the current construction-only runtime.

## 4. Inputs Read

Required inputs and additional decision/runtime sources read:

- `docs/NEXA_MASTER_PROMPTS.md`: Phase 09 Workstream 2 and required outputs/acceptance (§§2011–2096); Phase 10 Preview and Agent-first requirements (§§26–27 / Workstream 11).
- `reports/PHASE_09_PART1_REPORT.md`.
- `reports/PHASE_09_PART4_REPORT.md`, especially §6 (state, hooks, handlers) and test/limitations/handoff sections.
- `reports/PHASE_09_PART5_REPORT.md`.
- `reports/PHASE_09_PART5_CLEANUP_REPORT.md`, especially the `σ_root` rule and readiness/handoff.
- `reports/PHASE_09_PART6_REPORT.md`, especially runtime/codegen status, 595/0 verification, §12 remaining OQs, and required §13 handoff.
- `docs/ui/UI_LANGUAGE.md` in full (all §§1–12), including state, events, hooks, lowering, provisional `ui::run`, examples, diagnostics and open questions.
- All ADR files present in `docs/decisions/`: ADR-0001 through ADR-0019 and `docs/decisions/README.md`. Specific relevant records: ADR-0002 dual surfaces; ADR-0004 ownership; ADR-0005 abort/error model; ADR-0006 profiles; ADR-0008 UI architecture; ADR-0009 agent safety; ADR-0011 structured concurrency; ADR-0018 concurrency/performance methodology; ADR-0019 async I/O policy.
- `compiler/nexa-sema/src/check/ui.rs` (state declaration ownership checks, hook and handler checks, spawn placement).
- `runtime/nexa-ui/src/lib.rs`, `runtime/nexa-ui/nxr_ui.c`, `runtime/nexa-ui/nxr_ui.h`, and files in `runtime/nexa-ui/tests/` (state storage, handler/hook registration, current C ABI and smoke-test boundary).

No required input was missing. Reports and source files describe a later 9A.1.5 runtime than some earlier handoff language; this report uses the current checkout's Part 6 report as the implementation-status authority.

## 5. STATE_MODEL.md Coverage

| # | Section | Status | Notes |
|---|---|---|---|
| 1 | Scope and non-goals | COMPLETE | Separates semantic requirements from deferred host/layout/backend implementation. |
| 2 | State ownership | COMPLETE / OPEN SUBQUESTION | Slot identity, owner, handle `Copy`, reads and costs specified; interior-mutability policy opened as OQ-UI-18. |
| 3 | State operations | COMPLETE | Signatures/effects, `Clone` deep-copy, no-`Eq` write semantics, update/reentrancy and panic behavior; documents current memcpy gap. |
| 4 | Dependency tracking | COMPLETE | Runtime read collection, per-slot dynamic edges, branch replacement/cleanup, async waiting semantics. |
| 5 | Re-render scheduling | COMPLETE / OPEN RUNNER | Dirty-set dedup, logical frame batching, parent-child order, pruning qualification, loop/shutdown. `ui::run` host contract is separately OPEN. |
| 6 | Derived values | OPEN FOR MEMOIZED FORM | Existing `let` is defined as per-render calculation; no invented `derived` grammar; OQ-UI-3/19 preserved. |
| 7 | Event handling invocation | COMPLETE / ABI OPEN | Committed-tree dispatch, stale handler replacement, no bubbling, one property handler; thunk ABI stays OQ-UI-16. |
| 8 | Lifecycle hooks invocation | COMPLETE | Uses existing child-first mount/update and parent-first unmount order, cancel/drain and hook capture exemption. |
| 9 | Async state | COMPLETE FOR EXISTING MODEL / OPEN EXTENSION | Enum-backed `State<T>` + instance-scoped tasks; no `async state` syntax; first-class abstraction OQ-UI-20. |
| 10 | Error states | COMPLETE FOR VALUE MODEL / OPEN BOUNDARIES | Error-as-enum/state, panic=abort, no error boundary; existing OQ-UI-6 preserved. |
| 11 | Prevention of unnecessary updates | COMPLETE | Formal eligibility/dedup/equality/pruning/render-count rules consistent with current unconditional-write contract. |
| 12 | State consistency testing | COMPLETE SPECIFICATION | Required test categories and deterministic manual-frame driver; no tests created. |
| 13 | `ui::run` and `ui::spawn` | PARTIAL / OPEN RUNNER | Existing `spawn` contract restated; exact `run` signature, roots, block/shutdown remains OQ-UI-21. |
| 14 | Erased closures / OQ-UI-16 | OPEN WITH PLAN | Four options compared; 9B.2 prototype matrix and revisit criteria specified. No ADR or representation decision. |
| 15 | Agent state inspector API | PARTIAL / OPEN TRANSPORT | Versioned read-only JSON schema, redaction, IDs/sequence and approval boundary defined; transport OQ-UI-22. |
| 16 | Preview state fixtures | PARTIAL / OPEN CODEC DETAILS | External versioned fixture contract and simulated/real boundary; arbitrary types/repeated identity OQ-UI-23. |
| 17 | Compact/Pro equivalence | COMPLETE FOR APPROVED FORMS | Pairs for state, operations, plain derived lets, async/error values, handlers and hooks; no invented syntax. |
| 18 | X-29 / E0603 interaction | COMPLETE WITH CORE PREREQUISITE | UI executor captures versus worker `Send`; 9B.5 worker-offload acceptance depends on Core classification; workaround documented. |
| 19 | Open questions | COMPLETE | Existing OQs remain open; new OQ-UI-18–23 include reason and resolver. |
| 20 | References | COMPLETE | Master prompt, language spec, ADRs, reports, sema and runtime sources linked. |

For constructs with approved syntax, the spec includes valid and invalid examples. For deliberately unapproved `derived`, `async state`, and error-boundary syntax, it gives a valid existing equivalent and an explicit invalid/not-specified example instead of inventing a production.

## 6. UI_LANGUAGE.md Additions

| Addition | Reason | Compact/Pro examples |
|---|---|---|
| §13.1 Existing state declaration syntax | Make existing Compact/Pro state grammar explicit and point semantics to STATE_MODEL; additive only. | Yes, two pairs. |
| §13.2 Derived values | Clarify ordinary `let` versus still-open memoized derived construct; no new production. | Yes, two pairs. |
| §13.3 Async state | Document enum-backed state plus existing async work; explicitly reject invented `async state` syntax. | Yes, two pairs. |
| §13.4 Error values | Clarify enum-backed error state and no boundary syntax; preserve OQ-UI-6. | Yes, two pairs. |
| §13.5 Events/hooks/run/spawn references | Cross-link invocation semantics without changing the earlier syntax or resolving `ui::run`. | Existing Compact/Pro pairs in referenced STATE_MODEL sections. |
| §13.6 Diagnostics/equivalence | Confirm no diagnostic allocation and state equivalence/open OQ status. | N/A (normative summary). |

No E1010–E1099 diagnostic block edits were needed: E1018, E1016, E0602, E0603 and existing Core diagnostics cover the defined invalid cases. No `LANGUAGE_SPEC.md`, `GRAMMAR_*.ebnf`, `ERROR_SEMANTICS.md`, parser, sema or runtime edits were made.

## 7. OQ-UI-16 Decision

**Left OPEN**, not resolved in an ADR.

- **Reason:** Part 6 establishes that C stores `{fn, env, env_size}` but has no invocation path; the Rust host mirror uses `Rc<dyn Fn(E)>` only in its host API. Choosing an implementation representation requires ABI, allocation, ownership/drop/replacement and invocation evidence not available from a design-only repository read.
- **Alternatives considered:** `Box<dyn Fn(E)>`; `Rc<dyn Fn(E)>`; arena plus generated type-erased thunk; integer handle table plus vtable/thunk.
- **Concrete plan for 9B.2:** prototype at least two with non-`Copy` owned capture, clone/replacement/invocation/unmount/drop, C-generated and Rust-host paths, and `!Send` capture. Compare memory lifecycle, FFI safety, call overhead, `Send`/`Sync`, and no-alloc constraints. Close only with demonstrated ownership and ABI safety; revisit on backend ABI/allocator-free profile changes or material measured overhead.
- **ADR path:** none; no decision was made.

## 8. New Open Questions Opened

| ID | Question | Why open | Resolver |
|---|---|---|---|
| OQ-UI-18 | Are interior-mutable payloads allowed in state, and how are unmediated mutations tracked? | Current state checker rejects references/views but lacks recursive interior-mutability classification. | Core type property/structural policy and sema enforcement, or explicit mutation restriction. |
| OQ-UI-19 | Is memoized derived state a language member, library type, or deferred? | Existing OQ-UI-3; no approved grammar or measured cost evidence. | 9B profiling and language decision; update both surfaces together. |
| OQ-UI-20 | Is first-class async state needed beyond enum-backed slots and scoped tasks? | Workstream names async state, but current language defines patterns rather than a distinct type/initializer. | 9B.5 sample-app proof and cancellation/error design. |
| OQ-UI-21 | Exact `ui::run` type, blocking/handle behavior, root multiplicity and shutdown? | Existing §9.3.9 is provisional and host contract is unsettled. | 9B.6 with 9G and Phase 10 host integration. |
| OQ-UI-22 | Which transport and authorization model expose state inspector snapshots? | Master Prompt defines API goals, not CLI/LSP/Studio transport or access policy. | Phase 10 Agent/Studio API and security design. |
| OQ-UI-23 | How are arbitrary fixture values encoded and keyed instances targeted? | Generic serialization and stable repeated-instance selectors are unresolved. | Phase 10 preview codec design. |
| Core X-29 | Is Core Send classification complete enough for E0603 across handler/task captures? | Part 5/6 handoff flags it as blocked and 9B.5 worker tasks rely on it. | Core Send classification and E0603 conformance before worker-offload acceptance. |

The existing 13 OPEN OQs in UI_LANGUAGE §12 remain untouched. OQ-UI-16 also remains OPEN as noted above.

## 9. Contradictions Found

No direct contradiction between this specification and an authoritative Core spec/ADR was found. Two implementation/spec gaps are documented rather than “fixed” by changing meaning:

1. **`runtime/nexa-ui/nxr_ui.c`, state read/write implementation:** size-checked `memcpy` is not sufficient to implement the specified owning `State<T>` semantics for non-`Copy` `T`, `Clone`, `Drop`, or mutable closure operations. Part 6 §14 acknowledges this. The spec requires safe ownership behavior before exposing those operations; no runtime code was changed.
2. **`runtime/nexa-ui/nxr_ui.c` handler/hook thunks:** stored but not invoked in generated C. Part 6 and UI_LANGUAGE OQ-UI-16 document the representation gap. Invocation behavior is specified at the contract level; generated C dispatch is not claimed implemented.

`UI_LANGUAGE.md` §6.2’s unconditional dirty-on-write rule was retained rather than replaced by same-value equality skipping. `ui::run` remains provisional; no signature was inferred. No Core specification correction was necessary.

## 10. Commits Created

| Commit | Message | Files |
|---|---|---|
| `472468ea4bdb1ec64f5e25ea60940e5e494f9793` | `docs(ui): specify reactive state model` | `docs/ui/STATE_MODEL.md`, additive `docs/ui/UI_LANGUAGE.md` §13, initial complete `reports/PHASE_09_9B0_REPORT.md` |
| Report-finalization commit | `docs(ui): record 9B.0 specification commit` | `reports/PHASE_09_9B0_REPORT.md` (this update records the preceding specification commit; the finalization commit is the commit containing this report revision and is visible in repository history) |

## 11. What Was NOT Done

- No implementation, codegen, parser/sema/HIR changes, lexer/grammar change, or tests.
- No `derived`, `async state`, or error-boundary syntax was invented.
- No OQ-UI-16 representation decision/ADR; it remains OPEN with a 9B.2 plan.
- No resolution of the 13 prior UI_LANGUAGE open questions.
- No runtime test rerun; 595/0 was verified from Part 6 report file content because this shallow-clone documentation task did not reprovision the implementation toolchain.
- The inspector transport, general fixture codec and `ui::run` host contract remain open as listed.

## 12. Next Session Handoff (9B.1 — State Operations)

- **Read first:** STATE_MODEL §§2–3 and UI_LANGUAGE §6.2/§9.3.6. `State<T>` is a Copy handle only; `get` is Copy-bound, `get_clone` is Clone-bound and deep-owned, `with` borrows synchronously, `set` consumes without Clone, `replace` returns the old value, and `update` mutates in place. Every write dirties even for equal values.
- **Resolve/work around:** OQ-UI-18 must be resolved or implementation must explicitly constrain/test state types to avoid silent interior mutation; do not use current C memcpy for non-Copy payloads. Keep OQ-UI-4 stale-handle policy in mind. Handler invocation and `ui::run` are not 9B.1 prerequisites.
- **Recommended first task:** replace/constrain byte-copy state storage with an ownership-safe typed operation path, including clone, move, drop, immediate read-after-write, update/reentrancy and per-instance slot preservation tests; do not add equality short-circuit.
- **Reminders:** re-provision the toolchain per repository instructions; verify prior status by file content because the clone may be shallow; do not run workspace-wide formatting over frozen parser/sema/HIR crates; stay on current branch.

## 13. Final Honest Assessment

A complete design contract now exists for the approved reactive semantics, with unresolved decisions visible and assigned owners/resolvers. `STATE_MODEL.md` and the additive UI-language appendix do not make any feature executable. Current runtime remains tree construction plus inspection, has no scheduler/dispatcher/re-render loop, and does not safely implement general owned state operations in generated C. Next work is 9B.1 implementation only after this specification is reviewed and committed; OQ-UI-16 must remain a 9B.2 evidence-driven decision.
