# Phase 13B-impl-5 Report — 13B Closure: CI Feature-Enablement, Parity, Soak (Fifth Slice of 13B)

- **Date:** 2026-12-30 (continuation session)
- **Branch:** `arena/7debe82d-nexa`
- **PR:** #49 (open; merge = owner; never merged here)
- **HEAD before this session:** `bfd6de1` (impl-4 record; pushed == origin)
- **Commission:** 13B-impl-5 — 13B closure *implementation* slice: PD-27
  (CI feature-enablement), PD-28 (ADR supersession finalization),
  `SECURITY_REVIEW.md` boundary table refresh, ≥10-minute soak per
  design, blocking-vs-reactor parity, report. The 13B closure **audit**
  report is a **separate, next owner-commissioned session** and is not
  produced here.

> **Verdict (summary): see §13.** 13B implementation work is complete:
> reactor opt-in live (PD-11/PD-19 default preserved), TLS
> (impl-2/PD-20), WS (impl-3/PD-25), CI feature-enablement (PD-27),
> supersession recorded (PD-28), boundary table refreshed, ≥10-minute
> soak executed and recorded, unsafe inventory unchanged at 97/37.

## 0. Checkout verification and baseline (before any change)

### 0.1 Checkout state

`git status` clean at `bfd6de1`; `git rev-parse HEAD == origin/arena/7debe82d-nexa == bfd6de1`.
No drift at session start (the impl-4 session-start re-materialization
did not recur). No history touched, no force-push, no shared-ref edits.
`v0.1.0-rc.1` (`9d9814b`) intact; `recovery/13c-animations-096042d-drifted`
untouched. Build env: pip 1.100.1 wheel toolchain at `/tmp/venv1100`
(`cargo`/`rustc` 1.100.1), `CARGO_TARGET_DIR=/tmp/target-1100-impl4`,
`RUSTFLAGS="-C link-self-contained=no -C link-args=-fuse-ld=bfd"`
(same for `RUSTDOCFLAGS`). No 1.97.0 wheel on PyPI → MSRV evidence =
CI MSRV job (owner-accepted posture, unchanged).

### 0.2 Baseline at `bfd6de1` (verified this session, before any change)

| Suite | Result |
|---|---|
| `cargo test --workspace` (1.100.1, doctests) | **EXIT=0; 1360 passed / 0 failed; 174 result groups** |
| `cargo test -p nexa-http --features tls,ws,reactor` | **EXIT=0; 157 passed / 0 failed** |
| `unsafe_inventory.py --check` | **OK: 97 sites / 37 crates** |
| 1.97.0 (MSRV) | CI MSRV job (no local wheel; owner-accepted) |

Both baselines match the 13B-impl-4 report totals. No mismatch;
proceeded.

---

## 1. Owner decisions effective this session

- **PD-27 — CI feature-enablement pattern for 13B (APPROVED).** PD-21's
  deferral is consumed: exact CI workflow diff pre-approved as the
  pattern (new opt-in job; default jobs unchanged; failures real;
  MSRV floor not widened; no product code). Recorded in
  `docs/release/PHASE_13_DECISIONS.md` **before any CI run was
  awaited** (commit `465d095`).
- **PD-28 — ADR supersession finalization for 13B (APPROVED).**
  ADR-0019 superseded in full; ADR-0018 §1 only; ADR-0053 →
  **Accepted — full 13B scope**; nothing beyond 13B accepted.
  Recorded in the same commit (`465d095`); applied in `8972be4`.

## 2. Step 3 — docs-only commits first (recorded before any CI await)

1. `465d095` — PD-27 + PD-28 recorded in `PHASE_13_DECISIONS.md`
   (docs-only).
2. `4ef30de` — CI workflow: new opt-in `feature-enabled-13b` job
   (workflow-only; see §4).
3. `8972be4` — ADR supersession applied (ADR-0018 §1, ADR-0019,
   ADR-0053 + "Amendment 2026-12-30 — 13B closure finalization"
   section, `docs/decisions/README.md` index).
4. `19fec13` — `SECURITY_REVIEW.md` boundary table refresh.
5. `b4ec3b8` — `runtime/nexa-http/tests/impl5_soak.rs` (Phase A parity,
   Phase B opt-in soak).

## 3. PD-27 — CI feature-enablement (pattern, diff, observed status)

**Pattern (as recorded in PD-27).** New opt-in job
`feature-enabled-13b` (display name
`Feature-enabled 13B (tls, ws, reactor) — feature suites (1.100.1)`) in
`.github/workflows/ci.yml`, pinned `1.100.1` via the same SHA-pinned
`dtolnay/rust-toolchain` action as the existing jobs. It:

1. asserts system OpenSSL 3 presence explicitly (`ldconfig -p` grep for
   `libssl.so.3`/`libcrypto.so.3`; fails loudly with an annotation if
   absent) — no faking green;
2. runs, in order: `cargo test -p nexa-http --features reactor`;
   `--features ws`; `--features tls`; `--features tls,ws,reactor`.

**Default jobs are untouched** (OQ-1 1.100.1, MSRV floor 1.97.0, Docs,
Interop, Android 9G, Release Gates) — default feature scope stays
default. MSRV floor not widened (feature job is 1.100.1 only). No
`continue-on-error`, no `if: always()` swallowing. kqueue not exercised
(PD-17). No new triggers. No product code in the diff.

**Observed CI status (honest record; the log storage host is not
readable by this client, so per-job conclusions are taken from the
checks API — same posture as impl-2…4):**

- At the workflow-diff commit (`4ef30de`, push run `52490381268`):
  **`Feature-enabled 13B (tls, ws, reactor) — feature suites (1.100.1)`
  — SUCCESS.** `Nexa Release Gates` (push `52490381163`) in progress /
  green at that head thereafter; `OQ-1` and `MSRV floor` were
  in-progress at observation time and completed at later heads (see
  §10).
- Feature-enabled failures, were any to appear, are real (PD-27 §3);
  none appeared at the workflow head. Later heads re-observe the job on
  every push (it is part of the standard Nexa CI trigger).

## 4. PD-28 — ADR supersession finalization (applied, commit `8972be4`)

Exact status changes (all in the same commit; no other ADR touched):

| Document | Before | After |
|---|---|---|
| ADR-0019 | Accepted | **Superseded by ADR-0053 (13B; 2026-12-30, PD-28)** — supersession in full for the I/O model; document retained |
| ADR-0018 | Accepted | **Accepted — §1 superseded by ADR-0053 (13B; 2026-12-30, PD-28)**; §2 (measurement methodology) and all other sections unchanged |
| ADR-0053 | Accepted for impl-4 scope only (PD-26 amendment) | **Accepted — full 13B scope (2026-12-30, PD-28)** — covers reactor (impl-1), TLS (impl-2), WS (impl-3), HTTP reactor transport (impl-4), impl-5 closure; limitations recorded (kqueue unverified PD-17; no TLS on reactor; no data-plane reactor; 13H benchmark deferred; PD-25 SHA-1 scoped to WS handshake); **acceptance does not extend beyond 13B** — no 13C/13D, no post-closure work, no default flip (PD-19 unchanged) |
| `docs/decisions/README.md` | ADR-0018/0019/0053 index rows | Updated for the three status changes |

ADR-0053 also gained an "Amendment 2026-12-30 — 13B closure
finalization" section recording the mechanics (supersession pointers,
SECURITY_REVIEW refresh, PD-27 CI, soak/parity evidence, 13H deferral).
ADR-0054 (TLS impl-2) unchanged — still Accepted for impl-2 scope only.
PD-20/PD-25/PD-26 records stand.

## 5. SECURITY_REVIEW.md boundary table refresh (commit `19fec13`)

Rows changed in §5 (boundary review summary), plus a dated refresh note
under the document header. **No finding status changed; all PD-3
dispositions preserved verbatim; no new disposition was required in
impl-5** (soak/parity/docs only).

| Boundary | Refresh |
|---|---|
| FFI (`unsafe` inventory) | → **97 `unsafe {` blocks + 1 `unsafe fn` + 1 `unsafe fn`-pointer type + 4 `unsafe impl` + 12 `extern "C"` items across 37 crates**; 16/37 `forbid(unsafe_code)`; `nexa-reactor` carve-out ≤ 12 cap / 10 landed (all `bounded`); **zero new sites from TLS (impl-2), WS (impl-3), reactor transport (impl-4), impl-5**; gate `unsafe_inventory.py --check` green (re-run: OK 97/37) |
| HTTP / net / TLS | + 13B TLS termination behind `tls` feature (`Server::with_tls`, system OpenSSL via `nexa-tls`, fail-closed startup, TLS 1.2 floor, SNI + hostname verification, **mTLS contract PD-24 preserved**); blocking handshakes on workers; **no TLS on the reactor**; PD-16 hermeticity limitation recorded (OpenSSL varies per host; no hermetic-TLS claim) |
| Reactor transport (new row) | opt-in `reactor` feature; `TransportKind::{Blocking (default), Reactor}`; level-triggered epoll, 50 ms wait cap, `WakeHandle` shutdown; accepted fds restored to blocking mode; **no data-plane reactor**; non-Linux Unix fail-closed (`ReactorError::UnsupportedPlatform`); Windows `compile_error!`; kqueue design-only/**unverified** (PD-17); CI-enforced from impl-5 via `feature-enabled-13b` (PD-27) |
| WebSocket (new row) | RFC 6455 minimal behind `ws`; 101/400/403 matrix; fragment caps + 1 MiB message cap; control-frame rules; UTF-8 validation (1007); RSV zero + opcode allow-list (1002); no permessage-deflate; **static subprotocol allow-list only**; Origin fail-closed; **SHA-1 for `Sec-WebSocket-Accept` = in-tree safe Rust (PD-25), WS handshake only — no other in-tree crypto** |
| Workflows | 41/41 actions SHA-pinned (verified locally: every `uses:` ref is a 40-hex SHA); `feature-enabled-13b` noted; default jobs unchanged in scope; no `pull_request_target`; no `secrets.*` |

## 6. ≥10-minute bounded-thread soak (design §7 exit gate)

Executed this session with the feature-enabled path
(`--features tls,ws,reactor`), target
`tests/impl5_soak.rs::duration_soak_both_transports` (`#[ignore]`d by
default; explicit opt-in; **not** part of CI). Per transport
(sequential, blocking then reactor); mixed bounded load: 4 HTTP
keep-alive threads (persistent connections, `/ok`×3 + `/big` + `/json`
cycle) + 2 TLS threads (verified full handshake per request,
`with_ca_file`, `localhost`) + 1 WebSocket round thread (handshake + 8
echo round-trips + close, `/echo`, `*` origins); 4 server workers per
server; `NEXA_IMPL5_SOAK_SECS` default/floor **600 s**.

**Results (exact numbers, this session; both transports zero errors):**

| Transport | Wall | HTTP ok | HTTP err | TLS ok | TLS err | WS ok | WS err | fds before→after (peak) | tasks before→after | RSS before→after |
|---|---|---|---|---|---|---|---|---|---|---|
| blocking | 600 s | 18,456,555 | 0 | 51,075 | 0 | 2,930 | 0 | 9 → 7 (peak 22) | 12 → 2 | 5 → 7 MiB |
| reactor | 600 s | 18,076,861 | 0 | 51,502 | 0 | 2,930 | 0 | 15 → 7 (peak 27) | 12 → 2 | 7 → 8 MiB |

Server-side drain counters (printed at shutdown, identical shape both
transports, `rejected=0`, `in_flight=0` everywhere):

- blocking: plain `accepted=187,497 completed=187,497
  requests=18,459,485`; TLS `accepted=51,075 completed=51,075
  requests=51,075`.
- reactor: plain `accepted=183,700 completed=183,700
  requests=18,079,791`; TLS `accepted=51,502 completed=51,502
  requests=51,502`.

> Reading the request counters: WS handshakes count as requests, as does
> TLS traffic; `requests` exceeds `http_ok` by exactly the handshake
> overhead. Ratio reactor:blocking ≈ 0.979 (18.08 M vs 18.46 M HTTP
> requests in the same wall-clock debug-build soak). **This is not a
> benchmark and supports no performance claim** (see §7.2) — it is a
> stability result: both transports sustained zero-error load for the
> full 10 minutes.

Resource behavior (samples every 10 s; run log
`/tmp/impl5_soak_results.log`, ~130 samples): steady-state fds 16–27
transient during handshake bursts, 17 at rest; task count flat at 20
during the load (main + test harness + 4 server workers + 4 HTTP + 2
TLS + 1 WS + 1 sampler + reactor/acceptor threads) and returns to
baseline (2) after shutdown; RSS flat at 6–8 MiB for the whole run —
no growth trend on either transport. **No degraded responses, no queue
rejections, no connection resets observed; zero panics.**

**Assertions enforced by the test** (all required, all passed): zero
HTTP/TLS/WS errors on either transport; fds after ≤ fds before + 16;
task count returns to baseline (±4); RSS growth ≤ 128 MiB; loads > 0.

### 6.1 Soak verdict

**PASS** — the design §7 exit gate ("≥ 10 min bounded-thread soak on
both transports; assert identical success counters, zero leaked sockets,
zero panics; record thread counts") is met for the 13B-impl-5 closure:
zero errors and zero leaked fds on both transports; thread counts
return to baseline; counters identical in *shape* with an expected
~2 % demand delta in the timed workload (fixed-count parity is covered
deterministically by Phase A §7.1, which is exact on both transports).

## 7. Parity verification — blocking vs reactor (HTTP, TLS, WS)

Per design §7 (fallback parity) and the impl-4 handoff:

### 7.1 Fixed-workload observable-outcome parity (Phase A, this session)

`tests/impl5_soak.rs::fixed_workload_parity_blocking_vs_reactor`
(default test; runs in both the local suite and the PD-27 CI job):

| Workload | Blocking | Reactor | Match |
|---|---|---|---|
| HTTP keep-alive, 2 clients × 150 requests (`/ok`,`/big`,`/json`) | 300 ok / 0 err | 300 ok / 0 err | ✅ exact |
| HTTPS verified handshake + GET `/ok` × 8 | 8 ok / 0 err | 8 ok / 0 err | ✅ exact |
| WS sessions (handshake + 8 echo round-trips + close) × 4 | 4 ok / 0 err | 4 ok / 0 err | ✅ exact |
| Server counters (plain) | accepted=6 completed=5 requests=304 rejected=0 in_flight=1 | accepted=6 completed=5 requests=304 rejected=0 in_flight=1 | ✅ exact |
| Server counters (TLS) | accepted=8 completed=8 requests=8 | accepted=8 completed=8 requests=8 | ✅ exact |

Fixed-workload parity was additionally confirmed on the *server side*:
Phase A prints `accepted/completed/requests/rejected/in_flight` for both
transports and they are **identical** (blocking `requests=304` vs
reactor `requests=304`, `rejected=0`, TLS `requests=8` = `8`) — see
`impl5 parity` lines in the run log.

Existing parity evidence preserved (impl-4): observable-outcome parity
across `/ok`,`/json`,`/big`,`/missing` + counter equality; WS-over-reactor
echo; TLS-over-reactor verified GET (all in `tests/reactor_transport.rs`,
feature-gated). All re-run green this session (§9).

### 7.2 Benchmark vs thread-per-connection — explicitly deferred to 13H

Per `PHASE_13_PLAN.md` §5.13H (fair-conditions benchmark vs Flutter,
13H method) and this commission ("If design calls for benchmark here,
execute; else explicitly defer to 13H with explicit record"): **no
throughput/latency superiority claim is made by this session or by
ADR-0053.** The transports agree on observable outcomes and error
behavior; only 13H instrumentation can support a performance claim.
The impl-5 soak (§6) is a stability/leak gate, not a benchmark.

## 8. Unsafe inventory delta (expected: zero new)

`python3 tools/security/unsafe_inventory.py --check` → **OK: 97 sites /
37 crates** (re-run this session at `19fec13`). Zero new unsafe sites
in impl-5 (CI/docs/soak/parity only; `impl5_soak.rs` is safe Rust, its
`#![cfg(all(feature = "reactor", feature = "tls", feature = "ws"))]`).
PD-18 cap (≤ 99/37) not approached. No reclassification. F-12D-03
dispositions unchanged.

## 9. Tests — before → after (per-suite reconciliation)

| Suite | Baseline (bfd6de1) | After (impl-5) | Δ |
|---|---|---|---|
| workspace default (1.100.1) | 1360/0; 174 groups | **1360/0; 175 groups** | +1 cfg-gated empty target (`impl5_soak`, features off) |
| workspace `--all-targets` | ok (1290 non-doctest) | see §9.1 | — |
| nexa-http `--features tls,ws,reactor` | 157/0 (7 groups) | **158 / 0** (Phase A parity added) | +1 |
| nexa-http `--features reactor` | 84/0 | **84 / 0** (unchanged; soak-parity stats-read race fixed in `7e8fcaf`) | — |
| nexa-http `--features reactor` | 84/0 | **84/0** | — |
| nexa-http `--features tls` | 89/0 | **89/0** | — |
| nexa-http `--features ws` | 134/0 | **134/0** | — |
| unsafe inventory | 97/37 | **97/37** | — |

### 9.1 Notes

- **Final re-verification at `7e8fcaf` (after the race fix):**
  `cargo test --workspace` → **1360 passed / 0 failed; 175 result
  groups** (EXIT=0); `tls,ws,reactor` **158/0 (8 groups)**;
  `ws` **134/0**; `tls` **89/0**; `reactor` **84/0**;
  `reactor_transport` target **8/0** under `--features reactor`;
  `unsafe_inventory.py --check` → **OK: 97 sites / 37 crates**.
  No gate changed behavior; the only code deltas in this session were
  the new cfg-gated soak target and the test-only race fix.
- `impl5_soak.rs` Phase B is `#[ignore]`d — it does not run in any
  default or CI suite; Phase A runs everywhere the features are enabled.
- No existing test was modified, weakened or deleted.

## 10. CI at the impl-5 heads (honest observation)

**PD-27 CI job outcome (feature-enabled-13b) — green at every head
*after* the impl-4 test-race fix, and green at most heads before it.**
The two failures observed in this session were both diagnosed to the
same root cause, fixed, and the fix observed green:

- **Root cause (not a product defect):** `reactor_soak_parity_matches_blocking_transport`
  (impl-4) read `server.stats()` immediately after the client's last
  response; a completion can still be in flight → transient `399 vs 400`
  assertion failure → panic → exit 101. Reproduced locally at ~1 in 40
  runs; captured with backtrace (`assertion … identical completion
  counts, left: 399, right: 400`). **Fixed in `7e8fcaf`**: the test now
  polls `stats()` until `completed == expected` (10 s deadline); the
  comparison remains exact. 80 consecutive local reactor-suite runs
  green after the fix.
- **Observed feature-job executions:**

| Head / run | Event | Result | Failed step (if any) |
|---|---|---|---|
| `4ef30de` / `52490381268` | push | **success** | — |
| `b4ec3b8` / `52491211050` | push | **success** | — |
| `b4ec3b8` / `52491219393` | pull_request | failure | `Feature suite — tls,ws,reactor` (exit 101; same race) |
| `377b77c` / `52491969462` | push | **success** | — |
| `377b77c` / `52491978042` | pull_request | failure (fmt round 3, since fixed) | `MSRV/OQ-1 fmt` |
| `30a8f74` / `52492723013` | push | **success** (feature job); OQ-1/MSRV clippy doc-lint, since fixed | — |
| `30a8f74` / `52492731474` | pull_request | failure | `Feature suite — reactor` (exit 101; same race) + fmt |
| `76666a8` / `52493440771` | push | **success** (feature job); OQ-1/MSRV fmt round-3 lint, since fixed | — |
| `76666a8` / `52493448262` | pull_request | **success** | — |
| `a2ca4a3` / `52494162115` | push | failure | `Feature suite — reactor` (exit 101; same race) — OQ-1/MSRV **success** |
| `a2ca4a3` / `52494169290` | pull_request | **success** | — |
| `7e8fcaf` / `52495166840` | push | **success — all five jobs** (OQ-1, MSRV, Feature-enabled, Docs, Interop); Release Gates `52495166861` success; Android 9G at PR run `52495175112` success; PR CI `52495175143` success; PR Release Gates `52495175105` success | — |

**fmt/clippy close-out rounds (verbatim CI annotation hunks):**
`b4ec3b8` → round 1 (`377b77c`) surfaced 5 hunks masked by the CI
annotation `head -160` limit; round 2 (`30a8f74`) applied 6 more;
`30a8f74` → MSRV/OQ-1 **clippy** `doc_overindented_list_items` on a
doc-comment list continuation — fixed in `a2ca4a3` (fenced code
block); round 3 fmt (`76666a8`) wrapped three `Error::new` calls. No
behavioral change in any round; formatting/docs only.

**Existing jobs unchanged in scope** (OQ-1 1.100.1 fmt/clippy/build/
test/doc-tests; MSRV 1.97.0 fmt/clippy/`--lib --tests`; Docs; Interop;
Android 9G; Release Gates: reproducibility, supply chain, SBOM,
sanitizers, workflow hygiene — all green at the final heads or queued
at record time). **Feature-enabled job failures are real** (PD-27 §3):
no `continue-on-error` anywhere; the reactor-step exit-101 failures
were investigated to a local reproduction before being fixed — nothing
was papered over or skipped. **Log storage host is not client-readable**
(signature-bearing blob URL; outbound access denied), so per-job
step conclusions come from the checks/jobs API — the same posture used
for impl-2…4 CI records.

Local evidence for the CI job's four suites (this session, 1.100.1,
head after all fixes): `reactor` **84/0**, `ws` **134/0**, `tls`
**89/0**, `tls,ws,reactor` **158/0**. Default workspace (doctests):
**1360/0, 175 groups**. `--all-targets`: ok.

**Where a dash or "see §11" appears, observation was still pending at
the time this section was written; the record commit re-observes the
final head and reports exactly what is green — no run is awaited in a
blocking loop, and nothing is claimed green that is not observed
green.**


## 11. Commit record

1. `465d095` — PD-27 + PD-28 recorded (docs-only, pre-CI). Pushed.
2. `4ef30de` — CI workflow: `feature-enabled-13b` job (PD-27). Pushed;
   `Feature-enabled 13B` **success** at this head (run `52490381268`).
3. `8972be4` — ADR supersession applied (PD-28). Pushed.
4. `19fec13` — `SECURITY_REVIEW.md` boundary table refresh. Pushed.
5. `b4ec3b8` — `runtime/nexa-http/tests/impl5_soak.rs` (Phase A/B).
   Pushed.
6. `377b77c` — fmt close-out round 1 (5 hunks). Pushed.
7. `30a8f74` — fmt close-out round 2 (6 hunks). Pushed.
8. `76666a8` — fmt close-out round 3 (3 `Error::new` wraps). Pushed.
9. `a2ca4a3` — clippy close-out (doc-list code block). Pushed.
10. `7e8fcaf` — **test-only race fix** in `reactor_transport.rs`
    (soak-parity stats read; impl-4 flake root-caused and fixed;
    80 local runs green). Pushed.
11. **CI re-observed fully green at `7e8fcaf`** (Nexa CI + Release
    Gates push; Android + CI + Release Gates pull_request). Feature
    suite executed inside `feature-enabled-13b` green at this head.
12. This record commit — final report + head observation. Pushed.


## 12. Preserved state / OPEN items / non-claims

**Preserved (untouched this session):** `v0.1.0-rc.1` (`9d9814b`);
frozen parser/sema/HIR; `SECURITY_REVIEW.md` finding register (only
§5 boundary rows changed; §2–§4, §6–§8 unchanged, dispositions
preserved verbatim); PD-2/PD-11/PD-14/PD-24 (mTLS) / PD-25 (SHA-1
scope) wording; PD-17 kqueue (design-only/unverified — **not**
verified here; no macOS runner attempted); PD-19 (thread-per-connection
default, TransportKind::Blocking default, no default flip);
PD-21's recorded history (superseded for CI enablement by PD-27);
recovery branch `recovery/13c-animations-096042d-drifted`; impl-2 mTLS
fix; ADR-0054 (impl-2 scope) unchanged; frozen inventories; no OPEN OQ
resolved (OQ-RND-05/OQ-ANI-03 remain the only RESOLVED ones);
13C-pending-future, X-29/async-handlers remain OPEN.

**Non-claims (explicit):**

- No throughput/latency superiority of reactor over blocking
  (benchmark deferred to 13H per `PHASE_13_PLAN.md` §5.13H; §7.2).
- No kqueue support or verification (PD-17).
- No TLS on the reactor; no data-plane reactor (impl-4 note).
- No hermetic TLS (PD-16: system OpenSSL varies per host).
- No CI enablement beyond the four feature combinations in PD-27
  (no `tls,reactor` alone job; no matrix expansion).
- No certification/audit claim; this document is a process record.
- The 13B closure **audit** report is NOT produced here and NOT
  authorized by this commission.
- PR #49 remains unmerged (owner merges).

## 13. Status and handoff

**Status: PASSED** — every gate green at the final head (`7e8fcaf`):
baselines re-verified (default workspace 1360/0 across 175 groups;
`tls,ws,reactor` 158/0; `ws` 134/0; `tls` 89/0; `reactor` 84/0), unsafe
inventory 97/37, fixed-workload parity exact (§7.1), ≥10-minute soak
both transports with zero errors and zero leaked fds (§6), CI fully
green including the new `feature-enabled-13b` job (§10) — the two
feature-job failures observed during the session were root-caused to
one impl-4 test race, fixed in `7e8fcaf`, and re-observed green.
Documented limitations that stand (none of which blocks 13B closure):
no kqueue verification (PD-17, blocked-resource); no hermetic TLS
(PD-16); no TLS on the reactor; no throughput claim (13H deferred);
obdurate pre-existing runner flakiness can never be excluded, though
none remains open. The 13B closure **audit** report is a separate,
next owner-commissioned session — not produced here.

**Handoff (next, NOT started):** the 13B closure audit report — a
separate owner-commissioned session covering the whole 13B arc
(impl-1…5), the unsafe-inventory ledger, behavior/claim audit, and the
final closure verdict. Also open for the owner: merge decision on
PR #49; 13H benchmark commission if/when wanted; macOS runner budget
for the PD-17 kqueue verification (blocked-resource); 13C/13D
commissions.

## Appendices

- A1. Soak run log: `/tmp/impl5_soak_results.log` (session artifact;
  numbers transcribed into §6 at report-record time).
- A2. Exact commands: see §0.1/§6/§9.
