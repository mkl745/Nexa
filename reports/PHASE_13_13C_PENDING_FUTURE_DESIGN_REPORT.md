# Phase 13C-pending-future Design Report — gates, ADRs, owner decisions

- **Date:** 2026-12-29 (UTC)
- **Branch:** `arena/7debe82d-nexa` @ `82a9086` (HEAD at session end; design added this session, one commit)
- **Commission:** 13C-pending-future **design first** — design + ADR drafting only; no implementation, no ADR acceptance, no gate removal, no frozen-stage edit.
- **Scope authority:** `docs/architecture/PHASE_13_PLAN.md` §5.13C items (1) (pending future) and (4) (async UI handlers). Items (2) TextField (ADR-0051) and (3) transitions (ADR-0052) are closed and untouched.

> **Primary status (Contract §15): `DESIGN DELIVERED` (design-only). No gate
> passed, no gate removed, nothing implemented, nothing accepted.** Items
> (1) and (4) remain **OPEN**. 13H remains deferred. Phase 13 is not
> closed. This report is not a closure of any kind; it is the design
> handoff that blocks/unblocks the impl sessions behind owner
> ratification.

## 0. Checkout and baseline verification (before any edit)

- `git status --short` → clean at `82a9086` == `origin/arena/7debe82d-nexa`; no drift; no history touched; PR #49 untouched; tag `v0.1.0-rc.1` still `9d9814b` (verified: `git rev-parse v0.1.0-rc.1^{}`).
- Build toolchain: pip 1.100.1 wheel at `/tmp/venv1100`; `RUSTFLAGS`/`RUSTDOCFLAGS` `-C link-self-contained=no -C link-args=-fuse-ld=bfd`; `CARGO_TARGET_DIR=/tmp/target-1100-impl4`. **1.97.0 wheel unavailable on PyPI** → 1.97.0 evidence = CI MSRV job (owner-accepted posture; observed green at `82a9086` run `52502644315`).
- Re-verified this session, exact match to 13B closure totals:

| Suite | Expected (13B closure) | Observed | Δ |
|---|---|---|---|
| `cargo test --workspace` (1.100.1, doctests) | 1360 / 0; 175 groups; EXIT=0 | **1360 / 0; 175 groups; EXIT=0** | — |
| `--features reactor` | 84 / 0 | **84 / 0** | — |
| `--features ws` | 134 / 0 | **134 / 0** | — |
| `--features tls` | 89 / 0 | **89 / 0** | — |
| `--features tls,ws,reactor` | 158 / 0 | **158 / 0** | — |
| `unsafe_inventory.py --check` | OK 97/37 | **OK: 97 sites / 37 crates** | — |

No mismatch; no per-suite delta to explain. Frozen crates were not
touched; nothing to verify beyond the source-citations in the design
(§2 of the design doc), which are read verbatim from disk this session.

## 1. Design summary (details: `docs/architecture/PHASE_13_13C_PENDING_FUTURE_DESIGN.md`)

- **Pending future (item (1)):** runtime-produced, source-**unnameable**
  future consumed by `.await`. First ship = **timer-bound** futures:
  `nxr_async::sleep(Duration)` (a sema builtin that already exists and
  currently lowers to `E0801`) becomes a real suspending primitive via a
  new `MIR RuntimeOp::Timer` + a C timer-future frame + pump-turn
  deadline advancement (`nx_ui_timers_poll` ahead of the existing task
  walk, once per input tick, `CLOCK_MONOTONIC`). Observable contract:
  an `await` on `sleep(d)` returns READY at/after the first tick whose
  start ≥ armed deadline — never before; ≥2 polls over a multi-tick
  wait; `sleep(0)` same-turn READY; cancelled polls return READY without
  arming; exactly-once child drop; unmount drains with the scope — **no
  timer outlives its slots**. Fail-before = the exact E0801 pins that
  exist today (`native_tests.rs` 663-class).
- **Reactor integration:** impl-1 needs **no reactor** (pump-driven).
  I/O readiness futures are impl-3, opt-in (`TransportKind::Reactor`),
  only if the owner commissions them; blocking default (PD-19) and
  kqueue non-verification (PD-17) are preserved; TLS never traverses
  the reactor (PD-16/24); fail-closed when the reactor is off.
- **`Handler::new_async` (item (4)):** sema already declares it; HIR
  already routes rule-H closures to it (`lower.rs:1504`). The gate is
  purely in MIR/codegen: async blocks lower to
  `RuntimeOp::UnsupportedProfile` (`E0801`) and closure frames are not
  constructed. Fix = unify frame construction for closure exprs whose
  return is `Ty::Future(_)` with named-async-fn frames (ADR-0022 §2
  shape; exactly-once drop; cancelled-poll READY); async handlers are
  spawned on the instance task scope at event dispatch (second event →
  second task; no superseding). `nxr-core` keeps E0801 verbatim.
- **Send classification (owner decision #4 — pick):** **Option A
  extended** — single-threaded UI-executor confinement; no `Send` bound
  added anywhere; E0603 unchanged; `State`/`Handler`/`Context` captures
  legal exactly as in sync handlers; **X-29 remains OPEN/BLOCKED** and
  untouched; Option C (narrow closure-to-spawn `Send` predicate,
  reject-by-default, E0603 reuse) is designed in ADR-0057 but is
  **not scheduled** (no worker-handoff Nexa builtin exists to attach
  it to); Option B (structural Core `Send`) is post-13C by explicit
  scoping decision. PD-3 disposition: confinement proof sketch in
  ADR-0057 §6.
- **Handler gate removal:** enabled *by design*, per ADR-0056 — removal
  of E0801 for the rule-H handler-frame path under `provides_ui()`
  profiles only; everything else (async blocks generally, `nxr-core`,
  all other `nxr_async::*`) keeps E0801.

## 2. OQ-UI-20 — **DEFERRED** (documented limitation; not resolved)

Proposed exact wording (design §6; **subject to owner ratification** —
not pre-judged, not resolved):

> First-class async state beyond enum-backed `State<T>` plus scoped
> tasks is **not in v0.1**. `OQ-UI-20` remains **OPEN**. The
> pending-future/async-handler work delivers real suspending `await` on
> runtime futures; it does **not** add an `async state` declaration, an
> implicit async initializer, or a `Future<T>` state payload contract,
> and it does not make `Future<T>` nameable in any surface. Enum-backed
> `State<T>` with a `Loading` / `Ready(T)` / `Failed(E)` application
> enum and `ui::spawn` remains the specified and only supported
> async-state pattern (STATE_MODEL §9). OQ-UI-20 is re-opened for
> resolution only by a future commission with (a) MVP sample evidence
> that the enum pattern fails a real requirement, (b) a concrete
> Compact/Pro semantics + grammar proposal (STATE_MODEL §9,
> UI_LANGUAGE §2/§3 — frozen documents — via their own freeze-lift
> ADRs), and (c) cancellation/error/`ui::run` semantics specified.
> **No implementation in this milestone may add async-state syntax,
> initializer, or payload contract.**

Rationale: (1) the pending-future item is about suspending `await`, not
state grammar; (2) STATE_MODEL §9 already states a `Future<T>` is not a
state payload contract, no implicit async initializer is defined, and
OQ-UI-20 is "not required for ordinary enum-backed state"; (3) no
surface or sample evidence demands the special form — recording the
deferral honestly beats a pre-judged resolution in a design session;
(4) resolving it would change frozen documents without a commission
scoped to do so. `KNOWN_LIMITATIONS.md` gains one additive line in
impl-1; STATE_MODEL §19 keeps the row OPEN (dated annotation only in
that impl session); `UI_CAPABILITY_INVENTORY.md` gains its UI-08 row at
the closure session. **No OPEN OQ other than the OQ-UI-20 disposition
is touched**; see §5 below.

## 3. New ADRs (all **Proposed**; acceptance only at impl time)

| ADR | Title | Frozen allowlist | Exact changes authorized when accepted | Gate deltas |
|---|---|---|---|---|
| **ADR-0055** | Pending future via timer-backed suspension | **NONE** (parser/sema/HIR untouched; `nxr_async::sleep` sema entry consumed as-is) | MIR: new `RuntimeOp::Timer`; codegen-C: timer future frame; C runtime timers-poll in task turn; e2e timer→await→state | E0801 removed **only** for `nxr_async::sleep` under `provides_ui()`; all else kept (`nxr-core`, other symbols, other paths) |
| **ADR-0056** | `Handler::new_async` enablement (impl-2) | **NONE expected** (any discovery ⇒ STOP → new ADR) | MIR: `async_frame` for closure expr fns returning `Ty::Future(_)`; HIR unchanged; codegen: closure frames emit via `emit_async_fn`; erased handler ABI sibling `{poll,drop,env,size}`; dispatch spawns frame on instance task scope | E0801 removed for the rule-H handler-frame path only; `nxr-core` kept; standalone async-block values stay rejected; sync `Handler::new` untouched |
| **ADR-0057** | `Send` scope — single-threaded UI task scope; X-29 unchanged | **NONE** (codification + docs) | impl-4 dated CONFIRMING edit in STATE_MODEL §18; docs + tests only | none (no gate, no code) |

None of these is accepted in this session; none authorizes code until its
owner ratification at its impl session (13A/13B pattern). PD-11 narrow
lifts are explicit and minimal (§5 of ADR-0055, §5 of ADR-0056; none for
ADR-0057). **Zero new unsafe sites** are required anywhere;
`UNSAFE_INVENTORY.md` stays 97/37; **zero new crates.io dependencies**;
**zero new in-tree crypto** (PD-25 untouched); **no gate removed in this
session**; **no E0801/E0101/E0601/E0602/E0603/E0420 site edited**.

## 4. Execution order and handoff (13C-pending-future-impl-1..4)

1. **impl-1** (ADR-0055): timer pending future; timer→await→state e2e;
   OQ-UI-20 deferral recorded in KNOWN_LIMITATIONS/STATE_MODEL. Depends
   on: 13A (a16dc36), 13B (82a9086). **No reactor dependency.**
2. **impl-2** (ADR-0056 + ADR-0057 for §4.3 soundness): async-handler
   frames; rule-H dispatch; `Handler::new_async` real. Depends on impl-1.
   Highest technical risk: closure capture completeness (design §11.1) —
   ASan suspend-cancel is the tripwire; failure ⇒ STOP, new ADR.
3. **impl-3** (only if separately commissioned; design supports it):
   reactor-bridged I/O readiness futures; additive `--features reactor`
   CI additions (PD-27 pattern); no widening. Depends on impl-1 + owner
   commission. First ship may be timer-only (plan-normative) — owner may
   descoped.
4. **impl-4** (ADR-0057): Send scope codification; STATE_MODEL §18
   CONFIRMING edit; docs registries. Depends on impl-2.
5. **13C-pending-future-closure** (separate session): audit, both
   baselines, registers, plan pointer, report.

Handoff rule per session: baselines re-verified first; each ADR accepted
(or rejected) at its own session; fail-before pins captured; no CI
widening; no tag movement; PR #49 never merged here.

Dependencies on closed work: **13C-animations (ADR-0052)** — none
(disconnected files/diagnostics); **13C-textfield (ADR-0051)** — none;
**13B** — timer path: none at runtime; impl-3 only, opt-in;
**13H benchmark: deferred**, by construction this milestone creates no
candidate for it and fires no claim.

## 5. Owner decisions required before 13C-pending-future-impl-1 (design §13)

1. Ratify/amend/reject **ADR-0055, ADR-0056, ADR-0057** (acceptance
   happens at impl sessions, not here).
2. Ratify **two PD-11 narrow lifts** — PD-29 (ADR-0055 gate) and PD-30
   (ADR-0056 gate) — no blanket lift.
3. Ratify **PD-31** (ADR-0057 scope: single-threaded UI task scope;
   X-29 post-13C; E0603 unchanged) — or commission Option C explicitly
   (requires a handoff-builtin commission; not inside impl-4).
4. Ratify the **OQ-UI-20 deferral** wording (§2 here; design §6) — or
   commission a resolving session with the prerequisites (MVP evidence,
   grammar ADR, semantics specified). Do not fold resolution into impl
   sessions without one.
5. **impl-3** scope: commission / descope-to-timer-only / drop — design
   supports all three.
6. Ratify **timer semantics** (pump-turn advancement; ≥next-turn firing;
   no sub-tick precision).
7. Ratify **handler re-entrancy** (second event ⇒ second task; no
   superseding; STATE_MODEL §9 idiom) or specify amendment (new ADR).
8. Confirm **closure is a separate audit session**, not bundled into
   impl sessions.

## 6. Preserved OPEN OQs / PDs / non-claims

- **OPEN (unchanged):** `OQ-UI-20` (deferred per §2; still OPEN),
  `OQ-UI-21` (`ui::run`), `OQ-UI-22`, `OQ-UI-23`, `OQ-UI-3`, `OQ-UI-4`,
  `OQ-UI-6`, `OQ-UI-12`, `OQ-UI-13`, `OQ-UI-19`, `X-29` (BLOCKED —
  unchanged, E0603 unchanged), `OQ-A11Y-*`, `OQ-EDT-*`, `OQ-PKG-*`,
  `OQ-REG-*`, `OQ-PRV-01`, `OQ-PLG-*`, all others not named here or in
  the 13B closure report.
- **RESOLVED by others (unchanged):** `OQ-RND-05` (ADR-0051),
  `OQ-ANI-03` (ADR-0052), `OQ-UI-16`, `OQ-UI-18`, 13B closure set.
- **PDs preserved verbatim:** PD-2 (Core safe-subset wording untouched;
  nothing here edits Core), PD-11 (default; two narrow lifts proposed
  only, unimplemented), PD-14 (F-12D-04 Medium/Deferred — **no fire, no
  review point triggered**; parser/sema/HIR untouched by design), E0910
  (unfixed), B-1 (open), PD-15…PD-28 (unchanged; no renumbering, no
  rewording), PD-9/A-12G-07 (unchanged), PD-17 (kqueue design-only,
  blocked-resource), **PD-19** (blocking default; reactor opt-in; impl-1
  needs no reactor at all), PD-16/PD-24 (TLS), PD-25 (crypto scope),
  PD-27 (CI job as-is; no widening), PD-28 (13B Supersessions).
- **Non-claims:** nothing implemented; no gate removed; no ADR accepted;
  no release/marketing/comparative language; `v0.1.0-rc.1` (`9d9814b`)
  untouched; PR #49 untouched; `recovery/13c-animations-096042d-drifted`
  untouched (not in clone); no 13C item claimed delivered; no 13H claim;
  no claim that Phase 13 or any 13C item is closed; no iOS claim; no
  no-TLS-on-reactor change (none exists or is proposed).

## 7. Known inconsistencies / environment notes

1. **2026-12-30 date drift** in prior committed 13B docs remains
   uncorrected (see 13B closure report §"Known inconsistencies"); this
   design and these ADRs are dated 2026-12-29. No silent edits made.
2. **1.97.0 local verify unavailable** (PyPI lacks the wheel); authoritative
   1.97.0 evidence = CI MSRV job (owner-accepted).
3. **Frozen stages untouched** in this session by construction
   (docs-only); verified by `git diff --name-only` in the closure commit:
   zero files in `compiler/nexa-parser|sema|hir`.
4. **`spawn_blocking` does not exist** as a Nexa builtin anywhere in
   sema (verified) — X-29 scoping reflects that binding fact.
5. Rustfmt/clippy not available in this sandbox (CI is authoritative);
   no Rust edited this session, so no impact.

## 8. Next steps (owner-gated)

Owner responds to §5 (decisions 1–8). Thereafter each impl session is
commissioned individually. **This session does not start 13C-pending-
future-impl-1.** Item (1) and (4) remain open; 13C as a milestone
remains open; 13Z consolidation remains uncommissioned.
