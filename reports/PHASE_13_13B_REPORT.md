# Phase 13B Closure Report — 13B Audit & Handoff (13B-closure session)

- **Date:** 2026-12-29 (UTC)
- **Branch:** `arena/7debe82d-nexa`
- **PR:** #49 (open; merge = owner; never merged here; `v0.1.0-rc.1` untouched)
- **13B head audited:** `4ef362a` (13B-impl-5 record head; pushed == origin)
- **Commission:** 13B closure audit + handoff. **Audit-and-handoff
  only — no implementation** of 13C/13D or any new feature.
- **Inputs (all on disk):** `reports/PHASE_13_13B_DESIGN_REPORT.md`,
  `reports/PHASE_13_13B_IMPL_1_REPORT.md`…`PHASE_13_13B_IMPL_5_REPORT.md`,
  `docs/architecture/PHASE_13_13B_DESIGN.md`,
  `docs/architecture/PHASE_13_PLAN.md` §5.13B/§8/§9,
  `docs/release/PHASE_13_DECISIONS.md` (PD-15…PD-28),
  `docs/decisions/ADR-0053-async-reactor-tls-websocket.md` (Accepted —
  full 13B scope), `ADR-0054` (impl-2), `docs/release/SECURITY_REVIEW.md`,
  `tools/security/unsafe_baseline.json`, `docs/release/UNSAFE_INVENTORY.md`.

> **Primary status (Contract §15): PASSED** — see §13. All mandatory
> 13B criteria are met with cited evidence at one head (`4ef362a`;
> closure adds no code, so the closure commit re-observes the same
> head plus the docs-only commit). Declared non-goal items with owners
> are recorded in §11/§13 (documented limitations, none a failed gate).
> This is a **sub-phase closure** (13B), not a 13Z phase closure.

## 1. Checkout verification and baseline re-verification (before any change)

### 1.1 Checkout state

`git status` clean at `4ef362a`; `HEAD == origin/arena/7debe82d-nexa
== 4ef362a`. No drift; no history touched; no force-push; no shared-ref
edits. Branch `main` and `origin/main` unchanged by this session.
Build env: pip 1.100.1 wheel toolchain at `/tmp/venv1100`,
`CARGO_TARGET_DIR=/tmp/target-1100-impl4`, `RUSTFLAGS`/`RUSTDOCFLAGS`
`-C link-self-contained=no -C link-args=-fuse-ld=bfd`. No 1.97.0 wheel
on PyPI → MSRV evidence = CI MSRV job (owner-accepted posture).

### 1.2 Baseline re-verified this session (exact per-suite numbers)

| Suite | impl-5 report head | This session | Δ |
|---|---|---|---|
| `cargo test --workspace` (1.100.1, doctests) | 1360 / 0; 175 groups | **1360 / 0; 175 groups (EXIT=0)** | — |
| `cargo test -p nexa-http --features reactor` | 84 / 0 | **84 / 0** | — |
| `cargo test -p nexa-http --features ws` | 134 / 0 | **134 / 0** | — |
| `cargo test -p nexa-http --features tls` | 89 / 0 | **89 / 0** | — |
| `cargo test -p nexa-http --features tls,ws,reactor` | **158 / 0** | **158 / 0** | — |
| `unsafe_inventory.py --check` | OK: 97/37 | **OK: 97 sites / 37 crates** | — |

**Explained delta vs the commission's "157/0" feature-enabled
baseline:** `157 → 158` at 13B-impl-5 — the fixed-workload parity test
`tests/impl5_soak.rs::fixed_workload_parity_blocking_vs_reactor` was
added (+1). No other suite moved. The plan §8 global note "1,318/0/164"
is from Phase 12A and predates 13A/13B; the current 1.100.1 totals
(1360/0/175) accumulate 13A closure (+21 tests, +10 groups) and the
13B additions (nexa-reactor's default-workspace suites + two
cfg-gated empty targets `impl5_soak`/`reactor_transport`), all
per-report reconciled. Baselines are green both toolchains (1.97.0:
CI MSRV job at `4ef362a`, run `52496249547`, job `MSRV floor` —
**success**; fmt, clippy, `--lib --tests` all passed).

## 2. Scope note — this is a sub-phase closure, not a phase closure

Phase 13 (13A…13Z) is **not** closed. This report:

- audits the **13B** sub-milestone retrospectively against its design
  §7/§8 exit criteria and the Phase 13 plan §5.13B, §8 (global
  acceptance criteria), §9;
- ratifies/closes with **zero code change**;
- records the handoff to **13C-pending-future** (§12);
- does **not** commission, start, or claim any 13C/13D/13Z work;
- does **not** move tags, merge PR #49, or resolve any OPEN OQ.

## 3. Slice audit (impl-1 … impl-5) — all landed as reported

| Slice | Head(s) | Audit verdict | Key evidence |
|---|---|---|---|
| impl-1 — `nexa-reactor` (Linux epoll), ≤12 unsafe-site carve-out | `a7179f5` (final record) | **Landed as designed** | 10 sites landed, all `bounded`, in `unsafe_baseline.json` (verified: `sites` 97, nexa-reactor = 10); 87→97/37; inventory gate green; kqueue cfg'd out (non-Linux fail-closed, `ReactorError::UnsupportedPlatform`; Windows `compile_error!`) — PD-17 preserved |
| impl-2 — TLS termination (`tls` feature) | `32d8ce8` | **Landed as designed** | mTLS contract preserved on disk: `SSL_VERIFY_PEER \| SSL_VERIFY_FAIL_IF_NO_PEER_CERT` (`runtime/nexa-tls/src/lib.rs:371`, `sys.rs:42`); fail-closed startup; system OpenSSL 3; PD-20 zero-new-unsafe; PD-16 hermeticity limitation documented |
| impl-3 — WebSocket (RFC 6455 minimal, `ws`) | `e4db70e` | **Landed as designed** | PD-25 scope on disk: in-tree safe SHA-1 used **only** for `Sec-WebSocket-Accept` (design §5.2 GUID corrected to RFC value `…C5AB0DC85B11`, PD-26); static subprotocol allow-list; Origin fail-closed; PD-22 zero-new-unsafe; 134/0 |
| impl-4 — HTTP server reactor transport (opt-in `reactor`) | `bc9a817`, `bfd6de1` | **Landed as designed** | `TransportKind::{Blocking (default), Reactor}`; `ServerBuilder::with_transport`; accept→reactor→wake→worker; PD-19 default preserved (`server.rs`: `transport: TransportKind::Blocking` default; `default_transport_kind_is_blocking` green); PD-11 preserved |
| impl-5 — CI feature-enablement, ADR supersession, boundary table, soak | `4ef362a` | **Landed as designed** | PD-27 job observed green at multiple heads (§8); PD-28 applied (§4); soak evidence (§10); parity evidence (§9) |
| impl-4 test race (found in impl-5 CI) | `7e8fcaf` | **Fixed test-only, audited, unmodified** | `reactor_soak_parity_matches_blocking_transport` polls `stats()` until `completed == expected`; 80 consecutive local reactor-suite runs green post-fix; CI re-observed green at `7e8fcaf` |

No slice exceeded its commission; no impl-5 carryover leaked into
product code; frozen crates have **zero** diff vs the pre-13B head
(`git diff --name-only 2384104^..HEAD -- compiler/nexa-parser
compiler/nexa-sema compiler/nexa-hir` → **0 files**).

## 4. ADR audit (PD-28 outcome, file contents verified on disk)

| Document | Verified content | Verdict |
|---|---|---|
| `ADR-0019-async-io-policy.md` | Status: **Superseded by ADR-0053 (13B; 2026-12-30, PD-28)**; document retained; policy statements superseded for 13B scope only | ✅ |
| `ADR-0018-performance-and-concurrency.md` | Status: **Accepted — §1 superseded by ADR-0053**; §2 (measurement methodology) and all other sections unchanged | ✅ |
| `ADR-0053-async-reactor-tls-websocket.md` | Status: **Accepted — full 13B scope**; exclusions explicit (kqueue PD-17; no TLS-on-reactor; no data-plane reactor; 13H deferred; PD-25 scope; no extension beyond 13B; no default flip PD-19); "Amendment 2026-12-30 — 13B closure finalization" section present | ✅ |
| `ADR-0054-tls-termination-impl2.md` | Still **Accepted for 13B-impl-2 scope only** (unchanged) | ✅ |
| `docs/decisions/README.md` | Index rows updated for ADR-0018/0019/0053; no other ADR status touched | ✅ |
| PD-26 re-verified | design §5.2 GUID on disk = `258EAFA5-E914-47DA-95CA-C5AB0DC85B11` (RFC 6455 §1.3) | ✅ |

## 5. PD ledger audit (PD-2, PD-11, PD-14 … PD-28)

- **PD-2 (Core 100% safe):** wording unchanged; reactor crate is a
  runtime/C-layer crate outside the Core set; frozen crates untouched.
- **PD-11 (default behavior unchanged):** preserved — Blocking default
  verified in code and by test; no behavior change to the default path
  (default suites byte-identical counts: 1360/0).
- **PD-14 (F-12D-04 triggers):** preserved — parser untouched; F-12D-04
  remains **Medium / Deferred**, no freeze-lift, no E09xx introduced.
- **PD-15..PD-19:** unchanged (extern-C-only; system OpenSSL; Linux-only
  closure; carve-out cap ≤12/+1 — landed 10; reactor opt-in).
- **PD-20 / PD-22:** zero-new-unsafe for TLS and WS — verified via
  inventory delta (§6).
- **PD-21 (CI deferral):** **satisfied** — the only CI feature-enablement
  in 13B landed at impl-5 as PD-27; impl-2/3/4 feature suites remained
  local evidence until then.
- **PD-24:** mTLS fix preserved (verified on disk, §3).
- **PD-25:** SHA-1 scoped to WS handshake; no other in-tree crypto added
  (no new crypto files in the 13B range: `git diff 2384104^..HEAD --name-only`
  matches no crypto/SHA/HMAC module outside `nexa-http` WS).
- **PD-26:** re-verified (§4); not re-litigated.
- **PD-27:** satisfied at `4ef30de`; job real (§8).
- **PD-28:** applied at `8972be4`; verified on disk (§4).
- **No OPEN OQ resolved by 13B.** (`OQ-RND-05`/`OQ-ANI-03` remain the
  only RESOLVED ones, resolved in 13C-textfield/13C-animations sessions,
  unrelated to 13B.)

## 6. Unsafe inventory audit

`python3 tools/security/unsafe_inventory.py --check` →
**OK: 97 sites / 37 crates** (re-run this session). Against
`tools/security/unsafe_baseline.json`: 97 site records across 37 crates;
`nexa-reactor` contributes exactly **10** (carve-out ≤ 12, all `bounded`,
file-by-file justifications as landed in impl-1). `docs/release/UNSAFE_INVENTORY.md`
is generated and consistent with the baseline (79 `unsafe {` blocks +
1 `unsafe fn` + 1 `unsafe fn`-pointer type + 4 `unsafe impl` +
12 `extern "C"` items; 16/37 `forbid(unsafe_code)`). **Zero new unsafe
sites in the entire 13B range after impl-1** (impl-2 TLS: 0; impl-3 WS: 0;
impl-4 reactor transport: 0; impl-5: 0; closure: 0). PD-18 cap (≤ 99/37)
not approached; no reclassification.

## 7. Frozen crates, dependencies, tests, claims audit

- **Frozen parser/sema/HIR:** zero files changed in the whole 13B range
  (`2384104^..HEAD`). ✅
- **Dependencies:** `Cargo.lock` delta vs pre-13B = the single
  workspace edge `nexa-http → nexa-reactor` (path crate) and the new
  `nexa-reactor` package entry; **zero new crates.io crates**;
  `deny.toml` untouched. ✅
- **Tests:** no test weakened, deleted or quarantined; `reactor_transport.rs`
  race fixed **test-only** (`7e8fcaf`) with the assertion kept exact.
  Additions: `tests/impl5_soak.rs` (opt-in soak + fixed-workload parity),
  impl-4 `reactor_transport.rs`. Per-suite reconciliation in impl-4/5
  reports. ✅
- **Compiler Core (PD-2 area):** untouched. ✅
- **13H benchmark:** explicitly deferred — the impl-5 soak is a stability
  gate; the ≈0.98 timed ratio was recorded as informational only and
  supports **no performance claim**; 13B fired no benchmark, no
  comparative language recorded. ✅
- **Release/tag:** `v0.1.0-rc.1` annotated tag → commit `9d9814b`
  (verified: tag object `46103e7` → target `9d9814b`) — untouched.
  No release claim made; no marketing/comparative language introduced. ✅
- **recovery branch:** `recovery/13c-animations-096042d-drifted` is
  **absent** from this checkout and from `origin` refs (verified via
  `git show-ref`); it was not created, moved, or inspected by this
  session. Recorded honestly as an observation, not silently dropped.

## 8. CI at the 13B head (`4ef362a`) — observed, plus the PD-27 job reality check

**Observed run ids (this branch, `4ef362a`, both events):**

| Workflow / run | Event | Result |
|---|---|---|
| `Nexa CI` — `52496249547` | push | **success** — OQ-1 (1.100.1) fmt/clippy/build/test/doc-tests; MSRV floor (1.97.0) fmt/clippy/--lib --tests; **Feature-enabled 13B**; Docs/Links; Interop |
| `Nexa Release Gates` — `52496249377` | push | **success** (reproducibility, supply chain, sanitizers, SBOM, workflow hygiene) |
| `Nexa CI` — `52496258813` | pull_request | **success** |
| `Android 9G Integration` — `52496258770` | pull_request | **success** |
| `Nexa Release Gates` — `52496258865` | pull_request | **success** |

Preceding heads were also observed (impl-5 report §10/§11): `7e8fcaf`
(race fix) push `52495166840` — all five Nexa CI jobs success, Release
Gates `52495166861` success, PR runs green; `Feature-enabled 13B`
green at `4ef30de`, `b4ec3b8`, `377b77c`, `30a8f74`, `76666a8`,
`a2ca4a3`, `7e8fcaf`, `4ef362a`. Two intermediate feature-job failures
(exit 101 at the `reactor`/`tls,ws,reactor` steps) were investigated,
root-caused to the impl-4 soak-parity stats-read race (§3), fixed
test-only, and re-observed green. **Log-storage host is not
client-readable** (signature-bearing blob URL; egress denied) — per-job
conclusions come from the checks/jobs API, same posture as impl-2…5.

**PD-27 job reality check (workflow file on disk, `.github/workflows/ci.yml`):**

- `feature-enabled-13b` exists; steps: explicit system-OpenSSL-3
  presence check (`ldconfig -p` + `openssl version`; fails loudly) →
  `cargo test -p nexa-http --features reactor` → `--features ws` →
  `--features tls` → `--features tls,ws,reactor`; pinned `1.100.1` via
  the same SHA-pinned `dtolnay/rust-toolchain` action.
- **No `continue-on-error`** anywhere in ci.yml (the only match is a
  comment documenting its absence); **no MSRV floor widening** (feature
  job is 1.100.1 only; MSRV job unchanged: 1.97.0); **default jobs
  unchanged in scope** — the 13B-range workflow diff is exactly
  `+26/−0` lines adding this one job (`git diff 2384104^..HEAD --stat --
  .github/workflows/`); OQ-1, MSRV, Docs, Interop, Android, Release
  Gates keep default scope; no new triggers; no macOS/kqueue leg
  (PD-17); kqueue not in CI.
- All `uses:` refs in ci.yml are 40-hex SHA pins (verified: non-SHA
  ref count = 0; 41/41 across workflows).
- Feature-enabled job green at the audited head — observed, not
  assumed (run `52496249547`).

## 9. Parity audit — blocking vs reactor (HTTP, TLS, WS)

Fixed-workload parity (`tests/impl5_soak.rs::fixed_workload_parity_blocking_vs_reactor`,
default test, runs in the PD-27 CI job), run this session: **identical
counters across transports** — HTTP 300/0 err, TLS 8/0 err, WS 4/0 err;
server-side counters identical (`plain requests=304 rejected=0
in_flight=1` both; TLS `accepted=8 completed=8` both). Existing parity
(impl-4: observable-outcome across `/ok`,`/json`,`/big`,`/missing` +
counter equality; WS-over-reactor; TLS-over-reactor) preserved and
green (reactor suite 84/0). Composition rules honored: TLS never
traverses the reactor (handshake on blocking workers); WS rides the
same `handle_connection` path; no data-plane reactor.

## 10. ≥10-minute soak audit (design §7 exit gate) — recorded in impl-5 report §6

`tests/impl5_soak.rs::duration_soak_both_transports` (`#[ignore]`d;
opt-in), executed at impl-5 (`/tmp/impl5_soak_results.log`, ~130
10-second samples). Both transports, 4 server workers, mixed load
(4 HTTP keep-alive threads + 2 verified-TLS handshake threads + 1 WS
round thread), `NEXA_IMPL5_SOAK_SECS` default/floor 600:

| Transport | Wall | HTTP ok | TLS ok | WS ok | Errors | fds before→after (peak) | tasks before→after | RSS before→after |
|---|---|---|---|---|---|---|---|---|
| blocking | 600 s | 18,456,555 | 51,075 | 2,930 | **0** | 9 → 7 (peak 22) | 12 → 2 | 5 → 7 MiB |
| reactor | 600 s | 18,076,861 | 51,502 | 2,930 | **0** | 15 → 7 (peak 27) | 12 → 2 | 7 → 8 MiB |

Server-side drain counters: `rejected=0`, `in_flight=0` everywhere;
blocks match (blocking plain accepted=completed=187,497; reactor
183,700; TLS 51,075 / 51,502 always completing). **Zero leaked
sockets; thread counts return to baseline; RSS flat; no queue
rejections; no resets; no panics.** This is a stability gate, not a
benchmark (§11). The test's assertions were verified to fire on error
(inspection) and the suite passes deterministically.

## 11. Registers audit + deferred items (explicitly NOT done here)

**Registers:**

- `UNSAFE_INVENTORY.md` / `unsafe_baseline.json` — regenerated at
  impl-1 (97/37); gate green this session. ✅
- `SECURITY_REVIEW.md` — header + §5 boundary table refreshed at
  impl-5 (`19fec13`): 97/37 row; new Reactor + WebSocket rows; TLS row
  (mTLS PD-24; no TLS-on-reactor; PD-16 hermeticity); workflows row
  41/41 SHA-pinned; zero finding-status changes; PD-3 dispositions
  preserved verbatim; **no new dispositions required in impl-5**. ✅
- `KNOWN_LIMITATIONS.md` — impl-1 updated the inventory/F-12D-03 row in
  place (37 crates / 97 sites; reactor carve-out tracked as `allow`,
  dispositioned). F-12D-04 remains **Medium / Deferred** (parser
  untouched). ✅
- `COMPATIBILITY_MATRIX.md` — untouched (no rows move without fresh
  run evidence; none was required). ✅

**Deferred / owner items (recorded, not actioned):**

1. **13H benchmark** — deferred (plan §5.13H, impl-5 §7.2); no 13B
   perf claim exists; the ≈0.98 timed soak ratio is informational.
2. **kqueue (PD-17)** — design-only / **unverified**; no macOS runner;
   BLOCKED-resource; not attempted this session.
3. **PR #49 merge** — owner decision; never merged here.
4. **A-12G-07** (Android emulator input flake) — unchanged; owner item.
5. **13B closure audit → 13Z-style consolidation** — only if the owner
   commissions it; this report is the sub-milestone closure.
6. **OQ-UI-20 / X-29** — forwarded to 13C-pending-future (§12); OPEN.

## 12. Handoff — next commissioned sub-milestone: 13C-pending-future

Per `PHASE_13_PLAN.md` §3 (Priority 1 order 13A → 13B → 13C) and §5.13C:
the next sub-milestone is **13C-pending-future** — the Nexa-level
pending future via real async I/O, plus the async-handler surface —
explicitly **not started in this session** (owner commission required).

**Scope pointers (what the commission should read first):**

- `docs/architecture/PHASE_13_PLAN.md` §5.13C — pending-future (item 1),
  TextField (item 2, **delivered** OQ-RND-05 via ADR-0051), animated
  transitions (item 3, **RESOLVED** OQ-ANI-03 via ADR-0052), async UI
  handlers (item 4, **X-29** pending); exit gates incl. pending-future
  e2e (spawn timer → `await` → state) and async-handler dispatch tests
  with Send-refusal negatives; dependencies: 13A + 13B + owner
  confirmation of DisplayList v2 bump.
- `docs/ui/STATE_MODEL.md`:
  - §7.1 async tasks / scoped-task path (current workaround);
  - **§9** (async-state discussion: "Do not invent an async-state
    special form…" — the policy anchor for what 13C-pending-future may
    and may not add);
  - **§18 (X-29 / E0603 interaction)** — Core Send classification is
    the gating question; worker-boundary capture rules; E0603 existing
    path must be enforced, no exemption invention;
  - OQ-UI-20 row (first-class async state — stays OPEN until its own
    commission closes it, if ever).
- X-29 / Core Send classification (STATE_MODEL §18; CORE_DEBT_PLAN
  "Separate" row; ADR-0020 §?; ADR-0022 Consequences: `Handler::new_async`
  needs the `nxr-async` profile; E0801 retained).
- `docs/release/KNOWN_LIMITATIONS.md` — 9B.5b subset limits (async
  handlers rejected with E0801; single-threaded UI executor; no worker
  offload; X-29 BLOCKED).
- `Handler::new_async` gate: requires `nxr-async` profile + Core `Send`
  classification per STATE_MODEL §18; **X-29 must be closed or
  explicitly carried forward in whatever 13C-pending-future commissions
  — it is not closable by implication.**
- **Dependency note (now unblocked):** 13B landed the runtime async I/O
  substrate (reactor opt-in transport, TLS, WS). 13C-pending-future's
  runtime-sources future (timer/I/O-bound futures first) can build on
  it. It is **not** auto-authorized: ADR + commission required; no
  13C code exists; 13C may not touch frozen parser/sema/HIR; X-29
  closure needs its own evidence (classification + E0603 conformance
  tests).
- First-ship constraint (plan §5.13C): first ship may be timer/I/O-bound
  futures only; iOS not claimed; TextField/animations already closed
  out in the 2026-12-26 sessions (see plan §5.13C status bullets).

**Preserved OPEN OQs / PDs / non-claims unchanged by this closure:**
OQ-UI-20, OQ-UI-21, X-29, OQ-ANI-03 (RESOLVED), OQ-RND-05 (RESOLVED),
OQ-A11Y-02 (DECIDED not-MVP-4), OQ-PLG-02, OQ-PKG-02, 13C-pending-future
items, 13D–13Z all OPEN/undecommissioned; PD-2…PD-28 as preserved
(§5); 13H deferred; A-12G-07 open; PR #49 open; v0.1.0-rc.1 in place.

## 13. Primary status and non-claims (Contract §15)

**Primary status: PASSED.**

Criteria → evidence:

1. Both baselines green at the head — 1.100.1: 1360/0/175 (this
   session); 1.97.0: CI MSRV job `success` at `4ef362a` (run
   `52496249547`). Plan §8 global criterion satisfied (numbers
   superseded by per-report totals; delta explained §1.2).
2. fmt/clippy clean — OQ-1 + MSRV jobs green at `4ef362a`.
3. Docs link gate — Docs job green at `4ef362a`.
4. CI green with run ids — §8 (not "committed-only"; observed).
5. Frozen crates — `git diff 2384104^..HEAD -- parser|sema|hir` → 0.
6. No new crates.io deps — Cargo.lock delta is the workspace edge.
7. No test weakened/deleted — §7.
8. Registers — §11 (UNSAFE_INVENTORY, SECURITY_REVIEW, KNOWN_LIMITATIONS;
   COMPATIBILITY_MATRIX not required to move).
9. No unevidenced claims — 13H deferred; no comparative language.
Sub-milestone exit gates (§2 exit gates in plan §5.13B): reactor
correctness suite ✅; bounded-thread soak vs baseline parity ✅; TLS
e2e (system trust + with_ca_file) ✅; WS conformance vectors ✅;
ASan/UBSan unaffected (no generated C touched) ✅; both baselines
green ✅; ADR-0018/0019 supersession recorded ✅;
`SECURITY_REVIEW.md` boundary table updated ✅.
**Every mandatory criterion is met** — therefore PASSED is recorded.
Items that are *not* gates (declared non-goals/owner items with owners
and next actions: kqueue verification — blocked-resource; 13H benchmark;
A-12G-07; PR merge) are listed in §11; they do not demote this status,
but they are not delivered by it either.

**Non-claims / anti-claims:** no implementation of 13C/13D/13Z; no new
ADR; no OQ resolution; no new PD beyond PD-15…PD-28; no kqueue claim;
no TLS-on-reactor; no data-plane reactor; no throughput claim; no
certification/audit/marketing language; no tag movement; no PR merge;
no closure of Phase 13 as a whole; recovery-branch absence recorded,
not papered over (§7).

## Known inconsistencies recorded honestly (not fixed in this session)

1. **Date drift in committed 13B-era docs (2026-12-30).** The 13B PD-28
   amendments, ADR status lines (ADR-0018/0019/0053) and
   `ADR-0053`'s amendment note, `docs/release/PHASE_13_DECISIONS.md`
   (PD-27/PD-28 records), `docs/release/SECURITY_REVIEW.md`, and
   `reports/PHASE_13_13B_IMPL_5_REPORT.md` all carry **2026-12-30** as
   their author date — the date bug carried through every 13B commit,
   including `4ef362a` (impl-5 report committed as-authored). The
   commission pinned today as **2026-12-29**. The docs are already
   pushed/merged-history on this branch; **no history rewrite was
   performed and no silent edit of those files was made.** This report
   is dated 2026-12-29. Correction of the author dates in those files
   is an owner-authorized docs-only commit if wanted — it does not
   change any audit verdict or status recorded here (content, not the
   date stamp, was verified).
2. **Recovery branch absent from this clone** (§7) — recorded, not
   papered over. Its tip is unverifiable from here by design; nothing
   in this session touched it.
3. **1.97.0 local verification** unavailable (no PyPI wheel);
   authoritative evidence = CI MSRV job (owner-accepted posture).
4. **Soak evidence is 13B-impl-5's record**, machine-captured in
   `/tmp/impl5_soak_results.log` at that time; re-running the ≥600 s
   soak was not required for closure (design exit gate satisfied and
   audited via the test source + recorded counters). 13B fired no new
   benchmark (§11).

## Appendices

- A1. Exact audit commands (this session): checkout/branch checks
  (`git status`, `git rev-parse`, `git show-ref`); baseline suites
  (`cargo test --workspace`; feature suites; `unsafe_inventory.py
  --check`); frozen diff (`git diff --name-only 2384104^..HEAD --
  compiler/nexa-parser compiler/nexa-sema compiler/nexa-hir` → 0);
  workflow diff (`git diff 2384104^..HEAD --stat -- .github/workflows/`
  → `ci.yml +26/−0`); CI observation (`gh run list`, `gh api …/jobs`,
  `…/check-runs/…/annotations`); tag check (`git rev-parse v0.1.0-rc.1^{}`
  → `9d9814b`).
- A2. The `4ef30de` workflow diff is the complete 13B workflow surface
  change: +26 lines, one job, zero modifications to existing jobs.
- A3. 13B commit range (2384104^..HEAD): 49 commits, 38 files,
  +9,491/−181 (insertions/deletions); composition: design + 5 impl
  slices + reports + close-outs; hour-by-hour detail in the impl
  reports.
