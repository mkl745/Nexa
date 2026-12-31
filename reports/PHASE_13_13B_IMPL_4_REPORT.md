# Phase 13B-impl-4 Report — HTTP Server Reactor Integration (Fourth Slice of 13B)

- **Date:** 2026-12-29 (continuation session; branch recovered at session start — §0.1)
- **Branch:** `arena/7debe82d-nexa`
- **PR:** #49 (open; merge = owner; never merged here)
- **Commission:** 13B-impl-4 (Phase 13, fourth 13B slice).
  Design-normative: `docs/architecture/PHASE_13_13B_DESIGN.md` §7 (thread-per-connection
  fallback plan) and §8 row "13B-impl-2" — **numbering binding:** exactly as
  13B-impl-3 was the design's "13B-impl-4" row (WS), this commission's
  13B-impl-4 is the design's "13B-impl-2" row: the **HTTP reactor transport
  slice**. Nothing else from the design was started. ADR-0053 (umbrella;
  amended 2026-12-29 by the 13B-impl-4 session brief for this slice only).
- **Status: COMPLETE — the reactor transport is implemented, tested and
  verified locally; CI greenness at the report head is recorded in the
  follow-up commit per the impl-2/impl-3 protocol.**
- **PD-26 (2026-12-29):** the design §5.2 magic-GUID erratum is ratified
  (§3). **PD-21 unchanged:** the `reactor` feature is NOT enabled in CI;
  local evidence only until 13B-impl-5.

> **Numbering binding (carried):** the design §8 table's "13B-impl-2"
> (HTTP reactor feature; `TransportKind` / `with_transport`; fallback
> parity + soak) is implemented here. The design's actual WS step was
> 13B-impl-3, recorded in `reports/PHASE_13_13B_IMPL_3_REPORT.md`.
> Nothing else was started; 13B-impl-5 (closure) is not commissioned.

---

## 0. Checkout recovery and baseline verification (before any change)

### 0.1 Checkout recovery (drift, no history touched)

This session started against a **re-materialized** workspace: the
environment had re-cloned the repository and moved the local branch ref
`arena/7debe82d-nexa` back to the branch point `15229c38` (the base
commit from `main`), while the working tree still contained the
13B-impl-3 head content — every Phase-13 path showed as `M`/`??` against
that ref. Remote truth was never in doubt: `origin/arena/7debe82d-nexa`
was at `e4db70e` throughout.

Recovery, exactly per the commission's step 1:

1. Worktree archived before touching anything (`/tmp/nexa-worktree-backup-pre-impl4.tar.gz`).
2. `git fetch origin` — no other ref moved; `v0.1.0-rc.1` (`9d9814b`) intact.
3. **All 167 changed/untracked paths verified byte-identical to `e4db70e`**
   (hash-compared against `git ls-tree origin/arena/7debe82d-nexa`).
4. `git reset --mixed origin/arena/7debe82d-nexa` — index and branch ref
   re-aligned to `e4db70e`; worktree untouched; status clean; **no
   force-push, no history rewrite, no shared-ref edit**.
5. `/tmp` had been wiped with the restart: the 1.100.1 pip wheel
   toolchain was re-provisioned (`rustc-bin==1.100.1`; cargo 1.100.1 /
   rustc 1.100.1 / rustdoc 1.100.1). No 1.97.0 wheel exists on PyPI
   (checked this session), so MSRV evidence remains the CI MSRV job
   (owner-accepted posture, unchanged).

### 0.2 Baseline at `e4db70e` (verified this session, before any change)

| Suite | Result |
|---|---|
| `cargo test --workspace` (1.100.1, bfd RUSTFLAGS+RUSTDOCFLAGS) | **EXIT=0; 1360 passed / 0 failed; 173 result groups** |
| `cargo test --workspace --all-targets` | all groups `test result: ok` (1290 non-doctest passed) |
| `cargo test -p nexa-http --features ws` | **134 / 0** |
| 1.97.0 (MSRV) | via CI MSRV job (no local wheel; owner-accepted) |

Baseline matches the 13B-impl-3 report totals (1,360 / 0 / 1,290+70
doctests). No mismatch; proceeded.

---

## 3. PD-26 — Design §5.2 magic-GUID erratum (ratified, docs-only, commit `5469ba0`)

**What §5.2 said (verbatim, at `da35526`):**

```
Sec-WebSocket-Accept: base64(sha1(key + "258EAFA5-E914-47DA-95CA-5AB5A6C58437"))
```

**What is correct (RFC 6455 §1.3):** the accept GUID is
`258EAFA5-E914-47DA-95CA-C5AB0DC85B11`, and only that value reproduces
the RFC's worked example (`Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==`
→ `Sec-WebSocket-Accept: s3pPLMBiTxaQ9kYGzzhZRbK+xOo=`).

**Why impl-3 discovered it:** the 13B-impl-3 session derived the
accept-key computation from first principles to pin the conformance
vectors, and the design constant failed the RFC's worked example; both
`printf … | sha1sum` and python3 `hashlib`/`base64` reproduce the RFC
value and reject the design value. The WS suite (134/0, RFC worked-key
vector included) runs green against the RFC value.

**Classification (per owner decision #1): documentation-only.** No
constant or formula in code was wrong — `WS_ACCEPT_GUID` in
`runtime/nexa-http/src/ws/mod.rs` already implements the RFC value; no
behavior changed under PD-26. Recorded in `docs/release/PHASE_13_DECISIONS.md`
(PD-26) in the same docs-only commit, which also amends
`docs/architecture/PHASE_13_13B_DESIGN.md` §5.2 with the corrected GUID
(and marks the stale "system OpenSSL SHA-1 vehicle" sentence of §5.2 as
superseded by PD-25 / the ADR-0053 decision-7 amendment). Design document
otherwise untouched; the erratum was verified not to be a formula or
code-constant error before ratifying.

---

## 4. ADR-0053 — acceptance of the reactor-integration slice for 13B-impl-4 scope only (commit `12ec627`)

The umbrella ADR is amended **in its own Status section plus a new
"Amendment 2026-12-29" section**; no new ADR is created (the reactor
transport is the ADR's own decision-2 subject). Acceptance covers **only**
the HTTP reactor transport slice:

1. `nexa-http` gains the off-by-default `reactor` cargo feature
   (`reactor = ["dep:nexa-reactor"]`) — decision 2 verbatim. No other
   crate gains a feature; `default` stays empty.
2. `ServerBuilder::with_transport(TransportKind::{Blocking, Reactor})`;
   `Blocking` (PD-19/PD-11) is the default and unchanged in behavior and
   code path. `Reactor` without the `reactor` feature is a **fail-closed**
   build error, never a silent fallback. Builder switch only — **no
   env-var switch added** (design §3.5's "env var / builder switch"; the
   builder switch was chosen).
3. Split model (design §3.5): one reactor thread per `Server`
   (`nexa-http-reactor`); the reactor owns listener readiness
   (level-triggered `EPOLLIN|RDHUP|ERR|HUP`) and the shutdown `WakeHandle`;
   workers (`nexa-http-worker{N}`) run `handle_connection` **verbatim**
   for both transports. **No epoll-driven data-plane I/O** (no non-blocking
   request reads on workers) is implemented or claimed.
4. TLS (§4.1): the reactor never sees TLS records; `TlsAcceptor::accept`
   runs on the worker under the existing socket deadlines — unchanged
   fail-closed behavior, no ALPN, min TLS 1.2 floor, mTLS contract
   untouched (PD-24). WS connections ride the same `handle_connection`
   path after the 101 upgrade (§3.6/§5.5). Both compositions verified
   locally (feature-enabled suites; PD-21 — not in CI).
5. Backpressure / limits / cancellation: the bounded connection queue,
   `max_connections`, the rejection accounting and the graceful drain
   (`DrainReport`) are reused unchanged — reactor mode changes **only**
   how accepted fds reach workers. Shutdown roused via the reactor
   `WakeHandle` in reactor mode (blocking mode keeps the
   throwaway-connection unblock, unchanged).
6. **Zero new unsafe sites.** `nexa-http` remains `#![forbid(unsafe_code)]`;
   all new code is safe Rust (the listener's non-blocking fcntl lives
   inside `nexa-reactor`'s audited boundary; accepted sockets are restored
   to blocking mode by `nexa-net::TcpListener::try_accept`). Inventory
   stays at **97 / 37** (§8).
7. **No carryover to 13B-impl-5** (supersession recording in ADR-0018/0019,
   SECURITY_REVIEW.md boundary table, CI feature-enabled parity +
   benchmark). PD-21 unchanged.
8. kqueue remains design-only/unverified (PD-17); non-Linux Unix targets
   fail closed; Windows remains `compile_error!`.

---

## 5. Implementation (this commit)

Files changed (implementation + tests):

| File | Change |
|---|---|
| `Cargo.toml` | `[workspace.dependencies]` gains `nexa-reactor = { path = "runtime/nexa-reactor" }` |
| `Cargo.lock` | exactly one hunk: `nexa-http` now depends on workspace `nexa-reactor 0.1.0` — **no crates.io change** (PD-7) |
| `runtime/nexa-http/Cargo.toml` | new off-by-default `reactor = ["dep:nexa-reactor"]` feature; optional dep (orthogonal to `tls`/`ws`) |
| `runtime/nexa-http/src/lib.rs` | re-export `TransportKind` |
| `runtime/nexa-http/src/server.rs` | `TransportKind` enum (`Blocking` default); `ServerBuilder::with_transport`; fail-closed `build()`/`serve()` guards with the feature off; `enqueue_accepted()` — the job construction, `try_push`, rejection accounting **extracted and shared verbatim by both acceptors**; `spawn_blocking_acceptor()` (mechanical move of the pre-13B accept thread, byte-identical behavior); `spawn_reactor_acceptor()` + `reactor_accept_loop()` (cfg `reactor`); `RunningServer` gains cfg-gated `reactor_wake: Option<WakeHandle>`; `shutdown()` wakes the reactor in reactor mode (no spurious accepted connection), keeps the throwaway dial in blocking mode; `Drop` rouses the reactor too; `server_configured` log gains `transport:` |
| `runtime/nexa-http/tests/reactor_transport.rs` | **new**, `#![cfg(feature = "reactor")]`, 10 tests (8 base + `reactor_ws::*` + `reactor_tls::*`) |

### 5.1 Reactor opt-in path (exact behavior)

1. `build()` validates the selection: `Reactor` + feature off ⇒
   `RuntimeError::config("reactor transport selected but the `reactor` feature is not enabled")` —
   fail-closed, twice (build and, defensively, serve).
2. `serve()`: reactor is created and the listener registered
   (`EPOLLIN|ERR|HUP|RDHUP`, level-triggered) **before** the thread
   starts — any failure aborts `serve` (fail-closed). A wake handle is
   returned for `shutdown()`.
3. `nexa-http-reactor` thread: `epoll_wait` (50 ms tick cap so shutdown
   is observed even without a wake) → for a listener-readiness event,
   drain pending connections via `try_accept` (non-blocking accept; each
   accepted socket is restored to blocking mode) → each socket is
   enqueued through the **same** `ConnectionJob`/`try_push`/rejection
   accounting as blocking mode. Workers unchanged.
4. `shutdown()`: `stopping` is set; reactor mode posts the wake handle
   (no throwaway connection, so no spurious `accepted` increment); the
   reactor thread deregisters and exits; `begin_shutdown()`; join;
   in-flight drain under the configured grace; `close()` wakes workers;
   join workers — identical drain semantics to blocking mode.
5. Cancellation: dropping the server `RunningServer` (without shutdown)
   sets `stopping` and rouses the reactor; in-flight connections are
   governed by the same socket deadlines and drain grace as blocking.
6. Backpressure/limits: unchanged — bounded queue (`max_connections`),
   `rejected` counter, `ResourceLimit` backoff (10 ms) to avoid
   accept-spinning against a full resource ledger.

### 5.2 Thread-per-connection default preserved

`TransportKind::default() == TransportKind::Blocking`; the blocking
acceptor code path is a mechanical extraction of the pre-13B thread
(same socket deadlines, same accounting, same throwaway-connection
shutdown); `default` features and behavior are untouched. All pre-existing
suites pass unchanged: **1360/0** workspace default; **134/0** WS;
**89/0** TLS (feature `tls`); **147/0** `tls,ws`.

### 5.3 What is explicitly NOT implemented (recorded, not claimed)

- No epoll-driven data-plane I/O on workers (reads/writes stay blocking
  with deadlines). No per-connection interests; no `nexa-async` runtime
  wiring of connection tasks.
- TLS-on-reactor as a separate concept — there is nothing to support:
  the reactor never sees TLS records; TLS rides the worker exactly as in
  blocking mode.
- No benchmark/superiority claim; thread and fd counts of reactor vs
  blocking are **not** asserted here (design §10; 13H/impl-5 material).
- No CI feature enablement (PD-21).

---

## 6. Safety / security notes

- Zero new `unsafe` sites; `nexa-http` stays `#![forbid(unsafe_code)]`;
  the reactor's audited boundary (impl-1, 10 sites) is untouched.
- No new crates.io dependencies (PD-7); `Cargo.lock` delta is the single
  workspace edge shown in §5.
- No new in-tree crypto (PD-25 reinforcement) — this slice adds none.
- PD-24 mTLS contract not touched; PD-11/PD-14/PD-2 preserved; PD-21
  unchanged; no OPEN OQ resolved.
- Fail-closed posture everywhere the reactor is involved: reactor init /
  registration / wake-handle failure aborts `serve`; `Reactor` without
  the feature aborts `build`; non-Linux Unix targets fail closed in the
  reactor crate itself (PD-17).

## 7. Gates narrowed / removed / retained

- **Behavioral gates: none narrowed, removed or weakened.** No test was
  modified to accommodate the reactor; the blocking default path was
  refactored only mechanically (accept thread → `spawn_blocking_acceptor`,
  job construction → `enqueue_accepted`), with the full pre-existing
  matrix green.
- **Added (additive):** `tests/reactor_transport.rs` (cfg-gated, opt-in).
- Retained: inventory gate 97/37; PD-21 CI deferral; PD-18 ceiling; the
  fmt/clippy authority posture (rustfmt/clippy are not provisioned by
  the pip 1.100.1 toolchain; CI remains the fmt/clippy authority — if the
  fmt gate flags lines in this slice's files, annotations are applied
  verbatim in follow-up commits, same protocol as impl-2/3).

## 8. Unsafe inventory delta (expected: zero new)

`python3 tools/security/unsafe_inventory.py --check` → **OK: 97 sites /
37 crates** (before and after this slice; no reclassification).
Per PD-18/PD-22 pattern: any need beyond 97/37 would have been
STOP → BLOCKED with exact enumeration; none arose.

## 9. Tests — before → after (per-suite reconciliation)

| Suite | Baseline (e4db70e) | After (impl-4 head) | Δ |
|---|---|---|---|
| workspace default (1.100.1) | 1360 / 0; 173 groups | **1360 / 0; 174 groups** | +1 cfg-gated empty target |
| workspace `--all-targets` | ok (1290 non-doctest) | **ok; 138 groups / 1290** | — |
| nexa-http `--features ws` | **134 / 0** | **134 / 0** (reactor suite cfg-gated out) | — |
| nexa-http `--features tls` | **89 / 0** | **89 / 0** (unchanged) | — |
| nexa-http `--features tls,ws` | **147 / 0** | **147 / 0** | — |
| nexa-http `--features reactor` | n/a | **84 / 0** (lib 53 + reliability 7 + server 16 + reactor_transport 8) | new |
| nexa-http `--features tls,ws,reactor` | n/a | **157 / 0** (+ `reactor_ws` echo + `reactor_tls` verified-GET) | new |
| unsafe inventory | 97/37 | **97/37** | — |
| MSRV 1.97.0 | CI authoritative | CI authoritative (this head: see §10) | — |

New `reactor_transport.rs` coverage: transport default; keep-alive
round-trip on one connection; observable-outcome parity vs blocking
(`/ok`, `/json`, `/big`, `/missing` + counter equality); queue-full
rejection & recovery (flood); mid-request disconnect resilience; garbage
input; clean shutdown with no connections; **bounded soak parity**
(`NEXA_REACTOR_SOAK`, default 16×25; recorded run used
`NEXA_REACTOR_SOAK=500` ⇒ 8,000 requests per transport, 0 failures,
`requests`/`completed` counters identical between transports, 2.36 s);
WS-over-reactor handshake + RFC worked accept key + text-frame echo +
close (`reactor,ws` features); TLS-over-reactor verified-CA GET 200
end-to-end (`reactor,tls` features).

## 10. CI at this head

CI at `bc9a817` (fmt close-out round 2; implementation head `c9f0688`
plus `6b61049`, `bc9a817`): **green** on both the push and the
pull_request runs for that head.

- `Nexa CI` — push `52484002370`, pull_request `52484008678`
  (3m23s / 3m28s): `OQ-1 Rust Toolchain Provisioning Gate (1.100.1)`
  **success** (fmt scoped gate, clippy `-D warnings`, build/test);
  `MSRV floor (1.97.0)` **success** (fmt, clippy, unit+integration
  tests — the MSRV job is the 1.97.0 evidence; no local wheel);
  `Docs, Links & Phase 1-2 Spikes` **success**; `Interop example
  (C, Python, Node)` **success**; `OQ-3 Android NDK r30` skipped
  (manual / opt-in).
- `Nexa Release Gates` — push `52484002482`, pull_request `52484008558`:
  **success** (reproducibility, supply chain, sanitizers, SBOM).
- `Android 9G Integration` — pull_request `52484008573`: **success**.

Two fmt close-out rounds were needed after the implementation commit
(`6b61049`, `bc9a817`): five annotation hunks in
`tests/reactor_transport.rs` (import wrap, one-line status assert,
multi-line `assert!`, WS handshake `write_all` chain, TLS `write_all`
single-line call), then one in `server.rs` (`fetch_add` one-liner in the
extracted `enqueue_accepted`). `c9f0688` (implementation) and `6b61049`
failed fmt exactly as annotated; no behavioral change. Release Gates and
Android were green at every commit of this slice.

**The `reactor` feature is not CI's job** — PD-21 defers
feature-enablement (reactor included) to 13B-impl-5. CI exercises
default features, which is exactly the blocking-default code path; the
feature-enabled results in §9 are **local evidence only**.

## 11. Commit record

1. `5469ba0` — PD-26 (docs-only): design §5.2 GUID erratum ratified;
   design §5.2 amended; PD-25 supersession pointer for the stale
   OpenSSL SHA-1 vehicle sentence.
2. `12ec627` — ADR-0053 amended: reactor-integration slice accepted
   for 13B-impl-4 scope only (own section + Status line); no new ADR.
3. `c9f0688` — implementation + tests + this report. Pushed. CI fmt
   gate failed on six lines (annotations applied verbatim in rounds
   1–2 below).
4. `6b61049` — fmt close-out round 1 (5 hunks, `reactor_transport.rs`).
   Pushed.
5. `bc9a817` — fmt close-out round 2 (`fetch_add` one-liner,
   `server.rs`). Pushed. **CI green at this head (§10).**
6. This follow-up commit — records green CI (§10). Pushed.

## 12. Handoff to 13B-impl-5 (closure) — and the open owner items

- **Do not start 13B-impl-5** in this commission's scope. Owner items:
  1. impl-5 (closure) commission: ADR-0053 umbrella → Accepted for
     closure; supersession recorded in ADR-0018 §1 / ADR-0019; final
     `SECURITY_REVIEW.md` boundary-table update; CI feature-enabled
     parity/stress jobs (`tls`, `ws`, `reactor`) with **owner sign-off
     on the workflow diff at impl-5 start** (PD-21); benchmark evidence
     per the 13H method before any perf claim; the design §7
     **≥ 10-minute bounded-thread soak parity** belongs to that slice
     (this session records the bounded parity run in §9 only).
  2. Data-plane reactor (epoll-driven, non-blocking worker I/O) — not
     designed, not benchmarked, not claimed; would require its own
     design/13H evidence and likely new review.
  3. kqueue (macOS) verification remains **BLOCKED-resource** (PD-17).
- impl-2 mTLS fix (PD-24) remains untouched and unre-litigated.
- `v0.1.0-rc.1` (`9d9814b`) untouched; `SECURITY_REVIEW.md` untouched
  (impl-5 gate); frozen parser/sema/HIR untouched; recovery branch
  `recovery/13c-animations-096042d-drifted` untouched.

## Appendices

(none)
