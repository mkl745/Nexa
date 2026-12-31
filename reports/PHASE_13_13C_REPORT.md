# Phase 13C-pending-future — Closure Report (13C-pending-future sub-phase closure audit)

**Date:** 2026-12-29
**Branch:** `arena/7debe82d-nexa` (PR #49 — OPEN; merge is owner-only; never force-push; base `15229c38d3ce5d92ba54fc4c66881ee801135687`)
**Commission:** PHASE 13 — 13C-pending-future-impl-2 CI Close-out + 13C Closure Audit (owner). Scope: the **13C-pending-future sub-phase only** (items (1) Nexa-level pending future and (4) async UI handlers of plan §5.13C). **NOT Phase 13; NOT 13D; NOT 13C-textfield/13C-animations (closed in their own sessions).**
**Normative sources:** `docs/architecture/PHASE_13_13C_PENDING_FUTURE_DESIGN.md` (§4, §5, §6, §7, §8, §10–§12); `docs/architecture/PHASE_13_PLAN.md` §5.13C, §8 (Contract §15); `docs/decisions/ADR-0055-pending-future-timer-suspension.md` (Accepted, impl-1 scope only); `docs/decisions/ADR-0056-handler-new-async-enablement.md` (Accepted, impl-2 scope only); `docs/decisions/ADR-0057-send-classification-scope-ui-executor.md` (Accepted, docs-only ratification); `docs/release/PHASE_13_DECISIONS.md` PD-29..PD-35; `reports/PHASE_13_13C_PENDING_FUTURE_IMPL_1_REPORT.md`, `reports/PHASE_13_13C_PENDING_FUTURE_IMPL_2_REPORT.md`.
**Context of record:** impl-2 CI round-trip outstanding at the commission's start (`b167f0e`: fmt-gate failures); this session observed CI at every head and closed it out. Final head for this audit: **`6230ded`**.

## 1. Baselines re-verified at `6230ded` (this session, 1.100.1 unless noted)

| Suite | Result | Note |
|---|---|---|
| `cargo test --offline --workspace` (1.100.1, `RUSTDOCFLAGS` recipe per SANDBOX_RUST_SETUP.md) | **1376 passed / 0 failed** | **176** `test result: ok` lines, every line reports `0 ignored`; `WS-EXIT=0` (log `/tmp/ws_recheck_impl2.log`). Matches impl-2 report §1. The commission text's "175" figure does not reproduce (it matches neither the 1376/0 totals nor the observed 176-group count) and is recorded as an observation, not adopted. |
| feature suites: `cargo test --offline -p nexa-http --features {reactor, ws, tls, tls,ws,reactor}` | reactor **84/0**, ws **134/0**, tls **89/0**, tls+ws+reactor **158/0** | 8 suites each; matches impl-2 report §7 exactly. (CI job "Feature-enabled 13B" also green at `6230ded`.) |
| `python3 tools/security/unsafe_inventory.py --check` | **97 sites / 37 crates, all classified and dispositioned** | Δ0 vs 13B closure (`82a9086`). |
| `git diff 82a9086..HEAD -- compiler/nexa-parser compiler/nexa-sema compiler/nexa-hir --name-only` | **0 files** | Zero frozen parser/sema/HIR diff vs the 13B closure head; unchanged by this session's fmt close-outs (they touch `emit.rs` / `lower.rs` / `handler_async_e2e.rs` only). |
| `git diff 82a9086..HEAD -- Cargo.lock` | **empty** | Zero dependency delta; PD-7 holds. |
| MSRV 1.97.0 local | toolchain re-provisioned this session (§9); scoped `cargo fmt -p <non-frozen, non-vendored> -- --check` **clean**; `cargo clippy --workspace --all-targets --offline -- -D warnings` **exit 0** (12 `warning:` lines, all vendored `ttf-parser`/`rustybuzz` third-party lints — not first-party; `[-D warnings]` enforcement ran at CI). | Doctest execution stays non-runnable on 1.97.0 (no rustdoc in the 1.97.0 package — pre-existing, documented limitation); 1.100.1 re-run carries doctests. |

Unexpected deltas vs impl-2 report §1/§7: **none**. Feature suites re-verified identical. No unexplained delta; nothing to STOP on.

## 2. Primary status (honest, Contract §15)

**`PASSED_WITH_DOCUMENTED_LIMITATIONS`** — for the **13C-pending-future sub-phase** (impl-1 + impl-2 delivered at `6230ded`; impl-3 deferred by PD-31; impl-4 NOT STARTED). Phase 13 as a whole is **not** closed; 13C as a whole is **not** closed (other sessions' items were closed separately); 13D was **not** started.

Limitations (owners + next actions in §8): (L1) first ship is timer-only — the plan §5.13C text permits this ("first ship may be timer/I/O-bound futures only"); (L2) impl-3 (reactor-bridged I/O readiness futures) DEFERRED (PD-31, owner); (L3) impl-4 (Send codification; STATE_MODEL §18 CONFIRMING edit; KNOWN_LIMITATIONS/UI_CAPABILITY_INVENTORY touch-ups) NOT STARTED — separate commission; (L4) X-29 remains **OPEN/BLOCKED** (ADR-0057; E0603 unchanged; no `Send` bound anywhere); (L5) OQ-UI-20 remains **DEFERRED, OPEN** (documented limitation; owner-ratified 2026-12-29); (L6) pending-future first-poll semantics quantized to pump turns (accepted, documented); (L7) preview TUI v1 reports `Unsupported` for both vehicles (consistent with the 9B posture); (L8) local MSRV 1.97.0 toolchain posture: no local cargo/rustfmt/clippy runs were possible until this session (see §9) — **CI MSRV floor job is authoritative**.

## 3. CI close-out (PR #49) — observation record

Head sequence observed this session (each push observed before the next step; statuses from `gh` after the fact, quote-exact):

| Head | Commit | Observation |
|---|---|---|
| `b167f0e` (impl-2 tip at commission start) | impl-2 report commit | Push run `52576441982` (Nexa CI) and PR run `52576449994`: **failure**. Failing jobs: `MSRV floor (1.97.0)` — step `MSRV fmt scoped gate (1.97.0)` — and `OQ-1 Rust Toolchain Provisioning Gate (1.100.1)` — step `fmt scoped gate (1.100.1)`. Annotations were **mechanical fmt reflow** (5 hunks: `handler_async_e2e.rs` steps-vec reflow; `lower.rs` `matches!`-on-one-line / `if is_move ||` reflow / `alloc_mangled` reflow / `lower_async_block_expr` call reflow). No test failures, no clippy failures (clippy step not reached). |
| `975a2da` | `impl-2: fmt scoped-gate reflow (…)` — the 5 annotated hunks applied **verbatim**, plus 2 additional same-file hunks local `rustfmt --check` reported (import order; long-line/assert reflow) | Push run `52589087146` (PR): **failure** — step `fmt scoped gate` in both jobs; annotation = one remaining hunk in `compiler/nexa-codegen-c/src/emit.rs` (let-else formatted across 3 lines). |
| `6230ded` | `impl-2: fmt scoped-gate reflow round 2 (…)` — the single annotated hunk applied verbatim | **Green, observed.** Nexa CI at `6230ded` (push `52589351808`; PR `52589358065` — both `success`): `MSRV floor (1.97.0)` **pass** (2m36s), `OQ-1 Rust Toolchain Provisioning Gate (1.100.1)` **pass** (3m14s), `Feature-enabled 13B` **pass**, `Interop` **pass**, `Docs, Links & Phase 1-2 Spikes` **pass**, push-event Nexa CI `success`. Release Gates (`52589358078`): Reproducibility **pass**, SBOM **pass**, Sanitizers **pass**, Supply chain **pass**, Workflow hygiene **pass** (+ push counterpart `52589351862` `success`). Android 9G Integration (`52589358076`): all API legs and APK builds **pass** (push counterpart `52589079399`/`52589351862` lineage: `success`). `gh pr checks 49` at `6230ded`: **every required job pass; `OQ-3 Android NDK r30` = skipping (workflow_dispatch-only, as designed).** All head_sha-tagged runs confirmed against `6230deda17da2f1226cadb00028ec7ba22925222`. |

Rules honored: mechanical fmt annotations were applied verbatim in focused commits (`975a2da`, `6230ded`); **no test was weakened; no scope was widened; no semantic change**; no retry/force-push. No CI claim is made for any head other than the observed ones above; impl-1's earlier green do not carry over.

## 4. impl-1 audit (ADR-0055 — timer-backed suspension)

Verified on disk at `6230ded`:

- `RuntimeOp::Timer` (MIR) → `provides_ui()`-scoped lowering; `runtime/nexa-ui/nxr_ui.{c,h}` `nx_ui_timer_frame_create`/`nx_ui_timer_poll`/`nx_ui_timer_drop` (+ `nx_ui_monotonic_ms`); **`nx_ui_task_poll_turn` (executor sweep) unchanged**; firing quantized to pump turns; `sleep(0)` READY on the current turn; cancelled poll ⇒ READY, drop exactly once (ASan+LSan tests `timer_e2e.rs`, `timer_abi_smoke.rs`).
- **E0801 scope:** `Timer` under a non-`provides_ui()` profile raises E0801 (`emit.rs`, gate added in impl-1) — pinned by `core_profile_still_rejects_sleep_with_e0801` (`timer_e2e.rs:509`). All other E0801 paths intact.
- `sleep` is usable **only under `provides_ui()`**; `nxr-core` still rejects it. OQ-UI-20 deferral ratified 2026-12-29 (STATE_MODEL §19 annotated; KNOWN_LIMITATIONS additive line). No `Future<T>` nameability; E0101 unchanged.
- KNOWN_LIMITATIONS §"`nxr_async::sleep` suspension" is present and accurate.

## 5. impl-2 audit (ADR-0056 — `Handler::new_async`; PD-30, PD-32..PD-35)

Verified on disk at `6230ded`:

- **Vehicle boundary (PD-34):** `HirExprKind::AsyncBlock` is framed only under `(is_future_ret && rule_h) || spawn_arg_depth > 0` (`lower.rs`); `rule_h_depth` is elevated solely while lowering a `Handler::new_async` argument (bit on `PendingFn::Closure` / `FnBuilder`); `spawn_arg_depth` solely around `ui::__spawn` argument lists; `DISPATCH_SITE_REGISTRY` gained `("Handler","new_async",0)` (ADR-0035/ADR-0050 pattern). Leak-resistance pinned by `async_block_outside_vehicle_rejected_e0801` and `async_closure_outside_vehicles_rejected` — both green.
- **E0801 scope (PD-32):** the only gate removed is the vehicle under `provides_ui()`; `emit.rs` carries the three profile gates (`Suspend`, `Timer`, `UiHandlerNewAsync`) all guarded by `!async_supported` — verified verbatim this session. `nxr-core` keeps E0801 for the handler path: `core_profile_still_rejects_async_handler_with_e0801` (`handler_async_e2e.rs`) and the L663-class pins in `native_tests.rs` (untouched) are green. `Suspend` gate unchanged; `E0101` unchanged; ordinary `let`-bound async blocks / named-async-fn nested blocks stay E0801.
- **Pin flips verified:** `async_handler_stays_e0801_documented_limitation` → `async_handler_e0801_lifted_by_impl2` (asserts `nx_ui_handler_new_erased_async(_nx_handler_spawn_async_` emission; `async_e2e.rs:705`). Exactly one pin inverted; all other pins green.
- **Sync path byte-identical:** `sync_handler_program_has_no_async_spawn_glue` green (no async glue emitted); `Handler::new` emission untouched.
- **PD-33 semantics:** spawn-next-turn, second event ⇒ second task (no superseding/serialization), unmount cancels pending handler frames exactly once (`unmount_cancels_pending_handler_frame_once`, ASan+LSan), state writes visible next re-render, UI-executor confinement (no worker poll/drop/scheduling).
- **PD-33 / ADR-0057 (Option A extended):** `State<T>`/`Handler<E>`/`ui::Context` captures legal on the UI executor; positive !Send pin `async_handler_capture_state_ok` green; **no `Send` bound exists anywhere** (grep-verified); E0603 unchanged (same code, enforcement location, wording); X-29 OPEN/BLOCKED.
- **Preview (`tools/nexa-preview/src/interp.rs`):** `UiSpawn`/`UiHandlerNewAsync` → `Err(InterpError::Unsupported(..))` — TUI v1 Unsupported boundary preserved; no new preview semantics.
- **C runtime:** `nxr_ui.c/h` additive only (`async_spawn` slot field; `nx_ui_handler_new_erased_async`; `nx_ui_handler_spawn`; `nxui_handler_dispatch` routing by slot kind; `owner_ctx` = event-target node's render-owning component); sync slots unchanged (async slots keep `call = NULL`; sync call path refuses async slots and vice versa); exactly-once env/frame ownership per the `ui::spawn` rule.
- **Compact/Pro twin pin:** `async_handler_compact_and_pro_traces_are_equivalent` green (STATE_MODEL §12).
- **KNOWN_LIMITATIONS staleness note (record, not a defect):** the 9B.6b/9B.5b sections still carry pre-impl-1/impl-2 wording (e.g. "Async handlers … and async blocks are still rejected with E0801"; "`Handler::new_async` is not available"). Those sections were **superseded in scope** by impl-1's/impl-2's additive sections (which state exactly what is now supported under `provides_ui()`); rewriting history in place was out of scope for the audit. The UI docs gate (STATE_MODEL §18 CONFIRMING edit, UI_CAPABILITY_INVENTORY row) remains pending impl-4 (§8 L3).

## 6. Registers preserved (audit)

PD-2 (memory-safety fences unchanged), PD-11 (narrow lifts only; frozen allowlist **NONE**; zero frozen-stage diff), PD-14 (F-12D-04 untouched; no parser interaction; escalation posture preserved), PD-16/24 (TLS scope/mTLS untouched), **PD-17** (kqueue design-only/blocked), **PD-19** (blocking default; reactor opt-in, untouched), **PD-25** (crypto untouched), PD-27 (CI feature job as-is), PD-7 (no Cargo.lock delta), E0910 (P1 MIR/lowering limitation, unfixed), B-1 (bounded), A-12G-07 (open; PD-9 in force), OQ-UI-21/22/23 (open, untouched), **X-29 OPEN/BLOCKED**, **E0603 unchanged**, 13H (deferred), RC tag `v0.1.0-rc.1` at `9d9814b` (**not moved**), recovery branch `recovery/13c-animations-096042d-drifted` (untouched), PR #49 (**not merged** — owner-only), `deny.toml`/`COMPATIBILITY_MATRIX.md`/`SECURITY_REVIEW.md` (no new findings; unchanged), 13C-textfield (ADR-0051) and 13C-animations (ADR-0052) (closed in their own sessions; not re-opened), `OQ-RND-05`/`OQ-ANI-03` (closed by their own ADRs; unchanged). PD-33 note: F-12D-04 interaction is nil. No PD-14 trigger fired. No OPEN OQ was resolved or narrowed.

## 7. Contract §15 acceptance criteria (Phase 13 §8 restated for this sub-milestone)

| Criterion | Status |
|---|---|
| Both baselines green at the sub-milestone head | **Met** — 1.100.1: 1376/0 (176 groups, doctests incl.; `RUSTDOCFLAGS` recipe); 1.97.0: CI `MSRV floor` job **pass** at `6230ded` (fmt scoped gate, `clippy -D warnings`, unit+integration tests); local 1.97.0 fmt/clippy clean this session. |
| `cargo fmt --check` clean (touched crates); `clippy -D warnings` clean | **Met** — scoped fmt gate clean locally (1.97.0); clippy all-targets exit 0 locally; CI gates green at `6230ded`. |
| Docs link gate green | **Met** — CI `Docs, Links & Phase 1-2 Spikes` **pass** at `6230ded` (18s). |
| CI green with observable run ids (or exact unobserved quote) | **Met** — observed at `6230ded` (run ids in §3); earlier heads observed as failures and recorded verbatim. No rounding up. |
| Frozen crates untouched except approved freeze-lift ADR; `git diff` empty on parser/sema/HIR | **Met** — zero files vs `82a9086`; frozen allowlist NONE. |
| No new crates.io dependency without PD-7 | **Met** — Cargo.lock byte-identical vs `82a9086`. |
| No test weakened, deleted or quarantined; counts change only by addition | **Met** — tests additive only (`timer_e2e` +5, `handler_async_e2e` +11, `timer_abi_smoke`/`timer_embedded`/`timer_e2e` additions, one pin **inverted and documented** — `async_handler_e0801_lifted_by_impl2`; no deletion). Workspace 1360→1376 (+16 = +5 timer +11 handler; impl-1 interim 1365). |
| Registers updated (KNOWN_LIMITATIONS in place; SECURITY_REVIEW; UNSAFE_INVENTORY; COMPATIBILITY_MATRIX) | **Partial — limitation L3** — KNOWN_LIMITATIONS gained the impl-1 section (in place); STATE_MODEL §19 annotation (in place); SECURITY_REVIEW unchanged (no new findings); UNSAFE_INVENTORY 97/37 verified; **UI_CAPABILITY_INVENTORY and the STATE_MODEL §18 CONFIRMING edit are NOT updated** — those belong to impl-4, which is not started (owner commission required). Recorded as limitation L3; **not rounded up to "done".** |
| No new claim without evidence; no comparative language | **Met** — no performance/comparative/marketing language anywhere in this milestone; every claim above cites disk state or observed CI. |

## 8. Limitations (owner + expiry/next action)

- **L1 — First ship is timer-only.** `sleep` suspension across turns works end-to-end; no reactor-bridged I/O readiness exists. *Owner:* release owner; *next action:* 13C-pending-future-impl-3 commission (optional; PD-31) or descope permanently by owner decision.
- **L2 — impl-3 (reactor I/O readiness futures) DEFERRED.** *Owner:* release owner; *next action:* separate commission with its own ADR if ever wanted; PD-31 stands; E0801 stays for every `nxr_net::*` readiness symbol.
- **L3 — impl-4 (Send codification / docs) NOT STARTED.** STATE_MODEL §18 CONFIRMING edit (dated, scoping — never a resolution of X-29), UI_CAPABILITY_INVENTORY row, X-29 register wording, KNOWN_LIMITATIONS touch-ups are all pending. *Owner:* release owner; *next action:* owner commission of impl-4 (docs-only), or explicit descope recorded in writing. Sub-phase closes without it; the UI-docs gate of plan §5.13C is **not** met (see §7).
- **L4 — X-29 OPEN/BLOCKED.** No `Send` checking at any boundary; E0603 unchanged; no worker-handoff builtin exists (verified). *Owner:* X-29 owner (Phase 5/6 lineage); *next action:* only via a future owner commission (Option C designed in ADR-0057, unscheduled).
- **L5 — OQ-UI-20 DEFERRED (OPEN).** First-class async state is not in v0.1; re-opening requires the three recorded preconditions (STATE_MODEL §19 annotation, 2026-12-29). *Owner:* OQ-UI-20 owner; *next action:* trigger-based; none pending.
- **L6 — Timer semantics quantized to pump turns.** Never before the deadline; `from_millis(1500)` fires at the first tick ≥ deadline; no sub-tick resolution. *Owner:* release owner (accepted as designed, impl-1); *next action:* none (documented semantics).
- **L7 — Preview TUI v1 `Unsupported`.** Both vehicles report `Unsupported(..)` in `nexa-preview`. *Owner:* 10B/TUI owner; *next action:* 13D/preview work, if any, needs its own commission; no claim made here.
- **L8 — Local toolchain posture.** Local 1.97.0 has no rustdoc (no doctests locally; CI MSRV job is authoritative for the floor) — pre-existing, unchanged; /tmp does not persist (sandbox); toolchains reinstalled this session (§9). *Owner:* sandbox/owner; *next action:* none (CI parity is the accepted authority).
- **L9 — KNOWN_LIMITATIONS superseded sections are not rewritten in place.** 9B.5b/9B.6b sections carry pre-milestone wording, superseded by the additive impl-1/impl-2 sections. *Owner:* documentation hygiene; *next action:* 13L housekeeping or impl-4.

## 9. Environment events (recorded for reproducibility)

- **`/tmp` was wiped** between sessions (1.100.1 `/tmp/rust100` and all logs gone; 1.97.0 was never installed). This session re-provisioned: **1.100.1** via `rustc-bin`/`rustc-bin-driver`/`rustc-bin-llvm` 1.100.1 wheels → `/tmp/rust100` (doctest-capable; `RUSTDOCFLAGS` linker override required and used); **1.97.0** via `arena-rust-toolchain[all]==1.97.0` wheels → `/tmp/arena-rust-installed/prefix` (ships cargo/rustfmt/clippy, no rustdoc). Verification above ran on these.
- **Branch re-materialization (recurring incident, second occurrence).** At commission start the local branch re-appeared at base `15229c3` with a fully dirty worktree (13B/13C content). Recovery: `git fetch origin arena/7debe82d-nexa` then `git reset --mixed origin/arena/7debe82d-nexa`; `git rev-parse HEAD` = `b167f0e…` after recovery; `git status --short` = 0 entries; remote ref treated as source of truth; **no worktree content touched, nothing deleted, no force-push, no history rewrite.** Later heads are this session's own commits (`975a2da`, `6230ded`), verified against `git rev-parse` throughout.
- **CI fmt close-out took two mechanical rounds** (`975a2da`, `6230ded`); both rounds were pure reflow, applied verbatim from CI annotations; each was pushed and re-observed before proceeding.
- Local `cargo clippy --workspace --all-targets` (1.97.0, `--offline`) exits **0** (12 warnings, all vendored `ttf-parser`/`rustybuzz` third-party; none first-party, none new).

## 10. Path/filename consistency check

Consistent: `reports/PHASE_13_13C_PENDING_FUTURE_IMPL_{1,2}_REPORT.md`; this report `reports/PHASE_13_13C_REPORT.md`; design `docs/architecture/PHASE_13_13C_PENDING_FUTURE_DESIGN.md`; plan `docs/architecture/PHASE_13_PLAN.md`; decisions `docs/decisions/ADR-005{5,6,7}-*.md`, `docs/release/PHASE_13_DECISIONS.md` (PD-29..35). No variant filenames found; no normalization was required. (Historical note: impl-2 report referenced target dir names freely; not a repo path.)

## 11. What is explicitly NOT claimed

Phase 13 is not closed. 13C-pending-future is closed **only** for impl-1 + impl-2 scope. 13D not started. No release/marketing/comparative claims. PR #49 unmerged. Tag unmoved. I/O futures absent. `Send` not checked anywhere. OQ-UI-20 not resolved. X-29 not resolved. 13H deferred. No 3rd-party crypto; no new deps; no device claim (PD-9); no iOS claim.

## 12. Handoff — next sub-milestone: **13D (Web renderer)** (NOT STARTED)

Per the assumed order (owner decision, 2026-12-26, recorded in plan §3): next is **13D — Web renderer** (Wasm Canvas 2D; first multi-platform step). Rationale (from the plan, recorded not re-decided): 13D precedes 13E/13F (Web is CI-testable on Linux without an Apple toolchain); 13C family is now closed with its two in-scope items delivered; 13B's reactor is closed and was a precondition. **Per the plan (§9.3), 13D's first step is verifying `wasm32-unknown-unknown` std availability in this sandbox** — if the pinned toolchain lacks it, the fallback is (a) clang-wasm C11-backed `.wasm` driven by a JS host, or (b) owner-authorized dependency work, or (c) honest `BLOCKED-resource` findings; no pre-commitment exists. `nxr-web` per plan §5.13D with its own gates, ADR(s), and commission.

**Doc pointers:** `docs/architecture/PHASE_13_PLAN.md` §5.13D (scope/gates/non-goals), §3 (assumed order), §9.3 (wasm std unknown); `reports/PHASE_13_13C_REPORT.md` (this file); `reports/PHASE_13_13B_REPORT.md` (13B closure, inputs for web async); `docs/ui/WEB_VIEWER.md` (existing web-viewer notes — to be read before commissioning 13D); `docs/release/UI_CAPABILITY_INVENTORY.md` (parity vocabulary).

**Do not start 13D in this session.** The next commission belongs to the owner.

## 13. Commits this session

| Commit | Content |
|---|---|
| `975a2da` | impl-2: fmt scoped-gate reflow (5+2 verbatim rustfmt hunks; no semantic change) |
| `6230ded` | impl-2: fmt scoped-gate reflow round 2 (emit.rs let-else; no semantic change) |
| (this report) | closure audit report (docs-only) |
| (plan edit) | additive 13C-pending-future Complete status line in `docs/architecture/PHASE_13_PLAN.md` |

Post-push observation for the docs head `ba0b566` (this file's own commit): Nexa CI (push `52592592773`; PR `52592600667`) **success** at `ba0b56634ed639d6418a4582dc9a30a0aa8c280a` — `MSRV floor (1.97.0)` pass, `OQ-1 (1.100.1)` pass, `Feature-enabled 13B` pass, `Interop` pass, `Docs, Links` pass; Release Gates (push `52592592801`; PR `52592600805`) **success** (Reproducibility, SBOM, Sanitizers, Supply chain, hygiene); Android 9G Integration (PR `52592600717`) **success**; push-event `push-rg`/`Android` counterparts green as observed in the session log; `gh pr checks 49` at `ba0b566`: all jobs pass except `OQ-3` (workflow_dispatch-only, as designed). Recorded so the report never leaves a head unobserved.

**CI at `6230ded`: green (observed; run ids §3).** PR #49 remains open and owner-only.

**STOP.** 13D and every later sub-milestone are not started by this report.
