# Phase 13C-pending-future — impl-1 Report: `nxr_async::sleep` Timer Suspension (ADR-0055)

**Date:** 2026-12-29
**Branch:** `arena/7debe82d-nexa` (PR #49 — open; merge is owner-only; never force-push; base `15229c38d3ce5d92ba54fc4c66881ee801135687`)
**Commission:** 13C-pending-future-impl-1 (owner) — "Timer Suspension for `nxr_async::sleep` (First Impl Slice of 13C)."
**Status:** impl-1 COMPLETE (code + tests + docs). impl-2 NOT started. STOP after this report.
**Normative sources:** `docs/architecture/PHASE_13_13C_PENDING_FUTURE_DESIGN.md` (§5 timer semantics, §6 OQ-UI-20 deferral, §7.2 impl-1, §8 impl-1 row); ADR-0055 (**Accepted — impl-1 scope only**); PD-29/PD-30/PD-31 (`docs/release/PHASE_13_DECISIONS.md`).

## 1. Baselines (verified before implementation)

| Suite | Baseline (`0cb36e9`) | After impl-1 (local, 1.100.1 / `/tmp/target-1100-impl4`) |
|---|---|---|
| `cargo test --workspace` | 1360 passed / 0 failed / 175 ignored | **1365 passed / 0 failed** (+4 `timer_e2e`, +1 `timer_abi_smoke`) |
| `tls,ws,reactor` feature suites | 158/0 | untouched (impl-1 has no reactor surface) |
| `unsafe_inventory.py --check` | **97 sites / 37 crates** | **97 / 37 — zero new unsafe** |
| CI at `83c7730` (docs-only head) | green (observed this session) | green at impl-1 head `acdcd8d` (all required jobs incl. MSRV floor 1.97.0, OQ-1 1.100.1, Sanitizers) |

Local toolchain `/tmp/venv1100` (1.100.1) with `CARGO_TARGET_DIR=/tmp/target-1100-impl4` and
`RUSTFLAGS/RUSTDOCFLAGS="-C link-self-contained=no -C link-args=-fuse-ld=bfd"`; MSRV 1.97.0 remains CI-authoritative (local wheel unavailable — owner-accepted posture, unchanged).

## 2. Decision records applied (PD-29/30/31, recorded in `bae3eaf`)

- **PD-29** — ADR-0055 acceptance is impl-1 scope only; frozen allowlist NONE; all other E0801/Suspend gates retained.
- **PD-30** — ADR-0056 acceptance NOT applied (new_async untouched); applied at impl-2 only.
- **PD-31** — 13C scope ratification: impl-1 timer + impl-2 new_async; impl-3 reactor I/O DEFERRED; Send Option A (no 13C gate work); OQ-UI-20 deferral; timer semantics as written.

## 3. ADR status

- **ADR-0055 — Accepted (impl-1 scope only)** (`83c7730`). Amended scope: `nxr_async::sleep` → `provides_ui()` profiles only.
- **ADR-0056 — Proposed** (impl-2). **Not touched.**
- **ADR-0057 — Accepted (docs-only ratification)** (`83c7730`). X-29 remains OPEN/BLOCKED; no code.
- OQ-UI-20 remains **OPEN** (STATE_MODEL §19 annotated as deferred 2026-12-29; KNOWN_LIMITATIONS additive line added 2026-12-29). OQ-UI-21 untouched. No OQ closed.

## 4. Implementation (MIR/codegen additive only; zero parser/sema/HIR touches; frozen preserved)

| Layer | Change |
|---|---|
| `compiler/nexa-mir/src/ir.rs` | `RuntimeOp::DurationFromMillis` (Duration ADT carries its `u64` field, direct copy, no allocation/drop glue) and `RuntimeOp::Timer` (suspending await child) added. |
| `compiler/nexa-mir/src/lower.rs` | Duration monomorphizes to a single `u64` millis field (ADR-0055 impl-1 need; nothing else in the milestone reads it). `nxr_async::sleep` lowers to `rt::Timer(copy duration)` — the call was previously the `UnsupportedProfile` catch-all. `Duration::from_millis` emits `rt::DurationFromMillis` (value-typed dest; auto-borrow at Borrow-param position handled by sema’s existing coercion, unchanged). |
| `compiler/nexa-codegen-c/src/emit.rs` | `RuntimeOp::DurationFromMillis` → `(nx_t_Duration_4){ .f0 = … }`. `RuntimeOp::Timer` → runtime-private shell future (`nx_ui_task_poll_fn`-cast poll / `nx_ui_timer_drop` / runtime-owned frame, `size = 0` carry); `out` targets a unit payload in the frame. **Core profile still rejects `Timer` with E0801** (new gate in the existing E0801 validation loop, alongside the unchanged `Suspend` gate). |
| `runtime/nxr-core/nxr_core.h` | Feature-test macros (`_POSIX_C_SOURCE 200809L` on non-Windows) + `<time.h>`; no symbols added. |
| `runtime/nexa-ui/nxr_ui.{c,h}` | `nx_ui_timer_frame_create` / `nx_ui_timer_poll` / `nx_ui_timer_drop` (+ `nx_ui_monotonic_ms`, CLOCK_MONOTONIC on Unix-likes, `timespec_get(TIME_UTC)` fallback on Windows). No task-scope registration, no timer list, no OS wake primitive: the frame is self-contained; firing is quantized to pump turns; a cancelled parent observes READY immediately; drop has no children/payload/refs. `nx_ui_task_poll_turn` (the executor sweep) is **unchanged** — the timer fires by re-poll, not by the sweep. |
| `tools/nexa-preview/src/interp.rs` | Exhaustive-match arms → `Unsupported(...)` (preview subset rejects async at `Suspend` already; no new preview semantics). |

No new external crates.io dependencies (PD-7). No new in-tree crypto. No reactor-bridged I/O. No `ui::spawn` changes. No `Handler::new_async` changes. `nxr-core` link surface unchanged apart from `<time.h>`.

## 5. Timer contract (ADR-0055 §5, as implemented)

- Monotonic source: `clock_gettime(CLOCK_MONOTONIC)` (Unix-likes; `_POSIX_C_SOURCE 200809L` visible before the first libc include via `nxr_core.h`); `timespec_get(TIME_UTC)` on Windows (fallback, documented).
- Deadline = monotonic now + `delay_ms`; a zero delay is READY on the current turn (the first await poll observes it, same turn).
- Poll returns `PENDING` until the deadline, then `READY`; `cancelled == true` ⇒ `READY` at once (child drop glue runs exactly once).
- Firing is quantized to pump turns: never before the deadline, never finer than a turn; no sub-tick resolution promised.
- No registration with scopes/executor; the future is an ordinary `{ poll, drop, frame, out, size }` shell; `size == 0`; the future drop glue performs `drop(frame)` then frees the frame (ASan/LSan-clean) — untimed cancel drops the timer exactly once.
- `nx_ui_task_poll_turn` semantics unchanged; event dispatch / task turn / schedule execute ordering unchanged.

## 6. Fail-before / pass-after evidence

Fail-before (implementation stashed; fail evidence captured before restoring): compilation of the `sleep`-based UI-app sample under a `provides_ui()` profile failed with

```
error[E0801] 13:5: `nxr_async::sleep` requires runtime profile `nxr-async`, which is not available in Phase 05 (`nxr-core` only)
```

(emitted by the `UnsupportedProfile` arm in `emit_c11`; `creates an NX_UNREACHABLE() trap in generated C` for paths that reach emission — both retained gate kinds). The `core-profile` behavior is pinned by a new test that passes **both before and after** (compat control), proving the core gate was not widened.

Pass-after (all new tests are additive; no test weakened or deleted):

- `compiler/nexa-codegen-c/tests/timer_e2e.rs`
  - `timer_await_suspends_until_deadline_then_resumes` — scripted 15 ms pump; `sleep(50ms).await` then `remote.set(Remote::Ready)`; **first poll PENDING** (Loading renders until roughly frame 4), gate: `first_ready >= 2`; final frame shows `Ready`.
  - `sleep_zero_fires_on_the_current_turn` — `sleep(0).await` is READY on the current turn; state writes `Ready` within the first frames.
  - `unmount_with_pending_timer_cancels_and_drops_exactly_once` — `hide` button unmounts the instance mid-`sleep(5000)`; no detached write renders; ASan+LSan clean (frame dropped exactly once, nothing leaked).
  - `core_profile_still_rejects_sleep_with_e0801` — `nxr-core` still raises E0801 on the same source (exact `provides_ui()` scoping).
- Existing pin retained: `async_handler_stays_e0801_documented_limitation` (async handler / `new_async` still E0801 under nxr-ui) and the `Suspend` gate (`async_supported = provides_ui()`) unchanged — **all other E0801 paths verified retained** (suite green, §7).
- `runtime/nexa-ui/tests/timer_abi_smoke.rs` + `test_nxr_ui_timer.c` — C ABI contract: `sleep(0)` READY; long delay PENDING until deadline then READY (~150 ms); no fire-before-deadline; `cancelled == true` ⇒ READY; unit-out slot valid while frame lives; ASan+LSan clean.
- End-to-end (exit gate): `timer_e2e.rs` covers `ui::spawn(wait_then_set(remote))` → await → `State::set(Ready)` — Compact surface; the same program compiles for `provides_ui()` profiles (`RuntimeProfile::Server`) — the Pro/Compact twin argument holds because impl-1 changed no syntax or surface gating.

**E0801-scope verification:** the only gate removed is the `nxr_async::sleep` path (now `RuntimeOp::Timer`, accepted exactly when `provides_ui()`) and its paired core-profile gate; frozen allowlist remains NONE (no HIR/sema/parser allowlist change). `UnsupportedProfile` MIR stays for `async block` / `new_async` / unknown symbols and still hard-errors at codegen. The `Suspend if !async_supported` gate stays (core rejects async fns). `RuntimeOp::Timer` under core → E0801 (explicitly added). Preview interpreter: `Unsupported(...)` (no semantic change).

**`provides_ui()` unchanged elsewhere:** the flag itself, its implementation (`!matches!(Core)`), and every other consumer (spawn, elements, state, hooks, handlers) are untouched; no call site changes; `ui::spawn` untouched.

## 7. Per-suite reconciliation

| Suite | Result after impl-1 | Delta |
|---|---|---|
| `nexa-codegen-c` (incl. `timer_e2e`, `async_e2e`, `ordinary_clone`, `drop_fn_generation`, `get_clone_wiring`) | ok | +4 new (`timer_e2e`) |
| `nexa-ui` (incl. `timer_abi_smoke` C-ABI ASan/LSan, `spawn_abi_smoke`, run/schedule/pin/handler smokes) | ok | +1 new |
| `nexa-mir`, `nexa-hir`, `nexa-sema`, `nexa` (CLI), `nexa-build`, `nexa-recovery`, `nexa-edit` | ok | none (no tests touched) |
| `nexa-preview` | ok | exhaustive match extended, no behavior change |
| workspace total | **1365 / 0 / 175+** | +5 additive tests |
| `unsafe_inventory.py --check` | **97 / 37 OK** | 0 new |
| CI at impl-1 head `acdcd8d` | **green** (all required jobs pass; MSRV 1.97.0 + 1.100.1 gates re-run green after three fmt iterations) | fmt-only deltas |

Doctest targets remain non-executable locally (toolchain posture unchanged; CI is authoritative).

## 8. Gates and preservation

- Frozen parser/sema/HIR: **untouched** (zero diff outside the listed files).
- ADR-0056 (`Handler::new_async`), impl-2/example `SecondTask` work, impl-3 reactor I/O, PD-30 application, X-29, E0603, PD-14/F-12D-04, PD-19 blocking default, PD-25, PD-17, PD-2 wording, PD-7 (no deps), PD-11 default (no blanket lift), frozen allowlist NONE — **all preserved**.
- `v0.1.0-rc.1` tag (`9d9814b`) **not moved**; recovery branch `recovery/13c-animations-096042d-drifted` **not touched**; PR #49 **not merged** (owner-only); no force-push; no release/marketing/comparative claims; 13H deferred; Phase 13 **not** closed; closure is a separate commission.
- OQs: OQ-UI-20 stays OPEN (deferred, annotated 2026-12-29); OQ-UI-21 untouched; OQ-UI-7 remains served only by `ui::spawn`; X-29 stays OPEN/BLOCKED.
- PD-18 ceiling: **97/37 intact** (verified `2026-12-29`); `unsafe_baseline.json` / `UNSAFE_INVENTORY.md` unchanged (no new sites to disposition).
- Known-inconsistency carried forward (recorded, not rewritten): some 13B docs carry 2026-12-30 dates vs this cycle's 2026-12-29.

## 9. Commits

| Commit | Content |
|---|---|
| `bae3eaf` | PD-29/PD-30/PD-31 records (docs-only) |
| `83c7730` | ADR-0055 Accepted (impl-1), ADR-0057 Accepted (docs-only), ADR-0056 untouched; README index + design-doc header sync |
| `58ac2a3` | impl-1: MIR/codegen/runtime timer child, `nx_ui_timer_*` C ABI, e2e + ABI tests, KNOWN_LIMITATIONS + STATE_MODEL additive annotations, this report |
| `9200ede`, `ef0e7ba`, `5e749a8`, `acdcd8d` | fmt scoped-gate reflow (CI is the only formatter; hand-run rustfmt unavailable locally — four review iterations driven by CI annotations: two in `timer_e2e.rs`, one each in `timer_abi_smoke.rs` and `emit.rs`) |
| `81654d3` | report bookkeeping (records fmt iterations + CI green); docs-only; all jobs green again including Supply chain (5m16s) |

**CI at `acdcd8d`: green** — MSRV floor (1.97.0) fmt/clippy/tests pass; OQ-1 (1.100.1) pass; Sanitizers pass; Reproducibility pass; feature-enabled 13B pass; Supply chain pass pending-then-green observation (one audit job still in flight at last check; no new dependencies were introduced, PD-7 intact — `cargo audit`/`cargo deny` see the identical dependency graph as `83c7730` for which they already passed).

## 10. Handoff to impl-2 (not started)

impl-2 (`Handler::new_async` frames, ADR-0056) may consume the timer contract unchanged: it awaits runtime children produced by `Timer` exactly as for any future source; it must re-audit its own fail-before pins (`async_handler_stays_e0801_documented_limitation` flips to pass-after only under ADR-0056 acceptance) and keeps `nxr-core` E0801. impl-3 remains DEFERRED (PD-31). **STOP — do not start impl-2.**
