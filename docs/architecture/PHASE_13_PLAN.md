# Phase 13 Plan — Multi-Platform, Production Foundation, Ecosystem (Owner Initiative)

> **Status of this document:** *planning only* — committed in the Phase
> 12-post-RC owner session (2026-12-27). **No Phase 13 implementation is
> authorized by this file.** Phase 13 is **not** part of the Master Prompt's
> twelve-phase plan; it is an owner-selected initiative that starts only
> under its own brief, sub-milestone by sub-milestone, each with the gates
> defined here. Nothing in this plan lifts a freeze, closes a PD, resolves
> an OQ, accepts a residual risk, or authorizes a new crates.io dependency
> (PD-7 applies at execution time). Phase 13 starts with **13A** and stops
> after its own closure report; do not pull any sub-milestone work into the
> RC-formation commits.
>
> **Prerequisites read on disk before acting on this plan:**
> `reports/PHASE_12_REPORT.md`, `reports/PHASE_12_12H_REPORT.md`,
> `docs/release/{RELEASE_READINESS,SECURITY_REVIEW,PERFORMANCE_REPORT,
> SUPPORTED_FEATURES,KNOWN_LIMITATIONS,COMPATIBILITY_MATRIX,
> REPRODUCIBLE_BUILDS,PHASE_12_DECISIONS}.md`, `docs/release/RC_0_1_0_RC1.md`,
> `docs/compiler/CORE_DEBT_PLAN.md`, `docs/NEXA_MASTER_PROMPTS.md` (Stage 7,
> Part V format), `docs/architecture/PHASE_11_PLAN.md` and
> `docs/release/PHASE_12_PLAN.md` (rigor templates).
>
> **Version of record:** written against `arena/7debe82d-nexa` @ the
> closure-session head lineage rooted at `9d9814b` (source-only RC
> `v0.1.0-rc.1`, PR #49). Line numbers drift; cite by section, not by line.

## 1. Standing constraints inherited (in force until this plan says otherwise, and even then only via a PD/owner decision)

- **PD-1** — source-only RC; no publication, signing, provenance or registry work is authorized by this plan.
- **PD-2** — memory-safety claims stay fenced (P0.1/P0.2/P0.3/P1.1 + E0920) until 13A closes the debts item-by-item with evidence and the owner expands the claim.
- **PD-3** — security dispositions follow the signed standard; Critical/High accepted residual risk requires explicit `Owner-approved PD-3-R<N>` lines; none exist today and none may be invented.
- **PD-4** — Wasmtime/WASI 0.3 unavailable (`E0846`); plugin execution stays reference-only/non-default. Phase 13 does **not** schedule plugin execution work (see §9). A Wasmtime crate fetch is *not* authorized by this plan.
- **PD-5** — llvm/Cranelift are post-RC; **13G requires its own ADR and PD-5 revisit** before any backend work.
- **PD-6/PD-7** — no signing/provenance/publication; no new crates.io deps without explicit owner authorization (per item, at execution time).
- **PD-9** — physical devices and macOS/Windows runners remain unavailable/unverified here; no device claim is authorized by this plan. Every Apple-lane sub-milestone is resource-blocked, not "planned-done".
- **PD-10** — `nexa fmt` fail-closed refusal remains; no commented input may reach a formatter path that drops trivia.
- **PD-11** — frozen front end (parser/sema/HIR) stays frozen. **13A and 13N each require their own freeze-lift ADR(s) approved by the owner before any edit to those crates.** Reading that approval as granted is not permitted.
- **PD-12** — benchmark results from substitute profiles may not declare HW-* targets met; 13H inherits this.
- **PD-13** — optional-dependency universal locking stands; do not regress it.
- **PD-14** — F-12D-04 stays **Medium**; escalation triggers remain armed; 13N is the only scheduled disposition path and it is blocked on the same freeze-lift as 13A.
- **ADR-0018/ADR-0019** — thread-per-connection / blocking-I/O-only policy is the **current** policy; 13B must amend it via a new ADR. Do not silently change concurrency behavior.
- **F-12D-03/06, W11-G1..G7, H-3/H-4/H-5, A-12G-07, R3** — all remain open until their dispositioned sub-milestone (or owner action) closes them, in that order.
- **Tests are never weakened.** Frozen crates are never edited without the specific freeze-lift ADR. Force-push never happens. `main` is never pushed to by Phase 13 agents.

## 2. How to read this plan; status vocabulary (Contract §15)

Phase 13 keeps the Contract §15 status ladder. A sub-milestone is:

- **PASSED** — all of its exit gates met with cited evidence at one head; baselines green on both toolchains (1.97.0 MSRV, 1.100.1 pinned incl. doctests); reports + docs updated; CI green with observable run ids.
- **PASSED_WITH_DOCUMENTED_LIMITATIONS** — gates met except declared, owner-accepted limitations with owners + expiries; the limitations section is non-empty and auditable.
- **INCOMPLETE** — work started but gates not met; named blockers; no completion claim.
- **BLOCKED** — external/owner precondition missing (runner, device, token, PD decision); no silent work-around.
- **BLOCKED-PD-N** — blocked specifically on PD-N (e.g., 13G BLOCKED-PD-5, 13N BLOCKED-PD-11).

A **phase closure** (13Z consolidation, if the owner commissions one) follows
the same vocabulary at phase scale; the final closure report uses the
21-section Part V format.

## 3. Owner-selected themes and recommended priority order

Priority 1 — **Production-grade foundation** (13A, 13B, 13C)
Priority 2 — **Multi-platform** (13D, 13E, 13F)
Priority 3 — **Performance & ecosystem** (13G, 13H, 13I, 13J)
Priority 4 — **Debt cleanup & housekeeping** (13K, 13L, 13M, 13N)

Rationale: 13A unblocks the gates of 13B/13C (their async/UI work presumes
the ownership fences can be lifted safely) and is the only path to expanding
the memory-safety wording honestly. 13D precedes 13E/13F because Web is
fully CI-testable on Linux with no Apple toolchain. 13G precedes 13H
because honest benchmarking wants the compiled-codegen surface stable, not
because Flutter/Kotlin comparisons are otherwise forbidden (see §5.13H —
Stage 7 imposes method; it does not prohibit measurement). Priority-4
items are independent and slot into any order; 13K and 13L are the cheapest
high-value wins and may land first if the owner wants early hygiene.

**Assumed next-sub-milestone order (owner decision, 2026-12-26, 13A closure
session; additive; revisable by the owner at any time — this records an
assumption, not a commitment):**

```text
13C-textfield (OQ-RND-05; see §5.13C)
  → 13C-animations (OQ-ANI-03; §5.13C)
  → 13B (async reactor + TLS + WebSocket; §5.13B)
  → 13C-pending-future (needs 13B; §5.13C)
  → 13D (Web renderer; §5.13D)
  → 13E/13F (iOS / Desktop renderers; §5.13E, §5.13F)
  → 13G/13H (LLVM/Cranelift; benchmarks; §5.13G, §5.13H)
  → 13I/13J (registry foundations; docs; §5.13I, §5.13J)
  → 13K–13N (housekeeping; §5.13K–§5.13N)
```

Rationale (recorded verbatim from the owner decision): 13C-textfield and
13C-animations are self-contained, fast, and directly improve UI/UX (forms,
transitions); 13B is the largest backend gap and needs its own ADR
superseding ADR-0018/ADR-0019; 13C-pending-future depends on 13B. This
order does not lift or weaken any fence, gate, or dependency recorded
below; each commissioned sub-milestone remains individually owner-gated.

## 4. Sub-milestone graph

```text
                        ┌────────────────────────────────────────────┐
                        │  13K (A-12G-07) · 13L (deny.toml) · 13M     │  independent housekeeping;
                        │  (W11-G1..G3 + owner actions)               │  run in parallel, any time
                        └────────────────────────────────────────────┘

   ┌────────────────────────────────────────────────────────────────┐
   │ 13A Core debts full closure (freeze-lift ADRs; PD-2/PD-11/PD-14) │
   └───────┬───────────────────────────────────────┬─────────────────┘
           │ unlocks 13B/13C gates                  │ revisits PD-11
           ▼                                        ▼
   ┌───────────────┐                       ┌──────────────────┐
   │ 13B Backend   │ ─────────────────────►│ 13N F-12D-04     │ (13N lands only with a
   │ scale (reactor│                       │ parser depth     │  13A-era freeze-lift)
   │ + TLS + WS)   │                       └──────────────────┘
   └───────┬───────┘
           ▼
   ┌─────────────────────────────────────────┐
   │ 13C UI/UX gaps (pending future, TextField│  (needs 13A claim + 13B reactor)
   │ sync, transitions, async handlers)        │
   └───────┬─────────────────────────────────┘
           ▼
   ┌───────────────┐   ┌──────────────┐   ┌───────────────┐
   │ 13D Web       │   │ 13E iOS      │   │ 13F Desktop   │   (13D first: CI-testable;
   │ renderer      │   │ renderer     │   │ renderer      │    13E needs macOS + PD-9)
   └───────────────┘   └──────────────┘   └───────────────┘
           │
           ▼
   ┌───────────────┐                       ┌────────────────────┐
   │ 13G LLVM or   │ ──(ADR + PD-5 lift)──►│ 13H Bench vs       │
   │ Cranelift     │                       │ Flutter/Kotlin     │ (fair-conditions method,
   └───────────────┘                       │ (Stage 7; needs    │  not comparative claims)
                                            │  H-3 corpus, H-5)  │
                                            └────────────────────┘

   ┌───────────────┐   ┌───────────────────────────────────────────┐
   │ 13I Registry  │   │ 13J Docs/tutorials/community onboarding    │ (after 13D–13H settle
   │ foundations   │   │ (docs-only, still no publication)           │  or in parallel, docs-only)
   └───────────────┘   └───────────────────────────────────────────┘
```

**Independence note.** 13K/13L/13M/13N and 13J are execution-independent of
the foundation track. 13D depends on the UI runtime (Phase 09) not on 13A
semantics, but is scheduled after 13C to avoid re-benching a moving target;
it may be pulled earlier by owner decision. 13E may never start before the
external resource (§9.1) exists; it is `BLOCKED-resource` by default.

## 5. Sub-milestone definitions

> **Gate vocabulary.** Every gate names: (a) tests that must exist and pass
> (no weakened tests, no deleted tests); (b) CI evidence required (observable
> run id or "committed-only, run unobserved"); (c) docs that must be truthful
> at handoff. "Green" is always quoted with a run id or explicitly marked
> unobserved.
>
> **Baselines.** Entering Phase 13, the baselines are 1.97.0: **1,248
> passed / 0 failed / 128 targets** and 1.100.1: **1,318 passed / 0 failed /
> 164 targets** (verified 2026-12-27 on this lineage; see the session
> report). Any count change in any sub-milestone must be explained per suite.
>
> **Hard fence carried:** parser/sema/HIR are frozen unless the sub-milestone
> *is* the freeze-lift (13A, 13N) — nothing else may touch them.

### 13A — Core debts full closure (Priority 1; the keystone)

- **Scope (bounded).** Close the four fenced Core debts tracked in
  `docs/compiler/CORE_DEBT_PLAN.md`: **P0.1** (enum `match` on non-Copy
  payloads — double-free on drop + owned wildcard/partial leaks;
  ADR-0034 covers the narrow match arm only), **P0.2** (owned event leaked
  on successful closure dispatch), **P0.3** (one-shot UI closures leak their
  captured environment after last dispatch), **P1.1** (partial-move drop
  state). Expand the memory-safety wording **only** for each item closed, with a
  per-item evidence matrix (exact-drop counters, ASan/UBSan, drop-order
  fixtures) attached to each ADR acceptance. Keep the transition gates: E0920
  sites are removed **per item**, never wholesale; `OQ-UI-*`/`E0920` docs are
  updated as items close. **Revisit PD-11** with one narrow freeze-lift ADR
  per owning crate (parser/sema/HIR as applicable per item — do not bundle).
- **Dependencies.** Owner approval of the freeze-lift ADRs (recorded as PDs
  or ADR acceptances). No code runs ahead of them.
- **New/updated modules.** `compiler/nexa-mir` ownership/drop elaboration,
  `compiler/nexa-codegen-c` drop-glue, `runtime/nexa-ui` (P0.3), frozen
  crates only behind their ADR. MIR golden tests updated with review.
- **Exit gates.** (1) Per-item exact-drop/leak evidence (pre-image counters
  at zero, sanitizer-clean generated C); (2) both baselines green; new
  regression tests fail pre-fix/pass post-fix per item; (3) E0920 fence list
  updated only for proven items; (4) `KNOWN_LIMITATIONS.md` updated in
  place; (5) SECURITY_REVIEW.md register updated; (6) CI green with run ids.
- **Non-goals.** No language feature work; no PD-2 wholesale claim; no
  partial-credit milestone marked "done".
- **Status risk.** `BLOCKED-PD-11` until the freeze-lift ADRs are approved.
- **13A design (design + ADR drafts only, 2026-12-26).**
  `docs/architecture/PHASE_13_13A_DESIGN.md` records the per-debt design, the
  four Proposed ADR drafts (ADR-0047…ADR-0050), the execution order
  (13A-impl-1..4) and the binding handoff rules. No 13A-impl work and no ADR
  acceptance is authorized by that document or by the drafts; acceptance
  happens per debt inside its own 13A-impl session. (Additive clarity
  pointer; no technical change to this section.)
- **13A closure (2026-12-26; 13A-closure session).**
  **Complete (13A-impl-1..4 closed at a16dc36; see `reports/PHASE_13_13A_REPORT.md`).**
  All four debts closed-with-evidence under bounded contracts per the design
  (P0.1 ADR-0047; P1.1 ADR-0048; P0.3 ADR-0049; P0.2 ADR-0050); frozen
  crates untouched (zero parser/sema/HIR diff vs the 13A-design head
  `992d539`); both baselines re-verified at the closure head (1.97.0:
  1,268/0 across 128 targets; 1.100.1: 1,338/0 across 164 targets); zero
  gates removed or reworded (P1.1's verifier write-overlap `E0913` narrowed
  for the static full-overwrite/prefix/root case per ADR-0048; P0.3's
  capture `E0920` narrowed to the unsupported remainder per ADR-0049 —
  both per their accepted ADRs); B-1 remains open; no PD-2 wording was
  amended (per-item owner sign-off only, not authorized); `SECURITY_REVIEW.md`
  was not updated by the closure session (not authorized); no OQ was
  resolved. See `reports/PHASE_13_13A_REPORT.md`. (Additive status
  pointer; no technical change to this section.)

### 13B — Backend scale (Priority 1)

- **Scope (bounded).** (1) Supersede ADR-0019's blocking-I/O-only policy
  with a new ADR: **async reactor** for Linux (epoll) and macOS (kqueue),
  implemented as a **narrow `unsafe` carve-out** (raw `extern "C"`
  declarations — **no `libc` dependency exists today and none may be added
  without PD-7 authorization**; alternatively the owner may authorize the
  `libc` crate explicitly). The carve-out extends the
  `tools/security/unsafe_inventory.py` baseline with per-call-site
  justifications and F-12D-03 obligations satisfied file-by-file. (2)
  **TLS termination in the HTTP server** (system OpenSSL boundary as
  today; SNI/hostname verification on by default; no certificate file
  pathing beyond explicit config; min TLS 1.2, no fallback). (3)
  **WebSocket (RFC 6455)** minimal server: handshake, text/binary frames,
  ping/pong, close — opt-in, negotiated upgrade, `403` on non-upgrade
  paths; no subprotocol auto-negotiation without review. (4) **Keep
  thread-per-connection fallback** selectable by config; reactor is not a
  forced replacement. (5) Feed the H-4 incremental-granularity finding
  into the ADR-0010 scope discussion (note only; not a rewrite).
- **Dependencies.** 13A (not strictly technically, but the fences and the
  release narrative both want 13A first); owner ADR approving the reactor
  design and the unsafe carve-out; PD-7 decisions recorded per dependency.
- **Exit gates.** Reactor correctness suite (incl. partial reads/writes,
  EAGAIN, hangup races); bounded-thread soak vs baseline parity run;
  TLS handshake e2e (system trust + `with_ca_file`); WebSocket conformance
  vectors (handshake 101/400 paths, frame round-trips, close semantics);
  ASan/UBSan on generated C unaffected; both baselines green; ADR-0018/0019
  supersession recorded; `SECURITY_REVIEW.md` boundary table updated.
- **Non-goals.** No kqueue verification in-sandbox (no macOS — see §6);
  no throughput superiority claim without 13H method; no removal of
  thread-per-connection.
- **13B closure (2026-12-29; 13B-closure session).** **Complete
  (13B-impl-1..5 closed at 4ef362a; see `reports/PHASE_13_13B_REPORT.md`).**
  Audit-and-handoff only — no code change by the closure session; both
  baselines green at the closure head; frozen crates untouched; CI green
  at `4ef362a` with observed run ids (Nexa CI `52496249547`, Release
  Gates `52496249377`, PR runs `52496258813`/`52496258770`/`52496258865`);
  ADR supersession (PD-28) and tier-1 inventory refresh verified on
  disk; contract §15 primary status PASSED for the sub-milestone (root
  causes of documented limitations in the report; phase 13 not closed).
  13H benchmark explicitly deferred (no throughput claim has ever fired).
  Next sub-milestone is **13C-pending-future** (13C items (1) and (4) —
  Nexa-level pending future, now unblocked by 13B's reactor/TLS/WS, and
  async UI handlers per STATE_MODEL §18); not started; commission
  required (see report §12). (Additive status pointer; no technical
  change to this section.)

### 13C — UI/UX gaps (Priority 1)

- **Scope (bounded).** (1) **Nexa-level pending future** via real async
  I/O (unblocks `await` on runtime futures; requires 13B's reactor for
  runtime sources; first ship may be timer/I/O-bound futures only). (2)
  **TextField state synchronization per `OQ-RND-05`** (the 9E `value`
  semantics gap — the contract-forbidden disabled/value path from
  ADR-0024): controlled `value` reaching semantics, focus/IME behavior,
  two-way sync with `State<String>`. (3) **Animated transitions per
  `OQ-ANI-03`** — additive `list_version` bump of the DisplayList
  (`PushTransform`/`PopTransform`/`PushOpacity`/`PopOpacity`) with
  host-frame-tick plumbing (Android:Choreographer path noted; iOS
  explicitly not claimed). (4) **Async UI handlers** — `Handler::new_async`
  wired behind the `nxr-async` profile with Core `Send` classification per
  STATE_MODEL §18 (**X-29**, E0603). Fences hold until their item closes.

- **TextField sync status (2026-12-26, 13C-textfield session).** Item (2)
  is **delivered**: OQ-RND-05 resolved by ADR-0051 — write-then-dispatch
  (`dispatch_input`, fail-closed `ValueNotWritten`) + explicit one-shot
  resolution map (`UiRuntime::resolved_text_values`,
  `build_scene_with_values` / `build_semantics_with_values`); the default
  builders are unchanged (`value: None`). Evidence:
  `reports/PHASE_13_13C_TEXTFIELD_REPORT.md`; six ordering/semantics tests in
  `nexa-ui/tests/textfield_value_sync.rs`. Android JNI/EditText keystroke
  wiring and IME composition policy remain deferred (9G / Phase 10);
  OQ-A11Y-02 (`disabled`) remains DECIDED not-MVP-4. Items (1), (3), (4)
  remain pending 13B / `OQ-ANI-03` / X-29 respectively. 13C itself is
  **not** closed — remaining items keep their commission requirements.
- **13C-animations status (2026-12-26, this session).** Item (3) OQ-ANI-03 is
  **resolved**: additive `list_version` v2 with `PushTransform`/
  `PopTransform`/`PushOpacity`/`PopOpacity` (ADR-0052; accepted for this item
  only). v1 lists are byte-identical; v2 composition paints in NA §5.2 order
  and inverse-maps translation scopes for hit testing. Host-frame-tick
  Choreographer wiring was NOT added (host pump, out of scope); iOS not
  claimed. Evidence: `reports/PHASE_13_13C_ANIMATIONS_REPORT.md`.
  Items (1) and (4) remain pending 13B / X-29 respectively.
- **13C-pending-future pointer (2026-12-29, 13B-closure session).**
  With 13B complete at `4ef362a` (see `reports/PHASE_13_13B_REPORT.md`),
  the next commission is **13C-pending-future** — items (1) Nexa-level
  pending future (requires 13B's reactor for runtime sources; first ship
  may be timer/I/O-bound futures only) and (4) async UI handlers
  (`Handler::new_async`, Core `Send` classification per STATE_MODEL §18 —
  **X-29**). Not started; owner commission required. Fences hold until
  their item closes. (Additive pointer; no technical change to this
  section.)
- **13C-pending-future design (2026-12-29, 13C-pending-future-design
  session).** `docs/architecture/PHASE_13_13C_PENDING_FUTURE_DESIGN.md`
  records the design for items (1) and (4) only: pending future as a
  runtime-produced, unnameable await child (timer-pump suspension, impl-1;
  optional reactor-bridged I/O readiness, impl-3 if separately
  commissioned); `Handler::new_async` enablement for rule-H closures with
  a frame-construction fix in MIR/codegen only (no frozen-stage edit
  required, impl-2); `Send` scope decision = single-threaded UI task
  scope (X-29 unchanged, E0603 unchanged; Option C designed, unscheduled);
  OQ-UI-20 **deferred** (documented limitation; first-class async state
  NOT in v0.1; exact wording in design §6, ratification pending owner).
  ADR-0055/ADR-0056/ADR-0057 are **Proposed**; execution order
  13C-pending-future-impl-1..4 + closure; owner decisions required
  (design §13). No code exists; nothing is accepted; items (1) and (4)
  remain open. (Additive pointer; no technical change to this section.)
- **13C-pending-future status (2026-12-29, 13C-pending-future closure
  session).** The 13C-pending-future sub-phase is **COMPLETE** for its
  commissioned scope (impl-1 + impl-2) at head `6230ded`; CI green at the
  PR head **observed** (Nexa CI `52589358065`, Android 9G `52589358076`,
  Nexa Release Gates `52589358078` — all `success` at
  `6230deda17da2f1226cadb00028ec7ba22925222`; MSRV floor 1.97.0 and OQ-1
  1.100.1 `pass`; OQ-3 skipped by design). Local re-verification at
  `6230ded`: workspace `cargo test --workspace` (1.100.1) = **1376 / 0**
  across **176** groups (0 ignored); feature suites reactor 84/0,
  ws 134/0, tls 89/0, tls+ws+reactor 158/0; `unsafe_inventory.py
  --check` = **97 sites / 37 crates** (Δ0); zero frozen parser/sema/HIR
  diff vs `82a9086`; `Cargo.lock` unchanged. Closure audit report:
  `reports/PHASE_13_13C_REPORT.md`. Primary status per Contract §15:
  **PASSED_WITH_DOCUMENTED_LIMITATIONS** for the sub-phase only.
  **impl-3 (reactor I/O readiness futures) remains DEFERRED (PD-31);
  impl-4 (Send codification; STATE_MODEL §18 CONFIRMING edit;
  UI_CAPABILITY_INVENTORY) NOT STARTED — separate commission(s); X-29
  OPEN/BLOCKED; E0603 unchanged; OQ-UI-20 DEFERRED; the UI-docs gate
  of plan §5.13C is therefore NOT marked met.** Phase 13 is **not**
  closed. Next sub-milestone per the assumed order: **13D (Web
  renderer)** — not started; owner commission required. (Additive
  status pointer; no technical change to this section.)
- **Dependencies.** 13A (claim and fence state), 13B (runtime async I/O),
  owner confirmation of the DisplayList v2 bump.
- **Exit gates.** Pending-future e2e (spawn timer → `await` → state);
  TextField two-way sync tests incl. semantics snapshot; transition
  golden-frame tests (host CPU frame-pipeline timing); async-handler
  dispatch tests incl. Send-refusal negatives; both baselines; UI docs
  updated (`UI_CAPABILITY_INVENTORY.md`, `STATE_MODEL.md` §18); Android
  emulator leg re-run if touched (A-12G-07 fixed or record unchanged).
- **Non-goals.** No iOS frame-tick claim; no 60fps device claim; no
  `OQ-A11Y-*` closure by implication; X-29 is resolved only when its
  classification tests pass, else recorded still-OPEN.

### 13D — Web renderer (Priority 2; first multi-platform step)

- **Scope (bounded).** WebAssembly **Canvas 2D** renderer for the Nexa UI
  runtime (`nxr-web` or equivalent): compile target investigation **first**
  (`wasm32-unknown-unknown` std availability in this offline sandbox is a
  **gating unknown** — if the pinned toolchain lacks the wasm std, the
  fallback candidates are (a) `clang --target=wasm32` emitting C11-backed
  `.wasm` driven by a JS host, or (b) owner-authorized dependency work
  (wasm-bindgen/web-sys — PD-7). No decision is pre-made here). Canvas 2D
  drawing of the DisplayList; DOM embedding; keyboard/pointer events;
  headless smoke in CI (node-canvas or a DOM-shim — availability checked
  in the first step; absence is `BLOCKED-resource`, not a stub). Text
  rendering via bundled vendored shaper subset limited to the supported
  codepoint set (no missing-glyph substitution claims).
- **Dependencies.** Owner approval of the architecture ADR (this is a new
  rendering platform; scope that plainly). UI runtime stable (Phase 09/10).
  Not dependent on 13E.
- **Exit gates.** Architecture ADR; DisplayList→Canvas golden tests;
  headless CI smoke producing pixel-buffer snapshots; keyboard/pointer
  event round-trip tests; same-source-parity smoke vs Android Canvas
  semantics where applicable (subset, no parity claim); both baselines;
  docs: `docs/ui/WEB_RENDERER.md` with explicit supported subset.
- **Non-goals.** No accessibility parity claim; no IME/x11 claim; no
  release/packaging of the artifact; no claim of feature parity with any
  commercial web framework.
- **13D design pointer (2026-12-29, 13D-design session).**
  `docs/architecture/PHASE_13_13D_WEB_RENDERER_DESIGN.md` records the
  design for 13D only: Canvas 2D + DOM native-leaf overlay; a **pull**
  (command-buffer) boundary (wasm exports safe functions; JS painter;
  no wasm-bindgen/web-sys; **zero new crates.io deps; zero new unsafe
  sites**; workspace `unsafe_code = "forbid"` inherited); text via
  per-cluster Canvas `fillText` over a closed Latin/Greek/Cyrillic
  subset with fail-closed `TextPlaceholder` otherwise (no re-shaping);
  rAF-driven integer-ms `AnimationClock` host clock (no browser
  animation delegates); a11y as an additive ARIA projection (no parity
  claim); verification = node recording-shim goldens + host unit tests
  in this environment, pixel-snapshot leg **BLOCKED-resource** (owner
  decision required for node-canvas or Playwright in CI); wasm32
  `wasm32-unknown-unknown` std availability **verified** (1.97.0 wheel;
  probe build of `nexa-ui` OK; 1.100.1 wheel lacks it — CI rustup leg
  proposed). ADRs **0058/0059/0060 Proposed** (owner acceptance needed
  before 13D-impl-1); impl **not started**; the plan's pixel exit gate
  is **not met** and is not rounded up. Evidence:
  `reports/PHASE_13_13D_DESIGN_REPORT.md`. Not dependent on 13C
  impl-3/impl-4 (deferred/unstarted). (Additive pointer; no technical
  change to this section.)
- **13D status (2026-12-30, 13D-impl-5 closure session).** The 13D
  sub-phase is **COMPLETE for the commissioned scope** (impl-1..impl-5)
  at head `0005c70` (+ the impl-5 closure commit `reports/PHASE_13_13D_REPORT.md`);
  CI observed green at the 13D heads — impl-1 `515c6e1` (with one recorded
  Sanitizers single-execution environment-flake failure, siblings passed),
  impl-2 `59f38d5`, impl-3 `fafb6f5` (`28381cb` report head: all five
  green), impl-4 `8be7cde` (both push workflows + PR workflows green;
  **Android 9G API-35 red once — signature-classified emulator flake at
  `8be7cde`, green at `2cc49ff`/`0005c70` with zero code change**), impl-4
  report heads `2cc49ff` and `0005c70` (**all five runs green**). Pixel
  gate is **CI-authoritative only (PD-38)**; no local pixel claim exists.
  Parity smoke is subset-scoped, **no parity claim** (§4 of the closure
  report: the shared Android/web fixture corpus named in D5/D6 was never
  commissioned; parity = identity of implementation + both-hosts CI
  green). Normative docs: `docs/ui/WEB_RENDERER.md` (impl-4). Sub-phase
  closure audit: `reports/PHASE_13_13D_REPORT.md`. **Phase 13 is NOT
  closed.** Next sub-milestone per the assumed order: **13E/13F**
  (Priority 2) — 13E (iOS) is **BLOCKED-resource** (macOS runner + Xcode
  + simulator; owner authorization required; PD-9 in force); 13F
  (Desktop, Linux first) is the next eligible item, gated by a first-step
  availability check (Linux CI display-less smoke: Xvfb/headless
  framebuffer; Wayland/X11 choice recorded in an ADR; PD-7 for any
  candidate crate). Owner commission required — this status line starts
  nothing. (Additive status pointer; no technical change to this
  section.)

### 13E — iOS pixel renderer (Priority 2; resource-blocked)

- **Scope (bounded).** `nxr-mobile-ios` Canvas/CoreGraphics renderer behind
  the existing renderer interface; Metal is out of scope for v1; simulator
  on macOS runners only (PD-9 remains: **no device claim**).
- **Dependencies.** **macOS runner (GitHub `macos-*` job or self-hosted) +
  Xcode + iOS Simulator; owner authorization of the runner cost; PD-9 stays
  in force (simulator ≠ device) unless the owner provisions a device.**
- **Exit gates.** Simulator-launch screenshot diff tests (golden) on the
  runner; build gate in CI for the iOS crate; both baselines native legs
  (Linux) unchanged; docs: `docs/ui/IOS_RENDERER.md` with explicit
  "simulator-only" status banner.
- **Status risk.** `BLOCKED-resource` until the runner exists. **Never
  reported as verified otherwise.**

### 13F — Desktop renderer (Priority 2; Linux first)

- **Scope (bounded).** Linux desktop renderer v1: software-drawn
  framebuffer to a window (design ADR must choose among: direct X11 via
  raw protocol bytes, Wayland via `libwayland` FFI (needs system lib;
  availability check in first step), or a minimal winit-class shim —
  **no crates are pre-authorized; every candidate needs PD-7 or zero-dep
  FFI**). Wayland vs X11 pick recorded with reasons; macOS/Windows
  explicitly out of scope for this sub-milestone.
- **Dependencies.** Linux CI with display-less smoke path (Xvfb or
  headless framebuffer capture; availability verified first or
  `BLOCKED-resource`). UI runtime stable.
- **Exit gates.** ADR; golden-frame smoke on the headless display;
  keyboard/pointer dispatch tests; both baselines; docs:
  `docs/ui/DESKTOP_RENDERER.md` (Linux v1 support level; other desktop
  OSes explicitly `planned`).
- **Non-goals.** No Wayland/X11 parity claim; no packaging (deb/rpm/AppImage
  out of scope); no GPU claim (software framebuffer only).
- **13F-design status (2026-12-31).** Design + display-less feasibility
  check complete and committed (`reports/PHASE_13_13F_DESIGN_REPORT.md`);
  ADR-0061 (X11-first display) / ADR-0062 (software backend) / ADR-0063
  (text pipeline) drafted as **Proposed only** — no acceptance, no code,
  no impl commissioned. Local sandbox cannot run Xvfb/weston (not root;
  debian repos unreachable; no display libs/headers); the display leg is
  CI-authoritative in effect (GitHub `ubuntu-latest` ships Xvfb — image
  lists, linked in the report §4); if that leg cannot provision in CI it
  is `BLOCKED-resource`, never silently green. Two new crates.io deps are
  **proposed for owner sign-off (PD-7): `x11rb 0.14.0`, `swash 0.2.11`** —
  nothing added to `Cargo.lock`; zero-dep fallbacks documented in the
  ADRs. 13F remains **not started**; macOS/Windows stay `planned`-only.
  (Additive status pointer; no technical change to this section.)
- **13F-closure status (2026-12-31, 13F-impl-4 closure session).** The 13F
  sub-phase is **COMPLETE for the commissioned scope** (impl-1..impl-4) at the
  13F-impl-4 closure head (normative doc commit `d077444`; closure audit
  commit `26e8421`; this status line on top). Normative consumer doc:
  `docs/ui/DESKTOP_RENDERER.md` (design remains the rationale). CI observed
  green at the implementation heads — impl-1 report head `6498ddf`, impl-2
  `edb5990`, impl-3 evidence head `75fff18` and closure head `45e23bb` (all
  runs green at `45e23bb`, incl. the `13F desktop (xvfb-run)` leg with the
  `clicks=1` grep and the golden re-check); the impl-4 heads are docs-only,
  re-verified locally (tests 48/48, clippy exit 0 on both pinned channels,
  golden match `c23f0e9c79cdf1ee` regenerated exactly once at impl-2 as a
  reviewed act, unsafe 106/39 Δ0, frozen stages zero diff, `Cargo.lock` zero
  `source =` additions). Parity: structural + bit-identical geometry holds
  **by construction** (no shared corpus commissioned; design F14 deferred);
  pixel/text-rasterization/AT-SPI/window-decorations claims are documented
  non-claims (normative doc §6–§9). Sub-phase closure audit:
  `reports/PHASE_13_13F_REPORT.md`. **Phase 13 is NOT closed.** Next
  sub-milestone per the assumed order (§3): **13G (LLVM or Cranelift backend;
  Priority 3)** — not commissionable without an owner decision: it requires
  its own ADR **and a PD-5 revisit** before any code (§5.13G). 13H
  (benchmarks vs Flutter/Kotlin; Stage 7 method) follows 13G; 13E (iOS)
  remains BLOCKED-resource (PD-9 — no macOS runner/Xcode/simulator; owner
  authorization required); 13C impl-3/impl-4 remain deferred (PD-31);
  13I/13J not reached. Owner commission required — this status line starts
  nothing. (Additive status pointer; no technical change to this section.)

### 13G — LLVM or Cranelift backend (Priority 3; PD-5 revisit)

- **Scope (bounded).** Optional second backend (`Backend-1`):
  **Cranelift** (faster bring-up, Rust-native, no system dependency) **or
  LLVM** (broader maturity, needs system LLVM/clang or an owner-approved
  crate — external resource, see §9.4). Choice recorded in an ADR
  **requiring PD-5 revisit and owner approval before any code**. Minimal
  scope: codegen of the hello-world suite + numeric/ownership fixtures
  through the mirror IR; differential testing vs Backend-0 (same program →
  same observable behavior, incl. ASan-clean under the Rust-hosted JIT);
  behind `--backend=cranelift|llvm` flag, never default.
- **Dependencies.** ADR + PD-5 lift; owner dependency decisions (full
  crate tree, e.g. cranelift-* or inkwell — PD-7 each).
- **Exit gates.** Differential suite ≥ Backend-0 fixture count; zero
  differential mismatches; JIT path ASan-clean; both baselines; docs
  `docs/spec/BACKENDS.md` updated: Backend-1 `experimental`; Backend-0
  remains the RC backend; no LLVM/performance-superiority claim without
  Stage-7 method.
- **13G-design status (2026-12-31).** Design-first track complete and committed
  (`reports/PHASE_13_13G_DESIGN_REPORT.md`); PD-5 revisit recorded as PD-48; ADRs
  ADR-0064 (Cranelift-first; LLVM gated follow-up) / ADR-0065 (codeload-vendored
  cranelift-0.138.0 + external closure; two deny.toml allow-list additions proposed,
  `Apache-2.0 WITH LLVM-exception` + `Unlicense`) / ADR-0066 (new
  `compiler/nexa-codegen-cranelift` sibling crate implementing the frozen
  `nexa_codegen::CodegenBackend`; identical `nxr_*` C ABI; trap→abort-symbol overflow
  parity) / ADR-0067 (CLIF `opt_level=none` first; MIR O0/O2 differential matrix; no
  perf claim before Stage-7/13H) — all **Proposed only**, none accepted; backend choice
  and dependency sign-offs are the outstanding owner decisions (report
  G1–G12); **nothing implemented**; Backend-0 remains default/RC; local evidence:
  scratch JIT smoke `PROBE_OK` (`isa=x64`, in-memory JIT of a constant-return fn under
  Rust 1.97.0); LLVM locally impossible (no `llvm-config`, not root, apt lists empty,
  `llvm-sys` canonical repo 404 — fork-only); one scope-path note recorded honestly:
  exit-gate `docs/spec/BACKENDS.md` does not exist — proposed
  `docs/compiler/BACKENDS.md` at impl-3 (G10). **13G is NOT started; Phase 13 is NOT
  closed.** (Additive status pointer; no technical change to this section.)
- **13G-impl-1 commission (2026-12-31).** Owner pre-approvals applied: PD-49
  records G1–G12 resolutions, PD-7 sign-off for the exact ADR-0065 closure + the two
  `deny.toml` additions (`Apache-2.0 WITH LLVM-exception`, `Unlicense`), and ADR-0064/
  0065/0066/0067 **Accepted — 13G-impl-1 scope only** (no carryover; impl-2+ need their
  own commissions). `--backend=cranelift` opt-in; Backend-0 remains default/RC; unsafe
  Δ0 (new crate `#![forbid(unsafe_code)]`); CI policy = one new `13G cranelift build+
  differential` job (Nexa CI, never `continue-on-error`, BLOCKED-resource until observed
  green). **13G-impl-1 implements: crate skeleton + vendored closure + opt-in flag +
  hello-world differential + CI leg — nothing more.** (Additive status pointer.)
- **Non-goals.** No default-backend switch; no Cranelift claim of
  production readiness; no replacement of C11 emission.

### 13H — Benchmarking vs Flutter/Kotlin (Priority 3; Stage 7 method)

- **Scope (bounded).** Establish **Stage 7 (Master Prompt §25) fairness
  method** as code+docs: (1) author the **10k-LOC real-corpus** Nexa
  project (H-3) — a generated-but-hand-curated HTTP service + UI app with
  committed golden behavior; (2) HTTP load harness of a **wrk-class** shape
  (H-5) — in-tree Python or an owner-approved system tool, loopback-only,
  documented; (3) benchmark plan doc: hardware label (PD-12 `SB-2C4G`
  substitutes are **not** acceptable evidence), same-workload equivalence
  definition for Nexa vs Flutter vs Kotlin (this is the hard part — a
  methodology proposal requiring owner sign-off; comparing different
  languages' runtimes on different workloads is meaningless), warmup/IQR,
  variance reporting, and claim-review gate (every published number needs
  an owner-reviewed methodology sign-off; **no "better than X" language
  ever**). (4) Deliver **H-5** and the measurement halves of H-3/H-4.
- **Dependencies.** 13A (claim), optional 13G (backend to benchmark), owner
  methodology sign-off, owner approval of any new crate (prefer in-tree
  Python harness to avoid deps).
- **Exit gates.** Corpus committed with golden tests; harness documented;
  two same-host reruns within tolerance (12F method); methodology doc
  owner-reviewed; **zero comparative claims committed to any doc**;
  report section stating explicitly what was *not* established (cross-
  hardware, production Flutter/Kotlin toolchain versions, etc.).
- **Non-goals.** No marketing numbers; no CI perf gate (W11-G1 stays a
  separate owner decision — this feeds it, it does not land it).

### 13I — Registry foundations (Priority 3; still not public)

- **Scope (bounded).** Local-first registry protocol **implementation**
  (design existed; now executable): `nexa-index/v1` loopback test server
  (fixture-driven; signatures, yank, advisory, rollback, revocation
  conformance); **trust-root model ADR** (OQ-REG-01) and **namespace
  policy ADR** (OQ-REG-02) — *decisions for review*, not ship defaults;
  client hardening against the existing local-mirror paths; conformance
  suite (signature verification, advisory rejection, yanked-version
  rejection, rollbackto-known-good) running in CI.
- **Dependencies.** Owner decision on trust-root model direction; PD-7
  if any crypto crate is proposed (prefer existing vendored stack).
- **Exit gates.** Conformance suite green in CI (named job or explicit
  gate addition, owner sign-off on the workflow edit); ADRs accepted or
  explicitly recorded as proposals; both baselines; docs:
  `docs/specification/REGISTRY.md` (explicitly "no public service";
  loopback only).
- **Non-goals.** **No public registry, hosted service, DNS, TLS certs,
  namespace sale, or package publication — ever in Phase 13 without a
  separate owner-authorized phase with its own PD. W11-G2/G1 unchanged.**

### 13J — Documentation, tutorials, community onboarding (Priority 3)

- **Scope (bounded).** Expand the onboarding set with **real-world tracks**
  (build a CLI tool end-to-end; build a small HTTP service; build a
  Canvas UI app), each **executable** (or labelled illustrative) at the
  claiming head; `CONTRIBUTING.md` deep-dive (workflow, gates, freeze
  protocol, how to add a crate, how to run every suite); architecture
  reading path; `SECURITY.md` pointer stays accurate (note F-12D-03 vs
  SECURITY.md workspace-level forbid wording — align text **to the code**,
  never the reverse); issue/PR templates; **community docs only — no
  marketing**.
- **Exit gates.** Docs link gate (275+ files, 0 broken); every new guide
  executed or labelled; no comparative claim; CHANGELOG/README pointers
  updated; no new OQ resolution implied.

### 13K — A-12G-07 Android emulator harness fix (Priority 4)

- **Scope.** Implement the fix specified in `reports/PHASE_12_12G_REPORT.md`
  §7.4 verbatim: replace fixed `sleep 5` before `keyevent 66` with a
  wait-for-`NEXA_UI_OK` + `dumpsys window` focus check, then bounded
  retry; **never relax the `outcome=dispatched` assertion**. Change log +
  before/after ledger required.
- **Exit gates.** ≥3 consecutive `android-9g.yml` API-35 input jobs green at
  the fixing head (observable run ids); the assertion text unchanged
  (diff-audit of the gate); report records residual flake honestly if
  any remains.
- **Non-goals.** No device claim ever (PD-9); no minSdk/NDK change.

### 13L — deny.toml unmaintained ignores resolution (Priority 4)

- **Scope.** Replace vendored **rustybuzz/ttf-parser** with
  **harfrust/skrifa** (the recorded upgrade path). Requires new crates.io
  dependencies → **PD-7 owner authorization required at this
  sub-milestone** (pinned versions; `Cargo.lock` regenerated with an
  explained `(name, version, source)` diff). Shaping conformance corpus
  (Phase 09 9E i18n fixtures incl. 12G probes) must stay green; font
  subsetting docs updated.
- **Exit gates.** `cargo tree -i rustybuzz` empty (and ttf-parser empty);
  `deny.toml` `ignore` entries **removed** (not renewed); conformance
  corpus green incl. CJK/RTL fixtures; license audit of new crates
  recorded (vendored or allow-listed); expiry retired 2027-12-25 before
  date — actual completion date recorded.
- **Fallback.** If the replacement is not feasible, the expiry forces the
  2027-12-25 re-review anyway — do not let it lapse silently.

### 13M — W11-G1, W11-G2, W11-G3 (+ branch-protection note) (Priority 4)

- **Scope.** **W11-G1** benchmark trend gate — owner decision first
  (runner + storage + band; noisy-runner flake risk documented); if
  approved, add a trend comparison step (e.g., artifact of 12F JSON vs
  stored baseline, report-only or fail-on->10%-macro-regression).
  **W11-G2** standing secret-scan job — owner sign-off on the workflow
  edit; add a scheduled+push content scan mirroring the 12C one-time scan
  (fixtures allow-list preserved). **W11-G3** named conformance job —
  mechanical split of the conformance suites into a named CI job.
  **W11-G4** (branch protection on `main`) is an **owner action, not a
  code change** — recorded here as owner action with exact `gh api`
  pointer; never an agent's deliverable.
- **Exit gates.** For G1: owner decision recorded + gate live (or
  explicitly declined in writing). G2: job runs green on ≥2 consecutive
  heads. G3: job name visible and green. G4: owner confirms out-of-band;
  this plan cannot verify it.

### 13N — F-12D-04 parser deep nesting (Priority 4; freeze-lift-tied)

- **Scope.** If (and only if) the 13A-era freeze-lift ADR for
  `nexa-parser` is approved: add the nesting-depth counter + diagnostic
  (`E09xx`, suggested `E0903`) per the F-12D-04 handoff; inputs above the
  limit produce a diagnostic and non-zero exit on every supported stack
  size; inputs below compile unchanged. If the ADR is **not** approved,
  this sub-milestone records `BLOCKED-PD-11` and F-12D-04 remains exactly
  as it is (Medium; escalation triggers armed) — **no unilateral fix**.
- **Exit gates.** Regression at ≥128/≥512/≥2000-deep (2 MiB/8 MiB); both
  baselines; PD-14 record updated with the closure evidence;
  `SANITIZER_EVIDENCE` untouched/extended as applicable.

## 6. Unverifiable-in-this-environment register (named; not "to be determined")

| # | Item | Why | Proposed handling |
|---|---|---|---|
| U-1 | macOS builds/tests/kqueue/CoreGraphics/Simulator | No macOS host; PD-9 | 13E/13B-kqueue: BLOCKED-resource until runner exists; CI ubuntu-only legs stay the only observed legs |
| U-2 | Physical Android device runs | PD-9; PD-9 explicitly unlifted | All mobile evidence: emulator-only; simulator-only (13E); zero device claims |
| U-3 | Windows builds (MSVC/MinGW) | No runner; PD-9 | `planned` rows stay `planned` |
| U-4 | iOS build/device | §U-1/U-2 | 13E simulator-only or BLOCKED |
| U-5 | Second-host reproducible rebuild (R3) | One host here | Owner action: provision; or stays unmet/unclaimed |
| U-6 | Live RustSec advisory DB query (deny.toml freshness) | crates.io/DB unreachable from sandbox | CI `supply-chain` job is the only freshness evidence; local review = evidence-based, never a "fresh" claim |
| U-7 | `HW-*` target attainment (PERFORMANCE_TARGETS) | No HW-DEV/STD/SRV-SMALL/MOB-LOW machines; PD-12 | 13H invents no hardware; claims stay "met" only for profile-independent rows (as 12F did) |
| U-8 | Flutter/Kotlin benchmark validity | Different toolchains, runtimes, workload semantics; Stage 7 method needed | 13H delivers method + review gate; absolute numbers are methodology-bound artifacts, never marketing |
| U-9 | Branch protection on `main` | Token 403; rulesets `[]` | Owner action only (§5.13M) |
| U-10 | `workflow_dispatch` on release-gates.yml | Never observed; 403 for manual trigger token | W11-G6 carried; harmless; documented |
| U-11 | Wasmtime/WASI 0.3 execution | PD-4; no engine warmed | Plugin execution **not scheduled**; if owner later wants it, it is a new PD + the 12D feasibility review path |

## 7. Twelve-H handoff — every open item, classified

| 12H / predecessor item | Class | Phase 13 home |
|---|---|---|
| A-12G-07 (Android emulator flake) | sub-milestone | **13K** |
| deny.toml rustybuzz/ttf-parser ignores (expire 2027-12-25) | sub-milestone | **13L** |
| W11-G1 benchmark trend gate | sub-milestone (owner decision first) | **13M** |
| W11-G2 standing secret-scan job | sub-milestone (owner sign-off) | **13M** |
| W11-G3 named conformance job | sub-milestone | **13M** |
| W11-G4 branch protection on `main` | **owner action** (repo setting; unverifiable here; excluded from Phase 13 code scope) | — |
| W11-G5 ubuntu-only CI | accepted environment limitation | §6 U-1/U-3; no fix planned |
| W11-G6 `workflow_dispatch` unobserved | documented info | carried; §6 U-10 |
| W11-G7 (= A-12G-07) | sub-milestone | **13K** |
| F-12D-04 (parser depth; Medium; PD-14) | sub-milestone (freeze-tied) | **13N** |
| F-12D-03 (16 crates without crate-level lint) | folded into 13A/13B lint obligations (file-by-file; not a separate milestone) | **13A/13B** |
| F-12D-06 (tls/db unfuzzed) | post-RC hardening (owner scheduling) | unplaced — owner to schedule; noted as debt |
| H-3 (10k-LOC workload absent) | prerequisite of 13H | **13H** |
| H-4 (no incremental speed-up) | feeds ADR-0010 scope; engineering finding | **13B** note; closure evidence post-13B |
| H-5 (no wrk-class harness) | **13H** | **13H** |
| R3 (second-host rebuild) | **owner action** (provision second host) | §6 U-5 |
| OQ-EDT-01 (whole-file comment-preserving fmt feature) | not in selected themes; remains OPEN (refusal path ships) | explicitly **not scheduled**; owner may add (→ 13N-like unfreeze or post-RC formatter workstream) |
| OQ-PKG-02 / PD-13 (universal optional-dep locking) | **resolved** — nothing to schedule | — |
| OQ-PKG-01 / OQ-REG-01 / OQ-REG-02 | sub-milestone (registry foundations) | **13I** (OQ-REG ADRs) |
| OQ-PLG-01 / OQ-PLG-02 (plugin sandbox) | not selected by owner; PD-4 unchanged; `E0846` fail-closed stays | explicitly **not scheduled** |
| Studio write path / OQ-EDT-02 | not selected; write gate stays | **not scheduled** |
| LSP warm index (OQ-LSP-01) / D2 DAP (OQ-LSP-02) / heap profiler (OQ-ALLOC-01, E0847) | not selected | **not scheduled** |
| NACR storage-growth measurement (OQ-REC-01/02) | not selected | **not scheduled** (measurement campaign, no milestone) |
| `OQ-PRV-01` PNG screenshots / U1 native renderer / OQ-A11Y-05 | not selected | **not scheduled** |
| DENY.md advisory-DB freshness local | §6 U-6 | CI-only forever in-sandbox |
| deny.toml expiry 2027-12-25 | forces 13L completion before date | **13L** |
| PD-11 (front-end freeze) | sub-milestone prerequisite | **13A/13N** |
| PD-14 triggers (armed) | standing law until F-12D-04 closes | **13N** |
| Interop/adapter tiers (`designed` → `verified` promotions) | not selected (needs evidence + owner) | **not scheduled** |
| H-2 (HW-DEV-LOW label) | resolved in 12H | closed |

**Reading rule.** "Not scheduled" means exactly that: this plan does not
smuggle the item into a phase; each requires a fresh owner decision to
enter a future phase.

## 8. Phase 13 acceptance criteria (Contract §15 applied)

**Global (every sub-milestone, at handoff):**

1. Both baselines green at the sub-milestone head (1.97.0 MSRV: 1,248/0/128
   carried or an explained per-suite delta; 1.100.1: 1,318/0/164 likewise,
   doctests included, `RUSTDOCFLAGS` recipe per `SANDBOX_RUST_SETUP.md`).
2. `cargo fmt --check` clean for touched crates; `clippy -D warnings` clean
   for touched crates (frozen crates exempt only as frozen).
3. Docs link gate green (275+ files, 0 broken relative links).
4. CI green with observable run ids — or the exact unobserved status quoted
   ("committed-only, run unobserved"); no rounding up.
5. Frozen crates untouched except under an approved freeze-lift ADR;
   `git diff` on `compiler/nexa-parser|sema|hir` shown empty otherwise.
6. No new crates.io dependency without PD-7 authorization recorded in the
   decision log; every one explained as `(name, version, source)`.
7. No test weakened, deleted or quarantined; counts change only by addition,
   explained per suite.
8. Registers updated: `KNOWN_LIMITATIONS.md` (in place), `SECURITY_REVIEW.md`
   (every new finding PD-3-formatted), `UNSAFE_INVENTORY.md` (baseline +
   gate green if any `unsafe` is added/removed), `COMPATIBILITY_MATRIX.md`
   (rows move only with fresh run evidence).
9. No new claim without evidence; **no comparative language anywhere**.

**Sub-milestone exits** are the per-item gates in §5; **a sub-milestone may
close `PASSED_WITH_DOCUMENTED_LIMITATIONS` only if each limitation carries
an owner + expiry/next action.** `INCOMPLETE`/`BLOCKED`/`BLOCKED-PD-N` are
honest, reportable outcomes — never forced to green.

**Phase 13 closure (when the owner commissions it) requires:** every
scheduled sub-milestone at `PASSED` or `PASSED_WITH_DOCUMENTED_LIMITATIONS`
(or explicitly descoped by owner in writing), a final 21-section Part V
report, and the RC statement updated or superseded by owner decision.

## 9. External resources and what is unverifiable here

1. **macOS runner + Xcode + iOS Simulator** — 13E (and kqueue half of
   13B verification). Without it: `BLOCKED-resource`; the Linux legs remain
   the only evidence. Owner provisioning or CI macos job authorization
   required; cost noted.
2. **Physical Android device** — optional confirmation of
   A-12G-07 fix behavior (dispatch timing); **PD-9 stays in force** unless
   the owner lifts it with a device on the table. Not assumed.
3. **Rust wasm32 target std availability (13D)** — must be verified first
   step on this sandbox: the PyPI 1.100.1 distribution did **not** ship
   rustup-style component management; if `wasm32-unknown-unknown` std is
   unavailable, 13D falls back to the clang-wasm path or stops at
   `BLOCKED-resource` with the findings written. No pre-commitment.
4. **LLVM 13G** — system LLVM/Clang via package manager (apt) with owner
   authorization, or an owner-approved crate (inkwell). Neither is present
   today; acquisition is step 1 of 13G. Cranelift crates likewise
   (PD-7 each).
5. **H-3 corpus + H-5 harness** — authored in-repo; no external download
   required; effort is the resource.
6. **Headless display for 13F** — Xvfb (if apt-available with owner
   sign-off) or in-repo software framebuffer smoke without a window server;
   verified first step.
7. **Second host** — R3 (owner action; phase cannot self-provision).
8. **Registry fixtures** — local only; loopback mirrors; zero network.
9. **Flutter/Kotlin toolchains for 13H** (for workload-equivalence
   methodology review only — not for shipping binaries) — owner install
   decision; not assumed; if absent, the methodology doc is written and
   the benchmark run is `INCOMPLETE-resource` honestly.

## 10. Handoff to 13A (recommended first sub-milestone)

- **Inputs (all on disk):** `reports/PHASE_12_REPORT.md` (§15, §17, §21);
  `docs/compiler/CORE_DEBT_PLAN.md` (§2 debts, §5 matrix);
  `docs/release/PHASE_12_DECISIONS.md` (PD-2, PD-3, PD-11, PD-14);
  `docs/release/KNOWN_LIMITATIONS.md` (P0.1/P0.2/P0.3/P1.1 sections);
  `docs/release/SECURITY_REVIEW.md` (F-12D-04 context); ADRs:
  `ADR-0034` (P0.1 scoped), `ADR-0035/36/37` (narrow acceptances),
  `ADR-0020` (erased closures), `ADR-0042` (localized edit), `ADR-0010`
  (scope of incremental; informs H-4).
- **13A acceptance sketch (to be carried into the 13A brief):** four debt
  classes each closed with (i) itemized exact-drop evidence, (ii) ASan/UBSan
  clean generated C, (iii) pre-image counters == 0, (iv) E0920 fence list
  updated per item only, (v) PD-2 wording revised per item with owner
  sign-off recorded in a PD amendment, (vi) both baselines green, (vii) no
  freeze lift beyond the approved ADR scope.
- **Recommended first tasks:** (1) freeze-lift ADR drafts for the owning
  crates (parser if any item needs a diagnostic-path change; sema/HIR if
  inference changes are needed — expected **none**; most items are
  MIR/codegen/runtime); (2) per-debt reproducer corpus from CORE_DEBT_PLAN;
  (3) evidence harness reuse from 12E (`tools/verify/*`); (4) owner
  sign-off points pre-agreed.
- **Risks:** incomplete sanitizer coverage for one shape; freeze-lift
  rejected → 13A is `BLOCKED-PD-11` and the release wording stays fenced
  (honest fallback, recorded); H-3/H-4 pressure tempted to sneak into 13A —
  forbidden.
- **13A brief** can be derived from §5.13A of this file; the derivation is
  the first task of the Phase 13 kickoff session, not of this one.

## 11. Non-claims (Phase 13, as a whole)

1. Nothing here is implemented, built, benchmarked, fuzzed or tested by this
   commit. This file is a plan, not a product.
2. No PD is lifted by this plan. PD-9, PD-11, PD-4, PD-5, PD-6 remain in
   force exactly as recorded; 13A/13G/13N name the *decision points*, not
   approvals.
3. No new dependency is authorized; every `PD-7` mention is a future owner
   gate.
4. No performance, device, accessibility, parity, "replaces Flutter/Kotlin",
   certification, or production-readiness claim is made or implied — the
   Master Prompt Stage 7 names the ambition; only Stage-7-method evidence
   may ever substantiate even a measurement.
5. The source-only RC (`v0.1.0-rc.1`) is unaffected by this plan; Phase 13
   work starts from the declared RC lineage and never from an idealized
   future.
6. OQs remain OPEN exactly as recorded; Phase 13 may close some *only* with
   their own decisions and evidence; silence is not closure.
7. This plan does not publish, sign, tag (the RC tag pre-exists and is
   referenced), attest or release anything. Publication remains an owner
   action forever outside this plan.

## 12. What this plan does not claim

- That Phase 13 will ship on any date.
- That 13A will succeed — the frozen fences exist because someone measured a
  double-free; respect is the default.
- That Web/iOS/Desktop renderers reach parity with anything.
- That the registry becomes public — ever — without its own PD phase.
- That benchmarks will flatter Nexa. If they don't, the numbers get
  published with the same rigor, or not at all.
