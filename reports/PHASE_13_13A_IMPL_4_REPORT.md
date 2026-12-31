# Phase 13 — 13A-impl-4 (P0.2: dispatch-site registry + matrix hardening) — Report

**Date:** 2026-12-26
**Branch:** `arena/7debe82d-nexa`
**Status:** **PASSED — ADR-0050 accepted (Proposed → Accepted for 13A-impl-4 / P0.2 only, docs-only commit `be72409`); implementation executed strictly within its recorded allowlist (lowerer-only registry + additive tests + the named docs); the registry conversion is behavior-preserving (`EEE` matrix re-run green; new matrix passes pass-before and pass-after); zero gates removed; zero frozen-stage files touched; B-1 remains open.**
**Decisions:** ADR-0050 (Accepted for this item only), ADR-0035 (pre-existing, bounded P0.2 mechanism — unchanged in behavior).

---

## 0. Pre-checks (session-start)

1. **Checkout recovery.** Session found the tree drifted to the stale base
   commit `15229c3` with a ~78-file dirty/untracked tree whose contents were
   identical to `origin/arena/7debe82d-nexa`; recovered via
   `git reset --hard origin/arena/7debe82d-nexa` (local only; no force-push, no
   history rewrite) to the expected session head. Content fidelity of the
   recovery is proven by the byte-identical file content vs origin.
2. **Baseline re-verification at session head `4024969`** (pre-implementation,
   executed before any edit; exact commands):
   - 1.97.0 (`/tmp/rust197`, `--workspace --locked --offline --lib --tests -j 3`):
     **1267 passed / 0 failed / 128 targets** (`CARGO_EXIT=0`). Matches the
     impl-3 head exactly.
   - 1.100.1 (`/tmp/venv1100`, `--workspace --locked --offline -j 2` with the
     bfd recipe — `RUSTFLAGS` and `RUSTDOCFLAGS` = `-C link-self-contained=no
     -C linker=cc -C link-arg=-fuse-ld=bfd`): **1337 passed / 0 failed / 164
     targets** (`CARGO_EXIT=0`). Matches the impl-3 head exactly.
3. **CI observed green at `4024969`'s parent head `82a94c0`** (check-runs API,
   all run groups `success`; `OQ-3` `skipped` by design; `gh pr checks 49`
   exit 0 — 15 pass + 1 skipping). Recorded in
   `reports/PHASE_13_13A_IMPL_3_REPORT.md` §11 and committed in docs-only
   `4024969`. CI at the 13A-impl-4 head is recorded in §11 below.

## 1. Session-head verification (final tree, this session)

- **1.97.0** (same recipe as above, `CARGO_TARGET_DIR=/tmp/target-impl4-197`):
  **1268 passed / 0 failed / 128 targets** — exactly +1 test vs the pre-impl
  baseline, fully explained by `native_tests.rs` 37 → 38
  (`dispatch_site_registry_hardening_matrix_at_o0_and_o2`); all other suites
  unchanged (`sum=1268`; zero failures; `CARGO_EXIT=0`).
- **1.100.1** (same recipe, `CARGO_TARGET_DIR=/tmp/target-impl4-1100`):
  **1338 passed / 0 failed / 164 targets** — exactly +1 test vs the pre-impl
  baseline, fully explained by the same single added test
  (`native_tests.rs` 37 → 38, confirmed in the log); zero failures
  (`CARGO_EXIT=0`); doctests included in the `--workspace` run. Note on
  process: the first 1.100.1 attempt aborted during final linking with
  `No space left on device` for two test binaries (`nexa-codegen-c
  state_noncopy_runtime`, `nexa-build` lib test) — a `/tmp` capacity issue,
  not a build or test failure; after removing stale target dirs
  (`/tmp/target-impl4-197`, `/tmp/target-check197`) the re-run completed
  green with the numbers above. No source or test file changed between the
  failed and the successful attempt.
- `cargo fmt` (1.97.0, `--check`) clean for `nexa-mir` and `nexa-codegen-c`;
  `cargo clippy -p nexa-mir -p nexa-codegen-c --locked --offline --tests`
  clean (no warnings/errors).
- Docs link gate (CI's own recipe, `docs` job): 289 markdown files, 0 broken
  relative links.

## 2. ADR-0050 acceptance (docs-only commit)

`be72409` — Status Proposed → **Accepted (2026-12-26)**, scoped solely to the
13A-impl-4 session and this debt; no carryover authorization to any other
session, ADR, debt or phase. The acceptance edits nothing else in the ADR:
the Frozen-stage allowlist remains **None**, the non-frozen allowlist and the
revisit criteria are unchanged, the Decision-3 deferral remains in force, and
the handoff rule (any future by-value erased dispatch site must add its
registry entry, extend the matrix, and update ADR-0050's registry table in the
same PR) is unchanged. No other ADR is edited or accepted; no OQ is resolved;
no PD is lifted (PD-11 consumes zero lifts); `X-29` and `A-12G-07` stay OPEN.

The accepted ADR's recorded non-frozen allowlist (consumed exactly):

| Path | Authorized change | Result |
|---|---|---|
| `compiler/nexa-mir/src/lower.rs` | §Decision 1 only: dispatch-site registry replacing the constructor-name marking; ownership rule unchanged; `ir.rs`/`verify.rs` untouched | done (§3.1; `git diff --numstat 4024969..HEAD`: +59/−17) |
| `compiler/nexa-codegen-c/tests/native_tests.rs` | §Decision 2 only: additive cases; keep every existing assertion | done (§3.2; +490) |
| `runtime/nexa-ui/tests/handler_abi_smoke.rs` | Unchanged assertions, re-run only | re-run green (2/2); file untouched |
| `docs/runtime/RUNTIME_API.md` | §14.1 additive clarification only | done (+13/−3) |
| `docs/ui/STATE_MODEL.md` | §14.1 additive clarification, same wording discipline | done (+1/−1) |
| `docs/release/KNOWN_LIMITATIONS.md` | P0.2 entry only: mechanism, extended matrix, deferred inference with revisit trigger; retained boundaries restated | done (+33/−14) |
| `reports/PHASE_13_13A4_P0_2_REPORT.md` | Create the 13A-impl-4 report | **variance — see below** |

Frozen allowlist: **None** — and none was consumed. `nexa-parser`,
`nexa-sema`, `nexa-hir` and `nexa-mir/src/ir.rs`/`verify.rs` are byte-identical
to their pre-session state (`git diff --name-only 4024969..HEAD` lists only
the six in-allowlist paths plus this report). Zero frozen-crate edit;
zero gate touched.

**Report-path variance (recorded, not silent; same as impl-1/2/3):** the
accepted ADR's allowlist names `reports/PHASE_13_13A4_P0_2_REPORT.md`; the
13A-impl-4 session brief (the owner's authorization channel) mandates
`reports/PHASE_13_13A_IMPL_4_REPORT.md` — the same pattern as impl-1
(ADR-0047 allowlist `reports/PHASE_13_13A1_P0_1_REPORT.md` vs mandated
`reports/PHASE_13_13A_IMPL_1_REPORT.md`), impl-2 (`…13A2_P1_1_REPORT.md` vs
`…IMPL_2_REPORT.md`) and impl-3 (`…13A3_P0_3_REPORT.md` vs
`…IMPL_3_REPORT.md`). This report is the mandated file; the ADR file is not
edited to match; no second report is created. Content scope is exactly as
authorized. The design's `reports/PHASE_13_13A{1..4}_*_REPORT.md` pattern is
satisfied by the mandated filename.

## 3. Implementation summary (strictly within the allowlist)

### 3.1 Lowerer-only dispatch-site registry (`compiler/nexa-mir/src/lower.rs`)

- `DISPATCH_SITE_REGISTRY: &[(&str, &str, usize)]` — maps a dispatch-site
  callee (owner, name) to the argument position of its closure argument.
  Exactly one entry today: `("Handler", "new", 0)` — the generated
  `ui::Handler::new` constructor → its first callback argument.
- `mark_dispatch_site_closure(site, ops)` — looks the callee up in the
  registry and, when registered, computes the closure argument's `ClosureId`
  and inserts it into the new `dispatch_site_closures` set. The old
  constructor-name match at the `Handler::new` arm is replaced by a call to
  this helper; the `RuntimeOp::UiHandlerNew` emission order is unchanged.
- `MonoCtx::handler_event_closures` renamed to `dispatch_site_closures`
  (populated and consumed entirely inside `lower.rs`);
  `lower_closure_body` registers the event parameter as an initialized owned
  local only when the closure is in the registry set, and only parameter
  position 0, exactly as before.
- **The ownership rule is unchanged from ADR-0035:** only a registered
  closure's drop-needing by-value event parameter is scope-registered with
  an owned-at-entry drop flag; normal scope cleanup drops it exactly once;
  onward moves clear the flag. `ir.rs`/`verify.rs` are untouched; no
  diagnostic, message, or gate is added, removed or reworded.
- Adding a second registry entry **without** its own ADR remains forbidden;
  the registry doc comment records the four-part handoff rule (entry +
  matrix extension + ADR-0050 registry-table update, same PR) verbatim from
  ADR-0050 §Decision 3.

### 3.2 Matrix hardening (`compiler/nexa-codegen-c/tests/native_tests.rs`; additive only)

One additive test, `dispatch_site_registry_hardening_matrix_at_o0_and_o2`
(O0 and O2; C compiled with `-fsanitize=address,undefined`; run with
`ASAN_OPTIONS=detect_leaks=1:halt_on_error=1` and UBSan halt-on-error), plus
two tolerant C-body inspection helpers (`c_closure_bodies`, `nx_drop_calls`)
that parse the generated C (function signature/parameter list captured, so
forward declarations are distinguished from definitions and `_void` drop-glue
aliases are not counted as drops):

1. **Two `Handler::new` closures in one function**, both receiving
   drop-needing events — both owned-at-entry; each event dropped exactly
   once (expected stdout `EE`; per-closure-body exactly one `nx_drop_*`
   call each).
2. **A mixed Copy and a non-Copy event in the same component** (a single UI
   component `MixedEvents` with both dispatch sites in its `on mount` hook;
   rendered and asserted through `nx_ui_hook_invoke(... MOUNT)`): the Copy
   (`Usize`) parameter is **never** scope-registered (zero `nx_drop_*`
   calls in its closure body) and the non-Copy (String-payload `OwnedEvent`)
   parameter **is** (exactly one). Note on fixture design: a user `impl Drop`
   cannot be declared inside a UI source file in this tree — MIR verification
   rejects the generated `drop` function with `E0910` ("MIR function `drop`
   has no basic blocks") — so the non-Copy event carries ordinary String
   drop glue and drop-exactly-once is evidenced by ASan/LSan cleanliness and
   the C-body call count. This limitation is recorded, not fixed (out of
   scope; not an ownership-semantics defect of this change).
3. **An ordinary closure nested inside a marked callback** — the inner
   closure's parameter stays `Borrow`, is never scope-registered, and its
   ownership drop ledger is empty (no `nx_drop_*` call, no `bool` drop flag
   in its body); the marked callback still drops its event exactly once
   (stdout `ME`: the `M` marker prints from the marked body, the single
   `E` from the scope-exit drop).
4. **An event forwarded onward via a second `Handler::call` inside the
   callback** — ownership passes toward the nested dispatch; the forwarding
   callback performs no drop at its scope exit (the onward move clears the
   owned-at-entry flag), the receiving callback drops exactly once, and
   exactly one `E` totals across the chain.
5. **Stale/rejected path re-run** — `runtime/nexa-ui/tests/handler_abi_smoke.rs`
   (`handler_abi_stale_handles_panic_and_abort`, including the
   `EVENT_DROPPED`-exactly-once-before-abort assertion and
   `ADAPTER_INVOKED` absence) passes unchanged; the file was not edited.
6. **`EEE` exact-drop markers preserved** —
   `generated_owned_event_parameters_drop_exactly_once_at_o0_and_o2` re-run
   green at O0 and O2; assertions byte-identical (not edited).

## 4. Fail-before (or its honest absence) — recorded

Per ADR-0050 §Verification item 1, the canonical 9B.2 reproducer
(`PHASE_09_9B2_IMPL_B` `String::from("x")` shape) was fixed in 10.5c and is
not re-broken here: no new failing pre-impl case exists, and none was
manufactured. For the **new matrix cases**, pass-before was observed on a
detached worktree at the pre-implementation compiler (`4024969`, with only
the new test file copied in): `dispatch_site_registry_hardening_matrix_at_o0_and_o2 ... ok` (O0/O2). The matrix therefore records **pass-before/pass-after**; its
purpose is to pin behavior across the registry conversion and to protect
future dispatch sites. **No new latent bug was indicated.** The registry
conversion itself is behavior-preserving: identical assertions in the 10.5c
matrix test pass before and after, and generated code is unchanged in text
(the registry affects MIR-lowering bookkeeping only).

## 5. Pass-after — O0 and O2, ASan+UBSan, LSan

- New matrix test green at O0 and O2 in the session tree (and, as recorded,
  pass-before at `4024969`). Assertions are exact at the stdout, C-body and
  drop-count level (see §3.2).
- `generated_owned_event_parameters_drop_exactly_once_at_o0_and_o2`: green
  (`EEE`) at O0 and O2.
- `handler_abi_smoke`: 2/2 green (stale/rejected paths unchanged).
- Both workspace baselines green at the session tree (§1): 1268/0/128
  (1.97.0) and 1338/0/164 (1.100.1, doctests included).
- Handler-environment retention/destruction tests unchanged and green (the
  runtime-owned path was not touched; it re-ran inside both baselines).

## 6. Gates removed / narrowed / retained

**None removed; none narrowed; none reworded** — as designed (ADR-0050
§Gate removals; design §7). `ParamMode::Borrow` remains the default for
ordinary closure parameters (it is a default, not a fence). No `E0801`,
`E0920`, `E0201`, `E0913`, `E0915` or `E0412` site is touched; the
`state_enum_gate`, `state_interior_gate`, `enum_match_ownership`,
`partial_move_cleanup`, `owned_reassignment`, `state_one_shot_cleanup`,
`state_update_noncopy`, `ordinary_clone`, `native_tests` and
`handler_abi_smoke` suites are green in both baselines. No `E0920` site is
removed wholesale. No fence is lifted.

## 7. Commits (this session)

| Commit | Content |
|---|---|
| `be72409` | 13A-impl-4: accept ADR-0050 (P0.2) for this item only (docs-only) |
| `c9ceb89` | 13A-impl-4: ADR-0050 dispatch-site registry (lowerer-only) + matrix hardening (`lower.rs`, `native_tests.rs`) |
| `2b24002` | 13A-impl-4: docs — dispatch-site registry ownership contract (RUNTIME_API/STATE_MODEL §14.1, KLM P0.2) |
| `6a4ca54` | 13A-impl-4: report (`reports/PHASE_13_13A_IMPL_4_REPORT.md`) |
| (this commit) | 13A-impl-4: record observed CI at `6a4ca54` (green; `gh pr checks 49` exit 0) |

Pushed to `origin/arena/7debe82d-nexa` only; never force-pushed; no tag; no
release action; no history rewrite; PR #49 stays OPEN; merge is an owner
action.

## 8. Phase 13A completion summary (P0.1, P0.2, P0.3, P1.1)

Per the design (`docs/architecture/PHASE_13_13A_DESIGN.md`), with 13A-impl-4
this session, the four 13A items are now **closed or fenced exactly as
designed** — none unboundedly:

| Debt | ADR / session | Status | Evidence |
|---|---|---|---|
| P0.1 enum-match ownership | ADR-0047 / 13A-impl-1 | closed-with-evidence (bounded); fences ratified verbatim; per-item PD-2 wording unchanged (owner action) | evidence matrix re-run green |
| P1.1 static projected reinit | ADR-0048 / 13A-impl-2 | closed-with-evidence (bounded); verifier write-overlap `E0913` **narrowed** for the static full-overwrite/prefix/root case only | partial-move matrix green O0/O2 |
| P0.3 capture partial moves | ADR-0049 / 13A-impl-3 | closed-with-evidence (bounded); capture `E0920` **narrowed** to unsupported remainder | capture-sub-move matrix green O0/O2 |
| P0.2 Handler event dispatch | ADR-0050 / **13A-impl-4** | closed-with-evidence (bounded); mechanism now dispatch-site-driven registry; ordinary closure parameters stay `Borrow`; deferral ratified | registry matrix green O0/O2; 10.5c matrix green |

Retained across 13A (unchanged by this session): P0.1's State-operation gates
and `VariantField` match-only proof; P1.1's dynamic/`Deref`/`VariantField`/
user-`Drop` boundaries; P0.3's unsupported capture remainder; P0.2's
stale/rejected runtime drop path; the `ParamMode::Borrow` default; the
branch-join union rule; panic/abort cleanup exemption (`MEMORY_MODEL.md` §4).

**B-1 remains OPEN.** The 13A closure review — a separate, owner-commissioned
session that re-runs everything, updates `KNOWN_LIMITATIONS.md` /
`SECURITY_REVIEW.md`, and only then may record per-item PD-2 amendments — is
not authorized by, and not started in, this session.

## 9. Deferral ratification (recorded; revisit trigger intact)

The source-level *expected-type* closure-parameter mode inference in frozen
sema/HIR (propagating a by-value-owned mode into ordinary closure parameters
based on the receiving higher-order function's parameter mode) remains
**explicitly deferred and not authorized**. There is no in-tree by-value
erased dispatch site outside `Handler::call` today (`check_typed_call`
performs no ownership transfer across closure-typed calls); there is no
fail-before reproducer; and the change belongs to the 13C async-handler
workstream (X-29, `E0603`) or a future phase, where a second real dispatch
site (e.g. `Handler::new_async` behind the `nxr-async` profile) will make it
designable with evidence.

**Revisit trigger (verbatim from ADR-0050 §Revisit criteria):** a second
by-value erased dispatch site is proposed (e.g. `Handler::new_async` under
X-29/`E0603`, or any new runtime API moving values into user closures) ⇒
new registry entry + matrix extension **in the same PR**, and a scoping ADR
if sema/HIR mode inference is wanted. A freeze lift for the inference, if the
owner ever orders it, requires a **new** freeze-lift ADR naming exactly
`compiler/nexa-sema/src/check.rs` and `compiler/nexa-hir/src/lower.rs` — not
this ADR, and not a blanket lift. Evidence of an ordinary-closure-parameter
double-free/leak would be treated as reproduced-open: STOP and amend per
§Decision-4. Otherwise the deferred remainder may remain deferred
indefinitely; it is not a debt item with a silently passing status, and the
limitation entry keeps naming it. **The trigger was not fired in this
session and must not be fired casually later.**

Handoff rule (ADR-0050 §Decision 3, verbatim for the record): **any future
dispatch site that transfers ownership of an argument into a user closure
MUST (a) add its registry entry in the same PR, (b) extend this matrix, and
(c) update this ADR's registry table; missing any of the three is a
review-blocking omission.**

## 10. Handoff to Phase 13B / 13C / 13D (per `docs/architecture/PHASE_13_PLAN.md`)

Not started; this session stops at 13A-impl-4. What the next sub-milestones
inherit:

- **13B — Backend scale (Priority 1).** 13A does not depend on 13B and
  unblocks none of its gates (reactor, TLS, WebSocket); narrative ordering
  only (the release story prefers 13A green first). 13B's own entry requires
  an owner ADR approving the reactor design and the `libc`/no-`libc`
  decision and PD-7-recorded dependency choices; 13A's fences neither help
  nor hinder. No 13B artifact is touched here.
- **13C — UI/UX gaps (Priority 1).** 13A advances only the ownership-related
  prerequisites: a sound, registry-driven P0.2 dispatch mechanism is a precondition for any future `Handler::new_async` design review, and P0.3 capture completion removes a documented UI ergonomics fence. None of 13C's items is advanced or claimable: pending futures (needs 13B's reactor), TextField/`OQ-RND-05`, transitions/`OQ-ANI-03`, and async handlers (**X-29**, `E0603`, `nxr-async`) remain gated exactly as the plan records. Async handlers specifically: ADR-0050's registry is *not* authorization to add `Handler::new_async`; when it lands, X-29's classification tests are the gate, else recorded still-OPEN.
- **13D — Web renderer (Priority 2).** Unaffected by 13A-impl-4; 13D's gating questions (wasm32 target availability in-sandbox; Canvas-2D architecture ADR) are unchanged.
- **Closure review (required before Phase 13 progresses past 13A).** The 13A closure review is a separate owner-commissioned session: it re-runs both baselines, the full sanitizer matrix (including the new dispatch-site registry matrix), updates `KNOWN_LIMITATIONS.md`/`SECURITY_REVIEW.md` registers, and only then may per-item PD-2 amendments be recorded. 13A-impl sessions do not close Phase 13.

## 11. Observed CI (check-runs API, per head)

Observed after pushing `6a4ca54` (the report head). Check-runs API at
`6a4ca54` (`repos/mkl745/Nexa/commits/6a4ca547f9b5e857f59eceee82ac720c2f1a5189/check-runs`,
all runs): **26 runs, both event groups, all `success`; `OQ-3` `skipped` ×2
(by design, manual/opt-in); zero non-success conclusions other than those two
by-design skips.** Per-event group:

- push: Docs/Links `52238306814`; `Nexa Release Gates` `52238306860`;
  `Nexa CI` `52238312272` — every gate `success` (MSRV floor 1.97.0,
  OQ-1 1.100.1, Reproducibility, Sanitizers, Supply chain, SBOM, Workflow
  hygiene, Interop, Docs, Android 9G build/APK + Canvas + shaped-text jobs).
- pull_request: Android 9G Integration `52238312312` (API 26/30/31/35,
  NDK r28+, debug APK), `Nexa CI` `52238312361` — all `success`; OQ-3 `skipped`.

`gh pr checks 49` at `6a4ca54`: **exit 0 — 15 `pass` + 1 `skipping` (OQ-3)**
(the Android integration jobs appear under the pull_request event group and
are counted in the 26 check-runs above). PR #49 stays OPEN; merge is an
owner action; no release action was taken.

## 12. Non-claims (preserved)

No general closure-parameter ownership claim (ordinary parameters stay
`Borrow`; expected-type inference is deferred, §9); no second dispatch-site
claim exists or is implied; no `Handler::new_async`/`nxr-async`/X-29 claim
(X-29 and A-12G-07 stay OPEN); no `E0603` change; no PD-2 progression
(per-item sign-off only; B-1 stays open); no PD-11 lift consumed (zero);
F-12D-04/PD-14 untouched (no parser file in the diff; no escalation trigger
fired); no OQ resolved; no release, tag, RC, renderer, performance,
platform, certification, production-readiness or comparative claim; no
memory-safety wording upgrade; panic/abort cleanup remains exempt per
`MEMORY_MODEL.md` §4; the sanitizer evidence covers the named fixture paths,
not the whole language; no frozen-stage file was edited; no test was
weakened, deleted, quarantined or re-ordered (one additive test; all
existing assertions retained verbatim).

---

*Stop line: 13A-impl-4 only. No 13A closure review, no 13B/13C/13D, no
release action is authorized or implied by this report.*
