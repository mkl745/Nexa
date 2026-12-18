# Nexa Phase 09 9B.2-design-c Report — ADR-0020 + OQ-UI-16 Resolution

## 1. Executive Summary

Selected **Option C: a generation-checked handle table with per-entry
retain/release** for erased escaping `Handler<E>` closures. ADR-0020 records the
choice, alternatives, ABI, evidence, and revisit criteria. `STATE_MODEL.md`
§14/§14.1/§19 now resolves OQ-UI-16 and specifies the normative implementation
contract for 9B.2-impl; §7.1's stale OQ reference now points to ADR-0020.
The ADR is indexed in `docs/decisions/README.md`.

The decision is based on the Rust-host comparison in design-a and, primarily,
the generated-C ownership and sanitizer evidence in design-b. The design gate
is complete; implementation is **not** complete or claimed safe until 9B.2-impl
implements and tests the specified runtime/codegen path. Timing remains
exploratory; stale-event destruction and a direct Option-C reentrant-call
regression remain implementation handoff requirements. X-29 / Core Send
classification remains separate and BLOCKED.

## 2. Session Status

**PASSED_WITH_DOCUMENTED_LIMITATIONS.** The requested decision and OQ-UI-16
specification updates are recorded and committed. No implementation or new
prototype was performed. The documented limits are carried forward from the
evidence: design-a is Rust-host-only and incomplete; timings are exploratory;
the C prototype's event is `u64` and does not exercise drop glue on stale
rejection; capture-cycle leaks were not measured; and design-b directly
exercised reentrant replacement for Option B while classifying Option C safe
under the same temporary-retain rule. 9B.2-impl should add the direct Option-C
regression and full event-drop tests.

## 3. Toolchain

- rustc version: `1.97.0 (2d8144b78 2026-07-07)`
- cargo version: `1.97.0 (c980f4866 2026-06-30)`
- `cargo build --offline -p nexa`: **PASSED**
- `cargo test --workspace --lib --tests`: **PASSED — 710 passed / 0 failed**
  across 64 result summaries
- Baseline verified (710/0): **yes**; completed before documentation edits

## 4. Step 1 — ADR-0020

- ADR path: `docs/decisions/ADR-0020-erased-escaping-closures.md`
- Decision (one-line): Option C — packed `(idx, gen)` `uint64_t` handle into a
  UI-executor-local table, with per-entry retain/release, generation checking,
  and emitted per-closure call/drop adapters.
- Measurement evidence cited:
  - **Design-a:** `reports/PHASE_09_9B2_DESIGN_REPORT.md` §5 — Rust-host Box/Rc
    measurements; explicitly records its Clone-capture and FFI/sanitizer
    limitations.
  - **Design-b:** `reports/PHASE_09_9B2_DESIGN_B_REPORT.md` §§4.1–4.6 (actual
    C-generated thunk, dangling stack-local env, typed closure signature,
    adapter/drop-glue requirements); §§5.1–5.5 (C-generated prototypes,
    measurements, safety/lifecycle comparison, ownership ABI); §6 (Option C
    recommendation and implementation caveats).
  - Option C results in design-b §5.3: 1 env allocation per create (table
    growth amortized), 0 allocations per clone, 1M calls at 5.238 / 5.133 /
    5.157 ns/call, ASan/LSan clean on normal scenarios, exactly-once
    non-Copy capture drops, and stale invoke detected by panic + abort (exit
    134) with no ASan memory error. §5.4 records the full three-option
    comparison; §5.5 summarizes the ownership ABI.
- Alternatives considered (design-a + design-b):
  - **A — Box-style:** rejected; deep-clone `Handler::clone` requires
    `Clone` captures, and stale invoke after replace/drop is ASan-detected
    use-after-free / UB.
  - **B — Rc-style:** compatible fallback; clone is retain and works for
    non-Clone captures; design-b §5.2 measures reentrant replacement with a
    temporary retain. Raw stale copies after final release remain UB.
  - **Arena + generated thunk:** not prototyped; a process-lifetime arena
    alone does not provide per-handler reclamation/drop.
  - **Current stored thunk:** rejected; C retains a pointer to a render-stack
    env and a raw per-closure typed function pointer, not an owned uniform
    callable ABI.
- Revisit criteria: completed Core Send/Sync classification that imposes
  `Send`/worker-transfer requirements; a new no-allocation requirement; a
  cheaper representation with equal safety; capture-cycle leaks becoming a
  correctness requirement; or a backend ABI change. Exploratory timing alone
  does not justify changing the choice.
- Commit hash: `b761c46cb4f3eb9e2e21c27a42a9d8f742e454e8`

## 5. Step 2 — STATE_MODEL Resolution

- §14 update (exact text):
  > **Status: RESOLVED by ADR-0020 (Accepted).** OQ-UI-16 asked which erased escaping-closure representation can safely support generated-C invocation while satisfying creation, repeated invocation, replacement, drop, non-`Copy` captures, and UI-executor-local `!Send` captures. The decision is **Option C: a generation-checked handle table with per-entry retain/release**. Design-a supplies Rust-host `Box`/`Rc` evidence; design-b supplies the primary C-generated ownership-ABI and safety evidence. See `docs/decisions/ADR-0020-erased-escaping-closures.md` for the alternatives, measurements, limitations, and revisit criteria.
- §14.1 normative section: generated C carries an opaque `uint64_t`
  `(idx, gen)` handle (`nx_ui_href` is two `uint32_t`s); the table entry owns
  `{call, env, drop_fn, env_size, generation, refs, live}`. `nx_ui_handler_new`
  heap-owns the moved environment and creates the returned owner's reference;
  retain clones; call checks generation and holds a temporary retain; replace
  transfers the new owner and releases the old one; drop releases one owner.
  Final release runs drop glue, frees the env, marks the slot dead, and bumps
  generation. Stale calls drop the event payload before panic + abort.
  `!Send` remains UI-executor-local; X-29 stays blocked on Core.
- §19 OQ list update: OQ-UI-16 is now marked **RESOLVED**, with ADR-0020 and
  §§14–14.1 as its resolution. OQ-UI-18 and OQ-UI-19–23 were not changed.
- Any other section touched (why): §7.1's prior “still OQ-UI-16” sentence was
  replaced with a link to ADR-0020 and the 9B.2-impl handoff; leaving the stale
  status would contradict the decision.
- Commit hash: `014e25704f1e1d5f8641f1231312dac42e2b7755`

## 6. Spec Corrections Made

- `docs/ui/STATE_MODEL.md` §14: removed the obsolete “do not resolve” design-a
  status and prototype plan; recorded Option C and ADR-0020 as the resolution.
- `docs/ui/STATE_MODEL.md` §14.1: added the normative handle/ownership/call/
  replace/drop contract, including the dangling-env fix, temporary retain,
  stale-call behavior, `!Send` confinement, and generation non-wrap rule.
- `docs/ui/STATE_MODEL.md` §19: marked only OQ-UI-16 resolved. §7.1's cross-
  reference was updated for consistency.
- `docs/decisions/README.md`: added the ADR-0020 index row.
- No code, UI_LANGUAGE, parser, sema, HIR, Core, 9B.1g, or 9B.3 changes.

## 7. Commits Created

| Hash | Message | Files changed |
|---|---|---|
| `b761c46cb4f3eb9e2e21c27a42a9d8f742e454e8` | `docs(decisions): ADR-0020 erased escaping closures` | `docs/decisions/ADR-0020-erased-escaping-closures.md`; `docs/decisions/README.md` |
| `014e25704f1e1d5f8641f1231312dac42e2b7755` | `docs(ui): resolve OQ-UI-16 (ADR-0020)` | `docs/ui/STATE_MODEL.md` |
| This report's commit (see `git log`; a report cannot embed its own hash) | `docs(reports): 9B.2-design-c ADR and OQ-UI-16 resolution` | `reports/PHASE_09_9B2_DESIGN_C_REPORT.md` |

## 8. What Was NOT Done

- No workspace/runtime/codegen changes or workspace handler-invocation tests,
  no new prototypes, and no new measurements; 9B.2-impl remains the next session.
- No parser/sema/HIR lowering changes (frozen); no 9B.3 work; no 9B.1g work
  (still BLOCKED on Core); no Core debt fixes.
- No OQ other than OQ-UI-16 was resolved. X-29 was not changed.
- Option C stale-event drop glue is specified but was not exercised by the
  design-b `u64` event prototype. A direct Option-C reentrant replacement test
  should be added in 9B.2-impl: design-b §5.2 directly measured B; §5.3
  specifies C's same temporary-retain call rule, and §§5.4/§6 classify it safe.
- No handler capture-cycle test was performed. The documented cycle leak and
  generation-wrap limit remain implementation/design constraints.

## 9. Remaining Open Items

- OQ-UI-16: **RESOLVED** this session by ADR-0020 and STATE_MODEL §§14–14.1/19.
- Any other OQ touched: **none**; all others unchanged.
- OQ-UI-18: **RESOLVED** (9B.1h-fix).
- OQ-UI-19 through OQ-UI-23: **OPEN**, unchanged.
- X-29 / Core Send classification: **BLOCKED**, unchanged. 9B.1g remains
  BLOCKED on Core; this session did not touch it.

## 10. Handoff to 9B.2-impl

- What 9B.2-impl needs from this session:
  - ADR-0020's accepted Option C decision and ABI shape.
  - STATE_MODEL §14.1's normative contract, including per-entry retain/release,
    final-release generation increment, checked stale calls, and temporary
    retain across invocation.
  - Fix the current dangling-env bug in `Handler::new` emission: heap-allocate
    or otherwise retain the environment; never store `&stack_local` as an
    escaping env (design-b §4.1, §6 caveat 2).
  - Emit the per-closure erase adapter and field-wise drop glue for
    `Handler::call`/final release (design-b §4.5–§4.6, §6 caveat 1).
  - Change the C handler value to a packed handle + generation; retain per
    clone; define the `nx_ui_handler_new/call/replace/drop` lifecycle and event
    destruction on stale rejection.
  - Add runtime tests for non-Copy owned captures, clone/replace/final drop,
    stale-call panic+abort, reentrant replacement, and stale event destruction.
    Keep handlers confined to the UI executor; do not silently make refcounts
    atomic or claim X-29 is resolved.
- Estimated complexity for 9B.2-impl: **large** (cross-runtime/codegen ABI,
  ownership transfer, and lifecycle/test integration; estimate, not a measured
  implementation result).
- Is 9B.2-impl UNBLOCKED? **yes**, for the handler representation/design
  gate. This does not unblock 9B.1g or Core Send/X-29 work.
- If BLOCKED: none for 9B.2-impl under this handoff; the known limitations
  above are explicit implementation requirements/tests rather than blockers.

## 11. Next Session Handoff (9B.2-impl)

- Re-provision the Rust toolchain per Section 0; `/tmp` toolchain artifacts may
  not persist. Expect rustc/cargo 1.97.0 and rerun the offline build plus the
  full 710/0 baseline before edits.
- Verify the committed ADR and STATE_MODEL content directly; do not rely on
  this report alone. Start by inspecting `runtime/nexa-ui/nxr_ui.h`, the C
  runtime handler functions, and `compiler/nexa-codegen-c/src/emit.rs::ui_thunk_expr`.
- Implement the runtime ownership ABI and table first, then emit/move the
  environment and closure-specific adapter/drop glue. Test replacement,
  reentrancy, stale detection, owned event destruction, `!Send` UI-local
  captures, and exactly-once drop behavior.
- Stay on the current branch. Do not start 9B.3, touch 9B.1g/Core debt, or
  unfreeze parser/sema/HIR lowering as part of 9B.2-impl.

## 12. Final Honest Assessment

The requested decision gate passed on the committed evidence: design-a's
Rust-host measurements are explicitly limited, and design-b provides the
primary C-generated ownership, lifecycle, sanitizer, and latency evidence for
Option C. OQ-UI-16 is formally resolved and the implementation contract is
written down. The actual generated-C runtime/codegen path remains unimplemented;
its dangling stack environment and raw typed-function-pointer ABI are not fixed
by these documentation commits. Option C's generation check provides the
measured stale-call detection advantage; timing is exploratory, stale-event
cleanup still needs full typed drop glue, and a direct Option-C reentrancy
regression remains for 9B.2-impl. `!Send` is a UI-executor-local rule, not a
resolution of X-29. No other open question or implementation scope was
changed.