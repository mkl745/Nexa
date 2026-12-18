# Nexa Phase 09 9B.1e-design Report — Drop Glue Design

## 1. Executive Summary

Produced and committed `docs/ui/DROP_GLUE_DESIGN.md`, covering Q1–Q8 and separating current implementation facts from normative State semantics. The recommendation is Option A in its minimal form: reuse the generated per-type `nx_drop_<id>` helper, register one drop-function pointer per drop-bearing slot, and add an explicit drop-aware write used only by `State::set`. Preserve the existing raw `nx_ui_state_write` path for initialization and `replace`'s old-value transfer.

The baseline passed: offline build succeeded and the workspace command reported **652 passed / 0 failed** across 60 test-result summaries. No implementation, test, runtime, MIR, or ABI changes were made.

The design is complete as a design deliverable but has documented open decisions. In particular, normative old/new drop order, State slot teardown, drop-time same-slot reentrancy, `Mutex<T>` drop classification, and proof of incoming non-Copy move transfer remain unresolved. Therefore the next implementation session is **BLOCKED for a general non-Copy `set` claim** until those items are resolved or explicitly bounded.

## 2. Session Status

**PASSED_WITH_DOCUMENTED_LIMITATIONS**

The two requested documents were produced, the design document was committed first, and this report follows in a report-only commit. Only documentation files are changed. The 9B.1e implementation has not started.

## 3. Toolchain

- rustc version: `rustc 1.97.0 (2d8144b78 2026-07-07)`
- cargo version: `cargo 1.97.0 (c980f4866 2026-06-30)`
- Toolchain provisioning: attempted and completed using the specified PyPI wheel download/extraction process.
- `cargo build --offline -p nexa`: passed.
- `cargo test --workspace --lib --tests`: **652 passed / 0 failed** across 60 test-result summaries. The prescribed `tail -5` showed only the last harness summary, so the command was rerun with summary aggregation to verify the complete total.
- Baseline verified (652/0): **yes**.
- The build emitted the existing `W1002` dead-code warning in `nexa-sema`; it was not changed.

## 4. Design Coverage

- **Q1 — PARTIAL.** The structural `needs_drop(T)` rule and the requested primitive/String/Vec/struct/enum/generic/reference/State-handle cases are documented. A concrete `Mutex<T>` discrepancy exists between the MIR predicate and emitted cleanup helper; see OPEN question 4.
- **Q2 — COMPLETE.** Recommend Option A's minimal single per-slot drop callback, reusing static per-type C helpers. A general multi-operation vtable is not justified now.
- **Q3 — PARTIAL.** Fresh-slot and equal-write behavior are supported by the spec/runtime evidence. The normative relative order of dropping old versus storing new is not specified; it is marked OPEN, with an explicitly non-normative implementation recommendation.
- **Q4 — COMPLETE.** Recommend additive slot registration and drop-aware-write APIs, a per-slot callback and initialized bit, and no change to the existing function signatures. No ABI change was made.
- **Q5 — COMPLETE.** Keep `nx_ui_state_write` as the raw memcpy path; add an explicit drop-aware operation for the `UiStateSet` path for drop-bearing types. Preserve the raw `replace` transfer path.
- **Q6 — PARTIAL.** The design addresses double-drop, fresh/uninitialized storage, callback mismatch, move transfer, and `with` reentrancy. State teardown and custom-`Drop` reentrancy are not resolved by the existing contract/runtime.
- **Q7 — COMPLETE.** Thirteen implementation-session test requirements are enumerated, including deterministic drop counts, fresh state, equality, repeated overwrites, replace regression, callback mismatch, enum-gate preservation, and eventual teardown.
- **Q8 — COMPLETE.** Clone glue and non-Copy update are explicitly deferred to their own designs; the limits of this drop callback are recorded.

## 5. Chosen Approach

- **Option A from Q2, minimal single-callback form.**
- **Rationale:** The C backend already emits static per-MIR-type `nx_drop_<id>` helpers. Registering one callback for a drop-bearing slot lets the runtime check initialization and the existing access guards before dropping the old value. A new drop-aware write keeps destruction distinct from the raw write used by initialization and by `replace`, where the old payload is transferred to the result. This reuses existing cleanup machinery without adding a speculative clone/update vtable.
- **Trade-offs accepted:** A drop-bearing slot stores one function pointer and an initialized bit; generated C may need a typed-to-`void *` adapter; the runtime/header gain additive APIs; and teardown/reentrancy policy still needs explicit decisions. The existing raw write must remain available and must not silently acquire drop-on-write behavior.

## 6. OPEN Questions

1. **Normative set ordering:** Does `set(v)` drop the previous value before installing the new value, or is another ordering permitted? `STATE_MODEL.md` §3.2 names both effects but not their order. Resolve in the normative State contract and add an ordering regression.
2. **State teardown:** What event destroys each State slot, in what component/reverse-drop order, and is that lifecycle included in 9B.1e? `STATE_MODEL.md` §2.1 requires destruction, but the current C UI runtime retains arena records and has no slot/instance teardown path. Resolve the lifecycle and make it testable before claiming complete ownership soundness.
3. **Custom Drop reentrancy:** What happens if a payload's `Drop` accesses the same State while the old value is being destroyed? The existing rules specify `with`/`update` reentrancy, not destructor-initiated access. Decide the allowed behavior before selecting a runtime drop-in-progress guard.
4. **Type classification for `Mutex<T>`:** Should `Mutex<T>` need drop even if `T` does not, given that `MutexNew` allocates a header and its emitted helper frees it, while `needs_drop` currently recurses only into `T`? Resolve the Core ownership/classification and State payload boundary without implicitly resolving OQ-UI-18.
5. **Incoming non-Copy move:** Does every supported `UiStateSet` operand transfer ownership into the slot and suppress source-local cleanup? The current State `set` path is Copy-only; its C emission cannot establish the non-Copy proof. Resolve with MIR/codegen regressions before broadening the guard.
6. **Runtime mirror scope:** Does 9B.1e target the generated-C runtime only, or also `runtime/nexa-ui/src/lib.rs`? The 9B.1d report notes the Rust mirror has a different API/bounds and was not updated. Obtain an explicit scope decision.

The checked-in report heading descriptions in the request did not match the repository's actual headings. In `PHASE_09_9B1D_REPORT.md`, §11 is “What Was NOT Done,” §12 is “Remaining Open Items for 9B.1e,” and §13 is “Next Session Handoff (9B.1e).” In `PHASE_09_9B1D_WORKAROUND_REPORT.md`, §10 is “What Was NOT Done” and §6 is “Step 2 — Fix.” The actual requested-numbered sections were read, along with the relevant adjacent/referenced sections for the enum and State boundaries; no content was inferred from the mismatched subsection descriptions.

## 7. Handoff to 9B.1e-impl

- **What 9B.1e-impl needs from this design:** Resolve the OPEN items above or explicitly restrict the supported payload/lifecycle contract. For a bounded implementation, reuse the generated per-type drop helpers, add an additive drop-bearing slot registration plus a drop-aware set write, track initialization independently of `fresh`, and leave `replace` on its no-drop transfer path. Do not relax enum guards until the separate Core enum fix and lifecycle matrix are complete.
- **Likely files:**
  - `compiler/nexa-codegen-c/src/emit.rs` — `UiStateSlot` registration and type-directed `UiStateSet` emission.
  - `runtime/nexa-ui/nxr_ui.h` and `runtime/nexa-ui/nxr_ui.c` — additive slot/write declarations, per-slot callback/initialization state, and access checks.
  - `compiler/nexa-codegen-c/tests/` — deterministic drop-counter, move/overwrite, fresh-slot, replace, and mismatch regressions.
  - `compiler/nexa-mir/src/ir.rs` only if the `needs_drop` audit (notably `Mutex<T>`) requires correction. The current recommendation does not require changing `RuntimeOp::UiStateSet`'s shape.
  - Runtime API/State Model/limitation documentation after behavior is implemented and scoped.
  - `runtime/nexa-ui/src/lib.rs` only after the Rust-mirror scope is explicitly decided.
- **Estimated complexity:** **medium** for a constrained generated-C overwrite path; larger if teardown, the full type-classification audit, or Rust-mirror parity is included.
- **Prerequisites not yet in place:** no slot drop metadata, no initialized bit, no drop-aware write, no teardown API, unresolved drop-time reentrancy/order, the `Mutex<T>` classification discrepancy, and no non-Copy State-set move regression.

## 8. Handoff to 9B.1f / 9B.1g

- **Clone glue (9B.1f):** The recommended callback only destroys a value. `get_clone` needs a separate deep-clone operation; existing drop helpers may clean up the returned clone but cannot create it. A general vtable is not required or approved by this design.
- **Non-Copy update (9B.1g):** Whole-slot set glue does not define Core reassignment/partial-move cleanup inside `update`. A reassigned pointee may need its old value dropped under a separate Core assignment design; retain the Copy-only update guard until that design and tests pass.
- **Decisions they must respect:** `State<T>` handles do not own payloads; `replace` transfers its old value and must not invoke the set dropper; `with` is an immutable borrow; non-Copy enums remain gated; no equality short-circuit is allowed for `set`; and teardown behavior cannot be inferred from overwrite behavior.

## 9. Commits Created

- `c273a6b` — `docs(ui): design State set drop glue` — `docs/ui/DROP_GLUE_DESIGN.md`.
- Report-only commit — `docs(ui): report State set drop-glue design` — `reports/PHASE_09_9B1E_DESIGN_REPORT.md`. Its exact SHA is reported in the final session handoff; a commit cannot embed its own stable hash without changing that hash.

## 10. What Was NOT Done

- No codegen, MIR, runtime, ABI, sema, HIR, parser, or test changes.
- No non-Copy `State::set` implementation; existing Copy guards remain.
- No `update`, `get_clone`, or `get` change.
- No enum/Option/Result gate removal or Core enum ownership fix.
- No resolution of OQ-UI-18 or OQ-UI-16.
- No State slot teardown implementation or leak-freedom claim.
- No Rust runtime mirror change.
- No commit was pushed and no pull request was opened.

The deliverables in scope are complete. The open design decisions are recorded above and are blockers to a general 9B.1e implementation, not omitted work hidden by this report.

## 11. Next Session Handoff (9B.1e-impl)

- **Is 9B.1e-impl UNBLOCKED or BLOCKED?** **BLOCKED** for general non-Copy State `set`.
- **Exact blockers:** the State contract does not specify old/new drop ordering; the required slot-teardown boundary is absent from the current C runtime; same-slot access from a custom destructor has no stated behavior; `needs_drop(Mutex<T>)` appears inconsistent with its allocated header; and non-Copy source-to-slot move/cleanup has not been proven by State-set codegen tests. The next session must either resolve these decisions or explicitly narrow and approve a supported boundary before implementation.
- **Recommended first task:** reconcile the normative State lifecycle/order with the C runtime, then audit `needs_drop` and the non-Copy `UiStateSet` move path. Once the boundary is approved, implement the additive callback registration/write path without changing the existing raw write or `replace` transfer path.
- **Reminders:** This is a new session/environment unless explicitly stated otherwise; re-provision Rust 1.97.0 if absent, verify toolchain versions and the baseline count by running the commands, and inspect committed file contents rather than relying on prior-session logs. Do not begin 9B.1f/9B.1g work.

## 12. Final Honest Assessment

The design-only deliverables are complete and committed, and the prescribed baseline is green at **652/0**. The recommendation is grounded in existing generated-C drop helpers and preserves current `replace`, `with`, enum, and Copy-only behavior. This session changed documentation only.

The design is not a declaration that non-Copy `State::set` is ready to implement safely. The final old/new ordering, destructor reentrancy, State teardown lifecycle, one type-classification gap, and incoming-value move proof remain open. The next implementation session is therefore blocked until those decisions are resolved or the approved scope is narrowed. No code or tests were started in this session.
